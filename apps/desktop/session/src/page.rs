//! Projects a run of measures, and the places where the caret can stand.
//!
//! A projection holds no editable state. Empty time appears as `space` cells,
//! which keep room on the page and stand for nothing in the project.

use std::collections::{HashMap, HashSet};

use librecompose_project_core::{
    Clef, Command, Diagnostic, Event, HistoryPoint, InstrumentAssignment, KeySignature,
    LocalOffset, Measure, MeasureId, MeasurePosition, NoteId, NoteValue, Part, Project, Rational,
    RegionSpan, Score, SpelledPitch, Staff, StaffId, Step, TempoMap, TransitionKind, Transposition,
    TupletRatio, VoiceNumber, VoiceSlot, WrittenValue,
};

use crate::bar_context::{self, AtBar, StaffContext};
use crate::names::{Names, TransitionDestination};
use crate::protocol::{
    Articulation, BarView, Bend, CallError, CaretRequest, CaretStop, Cell, DynamicMark, Edge,
    Harmonic, Instrument, LadderStep, MeasureHead, Meter, MeterEdit, NoteView, OpenString, Page,
    PageRequest, PartView, Pitch, Refusal, ScoreWindow, StaffView, Stop, Vibrato, VoiceView, exact,
};

use crate::ties::{Ties, musicxml_tone};
use crate::{measures, scores, transitions};

/// A cell with its place in time.
struct TimedCell {
    onset: Rational,
    end: Rational,
    cell: Cell,
}

/// Where the request wants the caret.
#[derive(Clone, Copy)]
enum Wanted {
    At(Rational),
    Edge(Edge),
}

/// The validated request survives clamping and a temporarily absent bar.
enum RequestedCaret {
    WindowStart,
    InBar {
        number: usize,
        edge: Edge,
    },
    At {
        measure: MeasureId,
        onset: Rational,
        fallback: usize,
    },
}

/// The source slot and its row at acceptance, needed if a retry loses the lane.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Source {
    slot: VoiceSlot,
    row: usize,
    implicit_staff: bool,
}

impl Source {
    pub(crate) fn staff(self) -> StaffId {
        self.slot.staff()
    }

    fn repair(self, score: &Score) -> VoiceSlot {
        if score.voice(self.slot).is_some() {
            return self.slot;
        }

        // Empty staves still occupy rows in the written score.
        let (_, staff) = staves(score)
            .enumerate()
            .filter(|(_, staff)| !staff.voices().is_empty())
            .min_by_key(|(row, staff)| {
                (
                    staff.id() != self.slot.staff(),
                    self.row.abs_diff(*row),
                    *row,
                )
            })
            .expect("an editable score has at least one staff with a voice");
        first_voice(staff)
    }
}

fn staves(score: &Score) -> impl Iterator<Item = &Staff> {
    score.parts().iter().flat_map(Part::staves)
}

pub(crate) fn first_voice(staff: &Staff) -> VoiceSlot {
    let one = VoiceNumber::new(1).expect("voice 1 is valid");
    let voice = staff
        .voice(one)
        .or_else(|| staff.voices().first())
        .expect("a playable staff has a voice");
    VoiceSlot::new(staff.id(), voice.number())
}

/// A page request that this score can answer.
///
/// An action is applied only after its page request was read, so a mistake in
/// the request never hides that the music changed.
pub(crate) struct Wish {
    step: Rational,
    active: VoiceSlot,
    source: Source,
    requested_first: usize,
    requested_count: usize,
    requested_caret: RequestedCaret,
    window: Window,
}

impl Wish {
    /// Reads a request. The window moves when the caret would lie outside of
    /// it, so an answer always shows the caret. A previously projected bar
    /// that was deleted falls back to its old number for display only.
    pub(crate) fn read(
        project: &Project,
        names: &Names,
        request: &PageRequest,
    ) -> Result<Self, CallError> {
        Self::read_submit(project, names, request, None)
    }

    pub(crate) fn read_submit(
        project: &Project,
        names: &Names,
        request: &PageRequest,
        accepted_source: Option<Source>,
    ) -> Result<Self, CallError> {
        let step = WrittenValue::try_from(request.step)
            .map_err(|error| CallError::new("badValue", error.to_string()))?
            .length()
            .value();
        let score = project
            .score()
            .ok_or_else(|| CallError::new("noScore", "This project has no score."))?;
        let unknown_voice = || CallError::new("unknownVoice", "The staff has no such voice.");
        let staff = match &request.staff {
            Some(name) => names.staves.find(name).ok_or_else(|| unknown(name))?,
            None => score.parts()[0].staves()[0].id(),
        };
        let voice = VoiceNumber::new(request.voice).map_err(|_| unknown_voice())?;
        let requested = VoiceSlot::new(staff, voice);
        let source = if let Some(source) = accepted_source.filter(|source| {
            source.slot.voice() == voice
                && if request.staff.is_none() {
                    source.implicit_staff
                } else {
                    source.slot.staff() == staff
                }
                && score.voice(source.slot).is_none()
        }) {
            source
        } else {
            if score.voice(requested).is_none() {
                return Err(unknown_voice());
            }
            Source {
                slot: requested,
                row: staves(score)
                    .position(|own| own.id() == staff)
                    .expect("the staff of a live voice exists"),
                implicit_staff: request.staff.is_none(),
            }
        };
        let active = source.repair(score);
        let mut requested_caret = match &request.caret {
            None => RequestedCaret::WindowStart,
            Some(CaretRequest::InBar { number, onset }) => RequestedCaret::InBar {
                number: *number,
                edge: *onset,
            },
            Some(CaretRequest::At { measure, onset }) => {
                let id = names
                    .measures
                    .find(measure)
                    .ok_or_else(|| unknown(measure))?;
                let onset = exact(onset)
                    .filter(|onset| LocalOffset::new(*onset).is_ok())
                    .ok_or_else(|| CallError::new("badOnset", format!("{onset:?} is no onset.")))?;
                let fallback = *names
                    .measure_positions
                    .get(&id)
                    .ok_or_else(|| unknown(measure))?;
                RequestedCaret::At {
                    measure: id,
                    onset,
                    fallback,
                }
            }
        };
        let window = Window::resolve(
            project.timeline().measures(),
            request.first,
            request.count,
            &mut requested_caret,
        );
        Ok(Self {
            step,
            active,
            source,
            requested_first: request.first,
            requested_count: request.count,
            requested_caret,
            window,
        })
    }

