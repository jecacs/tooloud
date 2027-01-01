//! Exercise the public JSON and local file contracts without the writer helpers.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, DirBuilder},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink},
        net::UnixListener,
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const NAMESPACE: &str = "01234567-89ab-4def-8123-456789abcdef";
static NEXT_ROOT: AtomicU64 = AtomicU64::new(1);

struct Sandbox {
    root: PathBuf,
    exports: PathBuf,
    projects: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let parent = std::env::temp_dir().canonicalize().unwrap();
        let root = loop {
            let number = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
            let dir = parent.join(format!("too-loud-export-{}-{number}", std::process::id()));
            match DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => break dir,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(e) => panic!("create test directory: {e}"),
            }
        };
        let exports = root.join("exports");
        let projects = root.join("projects");
        for dir in [&exports, &projects] {
            DirBuilder::new().mode(0o700).create(dir).unwrap();
        }
        Self {
            root,
            exports,
            projects,
        }
    }

    fn host(&self) -> Host {
        self.host_with(self.exports.clone(), self.projects.clone())
    }

    fn host_with(&self, exports: PathBuf, projects: PathBuf) -> Host {
        Host::preview(NAMESPACE.to_owned())
            .unwrap()
            .with_preview_library(projects)
            .with_preview_exports(exports)
    }

    fn files(&self) -> Vec<String> {
        let mut files: Vec<_> = fs::read_dir(&self.exports)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        files
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn operation(id: u128) -> String {
    format!("{id:032x}")
}

fn answer(host: &mut Host, request: &Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn ok(host: &mut Host, request: &Json) -> Json {
    let response = answer(host, request);
    assert!(response.get("ok").is_some(), "{response}");
    response["ok"].clone()
}

fn error(host: &mut Host, request: &Json, reason: &str) {
    let response = answer(host, request);
    assert_eq!(response["error"]["reason"], reason, "{response}");
    let message = response["error"]["message"].as_str().unwrap();
    assert!(!message.is_empty() && message.len() <= 256, "{response}");
}

fn window() -> Json {
    json!({"first":1,"count":8,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host, tab: Option<u128>) -> Json {
    let mut request = json!({"call":"open","score":"bass4","page":window()});
    if let Some(id) = tab {
        request["documentOperation"] = json!(operation(id));
    }
    ok(host, &request)
}

fn read(host: &mut Host, page: &Json) -> Json {
    ok(
        host,
        &json!({"call":"read","session":page["score"]["session"],"page":window()}),
    )
}

fn submit(host: &mut Host, page: &Json, id: u128, action: Json) -> Json {
    submit_with_window(host, page, id, action, window())
}

fn submit_with_window(host: &mut Host, page: &Json, id: u128, action: Json, window: Json) -> Json {
    let response = ok(
        host,
        &json!({"call":"submit","page":window,"intent":{
            "session":page["score"]["session"], "expected":page["score"]["revision"],
            "operation":operation(id), "action":action
        }}),
    );
    assert_eq!(response["reply"]["result"], "done", "{}", response["reply"]);
    response["page"].clone()
}

fn add_note(host: &mut Host, page: &Json, id: u128, onset: &str, fret: u8) -> Json {
    submit(
        host,
        page,
        id,
        json!({"do":"edit","edits":[{
            "do":"insertFret","at":{"staff":page["staff"],"voice":1,
            "measure":page["score"]["measures"][0]["measure"],"onset":onset},
            "value":{"base":"quarter","dots":0},"stop":{"string":4,"fret":fret}
        }]}),
    )
}

fn one_note_bass(host: &mut Host, tab: u128, fret: u8) -> Json {
    let page = open(host, Some(tab));
    add_note(host, &page, 1000 + tab, "0", fret)
}

fn request(page: &Json, id: u128, format: &str, stem: &str) -> Json {
    json!({"call":"scoreExport","session":page["score"]["session"],
        "revision":page["score"]["revision"],"operation":operation(id),
        "format":format,"stem":stem,"action":{"do":"review"}
    })
}

fn with_action(request: &Json, action: Json) -> Json {
    let mut next = request.clone();
    next["action"] = action;
    next
}

fn result(host: &mut Host, request: &Json, kind: &str) -> Json {
    let result = ok(host, request);
    assert_eq!(result["kind"], kind, "{result}");
    for key in ["session", "revision", "operation", "format", "stem"] {
        assert_eq!(result[key], request[key], "{key}");
    }
    result
}

fn approve(request: &Json, reviewed: &Json) -> Json {
    with_action(request, json!({"do":"write","review":reviewed["review"]}))
}

fn cancel(request: &Json) -> Json {
    with_action(request, json!({"do":"cancel"}))
}

fn check(request: &Json) -> Json {
    with_action(request, json!({"do":"check"}))
}

fn project(host: &mut Host, page: &Json, id: u128, action: &str) -> Json {
    let mut request = json!({"call":"project","action":action,
        "session":page["score"]["session"],"revision":page["score"]["revision"],
        "operation":operation(id)
    });
    if action == "closeProject" {
        request["discard"] = json!(true);
        request["quit"] = json!(false);
    }
    ok(host, &request)
}

fn output(path: &Path, review: &Json, prefix: &[u8]) -> Vec<u8> {
    let bytes = fs::read(path).unwrap();
    let meta = fs::symlink_metadata(path).unwrap();
    assert!(meta.is_file());
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    assert_eq!(meta.nlink(), 1);
    assert!(bytes.starts_with(prefix), "unexpected file header");
    assert_eq!(review["bytes"], bytes.len());
    assert_eq!(review["sha256"], format!("{:x}", Sha256::digest(&bytes)));
    bytes
}

#[test]
fn ghost_export_of_an_authored_note_keeps_separate_checked_approvals() {
    let sandbox = Sandbox::new();
    let host = &mut sandbox.host();
    let opening = ok(
        host,
        &json!({"call":"open","score":"guitar","page":window(),"documentOperation":operation(1)}),
    );
    let plain = submit(
        host,
        &opening,
        99,
        json!({"do":"edit","edits":[{
            "do":"insertFret",
            "at":{"staff":opening["staff"],"voice":1,"measure":opening["score"]["measures"][0]["measure"],"onset":"0"},
            "value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":0}
        }]}),
    );
    assert_ghost_exports(&sandbox, host, plain);
}

#[test]
#[cfg(target_os = "linux")]
fn ghost_export_of_an_imported_note_keeps_separate_checked_approvals() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::{
        thread,
        time::{Duration, Instant},
    };

    const SCORE: &[u8] = include_bytes!("../../../../tests/fixtures/import/guitar.musicxml");
    let sandbox = Sandbox::new();
    let host = &mut sandbox.host();
    let opening = open(host, Some(1));
    let token = ok(
        host,
        &json!({"call":"importStart","session":opening["score"]["session"],
        "revision":opening["score"]["revision"],"name":"guitar.musicxml","generation":"1",
        "size":SCORE.len()}),
    )["token"]
        .clone();
    ok(
        host,
        &json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(SCORE)}),
    );
    ok(host, &json!({"call":"importFinish","token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let status = ok(host, &json!({"call":"importStatus","token":token}));
        match status["state"].as_str() {
            Some("review") => {
                assert_eq!(status["report"]["editable"], true, "{status}");
                break;
            }
            Some("parsing") if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10))
            }
            _ => panic!("The one-bar exercise did not reach import review: {status}"),
        }
    }
    let plain = ok(
        host,
        &json!({"call":"importAccept","token":token,"operation":operation(1)}),
    )["page"]
        .clone();
    assert_ghost_exports(&sandbox, host, plain);
}

