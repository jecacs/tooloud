use serde_json::{Value, json};

use super::tests::{fixture_gp_response, real_gp_response};
use super::transition_checks::{
    LABEL_AND_DISPLAY, add_diagnostic, gp7_program_25, layout_proof_rejections,
};
use super::*;
use crate::import::DETAIL_LIMIT;

const BENT: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/bends/gp7-early-sibling.gp");
const TEMPO: &[u8] = include_bytes!("../../../../../tests/fixtures/import/bends/gp7-tempo.gp");
const MISSING_MARKER: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/bends/gp7-missing-marker.gp");
const CLEAN: &[u8] = include_bytes!("../../../../../tests/fixtures/import/bends/gp7-clean.gp");
const NAME: &str = "exercise.gp";
const PROOF: &str = "/gp_qualification/written_bends";
const CLAIM: &str = "gpWrittenBends";
const BEAT: &str = "/score/parts/0/staves/0/voices/1/0/notes";

fn response(bytes: &[u8], receive: fn(&SourceUpload) -> Vec<u8>) -> Value {
    let source = SourceUpload {
        name: NAME.to_owned(),
        bytes: bytes.to_vec(),
    };
    serde_json::from_slice(&receive(&source)).unwrap()
}

fn decode(wire: &Value, bytes: &[u8], name: &str) -> Completion {
    let upload_id = Source::new(SourceFormat::MusicXml, name, bytes);
    decode_upload(&serde_json::to_vec(wire).unwrap(), &upload_id, Some(bytes))
}

fn at<'a>(wire: &'a mut Value, path: &str) -> &'a mut Value {
    wire.pointer_mut(path)
        .unwrap_or_else(|| panic!("missing real worker field {path}"))
}

fn reject_wire(wire: &Value, detail: &str) {
    assert_eq!(
        decode(wire, BENT, NAME).unwrap_err().reason,
        "importResponse",
        "{detail}"
    );
}

fn reject_candidate(wire: &Value, bytes: &[u8], reason: &str, detail: &str) {
    let prepared = decode(wire, bytes, NAME).unwrap();
    assert!(prepared.project.is_none(), "{detail}");
    assert!(prepared.associations.is_empty(), "{detail}");
    assert!(!prepared.report.editable, "{detail}");
    assert!(
        prepared
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == reason),
        "{detail}: {:?}",
        prepared.report
    );
    assert!(
        !prepared
            .report
            .capabilities
            .iter()
            .any(|name| name == CLAIM),
        "{detail}: {:?}",
        prepared.report.capabilities
    );
    assert!(
        !prepared
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "gpBendPreview"),
        "{detail}"
    );
}

fn marked_index(tones: &Value) -> usize {
    tones
        .as_array()
        .unwrap()
        .iter()
        .position(|tone| tone.get("bend").is_some())
        .unwrap()
}

