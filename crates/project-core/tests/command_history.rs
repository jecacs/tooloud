//! Acceptance tests for M0.3, atomic commands and session history.
//!
//! The tests use only the public API. Expected musical values are literals,
//! so a faulty pitch, fret or time calculation cannot also produce the value
//! it is compared with. Identities that the service creates are read from its
//! receipts, because a new identity is opaque.

use std::cell::Cell;

use librecompose_project_core::{
    Action, Alteration, Capo, Command, CommandError, CommandResult, CommandService,
    DescribedContent, Diagnostic, EditError, Event, EventId, EventRef, Fingering, Fret,
    InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition, Note,
    NoteDescription, NoteId, NoteInput, NoteSource, NoteValue, OperationId, OrdinaryLength,
    Outcome, Part, PartId, Playability, Project, ProjectId, Rational, Receipt, RegionSpan,
    Rejection, Request, Revision, Score, SessionId, SpelledPitch, Staff, StaffId, Step,
    StringNumber, StructureError, Timeline, TransactionId, Tuning, UnplayableNote, ValueError,
    Voice, VoiceNumber, VoiceSlot, WrittenPitchEdit, WrittenValue,
};

const PROJECT: u128 = 0x7003;
const SESSION: u128 = 0x6301;
const BAR_1: u128 = 0x1301;
const BAR_2: u128 = 0x1302;
const GUITAR: u128 = 0x2301;
const SECOND_GUITAR: u128 = 0x2302;
const GUITAR_STAFF: u128 = 0x3301;
const SECOND_STAFF: u128 = 0x3302;
const G1_EVENT: u128 = 0x4301;
const SECOND_EVENT: u128 = 0x4302;
/// The note labelled `g1` in the shared musical example.
const G1: u128 = 0x5301;
const SECOND_NOTE: u128 = 0x5302;
const THIRD_EVENT: u128 = 0x4303;
const THIRD_NOTE: u128 = 0x5303;
const FOURTH_EVENT: u128 = 0x4304;
const FOURTH_NOTE: u128 = 0x5304;
/// Identities that no fixture uses.
const MISSING_BAR: u128 = 0x12ff;
const MISSING_EVENT: u128 = 0x42ff;
const MISSING_NOTE: u128 = 0x52ff;

fn pitch(step: Step, alteration: Alteration, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, alteration, octave).unwrap()
}

fn natural(step: Step, octave: i8) -> SpelledPitch {
    pitch(step, Alteration::Natural, octave)
}

fn sharp(step: Step, octave: i8) -> SpelledPitch {
    pitch(step, Alteration::Sharp, octave)
}

fn flat(step: Step, octave: i8) -> SpelledPitch {
    pitch(step, Alteration::Flat, octave)
}

fn string(number: u8) -> StringNumber {
    StringNumber::new(number).unwrap()
}

fn fingering(string_number: u8, fret: u8) -> Fingering {
    Fingering::new(string(string_number), Fret::new(fret))
}

fn quarters(numerator: i64, denominator: u64) -> OrdinaryLength {
    OrdinaryLength::new(Rational::new(numerator, denominator).unwrap()).unwrap()
}

fn offset(numerator: i64, denominator: u64) -> LocalOffset {
    LocalOffset::new(Rational::new(numerator, denominator).unwrap()).unwrap()
}

fn at(measure: u128, numerator: i64, denominator: u64) -> MeasurePosition {
    MeasurePosition::new(measure_id(measure), offset(numerator, denominator))
}

fn measure_id(value: u128) -> MeasureId {
    MeasureId::new(value).unwrap()
}

fn event_id(value: u128) -> EventId {
    EventId::new(value).unwrap()
}

fn note_id(value: u128) -> NoteId {
    NoteId::new(value).unwrap()
}

fn quarter_note() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

fn g_major() -> KeySignature {
    KeySignature::new(1).unwrap()
}

fn half_note() -> WrittenValue {
    WrittenValue::new(NoteValue::Half, 0).unwrap()
}

fn eighth_note() -> WrittenValue {
    WrittenValue::new(NoteValue::Eighth, 0).unwrap()
}

fn whole_note() -> WrittenValue {
    WrittenValue::new(NoteValue::Whole, 0).unwrap()
}

/// A dotted whole note, six quarter notes long.
fn dotted_whole_note() -> WrittenValue {
    WrittenValue::new(NoteValue::Whole, 1).unwrap()
}

/// F major, one flat.
fn f_major() -> KeySignature {
    KeySignature::new(-1).unwrap()
}

/// The slot of a voice on the guitar staff.
fn guitar_slot(number: u8) -> VoiceSlot {
    VoiceSlot::new(
        StaffId::new(GUITAR_STAFF).unwrap(),
        VoiceNumber::new(number).unwrap(),
    )
}

fn guitar_voice() -> VoiceSlot {
    guitar_slot(1)
}

/// A note with an explicit sounding pitch, string and fret.
fn fretted(id: u128, sounding: SpelledPitch, string_number: u8, fret: u8) -> Note {
    Note::fretted(note_id(id), sounding, fingering(string_number, fret))
}

/// `g1`: E4 on the open first string.
fn g1_note() -> Note {
    fretted(G1, natural(Step::E, 4), 1, 0)
}

/// F4 at fret 1 of the first string, the string that `g1` uses.
fn f4_on_first_string(id: u128) -> Note {
    fretted(id, natural(Step::F, 4), 1, 1)
}

fn event(id: u128, position: MeasurePosition, value: WrittenValue, note: Note) -> Event {
    Event::new(event_id(id), position, value, note).unwrap()
}

/// The quarter-note event that holds `g1` at the start of bar 1.
fn g1_event() -> Event {
    event(G1_EVENT, at(BAR_1, 0, 1), quarter_note(), g1_note())
}

fn voice(number: u8, events: impl IntoIterator<Item = Event>) -> Voice {
    Voice::new(VoiceNumber::new(number).unwrap(), events).unwrap()
}

/// A standard guitar without capo, with one staff.
fn guitar(part: u128, staff: u128, voices: impl IntoIterator<Item = Voice>) -> Part {
    let staff = Staff::new(StaffId::new(staff).unwrap(), voices).unwrap();
    let instrument = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
    Part::new(PartId::new(part).unwrap(), instrument, [staff]).unwrap()
}

/// A project of two 4/4 bars with the given parts, or the structural error
/// that refuses it.
fn try_project_of(parts: impl IntoIterator<Item = Part>) -> Result<Project, StructureError> {
    let bars = [BAR_1, BAR_2].map(|bar| Measure::new(measure_id(bar), quarters(4, 1)));
    Project::new(
        ProjectId::new(PROJECT).unwrap(),
        Timeline::new(bars).unwrap(),
        Some(Score::new(parts)?),
    )
}

/// A project of two 4/4 bars with the given parts.
fn project_of(parts: impl IntoIterator<Item = Part>) -> Project {
    try_project_of(parts).unwrap()
}

/// The reference fixture: `g1`, a quarter note at the start of bar 1 on the
/// open first string of a standard guitar without capo. Bar 2 is empty.
fn g1_project() -> Project {
    project_of([guitar(GUITAR, GUITAR_STAFF, [voice(1, [g1_event()])])])
}

/// The reference fixture with an empty second voice on the guitar staff.
fn two_voice_project() -> Project {
    project_of([guitar(
        GUITAR,
        GUITAR_STAFF,
        [voice(1, [g1_event()]), voice(2, [])],
    )])
}

fn session() -> SessionId {
    SessionId::new(SESSION).unwrap()
}

fn operation(value: u128) -> OperationId {
    OperationId::new(value).unwrap()
}

/// A request to the reference project and session.
fn request(expected: Revision, operation_value: u128, action: Action) -> Request {
    Request {
        project: ProjectId::new(PROJECT).unwrap(),
        session: session(),
        expected,
        operation: operation(operation_value),
        action,
    }
}

/// A batch that keeps playability problems as diagnostics.
fn edit(commands: impl IntoIterator<Item = Command>) -> Action {
    Action::Edit {
        commands: commands.into_iter().collect(),
        playability: Playability::Report,
    }
}

/// The typed intent of the reference transaction: `g1` to fret 2 on its
/// string, spelled in the concert key of G major.
fn g1_to_fret_two() -> Action {
    edit([Command::ChangeFret {
        note: note_id(G1),
        fingering: fingering(1, 2),
        key: g_major(),
    }])
}

/// `g1` as the fixture stores it, written as literals.
fn expected_g1() -> NoteDescription {
    NoteDescription {
        note: note_id(G1),
        event: event_id(G1_EVENT),
        part: PartId::new(GUITAR).unwrap(),
        voice: guitar_voice(),
        position: at(BAR_1, 0, 1),
        written_value: quarter_note(),
        length: quarters(1, 1),
        end: offset(1, 1),
        content: DescribedContent::Fretted {
            sounding: natural(Step::E, 4),
            written: natural(Step::E, 5),
            midi: 64,
            fingering: fingering(1, 0),
            capo: Capo::NONE,
            let_ring: false,
            palm_mute: false,
            articulation: None,
            harmonic: None,
            vibrato: None,
            bend: None,
        },
        diagnostics: Vec::new(),
    }
}

/// `g1` after the reference transaction: F♯4, written F♯5, MIDI 66 at fret 2,
/// with the same identities, position and duration.
fn g1_at_fret_two() -> NoteDescription {
    NoteDescription {
        content: DescribedContent::Fretted {
            sounding: sharp(Step::F, 4),
            written: sharp(Step::F, 5),
            midi: 66,
            fingering: fingering(1, 2),
            capo: Capo::NONE,
            let_ring: false,
            palm_mute: false,
            articulation: None,
            harmonic: None,
            vibrato: None,
            bend: None,
        },
        ..expected_g1()
    }
}

/// The region of the reference transaction: the first quarter of bar 1 in
/// the guitar voice.
fn g1_span() -> RegionSpan {
    RegionSpan {
        voice: guitar_voice(),
        measure: measure_id(BAR_1),
        start: offset(0, 1),
        end: offset(1, 1),
    }
}

fn undo_stack(service: &CommandService) -> Vec<TransactionId> {
    service.undo_stack().collect()
}

fn redo_stack(service: &CommandService) -> Vec<TransactionId> {
    service.redo_stack().collect()
}

/// Where a quarter note of the guitar part stands, as a literal.
fn quarter_source(note: u128, event: u128, voice: VoiceSlot, bar: u128, beat: i64) -> NoteSource {
    NoteSource {
        note: note_id(note),
        event: event_id(event),
        part: PartId::new(GUITAR).unwrap(),
        voice,
        position: at(bar, beat, 1),
        written_value: quarter_note(),
        length: quarters(1, 1),
        end: offset(beat + 1, 1),
    }
}

/// A note that a refused playability finding names.
fn located(source: NoteSource, created: bool, commands: &[usize]) -> UnplayableNote {
    UnplayableNote {
        source,
        created,
        commands: commands.to_vec(),
    }
}

/// The event and note identities that the next insertion receives on a
/// control service over `start` after `prior` requests, whatever their
/// outcome. A collision test checks with it that the identity it names is the
/// one the batch really issues, so it fails visibly instead of passing
/// vacuously if the allocator changes.
fn issued_after(start: &Project, prior: &[Request]) -> (EventId, NoteId) {
    let mut control = CommandService::open(start.clone(), session());
    for earlier in prior {
        let _ = control.submit(earlier.clone());
    }
    let probe = insert_note(guitar_voice(), at(BAR_2, 0, 1), quarter_note(), 1, 0);
    let revision = control.revision();
    inserted(
        &control
            .submit(request(revision, 0xFFFF, edit([probe])))
            .unwrap(),
    )
}

/// Inserts a note entered by fret in G major.
fn insert_note(
    voice: VoiceSlot,
    position: MeasurePosition,
    value: WrittenValue,
    string_number: u8,
    fret: u8,
) -> Command {
    Command::InsertNote {
        voice,
        position,
        value,
        input: NoteInput::Fret {
            fingering: fingering(string_number, fret),
            key: g_major(),
        },
    }
}

fn insert_rest(voice: VoiceSlot, position: MeasurePosition, value: WrittenValue) -> Command {
    Command::InsertRest {
        voice,
        position,
        value,
    }
}

/// Returns the event and note that a one-command insertion created.
fn inserted(receipt: &Receipt) -> (EventId, NoteId) {
    match &receipt.outcome {
        Outcome::Edited { results, .. } => match results.as_slice() {
            [CommandResult::NoteInserted { event, note }] => (*event, *note),
            other => panic!("expected one inserted note, got {other:?}"),
        },
        other => panic!("expected a committed edit, got {other:?}"),
    }
}

/// What a client can observe of a session. A refused request must leave all
/// of it as it was.
#[derive(Debug, Eq, PartialEq)]
struct Observed {
    revision: Revision,
    snapshot: Project,
    undo: Vec<TransactionId>,
    redo: Vec<TransactionId>,
}

fn observe(service: &CommandService) -> Observed {
    Observed {
        revision: service.revision(),
        snapshot: service.snapshot().clone(),
        undo: undo_stack(service),
        redo: redo_stack(service),
    }
}

/// The music of a snapshot: its identity, timeline and score, without the
/// record of identities that a session has issued.
fn music(project: &Project) -> (ProjectId, &Timeline, Option<&Score>) {
    (project.id(), project.timeline(), project.score())
}

/// Every note of a snapshot as notation, tablature and playback show it.
fn descriptions(project: &Project) -> Vec<NoteDescription> {
    project.describe_notes().collect()
}

/// The events of one voice of a snapshot.
fn events_of(project: &Project, slot: VoiceSlot) -> &[Event] {
    project
        .score()
        .and_then(|score| score.voice(slot))
        .expect("the score has this voice")
        .events()
}

/// Submits an action based on the current revision and expects it to be
/// accepted.
fn accept(service: &mut CommandService, operation_value: u128, action: Action) -> Receipt {
    let current = service.revision();
    service
        .submit(request(current, operation_value, action))
        .unwrap_or_else(|error| panic!("operation {operation_value} must be accepted: {error:?}"))
}

/// The refusal of a batch whose command at index `command` failed.
fn rejected(command: usize, reason: Rejection) -> Result<Receipt, CommandError> {
    Err(CommandError::Rejected { command, reason })
}

/// Returns the transaction of a committed edit, Undo or Redo.
fn transaction_of(receipt: &Receipt) -> TransactionId {
    receipt
        .transaction()
        .unwrap_or_else(|| panic!("expected a committed change, got {:?}", receipt.outcome))
}

/// Returns what each command of a committed batch did.
fn results_of(receipt: &Receipt) -> &[CommandResult] {
    match &receipt.outcome {
        Outcome::Edited { results, .. } => results,
        other => panic!("expected a committed edit, got {other:?}"),
    }
}

/// Returns the spans that a committed edit, Undo or Redo changed.
fn region_of(receipt: &Receipt) -> &[RegionSpan] {
    match &receipt.outcome {
        Outcome::Edited { region, .. }
        | Outcome::Undone { region, .. }
        | Outcome::Redone { region, .. } => region,
        other => panic!("a receipt without a committed change has no region: {other:?}"),
    }
}

/// Returns the transaction whose change an Undo receipt undid.
fn undone_by(receipt: &Receipt) -> TransactionId {
    match &receipt.outcome {
        Outcome::Undone { undone, .. } => *undone,
        other => panic!("expected an Undo, got {other:?}"),
    }
}

/// Returns the transaction whose change a Redo receipt redid.
fn redone_by(receipt: &Receipt) -> TransactionId {
    match &receipt.outcome {
        Outcome::Redone { redone, .. } => *redone,
        other => panic!("expected a Redo, got {other:?}"),
    }
}

/// Checks that no transaction identity appears twice.
fn assert_distinct(transactions: &[TransactionId]) {
    for (index, transaction) in transactions.iter().enumerate() {
        assert!(
            !transactions[index + 1..].contains(transaction),
            "{transactions:?}"
        );
    }
}

/// A changed span of a voice within one measure.
fn span(voice: VoiceSlot, measure: u128, start: LocalOffset, end: LocalOffset) -> RegionSpan {
    RegionSpan {
        voice,
        measure: measure_id(measure),
        start,
        end,
    }
}

/// Moves `g1` to another fret of its string, spelling a new pitch in G major.
fn g1_to_fret(fret: u8) -> Command {
    Command::ChangeFret {
        note: note_id(G1),
        fingering: fingering(1, fret),
        key: g_major(),
    }
}

/// Asks for a written pitch of a note, on its own string or on a named one.
fn change_written(note: u128, written: SpelledPitch, string_number: Option<u8>) -> Command {
    Command::ChangeWrittenPitch {
        note: note_id(note),
        written,
        string: string_number.map(string),
    }
}

/// Adds a chord tone entered by fret in G major to an event.
fn chord_tone(event: EventRef, string_number: u8, fret: u8) -> Command {
    Command::AddChordTone {
        event,
        input: NoteInput::Fret {
            fingering: fingering(string_number, fret),
            key: g_major(),
        },
    }
}

fn change_duration(event: u128, value: WrittenValue) -> Command {
    Command::ChangeDuration {
        event: EventRef::Existing(event_id(event)),
        value,
    }
}

fn delete_event(event: u128) -> Command {
    Command::DeleteEvent {
        event: EventRef::Existing(event_id(event)),
    }
}

/// A quarter note at 7/2 in bar 1. It would end at 9/2, past the bar line of
/// a 4/4 measure.
fn overflowing_quarter() -> Command {
    insert_note(guitar_voice(), at(BAR_1, 7, 2), quarter_note(), 2, 0)
}

/// The refusal of a batch whose command at index `command` is
/// [`overflowing_quarter`].
fn overflow_at(command: usize) -> Result<Receipt, CommandError> {
    rejected(
        command,
        Rejection::MeasureOverflow {
            position: at(BAR_1, 7, 2),
            end: offset(9, 2),
            measure_length: quarters(4, 1),
        },
    )
}

/// `g1` at another fret of its string, with literal pitches. Its identities,
/// position and duration stay.
fn g1_at(fret: u8, sounding: SpelledPitch, written: SpelledPitch, midi: u8) -> NoteDescription {
    NoteDescription {
        content: DescribedContent::Fretted {
            sounding,
            written,
            midi,
            fingering: fingering(1, fret),
            capo: Capo::NONE,
            let_ring: false,
            palm_mute: false,
            articulation: None,
            harmonic: None,
            vibrato: None,
            bend: None,
        },
        ..expected_g1()
    }
}

/// `g1` at fret 3: G4, written G5, MIDI 67.
fn g1_at_fret_three() -> NoteDescription {
    g1_at(3, natural(Step::G, 4), natural(Step::G, 5), 67)
}

/// B3 on the open second string, a quarter note on beat 2 of bar 1 in the
/// guitar voice: written B4, MIDI 59.
fn b3_on_beat_two(event: EventId, note: NoteId) -> NoteDescription {
    NoteDescription {
        note,
        event,
        position: at(BAR_1, 1, 1),
        end: offset(2, 1),
        content: DescribedContent::Fretted {
            sounding: natural(Step::B, 3),
            written: natural(Step::B, 4),
            midi: 59,
            fingering: fingering(2, 0),
            capo: Capo::NONE,
            let_ring: false,
            palm_mute: false,
            articulation: None,
            harmonic: None,
            vibrato: None,
            bend: None,
        },
        ..expected_g1()
    }
}

/// The event of [`b3_on_beat_two`] with fixture identities.
fn b3_event() -> Event {
    let b3 = fretted(SECOND_NOTE, natural(Step::B, 3), 2, 0);
    event(SECOND_EVENT, at(BAR_1, 1, 1), quarter_note(), b3)
}

/// The reference fixture with B3 after `g1` in the same voice.
fn g1_and_b3_project() -> Project {
    project_of([guitar(
        GUITAR,
        GUITAR_STAFF,
        [voice(1, [g1_event(), b3_event()])],
    )])
}

/// A quarter rest on beat 2 of bar 1.
fn rest_event() -> Event {
    Event::rest(event_id(SECOND_EVENT), at(BAR_1, 1, 1), quarter_note()).unwrap()
}

/// C♯4 at fret 2 of string 2 in place of `g1`. Notation shows C♯5.
fn c_sharp_note() -> Note {
    fretted(G1, sharp(Step::C, 4), 2, 2)
}

