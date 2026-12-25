use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

use serde_json::{Value, json};

#[test]
fn blank_guitar_reports_120_through_the_session_process() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_session-stdio"))
        .env_remove("TOO_LOUD_PREVIEW_LIBRARY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let page_request = json!({
        "first": 1, "count": 8, "voice": 1,
        "step": {"base": "quarter", "dots": 0, "tuplet": null}
    });
    let mut send = |call: Value| {
        writeln!(input, "{call}").unwrap();
        input.flush().unwrap();
        let mut line = String::new();
        assert_ne!(output.read_line(&mut line).unwrap(), 0);
        let answer: Value = serde_json::from_str(&line).unwrap();
        answer
            .get("ok")
            .unwrap_or_else(|| panic!("{answer}"))
            .clone()
    };
    let opened = send(json!({"call": "open", "score": "guitar", "page": page_request}));
    let read = send(json!({
        "call": "read", "session": opened["score"]["session"], "page": page_request
    }));
    drop(input);
    assert!(child.wait().unwrap().success());

    assert_eq!(opened["constantQuarterTempo"], "120");
    assert_eq!(opened["lastOperation"], Value::Null);
    assert_eq!(opened["canUndo"], false);
    assert_eq!(opened["canRedo"], false);
    assert_eq!(opened, read);
}