fn assert_ghost_exports(sandbox: &Sandbox, host: &mut Host, plain: Json) {
    let original =
        &plain["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"][0];
    assert_eq!(original["midi"], 64);
    let articulation = |enabled| {
        json!({"do":"edit","edits":[{
            "do":"setArticulation","note":original["note"],"articulation":"ghost","enabled":enabled
        }]})
    };
    let mut page = plain.clone();
    for (id, format, extension, prefix, code, message) in [
        (
            1,
            "midi",
            "mid",
            b"MThd".as_slice(),
            "ghostNotationOmitted",
            "MIDI omits written ghost note signs. A separate ghost attack uses a lower velocity.",
        ),
        (
            6,
            "musicXml",
            "musicxml",
            b"<?xml".as_slice(),
            "ghostPlaybackOmitted",
            "MusicXML marks ghost notes with parentheses. The file omits their quieter playback.",
        ),
    ] {
        let before = sandbox.files();
        let control = request(&page, id, format, "Plain exercise");
        let plain_review = result(host, &control, "ready");
        let plain_issues = plain_review["review"]["issues"].as_array().unwrap();
        assert!(plain_issues.iter().all(|issue| issue["code"] != code));
        result(host, &cancel(&control), "cancelled");
        let marked = submit(host, &page, id, articulation(true));
        let intent = request(&marked, id + 1, format, "Cancelled ghost");
        let reviewed = result(host, &intent, "ready");
        let mut expected =
            vec![json!({"code":code,"count":1,"message":message,"part":1,"bar":1,"voice":1})];
        expected.extend(plain_issues.iter().cloned());
        assert_eq!(reviewed["review"]["issues"], json!(expected));
        let mut forged = reviewed.clone();
        forged["review"]["issues"][0]["count"] = json!(2);
        error(host, &approve(&intent, &forged), "operationConflict");
        forged["review"]["issues"] = json!(plain_issues);
        error(host, &approve(&intent, &forged), "operationConflict");
        assert_eq!(result(host, &check(&intent), "ready"), reviewed);
        assert_eq!(sandbox.files(), before);
        let cancelled = result(host, &cancel(&intent), "cancelled");
        assert_eq!(
            result(host, &approve(&intent, &reviewed), "cancelled"),
            cancelled
        );
        assert_eq!(sandbox.files(), before);
        assert_eq!(read(host, &marked), marked);

        let intent = request(&marked, id + 2, format, "Marked exercise");
        let ready = result(host, &intent, "ready");
        let review = &ready["review"];
        assert_eq!(review["issues"], reviewed["review"]["issues"]);
        assert_eq!(sandbox.files(), before);
        let written = result(host, &approve(&intent, &ready), "written");
        assert_eq!(&written["review"], review);
        assert_eq!(result(host, &check(&intent), "written"), written);
        assert_eq!(result(host, &approve(&intent, &ready), "written"), written);
        let path = sandbox.exports.join(format!("Marked exercise.{extension}"));
        let bytes = output(&path, review, prefix);
        if format == "midi" {
            assert!(
                bytes
                    .windows(8)
                    .any(|event| event == [0, 0x90, 64, 40, 0x83, 0x60, 0x80, 64])
            );
        } else {
            let xml = std::str::from_utf8(&bytes).unwrap();
            assert_eq!(
                xml.matches("<notehead parentheses=\"yes\">normal</notehead>")
                    .count(),
                1
            );
        }
        assert_eq!(read(host, &marked), marked);

        let before = sandbox.files();
        let stale_intent = request(&marked, id + 3, format, "Stale ghost");
        let stale_review = result(host, &stale_intent, "ready");
        page = submit(host, &marked, id + 1, articulation(false));
        result(host, &approve(&stale_intent, &stale_review), "stale");
        let fresh = request(&page, id + 4, format, "Cleared ghost");
        let unmarked = result(host, &fresh, "ready");
        assert_eq!(unmarked["review"]["issues"], json!(plain_issues));
        assert_eq!(
            unmarked["review"]["sha256"],
            plain_review["review"]["sha256"]
        );
        result(host, &cancel(&fresh), "cancelled");
        assert_eq!(page["score"]["parts"], plain["score"]["parts"]);
        assert_eq!(read(host, &page), page);
        assert_eq!(sandbox.files(), before);
    }
}

