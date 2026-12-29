#![cfg(unix)]

use std::{
    fs::{self, DirBuilder},
    io::{BufRead, BufReader, Write},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};

use librecompose_project_core::{
    Alteration, Capo, Clef, ClefChange, Dynamic, DynamicMark, Event, EventId, Fret,
    FrettedInstrument, InstrumentAssignment, KeyChange, KeySignature, LocalOffset, Measure,
    MeasureId, MeasurePosition, NoteValue, OperationId, Part, PartId, Project, ProjectId, Rational,
    Score, SpelledPitch, Staff, StaffId, Step, TimeSignature, Timeline, Transposition, Tuning,
    Voice, VoiceNumber, WrittenValue,
};
use librecompose_project_io::{SaveStart, Writer};
use serde_json::{Value as Json, json};

const FIRST: &str = "87654321-89ab-4def-8123-456789abcdef";
const SECOND: &str = "87654321-89ab-4def-8123-456789abcdee";
static SERIAL: AtomicU64 = AtomicU64::new(0);

struct Library(PathBuf);

impl Library {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "tooloud-track-session-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path)
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

struct Wire {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Wire {
    fn start(library: Option<&Path>, namespace: &str) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_session-stdio"));
        command.args(["--preview-namespace", namespace]);
        if let Some(library) = library {
            command.env("TOO_LOUD_PREVIEW_LIBRARY", library);
        } else {
            command.env_remove("TOO_LOUD_PREVIEW_LIBRARY");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
        }
    }

    fn call(&mut self, call: Json) -> Json {
        writeln!(self.input.as_mut().unwrap(), "{call}").unwrap();
        let mut line = String::new();
        assert_ne!(
            self.output.read_line(&mut line).unwrap(),
            0,
            "no reply for {call}"
        );
        serde_json::from_str(&line).unwrap()
    }

    fn done(&mut self, call: Json) -> Json {
        let response = ok(self.call(call));
        assert_eq!(response["reply"]["result"], "done", "{response}");
        response
    }