    pub(crate) fn staff(&self) -> StaffId {
        self.active.staff()
    }

    pub(crate) fn active(&self) -> VoiceSlot {
        self.active
    }

    pub(crate) fn source(&self) -> Source {
        self.source
    }

    /// Editing requires the named source and a named caret inside the
    /// requested window before it follows, repairs or clamps that caret.
    pub(crate) fn authors_bar(&self, measures: &[Measure], index: usize) -> bool {
        let (first, count) =
            Window::bounds(measures.len(), self.requested_first, self.requested_count);
        !self.source.implicit_staff
            && self.source.slot == self.active
            && matches!(self.requested_caret, RequestedCaret::At { measure, .. }
                if measure == measures[index].id())
            && (first..first + count).contains(&index)
    }

    pub(crate) fn shows_note(
        &self,
        project: &Project,
        voice: VoiceSlot,
        measure: MeasureId,
    ) -> bool {
        voice == self.active
            && project.timeline().measures()
                [self.window.first..self.window.first + self.window.count]
                .iter()
                .any(|bar| bar.id() == measure)
    }

    pub(crate) fn activate(&mut self, voice: VoiceSlot) {
        self.active = voice;
    }

    pub(crate) fn tie_command(
        &self,
        project: &Project,
        from: NoteId,
        to: NoteId,
        enabled: bool,
    ) -> Result<Command, Refusal> {
        Ties::new(project, self.window.first, self.window.count).command(
            self.active,
            from,
            to,
            enabled,
        )
    }

    pub(crate) fn transition_command(
        &self,
        project: &Project,
        from: NoteId,
        destination: TransitionDestination,
        kind: Option<TransitionKind>,
    ) -> Result<Command, Refusal> {
        let first = self.window.first;
        let window = first..first + self.window.count;
        transitions::command(project, window, self.active, from, destination, kind)
    }

    /// Rebuilds the bounds and reports whether the original lane needed repair.
    pub(crate) fn reclamp(&mut self, project: &Project) -> bool {
        let score = project.score().expect("an editable project has a score");
        if score.voice(self.active).is_none() {
            self.active = self.source.repair(score);
        }
        self.window = Window::resolve(
            project.timeline().measures(),
            self.requested_first,
            self.requested_count,
            &mut self.requested_caret,
        );
        self.active != self.source.slot
    }

    /// Starts a completed bar action at its new written position.
    pub(crate) fn follow_bar(&mut self, project: &Project, number: usize) {
        self.window.wanted = Wanted::Edge(Edge::First);
        self.window.move_to(
            number
                .saturating_sub(1)
                .min(project.timeline().measures().len() - 1),
        );
    }

    pub(crate) fn follow_history(
        &mut self,
        project: &Project,
        region: &[RegionSpan],
        points: &[HistoryPoint],
    ) {
        let Some(score) = project.score() else { return };
        let measures: HashMap<_, _> = project
            .timeline()
            .measures()
            .iter()
            .enumerate()
            .map(|(index, measure)| (measure.id(), index))
            .collect();
        let visible = self.window.first..self.window.first + self.window.count;
        let rank = |voice: VoiceSlot| (voice != self.active, voice.staff() != self.active.staff());
        let target = |voice, position: MeasurePosition, tie| {
            let bar = *measures.get(&position.measure())?;
            score.voice(voice)?;
            Some((
                voice,
                bar,
                position.offset(),
                tie && visible.contains(&bar) && voice == self.active,
            ))
        };
        let notes = region.iter().filter_map(|span| {
            target(
                span.voice,
                MeasurePosition::new(span.measure, span.start),
                false,
            )
        });
        let markings = points.iter().filter_map(|point| {
            let (voice, position, tie) = match *point {
                HistoryPoint::Tie(voice, position) => (voice, position, true),
                HistoryPoint::Voice(voice, position) => (voice, position, false),
                HistoryPoint::Staff(staff, position) => {
                    let voice = if staff == self.active.staff() {
                        self.active
                    } else {
                        let found = staves(score)
                            .find(|own| own.id() == staff && !own.voices().is_empty())?;
                        first_voice(found)
                    };
                    (voice, position, false)
                }
                HistoryPoint::Timeline(position) => (self.active, position, false),
            };
            target(voice, position, tie)
        });
        if let Some((voice, bar, onset, keep_visible)) = notes
            .chain(markings)
            .min_by_key(|&(voice, _, _, visible)| (rank(voice), !visible))
            && !keep_visible
        {
            self.active = voice;
            self.window.wanted = Wanted::At(onset.value());
            self.window.move_to(bar);
        }
    }
}

