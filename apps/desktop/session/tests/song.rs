#![cfg(unix)]

use std::{
    fs::{self, DirBuilder},
    io::{BufRead, BufReader, Write},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
};

#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::import::parse_xml_or_mxl;
use librecompose_desktop_session::{Host, import::Association};
use librecompose_project_core::{Alteration, Step};
use librecompose_project_io::Writer;
use serde_json::{Value as Json, json};

const XML: &[u8] = include_bytes!("../../../../tests/fixtures/import/guitar.musicxml");
#[cfg(target_os = "linux")]
const MXL: &[u8] = include_bytes!("../../../../tests/fixtures/import/guitar.mxl");
const FIRST: &str = "01234567-89ab-4def-8123-456789abcdef";
const SECOND: &str = "01234567-89ab-4def-8123-456789abcdee";
static SERIAL: AtomicU64 = AtomicU64::new(1);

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

struct Wire {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Wire {
    fn start(library: Option<&Path>, namespace: &str) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_session-stdio"));
        command.args(["--preview-namespace", namespace]);
        if let Some(library) = library {
            command.env("TOO_LOUD_PREVIEW_LIBRARY", library);
        } else {
            command.env_remove("TOO_LOUD_PREVIEW_LIBRARY");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
        }
    }

    fn call(&mut self, call: Json) -> Json {
        let prefix = if call["call"].as_str().unwrap().starts_with("import") {
            "import "
        } else {
            ""
        };
        self.frame(prefix, call)
    }

