#![cfg(unix)]

use std::{
    fs::{self, DirBuilder},
    io::{BufRead, BufReader, Write},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value as Json, json};

const XML: &[u8] = include_bytes!("../../../../tests/fixtures/import/guitar.musicxml");
const FIRST: &str = "76543210-89ab-4def-8123-456789abcdef";
const SECOND: &str = "76543210-89ab-4def-8123-456789abcdee";
static SERIAL: AtomicU64 = AtomicU64::new(0);

struct Library(PathBuf);

impl Library {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "tooloud-measures-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path)
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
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
        if let Some(path) = library {
            command.env("TOO_LOUD_PREVIEW_LIBRARY", path);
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
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{prefix}{call}").unwrap();
        input.flush().unwrap();
        let mut line = String::new();
        assert_ne!(self.output.read_line(&mut line).unwrap(), 0, "{call}");
        serde_json::from_str(&line).unwrap()
    }

    fn open(&mut self, score: &str) -> Json {
        ok(self.call(json!({"call":"open", "score":score, "page":window(1,16)})))
    }

    fn read(&mut self, page: &Json, request: Json) -> Json {
        ok(self.call(json!({"call":"read", "session":page["score"]["session"], "page":request})))
    }

    fn project(&mut self, page: &Json, action: Json) -> Json {
        let mut call = action;
        call["call"] = json!("project");
        call["session"] = page["score"]["session"].clone();
        call["revision"] = page["score"]["revision"].clone();
        self.call(call)
    }

    fn preview(&mut self, page: &Json) -> Json {
        ok(self.call(json!({
            "call":"preview","session":page["score"]["session"],
            "revision":page["score"]["revision"],"rate":48000
        })))
    }

