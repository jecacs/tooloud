use librecompose_desktop_session::import::{Candidate, Location, Prepared, parse_xml_or_mxl};
use librecompose_project_core::{Dynamic, Rational};
use serde_json::{Value as Json, json};

const GUITAR: &str = include_str!("../../../../tests/fixtures/import/guitar.musicxml");
const REST: &str = "<note><rest/><duration>1</duration><voice>1</voice><type>quarter</type></note>";
const TEMPO: &str = "<direction><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>90</per-minute></metronome></direction-type></direction>";

// Use the original open E exercise to isolate host reconstruction from GP
// source authentication and adapter behavior. Only part 2 sounds on beat 2.
fn envelope(parts: usize, markings: bool) -> Json {
    let (_, part) = GUITAR.split_once("<part id=\"guitar\">").unwrap();
    let (measure, _) = part.split_once("</part>").unwrap();
    let (setup, notes) = measure.split_once("</attributes>").unwrap();
    let note = notes.trim().split_once("</note>").unwrap().0;
    let mut list = String::new();
    let mut body = String::new();
    for index in 0..parts {
        let dynamic = if index == 1 { "<p/>" } else { "<f/>" };
        let mark = if markings {
            format!(
                "<direction><direction-type><dynamics>{dynamic}</dynamics></direction-type></direction>"
            )
        } else {
            String::new()
        };
        let notes = if index == 1 {
            notes.replacen(REST, &format!("{mark}{note}</note>"), 1)
        } else {
            notes.to_owned()
        };
        let tempo = if markings { TEMPO } else { "" };
        list.push_str(&format!(
            "<score-part id=\"g{index}\"><part-name>Guitar</part-name></score-part>"
        ));
        body.push_str(&format!(
            "<part id=\"g{index}\">{setup}</attributes>{tempo}{mark}{notes}</part>"
        ));
    }
    let xml = format!(
        "<score-partwise version=\"4.0\"><part-list>{list}</part-list>{body}</score-partwise>"
    );
    let mut wire =
        serde_json::to_value(parse_xml_or_mxl("original.musicxml", xml.as_bytes())).unwrap();
    wire["report"]["source"]["format"] = json!("gp7");
    wire["report"]["source"]["version"] = json!("7.2");
    wire["gp_qualification"] = json!({
        "format": "gp7",
        "opening_quarter_bpm": markings.then_some(90),
        "dynamics": markings.then_some(("F", 1)),
        "additional_dynamics": (1..parts).map(|index| {
            markings.then_some(if index == 1 { ("P", 2) } else { ("F", 1) })
        }).collect::<Vec<_>>(),
        "final_trailing_gap": false,
    });
    for part in wire["score"]["parts"].as_array_mut().unwrap() {
        for (index, event) in part["staves"][0]["voices"]["1"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            for note in event["notes"].as_array_mut().unwrap() {
                note["location"]["element"] = json!(index + 1);
            }
        }
    }
    wire
}

fn prepare(wire: Json) -> Prepared {
    serde_json::from_value::<Candidate>(wire).unwrap().prepare()
}

fn has(result: &Prepared, code: &str) -> bool {
    result
        .report
        .diagnostics
        .iter()
        .any(|issue| issue.code == code)
}

#[test]
fn contrasting_secondary_key_is_review_only() {
    let wire = envelope(2, false);
    assert!(prepare(wire.clone()).report.editable);

    let mut conflicting = wire;
    let fifths = &mut conflicting["score"]["parts"][1]["staves"][0]["keys"][0][1];
    assert_eq!(*fifths, json!(1));
    *fifths = json!(0);
    let result = prepare(conflicting);
    assert!(!result.report.editable, "{:?}", result.report);
    assert!(has(&result, "partDisplay"));
    let project = result.project.unwrap();
    let measure = project.timeline().measures()[0].id();
    for (part, fifths) in project.score().unwrap().parts().iter().zip([1, 0]) {
        assert_eq!(
            project
                .written_key_at(part.staves()[0].id(), measure)
                .unwrap()
                .fifths(),
            fifths
        );
    }
}

