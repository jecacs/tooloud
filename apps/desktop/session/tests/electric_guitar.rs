use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

const TUNING: [u8; 9] = [64, 59, 55, 50, 45, 40, 35, 30, 25];

fn answer(host: &mut Host, call: Json) -> Json {
    serde_json::from_str(&host.answer(&call.to_string())).unwrap()
}

fn ok(host: &mut Host, call: Json) -> Json {
    let result = answer(host, call);
    assert!(result.get("ok").is_some(), "{result}");
    result["ok"].clone()
}

fn window() -> Json {
    json!({
        "first": 1, "count": 8, "voice": 1, "step": {"base":"quarter","dots":0},
        "caret": {"number":1,"onset":"first"}
    })
}

fn open(choice: &str) -> Json {
    json!({"call":"open","score":choice,"page":window()})
}

fn read(host: &mut Host, page: &Json) -> Json {
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":window()}),
    )
}

fn instrument(page: &Json) -> &Json {
    &page["score"]["parts"][0]["instrument"]
}

fn bars(page: &Json) -> &[Json] {
    page["score"]["parts"][0]["staves"][0]["bars"]
        .as_array()
        .unwrap()
}

fn cells(bar: &Json) -> &[Json] {
    bar["voices"][0]["cells"].as_array().unwrap()
}

fn notes(page: &Json, bar: usize) -> Vec<&Json> {
    cells(&bars(page)[bar])
        .iter()
        .filter(|cell| cell["kind"] == "notes")
        .map(|cell| {
            assert_eq!(cell["notes"].as_array().unwrap().len(), 1);
            &cell["notes"][0]
        })
        .collect()
}

fn submit(page: &Json, operation: u128, action: Json) -> Json {
    json!({
        "call":"submit","page":window(),
        "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":format!("{operation:032x}"),"action":action}
    })
}

fn edit(page: &Json, operation: u128, edits: Vec<Json>) -> Json {
    submit(page, operation, json!({"do":"edit","edits":edits}))
}

fn insert(page: &Json, onset: &str, string: u8) -> Json {
    json!({
        "do":"insertFret","at":{"staff":page["staff"],"voice":1,
            "measure":bars(page)[0]["measure"],"onset":onset},
        "value":{"base":"quarter","dots":0}, "stop":{"string":string,"fret":0}
    })
}

fn done(host: &mut Host, call: Json) -> Json {
    let result = ok(host, call);
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result["page"].clone()
}

fn check_blank(page: &Json, count: usize, electric: bool) {
    let score = &page["score"];
    assert_eq!(score["measureCount"], 8);
    assert_eq!(score["parts"].as_array().unwrap().len(), 1);
    assert_eq!(score["parts"][0]["staves"].as_array().unwrap().len(), 1);
    for measure in score["measures"].as_array().unwrap() {
        assert_eq!(measure["meter"], json!({"beats":4,"unit":4}));
    }
    let instrument = instrument(page);
    assert_eq!(instrument["kind"], "fretted");
    assert_eq!(instrument["capo"], 0);
    assert_eq!(instrument["highestFret"], if electric { 24 } else { 22 });
    assert_eq!(
        instrument.get("electricGuitar"),
        electric.then_some(&Json::Bool(true))
    );
    let strings = instrument["strings"].as_array().unwrap();
    assert_eq!(strings.len(), count);
    for (index, (string, midi)) in strings.iter().zip(TUNING).enumerate() {
        assert_eq!(string["string"], index + 1);
        assert_eq!(string["midi"], midi);
    }
    assert_eq!(bars(page).len(), 8);
    for bar in bars(page) {
        assert_eq!(bar["clef"], "trebleOctaveDown");
        assert_eq!(bar["writtenKey"], 1);
        if count == 9 {
            assert_eq!(
                bar["ladder"][0]["pitch"],
                json!({"step":"C","alteration":0,"octave":2})
            );
        }
        assert!(cells(bar).iter().all(|cell| cell["kind"] == "space"));
    }
    assert_eq!(page["canUndo"], false);
}

#[test]
fn rejects_a_tenth_string_choice_without_replacing_the_ordinary_score() {
    let mut host = Host::default();
    let blank = ok(&mut host, open("guitar"));
    check_blank(&blank, 6, false);
    let edited = done(&mut host, edit(&blank, 1, vec![insert(&blank, "0", 6)]));
    let refused = answer(&mut host, open("electricGuitar10"));
    assert_eq!(refused["error"]["reason"], "badCall");
    assert_eq!(read(&mut host, &edited), edited);
    let piano = ok(&mut host, open("piano"));
    assert_eq!(instrument(&piano), &json!({"kind":"pitched"}));
    let percussion = ok(&mut host, open("percussion"));
    assert_eq!(instrument(&percussion), &json!({"kind":"percussion"}));
}

