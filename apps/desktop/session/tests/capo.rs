use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn call(host: &mut Host, request: Json) -> Json {
    let response: Json = serde_json::from_str(&host.answer(&request.to_string())).unwrap();
    assert!(response.get("ok").is_some(), "{response}");
    response["ok"].clone()
}

fn page_request() -> Json {
    json!({"first":1,"count":1,"step":{"base":"quarter","dots":0},"voice":1})
}

fn open(host: &mut Host, score: &str) -> Json {
    call(
        host,
        json!({"call":"open","score":score,"page":page_request()}),
    )
}

fn edit(host: &mut Host, page: &Json, operation: u128, edits: &[Json]) -> Json {
    submit(host, page, operation, json!({"do":"edit","edits":edits}))
}

fn submit(host: &mut Host, page: &Json, operation: u128, action: Json) -> Json {
    let mut request = page_request();
    request["staff"] = page["staff"].clone();
    request["voice"] = page["voice"].clone();
    call(
        host,
        json!({
            "call":"submit","page":request,
            "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
                "operation":format!("{operation:032x}"),"action":action}
        }),
    )
}

fn capo(page: &Json, fret: u8, preserve: &str, choices: Json) -> Json {
    json!({"do":"setCapo","part":page["score"]["parts"][0]["part"],"capo":fret,
        "preserve":preserve,"choices":choices})
}

fn instrument(page: &Json) -> &Json {
    &page["score"]["parts"][0]["instrument"]
}

fn note(page: &Json) -> &Json {
    &page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"][0]
}

fn accepted(result: &Json) -> &Json {
    assert_eq!(result["reply"]["result"], "done", "{result}");
    &result["page"]
}

#[test]
fn capo_preserves_pitch_and_uses_the_old_clamp_when_offering_strings() {
    let mut host = Host::default();
    let page = open(&mut host, "guitar");
    let insert = json!({"do":"insertFret","at":{"staff":page["staff"],"voice":1,
        "measure":page["score"]["measures"][0]["measure"],"onset":"0"},
        "value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":0}});
    let written = edit(&mut host, &page, 1, &[insert]);
    let page = accepted(&written);
    let original = instrument(page).clone();
    let clamp_two = edit(&mut host, page, 2, &[capo(page, 2, "frets", json!([]))]);
    let page = accepted(&clamp_two);
    assert_eq!(note(page)["midi"], 66);
    assert_eq!(note(page)["stop"], json!({"string":1,"fret":0}));
    assert_eq!(instrument(page)["strings"], original["strings"]);
    assert_eq!(instrument(page)["highestFret"], 22);
    let offered = edit(&mut host, page, 3, &[capo(page, 4, "pitches", json!([]))]);
    assert_eq!(offered["reply"]["refusal"]["reason"], "retuneChoices");
    assert_eq!(offered["page"], *page);
    let id = note(page)["note"].clone();
    let clamp_four = edit(
        &mut host,
        page,
        3,
        &[capo(page, 4, "pitches", json!([{"note":id,"string":2}]))],
    );
    let page = accepted(&clamp_four);
    assert_eq!(note(page)["note"], id);
    assert_eq!(note(page)["midi"], 66);
    assert_eq!(note(page)["stop"], json!({"string":2,"fret":3}));
    let removed = edit(&mut host, page, 4, &[capo(page, 0, "pitches", json!([]))]);
    let page = accepted(&removed);
    assert_eq!(note(page)["stop"], json!({"string":2,"fret":7}));
    assert_eq!(instrument(page), &original);
}

fn ladder(page: &Json) -> &[Json] {
    page["score"]["parts"][0]["staves"][0]["bars"][0]["ladder"]
        .as_array()
        .unwrap()
}

fn pitch(step: &str, alteration: i8, octave: i8) -> Json {
    json!({"step":step,"alteration":alteration,"octave":octave})
}

#[test]
fn a_full_neck_clamp_raises_only_the_low_end_and_is_a_single_edit() {
    let mut host = Host::default();
    let page = open(&mut host, "guitar");
    let orig_low = &ladder(&page)[0]["pitch"];
    let orig_high = &ladder(&page).last().unwrap()["pitch"];
    assert_eq!(*orig_low, pitch("E", 0, 3));
    assert_eq!(*orig_high, pitch("D", 0, 7));

    let refused = edit(&mut host, &page, 1, &[capo(&page, 23, "frets", json!([]))]);
    assert_eq!(refused["reply"]["refusal"]["reason"], "invalidCapo");
    assert_eq!(refused["page"], page);
    let clamp = edit(&mut host, &page, 1, &[capo(&page, 22, "frets", json!([]))]);
    let page = accepted(&clamp);
    assert_eq!(ladder(page)[0]["pitch"], pitch("D", 0, 5));
    assert_eq!(ladder(page).last().unwrap()["pitch"], *orig_high);
    assert_eq!(instrument(page)["capo"], 22);
    assert_eq!(instrument(page)["highestFret"], 22);
}

