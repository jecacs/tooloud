//! Acceptance tests for M0.4, reviewable proposals.
//!
//! The tests use only the public API. Expected musical values are literals,
//! so a faulty pitch, fret or time calculation cannot also produce the value
//! it is compared with. Identities that the service issues or reserves are
//! read from receipts and proposals, because a new identity is opaque.

use librecompose_project_core::{
    Action, Alteration, Capo, Command, CommandError, CommandResult, CommandService, Dependency,
    DescribedContent, Event, EventId, EventRef, Evidence, Fingering, Fret, GrantId,
    InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition, Note,
    NoteChange, NoteDescription, NoteId, NoteInput, NoteValue, OperationId, OrdinaryLength,
    Outcome, Part, PartId, Playability, Project, ProjectId, ProposalId, Rational, Receipt,
    RegionSpan, Request, ReviewId, Revision, Score, SessionId, SpelledPitch, Staff, StaffId, Step,
    StringNumber, StructureError, Target, Timeline, TransactionId, Voice, VoiceNumber, VoiceSlot,
    WrittenValue,
};

const PROJECT: u128 = 0x7004;
const SESSION: u128 = 0x6401;
const BAR_1: u128 = 0x1401;
const BAR_2: u128 = 0x1402;
const GUITAR: u128 = 0x2401;
const GUITAR_STAFF: u128 = 0x3401;
const G1_EVENT: u128 = 0x4401;
/// The note labelled `g1` in the shared musical example.
const G1: u128 = 0x5401;

fn natural(step: Step, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, Alteration::Natural, octave).unwrap()
}

fn sharp(step: Step, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, Alteration::Sharp, octave).unwrap()
}

fn fingering(string: u8, fret: u8) -> Fingering {
    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret))
}

fn quarters(numerator: i64, denominator: u64) -> OrdinaryLength {
    OrdinaryLength::new(Rational::new(numerator, denominator).unwrap()).unwrap()
}

fn offset(numerator: i64, denominator: u64) -> LocalOffset {
    LocalOffset::new(Rational::new(numerator, denominator).unwrap()).unwrap()
}

fn measure_id(value: u128) -> MeasureId {
    MeasureId::new(value).unwrap()
}

fn at(measure: u128, numerator: i64, denominator: u64) -> MeasurePosition {
    MeasurePosition::new(measure_id(measure), offset(numerator, denominator))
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

fn guitar_slot(number: u8) -> VoiceSlot {
    VoiceSlot::new(
        StaffId::new(GUITAR_STAFF).unwrap(),
        VoiceNumber::new(number).unwrap(),
    )
}

fn guitar_voice() -> VoiceSlot {
    guitar_slot(1)
}

/// `g1`: E4 on the open first string at the start of bar 1.
fn g1_event() -> Event {
    let note = Note::fretted(note_id(G1), natural(Step::E, 4), fingering(1, 0));
    Event::new(event_id(G1_EVENT), at(BAR_1, 0, 1), quarter_note(), note).unwrap()
}

/// Two 4/4 bars and a standard guitar without capo. Its staff has `g1` in
/// voice 1 and an empty voice 2.
fn g1_project() -> Project {
    let voices = [
        Voice::new(VoiceNumber::new(1).unwrap(), [g1_event()]).unwrap(),
        Voice::new(VoiceNumber::new(2).unwrap(), []).unwrap(),
    ];
    let staff = Staff::new(StaffId::new(GUITAR_STAFF).unwrap(), voices).unwrap();
    let guitar = Part::new(
        PartId::new(GUITAR).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff],
    )
    .unwrap();
    let bars = [BAR_1, BAR_2].map(|bar| Measure::new(measure_id(bar), quarters(4, 1)));
    Project::new(
        ProjectId::new(PROJECT).unwrap(),
        Timeline::new(bars).unwrap(),
        Some(Score::new([guitar]).unwrap()),
    )
    .unwrap()
}

/// A second staff of the guitar and a second part with one staff.
const SECOND_STAFF: u128 = 0x3402;
const SECOND_PART: u128 = 0x2402;
const OTHER_STAFF: u128 = 0x3403;

fn second_staff() -> VoiceSlot {
    VoiceSlot::new(
        StaffId::new(SECOND_STAFF).unwrap(),
        VoiceNumber::new(1).unwrap(),
    )
}

fn other_part() -> VoiceSlot {
    VoiceSlot::new(
        StaffId::new(OTHER_STAFF).unwrap(),
        VoiceNumber::new(1).unwrap(),
    )
}