/// One resolved view of the current grid.
struct Window {
    first: usize,
    count: usize,
    caret_bar: usize,
    wanted: Wanted,
}

impl Window {
    fn bounds(measures: usize, first: usize, count: usize) -> (usize, usize) {
        let count = count.clamp(1, measures);
        (first.saturating_sub(1).min(measures - count), count)
    }

    fn resolve(
        measures: &[Measure],
        first: usize,
        count: usize,
        caret: &mut RequestedCaret,
    ) -> Self {
        let (first, count) = Self::bounds(measures.len(), first, count);
        let (bar, wanted) = match caret {
            RequestedCaret::WindowStart => (first, Wanted::Edge(Edge::First)),
            RequestedCaret::InBar { number, edge } => {
                (number.saturating_sub(1), Wanted::Edge(*edge))
            }
            RequestedCaret::At {
                measure,
                onset,
                fallback,
            } => {
                if let Some(bar) = measures.iter().position(|bar| bar.id() == *measure) {
                    *fallback = bar;
                    (bar, Wanted::At(*onset))
                } else {
                    (*fallback, Wanted::Edge(Edge::First))
                }
            }
        };
        let mut window = Self {
            first,
            count,
            caret_bar: first,
            wanted,
        };
        window.move_to(bar.min(measures.len() - 1));
        window
    }

    /// Moves the window only as far as the caret needs it.
    fn move_to(&mut self, bar: usize) {
        self.caret_bar = bar;
        self.first = self
            .first
            .min(bar)
            .max((bar + 1).saturating_sub(self.count));
    }
}

/// Projects the requested measures and resolves the caret.
pub(crate) fn page(
    project: &Project,
    names: &mut Names,
    wish: &Wish,
    last_operation: Option<String>,
    can_undo: bool,
    can_redo: bool,
) -> Page {
    let Wish {
        step,
        active,
        window:
            Window {
                first,
                count,
                caret_bar,
                wanted,
            },
        ..
    } = *wish;
    let measures = project.timeline().measures();
    let window = &measures[first..first + count];
    let order = bar_context::measure_order(measures);
    let repeats = crate::repeats::project(project, &order, first..first + count);
    let context_eligible = measures::structural_score(project).is_ok();
    let meter_mode = context_eligible.then(|| bar_context::meter_mode(project.timeline()));
    let window_ids: HashSet<MeasureId> = window.iter().map(Measure::id).collect();
    let ties = Ties::new(project, first, count);
    let mut notes = note_views(project, names, &window_ids, &ties);
    let cross_bar_sources = transitions::project(project, first..first + count, names, &mut notes);
    let mut stops = Vec::new();
    let mut parts = Vec::new();
    for part in project.score().map_or(&[][..], |score| score.parts()) {
        let mut staves = Vec::new();
        for source in part.staves() {
            let context = StaffContext::new(&order, part.instrument(), source, context_eligible);
            let mut dynamics = HashMap::<MeasureId, Vec<DynamicMark>>::new();
            for mark in source.dynamics() {
                let position = mark.position();
                if window_ids.contains(&position.measure()) {
                    dynamics
                        .entry(position.measure())
                        .or_default()
                        .push(DynamicMark {
                            onset: position.offset().value().to_string(),
                            voice: mark.voice_scope().map(VoiceNumber::get),
                            level: mark.dynamic(),
                        });
                }
            }
            let mut bars = Vec::new();
            for (offset, measure) in window.iter().enumerate() {
                let mut voices = Vec::new();
                for voice in source.voices() {
                    let slot = VoiceSlot::new(source.id(), voice.number());
                    let events = voice
                        .events()
                        .iter()
                        .filter(|event| event.position().measure() == measure.id());
                    let (cells, has_gap) = cells(project, names, slot, measure, events, &notes);
                    if slot == active {
                        let bar = first + offset;
                        let keep = match wanted {
                            Wanted::At(onset) if bar == caret_bar => Some(onset),
                            _ => None,
                        };
                        names.measure_positions.insert(measure.id(), bar);
                        let name = names.measures.name(measure.id());
                        stops.extend(caret_stops(&cells, step, keep).into_iter().map(|stop| {
                            CaretStop {
                                measure: name.clone(),
                                number: bar + 1,
                                beat: beat(&stop.onset, measure),
                                ..stop
                            }
                        }));
                    }
                    voices.push(VoiceView {
                        voice: voice.number().get(),
                        cell_count: cells.len(),
                        has_gap,
                        cells: cells.into_iter().map(|timed| timed.cell).collect(),
                    });
                }
                bars.push(bar_view(
                    names,
                    part.instrument(),
                    measure,
                    context.at(measure.id(), first + offset),
                    meter_mode.filter(|_| measures::complete_meter(measure).is_some()),
                    voices,
                    dynamics.remove(&measure.id()).unwrap_or_default(),
                ));
            }
            staves.push(StaffView {
                staff: names.staves.name(source.id()),
                bars,
            });
        }
        parts.push(PartView {
            part: names.parts.name(part.id()),
            instrument: instrument(part.instrument()),
            staves,
        });
    }
    // Every bar has a place at its start, so the caret always finds one.
    let caret = resolve(&stops, caret_bar + 1, wanted).unwrap_or(0);
    Page {
        last_operation,
        song_metadata: project.song_metadata().into(),
        project: None,
        tabbed: None,
        scratch_dirty: None,
        clipboard: None,
        constant_quarter_tempo: constant_quarter_tempo(project.timeline().tempo()),
        score: ScoreWindow {
            session: names.session.clone(),
            revision: project.revision().get().to_string(),
            measure_count: measures.len(),
            measures: window
                .iter()
                .enumerate()
                .map(|(offset, measure)| MeasureHead {
                    measure: names.measures.name(measure.id()),
                    number: first + offset + 1,
                    meter: measure.time_signature().map(|meter| Meter {
                        beats: meter.numerator(),
                        unit: meter.denominator(),
                    }),
                    section: project
                        .timeline()
                        .section_label(measure.id())
                        .map(|label| label.as_str().to_owned()),
                    actual_length: cross_bar_sources
                        .contains(&measure.id())
                        .then(|| measure.actual_length().value().to_string()),
                })
                .collect(),
            parts,
            tie_editing_unavailable: !ties.editable(),
            repeat_sections: repeats.sections,
            repeat_editing: repeats.editing,
            nonlinear_form: repeats.nonlinear_form,
        },
        staff: names.staves.name(active.staff()),
        voice: active.voice().get(),
        stops,
        caret,
        can_undo,
        can_redo,
        undo_history_truncated: false,
    }
}

