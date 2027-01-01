//! Compiles whole-bar gestures into the existing trusted score edit path.

use std::collections::{HashMap, HashSet};

use librecompose_project_core::{
    Action, BeatText, Capo, Command, Event, EventRef, FrettedInstrument, FrettedTransition,
    FrettedVibrato, InstrumentAssignment, LocalOffset, Measure, MeasureFormPlacement, MeasureId,
    MeasureKind, MeasurePosition, MeasureRef, NoteContent, NoteRef, Occurrence, Part, PartId,
    PickStroke, Playability, Project, Staff, StaffId, Tie, TimeSignature, Timeline, TransitionKind,
    Transposition, Tuning, VoiceNumber, VoiceSlot, WrittenValue,
};

use crate::{
    BarAction, BarCommand, BarEndpoint, BarInsert, ClipboardStatus,
    MAX_TRANSFER_COMMANDS as MAX_COMMANDS, Names, Refusal, refuse,
};
use crate::{scores, ties};

const MAX_BARS: usize = 64;
const MAX_NEW_IDS: usize = 1_024;
const MAX_CHORD_TONES: usize = 16;
pub(crate) const MAX_FRETTED_PARTS: usize = 8;

/// One session's private buffer. It holds values, never original event or note IDs.
#[derive(Debug)]
pub(crate) struct Clipboard {
    token: String,
    capture: Capture,
}

impl Clipboard {
    pub(crate) fn status(&self) -> ClipboardStatus {
        ClipboardStatus {
            token: self.token.clone(),
            count: self.capture.bars.len(),
        }
    }
}

#[derive(Debug)]
struct Capture {
    parts: HashMap<PartId, CapturedPart>,
    bars: Vec<CapturedBar>,
    ties: Vec<(CapturedTone, CapturedTone)>,
    transitions: Vec<(CapturedTone, CapturedTone, TransitionKind)>,
    new_ids: usize,
}

#[derive(Debug)]
struct CapturedPart {
    instrument: InstrumentAssignment,
    staves: HashMap<StaffId, HashSet<VoiceNumber>>,
}

impl CapturedPart {
    fn read(part: &Part) -> Self {
        Self {
            instrument: part.instrument().clone(),
            staves: part
                .staves()
                .iter()
                .map(|staff| {
                    let voices = staff.voices().iter().map(|voice| voice.number()).collect();
                    (staff.id(), voices)
                })
                .collect(),
        }
    }

    fn matches_staves(&self, part: &Part) -> bool {
        self.staves.len() == part.staves().len()
            && part.staves().iter().all(|staff| {
                self.staves.get(&staff.id()).is_some_and(|voices| {
                    voices.len() == staff.voices().len()
                        && staff
                            .voices()
                            .iter()
                            .all(|voice| voices.contains(&voice.number()))
                })
            })
    }
}

#[derive(Clone, Copy, Debug)]
struct CapturedTone {
    bar: usize,
    event: usize,
    tone: usize,
}

impl CapturedTone {
    fn placed(self, placements: &[Vec<usize>]) -> NoteRef {
        NoteRef::Placed {
            command: placements[self.bar][self.event],
            tone: self.tone,
        }
    }
}

#[derive(Debug)]
struct CapturedBar {
    meter: TimeSignature,
    events: Vec<CapturedEvent>,
}

#[derive(Debug)]
struct CapturedEvent {
    voice: VoiceSlot,
    offset: LocalOffset,
    value: WrittenValue,
    notes: Vec<NoteContent>,
    tremolo_bar_vibrato: Option<FrettedVibrato>,
    pick_stroke: Option<PickStroke>,
    beat_text: Option<BeatText>,
}

pub(crate) enum Plan {
    Copy(Clipboard),
    Change(Action, Option<Clipboard>),
}

impl BarAction {
    pub(crate) fn location(&self) -> Option<usize> {
        match self.command {
            BarCommand::Copy => None,
            BarCommand::Duplicate | BarCommand::InsertAfter => {
                Some(self.to.number.saturating_add(1))
            }
            _ => Some(self.from.number),
        }
    }
}

