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

/// Traces every tone of the received exercise from its source to its sound.
/// The given number of dotted eighths in voice 2 are written rests instead.
fn traced_response(name: &str, bytes: &[u8], content_id: &str, rests: usize) -> (Vec<u8>, Source) {
    use std::sync::atomic::AtomicBool;

    let tones = 26 - rests;
    let upload = SourceUpload {
        name: name.into(),
        bytes: bytes.to_vec(),
    };
    let expected = Source::new(SourceFormat::MusicXml, &upload.name, &upload.bytes);
    assert_eq!(expected.content_id, content_id);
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
    assert_eq!(associations.len(), tones);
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
    assert_eq!(lane_lengths, [16, 10 - rests]);
    assert_eq!(peak, [8, 5]);
    assert_eq!(by_identity.len(), tones);
    let staff = &project.score().unwrap().parts()[0].staves()[0];
    let written = staff.voices().iter().flat_map(|voice| voice.events());
    assert_eq!(
        written.clone().filter(|event| event.is_rest()).count(),
        rests
    );
    assert_eq!(
        written
            .map(|event| event.id())
            .collect::<HashSet<_>>()
            .len(),
        26
    );
    assert_eq!(staff.dynamics().len(), 26);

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
        assert_eq!(plan.notes().len(), tones);
        assert_eq!(plan.holds().len(), tones);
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
        assert_eq!(contributors.len(), tones);
        assert_eq!(written_ids.len(), tones);
    }
    (response, expected)
}

/// Decodes a readable answer that must install nothing, and returns the place
/// where its proof fails.
fn refused_proof(candidate: &Value, expected: &Source, label: &str) -> Option<Location> {
    let prepared = decode(&serde_json::to_vec(candidate).unwrap(), expected).unwrap();
    assert!(prepared.project.is_none(), "{label}");
    assert!(prepared.associations.is_empty(), "{label}");
    assert!(!prepared.report.editable, "{label}");
    assert_eq!(prepared.report.fatal, 1, "{label}");
    let refusal = prepared.report.diagnostics.last().unwrap();
    assert_eq!(refusal.code, "gpPairProof", "{label}");
    refusal.location
}

/// The original exercise, in which every event is a tone.
fn sounding_response() -> (Value, Source) {
    let (response, expected) = traced_response(
        "two-voices.gp",
        fixture::EXERCISE,
        "sha256:ccbe4f3e43219ac8586cbed14fa35fbd1d7638cd94e5c951f0d46f62d550940a",
        0,
    );
    (serde_json::from_slice(&response).unwrap(), expected)
}

