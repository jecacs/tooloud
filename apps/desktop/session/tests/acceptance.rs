//! Acceptance of the desktop session through its only door: one line of JSON
//! in, one line of JSON out, as `apps/desktop/src/session/protocol.ts` says.
//!
//! Every expected value is a literal from the assignment or from music. Nothing
//! here looks inside the session, so these tests stay valid when it changes.

use librecompose_desktop_session::Host;
use serde_json::{Value, json};

// ---------------------------------------------------------------- the calls

/// Sends one call and returns the parsed answer.
fn call(host: &mut Host, call: &Value) -> Value {
    let answer = host.answer(&call.to_string());
    assert!(
        !answer.trim_end().contains('\n'),
        "one line answers one line: {answer}"
    );
    serde_json::from_str(&answer).unwrap_or_else(|error| panic!("{error} in {answer}"))
}

/// The value of an answer that must not be an error.
fn ok(answer: Value) -> Value {
    match answer.get("ok") {
        Some(value) => value.clone(),
        None => panic!("the call failed: {answer}"),
    }
}

/// Checks that a call was turned down with a reason and a message.
fn assert_error(answer: &Value) {
    assert_eq!(answer.get("ok"), None, "this call must fail: {answer}");
    assert_ne!(text(&answer["error"]["reason"]), "");
    assert_ne!(text(&answer["error"]["message"]), "");
}

fn text(value: &Value) -> &str {
    match value.as_str() {
        Some(text) => text,
        None => panic!("expected a string, found {value}"),
    }
}

fn list(value: &Value) -> &[Value] {
    match value.as_array() {
        Some(list) => list,
        None => panic!("expected a list, found {value}"),
    }
}

fn window(first: u64, count: u64) -> Value {
    json!({
        "first": first, "count": count, "step": value("quarter"),
        "staff": null, "voice": 1, "caret": null,
    })
}

fn value(base: &str) -> Value {
    json!({"base": base, "dots": 0, "tuplet": null})
}

fn stop(string: u8, fret: u8) -> Value {
    json!({"string": string, "fret": fret})
}

fn pitch(step: &str, alteration: i8, octave: i8) -> Value {
    json!({"step": step, "alteration": alteration, "octave": octave})
}

fn insert_fret(at: Value, base: &str, string: u8, fret: u8) -> Value {
    json!({"do": "insertFret", "at": at, "value": value(base), "stop": stop(string, fret)})
}

fn insert_written(at: Value, pitch: Value, string: Option<u8>) -> Value {
    json!({
        "do": "insertWritten", "at": at, "value": value("quarter"),
        "pitch": pitch, "string": string,
    })
}

fn insert_rest(at: Value, base: &str) -> Value {
    json!({"do": "insertRest", "at": at, "value": value(base)})
}

fn add_fret(event: &str, string: u8, fret: u8) -> Value {
    json!({"do": "addFret", "event": event, "stop": stop(string, fret)})
}

fn add_written(event: &str, pitch: Value, string: Option<u8>) -> Value {
    json!({"do": "addWritten", "event": event, "pitch": pitch, "string": string})
}

fn change_fret(note: &str, string: u8, fret: u8) -> Value {
    json!({"do": "changeFret", "note": note, "stop": stop(string, fret)})
}

fn change_pitch(note: &str, pitch: Value, string: Option<u8>) -> Value {
    json!({"do": "changePitch", "note": note, "pitch": pitch, "string": string})
}

fn change_duration(event: &str, base: &str) -> Value {
    json!({"do": "changeDuration", "event": event, "value": value(base)})
}

fn edit(edits: impl Into<Vec<Value>>) -> Value {
    json!({"do": "edit", "edits": edits.into()})
}

fn undo() -> Value {
    json!({"do": "undo"})
}

fn redo() -> Value {
    json!({"do": "redo"})
}

// ------------------------------------------------- one score on the desktop

/// An open score with what a desktop keeps of it: the page it shows and the
/// window it asks for.
struct Desk {
    host: Host,
    page: Value,
    window: Value,
    operations: u128,
}

impl Desk {
    fn open(score: &str) -> Self {
        Self::open_on(Host::default(), score)
    }

    fn open_on(mut host: Host, score: &str) -> Self {
        let window = window(1, 8);
        let opened = call(
            &mut host,
            &json!({"call": "open", "score": score, "page": window}),
        );
        let page = ok(opened);
        check(&page);
        Self {
            host,
            page,
            window,
            operations: 0,
        }
    }

    /// Shows other bars, or the same ones with another caret.
    fn read(&mut self, window: Value) {
        let read = json!({"call": "read", "session": self.session(), "page": window});
        self.page = ok(call(&mut self.host, &read));
        self.window = window;
        check(&self.page);
    }

    /// A new intent on the revision that the page shows.
    fn intent(&mut self, action: Value) -> Value {
        self.operations += 1;
        json!({
            "session": self.session(), "expected": self.page["score"]["revision"],
            "operation": format!("{:032x}", self.operations), "action": action,
        })
    }

    /// Sends an intent, shows the page that comes back and returns the reply.
    fn send(&mut self, intent: &Value) -> Value {
        let submit = json!({"call": "submit", "intent": intent, "page": self.window});
        let submitted = ok(call(&mut self.host, &submit));
        self.page = submitted["page"].clone();
        check(&self.page);
        submitted["reply"].clone()
    }

    fn submit(&mut self, action: Value) -> Value {
        let intent = self.intent(action);
        self.send(&intent)
    }

    /// Submits an action that must be accepted and returns what it changed.
    fn done(&mut self, action: Value) -> Value {
        let reply = self.submit(action);
        assert_eq!(reply["result"], "done", "{reply}");
        reply["change"].clone()
    }

    /// Submits an action that must be refused and returns the refusal. The
    /// revision, both history flags and all music with its names must stay.
    fn refused(&mut self, action: Value) -> Value {
        let before = self.state();
        let reply = self.submit(action.clone());
        assert_eq!(reply["result"], "refused", "{action} gave {reply}");
        assert_eq!(self.state(), before, "{action} left a trace");
        let refusal = &reply["refusal"];
        assert_ne!(text(&refusal["reason"]), "");
        assert_ne!(text(&refusal["message"]), "");
        refusal.clone()
    }

    fn session(&self) -> &Value {
        &self.page["score"]["session"]
    }

    fn revision(&self) -> u64 {
        text(&self.page["score"]["revision"]).parse().unwrap()
    }

    /// Whether Undo and Redo are possible.
    fn history(&self) -> (bool, bool) {
        let flag = |name: &str| self.page[name].as_bool().unwrap();
        (flag("canUndo"), flag("canRedo"))
    }

    /// All that a refused or repeated call must leave alone.
    fn state(&self) -> State {
        let score = Whole(self.page["score"].clone());
        (self.revision(), self.history(), self.music(), score)
    }

    /// The caret as a bar number and an onset.
    fn caret(&self) -> (u64, &str) {
        let index = self.page["caret"].as_u64().unwrap() as usize;
        let stop = &list(&self.page["stops"])[index];
        (stop["number"].as_u64().unwrap(), text(&stop["onset"]))
    }

    /// A place in voice 1 of the staff that the page shows.
    fn at(&self, bar: u64, onset: &str) -> Value {
        let measure = list(&self.page["score"]["measures"])
            .iter()
            .find(|head| head["number"] == bar)
            .unwrap_or_else(|| panic!("the page shows no bar {bar}"));
        json!({
            "staff": self.page["staff"], "voice": 1,
            "measure": measure["measure"], "onset": onset,
        })
    }

    /// The notes and rests of the page the way the assignment writes them, for
    /// example "bar 1 at 0, quarter: F♯5 F♯4 66 1/2" for the written pitch, the
    /// sounding pitch, the MIDI number and string/fret. A chord takes one line
    /// for each note, the highest first.
    fn music(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for (number, cell) in cells(&self.page) {
            let onset = text(&cell["onset"]);
            let place = format!("bar {number} at {onset}, {}", spelled(&cell["value"]));
            match text(&cell["kind"]) {
                "notes" => {
                    let mut notes: Vec<&Value> = list(&cell["notes"]).iter().collect();
                    notes.sort_by_key(|note| -note["midi"].as_i64().unwrap_or(0));
                    lines.extend(notes.iter().map(|note| format!("{place}: {}", sound(note))));
                }
                "rest" => lines.push(format!("{place}: rest")),
                "space" => {}
                other => panic!("no cell is called {other}"),
            }
        }
        lines
    }

