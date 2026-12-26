use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

use serde_json::{Value as Json, json};

struct Wire {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Wire {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_session-stdio"))
            .env_remove("TOO_LOUD_PREVIEW_LIBRARY")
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
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{call}").unwrap();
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
}

impl Drop for Wire {
    fn drop(&mut self) {
        drop(self.input.take());
        let status = self.child.wait().unwrap();
        if !std::thread::panicking() {
            assert!(status.success());
        }
    }
}

fn window(first: usize, count: usize) -> Json {
    json!({"first":first, "count":count, "voice":1, "step":{"base":"quarter","dots":0}})
}

fn overview(page: &Json, first: usize, count: usize) -> Json {
    json!({
        "call":"overview", "session":page["score"]["session"],
        "revision":page["score"]["revision"], "first":first, "count":count
    })
}

fn ok(answer: Json) -> Json {
    answer
        .get("ok")
        .unwrap_or_else(|| panic!("{answer}"))
        .clone()
}

#[test]
fn overview_reports_the_last_written_bar_without_changing_the_open_score() {
    let mut wire = Wire::start();
    let opened = wire.open("longGuitar");
    let request = overview(&opened, 1, 256);
    let summary = ok(wire.call(request.clone()));
    assert_eq!(summary["session"], opened["score"]["session"]);
    assert_eq!(summary["revision"], opened["score"]["revision"]);
    assert_eq!(summary["measureCount"], 256);
    let measures = summary["measures"].as_array().unwrap();
    assert_eq!(measures.len(), 256);
    assert_eq!(measures[255]["number"], 256);
    assert_eq!(summary["parts"][0]["bars"].as_array().unwrap().len(), 256);
    assert_eq!(
        summary["parts"][0]["bars"][255],
        json!({"pitches":4,"percussion":0,"rests":0})
    );

    let end = wire.read(&opened, window(241, 16));
    let end_measure = &end["score"]["measures"][15];
    assert_eq!(measures[255]["measure"], end_measure["measure"]);
    assert_eq!(
        summary["parts"][0]["part"],
        end["score"]["parts"][0]["part"]
    );

    let mut stale = request;
    stale["revision"] = json!("99");
    assert_eq!(wire.call(stale)["error"]["reason"], "staleRevision");
    assert_eq!(
        wire.call(overview(&opened, 257, 1))["error"]["reason"],
        "overviewRange"
    );
    assert_eq!(wire.read(&opened, window(1, 16)), opened);
}

fn submit(wire: &mut Wire, page: &Json, operation: u128, action: Json, window: Json) -> Json {
    let answer = ok(wire.call(json!({
        "call":"submit", "page":window,
        "intent":{
            "session":page["score"]["session"], "expected":page["score"]["revision"],
            "operation":format!("{operation:032x}"), "action":action
        }
    })));
    assert_eq!(answer["reply"]["result"], "done", "{answer}");
    answer["page"].clone()
}

#[test]
fn overview_uses_live_names_through_delete_undo_and_redo() {
    let mut wire = Wire::start();
    let opened = wire.open("longGuitar");
    let original_request = overview(&opened, 255, 256);
    let original = ok(wire.call(original_request.clone()));
    let removed = &original["measures"][0];
    let last = &original["measures"][1];
    assert_eq!(removed["number"], 255);
    assert_eq!(last["number"], 256);
    assert_eq!(original["measures"].as_array().unwrap().len(), 2);

    let mut named = window(241, 16);
    named["caret"] = json!({"measure":removed["measure"],"onset":"0"});
    let read = json!({"call":"read","session":opened["score"]["session"],"page":named});
    assert_eq!(wire.call(read.clone())["error"]["reason"], "unknownName");
    let end = wire.read(&opened, window(241, 16));
    assert_eq!(end["score"]["measures"][14]["measure"], removed["measure"]);
    assert_eq!(end["score"]["measures"][15]["measure"], last["measure"]);
    let named_page = ok(wire.call(read));
    assert_eq!(
        named_page["stops"][named_page["caret"].as_u64().unwrap() as usize]["number"],
        255
    );

    let deleted = submit(
        &mut wire,
        &named_page,
        1,
        json!({"do":"bars","command":"delete","from":removed,"to":removed}),
        named,
    );
    assert_eq!(
        wire.call(original_request)["error"]["reason"],
        "staleRevision"
    );
    assert_eq!(deleted["canUndo"], true);
    assert_eq!(deleted["canRedo"], false);
    let shorter = ok(wire.call(overview(&deleted, 255, 16)));
    assert_eq!(shorter["measureCount"], 255);
    assert_eq!(
        shorter["measures"],
        json!([{"number":255,"measure":last["measure"]}])
    );
    assert_eq!(shorter["parts"][0]["bars"], json!([activity(4, 0, 0)]));

    let undone = submit(
        &mut wire,
        &deleted,
        2,
        json!({"do":"undo"}),
        window(241, 16),
    );
    assert_eq!(undone["canUndo"], false);
    assert_eq!(undone["canRedo"], true);
    let restored = ok(wire.call(overview(&undone, 255, 2)));
    assert_eq!(restored["measures"], original["measures"]);
    assert_eq!(restored["parts"], original["parts"]);

    let redone = submit(&mut wire, &undone, 3, json!({"do":"redo"}), window(241, 16));
    assert_eq!(redone["canUndo"], true);
    assert_eq!(redone["canRedo"], false);
    let shortened_again = ok(wire.call(overview(&redone, 255, 2)));
    assert_eq!(shortened_again["measures"], shorter["measures"]);
    assert_eq!(shortened_again["parts"], shorter["parts"]);
}

fn activity(pitches: usize, percussion: usize, rests: usize) -> Json {
    json!({"pitches":pitches,"percussion":percussion,"rests":rests})
}

#[test]
fn overview_counts_tones_and_rests_without_note_bodies() {
    let mut wire = Wire::start();
    let long = wire.open("longGuitar");
    let guitar = ok(wire.call(overview(&long, 1, 4)));
    assert_eq!(
        guitar["parts"][0]["bars"],
        json!([
            activity(6, 0, 1),
            activity(5, 0, 0),
            activity(6, 0, 0),
            activity(4, 0, 0)
        ])
    );
    let duo = wire.open("guitarDuo");
    let first_tone = &duo["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"]
        [0]["note"];
    let dead = submit(
        &mut wire,
        &duo,
        1,
        json!({
            "do":"edit","edits":[
                {"do":"setArticulation","note":first_tone,"articulation":"dead","enabled":true}
            ]
        }),
        window(1, 16),
    );
    let pair = ok(wire.call(overview(&dead, 1, 2)));
    assert_eq!(
        pair["parts"],
        json!([
            {"part":duo["score"]["parts"][0]["part"],"bars":[activity(1, 0, 0), activity(0, 0, 0)]},
            {"part":duo["score"]["parts"][1]["part"],"bars":[activity(2, 0, 0), activity(0, 0, 0)]}
        ])
    );

    let piano = wire.open("piano");
    let keys = ok(wire.call(overview(&piano, 1, 3)));
    assert_eq!(
        keys,
        json!({
            "session":piano["score"]["session"],"revision":piano["score"]["revision"],"measureCount":4,
            "measures":(0..3).map(|offset| json!({
                "number":offset + 1,"measure":piano["score"]["measures"][offset]["measure"]
            })).collect::<Vec<_>>(),
            "parts":[{
                "part":piano["score"]["parts"][0]["part"],
                "bars":[activity(5, 0, 0), activity(4, 0, 0), activity(0, 0, 0)]
            }]
        })
    );

    let drums = wire.open("percussion");
    let kit = ok(wire.call(overview(&drums, 1, 2)));
    assert_eq!(
        kit["parts"][0]["bars"],
        json!([activity(0, 13, 0), activity(0, 0, 0)])
    );
}

#[test]
fn overview_refuses_invalid_arguments_and_closed_sessions() {
    let mut wire = Wire::start();
    let page = wire.open("guitar");
    let request = overview(&page, 1, 1);
    for (field, value) in [
        ("first", json!(-1)),
        ("first", json!(1.5)),
        ("first", json!(1.0)),
        ("first", json!("1")),
        ("first", json!(null)),
        ("count", json!(-1)),
        ("count", json!(1.5)),
        ("count", json!("1")),
        ("count", json!(null)),
        ("revision", json!(0)),
        ("page", window(1, 1)),
    ] {
        let mut malformed = request.clone();
        malformed[field] = value;
        assert_eq!(
            wire.call(malformed.clone())["error"]["reason"],
            "badCall",
            "{malformed}"
        );
    }
    for (first, count) in [
        (0, 1),
        (9, 1),
        (1, 0),
        (1, 257),
        (usize::MAX, 1),
        (1, usize::MAX),
    ] {
        assert_eq!(
            wire.call(overview(&page, first, count))["error"]["reason"],
            "overviewRange",
            "{first}, {count}"
        );
    }
    let mut other = request.clone();
    other["session"] = json!("s99");
    assert_eq!(wire.call(other)["error"]["reason"], "closedSession");
    let mut bad_revision = request.clone();
    bad_revision["revision"] = json!("01");
    assert_eq!(wire.call(bad_revision)["error"]["reason"], "badRevision");
    assert_eq!(wire.read(&page, window(1, 16)), page);

    let current = wire.open("guitar");
    assert_eq!(page["score"]["revision"], current["score"]["revision"]);
    assert_eq!(wire.call(request)["error"]["reason"], "closedSession");
    assert_eq!(wire.read(&current, window(1, 16)), current);
}
