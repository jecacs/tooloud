//! Acceptance tests for M0.3, atomic commands and session history.
//!
//! The tests use only the public API. Expected musical values are literals,
//! so a faulty pitch, fret or time calculation cannot also produce the value
//! it is compared with. Identities that the service creates are read from its
//! receipts, because a new identity is opaque.

use librecompose_project_core::{
    Action, Alteration, Capo, Command, CommandResult, CommandService, Event, EventId, Fingering,
    Fret, InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition,
    Note, NoteDescription, NoteId, NoteValue, OperationId, OrdinaryLength, Outcome, Part, PartId,
    Playability, Project, ProjectId, Rational, RegionSpan, Request, Revision, Score, SessionId,
    SpelledPitch, Staff, StaffId, Step, StringNumber, Timeline, TransactionId, Voice, VoiceNumber,
    VoiceSlot, WrittenValue,
};

const PROJECT: u128 = 0x7003;
const SESSION: u128 = 0x6301;
const BAR_1: u128 = 0x1301;
const GUITAR: u128 = 0x2301;
const GUITAR_STAFF: u128 = 0x3301;
const G1_EVENT: u128 = 0x4301;
/// The note labelled `g1` in the shared musical example.
const G1: u128 = 0x5301;

fn pitch(step: Step, alteration: Alteration, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, alteration, octave).unwrap()
}

fn natural(step: Step, octave: i8) -> SpelledPitch {
    pitch(step, Alteration::Natural, octave)
}

fn sharp(step: Step, octave: i8) -> SpelledPitch {
    pitch(step, Alteration::Sharp, octave)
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

fn guitar_voice() -> VoiceSlot {
    VoiceSlot::new(
        StaffId::new(GUITAR_STAFF).unwrap(),
        VoiceNumber::new(1).unwrap(),
    )
}

/// The reference fixture: one 4/4 bar holding `g1`, a quarter note at local
/// zero on the open first string of a standard guitar without capo.
fn g1_project() -> Project {
    let bar = Measure::new(measure_id(BAR_1), quarters(4, 1));
    let g1 = Note::new(note_id(G1), natural(Step::E, 4), fingering(1, 0));
    let event = Event::new(event_id(G1_EVENT), at(BAR_1, 0, 1), quarter_note(), g1).unwrap();
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), [event]);
    let staff = Staff::new(StaffId::new(GUITAR_STAFF).unwrap(), [voice]);
    let guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
    let part = Part::new(PartId::new(GUITAR).unwrap(), guitar, [staff]);
    Project::new(
        ProjectId::new(PROJECT).unwrap(),
        Timeline::new([bar]).unwrap(),
        Some(Score::new([part])),
    )
    .unwrap()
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
        sounding: natural(Step::E, 4),
        written: natural(Step::E, 5),
        midi: 64,
        fingering: fingering(1, 0),
        capo: Capo::NONE,
        diagnostics: Vec::new(),
    }
}

/// `g1` after the reference transaction: F♯4, written F♯5, MIDI 66 at fret 2,
/// with the same identities, position and duration.
fn g1_at_fret_two() -> NoteDescription {
    NoteDescription {
        sounding: sharp(Step::F, 4),
        written: sharp(Step::F, 5),
        midi: 66,
        fingering: fingering(1, 2),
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
        } = &first.outcome
        else {
            panic!("the fret edit must commit, got {:?}", first.outcome);
        };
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
        let tablature = views[0].tablature();
        let attack = views[0].attack();
        assert_eq!(notation.written, sharp(Step::F, 5));
        assert_eq!(tablature.fingering, fingering(1, 2));
        assert_eq!(attack.midi, 66);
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
        } = &undone.outcome
        else {
            panic!("the undo must commit, got {:?}", undone.outcome);
        };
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
        } = &redone.outcome
        else {
            panic!("the redo must commit, got {:?}", redone.outcome);
        };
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
