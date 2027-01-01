use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn reply(host: &mut Host, call: &Json) -> Json {
    serde_json::from_str(&host.answer(&call.to_string())).unwrap()
}

fn ok(host: &mut Host, call: &Json) -> Json {
    let answer = reply(host, call);
    answer
        .get("ok")
        .unwrap_or_else(|| panic!("{answer}"))
        .clone()
}

fn done(host: &mut Host, call: &Json) -> Json {
    let result = ok(host, call);
    assert_eq!(result["reply"]["result"], "done", "{}", result["reply"]);
    result["page"].clone()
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

fn head(page: &Json, number: usize) -> &Json {
    page["score"]["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|bar| bar["number"] == number)
        .unwrap()
}

fn bar(page: &Json, number: usize, part: usize, staff: usize) -> &Json {
    page["score"]["parts"][part]["staves"][staff]["bars"]
        .as_array()
        .unwrap()
        .iter()
        .find(|bar| bar["measure"] == head(page, number)["measure"])
        .unwrap()
}

fn at(page: &Json, number: usize, onset: &str) -> Json {
    let mut request = window(number.saturating_sub(1) / 16 * 16 + 1, 16);
    request["staff"] = page["staff"].clone();
    request["caret"] = json!({"measure":head(page,number)["measure"],"onset":onset});
    request
}

fn submit(page: &Json, operation: u128, action: Json, request: &Json) -> Json {
    json!({"call":"submit","page":request,"intent":{
        "session":page["score"]["session"],"expected":page["score"]["revision"],
        "operation":format!("{operation:032x}"),"action":action
    }})
}

fn edit(page: &Json, number: usize, kind: &str) -> Json {
    json!({"do":kind,"staff":page["staff"],"at":{"measure":head(page,number)["measure"],"number":number}})
}

fn meter(page: &Json, number: usize, beats: u8, unit: u8) -> Json {
    let mut edit = edit(page, number, "setMeter");
    edit["meter"] = json!({"beats":beats,"unit":unit});
    edit
}

fn change(page: &Json, operation: u128, edit: Json, request: &Json) -> Json {
    submit(
        page,
        operation,
        json!({"do":"edit","edits":[edit]}),
        request,
    )
}

#[test]
fn existing_measure_retiming_clamps_empty_caret_and_keeps_neighbors() {
    let mut host = Host::default();
    let before = open(&mut host, "guitar");
    let request = at(&before, 1, "3");
    let after = done(
        &mut host,
        &change(&before, 1, meter(&before, 1, 3, 4), &request),
    );
    assert_eq!(head(&after, 1)["meter"], json!({"beats":3,"unit":4}));
    assert_eq!(head(&after, 1)["measure"], head(&before, 1)["measure"]);
    assert_eq!(head(&after, 2), head(&before, 2));
    assert_eq!(
        after["stops"][after["caret"].as_u64().unwrap() as usize]["onset"],
        "2"
    );
    assert_eq!(bar(&after, 1, 0, 0)["meterEdit"], "full");
}

#[test]
fn a_fresh_noop_or_unauthorized_target_keeps_the_live_page() {
    let mut host = Host::default();
    let before = open(&mut host, "guitar");
    let request = at(&before, 1, "0");
    let no_change = ok(
        &mut host,
        &change(&before, 1, meter(&before, 1, 4, 4), &request),
    );
    assert_eq!(
        no_change["reply"]["refusal"]["reason"],
        "barContextUnchanged"
    );
    for request in [window(1, 16), at(&before, 2, "0"), {
        let mut hidden = window(2, 1);
        hidden["staff"] = request["staff"].clone();
        hidden["caret"] = request["caret"].clone();
        hidden
    }] {
        assert_eq!(
            ok(
                &mut host,
                &change(&before, 1, meter(&before, 1, 3, 4), &request)
            )["reply"]["refusal"]["reason"],
            "invalidBarContextTarget"
        );
    }
    assert_eq!(read(&mut host, &before, &request), before);
}

fn put(page: &Json, number: usize, onset: &str, staff: &Json, voice: u8, fret: Option<u8>) -> Json {
    let mut edit = json!({
        "do":"insertRest","at":{"staff":staff,"voice":voice,"measure":head(page,number)["measure"],"onset":onset},
        "value":{"base":"quarter","dots":0}
    });
    if let Some(fret) = fret {
        edit["do"] = json!("insertFret");
        edit["stop"] = json!({"string":1,"fret":fret});
    }
    edit
}

fn tone<'a>(page: &'a Json, number: usize, onset: &str) -> &'a Json {
    &bar(page, number, 0, 0)["voices"][0]["cells"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["onset"] == onset && cell["kind"] == "notes")
        .unwrap()["notes"][0]
}

fn refusal(host: &mut Host, call: &Json, reason: &str) {
    let reply = ok(host, call)["reply"].clone();
    assert_eq!(reply["result"], "refused", "{reply}");
    assert_eq!(reply["refusal"]["reason"], reason, "{reply}");
}

fn preview(host: &mut Host, page: &Json, practice: Json) -> Json {
    ok(
        host,
        &json!({"call":"preview","session":page["score"]["session"],"revision":page["score"]["revision"],"rate":48000,"practice":practice}),
    )
}

