use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn call(host: &mut Host, request: &Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn ok(host: &mut Host, request: &Json) -> Json {
    let reply = call(host, request);
    assert!(reply.get("ok").is_some(), "{reply}");
    reply["ok"].clone()
}

fn done(host: &mut Host, request: &Json) -> Json {
    let reply = ok(host, request);
    assert_eq!(reply["reply"]["result"], "done", "{reply}");
    reply
}

fn window() -> Json {
    json!({"first":1,"count":4,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host) -> Json {
    ok(
        host,
        &json!({"call":"open","score":"guitar","page":window()}),
    )
}

fn submit(page: &Json, op: u128, action: Json) -> Json {
    let mut view = window();
    view["voice"] = page["voice"].clone();
    view["staff"] = page["staff"].clone();
    json!({
        "call":"submit","page":view,
        "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":format!("{op:032x}"),"action":action}
    })
}

fn edit(page: &Json, op: u128, edits: Vec<Json>) -> Json {
    submit(page, op, json!({"do":"edit","edits":edits}))
}

fn transition(from: &Json, to: &Json, kind: &str) -> Json {
    json!({"do":"setTransition","from":from,"to":to,"kind":kind})
}

fn cell(page: &Json, bar: usize, voice: usize, index: usize) -> &Json {
    &page["score"]["parts"][0]["staves"][0]["bars"][bar]["voices"][voice]["cells"][index]
}

fn tone(page: &Json, bar: usize, index: usize, string: u8) -> &Json {
    cell(page, bar, 0, index)["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["stop"]["string"] == string)
        .unwrap()
}

fn fret(page: &Json, bar: usize, onset: &str, string: u8, fret: u8) -> Json {
    json!({
        "do":"insertFret",
        "at":{"staff":page["staff"],"voice":1,
            "measure":page["score"]["measures"][bar]["measure"],"onset":onset},
        "value":{"base":"quarter","dots":0},"stop":{"string":string,"fret":fret}
    })
}

fn quarters(host: &mut Host, frets: [u8; 2]) -> Json {
    let page = open(host);
    done(
        host,
        &edit(
            &page,
            1,
            vec![
                fret(&page, 0, "0", 1, frets[0]),
                fret(&page, 0, "1", 1, frets[1]),
            ],
        ),
    )["page"]
        .clone()
}

fn pair(page: &Json) -> (&Json, &Json) {
    (&tone(page, 0, 0, 1)["note"], &tone(page, 0, 1, 1)["note"])
}

fn preview_call(page: &Json, rate: u32) -> Json {
    json!({"call":"preview","session":page["score"]["session"],
        "revision":page["score"]["revision"],"rate":rate})
}

#[test]
fn shift_slide_links_the_written_pair_without_changing_holds() {
    let mut host = Host::default();
    let page = quarters(&mut host, [0, 3]);
    let (from, to) = pair(&page);
    let joined = done(
        &mut host,
        &edit(&page, 2, vec![transition(from, to, "shiftSlide")]),
    );
    let marked = &joined["page"];
    assert_eq!(
        tone(&page, 0, 0, 1)["transitionCandidate"],
        json!({"note":to,"ascending":true})
    );
    assert_eq!(pair(marked), (from, to));
    assert_eq!(
        tone(marked, 0, 0, 1)["transitionTo"],
        json!({"note":to,"kind":"shiftSlide"})
    );
    assert_eq!(
        tone(marked, 0, 1, 1)["transitionFrom"],
        json!({"note":from,"kind":"shiftSlide"})
    );
    let preview = ok(&mut host, &preview_call(marked, 48_000));
    let attacks: Vec<_> = preview["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| json!([hold["key"], hold["start"], hold["end"]]))
        .collect();
    assert_eq!(attacks, [json!([64, 0, 24000]), json!([67, 24000, 48000])]);
    assert_eq!(
        preview["holds"][0]["transition"],
        json!({"kind":"shiftSlide","to":1})
    );
    assert!(preview["holds"][1].get("transition").is_none());
}

#[test]
fn a_backwards_authored_mixed_chain_keeps_full_indices_in_each_range_and_after_undo() {
    let mut host = Host::default();
    let blank = open(&mut host);
    let stops = [
        (0, "2", 0),
        (0, "3", 7),
        (1, "0", 2),
        (1, "1", 6),
        (1, "2", 0),
    ];
    let entered = done(
        &mut host,
        &edit(
            &blank,
            1,
            stops
                .iter()
                .rev()
                .map(|&(bar, beat, fret_number)| fret(&blank, bar, beat, 1, fret_number))
                .collect(),
        ),
    );
    let written = &entered["page"];
    let ids = [(0, 2), (0, 3), (1, 0), (1, 1), (1, 2)]
        .map(|(bar, beat)| &tone(written, bar, beat, 1)["note"]);
    let kinds = ["shiftSlide", "legatoSlide", "hammerOn", "pullOff"];
    let mut marked = written.clone();
    for (i, kind) in kinds.iter().enumerate().rev() {
        marked = done(
            &mut host,
            &edit(
                &marked,
                2 + i as u128,
                vec![transition(ids[i], ids[i + 1], kind)],
            ),
        )["page"]
            .clone();
    }
    let request = |page: &Json, first, last| {
        let mut call = preview_call(page, 48_000);
        call["practice"] = json!({"percent":70,"startBar":first,"throughBar":last});
        call
    };
    let original = ok(&mut host, &request(&marked, 1, 2));
    let holds = original["holds"].as_array().unwrap();
    assert_eq!(holds.len(), 5);
    for (i, kind) in kinds.into_iter().enumerate() {
        assert_eq!(holds[i]["transition"], json!({"kind":kind,"to":i + 1}));
    }
    assert!(holds[4].get("transition").is_none());
    assert_eq!(original["practice"]["mode"], "fractional");
    let phase = original["practice"]["phase"]["holds"].as_array().unwrap();
    assert_eq!(phase.len(), holds.len());
    for adjacent in phase.windows(2) {
        assert_eq!(adjacent[0][1], adjacent[1][0]);
    }
    for (first, last) in [(1, 1), (2, 2)] {
        let selected = ok(&mut host, &request(&marked, first, last));
        assert_eq!(&selected["holds"], &original["holds"]);
        assert_eq!(
            selected["practice"]["phase"]["holds"]
                .as_array()
                .unwrap()
                .len(),
            holds.len()
        );
    }

    let removed = done(
        &mut host,
        &edit(&marked, 6, vec![transition(ids[1], ids[2], "off")]),
    );
    let mut expected = original["holds"].clone();
    expected[1].as_object_mut().unwrap().remove("transition");
    let edited = ok(&mut host, &request(&removed["page"], 1, 2));
    assert_eq!(edited["holds"], expected);
    let undone = done(
        &mut host,
        &submit(&removed["page"], 7, json!({"do":"undo"})),
    );
    let restored = ok(&mut host, &request(&undone["page"], 1, 2));
    assert_eq!(restored["holds"], original["holds"]);
    assert_eq!(restored["practice"], original["practice"]);

    let mut current = undone["page"].clone();
    let mut expected = original["holds"].as_array().unwrap().clone();
    for i in 0..kinds.len() {
        expected[i].as_object_mut().unwrap().remove("transition");
        current = done(
            &mut host,
            &submit(&current, 8 + i as u128, json!({"do":"undo"})),
        )["page"]
            .clone();
        let plan = ok(&mut host, &request(&current, 1, 2));
        assert_eq!(plan["holds"].as_array().unwrap(), &expected);
    }
}

fn refused(host: &mut Host, page: &Json, request: &Json, reason: &str) {
    let reply = ok(host, request);
    assert_eq!(reply["reply"]["result"], "refused", "{reply}");
    assert_eq!(reply["reply"]["refusal"]["reason"], reason, "{reply}");
    assert_eq!(reply["page"], *page);
}

#[test]
fn pull_off_refuses_ascending_frets_without_a_revision() {
    let mut host = Host::default();
    let page = quarters(&mut host, [0, 3]);
    let (from, to) = pair(&page);
    refused(
        &mut host,
        &page,
        &edit(&page, 2, vec![transition(from, to, "pullOff")]),
        "transitionTarget",
    );
}

fn set(host: &mut Host, page: &Json, op: u128, kind: &str) -> Json {
    let (from, to) = pair(page);
    done(host, &edit(page, op, vec![transition(from, to, kind)]))["page"].clone()
}

fn read(host: &mut Host, page: &Json, view: Json) -> Json {
    ok(
        host,
        &json!({"call":"read","session":page["score"]["session"],"page":view}),
    )
}

fn at_window(first: usize, count: usize) -> Json {
    let mut view = window();
    view["first"] = json!(first);
    view["count"] = json!(count);
    view
}

#[test]
fn cross_bar_transition_keeps_distinct_attacks_and_a_real_gap_is_ineligible() {
    let mut host = Host::default();
    let blank = open(&mut host);
    let entered = done(
        &mut host,
        &edit(
            &blank,
            1,
            vec![
                fret(&blank, 0, "3", 1, 0),
                fret(&blank, 1, "0", 1, 3),
                fret(&blank, 2, "2", 1, 5),
                fret(&blank, 3, "0", 1, 7),
            ],
        ),
    );
    let page = &entered["page"];
    let from = &tone(page, 0, 3, 1)["note"];
    let to = &tone(page, 1, 0, 1)["note"];
    let across_gap = tone(page, 2, 2, 1);
    assert!(across_gap.get("transitionCandidate").is_none());
    assert!(page["score"]["measures"][2].get("actualLength").is_none());
    refused(
        &mut host,
        page,
        &edit(
            page,
            2,
            vec![transition(
                &across_gap["note"],
                &tone(page, 3, 0, 1)["note"],
                "shiftSlide",
            )],
        ),
        "transitionTarget",
    );
    let marked = done(
        &mut host,
        &edit(page, 2, vec![transition(from, to, "hammerOn")]),
    );
    let marked = &marked["page"];
    assert_eq!(page["score"]["measures"][0]["actualLength"], "4");
    assert!(page["score"]["measures"][1].get("actualLength").is_none());
    assert_eq!(
        tone(page, 0, 3, 1)["transitionCandidate"],
        json!({"note":to,"ascending":true})
    );
    assert_eq!(
        tone(marked, 0, 3, 1)["transitionTo"],
        json!({"note":to,"kind":"hammerOn"})
    );
    assert_eq!(
        tone(marked, 1, 0, 1)["transitionFrom"],
        json!({"note":from,"kind":"hammerOn"})
    );
    let preview = ok(
        &mut host,
        &json!({"call":"preview","session":marked["score"]["session"],
        "revision":marked["score"]["revision"],"rate":48000}),
    );
    let attacks: Vec<_> = preview["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| json!([hold["key"], hold["start"], hold["end"]]))
        .collect();
    assert_eq!(
        attacks[..2],
        [json!([64, 72000, 96000]), json!([67, 96000, 120000])]
    );
}

#[test]
fn a_note_named_in_an_edit_acknowledgment_keeps_its_ordinary_authority_while_clipped() {
    let mut host = Host::default();
    let blank = open(&mut host);
    let mut enter = edit(
        &blank,
        1,
        vec![fret(&blank, 0, "3", 1, 0), fret(&blank, 1, "0", 1, 3)],
    );
    enter["page"] = at_window(1, 1);
    let receipt = done(&mut host, &enter);
    let page = &receipt["page"];
    assert_eq!(page["score"]["measures"].as_array().unwrap().len(), 1);
    let from = tone(page, 0, 3, 1);
    let to = &receipt["reply"]["change"]["notes"][1];
    assert!(to.is_string());
    assert_eq!(
        from["transitionCandidate"],
        json!({"note":to,"ascending":true,"clipped":true})
    );

    let mut mark = edit(
        page,
        2,
        vec![json!({"do":"setLetRing","note":to,"enabled":true})],
    );
    mark["page"] = at_window(1, 1);
    let marked = done(&mut host, &mark);
    assert!(
        tone(&marked["page"], 0, 3, 1)
            .get("transitionCandidate")
            .is_none()
    );
    let next = read(&mut host, &marked["page"], at_window(2, 1));
    assert_eq!(tone(&next, 0, 0, 1)["note"], *to);
    assert_eq!(tone(&next, 0, 0, 1)["letRing"], true);
}

#[test]
fn page_boundary_admits_only_the_current_outgoing_partner_and_preserves_receipts() {
    let mut host = Host::default();
    let blank = ok(
        &mut host,
        &json!({"call":"open","score":"guitarDuo","page":at_window(16,2)}),
    );
    let mut enter = edit(
        &blank,
        3,
        vec![
            fret(&blank, 0, "3", 1, 5),
            fret(&blank, 1, "0", 1, 0),
            fret(&blank, 1, "1", 1, 3),
        ],
    );
    enter["page"] = at_window(16, 2);
    let both = done(&mut host, &enter)["page"].clone();
    let (from, to, wrong) = (
        &tone(&both, 0, 3, 1)["note"],
        &tone(&both, 1, 0, 1)["note"],
        &tone(&both, 1, 1, 1)["note"],
    );
    let edge = |page: &Json, view: Json, op, start: &Json, end: &Json, kind| {
        let mut request = edit(page, op, vec![transition(start, end, kind)]);
        request["page"] = view;
        request
    };
    let ahead = read(&mut host, &both, at_window(1, 16));
    assert_eq!(ahead["score"]["measures"][15]["number"], 16);
    assert_eq!(ahead["score"]["measures"][15]["actualLength"], "4");
    assert_eq!(
        tone(&ahead, 15, 3, 1)["transitionCandidate"],
        json!({"note":to,"ascending":false,"clipped":true})
    );
    let before_source = read(&mut host, &both, at_window(1, 15));
    assert!(
        before_source["score"]["measures"]
            .as_array()
            .unwrap()
            .iter()
            .all(|bar| bar.get("actualLength").is_none())
    );
    refused(
        &mut host,
        &ahead,
        &edge(&ahead, at_window(1, 16), 4, from, wrong, "off"),
        "transitionTarget",
    );
    let stale = edge(&blank, at_window(1, 16), 4, from, to, "pullOff");
    assert_eq!(ok(&mut host, &stale)["reply"]["result"], "stale");
    let original = edge(&ahead, at_window(1, 16), 4, from, to, "pullOff");
    let accepted = done(&mut host, &original);
    let marked = &accepted["page"];
    assert_eq!(
        tone(marked, 15, 3, 1)["transitionTo"],
        json!({"note":to,"kind":"pullOff","ascending":false})
    );

    let behind = read(&mut host, marked, at_window(17, 1));
    assert_eq!(behind["score"]["measures"][0]["number"], 17);
    assert!(behind["score"]["measures"][0].get("actualLength").is_none());
    assert_eq!(
        tone(&behind, 0, 0, 1)["transitionFrom"],
        json!({"note":from,"kind":"pullOff","ascending":false})
    );
    refused(
        &mut host,
        &behind,
        &edge(&behind, at_window(17, 1), 5, from, to, "off"),
        "transitionTarget",
    );
    let chain = done(
        &mut host,
        &edge(&behind, at_window(17, 1), 5, to, wrong, "hammerOn"),
    );
    let middle = tone(&chain["page"], 0, 0, 1);
    assert_eq!(
        middle["transitionFrom"],
        json!({"note":from,"kind":"pullOff","ascending":false})
    );
    assert_eq!(
        middle["transitionTo"],
        json!({"note":wrong,"kind":"hammerOn"})
    );
    let ahead = read(&mut host, &chain["page"], at_window(1, 16));
    let cleared = done(
        &mut host,
        &edge(&ahead, at_window(1, 16), 6, from, to, "off"),
    );
    assert!(
        tone(&cleared["page"], 15, 3, 1)
            .get("transitionTo")
            .is_none()
    );
    let retry = done(&mut host, &original);
    assert_eq!(retry["reply"], accepted["reply"]);
    assert_eq!(retry["page"], cleared["page"]);
    refused(
        &mut host,
        &retry["page"],
        &edge(&ahead, at_window(1, 16), 4, from, to, "off"),
        "operationConflict",
    );

    let mut undo = submit(&cleared["page"], 7, json!({"do":"undo"}));
    undo["page"] = at_window(16, 2);
    let undone = done(&mut host, &undo);
    assert_eq!(
        tone(&undone["page"], 0, 3, 1)["transitionTo"],
        json!({"note":to,"kind":"pullOff"})
    );
    assert_eq!(
        tone(&undone["page"], 1, 0, 1)["transitionFrom"],
        json!({"note":from,"kind":"pullOff"})
    );
}

fn assert_link(page: &Json, bar: usize, first: usize, second: usize, kind: &str) {
    let head = tone(page, bar, first, 1);
    let tail = tone(page, bar, second, 1);
    assert_eq!(
        head["transitionTo"],
        json!({"note":tail["note"],"kind":kind})
    );
    assert_eq!(
        tail["transitionFrom"],
        json!({"note":head["note"],"kind":kind})
    );
}

#[test]
fn replacement_clear_and_retry_keep_the_original_receipt_and_current_page() {
    let mut host = Host::default();
    let page = quarters(&mut host, [0, 3]);
    let (from, to) = pair(&page);
    let request = edit(&page, 2, vec![transition(from, to, "shiftSlide")]);
    let accepted = done(&mut host, &request);
    let slide = &accepted["page"];
    assert_eq!(accepted["reply"]["change"]["notes"], json!([]));
    assert_eq!(accepted["reply"]["change"]["events"], json!([]));
    assert_eq!(slide["caret"], page["caret"]);

    let legato = set(&mut host, slide, 3, "legatoSlide");
    let hammer = set(&mut host, &legato, 4, "hammerOn");
    assert_link(&hammer, 0, 0, 1, "hammerOn");
    let no_change = done(
        &mut host,
        &edit(&hammer, 5, vec![transition(from, to, "hammerOn")]),
    );
    assert_eq!(no_change["reply"]["change"]["kind"], "unchanged");
    assert_eq!(no_change["page"], hammer);
    let cleared = set(&mut host, &hammer, 6, "off");
    assert_eq!(cleared["score"]["parts"], page["score"]["parts"]);
    assert_eq!(set(&mut host, &cleared, 7, "off"), cleared);

    let retried = done(&mut host, &request);
    assert_eq!(retried["reply"], accepted["reply"]);
    assert_eq!(retried["page"], cleared);
    refused(
        &mut host,
        &cleared,
        &edit(&page, 2, vec![transition(from, to, "off")]),
        "operationConflict",
    );

    let new_stale = edit(
        &page,
        8,
        vec![
            transition(&json!("s999n1"), to, "off"),
            transition(from, to, "off"),
        ],
    );
    assert_eq!(ok(&mut host, &new_stale)["reply"]["result"], "stale");
    let live_mixed = edit(
        &cleared,
        8,
        vec![
            transition(&json!("s999n1"), to, "off"),
            transition(from, to, "off"),
        ],
    );
    refused(&mut host, &cleared, &live_mixed, "mixedTransitionEdits");
    let unknown = edit(&cleared, 8, vec![transition(&json!("s999n1"), to, "off")]);
    assert_eq!(call(&mut host, &unknown)["error"]["reason"], "unknownName");
    let undo = done(&mut host, &submit(&cleared, 8, json!({"do":"undo"})));
    assert_eq!(undo["page"]["score"]["parts"], hammer["score"]["parts"]);
    let redo = done(&mut host, &submit(&undo["page"], 9, json!({"do":"redo"})));
    assert_eq!(redo["page"]["score"]["parts"], cleared["score"]["parts"]);
}

#[test]
fn accepted_operation_keeps_conflict_precedence_after_its_track_is_deleted() {
    let mut host = Host::default();
    let blank = open(&mut host);
    let added = done(
        &mut host,
        &submit(
            &blank,
            1,
            json!({"do":"addGuitar","part":blank["score"]["parts"][0]["part"],"preset":"guitar"}),
        ),
    );
    let guitar = &added["page"];
    let written = done(
        &mut host,
        &edit(
            guitar,
            2,
            vec![fret(guitar, 0, "0", 1, 0), fret(guitar, 0, "1", 1, 3)],
        ),
    );
    let page = &written["page"];
    let added_part = &page["score"]["parts"][1];
    let cells = &added_part["staves"][0]["bars"][0]["voices"][0]["cells"];
    let from = &cells[0]["notes"][0]["note"];
    let to = &cells[1]["notes"][0]["note"];
    let first_track = read(&mut host, page, window());
    assert_eq!(first_track["staff"], blank["staff"]);
    assert_eq!(first_track["score"], page["score"]);
    assert_eq!(
        cells[0]["notes"][0]["transitionCandidate"],
        json!({"note":to,"ascending":true})
    );
    refused(
        &mut host,
        &first_track,
        &edit(&first_track, 3, vec![transition(from, to, "shiftSlide")]),
        "transitionTarget",
    );
    let original = edit(page, 3, vec![transition(from, to, "shiftSlide")]);
    let accepted = done(&mut host, &original);
    let copy = bars(&accepted["page"], 4, "copy", 1);
    let copied = done(&mut host, &copy);
    let deleted = done(
        &mut host,
        &submit(
            &accepted["page"],
            5,
            json!({"do":"deletePart","part":added_part["part"],"confirmed":true}),
        ),
    );
    let current = &deleted["page"];
    assert_eq!(current["score"]["parts"].as_array().unwrap().len(), 1);
    for (request, receipt) in [(&original, &accepted["reply"]), (&copy, &copied["reply"])] {
        let replayed = done(&mut host, request);
        assert_eq!(replayed["reply"], *receipt);
        assert_eq!(replayed["page"], *current);
    }

    let mut changed_copy = copy;
    changed_copy["intent"]["action"]["command"] = json!("clear");
    let changed = edit(page, 3, vec![transition(from, to, "off")]);
    for (field, value, reason) in [
        ("voice", json!(2), "unknownVoice"),
        ("staff", json!("s999s1"), "unknownName"),
    ] {
        let mut forged = changed.clone();
        forged["page"][field] = value;
        assert_eq!(call(&mut host, &forged)["error"]["reason"], reason);
    }
    let mut fresh = changed.clone();
    fresh["intent"]["operation"] = json!("00000000000000000000000000000006");
    assert_eq!(call(&mut host, &fresh)["error"]["reason"], "unknownVoice");

    refused(&mut host, current, &changed, "operationConflict");
    refused(&mut host, current, &changed_copy, "operationConflict");
    assert_eq!(read(&mut host, current, window()), *current);
}

#[test]
fn strict_transition_framing_keeps_requests_with_bad_fields_out_of_the_score() {
    let mut host = Host::default();
    let page = quarters(&mut host, [0, 3]);
    let (from, to) = pair(&page);
    let valid = transition(from, to, "shiftSlide");
    let mut malformed = vec![json!(["setTransition", from, to, "shiftSlide"])];
    for field in ["do", "from", "to", "kind"] {
        let mut missing = valid.clone();
        missing.as_object_mut().unwrap().remove(field);
        malformed.push(missing);
        let mut null = valid.clone();
        null[field] = Json::Null;
        malformed.push(null);
    }
    for (field, value) in [
        ("kind", json!("ShiftSlide")),
        ("kind", json!("slide")),
        ("kind", json!(1)),
        ("kind", json!(false)),
        ("kind", json!(["shiftSlide"])),
        ("kind", json!({"shiftSlide":null})),
        ("to", json!(1)),
        ("enabled", json!(true)),
    ] {
        let mut wrong = valid.clone();
        wrong[field] = value;
        malformed.push(wrong);
    }
    for wrong in malformed {
        let reply = call(&mut host, &edit(&page, 2, vec![valid.clone(), wrong]));
        assert_eq!(reply["error"]["reason"], "badCall", "{reply}");
    }
    let record = valid.to_string();
    let valid_line = edit(&page, 2, vec![valid.clone()]).to_string();
    for field in ["do", "from", "to", "kind"] {
        let duplicate = format!(r#"{{"{field}":{},{}"#, valid[field], &record[1..]);
        let doubled = valid_line.replacen(&record, &duplicate, 1);
        assert_ne!(doubled, valid_line);
        let reply: Json = serde_json::from_str(&host.answer(&doubled)).unwrap();
        assert_eq!(reply["error"]["reason"], "badCall", "{reply}");
        let message = reply["error"]["message"].as_str().unwrap();
        assert!(
            message.contains(&format!("duplicate field `{field}`")),
            "{reply}"
        );
        assert_eq!(read(&mut host, &page, window()), page);
    }
    assert_eq!(read(&mut host, &page, window()), page);
    assert_link(
        &set(&mut host, &page, 2, "shiftSlide"),
        0,
        0,
        1,
        "shiftSlide",
    );
}

#[test]
fn lanes_and_window_authorize_both_issued_names_and_keep_a_chord_sibling_independent() {
    let mut host = Host::default();
    let page = quarters(&mut host, [3, 0]);
    let added = done(
        &mut host,
        &submit(
            &page,
            2,
            json!({"do":"addVoice","staff":page["staff"],"voice":2}),
        ),
    );
    let mut edits = [fret(&page, 0, "0", 3, 0), fret(&page, 0, "1", 3, 2)].to_vec();
    for chord in &mut edits {
        chord["at"]["voice"] = json!(2);
    }
    edits.push(
        json!({"do":"addFret","event":cell(&page,0,0,0)["event"],"stop":{"string":2,"fret":5}}),
    );
    let written = done(&mut host, &edit(&added["page"], 3, edits));
    let lane_one = read(&mut host, &written["page"], window());
    let (from, to) = pair(&lane_one);
    let voice_two_first = &cell(&lane_one, 0, 1, 0)["notes"][0];
    let voice_two_last = &cell(&lane_one, 0, 1, 1)["notes"][0];
    let sibling = tone(&lane_one, 0, 0, 2);
    assert_eq!(sibling["midi"], tone(&lane_one, 0, 1, 1)["midi"]);
    assert!(sibling.get("transitionCandidate").is_none());
    assert_eq!(
        voice_two_first["transitionCandidate"],
        json!({"note":voice_two_last["note"],"ascending":true})
    );
    assert_eq!(
        tone(&lane_one, 0, 0, 1)["transitionCandidate"],
        json!({"note":to,"ascending":false})
    );

    for (head, tail) in [
        (from, &voice_two_last["note"]),
        (&sibling["note"], to),
        (&voice_two_first["note"], &voice_two_last["note"]),
    ] {
        refused(
            &mut host,
            &lane_one,
            &edit(&lane_one, 4, vec![transition(head, tail, "shiftSlide")]),
            "transitionTarget",
        );
    }
    let mut outside_window = window();
    outside_window["first"] = json!(2);
    let outside = read(&mut host, &lane_one, outside_window.clone());
    let mut request = edit(&lane_one, 4, vec![transition(from, to, "pullOff")]);
    request["page"] = outside_window;
    refused(&mut host, &outside, &request, "transitionTarget");
    let descending = set(&mut host, &lane_one, 4, "pullOff");
    assert_link(&descending, 0, 0, 1, "pullOff");
    let mut sibling_facts = sibling.clone();
    let sibling_fields = sibling_facts.as_object_mut().unwrap();
    assert_eq!(sibling_fields.remove("tieCandidate"), Some(to.clone()));
    assert_eq!(
        sibling_fields.remove("tieMusicXmlOutgoingLimited"),
        Some(json!(true))
    );
    assert_eq!(tone(&descending, 0, 0, 2), &sibling_facts);

    let mut other_view = window();
    other_view["voice"] = json!(2);
    let lane_two = read(&mut host, &descending, other_view);
    assert_eq!(lane_two["score"], descending["score"]);
    assert_eq!(
        cell(&lane_two, 0, 1, 0)["notes"][0]["transitionCandidate"],
        json!({"note":voice_two_last["note"],"ascending":true})
    );
    assert_eq!(
        tone(&lane_two, 0, 0, 1)["transitionCandidate"],
        json!({"note":to,"ascending":false})
    );
    assert_link(&lane_two, 0, 0, 1, "pullOff");
    let both = done(
        &mut host,
        &edit(
            &lane_two,
            5,
            vec![transition(
                &voice_two_first["note"],
                &voice_two_last["note"],
                "hammerOn",
            )],
        ),
    );
    assert_eq!(
        cell(&both["page"], 0, 1, 0)["notes"][0]["transitionTo"]["kind"],
        "hammerOn"
    );
    assert_link(&both["page"], 0, 0, 1, "pullOff");
}

#[test]
fn a_transition_protects_the_destination_of_a_cross_page_tie_candidate() {
    let mut host = Host::default();
    let blank = open(&mut host);
    let page = done(
        &mut host,
        &edit(
            &blank,
            1,
            vec![
                fret(&blank, 0, "3", 1, 0),
                fret(&blank, 1, "0", 1, 0),
                fret(&blank, 1, "1", 1, 3),
            ],
        ),
    )["page"]
        .clone();
    let target = &tone(&page, 1, 0, 1)["note"];
    let tail = &tone(&page, 1, 1, 1)["note"];
    let source = &tone(&page, 0, 3, 1)["note"];
    let mut one_bar = window();
    one_bar["count"] = json!(1);
    let alone = read(&mut host, &page, one_bar.clone());
    assert_eq!(tone(&alone, 0, 3, 1)["tieCandidate"], *target);
    let joined = done(
        &mut host,
        &edit(&page, 2, vec![transition(target, tail, "shiftSlide")]),
    );
    let alone = read(&mut host, &joined["page"], one_bar.clone());
    assert!(tone(&alone, 0, 3, 1).get("tieCandidate").is_none());
    let mut attempt = edit(
        &alone,
        3,
        vec![json!({"do":"setTie","from":source,"to":target,"enabled":true})],
    );
    attempt["page"] = one_bar;
    refused(&mut host, &alone, &attempt, "tieUnavailable");
}

fn bar(page: &Json, number: usize) -> Json {
    json!({"measure":page["score"]["measures"][number - 1]["measure"],"number":number})
}

fn scope(page: &Json) -> Json {
    json!({"part":page["score"]["parts"][0]["part"],"staff":page["staff"],"voice":1})
}

fn written_range(page: &Json, first: usize, last: usize) -> Json {
    let endpoint = |index| {
        let cell = cell(page, 0, 0, index);
        json!({"bar":bar(page,1),"onset":cell["onset"],"event":cell["event"]})
    };
    let mut range = scope(page);
    range["from"] = endpoint(first);
    range["to"] = endpoint(last);
    range
}

fn beats(page: &Json, op: u128, passage: Json) -> Json {
    submit(page, op, json!({"do":"beats","passage":passage}))
}

fn paste(page: &Json, op: u128, number: usize, onset: &str, token: &Json, replace: bool) -> Json {
    let mut at = scope(page);
    at["bar"] = bar(page, number);
    at["onset"] = json!(onset);
    beats(
        page,
        op,
        json!({"command":"paste","at":at,"clipboard":token,"replace":replace}),
    )
}

#[test]
fn beat_transfers_omit_partial_copy_refuse_destructive_splits_and_rebind_full_pairs() {
    let mut host = Host::default();
    let page = quarters(&mut host, [0, 3]);
    let marked = set(&mut host, &page, 2, "legatoSlide");
    let partial = written_range(&marked, 0, 0);
    let copied = done(
        &mut host,
        &beats(
            &marked,
            3,
            json!({"command":"copy","range":partial,"previous":null}),
        ),
    );
    let token = &copied["beatClipboard"]["token"];
    let mut forbidden = vec![
        beats(
            &marked,
            4,
            json!({"command":"cut","range":partial,"previous":token}),
        ),
        beats(&marked, 4, json!({"command":"clear","range":partial})),
        paste(&marked, 4, 1, "0", token, false),
        paste(&marked, 4, 1, "1", token, true),
    ];
    // Both endpoints are protected when either side of the pair is selected.
    forbidden.push(beats(
        &marked,
        4,
        json!({"command":"clear","range":written_range(&marked,1,1)}),
    ));
    for request in forbidden {
        let result = ok(&mut host, &request);
        assert_eq!(
            result["reply"]["refusal"]["reason"], "beatTransitionBoundary",
            "{result}"
        );
        assert_eq!(result["page"], marked);
        assert_eq!(result["beatClipboard"], copied["beatClipboard"]);
    }
    let single = done(&mut host, &paste(&marked, 4, 2, "0", token, false));
    let one = tone(&single["page"], 1, 0, 1);
    assert_eq!(one["stop"], tone(&marked, 0, 0, 1)["stop"]);
    assert_ne!(one["note"], pair(&marked).0.clone());
    assert!(one.get("transitionTo").is_none());

    let source = &single["page"];
    let both = written_range(source, 0, 1);
    let full = done(
        &mut host,
        &beats(
            source,
            5,
            json!({"command":"copy","range":both,"previous":token}),
        ),
    );
    let full_token = &full["beatClipboard"]["token"];
    let changed = set(&mut host, source, 6, "hammerOn");
    let split = ok(&mut host, &paste(&changed, 7, 2, "7/2", full_token, false));
    assert_eq!(split["reply"]["refusal"]["reason"], "beatPasteFit");
    assert_eq!(split["page"], changed);
    assert_eq!(split["beatClipboard"], full["beatClipboard"]);

    let crossing = done(&mut host, &paste(&changed, 7, 2, "3", full_token, false));
    let pasted = &crossing["page"];
    let from = tone(pasted, 1, 3, 1);
    let to = tone(pasted, 2, 0, 1);
    assert_ne!(from["note"], *pair(&changed).0);
    assert_ne!(to["note"], *pair(&changed).1);
    assert_eq!(
        from["transitionTo"],
        json!({"note":to["note"],"kind":"legatoSlide"})
    );
    assert_eq!(
        to["transitionFrom"],
        json!({"note":from["note"],"kind":"legatoSlide"})
    );

    let tail = json!({"bar":bar(pasted,3),"onset":"0","event":cell(pasted,2,0,0)["event"]});
    let mut partial = scope(pasted);
    partial["from"] = tail.clone();
    partial["to"] = tail;
    let cut = ok(
        &mut host,
        &beats(
            pasted,
            20,
            json!({"command":"cut","range":partial,"previous":full_token}),
        ),
    );
    assert_eq!(cut["reply"]["refusal"]["reason"], "beatTransitionBoundary");
    assert_eq!(cut["page"], *pasted);
    assert_eq!(cut["beatClipboard"], full["beatClipboard"]);
    let single = done(
        &mut host,
        &beats(
            pasted,
            20,
            json!({"command":"copy","range":partial,"previous":full_token}),
        ),
    );
    let single_token = &single["beatClipboard"]["token"];
    let isolated = done(&mut host, &paste(pasted, 21, 4, "0", single_token, false));
    assert!(
        tone(&isolated["page"], 3, 0, 1)
            .get("transitionFrom")
            .is_none()
    );
    let undone = done(
        &mut host,
        &submit(&isolated["page"], 22, json!({"do":"undo"})),
    );
    assert_eq!(undone["page"]["score"]["parts"], pasted["score"]["parts"]);

    let mut complete = partial;
    complete["from"] = json!({"bar":bar(pasted,2),"onset":"3","event":cell(pasted,1,0,3)["event"]});
    let intact = done(
        &mut host,
        &beats(
            &undone["page"],
            23,
            json!({"command":"copy","range":complete,"previous":single_token}),
        ),
    );
    let full_token = &intact["beatClipboard"]["token"];
    let undone = done(
        &mut host,
        &submit(&intact["page"], 24, json!({"do":"undo"})),
    );
    let changed = &undone["page"];

    let placed = done(&mut host, &paste(changed, 25, 2, "1", full_token, false));
    let placed_page = &placed["page"];
    assert_link(placed_page, 0, 0, 1, "hammerOn");
    assert_link(placed_page, 1, 1, 2, "legatoSlide");
    assert_ne!(tone(placed_page, 1, 1, 1)["note"], *pair(&marked).0);
    assert_ne!(tone(placed_page, 1, 2, 1)["note"], *pair(&marked).1);

    let occupied = paste(placed_page, 8, 1, "0", full_token, false);
    let confirmation = ok(&mut host, &occupied);
    assert_eq!(
        confirmation["reply"]["refusal"]["reason"],
        "beatReplacementRequired"
    );
    assert_eq!(confirmation["page"], *placed_page);
    let replacement = done(&mut host, &paste(placed_page, 8, 1, "0", full_token, true));
    let replaced = &replacement["page"];
    assert_link(replaced, 0, 0, 1, "legatoSlide");
    assert_ne!(pair(replaced), pair(placed_page));
    let undone = done(&mut host, &submit(replaced, 9, json!({"do":"undo"})));
    assert_eq!(
        undone["page"]["score"]["parts"],
        placed_page["score"]["parts"]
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
fn whole_bar_cut_paste_and_duplicate_restore_each_internal_link_once() {
    let mut host = Host::default();
    let page = quarters(&mut host, [0, 3]);
    let marked = set(&mut host, &page, 2, "shiftSlide");
    let copied = done(&mut host, &bars(&marked, 3, "copy", 1));
    let dupe = done(&mut host, &bars(&copied["page"], 4, "duplicate", 1));
    let both = &dupe["page"];
    assert_link(both, 0, 0, 1, "shiftSlide");
    assert_link(both, 1, 0, 1, "shiftSlide");
    let duplicated = &tone(both, 1, 0, 1)["note"];
    assert_ne!(duplicated, pair(&marked).0);

    let cut = done(&mut host, &bars(both, 5, "cut", 2));
    let after_cut = &cut["page"];
    assert_eq!(cell(after_cut, 1, 0, 0)["kind"], "space");
    let mut paste = bars(after_cut, 6, "paste", 3);
    paste["intent"]["action"]["clipboard"] = after_cut["clipboard"]["token"].clone();
    let pasted = done(&mut host, &paste);
    let result = &pasted["page"];
    assert_link(result, 0, 0, 1, "shiftSlide");
    assert_link(result, 2, 0, 1, "shiftSlide");
    let copied = &tone(result, 2, 0, 1)["note"];
    assert_ne!(copied, duplicated);
    assert_ne!(copied, pair(&marked).0);
}

fn second_track_tone(page: &Json, bar: usize, index: usize) -> &Json {
    &page["score"]["parts"][1]["staves"][0]["bars"][bar]["voices"][0]["cells"][index]["notes"][0]
}

#[test]
fn every_bar_insertion_guards_an_unselected_track_and_complete_copies_rebind_it() {
    let mut host = Host::default();
    let first = ok(
        &mut host,
        &json!({"call":"open","score":"guitarDuo","page":at_window(1,6)}),
    );
    let mut second_view = at_window(1, 6);
    second_view["staff"] = first["score"]["parts"][1]["staves"][0]["staff"].clone();
    let second = read(&mut host, &first, second_view);
    let entered = done(
        &mut host,
        &edit(
            &second,
            1,
            vec![fret(&second, 0, "3", 1, 0), fret(&second, 1, "0", 1, 3)],
        ),
    );
    let page = &entered["page"];
    let from = &second_track_tone(page, 0, 3)["note"];
    let to = &second_track_tone(page, 1, 0)["note"];
    let marked = done(
        &mut host,
        &edit(page, 2, vec![transition(from, to, "hammerOn")]),
    );
    let switched = read(&mut host, &marked["page"], at_window(1, 4));
    assert_eq!(switched["staff"], first["staff"]);
    refused(
        &mut host,
        &switched,
        &edit(&switched, 3, vec![transition(from, to, "off")]),
        "transitionTarget",
    );
    let mut copy = bars(&switched, 3, "copy", 1);
    copy["intent"]["action"]["to"] = bar(&switched, 2);
    let copied = done(&mut host, &copy);
    let page = &copied["page"];
    for (command, point) in [
        ("insertAfter", 1),
        ("insertBefore", 2),
        ("duplicate", 1),
        ("pasteInsert", 2),
        ("paste", 2),
    ] {
        let mut attempt = bars(page, 4, command, point);
        if command.starts_with("paste") {
            attempt["intent"]["action"]["clipboard"] = page["clipboard"]["token"].clone();
        }
        refused(&mut host, page, &attempt, "barInsertionSplitsTransition");
    }
    let mut overwrite = bars(page, 4, "paste", 1);
    overwrite["intent"]["action"]["to"] = bar(page, 2);
    overwrite["intent"]["action"]["clipboard"] = page["clipboard"]["token"].clone();
    refused(&mut host, page, &overwrite, "replaceRequired");
    let mut duplicate = bars(page, 4, "duplicate", 1);
    duplicate["intent"]["action"]["to"] = bar(page, 2);
    let duplicated = done(&mut host, &duplicate);
    let page = read(&mut host, &duplicated["page"], at_window(1, 4));
    let source = second_track_tone(&page, 2, 3);
    let target = second_track_tone(&page, 3, 0);
    assert_ne!(source["note"], *from);
    assert_ne!(target["note"], *to);
    assert_eq!(
        source["transitionTo"],
        json!({"note":target["note"],"kind":"hammerOn"})
    );
    assert_eq!(
        target["transitionFrom"],
        json!({"note":source["note"],"kind":"hammerOn"})
    );

    let cut = done(&mut host, &bars(&page, 5, "cut", 2));
    assert!(
        second_track_tone(&cut["page"], 0, 3)
            .get("transitionTo")
            .is_none()
    );
    let undone = done(&mut host, &submit(&cut["page"], 6, json!({"do":"undo"})));
    assert_eq!(undone["page"]["score"]["parts"], page["score"]["parts"]);
    let deleted = done(&mut host, &bars(&undone["page"], 7, "delete", 2));
    assert!(
        second_track_tone(&deleted["page"], 0, 3)
            .get("transitionTo")
            .is_none()
    );
    let undone = done(
        &mut host,
        &submit(&deleted["page"], 8, json!({"do":"undo"})),
    );
    assert_eq!(undone["page"]["score"]["parts"], page["score"]["parts"]);
}

#[test]
fn narrow_local_refret_cannot_target_either_linked_tone() {
    use librecompose_desktop_session::proposal::{Access, Error};

    let mut host = Host::default();
    let blank = ok(
        &mut host,
        &json!({"call":"open","score":"guitar","page":window(),
            "documentOperation":"00000000000000000000000000000001"}),
    );
    let page = done(
        &mut host,
        &edit(
            &blank,
            1,
            vec![fret(&blank, 0, "0", 1, 0), fret(&blank, 0, "1", 1, 3)],
        ),
    )["page"]
        .clone();
    let chord = done(
        &mut host,
        &edit(
            &page,
            2,
            vec![
                json!({"do":"addFret","event":cell(&page,0,0,0)["event"],"stop":{"string":2,"fret":1}}),
            ],
        ),
    );
    let linked = set(&mut host, &chord["page"], 3, "hammerOn");
    let session = linked["score"]["session"].as_str().unwrap();
    let revision = linked["score"]["revision"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let (from, to) = pair(&linked);
    for endpoint in [from, to] {
        assert!(matches!(
            host.grant_refret(
                session,
                revision,
                endpoint.as_str().unwrap(),
                Access::ReadAndPropose
            ),
            Err(Error::Unavailable)
        ));
    }
    let sibling = tone(&linked, 0, 0, 2)["note"].as_str().unwrap();
    let permit = host
        .grant_refret(session, revision, sibling, Access::ReadAndPropose)
        .unwrap();
    let mut caller = host.refret_caller(&permit).unwrap();
    assert_eq!(caller.read(sibling).unwrap().fret, 1);
}

#[cfg(unix)]
mod saved {
    use super::*;
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "too-loud-transitions-{label}-{}",
                std::process::id()
            ));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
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
        ok(host, &action)
    }

    fn save(host: &mut Host, page: &Json, op: u128) -> Json {
        let saved = project(
            host,
            page,
            json!({"action":"save","operation":format!("{op:032x}")}),
        );
        assert_eq!(saved["kind"], "saved");
        assert_eq!(saved["project"], json!({"id":"1","dirty":false}));
        saved["version"].clone()
    }

    #[test]
    fn saved_kind_comparison_and_restore_keep_ids_without_note_or_event_diffs() {
        let library = Library::new("same-bar");
        let mut host = library.host(1);
        let page = quarters(&mut host, [0, 3]);
        let plain = save(&mut host, &page, 2);
        let shift = set(&mut host, &page, 3, "shiftSlide");
        let first = save(&mut host, &shift, 4);
        let hammer = set(&mut host, &shift, 5, "hammerOn");
        let head = save(&mut host, &hammer, 6);
        drop(host);

        let mut host = library.host(2);
        let launcher = open(&mut host);
        let opened = project(&mut host, &launcher, json!({"action":"open","id":"1"}));
        assert_eq!(opened["kind"], "opened");
        let fresh = &read(&mut host, &opened["page"], window());
        let (from, to) = pair(fresh);
        assert_ne!(pair(&page), (from, to));
        assert_eq!(fresh["canUndo"], false);
        assert_eq!(fresh["canRedo"], false);
        assert_link(fresh, 0, 0, 1, "hammerOn");
        let old_names = transition(pair(&page).0, pair(&page).1, "off");
        assert_eq!(
            call(&mut host, &edit(fresh, 7, vec![old_names]))["error"]["reason"],
            "unknownName"
        );

        let comparison = |host: &mut Host, before: &Json, after: &Json| {
            project(
                host,
                fresh,
                json!({"action":"compareVersions","head":head,"before":before,"after":after}),
            )
        };
        let empty = json!({"added":0,"removed":0,"changed":0,"omitted":0,"sample":[]});
        let mut endpoints = None;
        for (left, right, prior, next, counts) in [
            (&plain, &first, Json::Null, json!("shiftSlide"), [1, 0, 0]),
            (
                &first,
                &head,
                json!("shiftSlide"),
                json!("hammerOn"),
                [0, 0, 1],
            ),
            (&head, &plain, json!("hammerOn"), Json::Null, [0, 1, 0]),
        ] {
            let diff = comparison(&mut host, left, right);
            assert_eq!(diff["unchanged"], false);
            assert_eq!(diff["scoreChanged"], true);
            assert_eq!(diff["notes"], empty);
            assert_eq!(diff["events"], empty);
            let edge = &diff["transitions"]["sample"][0];
            let ids = (edge["from"].clone(), edge["to"].clone());
            assert_ne!(ids.0, ids.1);
            for id in [&ids.0, &ids.1] {
                let id = id.as_str().unwrap();
                assert_eq!(id.len(), 32);
                assert!(
                    id.bytes()
                        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                );
            }
            assert_eq!(endpoints.get_or_insert(ids.clone()), &ids);
            assert_eq!(
                diff["transitions"],
                json!({
                    "added":counts[0],"removed":counts[1],"changed":counts[2],"omitted":0,
                    "sample":[{"from":ids.0,"to":ids.1,"before":prior,"after":next}]
                })
            );
        }
        let same = comparison(&mut host, &head, &head);
        assert_eq!(same["unchanged"], true);
        assert!(same.get("transitions").is_none());

        let restored = project(
            &mut host,
            fresh,
            json!({
                "action":"restoreVersion","id":"1","operation":format!("{:032x}",7_u128),
                "source":first,"head":head,"page":window()
            }),
        );
        assert_eq!(restored["kind"], "restored");
        assert_eq!(restored["reply"]["result"], "done");
        let working = &restored["page"];
        assert_eq!(pair(working), (from, to));
        assert_eq!(working["project"]["dirty"], true);
        assert_link(working, 0, 0, 1, "shiftSlide");
        let undo = done(&mut host, &submit(working, 8, json!({"do":"undo"})));
        assert_eq!(undo["page"]["score"]["parts"], fresh["score"]["parts"]);
        assert_eq!(undo["page"]["project"]["dirty"], false);
        let redo = done(&mut host, &submit(&undo["page"], 9, json!({"do":"redo"})));
        assert_eq!(redo["page"]["score"]["parts"], working["score"]["parts"]);
        assert_eq!(redo["page"]["project"]["dirty"], true);
    }

    #[test]
    fn a_cross_bar_restore_projects_the_clipped_pair_with_reopened_names() {
        let library = Library::new("cross-bar");
        let mut host = library.host(1);
        let blank = ok(
            &mut host,
            &json!({"call":"open","score":"guitarDuo","page":at_window(16,2)}),
        );
        let across = |page: &Json, op, edits| {
            let mut request = edit(page, op, edits);
            request["page"] = at_window(16, 2);
            request
        };
        let written = done(
            &mut host,
            &across(
                &blank,
                1,
                vec![fret(&blank, 0, "3", 1, 0), fret(&blank, 1, "0", 1, 3)],
            ),
        );
        let page = &written["page"];
        let from = &tone(page, 0, 3, 1)["note"];
        let to = &tone(page, 1, 0, 1)["note"];
        let linked = done(
            &mut host,
            &across(page, 2, vec![transition(from, to, "shiftSlide")]),
        );
        let first = save(&mut host, &linked["page"], 3);
        let replaced = done(
            &mut host,
            &across(&linked["page"], 4, vec![transition(from, to, "hammerOn")]),
        );
        let head = save(&mut host, &replaced["page"], 5);
        drop(host);

        let mut host = library.host(2);
        let launcher = open(&mut host);
        let opened = project(&mut host, &launcher, json!({"action":"open","id":"1"}));
        assert_eq!(opened["page"]["score"]["measures"][15]["number"], 16);
        let fresh = read(&mut host, &opened["page"], at_window(16, 1));
        let attack = tone(&fresh, 0, 3, 1);
        let partner = &attack["transitionTo"]["note"];
        assert_ne!(attack["note"], *from);
        assert_ne!(*partner, *to);
        assert_eq!(
            attack["transitionTo"],
            json!({"note":partner,"kind":"hammerOn","ascending":true})
        );
        assert_eq!(fresh["canUndo"], false);
        let narrow = |page: &Json, op, edits| {
            let mut request = edit(page, op, edits);
            request["page"] = at_window(16, 1);
            request
        };
        let delete = |page, op| narrow(page, op, vec![json!({"do":"deleteNote","note":partner})]);
        assert_eq!(
            call(&mut host, &delete(&fresh, 6))["error"]["reason"],
            "unknownName"
        );
        assert_eq!(read(&mut host, &fresh, at_window(16, 1)), fresh);

        let diff = project(
            &mut host,
            &fresh,
            json!({"action":"compareVersions","head":head,"before":first,"after":head}),
        );
        assert_eq!(diff["transitions"]["changed"], 1);
        let change = &diff["transitions"]["sample"][0];
        assert_eq!(change["before"], "shiftSlide");
        assert_eq!(change["after"], "hammerOn");
        for field in ["notes", "events"] {
            assert_eq!(
                diff[field],
                json!({"added":0,"removed":0,"changed":0,"omitted":0,"sample":[]})
            );
        }
        let restored = project(
            &mut host,
            &fresh,
            json!({
                "action":"restoreVersion","id":"1","operation":format!("{:032x}",6),
                "source":first,"head":head,"page":at_window(16,1),
            }),
        );
        assert_eq!(restored["kind"], "restored");
        let working = &restored["page"];
        assert_eq!(working["score"]["measures"][0]["actualLength"], "4");
        assert_eq!(tone(working, 0, 3, 1)["note"], attack["note"]);
        assert_eq!(
            tone(working, 0, 3, 1)["transitionTo"],
            json!({"note":partner,"kind":"shiftSlide","ascending":true})
        );
        assert_eq!(
            call(&mut host, &delete(working, 7))["error"]["reason"],
            "unknownName"
        );
        let mut undo = submit(working, 7, json!({"do":"undo"}));
        undo["page"] = at_window(16, 1);
        let undone = done(&mut host, &undo);
        let page = &undone["page"];
        assert_eq!(tone(page, 0, 3, 1), attack);
        assert_eq!(page["project"]["dirty"], false);

        let exact = |kind| vec![transition(&attack["note"], partner, kind)];
        let cleared = done(&mut host, &narrow(page, 8, exact("off")));
        let page = &cleared["page"];
        assert_eq!(page["caret"], fresh["caret"]);
        assert!(tone(page, 0, 3, 1).get("transitionTo").is_none());
        assert_eq!(tone(page, 0, 3, 1)["transitionCandidate"]["note"], *partner);
        assert_eq!(
            call(&mut host, &delete(page, 9))["error"]["reason"],
            "unknownName"
        );
        let joined = done(&mut host, &narrow(page, 9, exact("legatoSlide")));
        let active = read(&mut host, &joined["page"], at_window(16, 2));
        assert_eq!(tone(&active, 1, 0, 1)["note"], *partner);
        assert_eq!(
            tone(&active, 1, 0, 1)["transitionFrom"],
            json!({"note":attack["note"],"kind":"legatoSlide"})
        );
        let deleted = done(&mut host, &delete(&active, 10));
        assert!(
            tone(&deleted["page"], 0, 3, 1)
                .get("transitionTo")
                .is_none()
        );
    }
}
