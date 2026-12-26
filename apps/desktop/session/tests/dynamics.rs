use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn answer(host: &mut Host, call: Json) -> Json {
    serde_json::from_str(&host.answer(&call.to_string())).unwrap()
}

fn ok(host: &mut Host, call: Json) -> Json {
    let result = answer(host, call);
    assert!(result.get("ok").is_some(), "{result}");
    result["ok"].clone()
}

fn done(host: &mut Host, call: Json) -> Json {
    let result = ok(host, call);
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result
}

fn window(first: usize) -> Json {
    json!({"first":first,"count":4,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host, score: &str) -> Json {
    ok(host, json!({"call":"open","score":score,"page":window(1)}))
}

fn read(host: &mut Host, page: &Json, track: usize, first: usize) -> Json {
    let mut request = window(first);
    request["staff"] = staff(page, track).clone();
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":request}),
    )
}

fn staff(page: &Json, track: usize) -> &Json {
    &page["score"]["parts"][track]["staves"][0]["staff"]
}

fn bar(page: &Json, track: usize, index: usize) -> &Json {
    &page["score"]["parts"][track]["staves"][0]["bars"][index]
}

fn submit(page: &Json, op: u128, action: Json) -> Json {
    let mut request = window(1);
    request["staff"] = page["staff"].clone();
    json!({
        "call":"submit","page":request,
        "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":format!("{op:032x}"),"action":action}
    })
}

fn edit(page: &Json, op: u128, edits: Vec<Json>) -> Json {
    submit(page, op, json!({"do":"edit","edits":edits}))
}

fn set(page: &Json, track: usize, index: usize, onset: &str, level: &str) -> Json {
    json!({"do":"setDynamic","staff":staff(page, track),"measure":bar(page, track, index)["measure"],
        "onset":onset,"level":level})
}

fn remove(page: &Json, track: usize, index: usize, onset: &str) -> Json {
    json!({"do":"removeDynamic","staff":staff(page, track),"measure":bar(page, track, index)["measure"],
        "onset":onset})
}

fn written(onset: &str, voice: Option<u8>, level: &str) -> Json {
    json!({"onset":onset,"voice":voice,"level":level})
}

fn preview(host: &mut Host, page: &Json) -> Json {
    ok(
        host,
        json!({"call":"preview","session":page["score"]["session"],
            "revision":page["score"]["revision"],"rate":48000}),
    )
}