fn set_key(page: &Json, number: usize, fifths: i8) -> Json {
    let mut edit = edit(page, number, "setWrittenKey");
    edit["fifths"] = json!(fifths);
    edit
}

fn set_clef(page: &Json, number: usize, clef: &str) -> Json {
    let mut edit = edit(page, number, "setClef");
    edit["clef"] = json!(clef);
    edit
}

#[test]
fn all_chooser_meters_retime_the_next_attack_and_report_exact_practice_pulses() {
    let mut host = Host::default();
    let page = open(&mut host, "electricGuitar6");
    let request = at(&page, 1, "0");
    let mut page = done(
        &mut host,
        &change(
            &page,
            1,
            put(&page, 2, "0", &page["staff"], 1, Some(3)),
            &request,
        ),
    );
    let original = tone(&page, 2, "0").clone();
    for (index, (beats, unit, end, pulses)) in [
        (2, 4, 48_000, json!([0, 24_000])),
        (3, 4, 72_000, json!([0, 24_000, 48_000])),
        (6, 8, 72_000, json!([0, 36_000])),
        (9, 8, 108_000, json!([0, 36_000, 72_000])),
        (12, 8, 144_000, json!([0, 36_000, 72_000, 108_000])),
        (4, 4, 96_000, json!([0, 24_000, 48_000, 72_000])),
    ]
    .into_iter()
    .enumerate()
    {
        page = done(
            &mut host,
            &change(
                &page,
                index as u128 + 2,
                meter(&page, 1, beats, unit),
                &request,
            ),
        );
        let plan = preview(
            &mut host,
            &page,
            json!({"percent":100,"startBar":1,"throughBar":2,"click":"both"}),
        );
        assert_eq!(plan["bars"][0]["end"], end);
        assert_eq!(plan["holds"][0]["start"], end);
        assert_eq!(plan["practice"]["beats"][0], pulses);
        assert_eq!(plan["practice"]["beats"][1][0], end);
        assert_eq!(tone(&page, 2, "0"), &original);
        assert!(head(&page, 1).get("actualLength").is_none());
    }
}

#[test]
fn the_core_keeps_cross_bar_links_only_when_both_attacks_still_meet() {
    for link_kind in ["tie", "transition"] {
        let mut host = Host::default();
        let page = open(&mut host, "guitar");
        let request = at(&page, 1, "2");
        let three = done(
            &mut host,
            &change(&page, 1, meter(&page, 1, 3, 4), &request),
        );
        let entered = done(
            &mut host,
            &submit(
                &three,
                2,
                json!({"do":"edit","edits":[
                    put(&three,1,"2",&three["staff"],1,Some(3)),
                    put(&three,2,"0",&three["staff"],1,Some(if link_kind == "tie" { 3 } else { 5 })),
                ]}),
                &request,
            ),
        );
        let from = &tone(&entered, 1, "2")["note"];
        let to = &tone(&entered, 2, "0")["note"];
        let edit = if link_kind == "tie" {
            json!({"do":"setTie","from":from,"to":to,"enabled":true})
        } else {
            json!({"do":"setTransition","from":from,"to":to,"kind":"shiftSlide"})
        };
        let marked = done(&mut host, &change(&entered, 3, edit, &request));
        let shorter = change(&marked, 4, meter(&marked, 1, 2, 4), &request);
        refusal(&mut host, &shorter, "measureOverflow");
        let longer = change(&marked, 4, meter(&marked, 1, 4, 4), &request);
        refusal(
            &mut host,
            &longer,
            if link_kind == "tie" {
                "invalidTieAdjacency"
            } else {
                "invalidTransition"
            },
        );
        assert_eq!(read(&mut host, &marked, &request), marked);
        let six = done(
            &mut host,
            &change(&marked, 4, meter(&marked, 1, 6, 8), &request),
        );
        let target = done(
            &mut host,
            &change(&six, 5, meter(&six, 2, 2, 4), &at(&six, 2, "0")),
        );
        assert_eq!(tone(&target, 1, "2"), tone(&marked, 1, "2"));
        assert_eq!(tone(&target, 2, "0"), tone(&marked, 2, "0"));
        assert_eq!(
            head(&target, 1).get("actualLength").and_then(Json::as_str),
            (link_kind == "transition").then_some("3")
        );
    }
}

#[test]
fn a_fourth_beat_event_in_another_track_or_voice_blocks_resize() {
    let mut host = Host::default();
    let page = open(&mut host, "guitarDuo");
    let staff = &page["score"]["parts"][1]["staves"][0]["staff"];
    let first = at(&page, 1, "0");
    let mut second = first.clone();
    second["staff"] = staff.clone();
    let with_voice = done(
        &mut host,
        &submit(
            &page,
            1,
            json!({"do":"addVoice","staff":staff,"voice":2}),
            &second,
        ),
    );
    assert_eq!(with_voice["voice"], 2);
    for (id, edit) in [
        (2, put(&with_voice, 1, "3", staff, 2, None)),
        (4, put(&with_voice, 1, "3", staff, 1, Some(3))),
    ] {
        let before = read(&mut host, &with_voice, &first);
        let edited = done(&mut host, &change(&before, id, edit, &first));
        refusal(
            &mut host,
            &change(&edited, id + 1, meter(&edited, 1, 3, 4), &first),
            "measureOverflow",
        );
        assert_eq!(read(&mut host, &edited, &first), edited);
        done(
            &mut host,
            &submit(&edited, id + 1, json!({"do":"undo"}), &first),
        );
    }
    let live = read(&mut host, &with_voice, &first);
    let short = done(&mut host, &change(&live, 8, meter(&live, 1, 3, 4), &first));
    assert_eq!(bar(&short, 1, 1, 0)["meterEdit"], "full");
}

