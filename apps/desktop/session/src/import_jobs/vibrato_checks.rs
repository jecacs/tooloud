use std::{sync::atomic::AtomicBool, time::Duration};

use serde_json::{Value, json};

use super::*;
use crate::import::marked_gp_fixture;

#[test]
fn the_host_requires_the_workers_exact_written_vibrato_proof() {
    let source = SourceUpload {
        name: "mixed.gp".to_owned(),
        bytes: marked_gp_fixture(""),
    };
    let expected = Source::new(SourceFormat::MusicXml, &source.name, &source.bytes);
    let response = linux::parse(
        &worker_path(),
        &source,
        &AtomicBool::new(false),
        Duration::from_secs(10),
    )
    .unwrap();
    let received: Value = serde_json::from_slice(&response).unwrap();
    let read = |response: &Value| {
        decode_upload(
            &serde_json::to_vec(response).unwrap(),
            &expected,
            Some(&source.bytes),
        )
    };

    let valid = read(&received).unwrap();
    assert!(
        valid.report.editable && valid.project.is_some(),
        "{:?}",
        valid.report
    );

    type Alteration = (&'static str, fn(&mut Value));
    let proof_alterations: [Alteration; 16] = [
        ("other content", |proof| {
            proof["content_id"] = json!("sha256:0")
        }),
        ("other version", |proof| proof["version"] = json!("7.3")),
        ("other format", |proof| proof["format"] = json!("gp8")),
        ("other meter with the same length", |proof| {
            proof["bars"][0]["meter"] = json!([2, 2])
        }),
        ("missing written occurrence", |proof| {
            proof["bars"][0]["beats"].as_array_mut().unwrap().pop();
        }),
        ("too many written occurrences in the bar", |proof| {
            let beats = proof["bars"][0]["beats"].as_array_mut().unwrap();
            beats.resize(129, beats[0].clone());
        }),
        ("wrong note value", |proof| {
            proof["bars"][0]["beats"][0]["value"]["base"] = json!("half")
        }),
        ("wrong dot count", |proof| {
            proof["bars"][0]["beats"][0]["value"]["dots"] = json!(1)
        }),
        ("changed display duration", |proof| {
            proof["bars"][0]["beats"][0]["ticks"][1] = json!(959)
        }),
        ("changed playback start of the rest", |proof| {
            proof["bars"][0]["beats"][1]["ticks"][2] = json!(961)
        }),
        ("extra timing field", |proof| {
            proof["bars"][0]["beats"][0]["playbackTime"] = json!(0)
        }),
        ("other strength", |proof| {
            proof["bars"][0]["beats"][0]["vibrato"] = json!("slight")
        }),
        ("unknown strength", |proof| {
            proof["bars"][0]["beats"][0]["vibrato"] = json!("unknown")
        }),
        ("missing absence at rest", |proof| {
            proof["bars"][0]["beats"][1]
                .as_object_mut()
                .unwrap()
                .remove("vibrato");
        }),
        ("extra occurrence", |proof| {
            let beats = proof["bars"][0]["beats"].as_array_mut().unwrap();
            beats.push(beats[0].clone());
        }),
        ("duplicate tone", |proof| {
            let tones = proof["bars"][0]["beats"][0]["tones"]
                .as_array_mut()
                .unwrap();
            tones[1] = tones[0].clone();
        }),
    ];
    let score_alterations: [Alteration; 12] = [
        ("wrong string", |events| {
            events[2]["notes"][0]["stop"]["string"] = json!(2)
        }),
        ("lost note width", |events| {
            events[2]["notes"][0]
                .as_object_mut()
                .unwrap()
                .remove("vibrato");
        }),
        ("misplaced bar width", |events| {
            events[1]["tremolo_bar_vibrato"] = json!("wide")
        }),
        ("added width at unmarked sibling", |events| {
            let low = events[0]["notes"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|tone| tone["stop"]["string"] == 6)
                .unwrap();
            low["vibrato"] = json!("slight");
        }),
        ("changed pitch", |events| {
            events[2]["notes"][0]["written"]["octave"] = json!(6)
        }),
        ("misowned note", |events| {
            events[2]["notes"][0]["location"]["element"] = json!(1)
        }),
        ("tie role", |events| {
            events[2]["notes"][0]["tie_stop"] = json!(true)
        }),
        ("wrong onset", |events| events[2]["onset"] = json!([5, 2])),
        ("wrong duration", |events| {
            events[2]["length"] = json!([1, 2])
        }),
        ("wrong written spelling", |events| {
            events[2]["value"]["base"] = json!("eighth")
        }),
        ("missing written rest", |events| {
            events.as_array_mut().unwrap().remove(1);
        }),
        ("surplus event", |events| {
            let events = events.as_array_mut().unwrap();
            events.push(events[0].clone());
        }),
    ];

    let assert_refused = |copy: &Value, label| {
        assert_ne!(copy, &received, "{label}");
        let prepared = read(copy).unwrap();
        assert!(
            !prepared.report.editable && prepared.project.is_none(),
            "{label}"
        );
        assert!(prepared.associations.is_empty(), "{label}");
        assert_eq!(
            prepared.report.diagnostics.last().unwrap().code,
            "gpVibratoProof",
            "{label}"
        );
    };

    for (label, alter) in proof_alterations {
        let mut copy = received.clone();
        alter(&mut copy["gp_qualification"]["written_vibrato"]);
        assert_ne!(copy, received, "{label}");
        if matches!(
            label,
            "unknown strength" | "missing absence at rest" | "extra timing field"
        ) {
            assert_eq!(read(&copy).unwrap_err().reason, "importResponse", "{label}");
        } else {
            assert_refused(&copy, label);
        }
    }
    let rhythm_alterations: [Alteration; 6] = [
        ("extra member", |rhythm| rhythm["unexpected"] = json!(true)),
        ("explicit tuplet", |rhythm| rhythm["tuplet"] = Value::Null),
        ("missing base", |rhythm| {
            rhythm.as_object_mut().unwrap().remove("base");
        }),
        ("missing dots", |rhythm| {
            rhythm.as_object_mut().unwrap().remove("dots");
        }),
        ("object-wrapped base", |rhythm| {
            rhythm["base"] = json!({ "quarter":null })
        }),
        ("positional rhythm", |rhythm| {
            *rhythm = json!(["quarter", 0])
        }),
    ];
    for (label, alter) in rhythm_alterations {
        let mut copy = received.clone();
        alter(&mut copy["gp_qualification"]["written_vibrato"]["bars"][0]["beats"][0]["value"]);
        assert_ne!(copy, received, "{label}");
        let Err(error) = read(&copy) else {
            panic!("The Host accepted {label} in a written vibrato rhythm.");
        };
        assert_eq!(error.reason, "importResponse", "{label}");
    }
    assert_eq!(
        received["gp_qualification"]["written_vibrato"]["bars"][0]["beats"][0]["value"],
        json!({ "base":"quarter", "dots":0 })
    );
    for (label, alter) in score_alterations {
        let mut copy = received.clone();
        alter(&mut copy["score"]["parts"][0]["staves"][0]["voices"]["1"]);
        assert_refused(&copy, label);
    }

    let mut copy = received.clone();
    copy["score"]["bars"][0]["beats"] = json!(2);
    copy["score"]["bars"][0]["beat_type"] = json!(2);
    assert_refused(&copy, "changed score meter with the same duration");

    let mut copy = received.clone();
    copy["score"]["bars"][0]["length"] = json!([3, 1]);
    assert_refused(&copy, "changed score bar length");

    let mut copy = received.clone();
    let report = &mut copy["report"];
    report["diagnostics"].as_array_mut().unwrap().push(json!({
        "severity": "loss",
        "code": "gpMidiRouting",
        "message": "The editor leaves the source MIDI port, channel and per-string routing settings behind.",
        "location": { "part": 1, "staff": 0, "voice": 0, "measure": 0, "element": 0 },
    }));
    report["losses"] = json!(report["losses"].as_u64().unwrap() + 1);
    assert_refused(&copy, "unsupported playback disclosure");

    let mut copy = received.clone();
    copy["gp_qualification"]["written_vibrato"]["container"] = json!("bcfz");
    assert_eq!(read(&copy).unwrap_err().reason, "importResponse");

    let mut copy = received.clone();
    copy["gp_qualification"]
        .as_object_mut()
        .unwrap()
        .remove("written_vibrato");
    assert_refused(&copy, "missing proof");
    copy["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .retain(|claim| claim != "gpWrittenVibrato");
    assert_refused(&copy, "orphaned vibrato data");

    let mut copy = received.clone();
    copy["report"]["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!("gpWrittenVibrato"));
    assert_refused(&copy, "duplicate proof claim");
}
