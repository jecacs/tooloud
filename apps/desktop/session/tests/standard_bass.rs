use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn answer(host: &mut Host, request: Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn ok(host: &mut Host, request: Json) -> Json {
    let answer = answer(host, request);
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn window() -> Json {
    json!({"first":1,"count":8,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host, score: &str) -> Json {
    ok(host, json!({"call":"open","score":score,"page":window()}))
}

fn pitch(step: &str, alteration: i8, octave: i8) -> Json {
    json!({"step":step,"alteration":alteration,"octave":octave})
}

fn part(page: &Json, index: usize) -> &Json {
    &page["score"]["parts"][index]
}

fn bar(page: &Json, index: usize, number: usize) -> &Json {
    &part(page, index)["staves"][0]["bars"][number - 1]
}

#[test]
fn opens_one_blank_bass_staff_at_neutral_key_in_common_time() {
    let mut host = Host::default();
    let page = open(&mut host, "bass4");
    let score = &page["score"];
    assert_eq!(score["parts"].as_array().unwrap().len(), 1);
    assert_eq!(score["measureCount"], 8);
    assert_eq!(part(&page, 0)["staves"].as_array().unwrap().len(), 1);
    assert_eq!(part(&page, 0)["staves"][0]["staff"], page["staff"]);
    assert_eq!(page["voice"], 1);
    assert_eq!(page["canUndo"], false);
    assert_eq!(
        part(&page, 0)["instrument"],
        json!({
            "kind":"fretted", "capo":0, "highestFret":20, "standardBass":true,
            "strings":[
                {"string":1, "midi":43, "open":pitch("G", 0, 2)},
                {"string":2, "midi":38, "open":pitch("D", 0, 2)},
                {"string":3, "midi":33, "open":pitch("A", 0, 1)},
                {"string":4, "midi":28, "open":pitch("E", 0, 1)}
            ]
        })
    );
    for number in 1..=8 {
        let measure = &score["measures"][number - 1];
        assert_eq!(measure["meter"], json!({"beats":4,"unit":4}));
        let projection = bar(&page, 0, number);
        assert_eq!(projection["clef"], "bassOctaveDown");
        assert_eq!(projection["writtenKey"], 0);
        let voices = projection["voices"].as_array().unwrap();
        assert_eq!(voices.len(), 1);
        assert!(
            voices[0]["cells"]
                .as_array()
                .unwrap()
                .iter()
                .all(|cell| cell["kind"] == "space")
        );
    }
    let preview = answer(
        &mut host,
        json!({"call":"preview","session":score["session"],"revision":score["revision"],"rate":48000}),
    );
    assert_eq!(preview["error"]["reason"], "previewEmpty");
}

fn at(page: &Json, number: usize) -> Json {
    json!({"measure":page["score"]["measures"][number - 1]["measure"],"number":number})
}

fn submit(page: &Json, id: u128, number: usize, action: Json) -> Json {
    let mut request = window();
    request["staff"] = page["staff"].clone();
    request["voice"] = page["voice"].clone();
    request["caret"] = json!({"measure":at(page, number)["measure"],"onset":"0"});
    json!({"call":"submit","page":request,"intent":{
        "session":page["score"]["session"],"expected":page["score"]["revision"],
        "operation":format!("{id:032x}"),"action":action
    }})
}

fn edit(page: &Json, id: u128, number: usize, edits: Vec<Json>) -> Json {
    submit(page, id, number, json!({"do":"edit","edits":edits}))
}

fn done(host: &mut Host, request: Json) -> Json {
    let result = ok(host, request);
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result["page"].clone()
}

fn refused(host: &mut Host, page: &Json, request: Json, reason: &str) -> Json {
    let result = ok(host, request);
    assert_eq!(result["reply"]["result"], "refused", "{result}");
    assert_eq!(result["reply"]["refusal"]["reason"], reason, "{result}");
    for key in ["score", "staff", "voice", "canUndo", "canRedo"] {
        assert_eq!(result["page"][key], page[key]);
    }
    result["reply"]["refusal"].clone()
}

fn insert(page: &Json, number: usize, onset: &str) -> Json {
    json!({"at":{
        "staff":page["staff"],"voice":page["voice"],"measure":at(page, number)["measure"],"onset":onset
    },"value":{"base":"quarter","dots":0}})
}

fn fret(page: &Json, number: usize, onset: &str, string: u8, fret: u8) -> Json {
    let mut note = insert(page, number, onset);
    note["do"] = json!("insertFret");
    note["stop"] = json!({"string":string,"fret":fret});
    note
}

fn written(page: &Json, number: usize, onset: &str, pitch: &Json, string: Option<u8>) -> Json {
    let mut note = insert(page, number, onset);
    note["do"] = json!("insertWritten");
    note["pitch"] = pitch.clone();
    note["string"] = json!(string);
    note
}

fn tones(page: &Json, part: usize, number: usize) -> Vec<&Json> {
    bar(page, part, number)["voices"][0]["cells"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|cell| cell["notes"].as_array())
        .flatten()
        .collect()
}

fn clef(page: &Json, number: usize, name: &str) -> Json {
    json!({"do":"setClef","staff":page["staff"],"at":at(page, number),"clef":name})
}

fn key(page: &Json, number: usize, fifths: i8) -> Json {
    json!({"do":"setWrittenKey","staff":page["staff"],"at":at(page, number),"fifths":fifths})
}

fn sounding_midi(written: &Json) -> i64 {
    let semitones = match written["step"].as_str().unwrap() {
        "C" => 0,
        "D" => 2,
        "E" => 4,
        "F" => 5,
        "G" => 7,
        "A" => 9,
        "B" => 11,
        step => panic!("unexpected step {step}"),
    };
    12 * written["octave"].as_i64().unwrap() + semitones + written["alteration"].as_i64().unwrap()
}

#[test]
fn ladder_boundaries_are_playable_in_all_keys_and_clefs() {
    let clefs = [
        ("bassOctaveDown", 0),
        ("bass", 0),
        ("trebleOctaveDown", -12),
        ("treble", -12),
        ("alto", -6),
        ("tenor", -4),
    ];
    for (name, shift) in clefs {
        let mut host = Host::default();
        let mut page = open(&mut host, "bass4");
        if name != "bassOctaveDown" {
            page = done(&mut host, edit(&page, 1, 2, vec![clef(&page, 2, name)]));
        }
        for fifths in -7..=7 {
            let id = (fifths + 8) as u128 * 10;
            page = done(&mut host, edit(&page, id, 2, vec![key(&page, 2, fifths)]));
            let projection = bar(&page, 0, 2);
            assert_eq!(projection["clef"], name);
            assert_eq!(projection["writtenKey"], fifths);
            let ladder = projection["ladder"].as_array().unwrap();
            assert!(
                ladder
                    .iter()
                    .all(|row| (28..=63).contains(&sounding_midi(&row["pitch"]))),
                "{name}, key {fifths}"
            );
            let low = &ladder[0];
            let high = ladder.last().unwrap();
            assert_eq!(low["place"], shift + if fifths == -7 { -1 } else { -2 });
            assert_eq!(high["place"], shift + if fifths < 0 { 19 } else { 18 });
            let low_key = if fifths >= 6 { 29 } else { 28 };
            let high_key = if (0..=3).contains(&fifths) { 62 } else { 63 };
            let notes = vec![
                written(&page, 2, "0", &low["pitch"], Some(4)),
                written(&page, 2, "1", &high["pitch"], Some(1)),
                written(&page, 2, "2", &pitch("E", 0, 2), Some(4)),
                written(&page, 2, "3", &pitch("D", 1, 5), Some(1)),
            ];
            let entered = done(&mut host, edit(&page, id + 1, 2, notes));
            let tones = tones(&entered, 0, 2);
            assert_eq!(
                tones
                    .iter()
                    .map(|note| note["midi"].as_i64().unwrap())
                    .collect::<Vec<_>>(),
                [low_key, high_key, 28, 63],
                "{name}, key {fifths}"
            );
            assert_eq!(tones[2]["stop"], json!({"string":4,"fret":0}));
            assert_eq!(tones[3]["stop"], json!({"string":1,"fret":20}));
            page = done(&mut host, submit(&entered, id + 2, 2, json!({"do":"undo"})));
        }
    }
}

#[test]
fn four_open_stops_and_both_top_spellings_sound_at_the_written_octave_down() {
    let mut host = Host::default();
    let page = open(&mut host, "bass4");
    let mut notes = Vec::new();
    for (onset, string) in [("0", 4), ("1", 3), ("2", 2), ("3", 1)] {
        notes.push(fret(&page, 1, onset, string, 0));
    }
    notes.push(fret(&page, 2, "0", 1, 20));
    notes.push(written(&page, 2, "1", &pitch("E", -1, 5), Some(1)));
    let effective = done(&mut host, edit(&page, 1, 1, notes));
    for (tone, (step, octave)) in
        tones(&effective, 0, 1)
            .into_iter()
            .zip([("E", 2), ("A", 2), ("D", 3), ("G", 3)])
    {
        assert_eq!(tone["written"], pitch(step, 0, octave));
    }
    let top = tones(&effective, 0, 2);
    assert_eq!(top[0]["written"], pitch("D", 1, 5));
    assert_eq!(top[1]["written"], pitch("E", -1, 5));
    for tone in top {
        assert_eq!(tone["midi"], 63);
        assert_eq!(tone["stop"], json!({"string":1,"fret":20}));
    }
    let score = &effective["score"];
    let preview = ok(
        &mut host,
        json!({"call":"preview","session":score["session"],"revision":score["revision"],"rate":48000}),
    );
    assert_eq!(preview["endFrame"], 768_000);
    let stops: Vec<_> = preview["holds"]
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
        .collect();
    assert_eq!(
        stops,
        [
            (28, 0, 24000),
            (33, 24000, 48000),
            (38, 48000, 72000),
            (43, 72000, 96000),
            (63, 96000, 120000),
            (63, 120000, 144000)
        ]
    );
    let choice = written(&effective, 2, "2", &pitch("A", 0, 2), None);
    let result = refused(
        &mut host,
        &effective,
        edit(&effective, 2, 2, vec![choice]),
        "chooseString",
    );
    assert_eq!(
        result["choices"],
        json!([{"string":3,"fret":0},{"string":4,"fret":5}])
    );
}

fn choose_part(host: &mut Host, page: &Json, index: usize) -> Json {
    let mut request = window();
    request["staff"] = part(page, index)["staves"][0]["staff"].clone();
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":request}),
    )
}

fn add(page: &Json, index: usize, preset: &str) -> Json {
    json!({"do":"addGuitar","part":part(page, index)["part"],"preset":preset})
}

fn capo(page: &Json, index: usize) -> Json {
    json!({"do":"setCapo","part":part(page, index)["part"],"capo":2,"preserve":"frets","choices":[]})
}

fn retune(page: &Json, index: usize, low: Json) -> Json {
    let mut tuning: Vec<_> = part(page, index)["instrument"]["strings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|string| string["open"].clone())
        .collect();
    *tuning.last_mut().unwrap() = low;
    json!({"do":"retuneElectric","part":part(page, index)["part"],"tuning":tuning,
        "preserve":"frets","choices":[]})
}

#[test]
fn added_bass_inherits_its_own_clef_and_keeps_guitar_setup_rights_separate() {
    let mut host = Host::default();
    let guitar = open(&mut host, "electricGuitar9");
    let add_bass = submit(&guitar, 1, 1, add(&guitar, 0, "bass4"));
    let mixed = done(&mut host, add_bass.clone());
    assert_eq!(done(&mut host, add_bass), mixed);
    assert_eq!(part(&mixed, 0), part(&guitar, 0));
    assert_eq!(part(&mixed, 1)["staves"][0]["staff"], mixed["staff"]);
    assert_eq!(mixed["voice"], 1);
    assert_eq!(bar(&mixed, 1, 1)["clef"], "bassOctaveDown");
    assert_eq!(bar(&mixed, 1, 1)["writtenKey"], 0);
    assert!(bar(&mixed, 1, 1).get("explicitClef").is_none());
    assert!(bar(&mixed, 1, 1).get("explicitKey").is_none());

    for action in [capo(&mixed, 1), retune(&mixed, 1, pitch("D", 0, 1))] {
        refused(
            &mut host,
            &mixed,
            edit(&mixed, 2, 1, vec![action]),
            "unsupportedRetuneInstrument",
        );
    }
    for (stop, reason) in [
        (fret(&mixed, 1, "0", 5, 0), "stringNotOnInstrument"),
        (fret(&mixed, 1, "0", 4, 21), "fretOutOfRange"),
        (
            written(&mixed, 1, "0", &pitch("E", -1, 2), Some(4)),
            "noPlayableString",
        ),
        (
            written(&mixed, 1, "0", &pitch("E", 0, 5), Some(1)),
            "noPlayableString",
        ),
    ] {
        refused(&mut host, &mixed, edit(&mixed, 2, 1, vec![stop]), reason);
    }

    let music = done(
        &mut host,
        edit(&mixed, 2, 2, vec![fret(&mixed, 2, "0", 4, 0)]),
    );
    let changed = done(
        &mut host,
        edit(&music, 3, 2, vec![clef(&music, 2, "treble")]),
    );
    assert_eq!(bar(&changed, 1, 2)["clef"], "treble");
    assert_eq!(bar(&changed, 1, 2)["inheritedClef"], "bassOctaveDown");
    assert_eq!(bar(&changed, 1, 3)["clef"], "treble");
    let flat = done(&mut host, edit(&changed, 4, 2, vec![key(&changed, 2, -2)]));
    assert_eq!(bar(&flat, 1, 2)["inheritedKey"], 0);
    let mut remove = json!({"do":"removeClef","staff":flat["staff"],"at":at(&flat, 2)});
    let inherited = done(&mut host, edit(&flat, 5, 2, vec![remove.clone()]));
    assert_eq!(bar(&inherited, 1, 2)["clef"], "bassOctaveDown");
    assert!(bar(&inherited, 1, 2).get("explicitClef").is_none());
    remove["do"] = json!("removeWrittenKey");
    let neutral = done(&mut host, edit(&inherited, 6, 2, vec![remove]));
    assert_eq!(bar(&neutral, 1, 2)["writtenKey"], 0);
    assert_eq!(tones(&neutral, 1, 2), tones(&music, 1, 2));
    let bass = part(&neutral, 1).clone();

    let selected = choose_part(&mut host, &neutral, 0);
    let retuned = done(
        &mut host,
        edit(
            &selected,
            7,
            1,
            vec![retune(&selected, 0, pitch("C", 0, 1))],
        ),
    );
    assert_eq!(part(&retuned, 0)["instrument"]["strings"][8]["midi"], 24);
    let capoed = done(&mut host, edit(&retuned, 8, 1, vec![capo(&retuned, 0)]));
    assert_eq!(part(&capoed, 0)["instrument"]["capo"], 2);
    assert_eq!(part(&capoed, 1), &bass);
}

fn bars(page: &Json, verb: &str, from: usize, to: usize) -> Json {
    json!({"do":"bars","command":verb,"from":at(page, from),"to":at(page, to)})
}

#[test]
fn structure_refusals_on_an_active_bass_name_the_track_and_staff() {
    let mut host = Host::default();
    let bass = open(&mut host, "bass4");
    let mixed = done(&mut host, submit(&bass, 1, 1, add(&bass, 0, "guitar")));
    let bass = choose_part(&mut host, &mixed, 0);
    let bass = done(
        &mut host,
        edit(&bass, 2, 1, vec![fret(&bass, 1, "0", 4, 0)]),
    );
    assert_eq!(tones(&bass, 0, 1)[0]["midi"], 28);
    let other = part(&bass, 1);
    for action in [
        add(&bass, 1, "bass4"),
        json!({"do":"movePart","part":other["part"],"direction":"up"}),
        json!({"do":"deletePart","part":other["part"],"confirmed":true}),
        json!({"do":"addVoice","staff":other["staves"][0]["staff"],"voice":4}),
    ] {
        let error = refused(
            &mut host,
            &bass,
            submit(&bass, 3, 1, action),
            "invalidStructureTarget",
        );
        assert_eq!(
            error["message"],
            "Select the active track and staff before editing its structure."
        );
    }
}

#[test]
fn mixed_tracks_share_whole_bars_and_repeat_occurrences() {
    let mut host = Host::default();
    let guitar = open(&mut host, "guitar");
    let guitar = done(
        &mut host,
        edit(&guitar, 1, 1, vec![fret(&guitar, 1, "0", 6, 0)]),
    );
    let mixed = done(&mut host, submit(&guitar, 2, 1, add(&guitar, 0, "bass4")));
    let mixed = done(
        &mut host,
        edit(&mixed, 3, 1, vec![fret(&mixed, 1, "0", 4, 0)]),
    );
    let mixed = done(
        &mut host,
        submit(
            &mixed,
            4,
            1,
            json!({"do":"addVoice","staff":mixed["staff"],"voice":4}),
        ),
    );
    assert_eq!(mixed["voice"], 4);
    let meters = json!({"do":"setMeter","staff":mixed["staff"],"at":at(&mixed, 1),"meter":{"beats":3,"unit":4}});
    let resized = done(&mut host, edit(&mixed, 5, 1, vec![meters]));
    let copied = done(
        &mut host,
        submit(&resized, 6, 1, bars(&resized, "copy", 1, 1)),
    );
    let mut paste = bars(&copied, "pasteInsert", 2, 2);
    paste["clipboard"] = copied["clipboard"]["token"].clone();
    let inserted = done(&mut host, submit(&copied, 7, 2, paste));
    assert_eq!(inserted["score"]["measureCount"], 9);
    assert_eq!(
        inserted["score"]["measures"][1]["meter"],
        json!({"beats":3,"unit":4})
    );
    for (index, midi) in [(0, 40), (1, 28)] {
        let source = tones(&inserted, index, 1);
        let copy = tones(&inserted, index, 2);
        assert_eq!(source[0]["midi"], midi);
        assert_eq!(copy[0]["midi"], midi);
        assert_ne!(copy[0]["note"], source[0]["note"]);
    }
    let selected = choose_part(&mut host, &inserted, 0);
    let changed = done(&mut host, edit(&selected, 8, 3, vec![capo(&selected, 0)]));
    let mut bad_paste = bars(&changed, "pasteInsert", 3, 3);
    bad_paste["clipboard"] = copied["clipboard"]["token"].clone();
    refused(
        &mut host,
        &changed,
        submit(&changed, 9, 3, bad_paste),
        "clipboardTuningChanged",
    );
    let undid = done(&mut host, submit(&changed, 9, 3, json!({"do":"undo"})));
    let bass = choose_part(&mut host, &undid, 1);
    assert_eq!(bass["score"]["repeatEditing"], true);
    let alternate = json!({"kind":"alternate","start":1,"first":2,"second":3,"last":3});
    let repeated = done(
        &mut host,
        edit(
            &bass,
            10,
            1,
            vec![
                json!({"do":"setRepeatSection","staff":bass["staff"],"at":at(&bass, 1),"section":alternate}),
            ],
        ),
    );
    assert_eq!(repeated["score"]["repeatSections"], json!([alternate]));
    assert_eq!(repeated["score"]["repeatEditing"], true);
    let preview = ok(
        &mut host,
        json!({"call":"preview","session":repeated["score"]["session"],"revision":repeated["score"]["revision"],"rate":48000}),
    );
    let attacks: Vec<_> = preview["holds"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|hold| hold["part"] == part(&repeated, 1)["part"])
        .map(|hold| {
            (
                hold["key"].as_u64().unwrap(),
                hold["start"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(attacks, [(28, 0), (28, 72000), (28, 144000)]);
    refused(
        &mut host,
        &repeated,
        submit(&repeated, 11, 1, add(&repeated, 1, "bass4")),
        "unsupportedGuitarStructure",
    );
    refused(
        &mut host,
        &repeated,
        submit(&repeated, 11, 1, bars(&repeated, "copy", 1, 1)),
        "barRepeatsUnsupported",
    );
}

#[test]
fn more_than_one_bass_uses_the_same_eight_track_limit_and_history() {
    let mut host = Host::default();
    let mut page = open(&mut host, "bass4");
    let first = part(&page, 0)["part"].clone();
    refused(
        &mut host,
        &page,
        submit(
            &page,
            1,
            1,
            json!({"do":"deletePart","part":first,"confirmed":true}),
        ),
        "lastGuitarPart",
    );
    for index in 0..7 {
        page = done(
            &mut host,
            submit(&page, index as u128 + 1, 1, add(&page, index, "bass4")),
        );
        assert_eq!(page["score"]["parts"].as_array().unwrap().len(), index + 2);
        assert_eq!(page["staff"], part(&page, index + 1)["staves"][0]["staff"]);
        assert_eq!(page["voice"], 1);
    }
    refused(
        &mut host,
        &page,
        submit(&page, 8, 1, add(&page, 7, "guitar")),
        "guitarPartLimit",
    );
    let last = part(&page, 7)["part"].clone();
    let moved = done(
        &mut host,
        submit(
            &page,
            8,
            1,
            json!({"do":"movePart","part":last,"direction":"up"}),
        ),
    );
    assert_eq!(part(&moved, 6)["part"], last);
    assert_eq!(part(&moved, 0)["part"], first);
    let moved = choose_part(&mut host, &moved, 6);
    refused(
        &mut host,
        &moved,
        submit(
            &moved,
            9,
            1,
            json!({"do":"deletePart","part":last,"confirmed":false}),
        ),
        "deletePartConfirmationRequired",
    );
    let deleted = done(
        &mut host,
        submit(
            &moved,
            9,
            1,
            json!({"do":"deletePart","part":last,"confirmed":true}),
        ),
    );
    assert_eq!(deleted["score"]["parts"].as_array().unwrap().len(), 7);
    let restored = done(&mut host, submit(&deleted, 10, 1, json!({"do":"undo"})));
    assert_eq!(part(&restored, 6)["part"], last);
    assert_eq!(part(&restored, 6)["instrument"]["standardBass"], true);
}

#[test]
fn a_bass_transition_and_rest_keep_their_identity_in_mixed_meter_practice() {
    let mut host = Host::default();
    let page = open(&mut host, "bass4");
    let meter = json!({"do":"setMeter","staff":page["staff"],"at":at(&page, 2),"meter":{"beats":6,"unit":8}});
    let meters = done(&mut host, edit(&page, 1, 2, vec![meter]));
    let mut target = fret(&meters, 1, "1", 4, 3);
    target["value"]["base"] = json!("eighth");
    let mut rest = insert(&meters, 1, "3/2");
    rest["do"] = json!("insertRest");
    rest["value"]["base"] = json!("eighth");
    let notes = vec![
        fret(&meters, 1, "0", 4, 0),
        target,
        rest,
        fret(&meters, 2, "0", 1, 0),
    ];
    let entered = done(&mut host, edit(&meters, 2, 1, notes));
    let notes = tones(&entered, 0, 1);
    let source = &notes[0]["note"];
    let target = &notes[1]["note"];
    let change = json!({"do":"changeFret","note":target,"stop":{"string":4,"fret":5}});
    let changed = done(&mut host, edit(&entered, 3, 1, vec![change]));
    assert_eq!(tones(&changed, 0, 1)[1]["note"], *target);
    assert_eq!(tones(&changed, 0, 1)[1]["written"], pitch("A", 0, 2));
    let transition = json!({"do":"setTransition","from":source,"to":target,"kind":"shiftSlide"});
    let marked = done(&mut host, edit(&changed, 4, 1, vec![transition]));
    assert_eq!(
        tones(&marked, 0, 1)[0]["transitionTo"],
        json!({"note":target,"kind":"shiftSlide"})
    );
    let cells = bar(&marked, 0, 1)["voices"][0]["cells"].as_array().unwrap();
    assert!(
        cells
            .iter()
            .any(|cell| cell["kind"] == "rest" && cell["onset"] == "3/2")
    );
    let plan = ok(
        &mut host,
        json!({
            "call":"preview","session":marked["score"]["session"],"revision":marked["score"]["revision"],
            "rate":48000,"practice":{"percent":50,"startBar":1,"throughBar":2}
        }),
    );
    assert_eq!(plan["bars"][0]["end"], 192_000);
    assert_eq!(plan["bars"][1]["end"], 336_000);
    let holds = plan["holds"].as_array().unwrap();
    assert_eq!(holds.len(), 3);
    for (hold, (midi, start, end)) in
        holds
            .iter()
            .zip([(28, 0, 48000), (33, 48000, 72000), (43, 192000, 240000)])
    {
        assert_eq!(hold["key"], midi);
        assert_eq!(hold["start"], start);
        assert_eq!(hold["end"], end);
    }
    assert_eq!(holds[0]["transition"], json!({"kind":"shiftSlide","to":1}));
}

#[cfg(unix)]
mod saved_fixture {
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    use librecompose_project_core::{
        Alteration, Capo, Clef, ClefChange, Fret, InstrumentAssignment, LocalOffset, Measure,
        MeasureId, MeasurePosition, OperationId, Part, PartId, Project, ProjectId, Score,
        SpelledPitch, Staff, StaffId, Step, TimeSignature, Timeline, Transposition, Tuning, Voice,
        VoiceNumber,
    };
    use librecompose_project_io::{SaveStart, Writer};

    use super::*;

    struct Library(PathBuf);

    impl Library {
        fn new() -> Self {
            let root =
                std::env::temp_dir().join(format!("tooloud-bass-session-{}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
            Self(root)
        }

        fn saved_part(&self, id: u128, tuning: Tuning, transpose: Transposition, explicit: bool) {
            let measure = MeasureId::new(1).unwrap();
            let staff = |id| {
                let voice = Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap();
                Staff::new(StaffId::new(id).unwrap(), [voice]).unwrap()
            };
            let standard_guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
            let first = Part::new(PartId::new(1).unwrap(), standard_guitar, [staff(1)]).unwrap();
            let instrument = InstrumentAssignment::fretted_instrument(
                tuning,
                Fret::new(20),
                Capo::NONE,
                transpose,
            )
            .unwrap();
            let mut second_staff = staff(2);
            if explicit {
                let opening = MeasurePosition::new(measure, LocalOffset::ZERO);
                second_staff = second_staff
                    .with_clefs([ClefChange::new(opening, Clef::Tenor)])
                    .unwrap();
            }
            let second = Part::new(PartId::new(2).unwrap(), instrument, [second_staff]).unwrap();
            let project = Project::new(
                ProjectId::new(id).unwrap(),
                Timeline::new([Measure::with_time_signature(
                    measure,
                    TimeSignature::COMMON_TIME,
                )])
                .unwrap(),
                Some(Score::new([first, second]).unwrap()),
            )
            .unwrap();
            let path = self.0.join(id.to_string());
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            let mut writer = Writer::create(path, project, &[]).unwrap();
            let request = writer.save_request(OperationId::new(1).unwrap()).unwrap();
            let SaveStart::Captured(ticket) = writer.begin_save(&request).unwrap() else {
                panic!("initial save");
            };
            writer.finish_save_and_close(&ticket).unwrap();
        }

        fn open(&self, id: usize) -> (Host, Json) {
            let mut host = Host::preview(format!("01234567-89ab-4def-8123-456789abcd{id:02x}"))
                .unwrap()
                .with_preview_library(self.0.clone());
            let scratch = open(&mut host, "guitar");
            let result = ok(
                &mut host,
                json!({"call":"project","action":"open","id":id.to_string(),
                "session":scratch["score"]["session"],"revision":scratch["score"]["revision"]}),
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

    #[test]
    fn stored_generic_setup_uses_exact_spelling_and_both_transpose_components() {
        let library = Library::new();
        let standard = Tuning::standard_bass();
        let mut enharmonic = standard.open_strings().to_vec();
        enharmonic[3] = SpelledPitch::new(Step::F, Alteration::Flat, 1).unwrap();
        let wrong_spelling = Tuning::new(enharmonic).unwrap();
        for (id, tuning, transpose, expected_bass, expected_clef) in [
            (
                1,
                standard.clone(),
                Transposition::OCTAVE_DOWN,
                true,
                "tenor",
            ),
            (
                2,
                standard.clone(),
                Transposition::new(-6, -12),
                false,
                "trebleOctaveDown",
            ),
            (
                3,
                standard,
                Transposition::new(-7, -11),
                false,
                "trebleOctaveDown",
            ),
            (
                4,
                wrong_spelling,
                Transposition::OCTAVE_DOWN,
                false,
                "trebleOctaveDown",
            ),
        ] {
            library.saved_part(id as u128, tuning, transpose, expected_bass);
            let (mut host, page) = library.open(id);
            let instrument = &part(&page, 1)["instrument"];
            assert_eq!(
                instrument.get("standardBass"),
                expected_bass.then_some(&Json::Bool(true))
            );
            assert_eq!(instrument["strings"][3]["midi"], 28);
            assert_eq!(bar(&page, 1, 1)["clef"], expected_clef);
            assert_eq!(
                page["score"].get("repeatEditing"),
                expected_bass.then_some(&Json::Bool(true))
            );
            let addition = submit(&page, 2, 1, add(&page, 0, "bass4"));
            if expected_bass {
                let appended = done(&mut host, addition);
                assert_eq!(bar(&appended, 1, 1)["clef"], "tenor");
                assert_eq!(bar(&appended, 2, 1)["clef"], "bassOctaveDown");
                let landed = choose_part(&mut host, &appended, 1);
                let remove = json!({"do":"removeClef","staff":landed["staff"],"at":at(&landed,1)});
                refused(
                    &mut host,
                    &landed,
                    edit(&landed, 3, 1, vec![remove]),
                    "noRemovableBarMark",
                );
            } else {
                refused(&mut host, &page, addition, "unsupportedGuitarStructure");
                refused(
                    &mut host,
                    &page,
                    submit(&page, 2, 1, bars(&page, "copy", 1, 1)),
                    "unsupportedBarScore",
                );
            }
        }
    }
}
