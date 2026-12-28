#![cfg(target_os = "linux")]

use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::{
    Host,
    import::{CANDIDATE_LIMIT, Candidate, Diagnostic, Location, Prepared, Severity, SourceFormat},
};
use librecompose_project_core::{Dynamic, Rational};
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;

const SINGLE: &[u8] =
    include_bytes!("../../../../tests/fixtures/import/s1-guitar-synthetic-tempo.gp");
const DUO: &[u8] = include_bytes!("../../../../tests/fixtures/import/tracks/duo.gp");
const SCORE: &str = "Content/score.gpif";

fn gpif(input: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(input)).unwrap();
    let mut xml = String::new();
    zip.by_name(SCORE)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn beat(xml: &str, id: u8, added: &str) -> String {
    let start = xml.find(&format!("<Beat id=\"{id}\">")).unwrap();
    let mut edited = xml.to_owned();
    edited.insert_str(start + xml[start..].find("</Beat>").unwrap(), added);
    edited
}

fn single() -> String {
    let xml = gpif(SINGLE).replace("<GPIF>", "<GPIF><GPVersion>7</GPVersion>");
    beat(
        &beat(&xml, 0, "<Dynamic>F</Dynamic>"),
        1,
        "<Dynamic>F</Dynamic>",
    )
}

fn changed_rest(xml: &str) -> String {
    xml.replacen(
        "<Beat id=\"1\"><Rhythm ref=\"0\" /><Dynamic>F</Dynamic>",
        "<Beat id=\"1\"><Rhythm ref=\"0\" /><Dynamic>P</Dynamic>",
        1,
    )
}