/// [`c_sharp_note`] respelled by a written override, so notation shows D♭5.
fn d_flat_override_note() -> Note {
    c_sharp_note()
        .with_written_override(flat(Step::D, 5))
        .unwrap()
}

/// The reference fixture with another note in place of `g1`.
fn project_with_g1_as(note: Note) -> Project {
    let replaced = event(G1_EVENT, at(BAR_1, 0, 1), quarter_note(), note);
    project_of([guitar(GUITAR, GUITAR_STAFF, [voice(1, [replaced])])])
}

/// A session other than the reference session, such as a later one.
fn later_session() -> SessionId {
    SessionId::new(SESSION + 1).unwrap()
}

/// A request to the reference project in another session.
fn request_in(
    session: SessionId,
    expected: Revision,
    operation_value: u128,
    action: Action,
) -> Request {
    Request {
        session,
        ..request(expected, operation_value, action)
    }
}

mod reference {
    use super::*;

    #[test]
    fn g1_moves_to_fret_two_and_back_through_undo_retry_and_redo() {
        let start = g1_project();
        let mut service = CommandService::open(start.clone(), session());
        assert_eq!(service.revision(), Revision::INITIAL);
        assert!(undo_stack(&service).is_empty());
        assert!(redo_stack(&service).is_empty());

        // The edit at revision 0 commits one transaction at revision 1.
        let fret_two = request(Revision::INITIAL, 1, g1_to_fret_two());
        let first = service.submit(fret_two.clone()).unwrap();
        assert_eq!(first.operation, operation(1));
        assert_eq!(first.revision, Revision::new(1));
        let Outcome::Edited {
            transaction,
            region,
            results,
            diagnostics,
            placement,
        } = &first.outcome
        else {
            panic!("the fret edit must commit, got {:?}", first.outcome);
        };
        // A fret edit changes no timing and no clip.
        assert!(placement.is_empty());
        let transaction = *transaction;
        assert_eq!(region, &[g1_span()]);
        assert_eq!(results, &[CommandResult::FretChanged { note: note_id(G1) }]);
        assert!(diagnostics.is_empty());
        assert_eq!(service.revision(), Revision::new(1));
        assert_eq!(undo_stack(&service), [transaction]);
        assert!(redo_stack(&service).is_empty());
        let edited = service.snapshot().clone();
        assert_eq!(edited.describe_note(note_id(G1)), Some(g1_at_fret_two()));
        assert!(edited.diagnostics().is_empty());

        // Notation, tablature and playback show the same edited note.
        let views: Vec<NoteDescription> = edited.describe_notes().collect();
        assert_eq!(views.len(), 1);
        let notation = views[0].notation();
        let tablature = views[0].tablature().unwrap();
        let attack = views[0].attack();
        assert_eq!(notation.written(), Some(sharp(Step::F, 5)));
        assert_eq!(tablature.fingering, fingering(1, 2));
        assert_eq!(attack.midi(), Some(66));
        assert_eq!(notation.source, tablature.source);
        assert_eq!(attack.source, tablature.source);
        assert_eq!(
            (tablature.source.note, tablature.source.event),
            (note_id(G1), event_id(G1_EVENT))
        );

        // Undo restores the complete original music at revision 2.
        let undo = request(Revision::new(1), 2, Action::Undo);
        let undone = service.submit(undo).unwrap();
        assert_eq!(undone.revision, Revision::new(2));
        let Outcome::Undone {
            transaction: undo_transaction,
            region,
            undone: undone_transaction,
            placement,
        } = &undone.outcome
        else {
            panic!("the undo must commit, got {:?}", undone.outcome);
        };
        assert!(placement.is_empty());
        assert_eq!(*undone_transaction, transaction);
        assert_ne!(*undo_transaction, transaction);
        assert_eq!(region, &[g1_span()]);
        assert_eq!(service.revision(), Revision::new(2));
        assert_eq!(service.snapshot(), &start);
        assert_eq!(
            service.snapshot().describe_note(note_id(G1)),
            Some(expected_g1())
        );
        assert!(undo_stack(&service).is_empty());
        assert_eq!(redo_stack(&service), [transaction]);

        // Retrying the original request returns its original receipt. It
        // neither reapplies the edit nor clears Redo.
        let retried = service.submit(fret_two).unwrap();
        assert_eq!(retried, first);
        assert_eq!(service.revision(), Revision::new(2));
        assert_eq!(service.snapshot(), &start);
        assert!(undo_stack(&service).is_empty());
        assert_eq!(redo_stack(&service), [transaction]);

        // Redo restores the exact edited music at revision 3.
        let redo = request(Revision::new(2), 3, Action::Redo);
        let redone = service.submit(redo).unwrap();
        assert_eq!(redone.revision, Revision::new(3));
        let Outcome::Redone {
            transaction: redo_transaction,
            region,
            redone: redone_transaction,
            placement,
        } = &redone.outcome
        else {
            panic!("the redo must commit, got {:?}", redone.outcome);
        };
        assert!(placement.is_empty());
        assert_eq!(*redone_transaction, transaction);
        assert_ne!(*redo_transaction, transaction);
        assert_ne!(*redo_transaction, *undo_transaction);
        assert_eq!(region, &[g1_span()]);
        assert_eq!(service.revision(), Revision::new(3));
        assert_eq!(service.snapshot(), &edited);
        assert_eq!(undo_stack(&service), [transaction]);
        assert!(redo_stack(&service).is_empty());
    }
}

mod string_conflicts {
    use super::*;

    #[test]
    fn two_voices_on_one_string_at_once_are_kept_with_a_diagnostic() {
        let second = event(
            SECOND_EVENT,
            at(BAR_1, 0, 1),
            quarter_note(),
            f4_on_first_string(SECOND_NOTE),
        );
        let voices = [voice(1, [g1_event()]), voice(2, [second])];

        let project = project_of([guitar(GUITAR, GUITAR_STAFF, voices)]);

        assert_eq!(
            project.diagnostics(),
            &[Diagnostic::StringConflict {
                note: note_id(SECOND_NOTE),
                other: note_id(G1),
            }]
        );
        let kept = project.describe_note(note_id(SECOND_NOTE)).unwrap();
        assert_eq!(
            (kept.sounding(), kept.fingering(), kept.voice),
            (
                Some(natural(Step::F, 4)),
                Some(fingering(1, 1)),
                guitar_slot(2)
            )
        );
        assert_eq!(project.describe_note(note_id(G1)), Some(expected_g1()));
    }

    #[test]
    fn two_chord_tones_on_one_string_are_kept_with_a_diagnostic() {
        let chord = Event::chord(
            event_id(G1_EVENT),
            at(BAR_1, 0, 1),
            quarter_note(),
            [g1_note(), f4_on_first_string(SECOND_NOTE)],
        )
        .unwrap();

        let project = project_of([guitar(GUITAR, GUITAR_STAFF, [voice(1, [chord])])]);

        assert_eq!(
            project.diagnostics(),
            &[Diagnostic::StringConflict {
                note: note_id(SECOND_NOTE),
                other: note_id(G1),
            }]
        );
    }

    #[test]
    fn a_long_note_conflicts_with_a_later_note_it_still_covers() {
        let long_g1 = event(G1_EVENT, at(BAR_1, 0, 1), half_note(), g1_note());
        let later = event(
            SECOND_EVENT,
            at(BAR_1, 1, 1),
            quarter_note(),
            f4_on_first_string(SECOND_NOTE),
        );
        let voices = [voice(1, [long_g1]), voice(2, [later])];

        let project = project_of([guitar(GUITAR, GUITAR_STAFF, voices)]);

        assert_eq!(
            project.diagnostics(),
            &[Diagnostic::StringConflict {
                note: note_id(SECOND_NOTE),
                other: note_id(G1),
            }]
        );
    }

    #[test]
    fn notes_that_follow_each_other_on_one_string_do_not_conflict() {
        let next_beat = event(
            SECOND_EVENT,
            at(BAR_1, 1, 1),
            quarter_note(),
            f4_on_first_string(SECOND_NOTE),
        );
        let next_bar = event(
            0x4303,
            at(BAR_2, 0, 1),
            quarter_note(),
            f4_on_first_string(0x5303),
        );
        let voices = [voice(1, [g1_event()]), voice(2, [next_beat, next_bar])];

        let project = project_of([guitar(GUITAR, GUITAR_STAFF, voices)]);

        assert!(project.diagnostics().is_empty());
    }

    #[test]
    fn simultaneous_notes_on_other_strings_or_instruments_do_not_conflict() {
        let b3_open = fretted(SECOND_NOTE, natural(Step::B, 3), 2, 0);
        let other_string = event(SECOND_EVENT, at(BAR_1, 0, 1), quarter_note(), b3_open);
        let e4_open = fretted(0x5303, natural(Step::E, 4), 1, 0);
        let other_guitar = event(0x4303, at(BAR_1, 0, 1), quarter_note(), e4_open);

        let project = project_of([
            guitar(
                GUITAR,
                GUITAR_STAFF,
                [voice(1, [g1_event()]), voice(2, [other_string])],
            ),
            guitar(SECOND_GUITAR, SECOND_STAFF, [voice(1, [other_guitar])]),
        ]);

        assert!(project.diagnostics().is_empty());
    }

    #[test]
    fn a_string_conflict_names_both_notes() {
        let conflict = Diagnostic::StringConflict {
            note: note_id(SECOND_NOTE),
            other: note_id(G1),
        };

        let named: Vec<NoteId> = conflict.notes().collect();

        assert_eq!(named, [note_id(SECOND_NOTE), note_id(G1)]);
    }

    /// `count` simultaneous quarter notes on the open first string: one chord
    /// in voice 1 or one note in each of `count` voices.
    fn on_one_string(count: u128, in_voices: bool) -> Result<Project, StructureError> {
        let e4 = |index: u128| fretted(0x6000 + index, natural(Step::E, 4), 1, 0);
        let voices: Vec<Voice> = if in_voices {
            (0..count)
                .map(|index| {
                    let number = u8::try_from(index + 1).unwrap();
                    voice(
                        number,
                        [event(
                            0x7000 + index,
                            at(BAR_1, 0, 1),
                            quarter_note(),
                            e4(index),
                        )],
                    )
                })
                .collect()
        } else {
            let chord = Event::chord(
                event_id(G1_EVENT),
                at(BAR_1, 0, 1),
                quarter_note(),
                (0..count).map(e4),
            )
            .unwrap();
            vec![voice(1, [chord])]
        };
        try_project_of([guitar(GUITAR, GUITAR_STAFF, voices)])
    }

    #[test]
    fn string_conflicts_past_their_budget_refuse_the_project() {
        let over = Err(StructureError::TooManyStringConflicts {
            part: PartId::new(GUITAR).unwrap(),
            limit: 4_096,
        });

        // 91 notes on one string make 91 * 90 / 2 = 4,095 pairs, 92 make 4,186.
        let within = on_one_string(91, false).unwrap();
        assert_eq!(Project::MAX_STRING_CONFLICTS, 4_096);
        assert_eq!(within.diagnostics().len(), 4_095);
        assert_eq!(on_one_string(92, false).map(|_| ()), over.clone());
        assert_eq!(on_one_string(92, true).map(|_| ()), over);
    }

    #[test]
    fn a_batch_past_the_conflict_budget_is_refused_whatever_it_promises() {
        let start = on_one_string(91, false).unwrap();
        let tone = Command::AddChordTone {
            event: EventRef::Existing(event_id(G1_EVENT)),
            input: NoteInput::Fret {
                fingering: fingering(1, 1),
                key: g_major(),
            },
        };
        let over = Err(CommandError::Invalid(
            StructureError::TooManyStringConflicts {
                part: PartId::new(GUITAR).unwrap(),
                limit: 4_096,
            },
        ));

        for playability in [Playability::Report, Playability::Require] {
            let mut service = CommandService::open(start.clone(), session());
            let batch = Action::Edit {
                commands: vec![tone.clone()],
                playability,
            };

            let refused = service.submit(request(Revision::INITIAL, 1, batch));

            assert_eq!(refused, over);
            assert_eq!(service.snapshot(), &start);
            assert_eq!(service.revision(), Revision::INITIAL);
        }
    }

    #[test]
    fn exactly_the_budget_of_string_conflicts_is_kept() {
        // 91 notes on string 1 make 4,095 pairs and two on string 2 one more.
        let e4 = |index: u128| fretted(0x6000 + index, natural(Step::E, 4), 1, 0);
        let b3 = |index: u128| fretted(0x6100 + index, natural(Step::B, 3), 2, 0);
        let notes = (0..91).map(e4).chain((0..2).map(b3));
        let chord =
            Event::chord(event_id(G1_EVENT), at(BAR_1, 0, 1), quarter_note(), notes).unwrap();

        let project = project_of([guitar(GUITAR, GUITAR_STAFF, [voice(1, [chord])])]);

        assert_eq!(project.diagnostics().len(), Project::MAX_STRING_CONFLICTS);
    }

    /// Three guitar parts, each with one chord of E4 on the open first string
    /// at the start of bar 1, of the given sizes. Part `n` uses part, staff
    /// and event identities `0x2310 + n`, `0x3310 + n` and `0x4310 + n`, and
    /// notes from `0x53_1000 + 0x100 * n`.
    fn three_parts_on_one_string(sizes: [u128; 3]) -> Result<Project, StructureError> {
        let parts = (1..=3).zip(sizes).map(|(n, size)| {
            let notes =
                (0..size).map(|k| fretted(0x53_1000 + 0x100 * n + k, natural(Step::E, 4), 1, 0));
            let chord =
                Event::chord(event_id(0x4310 + n), at(BAR_1, 0, 1), quarter_note(), notes).unwrap();
            guitar(0x2310 + n, 0x3310 + n, [voice(1, [chord])])
        });
        try_project_of(parts)
    }

    #[test]
    fn the_budget_counts_every_part_and_its_refusal_keeps_both_stacks() {
        // Part 1 holds one note, part 2 one pair and part 3 4,095 pairs.
        let start = three_parts_on_one_string([1, 2, 91]).unwrap();
        assert_eq!(start.diagnostics().len(), Project::MAX_STRING_CONFLICTS);
        // A second note in part 1 passes the limit. The running count passes
        // it in part 3, so the error names part 3.
        let over = StructureError::TooManyStringConflicts {
            part: PartId::new(0x2313).unwrap(),
            limit: 4_096,
        };
        assert_eq!(three_parts_on_one_string([2, 2, 91]).map(|_| ()), Err(over));
        let lone = 0x53_1100;
        let to_fret = |fret| Command::ChangeFret {
            note: note_id(lone),
            fingering: fingering(1, fret),
            key: g_major(),
        };
        let mut service = CommandService::open(start, session());
        accept(&mut service, 1, edit([to_fret(2)]));
        accept(&mut service, 2, edit([to_fret(3)]));
        accept(&mut service, 3, Action::Undo);
        let held = observe(&service);
        assert_eq!((held.undo.len(), held.redo.len()), (1, 1));
        let tone = chord_tone(EventRef::Existing(event_id(0x4311)), 1, 3);

        for (operation_value, playability) in [(4, Playability::Report), (5, Playability::Require)]
        {
            let batch = Action::Edit {
                commands: vec![to_fret(4), tone.clone()],
                playability,
            };
            let refused = request(service.revision(), operation_value, batch);
            for _ in 0..2 {
                assert_eq!(
                    service.submit(refused.clone()),
                    Err(CommandError::Invalid(over))
                );
                assert_eq!(observe(&service), held);
            }
        }

        // Redo still finds the edit the refusals left on its stack.
        accept(&mut service, 6, Action::Redo);
        let redone = service.snapshot().describe_note(note_id(lone));
        assert_eq!(
            redone.map(|note| (note.fingering(), note.midi())),
            Some((Some(fingering(1, 3)), Some(67)))
        );
    }
}

mod playability {
    use super::*;

    /// Inserts F4 at fret 1 of string 1 into voice 2, where `g1` sounds.
    fn f4_against_g1() -> Command {
        Command::InsertNote {
            voice: guitar_slot(2),
            position: at(BAR_1, 0, 1),
            value: quarter_note(),
            input: NoteInput::Fret {
                fingering: fingering(1, 1),
                key: g_major(),
            },
        }
    }

    #[test]
    fn a_note_inserted_on_a_sounding_string_is_kept_with_a_diagnostic() {
        let mut service = CommandService::open(two_voice_project(), session());

        let receipt = service
            .submit(request(Revision::INITIAL, 1, edit([f4_against_g1()])))
            .unwrap();

        let Outcome::Edited {
            results,
            diagnostics,
            ..
        } = &receipt.outcome
        else {
            panic!("the insertion must commit, got {:?}", receipt.outcome);
        };
        let [CommandResult::NoteInserted { note, .. }] = results.as_slice() else {
            panic!("one note must be inserted, got {results:?}");
        };
        let conflict = [Diagnostic::StringConflict {
            note: *note,
            other: note_id(G1),
        }];
        assert_eq!(diagnostics.as_slice(), &conflict);
        assert_eq!(service.snapshot().diagnostics(), &conflict);
        let inserted = service.snapshot().describe_note(*note).unwrap();
        assert_eq!(
            (inserted.sounding(), inserted.fingering(), inserted.voice),
            (
                Some(natural(Step::F, 4)),
                Some(fingering(1, 1)),
                guitar_slot(2)
            )
        );
    }

    #[test]
    fn a_batch_that_requires_a_playable_result_rejects_a_string_conflict() {
        let start = two_voice_project();
        let mut service = CommandService::open(start.clone(), session());
        let required = Action::Edit {
            commands: vec![f4_against_g1()],
            playability: Playability::Require,
        };

        let refused = service.submit(request(Revision::INITIAL, 1, required));

        let Err(CommandError::Unplayable {
            diagnostics,
            notes,
            grace_notes,
        }) = refused
        else {
            panic!("the conflict must refuse the batch, got {refused:?}");
        };
        assert!(grace_notes.is_empty());
        assert!(matches!(
            diagnostics.as_slice(),
            [Diagnostic::StringConflict { other, .. }] if *other == note_id(G1)
        ));
        // The new note is located by its command and position, g1 by its
        // identity in the snapshot.
        let [new, old] = notes.as_slice() else {
            panic!("both notes must be located, got {notes:?}");
        };
        assert_eq!((new.created, new.commands.as_slice()), (true, &[0][..]));
        assert_eq!(
            (new.source.voice, new.source.position),
            (guitar_slot(2), at(BAR_1, 0, 1))
        );
        assert_eq!(
            old,
            &located(
                quarter_source(G1, G1_EVENT, guitar_voice(), BAR_1, 0),
                false,
                &[]
            )
        );
        assert_eq!(service.revision(), Revision::INITIAL);
        assert_eq!(service.snapshot(), &start);
        assert!(undo_stack(&service).is_empty());
    }

    #[test]
    fn a_batch_that_requires_a_playable_result_commits_playable_notes() {
        let mut service = CommandService::open(two_voice_project(), session());
        let b3_on_second_string = Command::InsertNote {
            voice: guitar_slot(2),
            position: at(BAR_1, 0, 1),
            value: quarter_note(),
            input: NoteInput::Fret {
                fingering: fingering(2, 0),
                key: g_major(),
            },
        };
        let required = Action::Edit {
            commands: vec![b3_on_second_string],
            playability: Playability::Require,
        };

        let receipt = service
            .submit(request(Revision::INITIAL, 1, required))
            .unwrap();

        assert!(matches!(
            &receipt.outcome,
            Outcome::Edited { diagnostics, .. } if diagnostics.is_empty()
        ));
        assert!(service.snapshot().diagnostics().is_empty());
    }

    #[test]
    fn a_diagnostic_about_an_untouched_note_neither_enters_the_receipt_nor_refuses_the_batch() {
        // B3 stored at fret 1 of string 2, a stop that sounds C4.
        let conflicting = fretted(SECOND_NOTE, natural(Step::B, 3), 2, 1);
        let b3 = event(SECOND_EVENT, at(BAR_1, 1, 1), quarter_note(), conflicting);
        let start = project_of([guitar(GUITAR, GUITAR_STAFF, [voice(1, [g1_event(), b3])])]);
        let existing = [Diagnostic::FingeringConflict {
            note: note_id(SECOND_NOTE),
        }];
        assert_eq!(start.diagnostics(), &existing);
        let mut service = CommandService::open(start, session());
        let required = Action::Edit {
            commands: vec![g1_to_fret(2)],
            playability: Playability::Require,
        };

        let receipt = accept(&mut service, 1, required);

        assert!(matches!(
            &receipt.outcome,
            Outcome::Edited { diagnostics, .. } if diagnostics.is_empty()
        ));
        assert_eq!(service.snapshot().diagnostics(), &existing);
        assert_eq!(
            service.snapshot().describe_note(note_id(G1)),
            Some(g1_at_fret_two())
        );
    }

