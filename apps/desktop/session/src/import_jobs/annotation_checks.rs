use serde_json::{Value, json};

use super::*;

const PLAIN: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/beat-annotations/plain.gp");
const TEXT: &[u8] = include_bytes!("../../../../../tests/fixtures/import/beat-annotations/text.gp");
const CDATA: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/beat-annotations/text-cdata.gp");
const PADDED: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/beat-annotations/padded.gp");
const POSITIVE: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/beat-annotations/positive.gp");
const NAME: &str = "exercise.gp";
const CLAIM: &str = "gpBeatText";
const PROOF: &str = "/gp_qualification/written_beat_text";
const EVENTS: &str = "/score/parts/0/staves/0/voices/1";

fn response(bytes: &[u8]) -> Value {
    serde_json::to_value(crate::import::gp::parse_gp(NAME, bytes)).unwrap()
}

fn decode_raw(response: &[u8], bytes: &[u8]) -> Completion {
    let source = Source::new(SourceFormat::MusicXml, NAME, bytes);
    decode_upload(response, &source, Some(bytes))
}

fn decode_value(wire: &Value, bytes: &[u8]) -> Completion {
    decode_raw(&serde_json::to_vec(wire).unwrap(), bytes)
}

fn reject(wire: &Value, bytes: &[u8], mutation: &str) {
    let result = decode_value(wire, bytes).unwrap();
    assert!(
        !result.report.editable && result.project.is_none(),
        "{mutation}"
    );
    assert!(
        !result.report.capabilities.iter().any(|name| name == CLAIM),
        "{mutation}"
    );
    assert!(
        result
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "gpBeatTextProof"),
        "{mutation}: {:?}",
        result.report
    );
}

#[test]
fn host_rebuilds_each_text_occurrence_and_preserves_unmarked_wire_shape() {
    let plain = response(PLAIN);
    let unmarked = decode_value(&plain, PLAIN).unwrap();
    assert!(unmarked.report.editable && unmarked.project.is_some());
    assert!(plain.pointer(PROOF).is_none());
    assert!(
        plain
            .pointer(EVENTS)
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .all(|event| event.get("beat_text").is_none())
    );

    let marked = response(TEXT);
    let prepared = decode_value(&marked, TEXT).unwrap();
    assert!(prepared.report.editable, "{:?}", prepared.report);
    assert_eq!(
        prepared
            .report
            .capabilities
            .iter()
            .filter(|name| *name == CLAIM)
            .count(),
        1
    );
    let project = prepared.project.unwrap();
    let events = project.score().unwrap().parts()[0].staves()[0].voices()[0].events();
    assert_eq!(
        events
            .iter()
            .map(|event| event.beat_text().map(|text| text.as_str()))
            .collect::<Vec<_>>(),
        [Some("Lightly"), None, Some("Lightly"), None, None, None]
    );
    assert_ne!(events[0].id(), events[2].id());
    assert_ne!(events[0].notes()[0].id(), events[2].notes()[0].id());
    assert!(events[5].is_rest());
    assert!(!format!("{:?}", events[0]).contains("Lightly"));

    let cdata = decode_value(&response(CDATA), CDATA).unwrap();
    assert!(cdata.report.editable, "{:?}", cdata.report);
    let score = cdata
        .project
        .as_ref()
        .and_then(|project| project.score())
        .unwrap();
    let events = score.parts()[0].staves()[0].voices()[0].events();
    assert!(events[0].beat_text().is_none());
    assert_eq!(
        events[1].beat_text().map(|text| text.as_str()),
        Some("Café & \"e\u{301}\" grad — keep it light")
    );

    assert_eq!(
        decode_value(&marked, PLAIN).unwrap_err().reason,
        "importResponse"
    );
    let non_zip = b"BCFS unrelated source";
    let identity = Source::new(SourceFormat::GpFamily, NAME, non_zip);
    let mut altered = marked;
    altered["report"]["source"]["contentId"] = json!(identity.content_id);
    altered.pointer_mut(PROOF).unwrap()["content_id"] = json!(identity.content_id);
    assert_eq!(
        decode_value(&altered, non_zip).unwrap_err().reason,
        "importResponse"
    );
}

