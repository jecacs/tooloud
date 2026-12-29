use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn raw(host: &mut Host, request: &str) -> Json {
    serde_json::from_str(&host.answer(request)).unwrap()
}

fn ok(host: &mut Host, request: Json) -> Json {
    let response = raw(host, &request.to_string());
    assert!(response.get("ok").is_some(), "{response}");
    response["ok"].clone()
}

fn done(host: &mut Host, request: Json) -> Json {
    let response = ok(host, request);
    assert_eq!(response["reply"]["result"], "done", "{response}");
    response
}

fn operation(id: u128) -> String {
    format!("{id:032x}")
}

fn window() -> Json {
    json!({"first":1,"count":4,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn window_on(page: &Json) -> Json {
    let mut request = window();
    request["staff"] = page["staff"].clone();
    request["voice"] = page["voice"].clone();
    request
}

fn open(host: &mut Host, score: &str) -> Json {
    ok(host, json!({"call":"open","score":score,"page":window()}))
}

fn read(host: &mut Host, page: &Json, view: Json) -> Json {
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":view}),
    )
}

fn submit(page: &Json, op: u128, action: Json) -> Json {
    json!({"call":"submit","page":window_on(page),"intent":{
        "session":page["score"]["session"],"expected":page["score"]["revision"],
        "operation":operation(op),"action":action
    }})
}

fn edit(page: &Json, op: u128, edits: Vec<Json>) -> Json {
    submit(page, op, json!({"do":"edit","edits":edits}))
}

fn mark(event: &Json, strength: &str) -> Json {
    json!({"do":"setTremoloBarVibrato","event":event,"vibrato":strength})
}

fn staff(page: &Json, part: usize) -> &Json {
    &page["score"]["parts"][part]["staves"][0]
}

fn cell(page: &Json, part: usize, bar: usize, voice: usize, index: usize) -> &Json {
    &staff(page, part)["bars"][bar]["voices"][voice]["cells"][index]
}

fn first_chord(page: &Json) -> &Json {
    cell(page, 1, 0, 0, 0)
}

fn tone(chord: &Json, string: u8) -> &Json {
    chord["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tone| tone["stop"]["string"] == string)
        .unwrap()
}

fn chord(host: &mut Host) -> Json {
    let duo = open(host, "guitarDuo");
    let mut view = window_on(&duo);
    view["staff"] = staff(&duo, 1)["staff"].clone();
    let page = read(host, &duo, view);
    let add = |event: &Json| json!({"do":"addFret","event":event,"stop":{"string":2,"fret":1}});
    done(
        host,
        edit(
            &page,
            1,
            vec![
                add(&first_chord(&page)["event"]),
                add(&cell(&page, 1, 0, 0, 1)["event"]),
            ],
        ),
    )["page"]
        .clone()
}

fn preview(host: &mut Host, page: &Json) -> Json {
    let mut result = ok(
        host,
        json!({"call":"preview","session":page["score"]["session"],
            "revision":page["score"]["revision"],"rate":48000}),
    );
    let revision = result.as_object_mut().unwrap().remove("revision").unwrap();
    assert_eq!(revision, page["score"]["revision"]);
    assert!(!result["holds"].as_array().unwrap().is_empty());
    result
}

#[test]
fn event_width_reaches_eligible_preview_siblings_and_preserves_their_spans() {
    let mut host = Host::default();
    let chord = chord(&mut host);
    let event = &first_chord(&chord)["event"];
    let note = &tone(first_chord(&chord), 2)["note"];
    let sibling = &tone(first_chord(&chord), 1)["note"];
    let prepared = done(
        &mut host,
        edit(
            &chord,
            2,
            vec![
                json!({"do":"setVibrato","note":note,"vibrato":"slight"}),
                json!({"do":"setPalmMute","note":sibling,"enabled":true}),
            ],
        ),
    );
    let before = &prepared["page"];
    assert_eq!(tone(first_chord(before), 2)["vibrato"], "slight");
    assert_eq!(tone(first_chord(before), 1)["palmMute"], true);
    let later = tone(cell(before, 1, 0, 0, 1), 2);
    assert_eq!(later["stop"], tone(first_chord(before), 2)["stop"]);
    assert_ne!(later["note"], *note);
    let plan = preview(&mut host, before);
    let expected_preview = |width: &str| {
        let mut expected = plan.clone();
        let holds = expected["holds"].as_array_mut().unwrap();
        let guitar = &before["score"]["parts"][1]["part"];
        let (mut doubled, mut shortened) = (false, false);
        for hold in holds {
            if hold["part"] == *guitar && hold["start"] == 0 {
                assert_eq!(hold["velocity"], 80);
                match hold["key"].as_u64().unwrap() {
                    60 => {
                        assert_eq!(hold["vibrato"], "slight");
                        assert_eq!(hold["end"], 24000);
                        doubled = true;
                    }
                    64 => {
                        assert!(hold.get("vibrato").is_none());
                        assert_eq!(hold["end"], 12000);
                        shortened = true;
                    }
                    pitch => panic!("unexpected opening pitch {pitch}"),
                }
                hold["tremoloBarVibrato"] = json!(width);
            }
        }
        assert!(doubled && shortened);
        expected
    };
    let request = edit(before, 3, vec![mark(event, "wide")]);
    let wide = done(&mut host, request.clone());
    let wide_page = &wide["page"];
    assert_eq!(wide["reply"]["change"]["kind"], "edited");
    assert_eq!(wide["reply"]["change"]["notes"], json!([]));
    assert_eq!(wide["reply"]["change"]["events"], json!([]));
    let played = preview(&mut host, wide_page);
    let expected = expected_preview("wide");
    assert_eq!(played["holds"], expected["holds"]);
    assert_eq!(played, expected);
    let noop = done(&mut host, edit(wide_page, 4, vec![mark(event, "wide")]));
    assert_eq!(noop["reply"]["change"]["kind"], "unchanged");
    assert_eq!(noop["page"], *wide_page);

    let stale = ok(&mut host, edit(before, 5, vec![mark(event, "slight")]));
    assert_eq!(stale["reply"]["result"], "stale");
    assert_eq!(stale["page"], *wide_page);
    let slight = done(&mut host, edit(wide_page, 6, vec![mark(event, "slight")]));
    let played = preview(&mut host, &slight["page"]);
    let expected = expected_preview("slight");
    assert_eq!(played["holds"], expected["holds"]);
    assert_eq!(played, expected);
    let retry = done(&mut host, request);
    assert_eq!(retry["reply"], wide["reply"]);
    assert_eq!(retry["page"], slight["page"]);
    let conflict = ok(
        &mut host,
        edit(&slight["page"], 3, vec![mark(event, "off")]),
    );
    assert_eq!(conflict["reply"]["refusal"]["reason"], "operationConflict");
    assert_eq!(conflict["page"], slight["page"]);

    let clear = done(
        &mut host,
        edit(&slight["page"], 7, vec![mark(event, "off")]),
    );
    assert_eq!(preview(&mut host, &clear["page"]), plan);
    let noop = done(&mut host, edit(&clear["page"], 8, vec![mark(event, "off")]));
    assert_eq!(noop["reply"]["change"]["kind"], "unchanged");
    assert_eq!(noop["page"], clear["page"]);
    let undo = done(&mut host, submit(&clear["page"], 9, json!({"do":"undo"})));
    let redo = done(&mut host, submit(&undo["page"], 10, json!({"do":"redo"})));

    for (response, width) in [
        (wide, Some("wide")),
        (slight, Some("slight")),
        (clear, None),
        (undo, Some("slight")),
        (redo, None),
    ] {
        let page = &response["page"];
        let mut parts = before["score"]["parts"].clone();
        if let Some(width) = width {
            parts[1]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["tremoloBarVibrato"] =
                json!(width);
        }
        assert_eq!(page["score"]["parts"], parts);
        assert_eq!(page["caret"], before["caret"]);
        assert_eq!(page["stops"], before["stops"]);
    }
}

#[test]
fn strict_event_edit_rejects_malformed_requests_before_applying_any_edit() {
    let mut host = Host::default();
    let page = chord(&mut host);
    let event = &first_chord(&page)["event"];
    let valid = mark(event, "slight");
    let mut invalid = vec![json!(["setTremoloBarVibrato", event, "slight"])];
    for field in ["do", "event", "vibrato"] {
        let mut missing = valid.clone();
        missing.as_object_mut().unwrap().remove(field);
        invalid.push(missing);
        let mut null = valid.clone();
        null[field] = Json::Null;
        invalid.push(null);
    }
    for (field, replacement) in [
        ("vibrato", json!("Wide")),
        ("vibrato", json!("none")),
        ("vibrato", json!(1)),
        ("vibrato", json!(false)),
        ("vibrato", json!(["slight"])),
        ("vibrato", json!({"slight":null})),
        ("event", json!(2)),
        ("note", json!("extra")),
    ] {
        let mut wrong = valid.clone();
        wrong[field] = replacement;
        invalid.push(wrong);
    }
    for candidate in invalid {
        let request = edit(&page, 2, vec![valid.clone(), candidate.clone()]);
        let answer = raw(&mut host, &request.to_string());
        assert_eq!(
            answer["error"]["reason"], "badCall",
            "{candidate}: {answer}"
        );
        assert_eq!(read(&mut host, &page, window_on(&page)), page);
    }

    let line = edit(&page, 2, vec![valid]).to_string();
    for (field, duplicate) in [
        (
            r#""do":"setTremoloBarVibrato""#,
            r#""do":"setVibrato","do":"setTremoloBarVibrato""#,
        ),
        (r#""event":"#, r#""event":"unknown","event":"#),
        (
            r#""vibrato":"slight""#,
            r#""vibrato":"wide","vibrato":"slight""#,
        ),
    ] {
        let invalid = line.replacen(field, duplicate, 1);
        assert_ne!(invalid, line);
        let answer = raw(&mut host, &invalid);
        assert_eq!(answer["error"]["reason"], "badCall", "{answer}");
        assert_eq!(read(&mut host, &page, window_on(&page)), page);
    }
    assert_eq!(raw(&mut host, &line)["ok"]["reply"]["result"], "done");
}

fn refused(host: &mut Host, request: Json, reason: &str) -> Json {
    let response = ok(host, request);
    assert_eq!(response["reply"]["result"], "refused", "{response}");
    assert_eq!(response["reply"]["refusal"]["reason"], reason, "{response}");
    assert_eq!(response["reply"]["refusal"]["choices"], json!([]));
    response
}

fn bar(page: &Json, number: usize) -> Json {
    json!({"measure":page["score"]["measures"][number - 1]["measure"],"number":number})
}

fn at(page: &Json, voice: u8, number: usize, onset: &str) -> Json {
    json!({"staff":page["staff"],"voice":voice,"measure":bar(page,number)["measure"],"onset":onset})
}

#[test]
fn ties_keep_the_same_string_candidate_and_refuse_either_marked_endpoint() {
    let mut host = Host::default();
    let page = chord(&mut host);
    let from = &tone(first_chord(&page), 1)["note"];
    let second = cell(&page, 1, 0, 0, 1);
    let to = &tone(second, 1)["note"];
    let unison = &tone(second, 2)["note"];
    let setup = done(
        &mut host,
        edit(
            &page,
            2,
            vec![json!({"do":"changeFret","note":unison,"stop":{"string":2,"fret":5}})],
        ),
    );
    let before = &setup["page"];
    assert_eq!(tone(cell(before, 1, 0, 0, 1), 2)["midi"], 64);
    let tie = json!({"do":"setTie","from":from,"to":to,"enabled":true});
    let wrong = json!({"do":"setTie","from":from,"to":unison,"enabled":true});
    let events = [&first_chord(before)["event"], &second["event"]];
    let mixed = refused(
        &mut host,
        edit(before, 3, vec![tie.clone(), mark(events[0], "wide")]),
        "mixedTieEdits",
    );
    assert_eq!(mixed["page"], *before);
    let mut page = before.clone();
    for (op, event) in (3..).step_by(2).zip(events) {
        let marked = done(&mut host, edit(&page, op, vec![mark(event, "wide")]));
        page = marked["page"].clone();
        assert_eq!(tone(first_chord(&page), 1)["tieCandidate"], *to);
        for (intent, reason) in [
            (tie.clone(), "tremoloBarVibratoTie"),
            (wrong.clone(), "tieUnavailable"),
        ] {
            let blocked = refused(&mut host, edit(&page, op + 1, vec![intent]), reason);
            assert_eq!(blocked["page"], page);
        }
        page = done(&mut host, edit(&page, op + 1, vec![mark(event, "off")]))["page"].clone();
    }

    let tied = done(&mut host, edit(&page, 7, vec![tie]));
    let page = &tied["page"];
    assert_eq!(tone(first_chord(page), 1)["tieTo"], *to);
    assert_eq!(tone(cell(page, 1, 0, 0, 1), 1)["tieFrom"], *from);
    for (op, event) in (8..).zip(events) {
        let blocked = refused(
            &mut host,
            edit(page, op, vec![mark(event, "slight")]),
            "tremoloBarVibratoTie",
        );
        assert_eq!(blocked["page"], *page);
        let off = done(&mut host, edit(page, op, vec![mark(event, "off")]));
        assert_eq!(off["reply"]["change"]["kind"], "unchanged");
        assert_eq!(off["page"], *page);
    }
}

#[test]
fn invalid_targets_and_last_sounding_tone_refuse_atomically() {
    let mut host = Host::default();
    for example in ["piano", "percussion"] {
        let page = open(&mut host, example);
        let event = &cell(&page, 0, 0, 0, 0)["event"];
        for value in ["slight", "off"] {
            let blocked = refused(
                &mut host,
                edit(&page, 1, vec![mark(event, value)]),
                "tremoloBarVibratoTarget",
            );
            assert_eq!(blocked["page"], page);
        }
    }
    let page = chord(&mut host);
    let event = &first_chord(&page)["event"];
    let sounding = &tone(first_chord(&page), 1)["note"];
    let other = &tone(first_chord(&page), 2)["note"];
    let dead = |note: &Json| json!({"do":"setArticulation","note":note,"articulation":"dead","enabled":true});
    let rest = done(
        &mut host,
        edit(
            &page,
            2,
            vec![
                json!({"do":"insertRest","at":at(&page,1,1,"2"),"value":{"base":"quarter","dots":0}}),
            ],
        ),
    );
    let page = &rest["page"];
    let rest = &cell(page, 1, 0, 0, 2)["event"];
    assert_eq!(cell(page, 1, 0, 0, 2)["kind"], "rest");
    for value in ["slight", "off"] {
        let blocked = refused(
            &mut host,
            edit(page, 3, vec![mark(rest, value)]),
            "tremoloBarVibratoTarget",
        );
        assert_eq!(blocked["page"], *page);
    }
    let wrong_kind = raw(
        &mut host,
        &edit(page, 3, vec![mark(sounding, "wide")]).to_string(),
    );
    assert_eq!(wrong_kind["error"]["reason"], "unknownName");
    assert_eq!(read(&mut host, page, window_on(page)), *page);

    let marked = done(
        &mut host,
        edit(page, 3, vec![dead(other), mark(event, "wide")]),
    );
    let page = &marked["page"];
    assert_eq!(tone(first_chord(page), 2)["articulation"], "dead");
    assert_eq!(first_chord(page)["tremoloBarVibrato"], "wide");
    for command in [dead(sounding), json!({"do":"deleteNote","note":sounding})] {
        let blocked = refused(
            &mut host,
            edit(page, 4, vec![command, mark(event, "off")]),
            "tremoloBarVibratoTarget",
        );
        assert_eq!(blocked["page"], *page);
    }
    let all_dead = done(
        &mut host,
        edit(page, 4, vec![mark(event, "off"), dead(sounding)]),
    );
    let page = &all_dead["page"];
    let cleared = done(&mut host, edit(page, 5, vec![mark(event, "off")]));
    assert_eq!(cleared["reply"]["change"]["kind"], "unchanged");
    assert_eq!(cleared["page"], *page);
    let blocked = refused(
        &mut host,
        edit(page, 6, vec![mark(event, "wide")]),
        "tremoloBarVibratoTarget",
    );
    assert_eq!(blocked["page"], *page);
    let removed = done(
        &mut host,
        edit(page, 6, vec![json!({"do":"deleteEvent","event":event})]),
    );
    let page = &removed["page"];
    let blocked = refused(
        &mut host,
        edit(page, 7, vec![mark(event, "wide")]),
        "unknownEvent",
    );
    assert_eq!(blocked["page"], *page);
}

fn transfer_score(host: &mut Host) -> Json {
    let page = chord(host);
    let event = &first_chord(&page)["event"];
    let note = &tone(first_chord(&page), 2)["note"];
    let prepared = done(
        host,
        edit(
            &page,
            2,
            vec![
                mark(event, "wide"),
                json!({"do":"setVibrato","note":note,"vibrato":"slight"}),
                json!({"do":"insertFret","at":at(&page,1,1,"2"),
                    "value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":0}}),
            ],
        ),
    );
    let page = &prepared["page"];
    let from = &tone(cell(page, 1, 0, 0, 1), 1)["note"];
    let to = &tone(cell(page, 1, 0, 0, 2), 1)["note"];
    done(
        host,
        edit(
            page,
            3,
            vec![json!({"do":"setTie","from":from,"to":to,"enabled":true})],
        ),
    )["page"]
        .clone()
}

fn change_source(host: &mut Host, page: &Json, op: u128) -> Json {
    let event = &first_chord(page)["event"];
    let note = &tone(first_chord(page), 2)["note"];
    let response = done(
        host,
        edit(
            page,
            op,
            vec![
                mark(event, "slight"),
                json!({"do":"setVibrato","note":note,"vibrato":"off"}),
            ],
        ),
    );
    response["page"].clone()
}

fn assert_transfer(page: &Json, source: &Json, bar: usize, voice: usize) {
    let copied = cell(page, 1, bar, voice, 0);
    assert_eq!(copied["tremoloBarVibrato"], "wide");
    assert_eq!(tone(copied, 2)["vibrato"], "slight");
    assert_ne!(copied["event"], first_chord(source)["event"]);
    let from = cell(page, 1, bar, voice, 1);
    let to = cell(page, 1, bar, voice, 2);
    for string in [1, 2] {
        let fresh = tone(copied, string);
        let mut original = tone(first_chord(source), string).clone();
        assert_ne!(fresh["note"], original["note"]);
        original["note"] = fresh["note"].clone();
        if original.get("tieCandidate").is_some() {
            original["tieCandidate"] = tone(from, string)["note"].clone();
        }
        assert_eq!(*fresh, original);
    }
    for (index, attack) in [(1, from), (2, to)] {
        assert!(attack.get("tremoloBarVibrato").is_none());
        assert_ne!(attack["event"], cell(source, 1, 0, 0, index)["event"]);
    }
    assert_eq!(tone(from, 1)["tieTo"], tone(to, 1)["note"]);
    assert_eq!(tone(to, 1)["tieFrom"], tone(from, 1)["note"]);
}

#[test]
fn beat_copy_into_another_voice_keeps_detached_values_after_confirmation_and_undo() {
    let mut host = Host::default();
    let source = transfer_score(&mut host);
    let end = |onset, index| json!({"bar":bar(&source,1),"onset":onset,"event":cell(&source,1,0,0,index)["event"]});
    let range = json!({
        "part":source["score"]["parts"][1]["part"],"staff":source["staff"],"voice":1,
        "from":end("0",0),"to":end("2",2)
    });
    let copied = done(
        &mut host,
        submit(
            &source,
            4,
            json!({"do":"beats","passage":{"command":"copy","range":range,"previous":null}}),
        ),
    );
    assert_eq!(copied["beatClipboard"]["count"], 3);
    let changed = change_source(&mut host, &copied["page"], 5);
    let added = done(
        &mut host,
        submit(
            &changed,
            6,
            json!({"do":"addVoice","staff":changed["staff"],"voice":2}),
        ),
    );
    let page = &added["page"];
    let occupied = done(
        &mut host,
        edit(
            page,
            7,
            vec![
                json!({"do":"insertRest","at":at(page,2,2,"0"),"value":{"base":"quarter","dots":0}}),
            ],
        ),
    );
    let page = &occupied["page"];
    let paste = |op, number, replace| {
        submit(
            page,
            op,
            json!({"do":"beats","passage":{
                "command":"paste","clipboard":copied["beatClipboard"]["token"],"replace":replace,
                "at":{"part":page["score"]["parts"][1]["part"],"staff":page["staff"],
                    "voice":2,"bar":bar(page,number),"onset":"0"}
            }}),
        )
    };
    let conflict = refused(&mut host, paste(8, 1, false), "beatStringConflict");
    assert_eq!(conflict["page"], *page);
    assert_eq!(conflict["beatClipboard"], copied["beatClipboard"]);
    let blocked = refused(&mut host, paste(9, 2, false), "beatReplacementRequired");
    assert_eq!(blocked["page"], *page);
    assert_eq!(blocked["beatClipboard"], copied["beatClipboard"]);
    let request = paste(10, 2, true);
    let placed = done(&mut host, request.clone());
    assert_eq!(
        placed["reply"]["change"]["events"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        placed["reply"]["change"]["notes"].as_array().unwrap().len(),
        5
    );
    assert_transfer(&placed["page"], &source, 1, 1);
    assert_eq!(first_chord(&placed["page"]), first_chord(&changed));
    let undo = done(&mut host, submit(&placed["page"], 11, json!({"do":"undo"})));
    assert_eq!(undo["page"]["score"]["parts"], page["score"]["parts"]);
    let retry = done(&mut host, request);
    assert_eq!(retry["reply"], placed["reply"]);
    assert_eq!(retry["page"]["score"], undo["page"]["score"]);
    assert_eq!(retry["beatClipboard"], copied["beatClipboard"]);
    let redo = done(&mut host, submit(&undo["page"], 12, json!({"do":"redo"})));
    assert_eq!(
        redo["page"]["score"]["parts"],
        placed["page"]["score"]["parts"]
    );
}

fn bars(page: &Json, op: u128, command: &str, number: usize) -> Json {
    let endpoint = bar(page, number);
    submit(
        page,
        op,
        json!({"do":"bars","command":command,"from":endpoint,"to":endpoint}),
    )
}

#[test]
fn whole_bar_copy_duplicate_and_cut_keep_the_mark_and_rebind_independent_ties() {
    let mut host = Host::default();
    let source = transfer_score(&mut host);
    let copy = bars(&source, 4, "copy", 1);
    let copied = done(&mut host, copy.clone());
    let duplicated = done(&mut host, bars(&copied["page"], 5, "duplicate", 1));
    assert_transfer(&duplicated["page"], &source, 1, 0);
    let changed = change_source(&mut host, &duplicated["page"], 6);
    let mut paste = bars(&changed, 7, "paste", 3);
    paste["intent"]["action"]["clipboard"] = copied["page"]["clipboard"]["token"].clone();
    let pasted = done(&mut host, paste);
    assert_transfer(&pasted["page"], &source, 2, 0);
    let cut = done(&mut host, bars(&pasted["page"], 8, "cut", 2));
    let page = &cut["page"];
    assert_eq!(page["clipboard"]["count"], 1);
    assert_eq!(cell(page, 1, 1, 0, 0)["kind"], "space");
    let replayed_copy = done(&mut host, copy);
    assert_eq!(replayed_copy["reply"], copied["reply"]);
    assert_eq!(replayed_copy["page"]["clipboard"], page["clipboard"]);
    let undo = done(&mut host, submit(page, 9, json!({"do":"undo"})));
    assert_eq!(
        undo["page"]["score"]["parts"],
        pasted["page"]["score"]["parts"]
    );
    let page = &undo["page"];
    let mut paste = bars(page, 10, "paste", 2);
    paste["intent"]["action"]["clipboard"] = page["clipboard"]["token"].clone();
    let blocked = refused(&mut host, paste.clone(), "replaceRequired");
    assert_eq!(blocked["page"]["score"], page["score"]);
    assert_eq!(blocked["page"]["clipboard"], page["clipboard"]);
    paste["intent"]["operation"] = json!(operation(11));
    paste["intent"]["action"]["replace"] = json!(true);
    let placed = done(&mut host, paste);
    assert_transfer(&placed["page"], &source, 1, 0);
    assert_ne!(
        cell(&placed["page"], 1, 1, 0, 0)["event"],
        cell(&duplicated["page"], 1, 1, 0, 0)["event"]
    );
    assert_eq!(first_chord(&placed["page"]), first_chord(&changed));
}

#[cfg(unix)]
mod saved {
    use super::*;
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn new() -> Self {
            let root =
                std::env::temp_dir().join(format!("tooloud-tremolo-bar-{}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
            Self(root)
        }

        fn host(&self, id: u8) -> Host {
            Host::preview(format!("87654321-89ab-4def-8123-456789abed{id:02x}"))
                .unwrap()
                .with_preview_library(self.0.clone())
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

    fn save(host: &mut Host, page: &Json, op: u128) -> Json {
        let saved = project(
            host,
            page,
            json!({"action":"save","operation":operation(op)}),
        );
        assert_eq!(saved["kind"], "saved");
        assert_eq!(saved["project"], json!({"id":"1","dirty":false}));
        saved["version"].clone()
    }

    #[test]
    fn saved_comparison_counts_one_event_and_restore_uses_the_reopened_names() {
        let library = Library::new();
        let mut host = library.host(1);
        let page = chord(&mut host);
        let chord = first_chord(&page);
        let event = &chord["event"];
        let note = &tone(chord, 2)["note"];
        let independent = done(
            &mut host,
            edit(
                &page,
                2,
                vec![json!({"do":"setVibrato","note":note,"vibrato":"slight"})],
            ),
        );
        let plain = save(&mut host, &independent["page"], 3);
        let page = read(
            &mut host,
            &independent["page"],
            window_on(&independent["page"]),
        );
        let request = edit(&page, 4, vec![mark(event, "slight")]);
        let marked = done(&mut host, request.clone());
        assert_eq!(done(&mut host, request.clone()), marked);
        let slight = save(&mut host, &marked["page"], 5);
        let widened = done(
            &mut host,
            edit(&marked["page"], 6, vec![mark(event, "wide")]),
        );
        let wide = save(&mut host, &widened["page"], 7);
        drop(host);

        let mut host = library.host(2);
        let launcher = open(&mut host, "guitar");
        let opened = project(&mut host, &launcher, json!({"action":"open","id":"1"}));
        assert_eq!(opened["kind"], "opened");
        let mut view = window_on(&opened["page"]);
        view["staff"] = staff(&opened["page"], 1)["staff"].clone();
        let fresh = read(&mut host, &opened["page"], view);
        assert_eq!(fresh["canUndo"], false);
        assert_eq!(fresh["canRedo"], false);
        let new_event = &first_chord(&fresh)["event"];
        let new_note = &tone(first_chord(&fresh), 2)["note"];
        assert_ne!(new_event, event);
        assert_ne!(new_note, note);
        assert_eq!(first_chord(&fresh)["tremoloBarVibrato"], "wide");
        assert_eq!(tone(first_chord(&fresh), 2)["vibrato"], "slight");
        assert!(cell(&fresh, 1, 0, 0, 1).get("tremoloBarVibrato").is_none());
        let stale_handle = edit(&fresh, 8, vec![mark(event, "off")]);
        assert_eq!(
            raw(&mut host, &stale_handle.to_string())["error"]["reason"],
            "unknownName"
        );
        assert_eq!(
            raw(&mut host, &request.to_string())["error"]["reason"],
            "closedSession"
        );
        let reused = edit(&fresh, 4, vec![mark(new_event, "off")]);
        assert_eq!(
            raw(&mut host, &reused.to_string())["error"]["reason"],
            "operationConflict"
        );
        assert_eq!(read(&mut host, &fresh, window_on(&fresh)), fresh);

        let mut durable_id = Json::Null;
        for (from, to, previous, current) in [
            (&plain, &slight, None, "slight"),
            (&slight, &wide, Some("slight"), "wide"),
        ] {
            let comparison = project(
                &mut host,
                &fresh,
                json!({"action":"compareVersions","head":wide,"before":from,"after":to}),
            );
            assert_eq!(comparison["unchanged"], false);
            assert_eq!(comparison["scoreChanged"], true);
            for other in ["timelineChanged", "mediaChanged", "songMetadataChanged"] {
                assert_eq!(comparison[other], false);
            }
            assert_eq!(
                comparison["notes"],
                json!({"added":0,"removed":0,"changed":0,"omitted":0,"sample":[]})
            );
            let events = &comparison["events"];
            for key in ["added", "removed", "omitted"] {
                assert_eq!(events[key], 0);
            }
            assert_eq!(events["changed"], 1);
            assert_eq!(events["sample"].as_array().unwrap().len(), 1);
            let row = &events["sample"][0];
            assert_eq!(row["id"].as_str().unwrap().len(), 32);
            if durable_id.is_null() {
                durable_id = row["id"].clone();
            }
            assert_eq!(row["id"], durable_id);
            assert_eq!(
                row["before"].get("tremoloBarVibrato"),
                previous.map(Json::from).as_ref()
            );
            assert_eq!(
                row["before"].as_object().unwrap().len(),
                7 + usize::from(previous.is_some())
            );
            assert_eq!(row["before"]["noteCount"], 2);
            let mut expected = row["before"].clone();
            expected["tremoloBarVibrato"] = json!(current);
            assert_eq!(row["after"], expected);
        }

        let restored = project(
            &mut host,
            &fresh,
            json!({"action":"restoreVersion","id":"1","operation":operation(8),
                "source":slight,"head":wide,"page":window_on(&fresh)}),
        );
        assert_eq!(restored["kind"], "restored");
        assert_eq!(restored["reply"]["result"], "done");
        let previous = &restored["page"];
        assert_eq!(previous["project"]["dirty"], true);
        assert_eq!(first_chord(previous)["event"], *new_event);
        assert_eq!(first_chord(previous)["tremoloBarVibrato"], "slight");
        assert_eq!(tone(first_chord(previous), 2), tone(first_chord(&fresh), 2));
        let undo = done(&mut host, submit(previous, 9, json!({"do":"undo"})));
        assert_eq!(undo["page"]["score"]["parts"], fresh["score"]["parts"]);
        assert_eq!(undo["page"]["project"]["dirty"], false);
        let redo = done(&mut host, submit(&undo["page"], 10, json!({"do":"redo"})));
        assert_eq!(redo["page"]["score"]["parts"], previous["score"]["parts"]);
        assert_eq!(redo["page"]["project"]["dirty"], true);
    }
}
