use librecompose_project_core::PickStroke;
use serde_json::{Value, json};

use super::*;

const MARKED: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/pick-stroke/repeated.gp");
const PLAIN: &[u8] = include_bytes!("../../../../../tests/fixtures/import/pick-stroke/plain.gp");
const NAME: &str = "exercise.gp";
const CLAIM: &str = "gpPickStroke";
const PROOF: &str = "/gp_qualification/written_pick_stroke";
const EVENTS: &str = "/score/parts/0/staves/0/voices/1";

fn response(bytes: &[u8]) -> Value {
    // Use the packaged worker's import entry point and the real host decoder.
    serde_json::to_value(crate::import::gp::parse_gp(NAME, bytes)).unwrap()
}

fn decode_raw(response: &[u8], bytes: &[u8]) -> Completion {
    let expected = Source::new(SourceFormat::MusicXml, NAME, bytes);
    decode_upload(response, &expected, Some(bytes))
}

fn decode_response(wire: &Value, bytes: &[u8]) -> Completion {
    decode_raw(&serde_json::to_vec(wire).unwrap(), bytes)
}

fn reject_candidate(wire: &Value, bytes: &[u8], detail: &str) {
    let result = decode_response(wire, bytes).unwrap();
    assert!(
        !result.report.editable && result.project.is_none(),
        "{detail}"
    );
    assert!(
        !result.report.capabilities.iter().any(|name| name == CLAIM),
        "{detail}"
    );
    assert!(
        result
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "gpPickStrokeProof"),
        "{detail}: {:?}",
        result.report
    );
}

#[test]
fn pick_stroke_proof_is_bound_to_the_uploaded_score_and_each_rebuilt_event() {
    let wire = response(MARKED);
    let accepted = decode_response(&wire, MARKED).unwrap();
    assert!(accepted.report.editable, "{:?}", accepted.report);
    assert!(
        accepted
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "gpStaticSound")
    );
    let project = accepted.project.unwrap();
    let events = project.score().unwrap().parts()[0].staves()[0].voices()[0].events();
    assert_eq!(
        events
            .iter()
            .map(|event| event.pick_stroke())
            .collect::<Vec<_>>(),
        [
            Some(PickStroke::Up),
            Some(PickStroke::Down),
            Some(PickStroke::Up),
            Some(PickStroke::Down),
            None,
            None,
        ]
    );
    assert_ne!(events[0].id(), events[2].id());
    assert_ne!(events[1].id(), events[3].id());

    let plain = response(PLAIN);
    let control = decode_response(&plain, PLAIN).unwrap();
    assert!(control.report.editable && control.project.is_some());
    assert!(plain.pointer(PROOF).is_none());
    assert!(
        plain
            .pointer(EVENTS)
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .all(|event| event.get("pick_stroke").is_none())
    );
    assert_eq!(
        decode_response(&wire, PLAIN).unwrap_err().reason,
        "importResponse"
    );

    let non_zip = b"BCFS unrelated source";
    let wrong = Source::new(SourceFormat::MusicXml, NAME, non_zip);
    let mut relabelled = wire.clone();
    relabelled["report"]["source"]["contentId"] = json!(wrong.content_id);
    relabelled.pointer_mut(PROOF).unwrap()["content_id"] = json!(wrong.content_id);
    assert_eq!(
        decode_response(&relabelled, non_zip).unwrap_err().reason,
        "importResponse"
    );

    let mut wrong_proof_container = wire.clone();
    wrong_proof_container.pointer_mut(PROOF).unwrap()["container"] = json!("bcfs");
    assert_eq!(
        decode_response(&wrong_proof_container, MARKED)
            .unwrap_err()
            .reason,
        "importResponse"
    );
}