#[test]
fn fresh_wire_checks_precede_edit_planning_and_original_receipts_survive_undo() {
    let mut host = Host::default();
    let page = open(&mut host, "guitarDuo");
    let request = at(&page, 1, "0");
    let meter_edit = meter(&page, 1, 3, 4);
    for (field, invalid) in [
        ("at", json!([head(&page, 1)["measure"], 1])),
        (
            "at",
            json!({"measure":head(&page,1)["measure"],"number":1,"extra":true}),
        ),
        ("meter", json!([3, 4])),
        ("meter", json!({"beats":3,"unit":4,"extra":true})),
        ("meter", json!({"beats":3.0,"unit":4})),
        ("staff", Json::Null),
    ] {
        let mut malformed = meter_edit.clone();
        malformed[field] = invalid;
        assert_eq!(
            reply(&mut host, &change(&page, 1, malformed, &request))["error"]["reason"],
            "badCall"
        );
    }
    let mut invalid_clef = set_clef(&page, 1, "treble");
    invalid_clef["clef"] = json!({"treble":null});
    assert_eq!(
        reply(&mut host, &change(&page, 1, invalid_clef, &request))["error"]["reason"],
        "badCall"
    );
    let mut invalid_remove = edit(&page, 2, "removeClef");
    invalid_remove["clef"] = Json::Null;
    assert_eq!(
        reply(&mut host, &change(&page, 1, invalid_remove, &request))["error"]["reason"],
        "badCall"
    );
    let mut wrong_staff = meter_edit.clone();
    wrong_staff["staff"] = page["score"]["parts"][1]["staves"][0]["staff"].clone();
    refusal(
        &mut host,
        &change(&page, 1, wrong_staff, &request),
        "invalidBarContextTarget",
    );
    let mut number_only = request.clone();
    number_only["caret"] = json!({"number":1,"onset":"first"});
    refusal(
        &mut host,
        &change(&page, 1, meter_edit.clone(), &number_only),
        "invalidBarContextTarget",
    );
    let mut mismatched = meter_edit.clone();
    mismatched["at"]["number"] = json!(2);
    refusal(
        &mut host,
        &change(&page, 1, mismatched, &request),
        "invalidBarSelection",
    );
    let mixed = submit(
        &page,
        1,
        json!({"do":"edit","edits":[meter_edit,set_key(&page,1,4)]}),
        &request,
    );
    refusal(&mut host, &mixed, "mixedBarContextEdits");
    let original = change(&page, 1, meter_edit, &request);
    let accepted = ok(&mut host, &original);
    assert_eq!(accepted["reply"]["change"]["kind"], "edited");
    refusal(
        &mut host,
        &change(&page, 1, meter(&page, 1, 4, 4), &request),
        "operationConflict",
    );
    assert_eq!(
        ok(
            &mut host,
            &change(&page, 2, meter(&page, 1, 3, 4), &number_only)
        )["reply"]["result"],
        "stale"
    );
    let undone = done(
        &mut host,
        &submit(&accepted["page"], 2, json!({"do":"undo"}), &request),
    );
    let replayed = ok(&mut host, &original);
    assert_eq!(replayed["reply"], accepted["reply"]);
    assert_eq!(replayed["page"], undone);
}