/// [`g1_project`] whose guitar also has an empty second staff, beside an
/// empty second guitar part.
fn staves_project() -> Project {
    let first = Staff::new(
        StaffId::new(GUITAR_STAFF).unwrap(),
        [
            Voice::new(VoiceNumber::new(1).unwrap(), [g1_event()]).unwrap(),
            Voice::new(VoiceNumber::new(2).unwrap(), []).unwrap(),
        ],
    )
    .unwrap();
    let second = Staff::new(
        StaffId::new(SECOND_STAFF).unwrap(),
        [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
    )
    .unwrap();
    let other = Staff::new(
        StaffId::new(OTHER_STAFF).unwrap(),
        [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
    )
    .unwrap();
    let guitar = || InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
    let parts = [
        Part::new(PartId::new(GUITAR).unwrap(), guitar(), [first, second]).unwrap(),
        Part::new(PartId::new(SECOND_PART).unwrap(), guitar(), [other]).unwrap(),
    ];
    let bars = [BAR_1, BAR_2].map(|bar| Measure::new(measure_id(bar), quarters(4, 1)));
    Project::new(
        ProjectId::new(PROJECT).unwrap(),
        Timeline::new(bars).unwrap(),
        Some(Score::new(parts).unwrap()),
    )
    .unwrap()
}

fn session() -> SessionId {
    SessionId::new(SESSION).unwrap()
}

fn operation(value: u128) -> OperationId {
    OperationId::new(value).unwrap()
}

/// A request to the fixture project in a given session.
fn request_in(
    session: SessionId,
    expected: Revision,
    operation_value: u128,
    action: Action,
) -> Request {
    Request {
        project: ProjectId::new(PROJECT).unwrap(),
        session,
        expected,
        operation: operation(operation_value),
        action,
    }
}

/// A request to the fixture project in the reference session.
fn request(expected: Revision, operation_value: u128, action: Action) -> Request {
    request_in(session(), expected, operation_value, action)
}

/// A batch that keeps playability problems as diagnostics.
fn edit(commands: impl IntoIterator<Item = Command>) -> Action {
    Action::Edit {
        commands: commands.into_iter().collect(),
        playability: Playability::Report,
    }
}

/// A proposal of a batch that keeps playability problems as diagnostics.
fn propose(commands: impl IntoIterator<Item = Command>) -> Action {
    Action::Propose {
        commands: commands.into_iter().collect(),
        playability: Playability::Report,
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

/// `g1` at another fret of its first string. Its identities, string,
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

/// `g1` at fret 2: F♯4, written F♯5, MIDI 66.
fn g1_at_fret_two() -> NoteDescription {
    g1_at(2, sharp(Step::F, 4), sharp(Step::F, 5), 66)
}

/// `g1` at fret 3: G4, written G5, MIDI 67.
fn g1_at_fret_three() -> NoteDescription {
    g1_at(3, natural(Step::G, 4), natural(Step::G, 5), 67)
}

/// The span of bar 1 that `g1` occupies in voice 1.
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

/// Submits an action based on the current revision and expects it to be
/// accepted.
fn accept(service: &mut CommandService, operation_value: u128, action: Action) -> Receipt {
    let current = service.revision();
    service
        .submit(request(current, operation_value, action))
        .unwrap_or_else(|error| panic!("operation {operation_value} must be accepted: {error:?}"))
}

/// Returns the proposal that a receipt reports.
fn proposed(receipt: &Receipt) -> ProposalId {
    match receipt.outcome {
        Outcome::Proposed { proposal } => proposal,
        ref other => panic!("expected a proposal, got {other:?}"),
    }
}

/// Proposes a batch on the current revision and returns the proposal.
fn propose_now(
    service: &mut CommandService,
    operation_value: u128,
    commands: impl IntoIterator<Item = Command>,
) -> ProposalId {
    proposed(&accept(service, operation_value, propose(commands)))
}

/// Returns the transaction of a committed change.
fn transaction_of(receipt: &Receipt) -> TransactionId {
    receipt
        .transaction()
        .unwrap_or_else(|| panic!("expected a committed change, got {:?}", receipt.outcome))
}

mod reference {
    use super::*;

    #[test]
    fn two_previews_from_one_base_change_nothing_until_one_is_approved_once() {
        let start = g1_project();
        let mut service = CommandService::open(start.clone(), session());

        let a = proposed(
            &service
                .submit(request(Revision::INITIAL, 1, propose([g1_to_fret(2)])))
                .unwrap(),
        );
        let b = proposed(
            &service
                .submit(request(Revision::INITIAL, 2, propose([g1_to_fret(3)])))
                .unwrap(),
        );

        // Neither preview changes the published music, its revision or the
        // history.
        assert_eq!(service.snapshot(), &start);
        assert_eq!(service.revision(), Revision::INITIAL);
        assert_eq!(
            (undo_stack(&service), redo_stack(&service)),
            (vec![], vec![])
        );
        assert_eq!(
            service.snapshot().describe_note(note_id(G1)),
            Some(expected_g1())
        );

        // Each preview shows the same note, event, string, position and
        // duration with its new pitch.
        let preview_a = service.proposal(a).unwrap();
        assert_eq!(preview_a.base(), Revision::INITIAL);
        assert_eq!(
            preview_a.notes(),
            [NoteChange {
                before: Some(expected_g1()),
                after: Some(g1_at_fret_two()),
            }]
        );
        assert_eq!(preview_a.region(), [g1_span()]);
        assert!(preview_a.diagnostics().is_empty());
        assert_eq!(
            preview_a
                .candidate()
                .and_then(|candidate| candidate.describe_note(note_id(G1))),
            Some(g1_at_fret_two())
        );
        let preview_b = service.proposal(b).unwrap();
        assert_eq!(
            preview_b.notes(),
            [NoteChange {
                before: Some(expected_g1()),
                after: Some(g1_at_fret_three()),
            }]
        );

        // The desktop reviews both and approves A once.
        let review_a = service.review(a, Evidence::ScoreOnly).unwrap();
        let review_b = service.review(b, Evidence::ScoreOnly).unwrap();
        let approve_a = request(
            Revision::INITIAL,
            3,
            Action::Approve {
                proposal: a,
                review: review_a,
            },
        );
        let approved = service.submit(approve_a.clone()).unwrap();

        assert_eq!(approved.revision, Revision::new(1));
        let Outcome::Edited {
            region,
            results,
            diagnostics,
            ..
        } = &approved.outcome
        else {
            panic!("the approval must commit, got {:?}", approved.outcome);
        };
        assert_eq!(region, &[g1_span()]);
        assert_eq!(results, &[CommandResult::FretChanged { note: note_id(G1) }]);
        assert!(diagnostics.is_empty());
        let transaction = transaction_of(&approved);
        assert_eq!(undo_stack(&service), [transaction]);
        assert_eq!(
            service.snapshot().describe_note(note_id(G1)),
            Some(g1_at_fret_two())
        );

        // A manual fret-2 edit on an identical project gives the same music.
        let manual_session = SessionId::new(SESSION + 1).unwrap();
        let mut manual = CommandService::open(start.clone(), manual_session);
        manual
            .submit(request_in(
                manual_session,
                Revision::INITIAL,
                1,
                edit([g1_to_fret(2)]),
            ))
            .unwrap();
        assert_eq!(service.snapshot(), manual.snapshot());
        assert_eq!(manual.undo_stack().len(), 1);

        // A retry after a lost reply returns the original receipt, and a
        // fresh operation cannot consume A again.
        assert_eq!(service.submit(approve_a), Ok(approved.clone()));
        let again = Action::Approve {
            proposal: a,
            review: review_a,
        };
        assert_eq!(
            service.submit(request(Revision::new(1), 4, again)),
            Err(CommandError::ProposalConsumed {
                proposal: a,
                transaction: Some(transaction),
            })
        );
        assert_eq!(service.revision(), Revision::new(1));
        assert_eq!(undo_stack(&service), [transaction]);

        // B is stale, also after Undo brings back the music it was based on.
        let approve_b = Action::Approve {
            proposal: b,
            review: review_b,
        };
        let stale = Err(CommandError::StaleProposal {
            proposal: b,
            changed: vec![Dependency::Cell {
                voice: guitar_voice(),
                measure: measure_id(BAR_1),
            }],
        });
        assert_eq!(
            service.submit(request(Revision::new(1), 5, approve_b.clone())),
            stale
        );
        accept(&mut service, 6, Action::Undo);
        assert_eq!(service.snapshot(), &start);
        assert_eq!(
            service.submit(request(Revision::new(2), 7, approve_b)),
            stale
        );
        assert_eq!(service.revision(), Revision::new(2));
        assert_eq!(redo_stack(&service), [transaction]);
    }
}

/// Inserts a quarter note entered by fret in G major.
fn insert_note(voice: VoiceSlot, position: MeasurePosition, string: u8, fret: u8) -> Command {
    Command::InsertNote {
        voice,
        position,
        value: quarter_note(),
        input: NoteInput::Fret {
            fingering: fingering(string, fret),
            key: g_major(),
        },
    }
}

/// Returns the event and note that a one-command insertion created or
/// reserved.
fn inserted(results: &[CommandResult]) -> (EventId, NoteId) {
    match results {
        [CommandResult::NoteInserted { event, note }] => (*event, *note),
        other => panic!("expected one inserted note, got {other:?}"),
    }
}

/// Returns what a committed edit did.
fn results_of(receipt: &Receipt) -> &[CommandResult] {
    match &receipt.outcome {
        Outcome::Edited { results, .. } => results,
        other => panic!("expected a committed edit, got {other:?}"),
    }
}

/// Reviews a proposal on its score and approves it with a fresh operation.
fn approve_now(
    service: &mut CommandService,
    operation_value: u128,
    proposal: ProposalId,
) -> Result<Receipt, CommandError> {
    let review = service.review(proposal, Evidence::ScoreOnly)?;
    let current = service.revision();
    service.submit(request(
        current,
        operation_value,
        Action::Approve { proposal, review },
    ))
}

/// The cell of a guitar voice within a bar.
fn cell(voice: u8, bar: u128) -> Dependency {
    Dependency::Cell {
        voice: guitar_slot(voice),
        measure: measure_id(bar),
    }
}

/// The note a snapshot holds with this identity, as notation would show it.
fn note_in(project: &Project, note: NoteId) -> Option<NoteDescription> {
    project.describe_note(note)
}

/// A grant over the guitar in the listed bars.
fn guitar_bars(bars: &[u128]) -> Vec<Target> {
    vec![Target::Measures {
        part: PartId::new(GUITAR).unwrap(),
        measures: bars.iter().map(|&bar| measure_id(bar)).collect(),
    }]
}

mod identities {
    use super::*;

    #[test]
    fn two_proposals_and_a_manual_insertion_never_share_an_identity() {
        let mut service = CommandService::open(g1_project(), session());
        let first = propose_now(
            &mut service,
            1,
            [insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)],
        );
        let second = propose_now(
            &mut service,
            2,
            [insert_note(guitar_slot(2), at(BAR_2, 2, 1), 3, 0)],
        );
        let manual = accept(
            &mut service,
            3,
            edit([insert_note(guitar_voice(), at(BAR_1, 1, 1), 2, 0)]),
        );

        let reserved_first = inserted(service.proposal(first).unwrap().results());
        let reserved_second = inserted(service.proposal(second).unwrap().results());
        let issued_manual = inserted(results_of(&manual));
        let events = [reserved_first.0, reserved_second.0, issued_manual.0];
        let notes = [reserved_first.1, reserved_second.1, issued_manual.1];
        for index in 0..3 {
            assert!(!events[index + 1..].contains(&events[index]), "{events:?}");
            assert!(!notes[index + 1..].contains(&notes[index]), "{notes:?}");
        }

        // The approved entities keep the identities shown in review, next to
        // the manual insertion.
        let approved = approve_now(&mut service, 4, first).unwrap();
        assert_eq!(inserted(results_of(&approved)), reserved_first);
        let snapshot = service.snapshot();
        let note = note_in(snapshot, reserved_first.1).unwrap();
        assert_eq!(
            (note.event, note.position, note.midi().unwrap()),
            (reserved_first.0, at(BAR_2, 0, 1), 59)
        );
        assert_eq!(note_in(snapshot, issued_manual.1).unwrap().midi(), Some(59));
    }

    #[test]
    fn discarded_and_refused_proposals_keep_their_identities_retired() {
        let mut service = CommandService::open(g1_project(), session());
        let discarded = propose_now(
            &mut service,
            1,
            [insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)],
        );
        let reserved = inserted(service.proposal(discarded).unwrap().results());
        accept(
            &mut service,
            2,
            Action::Discard {
                proposal: discarded,
            },
        );
        // A refused proposal issued an identity before its second command
        // overlapped the first.
        let refused = service.submit(request(
            Revision::INITIAL,
            3,
            propose([
                insert_note(guitar_voice(), at(BAR_2, 1, 1), 2, 0),
                insert_note(guitar_voice(), at(BAR_2, 1, 1), 3, 0),
            ]),
        ));
        assert!(matches!(
            refused,
            Err(CommandError::Rejected { command: 1, .. })
        ));

        let later = accept(
            &mut service,
            4,
            edit([insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)]),
        );
        let issued = inserted(results_of(&later));
        assert_ne!(issued.0, reserved.0);
        assert_ne!(issued.1, reserved.1);
        assert!(
            approve_now(&mut service, 5, discarded)
                == Err(CommandError::ProposalDiscarded(discarded))
        );

        // A session opened on the closed snapshot keeps them retired too.
        let mut next = CommandService::open(service.close(), SessionId::new(SESSION + 2).unwrap());
        let revision = next.revision();
        let receipt = next
            .submit(request_in(
                SessionId::new(SESSION + 2).unwrap(),
                revision,
                1,
                edit([insert_note(guitar_slot(2), at(BAR_2, 2, 1), 3, 0)]),
            ))
            .unwrap();
        let fresh = inserted(results_of(&receipt));
        assert!(![reserved.0, issued.0].contains(&fresh.0));
        assert!(![reserved.1, issued.1].contains(&fresh.1));
    }

    #[test]
    fn an_approval_keeps_the_reservations_of_later_proposals_retired() {
        let mut service = CommandService::open(staves_project(), session());
        let first = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let later = propose_now(
            &mut service,
            2,
            [insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)],
        );
        let reserved = inserted(service.proposal(later).unwrap().results());
        approve_now(&mut service, 3, first).unwrap();

        // A manual insertion in the other part leaves `later` fresh.
        let manual = accept(
            &mut service,
            4,
            edit([insert_note(other_part(), at(BAR_2, 0, 1), 2, 0)]),
        );

        let issued = inserted(results_of(&manual));
        assert_ne!(issued.0, reserved.0);
        assert_ne!(issued.1, reserved.1);
        let approved = approve_now(&mut service, 5, later).unwrap();
        assert_eq!(inserted(results_of(&approved)), reserved);
    }

    #[test]
    fn a_service_opened_on_an_older_clone_forks_the_identity_record() {
        let start = g1_project();
        let mut service = CommandService::open(start.clone(), session());
        let proposal = propose_now(
            &mut service,
            1,
            [insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)],
        );
        let reserved = inserted(service.proposal(proposal).unwrap().results());
        let insertion = edit([insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)]);
        let other = SessionId::new(SESSION + 3).unwrap();

        // A detached service on the clone taken before the proposal issues
        // the identity the proposal reserved: it has its own allocator. This
        // is why the proposals of a session belong to its service.
        let mut detached = CommandService::open(start, other);
        let forked = detached
            .submit(request_in(other, Revision::INITIAL, 1, insertion.clone()))
            .unwrap();
        assert_eq!(inserted(results_of(&forked)), reserved);

        // The current snapshot records the reservation, so a service opened
        // on it does not.
        let mut continued = CommandService::open(service.snapshot().clone(), other);
        let issued = continued
            .submit(request_in(other, Revision::INITIAL, 1, insertion))
            .unwrap();
        assert_ne!(inserted(results_of(&issued)), reserved);
    }
}