    /// The names of the event and of the note, for each note of the page.
    fn names(&self) -> Vec<(String, String)> {
        let name = |value: &Value| text(value).to_owned();
        cells(&self.page)
            .filter(|(_, cell)| cell["kind"] == "notes")
            .flat_map(|(_, cell)| {
                list(&cell["notes"])
                    .iter()
                    .map(move |note| (name(&cell["event"]), name(&note["note"])))
            })
            .collect()
    }

    /// The empty time of one bar in voice 1, as onsets and ends in quarters.
    fn empty(&self, bar: u64) -> Vec<(f64, f64)> {
        let mut spans: Vec<(u64, u64)> = Vec::new();
        for (_, cell) in
            cells(&self.page).filter(|(number, cell)| *number == bar && cell["kind"] == "space")
        {
            let from = ticks(&cell["onset"]);
            let to = from + length(&cell["value"]);
            match spans.last_mut() {
                Some(last) if last.1 == from => last.1 = to,
                _ => spans.push((from, to)),
            }
        }
        let quarters = |ticks: u64| ticks as f64 / QUARTER as f64;
        spans
            .iter()
            .map(|span| (quarters(span.0), quarters(span.1)))
            .collect()
    }
}

type State = (u64, (bool, bool), Vec<String>, Whole);

/// The whole score with all of its names. A failed comparison prints the parts
/// of [`State`] that a reader can use instead of this one.
#[derive(Clone, PartialEq)]
struct Whole(Value);

impl std::fmt::Debug for Whole {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("and the rest of the score")
    }
}

fn staves(page: &Value) -> impl Iterator<Item = &Value> {
    list(&page["score"]["parts"])
        .iter()
        .flat_map(|part| list(&part["staves"]))
}

/// Every cell of the page with its bar number, staff by staff.
fn cells(page: &Value) -> impl Iterator<Item = (u64, &Value)> {
    staves(page).flat_map(|staff| {
        let heads = list(&page["score"]["measures"]);
        heads
            .iter()
            .zip(list(&staff["bars"]))
            .flat_map(|(head, bar)| {
                let number = head["number"].as_u64().unwrap();
                list(&bar["voices"])
                    .iter()
                    .flat_map(|voice| list(&voice["cells"]))
                    .map(move |cell| (number, cell))
            })
    })
}

fn notes(page: &Value) -> impl Iterator<Item = &Value> {
    cells(page)
        .filter(|(_, cell)| cell["kind"] == "notes")
        .flat_map(|(_, cell)| list(&cell["notes"]))
}

/// The names of the event and of the first note that an edit created.
fn created(change: &Value) -> (String, String) {
    let first = |kind: &str| text(&list(&change[kind])[0]).to_owned();
    (first("events"), first("notes"))
}

fn sound(note: &Value) -> String {
    let stop = match &note["stop"] {
        Value::Null => "no stop".to_owned(),
        stop => format!("{}/{}", stop["string"], stop["fret"]),
    };
    let midi = &note["midi"];
    format!(
        "{} {} {midi} {stop}",
        named(&note["written"]),
        named(&note["sounding"])
    )
}

fn named(pitch: &Value) -> String {
    if pitch.is_null() {
        return "unpitched".to_owned();
    }
    let sign = match pitch["alteration"].as_i64() {
        Some(-2) => "♭♭",
        Some(-1) => "♭",
        Some(0) => "",
        Some(1) => "♯",
        Some(2) => "♯♯",
        _ => panic!("no such alteration in {pitch}"),
    };
    format!("{}{sign}{}", text(&pitch["step"]), pitch["octave"])
}

fn spelled(value: &Value) -> String {
    let dots = value["dots"].as_u64().unwrap() as usize;
    format!("{}{}", text(&value["base"]), ".".repeat(dots))
}

// ------------------------------------------------ what holds for every page

/// A quarter note in ticks. All values and tuplets of the examples divide it.
const QUARTER: u64 = 53_760;

fn ticks(exact: &Value) -> u64 {
    let (over, under) = text(exact).split_once('/').unwrap_or((text(exact), "1"));
    let over: u64 = over.parse().unwrap();
    let under: u64 = under.parse().unwrap();
    assert_eq!(over * QUARTER % under, 0, "{exact} is too fine for ticks");
    over * QUARTER / under
}

fn length(value: &Value) -> u64 {
    let base = match text(&value["base"]) {
        "whole" => 4 * QUARTER,
        "half" => 2 * QUARTER,
        "quarter" => QUARTER,
        "eighth" => QUARTER / 2,
        "sixteenth" => QUARTER / 4,
        "thirtySecond" => QUARTER / 8,
        "sixtyFourth" => QUARTER / 16,
        "hundredTwentyEighth" => QUARTER / 32,
        other => panic!("no note is called {other}"),
    };
    let dots = value["dots"].as_u64().unwrap();
    let dotted = (0..=dots).map(|dot| base >> dot).sum::<u64>();
    match &value["tuplet"] {
        Value::Null => dotted,
        tuplet => dotted * tuplet["normal"].as_u64().unwrap() / tuplet["actual"].as_u64().unwrap(),
    }
}

/// Checks what a page must keep whatever happened before it: exact revisions,
/// voices that fill their bar without a gap or an overlap, frets only on a
/// fretted instrument, names that stand for one thing each, and a caret.
fn check(page: &Value) {
    let score = &page["score"];
    let revision = text(&score["revision"]);
    let digits = revision.parse::<u64>().map(|number| number.to_string());
    assert_eq!(
        digits.as_deref(),
        Ok(revision),
        "a revision is a decimal u64"
    );

    let heads = list(&score["measures"]);
    let mut seen = std::collections::HashSet::new();
    for part in list(&score["parts"]) {
        let fretted = part["instrument"]["kind"] == "fretted";
        for staff in list(&part["staves"]) {
            let bars = list(&staff["bars"]);
            assert_eq!(bars.len(), heads.len(), "one bar for each measure");
            for (head, bar) in heads.iter().zip(bars) {
                assert_eq!(head["measure"], bar["measure"]);
                for voice in list(&bar["voices"]) {
                    let cells = list(&voice["cells"]);
                    let mut time = 0;
                    for cell in cells {
                        let onset = ticks(&cell["onset"]);
                        assert_eq!(onset, time, "a hole or overlap at {cell}");
                        time = onset + length(&cell["value"]);
                        assert!(cell["event"].is_null() || seen.insert(text(&cell["event"])));
                    }
                    if let Some(beats) = head["meter"]["beats"].as_u64() {
                        let unit = head["meter"]["unit"].as_u64().unwrap();
                        let end = beats * 4 * QUARTER / unit;
                        assert_eq!(time, end, "bar {head} must be full");
                    }
                }
            }
        }
        for note in list(&part["staves"])
            .iter()
            .flat_map(|staff| list(&staff["bars"]))
            .flat_map(|bar| list(&bar["voices"]))
            .flat_map(|voice| list(&voice["cells"]))
            .filter(|cell| cell["kind"] == "notes")
            .flat_map(|cell| list(&cell["notes"]))
        {
            assert_eq!(note["stop"].is_null(), !fretted, "{note}");
            assert!(seen.insert(text(&note["note"])), "two notes share a name");
        }
    }

    let stops = list(&page["stops"]);
    let caret = page["caret"].as_u64().unwrap() as usize;
    assert!(caret < stops.len(), "the caret stands on one of the stops");
}

// ---------------------------------------------------- the example of the task

#[test]
fn the_guitar_example_is_eight_empty_bars_of_g_major() {
    let desk = Desk::open("guitar");
    let score = &desk.page["score"];

    assert_eq!(score["measureCount"], 8);
    let heads = list(&score["measures"]);
    let numbers: Vec<_> = heads.iter().map(|head| head["number"].as_u64()).collect();
    assert_eq!(numbers, (1..=8).map(Some).collect::<Vec<_>>());
    let common_time = json!({"beats": 4, "unit": 4});
    assert!(heads.iter().all(|head| head["meter"] == common_time));

    let parts = list(&score["parts"]);
    assert_eq!(parts.len(), 1);
    assert_eq!(
        parts[0]["instrument"],
        json!({
            "kind": "fretted", "capo": 0, "highestFret": 22,
            "strings": [
                {"string": 1, "open": pitch("E", 0, 4), "midi": 64},
                {"string": 2, "open": pitch("B", 0, 3), "midi": 59},
                {"string": 3, "open": pitch("G", 0, 3), "midi": 55},
                {"string": 4, "open": pitch("D", 0, 3), "midi": 50},
                {"string": 5, "open": pitch("A", 0, 2), "midi": 45},
                {"string": 6, "open": pitch("E", 0, 2), "midi": 40},
            ],
        })
    );
    let bars = staves(&desk.page).flat_map(|staff| list(&staff["bars"]));
    assert!(bars.into_iter().all(|bar| bar["writtenKey"] == 1));

    // Nothing is written yet. Empty time is no rest.
    assert_eq!(desk.music(), [""; 0]);
    assert!((1..=8).all(|bar| desk.empty(bar) == [(0.0, 4.0)]));
    assert_eq!(desk.history(), (false, false));
}