pub(crate) fn plan(
    project: &Project,
    names: &Names,
    action: &BarAction,
    operation: &str,
    clipboard: Option<&Clipboard>,
) -> Result<Plan, Refusal> {
    let grid = project.timeline().measures();
    let selection = Selection::read(project, names, action)?;
    let mut commands = Vec::new();
    let mut next_clipboard = None;
    let paste = matches!(action.command, BarCommand::Paste | BarCommand::PasteInsert);
    if (!paste && action.clipboard.is_some())
        || (action.replace && action.command != BarCommand::Paste)
    {
        return Err(refuse(
            "invalidBarOptions",
            "Only a paste can use captured bars, and only an occupied paste can replace them.",
        ));
    }
    if action.insert.is_some()
        && !matches!(
            action.command,
            BarCommand::InsertBefore | BarCommand::InsertAfter
        )
    {
        return Err(refuse(
            "invalidBarOptions",
            "Choose Insert bars to set the number and time signature of new bars.",
        ));
    }
    match action.command {
        BarCommand::Copy => {
            return Ok(Plan::Copy(Clipboard {
                token: operation.to_owned(),
                capture: selection.capture()?,
            }));
        }
        BarCommand::Cut | BarCommand::Clear => {
            if action.command == BarCommand::Cut {
                next_clipboard = Some(Clipboard {
                    token: operation.to_owned(),
                    capture: selection.capture()?,
                });
            }
            selection.clear(&mut commands)?;
            if commands.is_empty() {
                return Err(refuse(
                    "emptyBarSelection",
                    "Select a bar with notes or rests.",
                ));
            }
        }
        BarCommand::Paste | BarCommand::PasteInsert => {
            let capture = &clipboard
                .filter(|clip| action.clipboard.as_deref() == Some(&clip.token))
                .ok_or_else(|| {
                    refuse(
                        "clipboardUnavailable",
                        "Copy or cut the bars again in this open score.",
                    )
                })?
                .capture;
            capture.check_parts(selection.parts)?;
            let received = capture.bars.len();
            if action.command == BarCommand::PasteInsert
                || (selection.bars.len() == 1 && received > 1)
            {
                if action.replace {
                    return Err(refuse(
                        "invalidBarOptions",
                        "Insert the copied bars without replacing existing music.",
                    ));
                }
                check_insertion(project, selection.first, received)?;
                capture.insert(
                    &mut commands,
                    grid.get(selection.first).map(Measure::id),
                    selection.first == 0,
                )?;
            } else {
                if received != selection.bars.len() {
                    return Err(refuse(
                        "barCountMismatch",
                        "Select the same number of bars as the clipboard or use Paste before.",
                    ));
                }
                if capture
                    .bars
                    .iter()
                    .zip(selection.bars)
                    .any(|(source, target)| Some(source.meter) != target.time_signature())
                {
                    return Err(refuse(
                        "barMeterMismatch",
                        "Choose destination bars with matching time signatures or use Paste before.",
                    ));
                }
                let occupied = selection.events().next().is_some();
                if occupied && !action.replace {
                    return Err(refuse(
                        "replaceRequired",
                        "The destination contains notes or rests. Confirm replacement to paste here.",
                    ));
                }
                if action.replace && !occupied {
                    return Err(refuse(
                        "invalidBarOptions",
                        "The destination is empty. Paste without requesting replacement.",
                    ));
                }
                selection.clear(&mut commands)?;
                capture.overwrite(&mut commands, selection.bars)?;
            }
        }
        BarCommand::Duplicate => {
            let after = selection.first + selection.bars.len();
            check_insertion(project, after, selection.bars.len())?;
            let capture = selection.capture()?;
            capture.insert(&mut commands, grid.get(after).map(Measure::id), false)?;
        }
        BarCommand::InsertBefore | BarCommand::InsertAfter => {
            let (before, neighbour) = if action.command == BarCommand::InsertBefore {
                (selection.first, &selection.bars[0])
            } else {
                (
                    selection.first + selection.bars.len(),
                    selection.bars.last().expect("nonempty range"),
                )
            };
            let (count, meter) = match action.insert {
                Some(option) => insertion_options(option)?,
                None => (1, meter(neighbour)?),
            };
            check_insertion(project, before, count)?;
            let anchor = grid.get(before).map(Measure::id);
            for index in 0..count {
                push(
                    &mut commands,
                    insert(anchor, meter, before == 0 && index == 0),
                )?;
            }
        }
        BarCommand::Delete => selection.delete(project, &mut commands)?,
    }
    Ok(Plan::Change(
        Action::Edit {
            commands,
            playability: Playability::Report,
        },
        next_clipboard,
    ))
}

