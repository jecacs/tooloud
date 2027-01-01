use librecompose_desktop_session::{Host, SubmitCall};
use serde_json::{Value as Json, json};

fn call(host: &mut Host, request: Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn ok(host: &mut Host, request: Json) -> Json {
    let answer = call(host, request);
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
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
    json!({"first":1,"count":8,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host, score: &str, id: u128) -> Json {
    ok(
        host,
        json!({"call":"open","score":score,"documentOperation":operation(id),"page":window()}),
    )
}

fn read(host: &mut Host, page: &Json) -> Json {
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":window()}),
    )
}

fn submit(page: &Json, id: u128, action: Json) -> Json {
    json!({
        "call":"submit",
        "intent":{
            "session":page["score"]["session"],
            "expected":page["score"]["revision"],
            "operation":operation(id),
            "action":action
        },
        "page":window()
    })
}

fn beats(page: &Json, id: u128, passage: Json) -> Json {
    submit(page, id, json!({"do":"beats","passage":passage}))
}

fn bar(page: &Json) -> Json {
    bar_at(page, 1)
}

fn bar_at(page: &Json, number: usize) -> Json {
    json!({"measure":page["score"]["measures"][number - 1]["measure"],"number":number})
}

fn at(page: &Json, onset: &str) -> Json {
    json!({
        "part":page["score"]["parts"][0]["part"],
        "staff":page["staff"],
        "voice":1,
        "bar":bar(page),
        "onset":onset
    })
}

fn cell<'a>(page: &'a Json, onset: &str) -> &'a Json {
    cell_at(page, 1, onset)
}

fn cell_at<'a>(page: &'a Json, number: usize, onset: &str) -> &'a Json {
    page["score"]["parts"][0]["staves"][0]["bars"][number - 1]["voices"][0]["cells"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["onset"] == onset)
        .unwrap()
}

fn range(page: &Json, onset: &str) -> Json {
    let endpoint = json!({"bar":bar(page),"onset":onset,"event":cell(page,onset)["event"]});
    json!({
        "part":page["score"]["parts"][0]["part"],
        "staff":page["staff"],
        "voice":1,
        "from":endpoint,
        "to":endpoint
    })
}

fn copy(page: &Json, id: u128, onset: &str, previous: &Json) -> Json {
    beats(
        page,
        id,
        json!({"command":"copy","range":range(page,onset),"previous":previous}),
    )
}

fn paste(page: &Json, id: u128, onset: &str, token: &Json, replace: bool) -> Json {
    beats(
        page,
        id,
        json!({"command":"paste","at":at(page,onset),"clipboard":token,"replace":replace}),
    )
}

fn put(host: &mut Host, page: &Json, id: u128, onset: &str, fret: u8) -> Json {
    done(
        host,
        submit(
            page,
            id,
            json!({"do":"edit","edits":[{
                "do":"insertFret",
                "at":{"staff":page["staff"],"voice":1,"measure":bar(page)["measure"],"onset":onset},
                "value":{"base":"quarter","dots":0},
                "stop":{"string":1,"fret":fret}
            }]}),
        ),
    )["page"]
        .clone()
}

#[test]
fn copies_one_written_attack_across_tabs_at_the_same_revision() {
    let host = &mut Host::default();
    let a = open(host, "guitar", 1);
    let b = open(host, "guitar", 2);
    let a = put(host, &a, 10, "0", 3);
    let b = done(
        host,
        submit(
            &b,
            10,
            json!({"do":"edit","edits":[{
                "do":"setSongMetadata","title":"Passage target","artist":"","author":""
            }]}),
        ),
    )["page"]
        .clone();
    assert_ne!(a["score"]["session"], b["score"]["session"]);
    assert_eq!(a["score"]["revision"], b["score"]["revision"]);
    assert_eq!(cell(&b, "0")["kind"], "space");
    let copied = done(host, copy(&a, 11, "0", &Json::Null));
    assert_eq!(copied["reply"]["change"]["kind"], "unchanged");
    assert_eq!(copied["page"], a);
    let token = token(&a, 11);
    assert_eq!(copied["beatClipboard"], json!({"token":token,"count":1}));
    let pasted = done(host, paste(&b, 11, "0", &token, false));
    assert_eq!(pasted["reply"]["change"]["kind"], "edited");
    assert_eq!(pasted["beatClipboard"], copied["beatClipboard"]);
    let b_after = &pasted["page"];
    assert_eq!(cell(b_after, "0")["notes"][0]["midi"], 67);
    assert_eq!(cell(b_after, "2"), cell(&b, "2"));
    assert_eq!(b_after["songMetadata"], b["songMetadata"]);
    assert_ne!(cell(b_after, "0")["event"], cell(&a, "0")["event"]);
    assert_ne!(
        cell(b_after, "0")["notes"][0]["note"],
        cell(&a, "0")["notes"][0]["note"]
    );
    assert_eq!(read(host, &a), a);
    assert_eq!(read(host, &b), *b_after);
}

fn token(page: &Json, id: u128) -> Json {
    json!(format!(
        "{}:{}",
        page["score"]["session"].as_str().unwrap(),
        operation(id)
    ))
}

fn cut(page: &Json, id: u128, onset: &str, previous: &Json) -> Json {
    beats(
        page,
        id,
        json!({"command":"cut","range":range(page,onset),"previous":previous}),
    )
}

fn refusal(host: &mut Host, request: Json) -> Json {
    let answer = ok(host, request);
    assert_eq!(answer["reply"]["result"], "refused", "{answer}");
    assert!(
        !answer["reply"]["refusal"]["message"]
            .as_str()
            .unwrap()
            .is_empty(),
        "{answer}"
    );
    answer
}

fn refused(host: &mut Host, request: Json, reason: &str) -> Json {
    let answer = refusal(host, request);
    assert_eq!(answer["reply"]["refusal"]["reason"], reason, "{answer}");
    answer
}

fn error(host: &mut Host, request: Json, reason: &str) {
    let action = request["intent"]["action"].clone();
    let answer = call(host, request);
    assert_eq!(
        answer["error"]["reason"], reason,
        "{action}: {}",
        answer["error"]
    );
}

fn project(page: &Json, mut action: Json) -> Json {
    action["call"] = json!("project");
    action["session"] = page["score"]["session"].clone();
    action["revision"] = page["score"]["revision"].clone();
    action
}

