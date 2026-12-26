use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

const TITLE: &str = "Glass < Lanterns";
const ARTIST: &str = "Aster & Moth";
const AUTHOR: &str = "Néri 水 🎸";

fn answer(host: &mut Host, call: Json) -> Json {
    serde_json::from_str(&host.answer(&call.to_string())).unwrap()
}

fn ok(host: &mut Host, call: Json) -> Json {
    let response = answer(host, call);
    assert!(response.get("ok").is_some(), "{response}");
    response["ok"].clone()
}

fn done(host: &mut Host, call: Json) -> Json {
    let result = ok(host, call);
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result
}

fn operation(id: u128) -> String {
    format!("{id:032x}")
}

fn credits(title: &str, artist: &str, author: &str) -> Json {
    json!({"title":title,"artist":artist,"author":author})
}

fn metadata_edit(title: &str, artist: &str, author: &str) -> Json {
    let mut edit = credits(title, artist, author);
    edit["do"] = json!("setSongMetadata");
    edit
}

fn request() -> Json {
    json!({"first":1,"count":4,"step":{"base":"quarter","dots":0},"voice":1})
}

fn open(host: &mut Host, score: &str) -> Json {
    ok(host, json!({"call":"open","score":score,"page":request()}))
}

fn selected_duo(host: &mut Host) -> Json {
    let opened = open(host, "guitarDuo");
    let staff = &opened["score"]["parts"][1]["staves"][0]["staff"];
    let mut page = request();
    page["staff"] = staff.clone();
    page["caret"] = json!({"measure":opened["score"]["measures"][0]["measure"],"onset":"1"});
    let selected = ok(
        host,
        json!({"call":"read","session":opened["score"]["session"],"page":page}),
    );
    assert_eq!(selected["staff"], *staff);
    assert_eq!(caret(&selected)["onset"], "1");
    assert!(caret(&selected)["event"].is_string());
    selected
}

fn caret(page: &Json) -> &Json {
    &page["stops"][page["caret"].as_u64().unwrap() as usize]
}

fn page_request(page: &Json) -> Json {
    let mut request = request();
    let measures = page["score"]["measures"].as_array().unwrap();
    request["first"] = measures[0]["number"].clone();
    request["count"] = json!(measures.len());
    request["staff"] = page["staff"].clone();
    request["voice"] = page["voice"].clone();
    let stop = caret(page);
    request["caret"] = json!({"measure":stop["measure"],"onset":stop["onset"]});
    request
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
        "page":page_request(page)
    })
}

fn edit(page: &Json, id: u128, edits: Vec<Json>) -> Json {
    submit(page, id, json!({"do":"edit","edits":edits}))
}

fn assert_same_music_and_focus(before: &Json, after: &Json) {
    for field in ["session", "parts", "measures", "measureCount"] {
        assert_eq!(after["score"][field], before["score"][field], "{field}");
    }
    for field in ["staff", "voice", "stops", "caret", "constantQuarterTempo"] {
        assert_eq!(after[field], before[field], "{field}");
    }
}

#[test]
fn one_edit_projects_song_metadata_and_exact_retry_keeps_guitar_two() {
    let mut host = Host::default();
    let before = selected_duo(&mut host);
    let call = edit(&before, 1, vec![metadata_edit(TITLE, ARTIST, AUTHOR)]);
    let result = done(&mut host, call.clone());
    let after = &result["page"];
    assert_eq!(before["songMetadata"], credits("", "", ""));
    assert_eq!(after["songMetadata"], credits(TITLE, ARTIST, AUTHOR));
    assert_ne!(after["score"]["revision"], before["score"]["revision"]);
    assert_eq!(after["lastOperation"], operation(1));
    assert_eq!(after["canUndo"], true);
    assert_eq!(after["canRedo"], false);
    assert_same_music_and_focus(&before, after);
    let change = &result["reply"]["change"];
    assert!(change["transaction"].is_string());
    assert_eq!(change["kind"], "edited");
    assert_eq!(change["events"], json!([]));
    assert_eq!(change["notes"], json!([]));
    assert_eq!(done(&mut host, call), result);
}

fn read(host: &mut Host, page: &Json) -> Json {
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":page_request(page)}),
    )
}

