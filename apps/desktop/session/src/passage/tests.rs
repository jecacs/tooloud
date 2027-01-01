use librecompose_project_core::{
    Command, CommandService, Event, EventRef, Fingering, Fret, LocalOffset, MeasurePosition,
    NoteInput, NoteValue, OperationId, Playability, Rational, Request, SessionId, StringNumber,
    VoiceNumber, WrittenValue,
};
use serde_json::{Value, json};

use super::*;
use crate::{ScoreChoice, scores};

const QUARTER: NoteValue = NoteValue::Quarter;

fn quarter() -> WrittenValue {
    WrittenValue::new(QUARTER, 0).unwrap()
}

fn offset(quarters: i64) -> LocalOffset {
    LocalOffset::new(Rational::new(quarters, 1).unwrap()).unwrap()
}

fn input(string: u8, fret: u8) -> NoteInput {
    NoteInput::Fret {
        fingering: Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret)),
        key: scores::no_sharps_or_flats(),
    }
}

fn service(choice: ScoreChoice) -> CommandService {
    CommandService::open(
        scores::project(choice).unwrap(),
        SessionId::new(501).unwrap(),
    )
}

fn submit(service: &mut CommandService, operation: u128, action: Action) {
    service
        .submit(Request {
            project: service.snapshot().id(),
            session: service.session(),
            expected: service.revision(),
            operation: OperationId::new(operation).unwrap(),
            action,
        })
        .unwrap();
}

fn edit(service: &mut CommandService, operation: u128, commands: Vec<Command>) {
    submit(
        service,
        operation,
        Action::Edit {
            commands,
            playability: Playability::Require,
        },
    );
}

fn slot(project: &Project, part: usize, voice: u8) -> VoiceSlot {
    VoiceSlot::new(
        project.score().unwrap().parts()[part].staves()[0].id(),
        VoiceNumber::new(voice).unwrap(),
    )
}

fn position(project: &Project, bar: usize, quarters: i64) -> MeasurePosition {
    MeasurePosition::new(
        project.timeline().measures()[bar - 1].id(),
        offset(quarters),
    )
}

fn events(project: &Project, slot: VoiceSlot) -> &[Event] {
    project.score().unwrap().voice(slot).unwrap().events()
}

fn range(
    project: &Project,
    names: &mut Names,
    voice: VoiceSlot,
    first: usize,
    last: usize,
) -> Value {
    let part = project
        .score()
        .unwrap()
        .parts()
        .iter()
        .find(|part| {
            part.staves()
                .iter()
                .any(|staff| staff.id() == voice.staff())
        })
        .unwrap();
    let events = events(project, voice);
    let mut endpoint = |index: usize| {
        let event = &events[index];
        let position = event.position();
        let bar = project
            .timeline()
            .measures()
            .iter()
            .position(|bar| bar.id() == position.measure())
            .unwrap();
        json!({
            "bar": {"measure":names.measures.name(position.measure()), "number":bar+1},
            "onset": position.offset().value().to_string(),
            "event": names.events.name(event.id()),
        })
    };
    json!({
        "from":endpoint(first), "to":endpoint(last), "part":names.parts.name(part.id()),
        "staff":names.staves.name(voice.staff()), "voice":voice.voice().get(),
    })
}

fn duo() -> (CommandService, VoiceSlot, VoiceSlot, VoiceSlot) {
    let mut service = service(ScoreChoice::GuitarDuo);
    let project = service.snapshot();
    let guitar1 = slot(project, 0, 1);
    let guitar2 = slot(project, 1, 1);
    let neighbor = slot(project, 1, 2);
    let chord = events(project, guitar2)[1].id();
    let at = |quarters| position(project, 1, quarters);
    let commands = vec![
        Command::AddVoice {
            staff: neighbor.staff(),
            voice: neighbor.voice(),
        },
        Command::AddChordTone {
            event: EventRef::Existing(chord),
            input: input(3, 2),
        },
        Command::InsertRest {
            voice: guitar2,
            position: at(2),
            value: quarter(),
        },
        Command::InsertNote {
            voice: guitar2,
            position: at(3),
            value: quarter(),
            input: input(4, 3),
        },
        Command::InsertNote {
            voice: neighbor,
            position: at(1),
            value: quarter(),
            input: input(5, 4),
        },
        Command::InsertNote {
            voice: guitar2,
            position: position(project, 2, 0),
            value: quarter(),
            input: input(2, 1),
        },
    ];
    edit(&mut service, 1, commands);
    (service, guitar1, guitar2, neighbor)
}

#[test]
fn clear_two_tone_quarter_rest_and_quarter_in_the_second_guitar() {
    let (mut service, guitar1, guitar2, neighbor) = duo();
    let before = service.snapshot().clone();
    assert_eq!(events(&before, neighbor)[0].notes().len(), 1);
    let original = events(&before, guitar2);
    assert_eq!(
        [
            original[1].notes().len(),
            original[2].notes().len(),
            original[3].notes().len()
        ],
        [2, 0, 1]
    );
    let mut names = Names::new("source".into());
    let range = range(&before, &mut names, guitar2, 1, 3);
    let intent = serde_json::from_value(json!({"command":"clear","range":range})).unwrap();
    let Ok(Plan::Change(action, None)) = plan(&before, &names, guitar2, &intent, None) else {
        panic!("clearing beats 2–4 should produce one edit");
    };
    submit(&mut service, 2, action);
    let after = service.snapshot();
    let cleared = events(after, guitar2);
    assert_eq!(cleared.len(), 5);
    for (event, onset) in cleared[1..4].iter().zip(1..=3) {
        assert!(event.notes().is_empty());
        assert_eq!(event.written_value(), quarter());
        assert_eq!(event.position(), position(after, 1, onset));
    }
    for index in [0, 2, 4] {
        assert_eq!(cleared[index], original[index]);
    }
    assert_eq!(events(after, guitar1), events(&before, guitar1));
    assert_eq!(events(after, neighbor), events(&before, neighbor));
}