struct Selection<'a> {
    first: usize,
    bars: &'a [Measure],
    parts: &'a [Part],
    ties: &'a [Tie],
    transitions: &'a [FrettedTransition],
}

impl<'a> Selection<'a> {
    fn read(project: &'a Project, names: &Names, action: &BarAction) -> Result<Self, Refusal> {
        let timeline = project.timeline();
        let grid = timeline.measures();
        let first = endpoint(grid, names, &action.from)?;
        let last = endpoint(grid, names, &action.to)?;
        let bars = grid
            .get(first..=last)
            .filter(|bars| !bars.is_empty())
            .ok_or_else(invalid_selection)?;
        if bars.len() > MAX_BARS {
            return Err(bar_limit());
        }
        for bar in bars {
            meter(bar)?;
        }
        let score = structural_score(project)?;
        Ok(Self {
            first,
            bars,
            parts: score.parts(),
            ties: score.ties(),
            transitions: score.transitions(),
        })
    }

    fn staves(&self) -> impl Iterator<Item = &Staff> {
        self.parts.iter().flat_map(Part::staves)
    }

    fn events(&self) -> impl Iterator<Item = (usize, VoiceSlot, &Event)> {
        self.staves().flat_map(move |staff| {
            staff.voices().iter().flat_map(move |voice| {
                let slot = VoiceSlot::new(staff.id(), voice.number());
                voice.events().iter().filter_map(move |event| {
                    let index = self
                        .bars
                        .iter()
                        .position(|bar| bar.id() == event.position().measure())?;
                    Some((index, slot, event))
                })
            })
        })
    }

    fn capture(&self) -> Result<Capture, Refusal> {
        let mut bars: Vec<_> = self
            .bars
            .iter()
            .map(|bar| {
                Ok(CapturedBar {
                    meter: meter(bar)?,
                    events: Vec::new(),
                })
            })
            .collect::<Result<_, Refusal>>()?;
        let mut new_ids = 0;
        let mut captured_notes = HashMap::new();
        for (index, (bar, voice, event)) in self.events().enumerate() {
            let tones = event.notes().len();
            if tones > MAX_CHORD_TONES {
                return Err(refuse(
                    "barChordLimit",
                    "Copy at most 16 notes in each chord.",
                ));
            }
            new_ids += 1 + tones;
            if index >= MAX_COMMANDS || new_ids > MAX_NEW_IDS {
                return Err(bar_limit());
            }
            let event_index = bars[bar].events.len();
            for (tone, note) in event.notes().iter().enumerate() {
                captured_notes.insert(
                    note.id(),
                    CapturedTone {
                        bar,
                        event: event_index,
                        tone,
                    },
                );
            }
            bars[bar].events.push(CapturedEvent {
                voice,
                offset: event.position().offset(),
                value: event.written_value(),
                notes: event.notes().iter().map(|note| note.content()).collect(),
                tremolo_bar_vibrato: event.tremolo_bar_vibrato(),
                pick_stroke: event.pick_stroke(),
                beat_text: event.beat_text().cloned(),
            });
        }
        let ties = self
            .ties
            .iter()
            .filter_map(|tie| {
                Some((
                    *captured_notes.get(&tie.from())?,
                    *captured_notes.get(&tie.to())?,
                ))
            })
            .collect::<Vec<_>>();
        let transitions = self
            .transitions
            .iter()
            .filter_map(|link| {
                Some((
                    *captured_notes.get(&link.from())?,
                    *captured_notes.get(&link.to())?,
                    link.kind(),
                ))
            })
            .collect::<Vec<_>>();
        let events: usize = bars.iter().map(|bar| bar.events.len()).sum();
        if events + ties.len() + transitions.len() > MAX_COMMANDS {
            return Err(bar_limit());
        }
        Ok(Capture {
            parts: self
                .parts
                .iter()
                .map(|part| (part.id(), CapturedPart::read(part)))
                .collect(),
            bars,
            ties,
            transitions,
            new_ids,
        })
    }