#[test]
fn written_signs_cross_a_page_boundary_and_stop_at_an_equal_explicit_sign() {
    let mut host = Host::default();
    let opening = open(&mut host, "longGuitar");
    let later = read(&mut host, &opening, &window(17, 16));
    let later = done(
        &mut host,
        &change(&later, 1, set_key(&later, 18, -2), &at(&later, 18, "0")),
    );
    let later = done(
        &mut host,
        &change(
            &later,
            2,
            set_clef(&later, 18, "alto"),
            &at(&later, 18, "0"),
        ),
    );
    let earlier = read(&mut host, &later, &window(1, 16));
    let earlier = done(
        &mut host,
        &change(
            &earlier,
            3,
            set_key(&earlier, 16, -2),
            &at(&earlier, 16, "0"),
        ),
    );
    let earlier = done(
        &mut host,
        &change(
            &earlier,
            4,
            set_clef(&earlier, 16, "alto"),
            &at(&earlier, 16, "0"),
        ),
    );
    let later = read(&mut host, &earlier, &window(17, 16));
    let seventh = bar(&later, 17, 0, 0);
    let eighteenth = bar(&later, 18, 0, 0);
    assert_eq!(seventh["writtenKey"], -2);
    assert_eq!(seventh["clef"], "alto");
    assert!(seventh.get("explicitKey").is_none());
    assert!(seventh.get("explicitClef").is_none());
    assert_eq!(eighteenth["inheritedKey"], -2);
    assert_eq!(eighteenth["inheritedClef"], "alto");
    assert_eq!(eighteenth["explicitKey"], true);
    assert_eq!(eighteenth["explicitClef"], true);

    let no_op = change(&later, 5, set_key(&later, 17, -2), &at(&later, 17, "0"));
    refusal(&mut host, &no_op, "barContextUnchanged");
    let removed = done(
        &mut host,
        &change(
            &later,
            5,
            edit(&later, 18, "removeWrittenKey"),
            &at(&later, 18, "0"),
        ),
    );
    assert_eq!(bar(&removed, 18, 0, 0)["writtenKey"], -2);
    assert!(bar(&removed, 18, 0, 0).get("explicitKey").is_none());
    let earlier = read(&mut host, &removed, &window(1, 16));
    let earlier = done(
        &mut host,
        &change(
            &earlier,
            6,
            set_key(&earlier, 16, 5),
            &at(&earlier, 16, "0"),
        ),
    );
    let earlier = done(
        &mut host,
        &change(
            &earlier,
            7,
            set_clef(&earlier, 16, "tenor"),
            &at(&earlier, 16, "0"),
        ),
    );
    let later = read(&mut host, &earlier, &window(17, 16));
    assert_eq!(bar(&later, 17, 0, 0)["writtenKey"], 5);
    assert_eq!(bar(&later, 18, 0, 0)["writtenKey"], 5);
    assert_eq!(bar(&later, 17, 0, 0)["clef"], "tenor");
    assert_eq!(bar(&later, 18, 0, 0)["clef"], "alto");
    assert_eq!(bar(&later, 18, 0, 0)["inheritedClef"], "tenor");
    let request = at(&later, 18, "0");
    let inherited = done(
        &mut host,
        &change(&later, 8, edit(&later, 18, "removeClef"), &request),
    );
    assert_eq!(bar(&inherited, 18, 0, 0)["clef"], "tenor");
    let restored = done(
        &mut host,
        &submit(&inherited, 9, json!({"do":"undo"}), &request),
    );
    assert_eq!(bar(&restored, 18, 0, 0)["clef"], "alto");
    assert_eq!(bar(&restored, 18, 0, 0)["explicitClef"], true);
}

#[test]
fn pitched_staff_scope_and_key_limits_keep_existing_spellings_and_lanes() {
    let mut host = Host::default();
    let page = open(&mut host, "piano");
    let mut request = at(&page, 1, "0");
    request["staff"] = page["score"]["parts"][0]["staves"][1]["staff"].clone();
    let mut right = read(&mut host, &page, &request);
    let outside = bar(&right, 1, 0, 0).clone();
    let existing = bar(&right, 1, 0, 1)["voices"].clone();
    let old_ladder = bar(&right, 1, 0, 1)["ladder"].clone();
    for (index, clef) in [
        "treble",
        "alto",
        "tenor",
        "trebleOctaveDown",
        "bassOctaveDown",
        "bass",
    ]
    .into_iter()
    .enumerate()
    {
        right = done(
            &mut host,
            &change(
                &right,
                index as u128 + 1,
                set_clef(&right, 1, clef),
                &request,
            ),
        );
        assert_eq!(bar(&right, 1, 0, 1)["clef"], clef);
        assert_eq!(bar(&right, 1, 0, 0), &outside);
        assert_eq!(bar(&right, 1, 0, 1)["voices"], existing);
        if matches!(clef, "bass" | "bassOctaveDown") {
            assert_eq!(bar(&right, 1, 0, 1)["ladder"], old_ladder);
        } else {
            assert_ne!(bar(&right, 1, 0, 1)["ladder"], old_ladder);
        }
    }
    for (id, fifths) in [(7, -7), (8, 7), (9, 0)] {
        right = done(
            &mut host,
            &change(&right, id, set_key(&right, 1, fifths), &request),
        );
        assert_eq!(bar(&right, 1, 0, 1)["writtenKey"], fifths);
        assert_eq!(bar(&right, 1, 0, 0), &outside);
        assert_eq!(bar(&right, 1, 0, 1)["voices"], existing);
    }
    refusal(
        &mut host,
        &change(&right, 10, set_key(&right, 1, 8), &request),
        "invalidWrittenKey",
    );
    refusal(
        &mut host,
        &change(&right, 10, edit(&right, 1, "removeWrittenKey"), &request),
        "noRemovableBarMark",
    );

    let clarinet = open(&mut host, "clarinet");
    let request = at(&clarinet, 1, "0");
    let established = bar(&clarinet, 1, 0, 0)["voices"].clone();
    refusal(
        &mut host,
        &change(&clarinet, 1, set_key(&clarinet, 1, -7), &request),
        "unrepresentableConcertKey",
    );
    let clarinet = done(
        &mut host,
        &change(&clarinet, 1, set_key(&clarinet, 1, -5), &request),
    );
    assert_eq!(bar(&clarinet, 1, 0, 0)["writtenKey"], -5);
    assert_eq!(bar(&clarinet, 1, 0, 0)["voices"], established);

    let drums = open(&mut host, "percussion");
    let request = at(&drums, 1, "0");
    for property in ["meterEdit", "keyEdit", "clefEdit"] {
        assert!(bar(&drums, 1, 0, 0).get(property).is_none());
    }
    for edit in [
        meter(&drums, 1, 3, 4),
        set_key(&drums, 1, -2),
        set_clef(&drums, 1, "bass"),
    ] {
        refusal(
            &mut host,
            &change(&drums, 1, edit, &request),
            "unsupportedBarScore",
        );
    }
}