#[test]
fn multipart_key_change_requires_an_ordered_key_at_every_bar() {
    let mut wire = envelope(2, false);
    let mut second_bar = wire["score"]["bars"][0].clone();
    second_bar["number"] = json!("2");
    wire["score"]["bars"]
        .as_array_mut()
        .unwrap()
        .push(second_bar);
    for part in wire["score"]["parts"].as_array_mut().unwrap() {
        let staff = &mut part["staves"][0];
        staff["keys"].as_array_mut().unwrap().push(json!([1, -2]));
        let events = staff["voices"]["1"].as_array_mut().unwrap();
        let last_rest = events.last().unwrap().clone();
        events.extend((0..4).map(|onset| {
            let mut rest = last_rest.clone();
            rest["bar"] = json!(1);
            rest["onset"] = json!([onset, 1]);
            rest
        }));
    }

    let result = prepare(wire.clone());
    assert!(result.report.editable, "{:?}", result.report);
    let project = result.project.unwrap();
    for part in project.score().unwrap().parts() {
        for (measure, fifths) in project.timeline().measures().iter().zip([1, -2]) {
            assert_eq!(
                project
                    .written_key_at(part.staves()[0].id(), measure.id())
                    .unwrap()
                    .fifths(),
                fifths
            );
        }
    }

    for (case, keys) in [
        ("missing", json!([[0, 1]])),
        ("duplicate", json!([[0, 1], [0, -2]])),
        ("reordered", json!([[1, -2], [0, 1]])),
    ] {
        let mut modified = wire.clone();
        for part in modified["score"]["parts"].as_array_mut().unwrap() {
            part["staves"][0]["keys"] = keys.clone();
        }
        let result = prepare(modified);
        assert!(!result.report.editable, "{case}: {:?}", result.report);
        assert!(has(&result, "partDisplay"), "{case}: {:?}", result.report);
    }
}

#[test]
fn single_guitar_still_allows_an_implicit_key() {
    let mut wire = envelope(1, false);
    wire["score"]["parts"][0]["staves"][0]["keys"] = json!([]);
    assert!(prepare(wire).report.editable);
}