fn at(project: &Project, names: &mut Names, voice: VoiceSlot, bar: usize, onset: &str) -> Value {
    let part = project
        .score()
        .unwrap()
        .parts()
        .iter()
        .find(|part| {
            part.staves()
                .iter()
                .any(|staff| staff.id() == voice.staff())
        })
        .unwrap();
    json!({
        "bar": {"measure":names.measures.name(project.timeline().measures()[bar - 1].id()), "number":bar},
        "onset":onset, "part":names.parts.name(part.id()),
        "staff":names.staves.name(voice.staff()), "voice":voice.voice().get(),
    })
}

fn request(
    project: &Project,
    names: &Names,
    voice: VoiceSlot,
    intent: Value,
    capture: Option<&Capture>,
) -> Result<Plan, Refusal> {
    plan(
        project,
        names,
        voice,
        &serde_json::from_value(intent).unwrap(),
        capture,
    )
}

fn copy(project: &Project, names: &Names, voice: VoiceSlot, range: Value) -> Capture {
    match request(
        project,
        names,
        voice,
        json!({"command":"copy","range":range,"previous":null}),
        None,
    ) {
        Ok(Plan::Copy(capture)) => capture,
        Err(error) => panic!("copy refused: {error:?}"),
        Ok(Plan::Change(..)) => panic!("copy edited"),
    }
}

fn change(result: Result<Plan, Refusal>) -> (Action, Option<Capture>) {
    match result {
        Ok(Plan::Change(action, capture)) => (action, capture),
        Ok(Plan::Copy(_)) => panic!("expected an edit"),
        Err(error) => panic!("edit refused: {error:?}"),
    }
}

fn refused(result: Result<Plan, Refusal>, reason: &str) {
    match result {
        Err(refusal) => assert_eq!(refusal.reason, reason, "{refusal:?}"),
        Ok(_) => panic!("expected {reason}"),
    }
}

fn paste(at: Value, range: Option<Value>, replace: bool) -> Value {
    let mut intent = json!({"command":"paste","at":at,"clipboard":"s:op","replace":replace});
    if let Some(range) = range {
        intent["range"] = range;
    }
    intent
}

fn technique(range: &Value, technique: &str, enabled: bool) -> Value {
    json!({"command":"technique","range":range,"technique":technique,"enabled":enabled})
}

fn contents(event: &Event) -> Vec<NoteContent> {
    event.notes().iter().map(|note| note.content()).collect()
}

#[test]
fn reverse_copy_and_cut_paste_one_transaction_preserve_other_voices() {
    let (mut service, guitar1, guitar2, neighbor) = duo();
    let before = service.snapshot().clone();
    let mut names = Names::new("source".into());
    let reversed = range(&before, &mut names, guitar2, 3, 1);
    let copied = copy(&before, &names, guitar2, reversed.clone());
    assert_eq!(copied.count(), 3);
    let target = at(&before, &mut names, guitar2, 1, "1");
    let wrong = at(&before, &mut names, guitar2, 1, "2");
    refused(
        request(
            &before,
            &names,
            guitar2,
            paste(wrong, Some(reversed.clone()), true),
            Some(&copied),
        ),
        "invalidBeatSelection",
    );
    let shorter = range(&before, &mut names, guitar2, 1, 2);
    refused(
        request(
            &before,
            &names,
            guitar2,
            paste(target.clone(), Some(shorter), true),
            Some(&copied),
        ),
        "beatDurationMismatch",
    );
    refused(
        request(
            &before,
            &names,
            guitar2,
            paste(target.clone(), Some(reversed.clone()), false),
            Some(&copied),
        ),
        "beatReplacementRequired",
    );

    let cut = json!({"command":"cut","range":reversed,"previous":"s:op"});
    let (action, capture) = change(request(&before, &names, guitar2, cut, None));
    let capture = capture.unwrap();
    assert_eq!(capture.count(), 3);
    let previous_revision = service.revision().get();
    let previous_undo = service.undo_stack().len();
    submit(&mut service, 2, action);
    assert_eq!(service.revision().get(), previous_revision + 1);
    assert_eq!(service.undo_stack().len(), previous_undo + 1);
    let cleared = service.snapshot().clone();
    let restored_range = range(&cleared, &mut names, guitar2, 1, 3);
    let (action, _) = change(request(
        &cleared,
        &names,
        guitar2,
        paste(target, Some(restored_range), true),
        Some(&capture),
    ));
    submit(&mut service, 3, action);
    assert_eq!(service.revision().get(), previous_revision + 2);
    assert_eq!(service.undo_stack().len(), previous_undo + 2);
    let after = service.snapshot().clone();
    for index in 1..=3 {
        let placed = &events(&after, guitar2)[index];
        let saved = &events(&before, guitar2)[index];
        assert_eq!(placed.written_value(), saved.written_value());
        assert_eq!(placed.position(), saved.position());
        assert_eq!(contents(placed), contents(saved));
        assert_ne!(placed.id(), saved.id());
        assert!(
            placed
                .notes()
                .iter()
                .zip(saved.notes())
                .all(|(a, b)| a.id() != b.id())
        );
    }
    for untouched in [guitar1, neighbor] {
        assert_eq!(events(&after, untouched), events(&before, untouched));
    }
    for index in [0, 4] {
        assert_eq!(
            events(&after, guitar2)[index],
            events(&before, guitar2)[index]
        );
    }
    submit(&mut service, 4, Action::Undo);
    assert_eq!(service.snapshot().score(), cleared.score());
    submit(&mut service, 5, Action::Redo);
    assert_eq!(service.snapshot().score(), after.score());
}

#[test]
fn an_isolated_written_rest_copies_and_always_requires_replacement_confirmation() {
    let (mut service, _, voice, _) = duo();
    let project = service.snapshot().clone();
    let mut names = Names::new("source".into());
    let only_rest = range(&project, &mut names, voice, 2, 2);
    refused(
        request(
            &project,
            &names,
            voice,
            json!({"command":"clear","range":only_rest}),
            None,
        ),
        "beatNoChange",
    );
    refused(
        request(
            &project,
            &names,
            voice,
            technique(&only_rest, "setPalmMute", true),
            None,
        ),
        "beatNoChange",
    );
    let captured = copy(&project, &names, voice, only_rest);
    assert_eq!(captured.count(), 1);
    let occupied = at(&project, &mut names, voice, 1, "2");
    refused(
        request(
            &project,
            &names,
            voice,
            paste(occupied, None, false),
            Some(&captured),
        ),
        "beatReplacementRequired",
    );
    let empty = at(&project, &mut names, voice, 2, "1");
    let (action, _) = change(request(
        &project,
        &names,
        voice,
        paste(empty, None, false),
        Some(&captured),
    ));
    submit(&mut service, 2, action);
    let placed = &events(service.snapshot(), voice)[5];
    assert!(placed.is_rest());
    assert_eq!(placed.position(), position(service.snapshot(), 2, 1));
    assert_ne!(placed.id(), events(&project, voice)[2].id());
}

