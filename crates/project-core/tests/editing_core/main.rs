//! Edits across a whole score: approvals after other work came in between,
//! single notes and their ornaments, deletions that clean up behind
//! themselves, the rules of ties and staff markings, structural edits and
//! copies, retunes and remaps of parts with grace notes, and clips.
//!
//! Every expectation is an independent literal, worked out from the documented
//! rule and the music. An expected score is written out event by event. Only
//! the identities that the service issues are read from its receipts, because
//! new identities are opaque.

mod articulation;
mod beat_text;
mod bend;
mod clips;
mod copies;
mod grace_notes;
mod instruments;
mod large_batches;
mod last_identities;
mod let_ring;
mod markings;
mod note_edits;
mod note_rules;
mod palm_mute;
mod pick_stroke;
mod provisional_identities;
mod rebased_approvals;
mod structural_deletion;
mod structural_proposals;
mod structure;
mod ties;
mod transitions;
mod tremolo_bar;
mod vibrato;

use std::collections::HashSet;

use librecompose_project_core::*;

const PIANO: u128 = 0x2_0001;
const CLARINET: u128 = 0x2_0002;
const GUITAR: u128 = 0x2_0003;
const DRUMS: u128 = 0x2_0004;

const TREBLE: u128 = 0x3_0001;
const BASS: u128 = 0x3_0002;
const REED: u128 = 0x3_0003;
const NECK: u128 = 0x3_0004;
const KIT: u128 = 0x3_0005;

fn r(numerator: i64, denominator: u64) -> Rational {
    Rational::new(numerator, denominator).unwrap()
}

fn bar(id: u128) -> MeasureId {
    MeasureId::new(id).unwrap()
}

fn local(numerator: i64, denominator: u64) -> LocalOffset {
    LocalOffset::new(r(numerator, denominator)).unwrap()
}

fn at(measure: u128, numerator: i64, denominator: u64) -> MeasurePosition {
    MeasurePosition::new(bar(measure), local(numerator, denominator))
}

fn quarters(count: i64) -> OrdinaryLength {
    OrdinaryLength::new(r(count, 1)).unwrap()
}

fn written(base: NoteValue) -> WrittenValue {
    WrittenValue::new(base, 0).unwrap()
}

fn pitch(step: Step, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, Alteration::Natural, octave).unwrap()
}

fn key(fifths: i8) -> KeySignature {
    KeySignature::new(fifths).unwrap()
}

fn part_id(id: u128) -> PartId {
    PartId::new(id).unwrap()
}

fn staff_id(id: u128) -> StaffId {
    StaffId::new(id).unwrap()
}

fn event_id(number: u128) -> EventId {
    EventId::new(0x4_0000 + number).unwrap()
}

fn note_id(number: u128) -> NoteId {
    NoteId::new(0x5_0000 + number).unwrap()
}

fn grace_id(number: u128) -> GraceEventId {
    GraceEventId::new(0x8_0000 + number).unwrap()
}

fn sound_id(number: u128) -> PercussionSoundId {
    PercussionSoundId::new(0x9_0000 + number).unwrap()
}

fn fingering(string: u8, fret: u8) -> Fingering {
    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret))
}

fn voice_number(number: u8) -> VoiceNumber {
    VoiceNumber::new(number).unwrap()
}

fn slot(staff: u128, voice: u8) -> VoiceSlot {
    VoiceSlot::new(staff_id(staff), voice_number(voice))
}

/// An event of pitched notes, listed by number and sounding pitch.
fn chord(
    id: u128,
    position: MeasurePosition,
    value: NoteValue,
    tones: &[(u128, SpelledPitch)],
) -> Event {
    let notes = tones
        .iter()
        .map(|&(note, sounding)| Note::pitched(note_id(note), sounding));
    Event::chord(event_id(id), position, written(value), notes).unwrap()
}

/// A single pitched note whose event has the same number.
fn tone(id: u128, position: MeasurePosition, value: NoteValue, sounding: SpelledPitch) -> Event {
    chord(id, position, value, &[(id, sounding)])
}

/// An event on a fretted instrument. Each note is given by its number, its
/// sounding pitch, its string and its fret.
fn stopped(
    id: u128,
    position: MeasurePosition,
    value: NoteValue,
    stops: &[(u128, SpelledPitch, u8, u8)],
) -> Event {
    let notes = stops.iter().map(|&(note, sounding, string, fret)| {
        Note::fretted(note_id(note), sounding, fingering(string, fret))
    });
    Event::chord(event_id(id), position, written(value), notes).unwrap()
}

