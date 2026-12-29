use librecompose_desktop_session::{Host, proposal::Access};
use serde_json::{Value as Json, json};

fn raw(host: &mut Host, request: &str) -> Json {
    serde_json::from_str(&host.answer(request)).unwrap()
}

fn ok(host: &mut Host, request: Json) -> Json {
    let reply = raw(host, &request.to_string());
    assert!(reply.get("ok").is_some(), "{reply}");
    reply["ok"].clone()
}

fn done(host: &mut Host, request: Json) -> Json {
    let result = ok(host, request);
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result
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
    request
}

fn open(host: &mut Host, score: &str) -> Json {
    ok(host, json!({"call":"open","score":score,"page":window()}))
}

fn read(host: &mut Host, page: &Json) -> Json {
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":window_on(page)}),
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

fn vibrato(note: &Json, strength: &str) -> Json {
    json!({"do":"setVibrato","note":note,"vibrato":strength})
}

fn bar(page: &Json, number: usize) -> Json {
    json!({"measure":page["score"]["measures"][number - 1]["measure"],"number":number})
}

fn staff(page: &Json, part: usize) -> &Json {
    &page["score"]["parts"][part]["staves"][0]
}

fn cell(page: &Json, part: usize, bar: usize, index: usize) -> &Json {
    &staff(page, part)["bars"][bar]["voices"][0]["cells"][index]
}

fn tone(page: &Json, part: usize, bar: usize, index: usize, string: u8) -> &Json {
    cell(page, part, bar, index)["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tone| tone["stop"]["string"] == string)
        .unwrap()
}

fn add_fret(event: &Json, fret: u8) -> Json {
    json!({"do":"addFret","event":event,"stop":{"string":2,"fret":fret}})
}

fn chord(host: &mut Host) -> Json {
    let duo = open(host, "guitarDuo");
    add_chord_tone(host, &duo)
}

fn add_chord_tone(host: &mut Host, duo: &Json) -> Json {
    let mut request = edit(duo, 1, vec![add_fret(&cell(duo, 1, 0, 0)["event"], 1)]);
    request["page"]["staff"] = staff(duo, 1)["staff"].clone();
    done(host, request)["page"].clone()
}

fn refused(host: &mut Host, request: Json, before: &Json, reason: &str) -> Json {
    let response = ok(host, request);
    assert_eq!(response["reply"]["result"], "refused", "{response}");
    let refusal = &response["reply"]["refusal"];
    assert_eq!(refusal["reason"], reason, "{response}");
    assert_eq!(refusal["choices"], json!([]));
    assert_eq!(response["page"], *before);
    assert_eq!(read(host, before), *before);
    refusal.clone()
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
fn written_strength_changes_only_one_tone_and_its_preview_hold() {
    let mut host = Host::default();
    let chord = chord(&mut host);
    let sibling = &tone(&chord, 1, 0, 0, 1)["note"];
    let later_event = &cell(&chord, 1, 0, 1)["event"];
    let prepared = done(
        &mut host,
        edit(
            &chord,
            2,
            vec![
                json!({"do":"setPalmMute","note":sibling,"enabled":true}),
                add_fret(later_event, 1),
            ],
        ),
    );
    let before = &prepared["page"];
    let original_plan = preview(&mut host, before);
    let target = tone(before, 1, 0, 0, 2);
    let later = tone(before, 1, 0, 1, 2);
    assert_eq!(target["stop"], json!({"string":2,"fret":1}));
    assert_eq!(target["midi"], 60);
    assert_eq!(later["stop"], target["stop"]);
    assert_ne!(later["note"], target["note"]);
    assert_eq!(tone(before, 1, 0, 0, 1)["palmMute"], true);

    let mut page = before.clone();
    for (op, strength) in [(3, "slight"), (4, "wide"), (5, "off")] {
        let changed = done(
            &mut host,
            edit(&page, op, vec![vibrato(&target["note"], strength)]),
        );
        let revision = page["score"]["revision"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            + 1;
        page = changed["page"].clone();
        assert_eq!(page["score"]["revision"], revision.to_string());
        assert_eq!(page["lastOperation"], operation(op));
        assert_eq!(changed["reply"]["change"]["kind"], "edited");
        assert_eq!(changed["reply"]["change"]["notes"], json!([]));
        assert_eq!(changed["reply"]["change"]["events"], json!([]));
        assert_eq!(page["caret"], before["caret"]);
        assert_eq!(page["stops"], before["stops"]);

        let mut parts = before["score"]["parts"].clone();
        if strength != "off" {
            let expected = parts[1]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|note| note["note"] == target["note"])
                .unwrap();
            expected["vibrato"] = json!(strength);
        }
        assert_eq!(page["score"]["parts"], parts);
        let mut expected = original_plan.clone();
        let holds = expected["holds"].as_array_mut().unwrap();
        let attack = holds
            .iter_mut()
            .find(|hold| {
                hold["part"] == before["score"]["parts"][1]["part"]
                    && hold["key"] == 60
                    && hold["start"] == 0
            })
            .unwrap();
        assert_eq!(attack["velocity"], 80);
        assert_eq!(attack["end"], 24000);
        if strength != "off" {
            attack["vibrato"] = json!(strength);
        }
        let played = preview(&mut host, &page);
        assert_eq!(played["holds"], expected["holds"]);
        assert_eq!(played, expected);
    }
    let undone = done(&mut host, submit(&page, 6, json!({"do":"undo"})));
    assert_eq!(tone(&undone["page"], 1, 0, 0, 2)["vibrato"], "wide");
}

#[test]
fn same_key_marks_own_their_attacks_and_do_not_bridge_adjacent_plain_holds() {
    let mut host = Host::default();
    let duo = open(&mut host, "guitarDuo");
    let guitar = staff(&duo, 1)["staff"].clone();
    let mut add = edit(&duo, 1, vec![add_fret(&cell(&duo, 1, 0, 0)["event"], 5)]);
    add["page"]["staff"] = guitar.clone();
    let chord = done(&mut host, add)["page"].clone();
    let voices = done(
        &mut host,
        submit(&chord, 2, json!({"do":"addVoice","staff":guitar,"voice":2})),
    );
    let place = |measure: usize, voice: u8, onset: &str, string: u8, fret: u8| {
        json!({"do":"insertFret","value":{"base":"quarter","dots":0},
            "stop":{"string":string,"fret":fret},"at":{"staff":guitar,"voice":voice,
                "measure":voices["page"]["score"]["measures"][measure]["measure"],"onset":onset}})
    };
    let written = done(
        &mut host,
        edit(
            &voices["page"],
            3,
            vec![place(0, 2, "1/2", 3, 9), place(1, 1, "0", 1, 0)],
        ),
    );
    let before = &written["page"];
    let right = &before["score"]["parts"][1]["part"];
    let left = &before["score"]["parts"][0]["part"];
    let opening = cell(before, 1, 0, 0);
    let crossing = &staff(before, 1)["bars"][0]["voices"][1]["cells"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["onset"] == "1/2")
        .unwrap()["notes"][0]["note"];
    let change = |a: &str, b: &str, bridge: &str, bar: &str| {
        vec![
            vibrato(&tone(before, 1, 0, 0, 1)["note"], a),
            vibrato(&tone(before, 1, 0, 0, 2)["note"], b),
            vibrato(crossing, bridge),
            json!({"do":"setTremoloBarVibrato","event":opening["event"],"vibrato":bar}),
        ]
    };
    let clip = |host: &mut Host, page: &Json, rate: u32, percent: u8| {
        let mut response = ok(
            host,
            json!({"call":"preview","session":page["score"]["session"],
            "revision":page["score"]["revision"],"rate":rate,"practice":{
                "startBar":1,"throughBar":1,"percent":percent,"click":"both"
            }}),
        );
        assert_eq!(
            response
                .as_object_mut()
                .unwrap()
                .remove("revision")
                .unwrap(),
            page["score"]["revision"]
        );
        response
    };
    let at = |part: &Json, start: u32, end: u32| json!({"part":part,"key":64,"velocity":80,"start":start,"end":end});
    let baseline = preview(&mut host, before);
    assert_eq!(
        baseline["holds"],
        json!([
            at(left, 0, 24_000),
            at(right, 0, 48_000),
            at(right, 96_000, 120_000)
        ])
    );

    let mut page = done(
        &mut host,
        edit(before, 4, change("off", "off", "wide", "off")),
    )["page"]
        .clone();
    let mut third_voice = at(right, 12_000, 36_000);
    third_voice["vibrato"] = json!("wide");
    assert_eq!(
        preview(&mut host, &page)["holds"],
        json!([
            at(left, 0, 24_000),
            at(right, 0, 24_000),
            third_voice,
            at(right, 24_000, 48_000),
            at(right, 96_000, 120_000)
        ])
    );

    for (operation, a, b, bridge, bar) in [
        (5, "slight", "wide", "wide", "wide"),
        (6, "wide", "slight", "slight", "slight"),
    ] {
        page = done(&mut host, edit(&page, operation, change(a, b, bridge, bar)))["page"].clone();
        for (rate, speed, [half, beat, cross_end, second_end, seam, last_end]) in [
            (
                48_000,
                50,
                [24_000, 48_000, 72_000, 96_000, 192_000, 240_000],
            ),
            (
                44_100,
                70,
                [15_750, 31_500, 47_250, 63_000, 126_000, 157_500],
            ),
            (
                48_000,
                70,
                [17_143, 34_286, 51_429, 68_571, 137_143, 171_429],
            ),
        ] {
            let played = clip(&mut host, &page, rate, speed);
            let mut first = at(right, 0, beat);
            first["vibrato"] = json!(a);
            first["tremoloBarVibrato"] = json!(bar);
            let mut second = at(right, 0, beat);
            second["vibrato"] = json!(b);
            second["tremoloBarVibrato"] = json!(bar);
            let mut overlap = at(right, half, cross_end);
            overlap["vibrato"] = json!(bridge);
            assert_eq!(
                played["holds"],
                json!([
                    at(left, 0, beat),
                    first,
                    second,
                    overlap,
                    at(right, beat, second_end),
                    at(right, seam, last_end)
                ])
            );
            assert_eq!(played["practice"]["peak"], 4);
            let practice = &played["practice"];
            if (rate, speed) == (48_000, 70) {
                assert_eq!(practice["mode"], "fractional");
                let phase = &practice["phase"];
                assert_eq!(phase["whole"], 137_142);
                assert_eq!(phase["increment"], 6);
                assert_eq!(phase["denominator"], 7);
                assert_eq!(phase["bars"], json!([3, 2]));
                assert_eq!(
                    phase["holds"],
                    json!([[3, 1], [3, 1], [3, 1], [2, 0], [1, 6], [2, 0]])
                );
            } else {
                assert_eq!(practice["mode"], "integral");
                assert!(practice.get("phase").is_none());
            }
        }
    }

    page = done(
        &mut host,
        edit(&page, 7, change("off", "off", "off", "off")),
    )["page"]
        .clone();
    assert_eq!(preview(&mut host, &page), baseline);
}

#[test]
fn request_requires_one_named_string_for_each_exact_field() {
    let mut host = Host::default();
    let before = chord(&mut host);
    let note = &tone(&before, 1, 0, 0, 2)["note"];
    let valid = vibrato(note, "slight");
    let mut invalid = vec![json!(["setVibrato", note, "slight"])];
    for field in ["do", "note", "vibrato"] {
        let mut missing = valid.clone();
        missing.as_object_mut().unwrap().remove(field);
        invalid.push(missing);
        let mut null = valid.clone();
        null[field] = Json::Null;
        invalid.push(null);
    }
    for (field, replacement) in [
        ("vibrato", json!("Slight")),
        ("vibrato", json!("none")),
        ("vibrato", json!(1)),
        ("vibrato", json!(["slight"])),
        ("vibrato", json!({"slight":null})),
        ("do", json!(0)),
        ("do", json!(["setVibrato"])),
        ("do", json!({"setVibrato":null})),
        ("note", json!(2)),
        ("enabled", json!(true)),
    ] {
        let mut wrong = valid.clone();
        wrong[field] = replacement;
        invalid.push(wrong);
    }
    for candidate in invalid {
        let request = edit(&before, 2, vec![valid.clone(), candidate.clone()]);
        let answer = raw(&mut host, &request.to_string());
        assert_eq!(
            answer["error"]["reason"], "badCall",
            "{candidate}: {answer}"
        );
        assert_eq!(read(&mut host, &before), before);
    }

    let request = edit(&before, 2, vec![valid]);
    let line = request.to_string();
    for (field, duplicate) in [
        (
            r#""do":"setVibrato""#,
            r#""do":"setLetRing","do":"setVibrato""#,
        ),
        (r#""note":"#, r#""note":"unknown","note":"#),
        (
            r#""vibrato":"slight""#,
            r#""vibrato":"wide","vibrato":"slight""#,
        ),
    ] {
        let invalid = line.replacen(field, duplicate, 1);
        assert_ne!(invalid, line);
        let answer = raw(&mut host, &invalid);
        assert_eq!(answer["error"]["reason"], "badCall", "{answer}");
        assert!(
            answer["error"]["message"]
                .as_str()
                .unwrap()
                .contains("duplicate field")
        );
        assert_eq!(read(&mut host, &before), before);
    }
    let changed = done(&mut host, request);
    assert_eq!(tone(&changed["page"], 1, 0, 0, 2)["vibrato"], "slight");
}

#[test]
fn operation_replay_stale_revision_and_no_op_preserve_current_page_and_redo() {
    let mut host = Host::default();
    let before = chord(&mut host);
    let note = &tone(&before, 1, 0, 0, 2)["note"];
    let sibling = &tone(&before, 1, 0, 0, 1)["note"];
    let request = edit(&before, 2, vec![vibrato(note, "slight")]);
    let marked = done(&mut host, request.clone());
    let unchanged = done(
        &mut host,
        edit(&marked["page"], 3, vec![vibrato(note, "slight")]),
    );
    assert_eq!(unchanged["reply"]["change"]["kind"], "unchanged");
    assert_eq!(unchanged["page"], marked["page"]);

    let undone = done(&mut host, submit(&marked["page"], 4, json!({"do":"undo"})));
    let page = &undone["page"];
    assert_eq!(page["score"]["parts"], before["score"]["parts"]);
    assert_eq!(page["canRedo"], true);
    let retry = done(&mut host, request);
    assert_eq!(retry["reply"], marked["reply"]);
    assert_eq!(retry["page"], *page);
    for changed in [
        vibrato(note, "wide"),
        vibrato(note, "off"),
        vibrato(sibling, "slight"),
    ] {
        refused(
            &mut host,
            edit(&before, 2, vec![changed]),
            page,
            "operationConflict",
        );
    }
    let unchanged = done(&mut host, edit(page, 5, vec![vibrato(note, "off")]));
    assert_eq!(unchanged["reply"]["change"]["kind"], "unchanged");
    assert_eq!(unchanged["page"], *page);
    let stale = ok(&mut host, edit(&before, 6, vec![vibrato(note, "wide")]));
    assert_eq!(
        stale["reply"],
        json!({"result":"stale","current":page["score"]["revision"]})
    );
    assert_eq!(stale["page"], *page);
    let redone = done(&mut host, submit(page, 6, json!({"do":"redo"})));
    assert_eq!(
        redone["page"]["score"]["parts"],
        marked["page"]["score"]["parts"]
    );
}

#[test]
fn conflicting_techniques_require_a_clear_first_and_a_refusal_is_atomic() {
    let mut host = Host::default();
    for kind in ["setLetRing", "setPalmMute", "setArticulation"] {
        let mut page = chord(&mut host);
        let note = tone(&page, 1, 0, 0, 2)["note"].clone();
        let sibling = tone(&page, 1, 0, 0, 1)["note"].clone();
        let set = vibrato(&note, "wide");
        let clear = vibrato(&note, "off");
        let mut mark = json!({"do":kind,"note":note,"enabled":true});
        if kind == "setArticulation" {
            mark["articulation"] = json!("accent");
        }
        page = done(&mut host, edit(&page, 2, vec![mark.clone()]))["page"].clone();
        let mut clear_mark = mark.clone();
        clear_mark["enabled"] = json!(false);
        refused(
            &mut host,
            edit(
                &page,
                3,
                vec![vibrato(&sibling, "slight"), set.clone(), clear_mark.clone()],
            ),
            &page,
            "conflictingFrettedMarks",
        );
        page = done(&mut host, edit(&page, 3, vec![clear_mark, set.clone()]))["page"].clone();
        assert_eq!(tone(&page, 1, 0, 0, 2)["vibrato"], "wide");
        refused(
            &mut host,
            edit(&page, 4, vec![mark.clone(), clear.clone()]),
            &page,
            "conflictingFrettedMarks",
        );
        page = done(&mut host, edit(&page, 4, vec![clear, mark]))["page"].clone();
        assert!(tone(&page, 1, 0, 0, 2).get("vibrato").is_none());
    }
}

#[test]
fn ties_refuse_vibrato_at_both_ends_and_keep_the_same_string_target() {
    let mut host = Host::default();
    let chord = chord(&mut host);
    let result = done(
        &mut host,
        edit(
            &chord,
            2,
            vec![add_fret(&cell(&chord, 1, 0, 1)["event"], 5)],
        ),
    );
    let before = &result["page"];
    let first = &tone(before, 1, 0, 0, 1)["note"];
    let next = &tone(before, 1, 0, 1, 1)["note"];
    let unison = tone(before, 1, 0, 1, 2);
    assert_eq!(unison["midi"], tone(before, 1, 0, 1, 1)["midi"]);
    let tie = json!({"do":"setTie","from":first,"to":next,"enabled":true});
    refused(
        &mut host,
        edit(before, 3, vec![tie.clone(), vibrato(first, "wide")]),
        before,
        "mixedTieEdits",
    );

    let mut page = before.clone();
    for (op, target) in [(3, first), (5, next)] {
        page = done(&mut host, edit(&page, op, vec![vibrato(target, "wide")]))["page"].clone();
        assert_eq!(tone(&page, 1, 0, 0, 1)["tieCandidate"], *next);
        let refusal = refused(
            &mut host,
            edit(&page, op + 1, vec![tie.clone()]),
            &page,
            "vibratoTie",
        );
        assert!(
            refusal["message"]
                .as_str()
                .unwrap()
                .contains("Clear vibrato")
        );
        let wrong = json!({"do":"setTie","from":first,"to":unison["note"],"enabled":true});
        refused(
            &mut host,
            edit(&page, op + 1, vec![wrong]),
            &page,
            "tieUnavailable",
        );
        page = done(&mut host, edit(&page, op + 1, vec![vibrato(target, "off")]))["page"].clone();
    }
    let tied = done(&mut host, edit(&page, 7, vec![tie]));
    let page = &tied["page"];
    assert_eq!(tone(page, 1, 0, 0, 1)["tieTo"], *next);
    assert_eq!(tone(page, 1, 0, 1, 1)["tieFrom"], *first);
    for target in [first, next] {
        let refusal = refused(
            &mut host,
            edit(page, 8, vec![vibrato(target, "slight")]),
            page,
            "vibratoTie",
        );
        assert!(
            refusal["message"]
                .as_str()
                .unwrap()
                .contains("Remove the tie")
        );
    }
    let other = done(
        &mut host,
        edit(page, 8, vec![vibrato(&unison["note"], "slight")]),
    );
    assert_eq!(tone(&other["page"], 1, 0, 0, 1)["tieTo"], *next);
    assert_eq!(tone(&other["page"], 1, 0, 1, 2)["vibrato"], "slight");
}

#[test]
fn rejects_ineligible_names_nonfretted_targets_and_overlapping_batches() {
    let mut host = Host::default();
    for score in ["piano", "percussion"] {
        let page = open(&mut host, score);
        let note = &cell(&page, 0, 0, 0)["notes"][0]["note"];
        assert!(note.is_string());
        for strength in ["slight", "off"] {
            refused(
                &mut host,
                edit(&page, 1, vec![vibrato(note, strength)]),
                &page,
                "wrongInstrument",
            );
        }
    }

    let before = chord(&mut host);
    let event = &cell(&before, 1, 0, 0)["event"];
    let result = raw(
        &mut host,
        &edit(&before, 2, vec![vibrato(event, "slight")]).to_string(),
    );
    assert_eq!(result["error"]["reason"], "unknownName");
    assert_eq!(read(&mut host, &before), before);
    let note = &tone(&before, 1, 0, 0, 2)["note"];
    let sibling = &tone(&before, 1, 0, 0, 1)["note"];
    refused(
        &mut host,
        edit(
            &before,
            2,
            vec![
                vibrato(note, "slight"),
                json!({"do":"changeDuration","event":event,"value":{"base":"half","dots":0}}),
            ],
        ),
        &before,
        "overlap",
    );
    let deleted = done(
        &mut host,
        edit(&before, 2, vec![json!({"do":"deleteNote","note":note})]),
    );
    let page = &deleted["page"];
    refused(
        &mut host,
        edit(
            page,
            3,
            vec![vibrato(sibling, "wide"), vibrato(note, "slight")],
        ),
        page,
        "unknownNote",
    );
}

#[test]
fn passage_and_bar_copies_keep_independent_marks_and_refuse_bulk_conflicts() {
    let mut host = Host::default();
    let before = chord(&mut host);
    let note = &tone(&before, 1, 0, 0, 2)["note"];
    let sibling = &tone(&before, 1, 0, 0, 1)["note"];
    let marked = done(
        &mut host,
        edit(
            &before,
            2,
            vec![vibrato(note, "slight"), vibrato(sibling, "wide")],
        ),
    );
    let marked = &marked["page"];
    let endpoint = json!({"bar":bar(marked,1),"onset":"0","event":cell(marked,1,0,0)["event"]});
    let part = &marked["score"]["parts"][1]["part"];
    let range =
        json!({"part":part,"staff":marked["staff"],"voice":1,"from":endpoint,"to":endpoint});
    refused(
        &mut host,
        submit(
            marked,
            3,
            json!({"do":"beats","passage":{
                "command":"technique","range":range,"technique":"setPalmMute","enabled":true
            }}),
        ),
        marked,
        "conflictingFrettedMarks",
    );
    let copied = done(
        &mut host,
        submit(
            marked,
            3,
            json!({"do":"beats","passage":{"command":"copy","range":range,"previous":null}}),
        ),
    );
    let page = &copied["page"];
    let token = copied["beatClipboard"]["token"].as_str().unwrap();
    assert_eq!(copied["beatClipboard"]["count"], 1);
    let pasted = done(
        &mut host,
        submit(
            page,
            4,
            json!({"do":"beats","passage":{
                "command":"paste","at":{"part":part,"staff":page["staff"],"voice":1,"bar":bar(page,2),"onset":"0"},
                "clipboard":token,"replace":false
            }}),
        ),
    );
    let page = &pasted["page"];
    let duplicated = done(
        &mut host,
        submit(
            page,
            5,
            json!({"do":"bars","command":"duplicate","from":bar(page,1),"to":bar(page,1)}),
        ),
    );
    let page = &duplicated["page"];
    let mut names = std::collections::BTreeSet::new();
    for bar in 0..3 {
        for (string, strength) in [(1, "wide"), (2, "slight")] {
            let copy = tone(page, 1, bar, 0, string);
            assert!(names.insert(copy["note"].as_str().unwrap()));
            assert_eq!(copy["vibrato"], strength);
            assert_eq!(copy["stop"], tone(marked, 1, 0, 0, string)["stop"]);
        }
    }
    let copy = &tone(page, 1, 2, 0, 2)["note"];
    let cleared = done(&mut host, edit(page, 6, vec![vibrato(copy, "off")]));
    let page = &cleared["page"];
    assert_eq!(tone(page, 1, 0, 0, 2)["vibrato"], "slight");
    assert_eq!(tone(page, 1, 1, 0, 2)["vibrato"], "slight");
    assert_eq!(tone(page, 1, 2, 0, 1)["vibrato"], "wide");
    assert!(tone(page, 1, 2, 0, 2).get("vibrato").is_none());
    let deleted = done(
        &mut host,
        edit(
            page,
            7,
            vec![json!({"do":"deleteNote","note":tone(page,1,2,0,1)["note"]})],
        ),
    );
    assert_eq!(tone(&deleted["page"], 1, 2, 0, 2), tone(page, 1, 2, 0, 2));
}

#[test]
fn an_existing_reviewed_refret_keeps_the_mark_through_approval_and_undo() {
    let mut host = Host::default();
    let duo = ok(
        &mut host,
        json!({"call":"open","score":"guitarDuo","page":window(),"documentOperation":operation(90)}),
    );
    let before = add_chord_tone(&mut host, &duo);
    let note = &tone(&before, 1, 0, 0, 2)["note"];
    let marked = done(&mut host, edit(&before, 2, vec![vibrato(note, "wide")]));
    let page = &marked["page"];
    let session = page["score"]["session"].as_str().unwrap();
    let revision = page["score"]["revision"].as_str().unwrap().parse().unwrap();
    let name = note.as_str().unwrap();
    let permit = host
        .grant_refret(session, revision, name, Access::ReadAndPropose)
        .unwrap();
    let candidate = host
        .refret_caller(&permit)
        .unwrap()
        .propose(3, revision, name, 3)
        .unwrap();
    let review = host.review_refret(&candidate).unwrap();
    assert_eq!((review.before().fret, review.after().fret), (1, 3));
    assert_eq!(read(&mut host, page), *page);
    host.approve_refret(&candidate, &review, 4, revision)
        .unwrap();
    let applied = read(&mut host, page);
    let target = tone(&applied, 1, 0, 0, 2);
    assert_eq!(target["note"], *note);
    assert_eq!(target["stop"], json!({"string":2,"fret":3}));
    assert_eq!(target["vibrato"], "wide");
    assert_eq!(tone(&applied, 1, 0, 0, 1), tone(page, 1, 0, 0, 1));
    let undone = done(&mut host, submit(&applied, 5, json!({"do":"undo"})));
    assert_eq!(undone["page"]["score"]["parts"], page["score"]["parts"]);
}

#[cfg(unix)]
mod managed {
    use super::*;
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("tooloud-vibrato-{}", std::process::id()));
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
    fn compares_saved_strengths_and_restores_with_history_and_fresh_recovery() {
        let library = Library::new();
        let mut host = library.host(1);
        let chord = chord(&mut host);
        let note = &tone(&chord, 1, 0, 0, 2)["note"];
        let request = edit(&chord, 2, vec![vibrato(note, "slight")]);
        let slight = done(&mut host, request.clone());
        let first = save(&mut host, &slight["page"], 3);
        let adopted = read(&mut host, &slight["page"]);
        assert_eq!(adopted["project"], json!({"id":"1","dirty":false}));
        assert_eq!(adopted["canUndo"], true);
        let retry = done(&mut host, request);
        assert_eq!(retry["reply"], slight["reply"]);
        assert_eq!(retry["page"], adopted);

        let managed = edit(&adopted, 4, vec![vibrato(note, "wide")]);
        let wide = done(&mut host, managed.clone());
        assert_eq!(wide["page"]["project"]["dirty"], true);
        assert_eq!(done(&mut host, managed), wide);
        let second = save(&mut host, &wide["page"], 5);
        assert_ne!(first, second);
        drop(host);

        let mut host = library.host(2);
        let blank = open(&mut host, "guitar");
        let opened = project(&mut host, &blank, json!({"action":"open","id":"1"}));
        assert_eq!(opened["kind"], "opened");
        let mut view = window_on(&opened["page"]);
        view["staff"] = staff(&opened["page"], 1)["staff"].clone();
        let page = ok(
            &mut host,
            json!({"call":"read","session":opened["page"]["score"]["session"],"page":view}),
        );
        let reopened_note = &tone(&page, 1, 0, 0, 2)["note"];
        assert_ne!(reopened_note, note);
        assert_eq!(tone(&page, 1, 0, 0, 2)["vibrato"], "wide");
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["canRedo"], false);
        let comparison = project(
            &mut host,
            &page,
            json!({"action":"compareVersions","head":second,"before":first,"after":second}),
        );
        assert_eq!(comparison["unchanged"], false);
        assert_eq!(comparison["notes"]["changed"], 1);
        assert_eq!(comparison["notes"]["added"], 0);
        assert_eq!(comparison["notes"]["removed"], 0);
        let refused_result = refused(
            &mut host,
            edit(
                &page,
                6,
                vec![json!({"do":"setPalmMute","note":reopened_note,"enabled":true})],
            ),
            &page,
            "conflictingFrettedMarks",
        );
        assert!(
            refused_result["message"]
                .as_str()
                .unwrap()
                .contains("Clear the existing mark")
        );
        assert_eq!(
            project(&mut host, &page, json!({"action":"listVersions"}))["head"],
            second
        );

        let restored = project(
            &mut host,
            &page,
            json!({"action":"restoreVersion","id":"1","operation":operation(6),
                "source":first,"head":second,"page":window_on(&page)}),
        );
        assert_eq!(restored["kind"], "restored");
        assert_eq!(restored["reply"]["result"], "done");
        let previous = &restored["page"];
        assert_eq!(previous["project"]["dirty"], true);
        assert_eq!(tone(previous, 1, 0, 0, 2)["note"], *reopened_note);
        assert_eq!(tone(previous, 1, 0, 0, 2)["vibrato"], "slight");
        let undone = done(&mut host, submit(previous, 7, json!({"do":"undo"})));
        assert_eq!(undone["page"]["score"]["parts"], page["score"]["parts"]);
        assert_eq!(undone["page"]["project"]["dirty"], false);
        let redone = done(&mut host, submit(&undone["page"], 8, json!({"do":"redo"})));
        assert_eq!(redone["page"]["score"]["parts"], previous["score"]["parts"]);
        assert_eq!(redone["page"]["project"]["dirty"], true);
        drop(host);

        let mut host = library.host(3);
        let blank = open(&mut host, "guitar");
        let offered = project(&mut host, &blank, json!({"action":"open","id":"1"}));
        assert_eq!(offered["kind"], "recovery");
        let recovered = project(
            &mut host,
            &blank,
            json!({"action":"recover","id":"1","token":offered["token"]}),
        );
        assert_eq!(recovered["kind"], "opened");
        let page = &recovered["page"];
        assert_eq!(page["project"]["dirty"], true);
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["canRedo"], false);
        assert_eq!(tone(page, 1, 0, 0, 2)["vibrato"], "slight");
        assert!(tone(page, 1, 0, 0, 1).get("vibrato").is_none());
    }
}
