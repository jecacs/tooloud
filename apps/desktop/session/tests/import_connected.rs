#![cfg(target_os = "linux")]

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::Host;
use librecompose_desktop_session::import::{CANDIDATE_LIMIT, Candidate};
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;

const SCORE: &str = "Content/score.gpif";
const CROSS: &[u8] = include_bytes!("../../../../tests/fixtures/import/transitions/cross-bar.gp");
const CHAIN: &[u8] = include_bytes!("../../../../tests/fixtures/import/transitions/mixed-chain.gp");
const UNISON: &[u8] =
    include_bytes!("../../../../tests/fixtures/import/transitions/sibling-vibrato.gp");
const SLIDE: &str = r#"<Property name="Slide"><Flags>1</Flags></Property>"#;
const HOPO_ORIGIN: &str = r#"<Property name="HopoOrigin"><Enable /></Property>"#;
const HOPO_DESTINATION: &str = r#"<Property name="HopoDestination"><Enable /></Property>"#;
const WIDE: &str = "<Vibrato>Wide</Vibrato>";

fn gpif(input: &[u8]) -> String {
    let mut xml = String::new();
    zip::ZipArchive::new(Cursor::new(input))
        .unwrap()
        .by_name(SCORE)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn archive(xml: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [("VERSION", b"7.0".as_slice()), (SCORE, xml.as_bytes())] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn replace(xml: &str, before: &str, after: &str) -> String {
    assert!(xml.contains(before), "missing fixture text {before}");
    xml.replacen(before, after, 1)
}

fn note_definition(xml: &str, id: u8, edit: impl FnOnce(&str) -> String) -> String {
    let tag = format!("<Note id=\"{id}\">");
    let (before, tail) = xml.split_once(&tag).unwrap();
    let (note, after) = tail.split_once("</Note>").unwrap();
    format!("{before}{tag}{}</Note>{after}", edit(note))
}

fn note_field(xml: &str, id: u8, field: &str) -> String {
    note_definition(xml, id, |note| format!("{note}{field}"))
}

fn note_property(xml: &str, id: u8, property: &str) -> String {
    note_definition(xml, id, |note| {
        replace(note, "</Properties>", &format!("{property}</Properties>"))
    })
}

fn wire(bytes: &[u8]) -> (usize, Value) {
    let mut child = Command::new("/usr/bin/prlimit")
        .args(["--as=1073741824", "--cpu=8", "--"])
        .arg(env!("CARGO_BIN_EXE_import-worker"))
        .arg("exercise.gp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let mut response = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .take(CANDIDATE_LIMIT as u64 + 1)
        .read_to_end(&mut response)
        .unwrap();
    if response.len() > CANDIDATE_LIMIT {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("worker produced more than {CANDIDATE_LIMIT} bytes");
    }
    assert!(child.wait().unwrap().success());
    (response.len(), serde_json::from_slice(&response).unwrap())
}

fn answer(host: &mut Host, request: &Value) -> Value {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn unwrap_ok(request: &Value, response: &Value) -> Value {
    assert!(response.get("ok").is_some(), "{request}: {response}");
    response["ok"].clone()
}

fn ok(host: &mut Host, request: Value) -> Value {
    unwrap_ok(&request, &answer(host, &request))
}

fn library_call(page: &Value, mut request: Value) -> Value {
    request["call"] = json!("project");
    request["session"] = page["score"]["session"].clone();
    request["revision"] = page["score"]["revision"].clone();
    request
}

fn operation(id: u32) -> String {
    format!("{id:032x}")
}

fn window() -> Value {
    json!({"first":1,"count":16,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open_request() -> Value {
    json!({"call":"open","score":"guitar","documentOperation":operation(1),"page":window()})
}

fn read(host: &mut Host, page: &Value) -> Value {
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":window()}),
    )
}

fn submit_request(page: &Value, id: u32, action: Value) -> Value {
    json!({"call":"submit","page":window(),"intent":{
        "session":page["score"]["session"],"expected":page["score"]["revision"],
        "operation":operation(id),"action":action
    }})
}

fn submit(host: &mut Host, page: &Value, id: u32, action: Value) -> Value {
    let reply = ok(host, submit_request(page, id, action));
    assert_eq!(reply["reply"]["result"], "done", "{reply}");
    reply["page"].clone()
}

fn edit(edits: Vec<Value>) -> Value {
    json!({"do":"edit","edits":edits})
}

fn start_request(page: &Value, name: &str, bytes: &[u8], generation: u32) -> Value {
    json!({
        "call":"importStart","session":page["score"]["session"],"revision":page["score"]["revision"],
        "name":name,"size":bytes.len(),"generation":generation.to_string()
    })
}

fn upload(
    host: &mut Host,
    page: &Value,
    name: &str,
    bytes: &[u8],
    generation: u32,
) -> (Value, Value) {
    let token = ok(host, start_request(page, name, bytes, generation))["token"].clone();
    const CHUNK: usize = 64 * 1024;
    for (index, chunk) in bytes.chunks(CHUNK).enumerate() {
        ok(
            host,
            json!({
                "call":"importChunk","token":token,"offset":index * CHUNK,"data":STANDARD.encode(chunk)
            }),
        );
    }
    ok(host, json!({"call":"importFinish","token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let result = ok(host, json!({"call":"importStatus","token":token}));
        match result["state"].as_str() {
            Some("review") => return (token, result["report"].clone()),
            Some("parsing") if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5));
            }
            _ => panic!("{name}: expected an import review, got {result}"),
        }
    }
}

fn acceptance(token: &Value, id: u32) -> Value {
    json!({"call":"importAccept","token":token,"operation":operation(id)})
}

fn refused(host: &mut Host, request: Value, reason: &str) {
    let response = answer(host, &request);
    assert_eq!(response["error"]["reason"], reason, "{request}: {response}");
}

fn tone(page: &Value, bar: usize, beat: usize, string: u8) -> &Value {
    page["score"]["parts"][0]["staves"][0]["bars"][bar - 1]["voices"][0]["cells"][beat - 1]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tone| tone["stop"]["string"] == string)
        .unwrap()
}

fn preview_request(page: &Value, rate: u32) -> Value {
    json!({"call":"preview","session":page["score"]["session"],"revision":page["score"]["revision"],"rate":rate})
}

fn holds(host: &mut Host, page: &Value, rate: u32) -> Value {
    ok(host, preview_request(page, rate))["holds"].clone()
}

fn diagnostics(report: &Value) -> Vec<(&str, Value)> {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| (issue["code"].as_str().unwrap(), issue["location"].clone()))
        .collect()
}

fn written_claims(report: &Value, transitions: bool, vibrato: bool) {
    let claims = report["capabilities"].as_array().unwrap();
    for (capability, expected) in [
        ("gpWrittenTransitions", transitions),
        ("gpWrittenVibrato", vibrato),
    ] {
        assert_eq!(
            claims.iter().filter(|cap| *cap == capability).count(),
            usize::from(expected)
        );
    }
}

fn review_notices(report: &Value) -> Vec<&str> {
    diagnostics(report)
        .into_iter()
        .map(|(code, _)| code)
        .filter(|code| {
            matches!(
                *code,
                "gpTransitionPreview" | "gpVibratoPreview" | "gpMidiProgram"
            )
        })
        .collect()
}

fn checked_review(report: &Value, combined: bool) {
    assert_eq!(report["editable"], true, "{report}");
    assert_eq!(report["source"]["format"], "gp7");
    assert_eq!(report["source"]["version"], "7.2");
    written_claims(report, true, combined);
    if combined {
        assert_eq!(
            review_notices(report),
            ["gpTransitionPreview", "gpVibratoPreview"]
        );
    } else {
        assert_eq!(review_notices(report), ["gpTransitionPreview"]);
    }
}

#[test]
fn the_mixed_chain_keeps_all_four_edges_and_exact_full_score_holds() {
    let mut host = Host::default();
    let launcher = ok(&mut host, open_request());
    let (token, report) = upload(&mut host, &launcher, "mixed-chain.gp", CHAIN, 1);
    checked_review(&report, false);
    let imported = ok(&mut host, acceptance(&token, 2))["page"].clone();
    let locations = [(1, 3, 7), (1, 4, 0), (2, 1, 3), (2, 2, 5), (2, 3, 7)];
    let notes: Vec<_> = locations
        .into_iter()
        .map(|(bar, beat, fret)| {
            let note = tone(&imported, bar, beat, 1);
            assert_eq!(note["stop"]["fret"], fret);
            note
        })
        .collect();
    assert_eq!(
        notes
            .iter()
            .map(|note| note["note"].as_str().unwrap())
            .collect::<BTreeSet<_>>()
            .len(),
        5
    );
    let kinds = ["pullOff", "shiftSlide", "legatoSlide", "hammerOn"];
    for (index, kind) in kinds.into_iter().enumerate() {
        assert_eq!(notes[index]["transitionTo"]["kind"], kind);
        assert_eq!(
            notes[index]["transitionTo"]["note"],
            notes[index + 1]["note"]
        );
    }
    assert!(notes[4]["transitionTo"].is_null());
    for (rate, quarter) in [(48_000, 24_000), (44_100, 22_050)] {
        let plan = holds(&mut host, &imported, rate);
        assert_eq!(plan.as_array().unwrap().len(), 5);
        for (index, key) in [71, 64, 67, 69, 71].into_iter().enumerate() {
            assert_eq!(plan[index]["start"], (index + 2) * quarter);
            assert_eq!(plan[index]["end"], (index + 3) * quarter);
            assert_eq!(plan[index]["key"], key);
            assert_eq!(plan[index]["velocity"], 80);
            assert_eq!(
                plan[index]["transition"],
                kinds
                    .get(index)
                    .map_or(Value::Null, |kind| { json!({"kind":kind,"to":index + 1}) })
            );
        }
        let mut practice = preview_request(&imported, rate);
        practice["practice"] = json!({"startBar":1,"throughBar":1,"percent":100});
        let selected = ok(&mut host, practice);
        // The loop window excludes the next bar; full-plan indices stay intact.
        assert_eq!(selected["holds"], plan);
        assert_eq!(selected["practice"]["throughBar"], 1);
        assert_eq!(selected["bars"][0]["end"], quarter * 4);
    }
    assert_eq!(read(&mut host, &launcher), launcher);
}

fn assert_unison(page: &Value, kind: &str, width: &str) {
    let origin = tone(page, 1, 4, 1);
    let sibling = tone(page, 1, 4, 2);
    let target = tone(page, 2, 1, 1);
    assert_eq!(origin["stop"], json!({"string":1,"fret":0}));
    assert_eq!(sibling["stop"], json!({"string":2,"fret":5}));
    assert_eq!(target["stop"], json!({"string":1,"fret":3}));
    assert_eq!(origin["midi"], 64);
    assert_eq!(sibling["midi"], origin["midi"]);
    assert_eq!(target["midi"], 67);
    assert_ne!(origin["note"], sibling["note"]);
    assert_eq!(
        origin["transitionTo"],
        json!({"note":target["note"],"kind":kind})
    );
    assert_eq!(sibling["vibrato"], width);
    assert!(sibling["transitionTo"].is_null());
    assert!(origin["vibrato"].is_null() && target["vibrato"].is_null());
}

fn assert_unison_holds(plan: &Value, quarter: u32, kind: &str, width: &str) {
    let holds = plan.as_array().unwrap();
    assert_eq!(holds.len(), 3);
    let origin = holds[..2]
        .iter()
        .find(|hold| hold.get("transition").is_some())
        .unwrap();
    let sibling = holds[..2]
        .iter()
        .find(|hold| hold.get("vibrato").is_some())
        .unwrap();
    for hold in [origin, sibling] {
        assert_eq!(hold["start"], quarter * 3);
        assert_eq!(hold["end"], quarter * 4);
        assert_eq!(hold["key"], 64);
    }
    assert_eq!(origin["transition"], json!({"kind":kind,"to":2}));
    assert_eq!(sibling["vibrato"], width);
    assert!(origin["vibrato"].is_null() && sibling["transition"].is_null());
    assert_eq!(holds[2]["key"], 67);
    assert_eq!(holds[2]["start"], quarter * 4);
    assert_eq!(holds[2]["end"], quarter * 5);
    assert!(holds[2]["vibrato"].is_null() && holds[2]["transition"].is_null());
}

struct Library(std::path::PathBuf);

impl Drop for Library {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn independent_edits_keep_the_unison_and_survive_version_comparison_and_a_new_process() {
    let dir = std::env::temp_dir().join(format!("too-loud-connected-{}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let library = Library(dir);
    let mut host = Host::preview("87654321-89ab-4def-8123-456789abed01".into())
        .unwrap()
        .with_preview_library(library.0.clone());
    let launcher = ok(&mut host, open_request());
    let (token, report) = upload(&mut host, &launcher, "sibling-vibrato.gp", UNISON, 1);
    checked_review(&report, true);
    assert_eq!(read(&mut host, &launcher), launcher);
    let approval = acceptance(&token, 2);
    let accepted = ok(&mut host, approval.clone());
    let original = &accepted["page"];
    assert_eq!(original["canUndo"], false);
    assert_unison(original, "shiftSlide", "wide");
    let original_plan = holds(&mut host, original, 48_000);
    assert_unison_holds(&original_plan, 24_000, "shiftSlide", "wide");
    let save = |host: &mut Host, page: &Value, id| {
        let response = ok(
            host,
            library_call(page, json!({"action":"save","operation":operation(id)})),
        );
        assert_eq!(response["kind"], "saved");
        response["version"].clone()
    };
    let first = save(&mut host, original, 3);
    let from = &tone(original, 1, 4, 1)["note"];
    let sibling = &tone(original, 1, 4, 2)["note"];
    let to = &tone(original, 2, 1, 1)["note"];
    let linked = submit(
        &mut host,
        original,
        4,
        edit(vec![
            json!({"do":"setTransition","from":from,"to":to,"kind":"legatoSlide"}),
        ]),
    );
    assert_unison(&linked, "legatoSlide", "wide");
    let changed = submit(
        &mut host,
        &linked,
        5,
        edit(vec![
            json!({"do":"setVibrato","note":sibling,"vibrato":"slight"}),
        ]),
    );
    assert_unison(&changed, "legatoSlide", "slight");
    for (bar, beat, string) in [(1, 4, 1), (1, 4, 2), (2, 1, 1)] {
        assert_eq!(
            tone(&changed, bar, beat, string)["note"],
            tone(original, bar, beat, string)["note"]
        );
    }
    let replay = ok(&mut host, approval);
    assert_eq!(replay["receipt"], accepted["receipt"]);
    assert_eq!(replay["page"], changed);
    refused(&mut host, acceptance(&token, 6), "importConflict");

    let undo_width = submit(&mut host, &changed, 7, json!({"do":"undo"}));
    assert_eq!(undo_width["score"]["parts"], linked["score"]["parts"]);
    let undo_link = submit(&mut host, &undo_width, 8, json!({"do":"undo"}));
    assert_eq!(undo_link["score"]["parts"], original["score"]["parts"]);
    assert_eq!(holds(&mut host, &undo_link, 48_000), original_plan);
    let redo_link = submit(&mut host, &undo_link, 9, json!({"do":"redo"}));
    assert_eq!(redo_link["score"]["parts"], linked["score"]["parts"]);
    let latest = submit(&mut host, &redo_link, 10, json!({"do":"redo"}));
    assert_eq!(latest["score"]["parts"], changed["score"]["parts"]);
    let latest_plan = holds(&mut host, &latest, 44_100);
    assert_unison_holds(&latest_plan, 22_050, "legatoSlide", "slight");
    let last = save(&mut host, &latest, 11);
    drop(host);

    let mut child = Command::new(env!("CARGO_BIN_EXE_session-stdio"))
        .args([
            "--preview-namespace",
            "87654321-89ab-4def-8123-456789abed02",
        ])
        .env("TOO_LOUD_PREVIEW_LIBRARY", &library.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |request: Value| {
        writeln!(input, "{request}").unwrap();
        let mut line = String::new();
        assert_ne!(output.read_line(&mut line).unwrap(), 0, "{request}");
        unwrap_ok(&request, &serde_json::from_str(&line).unwrap())
    };
    let launcher = ask(open_request());
    let fresh = ask(library_call(&launcher, json!({"action":"open","id":"1"})))["page"].clone();
    assert_eq!(fresh["canUndo"], false);
    assert_eq!(fresh["canRedo"], false);
    assert_unison(&fresh, "legatoSlide", "slight");
    for (bar, beat, string) in [(1, 4, 1), (1, 4, 2), (2, 1, 1)] {
        assert_ne!(
            tone(&fresh, bar, beat, string)["note"],
            tone(original, bar, beat, string)["note"]
        );
    }
    let fresh_plan = ask(preview_request(&fresh, 44_100))["holds"].clone();
    assert_unison_holds(&fresh_plan, 22_050, "legatoSlide", "slight");
    let mut renamed_plan = latest_plan;
    for hold in renamed_plan.as_array_mut().unwrap() {
        hold["part"] = fresh["score"]["parts"][0]["part"].clone();
    }
    assert_eq!(fresh_plan, renamed_plan);
    let diff = ask(library_call(
        &fresh,
        json!({"action":"compareVersions","head":last,"before":first,"after":last}),
    ));
    assert_eq!(diff["notes"]["changed"], 1, "{diff}");
    assert_eq!(diff["transitions"]["changed"], 1);
    for domain in ["notes", "transitions", "events"] {
        assert_eq!(diff[domain]["added"], 0);
        assert_eq!(diff[domain]["removed"], 0);
    }
    assert_eq!(diff["events"]["changed"], 0);
    drop(input);
    assert!(child.wait().unwrap().success());
}

fn at(bar: u16, beat: u8) -> Value {
    json!({"part":1,"staff":1,"voice":1,"measure":bar,"element":beat})
}

#[test]
fn rejecting_an_endpoint_mark_cannot_replace_the_open_project_or_older_review() {
    let source = gpif(UNISON);
    let mut host = Host::default();
    let blank = ok(&mut host, open_request());
    let prior = submit(
        &mut host,
        &blank,
        2,
        edit(vec![json!({
            "do":"insertFret","at":{"staff":blank["staff"],"voice":1,
                "measure":blank["score"]["measures"][0]["measure"],"onset":"0"},
            "stop":{"string":1,"fret":5},"value":{"base":"quarter","dots":0}
        })]),
    );
    assert_eq!(prior["canUndo"], true);
    let (cancelled, report) = upload(&mut host, &prior, "cancel.gp", UNISON, 1);
    checked_review(&report, true);
    ok(&mut host, json!({"call":"importCancel","token":cancelled}));
    refused(&mut host, acceptance(&cancelled, 3), "staleImport");

    let (superseded, report) = upload(&mut host, &prior, "earlier.gp", UNISON, 2);
    checked_review(&report, true);
    let invalid = archive(&note_field(
        &replace(&source, WIDE, ""),
        1,
        "<Vibrato>Slight</Vibrato>",
    ));
    let (token, report) = upload(&mut host, &prior, "endpoint.gp", &invalid, 3);
    assert_eq!(report["editable"], false, "{report}");
    assert_eq!(
        &diagnostics(&report)[..2],
        &[("gpSlide", at(1, 4)), ("gpVibrato", at(2, 1))]
    );
    assert!(review_notices(&report).is_empty());
    written_claims(&report, false, false);
    refused(&mut host, acceptance(&superseded, 3), "staleImport");
    refused(&mut host, acceptance(&token, 3), "importNotEditable");
    refused(&mut host, acceptance(&token, 3), "importNotEditable");
    refused(
        &mut host,
        start_request(&prior, "stale.gp", UNISON, 2),
        "staleImport",
    );
    assert_eq!(read(&mut host, &prior), prior);
    assert!(host.imported_source().is_none());

    let (edited_in_review, report) = upload(&mut host, &prior, "old-revision.gp", UNISON, 4);
    checked_review(&report, true);
    let undone = submit(&mut host, &prior, 4, json!({"do":"undo"}));
    assert_eq!(undone["score"]["parts"], blank["score"]["parts"]);
    refused(&mut host, acceptance(&edited_in_review, 5), "staleImport");
    let redone = submit(&mut host, &undone, 5, json!({"do":"redo"}));
    assert_eq!(redone["score"]["parts"], prior["score"]["parts"]);
    let (current, report) = upload(&mut host, &redone, "current.gp", UNISON, 5);
    checked_review(&report, true);
    let finished = ok(&mut host, acceptance(&current, 6));
    assert_unison(&finished["page"], "shiftSlide", "wide");
    assert_eq!(read(&mut host, &redone), redone);
}

#[test]
fn the_same_marked_definition_resolves_each_occurrence_with_its_own_successor() {
    let source = gpif(CROSS);
    let reused = replace(
        &source,
        r#"<Beat id="0"><Rhythm ref="0" /></Beat>"#,
        r#"<Beat id="0"><Rhythm ref="0" /><Notes>0</Notes></Beat>"#,
    );
    let reused = replace(
        &reused,
        r#"<Beat id="1"><Rhythm ref="0" /></Beat>"#,
        r#"<Beat id="1"><Rhythm ref="0" /><Notes>2</Notes></Beat>"#,
    );
    let reused = replace(
        &reused,
        "</Notes>\n  <Rhythms>",
        r#"<Note id="2"><Properties>
        <Property name="String"><String>5</String></Property>
        <Property name="Fret"><Fret>5</Fret></Property>
        <Property name="Midi"><Number>69</Number></Property>
        <Property name="ConcertPitch"><Pitch><Step>A</Step><Accidental /><Octave>5</Octave></Pitch></Property>
        <Property name="TransposedPitch"><Pitch><Step>A</Step><Accidental /><Octave>6</Octave></Pitch></Property>
        </Properties></Note></Notes>
  <Rhythms>"#,
    );
    let failures = [
        (
            "one-rest",
            replace(&reused, "<Beats>0 1 2 3</Beats>", "<Beats>0 2 1 3</Beats>"),
        ),
        (
            "shadow-in-later-definition",
            note_definition(&reused, 2, |note| format!("{note}<HopoOrigin/>")),
        ),
    ];
    let mut host = Host::default();
    let original = ok(&mut host, open_request());
    let (token, report) = upload(&mut host, &original, "reused.gp", &archive(&reused), 1);
    checked_review(&report, false);
    let page = ok(&mut host, acceptance(&token, 2))["page"].clone();
    for (bar, beat, target_bar, target_beat, fret) in [(1, 1, 1, 2, 5), (1, 4, 2, 1, 3)] {
        let start = tone(&page, bar, beat, 1);
        let target = tone(&page, target_bar, target_beat, 1);
        assert_eq!(start["stop"]["fret"], 0);
        assert_eq!(target["stop"]["fret"], fret);
        assert_eq!(start["transitionTo"]["note"], target["note"]);
    }
    assert_ne!(tone(&page, 1, 1, 1)["note"], tone(&page, 1, 4, 1)["note"]);
    for (index, (name, xml)) in failures.into_iter().enumerate() {
        let (token, report) = upload(
            &mut host,
            &original,
            &format!("{name}.gp"),
            &archive(&xml),
            2 + index as u32,
        );
        assert_eq!(report["editable"], false, "{name}: {report}");
        assert_eq!(diagnostics(&report)[0], ("gpSlide", at(1, 1)));
        assert!(review_notices(&report).is_empty());
        written_claims(&report, false, false);
        refused(&mut host, acceptance(&token, 3), "importNotEditable");
        assert_eq!(read(&mut host, &original), original);
    }
}

#[test]
fn an_independent_width_can_follow_or_share_the_destination_of_a_cross_bar_slide() {
    let plain = gpif(UNISON);
    let moved = replace(&plain, "<Notes>4 0</Notes>", "<Notes>0</Notes>");
    let later = replace(
        &moved,
        r#"<Beat id="6"><Rhythm ref="0" /></Beat>"#,
        r#"<Beat id="6"><Rhythm ref="0" /><Notes>4</Notes></Beat>"#,
    );
    let destination = replace(&moved, "<Notes>1</Notes>", "<Notes>1 4</Notes>");
    let destination = note_definition(&destination, 4, |note| {
        note.replace("<Fret>5", "<Fret>8")
            .replace("<Number>64", "<Number>67")
            .replace("<Step>E", "<Step>G")
            .replace(WIDE, "<Vibrato>Slight</Vibrato>")
    });
    let mut host = Host::default();
    let launcher = ok(&mut host, open_request());
    for (i, (name, xml, beat, string_key, width)) in [
        ("later", later, 3, 64, "wide"),
        ("destination", destination, 1, 67, "slight"),
    ]
    .into_iter()
    .enumerate()
    {
        let g = i as u32 + 1;
        let (token, report) = upload(
            &mut host,
            &launcher,
            &format!("{name}.gp"),
            &archive(&xml),
            g,
        );
        checked_review(&report, true);
        let page = ok(&mut host, acceptance(&token, g + 1))["page"].clone();
        let origin = tone(&page, 1, 4, 1);
        let target = tone(&page, 2, 1, 1);
        let sibling = tone(&page, 2, beat, 2);
        assert_eq!(origin["transitionTo"]["note"], target["note"]);
        assert!(target["vibrato"].is_null());
        assert_eq!(sibling["midi"], string_key);
        assert_eq!(sibling["vibrato"], width);
        let plan = holds(&mut host, &page, 48_000);
        let notes = plan.as_array().unwrap();
        assert_eq!(notes.len(), 3);
        assert_eq!(notes[0]["key"], 64);
        assert_eq!(notes[0]["start"], 72_000);
        let link_index = notes[0]["transition"]["to"].as_u64().unwrap() as usize;
        assert_eq!(notes[link_index]["key"], 67);
        assert_eq!(notes[link_index]["start"], 96_000);
        assert!(notes[link_index]["vibrato"].is_null());
        let marked = notes.iter().find(|hold| hold["vibrato"] == width).unwrap();
        assert_eq!(marked["key"], string_key);
        assert_eq!(marked["start"], 96_000 + (beat - 1) * 24_000);
    }
}

#[test]
fn stored_combined_refusals_keep_source_codes_and_never_partially_restore_the_score() {
    let source = gpif(UNISON);
    let slide_only = replace(&source, WIDE, "");
    let ho = replace(&slide_only, SLIDE, HOPO_ORIGIN);
    let unplayable_target = note_definition(&source, 1, |note| {
        note.replace("<Fret>3", "<Fret>25")
            .replace("<Number>67", "<Number>89")
            .replace("<Step>G", "<Step>F")
            .replace("<Octave>6", "<Octave>8")
            .replace("<Octave>5", "<Octave>7")
    });
    let same_fret = note_definition(&source, 1, |note| {
        note.replace("<Fret>3", "<Fret>0")
            .replace("<Number>67", "<Number>64")
            .replace("<Step>G", "<Step>E")
    });
    let cases = [
        (
            "origin width",
            note_field(&slide_only, 0, WIDE),
            "gpVibrato",
        ),
        (
            "implicit destination width",
            note_field(&slide_only, 1, WIDE),
            "gpVibrato",
        ),
        (
            "explicit destination width",
            note_field(&note_property(&ho, 1, HOPO_DESTINATION), 1, WIDE),
            "gpVibrato",
        ),
        (
            "inferred destination with unrelated vibrato",
            replace(&source, SLIDE, HOPO_ORIGIN),
            "gpHammerOnPullOff",
        ),
        (
            "orphan destination",
            note_property(&source, 4, HOPO_DESTINATION),
            "gpHammerOnPullOff",
        ),
        (
            "duplicate destination",
            note_property(&ho, 1, &format!("{HOPO_DESTINATION}{HOPO_DESTINATION}")),
            "gpHammerOnPullOff",
        ),
        (
            "two outgoing declarations",
            note_property(&source, 0, HOPO_ORIGIN),
            "gpHammerOnPullOff",
        ),
        (
            "mixed slide flags",
            replace(&source, "<Flags>1", "<Flags>3"),
            "gpSlide",
        ),
        (
            "normalized flags",
            replace(&source, "<Flags>1", "<Flags>01"),
            "gpSlide",
        ),
        (
            "bend sibling",
            note_property(
                &source,
                4,
                r#"<Property name="Bended"><Enable/></Property>"#,
            ),
            "gpBend",
        ),
        (
            "tie sibling",
            note_field(&source, 4, r#"<Tie origin="true" destination="false"/>"#),
            "gpTie",
        ),
        (
            "shared tremolo-bar width",
            replace(
                &source,
                "<Notes>4 0</Notes>",
                r#"<Properties><Property name="VibratoWTremBar"><Strength>Wide</Strength></Property></Properties><Notes>4 0</Notes>"#,
            ),
            "gpVibrato",
        ),
        (
            "dead sibling",
            note_property(&source, 4, r#"<Property name="Muted"><Enable/></Property>"#),
            "gpSlide",
        ),
        (
            "outside GP7",
            replace(&source, "<GPVersion>7.2", "<GPVersion>8.1.4"),
            "gpSlide",
        ),
        (
            "unsupported meter",
            replace(&source, "<Time>4/4", "<Time>2/2"),
            "gpSlide",
        ),
        (
            "minor key",
            replace(&source, "<Mode>Major", "<Mode>Minor"),
            "gpSlide",
        ),
        (
            "missing destination string",
            replace(&source, "<Notes>1</Notes>", "<Notes>4</Notes>"),
            "gpSlide",
        ),
        (
            "destination fret beyond the supported neck",
            unplayable_target,
            "gpSlide",
        ),
        ("same fret", same_fret, "gpSlide"),
        (
            "repeat",
            replace(
                &source,
                "</MasterBar>",
                r#"<Repeat start="true" end="true" count="2"/></MasterBar>"#,
            ),
            "gpSlide",
        ),
        (
            "non-quarter tempo",
            replace(
                &source,
                "</MasterTrack>",
                "<Automations><Automation><Type>Tempo</Type><Linear>false</Linear><Bar>0</Bar><Position>0</Position><Value>120 3</Value></Automation></Automations></MasterTrack>",
            ),
            "gpTempo",
        ),
        (
            "version conflict",
            replace(
                &source,
                "</GPVersion>",
                "</GPVersion><Encoding><EncodingDescription>GP8</EncodingDescription></Encoding>",
            ),
            "gpVersionConflict",
        ),
    ];
    for (name, xml, code) in cases {
        let (_, wire) = wire(&archive(&xml));
        let result = serde_json::from_value::<Candidate>(wire.clone())
            .unwrap()
            .prepare();
        // Review can retain recoverable ordinary music, but neither technique
        // can leak into an unsupported prepared score.
        if let Some(project) = result.project {
            let score = project.score().unwrap();
            assert!(score.transitions().is_empty(), "{name}");
            let events = score.parts()[0].staves()[0].voices()[0].events();
            assert!(
                events
                    .iter()
                    .flat_map(|event| event.notes())
                    .all(|note| !matches!(note.content(), librecompose_project_core::NoteContent::Fretted(fretted) if fretted.vibrato().is_some())),
                "{name}"
            );
        }
        let report = serde_json::to_value(result.report).unwrap();
        assert_eq!(report["editable"], false, "{name}: {report}");
        assert!(
            diagnostics(&report)
                .iter()
                .any(|(actual, _)| *actual == code),
            "{name}: {report}"
        );
        assert!(review_notices(&report).is_empty(), "{name}: {report}");
        written_claims(&report, false, false);
        written_claims(&wire["report"], false, false);
    }
}

#[test]
fn combined_reader_evidence_is_owned_even_when_the_unison_is_reordered() {
    let script = r#"
        import { pathToFileURL } from "node:url";
        const adapter = pathToFileURL(process.argv[1]);
        const mutation = process.argv[2];
        const { Environment } = await import(new URL(
            "../../../node_modules/@coderline/alphatab/dist/alphaTab.core.mjs", adapter));
        const buildImporters = Environment.buildImporters;
        Environment.buildImporters = () => buildImporters().map(reader => {
            if (reader.name !== "Guitar Pro 7-8") return reader;
            const readScore = reader.readScore;
            reader.readScore = function () {
                const score = readScore.call(this);
                const bars = score.tracks[0].staves[0].bars;
                const originBeat = bars[0].voices[0].beats[3];
                const origin = originBeat.notes.find(note => note.slideTarget);
                if (!origin) return score;
                const target = origin.slideTarget;
                const sibling = originBeat.notes.find(note => note !== origin);
                const rest = bars[1].voices[0].beats[1];
                switch (mutation) {
                    case "reversed":
                        originBeat.notes.reverse().forEach((note, index) => note.index = index);
                        break;
                    case "wrongOwner": sibling.beat = target.beat; break;
                    case "missingOwner": sibling.beat = null; break;
                    case "duplicateIdentity": sibling.id = origin.id; break;
                    case "missingPointer": origin.slideTarget = null; break;
                    case "surplusPointer": sibling.slideTarget = target; break;
                    case "reciprocity": target.slideOrigin = null; break;
                    case "chordSwap":
                        origin.slideTarget = null;
                        origin.slideOutType = 0;
                        sibling.slideTarget = target;
                        sibling.slideOutType = 1;
                        target.slideOrigin = sibling;
                        break;
                    case "absoluteTick": rest.playbackStart += 4 * 960; break;
                    case "wrongLevel": rest.dynamics = 9; break;
                    case "wrongWidth": sibling.vibrato = 3; break;
                    case "endpointWidth": target.vibrato = 1; break;
                    case "missingVibrato": sibling.vibrato = 0; break;
                    case "missingTransitions":
                        origin.slideTarget = null;
                        origin.slideOutType = 0;
                        target.slideOrigin = null;
                        break;
                }
                return score;
            };
            return reader;
        });
        process.argv = [process.execPath, adapter.pathname, "gpif", "transitionsVibrato"];
        await import(adapter);
    "#;
    let adapter = Path::new(env!("CARGO_MANIFEST_DIR")).join("../import/read-gp.mjs");
    for mutation in [
        "clean",
        "reversed",
        "wrongOwner",
        "missingOwner",
        "duplicateIdentity",
        "missingPointer",
        "surplusPointer",
        "reciprocity",
        "chordSwap",
        "absoluteTick",
        "wrongLevel",
        "wrongWidth",
        "endpointWidth",
        "missingVibrato",
        "missingTransitions",
    ] {
        let mut child = Command::new("/usr/bin/node")
            .args([
                "--jitless",
                "--max-old-space-size=128",
                "--input-type=module",
                "--eval",
                script,
            ])
            .arg(&adapter)
            .arg(mutation)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(UNISON).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{mutation}");
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        if matches!(mutation, "clean" | "reversed") {
            let origin = &reply["score"]["bars"][0]["beats"][3];
            let destination = &reply["score"]["bars"][1]["beats"][0];
            let tones = origin["notes"]
                .as_array()
                .unwrap_or_else(|| panic!("{reply}"));
            let on_string = |string| tones.iter().find(|note| note["string"] == string).unwrap();
            assert_eq!(origin["ticks"], json!([2880, 960, 2880, 960]));
            assert_eq!(origin["ticks"], origin["vibrato"]["ticks"]);
            assert_eq!(destination["ticks"], json!([0, 960, 0, 960]));
            assert_eq!(
                on_string(1)["transition"]["next"],
                json!({
                    "part":1,"staff":1,"voice":1,"measure":2,"beat":1,"string":1
                })
            );
            assert_eq!(on_string(1)["vibrato"], 0);
            assert_eq!(on_string(2)["vibrato"], 2);
            assert!(on_string(2)["transition"]["next"].is_null());
        } else {
            assert!(reply["error"].as_str().is_some(), "{mutation}: {reply}");
            assert!(reply.get("score").is_none(), "{mutation}: {reply}");
        }
    }
}

fn dense_gp7(bars: usize) -> Vec<u8> {
    use std::fmt::Write as _;

    let source = gpif(UNISON);
    let (header, _) = source.split_once("<MasterBars>").unwrap();
    let mut xml = format!("{header}<MasterBars>");
    for bar in 0..bars {
        write!(xml, "<MasterBar><Key><AccidentalCount>1</AccidentalCount><Mode>Major</Mode></Key><Time>4/4</Time><Bars>{bar}</Bars></MasterBar>").unwrap();
    }
    xml.push_str("</MasterBars><Bars>");
    for bar in 0..bars {
        write!(
            xml,
            r#"<Bar id="{bar}"><Clef>G2</Clef><Voices>{bar} -1 -1 -1</Voices></Bar>"#
        )
        .unwrap();
    }
    xml.push_str("</Bars><Voices>");
    for bar in 0..bars {
        write!(xml, r#"<Voice id="{bar}"><Beats>0 1 2 3</Beats></Voice>"#).unwrap();
    }
    xml.push_str("</Voices><Beats>");
    for (beat, high) in [0, 1, 7, 7].into_iter().enumerate() {
        write!(
            xml,
            r#"<Beat id="{beat}"><Rhythm ref="0" /><Notes>{high} 4 3 2 5 6</Notes></Beat>"#
        )
        .unwrap();
    }
    xml.push_str("</Beats>");
    let (_, definitions) = source.split_once("</Beats><Notes>").unwrap();
    let (definitions, tail) = definitions.split_once("</Notes>\n  <Rhythms>").unwrap();
    xml.push_str("<Notes>");
    xml.push_str(definitions);
    for (id, string, midi, step, octave) in [
        (2, 1, 45, 'A', 3),
        (3, 2, 50, 'D', 4),
        (5, 0, 40, 'E', 3),
        (6, 3, 55, 'G', 4),
        (7, 5, 64, 'E', 5),
    ] {
        write!(xml, r#"<Note id="{id}"><Properties>
            <Property name="String"><String>{string}</String></Property>
            <Property name="Fret"><Fret>0</Fret></Property>
            <Property name="Midi"><Number>{midi}</Number></Property>
            <Property name="ConcertPitch"><Pitch><Step>{step}</Step><Accidental/><Octave>{octave}</Octave></Pitch></Property>
            <Property name="TransposedPitch"><Pitch><Step>{step}</Step><Accidental/><Octave>{}</Octave></Pitch></Property>
            </Properties></Note>"#, octave + 1).unwrap();
    }
    xml.push_str("</Notes>\n  <Rhythms>");
    xml.push_str(tail);
    archive(&xml)
}

#[test]
fn the_dense_combined_profile_hits_the_xml_bound_before_the_worker_wire_bound() {
    // Each bar expands to 24 written notes in four attacks. Reuse the beat
    // and note definitions so these uploads exercise expansion.
    for (bars, editable) in [(788, true), (789, false)] {
        let input = dense_gp7(bars);
        let start = Instant::now();
        let (bytes, output) = wire(&input);
        if !editable {
            assert!(output["score"].is_null());
            assert!(output["gp_qualification"].is_null());
            written_claims(&output["report"], false, false);
            let issues = diagnostics(&output["report"]);
            for code in ["gpSlide", "gpVibrato", "gpProjectionLimit"] {
                assert!(
                    issues.iter().any(|(actual, _)| *actual == code),
                    "{issues:?}"
                );
            }
        }
        let result = serde_json::from_value::<Candidate>(output)
            .unwrap()
            .prepare();
        eprintln!(
            "{bars} bars, {} occurrences, {} input bytes, {bytes} response bytes, {:?}: {:?}",
            bars * 28,
            input.len(),
            start.elapsed(),
            result.report,
        );
        assert_eq!(
            result.report.editable, editable,
            "{bars}: {:?}",
            result.report
        );
        let report = serde_json::to_value(result.report).unwrap();
        written_claims(&report, editable, editable);
        if editable {
            let project = result.project.unwrap();
            let score = project.score().unwrap();
            assert_eq!(score.transitions().len(), bars);
            let events = score.parts()[0].staves()[0].voices()[0].events();
            assert_eq!(events.len(), bars * 4);
            assert!(events.iter().all(|event| event.notes().len() == 6));
        } else {
            assert!(result.project.is_none());
            assert!(result.associations.is_empty());
            assert!(
                diagnostics(&report)
                    .iter()
                    .any(|(code, _)| *code == "gpProjectionLimit")
            );
            let projection = report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .find(|issue| issue["code"] == "gpProjectionLimit")
                .unwrap();
            assert_eq!(projection["severity"], "fatal");
            assert_eq!(projection["location"], Value::Null);
            assert_eq!(
                projection["message"],
                "The GP score is too large for the internal score representation."
            );
            assert!(review_notices(&report).is_empty());
        }
    }
}

#[test]
fn descending_slides_and_declared_hopo_cross_the_same_quarter_boundary() {
    let source = gpif(CROSS);
    let backwards = replace(
        &replace(
            &replace(&source, "<Notes>0</Notes>", "<Notes>swap</Notes>"),
            "<Notes>1</Notes>",
            "<Notes>0</Notes>",
        ),
        "<Notes>swap</Notes>",
        "<Notes>1</Notes>",
    );
    let descending = replace(&backwards, SLIDE, "");
    let ascending_hopo = note_property(&replace(&source, SLIDE, HOPO_ORIGIN), 1, HOPO_DESTINATION);
    let descending_hopo = note_property(
        &note_property(&descending, 1, HOPO_ORIGIN),
        0,
        HOPO_DESTINATION,
    );
    let cases = [
        (
            "up-legato",
            replace(&source, "<Flags>1", "<Flags>2"),
            "legatoSlide",
            [0, 3],
        ),
        (
            "down-legato",
            note_property(&descending, 1, &SLIDE.replace("<Flags>1", "<Flags>2")),
            "legatoSlide",
            [3, 0],
        ),
        (
            "down-shift",
            note_property(&descending, 1, SLIDE),
            "shiftSlide",
            [3, 0],
        ),
        ("up-hopo", ascending_hopo, "hammerOn", [0, 3]),
        ("down-hopo", descending_hopo, "pullOff", [3, 0]),
    ];
    let mut host = Host::default();
    let launcher = ok(&mut host, open_request());
    for (index, (name, xml, kind, frets)) in cases.into_iter().enumerate() {
        let generation = index as u32 + 1;
        let (token, report) = upload(
            &mut host,
            &launcher,
            &format!("{name}.gp"),
            &archive(&xml),
            generation,
        );
        checked_review(&report, false);
        let page = ok(&mut host, acceptance(&token, generation + 1))["page"].clone();
        let origin = tone(&page, 1, 4, 1);
        let target = tone(&page, 2, 1, 1);
        assert_eq!(
            [&origin["stop"]["fret"], &target["stop"]["fret"]],
            [&json!(frets[0]), &json!(frets[1])]
        );
        assert_eq!(
            origin["transitionTo"],
            json!({"note":target["note"],"kind":kind})
        );
        let plan = holds(&mut host, &page, 48_000);
        assert_eq!(plan[0]["transition"], json!({"kind":kind,"to":1}));
        assert_eq!(plan[0]["end"], 96_000);
        assert_eq!(plan[1]["start"], plan[0]["end"]);
    }
}

#[test]
fn parallel_links_keep_both_unisons_on_their_own_string() {
    let source = gpif(UNISON);
    let source = note_property(&replace(&source, WIDE, ""), 4, HOPO_ORIGIN);
    let (_, tail) = source.split_once(r#"<Note id="4">"#).unwrap();
    let (definition, _) = tail.split_once("</Note>").unwrap();
    let destination = definition
        .replace("<Fret>5", "<Fret>8")
        .replace("<Number>64", "<Number>67")
        .replace("<Step>E", "<Step>G")
        .replace(HOPO_ORIGIN, HOPO_DESTINATION);
    let source = replace(
        &source,
        "</Notes>\n  <Rhythms>",
        &format!(
            r#"<Note id="5">{destination}</Note></Notes>
  <Rhythms>"#
        ),
    );
    let source = replace(&source, "<Notes>1</Notes>", "<Notes>1 5</Notes>");
    let mut host = Host::default();
    let launcher = ok(&mut host, open_request());
    let (token, report) = upload(
        &mut host,
        &launcher,
        "parallel-unisons.gp",
        &archive(&source),
        1,
    );
    checked_review(&report, false);
    let page = ok(&mut host, acceptance(&token, 2))["page"].clone();
    for (string, kind) in [(1, "shiftSlide"), (2, "hammerOn")] {
        let origin = tone(&page, 1, 4, string);
        let target = tone(&page, 2, 1, string);
        assert_eq!(origin["midi"], 64);
        assert_eq!(target["midi"], 67);
        assert_eq!(origin["transitionTo"]["note"], target["note"]);
        assert_eq!(origin["transitionTo"]["kind"], kind);
    }
    let plan = holds(&mut host, &page, 48_000);
    let holds = plan.as_array().unwrap();
    assert_eq!(holds.len(), 4);
    let destination = |kind| {
        holds[..2]
            .iter()
            .find(|hold| hold["transition"]["kind"] == kind)
            .unwrap()["transition"]["to"]
            .as_u64()
            .unwrap() as usize
    };
    let [slide, hammer] = [destination("shiftSlide"), destination("hammerOn")];
    assert_ne!(slide, hammer);
    assert!([slide, hammer].into_iter().all(|index| {
        holds[index]["key"] == 67
            && holds[index]["start"] == 96_000
            && holds[index]["end"] == 120_000
    }));
}

#[test]
fn a_hammer_on_can_follow_a_pull_off_and_lead_into_a_slide() {
    let xml = gpif(CHAIN);
    let xml = replace(&xml, SLIDE, HOPO_ORIGIN);
    let xml = note_property(&xml, 1, HOPO_DESTINATION);
    let (_, output) = wire(&archive(&xml));
    let result = serde_json::from_value::<Candidate>(output)
        .unwrap()
        .prepare();
    assert!(result.report.editable, "{:?}", result.report);
    let project = result.project.unwrap();
    let score = project.score().unwrap();
    use librecompose_project_core::TransitionKind::{HammerOn, LegatoSlide, PullOff};
    let mut edges = score.transitions().iter().collect::<Vec<_>>();
    let notes = score.parts()[0].staves()[0].voices()[0].events();
    for (beat, kind) in [(2, PullOff), (3, HammerOn), (4, LegatoSlide), (5, HammerOn)] {
        let from = notes[beat].notes()[0].id();
        let to = notes[beat + 1].notes()[0].id();
        let index = edges
            .iter()
            .position(|edge| edge.from() == from && edge.to() == to && edge.kind() == kind)
            .unwrap();
        edges.remove(index);
    }
    assert!(edges.is_empty());
}

#[test]
fn program_25_keeps_its_omission_before_both_verified_preview_notices() {
    let source = replace(&gpif(UNISON), "<Program>24", "<Program>25");
    let source = replace(&source, "<Name>Guitar", "<Name>Original exercise");
    let bytes = archive(&source);
    let mut host = Host::default();
    let launcher = ok(&mut host, open_request());
    let (token, report) = upload(&mut host, &launcher, "steel-unison.gp", &bytes, 1);
    assert_eq!(report["editable"], true, "{report}");
    assert_eq!(report["source"]["format"], "gp7");
    assert_eq!(report["source"]["version"], "7.2");
    written_claims(&report, true, true);
    assert_eq!(
        review_notices(&report),
        ["gpMidiProgram", "gpTransitionPreview", "gpVibratoPreview"]
    );
    let issues = report["diagnostics"].as_array().unwrap();
    let program = issues
        .iter()
        .find(|issue| issue["code"] == "gpMidiProgram")
        .unwrap();
    assert_eq!(program["location"]["part"], 1);
    assert_eq!(
        program["message"],
        "The editor keeps the guitar notation and leaves source MIDI program 25 behind."
    );
    assert!(
        issues
            .iter()
            .any(|issue| issue["code"] == "gpTrackLabel" && issue["location"]["part"] == 1)
    );
    let imported = ok(&mut host, acceptance(&token, 2))["page"].clone();
    assert_unison(&imported, "shiftSlide", "wide");
}

fn declaration_profiles() -> [(&'static str, String, bool, bool); 3] {
    let combined = gpif(UNISON);
    [
        ("shift", replace(&combined, WIDE, ""), true, false),
        ("width", replace(&combined, SLIDE, ""), false, true),
        ("combined", combined, true, true),
    ]
}

#[test]
fn qualified_shadows_refuse_both_standalone_profiles_and_the_combined_profile() {
    let mut host = Host::default();
    let blank = ok(&mut host, open_request());
    let prior = submit(
        &mut host,
        &blank,
        2,
        edit(vec![json!({
            "do":"insertFret","at":{"staff":blank["staff"],"voice":1,
                "measure":blank["score"]["measures"][0]["measure"],"onset":"0"},
            "stop":{"string":1,"fret":5},"value":{"base":"quarter","dots":0}
        })]),
    );
    assert_eq!(prior["canUndo"], true);
    let mut generation = 0;
    for (profile, source, slide, width) in declaration_profiles() {
        let expected: Vec<_> = [("gpVibrato", width), ("gpSlide", slide)]
            .into_iter()
            .filter(|&(_, declared)| declared)
            .map(|(code, _)| (code, at(1, 4)))
            .collect();
        for (name, value) in [
            ("slide", "Slide"),
            ("hopo", "HopoOrigin"),
            ("width", "Vibrato"),
            ("shared-width", "VibratoWTremBar"),
            ("trimmed-slide", "  Slide "),
        ] {
            generation += 1;
            let source = replace(
                &source,
                "<GPIF>",
                &format!(r#"<GPIF xmlns:p="urn:source-control" p:name="{value}">"#),
            );
            let (token, report) = upload(
                &mut host,
                &prior,
                &format!("{profile}-{name}.gp"),
                &archive(&source),
                generation,
            );
            assert_eq!(report["editable"], false, "{profile}/{name}: {report}");
            assert_eq!(diagnostics(&report), expected, "{profile}/{name}: {report}");
            written_claims(&report, false, false);
            assert!(
                review_notices(&report).is_empty(),
                "{profile}/{name}: {report}"
            );
            refused(&mut host, acceptance(&token, 3), "importNotEditable");
            ok(&mut host, json!({"call":"importCancel","token":token}));
            assert_eq!(read(&mut host, &prior), prior);
            assert!(host.imported_source().is_none());
        }
    }
}

#[test]
fn harmless_namespaces_and_flag_whitespace_keep_their_verified_techniques() {
    let mut host = Host::default();
    let prior = ok(&mut host, open_request());
    let mut generation = 0;
    for (profile, source, slide, width) in declaration_profiles() {
        let mut controls = vec![
            (
                "plain",
                if slide && width {
                    UNISON.to_vec()
                } else {
                    archive(&source)
                },
            ),
            (
                "namespace",
                archive(&replace(
                    &source,
                    "<GPIF>",
                    r#"<GPIF xmlns:Slide="urn:source-control" xmlns:Vibrato="urn:source-control">"#,
                )),
            ),
            (
                "unrelated",
                archive(&replace(
                    &source,
                    "<GPIF>",
                    r#"<GPIF xmlns:p="urn:source-control" p:name="Unrelated">"#,
                )),
            ),
        ];
        if slide {
            controls.push((
                "flag-whitespace",
                archive(&replace(&source, "<Flags>1</Flags>", "<Flags> 1 </Flags>")),
            ));
        }
        let expected: Vec<_> = [("gpTransitionPreview", slide), ("gpVibratoPreview", width)]
            .into_iter()
            .filter(|&(_, declared)| declared)
            .map(|(notice, _)| notice)
            .collect();
        for (name, bytes) in controls {
            generation += 1;
            let (token, report) = upload(
                &mut host,
                &prior,
                &format!("{profile}-{name}.gp"),
                &bytes,
                generation,
            );
            assert_eq!(report["editable"], true, "{profile}/{name}: {report}");
            written_claims(&report, slide, width);
            assert_eq!(
                review_notices(&report),
                expected,
                "{profile}/{name}: {report}"
            );
            let imported = ok(&mut host, acceptance(&token, generation + 10))["page"].clone();
            let plan = holds(&mut host, &imported, 44_100);
            let plan = plan.as_array().unwrap();
            assert_eq!(plan.len(), 3);
            assert_eq!(
                plan.iter()
                    .filter(|hold| hold.get("transition").is_some())
                    .count(),
                usize::from(slide)
            );
            assert_eq!(
                plan.iter().filter(|hold| hold["vibrato"] == "wide").count(),
                usize::from(width)
            );
            if slide && width {
                assert_unison(&imported, "shiftSlide", "wide");
            }
            assert_eq!(read(&mut host, &prior), prior);
        }
    }
}
