use std::collections::{HashMap, HashSet};

use librecompose_project_core::{
    BeatText, Capo, Command, Event, FrettedInstrument, FrettedNote, FrettedVibrato,
    InstrumentAssignment, LocalOffset, Measure, MeasureRef, NoteContent, NoteRef, PickStroke,
    Score, StringNumber, Timeline, TransitionKind, Transposition, Tuning, VoiceSlot, WrittenValue,
};

use super::selection::{Position, Scope, Selection, Targets, invalid_target};
use super::{
    MAX_BARS, MAX_CHORD_TONES, MAX_COMMANDS, MAX_NEW_IDS, check_tie_boundary, delete, limit,
    tie_boundary,
};
use crate::{Refusal, refuse, transitions};

#[derive(Debug)]
enum Instrument {
    Fretted {
        tuning: Tuning,
        capo: Capo,
        transposition: Transposition,
    },
    Pitched(Transposition),
}

impl Instrument {
    fn read(assignment: &InstrumentAssignment) -> Result<Self, Refusal> {
        match assignment {
            InstrumentAssignment::Fretted(instrument) => Ok(Self::Fretted {
                tuning: instrument.tuning().clone(),
                capo: instrument.capo(),
                transposition: instrument.transposition(),
            }),
            InstrumentAssignment::Pitched(instrument) => {
                Ok(Self::Pitched(instrument.transposition()))
            }
            InstrumentAssignment::Percussion(_) => Err(refuse(
                "beatUnsupportedInstrument",
                "Written passage transfers support fretted and pitched staves.",
            )),
        }
    }

    fn matches(&self, assignment: &InstrumentAssignment) -> Result<(), Refusal> {
        let compatible = match (self, assignment) {
            (
                Self::Fretted {
                    tuning,
                    capo,
                    transposition,
                },
                InstrumentAssignment::Fretted(target),
            ) => {
                tuning == target.tuning()
                    && *capo == target.capo()
                    && *transposition == target.transposition()
            }
            (Self::Pitched(transposition), InstrumentAssignment::Pitched(target)) => {
                *transposition == target.transposition()
            }
            _ => false,
        };
        if compatible {
            Ok(())
        } else {
            Err(refuse(
                "beatInstrumentMismatch",
                "Paste onto a compatible staff with the same instrument kind, transposition and, for strings, tuning and capo.",
            ))
        }
    }
}

#[derive(Debug)]
struct WrittenEvent {
    value: WrittenValue,
    notes: Vec<NoteContent>,
    tremolo_bar_vibrato: Option<FrettedVibrato>,
    pick_stroke: Option<PickStroke>,
    beat_text: Option<BeatText>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Tone {
    event: usize,
    tone: usize,
}

impl Tone {
    fn placed(self, first_command: usize) -> NoteRef {
        NoteRef::Placed {
            command: first_command + self.event,
            tone: self.tone,
        }
    }
}

/// A detached written passage. Links name chord tones by their order in the
/// capture. Every pasted event and note is allocated by the destination edit.
#[derive(Debug)]
pub(crate) struct Capture {
    instrument: Instrument,
    events: Vec<WrittenEvent>,
    ties: Vec<(Tone, Tone)>,
    transitions: Vec<(Tone, Tone, TransitionKind)>,
}

struct Placement {
    start: Position,
    end: Position,
}

impl Capture {
    pub(crate) fn count(&self) -> usize {
        self.events.len()
    }