/// On a treble staff the bottom line is E4, the middle line B4, the top space
/// E5 and the top line F5, which G major raises. The guitar reads these places
/// as written pitches.
#[test]
fn the_places_of_the_guitar_staff_are_written_pitches_in_g_major() {
    let desk = Desk::open("guitar");
    let staff = staves(&desk.page).next().unwrap();
    let ladder = list(&list(&staff["bars"])[0]["ladder"]);
    let on = |place: i64| {
        let rung = ladder.iter().find(|rung| rung["place"] == place);
        named(&rung.unwrap_or_else(|| panic!("no place {place}"))["pitch"])
    };

    assert_eq!(on(0), "E4");
    assert_eq!(on(1), "F♯4");
    assert_eq!(on(4), "B4");
    assert_eq!(on(7), "E5");
    assert_eq!(on(8), "F♯5");
}

// ------------------------------------------------------------------- case A

#[test]
fn one_note_keeps_its_names_through_a_fret_a_string_undo_and_redo() {
    let mut desk = Desk::open("guitar");
    let start = desk.revision();

    let change = desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)]));
    let (event, note) = created(&change);
    assert_eq!(change["kind"], "edited");
    assert_eq!(change["notes"], json!([note]));
    assert_eq!(change["events"], json!([event]));
    assert_eq!(desk.revision(), start + 1);
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: E5 E4 64 1/0"]);
    assert_eq!(desk.names(), [(event.clone(), note.clone())]);
    assert_eq!(desk.history(), (true, false));

    let actions = [
        edit([change_fret(&note, 1, 2)]),
        edit([change_pitch(&note, pitch("F", 1, 5), Some(2))]),
        undo(),
        redo(),
    ];
    let expected = [
        ("edited", "F♯5 F♯4 66 1/2", (true, false)),
        ("edited", "F♯5 F♯4 66 2/7", (true, false)),
        ("undone", "F♯5 F♯4 66 1/2", (true, true)),
        ("redone", "F♯5 F♯4 66 2/7", (true, false)),
    ];
    for (revision, (action, (kind, sound, history))) in
        (start + 2..).zip(actions.into_iter().zip(expected))
    {
        let reply = desk.submit(action);

        assert_eq!(reply["result"], "done", "{reply}");
        assert_eq!(reply["revision"], revision.to_string());
        assert_eq!(reply["change"]["kind"], kind);
        assert_eq!(desk.revision(), revision);
        assert_eq!(desk.music(), [format!("bar 1 at 0, quarter: {sound}")]);
        assert_eq!(desk.names(), [(event.clone(), note.clone())]);
        assert_eq!(desk.history(), history);
    }
}

/// G♭ and F♯ share a fret. The key would write F♯, so a move that lost the
/// spelling would show it.
#[test]
fn a_move_to_another_string_keeps_the_spelling() {
    let mut desk = Desk::open("guitar");
    let g_flat = pitch("G", -1, 5);
    let on_string_1 = insert_written(desk.at(1, "0"), g_flat.clone(), Some(1));
    let (_, note) = created(&desk.done(edit([on_string_1])));
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: G♭5 G♭4 66 1/2"]);

    desk.done(edit([change_fret(&note, 2, 7)]));
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: G♭5 G♭4 66 2/7"]);

    desk.done(edit([change_pitch(&note, g_flat, Some(3))]));
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: G♭5 G♭4 66 3/11"]);
}

// ------------------------------------------------------------------- case B

/// Leaves out the names, which differ between two sessions.
fn nameless(value: &Value) -> Value {
    const NAMES: [&str; 6] = ["session", "part", "staff", "measure", "event", "note"];
    match value {
        Value::Object(fields) => fields
            .iter()
            .filter(|(key, _)| !NAMES.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), nameless(value)))
            .collect(),
        Value::Array(items) => items.iter().map(nameless).collect(),
        other => other.clone(),
    }
}

#[test]
fn the_staff_and_the_tab_enter_the_same_music() {
    let mut tab = Desk::open("guitar");
    let mut staff = Desk::open("guitar");
    tab.done(edit([insert_fret(tab.at(1, "0"), "quarter", 1, 0)]));
    let change = staff.done(edit([insert_written(
        staff.at(1, "0"),
        pitch("E", 0, 5),
        Some(1),
    )]));
    let (_, note) = created(&change);

    assert_eq!(staff.music(), ["bar 1 at 0, quarter: E5 E4 64 1/0"]);
    assert_eq!(nameless(&staff.page), nameless(&tab.page));

    // F♯5 on the staff shows fret 2 on the same string.
    staff.done(edit([change_pitch(&note, pitch("F", 1, 5), None)]));
    assert_eq!(staff.music(), ["bar 1 at 0, quarter: F♯5 F♯4 66 1/2"]);
}

#[test]
fn confirming_the_same_spelling_leaves_the_history_alone() {
    let mut desk = Desk::open("guitar");
    let (_, note) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)])));
    desk.done(edit([change_pitch(&note, pitch("F", 1, 5), None)]));
    desk.done(undo());
    let before = desk.state();
    assert_eq!(before.1, (true, true));

    for string in [None, Some(1)] {
        let change = desk.done(edit([change_pitch(&note, pitch("E", 0, 5), string)]));
        assert_eq!(change["kind"], "unchanged");
        assert_eq!(desk.state(), before);
    }

    // Redo still leads to the pitch that was undone.
    desk.done(redo());
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: F♯5 F♯4 66 1/2"]);
}

/// D4 lies below the open first string, so the other five strings have it.
#[test]
fn a_pitch_that_its_string_cannot_play_offers_every_other_stop() {
    let mut desk = Desk::open("guitar");
    let (event, note) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)])));
    let revision = desk.revision();
    let d = pitch("D", 0, 5);

    let refusal = desk.refused(edit([change_pitch(&note, d.clone(), None)]));
    assert_eq!(
        refusal["choices"],
        json!([
            stop(2, 3),
            stop(3, 7),
            stop(4, 12),
            stop(5, 17),
            stop(6, 22)
        ])
    );
    // To cancel is to send nothing. The next look at the page finds the note
    // and the history as they were.
    let before = desk.state();
    desk.read(window(1, 8));
    assert_eq!(desk.state(), before);
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: E5 E4 64 1/0"]);

    desk.done(edit([change_pitch(&note, d, Some(3))]));
    assert_eq!(desk.revision(), revision + 1);
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: D5 D4 62 3/7"]);
    assert_eq!(desk.names(), [(event, note)]);

    // It was one step, and the fingering survives another look.
    desk.done(undo());
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: E5 E4 64 1/0"]);
    desk.done(redo());
    desk.read(window(1, 1));
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: D5 D4 62 3/7"]);
}

/// A refusal names "the stops that can play the requested pitch". That helps as
/// much while a note is being entered as when it is there already.
#[test]
fn a_new_note_on_a_string_that_cannot_play_it_offers_the_other_stops() {
    let mut desk = Desk::open("guitar");
    let d = pitch("D", 0, 5);
    let entered = insert_written(desk.at(1, "0"), d.clone(), Some(1));
    let refusal = desk.refused(edit([entered.clone()]));
    let stops = json!([
        stop(2, 3),
        stop(3, 7),
        stop(4, 12),
        stop(5, 17),
        stop(6, 22)
    ]);
    assert_eq!(refusal["choices"], stops);

    // The same in the place of a rest, which stays until a string is chosen.
    let change = desk.done(edit([insert_rest(desk.at(1, "0"), "quarter")]));
    let gone = json!({"do": "deleteEvent", "event": change["events"][0]});
    let refusal = desk.refused(edit([gone, entered]));
    assert_eq!(refusal["choices"], stops);
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: rest"]);
    desk.done(undo());

    // One of them enters the note.
    desk.done(edit([insert_written(desk.at(1, "0"), d, Some(4))]));
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: D5 D4 62 4/12"]);
}