mod approval {
    use super::*;

    #[test]
    fn a_retry_after_later_work_returns_the_original_receipt() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
        let approve = request(Revision::INITIAL, 2, Action::Approve { proposal, review });
        let approved = service.submit(approve.clone()).unwrap();
        accept(
            &mut service,
            3,
            edit([insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)]),
        );
        let held = service.snapshot().clone();

        assert_eq!(service.submit(approve), Ok(approved));
        assert_eq!(service.snapshot(), &held);
        assert_eq!(service.revision(), Revision::new(2));
        assert_eq!(service.undo_stack().len(), 2);
    }

    #[test]
    fn an_operation_identity_reused_for_another_approval_conflicts() {
        let mut service = CommandService::open(g1_project(), session());
        let a = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let b = propose_now(
            &mut service,
            2,
            [insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)],
        );
        let review_a = service.review(a, Evidence::ScoreOnly).unwrap();
        let review_b = service.review(b, Evidence::ScoreOnly).unwrap();
        service
            .submit(request(
                Revision::INITIAL,
                3,
                Action::Approve {
                    proposal: a,
                    review: review_a,
                },
            ))
            .unwrap();

        let reused = request(
            Revision::INITIAL,
            3,
            Action::Approve {
                proposal: b,
                review: review_b,
            },
        );

        assert_eq!(
            service.submit(reused),
            Err(CommandError::OperationConflict(operation(3)))
        );
        assert_eq!(service.revision(), Revision::new(1));
    }

    #[test]
    fn a_discarded_proposal_cannot_be_approved_and_a_late_cancel_changes_nothing() {
        let mut service = CommandService::open(g1_project(), session());
        let a = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let b = propose_now(&mut service, 2, [g1_to_fret(3)]);
        let review_b = service.review(b, Evidence::ScoreOnly).unwrap();
        let discarded = accept(&mut service, 3, Action::Discard { proposal: b });
        assert_eq!(discarded.outcome, Outcome::Discarded { proposal: b });
        assert_eq!(
            service.review(b, Evidence::ScoreOnly),
            Err(CommandError::ProposalDiscarded(b))
        );
        let replayed = request(
            Revision::INITIAL,
            4,
            Action::Approve {
                proposal: b,
                review: review_b,
            },
        );
        assert_eq!(
            service.submit(replayed),
            Err(CommandError::ProposalDiscarded(b))
        );

        let approved = approve_now(&mut service, 5, a).unwrap();
        let transaction = transaction_of(&approved);
        let held = service.snapshot().clone();
        let cancel = request(Revision::new(1), 6, Action::Discard { proposal: a });

        assert_eq!(
            service.submit(cancel),
            Err(CommandError::ProposalConsumed {
                proposal: a,
                transaction: Some(transaction),
            })
        );
        assert_eq!(service.snapshot(), &held);
        assert_eq!(undo_stack(&service), [transaction]);
        assert_eq!(
            note_in(service.snapshot(), note_id(G1)),
            Some(g1_at_fret_two())
        );
    }

    #[test]
    fn a_revoked_or_replaced_review_cannot_approve() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let approve = |review| Action::Approve { proposal, review };

        let revoked = service.review(proposal, Evidence::ScoreOnly).unwrap();
        service.revoke_review(revoked).unwrap();
        assert_eq!(
            service.submit(request(Revision::INITIAL, 2, approve(revoked))),
            Err(CommandError::ReviewRevoked(revoked))
        );
        let replaced = service.review(proposal, Evidence::ScoreOnly).unwrap();
        let latest = service.review(proposal, Evidence::ScoreOnly).unwrap();
        assert_eq!(
            service.submit(request(Revision::INITIAL, 3, approve(replaced))),
            Err(CommandError::ReviewRevoked(replaced))
        );
        assert_eq!(service.revision(), Revision::INITIAL);

        let approved = service
            .submit(request(Revision::INITIAL, 4, approve(latest)))
            .unwrap();
        assert_eq!(approved.revision, Revision::new(1));
    }

    #[test]
    fn an_approval_needs_a_review_of_the_same_proposal() {
        let mut service = CommandService::open(g1_project(), session());
        let a = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let b = propose_now(&mut service, 2, [g1_to_fret(3)]);
        let review_a = service.review(a, Evidence::ScoreOnly).unwrap();
        let forged = ReviewId::new(0xF00D).unwrap();

        assert_eq!(
            service.submit(request(
                Revision::INITIAL,
                3,
                Action::Approve {
                    proposal: b,
                    review: review_a,
                },
            )),
            Err(CommandError::ReviewMismatch {
                review: review_a,
                proposal: b,
            })
        );
        assert_eq!(
            service.submit(request(
                Revision::INITIAL,
                4,
                Action::Approve {
                    proposal: b,
                    review: forged,
                },
            )),
            Err(CommandError::UnknownReview(forged))
        );
        assert_eq!(service.snapshot(), &g1_project());
        assert_eq!(service.revision(), Revision::INITIAL);
    }

    #[test]
    fn an_approval_from_another_session_is_refused() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
        let other = SessionId::new(SESSION + 4).unwrap();
        let approve = Action::Approve { proposal, review };

        assert_eq!(
            service.submit(request_in(other, Revision::INITIAL, 2, approve.clone())),
            Err(CommandError::WrongSession(other))
        );

        // A later session holds none of the earlier session's proposals.
        let mut later = CommandService::open(service.close(), other);
        assert_eq!(
            later.submit(request_in(other, Revision::INITIAL, 2, approve)),
            Err(CommandError::UnknownProposal(proposal))
        );
        assert!(later.proposal(proposal).is_none());
    }

    #[test]
    fn the_review_is_checked_before_freshness() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
        service.revoke_review(review).unwrap();
        accept(&mut service, 2, edit([g1_to_fret(3)]));

        assert_eq!(
            service.submit(request(
                Revision::new(1),
                3,
                Action::Approve { proposal, review },
            )),
            Err(CommandError::ReviewRevoked(review))
        );
    }

    #[test]
    fn a_fresh_proposal_can_meet_the_conflict_budget_at_approval() {
        // The second part holds a chord of 91 E4 on one string: 4,095 pairs,
        // one below the budget.
        let e4 = natural(Step::E, 4);
        let chord = Event::chord(
            event_id(0x4900),
            at(BAR_1, 0, 1),
            quarter_note(),
            (0..91).map(|index| Note::fretted(note_id(0x5900 + index), e4, fingering(1, 0))),
        )
        .unwrap();
        let base = staves_project();
        let parts: Vec<Part> = base
            .score()
            .unwrap()
            .parts()
            .iter()
            .map(|part| {
                if part.id() == PartId::new(SECOND_PART).unwrap() {
                    let staff = Staff::new(
                        StaffId::new(OTHER_STAFF).unwrap(),
                        [Voice::new(VoiceNumber::new(1).unwrap(), [chord.clone()]).unwrap()],
                    )
                    .unwrap();
                    Part::new(part.id(), part.instrument().clone(), [staff]).unwrap()
                } else {
                    part.clone()
                }
            })
            .collect();
        let start = Project::new(
            base.id(),
            base.timeline().clone(),
            Some(Score::new(parts).unwrap()),
        )
        .unwrap();
        assert_eq!(start.diagnostics().len(), 4_095);
        let mut service = CommandService::open(start, session());
        // One more pair: F4 on the first string with g1.
        let proposal = propose_now(
            &mut service,
            1,
            [insert_note(guitar_slot(2), at(BAR_1, 0, 1), 1, 1)],
        );
        let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
        // Unrelated work in bar 2 adds another pair, which the proposal did
        // not read: the budget counts the whole project.
        accept(
            &mut service,
            2,
            edit([
                insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0),
                insert_note(guitar_slot(2), at(BAR_2, 0, 1), 2, 1),
            ]),
        );
        let held = service.snapshot().clone();

        let refused = service.submit(request(
            Revision::new(1),
            3,
            Action::Approve { proposal, review },
        ));

        assert!(
            matches!(
                refused,
                Err(CommandError::Invalid(
                    StructureError::TooManyStringConflicts { .. }
                ))
            ),
            "{refused:?}"
        );
        assert_eq!(service.snapshot(), &held);
        assert_eq!(service.revision(), Revision::new(1));
        assert_eq!(service.changed(proposal), Ok(vec![]));
    }

    #[test]
    fn an_approved_or_discarded_proposal_releases_its_candidate() {
        let mut service = CommandService::open(g1_project(), session());
        let approved = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let discarded = propose_now(&mut service, 2, [g1_to_fret(3)]);
        assert!(service.proposal(approved).unwrap().candidate().is_some());

        approve_now(&mut service, 3, approved).unwrap();
        accept(
            &mut service,
            4,
            Action::Discard {
                proposal: discarded,
            },
        );

        for proposal in [approved, discarded] {
            let kept = service.proposal(proposal).unwrap();
            assert!(kept.candidate().is_none());
            assert_eq!(kept.notes().len(), 1);
        }
    }

    #[test]
    fn a_new_approval_must_name_the_current_revision() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
        accept(
            &mut service,
            2,
            edit([insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)]),
        );

        let stale = service.submit(request(
            Revision::INITIAL,
            3,
            Action::Approve { proposal, review },
        ));

        assert_eq!(
            stale,
            Err(CommandError::StaleRevision {
                expected: Revision::INITIAL,
                current: Revision::new(1),
            })
        );
    }

    #[test]
    fn a_proposal_that_changes_nothing_is_consumed_without_a_transaction() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(0)]);
        assert!(service.proposal(proposal).unwrap().notes().is_empty());
        assert!(service.proposal(proposal).unwrap().writes().is_empty());

        let approved = approve_now(&mut service, 2, proposal).unwrap();

        assert_eq!(approved.outcome, Outcome::Unchanged);
        assert_eq!(approved.revision, Revision::INITIAL);
        assert_eq!(service.undo_stack().len(), 0);
        assert_eq!(
            service.review(proposal, Evidence::ScoreOnly),
            Err(CommandError::ProposalConsumed {
                proposal,
                transaction: None,
            })
        );
    }

    #[test]
    fn a_proposal_that_breaks_its_playability_promise_is_refused_like_a_batch() {
        let mut service = CommandService::open(g1_project(), session());
        // F4 on the first string in voice 2 sounds with g1 on that string.
        let conflict = insert_note(guitar_slot(2), at(BAR_1, 0, 1), 1, 1);

        let refused = service.submit(request(
            Revision::INITIAL,
            1,
            Action::Propose {
                commands: vec![conflict],
                playability: Playability::Require,
            },
        ));

        let Err(CommandError::Unplayable {
            diagnostics,
            notes,
            grace_notes,
        }) = refused
        else {
            panic!("the proposal must break its promise, got {refused:?}");
        };
        assert!(grace_notes.is_empty());
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(notes.len(), 2);
        assert_eq!(service.snapshot(), &g1_project());
    }
}