#[test]
fn explicit_approval_seals_both_files_and_replays_after_close() {
    let sandbox = Sandbox::new();
    let host = &mut sandbox.host();
    let page = one_note_bass(host, 1, 0);
    for (id, format, extension, prefix) in [
        (1, "midi", "mid", b"MThd".as_slice()),
        (2, "musicXml", "musicxml", b"<?xml".as_slice()),
    ] {
        let before = sandbox.files();
        let intent = request(&page, id, format, "Étage 4");
        let ready = result(host, &intent, "ready");
        let review = &ready["review"];
        let file_name = format!("Étage 4.{extension}");
        assert_eq!(review["fileName"], file_name);
        assert_eq!(review["folder"], "previewExports");
        for (key, count) in [("parts", 1), ("writtenBars", 8), ("performedBars", 8)] {
            assert_eq!(review[key], count);
        }
        assert_eq!(result(host, &check(&intent), "ready"), ready);
        assert_eq!(sandbox.files(), before);
        let write = approve(&intent, &ready);
        let written = result(host, &write, "written");
        assert_eq!(&written["review"], review);
        let path = sandbox.exports.join(file_name);
        let file = output(&path, review, prefix);
        let inode = fs::metadata(&path).unwrap().ino();
        assert_eq!(result(host, &cancel(&intent), "written"), written);
        assert_eq!(result(host, &write, "written"), written);
        assert_eq!(fs::metadata(&path).unwrap().ino(), inode);
        fs::write(&path, b"externally changed").unwrap();
        assert_eq!(result(host, &write, "written"), written);
        assert_eq!(fs::read(&path).unwrap(), b"externally changed");
        fs::remove_file(&path).unwrap();
        assert_eq!(result(host, &write, "written"), written);
        assert!(!path.exists());
        assert_ne!(file, b"externally changed");
        assert_eq!(read(host, &page), page);
    }
    assert_eq!(project(host, &page, 500, "closeProject")["kind"], "closed");
    assert_eq!(
        result(
            host,
            &check(&request(&page, 2, "musicXml", "Étage 4")),
            "written"
        )["review"]["fileName"],
        "Étage 4.musicxml"
    );
    assert!(sandbox.files().is_empty());
}

#[test]
fn malformed_calls_and_forged_approvals_leave_the_valid_review_available() {
    let sandbox = Sandbox::new();
    let host = &mut sandbox.host();
    let page = one_note_bass(host, 1, 0);
    let intent = request(&page, 1, "midi", "Legal stem");
    for (field, invalid) in [
        ("extra", json!(false)),
        ("operation", json!("00000000000000000000000000000000")),
        ("operation", json!("0000000000000000000000000000000A")),
        ("revision", json!(1)),
        ("revision", json!("01")),
        ("revision", json!(null)),
        ("format", json!("MIDI")),
        ("stem", json!("../elsewhere")),
        ("stem", json!("Guitar.mid")),
        ("stem", json!("-Guitar")),
        ("stem", json!("Guitar ")),
        ("stem", json!("Ｇ".repeat(27))),
        ("action", json!(null)),
        ("action", json!(["review"])),
        ("action", json!({"do":"review","extra":false})),
        ("action", json!({"do":"write"})),
        ("action", json!({"do":"write","review":null})),
    ] {
        let mut request = intent.clone();
        request[field] = invalid;
        error(host, &request, "badCall");
    }
    let mut missing = intent.clone();
    missing.as_object_mut().unwrap().remove("action");
    error(host, &missing, "badCall");
    assert_eq!(result(host, &check(&intent), "unknown")["kind"], "unknown");
    let ready = result(host, &intent, "ready");
    for (field, invalid) in [
        ("bytes", json!(0)),
        ("bytes", json!("123")),
        ("parts", json!(9)),
        ("performedBars", json!(4097)),
        ("unexpected", json!(false)),
        ("issues", json!([["missing", 1, "text"]])),
        (
            "issues",
            json!([{"code":"x","count":1,"message":"test","part":null}]),
        ),
        ("issues", json!([{"code":"x","count":0,"message":"test"}])),
    ] {
        let mut forged = approve(&intent, &ready);
        forged["action"]["review"][field] = invalid;
        error(host, &forged, "badCall");
    }
    let mut forged = approve(&intent, &ready);
    forged["action"]["review"]["sha256"] = json!("d".repeat(64));
    error(host, &forged, "operationConflict");
    let mut changed = check(&intent);
    changed["format"] = json!("musicXml");
    error(host, &changed, "operationConflict");
    assert_eq!(result(host, &check(&intent), "ready"), ready);
    assert!(sandbox.files().is_empty());
    assert_eq!(read(host, &page), page);
    result(host, &cancel(&intent), "cancelled");
    result(host, &approve(&intent, &ready), "cancelled");
    let maximum_stem = "é".repeat(40);
    let at_limit = request(&page, 2, "midi", &maximum_stem);
    let ready = result(host, &at_limit, "ready");
    assert_eq!(ready["review"]["fileName"], format!("{maximum_stem}.mid"));
    result(host, &cancel(&at_limit), "cancelled");
    assert!(sandbox.files().is_empty());
}