    /// `g1` as imported with a stop that sounds F4 instead of its E4.
    fn conflicting_g1() -> Project {
        project_with_g1_as(fretted(G1, natural(Step::E, 4), 1, 1))
    }

    #[test]
    fn a_new_length_changes_the_notes_of_its_event_for_the_playability_promise() {
        let conflict = [Diagnostic::FingeringConflict { note: note_id(G1) }];
        let shorter = || edit([change_duration(G1_EVENT, eighth_note())]);
        let required = Action::Edit {
            commands: vec![change_duration(G1_EVENT, eighth_note())],
            playability: Playability::Require,
        };
        let mut strict = CommandService::open(conflicting_g1(), session());
        let mut lenient = CommandService::open(conflicting_g1(), session());

        let refused = strict.submit(request(Revision::INITIAL, 1, required));
        let receipt = accept(&mut lenient, 1, shorter());

        let shortened = NoteSource {
            written_value: eighth_note(),
            length: quarters(1, 2),
            end: offset(1, 2),
            ..quarter_source(G1, G1_EVENT, guitar_voice(), BAR_1, 0)
        };
        assert_eq!(
            refused,
            Err(CommandError::Unplayable {
                diagnostics: conflict.to_vec(),
                notes: vec![located(shortened, false, &[0])],
                grace_notes: vec![],
            })
        );
        assert_eq!(strict.revision(), Revision::INITIAL);
        assert!(matches!(
            &receipt.outcome,
            Outcome::Edited { diagnostics, .. } if diagnostics.as_slice() == conflict
        ));
        let kept = lenient.snapshot().describe_note(note_id(G1)).unwrap();
        assert_eq!(
            (kept.sounding(), kept.fingering(), kept.end),
            (
                Some(natural(Step::E, 4)),
                Some(fingering(1, 1)),
                offset(1, 2)
            )
        );
    }

    #[test]
    fn a_length_left_as_it_was_promises_nothing_about_its_notes() {
        let mut service = CommandService::open(conflicting_g1(), session());
        let required = Action::Edit {
            commands: vec![change_duration(G1_EVENT, quarter_note())],
            playability: Playability::Require,
        };

        let receipt = service
            .submit(request(Revision::INITIAL, 1, required))
            .unwrap();

        assert_eq!(receipt.outcome, Outcome::Unchanged);
    }

    /// `g1` against F4 on its string in voice 2, an imported conflict, with
    /// B3 on beat 2 of voice 1.
    fn conflict_beside_b3() -> Project {
        let f4 = event(
            0x4303,
            at(BAR_1, 0, 1),
            quarter_note(),
            f4_on_first_string(0x5303),
        );
        project_of([guitar(
            GUITAR,
            GUITAR_STAFF,
            [voice(1, [g1_event(), b3_event()]), voice(2, [f4])],
        )])
    }

    #[test]
    fn a_note_that_a_batch_leaves_unchanged_does_not_block_its_promise() {
        let conflict = [Diagnostic::StringConflict {
            note: note_id(0x5303),
            other: note_id(G1),
        }];
        let mut service = CommandService::open(conflict_beside_b3(), session());
        assert_eq!(service.snapshot().diagnostics(), &conflict);
        let required = Action::Edit {
            commands: vec![
                Command::ChangeWrittenPitch {
                    note: note_id(G1),
                    written: natural(Step::E, 5),
                    string: None,
                },
                Command::ChangeFret {
                    note: note_id(SECOND_NOTE),
                    fingering: fingering(2, 1),
                    key: g_major(),
                },
            ],
            playability: Playability::Require,
        };

        let receipt = service
            .submit(request(Revision::INITIAL, 1, required))
            .unwrap();

        assert!(matches!(
            &receipt.outcome,
            Outcome::Edited { diagnostics, .. } if diagnostics.is_empty()
        ));
        assert_eq!(service.snapshot().diagnostics(), &conflict);
        let moved = service
            .snapshot()
            .describe_note(note_id(SECOND_NOTE))
            .unwrap();
        assert_eq!(
            (moved.sounding(), moved.fingering()),
            (Some(natural(Step::C, 4)), Some(fingering(2, 1)))
        );
    }

    /// `g1` with E4 at fret 5 of the second string in voice 2, sounding at
    /// the same time on another string.
    fn e4_beside_g1() -> Project {
        let e4 = event(
            0x4303,
            at(BAR_1, 0, 1),
            quarter_note(),
            fretted(0x5303, natural(Step::E, 4), 2, 5),
        );
        project_of([guitar(
            GUITAR,
            GUITAR_STAFF,
            [voice(1, [g1_event()]), voice(2, [e4])],
        )])
    }

    /// Moves the voice-2 E4 onto the open first string, which `g1` uses.
    fn onto_g1s_string() -> Command {
        Command::ChangeFret {
            note: note_id(0x5303),
            fingering: fingering(1, 0),
            key: g_major(),
        }
    }

    #[test]
    fn a_note_moved_onto_a_sounding_string_is_reported_or_refused() {
        let conflict = [Diagnostic::StringConflict {
            note: note_id(0x5303),
            other: note_id(G1),
        }];
        let mut lenient = CommandService::open(e4_beside_g1(), session());
        let mut strict = CommandService::open(e4_beside_g1(), session());
        let required = Action::Edit {
            commands: vec![onto_g1s_string()],
            playability: Playability::Require,
        };

        let receipt = accept(&mut lenient, 1, edit([onto_g1s_string()]));
        let refused = strict.submit(request(Revision::INITIAL, 1, required));

        assert!(matches!(
            &receipt.outcome,
            Outcome::Edited { diagnostics, .. } if diagnostics.as_slice() == conflict
        ));
        assert_eq!(
            refused,
            Err(CommandError::Unplayable {
                diagnostics: conflict.to_vec(),
                notes: vec![
                    located(
                        quarter_source(0x5303, 0x4303, guitar_slot(2), BAR_1, 0),
                        false,
                        &[0]
                    ),
                    located(
                        quarter_source(G1, G1_EVENT, guitar_voice(), BAR_1, 0),
                        false,
                        &[]
                    ),
                ],
                grace_notes: vec![],
            })
        );
        assert_eq!(strict.snapshot(), &e4_beside_g1());
    }

    #[test]
    fn moving_one_chord_tone_promises_nothing_about_the_others() {
        // The chord's E4 conflicts with F4 in voice 2, as imported. Only its
        // B3 moves.
        let chord = Event::chord(
            event_id(G1_EVENT),
            at(BAR_1, 0, 1),
            quarter_note(),
            [g1_note(), fretted(SECOND_NOTE, natural(Step::B, 3), 2, 0)],
        )
        .unwrap();
        let f4 = event(
            0x4303,
            at(BAR_1, 0, 1),
            quarter_note(),
            f4_on_first_string(0x5303),
        );
        let project = project_of([guitar(
            GUITAR,
            GUITAR_STAFF,
            [voice(1, [chord]), voice(2, [f4])],
        )]);
        let conflict = [Diagnostic::StringConflict {
            note: note_id(0x5303),
            other: note_id(G1),
        }];
        assert_eq!(project.diagnostics(), &conflict);
        let mut service = CommandService::open(project, session());
        let required = Action::Edit {
            commands: vec![Command::ChangeFret {
                note: note_id(SECOND_NOTE),
                fingering: fingering(2, 1),
                key: g_major(),
            }],
            playability: Playability::Require,
        };

        let receipt = service
            .submit(request(Revision::INITIAL, 1, required))
            .unwrap();

        assert!(matches!(
            &receipt.outcome,
            Outcome::Edited { diagnostics, .. } if diagnostics.is_empty()
        ));
        assert_eq!(service.snapshot().diagnostics(), &conflict);
    }

    #[test]
    fn two_new_notes_in_conflict_are_traced_to_their_commands() {
        let mut service = CommandService::open(g1_project(), session());
        let batch = Action::Edit {
            commands: vec![
                insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 1, 0),
                Command::AddChordTone {
                    event: EventRef::Inserted(0),
                    input: NoteInput::Fret {
                        fingering: fingering(1, 1),
                        key: g_major(),
                    },
                },
            ],
            playability: Playability::Require,
        };

        let refused = service.submit(request(Revision::INITIAL, 1, batch));

        let Err(CommandError::Unplayable {
            diagnostics,
            notes,
            grace_notes,
        }) = refused
        else {
            panic!("the two new notes must conflict, got {refused:?}");
        };
        assert!(grace_notes.is_empty());
        let [Diagnostic::StringConflict { note, other }] = diagnostics.as_slice() else {
            panic!("one conflict expected, got {diagnostics:?}");
        };
        let [tone, inserted] = notes.as_slice() else {
            panic!("both notes must be located, got {notes:?}");
        };
        assert_eq!((tone.source.note, inserted.source.note), (*note, *other));
        assert_eq!((tone.created, tone.commands.as_slice()), (true, &[1][..]));
        assert_eq!(
            (inserted.created, inserted.commands.as_slice()),
            (true, &[0][..])
        );
        assert_eq!(tone.source.event, inserted.source.event);
        for located in [tone, inserted] {
            assert_eq!(
                (
                    located.source.voice,
                    located.source.position,
                    located.source.end
                ),
                (guitar_voice(), at(BAR_1, 1, 1), offset(2, 1))
            );
            assert!(
                service
                    .snapshot()
                    .describe_note(located.source.note)
                    .is_none()
            );
        }
        assert_eq!(service.revision(), Revision::INITIAL);
    }

    #[test]
    fn a_longer_event_that_creates_a_conflict_is_traced_to_its_command() {
        let start = g1_and_a_later_f4();
        assert!(start.diagnostics().is_empty());
        let mut service = CommandService::open(start.clone(), session());
        let required = Action::Edit {
            commands: vec![change_duration(G1_EVENT, half_note())],
            playability: Playability::Require,
        };

        let refused = service.submit(request(Revision::INITIAL, 1, required));

        let lengthened = NoteSource {
            written_value: half_note(),
            length: quarters(2, 1),
            end: offset(2, 1),
            ..quarter_source(G1, G1_EVENT, guitar_voice(), BAR_1, 0)
        };
        assert_eq!(
            refused,
            Err(CommandError::Unplayable {
                diagnostics: vec![Diagnostic::StringConflict {
                    note: note_id(0x5303),
                    other: note_id(G1),
                }],
                notes: vec![
                    located(
                        quarter_source(0x5303, 0x4303, guitar_slot(2), BAR_1, 1),
                        false,
                        &[]
                    ),
                    located(lengthened, false, &[0]),
                ],
                grace_notes: vec![],
            })
        );
        assert_eq!(service.snapshot(), &start);
    }
    #[test]
    fn a_note_that_ends_as_it_was_is_located_without_commands() {
        let mut service = CommandService::open(two_voice_project(), session());
        let batch = Action::Edit {
            commands: vec![g1_to_fret(2), g1_to_fret(0), f4_against_g1()],
            playability: Playability::Require,
        };

        let refused = service.submit(request(Revision::INITIAL, 1, batch));

        let Err(CommandError::Unplayable { notes, .. }) = refused else {
            panic!("the new note must conflict with g1, got {refused:?}");
        };
        let [new, old] = notes.as_slice() else {
            panic!("both notes must be located, got {notes:?}");
        };
        assert_eq!((new.created, new.commands.as_slice()), (true, &[2][..]));
        // g1 went to fret 2 and back, so no command changed it.
        assert_eq!(
            old,
            &located(
                quarter_source(G1, G1_EVENT, guitar_voice(), BAR_1, 0),
                false,
                &[]
            )
        );
    }

    #[test]
    fn an_identical_duration_does_not_contribute_to_a_new_chord() {
        let mut service = CommandService::open(g1_project(), session());
        let batch = Action::Edit {
            commands: vec![
                insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 1, 0),
                chord_tone(EventRef::Inserted(0), 1, 3),
                // The new event is a quarter already.
                Command::ChangeDuration {
                    event: EventRef::Inserted(0),
                    value: quarter_note(),
                },
            ],
            playability: Playability::Require,
        };

        let refused = service.submit(request(Revision::INITIAL, 1, batch));

        let Err(CommandError::Unplayable {
            diagnostics,
            notes,
            grace_notes,
        }) = refused
        else {
            panic!("the new chord must conflict on its string, got {refused:?}");
        };
        assert!(grace_notes.is_empty());
        assert_eq!(diagnostics.len(), 1);
        let [tone, inserted] = notes.as_slice() else {
            panic!("both new notes must be located, got {notes:?}");
        };
        assert_eq!((tone.created, tone.commands.as_slice()), (true, &[1][..]));
        assert_eq!(
            (inserted.created, inserted.commands.as_slice()),
            (true, &[0][..])
        );
        assert_eq!(service.revision(), Revision::INITIAL);
        assert_eq!(
            (undo_stack(&service), redo_stack(&service)),
            (vec![], vec![])
        );
    }

    #[test]
    fn steps_that_leave_a_note_as_it_was_do_not_explain_its_conflict() {
        let mut service = CommandService::open(g1_project(), session());
        let batch = Action::Edit {
            commands: vec![
                // g1 is open already.
                g1_to_fret(0),
                // The only step that changes g1.
                g1_to_fret(2),
                chord_tone(EventRef::Existing(event_id(G1_EVENT)), 1, 3),
                // Fret 2 again, and the length g1 already has.
                g1_to_fret(2),
                change_duration(G1_EVENT, quarter_note()),
            ],
            playability: Playability::Require,
        };

        let refused = service.submit(request(Revision::INITIAL, 1, batch));

        let Err(CommandError::Unplayable {
            diagnostics,
            notes,
            grace_notes,
        }) = refused
        else {
            panic!("the chord tone must conflict with g1, got {refused:?}");
        };
        assert!(grace_notes.is_empty());
        let [tone, g1] = notes.as_slice() else {
            panic!("both notes must be located, got {notes:?}");
        };
        assert_eq!(
            diagnostics,
            [Diagnostic::StringConflict {
                note: tone.source.note,
                other: note_id(G1),
            }]
        );
        assert_eq!((tone.created, tone.commands.as_slice()), (true, &[2][..]));
        assert_eq!(
            g1,
            &located(
                quarter_source(G1, G1_EVENT, guitar_voice(), BAR_1, 0),
                false,
                &[1]
            )
        );
        assert_eq!(
            observe(&service),
            Observed {
                revision: Revision::INITIAL,
                snapshot: g1_project(),
                undo: vec![],
                redo: vec![],
            }
        );
    }

    #[test]
    fn an_enharmonic_step_contributes_to_a_later_conflict() {
        let mut service = CommandService::open(project_with_g1_as(c_sharp_note()), session());
        let batch = Action::Edit {
            commands: vec![
                // C sharp 4 respelled as D flat 4, MIDI 61 both, on string 2.
                change_written(G1, flat(Step::D, 5), None),
                // B3 on the same open second string.
                chord_tone(EventRef::Existing(event_id(G1_EVENT)), 2, 0),
            ],
            playability: Playability::Require,
        };

        let refused = service.submit(request(Revision::INITIAL, 1, batch));

        let Err(CommandError::Unplayable { notes, .. }) = refused else {
            panic!("the chord tone must conflict with g1, got {refused:?}");
        };
        let [tone, respelled] = notes.as_slice() else {
            panic!("both notes must be located, got {notes:?}");
        };
        assert_eq!((tone.created, tone.commands.as_slice()), (true, &[1][..]));
        assert_eq!(
            (
                respelled.source.note,
                respelled.created,
                respelled.commands.as_slice()
            ),
            (note_id(G1), false, &[0][..])
        );
    }

    /// The commands that a refused `Require` batch lists for one note.
    fn commands_for(start: Project, commands: Vec<Command>, note: u128) -> Vec<usize> {
        let mut service = CommandService::open(start, session());
        let batch = Action::Edit {
            commands,
            playability: Playability::Require,
        };
        let refused = service.submit(request(Revision::INITIAL, 1, batch));
        let Err(CommandError::Unplayable { notes, .. }) = refused else {
            panic!("the batch must be refused for playability, got {refused:?}");
        };
        notes
            .iter()
            .find(|located| located.source.note == note_id(note))
            .unwrap_or_else(|| panic!("note {note:#x} must be located, got {notes:?}"))
            .commands
            .clone()
    }

    /// `g1` and F4 on its first string in voice 2 from beat 1, so a longer
    /// `g1` meets the F4.
    fn g1_and_a_later_f4() -> Project {
        let f4 = event(
            THIRD_EVENT,
            at(BAR_1, 1, 1),
            quarter_note(),
            f4_on_first_string(THIRD_NOTE),
        );
        project_of([guitar(
            GUITAR,
            GUITAR_STAFF,
            [voice(1, [g1_event()]), voice(2, [f4])],
        )])
    }

    #[test]
    fn removing_a_written_override_contributes() {
        // C sharp 4 written as D flat 5 goes back to C sharp 5: same MIDI
        // number, pitch and stop, another spelling.
        let commands = vec![
            change_written(G1, sharp(Step::C, 5), None),
            chord_tone(EventRef::Existing(event_id(G1_EVENT)), 2, 0),
        ];

        let listed = commands_for(project_with_g1_as(d_flat_override_note()), commands, G1);

        assert_eq!(listed, [0]);
    }

    #[test]
    fn a_fret_changed_back_still_contributes_at_its_step() {
        let commands = vec![
            g1_to_fret(2),
            g1_to_fret(0),
            change_duration(G1_EVENT, half_note()),
        ];

        assert_eq!(commands_for(g1_and_a_later_f4(), commands, G1), [0, 1, 2]);
    }

    #[test]
    fn a_length_changed_back_still_contributes_at_its_step() {
        let commands = vec![
            change_duration(G1_EVENT, half_note()),
            change_duration(G1_EVENT, quarter_note()),
            Command::ChangeFret {
                note: note_id(G1),
                fingering: fingering(2, 5),
                key: g_major(),
            },
        ];

        assert_eq!(commands_for(e4_beside_g1(), commands, G1), [0, 1, 2]);
    }

    #[test]
    fn a_dot_alone_changes_the_length_and_contributes() {
        let dotted_quarter = WrittenValue::new(NoteValue::Quarter, 1).unwrap();
        let commands = vec![change_duration(G1_EVENT, dotted_quarter)];

        assert_eq!(commands_for(g1_and_a_later_f4(), commands, G1), [0]);
    }

    #[test]
    fn a_longer_chord_lists_its_command_for_every_tone() {
        let b3 = fretted(SECOND_NOTE, natural(Step::B, 3), 2, 0);
        let chord = Event::chord(
            event_id(G1_EVENT),
            at(BAR_1, 0, 1),
            quarter_note(),
            [g1_note(), b3],
        )
        .unwrap();
        // C4 at fret 1 of string 2 on beat 1, under the lengthened B3.
        let c4 = event(
            THIRD_EVENT,
            at(BAR_1, 1, 1),
            quarter_note(),
            fretted(THIRD_NOTE, natural(Step::C, 4), 2, 1),
        );
        let start = project_of([guitar(
            GUITAR,
            GUITAR_STAFF,
            [voice(1, [chord]), voice(2, [c4])],
        )]);
        let commands = vec![change_duration(G1_EVENT, half_note())];

        assert_eq!(commands_for(start, commands, SECOND_NOTE), [0]);
    }

    #[test]
    fn a_length_left_as_it_was_keeps_its_result_slot() {
        let commands = vec![
            change_duration(G1_EVENT, quarter_note()),
            change_duration(G1_EVENT, half_note()),
        ];

        assert_eq!(commands_for(g1_and_a_later_f4(), commands, G1), [1]);
    }
}

mod identities {
    use super::*;