#[test]
fn all_four_choices_open_blank_guitars_with_their_own_string_count() {
    let mut host = Host::default();
    for (count, midi) in (6..=9).zip([40, 35, 30, 25]) {
        let blank = ok(&mut host, open(&format!("electricGuitar{count}")));
        check_blank(&blank, usize::from(count), true);
        let played = done(&mut host, edit(&blank, 1, vec![insert(&blank, "0", count)]));
        assert_eq!(notes(&played, 0)[0]["midi"], midi);
        let mut fret_23 = insert(&played, "1", 1);
        fret_23["stop"]["fret"] = json!(23);
        let mut fret_24 = insert(&played, "2", count);
        fret_24["stop"]["fret"] = json!(24);
        let higher = done(&mut host, edit(&played, 2, vec![fret_23, fret_24]));
        let notes = notes(&higher, 0);
        assert_eq!(notes[1]["midi"], 87);
        assert_eq!(notes[2]["midi"], midi + 24);
        if count == 9 {
            assert_eq!(
                notes[2]["sounding"],
                json!({"step":"C","alteration":1,"octave":3})
            );
            assert_eq!(
                notes[2]["written"],
                json!({"step":"C","alteration":1,"octave":4})
            );
        }
        let mut fret_25 = insert(&higher, "3", count);
        fret_25["stop"]["fret"] = json!(25);
        let refused = ok(&mut host, edit(&higher, 3, vec![fret_25]));
        assert_eq!(refused["reply"]["refusal"]["reason"], "fretOutOfRange");
        assert_eq!(refused["page"], higher);
    }
}

#[test]
fn the_electric_neck_reaches_fret_24_and_the_generic_neck_does_not() {
    let mut host = Host::default();
    let generic = ok(&mut host, open("guitar"));
    let mut entered = insert(&generic, "0", 1);
    entered["stop"]["fret"] = json!(23);
    let refused = ok(&mut host, edit(&generic, 1, vec![entered]));
    assert_eq!(refused["reply"]["refusal"]["reason"], "fretOutOfRange");
    assert_eq!(refused["page"], generic);

    let electric = ok(&mut host, open("electricGuitar9"));
    let mut entered = insert(&electric, "0", 1);
    entered["stop"]["fret"] = json!(24);
    let played = done(&mut host, edit(&electric, 1, vec![entered]));
    let note = notes(&played, 0)[0];
    assert_eq!(note["midi"], 88);
    assert_eq!(
        note["written"],
        json!({"step":"E","alteration":0,"octave":7})
    );
}

