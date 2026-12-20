//! Acceptance tests for M0.3, atomic commands and session history.
//!
//! The tests use only the public API. Expected musical values are literals,
//! so a faulty pitch, fret or time calculation cannot also produce the value
//! it is compared with. Identities that the service creates are read from its
//! receipts, because a new identity is opaque.

use librecompose_project_core::{
    Action, Alteration, Capo, Command, CommandError, CommandResult, CommandService, Diagnostic,
    Event, EventId, Fingering, Fret, InstrumentAssignment, KeySignature, LocalOffset, Measure,
    MeasureId, MeasurePosition, Note, NoteDescription, NoteId, NoteInput, NoteValue, OperationId,
    OrdinaryLength, Outcome, Part, PartId, Playability, Project, ProjectId, Rational, RegionSpan,
    Rejection, Request, Revision, Score, SessionId, SpelledPitch, Staff, StaffId, Step,
    StringNumber, Timeline, TransactionId, Voice, VoiceNumber, VoiceSlot, WrittenValue,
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

fn half_note() -> WrittenValue {
    WrittenValue::new(NoteValue::Half, 0).unwrap()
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
    Note::new(note_id(id), sounding, fingering(string_number, fret))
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
    Voice::new(VoiceNumber::new(number).unwrap(), events)
}

/// A standard guitar without capo, with one staff.
fn guitar(part: u128, staff: u128, voices: impl IntoIterator<Item = Voice>) -> Part {
    let staff = Staff::new(StaffId::new(staff).unwrap(), voices);
    let instrument = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
    Part::new(PartId::new(part).unwrap(), instrument, [staff])
}

/// A project of two 4/4 bars with the given parts.
fn project_of(parts: impl IntoIterator<Item = Part>) -> Project {
    let bars = [BAR_1, BAR_2].map(|bar| Measure::new(measure_id(bar), quarters(4, 1)));
    Project::new(
        ProjectId::new(PROJECT).unwrap(),
        Timeline::new(bars).unwrap(),
        Some(Score::new(parts)),
    )
    .unwrap()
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
fn inserted(receipt: &librecompose_project_core::Receipt) -> (EventId, NoteId) {
    match &receipt.outcome {
        Outcome::Edited { results, .. } => match results.as_slice() {
            [CommandResult::NoteInserted { event, note }] => (*event, *note),
            other => panic!("expected one inserted note, got {other:?}"),
        },
        other => panic!("expected a committed edit, got {other:?}"),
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
            (kept.sounding, kept.fingering, kept.voice),
            (natural(Step::F, 4), fingering(1, 1), guitar_slot(2))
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
            (inserted.sounding, inserted.fingering, inserted.voice),
            (natural(Step::F, 4), fingering(1, 1), guitar_slot(2))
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

        let Err(CommandError::Unplayable(diagnostics)) = refused else {
            panic!("the conflict must refuse the batch, got {refused:?}");
        };
        assert!(matches!(
            diagnostics.as_slice(),
            [Diagnostic::StringConflict { other, .. }] if *other == note_id(G1)
        ));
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
        let mut later_request = request(Revision::INITIAL, 1, add(5).1);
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
}
