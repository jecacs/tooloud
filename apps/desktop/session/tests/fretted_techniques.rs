use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

const MARKS: [&str; 6] = [
    "ghost",
    "naturalHarmonic",
    "artificialHarmonic",
    "tremoloEighth",
    "tremoloSixteenth",
    "tremoloThirtySecond",
];

fn wire(host: &mut Host, request: &Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn ok(host: &mut Host, request: &Json) -> Json {
    let reply = wire(host, request);
    assert!(reply.get("ok").is_some(), "{reply}");
    reply["ok"].clone()
}

fn done(host: &mut Host, request: &Json) -> Json {
    let result = ok(host, request);
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result
}

fn operation(id: u128) -> String {
    format!("{id:032x}")
}

fn quarter() -> Json {
    json!({"base":"quarter","dots":0})
}

fn window(voice: &Json) -> Json {
    json!({"first":1,"count":4,"voice":voice,"step":quarter()})
}

fn page_window(page: &Json) -> Json {
    let mut request = window(&page["voice"]);
    request["staff"] = page["staff"].clone();
    request
}

fn open(host: &mut Host, score: &str, tab: u128) -> Json {
    ok(
        host,
        &json!({"call":"open","score":score,"documentOperation":operation(tab),"page":window(&json!(1))}),
    )
}

fn read(host: &mut Host, page: &Json) -> Json {
    read_in(host, page, page_window(page))
}

fn read_in(host: &mut Host, page: &Json, window: Json) -> Json {
    ok(
        host,
        &json!({"call":"read","session":page["score"]["session"],"page":window}),
    )
}

fn submit(page: &Json, id: u128, action: Json) -> Json {
    json!({
        "call":"submit","page":page_window(page),
        "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":operation(id),"action":action}
    })
}

fn edit(page: &Json, id: u128, edits: Vec<Json>) -> Json {
    submit(page, id, json!({"do":"edit","edits":edits}))
}

fn apply(host: &mut Host, page: &Json, id: u128, changes: Vec<Json>) -> Json {
    done(host, &edit(page, id, changes))["page"].clone()
}

fn mark(note: &Json, kind: &str, enabled: bool) -> Json {
    json!({"do":"setArticulation","note":note["note"],"articulation":kind,"enabled":enabled})
}

fn bar(page: &Json, n: usize) -> Json {
    json!({"measure":page["score"]["measures"][n - 1]["measure"],"number":n})
}

fn put(page: &Json, number: usize, onset: &str, voice: u8, string: u8, fret: u8) -> Json {
    json!({
        "do":"insertFret",
        "at":{"staff":page["staff"],"voice":voice,"measure":bar(page,number)["measure"],"onset":onset},
        "value":quarter(),"stop":{"string":string,"fret":fret}
    })
}

fn cell<'a>(page: &'a Json, bar: usize, voice: u8, onset: &str) -> &'a Json {
    let staff = page["score"]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|part| part["staves"].as_array().unwrap())
        .find(|staff| staff["staff"] == page["staff"])
        .unwrap();
    staff["bars"][bar - 1]["voices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|lane| lane["voice"] == voice)
        .unwrap()["cells"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["onset"] == onset)
        .unwrap()
}

fn tone<'a>(page: &'a Json, bar: usize, voice: u8, onset: &str, string: u8) -> &'a Json {
    cell(page, bar, voice, onset)["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["stop"]["string"] == string)
        .unwrap()
}

fn refused(host: &mut Host, request: &Json, current: &Json, reason: &str) -> Json {
    let result = ok(host, request);
    assert_eq!(result["reply"]["result"], "refused", "{result}");
    let refusal = &result["reply"]["refusal"];
    assert_eq!(refusal["reason"], reason, "{result}");
    assert_eq!(&result["page"], current);
    assert_eq!(read(host, current), *current);
    refusal.clone()
}

fn beat_target(page: &Json, onset: &str) -> Json {
    json!({
        "part":page["score"]["parts"][0]["part"],"staff":page["staff"],
        "voice":page["voice"],"bar":bar(page,1),"onset":onset
    })
}

fn beat_range(page: &Json, onset: &str) -> Json {
    let voice = page["voice"].as_u64().unwrap() as u8;
    let endpoint =
        json!({"bar":bar(page,1),"onset":onset,"event":cell(page,1,voice,onset)["event"]});
    json!({
        "part":page["score"]["parts"][0]["part"],"staff":page["staff"],
        "voice":voice,"from":endpoint,"to":endpoint
    })
}

fn beats(page: &Json, id: u128, passage: Json) -> Json {
    submit(page, id, json!({"do":"beats","passage":passage}))
}