    pub(super) fn read(selected: &Selection<'_>, score: &Score) -> Result<Self, Refusal> {
        let link_budget = MAX_COMMANDS
            .checked_sub(selected.events.len())
            .ok_or_else(limit)?;
        let instrument = Instrument::read(selected.scope.part.instrument())?;
        let mut new_ids = 0;
        for event in selected.events {
            if event.notes().len() > MAX_CHORD_TONES {
                return Err(refuse("beatChordLimit", "Copy at most 16 tones per chord."));
            }
            new_ids += 1 + event.notes().len();
            if new_ids > MAX_NEW_IDS {
                return Err(limit());
            }
        }
        let mut captured_ties = Vec::new();
        let mut captured_transitions = Vec::new();
        if !score.ties().is_empty() || !score.transitions().is_empty() {
            let membership: HashMap<_, _> = selected
                .events
                .iter()
                .enumerate()
                .flat_map(|(event, chord)| {
                    chord
                        .notes()
                        .iter()
                        .enumerate()
                        .map(move |(tone, note)| (note.id(), Tone { event, tone }))
                })
                .collect();
            for tie in score.ties() {
                match (membership.get(&tie.from()), membership.get(&tie.to())) {
                    (None, None) => {}
                    (Some(&from), Some(&to)) => {
                        if captured_ties.len() >= link_budget {
                            return Err(limit());
                        }
                        captured_ties.push((from, to));
                    }
                    _ => return Err(tie_boundary()),
                }
            }
            for link in score.transitions() {
                if let (Some(&from), Some(&to)) =
                    (membership.get(&link.from()), membership.get(&link.to()))
                {
                    if captured_ties.len() + captured_transitions.len() >= link_budget {
                        return Err(limit());
                    }
                    captured_transitions.push((from, to, link.kind()));
                }
            }
        }
        let events = selected
            .events
            .iter()
            .map(|event| WrittenEvent {
                value: event.written_value(),
                notes: event.notes().iter().map(|note| note.content()).collect(),
                tremolo_bar_vibrato: event.tremolo_bar_vibrato(),
                pick_stroke: event.pick_stroke(),
                beat_text: event.beat_text().cloned(),
            })
            .collect();
        Ok(Self {
            instrument,
            events,
            ties: captured_ties,
            transitions: captured_transitions,
        })
    }

    pub(super) fn paste(
        &self,
        targets: &Targets<'_>,
        timeline: &Timeline,
        scope: Scope<'_>,
        start: Position,
        range: Option<Selection<'_>>,
        replace: bool,
    ) -> Result<Vec<Command>, Refusal> {
        let deletion_budget = MAX_COMMANDS
            .checked_sub(self.events.len())
            .and_then(|remaining| remaining.checked_sub(self.ties.len()))
            .and_then(|remaining| remaining.checked_sub(self.transitions.len()))
            .ok_or_else(limit)?;
        if range
            .as_ref()
            .is_some_and(|selected| selected.start != start)
        {
            return Err(invalid_target());
        }
        self.instrument.matches(scope.part.instrument())?;
        // Both intervals start at the same exact position. Lay out the captured written values
        // by bar and compare the ends without summing across unrelated denominators.
        let layout = self.layout(targets, start)?;
        let end = layout.last().ok_or_else(invalid_target)?.end;
        if range.is_some_and(|selected| selected.end != end) {
            return Err(duration_mismatch());
        }
        self.check_fretted(targets, &scope, &layout)?;
        let occupied = covered(scope.events, targets.grid, start, end, deletion_budget)?;
        let ties = targets.score.ties();
        check_tie_boundary(occupied.iter().copied(), ties)?;
        transitions::check_boundary(occupied.iter().copied(), targets.score.transitions())?;
        self.check_ties(timeline, &layout)?;
        self.check_transitions(targets, timeline, &layout)?;
        if !occupied.is_empty() && !replace {
            return Err(refuse(
                "beatReplacementRequired",
                "Pasting here replaces written notes or rests. Confirm Replace contents to continue.",
            ));
        }

        let first = occupied.len();
        let mut commands = Vec::with_capacity(first + (MAX_COMMANDS - deletion_budget));
        commands.extend(occupied.into_iter().map(delete));
        for (event, at) in self.events.iter().zip(layout) {
            commands.push(Command::PlaceEvent {
                voice: targets.active,
                measure: MeasureRef::Existing(targets.grid[at.start.bar].id()),
                offset: at.start.onset,
                value: event.value,
                notes: event.notes.clone(),
                tremolo_bar_vibrato: event.tremolo_bar_vibrato,
                pick_stroke: event.pick_stroke,
                beat_text: event.beat_text.clone(),
            });
        }
        for &(from, to) in &self.ties {
            commands.push(Command::AddTie {
                from: from.placed(first),
                to: to.placed(first),
            });
        }
        for &(from, to, kind) in &self.transitions {
            commands.push(Command::SetTransition {
                from: from.placed(first),
                to: to.placed(first),
                kind: Some(kind),
            });
        }
        Ok(commands)
    }