#[test]
fn the_host_requires_named_proof_records_and_exact_coordinate_pairs() {
    let wire = response(BENT, fixture_gp_response);
    assert!(decode(&wire, BENT, NAME).unwrap().report.editable, "{wire}");
    let marked = marked_index(&wire.pointer(PROOF).unwrap()["bars"][0]["beats"][0]["tones"]);
    let tone = format!("/bars/0/beats/0/tones/{marked}");
    for (record, fields) in [
        (
            "",
            &[
                "format",
                "version",
                "content_id",
                "container",
                "program",
                "bars",
            ][..],
        ),
        ("/bars/0", &["key", "beats"]),
        ("/bars/0/beats/0", &["tones"]),
        (&tone, &["location", "stop", "written", "reader", "bend"]),
        (
            &format!("{tone}/location"),
            &["part", "staff", "voice", "measure", "element"],
        ),
        (&format!("{tone}/stop"), &["string", "fret"]),
        (
            &format!("{tone}/written"),
            &["step", "alteration", "octave"],
        ),
        (&format!("{tone}/reader"), &["kind", "points"]),
    ] {
        let path = format!("{PROOF}{record}");
        let mut positional = wire.clone();
        let value = at(&mut positional, &path);
        *value = Value::Array(fields.iter().map(|field| value[*field].clone()).collect());
        reject_wire(&positional, &path);

        let mut unknown = wire.clone();
        at(&mut unknown, &path)["unknown"] = json!(0);
        reject_wire(&unknown, &path);
    }

    let projected = marked_index(wire.pointer(BEAT).unwrap());
    for path in [
        PROOF.to_owned(),
        format!("{PROOF}{tone}/reader"),
        format!("{PROOF}{tone}/bend"),
        format!("{BEAT}/{projected}/bend"),
        format!("{PROOF}/bars/0/beats/0/tones/{}/bend", 1 - marked),
    ] {
        let mut explicit_null = wire.clone();
        let (parent, name) = path.rsplit_once('/').unwrap();
        at(&mut explicit_null, parent)[name] = Value::Null;
        reject_wire(&explicit_null, &path);
    }
    for path in [
        format!("{PROOF}{tone}/reader/points/0"),
        format!("{PROOF}{tone}/bend/1"),
        format!("{BEAT}/{projected}/bend/1"),
    ] {
        for malformed in [
            json!([50]),
            json!([50, 4, 0]),
            json!({"time":50,"height":4}),
        ] {
            let mut altered = wire.clone();
            *at(&mut altered, &path) = malformed;
            reject_wire(&altered, &path);
        }
    }

    let raw = serde_json::to_string(&wire).unwrap();
    let duplicate = raw.replacen(r#""kind":2"#, r#""kind":2,"kind":2"#, 1);
    assert_ne!(raw, duplicate);
    let source = Source::new(SourceFormat::MusicXml, NAME, BENT);
    assert_eq!(
        decode_upload(duplicate.as_bytes(), &source, Some(BENT))
            .unwrap_err()
            .reason,
        "importResponse"
    );
}

#[test]
fn the_host_refuses_changed_claims_coordinates_and_owners_from_the_real_worker() {
    let wire = response(BENT, real_gp_response);
    let prepared = decode(&wire, BENT, NAME).unwrap();
    assert!(prepared.report.editable, "{:?}", prepared.report);
    assert_eq!(
        prepared
            .report
            .diagnostics
            .iter()
            .filter(|issue| issue.code == "gpBendPreview")
            .count(),
        1
    );
    assert!(
        wire["report"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|issue| issue["code"] != "gpBendPreview")
    );

    let mut missing = wire.clone();
    missing["gp_qualification"]
        .as_object_mut()
        .unwrap()
        .remove("written_bends")
        .unwrap();
    reject_candidate(&missing, BENT, "gpBendProof", "proof dropped");
    let mut missing = wire.clone();
    missing["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .retain(|capability| capability != CLAIM);
    reject_candidate(&missing, BENT, "gpBendProof", "claim dropped");
    let mut duplicate = wire.clone();
    duplicate["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!(CLAIM));
    reject_candidate(&duplicate, BENT, "gpBendProof", "duplicate claim");

    let chord = format!("{PROOF}/bars/0/beats/0/tones");
    let marked = marked_index(wire.pointer(&chord).unwrap());
    let owner = format!("{chord}/{marked}");
    let projected = marked_index(wire.pointer(BEAT).unwrap());
    let note = format!("{BEAT}/{projected}");
    for (field, replacement) in [
        (format!("{PROOF}/content_id"), json!("sha256:0")),
        (format!("{PROOF}/version"), json!("7.3")),
        (format!("{PROOF}/format"), json!("gp8")),
        (format!("{PROOF}/program"), json!(26)),
        (format!("{owner}/location/element"), json!(2)),
        (format!("{owner}/stop/string"), json!(2)),
        (format!("{owner}/written/octave"), json!(4)),
        (format!("{owner}/bend"), json!([[0, 0], [100, 4]])),
        (format!("{owner}/reader/kind"), json!(8)),
        (format!("{owner}/reader/points/1"), json!([60, 3])),
        (format!("{note}/bend"), json!([[0, 0], [100, 4]])),
        (format!("{note}/bend/1/0"), json!(73)),
        (format!("{note}/stop/fret"), json!(0)),
    ] {
        let mut changed = wire.clone();
        *at(&mut changed, &field) = replacement;
        reject_candidate(&changed, BENT, "gpBendProof", &field);
    }

    let mut moved = wire.clone();
    let tones = at(&mut moved, BEAT).as_array_mut().unwrap();
    let bend = tones[projected]
        .as_object_mut()
        .unwrap()
        .remove("bend")
        .unwrap();
    tones[1 - projected]["bend"] = bend;
    reject_candidate(
        &moved,
        BENT,
        "gpBendProof",
        "curve moved to the unison on another string",
    );

    let mut missing = wire.clone();
    at(&mut missing, &note)
        .as_object_mut()
        .unwrap()
        .remove("bend")
        .unwrap();
    reject_candidate(&missing, BENT, "gpBendProof", "projected curve dropped");

    let mut missing = wire.clone();
    at(&mut missing, &chord)
        .as_array_mut()
        .unwrap()
        .remove(1 - marked);
    reject_candidate(
        &missing,
        BENT,
        "gpBendProof",
        "plain sibling dropped from proof",
    );

    let clean = response(CLEAN, real_gp_response);
    assert!(decode(&clean, CLEAN, NAME).unwrap().report.editable);
    let mut injected = clean.clone();
    at(&mut injected, BEAT)[projected]["bend"] = json!([[0, 0], [50, 4], [100, 4]]);
    let result = decode(&injected, CLEAN, NAME).unwrap();
    assert!(
        !result.report.editable && result.project.is_none(),
        "{:?}",
        result.report
    );
}

#[test]
fn the_host_binds_the_real_worker_proof_to_the_upload_and_owns_the_disclosure() {
    let wire = response(BENT, real_gp_response);
    for (bytes, name) in [(BENT, "different.gp"), (CLEAN, NAME)] {
        assert_eq!(
            decode(&wire, bytes, name).unwrap_err().reason,
            "importResponse"
        );
    }
    let mut fake_carrier = wire.clone();
    at(&mut fake_carrier, PROOF)["container"] = json!("bcfs");
    reject_wire(&fake_carrier, "non-ZIP proof");
    for bytes in [b"BCFS".as_slice(), b"BCFZ"] {
        let id = Source::new(SourceFormat::MusicXml, NAME, bytes).content_id;
        let mut relabelled = wire.clone();
        relabelled["report"]["source"]["contentId"] = json!(id);
        at(&mut relabelled, PROOF)["content_id"] = json!(id);
        assert_eq!(
            decode(&relabelled, bytes, NAME).unwrap_err().reason,
            "importResponse"
        );
    }

    let mut forged = wire.clone();
    let report = &mut forged["report"];
    report["diagnostics"].as_array_mut().unwrap().push(json!({
        "code":"gpBendPreview", "severity":"loss", "message":"Counterfeit disclosure."
    }));
    report["losses"] = json!(report["losses"].as_u64().unwrap() + 1);
    reject_candidate(&forged, BENT, "gpBendProof", "forged preview notice");

    // A real fatal result has no bend qualification or prepared score. Only
    // change its diagnosis so rejection cannot depend on a mismatched claim.
    let malformed = b"unrecognized synthetic score";
    let mut fatal = response(malformed, real_gp_response);
    let valid_failure = decode(&fatal, malformed, NAME).unwrap();
    assert!(!valid_failure.report.editable && valid_failure.project.is_none());
    assert_eq!(fatal["report"]["diagnostics"][0]["severity"], "fatal");
    fatal["report"]["diagnostics"][0]["code"] = json!("gpBendPreview");
    let denied = decode(&fatal, malformed, NAME).unwrap();
    assert!(!denied.report.editable && denied.project.is_none());
    assert!(
        denied
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "gpBendProof")
    );
    assert!(
        !denied
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "gpBendPreview")
    );
}

#[test]
fn the_host_checks_layout_disclosures_in_a_real_bend_response() {
    // Add a plain bar so a repeated master disclosure can name another valid measure.
    let bytes = gp7_program_25(BENT, true, |xml| {
        xml.replace(
            "</MasterBars>",
            concat!(
                "<MasterBar><Key><AccidentalCount>1</AccidentalCount><Mode>Major</Mode></Key>",
                "<Time>4/4</Time><Bars>1</Bars></MasterBar></MasterBars>"
            ),
        )
        .replace(
            "</Bar></Bars>",
            r#"</Bar><Bar id="1"><Clef>G2</Clef><Voices>1 -1 -1 -1</Voices></Bar></Bars>"#,
        )
        .replace(
            "</Voice></Voices>",
            r#"</Voice><Voice id="1"><Beats>4 5 6 7</Beats></Voice></Voices>"#,
        )
        .replace(
            "</Beat></Beats>",
            concat!(
                r#"</Beat><Beat id="4"><Rhythm ref="0" /><Notes>0</Notes></Beat>"#,
                r#"<Beat id="5"><Rhythm ref="0" /></Beat><Beat id="6"><Rhythm ref="0" /></Beat>"#,
                r#"<Beat id="7"><Rhythm ref="0" /></Beat></Beats>"#
            ),
        )
    });
    let received = response(&bytes, real_gp_response);
    assert_eq!(received.pointer(PROOF).unwrap()["program"], 25);
    let valid = decode(&received, &bytes, NAME).unwrap();
    assert!(
        valid.report.editable && valid.project.is_some(),
        "{:?}",
        valid.report
    );
    for (label, wire) in layout_proof_rejections(&received) {
        reject_candidate(&wire, &bytes, "gpBendProof", label);
    }

    for code in LABEL_AND_DISPLAY {
        let mut wire = received.clone();
        add_diagnostic(&mut wire, "loss", code, None);
        assert!(
            decode(&wire, &bytes, NAME).unwrap().report.editable,
            "{code}"
        );
        add_diagnostic(&mut wire, "loss", code, None);
        reject_candidate(&wire, &bytes, "gpBendProof", code);
    }

    let mut false_cause = received.clone();
    false_cause["report"]["diagnostics"][0]["reviewOnlyCause"] = json!(true);
    reject_candidate(
        &false_cause,
        &bytes,
        "invalidCandidate",
        "editable report with a cause",
    );

    let mut malformed = received;
    malformed["report"]["diagnostics"][0]["location"]
        .as_object_mut()
        .unwrap()
        .remove("element")
        .unwrap();
    assert_eq!(
        decode(&malformed, &bytes, NAME).unwrap_err().reason,
        "importResponse"
    );
}

#[test]
fn a_full_worker_warning_envelope_cannot_suppress_the_bend_disclosure() {
    let mut canonical = response(BENT, fixture_gp_response);
    let warning = json!({
        "code":"gpTrackLabel",
        "severity":"loss",
        "message":"The editor leaves the original track label behind.",
        "location":{"part":1,"staff":0,"voice":0,"measure":0,"element":0},
    });
    let report = &mut canonical["report"];
    assert_eq!(report["diagnostics"], json!([]));
    report["diagnostics"] = json!([warning.clone()]);
    report["losses"] = json!(1);
    let accepted = decode(&canonical, BENT, NAME).unwrap();
    assert!(
        accepted.report.editable && accepted.project.is_some(),
        "{:?}",
        accepted.report
    );
    let diagnoses: Vec<_> = accepted
        .report
        .diagnostics
        .iter()
        .map(|issue| issue.code.as_str())
        .collect();
    assert_eq!(diagnoses, ["gpTrackLabel", "gpBendPreview"]);

    canonical["report"]["diagnostics"] = json!(vec![warning; DETAIL_LIMIT]);
    canonical["report"]["losses"] = json!(DETAIL_LIMIT);
    canonical["report"]["omitted"] = json!(0);
    reject_candidate(
        &canonical,
        BENT,
        "gpBendProof",
        "full worker warning envelope",
    );
    canonical["report"]["omitted"] = json!(1);
    canonical["report"]["losses"] = json!(DETAIL_LIMIT + 1);
    reject_candidate(&canonical, BENT, "gpBendProof", "coherent worker elision");
}

#[test]
fn the_host_refuses_a_zero_opening_tempo_even_when_its_claim_matches() {
    let mut wire = response(TEMPO, fixture_gp_response);
    assert!(decode(&wire, TEMPO, NAME).unwrap().report.editable);
    assert_eq!(wire["gp_qualification"]["opening_quarter_bpm"], 120);
    assert_eq!(wire["score"]["tempos"][0]["per_minute"], json!([120, 1]));
    wire["gp_qualification"]["opening_quarter_bpm"] = json!(0);
    wire["score"]["tempos"][0]["per_minute"] = json!([0, 1]);
    reject_candidate(&wire, TEMPO, "gpBendProof", "matched zero opening tempo");
}

#[test]
fn a_worker_bend_diagnostic_cannot_be_promoted_to_ordinary_editable_notes() {
    let mut wire = response(MISSING_MARKER, fixture_gp_response);
    let review = decode(&wire, MISSING_MARKER, NAME).unwrap();
    assert!(!review.report.editable);
    assert!(
        review
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "gpBend")
    );
    assert!(
        wire.pointer(BEAT)
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .all(|note| note.get("bend").is_none())
    );
    let report = &mut wire["report"];
    let diagnostic = report["diagnostics"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|issue| issue["code"] == "gpBend")
        .unwrap();
    assert_eq!(diagnostic["reviewOnlyCause"], true);
    assert!(
        diagnostic
            .as_object_mut()
            .unwrap()
            .remove("reviewOnlyCause")
            .is_some()
    );
    report["editable"] = json!(true);
    reject_candidate(&wire, MISSING_MARKER, "gpBendProof", "promoted bend review");
}
