#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{TempProject, at, bar, g1, g1_event, op, quarter, save, voice};
use librecompose_project_core::*;
use librecompose_project_io::{Effect, Error, Intent, Request as Durable, Writer};

fn part_id() -> PartId {
    PartId::new(1).unwrap()
}

fn stop(string: u8, fret: u8) -> Fingering {
    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret))
}

fn standard(capo: u8) -> FrettedInstrument {
    FrettedInstrument::standard_guitar(Capo::at_fret(capo)).unwrap()
}

fn electric(highest: u8, capo: u8, tuning: Tuning) -> FrettedInstrument {
    FrettedInstrument::electric_guitar(
        tuning,
        Fret::new(highest),
        Capo::at_fret(capo),
        Transposition::OCTAVE_DOWN,
    )
    .unwrap()
}

fn drop_d() -> Tuning {
    let mut opens = Tuning::standard_guitar().open_strings().to_vec();
    opens[5] = SpelledPitch::new(Step::D, Alteration::Natural, 2).unwrap();
    Tuning::new(opens).unwrap()
}

fn guitar(instrument: FrettedInstrument, midi: u8, fingering: Fingering) -> Project {
    let slot = voice();
    let pitch = KeySignature::new(0).unwrap().spell(midi).unwrap();
    let note = Note::fretted(g1(), pitch, fingering);
    let event = Event::new(g1_event(), at(1, 0), quarter(), note).unwrap();
    let staff = Staff::new(slot.staff(), [Voice::new(slot.voice(), [event]).unwrap()]).unwrap();
    let part = Part::new(
        part_id(),
        InstrumentAssignment::Fretted(instrument),
        [staff],
    )
    .unwrap();
    Project::new(
        ProjectId::new(2).unwrap(),
        Timeline::new([Measure::with_time_signature(
            bar(1),
            TimeSignature::COMMON_TIME,
        )])
        .unwrap(),
        Some(Score::new([part]).unwrap()),
    )
    .unwrap()
}

fn request(
    writer: &Writer,
    number: u128,
    instrument: FrettedInstrument,
    policy: RetunePolicy,
) -> Request {
    Request {
        project: writer.scope().project,
        session: writer.session(),
        operation: op(number),
        expected: writer.current().unwrap().revision(),
        action: Action::Edit {
            commands: vec![Command::RetunePart {
                part: part_id(),
                instrument,
                policy,
            }],
            playability: Playability::Require,
        },
    }
}

fn pitches(choices: &[(NoteId, u8)]) -> RetunePolicy {
    RetunePolicy::PreservePitches {
        choices: choices
            .iter()
            .map(|&(note, string)| RetuneChoice {
                note,
                string: StringNumber::new(string).unwrap(),
            })
            .collect(),
    }
}

#[test]
fn ordinary_guitar_keeps_its_pitch_and_note_when_adding_capo_two() {
    let directory = TempProject::new().unwrap();
    let original = guitar(standard(0), 68, stop(1, 4));
    let mut writer = Writer::create(directory.path(), original.clone(), &[]).unwrap();
    let initial_version = save(&mut writer, 1);
    let target = standard(2);
    let action = request(&writer, 2, target.clone(), pitches(&[]));
    let durable = setup(&writer, 2, target.clone(), pitches(&[]));
    assert!(writer.submit_editor(action.clone()).unwrap().is_some());
    assert_note(&writer, &target, 68, 1, 2);
    let accepted = writer.lookup(&durable).unwrap().unwrap();
    assert!(matches!(&accepted.effect, Effect::Edited(_, ids) if ids.is_empty()));
    let current = writer.current().unwrap().clone();
    writer.submit(&writer.request(op(3), Intent::Undo)).unwrap();
    assert_eq!(writer.current(), Some(&original));
    assert!(writer.submit_editor(action.clone()).unwrap().is_none());
    assert_eq!(writer.submit(&durable).unwrap(), accepted);
    let conflict = Durable {
        intent: Intent::RetuneSetup {
            part: part_id(),
            instrument: target.clone(),
            policy: frets(),
        },
        ..durable.clone()
    };
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.history(), (0, 1));
    writer.submit(&writer.request(op(4), Intent::Redo)).unwrap();
    assert_eq!(writer.current(), Some(&current));
    let capod = save(&mut writer, 5);
    writer.close_clean().unwrap();

    let mut reopened = Writer::open(directory.path()).unwrap();
    assert_eq!(reopened.current_version(), Some(capod));
    assert_eq!(reopened.version(initial_version).unwrap().project, original);
    assert_note(&reopened, &target, 68, 1, 2);
    assert_eq!(reopened.history(), (0, 0));
    assert!(reopened.submit_editor(action).unwrap().is_none());
    assert_eq!(reopened.submit(&durable).unwrap(), accepted);
    assert!(matches!(
        reopened.lookup(&conflict),
        Err(Error::OperationConflict)
    ));
}

fn frets() -> RetunePolicy {
    RetunePolicy::PreserveFrets {
        fallback_key: KeySignature::new(0).unwrap(),
    }
}