    fn layout(&self, targets: &Targets<'_>, start: Position) -> Result<Vec<Placement>, Refusal> {
        let mut positions = Vec::with_capacity(self.events.len());
        let mut next = start;
        for event in &self.events {
            if next.bar - start.bar >= MAX_BARS {
                return Err(limit());
            }
            let bar = targets.grid.get(next.bar).ok_or_else(paste_fit)?;
            let end = next
                .onset
                .value()
                .checked_add(event.value.length().value())
                .and_then(|end| LocalOffset::new(end).ok())
                .filter(|end| end.value() <= bar.actual_length().value())
                .ok_or_else(paste_fit)?;
            let end = Position {
                bar: next.bar,
                onset: end,
            };
            positions.push(Placement { start: next, end });
            next = targets.after(end);
        }
        Ok(positions)
    }

    fn check_fretted(
        &self,
        targets: &Targets<'_>,
        scope: &Scope<'_>,
        layout: &[Placement],
    ) -> Result<(), Refusal> {
        let Some(instrument) = scope.part.instrument().fretted() else {
            return Ok(());
        };
        // Core checks string use in each part and measure across all its
        // ordinary voices. Index only the bounded set of new intervals.
        let mut placed = HashMap::<_, HashMap<_, Vec<_>>>::new();
        for (event, at) in self.events.iter().zip(layout) {
            for content in &event.notes {
                let NoteContent::Fretted(note) = *content else {
                    return Err(unplayable_stop());
                };
                check_stop(instrument, note)?;
                let measure = targets.grid[at.start.bar].id();
                let string = note.fingering().string();
                let intervals = placed
                    .entry(measure)
                    .or_default()
                    .entry(string)
                    .or_default();
                if intervals
                    .last()
                    .is_some_and(|span: &std::ops::Range<LocalOffset>| span.end > at.start.onset)
                {
                    return Err(string_conflict(string));
                }
                intervals.push(at.start.onset..at.end.onset);
            }
        }
        if placed.is_empty() {
            return Ok(());
        }
        for staff in scope.part.staves() {
            for voice in staff.voices() {
                if VoiceSlot::new(staff.id(), voice.number()) == targets.active {
                    // Events in this interval are either replaced or refused
                    // by the coverage check. Adjacent events do not overlap.
                    continue;
                }
                for event in voice.events() {
                    let position = event.position();
                    let Some(strings) = placed.get(&position.measure()) else {
                        continue;
                    };
                    for stop in event.notes().iter().filter_map(|note| note.fingering()) {
                        let string = stop.string();
                        let Some(intervals) = strings.get(&string) else {
                            continue;
                        };
                        let first = intervals.partition_point(|span| span.end <= position.offset());
                        if intervals
                            .get(first)
                            .is_some_and(|span| span.start < event.end())
                        {
                            return Err(string_conflict(string));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn check_ties(&self, timeline: &Timeline, layout: &[Placement]) -> Result<(), Refusal> {
        let grid = timeline.measures();
        let mut outgoing = HashSet::new();
        let mut incoming = HashSet::new();
        let mut form_pairs = None;
        for &(from, to) in &self.ties {
            let from_end = layout[from.event].end;
            let to_start = layout[to.event].start;
            let (from_bar, to_bar) = (grid[from_end.bar].id(), grid[to_start.bar].id());
            let across = from_end != to_start;
            if across {
                if from_end.onset.value() != grid[from_end.bar].actual_length().value()
                    || to_start.onset != LocalOffset::ZERO
                {
                    return Err(tie_fit());
                }
                // Only pairs between placed bars can affect these ties.
                let pairs = form_pairs.get_or_insert_with(|| {
                    let used: HashSet<_> =
                        layout.iter().map(|at| grid[at.start.bar].id()).collect();
                    timeline
                        .form()
                        .zip(timeline.form().skip(1))
                        .filter(|(from, to)| used.contains(from) && used.contains(to))
                        .collect::<HashSet<_>>()
                });
                if !pairs.contains(&(from_bar, to_bar)) {
                    return Err(tie_fit());
                }
            }
            if !outgoing.insert((from, across.then_some(to_bar)))
                || !incoming.insert((to, across.then_some(from_bar)))
            {
                return Err(tie_fit());
            }
        }
        Ok(())
    }

    fn check_transitions(
        &self,
        targets: &Targets<'_>,
        timeline: &Timeline,
        layout: &[Placement],
    ) -> Result<(), Refusal> {
        if self.transitions.is_empty() {
            return Ok(());
        }
        let visits = timeline.transition_visits().ok_or_else(transition_fit)?;
        for &(from, to, _) in &self.transitions {
            let source = &layout[from.event];
            let target = layout[to.event].start;
            if targets.after(source.end) != target
                || !visits.permits(
                    targets.grid[source.start.bar].id(),
                    targets.grid[target.bar].id(),
                )
            {
                return Err(transition_fit());
            }
        }
        Ok(())
    }
}

fn transition_fit() -> Refusal {
    refuse(
        "beatTransitionFit",
        "Keep each copied transition on consecutive beats that play together on every visit.",
    )
}

fn covered<'a>(
    events: &'a [Event],
    grid: &[Measure],
    start: Position,
    end: Position,
    budget: usize,
) -> Result<Vec<&'a Event>, Refusal> {
    let mut occupied = Vec::new();
    let bars = &grid[start.bar..=end.bar];
    for event in events {
        let position = event.position();
        let Some(bar) = bars.iter().position(|bar| bar.id() == position.measure()) else {
            continue;
        };
        let lower = if bar == 0 {
            start.onset
        } else {
            LocalOffset::ZERO
        };
        let upper = if bar == bars.len() - 1 {
            end.onset
        } else {
            LocalOffset::new(bars[bar].actual_length().value()).map_err(|_| paste_fit())?
        };
        if event.end() <= lower || position.offset() >= upper {
            continue;
        }
        if position.offset() < lower || event.end() > upper {
            return Err(refuse(
                "beatPartialOverlap",
                "The paste would split an existing written note or rest. Choose a different destination.",
            ));
        }
        if occupied.len() == budget {
            return Err(limit());
        }
        occupied.push(event);
    }
    Ok(occupied)
}

pub(super) fn check_stop(instrument: &FrettedInstrument, note: FrettedNote) -> Result<(), Refusal> {
    let stop = note.fingering();
    let fret = u16::from(instrument.capo().fret()) + u16::from(stop.fret().get());
    if fret > u16::from(instrument.highest_fret().get())
        || instrument
            .tuning()
            .open_strings()
            .get(usize::from(stop.string().get()) - 1)
            .is_none_or(|open| u16::from(open.midi()) + fret != u16::from(note.sounding().midi()))
    {
        return Err(unplayable_stop());
    }
    Ok(())
}

fn unplayable_stop() -> Refusal {
    refuse(
        "beatUnplayableStop",
        "These tones cannot keep their exact pitch and fingering on this fretboard.",
    )
}

fn string_conflict(string: StringNumber) -> Refusal {
    refuse(
        "beatStringConflict",
        format!(
            "Pasting here would make string {} play two tones at once.",
            string.get()
        ),
    )
}

fn duration_mismatch() -> Refusal {
    refuse(
        "beatDurationMismatch",
        "Select destination beats with exactly the copied length.",
    )
}

fn paste_fit() -> Refusal {
    refuse(
        "beatPasteFit",
        "The copied beats must fit within existing bars without splitting a written event.",
    )
}

fn tie_fit() -> Refusal {
    refuse(
        "beatTieFit",
        "The copied ties cannot keep their connections at this destination.",
    )
}