#[test]
fn cancellation_and_supersession_fence_only_the_named_operation() {
    let sandbox = Sandbox::new();
    let host = &mut sandbox.host();
    let a = one_note_bass(host, 1, 0);
    let b = one_note_bass(host, 2, 5);
    assert_eq!(a["score"]["revision"], b["score"]["revision"]);
    assert_ne!(a["score"]["session"], b["score"]["session"]);
    let old = request(&a, 1, "midi", "Old");
    let retired = request(&b, 2, "midi", "Late");
    let ready = result(host, &old, "ready");
    let retired_result = result(host, &cancel(&retired), "cancelled");
    assert_eq!(result(host, &retired, "cancelled"), retired_result);
    assert_eq!(result(host, &check(&old), "ready"), ready);
    let next = request(&b, 3, "midi", "Next");
    let next_review = result(host, &next, "ready");
    assert_ne!(next_review["review"]["sha256"], ready["review"]["sha256"]);
    result(host, &old, "stale");
    result(host, &approve(&old, &ready), "stale");
    assert!(sandbox.files().is_empty());
    let cancelled = result(host, &cancel(&next), "cancelled");
    assert_eq!(result(host, &check(&next), "cancelled"), cancelled);
    assert_eq!(
        result(host, &approve(&next, &next_review), "cancelled"),
        cancelled
    );
    assert_eq!(read(host, &a), a);
    assert_eq!(read(host, &b), b);
}

#[test]
fn first_save_dirty_save_undo_redo_and_close_invalidate_the_pending_review() {
    let sandbox = Sandbox::new();
    let host = &mut sandbox.host();
    let scratch = one_note_bass(host, 1, 0);
    let approve_after =
        |host: &mut Host, page: &Json, id, transition: &dyn Fn(&mut Host, &Json) -> Json| {
            let intent = request(page, id, "midi", "Stale edit");
            let initial = result(host, &intent, "ready");
            let current = transition(host, page);
            result(host, &approve(&intent, &initial), "stale");
            result(host, &check(&intent), "stale");
            assert!(sandbox.files().is_empty());
            current
        };
    let save = |host: &mut Host, page: &Json, id| {
        assert_eq!(project(host, page, id, "save")["kind"], "saved");
        let clean = read(host, page);
        assert_eq!(page["score"]["revision"], clean["score"]["revision"]);
        assert_eq!(page["score"]["session"], clean["score"]["session"]);
        assert_eq!(clean["project"]["dirty"], false);
        assert_eq!(page["canUndo"], clean["canUndo"]);
        clean
    };
    let clean = approve_after(host, &scratch, 1, &|host, page| save(host, page, 1));
    let clean_review = request(&clean, 2, "midi", "Clean once");
    let ready = result(host, &clean_review, "ready");
    let clean = save(host, &clean, 2);
    assert_eq!(result(host, &check(&clean_review), "ready"), ready);
    result(host, &cancel(&clean_review), "cancelled");
    let dirty = add_note(host, &clean, 50, "1", 5);
    assert_eq!(dirty["project"]["dirty"], true);
    let saved = approve_after(host, &dirty, 3, &|host, page| save(host, page, 3));
    let undone = approve_after(host, &saved, 4, &|host, page| {
        submit(host, page, 4, json!({"do":"undo"}))
    });
    assert_eq!(undone["canRedo"], true);
    let redone = approve_after(host, &undone, 5, &|host, page| {
        submit(host, page, 5, json!({"do":"redo"}))
    });
    approve_after(host, &redone, 6, &|host, page| {
        let result = project(host, page, 6, "closeProject");
        assert_eq!(result["kind"], "closed");
        result
    });
}