#[test]
fn an_offered_capo_stop_can_still_conflict_with_another_voice_at_commit() {
    let mut host = Host::default();
    let page = open(&mut host, "guitar");
    let insert = |page: &Json, string: u8, fret: u8| {
        json!({
            "do":"insertFret","at":{"staff":page["staff"],"voice":page["voice"],
                "measure":page["score"]["measures"][0]["measure"],"onset":"0"},
            "value":{"base":"quarter","dots":0},"stop":{"string":string,"fret":fret}
        })
    };
    let entered = edit(&mut host, &page, 1, &[insert(&page, 1, 0)]);
    let page = accepted(&entered);
    let id = note(page)["note"].clone();
    let added = submit(
        &mut host,
        page,
        2,
        json!({"do":"addVoice","staff":page["staff"],"voice":4}),
    );
    let page = accepted(&added);
    assert_eq!(page["voice"], 4);
    let entered = edit(&mut host, page, 3, &[insert(page, 2, 5)]);
    let page = accepted(&entered);
    let offer = edit(&mut host, page, 4, &[capo(page, 2, "pitches", json!([]))]);
    assert_eq!(offer["reply"]["refusal"]["reason"], "retuneChoices");
    let stops = offer["reply"]["refusal"]["retuneChoices"][0]["stops"]
        .as_array()
        .unwrap();
    assert!(stops.contains(&json!({"string":2,"fret":3})));
    let conflict = edit(
        &mut host,
        page,
        4,
        &[capo(page, 2, "pitches", json!([{"note":id,"string":2}]))],
    );
    assert_eq!(
        conflict["reply"]["refusal"]["reason"],
        "retuneStringConflict"
    );
    assert_eq!(conflict["page"], *page);
    let playable = edit(
        &mut host,
        page,
        4,
        &[capo(page, 2, "pitches", json!([{"note":id,"string":3}]))],
    );
    let page = accepted(&playable);
    assert_eq!(note(page)["note"], id);
    assert_eq!(note(page)["stop"], json!({"string":3,"fret":7}));
    assert_eq!(note(page)["midi"], 64);
}