fn setup(
    writer: &Writer,
    number: u128,
    instrument: FrettedInstrument,
    policy: RetunePolicy,
) -> Durable {
    let part = part_id();
    let durable = writer.request(
        op(number),
        Intent::RetuneSetup {
            part,
            instrument,
            policy,
        },
    );
    let wire = durable.to_bytes().unwrap();
    assert_eq!(Durable::from_bytes(&wire).unwrap(), durable);
    durable
}

fn legacy(
    writer: &Writer,
    number: u128,
    instrument: FrettedInstrument,
    policy: RetunePolicy,
) -> Durable {
    let part = part_id();
    let durable = writer.request(
        op(number),
        Intent::RetuneElectric {
            part,
            instrument,
            policy,
        },
    );
    let wire = durable.to_bytes().unwrap();
    assert_eq!(Durable::from_bytes(&wire).unwrap(), durable);
    durable
}

fn assert_note(writer: &Writer, instrument: &FrettedInstrument, midi: u8, string: u8, fret: u8) {
    let project = writer.current().unwrap();
    assert_eq!(
        project.score().unwrap().parts()[0].instrument().fretted(),
        Some(instrument)
    );
    let event = &project.score().unwrap().voice(voice()).unwrap().events()[0];
    assert_eq!(event.id(), g1_event());
    assert_eq!(event.notes()[0].id(), g1());
    let note = project.describe_note(g1()).unwrap();
    assert_eq!(note.midi(), Some(midi));
    assert_eq!(note.fingering(), Some(stop(string, fret)));
}

#[test]
fn changing_capo_uses_the_capoed_source_pitch_for_explicit_string_choices() {
    let directory = TempProject::new().unwrap();
    let original = guitar(standard(2), 66, stop(1, 0));
    let mut writer = Writer::create(directory.path(), original.clone(), &[]).unwrap();
    let target = standard(4);
    let before = writer.generation();
    for (instrument, choices) in [
        (target.clone(), vec![(g1(), 1)]),
        (target.clone(), vec![(g1(), 2), (g1(), 2)]),
        (target.clone(), vec![(NoteId::new(99).unwrap(), 2)]),
        (target.clone(), vec![(g1(), 7)]),
        (standard(1), vec![(g1(), 2)]),
    ] {
        let repeatable = request(&writer, 1, instrument, pitches(&choices));
        assert!(matches!(
            writer.submit_editor(repeatable),
            Err(Error::Invalid("electric retune choice"))
        ));
        assert_eq!(writer.generation(), before);
        assert_eq!(writer.current(), Some(&original));
        assert_eq!(writer.history(), (0, 0));
    }
    let change = setup(&writer, 1, target.clone(), pitches(&[(g1(), 2)]));
    assert!(writer.lookup(&change).unwrap().is_none());
    writer.submit(&change).unwrap();
    assert_note(&writer, &target, 66, 2, 3);

    let remove = setup(&writer, 2, standard(0), frets());
    writer.submit(&remove).unwrap();
    assert_note(&writer, &standard(0), 62, 2, 3);
    let unchanged = setup(&writer, 3, standard(0), pitches(&[]));
    assert_eq!(writer.submit(&unchanged).unwrap().effect, Effect::Unchanged);
    assert_eq!(writer.history(), (2, 0));
}

#[test]
fn electric_capo_add_change_and_remove_keep_the_nut_tuning_and_neck() {
    for highest in [22, 24] {
        let directory = TempProject::new().unwrap();
        let bare = electric(highest, 0, drop_d());
        let mut writer =
            Writer::create(directory.path(), guitar(bare.clone(), 38, stop(6, 0)), &[]).unwrap();
        let capo_two = electric(highest, 2, drop_d());
        let change = setup(&writer, 1, capo_two.clone(), frets());
        writer.submit(&change).unwrap();
        assert_note(&writer, &capo_two, 40, 6, 0);
        let capo_one = electric(highest, 1, drop_d());
        let change = setup(&writer, 2, capo_one.clone(), pitches(&[]));
        writer.submit(&change).unwrap();
        assert_note(&writer, &capo_one, 40, 6, 1);

        let remove = if highest == 24 {
            legacy(&writer, 3, bare.clone(), frets())
        } else {
            setup(&writer, 3, bare.clone(), frets())
        };
        let typed = request(&writer, 3, bare.clone(), frets());
        writer.submit_editor(typed.clone()).unwrap().unwrap();
        assert_note(&writer, &bare, 39, 6, 1);
        let recorded = writer.lookup(&remove).unwrap().unwrap();
        assert!(writer.submit_editor(typed).unwrap().is_none());
        assert_eq!(writer.submit(&remove).unwrap(), recorded);
        assert_eq!(writer.history(), (3, 0));
    }
}

#[test]
fn a_legacy_zero_capo_electric_can_upgrade_its_neck_without_changing_tuning() {
    let directory = TempProject::new().unwrap();
    let bare = electric(22, 0, drop_d());
    let mut writer = Writer::create(directory.path(), guitar(bare, 38, stop(6, 0)), &[]).unwrap();
    let target = electric(24, 0, drop_d());
    let upgrade = legacy(&writer, 1, target.clone(), frets());
    assert!(
        writer
            .submit_editor(request(&writer, 1, target.clone(), frets()))
            .unwrap()
            .is_some()
    );
    assert!(
        matches!(writer.lookup(&upgrade).unwrap().unwrap().effect, Effect::Edited(_, ids) if ids.is_empty())
    );
    assert_note(&writer, &target, 38, 6, 0);
}

