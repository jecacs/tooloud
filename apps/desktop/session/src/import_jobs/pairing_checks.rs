use std::collections::{HashMap, HashSet};
use std::time::Duration;

use librecompose_playback_plan::{PartRoute, Route, ScorePlan, Slot};
use librecompose_project_core::{SampleRate, SessionId};
use serde_json::{Value, json};

use super::{SourceUpload, decode, linux, worker_path};
use crate::import::{CANDIDATE_LIMIT, Location, Source, SourceFormat};
use crate::protocol::Value as WrittenValue;

#[path = "../../tests/support/paired.rs"]
mod fixture;

#[test]
fn guarded_pair_wire_and_contributors() {
    use std::sync::atomic::AtomicBool;

    let upload = SourceUpload {
        name: "two-voices.gp".into(),
        bytes: include_bytes!("../../../../../tests/fixtures/import/paired/two-voices.gp").to_vec(),
    };
    let expected = Source::new(SourceFormat::MusicXml, &upload.name, &upload.bytes);
    assert_eq!(
        expected.content_id,
        "sha256:ccbe4f3e43219ac8586cbed14fa35fbd1d7638cd94e5c951f0d46f62d550940a",
    );
    let response = linux::parse(
        &worker_path(),
        &upload,
        &AtomicBool::new(false),
        Duration::from_secs(10),
    )
    .unwrap();
    assert!(response.len() < CANDIDATE_LIMIT);
    let valid = decode(&response, &expected).unwrap();
    let replay = decode(&response, &expected).unwrap();
    assert!(valid.report.editable && replay.report.editable);
    let project = valid.project.as_ref().unwrap();
    let associations = valid
        .associations
        .iter()
        .map(|association| {
            (
                association.note,
                (association.event.unwrap(), association.location),
            )
        })
        .collect::<HashMap<_, _>>();
    assert_eq!(associations.len(), 26);
    assert_eq!(valid.associations.len(), associations.len());
    assert_eq!(replay.associations.len(), associations.len());
    assert!(
        replay
            .associations
            .iter()
            .all(|association| associations.get(&association.note)
                == Some(&(association.event.unwrap(), association.location)))
    );
    let mut by_identity = HashMap::new();
    let mut occupied = HashSet::new();
    let mut lane_lengths = [0; 2];
    let mut peak = [0; 2];
    let mut part = None;
    for note in project.describe_notes() {
        let (event, at) = associations[&note.note];
        assert_eq!(
            at,
            Location {
                part: 1,
                staff: 1,
                ..at
            }
        );
        assert_eq!(event, note.event);
        assert!(occupied.insert(at));
        let voice = note.voice.voice().get();
        assert_eq!(voice, at.voice);
        let lane = usize::from(voice - 1);
        lane_lengths[lane] += 1;
        peak[lane] = peak[lane].max(at.element);
        assert_eq!(
            note.position.measure(),
            project.timeline().measures()[usize::from(at.measure - 1)].id()
        );
        let index = usize::try_from(at.element - 1).unwrap();
        let (start, span, key, written) = match voice {
            1 => (
                index as i64 * 2,
                2,
                if index % 2 == 0 { 67 } else { 66 },
                "eighth",
            ),
            2 => (
                [0, 3, 4, 8, 12][index],
                [3, 1, 4, 4, 4][index],
                62,
                ["eighth", "sixteenth", "quarter", "quarter", "quarter"][index],
            ),
            _ => panic!("unexpected voice"),
        };
        let fraction = |quarters_of_quarter| {
            librecompose_project_core::Rational::new(quarters_of_quarter, 4).unwrap()
        };
        assert_eq!(note.position.offset().value(), fraction(start));
        assert_eq!(note.length.value(), fraction(span));
        assert_eq!(note.sounding().unwrap().midi(), key);
        let value: WrittenValue = note.written_value.into();
        assert_eq!(
            serde_json::to_value(value).unwrap(),
            json!({
                "base": written, "dots": u8::from(voice == 2 && index == 0), "tuplet": null,
            })
        );
        let absolute = start + i64::from(at.measure - 1) * 16;
        by_identity.insert(note.note, (event, voice, key, absolute, absolute + span));
        assert!(part.is_none_or(|previous| previous == note.part));
        part = Some(note.part);
    }
    assert_eq!(lane_lengths, [16, 10]);
    assert_eq!(peak, [8, 5]);
    assert_eq!(by_identity.len(), 26);

    let route = Route {
        slot: Slot::First,
        channel: 0,
    };
    for hz in [44_100, 48_000] {
        let plan = ScorePlan::compile(
            project,
            SessionId::new(1).unwrap(),
            SampleRate::new(hz).unwrap(),
            &[PartRoute {
                part: part.unwrap(),
                route,
            }],
            &[],
            &[],
        )
        .unwrap();
        assert!(plan.diagnostics().is_empty());
        assert_eq!(plan.notes().len(), 26);
        assert_eq!(plan.holds().len(), 26);
        let mut contributors = HashSet::new();
        let mut written_ids = HashSet::new();
        let frame = |position| (position * i64::from(hz) + 4) / 8;
        for hold in plan.holds() {
            let [index] = hold.contributors.as_slice() else {
                panic!("unexpected merged attack");
            };
            assert!(contributors.insert(*index));
            let note = &plan.notes()[*index];
            let [segment] = note.segments.as_slice() else {
                panic!("unexpected tied segment");
            };
            assert!(written_ids.insert(segment.id.note));
            let (event, voice, key, start, end) = by_identity[&segment.id.note];
            assert_eq!(segment.event, event);
            assert_eq!(note.voice.voice().get(), voice);
            assert_eq!(note.first_frame.get(), frame(start));
            assert_eq!(note.end_frame.get(), frame(end));
            assert_eq!(hold.first_frame.get(), frame(start));
            assert_eq!(hold.end_frame.get(), frame(end));
            assert_eq!(
                (hold.key, note.key, hold.velocity, note.velocity),
                (key, key, 80, 80)
            );
            assert_eq!((hold.route, note.route), (route, route));
        }
        assert_eq!(contributors.len(), 26);
        assert_eq!(written_ids.len(), 26);
    }

    let envelope: Value = serde_json::from_slice(&response).unwrap();
    for label in [
        "crossVoiceScope",
        "deduplicatedScope",
        "alteredDynamic",
        "swappedChild",
        "wrongAssociation",
        "wrongParent",
        "changedPitch",
        "spellingOnly",
        "changedLength",
        "changedPosition",
        "missingLane",
        "wrongLane",
        "extraLane",
        "proofOccurrence",
        "proofDigest",
        "claim",
        "duplicateClaim",
        "qualification",
        "unqualified",
        "version",
        "tempo",
        "grid",
        "singleVoiceClaim",
        "uploadDigest",
        "orderedPartClaim",
        "programOutsideProfile",
        "coordinatedUnison",
        "coordinatedInvalidKey",
        "coordinatedZeroTempo",
        "coordinatedStringConflict",
        "coordinatedTuplet",
        "coordinatedFractionalTicks",
    ] {
        let mut mutated = envelope.clone();
        let staff = &mut mutated["score"]["parts"][0]["staves"][0];
        let first = &mut staff["voices"]["1"];
        match label {
            "crossVoiceScope" => staff["dynamics"][2][2] = json!(2),
            "deduplicatedScope" => {
                staff["dynamics"].as_array_mut().unwrap().remove(1);
            }
            "alteredDynamic" => staff["dynamics"][1][3] = json!("F"),
            "swappedChild" => {
                let left = first[0]["notes"][0]["location"].clone();
                first[0]["notes"][0]["location"] = first[1]["notes"][0]["location"].clone();
                first[1]["notes"][0]["location"] = left;
            }
            "wrongAssociation" => {
                staff["voices"]["2"][0]["notes"][0]["location"]["voice"] = json!(1)
            }
            "wrongParent" => staff["voices"]["2"][0]["notes"][0]["location"]["part"] = json!(2),
            "changedPitch" => first[1]["notes"][0]["written"]["alteration"] = json!(0),
            "spellingOnly" => {
                first[1]["notes"][0]["written"]["step"] = json!("G");
                first[1]["notes"][0]["written"]["alteration"] = json!(-1);
            }
            "changedLength" => staff["voices"]["2"][1]["length"] = json!([1, 2]),
            "changedPosition" => staff["voices"]["2"][1]["onset"] = json!([1, 2]),
            "missingLane" => {
                staff["voices"].as_object_mut().unwrap().remove("2");
            }
            "wrongLane" => {
                let map = staff["voices"].as_object_mut().unwrap();
                let second = map.remove("2").unwrap();
                map.insert("3".into(), second);
            }
            "extraLane" => {
                staff["voices"]["3"] = staff["voices"]["2"].clone();
            }
            "proofOccurrence" => {
                mutated["gp_qualification"]["paired_voices"]["bars"][0]["lanes"][1][0]["stop"]["fret"] =
                    json!(4);
            }
            "proofDigest" => {
                mutated["gp_qualification"]["paired_voices"]["content_id"] =
                    json!("sha256:mismatch")
            }
            "claim" => remove_claim(&mut mutated),
            "duplicateClaim" => mutated["report"]["capabilities"]
                .as_array_mut()
                .unwrap()
                .push(json!("gpPairedVoices")),
            "qualification" | "unqualified" => {
                mutated.as_object_mut().unwrap().remove("gp_qualification");
                if label == "unqualified" {
                    remove_claim(&mut mutated);
                }
            }
            "version" => mutated["report"]["source"]["version"] = json!("8.1.0"),
            "tempo" => mutated["score"]["tempos"][0]["per_minute"] = json!([121, 1]),
            "grid" => mutated["score"]["bars"][0]["beats"] = json!(3),
            "singleVoiceClaim" => mutated["report"]["capabilities"]
                .as_array_mut()
                .unwrap()
                .push(json!("singleGuitarStaffVoice")),
            "uploadDigest" => mutated["report"]["source"]["contentId"] = json!("sha256:mismatch"),
            "orderedPartClaim" => mutated["report"]["capabilities"]
                .as_array_mut()
                .unwrap()
                .push(json!("orderedGuitarParts")),
            "programOutsideProfile" => {
                mutated["gp_qualification"]["paired_voices"]["program"] = json!(27)
            }
            "coordinatedInvalidKey" => {
                staff["keys"][0][1] = json!(8);
                mutated["gp_qualification"]["paired_voices"]["bars"][0]["key"] = json!(8);
            }
            "coordinatedZeroTempo" => {
                mutated["score"]["tempos"][0]["per_minute"] = json!([0, 1]);
                mutated["gp_qualification"]["opening_quarter_bpm"] = json!(0);
            }
            "coordinatedUnison" | "coordinatedStringConflict" => {
                let (written, stop) = if label == "coordinatedUnison" {
                    (
                        json!({"step":"G","alteration":0,"octave":5}),
                        json!({"string":2,"fret":8}),
                    )
                } else {
                    (
                        json!({"step":"E","alteration":0,"octave":5}),
                        json!({"string":1,"fret":0}),
                    )
                };
                let note = &mut staff["voices"]["2"][0]["notes"][0];
                note["written"] = written.clone();
                note["stop"] = stop.clone();
                let tone =
                    &mut mutated["gp_qualification"]["paired_voices"]["bars"][0]["lanes"][1][0];
                tone["written"] = written;
                tone["stop"] = stop;
            }
            "coordinatedTuplet" => {
                replace_rhythm(
                    &mut mutated,
                    1,
                    &[
                        ("eighth", 0, true, [1, 3]),
                        ("quarter", 0, true, [2, 3]),
                        ("eighth", 0, false, [1, 2]),
                        ("eighth", 0, false, [1, 2]),
                        ("eighth", 0, false, [1, 2]),
                        ("eighth", 0, false, [1, 2]),
                        ("eighth", 0, false, [1, 2]),
                        ("eighth", 0, false, [1, 2]),
                    ],
                );
            }
            "coordinatedFractionalTicks" => {
                replace_rhythm(
                    &mut mutated,
                    1,
                    &[
                        ("hundredTwentyEighth", 2, false, [7, 128]),
                        ("hundredTwentyEighth", 2, false, [7, 128]),
                        ("hundredTwentyEighth", 2, false, [7, 128]),
                        ("hundredTwentyEighth", 2, false, [7, 128]),
                        ("eighth", 1, false, [3, 4]),
                        ("hundredTwentyEighth", 0, false, [1, 32]),
                        ("half", 0, false, [2, 1]),
                        ("quarter", 0, false, [1, 1]),
                    ],
                );
            }
            _ => unreachable!(),
        }
        assert_ne!(mutated, envelope, "{label}");
        let prepared = decode(&serde_json::to_vec(&mutated).unwrap(), &expected);
        if label == "uploadDigest" {
            assert_eq!(prepared.unwrap_err().reason, "importResponse");
        } else {
            let prepared = prepared.unwrap();
            assert!(prepared.project.is_none(), "{label}");
            assert!(prepared.associations.is_empty(), "{label}");
            assert!(!prepared.report.editable, "{label}");
            assert_eq!(prepared.report.fatal, 1, "{label}");
            assert_eq!(
                prepared.report.diagnostics.last().unwrap().code,
                "gpPairProof",
                "{label}"
            );
        }
    }
}

