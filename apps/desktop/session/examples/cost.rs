//! Measures how long the session needs to show and to change a score.
//!
//! Run it with `cargo run --release --example cost`. Every number is for the
//! whole answer, with the JSON that crosses to the window.

use std::time::Instant;

use librecompose_desktop_session::Host;
use serde_json::{Value, json};

const SAMPLES: usize = 1_000;

fn main() {
    println!("{SAMPLES} samples each, in microseconds");
    println!(
        "{:32} {:>8} {:>8} {:>8} {:>8}",
        "", "min", "median", "p95", "max"
    );
    for (score, bar, name) in [
        ("guitar", 1, "8 bars"),
        ("longGuitar", 1, "bars 1 to 16 of 256"),
        ("longGuitar", 241, "bars 241 to 256 of 256"),
    ] {
        let mut host = Host::default();
        let window = |caret: Value| {
            json!({"first": bar, "count": 16, "staff": null, "voice": 1, "caret": caret,
                   "step": {"base": "quarter", "dots": 0, "tuplet": null}})
        };
        let page = window(json!({"number": bar, "onset": "first"}));
        let opened = call(
            &mut host,
            &json!({"call": "open", "score": score, "page": page}),
        );
        let session = &opened["score"]["session"];
        let read = json!({"call": "read", "session": session, "page": page});
        report(
            &format!("show {name}"),
            (0..SAMPLES).map(|_| time(&mut host, &read).0),
        );

        // One note on string 1 that changes its fret again and again.
        let place = &opened["stops"][opened["caret"].as_u64().unwrap_or(0) as usize];
        let stop = |fret: usize| json!({"string": 1, "fret": fret % 12});
        let enter = match &place["event"] {
            Value::Null => json!({"do": "insertFret", "stop": stop(0),
                "value": {"base": "quarter", "dots": 0, "tuplet": null},
                "at": {"staff": opened["staff"], "voice": 1, "measure": place["measure"], "onset": place["onset"]}}),
            event => json!({"do": "addFret", "event": event, "stop": stop(0)}),
        };
        let mut revision = opened["score"]["revision"].clone();
        let mut submit = |host: &mut Host, number: usize, edit: Value| {
            let intent = json!({"session": session, "expected": revision,
                "operation": format!("{:032x}", number + 1), "action": {"do": "edit", "edits": [edit]}});
            let (took, answer) = time(
                host,
                &json!({"call": "submit", "intent": intent, "page": page}),
            );
            assert_eq!(answer["reply"]["result"], "done", "{answer}");
            revision = answer["reply"]["revision"].clone();
            (took, answer)
        };
        let (_, entered) = submit(&mut host, 0, enter);
        let note = entered["reply"]["change"]["notes"][0].clone();
        report(
            &format!("change a fret in {name}"),
            (1..=SAMPLES).map(|number| {
                let edit = json!({"do": "changeFret", "note": note, "stop": stop(number)});
                submit(&mut host, number, edit).0
            }),
        );
    }
}

fn call(host: &mut Host, call: &Value) -> Value {
    let mut answer: Value =
        serde_json::from_str(&host.answer(&call.to_string())).expect("an answer is JSON");
    assert!(answer.get("error").is_none(), "{answer}");
    answer["ok"].take()
}

/// Returns the microseconds of one call and its answer.
fn time(host: &mut Host, call: &Value) -> (u128, Value) {
    let line = call.to_string();
    let start = Instant::now();
    let answer = host.answer(&line);
    let took = start.elapsed().as_micros();
    let mut answer: Value = serde_json::from_str(&answer).expect("an answer is JSON");
    (took, answer["ok"].take())
}

fn report(name: &str, samples: impl Iterator<Item = u128>) {
    let mut samples: Vec<u128> = samples.collect();
    samples.sort_unstable();
    let at = |share: f64| samples[((samples.len() - 1) as f64 * share) as usize];
    println!(
        "{name:32} {:>8} {:>8} {:>8} {:>8}",
        at(0.0),
        at(0.5),
        at(0.95),
        at(1.0)
    );
}