mod dependencies {
    use super::*;

    #[test]
    fn an_insertion_reads_absent_cells_and_writes_only_what_changes() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(
            &mut service,
            1,
            [insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)],
        );

        let built = service.proposal(proposal).unwrap();

        assert_eq!(
            built.reads(),
            [
                cell(1, BAR_2),
                cell(2, BAR_2),
                Dependency::StaffMarkings(StaffId::new(GUITAR_STAFF).unwrap()),
                Dependency::Instrument(PartId::new(GUITAR).unwrap()),
                Dependency::Grid,
                // The form places the bar's occurrences, which the review
                // shows.
                Dependency::Form,
            ]
        );
        assert_eq!(built.writes(), [cell(1, BAR_2)]);
        let [change] = built.events() else {
            panic!("one event must be added, got {:?}", built.events());
        };
        assert_eq!(change.voice, guitar_voice());
        assert!(change.before.is_none());
        assert_eq!(
            change.after.as_ref().map(|event| event.position()),
            Some(at(BAR_2, 0, 1))
        );
    }

    #[test]
    fn a_newly_filled_gap_makes_the_proposal_for_it_stale() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(
            &mut service,
            1,
            [insert_note(guitar_voice(), at(BAR_2, 1, 1), 2, 0)],
        );
        accept(
            &mut service,
            2,
            edit([Command::InsertRest {
                voice: guitar_voice(),
                position: at(BAR_2, 0, 1),
                value: quarter_note(),
            }]),
        );

        assert_eq!(
            approve_now(&mut service, 3, proposal).map(|_| ()),
            Err(CommandError::StaleProposal {
                proposal,
                changed: vec![cell(1, BAR_2)],
            })
        );
    }

    #[test]
    fn a_note_in_another_voice_of_the_same_bar_makes_the_proposal_stale() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        // Voice 2 now sounds on the first string with g1.
        accept(
            &mut service,
            2,
            edit([insert_note(guitar_slot(2), at(BAR_1, 0, 1), 1, 1)]),
        );

        assert_eq!(
            service.review(proposal, Evidence::ScoreOnly),
            Err(CommandError::StaleProposal {
                proposal,
                changed: vec![cell(2, BAR_1)],
            })
        );
    }

    #[test]
    fn a_disjoint_manual_edit_survives_approval_and_undo_of_the_proposal() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let manual = accept(
            &mut service,
            2,
            edit([insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)]),
        );
        let (_, manual_note) = inserted(results_of(&manual));

        let approved = approve_now(&mut service, 3, proposal).unwrap();

        // Only the reviewed bar changed: the manual note stays.
        assert_eq!(approved.revision, Revision::new(2));
        assert_eq!(
            note_in(service.snapshot(), note_id(G1)),
            Some(g1_at_fret_two())
        );
        let kept = note_in(service.snapshot(), manual_note).unwrap();
        assert_eq!((kept.position, kept.midi().unwrap()), (at(BAR_2, 0, 1), 59));

        // Undo of exactly the approval restores g1 and keeps the manual note.
        let transaction = transaction_of(&approved);
        accept(&mut service, 4, Action::UndoTransaction(transaction));
        assert_eq!(
            note_in(service.snapshot(), note_id(G1)),
            Some(expected_g1())
        );
        assert!(note_in(service.snapshot(), manual_note).is_some());
        accept(&mut service, 5, Action::Redo);
        assert_eq!(
            note_in(service.snapshot(), note_id(G1)),
            Some(g1_at_fret_two())
        );
        assert!(note_in(service.snapshot(), manual_note).is_some());
    }

    #[test]
    fn edit_then_undo_leaves_a_proposal_stale() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        accept(&mut service, 2, edit([g1_to_fret(3)]));
        accept(&mut service, 3, Action::Undo);
        assert_eq!(service.snapshot(), &g1_project());

        assert_eq!(
            approve_now(&mut service, 4, proposal).map(|_| ()),
            Err(CommandError::StaleProposal {
                proposal,
                changed: vec![cell(1, BAR_1)],
            })
        );
    }

    #[test]
    fn undo_and_redo_after_the_base_make_a_proposal_stale() {
        let mut service = CommandService::open(g1_project(), session());
        accept(&mut service, 1, edit([g1_to_fret(3)]));
        // Built on the edited bar, which Undo then restores.
        let before_undo = propose_now(&mut service, 2, [g1_to_fret(2)]);
        accept(&mut service, 3, Action::Undo);
        assert_eq!(
            service.review(before_undo, Evidence::ScoreOnly),
            Err(CommandError::StaleProposal {
                proposal: before_undo,
                changed: vec![cell(1, BAR_1)],
            })
        );

        // Built on the restored bar, which Redo changes again.
        let before_redo = propose_now(&mut service, 4, [g1_to_fret(2)]);
        accept(&mut service, 5, Action::Redo);
        assert_eq!(
            service.review(before_redo, Evidence::ScoreOnly),
            Err(CommandError::StaleProposal {
                proposal: before_redo,
                changed: vec![cell(1, BAR_1)],
            })
        );
    }

    #[test]
    fn a_note_on_another_staff_of_the_part_makes_a_proposal_stale() {
        let mut service = CommandService::open(staves_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let other_staff = Dependency::Cell {
            voice: second_staff(),
            measure: measure_id(BAR_1),
        };
        let reads = service.proposal(proposal).unwrap().reads().to_vec();
        assert!(reads.contains(&other_staff), "{reads:?}");
        // Another part may share no string with the guitar.
        accept(
            &mut service,
            2,
            edit([insert_note(other_part(), at(BAR_1, 0, 1), 1, 1)]),
        );
        assert_eq!(service.changed(proposal), Ok(vec![]));

        // The guitar's second staff now sounds on its first string with g1.
        accept(
            &mut service,
            3,
            edit([insert_note(second_staff(), at(BAR_1, 0, 1), 1, 1)]),
        );

        assert_eq!(service.changed(proposal), Ok(vec![other_staff]));
        assert_eq!(
            service.review(proposal, Evidence::ScoreOnly),
            Err(CommandError::StaleProposal {
                proposal,
                changed: vec![other_staff],
            })
        );
    }

    #[test]
    fn an_approval_that_writes_two_bars_makes_a_proposal_reading_either_stale() {
        let mut service = CommandService::open(g1_project(), session());
        let wide = propose_now(
            &mut service,
            1,
            [
                g1_to_fret(2),
                insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0),
            ],
        );
        let narrow = propose_now(
            &mut service,
            2,
            [insert_note(guitar_voice(), at(BAR_2, 1, 1), 3, 0)],
        );
        let narrow_review = service.review(narrow, Evidence::ScoreOnly).unwrap();
        approve_now(&mut service, 3, wide).unwrap();

        // Applying the narrow proposal now would drop the note the wide one
        // wrote in bar 2.
        assert_eq!(
            service.submit(request(
                Revision::new(1),
                4,
                Action::Approve {
                    proposal: narrow,
                    review: narrow_review,
                },
            )),
            Err(CommandError::StaleProposal {
                proposal: narrow,
                changed: vec![cell(1, BAR_2)],
            })
        );
    }

    #[test]
    fn a_cell_touched_but_left_as_it_was_is_read() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(
            &mut service,
            1,
            [
                g1_to_fret(3),
                g1_to_fret(0),
                insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0),
            ],
        );
        let built = service.proposal(proposal).unwrap();
        assert_eq!(built.writes(), [cell(1, BAR_2)]);
        assert!(built.reads().contains(&cell(1, BAR_1)));

        accept(&mut service, 2, edit([g1_to_fret(2)]));

        assert_eq!(service.changed(proposal), Ok(vec![cell(1, BAR_1)]));
    }

    #[test]
    fn an_unchanged_batch_writes_nothing_and_keeps_proposals_fresh() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        // Confirming g1 where it is publishes nothing.
        let unchanged = accept(&mut service, 2, edit([g1_to_fret(0)]));
        assert_eq!(unchanged.outcome, Outcome::Unchanged);

        assert_eq!(
            approve_now(&mut service, 3, proposal).map(|receipt| receipt.revision),
            Ok(Revision::new(1))
        );
    }
}