#[test]
fn a_mixed_capo_edit_preserves_both_clipboards_and_the_written_technique() {
    let mut host = Host::default();
    let mut request = page_request();
    request["count"] = json!(3);
    let page = call(
        &mut host,
        json!({"call":"open","score":"guitarDuo","page":request}),
    );
    request["staff"] = page["staff"].clone();
    let send = |host: &mut Host, page: &Json, operation: u128, action: Json| {
        call(
            host,
            json!({"call":"submit","page":request,"intent":{
                "session":page["score"]["session"],"expected":page["score"]["revision"],
                "operation":format!("{operation:032x}"),"action":action
            }}),
        )
    };
    let id = note(&page)["note"].clone();
    let technique = edit(
        &mut host,
        &page,
        1,
        &[json!({"do":"setLetRing","note":id,"enabled":true})],
    );
    let page = accepted(&technique);
    let bar = json!({"measure":page["score"]["measures"][0]["measure"],"number":1});
    let copied = submit(
        &mut host,
        page,
        2,
        json!({"do":"bars","command":"copy","from":bar,"to":bar}),
    );
    let page = accepted(&copied);
    let cell = &page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"][0];
    let point = json!({"bar":bar,"onset":"0","event":cell["event"]});
    let beat_copy = json!({"do":"beats","passage":{"command":"copy","previous":null,"range":{
        "part":page["score"]["parts"][0]["part"],"staff":page["staff"],"voice":1,
        "from":point,"to":point
    }}});
    let captured = submit(&mut host, page, 3, beat_copy.clone());
    accepted(&captured);
    assert!(captured["beatClipboard"]["token"].is_string());
    let refused = edit(
        &mut host,
        page,
        4,
        &[
            json!({"do":"setLetRing","note":id,"enabled":false}),
            capo(page, 2, "frets", json!([])),
        ],
    );
    assert_eq!(refused["reply"]["refusal"]["reason"], "mixedRetuneEdits");
    assert_eq!(refused["page"], *page);
    let replayed = submit(&mut host, page, 3, beat_copy);
    assert_eq!(replayed, captured);
    let changed = send(
        &mut host,
        page,
        4,
        json!({"do":"edit","edits":[capo(page, 2, "frets", json!([]))]}),
    );
    let changed = accepted(&changed);
    assert_eq!(changed["clipboard"], page["clipboard"]);
    assert_eq!(note(changed)["letRing"], true);
    let bar2 = json!({"measure":changed["score"]["measures"][1]["measure"],"number":2});
    let bar3 = json!({"measure":changed["score"]["measures"][2]["measure"],"number":3});
    assert!(bar2["measure"].is_string() && bar3["measure"].is_string());
    let bars = json!({"do":"bars","command":"paste","from":bar2,"to":bar2,
        "clipboard":page["clipboard"]["token"]});
    let beats = json!({"do":"beats","passage":{"command":"paste",
        "clipboard":captured["beatClipboard"]["token"],"replace":false,
        "at":{"part":changed["score"]["parts"][0]["part"],"staff":changed["staff"],
            "voice":1,"bar":bar3,"onset":"0"}
    }});
    for (operation, action, reason) in [
        (5, bars.clone(), "clipboardTuningChanged"),
        (6, beats.clone(), "beatInstrumentMismatch"),
    ] {
        let refused = send(&mut host, changed, operation, action);
        assert_eq!(refused["reply"]["result"], "refused");
        assert_eq!(refused["reply"]["refusal"]["reason"], reason);
        assert_eq!(refused["page"], *changed);
    }
    let undone = send(&mut host, changed, 7, json!({"do":"undo"}));
    let undone = accepted(&undone);
    assert_eq!(instrument(undone)["capo"], 0);
    assert_eq!(undone["clipboard"], page["clipboard"]);
    let after_bar = send(&mut host, undone, 8, bars);
    let after_beat = send(&mut host, accepted(&after_bar), 9, beats);
    let final_page = accepted(&after_beat);
    assert_eq!(after_beat["beatClipboard"], captured["beatClipboard"]);
    assert_eq!(final_page["clipboard"], page["clipboard"]);
    let mut ids = std::collections::HashSet::from([id.as_str().unwrap()]);
    for bar in [1, 2] {
        let cell =
            &final_page["score"]["parts"][0]["staves"][0]["bars"][bar]["voices"][0]["cells"][0];
        let notes = cell["notes"].as_array().unwrap();
        assert_eq!(notes.len(), 1);
        let pasted = &notes[0];
        assert_eq!(cell["onset"], "0");
        assert_eq!(pasted["stop"], json!({"string":1,"fret":0}));
        assert_eq!(pasted["midi"], 64);
        assert_eq!(pasted["letRing"], true);
        assert!(
            ids.insert(pasted["note"].as_str().unwrap()),
            "duplicate note at bar {}",
            bar + 1
        );
    }
}

#[cfg(unix)]
mod legacy {
    use super::*;
    use librecompose_project_core::{
        Alteration, Capo, Event, EventId, Fingering, Fret, FrettedInstrument, InstrumentAssignment,
        LocalOffset, Measure, MeasureId, MeasurePosition, Note, NoteId, NoteValue, OperationId,
        Part, PartId, Project, ProjectId, Rational, Score, SpelledPitch, Staff, StaffId, Step,
        StringNumber, TimeSignature, Timeline, Transposition, Tuning, Voice, VoiceNumber,
        WrittenValue,
    };
    use librecompose_project_io::{SaveStart, Writer};
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn seed(slot: u8, capo: u8, anomalous_open: bool, overlong_stop: bool) -> Self {
            let path = std::env::temp_dir()
                .join(format!("tooloud-capo-legacy-{}-{slot}", std::process::id()));
            let dir = fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(path.join("1"));
            dir.unwrap();
            let library = Self(path);
            let measure = MeasureId::new(1).unwrap();
            let mut tuning = Tuning::standard_guitar();
            if anomalous_open {
                let mut opens = tuning.open_strings().to_vec();
                opens[0] = SpelledPitch::new(Step::F, Alteration::DoubleSharp, 6).unwrap();
                tuning = Tuning::new(opens).unwrap();
            }
            let guitar = FrettedInstrument::electric_guitar(
                tuning,
                Fret::new(22),
                Capo::at_fret(capo),
                Transposition::OCTAVE_DOWN,
            )
            .unwrap();
            let events = overlong_stop.then(|| {
                let pitch = SpelledPitch::new(Step::E, Alteration::Natural, 6).unwrap();
                let stop = Fingering::new(StringNumber::new(1).unwrap(), Fret::new(22));
                let note = Note::fretted(NoteId::new(1).unwrap(), pitch, stop);
                let onset = LocalOffset::new(Rational::new(0, 1).unwrap()).unwrap();
                Event::new(
                    EventId::new(1).unwrap(),
                    MeasurePosition::new(measure, onset),
                    WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
                    note,
                )
                .unwrap()
            });
            let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
            let staff = Staff::new(StaffId::new(1).unwrap(), [voice]).unwrap();
            let part = Part::new(
                PartId::new(1).unwrap(),
                InstrumentAssignment::Fretted(guitar),
                [staff],
            )
            .unwrap();
            let project = Project::new(
                ProjectId::new(1).unwrap(),
                Timeline::new([Measure::with_time_signature(
                    measure,
                    TimeSignature::COMMON_TIME,
                )])
                .unwrap(),
                Some(Score::new([part]).unwrap()),
            )
            .unwrap();
            let mut writer = Writer::create(library.0.join("1"), project, &[]).unwrap();
            let request = writer.save_request(OperationId::new(1).unwrap()).unwrap();
            let SaveStart::Captured(ticket) = writer.begin_save(&request).unwrap() else {
                panic!("initial score save");
            };
            writer.finish_save_and_close(&ticket).unwrap();
            library
        }

