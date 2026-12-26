use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn reply(host: &mut Host, call: Json) -> Json {
    serde_json::from_str(&host.answer(&call.to_string())).unwrap()
}

fn ok(host: &mut Host, call: Json) -> Json {
    let output = reply(host, call);
    output
        .get("ok")
        .unwrap_or_else(|| panic!("{output}"))
        .clone()
}

fn window(first: usize, count: usize) -> Json {
    json!({"first":first,"count":count,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host, score: &str) -> Json {
    ok(
        host,
        json!({"call":"open","score":score,"page":window(1,16)}),
    )
}

fn read(host: &mut Host, view: &Json, page: Json) -> Json {
    ok(
        host,
        json!({"call":"read","session":view["score"]["session"],"page":page}),
    )
}

fn overview(host: &mut Host, view: &Json, first: usize, count: usize) -> Json {
    ok(
        host,
        json!({
            "call":"overview","session":view["score"]["session"],
            "revision":view["score"]["revision"],"first":first,"count":count
        }),
    )
}

fn submit(view: &Json, operation: u128, action: Json, page: Json) -> Json {
    json!({
        "call":"submit","page":page,
        "intent":{
            "session":view["score"]["session"],"expected":view["score"]["revision"],
            "operation":format!("{operation:032x}"),"action":action
        }
    })
}

fn endpoint(measure: &Json) -> Json {
    json!({"measure":measure["measure"],"number":measure["number"]})
}

fn section(view: &Json, operation: u128, at: Json, label: &str, page: Json) -> Json {
    submit(
        view,
        operation,
        json!({"do":"edit","edits":[{"do":"setSection","at":at,"label":label}]}),
        page,
    )
}

fn done(host: &mut Host, call: Json) -> Json {
    let result = ok(host, call);
    assert_eq!(result["reply"]["result"], "done", "{}", result["reply"]);
    result
}

#[test]
fn shared_duo_section_advances_one_revision_and_keeps_music_on_both_tracks() {
    let mut host = Host::default();
    let before = open(&mut host, "guitarDuo");
    let summary = overview(&mut host, &before, 1, 20);
    let mut before_preview = preview(&mut host, &before);
    assert_eq!(before["score"]["measures"][1].get("section"), None);
    let at = endpoint(&before["score"]["measures"][1]);
    let second_staff = before["score"]["parts"][1]["staves"][0]["staff"].clone();
    let mut page = window(1, 16);
    page["staff"] = second_staff.clone();
    page["caret"] = json!({"measure":at["measure"],"onset":"0"});
    let second = read(&mut host, &before, page.clone());
    let call = section(&second, 1, at, "Verse", page);
    let result = done(&mut host, call.clone());
    let after = &result["page"];
    let revision = before["score"]["revision"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert_eq!(after["score"]["revision"], (revision + 1).to_string());
    assert_eq!(after["staff"], second_staff);
    assert_eq!(after["stops"], second["stops"]);
    assert_eq!(after["caret"], second["caret"]);
    assert_eq!(
        after["constantQuarterTempo"],
        before["constantQuarterTempo"]
    );
    assert_eq!(after["score"]["parts"], before["score"]["parts"]);
    assert_eq!(result["reply"]["change"]["kind"], "edited");
    assert_eq!(result["reply"]["change"]["notes"], json!([]));
    assert_eq!(result["reply"]["change"]["events"], json!([]));
    let first = read(&mut host, after, window(1, 16));
    let map = overview(&mut host, after, 1, 20);
    let mut expected = summary["measures"][1].clone();
    expected["section"] = json!("Verse");
    assert_eq!(map["measures"][1], expected);
    assert_eq!(map["parts"], summary["parts"]);
    assert_eq!(
        map["parts"][0]["bars"][1],
        json!({"pitches":0,"percussion":0,"rests":0})
    );
    assert_eq!(map["parts"][1]["bars"][1], map["parts"][0]["bars"][1]);
    before_preview["revision"] = after["score"]["revision"].clone();
    assert_eq!(preview(&mut host, after), before_preview);
    assert_eq!(first["score"]["measures"], after["score"]["measures"]);
    assert_eq!(after["score"]["measures"][1]["section"], "Verse");
    assert_eq!(after["score"]["measures"][0].get("section"), None);
    assert_eq!(done(&mut host, call), result);
}

fn preview(host: &mut Host, view: &Json) -> Json {
    ok(
        host,
        json!({
            "call":"preview","session":view["score"]["session"],
            "revision":view["score"]["revision"],"rate":48000
        }),
    )
}

#[test]
fn checked_endpoints_and_strict_values_refuse_without_changing_the_open_page() {
    let mut host = Host::default();
    let before = open(&mut host, "guitarDuo");
    let page = window(1, 16);
    let at = endpoint(&before["score"]["measures"][1]);
    let set = section(&before, 1, at.clone(), "Verse", page.clone());
    let marked = done(&mut host, set.clone())["page"].clone();
    let mut conflict = set;
    conflict["intent"]["action"]["edits"][0]["label"] = json!("Chorus");
    assert_eq!(
        ok(&mut host, conflict)["reply"]["refusal"]["reason"],
        "operationConflict"
    );

    let stale = section(&before, 2, at.clone(), "Chorus", page.clone());
    assert_eq!(ok(&mut host, stale)["reply"]["result"], "stale");
    for target in [
        json!({"measure":at["measure"],"number":1}),
        json!({"measure":at["measure"],"number":0}),
        json!({"measure":at["measure"],"number":21}),
        json!({"measure":"unissued","number":2}),
    ] {
        let call = section(&marked, 2, target, "Chorus", page.clone());
        assert_eq!(
            ok(&mut host, call)["reply"]["refusal"]["reason"],
            "invalidBarSelection"
        );
    }
    for text in [
        " Confidential",
        "Confidential ",
        "Confi\ndential",
        "Confi\u{2028}dential",
        "Confi\u{2029}dential",
        "Confi\u{202e}dential",
        "Confi\u{2069}dential",
        &"🎸".repeat(33),
        &"x".repeat(180_000),
    ] {
        let call = section(&marked, 2, at.clone(), text, page.clone());
        let reply = ok(&mut host, call);
        assert_eq!(reply["reply"]["refusal"]["reason"], "badSectionLabel");
        assert!(!reply.to_string().contains("Confidential"));
    }
    for edit in [
        json!({"do":"setSection","at":at}),
        json!({"do":"setSection","at":at,"label":null}),
        json!({"do":"setSection","at":at,"label":["Confidential"]}),
        json!({"do":"setSection","at":[at["measure"],2],"label":"Confidential"}),
        json!({"do":"setSection","at":at,"label":"Confidential","staff":marked["staff"]}),
        json!({"do":"setSection","at":marked["score"]["measures"][1],"label":"Confidential"}),
    ] {
        let call = submit(
            &marked,
            2,
            json!({"do":"edit","edits":[edit]}),
            page.clone(),
        );
        let reply = reply(&mut host, call);
        assert_eq!(reply["error"]["reason"], "badCall");
        assert!(!reply.to_string().contains("Confidential"));
    }
    let call = submit(
        &marked,
        2,
        json!({"do":"edit","edits":[
            {"do":"setSection","at":at,"label":"New label"},
            {"do":"insertRest","at":{"measure":at["measure"],"onset":"0","staff":marked["staff"],"voice":1},
                "value":{"base":"quarter","dots":0}}
        ]}),
        page.clone(),
    );
    assert_eq!(
        ok(&mut host, call)["reply"]["refusal"]["reason"],
        "mixedSectionEdits"
    );
    assert_eq!(read(&mut host, &marked, page.clone()), marked);

    let call = section(&marked, 2, at.clone(), "Verse", page.clone());
    let unchanged = done(&mut host, call);
    assert_eq!(unchanged["reply"]["change"]["kind"], "unchanged");
    assert_eq!(unchanged["page"], marked);
    let cleared = done(&mut host, section(&marked, 3, at, "", page.clone()))["page"].clone();
    assert_eq!(cleared["score"]["measures"][1].get("section"), None);
    let restored = done(
        &mut host,
        submit(&cleared, 4, json!({"do":"undo"}), page.clone()),
    );
    assert_eq!(restored["page"]["score"]["measures"][1]["section"], "Verse");
    let removed = done(
        &mut host,
        submit(&restored["page"], 5, json!({"do":"redo"}), page),
    );
    assert_eq!(removed["page"]["score"]["measures"][1].get("section"), None);
}

#[test]
fn section_labels_follow_named_bars_on_pages_one_seventeen_and_256() {
    let mut host = Host::default();
    let mut page = open(&mut host, "longGuitar");
    let first = overview(&mut host, &page, 1, 256);
    let label = "🎸".repeat(32);
    for (id, number) in [(1, 1), (2, 17), (3, 256)] {
        let first_bar = (number - 1) / 16 * 16 + 1;
        let measure = &first["measures"][number - 1];
        // An issued overview endpoint can be used even before that
        // detailed page has been opened.
        let result = done(
            &mut host,
            section(&page, id, endpoint(measure), &label, window(first_bar, 16)),
        );
        page = result["page"].clone();
        assert_eq!(page["score"]["measures"].as_array().unwrap().len(), 16);
        let head = &page["score"]["measures"][number - first_bar];
        assert_eq!(endpoint(head), *measure);
        assert_eq!(head["section"], label);
    }
    let whole = overview(&mut host, &page, 1, 256);
    assert_eq!(whole["measures"].as_array().unwrap().len(), 256);
    assert_eq!(whole["parts"], first["parts"]);
    for (index, point) in whole["measures"].as_array().unwrap().iter().enumerate() {
        assert_eq!(endpoint(point), first["measures"][index]);
        if [1, 17, 256].contains(&(index + 1)) {
            assert_eq!(point["section"], label);
        } else {
            assert_eq!(point.get("section"), None);
        }
    }
    assert_eq!(
        overview(&mut host, &page, 17, 1)["measures"],
        json!([whole["measures"][16]])
    );
    assert_eq!(
        reply(
            &mut host,
            json!({
                "call":"overview","session":page["score"]["session"],
                "revision":page["score"]["revision"],"first":1,"count":257
            })
        )["error"]["reason"],
        "overviewRange"
    );
}

fn bars(view: &Json, id: u128, command: &str, at: &Json) -> Json {
    let mut action = json!({"do":"bars","command":command,"from":at,"to":at});
    if matches!(command, "paste" | "pasteInsert") {
        action["clipboard"] = view["clipboard"]["token"].clone();
    }
    submit(view, id, action, window(1, 16))
}

#[test]
fn whole_bar_edits_transfer_music_and_keep_sections_with_their_own_ids() {
    let mut host = Host::default();
    let before = open(&mut host, "guitarDuo");
    let source = endpoint(&before["score"]["measures"][0]);
    let target = endpoint(&before["score"]["measures"][1]);
    let verse = done(
        &mut host,
        section(&before, 1, source.clone(), "Verse", window(1, 16)),
    )["page"]
        .clone();
    let bridge = done(
        &mut host,
        section(&verse, 2, target.clone(), "Bridge", window(1, 16)),
    )["page"]
        .clone();

    let copy = done(&mut host, bars(&bridge, 3, "copy", &source))["page"].clone();
    assert_eq!(copy["score"], bridge["score"]);
    let paste = done(&mut host, bars(&copy, 4, "paste", &target))["page"].clone();
    let activity = overview(&mut host, &paste, 1, 2);
    for part in activity["parts"].as_array().unwrap() {
        assert!(part["bars"][1]["pitches"].as_u64().unwrap() > 0);
        assert_eq!(part["bars"][1], part["bars"][0]);
    }
    assert_eq!(paste["score"]["measures"][0]["section"], "Verse");
    assert_eq!(paste["score"]["measures"][1]["section"], "Bridge");
    let cut = done(&mut host, bars(&paste, 5, "cut", &source))["page"].clone();
    assert_eq!(cut["score"]["measures"][0]["section"], "Verse");
    let clear = done(&mut host, bars(&cut, 6, "clear", &target))["page"].clone();
    assert_eq!(clear["score"]["measures"][1]["section"], "Bridge");
    let activity = overview(&mut host, &clear, 1, 2);
    for part in activity["parts"].as_array().unwrap() {
        assert_eq!(part["bars"][0]["pitches"], 0);
        assert_eq!(part["bars"][1]["pitches"], 0);
    }

    let inserted = done(&mut host, bars(&clear, 7, "pasteInsert", &target))["page"].clone();
    assert_eq!(inserted["score"]["measures"][1].get("section"), None);
    let moved = &inserted["score"]["measures"][2];
    assert_eq!(moved["number"], 3);
    assert_eq!(moved["measure"], target["measure"]);
    assert_eq!(moved["section"], "Bridge");
    let invalid = section(&inserted, 8, target.clone(), "Chorus", window(1, 16));
    assert_eq!(
        ok(&mut host, invalid)["reply"]["refusal"]["reason"],
        "invalidBarSelection"
    );

    // Duplicate the named Verse bar after restoring its music from the cut.
    let restored = done(&mut host, bars(&inserted, 8, "paste", &source))["page"].clone();
    let duplicate = done(&mut host, bars(&restored, 9, "duplicate", &source))["page"].clone();
    assert_eq!(duplicate["score"]["measures"][0]["section"], "Verse");
    assert_eq!(duplicate["score"]["measures"][1].get("section"), None);
    assert_ne!(
        duplicate["score"]["measures"][1]["measure"],
        inserted["score"]["measures"][1]["measure"]
    );
    let bridge = &duplicate["score"]["measures"][3];
    assert_eq!(bridge["section"], "Bridge");
    let deleted = done(&mut host, bars(&duplicate, 10, "delete", &source))["page"].clone();
    let map = overview(&mut host, &deleted, 1, 20);
    assert!(
        map["measures"]
            .as_array()
            .unwrap()
            .iter()
            .all(|head| head["measure"] != source["measure"])
    );
    assert_eq!(map["measures"][2]["section"], "Bridge");
    let undone = done(
        &mut host,
        submit(&deleted, 11, json!({"do":"undo"}), window(1, 16)),
    );
    assert_eq!(undone["page"]["score"]["measures"][0]["section"], "Verse");
}

#[cfg(unix)]
mod managed {
    use super::*;
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("tooloud-sections-{}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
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

    #[test]
    fn section_edits_survive_first_save_fresh_open_and_unsaved_recovery() {
        let library = Library::new();
        let mut host = library.host(1);
        let before = open(&mut host, "guitarDuo");
        let at = endpoint(&before["score"]["measures"][1]);
        let call = section(&before, 1, at, "Verse", window(1, 16));
        let result = done(&mut host, call.clone());
        let scratched = &result["page"];
        let saved = project(
            &mut host,
            scratched,
            json!({"action":"save","operation":format!("{:032x}",2)}),
        );
        assert_eq!(saved["kind"], "saved");
        let id = &saved["project"]["id"];
        let adopted = done(&mut host, call);
        assert_eq!(adopted["reply"], result["reply"]);
        assert_eq!(adopted["page"]["project"]["dirty"], false);
        assert_eq!(adopted["page"]["score"], scratched["score"]);
        drop(host);

        let mut host = library.host(2);
        let scratch = open(&mut host, "guitar");
        let fresh = project(&mut host, &scratch, json!({"action":"open","id":id}));
        assert_eq!(fresh["kind"], "opened");
        let page = &fresh["page"];
        assert_eq!(page["score"]["measures"][1]["section"], "Verse");
        assert_eq!(page["canUndo"], false);
        let at = endpoint(&page["score"]["measures"][1]);
        let update = section(page, 3, at, "Chorus", window(1, 16));
        let dirty = done(&mut host, update.clone());
        assert_eq!(dirty["page"]["score"]["measures"][1]["section"], "Chorus");
        assert_eq!(dirty["page"]["project"]["dirty"], true);
        let undo = done(
            &mut host,
            submit(&dirty["page"], 4, json!({"do":"undo"}), window(1, 16)),
        );
        assert_eq!(undo["page"]["score"]["measures"][1]["section"], "Verse");
        let redo = done(
            &mut host,
            submit(&undo["page"], 5, json!({"do":"redo"}), window(1, 16)),
        );
        assert_eq!(redo["page"]["score"]["measures"][1]["section"], "Chorus");
        assert_eq!(done(&mut host, update)["reply"], dirty["reply"]);
        drop(host);

        let mut host = library.host(3);
        let scratch = open(&mut host, "guitar");
        let offer = project(&mut host, &scratch, json!({"action":"open","id":id}));
        assert_eq!(offer["kind"], "recovery");
        assert_eq!(offer["hasSaved"], true);
        let recovered = project(
            &mut host,
            &scratch,
            json!({"action":"recover","id":id,"token":offer["token"]}),
        );
        let page = &recovered["page"];
        assert_eq!(page["score"]["measures"][1]["section"], "Chorus");
        assert_eq!(page["project"]["dirty"], true);
        assert_eq!(
            overview(&mut host, page, 2, 1)["measures"][0]["section"],
            "Chorus"
        );
        let clear = section(
            page,
            6,
            endpoint(&page["score"]["measures"][1]),
            "",
            window(1, 16),
        );
        let cleared = done(&mut host, clear);
        assert_eq!(cleared["page"]["score"]["measures"][1].get("section"), None);
        let saved = project(
            &mut host,
            &cleared["page"],
            json!({"action":"save","operation":format!("{:032x}",7)}),
        );
        assert_eq!(saved["project"]["dirty"], false);
        drop(host);

        let mut host = library.host(4);
        let scratch = open(&mut host, "guitar");
        let reopened = project(&mut host, &scratch, json!({"action":"open","id":id}));
        assert_eq!(reopened["kind"], "opened");
        assert_eq!(
            reopened["page"]["score"]["measures"][1].get("section"),
            None
        );
    }
}
