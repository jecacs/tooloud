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

fn mute(note: &Json, enabled: bool) -> Json {
    json!({"do":"setPalmMute","note":note,"enabled":enabled})
}

fn cell(page: &Json, part: usize, bar: usize, index: usize) -> &Json {
    &page["score"]["parts"][part]["staves"][0]["bars"][bar]["voices"][0]["cells"][index]
}

fn second_guitar_tone(page: &Json, bar: usize, string: u8) -> &Json {
    cell(page, 1, bar, 0)["notes"]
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

fn preview(host: &mut Host, page: &Json, rate: u32) -> Json {
    ok(
        host,
        json!({
            "call":"preview","session":page["score"]["session"],
            "revision":page["score"]["revision"],"rate":rate
        }),
    )
}

fn holds(plan: &Json) -> Vec<[u64; 3]> {
    let mut holds = plan["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| ["key", "start", "end"].map(|field| hold[field].as_u64().unwrap()))
        .collect::<Vec<_>>();
    holds.sort_unstable();
    holds
}

#[test]
fn one_named_tone_changes_in_the_second_guitar_and_releases_at_half_a_quarter() {
    let mut host = Host::default();
    let before = chord(&mut host);
    let note = &second_guitar_tone(&before, 0, 1)["note"];
    let sibling = second_guitar_tone(&before, 0, 2);
    let first_tone = second_guitar_tone(&before, 0, 1);
    assert!(first_tone.get("palmMute").is_none());
    assert!(sibling.get("palmMute").is_none());
    assert_eq!(before["constantQuarterTempo"], "120");

    let unmarked_plans = [48_000, 44_100].map(|rate| preview(&mut host, &before, rate));
    let marked = done(&mut host, edit(&before, 2, vec![mute(note, true)]));
    let page = &marked["page"];
    let next = before["score"]["revision"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap()
        + 1;
    assert_eq!(page["score"]["revision"], next.to_string());
    assert_eq!(marked["reply"]["revision"], page["score"]["revision"]);
    assert_eq!(marked["reply"]["operation"], operation(2));
    assert_eq!(page["lastOperation"], operation(2));
    assert_eq!(marked["reply"]["change"]["kind"], "edited");
    assert_eq!(marked["reply"]["change"]["notes"], json!([]));
    assert_eq!(marked["reply"]["change"]["events"], json!([]));
    let mut parts = before["score"]["parts"].clone();
    let tones = parts[1]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"]
        .as_array_mut()
        .unwrap();
    let target = tones.iter_mut().find(|tone| &tone["note"] == note).unwrap();
    target["palmMute"] = json!(true);
    assert_eq!(page["score"]["parts"], parts);
    assert_eq!(second_guitar_tone(page, 0, 2), sibling);

    for ((rate, full, half, end), unmarked) in [
        (48_000, 24_000, 12_000, 48_000),
        (44_100, 22_050, 11_025, 44_100),
    ]
    .into_iter()
    .zip(unmarked_plans)
    {
        let marked = preview(&mut host, page, rate);
        assert_eq!(marked["revision"], page["score"]["revision"]);
        assert_eq!(marked["rate"], rate);
        // Both guitars play the open first string at the same time.
        // Each route has only one sounding note of that pitch at a time.
        assert_eq!(
            holds(&unmarked),
            [[60, 0, full], [64, 0, full], [64, 0, full], [64, full, end]]
        );
        assert_eq!(
            holds(&marked),
            [[60, 0, full], [64, 0, half], [64, 0, full], [64, full, end]]
        );
        assert_eq!(marked["bars"], unmarked["bars"]);
        assert_eq!(marked["cursor"], unmarked["cursor"]);
        assert_eq!(
            marked["cursor"][0],
            json!([
                ["0", 0, 0.0],
                ["1", full, 0.25],
                ["2", end, 0.5],
                ["3", full * 3, 0.75],
                ["4", end * 2, 1.0]
            ])
        );
    }
}

fn read(host: &mut Host, page: &Json) -> Json {
    let mut window = request();
    window["staff"] = page["staff"].clone();
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":window}),
    )
}

fn ring(note: &Json, enabled: bool) -> Json {
    json!({"do":"setLetRing","note":note,"enabled":enabled})
}

fn refret(note: &Json, string: u8, fret: u8) -> Json {
    json!({"do":"changeFret","note":note,"stop":{"string":string,"fret":fret}})
}

fn refused(host: &mut Host, call: Json, page: &Json, reason: &str) {
    let response = ok(host, call);
    assert_eq!(response["reply"]["result"], "refused", "{response}");
    assert_eq!(response["reply"]["refusal"]["reason"], reason, "{response}");
    assert_eq!(&response["page"], page);
}

#[test]
fn retry_and_no_op_preserve_redo_and_refret_preserves_note_identity() {
    let mut host = Host::default();
    let before = chord(&mut host);
    let note = &second_guitar_tone(&before, 0, 1)["note"];
    let mark = edit(&before, 2, vec![mute(note, true)]);
    let marked = done(&mut host, mark.clone());
    assert_eq!(done(&mut host, mark.clone()), marked);

    let undone = done(&mut host, submit(&marked["page"], 3, json!({"do":"undo"})));
    let page = &undone["page"];
    assert_eq!(page["score"]["parts"], before["score"]["parts"]);
    assert_eq!(page["canRedo"], true);
    let retried = done(&mut host, mark.clone());
    assert_eq!(retried["reply"], marked["reply"]);
    assert_eq!(&retried["page"], page);

    let same_value = done(&mut host, edit(page, 4, vec![mute(note, false)]));
    assert_eq!(same_value["reply"]["change"]["kind"], "unchanged");
    assert_eq!(same_value["reply"]["revision"], page["score"]["revision"]);
    assert_eq!(&same_value["page"], page);

    let mut changed = mark;
    changed["intent"]["action"]["edits"][0] = mute(note, false);
    refused(&mut host, changed, page, "operationConflict");
    let different_kind = edit(&before, 2, vec![ring(note, true)]);
    refused(&mut host, different_kind, page, "operationConflict");
    let sibling = &second_guitar_tone(&before, 0, 2)["note"];
    let different_note = edit(&before, 2, vec![mute(sibling, true)]);
    refused(&mut host, different_note, page, "operationConflict");

    let stale = ok(&mut host, edit(&before, 5, vec![mute(note, true)]));
    assert_eq!(
        stale["reply"],
        json!({"result":"stale","current":page["score"]["revision"]})
    );
    assert_eq!(&stale["page"], page);

    let redone = done(&mut host, submit(page, 5, json!({"do":"redo"})));
    let page = &redone["page"];
    assert_eq!(page["score"]["parts"], marked["page"]["score"]["parts"]);
    assert_eq!(page["canRedo"], false);
    let refretted = done(&mut host, edit(page, 6, vec![refret(note, 1, 2)]));
    let tone = second_guitar_tone(&refretted["page"], 0, 1);
    assert_eq!(&tone["note"], note);
    assert_eq!(tone["stop"], json!({"string":1,"fret":2}));
    assert_eq!(tone["midi"], 66);
    assert_eq!(tone["palmMute"], true);
    assert_eq!(
        second_guitar_tone(&refretted["page"], 0, 2),
        second_guitar_tone(&before, 0, 2)
    );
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
fn mark_conflicts_roll_back_and_bar_copies_keep_independent_tones() {
    let mut host = Host::default();
    let before = chord(&mut host);
    let note = &second_guitar_tone(&before, 0, 1)["note"];
    let sibling = &second_guitar_tone(&before, 0, 2)["note"];
    let mixed = done(
        &mut host,
        edit(&before, 2, vec![mute(note, true), ring(sibling, true)]),
    );
    let mixed = &mixed["page"];
    assert_eq!(second_guitar_tone(mixed, 0, 1)["palmMute"], true);
    assert!(second_guitar_tone(mixed, 0, 1).get("letRing").is_none());
    assert_eq!(second_guitar_tone(mixed, 0, 2)["letRing"], true);
    assert!(second_guitar_tone(mixed, 0, 2).get("palmMute").is_none());

    assert_eq!(
        holds(&preview(&mut host, mixed, 48_000)),
        [
            [60, 0, 48_000],
            [64, 0, 12_000],
            [64, 0, 24_000],
            [64, 24_000, 48_000]
        ]
    );

    let copied = done(&mut host, bars(mixed, 3, "copy", 1));
    let page = &copied["page"];
    let clipboard = &page["clipboard"];
    assert_eq!(clipboard, &json!({"token":operation(3),"count":1}));
    refused(
        &mut host,
        edit(page, 4, vec![refret(sibling, 2, 3), ring(note, true)]),
        page,
        "conflictingFrettedMarks",
    );
    assert_eq!(&read(&mut host, page), page);

    let changed = done(
        &mut host,
        edit(
            page,
            4,
            vec![mute(note, false), ring(note, true), refret(note, 1, 2)],
        ),
    );
    let page = &changed["page"];
    let original = second_guitar_tone(page, 0, 1);
    assert_eq!(&original["note"], note);
    assert_eq!(original["letRing"], true);
    assert!(original.get("palmMute").is_none());
    assert_eq!(original["stop"]["fret"], 2);
    refused(
        &mut host,
        edit(page, 5, vec![refret(sibling, 2, 3), mute(note, true)]),
        page,
        "conflictingFrettedMarks",
    );
    assert_eq!(&read(&mut host, page), page);

    let mut paste = bars(page, 5, "pasteInsert", 2);
    paste["intent"]["action"]["clipboard"] = clipboard["token"].clone();
    let pasted = done(&mut host, paste);
    let page = &pasted["page"];
    assert_eq!(&page["clipboard"], clipboard);
    let pasted_note = &second_guitar_tone(page, 1, 1)["note"];
    let pasted_event = &cell(page, 1, 1, 0)["event"];
    let duplicate = done(&mut host, bars(page, 6, "duplicate", 1));
    let page = &duplicate["page"];
    assert_eq!(&page["clipboard"], clipboard);
    assert_eq!(&second_guitar_tone(page, 2, 1)["note"], pasted_note);
    assert_eq!(&cell(page, 1, 2, 0)["event"], pasted_event);
    for string in [1, 2] {
        let source = second_guitar_tone(page, 0, string);
        let duplicate = second_guitar_tone(page, 1, string);
        let paste = second_guitar_tone(page, 2, string);
        let mut duplicate_music = duplicate.clone();
        let mut pasted_music = paste.clone();
        duplicate_music["note"] = source["note"].clone();
        pasted_music["note"] = second_guitar_tone(mixed, 0, string)["note"].clone();
        if string == 1 {
            // The open E now points to the second E of the pasted bar.
            let before = &cell(mixed, 1, 0, 1)["notes"][0]["note"];
            let after = &cell(page, 1, 2, 1)["notes"][0]["note"];
            assert_ne!(before, after);
            assert_eq!(&second_guitar_tone(mixed, 0, 1)["tieCandidate"], before);
            assert_eq!(&paste["tieCandidate"], after);
            pasted_music["tieCandidate"] = before.clone();
        }
        assert_eq!(&duplicate_music, source);
        assert_eq!(&pasted_music, second_guitar_tone(mixed, 0, string));
        assert_ne!(source["note"], duplicate["note"]);
        assert_ne!(source["note"], paste["note"]);
        assert_ne!(duplicate["note"], paste["note"]);
    }
    let [source, duplicate, pasted] = [0, 1, 2].map(|bar| &cell(page, 1, bar, 0)["event"]);
    assert!(source != duplicate && source != pasted && duplicate != pasted);

    let switched = done(
        &mut host,
        edit(
            page,
            7,
            vec![
                ring(note, false),
                mute(note, true),
                mute(pasted_note, false),
            ],
        ),
    );
    let page = &switched["page"];
    assert_eq!(second_guitar_tone(page, 0, 1)["palmMute"], true);
    assert!(second_guitar_tone(page, 0, 1).get("letRing").is_none());
    assert_eq!(second_guitar_tone(page, 1, 1)["letRing"], true);
    assert!(second_guitar_tone(page, 1, 1).get("palmMute").is_none());
    assert!(second_guitar_tone(page, 2, 1).get("palmMute").is_none());
    assert_eq!(&page["clipboard"], clipboard);
}

#[test]
fn refuses_nonfretted_notes_unknown_names_and_malformed_edits() {
    let mut host = Host::default();
    let piano = open(&mut host, "piano");
    let piano_note = &cell(&piano, 0, 0, 0)["notes"][0]["note"];
    for enabled in [true, false] {
        refused(
            &mut host,
            edit(&piano, 1, vec![mute(piano_note, enabled)]),
            &piano,
            "wrongInstrument",
        );
    }
    assert!(cell(&piano, 0, 0, 0)["notes"][0].get("palmMute").is_none());
    assert_eq!(piano["canUndo"], false);
    assert_eq!(piano["canRedo"], false);

    let before = chord(&mut host);
    let note = &second_guitar_tone(&before, 0, 1)["note"];
    let event = &cell(&before, 1, 0, 0)["event"];
    for (malformed, reason) in [
        (mute(piano_note, true), "unknownName"),
        (mute(event, true), "unknownName"),
        (json!({"do":"setPalmMute","note":note}), "badCall"),
        (json!({"do":"setPalmMute","enabled":true}), "badCall"),
        (
            json!({"do":"setPalmMute","note":note,"enabled":"true"}),
            "badCall",
        ),
        (
            json!({"do":"setPalmMute","note":note,"enabled":null}),
            "badCall",
        ),
        (
            json!({"do":"setPalmMute","note":note,"enabled":1}),
            "badCall",
        ),
        (
            json!({"do":"setPalmMute","note":note,"enabled":true,"letRing":true}),
            "badCall",
        ),
    ] {
        let response = answer(
            &mut host,
            edit(&before, 2, vec![mute(note, true), malformed.clone()]),
        );
        assert_eq!(response["error"]["reason"], reason, "{malformed}");
        assert_eq!(read(&mut host, &before), before);
    }
    let call = edit(&before, 2, vec![mute(note, true)]).to_string();
    for (field, duplicate) in [
        (
            "\"do\":\"setPalmMute\"",
            "\"do\":\"deleteNote\",\"do\":\"setPalmMute\"",
        ),
        ("\"enabled\":true", "\"enabled\":true,\"enabled\":false"),
        ("\"note\":", "\"note\":\"unissued\",\"note\":"),
    ] {
        let malformed = call.replacen(field, duplicate, 1);
        assert_ne!(malformed, call);
        let response: Json = serde_json::from_str(&host.answer(&malformed)).unwrap();
        assert_eq!(response["error"]["reason"], "badCall", "{field}");
        assert!(
            response["error"]["message"]
                .as_str()
                .unwrap()
                .contains("duplicate field")
        );
        assert_eq!(read(&mut host, &before), before);
    }

    let sibling = &second_guitar_tone(&before, 0, 2)["note"];
    let deleted = done(
        &mut host,
        edit(&before, 2, vec![json!({"do":"deleteNote","note":sibling})]),
    );
    let page = &deleted["page"];
    refused(
        &mut host,
        edit(page, 3, vec![mute(note, true), mute(sibling, true)]),
        page,
        "unknownNote",
    );
    assert_eq!(&read(&mut host, page), page);
}

#[cfg(unix)]
mod managed {
    use super::*;
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn new(case: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("tooloud-palm-mute-{}-{case}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
            Self(root)
        }

        fn host(&self, id: u8) -> Host {
            Host::preview(format!("87654321-89ab-4def-8123-456789abcd{id:02x}"))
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

    fn reopen(host: &mut Host, scratch: &Json) -> Json {
        project(host, scratch, json!({"action":"open","id":"1"}))
    }

    fn rejects_edit_wire_shapes(case: &str, malformed: impl FnOnce(&Json) -> Vec<Json>) {
        let library = Library::new(case);
        let mut host = library.host(1);
        let before = chord(&mut host);
        save(&mut host, &before, 2);
        let saved = read(&mut host, &before);
        let note = &second_guitar_tone(&saved, 0, 1)["note"];
        let sibling = &second_guitar_tone(&saved, 0, 2)["note"];

        let mut legacy_edit = ring(sibling, true);
        legacy_edit["extra"] = json!(true);
        let legacy_call = edit(&saved, 3, vec![legacy_edit]);
        let legacy = done(&mut host, legacy_call.clone());
        assert_eq!(second_guitar_tone(&legacy["page"], 0, 2)["letRing"], true);
        let undone = done(&mut host, submit(&legacy["page"], 4, json!({"do":"undo"})));
        let page = &undone["page"];
        assert_eq!(page["canUndo"], true);
        assert_eq!(page["canRedo"], true);
        assert_eq!(page["project"], saved["project"]);

        let storage = || {
            fs::read_dir(library.0.join("1"))
                .unwrap()
                .map(|entry| {
                    let entry = entry.unwrap();
                    let metadata = entry.metadata().unwrap();
                    (
                        entry.file_name(),
                        (metadata.len(), metadata.modified().unwrap()),
                    )
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let saved_storage = storage();
        for malformed in malformed(note) {
            let response = answer(
                &mut host,
                edit(page, 5, vec![mute(sibling, true), malformed.clone()]),
            );
            assert_eq!(response["error"]["reason"], "badCall", "{malformed}");
            assert_eq!(response.as_object().unwrap().len(), 1);
            assert_eq!(&read(&mut host, page), page);
            let retry = done(&mut host, legacy_call.clone());
            assert_eq!(retry["reply"], legacy["reply"]);
            assert_eq!(&retry["page"], page);
            assert_eq!(storage(), saved_storage);
        }

        let canonical = edit(page, 5, vec![mute(note, true)]);
        let accepted = done(&mut host, canonical.clone());
        assert_eq!(accepted["reply"]["operation"], operation(5));
        assert_eq!(accepted["reply"]["change"]["kind"], "edited");
        assert_eq!(
            second_guitar_tone(&accepted["page"], 0, 1)["palmMute"],
            true
        );
        assert!(
            second_guitar_tone(&accepted["page"], 0, 2)
                .get("palmMute")
                .is_none()
        );
        assert_eq!(accepted["page"]["project"]["dirty"], true);
        assert_ne!(storage(), saved_storage);
        assert_eq!(done(&mut host, canonical), accepted);
    }

    #[test]
    fn refuses_positional_edit_wire_shapes() {
        rejects_edit_wire_shapes("array", |note| {
            vec![
                json!(["setPalmMute", note, true]),
                json!(["deleteNote", note]),
            ]
        });
    }

    #[test]
    fn refuses_non_string_edit_discriminators() {
        rejects_edit_wire_shapes("discriminator", |note| {
            vec![
                json!({"do":8,"note":note,"enabled":true}),
                json!({"do":9,"note":note,"enabled":true}),
                json!({"do":10,"note":note}),
                json!({"do":{"setPalmMute":null},"note":note,"enabled":true}),
            ]
        });
    }

    #[test]
    fn cursor_and_named_marks_survive_adoption_reopen_and_managed_recovery() {
        let library = Library::new("roundtrip");
        let mut host = library.host(1);
        let before = chord(&mut host);
        let scratch_note = &second_guitar_tone(&before, 0, 1)["note"];
        let call = edit(&before, 2, vec![mute(scratch_note, true)]);
        let marked = done(&mut host, call.clone());
        let page = &marked["page"];
        let saved = save(&mut host, page, 3);
        let adopted = read(&mut host, page);
        assert_eq!(adopted["project"], saved["project"]);
        assert_eq!(adopted["score"], page["score"]);
        assert_eq!(adopted["canUndo"], true);
        let retried = done(&mut host, call);
        assert_eq!(retried["reply"], marked["reply"]);
        assert_eq!(retried["page"], adopted);
        let cursor = preview(&mut host, &adopted, 48_000)["cursor"].clone();
        drop(host);

        let mut host = library.host(2);
        let scratch = open(&mut host, "guitar");
        let opened = reopen(&mut host, &scratch);
        assert_eq!(opened["kind"], "opened");
        let opened_page = read(&mut host, &opened["page"]);
        let page = &opened_page;
        assert_eq!(page["project"], saved["project"]);
        assert_eq!(page["canUndo"], false);
        let note = &second_guitar_tone(page, 0, 1)["note"];
        let sibling = &second_guitar_tone(page, 0, 2)["note"];
        assert_ne!(note, scratch_note);
        assert_eq!(second_guitar_tone(page, 0, 1)["palmMute"], true);
        assert!(second_guitar_tone(page, 0, 2).get("palmMute").is_none());
        assert_eq!(preview(&mut host, page, 48_000)["cursor"], cursor);
        refused(
            &mut host,
            edit(page, 4, vec![mute(sibling, true), ring(note, true)]),
            page,
            "conflictingFrettedMarks",
        );
        assert_eq!(&read(&mut host, page), page);
        assert!(!host.needs_close_decision());

        let call = edit(page, 4, vec![mute(note, false), mute(sibling, true)]);
        let changed = done(&mut host, call.clone());
        assert_eq!(done(&mut host, call), changed);
        let page = &changed["page"];
        assert_eq!(page["project"]["dirty"], true);
        assert!(host.needs_close_decision());
        let undone = done(&mut host, submit(page, 5, json!({"do":"undo"})));
        assert_eq!(undone["page"]["project"]["dirty"], false);
        assert_eq!(
            undone["page"]["score"]["parts"],
            opened_page["score"]["parts"]
        );
        let redone = done(&mut host, submit(&undone["page"], 6, json!({"do":"redo"})));
        let page = &redone["page"];
        assert_eq!(page["score"]["parts"], changed["page"]["score"]["parts"]);
        assert_eq!(page["project"]["dirty"], true);
        save(&mut host, page, 7);
        let saved = read(&mut host, page);
        let dirty = done(&mut host, edit(&saved, 8, vec![mute(note, true)]));
        assert_eq!(dirty["page"]["project"]["dirty"], true);
        assert!(host.needs_close_decision());
        drop(host);

        let mut host = library.host(3);
        let scratch = open(&mut host, "guitar");
        let offered = reopen(&mut host, &scratch);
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
        for string in [1, 2] {
            assert_eq!(second_guitar_tone(page, 0, string)["palmMute"], true);
        }
        let plan = preview(&mut host, page, 48_000);
        assert_eq!(
            holds(&plan),
            [
                [60, 0, 12000],
                [64, 0, 12000],
                [64, 0, 24000],
                [64, 24000, 48000]
            ]
        );
        assert_eq!(plan["cursor"], cursor);
        save(&mut host, page, 9);
        drop(host);

        let mut host = library.host(4);
        let scratch = open(&mut host, "guitar");
        let reopened = reopen(&mut host, &scratch);
        assert_eq!(reopened["kind"], "opened");
        let page = &reopened["page"];
        assert_eq!(page["project"], json!({"id":"1","dirty":false}));
        for string in [1, 2] {
            assert_eq!(second_guitar_tone(page, 0, string)["palmMute"], true);
        }
    }
}