        fn open(&self) -> (Host, Json) {
            let mut host = Host::preview("87654321-89ab-4def-8123-456789abdb00".into())
                .unwrap()
                .with_preview_library(self.0.clone());
            let scratch = open(&mut host, "guitar");
            let result = call(
                &mut host,
                json!({
                    "call":"project","action":"open","id":"1","session":scratch["score"]["session"],
                    "revision":scratch["score"]["revision"]
                }),
            );
            assert_eq!(result["kind"], "opened");
            (host, result["page"].clone())
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn tune(page: &Json, change: Option<(usize, Json)>) -> Json {
        let mut tuning: Vec<_> = instrument(page)["strings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|string| string["open"].clone())
            .collect();
        if let Some((index, pitch)) = change {
            tuning[index] = pitch;
        }
        json!({"do":"retuneElectric","part":page["score"]["parts"][0]["part"],
            "tuning":tuning,"preserve":"frets","choices":[]})
    }

    #[test]
    fn unchanged_capoed_legacy_tuning_keeps_the_neck_and_zero_capo_can_upgrade() {
        for clamp in [0, 2] {
            let library = Library::seed(clamp, clamp, false, false);
            let (mut host, page) = library.open();
            let result = edit(&mut host, &page, 2, &[tune(&page, None)]);
            let updated = accepted(&result);
            assert_eq!(instrument(updated)["capo"], clamp);
            if clamp == 0 {
                assert_eq!(instrument(updated)["highestFret"], 24);
                assert_ne!(updated["score"]["revision"], page["score"]["revision"]);
            } else {
                assert_eq!(instrument(updated)["highestFret"], 22);
                assert_eq!(updated, &page);
            }
        }
    }

    #[test]
    fn changed_tuning_under_a_capo_repairs_a_legacy_relative_stop() {
        let library = Library::seed(3, 2, false, true);
        let (mut host, page) = library.open();
        let rejected = edit(&mut host, &page, 2, &[capo(&page, 3, "frets", json!([]))]);
        assert_eq!(rejected["reply"]["result"], "refused");
        assert_eq!(rejected["page"], page);
        let result = edit(
            &mut host,
            &page,
            2,
            &[tune(&page, Some((5, pitch("D", 0, 2))))],
        );
        let updated = accepted(&result);
        assert_eq!(instrument(updated)["capo"], 2);
        assert_eq!(instrument(updated)["highestFret"], 24);
        assert_eq!(note(updated)["note"], note(&page)["note"]);
        assert_eq!(note(updated)["stop"], json!({"string":1,"fret":22}));
        assert_eq!(note(updated)["midi"], 88);
    }

    #[test]
    fn an_unusual_saved_open_pitch_refuses_a_capo_but_can_be_repaired_by_tuning() {
        let library = Library::seed(4, 2, true, false);
        let (mut host, page) = library.open();
        let refused = edit(&mut host, &page, 2, &[capo(&page, 3, "frets", json!([]))]);
        assert_eq!(refused["reply"]["refusal"]["reason"], "invalidRetunePitch");
        assert_eq!(refused["page"], page);
        let repaired = edit(
            &mut host,
            &page,
            2,
            &[tune(&page, Some((0, pitch("E", 0, 4))))],
        );
        let repaired = accepted(&repaired);
        assert_eq!(instrument(repaired)["capo"], 2);
        assert_eq!(instrument(repaired)["highestFret"], 24);
        let clamped = edit(
            &mut host,
            repaired,
            3,
            &[capo(repaired, 24, "frets", json!([]))],
        );
        assert_eq!(instrument(accepted(&clamped))["capo"], 24);
    }
}