#[test]
fn reconstructed_duo_grants_only_matched_per_track_performance_permissions() {
    let wire = envelope(2, true);
    for (format, version) in [("gp7", "7.2"), ("gp8", "8.1.4")] {
        let mut wire = wire.clone();
        wire["report"]["source"]["format"] = json!(format);
        wire["report"]["source"]["version"] = json!(version);
        wire["gp_qualification"]["format"] = json!(format);
        let result = prepare(wire);
        assert!(result.report.editable, "{:?}", result.report);
        let project = result.project.unwrap();
        assert!(project.timeline().written_tempos().is_empty());
        assert_eq!(
            project.timeline().tempo().changes()[0]
                .mark()
                .quarters_per_minute(),
            Rational::new(90, 1).unwrap()
        );
        assert_eq!(
            project
                .score()
                .unwrap()
                .parts()
                .iter()
                .map(|part| {
                    part.staves()[0]
                        .dynamics()
                        .iter()
                        .map(|mark| mark.dynamic())
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>(),
            [vec![Dynamic::F], vec![Dynamic::P, Dynamic::P]]
        );
        assert_eq!(
            result
                .report
                .diagnostics
                .iter()
                .filter(|item| item.code == "gpDynamicsAppearance")
                .map(|item| item.location.unwrap().part)
                .collect::<Vec<_>>(),
            [1, 2]
        );
        let notes = project.describe_notes().collect::<Vec<_>>();
        assert_eq!(notes.len(), 3);
        for ((location, note), (part, beat)) in
            result
                .associations
                .iter()
                .zip(&notes)
                .zip([(1, 1), (2, 1), (2, 2)])
        {
            assert_eq!(
                location.location,
                Location {
                    part,
                    staff: 1,
                    voice: 1,
                    measure: 1,
                    element: beat
                }
            );
            assert_eq!(location.note, note.note);
            assert_eq!(note.midi(), Some(64));
        }
        let ids = result
            .associations
            .iter()
            .map(|item| item.note)
            .collect::<HashSet<_>>();
        assert_eq!(ids.len(), 3);
    }
}

#[test]
fn reconstructed_duo_refuses_a_mismatched_opening_rate_or_secondary_dynamic() {
    let wire = envelope(2, true);
    for (path, value) in [
        ("/gp_qualification/opening_quarter_bpm", json!(91)),
        ("/gp_qualification/additional_dynamics", json!([null])),
        ("/gp_qualification/additional_dynamics", json!([["F", 2]])),
        ("/gp_qualification/additional_dynamics", json!([["P", 1]])),
        ("/score/parts/1/staves/0/dynamics/1/3", json!("Mf")),
        ("/score/parts/1/staves/0/dynamics/1/2", json!(1)),
        ("/score/parts/1/staves/0/dynamics/1/1", json!([3, 1])),
    ] {
        let mut modified = wire.clone();
        *modified.pointer_mut(path).unwrap() = value;
        let result = prepare(modified);
        assert!(!result.report.editable, "{path}: {:?}", result.report);
        assert!(has(&result, "partDisplay"));
        assert!(has(&result, "tempoDisplay"));
        assert!(has(&result, "dynamicDisplay"));
        assert!(!has(&result, "gpTempoAppearance"));
        assert!(!has(&result, "gpDynamicsAppearance"));
        assert_eq!(result.project.unwrap().timeline().written_tempos().len(), 1);
    }

    let mut unplayable = wire;
    unplayable["score"]["parts"][1]["staves"][0]["voices"]["1"][1]["notes"][0]["stop"]["fret"] =
        json!(2);
    let result = prepare(unplayable);
    assert!(!result.report.editable);
    assert!(has(&result, "fingeringConflict"));
    assert!(has(&result, "tempoDisplay"));
    assert!(has(&result, "dynamicDisplay"));
    assert!(!has(&result, "gpTempoAppearance"));
}

#[test]
fn wrong_track_setup_or_association_blocks_editing() {
    let wire = envelope(2, false);
    for (path, value) in [
        ("/score/parts/1/capo", json!(1)),
        ("/score/parts/1/transpose", json!([0, 0])),
        ("/score/parts/1/staves/0/clefs/0/2", json!("Treble")),
        (
            "/score/parts/1/staves/0/voices/1/1/notes/0/location/part",
            json!(1),
        ),
        (
            "/score/parts/1/staves/0/voices/1/1/notes/0/location/staff",
            json!(2),
        ),
        (
            "/score/parts/1/staves/0/voices/1/1/notes/0/location/voice",
            json!(2),
        ),
        (
            "/score/parts/1/staves/0/voices/1/1/notes/0/location/measure",
            json!(2),
        ),
        (
            "/score/parts/1/staves/0/voices/1/1/notes/0/location/element",
            json!(1),
        ),
    ] {
        let mut modified = wire.clone();
        *modified.pointer_mut(path).unwrap() = value;
        let result = prepare(modified);
        assert!(!result.report.editable, "{path}: {:?}", result.report);
        assert!(has(&result, "partDisplay"));
    }
    let mut broken = wire.clone();
    broken["score"]["parts"][1]["staves"][0]["voices"]["1"][3]["length"] = json!([2, 1]);
    let result = prepare(broken);
    assert!(result.project.is_none());
    assert!(has(&result, "rhythmMismatch"));

    let mut incomplete = wire.clone();
    incomplete["score"]["parts"][1]["staves"][0]["voices"]["1"]
        .as_array_mut()
        .unwrap()
        .pop()
        .unwrap();
    let result = prepare(incomplete);
    assert!(!result.report.editable);
    assert!(has(&result, "incompleteRhythm"));
    assert!(result.project.is_some());
}

#[test]
fn multipart_track_count_version_and_report_gate_editability() {
    for count in [2, 3, 8, 9] {
        let result = prepare(envelope(count, false));
        assert_eq!(result.report.editable, count <= 8, "{:?}", result.report);
        assert_eq!(
            result.project.unwrap().score().unwrap().parts().len(),
            count
        );
    }
    let wire = envelope(2, false);
    for (path, value) in [
        ("/gp_qualification/additional_dynamics", json!([])),
        ("/gp_qualification/additional_dynamics", json!([null, null])),
        ("/gp_qualification/final_trailing_gap", json!(true)),
        ("/report/source/version", Json::Null),
        ("/report/source/version", json!("")),
        ("/report/source/version", json!("8.1")),
        ("/report/source/version", json!("7..1")),
        ("/report/source/format", json!("gpFamily")),
    ] {
        let mut modified = wire.clone();
        *modified.pointer_mut(path).unwrap() = value;
        let result = prepare(modified);
        assert!(!result.report.editable, "{path}: {:?}", result.report);
        assert!(has(&result, "partDisplay"));
    }
    for (format, version) in [
        ("gp5", "5.10"),
        ("gp6", "6"),
        ("gpFamily", "8"),
        ("musicXml", "4.0"),
        ("mxl", "4.0"),
    ] {
        let mut modified = wire.clone();
        modified["report"]["source"]["format"] = json!(format);
        modified["report"]["source"]["version"] = json!(version);
        modified["gp_qualification"]["format"] = json!(format);
        let result = prepare(modified);
        assert!(!result.report.editable, "{format}: {:?}", result.report);
        assert!(has(&result, "partDisplay"));
    }
    let mut source_refused = envelope(2, true);
    let report = &mut source_refused["report"];
    report["editable"] = json!(false);
    report["losses"] = json!(1);
    report["diagnostics"] = json!([{
        "severity": "loss", "code": "gpProfile", "message": "Unsupported source technique.",
        "location": null, "reviewOnlyCause": true
    }]);
    let result = prepare(source_refused);
    assert!(!result.report.editable);
    assert_eq!(result.report.diagnostics[0].code, "gpProfile");
    assert!(has(&result, "tempoDisplay"));
    assert!(has(&result, "dynamicDisplay"));
}

#[test]
fn multipart_needs_positive_proof_even_when_there_are_no_markings_to_drop() {
    let wire = envelope(2, false);
    assert!(prepare(wire.clone()).report.editable);
    let mut absent = wire.clone();
    absent.as_object_mut().unwrap().remove("gp_qualification");
    let result = prepare(absent);
    assert!(!result.report.editable);
    assert!(has(&result, "partDisplay"));
    assert!(result.project.is_some());

    let mut missing_slot = wire;
    missing_slot["gp_qualification"]
        .as_object_mut()
        .unwrap()
        .remove("additional_dynamics");
    let result = prepare(missing_slot);
    assert!(!result.report.editable);
    assert!(has(&result, "partDisplay"));

    let mut mixed = envelope(3, true);
    mixed["score"]["parts"][2]["staves"][0]["dynamics"] = json!([]);
    mixed["gp_qualification"]["additional_dynamics"][1] = Json::Null;
    assert!(prepare(mixed).report.editable);
}

#[cfg(target_os = "linux")]
mod worker {
    use std::io::{Cursor, Read, Write};
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use librecompose_desktop_session::{Host, import::CANDIDATE_LIMIT};
    use zip::write::SimpleFileOptions;

    use super::*;

    const DUO: &[u8] = include_bytes!("../../../../tests/fixtures/import/tracks/duo.gp");
    const SCORE: &str = "Content/score.gpif";

    fn authored_gpif() -> String {
        let mut archive = zip::ZipArchive::new(Cursor::new(DUO)).unwrap();
        let mut source = String::new();
        archive
            .by_name(SCORE)
            .unwrap()
            .read_to_string(&mut source)
            .unwrap();
        source
    }

    fn archive(source: &str) -> Vec<u8> {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [("VERSION", b"7.0".as_slice()), (SCORE, source.as_bytes())] {
            archive
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(data).unwrap();
        }
        archive.finish().unwrap().into_inner()
    }

    #[test]
    fn supplied_worker_dynamics_slots_are_projected_in_master_order() {
        let source = authored_gpif()
            .replace(
                "</MasterTrack>",
                "<Automations><Automation><Type>Tempo</Type><Linear>false</Linear><Bar>0</Bar><Position>0</Position><Visible>true</Visible><Value>90 2</Value></Automation></Automations></MasterTrack>",
            )
            .replace("<Beats>0 0 2 3</Beats>", "<Beats>4 4 2 3</Beats>")
            .replace(
                "<Notes>0</Notes></Beat>",
                "<Notes>0</Notes><Dynamic>F</Dynamic></Beat><Beat id=\"4\"><Rhythm ref=\"0\"/><Notes>0</Notes><Dynamic>P</Dynamic></Beat>",
            );
        let input = archive(&source);
        let mut child = Command::new("/usr/bin/prlimit")
            .args(["--as=1073741824", "--cpu=8", "--"])
            .arg(env!("CARGO_BIN_EXE_import-worker"))
            .arg("fixture.gp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&input).unwrap();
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
        let wire: Json = serde_json::from_slice(&output).unwrap();
        assert_eq!(
            wire["gp_qualification"]["dynamics"],
            json!(["F", 1]),
            "{}",
            wire["report"]
        );
        assert_eq!(
            wire["gp_qualification"]["additional_dynamics"],
            json!([["P", 2]])
        );
        assert_eq!(wire["gp_qualification"]["opening_quarter_bpm"], json!(90));
        assert!(prepare(wire.clone()).report.editable);

        let mut tampered = wire;
        tampered["gp_qualification"]["additional_dynamics"][0][0] = json!("F");
        let result = prepare(tampered);
        assert!(!result.report.editable);
        assert!(has(&result, "partDisplay"));
        assert!(has(&result, "dynamicDisplay"));
    }

    #[test]
    fn refused_multipart_acceptance_preserves_an_edited_session() {
        let input = archive(&authored_gpif().replace(
            "<GPVersion>8.1.4</GPVersion>",
            "<Encoding><EncodingDescription>GP8</EncodingDescription></Encoding>",
        ));
        let mut host = Host::default();
        let mut call = |request: Json| {
            serde_json::from_str::<Json>(&host.answer(&request.to_string())).unwrap()
        };
        let page = json!({"first":1,"count":1,"step":{"base":"quarter","dots":0},"staff":null,"voice":1,"caret":null});
        let opened = call(json!({"call":"open","score":"guitar","page":page}))["ok"].clone();
        let session = &opened["score"]["session"];
        let edited = call(json!({
            "call":"submit","page":page,
            "intent":{
                "session":session, "expected":opened["score"]["revision"],
                "operation":"00000000000000000000000000000001",
                "action":{"do":"edit","edits":[{
                    "do":"insertFret",
                    "at":{"staff":opened["staff"],"voice":1,"measure":opened["score"]["measures"][0]["measure"],"onset":"0"},
                    "value":{"base":"quarter","dots":0,"tuplet":null},"stop":{"string":1,"fret":0}
                }]}
            }
        }))["ok"]["page"].clone();
        assert_eq!(edited["canUndo"], true);
        let started = call(json!({
            "call":"importStart","session":session,"revision":edited["score"]["revision"],
            "generation":"1","name":"fixture.gp","size":input.len()
        }));
        let token = &started["ok"]["token"];
        assert!(token.is_string(), "{started}");
        let chunk = call(
            json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(input)}),
        );
        assert!(chunk.get("ok").is_some(), "{chunk}");
        let finished = call(json!({"call":"importFinish","token":token}));
        assert!(finished.get("ok").is_some(), "{finished}");
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            let status = call(json!({"call":"importStatus","token":token}));
            match status["ok"]["state"].as_str() {
                Some("review") => {
                    assert_eq!(status["ok"]["report"]["editable"], false, "{status}");
                    break;
                }
                Some("parsing") if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(5))
                }
                _ => panic!("Expected an import review, got {status}"),
            }
        }
        let refused = call(
            json!({"call":"importAccept","token":token,"operation":"00000000000000000000000000000002"}),
        );
        assert_eq!(refused["error"]["reason"], "importNotEditable", "{refused}");
        let after = call(json!({"call":"read","session":session,"page":page}));
        assert_eq!(after["ok"], edited);
    }
}
use std::collections::HashSet;