fn close(page: &Json, id: u128, discard: bool) -> Json {
    project(
        page,
        json!({"action":"closeProject","operation":operation(id),"discard":discard}),
    )
}

fn bar_copy(page: &Json, id: u128) -> Json {
    submit(
        page,
        id,
        json!({"do":"bars","command":"copy","from":bar(page),"to":bar(page)}),
    )
}

#[test]
fn a_single_document_uses_the_same_beat_clipboard_protocol() {
    let host = &mut Host::default();
    let page = ok(
        host,
        json!({"call":"open","score":"guitar","page":window()}),
    );
    let page = put(host, &page, 10, "0", 3);
    let copied = done(host, copy(&page, 11, "0", &Json::Null));
    assert_eq!(copied["page"], page);
    let pasted = done(host, paste(&page, 12, "1", &token(&page, 11), false));
    assert_eq!(pasted["beatClipboard"], copied["beatClipboard"]);
    let paste_cell = cell(&pasted["page"], "1");
    assert_eq!(paste_cell["notes"][0]["midi"], 67);
    let mut original = cell(&page, "0").clone();
    original["notes"][0]["tieCandidate"] = paste_cell["notes"][0]["note"].clone();
    assert_eq!(cell(&pasted["page"], "0"), &original);
}

#[test]
fn clearing_beats_keeps_the_window_passage_and_local_bar_clips_separate() {
    let host = &mut Host::default();
    let a = open(host, "guitar", 1);
    let b = open(host, "guitar", 2);
    let a = put(host, &a, 10, "0", 3);
    let a = put(host, &a, 11, "1", 6);
    let bar_clip = done(host, bar_copy(&a, 12))["page"]["clipboard"].clone();
    let beat_clip = done(host, copy(&a, 13, "0", &Json::Null))["beatClipboard"].clone();
    let conflict = refused(host, bar_copy(&a, 13), "operationConflict");
    assert_eq!(conflict["page"]["clipboard"], bar_clip);
    assert!(conflict.get("beatClipboard").is_none());
    let cleared = done(
        host,
        beats(&a, 14, json!({"command":"clear","range":range(&a,"0")})),
    );
    assert_eq!(cleared["reply"]["change"]["kind"], "edited");
    assert_eq!(cleared["beatClipboard"], beat_clip);
    let cleared = &cleared["page"];
    assert_eq!(cleared["clipboard"], bar_clip);
    assert_eq!(cell(cleared, "0")["kind"], "rest");
    assert_eq!(cell(cleared, "1"), cell(&a, "1"));
    assert_eq!(read(host, &b), b);

    let destination = bar_at(cleared, 2);
    let paste_bars = |page, id, bar| {
        submit(
            page,
            id,
            json!({
                "do":"bars","command":"paste","from":bar,"to":bar,"clipboard":bar_clip["token"]
            }),
        )
    };
    let cross_tab = refused(host, paste_bars(&b, 12, bar(&b)), "clipboardUnavailable");
    assert!(cross_tab.get("beatClipboard").is_none());
    assert_eq!(cross_tab["page"], b);

    let pasted_bar = done(host, paste_bars(cleared, 15, destination));
    assert!(pasted_bar.get("beatClipboard").is_none());
    assert_eq!(pasted_bar["page"]["clipboard"], bar_clip);
    let latest_a = read(host, &a);
    assert_eq!(cell(&latest_a, "0")["kind"], "rest");
    assert_eq!(cell_at(&latest_a, 2, "0")["notes"][0]["midi"], 67);
    assert_eq!(cell_at(&latest_a, 2, "1")["notes"][0]["midi"], 70);

    let pasted_beat = done(host, paste(&b, 12, "0", &beat_clip["token"], false));
    assert_eq!(pasted_beat["beatClipboard"], beat_clip);
    assert!(pasted_beat["page"].get("clipboard").is_none());
    assert_eq!(cell(&pasted_beat["page"], "0")["notes"][0]["midi"], 67);
    assert_eq!(cell(&pasted_beat["page"], "1")["kind"], "space");
    assert_eq!(read(host, &a), latest_a);
}

