use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn ok(host: &mut Host, call: Json) -> Json {
    let answer: Json = serde_json::from_str(&host.answer(&call.to_string())).unwrap();
    answer
        .get("ok")
        .unwrap_or_else(|| panic!("{answer}"))
        .clone()
}

fn window(first: usize, staff: &Json) -> Json {
    json!({"first":first,"count":4,"voice":1,"staff":staff,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host, score: &str) -> Json {
    ok(
        host,
        json!({"call":"open","score":score,"page":window(1, &Json::Null)}),
    )
}

fn submit(host: &mut Host, page: &Json, op: u128, view: Json, action: Json) -> Json {
    ok(
        host,
        json!({"call":"submit","page":view,"intent":{
        "session":page["score"]["session"],"expected":page["score"]["revision"],
        "operation":format!("{op:032x}"),"action":action}}),
    )
}

fn committed(answer: Json) -> Json {
    assert_eq!(answer["reply"]["result"], "done", "{}", answer["reply"]);
    answer["page"].clone()
}

fn edit(host: &mut Host, page: &Json, op: u128, edits: Vec<Json>) -> Json {
    let mut view = window(1, &page["staff"]);
    view["caret"] = json!({"measure":measure(page, 0),"onset":"0"});
    committed(submit(
        host,
        page,
        op,
        view,
        json!({"do":"edit","edits":edits}),
    ))
}

fn measure(page: &Json, index: usize) -> &Json {
    &page["score"]["measures"][index]["measure"]
}

fn at(page: &Json, number: usize) -> Json {
    json!({"measure":measure(page, number-1),"number":number})
}

fn piano_bar(page: &Json, staff: usize, bar: usize) -> &Json {
    &page["score"]["parts"][0]["staves"][staff]["bars"][bar - 1]
}

#[test]
fn leading_insert_and_paste_keep_the_opening_piano_context() {
    for command in ["insertBefore", "pasteInsert", "paste"] {
        let mut host = Host::default();
        let original = open(&mut host, "piano");
        let (page, clipboard) = if command == "insertBefore" {
            (original.clone(), Json::Null)
        } else {
            let last = if command == "paste" { 3 } else { 2 };
            let copied = committed(submit(
                &mut host,
                &original,
                1,
                window(1, &original["staff"]),
                json!({"do":"bars","command":"copy","from":at(&original,2),"to":at(&original,last)}),
            ));
            let clipboard = copied["clipboard"]["token"].clone();
            (copied, clipboard)
        };
        let request = json!({"do":"bars","command":command,"from":at(&page,1),"to":at(&page,1),"clipboard":clipboard});
        let after = committed(submit(
            &mut host,
            &page,
            2,
            window(1, &page["staff"]),
            request,
        ));
        let shift = usize::from(command == "paste") + 1;
        assert_eq!(measure(&after, shift), measure(&original, 0));
        for (staff, clef) in [(0, "treble"), (1, "bass")] {
            assert_eq!(piano_bar(&after, staff, shift + 1)["clef"], clef);
            assert_eq!(piano_bar(&after, staff, shift + 1)["writtenKey"], 2);
            assert_eq!(
                piano_bar(&after, staff, 1)["clef"],
                clef,
                "{command} staff {staff}"
            );
            assert_eq!(
                piano_bar(&after, staff, 1)["writtenKey"],
                2,
                "{command} staff {staff}"
            );
        }
        let undone = committed(submit(
            &mut host,
            &after,
            3,
            window(1, &page["staff"]),
            json!({"do":"undo"}),
        ));
        assert_eq!(measure(&undone, 0), measure(&original, 0));
        let redone = committed(submit(
            &mut host,
            &undone,
            4,
            window(1, &page["staff"]),
            json!({"do":"redo"}),
        ));
        assert_eq!(measure(&redone, 0), measure(&after, 0));
    }
}

fn fret(page: &Json, onset: &str, string: u8, fret: u8) -> Json {
    json!({"do":"insertFret","at":{"staff":page["staff"],"voice":1,"measure":measure(page,0),"onset":onset},
        "value":{"base":"quarter","dots":0},"stop":{"string":string,"fret":fret}})
}

fn note(page: &Json, i: usize) -> &Json {
    &piano_bar(page, 0, 1)["voices"][0]["cells"][i]["notes"][0]
}

fn preview(host: &mut Host, page: &Json) -> Vec<(u64, u64, u64)> {
    let answer = ok(
        host,
        json!({"call":"preview","session":page["score"]["session"],
        "revision":page["score"]["revision"],"rate":48000}),
    );
    answer["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| {
            (
                hold["key"].as_u64().unwrap(),
                hold["start"].as_u64().unwrap(),
                hold["end"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn a_new_string_is_picked_while_the_first_string_rings() {
    let mut host = Host::default();
    let blank = open(&mut host, "guitar");
    let plain = edit(
        &mut host,
        &blank,
        1,
        vec![
            fret(&blank, "0", 1, 0),
            fret(&blank, "1", 2, 5),
            fret(&blank, "2", 1, 2),
        ],
    );
    assert_eq!(
        preview(&mut host, &plain),
        [(64, 0, 24000), (64, 24000, 48000), (66, 48000, 72000)]
    );
    let ringing = edit(
        &mut host,
        &plain,
        2,
        vec![json!({"do":"setLetRing","note":note(&plain,0)["note"],"enabled":true})],
    );
    assert_eq!(
        preview(&mut host, &ringing),
        [(64, 0, 48000), (64, 24000, 48000), (66, 48000, 72000)]
    );
    let slowed = ok(
        &mut host,
        json!({"call":"preview","session":ringing["score"]["session"],
        "revision":ringing["score"]["revision"],"rate":48000,"practice":{"startBar":1,"throughBar":1,"percent":50}}),
    );
    let heard = slowed["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| {
            [
                hold["key"].clone(),
                hold["start"].clone(),
                hold["end"].clone(),
            ]
        })
        .collect::<Vec<_>>();
    assert_eq!(
        json!(heard),
        json!([[64, 0, 96000], [64, 48000, 96000], [66, 96000, 144000]])
    );
}

fn follow(gesture: impl Fn(&Json) -> Json) {
    let mut host = Host::default();
    let blank = open(&mut host, "guitar");
    let two = edit(
        &mut host,
        &blank,
        1,
        vec![fret(&blank, "0", 1, 0), fret(&blank, "1", 1, 0)],
    );
    let changed = edit(&mut host, &two, 2, vec![gesture(&two)]);
    let mut current = changed;
    for (op, action, kind) in [(3, "undo", "undone"), (4, "redo", "redone")] {
        let result = submit(
            &mut host,
            &current,
            op,
            window(5, &two["staff"]),
            json!({"do":action}),
        );
        assert_eq!(result["reply"]["change"]["kind"], kind);
        current = committed(result);
        assert_eq!(current["staff"], two["staff"]);
        assert_eq!(current["voice"], 1);
        assert_eq!(measure(&current, 0), measure(&two, 0), "{action} of {kind}");
    }
}

#[test]
fn history_follows_an_off_page_tie() {
    follow(
        |p| json!({"do":"setTie","from":note(p,0)["note"],"to":note(p,1)["note"],"enabled":true}),
    );
}

#[test]
fn history_follows_an_off_page_dynamic() {
    follow(
        |p| json!({"do":"setDynamic","staff":p["staff"],"measure":measure(p,0),"onset":"0","level":"ppp"}),
    );
}

#[test]
fn history_follows_an_off_page_note() {
    follow(|p| fret(p, "2", 1, 3));
}

#[test]
fn history_retains_the_second_guitar_for_all_track_edits() {
    let mut host = Host::default();
    let original = open(&mut host, "guitarDuo");
    let staff = &original["score"]["parts"][1]["staves"][0]["staff"];
    let cut = committed(submit(
        &mut host,
        &original,
        1,
        window(1, staff),
        json!({"do":"bars","command":"cut","from":at(&original,1),"to":at(&original,1)}),
    ));
    assert_eq!(cut["staff"], *staff);
    let undone = committed(submit(
        &mut host,
        &cut,
        2,
        window(1, staff),
        json!({"do":"undo"}),
    ));
    assert_eq!(undone["staff"], *staff);
    let redone = committed(submit(
        &mut host,
        &undone,
        3,
        window(1, staff),
        json!({"do":"redo"}),
    ));
    assert_eq!(redone["staff"], *staff);
}

#[test]
fn tie_candidate_explains_a_cross_string_musicxml_limit() {
    let mut host = Host::default();
    let blank = open(&mut host, "guitar");
    let plain = edit(
        &mut host,
        &blank,
        1,
        vec![
            fret(&blank, "0", 1, 0),
            fret(&blank, "1", 2, 5),
            fret(&blank, "2", 2, 5),
        ],
    );
    assert_eq!(note(&plain, 0)["tieCandidate"], note(&plain, 1)["note"]);
    assert_eq!(note(&plain, 1)["tieCandidate"], note(&plain, 2)["note"]);
    assert_eq!(note(&plain, 0)["tieMusicXmlOutgoingLimited"], true);
    assert!(note(&plain, 1).get("tieMusicXmlOutgoingLimited").is_none());
    let tied = edit(
        &mut host,
        &plain,
        2,
        vec![
            json!({"do":"setTie","from":note(&plain,0)["note"],"to":note(&plain,1)["note"],"enabled":true}),
        ],
    );
    assert_eq!(note(&tied, 0)["tieTo"], note(&tied, 1)["note"]);
    assert_eq!(note(&tied, 1)["tieMusicXmlIncomingLimited"], true);
    assert!(note(&tied, 1).get("tieMusicXmlOutgoingLimited").is_none());
    assert_eq!(
        preview(&mut host, &tied),
        [(64, 0, 48000), (64, 48000, 72000)]
    );
}

#[test]
fn history_follows_an_off_page_clef_and_key() {
    follow(|p| json!({"do":"setClef","staff":p["staff"],"at":at(p,1),"clef":"bass"}));
    follow(|p| json!({"do":"setWrittenKey","staff":p["staff"],"at":at(p,1),"fifths":-2}));
}

#[test]
fn fresh_frets_follow_the_key_without_respelling_existing_notes() {
    for (fifths, frets, pitches, midi) in [
        (-1, [9, 10], [("C", 1, 6), ("D", 0, 6)], [73, 74]),
        (-2, [2, 3], [("F", 1, 5), ("G", 0, 5)], [66, 67]),
    ] {
        let mut host = Host::default();
        let blank = open(&mut host, "guitar");
        let first = if fifths == -1 {
            json!({"do":"insertWritten","at":{"staff":blank["staff"],"voice":1,"measure":measure(&blank,0),"onset":"0"},
                "value":{"base":"quarter","dots":0},"pitch":{"step":"D","alteration":-1,"octave":6},"string":1})
        } else {
            fret(&blank, "0", 1, frets[0])
        };
        let before = edit(&mut host, &blank, 1, vec![first]);
        if fifths == -1 {
            assert_eq!(
                note(&before, 0)["written"],
                json!({"step":"D","alteration":-1,"octave":6})
            );
        }
        let original = note(&before, 0).clone();
        let keyed = edit(
            &mut host,
            &before,
            2,
            vec![
                json!({"do":"setWrittenKey","staff":before["staff"],"at":at(&before,1),"fifths":fifths}),
            ],
        );
        assert_eq!(note(&keyed, 0)["written"], original["written"]);
        assert_eq!(note(&keyed, 0)["note"], original["note"]);
        let edited = edit(
            &mut host,
            &keyed,
            3,
            vec![
                fret(&keyed, "1", 1, frets[0]),
                fret(&keyed, "2", 1, frets[1]),
            ],
        );
        for (i, ((step, alteration, octave), midi)) in pitches.into_iter().zip(midi).enumerate() {
            let tone = note(&edited, i + 1);
            assert_eq!(
                tone["written"],
                json!({ "step":step,"alteration":alteration,"octave":octave })
            );
            assert_eq!(tone["midi"], midi);
            assert_eq!(tone["stop"], json!({ "string":1,"fret":frets[i] }));
        }
        let undone = committed(submit(
            &mut host,
            &edited,
            4,
            window(1, &edited["staff"]),
            json!({"do":"undo"}),
        ));
        assert_eq!(note(&undone, 0)["written"], original["written"]);
        let redone = committed(submit(
            &mut host,
            &undone,
            5,
            window(1, &edited["staff"]),
            json!({"do":"redo"}),
        ));
        assert_eq!(note(&redone, 1)["written"], note(&edited, 1)["written"]);
    }
}

#[test]
fn truncation_notice_stays_with_the_open_session() {
    let mut host = Host::default();
    let blank = open(&mut host, "guitar");
    let mut page = edit(&mut host, &blank, 1, vec![fret(&blank, "0", 1, 0)]);
    let first = note(&page, 0)["note"].clone();
    for op in 2..=65 {
        assert!(page.get("undoHistoryTruncated").is_none());
        page = edit(
            &mut host,
            &page,
            op,
            vec![json!({"do":"changeFret","note":first,"stop":{"string":1,"fret":(op-1)%2}})],
        );
    }
    assert_eq!(page["undoHistoryTruncated"], true);
    for op in 66..130 {
        assert_eq!(page["canUndo"], true);
        page = committed(submit(
            &mut host,
            &page,
            op,
            window(1, &page["staff"]),
            json!({"do":"undo"}),
        ));
    }
    assert_eq!(page["canUndo"], false);
    assert_eq!(page["canRedo"], true);
    assert_eq!(page["undoHistoryTruncated"], true);
    assert_eq!(note(&page, 0)["note"], first);
    assert!(
        open(&mut host, "guitar")
            .get("undoHistoryTruncated")
            .is_none()
    );
}

#[test]
fn history_follows_an_off_page_repeat_section() {
    follow(|p| {
        json!({"do":"setRepeatSection","staff":p["staff"],"at":at(p,1),
        "section":{"kind":"counted","start":1,"end":2,"times":2}})
    });
}

#[cfg(unix)]
#[test]
fn leading_paste_uses_destination_marks_without_copying_later_written_dynamics() {
    use librecompose_project_core::{
        Alteration, Capo, Clef, ClefChange, Dynamic, DynamicMark, Event, EventId, Fingering, Fret,
        InstrumentAssignment, KeyChange, KeySignature, LocalOffset, Measure, MeasureId,
        MeasurePosition, Note, NoteId, NoteValue, OperationId, Part, PartId, Project, ProjectId,
        Rational, Score, SpelledPitch, Staff, StaffId, Step, StringNumber, TimeSignature, Timeline,
        Voice, VoiceNumber, WrittenValue,
    };
    use librecompose_project_io::{SaveStart, Writer};
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);
    impl Drop for Library {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    let root = std::env::temp_dir().join(format!("too-loud-opening-paste-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    let library = Library(root);
    let slot = library.0.join("1");
    fs::DirBuilder::new().mode(0o700).create(&slot).unwrap();
    let id = |number| MeasureId::new(number).unwrap();
    let position = |bar, beat| {
        MeasurePosition::new(
            id(bar),
            LocalOffset::new(Rational::new(beat, 1).unwrap()).unwrap(),
        )
    };
    let meter = TimeSignature::COMMON_TIME;
    let timeline =
        Timeline::new((1..=4).map(|bar| Measure::with_time_signature(id(bar), meter))).unwrap();
    let voice_number = |number| VoiceNumber::new(number).unwrap();
    let voice = |number| {
        let events = (1..=3).flat_map(|bar| {
            (0..=1).map(move |beat| {
                let tag = bar * 100 + u128::from(number) * 10 + beat as u128;
                let (step, string, fret) = match (number, bar) {
                    (1, 1) => (Step::G, 1, 3),
                    (1, 2) => (Step::E, 1, 0),
                    (1, _) => (Step::A, 1, 5),
                    _ => (Step::D, 2, 3),
                };
                Event::new(
                    EventId::new(tag).unwrap(),
                    position(bar, beat),
                    WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
                    Note::fretted(
                        NoteId::new(tag).unwrap(),
                        SpelledPitch::new(step, Alteration::Natural, 4).unwrap(),
                        Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret)),
                    ),
                )
                .unwrap()
            })
        });
        Voice::new(voice_number(number), events).unwrap()
    };
    let second = voice_number(2);
    let staff = Staff::new(StaffId::new(1).unwrap(), [voice(1), voice(2)])
        .unwrap()
        .with_clefs([
            ClefChange::new(position(1, 0), Clef::BassOctaveDown),
            ClefChange::new(position(2, 0), Clef::TrebleOctaveDown),
        ])
        .unwrap()
        .with_key_changes([
            KeyChange::new(id(1), KeySignature::new(-2).unwrap()),
            KeyChange::new(id(2), KeySignature::new(1).unwrap()),
        ])
        .unwrap()
        .with_dynamics([
            DynamicMark::staff(position(1, 0), Dynamic::P),
            DynamicMark::voice(position(1, 0), second, Dynamic::F),
            DynamicMark::voice(position(1, 1), second, Dynamic::Mf),
            DynamicMark::staff(position(2, 0), Dynamic::Ff),
        ])
        .unwrap();
    let part = Part::new(
        PartId::new(1).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff],
    )
    .unwrap();
    let project = Project::new(
        ProjectId::new(1).unwrap(),
        timeline,
        Some(Score::new([part]).unwrap()),
    )
    .unwrap();
    let mut writer = Writer::create(&slot, project, &[]).unwrap();
    let save = writer.save_request(OperationId::new(1).unwrap()).unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&save).unwrap() else {
        panic!("save capture")
    };
    writer.finish_save_and_close(&ticket).unwrap();
    drop(writer);

    let mut host = Host::preview("01234567-89ab-4def-8123-456789abcdee".into())
        .unwrap()
        .with_preview_library(library.0.clone());
    let blank = open(&mut host, "guitar");
    let original = ok(
        &mut host,
        json!({"call":"project","action":"open","id":"1",
        "session":blank["score"]["session"],"revision":blank["score"]["revision"]}),
    )["page"]
        .clone();
    let copied = committed(submit(
        &mut host,
        &original,
        2,
        window(1, &original["staff"]),
        json!({"do":"bars","command":"copy","from":at(&original,2),"to":at(&original,3)}),
    ));
    let inserted = committed(submit(
        &mut host,
        &copied,
        3,
        window(1, &copied["staff"]),
        json!({"do":"bars","command":"pasteInsert","from":at(&copied,1),"to":at(&copied,1),
            "clipboard":copied["clipboard"]["token"]}),
    ));
    for initial in 0..2 {
        assert_eq!(measure(&inserted, initial + 2), measure(&original, initial));
        let fresh = piano_bar(&inserted, 0, initial + 1);
        assert_eq!(fresh["clef"], "bassOctaveDown");
        assert_eq!(fresh["writtenKey"], -2);
        let source = piano_bar(&original, 0, initial + 2);
        for lane in 0..2 {
            for beat in 0..2 {
                let got = &fresh["voices"][lane]["cells"][beat]["notes"][0];
                let prior = &source["voices"][lane]["cells"][beat]["notes"][0];
                assert_eq!(got["written"], prior["written"]);
                assert_eq!(got["stop"], prior["stop"]);
                assert_ne!(got["note"], prior["note"]);
            }
        }
    }
    let dynamics = |bar: usize| &piano_bar(&inserted, 0, bar)["dynamics"];
    assert_eq!(
        dynamics(1),
        &json!([
            {"onset":"0","voice":null,"level":"p"},
            {"onset":"0","voice":2,"level":"f"},
        ])
    );
    assert!(dynamics(2).is_null());
    assert_eq!(dynamics(3), &piano_bar(&original, 0, 1)["dynamics"]);
    assert_eq!(dynamics(4), &piano_bar(&original, 0, 2)["dynamics"]);
    assert_eq!(
        piano_bar(&inserted, 0, 3)["voices"],
        piano_bar(&original, 0, 1)["voices"]
    );
    let plan = ok(
        &mut host,
        json!({"call":"preview","session":inserted["score"]["session"],
        "revision":inserted["score"]["revision"],"rate":48000}),
    );
    let attacks: Vec<_> = plan["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| {
            (
                hold["key"].as_u64().unwrap(),
                hold["start"].as_u64().unwrap(),
                hold["velocity"].as_u64().unwrap(),
            )
        })
        .collect();
    for (beat, first_key) in [(0, 64), (24_000, 64), (96_000, 69), (120_000, 69)] {
        assert!(attacks.contains(&(first_key, beat, 48)), "{attacks:?}");
        assert!(attacks.contains(&(62, beat, 96)), "{attacks:?}");
    }
    assert!(attacks.contains(&(62, 216_000, 80)), "{attacks:?}");
}