#[cfg(unix)]
mod managed {
    use super::*;
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);

    impl Library {
        fn new() -> Self {
            let path = std::env::temp_dir()
                .join(format!("tooloud-electric-guitar-{}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
        }

        fn host(&self, id: u8) -> Host {
            Host::preview(format!("87654321-89ab-4def-8123-456789abda{id:02x}"))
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

    fn check_preview(host: &mut Host, page: &Json, expected: &[u8]) {
        for rate in [44_100, 48_000] {
            let plan = ok(
                host,
                json!({"call":"preview","session":page["score"]["session"],
                    "revision":page["score"]["revision"],"rate":rate}),
            );
            let holds = plan["holds"].as_array().unwrap();
            assert_eq!(holds.len(), expected.len());
            for (hold, key) in holds.iter().zip(expected) {
                assert_eq!(hold["key"], *key);
                assert_eq!(
                    hold["end"].as_u64().unwrap() - hold["start"].as_u64().unwrap(),
                    rate / 2
                );
            }
        }
    }

    #[test]
    fn low_strings_remain_playable_through_edit_history_copy_and_reopen() {
        let library = Library::new();
        let mut host = library.host(1);
        let blank = ok(&mut host, open("electricGuitar9"));
        let entered = done(
            &mut host,
            edit(
                &blank,
                1,
                vec![
                    insert(&blank, "0", 7),
                    insert(&blank, "1", 8),
                    insert(&blank, "2", 9),
                ],
            ),
        );
        let sounding = [("B", 0), ("F", 1), ("C", 1)];
        for (index, (note, (step, alteration))) in
            notes(&entered, 0).into_iter().zip(sounding).enumerate()
        {
            assert_eq!(note["stop"], json!({"string": index + 7, "fret": 0}));
            assert_eq!(note["midi"], TUNING[index + 6]);
            assert_eq!(
                note["sounding"],
                json!({"step":step,"alteration":alteration,"octave":1})
            );
            assert_eq!(
                note["written"],
                json!({"step":step,"alteration":alteration,"octave":2})
            );
        }
        check_preview(&mut host, &entered, &[35, 30, 25]);

        let entered_notes = notes(&entered, 0);
        let original = entered_notes[1];
        let target = entered_notes[2];
        let moved = done(
            &mut host,
            edit(
                &entered,
                2,
                vec![json!({
                    "do":"changePitch","note":original["note"],"pitch":original["written"],"string":9
                })],
            ),
        );
        let mut expected = original.clone();
        expected["stop"] = json!({"string":9,"fret":5});
        expected["transitionCandidate"] = json!({"note":target["note"],"ascending":false});
        assert_eq!(notes(&moved, 0)[1], &expected);
        assert_eq!(notes(&moved, 0)[2], target);
        assert_eq!(instrument(&moved), instrument(&blank));
        let undone = done(&mut host, submit(&moved, 3, json!({"do":"undo"})));
        assert_eq!(notes(&undone, 0)[1], original);
        let redone = done(&mut host, submit(&undone, 4, json!({"do":"redo"})));
        assert_eq!(notes(&redone, 0)[1], &expected);
        check_preview(&mut host, &redone, &[35, 30, 25]);
        let redone = read(&mut host, &redone);

        for (operation, string, fret, reason) in [
            (5, 10, 0, "stringNotOnInstrument"),
            (6, 9, 25, "fretOutOfRange"),
        ] {
            let refused = ok(
                &mut host,
                edit(
                    &redone,
                    operation,
                    vec![
                        json!({"do":"changeFret","note":notes(&redone, 0)[0]["note"],"stop":{"string":7,"fret":1}}),
                        json!({"do":"changeFret","note":expected["note"],"stop":{"string":string,"fret":fret}}),
                    ],
                ),
            );
            assert_eq!(refused["reply"]["result"], "refused");
            assert_eq!(refused["reply"]["refusal"]["reason"], reason);
            assert_eq!(refused["page"], redone);
            assert_eq!(read(&mut host, &redone), redone);
        }

        let first = json!({"measure":bars(&redone)[0]["measure"],"number":1});
        let second = json!({"measure":bars(&redone)[1]["measure"],"number":2});
        let copied = done(
            &mut host,
            submit(
                &redone,
                7,
                json!({
                    "do":"bars","command":"copy","from":first,"to":first
                }),
            ),
        );
        assert_eq!(copied["score"], redone["score"]);
        let pasted = done(
            &mut host,
            submit(
                &copied,
                8,
                json!({
                    "do":"bars","command":"paste","from":second,"to":second,
                    "clipboard":copied["clipboard"]["token"]
                }),
            ),
        );
        let original = notes(&pasted, 0);
        let copy = notes(&pasted, 1);
        assert_eq!(original.len(), 3);
        assert_eq!(copy.len(), 3);
        assert_eq!(original[1], &expected);
        assert_eq!(original[2], target);
        for (index, (&original, &copied)) in original.iter().zip(&copy).enumerate() {
            assert_ne!(original["note"], copied["note"]);
            let mut expected = original.clone();
            expected["note"] = copied["note"].clone();
            if index == 1 {
                expected["transitionCandidate"] = json!({"note":copy[2]["note"],"ascending":false});
            }
            assert_eq!(copied, &expected);
        }
        let pitches = [35, 30, 25, 35, 30, 25];
        check_preview(&mut host, &pasted, &pitches);
        let saved = project(
            &mut host,
            &pasted,
            json!({"action":"save","operation":format!("{:032x}",9)}),
        );
        assert_eq!(saved["kind"], "saved");
        assert_eq!(saved["project"], json!({"id":"1","dirty":false}));
        drop(host);

        let mut fresh = library.host(2);
        let scratch = ok(&mut fresh, open("guitar"));
        let reopened = project(&mut fresh, &scratch, json!({"action":"open","id":"1"}));
        assert_eq!(reopened["kind"], "opened");
        let page = &reopened["page"];
        assert_eq!(page["project"], saved["project"]);
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["canRedo"], false);
        assert_eq!(instrument(page), instrument(&blank));
        for bar in [0, 1] {
            let loaded = notes(page, bar);
            assert_eq!(loaded.len(), 3);
            for (index, (&loaded_note, saved)) in loaded.iter().zip(notes(&pasted, bar)).enumerate()
            {
                assert_ne!(loaded_note["note"], saved["note"]);
                let mut expected = saved.clone();
                expected["note"] = loaded_note["note"].clone();
                if index == 1 {
                    expected["transitionCandidate"] =
                        json!({"note":loaded[2]["note"],"ascending":false});
                }
                assert_eq!(loaded_note, &expected);
            }
        }
        check_preview(&mut fresh, page, &pitches);
    }
}