/// Preserve complete bars, one-to-one occurrences and scoped dynamic marks
/// while changing the same timing facts on both sides of the host comparison.
fn replace_rhythm(candidate: &mut Value, voice: usize, replacement: &[(&str, u8, bool, [i64; 2])]) {
    use librecompose_project_core::Rational;

    let mut onset = Rational::ZERO;
    let staff = &mut candidate["score"]["parts"][0]["staves"][0];
    let slot = voice.to_string();
    let mut scopes = Vec::new();
    for (index, &(base, dots, triplet, [numerator, denominator])) in replacement.iter().enumerate()
    {
        let start = json!([onset.numerator(), onset.denominator()]);
        let value = json!({
            "base": base, "dots": dots,
            "tuplet": if triplet { json!({"actual":3,"normal":2}) } else { Value::Null },
        });
        let event = &mut staff["voices"][slot.as_str()][index];
        event["onset"] = start.clone();
        event["length"] = json!([numerator, denominator]);
        event["value"] = value;
        scopes.push(json!([0, start, voice, "Mf"]));
        onset = onset
            .checked_add(Rational::new(numerator, denominator as u64).unwrap())
            .unwrap();
    }
    let marks = staff["dynamics"].as_array_mut().unwrap();
    marks.retain(|mark| mark[0] != 0 || mark[2].as_u64() != Some(voice as u64));
    marks.extend(scopes);
    marks.sort_by_key(|mark| {
        let onset =
            Rational::new(mark[1][0].as_i64().unwrap(), mark[1][1].as_u64().unwrap()).unwrap();
        (mark[0].as_u64().unwrap(), onset, mark[2].as_u64().unwrap())
    });
    let checked =
        &mut candidate["gp_qualification"]["paired_voices"]["bars"][0]["lanes"][voice - 1];
    for (index, &(base, dots, triplet, _)) in replacement.iter().enumerate() {
        checked[index]["value"] = json!({
            "base": base, "dots": dots,
            "tuplet": if triplet { json!({"actual":3,"normal":2}) } else { Value::Null },
        });
    }
}

