use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn call(host: &mut Host, request: &Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn ok(host: &mut Host, request: &Json) -> Json {
    let answer = call(host, request);
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn done(host: &mut Host, request: &Json) -> Json {
    let answer = ok(host, request);
    assert_eq!(answer["reply"]["result"], "done", "{answer}");
    answer
}

fn refused(host: &mut Host, request: &Json, reason: &str) -> Json {
    let answer = ok(host, request);
    assert_eq!(answer["reply"]["result"], "refused", "{answer}");
    assert_eq!(answer["reply"]["refusal"]["reason"], reason, "{answer}");
    answer["page"].clone()
}

fn window(first: usize, count: usize) -> Json {
    json!({"first":first,"count":count,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host, score: &str) -> Json {
    ok(
        host,
        &json!({"call":"open","score":score,"page":window(1,16)}),
    )
}

fn read(host: &mut Host, page: &Json, request: &Json) -> Json {
    ok(
        host,
        &json!({"call":"read","session":page["score"]["session"],"page":request}),
    )
}

fn bar(page: &Json, number: usize) -> Json {
    let head = page["score"]["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|bar| bar["number"] == number)
        .unwrap();
    json!({"measure":head["measure"],"number":number})
}

fn at(page: &Json, number: usize, onset: &str) -> Json {
    let mut request = window(number.saturating_sub(1) / 16 * 16 + 1, 16);
    request["staff"] = page["staff"].clone();
    request["caret"] = json!({"measure":bar(page,number)["measure"],"onset":onset});
    request
}

fn operation(id: u128) -> String {
    format!("{id:032x}")
}

fn submit(page: &Json, id: u128, view: &Json, action: Json) -> Json {
    json!({"call":"submit","page":view,"intent":{
        "session":page["score"]["session"],"expected":page["score"]["revision"],
        "operation":operation(id),"action":action
    }})
}

fn edit(page: &Json, id: u128, view: &Json, edits: Vec<Json>) -> Json {
    submit(page, id, view, json!({"do":"edit","edits":edits}))
}

fn section_edit(page: &Json, number: usize, section: Json, replace: Option<i64>) -> Json {
    let mut edit = json!({
        "do":"setRepeatSection","staff":page["staff"],"at":bar(page,number),"section":section
    });
    if let Some(start) = replace {
        edit["replace"] = json!(start);
    }
    edit
}

fn set_repeat(page: &Json, id: u128, number: usize, section: Json, replace: Option<i64>) -> Json {
    edit(
        page,
        id,
        &at(page, number, "0"),
        vec![section_edit(page, number, section, replace)],
    )
}

fn counted(start: usize, end: usize, times: u8) -> Json {
    json!({"kind":"counted","start":start,"end":end,"times":times})
}

fn alternate() -> Json {
    json!({"kind":"alternate","start":1,"first":2,"second":3,"last":3})
}

fn put(page: &Json, number: usize, onset: &str, fret: u8) -> Json {
    json!({"do":"insertFret","at":{
        "staff":page["staff"],"voice":1,"measure":bar(page,number)["measure"],"onset":onset
    },"value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":fret}})
}

fn cell<'a>(page: &'a Json, number: usize, onset: &str) -> &'a Json {
    let target = bar(page, number);
    let voice = &page["score"]["parts"][0]["staves"][0]["bars"]
        .as_array()
        .unwrap()
        .iter()
        .find(|bar| bar["measure"] == target["measure"])
        .unwrap()["voices"][0];
    voice["cells"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["onset"] == onset)
        .unwrap()
}

fn tone<'a>(page: &'a Json, number: usize, onset: &str) -> &'a Json {
    &cell(page, number, onset)["notes"][0]
}

