//! Exercise first Save, credits and history with the real local snapshot limit.

use std::{
    fmt::Write as _,
    fs::{self, DirBuilder},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use librecompose_project_io::{Digest, Writer};
use serde_json::{Value as Json, json};

use super::{Host, import_page};
use crate::import::parse_xml_or_mxl;

const XML: &[u8] = include_bytes!("../../../../../tests/fixtures/import/guitar.musicxml");
const FIRST: &str = "01234567-89ab-4def-8123-456789abcdef";
const SECOND: &str = "01234567-89ab-4def-8123-456789abcdee";
static SERIAL: AtomicU64 = AtomicU64::new(1);

struct Session(Host);

impl Session {
    fn open(library: &Path, namespace: &str) -> Self {
        Self(
            Host::preview(namespace.to_owned())
                .unwrap()
                .with_preview_library(library.to_owned()),
        )
    }

    fn call(&mut self, call: Json) -> Json {
        direct(&mut self.0, call)
    }

    fn dense_rests(&mut self, bars: usize) -> Json {
        open_dense_rests(&mut self.0, bars)
    }
}

struct Library(PathBuf);

impl Library {
    fn new() -> Self {
        loop {
            let path = std::env::temp_dir().join(format!(
                "tooloud-song-test-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(error) => panic!("create private test library: {error}"),
            }
        }
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        fs::remove_dir_all(self.path()).unwrap();
    }
}

fn ok(answer: Json) -> Json {
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn error(answer: Json, reason: &str) {
    assert_eq!(answer["error"]["reason"], reason, "{answer}");
}

fn operation(id: u128) -> String {
    format!("{id:032x}")
}

fn page_request() -> Json {
    json!({"first":1,"count":16,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn example(score: &str) -> Json {
    json!({"call":"open","score":score,"page":page_request()})
}

fn read(page: &Json) -> Json {
    json!({"call":"read","session":page["score"]["session"],"page":page_request()})
}

fn project(page: &Json, action: Json) -> Json {
    let mut call = action;
    call["call"] = json!("project");
    call["session"] = page["score"]["session"].clone();
    call["revision"] = page["score"]["revision"].clone();
    call
}

fn submit(page: &Json, id: u128, action: Json) -> Json {
    json!({"call":"submit","intent":{
        "session":page["score"]["session"],"expected":page["score"]["revision"],
        "operation":operation(id),"action":action
    },"page":page_request()})
}

fn first_cell(page: &Json) -> &Json {
    &page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"][0]
}

fn save_request(page: &Json, op: u128) -> Json {
    project(page, json!({"action":"save","operation":operation(op)}))
}

fn save(wire: &mut Session, page: &Json, op: u128) -> Json {
    ok(wire.call(save_request(page, op)))
}

fn direct(host: &mut Host, call: Json) -> Json {
    serde_json::from_str(&host.answer(&call.to_string())).unwrap()
}

fn dense_rest_score(bars: usize) -> String {
    let source = std::str::from_utf8(XML).unwrap();
    let (header, measure) = source.split_once("<measure number=\"1\">").unwrap();
    let (_, attributes) = measure.split_once("<attributes>").unwrap();
    let (attributes, _) = attributes.split_once("</attributes>").unwrap();
    let attributes = attributes
        .replace("<divisions>1", "<divisions>8")
        .replace("<beats>4", "<beats>8");
    let rests = "<note><rest/><duration>1</duration><type>32nd</type></note>".repeat(64);
    let mut xml = header.to_string();
    for bar in 1..=bars {
        write!(xml, "<measure number=\"{bar}\">").unwrap();
        if bar == 1 {
            write!(xml, "<attributes>{attributes}</attributes>").unwrap();
        }
        xml.push_str(&rests);
        xml.push_str("</measure>");
    }
    xml.push_str("</part></score-partwise>");
    xml
}

fn open_dense_rests(host: &mut Host, bars: usize) -> Json {
    let xml = dense_rest_score(bars);
    // The guarded MusicXML worker calls this same reader. Open its prepared
    // project as scratch so an over-limit score reaches the real first Save.
    let prepared = parse_xml_or_mxl("dense-rests.musicxml", xml.as_bytes()).prepare();
    assert!(prepared.report.editable, "{:?}", prepared.report);
    assert_eq!(prepared.report.losses, 0);
    let project = prepared.project.unwrap();
    let events = project.score().unwrap().parts()[0].staves()[0].voices()[0].events();
    assert_eq!(events.len(), bars * 64);
    assert!(events.iter().all(|event| event.is_rest()));
    let page = serde_json::to_value(host.open_project(project, &import_page()).unwrap()).unwrap();
    assert_eq!(page["score"]["measureCount"], bars);
    assert_eq!(rest_cells(&page).count(), 1024);
    page
}

fn first_staff(page: &Json) -> &Json {
    &page["score"]["parts"][0]["staves"][0]
}

fn rest_cells(page: &Json) -> impl Iterator<Item = (&Json, &Json)> {
    first_staff(page)["bars"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|bar| {
            bar["voices"][0]["cells"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|cell| cell["kind"] == "rest")
                .map(|cell| (&bar["measure"], cell))
        })
}

fn edit(wire: &mut Session, page: &Json, op: u128, edits: Vec<Json>) -> Json {
    let outcome = ok(wire.call(submit(page, op, json!({"do":"edit","edits":edits}))));
    assert_eq!(outcome["reply"]["result"], "done", "{}", outcome["reply"]);
    outcome
}

fn assert_first_save_size_refusal(answer: &Json) {
    assert_eq!(
        answer["error"]["reason"], "projectCreationFailed",
        "{answer}"
    );
    let message = answer["error"]["message"].as_str().unwrap();
    assert!(message.contains("8 MiB") && message.contains("scratch score remains editable"));
}

fn assert_library_slots(wire: &mut Session, library: &Library, page: &Json, ids: &[&str]) {
    let listed = ok(wire.call(project(page, json!({"action":"list"}))));
    assert_eq!(listed["ids"], json!(ids), "first Save library inventory");
    let mut on_disk: Vec<_> = fs::read_dir(library.path())
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            assert!(entry.file_type().unwrap().is_dir());
            entry.file_name().into_string().unwrap()
        })
        .collect();
    on_disk.sort_unstable();
    assert_eq!(on_disk, ids, "first Save on-disk slots");
}

fn first_saved_digest(library: &Library, saved: &Json) -> Digest {
    assert_eq!(saved["project"], json!({"id":"1","dirty":false}));
    let writer = Writer::open(library.path().join("1")).unwrap();
    assert!(writer.recovery_offer().is_none());
    let version = writer.current_version().unwrap();
    assert_eq!(writer.versions(None, 2).unwrap(), [version]);
    let bytes: String = version
        .to_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(saved["version"], bytes);
    writer.version(version).unwrap().digest
}

fn assert_reopened_rests(library: &Library, before: &Json) {
    let mut wire = Session::open(library.path(), SECOND);
    let scratch = ok(wire.call(example("guitar")));
    let reopened = ok(wire.call(project(&scratch, json!({"action":"open","id":"1"}))));
    assert_eq!(reopened["kind"], "opened");
    let page = &reopened["page"];
    assert_eq!(page["project"], json!({"id":"1","dirty":false}));
    assert_eq!(
        page["score"]["measureCount"],
        before["score"]["measureCount"]
    );
    assert_eq!(page["songMetadata"], before["songMetadata"]);
    assert_ne!(page["score"]["session"], before["score"]["session"]);
    assert_eq!(page["canUndo"], false);
    assert_eq!(page["canRedo"], false);
    let first_bars = |page: &Json| {
        first_staff(page)["bars"]
            .as_array()
            .unwrap()
            .iter()
            .map(|bar| {
                bar["voices"][0]["cells"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|cell| json!([cell["kind"], cell["onset"], cell["value"]]))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(first_bars(page), first_bars(before));
    assert_eq!(rest_cells(page).count(), rest_cells(before).count());
    for ((_, actual), (_, prior)) in rest_cells(page).zip(rest_cells(before)) {
        assert_ne!(actual["event"], prior["event"]);
    }
}

#[test]
fn refused_first_save_keeps_the_library_empty_and_scratch_history_live() {
    let library = Library::new();
    let mut wire = Session::open(library.path(), FIRST);
    let original = wire.dense_rests(954);
    let title = |title| vec![json!({"do":"setSongMetadata","title":title,"artist":"","author":""})];
    let first_title = edit(&mut wire, &original, 2, title("First"));
    let second_title = edit(&mut wire, &first_title["page"], 3, title("Second"));
    let undone = ok(wire.call(submit(&second_title["page"], 4, json!({"do":"undo"}))));
    let page = &undone["page"];
    assert_eq!(page["canUndo"], true);
    assert_eq!(page["canRedo"], true);
    assert_eq!(page["songMetadata"]["title"], "First");
    assert_library_slots(&mut wire, &library, page, &[]);

    let original_save = save_request(page, 5);
    let refused = wire.call(original_save.clone());
    assert_first_save_size_refusal(&refused);
    assert_library_slots(&mut wire, &library, page, &[]);
    assert_eq!(wire.call(original_save.clone()), refused);
    assert_library_slots(&mut wire, &library, page, &[]);
    assert_first_save_size_refusal(&wire.call(save_request(page, 6)));
    assert_library_slots(&mut wire, &library, page, &[]);
    assert_eq!(ok(wire.call(read(page))), *page);

    let undone = ok(wire.call(submit(page, 7, json!({"do":"undo"}))));
    assert_eq!(undone["reply"]["change"]["kind"], "undone");
    assert_eq!(undone["page"]["songMetadata"], original["songMetadata"]);
    let redone = ok(wire.call(submit(&undone["page"], 8, json!({"do":"redo"}))));
    assert_eq!(redone["reply"]["change"]["kind"], "redone");
    assert_eq!(redone["page"]["songMetadata"]["title"], "First");
    let redone = ok(wire.call(submit(&redone["page"], 9, json!({"do":"redo"}))));
    assert_eq!(redone["reply"]["change"]["kind"], "redone");
    let page = &redone["page"];
    assert_eq!(page["songMetadata"]["title"], "Second");
    assert_eq!(rest_cells(page).count(), 1024);
    assert_eq!(page["score"]["measureCount"], 954);

    let remove = rest_cells(page)
        .take(200)
        .map(|(_, rest)| json!({"do":"deleteEvent","event":rest["event"]}))
        .collect();
    let reduced = edit(&mut wire, page, 10, remove);
    let page = &reduced["page"];
    assert_eq!(page["score"]["measureCount"], 954);
    assert_eq!(rest_cells(page).count(), 824);
    error(wire.call(original_save), "staleRevision");
    error(wire.call(save_request(page, 5)), "operationConflict");
    assert_library_slots(&mut wire, &library, page, &[]);
    let first = save(&mut wire, page, 11);
    assert_eq!(save(&mut wire, page, 11), first);
    assert_library_slots(&mut wire, &library, page, &["1"]);
    assert_eq!(ok(wire.call(read(page)))["project"], first["project"]);
    drop(wire);

    first_saved_digest(&library, &first);
    assert_reopened_rests(&library, page);
}

#[test]
fn near_limit_first_save_survives_later_refusals_in_the_same_library() {
    let library = Library::new();
    let mut wire = Session::open(library.path(), FIRST);
    let near_limit = wire.dense_rests(950);
    let saved = save(&mut wire, &near_limit, 2);
    assert_eq!(save(&mut wire, &near_limit, 2), saved);
    assert_library_slots(&mut wire, &library, &near_limit, &["1"]);
    drop(wire);
    let digest = first_saved_digest(&library, &saved);
    let database = library.path().join("1/project.sqlite3");
    let before = fs::read(&database).unwrap();

    let mut wire = Session::open(library.path(), SECOND);
    let over_limit = wire.dense_rests(954);
    assert_library_slots(&mut wire, &library, &over_limit, &["1"]);
    for op in [2, 3] {
        assert_first_save_size_refusal(&wire.call(save_request(&over_limit, op)));
        assert_library_slots(&mut wire, &library, &over_limit, &["1"]);
    }
    assert_eq!(ok(wire.call(read(&over_limit))), over_limit);
    drop(wire);
    assert!(
        fs::read(database).unwrap() == before,
        "the closed project database changed"
    );
    assert_eq!(first_saved_digest(&library, &saved), digest);
    assert_reopened_rests(&library, &near_limit);
}

#[test]
fn refused_first_save_leaves_an_uncreated_native_library_absent() {
    let library = Library::new();
    let absent = library.path().join("projects");
    let mut host = Host::default();
    let page = open_dense_rests(&mut host, 954);
    error(
        direct(&mut host, save_request(&page, 2)),
        "projectLibraryUnavailable",
    );

    let mut host = host.with_native_library(absent.clone());
    assert!(!absent.exists());
    assert_first_save_size_refusal(&direct(&mut host, save_request(&page, 3)));
    assert!(
        !absent.exists(),
        "first Save created the native library root"
    );

    let blocked = library.path().join("blocked");
    fs::write(&blocked, b"existing data").unwrap();
    let mut host = host.with_native_library(blocked.clone());
    assert_first_save_size_refusal(&direct(&mut host, save_request(&page, 4)));
    assert_eq!(fs::read(blocked).unwrap(), b"existing data");
    assert_eq!(ok(direct(&mut host, read(&page))), page);
}

#[test]
fn a_song_credit_over_the_snapshot_limit_can_be_shortened_and_saved() {
    use sha2::{Digest as _, Sha256};

    let library = Library::new();
    let mut wire = Session::open(library.path(), FIRST);
    let original = &wire.dense_rests(953);
    assert_eq!(original["score"]["measureCount"], 953);

    // At this boundary, dropping 11 rests leaves room for a short credit
    // while three 160-scalar fields of four-byte characters still overflow.
    let remove: Vec<_> = rest_cells(original)
        .take(11)
        .map(|(_, rest)| json!({"do":"deleteEvent","event":rest["event"]}))
        .collect();
    assert_eq!(remove.len(), 11);
    let cut = edit(&mut wire, original, 2, remove);
    let saved = save(&mut wire, &cut["page"], 3);
    let before = ok(wire.call(read(&cut["page"])));
    assert_eq!(before["project"], saved["project"]);
    assert_eq!(before["project"]["dirty"], false);
    assert_eq!(
        before["songMetadata"],
        json!({"title":"","artist":"","author":""})
    );
    let slot = library
        .path()
        .join(saved["project"]["id"].as_str().unwrap());
    let database_digest = || {
        ["project.sqlite3", "project.sqlite3-wal"]
            .map(|file| Sha256::digest(fs::read(slot.join(file)).unwrap()))
    };
    let before_digest = database_digest();

    let credits = |text: &str| {
        json!({"do":"edit","edits":[
            {"do":"setSongMetadata","title":text,"artist":text,"author":text}
        ]})
    };
    let refused = ok(wire.call(submit(&before, 4, credits(&"🎸".repeat(160)))));
    assert_eq!(refused["reply"]["result"], "refused");
    let refusal = &refused["reply"]["refusal"];
    assert_eq!(refusal["reason"], "songMetadataStorageLimit");
    assert!(refusal["message"].as_str().unwrap().contains("8 MiB"));
    assert_eq!(refusal["choices"], json!([]));
    assert_eq!(refused["page"], before);
    assert_eq!(ok(wire.call(read(&before))), before);
    assert_eq!(database_digest(), before_digest);

    let shortened = ok(wire.call(submit(&before, 4, credits("A"))));
    assert_eq!(shortened["reply"]["result"], "done");
    let page = &shortened["page"];
    assert_eq!(
        page["songMetadata"],
        json!({"title":"A","artist":"A","author":"A"})
    );
    assert_ne!(page["score"]["revision"], before["score"]["revision"]);
    assert_eq!(page["score"]["parts"], before["score"]["parts"]);
    assert_eq!(page["project"]["dirty"], true);
    let second = save(&mut wire, page, 5);
    assert_eq!(second["project"]["dirty"], false);
    assert_ne!(second["version"], saved["version"]);
}

#[test]
fn undo_and_redo_respect_the_real_project_snapshot_limit() {
    // At 954 bars the original and the refilled score exceed the format's
    // byte boundary. Removing 200 rests makes the current score storable.
    // The corresponding 950-bar scores fit even before the removal.
    for (bars, exceeds_limit) in [(954, true), (950, false)] {
        let library = Library::new();
        let mut wire = Session::open(library.path(), FIRST);
        let original = wire.dense_rests(bars);
        assert_eq!(original["score"]["measureCount"], bars);

        if exceeds_limit {
            let creation = wire.call(project(
                &original,
                json!({
                    "action":"save","operation":operation(2)
                }),
            ));
            assert_eq!(creation["error"]["reason"], "projectCreationFailed");
            let message = creation["error"]["message"].as_str().unwrap();
            assert!(
                message.contains("8 MiB") && message.contains("scratch score remains editable")
            );
            assert_eq!(ok(wire.call(read(&original))), original);
        }

        let (remove, reinsert): (Vec<_>, Vec<_>) = rest_cells(&original)
            .take(200)
            .map(|(measure, cell)| {
                (
                    json!({"do":"deleteEvent","event":cell["event"]}),
                    json!({
                        "do":"insertRest",
                        "at":{"staff":original["staff"],"voice":1,"measure":measure,"onset":cell["onset"]},
                        "value":cell["value"]
                    }),
                )
            })
            .unzip();
        assert_eq!(remove.len(), 200);
        let cut = edit(&mut wire, &original, 3, remove)["page"].clone();
        assert_eq!(
            rest_cells(&cut).count() + 200,
            rest_cells(&original).count()
        );
        let grown = edit(&mut wire, &cut, 4, reinsert);
        assert_eq!(
            grown["reply"]["change"]["events"].as_array().unwrap().len(),
            200
        );
        let undone = ok(wire.call(submit(&grown["page"], 5, json!({"do":"undo"}))));
        assert_eq!(undone["reply"]["change"]["kind"], "undone");
        let small = &undone["page"];
        assert_eq!(small["canUndo"], true);
        assert_eq!(small["canRedo"], true);
        assert_eq!(rest_cells(small).count(), rest_cells(&cut).count());
        let first = save(&mut wire, small, 6);
        assert_eq!(first["project"]["dirty"], false);

        if exceeds_limit {
            let mut selected = read(small);
            selected["page"]["caret"] = json!({"number":5,"onset":"last"});
            let before = ok(wire.call(selected.clone()));
            assert_eq!(before["canUndo"], true);
            assert_eq!(before["canRedo"], true);
            for (op, action, label) in [(7, "undo", "Undo"), (8, "redo", "Redo")] {
                let mut request = submit(&before, op, json!({"do":action}));
                request["page"] = selected["page"].clone();
                let refused = ok(wire.call(request.clone()));
                assert_eq!(
                    refused["reply"]["result"], "refused",
                    "{}",
                    refused["reply"]
                );
                let refusal = &refused["reply"]["refusal"];
                assert_eq!(refusal["reason"], "projectHistoryLimit", "{refusal}");
                assert_eq!(refusal["choices"], json!([]));
                let message = refusal["message"].as_str().unwrap();
                assert!(
                    message.contains(label) && message.contains("8 MiB"),
                    "{message}"
                );
                assert_eq!(refused["page"], before);
                assert_eq!(ok(wire.call(request)), refused);
            }
            assert_eq!(ok(wire.call(selected)), before);
            assert_eq!(save(&mut wire, &before, 6), first);

            let (_, rest) = rest_cells(&before).next().unwrap();
            let changed = edit(
                &mut wire,
                &before,
                9,
                vec![json!({
                    "do":"deleteEvent","event":rest["event"]
                })],
            );
            let current = &changed["page"];
            assert_eq!(current["score"]["revision"], "4");
            assert_eq!(current["project"]["dirty"], true);
            let second = save(&mut wire, current, 10);
            assert_ne!(second["version"], first["version"]);
            drop(wire);
            let writer = Writer::open(
                library
                    .path()
                    .join(second["project"]["id"].as_str().unwrap()),
            )
            .unwrap();
            assert!(writer.recovery_offer().is_none());
            assert_eq!(writer.versions(None, 3).unwrap().len(), 2);
        } else {
            let redone = ok(wire.call(submit(small, 7, json!({"do":"redo"}))));
            assert_eq!(redone["reply"]["change"]["kind"], "redone");
            assert_eq!(
                rest_cells(&redone["page"]).count(),
                rest_cells(&original).count()
            );
            let cut_again = ok(wire.call(submit(&redone["page"], 8, json!({"do":"undo"}))));
            assert_eq!(cut_again["reply"]["change"]["kind"], "undone");
            let old = ok(wire.call(submit(&cut_again["page"], 9, json!({"do":"undo"}))));
            assert_eq!(old["reply"]["change"]["kind"], "undone");
            assert_eq!(first_cell(&old["page"]), first_cell(&original));
            assert_eq!(
                rest_cells(&old["page"]).count(),
                rest_cells(&original).count()
            );
            assert_ne!(
                save(&mut wire, &old["page"], 10)["version"],
                first["version"]
            );
        }
    }
}