#[test]
fn a_tuned_legacy_electric_keeps_its_existing_clamp_on_the_24_fret_target() {
    let directory = TempProject::new().unwrap();
    let source = electric(22, 2, Tuning::standard_guitar());
    let mut writer = Writer::create(directory.path(), guitar(source, 42, stop(6, 0)), &[]).unwrap();
    let target = electric(24, 2, drop_d());
    let change = setup(&writer, 1, target.clone(), pitches(&[]));
    assert!(
        writer
            .submit_editor(request(&writer, 1, target.clone(), pitches(&[])))
            .unwrap()
            .is_some()
    );
    assert_note(&writer, &target, 42, 6, 2);
    assert!(writer.lookup(&change).unwrap().is_some());
}

#[test]
fn fresh_setup_rejects_stale_basis_and_unsupported_source_target_pairs() {
    let directory = TempProject::new().unwrap();
    let source = electric(22, 2, Tuning::standard_guitar());
    let original = guitar(source, 42, stop(6, 0));
    let mut writer = Writer::create(directory.path(), original.clone(), &[]).unwrap();
    let standard_tuning = Tuning::standard_guitar();
    let before = writer.generation();
    let tests = [
        setup(&writer, 1, standard(2), frets()),
        setup(
            &writer,
            1,
            electric(24, 2, standard_tuning.clone()),
            frets(),
        ),
        setup(
            &writer,
            1,
            electric(24, 4, standard_tuning.clone()),
            frets(),
        ),
        setup(&writer, 1, electric(22, 2, drop_d()), frets()),
        setup(&writer, 1, electric(22, 4, drop_d()), frets()),
        legacy(&writer, 1, electric(24, 0, drop_d()), frets()),
        legacy(&writer, 1, electric(24, 0, standard_tuning), frets()),
    ];
    for rejected in tests {
        let stale = Durable {
            expected: Revision::new(1),
            ..rejected.clone()
        };
        assert!(matches!(writer.submit(&stale), Err(Error::StaleRequest)));
        assert!(matches!(
            writer.submit(&rejected),
            Err(Error::Invalid(
                "guitar setup source" | "electric retune source"
            ))
        ));
        assert!(writer.lookup(&rejected).unwrap().is_none());
        assert_eq!(writer.generation(), before);
        assert_eq!(writer.current(), Some(&original));
        assert_eq!(writer.history(), (0, 0));
    }
}

#[test]
fn keep_fingering_obeys_physical_reach_in_both_necks() {
    let generic_24 = |capo| {
        FrettedInstrument::guitar(
            Tuning::standard_guitar(),
            Fret::new(24),
            Capo::at_fret(capo),
        )
        .unwrap()
    };
    let electric_24 = |capo| electric(24, capo, Tuning::standard_guitar());
    for (base, capoed) in [
        (standard(0), standard(2)),
        (generic_24(0), generic_24(2)),
        (electric_24(0), electric_24(2)),
    ] {
        let highest = base.highest_fret().get();
        for (fret, fits) in [(highest - 2, true), (highest - 1, false)] {
            let directory = TempProject::new().unwrap();
            let initial = guitar(base.clone(), 64 + fret, stop(1, fret));
            let mut writer = Writer::create(directory.path(), initial.clone(), &[]).unwrap();
            let target = setup(&writer, 1, capoed.clone(), frets());
            let result = writer.submit(&target);
            if fits {
                assert!(matches!(result.unwrap().effect, Effect::Edited(..)));
                assert_note(&writer, &capoed, 64 + highest, 1, fret);
            } else {
                assert!(matches!(result, Err(Error::Command(_))));
                assert!(writer.lookup(&target).unwrap().is_none());
                assert_eq!(writer.current(), Some(&initial));
                assert_eq!(writer.history(), (0, 0));
            }
        }
    }
}

#[test]
fn a_full_capo_at_the_highest_fret_leaves_only_relative_fret_zero() {
    let directory = TempProject::new().unwrap();
    let initial = guitar(standard(0), 64, stop(1, 0));
    let mut writer = Writer::create(directory.path(), initial, &[]).unwrap();
    let at_top = standard(22);
    writer
        .submit(&setup(&writer, 1, at_top.clone(), frets()))
        .unwrap();
    assert_note(&writer, &at_top, 86, 1, 0);
    let next_fret = writer.request(
        op(2),
        Intent::Edit(vec![librecompose_project_io::Edit::ChangeFret {
            note: g1(),
            fingering: stop(1, 1),
            key: KeySignature::new(0).unwrap(),
        }]),
    );
    assert!(matches!(writer.submit(&next_fret), Err(Error::Command(_))));
    assert_note(&writer, &at_top, 86, 1, 0);
    assert_eq!(writer.history(), (1, 0));
}
