#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{TempProject, at, bar, g1, g1_event, op, quarter, save, voice};
use librecompose_project_core::{
    Action, Alteration, Capo, Clef, ClefChange, Command, CommandError, CommandResult, Event,
    EventId, Fingering, Fret, FrettedInstrument, InstrumentAssignment, KeySignature, Measure, Note,
    NoteId, Outcome, Part, PartId, Playability, Project, ProjectId, Rejection,
    Request as EditorRequest, RetuneChoice, RetunePolicy, Revision, Score, SpelledPitch, Staff,
    Step, StringNumber, StructureError, Tie, TimeSignature, Timeline, Transposition, Tuning, Voice,
};
use librecompose_project_io::{
    Effect, Error, Intent, Request, Writer, check_electric_retune_candidate,
};

fn pitch(step: Step, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, Alteration::Natural, octave).unwrap()
}

fn electric(tuning: Tuning, highest: u8) -> FrettedInstrument {
    FrettedInstrument::electric_guitar(
        tuning,
        Fret::new(highest),
        Capo::NONE,
        Transposition::OCTAVE_DOWN,
    )
    .unwrap()
}

fn part_id() -> PartId {
    PartId::new(1).unwrap()
}

fn low_note() -> NoteId {
    NoteId::new(2).unwrap()
}

fn stop(string: u8, fret: u8) -> Fingering {
    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret))
}

fn project(instrument: FrettedInstrument, extra: Option<(SpelledPitch, Fingering)>) -> Project {
    let high = Note::fretted(g1(), pitch(Step::E, 4), stop(1, 0));
    let high = if let Some((sounding, fingering)) = extra {
        Event::chord(
            g1_event(),
            at(1, 0),
            quarter(),
            [
                high,
                Note::fretted(NoteId::new(5).unwrap(), sounding, fingering),
            ],
        )
    } else {
        Event::new(g1_event(), at(1, 0), quarter(), high)
    }
    .unwrap();
    let events = [
        high,
        Event::new(
            EventId::new(3).unwrap(),
            at(1, 1),
            quarter(),
            Note::fretted(low_note(), pitch(Step::E, 2), stop(6, 0)),
        )
        .unwrap(),
    ];
    project_with_events(instrument, events, None)
}

fn project_with_events(
    instrument: FrettedInstrument,
    events: [Event; 2],
    tie: Option<Tie>,
) -> Project {
    let slot = voice();
    let staff = Staff::new(slot.staff(), [Voice::new(slot.voice(), events).unwrap()])
        .unwrap()
        .with_clefs([ClefChange::new(at(1, 0), Clef::TrebleOctaveDown)])
        .unwrap();
    let part = Part::new(
        part_id(),
        InstrumentAssignment::Fretted(instrument),
        [staff],
    )
    .unwrap();
    Project::new(
        ProjectId::new(4).unwrap(),
        Timeline::new([Measure::with_time_signature(
            bar(1),
            TimeSignature::new(4, 4).unwrap(),
        )])
        .unwrap(),
        Some(Score::new([part]).unwrap().with_ties(tie).unwrap()),
    )
    .unwrap()
}

fn change_open(string: usize, open: SpelledPitch) -> FrettedInstrument {
    let mut opens = Tuning::standard_guitar().open_strings().to_vec();
    opens[string - 1] = open;
    electric(Tuning::new(opens).unwrap(), 24)
}

fn drop_d() -> FrettedInstrument {
    change_open(6, pitch(Step::D, 2))
}

fn preserve_frets() -> RetunePolicy {
    RetunePolicy::PreserveFrets {
        fallback_key: KeySignature::new(0).unwrap(),
    }
}

fn editor_request(writer: &Writer, operation: u128, policy: RetunePolicy) -> EditorRequest {
    let current = writer.current().unwrap();
    EditorRequest {
        project: current.id(),
        session: writer.session(),
        operation: op(operation),
        expected: current.revision(),
        action: Action::Edit {
            commands: vec![Command::RetunePart {
                part: part_id(),
                instrument: drop_d(),
                policy,
            }],
            playability: Playability::Require,
        },
    }
}

fn frets(project: &Project) -> &FrettedInstrument {
    project.score().unwrap().parts()[0]
        .instrument()
        .fretted()
        .unwrap()
}

