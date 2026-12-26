#![cfg(target_os = "linux")]

use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};

use FrettedArticulation::{Accent, Dead, HeavyAccent, Staccato, Tenuto};
use librecompose_desktop_session::import::{
    CANDIDATE_LIMIT, Candidate, Diagnostic, Location, Prepared, SourceFormat,
};
use librecompose_project_core::{
    Action, Command as EditCommand, CommandService, FrettedArticulation, OperationId, Playability,
    Request, SessionId,
};
use serde_json::{Value as Json, json};
use zip::write::SimpleFileOptions;

const MIXED: &[u8] = include_bytes!("../../../../tests/fixtures/import/articulation/mixed.gp");
const DUO: &[u8] = include_bytes!("../../../../tests/fixtures/import/tracks/duo.gp");
const DEAD: &str = r#"<Property name="Muted"><Enable /></Property>"#;
const HEAVY: &str = "<Accent>4</Accent>";
const FIRST_CHORD: &str = "/score/parts/0/staves/0/voices/1/0/notes";
const MARKS: &str = "/gp_qualification/marks";
const TONES: &str = "/gp_qualification/marks/tones";
const SCORE: &str = "Content/score.gpif";
const FIRST_BEAT: Location = Location {
    part: 1,
    staff: 1,
    voice: 1,
    measure: 1,
    element: 1,
};

fn gpif(input: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(input)).unwrap();
    let mut xml = String::new();
    zip.by_name(SCORE)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn package(gpif: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [("VERSION", b"7.0".as_slice()), (SCORE, gpif.as_bytes())] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn worker(input: &[u8]) -> Json {
    let mut worker = Command::new("/usr/bin/prlimit")
        .args(["--as=1073741824", "--cpu=8", "--"])
        .arg(env!("CARGO_BIN_EXE_import-worker"))
        .arg("articulation.gp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    worker.stdin.take().unwrap().write_all(input).unwrap();
    let mut output = Vec::new();
    worker
        .stdout
        .take()
        .unwrap()
        .take(CANDIDATE_LIMIT as u64 + 1)
        .read_to_end(&mut output)
        .unwrap();
    assert!(worker.wait().unwrap().success());
    assert!(output.len() <= CANDIDATE_LIMIT);
    serde_json::from_slice(&output).unwrap()
}

fn prepare(wire: Json) -> Prepared {
    serde_json::from_value::<Candidate>(wire).unwrap().prepare()
}

fn assert_mixed_chord(input: &[u8], format: SourceFormat) {
    let wire = worker(input);
    assert_eq!(wire["schema"], 5);
    let result = prepare(wire);
    assert_eq!(result.report.source.format, format);
    assert!(result.report.editable, "{:?}", result.report);
    let project = result.project.unwrap();
    let chord: Vec<_> = result
        .associations
        .iter()
        .filter(|item| item.location == FIRST_BEAT)
        .collect();
    assert_eq!(chord.len(), 2);
    assert_eq!(chord[0].event, chord[1].event);
    assert_ne!(chord[0].note, chord[1].note);
    let mut tones: Vec<_> = chord
        .iter()
        .map(|item| {
            let note = project.describe_note(item.note).unwrap();
            let stop = note.fingering().unwrap();
            (
                stop.string().get(),
                stop.fret().get(),
                note.midi().unwrap(),
                note.articulation().unwrap(),
            )
        })
        .collect();
    tones.sort_unstable_by_key(|tone| tone.0);
    assert_eq!(tones, [(1, 0, 64, HeavyAccent), (6, 0, 40, Dead)]);
    assert_eq!(
        project
            .describe_notes()
            .filter(|note| note.articulation().is_none())
            .count(),
        2
    );
    for (capability, code) in [
        ("dead", "gpDeadPreview"),
        ("heavyAccent", "gpHeavyAccentPreview"),
    ] {
        assert!(
            result
                .report
                .capabilities
                .iter()
                .any(|name| name == capability)
        );
        let disclosure = diagnostic(&result.report, code);
        assert!(!disclosure.review_only_cause);
        assert_eq!(disclosure.location, Some(FIRST_BEAT));
    }

    // Clear each tone from the imported snapshot using its own identity.
    for target in &chord {
        let sibling = chord.iter().find(|item| item.note != target.note).unwrap();
        let before = project.describe_note(target.note).unwrap();
        let mut service = CommandService::open(project.clone(), SessionId::new(1).unwrap());
        service
            .submit(Request {
                project: project.id(),
                session: service.session(),
                expected: service.revision(),
                operation: OperationId::new(1).unwrap(),
                action: Action::Edit {
                    commands: vec![EditCommand::SetArticulation {
                        note: target.note,
                        articulation: before.articulation().unwrap(),
                        enabled: false,
                    }],
                    playability: Playability::Report,
                },
            })
            .unwrap();
        let after = service.snapshot().describe_note(target.note).unwrap();
        assert_eq!(after.event, before.event);
        assert_eq!(after.fingering(), before.fingering());
        assert_eq!(after.written(), before.written());
        assert_eq!(after.articulation(), None);
        assert_eq!(
            service.snapshot().describe_note(sibling.note),
            project.describe_note(sibling.note)
        );
    }
}

#[test]
fn gp8_marked_chord_keeps_distinct_stops_and_identities() {
    assert_mixed_chord(MIXED, SourceFormat::Gp8);
    let reordered = gpif(MIXED).replace("<Notes>1 0</Notes>", "<Notes>0 1</Notes>");
    assert_mixed_chord(&package(&reordered), SourceFormat::Gp8);
}

#[test]
fn gp7_marked_chord_keeps_distinct_stops_and_identities() {
    let xml = gpif(MIXED).replace("<GPVersion>8.1.4</GPVersion>", "<GPVersion>7</GPVersion>");
    assert_mixed_chord(&package(&xml), SourceFormat::Gp7);
}

fn diagnostic<'a>(
    report: &'a librecompose_desktop_session::import::Report,
    code: &str,
) -> &'a Diagnostic {
    report
        .diagnostics
        .iter()
        .find(|issue| issue.code == code)
        .unwrap_or_else(|| panic!("expected {code}: {report:?}"))
}