/// Written E5 sounds as the open first string. The sixth one would need fret 24,
/// two more than there are.
#[test]
fn a_new_note_without_a_string_asks_for_one() {
    let mut desk = Desk::open("guitar");
    let entered = insert_written(desk.at(1, "0"), pitch("E", 0, 5), None);
    let refusal = desk.refused(edit([entered]));
    assert_eq!(refusal["reason"], "chooseString");
    let stops = json!([stop(1, 0), stop(2, 5), stop(3, 9), stop(4, 14), stop(5, 19)]);
    assert_eq!(refusal["choices"], stops);
}

/// B4 and G4 have a place on the second and on the third string, but each of
/// these sounds only one note at a time.
#[test]
fn a_chord_offers_only_the_strings_that_it_leaves_free() {
    let mut desk = Desk::open("guitar");
    let (chord, _) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 2, 5)])));

    let b = pitch("B", 0, 4);
    let free = json!([stop(3, 4), stop(4, 9), stop(5, 14), stop(6, 19)]);
    // The first string begins above B4, so to ask for it is to ask again.
    for string in [None, Some(1)] {
        let refusal = desk.refused(edit([add_written(&chord, b.clone(), string)]));
        assert_eq!(refusal["reason"], "chooseString");
        assert_eq!(refusal["choices"], free);
    }
    desk.done(edit([add_written(&chord, b, Some(3))]));

    let g = pitch("G", 0, 4);
    let refusal = desk.refused(edit([add_written(&chord, g.clone(), None)]));
    assert_eq!(refusal["reason"], "chooseString");
    assert_eq!(
        refusal["choices"],
        json!([stop(4, 5), stop(5, 10), stop(6, 15)])
    );
    desk.done(edit([add_written(&chord, g, Some(4))]));

    assert_eq!(
        desk.music(),
        [
            "bar 1 at 0, quarter: E5 E4 64 2/5",
            "bar 1 at 0, quarter: B4 B3 59 3/4",
            "bar 1 at 0, quarter: G4 G3 55 4/5",
        ]
    );
}

/// A string that plays another note of the chord is not free for a changed
/// pitch either. To ask for it by name is still allowed, and reported.
#[test]
fn a_changed_note_of_a_chord_is_offered_only_free_strings() {
    let mut desk = Desk::open("guitar");
    let (chord, high) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)])));
    desk.done(edit([add_fret(&chord, 2, 0)]));

    let refusal = desk.refused(edit([change_pitch(&high, pitch("D", 0, 5), None)]));
    let free = json!([stop(3, 7), stop(4, 12), stop(5, 17), stop(6, 22)]);
    assert_eq!(refusal["reason"], "chooseString");
    assert_eq!(refusal["choices"], free);
}

/// The caret stands on string 1, which plays the E already. F sharp would fit there.
#[test]
fn a_new_note_of_a_chord_does_not_take_a_string_that_sounds() {
    let mut desk = Desk::open("guitar");
    let (chord, _) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)])));
    let refusal = desk.refused(edit([add_written(&chord, pitch("F", 1, 5), Some(1))]));
    assert_eq!(refusal["reason"], "chooseString");
    let free = json!([stop(2, 7), stop(3, 11), stop(4, 16), stop(5, 21)]);
    assert_eq!(refusal["choices"], free);
}

#[test]
fn a_batch_can_replace_a_chord_tone_on_the_string_it_frees() {
    let mut desk = Desk::open("guitar");
    let (chord, low) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 2, 0)])));
    let high = desk.done(edit([add_fret(&chord, 1, 0)]))["notes"][0].clone();
    let revision = desk.revision();

    let change = desk.done(edit([
        json!({"do": "deleteNote", "note": high}),
        add_written(&chord, pitch("F", 1, 5), Some(1)),
    ]));
    let new = text(&change["notes"][0]).to_owned();
    assert_ne!(new, high);
    assert_eq!(desk.revision(), revision + 1);
    assert_eq!(
        desk.music(),
        [
            "bar 1 at 0, quarter: F♯5 F♯4 66 1/2",
            "bar 1 at 0, quarter: B4 B3 59 2/0",
        ]
    );
    assert!(desk.names().contains(&(chord.clone(), low)));
    assert!(desk.names().contains(&(chord.clone(), new)));

    desk.done(undo());
    assert_eq!(desk.names().len(), 2);
    assert!(desk.names().contains(&(chord, text(&high).to_owned())));
}

#[test]
fn a_batch_offers_only_strings_still_free_at_the_failed_edit() {
    let mut desk = Desk::open("guitar");
    let (chord, high) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)])));

    let refusal = desk.refused(edit([
        add_fret(&chord, 2, 0),
        add_written(&chord, pitch("F", 1, 5), Some(2)),
    ]));
    assert_eq!(refusal["reason"], "chooseString");
    assert_eq!(
        refusal["choices"],
        json!([stop(3, 11), stop(4, 16), stop(5, 21)])
    );

    let refusal = desk.refused(edit([
        add_fret(&chord, 2, 0),
        change_pitch(&high, pitch("D", 0, 5), None),
    ]));
    assert_eq!(refusal["reason"], "chooseString");
    assert_eq!(
        refusal["choices"],
        json!([stop(3, 7), stop(4, 12), stop(5, 17), stop(6, 22)])
    );
}

#[test]
fn a_triple_sharp_and_a_string_above_the_first_are_refused_in_plain_words() {
    let mut desk = Desk::open("guitar");
    let (_, note) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)])));
    desk.done(edit([change_pitch(&note, pitch("E", 2, 5), None)]));
    let refusal = desk.refused(edit([change_pitch(&note, pitch("E", 3, 5), None)]));
    assert_eq!(
        refusal["message"],
        "A note has at most two sharps or two flats."
    );
    let refusal = desk.refused(edit([change_pitch(&note, pitch("E", -128, 5), None)]));
    assert_eq!(refusal["reason"], "pitchOutOfRange");
    let refusal = desk.refused(edit([change_pitch(&note, pitch("E", 2, 5), Some(0))]));
    assert_eq!(refusal["message"], "There is no string above string 1.");
}

/// Only the sixth string reaches down to F3, and the chord has a note there.
#[test]
fn a_chord_without_a_free_string_for_a_pitch_offers_none() {
    let mut desk = Desk::open("guitar");
    let (chord, _) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 6, 0)])));
    let refusal = desk.refused(edit([add_written(&chord, pitch("F", 0, 3), None)]));
    assert_eq!(refusal["choices"], json!([]));
}

#[test]
fn a_pitch_below_the_guitar_offers_no_stop() {
    let mut desk = Desk::open("guitar");
    let (_, note) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 6, 0)])));
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: E3 E2 40 6/0"]);

    let refusal = desk.refused(edit([change_pitch(&note, pitch("D", 0, 3), None)]));
    assert_eq!(refusal["choices"], json!([]));
}

#[test]
fn a_rest_is_an_event_a_chord_is_one_event_and_the_gap_stays_empty() {
    let mut desk = Desk::open("guitar");
    desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)]));
    let change = desk.done(edit([insert_rest(desk.at(1, "1"), "quarter")]));
    assert_eq!(list(&change["events"]).len(), 1);
    assert_eq!(change["notes"], json!([]));
    let rest = change["events"][0].clone();

    let (chord, high) = created(&desk.done(edit([insert_fret(desk.at(1, "2"), "quarter", 1, 0)])));
    let change = desk.done(edit([add_fret(&chord, 2, 0)]));
    let low = text(&change["notes"][0]).to_owned();

    assert_eq!(
        desk.music(),
        [
            "bar 1 at 0, quarter: E5 E4 64 1/0",
            "bar 1 at 1, quarter: rest",
            "bar 1 at 2, quarter: E5 E4 64 1/0",
            "bar 1 at 2, quarter: B4 B3 59 2/0",
        ]
    );
    let shown: Vec<_> = cells(&desk.page)
        .filter(|(_, cell)| cell["kind"] == "rest")
        .map(|(_, cell)| cell["event"].clone())
        .collect();
    assert_eq!(shown, [rest]);
    let mut tones = desk.names().split_off(1);
    tones.sort();
    let mut expected = [(chord.clone(), high.clone()), (chord, low.clone())];
    expected.sort();
    assert_eq!(tones, expected);
    assert_ne!(high, low);
    assert_eq!(desk.empty(1), [(3.0, 4.0)]);
}