mod diff {
    use super::*;

    #[test]
    fn a_new_length_lists_every_note_of_its_event() {
        let mut service = CommandService::open(g1_project(), session());
        let half = WrittenValue::new(NoteValue::Half, 0).unwrap();
        let longer = Command::ChangeDuration {
            event: EventRef::Existing(event_id(G1_EVENT)),
            value: half,
        };

        let proposal = propose_now(&mut service, 1, [longer]);

        let built = service.proposal(proposal).unwrap();
        let lengthened = NoteDescription {
            written_value: half,
            length: quarters(2, 1),
            end: offset(2, 1),
            ..expected_g1()
        };
        assert_eq!(
            built.notes(),
            [NoteChange {
                before: Some(expected_g1()),
                after: Some(lengthened),
            }]
        );
        let [change] = built.events() else {
            panic!("one event must change, got {:?}", built.events());
        };
        assert_eq!(change.before.as_ref(), Some(&g1_event()));
        assert_eq!(
            change.after.as_ref().map(|event| event.written_value()),
            Some(half)
        );
    }

    #[test]
    fn events_within_a_span_are_listed_by_onset() {
        let mut service = CommandService::open(g1_project(), session());
        // The new rest at beat 2 comes before the deleted g1 at beat 0 in
        // the order the comparison meets them.
        let batch = [
            Command::DeleteEvent {
                event: EventRef::Existing(event_id(G1_EVENT)),
            },
            Command::InsertRest {
                voice: guitar_voice(),
                position: at(BAR_1, 2, 1),
                value: quarter_note(),
            },
        ];

        let proposal = propose_now(&mut service, 1, batch);

        let listed: Vec<_> = service
            .proposal(proposal)
            .unwrap()
            .events()
            .iter()
            .map(|change| {
                let event = change.after.as_ref().or(change.before.as_ref());
                (
                    event.map(|event| event.position()),
                    change.before.is_some(),
                    change.after.is_some(),
                )
            })
            .collect();
        assert_eq!(
            listed,
            [
                (Some(at(BAR_1, 0, 1)), true, false),
                (Some(at(BAR_1, 2, 1)), false, true)
            ]
        );
    }