#[test]
fn changing_the_key_affects_new_frets_and_keeps_old_written_identity() {
    let mut host = Host::default();
    let page = open(&mut host, "guitar");
    let request = at(&page, 1, "0");
    let sharp = done(
        &mut host,
        &change(
            &page,
            1,
            put(&page, 1, "0", &page["staff"], 1, Some(2)),
            &request,
        ),
    );
    let original = tone(&sharp, 1, "0").clone();
    assert_eq!(
        original["written"],
        json!({"step":"F","alteration":1,"octave":5})
    );
    let flat = done(
        &mut host,
        &change(&sharp, 2, set_key(&sharp, 1, -5), &request),
    );
    let second = done(
        &mut host,
        &change(
            &flat,
            3,
            put(&flat, 1, "1", &flat["staff"], 1, Some(2)),
            &request,
        ),
    );
    let entered = tone(&second, 1, "1");
    assert_eq!(
        entered["written"],
        json!({"step":"G","alteration":-1,"octave":5})
    );
    assert_eq!(entered["midi"], original["midi"]);
    assert_eq!(entered["stop"], original["stop"]);
    assert_eq!(tone(&flat, 1, "0"), &original);
    for field in ["note", "written", "sounding", "midi", "stop"] {
        assert_eq!(tone(&second, 1, "0")[field], original[field]);
    }
}