fn duo_velocities(host: &mut Host, page: &Json, second: u64) {
    let plan = preview(host, page);
    let mut holds = plan["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| {
            assert_eq!(hold["key"], 64);
            (
                hold["start"].as_u64().unwrap(),
                hold["end"].as_u64().unwrap(),
                hold["velocity"].as_u64().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    holds.sort_unstable();
    let mut expected = [
        (0, 24_000, 80),
        (0, 24_000, second),
        (24_000, 48_000, second),
    ];
    expected.sort_unstable();
    assert_eq!(holds, expected);
}

#[test]
fn first_dynamic_changes_only_the_second_guitar_and_can_be_replaced_and_removed() {
    let mut host = Host::default();
    let duo = open(&mut host, "guitarDuo");
    let before = read(&mut host, &duo, 1, 1);
    assert!(bar(&before, 1, 0).get("dynamics").is_none());
    duo_velocities(&mut host, &before, 80);

    let marked = done(
        &mut host,
        edit(&before, 1, vec![set(&before, 1, 0, "0", "ppp")]),
    );
    assert_eq!(marked["reply"]["change"]["notes"], json!([]));
    assert_eq!(marked["reply"]["change"]["events"], json!([]));
    let quiet = &marked["page"];
    let mut expected = before["score"]["parts"].clone();
    expected[1]["staves"][0]["bars"][0]["dynamics"] = json!([written("0", None, "ppp")]);
    assert_eq!(quiet["score"]["parts"], expected);
    assert_eq!(quiet["stops"], before["stops"]);
    duo_velocities(&mut host, quiet, 16);

    let loud = done(
        &mut host,
        edit(quiet, 2, vec![set(quiet, 1, 0, "0", "fff")]),
    )["page"]
        .clone();
    assert_eq!(
        bar(&loud, 1, 0)["dynamics"],
        json!([written("0", None, "fff")])
    );
    duo_velocities(&mut host, &loud, 127);

    let cleared = done(&mut host, edit(&loud, 3, vec![remove(&loud, 1, 0, "0")]))["page"].clone();
    assert_eq!(cleared["score"]["parts"], before["score"]["parts"]);
    duo_velocities(&mut host, &cleared, 80);
    let undone = done(&mut host, submit(&cleared, 4, json!({"do":"undo"})))["page"].clone();
    assert_eq!(undone["score"]["parts"], loud["score"]["parts"]);
    duo_velocities(&mut host, &undone, 127);
    let redone = done(&mut host, submit(&undone, 5, json!({"do":"redo"})))["page"].clone();
    assert_eq!(redone["score"]["parts"], cleared["score"]["parts"]);
    duo_velocities(&mut host, &redone, 80);
}

fn refused(host: &mut Host, call: Json, page: &Json, reason: &str) {
    let result = ok(host, call);
    assert_eq!(result["reply"]["result"], "refused", "{result}");
    assert_eq!(result["reply"]["refusal"]["reason"], reason, "{result}");
    assert_eq!(result["page"], *page);
}

fn bars(page: &Json, op: u128, command: &str, index: usize) -> Json {
    let measure = &page["score"]["measures"][index];
    let endpoint = json!({"measure":measure["measure"],"number":measure["number"]});
    submit(
        page,
        op,
        json!({"do":"bars","command":command,"from":endpoint,"to":endpoint}),
    )
}

fn position(page: &Json, track: usize, index: usize, onset: &str) -> Json {
    json!({"staff":staff(page, track),"measure":bar(page, track, index)["measure"],
        "voice":1,"onset":onset})
}

#[test]
fn edit_controls_refuse_bad_requests_without_changing_music_or_redo() {
    let mut host = Host::default();
    let duo = open(&mut host, "guitarDuo");
    let before = read(&mut host, &duo, 1, 1);
    let valid = set(&before, 1, 0, "0", "mf");
    let change = done(&mut host, edit(&before, 1, vec![valid.clone()]));
    let quiet = &change["page"];
    let unchanged = done(&mut host, edit(quiet, 2, vec![valid.clone()]));
    assert_eq!(unchanged["reply"]["change"]["kind"], "unchanged");
    assert_eq!(unchanged["page"], *quiet);
    let undone = done(&mut host, submit(quiet, 3, json!({"do":"undo"})));
    let page = &undone["page"];
    assert_eq!(page["canRedo"], true);
    assert_eq!(page["score"]["parts"], before["score"]["parts"]);

    let mut malformed = vec![json!(["setDynamic", staff(page, 1), "0", "mf"])];
    for change in [&valid, &remove(page, 1, 0, "0")] {
        for (field, value) in change.as_object().unwrap() {
            let mut missing = change.clone();
            missing.as_object_mut().unwrap().remove(field);
            malformed.push(missing);
            let mut wrong_type = change.clone();
            wrong_type[field] = json!(7);
            assert_ne!(value, &wrong_type[field]);
            malformed.push(wrong_type);
        }
        let mut extra = change.clone();
        extra["voice"] = json!(1);
        malformed.push(extra);
    }
    for onset in ["0/1", "00", "2/4", "+1", "-0", "0.5", "-1/4", "1/0", " 0"] {
        malformed.push(set(page, 1, 0, onset, "mf"));
        malformed.push(remove(page, 1, 0, onset));
    }
    malformed.push(set(page, 1, 0, "0", "MF"));
    malformed.push(set(page, 1, 0, "0", "sfz"));
    let mut extra_level = remove(page, 1, 0, "0");
    extra_level["level"] = json!("mf");
    malformed.push(extra_level);
    for invalid in malformed {
        let result = answer(&mut host, edit(page, 4, vec![invalid.clone()]));
        assert_eq!(result["error"]["reason"], "badCall", "{invalid}: {result}");
    }
    let wire = edit(page, 4, vec![valid.clone()]).to_string();
    let duplicate_onset = wire.replacen(r#""onset":"0""#, r#""onset":"1","onset":"0""#, 1);
    assert_ne!(duplicate_onset, wire);
    let response: Json = serde_json::from_str(&host.answer(&duplicate_onset)).unwrap();
    assert_eq!(response["error"]["reason"], "badCall");

    for key in ["staff", "measure"] {
        let mut unknown = valid.clone();
        unknown[key] = json!("unissued");
        let result = answer(&mut host, edit(page, 4, vec![unknown]));
        assert_eq!(result["error"]["reason"], "unknownName");
    }

    let event = &bar(page, 1, 0)["voices"][0]["cells"][0]["event"];
    refused(
        &mut host,
        edit(
            page,
            4,
            vec![json!({"do":"deleteEvent","event":event}), valid.clone()],
        ),
        page,
        "mixedDynamicEdits",
    );
    for onset in ["1/2", "2", "4"] {
        refused(
            &mut host,
            edit(page, 4, vec![set(page, 1, 0, onset, "mf")]),
            page,
            "dynamicRequiresAttack",
        );
    }
    refused(
        &mut host,
        edit(page, 4, vec![remove(page, 1, 0, "0")]),
        page,
        "missingMarking",
    );

    let stale = ok(&mut host, edit(&before, 4, vec![valid]));
    assert_eq!(
        stale["reply"],
        json!({"result":"stale","current":page["score"]["revision"]})
    );
    assert_eq!(stale["page"], *page);
    assert_eq!(read(&mut host, page, 1, 1), *page);
    let redone = done(&mut host, submit(page, 4, json!({"do":"redo"})));
    assert_eq!(redone["page"]["score"]["parts"], quiet["score"]["parts"]);

    let p = &redone["page"];
    let rest =
        json!({"do":"insertRest","at":position(p, 1, 0, "2"),"value":{"base":"quarter","dots":0}});
    let rested = done(&mut host, edit(p, 5, vec![rest]));
    let p = &rested["page"];
    refused(
        &mut host,
        edit(p, 6, vec![set(p, 1, 0, "2", "p")]),
        p,
        "dynamicRequiresAttack",
    );
}

#[test]
fn clipboard_and_clear_leave_explicit_staff_marks_at_the_destination() {
    let mut host = Host::default();
    let duo = open(&mut host, "guitarDuo");
    let page = read(&mut host, &duo, 1, 1);
    let mark = edit(&page, 1, vec![set(&page, 1, 0, "0", "pp")]);
    let first = done(&mut host, mark.clone());
    let p = &first["page"];
    let repeated = done(&mut host, edit(p, 2, vec![set(p, 1, 0, "1", "pp")]));
    let p = &repeated["page"];
    assert_eq!(
        bar(p, 1, 0)["dynamics"],
        json!([written("0", None, "pp"), written("1", None, "pp")])
    );
    for first in [2, 17] {
        let later = read(&mut host, p, 1, first);
        assert!(bar(&later, 1, 0).get("dynamics").is_none());
    }

    let duplicated = done(&mut host, bars(p, 3, "duplicate", 0));
    let p = &duplicated["page"];
    assert!(bar(p, 1, 1).get("dynamics").is_none());
    assert_eq!(
        bar(p, 1, 1)["voices"][0]["cells"][0]["notes"][0]["midi"],
        64
    );
    let following = read(&mut host, p, 1, 2);
    assert_eq!(following["score"]["measures"][0]["number"], 2);
    assert!(bar(&following, 1, 0).get("dynamics").is_none());
    assert_eq!(
        bar(&following, 1, 0)["voices"][0]["cells"][0]["kind"],
        "notes"
    );
    let inset = json!({"do":"insertFret","at":position(p, 1, 1, "5/2"),
        "value":{"base":"eighth","dots":0},"stop":{"string":1,"fret":2}});
    let inserted = done(&mut host, edit(p, 4, vec![inset]));
    let p = &inserted["page"];
    let dst = done(&mut host, edit(p, 5, vec![set(p, 1, 1, "5/2", "f")]));
    let p = &dst["page"];
    let copied = done(&mut host, bars(p, 6, "copy", 0));
    let p = &copied["page"];
    let mut paste = bars(p, 7, "paste", 1);
    paste["intent"]["action"]["clipboard"] = p["clipboard"]["token"].clone();
    paste["intent"]["action"]["replace"] = json!(true);
    let pasted = done(&mut host, paste);
    let p = &pasted["page"];
    assert_eq!(bar(p, 0, 0), bar(&copied["page"], 0, 0));
    assert!(bar(p, 0, 1).get("dynamics").is_none());
    assert_eq!(bar(p, 1, 1)["dynamics"], json!([written("5/2", None, "f")]));
    assert!(
        bar(p, 1, 1)["voices"][0]["cells"]
            .as_array()
            .unwrap()
            .iter()
            .all(|cell| cell["kind"] != "notes" || cell["onset"] != "5/2")
    );

    let cleared = done(&mut host, bars(p, 8, "clear", 0));
    let p = &cleared["page"];
    assert_eq!(
        bar(p, 1, 0)["dynamics"],
        bar(&repeated["page"], 1, 0)["dynamics"]
    );
    assert_eq!(bar(p, 1, 0)["voices"][0]["cells"][0]["kind"], "space");
    let mut conflicting = mark.clone();
    conflicting["intent"]["action"]["edits"][0]["level"] = json!("p");
    refused(&mut host, conflicting, p, "operationConflict");
    let retry = done(&mut host, mark);
    assert_eq!(retry["reply"], first["reply"]);
    assert_eq!(retry["page"], *p);

    let drop_mark = edit(p, 9, vec![remove(p, 1, 0, "0")]);
    let removed = done(&mut host, drop_mark.clone());
    let p = &removed["page"];
    assert_eq!(bar(p, 1, 0)["dynamics"], json!([written("1", None, "pp")]));
    let undone = done(&mut host, submit(p, 10, json!({"do":"undo"})));
    let p = &undone["page"];
    assert_eq!(
        bar(p, 1, 0)["dynamics"],
        bar(&cleared["page"], 1, 0)["dynamics"]
    );
    let redone = done(&mut host, submit(p, 11, json!({"do":"redo"})));
    let p = &redone["page"];
    assert_eq!(p["score"]["parts"], removed["page"]["score"]["parts"]);
    let retry = done(&mut host, drop_mark);
    assert_eq!(retry["reply"], removed["reply"]);
    assert_eq!(retry["page"], *p);

    let rest =
        json!({"do":"insertRest","at":position(p, 1, 0, "1"),"value":{"base":"quarter","dots":0}});
    let rested = done(&mut host, edit(p, 12, vec![rest]));
    let p = &rested["page"];
    let removed = done(&mut host, edit(p, 13, vec![remove(p, 1, 0, "1")]));
    assert!(bar(&removed["page"], 1, 0).get("dynamics").is_none());
    let cells = &bar(&removed["page"], 1, 0)["voices"][0]["cells"];
    assert_eq!(cells, &bar(p, 1, 0)["voices"][0]["cells"]);
    assert!(
        cells
            .as_array()
            .unwrap()
            .iter()
            .any(|cell| cell["kind"] == "rest" && cell["onset"] == "1")
    );
}

#[test]
fn the_whole_chord_uses_the_dynamic_and_only_the_accented_tone_gets_the_boost() {
    let mut host = Host::default();
    let mut page = open(&mut host, "guitarDuo");
    let event = &bar(&page, 1, 0)["voices"][0]["cells"][0]["event"];
    let add = edit(
        &page,
        1,
        vec![json!({"do":"addFret","event":event,"stop":{"string":2,"fret":1}})],
    );
    page = done(&mut host, add)["page"].clone();
    let notes = bar(&page, 1, 0)["voices"][0]["cells"][0]["notes"]
        .as_array()
        .unwrap();
    let lower = notes.iter().find(|note| note["midi"] == 60).unwrap();
    let accent = edit(
        &page,
        2,
        vec![json!({"do":"setArticulation","note":lower["note"],
        "articulation":"accent","enabled":true})],
    );
    page = done(&mut host, accent)["page"].clone();

    for (index, ((level, plain), accented)) in [
        (("ppp", 16), 32),
        (("pp", 32), 48),
        (("p", 48), 64),
        (("mp", 64), 80),
        (("mf", 80), 96),
        (("f", 96), 112),
        (("ff", 112), 127),
        (("fff", 127), 127),
    ]
    .into_iter()
    .enumerate()
    {
        let call = edit(&page, index as u128 + 3, vec![set(&page, 1, 0, "0", level)]);
        page = done(&mut host, call)["page"].clone();
        assert_eq!(
            bar(&page, 1, 0)["dynamics"],
            json!([written("0", None, level)])
        );
        let plan = preview(&mut host, &page);
        let holds = plan["holds"].as_array().unwrap();
        assert_eq!(holds.len(), 4);
        let accent = holds.iter().find(|hold| hold["key"] == 60).unwrap();
        assert_eq!(accent["velocity"], accented);
        assert_eq!(accent["start"], 0);
        assert_eq!(accent["end"], 24_000);
        let next = holds.iter().find(|hold| hold["start"] == 24_000).unwrap();
        assert_eq!(next["velocity"], plain);
        assert_eq!(next["end"], 48_000);
    }
}

#[cfg(unix)]
mod managed {
    use super::*;
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    use librecompose_project_core::{
        Alteration, Dynamic, DynamicMark, Event, EventId, InstrumentAssignment, LocalOffset,
        Measure, MeasureId, MeasurePosition, Note, NoteId, NoteValue, OperationId, Part, PartId,
        Project, ProjectId, Rational, Score, SpelledPitch, Staff, StaffId, Step, TimeSignature,
        Timeline, Voice, VoiceNumber, WrittenValue,
    };
    use librecompose_project_io::{SaveStart, Writer};

    struct Library(PathBuf);

    impl Library {
        fn new(case: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("tooloud-dynamics-{}-{case}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
        }

        fn host(&self, id: u8) -> Host {
            Host::preview(format!("87654321-89ab-4def-8123-456789abda{id:02x}"))
                .unwrap()
                .with_preview_library(self.0.clone())
        }

        fn seed(&self, project: Project) {
            let slot = self.0.join("1");
            fs::DirBuilder::new().mode(0o700).create(&slot).unwrap();
            let mut writer = Writer::create(slot, project, &[]).unwrap();
            let request = writer.save_request(OperationId::new(1).unwrap()).unwrap();
            let SaveStart::Captured(ticket) = writer.begin_save(&request).unwrap() else {
                panic!("initial score save");
            };
            writer.finish_save_and_close(&ticket).unwrap();
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn project(host: &mut Host, page: &Json, mut action: Json) -> Json {
        action["call"] = json!("project");
        action["session"] = page["score"]["session"].clone();
        action["revision"] = page["score"]["revision"].clone();
        ok(host, action)
    }

    fn save(host: &mut Host, page: &Json, operation: u128) {
        let result = project(
            host,
            page,
            json!({"action":"save","operation":format!("{operation:032x}")}),
        );
        assert_eq!(result["kind"], "saved");
        assert_eq!(result["project"], json!({"id":"1","dirty":false}));
    }

    fn open_managed(host: &mut Host, scratch: &Json) -> Json {
        project(host, scratch, json!({"action":"open","id":"1"}))
    }

    #[test]
    fn managed_dynamics_survive_adoption_recovery_and_saving_a_removal() {
        let library = Library::new("durable");
        let mut host = library.host(1);
        let duo = open(&mut host, "guitarDuo");
        let page = read(&mut host, &duo, 1, 1);
        let set_ppp = edit(&page, 1, vec![set(&page, 1, 0, "0", "ppp")]);
        let quiet = done(&mut host, set_ppp.clone());
        save(&mut host, &quiet["page"], 2);
        let retry = done(&mut host, set_ppp);
        assert_eq!(retry["reply"], quiet["reply"]);
        assert_eq!(retry["page"]["project"]["dirty"], false);
        assert_eq!(retry["page"]["score"], quiet["page"]["score"]);
        drop(host);

        let mut host = library.host(2);
        let scratch = open(&mut host, "guitar");
        let opened = open_managed(&mut host, &scratch);
        assert_eq!(opened["kind"], "opened");
        let page = read(&mut host, &opened["page"], 1, 1);
        assert_eq!(
            bar(&page, 1, 0)["dynamics"],
            json!([written("0", None, "ppp")])
        );
        duo_velocities(&mut host, &page, 16);

        let set_fff = edit(&page, 3, vec![set(&page, 1, 0, "0", "fff")]);
        let loud = done(&mut host, set_fff.clone());
        assert_eq!(loud["page"]["project"]["dirty"], true);
        let p = &loud["page"];
        let event = &bar(p, 1, 0)["voices"][0]["cells"][0]["event"];
        let deleted = done(
            &mut host,
            edit(p, 4, vec![json!({"do":"deleteEvent","event":event})]),
        );
        let p = &deleted["page"];
        assert_eq!(bar(p, 1, 0)["dynamics"], json!([written("0", None, "fff")]));
        assert_eq!(bar(p, 1, 0)["voices"][0]["cells"][0]["kind"], "space");
        let retry = done(&mut host, set_fff);
        assert_eq!(retry["reply"], loud["reply"]);
        assert_eq!(retry["page"], *p);
        drop(host);

        let mut host = library.host(3);
        let scratch = open(&mut host, "guitar");
        let offer = open_managed(&mut host, &scratch);
        assert_eq!(offer["kind"], "recovery");
        let recovered = project(
            &mut host,
            &scratch,
            json!({"action":"recover","id":"1","token":offer["token"]}),
        );
        let page = read(&mut host, &recovered["page"], 1, 1);
        assert_eq!(
            bar(&page, 1, 0)["dynamics"],
            json!([written("0", None, "fff")])
        );
        assert_eq!(bar(&page, 1, 0)["voices"][0]["cells"][0]["kind"], "space");
        let remove_orphan = edit(&page, 5, vec![remove(&page, 1, 0, "0")]);
        let removed = done(&mut host, remove_orphan.clone());
        let p = &removed["page"];
        assert!(bar(p, 1, 0).get("dynamics").is_none());
        let plan = preview(&mut host, p);
        assert_eq!(plan["holds"].as_array().unwrap().len(), 2);
        assert_eq!(plan["holds"][1]["start"], 24_000);
        assert_eq!(plan["holds"][1]["velocity"], 80);
        assert_eq!(done(&mut host, remove_orphan), removed);
        save(&mut host, p, 6);
        drop(host);

        let mut host = library.host(4);
        let scratch = open(&mut host, "guitar");
        let opened = open_managed(&mut host, &scratch);
        assert_eq!(opened["kind"], "opened");
        let p = &opened["page"];
        assert!(bar(p, 1, 0).get("dynamics").is_none());
        assert_eq!(bar(p, 1, 0)["voices"][0]["cells"][0]["kind"], "space");
        assert_eq!(p["canUndo"], false);
    }

    fn at(bar: u128, numerator: i64, denominator: u64) -> MeasurePosition {
        MeasurePosition::new(
            MeasureId::new(bar).unwrap(),
            LocalOffset::new(Rational::new(numerator, denominator).unwrap()).unwrap(),
        )
    }

    fn fixture_staff(id: u128, second_voice: bool, marks: Vec<DynamicMark>) -> Staff {
        let attack = Event::new(
            EventId::new(id).unwrap(),
            at(1, 0, 1),
            WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
            Note::pitched(
                NoteId::new(id).unwrap(),
                SpelledPitch::new(Step::C, Alteration::Natural, 4).unwrap(),
            ),
        )
        .unwrap();
        let mut voices = vec![Voice::new(VoiceNumber::new(1).unwrap(), [attack]).unwrap()];
        if second_voice {
            voices.push(Voice::new(VoiceNumber::new(2).unwrap(), []).unwrap());
        }
        Staff::new(StaffId::new(id).unwrap(), voices)
            .unwrap()
            .with_dynamics(marks)
            .unwrap()
    }

    fn fixture(staves: Vec<Staff>) -> Project {
        let measures = (1..=20).map(|id| {
            Measure::with_time_signature(at(id, 0, 1).measure(), TimeSignature::new(4, 4).unwrap())
        });
        let parts = staves.into_iter().enumerate().map(|(index, staff)| {
            Part::new(
                PartId::new(index as u128 + 1).unwrap(),
                InstrumentAssignment::piano(),
                [staff],
            )
            .unwrap()
        });
        Project::new(
            ProjectId::new(1).unwrap(),
            Timeline::new(measures).unwrap(),
            Some(Score::new(parts).unwrap()),
        )
        .unwrap()
    }

    #[test]
    fn written_voice_scope_and_off_attack_marks_stay_independent() {
        let library = Library::new("voices");
        let voice = VoiceNumber::new(1).unwrap();
        let marks = vec![
            DynamicMark::staff(at(1, 0, 1), Dynamic::F),
            DynamicMark::voice(at(1, 0, 1), voice, Dynamic::P),
            DynamicMark::staff(at(1, 5, 2), Dynamic::Ff),
        ];
        library.seed(fixture(vec![
            fixture_staff(1, false, marks),
            fixture_staff(2, true, vec![DynamicMark::staff(at(1, 0, 1), Dynamic::Fff)]),
        ]));
        let mut host = library.host(1);
        let scratch = open(&mut host, "guitar");
        let opened = open_managed(&mut host, &scratch);
        let page = read(&mut host, &opened["page"], 0, 1);
        assert_eq!(
            bar(&page, 0, 0)["dynamics"],
            json!([
                written("0", None, "f"),
                written("0", Some(1), "p"),
                written("5/2", None, "ff")
            ])
        );
        assert_eq!(
            bar(&page, 1, 0)["dynamics"],
            json!([written("0", None, "fff")])
        );
        let mut velocities = preview(&mut host, &page)["holds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hold| hold["velocity"].as_u64().unwrap())
            .collect::<Vec<_>>();
        velocities.sort_unstable();
        assert_eq!(velocities, [48, 127]);

        for (track, reason) in [(0, "dynamicVoiceOverride"), (1, "dynamicSingleVoice")] {
            for change in [
                set(&page, track, 0, "0", "mp"),
                remove(&page, track, 0, "0"),
            ] {
                refused(&mut host, edit(&page, 2, vec![change]), &page, reason);
            }
        }
        let removed = done(&mut host, edit(&page, 2, vec![remove(&page, 0, 0, "5/2")]));
        assert_eq!(
            bar(&removed["page"], 0, 0)["dynamics"],
            json!([written("0", None, "f"), written("0", Some(1), "p")])
        );
        assert_eq!(bar(&removed["page"], 1, 0), bar(&page, 1, 0));
    }

    #[test]
    fn managed_staff_at_its_dynamic_limit_refuses_without_dirtying_the_project() {
        let library = Library::new("limit");
        let marks = (1..=Staff::MAX_DYNAMICS)
            .map(|index| DynamicMark::staff(at(20, index as i64, 16_384), Dynamic::Mf))
            .collect();
        library.seed(fixture(vec![fixture_staff(1, false, marks)]));
        let mut host = library.host(1);
        let scratch = open(&mut host, "guitar");
        let opened = open_managed(&mut host, &scratch);
        let page = read(&mut host, &opened["page"], 0, 1);
        assert_eq!(page["project"]["dirty"], false);
        refused(
            &mut host,
            edit(&page, 2, vec![set(&page, 0, 0, "0", "ppp")]),
            &page,
            "staffDynamicLimit",
        );
        assert_eq!(read(&mut host, &page, 0, 1), page);
    }
}