    #[test]
    fn a_candidate_carries_the_revision_it_was_built_on() {
        let mut service = CommandService::open(g1_project(), session());
        accept(&mut service, 1, edit([g1_to_fret(3)]));

        let proposal = propose_now(&mut service, 2, [g1_to_fret(2)]);

        let built = service.proposal(proposal).unwrap();
        assert_eq!(built.base(), Revision::new(1));
        assert_eq!(
            built.candidate().map(Project::revision),
            Some(Revision::new(1))
        );
    }

    #[test]
    fn a_deleted_chord_and_a_new_rest_appear_as_events_and_notes() {
        let mut service = CommandService::open(g1_project(), session());
        let batch = [
            Command::AddChordTone {
                event: EventRef::Existing(event_id(G1_EVENT)),
                input: NoteInput::Fret {
                    fingering: fingering(2, 0),
                    key: g_major(),
                },
            },
            Command::InsertRest {
                voice: guitar_voice(),
                position: at(BAR_1, 1, 1),
                value: quarter_note(),
            },
        ];
        let grown = propose_now(&mut service, 1, batch);
        let built = service.proposal(grown).unwrap();
        let [
            CommandResult::ChordToneAdded { note: tone, .. },
            CommandResult::RestInserted { event: rest },
        ] = built.results()
        else {
            panic!("unexpected results {:?}", built.results());
        };
        // g1 is unchanged, so only the new tone is listed among the notes.
        assert_eq!(built.notes().len(), 1);
        assert_eq!(built.notes()[0].before, None);
        assert_eq!(
            built.notes()[0]
                .after
                .as_ref()
                .map(|note| (note.note, note.midi().unwrap())),
            Some((*tone, 59))
        );
        assert_eq!(built.events().len(), 2);
        assert_eq!(built.events()[1].after.as_ref().map(Event::id), Some(*rest));
        assert!(built.events()[1].before.is_none());

        let deleted = propose_now(
            &mut service,
            2,
            [Command::DeleteEvent {
                event: EventRef::Existing(event_id(G1_EVENT)),
            }],
        );
        let built = service.proposal(deleted).unwrap();
        assert_eq!(
            built.notes(),
            [NoteChange {
                before: Some(expected_g1()),
                after: None,
            }]
        );
        assert_eq!(built.events()[0].after, None);
    }
}

mod evidence {
    use super::*;

    #[test]
    fn unrelated_work_spoils_an_audition_but_not_a_score_only_review() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let heard = service.review(proposal, Evidence::Audition).unwrap();
        accept(
            &mut service,
            2,
            edit([insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)]),
        );

        let as_heard = request(
            Revision::new(1),
            3,
            Action::Approve {
                proposal,
                review: heard,
            },
        );
        assert_eq!(
            service.submit(as_heard),
            Err(CommandError::AuditionStale(heard))
        );
        assert_eq!(service.revision(), Revision::new(1));

        // The music the proposal read is unchanged, so a score-only review
        // can approve it.
        let approved = approve_now(&mut service, 4, proposal).unwrap();
        assert_eq!(approved.revision, Revision::new(2));
    }

    #[test]
    fn an_audition_needs_a_proposal_built_on_the_current_revision() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        accept(
            &mut service,
            2,
            edit([insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)]),
        );

        // The candidate lacks the new note, so it is not what an approval
        // would publish, and no one could have heard that.
        assert_eq!(
            service.review(proposal, Evidence::Audition),
            Err(CommandError::AuditionNotCurrent {
                proposal,
                base: Revision::INITIAL,
                current: Revision::new(1),
            })
        );
        let rebuilt = propose_now(&mut service, 3, [g1_to_fret(2)]);
        assert!(service.review(rebuilt, Evidence::Audition).is_ok());
        assert!(service.review(proposal, Evidence::ScoreOnly).is_ok());
    }

    #[test]
    fn a_sound_change_outside_the_project_spoils_an_audition() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let heard = service.review(proposal, Evidence::Audition).unwrap();
        // For example a fader moved in the mixer.
        service.record_sound_change();
        let approve = |operation_value, review| {
            request(
                Revision::INITIAL,
                operation_value,
                Action::Approve { proposal, review },
            )
        };

        assert_eq!(
            service.submit(approve(2, heard)),
            Err(CommandError::AuditionStale(heard))
        );
        let heard_again = service.review(proposal, Evidence::Audition).unwrap();
        assert_eq!(
            service
                .submit(approve(3, heard_again))
                .map(|receipt| receipt.revision),
            Ok(Revision::new(1))
        );
    }

    #[test]
    fn undo_does_not_bring_back_a_spoiled_audition() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let heard = service.review(proposal, Evidence::Audition).unwrap();
        accept(
            &mut service,
            2,
            edit([insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)]),
        );
        accept(&mut service, 3, Action::Undo);
        assert_eq!(service.snapshot(), &g1_project());

        assert_eq!(
            service.submit(request(
                Revision::new(2),
                4,
                Action::Approve {
                    proposal,
                    review: heard,
                },
            )),
            Err(CommandError::AuditionStale(heard))
        );
    }
}

