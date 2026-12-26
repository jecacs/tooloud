#![cfg(target_os = "linux")]

use std::collections::HashSet;
use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};

use librecompose_desktop_session::import::{
    CANDIDATE_LIMIT, Candidate, Diagnostic, Location, Prepared, SourceFormat,
};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

const MIXED: &[u8] = include_bytes!("../../../../tests/fixtures/import/palm-mute/mixed.gp");
const DUO: &[u8] = include_bytes!("../../../../tests/fixtures/import/tracks/duo.gp");
const RING: &str = "<LetRing />";
const FIRST_CHORD: &str = "/score/parts/0/staves/0/voices/1/0/notes";
const PROOF_TONES: &str = "/gp_qualification/marks/tones";
const FIRST_BEAT: Location = at_beat(1, 1);
const SCORE: &str = "Content/score.gpif";
const PALM: &str = r#"<Property name="PalmMuted"><Enable /></Property>"#;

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
        .arg("mixed.gp")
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

const fn at_beat(part: u16, element: u32) -> Location {
    Location {
        part,
        staff: 1,
        voice: 1,
        measure: 1,
        element,
    }
}

fn diagnostic<'a>(result: &'a Prepared, code: &str) -> &'a Diagnostic {
    result
        .report
        .diagnostics
        .iter()
        .find(|item| item.code == code)
        .unwrap_or_else(|| panic!("expected {code}: {:?}", result.report))
}

fn assert_mixed_chord(input: &[u8], format: SourceFormat, version: &str) {
    let wire = worker(input);
    assert_eq!(wire["schema"], 5);
    let result = prepare(wire);
    assert!(result.report.editable, "{:?}", result.report);
    assert_eq!(result.report.source.format, format);
    assert_eq!(result.report.source.version.as_deref(), Some(version));
    assert_eq!(
        result.report.source.content_id,
        format!("sha256:{:x}", Sha256::digest(input))
    );
    for (capability, code) in [
        ("letRing", "gpLetRingPreview"),
        ("palmMute", "gpPalmMutePreview"),
    ] {
        assert!(
            result
                .report
                .capabilities
                .iter()
                .any(|name| name == capability)
        );
        let warning = diagnostic(&result, code);
        assert!(!warning.review_only_cause);
        assert_eq!(warning.location, Some(FIRST_BEAT));
    }
    assert!(
        diagnostic(&result, "gpPalmMutePreview")
            .message
            .contains("shortens")
    );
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
            (
                note.fingering().unwrap().string().get(),
                note.midi().unwrap(),
                note.let_ring(),
                note.palm_mute(),
            )
        })
        .collect();
    tones.sort_unstable();
    assert_eq!(tones, [(1, 64, true, false), (6, 40, false, true)]);
}

#[test]
fn explicit_gp7_keeps_independent_marks_on_one_chord() {
    let gp7 = package(&gpif(MIXED).replace("8.1.4", "7.2"));
    assert_mixed_chord(&gp7, SourceFormat::Gp7, "7.2");
}

#[test]
fn explicit_gp8_keeps_independent_marks_on_one_chord() {
    assert_mixed_chord(MIXED, SourceFormat::Gp8, "8.1.4");
    let reordered = package(&gpif(MIXED).replace("<Notes>1 0</Notes>", "<Notes>0 1</Notes>"));
    assert_mixed_chord(&reordered, SourceFormat::Gp8, "8.1.4");
}