#[test]
fn cut_is_atomic_and_copy_and_cut_replays_keep_the_newer_window_slot() {
    let host = &mut Host::default();
    let a = open(host, "guitar", 1);
    let b = open(host, "guitar", 2);
    let a = put(host, &a, 10, "0", 3);
    let a = put(host, &a, 11, "1", 5);
    let b = put(host, &b, 10, "0", 7);
    let copy_a = copy(&a, 12, "0", &Json::Null);
    let first = done(host, copy_a.clone());
    let first_token = token(&a, 12);
    let tied = done(host, submit(&a, 13, json!({"do":"edit","edits":[{
        "do":"changeFret","note":cell(&a,"1")["notes"][0]["note"],"stop":{"string":1,"fret":3}
    }]})))["page"].clone();
    let tied = done(
        host,
        submit(
            &tied,
            14,
            json!({"do":"edit","edits":[{
                "do":"setTie","from":cell(&tied,"0")["notes"][0]["note"],
                "to":cell(&tied,"1")["notes"][0]["note"],"enabled":true
            }]}),
        ),
    )["page"]
        .clone();
    let refused_cut = refusal(host, cut(&tied, 15, "0", &first_token));
    assert_eq!(refused_cut["page"], tied);
    assert_eq!(refused_cut["beatClipboard"], first["beatClipboard"]);
    assert_eq!(read(host, &b), b);

    let a = done(host, submit(&tied, 16, json!({"do":"undo"})))["page"].clone();
    let stale_cut = refused(host, cut(&a, 15, "0", &Json::Null), "beatClipboardChanged");
    assert_eq!(stale_cut["page"], a);
    let cut_a = cut(&a, 15, "0", &first_token);
    let cut_out = done(host, cut_a.clone());
    assert_eq!(cut_out["reply"]["change"]["kind"], "edited");
    let a_after = &cut_out["page"];
    assert_eq!(
        a_after["score"]["revision"],
        (a["score"]["revision"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            + 1)
        .to_string()
    );
    assert_eq!(cell(a_after, "0")["kind"], "rest");
    assert_eq!(cell(a_after, "0")["value"], cell(&a, "0")["value"]);
    assert_eq!(cell(a_after, "1"), cell(&a, "1"));
    assert_eq!(
        cut_out["beatClipboard"],
        json!({"token":token(&a,15),"count":1})
    );
    assert_eq!(read(host, &a), *a_after);
    assert_eq!(read(host, &b), b);

    let newer = done(host, copy(&b, 15, "0", &token(&a, 15)));
    assert_eq!(
        newer["beatClipboard"],
        json!({"token":token(&b,15),"count":1})
    );
    assert_eq!(newer["page"], b);
    for (request, original) in [(copy_a, first), (cut_a.clone(), cut_out.clone())] {
        let replayed = done(host, request);
        assert_eq!(replayed["reply"], original["reply"]);
        assert_eq!(replayed["beatClipboard"], newer["beatClipboard"]);
        assert_eq!(replayed["page"], *a_after);
    }
    let mut conflicting = cut_a;
    conflicting["intent"]["action"]["passage"]["previous"] = Json::Null;
    let conflict = refused(host, conflicting, "operationConflict");
    assert_eq!(conflict["page"], *a_after);
    assert_eq!(conflict["beatClipboard"], newer["beatClipboard"]);
    assert_eq!(read(host, &b), b);

    let undo = done(host, submit(a_after, 17, json!({"do":"undo"})));
    assert_eq!(undo["reply"]["change"]["kind"], "undone");
    assert_eq!(cell(&undo["page"], "0"), cell(&a, "0"));
    assert_eq!(cell(&undo["page"], "1"), cell(&a, "1"));
    assert_eq!(read(host, &b), b);
}

#[test]
fn clipboard_survives_source_close_and_target_only_undo_redo() {
    let mut host = Host::default();
    let a = open(&mut host, "guitar", 1);
    let b = open(&mut host, "guitar", 2);
    let a = put(&mut host, &a, 10, "0", 3);
    let bar_copied = done(&mut host, bar_copy(&a, 11));
    assert!(bar_copied.get("beatClipboard").is_none());
    assert_eq!(bar_copied["page"]["clipboard"]["count"], 1);
    let copied = done(&mut host, copy(&a, 12, "0", &Json::Null));
    assert_eq!(copied["page"], bar_copied["page"]);
    let token = token(&a, 12);

    let first = done(&mut host, paste(&b, 12, "0", &token, false));
    assert_eq!(first["page"]["scratchDirty"], true);
    assert!(first["page"].get("clipboard").is_none());
    assert_eq!(read(&mut host, &a), copied["page"]);

    let undo = done(&mut host, submit(&first["page"], 13, json!({"do":"undo"})));
    assert_eq!(undo["reply"]["change"]["kind"], "undone");
    assert_eq!(undo["page"]["score"]["parts"], b["score"]["parts"]);
    assert_eq!(undo["page"]["scratchDirty"], false);
    assert_eq!(undo["page"]["canUndo"], false);
    assert_eq!(read(&mut host, &a), copied["page"]);
    let redo = done(&mut host, submit(&undo["page"], 14, json!({"do":"redo"})));
    assert_eq!(redo["reply"]["change"]["kind"], "redone");
    assert_eq!(
        redo["page"]["score"]["parts"],
        first["page"]["score"]["parts"]
    );
    assert_eq!(redo["page"]["scratchDirty"], true);

    assert_eq!(ok(&mut host, close(&a, 20, true))["kind"], "closed");
    error(&mut host, copy(&a, 12, "0", &Json::Null), "closedSession");
    let repeated = done(&mut host, paste(&redo["page"], 15, "1", &token, false));
    assert_eq!(repeated["beatClipboard"], copied["beatClipboard"]);
    assert_eq!(cell(&repeated["page"], "0")["notes"][0]["midi"], 67);
    assert_eq!(cell(&repeated["page"], "1")["notes"][0]["midi"], 67);
    assert_ne!(
        cell(&repeated["page"], "0")["event"],
        cell(&repeated["page"], "1")["event"]
    );
    assert_eq!(read(&mut host, &b), repeated["page"]);
    assert_eq!(repeated["page"]["scratchDirty"], true);

    let another_host = &mut Host::default();
    let other = open(another_host, "guitar", 1);
    let blocked = refused(
        another_host,
        paste(&other, 12, "0", &token, false),
        "beatClipboardChanged",
    );
    assert!(blocked.get("beatClipboard").is_none());
    assert_eq!(blocked["page"], other);
}

#[test]
fn replacement_is_checked_again_after_the_revision_or_slot_changes() {
    let host = &mut Host::default();
    let a = open(host, "guitar", 1);
    let b = open(host, "guitar", 2);
    let a = put(host, &a, 10, "0", 3);
    let a = put(host, &a, 11, "1", 9);
    let b = put(host, &b, 10, "1", 7);
    let b = done(
        host,
        submit(
            &b,
            11,
            json!({"do":"edit","edits":[{
                "do":"insertRest",
                "at":{"staff":b["staff"],"voice":1,"measure":bar(&b)["measure"],"onset":"0"},
                "value":{"base":"quarter","dots":0}
            }]}),
        ),
    )["page"]
        .clone();
    let copied = done(host, copy(&a, 12, "0", &Json::Null));
    let old_token = token(&a, 12);
    let mut candidate = paste(&b, 12, "0", &old_token, false);
    candidate["intent"]["action"]["passage"]["range"] = range(&b, "0");
    let preview = refused(host, candidate.clone(), "beatReplacementRequired");
    assert_eq!(preview["page"], b);
    assert_eq!(preview["beatClipboard"], copied["beatClipboard"]);
    assert_eq!(cell(&preview["page"], "0")["kind"], "rest");
    assert_eq!(read(host, &a), a);

    let updated_b = put(host, &b, 13, "2", 5);
    let mut retry = candidate;
    retry["intent"]["action"]["passage"]["replace"] = json!(true);
    retry["intent"]["operation"] = json!(operation(14));
    let stale = ok(host, retry);
    assert_eq!(
        stale["reply"],
        json!({"result":"stale","current":updated_b["score"]["revision"]})
    );
    assert_eq!(stale["page"], updated_b);
    assert_eq!(stale["beatClipboard"], copied["beatClipboard"]);

    let newer = done(host, copy(&a, 15, "1", &old_token));
    let blocked = refused(
        host,
        paste(&updated_b, 14, "0", &old_token, true),
        "beatClipboardChanged",
    );
    assert_eq!(blocked["page"], updated_b);
    assert_eq!(blocked["beatClipboard"], newer["beatClipboard"]);

    let new_token = token(&a, 15);
    let mut preview = paste(&updated_b, 14, "0", &new_token, false);
    preview["intent"]["action"]["passage"]["range"] = range(&updated_b, "0");
    refused(host, preview.clone(), "beatReplacementRequired");
    let mut confirmed = preview;
    confirmed["intent"]["operation"] = json!(operation(16));
    confirmed["intent"]["action"]["passage"]["replace"] = json!(true);
    let result = done(host, confirmed);
    assert_eq!(result["beatClipboard"], newer["beatClipboard"]);
    assert_eq!(cell(&result["page"], "0")["notes"][0]["midi"], 73);
    assert_eq!(cell(&result["page"], "1"), cell(&updated_b, "1"));
    assert_eq!(cell(&result["page"], "2"), cell(&updated_b, "2"));
    assert_eq!(read(host, &a), a);
}

#[test]
fn forged_and_incompatible_targets_cannot_change_music_or_clipboards() {
    let host = &mut Host::default();
    let a = open(host, "guitar", 1);
    let b = open(host, "guitar", 2);
    let incompatible = open(host, "electricGuitar7", 3);
    let a = put(host, &a, 10, "0", 3);
    let b = put(host, &b, 10, "0", 5);
    let copied = done(host, copy(&a, 11, "0", &Json::Null));
    let token = token(&a, 11);

    let foreign = beats(
        &b,
        11,
        json!({"command":"cut","range":range(&a,"0"),"previous":token}),
    );
    let overlap = paste(&b, 11, "1/2", &token, true);
    let mut false_ordinal = paste(&b, 11, "1", &token, true);
    false_ordinal["intent"]["action"]["passage"]["at"]["bar"]["number"] = json!(2);
    let mut bad_scope = paste(&b, 11, "1", &token, true);
    bad_scope["intent"]["action"]["passage"]["at"]["voice"] = json!(2);
    for invalid in [foreign, overlap, false_ordinal, bad_scope] {
        let denied = refusal(host, invalid);
        assert_eq!(denied["page"], b);
        assert_eq!(denied["beatClipboard"], copied["beatClipboard"]);
    }
    let incompatible_paste = refusal(host, paste(&incompatible, 11, "0", &token, true));
    assert_eq!(incompatible_paste["page"], incompatible);
    assert_eq!(incompatible_paste["beatClipboard"], copied["beatClipboard"]);
    assert_eq!(read(host, &a), a);
    assert_eq!(read(host, &b), b);
}

#[test]
fn beat_actions_require_exact_object_fields_and_types() {
    let host = &mut Host::default();
    let a = open(host, "guitar", 1);
    let a = put(host, &a, 10, "0", 3);
    let original = copy(&a, 11, "0", &Json::Null);
    for (pointer, invalid) in [
        ("/intent/action", json!(["beats", {"command":"copy"}])),
        ("/intent/action/do", json!(2)),
        ("/intent/action/passage", json!(["copy"])),
        ("/intent/action/passage/command", json!(0)),
        ("/intent/action/passage/range/from/bar/number", json!("1")),
        ("/intent/action/passage/range/from/onset", json!(0)),
        ("/intent/action/passage/previous", json!(false)),
    ] {
        let mut malformed = original.clone();
        *malformed.pointer_mut(pointer).unwrap() = invalid;
        error(host, malformed, "badCall");
    }
    let mut mixed = original.clone();
    mixed["intent"]["action"]["edits"] = json!([]);
    error(host, mixed, "badCall");
    let mut omitted = original.clone();
    omitted["intent"]["action"]["passage"]
        .as_object_mut()
        .unwrap()
        .remove("previous");
    error(host, omitted, "badCall");
    let mut null_range = paste(&a, 11, "1", &token(&a, 11), false);
    null_range["intent"]["action"]["passage"]["range"] = Json::Null;
    error(host, null_range, "badCall");
    for technique in [json!(0), json!({"setLetRing":null})] {
        let positional_technique = beats(
            &a,
            11,
            json!({"command":"technique","range":range(&a,"0"),"technique":technique,"enabled":true}),
        );
        error(host, positional_technique, "badCall");
    }
    assert_eq!(read(host, &a), a);
    let good = done(host, original);
    assert_eq!(good["page"], a);
    assert_eq!(
        good["beatClipboard"],
        json!({"token":token(&a,11),"count":1})
    );
}

#[test]
fn malformed_history_requests_cannot_undo_or_redo() {
    let host = &mut Host::default();
    let a = open(host, "guitar", 1);
    let a = put(host, &a, 10, "0", 3);
    let selection = range(&a, "0");
    let passage = json!({"command":"clear","range":selection});
    let mut misplaced = submit(&a, 11, json!({"do":"undo"}));
    misplaced["intent"]["range"] = selection.clone();
    error(host, misplaced, "badCall");
    let mut mixed_call = submit(&a, 11, json!({"do":"undo"}));
    mixed_call["range"] = selection.clone();
    error(host, mixed_call, "badCall");
    let mut positional = submit(&a, 11, json!({"do":"undo"}));
    let intent = &positional["intent"];
    positional["intent"] = json!([
        intent["session"],
        intent["expected"],
        intent["operation"],
        intent["action"]
    ]);
    error(host, positional, "badCall");
    error(
        host,
        submit(&a, 11, json!({"do":"undo","passage":passage})),
        "badCall",
    );
    error(
        host,
        submit(&a, 11, json!({"do":"undo","range":selection})),
        "badCall",
    );
    assert_eq!(read(host, &a), a);

    let undone = done(host, submit(&a, 11, json!({"do":"undo"})))["page"].clone();
    assert_eq!(cell(&undone, "0")["kind"], "space");
    assert_eq!(undone["canRedo"], true);
    error(
        host,
        submit(&undone, 12, json!({"do":"redo","passage":passage})),
        "badCall",
    );
    error(
        host,
        submit(&undone, 12, json!({"do":"redo","edits":[]})),
        "badCall",
    );
    assert_eq!(read(host, &undone), undone);
    let redone = done(host, submit(&undone, 12, json!({"do":"redo"})));
    assert_eq!(cell(&redone["page"], "0"), cell(&a, "0"));
}

#[test]
fn malformed_submit_pages_cannot_change_music_history_or_clipboards() {
    let host = &mut Host::default();
    let page = open(host, "guitar", 1);
    let page = put(host, &page, 10, "0", 3);
    let page = put(host, &page, 11, "1", 4);
    let page = done(host, bar_copy(&page, 12))["page"].clone();
    let original_copy = copy(&page, 13, "0", &Json::Null);
    let slot = done(host, original_copy.clone())["beatClipboard"].clone();
    let new_copy = copy(&page, 14, "1", &slot["token"]);
    let clear = beats(
        &page,
        15,
        json!({"command":"clear","range":range(&page,"0")}),
    );
    let undo = submit(&page, 16, json!({"do":"undo"}));
    let malformed_pages = [
        (
            &clear,
            json!([1, 8, {"base":"quarter","dots":0}, null, 1, null]),
        ),
        (
            &new_copy,
            json!({"first":1,"count":8,"voice":1,"step":["quarter",0,null]}),
        ),
        (
            &new_copy,
            json!({"first":1,"count":8,"voice":1,"step":{"base":2,"dots":0}}),
        ),
        (
            &new_copy,
            json!({"first":1,"count":8,"voice":1,"step":{"base":"eighth","dots":0,"tuplet":[3,2]}}),
        ),
        (
            &new_copy,
            json!({"first":1,"count":8,"voice":1,"step":{"base":"eighth","dots":0,"tuplet":{"actual":3,"normal":2,"ratio":"3:2"}}}),
        ),
        (
            &clear,
            json!({"first":1,"count":8,"voice":1,"step":{"base":"quarter","dots":0,"passage":{}}}),
        ),
        (
            &undo,
            json!({"first":1,"count":8,"voice":1,"step":{"base":"quarter","dots":0},"range":{}}),
        ),
        (
            &undo,
            json!({"first":1,"count":8,"voice":1,"step":{"base":"quarter","dots":0},"caret":[1,"first"]}),
        ),
        (
            &undo,
            json!({"first":1,"count":8,"voice":1,"step":{"base":"quarter","dots":0},"caret":{"measure":bar(&page)["measure"],"number":1,"onset":"0"}}),
        ),
        (
            &undo,
            json!({"first":1,"count":8,"voice":1,"step":{"base":"quarter","dots":0},"caret":{"number":1,"onset":0}}),
        ),
    ];
    for (good, bad_page) in malformed_pages {
        let mut malformed = good.clone();
        malformed["page"] = bad_page.clone();
        error(host, malformed, "badCall");
        let typed = json!({"intent":good["intent"],"page":bad_page});
        assert!(serde_json::from_value::<SubmitCall>(typed).is_err());
        assert_eq!(read(host, &page), page);
        assert_eq!(done(host, original_copy.clone())["beatClipboard"], slot);
    }

    // Both genuine caret forms and omitted or null optional fields also decode at the native boundary.
    for (step, staff, caret) in [
        (window()["step"].clone(), Json::Null, Json::Null),
        (
            json!({"base":"eighth","dots":0,"tuplet":{"actual":3,"normal":2}}),
            page["staff"].clone(),
            json!({"number":1,"onset":"last"}),
        ),
        (
            json!({"base":"quarter","dots":0,"tuplet":null}),
            page["staff"].clone(),
            json!({"measure":bar(&page)["measure"],"onset":"0"}),
        ),
    ] {
        let typed = json!({"intent":new_copy["intent"],"page":{
            "first":1,"count":8,"voice":1,"step":step,"staff":staff,"caret":caret
        }});
        assert!(serde_json::from_value::<SubmitCall>(typed).is_ok());
    }
    let copied = done(host, new_copy);
    assert_eq!(copied["page"], page);
    assert_eq!(copied["beatClipboard"]["token"], token(&page, 14));
    let cleared = done(host, clear);
    let changed = &cleared["page"];
    assert_eq!(cell(changed, "0")["kind"], "rest");
    assert_eq!(cell(changed, "1"), cell(&page, "1"));
    assert_eq!(changed["clipboard"], page["clipboard"]);
    assert_eq!(cleared["beatClipboard"], copied["beatClipboard"]);
    let undone = done(host, submit(changed, 16, json!({"do":"undo"})))["page"].clone();
    assert_eq!(cell(&undone, "0"), cell(&page, "0"));
    assert_eq!(undone["canRedo"], true);
    let redo = submit(&undone, 17, json!({"do":"redo"}));
    let mut malformed = redo.clone();
    malformed["page"]["step"]["tuplet"] = json!({"actual":3,"normal":2,"range":{}});
    error(host, malformed, "badCall");
    assert_eq!(read(host, &undone), undone);
    let redone = done(host, redo);
    assert_eq!(cell(&redone["page"], "0"), cell(changed, "0"));
    assert_eq!(redone["page"]["clipboard"], page["clipboard"]);
}

#[test]
fn typed_submit_call_requires_a_named_outer_object() {
    let host = &mut Host::default();
    let page = open(host, "guitar", 1);
    let page = put(host, &page, 10, "0", 3);
    let undo = submit(&page, 11, json!({"do":"undo"}));
    let positional = json!([undo["intent"], undo["page"]]);
    assert!(serde_json::from_value::<SubmitCall>(positional).is_err());
    let named = json!({"intent":undo["intent"],"page":undo["page"]});
    assert!(serde_json::from_value::<SubmitCall>(named).is_ok());
    let applied = done(host, undo.clone());
    assert_eq!(applied["reply"]["change"]["kind"], "undone");
    assert_eq!(applied["page"]["score"]["revision"], "2");
    assert_eq!(cell(&applied["page"], "0")["kind"], "space");
    assert_eq!(done(host, undo), applied);
}

#[test]
fn long_ranges_clear_or_mark_the_sounding_event_without_charging_old_rests() {
    let host = &mut Host::default();
    let page = open(host, "guitarDuo", 1);
    let mut view = window();
    view["count"] = json!(16);
    let with_view = |mut call: Json| {
        call["page"] = view.clone();
        call
    };
    let mut page = ok(
        host,
        with_view(json!({
            "call":"read","session":page["score"]["session"]
        })),
    );
    let mut edits = Vec::new();
    for beat in 0..258 {
        let bar = beat / 32 + 2;
        let onset = librecompose_project_core::Rational::new((beat % 32) as i64, 8)
            .unwrap()
            .to_string();
        let at = json!({"measure":bar_at(&page,bar)["measure"],"onset":onset,"staff":page["staff"],"voice":1});
        let mut edit = json!({"do":"insertRest","at":at,"value":{"base":"thirtySecond","dots":0}});
        if beat == 0 || beat == 257 {
            edit["do"] = json!("insertFret");
            edit["stop"] = json!({"string":1,"fret":if beat == 0 { 3 } else { 7 }});
        }
        edits.push(edit);
    }
    let mut operation = 10;
    for batch in edits.chunks(32) {
        page = done(
            host,
            with_view(submit(&page, operation, json!({"do":"edit","edits":batch}))),
        )["page"]
            .clone();
        operation += 1;
    }
    let endpoint = |bar, onset| json!({"bar":bar_at(&page,bar),"onset":onset,"event":cell_at(&page,bar,onset)["event"]});
    let selection = |from: Json, to: Json| json!({"part":page["score"]["parts"][0]["part"],"staff":page["staff"],"voice":1,"from":from,"to":to});
    let left = endpoint(2, "0");
    let end_256 = endpoint(9, "31/8");
    let end_257 = endpoint(10, "0");
    let rest_only = selection(endpoint(2, "1/8"), end_257.clone());
    let attempt = |page: &Json, id, action| with_view(beats(page, id, action));
    let copied = done(
        host,
        attempt(
            &page,
            200,
            json!({
                "command":"copy","range":selection(left.clone(),end_256.clone()),"previous":null
            }),
        ),
    );
    let clip = &copied["beatClipboard"];
    assert_eq!(clip["count"], 256);
    let mut current = page.clone();
    for (first, last) in [
        (left.clone(), end_256.clone()),
        (end_256, left.clone()),
        (left.clone(), end_257.clone()),
        (end_257, left),
    ] {
        let selected = selection(first, last);
        for command in ["technique", "clear"] {
            operation += 5;
            let mut action = json!({"command":command,"range":selected});
            if command == "technique" {
                action["technique"] = json!("setPalmMute");
                action["enabled"] = json!(true);
            }
            let changed = done(host, attempt(&current, operation, action));
            let edited = &changed["page"];
            assert_ne!(edited["score"]["revision"], current["score"]["revision"]);
            assert_eq!(changed["beatClipboard"], *clip);
            for bar in 1..=16 {
                let cells = |snapshot: &Json| -> Json {
                    snapshot["score"]["parts"][0]["staves"][0]["bars"][bar - 1]["voices"][0]["cells"].clone()
                };
                let before_cells = cells(&current);
                let after_cells = cells(edited);
                if bar == 2 {
                    assert_eq!(
                        &after_cells.as_array().unwrap()[1..],
                        &before_cells.as_array().unwrap()[1..]
                    );
                    if command == "technique" {
                        assert_eq!(after_cells[0]["event"], before_cells[0]["event"]);
                        assert_eq!(
                            after_cells[0]["notes"][0]["note"],
                            before_cells[0]["notes"][0]["note"]
                        );
                        assert_eq!(after_cells[0]["notes"][0]["palmMute"], true);
                    } else {
                        assert_eq!(after_cells[0]["kind"], "rest");
                        assert_eq!(after_cells[0]["value"], before_cells[0]["value"]);
                    }
                } else {
                    assert_eq!(after_cells, before_cells);
                }
            }
            assert_eq!(edited["score"]["parts"][1], current["score"]["parts"][1]);
            let undone = done(
                host,
                with_view(submit(edited, operation + 1, json!({"do":"undo"}))),
            )["page"]
                .clone();
            assert_eq!(undone["score"]["parts"], current["score"]["parts"]);
            let redone = done(
                host,
                with_view(submit(&undone, operation + 2, json!({"do":"redo"}))),
            )["page"]
                .clone();
            assert_eq!(redone["score"]["parts"], edited["score"]["parts"]);
            current = done(
                host,
                with_view(submit(&redone, operation + 3, json!({"do":"undo"}))),
            )["page"]
                .clone();
            assert_eq!(current["score"]["parts"], page["score"]["parts"]);
        }
    }
    // Undo reveals its restored edit location. Read using the same view as the refusals below.
    current = ok(
        host,
        with_view(json!({
            "call":"read","session":current["score"]["session"]
        })),
    );
    let long = selection(endpoint(10, "0"), endpoint(2, "0"));
    for command in ["copy", "cut"] {
        let refusal = refused(
            host,
            attempt(
                &current,
                operation + 4,
                json!({
                    "command":command,"range":long,"previous":clip["token"]
                }),
            ),
            "beatPassageLimit",
        );
        assert_eq!(refusal["page"], current);
        assert_eq!(refusal["beatClipboard"], *clip);
    }
    for action in [
        json!({"command":"clear","range":rest_only}),
        json!({"command":"technique","range":rest_only,"technique":"setPalmMute","enabled":true}),
    ] {
        let refusal = refused(
            host,
            attempt(&current, operation + 4, action),
            "beatNoChange",
        );
        assert_eq!(refusal["page"], current);
        assert_eq!(refusal["beatClipboard"], *clip);
    }
}

#[test]
fn copied_and_cut_tuplets_keep_exact_ends_across_two_bars() {
    use librecompose_project_core::Rational;

    let host = &mut Host::default();
    let opened = open(host, "guitar", 1);
    let mut edits = Vec::new();
    for (bar, primes) in [[10007_u16, 10009, 10037], [10039, 10061, 10067]]
        .into_iter()
        .enumerate()
    {
        let ratios = primes
            .into_iter()
            .map(|p| (p, 1))
            .chain(primes.into_iter().map(|p| (p, p - 1)))
            .chain([(1, 1)]);
        let mut onset = Rational::ZERO;
        for (actual, normal) in ratios {
            let mut value = json!({"base":"quarter","dots":0});
            if actual != normal {
                value["tuplet"] = json!({"actual":actual,"normal":normal});
            }
            edits.push(json!({"do":"insertFret","at":{
                "measure":bar_at(&opened,bar + 1)["measure"],"onset":onset.to_string(),"staff":opened["staff"],"voice":1
            },"value":value,"stop":{"string":1,"fret":3}}));
            onset = onset
                .checked_add(Rational::new(normal.into(), actual.into()).unwrap())
                .unwrap();
        }
        assert_eq!(onset.to_string(), "4");
    }
    let before = done(
        host,
        submit(&opened, 10, json!({"do":"edit","edits":edits})),
    )["page"]
        .clone();
    let start = "301060655/1005306552331";
    let bars = |page: &Json| page["score"]["parts"][0]["staves"][0]["bars"].clone();
    let selected = |page: &Json| {
        let mut range = range(page, start);
        let cells = &bars(page)[1]["voices"][0]["cells"];
        range["to"] =
            json!({"bar":bar_at(page,2),"event":cells[5]["event"],"onset":cells[5]["onset"]});
        range
    };
    let copied = done(
        host,
        beats(
            &before,
            11,
            json!({
                "command":"copy","range":selected(&before),"previous":null
            }),
        ),
    );
    let clip = &copied["beatClipboard"];
    assert_eq!(clip["count"], 10);
    assert_eq!(copied["page"], before);
    let clear = done(
        host,
        beats(
            &before,
            12,
            json!({
                "command":"cut","range":selected(&before),"previous":clip["token"]
            }),
        ),
    );
    let cut = &clear["page"];
    let token = &clear["beatClipboard"]["token"];
    assert_eq!(clear["beatClipboard"]["count"], 10);
    let proposal = |id, replace| {
        beats(
            cut,
            id,
            json!({
                "command":"paste","at":at(cut,start),"range":selected(cut),"clipboard":token,"replace":replace
            }),
        )
    };
    let denied = refused(host, proposal(13, false), "beatReplacementRequired");
    assert_eq!(denied["page"], *cut);
    let placed = done(host, proposal(14, true));
    let original = bars(&before);
    let replaced = bars(&placed["page"]);
    for (bar, indices) in [(0, 3..7), (1, 0..6)] {
        for i in indices {
            let old = &original[bar]["voices"][0]["cells"][i];
            let new = &replaced[bar]["voices"][0]["cells"][i];
            assert_ne!(new["event"], old["event"]);
            assert_eq!(new["kind"], "notes");
            assert_eq!(new["value"], old["value"]);
            assert_eq!(new["onset"], old["onset"]);
        }
    }
    let undone = done(host, submit(&placed["page"], 15, json!({"do":"undo"})))["page"].clone();
    assert_eq!(undone["score"]["parts"], cut["score"]["parts"]);
    let restored = done(host, submit(&undone, 16, json!({"do":"undo"})))["page"].clone();
    assert_eq!(restored["score"]["parts"], before["score"]["parts"]);
}

#[test]
fn duplicate_submit_page_fields_remain_a_bad_call_over_stdio() {
    use std::{
        io::{BufRead, BufReader, Write},
        process::{Command, Stdio},
    };

    let mut child = Command::new(env!("CARGO_BIN_EXE_session-stdio"))
        .env_remove("TOO_LOUD_PREVIEW_LIBRARY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut answer = |request: &str| -> Json {
        writeln!(input, "{request}").unwrap();
        let mut line = String::new();
        assert_ne!(output.read_line(&mut line).unwrap(), 0);
        serde_json::from_str(&line).unwrap()
    };
    let opened = answer(&json!({"call":"open","score":"guitar","page":window()}).to_string());
    let page = &opened["ok"];
    let valid = submit(page, 10, json!({"do":"undo"})).to_string();
    let duplicate = valid.replacen(r#""first":1"#, r#""first":1,"first":1"#, 1);
    assert_ne!(duplicate, valid);
    assert_eq!(answer(&duplicate)["error"]["reason"], "badCall");
    let read = json!({"call":"read","session":page["score"]["session"],"page":window()});
    assert_eq!(answer(&read.to_string())["ok"], *page);
    assert!(answer(&valid)["ok"].is_object());
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[cfg(unix)]
mod managed {
    use super::*;
    use librecompose_project_core::{
        Capo, Event, EventId, InstrumentAssignment, LocalOffset, Measure, MeasureId,
        MeasurePosition, NoteValue, OperationId, OrdinaryLength, Part, PartId, Project, ProjectId,
        Rational, Score, Staff, StaffId, TimeSignature, Timeline, Voice, VoiceNumber, WrittenValue,
    };
    use librecompose_project_io::{SaveStart, Writer};
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn new(case: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("tooloud-passages-{}-{case}", std::process::id()));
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

    fn save(host: &mut Host, page: &Json, id: u128) -> Json {
        let saved = ok(
            host,
            project(page, json!({"action":"save","operation":operation(id)})),
        );
        assert_eq!(saved["kind"], "saved", "{saved}");
        assert_eq!(saved["project"], json!({"id":"1","dirty":false}));
        read(host, page)
    }

    fn open_managed(host: &mut Host, page: &Json) -> Json {
        let opened = ok(host, project(page, json!({"action":"open","id":"1"})));
        assert_eq!(opened["kind"], "opened");
        read(host, &opened["page"])
    }

    #[test]
    fn managed_paste_is_one_step_and_survives_save_close_and_reopen() {
        let library = Library::new("roundtrip");
        let host = &mut library.host(1);
        let a = open(host, "guitar", 1);
        let b = open(host, "guitar", 2);
        let a = put(host, &a, 10, "0", 3);
        let b = save(host, &b, 10);
        let copied = done(host, copy(&a, 11, "0", &Json::Null));
        let token = token(&a, 11);
        let conflict = refused(host, paste(&b, 10, "0", &token, false), "operationConflict");
        assert_eq!(conflict["page"], b);
        assert_eq!(conflict["beatClipboard"], copied["beatClipboard"]);

        let pasted = done(host, paste(&b, 11, "0", &token, false));
        assert_eq!(pasted["page"]["project"]["dirty"], true);
        let undone = done(host, submit(&pasted["page"], 12, json!({"do":"undo"})));
        assert_eq!(undone["page"]["score"]["parts"], b["score"]["parts"]);
        assert_eq!(undone["page"]["canUndo"], false);
        assert_eq!(undone["page"]["project"]["dirty"], false);
        let redone = done(host, submit(&undone["page"], 13, json!({"do":"redo"})));
        assert_eq!(
            redone["page"]["score"]["parts"],
            pasted["page"]["score"]["parts"]
        );
        assert_eq!(redone["page"]["project"]["dirty"], true);
        assert_eq!(read(host, &a), a);

        let saved = save(host, &redone["page"], 14);
        assert_eq!(ok(host, close(&saved, 15, false))["kind"], "closed");
        let reopened = open_managed(host, &a);
        assert_ne!(reopened["score"]["session"], saved["score"]["session"]);
        assert_eq!(reopened["project"], json!({"id":"1","dirty":false}));
        assert_eq!(reopened["canUndo"], false);
        assert_eq!(cell(&reopened, "0")["notes"][0]["midi"], 67);
        let conflicted_copy = refused(host, copy(&reopened, 11, "0", &token), "operationConflict");
        assert_eq!(conflicted_copy["page"], reopened);
        assert_eq!(conflicted_copy["beatClipboard"], copied["beatClipboard"]);
        let conflicted_paste = refused(
            host,
            paste(&reopened, 11, "1", &token, false),
            "operationConflict",
        );
        assert_eq!(conflicted_paste["page"], reopened);
        assert_eq!(conflicted_paste["beatClipboard"], copied["beatClipboard"]);
        assert_eq!(ok(host, close(&reopened, 16, false))["kind"], "closed");
        assert_eq!(read(host, &a), a);

        let restarted = &mut library.host(2);
        let anchor = open(restarted, "guitar", 1);
        let restored = open_managed(restarted, &anchor);
        assert_eq!(cell(&restored, "0")["notes"][0]["midi"], 67);
        let denied = refused(
            restarted,
            paste(&restored, 20, "1", &token, false),
            "beatClipboardChanged",
        );
        assert_eq!(denied["page"], restored);
        assert!(denied.get("beatClipboard").is_none());
    }

    #[test]
    fn failed_managed_cut_does_not_publish_its_capture() {
        let library = Library::new("unavailable");
        let host = &mut library.host(1);
        let a = open(host, "guitar", 1);
        let b = open(host, "guitar", 2);
        let a = put(host, &a, 10, "0", 3);
        let b = put(host, &b, 10, "0", 7);
        let b = save(host, &b, 11);
        let copied = done(host, copy(&a, 12, "0", &Json::Null));
        let token = token(&a, 12);

        let slot = library.0.join("1");
        let moved = library.0.join("moved");
        fs::rename(&slot, &moved).unwrap();
        let request = cut(&b, 12, "0", &token);
        error(host, request.clone(), "projectUncertain");
        error(host, request, "projectUncertain");
        assert_eq!(read(host, &b), b);
        fs::rename(&moved, &slot).unwrap();

        let pasted = done(host, paste(&a, 13, "1", &token, false));
        assert_eq!(pasted["beatClipboard"], copied["beatClipboard"]);
        assert_eq!(cell(&pasted["page"], "1")["notes"][0]["midi"], 67);
        assert_eq!(read(host, &b), b);
    }

    fn near_snapshot_limit() -> Project {
        let meter = TimeSignature::new(4, 4).unwrap();
        let long = MeasureId::new(17).unwrap();
        let length = OrdinaryLength::new(Rational::new(70_000, 1).unwrap()).unwrap();
        let measures =
            (1..=16).map(|id| Measure::with_time_signature(MeasureId::new(id).unwrap(), meter));
        let timeline = Timeline::new(measures.chain([Measure::new(long, length)])).unwrap();
        let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
        // Keep the 8 MiB snapshot nearly full without adding music to the
        // projected window. Four fretted attacks cannot fit in the remaining bytes.
        let padding = (0..63_133).map(|onset| {
            let position = MeasurePosition::new(
                long,
                LocalOffset::new(Rational::new(onset, 1).unwrap()).unwrap(),
            );
            Event::rest(
                EventId::new(onset as u128 + 100).unwrap(),
                position,
                quarter,
            )
            .unwrap()
        });
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), padding).unwrap();
        let staff = Staff::new(StaffId::new(20).unwrap(), [voice]).unwrap();
        let instrument = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
        let part = Part::new(PartId::new(21).unwrap(), instrument, [staff]).unwrap();
        Project::new(
            ProjectId::new(22).unwrap(),
            timeline,
            Some(Score::new([part]).unwrap()),
        )
        .unwrap()
    }

    #[test]
    fn managed_snapshot_limit_preserves_destination_and_clipboard() {
        let library = Library::new("limit");
        library.seed(near_snapshot_limit());
        let host = &mut library.host(1);
        let source = open(host, "guitar", 2);
        let target = open_managed(host, &source);
        let mut source = source;
        for (index, onset) in ["0", "1", "2", "3"].iter().enumerate() {
            source = put(host, &source, 10 + index as u128, onset, 3);
        }
        let mut selected = range(&source, "0");
        selected["to"] = range(&source, "3")["to"].clone();
        let captured = done(
            host,
            beats(
                &source,
                14,
                json!({
                    "command":"copy","range":selected,"previous":null
                }),
            ),
        );
        let four_token = token(&source, 14);
        assert_eq!(
            captured["beatClipboard"],
            json!({"token":four_token,"count":4})
        );
        let limited = refused(
            host,
            paste(&target, 14, "0", &four_token, false),
            "beatStorageLimit",
        );
        assert_eq!(limited["page"], target);
        assert_eq!(limited["beatClipboard"], captured["beatClipboard"]);
        assert_eq!(read(host, &source), source);
        assert_eq!(read(host, &target), target);

        let one = done(host, copy(&source, 15, "0", &four_token));
        let one_token = token(&source, 15);
        assert_eq!(one["beatClipboard"], json!({"token":one_token,"count":1}));
        let accepted = done(host, paste(&target, 14, "0", &one_token, false));
        assert_eq!(cell(&accepted["page"], "0")["notes"][0]["midi"], 67);
        assert_eq!(accepted["page"]["canUndo"], true);
        assert_ne!(
            accepted["page"]["score"]["revision"],
            target["score"]["revision"]
        );
        assert_eq!(accepted["beatClipboard"], one["beatClipboard"]);
    }
}
