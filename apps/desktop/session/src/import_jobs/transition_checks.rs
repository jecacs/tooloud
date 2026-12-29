use std::{sync::atomic::AtomicBool, time::Duration};

use serde_json::{Value, json};

use super::*;

const SHIFT: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/transitions/sibling-shift.gp");
const CLEAN: &[u8] = include_bytes!("../../../../../tests/fixtures/import/transitions/clean.gp");

fn response(source: &SourceUpload) -> Value {
    let response = linux::parse(
        &worker_path(),
        source,
        &AtomicBool::new(false),
        Duration::from_secs(10),
    )
    .unwrap();
    serde_json::from_slice(&response).unwrap()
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
    let received = response(&source);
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
    let received = response(&source);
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

    type Edit = (&'static str, fn(&mut Value));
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

    let clean = response(&SourceUpload {
        name: source.name.clone(),
        bytes: CLEAN.to_vec(),
    });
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
    let received = response(&source);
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
