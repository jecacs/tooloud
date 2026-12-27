use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn answer(host: &mut Host, call: Json) -> Json {
    serde_json::from_str(&host.answer(&call.to_string())).unwrap()
}

fn ok(host: &mut Host, call: Json) -> Json {
    let answer = answer(host, call);
    assert!(answer.get("ok").is_some(), "{}", answer["error"]);
    answer["ok"].clone()
}

fn done(host: &mut Host, call: Json) -> Json {
    let result = ok(host, call);
    assert_eq!(result["reply"]["result"], "done", "{}", result["reply"]);
    result
}

fn refused(host: &mut Host, call: Json, page: &Json, reason: &str) -> Json {
    let result = ok(host, call);
    assert_eq!(result["reply"]["result"], "refused", "{}", result["reply"]);
    let refusal = &result["reply"]["refusal"];
    assert_eq!(refusal["reason"], reason, "{refusal}");
    assert_eq!(refusal["choices"], json!([]));
    assert_eq!(&result["page"], page);
    refusal.clone()
}

fn window() -> Json {
    json!({"first":1,"count":8,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host, score: &str) -> Json {
    ok(host, json!({"call":"open","score":score,"page":window()}))
}

fn read(host: &mut Host, base: &Json, page: Json) -> Json {
    ok(
        host,
        json!({"call":"read","session":base["score"]["session"],"page":page}),
    )
}

fn submit(page: &Json, op: u128, action: Json) -> Json {
    let mut request = window();
    request["staff"] = page["staff"].clone();
    json!({
        "call":"submit","page":request,
        "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":format!("{op:032x}"),"action":action}
    })
}

fn edit(page: &Json, op: u128, edits: Vec<Json>) -> Json {
    submit(page, op, json!({"do":"edit","edits":edits}))
}

fn fret(page: &Json, bar: usize, onset: &str, string: u8, fret: u8) -> Json {
    json!({
        "do":"insertFret",
        "at":{"staff":page["staff"],"voice":1,
            "measure":page["score"]["measures"][bar]["measure"],"onset":onset},
        "value":{"base":"quarter","dots":0},"stop":{"string":string,"fret":fret}
    })
}

fn pitch(step: &str, alteration: i8, octave: i8) -> Json {
    json!({"step":step,"alteration":alteration,"octave":octave})
}

fn cell(page: &Json, bar: usize, index: usize) -> &Json {
    &page["score"]["parts"][0]["staves"][0]["bars"][bar]["voices"][0]["cells"][index]
}

fn note(page: &Json, bar: usize, index: usize) -> &Json {
    &cell(page, bar, index)["notes"][0]
}

fn instrument(page: &Json) -> &Json {
    &page["score"]["parts"][0]["instrument"]
}

fn setup(page: &Json, preserve: &str, changes: &[(usize, Json)]) -> Json {
    let mut tuning: Vec<_> = instrument(page)["strings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|string| string["open"].clone())
        .collect();
    for (string, open) in changes {
        tuning[string - 1] = open.clone();
    }
    json!({
        "do":"retuneElectric","part":page["score"]["parts"][0]["part"],
        "tuning":tuning,"preserve":preserve,"choices":[]
    })
}

fn assert_note(note: &Json, string: u8, fret: u8, midi: u8, written: Json) {
    assert_eq!(note["stop"], json!({"string":string,"fret":fret}));
    assert_eq!(note["midi"], midi);
    assert_eq!(note["written"], written);
}

#[test]
fn keep_frets_and_keep_pitches_change_one_transaction_with_exact_replay() {
    let mut host = Host::default();
    let blank = open(&mut host, "electricGuitar6");
    let entered = done(&mut host, edit(&blank, 1, vec![fret(&blank, 0, "0", 6, 0)]));
    let before = &entered["page"];
    let frets = setup(before, "frets", &[(6, pitch("D", 0, 2))]);
    let change = edit(before, 2, vec![frets.clone()]);
    let result = done(&mut host, change.clone());
    let dropped = &result["page"];
    assert_eq!(result["reply"]["revision"], "2");
    assert_eq!(result["reply"]["change"]["kind"], "edited");
    assert_note(note(dropped, 0, 0), 6, 0, 38, pitch("D", 0, 3));
    assert_eq!(note(dropped, 0, 0)["note"], note(before, 0, 0)["note"]);
    assert_eq!(cell(dropped, 0, 0)["value"], cell(before, 0, 0)["value"]);
    assert_eq!(dropped["caret"], before["caret"]);
    assert_eq!(dropped["staff"], before["staff"]);
    assert_eq!(dropped["voice"], before["voice"]);

    let undone = done(&mut host, submit(dropped, 3, json!({"do":"undo"})))["page"].clone();
    assert_eq!(undone["score"]["parts"], before["score"]["parts"]);
    assert_eq!(undone["score"]["revision"], "3");
    let replay = done(&mut host, change);
    assert_eq!(replay["reply"], result["reply"]);
    assert_eq!(&replay["page"], &undone);

    let pitches = setup(before, "pitches", &[(6, pitch("D", 0, 2))]);
    refused(
        &mut host,
        edit(before, 2, vec![pitches.clone()]),
        &undone,
        "operationConflict",
    );
    let stale = ok(&mut host, edit(before, 4, vec![pitches.clone()]));
    assert_eq!(stale["reply"], json!({"result":"stale","current":"3"}));
    assert_eq!(stale["page"], undone);

    let redone = done(&mut host, submit(&undone, 5, json!({"do":"redo"})));
    assert_eq!(redone["page"]["score"]["parts"], dropped["score"]["parts"]);
    let original = done(&mut host, submit(&redone["page"], 6, json!({"do":"undo"})));
    let kept = done(&mut host, edit(&original["page"], 7, vec![pitches]));
    let page = &kept["page"];
    assert_note(note(page, 0, 0), 6, 2, 40, pitch("E", 0, 3));
    assert_eq!(note(page, 0, 0)["note"], note(before, 0, 0)["note"]);
    assert_eq!(page["canRedo"], false);
    let unchanged = done(&mut host, edit(page, 8, vec![setup(page, "frets", &[])]));
    assert_eq!(unchanged["reply"]["change"], json!({"kind":"unchanged"}));
    assert_eq!(&unchanged["page"], page);
}

#[test]
fn checked_fingerings_are_explicit_and_can_name_notes_beyond_the_page() {
    let mut host = Host::default();
    let blank = open(&mut host, "electricGuitar6");
    let full = done(&mut host, edit(&blank, 1, vec![fret(&blank, 7, "2", 1, 0)]))["page"].clone();
    let tone = note(&full, 7, 2);
    let mut narrow = window();
    narrow["count"] = json!(1);
    let before = read(&mut host, &full, narrow.clone());
    let frets = setup(&before, "pitches", &[(1, pitch("F", 0, 4))]);
    let call = |op, retune| {
        let mut call = edit(&before, op, vec![retune]);
        call["page"] = narrow.clone();
        call
    };
    let offers = refused(&mut host, call(2, frets.clone()), &before, "retuneChoices");
    assert_eq!(
        offers["retuneChoices"],
        json!([{"note":tone["note"],"bar":8,"onset":"2","string":1,"pitch":pitch("E",0,4),
            "stops":[{"string":2,"fret":5},{"string":3,"fret":9},{"string":4,"fret":14},
                     {"string":5,"fret":19},{"string":6,"fret":24}]}])
    );
    let mut checked = frets.clone();
    checked["choices"] = json!([{"note":tone["note"],"string":2}]);
    for invalid in [
        json!([{"note":tone["note"],"string":1}]),
        json!([{"note":tone["note"],"string":0}]),
        json!([{"note":tone["note"],"string":10}]),
        json!([{"note":"s1n100","string":2}]),
        json!([{"note":tone["note"],"string":2},{"note":tone["note"],"string":3}]),
    ] {
        let mut bad = frets.clone();
        bad["choices"] = invalid;
        refused(&mut host, call(3, bad), &before, "invalidRetuneChoice");
    }
    let mut redundant = checked.clone();
    redundant["tuning"][0] = pitch("E", 0, 4);
    refused(
        &mut host,
        call(4, redundant),
        &before,
        "invalidRetuneChoice",
    );
    let mut wrong_policy = checked.clone();
    wrong_policy["preserve"] = json!("frets");
    refused(
        &mut host,
        call(5, wrong_policy),
        &before,
        "invalidRetuneChoice",
    );

    let committed = done(&mut host, call(6, checked))["page"].clone();
    assert_eq!(committed["score"]["measures"].as_array().unwrap().len(), 1);
    let wide = read(&mut host, &committed, window());
    assert_note(note(&wide, 7, 2), 2, 5, 64, pitch("E", 0, 5));
    assert_eq!(note(&wide, 7, 2)["note"], tone["note"]);
}

#[test]
fn impossible_pitches_chords_and_ties_leave_the_page_and_history_intact() {
    let mut host = Host::default();
    let blank = open(&mut host, "electricGuitar6");
    let entered = done(
        &mut host,
        edit(
            &blank,
            1,
            vec![
                fret(&blank, 0, "0", 1, 0),
                fret(&blank, 0, "1", 2, 5),
                fret(&blank, 0, "2", 6, 0),
            ],
        ),
    );
    let before = &entered["page"];
    let start = note(before, 0, 0);
    let end = note(before, 0, 1);
    let tied = done(
        &mut host,
        edit(
            before,
            2,
            vec![json!({"do":"setTie","from":start["note"],"to":end["note"],"enabled":true})],
        ),
    );
    let tie = &tied["page"];
    let raised = setup(tie, "frets", &[(1, pitch("F", 0, 4))]);
    refused(
        &mut host,
        edit(tie, 3, vec![raised]),
        tie,
        "tiePitchMismatch",
    );
    let raised = setup(
        tie,
        "pitches",
        &[(1, pitch("F", 0, 4)), (6, pitch("F", 0, 2))],
    );
    let refusal = refused(
        &mut host,
        edit(tie, 4, vec![raised]),
        tie,
        "noPlayableString",
    );
    assert!(refusal.get("retuneChoices").is_none());
    let mut held = setup(tie, "pitches", &[(1, pitch("F", 0, 4))]);
    held["choices"] = json!([{"note":start["note"],"string":2}]);
    let preserved = done(&mut host, edit(tie, 5, vec![held]));
    let page = &preserved["page"];
    assert_note(note(page, 0, 0), 2, 5, 64, pitch("E", 0, 5));
    assert_eq!(note(page, 0, 0)["tieTo"], end["note"]);
    assert_eq!(note(page, 0, 1)["tieFrom"], start["note"]);

    let blank = open(&mut host, "electricGuitar6");
    let entered = done(&mut host, edit(&blank, 1, vec![fret(&blank, 0, "0", 1, 0)]));
    let page = &entered["page"];
    let chord = done(
        &mut host,
        edit(
            page,
            2,
            vec![json!({
                "do":"addFret","event":cell(page,0,0)["event"],"stop":{"string":2,"fret":0}
            })],
        ),
    );
    let page = &chord["page"];
    let mut retune = setup(page, "pitches", &[(1, pitch("F", 0, 4))]);
    retune["choices"] = json!([{"note":note(page,0,0)["note"],"string":2}]);
    refused(
        &mut host,
        edit(page, 3, vec![retune]),
        page,
        "retuneStringConflict",
    );
    let retune = setup(page, "pitches", &[(1, pitch("F", 0, 4))]);
    let refusal = refused(
        &mut host,
        edit(page, 4, vec![retune]),
        page,
        "retuneChoices",
    );
    assert_eq!(refusal["retuneChoices"][0]["stops"][0]["string"], 3);
    assert_eq!(&read(&mut host, page, window()), page);
}

fn open_chord(host: &mut Host, strings: u8) -> Json {
    let blank = open(host, "electricGuitar6");
    let entered = done(host, edit(&blank, 1, vec![fret(&blank, 0, "0", 1, 0)]));
    let before = &entered["page"];
    let edits = (2..=strings)
        .map(|string| {
            json!({
                "do":"addFret","event":cell(before,0,0)["event"],
                "stop":{"string":string,"fret":0}
            })
        })
        .collect();
    done(host, edit(before, 2, edits))["page"].clone()
}

#[test]
fn one_alternate_string_cannot_play_two_pending_tones_at_once() {
    let mut host = Host::default();
    let chord = open_chord(&mut host, 2);
    let copied = done(&mut host, bars(&chord, 3, "copy", 1, false, false));
    let page = &copied["page"];
    let target = |fourth| {
        setup(
            page,
            "pitches",
            &[
                (1, pitch("F", 0, 4)),
                (2, pitch("F", 0, 4)),
                (3, pitch("E", 0, 3)),
                (4, fourth),
                (5, pitch("C", 0, 1)),
                (6, pitch("C", 0, 1)),
            ],
        )
    };
    let conflict = refused(
        &mut host,
        edit(page, 4, vec![target(pitch("C", 0, 1))]),
        page,
        "retuneStringConflict",
    );
    assert!(conflict.get("retuneChoices").is_none());

    let mut feasible = target(pitch("C", 0, 3));
    let choices = refused(
        &mut host,
        edit(page, 5, vec![feasible.clone()]),
        page,
        "retuneChoices",
    );
    let rows = choices["retuneChoices"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0]["stops"],
        json!([{"string":3,"fret":12},{"string":4,"fret":16}])
    );
    assert_eq!(
        rows[1]["stops"],
        json!([{"string":3,"fret":7},{"string":4,"fret":11}])
    );
    assert_eq!(read(&mut host, page, window()), *page);

    feasible["choices"] = json!([{"note":rows[0]["note"],"string":3}]);
    let remainder = refused(
        &mut host,
        edit(page, 6, vec![feasible.clone()]),
        page,
        "retuneChoices",
    );
    assert_eq!(remainder["retuneChoices"].as_array().unwrap().len(), 1);
    assert_eq!(remainder["retuneChoices"][0]["note"], rows[1]["note"]);
    assert_eq!(
        remainder["retuneChoices"][0]["stops"],
        json!([{"string":4,"fret":11}])
    );
    feasible["choices"] = json!([
        {"note":rows[0]["note"],"string":3}, {"note":rows[1]["note"],"string":4}
    ]);
    let moved = done(&mut host, edit(page, 7, vec![feasible]));
    let notes = &cell(&moved["page"], 0, 0)["notes"];
    assert_note(&notes[0], 3, 12, 64, pitch("E", 0, 5));
    assert_note(&notes[1], 4, 11, 59, pitch("B", 0, 4));
}

#[test]
fn remaining_choices_exclude_stops_required_by_another_pending_tone() {
    let mut host = Host::default();
    let page = open_chord(&mut host, 2);
    let mut target = setup(
        &page,
        "pitches",
        &[
            (1, pitch("F", 0, 4)),
            (2, pitch("F", 0, 4)),
            (3, pitch("E", 0, 3)),
            (4, pitch("C", 0, 4)),
            (5, pitch("C", 0, 1)),
            (6, pitch("C", 0, 1)),
        ],
    );
    let refusal = refused(
        &mut host,
        edit(&page, 3, vec![target.clone()]),
        &page,
        "retuneChoices",
    );
    let rows = refusal["retuneChoices"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["stops"], json!([{"string":4,"fret":4}]));
    assert_eq!(rows[1]["stops"], json!([{"string":3,"fret":7}]));
    target["choices"] = json!([{"note":rows[0]["note"],"string":3}]);
    let blocked = refused(
        &mut host,
        edit(&page, 4, vec![target]),
        &page,
        "retuneStringConflict",
    );
    assert!(blocked.get("retuneChoices").is_none());
}

#[test]
fn every_subset_of_pending_tones_needs_enough_distinct_strings() {
    let mut host = Host::default();
    let page = open_chord(&mut host, 3);
    for (fifth, sixth) in [
        (pitch("E", 0, 3), pitch("C", 0, 1)),
        (pitch("G", 1, 1), pitch("G", 1, 1)),
    ] {
        let target = setup(
            &page,
            "pitches",
            &[
                (1, pitch("F", 0, 4)),
                (2, pitch("F", 0, 4)),
                (3, pitch("F", 0, 4)),
                (4, pitch("E", 0, 3)),
                (5, fifth),
                (6, sixth),
            ],
        );
        let conflict = refused(
            &mut host,
            edit(&page, 3, vec![target]),
            &page,
            "retuneStringConflict",
        );
        assert!(conflict.get("retuneChoices").is_none());
    }
}

#[test]
fn open_pitch_limits_order_and_wire_shapes_hold_on_blank_electrics() {
    let mut host = Host::default();
    let blank = open(&mut host, "electricGuitar6");
    let retune = setup(
        &blank,
        "frets",
        &[
            (1, pitch("C", 0, -1)),
            (2, pitch("G", 0, 6)),
            (3, pitch("B", -1, 2)),
            (4, pitch("B", -1, 2)),
        ],
    );
    let valid = done(&mut host, edit(&blank, 1, vec![retune.clone()]));
    let page = &valid["page"];
    let strings = instrument(page)["strings"].as_array().unwrap();
    let midi = strings
        .iter()
        .map(|string| string["midi"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(midi, [0, 91, 46, 46, 45, 40]);
    assert_eq!(strings[2]["open"], pitch("B", -1, 2));
    assert_eq!(strings[3]["open"], pitch("B", -1, 2));
    let ladder = &page["score"]["parts"][0]["staves"][0]["bars"][0]["ladder"];
    assert_eq!(ladder[0]["pitch"], pitch("C", 0, 0));
    assert_eq!(
        ladder.as_array().unwrap().last().unwrap()["pitch"],
        pitch("G", 0, 9)
    );
    let played = done(
        &mut host,
        edit(
            page,
            2,
            vec![fret(page, 0, "0", 1, 0), fret(page, 0, "1", 2, 24)],
        ),
    );
    assert_note(note(&played["page"], 0, 0), 1, 0, 0, pitch("C", 0, 0));
    assert_note(note(&played["page"], 0, 1), 2, 24, 115, pitch("G", 0, 9));

    let blank = open(&mut host, "electricGuitar6");
    for invalid in [pitch("B", 0, -2), pitch("G", 1, 6), pitch("E", 2, 4)] {
        let retune = setup(&blank, "frets", &[(1, invalid)]);
        refused(
            &mut host,
            edit(&blank, 1, vec![retune]),
            &blank,
            "invalidRetunePitch",
        );
    }

    let mut retune = setup(&blank, "frets", &[]);
    retune["tuning"].as_array_mut().unwrap().pop().unwrap();
    refused(
        &mut host,
        edit(&blank, 1, vec![retune]),
        &blank,
        "invalidRetuneTuning",
    );
    let initial = setup(&blank, "frets", &[]);
    for (pointer, value) in [
        ("/preserve", json!("both")),
        ("/preserve", json!(0)),
        ("/tuning/0", json!(["E", 0, 4])),
        (
            "/tuning/0",
            json!({"step":"E","alteration":0,"octave":4,"midi":64}),
        ),
        ("/tuning/0/step", json!(0)),
        ("/choices", json!([["s1n1", 2]])),
        ("/choices", json!([{"note":"s1n1","string":2,"fret":5}])),
        (
            "/choices",
            json!(vec![json!({"note":"s1n1","string":2}); 257]),
        ),
    ] {
        let mut malformed = initial.clone();
        *malformed.pointer_mut(pointer).unwrap() = value;
        assert_eq!(
            answer(&mut host, edit(&blank, 1, vec![malformed]))["error"]["reason"],
            "badCall"
        );
    }
    for field in ["part", "tuning", "preserve", "choices"] {
        let mut missing = initial.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert_eq!(
            answer(&mut host, edit(&blank, 1, vec![missing]))["error"]["reason"],
            "badCall"
        );
    }
    let mut unknown = initial.clone();
    unknown["stringCount"] = json!(6);
    assert_eq!(
        answer(&mut host, edit(&blank, 1, vec![unknown]))["error"]["reason"],
        "badCall"
    );
    let mut foreign = initial.clone();
    foreign["part"] = json!("s1p1");
    refused(
        &mut host,
        edit(&blank, 1, vec![foreign]),
        &blank,
        "invalidRetunePart",
    );
    refused(
        &mut host,
        edit(&blank, 1, vec![initial, fret(&blank, 0, "0", 6, 0)]),
        &blank,
        "mixedRetuneEdits",
    );

    let guitar = open(&mut host, "guitar");
    let invalid = setup(&guitar, "frets", &[(6, pitch("D", 0, 2))]);
    refused(
        &mut host,
        edit(&guitar, 1, vec![invalid]),
        &guitar,
        "unsupportedRetuneInstrument",
    );

    let duo = open(&mut host, "guitarDuo");
    let mut inactive = setup(&duo, "frets", &[]);
    inactive["part"] = duo["score"]["parts"][1]["part"].clone();
    refused(
        &mut host,
        edit(&duo, 1, vec![inactive]),
        &duo,
        "invalidRetunePart",
    );
}

fn bars(
    page: &Json,
    op: u128,
    command: &str,
    number: usize,
    clipboard: bool,
    replace: bool,
) -> Json {
    let measure = &page["score"]["measures"][number - 1]["measure"];
    let endpoint = json!({"measure":measure,"number":number});
    let mut action =
        json!({"do":"bars","command":command,"from":endpoint,"to":endpoint,"replace":replace});
    if clipboard {
        action["clipboard"] = page["clipboard"]["token"].clone();
    }
    submit(page, op, action)
}

#[test]
fn the_signature_accidental_does_not_hide_reachable_low_and_high_f_naturals() {
    let mut host = Host::default();
    let blank = open(&mut host, "electricGuitar6");
    let retune = setup(
        &blank,
        "frets",
        &[(1, pitch("F", 0, 6)), (6, pitch("F", 0, -1))],
    );
    let changed = done(&mut host, edit(&blank, 1, vec![retune]));
    let page = &changed["page"];
    let bar = &page["score"]["parts"][0]["staves"][0]["bars"][0];
    assert_eq!(bar["writtenKey"], 1);
    let ladder = bar["ladder"].as_array().unwrap();
    let low = &ladder[0]["pitch"];
    let high = &ladder.last().unwrap()["pitch"];
    assert_eq!(*low, pitch("F", 0, 0));
    assert_eq!(*high, pitch("F", 0, 9));
    let entry = |onset, string, pitch| {
        json!({
            "do":"insertWritten",
            "at":{"staff":page["staff"],"voice":1,"measure":bar["measure"],"onset":onset},
            "value":{"base":"quarter","dots":0},"pitch":pitch,"string":string
        })
    };
    let played = done(
        &mut host,
        edit(page, 2, vec![entry("0", 6, low), entry("1", 1, high)]),
    );
    assert_note(note(&played["page"], 0, 0), 6, 0, 5, low.clone());
    assert_note(note(&played["page"], 0, 1), 1, 24, 113, high.clone());
}

#[test]
fn old_clipboard_cannot_overwrite_or_insert_under_a_changed_setup() {
    let mut host = Host::default();
    let blank = open(&mut host, "electricGuitar6");
    let initial =
        done(&mut host, edit(&blank, 1, vec![fret(&blank, 0, "0", 6, 0)]))["page"].clone();
    let copied = done(&mut host, bars(&initial, 2, "copy", 1, false, false))["page"].clone();
    let first = json!({
        "bar":{"measure":copied["score"]["measures"][0]["measure"],"number":1},
        "onset":"0","event":cell(&copied, 0, 0)["event"]
    });
    let beat_copy = submit(
        &copied,
        9,
        json!({"do":"beats","passage":{
            "command":"copy","previous":null,
            "range":{
                "part":copied["score"]["parts"][0]["part"],"staff":copied["staff"],
                "voice":1,"from":first,"to":first
            }
        }}),
    );
    let beat_clipboard = done(&mut host, beat_copy)["beatClipboard"].clone();
    assert!(beat_clipboard["token"].is_string());
    let retune = setup(&copied, "frets", &[(6, pitch("D", 0, 2))]);
    let changed = done(&mut host, edit(&copied, 3, vec![retune]))["page"].clone();
    assert_eq!(changed["clipboard"], copied["clipboard"]);
    let caret = json!({"measure":changed["score"]["measures"][1]["measure"],"onset":"2"});
    let mut request = window();
    request["staff"] = changed["staff"].clone();
    request["caret"] = caret.clone();
    let at_caret = read(&mut host, &changed, request);
    assert_eq!(
        at_caret["stops"][at_caret["caret"].as_u64().unwrap() as usize]["onset"],
        "2"
    );
    for (op, command, number, replace) in [
        (4, "paste", 1, true),
        (5, "paste", 2, false),
        (6, "pasteInsert", 1, false),
    ] {
        let mut paste = bars(&changed, op, command, number, true, replace);
        paste["page"]["caret"] = caret.clone();
        refused(&mut host, paste, &at_caret, "clipboardTuningChanged");
    }
    let undone = done(&mut host, submit(&changed, 7, json!({"do":"undo"})))["page"].clone();
    assert_eq!(undone["clipboard"], copied["clipboard"]);
    assert_eq!(undone["score"]["parts"], initial["score"]["parts"]);
    let pasted = done(&mut host, bars(&undone, 8, "paste", 2, true, false))["page"].clone();
    assert_note(note(&pasted, 1, 0), 6, 0, 40, pitch("E", 0, 3));
    assert_ne!(note(&pasted, 1, 0)["note"], note(&initial, 0, 0)["note"]);
    let beat_paste = submit(
        &pasted,
        10,
        json!({"do":"beats","passage":{
            "command":"paste","clipboard":beat_clipboard["token"],"replace":false,
            "at":{
                "part":pasted["score"]["parts"][0]["part"],"staff":pasted["staff"],"voice":1,
                "bar":{"measure":pasted["score"]["measures"][2]["measure"],"number":3},
                "onset":"0"
            }
        }}),
    );
    let beat_pasted = done(&mut host, beat_paste);
    assert_eq!(beat_pasted["beatClipboard"], beat_clipboard);
    assert_eq!(beat_pasted["page"]["clipboard"], copied["clipboard"]);
    assert_note(note(&beat_pasted["page"], 2, 0), 6, 0, 40, pitch("E", 0, 3));
}

#[test]
fn existing_string_conflicts_in_the_candidate_refuse_even_on_an_untouched_string() {
    let mut host = Host::default();
    let blank = open(&mut host, "electricGuitar6");
    let entered = done(&mut host, edit(&blank, 1, vec![fret(&blank, 0, "0", 1, 0)]));
    let before = &entered["page"];
    let conflict = done(
        &mut host,
        edit(
            before,
            2,
            vec![json!({
                "do":"addFret","event":cell(before,0,0)["event"],"stop":{"string":1,"fret":1}
            })],
        ),
    );
    let page = &conflict["page"];
    assert_eq!(cell(page, 0, 0)["notes"].as_array().unwrap().len(), 2);

    let drop_d = setup(page, "frets", &[(6, pitch("D", 0, 2))]);
    refused(
        &mut host,
        edit(page, 3, vec![drop_d]),
        page,
        "unplayableRetune",
    );
    for (op, policy) in [(4, "frets"), (5, "pitches")] {
        let no_op = done(&mut host, edit(page, op, vec![setup(page, policy, &[])]));
        assert_eq!(no_op["reply"]["change"], json!({"kind":"unchanged"}));
        assert_eq!(&no_op["page"], page);
    }
    let undone = done(&mut host, submit(page, 6, json!({"do":"undo"})));
    assert_eq!(undone["page"]["score"]["parts"], before["score"]["parts"]);
}

#[test]
fn choice_budget_counts_the_whole_basis_even_when_some_choices_are_supplied() {
    let mut host = Host::default();
    let blank = open(&mut host, "electricGuitar6");
    let entered = (0..8)
        .flat_map(|bar| ["0", "1", "2", "3"].map(|onset| fret(&blank, bar, onset, 1, 0)))
        .collect();
    let mut page = done(&mut host, edit(&blank, 1, entered))["page"].clone();
    for (op, count) in [(2, 8), (3, 16), (4, 32)] {
        let mut call = bars(&page, op, "duplicate", 1, false, false);
        call["intent"]["action"]["to"] = json!({
            "number":count,"measure":page["score"]["measures"][count - 1]["measure"]
        });
        call["page"]["count"] = json!(2 * count);
        page = done(&mut host, call)["page"].clone();
    }
    assert_eq!(page["score"]["measureCount"], 64);
    let narrow = read(&mut host, &page, window());
    let retune = setup(&narrow, "pitches", &[(1, pitch("F", 0, 4))]);
    let alternatives = refused(
        &mut host,
        edit(&narrow, 5, vec![retune.clone()]),
        &narrow,
        "retuneChoices",
    );
    let alternatives = alternatives["retuneChoices"].as_array().unwrap();
    assert_eq!(alternatives.len(), 256);
    assert_eq!(alternatives.last().unwrap()["bar"], 64);

    let inserted = done(&mut host, bars(&narrow, 6, "insertAfter", 1, false, false));
    let blank = read(&mut host, &inserted["page"], window());
    let entered =
        done(&mut host, edit(&blank, 7, vec![fret(&blank, 1, "0", 1, 0)]))["page"].clone();
    let mut partial = retune;
    partial["choices"] = json!([{"note":alternatives[0]["note"],"string":2}]);
    let refused = refused(
        &mut host,
        edit(&entered, 8, vec![partial]),
        &entered,
        "retuneChoiceLimit",
    );
    assert!(refused.get("retuneChoices").is_none());
}

#[cfg(unix)]
mod managed {
    use super::*;
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("tooloud-retune-{}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
        }

        fn host(&self, id: u8) -> Host {
            Host::preview(format!("87654321-89ab-4def-8123-456789abdb{id:02x}"))
                .unwrap()
                .with_preview_library(self.0.clone())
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
        ok(host, action)
    }

    fn reopen(host: &mut Host) -> (Json, Json) {
        let scratch = open(host, "guitar");
        let result = project(host, &scratch, json!({"action":"open","id":"1"}));
        (scratch, result)
    }

    fn save(host: &mut Host, page: &Json, op: u128) {
        let saved = project(
            host,
            page,
            json!({"action":"save","operation":format!("{op:032x}")}),
        );
        assert_eq!(saved["kind"], "saved");
        assert_eq!(saved["project"], json!({"id":"1","dirty":false}));
    }

    #[test]
    fn edited_electric_setup_survives_first_save_managed_edit_and_fresh_recovery() {
        let library = Library::new();
        let mut host = library.host(1);
        let blank = open(&mut host, "electricGuitar6");
        let entered = done(&mut host, edit(&blank, 1, vec![fret(&blank, 0, "0", 6, 0)]));
        let page = &entered["page"];
        let drop_d = setup(page, "frets", &[(6, pitch("D", 0, 2))]);
        let call = edit(page, 2, vec![drop_d]);
        let changed = done(&mut host, call.clone());
        save(&mut host, &changed["page"], 3);
        assert_eq!(done(&mut host, call)["reply"], changed["reply"]);
        drop(host);

        let mut host = library.host(2);
        let (_, opened) = reopen(&mut host);
        assert_eq!(opened["kind"], "opened");
        let page = &opened["page"];
        assert_note(note(page, 0, 0), 6, 0, 38, pitch("D", 0, 3));
        assert_eq!(page["canUndo"], false);
        let impossible = setup(page, "pitches", &[(6, pitch("E", 0, 2))]);
        refused(
            &mut host,
            edit(page, 4, vec![impossible]),
            page,
            "noPlayableString",
        );
        let changed_tuning = setup(page, "pitches", &[(6, pitch("C", 0, 2))]);
        let update = edit(page, 5, vec![changed_tuning]);
        let result = done(&mut host, update.clone());
        let tuned = &result["page"];
        assert_eq!(tuned["project"]["dirty"], true);
        assert_note(note(tuned, 0, 0), 6, 2, 38, pitch("D", 0, 3));
        let undone = done(&mut host, submit(tuned, 6, json!({"do":"undo"})));
        assert_eq!(undone["page"]["score"]["parts"], page["score"]["parts"]);
        assert_eq!(undone["page"]["project"]["dirty"], false);
        let replay = done(&mut host, update);
        assert_eq!(replay["reply"], result["reply"]);
        assert_eq!(replay["page"], undone["page"]);
        let redone = done(&mut host, submit(&undone["page"], 7, json!({"do":"redo"})));
        assert_eq!(redone["page"]["score"]["parts"], tuned["score"]["parts"]);
        drop(host);

        let mut host = library.host(3);
        let (scratch, offered) = reopen(&mut host);
        assert_eq!(offered["kind"], "recovery");
        let recovered = project(
            &mut host,
            &scratch,
            json!({"action":"recover","id":"1","token":offered["token"]}),
        );
        let page = &recovered["page"];
        assert_eq!(page["project"]["dirty"], true);
        assert_eq!(instrument(page)["strings"][5]["open"], pitch("C", 0, 2));
        assert_note(note(page, 0, 0), 6, 2, 38, pitch("D", 0, 3));
        save(&mut host, page, 8);
        drop(host);

        let mut host = library.host(4);
        let (_, opened) = reopen(&mut host);
        assert_eq!(opened["kind"], "opened");
        let page = &opened["page"];
        assert_eq!(page["project"]["dirty"], false);
        assert_eq!(instrument(page)["strings"][5]["open"], pitch("C", 0, 2));
        assert_note(note(page, 0, 0), 6, 2, 38, pitch("D", 0, 3));
    }
}