#[test]
fn single_marks_and_track_preset_keep_their_own_meaning() {
    let xml = gpif(MIXED);
    let unmarked = xml.replace(PALM, "").replace(RING, "");
    let baseline = prepare(worker(&package(&unmarked)));
    assert!(baseline.report.editable, "{:?}", baseline.report);
    let identities = |result: &Prepared| {
        result
            .associations
            .iter()
            .map(|item| (item.note, item.event, item.location))
            .collect::<Vec<_>>()
    };
    for (source, ring, palm, preset) in [
        (xml.replace(PALM, ""), 1, 0, false),
        (xml.replace(RING, ""), 0, 1, false),
        (
            unmarked.replace("</GeneralMidi>", "</GeneralMidi><PalmMute>0.3</PalmMute>"),
            0,
            0,
            true,
        ),
    ] {
        let wire = worker(&package(&source));
        let result = prepare(wire.clone());
        assert!(result.report.editable, "{:?}", result.report);
        assert_eq!(identities(&result), identities(&baseline));
        let project = result.project.unwrap();
        assert_eq!(
            project
                .describe_notes()
                .filter(|note| note.let_ring())
                .count(),
            ring
        );
        assert_eq!(
            project
                .describe_notes()
                .filter(|note| note.palm_mute())
                .count(),
            palm
        );
        for (capability, code, present) in [
            ("letRing", "gpLetRingPreview", ring > 0),
            ("palmMute", "gpPalmMutePreview", palm > 0),
        ] {
            assert_eq!(
                result
                    .report
                    .capabilities
                    .iter()
                    .any(|name| name == capability),
                present
            );
            assert_eq!(
                result
                    .report
                    .diagnostics
                    .iter()
                    .any(|item| item.code == code),
                present
            );
        }
        assert_eq!(
            result
                .report
                .diagnostics
                .iter()
                .any(|item| item.code == "gpStaticSound"),
            preset
        );
        if preset {
            assert!(wire.pointer(PROOF_TONES).is_none());
        }
    }
}

#[test]
fn reused_palm_mute_definition_resolves_per_part_and_beat() {
    let xml = gpif(DUO).replacen(
        "</Properties></Note>",
        &format!("{PALM}</Properties></Note>"),
        1,
    );
    let wire = worker(&package(&xml));
    let proof = wire.pointer(PROOF_TONES).unwrap().as_array().unwrap();
    assert_eq!(proof.len(), 3);
    assert!(proof.iter().all(|tone| tone["kind"] == "palmMute"));
    let result = prepare(wire);
    assert!(result.report.editable, "{:?}", result.report);
    let project = result.project.unwrap();
    let expected = [at_beat(1, 1), at_beat(2, 1), at_beat(2, 2)];
    assert_eq!(result.associations.len(), expected.len());
    let mut notes = HashSet::new();
    let mut events = HashSet::new();
    for (association, location) in result.associations.iter().zip(expected) {
        let note = project.describe_note(association.note).unwrap();
        assert_eq!(association.location, location);
        assert_eq!(note.midi(), Some(64));
        assert!(note.palm_mute());
        assert!(!note.let_ring());
        assert!(notes.insert(association.note));
        assert_eq!(association.event, Some(note.event));
        assert!(events.insert(note.event));
    }
}