#[test]
fn strict_wire_keeps_the_single_tone_command_separate_from_passages() {
    let mut host = Host::default();
    let blank = open(&mut host, "guitar", 1);
    let page = apply(&mut host, &blank, 2, vec![put(&blank, 1, "0", 1, 1, 7)]);
    let note = tone(&page, 1, 1, "0", 1);
    let valid = mark(note, "naturalHarmonic", true);
    let mut invalid = vec![json!([
        "setArticulation",
        note["note"],
        "naturalHarmonic",
        true
    ])];
    for key in ["articulation", "enabled", "note"] {
        let mut missing = valid.clone();
        missing.as_object_mut().unwrap().remove(key);
        invalid.push(missing);
        let mut null = valid.clone();
        null[key] = Json::Null;
        invalid.push(null);
    }
    for (field, value) in [
        ("articulation", json!("NaturalHarmonic")),
        ("articulation", json!("natural_harmonic")),
        ("articulation", json!(5)),
        ("articulation", json!(["naturalHarmonic"])),
        ("articulation", json!({"naturalHarmonic":null})),
        ("enabled", json!(1)),
        ("harmonic", json!({"key":83,"touch":7})),
    ] {
        let mut row = valid.clone();
        row[field] = value;
        invalid.push(row);
    }
    for row in invalid {
        let result = wire(&mut host, &edit(&page, 3, vec![valid.clone(), row]));
        assert_eq!(result["error"]["reason"], "badCall", "{result}");
        assert_eq!(read(&mut host, &page), page);
    }
    let raw = edit(&page, 3, vec![valid.clone()]).to_string().replacen(
        r#""enabled":true"#,
        r#""enabled":true,"enabled":false"#,
        1,
    );
    let result: Json = serde_json::from_str(&host.answer(&raw)).unwrap();
    assert_eq!(result["error"]["reason"], "badCall");

    let range = beat_range(&page, "0");
    for kind in MARKS {
        for passage in [
            json!({"command":"technique","range":range,"technique":kind,"enabled":true}),
            json!({"command":"technique","range":range,"technique":kind,"enabled":false}),
            json!(["technique", range, kind, true]),
        ] {
            let result = wire(&mut host, &beats(&page, 3, passage));
            assert_eq!(result["error"]["reason"], "badCall", "{result}");
            assert_eq!(read(&mut host, &page), page);
        }
    }
    let old = done(
        &mut host,
        &beats(
            &page,
            3,
            json!({"command":"technique","range":range,"technique":"accent","enabled":true}),
        ),
    );
    assert_eq!(tone(&old["page"], 1, 1, "0", 1)["articulation"], "accent");
}

#[test]
fn one_harmonic_owns_its_unison_and_replay_cannot_revive_a_retired_tab() {
    let mut host = Host::default();
    let blank = open(&mut host, "guitar", 1);
    let page = apply(&mut host, &blank, 2, vec![put(&blank, 1, "0", 1, 1, 7)]);
    let event = cell(&page, 1, 1, "0")["event"].clone();
    let before = apply(
        &mut host,
        &page,
        3,
        vec![json!({"do":"addFret","event":event,"stop":{"string":2,"fret":12}})],
    );
    let first = tone(&before, 1, 1, "0", 1);
    let sibling = tone(&before, 1, 1, "0", 2);
    assert_eq!(first["midi"], sibling["midi"]);
    let request = edit(&before, 4, vec![mark(first, "naturalHarmonic", true)]);
    let result = done(&mut host, &request);
    let page = &result["page"];
    assert_eq!(result["reply"]["change"]["kind"], "edited");
    assert_eq!(result["reply"]["change"]["notes"], json!([]));
    assert_eq!(result["reply"]["change"]["events"], json!([]));
    assert_eq!(result["reply"]["operation"], operation(4));
    let mut expected = first.clone();
    expected["articulation"] = json!("naturalHarmonic");
    expected["harmonic"] = json!({"key":83,"touch":7});
    assert_eq!(*tone(page, 1, 1, "0", 1), expected);
    assert_eq!(tone(page, 1, 1, "0", 2), sibling);
    assert_eq!(cell(page, 1, 1, "0")["event"], event);
    assert_eq!(done(&mut host, &request), result);

    let wrong_clear = done(&mut host, &edit(page, 5, vec![mark(first, "ghost", false)]));
    assert_eq!(wrong_clear["reply"]["change"]["kind"], "unchanged");
    assert_eq!(wrong_clear["page"], *page);
    let stale = ok(
        &mut host,
        &edit(&before, 6, vec![mark(sibling, "ghost", true)]),
    );
    assert_eq!(
        stale["reply"],
        json!({"result":"stale","current":page["score"]["revision"]})
    );
    assert_eq!(stale["page"], *page);
    let undone = done(&mut host, &submit(page, 7, json!({"do":"undo"})))["page"].clone();
    assert_eq!(undone["score"]["parts"], before["score"]["parts"]);
    assert_eq!(done(&mut host, &request)["page"], undone);
    assert_eq!(done(&mut host, &request)["reply"], result["reply"]);
    refused(
        &mut host,
        &edit(&before, 4, vec![mark(sibling, "naturalHarmonic", true)]),
        &undone,
        "operationConflict",
    );
    let survivor = open(&mut host, "guitar", 8);
    let closed = ok(
        &mut host,
        &project(
            &undone,
            json!({"action":"closeProject","operation":operation(9),"discard":true}),
        ),
    );
    assert_eq!(closed["kind"], "closed");
    assert_eq!(
        wire(&mut host, &request)["error"]["reason"],
        "closedSession"
    );
    assert_eq!(
        wire(
            &mut host,
            &edit(&survivor, 10, vec![mark(first, "ghost", true)])
        )["error"]["reason"],
        "unknownName"
    );
    assert_eq!(read(&mut host, &survivor), survivor);
}