#[test]
fn checked_retune_of_a_saved_22_fret_electric_keeps_frets() {
    let directory = TempProject::new().unwrap();
    let initial = project(electric(Tuning::standard_guitar(), 22), None);
    let mut writer = Writer::create(directory.path(), initial.clone(), &[]).unwrap();
    let original = save(&mut writer, 1);
    writer.close_clean().unwrap();

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current_version(), Some(original));
    assert_eq!(writer.current(), Some(&initial));
    assert_eq!(
        frets(writer.current().unwrap()).highest_fret(),
        Fret::new(22)
    );

    let durable = roundtrip(retune(&writer, 2, drop_d(), preserve_frets()));
    let request = editor_request(&writer, 2, preserve_frets());
    let receipt = writer.submit_editor(request).unwrap().unwrap();
    let Outcome::Edited { results, .. } = receipt.outcome else {
        panic!("the retune must edit the score");
    };
    assert_eq!(results, [CommandResult::PartRetuned { part: part_id() }]);
    let current = writer.current().unwrap();
    assert_eq!(frets(current), &drop_d());
    let note = current.describe_note(low_note()).unwrap();
    assert_eq!(note.fingering(), Some(stop(6, 0)));
    assert_eq!(note.written(), Some(pitch(Step::D, 3)));
    assert_eq!(note.midi(), Some(38));
    let retuned = current.clone();
    let written_receipt = writer.lookup(&durable).unwrap().unwrap();
    let saved = save(&mut writer, 3);
    writer.close_clean().unwrap();

    let writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current_version(), Some(saved));
    assert_eq!(writer.current(), Some(&retuned));
    assert_eq!(writer.version(original).unwrap().project, initial);
    assert_eq!(writer.lookup(&durable).unwrap(), Some(written_receipt));
    assert_eq!(writer.history(), (0, 0));
}

fn retune(
    writer: &Writer,
    operation: u128,
    instrument: FrettedInstrument,
    policy: RetunePolicy,
) -> Request {
    writer.request(
        op(operation),
        Intent::RetuneElectric {
            part: part_id(),
            instrument,
            policy,
        },
    )
}

fn preserve_pitches(choices: &[(NoteId, u8)]) -> RetunePolicy {
    RetunePolicy::PreservePitches {
        choices: choices
            .iter()
            .map(|&(note, string)| RetuneChoice {
                note,
                string: stop(string, 0).string(),
            })
            .collect(),
    }
}

fn roundtrip(request: Request) -> Request {
    let bytes = request.to_bytes().unwrap();
    let decoded = Request::from_bytes(&bytes).unwrap();
    assert_eq!(decoded, request);
    assert_eq!(decoded.to_bytes().unwrap(), bytes);
    decoded
}

