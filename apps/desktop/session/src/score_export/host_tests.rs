use serde_json::{Value, json};

use super::*;

const NAMESPACE: &str = "01234567-89ab-4def-8123-456789abcdef";

fn request(session: &str, revision: &str, operation: usize, action: Value) -> Value {
    json!({
        "call": "scoreExport", "session": session, "revision": revision,
        "operation": format!("{operation:032x}"), "format": "midi", "stem": "Local étude",
        "action": action,
    })
}

fn ask(host: &mut Host, call: &Value) -> Value {
    serde_json::from_str(&host.answer(&call.to_string())).unwrap()
}

fn ok(host: &mut Host, call: &Value) -> Value {
    let response = ask(host, call);
    assert!(response.get("ok").is_some(), "{response}");
    response["ok"].clone()
}

#[test]
fn raw_requests_reject_duplicate_and_non_object_records_with_bounded_errors() {
    let mut host = Host::default();
    let identity = request("s1", "3", 1, json!({"do":"check"}));
    let review = json!({
        "ticket": "c".repeat(32), "folder":"previewExports", "fileName":"Local étude.mid",
        "bytes":1, "sha256":"d".repeat(64), "parts":1, "writtenBars":8, "performedBars":8,
        "issues":[{"code":"tempoRounded","count":1,"message":"Tempo was rounded.","bar":1}]
    });
    let mut write = identity.clone();
    write["action"] = json!({"do":"write", "review": review});
    assert_eq!(ok(&mut host, &identity)["kind"], "unknown");
    assert_eq!(ok(&mut host, &write)["kind"], "unknown");

    for (base, from, to) in [
        (
            &identity,
            r#""do":"check""#,
            r#""do":"check","do":"review""#,
        ),
        (
            &identity,
            r#""call":"scoreExport""#,
            r#""call":"scoreExport","call":"scoreExport""#,
        ),
        (
            &identity,
            r#""call":"scoreExport""#,
            r#""call":{"scoreExport":null}"#,
        ),
        (&identity, r#""call":"scoreExport""#, r#""call":5"#),
        (
            &identity,
            r#""session":"s1""#,
            r#""session":"s1","session":"s1""#,
        ),
        (&identity, r#""do":"check""#, r#""do":2"#),
        (&identity, r#"{"do":"check"}"#, r#"["check"]"#),
        (&identity, r#""revision":"3""#, r#""revision":3"#),
        (&identity, r#""revision":"3""#, r#""revision":null"#),
        (&identity, r#""format":"midi""#, r#""format":0"#),
        (&identity, r#""format":"midi""#, r#""format":{"midi":null}"#),
        (
            &identity,
            r#""stem":"Local étude""#,
            r#""stem":"Local étude","privateKeyInsideInvalidRequest":true"#,
        ),
        (&write, r#""bytes":1"#, r#""bytes":1,"bytes":1"#),
        (&write, r#""count":1"#, r#""count":1,"count":1"#),
        (&write, r#""bar":1"#, r#""bar":null"#),
        (&write, r#""bar":1"#, r#""bar":9"#),
        (&write, r#""count":1"#, r#""count":0"#),
        (&write, r#""bytes":1"#, r#""bytes":0"#),
    ] {
        let line = base.to_string();
        let malformed = line.replacen(from, to, 1);
        assert_ne!(line, malformed, "{from}");
        let answer = host.answer(&malformed);
        let parsed: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(parsed["error"]["reason"], "badCall", "{answer}");
        assert!(!answer.contains("privateKeyInsideInvalidRequest"));
        assert!(answer.len() < 256, "{answer}");
    }

    for action in [
        json!({"do":"write"}),
        json!({"do":"write","review":null}),
        json!({"do":"write","review":[1,2,3]}),
        json!({"do":"review","review":null}),
        json!({"do":"review","review":review}),
        json!({"do":"cancel","extra":false}),
        Value::Null,
    ] {
        let error = ask(&mut host, &request("s1", "3", 1, action));
        assert_eq!(error["error"]["reason"], "badCall", "{error}");
    }
    let line = format!(r#"["scoreExport",{identity}]"#);
    assert_eq!(
        serde_json::from_str::<Value>(&host.answer(&line)).unwrap()["error"]["reason"],
        "badCall"
    );
    assert!(host.score_exports.operations.is_empty());
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod local {
    use super::*;
    use std::{
        fs,
        os::unix::fs::DirBuilderExt,
        path::{Path, PathBuf},
    };

    struct Root(PathBuf);

    impl Root {
        fn new() -> Self {
            let mut nonce = [0; 16];
            getrandom::fill(&mut nonce).unwrap();
            let temp = std::env::temp_dir().canonicalize().unwrap();
            let path = temp.join(format!(
                "too-loud-export-host-{:032x}",
                u128::from_be_bytes(nonce)
            ));
            private(&path);
            Self(path)
        }

        fn folder(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            private(&path);
            path
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn private(path: &Path) {
        fs::DirBuilder::new().mode(0o700).create(path).unwrap();
    }

    fn open(host: &mut Host, tab: bool) -> Value {
        let mut call = json!({"call":"open","score":"bass4","page":{
            "first":1,"count":4,"step":{"base":"quarter","dots":0},"voice":1
        }});
        if tab {
            call["documentOperation"] = json!(format!("{:032x}", host.opened + 10_000));
        }
        ok(host, &call)
    }

    fn bass(host: &mut Host, tab: bool) -> Value {
        let page = open(host, tab);
        let score = &page["score"];
        let staff = &page["staff"];
        let edit = host.opened;
        let reply = ok(
            host,
            &json!({
                "call":"submit",
                "intent":{
                    "session":score["session"], "expected":score["revision"], "operation":format!("{edit:032x}"),
                    "action":{"do":"edit","edits":[{
                        "do":"insertFret",
                        "at":{"staff":staff,"voice":1,"measure":score["measures"][0]["measure"],"onset":"0"},
                        "value":{"base":"quarter","dots":0},"stop":{"string":4,"fret":0}
                    }]}
                },
            "page":{"staff":staff,"first":1,"count":4,"step":{"base":"quarter","dots":0},"voice":1}
            }),
        );
        assert_eq!(reply["reply"]["result"], "done");
        reply["page"]["score"].clone()
    }

    fn for_score(score: &Value, id: usize, action: Value) -> Value {
        request(
            score["session"].as_str().unwrap(),
            score["revision"].as_str().unwrap(),
            id,
            action,
        )
    }

    #[test]
    fn early_cancel_fences_only_its_operation_and_all_bindings_count_toward_capacity() {
        let root = Root::new();
        let target = root.folder("exports");
        let mut host = Host::preview(NAMESPACE.to_owned())
            .unwrap()
            .with_preview_exports(target.clone());
        let score = bass(&mut host, true);
        let review = for_score(&score, 1, json!({"do":"review"}));
        let ready = ok(&mut host, &review);
        assert_eq!(ready["kind"], "ready");

        for id in 2..=MAX_OPERATIONS {
            assert_eq!(
                ok(&mut host, &for_score(&score, id, json!({"do":"check"})))["kind"],
                "unknown"
            );
            let cancelled = ok(&mut host, &for_score(&score, id, json!({"do":"cancel"})));
            assert_eq!(cancelled["kind"], "cancelled");
            assert_eq!(
                cancelled,
                ok(&mut host, &for_score(&score, id, json!({"do":"review"})))
            );
        }
        assert_eq!(host.score_exports.operations.len(), MAX_OPERATIONS);
        assert_eq!(
            ok(
                &mut host,
                &for_score(&score, MAX_OPERATIONS + 1, json!({"do":"review"}))
            )["kind"],
            "failed"
        );
        assert_eq!(
            ok(
                &mut host,
                &for_score(&score, MAX_OPERATIONS + 1, json!({"do":"cancel"}))
            )["kind"],
            "failed"
        );
        assert_eq!(ok(&mut host, &review), ready);
        assert!(fs::read_dir(target).unwrap().next().is_none());
    }

    #[test]
    fn a_forged_echo_changes_no_decision_and_a_written_receipt_survives_close() {
        let root = Root::new();
        let target = root.folder("exports");
        let mut host = Host::preview(NAMESPACE.to_owned())
            .unwrap()
            .with_preview_exports(target.clone());
        let score = bass(&mut host, true);
        let review = for_score(&score, 1, json!({"do":"review"}));
        let ready = ok(&mut host, &review);
        let receipt = &ready["review"];
        assert_eq!(ready["kind"], "ready");
        assert_eq!(receipt["fileName"], "Local étude.mid");
        assert_eq!(receipt["performedBars"], 8);

        let mut forged = receipt.clone();
        forged["sha256"] = json!("c".repeat(64));
        let wrong = for_score(&score, 1, json!({"do":"write","review":forged}));
        let exact = for_score(&score, 1, json!({"do":"write","review":receipt}));
        assert_eq!(
            ask(&mut host, &wrong)["error"]["reason"],
            "operationConflict"
        );
        assert_eq!(
            ok(&mut host, &for_score(&score, 1, json!({"do":"check"}))),
            ready
        );
        assert!(fs::read_dir(&target).unwrap().next().is_none());
        let placed = ok(&mut host, &exact);
        assert_eq!(placed["kind"], "written");
        assert_eq!(placed["review"], *receipt);
        assert!(host.score_exports.pending.is_none());

        let file = target.join("Local étude.mid");
        assert_eq!(
            format!("{:x}", Sha256::digest(fs::read(&file).unwrap())),
            receipt["sha256"].as_str().unwrap()
        );
        fs::remove_file(file).unwrap();
        let close = json!({
            "call":"project","session":score["session"],"revision":score["revision"],
            "action":"closeProject","operation":format!("{:032x}", 2),"discard":true
        });
        assert_eq!(ok(&mut host, &close)["kind"], "closed");
        assert_eq!(
            ask(&mut host, &wrong)["error"]["reason"],
            "operationConflict"
        );
        assert_eq!(ok(&mut host, &exact), placed);
        assert_eq!(
            ok(&mut host, &for_score(&score, 1, json!({"do":"cancel"}))),
            placed
        );
        assert!(fs::read_dir(target).unwrap().next().is_none());
    }

    #[test]
    fn save_adoption_retires_bytes_without_a_revision_change_and_clean_save_keeps_scope() {
        let root = Root::new();
        let target = root.folder("exports");
        let library = root.folder("projects");
        let mut host = Host::preview(NAMESPACE.to_owned())
            .unwrap()
            .with_preview_exports(target)
            .with_preview_library(library);
        let score = bass(&mut host, true);
        let review = for_score(&score, 1, json!({"do":"review"}));
        assert_eq!(ok(&mut host, &review)["kind"], "ready");
        let save = |op| {
            json!({
                "call":"project","session":score["session"],"revision":score["revision"],
                "action":"save","operation":format!("{op:032x}"),
            })
        };
        assert_eq!(ok(&mut host, &save(2))["kind"], "saved");
        assert!(host.score_exports.pending.is_none());
        assert_eq!(ok(&mut host, &review)["kind"], "stale");

        let next = for_score(&score, 2, json!({"do":"review"}));
        let ready = ok(&mut host, &next);
        assert_eq!(ready["kind"], "ready");
        assert_eq!(ok(&mut host, &save(3))["kind"], "saved");
        assert_eq!(ok(&mut host, &next), ready);
    }

    #[test]
    fn legacy_replacement_retires_the_only_buffer_and_pending_identity() {
        let root = Root::new();
        let target = root.folder("exports");
        let mut host = Host::preview(NAMESPACE.to_owned())
            .unwrap()
            .with_preview_exports(target);
        let score = bass(&mut host, false);
        let review = for_score(&score, 1, json!({"do":"review"}));
        assert_eq!(ok(&mut host, &review)["kind"], "ready");
        let next = open(&mut host, false);
        assert_ne!(score["session"], next["score"]["session"]);
        assert!(host.score_exports.pending.is_none());
        assert_eq!(ok(&mut host, &review)["kind"], "stale");
        assert_eq!(
            ask(&mut host, &for_score(&score, 2, json!({"do":"review"})))["error"]["reason"],
            "closedSession"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pending_native_folder_pins_are_released_on_supersession_cancel_and_close() {
        fn pins(home: &Path, target: &Path) -> usize {
            fs::read_dir("/proc/self/fd")
                .unwrap()
                .filter_map(|entry| fs::read_link(entry.ok()?.path()).ok())
                .filter(|path| path == home || path == target)
                .count()
        }

        let root = Root::new();
        let home = fs::canonicalize(&root.0).unwrap();
        let target = fs::canonicalize(root.folder("Too Loud Exports")).unwrap();
        let mut host = Host::default().with_native_exports(home.clone());
        let score = bass(&mut host, true);
        assert_eq!(pins(&home, &target), 0);

        let first = for_score(&score, 1, json!({"do":"review"}));
        assert_eq!(ok(&mut host, &first)["kind"], "ready");
        assert_eq!(pins(&home, &target), 2);
        let second = for_score(&score, 2, json!({"do":"review"}));
        assert_eq!(ok(&mut host, &second)["kind"], "ready");
        assert_eq!(ok(&mut host, &first)["kind"], "stale");
        assert_eq!(pins(&home, &target), 2);

        let cancel = for_score(&score, 2, json!({"do":"cancel"}));
        assert_eq!(ok(&mut host, &cancel)["kind"], "cancelled");
        assert_eq!(pins(&home, &target), 0);

        let third = for_score(&score, 3, json!({"do":"review"}));
        assert_eq!(ok(&mut host, &third)["kind"], "ready");
        assert_eq!(pins(&home, &target), 2);
        let close = json!({
            "call":"project","session":score["session"],"revision":score["revision"],
            "action":"closeProject","operation":format!("{:032x}", 4),"discard":true
        });
        assert_eq!(ok(&mut host, &close)["kind"], "closed");
        assert_eq!(pins(&home, &target), 0);
        assert_eq!(ok(&mut host, &third)["kind"], "stale");
        assert!(fs::read_dir(target).unwrap().next().is_none());
    }
}