#[test]
fn malformed_palm_mute_and_same_tone_conflict_are_located() {
    let xml = gpif(MIXED);
    for (mark, code) in [
        (
            r#"<Property name="PalmMuted"><Enable>false</Enable></Property>"#,
            "gpPalmMute",
        ),
        (
            r#"<Property name="PalmMuted" extra="1"><Enable/></Property>"#,
            "gpPalmMute",
        ),
        (
            r#"<Property name="PalmMuted">extra<Enable/></Property>"#,
            "gpPalmMute",
        ),
        (
            r#"<Property name="PalmMuted"><Enable extra="1"/></Property>"#,
            "gpPalmMute",
        ),
        (
            r#"<Property name="PalmMuted"><Enable><Nested/></Enable></Property>"#,
            "gpPalmMute",
        ),
        (
            r#"<Property name="PalmMuted"><Enable/><Enable/></Property>"#,
            "gpPalmMute",
        ),
        (
            r#"<Property name="PalmMuted"><Disable/></Property>"#,
            "gpPalmMute",
        ),
        (r#"<Property name="PalmMuted"/>"#, "gpPalmMute"),
        (&format!("{PALM}{PALM}"), "gpStructure"),
        (
            r#"<Property name="PalmMuted"><Enable/></Property></Properties><LetRing/><Properties>"#,
            "gpStructure",
        ),
    ] {
        let result = prepare(worker(&package(&xml.replace(PALM, mark))));
        assert!(!result.report.editable, "{:?}", result.report);
        assert!(result.project.is_none());
        assert_eq!(
            diagnostic(&result, code).location,
            Some(FIRST_BEAT),
            "{mark}"
        );
    }

    let conflict = xml.replace(
        "</Properties><LetRing />",
        &format!("{PALM}</Properties><LetRing />"),
    );
    let result = prepare(worker(&package(&conflict)));
    assert!(!result.report.editable, "{:?}", result.report);
    assert!(result.project.is_none());
    assert_eq!(
        diagnostic(&result, "gpMarkConflict").location,
        Some(FIRST_BEAT)
    );
}

#[test]
fn explicit_version_is_required_for_each_mark() {
    let xml = gpif(MIXED).replace(RING, "");
    for (header, format) in [
        ("", SourceFormat::GpFamily),
        (
            "<Encoding><EncodingDescription>GP8</EncodingDescription></Encoding>",
            SourceFormat::Gp8,
        ),
    ] {
        let result = prepare(worker(&package(
            &xml.replace("<GPVersion>8.1.4</GPVersion>", header),
        )));
        assert!(!result.report.editable, "{:?}", result.report);
        assert_eq!(result.report.source.format, format);
        assert_eq!(result.report.source.version, None);
        let loss = diagnostic(&result, "gpPalmMute");
        assert_eq!(loss.location, Some(FIRST_BEAT));
        assert!(loss.review_only_cause);
        assert!(
            result
                .project
                .unwrap()
                .describe_notes()
                .all(|note| !note.palm_mute())
        );
    }
}

fn refused(wire: Json) {
    let result = prepare(wire);
    assert!(!result.report.editable, "{:?}", result.report);
    assert!(result.project.is_none(), "{:?}", result.report);
    assert!(result.associations.is_empty());
    diagnostic(&result, "gpMarkProof");
}

fn palm_index(wire: &Json, path: &str, field: &str, value: &Json) -> usize {
    wire.pointer(path)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .position(|item| item[field] == *value)
        .unwrap()
}

#[test]
fn host_checks_kind_location_and_stop_against_exact_palm_mute_occurrences() {
    let palm = gpif(MIXED).replace(RING, "");
    let wire = worker(&package(&palm));
    assert!(prepare(wire.clone()).report.editable);
    let index = palm_index(&wire, FIRST_CHORD, "mark", &json!("palmMute"));
    let note = format!("{FIRST_CHORD}/{index}");
    let other = format!("{FIRST_CHORD}/{}", 1 - index);
    let proof = format!("{PROOF_TONES}/0");
    assert_eq!(wire.pointer(&format!("{proof}/kind")).unwrap(), "palmMute");
    for (path, value) in [
        (format!("{note}/mark"), Json::Null),
        (format!("{note}/stop/fret"), json!(1)),
        (format!("{note}/location/element"), json!(2)),
        (format!("{proof}/kind"), json!("letRing")),
        (format!("{proof}/location/part"), json!(2)),
        (format!("{proof}/location/staff"), json!(2)),
        (format!("{proof}/location/voice"), json!(2)),
        (format!("{proof}/location/measure"), json!(2)),
        (format!("{proof}/location/element"), json!(2)),
        (format!("{proof}/stop/string"), json!(1)),
        (format!("{proof}/stop/fret"), json!(1)),
        ("/gp_qualification/marks/version".into(), json!("8.1")),
    ] {
        let mut changed = wire.clone();
        *changed.pointer_mut(&path).unwrap() = value;
        refused(changed);
    }

    let mut changed_kind = wire.clone();
    changed_kind.pointer_mut(&note).unwrap()["mark"] = json!("letRing");
    refused(changed_kind);

    let mut dual = wire.clone();
    dual.pointer_mut(&note).unwrap()["let_ring"] = json!(true);
    assert!(serde_json::from_value::<Candidate>(dual).is_err());
    let duplicate_mark = wire.to_string().replacen(
        r#""mark":"palmMute""#,
        r#""mark":"palmMute","mark":"letRing""#,
        1,
    );
    assert!(serde_json::from_str::<Candidate>(&duplicate_mark).is_err());

    let mut extra_note = wire.clone();
    extra_note.pointer_mut(&other).unwrap()["mark"] = json!("palmMute");
    refused(extra_note);

    let mut wrong_beat = wire.clone();
    wrong_beat.pointer_mut(&note).unwrap()["location"]["element"] = json!(2);
    wrong_beat.pointer_mut(&proof).unwrap()["location"]["element"] = json!(2);
    refused(wrong_beat);

    let mut no_proof = wire.clone();
    no_proof["gp_qualification"]
        .as_object_mut()
        .unwrap()
        .remove("marks");
    refused(no_proof);

    for duplicate in [true, false] {
        let mut extra_proof = wire.clone();
        let tones = extra_proof
            .pointer_mut(PROOF_TONES)
            .unwrap()
            .as_array_mut()
            .unwrap();
        let mut extra = tones[0].clone();
        if !duplicate {
            extra["stop"]["string"] = json!(1);
        }
        tones.push(extra);
        refused(extra_proof);
    }

    let mut mixed = worker(MIXED);
    let removed = palm_index(&mixed, PROOF_TONES, "kind", &json!("palmMute"));
    mixed
        .pointer_mut(PROOF_TONES)
        .unwrap()
        .as_array_mut()
        .unwrap()
        .remove(removed);
    refused(mixed);
}

fn assert_structural_review(xml: &str, code: &str, early: bool, length: i64, events: usize) {
    for version in ["7.2", "8.1.4"] {
        let versioned = xml.replace("8.1.4", version);
        for (ring, palm) in [(true, true), (false, false), (true, false), (false, true)] {
            let mut input = versioned.clone();
            if !ring {
                input = input.replace(RING, "");
            }
            if !palm {
                input = input.replace(PALM, "");
            }
            let wire = worker(&package(&input));
            let result = prepare(wire.clone());
            assert!(
                !result.report.editable,
                "{version}, ring {ring}, palm {palm}"
            );
            assert_eq!(result.report.fatal, 0, "{:?}", result.report);
            let structure = diagnostic(&result, code);
            assert!(structure.review_only_cause, "{:?}", result.report);
            assert_eq!(structure.location.map(|found| found.measure), Some(1));
            assert!(
                !result
                    .report
                    .capabilities
                    .iter()
                    .any(|name| matches!(name.as_str(), "letRing" | "palmMute"))
            );
            assert_eq!(
                wire.pointer(PROOF_TONES).is_some(),
                !early && (ring || palm)
            );
            if early {
                for (present, note_code) in [(ring, "gpLetRing"), (palm, "gpPalmMute")] {
                    if present {
                        let found = diagnostic(&result, note_code);
                        assert_eq!(found.location, Some(FIRST_BEAT));
                        assert!(!found.review_only_cause);
                    }
                }
            }
            let project = result.project.unwrap();
            let measure = &project.timeline().measures()[0];
            assert_eq!(measure.actual_length().value().numerator(), length);
            assert_eq!(
                measure.kind() == librecompose_project_core::MeasureKind::Pickup,
                code == "pickupDisplay"
            );
            assert_eq!(
                project.timeline().repeat_markers().len(),
                usize::from(code == "repeatDisplay")
            );
            let voice = &project.score().unwrap().parts()[0].staves()[0].voices()[0];
            assert_eq!(voice.events().len(), events);
            assert_eq!(
                voice.events().last().unwrap().is_rest(),
                code != "pickupDisplay"
            );
            assert_eq!(result.associations.len(), 4);
            assert_eq!(
                project
                    .describe_notes()
                    .filter(|note| note.let_ring())
                    .count(),
                usize::from(!early && ring)
            );
            assert_eq!(
                project
                    .describe_notes()
                    .filter(|note| note.palm_mute())
                    .count(),
                usize::from(!early && palm)
            );
        }
    }
}

#[test]
fn written_repeat_stays_reviewable_with_guitar_marks() {
    let repeated = gpif(MIXED).replace(
        "</MasterBar>",
        r#"<Repeat start="true" end="true" count="2"/></MasterBar>"#,
    );
    assert_structural_review(&repeated, "repeatDisplay", true, 4, 4);

    let eligible = worker(MIXED);
    let mut forged = worker(&package(&repeated));
    forged["gp_qualification"] = eligible["gp_qualification"].clone();
    *forged.pointer_mut(FIRST_CHORD).unwrap() = eligible.pointer(FIRST_CHORD).unwrap().clone();
    refused(forged);
}

#[test]
fn incomplete_meter_stays_reviewable_with_guitar_marks() {
    let incomplete = gpif(MIXED).replace("<Time>4/4</Time>", "<Time>5/4</Time>");
    assert_structural_review(&incomplete, "incompleteRhythm", false, 5, 4);

    let mut invalid = worker(&package(&incomplete));
    let muted = palm_index(&invalid, PROOF_TONES, "kind", &json!("palmMute"));
    invalid.pointer_mut(PROOF_TONES).unwrap()[muted]["kind"] = json!("letRing");
    refused(invalid);
}

fn pickup() -> String {
    gpif(MIXED)
        .replace("</MasterTrack>", "<Anacrusis/></MasterTrack>")
        .replace("<Beats>0 1 2 3</Beats>", "<Beats>0 1 2</Beats>")
}

#[test]
fn written_pickup_stays_reviewable_with_guitar_marks() {
    let clean = pickup().replace(r#"<Beat id="3"><Rhythm ref="0" /></Beat>"#, "");
    assert_structural_review(&clean, "pickupDisplay", true, 3, 3);
}

#[test]
fn pickup_keeps_an_independent_profile_loss_first() {
    let result = prepare(worker(&package(&pickup())));
    assert!(!result.report.editable);
    assert_eq!(result.report.fatal, 0, "{:?}", result.report);
    assert!(result.project.is_some());
    let cause = diagnostic(&result, "gpProfile");
    assert!(cause.message.contains("unreferenced"));
    assert!(cause.review_only_cause);
    assert!(!diagnostic(&result, "pickupDisplay").review_only_cause);
    assert!(!diagnostic(&result, "gpLetRing").review_only_cause);
    assert!(!diagnostic(&result, "gpPalmMute").review_only_cause);
}

#[test]
fn candidate_refuses_unknown_note_fields_in_an_ordinary_envelope() {
    let ordinary = gpif(MIXED).replace(PALM, "").replace(RING, "");
    let wire = worker(&package(&ordinary));
    assert_eq!(wire["schema"], 5);
    assert!(prepare(wire.clone()).report.editable);
    for key in ["palmMute", "future_note_mark"] {
        let mut changed = wire.clone();
        changed.pointer_mut(FIRST_CHORD).unwrap()[0][key] = json!(true);
        let error = serde_json::from_value::<Candidate>(changed).unwrap_err();
        assert!(error.to_string().contains(key), "{error}");
    }
}

#[test]
fn corrupt_proof_reports_its_own_occurrence_or_no_location() {
    let xml = gpif(DUO).replacen(
        "</Properties></Note>",
        &format!("{PALM}</Properties></Note>"),
        1,
    );
    let wire = worker(&package(&xml));
    assert!(prepare(wire.clone()).report.editable);
    let mut bad_tone = wire.clone();
    bad_tone.pointer_mut(PROOF_TONES).unwrap()[2]["kind"] = json!("letRing");
    let result = prepare(bad_tone);
    assert!(result.project.is_none());
    assert_eq!(
        diagnostic(&result, "gpMarkProof").location,
        Some(at_beat(2, 2))
    );

    let second_part_note = "/score/parts/1/staves/0/voices/1/1/notes/0/location";
    let mut forged_address = wire.clone();
    *forged_address.pointer_mut(second_part_note).unwrap() = json!(at_beat(1, 1));
    let result = prepare(forged_address);
    assert!(result.project.is_none());
    assert_eq!(
        diagnostic(&result, "gpMarkProof").location,
        Some(at_beat(2, 2))
    );

    let mut wrong_beat = wire.clone();
    let location = json!(at_beat(2, 3));
    wrong_beat.pointer_mut(PROOF_TONES).unwrap()[2]["location"] = location.clone();
    *wrong_beat.pointer_mut(second_part_note).unwrap() = location;
    let result = prepare(wrong_beat);
    assert!(result.project.is_none());
    assert_eq!(
        diagnostic(&result, "gpMarkProof").location,
        Some(at_beat(2, 2))
    );

    let mut bad_version = wire;
    bad_version["gp_qualification"]["marks"]["version"] = json!("8.1");
    let result = prepare(bad_version);
    assert!(result.project.is_none());
    assert_eq!(diagnostic(&result, "gpMarkProof").location, None);
}

#[test]
fn duo_repeat_reports_the_structural_restriction_before_the_part_fallback() {
    let plain = gpif(DUO);
    let muted = plain.replacen(
        "</Properties></Note>",
        &format!("{PALM}</Properties></Note>"),
        1,
    );
    let repeat = |xml: &str| {
        xml.replace(
            "</MasterBar>",
            r#"<Repeat start="true" end="true" count="2"/></MasterBar>"#,
        )
    };
    for (xml, marked) in [(&plain, false), (&muted, true)] {
        let eligible = prepare(worker(&package(xml)));
        assert!(eligible.report.editable, "{:?}", eligible.report);
        let project = eligible.project.unwrap();
        assert_eq!(project.score().unwrap().parts().len(), 2);
        assert!(
            project
                .describe_notes()
                .all(|note| note.palm_mute() == marked)
        );

        let reviewed = prepare(worker(&package(&repeat(xml))));
        assert!(!reviewed.report.editable, "{:?}", reviewed.report);
        assert_eq!(reviewed.report.fatal, 0, "{:?}", reviewed.report);
        let structure = diagnostic(&reviewed, "repeatDisplay");
        assert!(structure.review_only_cause, "{:?}", reviewed.report);
        assert_eq!(
            structure.location,
            Some(Location {
                measure: 1,
                ..Location::default()
            })
        );
        assert!(!diagnostic(&reviewed, "partDisplay").review_only_cause);
        if marked {
            let disclosure = diagnostic(&reviewed, "gpPalmMute");
            assert_eq!(disclosure.location, Some(FIRST_BEAT));
            assert!(!disclosure.review_only_cause);
        }
        let project = reviewed.project.unwrap();
        assert_eq!(project.score().unwrap().parts().len(), 2);
        assert_eq!(project.timeline().repeat_markers().len(), 1);
        assert_eq!(reviewed.associations.len(), eligible.associations.len());
    }

    let independent = repeat(&muted).replacen(
        "</Properties></Note>",
        "</Properties><Vibrato>Wide</Vibrato></Note>",
        1,
    );
    let reviewed = prepare(worker(&package(&independent)));
    assert!(!reviewed.report.editable);
    assert_eq!(reviewed.report.fatal, 0, "{:?}", reviewed.report);
    assert!(reviewed.project.is_some());
    let cause = diagnostic(&reviewed, "gpVibrato");
    assert!(cause.review_only_cause);
    assert_eq!(cause.location, Some(FIRST_BEAT));
    assert!(!diagnostic(&reviewed, "repeatDisplay").review_only_cause);
}