mod delegates {
    use super::*;

    #[test]
    fn a_delegate_reads_only_while_its_grant_is_live() {
        let mut service = CommandService::open(g1_project(), session());
        let grant = service.grant(guitar_bars(&[BAR_1])).unwrap();
        let own = proposed(
            &service
                .delegate(grant)
                .submit(request(Revision::INITIAL, 1, propose([g1_to_fret(2)])))
                .unwrap(),
        );
        {
            let agent = service.delegate(grant);
            assert_eq!(agent.snapshot(), Ok(&g1_project()));
            assert_eq!(agent.revision(), Ok(Revision::INITIAL));
            assert!(agent.proposal(own).unwrap().candidate().is_some());
        }

        // Revoked, then an independent manual edit at a newer revision.
        service.revoke_grant(grant).unwrap();
        service
            .submit(request(Revision::INITIAL, 2, edit([g1_to_fret(3)])))
            .unwrap();
        assert_eq!(service.revision(), Revision::new(1));

        let unknown = GrantId::new(0x9999).unwrap();
        for (handle, error) in [
            (grant, CommandError::GrantRevoked(grant)),
            (unknown, CommandError::UnknownGrant(unknown)),
        ] {
            let agent = service.delegate(handle);
            assert_eq!(agent.snapshot(), Err(error.clone()));
            assert_eq!(agent.revision(), Err(error.clone()));
            assert_eq!(agent.proposal(own).map(|_| ()), Err(error));
        }
    }

    #[test]
    fn a_delegate_never_reads_a_proposal_of_another_grant() {
        let mut service = CommandService::open(g1_project(), session());
        let author = service.grant(guitar_bars(&[BAR_1])).unwrap();
        let other = service.grant(guitar_bars(&[BAR_1])).unwrap();
        let own = proposed(
            &service
                .delegate(author)
                .submit(request(Revision::INITIAL, 1, propose([g1_to_fret(2)])))
                .unwrap(),
        );
        assert!(service.delegate(author).proposal(own).is_ok());
        assert_eq!(
            service.delegate(other).proposal(own).map(|_| ()),
            Err(CommandError::UnknownProposal(own))
        );
    }