#[test]
fn a_new_host_cannot_adopt_an_old_approval_even_with_a_reused_namespace() {
    let sandbox = Sandbox::new();
    let (intent, old) = {
        let host = &mut sandbox.host();
        let page = one_note_bass(host, 1, 0);
        let intent = request(&page, 1, "midi", "Reopened");
        let review = result(host, &intent, "ready");
        (intent, review)
    };
    let host = &mut sandbox.host();
    let reopened = one_note_bass(host, 1, 0);
    assert_eq!(intent, request(&reopened, 1, "midi", "Reopened"));
    result(host, &check(&intent), "unknown");
    result(host, &approve(&intent, &old), "unknown");
    assert!(sandbox.files().is_empty());
    let fresh = result(host, &intent, "ready");
    assert_eq!(fresh["review"]["sha256"], old["review"]["sha256"]);
    assert_ne!(fresh["review"]["ticket"], old["review"]["ticket"]);
    error(host, &approve(&intent, &old), "operationConflict");
    assert!(sandbox.files().is_empty());
    result(host, &approve(&intent, &fresh), "written");
    output(
        &sandbox.exports.join("Reopened.mid"),
        &fresh["review"],
        b"MThd",
    );
}

#[test]
fn absent_authority_and_aliased_or_nonprivate_destinations_do_not_publish() {
    let sandbox = Sandbox::new();
    let denied = |host: &mut Host| {
        let page = one_note_bass(host, 1, 0);
        result(host, &request(&page, 1, "midi", "Denied"), "unavailable");
        assert_eq!(read(host, &page), page);
    };
    denied(&mut Host::default());
    denied(
        &mut Host::preview(NAMESPACE.to_owned())
            .unwrap()
            .with_preview_library(sandbox.projects.clone()),
    );
    let alias = sandbox.root.join("alias");
    symlink(&sandbox.exports, &alias).unwrap();
    denied(&mut sandbox.host_with(alias.clone(), sandbox.projects.clone()));
    denied(&mut sandbox.host_with(sandbox.exports.clone(), alias));
    denied(&mut sandbox.host_with(
        sandbox.exports.clone(),
        sandbox.exports.join("project-child"),
    ));
    denied(&mut sandbox.host_with(sandbox.exports.clone(), sandbox.root.clone()));
    denied(&mut sandbox.host_with(PathBuf::from("relative"), sandbox.projects.clone()));
    denied(&mut sandbox.host_with(PathBuf::new(), sandbox.projects.clone()));
    let socket = sandbox.root.join("socket");
    let _socket = UnixListener::bind(&socket).unwrap();
    denied(&mut sandbox.host_with(socket, sandbox.projects.clone()));
    fs::set_permissions(&sandbox.exports, fs::Permissions::from_mode(0o755)).unwrap();
    denied(&mut sandbox.host());
    assert!(sandbox.files().is_empty());
}

#[test]
fn late_foreign_entries_and_replaced_directory_win_without_touching_projects() {
    let sandbox = Sandbox::new();
    let host = &mut sandbox.host();
    let page = one_note_bass(host, 1, 0);
    for (id, stem, is_link) in [(1, "Foreign file", false), (2, "Foreign link", true)] {
        let intent = request(&page, id, "midi", stem);
        let ready = result(host, &intent, "ready");
        let target = sandbox.exports.join(format!("{stem}.mid"));
        if is_link {
            symlink(sandbox.root.join("absent"), &target).unwrap();
        } else {
            fs::write(&target, b"other owner").unwrap();
        }
        let inode = fs::symlink_metadata(&target).unwrap().ino();
        let write = approve(&intent, &ready);
        let failure = result(host, &write, "failed");
        assert_eq!(fs::symlink_metadata(&target).unwrap().ino(), inode);
        if is_link {
            assert_eq!(fs::read_link(&target).unwrap(), sandbox.root.join("absent"));
        } else {
            assert_eq!(fs::read(&target).unwrap(), b"other owner");
        }
        fs::remove_file(&target).unwrap();
        assert_eq!(result(host, &write, "failed"), failure);
        assert!(sandbox.files().is_empty());
    }
    let intent = request(&page, 3, "midi", "Moved");
    let ready = result(host, &intent, "ready");
    let old = sandbox.root.join("old-directory");
    fs::rename(&sandbox.exports, &old).unwrap();
    DirBuilder::new()
        .mode(0o700)
        .create(&sandbox.exports)
        .unwrap();
    let rejected = ok(host, &approve(&intent, &ready));
    assert!(
        matches!(
            rejected["kind"].as_str(),
            Some("stale" | "unavailable" | "failed")
        ),
        "{rejected}"
    );
    assert!(sandbox.files().is_empty());
    assert_eq!(fs::read_dir(old).unwrap().count(), 0);
    assert_eq!(read(host, &page), page);
}

#[test]
fn operation_capacity_counts_fences_and_does_not_evict_or_bind_unknown_checks() {
    let sandbox = Sandbox::new();
    let host = &mut sandbox.host();
    let page = one_note_bass(host, 1, 0);
    for id in 1..=257 {
        result(
            host,
            &check(&request(&page, id, "midi", "Unseen")),
            "unknown",
        );
    }
    let prior = request(&page, 1, "midi", "Written");
    let ready = result(host, &prior, "ready");
    let receipt = result(host, &approve(&prior, &ready), "written");
    for id in 2..=255 {
        result(
            host,
            &cancel(&request(&page, id, "midi", "Unseen")),
            "cancelled",
        );
    }
    let pending = request(&page, 256, "midi", "Last");
    let last = result(host, &pending, "ready");
    let new = request(&page, 257, "midi", "Capacity exceeded");
    result(host, &new, "failed");
    result(host, &cancel(&new), "failed");
    result(host, &check(&new), "unknown");
    assert_eq!(result(host, &check(&pending), "ready"), last);
    assert_eq!(result(host, &check(&prior), "written"), receipt);
    result(host, &request(&page, 2, "midi", "Unseen"), "cancelled");
    assert_eq!(sandbox.files(), ["Written.mid"]);
    assert_eq!(read(host, &page), page);
}