    fn refused(&mut self, call: Json, reason: &str) -> Json {
        let response = ok(self.call(call));
        assert_eq!(response["reply"]["result"], "refused", "{response}");
        assert_eq!(response["reply"]["refusal"]["reason"], reason, "{response}");
        response["page"].clone()
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        drop(self.input.take());
        let status = self.child.wait().unwrap();
        if !std::thread::panicking() {
            assert!(status.success());
        }
    }
}

fn ok(answer: Json) -> Json {
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn request(staff: Option<&Json>, first: usize) -> Json {
    json!({
        "first":first,"count":20,"staff":staff,"voice":1,
        "step":{"base":"quarter","dots":0},"caret":{"number":first,"onset":"first"}
    })
}

fn open(choice: &str) -> Json {
    json!({"call":"open","score":choice,"page":request(None,1)})
}

fn read(page: &Json, staff: &Json, bar: usize) -> Json {
    json!({"call":"read","session":page["score"]["session"],"page":request(Some(staff),bar)})
}

fn staff(page: &Json, track: usize) -> &Json {
    &page["score"]["parts"][track]["staves"][0]["staff"]
}

fn measure(page: &Json, number: usize) -> &Json {
    page["score"]["measures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|head| head["number"] == number)
        .unwrap()
}

fn bar(page: &Json, track: usize, number: usize) -> &Json {
    let id = &measure(page, number)["measure"];
    page["score"]["parts"][track]["staves"][0]["bars"]
        .as_array()
        .unwrap()
        .iter()
        .find(|bar| &bar["measure"] == id)
        .unwrap()
}

fn music(page: &Json, track: usize, number: usize) -> Vec<&Json> {
    voice_music(page, track, number, 1)
}

fn voice_music(page: &Json, track: usize, number: usize, voice: u8) -> Vec<&Json> {
    let lane = bar(page, track, number)["voices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|lane| lane["voice"] == voice)
        .unwrap();
    lane["cells"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|cell| cell["kind"] != "space")
        .collect()
}

fn material(page: &Json, track: usize, number: usize) -> Vec<Json> {
    voice_material(page, track, number, 1)
}

fn descending_to_second_note(page: &Json, track: usize, number: usize) -> Json {
    let target = &music(page, track, number)[1]["notes"][0];
    assert_eq!(target["stop"], json!({"string":1,"fret":0}));
    json!({"note":target["note"],"ascending":false})
}

fn voice_material(page: &Json, track: usize, number: usize, voice: u8) -> Vec<Json> {
    voice_music(page, track, number, voice)
        .into_iter()
        .map(|cell| {
            let mut cell = cell.clone();
            cell.as_object_mut().unwrap().remove("event");
            if let Some(notes) = cell.get_mut("notes").and_then(Json::as_array_mut) {
                for note in notes {
                    let fields = note.as_object_mut().unwrap();
                    fields.remove("note");
                    // This derived suggestion names another note in the current revision.
                    fields.remove("tieCandidate");
                }
            }
            cell
        })
        .collect()
}

fn op(number: u128) -> String {
    format!("{number:032x}")
}

fn submit(page: &Json, operation: u128, action: Json, number: usize) -> Json {
    json!({
        "call":"submit",
        "intent":{
            "session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":op(operation),"action":action
        },
        "page":request(Some(&page["staff"]),number)
    })
}

fn bars(page: &Json, operation: u128, command: &str, from: usize, to: usize) -> Json {
    let endpoint = |number| json!({"measure":measure(page,number)["measure"],"number":number});
    submit(
        page,
        operation,
        json!({"do":"bars","command":command,"from":endpoint(from),"to":endpoint(to)}),
        from,
    )
}

fn paste(
    page: &Json,
    operation: u128,
    command: &str,
    from: usize,
    to: usize,
    token: u128,
    replace: bool,
) -> Json {
    let mut call = bars(page, operation, command, from, to);
    call["intent"]["action"]["clipboard"] = json!(op(token));
    call["intent"]["action"]["replace"] = json!(replace);
    call
}

fn edit(page: &Json, operation: u128, change: Json, number: usize) -> Json {
    submit(
        page,
        operation,
        json!({"do":"edit","edits":[change]}),
        number,
    )
}

fn place(page: &Json, track: usize, number: usize) -> Json {
    json!({
        "staff":staff(page,track),"voice":1,"measure":measure(page,number)["measure"],"onset":"0"
    })
}

fn insert_fret(page: &Json, track: usize, number: usize, fret: u8) -> Json {
    json!({
        "do":"insertFret","at":place(page,track,number),"value":{"base":"quarter","dots":0},
        "stop":{"string":1,"fret":fret}
    })
}

fn insert_rest(page: &Json, track: usize, number: usize) -> Json {
    json!({"do":"insertRest","at":place(page,track,number),"value":{"base":"quarter","dots":0}})
}

fn project(page: &Json, mut call: Json) -> Json {
    call["call"] = json!("project");
    call["session"] = page["score"]["session"].clone();
    call["revision"] = page["score"]["revision"].clone();
    call
}

fn preview(page: &Json) -> Json {
    json!({
        "call":"preview","session":page["score"]["session"],
        "revision":page["score"]["revision"],"rate":48000
    })
}

fn holds(plan: &Json) -> Vec<(u64, u64, u64)> {
    let mut notes: Vec<_> = plan["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| {
            (
                hold["start"].as_u64().unwrap(),
                hold["end"].as_u64().unwrap(),
                hold["key"].as_u64().unwrap(),
            )
        })
        .collect();
    notes.sort_unstable();
    notes
}

#[test]
fn duo_opens_and_read_selects_its_second_staff() {
    let mut wire = Wire::start(None, FIRST);
    let piano = ok(wire.call(open("piano")));
    assert_eq!(piano["score"]["parts"].as_array().unwrap().len(), 1);
    assert_eq!(wire.call(open("guitarTrio"))["error"]["reason"], "badCall");

    let duo = ok(wire.call(open("guitarDuo")));
    assert_eq!(duo["score"]["measureCount"], 20);
    assert_eq!(duo["constantQuarterTempo"], "120");
    assert_eq!(duo["score"]["parts"].as_array().unwrap().len(), 2);
    assert_ne!(
        duo["score"]["parts"][0]["part"],
        duo["score"]["parts"][1]["part"]
    );
    assert_eq!(duo["staff"], *staff(&duo, 0));
    assert_ne!(staff(&duo, 0), staff(&duo, 1));
    let selected = ok(wire.call(read(&duo, staff(&duo, 1), 1)));
    assert_eq!(selected["staff"], *staff(&duo, 1));
    assert_eq!(selected["score"], duo["score"]);
    for (track, count) in [(0, 1), (1, 2)] {
        assert_eq!(measure(&duo, 1)["meter"], json!({"beats":4,"unit":4}));
        assert_eq!(bar(&duo, track, 1)["clef"], "trebleOctaveDown");
        assert_eq!(music(&duo, track, 1).len(), count);
        assert!(music(&duo, track, 2).is_empty());
        assert!(music(&duo, track, 3).is_empty());
    }
}

#[test]
fn second_track_edits_survive_history_preview_and_a_saved_restart() {
    let library = Library::new();
    let mut wire = Wire::start(Some(&library.0), FIRST);
    let duo = ok(wire.call(open("guitarDuo")));
    let original = ok(wire.call(read(&duo, staff(&duo, 1), 1)));
    let left = music(&original, 0, 1)[0];
    let right = music(&original, 1, 1)[0];
    assert_ne!(left["event"], right["event"]);
    assert_ne!(left["notes"][0]["note"], right["notes"][0]["note"]);
    assert_eq!(
        holds(&ok(wire.call(preview(&original)))),
        [(0, 24_000, 64), (0, 24_000, 64), (24_000, 48_000, 64)]
    );

    let call = edit(
        &original,
        1,
        json!({"do":"changeFret","note":right["notes"][0]["note"],"stop":{"string":1,"fret":2}}),
        1,
    );
    let outcome = wire.done(call.clone());
    let changed = &outcome["page"];
    assert_eq!(changed["staff"], original["staff"]);
    assert_eq!(bar(changed, 0, 1), bar(&original, 0, 1));
    let edited = music(changed, 1, 1)[0];
    assert_eq!(edited["event"], right["event"]);
    assert_eq!(edited["notes"][0]["note"], right["notes"][0]["note"]);
    assert_eq!(edited["notes"][0]["stop"], json!({"string":1,"fret":2}));
    assert_eq!(
        edited["notes"][0]["written"],
        json!({"step":"F","alteration":1,"octave":5})
    );
    assert_eq!(
        edited["notes"][0]["sounding"],
        json!({"step":"F","alteration":1,"octave":4})
    );
    assert_eq!(edited["notes"][0]["midi"], 66);
    assert_eq!(music(changed, 1, 1)[1], music(&original, 1, 1)[1]);
    assert_eq!(
        edited["notes"][0]["transitionCandidate"],
        descending_to_second_note(changed, 1, 1)
    );
    let expected = [(0, 24_000, 64), (0, 24_000, 66), (24_000, 48_000, 64)];
    let plan = ok(wire.call(preview(changed)));
    assert_eq!(plan["rate"], 48_000);
    assert_eq!(plan["endFrame"], 1_920_000);
    assert_eq!(
        plan["bars"][1],
        json!({"number":2,"start":96000,"end":192000})
    );
    assert_eq!(holds(&plan), expected);
    assert_eq!(
        wire.call(preview(&original))["error"]["reason"],
        "staleRevision"
    );
    assert_eq!(wire.done(call), outcome);

    let undone = wire.done(submit(changed, 2, json!({"do":"undo"}), 1))["page"].clone();
    assert_eq!(undone["staff"], original["staff"]);
    assert_eq!(undone["score"]["parts"], original["score"]["parts"]);
    let redone = wire.done(submit(&undone, 3, json!({"do":"redo"}), 1))["page"].clone();
    assert_eq!(redone["score"]["parts"], changed["score"]["parts"]);

    let duplicated = wire.done(bars(&redone, 4, "duplicate", 1, 1))["page"].clone();
    assert_eq!(duplicated["staff"], redone["staff"]);
    assert_eq!(
        duplicated["stops"][duplicated["caret"].as_u64().unwrap() as usize]["number"],
        2
    );
    assert_eq!(duplicated["score"]["measureCount"], 21);
    for track in 0..2 {
        let mut expected = material(&redone, track, 1);
        if track == 1 {
            let candidate = descending_to_second_note(&duplicated, track, 2);
            assert_ne!(
                expected[0]["notes"][0]["transitionCandidate"]["note"],
                candidate["note"]
            );
            expected[0]["notes"][0]["transitionCandidate"] = candidate;
        }
        assert_eq!(material(&duplicated, track, 2), expected);
        assert_ne!(
            music(&duplicated, track, 2)[0]["event"],
            music(&redone, track, 1)[0]["event"]
        );
        assert_ne!(
            music(&duplicated, track, 2)[0]["notes"][0]["note"],
            music(&redone, track, 1)[0]["notes"][0]["note"]
        );
    }
    let duplicated_holds: Vec<_> = expected
        .into_iter()
        .chain(
            expected
                .into_iter()
                .map(|(start, end, key)| (start + 96_000, end + 96_000, key)),
        )
        .collect();
    assert_eq!(
        holds(&ok(wire.call(preview(&duplicated)))),
        duplicated_holds
    );

    let saved = ok(wire.call(project(
        &duplicated,
        json!({"action":"save","operation":op(5)}),
    )));
    assert_eq!(saved["project"], json!({"id":"1","dirty":false}));
    let closed = ok(wire.call(project(
        &duplicated,
        json!({"action":"closeProject","operation":op(6),"discard":false}),
    )));
    assert_eq!(closed["kind"], "opened");
    assert_eq!(
        wire.call(preview(&duplicated))["error"]["reason"],
        "closedSession"
    );
    drop(wire);

    let mut reopened = Wire::start(Some(&library.0), SECOND);
    let scratch = ok(reopened.call(open("guitar")));
    let opened =
        ok(reopened.call(project(&scratch, json!({"action":"open","id":"1"}))))["page"].clone();
    assert_eq!(opened["project"], saved["project"]);
    assert_eq!(opened["canUndo"], false);
    assert_eq!(opened["canRedo"], false);
    assert_eq!(opened["score"]["measureCount"], 21);
    assert_eq!(opened["score"]["parts"].as_array().unwrap().len(), 2);
    for track in 0..2 {
        for number in [1, 2] {
            let mut expected = material(&duplicated, track, number);
            if track == 1 {
                let candidate = descending_to_second_note(&opened, track, number);
                assert_ne!(
                    expected[0]["notes"][0]["transitionCandidate"]["note"],
                    candidate["note"]
                );
                expected[0]["notes"][0]["transitionCandidate"] = candidate;
            }
            assert_eq!(material(&opened, track, number), expected);
        }
    }
    assert_eq!(
        holds(&ok(reopened.call(preview(&opened)))),
        duplicated_holds
    );
    assert_eq!(
        reopened.call(bars(&duplicated, 4, "duplicate", 1, 1))["error"]["reason"],
        "closedSession"
    );
}

#[test]
fn copy_cut_clear_and_paste_keep_each_track_and_confirm_hidden_music() {
    let mut wire = Wire::start(None, FIRST);
    let opened = ok(wire.call(open("guitarDuo")));
    let right = ok(wire.call(read(&opened, staff(&opened, 1), 2)));
    let chord = edit(
        &right,
        1,
        json!({
            "do":"addFret","event":music(&right,1,1)[0]["event"],"stop":{"string":2,"fret":0}
        }),
        1,
    );
    let chord = wire.done(chord)["page"].clone();
    assert_eq!(bar(&chord, 0, 1), bar(&opened, 0, 1));
    assert_eq!(music(&chord, 1, 1)[0]["notes"].as_array().unwrap().len(), 2);
    let rested = wire.done(edit(&chord, 2, insert_rest(&chord, 1, 2), 2))["page"].clone();
    assert!(music(&rested, 0, 2).is_empty());
    assert_eq!(music(&rested, 1, 2)[0]["kind"], "rest");

    let left = ok(wire.call(read(&rested, staff(&rested, 0), 2)));
    let originated = wire.done(edit(&left, 3, insert_fret(&left, 0, 2, 5), 2))["page"].clone();
    assert_eq!(bar(&originated, 1, 2), bar(&rested, 1, 2));
    assert_eq!(music(&originated, 0, 2)[0]["notes"][0]["midi"], 69);
    let originated = wire.done(edit(
        &originated,
        15,
        json!({
            "do":"changeDuration","event":music(&originated,0,2)[0]["event"],
            "value":{"base":"eighth","dots":0}
        }),
        2,
    ))["page"]
        .clone();
    assert_eq!(music(&originated, 0, 2)[0]["value"]["base"], "eighth");
    assert_eq!(bar(&originated, 1, 2), bar(&rested, 1, 2));
    let right = ok(wire.call(read(&originated, staff(&originated, 1), 3)));
    let rest_target = wire.done(edit(&right, 4, insert_rest(&right, 1, 4), 4))["page"].clone();
    let left = ok(wire.call(read(&rest_target, staff(&rest_target, 0), 5)));
    let targets = wire.done(edit(&left, 5, insert_fret(&left, 0, 5, 7), 5))["page"].clone();

    let copied = wire.done(bars(&targets, 6, "copy", 1, 2))["page"].clone();
    assert_eq!(copied["score"], targets["score"]);
    assert_eq!(copied["clipboard"], json!({"token":op(6),"count":2}));
    let right = ok(wire.call(read(&copied, staff(&copied, 1), 1)));
    let changed = wire.done(edit(
        &right,
        7,
        json!({"do":"changeFret","note":music(&right,1,1)[0]["notes"][0]["note"],"stop":{"string":1,"fret":2}}),
        1,
    ))["page"].clone();
    assert_ne!(material(&copied, 1, 1), material(&changed, 1, 1));
    assert_eq!(
        music(&changed, 1, 1)[0]["notes"][0]["transitionCandidate"],
        descending_to_second_note(&changed, 1, 1)
    );

    let hidden_note = ok(wire.call(read(&changed, staff(&changed, 1), 5)));
    assert!(music(&hidden_note, 1, 5).is_empty());
    assert_eq!(
        wire.refused(
            paste(&hidden_note, 8, "paste", 5, 6, 6, false),
            "replaceRequired"
        ),
        hidden_note
    );
    let hidden_rest = ok(wire.call(read(&changed, staff(&changed, 0), 3)));
    assert!(music(&hidden_rest, 0, 3).is_empty() && music(&hidden_rest, 0, 4).is_empty());
    assert_eq!(
        wire.refused(
            paste(&hidden_rest, 9, "paste", 3, 4, 6, false),
            "replaceRequired"
        ),
        hidden_rest
    );
    // Abandoning a replacement never mutates the destination or clipboard.
    let view = ok(wire.call(read(&hidden_rest, staff(&hidden_rest, 0), 3)));
    assert_eq!(view, hidden_rest);

    let mut wrong_range = paste(&view, 9, "paste", 3, 4, 6, true);
    wrong_range["intent"]["action"]["to"]["measure"] = measure(&view, 5)["measure"].clone();
    assert_eq!(wire.refused(wrong_range, "invalidBarSelection"), view);
    let replace = paste(&view, 9, "paste", 3, 4, 6, true);
    let result = wire.done(replace.clone());
    let replaced = &result["page"];
    assert_eq!(replaced["staff"], view["staff"]);
    assert_eq!(replaced["score"]["measureCount"], 20);
    let original = music(&copied, 1, 1);
    let restored = music(replaced, 1, 3);
    for pair in [&original, &restored] {
        assert_eq!(
            pair[0]["notes"][0]["tieCandidate"],
            pair[1]["notes"][0]["note"]
        );
    }
    assert_ne!(
        original[1]["notes"][0]["note"],
        restored[1]["notes"][0]["note"]
    );
    for (source, target) in [(1, 3), (2, 4)] {
        for track in 0..2 {
            assert_eq!(
                material(replaced, track, target),
                material(&copied, track, source)
            );
            assert_ne!(
                music(replaced, track, target)[0]["event"],
                music(&copied, track, source)[0]["event"]
            );
        }
    }
    assert_eq!(material(replaced, 1, 1), material(&changed, 1, 1));
    assert_eq!(wire.done(replace.clone()), result);
    let stale = ok(wire.call(bars(&view, 10, "clear", 3, 4)));
    assert_eq!(stale["reply"]["result"], "stale");
    assert_eq!(stale["page"], *replaced);
    let undone = wire.done(submit(replaced, 10, json!({"do":"undo"}), 3))["page"].clone();
    assert_eq!(undone["score"]["parts"], view["score"]["parts"]);
    let retried = wire.done(replace);
    assert_eq!(retried["reply"], result["reply"]);
    assert_eq!(retried["page"]["score"], undone["score"]);
    assert_eq!(retried["page"]["canRedo"], true);
    let redone = wire.done(submit(&undone, 11, json!({"do":"redo"}), 3))["page"].clone();
    assert_eq!(redone["score"]["parts"], replaced["score"]["parts"]);

    let cut = wire.done(bars(&redone, 12, "cut", 1, 2))["page"].clone();
    assert_eq!(cut["clipboard"], json!({"token":op(12),"count":2}));
    let invalid_cut = wire.refused(bars(&cut, 13, "cut", 1, 2), "emptyBarSelection");
    assert_eq!(invalid_cut, cut);
    let cleared = wire.done(bars(&cut, 13, "clear", 3, 4))["page"].clone();
    assert_eq!(cleared["clipboard"], cut["clipboard"]);
    assert_eq!(cleared["score"]["measures"], cut["score"]["measures"]);
    for track in 0..2 {
        for bar in 1..=4 {
            assert!(music(&cleared, track, bar).is_empty());
        }
    }
    let inserted = wire.done(paste(&cleared, 14, "pasteInsert", 2, 2, 12, false))["page"].clone();
    assert_eq!(inserted["score"]["measureCount"], 22);
    assert_eq!(
        measure(&inserted, 4)["measure"],
        measure(&cleared, 2)["measure"]
    );
    for track in 0..2 {
        for number in [1, 2] {
            let mut expected = material(&changed, track, number);
            if track == 1 && number == 1 {
                let candidate = descending_to_second_note(&inserted, track, number + 1);
                assert_ne!(
                    expected[0]["notes"][0]["transitionCandidate"]["note"],
                    candidate["note"]
                );
                expected[0]["notes"][0]["transitionCandidate"] = candidate;
            }
            assert_eq!(material(&inserted, track, number + 1), expected);
        }
    }
}

fn guitar() -> InstrumentAssignment {
    InstrumentAssignment::standard_guitar(Capo::NONE).unwrap()
}

fn drop_d_strings() -> Vec<SpelledPitch> {
    let mut pitches = Tuning::standard_guitar().open_strings().to_vec();
    pitches[5] = SpelledPitch::new(Step::D, Alteration::Natural, 2).unwrap();
    pitches
}

fn make_staff(id: u128, voices: &[u8]) -> Staff {
    Staff::new(
        StaffId::new(id).unwrap(),
        voices
            .iter()
            .map(|&number| Voice::new(VoiceNumber::new(number).unwrap(), []).unwrap()),
    )
    .unwrap()
}

fn make_part(
    number: u128,
    instrument: InstrumentAssignment,
    staves: impl IntoIterator<Item = Staff>,
) -> Part {
    Part::new(PartId::new(number).unwrap(), instrument, staves).unwrap()
}

fn position(bar: u8, onset: i64) -> MeasurePosition {
    MeasurePosition::new(
        MeasureId::new(u128::from(bar)).unwrap(),
        LocalOffset::new(Rational::new(onset, 1).unwrap()).unwrap(),
    )
}

fn make_saved_score(library: &Library, parts: Vec<Part>, bars: u8) {
    let measures = (1..=bars).map(|bar| {
        Measure::with_time_signature(
            position(bar, 0).measure(),
            TimeSignature::new(4, 4).unwrap(),
        )
    });
    let project = Project::new(
        ProjectId::new(1).unwrap(),
        Timeline::new(measures).unwrap(),
        Some(Score::new(parts).unwrap()),
    )
    .unwrap();
    let slot = library.0.join("1");
    DirBuilder::new().mode(0o700).create(&slot).unwrap();
    let mut writer = Writer::create(&slot, project, &[]).unwrap();
    let request = writer.save_request(OperationId::new(1).unwrap()).unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&request).unwrap() else {
        panic!("initial score save");
    };
    writer.finish_save_and_close(&ticket).unwrap();
}

fn open_saved(wire: &mut Wire) -> Json {
    let scratch = ok(wire.call(open("guitar")));
    ok(wire.call(project(&scratch, json!({"action":"open","id":"1"}))))["page"].clone()
}

#[test]
fn whole_bars_preserve_numbered_voices_and_capo_setups() {
    let library = Library::new();
    let mut strings = drop_d_strings();
    strings.extend(
        [(Step::A, 1), (Step::E, 1), (Step::B, 0)]
            .map(|(step, octave)| SpelledPitch::new(step, Alteration::Natural, octave).unwrap()),
    );
    let electric = InstrumentAssignment::Fretted(
        FrettedInstrument::electric_guitar(
            Tuning::new(strings).unwrap(),
            Fret::new(24),
            Capo::at_fret(3),
            Transposition::OCTAVE_DOWN,
        )
        .unwrap(),
    );
    make_saved_score(
        &library,
        vec![
            make_part(
                1,
                InstrumentAssignment::standard_guitar(Capo::at_fret(2)).unwrap(),
                [make_staff(1, &[1])],
            ),
            make_part(2, electric, [make_staff(2, &[4, 2, 1])]),
        ],
        4,
    );
    let mut wire = Wire::start(Some(&library.0), FIRST);
    let mut source = open_saved(&mut wire);
    let notes = [
        (0, 1, "0", 1, 0, 66),
        (1, 1, "0", 1, 2, 69),
        (1, 2, "1", 6, 0, 41),
        (1, 4, "2", 9, 0, 26),
    ];
    for (index, (track, voice, onset, string, fret, midi)) in notes.into_iter().enumerate() {
        let mut change = insert_fret(&source, track, 1, fret);
        change["at"]["voice"] = json!(voice);
        change["at"]["onset"] = json!(onset);
        change["stop"]["string"] = json!(string);
        source = wire.done(edit(&source, index as u128 + 2, change, 1))["page"].clone();
        assert_eq!(
            voice_music(&source, track, 1, voice)[0]["notes"][0]["midi"],
            midi
        );
    }
    assert_eq!(
        bar(&source, 1, 1)["voices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|lane| lane["voice"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [4, 2, 1]
    );
    let original_staffs = [staff(&source, 0).clone(), staff(&source, 1).clone()];
    let original = |track, voice| voice_music(&source, track, 1, voice)[0];
    let material = |page: &Json, number| {
        notes.map(|(track, voice, ..)| voice_material(page, track, number, voice))
    };
    let copied = wire.done(bars(&source, 6, "copy", 1, 1))["page"].clone();
    assert_eq!(copied["clipboard"], json!({"token":op(6),"count":1}));
    let mut rest = insert_rest(&copied, 1, 2);
    rest["at"]["voice"] = json!(4);
    let rested = wire.done(edit(&copied, 7, rest, 2))["page"].clone();
    assert_eq!(voice_music(&rested, 1, 2, 4)[0]["kind"], "rest");
    assert_eq!(rested["staff"], original_staffs[0]);
    assert_eq!(
        wire.refused(
            paste(&rested, 8, "paste", 2, 2, 6, false),
            "replaceRequired"
        ),
        rested
    );

    let replace = paste(&rested, 8, "paste", 2, 2, 6, true);
    let result = wire.done(replace.clone());
    let pasted = &result["page"];
    assert_eq!(material(pasted, 2), material(&source, 1));
    for (track, voice, ..) in notes {
        assert_eq!(staff(pasted, track), &original_staffs[track]);
        let placed = voice_music(pasted, track, 2, voice)[0];
        assert_ne!(placed["event"], original(track, voice)["event"]);
        assert_ne!(
            placed["notes"][0]["note"],
            original(track, voice)["notes"][0]["note"]
        );
    }
    let undone = wire.done(submit(pasted, 9, json!({"do":"undo"}), 2))["page"].clone();
    assert_eq!(undone["score"]["parts"], rested["score"]["parts"]);
    let retry = wire.done(replace);
    assert_eq!(retry["reply"], result["reply"]);
    assert_eq!(retry["page"]["score"], undone["score"]);
    assert_eq!(retry["page"]["canRedo"], true);
    let redone = wire.done(submit(&undone, 10, json!({"do":"redo"}), 2))["page"].clone();
    assert_eq!(redone["score"]["parts"], pasted["score"]["parts"]);

    let active = ok(wire.call(read(&redone, &original_staffs[0], 1)));
    let duplicated = wire.done(bars(&active, 11, "duplicate", 1, 1))["page"].clone();
    assert_eq!(material(&duplicated, 2), material(&source, 1));
    assert_eq!(
        measure(&duplicated, 3)["measure"],
        measure(pasted, 2)["measure"]
    );
    let cut = wire.done(bars(&duplicated, 12, "cut", 1, 1))["page"].clone();
    assert!(material(&cut, 1).iter().all(Vec::is_empty));
    let cleared = wire.done(bars(&cut, 13, "clear", 2, 2))["page"].clone();
    assert!(material(&cleared, 2).iter().all(Vec::is_empty));
    assert_eq!(cleared["clipboard"], cut["clipboard"]);
    let inserted = wire.done(paste(&cleared, 14, "pasteInsert", 2, 2, 12, false))["page"].clone();
    assert_eq!(material(&inserted, 2), material(&source, 1));
    assert!(material(&inserted, 3).iter().all(Vec::is_empty));
    assert_eq!(
        measure(&inserted, 3)["measure"],
        measure(&cleared, 2)["measure"]
    );
}

#[test]
fn insert_and_delete_move_the_shared_grid_and_inherit_every_staff_context() {
    let library = Library::new();
    let frets_24 =
        InstrumentAssignment::guitar(Tuning::standard_guitar(), Fret::new(24), Capo::NONE).unwrap();
    let mut parts = Vec::new();
    for (number, instrument, clef, key, dynamic) in [
        (1, guitar(), Clef::TrebleOctaveDown, -1, Dynamic::P),
        (2, frets_24, Clef::Treble, 2, Dynamic::Ff),
    ] {
        let start = position(1, 0);
        let staff = make_staff(number, &[1])
            .with_clefs([ClefChange::new(start, clef)])
            .unwrap()
            .with_key_changes([KeyChange::new(
                start.measure(),
                KeySignature::new(key).unwrap(),
            )])
            .unwrap()
            .with_dynamics([DynamicMark::staff(start, dynamic)])
            .unwrap();
        parts.push(make_part(number, instrument, [staff]));
    }
    make_saved_score(&library, parts, 3);
    let mut wire = Wire::start(Some(&library.0), FIRST);
    let page = open_saved(&mut wire);
    assert_eq!(page["score"]["parts"][1]["instrument"]["highestFret"], 24);
    let left = wire.done(edit(&page, 2, insert_fret(&page, 0, 2, 0), 2))["page"].clone();
    let right = ok(wire.call(read(&left, staff(&left, 1), 2)));
    let scored = wire.done(edit(&right, 3, insert_fret(&right, 1, 2, 2), 2))["page"].clone();
    let velocity = |wire: &mut Wire, page: &Json, start| {
        let planned = ok(wire.call(preview(page)));
        let mut keys: Vec<_> = planned["holds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hold| {
                assert_eq!(hold["start"], start);
                (
                    hold["key"].as_u64().unwrap(),
                    hold["velocity"].as_u64().unwrap(),
                )
            })
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, [(64, 48), (66, 112)]);
    };
    velocity(&mut wire, &scored, 96_000);

    let inserted = wire.done(bars(&scored, 4, "insertAfter", 1, 1))["page"].clone();
    assert_eq!(inserted["score"]["measureCount"], 4);
    assert_eq!(inserted["staff"], scored["staff"]);
    assert_eq!(
        measure(&inserted, 3)["measure"],
        measure(&scored, 2)["measure"]
    );
    for (track, clef, key) in [(0, "trebleOctaveDown", -1), (1, "treble", 2)] {
        assert_eq!(bar(&inserted, track, 2)["clef"], clef);
        assert_eq!(bar(&inserted, track, 2)["writtenKey"], key);
        assert!(music(&inserted, track, 2).is_empty());
        assert_eq!(bar(&inserted, track, 3), bar(&scored, track, 2));
    }
    velocity(&mut wire, &inserted, 192_000);

    let deleted = wire.done(bars(&inserted, 5, "delete", 1, 2))["page"].clone();
    assert_eq!(deleted["score"]["measureCount"], 2);
    assert_eq!(deleted["staff"], scored["staff"]);
    assert_eq!(
        measure(&deleted, 1)["measure"],
        measure(&scored, 2)["measure"]
    );
    for (track, level) in [(0, "p"), (1, "ff")] {
        let prior = bar(&scored, track, 2);
        assert!(prior.get("dynamics").is_none());
        assert!(prior.get("explicitClef").is_none());
        assert!(prior.get("explicitKey").is_none());
        let mut successor = prior.clone();
        // Deleting the opening marks writes their context on the new downbeat.
        successor["explicitClef"] = json!(true);
        successor["explicitKey"] = json!(true);
        successor["dynamics"] = json!([{"onset":"0","voice":null,"level":level}]);
        assert_eq!(bar(&deleted, track, 1), &successor);
    }
    velocity(&mut wire, &deleted, 0);

    let restored = wire.done(submit(&deleted, 6, json!({"do":"undo"}), 1))["page"].clone();
    assert_eq!(restored["score"]["parts"], inserted["score"]["parts"]);
    assert_eq!(restored["score"]["measures"], inserted["score"]["measures"]);
    let redone = wire.done(submit(&restored, 7, json!({"do":"redo"}), 1))["page"].clone();
    assert_eq!(redone["score"]["parts"], deleted["score"]["parts"]);
    velocity(&mut wire, &redone, 0);
}

#[test]
fn multipart_refuses_any_sibling_outside_the_guitar_profile() {
    let standard = Tuning::standard_guitar();
    let drop_d = Tuning::new(drop_d_strings()).unwrap();
    let variants = [
        (
            "piano",
            InstrumentAssignment::piano(),
            vec![make_staff(2, &[1])],
        ),
        (
            "drop D",
            InstrumentAssignment::guitar(drop_d, Fret::new(24), Capo::NONE).unwrap(),
            vec![make_staff(2, &[1])],
        ),
        (
            "concert pitch",
            InstrumentAssignment::fretted_instrument(
                standard.clone(),
                Fret::new(22),
                Capo::NONE,
                Transposition::CONCERT,
            )
            .unwrap(),
            vec![make_staff(2, &[1])],
        ),
        (
            "two staves",
            guitar(),
            vec![make_staff(2, &[1]), make_staff(3, &[1])],
        ),
        ("voice 2", guitar(), vec![make_staff(2, &[2])]),
        ("voice 5", guitar(), vec![make_staff(2, &[1, 5])]),
        (
            "21-fret neck with capo",
            InstrumentAssignment::guitar(standard.clone(), Fret::new(21), Capo::at_fret(2))
                .unwrap(),
            vec![make_staff(2, &[1])],
        ),
        (
            "21-fret neck with extra voice",
            InstrumentAssignment::guitar(standard, Fret::new(21), Capo::NONE).unwrap(),
            vec![make_staff(2, &[1, 2])],
        ),
    ];
    for (name, instrument, staves) in variants {
        let library = Library::new();
        make_saved_score(
            &library,
            vec![
                make_part(1, guitar(), [make_staff(1, &[1])]),
                make_part(2, instrument, staves),
            ],
            3,
        );
        let mut wire = Wire::start(Some(&library.0), FIRST);
        let page = open_saved(&mut wire);
        let edited = wire.done(edit(&page, 2, insert_fret(&page, 0, 1, 0), 1))["page"].clone();
        let refused = wire.refused(bars(&edited, 3, "cut", 1, 1), "unsupportedBarScore");
        assert_eq!(refused, edited, "{name}");
        let undone = wire.done(submit(&refused, 3, json!({"do":"undo"}), 1))["page"].clone();
        assert!(music(&undone, 0, 1).is_empty(), "{name}");
        assert_eq!(undone["canUndo"], false, "{name}");
        assert_eq!(undone["canRedo"], true, "{name}");
    }
}

#[test]
fn multipart_accepts_capo_sparse_voices_and_the_original_one_voice_neck() {
    let variants = [
        (
            InstrumentAssignment::standard_guitar(Capo::at_fret(2)).unwrap(),
            vec![1],
        ),
        (guitar(), vec![1, 2]),
        (guitar(), vec![4, 1]),
        (
            InstrumentAssignment::guitar(Tuning::standard_guitar(), Fret::new(21), Capo::NONE)
                .unwrap(),
            vec![1],
        ),
    ];
    for (instrument, voices) in variants {
        let library = Library::new();
        make_saved_score(
            &library,
            vec![
                make_part(1, guitar(), [make_staff(1, &[1])]),
                make_part(2, instrument, [make_staff(2, &voices)]),
            ],
            3,
        );
        let mut wire = Wire::start(Some(&library.0), FIRST);
        let page = open_saved(&mut wire);
        let copied = wire.done(bars(&page, 2, "copy", 1, 1))["page"].clone();
        assert_eq!(copied["score"], page["score"]);
        assert_eq!(copied["clipboard"], json!({"token":op(2),"count":1}));
    }
}

#[test]
fn all_tracks_share_one_bar_command_budget() {
    let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
    for count in [8, 9] {
        let library = Library::new();
        let parts = (1..=count)
            .map(|track| {
                let events = (1..=9).flat_map(|bar| {
                    (0..4).map(move |beat| {
                        let id =
                            EventId::new(100 * track + 4 * u128::from(bar) + beat as u128).unwrap();
                        Event::rest(id, position(bar, beat), quarter).unwrap()
                    })
                });
                let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
                let staff = Staff::new(StaffId::new(track).unwrap(), [voice]).unwrap();
                make_part(track, guitar(), [staff])
            })
            .collect();
        make_saved_score(&library, parts, 9);
        let mut wire = Wire::start(Some(&library.0), FIRST);
        let page = open_saved(&mut wire);
        let before = ok(wire.call(read(&page, staff(&page, 0), 1)));
        if count == 9 {
            assert_eq!(
                wire.refused(bars(&before, 2, "copy", 1, 1), "unsupportedBarScore"),
                before
            );
            continue;
        }
        assert_eq!(
            wire.refused(bars(&before, 2, "copy", 1, 9), "barEditLimit"),
            before
        );
        let copied = wire.done(bars(&before, 2, "copy", 1, 8))["page"].clone();
        assert_eq!(copied["clipboard"]["count"], 8);
        assert_eq!(copied["score"], before["score"]);
        assert_eq!(
            wire.refused(bars(&copied, 3, "duplicate", 1, 8), "barEditLimit"),
            copied
        );
        let cut = wire.done(bars(&copied, 3, "cut", 1, 8))["page"].clone();
        assert_eq!(cut["score"]["measures"], before["score"]["measures"]);
        for track in 0..8 {
            assert!(music(&cut, track, 1).is_empty());
            assert_eq!(music(&cut, track, 9), music(&before, track, 9));
        }
        let undone = wire.done(submit(&cut, 4, json!({"do":"undo"}), 1))["page"].clone();
        assert_eq!(undone["score"]["parts"], before["score"]["parts"]);
    }
}
