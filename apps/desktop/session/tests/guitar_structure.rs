use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use librecompose_desktop_session::{Host, SubmitCall};
use serde_json::{Value as Json, json};

fn page_request() -> Json {
    json!({"first":1,"count":4,"step":{"base":"quarter","dots":0},"voice":1})
}

fn open(host: &mut Host, score: &str) -> Json {
    let line = json!({"call":"open","score":score,"page":page_request()}).to_string();
    ok(&answer(host, &line))
}

fn answer(host: &mut Host, line: &str) -> Json {
    serde_json::from_str(&host.answer(line)).unwrap()
}

fn ok(answer: &Json) -> Json {
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn submit(page: &Json, operation: u128, action: Json) -> Json {
    let mut request = page_request();
    request["staff"] = page["staff"].clone();
    request["voice"] = page["voice"].clone();
    json!({
        "page":request,
        "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":format!("{operation:032x}"),"action":action}
    })
}

fn wire(call: &Json) -> String {
    format!(r#"{{"call":"submit",{}"#, &call.to_string()[1..])
}

fn done(host: &mut Host, call: &Json) -> Json {
    let result = ok(&answer(host, &wire(call)));
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result
}

fn assert_live(page: &Json) {
    assert!(
        page["stops"]
            .get(page["caret"].as_u64().unwrap() as usize)
            .is_some()
    );
    assert!(
        page["score"]["parts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|part| {
                part["staves"][0]["staff"] == page["staff"]
                    && part["staves"][0]["bars"][0]["voices"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|voice| voice["voice"] == page["voice"])
            })
    );
}

#[test]
fn exact_replay_recovers_deleted_staff_and_the_original_missing_voice() {
    let mut host = Host::default();
    let first = open(&mut host, "guitar");
    let first_part = &first["score"]["parts"][0]["part"];
    let add = submit(
        &first,
        1,
        json!({"do":"addGuitar","part":first_part,"preset":"electricGuitar9"}),
    );
    let added = done(&mut host, &add);
    let second = &added["page"];
    let second_part = &second["score"]["parts"][1];
    assert_eq!(
        second_part["instrument"]["strings"]
            .as_array()
            .unwrap()
            .len(),
        9
    );
    assert_eq!(second["staff"], second_part["staves"][0]["staff"]);
    assert_eq!(done(&mut host, &add), added);

    let create = submit(
        second,
        2,
        json!({"do":"addVoice","staff":second["staff"],"voice":4}),
    );
    let created = done(&mut host, &create);
    assert_eq!(created["page"]["voice"], 4);
    let first_bar = json!({"number":1,"measure":second["score"]["measures"][0]["measure"]});
    let copy = submit(
        &created["page"],
        6,
        json!({
            "do":"bars","command":"copy","from":first_bar,"to":first_bar
        }),
    );
    let copied = done(&mut host, &copy);
    let undo = submit(&created["page"], 3, json!({"do":"undo"}));
    let undone = done(&mut host, &undo);
    assert_eq!(undone["page"]["voice"], 1);
    assert_eq!(done(&mut host, &undo), undone);
    let copied_again = done(&mut host, &copy);
    assert_eq!(copied_again["reply"], copied["reply"]);
    assert_eq!(copied_again["page"], undone["page"]);
    for voice in [0, 2, 3] {
        let mut forged = undo.clone();
        forged["page"]["voice"] = json!(voice);
        assert_eq!(
            answer(&mut host, &wire(&forged))["error"]["reason"],
            "unknownVoice"
        );
    }
    let mut fresh = undo.clone();
    fresh["intent"]["operation"] = json!(format!("{:032x}", 4));
    assert_eq!(
        answer(&mut host, &wire(&fresh))["error"]["reason"],
        "unknownVoice"
    );
    assert_eq!(done(&mut host, &create)["reply"], created["reply"]);
    let moved = done(
        &mut host,
        &submit(
            &undone["page"],
            4,
            json!({"do":"movePart","part":second_part["part"],"direction":"up"}),
        ),
    );
    assert_eq!(
        moved["page"]["score"]["parts"][0]["part"],
        second_part["part"]
    );
    let delete = submit(
        &moved["page"],
        5,
        json!({"do":"deletePart","part":second_part["part"],"confirmed":true}),
    );
    let deleted = done(&mut host, &delete);
    assert_eq!(deleted["page"]["staff"], first["staff"]);
    assert_eq!(done(&mut host, &delete), deleted);
    let late = done(&mut host, &add);
    assert_eq!(late["reply"], added["reply"]);
    assert_eq!(late["page"], deleted["page"]);
    assert_live(&late["page"]);
}