    fn clear(&self, commands: &mut Vec<Command>) -> Result<(), Refusal> {
        for (_, _, event) in self.events() {
            push(
                commands,
                Command::DeleteEvent {
                    event: EventRef::Existing(event.id()),
                },
            )?;
        }
        Ok(())
    }

    fn delete(&self, project: &Project, commands: &mut Vec<Command>) -> Result<(), Refusal> {
        let timeline = project.timeline();
        let grid = timeline.measures();
        if self.bars.len() == grid.len() {
            return Err(refuse("lastBar", "Leave at least one bar in the score."));
        }
        let deletes = |id| self.bars.iter().any(|bar| bar.id() == id);
        if timeline.tempo().changes().len() > 1
            || timeline
                .written_tempos()
                .iter()
                .any(|mark| deletes(mark.position().measure()))
        {
            return Err(refuse(
                "barTempoUnsupported",
                "This deletion would change authored tempo context. Choose bars without affecting the tempo.",
            ));
        }
        for bar in self.bars {
            push(commands, Command::DeleteMeasure { measure: bar.id() })?;
        }
        let Some(successor) = grid.get(self.first + self.bars.len()) else {
            return Ok(());
        };
        let successor = successor.id();
        let position = MeasurePosition::new(successor, LocalOffset::ZERO);
        // In the admitted linear form the first (and only) occurrence gives
        // written order using the timeline's existing index.
        let starts = |id| timeline.start_of(Occurrence::new(id, 1).expect("first pass"));
        let successor_start = starts(successor);
        let applies = |at: MeasurePosition| {
            if at.measure() == successor {
                at.offset() == LocalOffset::ZERO
            } else {
                starts(at.measure()) < successor_start
            }
        };
        for staff in self.staves() {
            let id = staff.id();
            if let Some(change) = staff
                .clefs()
                .iter()
                .rev()
                .find(|change| applies(change.position()))
                && deletes(change.position().measure())
            {
                push(
                    commands,
                    Command::SetClef {
                        staff: id,
                        position,
                        clef: change.clef(),
                    },
                )?;
            }
            if let Some(change) =
                staff.key_changes().iter().rev().find(|change| {
                    applies(MeasurePosition::new(change.measure(), LocalOffset::ZERO))
                })
                && deletes(change.measure())
            {
                push(
                    commands,
                    Command::SetWrittenKey {
                        staff: id,
                        measure: successor,
                        key: change.written(),
                    },
                )?;
            }
            // Later marks win. A staff-wide mark supplies every remaining voice.
            let mut seen = [false; 256];
            for mark in staff
                .dynamics()
                .iter()
                .rev()
                .filter(|mark| applies(mark.position()))
            {
                let voice = mark.voice_scope();
                if let Some(voice) = voice {
                    let seen = &mut seen[usize::from(voice.get())];
                    if *seen {
                        continue;
                    }
                    *seen = true;
                }
                if deletes(mark.position().measure()) {
                    push(
                        commands,
                        Command::SetDynamic {
                            staff: id,
                            position,
                            voice,
                            dynamic: mark.dynamic(),
                        },
                    )?;
                }
                if voice.is_none() {
                    break;
                }
            }
        }
        Ok(())
    }
}

/// Structural profile for whole-bar and existing-bar context edits.
pub(crate) fn structural_score(
    project: &Project,
) -> Result<&librecompose_project_core::Score, Refusal> {
    structural_profile(project, true)
}