#[test]
fn a_consistent_overlong_pair_is_refused_before_project_construction() {
    use std::sync::atomic::AtomicBool;

    let upload = SourceUpload {
        name: "whole-notes.gp".to_owned(),
        bytes: fixture::archive(&fixture::regular_source(2, 8, 1, 8, "Whole")),
    };
    let expected = Source::new(SourceFormat::MusicXml, &upload.name, &upload.bytes);
    let response = linux::parse(
        &worker_path(),
        &upload,
        &AtomicBool::new(false),
        Duration::from_secs(10),
    )
    .unwrap();
    let valid = decode(&response, &expected).unwrap();
    assert!(valid.report.editable && valid.project.is_some());
    let mut wide: Value = serde_json::from_slice(&response).unwrap();
    wide["score"]["bars"][0]["beats"] = json!(9);
    wide["score"]["bars"][0]["length"] = json!([36, 1]);
    wide["gp_qualification"]["paired_voices"]["bars"][0]["meter"] = json!([9, 1]);
    for voice in [1, 2] {
        let mut complete = [("whole", 0, false, [4, 1]); 8];
        complete[..2].fill(("whole", 1, false, [6, 1]));
        replace_rhythm(&mut wide, voice, &complete);
    }
    let refused = decode(&serde_json::to_vec(&wide).unwrap(), &expected).unwrap();
    assert!(
        !refused.report.editable && refused.project.is_none() && refused.associations.is_empty()
    );
    assert_eq!(refused.report.fatal, 1);
    assert_eq!(
        refused.report.diagnostics.last().unwrap().code,
        "gpPairProof"
    );
}