#[test]
fn native_destination_is_fixed_private_and_placed_only_on_approval() {
    let sandbox = Sandbox::new();
    let home = sandbox.root.join("home");
    DirBuilder::new().mode(0o700).create(&home).unwrap();
    let destination = home.join("Too Loud Exports");
    let host = &mut Host::default()
        .with_native_library(home.join("app-data/projects"))
        .with_native_exports(home.clone());
    let page = one_note_bass(host, 1, 0);
    #[cfg(target_os = "linux")]
    {
        let intent = request(&page, 1, "midi", "Native");
        let ready = result(host, &intent, "ready");
        assert_eq!(ready["review"]["folder"], "homeExports");
        assert!(!destination.exists() && !home.join("app-data").exists());
        result(host, &cancel(&intent), "cancelled");
        assert!(!destination.exists());
    }
    #[cfg(target_os = "macos")]
    {
        result(host, &request(&page, 1, "midi", "Native"), "unavailable");
        assert!(!destination.exists() && !home.join("app-data").exists());
        DirBuilder::new().mode(0o700).create(&destination).unwrap();
    }
    let intent = request(&page, 2, "midi", "Native");
    let ready = result(host, &intent, "ready");
    assert_eq!(ready["review"]["folder"], "homeExports");
    assert!(!destination.join("Native.mid").exists());
    result(host, &approve(&intent, &ready), "written");
    let metadata = fs::symlink_metadata(&destination).unwrap();
    assert!(metadata.is_dir());
    assert_eq!(metadata.permissions().mode() & 0o777, 0o700);
    output(&destination.join("Native.mid"), &ready["review"], b"MThd");
    assert!(!home.join("app-data").exists());
    assert_eq!(read(host, &page), page);

    let intent = request(&page, 3, "midi", "Existing folder");
    let ready = result(host, &intent, "ready");
    assert!(!destination.join("Existing folder.mid").exists());
    result(host, &approve(&intent, &ready), "written");
    output(
        &destination.join("Existing folder.mid"),
        &ready["review"],
        b"MThd",
    );

    let host = &mut Host::default()
        .with_native_library(destination.join("projects"))
        .with_native_exports(home);
    let page = one_note_bass(host, 1, 0);
    result(host, &request(&page, 1, "midi", "Overlap"), "unavailable");
    assert!(!destination.join("Overlap.mid").exists());
}

#[test]
fn typed_native_payload_observes_the_same_result_contract() {
    use librecompose_desktop_session::ScoreExportCall;

    let sandbox = Sandbox::new();
    let host = &mut sandbox.host();
    let page = one_note_bass(host, 1, 0);
    let intent = request(&page, 1, "midi", "Typed call");
    let mut native = intent.clone();
    native.as_object_mut().unwrap().remove("call");
    let checked = serde_json::from_value::<ScoreExportCall>(native.clone()).unwrap();
    let typed = serde_json::to_value(host.score_export(checked).unwrap()).unwrap();
    assert_eq!(typed, result(host, &intent, "ready"));
    let mut bad = native.clone();
    bad["action"] = json!(["write", typed["review"]]);
    assert!(serde_json::from_value::<ScoreExportCall>(bad).is_err());
    let mut bad = native.clone();
    bad["action"] = json!({"do":"write", "review":typed["review"]});
    bad["action"]["review"]["ticket"] = json!("f".repeat(32));
    let bad = serde_json::from_value::<ScoreExportCall>(bad).unwrap();
    let Err(error) = host.score_export(bad) else {
        panic!("a different witness cannot approve the reviewed bytes");
    };
    assert_eq!(error.reason, "operationConflict");
    assert!(sandbox.files().is_empty());
    assert_eq!(result(host, &check(&intent), "ready"), typed);
}