#[test]
fn target_names_offsets_and_voice_cannot_impersonate_one_another() {
    let (service, guitar1, voice, neighbor) = duo();
    let project = service.snapshot();
    let mut names = Names::new("source".into());
    let valid = range(project, &mut names, voice, 1, 3);
    let other_guitar = range(project, &mut names, guitar1, 0, 0);
    let other_voice = range(project, &mut names, neighbor, 0, 0);
    let invalid = |range| {
        request(
            project,
            &names,
            voice,
            json!({"command":"clear","range":range}),
            None,
        )
    };
    for value in [
        "1/1",
        "+1",
        "01",
        " 1",
        "2/2",
        "-1",
        "2",
        "1844674407370955161618446744073709551616/1",
    ] {
        let mut forged = valid.clone();
        forged["from"]["onset"] = json!(value);
        refused(invalid(forged), "invalidBeatSelection");
    }
    for changed in [other_guitar["part"].clone(), json!("otherp1")] {
        let mut forged = valid.clone();
        forged["part"] = changed;
        refused(invalid(forged), "beatScopeMismatch");
    }
    let mut forged = valid.clone();
    forged["staff"] = other_guitar["staff"].clone();
    refused(invalid(forged), "beatScopeMismatch");
    for number in [0, 2, 3, 255] {
        let mut forged = valid.clone();
        forged["voice"] = json!(number);
        refused(invalid(forged), "beatScopeMismatch");
    }
    for field in [
        other_voice["from"]["event"].clone(),
        other_guitar["from"]["event"].clone(),
        valid["to"]["event"].clone(),
        json!("foreigne1"),
    ] {
        let mut forged = valid.clone();
        forged["from"]["event"] = field;
        refused(invalid(forged), "invalidBeatSelection");
    }
    let mut forged = valid.clone();
    forged["from"]["bar"]["number"] = json!(2);
    refused(invalid(forged), "invalidBeatSelection");
    let mut forged = valid;
    forged["from"]["bar"]["measure"] = json!("foreignm1");
    refused(invalid(forged), "invalidBeatSelection");
}