#[test]
fn a_fret_of_two_digits_is_one_step() {
    let mut desk = Desk::open("guitar");
    let start = desk.revision();

    desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 12)]));
    assert_eq!(desk.revision(), start + 1);
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: E6 E5 76 1/12"]);

    desk.done(undo());
    assert_eq!(desk.music(), [""; 0]);
    assert_eq!(desk.empty(1), [(0.0, 4.0)]);
    assert_eq!(desk.history(), (false, true));
}

/// The calls behind a short riff at the keyboard: two frets, a shorter value, a
/// rest, a chord and the last beat left open.
#[test]
fn a_short_riff_reads_back_as_it_was_played() {
    let mut desk = Desk::open("guitar");
    let (first, _) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 2)])));
    desk.done(edit([change_duration(&first, "eighth")]));
    desk.done(edit([insert_fret(desk.at(1, "1/2"), "eighth", 1, 12)]));
    let change = desk.done(edit([insert_rest(desk.at(1, "1"), "quarter")]));
    let rest = text(&change["events"][0]).to_owned();
    let (chord, _) = created(&desk.done(edit([insert_fret(desk.at(1, "2"), "quarter", 3, 0)])));
    desk.done(edit([add_fret(&chord, 4, 0)]));

    // G4 written sounds G3, 55. D4 written sounds D3, 50.
    let riff = [
        "bar 1 at 0, eighth: F♯5 F♯4 66 1/2",
        "bar 1 at 1/2, eighth: E6 E5 76 1/12",
        "bar 1 at 1, quarter: rest",
        "bar 1 at 2, quarter: G4 G3 55 3/0",
        "bar 1 at 2, quarter: D4 D3 50 4/0",
    ];
    assert_eq!(desk.music(), riff);
    assert_eq!(desk.empty(1), [(3.0, 4.0)]);

    // The chord is in the way of a longer rest.
    let refusal = desk.refused(edit([change_duration(&rest, "half")]));
    assert_eq!(refusal["reason"], "overlap");

    // Six steps back to the empty bar and six forward to the riff.
    for _ in 0..6 {
        desk.done(undo());
    }
    assert_eq!(desk.music(), [""; 0]);
    assert_eq!(desk.history(), (false, true));
    for _ in 0..6 {
        desk.done(redo());
    }
    assert_eq!(desk.music(), riff);
}

/// A third of a quarter has no exact decimal number, so an onset that went
/// through a floating-point number would miss its place.
#[test]
fn a_triplet_stands_on_exact_thirds() {
    let mut desk = Desk::open("guitar");
    let mut eighth_of_three = value("eighth");
    eighth_of_three["tuplet"] = json!({"actual": 3, "normal": 2});
    let mut thirds = window(1, 8);
    thirds["step"] = eighth_of_three.clone();
    desk.read(thirds);

    for onset in ["0", "1/3", "2/3"] {
        let mut note = insert_fret(desk.at(1, onset), "eighth", 1, 0);
        note["value"] = eighth_of_three.clone();
        desk.done(edit([note]));
    }
    let onsets: Vec<_> = cells(&desk.page)
        .filter(|(_, cell)| cell["kind"] == "notes")
        .map(|(_, cell)| (&cell["onset"], &cell["value"]))
        .collect();
    let [first, second, third] = [json!("0"), json!("1/3"), json!("2/3")];
    assert_eq!(
        onsets,
        [&first, &second, &third].map(|onset| (onset, &eighth_of_three))
    );
    assert_eq!(desk.empty(1), [(1.0, 4.0)]);
}

#[test]
fn a_gap_shorter_than_a_notated_rest_keeps_its_exact_insertion_points() {
    for (onset, halfway, tuplet) in [
        ("1/1000", "1/2000", json!({"actual": 125, "normal": 4})),
        // The large prime in the denominator does not fit the written tuplet.
        ("1/65537", "1/131074", Value::Null),
    ] {
        let mut desk = Desk::open("guitar");
        let at = desk.at(1, onset);
        let intent = desk.intent(edit([insert_fret(at.clone(), "quarter", 1, 0)]));
        let mut request = window(1, 8);
        request["caret"] = json!({"measure": at["measure"], "onset": halfway});
        // The common fixture assertions use ticks. This test checks exact fractions.
        let answer = ok(call(
            &mut desk.host,
            &json!({"call": "submit", "intent": intent, "page": request}),
        ));
        let reply = &answer["reply"];
        assert_eq!(reply["result"], "done", "{reply}");
        let page = &answer["page"];
        let stops = list(&page["stops"]);
        let caret = page["caret"].as_u64().unwrap() as usize;
        assert_eq!(stops[0]["onset"], "0");
        assert!(stops[0]["event"].is_null());
        assert_eq!(stops[caret]["onset"], halfway);
        assert!(stops[caret]["event"].is_null());
        assert_eq!(stops[caret]["within"], 0.5);
        assert_eq!(stops[caret + 1]["onset"], onset);
        assert_eq!(stops[caret + 1]["event"], reply["change"]["events"][0]);
        let gap = cells(page).next().unwrap().1;
        assert_eq!(gap["kind"], "space");
        assert_eq!(gap["onset"], "0");
        assert_eq!(gap["value"]["base"], "hundredTwentyEighth");
        assert_eq!(gap["value"]["tuplet"], tuplet);
    }
}

#[test]
fn a_large_onset_fraction_keeps_the_nearby_input_grid() {
    let mut desk = Desk::open("guitar");
    let onset = "400000000000000001/1000000000000000007";
    let intent = desk.intent(edit([insert_fret(desk.at(1, onset), "quarter", 1, 0)]));
    let mut page = window(1, 1);
    page["step"] = value("hundredTwentyEighth");
    let answer = ok(call(
        &mut desk.host,
        &json!({"call": "submit", "intent": intent, "page": page}),
    ));
    assert_eq!(answer["reply"]["result"], "done");
    let stops = list(&answer["page"]["stops"]);
    let note = stops
        .iter()
        .position(|stop| stop["onset"] == onset)
        .expect("the exact onset has a stop");
    assert_eq!(stops[note - 1]["onset"], "3/8");
    assert_eq!(stops[note]["event"], answer["reply"]["change"]["events"][0]);
    // The note ends just below 1.4 quarters. The gap starts there, and
    // then has a stop on every 1/32 of a quarter.
    let after = &stops[note + 1..note + 6];
    assert_eq!(
        after
            .iter()
            .map(|stop| text(&stop["onset"]))
            .collect::<Vec<_>>(),
        [
            "1400000000000000008/1000000000000000007",
            "45/32",
            "23/16",
            "47/32",
            "3/2",
        ]
    );
    assert!(after.iter().all(|stop| stop["event"].is_null()));
}

#[test]
fn a_deleted_note_leaves_its_chord_and_comes_back_under_its_name() {
    let mut desk = Desk::open("guitar");
    let mut on_beat_one = window(1, 8);
    on_beat_one["caret"] = json!({"measure": desk.at(1, "0")["measure"], "onset": "0"});
    desk.read(on_beat_one);
    let (chord, high) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)])));
    let change = desk.done(edit([add_fret(&chord, 2, 0)]));
    let low = text(&change["notes"][0]).to_owned();
    let both = desk.names();

    desk.done(edit([json!({"do": "deleteNote", "note": high})]));
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: B4 B3 59 2/0"]);
    assert_eq!(desk.names(), [(chord.clone(), low.clone())]);
    desk.done(undo());
    assert_eq!(desk.names(), both);

    // Without its last note the chord is empty time and no rest. The caret
    // waits where the music was.
    desk.done(edit([
        json!({"do": "deleteNote", "note": high}),
        json!({"do": "deleteNote", "note": low}),
    ]));
    assert_eq!(desk.music(), [""; 0]);
    assert_eq!(desk.empty(1), [(0.0, 4.0)]);
    assert_eq!(desk.caret(), (1, "0"));
    desk.done(undo());
    assert_eq!(desk.names(), both);
    desk.done(edit([json!({"do": "deleteEvent", "event": chord})]));
    assert_eq!(desk.music(), [""; 0]);
}

/// A click that was meant for a note that is gone must not hit its successor.
#[test]
fn an_undone_note_never_lends_its_name_to_the_next_one() {
    let mut desk = Desk::open("guitar");
    let insert = |desk: &mut Desk| {
        let insert = insert_fret(desk.at(1, "0"), "quarter", 1, 0);
        created(&desk.done(edit([insert])))
    };
    let (old_event, old_note) = insert(&mut desk);
    desk.done(undo());
    let (event, note) = insert(&mut desk);
    assert_ne!(event, old_event);
    assert_ne!(note, old_note);

    desk.refused(edit([change_fret(&old_note, 1, 5)]));
    desk.refused(edit([change_duration(&old_event, "half")]));
}