    fn frame(&mut self, prefix: &str, call: Json) -> Json {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{prefix}{call}").unwrap();
        input.flush().unwrap();
        let mut line = String::new();
        assert_ne!(
            self.output.read_line(&mut line).unwrap(),
            0,
            "no reply for {call}"
        );
        serde_json::from_str(&line).unwrap()
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        drop(self.input.take());
        let status = self.child.wait().unwrap();
        if !thread::panicking() {
            assert!(status.success());
        }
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

fn preview(page: &Json) -> Json {
    json!({"call":"preview","session":page["score"]["session"],"revision":page["score"]["revision"],"rate":48000})
}

fn submit(page: &Json, id: u128, action: Json) -> Json {
    json!({"call":"submit","intent":{
        "session":page["score"]["session"],"expected":page["score"]["revision"],
        "operation":operation(id),"action":action
    },"page":page_request()})
}

fn change_fret(page: &Json, id: u128, fret: u8) -> Json {
    let note = &first_cell(page)["notes"][0]["note"];
    submit(
        page,
        id,
        json!({"do":"edit","edits":[{"do":"changeFret","note":note,"stop":{"string":1,"fret":fret}}]}),
    )
}

fn first_cell(page: &Json) -> &Json {
    &page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"][0]
}

fn verify_f_sharp(page: &Json) {
    let notes = first_cell(page)["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1);
    let note = &notes[0];
    assert_eq!(
        note["written"],
        json!({"step":"F","alteration":1,"octave":5})
    );
    assert_eq!(
        note["sounding"],
        json!({"step":"F","alteration":1,"octave":4})
    );
    assert_eq!(note["midi"], 66);
    assert_eq!(note["stop"], json!({"string":1,"fret":2}));
}

fn verify_playback(wire: &mut Wire, page: &Json, key: u8) {
    let played = ok(wire.call(preview(page)));
    assert_eq!(played["session"], page["score"]["session"]);
    assert_eq!(played["revision"], page["score"]["revision"]);
    assert_eq!(played["rate"], 48000);
    assert_eq!(played["endFrame"], 96000);
    assert_eq!(played["bars"], json!([{"number":1,"start":0,"end":96000}]));
    assert_eq!(played["holds"].as_array().unwrap().len(), 1);
    assert_eq!(played["holds"][0]["key"], key);
    assert_eq!(played["holds"][0]["start"], 0);
    assert_eq!(played["holds"][0]["end"], 24000);
}

fn author_open_e(call: &mut impl FnMut(Json) -> Json) -> Json {
    let example = ok(call(example("guitar")));
    let measures = example["score"]["measures"].as_array().unwrap();
    let last = measures.last().unwrap();
    let shortened = ok(call(submit(
        &example,
        90,
        json!({
            "do":"bars","command":"delete",
            "from":{"measure":measures[1]["measure"],"number":2},
            "to":{"measure":last["measure"],"number":last["number"]}
        }),
    )));
    assert_eq!(shortened["reply"]["result"], "done", "{shortened}");
    let blank = &shortened["page"];
    assert_eq!(blank["score"]["measureCount"], 1);
    let at = |onset| json!({"staff":blank["staff"],"voice":1,"measure":blank["score"]["measures"][0]["measure"],"onset":onset});
    let value = json!({"base":"quarter","dots":0});
    let response = ok(call(submit(
        blank,
        1,
        json!({"do":"edit","edits":[
            {"do":"insertFret","at":at("0"),"value":value,"stop":{"string":1,"fret":0}},
            {"do":"insertRest","at":at("1"),"value":value},
            {"do":"insertRest","at":at("2"),"value":value},
            {"do":"insertRest","at":at("3"),"value":value}
        ]}),
    )));
    assert_eq!(response["reply"]["result"], "done", "{response}");
    response["page"].clone()
}

#[cfg(target_os = "linux")]
fn import_review(
    call: &mut impl FnMut(Json) -> Json,
    page: &Json,
    name: &str,
    bytes: &[u8],
) -> Json {
    let begun = ok(call(json!({
        "call":"importStart","session":page["score"]["session"],"revision":page["score"]["revision"],
        "name":name,"size":bytes.len(),"generation":"1"
    })));
    let token = &begun["token"];
    const CHUNK_BYTES: usize = 64 * 1024;
    for (index, chunk) in bytes.chunks(CHUNK_BYTES).enumerate() {
        ok(call(json!({
            "call":"importChunk","token":token,"offset":index * CHUNK_BYTES,
            "data":STANDARD.encode(chunk)
        })));
    }
    ok(call(json!({"call":"importFinish","token":token})));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let status = ok(call(json!({"call":"importStatus","token":token})));
        if status["state"] == "review" {
            assert_eq!(status["report"]["editable"], true, "{status}");
            assert_eq!(status["report"]["losses"], 0);
            return token.clone();
        }
        assert_eq!(status["state"], "parsing", "{status}");
        assert!(Instant::now() < deadline, "import review timed out");
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(target_os = "linux")]
fn import_guitar(wire: &mut Wire) -> Json {
    let scratch = ok(wire.call(example("guitar")));
    let token = import_review(
        &mut |call| wire.call(call),
        &scratch,
        "guitar.musicxml",
        XML,
    );
    ok(wire.call(json!({"call":"importAccept","token":token,"operation":operation(1)})))["page"]
        .clone()
}

fn save_request(page: &Json, op: u128) -> Json {
    project(page, json!({"action":"save","operation":operation(op)}))
}

fn save(wire: &mut Wire, page: &Json, op: u128) -> Json {
    ok(wire.call(save_request(page, op)))
}

#[test]
fn song_round_trip() {
    assert_song_round_trip(|wire| author_open_e(&mut |call| wire.call(call)), None);
}

#[test]
#[cfg(target_os = "linux")]
fn imported_song_round_trip_keeps_source_associations() {
    let parsed = parse_xml_or_mxl("guitar.musicxml", XML).prepare();
    assert_song_round_trip(import_guitar, Some(&parsed.associations[0]));
}

fn assert_song_round_trip(start: impl FnOnce(&mut Wire) -> Json, source: Option<&Association>) {
    let library = Library::new();
    let mut wire = Wire::start(Some(library.path()), FIRST);
    let original = start(&mut wire);
    assert!(original.get("project").is_none());
    assert_eq!(
        first_cell(&original)["notes"][0]["stop"],
        json!({"string":1,"fret":0})
    );
    let edit = change_fret(&original, 2, 2);
    let submitted = ok(wire.call(edit.clone()));
    let edited = &submitted["page"];
    assert_eq!(submitted["reply"]["result"], "done");
    assert_eq!(first_cell(&original)["event"], first_cell(edited)["event"]);
    assert_eq!(
        first_cell(&original)["notes"][0]["note"],
        first_cell(edited)["notes"][0]["note"]
    );
    verify_f_sharp(edited);
    verify_playback(&mut wire, edited, 66);
    error(wire.call(preview(&original)), "staleRevision");
    error(wire.frame("import ", preview(edited)), "badCall");
    error(
        wire.frame("import ", project(edited, json!({"action":"list"}))),
        "badCall",
    );

    let first = save(&mut wire, edited, 3);
    assert_eq!(first["kind"], "saved");
    assert_eq!(first["project"], json!({"id":"1","dirty":false}));
    assert_eq!(save(&mut wire, edited, 3), first);
    let second = save(&mut wire, edited, 4);
    assert_eq!(second["project"], first["project"]);
    assert_ne!(second["version"], first["version"]);
    for version in [
        first["version"].as_str().unwrap(),
        second["version"].as_str().unwrap(),
    ] {
        assert_eq!(version.len(), 48);
        assert!(
            version
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        );
    }
    error(
        wire.call(project(
            edited,
            json!({"action":"save","operation":operation(2)}),
        )),
        "operationConflict",
    );
    error(
        wire.call(project(
            edited,
            json!({"action":"closeProject","operation":operation(3),"discard":false}),
        )),
        "operationConflict",
    );
    let retry = ok(wire.call(edit));
    assert_eq!(retry["reply"], submitted["reply"]);
    assert_eq!(retry["page"]["score"], edited["score"]);
    assert_eq!(retry["page"]["canUndo"], true);
    assert_eq!(retry["page"]["project"], first["project"]);
    let list = ok(wire.call(project(edited, json!({"action":"list"}))));
    assert_eq!(list, json!({"kind":"list","ids":["1"]}));

    let closed = ok(wire.call(project(
        edited,
        json!({"action":"closeProject","operation":operation(5),"discard":false}),
    )));
    assert_eq!(closed["id"], Json::Null);
    assert!(closed["page"].get("project").is_none());
    assert_ne!(
        closed["page"]["score"]["session"],
        edited["score"]["session"]
    );
    error(wire.call(preview(edited)), "closedSession");
    drop(wire);

    let actual = Writer::open(library.path().join("1")).unwrap();
    let score = actual.current().unwrap();
    let note = if let Some(source) = source {
        let note = score.describe_note(source.note).unwrap();
        assert_eq!(Some(note.event), source.event);
        note
    } else {
        score.describe_notes().next().unwrap()
    };
    assert_eq!(note.midi(), Some(66));
    assert_eq!(note.written().unwrap().step(), Step::F);
    assert_eq!(note.written().unwrap().alteration(), Alteration::Sharp);
    assert_eq!(note.sounding().unwrap().octave(), 4);
    assert_eq!(score.playback_entries(), Some(1));
    drop(actual);

    let mut reopened = Wire::start(Some(library.path()), SECOND);
    let scratch = ok(reopened.call(example("guitar")));
    error(
        reopened.call(project(edited, json!({"action":"list"}))),
        "closedSession",
    );
    let opened = ok(reopened.call(project(&scratch, json!({"action":"open","id":"1"}))));
    assert_eq!(opened["kind"], "opened");
    assert_eq!(opened["id"], "1");
    let page = &opened["page"];
    assert_eq!(page["project"], first["project"]);
    assert_ne!(
        first_cell(page)["notes"][0]["note"],
        first_cell(edited)["notes"][0]["note"]
    );
    assert_eq!(page["canUndo"], false);
    assert_eq!(page["canRedo"], false);
    verify_f_sharp(page);
    verify_playback(&mut reopened, page, 66);
}

#[test]
fn dirty_projects_require_a_decision_and_recover_after_owner_exit() {
    let library = Library::new();
    let mut owner = Wire::start(Some(library.path()), FIRST);
    let original = author_open_e(&mut |call| owner.call(call));
    let edited = ok(owner.call(change_fret(&original, 2, 2)))["page"].clone();
    assert_eq!(save(&mut owner, &edited, 3)["kind"], "saved");
    let dirty = ok(owner.call(change_fret(&edited, 4, 4)))["page"].clone();
    assert_eq!(dirty["project"], json!({"id":"1","dirty":true}));
    error(owner.call(example("piano")), "projectDirty");
    error(
        owner.call(project(&dirty, json!({"action":"open","id":"99"}))),
        "projectDirty",
    );
    error(
        owner.call(project(
            &dirty,
            json!({"action":"closeProject","operation":operation(5),"discard":false}),
        )),
        "projectDirty",
    );
    assert_eq!(ok(owner.call(read(&dirty))), dirty);

    let mut other = Wire::start(Some(library.path()), SECOND);
    let scratch = ok(other.call(example("guitar")));
    let open = project(&scratch, json!({"action":"open","id":"1"}));
    error(other.call(open.clone()), "projectBusy");
    assert_eq!(ok(other.call(read(&scratch))), scratch);
    drop(owner);

    let offered = ok(other.call(open.clone()));
    assert_eq!(offered["kind"], "recovery");
    assert_eq!(offered["hasSaved"], true);
    let token = &offered["token"];
    let dismiss = project(&scratch, json!({"action":"dismiss","id":"1","token":token}));
    assert_eq!(ok(other.call(dismiss)), json!({"kind":"cancelled"}));
    assert_eq!(ok(other.call(read(&scratch))), scratch);

    let offered_again = ok(other.call(open));
    assert_ne!(offered_again["token"], *token);
    let discard_stale = project(
        &scratch,
        json!({
            "action":"discardRecovery","id":"1","token":token,"operation":operation(6)
        }),
    );
    error(other.call(discard_stale), "staleRecovery");
    let recovered = ok(other.call(project(
        &scratch,
        json!({
            "action":"recover","id":"1","token":offered_again["token"]
        }),
    )));
    assert_eq!(recovered["kind"], "opened");
    let recovered = &recovered["page"];
    assert_eq!(recovered["project"], json!({"id":"1","dirty":true}));
    assert_eq!(recovered["canUndo"], false);
    assert_eq!(first_cell(recovered)["notes"][0]["stop"]["fret"], 4);
    verify_playback(&mut other, recovered, 68);
    error(
        other.call(project(
            &scratch,
            json!({"action":"recover","id":"1","token":offered_again["token"]}),
        )),
        "closedSession",
    );
    drop(other);

    let mut next = Wire::start(Some(library.path()), FIRST);
    let scratch = ok(next.call(example("guitar")));
    let open = project(&scratch, json!({"action":"open","id":"1"}));
    let pending = ok(next.call(open.clone()));
    assert_eq!(pending["kind"], "recovery");
    let discard = project(
        &scratch,
        json!({
            "action":"discardRecovery","id":"1","token":pending["token"],"operation":operation(7)
        }),
    );
    let opened = ok(next.call(discard.clone()));
    assert_eq!(opened["kind"], "opened");
    let saved = &opened["page"];
    verify_f_sharp(saved);
    assert_eq!(saved["project"], json!({"id":"1","dirty":false}));
    error(next.call(discard), "closedSession");

    let edited = ok(next.call(change_fret(saved, 8, 5)))["page"].clone();
    let closed = ok(next.call(project(
        &edited,
        json!({"action":"closeProject","operation":operation(9),"discard":true}),
    )));
    assert!(closed["page"].get("project").is_none());
    let reopened = ok(next.call(project(&closed["page"], json!({"action":"open","id":"1"}))));
    assert_eq!(reopened["kind"], "opened");
    verify_playback(&mut next, &reopened["page"], 66);
}

#[test]
#[cfg(target_os = "linux")]
fn dirty_project_refuses_replacing_its_song_with_an_import() {
    let library = Library::new();
    let mut owner = Wire::start(Some(library.path()), FIRST);
    let original = import_guitar(&mut owner);
    let edited = ok(owner.call(change_fret(&original, 2, 2)))["page"].clone();
    assert_eq!(save(&mut owner, &edited, 3)["kind"], "saved");
    let dirty = ok(owner.call(change_fret(&edited, 4, 4)))["page"].clone();
    assert_eq!(dirty["project"], json!({"id":"1","dirty":true}));
    let token = import_review(&mut |call| owner.call(call), &dirty, "guitar.mxl", MXL);
    error(
        owner.call(json!({"call":"importAccept","token":token,"operation":operation(5)})),
        "projectDirty",
    );
    assert_eq!(ok(owner.call(read(&dirty))), dirty);
}

fn direct(host: &mut Host, call: Json) -> Json {
    serde_json::from_str(&host.answer(&call.to_string())).unwrap()
}

#[test]
#[cfg(target_os = "linux")]
fn adopted_mxl_keeps_import_authority_and_full_editor_history() {
    let library = Library::new();
    let mut host = Host::default().with_preview_library(library.path().into());
    let scratch = ok(direct(&mut host, example("guitar")));
    let token = import_review(
        &mut |call| direct(&mut host, call),
        &scratch,
        "guitar.mxl",
        MXL,
    );
    let accept = json!({"call":"importAccept","token":token,"operation":operation(1)});
    let original = ok(direct(&mut host, accept.clone()));
    let imported = &original["page"];
    let source = host.imported_source().unwrap().1[0].clone();
    let change = change_fret(imported, 2, 2);
    let f_sharp = ok(direct(&mut host, change.clone()));
    let page = &f_sharp["page"];
    let event = first_cell(page)["event"].clone();
    let note = first_cell(page)["notes"][0]["note"].clone();
    let chord = ok(direct(
        &mut host,
        submit(
            page,
            3,
            json!({"do":"edit","edits":[
                {"do":"addFret","event":event,"stop":{"string":2,"fret":2}}
            ]}),
        ),
    ))["page"]
        .clone();
    let chord_note = first_cell(&chord)["notes"][1]["note"].clone();
    let before_save =
        ok(direct(&mut host, submit(&chord, 4, json!({"do":"undo"}))))["page"].clone();
    assert_eq!(before_save["canUndo"], true);
    assert_eq!(before_save["canRedo"], true);
    let save_call = project(
        &before_save,
        json!({"action":"save","operation":operation(5)}),
    );
    let saved = ok(direct(&mut host, save_call.clone()));
    assert_eq!(saved["project"], json!({"id":"1","dirty":false}));
    let shown = ok(direct(&mut host, accept));
    assert_eq!(shown["receipt"], original["receipt"]);
    let shown = &shown["page"];
    assert_eq!(shown["score"], before_save["score"]);
    assert_eq!(shown["canUndo"], true);
    assert_eq!(shown["canRedo"], true);
    assert_eq!(host.imported_source().unwrap().1[0].note, source.note);
    assert_eq!(host.imported_source().unwrap().1[0].event, source.event);
    let retry = ok(direct(&mut host, change));
    assert_eq!(retry["reply"], f_sharp["reply"]);
    assert_eq!(&retry["page"], shown);

    let redo = ok(direct(&mut host, submit(shown, 6, json!({"do":"redo"}))));
    let page = &redo["page"];
    assert_eq!(redo["reply"]["result"], "done");
    assert_eq!(first_cell(page)["notes"][1]["note"], chord_note);
    assert_eq!(page["project"]["dirty"], true);
    error(direct(&mut host, save_call), "staleRevision");
    let conflicting = ok(direct(&mut host, change_fret(page, 6, 8)));
    assert_eq!(
        conflicting["reply"]["refusal"]["reason"],
        "operationConflict"
    );

    let choice = ok(direct(
        &mut host,
        submit(
            page,
            7,
            json!({"do":"edit","edits":[
                {"do":"changePitch","note":note,"pitch":{"step":"E","alteration":0,"octave":4}}
            ]}),
        ),
    ));
    assert_eq!(choice["reply"]["refusal"]["reason"], "chooseString");
    assert_eq!(&choice["page"], page);
    let shorter = ok(direct(
        &mut host,
        submit(
            page,
            8,
            json!({"do":"edit","edits":[
                {"do":"changeDuration","event":event,"value":{"base":"eighth","dots":0}}
            ]}),
        ),
    ))["page"]
        .clone();
    assert_eq!(first_cell(&shorter)["value"]["base"], "eighth");
    let removed = ok(direct(
        &mut host,
        submit(
            &shorter,
            9,
            json!({"do":"edit","edits":[
                {"do":"deleteNote","note":chord_note}
            ]}),
        ),
    ))["page"]
        .clone();
    assert_eq!(first_cell(&removed)["notes"].as_array().unwrap().len(), 1);
    let remove_event = ok(direct(
        &mut host,
        submit(
            &removed,
            10,
            json!({"do":"edit","edits":[
                {"do":"deleteEvent","event":event}
            ]}),
        ),
    ))["page"]
        .clone();
    assert_eq!(first_cell(&remove_event)["kind"], "space");
    let undone = ok(direct(
        &mut host,
        submit(&remove_event, 11, json!({"do":"undo"})),
    ))["page"]
        .clone();
    assert_eq!(first_cell(&undone)["event"], event);
    assert_eq!(first_cell(&undone)["notes"][0]["note"], note);
    assert_eq!(first_cell(&undone)["value"]["base"], "eighth");
    let restored_chord =
        ok(direct(&mut host, submit(&undone, 12, json!({"do":"undo"}))))["page"].clone();
    assert_eq!(first_cell(&restored_chord)["notes"][1]["note"], chord_note);
}

#[test]
fn refused_creation_keeps_scratch_editable_and_lease_drift_requires_reopen() {
    let library = Library::new();
    let absent = library.path().join("not-created");
    let mut no_directory = Wire::start(Some(&absent), FIRST);
    let original = author_open_e(&mut |call| no_directory.call(call));
    let edited = ok(no_directory.call(change_fret(&original, 2, 2)))["page"].clone();
    let failed = project(&edited, json!({"action":"save","operation":operation(3)}));
    error(no_directory.call(failed.clone()), "projectCreationFailed");
    error(no_directory.call(failed), "projectCreationFailed");
    assert!(!absent.exists());
    assert_eq!(ok(no_directory.call(read(&edited))), edited);
    let later = ok(no_directory.call(change_fret(&edited, 4, 4)))["page"].clone();
    assert_eq!(first_cell(&later)["notes"][0]["stop"]["fret"], 4);
    assert!(later.get("project").is_none());
    drop(no_directory);

    let mut wire = Wire::start(Some(library.path()), FIRST);
    let drums = ok(wire.call(example("percussion")));
    error(
        wire.call(project(
            &drums,
            json!({"action":"save","operation":operation(5)}),
        )),
        "projectUnsupported",
    );
    assert_eq!(fs::read_dir(library.path()).unwrap().count(), 0);
    assert_eq!(ok(wire.call(read(&drums))), drums);

    drop(wire);

    // Check an absent path on the first Save and on the first Discard
    // independently, then check a replacement inode as a distinct loss.
    for (replace, discard_first) in [(false, false), (false, true), (true, false)] {
        let library = Library::new();
        let mut host = Host::default().with_preview_library(library.path().into());
        let original = author_open_e(&mut |call| direct(&mut host, call));
        let f_sharp = ok(direct(&mut host, change_fret(&original, 2, 2)))["page"].clone();
        let saved = ok(direct(
            &mut host,
            project(&f_sharp, json!({"action":"save","operation":operation(3)})),
        ));
        let dirty = ok(direct(&mut host, change_fret(&f_sharp, 4, 4)))["page"].clone();
        assert_eq!(dirty["project"], json!({"id":"1","dirty":true}));
        assert_eq!(first_cell(&dirty)["notes"][0]["stop"]["fret"], 4);
        assert!(host.needs_close_decision());

        let slot = library.path().join("1");
        let moved = library.path().join("moved");
        fs::rename(&slot, &moved).unwrap();
        if replace {
            DirBuilder::new().mode(0o700).create(&slot).unwrap();
        }
        let save = project(&dirty, json!({"action":"save","operation":operation(5)}));
        let discard = project(
            &dirty,
            json!({"action":"closeProject","operation":operation(6),"discard":true}),
        );
        let first = if discard_first { &discard } else { &save };
        error(direct(&mut host, first.clone()), "projectUncertain");
        assert!(!host.needs_close_decision());
        error(direct(&mut host, save), "projectUncertain");
        error(direct(&mut host, discard), "projectUncertain");
        error(
            direct(&mut host, change_fret(&dirty, 7, 5)),
            "projectUncertain",
        );
        assert_eq!(ok(direct(&mut host, read(&dirty))), dirty);

        let left = ok(direct(
            &mut host,
            project(&dirty, json!({"action":"leaveUncertain"})),
        ));
        assert_eq!(left["kind"], "opened");
        assert_eq!(left["id"], Json::Null);
        assert!(left["page"].get("project").is_none());
        assert_ne!(left["page"]["score"]["session"], dirty["score"]["session"]);
        assert_eq!(slot.exists(), replace);
        assert_eq!(
            fs::read_dir(library.path()).unwrap().count(),
            1 + usize::from(replace)
        );
        if replace {
            fs::remove_dir(&slot).unwrap();
        }
        fs::rename(&moved, &slot).unwrap();
        let writer = Writer::open(&slot).unwrap();
        let version: String = writer
            .current_version()
            .unwrap()
            .to_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(saved["version"], version);
        assert_eq!(
            writer
                .current()
                .unwrap()
                .describe_notes()
                .next()
                .unwrap()
                .midi(),
            Some(66)
        );
        drop(writer);

        let offered = ok(direct(
            &mut host,
            project(&left["page"], json!({"action":"open","id":"1"})),
        ));
        assert_eq!(offered["kind"], "recovery");
        assert_eq!(offered["hasSaved"], true);
        let resumed = ok(direct(
            &mut host,
            project(
                &left["page"],
                json!({
                    "action":"recover","id":"1","token":offered["token"]
                }),
            ),
        ));
        let played = ok(direct(&mut host, preview(&resumed["page"])));
        assert_eq!(played["holds"].as_array().unwrap().len(), 1);
        assert_eq!(played["holds"][0]["key"], 68);
    }
}

#[test]
fn first_unsaved_work_survives_offer_replacement_and_is_discarded_only_explicitly() {
    let library = Library::new();
    let slot = library.path().join("1");
    DirBuilder::new().mode(0o700).create(&slot).unwrap();
    let prepared = parse_xml_or_mxl("guitar.musicxml", XML).prepare();
    let writer = Writer::create(&slot, prepared.project.unwrap(), &[]).unwrap();
    assert!(writer.current_version().is_none());
    drop(writer);

    let mut wire = Wire::start(Some(library.path()), FIRST);
    let initial = ok(wire.call(example("guitar")));
    let open = project(&initial, json!({"action":"open","id":"1"}));
    let old = ok(wire.call(open.clone()));
    assert_eq!(old["kind"], "recovery");
    assert_eq!(old["hasSaved"], false);
    let replacement = ok(wire.call(open));
    assert_ne!(old["token"], replacement["token"]);
    let discard = |page: &Json, offer: &Json| {
        project(
            page,
            json!({"action":"discardRecovery","id":"1","token":offer["token"],"operation":operation(20)}),
        )
    };
    error(wire.call(discard(&initial, &old)), "staleRecovery");
    let edit = submit(
        &initial,
        21,
        json!({"do":"edit","edits":[{
            "do":"insertFret",
            "at":{"staff":initial["staff"],"voice":1,"measure":initial["stops"][0]["measure"],"onset":"0"},
            "value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":0}
        }]}),
    );
    let page = ok(wire.call(edit))["page"].clone();
    error(wire.call(discard(&initial, &replacement)), "staleRevision");
    error(wire.call(discard(&page, &replacement)), "staleRecovery");
    let reopen = project(&page, json!({"action":"open","id":"1"}));
    let latest = ok(wire.call(reopen.clone()));
    assert_eq!(latest["hasSaved"], false);
    assert_eq!(
        ok(wire.call(discard(&page, &latest))),
        json!({"kind":"cancelled"})
    );
    assert_eq!(ok(wire.call(read(&page))), page);
    error(wire.call(reopen), "projectUnavailable");
    assert_eq!(ok(wire.call(read(&page))), page);
    let writer = Writer::open(&slot).unwrap();
    assert!(writer.recovery_offer().is_none());
    assert!(writer.current().is_none());
}

#[test]
fn library_is_opt_in_and_concurrent_creates_claim_distinct_numeric_slots() {
    let mut scratch_only = Wire::start(None, FIRST);
    let original = author_open_e(&mut |call| scratch_only.call(call));
    verify_playback(&mut scratch_only, &original, 64);
    error(
        scratch_only.call(project(&original, json!({"action":"list"}))),
        "projectLibraryUnavailable",
    );
    error(
        scratch_only.call(project(
            &original,
            json!({"action":"save","operation":operation(2)}),
        )),
        "projectLibraryUnavailable",
    );
    assert_eq!(ok(scratch_only.call(read(&original))), original);
    drop(scratch_only);

    let library = Library::new();
    let left = Wire::start(Some(library.path()), FIRST);
    let right = Wire::start(Some(library.path()), SECOND);
    let barrier = std::sync::Barrier::new(2);
    let save_scratch = |mut wire: Wire| {
        let scratch = ok(wire.call(example("guitar")));
        barrier.wait();
        save(&mut wire, &scratch, 30)["project"]["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let mut ids = thread::scope(|scope| {
        let other = scope.spawn(|| save_scratch(right));
        let own = save_scratch(left);
        [own, other.join().unwrap()]
    });
    ids.sort();
    assert_eq!(ids, ["1", "2"]);

    let mut wire = Wire::start(Some(library.path()), FIRST);
    let scratch = ok(wire.call(example("guitar")));
    let listed = ok(wire.call(project(&scratch, json!({"action":"list"}))));
    assert_eq!(listed["ids"], json!(["2", "1"]));
    error(
        wire.call(project(&scratch, json!({"action":"open","id":"../1"}))),
        "badProjectId",
    );
    let bad_slot = library.path().join("3");
    DirBuilder::new().mode(0o700).create(&bad_slot).unwrap();
    error(
        wire.call(project(&scratch, json!({"action":"open","id":"3"}))),
        "projectStorageFailed",
    );
    assert_eq!(ok(wire.call(read(&scratch))), scratch);
    for id in 4..=1025 {
        DirBuilder::new()
            .mode(0o700)
            .create(library.path().join(id.to_string()))
            .unwrap();
    }
    error(
        wire.call(project(&scratch, json!({"action":"list"}))),
        "projectLibraryLimit",
    );
    let failed = wire.call(project(
        &scratch,
        json!({"action":"save","operation":operation(31)}),
    ));
    error(failed, "projectCreationFailed");
    assert!(!library.path().join("1026").exists());
    assert_eq!(ok(wire.call(read(&scratch))), scratch);
}