fn package(xml: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [("VERSION", b"7.0".as_slice()), (SCORE, xml.as_bytes())] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn worker(bytes: &[u8]) -> Value {
    let mut child = Command::new("/usr/bin/prlimit")
        .args(["--as=1073741824", "--cpu=8", "--"])
        .arg(env!("CARGO_BIN_EXE_import-worker"))
        .arg("fixture.gp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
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

fn prepare(wire: Value) -> Prepared {
    serde_json::from_value::<Candidate>(wire).unwrap().prepare()
}

fn parse(xml: &str) -> Prepared {
    prepare(worker(&package(xml)))
}

fn cause(result: &Prepared) -> &Diagnostic {
    assert!(!result.report.editable, "{:?}", result.report);
    assert_eq!(result.report.fatal, 0, "{:?}", result.report);
    assert!(result.project.is_some());
    let first = &result.report.diagnostics[0];
    assert!(first.review_only_cause);
    assert_eq!(first.severity, Severity::Loss);
    first
}

fn at_beat(part: u16, element: u32) -> Location {
    Location {
        part,
        staff: 1,
        voice: 1,
        measure: 1,
        element,
    }
}

fn expect(first: &Diagnostic, code: &str, message: &str, location: Location) {
    assert_eq!(first.code, code, "{first:?}");
    assert!(first.message.contains(message), "{first:?}");
    assert_eq!(first.location, Some(location));
}

fn dynamics(result: &Prepared) -> Vec<Dynamic> {
    result.project.as_ref().unwrap().score().unwrap().parts()[0].staves()[0]
        .dynamics()
        .iter()
        .map(|mark| mark.dynamic())
        .collect()
}

#[test]
fn explicit_gp7_changes_survive_on_attacks_and_a_written_rest() {
    let source = beat(
        &changed_rest(&single()),
        2,
        "<Dynamic>MF</Dynamic><Notes>0</Notes>",
    );
    let result = parse(&source);
    assert!(result.report.editable, "{:?}", result.report);
    assert_eq!(dynamics(&result), [Dynamic::F, Dynamic::P, Dynamic::Mf]);
    assert_eq!(result.project.unwrap().describe_notes().count(), 2);
}

#[test]
fn a_changed_rest_is_editable_in_gp7_and_remains_review_only_in_gp8() {
    let uniform = package(&single());
    let changed = package(&changed_rest(&single()));

    let valid_wire = worker(&uniform);
    assert!(valid_wire["gp_qualification"].is_object());
    let valid = prepare(valid_wire.clone());
    assert!(valid.report.editable, "{:?}", valid.report);
    assert_eq!(valid.report.source.format, SourceFormat::Gp7);
    assert_eq!(valid.report.source.version.as_deref(), Some("7"));
    assert_eq!(dynamics(&valid), [Dynamic::F, Dynamic::F]);
    let valid_project = valid.project.unwrap();
    assert_eq!(
        valid_project.timeline().tempo().changes()[0]
            .mark()
            .quarters_per_minute(),
        Rational::new(90, 1).unwrap()
    );

    let mut unproved = valid_wire;
    unproved.as_object_mut().unwrap().remove("gp_qualification");
    assert_eq!(cause(&prepare(unproved)).code, "tempoDisplay");

    let changed_wire = worker(&changed);
    assert!(changed_wire["gp_qualification"]["changing_dynamics"].is_object());
    let qualified = prepare(changed_wire);
    assert!(qualified.report.editable, "{:?}", qualified.report);
    assert_eq!(dynamics(&qualified), [Dynamic::F, Dynamic::P]);
    let project = qualified.project.unwrap();
    assert_eq!(project.describe_notes().count(), 1);
    assert!(project.timeline().written_tempos().is_empty());
    assert_eq!(
        project.timeline().tempo().changes()[0]
            .mark()
            .quarters_per_minute(),
        Rational::new(90, 1).unwrap()
    );

    let unidentified = parse(&changed_rest(&single()).replace("<GPVersion>7</GPVersion>", ""));
    assert_eq!(unidentified.report.source.format, SourceFormat::GpFamily);
    assert_eq!(cause(&unidentified).code, "tempoDisplay");

    let gp8 = package(
        &changed_rest(&single()).replace("<GPVersion>7</GPVersion>", "<GPVersion>8</GPVersion>"),
    );
    let blocked_wire = worker(&gp8);
    assert!(blocked_wire["gp_qualification"].is_null());
    let blocked = prepare(blocked_wire);
    expect(cause(&blocked), "gpDynamic", "rest changes", at_beat(1, 2));
    assert_eq!(dynamics(&blocked), [Dynamic::F, Dynamic::P]);
    let blocked_project = blocked.project.unwrap();
    let tempo = blocked_project.timeline().written_tempos();
    assert_eq!(tempo.len(), 1);
    assert_eq!(tempo[0].position().offset().value(), Rational::ZERO);
    assert_eq!(
        tempo[0].mark().quarters_per_minute(),
        Rational::new(90, 1).unwrap()
    );
    host_review(&gp8, Some("gpDynamic"));
    host_review(&changed, None);
    host_review(&uniform, None);
}

fn host_review(bytes: &[u8], refusal: Option<&str>) {
    let mut host = Host::default();
    let mut call =
        |request: Value| serde_json::from_str::<Value>(&host.answer(&request.to_string())).unwrap();
    let page = json!({"first":1,"count":1,"step":{"base":"quarter","dots":0},"staff":null,"voice":1,"caret":null});
    let current = call(json!({"call":"open","score":"guitar","page":page}))["ok"].clone();
    assert!(current.is_object());
    let session = &current["score"]["session"];
    let revision = &current["score"]["revision"];
    let token = call(json!({
        "call":"importStart","session":session,"revision":revision,
        "generation":"1","name":"fixture.gp","size":bytes.len()
    }))["ok"]["token"]
        .clone();
    assert!(token.is_string());
    assert!(
        call(json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(bytes)}))
            .get("ok")
            .is_some()
    );
    assert!(
        call(json!({"call":"importFinish","token":token}))
            .get("ok")
            .is_some()
    );
    let deadline = Instant::now() + Duration::from_secs(12);
    let review = loop {
        let status = call(json!({"call":"importStatus","token":token}));
        match status["ok"]["state"].as_str() {
            Some("review") => break status["ok"]["report"].clone(),
            Some("parsing") if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            _ => panic!("Expected an import review, got {status}"),
        }
    };
    assert_eq!(review["fatal"], 0);
    assert_eq!(review["editable"], refusal.is_none());
    let accepted =
        call(json!({"call":"importAccept","token":token,"operation":format!("{:032x}", 1)}));
    if let Some(code) = refusal {
        assert_eq!(review["diagnostics"][0]["code"], code);
        assert_eq!(
            accepted["error"]["reason"], "importNotEditable",
            "{accepted}"
        );
        assert_eq!(
            call(json!({"call":"read","session":session,"page":page}))["ok"],
            current
        );
    } else {
        assert!(accepted.get("ok").is_some(), "{accepted}");
    }
}

#[test]
fn missing_dynamics_are_attributed_to_the_first_unmarked_sounded_beat_in_its_part() {
    let xml = gpif(DUO).replace("<Beats>0 0 2 3</Beats>", "<Beats>0 2 2 3</Beats>");
    let second_part = beat(
        &beat(&xml, 0, "<Dynamic>F</Dynamic>"),
        2,
        "<Notes>0</Notes>",
    );
    let xml = second_part.replace("<Beats>0 1 2 3</Beats>", "<Beats>0 1 1 3</Beats>");
    let blocked = parse(&xml);
    expect(
        cause(&blocked),
        "gpDynamic",
        "has no dynamic",
        at_beat(2, 2),
    );
    assert_eq!(
        blocked
            .report
            .diagnostics
            .iter()
            .filter(|item| item.code == "gpDynamic")
            .count(),
        1
    );
    let uniform = parse(&beat(&xml, 2, "<Dynamic>F</Dynamic>"));
    assert!(uniform.report.editable, "{:?}", uniform.report);
}

#[test]
fn tempo_changes_and_nonopening_placement_have_conductor_locations() {
    let xml = single();
    let location = Location {
        measure: 1,
        ..Location::default()
    };
    let later = "<Automation><Type>Tempo</Type><Linear>false</Linear><Bar>0</Bar><Position>0.5</Position><Value>137 2</Value></Automation>";
    let multiple = xml.replace("</Automations>", &format!("{later}</Automations>"));
    let changed = parse(&multiple);
    expect(cause(&changed), "gpTempo", "additional tempo", location);
    let project = changed.project.unwrap();
    let marks = project.timeline().written_tempos();
    assert_eq!(marks.len(), 2);
    assert_eq!(
        marks[1].position().offset().value(),
        Rational::new(2, 1).unwrap()
    );
    assert_eq!(
        marks[1].mark().quarters_per_minute(),
        Rational::new(137, 1).unwrap()
    );

    let delayed = parse(&xml.replace("<Position>0</Position>", "<Position>0.5</Position>"));
    expect(
        cause(&delayed),
        "gpTempo",
        "start of the first bar",
        location,
    );
    let both = parse(&changed_rest(&multiple));
    expect(cause(&both), "gpTempo", "additional tempo", location);
    expect(
        &both.report.diagnostics[1],
        "gpDynamic",
        "rest changes",
        at_beat(1, 2),
    );
}

#[test]
fn independent_technique_keeps_priority_and_supported_marks_do_not_take_it() {
    let changed = changed_rest(&single());
    let vibrato = parse(&changed.replace(
        "</Properties></Note>",
        "</Properties><Vibrato>Wide</Vibrato></Note>",
    ));
    expect(cause(&vibrato), "gpVibrato", "vibrato", at_beat(1, 1));
    expect(
        vibrato
            .report
            .diagnostics
            .iter()
            .find(|item| item.code == "gpDynamic")
            .unwrap(),
        "gpDynamic",
        "rest changes",
        at_beat(1, 2),
    );

    for (note_end, code, preview_code) in [
        (
            "</Properties><LetRing/></Note>",
            "gpLetRing",
            "gpLetRingPreview",
        ),
        (
            "<Property name=\"PalmMuted\"><Enable/></Property></Properties></Note>",
            "gpPalmMute",
            "gpPalmMutePreview",
        ),
    ] {
        let with_mark = changed.replace("</Properties></Note>", note_end);
        let admitted = parse(&with_mark);
        assert!(admitted.report.editable, "{:?}", admitted.report);
        let preview = admitted
            .report
            .diagnostics
            .iter()
            .find(|item| item.code == preview_code)
            .unwrap();
        assert_eq!(preview.location, Some(at_beat(1, 1)));

        let missing = beat(&with_mark, 2, "<Notes>0</Notes>");
        let marked = parse(&missing);
        expect(cause(&marked), "gpDynamic", "has no dynamic", at_beat(1, 3));
        let losses: Vec<_> = marked
            .report
            .diagnostics
            .iter()
            .filter(|item| item.code == code)
            .collect();
        assert_eq!(losses.len(), 1);
        assert_eq!(losses[0].location, Some(at_beat(1, 1)));
        assert!(
            marked
                .report
                .diagnostics
                .iter()
                .all(|item| item.code != preview_code)
        );
    }
}

#[test]
fn absent_extra_and_reused_voices_have_distinct_fatal_messages() {
    let xml = single();
    for (source, part, message) in [
        (
            xml.replace("<Voices>0 -1 -1 -1", "<Voices>-1 -1 -1 -1"),
            1,
            "has no first voice",
        ),
        (
            xml.replace("<Voices>0 -1 -1 -1", "<Voices>0 0 -1 -1"),
            1,
            "additional voice",
        ),
        (
            gpif(DUO).replace("<Voices>11 -1 -1 -1", "<Voices>10 -1 -1 -1"),
            2,
            "reuses the first voice",
        ),
    ] {
        let result = parse(&source);
        assert!(!result.report.editable);
        assert!(result.project.is_none());
        assert_eq!(result.report.fatal, 1);
        let fatal = &result.report.diagnostics[0];
        assert_eq!(fatal.severity, Severity::Fatal);
        assert!(!fatal.review_only_cause);
        expect(
            fatal,
            "gpVoice",
            message,
            Location {
                part,
                staff: 1,
                measure: 1,
                ..Location::default()
            },
        );
    }
}

#[test]
fn brush_and_pick_stroke_name_the_blocking_effect_at_its_beat() {
    let xml = single();
    for (field, name) in [("Brush", "brush"), ("PickStroke", "pick stroke")] {
        let with_effect = |direction: &str| {
            beat(
                &xml,
                0,
                &format!(
                    "<Properties><Property name=\"{field}\"><Direction>{direction}</Direction></Property></Properties>"
                ),
            )
        };
        let known = parse(&with_effect("Up"));
        expect(cause(&known), "gpProfile", name, at_beat(1, 1));
        assert_eq!(known.project.unwrap().describe_notes().count(), 1);

        let unknown = parse(&with_effect("private-value"));
        assert_eq!(cause(&unknown).code, "gpProfile");
        assert!(!cause(&unknown).message.contains(name));
        assert!(!cause(&unknown).message.contains("private-value"));
    }
}

#[test]
fn truthful_structural_review_with_mixed_marks_cannot_replace_the_session() {
    let xml = gpif(include_bytes!(
        "../../../../tests/fixtures/import/palm-mute/mixed.gp"
    ));
    for (source, code) in [
        (
            xml.replace(
                "</MasterBar>",
                r#"<Repeat start="true" end="true" count="2"/></MasterBar>"#,
            ),
            "repeatDisplay",
        ),
        (
            xml.replace("<Time>4/4</Time>", "<Time>5/4</Time>"),
            "incompleteRhythm",
        ),
    ] {
        host_review(&package(&source), Some(code));
    }
}

#[test]
fn duo_repeat_review_cannot_replace_the_session() {
    let repeated = gpif(DUO).replace(
        "</MasterBar>",
        r#"<Repeat start="true" end="true" count="2"/></MasterBar>"#,
    );
    let muted = repeated.replacen(
        "</Properties></Note>",
        "<Property name=\"PalmMuted\"><Enable/></Property></Properties></Note>",
        1,
    );
    for xml in [repeated, muted] {
        host_review(&package(&xml), Some("repeatDisplay"));
    }
}