#[cfg(unix)]
mod managed {
    use super::*;
    use librecompose_project_core::{
        Capo, Clef, ClefChange, Dynamic, DynamicMark, InstrumentAssignment, KeyChange,
        KeySignature, LocalOffset, Measure, MeasureId, MeasureKind, MeasurePosition, NoteValue,
        OperationId, Part, PartId, PerformancePosition, Project, ProjectId, Rational, Score, Staff,
        StaffId, TempoChange, TempoMap, TempoMark, TimeSignature, Timeline, Voice, VoiceNumber,
        WrittenValue,
    };
    use librecompose_project_io::{SaveStart, Writer};
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn new(case: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("tooloud-bar-context-{}-{case}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
            Self(root)
        }

        fn host(&self, seed: u8) -> Host {
            Host::preview(format!("01234567-89ab-4def-8123-456789abcd{seed:02x}"))
                .unwrap()
                .with_preview_library(self.0.clone())
        }

        fn seed(&self, timeline: Timeline, staff: Staff) {
            let path = self.0.join("1");
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            let part = Part::new(
                PartId::new(40).unwrap(),
                InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
                [staff],
            )
            .unwrap();
            let seed = Project::new(
                ProjectId::new(50).unwrap(),
                timeline,
                Some(Score::new([part]).unwrap()),
            )
            .unwrap();
            let mut writer = Writer::create(path, seed, &[]).unwrap();
            let request = writer.save_request(OperationId::new(11).unwrap()).unwrap();
            let SaveStart::Captured(ticket) = writer.begin_save(&request).unwrap() else {
                panic!("expected a first Save");
            };
            writer.finish_save(&ticket).unwrap();
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn project(host: &mut Host, page: &Json, mut action: Json) -> Json {
        action["call"] = json!("project");
        action["session"] = page["score"]["session"].clone();
        action["revision"] = page["score"]["revision"].clone();
        ok(host, &action)
    }

    fn save(host: &mut Host, page: &Json, id: u128) -> Json {
        let saved = project(
            host,
            page,
            json!({"action":"save","operation":format!("{id:032x}")}),
        );
        assert_eq!(saved["kind"], "saved", "{saved}");
        saved
    }

    fn open_managed(host: &mut Host, id: &Json) -> Json {
        let scratch = open(host, "guitar");
        let fresh = project(host, &scratch, json!({"action":"open","id":id}));
        assert_eq!(fresh["kind"], "opened", "{fresh}");
        fresh["page"].clone()
    }

    #[test]
    fn a_full_staff_refuses_new_keys_and_clefs_but_allows_replacements() {
        let library = Library::new("sign-quotas");
        let marked = 4_096;
        let unmarked = marked + 1;
        let measure = |number| MeasureId::new(number as u128).unwrap();
        let timeline = Timeline::new((1..=unmarked).map(|number| {
            Measure::with_time_signature(measure(number), TimeSignature::COMMON_TIME)
        }))
        .unwrap();
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap();
        let staff = Staff::new(StaffId::new(41).unwrap(), [voice])
            .unwrap()
            .with_clefs((1..=marked).map(|number| {
                let clef = if number % 2 == 0 {
                    Clef::Bass
                } else {
                    Clef::Alto
                };
                ClefChange::new(
                    MeasurePosition::new(measure(number), LocalOffset::ZERO),
                    clef,
                )
            }))
            .unwrap()
            .with_key_changes((1..=marked).map(|number| {
                KeyChange::new(
                    measure(number),
                    KeySignature::new(if number % 2 == 0 { 1 } else { -1 }).unwrap(),
                )
            }))
            .unwrap();
        library.seed(timeline, staff);
        let mut host = library.host(1);
        let page = open_managed(&mut host, &json!("1"));
        let page = read(&mut host, &page, &window(marked, 2));
        let request = |page: &Json, number| {
            let mut request = window(marked, 2);
            request["staff"] = page["staff"].clone();
            request["caret"] = json!({"measure":head(page,number)["measure"],"onset":"0"});
            request
        };
        let unmarked_request = request(&page, unmarked);
        let page = read(&mut host, &page, &unmarked_request);
        for field in ["clefEdit", "keyEdit"] {
            assert_eq!(bar(&page, marked, 0, 0)[field], true);
            assert!(bar(&page, unmarked, 0, 0).get(field).is_none());
        }
        assert_eq!(page["project"]["dirty"], false);
        let marked_request = request(&page, marked);
        let replacement = change(&page, 1, set_key(&page, marked, 2), &marked_request);
        let accepted = ok(&mut host, &replacement);
        assert_eq!(accepted["reply"]["result"], "done");
        assert_eq!(accepted["reply"]["change"]["kind"], "edited");
        assert_eq!(accepted["page"]["lastOperation"], format!("{:032x}", 1));
        assert_eq!(bar(&accepted["page"], marked, 0, 0)["writtenKey"], 2);
        assert_eq!(accepted["page"]["project"]["dirty"], true);
        assert_eq!(accepted["page"]["canUndo"], true);
        let page = read(&mut host, &accepted["page"], &unmarked_request);
        for (request_edit, reason, message) in [
            (
                set_clef(&page, unmarked, "tenor"),
                "staffClefLimit",
                "This staff has reached its limit for written clefs.",
            ),
            (
                set_key(&page, unmarked, -2),
                "staffWrittenKeyLimit",
                "This staff has reached its limit for written key changes.",
            ),
            (
                set_clef(&page, unmarked, "percussion"),
                "invalidClef",
                "Choose one of the six pitched clefs.",
            ),
        ] {
            let refused = ok(
                &mut host,
                &change(&page, 2, request_edit, &unmarked_request),
            );
            assert_eq!(refused["reply"]["result"], "refused");
            assert_eq!(
                refused["reply"]["refusal"],
                json!({"reason":reason,"message":message,"choices":[]})
            );
            assert_eq!(refused["page"], page);
            assert_eq!(read(&mut host, &page, &unmarked_request), page);
        }
        let mut unknown = replacement.clone();
        unknown["intent"]["operation"] = json!(format!("{:032x}", 70));
        assert_eq!(ok(&mut host, &unknown)["reply"]["result"], "stale");
        let replayed = ok(&mut host, &replacement);
        assert_eq!(replayed["reply"], accepted["reply"]);
        assert_eq!(replayed["page"], accepted["page"]);
        assert_eq!(read(&mut host, &page, &unmarked_request), page);

        let undone = done(
            &mut host,
            &submit(&replayed["page"], 90, json!({"do":"undo"}), &marked_request),
        );
        assert_eq!(bar(&undone, marked, 0, 0)["writtenKey"], 1);
        assert_eq!(undone["canUndo"], false);
        assert_eq!(undone["canRedo"], true);
        let redone = done(
            &mut host,
            &submit(&undone, 91, json!({"do":"redo"}), &marked_request),
        );
        assert_eq!(redone["score"]["parts"], accepted["page"]["score"]["parts"]);
        assert_eq!(redone["canUndo"], true);
        assert_eq!(redone["canRedo"], false);
        let page = done(
            &mut host,
            &change(
                &redone,
                2,
                set_clef(&redone, marked, "tenor"),
                &marked_request,
            ),
        );
        assert_eq!(bar(&page, marked, 0, 0)["clef"], "tenor");
        assert_eq!(bar(&page, marked, 0, 0)["writtenKey"], 2);
        for field in ["clefEdit", "keyEdit"] {
            assert!(bar(&page, unmarked, 0, 0).get(field).is_none());
        }
        let page = done(
            &mut host,
            &change(&page, 3, edit(&page, marked, "removeClef"), &marked_request),
        );
        let page = done(
            &mut host,
            &change(
                &page,
                4,
                edit(&page, marked, "removeWrittenKey"),
                &marked_request,
            ),
        );
        for field in ["clefEdit", "keyEdit"] {
            assert_eq!(bar(&page, unmarked, 0, 0)[field], true);
        }
        let page = done(
            &mut host,
            &change(
                &page,
                5,
                set_clef(&page, unmarked, "bass"),
                &unmarked_request,
            ),
        );
        let page = done(
            &mut host,
            &change(&page, 6, set_key(&page, unmarked, 1), &unmarked_request),
        );
        assert_eq!(bar(&page, marked, 0, 0)["clef"], "alto");
        assert_eq!(bar(&page, marked, 0, 0)["writtenKey"], -1);
        assert_eq!(bar(&page, unmarked, 0, 0)["clef"], "bass");
        assert_eq!(bar(&page, unmarked, 0, 0)["writtenKey"], 1);
    }

    #[test]
    fn first_save_durable_changes_reopen_and_report_conflict_for_a_reused_operation() {
        let library = Library::new("receipt");
        let mut host = library.host(1);
        let page = open(&mut host, "guitar");
        let scratch = done(
            &mut host,
            &change(&page, 1, meter(&page, 1, 3, 4), &at(&page, 1, "0")),
        );
        let saved = save(&mut host, &scratch, 2);
        let fresh = read(&mut host, &scratch, &at(&scratch, 1, "0"));
        let alternate = done(
            &mut host,
            &change(&fresh, 3, meter(&fresh, 1, 6, 8), &at(&fresh, 1, "0")),
        );
        let altered = done(
            &mut host,
            &change(
                &alternate,
                4,
                set_clef(&alternate, 2, "bass"),
                &at(&alternate, 2, "0"),
            ),
        );
        let marked = done(
            &mut host,
            &change(&altered, 5, set_key(&altered, 2, -2), &at(&altered, 2, "0")),
        );
        save(&mut host, &marked, 6);
        drop(host);

        let mut host = library.host(2);
        let before = open_managed(&mut host, &saved["project"]["id"]);
        assert_eq!(head(&before, 1)["meter"], json!({"beats":6,"unit":8}));
        assert_eq!(bar(&before, 2, 0, 0)["clef"], "bass");
        assert_eq!(bar(&before, 2, 0, 0)["writtenKey"], -2);
        let request = at(&before, 1, "0");
        refusal(
            &mut host,
            &change(&before, 3, meter(&before, 1, 3, 4), &request),
            "operationConflict",
        );
        assert_eq!(read(&mut host, &before, &request), before);
        let request = at(&before, 2, "0");
        let removed = done(
            &mut host,
            &change(&before, 7, edit(&before, 2, "removeWrittenKey"), &request),
        );
        let removed = done(
            &mut host,
            &change(&removed, 8, edit(&removed, 2, "removeClef"), &request),
        );
        let undo = done(
            &mut host,
            &submit(&removed, 9, json!({"do":"undo"}), &request),
        );
        assert_eq!(bar(&undo, 2, 0, 0)["clef"], "bass");
        let redo = done(
            &mut host,
            &submit(&undo, 10, json!({"do":"redo"}), &request),
        );
        assert_eq!(bar(&redo, 2, 0, 0)["clef"], "trebleOctaveDown");
        assert_eq!(bar(&redo, 2, 0, 0)["writtenKey"], 1);
        drop(host);

        let mut host = library.host(3);
        let scratch = open(&mut host, "guitar");
        let id = &saved["project"]["id"];
        let offer = project(&mut host, &scratch, json!({"action":"open","id":id}));
        assert_eq!(offer["kind"], "recovery");
        let recovered = project(
            &mut host,
            &scratch,
            json!({"action":"recover","id":id,"token":offer["token"]}),
        );
        let page = &recovered["page"];
        assert_eq!(page["project"]["dirty"], true);
        assert_eq!(head(page, 1)["meter"], json!({"beats":6,"unit":8}));
        assert_eq!(bar(page, 2, 0, 0)["clef"], "trebleOctaveDown");
        assert_eq!(bar(page, 2, 0, 0)["writtenKey"], 1);
    }

    #[test]
    fn a_terminal_mark_in_an_empty_bar_blocks_resize() {
        let library = Library::new("mark");
        let measure = MeasureId::new(1).unwrap();
        let timeline = Timeline::new([Measure::with_time_signature(
            measure,
            TimeSignature::COMMON_TIME,
        )])
        .unwrap();
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap();
        let onset = LocalOffset::new(Rational::new(3, 1).unwrap()).unwrap();
        let staff = Staff::new(StaffId::new(2).unwrap(), [voice])
            .unwrap()
            .with_dynamics([DynamicMark::staff(
                MeasurePosition::new(measure, onset),
                Dynamic::P,
            )])
            .unwrap();
        library.seed(timeline, staff);
        let mut host = library.host(1);
        let before = open_managed(&mut host, &json!("1"));
        let request = at(&before, 1, "0");
        assert_eq!(bar(&before, 1, 0, 0)["dynamics"][0]["onset"], "3");
        refusal(
            &mut host,
            &change(&before, 1, meter(&before, 1, 3, 4), &request),
            "barContextMarkingOverflow",
        );
        assert_eq!(read(&mut host, &before, &request), before);
    }

    #[test]
    fn pickups_incomplete_bars_and_variable_tempo_use_independent_eligibility() {
        let library = Library::new("profile");
        let [first, second, third, fourth] = [30, 10, 20, 5].map(|n| MeasureId::new(n).unwrap());
        let common = TimeSignature::COMMON_TIME;
        let three = TimeSignature::new(3, 4).unwrap();
        let two = TimeSignature::new(2, 4).unwrap();
        let timeline = Timeline::new([
            Measure::pickup(first, two.nominal_length(), common).unwrap(),
            Measure::with_time_signature(second, three),
            Measure::with_meter(third, two.nominal_length(), common, MeasureKind::Regular).unwrap(),
            Measure::new(fourth, two.nominal_length()),
        ])
        .unwrap()
        .with_tempo(
            TempoMap::new([
                TempoChange::new(PerformancePosition::ORIGIN, TempoMark::DEFAULT),
                TempoChange::new(
                    PerformancePosition::new(Rational::new(2, 1).unwrap()),
                    TempoMark::new(
                        WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
                        Rational::new(100, 1).unwrap(),
                    )
                    .unwrap(),
                ),
            ])
            .unwrap(),
        );
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap();
        let midway = LocalOffset::new(Rational::new(1, 1).unwrap()).unwrap();
        let staff = Staff::new(StaffId::new(41).unwrap(), [voice])
            .unwrap()
            .with_clefs([ClefChange::new(
                MeasurePosition::new(third, midway),
                Clef::Bass,
            )])
            .unwrap()
            .with_key_changes([KeyChange::new(second, KeySignature::new(-2).unwrap())])
            .unwrap();
        library.seed(timeline, staff);
        let mut host = library.host(1);
        let before = open_managed(&mut host, &json!("1"));
        for number in [1, 3, 4] {
            assert!(bar(&before, number, 0, 0).get("meterEdit").is_none());
            refusal(
                &mut host,
                &change(
                    &before,
                    1,
                    meter(&before, number, 3, 4),
                    &at(&before, number, "0"),
                ),
                "unsupportedBarMeter",
            );
        }
        for number in 1..=4 {
            assert_eq!(bar(&before, number, 0, 0)["keyEdit"], true);
            assert!(bar(&before, number, 0, 0).get("clefEdit").is_none());
        }
        // The mid-bar sign is effective from the next downbeat, without
        // claiming it was explicitly written on that downbeat.
        assert_eq!(bar(&before, 3, 0, 0)["clef"], "trebleOctaveDown");
        assert_eq!(bar(&before, 4, 0, 0)["clef"], "bass");
        assert!(bar(&before, 4, 0, 0).get("explicitClef").is_none());
        assert_eq!(bar(&before, 2, 0, 0)["inheritedKey"], 0);
        refusal(
            &mut host,
            &change(
                &before,
                1,
                set_clef(&before, 1, "alto"),
                &at(&before, 1, "0"),
            ),
            "barClefUnavailable",
        );
        assert_eq!(bar(&before, 2, 0, 0)["meterEdit"], "equalLength");
        let request = at(&before, 2, "0");
        refusal(
            &mut host,
            &change(&before, 1, meter(&before, 2, 4, 4), &request),
            "barTempoUnsupported",
        );
        let same_length = done(
            &mut host,
            &change(&before, 1, meter(&before, 2, 6, 8), &request),
        );
        assert_eq!(head(&same_length, 2)["meter"], json!({"beats":6,"unit":8}));
        let without_key = done(
            &mut host,
            &change(
                &same_length,
                2,
                edit(&same_length, 2, "removeWrittenKey"),
                &request,
            ),
        );
        assert_eq!(bar(&without_key, 3, 0, 0)["writtenKey"], 0);
        assert_eq!(bar(&without_key, 4, 0, 0)["clef"], "bass");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_gp7_import_keeps_its_next_explicit_key_and_both_voices() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::{
        thread,
        time::{Duration, Instant},
    };

    const SCORE: &[u8] =
        include_bytes!("../../../../tests/fixtures/import/paired/gp7-with-rest.gp");
    let mut host = Host::default();
    let launcher = ok(
        &mut host,
        &json!({"call":"open","score":"guitar","page":window(1,2),"documentOperation":format!("{:032x}",1)}),
    );
    let token = ok(&mut host,&json!({"call":"importStart","session":launcher["score"]["session"],"revision":launcher["score"]["revision"],"name":"paired.gp","generation":"1","size":SCORE.len()}))["token"].clone();
    ok(
        &mut host,
        &json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(SCORE)}),
    );
    ok(&mut host, &json!({"call":"importFinish","token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let status = ok(&mut host, &json!({"call":"importStatus","token":token}));
        match status["state"].as_str() {
            Some("review") => {
                assert_eq!(status["report"]["editable"], true, "{}", status["report"]);
                break;
            }
            Some("parsing") if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10))
            }
            _ => panic!("the paired fixture did not reach review: {status}"),
        }
    }
    let imported = ok(
        &mut host,
        &json!({"call":"importAccept","token":token,"operation":format!("{:032x}",2)}),
    )["page"]
        .clone();
    let first = bar(&imported, 1, 0, 0);
    let second = bar(&imported, 2, 0, 0);
    assert_eq!(first["explicitKey"], true);
    assert_eq!(second["explicitKey"], true);
    assert_eq!(second["inheritedKey"], first["writtenKey"]);
    assert_eq!(first["voices"].as_array().unwrap().len(), 2);
    let mut request = at(&imported, 1, "0");
    request["voice"] = json!(2);
    let fifths = if first["writtenKey"] == -2 { 3 } else { -2 };
    let changed = done(
        &mut host,
        &change(&imported, 3, set_key(&imported, 1, fifths), &request),
    );
    assert_eq!(changed["voice"], 2);
    assert_eq!(bar(&changed, 1, 0, 0)["writtenKey"], fifths);
    assert_eq!(bar(&changed, 2, 0, 0)["writtenKey"], second["writtenKey"]);
    assert_eq!(bar(&changed, 2, 0, 0)["inheritedKey"], fifths);
    assert_eq!(bar(&changed, 1, 0, 0)["voices"], first["voices"]);
    assert_eq!(bar(&changed, 2, 0, 0)["voices"], second["voices"]);
}