fn constant_quarter_tempo(tempo: &TempoMap) -> Option<String> {
    let (initial, remaining) = tempo.changes().split_first()?;
    let quarter_rate = initial.mark().quarters_per_minute();
    remaining
        .iter()
        .all(|change| change.mark().quarters_per_minute() == quarter_rate)
        .then(|| quarter_rate.to_string())
}

pub(crate) fn unknown(name: &str) -> CallError {
    CallError::new(
        "unknownName",
        format!("This session never issued the name {name:?}."),
    )
}

/// Returns the index of the wanted stop, or of the last one before it. An
/// onset inside of a note leads to that note.
fn resolve(stops: &[CaretStop], number: usize, wanted: Wanted) -> Option<usize> {
    let mut bar = stops
        .iter()
        .enumerate()
        .filter(|(_, stop)| stop.number == number);
    match wanted {
        Wanted::Edge(Edge::First) => bar.next(),
        Wanted::Edge(Edge::Last) => bar.next_back(),
        Wanted::At(onset) => {
            bar.rfind(|(_, stop)| exact(&stop.onset).is_some_and(|at| at <= onset))
        }
    }
    .map(|(index, _)| index)
}

/// Describes every note of the window, with the findings that concern it.
fn note_views(
    project: &Project,
    names: &mut Names,
    window: &HashSet<MeasureId>,
    ties: &Ties<'_>,
) -> HashMap<NoteId, (MeasureId, NoteView)> {
    let candidates = ties.candidates();
    let mut findings: HashMap<NoteId, Vec<String>> = HashMap::new();
    for diagnostic in project.diagnostics() {
        for note in diagnostic.notes() {
            findings.entry(note).or_default().push(finding(diagnostic));
        }
    }
    let mut visible = Vec::new();
    let mut fretted_tones = HashMap::new();
    let destinations: HashSet<_> = candidates.values().copied().collect();
    for note in project.describe_notes() {
        if (ties.is_endpoint(note.note) || destinations.contains(&note.note))
            && let Some(tone) = musicxml_tone(&note)
        {
            fretted_tones.insert(note.note, tone);
        }
        if window.contains(&note.position.measure()) {
            visible.push(note);
        }
    }
    visible
        .into_iter()
        .map(|note| {
            let tie_from = ties.from(note.note);
            let tie_to = ties.to(note.note);
            let candidate = candidates.get(&note.note).copied();
            let limited = |partner: Option<NoteId>| {
                musicxml_tone(&note)
                    .zip(partner.and_then(|id| fretted_tones.get(&id)))
                    .is_some_and(|(own, other)| own != *other)
            };
            let view = NoteView {
                note: names.notes.name(note.note),
                written: note.written().map(Pitch::from),
                sounding: note.sounding().map(Pitch::from),
                midi: note.midi(),
                stop: note.fingering().map(|fingering| Stop {
                    string: fingering.string().get(),
                    fret: fingering.fret().get(),
                }),
                let_ring: note.let_ring(),
                palm_mute: note.palm_mute(),
                articulation: note.articulation().map(Articulation::from),
                harmonic: note.harmonic().map(Harmonic::from),
                vibrato: note.vibrato().map(Vibrato::from),
                bend: note.bend().map(Bend::from),
                tie_from: tie_from.map(|id| names.notes.name(id)),
                tie_to: tie_to.map(|id| names.notes.name(id)),
                tie_endpoint: tie_from.is_none() && tie_to.is_none() && ties.is_endpoint(note.note),
                tie_candidate: candidate.map(|id| names.notes.name(id)),
                tie_music_xml_incoming_limited: limited(tie_from),
                tie_music_xml_outgoing_limited: limited(tie_to.or(candidate)),
                transition_from: None,
                transition_to: None,
                transition_candidate: None,
                percussion: note.percussion().map(|(_, name)| name.to_owned()),
                diagnostics: findings.remove(&note.note).unwrap_or_default(),
            };
            (note.note, (note.position.measure(), view))
        })
        .collect()
}

