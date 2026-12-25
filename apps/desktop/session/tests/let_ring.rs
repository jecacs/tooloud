use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn answer(host: &mut Host, call: Json) -> Json {
    serde_json::from_str(&host.answer(&call.to_string())).unwrap()
}

fn ok(host: &mut Host, call: Json) -> Json {
    let answer = answer(host, call);
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn done(host: &mut Host, call: Json) -> Json {
    let response = ok(host, call);
    assert_eq!(response["reply"]["result"], "done", "{response}");
    response
}

fn operation(op: u128) -> String {
    format!("{op:032x}")
}

fn request() -> Json {
    json!({"first":1,"count":4,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host, score: &str) -> Json {
    ok(host, json!({"call":"open","score":score,"page":request()}))
}

fn read(host: &mut Host, page: &Json) -> Json {
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":request()}),
    )
}

fn submit(page: &Json, op: u128, action: Json) -> Json {
    json!({
        "call":"submit","page":request(),
        "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":operation(op),"action":action}
    })
}

fn edit(page: &Json, op: u128, edits: Vec<Json>) -> Json {
    submit(page, op, json!({"do":"edit","edits":edits}))
}

fn mark(note: &Json, enabled: bool) -> Json {
    json!({"do":"setLetRing","note":note,"enabled":enabled})
}

fn cell(page: &Json, part: usize, bar: usize, cell: usize) -> &Json {
    &page["score"]["parts"][part]["staves"][0]["bars"][bar]["voices"][0]["cells"][cell]
}

fn first_note(page: &Json, part: usize, bar: usize) -> &Json {
    &cell(page, part, bar, 0)["notes"][0]
}

fn duplicate(page: &Json, op: u128) -> Json {
    let endpoint = &page["score"]["measures"][0];
    let bar = json!({"measure":endpoint["measure"],"number":1});
    submit(
        page,
        op,
        json!({"do":"bars","command":"duplicate","from":bar,"to":bar}),
    )
}

#[test]
fn one_guitar_tone_keeps_its_mark_through_history_refret_and_duplication() {
    let mut host = Host::default();
    let duo = open(&mut host, "guitarDuo");
    let event = &cell(&duo, 1, 0, 0)["event"];
    let chord = done(
        &mut host,
        edit(
            &duo,
            1,
            vec![json!({
                "do":"addFret","event":event,"stop":{"string":2,"fret":1}
            })],
        ),
    );
    let before = &chord["page"];
    let note = &first_note(before, 1, 0)["note"];
    assert_eq!(first_note(before, 1, 0)["stop"]["string"], 1);
    assert!(first_note(before, 1, 0).get("letRing").is_none());

    let call = edit(before, 2, vec![mark(note, true)]);
    let marked = done(&mut host, call.clone());
    let page = &marked["page"];
    let mut parts = before["score"]["parts"].clone();
    parts[1]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"][0]["letRing"] = json!(true);
    assert_eq!(page["score"]["parts"], parts);
    assert_eq!(page["lastOperation"], operation(2));
    assert_eq!(marked["reply"]["change"]["kind"], "edited");
    assert_eq!(marked["reply"]["change"]["notes"], json!([]));
    assert_eq!(marked["reply"]["change"]["events"], json!([]));
    assert_eq!(done(&mut host, call.clone()), marked);

    let undone = done(&mut host, submit(page, 3, json!({"do":"undo"})));
    let undone_page = &undone["page"];
    assert_eq!(undone_page["score"]["parts"], before["score"]["parts"]);
    assert_eq!(
        undone_page["staff"],
        before["score"]["parts"][1]["staves"][0]["staff"]
    );
    assert_eq!(undone_page["canRedo"], true);

    let replayed = done(&mut host, call);
    assert_eq!(replayed["reply"], marked["reply"]);
    assert_eq!(replayed["page"]["score"], undone_page["score"]);
    assert_eq!(replayed["page"]["lastOperation"], operation(3));
    assert_eq!(replayed["page"]["canRedo"], true);

    let after_replay = &replayed["page"];
    let no_change = done(&mut host, edit(after_replay, 4, vec![mark(note, false)]));
    assert_eq!(no_change["reply"]["change"]["kind"], "unchanged");
    assert_eq!(&no_change["page"], after_replay);
    let conflict = ok(&mut host, edit(after_replay, 4, vec![mark(note, true)]));
    assert_eq!(conflict["reply"]["refusal"]["reason"], "operationConflict");
    assert_eq!(&conflict["page"], after_replay);

    let redone = done(&mut host, submit(after_replay, 5, json!({"do":"redo"})));
    assert_eq!(redone["page"]["score"]["parts"], parts);
    assert_eq!(redone["page"]["canRedo"], false);
    let refretted = done(
        &mut host,
        edit(
            &redone["page"],
            6,
            vec![json!({
                "do":"changeFret","note":note,"stop":{"string":1,"fret":2}
            })],
        ),
    );
    let refretted = &refretted["page"];
    assert_eq!(&first_note(refretted, 1, 0)["note"], note);
    assert_eq!(first_note(refretted, 1, 0)["letRing"], true);
    assert_eq!(
        first_note(refretted, 1, 0)["stop"],
        json!({"string":1,"fret":2})
    );

    let duplicated = done(&mut host, duplicate(refretted, 7));
    let page = &duplicated["page"];
    let copy = first_note(page, 1, 1);
    assert_ne!(cell(page, 1, 0, 0)["event"], cell(page, 1, 1, 0)["event"]);
    assert_ne!(&copy["note"], note);
    assert_eq!(copy["letRing"], true);
    assert_eq!(copy["stop"], first_note(refretted, 1, 0)["stop"]);
    assert!(cell(page, 1, 1, 0)["notes"][1].get("letRing").is_none());
    let cleared = done(&mut host, edit(page, 8, vec![mark(&copy["note"], false)]));
    assert!(first_note(&cleared["page"], 1, 1).get("letRing").is_none());
    assert_eq!(first_note(&cleared["page"], 1, 0)["letRing"], true);
}

#[cfg(unix)]
mod managed {
    use super::*;
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn new() -> Self {
            let root =
                std::env::temp_dir().join(format!("tooloud-let-ring-{}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
            Self(root)
        }

        fn host(&self, namespace: &str) -> Host {
            Host::preview(namespace.to_owned())
                .unwrap()
                .with_preview_library(self.0.clone())
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn project(page: &Json, mut action: Json) -> Json {
        action["call"] = json!("project");
        action["session"] = page["score"]["session"].clone();
        action["revision"] = page["score"]["revision"].clone();
        action
    }

    fn save(host: &mut Host, page: &Json, op: u128) -> Json {
        ok(
            host,
            project(page, json!({"action":"save","operation":operation(op)})),
        )
    }

    fn reopen(host: &mut Host) -> Json {
        let scratch = open(host, "guitar");
        let opened = ok(host, project(&scratch, json!({"action":"open","id":"1"})));
        read(host, &opened["page"])
    }

    #[test]
    fn live_and_saved_marks_keep_existing_writer_and_rollback_semantics() {
        let library = Library::new();
        let mut host = library.host("87654321-89ab-4def-8123-456789abcdef");
        let duo = open(&mut host, "guitarDuo");
        let note = &first_note(&duo, 1, 0)["note"];
        let scratch_call = edit(&duo, 1, vec![mark(note, true)]);
        let marked = done(&mut host, scratch_call.clone());
        let duplicated = done(&mut host, duplicate(&marked["page"], 2));
        let page = &duplicated["page"];
        assert!(page.get("project").is_none());
        let saved = save(&mut host, page, 3);
        assert_eq!(saved["project"], json!({"id":"1","dirty":false}));
        let adopted = read(&mut host, page);
        assert_eq!(adopted["score"], page["score"]);
        assert_eq!(adopted["canUndo"], true);
        let retry = done(&mut host, scratch_call.clone());
        assert_eq!(retry["reply"], marked["reply"]);
        assert_eq!(retry["page"], adopted);
        drop(host);

        let mut host = library.host("87654321-89ab-4def-8123-456789abcdee");
        let saved_page = reopen(&mut host);
        assert_eq!(saved_page["project"], saved["project"]);
        assert_eq!(saved_page["canUndo"], false);
        assert_eq!(saved_page["canRedo"], false);
        assert_eq!(first_note(&saved_page, 1, 0)["letRing"], true);
        assert_eq!(first_note(&saved_page, 1, 1)["letRing"], true);
        assert!(first_note(&saved_page, 0, 0).get("letRing").is_none());
        assert_eq!(
            answer(&mut host, scratch_call)["error"]["reason"],
            "closedSession"
        );

        let original = &first_note(&saved_page, 1, 0)["note"];
        let copied = &first_note(&saved_page, 1, 1)["note"];
        let wrong_kind = &cell(&saved_page, 1, 0, 0)["event"];
        let reused_save = answer(&mut host, edit(&saved_page, 3, vec![mark(original, false)]));
        assert_eq!(reused_save["error"]["reason"], "operationConflict");
        assert_eq!(read(&mut host, &saved_page), saved_page);
        for (target, enabled, reason) in [
            (wrong_kind, json!(true), "unknownName"),
            (note, json!(true), "unknownName"),
            (original, json!("true"), "badCall"),
        ] {
            let malformed = json!({"do":"setLetRing","note":target,"enabled":enabled});
            let rejected = answer(
                &mut host,
                edit(&saved_page, 10, vec![mark(original, false), malformed]),
            );
            assert_eq!(rejected["error"]["reason"], reason);
            assert_eq!(read(&mut host, &saved_page), saved_page);
        }

        let cannot_grow = json!({
            "do":"changeDuration","event":wrong_kind,"value":{"base":"whole","dots":0}
        });
        let refused = ok(
            &mut host,
            edit(
                &saved_page,
                10,
                vec![mark(original, false), cannot_grow.clone()],
            ),
        );
        assert_eq!(refused["reply"]["refusal"]["reason"], "overlap");
        assert_eq!(refused["page"], saved_page);
        assert!(!host.needs_close_decision());

        // The rejected batches did not bind this operation ID. Clearing the
        // duplicate is an ordinary managed edit and changes just its own note.
        let clear = edit(&saved_page, 10, vec![mark(copied, false)]);
        let cleared = done(&mut host, clear.clone());
        assert_eq!(done(&mut host, clear), cleared);
        let page = &cleared["page"];
        assert!(first_note(page, 1, 1).get("letRing").is_none());
        assert_eq!(first_note(page, 1, 0)["letRing"], true);
        assert_eq!(page["project"]["dirty"], true);
        assert_eq!(page["canUndo"], true);
        assert!(host.needs_close_decision());
        let stale = ok(
            &mut host,
            edit(&saved_page, 11, vec![mark(original, false)]),
        );
        assert_eq!(stale["reply"]["result"], "stale");
        assert_eq!(&stale["page"], page);
        let refused = ok(
            &mut host,
            edit(page, 11, vec![mark(original, false), cannot_grow]),
        );
        assert_eq!(refused["reply"]["refusal"]["reason"], "overlap");
        assert_eq!(&refused["page"], page);
        let refused = answer(
            &mut host,
            json!({"call":"open","score":"piano","page":request()}),
        );
        assert_eq!(refused["error"]["reason"], "projectDirty");
        assert_eq!(&read(&mut host, page), page);

        let undone = done(&mut host, submit(page, 11, json!({"do":"undo"})));
        let undone = &undone["page"];
        assert_eq!(undone["score"]["parts"], saved_page["score"]["parts"]);
        assert_eq!(undone["project"]["dirty"], false);
        assert_eq!(undone["canUndo"], false);
        assert_eq!(undone["canRedo"], true);
        let redone = done(&mut host, submit(undone, 12, json!({"do":"redo"})));
        let page = &redone["page"];
        assert!(first_note(page, 1, 1).get("letRing").is_none());
        assert_eq!(page["project"]["dirty"], true);
        let saved = save(&mut host, page, 13);
        assert_eq!(saved["project"]["dirty"], false);
        drop(host);

        let mut host = library.host("87654321-89ab-4def-8123-456789abcded");
        let reopened = reopen(&mut host);
        assert_eq!(reopened["project"], saved["project"]);
        assert_eq!(first_note(&reopened, 1, 0)["letRing"], true);
        assert!(first_note(&reopened, 1, 1).get("letRing").is_none());
    }
}

#[test]
fn preview_extends_one_release_until_the_next_attack_on_its_string_or_silence() {
    let mut host = Host::default();
    let guitar = open(&mut host, "guitar");
    let place = |onset| {
        json!({
            "staff":guitar["staff"],"voice":1,"measure":guitar["score"]["measures"][0]["measure"],"onset":onset
        })
    };
    let quarter = json!({"base":"quarter","dots":0});
    let fret = |onset, string, fret| {
        json!({
            "do":"insertFret","at":place(onset),"value":quarter,"stop":{"string":string,"fret":fret}
        })
    };
    let entered = done(
        &mut host,
        edit(
            &guitar,
            1,
            vec![fret("0", 1, 0), fret("1", 2, 1), fret("2", 1, 2)],
        ),
    );
    let preview = |host: &mut Host, page: &Json| {
        let plan = ok(
            host,
            json!({
                "call":"preview","session":page["score"]["session"],"revision":page["score"]["revision"],"rate":48000
            }),
        );
        assert_eq!(plan["rate"], 48_000);
        plan["holds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hold| {
                [
                    hold["key"].clone(),
                    hold["start"].clone(),
                    hold["end"].clone(),
                ]
            })
            .collect::<Vec<_>>()
    };
    let page = &entered["page"];
    assert_eq!(page["constantQuarterTempo"], "120");
    assert_eq!(
        json!(preview(&mut host, page)),
        json!([[64, 0, 24000], [60, 24000, 48000], [66, 48000, 72000]])
    );
    let marked = done(
        &mut host,
        edit(page, 2, vec![mark(&first_note(page, 0, 0)["note"], true)]),
    );
    let page = &marked["page"];
    assert_eq!(
        json!(preview(&mut host, page)),
        json!([[64, 0, 48000], [60, 24000, 48000], [66, 48000, 72000]])
    );

    let middle = &cell(page, 0, 0, 1)["event"];
    let rested = done(
        &mut host,
        edit(
            page,
            3,
            vec![
                json!({"do":"deleteEvent","event":middle}),
                json!({"do":"insertRest","at":place("1"),"value":quarter}),
            ],
        ),
    );
    assert_eq!(
        json!(preview(&mut host, &rested["page"])),
        json!([[64, 0, 24000], [66, 48000, 72000]])
    );
}

#[test]
fn piano_note_refuses_let_ring_and_leaves_history_empty() {
    let mut host = Host::default();
    let piano = open(&mut host, "piano");
    let note = &first_note(&piano, 0, 0)["note"];
    let refused = ok(&mut host, edit(&piano, 1, vec![mark(note, true)]));
    assert_eq!(refused["reply"]["result"], "refused");
    assert_eq!(refused["reply"]["refusal"]["reason"], "wrongInstrument");
    assert_eq!(refused["page"], piano);
    assert_eq!(piano["canUndo"], false);
    assert_eq!(piano["canRedo"], false);
}
