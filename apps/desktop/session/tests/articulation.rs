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

fn operation(id: u128) -> String {
    format!("{id:032x}")
}

fn request() -> Json {
    json!({"first":1,"count":4,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host, score: &str) -> Json {
    ok(host, json!({"call":"open","score":score,"page":request()}))
}

fn submit(page: &Json, op: u128, action: Json) -> Json {
    let mut window = request();
    window["staff"] = page["staff"].clone();
    json!({
        "call":"submit","page":window,
        "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":operation(op),"action":action}
    })
}

fn edit(page: &Json, op: u128, edits: Vec<Json>) -> Json {
    submit(page, op, json!({"do":"edit","edits":edits}))
}

fn mark(note: &Json, kind: &str, enabled: bool) -> Json {
    json!({"do":"setArticulation","note":note,"articulation":kind,"enabled":enabled})
}

fn cell(page: &Json, part: usize, bar: usize, index: usize) -> &Json {
    &page["score"]["parts"][part]["staves"][0]["bars"][bar]["voices"][0]["cells"][index]
}

fn tone(page: &Json, part: usize, bar: usize, index: usize, string: u8) -> &Json {
    cell(page, part, bar, index)["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tone| tone["stop"]["string"] == string)
        .unwrap()
}

fn chord(host: &mut Host) -> Json {
    let duo = open(host, "guitarDuo");
    let event = &cell(&duo, 1, 0, 0)["event"];
    let mut call = edit(
        &duo,
        1,
        vec![json!({"do":"addFret","event":event,"stop":{"string":2,"fret":1}})],
    );
    call["page"]["staff"] = duo["score"]["parts"][1]["staves"][0]["staff"].clone();
    done(host, call)["page"].clone()
}

fn read(host: &mut Host, page: &Json) -> Json {
    let mut window = request();
    window["staff"] = page["staff"].clone();
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":window}),
    )
}

fn refused(host: &mut Host, call: Json, page: &Json, reason: &str) -> Json {
    let result = ok(host, call);
    assert_eq!(result["reply"]["result"], "refused", "{result}");
    let refusal = &result["reply"]["refusal"];
    assert_eq!(refusal["reason"], reason, "{result}");
    assert_eq!(refusal["choices"], json!([]));
    assert_eq!(&result["page"], page);
    assert_eq!(&read(host, page), page);
    refusal.clone()
}

#[test]
fn one_named_dead_tone_keeps_its_stop_pitch_and_written_cell() {
    let mut host = Host::default();
    let before = chord(&mut host);
    let preview = |host: &mut Host, page: &Json| {
        ok(
            host,
            json!({
                "call":"preview","session":page["score"]["session"],
                "revision":page["score"]["revision"],"rate":48000
            }),
        )
    };
    let before_timing = preview(&mut host, &before);
    assert!(before_timing["cursor"].is_array());
    let note = &tone(&before, 1, 0, 0, 2)["note"];
    let result = done(&mut host, edit(&before, 2, vec![mark(note, "dead", true)]));
    let page = &result["page"];
    let next = before["score"]["revision"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap()
        + 1;
    assert_eq!(page["score"]["revision"], next.to_string());
    assert_eq!(page["lastOperation"], operation(2));
    assert_eq!(result["reply"]["revision"], page["score"]["revision"]);
    assert_eq!(result["reply"]["operation"], operation(2));
    assert_eq!(result["reply"]["change"]["kind"], "edited");
    assert_eq!(result["reply"]["change"]["notes"], json!([]));
    assert_eq!(result["reply"]["change"]["events"], json!([]));

    let mut parts = before["score"]["parts"].clone();
    let notes = parts[1]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"]
        .as_array_mut()
        .unwrap();
    let target = notes.iter_mut().find(|tone| &tone["note"] == note).unwrap();
    assert!(target.get("articulation").is_none());
    assert_eq!(target["stop"], json!({"string":2,"fret":1}));
    assert_eq!(target["midi"], 60);
    target["articulation"] = json!("dead");
    assert_eq!(page["score"]["parts"], parts);
    assert_eq!(page["stops"], before["stops"]);
    assert_eq!(page["caret"], before["caret"]);
    let marked_timing = preview(&mut host, page);
    assert_eq!(marked_timing["cursor"], before_timing["cursor"]);
    assert_eq!(marked_timing["bars"], before_timing["bars"]);
}

#[test]
fn refuses_nonfretted_targets_even_on_clear() {
    let mut host = Host::default();
    let piano = open(&mut host, "piano");
    let note = &cell(&piano, 0, 0, 0)["notes"][0]["note"];
    for enabled in [true, false] {
        refused(
            &mut host,
            edit(&piano, 1, vec![mark(note, "tenuto", enabled)]),
            &piano,
            "wrongInstrument",
        );
    }
    assert_eq!(piano["canUndo"], false);
    assert_eq!(piano["canRedo"], false);
}

#[test]
fn each_kind_can_be_set_and_cleared_on_the_same_tone() {
    let mut host = Host::default();
    let mut page = chord(&mut host);
    let before = page.clone();
    let note = tone(&page, 1, 0, 0, 2)["note"].clone();
    for (index, kind) in ["dead", "staccato", "accent", "heavyAccent", "tenuto"]
        .into_iter()
        .enumerate()
    {
        let op = 2 + index as u128 * 4;
        let result = done(&mut host, edit(&page, op, vec![mark(&note, kind, true)]));
        page = result["page"].clone();
        assert_eq!(tone(&page, 1, 0, 0, 2)["articulation"], kind);
        let wrong_kind = if kind == "tenuto" { "dead" } else { "tenuto" };
        for (offset, candidate) in [mark(&note, wrong_kind, false), mark(&note, kind, true)]
            .into_iter()
            .enumerate()
        {
            let unchanged = done(
                &mut host,
                edit(&page, op + 1 + offset as u128, vec![candidate]),
            );
            assert_eq!(unchanged["reply"]["change"]["kind"], "unchanged");
            assert_eq!(unchanged["page"], page);
        }
        let clear = done(
            &mut host,
            edit(&page, op + 3, vec![mark(&note, kind, false)]),
        );
        assert_eq!(clear["reply"]["change"]["kind"], "edited");
        page = clear["page"].clone();
        assert_eq!(page["score"]["parts"], before["score"]["parts"]);
    }
}

fn legacy(note: &Json, kind: &str, enabled: bool) -> Json {
    json!({"do":kind,"note":note,"enabled":enabled})
}

fn conflicting(host: &mut Host, call: Json, page: &Json) {
    let refusal = refused(host, call, page, "conflictingFrettedMarks");
    assert!(
        refusal["message"]
            .as_str()
            .unwrap()
            .contains("Clear the existing mark"),
        "{refusal}"
    );
}

#[test]
fn chord_marks_are_independent_and_conflicts_are_atomic() {
    let mut host = Host::default();
    let before = chord(&mut host);
    let lower = &tone(&before, 1, 0, 0, 2)["note"];
    let upper = &tone(&before, 1, 0, 0, 1)["note"];
    let adjacent = tone(&before, 1, 0, 1, 1);
    let mixed = done(
        &mut host,
        edit(
            &before,
            2,
            vec![mark(lower, "dead", true), mark(upper, "accent", true)],
        ),
    );
    let mut page = mixed["page"].clone();
    assert_eq!(tone(&page, 1, 0, 0, 2)["articulation"], "dead");
    assert_eq!(tone(&page, 1, 0, 0, 1)["articulation"], "accent");
    assert_eq!(tone(&page, 1, 0, 1, 1), adjacent);
    assert_eq!(page["score"]["parts"][0], before["score"]["parts"][0]);

    for (target, kind) in [(lower, "accent"), (upper, "dead")] {
        conflicting(
            &mut host,
            edit(
                &page,
                3,
                vec![
                    mark(&adjacent["note"], "tenuto", true),
                    mark(target, kind, true),
                ],
            ),
            &page,
        );
    }

    for (index, (command, key)) in [("setLetRing", "letRing"), ("setPalmMute", "palmMute")]
        .into_iter()
        .enumerate()
    {
        let op = 3 + index as u128 * 2;
        conflicting(
            &mut host,
            edit(&page, op, vec![legacy(lower, command, true)]),
            &page,
        );
        let switched = done(
            &mut host,
            edit(
                &page,
                op,
                vec![mark(lower, "dead", false), legacy(lower, command, true)],
            ),
        );
        page = switched["page"].clone();
        let lower_tone = tone(&page, 1, 0, 0, 2);
        assert!(lower_tone.get("articulation").is_none());
        assert_eq!(lower_tone[key], true);
        conflicting(
            &mut host,
            edit(&page, op + 1, vec![mark(lower, "dead", true)]),
            &page,
        );
        let restored = done(
            &mut host,
            edit(
                &page,
                op + 1,
                vec![legacy(lower, command, false), mark(lower, "dead", true)],
            ),
        );
        page = restored["page"].clone();
        assert_eq!(page["score"]["parts"], mixed["page"]["score"]["parts"]);
    }
}

#[test]
fn undo_retry_no_op_and_stale_identity_preserve_history() {
    let mut host = Host::default();
    let before = chord(&mut host);
    let note = &tone(&before, 1, 0, 0, 2)["note"];
    let request = edit(&before, 2, vec![mark(note, "heavyAccent", true)]);
    let marked = done(&mut host, request.clone());
    let undone = done(&mut host, submit(&marked["page"], 3, json!({"do":"undo"})));
    let page = &undone["page"];
    assert_eq!(page["score"]["parts"], before["score"]["parts"]);
    assert_eq!(page["canRedo"], true);
    let retry = done(&mut host, request.clone());
    assert_eq!(retry["reply"], marked["reply"]);
    assert_eq!(&retry["page"], page);

    let unchanged = done(
        &mut host,
        edit(page, 4, vec![mark(note, "heavyAccent", false)]),
    );
    assert_eq!(unchanged["reply"]["change"]["kind"], "unchanged");
    assert_eq!(unchanged["reply"]["revision"], page["score"]["revision"]);
    assert_eq!(&unchanged["page"], page);
    let sibling = &tone(page, 1, 0, 0, 1)["note"];
    for changed in [
        mark(note, "accent", true),
        mark(note, "heavyAccent", false),
        mark(sibling, "heavyAccent", true),
    ] {
        refused(
            &mut host,
            edit(&before, 2, vec![changed]),
            page,
            "operationConflict",
        );
    }
    let stale = ok(
        &mut host,
        edit(&before, 5, vec![mark(note, "tenuto", true)]),
    );
    assert_eq!(
        stale["reply"],
        json!({"result":"stale","current":page["score"]["revision"]})
    );
    assert_eq!(&stale["page"], page);

    let redone = done(&mut host, submit(page, 5, json!({"do":"redo"})));
    assert_eq!(
        redone["page"]["score"]["parts"],
        marked["page"]["score"]["parts"]
    );
    assert_eq!(redone["page"]["canRedo"], false);
    let reopened = open(&mut host, "guitarDuo");
    assert_eq!(
        answer(&mut host, request)["error"]["reason"],
        "closedSession"
    );
    assert_eq!(
        answer(
            &mut host,
            edit(&reopened, 2, vec![mark(note, "heavyAccent", true)])
        )["error"]["reason"],
        "unknownName"
    );
    assert_eq!(read(&mut host, &reopened), reopened);
}

#[test]
fn articulation_requires_a_current_note_name() {
    let mut host = Host::default();
    let before = chord(&mut host);
    let note = &tone(&before, 1, 0, 0, 2)["note"];
    let event = &cell(&before, 1, 0, 0)["event"];
    assert_eq!(
        answer(&mut host, edit(&before, 2, vec![mark(event, "dead", true)]))["error"]["reason"],
        "unknownName"
    );
    assert_eq!(read(&mut host, &before), before);
    let deleted = done(
        &mut host,
        edit(&before, 2, vec![json!({"do":"deleteNote","note":note})]),
    );
    let page = &deleted["page"];
    let sibling = &tone(page, 1, 0, 0, 1)["note"];
    refused(
        &mut host,
        edit(
            page,
            3,
            vec![mark(sibling, "tenuto", true), mark(note, "dead", true)],
        ),
        page,
        "unknownNote",
    );
}

#[test]
fn wire_requires_exact_named_fields_and_string_tags() {
    let mut host = Host::default();
    let before = chord(&mut host);
    let note = &tone(&before, 1, 0, 0, 2)["note"];
    let valid = mark(note, "accent", true);
    let mut malformed = vec![
        json!(["setArticulation", note, "accent", true]),
        json!(["setLetRing", note, true]),
        json!({"do":7,"note":note,"enabled":true}),
        json!({"do":8,"note":note,"enabled":true}),
        json!({"do":9,"note":note,"articulation":"accent","enabled":true}),
        json!({"do":{"setArticulation":null},"note":note,"articulation":"accent","enabled":true}),
    ];
    for field in ["do", "note", "articulation", "enabled"] {
        let mut missing = valid.clone();
        missing.as_object_mut().unwrap().remove(field);
        malformed.push(missing);
        let mut null = valid.clone();
        null[field] = Json::Null;
        malformed.push(null);
    }
    for kind in [
        json!("heavy_accent"),
        json!("Accent"),
        json!("unknown"),
        json!(0),
        json!(2),
        json!({"accent":null}),
        json!(["accent"]),
    ] {
        let mut wrong_kind = valid.clone();
        wrong_kind["articulation"] = kind;
        malformed.push(wrong_kind);
    }
    for (key, value) in [
        ("extra", json!(false)),
        ("enabled", json!("true")),
        ("note", json!(1)),
        ("do", json!(["setArticulation"])),
    ] {
        let mut wrong_field = valid.clone();
        wrong_field[key] = value;
        malformed.push(wrong_field);
    }

    for invalid in malformed {
        let result = answer(
            &mut host,
            edit(&before, 2, vec![valid.clone(), invalid.clone()]),
        );
        assert_eq!(result["error"]["reason"], "badCall", "{invalid}: {result}");
        assert_eq!(result.as_object().unwrap().len(), 1);
        assert_eq!(read(&mut host, &before), before);
    }

    let call = edit(&before, 2, vec![valid]).to_string();
    for (field, duplicate) in [
        (
            r#""do":"setArticulation""#,
            r#""do":"setLetRing","do":"setArticulation""#,
        ),
        (
            r#""articulation":"accent""#,
            r#""articulation":"dead","articulation":"accent""#,
        ),
        (r#""enabled":true"#, r#""enabled":true,"enabled":false"#),
        (r#""note":"#, r#""note":"wrong","note":"#),
    ] {
        let invalid = call.replacen(field, duplicate, 1);
        assert_ne!(invalid, call);
        let result: Json = serde_json::from_str(&host.answer(&invalid)).unwrap();
        assert_eq!(result["error"]["reason"], "badCall", "{result}");
        assert!(
            result["error"]["message"]
                .as_str()
                .unwrap()
                .contains("duplicate field")
        );
        assert_eq!(read(&mut host, &before), before);
    }

    let mut legacy_edit = legacy(note, "setLetRing", true);
    legacy_edit["extra"] = json!(true);
    let result = done(&mut host, edit(&before, 2, vec![legacy_edit]));
    let page = &result["page"];
    assert_eq!(tone(page, 1, 0, 0, 2)["letRing"], true);
    assert!(tone(page, 1, 0, 0, 2).get("articulation").is_none());
    let mut strict_legacy = legacy(note, "setPalmMute", true);
    strict_legacy["extra"] = json!(true);
    assert_eq!(
        answer(&mut host, edit(page, 3, vec![strict_legacy]))["error"]["reason"],
        "badCall",
    );
    assert_eq!(read(&mut host, page), *page);
}

fn bars(page: &Json, op: u128, command: &str, number: usize) -> Json {
    let head = &page["score"]["measures"][number - 1];
    assert_eq!(head["number"], number);
    let bar = json!({"measure":head["measure"],"number":number});
    submit(
        page,
        op,
        json!({"do":"bars","command":command,"from":bar,"to":bar}),
    )
}

#[test]
fn duplicate_and_paste_before_keep_marks_on_independent_tones() {
    let mut host = Host::default();
    let before = chord(&mut host);
    let first = &tone(&before, 0, 0, 0, 1)["note"];
    let second = &tone(&before, 1, 0, 0, 2)["note"];
    let marked = done(
        &mut host,
        edit(
            &before,
            2,
            vec![mark(first, "heavyAccent", true), mark(second, "dead", true)],
        ),
    );
    let marked = &marked["page"];
    let copied = done(&mut host, bars(marked, 3, "copy", 1));
    let page = &copied["page"];
    let token = &page["clipboard"]["token"];
    let switched = done(
        &mut host,
        edit(
            page,
            4,
            vec![mark(second, "dead", false), mark(second, "tenuto", true)],
        ),
    );
    let page = &switched["page"];
    let mut paste = bars(page, 5, "pasteInsert", 2);
    paste["intent"]["action"]["clipboard"] = token.clone();
    let pasted = done(&mut host, paste);
    let duplicated = done(&mut host, bars(&pasted["page"], 6, "duplicate", 1));
    let page = &duplicated["page"];
    assert_eq!(page["clipboard"]["token"], *token);
    let mut names = std::collections::BTreeSet::new();
    for (part, string, original_mark, pasted_mark) in [
        (0, 1, "heavyAccent", "heavyAccent"),
        (1, 2, "tenuto", "dead"),
    ] {
        for (bar, kind) in [original_mark, original_mark, pasted_mark]
            .into_iter()
            .enumerate()
        {
            let copy = tone(page, part, bar, 0, string);
            assert!(names.insert(copy["note"].as_str().unwrap()));
            let mut expected = tone(marked, part, 0, 0, string).clone();
            expected["articulation"] = json!(kind);
            expected["note"] = copy["note"].clone();
            assert_eq!(&expected, copy);
        }
        let [source, duplicate, pasted] = [0, 1, 2].map(|bar| &cell(page, part, bar, 0)["event"]);
        assert!(source != duplicate && source != pasted && duplicate != pasted);
    }

    let pasted_note = &tone(page, 1, 2, 0, 2)["note"];
    let cleared = done(
        &mut host,
        edit(page, 7, vec![mark(pasted_note, "dead", false)]),
    );
    let page = &cleared["page"];
    assert!(tone(page, 1, 2, 0, 2).get("articulation").is_none());
    assert_eq!(tone(page, 1, 0, 0, 2)["articulation"], "tenuto");
    assert_eq!(tone(page, 1, 1, 0, 2)["articulation"], "tenuto");
    assert_eq!(tone(page, 0, 2, 0, 1)["articulation"], "heavyAccent");
}

#[cfg(unix)]
mod managed {
    use super::*;
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn new() -> Self {
            let root =
                std::env::temp_dir().join(format!("tooloud-articulation-{}", std::process::id()));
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
        saved
    }

    fn reopen(host: &mut Host) -> (Json, Json) {
        let scratch = open(host, "guitar");
        let result = project(host, &scratch, json!({"action":"open","id":"1"}));
        (scratch, result)
    }

    #[test]
    fn named_marks_survive_adoption_managed_retry_saved_reopen_and_recovery() {
        let library = Library::new();
        let mut host = library.host(1);
        let before = chord(&mut host);
        let first = &tone(&before, 0, 0, 0, 1)["note"];
        let second = &tone(&before, 1, 0, 0, 2)["note"];
        let scratch = edit(
            &before,
            2,
            vec![mark(first, "dead", true), mark(second, "heavyAccent", true)],
        );
        let marked = done(&mut host, scratch.clone());
        let saved = save(&mut host, &marked["page"], 3);
        let adopted = read(&mut host, &marked["page"]);
        assert_eq!(adopted["project"], saved["project"]);
        assert_eq!(adopted["score"], marked["page"]["score"]);
        assert_eq!(adopted["canUndo"], true);
        let retry = done(&mut host, scratch);
        assert_eq!(retry["reply"], marked["reply"]);
        assert_eq!(retry["page"], adopted);

        let mut managed = edit(
            &adopted,
            4,
            vec![mark(first, "dead", false), mark(first, "tenuto", true)],
        );
        managed["page"]["staff"] = adopted["score"]["parts"][0]["staves"][0]["staff"].clone();
        let changed = done(&mut host, managed.clone());
        assert_eq!(changed["reply"]["change"]["kind"], "edited");
        assert_eq!(changed["page"]["project"]["dirty"], true);
        assert!(host.needs_close_decision());
        assert_eq!(done(&mut host, managed.clone()), changed);
        let undone = done(&mut host, submit(&changed["page"], 5, json!({"do":"undo"})));
        assert_eq!(undone["page"]["score"]["parts"], adopted["score"]["parts"]);
        assert_eq!(undone["page"]["project"]["dirty"], false);
        assert_eq!(undone["page"]["canRedo"], true);
        let retry = done(&mut host, managed);
        assert_eq!(retry["reply"], changed["reply"]);
        assert_eq!(retry["page"], undone["page"]);
        let redone = done(&mut host, submit(&undone["page"], 6, json!({"do":"redo"})));
        assert_eq!(
            redone["page"]["score"]["parts"],
            changed["page"]["score"]["parts"]
        );
        save(&mut host, &redone["page"], 7);
        drop(host);

        let mut host = library.host(2);
        let (_, opened) = reopen(&mut host);
        assert_eq!(opened["kind"], "opened");
        let page = read(&mut host, &opened["page"]);
        assert_eq!(page["project"], saved["project"]);
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["canRedo"], false);
        assert_eq!(tone(&page, 0, 0, 0, 1)["articulation"], "tenuto");
        assert_eq!(tone(&page, 1, 0, 0, 2)["articulation"], "heavyAccent");
        let opened_first = &tone(&page, 0, 0, 0, 1)["note"];
        let opened_second = &tone(&page, 1, 0, 0, 2)["note"];
        assert_ne!(opened_first, first);
        assert_ne!(opened_second, second);
        let dirty = done(
            &mut host,
            edit(
                &page,
                8,
                vec![
                    mark(opened_first, "tenuto", false),
                    mark(opened_first, "staccato", true),
                    mark(opened_second, "heavyAccent", false),
                    mark(opened_second, "dead", true),
                ],
            ),
        );
        assert_eq!(dirty["page"]["project"]["dirty"], true);
        assert!(host.needs_close_decision());
        drop(host);

        let mut host = library.host(3);
        let (scratch, offered) = reopen(&mut host);
        assert_eq!(offered["kind"], "recovery");
        assert_eq!(offered["hasSaved"], true);
        let recovered = project(
            &mut host,
            &scratch,
            json!({"action":"recover","id":"1","token":offered["token"]}),
        );
        assert_eq!(recovered["kind"], "opened");
        let page = &recovered["page"];
        assert_eq!(page["project"]["dirty"], true);
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["canRedo"], false);
        assert_eq!(tone(page, 0, 0, 0, 1)["articulation"], "staccato");
        let dead = tone(page, 1, 0, 0, 2);
        assert_eq!(dead["articulation"], "dead");
        assert_eq!(dead["stop"], json!({"string":2,"fret":1}));
        assert_eq!(dead["midi"], 60);
        save(&mut host, page, 9);
        drop(host);

        let mut host = library.host(4);
        let (_, reopened) = reopen(&mut host);
        assert_eq!(reopened["kind"], "opened");
        let page = &reopened["page"];
        assert_eq!(page["project"], saved["project"]);
        assert_eq!(tone(page, 0, 0, 0, 1)["articulation"], "staccato");
        assert_eq!(tone(page, 1, 0, 0, 2)["articulation"], "dead");
    }
}