/// A quarter-note hit on one sound of a drum kit.
fn hit(id: u128, position: MeasurePosition, sound: PercussionSoundId) -> Event {
    let note = Note::percussion(note_id(id), sound);
    Event::new(event_id(id), position, written(NoteValue::Quarter), note).unwrap()
}

const KICK: u128 = 1;
const SNARE: u128 = 2;

/// A kick on MIDI 36 and a snare on MIDI 38.
fn drum_kit() -> InstrumentAssignment {
    let sound =
        |number, name, midi| PercussionSound::new(sound_id(number), name, Some(midi)).unwrap();
    let sounds = [sound(KICK, "kick", 36), sound(SNARE, "snare", 38)];
    InstrumentAssignment::percussion(PercussionKit::new(sounds).unwrap())
}

/// A slashed eighth-note grace chord of pitched notes.
fn grace(
    id: u128,
    position: MeasurePosition,
    sequence: u16,
    tones: &[(u128, SpelledPitch)],
) -> GraceEvent {
    let notes = tones
        .iter()
        .map(|&(note, sounding)| Note::pitched(note_id(note), sounding));
    GraceEvent::chord(
        grace_id(id),
        position,
        sequence,
        GraceKind::Acciaccatura,
        written(NoteValue::Eighth),
        notes,
    )
    .unwrap()
}

fn tie(from: u128, to: u128) -> Tie {
    Tie::new(note_id(from), note_id(to))
}

fn voice(number: u8, events: Vec<Event>, graces: Vec<GraceEvent>) -> Voice {
    Voice::new(voice_number(number), events)
        .unwrap()
        .with_grace_events(graces)
        .unwrap()
}

/// The clefs, written keys and dynamics of one staff.
#[derive(Clone, Default)]
struct Markings {
    clefs: Vec<ClefChange>,
    keys: Vec<KeyChange>,
    dynamics: Vec<DynamicMark>,
}

fn staff(id: u128, voices: Vec<Voice>, markings: Markings) -> Staff {
    Staff::new(staff_id(id), voices)
        .unwrap()
        .with_clefs(markings.clefs)
        .unwrap()
        .with_key_changes(markings.keys)
        .unwrap()
        .with_dynamics(markings.dynamics)
        .unwrap()
}

/// Bars 1 to `count` of four quarters each, without a time signature.
fn plain_bars(count: u128) -> Vec<Measure> {
    (1..=count)
        .map(|id| Measure::new(bar(id), quarters(4)))
        .collect()
}

fn project(timeline: Timeline, parts: Vec<Part>, ties: Vec<Tie>) -> Project {
    let score = Score::new(parts).unwrap().with_ties(ties).unwrap();
    Project::new(ProjectId::new(0x7_0001).unwrap(), timeline, Some(score)).unwrap()
}

fn open(project: &Project) -> CommandService {
    CommandService::open(project.clone(), SessionId::new(0x6_0001).unwrap())
}

fn edit(commands: Vec<Command>) -> Action {
    Action::Edit {
        commands,
        playability: Playability::Report,
    }
}

fn propose(commands: Vec<Command>) -> Action {
    Action::Propose {
        commands,
        playability: Playability::Report,
    }
}

fn submit(
    service: &mut CommandService,
    operation: u128,
    action: Action,
) -> Result<Receipt, CommandError> {
    let request = Request {
        project: service.snapshot().id(),
        session: service.session(),
        operation: OperationId::new(operation).unwrap(),
        expected: service.revision(),
        action,
    };
    service.submit(request)
}

#[track_caller]
fn accept(service: &mut CommandService, operation: u128, action: Action) -> Receipt {
    match submit(service, operation, action) {
        Ok(receipt) => receipt,
        Err(error) => panic!("operation {operation} must be accepted: {error:?}"),
    }
}

#[track_caller]
fn proposed(receipt: &Receipt) -> ProposalId {
    match receipt.outcome {
        Outcome::Proposed { proposal } => proposal,
        ref other => panic!("expected a proposal, got {other:?}"),
    }
}

/// Reviews the score of a proposal and approves it.
fn approve(
    service: &mut CommandService,
    operation: u128,
    proposal: ProposalId,
) -> Result<Receipt, CommandError> {
    let review = service.review(proposal, Evidence::ScoreOnly)?;
    submit(service, operation, Action::Approve { proposal, review })
}

/// What a committed batch reported, and the project it published.
struct Committed {
    after: Project,
    region: Vec<RegionSpan>,
    results: Vec<CommandResult>,
    diagnostics: Vec<Diagnostic>,
    placement: Vec<PlacementChange>,
}