#[test]
fn note_authority_uses_the_visible_voice_and_real_string() {
    let mut host = Host::default();
    for (score, high_string, open_key) in [("electricGuitar7", 7, 35), ("electricGuitar9", 9, 25)] {
        let blank = open(&mut host, score, u128::from(high_string));
        let two = done(
            &mut host,
            &submit(
                &blank,
                100,
                json!({
                    "do":"addVoice","staff":blank["staff"],"voice":4
                }),
            ),
        )["page"]
            .clone();
        let authored = apply(
            &mut host,
            &two,
            101,
            vec![
                put(&two, 1, "0", 4, high_string, 7),
                put(&two, 1, "0", 1, 6, 1),
                put(&two, 2, "0", 4, high_string, 5),
            ],
        );
        assert_eq!(authored["voice"], 4);
        let high = tone(&authored, 1, 4, "0", high_string);
        let other_voice = read_in(&mut host, &authored, window(&json!(1)));
        assert_eq!(high["midi"], open_key + 7);
        refused(
            &mut host,
            &edit(&other_voice, 102, vec![mark(high, "naturalHarmonic", true)]),
            &other_voice,
            "articulationSourceUnavailable",
        );
        let mut outside_window = page_window(&authored);
        outside_window["first"] = json!(2);
        outside_window["count"] = json!(1);
        let mut hidden = edit(&authored, 102, vec![mark(high, "naturalHarmonic", true)]);
        hidden["page"] = outside_window;
        let result = ok(&mut host, &hidden);
        assert_eq!(
            result["reply"]["refusal"]["reason"],
            "articulationSourceUnavailable"
        );
        assert_eq!(read(&mut host, &authored), authored);
        let marked = apply(
            &mut host,
            &authored,
            102,
            vec![mark(high, "naturalHarmonic", true)],
        );
        assert_eq!(
            tone(&marked, 1, 4, "0", high_string)["harmonic"],
            json!({"key":open_key + 19,"touch":7})
        );
        assert_eq!(tone(&marked, 1, 1, "0", 6), tone(&authored, 1, 1, "0", 6));

        // Report mode keeps the original note and publishes a physical conflict.
        let collided = apply(
            &mut host,
            &marked,
            103,
            vec![json!({
                "do":"addFret","event":cell(&marked,1,1,"0")["event"],
                "stop":{"string":high_string,"fret":3}
            })],
        );
        for voice in [1, 4] {
            let collided_tone = tone(&collided, 1, voice, "0", high_string);
            assert!(
                collided_tone["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|entry| { entry == "One string cannot sound two notes at once." })
            );
        }
        let retained = tone(&collided, 1, 4, "0", high_string);
        assert_eq!(retained["note"], high["note"]);
        assert_eq!(retained["harmonic"], json!({"key":open_key + 19,"touch":7}));
        let restore = done(&mut host, &submit(&collided, 104, json!({"do":"undo"})));
        assert_eq!(restore["page"]["score"]["parts"], marked["score"]["parts"]);
    }
}

fn project(page: &Json, mut action: Json) -> Json {
    action["call"] = json!("project");
    action["session"] = page["score"]["session"].clone();
    action["revision"] = page["score"]["revision"].clone();
    action
}

#[test]
fn rhythm_and_conflicts_refuse_whole_batches_without_changing_history() {
    let mut host = Host::default();
    let blank = open(&mut host, "guitar", 1);
    let at = apply(
        &mut host,
        &blank,
        2,
        vec![
            put(&blank, 1, "0", 1, 1, 7),
            put(&blank, 1, "1", 1, 1, 7),
            put(&blank, 1, "2", 1, 1, 6),
        ],
    );
    let first = tone(&at, 1, 1, "0", 1);
    let second = tone(&at, 1, 1, "1", 1);
    let third = tone(&at, 1, 1, "2", 1);
    let event = cell(&at, 1, 1, "0")["event"].clone();
    assert_eq!(first["tieCandidate"], second["note"]);
    refused(
        &mut host,
        &edit(
            &at,
            3,
            vec![
                mark(second, "ghost", true),
                mark(third, "naturalHarmonic", true),
            ],
        ),
        &at,
        "invalidArticulationTarget",
    );
    let tie = json!({"do":"setTie","from":first["note"],"to":second["note"],"enabled":true});
    let tied = apply(&mut host, &at, 3, vec![tie.clone()]);
    for note in [first, second] {
        refused(
            &mut host,
            &edit(&tied, 4, vec![mark(note, "ghost", true)]),
            &tied,
            "techniqueTieEndpoint",
        );
    }

    let free = done(&mut host, &submit(&tied, 4, json!({"do":"undo"})))["page"].clone();
    let marked = apply(
        &mut host,
        &free,
        5,
        vec![mark(first, "tremoloEighth", true)],
    );
    assert!(tone(&marked, 1, 1, "0", 1).get("tieCandidate").is_none());
    refused(
        &mut host,
        &edit(&marked, 6, vec![tie]),
        &marked,
        "techniqueTieEndpoint",
    );
    let length = json!({"do":"changeDuration","event":event,"value":{"base":"eighth","dots":0}});
    refused(
        &mut host,
        &edit(
            &marked,
            6,
            vec![mark(second, "ghost", true), length.clone()],
        ),
        &marked,
        "tremoloPickingTooShort",
    );
    for other in [
        mark(first, "dead", true),
        json!({"do":"setPalmMute","note":first["note"],"enabled":true}),
        json!({"do":"setLetRing","note":first["note"],"enabled":true}),
        json!({"do":"setVibrato","note":first["note"],"vibrato":"slight"}),
    ] {
        refused(
            &mut host,
            &edit(&marked, 6, vec![other]),
            &marked,
            "conflictingFrettedMarks",
        );
    }
    let tremolo_bar = json!({"do":"setTremoloBarVibrato","event":event,"vibrato":"wide"});
    refused(
        &mut host,
        &edit(&marked, 6, vec![tremolo_bar.clone()]),
        &marked,
        "tremoloBarVibratoTarget",
    );
    let dead = apply(
        &mut host,
        &marked,
        6,
        vec![
            mark(first, "tremoloEighth", false),
            mark(first, "dead", true),
        ],
    );
    refused(
        &mut host,
        &edit(&dead, 7, vec![mark(first, "ghost", true)]),
        &dead,
        "conflictingFrettedMarks",
    );
    let bar_marked = apply(
        &mut host,
        &dead,
        7,
        vec![mark(first, "dead", false), tremolo_bar],
    );
    refused(
        &mut host,
        &edit(&bar_marked, 8, vec![mark(first, "ghost", true)]),
        &bar_marked,
        "tremoloBarVibratoTarget",
    );
    let short = apply(
        &mut host,
        &bar_marked,
        8,
        vec![
            json!({"do":"setTremoloBarVibrato","event":event,"vibrato":"off"}),
            length,
        ],
    );
    refused(
        &mut host,
        &edit(&short, 9, vec![mark(first, "tremoloEighth", true)]),
        &short,
        "tremoloPickingTooShort",
    );
}

fn pitch(step: &str, alteration: i8, octave: i8) -> Json {
    json!({"step":step,"alteration":alteration,"octave":octave})
}

fn retune(page: &Json, preserve: &str, changes: &[(usize, Json)]) -> Json {
    let mut tuning: Vec<_> = page["score"]["parts"][0]["instrument"]["strings"]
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

#[test]
fn retune_excludes_same_base_different_partial_and_requires_the_valid_alternate() {
    let mut host = Host::default();
    let blank = open(&mut host, "electricGuitar6", 1);
    let page = apply(&mut host, &blank, 2, vec![put(&blank, 1, "0", 1, 1, 5)]);
    let stopped = tone(&page, 1, 1, "0", 1);
    let marked = apply(
        &mut host,
        &page,
        3,
        vec![mark(stopped, "naturalHarmonic", true)],
    );
    assert_eq!(
        tone(&marked, 1, 1, "0", 1)["harmonic"],
        json!({"key":88,"touch":5})
    );
    let lower = &[(1, pitch("D", 0, 4))];
    let wrong = retune(&marked, "pitches", lower);
    refused(
        &mut host,
        &edit(&marked, 4, vec![wrong]),
        &marked,
        "harmonicKeyChanged",
    );
    let kept = apply(&mut host, &marked, 4, vec![retune(&marked, "frets", lower)]);
    assert_eq!(tone(&kept, 1, 1, "0", 1)["midi"], 67);
    assert_eq!(
        tone(&kept, 1, 1, "0", 1)["harmonic"],
        json!({"key":86,"touch":5})
    );

    let blank = open(&mut host, "electricGuitar6", 5);
    let page = apply(&mut host, &blank, 6, vec![put(&blank, 1, "0", 1, 1, 12)]);
    let stopped = tone(&page, 1, 1, "0", 1);
    let marked = apply(
        &mut host,
        &page,
        7,
        vec![mark(stopped, "naturalHarmonic", true)],
    );
    let mut alternate = retune(
        &marked,
        "pitches",
        &[(1, pitch("D", 1, 4)), (2, pitch("A", 0, 3))],
    );
    let refusal = refused(
        &mut host,
        &edit(&marked, 8, vec![alternate.clone()]),
        &marked,
        "retuneChoices",
    );
    let offer = &refusal["retuneChoices"][0];
    assert_eq!(offer["note"], stopped["note"]);
    assert_eq!(offer["stops"], json!([{"string":2,"fret":19}]));
    for string in [1, 3] {
        alternate["choices"] = json!([{"note":stopped["note"],"string":string}]);
        refused(
            &mut host,
            &edit(&marked, 8, vec![alternate.clone()]),
            &marked,
            "invalidRetuneChoice",
        );
    }
    alternate["choices"] = json!([{"note":stopped["note"],"string":2}]);
    let moved = apply(&mut host, &marked, 8, vec![alternate]);
    let tone = tone(&moved, 1, 1, "0", 2);
    assert_eq!(tone["note"], stopped["note"]);
    assert_eq!(tone["written"], stopped["written"]);
    assert_eq!(tone["sounding"], stopped["sounding"]);
    assert_eq!(tone["midi"], 76);
    assert_eq!(tone["stop"], json!({"string":2,"fret":19}));
    assert_eq!(tone["harmonic"], json!({"key":76,"touch":19}));
}

#[test]
fn staff_refret_and_capo_recheck_the_mark_instead_of_stripping_it() {
    let mut host = Host::default();
    let blank = open(&mut host, "guitar", 1);
    let page = apply(&mut host, &blank, 2, vec![put(&blank, 1, "0", 1, 1, 10)]);
    let base = tone(&page, 1, 1, "0", 1);
    let marked = apply(
        &mut host,
        &page,
        3,
        vec![mark(base, "artificialHarmonic", true)],
    );
    assert_eq!(
        tone(&marked, 1, 1, "0", 1)["harmonic"],
        json!({"key":86,"touch":22})
    );
    let capo = json!({"do":"setCapo","part":marked["score"]["parts"][0]["part"],"capo":2,
        "preserve":"frets","choices":[]});
    refused(
        &mut host,
        &edit(&marked, 4, vec![capo]),
        &marked,
        "invalidArticulationTarget",
    );
    let staff_pitch = |p| json!({"do":"changePitch","note":base["note"],"pitch":p,"string":1});
    refused(
        &mut host,
        &edit(&marked, 4, vec![staff_pitch(pitch("E", -1, 6))]),
        &marked,
        "invalidArticulationTarget",
    );
    let written = pitch("B", 1, 5);
    let changed = apply(&mut host, &marked, 4, vec![staff_pitch(written.clone())]);
    let changed = tone(&changed, 1, 1, "0", 1);
    assert_eq!(changed["note"], base["note"]);
    assert_eq!(changed["written"], written);
    assert_eq!(changed["stop"], json!({"string":1,"fret":8}));
    assert_eq!(changed["midi"], 72);
    assert_eq!(changed["harmonic"], json!({"key":84,"touch":20}));
}

#[test]
fn pasted_harmonics_need_a_fitting_touch_and_acquire_fresh_note_names() {
    let mut host = Host::default();
    let blank = open(&mut host, "electricGuitar6", 1);
    let page = apply(&mut host, &blank, 2, vec![put(&blank, 1, "0", 1, 1, 11)]);
    let source = apply(
        &mut host,
        &page,
        3,
        vec![mark(tone(&page, 1, 1, "0", 1), "artificialHarmonic", true)],
    );
    let before = tone(&source, 1, 1, "0", 1);
    assert_eq!(before["harmonic"], json!({"key":87,"touch":23}));
    let copy = beats(
        &source,
        4,
        json!({"command":"copy","range":beat_range(&source,"0"),"previous":null}),
    );
    let copied = done(&mut host, &copy);
    let token = &copied["beatClipboard"]["token"];
    let paste = |target, at, id| {
        beats(
            target,
            id,
            json!({"command":"paste","at":beat_target(target,at),
        "clipboard":token,"replace":false}),
        )
    };

    let short = open(&mut host, "guitar", 5);
    let rejected = refused(
        &mut host,
        &paste(&short, "0", 6),
        &short,
        "invalidArticulationTarget",
    );
    assert_eq!(rejected["choices"], json!([]));
    let after = done(&mut host, &paste(&source, "2", 7))["page"].clone();
    let pasted = tone(&after, 1, 1, "2", 1);
    assert_ne!(before["note"], pasted["note"]);
    let mut expected = before.clone();
    expected["note"] = pasted["note"].clone();
    assert_eq!(*pasted, expected);
    let range = bar(&after, 1);
    let doubled = done(
        &mut host,
        &submit(
            &after,
            8,
            json!({"do":"bars","command":"duplicate",
        "from":range,"to":range}),
        ),
    )["page"]
        .clone();
    let duplicate = tone(&doubled, 2, 1, "2", 1);
    assert_ne!(duplicate["note"], pasted["note"]);
    assert_eq!(duplicate["harmonic"], pasted["harmonic"]);
}

#[cfg(unix)]
mod managed {
    use super::*;
    use std::{
        fs,
        os::unix::fs::DirBuilderExt,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    struct Sandbox {
        root: PathBuf,
        projects: PathBuf,
        exports: PathBuf,
    }

    impl Sandbox {
        fn new() -> Self {
            static NEXT_ROOT: AtomicU64 = AtomicU64::new(1);
            let root = loop {
                let serial = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
                let dir = std::env::temp_dir().join(format!(
                    "too-loud-techniques-{}-{serial}",
                    std::process::id()
                ));
                match fs::DirBuilder::new().mode(0o700).create(&dir) {
                    Ok(()) => break dir,
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                    Err(error) => panic!("create private techniques test folder: {error}"),
                }
            };
            let projects = root.join("projects");
            let exports = root.join("exports");
            for dir in [&projects, &exports] {
                fs::DirBuilder::new().mode(0o700).create(dir).unwrap();
            }
            Self {
                root,
                projects,
                exports,
            }
        }

        fn host(&self, id: u8) -> Host {
            self.ungranted_host(id)
                .with_preview_exports(self.exports.clone())
        }

        fn ungranted_host(&self, id: u8) -> Host {
            Host::preview(format!("12345678-4321-4321-8765-123456789a{id:02x}"))
                .unwrap()
                .with_preview_library(self.projects.clone())
        }

        fn empty_exports(&self) {
            assert_eq!(fs::read_dir(&self.exports).unwrap().count(), 0);
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.root).unwrap();
        }
    }

    fn save(host: &mut Host, page: &Json, id: u128) -> Json {
        let saved = ok(
            host,
            &project(page, json!({"action":"save","operation":operation(id)})),
        );
        assert_eq!(saved["kind"], "saved");
        saved
    }

    fn comparison(host: &mut Host, page: &Json, head: &Json, before: &Json, after: &Json) -> Json {
        ok(
            host,
            &project(
                page,
                json!({
                    "action":"compareVersions","head":head,"before":before,"after":after
                }),
            ),
        )
    }

    #[test]
    fn historical_facts_and_recovery_follow_their_own_saved_setup() {
        let space = Sandbox::new();
        let mut host = space.host(1);
        let blank = open(&mut host, "electricGuitar6", 1);
        let unmarked = apply(&mut host, &blank, 2, vec![put(&blank, 1, "0", 1, 1, 7)]);
        let first = save(&mut host, &unmarked, 3)["version"].clone();
        let adopted = read(&mut host, &unmarked);
        let base = tone(&adopted, 1, 1, "0", 1);
        let harmonic = apply(
            &mut host,
            &adopted,
            4,
            vec![mark(base, "naturalHarmonic", true)],
        );
        let second = save(&mut host, &harmonic, 5)["version"].clone();
        let harmonic = read(&mut host, &harmonic);
        let retuned = apply(
            &mut host,
            &harmonic,
            6,
            vec![retune(&harmonic, "frets", &[(1, pitch("D", 0, 4))])],
        );
        let third = save(&mut host, &retuned, 7)["version"].clone();
        let page = read(&mut host, &retuned);

        let compare = comparison(&mut host, &page, &third, &first, &second);
        assert_eq!(compare["unchanged"], false);
        assert_eq!(compare["notes"]["changed"], 1);
        let facts = &compare["notes"]["sample"][0];
        assert!(facts["before"].get("articulation").is_none());
        assert!(facts["before"].get("harmonic").is_none());
        assert_eq!(facts["before"]["midi"], 71);
        assert_eq!(facts["after"]["articulation"], "naturalHarmonic");
        assert_eq!(facts["after"]["harmonic"], json!({"key":83,"touch":7}));
        assert_eq!(facts["before"]["written"], facts["after"]["written"]);
        assert_eq!(facts["before"]["stop"], facts["after"]["stop"]);
        assert_eq!(facts["before"]["midi"], facts["after"]["midi"]);
        let shifted = comparison(&mut host, &page, &third, &second, &third);
        let shifted = &shifted["notes"]["sample"][0];
        assert_eq!(shifted["before"]["harmonic"], json!({"key":83,"touch":7}));
        assert_eq!(shifted["after"]["harmonic"], json!({"key":81,"touch":7}));
        assert_eq!(read(&mut host, &page), page);

        let later_edit = edit(
            &page,
            8,
            vec![
                mark(base, "naturalHarmonic", false),
                mark(base, "tremoloThirtySecond", true),
            ],
        );
        let dirty = done(&mut host, &later_edit)["page"].clone();
        assert_eq!(dirty["project"]["dirty"], true);
        let restore = project(
            &dirty,
            json!({"action":"restoreVersion","id":"1","operation":operation(9),
            "source":second,"head":third,"page":page_window(&dirty)}),
        );
        let restored = ok(&mut host, &restore);
        assert_eq!(restored["kind"], "restored");
        assert_eq!(restored["reply"]["change"]["kind"], "edited");
        let restored_note = tone(&restored["page"], 1, 1, "0", 1);
        assert_eq!(restored_note["note"], base["note"]);
        assert_eq!(restored_note["harmonic"], json!({"key":83,"touch":7}));
        let reverted = done(
            &mut host,
            &submit(&restored["page"], 10, json!({"do":"undo"})),
        )["page"]
            .clone();
        assert_eq!(reverted["score"]["parts"], dirty["score"]["parts"]);
        assert_eq!(reverted["canRedo"], true);
        assert_eq!(ok(&mut host, &restore)["page"], reverted);
        assert_eq!(ok(&mut host, &restore)["reply"], restored["reply"]);
        drop(host);

        let mut fresh = space.host(2);
        let launcher = open(&mut fresh, "guitar", 11);
        let opened = ok(
            &mut fresh,
            &project(&launcher, json!({"action":"open","id":"1"})),
        );
        assert_eq!(opened["kind"], "recovery");
        assert_eq!(opened["hasSaved"], true);
        let recovered = ok(
            &mut fresh,
            &project(
                &launcher,
                json!({
                    "action":"recover","id":"1","token":opened["token"]
                }),
            ),
        )["page"]
            .clone();
        assert_eq!(recovered["project"]["dirty"], true);
        assert_eq!(recovered["canUndo"], false);
        assert_eq!(recovered["canRedo"], false);
        assert_eq!(
            tone(&recovered, 1, 1, "0", 1)["articulation"],
            "tremoloThirtySecond"
        );
        assert!(tone(&recovered, 1, 1, "0", 1).get("harmonic").is_none());
        assert_eq!(tone(&recovered, 1, 1, "0", 1)["midi"], 69);
        let versions = ok(
            &mut fresh,
            &project(&recovered, json!({"action":"listVersions"})),
        );
        assert_eq!(versions["versions"], json!([first, second, third]));
        let rate_version = save(&mut fresh, &recovered, 12)["version"].clone();
        let after_save = read(&mut fresh, &recovered);
        let rate_cmp = comparison(
            &mut fresh,
            &after_save,
            &rate_version,
            &third,
            &rate_version,
        );
        let rate_facts = &rate_cmp["notes"]["sample"][0];
        assert_eq!(rate_facts["after"]["articulation"], "tremoloThirtySecond");
        assert!(rate_facts["after"].get("harmonic").is_none());
        space.empty_exports();
    }

    fn export(page: &Json, id: u128, format: &str) -> Json {
        json!({"call":"scoreExport","session":page["score"]["session"],
            "revision":page["score"]["revision"],"operation":operation(id),
            "format":format,"stem":"Fretted exercise","action":{"do":"review"}})
    }

    #[test]
    fn export_counts_written_marks_and_an_edit_cannot_grant_a_file_write() {
        let space = Sandbox::new();
        let mut host = space.host(3);
        let blank = open(&mut host, "guitar", 1);
        let two = done(
            &mut host,
            &submit(
                &blank,
                2,
                json!({
                    "do":"addVoice","staff":blank["staff"],"voice":4
                }),
            ),
        )["page"]
            .clone();
        let page = apply(
            &mut host,
            &two,
            3,
            vec![
                put(&two, 1, "0", 4, 1, 7),
                put(&two, 1, "1", 4, 1, 5),
                put(&two, 1, "2", 4, 1, 3),
                put(&two, 1, "3", 4, 1, 5),
                put(&two, 2, "0", 1, 1, 5),
                put(&two, 2, "1", 1, 1, 7),
            ],
        );
        let mut prior = export(&page, 4, "midi");
        let review = ok(&mut host, &prior);
        assert_eq!(review["kind"], "ready", "{review}");
        prior["action"] = json!({"do":"write","review":review["review"]});
        let authored = apply(
            &mut host,
            &page,
            5,
            vec![
                mark(tone(&page, 1, 4, "0", 1), "ghost", true),
                mark(tone(&page, 1, 4, "1", 1), "naturalHarmonic", true),
                mark(tone(&page, 1, 4, "2", 1), "artificialHarmonic", true),
                mark(tone(&page, 1, 4, "3", 1), "tremoloEighth", true),
            ],
        );
        assert_eq!(ok(&mut host, &prior)["kind"], "stale");
        let voice1 = read_in(&mut host, &authored, window(&json!(1)));
        let marked = apply(
            &mut host,
            &voice1,
            6,
            vec![
                mark(tone(&voice1, 2, 1, "0", 1), "ghost", true),
                mark(tone(&voice1, 2, 1, "1", 1), "tremoloSixteenth", true),
            ],
        );
        for (id, format) in [(7, "midi"), (8, "musicXml")] {
            let mut request = export(&marked, id, format);
            let blocked = ok(&mut host, &request);
            assert_eq!(blocked["kind"], "blocked", "{blocked}");
            assert!(blocked.get("review").is_none());
            let issues = blocked["issues"].as_array().unwrap();
            assert_eq!(issues.len(), 4);
            for (issue, (code, count)) in issues.iter().zip([
                ("artificialHarmonic", 1),
                ("ghost", 2),
                ("naturalHarmonic", 1),
                ("tremoloPicking", 2),
            ]) {
                assert_eq!(issue["code"], code);
                assert_eq!(issue["count"], count);
                assert_eq!(issue["part"], 1);
                assert_eq!(issue["bar"], 1);
                assert_eq!(issue["voice"], 4);
            }
            request["action"] = json!({"do":"write","review":review["review"]});
            assert_eq!(ok(&mut host, &request), blocked);
            space.empty_exports();
        }
        let clear_voice1 =
            done(&mut host, &submit(&marked, 9, json!({"do":"undo"})))["page"].clone();
        let cleared =
            done(&mut host, &submit(&clear_voice1, 10, json!({"do":"undo"})))["page"].clone();
        assert_eq!(cleared["score"]["parts"], page["score"]["parts"]);
        assert_eq!(
            ok(&mut host, &export(&cleared, 11, "musicXml"))["kind"],
            "ready"
        );

        let mut ungranted = space.ungranted_host(4);
        let new = open(&mut ungranted, "guitar", 1);
        let note = apply(&mut ungranted, &new, 2, vec![put(&new, 1, "0", 1, 1, 5)]);
        let ghost = apply(
            &mut ungranted,
            &note,
            3,
            vec![mark(tone(&note, 1, 1, "0", 1), "ghost", true)],
        );
        let unmarked = apply(
            &mut ungranted,
            &ghost,
            4,
            vec![mark(tone(&ghost, 1, 1, "0", 1), "ghost", false)],
        );
        let authorization = ok(&mut ungranted, &export(&unmarked, 5, "midi"));
        assert_eq!(authorization["kind"], "unavailable");
        space.empty_exports();
    }
}