fn finding(diagnostic: &Diagnostic) -> String {
    match diagnostic {
        Diagnostic::FingeringConflict { .. } => "This string and fret sound another pitch.",
        Diagnostic::FretOutOfRange { .. } => "This fret lies past the end of the neck.",
        Diagnostic::StringConflict { .. } => "One string cannot sound two notes at once.",
        Diagnostic::UnmappedPercussionSound { .. } => "This drum sound has no MIDI note.",
        _ => "This cannot be played as written.",
    }
    .to_owned()
}

/// Lists the events of one voice in one measure and the empty time between
/// them, with the result of the core gap check when the projection completes.
fn cells<'a>(
    project: &Project,
    names: &mut Names,
    slot: VoiceSlot,
    measure: &Measure,
    events: impl Iterator<Item = &'a Event>,
    notes: &HashMap<NoteId, (MeasureId, NoteView)>,
) -> (Vec<TimedCell>, Option<bool>) {
    let mut cells: Vec<TimedCell> = events
        .map(|event| {
            let onset = event.position().offset().value();
            let name = names.events.name(event.id());
            let value = event.written_value().into();
            let cell = if event.is_rest() {
                Cell::Rest {
                    event: name,
                    onset: onset.to_string(),
                    value,
                }
            } else {
                Cell::Notes {
                    event: name,
                    onset: onset.to_string(),
                    value,
                    notes: event
                        .notes()
                        .iter()
                        .filter_map(|note| notes.get(&note.id()).map(|(_, view)| view.clone()))
                        .collect(),
                    tremolo_bar_vibrato: event.tremolo_bar_vibrato().map(Vibrato::from),
                    pick_stroke: event.pick_stroke().map(Into::into),
                    beat_text: event.beat_text().cloned(),
                }
            };
            TimedCell {
                onset,
                end: event.end().value(),
                cell,
            }
        })
        .collect();
    let gaps = project.measure_gaps(slot, measure.id());
    let mut has_gap = gaps.as_ref().map(|gaps| !gaps.is_empty());
    for gap in gaps.unwrap_or_default() {
        let projected = visit_spaces(gap.start.value(), gap.end.value(), |onset, end, value| {
            cells.push(TimedCell {
                onset,
                end,
                cell: Cell::Space {
                    onset: onset.to_string(),
                    value: value.into(),
                },
            });
            Some(())
        });
        if projected.is_none() {
            has_gap = None;
        }
    }
    cells.sort_by_key(|cell| cell.onset);
    (cells, has_gap)
}

/// Cuts empty time at every quarter note so a blank bar keeps even room.
/// The visitor can stop the split before collecting more cells.
pub(crate) fn visit_spaces(
    start: Rational,
    end: Rational,
    mut visit: impl FnMut(Rational, Rational, WrittenValue) -> Option<()>,
) -> Option<()> {
    const VALUES: [NoteValue; 6] = [
        NoteValue::Quarter,
        NoteValue::Eighth,
        NoteValue::Sixteenth,
        NoteValue::ThirtySecond,
        NoteValue::SixtyFourth,
        SHORTEST_SPACE,
    ];
    let quarter = Rational::new(1, 1).ok()?;
    let mut from = start;
    while from < end {
        let beat = next(from, quarter)?;
        let until = beat.min(end);
        let mut at = from;
        for value in VALUES
            .iter()
            .filter_map(|base| WrittenValue::new(*base, 0).ok())
        {
            while let Some(after) = at
                .checked_add(value.length().value())
                .filter(|after| *after <= until)
            {
                visit(at, after, value)?;
                at = after;
            }
        }
        if at < until {
            // The caret uses exact endpoints even when the remaining space has
            // no exact written value and the drawing needs a placeholder.
            let value = space_remainder(at, until).unwrap_or_else(|| {
                WrittenValue::new(SHORTEST_SPACE, 0).expect("an undotted value is valid")
            });
            visit(at, until, value)?;
        }
        from = until;
    }
    Some(())
}

const SHORTEST_SPACE: NoteValue = NoteValue::HundredTwentyEighth;

/// Expresses a small remainder as a fraction of a 128th note, for drawing.
fn space_remainder(start: Rational, end: Rational) -> Option<WrittenValue> {
    let negative_start = Rational::new(-start.numerator(), start.denominator()).ok()?;
    let length = end.checked_add(negative_start)?;
    let ratio = length.checked_mul(Rational::new(32, 1).ok()?)?;
    let actual = u16::try_from(ratio.denominator()).ok()?;
    let normal = u16::try_from(ratio.numerator()).ok()?;
    let ratio = TupletRatio::new(actual, normal).ok()?;
    WrittenValue::with_tuplet(SHORTEST_SPACE, 0, ratio).ok()
}

/// Returns the first multiple of `unit` after `at`.
fn next(at: Rational, unit: Rational) -> Option<Rational> {
    let (numerator, denominator) = grid_ratio(at, unit);
    let whole = numerator.div_euclid(denominator);
    Rational::new(i64::try_from(whole + 1).ok()?, 1)
        .ok()?
        .checked_mul(unit)
}

/// Keeps `at / unit` wide until division by the positive grid unit. The
/// intermediate ratio can exceed `Rational` even for small musical positions.
fn grid_ratio(at: Rational, unit: Rational) -> (i128, i128) {
    debug_assert!(unit.numerator() > 0);
    (
        i128::from(at.numerator()) * i128::from(unit.denominator()),
        i128::from(at.denominator()) * i128::from(unit.numerator()),
    )
}

