use std::{
    fs,
    io::{Cursor, Read, Write},
    os::unix::fs::PermissionsExt,
    sync::atomic::AtomicBool,
    time::Duration,
};

use librecompose_project_core::{FrettedVibrato, TransitionKind};
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;

use super::tests::{fixture_gp_response, real_gp_response};
use super::*;
use crate::import::{CANDIDATE_LIMIT, DETAIL_LIMIT, Location, Severity};

const SHIFT: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/transitions/sibling-shift.gp");
const CLEAN: &[u8] = include_bytes!("../../../../../tests/fixtures/import/transitions/clean.gp");
const COMBINED: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/transitions/sibling-vibrato.gp");
const TRANSITION_PROOF: &str = "written_transitions";
const VIBRATO_PROOF: &str = "written_vibrato";
const CLAIMS: [&str; 2] = ["gpWrittenTransitions", "gpWrittenVibrato"];
const PREVIEWS: [&str; 2] = ["gpTransitionPreview", "gpVibratoPreview"];
const TRANSITION_ERROR: &str = "gpTransitionProof";
const VIBRATO_ERROR: &str = "gpVibratoProof";
const EVENTS: &str = "/score/parts/0/staves/0/voices/1";

type Edit = (&'static str, fn(&mut Value));

fn response(source: &SourceUpload, receive: fn(&SourceUpload) -> Vec<u8>) -> Value {
    serde_json::from_slice(&receive(source)).unwrap()
}

fn decode_for(wire: &Value, bytes: &[u8], name: &str) -> Completion {
    let upload_id = Source::new(SourceFormat::MusicXml, name, bytes);
    decode_upload(&serde_json::to_vec(wire).unwrap(), &upload_id, Some(bytes))
}

#[test]
fn host_requires_named_fields_in_every_transition_proof_record() {
    let source = SourceUpload {
        name: "sibling-shift.gp".to_owned(),
        bytes: SHIFT.to_vec(),
    };
    let received = response(&source, fixture_gp_response);
    let decode = |wire: &Value| decode_for(wire, &source.bytes, &source.name);
    assert!(decode(&received).unwrap().report.editable);

    let proof = "/gp_qualification/written_transitions";
    let records: [(&str, &[&str]); 9] = [
        (
            "",
            &[
                "format",
                "version",
                "content_id",
                "container",
                "program",
                "bars",
                "links",
            ],
        ),
        ("/bars/0", &["key", "beats"]),
        ("/bars/0/beats/0", &["dynamic", "tones"]),
        ("/bars/0/beats/0/tones/0", &["stop", "written"]),
        ("/bars/0/beats/0/tones/0/stop", &["string", "fret"]),
        (
            "/bars/0/beats/0/tones/0/written",
            &["step", "alteration", "octave"],
        ),
        ("/links/0", &["from", "to", "kind"]),
        (
            "/links/0/from",
            &["part", "staff", "voice", "measure", "beat", "string"],
        ),
        (
            "/links/0/to",
            &["part", "staff", "voice", "measure", "beat", "string"],
        ),
    ];
    let mut unexpected = Vec::new();
    for (record, fields) in records {
        let pointer = format!("{proof}{record}");
        let mut positional = received.clone();
        let value = positional.pointer_mut(&pointer).unwrap();
        assert_eq!(value.as_object().unwrap().len(), fields.len());
        *value = Value::Array(fields.iter().map(|field| value[*field].clone()).collect());
        if decode(&positional)
            .err()
            .is_none_or(|error| error.reason != "importResponse")
        {
            unexpected.push(format!("positional record at {pointer}"));
        }

        let mut extra = received.clone();
        extra.pointer_mut(&pointer).unwrap()["extra"] = json!(0);
        if decode(&extra)
            .err()
            .is_none_or(|error| error.reason != "importResponse")
        {
            unexpected.push(format!("unknown key at {pointer}"));
        }
    }

    let mut positional_edge = received;
    let edge = &mut positional_edge["score"]["gp_transitions"][0];
    *edge = json!([edge["from"], edge["to"], edge["kind"]]);
    if decode(&positional_edge)
        .err()
        .is_none_or(|error| error.reason != "importResponse")
    {
        unexpected.push("positional record at /score/gp_transitions/0".into());
    }
    assert!(unexpected.is_empty(), "{unexpected:?}");
}

#[test]
fn host_rejects_altered_real_worker_transition_proof_and_prepared_data() {
    let source = SourceUpload {
        name: "sibling-shift.gp".to_owned(),
        bytes: SHIFT.to_vec(),
    };
    let received = response(&source, real_gp_response);
    let decode = |wire: &Value| decode_for(wire, &source.bytes, &source.name);
    let valid = decode(&received).unwrap();
    assert!(valid.report.editable, "{:?}", valid.report);
    assert_eq!(
        valid.project.unwrap().score().unwrap().transitions().len(),
        1
    );
    let rejected = |wire: &Value, title| {
        let invalid = decode(wire).unwrap();
        assert!(invalid.project.is_none(), "{title}");
        assert!(!invalid.report.editable, "{title}");
        assert!(
            invalid
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == "gpTransitionProof"),
            "{title}: {:?}",
            invalid.report
        );
    };

    let proof_alterations: [Edit; 10] = [
        ("version", |p| p["version"] = json!("7.3")),
        ("format", |p| p["format"] = json!("gp8")),
        ("content id", |p| p["content_id"] = json!("sha256:0")),
        ("invalid program", |p| p["program"] = json!(26)),
        ("score key", |p| p["bars"][0]["key"] = json!(0)),
        ("different sibling fret", |p| {
            p["bars"][0]["beats"][0]["tones"][0]["stop"]["fret"] = json!(1)
        }),
        ("different physical string", |p| {
            p["links"][0]["to"]["string"] = json!(1)
        }),
        ("different endpoint location", |p| {
            p["links"][0]["from"]["beat"] = json!(2)
        }),
        ("different technique", |p| {
            p["links"][0]["kind"] = json!("legatoSlide")
        }),
        ("duplicate edge", |p| {
            let links = p["links"].as_array_mut().unwrap();
            links.push(links[0].clone());
        }),
    ];
    for (name, alter) in proof_alterations {
        let mut wire = received.clone();
        alter(&mut wire["gp_qualification"]["written_transitions"]);
        rejected(&wire, name);
    }

    let score_alterations: [Edit; 8] = [
        ("missing projected edge", |s| {
            s.as_object_mut().unwrap().remove("gp_transitions").unwrap();
        }),
        ("meter with equal total length", |s| {
            s["bars"][0]["beats"] = json!(2);
            s["bars"][0]["beat_type"] = json!(2);
        }),
        ("wrong onset", |s| {
            s["parts"][0]["staves"][0]["voices"]["1"][1]["onset"] = json!([3, 2])
        }),
        ("wrong duration", |s| {
            s["parts"][0]["staves"][0]["voices"]["1"][1]["length"] = json!([1, 2])
        }),
        ("wrong written value", |s| {
            s["parts"][0]["staves"][0]["voices"]["1"][1]["value"]["base"] = json!("eighth")
        }),
        ("missing chord sibling", |s| {
            s["parts"][0]["staves"][0]["voices"]["1"][0]["notes"]
                .as_array_mut()
                .unwrap()
                .pop();
        }),
        ("missing rest", |s| {
            s["parts"][0]["staves"][0]["voices"]["1"]
                .as_array_mut()
                .unwrap()
                .pop();
        }),
        ("wrong voice location", |s| {
            s["parts"][0]["staves"][0]["voices"]["1"][0]["notes"][0]["location"]["voice"] = json!(2)
        }),
    ];
    for (name, alter) in score_alterations {
        let mut wire = received.clone();
        alter(&mut wire["score"]);
        rejected(&wire, name);
    }

    // Even matching proof and payload cannot name a different physical lane,
    // jump across a written event or contradict descending pull-off semantics.
    for (name, alter) in [
        (
            "wrong direction",
            (|edge: &mut Value| edge["kind"] = json!("pullOff")) as fn(&mut Value),
        ),
        ("skipped event", |edge| edge["to"]["beat"] = json!(3)),
        ("cross-bar", |edge| edge["to"]["measure"] = json!(2)),
        ("mixed strings", |edge| edge["to"]["string"] = json!(1)),
    ] {
        let mut wire = received.clone();
        alter(&mut wire["gp_qualification"]["written_transitions"]["links"][0]);
        wire["score"]["gp_transitions"] =
            wire["gp_qualification"]["written_transitions"]["links"].clone();
        rejected(&wire, name);
    }
    let mut missing_proof = received.clone();
    let detached = missing_proof["gp_qualification"]
        .as_object_mut()
        .unwrap()
        .remove("written_transitions")
        .unwrap();
    rejected(&missing_proof, "missing proof");
    let mut no_claim = received.clone();
    let claims = no_claim["report"]["capabilities"].as_array_mut().unwrap();
    claims.retain(|name| name != "gpWrittenTransitions");
    rejected(&no_claim, "missing capability");
    let mut duplicate_claim = received.clone();
    duplicate_claim["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!("gpWrittenTransitions"));
    rejected(&duplicate_claim, "duplicate capability");
    let mut misplaced = missing_proof.clone();
    misplaced["score"]["written_transitions"] = detached;
    assert_eq!(decode(&misplaced).unwrap_err().reason, "importResponse");

    let clean = response(
        &SourceUpload {
            name: source.name.clone(),
            bytes: CLEAN.to_vec(),
        },
        real_gp_response,
    );
    let mut injected = clean.clone();
    injected["score"]["gp_transitions"] = received["score"]["gp_transitions"].clone();
    assert!(
        !decode_for(&injected, CLEAN, &source.name)
            .unwrap()
            .report
            .editable
    );
    assert!(
        decode_for(&clean, CLEAN, &source.name)
            .unwrap()
            .report
            .editable
    );
}

#[test]
fn host_binds_the_transition_report_and_proof_to_the_upload_and_zip_carrier() {
    let source = SourceUpload {
        name: "sibling-shift.gp".to_owned(),
        bytes: SHIFT.to_vec(),
    };
    let received = response(&source, fixture_gp_response);
    for (name, bytes) in [("changed.gp", SHIFT), (source.name.as_str(), CLEAN)] {
        assert_eq!(
            decode_for(&received, bytes, name).unwrap_err().reason,
            "importResponse"
        );
    }
    for carrier in [b"BCFS".as_slice(), b"BCFZ"] {
        let mut different = received.clone();
        // Give the altered response the matching byte digest. The carrier
        // check still catches the mismatch without decoding original GPIF.
        let id = Source::new(SourceFormat::MusicXml, &source.name, carrier).content_id;
        different["report"]["source"]["contentId"] = json!(id);
        different["gp_qualification"]["written_transitions"]["content_id"] = json!(id);
        assert_eq!(
            decode_for(&different, carrier, &source.name)
                .unwrap_err()
                .reason,
            "importResponse"
        );
    }
    for carrier in ["bcfs", "bcfz"] {
        let mut different = received.clone();
        different["gp_qualification"]["written_transitions"]["container"] = json!(carrier);
        assert_eq!(
            decode_for(&different, SHIFT, &source.name)
                .unwrap_err()
                .reason,
            "importResponse"
        );
    }
}

pub(super) fn gp7_program_25(
    input: &[u8],
    with_layout: bool,
    prepare: impl FnOnce(String) -> String,
) -> Vec<u8> {
    let path = "Content/score.gpif";
    let mut source = zip::ZipArchive::new(Cursor::new(input)).unwrap();
    let mut gpif = String::new();
    source
        .by_name(path)
        .unwrap()
        .read_to_string(&mut gpif)
        .unwrap();
    let mut edited = gpif.replacen("<Program>24</Program>", "<Program>25</Program>", 1);
    assert_ne!(edited, gpif);
    edited = prepare(edited);
    if with_layout {
        edited = edited
            .replacen("<GPIF>", "<GPIF><Score><Title>Layout Exercise</Title></Score>", 1)
            .replacen("</Track>", "<Color>11 22 33</Color></Track>", 1)
            .replacen("</Properties></Staff>", "<Name>Layout Exercise Staff</Name></Properties></Staff>", 1)
            .replacen("</MasterBar>", r#"<XProperties><XProperty id="1124073984"><Double>1.2</Double></XProperty></XProperties></MasterBar>"#, 1)
            .replacen("</Bar>", r#"<XProperties><XProperty id="1124139520"><Double>1.3</Double></XProperty></XProperties></Bar>"#, 1);
    }

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [("VERSION", b"7.0".as_slice()), (path, edited.as_bytes())] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    if with_layout {
        zip.start_file("Content/BinaryStylesheet", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&[0]).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn combined_program_25(with_layout: bool) -> SourceUpload {
    SourceUpload {
        name: "sibling-vibrato.gp".to_owned(),
        bytes: gp7_program_25(COMBINED, with_layout, |xml| xml),
    }
}

fn combined_upload() -> SourceUpload {
    SourceUpload {
        name: "sibling-vibrato.gp".to_owned(),
        bytes: COMBINED.to_vec(),
    }
}

fn occurrence(measure: u16, element: u32) -> Location {
    Location {
        part: 1,
        staff: 1,
        voice: 1,
        measure,
        element,
    }
}

fn combined_control(
    source: &SourceUpload,
    program: u8,
    receive: fn(&SourceUpload) -> Vec<u8>,
) -> Value {
    let bytes = receive(source);
    let received: Value = serde_json::from_slice(&bytes).unwrap();
    for proof in [TRANSITION_PROOF, VIBRATO_PROOF] {
        assert_eq!(
            received["gp_qualification"][proof]["program"], program,
            "{received}"
        );
    }
    let expected = Source::new(SourceFormat::MusicXml, &source.name, &source.bytes);
    let valid = decode_upload(&bytes, &expected, Some(&source.bytes)).unwrap();
    assert!(valid.report.editable, "{:?}", valid.report);
    let project = valid.project.unwrap();
    for claim in CLAIMS {
        assert_eq!(
            valid
                .report
                .capabilities
                .iter()
                .filter(|c| *c == claim)
                .count(),
            1
        );
    }
    let host_codes = valid.report.diagnostics.iter().map(|d| d.code.as_str());
    assert_eq!(
        host_codes
            .clone()
            .filter(|code| PREVIEWS.contains(code))
            .collect::<Vec<_>>(),
        PREVIEWS
    );
    assert_eq!(
        host_codes.filter(|&code| code == "gpMidiProgram").count(),
        usize::from(program == 25)
    );
    assert!(
        received["report"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| !PREVIEWS.iter().any(|preview| d["code"] == *preview))
    );

    let [link] = project.score().unwrap().transitions() else {
        panic!("one checked Shift slide");
    };
    assert_eq!(link.kind(), TransitionKind::ShiftSlide);
    let locate = |measure, beat, string, fret, midi, width| {
        let note = project
            .describe_notes()
            .find(|note| {
                note.fingering()
                    .is_some_and(|stop| stop.string().get() == string && stop.fret().get() == fret)
            })
            .unwrap();
        let association = valid
            .associations
            .iter()
            .find(|row| row.note == note.note)
            .unwrap();
        assert_eq!(association.location, occurrence(measure, beat));
        assert_eq!(association.event, Some(note.event));
        assert_eq!(note.midi(), Some(midi));
        assert_eq!(note.vibrato(), width);
        note.note
    };
    assert_eq!(link.from(), locate(1, 4, 1, 0, 64, None));
    let sibling = locate(1, 4, 2, 5, 64, Some(FrettedVibrato::Wide));
    assert_eq!(link.to(), locate(2, 1, 1, 3, 67, None));
    assert_ne!(link.from(), sibling);
    assert_eq!(valid.associations.len(), 3);
    received
}

fn refused(source: &SourceUpload, wire: &Value, label: &str, code: &str) -> Prepared {
    let invalid = decode_for(wire, &source.bytes, &source.name).unwrap();
    assert!(!invalid.report.editable, "{label}");
    assert!(invalid.project.is_none(), "{label}");
    assert!(invalid.associations.is_empty(), "{label}");
    assert_eq!(
        invalid
            .report
            .diagnostics
            .iter()
            .filter(|row| row.severity == Severity::Fatal)
            .map(|row| row.code.as_str())
            .collect::<Vec<_>>(),
        [code],
        "{label}: {:?}",
        invalid.report
    );
    assert!(
        invalid.report.capabilities.iter().all(|claim| {
            !CLAIMS.contains(&claim.as_str()) && !PREVIEWS.contains(&claim.as_str())
        }),
        "{label}: {:?}",
        invalid.report
    );
    assert!(
        invalid
            .report
            .diagnostics
            .iter()
            .all(|row| !PREVIEWS.contains(&row.code.as_str())),
        "{label}: {:?}",
        invalid.report
    );
    invalid
}

pub(super) fn add_diagnostic(
    wire: &mut Value,
    severity: &str,
    code: &str,
    location: Option<Location>,
) {
    let report = &mut wire["report"];
    let count = if severity == "fatal" {
        "fatal"
    } else {
        "losses"
    };
    report[count] = json!(report[count].as_u64().unwrap() + 1);
    report["diagnostics"].as_array_mut().unwrap().push(json!({
        "severity": severity, "code": code, "message": "Test worker diagnostic.", "location": location
    }));
}

pub(super) const LABEL_AND_DISPLAY: [&str; 5] = [
    "gpTrackLabel",
    "gpKeyDisplay",
    "gpTuningDisplay",
    "gpTempoLabel",
    "gpSoundLabel",
];

pub(super) fn layout_proof_rejections(received: &Value) -> Vec<(&'static str, Value)> {
    let rows = received["report"]["diagnostics"].as_array().unwrap();
    let bar_rows: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| (row["code"] == "gpBarLayout").then_some(index))
        .collect();
    let [master, track] = *bar_rows.as_slice() else {
        panic!("two scoped layout rows: {received}")
    };
    assert_eq!(received["score"]["bars"].as_array().unwrap().len(), 2);
    let mut duplicate_master = received.clone();
    add_diagnostic(
        &mut duplicate_master,
        "loss",
        "gpBarLayout",
        Some(Location {
            measure: 2,
            ..Location::default()
        }),
    );
    // Both master rows precede the track row, so order alone cannot cause a refusal.
    duplicate_master["report"]["diagnostics"]
        .as_array_mut()
        .unwrap()[master + 1..]
        .rotate_right(1);
    let mut rejects = vec![("second master bar layout at measure two", duplicate_master)];
    for (label, code, location) in [
        (
            "second track layout from a rest beat",
            "gpBarLayout",
            Some(occurrence(2, 4)),
        ),
        ("unknown code", "gpUnknownLayout", Some(Location::default())),
    ] {
        let mut wire = received.clone();
        add_diagnostic(&mut wire, "loss", code, location);
        rejects.push((label, wire));
    }
    for code in [
        "gpArchiveLayout",
        "gpScoreLayout",
        "gpTrackLayout",
        "gpStaffLayout",
        "gpMidiProgram",
    ] {
        let row = rows.iter().find(|row| row["code"] == code).unwrap();
        let mut wire = received.clone();
        add_diagnostic(
            &mut wire,
            "loss",
            code,
            serde_json::from_value(row["location"].clone()).unwrap(),
        );
        rejects.push((code, wire));
    }
    for (label, index, location) in [
        ("wrong master bar scope", master, json!(occurrence(1, 0))),
        (
            "ambiguous bar scope",
            track,
            json!(Location {
                part: 0,
                ..occurrence(1, 1)
            }),
        ),
        ("missing location", master, Value::Null),
        ("measure zero", master, json!(Location::default())),
        ("measure outside score", track, json!(occurrence(3, 1))),
        ("beat zero", track, json!(occurrence(2, 0))),
        ("beat outside bar", track, json!(occurrence(2, 5))),
    ] {
        let mut wire = received.clone();
        wire["report"]["diagnostics"][index]["location"] = location;
        rejects.push((label, wire));
    }
    for code in [
        "gpArchiveLayout",
        "gpScoreLayout",
        "gpTrackLayout",
        "gpStaffLayout",
    ] {
        let index = rows.iter().position(|row| row["code"] == code).unwrap();
        let mut wire = received.clone();
        wire["report"]["diagnostics"][index]["location"] = json!(occurrence(1, 1));
        rejects.push((code, wire));
    }
    let mut reversed = received.clone();
    reversed["report"]["diagnostics"]
        .as_array_mut()
        .unwrap()
        .swap(master, track);
    rejects.push(("reversed master and track scopes", reversed));
    rejects
}

fn tone_on_string(tones: &mut Value, string: u8) -> &mut Value {
    tones
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|tone| tone["stop"]["string"] == string)
        .unwrap()
}

#[test]
fn host_reconstructs_the_combination_and_checks_both_real_acoustic_programs() {
    for (source, program, other) in [
        (combined_upload(), 24, 25),
        (combined_program_25(false), 25, 24),
    ] {
        let received = combined_control(&source, program, real_gp_response);
        for (proof, reason) in [
            (TRANSITION_PROOF, TRANSITION_ERROR),
            (VIBRATO_PROOF, VIBRATO_ERROR),
        ] {
            let mut swapped = received.clone();
            swapped["gp_qualification"][proof]["program"] = json!(other);
            refused(&source, &swapped, proof, reason);
        }

        let mut wrong_warning = received.clone();
        if program == 24 {
            add_diagnostic(
                &mut wrong_warning,
                "loss",
                "gpMidiProgram",
                Some(occurrence(0, 0)),
            );
        } else {
            let report = &mut wrong_warning["report"];
            let diagnostics = report["diagnostics"].as_array_mut().unwrap();
            let original_count = diagnostics.len();
            diagnostics.retain(|d| d["code"] != "gpMidiProgram");
            assert_eq!(diagnostics.len() + 1, original_count);
            report["losses"] = json!(report["losses"].as_u64().unwrap() - 1);
        }
        refused(
            &source,
            &wrong_warning,
            "program warning mismatch",
            TRANSITION_ERROR,
        );
    }
}

#[test]
fn host_checks_layout_disclosures_in_a_real_combined_response() {
    let source = combined_program_25(true);
    let received = combined_control(&source, 25, real_gp_response);
    let decode = |wire: &Value| decode_for(wire, &source.bytes, &source.name);
    let rows = received["report"]["diagnostics"].as_array().unwrap();
    assert_eq!(
        rows.iter()
            .filter(|row| row["code"] != "gpMidiProgram")
            .map(|row| row["code"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "gpArchiveLayout",
            "gpScoreLayout",
            "gpBarLayout",
            "gpTrackLayout",
            "gpStaffLayout",
            "gpBarLayout"
        ]
    );
    for (label, wire) in layout_proof_rejections(&received) {
        refused(&source, &wire, label, TRANSITION_ERROR);
    }

    let mut repeated_labels = received.clone();
    for code in LABEL_AND_DISPLAY {
        add_diagnostic(&mut repeated_labels, "loss", code, None);
        add_diagnostic(&mut repeated_labels, "loss", code, None);
    }
    let valid = decode(&repeated_labels).unwrap();
    assert!(
        valid.report.editable && valid.project.is_some(),
        "{:?}",
        valid.report
    );

    let mut elided = received.clone();
    for _ in rows.len()..DETAIL_LIMIT {
        add_diagnostic(&mut elided, "loss", "gpTrackLabel", None);
    }
    elided["report"]["omitted"] = json!(1);
    elided["report"]["losses"] = json!(DETAIL_LIMIT + 1);
    refused(
        &source,
        &elided,
        "coherent worker elision",
        TRANSITION_ERROR,
    );
}

#[test]
fn host_rejects_incomplete_combined_evidence_at_the_first_failing_boundary() {
    let source = combined_upload();
    let received = combined_control(&source, 24, fixture_gp_response);
    for (proof, claim, reason) in [
        (TRANSITION_PROOF, CLAIMS[0], TRANSITION_ERROR),
        (VIBRATO_PROOF, CLAIMS[1], VIBRATO_ERROR),
    ] {
        let mut absent = received.clone();
        absent["gp_qualification"]
            .as_object_mut()
            .unwrap()
            .remove(proof)
            .unwrap();
        // Removing the vibrato proof while leaving its projected width makes
        // the earlier transition proof encounter an unsupported standalone mark.
        refused(&source, &absent, proof, TRANSITION_ERROR);

        let mut no_claim = received.clone();
        no_claim["report"]["capabilities"]
            .as_array_mut()
            .unwrap()
            .retain(|value| value != claim);
        refused(&source, &no_claim, "missing claim", reason);

        let mut duplicate = received.clone();
        duplicate["report"]["capabilities"]
            .as_array_mut()
            .unwrap()
            .push(json!(claim));
        refused(&source, &duplicate, "duplicate claim", reason);

        for (field, wrong) in [
            ("version", "7.3"),
            ("format", "gp8"),
            ("content_id", "sha256:0"),
        ] {
            let mut altered = received.clone();
            altered["gp_qualification"][proof][field] = json!(wrong);
            refused(&source, &altered, field, reason);
        }

        let mut carrier = received.clone();
        carrier["gp_qualification"][proof]["container"] = json!("bcfz");
        assert_eq!(
            decode_for(&carrier, &source.bytes, &source.name)
                .unwrap_err()
                .reason,
            "importResponse"
        );

        let qualification = received["gp_qualification"].as_object().unwrap();
        let record = format!("\"{proof}\":{}", qualification[proof]);
        let duplicate_proof =
            received
                .to_string()
                .replacen(&record, &format!("{record},{record}"), 1);
        assert_ne!(duplicate_proof, received.to_string());
        let expected = Source::new(SourceFormat::MusicXml, &source.name, &source.bytes);
        assert_eq!(
            decode_upload(duplicate_proof.as_bytes(), &expected, Some(&source.bytes))
                .unwrap_err()
                .reason,
            "importResponse",
            "duplicate {proof}"
        );
    }
    for (bytes, name) in [
        (CLEAN, source.name.as_str()),
        (source.bytes.as_slice(), "another.gp"),
    ] {
        assert_eq!(
            decode_for(&received, bytes, name).unwrap_err().reason,
            "importResponse"
        );
    }
}

#[test]
fn host_rejects_coherent_but_invalid_combined_endpoints_and_late_proof_failures() {
    let source = combined_upload();
    let received = combined_control(&source, 24, fixture_gp_response);
    let edits: [Edit; 5] = [
        ("destination in missing bar", |edge| {
            edge["to"]["measure"] = json!(3)
        }),
        ("destination beat overflow", |edge| {
            edge["to"]["beat"] = json!(u32::MAX)
        }),
        ("same-pitch sibling as origin", |edge| {
            edge["from"]["string"] = json!(2)
        }),
        ("wrong voice", |edge| edge["to"]["voice"] = json!(2)),
        ("reverse edge", |edge| {
            let from = edge["from"].clone();
            edge["from"] = edge["to"].clone();
            edge["to"] = from;
        }),
    ];
    for (label, alter) in edits {
        let mut wire = received.clone();
        let links = &mut wire["gp_qualification"][TRANSITION_PROOF]["links"];
        alter(&mut links[0]);
        wire["score"]["gp_transitions"] = links.clone();
        refused(&source, &wire, label, TRANSITION_ERROR);
    }

    let mut duplicate = received.clone();
    let links = duplicate["gp_qualification"][TRANSITION_PROOF]["links"]
        .as_array_mut()
        .unwrap();
    links.push(links[0].clone());
    duplicate["score"]["gp_transitions"] = json!(links);
    refused(&source, &duplicate, "duplicate edge", TRANSITION_ERROR);

    // Both records keep their original stop and spelling. Move the same width
    // off the unrelated string onto each endpoint, including the implicit target.
    for (bar, beat, event) in [(0, 3, 3), (1, 0, 4)] {
        let mut wire = received.clone();
        let bars = &mut wire["gp_qualification"][VIBRATO_PROOF]["bars"];
        let width = &mut tone_on_string(&mut bars[0]["beats"][3]["tones"], 2)["vibrato"];
        assert_eq!(*width, "wide");
        *width = json!("clear");
        let tone = tone_on_string(&mut bars[bar]["beats"][beat]["tones"], 1);
        assert_eq!(tone["vibrato"], "clear");
        tone["vibrato"] = json!("wide");

        let events = wire.pointer_mut(EVENTS).unwrap();
        let width = tone_on_string(&mut events[3]["notes"], 2)
            .as_object_mut()
            .unwrap()
            .remove("vibrato")
            .unwrap();
        assert_eq!(width, "wide");
        let note = tone_on_string(&mut events[event]["notes"], 1);
        assert!(note.get("vibrato").is_none());
        note["vibrato"] = width;

        let rejected = refused(
            &source,
            &wire,
            "endpoint width in proof and payload",
            TRANSITION_ERROR,
        );
        assert_eq!(
            rejected.report.diagnostics.last().unwrap().location,
            Some(occurrence(bar as u16 + 1, beat as u32 + 1))
        );
    }

    let mut absolute_ticks = received.clone();
    let ticks =
        &mut absolute_ticks["gp_qualification"][VIBRATO_PROOF]["bars"][1]["beats"][1]["ticks"];
    assert_eq!(*ticks, json!([960, 960, 960, 960]));
    *ticks = json!([4800, 960, 4800, 960]);
    let invalid = refused(
        &source,
        &absolute_ticks,
        "absolute ticks on the second-bar rest",
        VIBRATO_ERROR,
    );
    assert_eq!(
        invalid.report.diagnostics.last().unwrap().location,
        Some(occurrence(2, 2))
    );

    let mut unmatched_tempo = received.clone();
    assert!(unmatched_tempo["gp_qualification"]["opening_quarter_bpm"].is_null());
    unmatched_tempo["gp_qualification"]["opening_quarter_bpm"] = json!(120);
    refused(
        &source,
        &unmatched_tempo,
        "unmatched shared opening tempo",
        TRANSITION_ERROR,
    );
}

#[test]
fn host_withholds_both_techniques_for_early_notices_and_invalid_or_failed_envelopes() {
    let source = combined_upload();
    let received = combined_control(&source, 24, fixture_gp_response);
    for preview in PREVIEWS {
        let mut diagnostic = received.clone();
        add_diagnostic(&mut diagnostic, "loss", preview, None);
        refused(&source, &diagnostic, preview, TRANSITION_ERROR);

        let mut capability = received.clone();
        capability["report"]["capabilities"]
            .as_array_mut()
            .unwrap()
            .push(json!(preview));
        refused(&source, &capability, preview, TRANSITION_ERROR);
    }
    for (loss, location) in [
        ("gpSlide", occurrence(1, 4)),
        ("gpVibrato", occurrence(1, 4)),
    ] {
        let mut claimed = received.clone();
        add_diagnostic(&mut claimed, "loss", loss, Some(location));
        let rejected = refused(&source, &claimed, loss, TRANSITION_ERROR);
        assert!(
            rejected
                .report
                .diagnostics
                .iter()
                .any(|d| d.code == loss && d.location == Some(location))
        );
    }

    let mut no_score = received.clone();
    no_score["score"] = Value::Null;
    add_diagnostic(&mut no_score, "loss", PREVIEWS[0], None);
    refused(&source, &no_score, "no score", "missingScore");

    let mut failed = no_score.clone();
    failed["report"]["editable"] = json!(false);
    add_diagnostic(
        &mut failed,
        "fatal",
        "gpReaderRefused",
        Some(occurrence(2, 1)),
    );
    let prior = refused(
        &source,
        &failed,
        "already failed in worker",
        "gpReaderRefused",
    );
    assert_eq!(
        prior.report.diagnostics.last().unwrap().location,
        Some(occurrence(2, 1))
    );

    for (label, invalid) in [
        ("old schema", {
            let mut wire = failed.clone();
            wire["schema"] = json!(0);
            wire
        }),
        ("inconsistent report", {
            failed["report"]["fatal"] = json!(2);
            failed
        }),
    ] {
        refused(&source, &invalid, label, "invalidCandidate");
    }
}

#[test]
fn supervisor_refuses_the_first_byte_beyond_its_production_response_limit() {
    let scratch = tests::Scratch::new();
    let worker = scratch.path().join("worker");
    fs::write(
        &worker,
        "#!/usr/bin/sh\n/usr/bin/cat >/dev/null\nexec /usr/bin/head -c \"$3\" /dev/zero\n",
    )
    .unwrap();
    fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
    let run = |size: usize| {
        linux::parse(
            &worker,
            &SourceUpload {
                name: size.to_string(),
                bytes: COMBINED.to_vec(),
            },
            &AtomicBool::new(false),
            Duration::from_secs(10),
        )
    };
    assert_eq!(run(CANDIDATE_LIMIT).unwrap().len(), CANDIDATE_LIMIT);
    let rejected = run(CANDIDATE_LIMIT + 1).unwrap_err();
    assert_eq!(rejected.reason, "importResponse");
    assert_eq!(
        rejected.message,
        "The import worker's result exceeded the response limit."
    );
}