#[test]
fn guarded_pair_wire_and_contributors() {
    let (envelope, expected) = sounding_response();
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
        if label == "uploadDigest" {
            let refused = decode(&serde_json::to_vec(&mutated).unwrap(), &expected);
            assert_eq!(refused.unwrap_err().reason, "importResponse");
        } else {
            refused_proof(&mutated, &expected, label);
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

fn rested_response() -> (Value, Source) {
    let (response, expected) = traced_response(
        "with-rest.gp",
        fixture::WITH_REST,
        "sha256:78b2cc629f16c550f55b5dda6e1c8bf6ee9bbb12a77e449b668db53c4e0a0f8e",
        2,
    );
    (serde_json::from_slice(&response).unwrap(), expected)
}

#[test]
fn a_paired_rest_has_exactly_one_wire_form() {
    let (envelope, expected) = rested_response();
    let value = json!({"base":"eighth","dots":1,"tuplet":null});
    let rest = json!({"value":value,"rest":true});
    let tone = json!({
        "value":{"base":"sixteenth","dots":0,"tuplet":null},
        "stop":{"string":2,"fret":3},"written":{"step":"D","alteration":0,"octave":5}
    });
    let lane = &envelope["gp_qualification"]["paired_voices"]["bars"][0]["lanes"][1];
    assert_eq!((&lane[0], &lane[1]), (&rest, &tone));

    let with = |entry: &Value, name: &str, field: Value| {
        let mut entry = entry.clone();
        entry[name] = field;
        entry
    };
    let without = |entry: &Value, name: &str| {
        let mut entry = entry.clone();
        entry.as_object_mut().unwrap().remove(name).unwrap();
        entry
    };
    for (entry, malformed) in [
        (0, with(&rest, "rest", json!(false))),
        (0, with(&rest, "rest", Value::Null)),
        (0, with(&rest, "rest", json!(1))),
        (0, with(&rest, "rest", json!("true"))),
        (0, with(&rest, "value", Value::Null)),
        (0, with(&rest, "stop", tone["stop"].clone())),
        (0, with(&rest, "stop", Value::Null)),
        (0, with(&rest, "notes", json!([]))),
        (0, without(&rest, "rest")),
        (0, without(&rest, "value")),
        (0, json!([value, true])),
        (0, Value::Null),
        (1, with(&tone, "rest", json!(true))),
        (1, with(&tone, "rest", json!(false))),
        (1, with(&tone, "rest", Value::Null)),
        (1, without(&tone, "stop")),
        (1, without(&tone, "written")),
    ] {
        let mut changed = envelope.clone();
        changed["gp_qualification"]["paired_voices"]["bars"][0]["lanes"][1][entry] =
            malformed.clone();
        let refused = decode(&serde_json::to_vec(&changed).unwrap(), &expected);
        assert_eq!(refused.unwrap_err().reason, "importResponse", "{malformed}");
    }
    let repeated = envelope
        .to_string()
        .replacen(r#""rest":true"#, r#""rest":true,"rest":true"#, 1);
    let refused = decode(repeated.as_bytes(), &expected);
    assert_eq!(refused.unwrap_err().reason, "importResponse");

    // A list of the three values in their order is no tone, whether or not the
    // score has rests. The object stays readable and has to match the score.
    let listed = json!([tone["value"], tone["stop"], tone["written"]]);
    let mut other = with(&tone, "stop", json!({"string":2,"fret":5}));
    other["written"]["step"] = json!("E");
    let (sounding, original) = sounding_response();
    for (candidate, expected) in [(&envelope, &expected), (&sounding, &original)] {
        let playing = |entry: &Value| {
            let mut changed = candidate.clone();
            changed["gp_qualification"]["paired_voices"]["bars"][0]["lanes"][1][1] = entry.clone();
            changed
        };
        assert_eq!(playing(&tone), *candidate);
        assert!(editable(candidate, expected));
        let refused = decode(&serde_json::to_vec(&playing(&listed)).unwrap(), expected);
        assert_eq!(refused.unwrap_err().reason, "importResponse", "{listed}");
        assert_eq!(
            refused_proof(&playing(&other), expected, "other tone"),
            Some(Location {
                part: 1,
                staff: 1,
                voice: 2,
                measure: 1,
                element: 2,
            })
        );
    }

    // The written value inside either object still ignores a field that it does
    // not know.
    for (entry, sixteenths) in [(0, 3), (1, 1)] {
        let mut extended = envelope.clone();
        extended["gp_qualification"]["paired_voices"]["bars"][0]["lanes"][1][entry]["value"]["unrelated"] =
            json!(true);
        let prepared = decode(&serde_json::to_vec(&extended).unwrap(), &expected).unwrap();
        assert!(prepared.report.editable);
        let project = prepared.project.unwrap();
        let voice = &project.score().unwrap().parts()[0].staves()[0].voices()[1];
        let event = &voice.events()[entry];
        assert_eq!(event.is_rest(), entry == 0);
        assert_eq!(
            event.length().value(),
            librecompose_project_core::Rational::new(sixteenths, 4).unwrap()
        );
    }
}

#[test]
fn a_written_rest_and_its_proof_must_agree_on_every_fact() {
    let (envelope, expected) = rested_response();
    let place = |voice, element| {
        Some(Location {
            part: 1,
            staff: 1,
            voice,
            measure: 1,
            element,
        })
    };
    type Change = (&'static str, Option<Location>, fn(&mut Value));
    let score: [Change; 13] = [
        ("tone for the rest", place(2, 1), |staff| {
            let mut notes = staff["voices"]["2"][1]["notes"].clone();
            notes[0]["location"]["element"] = json!(1);
            staff["voices"]["2"][0]["notes"] = notes;
        }),
        ("rest for the tone", place(2, 2), |staff| {
            staff["voices"]["2"][1]["notes"] = json!([]);
        }),
        ("removed rest", place(2, 1), |staff| {
            staff["voices"]["2"].as_array_mut().unwrap().remove(0);
        }),
        ("swapped order", place(2, 1), |staff| {
            let lane = staff["voices"]["2"].as_array_mut().unwrap();
            lane.swap(0, 1);
            lane[0]["onset"] = json!([0, 1]);
            lane[0]["notes"][0]["location"]["element"] = json!(1);
            lane[1]["onset"] = json!([1, 4]);
        }),
        ("changed onset", place(2, 1), |staff| {
            staff["voices"]["2"][0]["onset"] = json!([1, 4]);
        }),
        ("changed length", place(2, 1), |staff| {
            staff["voices"]["2"][0]["length"] = json!([1, 2]);
        }),
        ("changed value", place(2, 1), |staff| {
            staff["voices"]["2"][0]["value"]["dots"] = json!(0);
        }),
        ("other bar", place(2, 1), |staff| {
            staff["voices"]["2"][0]["bar"] = json!(1);
        }),
        ("grace", place(2, 1), |staff| {
            staff["voices"]["2"][0]["grace"] = json!({"sequence":1,"slashed":false});
        }),
        ("leftover rest", None, |staff| {
            let lane = staff["voices"]["2"].as_array_mut().unwrap();
            let mut extra = lane[5].clone();
            extra["onset"] = json!([4, 1]);
            lane.push(extra);
        }),
        ("missing dynamic", None, |staff| {
            let mark = staff["dynamics"].as_array_mut().unwrap().remove(1);
            assert_eq!(mark, json!([0, [0, 1], 2, "Mf"]));
        }),
        ("moved dynamic", None, |staff| {
            staff["dynamics"][1][1] = json!([1, 4]);
        }),
        ("other dynamic", None, |staff| {
            staff["dynamics"][1][3] = json!("F");
        }),
    ];
    for (label, at, change) in score {
        let mut changed = envelope.clone();
        change(&mut changed["score"]["parts"][0]["staves"][0]);
        assert_ne!(changed, envelope, "{label}");
        assert_eq!(refused_proof(&changed, &expected, label), at, "{label}");
    }

    let proof: [Change; 7] = [
        ("tone for the rest", place(2, 1), |lane| {
            let value = lane[0]["value"].clone();
            lane[0] = lane[1].clone();
            lane[0]["value"] = value;
        }),
        ("rest for the tone", place(2, 2), |lane| {
            lane[1] = json!({"value":lane[1]["value"],"rest":true});
        }),
        ("removed rest", None, |lane| {
            lane.as_array_mut().unwrap().remove(0);
        }),
        ("leftover rest", None, |lane| {
            let extra = lane[0].clone();
            lane.as_array_mut().unwrap().push(extra);
        }),
        ("swapped order", place(2, 1), |lane| {
            lane.as_array_mut().unwrap().swap(0, 1);
        }),
        ("moved border", place(2, 1), |lane| {
            for index in [0, 1] {
                lane[index]["value"] = json!({"base":"eighth","dots":0,"tuplet":null});
            }
        }),
        ("lost dot", place(0, 0), |lane| {
            lane[0]["value"]["dots"] = json!(0);
        }),
    ];
    for (label, at, change) in proof {
        let mut changed = envelope.clone();
        change(&mut changed["gp_qualification"]["paired_voices"]["bars"][0]["lanes"][1]);
        assert_ne!(changed, envelope, "{label}");
        assert_eq!(refused_proof(&changed, &expected, label), at, "{label}");
    }
}

fn received(xml: &str) -> (Value, Source) {
    use std::sync::atomic::AtomicBool;

    let upload = SourceUpload {
        name: "rests.gp".to_owned(),
        bytes: fixture::archive(xml),
    };
    let response = linux::parse(
        &worker_path(),
        &upload,
        &AtomicBool::new(false),
        Duration::from_secs(10),
    )
    .unwrap();
    (
        serde_json::from_slice(&response).unwrap(),
        Source::new(SourceFormat::MusicXml, &upload.name, &upload.bytes),
    )
}

fn editable(candidate: &Value, expected: &Source) -> bool {
    let response = serde_json::to_vec(candidate).unwrap();
    assert!(response.len() < CANDIDATE_LIMIT);
    let prepared = decode(&response, expected).unwrap();
    prepared.report.editable && prepared.project.is_some()
}

#[test]
fn swapped_formats_and_versions_cannot_prepare_either_modern_pair() {
    let gp8 = fixture::source();
    let gp7 = gp8
        .replace("<GPVersion>8.0.0</GPVersion>", "<GPVersion>7.2</GPVersion>")
        .replace(
            "<EncodingDescription>GP8</EncodingDescription>",
            "<EncodingDescription>GP7</EncodingDescription>",
        );
    for (xml, format, version, other_format, other_version, same_major) in [
        (gp7, "gp7", "7.2", "gp8", "8.0.0", "7.3"),
        (gp8, "gp8", "8.0.0", "gp7", "7.2", "8.1.0"),
    ] {
        let (reply, expected) = received(&xml);
        let qualification = &reply["gp_qualification"];
        assert_eq!(reply["report"]["source"]["format"], format);
        assert_eq!(reply["report"]["source"]["version"], version);
        assert_eq!(qualification["format"], format);
        assert_eq!(qualification["paired_voices"]["version"], version);
        assert!(editable(&reply, &expected));

        let mut changed = reply.clone();
        changed["report"]["source"]["format"] = json!(other_format);
        assert_eq!(refused_proof(&changed, &expected, "source format"), None);
        changed["gp_qualification"]["format"] = json!(other_format);
        assert_eq!(
            refused_proof(&changed, &expected, "conflicting major"),
            None
        );
        changed["report"]["source"]["version"] = json!(other_version);
        assert_eq!(
            refused_proof(&changed, &expected, "other format and version"),
            None
        );

        let mut changed = reply.clone();
        changed["gp_qualification"]["format"] = json!(other_format);
        assert_eq!(
            refused_proof(&changed, &expected, "qualification format"),
            None
        );

        let mut changed = reply.clone();
        changed["report"]["source"]["version"] = Value::Null;
        assert_eq!(
            refused_proof(&changed, &expected, "missing source version"),
            None
        );
        changed["report"]["source"]["version"] = json!(same_major);
        assert_eq!(
            refused_proof(&changed, &expected, "changed source version"),
            None
        );

        let mut changed = reply;
        changed["gp_qualification"]["paired_voices"]["version"] = json!(other_version);
        assert_eq!(refused_proof(&changed, &expected, "proof version"), None);
    }
}

/// Takes the tone out of one event, in the score and in its proof.
fn silence(candidate: &mut Value, bar: usize, voice: usize, event: usize) {
    let slot = voice.to_string();
    candidate["score"]["parts"][0]["staves"][0]["voices"][slot.as_str()]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .filter(|written| written["bar"] == bar)
        .nth(event)
        .unwrap()["notes"] = json!([]);
    let entry =
        &mut candidate["gp_qualification"]["paired_voices"]["bars"][bar]["lanes"][voice - 1][event];
    *entry = json!({"value":entry["value"],"rest":true});
}

#[test]
fn a_consistent_answer_with_rests_still_has_to_meet_the_paired_profile() {
    let failed_bar = |measure| {
        Some(Location {
            part: 1,
            staff: 1,
            measure,
            ..Location::default()
        })
    };
    // Each bar has one silent voice. Without the other one nothing sounds.
    let (quiet, expected) = received(&fixture::with_beats([
        "0 1 0 1 0 1 0 1",
        "6 6 6 6",
        "5 5 5 5 5 5 5 5",
        "2 3 4 4 4",
    ]));
    assert!(editable(&quiet, &expected));
    for (bar, voice, events) in [(0, 1, 8), (1, 2, 5)] {
        let mut silent = quiet.clone();
        for event in 0..events {
            silence(&mut silent, bar, voice, event);
        }
        assert_eq!(
            refused_proof(&silent, &expected, "silent bar"),
            failed_bar(bar as u16 + 1)
        );
    }

    let (envelope, expected) = rested_response();
    let mut empty = envelope.clone();
    let staff = &mut empty["score"]["parts"][0]["staves"][0];
    staff["voices"]["2"].as_array_mut().unwrap().drain(..5);
    let marks = staff["dynamics"].as_array_mut().unwrap();
    marks.retain(|mark| mark[0] != 0 || mark[2] != 2);
    let count = marks.len();
    empty["gp_qualification"]["dynamics"][1] = json!(count);
    empty["gp_qualification"]["paired_voices"]["bars"][0]["lanes"][1] = json!([]);
    assert_eq!(
        refused_proof(&empty, &expected, "empty voice"),
        failed_bar(1)
    );

    let quarter = ("quarter", 0, false, [1, 1]);
    let triplet = ("quarter", 0, true, [2, 3]);
    let eighth = ("eighth", 0, false, [1, 2]);
    let sixteenth = ("sixteenth", 0, false, [1, 4]);
    for (label, silent, lane) in [
        (
            "short rest",
            0..0,
            [eighth, sixteenth, quarter, quarter, quarter],
        ),
        (
            "long rest",
            0..0,
            [quarter, sixteenth, quarter, quarter, quarter],
        ),
        (
            "triplet rests",
            1..3,
            [triplet, triplet, triplet, quarter, quarter],
        ),
        (
            "three dots",
            0..0,
            [
                ("quarter", 3, false, [15, 8]),
                ("thirtySecond", 0, false, [1, 8]),
                quarter,
                eighth,
                eighth,
            ],
        ),
    ] {
        let mut changed = envelope.clone();
        for event in silent {
            silence(&mut changed, 0, 2, event);
        }
        replace_rhythm(&mut changed, 2, &lane);
        assert_eq!(
            refused_proof(&changed, &expected, label),
            failed_bar(1),
            "{label}"
        );
    }

    // The sixteenth after the rest moves to another stop.
    for (string, fret, step, alteration, accepted) in [
        // Its G4 ends exactly where voice 1 plays that key again.
        (2, 8, "G", 0, true),
        // Voice 1 still holds its F sharp 4 on string 1.
        (2, 7, "F", 1, false),
        (1, 5, "A", 0, false),
    ] {
        let mut changed = envelope.clone();
        let stop = json!({"string":string,"fret":fret});
        let written = json!({"step":step,"alteration":alteration,"octave":5});
        let note = &mut changed["score"]["parts"][0]["staves"][0]["voices"]["2"][1]["notes"][0];
        note["stop"] = stop.clone();
        note["written"] = written.clone();
        let tone = &mut changed["gp_qualification"]["paired_voices"]["bars"][0]["lanes"][1][1];
        tone["stop"] = stop;
        tone["written"] = written;
        if accepted {
            assert!(editable(&changed, &expected));
        } else {
            assert_eq!(refused_proof(&changed, &expected, step), failed_bar(1));
        }
    }
}

/// Repeats the bars of a received pair in the given order.
fn repeat_bars(candidate: &Value, order: &[usize]) -> Value {
    let mut repeated = candidate.clone();
    let proof = &candidate["gp_qualification"]["paired_voices"]["bars"];
    repeated["gp_qualification"]["paired_voices"]["bars"] =
        order.iter().map(|&bar| proof[bar].clone()).collect();
    repeated["score"]["bars"] = (1..)
        .zip(order)
        .map(|(number, &bar)| {
            let mut bar = candidate["score"]["bars"][bar].clone();
            bar["number"] = json!(number.to_string());
            bar
        })
        .collect();
    let staff = &candidate["score"]["parts"][0]["staves"][0];
    let copied = &mut repeated["score"]["parts"][0]["staves"][0];
    copied["keys"] = (0..order.len()).map(|bar| json!([bar, 0])).collect();
    copied["dynamics"] = Value::Array(Vec::new());
    for voice in ["1", "2"] {
        copied["voices"][voice] = Value::Array(Vec::new());
    }
    for (index, bar) in order.iter().enumerate() {
        for voice in ["1", "2"] {
            for event in staff["voices"][voice].as_array().unwrap() {
                if event["bar"] == *bar {
                    let mut event = event.clone();
                    event["bar"] = json!(index);
                    for note in event["notes"].as_array_mut().unwrap() {
                        note["location"]["measure"] = json!(index + 1);
                    }
                    copied["voices"][voice].as_array_mut().unwrap().push(event);
                }
            }
        }
        for mark in staff["dynamics"].as_array().unwrap() {
            if mark[0] == *bar {
                let mut mark = mark.clone();
                mark[0] = json!(index);
                copied["dynamics"].as_array_mut().unwrap().push(mark);
            }
        }
    }
    let count = copied["dynamics"].as_array().unwrap().len();
    repeated["gp_qualification"]["dynamics"][1] = json!(count);
    repeated
}

#[test]
fn the_host_counts_written_rests_toward_both_limits() {
    let (full, expected) = received(&fixture::resting_source(5, &[[128, 128]]));
    assert!(editable(&full, &expected));
    // Split the last rest of voice 2 into two halves of the same length.
    let mut dense = full.clone();
    let half = json!({"base":"hundredTwentyEighth","dots":0,"tuplet":null});
    let staff = &mut dense["score"]["parts"][0]["staves"][0];
    let lane = staff["voices"]["2"].as_array_mut().unwrap();
    let last = lane.last_mut().unwrap();
    assert_eq!(last["onset"], json!([79, 16]));
    last["value"] = half.clone();
    last["length"] = json!([1, 32]);
    let mut extra = last.clone();
    extra["onset"] = json!([159, 32]);
    lane.push(extra);
    let marks = staff["dynamics"].as_array_mut().unwrap();
    marks.push(json!([0, [159, 32], 2, "Mf"]));
    dense["gp_qualification"]["dynamics"][1] = json!(257);
    let lane = dense["gp_qualification"]["paired_voices"]["bars"][0]["lanes"][1]
        .as_array_mut()
        .unwrap();
    lane.last_mut().unwrap()["value"] = half;
    lane.push(lane[127].clone());
    assert_eq!(lane.len(), 129);
    assert_eq!(
        refused_proof(&dense, &expected, "129 events"),
        Some(Location {
            part: 1,
            staff: 1,
            measure: 1,
            ..Location::default()
        })
    );

    // The project model holds at most 16,384 dynamics on a staff, so neither of
    // the next two scores can open. Only the second one already fails its proof.
    // Both have 129 bars and 258 tones, and the second has a single rest more.
    let (bars, expected) = received(&fixture::resting_source(
        4,
        &[[128, 128], [65, 65], [124, 128], [125, 128]],
    ));
    assert!(editable(&repeat_bars(&bars, &[0; 64]), &expected));
    let mut order = vec![0; 126];
    order.extend([1, 1, 2]);
    let limit = repeat_bars(&bars, &order);
    assert_eq!(limit["gp_qualification"]["dynamics"][1], 32_768);
    let prepared = decode(&serde_json::to_vec(&limit).unwrap(), &expected).unwrap();
    assert_eq!(
        prepared.report.diagnostics.last().unwrap().code,
        "coreValidation"
    );
    order[128] = 3;
    let over = repeat_bars(&bars, &order);
    assert_eq!(over["gp_qualification"]["dynamics"][1], 32_769);
    assert_eq!(refused_proof(&over, &expected, "32,769 events"), None);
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