#[test]
fn pick_stroke_proof_claim_score_and_qualification_must_all_agree() {
    let wire = response(MARKED);
    for (path, replacement) in [
        (format!("{PROOF}/version"), json!("7.3")),
        ("/report/source/version".into(), json!("8.0")),
        ("/report/source/format".into(), json!("musicXml")),
        (format!("{PROOF}/content_id"), json!("sha256:0")),
        (format!("{PROOF}/opening_quarter_bpm"), json!(240)),
        (format!("{PROOF}/program"), json!(25)),
        ("/gp_qualification/opening_quarter_bpm".into(), json!(240)),
        ("/gp_qualification/final_trailing_gap".into(), json!(true)),
        (format!("{PROOF}/bars/0/key"), json!(1)),
        (format!("{PROOF}/bars/0/beats/0/direction"), json!("down")),
        (
            format!("{PROOF}/bars/0/beats/2/direction"),
            json!("unmarked"),
        ),
        (format!("{PROOF}/bars/0/beats/4/direction"), json!("up")),
        (format!("{PROOF}/bars/0/beats/0/ticks/0"), json!(1)),
        (
            format!("{PROOF}/bars/0/beats/1/tones/0/stop/fret"),
            json!(2),
        ),
        (format!("{EVENTS}/0/pick_stroke"), json!("down")),
        (format!("{EVENTS}/2/onset"), json!([3, 2])),
        (format!("{EVENTS}/2/value/base"), json!("quarter")),
        (format!("{EVENTS}/2/notes/0/location/element"), json!(1)),
        (format!("{EVENTS}/2/notes/0/location/staff"), json!(2)),
        (
            format!("{EVENTS}/0/grace"),
            json!({"sequence":0,"slashed":false}),
        ),
        ("/score/parts/0/capo".into(), json!(1)),
    ] {
        let mut changed = wire.clone();
        *changed.pointer_mut(&path).unwrap() = replacement;
        reject_candidate(&changed, MARKED, &path);
    }

    let mut dropped = wire.clone();
    dropped["gp_qualification"]
        .as_object_mut()
        .unwrap()
        .remove("written_pick_stroke")
        .unwrap();
    reject_candidate(&dropped, MARKED, "claim without proof");

    let mut dropped = wire.clone();
    dropped["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .retain(|claim| claim != CLAIM);
    reject_candidate(&dropped, MARKED, "proof without claim");

    let mut duplicated = wire.clone();
    duplicated["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!(CLAIM));
    reject_candidate(&duplicated, MARKED, "duplicate claim");

    let mut duplicated = wire.clone();
    let beats = duplicated.pointer_mut(PROOF).unwrap()["bars"][0]["beats"]
        .as_array_mut()
        .unwrap();
    beats[2] = beats[0].clone();
    reject_candidate(
        &duplicated,
        MARKED,
        "repeated source definition has its own proof occurrence",
    );

    let mut extra = wire.clone();
    extra.pointer_mut(EVENTS).unwrap()[5]["pick_stroke"] = json!("up");
    reject_candidate(&extra, MARKED, "injected rest mark");

    let mut moved = wire.clone();
    let events = moved.pointer_mut(EVENTS).unwrap().as_array_mut().unwrap();
    let direction = events[0]
        .as_object_mut()
        .unwrap()
        .remove("pick_stroke")
        .unwrap();
    events[4]["pick_stroke"] = direction;
    reject_candidate(&moved, MARKED, "mark moved to unmarked chord");

    let mut bare = response(PLAIN);
    bare.pointer_mut(EVENTS).unwrap()[0]["pick_stroke"] = json!("up");
    reject_candidate(&bare, PLAIN, "bare mark without proof or claim");
}

#[test]
fn pick_stroke_candidate_decodes_strict_raw_evidence() {
    let wire = response(MARKED);
    let raw = serde_json::to_string(&wire).unwrap();
    for (field, invalid) in [
        (r#""pick_stroke":"up""#, r#""pick_stroke":null"#),
        (r#""pick_stroke":"up""#, r#""pick_stroke":{"up":null}"#),
        (
            r#""pick_stroke":"up""#,
            r#""pick_stroke":"up","pick_stroke":"down""#,
        ),
        (r#""direction":"up""#, r#""direction":1"#),
        (r#""direction":"up""#, r#""direction":"UP""#),
        (
            r#""direction":"unmarked""#,
            r#""direction":"unmarked","direction":"up""#,
        ),
    ] {
        let changed = raw.replacen(field, invalid, 1);
        assert_ne!(changed, raw);
        assert_eq!(
            decode_raw(changed.as_bytes(), MARKED).unwrap_err().reason,
            "importResponse",
            "{invalid}"
        );
    }
    for (path, invalid) in [
        (PROOF.into(), Value::Null),
        (format!("{PROOF}/bars/0"), json!([0, []])),
        (
            format!("{PROOF}/bars/0/beats/0/tones/0/stop"),
            json!([1, 0]),
        ),
        (format!("{PROOF}/bars/0/beats/0/ticks"), json!([0, 480, 0])),
        (
            format!("{PROOF}/bars/0/beats/0/base"),
            json!({"eighth":null}),
        ),
    ] {
        let mut changed = wire.clone();
        *changed.pointer_mut(&path).unwrap() = invalid;
        assert_eq!(
            decode_response(&changed, MARKED).unwrap_err().reason,
            "importResponse",
            "{path}"
        );
    }
    for (record, field) in [
        (PROOF.to_owned(), "opening_quarter_bpm"),
        (format!("{PROOF}/bars/0/beats/4"), "direction"),
        (format!("{PROOF}/bars/0/beats/4"), "dynamic"),
    ] {
        let mut omitted = wire.clone();
        omitted
            .pointer_mut(&record)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(field)
            .unwrap();
        assert_eq!(
            decode_response(&omitted, MARKED).unwrap_err().reason,
            "importResponse",
            "{field}"
        );
    }
}

#[test]
fn pick_stroke_rejects_duplicate_raw_voice_keys_before_reconstruction() {
    let wire = response(MARKED);
    let raw = serde_json::to_string(&wire).unwrap();
    let visible_voice = r#""voices":{"1":"#;
    assert!(raw.contains(visible_voice));
    let mut hidden_voice = wire.pointer(EVENTS).unwrap().clone();
    hidden_voice[5]["pick_stroke"] = json!("up");
    for key in ["1", "01"] {
        let earlier = format!(r#""voices":{{"{key}":{hidden_voice},"1":"#);
        let duplicated = raw.replacen(visible_voice, &earlier, 1);
        assert_eq!(
            decode_raw(duplicated.as_bytes(), MARKED)
                .unwrap_err()
                .reason,
            "importResponse",
            "{key}"
        );
    }
}