fn remove_claim(candidate: &mut Value) {
    candidate["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .retain(|claim| claim != "gpPairedVoices");
}

#[test]
fn an_older_delayed_pair_cannot_install_after_a_newer_selection() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    use base64::{Engine as _, engine::general_purpose::STANDARD};

    use super::{parse, tests::test_worker};

    const SOURCE: &[u8] =
        include_bytes!("../../../../../tests/fixtures/import/paired/two-voices.gp");
    let (ready, parsed) = mpsc::sync_channel(1);
    let (resume, gate) = mpsc::sync_channel(1);
    let attempts = AtomicUsize::new(0);
    let worker = test_worker(move |upload, cancel| {
        let reply = parse(&worker_path(), upload, cancel);
        if attempts.fetch_add(1, Ordering::Relaxed) == 0 {
            ready.send(()).unwrap();
            gate.recv_timeout(Duration::from_secs(8)).unwrap();
        }
        reply
    });
    let mut host = crate::Host::default();
    host.replace_import_worker(worker);
    let request = json!({"first":1,"count":2,"step":{"base":"quarter","dots":0},"voice":1});
    let raw = |host: &mut crate::Host, value: Value| {
        serde_json::from_str::<Value>(&host.answer(&value.to_string())).unwrap()
    };
    let call = |host: &mut crate::Host, value| {
        let reply = raw(host, value);
        assert!(reply.get("ok").is_some(), "{reply}");
        reply["ok"].clone()
    };
    let before = call(
        &mut host,
        json!({"call":"open","score":"guitar","page":request}),
    );
    let upload = |host: &mut crate::Host, generation: &str| {
        let token = call(host, json!({
            "call":"importStart","session":before["score"]["session"],"revision":before["score"]["revision"],
            "name":"two-voices.gp","size":SOURCE.len(),"generation":generation,
        }))["token"].clone();
        call(
            host,
            json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(SOURCE)}),
        );
        call(host, json!({"call":"importFinish","token":token}));
        token
    };
    let older = upload(&mut host, "1");
    parsed.recv_timeout(Duration::from_secs(12)).unwrap();
    let newer = upload(&mut host, "2");
    resume.send(()).unwrap();
    let approval =
        |token, operation| json!({"call":"importAccept","token":token,"operation":operation});
    assert_eq!(
        raw(
            &mut host,
            approval(&older, "00000000000000000000000000000001")
        )["error"]["reason"],
        "staleImport"
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(12);
    loop {
        let status = call(&mut host, json!({"call":"importStatus","token":newer}));
        match status["state"].as_str() {
            Some("review") => {
                assert_eq!(status["report"]["editable"], true);
                break;
            }
            Some("parsing") if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5))
            }
            _ => panic!("The newer source did not reach review: {status}"),
        }
    }
    assert_eq!(
        call(
            &mut host,
            json!({"call":"read","session":before["score"]["session"],"page":request})
        ),
        before
    );
    let accepted = call(
        &mut host,
        approval(&newer, "00000000000000000000000000000002"),
    );
    assert_ne!(accepted["receipt"]["session"], before["score"]["session"]);
    assert_eq!(
        accepted["page"]["score"]["parts"][0]["staves"][0]["bars"][0]["voices"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}
