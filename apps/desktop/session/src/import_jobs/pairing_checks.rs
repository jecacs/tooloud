use std::collections::{HashMap, HashSet};
use std::time::Duration;

use librecompose_playback_plan::{PartRoute, Route, ScorePlan, Slot};
use librecompose_project_core::{SampleRate, SessionId};
use serde_json::{Value, json};

use super::tests::{fixture_gp_response, real_gp_response};
use super::{SourceUpload, decode, decode_upload, worker_path};
use crate::import::{CANDIDATE_LIMIT, Location, Source, SourceFormat};
use crate::protocol::Value as WrittenValue;

#[path = "../../tests/support/paired.rs"]
mod fixture;

/// Traces every tone of the received exercise from its source to its sound.
/// The given number of dotted eighths in voice 2 are written rests instead.
fn traced_response(name: &str, bytes: &[u8], content_id: &str, rests: usize) -> (Vec<u8>, Source) {
    let tones = 26 - rests;
    let upload = SourceUpload {
        name: name.into(),
        bytes: bytes.to_vec(),
    };
    let expected = Source::new(SourceFormat::MusicXml, &upload.name, &upload.bytes);
    assert_eq!(expected.content_id, content_id);
    let response = real_gp_response(&upload);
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
    let at = |voice, element| {
        Some(Location {
            part: 1,
            staff: 1,
            measure: 1,
            voice,
            element,
        })
    };
    for (label, position) in [
        ("crossVoiceScope", None),
        ("deduplicatedScope", None),
        ("alteredDynamic", None),
        ("swappedChild", at(1, 1)),
        ("wrongAssociation", at(2, 1)),
        ("wrongParent", at(2, 1)),
        ("changedPitch", at(1, 2)),
        ("spellingOnly", at(1, 2)),
        ("changedLength", at(2, 2)),
        ("changedPosition", at(2, 2)),
        ("missingLane", None),
        ("wrongLane", None),
        ("extraLane", None),
        ("proofOccurrence", at(0, 0)),
        ("proofDigest", None),
        ("claim", None),
        ("duplicateClaim", None),
        ("qualification", None),
        ("unqualified", None),
        ("version", None),
        ("tempo", None),
        ("grid", None),
        ("singleVoiceClaim", None),
        ("uploadDigest", None),
        ("orderedPartClaim", None),
        ("programOutsideProfile", None),
        ("coordinatedUnison", at(0, 0)),
        ("coordinatedInvalidKey", at(0, 0)),
        ("coordinatedZeroTempo", None),
        ("coordinatedStringConflict", at(0, 0)),
        ("coordinatedTuplet", at(0, 0)),
        ("coordinatedFractionalTicks", at(0, 0)),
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
            assert_eq!(
                refused_proof(&mutated, &expected, label),
                position,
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
    let upload = SourceUpload {
        name: "rests.gp".to_owned(),
        bytes: fixture::archive(xml),
    };
    let response = fixture_gp_response(&upload);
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
    let upload = SourceUpload {
        name: "whole-notes.gp".to_owned(),
        bytes: fixture::archive(&fixture::regular_source(2, 8, 1, 8, "Whole")),
    };
    let expected = Source::new(SourceFormat::MusicXml, &upload.name, &upload.bytes);
    let response = fixture_gp_response(&upload);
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

const MIXED: &[u8] = include_bytes!("../../../../../tests/fixtures/import/ensemble/mixed.gp");
const MIXED_GP7: &[u8] =
    include_bytes!("../../../../../tests/fixtures/import/ensemble/mixed-gp7.gp");

fn mixed_response(
    name: &str,
    bytes: &[u8],
    voices: [usize; 2],
    receive: fn(&SourceUpload) -> Vec<u8>,
) -> (Value, Source) {
    let upload = SourceUpload {
        name: name.into(),
        bytes: bytes.to_vec(),
    };
    let expected = Source::new(SourceFormat::MusicXml, name, bytes);
    let response = receive(&upload);
    let prepared = decode_upload(&response, &expected, Some(bytes)).unwrap();
    assert!(
        prepared.report.editable,
        "{:?}",
        prepared.report.diagnostics
    );
    let project = prepared.project.unwrap();
    let parts = project.score().unwrap().parts();
    assert_eq!(parts.len(), 2);
    for (part, voice_count) in parts.iter().zip(voices) {
        let staff = &part.staves()[0];
        assert_eq!(staff.voices().len(), voice_count);
        assert_eq!(
            staff.dynamics().len(),
            if voice_count == 1 { 16 } else { 26 }
        );
    }
    assert_eq!(prepared.associations.len(), 40);
    (serde_json::from_slice(&response).unwrap(), expected)
}

fn mixed_proof(wire: &mut Value) -> &mut Value {
    &mut wire["gp_qualification"]["paired_voices"]
}

fn mixed_refusal(wire: &Value, expected: &Source, label: &str) -> Option<Location> {
    let prepared =
        decode_upload(&serde_json::to_vec(wire).unwrap(), expected, Some(MIXED)).unwrap();
    assert!(
        prepared.project.is_none() && prepared.associations.is_empty(),
        "{label}"
    );
    assert!(!prepared.report.editable, "{label}");
    assert_eq!(prepared.report.fatal, 1, "{label}");
    let diagnostic = prepared.report.diagnostics.last().unwrap();
    assert_eq!(diagnostic.code, "gpPairProof", "{label}");
    diagnostic.location
}

#[test]
fn mixed_proof_upload_checks_the_new_shapes_and_the_supplied_zip() {
    for (name, bytes, version) in [
        ("mixed.gp", MIXED, "8.0.0"),
        ("mixed-gp7.gp", MIXED_GP7, "7.2"),
    ] {
        let (mut original, expected) = mixed_response(name, bytes, [1, 2], real_gp_response);
        assert_eq!(original["schema"], 5);
        let proof = mixed_proof(&mut original);
        assert_eq!(proof["version"], version);
        assert_eq!(proof["content_id"], expected.content_id);
        assert_eq!(proof["program"], 24);
        assert_eq!(proof["bars"][0]["lanes"].as_array().unwrap().len(), 1);
        let second = proof["additional_parts"].as_array().unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0]["program"], 25);
        assert_eq!(second[0]["bars"][0]["lanes"].as_array().unwrap().len(), 2);
        let part = second[0].clone();
        let transport_refusal = |encoded: &[u8]| {
            assert_eq!(
                decode_upload(encoded, &expected, Some(bytes))
                    .unwrap_err()
                    .reason,
                "importResponse"
            );
        };
        for malformed in [
            json!(false),
            Value::Null,
            json!([]),
            part.clone(),
            json!([null]),
            json!([false]),
            json!([[25, part["bars"]]]),
            json!([{"program":25,"bars":part["bars"],"extra":true}]),
            json!([{"program":25}]),
            json!(vec![part.clone(); 8]),
        ] {
            let mut changed = original.clone();
            mixed_proof(&mut changed)["additional_parts"] = malformed;
            transport_refusal(&serde_json::to_vec(&changed).unwrap());
        }
        let mut missing = original.clone();
        mixed_proof(&mut missing)
            .as_object_mut()
            .unwrap()
            .remove("additional_parts");
        transport_refusal(&serde_json::to_vec(&missing).unwrap());

        let encoded = original.to_string();
        let duplicate = encoded.replacen(r#""program":25"#, r#""program":25,"program":25"#, 1);
        assert_ne!(duplicate, encoded);
        transport_refusal(duplicate.as_bytes());
        let field = r#""additional_parts":["#;
        let duplicate = encoded.replacen(field, r#""additional_parts":[],"additional_parts":["#, 1);
        assert_ne!(duplicate, encoded);
        transport_refusal(duplicate.as_bytes());

        for (index, malformed) in [
            (
                0,
                json!({"value":part["bars"][0]["lanes"][1][0]["value"],"rest":false}),
            ),
            (0, json!([part["bars"][0]["lanes"][1][0]["value"], true])),
            (
                1,
                json!([
                    part["bars"][0]["lanes"][1][1]["value"],
                    part["bars"][0]["lanes"][1][1]["stop"],
                    part["bars"][0]["lanes"][1][1]["written"]
                ]),
            ),
        ] {
            let mut changed = original.clone();
            mixed_proof(&mut changed)["additional_parts"][0]["bars"][0]["lanes"][1][index] =
                malformed;
            transport_refusal(&serde_json::to_vec(&changed).unwrap());
        }
        for malformed in [json!([]), json!([[], [], []]), json!({"1":[]}), Value::Null] {
            let mut changed = original.clone();
            mixed_proof(&mut changed)["additional_parts"][0]["bars"][0]["lanes"] = malformed;
            transport_refusal(&serde_json::to_vec(&changed).unwrap());
        }
        let mut wrong_name = original.clone();
        wrong_name["report"]["source"]["displayName"] = json!("other.gp");
        transport_refusal(&serde_json::to_vec(&wrong_name).unwrap());
        let mut wrong_digest = original.clone();
        wrong_digest["report"]["source"]["contentId"] = json!("sha256:other");
        transport_refusal(&serde_json::to_vec(&wrong_digest).unwrap());

        // The worker envelope is otherwise coherent and matches the exact
        // name and digest of the supplied non-ZIP bytes.
        let substitute = b"BCFZ is not a ZIP local-header signature";
        let expected = Source::new(SourceFormat::MusicXml, name, substitute);
        original["report"]["source"]["contentId"] = json!(expected.content_id);
        mixed_proof(&mut original)["content_id"] = json!(expected.content_id);
        let encoded = serde_json::to_vec(&original).unwrap();
        assert!(
            decode_upload(&encoded, &expected, None)
                .unwrap()
                .report
                .editable
        );
        assert_eq!(
            decode_upload(&encoded, &expected, Some(substitute))
                .unwrap_err()
                .reason,
            "importResponse"
        );
    }
}

#[test]
fn mixed_proof_covers_every_ordered_part_and_event() {
    let (mut original, expected) = mixed_response("mixed.gp", MIXED, [1, 2], fixture_gp_response);
    let staff = &mut original["score"]["parts"][0]["staves"][0];
    for mark in staff["dynamics"].as_array_mut().unwrap() {
        mark[3] = json!("P");
    }
    original["gp_qualification"]["dynamics"][0] = json!("P");
    let mut unison = original.clone();
    let opening_tone = mixed_proof(&mut unison)["bars"][0]["lanes"][0][0].clone();
    mixed_proof(&mut unison)["additional_parts"][0]["bars"][0]["lanes"][0][0] =
        opening_tone.clone();
    let opening_note = &mut unison["score"]["parts"][1]["staves"][0]["voices"]["1"][0]["notes"][0];
    opening_note["written"] = opening_tone["written"].clone();
    opening_note["stop"] = opening_tone["stop"].clone();
    let prepared = decode_upload(
        &serde_json::to_vec(&unison).unwrap(),
        &expected,
        Some(MIXED),
    )
    .unwrap();
    assert!(prepared.report.editable);
    let project = prepared.project.unwrap();
    let opening: Vec<_> = project
        .describe_notes()
        .filter(|note| {
            note.position.measure() == project.timeline().measures()[0].id()
                && note.position.offset().value() == librecompose_project_core::Rational::ZERO
        })
        .collect();
    assert_eq!(opening.len(), 2);
    assert_ne!(opening[0].note, opening[1].note);
    assert_ne!(opening[0].part, opening[1].part);
    assert!(
        opening
            .iter()
            .all(|note| note.sounding().unwrap().midi() == 67)
    );

    let location = |part, measure, voice, element| {
        Some(Location {
            part,
            staff: 1,
            voice,
            measure,
            element,
        })
    };
    for label in [
        "extra part",
        "missing dynamics",
        "swapped dynamics",
        "voice shape",
        "later omitted voice",
        "ordinal",
        "stop",
        "second bar permutation",
        "dropped event",
        "extra event",
        "damaged rest",
        "grid",
        "program",
        "wrong version",
        "proof digest",
        "duplicate claim",
        "single capability",
        "ordinary parts capability",
        "forged articulation",
        "coordinated collision",
    ] {
        let mut wire = original.clone();
        let at = match label {
            "extra part" => {
                let other = mixed_proof(&mut wire)["additional_parts"][0].clone();
                mixed_proof(&mut wire)["additional_parts"]
                    .as_array_mut()
                    .unwrap()
                    .push(other);
                None
            }
            "missing dynamics" => {
                wire["gp_qualification"]["additional_dynamics"][0] = Value::Null;
                location(2, 0, 0, 0)
            }
            "swapped dynamics" => {
                let first = wire["gp_qualification"]["dynamics"].clone();
                wire["gp_qualification"]["dynamics"] =
                    wire["gp_qualification"]["additional_dynamics"][0].clone();
                wire["gp_qualification"]["additional_dynamics"][0] = first;
                location(1, 0, 0, 0)
            }
            "voice shape" => {
                let voices = wire["score"]["parts"][1]["staves"][0]["voices"]
                    .as_object_mut()
                    .unwrap();
                let moved = voices.remove("2").unwrap();
                voices.insert("3".into(), moved);
                location(2, 0, 0, 0)
            }
            "later omitted voice" => {
                mixed_proof(&mut wire)["additional_parts"][0]["bars"][1]["lanes"]
                    .as_array_mut()
                    .unwrap()
                    .pop();
                location(2, 2, 0, 0)
            }
            "ordinal" => {
                wire["score"]["parts"][0]["staves"][0]["voices"]["1"][8]["notes"][0]["location"]
                    ["element"] = json!(2);
                location(1, 2, 1, 1)
            }
            "stop" => {
                wire["score"]["parts"][0]["staves"][0]["voices"]["1"][8]["notes"][0]["stop"]["fret"] =
                    json!(2);
                location(1, 2, 1, 1)
            }
            "second bar permutation" => {
                mixed_proof(&mut wire)["additional_parts"][0]["bars"][1]["lanes"][0]
                    .as_array_mut()
                    .unwrap()
                    .swap(4, 5);
                location(2, 2, 1, 5)
            }
            "dropped event" => {
                wire["score"]["parts"][0]["staves"][0]["voices"]["1"]
                    .as_array_mut()
                    .unwrap()
                    .pop();
                location(1, 2, 1, 8)
            }
            "extra event" => {
                let lane = wire["score"]["parts"][0]["staves"][0]["voices"]["1"]
                    .as_array_mut()
                    .unwrap();
                let mut trailing = lane.last().unwrap().clone();
                trailing["onset"] = json!([4, 1]);
                lane.push(trailing);
                location(1, 0, 0, 0)
            }
            "damaged rest" => {
                wire["score"]["parts"][1]["staves"][0]["voices"]["2"][5]["length"] = json!([1, 2]);
                location(2, 2, 2, 1)
            }
            "grid" => {
                wire["score"]["bars"][1]["length"] = json!([3, 1]);
                location(1, 2, 0, 0)
            }
            "program" => {
                mixed_proof(&mut wire)["additional_parts"][0]["program"] = json!(27);
                location(2, 0, 0, 0)
            }
            "wrong version" => {
                mixed_proof(&mut wire)["version"] = json!("7.2");
                None
            }
            "proof digest" => {
                mixed_proof(&mut wire)["content_id"] = json!("sha256:other");
                None
            }
            "coordinated collision" => {
                // Voice 1 is still holding G4 at the first Voice 2 attack.
                // Move Voice 2 to the same key on a different string.
                let stop = json!({"string":2,"fret":8});
                let written = json!({"step":"G","alteration":0,"octave":5});
                let note =
                    &mut wire["score"]["parts"][1]["staves"][0]["voices"]["2"][1]["notes"][0];
                note["stop"] = stop.clone();
                note["written"] = written.clone();
                let tone =
                    &mut mixed_proof(&mut wire)["additional_parts"][0]["bars"][0]["lanes"][1][1];
                tone["stop"] = stop;
                tone["written"] = written;
                location(2, 1, 2, 2)
            }
            label => {
                let capability = match label {
                    "duplicate claim" => "gpPairedVoices",
                    "single capability" => "singleGuitarStaffVoice",
                    "ordinary parts capability" => "orderedGuitarParts",
                    "forged articulation" => "gpLetRingPreview",
                    _ => unreachable!(),
                };
                wire["report"]["capabilities"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(capability));
                None
            }
        };
        assert_ne!(wire, original, "{label}");
        assert_eq!(mixed_refusal(&wire, &expected, label), at, "{label}");
    }

    // Preserve the earlier independent gates when multiple claims are bad.
    for (claim, code) in [
        ("gpWrittenBends", "gpBendProof"),
        ("gpWrittenTransitions", "gpTransitionProof"),
        ("gpWrittenVibrato", "gpVibratoProof"),
        ("gpChangingDynamics", "gpDynamicProof"),
    ] {
        let mut wire = original.clone();
        mixed_proof(&mut wire)["content_id"] = json!("sha256:other");
        wire["report"]["capabilities"]
            .as_array_mut()
            .unwrap()
            .push(json!(claim));
        let result =
            decode_upload(&serde_json::to_vec(&wire).unwrap(), &expected, Some(MIXED)).unwrap();
        assert!(result.project.is_none() && result.associations.is_empty());
        assert_eq!(
            result.report.diagnostics.last().unwrap().code,
            code,
            "{claim}"
        );
        wire["schema"] = json!(4);
        let result =
            decode_upload(&serde_json::to_vec(&wire).unwrap(), &expected, Some(MIXED)).unwrap();
        assert_eq!(
            result.report.diagnostics.last().unwrap().code,
            "invalidCandidate",
            "{claim}"
        );
    }
}

#[test]
fn mixed_part_order_is_checked_even_for_two_single_voice_siblings() {
    let (mut original, expected) = mixed_response("mixed.gp", MIXED, [1, 2], fixture_gp_response);
    let mut third = original["score"]["parts"][0].clone();
    let lane = third["staves"][0]["voices"]["1"].as_array_mut().unwrap();
    for event in lane.iter_mut() {
        event["notes"][0]["location"]["part"] = json!(3);
    }
    let stop = json!({"string":1,"fret":5});
    let pitch = json!({"step":"A","alteration":0,"octave":5});
    lane[8]["notes"][0]["stop"] = stop.clone();
    lane[8]["notes"][0]["written"] = pitch.clone();
    original["score"]["parts"]
        .as_array_mut()
        .unwrap()
        .push(third);
    let dynamic = original["gp_qualification"]["dynamics"].clone();
    original["gp_qualification"]["additional_dynamics"]
        .as_array_mut()
        .unwrap()
        .push(dynamic);
    let proof = mixed_proof(&mut original);
    let mut later_bars = proof["bars"].clone();
    later_bars[1]["lanes"][0][0]["stop"] = stop;
    later_bars[1]["lanes"][0][0]["written"] = pitch;
    proof["additional_parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({"program":24,"bars":later_bars}));
    let result = decode_upload(
        &serde_json::to_vec(&original).unwrap(),
        &expected,
        Some(MIXED),
    )
    .unwrap();
    let project = result.project.unwrap();
    let parts = project.score().unwrap().parts();
    for (index, pitch) in [(0, 67), (2, 69)] {
        let note = project
            .describe_notes()
            .find(|note| {
                note.part == parts[index].id()
                    && note.position.measure() == project.timeline().measures()[1].id()
            })
            .unwrap();
        assert_eq!(note.sounding().unwrap().midi(), pitch);
    }

    let proof = mixed_proof(&mut original);
    let first = proof["bars"].clone();
    proof["bars"] = proof["additional_parts"][1]["bars"].clone();
    proof["additional_parts"][1]["bars"] = first;
    assert_eq!(
        mixed_refusal(&original, &expected, "permuted single-voice siblings"),
        Some(Location {
            part: 1,
            staff: 1,
            voice: 1,
            measure: 2,
            element: 1,
        })
    );
}

/// Fill 4/4 with dyadic subdivisions. For a count between powers of two,
/// split that many of the equal beats in two. Each staff sounds once per bar.
fn dense_sizes(count: usize) -> impl Iterator<Item = usize> {
    let power = 1 << count.ilog2();
    let width = 128 / power;
    (0..power).flat_map(move |index| {
        let split = index < count - power;
        std::iter::repeat_n(
            if split { width / 2 } else { width },
            1 + usize::from(split),
        )
    })
}

fn dense_response(template: &Value, plan: &[Vec<[usize; 2]>]) -> Value {
    dense_response_with_chords(template, plan, false)
}

fn dense_response_with_chords(template: &Value, plan: &[Vec<[usize; 2]>], chords: bool) -> Value {
    let mut wire = template.clone();
    let bar_count = plan[0].len();
    wire["score"]["bars"] = (1..=bar_count)
        .map(|number| {
            json!({
                "number":number.to_string(), "beats":4, "beat_type":4, "length":[4,1],
                "pickup":false, "repeat_start":false, "repeat_end":null,
            })
        })
        .collect();
    let mut parts = Vec::new();
    let mut additional_parts = Vec::new();
    let mut additional_dynamics = Vec::new();
    let fraction = |units: usize| {
        let r = librecompose_project_core::Rational::new(units as i64, 32).unwrap();
        [r.numerator(), r.denominator() as i64]
    };
    let bases = [
        "hundredTwentyEighth",
        "sixtyFourth",
        "thirtySecond",
        "sixteenth",
        "eighth",
        "quarter",
        "half",
        "whole",
    ];
    let stop = json!({"string":1,"fret":3});
    let written = json!({"step":"G","alteration":0,"octave":5});
    for (part_index, bars) in plan.iter().enumerate() {
        assert_eq!(bars.len(), bar_count);
        let paired = bars[0][1] > 0;
        let mut part = template["score"]["parts"][0].clone();
        let mut lanes = [Vec::new(), Vec::new()];
        let mut bars_proof = Vec::new();
        let mut dynamics = Vec::new();
        for (bar, counts) in bars.iter().enumerate() {
            let mut proof = Vec::new();
            let mut marks = Vec::new();
            for (voice, &count) in counts.iter().enumerate().take(if paired { 2 } else { 1 }) {
                let mut onset = 0;
                let mut beats = Vec::new();
                for (event, width) in dense_sizes(count).enumerate() {
                    let value =
                        json!({"base":bases[width.ilog2() as usize],"dots":0,"tuplet":null});
                    let notes = if voice == 0 && (event == 0 || chords) {
                        let location = json!({"part":part_index+1,"staff":1,"voice":voice+1,"measure":bar+1,"element":event+1});
                        let mut notes = Vec::new();
                        notes.push(json!({"written":written,"stop":stop,"sound":null,"tie_start":false,"tie_stop":false,
                            "location":location}));
                        if chords && event == 0 {
                            assert_eq!(width, 32);
                            let (low, candidate) = dense_chord_member(&location);
                            beats.push(json!({"value":value,"members":[{"stop":stop,"written":written},low]}));
                            notes.push(candidate);
                        } else {
                            beats.push(json!({"value":value,"stop":stop,"written":written}));
                        }
                        Value::Array(notes)
                    } else {
                        beats.push(json!({"value":value,"rest":true}));
                        json!([])
                    };
                    lanes[voice].push(
                        json!({"bar":bar,"onset":fraction(onset),"length":fraction(width),
                        "value":value,"notes":notes,"grace":null}),
                    );
                    marks.push((onset, voice));
                    onset += width;
                }
                assert_eq!(onset, 128);
                proof.push(beats);
            }
            marks.sort_unstable();
            dynamics.extend(marks.into_iter().map(|(onset, voice)| {
                json!([bar, fraction(onset), paired.then_some(voice + 1), "Mf"])
            }));
            bars_proof.push(json!({"meter":[4,4],"key":0,"lanes":proof}));
        }
        let staff = &mut part["staves"][0];
        staff["keys"] = (0..bar_count).map(|bar| json!([bar, 0])).collect();
        let [first, second] = lanes;
        staff["voices"] = if paired {
            json!({"1":first,"2":second})
        } else {
            json!({"1":first})
        };
        let count = json!(["Mf", dynamics.len()]);
        staff["dynamics"] = Value::Array(dynamics);
        parts.push(part);
        if part_index == 0 {
            mixed_proof(&mut wire)["bars"] = Value::Array(bars_proof);
            wire["gp_qualification"]["dynamics"] = count;
        } else {
            additional_parts.push(json!({"program":25,"bars":bars_proof}));
            additional_dynamics.push(count);
        }
    }
    wire["score"]["parts"] = Value::Array(parts);
    wire["gp_qualification"]["additional_dynamics"] = Value::Array(additional_dynamics);
    mixed_proof(&mut wire)["additional_parts"] = Value::Array(additional_parts);
    wire
}

#[test]
fn mixed_proof_checks_independent_staff_and_score_budgets() {
    let (template, expected) = mixed_response("mixed.gp", MIXED, [1, 2], fixture_gp_response);
    let mut plan = vec![vec![[128, 0]; 129], vec![[1, 1]; 129]];
    plan[0][127] = [127, 0];
    plan[0][128] = [1, 0];
    let within = dense_response(&template, &plan);
    assert_eq!(within["gp_qualification"]["dynamics"][1], 16_384);
    assert_eq!(within["gp_qualification"]["additional_dynamics"][0][1], 258);
    assert!(editable(&within, &expected));
    plan[0][127] = [128, 0];
    let over = dense_response(&template, &plan);
    assert_eq!(over["gp_qualification"]["dynamics"][1], 16_385);
    assert_eq!(
        mixed_refusal(&over, &expected, "per-staff dynamics"),
        Some(Location {
            part: 1,
            staff: 1,
            ..Location::default()
        })
    );

    let mut plan = vec![vec![[64, 0]; 128]; 4];
    plan[3].fill([32, 32]);
    let within = dense_response(&template, &plan);
    assert_eq!(within["gp_qualification"]["dynamics"][1], 8_192);
    assert_eq!(
        within["gp_qualification"]["additional_dynamics"],
        json!([["Mf", 8192], ["Mf", 8192], ["Mf", 8192]])
    );
    assert!(editable(&within, &expected));
    plan[3][127] = [32, 33];
    let over = dense_response(&template, &plan);
    assert_eq!(over["gp_qualification"]["additional_dynamics"][2][1], 8_193);
    assert_eq!(
        mixed_refusal(&over, &expected, "aggregate written events"),
        None
    );
}

#[test]
fn a_legacy_proof_with_one_lane_is_an_invalid_reply_before_semantic_checks() {
    let (envelope, expected) = rested_response();
    let mut aliased = envelope.clone();
    let proof = mixed_proof(&mut aliased);
    assert!(proof.get("additional_parts").is_none());
    *proof = json!([
        proof["version"],
        proof["content_id"],
        proof["program"],
        proof["bars"]
    ]);
    assert!(
        decode_upload(
            &aliased.to_string().into_bytes(),
            &expected,
            Some(fixture::WITH_REST)
        )
        .unwrap()
        .report
        .editable
    );
    for competing_claim in [false, true] {
        let mut malformed = envelope.clone();
        mixed_proof(&mut malformed)["bars"][1]["lanes"]
            .as_array_mut()
            .unwrap()
            .pop();
        if competing_claim {
            malformed["report"]["capabilities"]
                .as_array_mut()
                .unwrap()
                .push(json!("gpWrittenBends"));
        }
        let encoded = serde_json::to_vec(&malformed).unwrap();
        assert_eq!(
            decode_upload(&encoded, &expected, Some(fixture::WITH_REST))
                .unwrap_err()
                .reason,
            "importResponse"
        );
    }
}

#[test]
fn a_structurally_valid_two_lane_proof_cannot_omit_a_sibling() {
    // Reverse the checked source's master order along with each master bar's
    // occurrence order, so the first part now has two voices.
    let gpif = fixture::gpif(MIXED)
        .replace("<Tracks>5 2</Tracks>", "<Tracks>2 5</Tracks>")
        .replace("<Bars>0 1</Bars>", "<Bars>1 0</Bars>")
        .replace("<Bars>2 3</Bars>", "<Bars>3 2</Bars>");
    let actual = fixture::archive(&gpif);
    let (mut wire, expected) =
        mixed_response("pair-then-solo.gp", &actual, [2, 1], fixture_gp_response);
    mixed_proof(&mut wire)
        .as_object_mut()
        .unwrap()
        .remove("additional_parts")
        .unwrap();
    let prepared = decode_upload(
        &serde_json::to_vec(&wire).unwrap(),
        &expected,
        Some(&actual),
    )
    .unwrap();
    assert!(
        !prepared.report.editable && prepared.project.is_none() && prepared.associations.is_empty()
    );
    assert_eq!(prepared.report.fatal, 1);
    assert_eq!(
        prepared.report.diagnostics.last().unwrap().code,
        "gpPairProof"
    );
}

#[test]
fn mixed_proof_locates_key_mismatches_on_the_affected_staff_and_measure() {
    let (mut original, expected) = mixed_response("mixed.gp", MIXED, [1, 2], fixture_gp_response);
    original["score"]["parts"][0]["staves"][0]["keys"][1][1] = json!(1);
    original["score"]["parts"][1]["staves"][0]["keys"][1][1] = json!(1);
    mixed_proof(&mut original)["bars"][1]["key"] = json!(1);
    mixed_proof(&mut original)["additional_parts"][0]["bars"][1]["key"] = json!(1);
    assert!(editable(&original, &expected));

    for (label, part) in [
        ("projected key", 1),
        ("projected key", 2),
        ("proof key", 2),
        ("missing key", 2),
        ("extra key", 2),
        ("coordinated disagreement", 2),
    ] {
        let mut changed = original.clone();
        let keys = &mut changed["score"]["parts"][part - 1]["staves"][0]["keys"];
        let measure = match label {
            "projected key" => {
                keys[1][1] = json!(2);
                2
            }
            "proof key" => {
                mixed_proof(&mut changed)["additional_parts"][0]["bars"][1]["key"] = json!(2);
                2
            }
            "coordinated disagreement" => {
                keys[1][1] = json!(2);
                mixed_proof(&mut changed)["additional_parts"][0]["bars"][1]["key"] = json!(2);
                2
            }
            "missing key" => {
                keys.as_array_mut().unwrap().pop();
                2
            }
            "extra key" => {
                keys.as_array_mut().unwrap().push(json!([2, 0]));
                3
            }
            _ => unreachable!(),
        };
        assert_eq!(
            mixed_refusal(&changed, &expected, label),
            Some(Location {
                part: part as u16,
                staff: 1,
                measure,
                ..Location::default()
            }),
            "{label}"
        );
    }
}

const CHORDS: &[u8] = include_bytes!("../../../../../tests/fixtures/import/ensemble/chords.gp");

fn chord_response() -> (Value, Source) {
    let upload = SourceUpload {
        name: "chords.gp".into(),
        bytes: CHORDS.to_vec(),
    };
    let expected = Source::new(SourceFormat::MusicXml, &upload.name, CHORDS);
    let response = fixture_gp_response(&upload);
    let result = decode_upload(&response, &expected, Some(CHORDS)).unwrap();
    assert!(result.report.editable);
    assert_eq!(result.associations.len(), 46);
    (serde_json::from_slice(&response).unwrap(), expected)
}

const CHORD_PROOF_PATH: &str =
    "/gp_qualification/paired_voices/additional_parts/0/bars/0/lanes/1/2";
const CHORD_EVENT_PATH: &str = "/score/parts/1/staves/0/voices/2/2";

#[test]
fn the_new_chord_wire_is_strict_at_each_object_boundary() {
    let (original, expected) = chord_response();
    let chord = original.pointer(CHORD_PROOF_PATH).unwrap();
    let member = &chord["members"][1];
    let reject = |untrusted: &[u8], label: &str| {
        assert_eq!(
            decode_upload(untrusted, &expected, Some(CHORDS))
                .unwrap_err()
                .reason,
            "importResponse",
            "{label}"
        );
    };
    for (field, invalid) in [
        ("", json!([chord["value"], chord["members"]])),
        ("", Value::Null),
        ("/rest", json!(true)),
        ("/members", json!([])),
        ("/members", json!([member])),
        ("/members", json!([member, member, member])),
        ("/members", member.clone()),
        ("/members", Value::Null),
        ("/value", json!(["quarter", 0, null])),
        ("/value", json!({"base":"quarter","dots":0})),
        ("/value", Value::Null),
        ("/value/extra", json!(true)),
        ("/value/tuplet", json!({"actual":3,"normal":2})),
        ("/members/1", json!([member["stop"], member["written"]])),
        ("/members/1", Value::Null),
        ("/members/1/tie", json!(false)),
        ("/members/1/stop", json!([3, 0])),
        ("/members/1/stop", Value::Null),
        ("/members/1/stop/extra", json!(true)),
        ("/members/1/written", json!(["G", 0, 4])),
        ("/members/1/written", Value::Null),
        ("/members/1/written/extra", json!(true)),
    ] {
        let mut case = original.clone();
        let pointer = format!("{CHORD_PROOF_PATH}{field}");
        if let Some(target) = case.pointer_mut(&pointer) {
            *target = invalid;
        } else {
            let (parent, key) = pointer.rsplit_once('/').unwrap();
            case.pointer_mut(parent).unwrap()[key] = invalid;
        }
        reject(&serde_json::to_vec(&case).unwrap(), field);
    }

    let encoded = original.to_string();
    let chord_object = chord.to_string();
    for field in ["members", "base", "stop", "string", "step"] {
        let key = format!("\"{field}\":");
        let (before, after) = chord_object.split_once(&key).unwrap();
        let value: Value = match field {
            "members" => chord["members"].clone(),
            "base" => chord["value"]["base"].clone(),
            "stop" => chord["members"][0]["stop"].clone(),
            "string" => chord["members"][0]["stop"]["string"].clone(),
            "step" => chord["members"][0]["written"]["step"].clone(),
            _ => unreachable!(),
        };
        let duplicate = format!("{before}{key}{value},{key}{after}");
        reject(
            encoded.replacen(&chord_object, &duplicate, 1).as_bytes(),
            field,
        );
    }
}

#[test]
fn the_chord_proof_and_actual_score_must_independently_agree_on_both_members() {
    let (original, expected) = chord_response();
    let source_location = Some(Location {
        part: 2,
        staff: 1,
        voice: 2,
        measure: 1,
        element: 3,
    });
    let check = |case: &Value, label: &str| {
        let result =
            decode_upload(&serde_json::to_vec(case).unwrap(), &expected, Some(CHORDS)).unwrap();
        assert!(
            !result.report.editable && result.project.is_none() && result.associations.is_empty(),
            "{label}"
        );
        let failure = result.report.diagnostics.last().unwrap();
        assert_eq!(
            (failure.code.as_str(), failure.location),
            ("gpPairProof", source_location),
            "{label}"
        );
    };
    for (path, changed) in [
        (format!("{CHORD_PROOF_PATH}/members/1/stop/fret"), json!(1)),
        (
            format!("{CHORD_PROOF_PATH}/members/1/written/step"),
            json!("D"),
        ),
        (format!("{CHORD_PROOF_PATH}/value/base"), json!("half")),
        (format!("{CHORD_PROOF_PATH}/value/dots"), json!(1)),
        (
            format!("{CHORD_EVENT_PATH}/notes/1/location/element"),
            json!(4),
        ),
        (
            format!("{CHORD_EVENT_PATH}/notes/1/location/part"),
            json!(1),
        ),
        (
            format!("{CHORD_EVENT_PATH}/notes/1/location/voice"),
            json!(1),
        ),
        (
            format!("{CHORD_EVENT_PATH}/notes/1/location/measure"),
            json!(2),
        ),
        (
            format!("{CHORD_EVENT_PATH}/notes/1/written/alteration"),
            json!(1),
        ),
        (format!("{CHORD_EVENT_PATH}/notes/1/stop/fret"), json!(1)),
        (format!("{CHORD_EVENT_PATH}/notes/1/sound"), json!(55)),
        (format!("{CHORD_EVENT_PATH}/notes/1/tie_start"), json!(true)),
        (format!("{CHORD_EVENT_PATH}/value/dots"), json!(1)),
        (format!("{CHORD_EVENT_PATH}/length"), json!([3, 2])),
    ] {
        let mut case = original.clone();
        *case.pointer_mut(&path).unwrap() = changed;
        check(&case, &path);
    }
    for duplicate in [false, true] {
        let mut case = original.clone();
        let notes = case.pointer_mut(CHORD_EVENT_PATH).unwrap()["notes"]
            .as_array_mut()
            .unwrap();
        if duplicate {
            notes[1] = notes[0].clone();
        } else {
            notes.pop();
        }
        check(
            &case,
            if duplicate {
                "duplicate candidate member"
            } else {
                "missing candidate member"
            },
        );
    }
    let mut extra = original.clone();
    let notes = extra.pointer_mut(CHORD_EVENT_PATH).unwrap()["notes"]
        .as_array_mut()
        .unwrap();
    notes.push(notes[0].clone());
    check(&extra, "extra candidate member");

    let chord = original.pointer(CHORD_PROOF_PATH).unwrap();
    let mut singleton_proof = original.clone();
    *singleton_proof.pointer_mut(CHORD_PROOF_PATH).unwrap() = json!({
        "value": chord["value"], "stop": chord["members"][0]["stop"], "written": chord["members"][0]["written"]
    });
    check(&singleton_proof, "single member claim against a chord");

    let mut permuted = original.clone();
    permuted.pointer_mut(CHORD_PROOF_PATH).unwrap()["members"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let result = decode_upload(
        &serde_json::to_vec(&permuted).unwrap(),
        &expected,
        Some(CHORDS),
    )
    .unwrap();
    assert!(result.report.editable);
    assert_eq!(result.associations.len(), 46);
}

fn dense_chord_member(location: &Value) -> (Value, Value) {
    let stop = json!({"string":3,"fret":0});
    let written = json!({"step":"G","alteration":0,"octave":4});
    (
        json!({"stop":stop,"written":written}),
        json!({"stop":stop,"written":written,"sound":null,"tie_start":false,"tie_stop":false,"location":location}),
    )
}

#[test]
fn the_host_counts_exact_and_excess_combined_chord_budgets_below_the_written_cap() {
    let (template, expected) = mixed_response("mixed.gp", MIXED, [1, 2], fixture_gp_response);
    let mut plan = vec![vec![[4, 0]; 1024]; 7];
    plan[6].fill([4, 1]);
    let mut wire = dense_response_with_chords(&template, &plan, true);
    let encoded = serde_json::to_vec(&wire).unwrap();
    assert!(encoded.len() < CANDIDATE_LIMIT);
    let result = decode_upload(&encoded, &expected, Some(MIXED)).unwrap();
    assert!(result.report.editable, "{:?}", result.report.diagnostics);
    assert_eq!(result.associations.len(), 35_840);
    let project = result.project.unwrap();
    let staves = project
        .score()
        .unwrap()
        .parts()
        .iter()
        .map(|part| &part.staves()[0]);
    assert!(staves.clone().all(|staff| staff.dynamics().len() <= 5120));
    let events = staves
        .flat_map(|staff| staff.voices())
        .map(|voice| voice.events().len())
        .sum::<usize>();
    assert_eq!(events, 29_696);
    assert_eq!(events + result.associations.len(), 65_536);

    let event = &mut wire["score"]["parts"][6]["staves"][0]["voices"]["1"][4095];
    let (member, candidate) = dense_chord_member(&event["notes"][0]["location"]);
    event["notes"].as_array_mut().unwrap().push(candidate);
    let proof = &mut mixed_proof(&mut wire)["additional_parts"][5]["bars"][1023]["lanes"][0][3];
    *proof = json!({"value":proof["value"],"members":[{"stop":proof["stop"],"written":proof["written"]},member]});
    assert_eq!(
        mixed_refusal(&wire, &expected, "first excess combined occurrence"),
        None
    );
}

#[test]
fn a_consistent_forged_chord_cannot_expand_the_single_guitar_pair() {
    let (mut wire, expected) = rested_response();
    let event = &mut wire["score"]["parts"][0]["staves"][0]["voices"]["2"][2];
    let (member, candidate) = dense_chord_member(&event["notes"][0]["location"]);
    event["notes"].as_array_mut().unwrap().push(candidate);
    let proof = &mut mixed_proof(&mut wire)["bars"][0]["lanes"][1][2];
    *proof = json!({"value":proof["value"],"members":[{"stop":proof["stop"],"written":proof["written"]},member]});
    let result = decode_upload(
        &serde_json::to_vec(&wire).unwrap(),
        &expected,
        Some(fixture::WITH_REST),
    )
    .unwrap();
    assert!(!result.report.editable && result.project.is_none() && result.associations.is_empty());
    let failure = result.report.diagnostics.last().unwrap();
    assert_eq!(failure.code, "gpPairProof");
    assert_eq!(
        failure.location,
        Some(Location {
            part: 1,
            staff: 1,
            voice: 2,
            measure: 1,
            element: 3
        })
    );
}