// ----------------------------------------------------------------- refusals

/// E on the first beat and G on the second, with G undone, so that both history
/// flags are set and a trace in either stack would show.
fn between_undo_and_redo() -> (Desk, String) {
    let mut desk = Desk::open("guitar");
    let (_, note) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)])));
    desk.done(edit([insert_fret(desk.at(1, "1"), "quarter", 1, 3)]));
    desk.done(undo());
    assert_eq!(desk.history(), (true, true));
    (desk, note)
}

#[test]
fn invalid_music_is_refused_without_a_trace() {
    let (mut desk, note) = between_undo_and_redo();
    let fret =
        |desk: &Desk, onset: &str, fret: u8| insert_fret(desk.at(1, onset), "quarter", 1, fret);

    let past_the_neck = desk.refused(edit([fret(&desk, "2", 23)]));
    let past_the_bar = desk.refused(edit([fret(&desk, "7/2", 0)]));
    let overlap = desk.refused(edit([fret(&desk, "1/2", 0)]));
    assert_eq!(overlap["reason"], "overlap");
    assert_ne!(past_the_neck["reason"], past_the_bar["reason"]);
    assert_ne!(past_the_neck["reason"], overlap["reason"]);
    assert_ne!(past_the_bar["reason"], overlap["reason"]);

    // The same limits hold for an edit of a note that is there already.
    desk.refused(edit([change_fret(&note, 1, 23)]));
    desk.refused(edit([change_fret(&note, 7, 0)]));

    // Redo still brings back what was undone.
    desk.done(redo());
    assert_eq!(
        desk.music(),
        [
            "bar 1 at 0, quarter: E5 E4 64 1/0",
            "bar 1 at 1, quarter: G5 G4 67 1/3",
        ]
    );
}

#[test]
fn an_invalid_edit_takes_the_valid_ones_before_it_along() {
    let (mut desk, _) = between_undo_and_redo();
    let valid = insert_fret(desk.at(1, "2"), "quarter", 1, 3);
    let past_the_neck = insert_fret(desk.at(1, "3"), "quarter", 1, 23);
    let onto_the_first = insert_fret(desk.at(1, "5/2"), "quarter", 1, 5);

    desk.refused(edit([valid.clone(), past_the_neck]));
    desk.refused(edit([valid, onto_the_first]));

    desk.done(redo());
    assert_eq!(desk.history(), (true, false));
}

/// The refusals above start exactly where these three stop.
#[test]
fn the_last_fret_the_next_beat_and_the_end_of_the_bar_are_allowed() {
    let mut desk = Desk::open("guitar");
    desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 22)]));
    desk.done(edit([insert_fret(desk.at(1, "1"), "quarter", 1, 0)]));
    desk.done(edit([insert_fret(desk.at(1, "7/2"), "eighth", 1, 0)]));

    // Fret 22 above E4 is D6, written D7.
    assert_eq!(
        desk.music(),
        [
            "bar 1 at 0, quarter: D7 D6 86 1/22",
            "bar 1 at 1, quarter: E5 E4 64 1/0",
            "bar 1 at 7/2, eighth: E5 E4 64 1/0",
        ]
    );
    assert_eq!(desk.empty(1), [(2.0, 3.5)]);
}

#[test]
fn two_notes_on_one_string_are_reported_and_kept() {
    let mut desk = Desk::open("guitar");
    let (chord, _) = created(&desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)])));
    let start = desk.revision();
    let findings = |desk: &Desk| -> Vec<usize> {
        notes(&desk.page)
            .map(|note| list(&note["diagnostics"]).len())
            .collect()
    };
    assert_eq!(findings(&desk), [0]);

    let change = desk.done(edit([add_fret(&chord, 1, 3)]));
    let second = text(&change["notes"][0]).to_owned();
    assert_eq!(desk.revision(), start + 1);
    assert_eq!(
        desk.music(),
        [
            "bar 1 at 0, quarter: G5 G4 67 1/3",
            "bar 1 at 0, quarter: E5 E4 64 1/0",
        ]
    );
    // The musician may look at either of the two.
    assert_eq!(findings(&desk), [1, 1]);

    // G4 on the second string leaves nothing to report.
    desk.done(edit([change_fret(&second, 2, 8)]));
    assert_eq!(findings(&desk), [0, 0]);
}

// --------------------------------------------------------- the session rules

#[test]
fn a_stale_revision_changes_nothing_and_learns_the_current_one() {
    let mut desk = Desk::open("guitar");
    let late = edit([insert_fret(desk.at(1, "1"), "quarter", 1, 3)]);
    let late = desk.intent(late);
    desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)]));
    let before = desk.state();

    let reply = desk.send(&late);
    assert_eq!(
        reply,
        json!({"result": "stale", "current": desk.revision().to_string()})
    );
    assert_eq!(desk.state(), before);

    // A stale Undo must not take back work that the musician has not seen.
    let mut late = desk.intent(undo());
    late["expected"] = json!((desk.revision() - 1).to_string());
    assert_eq!(desk.send(&late)["result"], "stale");
    assert_eq!(desk.state(), before);
}

#[test]
fn a_retry_after_a_lost_reply_inserts_once() {
    let mut desk = Desk::open("guitar");
    let start = desk.revision();
    let insert = edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)]);
    let insert = desk.intent(insert);
    let first = desk.send(&insert);
    assert_eq!(first["revision"], (start + 1).to_string());
    let after = desk.state();

    assert_eq!(desk.send(&insert), first);
    assert_eq!(desk.state(), after);
    assert_eq!(desk.music(), ["bar 1 at 0, quarter: E5 E4 64 1/0"]);

    // After an Undo the old reply is still true, but the page shows the present.
    let undone = desk.intent(undo());
    let undo_reply = desk.send(&undone);
    let after = desk.state();
    assert_eq!(desk.send(&insert), first);
    assert_eq!(desk.state(), after);
    assert_eq!(desk.revision(), start + 2);
    assert_eq!(desk.music(), [""; 0]);

    // The same holds for the Undo itself.
    assert_eq!(desk.send(&undone), undo_reply);
    assert_eq!(desk.state(), after);
}

#[test]
fn the_page_names_the_operation_that_advanced_its_revision() {
    let mut desk = Desk::open("guitar");
    assert_eq!(desk.page.get("lastOperation"), Some(&Value::Null));
    desk.refused(undo());
    assert_eq!(desk.page.get("lastOperation"), Some(&Value::Null));

    let insert = desk.intent(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)]));
    let inserted = desk.send(&insert);
    assert_eq!(desk.page["lastOperation"], insert["operation"]);
    let note = text(&inserted["change"]["notes"][0]);
    let changed = desk.intent(edit([change_fret(note, 1, 2)]));
    desk.send(&changed);
    assert_eq!(desk.page["lastOperation"], changed["operation"]);

    let unchanged = desk.intent(edit([change_fret(note, 1, 2)]));
    assert_eq!(desk.send(&unchanged)["change"]["kind"], "unchanged");
    let mut stale = desk.intent(undo());
    stale["expected"] = insert["expected"].clone();
    assert_eq!(desk.send(&stale)["result"], "stale");
    desk.refused(edit([change_fret(note, 1, 23)]));
    assert_eq!(desk.send(&insert), inserted);
    desk.read(window(1, 8));
    assert_eq!(desk.page["lastOperation"], changed["operation"]);

    for action in [undo(), redo()] {
        let intent = desk.intent(action);
        assert_eq!(desk.send(&intent)["result"], "done");
        assert_eq!(desk.page["lastOperation"], intent["operation"]);
    }

    let reopened = Desk::open_on(desk.host, "longGuitar");
    assert_eq!(reopened.page.get("lastOperation"), Some(&Value::Null));
}

#[test]
fn one_operation_never_stands_for_two_intents() {
    let mut desk = Desk::open("guitar");
    let insert = edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)]);
    let first = desk.intent(insert);
    desk.send(&first);
    let before = desk.state();

    let mut other = first.clone();
    other["expected"] = desk.page["score"]["revision"].clone();
    other["action"] = edit([insert_fret(desk.at(1, "1"), "quarter", 1, 3)]);
    let submit = json!({"call": "submit", "intent": other, "page": desk.window});
    let answer = call(&mut desk.host, &submit);

    assert_ne!(answer["ok"]["reply"]["result"], "done", "{answer}");
    desk.read(window(1, 8));
    assert_eq!(desk.state(), before);
}