/// Commits a batch as one transaction. One Undo must give back the music from
/// before it, and one Redo its result.
#[track_caller]
fn commit(before: &Project, commands: Vec<Command>) -> Committed {
    let mut service = open(before);
    let receipt = accept(&mut service, 1, edit(commands));
    let Outcome::Edited {
        transaction,
        region,
        results,
        diagnostics,
        placement,
        ..
    } = receipt.outcome
    else {
        panic!("the batch must change the project: {:?}", receipt.outcome);
    };
    let after = service.snapshot().clone();
    assert_eq!(service.undo_stack().len(), 1);
    let undone = accept(&mut service, 2, Action::Undo);
    assert!(matches!(undone.outcome, Outcome::Undone {
        undone, region: returned, placement: movements, ..
    } if undone == transaction && returned == region && movements == placement));
    assert_eq!(service.snapshot(), before);
    let redone = accept(&mut service, 3, Action::Redo);
    assert!(matches!(redone.outcome, Outcome::Redone {
        redone, region: returned, placement: movements, ..
    } if redone == transaction && returned == region && movements == placement));
    assert_eq!(service.snapshot(), &after);
    Committed {
        after,
        region,
        results,
        diagnostics,
        placement,
    }
}

/// Refuses a batch, as an edit and as a proposal, because of one command. The
/// music, the revision and both history stacks stay as they were.
#[track_caller]
fn refused(project: &Project, commands: Vec<Command>, command: usize, reason: Rejection) {
    let refusal = Err(CommandError::Rejected { command, reason });
    for action in [edit(commands.clone()), propose(commands)] {
        // Two tempo changes, one of them undone, fill both stacks.
        let mut service = open(project);
        for (operation, per_minute) in [(1, 100), (2, 110)] {
            let tempo = Command::SetTempo {
                at: PerformancePosition::ORIGIN,
                mark: TempoMark::quarter(r(per_minute, 1)).unwrap(),
            };
            accept(&mut service, operation, edit(vec![tempo]));
        }
        accept(&mut service, 3, Action::Undo);
        let before = service.snapshot().clone();
        let revision = service.revision();

        assert_eq!(submit(&mut service, 4, action), refusal);
        assert_eq!(service.snapshot(), &before);
        assert_eq!(service.revision(), revision);
        assert_eq!(service.undo_stack().len(), 1);
        assert_eq!(service.redo_stack().len(), 1);
    }
}

/// Proposes one change, publishes another one in other bars and approves the
/// first. Returns the project with both, or `None` when they do not fit in
/// together. No fact names that conflict, so the refusal names the document.
#[track_caller]
fn beside(project: &Project, reviewed: Command, manual: Command) -> Option<Project> {
    let mut service = open(project);
    let proposal = proposed(&accept(&mut service, 1, propose(vec![reviewed])));
    accept(&mut service, 2, edit(vec![manual]));
    let edited = service.snapshot().clone();
    assert_eq!(service.changed(proposal), Ok(vec![]));
    let approved = approve(&mut service, 3, proposal);
    let steps = service.undo_stack().len();
    let Err(error) = approved else {
        assert_eq!(steps, 2);
        return Some(service.snapshot().clone());
    };
    let changed = vec![Dependency::Document];
    assert_eq!(error, CommandError::StaleProposal { proposal, changed });
    assert_eq!(service.snapshot(), &edited);
    assert_eq!(steps, 1);
    None
}

/// Returns the facts that a proposal of the batch reads and those it writes.
#[track_caller]
fn facts(project: &Project, commands: Vec<Command>) -> (HashSet<Dependency>, HashSet<Dependency>) {
    let mut service = open(project);
    let proposal = proposed(&accept(&mut service, 1, propose(commands)));
    let shown = service.proposal(proposal).unwrap();
    let set = |facts: &[Dependency]| facts.iter().copied().collect();
    (set(shown.reads()), set(shown.writes()))
}

fn cell(voice: VoiceSlot, measure: u128) -> Dependency {
    Dependency::Cell {
        voice,
        measure: bar(measure),
    }
}

fn tie_between(voice: VoiceSlot, from: u128, to: u128) -> Dependency {
    Dependency::Tie {
        voice,
        from_measure: bar(from),
        to_measure: bar(to),
    }
}

fn span(voice: VoiceSlot, measure: u128, start: Rational, end: Rational) -> RegionSpan {
    RegionSpan {
        voice,
        measure: bar(measure),
        start: LocalOffset::new(start).unwrap(),
        end: LocalOffset::new(end).unwrap(),
    }
}