/// Retains the instrument and score restrictions without requiring linear form.
pub(crate) fn repeat_score(
    project: &Project,
) -> Result<&librecompose_project_core::Score, Refusal> {
    structural_profile(project, false)
}

fn structural_profile(
    project: &Project,
    require_linear: bool,
) -> Result<&librecompose_project_core::Score, Refusal> {
    let score = project.score().ok_or_else(|| {
        refuse(
            "unsupportedBarScore",
            "Open a fretted or pitched score to edit bars.",
        )
    })?;
    let parts = score.parts();
    if matches!(parts, [part] if matches!(part.instrument(), InstrumentAssignment::Percussion(_)))
        || !project.media().sources().is_empty()
        || !project.media().tracks().is_empty()
    {
        return Err(refuse(
            "unsupportedBarScore",
            "Bar editing requires a fretted or pitched score without audio tracks.",
        ));
    }
    if parts.len() != 1 && !matched_fretted_parts(parts) {
        return Err(refuse(
            "unsupportedBarScore",
            "Bar editing supports up to eight guitar or bass tracks with eligible setups, one staff each, and numbered voices 1 through 4 including voice 1.",
        ));
    }
    if require_linear && !ties::linear(project.timeline()) {
        return Err(refuse(
            "barRepeatsUnsupported",
            "Bar editing requires a score in written performance order without repeats.",
        ));
    }
    if parts
        .iter()
        .flat_map(Part::staves)
        .flat_map(Staff::voices)
        .any(|voice| !voice.grace_events().is_empty())
    {
        return Err(refuse(
            "barGraceUnsupported",
            "Bar editing cannot preserve grace notes in this score.",
        ));
    }
    Ok(score)
}

fn matched_fretted_parts(parts: &[Part]) -> bool {
    (2..=MAX_FRETTED_PARTS).contains(&parts.len()) && parts.iter().all(supports_bar_fretted_part)
}

fn supports_bar_fretted_part(part: &Part) -> bool {
    supports_fretted_part(part)
        || fretted_staff(part).is_some_and(|(guitar, staff)| {
            // Earlier whole-bar editing allowed other neck lengths in standard setup.
            !matches!(guitar.highest_fret().get(), 22 | 24)
                && guitar.tuning() == &Tuning::standard_guitar()
                && guitar.capo() == Capo::NONE
                && matches!(staff.voices(), [voice] if voice.number().get() == 1)
        })
}

/// The desktop profile shared by whole-bar and track structure edits.
pub(crate) fn supports_fretted_part(part: &Part) -> bool {
    editable_fretted_setup(part).is_some_and(|guitar| {
        scores::is_standard_bass(part.instrument()) || supported_guitar_setup(guitar)
    })
}

/// The setup-change profile stays limited to guitars.
pub(crate) fn supports_guitar_part(part: &Part) -> bool {
    editable_fretted_setup(part).is_some_and(supported_guitar_setup)
}

fn supported_guitar_setup(guitar: &FrettedInstrument) -> bool {
    let tuning = guitar.tuning();
    let supported_tuning = if guitar.is_electric_guitar() {
        (6..=9).contains(&tuning.open_strings().len())
    } else {
        tuning == &Tuning::standard_guitar()
    };
    matches!(guitar.highest_fret().get(), 22 | 24) && supported_tuning
}

fn editable_fretted_setup(part: &Part) -> Option<&FrettedInstrument> {
    let (fretted, staff) = fretted_staff(part)?;
    let voices = staff.voices();
    (voices.iter().any(|voice| voice.number().get() == 1)
        && voices.iter().all(|voice| voice.number().get() <= 4))
    .then_some(fretted)
}

fn fretted_staff(part: &Part) -> Option<(&FrettedInstrument, &Staff)> {
    let (Some(guitar), [staff]) = (part.instrument().fretted(), part.staves()) else {
        return None;
    };
    (guitar.transposition() == Transposition::OCTAVE_DOWN).then_some((guitar, staff))
}