/// Lists the places for the caret in one bar.
///
/// Every event is one place. Empty time has a place where it begins, at every
/// multiple of the input duration, and at `keep`, where the caret stands
/// already, so that a longer input duration does not move it.
fn caret_stops(cells: &[TimedCell], step: Rational, keep: Option<Rational>) -> Vec<CaretStop> {
    let mut stops = Vec::new();
    let mut gap_starts = true;
    for (index, timed) in cells.iter().enumerate() {
        let event = match &timed.cell {
            Cell::Notes { event, .. } | Cell::Rest { event, .. } => Some(event.clone()),
            Cell::Space { .. } => None,
        };
        let mut onsets = Vec::new();
        if event.is_some() {
            onsets.push(timed.onset);
            gap_starts = true;
        } else {
            let inside = |at: &Rational| *at >= timed.onset && *at < timed.end;
            if gap_starts || is_multiple(timed.onset, step) {
                onsets.push(timed.onset);
            }
            gap_starts = false;
            let mut at = next(timed.onset, step);
            while let Some(onset) = at.filter(inside) {
                onsets.push(onset);
                at = next(onset, step);
            }
            if let Some(keep) = keep.filter(inside)
                && !onsets.contains(&keep)
            {
                onsets.push(keep);
                onsets.sort();
            }
        }
        stops.extend(onsets.into_iter().map(|onset| CaretStop {
            measure: String::new(),
            number: 0,
            onset: onset.to_string(),
            beat: String::new(),
            cell: index,
            within: share(onset, timed),
            event: event.clone(),
        }));
    }
    stops
}

/// Counts beats from 1 in the unit of the meter, such as `4 1/2` for the
/// second half of the last beat in 4/4.
fn beat(onset: &str, measure: &Measure) -> String {
    let unit = measure
        .time_signature()
        .map_or(4, |meter| i64::from(meter.denominator()));
    let beats = exact(onset)
        .zip(Rational::new(unit, 4).ok())
        .and_then(|(onset, unit)| onset.checked_mul(unit));
    let Some((beats, whole)) =
        beats.and_then(|beats| Some((beats, i64::try_from(beats.denominator()).ok()?)))
    else {
        return onset.to_owned();
    };
    let count = beats.numerator() / whole + 1;
    match beats.numerator() % whole {
        0 => count.to_string(),
        rest => format!("{count} {rest}/{whole}"),
    }
}

fn is_multiple(at: Rational, unit: Rational) -> bool {
    let (numerator, denominator) = grid_ratio(at, unit);
    numerator % denominator == 0
}

/// How far an onset lies into its cell. Only drawing uses this number.
#[expect(
    clippy::cast_precision_loss,
    reason = "a position on the screen needs no exact value"
)]
fn share(onset: Rational, timed: &TimedCell) -> f64 {
    let distance = |end: Rational| {
        // Subtract before converting so near-equal endpoints remain distinct.
        let numerator = i128::from(end.numerator()) * i128::from(timed.onset.denominator())
            - i128::from(timed.onset.numerator()) * i128::from(end.denominator());
        numerator as f64 / end.denominator() as f64
    };
    (distance(onset) / distance(timed.end)).min(1.0 - f64::EPSILON / 2.0)
}

fn bar_view(
    names: &mut Names,
    instrument: &InstrumentAssignment,
    measure: &Measure,
    context: AtBar,
    meter_edit: Option<MeterEdit>,
    voices: Vec<VoiceView>,
    dynamics: Vec<DynamicMark>,
) -> BarView {
    BarView {
        measure: names.measures.name(measure.id()),
        clef: context.clef.into(),
        written_key: context.key.map_or(0, KeySignature::fifths),
        meter_edit,
        key_edit: context.key_edit,
        clef_edit: context.clef_edit,
        explicit_key: context.explicit_key,
        explicit_clef: context.explicit_clef,
        inherited_key: context.inherited_key,
        inherited_clef: context.inherited_clef.map(Into::into),
        ladder: ladder(instrument, context.clef, context.key),
        voices,
        dynamics,
    }
}

/// Counts the steps of the scale from C0, so that neighbours differ by one.
fn height(pitch: SpelledPitch) -> i32 {
    i32::from(pitch.octave()) * 7
        + STEPS
            .iter()
            .position(|step| *step == pitch.step())
            .unwrap_or(0) as i32
}

const STEPS: [Step; 7] = [
    Step::C,
    Step::D,
    Step::E,
    Step::F,
    Step::G,
    Step::A,
    Step::B,
];