/// Returns the ties of a project as a set, because the order in which a score
/// lists them carries no meaning.
#[track_caller]
fn ties_of(project: &Project) -> HashSet<Tie> {
    let listed = project.score().unwrap().ties();
    let distinct: HashSet<Tie> = listed.iter().copied().collect();
    assert_eq!(distinct.len(), listed.len(), "a tie is listed twice");
    distinct
}

/// Compares two projects by their music.
#[track_caller]
fn assert_same_music(actual: &Project, expected: &Project) {
    assert_eq!(actual.timeline(), expected.timeline());
    assert_eq!(actual.media(), expected.media());
    assert_eq!(
        actual.score().unwrap().parts(),
        expected.score().unwrap().parts()
    );
    assert_eq!(ties_of(actual), ties_of(expected));
}

/// Piano, clarinet, guitar and drums over four bars. Each staff opens with one
/// note, and the right hand of the piano ornaments its own. Bar 1 carries a
/// repeat sign and a tempo mark.
fn ensemble() -> Project {
    let whole = NoteValue::Whole;
    let part = |id, instrument, staves| Part::new(part_id(id), instrument, staves).unwrap();
    let line =
        |id, event, graces| staff(id, vec![voice(1, vec![event], graces)], Markings::default());
    let ornament = grace(1, at(1, 0, 1), 0, &[(101, pitch(Step::B, 4))]);
    let right = tone(11, at(1, 0, 1), whole, pitch(Step::C, 5));
    let left = tone(51, at(1, 0, 1), whole, pitch(Step::C, 3));
    let reed = tone(61, at(1, 0, 1), whole, pitch(Step::C, 4));
    let open_string = [(41, pitch(Step::E, 4), 1, 0)];
    let neck = stopped(41, at(1, 0, 1), whole, &open_string);
    let guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
    let parts = vec![
        part(
            PIANO,
            InstrumentAssignment::piano(),
            vec![
                line(TREBLE, right, vec![ornament]),
                line(BASS, left, vec![]),
            ],
        ),
        part(
            CLARINET,
            InstrumentAssignment::b_flat_clarinet(),
            vec![line(REED, reed, vec![])],
        ),
        part(GUITAR, guitar, vec![line(NECK, neck, vec![])]),
        part(
            DRUMS,
            drum_kit(),
            vec![line(KIT, hit(81, at(1, 0, 1), sound_id(SNARE)), vec![])],
        ),
    ];
    let sign = RepeatMarker::new(bar(1), BarlineStart::RepeatStart, BarlineEnd::Normal, None);
    let mark = WrittenTempo::new(at(1, 0, 1), TempoMark::quarter(r(120, 1)).unwrap());
    let timeline = Timeline::new(plain_bars(4))
        .unwrap()
        .with_repeat_markers([sign])
        .unwrap()
        .with_written_tempos([mark])
        .unwrap();
    project(timeline, parts, vec![])
}

/// A standard guitar whose sixth string is tuned down from E2 to D2.
fn drop_d() -> FrettedInstrument {
    let open = [
        pitch(Step::E, 4),
        pitch(Step::B, 3),
        pitch(Step::G, 3),
        pitch(Step::D, 3),
        pitch(Step::A, 2),
        pitch(Step::D, 2),
    ];
    FrettedInstrument::guitar(Tuning::new(open).unwrap(), Fret::new(22), Capo::NONE).unwrap()
}

fn resize(measure: MeasureId, count: i64) -> Command {
    Command::SetMeasureLength {
        measure,
        length: quarters(count),
        time_signature: None,
        kind: MeasureKind::Regular,
    }
}

fn insert_bar(before: Option<MeasureId>, form: MeasureFormPlacement) -> Command {
    Command::InsertMeasure {
        before,
        length: quarters(4),
        time_signature: None,
        kind: MeasureKind::Regular,
        form,
    }
}

/// Returns the identities of a grace note that a command inserted.
#[track_caller]
fn inserted_grace(result: &CommandResult) -> (GraceEventId, NoteId) {
    match *result {
        CommandResult::GraceNoteInserted { grace, note } => (grace, note),
        ref other => panic!("expected an inserted grace note, got {other:?}"),
    }
}

/// Returns the identities of a note that a command inserted.
#[track_caller]
fn inserted_note(result: &CommandResult) -> (EventId, NoteId) {
    match *result {
        CommandResult::NoteInserted { event, note } => (event, note),
        ref other => panic!("expected an inserted note, got {other:?}"),
    }
}