#[test]
fn preserve_pitches_replays_the_receipt_through_undo_redo_and_recovery() {
    let directory = TempProject::new().unwrap();
    let initial = project(electric(Tuning::standard_guitar(), 22), None);
    let mut writer = Writer::create(directory.path(), initial.clone(), &[]).unwrap();
    let saved = save(&mut writer, 1);

    let fret_policy = preserve_frets();
    let other_policy = retune(&writer, 2, drop_d(), fret_policy.clone());
    roundtrip(other_policy.clone());
    let request = roundtrip(retune(&writer, 2, drop_d(), preserve_pitches(&[])));
    let changed = writer.submit(&request).unwrap();
    assert!(matches!(&changed.effect, Effect::Edited(_, ids) if ids.is_empty()));
    assert_eq!(changed.revision, Revision::new(1));
    let entry = writer.current().unwrap().describe_note(low_note()).unwrap();
    assert_eq!(entry.fingering(), Some(stop(6, 2)));
    assert_eq!(entry.written(), Some(pitch(Step::E, 3)));
    assert_eq!(entry.midi(), Some(40));
    assert_eq!(writer.history(), (1, 0));

    writer.submit(&writer.request(op(3), Intent::Undo)).unwrap();
    let undone = writer.current().unwrap().clone();
    assert_eq!(frets(&undone), frets(&initial));
    assert_eq!(writer.history(), (0, 1));
    let generation = writer.generation();

    for conflict in [
        other_policy,
        Request {
            intent: Intent::RetuneElectric {
                part: part_id(),
                instrument: electric(drop_d().tuning().clone(), 22),
                policy: preserve_pitches(&[]),
            },
            ..request.clone()
        },
        Request {
            intent: Intent::RetuneElectric {
                part: part_id(),
                instrument: electric(Tuning::standard_guitar(), 24),
                policy: preserve_pitches(&[]),
            },
            ..request.clone()
        },
        Request {
            intent: Intent::RetuneElectric {
                part: part_id(),
                instrument: drop_d(),
                policy: preserve_pitches(&[(g1(), 2)]),
            },
            ..request.clone()
        },
    ] {
        assert!(matches!(
            writer.submit(&conflict),
            Err(Error::OperationConflict)
        ));
    }
    assert_eq!(writer.submit(&request).unwrap(), changed);
    assert_eq!(writer.current(), Some(&undone));
    assert_eq!(writer.current().unwrap().revision(), Revision::new(2));
    assert_eq!(writer.generation(), generation);

    writer.submit(&writer.request(op(4), Intent::Redo)).unwrap();
    assert_eq!(writer.history(), (1, 0));
    let redone = writer.current().unwrap().clone();
    assert_eq!(frets(&redone), &drop_d());
    assert_eq!(
        redone.describe_note(low_note()).unwrap().fingering(),
        Some(stop(6, 2))
    );

    let same = retune(&writer, 5, drop_d(), fret_policy);
    let no_op = writer.submit(&same).unwrap();
    assert_eq!(no_op.effect, Effect::Unchanged);
    assert_eq!(no_op.revision, Revision::new(3));
    assert_eq!(writer.history(), (1, 0));
    assert_eq!(writer.current(), Some(&redone));
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current_version(), Some(saved));
    assert_eq!(writer.current(), Some(&initial));
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &redone);
    assert_eq!(writer.submit(&request).unwrap(), changed);
    assert_eq!(writer.submit(&same).unwrap(), no_op);
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.current(), Some(&redone));
    assert_eq!(writer.history(), (0, 0));
}

#[test]
fn off_string_choices_are_explicit_and_checked_before_durable_publication() {
    let directory = TempProject::new().unwrap();
    let initial = project(electric(Tuning::standard_guitar(), 22), None);
    let mut writer = Writer::create(directory.path(), initial.clone(), &[]).unwrap();
    let generation = writer.generation();

    let raised = change_open(1, pitch(Step::F, 4));
    let missing = retune(&writer, 1, raised.clone(), preserve_pitches(&[]));
    assert!(matches!(writer.submit(&missing), Err(Error::Command(error))
        if matches!(*error, CommandError::Rejected { reason: Rejection::RetuneChoices(ref needed), .. }
            if needed.len() == 1 && needed[0].note == g1() && needed[0].choices.contains(&stop(2, 5)))));

    let unaffected = retune(&writer, 1, drop_d(), preserve_pitches(&[(g1(), 2)]));
    assert!(matches!(
        writer.submit(&unaffected),
        Err(Error::Invalid("electric retune choice"))
    ));
    let impossible = retune(
        &writer,
        1,
        change_open(6, pitch(Step::F, 2)),
        preserve_pitches(&[]),
    );
    assert!(
        matches!(writer.submit(&impossible), Err(Error::Command(error))
        if matches!(*error, CommandError::Unplayable { .. }))
    );
    assert_eq!(writer.current(), Some(&initial));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (0, 0));
    assert!(writer.lookup(&missing).unwrap().is_none());

    let explicit = roundtrip(retune(&writer, 1, raised, preserve_pitches(&[(g1(), 2)])));
    let receipt = writer.submit(&explicit).unwrap();
    assert!(matches!(&receipt.effect, Effect::Edited(_, ids) if ids.is_empty()));
    let high = writer.current().unwrap().describe_note(g1()).unwrap();
    assert_eq!(high.fingering(), Some(stop(2, 5)));
    assert_eq!(high.written(), Some(pitch(Step::E, 5)));
    assert_eq!(high.midi(), Some(64));
}