impl Capture {
    fn check_parts(&self, parts: &[Part]) -> Result<(), Refusal> {
        if self.parts.len() != parts.len()
            || parts.iter().any(|part| {
                !self
                    .parts
                    .get(&part.id())
                    .is_some_and(|source| source.matches_staves(part))
            })
        {
            return Err(refuse(
                "clipboardStructureChanged",
                "The copied bars belong to different tracks, staves or voices. Copy the bars again before pasting.",
            ));
        }
        if parts
            .iter()
            .any(|part| &self.parts[&part.id()].instrument != part.instrument())
        {
            return Err(refuse(
                "clipboardTuningChanged",
                "Copy the bars again in the current instrument setup before pasting.",
            ));
        }
        Ok(())
    }

    fn insert(
        &self,
        commands: &mut Vec<Command>,
        before: Option<MeasureId>,
        inherit_opening: bool,
    ) -> Result<(), Refusal> {
        if self.new_ids + self.bars.len() > MAX_NEW_IDS {
            return Err(bar_limit());
        }
        let mut placements = Vec::with_capacity(self.bars.len());
        for (index, bar) in self.bars.iter().enumerate() {
            let insert_at = commands.len();
            push(
                commands,
                insert(before, bar.meter, inherit_opening && index == 0),
            )?;
            placements.push(bar.place(commands, MeasureRef::Inserted(insert_at))?);
        }
        self.place_links(commands, &placements)
    }

    fn overwrite(&self, commands: &mut Vec<Command>, targets: &[Measure]) -> Result<(), Refusal> {
        let placements = self
            .bars
            .iter()
            .zip(targets)
            .map(|(bar, target)| bar.place(commands, MeasureRef::Existing(target.id())))
            .collect::<Result<Vec<_>, _>>()?;
        self.place_links(commands, &placements)
    }

    fn place_links(
        &self,
        commands: &mut Vec<Command>,
        placements: &[Vec<usize>],
    ) -> Result<(), Refusal> {
        for &(from, to) in &self.ties {
            push(
                commands,
                Command::AddTie {
                    from: from.placed(placements),
                    to: to.placed(placements),
                },
            )?;
        }
        for &(from, to, kind) in &self.transitions {
            push(
                commands,
                Command::SetTransition {
                    from: from.placed(placements),
                    to: to.placed(placements),
                    kind: Some(kind),
                },
            )?;
        }
        Ok(())
    }
}

impl CapturedBar {
    fn place(
        &self,
        commands: &mut Vec<Command>,
        measure: MeasureRef,
    ) -> Result<Vec<usize>, Refusal> {
        let mut placements = Vec::with_capacity(self.events.len());
        for event in &self.events {
            placements.push(commands.len());
            push(
                commands,
                Command::PlaceEvent {
                    voice: event.voice,
                    measure,
                    offset: event.offset,
                    value: event.value,
                    notes: event.notes.clone(),
                    tremolo_bar_vibrato: event.tremolo_bar_vibrato,
                    pick_stroke: event.pick_stroke,
                    beat_text: event.beat_text.clone(),
                },
            )?;
        }
        Ok(placements)
    }
}

pub(crate) fn endpoint(
    grid: &[Measure],
    names: &Names,
    endpoint: &BarEndpoint,
) -> Result<usize, Refusal> {
    let index = endpoint
        .number
        .checked_sub(1)
        .ok_or_else(invalid_selection)?;
    let id = names
        .measures
        .find(&endpoint.measure)
        .ok_or_else(invalid_selection)?;
    grid.get(index)
        .filter(|bar| bar.id() == id)
        .map(|_| index)
        .ok_or_else(invalid_selection)
}

fn invalid_selection() -> Refusal {
    refuse(
        "invalidBarSelection",
        "Select an ordered, current range of whole bars.",
    )
}

fn meter(bar: &Measure) -> Result<TimeSignature, Refusal> {
    complete_meter(bar).ok_or_else(|| {
        refuse(
            "unsupportedBarMeter",
            "Select complete metered bars without a pickup.",
        )
    })
}