/// 2^53 and 2^53 + 1 are the same JavaScript number. Rust must see two
/// operations, or the second note would pass for a retry of the first.
#[test]
fn operations_that_differ_by_one_beyond_2_to_the_53_are_two() {
    let mut desk = Desk::open("guitar");
    for (onset, operation) in [
        ("0", "00000000000000000020000000000000"),
        ("1", "00000000000000000020000000000001"),
        ("2", "80000000000000000020000000000001"),
    ] {
        let insert = edit([insert_fret(desk.at(1, onset), "quarter", 1, 0)]);
        let mut intent = desk.intent(insert);
        intent["operation"] = json!(operation);
        let reply = desk.send(&intent);
        assert_eq!(reply["result"], "done", "{reply}");
        assert_eq!(reply["operation"], operation);
    }
    assert_eq!(desk.names().len(), 3);
}

#[test]
fn a_revision_travels_as_a_decimal_string_only() {
    let mut desk = Desk::open("guitar");
    let insert = edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)]);
    let before = desk.state();

    // Beyond 2^53 a neighbour is another revision, never the current one.
    for far in [
        "9007199254740992",
        "9007199254740993",
        "18446744073709551615",
    ] {
        let mut intent = desk.intent(insert.clone());
        intent["expected"] = json!(far);
        assert_eq!(desk.send(&intent)["result"], "stale", "{far}");
        assert_eq!(desk.state(), before);
    }

    // A JSON number may have lost digits on its way, so it is no revision, even
    // when its value would fit. Two texts for one revision would not compare.
    // The last one is 2^64.
    let wrong = ["", "+0", "00", " 0", "0.0", "18446744073709551616"].map(|text| json!(text));
    for wrong in wrong.into_iter().chain([json!(desk.revision())]) {
        let mut intent = desk.intent(insert.clone());
        intent["expected"] = wrong;
        let submit = json!({"call": "submit", "intent": intent, "page": desk.window});
        assert_error(&call(&mut desk.host, &submit));
    }
    desk.read(window(1, 8));
    assert_eq!(desk.state(), before);
}

#[test]
fn names_and_calls_of_a_closed_session_reach_nothing() {
    let mut old = Desk::open("guitar");
    let place = old.at(1, "1");
    let (event, note) = created(&old.done(edit([insert_fret(old.at(1, "0"), "quarter", 1, 0)])));
    let old_undo = old.intent(undo());
    let old_session = old.session().clone();
    let read = json!({"call": "read", "session": old_session, "page": window(1, 8)});
    ok(call(&mut old.host, &read));

    // The same score opens again with the same revisions and the same first
    // note, so only the names tell the two sessions apart.
    let mut desk = Desk::open_on(old.host, "guitar");
    desk.done(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)]));
    let before = desk.state();
    assert_ne!(*desk.session(), old_session);

    for late in [
        read,
        json!({"call": "submit", "intent": old_undo, "page": window(1, 8)}),
    ] {
        assert_error(&call(&mut desk.host, &late));
    }

    // An old name inside a call to the new session finds nothing either.
    for action in [
        change_fret(&note, 1, 5),
        change_duration(&event, "half"),
        add_fret(&event, 2, 0),
        insert_fret(place, "quarter", 1, 5),
    ] {
        let intent = desk.intent(edit([action]));
        let submit = json!({"call": "submit", "intent": intent, "page": desk.window});
        let answer = call(&mut desk.host, &submit);
        assert_ne!(answer["ok"]["reply"]["result"], "done", "{answer}");
    }
    desk.read(window(1, 8));
    assert_eq!(desk.state(), before);
}

#[test]
fn a_call_that_makes_no_sense_is_an_error_and_not_a_crash() {
    let mut desk = Desk::open("guitar");
    let before = desk.state();
    for line in [
        "",
        "{",
        "[]",
        "null",
        r#"{"call":"fly"}"#,
        r#"{"call":"read"}"#,
    ] {
        let answer = serde_json::from_str(&desk.host.answer(line)).unwrap();
        assert_error(&answer);
    }
    let kazoo = json!({"call": "open", "score": "kazoo", "page": window(1, 8)});
    assert_error(&call(&mut desk.host, &kazoo));

    // An operation has 32 hexadecimal digits.
    for operation in ["", "1", "0000000000000000000000000000000g"] {
        let mut intent = desk.intent(undo());
        intent["operation"] = json!(operation);
        let submit = json!({"call": "submit", "intent": intent, "page": desk.window});
        assert_error(&call(&mut desk.host, &submit));
    }
    desk.read(window(1, 8));
    assert_eq!(desk.state(), before);
}

/// An error says that the call was wrong, so the window will not expect it to
/// have changed anything.
#[test]
fn an_error_answer_has_no_effect() {
    let mut desk = Desk::open("guitar");
    let before = desk.state();
    let measure = desk.at(1, "0")["measure"].clone();
    for (field, wrong) in [
        ("staff", json!("nobody")),
        ("voice", json!(4)),
        ("caret", json!({"measure": "nobody", "onset": "0"})),
        ("caret", json!({"measure": measure, "onset": "one"})),
    ] {
        let insert = edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)]);
        let mut page = window(1, 8);
        page[field] = wrong;
        let submit = json!({"call": "submit", "intent": desk.intent(insert), "page": page});
        assert_error(&call(&mut desk.host, &submit));
        desk.read(window(1, 8));
        assert_eq!(desk.state(), before, "{field}");
    }
}

// ------------------------------------------------------- windows and carets

#[test]
fn a_long_score_shows_and_edits_its_first_and_last_bars() {
    let mut desk = Desk::open("longGuitar");
    for first in [1, 241] {
        desk.read(window(first, 16));
        let score = &desk.page["score"];
        assert_eq!(score["measureCount"], 256);
        let heads = list(&score["measures"]);
        let numbers: Vec<_> = heads.iter().map(|head| head["number"].as_u64()).collect();
        assert_eq!(numbers, (first..first + 16).map(Some).collect::<Vec<_>>());

        // The bar with room for a note that is nearest to bar 1 or to bar 256.
        let mut bars = (first..first + 16).filter(|bar| !desk.empty(*bar).is_empty());
        let bar = if first == 1 {
            bars.next()
        } else {
            bars.next_back()
        };
        let bar = bar.expect("the example leaves a beat open in each window");
        let onset = desk.empty(bar)[0].0.to_string();
        let before = desk.music();

        desk.done(edit([insert_fret(desk.at(bar, &onset), "sixteenth", 1, 2)]));
        let line = format!("bar {bar} at {onset}, sixteenth: F♯5 F♯4 66 1/2");
        assert!(desk.music().contains(&line), "{:?}", desk.music());
        assert_eq!(desk.music().len(), before.len() + 1);

        // The window shows what the whole score shows in the same bars.
        let shown = staff_bars(&desk).to_vec();
        desk.read(window(1, 256));
        assert_eq!(staff_bars(&desk)[first as usize - 1..][..16], shown);
        desk.read(window(first, 16));
        desk.done(undo());
        assert_eq!(desk.music(), before);
    }
}

/// The bars of the first staff.
fn staff_bars(desk: &Desk) -> &[Value] {
    list(&staves(&desk.page).next().unwrap()["bars"])
}

#[test]
fn the_caret_can_stand_on_each_step_of_an_empty_bar() {
    let mut desk = Desk::open("guitar");
    let onsets = |desk: &Desk| -> Vec<String> {
        list(&desk.page["stops"])
            .iter()
            .filter(|stop| stop["number"] == 1)
            .map(|stop| text(&stop["onset"]).to_owned())
            .collect()
    };
    assert_eq!(onsets(&desk), ["0", "1", "2", "3"]);

    let mut eighths = window(1, 8);
    eighths["step"] = value("eighth");
    desk.read(eighths);
    assert_eq!(
        onsets(&desk),
        ["0", "1/2", "1", "3/2", "2", "5/2", "3", "7/2"]
    );
}

/// A window with the caret on the last beat of one of its bars.
fn on_the_last_beat(desk: &Desk, first: u64, count: u64, bar: u64) -> Value {
    let mut window = window(first, count);
    window["caret"] = json!({"measure": desk.at(bar, "3")["measure"], "onset": "3"});
    window
}