#[test]
fn an_explicit_choice_can_repair_a_legacy_stop_past_fret_22() {
    let directory = TempProject::new().unwrap();
    let legacy = Note::fretted(g1(), pitch(Step::E, 6), stop(1, 24));
    let initial = project_with_events(
        electric(Tuning::standard_guitar(), 22),
        [
            Event::new(g1_event(), at(1, 0), quarter(), legacy).unwrap(),
            Event::rest(EventId::new(3).unwrap(), at(1, 1), quarter()).unwrap(),
        ],
        None,
    );
    let mut writer = Writer::create(directory.path(), initial, &[]).unwrap();
    let mut opens = Tuning::standard_guitar().open_strings().to_vec();
    opens[0] = pitch(Step::D, 4);
    opens[1] = pitch(Step::F, 4);
    let target = electric(Tuning::new(opens).unwrap(), 24);
    let request = retune(&writer, 1, target, preserve_pitches(&[(g1(), 2)]));
    writer.submit(&request).unwrap();
    let repaired = writer.current().unwrap().describe_note(g1()).unwrap();
    assert_eq!(repaired.fingering(), Some(stop(2, 23)));
    assert_eq!(repaired.written(), Some(pitch(Step::E, 7)));
    assert_eq!(repaired.midi(), Some(88));
    assert!(repaired.diagnostics.is_empty());
}

#[test]
fn choosing_an_occupied_string_rolls_back_even_after_save() {
    let directory = TempProject::new().unwrap();
    let initial = project(
        electric(Tuning::standard_guitar(), 22),
        Some((pitch(Step::B, 3), stop(2, 0))),
    );
    let mut writer = Writer::create(directory.path(), initial.clone(), &[]).unwrap();
    let saved = save(&mut writer, 1);
    let generation = writer.generation();
    let occupied = retune(
        &writer,
        2,
        change_open(1, pitch(Step::F, 4)),
        preserve_pitches(&[(g1(), 2)]),
    );
    assert!(
        matches!(writer.submit(&occupied), Err(Error::Command(error))
        if matches!(*error, CommandError::Unplayable { .. }))
    );
    assert_eq!(writer.current(), Some(&initial));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (0, 0));
    assert!(writer.lookup(&occupied).unwrap().is_none());
    writer.close_clean().unwrap();
    let writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current_version(), Some(saved));
    assert_eq!(writer.current(), Some(&initial));
    assert!(writer.recovery_offer().is_none());
}

#[test]
fn a_pitch_change_that_breaks_a_tie_cannot_publish() {
    let directory = TempProject::new().unwrap();
    let first = Note::fretted(g1(), pitch(Step::E, 4), stop(1, 0));
    let continuation = Note::fretted(low_note(), pitch(Step::E, 4), stop(2, 5));
    let initial = project_with_events(
        electric(Tuning::standard_guitar(), 22),
        [
            Event::new(g1_event(), at(1, 0), quarter(), first).unwrap(),
            Event::new(EventId::new(3).unwrap(), at(1, 1), quarter(), continuation).unwrap(),
        ],
        Some(Tie::new(g1(), low_note())),
    );
    let mut writer = Writer::create(directory.path(), initial.clone(), &[]).unwrap();
    let generation = writer.generation();
    let request = retune(
        &writer,
        1,
        change_open(1, pitch(Step::F, 4)),
        preserve_frets(),
    );
    assert!(matches!(writer.submit(&request), Err(Error::Command(error))
        if matches!(*error, CommandError::Invalid(StructureError::TiePitchMismatch { .. }))));
    assert_eq!(writer.current(), Some(&initial));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (0, 0));
    assert!(writer.lookup(&request).unwrap().is_none());
}