    fn import(&mut self, name: &str, bytes: &[u8]) -> Json {
        let page = self.open("guitar");
        let started = ok(self.call(json!({
            "call":"importStart", "session":page["score"]["session"], "revision":page["score"]["revision"],
            "name":name, "size":bytes.len(), "generation":"1"
        })));
        let token = &started["token"];
        for (index, chunk) in bytes.chunks(64 * 1024).enumerate() {
            ok(self.call(json!({"call":"importChunk", "token":token,"offset":index * 64 * 1024,"data":STANDARD.encode(chunk)})));
        }
        ok(self.call(json!({"call":"importFinish", "token":token})));
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let status = ok(self.call(json!({"call":"importStatus", "token":token})));
            if status["state"] == "review" {
                assert_eq!(status["report"]["editable"], true, "{status}");
                break;
            }
            assert_eq!(status["state"], "parsing", "{status}");
            assert!(Instant::now() < deadline, "import timed out");
            thread::sleep(Duration::from_millis(10));
        }
        ok(self.call(json!({"call":"importAccept", "token":token,"operation":op(99)})))["page"]
            .clone()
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

fn done(answer: Json) -> Json {
    let answer = ok(answer);
    assert_eq!(answer["reply"]["result"], "done", "{answer}");
    answer
}

fn refused(answer: Json, reason: &str) -> Json {
    let answer = ok(answer);
    assert_eq!(answer["reply"]["result"], "refused", "{answer}");
    assert_eq!(answer["reply"]["refusal"]["reason"], reason, "{answer}");
    assert_eq!(answer["reply"]["refusal"]["choices"], json!([]));
    answer["page"].clone()
}

fn op(number: u128) -> String {
    format!("{number:032x}")
}

fn window(first: usize, count: usize) -> Json {
    json!({"first":first, "count":count, "voice":1,"step":{"base":"quarter","dots":0}})
}

fn at(page: &Json, number: usize, onset: &str) -> Json {
    let mut request = window(number, 16);
    request["caret"] = json!({"measure":endpoint(page, number)["measure"],"onset":onset});
    request
}

fn endpoint(page: &Json, number: usize) -> Json {
    let head = page["score"]["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|head| head["number"] == number)
        .expect("measure in projected window");
    json!({"measure":head["measure"], "number":number})
}

fn submit(page: &Json, operation: u128, action: Json, request: Json) -> Json {
    json!({"call":"submit","intent":{
        "session":page["score"]["session"],"expected":page["score"]["revision"],
        "operation":op(operation),"action":action
    },"page":request})
}

fn bars(page: &Json, operation: u128, command: &str, from: usize, to: usize) -> Json {
    let mut request = window(from, 16);
    request["caret"] = json!({"number":from, "onset":"first"});
    submit(
        page,
        operation,
        json!({"do":"bars", "command":command, "from":endpoint(page,from), "to":endpoint(page,to)}),
        request,
    )
}

fn paste(
    page: &Json,
    operation: u128,
    command: &str,
    from: usize,
    to: usize,
    token: u128,
    replace: bool,
) -> Json {
    let mut call = bars(page, operation, command, from, to);
    call["intent"]["action"]["clipboard"] = json!(op(token));
    if replace {
        call["intent"]["action"]["replace"] = json!(true);
    }
    call
}

fn bar_view(page: &Json, staff: usize, number: usize) -> &Json {
    let name = endpoint(page, number)["measure"].clone();
    page["score"]["parts"][0]["staves"][staff]["bars"]
        .as_array()
        .unwrap()
        .iter()
        .find(|bar| bar["measure"] == name)
        .expect("staff bar in window")
}

fn cells(page: &Json, number: usize) -> &[Json] {
    bar_view(page, 0, number)["voices"][0]["cells"]
        .as_array()
        .unwrap()
}

fn ids(page: &Json, number: usize) -> (Json, Vec<Json>) {
    let cells = cells(page, number);
    (
        cells[0]["notes"][0]["note"].clone(),
        cells.iter().map(|cell| cell["event"].clone()).collect(),
    )
}

fn caret(page: &Json) -> &Json {
    &page["stops"][page["caret"].as_u64().unwrap() as usize]
}

fn assert_guitar(page: &Json, number: usize, fret: u8) {
    let cells = cells(page, number);
    assert_eq!(cells.len(), 4, "{cells:?}");
    for (index, cell) in cells.iter().enumerate() {
        assert_eq!(cell["onset"], index.to_string());
        assert_eq!(cell["value"]["base"], "quarter");
        assert_eq!(cell["value"]["dots"], 0);
        assert!(cell["event"].is_string());
        assert_eq!(cell["kind"], if index == 0 { "notes" } else { "rest" });
    }
    let note = &cells[0]["notes"][0];
    assert_eq!(cells[0]["notes"].as_array().unwrap().len(), 1);
    let (step, alteration, midi) = if fret == 0 {
        ("E", 0, 64)
    } else {
        ("F", 1, 66)
    };
    assert_eq!(
        note["written"],
        json!({"step":step,"alteration":alteration,"octave":5})
    );
    assert_eq!(
        note["sounding"],
        json!({"step":step,"alteration":alteration,"octave":4})
    );
    assert_eq!(note["midi"], midi);
    assert_eq!(note["stop"], json!({"string":1,"fret":fret}));
}

#[test]
fn xml_copy_is_immutable_and_managed_paste_round_trips() {
    let library = Library::new();
    let mut wire = Wire::start(Some(&library.0), FIRST);
    let page = wire.import("guitar.musicxml", XML);
    assert_guitar(&page, 1, 0);
    let original_ids = ids(&page, 1);
    let mut copy = bars(&page, 1, "copy", 1, 1);
    copy["page"] = at(&page, 1, "2");
    let copied = done(wire.call(copy.clone()));
    let mut page = copied["page"].clone();
    assert_eq!(
        copied["reply"],
        json!({"result":"done","operation":op(1),"revision":page["score"]["revision"],"change":{"kind":"unchanged"}})
    );
    assert_eq!(page["clipboard"], json!({"token":op(1),"count":1}));
    assert_eq!(page["canUndo"], false);
    assert_eq!(page["lastOperation"], Json::Null);
    assert_eq!(caret(&page)["onset"], "2");
    page = done(wire.call(submit(
        &page,
        2,
        json!({"do":"edit","edits":[
            {"do":"changeFret","note":original_ids.0,"stop":{"string":1,"fret":2}}
        ]}),
        window(1, 16),
    )))["page"]
        .clone();
    assert_guitar(&page, 1, 2);
    assert_eq!(ids(&page, 1), original_ids);
    let saved = ok(wire.project(&page, json!({"action":"save","operation":op(3)})));
    let project = saved["project"]["id"].clone();
    page = done(wire.call(bars(&page, 4, "duplicate", 1, 1)))["page"].clone();
    assert_eq!(caret(&page)["number"], 2);
    assert_eq!(page["score"]["measureCount"], 2);
    assert_eq!(page["project"]["dirty"], true);
    assert_guitar(&page, 2, 2);
    let duplicate_ids = ids(&page, 2);
    assert_ne!(duplicate_ids.0, original_ids.0);
    for event in &duplicate_ids.1 {
        assert!(!original_ids.1.contains(event));
    }
    let mut unconfirmed = paste(&page, 5, "paste", 2, 2, 1, false);
    unconfirmed["page"] = at(&page, 2, "2");
    let unchanged = refused(wire.call(unconfirmed), "replaceRequired");
    for key in [
        "score",
        "clipboard",
        "project",
        "lastOperation",
        "canUndo",
        "canRedo",
    ] {
        assert_eq!(unchanged[key], page[key]);
    }
    assert_eq!(caret(&unchanged)["onset"], "2");
    let replace = paste(&page, 6, "paste", 2, 2, 1, true);
    let placed = done(wire.call(replace.clone()));
    page = placed["page"].clone();
    assert_guitar(&page, 1, 2);
    assert_guitar(&page, 2, 0);
    let pasted_ids = ids(&page, 2);
    assert_ne!(pasted_ids.0, original_ids.0);
    assert_ne!(pasted_ids.0, duplicate_ids.0);
    for event in &pasted_ids.1 {
        assert!(!original_ids.1.contains(event));
        assert!(!duplicate_ids.1.contains(event));
    }
    assert_eq!(placed["reply"]["change"]["events"], json!(pasted_ids.1));
    assert_eq!(placed["reply"]["change"]["notes"], json!([pasted_ids.0]));
    let preview = wire.preview(&page);
    let pitches: Vec<_> = preview["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| &hold["key"])
        .collect();
    assert_eq!(pitches, vec![&json!(66), &json!(64)]);

    page = done(wire.call(submit(&page, 7, json!({"do":"undo"}), window(1, 16))))["page"].clone();
    assert_eq!(ids(&page, 2), duplicate_ids);
    assert_eq!(page["canRedo"], true);
    let retried = done(wire.call(replace));
    assert_eq!(retried["reply"], placed["reply"]);
    assert_eq!(retried["page"]["score"], page["score"]);
    assert_eq!(retried["page"]["canRedo"], true);
    page = done(wire.call(submit(&page, 8, json!({"do":"redo"}), window(1, 16))))["page"].clone();
    assert_eq!(ids(&page, 2), pasted_ids);
    ok(wire.project(&page, json!({"action":"save","operation":op(9)})));
    let current_copy = done(wire.call(bars(&page, 10, "copy", 2, 2)))["page"].clone();
    let replayed_copy = done(wire.call(copy));
    assert_eq!(replayed_copy["reply"], copied["reply"]);
    assert_eq!(
        replayed_copy["page"]["clipboard"],
        current_copy["clipboard"]
    );
    assert_eq!(replayed_copy["page"]["project"]["dirty"], false);
    drop(wire);

    let mut fresh = Wire::start(Some(&library.0), SECOND);
    let scratch = fresh.open("guitar");
    let page = ok(fresh.project(&scratch, json!({"action":"open","id":project})))["page"].clone();
    assert_guitar(&page, 1, 2);
    assert_guitar(&page, 2, 0);
    assert_ne!(ids(&page, 1).0, ids(&page, 2).0);
    assert!(page.get("clipboard").is_none());
    assert_eq!(page["canUndo"], false);
    assert_eq!(page["project"]["dirty"], false);
    refused(
        fresh.call(bars(&page, 9, "copy", 1, 1)),
        "operationConflict",
    );
}

#[test]
fn blank_neighbor_cut_paste_and_failed_capture_leave_one_history() {
    let mut wire = Wire::start(None, FIRST);
    let original = wire.open("guitar");
    let mut page = refused(
        wire.call(bars(&original, 1, "cut", 1, 1)),
        "emptyBarSelection",
    );
    assert_eq!(page["score"], original["score"]);
    assert!(page.get("clipboard").is_none());
    assert_eq!(page["canUndo"], false);
    let source = endpoint(&page, 1);
    page = done(wire.call(submit(&page, 1, json!({"do":"edit","edits":[{
        "do":"insertFret", "at":{"staff":page["staff"],"voice":1,"measure":source["measure"],"onset":"0"},
        "value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":0}
    }]}), window(1,16))))["page"].clone();
    let old_id = ids(&page, 1).0;
    page = done(wire.call(bars(&page, 2, "cut", 1, 1)))["page"].clone();
    assert_eq!(cells(&page, 1)[0]["kind"], "space");
    assert_eq!(page["clipboard"], json!({"token":op(2),"count":1}));
    page = refused(
        wire.call(paste(&page, 3, "paste", 2, 2, 1, false)),
        "clipboardUnavailable",
    );
    assert_eq!(page["clipboard"]["token"], op(2));
    page = done(wire.call(paste(&page, 3, "paste", 2, 2, 2, false)))["page"].clone();
    assert_eq!(cells(&page, 2)[0]["notes"][0]["midi"], 64);
    assert_ne!(ids(&page, 2).0, old_id);
    assert_eq!(caret(&page)["number"], 2);
    page = done(wire.call(submit(&page, 4, json!({"do":"undo"}), window(1, 16))))["page"].clone();
    assert_eq!(cells(&page, 2)[0]["kind"], "space");
    assert_eq!(page["clipboard"]["token"], op(2));
    page = done(wire.call(submit(&page, 5, json!({"do":"undo"}), window(1, 16))))["page"].clone();
    assert_eq!(ids(&page, 1).0, old_id);
    assert_eq!(page["canRedo"], true);
    let rejected = refused(wire.call(bars(&page, 2, "copy", 1, 1)), "operationConflict");
    assert_eq!(rejected["clipboard"], page["clipboard"]);
    assert_eq!(rejected["canRedo"], true);
}

#[test]
fn grows_requested_window_and_clamps_again_after_delete_or_history() {
    let mut wire = Wire::start(None, FIRST);
    let mut page = wire.import("guitar.musicxml", XML);
    assert_eq!(page["score"]["measures"].as_array().unwrap().len(), 1);
    let last = refused(wire.call(bars(&page, 1, "delete", 1, 1)), "lastBar");
    assert_eq!(last["score"], page["score"]);
    let source = ids(&page, 1);
    for (index, count) in [1, 2, 4, 8].into_iter().enumerate() {
        let count_before = count as u64;
        let revision = page["score"]["revision"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap();
        let answer = done(wire.call(bars(&page, (index + 1) as u128, "duplicate", 1, count)));
        assert_eq!(answer["reply"]["revision"], (revision + 1).to_string());
        assert_eq!(
            answer["reply"]["change"]["events"]
                .as_array()
                .unwrap()
                .len(),
            count * 4
        );
        page = answer["page"].clone();
        assert_eq!(page["score"]["measureCount"], count_before * 2);
        assert_eq!(
            page["score"]["measures"].as_array().unwrap().len(),
            count * 2
        );
        assert_eq!(caret(&page)["number"], count + 1);
        assert_eq!(ids(&page, 1), source);
        for number in count + 1..=count * 2 {
            assert_guitar(&page, number, 0);
            assert_ne!(ids(&page, number), source);
        }
    }
    page = done(wire.call(bars(&page, 5, "insertAfter", 16, 16)))["page"].clone();
    assert_eq!(page["score"]["measureCount"], 17);
    assert_eq!(page["score"]["measures"][0]["number"], 2);
    assert_eq!(page["score"]["measures"].as_array().unwrap().len(), 16);
    assert_eq!(caret(&page)["number"], 17);
    let mut delete = bars(&page, 6, "delete", 17, 17);
    delete["page"] = at(&page, 17, "2");
    let deleted = done(wire.call(delete.clone()));
    page = deleted["page"].clone();
    assert_eq!(page["score"]["measureCount"], 16);
    assert_eq!(page["score"]["measures"][0]["number"], 1);
    assert_eq!(caret(&page)["number"], 16);
    assert_eq!(caret(&page)["onset"], "0");
    assert_eq!(done(wire.call(delete.clone())), deleted);
    let reread = wire.read(&page, delete["page"].clone());
    assert_eq!(reread, page);

    let stale = ok(wire.call({
        let mut call = delete.clone();
        call["intent"]["operation"] = json!(op(7));
        call
    }));
    assert_eq!(
        stale["reply"],
        json!({"result":"stale","current":page["score"]["revision"]})
    );
    let mut invalid = delete.clone();
    invalid["intent"]["operation"] = json!(op(7));
    invalid["intent"]["expected"] = page["score"]["revision"].clone();
    assert_eq!(
        refused(wire.call(invalid), "invalidBarSelection")["score"],
        page["score"]
    );
    let retired_caret = delete["page"].clone();
    page = done(wire.call(submit(
        &page,
        7,
        json!({"do":"undo"}),
        retired_caret.clone(),
    )))["page"]
        .clone();
    assert_eq!(page["score"]["measureCount"], 17);
    page = done(wire.call(submit(&page, 8, json!({"do":"redo"}), retired_caret)))["page"].clone();
    assert_eq!(page["score"]["measureCount"], 16);
    assert_eq!(page["score"]["measures"].as_array().unwrap().len(), 16);
    assert_eq!(caret(&page)["number"], 16);
}

#[test]
fn redo_projects_the_original_window_and_both_restored_caret_anchors() {
    let mut wire = Wire::start(None, FIRST);
    for anchor in ["named", "numbered", "window"] {
        let page = wire.open("guitar");
        let page = done(wire.call(bars(&page, 1, "insertAfter", 8, 8)))["page"].clone();
        let ninth = endpoint(&page, 9);
        assert_eq!(caret(&page)["number"], 9);
        assert_eq!(caret(&page)["onset"], "0");

        let mut request = window(2, 8);
        request["caret"] = match anchor {
            "named" => json!({"measure":ninth["measure"],"onset":"2"}),
            "numbered" => json!({"number":9,"onset":"last"}),
            _ => Json::Null,
        };
        let undone =
            done(wire.call(submit(&page, 2, json!({"do":"undo"}), request.clone())))["page"]
                .clone();
        assert_eq!(undone["score"]["measureCount"], 8);
        assert_eq!(undone["score"]["measures"][0]["number"], 1);
        assert_eq!(
            caret(&undone)["number"],
            if anchor == "window" { 1 } else { 8 }
        );
        assert_eq!(
            caret(&undone)["onset"],
            if anchor == "numbered" { "3" } else { "0" }
        );
        assert_eq!(wire.read(&undone, request.clone()), undone);

        let redone =
            done(wire.call(submit(&undone, 3, json!({"do":"redo"}), request.clone())))["page"]
                .clone();
        assert_eq!(redone["score"]["measureCount"], 9);
        assert_eq!(redone["score"]["measures"][0]["number"], 2, "{anchor}");
        assert_eq!(endpoint(&redone, 9), ninth);
        assert_eq!(
            caret(&redone)["number"],
            if anchor == "window" { 2 } else { 9 },
            "{anchor}"
        );
        assert_eq!(
            caret(&redone)["onset"],
            match anchor {
                "named" => "2",
                "numbered" => "3",
                _ => "0",
            },
            "{anchor}"
        );
        assert_eq!(wire.read(&redone, request), redone);
    }
}

#[test]
fn history_follows_the_changed_region_after_validating_the_original_request() {
    let mut wire = Wire::start(None, FIRST);
    let page = wire.open("guitar");
    let measure = endpoint(&page, 2);
    let edit = json!({"do":"edit","edits":[{
        "do":"insertFret",
        "at":{"staff":page["staff"],"voice":1,"measure":measure["measure"],"onset":"2"},
        "value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":0}
    }]});
    let page = done(wire.call(submit(&page, 1, edit, window(1, 8))))["page"].clone();
    let mut request = window(usize::MAX, 2);
    request["caret"] = json!({"number":usize::MAX,"onset":"last"});
    let read = wire.read(&page, request.clone());
    assert_eq!(read["score"]["measures"][0]["number"], 7);
    assert_eq!(caret(&read)["number"], 8);
    assert_eq!(caret(&read)["onset"], "3");
    let undone =
        done(wire.call(submit(&page, 2, json!({"do":"undo"}), request.clone())))["page"].clone();
    assert_eq!(caret(&undone)["measure"], measure["measure"]);
    assert_eq!(caret(&undone)["onset"], "2");
    assert_eq!(undone["canRedo"], true);

    for (invalid, reason) in [
        (json!({"measure":"unissued","onset":"2"}), "unknownName"),
        (
            json!({"measure":measure["measure"],"onset":"-1"}),
            "badOnset",
        ),
    ] {
        let mut invalid_request = request.clone();
        invalid_request["caret"] = invalid;
        let refusal = wire.call(submit(&undone, 3, json!({"do":"redo"}), invalid_request));
        assert_eq!(refusal["error"]["reason"], reason);
        let current = wire.read(&undone, window(1, 8));
        assert_eq!(current["score"]["revision"], undone["score"]["revision"]);
        assert_eq!(current["canRedo"], true);
    }
    let redone = done(wire.call(submit(&undone, 3, json!({"do":"redo"}), request)))["page"].clone();
    assert_eq!(caret(&redone)["measure"], measure["measure"]);
    assert_eq!(caret(&redone)["onset"], "2");
    assert_eq!(redone["canRedo"], false);
}

#[test]
fn long_score_uses_live_names_across_windows_and_preserves_surviving_music() {
    let mut wire = Wire::start(None, FIRST);
    let start = wire.open("longGuitar");
    let end = wire.read(&start, window(241, 16));
    let far_endpoint = endpoint(&end, 256);
    let far_ids = ids(&end, 256);
    let mid = wire.read(&end, window(16, 16));
    let mut copy = bars(&start, 1, "copy", 15, 16);
    copy["intent"]["action"]["to"] = endpoint(&mid, 17);
    copy["page"] = at(&start, 15, "2");
    let copied = done(wire.call(copy));
    assert_eq!(
        copied["page"]["clipboard"],
        json!({"token":op(1),"count":3})
    );
    assert_eq!(caret(&copied["page"])["onset"], "2");

    let mut insert = bars(&end, 2, "insertBefore", 256, 256);
    insert["page"] = at(&end, 256, "2");
    let page = done(wire.call(insert))["page"].clone();
    assert_eq!(page["score"]["measureCount"], 257);
    assert_eq!(caret(&page)["number"], 256);
    assert_eq!(endpoint(&page, 257)["measure"], far_endpoint["measure"]);
    assert_eq!(ids(&page, 257), far_ids);
    let page = done(wire.call(bars(&page, 3, "delete", 256, 256)))["page"].clone();
    assert_eq!(page["score"]["measureCount"], 256);
    assert_eq!(caret(&page)["number"], 256);
    assert_eq!(endpoint(&page, 256), far_endpoint);
    assert_eq!(ids(&page, 256), far_ids);

    let mismatch = wire.call(paste(&page, 4, "paste", 255, 256, 1, false));
    assert_eq!(
        mismatch["ok"]["reply"]["refusal"]["message"],
        "Select the same number of bars as the clipboard or use Paste before."
    );
    let page = refused(mismatch, "barCountMismatch");
    assert_eq!(page["clipboard"]["count"], 3);
    let page = done(wire.call(paste(&page, 5, "paste", 256, 256, 1, false)))["page"].clone();
    assert_eq!(page["score"]["measureCount"], 259);
    assert_eq!(caret(&page)["number"], 256);
    let tail = wire.read(&page, window(244, 16));
    assert_eq!(endpoint(&tail, 259)["measure"], far_endpoint["measure"]);
    assert_eq!(ids(&tail, 259), far_ids);
    let inserted =
        done(wire.call(paste(&page, 6, "pasteInsert", 256, 256, 1, false)))["page"].clone();
    assert_eq!(inserted["score"]["measureCount"], 262);
    assert_eq!(caret(&inserted)["number"], 256);
    let tail = wire.read(&inserted, window(247, 16));
    assert_eq!(endpoint(&tail, 262)["measure"], far_endpoint["measure"]);
    assert_eq!(ids(&tail, 262), far_ids);
}

#[test]
fn deletion_reestablishes_staff_context_and_is_undoable_in_managed_scores() {
    let library = Library::new();
    let mut wire = Wire::start(Some(&library.0), FIRST);
    let guitar = wire.open("guitar");
    let old_first = endpoint(&guitar, 1)["measure"].clone();
    let old_second = endpoint(&guitar, 2)["measure"].clone();
    let inserted = done(wire.call(bars(&guitar, 1, "insertBefore", 1, 1)))["page"].clone();
    assert_eq!(endpoint(&inserted, 2)["measure"], old_first);
    assert_eq!(bar_view(&inserted, 0, 2)["clef"], "trebleOctaveDown");
    assert_eq!(bar_view(&inserted, 0, 2)["writtenKey"], 1);
    let deleted = done(wire.call(bars(&inserted, 2, "delete", 1, 2)))["page"].clone();
    assert_eq!(endpoint(&deleted, 1)["measure"], old_second);
    assert_eq!(bar_view(&deleted, 0, 1)["clef"], "trebleOctaveDown");
    assert_eq!(bar_view(&deleted, 0, 1)["writtenKey"], 1);

    let piano = wire.open("piano");
    ok(wire.project(&piano, json!({"action":"save","operation":op(1)})));
    let mut page = done(wire.call(bars(&piano, 2, "delete", 1, 1)))["page"].clone();
    assert_eq!(
        endpoint(&page, 1)["measure"],
        endpoint(&piano, 2)["measure"]
    );
    assert_eq!(bar_view(&page, 0, 1)["clef"], "treble");
    assert_eq!(bar_view(&page, 1, 1)["clef"], "bass");
    assert_eq!(bar_view(&page, 0, 1)["writtenKey"], 2);
    assert_eq!(bar_view(&page, 1, 1)["writtenKey"], 2);
    assert_eq!(
        bar_view(&page, 0, 1)["voices"],
        bar_view(&piano, 0, 2)["voices"]
    );
    assert_eq!(
        bar_view(&page, 1, 1)["voices"],
        bar_view(&piano, 1, 2)["voices"]
    );
    page = done(wire.call(submit(&page, 3, json!({"do":"undo"}), window(1, 16))))["page"].clone();
    assert_eq!(page["score"]["parts"], piano["score"]["parts"]);
    assert_eq!(page["project"]["dirty"], false);
}

#[test]
fn bounded_refusals_do_not_replace_clipboard_or_admit_unissued_authority() {
    let library = Library::new();
    let mut wire = Wire::start(Some(&library.0), FIRST);
    let old = wire.open("longGuitar");
    let page = done(wire.call(bars(&old, 1, "copy", 1, 1)))["page"].clone();
    let far = wire.read(&page, window(49, 16));
    let mut dense = bars(&page, 2, "copy", 1, 1);
    dense["intent"]["action"]["to"] = endpoint(&far, 64);
    let unchanged = refused(wire.call(dense), "barEditLimit");
    assert_eq!(unchanged["clipboard"], page["clipboard"]);
    assert_eq!(unchanged["score"], page["score"]);
    let mut reversed = bars(&page, 2, "copy", 4, 3);
    assert_eq!(
        refused(wire.call(reversed.clone()), "invalidBarSelection")["clipboard"],
        page["clipboard"]
    );
    reversed["intent"]["action"]["from"]["number"] = json!(2);
    assert_eq!(
        refused(wire.call(reversed), "invalidBarSelection")["clipboard"],
        page["clipboard"]
    );
    let mut injection = bars(&page, 2, "copy", 1, 1);
    injection["intent"]["action"]["notes"] = json!([]);
    assert_eq!(wire.call(injection)["error"]["reason"], "badCall");
    let mut forged = bars(&page, 2, "copy", 1, 1);
    forged["intent"]["action"]["to"]["measure"] = json!("0");
    assert_eq!(
        refused(wire.call(forged), "invalidBarSelection")["clipboard"],
        page["clipboard"]
    );
    let mut unknown = bars(&page, 2, "copy", 1, 1);
    unknown["intent"]["action"]["command"] = json!("export");
    assert_eq!(wire.call(unknown)["error"]["reason"], "badCall");

    let reserved = wire.project(&page, json!({"action":"save","operation":op(1)}));
    assert_eq!(reserved["error"]["reason"], "operationConflict");
    ok(wire.project(&page, json!({"action":"save","operation":op(2)})));
    refused(wire.call(bars(&page, 2, "copy", 1, 1)), "operationConflict");
    let reserved = wire.project(
        &page,
        json!({"action":"closeProject","operation":op(1),"discard":true}),
    );
    assert_eq!(reserved["error"]["reason"], "operationConflict");
    let scratch = ok(wire.project(
        &page,
        json!({"action":"closeProject","operation":op(3),"discard":false}),
    ))["page"]
        .clone();
    assert!(scratch.get("clipboard").is_none());
    assert_eq!(
        wire.call(bars(&page, 4, "copy", 1, 1))["error"]["reason"],
        "closedSession"
    );
    refused(
        wire.call(paste(&scratch, 4, "paste", 1, 1, 1, false)),
        "clipboardUnavailable",
    );
}

#[test]
fn deletion_keeps_voice_and_staff_dynamics_and_explicit_successor_marks() {
    use librecompose_desktop_session::import::parse_xml_or_mxl;
    use librecompose_project_core::{Dynamic, LocalOffset, OperationId};
    use librecompose_project_io::{SaveStart, Writer};

    let library = Library::new();
    let mut wire = Wire::start(Some(&library.0), FIRST);
    let original = std::str::from_utf8(XML).unwrap();
    let note_start = original.find("<note>").unwrap();
    let note_end = original.find("</note>").unwrap() + "</note>".len();
    let note = &original[note_start..note_end];
    let rest = "<note><rest/><duration>1</duration><voice>1</voice><type>quarter</type></note>";
    let second = format!(
        "<measure number=\"2\"><attributes><key><fifths>2</fifths></key>
        <clef><sign>G</sign><line>2</line></clef></attributes>{note}
        <direction><direction-type><dynamics><mf/></dynamics></direction-type><voice>1</voice></direction>
        {note}{rest}{rest}</measure>"
    );
    let with_marks = original.replace(
        "</attributes>",
        "</attributes><direction><direction-type><dynamics><p/></dynamics></direction-type></direction>
        <direction><direction-type><dynamics><ff/></dynamics></direction-type><voice>1</voice></direction>",
    ).replace("</part>", &format!("{second}</part>"));
    // The local codec represents these marks. XML review currently denies
    // opening them in the desktop, so seed the trusted test library directly.
    let prepared = parse_xml_or_mxl("dynamics.musicxml", with_marks.as_bytes()).prepare();
    assert!(!prepared.report.editable);
    let slot = library.0.join("1");
    DirBuilder::new().mode(0o700).create(&slot).unwrap();
    let mut writer = Writer::create(&slot, prepared.project.unwrap(), &[]).unwrap();
    let save = writer.save_request(OperationId::new(1).unwrap()).unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&save).unwrap() else {
        panic!("initial score save");
    };
    writer.finish_save_and_close(&ticket).unwrap();
    drop(writer);
    let scratch = wire.open("guitar");
    let page = ok(wire.project(&scratch, json!({"action":"open","id":"1"})))["page"].clone();
    let before = wire.preview(&page);
    assert_eq!(before["holds"][1]["velocity"], 112);
    assert_eq!(before["holds"][2]["velocity"], 80);
    let page = done(wire.call(bars(&page, 2, "delete", 1, 1)))["page"].clone();
    assert_eq!(bar_view(&page, 0, 1)["writtenKey"], 2);
    assert_eq!(bar_view(&page, 0, 1)["clef"], "treble");
    let after = wire.preview(&page);
    assert_eq!(after["holds"].as_array().unwrap().len(), 2);
    assert_eq!(after["holds"][0]["velocity"], 112);
    assert_eq!(after["holds"][1]["velocity"], 80);
    ok(wire.project(&page, json!({"action":"save","operation":op(3)})));
    drop(wire);
    let writer = Writer::open(slot).unwrap();
    let score = writer.current().unwrap().score().unwrap();
    let dynamics = score.parts()[0].staves()[0].dynamics();
    assert_eq!(dynamics.len(), 3);
    assert_eq!(dynamics[0].position().offset(), LocalOffset::ZERO);
    assert_eq!(dynamics[0].voice_scope(), None);
    assert_eq!(dynamics[0].dynamic(), Dynamic::P);
    assert_eq!(dynamics[1].position().offset(), LocalOffset::ZERO);
    assert_eq!(dynamics[1].voice_scope().unwrap().get(), 1);
    assert_eq!(dynamics[1].dynamic(), Dynamic::Ff);
    assert_eq!(dynamics[2].position().offset().value().to_string(), "1");
    assert_eq!(dynamics[2].dynamic(), Dynamic::Mf);
}

#[test]
fn matching_meter_is_required_for_replacement_but_copies_can_insert_their_meter() {
    let original = std::str::from_utf8(XML).unwrap();
    let second = "<measure number=\"2\"><attributes><time><beats>3</beats><beat-type>4</beat-type></time></attributes>
        <note><rest/><duration>1</duration><voice>1</voice><type>quarter</type></note>
        <note><rest/><duration>1</duration><voice>1</voice><type>quarter</type></note>
        <note><rest/><duration>1</duration><voice>1</voice><type>quarter</type></note></measure>";
    let source = original.replace("</part>", &format!("{second}</part>"));
    let mut wire = Wire::start(None, FIRST);
    let page = wire.import("mixed-meters.musicxml", source.as_bytes());
    let copied = done(wire.call(bars(&page, 1, "copy", 1, 1)))["page"].clone();
    let mismatch = wire.call(paste(&copied, 2, "paste", 2, 2, 1, false));
    assert_eq!(
        mismatch["ok"]["reply"]["refusal"]["message"],
        "Choose destination bars with matching time signatures or use Paste before."
    );
    let unchanged = refused(mismatch, "barMeterMismatch");
    assert_eq!(unchanged["score"], copied["score"]);
    assert_eq!(unchanged["clipboard"], copied["clipboard"]);
    let inserted =
        done(wire.call(paste(&copied, 2, "pasteInsert", 2, 2, 1, false)))["page"].clone();
    assert_eq!(
        inserted["score"]["measures"][1]["meter"],
        json!({"beats":4,"unit":4})
    );
    assert_eq!(
        inserted["score"]["measures"][2]["meter"],
        json!({"beats":3,"unit":4})
    );
    assert_eq!(
        endpoint(&inserted, 3)["measure"],
        endpoint(&page, 2)["measure"]
    );
    assert_guitar(&inserted, 2, 0);
    let cleared = done(wire.call(bars(&inserted, 3, "clear", 2, 2)))["page"].clone();
    assert_eq!(endpoint(&cleared, 2), endpoint(&inserted, 2));
    assert!(
        cells(&cleared, 2)
            .iter()
            .all(|cell| cell["kind"] == "space")
    );
    assert_eq!(cleared["clipboard"], inserted["clipboard"]);
    let restored =
        done(wire.call(submit(&cleared, 4, json!({"do":"undo"}), window(1, 16))))["page"].clone();
    assert_eq!(ids(&restored, 2), ids(&inserted, 2));
}