/// Lists the written pitch of each place on the staff under the key.
///
/// A fretted instrument gets the places it can play. Others get the staff and
/// some ledger lines on both sides. Percussion has no pitches.
fn ladder(
    instrument: &InstrumentAssignment,
    clef: Clef,
    key: Option<KeySignature>,
) -> Vec<LadderStep> {
    // The written pitch on the bottom line, as steps from C0. An octave clef
    // changes what sounds, and the core has that in the transposition.
    let bottom = match clef {
        Clef::Treble | Clef::TrebleOctaveDown => 4 * 7 + 2,
        Clef::Bass | Clef::BassOctaveDown => 2 * 7 + 4,
        Clef::Alto => 3 * 7 + 3,
        Clef::Tenor => 3 * 7 + 1,
        Clef::Percussion => return Vec::new(),
    };
    let Some(key) = key.or_else(|| KeySignature::new(0).ok()) else {
        return Vec::new();
    };
    let standard_bass = scores::is_standard_bass(instrument);
    let mut endpoints = [None, None];
    let (low, high) = match instrument.fretted() {
        None => (bottom - 10, bottom + 18),
        Some(fretted) => {
            let written = |midi: u8| {
                let sounding = key.spell(midi)?;
                fretted.transposition().written_from_sounding(sounding)
            };
            let open = fretted
                .tuning()
                .open_strings()
                .iter()
                .map(|open| open.midi());
            let lowest = open
                .clone()
                .min()
                .and_then(|open| written(open.checked_add(fretted.capo().fret())?));
            let highest = open
                .max()
                .and_then(|open| written(open.checked_add(fretted.highest_fret().get())?));
            if standard_bass
                || fretted.capo().fret() != 0
                || (fretted.is_electric_guitar()
                    && fretted.transposition() == Transposition::OCTAVE_DOWN)
            {
                endpoints = [lowest, highest];
            }
            (
                lowest.map_or(bottom, height),
                highest.map_or(bottom + 8, height),
            )
        }
    };
    (low..=high)
        .filter_map(|position| {
            let step = STEPS[usize::try_from(position.rem_euclid(7)).ok()?];
            let octave = i8::try_from(position.div_euclid(7)).ok()?;
            let in_key = SpelledPitch::new(step, key.alteration_of(step), octave).ok();
            // A signature accidental can step above the top fret or hide
            // a lower open pitch at the same place. Keep that stop reachable.
            // Preserve the existing uncapped electric spelling rule.
            let endpoint = endpoints
                .into_iter()
                .flatten()
                .find(|pitch| height(*pitch) == position);
            let pitch = match endpoint {
                Some(endpoint) => in_key
                    .filter(|pitch| {
                        instrument.fretted().is_some_and(|fretted| {
                            let sounding = fretted.transposition().sounding_from_written(*pitch);
                            if fretted.capo().fret() == 0 && !standard_bass {
                                pitch.midi() <= endpoint.midi() && sounding.is_some()
                            } else {
                                sounding.is_some_and(|sounding| {
                                    !fretted.fingerings_for(sounding.midi()).is_empty()
                                })
                            }
                        })
                    })
                    .unwrap_or(endpoint),
                None => in_key?,
            };
            Some(LadderStep {
                place: position - bottom,
                pitch: pitch.into(),
            })
        })
        .collect()
}

fn instrument(assignment: &InstrumentAssignment) -> Instrument {
    match assignment {
        InstrumentAssignment::Fretted(fretted) => Instrument::Fretted {
            strings: fretted
                .tuning()
                .open_strings()
                .iter()
                .enumerate()
                .map(|(index, open)| OpenString {
                    string: index + 1,
                    open: (*open).into(),
                    midi: open.midi(),
                })
                .collect(),
            capo: fretted.capo().fret(),
            highest_fret: fretted.highest_fret().get(),
            electric_guitar: fretted.is_electric_guitar(),
            standard_bass: scores::is_standard_bass(assignment),
        },
        InstrumentAssignment::Pitched(_) => Instrument::Pitched,
        InstrumentAssignment::Percussion(_) => Instrument::Percussion,
    }
}

#[cfg(test)]
mod tests {
    use librecompose_project_core::{PerformancePosition, TempoChange, TempoMark};
    use serde_json::{Value, json};

    use super::*;
    use crate::{Host, ScoreChoice};

    #[test]
    fn lane_repair_measures_distance_in_written_rows_and_breaks_ties_earlier() {
        use librecompose_project_core::{Capo, PartId, Voice};

        let staff = |id, numbers: &[u8]| {
            Staff::new(
                StaffId::new(id).unwrap(),
                numbers
                    .iter()
                    .map(|number| Voice::new(VoiceNumber::new(*number).unwrap(), []).unwrap()),
            )
            .unwrap()
        };
        let empty = staff(3, &[]);
        let left = staff(2, &[3]);
        let right = staff(4, &[2, 1]);
        let guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
        let score = Score::new([
            Part::new(
                PartId::new(10).unwrap(),
                guitar.clone(),
                [staff(1, &[]), left.clone()],
            )
            .unwrap(),
            Part::new(
                PartId::new(11).unwrap(),
                guitar,
                [empty.clone(), right.clone()],
            )
            .unwrap(),
        ])
        .unwrap();
        let slot = |staff, voice| VoiceSlot::new(staff, VoiceNumber::new(voice).unwrap());
        let lost = Source {
            slot: slot(empty.id(), 2),
            row: 2,
            implicit_staff: false,
        };
        assert_eq!(lost.repair(&score), slot(left.id(), 3));

        let absent = Source {
            slot: slot(StaffId::new(5).unwrap(), 2),
            row: 3,
            ..lost
        };
        assert_eq!(absent.repair(&score), slot(right.id(), 1));

        let exact = Source {
            slot: slot(right.id(), 2),
            ..lost
        };
        assert_eq!(exact.repair(&score), slot(right.id(), 2));
    }