    #[test]
    fn an_identity_named_by_a_rejected_batch_is_never_issued() {
        let mut service = CommandService::open(two_voice_project(), session());
        let beat_two = at(BAR_1, 1, 1);
        let clash = edit([
            insert_note(guitar_slot(2), beat_two, quarter_note(), 2, 0),
            insert_rest(guitar_slot(2), beat_two, quarter_note()),
        ]);

        let refused = service.submit(request(Revision::INITIAL, 1, clash));

        let Err(CommandError::Rejected {
            command: 1,
            reason: Rejection::Overlap { voice, other },
        }) = refused
        else {
            panic!("the rest must overlap the new note, got {refused:?}");
        };
        assert_eq!(voice, guitar_slot(2));
        let retry = edit([insert_note(guitar_slot(2), beat_two, quarter_note(), 2, 0)]);
        let receipt = service
            .submit(request(Revision::INITIAL, 2, retry))
            .unwrap();
        let (event, _) = inserted(&receipt);
        assert_ne!(event, other);
    }

    #[test]
    fn undone_identities_are_never_issued_again_even_in_a_later_session() {
        let mut service = CommandService::open(two_voice_project(), session());
        let add = |operation| {
            let note = insert_note(guitar_slot(2), at(BAR_1, 1, 1), quarter_note(), 2, 0);
            (operation, edit([note]))
        };
        let (operation, action) = add(1);
        let first = inserted(
            &service
                .submit(request(Revision::INITIAL, operation, action))
                .unwrap(),
        );
        service
            .submit(request(Revision::new(1), 2, Action::Undo))
            .unwrap();
        let (operation, action) = add(3);
        let second = inserted(
            &service
                .submit(request(Revision::new(2), operation, action))
                .unwrap(),
        );
        service
            .submit(request(Revision::new(3), 4, Action::Undo))
            .unwrap();
        let mut later = CommandService::open(
            service.snapshot().clone(),
            SessionId::new(SESSION + 1).unwrap(),
        );
        // The later session continues the revision of the snapshot it opens.
        let mut later_request = request(later.revision(), 1, add(5).1);
        later_request.session = later.session();
        let third = inserted(&later.submit(later_request).unwrap());

        assert_eq!(service.snapshot().score(), two_voice_project().score());
        let events = [first.0, second.0, third.0];
        let notes = [first.1, second.1, third.1];
        for (index, event) in events.iter().enumerate() {
            assert!(!events[index + 1..].contains(event), "{events:?}");
        }
        for (index, note) in notes.iter().enumerate() {
            assert!(!notes[index + 1..].contains(note), "{notes:?}");
        }
    }

    #[test]
    fn a_project_that_used_every_identity_refuses_new_entities_but_keeps_editing() {
        let last_note = fretted(u128::MAX, natural(Step::E, 4), 1, 0);
        let last = event(G1_EVENT, at(BAR_1, 0, 1), quarter_note(), last_note);
        let start = project_of([guitar(GUITAR, GUITAR_STAFF, [voice(1, [last])])]);
        let mut service = CommandService::open(start, session());
        let before = observe(&service);
        let rest = edit([insert_rest(guitar_voice(), at(BAR_1, 1, 1), quarter_note())]);
        let tone = edit([chord_tone(EventRef::Existing(event_id(G1_EVENT)), 2, 0)]);

        let refused_rest = service.submit(request(Revision::INITIAL, 1, rest));
        let refused_tone = service.submit(request(Revision::INITIAL, 2, tone));

        assert_eq!(refused_rest, rejected(0, Rejection::IdentitiesExhausted));
        assert_eq!(refused_tone, rejected(0, Rejection::IdentitiesExhausted));
        assert_eq!(observe(&service), before);
        let fret_two = Command::ChangeFret {
            note: note_id(u128::MAX),
            fingering: fingering(1, 2),
            key: g_major(),
        };
        let moved = accept(&mut service, 3, edit([fret_two]));
        assert_eq!(
            results_of(&moved),
            [CommandResult::FretChanged {
                note: note_id(u128::MAX)
            }]
        );
        assert_eq!(moved.revision, Revision::new(1));
    }

    #[test]
    fn new_identities_follow_the_largest_identity_even_when_it_is_an_event() {
        // The event identity exceeds every note identity of the project.
        let late_event = event(0x5302, at(BAR_1, 0, 1), quarter_note(), g1_note());
        let project = project_of([guitar(
            GUITAR,
            GUITAR_STAFF,
            [voice(1, [late_event]), voice(2, [])],
        )]);
        let mut service = CommandService::open(project, session());

        let add = insert_note(guitar_slot(2), at(BAR_1, 1, 1), quarter_note(), 2, 0);
        let receipt = accept(&mut service, 1, edit([add]));

        let (event, note) = inserted(&receipt);
        assert_ne!(event, event_id(0x5302));
        assert_ne!(note, note_id(G1));
    }

    #[test]
    fn identities_stay_retired_after_several_undo_steps() {
        let mut service = CommandService::open(two_voice_project(), session());
        let add_at = |beat| {
            edit([insert_note(
                guitar_slot(2),
                at(BAR_1, beat, 1),
                quarter_note(),
                2,
                0,
            )])
        };
        let first = inserted(&accept(&mut service, 1, add_at(1)));
        let second = inserted(&accept(&mut service, 2, add_at(2)));
        accept(&mut service, 3, Action::Undo);
        accept(&mut service, 4, Action::Undo);
        assert_eq!(service.snapshot(), &two_voice_project());

        let third = inserted(&accept(&mut service, 5, add_at(3)));

        for earlier in [first, second] {
            assert_ne!(third.0, earlier.0);
            assert_ne!(third.1, earlier.1);
        }
    }

    // The fixture's largest identity is g1's 0x5301, so the sequential
    // allocator issues 0x5302 and up. Each collision test names on purpose a
    // missing identity that a batch issues to a new entity. A raw identity
    // must only reach entities of the snapshot the batch started from.

    #[test]
    fn a_retry_cannot_bind_a_missing_note_to_a_new_one() {
        let start = g1_project();
        let mut service = CommandService::open(start.clone(), session());
        let missing = note_id(0x5305);
        let batch = Action::Edit {
            commands: vec![
                insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 1, 0),
                Command::ChangeFret {
                    note: missing,
                    fingering: fingering(1, 2),
                    key: g_major(),
                },
            ],
            playability: Playability::Require,
        };
        let attempt = request(Revision::INITIAL, 1, batch);

        // The first attempt issues 0x5302 and 0x5303, the identical retry
        // 0x5304 and 0x5305.
        assert_eq!(
            issued_after(&start, std::slice::from_ref(&attempt)).1,
            missing
        );
        for _ in 0..2 {
            let refused = service.submit(attempt.clone());

            assert_eq!(refused, rejected(1, Rejection::UnknownNote(missing)));
            assert_eq!(service.snapshot(), &start);
            assert_eq!(service.revision(), Revision::INITIAL);
            assert!(undo_stack(&service).is_empty() && redo_stack(&service).is_empty());
        }
    }

    #[test]
    fn a_retry_cannot_bind_a_missing_event_to_a_new_one() {
        let mut service = CommandService::open(g1_project(), session());
        let missing = event_id(0x5304);
        let attempt = request(
            Revision::INITIAL,
            1,
            edit([
                insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 1, 0),
                Command::ChangeDuration {
                    event: EventRef::Existing(missing),
                    value: half_note(),
                },
            ]),
        );

        assert_eq!(
            issued_after(&g1_project(), std::slice::from_ref(&attempt)).0,
            missing
        );
        for _ in 0..2 {
            let refused = service.submit(attempt.clone());

            assert_eq!(refused, rejected(1, Rejection::UnknownEvent(missing)));
            assert_eq!(service.revision(), Revision::INITIAL);
        }
    }

    #[test]
    fn a_raw_note_cannot_bind_a_new_one_after_the_index_exists_or_under_new_operations() {
        let mut service = CommandService::open(g1_project(), session());
        accept(&mut service, 1, edit([g1_to_fret(2)]));
        accept(&mut service, 2, edit([g1_to_fret(3)]));
        accept(&mut service, 3, Action::Undo);
        let held = observe(&service);
        let missing = note_id(0x5305);
        let fret_edit =
            |operation, revision, fret| request(revision, operation, edit([g1_to_fret(fret)]));
        let history = [
            fret_edit(1, Revision::INITIAL, 2),
            fret_edit(2, Revision::new(1), 3),
            request(Revision::new(2), 3, Action::Undo),
            request(
                Revision::new(3),
                4,
                edit([
                    g1_to_fret(4),
                    insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 1, 0),
                ]),
            ),
        ];
        // After the history, operation 4's insertion would issue 0x5302 and
        // 0x5303; the next one 0x5304 and 0x5305.
        assert_eq!(issued_after(&g1_project(), &history).1, missing);

        // Operation 4 issues 0x5302 and 0x5303, operation 5 0x5304 and
        // 0x5305. The fret edit of g1 builds the index before the insertion.
        for operation in [4, 5] {
            let batch = edit([
                g1_to_fret(4),
                insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 1, 0),
                Command::ChangeFret {
                    note: missing,
                    fingering: fingering(1, 2),
                    key: g_major(),
                },
            ]);

            let refused = service.submit(request(held.revision, operation, batch));

            assert_eq!(refused, rejected(2, Rejection::UnknownNote(missing)));
            assert_eq!(observe(&service), held);
        }
    }

    #[test]
    fn a_raw_note_cannot_address_a_chord_tone_added_in_the_same_batch() {
        let mut service = CommandService::open(g1_project(), session());
        let tone = note_id(0x5302);
        let add_tone = Command::AddChordTone {
            event: EventRef::Existing(event_id(G1_EVENT)),
            input: NoteInput::Fret {
                fingering: fingering(2, 0),
                key: g_major(),
            },
        };
        // On a control service the same tone receives 0x5302.
        let mut control = CommandService::open(g1_project(), session());
        let added = accept(&mut control, 1, edit([add_tone.clone()]));
        assert!(matches!(
            results_of(&added),
            [CommandResult::ChordToneAdded { note, .. }] if *note == tone
        ));
        let batch = edit([
            add_tone,
            Command::ChangeWrittenPitch {
                note: tone,
                written: natural(Step::C, 5),
                string: None,
            },
        ]);

        let refused = service.submit(request(Revision::INITIAL, 1, batch));

        assert_eq!(refused, rejected(1, Rejection::UnknownNote(tone)));
    }

    #[test]
    fn a_raw_event_cannot_address_an_event_inserted_in_the_same_batch() {
        let mut service = CommandService::open(g1_project(), session());
        let inserted = event_id(0x5302);
        assert_eq!(issued_after(&g1_project(), &[]).0, inserted);
        let batch = edit([
            insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 1, 0),
            Command::DeleteEvent {
                event: EventRef::Existing(inserted),
            },
        ]);

        let refused = service.submit(request(Revision::INITIAL, 1, batch));

        assert_eq!(refused, rejected(1, Rejection::UnknownEvent(inserted)));
    }

    #[test]
    fn identities_issued_by_a_committed_batch_can_be_targeted_by_the_next() {
        let mut service = CommandService::open(g1_project(), session());
        let added = inserted(&accept(
            &mut service,
            1,
            edit([insert_note(
                guitar_voice(),
                at(BAR_1, 1, 1),
                quarter_note(),
                1,
                0,
            )]),
        ));
        let update = edit([
            Command::ChangeDuration {
                event: EventRef::Existing(added.0),
                value: half_note(),
            },
            Command::ChangeFret {
                note: added.1,
                fingering: fingering(1, 3),
                key: g_major(),
            },
        ]);

        accept(&mut service, 2, update);

        let changed = service.snapshot().describe_note(added.1).unwrap();
        assert_eq!((changed.midi(), changed.length), (Some(67), quarters(2, 1)));
        assert_eq!(service.revision(), Revision::new(2));
    }
}

mod scope_and_retries {
    use super::*;