#[test]
fn strict_structure_actions_and_ordinary_bar_control() {
    let mut host = Host::default();
    let page = open(&mut host, "guitarDuo");
    let part = &page["score"]["parts"][0]["part"];
    let mut invalid_lines = Vec::new();
    for invalid in [
        json!(["addGuitar", part, "guitar"]),
        json!({"do":"addGuitar","part":part}),
        json!({"do":"addGuitar","part":part,"preset":null}),
        json!({"do":"addGuitar","part":part,"preset":1}),
        json!({"do":"addGuitar","part":part,"preset":"piano"}),
        json!({"do":"addGuitar","part":part,"preset":"guitar","extra":false}),
        json!({"do":"movePart","part":part}),
        json!({"do":"movePart","part":part,"direction":"append"}),
        json!({"do":"movePart","part":part,"direction":["down"]}),
        json!({"do":"deletePart","part":part}),
        json!({"do":"deletePart","part":part,"confirmed":null}),
        json!({"do":"addVoice","staff":page["staff"],"voice":"4"}),
        json!({"do":"addVoice","staff":page["staff"],"voice":4.5}),
        json!({"do":"edit","edits":[["setCapo",part,2,"frets",[]]]}),
        json!({"do":"edit","edits":[{"do":"setCapo","part":part,"capo":2,"preserve":"frets"}]}),
        json!({"do":"edit","edits":[{"do":"setCapo","part":part,"capo":2,"preserve":0,"choices":[]}]}),
        json!({"do":"edit","edits":[{"do":"setCapo","part":part,"capo":2,"preserve":"frets","choices":[["note",1]]}]}),
        json!({"do":"edit","edits":[{"do":"setCapo","part":part,"capo":2,"preserve":"frets","choices":[{"note":"note","string":1,"extra":false}]}]}),
    ] {
        let call = submit(&page, 1, invalid);
        assert!(
            serde_json::from_value::<SubmitCall>(call.clone()).is_err(),
            "{call}"
        );
        let line = wire(&call);
        assert_eq!(
            answer(&mut host, &line)["error"]["reason"],
            "badCall",
            "{call}"
        );
        invalid_lines.push(line);
    }
    let call = submit(
        &page,
        1,
        json!({"do":"addGuitar","part":part,"preset":"guitar"}),
    );
    let raw = call.to_string().replace(
        r#""preset":"guitar""#,
        r#""preset":"guitar","preset":"electricGuitar8""#,
    );
    assert!(serde_json::from_str::<SubmitCall>(&raw).is_err());
    let line = format!(r#"{{"call":"submit",{}"#, &raw[1..]);
    assert_eq!(answer(&mut host, &line)["error"]["reason"], "badCall");
    invalid_lines.push(line);
    assert_stdio_refuses(&invalid_lines);

    let first = json!({"number":1,"measure":page["score"]["measures"][0]["measure"]});
    let copied = done(
        &mut host,
        &submit(
            &page,
            1,
            json!({
                "do":"bars","command":"copy","from":first,"to":first
            }),
        ),
    );
    assert_eq!(copied["page"]["score"], page["score"]);
    assert!(copied["page"]["clipboard"]["token"].is_string());
    let typed = serde_json::from_value::<SubmitCall>(call).unwrap();
    let mut other = Host::default();
    open(&mut other, "guitarDuo");
    assert!(other.submit(typed).is_ok());
}

fn assert_stdio_refuses(lines: &[String]) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_session-stdio"))
        .args([
            "--preview-namespace",
            "87654321-89ab-4def-8123-456789abcdae",
        ])
        .env_remove("TOO_LOUD_PREVIEW_LIBRARY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    for line in lines {
        writeln!(input, "{line}").unwrap();
        let mut reply = String::new();
        assert_ne!(output.read_line(&mut reply).unwrap(), 0, "{line}");
        let reply: Json = serde_json::from_str(&reply).unwrap();
        assert_eq!(reply["error"]["reason"], "badCall", "{line} -> {reply}");
    }
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[test]
fn structural_refusals_leave_history_and_the_correction_id_available() {
    let mut host = Host::default();
    let piano = open(&mut host, "piano");
    let guitar = open(&mut host, "guitar");
    let part = guitar["score"]["parts"][0]["part"].clone();
    let piano_part = &piano["score"]["parts"][0]["part"];
    let failures = [
        (
            json!({"do":"deletePart","part":part,"confirmed":false}),
            "deletePartConfirmationRequired",
        ),
        (
            json!({"do":"deletePart","part":part,"confirmed":true}),
            "lastGuitarPart",
        ),
        (
            json!({"do":"movePart","part":part,"direction":"up"}),
            "partOrderBoundary",
        ),
        (
            json!({"do":"movePart","part":part,"direction":"down"}),
            "partOrderBoundary",
        ),
        (
            json!({"do":"addVoice","staff":guitar["staff"],"voice":5}),
            "invalidVoiceSlot",
        ),
        (
            json!({"do":"addGuitar","part":piano_part,"preset":"guitar"}),
            "invalidStructureTarget",
        ),
    ];
    for (action, reason) in failures {
        let reply = ok(&answer(&mut host, &wire(&submit(&guitar, 1, action))));
        assert_eq!(reply["reply"]["refusal"]["reason"], reason);
        assert_eq!(reply["page"], guitar);
    }

    let create = submit(
        &guitar,
        1,
        json!({"do":"addVoice","staff":guitar["staff"],"voice":4}),
    );
    let created = done(&mut host, &create);
    let mut page = created["page"].clone();
    assert_eq!(page["voice"], 4);
    let duplicate = submit(
        &page,
        2,
        json!({"do":"addVoice","staff":page["staff"],"voice":4}),
    );
    let reply = ok(&answer(&mut host, &wire(&duplicate)));
    assert_eq!(reply["reply"]["refusal"]["reason"], "voiceSlotOccupied");
    assert_eq!(reply["page"], page);
    for operation in 2..=8 {
        let part = page["score"]["parts"].as_array().unwrap().last().unwrap()["part"].clone();
        page = done(
            &mut host,
            &submit(
                &page,
                operation,
                json!({"do":"addGuitar","part":part,"preset":"guitar"}),
            ),
        )["page"]
            .clone();
    }
    let parts = page["score"]["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 8);
    let add = submit(
        &page,
        9,
        json!({"do":"addGuitar","part":parts[7]["part"],"preset":"guitar"}),
    );
    let reply = ok(&answer(&mut host, &wire(&add)));
    assert_eq!(reply["reply"]["refusal"]["reason"], "guitarPartLimit");
    assert_eq!(reply["page"], page);
}

#[test]
fn retry_follows_a_current_restored_region_and_repairs_a_later_missing_source() {
    fn read_voice(host: &mut Host, page: &Json, staff: &Json, voice: u8) -> Json {
        let mut request = page_request();
        request["staff"] = staff.clone();
        request["voice"] = json!(voice);
        let line = json!({"call":"read","session":page["score"]["session"],"page":request});
        ok(&answer(host, &line.to_string()))
    }

    let mut host = Host::default();
    let duo = open(&mut host, "guitarDuo");
    let left = &duo["staff"];
    let right = &duo["score"]["parts"][1]["staves"][0]["staff"];
    let right_part = &duo["score"]["parts"][1]["part"];
    let add_voice = submit(&duo, 1, json!({"do":"addVoice","staff":left,"voice":4}));
    let added = done(&mut host, &add_voice);
    assert_eq!(added["page"]["voice"], 4);

    let active = read_voice(&mut host, &added["page"], right, 1);
    let delete = submit(
        &active,
        2,
        json!({"do":"deletePart","part":right_part,"confirmed":true}),
    );
    let deleted = done(&mut host, &delete);
    let active = read_voice(&mut host, &deleted["page"], left, 4);
    let restore = submit(&active, 3, json!({"do":"undo"}));
    let restored = done(&mut host, &restore);
    assert_eq!(restored["page"]["staff"], *right);
    assert_eq!(restored["page"]["voice"], 1);
    let immediate = done(&mut host, &restore);
    assert_eq!(immediate["page"]["staff"], *right);
    assert_eq!(immediate, restored);

    let active = read_voice(&mut host, &restored["page"], left, 4);
    let undo_voice = submit(&active, 4, json!({"do":"undo"}));
    let undone = done(&mut host, &undo_voice);
    assert_eq!(undone["page"]["staff"], *left);
    assert_eq!(undone["page"]["voice"], 1);
    assert_eq!(done(&mut host, &undo_voice), undone);
    let replayed = done(&mut host, &restore);
    assert_eq!(replayed["reply"], restored["reply"]);
    assert_eq!(replayed["page"], undone["page"]);
    assert_eq!(replayed["page"]["score"]["parts"][1]["part"], *right_part);
    assert_live(&replayed["page"]);
}