pub(crate) fn complete_meter(bar: &Measure) -> Option<TimeSignature> {
    bar.time_signature()
        .filter(|meter| !bar.is_pickup() && meter.nominal_length() == bar.actual_length())
}

pub(crate) fn supported_meter(beats: i64, unit: i64) -> Option<TimeSignature> {
    match (beats, unit) {
        (2..=4, 4) | (6 | 9 | 12, 8) => TimeSignature::new(beats as u8, unit as u8).ok(),
        _ => None,
    }
}

fn insert(before: Option<MeasureId>, meter: TimeSignature, inherit_opening: bool) -> Command {
    Command::InsertMeasure {
        before,
        length: meter.nominal_length(),
        time_signature: Some(meter),
        kind: MeasureKind::Regular,
        form: if inherit_opening {
            MeasureFormPlacement::InFormWithOpeningContext
        } else {
            MeasureFormPlacement::InForm
        },
    }
}

fn insertion_options(option: BarInsert) -> Result<(usize, TimeSignature), Refusal> {
    let count = usize::try_from(option.count)
        .ok()
        .filter(|count| (1..=MAX_BARS).contains(count))
        .ok_or_else(|| {
            refuse(
                "invalidBarInsertCount",
                "Insert between 1 and 64 bars at once.",
            )
        })?;
    let meter = supported_meter(option.meter.beats, option.meter.unit).ok_or_else(|| {
        refuse(
            "unsupportedBarInsertMeter",
            "Choose a time signature of 2/4, 3/4, 4/4, 6/8, 9/8 or 12/8.",
        )
    })?;
    Ok((count, meter))
}

fn check_insertion(project: &Project, before: usize, added: usize) -> Result<(), Refusal> {
    let timeline = project.timeline();
    if timeline.measures().len() + added > Timeline::MAX_OCCURRENCES {
        return Err(refuse(
            "barGridLimit",
            "The written score cannot hold that many bars. Delete some bars or insert fewer.",
        ));
    }
    if timeline.tempo().changes().len() > 1
        || (before == 0 && !timeline.written_tempos().is_empty())
    {
        return Err(refuse(
            "barTempoUnsupported",
            "Adding bars here would change authored tempo context. Choose a position after the opening tempo.",
        ));
    }
    if let Some(previous) = before
        .checked_sub(1)
        .and_then(|index| timeline.measures().get(index))
        && let Some(next) = timeline.measures().get(before)
        && let Some(score) = project.score()
        && !(score.ties().is_empty() && score.transitions().is_empty())
    {
        let previous = previous.id();
        let next = next.id();
        let mut sources = HashSet::new();
        let mut targets = HashSet::new();
        for event in score
            .parts()
            .iter()
            .flat_map(Part::staves)
            .flat_map(Staff::voices)
            .flat_map(|voice| voice.events())
        {
            let measure = event.position().measure();
            if measure == previous {
                sources.extend(event.notes().iter().map(|note| note.id()));
            } else if measure == next {
                targets.extend(event.notes().iter().map(|note| note.id()));
            }
        }
        if score
            .ties()
            .iter()
            .any(|tie| sources.contains(&tie.from()) && targets.contains(&tie.to()))
        {
            return Err(refuse(
                "barInsertionSplitsTie",
                "Inserting bars here would split a tie. Choose another bar line or remove the tie first.",
            ));
        }
        if score
            .transitions()
            .iter()
            .any(|edge| sources.contains(&edge.from()) && targets.contains(&edge.to()))
        {
            return Err(refuse(
                "barInsertionSplitsTransition",
                "Inserting bars here would split a written transition. Choose another bar line or remove the transition first.",
            ));
        }
    }
    Ok(())
}

fn push(commands: &mut Vec<Command>, command: Command) -> Result<(), Refusal> {
    if commands.len() >= MAX_COMMANDS {
        return Err(bar_limit());
    }
    commands.push(command);
    Ok(())
}

fn bar_limit() -> Refusal {
    refuse(
        "barEditLimit",
        "Select fewer bars or a less dense range. One action can use up to 64 bars, 256 commands and 1,024 new items.",
    )
}

#[cfg(test)]
mod tests;