    #[test]
    fn a_request_for_another_project_is_refused_even_for_a_known_operation() {
        let mut service = CommandService::open(g1_project(), session());
        let accepted = request(Revision::INITIAL, 1, g1_to_fret_two());
        service.submit(accepted.clone()).unwrap();
        let before = observe(&service);
        let other = ProjectId::new(PROJECT + 1).unwrap();

        let retried = service.submit(Request {
            project: other,
            ..accepted.clone()
        });
        let new_operation = service.submit(Request {
            project: other,
            ..request(Revision::new(1), 2, edit([g1_to_fret(3)]))
        });
        let both_wrong = service.submit(Request {
            project: other,
            session: later_session(),
            ..accepted
        });

        for refused in [retried, new_operation, both_wrong] {
            assert_eq!(refused, Err(CommandError::WrongProject(other)));
        }
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn a_request_for_another_session_is_refused_even_for_a_known_operation() {
        let mut service = CommandService::open(g1_project(), session());
        let accepted = request(Revision::INITIAL, 1, g1_to_fret_two());
        service.submit(accepted.clone()).unwrap();
        let before = observe(&service);

        let retried = service.submit(Request {
            session: later_session(),
            ..accepted
        });
        let new_operation = service.submit(request_in(
            later_session(),
            Revision::new(1),
            2,
            edit([g1_to_fret(3)]),
        ));

        for refused in [retried, new_operation] {
            assert_eq!(refused, Err(CommandError::WrongSession(later_session())));
        }
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn a_new_operation_must_name_the_current_revision() {
        let mut service = CommandService::open(g1_project(), session());
        service
            .submit(request(Revision::INITIAL, 1, g1_to_fret_two()))
            .unwrap();
        let before = observe(&service);

        let stale = service.submit(request(Revision::INITIAL, 2, edit([g1_to_fret(3)])));
        let unreached = service.submit(request(Revision::new(2), 3, edit([g1_to_fret(3)])));

        assert_eq!(
            stale,
            Err(CommandError::StaleRevision {
                expected: Revision::INITIAL,
                current: Revision::new(1),
            })
        );
        assert_eq!(
            unreached,
            Err(CommandError::StaleRevision {
                expected: Revision::new(2),
                current: Revision::new(1),
            })
        );
        assert_eq!(observe(&service), before);
        assert_eq!(descriptions(service.snapshot()), [g1_at_fret_two()]);
    }

    #[test]
    fn a_retry_after_a_lost_reply_returns_the_original_receipt() {
        let mut service = CommandService::open(g1_project(), session());
        let fret_two = request(Revision::INITIAL, 1, g1_to_fret_two());
        let first = service.submit(fret_two.clone()).unwrap();
        let after_first = observe(&service);

        let retried = service.submit(fret_two);

        assert_eq!(retried.as_ref(), Ok(&first));
        assert_eq!(observe(&service), after_first);
        assert_eq!(after_first.revision, Revision::new(1));
        assert_eq!(after_first.undo, [transaction_of(&first)]);
        assert!(after_first.redo.is_empty());
        assert_eq!(descriptions(&after_first.snapshot), [g1_at_fret_two()]);
    }

    #[test]
    fn a_duplicate_delivered_after_later_edits_returns_its_original_receipt() {
        let mut service = CommandService::open(g1_project(), session());
        let fret_two = request(Revision::INITIAL, 1, g1_to_fret_two());
        let first = service.submit(fret_two.clone()).unwrap();
        let second = service
            .submit(request(Revision::new(1), 2, edit([g1_to_fret(3)])))
            .unwrap();
        let after_second = observe(&service);

        let duplicate = service.submit(fret_two).unwrap();

        assert_eq!(duplicate, first);
        assert_eq!(duplicate.revision, Revision::new(1));
        assert_eq!(observe(&service), after_second);
        assert_eq!(service.revision(), Revision::new(2));
        assert_eq!(
            undo_stack(&service),
            [transaction_of(&first), transaction_of(&second)]
        );
        assert_eq!(descriptions(service.snapshot()), [g1_at_fret_three()]);
    }

    #[test]
    fn the_same_operation_with_other_arguments_conflicts_and_changes_nothing() {
        let mut service = CommandService::open(g1_project(), session());
        service
            .submit(request(Revision::INITIAL, 1, g1_to_fret_two()))
            .unwrap();
        let before = observe(&service);
        let stricter = Action::Edit {
            commands: vec![g1_to_fret(2)],
            playability: Playability::Require,
        };

        let fret_three = service.submit(request(Revision::INITIAL, 1, edit([g1_to_fret(3)])));
        let required = service.submit(request(Revision::INITIAL, 1, stricter));
        let undo = service.submit(request(Revision::INITIAL, 1, Action::Undo));

        for refused in [fret_three, required, undo] {
            assert_eq!(refused, Err(CommandError::OperationConflict(operation(1))));
        }
        assert_eq!(observe(&service), before);
        assert_eq!(descriptions(service.snapshot()), [g1_at_fret_two()]);
    }

    #[test]
    fn the_same_operation_based_on_another_revision_conflicts() {
        let mut service = CommandService::open(g1_project(), session());
        service
            .submit(request(Revision::INITIAL, 1, g1_to_fret_two()))
            .unwrap();
        let before = observe(&service);

        // Revision 1 is current, so only the earlier acceptance of operation 1
        // makes this request a conflict.
        let rebased = service.submit(request(Revision::new(1), 1, g1_to_fret_two()));

        assert_eq!(rebased, Err(CommandError::OperationConflict(operation(1))));
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn rapid_edits_each_based_on_the_acknowledged_revision_all_commit() {
        let mut service = CommandService::open(g1_project(), session());

        let first = service
            .submit(request(Revision::INITIAL, 1, g1_to_fret_two()))
            .unwrap();
        let second = service
            .submit(request(first.revision, 2, edit([g1_to_fret(3)])))
            .unwrap();
        let third = service
            .submit(request(second.revision, 3, edit([g1_to_fret(5)])))
            .unwrap();
        let outdated = service.submit(request(second.revision, 4, edit([g1_to_fret(7)])));

        assert_eq!(
            [first.revision, second.revision, third.revision],
            [Revision::new(1), Revision::new(2), Revision::new(3)]
        );
        let transactions = [&first, &second, &third].map(transaction_of);
        assert_distinct(&transactions);
        assert_eq!(undo_stack(&service), transactions);
        assert_eq!(
            outdated,
            Err(CommandError::StaleRevision {
                expected: Revision::new(2),
                current: Revision::new(3),
            })
        );
        assert_eq!(service.revision(), Revision::new(3));
        assert_eq!(
            descriptions(service.snapshot()),
            [g1_at(5, natural(Step::A, 4), natural(Step::A, 5), 69)]
        );
    }

    #[test]
    fn a_refused_request_leaves_no_receipt() {
        let mut service = CommandService::open(g1_project(), session());
        let past_the_neck = request(
            Revision::INITIAL,
            1,
            edit([Command::ChangeFret {
                note: note_id(G1),
                fingering: fingering(1, 23),
                key: g_major(),
            }]),
        );
        let fret_out_of_range = rejected(
            0,
            Rejection::Note(EditError::FretOutOfRange {
                fingering: fingering(1, 23),
                capo: Capo::NONE,
                highest_fret: Fret::new(22),
            }),
        );

        // Nothing records a refusal, so the same request is evaluated again.
        assert_eq!(service.submit(past_the_neck.clone()), fret_out_of_range);
        assert_eq!(service.submit(past_the_neck), fret_out_of_range);
        assert_eq!(
            service.submit(request(Revision::INITIAL, 2, Action::Undo)),
            Err(CommandError::NothingToUndo)
        );
        assert_eq!(
            service.submit(request(Revision::new(5), 3, edit([g1_to_fret(3)]))),
            Err(CommandError::StaleRevision {
                expected: Revision::new(5),
                current: Revision::INITIAL,
            })
        );

        // So each refused operation identity is free for another request.
        let fret_two = service
            .submit(request(Revision::INITIAL, 1, g1_to_fret_two()))
            .unwrap();
        let undo = service
            .submit(request(Revision::new(1), 2, Action::Undo))
            .unwrap();
        let fret_three = service
            .submit(request(Revision::new(2), 3, edit([g1_to_fret(3)])))
            .unwrap();

        assert_eq!(
            [fret_two.revision, undo.revision, fret_three.revision],
            [Revision::new(1), Revision::new(2), Revision::new(3)]
        );
        assert_eq!(undone_by(&undo), transaction_of(&fret_two));
        assert_eq!(descriptions(service.snapshot()), [g1_at_fret_three()]);
    }
}

mod history {
    use super::*;

    /// A chord on beat 2 of bar 1: C♯4 on string 2, respelled D♭5 by an
    /// override, and the open G3 string.
    fn respelled_chord() -> Event {
        let c_sharp = fretted(SECOND_NOTE, sharp(Step::C, 4), 2, 2)
            .with_written_override(flat(Step::D, 5))
            .unwrap();
        let g3 = fretted(THIRD_NOTE, natural(Step::G, 3), 3, 0);
        Event::chord(
            event_id(SECOND_EVENT),
            at(BAR_1, 1, 1),
            quarter_note(),
            [c_sharp, g3],
        )
        .unwrap()
    }

    #[test]
    fn an_empty_history_refuses_undo_and_redo() {
        let mut service = CommandService::open(g1_project(), session());
        let before = observe(&service);

        let undo = service.submit(request(Revision::INITIAL, 1, Action::Undo));
        let redo = service.submit(request(Revision::INITIAL, 2, Action::Redo));

        assert_eq!(undo, Err(CommandError::NothingToUndo));
        assert_eq!(redo, Err(CommandError::NothingToRedo));
        assert_eq!(observe(&service), before);

        // An edit fills Undo but leaves Redo empty.
        let edited = accept(&mut service, 3, g1_to_fret_two());
        let after_edit = observe(&service);
        let redo = service.submit(request(Revision::new(1), 4, Action::Redo));

        assert_eq!(redo, Err(CommandError::NothingToRedo));
        assert_eq!(observe(&service), after_edit);
        assert_eq!(after_edit.undo, [transaction_of(&edited)]);
    }

    #[test]
    fn undo_and_redo_walk_back_and_forth_through_several_transactions() {
        let start = g1_project();
        let mut service = CommandService::open(start.clone(), session());
        let fret = accept(&mut service, 1, g1_to_fret_two());
        let after_fret = service.snapshot().clone();
        let add = insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 2, 0);
        let added = accept(&mut service, 2, edit([add]));
        let after_add = service.snapshot().clone();
        let deleted = accept(&mut service, 3, edit([delete_event(G1_EVENT)]));
        let after_delete = service.snapshot().clone();
        let [t1, t2, t3] = [&fret, &added, &deleted].map(transaction_of);
        let (b3_event, b3_note) = inserted(&added);
        let b3 = b3_on_beat_two(b3_event, b3_note);

        // Each state with the notes that every view must show in it.
        let at_start = (&start, vec![expected_g1()]);
        let at_fret_two = (&after_fret, vec![g1_at_fret_two()]);
        let with_b3 = (&after_add, vec![g1_at_fret_two(), b3.clone()]);
        let without_g1 = (&after_delete, vec![b3]);
        for (snapshot, shown) in [&at_start, &at_fret_two, &with_b3, &without_g1] {
            assert_eq!(&descriptions(snapshot), shown);
        }

        // The revision, the action, the state it restores, the Undo and Redo
        // stacks afterwards and the transaction it moves between them.
        let walk = [
            (4, Action::Undo, &with_b3, vec![t1, t2], vec![t3], t3),
            (5, Action::Undo, &at_fret_two, vec![t1], vec![t3, t2], t2),
            (6, Action::Redo, &with_b3, vec![t1, t2], vec![t3], t2),
            (7, Action::Undo, &at_fret_two, vec![t1], vec![t3, t2], t2),
            (8, Action::Undo, &at_start, vec![], vec![t3, t2, t1], t1),
            (9, Action::Redo, &at_fret_two, vec![t1], vec![t3, t2], t1),
            (10, Action::Redo, &with_b3, vec![t1, t2], vec![t3], t2),
            (11, Action::Redo, &without_g1, vec![t1, t2, t3], vec![], t3),
        ];
        let mut transactions = vec![t1, t2, t3];
        for (revision, action, (snapshot, shown), undo, redo, moved) in walk {
            let is_undo = action == Action::Undo;
            let operation_value = u128::from(revision);

            let receipt = service
                .submit(request(
                    Revision::new(revision - 1),
                    operation_value,
                    action,
                ))
                .unwrap();

            assert_eq!(receipt.revision, Revision::new(revision));
            let moved_now = if is_undo {
                undone_by(&receipt)
            } else {
                redone_by(&receipt)
            };
            assert_eq!(moved_now, moved, "revision {revision}");
            assert_eq!(
                music(service.snapshot()),
                music(snapshot),
                "revision {revision}"
            );
            assert_eq!(
                &descriptions(service.snapshot()),
                shown,
                "revision {revision}"
            );
            assert_eq!(undo_stack(&service), undo, "revision {revision}");
            assert_eq!(redo_stack(&service), redo, "revision {revision}");
            transactions.push(transaction_of(&receipt));
        }
        assert_distinct(&transactions);
    }

    #[test]
    fn a_fresh_edit_after_undo_clears_redo() {
        let mut service = CommandService::open(g1_project(), session());
        let first = accept(&mut service, 1, g1_to_fret_two());
        accept(&mut service, 2, Action::Undo);
        assert_eq!(redo_stack(&service), [transaction_of(&first)]);

        let fresh = accept(&mut service, 3, edit([g1_to_fret(3)]));

        assert_eq!(fresh.revision, Revision::new(3));
        assert_eq!(undo_stack(&service), [transaction_of(&fresh)]);
        assert!(redo_stack(&service).is_empty());
        assert_eq!(
            service.submit(request(Revision::new(3), 4, Action::Redo)),
            Err(CommandError::NothingToRedo)
        );
        assert_eq!(descriptions(service.snapshot()), [g1_at_fret_three()]);
    }

    #[test]
    fn a_rejected_batch_after_undo_keeps_both_stacks_and_the_snapshot() {
        let mut service = CommandService::open(g1_project(), session());
        let first = accept(&mut service, 1, g1_to_fret_two());
        let second = accept(&mut service, 2, edit([g1_to_fret(3)]));
        accept(&mut service, 3, Action::Undo);
        let held = service.snapshot().clone();
        let before = observe(&service);
        assert_eq!(before.undo, [transaction_of(&first)]);
        assert_eq!(before.redo, [transaction_of(&second)]);

        let refused = service.submit(request(
            Revision::new(3),
            4,
            edit([g1_to_fret(5), overflowing_quarter()]),
        ));

        assert_eq!(refused, overflow_at(1));
        assert_eq!(observe(&service), before);
        assert_eq!(descriptions(&held), [g1_at_fret_two()]);
        assert_eq!(descriptions(service.snapshot()), [g1_at_fret_two()]);

        // Both stacks still work.
        let redone = accept(&mut service, 5, Action::Redo);
        assert_eq!(redone.revision, Revision::new(4));
        assert_eq!(redone_by(&redone), transaction_of(&second));
        assert_eq!(
            undo_stack(&service),
            [transaction_of(&first), transaction_of(&second)]
        );
        assert_eq!(descriptions(service.snapshot()), [g1_at_fret_three()]);
    }

    #[test]
    fn a_batch_that_changes_nothing_after_undo_keeps_both_stacks() {
        let mut service = CommandService::open(g1_project(), session());
        let first = accept(&mut service, 1, g1_to_fret_two());
        let second = accept(&mut service, 2, edit([g1_to_fret(3)]));
        accept(&mut service, 3, Action::Undo);
        let before = observe(&service);

        // After Undo `g1` is at fret 2 again, so this asks for its own stop.
        let same_stop = request(Revision::new(3), 4, g1_to_fret_two());
        let receipt = service.submit(same_stop.clone()).unwrap();

        assert_eq!(
            receipt,
            Receipt {
                operation: operation(4),
                revision: Revision::new(3),
                outcome: Outcome::Unchanged,
            }
        );
        assert_eq!(receipt.transaction(), None);
        assert_eq!(observe(&service), before);
        assert_eq!(before.undo, [transaction_of(&first)]);
        assert_eq!(before.redo, [transaction_of(&second)]);

        // The receipt is recorded like any other.
        let changed = request(Revision::new(3), 4, edit([g1_to_fret(5)]));
        assert_eq!(service.submit(same_stop), Ok(receipt));
        assert_eq!(
            service.submit(changed),
            Err(CommandError::OperationConflict(operation(4)))
        );
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn confirming_the_displayed_written_pitch_changes_nothing() {
        let mut service = CommandService::open(g1_project(), session());
        let before = observe(&service);

        let confirmed = accept(
            &mut service,
            1,
            edit([change_written(G1, natural(Step::E, 5), None)]),
        );

        assert_eq!(confirmed.outcome, Outcome::Unchanged);
        assert_eq!(confirmed.revision, Revision::INITIAL);
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn confirming_a_written_override_changes_nothing() {
        let respelled = project_with_g1_as(d_flat_override_note());
        let mut service = CommandService::open(respelled, session());
        let before = observe(&service);

        let on_its_string = accept(
            &mut service,
            1,
            edit([change_written(G1, flat(Step::D, 5), None)]),
        );
        let on_a_named_string = accept(
            &mut service,
            2,
            edit([change_written(G1, flat(Step::D, 5), Some(2))]),
        );

        assert_eq!(on_its_string.outcome, Outcome::Unchanged);
        assert_eq!(on_a_named_string.outcome, Outcome::Unchanged);
        assert_eq!(observe(&service), before);
        let shown = NoteDescription {
            content: DescribedContent::Fretted {
                sounding: sharp(Step::C, 4),
                written: flat(Step::D, 5),
                midi: 61,
                fingering: fingering(2, 2),
                capo: Capo::NONE,
                let_ring: false,
                palm_mute: false,
                articulation: None,
                harmonic: None,
                vibrato: None,
                bend: None,
            },
            ..expected_g1()
        };
        assert_eq!(descriptions(service.snapshot()), [shown]);
    }

    #[test]
    fn an_enharmonic_respelling_with_the_same_midi_note_commits_and_undo_restores_it() {
        let start = project_with_g1_as(c_sharp_note());
        let mut service = CommandService::open(start.clone(), session());
        let c_sharp = NoteDescription {
            content: DescribedContent::Fretted {
                sounding: sharp(Step::C, 4),
                written: sharp(Step::C, 5),
                midi: 61,
                fingering: fingering(2, 2),
                capo: Capo::NONE,
                let_ring: false,
                palm_mute: false,
                articulation: None,
                harmonic: None,
                vibrato: None,
                bend: None,
            },
            ..expected_g1()
        };
        let d_flat = NoteDescription {
            content: DescribedContent::Fretted {
                sounding: flat(Step::D, 4),
                written: flat(Step::D, 5),
                midi: 61,
                fingering: fingering(2, 2),
                capo: Capo::NONE,
                let_ring: false,
                palm_mute: false,
                articulation: None,
                harmonic: None,
                vibrato: None,
                bend: None,
            },
            ..c_sharp.clone()
        };
        assert_eq!(descriptions(&start), std::slice::from_ref(&c_sharp));

        let respelled = accept(
            &mut service,
            1,
            edit([change_written(G1, flat(Step::D, 5), None)]),
        );

        assert_eq!(respelled.revision, Revision::new(1));
        assert_eq!(
            results_of(&respelled),
            [CommandResult::WrittenPitchChanged { note: note_id(G1) }]
        );
        assert_eq!(region_of(&respelled), [g1_span()]);
        assert_eq!(descriptions(service.snapshot()), [d_flat]);

        let undone = accept(&mut service, 2, Action::Undo);

        assert_eq!(undone.revision, Revision::new(2));
        assert_eq!(music(service.snapshot()), music(&start));
        assert_eq!(descriptions(service.snapshot()), [c_sharp]);
    }

    #[test]
    fn repeated_delivery_of_undo_or_redo_moves_history_once() {
        let mut service = CommandService::open(g1_project(), session());
        let first = accept(&mut service, 1, g1_to_fret_two());
        let second = accept(&mut service, 2, edit([g1_to_fret(3)]));
        let undo = request(Revision::new(2), 3, Action::Undo);
        let undone = service.submit(undo.clone()).unwrap();
        let after_undo = observe(&service);

        assert_eq!(service.submit(undo.clone()).as_ref(), Ok(&undone));
        assert_eq!(observe(&service), after_undo);
        assert_eq!(after_undo.undo, [transaction_of(&first)]);
        assert_eq!(after_undo.redo, [transaction_of(&second)]);
        assert_eq!(descriptions(service.snapshot()), [g1_at_fret_two()]);

        let redo = request(Revision::new(3), 4, Action::Redo);
        let redone = service.submit(redo.clone()).unwrap();
        let after_redo = observe(&service);

        assert_eq!(service.submit(redo), Ok(redone));
        assert_eq!(service.submit(undo), Ok(undone));
        assert_eq!(observe(&service), after_redo);
        assert_eq!(
            after_redo.undo,
            [transaction_of(&first), transaction_of(&second)]
        );
        assert!(after_redo.redo.is_empty());

        // A new Undo must name the current revision like any operation.
        assert_eq!(
            service.submit(request(Revision::new(3), 5, Action::Undo)),
            Err(CommandError::StaleRevision {
                expected: Revision::new(3),
                current: Revision::new(4),
            })
        );
        assert_eq!(observe(&service), after_redo);
    }

    #[test]
    fn undo_restores_a_deleted_chord_with_its_identities_and_redo_deletes_it_again() {
        let start = project_of([guitar(
            GUITAR,
            GUITAR_STAFF,
            [voice(1, [g1_event(), respelled_chord()])],
        )]);
        let mut service = CommandService::open(start.clone(), session());

        let deleted = accept(&mut service, 1, edit([delete_event(SECOND_EVENT)]));

        assert_eq!(
            results_of(&deleted),
            [CommandResult::EventDeleted {
                event: event_id(SECOND_EVENT),
                notes: vec![note_id(SECOND_NOTE), note_id(THIRD_NOTE)],
            }]
        );
        assert_eq!(events_of(service.snapshot(), guitar_voice()), [g1_event()]);

        accept(&mut service, 2, Action::Undo);

        assert_eq!(
            events_of(service.snapshot(), guitar_voice()),
            [g1_event(), respelled_chord()]
        );
        assert_eq!(music(service.snapshot()), music(&start));
        let restored = service
            .snapshot()
            .describe_note(note_id(SECOND_NOTE))
            .unwrap();
        assert_eq!(
            (
                restored.event,
                restored.sounding(),
                restored.written(),
                restored.fingering()
            ),
            (
                event_id(SECOND_EVENT),
                Some(sharp(Step::C, 4)),
                Some(flat(Step::D, 5)),
                Some(fingering(2, 2))
            )
        );

        accept(&mut service, 3, Action::Redo);

        assert_eq!(events_of(service.snapshot(), guitar_voice()), [g1_event()]);
        assert_eq!(service.snapshot().describe_note(note_id(THIRD_NOTE)), None);
    }

    #[test]
    fn a_fresh_session_on_the_result_keeps_the_music_and_starts_without_history() {
        let mut service = CommandService::open(g1_project(), session());
        accept(&mut service, 1, g1_to_fret_two());
        let add = insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 2, 0);
        let added = accept(&mut service, 2, edit([add]));
        let (b3_event, b3_note) = inserted(&added);
        let result = service.snapshot().clone();

        let mut fresh = CommandService::open(result.clone(), later_session());

        assert_eq!(fresh.session(), later_session());
        assert_eq!(fresh.revision(), Revision::new(2));
        assert!(undo_stack(&fresh).is_empty());
        assert!(redo_stack(&fresh).is_empty());
        assert_eq!(fresh.snapshot(), &result);
        assert_eq!(
            descriptions(fresh.snapshot()),
            [g1_at_fret_two(), b3_on_beat_two(b3_event, b3_note)]
        );
        assert_eq!(
            fresh.submit(request_in(
                later_session(),
                Revision::new(2),
                1,
                Action::Undo
            )),
            Err(CommandError::NothingToUndo)
        );
        assert_eq!(music(&service.close()), music(&result));
    }

    #[test]
    fn a_session_opened_on_the_closed_snapshot_never_issues_a_provisional_identity() {
        let start = two_voice_project();
        let mut service = CommandService::open(start.clone(), session());
        let beat_two = at(BAR_1, 1, 1);
        let clash = edit([
            insert_note(guitar_slot(2), beat_two, quarter_note(), 2, 0),
            insert_rest(guitar_slot(2), beat_two, quarter_note()),
        ]);
        let refused = service.submit(request(Revision::INITIAL, 1, clash));
        let Err(CommandError::Rejected {
            command: 1,
            reason: Rejection::Overlap {
                other: provisional, ..
            },
        }) = refused
        else {
            panic!("the rest must overlap the new note, got {refused:?}");
        };

        let closed = service.close();
        assert_eq!(music(&closed), music(&start));
        let mut later = CommandService::open(closed, later_session());
        let add = edit([insert_note(guitar_slot(2), beat_two, quarter_note(), 2, 0)]);
        let receipt = later
            .submit(request_in(later_session(), Revision::INITIAL, 1, add))
            .unwrap();

        let (event, _) = inserted(&receipt);
        assert_ne!(event, provisional);
    }
}

mod batches {
    use super::*;

    #[test]
    fn a_failing_second_command_publishes_nothing() {
        let start = g1_project();
        let mut service = CommandService::open(start.clone(), session());
        let before = observe(&service);

        let refused = service.submit(request(
            Revision::INITIAL,
            1,
            edit([g1_to_fret(2), overflowing_quarter()]),
        ));

        assert_eq!(refused, overflow_at(1));
        assert_eq!(observe(&service), before);
        assert_eq!(service.snapshot(), &start);
        assert_eq!(descriptions(service.snapshot()), [expected_g1()]);
    }

    #[test]
    fn several_commands_commit_as_one_transaction_and_one_undo_step() {
        let start = two_voice_project();
        let mut service = CommandService::open(start.clone(), session());

        let receipt = accept(
            &mut service,
            1,
            edit([
                g1_to_fret(2),
                insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 2, 0),
                insert_rest(guitar_slot(2), at(BAR_1, 0, 1), quarter_note()),
            ]),
        );

        let [
            CommandResult::FretChanged { note: moved },
            CommandResult::NoteInserted {
                event: b3_event,
                note: b3_note,
            },
            CommandResult::RestInserted { event: rest },
        ] = results_of(&receipt)
        else {
            panic!("expected three results, got {:?}", receipt.outcome);
        };
        assert_eq!(*moved, note_id(G1));
        assert_ne!(b3_event, rest);
        assert_eq!(receipt.revision, Revision::new(1));
        assert_eq!(undo_stack(&service), [transaction_of(&receipt)]);
        assert_eq!(
            descriptions(service.snapshot()),
            [g1_at_fret_two(), b3_on_beat_two(*b3_event, *b3_note)]
        );
        let rest_in_voice_two = Event::rest(*rest, at(BAR_1, 0, 1), quarter_note()).unwrap();
        assert_eq!(
            events_of(service.snapshot(), guitar_slot(2)),
            [rest_in_voice_two]
        );

        let undone = accept(&mut service, 2, Action::Undo);

        assert_eq!(undone.revision, Revision::new(2));
        assert_eq!(undone_by(&undone), transaction_of(&receipt));
        assert_eq!(music(service.snapshot()), music(&start));
        assert!(undo_stack(&service).is_empty());
        assert_eq!(redo_stack(&service), [transaction_of(&receipt)]);
    }

    #[test]
    fn a_step_that_changes_nothing_still_orders_the_region_by_first_touch() {
        let in_bar_two = event(
            THIRD_EVENT,
            at(BAR_2, 0, 1),
            quarter_note(),
            fretted(THIRD_NOTE, natural(Step::E, 4), 1, 0),
        );
        let start = project_of([guitar(
            GUITAR,
            GUITAR_STAFF,
            [voice(1, [g1_event(), in_bar_two])],
        )]);
        let to_fret_two = Command::ChangeFret {
            note: note_id(THIRD_NOTE),
            fingering: fingering(1, 2),
            key: g_major(),
        };
        for first in [g1_to_fret(0), change_duration(G1_EVENT, quarter_note())] {
            let mut service = CommandService::open(start.clone(), session());
            let batch = edit([first, to_fret_two.clone(), g1_to_fret(2)]);

            let receipt = accept(&mut service, 1, batch);

            let cells: Vec<_> = region_of(&receipt)
                .iter()
                .map(|span| (span.voice, span.measure))
                .collect();
            assert_eq!(
                cells,
                [
                    (guitar_voice(), measure_id(BAR_1)),
                    (guitar_voice(), measure_id(BAR_2))
                ]
            );
        }
    }

    #[test]
    fn the_region_has_one_span_per_voice_and_measure_in_order_of_first_touch() {
        let mut service = CommandService::open(two_voice_project(), session());

        let receipt = accept(
            &mut service,
            1,
            edit([
                g1_to_fret(2),
                insert_rest(guitar_slot(2), at(BAR_1, 1, 1), half_note()),
                insert_note(guitar_voice(), at(BAR_2, 2, 1), quarter_note(), 2, 0),
                insert_note(guitar_voice(), at(BAR_1, 2, 1), quarter_note(), 2, 0),
            ]),
        );

        // Voice 1 changed from 0 to 1 and from 2 to 3 in bar 1: one span
        // covers both.
        let region = [
            span(guitar_voice(), BAR_1, offset(0, 1), offset(3, 1)),
            span(guitar_slot(2), BAR_1, offset(1, 1), offset(3, 1)),
            span(guitar_voice(), BAR_2, offset(2, 1), offset(3, 1)),
        ];
        assert_eq!(region_of(&receipt), region);
        let undone = accept(&mut service, 2, Action::Undo);
        assert_eq!(region_of(&undone), region);
        let redone = accept(&mut service, 3, Action::Redo);
        assert_eq!(region_of(&redone), region);
    }

    #[test]
    fn each_command_applies_to_the_result_of_the_commands_before_it() {
        let mut service = CommandService::open(g1_project(), session());

        // Each command changes the event that the commands before it left, so
        // the result keeps every change.
        let receipt = accept(
            &mut service,
            1,
            edit([
                g1_to_fret(2),
                g1_to_fret(3),
                chord_tone(EventRef::Existing(event_id(G1_EVENT)), 2, 0),
                change_duration(G1_EVENT, half_note()),
            ]),
        );

        let [
            CommandResult::FretChanged { note: first },
            CommandResult::FretChanged { note: second },
            CommandResult::ChordToneAdded {
                event: holder,
                note,
            },
            CommandResult::DurationChanged { event: lengthened },
        ] = results_of(&receipt)
        else {
            panic!("expected two frets, a chord tone and a duration, got {receipt:?}");
        };
        let b3 = *note;
        assert_eq!((*first, *second), (note_id(G1), note_id(G1)));
        assert_eq!(
            (*holder, *lengthened),
            (event_id(G1_EVENT), event_id(G1_EVENT))
        );
        let chord = Event::chord(
            event_id(G1_EVENT),
            at(BAR_1, 0, 1),
            half_note(),
            [
                Note::fretted(note_id(G1), natural(Step::G, 4), fingering(1, 3)),
                Note::fretted(b3, natural(Step::B, 3), fingering(2, 0)),
            ],
        )
        .unwrap();
        assert_eq!(events_of(service.snapshot(), guitar_voice()), [chord]);
        let half = |note: NoteDescription| NoteDescription {
            written_value: half_note(),
            length: quarters(2, 1),
            end: offset(2, 1),
            ..note
        };
        let b3_in_chord = NoteDescription {
            note: b3,
            content: DescribedContent::Fretted {
                sounding: natural(Step::B, 3),
                written: natural(Step::B, 4),
                midi: 59,
                fingering: fingering(2, 0),
                capo: Capo::NONE,
                let_ring: false,
                palm_mute: false,
                articulation: None,
                harmonic: None,
                vibrato: None,
                bend: None,
            },
            ..expected_g1()
        };
        assert_eq!(
            descriptions(service.snapshot()),
            [half(g1_at_fret_three()), half(b3_in_chord)]
        );
        assert_eq!(
            region_of(&receipt),
            [span(guitar_voice(), BAR_1, offset(0, 1), offset(2, 1))]
        );
        assert_eq!(undo_stack(&service), [transaction_of(&receipt)]);
    }

    #[test]
    fn a_command_cannot_target_an_event_or_note_that_an_earlier_command_deleted() {
        let mut service = CommandService::open(g1_project(), session());
        let before = observe(&service);

        let moved = service.submit(request(
            Revision::INITIAL,
            1,
            edit([delete_event(G1_EVENT), g1_to_fret(2)]),
        ));
        let deleted_twice = service.submit(request(
            Revision::INITIAL,
            2,
            edit([delete_event(G1_EVENT), delete_event(G1_EVENT)]),
        ));

        assert_eq!(moved, rejected(1, Rejection::UnknownNote(note_id(G1))));
        assert_eq!(
            deleted_twice,
            rejected(1, Rejection::UnknownEvent(event_id(G1_EVENT)))
        );
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn a_batch_whose_commands_cancel_out_changes_nothing() {
        let mut service = CommandService::open(g1_project(), session());
        let before = observe(&service);

        let there_and_back = accept(&mut service, 1, edit([g1_to_fret(2), g1_to_fret(0)]));
        let added_and_deleted = accept(
            &mut service,
            2,
            edit([
                insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 2, 0),
                Command::DeleteEvent {
                    event: EventRef::Inserted(0),
                },
            ]),
        );

        for receipt in [there_and_back, added_and_deleted] {
            assert_eq!(receipt.outcome, Outcome::Unchanged);
            assert_eq!(receipt.revision, Revision::INITIAL);
        }
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn a_later_command_can_name_an_event_inserted_earlier_in_the_batch() {
        let mut service = CommandService::open(two_voice_project(), session());

        let receipt = accept(
            &mut service,
            1,
            edit([
                insert_note(guitar_slot(2), at(BAR_1, 1, 1), quarter_note(), 2, 0),
                chord_tone(EventRef::Inserted(0), 3, 0),
                Command::ChangeDuration {
                    event: EventRef::Inserted(0),
                    value: half_note(),
                },
            ]),
        );

        let [
            CommandResult::NoteInserted {
                event: inserted_event,
                note: b3,
            },
            CommandResult::ChordToneAdded {
                event: holder,
                note: g3,
            },
            CommandResult::DurationChanged { event: lengthened },
        ] = results_of(&receipt)
        else {
            panic!("expected a note, a chord tone and a duration, got {receipt:?}");
        };
        assert_eq!((holder, lengthened), (inserted_event, inserted_event));
        assert_ne!(b3, g3);
        let chord = Event::chord(
            *inserted_event,
            at(BAR_1, 1, 1),
            half_note(),
            [
                Note::fretted(*b3, natural(Step::B, 3), fingering(2, 0)),
                Note::fretted(*g3, natural(Step::G, 3), fingering(3, 0)),
            ],
        )
        .unwrap();
        assert_eq!(events_of(service.snapshot(), guitar_slot(2)), [chord]);
        assert_eq!(
            region_of(&receipt),
            [span(guitar_slot(2), BAR_1, offset(1, 1), offset(3, 1))]
        );
    }

    #[test]
    fn a_reference_to_a_command_that_inserted_no_earlier_event_is_rejected() {
        let mut service = CommandService::open(g1_project(), session());
        let before = observe(&service);
        let tone_for = |index| chord_tone(EventRef::Inserted(index), 2, 0);
        let later_insertion = insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 2, 0);

        let later = service.submit(request(
            Revision::INITIAL,
            1,
            edit([tone_for(1), later_insertion]),
        ));
        let itself = service.submit(request(Revision::INITIAL, 2, edit([tone_for(0)])));
        let no_event = service.submit(request(
            Revision::INITIAL,
            3,
            edit([g1_to_fret(2), tone_for(0)]),
        ));
        let beyond = service.submit(request(Revision::INITIAL, 4, edit([tone_for(5)])));

        assert_eq!(later, rejected(0, Rejection::NotInserted(1)));
        assert_eq!(itself, rejected(0, Rejection::NotInserted(0)));
        assert_eq!(no_event, rejected(1, Rejection::NotInserted(0)));
        assert_eq!(beyond, rejected(0, Rejection::NotInserted(5)));
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn an_unknown_target_is_named_with_the_index_of_its_command() {
        let mut service = CommandService::open(g1_project(), session());
        let before = observe(&service);
        let missing_voice = guitar_slot(3);
        let other_staff = VoiceSlot::new(
            StaffId::new(SECOND_STAFF).unwrap(),
            VoiceNumber::new(1).unwrap(),
        );
        let quarter_in = |slot, position| insert_note(slot, position, quarter_note(), 2, 0);
        let missing_fret = Command::ChangeFret {
            note: note_id(MISSING_NOTE),
            fingering: fingering(1, 2),
            key: g_major(),
        };
        let cases = [
            (
                edit([g1_to_fret(2), missing_fret]),
                1,
                Rejection::UnknownNote(note_id(MISSING_NOTE)),
            ),
            (
                edit([change_written(MISSING_NOTE, sharp(Step::F, 5), None)]),
                0,
                Rejection::UnknownNote(note_id(MISSING_NOTE)),
            ),
            (
                edit([change_duration(MISSING_EVENT, half_note())]),
                0,
                Rejection::UnknownEvent(event_id(MISSING_EVENT)),
            ),
            (
                edit([g1_to_fret(2), delete_event(MISSING_EVENT)]),
                1,
                Rejection::UnknownEvent(event_id(MISSING_EVENT)),
            ),
            (
                edit([chord_tone(
                    EventRef::Existing(event_id(MISSING_EVENT)),
                    2,
                    0,
                )]),
                0,
                Rejection::UnknownEvent(event_id(MISSING_EVENT)),
            ),
            (
                edit([quarter_in(missing_voice, at(BAR_1, 1, 1))]),
                0,
                Rejection::UnknownVoice(missing_voice),
            ),
            (
                edit([insert_rest(other_staff, at(BAR_1, 0, 1), quarter_note())]),
                0,
                Rejection::UnknownVoice(other_staff),
            ),
            (
                edit([
                    g1_to_fret(2),
                    quarter_in(guitar_voice(), at(MISSING_BAR, 0, 1)),
                ]),
                1,
                Rejection::UnknownMeasure(measure_id(MISSING_BAR)),
            ),
        ];

        for (operation_value, (action, command, reason)) in (1..).zip(cases) {
            let refused = service.submit(request(Revision::INITIAL, operation_value, action));
            assert_eq!(
                refused,
                rejected(command, reason),
                "operation {operation_value}"
            );
        }
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn the_region_leaves_out_music_that_ends_unchanged() {
        let mut service = CommandService::open(g1_project(), session());
        let there_and_back = [g1_to_fret(2), g1_to_fret(0)];
        let rest_in_bar_two = insert_rest(guitar_voice(), at(BAR_2, 0, 1), quarter_note());

        let receipt = accept(
            &mut service,
            1,
            edit(there_and_back.into_iter().chain([rest_in_bar_two])),
        );

        assert_eq!(
            region_of(&receipt),
            &[span(guitar_voice(), BAR_2, offset(0, 1), offset(1, 1))]
        );
        assert_eq!(
            service.snapshot().describe_note(note_id(G1)),
            Some(expected_g1())
        );
    }

    #[test]
    fn the_region_stays_exact_across_unchanged_events_between_changes() {
        let b3 = |id, measure, beat| {
            event(
                id,
                at(measure, beat, 1),
                quarter_note(),
                fretted(id + 0x1000, natural(Step::B, 3), 2, 0),
            )
        };
        let events = [
            g1_event(),
            b3(0x4303, BAR_1, 3),
            b3(0x4304, BAR_2, 0),
            b3(0x4305, BAR_2, 3),
        ];
        let start = project_of([guitar(GUITAR, GUITAR_STAFF, [voice(1, events)])]);
        let mut service = CommandService::open(start, session());
        let last_b3_to_c4 = Command::ChangeFret {
            note: note_id(0x5305),
            fingering: fingering(2, 1),
            key: g_major(),
        };

        let receipt = accept(&mut service, 1, edit([g1_to_fret(2), last_b3_to_c4]));

        assert_eq!(
            region_of(&receipt),
            &[
                span(guitar_voice(), BAR_1, offset(0, 1), offset(1, 1)),
                span(guitar_voice(), BAR_2, offset(3, 1), offset(4, 1)),
            ]
        );
    }

    #[test]
    fn an_inserted_reference_survives_undo_redo_and_their_retries() {
        let start = g1_project();
        let mut service = CommandService::open(start.clone(), session());
        let batch = request(
            Revision::INITIAL,
            1,
            edit([
                insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 1, 0),
                Command::ChangeDuration {
                    event: EventRef::Inserted(0),
                    value: half_note(),
                },
            ]),
        );
        let receipt = service.submit(batch.clone()).unwrap();
        let changed = service.snapshot().clone();
        let undo = request(Revision::new(1), 2, Action::Undo);
        let undone = service.submit(undo.clone()).unwrap();

        assert_eq!(service.submit(undo), Ok(undone));
        assert_eq!(service.submit(batch), Ok(receipt));
        assert_eq!(
            (service.snapshot(), service.revision()),
            (&start, Revision::new(2))
        );
        assert_eq!(service.redo_stack().len(), 1);
        let redo = request(Revision::new(2), 3, Action::Redo);
        let redone = service.submit(redo.clone()).unwrap();
        assert_eq!(service.submit(redo), Ok(redone));
        assert_eq!(service.undo_stack().len(), 1);
        assert_eq!(
            (service.snapshot(), service.revision()),
            (&changed, Revision::new(3))
        );
    }

    #[test]
    fn an_overlap_inside_a_batch_keeps_both_nonempty_stacks() {
        let mut service = CommandService::open(g1_project(), session());
        accept(&mut service, 1, edit([g1_to_fret(2)]));
        accept(&mut service, 2, edit([g1_to_fret(3)]));
        accept(&mut service, 3, Action::Undo);
        let held = observe(&service);
        let beat_two = insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 1, 0);
        let clash = request(
            held.revision,
            4,
            edit([g1_to_fret(4), beat_two.clone(), beat_two, g1_to_fret(7)]),
        );

        for _ in 0..2 {
            let refused = service.submit(clash.clone());

            assert!(
                matches!(
                    refused,
                    Err(CommandError::Rejected {
                        command: 2,
                        reason: Rejection::Overlap { .. },
                    })
                ),
                "{refused:?}"
            );
            assert_eq!(observe(&service), held);
        }
        accept(&mut service, 5, Action::Redo);
        assert_eq!(
            service
                .snapshot()
                .describe_note(note_id(G1))
                .unwrap()
                .midi(),
            Some(67)
        );
    }
}

mod events {
    use super::*;

    /// The reference fixture with a quarter rest on beat 2.
    fn g1_and_rest_project() -> Project {
        project_of([guitar(
            GUITAR,
            GUITAR_STAFF,
            [voice(1, [g1_event(), rest_event()])],
        )])
    }

    #[test]
    fn an_inserted_rest_sounds_nothing_but_occupies_its_time() {
        let mut service = CommandService::open(g1_project(), session());

        let receipt = accept(
            &mut service,
            1,
            edit([insert_rest(guitar_voice(), at(BAR_1, 1, 1), quarter_note())]),
        );

        let [CommandResult::RestInserted { event: rest }] = results_of(&receipt) else {
            panic!("one rest must be inserted, got {:?}", receipt.outcome);
        };
        let rest = *rest;
        let stored = events_of(service.snapshot(), guitar_voice());
        assert_eq!(
            stored,
            [
                g1_event(),
                Event::rest(rest, at(BAR_1, 1, 1), quarter_note()).unwrap()
            ]
        );
        assert!(stored[1].is_rest());
        assert_eq!(
            (stored[1].position(), stored[1].end()),
            (at(BAR_1, 1, 1), offset(2, 1))
        );
        // Only `g1` is described, so only `g1` has an attack.
        assert_eq!(descriptions(service.snapshot()), [expected_g1()]);
        assert_eq!(
            region_of(&receipt),
            [span(guitar_voice(), BAR_1, offset(1, 1), offset(2, 1))]
        );

        let at_its_onset = insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 2, 0);
        let inside_it = insert_note(guitar_voice(), at(BAR_1, 3, 2), eighth_note(), 2, 0);
        let refused_at_onset = service.submit(request(Revision::new(1), 2, edit([at_its_onset])));
        let refused_inside = service.submit(request(Revision::new(1), 3, edit([inside_it])));

        let overlap = rejected(
            0,
            Rejection::Overlap {
                voice: guitar_voice(),
                other: rest,
            },
        );
        assert_eq!(refused_at_onset, overlap);
        assert_eq!(refused_inside, overlap);
    }

    #[test]
    fn a_chord_tone_joins_the_event_as_a_note_with_its_own_identity() {
        let mut service = CommandService::open(g1_project(), session());

        let receipt = accept(
            &mut service,
            1,
            edit([chord_tone(EventRef::Existing(event_id(G1_EVENT)), 2, 0)]),
        );

        let [
            CommandResult::ChordToneAdded {
                event: holder,
                note,
            },
        ] = results_of(&receipt)
        else {
            panic!("one chord tone must be added, got {:?}", receipt.outcome);
        };
        let b3 = *note;
        assert_eq!(*holder, event_id(G1_EVENT));
        assert_ne!(b3, note_id(G1));
        assert_eq!(region_of(&receipt), [g1_span()]);
        let chord = Event::chord(
            event_id(G1_EVENT),
            at(BAR_1, 0, 1),
            quarter_note(),
            [
                g1_note(),
                Note::fretted(b3, natural(Step::B, 3), fingering(2, 0)),
            ],
        )
        .unwrap();
        assert_eq!(events_of(service.snapshot(), guitar_voice()), [chord]);
        let b3_in_chord = NoteDescription {
            note: b3,
            content: DescribedContent::Fretted {
                sounding: natural(Step::B, 3),
                written: natural(Step::B, 4),
                midi: 59,
                fingering: fingering(2, 0),
                capo: Capo::NONE,
                let_ring: false,
                palm_mute: false,
                articulation: None,
                harmonic: None,
                vibrato: None,
                bend: None,
            },
            ..expected_g1()
        };
        let described = descriptions(service.snapshot());
        assert_eq!(described, [expected_g1(), b3_in_chord]);
        let attacks: Vec<_> = described.iter().map(NoteDescription::attack).collect();
        let midi: Vec<u8> = attacks
            .iter()
            .map(|attack| attack.midi().unwrap())
            .collect();
        assert_eq!(midi, [64, 59]);
        for (note, attack) in described.iter().zip(&attacks) {
            assert_eq!(note.notation().source.event, event_id(G1_EVENT));
            assert_eq!(note.tablature().unwrap().source.event, event_id(G1_EVENT));
            assert_eq!(attack.source.event, event_id(G1_EVENT));
        }
        assert!(service.snapshot().diagnostics().is_empty());
    }

    #[test]
    fn a_rest_cannot_take_a_chord_tone() {
        let mut service = CommandService::open(g1_and_rest_project(), session());
        let before = observe(&service);

        let refused = service.submit(request(
            Revision::INITIAL,
            1,
            edit([chord_tone(EventRef::Existing(event_id(SECOND_EVENT)), 2, 0)]),
        ));

        assert_eq!(
            refused,
            rejected(0, Rejection::RestHasNoNotes(event_id(SECOND_EVENT)))
        );
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn shortening_an_event_leaves_a_gap_that_a_new_event_can_fill() {
        let mut service = CommandService::open(g1_and_b3_project(), session());

        let shortened = accept(
            &mut service,
            1,
            edit([change_duration(G1_EVENT, eighth_note())]),
        );

        assert_eq!(
            results_of(&shortened),
            [CommandResult::DurationChanged {
                event: event_id(G1_EVENT)
            }]
        );
        assert_eq!(region_of(&shortened), [g1_span()]);
        let eighth_g1 = NoteDescription {
            written_value: eighth_note(),
            length: quarters(1, 2),
            end: offset(1, 2),
            ..expected_g1()
        };
        let b3 = b3_on_beat_two(event_id(SECOND_EVENT), note_id(SECOND_NOTE));
        assert_eq!(descriptions(service.snapshot()), [eighth_g1, b3]);
        let onsets: Vec<MeasurePosition> = events_of(service.snapshot(), guitar_voice())
            .iter()
            .map(Event::position)
            .collect();
        assert_eq!(onsets, [at(BAR_1, 0, 1), at(BAR_1, 1, 1)]);

        let quarter_in_gap = insert_note(guitar_voice(), at(BAR_1, 1, 2), quarter_note(), 3, 0);
        let refused = service.submit(request(Revision::new(1), 2, edit([quarter_in_gap])));
        let eighth_in_gap = insert_note(guitar_voice(), at(BAR_1, 1, 2), eighth_note(), 3, 0);
        let filled = accept(&mut service, 3, edit([eighth_in_gap]));

        assert_eq!(
            refused,
            rejected(
                0,
                Rejection::Overlap {
                    voice: guitar_voice(),
                    other: event_id(SECOND_EVENT),
                }
            )
        );
        let (g3_event, g3_note) = inserted(&filled);
        let g3 = NoteDescription {
            note: g3_note,
            event: g3_event,
            position: at(BAR_1, 1, 2),
            written_value: eighth_note(),
            length: quarters(1, 2),
            end: offset(1, 1),
            content: DescribedContent::Fretted {
                sounding: natural(Step::G, 3),
                written: natural(Step::G, 4),
                midi: 55,
                fingering: fingering(3, 0),
                capo: Capo::NONE,
                let_ring: false,
                palm_mute: false,
                articulation: None,
                harmonic: None,
                vibrato: None,
                bend: None,
            },
            ..expected_g1()
        };
        assert_eq!(service.snapshot().describe_note(g3_note), Some(g3));
    }

    #[test]
    fn lengthening_into_the_next_event_is_refused() {
        let mut service = CommandService::open(g1_and_b3_project(), session());
        let before = observe(&service);

        let refused = service.submit(request(
            Revision::INITIAL,
            1,
            edit([change_duration(G1_EVENT, half_note())]),
        ));

        assert_eq!(
            refused,
            rejected(
                0,
                Rejection::Overlap {
                    voice: guitar_voice(),
                    other: event_id(SECOND_EVENT),
                }
            )
        );
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn an_event_may_end_at_the_bar_line_but_not_past_it() {
        let mut service = CommandService::open(g1_project(), session());

        let whole = accept(
            &mut service,
            1,
            edit([change_duration(G1_EVENT, whole_note())]),
        );

        assert_eq!(
            region_of(&whole),
            [span(guitar_voice(), BAR_1, offset(0, 1), offset(4, 1))]
        );
        let whole_g1 = NoteDescription {
            written_value: whole_note(),
            length: quarters(4, 1),
            end: offset(4, 1),
            ..expected_g1()
        };
        assert_eq!(descriptions(service.snapshot()), [whole_g1]);
        let before = observe(&service);

        let refused = service.submit(request(
            Revision::new(1),
            2,
            edit([change_duration(G1_EVENT, dotted_whole_note())]),
        ));

        assert_eq!(
            refused,
            rejected(
                0,
                Rejection::MeasureOverflow {
                    position: at(BAR_1, 0, 1),
                    end: offset(6, 1),
                    measure_length: quarters(4, 1),
                }
            )
        );
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn deleting_an_event_leaves_its_time_empty_and_reports_its_notes() {
        let mut service = CommandService::open(g1_and_b3_project(), session());

        let deleted = accept(&mut service, 1, edit([delete_event(G1_EVENT)]));

        assert_eq!(
            results_of(&deleted),
            [CommandResult::EventDeleted {
                event: event_id(G1_EVENT),
                notes: vec![note_id(G1)],
            }]
        );
        assert_eq!(region_of(&deleted), [g1_span()]);
        assert_eq!(events_of(service.snapshot(), guitar_voice()), [b3_event()]);
        assert_eq!(service.snapshot().describe_note(note_id(G1)), None);

        // The emptied beat takes a new event of its full length.
        let g3 = insert_note(guitar_voice(), at(BAR_1, 0, 1), quarter_note(), 3, 0);
        let refilled = accept(&mut service, 2, edit([g3]));

        assert_eq!(refilled.revision, Revision::new(2));
        let (event, note) = inserted(&refilled);
        assert_ne!(event, event_id(G1_EVENT));
        assert_ne!(note, note_id(G1));
    }

    #[test]
    fn deleting_a_rest_reports_no_notes() {
        let mut service = CommandService::open(g1_and_rest_project(), session());

        let deleted = accept(&mut service, 1, edit([delete_event(SECOND_EVENT)]));

        assert_eq!(
            results_of(&deleted),
            [CommandResult::EventDeleted {
                event: event_id(SECOND_EVENT),
                notes: Vec::new(),
            }]
        );
        assert_eq!(
            region_of(&deleted),
            [span(guitar_voice(), BAR_1, offset(1, 1), offset(2, 1))]
        );
        assert_eq!(events_of(service.snapshot(), guitar_voice()), [g1_event()]);
    }

    #[test]
    fn simultaneous_notes_in_one_voice_are_refused_but_allowed_in_another_voice() {
        let mut service = CommandService::open(two_voice_project(), session());
        let b3_with_g1 = |slot| edit([insert_note(slot, at(BAR_1, 0, 1), quarter_note(), 2, 0)]);

        let same_voice = service.submit(request(Revision::INITIAL, 1, b3_with_g1(guitar_voice())));
        let other_voice = accept(&mut service, 2, b3_with_g1(guitar_slot(2)));

        assert_eq!(
            same_voice,
            rejected(
                0,
                Rejection::Overlap {
                    voice: guitar_voice(),
                    other: event_id(G1_EVENT),
                }
            )
        );
        let (event, note) = inserted(&other_voice);
        let b3 = NoteDescription {
            note,
            event,
            voice: guitar_slot(2),
            content: DescribedContent::Fretted {
                sounding: natural(Step::B, 3),
                written: natural(Step::B, 4),
                midi: 59,
                fingering: fingering(2, 0),
                capo: Capo::NONE,
                let_ring: false,
                palm_mute: false,
                articulation: None,
                harmonic: None,
                vibrato: None,
                bend: None,
            },
            ..expected_g1()
        };
        assert_eq!(descriptions(service.snapshot()), [expected_g1(), b3]);
        assert!(service.snapshot().diagnostics().is_empty());
    }

    #[test]
    fn the_start_of_bar_two_is_distinct_from_the_start_of_bar_one() {
        let mut service = CommandService::open(g1_project(), session());

        let receipt = accept(
            &mut service,
            1,
            edit([insert_note(
                guitar_voice(),
                at(BAR_2, 0, 1),
                quarter_note(),
                1,
                0,
            )]),
        );

        let (event, note) = inserted(&receipt);
        assert_eq!(
            region_of(&receipt),
            [span(guitar_voice(), BAR_2, offset(0, 1), offset(1, 1))]
        );
        let e4_in_bar_two = NoteDescription {
            note,
            event,
            position: at(BAR_2, 0, 1),
            ..expected_g1()
        };
        assert_eq!(
            descriptions(service.snapshot()),
            [expected_g1(), e4_in_bar_two]
        );
        assert!(service.snapshot().diagnostics().is_empty());
    }

    #[test]
    fn an_event_whose_end_cannot_be_represented_is_refused() {
        let mut service = CommandService::open(g1_project(), session());
        let before = observe(&service);
        let far = MeasurePosition::new(measure_id(BAR_1), offset(i64::MAX, 1));

        let refused = service.submit(request(
            Revision::INITIAL,
            1,
            edit([insert_rest(guitar_voice(), far, quarter_note())]),
        ));

        assert_eq!(
            refused,
            rejected(0, Rejection::Value(ValueError::ArithmeticOverflow))
        );
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn a_chord_tone_for_a_rest_is_refused_for_the_rest_before_its_stop_is_checked() {
        let mut service = CommandService::open(g1_project(), session());
        let batch = edit([
            insert_rest(guitar_voice(), at(BAR_1, 1, 1), quarter_note()),
            Command::AddChordTone {
                event: EventRef::Inserted(0),
                input: NoteInput::Fret {
                    fingering: fingering(7, 0),
                    key: g_major(),
                },
            },
        ]);

        let refused = service.submit(request(Revision::INITIAL, 1, batch));

        assert!(
            matches!(
                refused,
                Err(CommandError::Rejected {
                    command: 1,
                    reason: Rejection::RestHasNoNotes(_),
                })
            ),
            "{refused:?}"
        );
    }

    /// One note of each string, `count` notes in all, at the start of bar 1.
    fn chord_of(count: u128) -> Event {
        let notes = (0..count).map(|index| {
            let string = u8::try_from(index % 6).unwrap() + 1;
            let open = [
                natural(Step::E, 4),
                natural(Step::B, 3),
                natural(Step::G, 3),
                natural(Step::D, 3),
                natural(Step::A, 2),
                natural(Step::E, 2),
            ];
            fretted(0x6000 + index, open[usize::from(string - 1)], string, 0)
        });
        Event::chord(event_id(G1_EVENT), at(BAR_1, 0, 1), quarter_note(), notes).unwrap()
    }

    #[test]
    fn a_chord_holds_at_most_one_hundred_twenty_eight_notes() {
        let note = g1_note();
        let quarter = || (event_id(G1_EVENT), at(BAR_1, 0, 1), quarter_note());

        let declared_reads = Cell::new(0);
        let declared = Event::chord(
            quarter().0,
            quarter().1,
            quarter().2,
            std::iter::repeat_n(note.clone(), usize::MAX)
                .inspect(|_| declared_reads.set(declared_reads.get() + 1)),
        );
        let reads = Cell::new(0);
        let hidden = std::iter::repeat(note.clone())
            .inspect(|_| reads.set(reads.get() + 1))
            .filter(|_| true);
        let unknown = Event::chord(quarter().0, quarter().1, quarter().2, hidden);
        let full = Event::chord(
            quarter().0,
            quarter().1,
            quarter().2,
            (0..128).map(|index| fretted(0x6000 + index, natural(Step::E, 4), 1, 0)),
        );

        assert_eq!(Event::MAX_NOTES, 128);
        assert_eq!(declared, Err(ValueError::TooManyNotes));
        assert_eq!(declared_reads.get(), 0);
        assert_eq!(unknown, Err(ValueError::TooManyNotes));
        assert_eq!(reads.get(), 129);
        assert_eq!(full.map(|event| event.notes().len()), Ok(128));
    }

    #[test]
    fn a_chord_tone_past_the_limit_is_refused() {
        let start = project_of([guitar(GUITAR, GUITAR_STAFF, [voice(1, [chord_of(128)])])]);
        let mut service = CommandService::open(start.clone(), session());
        let tone = Command::AddChordTone {
            event: EventRef::Existing(event_id(G1_EVENT)),
            input: NoteInput::Fret {
                fingering: fingering(2, 1),
                key: g_major(),
            },
        };

        let refused = service.submit(request(Revision::INITIAL, 1, edit([tone])));

        assert_eq!(
            refused,
            rejected(0, Rejection::Value(ValueError::TooManyNotes))
        );
        assert_eq!(service.snapshot(), &start);
    }
}

mod shared_example {
    use super::*;

    /// One batch for bar 1 of the shared example: a quarter rest on beat 2
    /// and a quarter chord of the open first and second strings on beat 3.
    fn rest_and_open_chord() -> Action {
        edit([
            insert_rest(guitar_voice(), at(BAR_1, 1, 1), quarter_note()),
            insert_note(guitar_voice(), at(BAR_1, 2, 1), quarter_note(), 1, 0),
            chord_tone(EventRef::Inserted(1), 2, 0),
        ])
    }

    #[test]
    fn a_rest_and_an_open_chord_enter_bar_one_as_one_transaction() {
        let mut service = CommandService::open(g1_project(), session());

        let receipt = accept(&mut service, 1, rest_and_open_chord());

        let [
            CommandResult::RestInserted { event: rest },
            CommandResult::NoteInserted {
                event: chord,
                note: e4,
            },
            CommandResult::ChordToneAdded {
                event: holder,
                note: b3,
            },
        ] = results_of(&receipt)
        else {
            panic!("expected a rest, a note and a chord tone, got {receipt:?}");
        };
        let (rest, chord, e4, b3) = (*rest, *chord, *e4, *b3);
        assert_eq!(*holder, chord);
        assert_ne!(rest, chord);
        assert!(![rest, chord].contains(&event_id(G1_EVENT)));
        assert_ne!(e4, b3);
        assert!(![e4, b3].contains(&note_id(G1)));
        assert_eq!(receipt.revision, Revision::new(1));
        assert_eq!(undo_stack(&service), [transaction_of(&receipt)]);
        assert_eq!(
            region_of(&receipt),
            [span(guitar_voice(), BAR_1, offset(1, 1), offset(3, 1))]
        );

        let open_chord = Event::chord(
            chord,
            at(BAR_1, 2, 1),
            quarter_note(),
            [
                Note::fretted(e4, natural(Step::E, 4), fingering(1, 0)),
                Note::fretted(b3, natural(Step::B, 3), fingering(2, 0)),
            ],
        )
        .unwrap();
        let quarter_rest = Event::rest(rest, at(BAR_1, 1, 1), quarter_note()).unwrap();
        let bar_one = events_of(service.snapshot(), guitar_voice());
        assert_eq!(bar_one, [g1_event(), quarter_rest, open_chord]);
        // Beat 4 stays empty: no event reaches past onset 3.
        assert!(bar_one.iter().all(|stored| stored.end() <= offset(3, 1)));

        let chord_e4 = NoteDescription {
            note: e4,
            event: chord,
            position: at(BAR_1, 2, 1),
            end: offset(3, 1),
            ..expected_g1()
        };
        let chord_b3 = NoteDescription {
            note: b3,
            content: DescribedContent::Fretted {
                sounding: natural(Step::B, 3),
                written: natural(Step::B, 4),
                midi: 59,
                fingering: fingering(2, 0),
                capo: Capo::NONE,
                let_ring: false,
                palm_mute: false,
                articulation: None,
                harmonic: None,
                vibrato: None,
                bend: None,
            },
            ..chord_e4.clone()
        };
        assert_eq!(
            descriptions(service.snapshot()),
            [expected_g1(), chord_e4, chord_b3]
        );
        assert!(service.snapshot().diagnostics().is_empty());
    }

    #[test]
    fn a_valid_edit_followed_by_a_measure_overflow_rolls_back() {
        let mut service = CommandService::open(g1_project(), session());
        accept(&mut service, 1, rest_and_open_chord());
        let before = observe(&service);

        let refused = service.submit(request(
            Revision::new(1),
            2,
            edit([g1_to_fret(2), overflowing_quarter()]),
        ));

        assert_eq!(refused, overflow_at(1));
        assert_eq!(observe(&service), before);
        assert_eq!(
            service.snapshot().describe_note(note_id(G1)),
            Some(expected_g1())
        );
    }

    #[test]
    fn proposal_b_from_the_same_base_is_stale_once_proposal_a_commits() {
        let base = g1_project();
        let proposal_a = base
            .propose_fret_edit(note_id(G1), fingering(1, 2), g_major())
            .unwrap();
        let proposal_b = base
            .propose_fret_edit(note_id(G1), fingering(1, 3), g_major())
            .unwrap();
        assert_eq!(
            (proposal_a.preview().written(), proposal_a.preview().midi()),
            (Some(sharp(Step::F, 5)), Some(66))
        );
        assert_eq!(
            (proposal_b.preview().written(), proposal_b.preview().midi()),
            (Some(natural(Step::G, 5)), Some(67))
        );
        assert_eq!(descriptions(&base), [expected_g1()]);
        let mut service = CommandService::open(base, session());
        let accept_a = request(Revision::INITIAL, 1, g1_to_fret_two());
        let accept_b = request(Revision::INITIAL, 2, edit([g1_to_fret(3)]));

        let accepted = service.submit(accept_a.clone()).unwrap();
        let retried = service.submit(accept_a).unwrap();
        let attempted = service.submit(accept_b);
        let undone = service
            .submit(request(Revision::new(1), 3, Action::Undo))
            .unwrap();
        let reused = service.submit(request(Revision::new(2), 1, edit([g1_to_fret(3)])));

        assert_eq!(retried.transaction(), accepted.transaction());
        assert_eq!(
            attempted,
            Err(CommandError::StaleRevision {
                expected: Revision::INITIAL,
                current: Revision::new(1),
            })
        );
        assert_eq!(undone.revision, Revision::new(2));
        assert_eq!(descriptions(service.snapshot()), [expected_g1()]);
        // Exactly one commit of A, now waiting on Redo.
        assert!(undo_stack(&service).is_empty());
        assert_eq!(redo_stack(&service), [transaction_of(&accepted)]);
        assert_eq!(reused, Err(CommandError::OperationConflict(operation(1))));
    }
}

mod written_pitch {
    use super::*;

    #[test]
    fn a_written_pitch_edit_keeps_the_notes_string() {
        let mut service = CommandService::open(g1_project(), session());

        let receipt = accept(
            &mut service,
            1,
            edit([change_written(G1, sharp(Step::F, 5), None)]),
        );

        assert_eq!(
            results_of(&receipt),
            [CommandResult::WrittenPitchChanged { note: note_id(G1) }]
        );
        assert_eq!(region_of(&receipt), [g1_span()]);
        assert_eq!(descriptions(service.snapshot()), [g1_at_fret_two()]);
    }

    #[test]
    fn a_pitch_its_string_cannot_play_lists_the_strings_that_can() {
        let mut service = CommandService::open(g1_project(), session());
        let before = observe(&service);

        // Written C5 sounds C4, MIDI 60, below the open first string.
        let refused = service.submit(request(
            Revision::INITIAL,
            1,
            edit([change_written(G1, natural(Step::C, 5), None)]),
        ));

        let choices = vec![
            fingering(2, 1),
            fingering(3, 5),
            fingering(4, 10),
            fingering(5, 15),
            fingering(6, 20),
        ];
        assert_eq!(refused, rejected(0, Rejection::ChooseString(choices)));
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn naming_a_string_plays_the_written_pitch_there() {
        let mut service = CommandService::open(g1_project(), session());

        let receipt = accept(
            &mut service,
            1,
            edit([change_written(G1, natural(Step::C, 5), Some(2))]),
        );

        assert_eq!(
            results_of(&receipt),
            [CommandResult::WrittenPitchChanged { note: note_id(G1) }]
        );
        let c4 = NoteDescription {
            content: DescribedContent::Fretted {
                sounding: natural(Step::C, 4),
                written: natural(Step::C, 5),
                midi: 60,
                fingering: fingering(2, 1),
                capo: Capo::NONE,
                let_ring: false,
                palm_mute: false,
                articulation: None,
                harmonic: None,
                vibrato: None,
                bend: None,
            },
            ..expected_g1()
        };
        assert_eq!(descriptions(service.snapshot()), [c4]);
    }

    #[test]
    fn a_named_string_must_exist_and_reach_the_pitch() {
        let mut service = CommandService::open(g1_project(), session());
        let before = observe(&service);
        let c5_on = |number| edit([change_written(G1, natural(Step::C, 5), Some(number))]);

        let first_string = service.submit(request(Revision::INITIAL, 1, c5_on(1)));
        let seventh_string = service.submit(request(Revision::INITIAL, 2, c5_on(7)));

        assert_eq!(
            first_string,
            rejected(
                0,
                Rejection::Note(EditError::StringCannotPlay { string: string(1) })
            )
        );
        assert_eq!(
            seventh_string,
            rejected(
                0,
                Rejection::Note(EditError::StringNotOnInstrument {
                    string: string(7),
                    string_count: 6,
                })
            )
        );
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn a_pitch_no_string_can_play_is_refused() {
        let mut service = CommandService::open(g1_project(), session());
        let before = observe(&service);

        // Written C3 sounds C2, below the open sixth string. Written E7 sounds
        // E6, which would need fret 24 of the first string on a 22-fret neck.
        let too_low = service.submit(request(
            Revision::INITIAL,
            1,
            edit([change_written(G1, natural(Step::C, 3), None)]),
        ));
        let too_high = service.submit(request(
            Revision::INITIAL,
            2,
            edit([change_written(G1, natural(Step::E, 7), None)]),
        ));

        for refused in [too_low, too_high] {
            assert_eq!(refused, rejected(0, Rejection::NoPlayableString));
        }
        assert_eq!(observe(&service), before);
    }

    #[test]
    fn the_concert_key_spells_the_pitch_of_a_new_fret() {
        let fret_six_in = |key| {
            let mut service = CommandService::open(g1_project(), session());
            let fret_six = Command::ChangeFret {
                note: note_id(G1),
                fingering: fingering(1, 6),
                key,
            };
            accept(&mut service, 1, edit([fret_six]));
            descriptions(service.snapshot())
        };

        assert_eq!(
            fret_six_in(g_major()),
            [g1_at(6, sharp(Step::A, 4), sharp(Step::A, 5), 70)]
        );
        assert_eq!(
            fret_six_in(f_major()),
            [g1_at(6, flat(Step::B, 4), flat(Step::B, 5), 70)]
        );
    }

    #[test]
    fn a_note_entered_by_written_pitch_keeps_its_spelling() {
        let mut service = CommandService::open(g1_project(), session());
        let d_flat = Command::InsertNote {
            voice: guitar_voice(),
            position: at(BAR_1, 1, 1),
            value: quarter_note(),
            input: NoteInput::Written {
                pitch: flat(Step::D, 5),
                string: string(2),
            },
        };

        let receipt = accept(&mut service, 1, edit([d_flat]));

        let (event, note) = inserted(&receipt);
        let d_flat_described = NoteDescription {
            note,
            event,
            position: at(BAR_1, 1, 1),
            end: offset(2, 1),
            content: DescribedContent::Fretted {
                sounding: flat(Step::D, 4),
                written: flat(Step::D, 5),
                midi: 61,
                fingering: fingering(2, 2),
                capo: Capo::NONE,
                let_ring: false,
                palm_mute: false,
                articulation: None,
                harmonic: None,
                vibrato: None,
                bend: None,
            },
            ..expected_g1()
        };
        assert_eq!(
            descriptions(service.snapshot()),
            [expected_g1(), d_flat_described]
        );
    }

    #[test]
    fn a_new_note_or_stop_off_the_instrument_is_refused() {
        let mut service = CommandService::open(g1_project(), session());
        let before = observe(&service);
        let beat_two = at(BAR_1, 1, 1);
        let c5_on_first_string = Command::InsertNote {
            voice: guitar_voice(),
            position: beat_two,
            value: quarter_note(),
            input: NoteInput::Written {
                pitch: natural(Step::C, 5),
                string: string(1),
            },
        };
        let past_the_neck = insert_note(guitar_voice(), beat_two, quarter_note(), 1, 23);
        let seventh_string = Command::ChangeFret {
            note: note_id(G1),
            fingering: fingering(7, 0),
            key: g_major(),
        };

        let unreachable = service.submit(request(Revision::INITIAL, 1, edit([c5_on_first_string])));
        let too_high = service.submit(request(Revision::INITIAL, 2, edit([past_the_neck])));
        let missing = service.submit(request(Revision::INITIAL, 3, edit([seventh_string])));

        assert_eq!(
            unreachable,
            rejected(
                0,
                Rejection::Note(EditError::StringCannotPlay { string: string(1) })
            )
        );
        assert_eq!(
            too_high,
            rejected(
                0,
                Rejection::Note(EditError::FretOutOfRange {
                    fingering: fingering(1, 23),
                    capo: Capo::NONE,
                    highest_fret: Fret::new(22),
                })
            )
        );
        assert_eq!(
            missing,
            rejected(
                0,
                Rejection::Note(EditError::StringNotOnInstrument {
                    string: string(7),
                    string_count: 6,
                })
            )
        );
        assert_eq!(observe(&service), before);
    }

    /// The one parity check that compares the service with M0.2 proposals
    /// instead of literals: a committed command and a proposal on the same
    /// snapshot must produce the same note and the same views.
    #[test]
    fn committed_edits_match_the_proposals_for_the_same_snapshot() {
        let plain = g1_project();
        let respelled = project_with_g1_as(d_flat_override_note());
        let id = note_id(G1);
        let replacement = |outcome| match outcome {
            WrittenPitchEdit::Replacement(replacement) => replacement,
            other => panic!("expected a replacement, got {other:?}"),
        };
        let stop = |string_number, fret, key| Command::ChangeFret {
            note: id,
            fingering: fingering(string_number, fret),
            key,
        };
        let cases = [
            (
                &plain,
                stop(1, 2, g_major()),
                plain
                    .propose_fret_edit(id, fingering(1, 2), g_major())
                    .unwrap(),
            ),
            (
                &plain,
                stop(1, 6, f_major()),
                plain
                    .propose_fret_edit(id, fingering(1, 6), f_major())
                    .unwrap(),
            ),
            (
                &plain,
                change_written(G1, sharp(Step::F, 5), None),
                replacement(plain.propose_written_pitch(id, sharp(Step::F, 5)).unwrap()),
            ),
            (
                &plain,
                change_written(G1, natural(Step::C, 5), Some(2)),
                plain
                    .propose_written_pitch_on(id, natural(Step::C, 5), string(2))
                    .unwrap(),
            ),
            (
                &respelled,
                stop(3, 6, g_major()),
                respelled
                    .propose_fret_edit(id, fingering(3, 6), g_major())
                    .unwrap(),
            ),
            (
                &respelled,
                stop(2, 3, g_major()),
                respelled
                    .propose_fret_edit(id, fingering(2, 3), g_major())
                    .unwrap(),
            ),
            (
                &respelled,
                change_written(G1, sharp(Step::C, 5), None),
                replacement(
                    respelled
                        .propose_written_pitch(id, sharp(Step::C, 5))
                        .unwrap(),
                ),
            ),
        ];

        for (index, (start, command, proposal)) in cases.into_iter().enumerate() {
            let mut service = CommandService::open(start.clone(), session());
            accept(&mut service, 1, edit([command]));
            let committed = service.snapshot();
            assert_eq!(
                committed.describe_note(id).as_ref(),
                Some(proposal.preview()),
                "case {index}"
            );
            assert_eq!(
                events_of(committed, guitar_voice())[0].notes(),
                [proposal.note().clone()],
                "case {index}"
            );
        }
    }

    #[test]
    fn a_fret_whose_written_pitch_cannot_be_written_is_refused_by_its_command() {
        // A one-string instrument tuned to C8 (MIDI 108). Fret 15 sounds
        // MIDI 123, whose written pitch an octave higher lies past MIDI 127.
        let tuning = Tuning::new([natural(Step::C, 8)]).unwrap();
        let high = InstrumentAssignment::guitar(tuning, Fret::new(22), Capo::NONE).unwrap();
        let c8 = event(
            G1_EVENT,
            at(BAR_1, 0, 1),
            quarter_note(),
            fretted(G1, natural(Step::C, 8), 1, 0),
        );
        let staff = Staff::new(StaffId::new(GUITAR_STAFF).unwrap(), [voice(1, [c8])]).unwrap();
        let part = Part::new(PartId::new(GUITAR).unwrap(), high, [staff]).unwrap();
        let mut service = CommandService::open(project_of([part]), session());

        let refused = service.submit(request(Revision::INITIAL, 1, edit([g1_to_fret(15)])));

        assert_eq!(
            refused,
            rejected(0, Rejection::Note(EditError::UnrepresentableWrittenPitch))
        );
        assert_eq!(service.revision(), Revision::INITIAL);
    }
}

mod sharing {
    use std::ptr;

    use super::*;

    /// Two guitars. The first plays `g1` and then B3 in voice 1 and G3 in
    /// voice 2. The second plays E4.
    fn two_guitar_project() -> Project {
        let g3 = fretted(THIRD_NOTE, natural(Step::G, 3), 3, 0);
        let g3 = event(THIRD_EVENT, at(BAR_1, 0, 1), quarter_note(), g3);
        let e4 = fretted(FOURTH_NOTE, natural(Step::E, 4), 1, 0);
        let e4 = event(FOURTH_EVENT, at(BAR_1, 0, 1), quarter_note(), e4);
        project_of([
            guitar(
                GUITAR,
                GUITAR_STAFF,
                [voice(1, [g1_event(), b3_event()]), voice(2, [g3])],
            ),
            guitar(SECOND_GUITAR, SECOND_STAFF, [voice(1, [e4])]),
        ])
    }

    /// The staff of the first guitar.
    fn first_guitar_staff(project: &Project) -> &Staff {
        &project.score().unwrap().parts()[0].staves()[0]
    }

    /// The staves of the second guitar.
    fn second_guitar_staves(project: &Project) -> &[Staff] {
        project.score().unwrap().parts()[1].staves()
    }

    #[test]
    fn a_fret_edit_copies_only_the_branch_it_changes() {
        let start = two_guitar_project();
        let mut service = CommandService::open(start.clone(), session());

        accept(&mut service, 1, g1_to_fret_two());

        let edited = service.snapshot();
        assert!(ptr::eq(
            start.timeline().measures().as_ptr(),
            edited.timeline().measures().as_ptr()
        ));
        assert!(ptr::eq(
            second_guitar_staves(&start).as_ptr(),
            second_guitar_staves(edited).as_ptr()
        ));
        let (old_staff, new_staff) = (first_guitar_staff(&start), first_guitar_staff(edited));
        assert!(ptr::eq(
            old_staff.voices()[1].events().as_ptr(),
            new_staff.voices()[1].events().as_ptr()
        ));
        let (old_events, new_events) = (
            old_staff.voices()[0].events(),
            new_staff.voices()[0].events(),
        );
        assert!(!ptr::eq(old_events.as_ptr(), new_events.as_ptr()));
        // B3 is untouched, so its notes are shared; `g1` was replaced.
        assert!(ptr::eq(
            old_events[1].notes().as_ptr(),
            new_events[1].notes().as_ptr()
        ));
        assert!(!ptr::eq(
            old_events[0].notes().as_ptr(),
            new_events[0].notes().as_ptr()
        ));
        assert_eq!(start, two_guitar_project());
        assert_eq!(edited.describe_note(note_id(G1)), Some(g1_at_fret_two()));
    }

    #[test]
    fn a_snapshot_held_by_a_reader_never_changes() {
        let mut service = CommandService::open(g1_project(), session());
        let original = service.snapshot().clone();
        accept(&mut service, 1, g1_to_fret_two());
        let after_first = service.snapshot().clone();

        let b3 = insert_note(guitar_voice(), at(BAR_1, 1, 1), quarter_note(), 2, 0);
        accept(&mut service, 2, edit([g1_to_fret(3), b3]));
        accept(&mut service, 3, edit([delete_event(G1_EVENT)]));
        accept(&mut service, 4, Action::Undo);
        accept(&mut service, 5, Action::Undo);

        assert_eq!(original, g1_project());
        assert_eq!(descriptions(&original), [expected_g1()]);
        assert_eq!(descriptions(&after_first), [g1_at_fret_two()]);
        assert_eq!(descriptions(service.snapshot()), [g1_at_fret_two()]);
    }

    #[test]
    fn undo_and_redo_publish_the_stored_branches_again() {
        let start = g1_project();
        let mut service = CommandService::open(start.clone(), session());
        accept(&mut service, 1, g1_to_fret_two());
        let edited = service.snapshot().clone();

        accept(&mut service, 2, Action::Undo);
        let undone = events_of(service.snapshot(), guitar_voice()).as_ptr();
        assert!(ptr::eq(undone, events_of(&start, guitar_voice()).as_ptr()));

        accept(&mut service, 3, Action::Redo);
        let redone = events_of(service.snapshot(), guitar_voice()).as_ptr();
        assert!(ptr::eq(redone, events_of(&edited, guitar_voice()).as_ptr()));
    }

    #[test]
    fn a_rest_a_chord_and_a_shorter_event_share_every_untouched_branch() {
        let start = two_guitar_project();
        let mut service = CommandService::open(start.clone(), session());
        let batch = edit([
            insert_rest(guitar_voice(), at(BAR_1, 2, 1), quarter_note()),
            insert_note(guitar_voice(), at(BAR_1, 3, 1), quarter_note(), 1, 0),
            Command::AddChordTone {
                event: EventRef::Inserted(1),
                input: NoteInput::Fret {
                    fingering: fingering(2, 0),
                    key: g_major(),
                },
            },
            change_duration(G1_EVENT, eighth_note()),
        ]);

        accept(&mut service, 1, batch);

        let edited = service.snapshot();
        assert!(ptr::eq(
            start.timeline().measures().as_ptr(),
            edited.timeline().measures().as_ptr()
        ));
        assert!(ptr::eq(
            second_guitar_staves(&start).as_ptr(),
            second_guitar_staves(edited).as_ptr()
        ));
        let (old_staff, new_staff) = (first_guitar_staff(&start), first_guitar_staff(edited));
        assert!(ptr::eq(
            old_staff.voices()[1].events().as_ptr(),
            new_staff.voices()[1].events().as_ptr()
        ));
        let (old_events, new_events) = (
            old_staff.voices()[0].events(),
            new_staff.voices()[0].events(),
        );
        assert_eq!(new_events.len(), 4);
        // B3 kept its event, so its notes are shared too.
        assert_eq!(new_events[1].id(), event_id(SECOND_EVENT));
        assert!(ptr::eq(
            old_events[1].notes().as_ptr(),
            new_events[1].notes().as_ptr()
        ));
        assert_eq!(start, two_guitar_project());
        assert_eq!(start.revision(), Revision::INITIAL);
    }

    #[test]
    fn an_edit_that_leaves_every_finding_as_it_was_shares_the_diagnostics() {
        // g1 keeps an imported stop that sounds F4 instead of its E4.
        let conflicting = event(
            G1_EVENT,
            at(BAR_1, 0, 1),
            quarter_note(),
            fretted(G1, natural(Step::E, 4), 1, 1),
        );
        let start = project_of([guitar(
            GUITAR,
            GUITAR_STAFF,
            [voice(1, [conflicting, b3_event()])],
        )]);
        let mut service = CommandService::open(start.clone(), session());
        let b3_to_c4 = Command::ChangeFret {
            note: note_id(SECOND_NOTE),
            fingering: fingering(2, 1),
            key: g_major(),
        };

        accept(&mut service, 1, edit([b3_to_c4]));

        let edited = service.snapshot();
        assert_eq!(
            edited.diagnostics(),
            &[Diagnostic::FingeringConflict { note: note_id(G1) }]
        );
        assert!(ptr::eq(
            start.diagnostics().as_ptr(),
            edited.diagnostics().as_ptr()
        ));
    }
    #[test]
    fn findings_replaced_by_as_many_others_are_neither_shared_nor_missed() {
        // g1 keeps an imported stop that sounds F4. E4 on the open first string
        // follows on beat 2.
        let conflicting = event(
            G1_EVENT,
            at(BAR_1, 0, 1),
            quarter_note(),
            fretted(G1, natural(Step::E, 4), 1, 1),
        );
        let next = event(
            SECOND_EVENT,
            at(BAR_1, 1, 1),
            quarter_note(),
            fretted(SECOND_NOTE, natural(Step::E, 4), 1, 0),
        );
        let start = project_of([guitar(
            GUITAR,
            GUITAR_STAFF,
            [voice(1, [conflicting, next]), voice(2, [])],
        )]);
        assert_eq!(
            start.diagnostics(),
            &[Diagnostic::FingeringConflict { note: note_id(G1) }]
        );
        // Deleting g1 removes its finding; F4 against the E4 adds another.
        let swap = |playability| Action::Edit {
            commands: vec![
                Command::DeleteEvent {
                    event: EventRef::Existing(event_id(G1_EVENT)),
                },
                insert_note(guitar_slot(2), at(BAR_1, 1, 1), quarter_note(), 1, 1),
            ],
            playability,
        };
        let against_next = |found: &[Diagnostic]| matches!(found, [Diagnostic::StringConflict { other, .. }] if *other == note_id(SECOND_NOTE));
        let mut strict = CommandService::open(start.clone(), session());
        let mut lenient = CommandService::open(start.clone(), session());

        let refused = strict.submit(request(Revision::INITIAL, 1, swap(Playability::Require)));
        accept(&mut lenient, 1, swap(Playability::Report));

        assert!(
            matches!(&refused, Err(CommandError::Unplayable { diagnostics, .. }) if against_next(diagnostics)),
            "{refused:?}"
        );
        let edited = lenient.snapshot();
        assert!(
            against_next(edited.diagnostics()),
            "{:?}",
            edited.diagnostics()
        );
        assert!(!ptr::eq(
            start.diagnostics().as_ptr(),
            edited.diagnostics().as_ptr()
        ));
    }
}

mod sessions {
    use super::*;

    #[test]
    fn a_session_continues_the_revision_of_the_snapshot_it_opens() {
        let mut first = CommandService::open(g1_project(), session());
        accept(&mut first, 1, g1_to_fret_two());
        accept(&mut first, 2, Action::Undo);
        let closed = first.close();

        let second = CommandService::open(closed.clone(), later_session());

        assert_eq!(closed.revision(), Revision::new(2));
        assert_eq!(second.revision(), Revision::new(2));
        assert_eq!(g1_project().revision(), Revision::INITIAL);
    }

    #[test]
    fn a_late_duplicate_from_an_earlier_session_is_stale_under_a_reused_session() {
        let mut first = CommandService::open(g1_project(), session());
        let fret_two = request(Revision::INITIAL, 1, g1_to_fret_two());
        first.submit(fret_two.clone()).unwrap();
        first
            .submit(request(Revision::new(1), 2, edit([g1_to_fret(3)])))
            .unwrap();

        // The next session reuses the session identity by mistake.
        let mut second = CommandService::open(first.close(), session());
        let late = second.submit(fret_two);

        assert_eq!(
            late,
            Err(CommandError::StaleRevision {
                expected: Revision::INITIAL,
                current: Revision::new(2),
            })
        );
        assert_eq!(
            second.snapshot().describe_note(note_id(G1)),
            Some(g1_at_fret_three())
        );
    }

    #[test]
    fn the_current_snapshot_retires_an_identity_named_by_a_rejected_batch() {
        let mut service = CommandService::open(two_voice_project(), session());
        let beat_two = at(BAR_1, 1, 1);
        let clash = edit([
            insert_note(guitar_slot(2), beat_two, quarter_note(), 2, 0),
            insert_rest(guitar_slot(2), beat_two, quarter_note()),
        ]);
        let refused = service.submit(request(Revision::INITIAL, 1, clash));
        let Err(CommandError::Rejected {
            reason: Rejection::Overlap {
                other: provisional, ..
            },
            ..
        }) = refused
        else {
            panic!("the rest must overlap the new note, got {refused:?}");
        };
        assert_eq!(service.snapshot(), &two_voice_project());

        let mut later = CommandService::open(service.snapshot().clone(), later_session());
        let add = edit([insert_note(guitar_slot(2), beat_two, quarter_note(), 2, 0)]);
        let receipt = later
            .submit(request_in(later_session(), later.revision(), 1, add))
            .unwrap();

        assert_ne!(inserted(&receipt).0, provisional);
    }

    #[test]
    fn the_current_snapshot_retires_identities_of_a_batch_that_changed_nothing() {
        let beat_two = at(BAR_1, 1, 1);
        let add = || edit([insert_note(guitar_slot(2), beat_two, quarter_note(), 2, 0)]);
        let mut control = CommandService::open(two_voice_project(), session());
        let first_issued = inserted(&accept(&mut control, 1, add()));
        let mut service = CommandService::open(two_voice_project(), session());
        let cancelled = edit([
            insert_note(guitar_slot(2), beat_two, quarter_note(), 2, 0),
            Command::DeleteEvent {
                event: EventRef::Inserted(0),
            },
        ]);
        assert_eq!(
            accept(&mut service, 1, cancelled).outcome,
            Outcome::Unchanged
        );

        let mut later = CommandService::open(service.snapshot().clone(), later_session());
        let receipt = later
            .submit(request_in(later_session(), later.revision(), 1, add()))
            .unwrap();

        let issued = inserted(&receipt);
        assert_ne!(issued.0, first_issued.0);
        assert_ne!(issued.1, first_issued.1);
    }

    #[test]
    fn undoing_an_insertion_gives_a_snapshot_equal_to_the_start() {
        let start = two_voice_project();
        let mut service = CommandService::open(start.clone(), session());
        let add = insert_note(guitar_slot(2), at(BAR_1, 1, 1), quarter_note(), 2, 0);
        accept(&mut service, 1, edit([add]));

        accept(&mut service, 2, Action::Undo);

        assert_eq!(service.snapshot(), &start);
        assert_eq!(service.snapshot().revision(), Revision::new(2));
    }

    #[test]
    fn a_request_from_an_earlier_session_is_refused_by_the_next() {
        let mut first = CommandService::open(g1_project(), session());
        let fret_two = request(Revision::INITIAL, 1, g1_to_fret_two());
        first.submit(fret_two.clone()).unwrap();
        let mut second = CommandService::open(first.close(), later_session());

        let refused = second.submit(fret_two);

        assert_eq!(refused, Err(CommandError::WrongSession(session())));
        assert_eq!(second.revision(), Revision::new(1));
        assert!(undo_stack(&second).is_empty() && redo_stack(&second).is_empty());
    }
}