    #[test]
    fn a_measure_grant_covers_every_bar_it_lists() {
        let mut service = CommandService::open(g1_project(), session());
        let grant = service.grant(guitar_bars(&[BAR_1, BAR_2])).unwrap();
        let mut agent = service.delegate(grant);
        for (operation, command) in [
            (1, g1_to_fret(2)),
            (2, insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)),
        ] {
            assert!(
                agent
                    .submit(request(Revision::INITIAL, operation, propose([command])))
                    .is_ok()
            );
        }
    }

    #[test]
    fn the_debug_form_of_a_delegate_shows_its_grant_only() {
        let mut service = CommandService::open(g1_project(), session());
        let grant = service.grant(guitar_bars(&[BAR_1])).unwrap();
        let trusted = propose_now(&mut service, 7_654_321, [g1_to_fret(2)]);
        let review = service.review(trusted, Evidence::ScoreOnly).unwrap();
        let agent = service.delegate(grant);
        let markers = [
            format!("{:?}", OperationId::new(7_654_321).unwrap()),
            format!("{trusted:?}"),
            format!("{review:?}"),
            "Project".to_owned(),
            "CommandService".to_owned(),
        ];
        let compact = |text: String| text.replace(|c: char| c.is_whitespace() || c == ',', "");
        for printed in [format!("{agent:?}"), format!("{agent:#?}")] {
            assert_eq!(
                compact(printed.clone()),
                compact(format!("Delegate {{ grant: {grant:?}, .. }}"))
            );
            for marker in &markers {
                assert!(!printed.contains(marker.as_str()), "{marker} in {printed}");
            }
        }
    }

    #[test]
    fn a_delegate_proposes_within_its_grant_but_never_approves() {
        let mut service = CommandService::open(g1_project(), session());
        let grant = service.grant(guitar_bars(&[BAR_1])).unwrap();
        let proposal = {
            let mut agent = service.delegate(grant);
            let receipt = agent
                .submit(request(Revision::INITIAL, 1, propose([g1_to_fret(2)])))
                .unwrap();
            proposed(&receipt)
        };
        assert_eq!(service.proposal(proposal).unwrap().grant(), Some(grant));
        let review = service.review(proposal, Evidence::ScoreOnly).unwrap();

        let mut agent = service.delegate(grant);
        for (operation_value, action) in [
            (2, Action::Approve { proposal, review }),
            (3, edit([g1_to_fret(3)])),
            (4, Action::Undo),
            (5, Action::Redo),
        ] {
            assert_eq!(
                agent.submit(request(Revision::INITIAL, operation_value, action)),
                Err(CommandError::Denied)
            );
        }
        assert_eq!(agent.snapshot(), Ok(&g1_project()));

        // The trusted caller approves it.
        let approved = service
            .submit(request(
                Revision::INITIAL,
                6,
                Action::Approve { proposal, review },
            ))
            .unwrap();
        assert_eq!(approved.revision, Revision::new(1));
        let Outcome::Edited { transaction, .. } = approved.outcome else {
            panic!("expected an approved transaction");
        };
        let action = Action::UndoTransaction(transaction);
        let current = service.snapshot().clone();
        // Reuse the operation identity already bound by this delegate's proposal.
        for operation in [1, 7] {
            assert_eq!(
                service.delegate(grant).submit(request(
                    approved.revision,
                    operation,
                    action.clone()
                )),
                Err(CommandError::Denied)
            );
        }
        assert_eq!(service.snapshot(), &current);
        assert_eq!(service.revision(), approved.revision);
        assert_eq!(service.undo_stack().collect::<Vec<_>>(), [transaction]);
        assert_eq!(service.redo_stack().count(), 0);
        service
            .submit(request(approved.revision, 7, action))
            .unwrap();
        assert_eq!(service.snapshot(), &g1_project());
        assert_eq!(service.undo_stack().count(), 0);
        assert_eq!(service.redo_stack().collect::<Vec<_>>(), [transaction]);
    }

    #[test]
    fn a_proposal_outside_its_grant_is_refused() {
        let mut service = CommandService::open(g1_project(), session());
        let grant = service.grant(guitar_bars(&[BAR_2])).unwrap();
        let mut agent = service.delegate(grant);

        let refused = agent.submit(request(Revision::INITIAL, 1, propose([g1_to_fret(2)])));

        assert_eq!(
            refused,
            Err(CommandError::OutOfScope {
                grant,
                dependency: cell(1, BAR_1),
            })
        );
        assert_eq!(agent.snapshot(), Ok(&g1_project()));
    }

    #[test]
    fn a_revoked_grant_stops_a_retry_a_review_and_an_approval() {
        let mut service = CommandService::open(g1_project(), session());
        let grant = service.grant(guitar_bars(&[BAR_1])).unwrap();
        let ask = request(Revision::INITIAL, 1, propose([g1_to_fret(2)]));
        let proposal = proposed(&service.delegate(grant).submit(ask.clone()).unwrap());
        let review = service.review(proposal, Evidence::ScoreOnly).unwrap();

        service.revoke_grant(grant).unwrap();

        // The grant is the delegate's scope, checked before its receipt.
        assert_eq!(
            service.delegate(grant).submit(ask),
            Err(CommandError::GrantRevoked(grant))
        );
        assert_eq!(
            service.review(proposal, Evidence::ScoreOnly),
            Err(CommandError::GrantRevoked(grant))
        );
        assert_eq!(
            service.submit(request(
                Revision::INITIAL,
                2,
                Action::Approve { proposal, review },
            )),
            Err(CommandError::GrantRevoked(grant))
        );
        assert_eq!(service.snapshot(), &g1_project());
    }

    #[test]
    fn a_delegate_withdraws_only_proposals_of_its_own_grant() {
        let mut service = CommandService::open(g1_project(), session());
        let grant = service.grant(guitar_bars(&[BAR_1])).unwrap();
        let own = proposed(
            &service
                .delegate(grant)
                .submit(request(Revision::INITIAL, 1, propose([g1_to_fret(2)])))
                .unwrap(),
        );
        let trusted = propose_now(&mut service, 2, [g1_to_fret(3)]);
        let mut agent = service.delegate(grant);

        assert_eq!(
            agent.submit(request(
                Revision::INITIAL,
                3,
                Action::Discard { proposal: trusted },
            )),
            Err(CommandError::UnknownProposal(trusted))
        );
        assert_eq!(
            agent.proposal(trusted).map(|_| ()),
            Err(CommandError::UnknownProposal(trusted))
        );
        assert!(agent.proposal(own).is_ok());
        let withdrawn = agent
            .submit(request(
                Revision::INITIAL,
                4,
                Action::Discard { proposal: own },
            ))
            .unwrap();
        assert_eq!(withdrawn.outcome, Outcome::Discarded { proposal: own });
    }

    #[test]
    fn each_caller_has_its_own_operation_identities() {
        let mut service = CommandService::open(g1_project(), session());
        let grant = service.grant(guitar_bars(&[BAR_1])).unwrap();
        let ask = request(Revision::INITIAL, 1, propose([g1_to_fret(2)]));
        let trusted = service.submit(ask.clone()).unwrap();

        // The delegate's operation 1 is its own: it neither receives nor
        // conflicts with the trusted caller's receipt.
        let delegated = service.delegate(grant).submit(ask.clone()).unwrap();

        assert_ne!(proposed(&delegated), proposed(&trusted));
        assert_eq!(service.submit(ask.clone()), Ok(trusted));
        assert_eq!(service.delegate(grant).submit(ask), Ok(delegated));
    }

    #[test]
    fn a_foreign_proposal_looks_missing_to_a_delegate() {
        let mut service = CommandService::open(g1_project(), session());
        let trusted = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let grant = service.grant(guitar_bars(&[BAR_2])).unwrap();
        let missing = ProposalId::new(0xDEAD).unwrap();
        let mut agent = service.delegate(grant);

        for (operation_value, proposal) in [(1, trusted), (2, missing)] {
            assert_eq!(
                agent.submit(request(
                    Revision::INITIAL,
                    operation_value,
                    Action::Discard { proposal },
                )),
                Err(CommandError::UnknownProposal(proposal))
            );
        }
    }

    #[test]
    fn the_project_and_session_come_before_the_grant_and_the_grant_before_the_action() {
        let mut service = CommandService::open(g1_project(), session());
        let grant = service.grant(guitar_bars(&[BAR_1])).unwrap();
        service.revoke_grant(grant).unwrap();
        let other = SessionId::new(SESSION + 5).unwrap();

        let wrong_session = request_in(other, Revision::INITIAL, 1, propose([g1_to_fret(2)]));
        assert_eq!(
            service.delegate(grant).submit(wrong_session),
            Err(CommandError::WrongSession(other))
        );
        // An action a delegate may never take still meets the grant first.
        assert_eq!(
            service
                .delegate(grant)
                .submit(request(Revision::INITIAL, 2, Action::Undo)),
            Err(CommandError::GrantRevoked(grant))
        );
    }

    #[test]
    fn a_trusted_retry_after_revocation_returns_the_receipt() {
        let mut service = CommandService::open(g1_project(), session());
        let grant = service.grant(guitar_bars(&[BAR_1])).unwrap();
        let proposal = proposed(
            &service
                .delegate(grant)
                .submit(request(Revision::INITIAL, 1, propose([g1_to_fret(2)])))
                .unwrap(),
        );
        let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
        let approve = request(Revision::INITIAL, 2, Action::Approve { proposal, review });
        let approved = service.submit(approve.clone()).unwrap();

        service.revoke_grant(grant).unwrap();

        // The approval happened, so its retry is answered from the receipt.
        assert_eq!(service.submit(approve), Ok(approved));
    }

    #[test]
    fn a_grant_on_another_part_covers_nothing_of_this_part() {
        let mut service = CommandService::open(staves_project(), session());
        let grant = service
            .grant(vec![Target::Measures {
                part: PartId::new(SECOND_PART).unwrap(),
                measures: vec![measure_id(BAR_1)],
            }])
            .unwrap();

        let refused =
            service
                .delegate(grant)
                .submit(request(Revision::INITIAL, 1, propose([g1_to_fret(2)])));

        assert_eq!(
            refused,
            Err(CommandError::OutOfScope {
                grant,
                dependency: cell(1, BAR_1),
            })
        );
    }

    #[test]
    fn an_unknown_grant_grants_nothing() {
        let mut service = CommandService::open(g1_project(), session());
        let forged = GrantId::new(0xBAD).unwrap();

        assert_eq!(
            service.delegate(forged).submit(request(
                Revision::INITIAL,
                1,
                propose([g1_to_fret(2)])
            )),
            Err(CommandError::UnknownGrant(forged))
        );
    }
}

mod history {
    use super::*;

    #[test]
    fn a_targeted_undo_refuses_when_later_work_sits_above_it() {
        let mut service = CommandService::open(g1_project(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        let approval = transaction_of(&approve_now(&mut service, 2, proposal).unwrap());
        let manual = transaction_of(&accept(
            &mut service,
            3,
            edit([insert_note(guitar_voice(), at(BAR_2, 0, 1), 2, 0)]),
        ));

        let refused = service.submit(request(
            Revision::new(2),
            4,
            Action::UndoTransaction(approval),
        ));

        assert_eq!(
            refused,
            Err(CommandError::NotHistoryHead {
                requested: approval,
                head: Some(manual),
            })
        );
        assert_eq!(service.revision(), Revision::new(2));
        assert_eq!(undo_stack(&service), [approval, manual]);
        accept(&mut service, 5, Action::UndoTransaction(manual));
        accept(&mut service, 6, Action::UndoTransaction(approval));
        assert_eq!(service.snapshot(), &g1_project());
        assert_eq!(redo_stack(&service), [manual, approval]);
    }

    #[test]
    fn a_targeted_undo_of_an_empty_history_names_no_head() {
        let mut service = CommandService::open(g1_project(), session());
        let unknown = TransactionId::new(1).unwrap();

        assert_eq!(
            service.submit(request(
                Revision::INITIAL,
                1,
                Action::UndoTransaction(unknown),
            )),
            Err(CommandError::NotHistoryHead {
                requested: unknown,
                head: None,
            })
        );
    }
}