#[test]
fn host_checks_text_absence_score_facts_and_proof_before_approval() {
    let wire = response(TEXT);
    for (path, replacement) in [
        ("/report/source/version", json!("7.9")),
        ("/report/source/format", json!("gp8")),
        ("/gp_qualification/format", json!("gp6")),
        ("/gp_qualification/final_trailing_gap", json!(true)),
        ("/gp_qualification/opening_quarter_bpm", json!(240)),
        ("/gp_qualification/written_beat_text/version", json!("7.9")),
        (
            "/gp_qualification/written_beat_text/content_id",
            json!("sha256:0"),
        ),
        (
            "/gp_qualification/written_beat_text/score_digest/0",
            json!(
                256 - wire["gp_qualification"]["written_beat_text"]["score_digest"][0]
                    .as_u64()
                    .unwrap()
                    - 1
            ),
        ),
        (
            "/gp_qualification/written_beat_text/marks/1/index",
            json!(1),
        ),
        (
            "/gp_qualification/written_beat_text/marks/0/stop/fret",
            json!(2),
        ),
        (
            "/gp_qualification/written_beat_text/marks/0/text",
            json!("Another"),
        ),
        (
            "/score/parts/0/staves/0/voices/1/0/beat_text",
            json!("Another"),
        ),
        (
            "/score/parts/0/staves/0/voices/1/0/grace",
            json!({"sequence":0,"slashed":false}),
        ),
        (
            "/score/parts/0/staves/0/voices/1/1/notes/0/location/element",
            json!(1),
        ),
        (
            "/score/parts/0/staves/0/voices/1/1/notes/0/location/staff",
            json!(2),
        ),
        (
            "/score/parts/0/staves/0/voices/1/1/notes/0/stop/fret",
            json!(3),
        ),
        ("/score/parts/0/staves/0/voices/1/2/onset", json!([3, 2])),
        ("/score/parts/0/staves/0/voices/1/3/length", json!([1, 4])),
        ("/score/parts/0/staves/0/keys/0/1", json!(1)),
        ("/score/parts/0/capo", json!(1)),
    ] {
        let mut changed = wire.clone();
        *changed.pointer_mut(path).unwrap() = replacement;
        reject(&changed, TEXT, path);
    }

    for target in [1, 4, 5] {
        let mut changed = wire.clone();
        let events = changed.pointer_mut(EVENTS).unwrap().as_array_mut().unwrap();
        let text = events[0]
            .as_object_mut()
            .unwrap()
            .remove("beat_text")
            .unwrap();
        events[target]["beat_text"] = text;
        reject(&changed, TEXT, "moved mark");
    }
    let mut missing = wire.clone();
    missing.pointer_mut(EVENTS).unwrap()[2]
        .as_object_mut()
        .unwrap()
        .remove("beat_text");
    reject(&missing, TEXT, "missing repeated occurrence");

    let mut duplicate = wire.clone();
    let proof = duplicate.pointer_mut(PROOF).unwrap();
    proof["marks"][1] = proof["marks"][0].clone();
    reject(&duplicate, TEXT, "duplicate occurrence proof");
    let mut oversized = wire.clone();
    *oversized
        .pointer_mut(PROOF)
        .unwrap()
        .get_mut("marks")
        .unwrap() = json!(vec![wire.pointer(PROOF).unwrap()["marks"][0].clone(); 129]);
    reject(&oversized, TEXT, "129 proof marks");

    let mut removed = wire.clone();
    removed["gp_qualification"]
        .as_object_mut()
        .unwrap()
        .remove("written_beat_text");
    reject(&removed, TEXT, "marks and claim without proof");
    let mut no_claim = wire.clone();
    no_claim["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .retain(|claim| claim != CLAIM);
    reject(&no_claim, TEXT, "proof without claim");
    let mut duplicate_claim = wire.clone();
    duplicate_claim["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!(CLAIM));
    reject(&duplicate_claim, TEXT, "duplicate claim");

    let mut unmarked = response(PLAIN);
    unmarked["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!(CLAIM));
    reject(&unmarked, PLAIN, "bare claim");
    unmarked["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .pop();
    unmarked.pointer_mut(EVENTS).unwrap()[0]["beat_text"] = json!("Added");
    reject(&unmarked, PLAIN, "bare mark");

    let mut mixed = wire;
    mixed["gp_qualification"]["blank_suffix"] =
        response(PADDED)["gp_qualification"]["blank_suffix"].clone();
    reject(&mixed, TEXT, "mixed A and B qualification");
}

#[test]
fn text_wire_rejects_null_duplicates_bad_values_and_wrong_schema() {
    let wire = response(TEXT);
    let raw = serde_json::to_string(&wire).unwrap();
    for (field, invalid) in [
        (r#""beat_text":"Lightly""#, r#""beat_text":null"#),
        (r#""beat_text":"Lightly""#, r#""beat_text":"<Lightly>""#),
        (r#""beat_text":"Lightly""#, r#""beat_text":" Lightly""#),
        (
            r#""beat_text":"Lightly""#,
            r#""beat_text":"Lightly","beat_text":"Another""#,
        ),
        (r#""text":"Lightly""#, r#""text":null"#),
        (
            r#""text":"Lightly""#,
            r#""text":"Lightly","text":"Lightly""#,
        ),
        (
            r#""text":"Lightly""#,
            r#""text":"abcdefghijklmnopqrstuvwxyzABCDEFG""#,
        ),
        (r#""marks":["#, r#""marks":null,"marks":["#),
        (r#""voices":{"1":"#, r#""voices":{"01":[],"1":"#),
    ] {
        assert!(raw.contains(field));
        let changed = raw.replacen(field, invalid, 1);
        assert_eq!(
            decode_raw(changed.as_bytes(), TEXT).unwrap_err().reason,
            "importResponse"
        );
    }
    let mut proof_null = wire.clone();
    *proof_null.pointer_mut(PROOF).unwrap() = Value::Null;
    assert_eq!(
        decode_value(&proof_null, TEXT).unwrap_err().reason,
        "importResponse"
    );
    let mut proof_array = wire.clone();
    proof_array.pointer_mut(PROOF).unwrap()["marks"][0] = json!([]);
    assert_eq!(
        decode_value(&proof_array, TEXT).unwrap_err().reason,
        "importResponse"
    );
    let mut schema = wire;
    schema["schema"] = json!(0);
    let invalid = decode_value(&schema, TEXT).unwrap();
    assert!(invalid.project.is_none() && !invalid.report.editable);
    assert!(
        invalid
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "invalidCandidate")
    );
}

#[test]
fn host_keeps_padded_and_positive_blank_suffix_without_inserting_a_rest() {
    for bytes in [POSITIVE, PADDED] {
        let wire = response(bytes);
        let prepared = decode_value(&wire, bytes).unwrap();
        assert!(prepared.report.editable, "{:?}", prepared.report);
        assert!(
            prepared
                .report
                .capabilities
                .iter()
                .any(|claim| claim == "gpBlankSuffix")
        );
        assert!(
            !prepared
                .report
                .capabilities
                .iter()
                .any(|claim| claim == CLAIM)
        );
        assert!(
            prepared
                .report
                .diagnostics
                .iter()
                .any(|warning| warning.code == "gpBarLayout")
        );
        let project = prepared.project.unwrap();
        assert_eq!(project.timeline().measures().len(), 4);
        let blank = project.timeline().measures()[3].id();
        let events = project.score().unwrap().parts()[0].staves()[0].voices()[0].events();
        assert_eq!(events.len(), 6);
        assert!(
            events
                .iter()
                .all(|event| event.position().measure() != blank && !event.is_rest())
        );
    }
}