#[test]
fn existing_unplayable_notes_on_the_retuned_part_block_changed_setup_only() {
    let extra_notes = [
        (pitch(Step::E, 4), stop(1, 0)),
        (pitch(Step::D, 4), stop(2, 0)),
    ];
    let policies = [preserve_frets(), preserve_pitches(&[])];
    for (extra, policy) in extra_notes.into_iter().zip(policies) {
        let directory = TempProject::new().unwrap();
        let initial = project(electric(Tuning::standard_guitar(), 24), Some(extra));
        assert!(
            initial
                .diagnostics()
                .iter()
                .any(|finding| finding.notes().next().is_some())
        );
        let mut writer = Writer::create(directory.path(), initial.clone(), &[]).unwrap();
        let initial_generation = writer.generation();

        // Neither finding involves string 6, which is the only one retuned here.
        let retuned = retune(&writer, 1, drop_d(), policy.clone());
        assert!(matches!(
            writer.submit(&retuned),
            Err(Error::Invalid("unplayable electric retune"))
        ));
        assert_eq!(writer.current(), Some(&initial));
        assert_eq!(writer.generation(), initial_generation);
        assert!(writer.lookup(&retuned).unwrap().is_none());

        let same = retune(&writer, 1, frets(&initial).clone(), policy);
        let receipt = writer.submit(&same).unwrap();
        assert_eq!(receipt.effect, Effect::Unchanged);
        assert_eq!(writer.submit(&same).unwrap(), receipt);
        assert_eq!(writer.current(), Some(&initial));
        assert_eq!(writer.history(), (0, 0));
    }
}

#[test]
fn the_candidate_guard_ignores_findings_on_other_parts() {
    let initial = project(
        electric(Tuning::standard_guitar(), 22),
        Some((pitch(Step::E, 4), stop(1, 0))),
    );
    let first = initial.score().unwrap().parts()[0].clone();
    let other_id = PartId::new(100).unwrap();
    let other = Part::new(other_id, InstrumentAssignment::Fretted(drop_d()), []).unwrap();
    let project = Project::new(
        initial.id(),
        initial.timeline().clone(),
        Some(Score::new([first, other]).unwrap()),
    )
    .unwrap();
    assert!(check_electric_retune_candidate(&project, part_id()).is_err());
    assert!(check_electric_retune_candidate(&project, other_id).is_ok());
}

#[test]
fn a_typed_fresh_retune_checks_source_profile_after_staleness() {
    let standard = Tuning::standard_guitar();
    let seven = Tuning::new(
        standard
            .open_strings()
            .iter()
            .copied()
            .chain([pitch(Step::B, 1)]),
    )
    .unwrap();
    let with_profile = |capo, transpose| {
        FrettedInstrument::electric_guitar(standard.clone(), Fret::new(22), capo, transpose)
            .unwrap()
    };
    for source in [
        FrettedInstrument::standard_guitar(Capo::NONE).unwrap(),
        electric(standard.clone(), 25),
        electric(seven, 22),
        with_profile(Capo::at_fret(1), Transposition::OCTAVE_DOWN),
        with_profile(Capo::NONE, Transposition::CONCERT),
    ] {
        let directory = TempProject::new().unwrap();
        let initial = project(source, None);
        let mut writer = Writer::create(directory.path(), initial.clone(), &[]).unwrap();
        let request = roundtrip(retune(&writer, 1, drop_d(), preserve_frets()));
        let stale = Request {
            expected: Revision::new(1),
            ..request.clone()
        };
        let generation = writer.generation();
        assert!(matches!(writer.submit(&stale), Err(Error::StaleRequest)));
        assert!(matches!(
            writer.submit(&request),
            Err(Error::Invalid("electric retune source"))
        ));
        assert_eq!(writer.current(), Some(&initial));
        assert_eq!(writer.generation(), generation);
        assert_eq!(writer.history(), (0, 0));
        assert!(writer.lookup(&request).unwrap().is_none());
    }
}

#[test]
fn the_editor_cannot_downgrade_or_mix_a_retune() {
    let directory = TempProject::new().unwrap();
    let initial = project(electric(Tuning::standard_guitar(), 22), None);
    let mut writer = Writer::create(directory.path(), initial.clone(), &[]).unwrap();
    let generation = writer.generation();
    let request = editor_request(&writer, 1, preserve_frets());
    let Action::Edit { commands, .. } = request.action.clone() else {
        panic!("expected retune edit");
    };
    let mixed = [commands[0].clone(), Command::DeleteNote { note: g1() }].to_vec();
    for (commands, playability) in [
        (commands, Playability::Report),
        (mixed, Playability::Require),
    ] {
        let refused = EditorRequest {
            action: Action::Edit {
                commands,
                playability,
            },
            ..request.clone()
        };
        assert!(matches!(
            writer.submit_editor(refused),
            Err(Error::Unsupported(_))
        ));
    }
    assert_eq!(writer.current(), Some(&initial));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (0, 0));
}