#[test]
fn only_closed_objects_and_exact_command_fields_deserialize() {
    let (service, _, voice, _) = duo();
    let project = service.snapshot();
    let mut names = Names::new("source".into());
    let selected = range(project, &mut names, voice, 1, 3);
    let target = at(project, &mut names, voice, 1, "1");
    let copy_intent = json!({"command":"copy","range":selected,"previous":null});
    let place_intent = paste(target.clone(), None, false);
    let copy_wire: Passage = serde_json::from_value(copy_intent.clone()).unwrap();
    assert_eq!(copy_wire.transfer(), Some(None));
    let paste_wire: Passage = serde_json::from_value(place_intent.clone()).unwrap();
    assert_eq!(paste_wire.transfer(), None);
    assert_eq!(paste_wire.paste_token(), Some("s:op"));
    let mut invalid = vec![
        json!(["copy", selected, null]),
        json!({"command":0,"range":selected,"previous":null}),
        json!({"command":"copy","range":selected}),
        json!({"command":"cut","range":selected}),
        json!({"command":"copy","range":selected,"previous":false}),
        json!({"command":"clear","range":selected,"previous":null}),
        json!({"command":"clear","range":selected,"replace":true}),
        json!({"command":"clear","range":selected,"clipboard":"s:op"}),
        json!({"command":"technique","range":selected,"technique":"dead","enabled":1}),
        json!({"command":"technique","range":selected,"technique":"unknownMark","enabled":true}),
        json!({"command":"technique","range":selected,"technique":{"dead":null},"enabled":true}),
        json!({"command":"technique","range":selected,"technique":2,"enabled":true}),
        json!({"command":"Clear","range":selected}),
    ];
    let mut bad = place_intent.clone();
    bad["range"] = Value::Null;
    invalid.push(bad);
    let mut bad = place_intent.clone();
    bad.as_object_mut().unwrap().remove("replace");
    invalid.push(bad);
    let mut bad = place_intent;
    bad["at"] = json!([target["part"], target["staff"], 1, target["bar"], "1"]);
    invalid.push(bad);
    for path in ["/range", "/range/from", "/range/from/bar"] {
        let mut bad = copy_intent.clone();
        bad.pointer_mut(path).unwrap()["extra"] = json!(true);
        invalid.push(bad);
        let mut bad = copy_intent.clone();
        *bad.pointer_mut(path).unwrap() = json!([]);
        invalid.push(bad);
    }
    for bad in invalid {
        assert!(
            serde_json::from_value::<Passage>(bad.clone()).is_err(),
            "{bad}"
        );
    }
    let duplicate =
        format!(r#"{{"command":"copy","range":{selected},"previous":null,"previous":null}}"#);
    assert!(serde_json::from_str::<Passage>(&duplicate).is_err());
}

#[test]
fn mixed_mark_toggles_fill_missing_only_and_preserve_ids_and_neighbor() {
    let (mut service, guitar1, voice, neighbor) = duo();
    let tone = events(service.snapshot(), voice)[1].notes()[0].id();
    edit(
        &mut service,
        2,
        vec![Command::SetPalmMute {
            note: tone,
            enabled: true,
        }],
    );
    let before = service.snapshot().clone();
    let mut names = Names::new("source".into());
    let selected = range(&before, &mut names, voice, 1, 3);
    for command in [
        "setLetRing",
        "dead",
        "staccato",
        "accent",
        "heavyAccent",
        "tenuto",
    ] {
        refused(
            request(
                &before,
                &names,
                voice,
                technique(&selected, command, true),
                None,
            ),
            "conflictingFrettedMarks",
        );
    }
    refused(
        request(
            &before,
            &names,
            voice,
            technique(&selected, "setPalmMute", false),
            None,
        ),
        "beatTechniqueState",
    );
    let (action, _) = change(request(
        &before,
        &names,
        voice,
        technique(&selected, "setPalmMute", true),
        None,
    ));
    assert!(matches!(&action, Action::Edit { commands, .. } if commands.len() == 2));
    submit(&mut service, 3, action);
    let marked = service.snapshot().clone();
    let after = events(&marked, voice);
    assert_eq!(after[0], events(&before, voice)[0]);
    assert_eq!(after[2], events(&before, voice)[2]);
    assert_eq!(after[4], events(&before, voice)[4]);
    for untouched in [guitar1, neighbor] {
        assert_eq!(events(&marked, untouched), events(&before, untouched));
    }
    for (old, new) in events(&before, voice).iter().zip(after) {
        assert_eq!(old.id(), new.id());
        assert_eq!(
            old.notes().iter().map(|note| note.id()).collect::<Vec<_>>(),
            new.notes().iter().map(|note| note.id()).collect::<Vec<_>>()
        );
    }
    assert!(
        notes(&after[1..4])
            .all(|note| matches!(note.content(), NoteContent::Fretted(value) if value.palm_mute()))
    );
    let (action, _) = change(request(
        &marked,
        &names,
        voice,
        technique(&selected, "setPalmMute", false),
        None,
    ));
    submit(&mut service, 4, action);
    assert!(
        notes(events(service.snapshot(), voice)).all(
            |note| matches!(note.content(), NoteContent::Fretted(value) if !value.palm_mute())
        )
    );
}

#[test]
fn three_triplets_cross_bar_sixteen_into_seventeen_without_rounding() {
    use librecompose_project_core::{NoteRef, TupletRatio};

    let (mut service, _, voice, _) = duo();
    let triplet = WrittenValue::with_tuplet(NoteValue::Eighth, 0, TupletRatio::TRIPLET).unwrap();
    let mut commands = Vec::new();
    let sixteen = position(service.snapshot(), 16, 0).measure();
    for numerator in [9, 10, 11] {
        let local = LocalOffset::new(Rational::new(numerator, 3).unwrap()).unwrap();
        commands.push(Command::InsertNote {
            voice,
            position: MeasurePosition::new(sixteen, local),
            value: triplet,
            input: input(4, 2),
        });
    }
    commands.push(Command::InsertNote {
        voice,
        position: position(service.snapshot(), 17, 0),
        value: quarter(),
        input: input(4, 2),
    });
    commands.push(Command::AddTie {
        from: NoteRef::Inserted(2),
        to: NoteRef::Inserted(3),
    });
    edit(&mut service, 2, commands);
    let before = service.snapshot().clone();
    let mut names = Names::new("source".into());
    let selected = range(&before, &mut names, voice, 5, 8);
    let captured = copy(&before, &names, voice, selected);
    let mut reordered = CommandService::open(before.clone(), SessionId::new(503).unwrap());
    let mut order: Vec<_> = before.timeline().form().collect();
    order.swap(18, 19);
    edit(&mut reordered, 1, vec![Command::ChangeForm { order }]);
    let project = reordered.snapshot();
    let destination = at(project, &mut names, voice, 19, "3");
    refused(
        request(
            project,
            &names,
            voice,
            paste(destination, None, true),
            Some(&captured),
        ),
        "beatTieFit",
    );
    let inside = at(&before, &mut names, voice, 19, "3");
    let (action, _) = change(request(
        &before,
        &names,
        voice,
        paste(inside, None, false),
        Some(&captured),
    ));
    submit(&mut service, 3, action);
    let after = service.snapshot();
    let placed = &events(after, voice)[9..];
    let expected = [(19, "3"), (19, "10/3"), (19, "11/3"), (20, "0")];
    for (event, (bar, offset)) in placed.iter().zip(expected) {
        assert_eq!(
            event.position().measure(),
            position(after, bar, 0).measure()
        );
        assert_eq!(event.position().offset().value().to_string(), offset);
        assert_eq!(
            event.written_value(),
            if bar == 19 { triplet } else { quarter() }
        );
    }
    assert_eq!(placed.len(), 4);
    let ties = after.score().unwrap().ties();
    assert_eq!(ties.len(), 2);
    assert_eq!(ties[1].from(), placed[2].notes()[0].id());
    assert_eq!(ties[1].to(), placed[3].notes()[0].id());
    let at_end = at(after, &mut names, voice, 20, "3");
    refused(
        request(
            after,
            &names,
            voice,
            paste(at_end, None, true),
            Some(&captured),
        ),
        "beatPasteFit",
    );
}

#[test]
fn tuplets_with_different_denominators_fit_at_the_same_exact_bar_positions() {
    use librecompose_project_core::TupletRatio;

    for next in [[10007, 10009, 10037], [10039, 10061, 10067]] {
        let mut service = service(ScoreChoice::Guitar);
        let project = service.snapshot();
        let voice = slot(project, 0, 1);
        let mut commands = Vec::new();
        for (bar, primes) in [[10007, 10009, 10037], next].into_iter().enumerate() {
            let mut onset = Rational::ZERO;
            let measure = position(project, bar + 1, 0).measure();
            let values = primes
                .into_iter()
                .map(|p| (p, 1))
                .chain(primes.into_iter().map(|p| (p, p - 1)))
                .map(|(p, n)| {
                    WrittenValue::with_tuplet(QUARTER, 0, TupletRatio::new(p, n).unwrap()).unwrap()
                })
                .chain([quarter()]);
            for value in values {
                commands.push(Command::InsertNote {
                    voice,
                    position: MeasurePosition::new(measure, LocalOffset::new(onset).unwrap()),
                    value,
                    input: input(1, if bar == 0 { 3 } else { 4 }),
                });
                onset = onset.checked_add(value.length().value()).unwrap();
            }
            assert_eq!(onset, Rational::new(4, 1).unwrap());
        }
        edit(&mut service, 1, commands);
        let before = service.snapshot().clone();
        let mut names = Names::new("source".into());
        let selected = range(&before, &mut names, voice, 12, 3);
        assert_eq!(selected["to"]["onset"], "301060655/1005306552331");
        let capture = copy(&before, &names, voice, selected.clone());
        assert_eq!(capture.count(), 10);
        let start = at(&before, &mut names, voice, 1, "301060655/1005306552331");
        let too_long = range(&before, &mut names, voice, 3, 13);
        refused(
            request(
                &before,
                &names,
                voice,
                paste(start.clone(), Some(too_long), true),
                Some(&capture),
            ),
            "beatDurationMismatch",
        );
        refused(
            request(
                &before,
                &names,
                voice,
                paste(start.clone(), Some(selected.clone()), false),
                Some(&capture),
            ),
            "beatReplacementRequired",
        );
        let (replacement, _) = change(request(
            &before,
            &names,
            voice,
            paste(start, Some(selected.clone()), true),
            Some(&capture),
        ));
        submit(&mut service, 2, replacement);
        let replaced = events(service.snapshot(), voice);
        let original = events(&before, voice);
        assert_eq!(&replaced[..3], &original[..3]);
        assert_eq!(replaced[13], original[13]);
        for (old, new) in original[3..=12].iter().zip(&replaced[3..=12]) {
            assert_ne!(old.id(), new.id());
            assert_eq!(old.position(), new.position());
            assert_eq!(old.written_value(), new.written_value());
            assert_eq!(contents(old), contents(new));
        }
        submit(&mut service, 3, Action::Undo);
        assert_eq!(service.snapshot().score(), before.score());
        let (cut, captured) = change(request(
            &before,
            &names,
            voice,
            json!({"command":"cut","range":selected,"previous":null}),
            None,
        ));
        assert_eq!(captured.unwrap().count(), 10);
        submit(&mut service, 4, cut);
        let silenced = events(service.snapshot(), voice);
        for (old, new) in original[3..=12].iter().zip(&silenced[3..=12]) {
            assert!(new.is_rest());
            assert_eq!(old.position(), new.position());
            assert_eq!(old.written_value(), new.written_value());
        }
        submit(&mut service, 5, Action::Undo);
        assert_eq!(service.snapshot().score(), before.score());
    }
}

#[test]
fn paste_refuses_partial_destination_and_bar_straddling_without_touching_score() {
    let (service, _, voice, _) = duo();
    let project = service.snapshot();
    let mut names = Names::new("source".into());
    let range = range(project, &mut names, voice, 1, 1);
    let captured = copy(project, &names, voice, range);
    let split = at(project, &mut names, voice, 1, "1/2");
    refused(
        request(
            project,
            &names,
            voice,
            paste(split, None, true),
            Some(&captured),
        ),
        "beatPartialOverlap",
    );
    let straddle = at(project, &mut names, voice, 2, "7/2");
    refused(
        request(
            project,
            &names,
            voice,
            paste(straddle, None, true),
            Some(&captured),
        ),
        "beatPasteFit",
    );
}

#[test]
fn copied_ties_keep_exact_chord_members_and_boundary_ties_block_discard() {
    use librecompose_project_core::NoteRef;

    let (mut service, _, voice, neighbor) = duo();
    let project = service.snapshot();
    let initial = events(project, voice);
    let preceding_tone = initial[0].notes()[0].id();
    let chord_member = initial[1].notes()[0].id();
    let other_chord_member = initial[1].notes()[1].id();
    let rest = initial[2].id();
    let commands = vec![
        Command::DeleteEvent {
            event: EventRef::Existing(rest),
        },
        Command::InsertNote {
            voice,
            position: position(project, 1, 2),
            value: quarter(),
            input: input(1, 0),
        },
        Command::AddChordTone {
            event: EventRef::Inserted(1),
            input: input(3, 2),
        },
        Command::AddTie {
            from: NoteRef::Existing(preceding_tone),
            to: NoteRef::Existing(chord_member),
        },
        Command::AddTie {
            from: NoteRef::Existing(chord_member),
            to: NoteRef::Inserted(1),
        },
        Command::AddTie {
            from: NoteRef::Existing(other_chord_member),
            to: NoteRef::Inserted(2),
        },
        Command::SetLetRing {
            note: chord_member,
            enabled: true,
        },
        Command::InsertNote {
            voice,
            position: position(project, 3, 0),
            value: quarter(),
            input: input(5, 6),
        },
        Command::InsertRest {
            voice,
            position: position(project, 3, 1),
            value: quarter(),
        },
    ];
    edit(&mut service, 2, commands);
    let project = service.snapshot().clone();
    let mut names = Names::new("source".into());
    let broken = range(&project, &mut names, voice, 1, 2);
    for command in ["copy", "cut", "clear"] {
        let mut intent = json!({"command":command,"range":broken});
        if command != "clear" {
            intent["previous"] = Value::Null;
        }
        refused(
            request(&project, &names, voice, intent, None),
            "beatTieBoundary",
        );
    }
    let tie_source = range(&project, &mut names, voice, 0, 0);
    refused(
        request(
            &project,
            &names,
            voice,
            technique(&tie_source, "dead", true),
            None,
        ),
        "deadTie",
    );
    let complete = range(&project, &mut names, voice, 0, 2);
    let capture = copy(&project, &names, voice, complete);
    let crossing = at(&project, &mut names, voice, 1, "1");
    refused(
        request(
            &project,
            &names,
            voice,
            paste(crossing, None, true),
            Some(&capture),
        ),
        "beatTieBoundary",
    );
    let occupied = at(&project, &mut names, voice, 3, "0");
    refused(
        request(
            &project,
            &names,
            voice,
            paste(occupied.clone(), None, false),
            Some(&capture),
        ),
        "beatReplacementRequired",
    );
    let (action, _) = change(request(
        &project,
        &names,
        voice,
        paste(occupied, None, true),
        Some(&capture),
    ));
    let Action::Edit { commands, .. } = &action else {
        panic!("expected checked placements");
    };
    assert!(matches!(
        &commands[..2],
        [Command::DeleteEvent { .. }, Command::DeleteEvent { .. }]
    ));
    assert!(commands.contains(&Command::AddTie {
        from: NoteRef::Placed {
            command: 3,
            tone: 1
        },
        to: NoteRef::Placed {
            command: 4,
            tone: 1
        },
    }));
    submit(&mut service, 3, action);
    let after = service.snapshot();
    let placed = &events(after, voice)[5..];
    assert_eq!(placed.len(), 3);
    for (pasted, original) in placed.iter().zip(events(&project, voice)) {
        assert_eq!(contents(pasted), contents(original));
        assert_ne!(pasted.id(), original.id());
    }
    let ties = after.score().unwrap().ties();
    assert_eq!(ties.len(), 6);
    for (from, to, tone) in [(0, 1, 0), (1, 2, 0), (1, 2, 1)] {
        assert!(ties.iter().any(|tie| {
            tie.from() == placed[from].notes()[tone].id()
                && tie.to() == placed[to].notes()[tone].id()
        }));
    }
    assert_eq!(events(after, neighbor), events(&project, neighbor));
}

fn fresh(
    assignment: librecompose_project_core::InstrumentAssignment,
    lengths: &[i64],
) -> CommandService {
    use librecompose_project_core::{
        Measure, MeasureId, OrdinaryLength, Part, PartId, ProjectId, Score, Staff, StaffId,
        Timeline, Voice,
    };

    let staff = Staff::new(
        StaffId::new(54).unwrap(),
        [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
    )
    .unwrap();
    let part = Part::new(PartId::new(42).unwrap(), assignment, [staff]).unwrap();
    let timeline = Timeline::new(lengths.iter().enumerate().map(|(index, len)| {
        let id = MeasureId::new(75 + index as u128).unwrap();
        let length = OrdinaryLength::new(Rational::new(*len, 1).unwrap()).unwrap();
        Measure::new(id, length)
    }))
    .unwrap();
    let project = Project::new(
        ProjectId::new(348).unwrap(),
        timeline,
        Some(Score::new([part]).unwrap()),
    )
    .unwrap();
    CommandService::open(project, SessionId::new(502).unwrap())
}

#[test]
fn electric_six_through_nine_string_values_transfer_to_detached_documents() {
    use librecompose_project_core::InstrumentAssignment;

    for (choice, string) in [
        (ScoreChoice::ElectricGuitar6, 6),
        (ScoreChoice::ElectricGuitar7, 7),
        (ScoreChoice::ElectricGuitar8, 8),
        (ScoreChoice::ElectricGuitar9, 9),
    ] {
        let mut source = service(choice);
        let voice = slot(source.snapshot(), 0, 1);
        let pos = position(source.snapshot(), 1, 0);
        edit(
            &mut source,
            1,
            vec![Command::InsertNote {
                voice,
                position: pos,
                value: quarter(),
                input: input(string, 24),
            }],
        );
        let project = source.snapshot();
        let setup = project.score().unwrap().parts()[0].instrument().clone();
        let fretted = setup.fretted().unwrap();
        let short = InstrumentAssignment::Fretted(
            librecompose_project_core::FrettedInstrument::new(
                fretted.tuning().clone(),
                Fret::new(22),
                fretted.capo(),
                fretted.transposition(),
            )
            .unwrap(),
        );
        let mut source_names = Names::new("source".into());
        let selection = range(project, &mut source_names, voice, 0, 0);
        let source_event = events(project, voice)[0].clone();
        let capture = copy(project, &source_names, voice, selection);
        drop(source);
        drop(source_names);

        for (setup, failure) in [(setup, None), (short, Some("beatUnplayableStop"))] {
            let mut dest = fresh(setup, &[1, 4]);
            let project = dest.snapshot();
            let voice = slot(project, 0, 1);
            let mut names = Names::new("destination".into());
            let target = at(project, &mut names, voice, 1, "0");
            let result = request(
                project,
                &names,
                voice,
                paste(target, None, false),
                Some(&capture),
            );
            if let Some(reason) = failure {
                refused(result, reason);
            } else {
                let (action, _) = change(result);
                submit(&mut dest, 1, action);
                let pasted = &events(dest.snapshot(), voice)[0];
                assert_eq!(contents(pasted), contents(&source_event));
                assert_ne!(
                    pasted.position().measure(),
                    source_event.position().measure()
                );
            }
        }
    }
}

#[test]
fn pitched_transposition_and_fretted_capo_must_match() {
    use librecompose_project_core::{Capo, InstrumentAssignment};

    let piano = service(ScoreChoice::Piano);
    let project = piano.snapshot();
    let voice = slot(project, 0, 1);
    let mut names = Names::new("source".into());
    let selected = range(project, &mut names, voice, 0, 1);
    let capture = copy(project, &names, voice, selected);
    for (assignment, compatible) in [
        (InstrumentAssignment::piano(), true),
        (InstrumentAssignment::b_flat_clarinet(), false),
        (
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            false,
        ),
    ] {
        let mut dest = fresh(assignment, &[1, 2]);
        let project = dest.snapshot();
        let voice = slot(project, 0, 1);
        let mut names = Names::new("dest".into());
        let target = at(project, &mut names, voice, 1, "0");
        let result = request(
            project,
            &names,
            voice,
            paste(target, None, false),
            Some(&capture),
        );
        if compatible {
            let (action, _) = change(result);
            submit(&mut dest, 1, action);
            assert_eq!(
                events(dest.snapshot(), voice)[1].position(),
                position(dest.snapshot(), 2, 0)
            );
        } else {
            refused(result, "beatInstrumentMismatch");
        }
    }

    let (guitar, _, voice, _) = duo();
    let project = guitar.snapshot();
    let mut names = Names::new("guitar".into());
    let selected = range(project, &mut names, voice, 1, 1);
    let capture = copy(project, &names, voice, selected);
    for instrument in [
        InstrumentAssignment::standard_guitar(Capo::at_fret(2)).unwrap(),
        InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
    ] {
        let target = fresh(instrument, &[4]);
        let project = target.snapshot();
        let voice = slot(project, 0, 1);
        let mut names = Names::new("dest".into());
        let dest = at(project, &mut names, voice, 1, "0");
        refused(
            request(
                project,
                &names,
                voice,
                paste(dest, None, false),
                Some(&capture),
            ),
            "beatInstrumentMismatch",
        );
    }
    let drums = service(ScoreChoice::Percussion);
    let project = drums.snapshot();
    let voice = slot(project, 0, 1);
    let mut names = Names::new("drums".into());
    let selected = range(project, &mut names, voice, 0, 0);
    refused(
        request(
            project,
            &names,
            voice,
            json!({"command":"copy","range":selected,"previous":null}),
            None,
        ),
        "beatUnsupportedInstrument",
    );
}

#[test]
fn cannot_skip_a_gap_or_exceed_the_sixteen_written_bar_limit() {
    let (mut service, _, voice, _) = duo();
    let project = service.snapshot();
    let gap = position(project, 2, 2);
    let far = position(project, 18, 0);
    edit(
        &mut service,
        2,
        vec![
            Command::InsertRest {
                voice,
                position: gap,
                value: quarter(),
            },
            Command::InsertRest {
                voice,
                position: far,
                value: quarter(),
            },
        ],
    );
    let project = service.snapshot();
    let mut names = Names::new("source".into());
    let broken = range(project, &mut names, voice, 4, 5);
    let too_far = range(project, &mut names, voice, 0, 6);
    for (range, reason) in [(broken, "beatRangeGap"), (too_far, "beatPassageLimit")] {
        refused(
            request(
                project,
                &names,
                voice,
                json!({"command":"clear","range":range}),
                None,
            ),
            reason,
        );
    }
}

#[test]
fn each_technique_toggles_the_complete_single_chord() {
    use librecompose_project_core::FrettedArticulation::{
        Accent, Dead, HeavyAccent, Staccato, Tenuto,
    };

    for (name, let_ring, palm_mute, articulation) in [
        ("setLetRing", true, false, None),
        ("setPalmMute", false, true, None),
        ("dead", false, false, Some(Dead)),
        ("staccato", false, false, Some(Staccato)),
        ("accent", false, false, Some(Accent)),
        ("heavyAccent", false, false, Some(HeavyAccent)),
        ("tenuto", false, false, Some(Tenuto)),
    ] {
        let (mut service, _, voice, neighbor) = duo();
        let initial = service.snapshot().clone();
        let mut names = Names::new("source".into());
        let chord = range(&initial, &mut names, voice, 1, 1);
        let (mark, _) = change(request(
            &initial,
            &names,
            voice,
            technique(&chord, name, true),
            None,
        ));
        assert!(matches!(&mark, Action::Edit { commands, .. } if commands.len() == 2));
        submit(&mut service, 2, mark);
        let marked = service.snapshot().clone();
        let before = events(&initial, voice)[1].notes();
        let after = events(&marked, voice)[1].notes();
        assert_eq!(before.len(), 2);
        assert_eq!(after.len(), 2);
        for (original, marked) in before.iter().zip(after) {
            assert_eq!(marked.id(), original.id());
            assert_eq!(marked.sounding(), original.sounding());
            assert_eq!(marked.fingering(), original.fingering());
            let NoteContent::Fretted(marked) = marked.content() else {
                panic!("expected a fretted chord");
            };
            assert_eq!(
                (marked.let_ring(), marked.palm_mute(), marked.articulation()),
                (let_ring, palm_mute, articulation),
                "{name}"
            );
        }
        assert_eq!(events(&marked, neighbor), events(&initial, neighbor));
        let (clear, _) = change(request(
            &marked,
            &names,
            voice,
            technique(&chord, name, false),
            None,
        ));
        submit(&mut service, 3, clear);
        assert_eq!(service.snapshot().score(), initial.score());
    }
}

#[test]
fn each_edit_counts_its_own_sounding_commands() {
    let mut service = service(ScoreChoice::GuitarDuo);
    let project = service.snapshot();
    let voice = slot(project, 0, 1);
    let other = slot(project, 1, 1);
    let opening = events(project, voice).len();
    let tiny = WrittenValue::new(NoteValue::ThirtySecond, 0).unwrap();
    let dense = (0..258)
        .map(|index| Command::InsertNote {
            voice,
            position: MeasurePosition::new(
                project.timeline().measures()[1 + index / 32].id(),
                LocalOffset::new(Rational::new((index % 32) as i64, 8).unwrap()).unwrap(),
            ),
            value: tiny,
            input: input(1, 3),
        })
        .collect();
    edit(&mut service, 1, dense);
    let before = service.snapshot().clone();
    let mut names = Names::new("source".into());
    let first = opening;
    for (command, limit, changed_commands) in [
        ("clear", 128, 256),
        ("cut", 128, 256),
        ("technique", 256, 256),
    ] {
        let intent = |range| match command {
            "technique" => technique(&range, "setPalmMute", true),
            "cut" => json!({"command":command,"range":range,"previous":null}),
            _ => json!({"command":command,"range":range}),
        };
        let excessive = range(&before, &mut names, voice, first + limit, first);
        refused(
            request(&before, &names, voice, intent(excessive), None),
            "beatPassageLimit",
        );
        let maximum = range(&before, &mut names, voice, first, first + limit - 1);
        let (action, capture) = change(request(&before, &names, voice, intent(maximum), None));
        assert!(
            matches!(&action, Action::Edit { commands, .. } if commands.len() == changed_commands)
        );
        assert_eq!(
            capture.as_ref().map(Capture::count),
            (command == "cut").then_some(128)
        );
        let mut applied = CommandService::open(before.clone(), SessionId::new(503).unwrap());
        submit(&mut applied, 1, action);
        let after = applied.snapshot().clone();
        let attacks = events(&after, voice);
        assert_eq!(&attacks[..first], &events(&before, voice)[..first]);
        assert_eq!(
            &attacks[first + limit..],
            &events(&before, voice)[first + limit..]
        );
        assert_eq!(events(&after, other), events(&before, other));
        for (next, was) in attacks[first..first + limit]
            .iter()
            .zip(&events(&before, voice)[first..])
        {
            assert_eq!(next.position(), was.position());
            assert_eq!(next.written_value(), was.written_value());
            if command == "technique" {
                assert_eq!(next.id(), was.id());
                assert_eq!(next.notes()[0].id(), was.notes()[0].id());
                assert!(
                    matches!(next.notes()[0].content(), NoteContent::Fretted(note) if note.palm_mute())
                );
            } else {
                assert!(next.is_rest());
            }
        }
        submit(&mut applied, 2, Action::Undo);
        assert_eq!(applied.snapshot().score(), before.score());
        submit(&mut applied, 3, Action::Redo);
        assert_eq!(applied.snapshot().score(), after.score());
    }
}

#[test]
fn command_limit_checks_both_capture_and_destination_before_replacement() {
    use librecompose_project_core::InstrumentAssignment;

    let mut service = fresh(InstrumentAssignment::piano(), &[4; 17]);
    let project = service.snapshot();
    let voice = slot(project, 0, 1);
    let tiny = WrittenValue::new(NoteValue::ThirtySecond, 0).unwrap();
    let commands = (0..257)
        .map(|index| {
            let measure = project.timeline().measures()[index / 32].id();
            let at = LocalOffset::new(Rational::new((index % 32) as i64, 8).unwrap()).unwrap();
            Command::InsertRest {
                voice,
                position: MeasurePosition::new(measure, at),
                value: tiny,
            }
        })
        .collect();
    edit(&mut service, 1, commands);
    let project = service.snapshot().clone();
    let mut names = Names::new("source".into());
    let too_many = range(&project, &mut names, voice, 0, 256);
    refused(
        request(
            &project,
            &names,
            voice,
            json!({"command":"copy","range":too_many,"previous":null}),
            None,
        ),
        "beatPassageLimit",
    );
    let maximum = range(&project, &mut names, voice, 0, 255);
    let capture = copy(&project, &names, voice, maximum);
    assert_eq!(capture.count(), 256);
    let occupied = at(&project, &mut names, voice, 9, "0");
    refused(
        request(
            &project,
            &names,
            voice,
            paste(occupied, None, false),
            Some(&capture),
        ),
        "beatPassageLimit",
    );
    let gap = at(&project, &mut names, voice, 10, "0");
    let (action, _) = change(request(
        &project,
        &names,
        voice,
        paste(gap, None, false),
        Some(&capture),
    ));
    assert!(matches!(&action, Action::Edit { commands, .. } if commands.len() == 256));
    submit(&mut service, 2, action);
    assert_eq!(events(service.snapshot(), voice).len(), 513);
}

#[test]
fn chord_and_new_identity_limits_are_checked_before_capture() {
    use librecompose_project_core::{
        Alteration, InstrumentAssignment, MeasureRef, PitchedNote, SpelledPitch, Step,
    };

    let mut service = fresh(InstrumentAssignment::piano(), &[4; 9]);
    let project = service.snapshot();
    let voice = slot(project, 0, 1);
    let tones: Vec<_> = (0..17)
        .map(|index| {
            let step = [
                Step::C,
                Step::D,
                Step::E,
                Step::F,
                Step::G,
                Step::A,
                Step::B,
            ][index % 7];
            let pitch =
                SpelledPitch::new(step, Alteration::Natural, 3 + (index / 7) as i8).unwrap();
            NoteContent::Pitched(PitchedNote::new(pitch))
        })
        .collect();
    let commands = (0..66)
        .map(|index| {
            let measure = project.timeline().measures()[index / 8].id();
            let offset = LocalOffset::new(Rational::new((index % 8) as i64, 2).unwrap()).unwrap();
            let notes = match index {
                0..60 => tones[..16].to_vec(),
                65 => tones.clone(),
                _ => Vec::new(),
            };
            Command::PlaceEvent {
                voice,
                measure: MeasureRef::Existing(measure),
                offset,
                value: WrittenValue::new(NoteValue::Eighth, 0).unwrap(),
                notes,
                tremolo_bar_vibrato: None,
                pick_stroke: None,
                beat_text: None,
            }
        })
        .collect();
    edit(&mut service, 1, commands);
    let project = service.snapshot();
    let mut names = Names::new("source".into());
    let exact = range(project, &mut names, voice, 0, 63);
    assert_eq!(copy(project, &names, voice, exact).count(), 64);
    let too_many = range(project, &mut names, voice, 0, 64);
    refused(
        request(
            project,
            &names,
            voice,
            json!({"command":"copy","range":too_many,"previous":null}),
            None,
        ),
        "beatPassageLimit",
    );
    let big_chord = range(project, &mut names, voice, 65, 65);
    refused(
        request(
            project,
            &names,
            voice,
            json!({"command":"copy","range":big_chord,"previous":null}),
            None,
        ),
        "beatChordLimit",
    );
}

#[test]
fn fretted_paste_preserves_the_neighbor_and_refuses_only_new_same_string_overlap() {
    let (mut service, guitar1, voice, neighbor) = duo();
    let source = position(service.snapshot(), 3, 0);
    let unrelated = position(service.snapshot(), 3, 2);
    let separate_part = position(service.snapshot(), 1, 0);
    let open_e = events(service.snapshot(), guitar1)[0].id();
    edit(
        &mut service,
        2,
        vec![
            Command::DeleteEvent {
                event: EventRef::Existing(open_e),
            },
            Command::InsertNote {
                voice: guitar1,
                position: separate_part,
                value: quarter(),
                input: input(5, 0),
            },
            Command::InsertNote {
                voice,
                position: source,
                value: quarter(),
                input: input(5, 2),
            },
            Command::InsertNote {
                voice,
                position: unrelated,
                value: quarter(),
                input: input(2, 1),
            },
        ],
    );
    // Keep an unrelated, existing conflict in the same part.
    submit(
        &mut service,
        3,
        Action::Edit {
            commands: vec![Command::InsertNote {
                voice: neighbor,
                position: unrelated,
                value: quarter(),
                input: input(2, 2),
            }],
            playability: Playability::Report,
        },
    );
    let before = service.snapshot().clone();
    assert!(before.diagnostics().iter().any(|entry| matches!(
        entry,
        librecompose_project_core::Diagnostic::StringConflict { .. }
    )));
    let mut names = Names::new("source".into());
    let selected = range(&before, &mut names, voice, 5, 5);
    let captured = copy(&before, &names, voice, selected);
    let overlaps = at(&before, &mut names, voice, 1, "1");
    for replace in [false, true] {
        refused(
            request(
                &before,
                &names,
                voice,
                paste(overlaps.clone(), None, replace),
                Some(&captured),
            ),
            "beatStringConflict",
        );
    }

    // Same string at the adjacent beat in the same part, and simultaneous in
    // a separate part, are both playable.
    let adjacent = at(&before, &mut names, voice, 1, "0");
    let (action, _) = change(request(
        &before,
        &names,
        voice,
        paste(adjacent, None, true),
        Some(&captured),
    ));
    submit(&mut service, 4, action);
    let after = service.snapshot();
    assert_eq!(events(after, neighbor), events(&before, neighbor));
    assert_eq!(events(after, guitar1), events(&before, guitar1));
    assert_eq!(after.diagnostics(), before.diagnostics());
}