#[test]
fn midi_discloses_stored_notation_while_musicxml_keeps_the_marks() {
    let sandbox = Sandbox::new();
    let host = &mut sandbox.host();
    let opening = ok(
        host,
        &json!({"call":"open","score":"guitar","page":window(),"documentOperation":operation(1)}),
    );
    let staff = &opening["staff"];
    let bar_two = &opening["score"]["measures"][1]["measure"];
    let bar_three = &opening["score"]["measures"][2]["measure"];
    let mut page = submit(
        host,
        &opening,
        1,
        json!({"do":"edit","edits":[
            {"do":"insertFret","at":{"staff":staff,"voice":1,"measure":bar_two,"onset":"0"},
             "value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":0}}
        ]}),
    );
    page = submit(
        host,
        &page,
        2,
        json!({"do":"edit","edits":[
            {"do":"setDynamic","staff":staff,"measure":bar_two,"onset":"0","level":"f"}
        ]}),
    );
    for (id, measure, edit) in [
        (
            3,
            bar_two,
            json!({"do":"setWrittenKey","staff":staff,"at":{"measure":bar_two,"number":2},"fifths":-2}),
        ),
        (
            4,
            bar_three,
            json!({"do":"setClef","staff":staff,"at":{"measure":bar_three,"number":3},"clef":"alto"}),
        ),
    ] {
        let mut view = window();
        view["staff"] = staff.clone();
        view["caret"] = json!({"measure":measure,"onset":"0"});
        page = submit_with_window(host, &page, id, json!({"do":"edit","edits":[edit]}), view);
    }
    let original = read(host, &page);
    let midi = request(&page, 1, "midi", "Written marks");
    let ready = result(host, &midi, "ready");
    let issues = ready["review"]["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 3);
    for (code, count, bar) in [
        ("midiKeyOmitted", 2, 1),
        ("midiClefOmitted", 2, 1),
        ("midiDynamicOmitted", 1, 2),
    ] {
        let issue = issues.iter().find(|issue| issue["code"] == code).unwrap();
        assert_eq!(issue["count"], count, "{issue}");
        assert_eq!(issue["part"], 1, "{issue}");
        assert_eq!(issue["bar"], bar, "{issue}");
        assert!(issue.get("voice").is_none(), "{issue}");
        assert!(!issue["message"].as_str().unwrap().is_empty(), "{issue}");
    }
    let mut forged = ready.clone();
    forged["review"]["issues"][0]["count"] = json!(3);
    error(host, &approve(&midi, &forged), "operationConflict");
    assert!(sandbox.files().is_empty());
    assert_eq!(result(host, &check(&midi), "ready"), ready);
    let written = result(host, &approve(&midi, &ready), "written");
    assert_eq!(written["review"], ready["review"]);
    output(
        &sandbox.exports.join("Written marks.mid"),
        &ready["review"],
        b"MThd",
    );

    let xml = request(&page, 2, "musicXml", "Written marks");
    let ready = result(host, &xml, "ready");
    assert_eq!(ready["review"]["issues"], json!([]));
    let written = result(host, &approve(&xml, &ready), "written");
    assert_eq!(written["review"], ready["review"]);
    let file = output(
        &sandbox.exports.join("Written marks.musicxml"),
        &ready["review"],
        b"<?xml",
    );
    let text = std::str::from_utf8(&file).unwrap();
    assert!(text.contains("<key><fifths>-2</fifths>"));
    assert!(text.contains("<clef><sign>C</sign><line>3</line>"));
    assert!(text.contains("<dynamics><f/></dynamics>"));
    assert_eq!(read(host, &page), original);
}

#[test]
fn an_opened_project_with_multiple_tempos_exports_exact_offsets_and_a_rounding_loss() {
    use librecompose_project_core::{
        Alteration, Capo, Event, EventId, Fingering, Fret, InstrumentAssignment, LocalOffset,
        Measure, MeasureId, MeasurePosition, Note, NoteId, NoteValue, OperationId, Part, PartId,
        PerformancePosition, Project, ProjectId, Rational, Score, SpelledPitch, Staff, StaffId,
        Step, StringNumber, TempoChange, TempoMap, TempoMark, TimeSignature, Timeline, Voice,
        VoiceNumber, WrittenValue,
    };
    use librecompose_project_io::{SaveStart, Writer};

    let sandbox = Sandbox::new();
    let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
    let eighth = WrittenValue::new(NoteValue::Eighth, 0).unwrap();
    let tempo = |n, d, beat, bpm| {
        TempoChange::new(
            PerformancePosition::new(Rational::new(n, d).unwrap()),
            TempoMark::new(beat, Rational::new(bpm, 1).unwrap()).unwrap(),
        )
    };
    let measure = MeasureId::new(1).unwrap();
    let timeline = Timeline::new([Measure::with_time_signature(
        measure,
        TimeSignature::COMMON_TIME,
    )])
    .unwrap()
    .with_tempo(
        TempoMap::new([
            tempo(0, 1, quarter, 120),
            tempo(3, 2, quarter, 137),
            tempo(3, 1, eighth, 160),
        ])
        .unwrap(),
    );
    let note = Note::fretted(
        NoteId::new(1).unwrap(),
        // The stored pitch is sounding E4. Its written projection is E5.
        SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap(),
        Fingering::new(StringNumber::new(1).unwrap(), Fret::new(0)),
    );
    let event = Event::new(
        EventId::new(1).unwrap(),
        MeasurePosition::new(
            measure,
            LocalOffset::new(Rational::new(0, 1).unwrap()).unwrap(),
        ),
        quarter,
        note,
    )
    .unwrap();
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), [event]).unwrap();
    let staff = Staff::new(StaffId::new(1).unwrap(), [voice]).unwrap();
    let part = Part::new(
        PartId::new(1).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::at_fret(0)).unwrap(),
        [staff],
    )
    .unwrap();
    let project = Project::new(
        ProjectId::new(1).unwrap(),
        timeline,
        Some(Score::new([part]).unwrap()),
    )
    .unwrap();
    let library_entry = sandbox.projects.join("1");
    DirBuilder::new()
        .mode(0o700)
        .create(&library_entry)
        .unwrap();
    let mut writer = Writer::create(library_entry, project, &[]).unwrap();
    let save = writer.save_request(OperationId::new(1).unwrap()).unwrap();
    let SaveStart::Captured(save) = writer.begin_save(&save).unwrap() else {
        panic!("initial save did not capture the score");
    };
    writer.finish_save_and_close(&save).unwrap();

    let host = &mut sandbox.host();
    let scratch = open(host, Some(1));
    let opened = ok(
        host,
        &json!({"call":"project","action":"open","id":"1",
            "session":scratch["score"]["session"],"revision":scratch["score"]["revision"]
        }),
    );
    assert_eq!(opened["kind"], "opened");
    let page = opened["page"].clone();
    let midi = request(&page, 1, "midi", "Tempos");
    let ready = result(host, &midi, "ready");
    // Staff::new does not store a key, clef or dynamic. Inferred context is not a loss.
    assert_eq!(ready["review"]["issues"].as_array().unwrap().len(), 1);
    assert_eq!(ready["review"]["issues"][0]["code"], "midiTempoRounded");
    assert_eq!(ready["review"]["issues"][0]["count"], 1);
    result(host, &approve(&midi, &ready), "written");
    let file = output(
        &sandbox.exports.join("Tempos.mid"),
        &ready["review"],
        b"MThd",
    );
    assert_eq!(&file[8..14], &[0, 1, 0, 2, 1, 224]); // Format 1, two tracks, 480 PPQ.
    // 720 ticks is the exact delta for each 3/2-quarter tempo step.
    let tempo_events: [&[u8]; 3] = [
        &[0x00, 0xff, 0x51, 0x03, 0x07, 0xa1, 0x20],
        &[0x85, 0x50, 0xff, 0x51, 0x03, 0x06, 0xae, 0xc4],
        &[0x85, 0x50, 0xff, 0x51, 0x03, 0x0b, 0x71, 0xb0],
    ];
    for event in tempo_events {
        assert!(
            file.windows(event.len()).any(|window| window == event),
            "tempo event missing"
        );
    }
    let xml = request(&page, 2, "musicXml", "Tempos");
    let ready = result(host, &xml, "ready");
    let issues = ready["review"]["issues"].as_array().unwrap();
    assert!(
        issues
            .iter()
            .any(|issue| issue["code"] == "musicXmlTempoBeatNormalized" && issue["count"] == 1)
    );
    result(host, &approve(&xml, &ready), "written");
    let file = output(
        &sandbox.exports.join("Tempos.musicxml"),
        &ready["review"],
        b"<?xml",
    );
    let content = String::from_utf8(file).unwrap();
    assert!(content.contains("<divisions>2</divisions>"));
    for (offset, tempo) in [(0, 120), (3, 137), (6, 80)] {
        let print = format!("<per-minute>{tempo}</per-minute></metronome></direction-type>");
        let offset = if offset == 0 {
            String::new()
        } else {
            format!("<offset sound=\"yes\">{offset}</offset>")
        };
        assert!(content.contains(&format!("{print}{offset}<sound tempo=\"{tempo}\"/>")));
    }
    assert_eq!(read(host, &page), page);
}

