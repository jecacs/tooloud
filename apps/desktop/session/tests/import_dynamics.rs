#![cfg(target_os = "linux")]

use std::io::{Cursor, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::{
    Host,
    import::{CANDIDATE_LIMIT, Candidate, Prepared},
};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

const EXERCISE: &[u8] =
    include_bytes!("../../../../tests/fixtures/import/dynamics/explicit-levels.gp");
const GPIF: &str = "Content/score.gpif";
const PROOF: &str = "changing_dynamics";
const CAPABILITY: &str = "gpChangingDynamics";
const STAFF: &str = "/score/parts/0/staves/0";

fn source() -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(EXERCISE)).unwrap();
    let mut xml = String::new();
    zip.by_name(GPIF).unwrap().read_to_string(&mut xml).unwrap();
    xml
}

fn archive(xml: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [("VERSION", b"7.0".as_slice()), (GPIF, xml.as_bytes())] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn worker(input: &[u8]) -> Json {
    let mut child = Command::new("/usr/bin/prlimit")
        .args(["--as=1073741824", "--cpu=8", "--"])
        .arg(env!("CARGO_BIN_EXE_import-worker"))
        .arg("explicit-levels.gp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let mut output = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .take(CANDIDATE_LIMIT as u64 + 1)
        .read_to_end(&mut output)
        .unwrap();
    assert!(child.wait().unwrap().success());
    assert!(output.len() <= CANDIDATE_LIMIT);
    serde_json::from_slice(&output).unwrap()
}

fn prepared(wire: Json) -> Prepared {
    serde_json::from_value::<Candidate>(wire).unwrap().prepare()
}

fn assert_no_project(wire: Json) {
    let rejected = prepared(wire);
    assert!(!rejected.report.editable, "{:?}", rejected.report);
    assert_eq!(rejected.report.fatal, 1, "{:?}", rejected.report);
    assert_eq!(
        rejected.report.diagnostics.last().unwrap().code,
        "gpDynamicProof"
    );
    assert!(rejected.project.is_none());
    assert!(rejected.associations.is_empty());
}

#[test]
fn the_host_requires_the_source_claim_and_the_exact_marked_occurrences() {
    let valid = worker(EXERCISE);
    assert_eq!(valid["gp_qualification"]["dynamics"], Json::Null);
    let proof = &valid["gp_qualification"][PROOF];
    assert_eq!(proof["version"], "7.2");
    assert_eq!(
        proof["content_id"],
        format!("sha256:{:x}", Sha256::digest(EXERCISE))
    );
    assert_eq!(
        proof["marks"],
        json!([
            {"bar":0,"beat":1,"onset":[0,1],"sounds":true,"level":"F"},
            {"bar":0,"beat":2,"onset":[1,1],"sounds":false,"level":"P"},
            {"bar":0,"beat":3,"onset":[2,1],"sounds":true,"level":"Mf"},
        ])
    );
    assert!(prepared(valid.clone()).report.editable);

    let mut missing_claim = valid.clone();
    missing_claim["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .retain(|name| name != CAPABILITY);
    assert_no_project(missing_claim);

    let mut duplicate_claim = valid.clone();
    duplicate_claim["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!(CAPABILITY));
    assert_no_project(duplicate_claim);

    let mut missing_proof = valid.clone();
    assert!(
        missing_proof["gp_qualification"]
            .as_object_mut()
            .unwrap()
            .remove(PROOF)
            .is_some()
    );
    assert_no_project(missing_proof);

    for (pointer, replacement) in [
        ("/gp_qualification/changing_dynamics/version", json!("7.3")),
        (
            "/gp_qualification/changing_dynamics/content_id",
            json!("sha256:wrong"),
        ),
        ("/gp_qualification/dynamics", json!(["F", 3])),
        ("/gp_qualification/final_trailing_gap", json!(true)),
        (
            "/gp_qualification/changing_dynamics/marks/1/sounds",
            json!(true),
        ),
        ("/gp_qualification/changing_dynamics/marks/1/beat", json!(4)),
        (
            "/gp_qualification/changing_dynamics/marks/1/onset",
            json!([3, 1]),
        ),
        (
            "/gp_qualification/changing_dynamics/marks/1/level",
            json!("Mp"),
        ),
        ("/score/parts/0/staves/0/dynamics/1/2", json!(1)),
        ("/score/parts/0/staves/0/dynamics/1/3", json!("Mp")),
        (
            "/score/parts/0/staves/0/voices/1/2/notes/0/location/element",
            json!(4),
        ),
    ] {
        let mut modified = valid.clone();
        let field = modified.pointer_mut(pointer).unwrap();
        assert_ne!(*field, replacement, "{pointer}");
        *field = replacement;
        assert_no_project(modified);
    }

    let mut moved_rest = valid.clone();
    let marks = moved_rest
        .pointer_mut(&format!("{STAFF}/dynamics"))
        .unwrap()
        .as_array_mut()
        .unwrap();
    let mut moved = marks.remove(1);
    moved[1] = json!([3, 1]);
    marks.push(moved);
    assert_no_project(moved_rest);

    let mut reordered = valid.clone();
    reordered
        .pointer_mut(&format!("{STAFF}/dynamics"))
        .unwrap()
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    assert_no_project(reordered);

    for insert in [false, true] {
        let mut changed_count = valid.clone();
        let marks = changed_count
            .pointer_mut(&format!("{STAFF}/dynamics"))
            .unwrap()
            .as_array_mut()
            .unwrap();
        if insert {
            marks.insert(2, marks[1].clone());
        } else {
            marks.remove(1);
        }
        assert_no_project(changed_count);
    }

    // Matched edits to both streams still have to cover the sounding beat.
    let mut unmarked_attack = valid.clone();
    unmarked_attack["gp_qualification"][PROOF]["marks"]
        .as_array_mut()
        .unwrap()
        .remove(2);
    unmarked_attack
        .pointer_mut(&format!("{STAFF}/dynamics"))
        .unwrap()
        .as_array_mut()
        .unwrap()
        .remove(2);
    assert_no_project(unmarked_attack);

    let mut uniform = valid;
    for mark in uniform["gp_qualification"][PROOF]["marks"]
        .as_array_mut()
        .unwrap()
    {
        mark["level"] = json!("F");
    }
    for mark in uniform
        .pointer_mut(&format!("{STAFF}/dynamics"))
        .unwrap()
        .as_array_mut()
        .unwrap()
    {
        mark[3] = json!("F");
    }
    assert_no_project(uniform);
}

fn report_has(result: &Prepared, code: &str) -> bool {
    result
        .report
        .diagnostics
        .iter()
        .any(|issue| issue.code == code)
}

#[test]
fn explicit_changes_need_every_attack_but_the_opening_tempo_can_be_absent() {
    let xml = source();
    let missing = xml.replace("<Dynamic>MF</Dynamic>", "");
    let missing = prepared(worker(&archive(&missing)));
    assert!(!missing.report.editable);
    let first = &missing.report.diagnostics[0];
    assert_eq!(first.code, "gpDynamic");
    assert!(first.message.contains("has no dynamic"));
    assert_eq!(first.location.unwrap().element, 3);
    assert!(report_has(&missing, "gpPalmMute"));
    assert!(!report_has(&missing, "gpPalmMutePreview"));

    let invalid = xml.replace("<Dynamic>MF</Dynamic>", "<Dynamic>SFZ</Dynamic>");
    let invalid = prepared(worker(&archive(&invalid)));
    assert!(invalid.project.is_none());
    assert_eq!(invalid.report.diagnostics[0].code, "gpDynamic");
    assert_eq!(invalid.report.diagnostics[0].location.unwrap().element, 3);

    let (start, tail) = xml.split_once("<Automations>").unwrap();
    let (_, end) = tail.split_once("</Automations>").unwrap();
    let no_tempo = worker(&archive(&format!("{start}{end}")));
    assert_eq!(
        no_tempo["gp_qualification"]["opening_quarter_bpm"],
        Json::Null
    );
    assert!(no_tempo["gp_qualification"][PROOF].is_object());
    let result = prepared(no_tempo);
    assert!(result.report.editable, "{:?}", result.report);
    assert!(!report_has(&result, "gpTempoAppearance"));
    assert!(
        result
            .project
            .unwrap()
            .timeline()
            .written_tempos()
            .is_empty()
    );
}

fn short_source(version: &str, triplet: bool, changes: bool) -> String {
    let xml = source();
    let (header, after) = xml.split_once("\n  <Beats>").unwrap();
    let (_, after) = after.split_once("</Beats>").unwrap();
    let (notes, _) = after.split_once("<Rhythms>").unwrap();
    let (sequence, modifier, extra) = if triplet {
        (
            "0 1 0 5 4 6 2 3 3 3",
            r#"<PrimaryTuplet num="3" den="2"/>"#,
            &[(5, "128th", 1), (6, "64th", 0)][..],
        )
    } else {
        ("0 1 0 1 4 2 3 3 3", "", &[][..])
    };
    let header = header.replace("7.2", version).replace(
        "<Beats>0 1 2 3</Beats>",
        &format!("<Beats>{sequence}</Beats>"),
    );
    let level = if changes { "P" } else { "F" };
    let mut beats = format!(
        r#"<Beat id="0"><Rhythm ref="0"/><Notes>1 0</Notes><Dynamic>F</Dynamic></Beat><Beat id="1"><Rhythm ref="0"/><Dynamic>{level}</Dynamic></Beat>"#
    );
    let mut rhythms = format!(
        r#"<Rhythm id="0"><NoteValue>128th</NoteValue><AugmentationDot count="2"/>{modifier}</Rhythm>"#
    );
    for (id, name, dots) in [(2, "Eighth", 1), (3, "Quarter", 0), (4, "128th", 0)]
        .iter()
        .chain(extra)
    {
        let dots = if *dots == 0 {
            String::new()
        } else {
            format!(r#"<AugmentationDot count="{dots}"/>"#)
        };
        rhythms.push_str(&format!(
            r#"<Rhythm id="{id}"><NoteValue>{name}</NoteValue>{dots}</Rhythm>"#
        ));
        beats.push_str(&format!(r#"<Beat id="{id}"><Rhythm ref="{id}"/></Beat>"#));
    }
    format!(r#"{header}<Beats>{beats}</Beats>{notes}<Rhythms>{rhythms}</Rhythms></GPIF>"#)
}

#[test]
fn exact_short_gp7_marks_survive_reused_definitions_without_gp8_tick_rules() {
    for triplet in [false, true] {
        let (marks, onsets) = if triplet {
            (
                vec![(0, 1, true), (7, 192, false), (7, 96, true)],
                vec![
                    "0", "7/192", "7/96", "7/64", "5/32", "3/16", "1/4", "1", "2", "3",
                ],
            )
        } else {
            (
                vec![
                    (0, 1, true),
                    (7, 128, false),
                    (7, 64, true),
                    (21, 128, false),
                ],
                vec!["0", "7/128", "7/64", "21/128", "7/32", "1/4", "1", "2", "3"],
            )
        };
        let gp7 = archive(&short_source("7.2", triplet, true));
        let wire = worker(&gp7);
        let evidence = wire["gp_qualification"][PROOF]["marks"].as_array().unwrap();
        assert_eq!(evidence.len(), marks.len());
        for (index, (mark, (num, den, sounds))) in evidence.iter().zip(marks).enumerate() {
            assert_eq!(mark["beat"], index + 1);
            assert_eq!(mark["onset"], json!([num, den]));
            assert_eq!(mark["sounds"], sounds);
        }
        let mut host = Host::default();
        let scratch = open(&mut host);
        let (token, report) = upload(&mut host, &scratch, &gp7, 1);
        assert_eq!(report["editable"], true, "{report}");
        let imported = call(&mut host, approval(&token, 2))["page"].clone();
        let cells = bar(&imported)["voices"][0]["cells"].as_array().unwrap();
        assert_eq!(
            cells
                .iter()
                .map(|cell| cell["onset"].as_str().unwrap())
                .collect::<Vec<_>>(),
            onsets
        );
        assert_eq!(cells[1]["kind"], "rest");
        assert_ne!(cells[0]["event"], cells[2]["event"]);
        assert_ne!(cells[0]["notes"][0]["note"], cells[2]["notes"][0]["note"]);

        for (version, changing, editable) in [
            ("7.2", false, true),
            ("8.1.5", false, true),
            ("8.1.5", true, false),
        ] {
            let comparison = worker(&archive(&short_source(version, triplet, changing)));
            assert!(comparison["gp_qualification"].get(PROOF).is_none());
            let result = prepared(comparison);
            assert_eq!(result.report.editable, editable, "{:?}", result.report);
            if changing {
                assert_eq!(result.report.diagnostics[0].code, "gpDynamic");
            }
        }
    }
}

#[test]
fn preserved_non_triplet_rhythm_stays_review_only() {
    let xml = source()
        .replace("<Beats>0 1 2 3</Beats>", "<Beats>0 1 2 3 3</Beats>")
        .replace(
            "<NoteValue>Quarter</NoteValue>",
            "<NoteValue>Quarter</NoteValue><PrimaryTuplet num=\"5\" den=\"4\"/>",
        );
    let wire = worker(&archive(&xml));
    assert!(wire["gp_qualification"].get(PROOF).is_none());
    let result = prepared(wire);
    assert!(!result.report.editable, "{:?}", result.report);
    assert_eq!(result.report.fatal, 0, "{:?}", result.report);
    assert!(result.project.is_some());
    assert_eq!(result.report.diagnostics[0].code, "gpDynamic");
    assert!(report_has(&result, "rhythmEdit"));
}

#[test]
fn a_minor_key_mode_keeps_the_existing_review_loss_and_the_written_levels() {
    let source = source().replace("<Mode>Major</Mode>", "<Mode>Minor</Mode>");
    let wire = worker(&archive(&source));
    assert!(wire["gp_qualification"].get(PROOF).is_none());
    let result = prepared(wire);
    assert!(!result.report.editable, "{:?}", result.report);
    assert_eq!(result.report.fatal, 0, "{:?}", result.report);
    assert_eq!(result.report.diagnostics[0].code, "keyMode");
    assert_eq!(
        result.project.unwrap().score().unwrap().parts()[0].staves()[0]
            .dynamics()
            .len(),
        3
    );
}

fn answer(host: &mut Host, request: &Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn call(host: &mut Host, request: Json) -> Json {
    let reply = answer(host, &request);
    assert!(reply.get("ok").is_some(), "{request}: {reply}");
    reply["ok"].clone()
}

fn open(host: &mut Host) -> Json {
    call(
        host,
        json!({"call":"open", "score":"guitar","documentOperation":operation(1), "page":page()}),
    )
}

fn page() -> Json {
    json!({"first":1,"count":1,"step":{"base":"quarter","dots":0},"voice":1})
}

fn operation(id: u32) -> String {
    format!("{id:032x}")
}

fn bar(page: &Json) -> &Json {
    &page["score"]["parts"][0]["staves"][0]["bars"][0]
}

fn upload(host: &mut Host, from: &Json, bytes: &[u8], generation: u32) -> (Json, Json) {
    let token = call(host, json!({
        "call":"importStart","session":from["score"]["session"],"revision":from["score"]["revision"],
        "name":"explicit-levels.gp","size":bytes.len(),"generation":generation.to_string(),
    }))["token"].clone();
    call(
        host,
        json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(bytes)}),
    );
    call(host, json!({"call":"importFinish","token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let status = call(host, json!({"call":"importStatus","token":token}));
        match status["state"].as_str() {
            Some("review") => return (token, status["report"].clone()),
            Some("parsing") if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            _ => panic!("Expected an import review, got {status}"),
        }
    }
}

fn approval(token: &Json, id: u32) -> Json {
    json!({"call":"importAccept","token":token,"operation":operation(id)})
}

fn submit(host: &mut Host, previous: &Json, id: u32, action: Json) -> Json {
    call(
        host,
        json!({
            "call":"submit","page":page(),"intent":{
                "session":previous["score"]["session"],"expected":previous["score"]["revision"],
                "operation":operation(id),"action":action
            }
        }),
    )["page"]
        .clone()
}

fn compare_preview(host: &mut Host, page: &Json, later_note: u64) {
    for (rate, half, quarter, third, fourth) in [
        (44_100, 11_025, 22_050, 44_100, 66_150),
        (48_000, 12_000, 24_000, 48_000, 72_000),
    ] {
        let preview = call(
            host,
            json!({
                "call":"preview","session":page["score"]["session"],"revision":page["score"]["revision"],"rate":rate
            }),
        );
        let holds = preview["holds"].as_array().unwrap();
        let mut played: Vec<_> = holds
            .iter()
            .map(|hold| {
                let field = |key| hold[key].as_u64().unwrap();
                (
                    field("key"),
                    field("start"),
                    field("end"),
                    field("velocity"),
                )
            })
            .collect();
        played.sort_unstable();
        assert_eq!(
            played,
            [
                (40, 0, half, 96),
                (64, 0, quarter, 96),
                (later_note, third, fourth, 80)
            ]
        );
        assert_eq!(preview["endFrame"], 2 * rate);
    }
}

struct Library(PathBuf);

impl Library {
    fn new() -> Self {
        use std::os::unix::fs::DirBuilderExt;
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "too-loud-gp7-levels-{}-{unique}",
            std::process::id()
        ));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .unwrap();
        Self(path)
    }

    fn host(&self) -> Host {
        Host::default().with_preview_library(self.0.clone())
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn preview_keeps_staff_levels_and_exact_rests_through_edit_history_and_fresh_reopen() {
    let library = Library::new();
    let mut host = library.host();
    let original = open(&mut host);
    let (stale, _) = upload(&mut host, &original, EXERCISE, 1);
    let (cancelled, _) = upload(&mut host, &original, EXERCISE, 2);
    assert_eq!(
        answer(&mut host, &approval(&stale, 2))["error"]["reason"],
        "staleImport"
    );
    call(&mut host, json!({"call":"importCancel","token":cancelled}));
    assert_eq!(
        answer(&mut host, &approval(&cancelled, 3))["error"]["reason"],
        "staleImport"
    );
    assert_eq!(
        call(
            &mut host,
            json!({"call":"read","session":original["score"]["session"],"page":page()})
        ),
        original
    );
    assert!(library.0.read_dir().unwrap().next().is_none());

    let (token, report) = upload(&mut host, &original, EXERCISE, 3);
    assert_eq!(report["editable"], true, "{report}");
    assert_eq!(
        report["source"]["contentId"],
        format!("sha256:{:x}", Sha256::digest(EXERCISE))
    );
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "gpPalmMutePreview")
    );
    let accepted = call(&mut host, approval(&token, 4));
    let initial = &accepted["page"];
    let initial_bar = bar(initial);
    assert_eq!(
        initial_bar["dynamics"],
        json!([
            {"onset":"0","voice":null,"level":"f"},
            {"onset":"1","voice":null,"level":"p"},
            {"onset":"2","voice":null,"level":"mf"},
        ])
    );
    let cells = &initial_bar["voices"][0]["cells"];
    assert_eq!(cells[1]["kind"], "rest");
    assert_eq!(cells[3]["kind"], "rest");
    compare_preview(&mut host, initial, 64);
    let selected = &cells[2]["notes"][0]["note"];
    let edited = submit(
        &mut host,
        initial,
        5,
        json!({"do":"edit","edits":[
            {"do":"changeFret","note":selected,"stop":{"string":1,"fret":2}}
        ]}),
    );
    assert_eq!(bar(&edited)["dynamics"], initial_bar["dynamics"]);
    assert_eq!(
        bar(&edited)["voices"][0]["cells"][2]["notes"][0]["midi"],
        66
    );
    compare_preview(&mut host, &edited, 66);
    let replay = call(&mut host, approval(&token, 4));
    assert_eq!(replay["receipt"], accepted["receipt"]);
    assert_eq!(bar(&replay["page"]), bar(&edited));
    let undone = submit(&mut host, &edited, 6, json!({"do":"undo"}));
    assert_eq!(bar(&undone), initial_bar);
    let redone = submit(&mut host, &undone, 7, json!({"do":"redo"}));
    assert_eq!(bar(&redone), bar(&edited));

    let saved = call(
        &mut host,
        json!({
            "call":"project","action":"save","operation":operation(8),
            "session":redone["score"]["session"],"revision":redone["score"]["revision"]
        }),
    );
    assert_eq!(saved["kind"], "saved");
    drop(host);
    let mut fresh = library.host();
    let scratch = open(&mut fresh);
    let reopened = call(
        &mut fresh,
        json!({
            "call":"project","action":"open","id":saved["project"]["id"],
            "session":scratch["score"]["session"],"revision":scratch["score"]["revision"]
        }),
    );
    assert_eq!(reopened["kind"], "opened");
    assert_eq!(bar(&reopened["page"]), bar(&redone));
    compare_preview(&mut fresh, &reopened["page"], 66);
}

fn with_opening_key(key: i8) -> String {
    let source = source();
    let signature = "<AccidentalCount>1</AccidentalCount>";
    assert_eq!(source.matches(signature).count(), 1);
    source.replace(
        signature,
        &format!("<AccidentalCount>{key}</AccidentalCount>"),
    )
}

#[test]
fn gp7_changing_dynamics_keep_conventional_open_pitches_independently_of_the_written_key() {
    let strings = json!([
        {"string":1,"open":{"step":"E","alteration":0,"octave":4},"midi":64},
        {"string":2,"open":{"step":"B","alteration":0,"octave":3},"midi":59},
        {"string":3,"open":{"step":"G","alteration":0,"octave":3},"midi":55},
        {"string":4,"open":{"step":"D","alteration":0,"octave":3},"midi":50},
        {"string":5,"open":{"step":"A","alteration":0,"octave":2},"midi":45},
        {"string":6,"open":{"step":"E","alteration":0,"octave":2},"midi":40}
    ]);
    let dynamics = json!([
        {"onset":"0","voice":null,"level":"f"},
        {"onset":"1","voice":null,"level":"p"},
        {"onset":"2","voice":null,"level":"mf"},
    ]);
    for key in [-5, -6, -7, 0, 4] {
        let gp7 = archive(&with_opening_key(key));
        let mut host = Host::default();
        let original = open(&mut host);
        let (token, report) = upload(&mut host, &original, &gp7, 1);
        assert_eq!(report["fatal"], 0, "key={key}: {report}");
        assert_eq!(report["editable"], true, "key={key}: {report}");
        assert!(
            report["capabilities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value == CAPABILITY)
        );
        let imported = call(&mut host, approval(&token, 2))["page"].clone();
        assert_eq!(
            imported["score"]["parts"][0]["instrument"]["strings"],
            strings
        );
        let written_bar = bar(&imported);
        assert_eq!(written_bar["writtenKey"], key);
        assert_eq!(written_bar["dynamics"], dynamics);
        let cells = written_bar["voices"][0]["cells"].as_array().unwrap();
        assert_eq!(cells[1]["kind"], "rest");
        assert_eq!(cells[3]["kind"], "rest");
        let later = &cells[2]["notes"][0];
        let chord = cells[0]["notes"].as_array().unwrap();
        assert_eq!(chord.len(), 2);
        for (string, midi, octave) in [(1, 64, 5), (6, 40, 3)] {
            let note = chord
                .iter()
                .find(|note| note["stop"]["string"] == string)
                .unwrap();
            assert_eq!(note["stop"], json!({"string":string,"fret":0}));
            assert_eq!(note["midi"], midi);
            assert_eq!(
                note["written"],
                json!({"step":"E","alteration":0,"octave":octave})
            );
        }
        assert_eq!(
            later["written"],
            json!({"step":"E","alteration":0,"octave":5})
        );
        assert_eq!(later["stop"], json!({"string":1,"fret":0}));
        if key == -6 || key == -7 {
            compare_preview(&mut host, &imported, 64);
            let edited = submit(
                &mut host,
                &imported,
                3,
                json!({"do":"edit","edits":[
                    {"do":"changeFret","note":later["note"],"stop":{"string":1,"fret":2}}
                ]}),
            );
            let edited_bar = bar(&edited);
            assert_eq!(edited_bar["writtenKey"], key);
            assert_eq!(edited_bar["dynamics"], dynamics);
            let edited_cells = edited_bar["voices"][0]["cells"].as_array().unwrap();
            for index in [0, 1, 3] {
                assert_eq!(edited_cells[index], cells[index]);
            }
            assert_eq!(edited_cells[2]["notes"][0]["note"], later["note"]);
            assert_eq!(
                edited_cells[2]["notes"][0]["stop"],
                json!({"string":1,"fret":2})
            );
            compare_preview(&mut host, &edited, 66);
        }
    }
}

#[test]
fn refused_key_and_nonstandard_tuning_claims_cannot_gain_the_changing_profile() {
    for key in [-8, 8] {
        let result = prepared(worker(&archive(&with_opening_key(key))));
        assert_eq!(result.report.fatal, 1, "key={key}: {:?}", result.report);
        assert_eq!(result.report.diagnostics[0].code, "gpKey");
        assert!(result.project.is_none());
        assert!(result.associations.is_empty());
    }
    let xml = with_opening_key(-7);
    let alternative = xml.replace("40 45 50 55 59 64", "40 46 50 55 59 64");
    assert_ne!(alternative, xml);
    let wire = worker(&archive(&alternative));
    assert!(wire["gp_qualification"].get(PROOF).is_none());
    let result = prepared(wire);
    assert!(!result.report.editable, "{:?}", result.report);
    assert!(
        !result
            .report
            .capabilities
            .iter()
            .any(|name| name == CAPABILITY)
    );
    assert!(report_has(&result, "gpPalmMute"));
}