fn refused(wire: Json, code: &str) {
    let result = prepare(wire);
    assert!(!result.report.editable, "{:?}", result.report);
    assert!(result.project.is_none(), "{:?}", result.report);
    assert!(result.associations.is_empty());
    diagnostic(&result.report, code);
}

#[test]
fn each_plain_accent_value_maps_to_its_own_kind() {
    for (text, kind, capability, code) in [
        ("  1 \n", Staccato, "staccato", "gpStaccatoPreview"),
        ("4", HeavyAccent, "heavyAccent", "gpHeavyAccentPreview"),
        ("8", Accent, "accent", "gpAccentPreview"),
        ("16", Tenuto, "tenuto", "gpTenutoPreview"),
    ] {
        let xml = gpif(MIXED).replace(DEAD, "").replace(HEAVY, "");
        let single = r#"<Note id="2">"#;
        let (chord_notes, single_notes) = xml.split_once(single).unwrap();
        let mark = format!("</Properties><Accent>{text}</Accent></Note>");
        let xml = format!(
            "{}{single}{}",
            chord_notes.replacen("</Properties></Note>", &mark, 1),
            single_notes.replacen("</Properties></Note>", &mark, 1),
        );
        let result = prepare(worker(&package(&xml)));
        assert!(result.report.editable, "{text}: {:?}", result.report);
        let project = result.project.unwrap();
        assert_eq!(
            project
                .describe_notes()
                .filter_map(|note| note.articulation())
                .collect::<Vec<_>>(),
            [kind, kind]
        );
        assert!(
            result
                .report
                .capabilities
                .iter()
                .any(|name| name == capability)
        );
        assert_eq!(diagnostic(&result.report, code).location, Some(FIRST_BEAT));
    }
}

#[test]
fn reused_definition_has_distinct_marked_occurrences_across_tracks() {
    let xml = gpif(DUO).replacen(
        "</Properties></Note>",
        "</Properties><Accent>16</Accent></Note>",
        1,
    );
    let wire = worker(&package(&xml));
    let proof = wire.pointer(TONES).unwrap().as_array().unwrap();
    assert_eq!(proof.len(), 3);
    let result = prepare(wire);
    assert!(result.report.editable, "{:?}", result.report);
    let project = result.project.unwrap();
    let expected = [
        FIRST_BEAT,
        Location {
            part: 2,
            ..FIRST_BEAT
        },
        Location {
            part: 2,
            element: 2,
            ..FIRST_BEAT
        },
    ];
    assert_eq!(result.associations.len(), expected.len());
    let mut identities = std::collections::HashSet::new();
    for (association, location) in result.associations.iter().zip(expected) {
        assert!(identities.insert(association.note));
        assert_eq!(association.location, location);
        let note = project.describe_note(association.note).unwrap();
        assert_eq!(note.articulation(), Some(Tenuto));
        assert_eq!(note.midi(), Some(64));
    }
}