#[test]
fn the_tie_hint_agrees_with_musicxml_review_and_its_file_boundary() {
    for case in ["matching", "cross-string", "respelt"] {
        let sandbox = Sandbox::new();
        let host = &mut sandbox.host();
        let page = ok(
            host,
            &json!({"call":"open","score":"guitar","page":window()}),
        );
        let at = |onset| {
            json!({"staff":page["staff"],"voice":1,
            "measure":page["score"]["measures"][0]["measure"],"onset":onset})
        };
        let fret = |onset, string, fret| {
            json!({"do":"insertFret","at":at(onset),
            "value":{"base":"quarter","dots":0},"stop":{"string":string,"fret":fret}})
        };
        let second = match case {
            "cross-string" => fret("1", 2, 5),
            "respelt" => {
                json!({"do":"insertWritten","at":at("1"),"value":{"base":"quarter","dots":0},
                "pitch":{"step":"F","alteration":-1,"octave":5},"string":1})
            }
            _ => fret("1", 1, 0),
        };
        let page = submit(
            host,
            &page,
            1,
            json!({"do":"edit","edits":[fret("0",1,0),second]}),
        );
        let cells = &page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"];
        let left = &cells[0]["notes"][0];
        let right = &cells[1]["notes"][0];
        assert_eq!(left["tieCandidate"], right["note"]);
        assert_eq!(left["midi"], 64);
        assert_eq!(right["midi"], 64);
        let limited = case != "matching";
        assert_eq!(
            left.get("tieMusicXmlOutgoingLimited").is_some(),
            limited,
            "{case}"
        );
        let tied = submit(
            host,
            &page,
            2,
            json!({"do":"edit","edits":[{"do":"setTie",
            "from":left["note"],"to":right["note"],"enabled":true}]}),
        );
        let req = request(&tied, 3, "musicXml", "tied");
        if limited {
            let blocked = result(host, &req, "blocked");
            assert_eq!(blocked["issues"][0]["code"], "musicXmlTieUnsupported");
            assert_eq!(blocked["issues"][0]["bar"], 1);
            assert!(sandbox.files().is_empty());
        } else {
            let ready = result(host, &req, "ready");
            assert!(sandbox.files().is_empty());
            result(host, &approve(&req, &ready), "written");
            let xml = fs::read_to_string(sandbox.exports.join("tied.musicxml")).unwrap();
            assert!(xml.contains(r#"<tie type="start"/>"#));
            assert!(xml.contains(r#"<tie type="stop"/>"#));
        }
    }
}
