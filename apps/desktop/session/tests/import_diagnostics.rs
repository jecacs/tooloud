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
const LEVELS: &[u8] =
    include_bytes!("../../../../tests/fixtures/import/dynamics/explicit-levels.gp");
const PLAIN: &[u8] = include_bytes!("../../../../tests/fixtures/import/s1-guitar-synthetic.gp");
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
    define(xml, "Beat", id, added)
}

fn note(xml: &str, id: u8, added: &str) -> String {
    define(xml, "Note", id, added)
}

fn define(xml: &str, element: &str, id: u8, added: &str) -> String {
    let start = xml.find(&format!("<{element} id=\"{id}\">")).unwrap();
    let end = xml[start..].find(&format!("</{element}>")).unwrap();
    let mut edited = xml.to_owned();
    edited.insert_str(start + end, added);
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
    archive(xml, SimpleFileOptions::default())
}

fn stored(xml: &str) -> Vec<u8> {
    let options = SimpleFileOptions::default();
    archive(
        xml,
        options.compression_method(zip::CompressionMethod::Stored),
    )
}

fn archive(xml: &str, options: SimpleFileOptions) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [("VERSION", b"7.0".as_slice()), (SCORE, xml.as_bytes())] {
        zip.start_file(name, options).unwrap();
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

/// Reviews a file over a score that already holds one undoable edit. Returns
/// the report of a refused file or the opened page of an accepted one.
fn host_review(bytes: &[u8], refusal: Option<&str>) -> Value {
    let mut host = Host::default();
    let mut call =
        |request: Value| serde_json::from_str::<Value>(&host.answer(&request.to_string())).unwrap();
    let page = json!({"first":1,"count":1,"step":{"base":"quarter","dots":0},"staff":null,"voice":1,"caret":null});
    let opened = call(json!({"call":"open","score":"guitar","page":page}))["ok"].clone();
    assert!(opened.is_object());
    let session = &opened["score"]["session"];
    let submit = |revision: &Value, operation: u8, action: Value| {
        json!({"call":"submit","page":page,"intent":{
            "session":session,"expected":revision,
            "operation":format!("{operation:032x}"),"action":action
        }})
    };
    let at = json!({
        "staff":opened["staff"],"voice":1,
        "measure":opened["score"]["measures"][0]["measure"],"onset":"0"
    });
    let edited = call(submit(
        &opened["score"]["revision"],
        1,
        json!({"do":"edit","edits":[{
            "do":"insertFret","at":at,"value":{"base":"quarter","dots":0},
            "stop":{"string":1,"fret":5}
        }]}),
    ));
    assert_eq!(edited["ok"]["reply"]["result"], "done", "{edited}");
    let read = json!({"call":"read","session":session,"page":page});
    let current = call(read.clone())["ok"].clone();
    assert_eq!(current["canUndo"], true);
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
    let accept = |operation: u8| json!({"call":"importAccept","token":token,"operation":format!("{operation:032x}")});
    let accepted = call(accept(2));
    if let Some(code) = refusal {
        assert_eq!(review["diagnostics"][0]["code"], code);
        assert_eq!(
            accepted["error"]["reason"], "importNotEditable",
            "{accepted}"
        );
        assert_eq!(call(read.clone())["ok"], current);
        let cancelled = call(json!({"call":"importCancel","token":token}));
        assert!(cancelled.get("ok").is_some(), "{cancelled}");
        for late in [json!({"call":"importStatus","token":token}), accept(3)] {
            assert_eq!(call(late)["error"]["reason"], "staleImport");
        }
        assert_eq!(call(read)["ok"], current);
        let undone = call(submit(revision, 4, json!({"do":"undo"})))["ok"].clone();
        assert_eq!(undone["reply"]["result"], "done", "{undone}");
        assert_eq!(undone["page"]["score"]["parts"], opened["score"]["parts"]);
        assert_eq!(undone["page"]["canUndo"], false);
        assert_eq!(undone["page"]["canRedo"], true);
        review
    } else {
        assert!(accepted.get("ok").is_some(), "{accepted}");
        accepted["ok"]["page"].clone()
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
    let vibrato = parse(&outside_vibrato_meter(&changed).replace(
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
    for (source, part, voice, message) in [
        (
            xml.replace("<Voices>0 -1 -1 -1", "<Voices>-1 -1 -1 -1"),
            1,
            0,
            "has no first voice",
        ),
        (
            xml.replace("<Voices>0 -1 -1 -1", "<Voices>0 0 -1 -1"),
            1,
            2,
            "A paired GP staff bar reuses a voice definition.",
        ),
        (
            xml.replace("<Voices>0 -1 -1 -1", "<Voices>0 -1 0 -1"),
            1,
            0,
            "additional voice",
        ),
        (
            gpif(DUO).replace("<Voices>11 -1 -1 -1", "<Voices>10 -1 -1 -1"),
            2,
            0,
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
                voice,
                measure: 1,
                ..Location::default()
            },
        );
    }
}

#[test]
fn brush_and_pick_stroke_name_the_blocking_effect_at_its_beat() {
    let xml = single();
    // Brush remains unsupported on an attack. Pick stroke remains unsupported on a rest.
    for (field, name, definition, location) in [
        ("Brush", "brush", 0, at_beat(1, 1)),
        ("PickStroke", "pick stroke", 1, at_beat(1, 2)),
    ] {
        let with_effect = |direction: &str| {
            beat(
                &xml,
                definition,
                &format!(
                    "<Properties><Property name=\"{field}\"><Direction>{direction}</Direction></Property></Properties>"
                ),
            )
        };
        let known = parse(&with_effect("Up"));
        expect(cause(&known), "gpProfile", name, location);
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

/// The two open E strings of the changing-level exercise, here at one written
/// level and without its palm mute. The high string sounds again on beat 3.
fn open_strings() -> String {
    gpif(LEVELS)
        .replace("<Property name=\"PalmMuted\"><Enable /></Property>", "")
        .replace("<Dynamic>P</Dynamic>", "<Dynamic>F</Dynamic>")
        .replace("<Dynamic>MF</Dynamic>", "<Dynamic>F</Dynamic>")
}

fn outside_vibrato_meter(xml: &str) -> String {
    // Keep four written quarters in a complete bar outside the vibrato meter profile.
    xml.replace("<Time>4/4</Time>", "<Time>8/8</Time>")
}

fn on_note(strength: &str) -> String {
    format!("<Vibrato>{strength}</Vibrato>")
}

fn on_beat(strength: &str) -> String {
    format!(
        "<Properties><Property name=\"VibratoWTremBar\"><Strength>{strength}</Strength></Property></Properties>"
    )
}

fn declares(gestures: &str) -> String {
    format!(
        "This track declares {gestures}. These markings are outside the editable profile for this file. The location shows the first recognized vibrato declaration."
    )
}

/// Severity, code, location, first-cause flag and text of one diagnostic.
type Row<'a> = (Severity, &'a str, Option<Location>, bool, &'a str);

/// The whole review in its order.
fn rows(result: &Prepared) -> Vec<Row<'_>> {
    let report = &result.report;
    assert_eq!(report.omitted, 0);
    assert_eq!(
        (report.fatal + report.losses) as usize,
        report.diagnostics.len()
    );
    report
        .diagnostics
        .iter()
        .map(|item| {
            (
                item.severity.clone(),
                item.code.as_str(),
                item.location,
                item.review_only_cause,
                item.message.as_str(),
            )
        })
        .collect()
}

fn loss<'a>(code: &'a str, location: Location, text: &'a str) -> Row<'a> {
    (Severity::Loss, code, Some(location), false, text)
}

fn first_cause<'a>(code: &'a str, location: Location, text: &'a str) -> Row<'a> {
    (Severity::Loss, code, Some(location), true, text)
}

fn fatal<'a>(code: &'a str, location: Location, text: &'a str) -> Row<'a> {
    (Severity::Fatal, code, Some(location), false, text)
}

/// The given losses, then the display losses of the exercise with its tempo
/// and three written levels.
fn review_only<'a>(blocking: &[Row<'a>]) -> Vec<Row<'a>> {
    let opening = Location {
        measure: 1,
        ..Location::default()
    };
    let tempo = "Written tempo is preserved. The editor cannot show it.";
    let level = "The editor cannot draw this preserved dynamic marking.";
    let display = [
        loss("tempoDisplay", opening, tempo),
        loss("dynamicDisplay", opening, level),
        loss("dynamicDisplay", opening, level),
        loss("dynamicDisplay", opening, level),
    ];
    [blocking, &display].concat()
}

/// Source beat, string, fret and MIDI key of every tone in the projection.
fn tones(result: &Prepared) -> Vec<(u32, u8, u8, u8)> {
    let project = result.project.as_ref().unwrap();
    let mut tones: Vec<_> = result
        .associations
        .iter()
        .map(|source| {
            let note = project.describe_note(source.note).unwrap();
            let stop = note.fingering().unwrap();
            (
                source.location.element,
                stop.string().get(),
                stop.fret().get(),
                note.midi().unwrap(),
            )
        })
        .collect();
    tones.sort_unstable();
    tones
}

#[test]
fn vibrato_review_names_both_gestures_and_their_strengths() {
    let clean = outside_vibrato_meter(&open_strings());
    let control = worker(&stored(&clean));
    assert!(prepare(control.clone()).report.editable);
    for (note_strength, bar_strength, gestures) in [
        ("", "", ""),
        ("Slight", "", "note vibrato (Slight)"),
        ("Wide", "", "note vibrato (Wide)"),
        ("", "Slight", "tremolo-bar vibrato (Slight)"),
        ("", "Wide", "tremolo-bar vibrato (Wide)"),
        (
            "Slight",
            "Slight",
            "note vibrato (Slight) and tremolo-bar vibrato (Slight)",
        ),
        (
            "Slight",
            "Wide",
            "note vibrato (Slight) and tremolo-bar vibrato (Wide)",
        ),
        (
            "Wide",
            "Slight",
            "note vibrato (Wide) and tremolo-bar vibrato (Slight)",
        ),
        (
            "Wide",
            "Wide",
            "note vibrato (Wide) and tremolo-bar vibrato (Wide)",
        ),
    ] {
        let mut source = clean.clone();
        if !note_strength.is_empty() {
            source = note(&source, 0, &on_note(note_strength));
        }
        if !bar_strength.is_empty() {
            source = beat(&source, 0, &on_beat(bar_strength));
        }
        let wire = worker(&stored(&source));
        for fact in ["/score", "/report/capabilities", "/report/source/version"] {
            assert_eq!(wire.pointer(fact), control.pointer(fact), "{fact}");
        }
        let result = prepare(wire);
        assert_eq!(result.report.source.format, SourceFormat::Gp7);
        assert_eq!(result.report.source.version.as_deref(), Some("7.2"));
        assert_eq!(
            tones(&result),
            [(1, 1, 0, 64), (1, 6, 0, 40), (3, 1, 0, 64)]
        );
        assert_eq!(result.report.editable, gestures.is_empty());
        if !gestures.is_empty() {
            let text = declares(gestures);
            assert_eq!(
                rows(&result),
                review_only(&[first_cause("gpVibrato", at_beat(1, 1), &text)])
            );
        }
    }
}

/// The same score with its beats, notes and chord tones declared in the
/// opposite order.
fn reversed(xml: &str) -> String {
    let mut edited = xml.replace("<Notes>1 0</Notes>", "<Notes>0 1</Notes>");
    for (table, item) in [("Beats", "</Beat>"), ("Notes", "</Note>")] {
        let (head, rest) = edited.rsplit_once(&format!("<{table}>")).unwrap();
        let (body, tail) = rest.split_once(&format!("</{table}>")).unwrap();
        let mut definitions: Vec<_> = body.split_inclusive(item).collect();
        definitions.reverse();
        let body = definitions.concat();
        edited = format!("{head}<{table}>{body}</{table}>{tail}");
    }
    assert_ne!(edited, xml);
    edited
}

#[test]
fn vibrato_review_follows_written_beats_in_any_source_order() {
    let chord = outside_vibrato_meter(&open_strings());
    assert!(prepare(worker(&stored(&chord))).report.editable);
    // Beat 1 keeps the low string. The high string is first reached on beat 3.
    let apart = chord.replace("<Notes>1 0</Notes>", "<Notes>1</Notes>");
    let (slight, wide) = (on_note("Slight"), on_note("Wide"));
    let (bar_slight, bar_wide) = (on_beat("Slight"), on_beat("Wide"));
    let both_bar = bar_wide.replace(
        "</Properties>",
        "<Property name=\"VibratoWTremBar\"><Strength>Slight</Strength></Property></Properties>",
    );
    for (source, element, gestures) in [
        // Two tones of one chord.
        (
            note(&note(&chord, 0, &wide), 1, &slight),
            1,
            "note vibrato (Slight, Wide)",
        ),
        // One gesture on each of two beats.
        (
            beat(&note(&chord, 1, &wide), 2, &bar_slight),
            1,
            "note vibrato (Wide) and tremolo-bar vibrato (Slight)",
        ),
        (
            beat(&note(&apart, 0, &slight), 0, &bar_wide),
            1,
            "note vibrato (Slight) and tremolo-bar vibrato (Wide)",
        ),
        // Only the later beat is marked.
        (note(&apart, 0, &slight), 3, "note vibrato (Slight)"),
        (beat(&chord, 2, &bar_wide), 3, "tremolo-bar vibrato (Wide)"),
        // Competing strengths in one place.
        (
            note(&chord, 0, &[&*wide, &*slight].concat()),
            1,
            "note vibrato (Slight, Wide)",
        ),
        (
            beat(&chord, 0, &both_bar),
            1,
            "tremolo-bar vibrato (Slight, Wide)",
        ),
        // Every strength in both places.
        (
            beat(
                &beat(&note(&note(&chord, 0, &slight), 1, &wide), 0, &bar_wide),
                2,
                &bar_slight,
            ),
            1,
            "note vibrato (Slight, Wide) and tremolo-bar vibrato (Slight, Wide)",
        ),
    ] {
        let text = declares(gestures);
        for xml in [reversed(&source), source] {
            let result = prepare(worker(&stored(&xml)));
            assert!(!result.report.editable);
            assert_eq!(
                rows(&result),
                review_only(&[first_cause("gpVibrato", at_beat(1, element), &text)])
            );
            let tones = tones(&result);
            assert!(tones.contains(&(1, 6, 0, 40)) && tones.contains(&(3, 1, 0, 64)));
        }
    }
}

const NOTE_PROFILE: &str =
    "GP note markings or techniques outside pitches and positions are excluded.";
const BEAT_PROFILE: &str = "GP beat techniques, effects or formatting beyond written dynamics are outside the editable profile.";

#[test]
fn unrecognized_vibrato_keeps_its_profile_loss_and_never_takes_the_location() {
    let clean = open_strings();
    let bar = Location {
        voice: 0,
        ..at_beat(1, 0)
    };
    for (source, profile) in [
        (note(&clean, 0, "<Vibrato/>"), NOTE_PROFILE),
        (note(&clean, 0, &on_note("slight")), NOTE_PROFILE),
        (note(&clean, 0, &on_note("private-value")), NOTE_PROFILE),
        (
            note(&clean, 0, "<Vibrato Strength=\"Wide\">Slight</Vibrato>"),
            NOTE_PROFILE,
        ),
        (
            beat(
                &clean,
                0,
                "<Properties><Property name=\"VibratoWTremBar\"/></Properties>",
            ),
            BEAT_PROFILE,
        ),
        (beat(&clean, 0, &on_beat("")), BEAT_PROFILE),
        (beat(&clean, 0, &on_beat("private-value")), BEAT_PROFILE),
        (
            beat(&clean, 0, &on_beat("Slight</Strength><Strength>Wide")),
            BEAT_PROFILE,
        ),
    ] {
        let alone = prepare(worker(&stored(&source)));
        assert!(!alone.report.editable);
        assert_eq!(
            rows(&alone),
            review_only(&[first_cause("gpProfile", bar, profile)])
        );

        // A known declaration on beat 3 brings its own loss at its own beat.
        let known = prepare(worker(&stored(&beat(&source, 2, &on_beat("Wide")))));
        assert!(!known.report.editable);
        let text = declares("tremolo-bar vibrato (Wide)");
        assert_eq!(
            rows(&known),
            review_only(&[
                first_cause("gpVibrato", at_beat(1, 3), &text),
                loss("gpProfile", bar, profile),
            ])
        );
    }

    let mixed = [on_note("private-value"), on_note("Slight")].concat();
    let mixed = prepare(worker(&stored(&note(&clean, 0, &mixed))));
    assert!(!mixed.report.editable);
    let text = declares("note vibrato (Slight)");
    assert_eq!(
        rows(&mixed),
        review_only(&[
            first_cause("gpVibrato", at_beat(1, 1), &text),
            loss("gpProfile", bar, NOTE_PROFILE),
        ])
    );
}

const PALM_MUTE: &str = "The palm mute mark requires a qualified Guitar Pro 7 or 8 score.";

#[test]
fn vibrato_leaves_palm_mute_and_changing_levels_as_separate_facts() {
    let outside = outside_vibrato_meter(&gpif(LEVELS));
    let marked = beat(&note(&outside, 0, &on_note("Slight")), 0, &on_beat("Wide"));
    let original = worker(&stored(&outside));
    let marked = worker(&stored(&marked));
    for wire in [&original, &marked] {
        assert_eq!(
            wire["score"]["parts"][0]["staves"][0]["dynamics"],
            json!([
                [0, [0, 1], null, "F"],
                [0, [1, 1], null, "P"],
                [0, [2, 1], null, "Mf"],
            ])
        );
    }
    let original = prepare(original);
    assert!(original.report.editable, "{:?}", original.report);
    assert!(
        original
            .report
            .diagnostics
            .iter()
            .any(|item| item.code == "gpPalmMutePreview")
    );
    let marked = prepare(marked);
    assert!(!marked.report.editable);
    assert_eq!(dynamics(&marked), [Dynamic::F, Dynamic::P, Dynamic::Mf]);
    let text = declares("note vibrato (Slight) and tremolo-bar vibrato (Wide)");
    let rest = "A GP rest changes the dynamic. Editing requires uniform dynamics within each part.";
    assert_eq!(
        rows(&marked),
        review_only(&[
            first_cause("gpVibrato", at_beat(1, 1), &text),
            loss("gpDynamic", at_beat(1, 2), rest),
            loss("gpPalmMute", at_beat(1, 1), PALM_MUTE),
        ])
    );
}

fn refused(source: &str, expected: &[Row]) {
    let result = prepare(worker(&stored(source)));
    assert!(!result.report.editable);
    assert_eq!(result.report.fatal, 1);
    assert!(result.project.is_none() && result.associations.is_empty());
    assert_eq!(rows(&result), expected);
}

#[test]
fn a_blank_ending_refuses_with_the_complete_vibrato_explanation() {
    let blank = open_strings()
        .replace(
            "</MasterBar></MasterBars>",
            "</MasterBar><MasterBar><Key><AccidentalCount>1</AccidentalCount><Mode>Major</Mode></Key><Time>4/4</Time><Bars>1</Bars></MasterBar></MasterBars>",
        )
        .replace(
            "</Bar></Bars>",
            "</Bar><Bar id=\"1\"><Clef>G2</Clef><Voices>-1 -1 -1 -1</Voices></Bar></Bars>",
        );
    let clean = prepare(worker(&stored(&blank)));
    assert!(clean.report.editable, "{:?}", clean.report);
    assert!(
        clean
            .report
            .diagnostics
            .iter()
            .any(|item| item.code == "gpBlankSuffix")
    );

    // The beat 1 mark comes first. The note mark on beat 3 still belongs in
    // the text that becomes fatal.
    let apart = blank.replace("<Notes>1 0</Notes>", "<Notes>1</Notes>");
    let marked = beat(&note(&apart, 0, &on_note("Slight")), 0, &on_beat("Wide"));
    let text = declares("note vibrato (Slight) and tremolo-bar vibrato (Wide)");
    let vibrato = fatal("gpVibrato", at_beat(1, 1), &text);
    refused(&marked, std::slice::from_ref(&vibrato));
    let low_string = |xml: &str, property: &str| {
        let edited = xml.replace(
            "</Properties></Note></Notes>",
            &format!("{property}</Properties></Note></Notes>"),
        );
        assert_ne!(edited, xml);
        edited
    };
    let muted = low_string(&marked, "<Property name=\"PalmMuted\"><Enable/></Property>");
    refused(
        &muted,
        &[vibrato, loss("gpPalmMute", at_beat(1, 1), PALM_MUTE)],
    );

    // An independent failure stays the only reason.
    let conflict = "A GP note cannot carry both let ring and palm mute.";
    refused(
        &note(&muted, 1, "<LetRing/>"),
        &[fatal("gpMarkConflict", at_beat(1, 1), conflict)],
    );

    // An earlier technique stays the reason, beside the complete vibrato loss.
    let later = beat(&note(&apart, 0, &on_note("Slight")), 2, &on_beat("Wide"));
    let slide = "This GP slide is outside the editable profile for Shift and Legato slides.";
    refused(
        &low_string(
            &later,
            "<Property name=\"Slide\"><Flags>1</Flags></Property>",
        ),
        &[
            fatal("gpSlide", at_beat(1, 1), slide),
            loss("gpVibrato", at_beat(1, 3), &text),
        ],
    );
}

/// The open E of the plain guitar exercise tied from beat 1 to beat 2, with a
/// separate attack on beat 3.
fn tied() -> String {
    let xml = gpif(PLAIN).replace("<GPIF>", "<GPIF><GPVersion>7.0</GPVersion>");
    let (head, rest) = xml.split_once("<Note id=\"0\">").unwrap();
    let (fields, tail) = rest.split_once("</Note>").unwrap();
    let notes: String = [
        "<Tie origin=\"true\" destination=\"false\"/>",
        "<Tie origin=\"false\" destination=\"true\"/>",
        "",
    ]
    .iter()
    .enumerate()
    .map(|(id, role)| format!("<Note id=\"{id}\">{fields}{role}</Note>"))
    .collect();
    let xml = format!("{head}{notes}{tail}");
    beat(&beat(&xml, 1, "<Notes>1</Notes>"), 2, "<Notes>2</Notes>")
}

#[test]
fn vibrato_beside_a_valid_tie_refuses_and_a_marked_tie_endpoint_stays_a_tie_refusal() {
    let source = tied();
    let clean = prepare(worker(&stored(&source)));
    assert!(clean.report.editable, "{:?}", clean.report);
    assert_eq!(clean.project.unwrap().score().unwrap().ties().len(), 1);

    let endpoint = "A GP tie endpoint must be an unmarked ordinary tone.";
    let on_bar = |id| beat(&source, id, &on_beat("Wide"));
    for (marked, code, element, text) in [
        // The tied tones themselves carry no mark.
        (
            on_bar(0),
            "gpVibrato",
            1,
            declares("tremolo-bar vibrato (Wide)"),
        ),
        (
            on_bar(1),
            "gpVibrato",
            2,
            declares("tremolo-bar vibrato (Wide)"),
        ),
        (
            note(&source, 2, &on_note("Slight")),
            "gpVibrato",
            3,
            declares("note vibrato (Slight)"),
        ),
        (
            note(&on_bar(1), 2, &on_note("Slight")),
            "gpVibrato",
            2,
            declares("note vibrato (Slight) and tremolo-bar vibrato (Wide)"),
        ),
        // One tied tone carries the mark.
        (
            note(&source, 0, &on_note("Slight")),
            "gpTie",
            1,
            endpoint.into(),
        ),
        (
            note(&source, 1, &on_note("Wide")),
            "gpTie",
            2,
            endpoint.into(),
        ),
        (
            note(&on_bar(0), 1, &on_note("Slight")),
            "gpTie",
            2,
            endpoint.into(),
        ),
    ] {
        refused(&marked, &[fatal(code, at_beat(1, element), &text)]);
    }
}

#[test]
fn only_an_identified_gp7_archive_names_its_vibrato_gestures() {
    let marked = beat(
        &note(
            &outside_vibrato_meter(&open_strings()),
            0,
            &on_note("Slight"),
        ),
        0,
        &on_beat("Wide"),
    );
    let named = declares("note vibrato (Slight) and tremolo-bar vibrato (Wide)");
    let generic = "Written vibrato is outside the editable profile for this file.";
    for (declaration, format, text) in [
        ("<GPVersion>7.2</GPVersion>", SourceFormat::Gp7, &*named),
        (
            "<Encoding><EncodingDescription>GP7</EncodingDescription></Encoding>",
            SourceFormat::Gp7,
            &*named,
        ),
        ("<GPVersion>8.1.4</GPVersion>", SourceFormat::Gp8, generic),
        ("", SourceFormat::GpFamily, generic),
    ] {
        let source = marked.replace("<GPVersion>7.2</GPVersion>", declaration);
        let result = prepare(worker(&stored(&source)));
        assert_eq!(result.report.source.format, format);
        cause(&result);
        let rows = rows(&result);
        assert_eq!(rows[0], first_cause("gpVibrato", at_beat(1, 1), text));
        assert!(rows[1..].iter().all(|row| row.1 != "gpVibrato"));
    }
}

#[test]
fn each_guitar_names_only_the_vibrato_on_its_own_written_beats() {
    let duo = gpif(DUO).replace("8.1.4", "7.2");
    let (_, rest) = duo.split_once("<Note id=\"0\">").unwrap();
    let (fields, _) = rest.split_once("</Note>").unwrap();
    // Guitar 2 rests, then plays its own beat twice.
    let source = note(&duo, 0, &on_note("Slight"))
        .replace("<Beats>0 0 2 3</Beats>", "<Beats>2 4 4 3</Beats>")
        .replace(
            "</Beat>\n  </Beats>",
            &format!(
                "</Beat><Beat id=\"4\"><Rhythm ref=\"0\"/><Notes>1</Notes>{}</Beat>\n  </Beats>",
                on_beat("Slight")
            ),
        )
        .replace(
            "</Note></Notes>",
            &format!(
                "</Note><Note id=\"1\">{fields}{}</Note></Notes>",
                on_note("Wide")
            ),
        );
    let first = declares("note vibrato (Slight)");
    let second = declares("note vibrato (Wide) and tremolo-bar vibrato (Slight)");
    let label = |part| {
        let guitar = Location {
            part,
            ..Location::default()
        };
        loss(
            "gpTrackLabel",
            guitar,
            "The editor uses its numbered Guitar label in place of the source track label.",
        )
    };
    let expected = [
        first_cause("gpVibrato", at_beat(1, 1), &first),
        loss("gpVibrato", at_beat(2, 2), &second),
        label(1),
        label(2),
        (
            Severity::Loss,
            "partDisplay",
            None,
            false,
            "Editing more than one part requires a qualified Guitar Pro 7 or 8 score.",
        ),
    ];
    for xml in [reversed(&source), source] {
        let result = prepare(worker(&stored(&xml)));
        cause(&result);
        assert_eq!(rows(&result), expected);
    }
}

#[test]
fn a_denied_vibrato_review_keeps_the_edited_score_and_its_undo() {
    let clean = outside_vibrato_meter(&open_strings());
    let opened = host_review(&stored(&clean), None);
    let cells = &opened["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"];
    let chord = cells[0]["notes"].as_array().unwrap();
    let mut stops: Vec<_> = chord
        .iter()
        .map(|note| {
            let part = |value: &Value| value.as_u64().unwrap();
            (
                part(&note["stop"]["string"]),
                part(&note["stop"]["fret"]),
                part(&note["midi"]),
            )
        })
        .collect();
    stops.sort_unstable();
    assert_eq!(stops, [(1, 0, 64), (6, 0, 40)]);

    let marked = beat(&note(&clean, 0, &on_note("Slight")), 0, &on_beat("Wide"));
    let report = host_review(&stored(&marked), Some("gpVibrato"));
    assert_eq!(
        report["diagnostics"][0],
        json!({
            "severity":"loss","code":"gpVibrato",
            "message":"This track declares note vibrato (Slight) and tremolo-bar vibrato (Wide). These markings are outside the editable profile for this file. The location shows the first recognized vibrato declaration.",
            "location":{"part":1,"staff":1,"voice":1,"measure":1,"element":1},
            "reviewOnlyCause":true
        })
    );
}