#[test]
fn rejects_malformed_fields_and_unauthorized_targets_without_binding_the_operation() {
    let mut host = Host::default();
    let blank = open(&mut host, "guitarDuo");
    let view = at(&blank, 1, "0");
    let valid = section_edit(&blank, 1, counted(1, 1, 2), None);
    let request = |item: Json| edit(&blank, 1, &view, vec![item]);
    for shape in [
        Json::Null,
        json!([counted(1, 1, 2)]),
        json!(2),
        json!("clear"),
        json!({"kind":0,"start":1,"end":1,"times":2}),
        json!({"kind":"counted","start":true,"end":1,"times":2}),
        json!({"kind":"counted","start":1,"end":1,"times":"2"}),
        json!({"kind":"counted","start":1,"end":null,"times":2}),
        json!({"kind":"counted","start":1,"end":1,"times":2,"extra":false}),
    ] {
        let mut malformed = valid.clone();
        malformed["section"] = shape;
        assert_eq!(
            call(&mut host, &request(malformed))["error"]["reason"],
            "badCall"
        );
    }
    let mut malformed = valid.clone();
    malformed["replace"] = Json::Null;
    assert_eq!(
        call(&mut host, &request(malformed))["error"]["reason"],
        "badCall"
    );
    let mut malformed = valid.clone();
    malformed["at"] = json!([bar(&blank, 1)["measure"], 1]);
    assert_eq!(
        call(&mut host, &request(malformed))["error"]["reason"],
        "badCall"
    );
    let mut malformed = valid.clone();
    malformed["extra"] = json!(true);
    assert_eq!(
        call(&mut host, &request(malformed))["error"]["reason"],
        "badCall"
    );

    let raw = request(valid.clone()).to_string();
    for (field, duplicate) in [
        (
            r#""kind":"counted""#,
            r#""kind":"counted","kind":"counted""#,
        ),
        (r#""times":2"#, r#""times":2,"times":3"#),
        (
            r#""do":"setRepeatSection""#,
            r#""do":"setRepeatSection","do":"setRepeatSection""#,
        ),
    ] {
        let malformed = raw.replacen(field, duplicate, 1);
        assert_ne!(malformed, raw);
        let answer: Json = serde_json::from_str(&host.answer(&malformed)).unwrap();
        assert_eq!(answer["error"]["reason"], "badCall", "{answer}");
    }
    for (field, value) in [
        ("times", json!(256)),
        ("start", json!(-1)),
        ("end", json!(21)),
    ] {
        let mut invalid = valid.clone();
        invalid["section"][field] = value;
        assert_eq!(refused(&mut host, &request(invalid), "repeatRange"), blank);
    }
    let mut wrong_staff = valid.clone();
    wrong_staff["staff"] = blank["score"]["parts"][1]["staves"][0]["staff"].clone();
    refused(&mut host, &request(wrong_staff), "repeatTarget");

    let mut wrong_name = valid.clone();
    wrong_name["at"]["measure"] = bar(&blank, 2)["measure"].clone();
    refused(&mut host, &request(wrong_name), "invalidBarSelection");

    refused(
        &mut host,
        &edit(&blank, 1, &window(1, 16), vec![valid.clone()]),
        "repeatTarget",
    );
    let mut hidden = view.clone();
    hidden["first"] = json!(2);
    refused(
        &mut host,
        &edit(&blank, 1, &hidden, vec![valid.clone()]),
        "repeatTarget",
    );
    refused(
        &mut host,
        &edit(
            &blank,
            1,
            &view,
            vec![valid.clone(), put(&blank, 1, "0", 0)],
        ),
        "mixedRepeatEdits",
    );
    assert_eq!(read(&mut host, &blank, &view), blank);
    let accepted = done(&mut host, &request(valid));
    assert_eq!(accepted["reply"]["change"]["notes"], json!([]));
    assert_eq!(accepted["reply"]["change"]["events"], json!([]));
    assert_eq!(
        accepted["page"]["score"]["repeatSections"],
        json!([counted(1, 1, 2)])
    );
}

#[test]
fn clips_complete_groups_and_preserves_receipts_across_undo_redo_and_replace() {
    let mut host = Host::default();
    let blank = open(&mut host, "longGuitar");
    assert_eq!(blank["score"]["repeatEditing"], true);
    assert!(blank["score"].get("nonlinearForm").is_none());
    let create = set_repeat(&blank, 1, 16, counted(16, 18, 3), None);
    let accepted = done(&mut host, &create);
    assert_eq!(done(&mut host, &create), accepted);
    let p = accepted["page"].clone();
    assert_eq!(p["score"]["repeatSections"], json!([counted(16, 18, 3)]));
    let right = read(&mut host, &p, &window(17, 16));
    assert_eq!(
        right["score"]["repeatSections"],
        p["score"]["repeatSections"]
    );
    let distant = read(&mut host, &p, &window(33, 16));
    assert!(distant["score"].get("repeatSections").is_none());
    assert_eq!(distant["score"]["repeatEditing"], true);
    assert_eq!(distant["score"]["nonlinearForm"], "repeat");
    assert_eq!(distant["score"]["tieEditingUnavailable"], true);
    let far = &distant["score"]["parts"][0]["staves"][0]["bars"][0];
    for key in ["keyEdit", "meterEdit", "clefEdit"] {
        assert!(far.get(key).is_none());
    }
    let context = json!({"do":"setMeter","staff":distant["staff"],"at":bar(&distant,33),"meter":{"beats":3,"unit":4}});
    refused(
        &mut host,
        &edit(&distant, 2, &at(&distant, 33, "0"), vec![context]),
        "barRepeatsUnsupported",
    );
    let mut stale = set_repeat(&p, 2, 16, json!("off"), Some(16));
    stale["intent"]["expected"] = blank["score"]["revision"].clone();
    assert_eq!(ok(&mut host, &stale)["reply"]["result"], "stale");
    let conflict = set_repeat(&p, 1, 16, json!("off"), Some(16));
    refused(&mut host, &conflict, "operationConflict");

    let undone = done(
        &mut host,
        &submit(&p, 2, &at(&p, 16, "0"), json!({"do":"undo"})),
    )["page"]
        .clone();
    assert!(undone["score"].get("nonlinearForm").is_none());
    assert_eq!(undone["canRedo"], true);
    let replayed = done(&mut host, &create);
    assert_eq!(replayed["reply"], accepted["reply"]);
    assert_eq!(replayed["page"], undone);
    let redone = done(
        &mut host,
        &submit(&undone, 3, &at(&undone, 16, "0"), json!({"do":"redo"})),
    )["page"]
        .clone();
    assert_eq!(
        redone["score"]["repeatSections"],
        p["score"]["repeatSections"]
    );
    refused(
        &mut host,
        &set_repeat(&redone, 4, 16, counted(16, 18, 3), Some(16)),
        "repeatUnchanged",
    );
    refused(
        &mut host,
        &set_repeat(&redone, 4, 16, counted(17, 18, 3), Some(16)),
        "repeatTarget",
    );

    let right = read(&mut host, &redone, &window(17, 16));
    let two = done(
        &mut host,
        &set_repeat(&right, 4, 19, counted(19, 19, 2), None),
    )["page"]
        .clone();
    assert_eq!(
        two["score"]["repeatSections"],
        json!([counted(16, 18, 3), counted(19, 19, 2)])
    );
    refused(
        &mut host,
        &set_repeat(&two, 5, 17, counted(16, 19, 2), Some(16)),
        "repeatOverlap",
    );
    let replaced = done(
        &mut host,
        &set_repeat(&two, 5, 17, counted(17, 18, 2), Some(16)),
    )["page"]
        .clone();
    let remaining = done(
        &mut host,
        &set_repeat(&replaced, 6, 17, json!("off"), Some(17)),
    )["page"]
        .clone();
    assert_eq!(
        remaining["score"]["repeatSections"],
        json!([counted(19, 19, 2)])
    );
    let clear = done(
        &mut host,
        &set_repeat(&remaining, 7, 19, json!("off"), Some(19)),
    )["page"]
        .clone();
    assert!(clear["score"].get("repeatSections").is_none());
    assert!(clear["score"].get("nonlinearForm").is_none());
    assert!(clear["score"].get("tieEditingUnavailable").is_none());
}

#[test]
fn a_repeat_preserves_an_applicable_entry_tie_and_rejects_lost_joins() {
    for (from, to, form, fret, reason) in [
        (1, 2, counted(2, 3, 2), 0, None),
        (2, 3, alternate(), 0, Some("invalidTieAdjacency")),
        (1, 2, counted(2, 3, 2), 3, Some("invalidTransition")),
    ] {
        let mut host = Host::default();
        let blank = open(&mut host, "guitar");
        let p = done(
            &mut host,
            &edit(
                &blank,
                1,
                &window(1, 16),
                vec![put(&blank, from, "3", 0), put(&blank, to, "0", fret)],
            ),
        )["page"]
            .clone();
        let source = &tone(&p, from, "3")["note"];
        let target = &tone(&p, to, "0")["note"];
        let link = if fret == 0 {
            json!({"do":"setTie","from":source,"to":target,"enabled":true})
        } else {
            json!({"do":"setTransition","from":source,"to":target,"kind":"hammerOn"})
        };
        let p = done(&mut host, &edit(&p, 2, &window(1, 16), vec![link]))["page"].clone();
        let anchor = form["start"].as_u64().unwrap() as usize;
        let pre = read(&mut host, &p, &at(&p, anchor, "0"));
        let request = set_repeat(&p, 3, anchor, form, None);
        if let Some(reason) = reason {
            assert_eq!(refused(&mut host, &request, reason), pre);
        } else {
            let marked = done(&mut host, &request)["page"].clone();
            assert_eq!(tone(&marked, from, "3")["tieTo"], *target);
            assert_eq!(tone(&marked, to, "0")["tieFrom"], *source);
            assert_eq!(marked["score"]["tieEditingUnavailable"], true);
            let plan = ok(
                &mut host,
                &json!({
                    "call":"preview","session":marked["score"]["session"],
                    "revision":marked["score"]["revision"],"rate":48000
                }),
            );
            assert_eq!(plan["holds"][0]["start"], 72000);
            assert_eq!(plan["holds"][0]["end"], 120000);
            assert_eq!(plan["holds"][1]["start"], 288000);
        }
    }
}

#[test]
fn a_transition_paste_requires_the_written_crossing_on_every_visit() {
    let mut host = Host::default();
    let blank = open(&mut host, "guitar");
    let p = done(
        &mut host,
        &edit(
            &blank,
            1,
            &window(1, 16),
            vec![put(&blank, 4, "3", 0), put(&blank, 5, "0", 3)],
        ),
    )["page"]
        .clone();
    let p = done(&mut host,&edit(&p,2,&window(1,16),vec![json!({
        "do":"setTransition","from":tone(&p,4,"3")["note"],"to":tone(&p,5,"0")["note"],"kind":"hammerOn"
    })]))["page"].clone();
    let p = done(&mut host, &set_repeat(&p, 3, 2, counted(2, 3, 2), None))["page"].clone();
    let range = json!({
        "part":p["score"]["parts"][0]["part"],"staff":p["staff"],"voice":1,
        "from":{"bar":bar(&p,4),"onset":"3","event":cell(&p,4,"3")["event"]},
        "to":{"bar":bar(&p,5),"onset":"0","event":cell(&p,5,"0")["event"]}
    });
    let capture = done(
        &mut host,
        &submit(
            &p,
            4,
            &window(1, 16),
            json!({
                "do":"beats","passage":{"command":"copy","range":range,"previous":null}
            }),
        ),
    );
    let paste = |number| {
        submit(
            &p,
            5,
            &at(&p, number, "3"),
            json!({
                "do":"beats","passage":{"command":"paste","at":{
                    "part":p["score"]["parts"][0]["part"],"staff":p["staff"],"voice":1,"bar":bar(&p,number),"onset":"3"
                },"clipboard":capture["beatClipboard"]["token"],"replace":false}
            }),
        )
    };
    let pre = read(&mut host, &p, &at(&p, 1, "3"));
    assert_eq!(refused(&mut host, &paste(1), "beatTransitionFit"), pre);
    let pasted = done(&mut host, &paste(2))["page"].clone();
    let from = tone(&pasted, 2, "3");
    let to = tone(&pasted, 3, "0");
    assert_ne!(from["note"], tone(&p, 4, "3")["note"]);
    assert_ne!(to["note"], tone(&p, 5, "0")["note"]);
    assert_eq!(
        from["transitionTo"],
        json!({"note":to["note"],"kind":"hammerOn"})
    );

    let refused_bars = submit(
        &pasted,
        6,
        &window(1, 16),
        json!({
            "do":"bars","command":"copy","from":bar(&pasted,2),"to":bar(&pasted,3)
        }),
    );
    refused(&mut host, &refused_bars, "barRepeatsUnsupported");
}

#[test]
fn the_first_ending_is_not_a_transition_target_for_the_repeated_body() {
    let mut host = Host::default();
    let blank = open(&mut host, "guitar");
    let p = done(
        &mut host,
        &edit(
            &blank,
            1,
            &window(1, 16),
            vec![put(&blank, 1, "3", 0), put(&blank, 2, "0", 3)],
        ),
    )["page"]
        .clone();
    assert_eq!(
        tone(&p, 1, "3")["transitionCandidate"]["note"],
        tone(&p, 2, "0")["note"]
    );
    let marked = done(&mut host, &set_repeat(&p, 2, 1, alternate(), None))["page"].clone();
    let from = tone(&marked, 1, "3");
    let to = tone(&marked, 2, "0");
    assert!(from.get("transitionCandidate").is_none());
    let attempt = edit(
        &marked,
        3,
        &at(&marked, 1, "0"),
        vec![json!({
            "do":"setTransition","from":from["note"],"to":to["note"],"kind":"hammerOn"
        })],
    );
    assert_eq!(refused(&mut host, &attempt, "transitionTarget"), marked);
}

#[cfg(unix)]
mod managed {
    use super::*;
    use librecompose_project_core::{
        Alteration, Capo, Event, EventId, Fingering, Fret, FrettedTransition, InstrumentAssignment,
        LocalOffset, Measure, MeasureId, MeasurePosition, Note, NoteId, NoteValue, OperationId,
        Part, PartId, Project, ProjectId, Rational, RepeatCount, RepeatSection, RepeatSectionKind,
        Score, SpelledPitch, Staff, StaffId, Step, StringNumber, TimeSignature, Timeline,
        TransitionKind, Voice, VoiceNumber, WrittenValue,
    };
    use librecompose_project_io::{SaveStart, Writer};
    use sha2::{Digest, Sha256};
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn new(case: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("tooloud-repeat-{}-{case}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
        }

        fn host(&self, id: u8) -> Host {
            Host::preview(format!("87654321-89ab-4def-8123-456789abda{id:02x}"))
                .unwrap()
                .with_preview_library(self.0.clone())
        }

        fn seed(&self, project: Project) {
            let slot = self.0.join("1");
            fs::DirBuilder::new().mode(0o700).create(&slot).unwrap();
            let mut writer = Writer::create(slot, project, &[]).unwrap();
            let request = writer.save_request(OperationId::new(1).unwrap()).unwrap();
            let SaveStart::Captured(ticket) = writer.begin_save(&request).unwrap() else {
                panic!("initial score save");
            };
            writer.finish_save_and_close(&ticket).unwrap();
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn project(page: &Json, mut action: Json) -> Json {
        action["call"] = json!("project");
        action["session"] = page["score"]["session"].clone();
        action["revision"] = page["score"]["revision"].clone();
        action
    }

    #[test]
    fn a_stored_mixed_score_projects_repeat_transitions_without_form_editing() {
        let measure = |number| MeasureId::new(number).unwrap();
        let timeline = Timeline::new((1..=20).map(|number| {
            Measure::with_time_signature(measure(number), TimeSignature::COMMON_TIME)
        }))
        .unwrap()
        .with_repeat_sections(&[RepeatSection {
            start: measure(1),
            kind: RepeatSectionKind::Counted {
                end: measure(2),
                times: RepeatCount::new(2).unwrap(),
            },
        }])
        .unwrap();
        let part = |id, assignment, events: Vec<Event>| {
            let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
            let staff = Staff::new(StaffId::new(id + 100).unwrap(), [voice]).unwrap();
            Part::new(PartId::new(id).unwrap(), assignment, [staff]).unwrap()
        };
        let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
        let pitch = |step| SpelledPitch::new(step, Alteration::Natural, 4).unwrap();
        let note_id = |id| NoteId::new(id).unwrap();
        let attack = |id, bar, onset, note| {
            Event::new(
                EventId::new(id).unwrap(),
                MeasurePosition::new(
                    measure(bar),
                    LocalOffset::new(Rational::new(onset, 1).unwrap()).unwrap(),
                ),
                quarter,
                note,
            )
            .unwrap()
        };
        let fretted = |id, step, fret| {
            Note::fretted(
                note_id(id),
                pitch(step),
                Fingering::new(StringNumber::new(1).unwrap(), Fret::new(fret)),
            )
        };
        let guitar = part(
            100,
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            vec![
                attack(300, 1, 0, fretted(400, Step::E, 0)),
                attack(301, 1, 1, fretted(401, Step::G, 3)),
                attack(302, 17, 0, fretted(402, Step::E, 0)),
                attack(303, 17, 1, fretted(403, Step::G, 3)),
            ],
        );
        let keys = part(
            101,
            InstrumentAssignment::piano(),
            vec![attack(
                304,
                1,
                0,
                Note::pitched(note_id(404), pitch(Step::C)),
            )],
        );
        let score = Score::new([guitar, keys])
            .unwrap()
            .with_transitions([FrettedTransition::new(
                note_id(400),
                note_id(401),
                TransitionKind::HammerOn,
            )])
            .unwrap();
        let mixed = Project::new(ProjectId::new(500).unwrap(), timeline, Some(score)).unwrap();
        let library = Library::new("mixed");
        library.seed(mixed);

        let mut host = library.host(1);
        let launcher = open(&mut host, "guitar");
        let saved = ok(
            &mut host,
            &project(&launcher, json!({"action":"open","id":"1"})),
        )["page"]
            .clone();
        let first = read(&mut host, &saved, &at(&saved, 1, "0"));
        let distant = read(&mut host, &first, &window(17, 4));
        for page in [&first, &distant] {
            assert_eq!(page["score"]["nonlinearForm"], "repeat");
            assert_eq!(page["score"]["tieEditingUnavailable"], true);
            assert!(page["score"].get("repeatEditing").is_none());
            assert_eq!(page["score"]["parts"].as_array().unwrap().len(), 2);
        }
        assert_eq!(first["score"]["repeatSections"], json!([counted(1, 2, 2)]));
        assert!(distant["score"].get("repeatSections").is_none());
        assert_eq!(
            tone(&first, 1, "0")["transitionTo"],
            json!({"note":tone(&first,1,"1")["note"],"kind":"hammerOn"})
        );
        assert_eq!(
            tone(&distant, 17, "0")["transitionCandidate"],
            json!({"note":tone(&distant,17,"1")["note"],"ascending":true})
        );
        assert_eq!(
            refused(
                &mut host,
                &set_repeat(&first, 2, 1, json!("off"), Some(1)),
                "repeatUnsupported"
            ),
            first
        );
    }

    fn near_snapshot_limit() -> Project {
        let measures = (1..=2048).map(|id| {
            Measure::with_time_signature(MeasureId::new(id).unwrap(), TimeSignature::COMMON_TIME)
        });
        let value = WrittenValue::new(NoteValue::SixtyFourth, 0).unwrap();
        // Keep the first sixteen bars empty so the page stays small. Dense
        // ordinary rests in later 4/4 bars fill most of the snapshot budget.
        let events = (0..60_100).map(|n| {
            Event::rest(
                EventId::new(10_000 + n as u128).unwrap(),
                MeasurePosition::new(
                    MeasureId::new(17 + (n / 64) as u128).unwrap(),
                    LocalOffset::new(Rational::new(n % 64, 16).unwrap()).unwrap(),
                ),
                value,
            )
            .unwrap()
        });
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
        let staff = Staff::new(StaffId::new(2100).unwrap(), [voice]).unwrap();
        let assignment = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
        let part = Part::new(PartId::new(2101).unwrap(), assignment, [staff]).unwrap();
        Project::new(
            ProjectId::new(2102).unwrap(),
            Timeline::new(measures).unwrap(),
            Some(Score::new([part]).unwrap()),
        )
        .unwrap()
    }

    #[test]
    fn managed_snapshot_limit_is_typed_atomic_and_leaves_the_operation_available() {
        let library = Library::new("bytes");
        library.seed(near_snapshot_limit());
        let mut host = library.host(1);
        let launcher = open(&mut host, "guitar");
        let p = ok(
            &mut host,
            &project(&launcher, json!({"action":"open","id":"1"})),
        )["page"]
            .clone();
        let p = read(&mut host, &p, &at(&p, 1, "0"));
        let database = library.0.join("1");
        let digests = || {
            ["project.sqlite3", "project.sqlite3-wal"]
                .map(|file| Sha256::digest(fs::read(database.join(file)).unwrap()))
        };
        let before = digests();
        assert_eq!(p["score"]["repeatEditing"], true);
        let long = set_repeat(&p, 2, 1, counted(1, 16, 129), None);
        // 2048 written + 2048 added visits. The performed bound allows this
        // edit, but the managed snapshot cannot encode the added order.
        for _ in 0..2 {
            let refusal = ok(&mut host, &long);
            assert_eq!(refusal["reply"]["result"], "refused");
            assert_eq!(refusal["reply"]["refusal"]["reason"], "repeatLimit");
            assert!(
                refusal["reply"]["refusal"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("8 MiB")
            );
            assert_eq!(refusal["page"], p);
            assert_eq!(digests(), before);
        }
        let shorter = set_repeat(&p, 2, 1, counted(1, 1, 2), None);
        let accepted = done(&mut host, &shorter);
        assert_eq!(accepted["page"]["project"]["dirty"], true);
        assert_eq!(
            accepted["page"]["score"]["repeatSections"],
            json!([counted(1, 1, 2)])
        );
        assert_eq!(done(&mut host, &shorter), accepted);
    }

    #[test]
    fn saved_history_and_recovery_keep_form_changes_independent_of_written_notes() {
        let library = Library::new("recovery");
        let saved = {
            let mut host = library.host(1);
            let blank = open(&mut host, "guitar");
            let plain = ok(
                &mut host,
                &project(&blank, json!({"action":"save","operation":operation(1)})),
            );
            let p = read(&mut host, &blank, &at(&blank, 1, "0"));
            let marked = done(&mut host, &set_repeat(&p, 2, 1, alternate(), None))["page"].clone();
            let saved = ok(
                &mut host,
                &project(&marked, json!({"action":"save","operation":operation(3)})),
            );
            let comparison = ok(
                &mut host,
                &project(
                    &marked,
                    json!({
                        "action":"compareVersions","head":saved["version"],"before":plain["version"],"after":saved["version"]
                    }),
                ),
            );
            assert_eq!(comparison["timelineChanged"], true);
            assert_eq!(comparison["scoreChanged"], false);
            for kind in ["events", "notes"] {
                for count in ["added", "removed", "changed"] {
                    assert_eq!(comparison[kind][count], 0);
                }
            }
            let restored = ok(
                &mut host,
                &project(
                    &marked,
                    json!({
                        "action":"restoreVersion","id":"1","source":plain["version"],"head":saved["version"],
                        "operation":operation(4),"page":at(&marked,1,"0")
                    }),
                ),
            );
            assert_eq!(restored["kind"], "restored");
            assert!(restored["page"]["score"].get("nonlinearForm").is_none());
            let undo = done(
                &mut host,
                &submit(&restored["page"], 5, &window(1, 16), json!({"do":"undo"})),
            )["page"]
                .clone();
            assert_eq!(undo["score"]["repeatSections"], json!([alternate()]));
            let pending = done(
                &mut host,
                &set_repeat(&undo, 6, 1, counted(1, 2, 3), Some(1)),
            );
            assert_eq!(pending["page"]["project"]["dirty"], true);
            saved
        };

        let mut reader = library.host(2);
        let page = open(&mut reader, "guitar");
        let offer = ok(
            &mut reader,
            &project(&page, json!({"action":"open","id":"1"})),
        );
        assert_eq!(offer["kind"], "recovery");
        let recovered = ok(
            &mut reader,
            &project(
                &page,
                json!({
                    "action":"recover","id":"1","token":offer["token"]
                }),
            ),
        )["page"]
            .clone();
        assert_eq!(
            recovered["score"]["repeatSections"],
            json!([counted(1, 2, 3)])
        );
        assert_eq!(recovered["project"]["dirty"], true);
        assert_eq!(recovered["canUndo"], false);
        let versions = ok(
            &mut reader,
            &project(&recovered, json!({"action":"listVersions"})),
        );
        assert_eq!(versions["head"], saved["version"]);
    }
}