#[test]
fn the_caret_stands_where_the_request_wants_it() {
    let mut desk = Desk::open("guitar");
    let last_beat = on_the_last_beat(&desk, 1, 8, 8);
    desk.read(last_beat);
    assert_eq!(desk.caret(), (8, "3"));

    desk.refused(edit([insert_fret(desk.at(1, "2"), "quarter", 1, 23)]));
    assert_eq!(desk.caret(), (8, "3"));
    desk.done(edit([insert_fret(desk.at(1, "2"), "quarter", 1, 2)]));
    assert_eq!(desk.caret(), (8, "3"));
}

/// Every request here wants the end of bar 8. A musician who takes something
/// back has to see what it was, even off the beat and with quarters as the step.
#[test]
fn undo_and_redo_take_the_caret_to_the_change() {
    let mut desk = Desk::open("guitar");
    let last_beat = on_the_last_beat(&desk, 1, 8, 8);
    desk.read(last_beat);

    let (_, note) = created(&desk.done(edit([insert_fret(desk.at(1, "2"), "quarter", 1, 0)])));
    let change = desk.done(edit([insert_rest(desk.at(5, "3/2"), "eighth")]));
    let rest = text(&change["events"][0]).to_owned();
    desk.done(edit([change_fret(&note, 1, 2)]));
    desk.done(edit([json!({"do": "deleteEvent", "event": rest})]));

    let places = [(1, "2"), (5, "3/2"), (1, "2"), (5, "3/2")];
    for place in places.into_iter().rev() {
        desk.done(undo());
        assert_eq!(desk.caret(), place, "after Undo");
    }
    for place in places {
        desk.done(redo());
        assert_eq!(desk.caret(), place, "after Redo");
    }
}

/// The caret of a piano stands on one of two staves. Here every request wants
/// the upper one, and the change is on the lower one.
#[test]
fn undo_and_redo_take_the_caret_to_the_staff_of_the_change() {
    let mut desk = Desk::open("piano");
    let names: Vec<Value> = staves(&desk.page)
        .map(|staff| staff["staff"].clone())
        .collect();
    let on = |staff: &Value| {
        let mut window = window(1, 4);
        window["staff"] = staff.clone();
        window
    };
    desk.read(on(&names[1]));
    desk.done(edit([insert_rest(desk.at(3, "1"), "quarter")]));

    for action in [undo(), redo()] {
        desk.read(on(&names[0]));
        assert_eq!(desk.page["staff"], names[0]);
        desk.done(action);
        assert_eq!(desk.page["staff"], names[1]);
        assert_eq!(desk.caret(), (3, "1"));
    }
}

/// The same with the change far outside of the bars that the request names.
#[test]
fn undo_and_redo_lead_back_from_the_end_of_a_long_score() {
    let mut desk = Desk::open("longGuitar");
    desk.read(window(1, 16));
    let bar = (1..=16).find(|bar| !desk.empty(*bar).is_empty());
    let bar = bar.expect("the example leaves a beat open");
    let onset = desk.empty(bar)[0].0.to_string();
    desk.done(edit([insert_fret(desk.at(bar, &onset), "quarter", 1, 2)]));
    let line = format!("bar {bar} at {onset}, quarter: F♯5 F♯4 66 1/2");

    desk.read(window(241, 16));
    let end = on_the_last_beat(&desk, 241, 16, 256);
    for (action, there) in [(undo(), false), (redo(), true)] {
        desk.read(end.clone());
        assert_eq!(desk.caret(), (256, "3"));
        desk.done(action);
        assert_eq!(desk.caret(), (bar, onset.as_str()));
        assert_eq!(desk.music().contains(&line), there, "{:?}", desk.music());
    }
}

#[test]
fn old_undo_and_redo_receipts_leave_the_current_caret_in_its_window() {
    let mut desk = Desk::open("longGuitar");
    desk.read(window(249, 8));
    desk.done(edit([insert_fret(desk.at(256, "3"), "quarter", 1, 0)]));
    desk.read(window(1, 8));
    let first = on_the_last_beat(&desk, 1, 8, 1);
    desk.read(first.clone());

    let mut receipts = Vec::new();
    for action in [undo(), redo()] {
        let intent = desk.intent(action);
        let reply = desk.send(&intent);
        assert_eq!(reply["result"], "done");
        assert_eq!(desk.caret(), (256, "3"));
        assert_eq!(desk.send(&intent), reply);
        assert_eq!(desk.caret(), (256, "3"));
        receipts.push((intent, reply));
    }
    desk.read(first);
    let index = desk.page["caret"].as_u64().unwrap() as usize;
    let event = desk.page["stops"][index]["event"].clone();
    let edit = desk.intent(edit([json!({"do": "deleteEvent", "event": event})]));
    assert_eq!(desk.send(&edit)["result"], "done");
    let now = desk.page.clone();

    for (intent, reply) in receipts {
        assert_eq!(desk.send(&intent), reply);
        assert_eq!(desk.caret(), (1, "3"));
        assert_eq!(desk.page, now);
    }
}

// ------------------------------------------------- instruments without frets

#[test]
fn a_piano_has_two_staves_and_no_tab() {
    let mut desk = Desk::open("piano");
    let parts = list(&desk.page["score"]["parts"]);
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0]["instrument"]["kind"], "pitched");
    let grand: Vec<_> = list(&parts[0]["staves"]).iter().collect();
    assert_eq!(grand.len(), 2);

    // The bottom line is E4 under a treble clef and G2 under a bass clef.
    for (staff, clef, step, octave) in [(grand[0], "treble", "E", 4), (grand[1], "bass", "G", 2)] {
        let bar = &list(&staff["bars"])[0];
        assert_eq!(bar["clef"], clef);
        let line = list(&bar["ladder"]).iter().find(|rung| rung["place"] == 0);
        let line = &line.expect("the ladder has the bottom line")["pitch"];
        assert_eq!(
            (&line["step"], &line["octave"]),
            (&json!(step), &json!(octave))
        );
    }

    // Each staff holds notes, and none of them has a stop.
    for staff in &grand {
        let of_staff = json!({"score": {"measures": desk.page["score"]["measures"], "parts": [{"staves": [staff]}]}});
        assert_ne!(notes(&of_staff).count(), 0);
    }
    assert!(notes(&desk.page).all(|note| note["stop"].is_null()));

    // A piano sounds as written, and a fret means nothing to it.
    assert!(notes(&desk.page).all(|note| note["written"] == note["sounding"]));
    desk.refused(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)]));
}

#[test]
fn drums_have_names_instead_of_pitches_and_no_tab() {
    let mut desk = Desk::open("percussion");
    let parts = list(&desk.page["score"]["parts"]);
    assert!(
        parts
            .iter()
            .all(|part| part["instrument"]["kind"] == "percussion")
    );

    assert_ne!(notes(&desk.page).count(), 0);
    for note in notes(&desk.page) {
        assert_ne!(text(&note["percussion"]), "");
        assert!(note["stop"].is_null(), "{note}");
        assert!(note["written"].is_null(), "{note}");
        assert!(note["sounding"].is_null(), "{note}");
    }
    desk.refused(edit([insert_fret(desk.at(1, "0"), "quarter", 1, 0)]));
}

/// A B♭ clarinet sounds a whole tone below what it reads.
#[test]
fn a_written_c4_of_the_clarinet_is_midi_58_once() {
    let mut desk = Desk::open("clarinet");
    let c4 = "C4 B♭3 58 no stop";
    let count = |desk: &Desk| {
        desk.music()
            .iter()
            .filter(|line| line.ends_with(c4))
            .count()
    };
    let written = |desk: &Desk| {
        notes(&desk.page)
            .filter(|note| named(&note["written"]) == "C4")
            .count()
    };
    assert_eq!((written(&desk), count(&desk)), (1, 1), "{:?}", desk.music());

    // One more from the staff is one more C4 at 58, and not one at 56 or 60.
    let bar = (1..=8).find(|bar| desk.empty(*bar).first() == Some(&(0.0, 4.0)));
    let bar = bar.expect("the example leaves a bar empty");
    desk.done(edit([insert_written(
        desk.at(bar, "0"),
        pitch("C", 0, 4),
        None,
    )]));
    assert_eq!((written(&desk), count(&desk)), (2, 2), "{:?}", desk.music());

    desk.refused(edit([insert_fret(desk.at(bar, "1"), "quarter", 1, 0)]));
}