#[test]
fn replace_clear_and_replay_through_history_keep_the_requested_caret() {
    let mut host = Host::default();
    let before = selected_duo(&mut host);
    let initial = done(
        &mut host,
        edit(&before, 1, vec![metadata_edit(TITLE, ARTIST, AUTHOR)]),
    );
    let credited = &initial["page"];
    assert_eq!(
        credited["score"]["revision"],
        (before["score"]["revision"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            + 1)
        .to_string()
    );

    let mutation = metadata_edit("Lantern Weather", "", "Néri 水 🌒");
    let stale = ok(&mut host, edit(&before, 2, vec![mutation.clone()]));
    assert_eq!(
        stale["reply"],
        json!({"result":"stale","current":credited["score"]["revision"]})
    );
    assert_eq!(stale["page"], *credited);

    let conflict = ok(&mut host, edit(&before, 1, vec![mutation.clone()]));
    assert_eq!(conflict["reply"]["result"], "refused");
    assert_eq!(conflict["reply"]["refusal"]["reason"], "operationConflict");
    assert_eq!(conflict["page"], *credited);

    let replaced = done(&mut host, edit(credited, 2, vec![mutation]))["page"].clone();
    assert_eq!(
        replaced["songMetadata"],
        credits("Lantern Weather", "", "Néri 水 🌒")
    );
    assert_same_music_and_focus(credited, &replaced);

    let clear_call = edit(&replaced, 3, vec![metadata_edit("", "", "")]);
    let cleared = done(&mut host, clear_call.clone());
    let page = &cleared["page"];
    assert_eq!(page["songMetadata"], credits("", "", ""));
    assert_same_music_and_focus(&replaced, page);

    // History should honor a newly requested exact caret, including an
    // onset that did not occur on the ordinary quarter-note input grid.
    let mut moved_request = page_request(page);
    moved_request["caret"] =
        json!({"measure":page["score"]["measures"][1]["measure"],"onset":"3/2"});
    let moved = ok(
        &mut host,
        json!({"call":"read","session":page["score"]["session"],"page":moved_request}),
    );
    assert_eq!(caret(&moved)["number"], 2);
    assert_eq!(caret(&moved)["onset"], "3/2");
    let undone = done(&mut host, submit(&moved, 4, json!({"do":"undo"})));
    assert_eq!(undone["reply"]["change"]["kind"], "undone");
    let restored = &undone["page"];
    assert_eq!(restored["songMetadata"], replaced["songMetadata"]);
    assert_eq!(restored["canRedo"], true);
    assert_same_music_and_focus(&moved, restored);
    assert_eq!(read(&mut host, restored), *restored);

    let replayed = done(&mut host, clear_call.clone());
    assert_eq!(replayed["reply"], cleared["reply"]);
    assert_eq!(replayed["page"]["songMetadata"], restored["songMetadata"]);
    assert_eq!(
        replayed["page"]["score"]["revision"],
        restored["score"]["revision"]
    );
    assert_same_music_and_focus(&replaced, &replayed["page"]);

    let mut retry = clear_call;
    retry["page"] = page_request(restored);
    let replayed = done(&mut host, retry);
    assert_eq!(replayed["reply"], cleared["reply"]);
    assert_eq!(replayed["page"], *restored);

    let no_change = done(
        &mut host,
        edit(
            restored,
            5,
            vec![metadata_edit("Lantern Weather", "", "Néri 水 🌒")],
        ),
    );
    assert_eq!(no_change["reply"]["change"], json!({"kind":"unchanged"}));
    assert_eq!(
        no_change["reply"]["revision"],
        restored["score"]["revision"]
    );
    assert_eq!(no_change["page"], *restored);

    let redone = done(&mut host, submit(restored, 6, json!({"do":"redo"})));
    assert_eq!(redone["reply"]["change"]["kind"], "redone");
    assert_eq!(redone["page"]["songMetadata"], credits("", "", ""));
    assert_eq!(redone["page"]["canRedo"], false);
    assert_same_music_and_focus(restored, &redone["page"]);
}

#[cfg(unix)]
mod managed {
    use super::*;
    use std::{collections::BTreeMap, fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn new(case: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "tooloud-song-metadata-{}-{case}",
                std::process::id()
            ));
            fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
            Self(root)
        }

        fn host(&self, id: u8) -> Host {
            Host::preview(format!("87654321-89ab-4def-8123-456789abcd{id:02x}"))
                .unwrap()
                .with_preview_library(self.0.clone())
        }

        fn contents(&self) -> BTreeMap<PathBuf, Vec<u8>> {
            fs::read_dir(self.0.join("1"))
                .unwrap()
                .map(|entry| {
                    let entry = entry.unwrap();
                    assert!(entry.file_type().unwrap().is_file());
                    (
                        PathBuf::from(entry.file_name()),
                        fs::read(entry.path()).unwrap(),
                    )
                })
                .collect()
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

    fn save(host: &mut Host, page: &Json, id: u128) -> Json {
        let saved = project(
            host,
            page,
            json!({"action":"save","operation":operation(id)}),
        );
        assert_eq!(saved["kind"], "saved");
        assert_eq!(saved["project"], json!({"id":"1","dirty":false}));
        saved
    }

    fn reopen(host: &mut Host) -> Json {
        let scratch = open(host, "guitar");
        assert_eq!(scratch["songMetadata"], credits("", "", ""));
        project(host, &scratch, json!({"action":"open","id":"1"}))
    }

    #[test]
    fn credits_survive_adoption_reopening_recovery_and_saving_a_clear() {
        let library = Library::new("roundtrip");
        let mut host = library.host(1);
        let before = selected_duo(&mut host);
        let call = edit(&before, 1, vec![metadata_edit(TITLE, ARTIST, AUTHOR)]);
        let entered = done(&mut host, call.clone());
        let page = &entered["page"];
        let saved = save(&mut host, page, 2);
        let adopted = read(&mut host, page);
        assert_eq!(adopted["project"], saved["project"]);
        assert_eq!(adopted["score"], page["score"]);
        assert_eq!(adopted["songMetadata"], credits(TITLE, ARTIST, AUTHOR));
        assert_eq!(adopted["canUndo"], true);
        assert_same_music_and_focus(page, &adopted);
        let retry = done(&mut host, call);
        assert_eq!(retry["reply"], entered["reply"]);
        assert_eq!(retry["page"], adopted);
        drop(host);

        let mut host = library.host(2);
        let opened = reopen(&mut host);
        assert_eq!(opened["kind"], "opened");
        let page = &opened["page"];
        assert_eq!(page["songMetadata"], credits(TITLE, ARTIST, AUTHOR));
        assert_eq!(page["score"]["parts"].as_array().unwrap().len(), 2);
        assert_eq!(page["project"], saved["project"]);
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["canRedo"], false);

        let update = edit(page, 3, vec![metadata_edit("Cloud Glass", ARTIST, AUTHOR)]);
        let updated = done(&mut host, update.clone());
        let dirty = &updated["page"];
        assert_eq!(
            dirty["songMetadata"],
            credits("Cloud Glass", ARTIST, AUTHOR)
        );
        assert_eq!(dirty["project"]["dirty"], true);
        assert_same_music_and_focus(page, dirty);
        assert_eq!(done(&mut host, update), updated);
        let undone = done(&mut host, submit(dirty, 4, json!({"do":"undo"})))["page"].clone();
        assert_eq!(undone["songMetadata"], credits(TITLE, ARTIST, AUTHOR));
        assert_eq!(undone["project"]["dirty"], false);
        let redone = done(&mut host, submit(&undone, 5, json!({"do":"redo"})))["page"].clone();
        assert_eq!(
            redone["songMetadata"],
            credits("Cloud Glass", ARTIST, AUTHOR)
        );
        assert_eq!(redone["project"]["dirty"], true);
        drop(host);

        let mut host = library.host(3);
        let scratch = open(&mut host, "guitar");
        let offered = project(&mut host, &scratch, json!({"action":"open","id":"1"}));
        assert_eq!(offered["kind"], "recovery");
        assert_eq!(offered["hasSaved"], true);
        let recovered = project(
            &mut host,
            &scratch,
            json!({"action":"recover","id":"1","token":offered["token"]}),
        );
        assert_eq!(recovered["kind"], "opened");
        let page = &recovered["page"];
        assert_eq!(page["songMetadata"], credits("Cloud Glass", ARTIST, AUTHOR));
        assert_eq!(page["project"]["dirty"], true);
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["canRedo"], false);
        let cleared = done(&mut host, edit(page, 6, vec![metadata_edit("", "", "")]));
        assert_eq!(cleared["page"]["songMetadata"], credits("", "", ""));
        save(&mut host, &cleared["page"], 7);
        drop(host);

        let mut host = library.host(4);
        let reopened = reopen(&mut host);
        assert_eq!(reopened["kind"], "opened");
        assert_eq!(reopened["page"]["songMetadata"], credits("", "", ""));
        assert_eq!(reopened["page"]["project"], saved["project"]);
    }

    #[test]
    fn bad_wire_shapes_and_refused_values_leave_storage_and_redo_intact() {
        let library = Library::new("atomicity");
        let mut host = library.host(1);
        let scratch = selected_duo(&mut host);
        save(&mut host, &scratch, 1);
        let saved = read(&mut host, &scratch);
        let accepted = done(
            &mut host,
            edit(&saved, 2, vec![metadata_edit(TITLE, ARTIST, AUTHOR)]),
        );
        let undone = done(
            &mut host,
            submit(&accepted["page"], 3, json!({"do":"undo"})),
        );
        let page = &undone["page"];
        assert_eq!(page["project"]["dirty"], false);
        assert_eq!(page["canRedo"], true);
        let storage = library.contents();
        let music_edit = json!({"do":"deleteEvent","event":caret(page)["event"]});
        let canonical = metadata_edit(TITLE, ARTIST, AUTHOR);

        let mut extra = canonical.clone();
        extra["lyricist"] = json!("Unused Credit");
        let mut malformed = vec![
            extra,
            json!(["setSongMetadata", TITLE, ARTIST, AUTHOR]),
            json!({"do":13,"title":TITLE,"artist":ARTIST,"author":AUTHOR}),
        ];
        for (field, invalid_value) in [
            ("title", json!(5)),
            ("artist", Json::Null),
            ("author", json!(false)),
        ] {
            let mut missing = canonical.clone();
            missing.as_object_mut().unwrap().remove(field);
            malformed.push(missing);
            let mut wrong_type = canonical.clone();
            wrong_type[field] = invalid_value;
            malformed.push(wrong_type);
        }

        for bad in malformed {
            let rejected = answer(&mut host, edit(page, 4, vec![music_edit.clone(), bad]));
            assert_eq!(rejected["error"]["reason"], "badCall");
            assert_eq!(read(&mut host, page), *page);
        }
        let duplicated_field = edit(page, 4, vec![canonical.clone()]).to_string().replace(
            "\"title\":\"Glass < Lanterns\"",
            "\"title\":\"First\",\"title\":\"Glass < Lanterns\"",
        );
        let duplicate: Json = serde_json::from_str(&host.answer(&duplicated_field)).unwrap();
        assert_eq!(duplicate["error"]["reason"], "badCall");

        for (title, artist, author) in [
            (" Private Credit".to_owned(), "", ""),
            ("Private Credit".to_owned(), "Line\nbreak", ""),
            ("Private Credit".to_owned(), "", "Credit\u{202e}Spoof"),
            ("x".repeat(161), "", ""),
        ] {
            let refused = ok(
                &mut host,
                edit(page, 4, vec![metadata_edit(&title, artist, author)]),
            );
            let reply = &refused["reply"];
            assert_eq!(reply["result"], "refused");
            assert_eq!(reply["refusal"]["reason"], "badSongMetadata");
            assert_eq!(reply["refusal"]["choices"], json!([]));
            assert!(!reply.to_string().contains("Private Credit"));
            assert_eq!(refused["page"], *page);
        }

        for edits in [
            vec![music_edit.clone(), canonical.clone()],
            vec![canonical.clone(), music_edit],
            vec![canonical.clone(), canonical.clone()],
        ] {
            let refused = ok(&mut host, edit(page, 4, edits));
            assert_eq!(refused["reply"]["result"], "refused");
            assert_eq!(
                refused["reply"]["refusal"]["reason"],
                "mixedSongMetadataEdits"
            );
            assert_eq!(refused["page"], *page);
        }

        assert_eq!(read(&mut host, page), *page);
        assert_eq!(library.contents(), storage);
        let valid = done(&mut host, edit(page, 4, vec![canonical]));
        assert_eq!(
            valid["page"]["songMetadata"],
            credits(TITLE, ARTIST, AUTHOR)
        );
        assert_eq!(valid["page"]["project"]["dirty"], true);
        assert_same_music_and_focus(page, &valid["page"]);
    }
}