#[test]
fn malformed_or_conflicting_marks_refuse_at_the_source_beat() {
    let xml = gpif(MIXED);
    let bad_accent = [
        "<Accent/>",
        "<Accent>0</Accent>",
        "<Accent>2</Accent>",
        "<Accent>5</Accent>",
        "<Accent>12</Accent>",
        "<Accent>32</Accent>",
        "<Accent>-1</Accent>",
        "<Accent>+4</Accent>",
        "<Accent>04</Accent>",
        "<Accent>4x</Accent>",
        "<Accent>4.0</Accent>",
        "<Accent>4 8</Accent>",
        "<Accent extra='x'>4</Accent>",
        "<Accent><Nested/>4</Accent>",
    ];
    for field in bad_accent {
        let result = prepare(worker(&package(&xml.replace(HEAVY, field))));
        assert!(result.project.is_none(), "{field}: {:?}", result.report);
        assert_eq!(
            diagnostic(&result.report, "gpAccent").location,
            Some(FIRST_BEAT)
        );
    }
    let bad_dead = [
        r#"<Property name="Muted"/>"#,
        r#"<Property name="Muted" unexpected="1"><Enable/></Property>"#,
        r#"<Property name="Muted">off<Enable/></Property>"#,
        r#"<Property name="Muted"><Enable value="true"/></Property>"#,
        r#"<Property name="Muted"><Enable>true</Enable></Property>"#,
        r#"<Property name="Muted"><Enable><Nested/></Enable></Property>"#,
        r#"<Property name="Muted"><Disable/></Property>"#,
        r#"<Property name="Muted"><Enable/><Enable/></Property>"#,
    ];
    for field in bad_dead {
        let result = prepare(worker(&package(&xml.replace(DEAD, field))));
        assert!(result.project.is_none(), "{field}: {:?}", result.report);
        assert_eq!(
            diagnostic(&result.report, "gpDead").location,
            Some(FIRST_BEAT)
        );
    }
    for (xml, code) in [
        (
            xml.replace(HEAVY, &format!("{HEAVY}<Accent>8</Accent>")),
            "gpStructure",
        ),
        (xml.replace(DEAD, &format!("{DEAD}{DEAD}")), "gpStructure"),
        (
            xml.replace(HEAVY, &format!("{HEAVY}<LetRing/>")),
            "gpMarkConflict",
        ),
        (
            xml.replace(
                DEAD,
                &format!(r#"{DEAD}<Property name="PalmMuted"><Enable/></Property>"#),
            ),
            "gpMarkConflict",
        ),
        (
            xml.replace(
                &format!("</Properties>{HEAVY}"),
                &format!("{DEAD}</Properties>{HEAVY}"),
            ),
            "gpMarkConflict",
        ),
    ] {
        let result = prepare(worker(&package(&xml)));
        assert!(result.project.is_none(), "{:?}", result.report);
        assert_eq!(diagnostic(&result.report, code).location, Some(FIRST_BEAT));
    }
}

#[test]
fn non_property_children_cannot_reuse_allowed_pitch_or_stop_names() {
    let xml = gpif(MIXED);
    for name in ["String", "Fret", "Midi", "ConcertPitch", "TransposedPitch"] {
        let field = format!(r#"<Unexpected name="{name}"/>"#);
        let source = xml.replace(DEAD, &format!("{field}{DEAD}"));
        let result = prepare(worker(&package(&source)));
        assert!(!result.report.editable, "{field}: {:?}", result.report);
        let issue = diagnostic(&result.report, "gpProfile");
        assert!(issue.review_only_cause);
    }
}

#[test]
fn unrecognized_note_properties_and_spoofed_mark_children_stay_review_only() {
    let xml = gpif(MIXED);
    for field in [
        "<Unexpected/>",
        r#"<Property name="Unknown"><Enable/></Property>"#,
        r#"<Unexpected name="Muted"><Enable/></Unexpected>"#,
        r#"<Unexpected name="PalmMuted"><Enable/></Unexpected>"#,
        r#"<Unexpected name="Slide"><Flags>1</Flags></Unexpected>"#,
    ] {
        let source = xml.replace(DEAD, &format!("{field}{DEAD}"));
        let wire = worker(&package(&source));
        assert!(wire.pointer(MARKS).is_none(), "{field}");
        let result = prepare(wire);
        assert!(!result.report.editable, "{field}: {:?}", result.report);
        assert!(diagnostic(&result.report, "gpProfile").review_only_cause);
        assert!(result.project.unwrap().describe_notes().all(|note| {
            note.articulation().is_none() && !note.let_ring() && !note.palm_mute()
        }));
    }
}

#[test]
fn only_the_supported_fields_and_profiles_supply_new_marks() {
    let xml = gpif(MIXED);
    for source in [
        xml.replace(HEAVY, "<AntiAccent>normal</AntiAccent>"),
        xml.replace(DEAD, r#"<Property name="Unknown"><Enable/></Property>"#),
        xml.replace(HEAVY, "<InstrumentArticulation>4</InstrumentArticulation>"),
        xml.replace(HEAVY, "")
            .replace("<Beat id=\"0\">", "<Beat id=\"0\"><DeadSlapped/>"),
    ] {
        let wire = worker(&package(&source));
        assert!(wire.pointer(MARKS).is_none());
        let result = prepare(wire);
        assert!(!result.report.editable, "{:?}", result.report);
        diagnostic(&result.report, "gpProfile");
    }
    for (header, expected) in [
        ("", SourceFormat::GpFamily),
        (
            "<Encoding><EncodingDescription>GP8</EncodingDescription></Encoding>",
            SourceFormat::Gp8,
        ),
    ] {
        let wire = worker(&package(
            &xml.replace("<GPVersion>8.1.4</GPVersion>", header),
        ));
        assert!(wire.pointer(MARKS).is_none());
        let result = prepare(wire);
        assert_eq!(result.report.source.format, expected);
        assert_eq!(result.report.source.version, None);
        assert!(!result.report.editable);
        for code in ["gpDead", "gpHeavyAccent"] {
            assert_eq!(diagnostic(&result.report, code).location, Some(FIRST_BEAT));
        }
        assert!(
            result
                .project
                .unwrap()
                .describe_notes()
                .all(|note| note.articulation().is_none())
        );
    }
    let gp6_in_zip = xml.replace("<GPVersion>8.1.4</GPVersion>", "<GPVersion>6.1</GPVersion>");
    refused(worker(&package(&gp6_in_zip)), "gpVersionConflict");
}

#[test]
fn missing_extra_and_tampered_mark_proof_refuses() {
    let wire = worker(MIXED);
    let tones = wire.pointer(TONES).unwrap().as_array().unwrap();
    let dead_proof = tones
        .iter()
        .position(|tone| tone["kind"] == "dead")
        .unwrap();
    let dead_note = wire
        .pointer(FIRST_CHORD)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .position(|tone| tone["mark"] == "dead")
        .unwrap();
    let note = format!("{FIRST_CHORD}/{dead_note}");
    let proof = format!("{TONES}/{dead_proof}");
    let plain = "/score/parts/0/staves/0/voices/1/1/notes/0";
    for (pointer, value) in [
        (format!("{note}/mark"), Json::Null),
        (format!("{note}/location/element"), json!(2)),
        (format!("{note}/stop/fret"), json!(1)),
        (format!("{note}/written/octave"), json!(4)),
        (format!("{proof}/kind"), json!("staccato")),
        (format!("{proof}/stop/string"), json!(1)),
        (format!("{proof}/written_midi"), json!(51)),
        (format!("{MARKS}/format"), json!("gp6")),
        (format!("{MARKS}/version"), json!("8.2")),
        (TONES.to_owned(), json!([])),
    ] {
        let mut forged = wire.clone();
        *forged.pointer_mut(&pointer).unwrap() = value;
        refused(forged, "gpMarkProof");
    }
    let mut forged = wire.clone();
    forged.pointer_mut(plain).unwrap()["mark"] = json!("dead");
    refused(forged, "gpMarkProof");
    let mut missing = wire.clone();
    missing["gp_qualification"]
        .as_object_mut()
        .unwrap()
        .remove("marks");
    refused(missing, "gpMarkProof");
    let mut missing_tone = wire.clone();
    missing_tone
        .pointer_mut(TONES)
        .unwrap()
        .as_array_mut()
        .unwrap()
        .remove(dead_proof);
    refused(missing_tone, "gpMarkProof");
    for extra in [
        tones[dead_proof].clone(),
        json!({
            "kind": "dead", "location": Location { element: 2, ..FIRST_BEAT },
            "stop": {"string": 2, "fret": 0}, "written_midi": 71,
        }),
    ] {
        let mut forged = wire.clone();
        forged
            .pointer_mut(TONES)
            .unwrap()
            .as_array_mut()
            .unwrap()
            .push(extra);
        refused(forged, "gpMarkProof");
    }
    let mut old_schema = wire.clone();
    old_schema["schema"] = json!(4);
    refused(old_schema, "invalidCandidate");
    let mut unknown = wire;
    unknown.pointer_mut(&note).unwrap()["mark"] = json!("newEffect");
    assert!(serde_json::from_value::<Candidate>(unknown).is_err());
}

#[test]
fn verified_blank_suffix_and_mark_in_the_prefix_need_both_proofs() {
    let xml = gpif(MIXED)
        .replace("</MasterBars>", "<MasterBar><Key><AccidentalCount>1</AccidentalCount><Mode>Major</Mode></Key><Time>4/4</Time><Bars>1</Bars></MasterBar></MasterBars>")
        .replace("</Bar></Bars>", r#"</Bar><Bar id="1"><Clef>G2</Clef><Voices>-1 -1 -1 -1</Voices></Bar></Bars>"#);
    for version in ["7.2", "8.1.4"] {
        let wire = worker(&package(&xml.replace("8.1.4", version)));
        let result = prepare(wire.clone());
        assert!(result.report.editable, "{:?}", result.report);
        assert_eq!(
            diagnostic(&result.report, "gpBlankSuffix")
                .location
                .unwrap()
                .measure,
            2
        );
        let project = result.project.unwrap();
        assert_eq!(project.timeline().measures().len(), 2);
        assert_eq!(
            project
                .describe_notes()
                .filter_map(|note| note.articulation())
                .count(),
            2
        );
        assert!(
            result
                .associations
                .iter()
                .all(|item| item.location.measure == 1)
        );
        for (field, code) in [("marks", "gpMarkProof"), ("blank_suffix", "gpBlankProof")] {
            let mut missing = wire.clone();
            missing["gp_qualification"]
                .as_object_mut()
                .unwrap()
                .remove(field);
            refused(missing, code);
        }
    }
}

#[test]
fn structural_review_keeps_the_qualified_measure_facts() {
    let source = gpif(MIXED);
    let repeat = source.replace(
        "</MasterBar>",
        r#"<Repeat start="true" end="true" count="2"/></MasterBar>"#,
    );
    let pickup = source
        .replace("</MasterTrack>", "<Anacrusis/></MasterTrack>")
        .replace("<Beats>0 1 2 3</Beats>", "<Beats>0 1 2</Beats>")
        .replace(r#"<Beat id="3"><Rhythm ref="0" /></Beat>"#, "");
    let underfill = source.replace("<Time>4/4</Time>", "<Time>5/4</Time>");
    for (source, code, keeps_marks) in [
        (repeat, "repeatDisplay", false),
        (pickup, "pickupDisplay", false),
        (underfill, "incompleteRhythm", true),
    ] {
        let wire = worker(&package(&source));
        assert_eq!(wire.pointer(MARKS).is_some(), keeps_marks);
        let result = prepare(wire);
        assert!(!result.report.editable, "{:?}", result.report);
        assert_eq!(result.report.fatal, 0, "{:?}", result.report);
        assert!(diagnostic(&result.report, code).review_only_cause);
        assert_eq!(result.associations.len(), 4);
        if !keeps_marks {
            for code in ["gpDead", "gpHeavyAccent"] {
                let omission = diagnostic(&result.report, code);
                assert_eq!(omission.location, Some(FIRST_BEAT));
                assert!(!omission.review_only_cause);
            }
        }
        let project = result.project.unwrap();
        assert_eq!(
            project
                .describe_notes()
                .filter_map(|note| note.articulation())
                .count(),
            usize::from(keeps_marks) * 2
        );
        assert_eq!(
            project.timeline().repeat_markers().len(),
            usize::from(code == "repeatDisplay")
        );
    }
}