    #[test]
    fn extreme_key_signatures_keep_the_electric_midi_endpoints_reachable() {
        use librecompose_project_core::{Alteration, Capo, Fret, FrettedInstrument, Tuning};

        let c = SpelledPitch::new(Step::C, Alteration::Natural, -1).unwrap();
        let g = SpelledPitch::new(Step::G, Alteration::Natural, 6).unwrap();
        let tuning = Tuning::new([c, g, g, g, g, g]).unwrap();
        let electric = FrettedInstrument::electric_guitar(
            tuning.clone(),
            Fret::new(24),
            Capo::NONE,
            Transposition::OCTAVE_DOWN,
        )
        .unwrap();
        let generic = FrettedInstrument::guitar(tuning, Fret::new(24), Capo::NONE).unwrap();

        for (fifths, place, step, octave) in [(-7, -30, Step::C, 0), (7, 37, Step::G, 9)] {
            let key = Some(KeySignature::new(fifths).unwrap());
            let steps = |guitar| {
                ladder(
                    &InstrumentAssignment::Fretted(guitar),
                    Clef::TrebleOctaveDown,
                    key,
                )
            };
            let expected = SpelledPitch::new(step, Alteration::Natural, octave).unwrap();
            let projected = steps(electric.clone());
            assert_eq!(
                projected
                    .iter()
                    .find(|entry| entry.place == place)
                    .unwrap()
                    .pitch,
                expected.into()
            );
            assert!(
                steps(generic.clone())
                    .iter()
                    .find(|entry| entry.place == place)
                    .is_none_or(|entry| entry.pitch != expected.into())
            );
        }
    }

    #[test]
    fn read_reports_projected_cells_and_gaps_for_a_filled_pickup_and_partial_bar() {
        use librecompose_project_core::{
            EventId, MeasurePosition, Score, Staff, TimeSignature, Timeline, Voice,
        };

        let blank = scores::project(ScoreChoice::Guitar).unwrap();
        let source = &blank.score().unwrap().parts()[0];
        let [first, second, ..] = blank.timeline().measures() else {
            panic!("the score must have at least two measures");
        };
        let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
        let pickup = Measure::pickup(
            first.id(),
            quarter.length(),
            TimeSignature::new(4, 4).unwrap(),
        )
        .unwrap();
        let written = [first, second]
            .into_iter()
            .enumerate()
            .map(|(index, measure)| {
                Event::rest(
                    EventId::new((index + 1) as u128).unwrap(),
                    MeasurePosition::new(measure.id(), LocalOffset::ZERO),
                    quarter,
                )
                .unwrap()
            });
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), written).unwrap();
        let staff = Staff::new(source.staves()[0].id(), [voice]).unwrap();
        let part = Part::new(source.id(), source.instrument().clone(), [staff]).unwrap();
        let timeline = Timeline::new([pickup, *second]).unwrap();
        let project =
            Project::new(blank.id(), timeline, Some(Score::new([part]).unwrap())).unwrap();
        let request = json!({
            "first": 1, "count": 2, "voice": 1,
            "step": {"base": "quarter", "dots": 0, "tuplet": null}
        });
        let mut host = Host::default();
        let initial = host
            .open_project(project, &serde_json::from_value(request.clone()).unwrap())
            .unwrap();
        let read = json!({"call": "read", "session": initial.score.session, "page": request});
        let answer: Value = serde_json::from_str(&host.answer(&read.to_string())).unwrap();
        let bars = &answer["ok"]["score"]["parts"][0]["staves"][0]["bars"];
        for (index, (has_gap, kinds)) in [
            (false, &["rest"][..]),
            (true, &["rest", "space", "space", "space"][..]),
        ]
        .into_iter()
        .enumerate()
        {
            let voice = &bars[index]["voices"][0];
            assert_eq!(voice["cellCount"], kinds.len());
            assert_eq!(voice["hasGap"], has_gap);
            let projected: Vec<_> = voice["cells"]
                .as_array()
                .unwrap()
                .iter()
                .map(|cell| cell["kind"].as_str().unwrap())
                .collect();
            assert_eq!(projected, kinds);
        }
    }

    #[test]
    fn page_reports_exact_quarter_tempo_without_changing_score_or_history() {
        let half = TempoMark::new(
            WrittenValue::new(NoteValue::Half, 0).unwrap(),
            Rational::new(60, 1).unwrap(),
        )
        .unwrap();
        let fractional = TempoMark::quarter(Rational::new(721, 6).unwrap()).unwrap();
        let origin = PerformancePosition::ORIGIN;
        let later = PerformancePosition::new(Rational::new(28, 1).unwrap());
        let map = |first, second| {
            TempoMap::new([
                TempoChange::new(origin, first),
                TempoChange::new(later, second),
            ])
            .unwrap()
        };
        let blank = scores::project(ScoreChoice::Guitar).unwrap();
        let request = json!({
            "first": 1, "count": 1, "voice": 1,
            "step": {"base": "quarter", "dots": 0, "tuplet": null}
        });

        for (tempo, expected) in [
            (TempoMap::constant(half), json!("120")),
            (TempoMap::constant(fractional), json!("721/6")),
            (map(half, TempoMark::DEFAULT), json!("120")),
            (map(half, fractional), Value::Null),
        ] {
            let project = Project::new(
                blank.id(),
                blank.timeline().clone().with_tempo(tempo),
                blank.score().cloned(),
            )
            .unwrap();
            let mut host = Host::default();
            let initial = host
                .open_project(
                    project.clone(),
                    &serde_json::from_value(request.clone()).unwrap(),
                )
                .unwrap();
            let read = json!({"call": "read", "session": initial.score.session, "page": request});
            let answer: Value = serde_json::from_str(&host.answer(&read.to_string())).unwrap();
            let page = &answer["ok"];
            assert_eq!(page.get("constantQuarterTempo"), Some(&expected));
            assert_eq!(page["score"]["revision"], initial.score.revision);
            assert_eq!(page["lastOperation"], Value::Null);
            assert_eq!(page["canUndo"], false);
            assert_eq!(page["canRedo"], false);
            assert_eq!(
                host.session(&initial.score.session).unwrap().snapshot(),
                &project
            );
        }
    }
}
