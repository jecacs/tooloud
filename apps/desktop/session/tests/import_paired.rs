#![cfg(target_os = "linux")]

use std::collections::HashSet;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};

#[path = "support/paired.rs"]
mod paired;
use paired::{
    EXERCISE, WITH_REST, archive, gpif, regular_source, resting_source, source, with_beats,
};

fn property(id: u32, text: &str) -> String {
    format!("<XProperty id=\"{id}\"><Int>{text}</Int></XProperty>")
}

fn layout(fields: &str) -> String {
    format!("<XProperties>{fields}</XProperties>")
}

fn grouping(sizes: &[&str]) -> String {
    let mut fields = property(1124139010, "8");
    for (index, size) in sizes.iter().enumerate() {
        fields.push_str(&property(1124139264 + index as u32, size));
    }
    layout(&fields)
}

fn with_layouts(xml: &str, first: &str, second: &str) -> String {
    let mut result = xml.to_owned();
    for new in [first, second] {
        let start = result.find("<XProperties>").unwrap();
        let stop = result[start..].find("</XProperties>").unwrap() + start + "</XProperties>".len();
        result.replace_range(start..stop, &new.replace("XProperties", "CheckedGroup"));
    }
    result.replace("CheckedGroup", "XProperties")
}

fn single_lane(xml: &str) -> String {
    let mut xml = xml
        .replace("0 1 -1 -1", "0 -1 -1 -1")
        .replace("2 3 -1 -1", "2 -1 -1 -1");
    for (tag, id) in [
        ("Voice", 1),
        ("Voice", 3),
        ("Beat", 2),
        ("Beat", 3),
        ("Beat", 4),
        ("Note", 2),
        ("Rhythm", 1),
        ("Rhythm", 2),
        ("Rhythm", 3),
    ] {
        let start = xml.find(&format!("<{tag} id=\"{id}\">")).unwrap();
        let end = format!("</{tag}>");
        let stop = xml[start..].find(&end).unwrap() + start + end.len();
        xml.replace_range(start..stop, "");
    }
    xml
}

/// Start and length in sixteenths of a written event, and the fret of its tone.
/// Voice 1 plays on string 1 and voice 2 on string 2. A rest has no fret.
type Event = (u64, u64, Option<u64>);
/// The lanes of both voices in both bars.
type Music = [[&'static [Event]; 2]; 2];

const MELODY: &[Event] = &[
    (0, 2, Some(3)),
    (2, 2, Some(2)),
    (4, 2, Some(3)),
    (6, 2, Some(2)),
    (8, 2, Some(3)),
    (10, 2, Some(2)),
    (12, 2, Some(3)),
    (14, 2, Some(2)),
];
const BASS: &[Event] = &[
    (0, 3, Some(3)),
    (3, 1, Some(3)),
    (4, 4, Some(3)),
    (8, 4, Some(3)),
    (12, 4, Some(3)),
];
const RESTED_BASS: &[Event] = &[
    (0, 3, None),
    (3, 1, Some(3)),
    (4, 4, Some(3)),
    (8, 4, Some(3)),
    (12, 4, Some(3)),
];
const QUARTER_RESTS: &[Event] = &[(0, 4, None), (4, 4, None), (8, 4, None), (12, 4, None)];
const TWO_VOICES: Music = [[MELODY, BASS]; 2];

fn with_gp7_declarations(xml: &str) -> String {
    xml.replace("<GPVersion>8.0.0</GPVersion>", "<GPVersion>7.2</GPVersion>")
        .replace(
            "<EncodingDescription>GP8</EncodingDescription>",
            "<EncodingDescription>GP7</EncodingDescription>",
        )
}

fn answer(host: &mut Host, request: &Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn call(host: &mut Host, request: Json) -> Json {
    let response = answer(host, &request);
    assert!(
        response.get("ok").is_some(),
        "{}: {response}",
        request["call"]
    );
    response["ok"].clone()
}

fn operation(id: u32) -> String {
    format!("{id:032x}")
}

fn page(voice: u8) -> Json {
    json!({"first":1, "count":2, "step":{"base":"quarter","dots":0,"tuplet":null}, "voice":voice})
}

fn open(host: &mut Host) -> Json {
    call(
        host,
        json!({"call":"open", "score":"guitar", "documentOperation":operation(1), "page":page(1)}),
    )
}

fn read(host: &mut Host, previous: &Json, voice: u8) -> Json {
    call(
        host,
        json!({"call":"read", "session":previous["score"]["session"], "page":page(voice)}),
    )
}

fn finish_upload(host: &mut Host, original: &Json, bytes: &[u8], generation: &str) -> Json {
    let token = call(host, json!({
        "call":"importStart", "session":original["score"]["session"], "revision":original["score"]["revision"],
        "name":"two-voices.gp", "generation":generation, "size":bytes.len(),
    }))["token"].clone();
    for (index, chunk) in bytes.chunks(64 * 1024).enumerate() {
        call(
            host,
            json!({"call":"importChunk", "token":token, "offset":index * 64 * 1024, "data":STANDARD.encode(chunk)}),
        );
    }
    call(host, json!({"call":"importFinish", "token":token}));
    token
}

fn upload(host: &mut Host, original: &Json, bytes: &[u8], generation: &str) -> (Json, Json) {
    let token = finish_upload(host, original, bytes, generation);
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let result = call(host, json!({"call":"importStatus", "token":token}));
        match result["state"].as_str() {
            Some("review") => {
                let report = &result["report"];
                assert_eq!(
                    report["source"]["contentId"],
                    format!("sha256:{:x}", Sha256::digest(bytes))
                );
                assert_eq!(report["source"]["displayName"], "two-voices.gp");
                return (token, report.clone());
            }
            Some("parsing") if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10))
            }
            _ => panic!("The source did not reach review: {result}"),
        }
    }
}

fn accept(token: &Json, id: u32) -> Json {
    json!({"call":"importAccept", "token":token, "operation":operation(id)})
}

fn submit(host: &mut Host, previous: &Json, voice: u8, id: u32, action: Json) -> Json {
    call(
        host,
        json!({"call":"submit", "page":page(voice), "intent":{
            "session":previous["score"]["session"], "expected":previous["score"]["revision"],
            "operation":operation(id), "action":action
        }}),
    )
}

fn project(host: &mut Host, page: &Json, mut command: Json) -> Json {
    command["call"] = json!("project");
    command["session"] = page["score"]["session"].clone();
    command["revision"] = page["score"]["revision"].clone();
    call(host, command)
}

fn bar(page: &Json, index: usize) -> &Json {
    &page["score"]["parts"][0]["staves"][0]["bars"][index]
}

fn written_bar(mut bar: Json) -> Json {
    for lane in bar["voices"].as_array_mut().unwrap() {
        for cell in lane["cells"].as_array_mut().unwrap() {
            if let Some(notes) = cell["notes"].as_array_mut() {
                for note in notes {
                    note.as_object_mut().unwrap().remove("tieCandidate");
                }
            }
        }
    }
    bar
}

fn reports(report: &Json, code: &str) -> bool {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|issue| issue["code"] == code)
}

fn preview(host: &mut Host, page: &Json, rate: u32) -> Vec<(u64, u64, u64, u64)> {
    let preview = call(
        host,
        json!({
            "call":"preview", "session":page["score"]["session"], "revision":page["score"]["revision"], "rate":rate
        }),
    );
    assert_eq!(preview["endFrame"], 4 * rate);
    let mut holds = preview["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| {
            assert_eq!(hold["part"], page["score"]["parts"][0]["part"]);
            assert!(hold.get("dead").is_none());
            let field = |key| hold[key].as_u64().unwrap();
            (
                field("key"),
                field("start"),
                field("end"),
                field("velocity"),
            )
        })
        .collect::<Vec<_>>();
    holds.sort_unstable();
    holds
}

fn compare_preview(host: &mut Host, page: &Json, music: Music) {
    for rate in [44_100, 48_000] {
        let mut expected = Vec::new();
        // Units are quarters of a quarter note. One quarter lasts half a second.
        let frame = |position| (position * u64::from(rate) + 4) / 8;
        for (measure, lanes) in music.iter().enumerate() {
            let begin = 16 * measure as u64;
            for (open_string, lane) in [64, 59].into_iter().zip(lanes) {
                for &(start, length, fret) in *lane {
                    if let Some(fret) = fret {
                        expected.push((
                            open_string + fret,
                            frame(begin + start),
                            frame(begin + start + length),
                            80,
                        ));
                    }
                }
            }
        }
        expected.sort_unstable();
        assert_eq!(preview(host, page, rate), expected);
    }
}

struct Library(PathBuf);

impl Library {
    fn new() -> Self {
        use std::os::unix::fs::DirBuilderExt;
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("too-loud-paired-{}-{unique}", std::process::id()));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .unwrap();
        Self(path)
    }

    fn host(&self) -> Host {
        Host::default().with_preview_library(self.0.clone())
    }

    fn expect_empty(&self) {
        assert!(self.0.read_dir().unwrap().next().is_none());
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Checks every written event and scoped mark. Returns how many different
/// events and notes the two bars have.
fn assert_music(page: &Json, music: Music) -> (usize, usize) {
    let mut events = HashSet::new();
    let mut notes = HashSet::new();
    for (index, expected) in music.iter().enumerate() {
        let written = bar(page, index);
        let lanes = written["voices"].as_array().unwrap();
        assert_eq!(
            lanes
                .iter()
                .map(|lane| lane["voice"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            [1, 2]
        );
        let mut expected_marks = Vec::new();
        for (voice, (lane, expected)) in lanes.iter().zip(expected).enumerate() {
            let cells = lane["cells"].as_array().unwrap();
            assert_eq!(cells.len(), expected.len());
            for (cell, &(time, length, fret)) in cells.iter().zip(*expected) {
                let onset = match time % 4 {
                    0 => (time / 4).to_string(),
                    2 => format!("{}/2", time / 2),
                    _ => format!("{time}/4"),
                };
                assert_eq!(cell["onset"], onset);
                let (base, dots) = match length {
                    1 => ("sixteenth", 0),
                    2 => ("eighth", 0),
                    3 => ("eighth", 1),
                    16 => ("whole", 0),
                    _ => ("quarter", 0),
                };
                assert_eq!(
                    cell["value"],
                    json!({"base":base,"dots":dots,"tuplet":null})
                );
                assert!(events.insert(cell["event"].as_str().unwrap()));
                expected_marks.push((time, voice + 1, onset));
                let Some(fret) = fret else {
                    assert_eq!(cell["kind"], "rest");
                    assert!(cell.get("notes").is_none());
                    continue;
                };
                assert_eq!(cell["kind"], "notes");
                let tone = &cell["notes"][0];
                assert_eq!(cell["notes"].as_array().unwrap().len(), 1);
                let (string, midi, name, alter) = match (voice, fret) {
                    (0, 3) => (1, 67, "G", 0),
                    (0, 2) => (1, 66, "F", 1),
                    (1, 3) => (2, 62, "D", 0),
                    _ => panic!("the exercise has no such tone"),
                };
                assert_eq!(
                    tone["written"],
                    json!({"step":name,"alteration":alter,"octave":5})
                );
                assert_eq!(
                    tone["sounding"],
                    json!({"step":name,"alteration":alter,"octave":4})
                );
                assert_eq!(tone["stop"], json!({"string":string,"fret":fret}));
                assert_eq!(tone["midi"], midi);
                assert!(notes.insert(tone["note"].as_str().unwrap()));
            }
        }
        expected_marks.sort_unstable();
        assert_eq!(
            written["dynamics"],
            json!(
                expected_marks
                    .iter()
                    .map(|(_, voice, onset)| json!({"voice":voice,"onset":onset,"level":"mf"}))
                    .collect::<Vec<_>>()
            )
        );
    }
    (events.len(), notes.len())
}

/// The written music of both bars without the names that one session issues.
fn written_music(page: &Json) -> Vec<Json> {
    (0..2)
        .map(|measure| {
            let bar = bar(page, measure);
            let lanes = bar["voices"].as_array().unwrap().iter().map(|lane| {
                let cells = lane["cells"].as_array().unwrap().iter().map(|cell| {
                    json!([
                        cell["kind"],
                        cell["onset"],
                        cell["value"],
                        cell["notes"][0]["written"],
                        cell["notes"][0]["stop"],
                        cell["notes"][0]["midi"]
                    ])
                });
                json!([lane["voice"], cells.collect::<Vec<_>>()])
            });
            json!([bar["dynamics"], lanes.collect::<Vec<_>>()])
        })
        .collect()
}

/// Saves the open score, ends its session and opens the project in a new one.
fn save_and_reopen(library: &Library, mut host: Host, page: &Json, id: u32) -> (Host, Json) {
    let saved = project(
        &mut host,
        page,
        json!({"action":"save","operation":operation(id)}),
    );
    assert_eq!(saved["kind"], "saved");
    drop(host);
    let mut fresh = library.host();
    let scratch = open(&mut fresh);
    let reopened = project(
        &mut fresh,
        &scratch,
        json!({"action":"open","id":saved["project"]["id"]}),
    );
    assert_eq!(reopened["kind"], "opened");
    let restored = read(&mut fresh, &reopened["page"], 2);
    (fresh, restored)
}

/// Accepts the review of a score that has to open, and shows voice 2.
fn import(host: &mut Host, bytes: &[u8]) -> Json {
    let original = open(host);
    let (token, report) = upload(host, &original, bytes, "1");
    assert_eq!(report["editable"], true, "{report}");
    let accepted = call(host, accept(&token, 2));
    read(host, &accepted["page"], 2)
}

fn edit_second_voice(host: &mut Host, initial: &Json) -> Json {
    let cells = &bar(initial, 0)["voices"][1]["cells"];
    let note = &cells[1]["notes"][0]["note"];
    let edited = submit(
        host,
        initial,
        2,
        3,
        json!({"do":"edit","edits":[
            {"do":"changeFret","note":note,"stop":{"string":2,"fret":4}}
        ]}),
    )["page"]
        .clone();
    let mut edited_bar = bar(&edited, 0).clone();
    let changed = &mut edited_bar["voices"][1]["cells"][1]["notes"][0];
    assert_eq!(changed["note"], *note);
    assert_eq!(changed["midi"], 63);
    assert_eq!(changed["stop"], json!({"string":2,"fret":4}));
    assert_eq!(
        changed["transitionCandidate"],
        json!({"note":cells[2]["notes"][0]["note"],"ascending":false})
    );
    assert!(changed.get("transitionFrom").is_none());
    assert!(changed.get("transitionTo").is_none());
    *changed = cells[1]["notes"][0].clone();

    let mut expected = bar(initial, 0).clone();
    let predecessor = &mut expected["voices"][1]["cells"][0];
    if let Some(tone) = predecessor
        .get_mut("notes")
        .and_then(|notes| notes.get_mut(0))
    {
        tone["transitionCandidate"] = json!({"note":note,"ascending":true});
    }
    assert_eq!(written_bar(edited_bar), written_bar(expected));
    assert_eq!(bar(&edited, 1), bar(initial, 1));
    edited
}

fn import_edit_and_reopen(
    bytes: &[u8],
    music: Music,
    identities: (usize, usize),
    (format, version): (&str, &str),
) -> Vec<Json> {
    let library = Library::new();
    let mut host = library.host();
    let original = open(&mut host);
    let (token, report) = upload(&mut host, &original, bytes, "1");
    assert_eq!(report["source"]["format"], format);
    assert_eq!(report["source"]["version"], version);
    assert_eq!(report["editable"], true, "{report}");
    assert_eq!(read(&mut host, &original, 1), original);
    library.expect_empty();
    assert!(reports(&report, "gpBarLayout"));
    let capabilities = report["capabilities"].as_array().unwrap();
    assert_eq!(
        capabilities
            .iter()
            .filter(|name| *name == "gpPairedVoices")
            .count(),
        1
    );
    assert!(
        !capabilities
            .iter()
            .any(|name| name == "orderedGuitarParts" || name == "singleGuitarStaffVoice")
    );
    let approval = accept(&token, 2);
    let accepted = call(&mut host, approval.clone());
    assert_ne!(accepted["receipt"]["session"], original["score"]["session"]);
    let initial = read(&mut host, &accepted["page"], 2);
    assert_eq!(assert_music(&initial, music), identities);
    compare_preview(&mut host, &initial, music);
    assert_eq!(bar(&initial, 0)["voices"][1]["cells"][1]["onset"], "3/4");
    let edited = edit_second_voice(&mut host, &initial);
    let replay = call(&mut host, approval);
    assert_eq!(replay["receipt"], accepted["receipt"]);
    assert_eq!(bar(&replay["page"], 0), bar(&edited, 0));

    let undone = submit(&mut host, &edited, 2, 4, json!({"do":"undo"}))["page"].clone();
    assert_eq!(bar(&undone, 0), bar(&initial, 0));
    let redone = submit(&mut host, &undone, 2, 5, json!({"do":"redo"}))["page"].clone();
    assert_eq!(bar(&redone, 0), bar(&edited, 0));
    let (_, restored) = save_and_reopen(&library, host, &redone, 6);
    assert_eq!(written_music(&restored), written_music(&redone));
    written_music(&initial)
}

#[test]
fn guarded_import_edit_receipt_and_fresh_reopen_keep_both_original_voices() {
    import_edit_and_reopen(EXERCISE, TWO_VOICES, (26, 26), ("gp8", "8.0.0"));
}

#[test]
fn explicit_gp7_pairs_keep_the_same_written_music_as_gp8_through_edit_and_reopen() {
    let [melody, bass] = ["0 1 0 1 0 1 0 1", "2 3 4 4 4"];
    let rest_only_lane = archive(&with_beats([melody, bass, melody, "6 6 6 6"]));
    for (gp8, music, identities) in [
        (EXERCISE, TWO_VOICES, (26, 26)),
        (WITH_REST, [[MELODY, RESTED_BASS]; 2], (26, 24)),
        (
            &rest_only_lane,
            [[MELODY, BASS], [MELODY, QUARTER_RESTS]],
            (25, 21),
        ),
    ] {
        let gp7 = archive(&with_gp7_declarations(&gpif(gp8)));
        assert_eq!(
            import_edit_and_reopen(&gp7, music, identities, ("gp7", "7.2")),
            import_edit_and_reopen(gp8, music, identities, ("gp8", "8.0.0"))
        );
    }
}

#[test]
fn a_written_rest_in_slot_2_stays_silent_through_edit_history_and_fresh_reopen() {
    // One replacement in the definition of beat 2 silences it in both bars.
    let source = source();
    let rest = source.replacen(
        "<Notes>2</Notes><Dynamic>MF</Dynamic>",
        "<Dynamic>MF</Dynamic>",
        1,
    );
    assert_ne!(rest, source);
    assert_eq!(gpif(WITH_REST), rest);
    assert_eq!(
        format!("{:x}", Sha256::digest(WITH_REST)),
        "78b2cc629f16c550f55b5dda6e1c8bf6ee9bbb12a77e449b668db53c4e0a0f8e"
    );

    import_edit_and_reopen(
        WITH_REST,
        [[MELODY, RESTED_BASS]; 2],
        (26, 24),
        ("gp8", "8.0.0"),
    );

    let mut host = Host::default();
    let imported = import(&mut host, WITH_REST);
    let mut second_voice = |rate| {
        preview(&mut host, &imported, rate)
            .into_iter()
            .filter(|&(key, ..)| key == 62)
            .map(|(_, start, end, _)| (start, end))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        second_voice(48_000),
        [
            (18_000, 24_000),
            (24_000, 48_000),
            (48_000, 72_000),
            (72_000, 96_000),
            (114_000, 120_000),
            (120_000, 144_000),
            (144_000, 168_000),
            (168_000, 192_000),
        ]
    );
    assert_eq!(second_voice(44_100)[0].0, 16_538);
}

#[test]
fn written_rests_keep_their_place_in_either_voice() {
    const EIGHTH_RESTS: &[Event] = &[
        (0, 2, None),
        (2, 2, None),
        (4, 2, None),
        (6, 2, None),
        (8, 2, None),
        (10, 2, None),
        (12, 2, None),
        (14, 2, None),
    ];
    const BROKEN_MELODY: &[Event] = &[
        (0, 2, Some(3)),
        (2, 2, None),
        (4, 2, Some(3)),
        (6, 2, Some(2)),
        (8, 2, Some(3)),
        (10, 2, Some(2)),
        (12, 2, Some(3)),
        (14, 2, None),
    ];
    const BROKEN_BASS: &[Event] = &[
        (0, 3, Some(3)),
        (3, 1, Some(3)),
        (4, 4, None),
        (8, 4, Some(3)),
        (12, 4, None),
    ];
    const LATE_MELODY: &[Event] = &[
        (0, 4, None),
        (4, 2, Some(3)),
        (6, 2, Some(2)),
        (8, 2, Some(3)),
        (10, 2, Some(2)),
        (12, 2, Some(3)),
        (14, 2, Some(2)),
    ];
    const LATE_BASS: &[Event] = &[
        (0, 4, None),
        (4, 4, Some(3)),
        (8, 4, Some(3)),
        (12, 4, Some(3)),
    ];
    let [melody, bass] = ["0 1 0 1 0 1 0 1", "2 3 4 4 4"];
    for (voices, music, identities, first_bar_marks) in [
        // Voice 2 is silent in the first or in the last bar.
        (
            [melody, "6 6 6 6", melody, bass],
            [[MELODY, QUARTER_RESTS], [MELODY, BASS]],
            (25, 21),
            12,
        ),
        (
            [melody, bass, melody, "6 6 6 6"],
            [[MELODY, BASS], [MELODY, QUARTER_RESTS]],
            (25, 21),
            13,
        ),
        // Voice 1 is silent in the first bar, once with voice 2 silent in the last.
        (
            ["5 5 5 5 5 5 5 5", bass, melody, bass],
            [[EIGHTH_RESTS, BASS], [MELODY, BASS]],
            (26, 18),
            13,
        ),
        (
            ["5 5 5 5 5 5 5 5", bass, melody, "6 6 6 6"],
            [[EIGHTH_RESTS, BASS], [MELODY, QUARTER_RESTS]],
            (25, 13),
            13,
        ),
        // Both voices rest inside the bar and at its end.
        (
            ["0 5 0 1 0 1 0 5", "2 3 6 4 6", melody, bass],
            [[BROKEN_MELODY, BROKEN_BASS], [MELODY, BASS]],
            (26, 22),
            13,
        ),
        // Both voices enter after the same quarter rest.
        (
            ["6 0 1 0 1 0 1", "6 4 4 4", melody, bass],
            [[LATE_MELODY, LATE_BASS], [MELODY, BASS]],
            (24, 22),
            11,
        ),
    ] {
        let library = Library::new();
        let mut host = library.host();
        let imported = import(&mut host, &archive(&with_beats(voices)));
        assert_eq!(assert_music(&imported, music), identities, "{voices:?}");
        assert_eq!(
            bar(&imported, 0)["dynamics"].as_array().unwrap().len(),
            first_bar_marks,
            "{voices:?}"
        );
        compare_preview(&mut host, &imported, music);
        let (mut fresh, restored) = save_and_reopen(&library, host, &imported, 3);
        assert_eq!(assert_music(&restored, music), identities, "{voices:?}");
        compare_preview(&mut fresh, &restored, music);
    }
}

#[test]
fn a_voice_can_fill_a_bar_with_one_whole_note_or_rest() {
    const WHOLE_NOTE: &[Event] = &[(0, 16, Some(3))];
    const WHOLE_REST: &[Event] = &[(0, 16, None)];
    // Beats 2 to 4 become whole values: a D, a rest, and a G for voice 1.
    let xml = with_beats(["0 1 0 1 0 1 0 1", "2", "4", "3"])
        .replace(
            "Eighth</NoteValue><AugmentationDot count=\"1\"/>",
            "Whole</NoteValue>",
        )
        .replace("16th</NoteValue>", "Whole</NoteValue>")
        .replace("Quarter</NoteValue>", "Whole</NoteValue>")
        .replace("ref=\"2\"/><Notes>2</Notes>", "ref=\"2\"/>")
        .replace("ref=\"3\"/><Notes>2<", "ref=\"3\"/><Notes>0<");
    let music = [[MELODY, WHOLE_NOTE], [WHOLE_NOTE, WHOLE_REST]];
    let mut host = Host::default();
    let imported = import(&mut host, &archive(&xml));
    assert_eq!(assert_music(&imported, music), (11, 10));
    compare_preview(&mut host, &imported, music);
}

#[test]
fn one_shared_rest_definition_gives_each_bar_its_own_silence() {
    let mut host = Host::default();
    let initial = import(&mut host, WITH_REST);
    let cell = |page: &Json, measure, index: usize| {
        bar(page, measure)["voices"][1]["cells"][index].clone()
    };
    let later = submit(
        &mut host,
        &initial,
        2,
        3,
        json!({"do":"edit","edits":[{
            "do":"changeFret","note":cell(&initial, 1, 1)["notes"][0]["note"],
            "stop":{"string":2,"fret":5}
        }]}),
    )["page"]
        .clone();
    assert_eq!(cell(&later, 1, 1)["notes"][0]["midi"], 64);
    assert_eq!(bar(&later, 0), bar(&initial, 0));

    // Playing the first rest leaves the second one silent.
    let played = submit(
        &mut host,
        &later,
        2,
        4,
        json!({"do":"edit","edits":[
            {"do":"deleteEvent","event":cell(&later, 0, 0)["event"]},
            {"do":"insertFret",
             "at":{"staff":later["staff"],"measure":later["score"]["measures"][0]["measure"],
                   "voice":2,"onset":"0"},
             "value":{"base":"eighth","dots":1},"stop":{"string":2,"fret":3}}
        ]}),
    )["page"]
        .clone();
    assert_eq!(cell(&played, 0, 0)["notes"][0]["midi"], 62);
    assert_eq!(cell(&played, 1, 0)["kind"], "rest");
    assert_eq!(bar(&played, 1), bar(&later, 1));
    let undone = submit(&mut host, &played, 2, 5, json!({"do":"undo"}))["page"].clone();
    assert_eq!(bar(&undone, 0), bar(&later, 0));
}

fn with_keys(xml: &str, first: i8, second: i8) -> String {
    let key = "<AccidentalCount>0</AccidentalCount>";
    let (before, remaining) = xml.split_once(key).unwrap();
    let (between, after) = remaining.split_once(key).unwrap();
    format!(
        "{before}<AccidentalCount>{first}</AccidentalCount>{between}<AccidentalCount>{second}</AccidentalCount>{after}"
    )
}

#[test]
fn guarded_paired_key_signatures_keep_standard_tuning_and_original_notes() {
    let source = source();
    let strings = json!([
        {"string":1,"open":{"step":"E","alteration":0,"octave":4},"midi":64},
        {"string":2,"open":{"step":"B","alteration":0,"octave":3},"midi":59},
        {"string":3,"open":{"step":"G","alteration":0,"octave":3},"midi":55},
        {"string":4,"open":{"step":"D","alteration":0,"octave":3},"midi":50},
        {"string":5,"open":{"step":"A","alteration":0,"octave":2},"midi":45},
        {"string":6,"open":{"step":"E","alteration":0,"octave":2},"midi":40}
    ]);
    let library = Library::new();
    for (first, second) in [
        (-5, -5),
        (7, -5),
        (0, -6),
        (0, -7),
        (-6, -6),
        (-7, -7),
        (-6, 0),
        (-7, 0),
    ] {
        let mut host = library.host();
        let original = open(&mut host);
        let bytes = archive(&with_keys(&source, first, second));
        let (token, report) = upload(&mut host, &original, &bytes, "1");
        assert_eq!(report["editable"], true, "keys {first}, {second}: {report}");
        assert_eq!(read(&mut host, &original, 1), original);
        let accepted = call(&mut host, accept(&token, 2));
        let imported = read(&mut host, &accepted["page"], 2);
        assert_eq!(bar(&imported, 0)["writtenKey"], first);
        assert_eq!(bar(&imported, 1)["writtenKey"], second);
        assert_eq!(
            imported["score"]["parts"][0]["instrument"]["strings"],
            strings
        );
        assert_eq!(assert_music(&imported, TWO_VOICES), (26, 26));
        compare_preview(&mut host, &imported, TWO_VOICES);
        if (first, second) == (-7, 0) {
            edit_second_voice(&mut host, &imported);
        }
    }
}

#[test]
fn guarded_paired_key_signatures_keep_refusals() {
    let source = source();
    let flat = with_keys(&source, -7, 0);
    for (xml, code) in [
        (with_keys(&source, -8, -8), "gpKey"),
        (with_keys(&source, 8, 8), "gpKey"),
        (
            flat.replace("40 45 50 55 59 64", "38 45 50 55 59 64"),
            "gpVoice",
        ),
        (
            flat.replacen(
                "<Accidental>#</Accidental>",
                "<Accidental>?</Accidental>",
                1,
            ),
            "gpAccidental",
        ),
    ] {
        let mut host = Host::default();
        let original = open(&mut host);
        let (token, report) = upload(&mut host, &original, &archive(&xml), "1");
        assert_eq!(report["editable"], false, "{report}");
        assert_eq!(report["diagnostics"][0]["code"], code, "{report}");
        assert_eq!(
            answer(&mut host, &accept(&token, 2))["error"]["reason"],
            "importNotEditable"
        );
        assert_eq!(read(&mut host, &original, 1), original);
    }
}

#[test]
fn guarded_acoustic_layout_controls_name_their_refusal() {
    let source = source();
    let positive = grouping(&["2", "2", "2", "2"]);
    let changed = grouping(&["3", "3", "2", "0"]);
    let padded = grouping(&["2", "2", "2", "2", "0"]);
    let xml_space = grouping(&[" \t2\r\n ", "2", "2", "2", " \t0\r\n "]);
    let program25 = source.replace("<Program>24</Program>", "<Program>25</Program>");
    for (name, xml) in [
        ("layout absent", with_layouts(&source, "", "")),
        ("layout inherited", with_layouts(&source, &padded, "")),
        (
            "different finalized rules",
            with_layouts(&source, &positive, &changed),
        ),
        (
            "acoustic program 25",
            with_layouts(&program25, &positive, &changed),
        ),
        (
            "XML whitespace",
            with_layouts(&source, &xml_space, &xml_space),
        ),
    ] {
        let mut host = Host::default();
        let original = open(&mut host);
        let (_, report) = upload(&mut host, &original, &archive(&xml), "1");
        assert_eq!(report["editable"], true, "{name}: {report}");
        assert_eq!(
            reports(&report, "gpBarLayout"),
            name != "layout absent",
            "{name}"
        );
        assert_eq!(read(&mut host, &original, 1), original);
    }

    let base = property(1124139010, "8");
    let group = property(1124139264, "2");
    let zero = property(1124139265, "0");
    let controls = [
        ("leading zero", grouping(&["0", "2"])),
        ("interior zero", grouping(&["2", "0", "2"])),
        ("all zero", grouping(&["0", "0"])),
        ("missing base", layout(&group)),
        ("base after groups", layout(&format!("{group}{base}"))),
        (
            "bad base",
            layout(&format!("{}{group}", property(1124139010, "3"))),
        ),
        ("duplicate base", layout(&format!("{base}{base}{group}"))),
        ("duplicate group", layout(&format!("{base}{group}{group}"))),
        (
            "sparse group",
            layout(&format!("{base}{group}{}", property(1124139266, "0"))),
        ),
        ("reordered groups", layout(&format!("{base}{zero}{group}"))),
        (
            "noncanonical ID",
            layout(&format!(
                "{base}{}",
                group.replace("1124139264", "01124139264")
            )),
        ),
        (
            "escaped ID",
            layout(&format!(
                "{base}{}",
                group.replace("1124139264", "&#49;124139264")
            )),
        ),
        ("entity zero", grouping(&["2", "&#48;"])),
        ("hexadecimal zero", grouping(&["2", "&#x30;"])),
        ("CDATA zero", grouping(&["2", "<![CDATA[0]]>"])),
        ("split positive", grouping(&["1<!-- formatting -->2", "0"])),
        ("zero padding alias", grouping(&["2", "00"])),
        ("non-XML whitespace", grouping(&["2", "\u{a0}0"])),
        (
            "unknown field",
            layout(&format!("{base}{group}{}", property(1124139296, "0"))),
        ),
        (
            "wrong numeric element",
            padded.replace("<Int>0</Int>", "<Float>0</Float>"),
        ),
        (
            "outer attribute",
            padded.replace("<XProperties>", "<XProperties bogus=\"0\">"),
        ),
        (
            "outer text",
            padded.replace("<XProperties>", "<XProperties>extra"),
        ),
        ("two containers", format!("{padded}{positive}")),
    ];
    let library = Library::new();
    for (name, xml) in controls
        .into_iter()
        .map(|(name, bad)| (name, with_layouts(&source, &positive, &bad)))
        .chain([
            ("strict slots", source.replace("0 1 -1 -1", "0 1 -1")),
            (
                "reused voice parent",
                source.replace("2 3 -1 -1", "2 1 -1 -1"),
            ),
            (
                "empty second voice",
                source.replace("<Beats>2 3 4 4 4</Beats>", "<Beats/>"),
            ),
            ("slot 3", source.replace("0 1 -1 -1", "0 -1 1 -1")),
            (
                "slot 2 absent later",
                source.replace("2 3 -1 -1", "2 -1 -1 -1"),
            ),
            (
                "implicit dynamics",
                source.replacen("<Dynamic>MF</Dynamic>", "", 1),
            ),
            (
                "different dynamics",
                source.replacen("<Dynamic>MF</Dynamic>", "<Dynamic>F</Dynamic>", 1),
            ),
            (
                "electric program",
                source.replace("<Program>24</Program>", "<Program>29</Program>"),
            ),
            (
                "noncanonical program",
                source.replace("<Program>24</Program>", "<Program>024</Program>"),
            ),
            (
                "ordinary tuned program 27",
                source.replace("<Program>24</Program>", "<Program>27</Program>"),
            ),
            (
                "minor mode",
                source.replace("<Mode>Major</Mode>", "<Mode>Minor</Mode>"),
            ),
            (
                "missing exact fill",
                source.replace("<Beats>2 3 4 4 4</Beats>", "<Beats>2 3 4 4</Beats>"),
            ),
        ])
    {
        let mut host = library.host();
        let original = open(&mut host);
        let (token, report) = upload(&mut host, &original, &archive(&xml), "1");
        assert_eq!(report["editable"], false, "{name}: {report}");
        assert_eq!(
            report["diagnostics"][0]["code"],
            match name {
                "implicit dynamics" | "different dynamics" => "gpDynamic",
                "missing exact fill" => "gpEmptyBeat",
                "strict slots"
                | "reused voice parent"
                | "empty second voice"
                | "slot 3"
                | "slot 2 absent later"
                | "electric program"
                | "noncanonical program"
                | "ordinary tuned program 27"
                | "minor mode" => "gpVoice",
                _ => "gpPairBeaming",
            },
            "{name}: {report}"
        );
        assert_eq!(
            answer(&mut host, &accept(&token, 2))["error"]["reason"],
            "importNotEditable"
        );
        assert_eq!(read(&mut host, &original, 1), original);
        library.expect_empty();
    }

    let mut host = library.host();
    let original = open(&mut host);
    let source = single_lane(&source);
    let (_, valid) = upload(
        &mut host,
        &original,
        &archive(&with_layouts(&source, &positive, &positive)),
        "1",
    );
    assert_eq!(valid["editable"], true, "{valid}");
    let (_, refused) = upload(
        &mut host,
        &original,
        &archive(&with_layouts(&source, &padded, &padded)),
        "2",
    );
    assert_eq!(refused["editable"], false, "{refused}");
    assert_eq!(refused["fatal"], 0);
    assert!(reports(&refused, "gpProfile"));
}

#[test]
fn gp7_pairs_keep_the_existing_layout_and_steel_preset_policies() {
    let score = source();
    let positive = grouping(&["2", "2", "2", "2"]);
    let single = with_layouts(&single_lane(&score), &positive, &positive);
    for (xml, paired) in [(&score, true), (&single, false)] {
        let flagged = xml.replace(
            "</GPIF>",
            "<Score><MultiVoice>0</MultiVoice></Score></GPIF>",
        );
        let steel = xml
            .replace("<Program>24</Program>", "<Program>25</Program>")
            .replace(
                "</Track>",
                r#"<InstrumentSet><Type>steelGuitar</Type></InstrumentSet>
            <Sounds><Sound><Name>Steel practice</Name>
            <Path>Stringed/Acoustic Guitars/Steel Guitar</Path><Role>Factory</Role>
            <MIDI><Program>25</Program></MIDI>
            <RSE><SoundbankPatch>D-Steel</SoundbankPatch><EffectChain>
            <Effect id="M07_DynamicClassicDynamic"><Parameters>0.5 0.6 0.7</Parameters></Effect>
            </EffectChain></RSE></Sound></Sounds></Track>"#,
            );
        let hall = steel.replace(
            "</EffectChain>",
            r#"<Effect id="M01_StudioReverbHallConcertHall"><Parameters>0 0 0.5 0.5 1 1</Parameters></Effect></EffectChain>"#,
        );
        for (xml, gp7_editable, gp8_editable, omission) in [
            (flagged, false, true, "gpScoreLayout"),
            (steel, true, true, "gpStaticSound"),
            (hall, true, false, "gpStaticSound"),
        ] {
            for (file, editable) in [
                (with_gp7_declarations(&xml), gp7_editable),
                (xml, gp8_editable),
            ] {
                let library = Library::new();
                let mut host = library.host();
                let original = open(&mut host);
                let (token, report) = upload(&mut host, &original, &archive(&file), "1");
                assert_eq!(report["editable"], editable, "{report}");
                assert_eq!(read(&mut host, &original, 1), original);
                library.expect_empty();
                if editable {
                    assert!(reports(&report, omission), "{report}");
                    let imported = call(&mut host, accept(&token, 2))["page"].clone();
                    assert_eq!(
                        bar(&imported, 0)["voices"].as_array().unwrap().len(),
                        if paired { 2 } else { 1 }
                    );
                    if paired {
                        assert_eq!(assert_music(&imported, TWO_VOICES), (26, 26));
                        compare_preview(&mut host, &imported, TWO_VOICES);
                    }
                } else {
                    assert_eq!(report["fatal"], u8::from(paired), "{report}");
                    assert!(reports(&report, "gpProfile"), "{report}");
                    assert_eq!(
                        answer(&mut host, &accept(&token, 2))["error"]["reason"],
                        "importNotEditable"
                    );
                    assert_eq!(read(&mut host, &original, 1), original);
                    library.expect_empty();
                }
            }
        }
    }
}

#[test]
fn touching_same_key_on_different_strings_releases_before_reattack() {
    let xml = source();
    let start = xml.find("<Note id=\"2\">").unwrap();
    let end = start + xml[start..].find("</Note>").unwrap() + "</Note>".len();
    let third = xml[start..end]
        .replace("id=\"2\"", "id=\"3\"")
        .replace("<Fret>3</Fret>", "<Fret>8</Fret>")
        .replace("<Step>D</Step>", "<Step>G</Step>");
    let xml = xml
        .replace("</Note></Notes>", &format!("</Note>{third}</Notes>"))
        .replace(
            "<Beat id=\"3\"><Rhythm ref=\"2\"/><Notes>2</Notes>",
            "<Beat id=\"3\"><Rhythm ref=\"2\"/><Notes>3</Notes>",
        );
    let mut host = Host::default();
    let original = open(&mut host);
    let (token, report) = upload(&mut host, &original, &archive(&xml), "1");
    assert_eq!(report["editable"], true, "{report}");
    let imported = call(&mut host, accept(&token, 2))["page"].clone();
    for rate in [44_100, 48_000] {
        let output = preview(&mut host, &imported, rate);
        let frame = |position| (position * u64::from(rate) + 4) / 8;
        assert!(output.contains(&(67, frame(3), frame(4), 80)));
        assert!(output.contains(&(67, frame(4), frame(6), 80)));
        assert_eq!(output.len(), 26);
    }

    // Shift the same pitch to the next secondary beat, where it overlaps voice 1.
    let overlap = xml
        .replace(
            "<Beat id=\"3\"><Rhythm ref=\"2\"/><Notes>3</Notes>",
            "<Beat id=\"3\"><Rhythm ref=\"2\"/><Notes>2</Notes>",
        )
        .replace(
            "<Beat id=\"4\"><Rhythm ref=\"3\"/><Notes>2</Notes>",
            "<Beat id=\"4\"><Rhythm ref=\"3\"/><Notes>3</Notes>",
        );
    let (_, refused) = upload(&mut host, &imported, &archive(&overlap), "2");
    assert_eq!(refused["diagnostics"][0]["code"], "gpVoice", "{refused}");
}

#[test]
fn superseded_cancelled_and_stale_reviews_keep_the_open_score_and_history() {
    for source in [EXERCISE, WITH_REST] {
        reviews_keep_the_open_score_and_history(source);
        reviews_keep_the_open_score_and_history(&archive(&with_gp7_declarations(&gpif(source))));
    }
}

/// Opens a score, inserts two notes and undoes the second one. Returns the
/// pages with both notes and after the Undo.
fn open_with_history(host: &mut Host) -> (Json, Json) {
    let original = open(host);
    let insert = |onset, fret| {
        json!({"do":"edit","edits":[{
            "do":"insertFret",
            "at":{"staff":original["staff"],"measure":original["score"]["measures"][0]["measure"],
                  "voice":1,"onset":onset},
            "value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":fret}
        }]})
    };
    let first = submit(host, &original, 1, 2, insert("0", 2))["page"].clone();
    let second = submit(host, &first, 1, 3, insert("1", 3))["page"].clone();
    let changed = submit(host, &second, 1, 4, json!({"do":"undo"}))["page"].clone();
    let changed = read(host, &changed, 1);
    assert_eq!(changed["canUndo"], true);
    assert_eq!(changed["canRedo"], true);
    (second, changed)
}

fn reviews_keep_the_open_score_and_history(source: &[u8]) {
    let library = Library::new();
    let mut host = library.host();
    let (second, changed) = open_with_history(&mut host);
    let head = json!({"measure":changed["score"]["measures"][0]["measure"],"number":1});
    let copied_bar = submit(
        &mut host,
        &changed,
        1,
        10,
        json!({
            "do":"bars","command":"copy","from":head,"to":head
        }),
    )["page"]
        .clone();
    assert_eq!(copied_bar["clipboard"]["count"], 1);
    let at = json!({"bar":head,"onset":"0","event":bar(&copied_bar,0)["voices"][0]["cells"][0]["event"]});
    let copied = submit(
        &mut host,
        &copied_bar,
        1,
        11,
        json!({
            "do":"beats","passage":{"command":"copy","previous":null,"range":{
                "part":copied_bar["score"]["parts"][0]["part"],"staff":copied_bar["staff"],"voice":1,"from":at,"to":at
            }}
        }),
    );
    assert_eq!(copied["beatClipboard"]["count"], 1);
    let changed = read(&mut host, &copied["page"], 1);
    let superseded = finish_upload(&mut host, &changed, source, "1");
    let (current, report) = upload(&mut host, &changed, source, "2");
    assert_eq!(report["editable"], true);
    assert_eq!(
        answer(&mut host, &accept(&superseded, 5))["error"]["reason"],
        "staleImport"
    );
    call(&mut host, json!({"call":"importCancel","token":current}));
    assert_eq!(
        answer(&mut host, &accept(&current, 6))["error"]["reason"],
        "staleImport"
    );
    assert_eq!(read(&mut host, &changed, 1), changed);
    library.expect_empty();

    let (stale, _) = upload(&mut host, &changed, source, "3");
    let redone = submit(&mut host, &changed, 1, 7, json!({"do":"redo"}))["page"].clone();
    let redone = read(&mut host, &redone, 1);
    assert_eq!(
        answer(&mut host, &accept(&stale, 8))["error"]["reason"],
        "staleImport"
    );
    assert_eq!(read(&mut host, &redone, 1), redone);
    assert_eq!(bar(&redone, 0), bar(&second, 0));
    let paste = submit(
        &mut host,
        &redone,
        1,
        12,
        json!({
            "do":"beats","passage":{"command":"paste","clipboard":copied["beatClipboard"]["token"],"replace":false,
              "at":{"part":redone["score"]["parts"][0]["part"],"staff":redone["staff"],"voice":1,
                    "bar":{"measure":redone["score"]["measures"][1]["measure"],"number":2},"onset":"0"}}
        }),
    );
    assert_eq!(paste["beatClipboard"], copied["beatClipboard"]);
    assert_eq!(paste["page"]["clipboard"], copied_bar["clipboard"]);
    assert_eq!(
        bar(&paste["page"], 1)["voices"][0]["cells"][0]["notes"][0]["midi"],
        66
    );
    library.expect_empty();
}

#[test]
fn refused_silence_keeps_the_open_score_and_history() {
    let [melody, bass] = ["0 1 0 1 0 1 0 1", "2 3 4 4 4"];
    let silent = with_empty_lists([melody, bass, "6 6 6 6", "6 6 6 6"]);
    let empty = with_empty_lists([melody, bass, melody, "8 4 4 4"]);
    for (xml, at, diagnostic) in [
        (silent.clone(), [0, 2, 0], SILENT_BAR),
        (with_gp7_declarations(&silent), [0, 2, 0], GP7_SILENT_BAR),
        (empty.clone(), [2, 2, 1], EMPTY_LIST),
        (with_gp7_declarations(&empty), [2, 2, 1], EMPTY_LIST),
    ] {
        let bytes = archive(&xml);
        let library = Library::new();
        let mut host = library.host();
        let (second, changed) = open_with_history(&mut host);
        let reason = |host: &mut Host, token: &Json| {
            answer(host, &accept(token, 5))["error"]["reason"].clone()
        };

        let (replaced, report) = upload(&mut host, &changed, &bytes, "1");
        assert_refused(&report, at, diagnostic);
        assert_eq!(reason(&mut host, &replaced), "importNotEditable");
        assert_eq!(read(&mut host, &changed, 1), changed);

        let (cancelled, report) = upload(&mut host, &changed, &bytes, "2");
        assert_refused(&report, at, diagnostic);
        assert_eq!(reason(&mut host, &replaced), "staleImport");
        call(&mut host, json!({"call":"importCancel","token":cancelled}));
        assert_eq!(reason(&mut host, &cancelled), "staleImport");
        assert_eq!(read(&mut host, &changed, 1), changed);

        let (old, _) = upload(&mut host, &changed, &bytes, "3");
        let redone = submit(&mut host, &changed, 1, 6, json!({"do":"redo"}))["page"].clone();
        assert_eq!(reason(&mut host, &old), "staleImport");
        assert_eq!(bar(&redone, 0), bar(&second, 0));
        let undone = submit(&mut host, &redone, 1, 7, json!({"do":"undo"}))["page"].clone();
        assert_eq!(bar(&undone, 0), bar(&changed, 0));
        library.expect_empty();
    }
}

#[test]
fn paired_density_and_shared_occurrence_limits_remain_bounded() {
    for (measures, quarters, editable, first) in [
        (1, 4, true, "gpTempoAppearance"),
        (1, 5, false, "gpVoice"),
        (129, 4, false, "gpProjectionLimit"),
    ] {
        let mut host = Host::default();
        let original = open(&mut host);
        let (token, report) = upload(
            &mut host,
            &original,
            &archive(&regular_source(
                measures,
                quarters,
                4,
                quarters * 32,
                "128th",
            )),
            "1",
        );
        assert_eq!(report["editable"], editable, "{report}");
        assert_eq!(report["diagnostics"][0]["code"], first);
        if !editable {
            assert_eq!(
                answer(&mut host, &accept(&token, 2))["error"]["reason"],
                "importNotEditable"
            );
        }
        assert_eq!(read(&mut host, &original, 1), original);
    }
}

#[test]
fn written_rests_count_toward_the_lane_and_score_limits() {
    let mut host = Host::default();
    let dense = import(&mut host, &archive(&resting_source(5, &[[128, 128]])));
    for lane in bar(&dense, 0)["voices"].as_array().unwrap() {
        assert_eq!(lane["cellCount"], 128);
        assert_eq!(lane["cells"][0]["kind"], "notes");
        assert_eq!(lane["cells"][1]["kind"], "rest");
    }
    assert_pair_refusal(&resting_source(5, &[[129, 128]]), [1, 1, 0], PAIR_DENSE);
    assert_pair_refusal(&resting_source(5, &[[128, 129]]), [2, 1, 0], PAIR_DENSE);

    // 32,769 events and 258 tones stay far below the budget for both together.
    let mut bars = vec![[128, 128]; 126];
    bars.extend([[65, 65], [65, 65], [125, 128]]);
    assert_eq!(bars.iter().flatten().sum::<usize>(), 32_769);
    let mut host = Host::default();
    let original = open(&mut host);
    let (token, report) = upload(
        &mut host,
        &original,
        &archive(&resting_source(4, &bars)),
        "1",
    );
    assert_eq!(report["fatal"], 1, "{report}");
    assert_eq!(
        report["diagnostics"][0]["code"], "gpProjectionLimit",
        "{report}"
    );
    assert_eq!(
        answer(&mut host, &accept(&token, 2))["error"]["reason"],
        "importNotEditable"
    );
    assert_eq!(read(&mut host, &original, 1), original);
}

fn later_beat(source: &str, beat: &str, rhythm: &str) -> String {
    source
        .replace(
            "<Voice id=\"3\"><Beats>2 3 4 4 4</Beats>",
            "<Voice id=\"3\"><Beats>5 3 4 4 4</Beats>",
        )
        .replace("</Beat></Beats>", &format!("</Beat>{beat}</Beats>"))
        .replace(
            "</Rhythm></Rhythms>",
            &format!("</Rhythm>{rhythm}</Rhythms>"),
        )
}

#[test]
fn paired_out_of_profile_syntax_reports_the_source_occurrence() {
    let source = source();
    let late_clef = source.replace(
        "<Bar id=\"1\"><Clef>G2</Clef>",
        "<Bar id=\"1\"><Clef>F4</Clef>",
    );
    for (name, xml, at, reason) in [
        (
            "sforzando",
            source.replacen("<Dynamic>MF</Dynamic>", "<Dynamic>SFZ</Dynamic>", 1),
            [1, 1, 1],
            PAIR_DYNAMIC_PROFILE,
        ),
        (
            "bass clef",
            source.replacen("<Clef>G2</Clef>", "<Clef>F4</Clef>", 1),
            [0, 1, 0],
            PAIR_CLEF,
        ),
        (
            "256th",
            source.replacen(
                "<NoteValue>Eighth</NoteValue>",
                "<NoteValue>256th</NoteValue>",
                1,
            ),
            [1, 1, 1],
            PAIR_RHYTHM_PROFILE,
        ),
        (
            "later sforzando",
            later_beat(
                &source,
                "<Beat id=\"5\"><Rhythm ref=\"1\"/><Notes>2</Notes><Dynamic>SFZ</Dynamic></Beat>",
                "",
            ),
            [2, 2, 1],
            PAIR_DYNAMIC_PROFILE,
        ),
        ("later bass clef", late_clef, [0, 2, 0], PAIR_CLEF),
        (
            "later 256th",
            later_beat(
                &source,
                "<Beat id=\"5\"><Rhythm ref=\"4\"/><Notes>2</Notes><Dynamic>MF</Dynamic></Beat>",
                "<Rhythm id=\"4\"><NoteValue>256th</NoteValue></Rhythm>",
            ),
            [2, 2, 1],
            PAIR_RHYTHM_PROFILE,
        ),
    ] {
        assert!(!xml.is_empty(), "{name}");
        assert_pair_refusal(&xml, at, reason);
    }

    for (before, after, code) in [
        (
            "<Dynamic>MF</Dynamic>",
            "<Dynamic>nonsense</Dynamic>",
            "gpDynamic",
        ),
        (
            "<Dynamic>MF</Dynamic>",
            "<Dynamic mode=\"invalid\">SFZ</Dynamic>",
            "gpDynamic",
        ),
        ("<Clef>G2</Clef>", "<Clef>nonsense</Clef>", "gpClef"),
        (
            "<NoteValue>Eighth</NoteValue>",
            "<NoteValue>nonsense</NoteValue>",
            "gpRhythm",
        ),
    ] {
        let mut host = Host::default();
        let original = open(&mut host);
        let (_, report) = upload(
            &mut host,
            &original,
            &archive(&source.replacen(before, after, 1)),
            "1",
        );
        assert_eq!(report["diagnostics"][0]["code"], code, "{after}");
    }
}

#[test]
fn paired_voice_reuse_names_the_actual_reference() {
    let source = source();
    for (before, after, measure, voice) in [
        ("2 3 -1 -1", "2 1 -1 -1", 2, 2),
        ("2 3 -1 -1", "0 3 -1 -1", 2, 1),
        ("0 1 -1 -1", "0 0 -1 -1", 1, 2),
    ] {
        let mut host = Host::default();
        let original = open(&mut host);
        let (_, report) = upload(
            &mut host,
            &original,
            &archive(&source.replacen(before, after, 1)),
            "1",
        );
        let issue = &report["diagnostics"][0];
        assert_eq!(issue["code"], "gpVoice");
        assert_eq!(
            issue["message"],
            "A paired GP staff bar reuses a voice definition."
        );
        assert_eq!(
            issue["location"],
            json!({"part":1,"staff":1,"voice":voice,"measure":measure,"element":0})
        );
    }
    let mut host = Host::default();
    let original = open(&mut host);
    let broken = source.replacen("2 3 -1 -1", "2 8777 -1 -1", 1);
    let (_, report) = upload(&mut host, &original, &archive(&broken), "1");
    assert_eq!(report["diagnostics"][0]["code"], "gpReference");
    assert_eq!(report["diagnostics"][0]["location"]["measure"], 2);
}

#[test]
fn the_pair_obeys_the_editor_measure_length_limit() {
    for (whole_notes, editable) in [(8, true), (9, false)] {
        let mut host = Host::default();
        let original = open(&mut host);
        let xml = regular_source(2, whole_notes, 1, whole_notes, "Whole");
        let (token, report) = upload(&mut host, &original, &archive(&xml), "1");
        assert_eq!(report["editable"], editable, "{report}");
        if editable {
            let accepted = call(&mut host, accept(&token, 2))["page"].clone();
            for measure in 0..2 {
                let lanes = bar(&accepted, measure)["voices"].as_array().unwrap();
                assert_eq!(lanes.len(), 2);
                for lane in lanes {
                    assert_eq!(lane["cells"].as_array().unwrap().len(), whole_notes);
                }
            }
        } else {
            assert_eq!(report["fatal"], 1);
            assert_eq!(report["diagnostics"][0]["code"], "gpVoice");
            assert_eq!(
                answer(&mut host, &accept(&token, 2))["error"]["reason"],
                "importNotEditable"
            );
            assert_eq!(read(&mut host, &original, 1), original);
        }
    }
}

const SILENT_BAR: (&str, &str) = (
    "gpVoice",
    "This paired GP8 bar needs a sounding note in at least one voice.",
);
const GP7_SILENT_BAR: (&str, &str) = (
    "gpVoice",
    "This paired GP7 bar needs a sounding note in at least one voice.",
);
const EMPTY_LIST: (&str, &str) = (
    "gpVoice",
    "A written rest must omit the Notes element. An empty note list is ambiguous.",
);

/// The location of a voice, measure and element on the only staff.
fn place([voice, measure, element]: [u32; 3]) -> Json {
    json!({"part":1,"staff":1,"voice":voice,"measure":measure,"element":element})
}

const PAIR_DYNAMIC_PROFILE: (&str, &str) = (
    "gpDynamic",
    "A GP dynamic marking is outside the paired dynamic profile.",
);
const PAIR_CLEF: (&str, &str) = ("gpClef", "The GP guitar needs a treble clef.");
const PAIR_RHYTHM_PROFILE: (&str, &str) = (
    "gpRhythm",
    "A GP note value is outside the paired rhythm profile.",
);
const PAIR_TEMPO: (&str, &str) = (
    "gpTempo",
    "Paired GP guitars need one opening tempo in quarter notes.",
);
const PAIR_TUPLETS: (&str, &str) = ("gpRhythm", "Paired GP guitars cannot use tuplets.");
const PAIR_CHORD: (&str, &str) = (
    "gpVoice",
    "A single paired GP guitar needs one ordinary tone or a written rest per beat.",
);
const PAIR_LET_RING: (&str, &str) = ("gpLetRing", "Paired GP guitars cannot use let ring marks.");
const PAIR_SHORT: (&str, &str) = (
    "gpEmptyBeat",
    "GP notes and rests must account for the entire written bar.",
);
const PAIR_LONG: (&str, &str) = (
    "gpBarOverflow",
    "GP notes and rests extend beyond the end of their bar.",
);
const PAIR_DENSE: (&str, &str) = (
    "gpVoice",
    "A paired GP voice may contain at most 128 written events in one bar.",
);
const PAIR_CONFLICT: (&str, &str) = (
    "gpVoice",
    "Paired GP tones need matching written pitches and independent strings and sounding keys.",
);
const PAIR_MISSING_SECOND: (&str, &str) = (
    "gpVoice",
    "The second voice of a paired GP guitar needs written notes or rests in every bar.",
);
const PAIR_EMPTY_VOICE: (&str, &str) = (
    "gpVoice",
    "A paired GP voice needs written notes or rests in every bar.",
);

/// Expects one fatal refusal of the pair at the given place.
fn assert_refused_at(report: &Json, location: Json, (code, message): (&str, &str)) {
    assert_eq!(report["editable"], false, "{report}");
    assert_eq!(report["fatal"], 1, "{report}");
    let [issue] = report["diagnostics"].as_array().unwrap().as_slice() else {
        panic!("expected one diagnostic: {report}");
    };
    assert_eq!(issue["severity"], "fatal", "{report}");
    assert_eq!(issue["code"], code, "{report}");
    assert_eq!(issue["location"], location, "{report}");
    assert_eq!(issue["message"], message);
}

fn assert_refused(report: &Json, at: [u32; 3], diagnostic: (&str, &str)) {
    assert_refused_at(report, place(at), diagnostic);
}

/// Reviews a pair that has to be refused, and expects no other effect.
fn assert_pair_refusal(xml: &str, at: [u32; 3], diagnostic: (&str, &str)) {
    assert_pair_refusal_at(xml, place(at), diagnostic);
}

fn assert_pair_refusal_at(xml: &str, location: Json, diagnostic: (&str, &str)) {
    let library = Library::new();
    let mut host = library.host();
    let original = open(&mut host);
    let (token, report) = upload(&mut host, &original, &archive(xml), "1");
    assert_refused_at(&report, location, diagnostic);
    assert_eq!(
        answer(&mut host, &accept(&token, 2))["error"]["reason"],
        "importNotEditable"
    );
    assert_eq!(read(&mut host, &original, 1), original);
    library.expect_empty();
}

fn assert_paired_tempo_refusal(xml: &str, measure: u16) {
    assert_pair_refusal_at(
        xml,
        json!({"part":0,"staff":0,"voice":0,"measure":measure,"element":0}),
        PAIR_TEMPO,
    );
}

#[test]
fn recognized_long_and_short_values_report_the_paired_rhythm_limit() {
    let source = source();
    for value in ["Long", "DoubleWhole", "256th"] {
        let early = source.replacen(
            "<NoteValue>Eighth</NoteValue>",
            &format!("<NoteValue>{value}</NoteValue>"),
            1,
        );
        assert_pair_refusal(&early, [1, 1, 1], PAIR_RHYTHM_PROFILE);
        let late = later_beat(
            &source,
            "<Beat id=\"5\"><Rhythm ref=\"4\"/><Notes>2</Notes><Dynamic>MF</Dynamic></Beat>",
            &format!("<Rhythm id=\"4\"><NoteValue>{value}</NoteValue></Rhythm>"),
        );
        assert_pair_refusal(&late, [2, 2, 1], PAIR_RHYTHM_PROFILE);

        let mut host = Host::default();
        let original = open(&mut host);
        let (_, one_voice) = upload(&mut host, &original, &archive(&single_lane(&early)), "1");
        assert_eq!(one_voice["diagnostics"][0]["code"], "gpRhythm", "{value}");
        let broken = early.replacen(
            "<NoteValue>",
            "<AugmentationDot count=\"broken\"/><NoteValue>",
            1,
        );
        let (_, malformed) = upload(&mut host, &original, &archive(&broken), "2");
        assert_eq!(malformed["diagnostics"][0]["code"], "gpRhythm", "{value}");
    }
}

#[test]
fn alternative_tempo_units_report_the_paired_tempo_rule_after_integrity_checks() {
    let source = source();
    for value in ["120 1", "120 3", "120 4", "120 5", "9999 3"] {
        let changed = source.replacen(
            "<Value>120 2</Value>",
            &format!("<Value>{value}</Value>"),
            1,
        );
        assert_paired_tempo_refusal(&changed, 1);
        let mut host = Host::default();
        let original = open(&mut host);
        let (_, one_voice) = upload(&mut host, &original, &archive(&single_lane(&changed)), "1");
        assert_eq!(one_voice["diagnostics"][0]["code"], "gpTempo", "{value}");
    }
    let later_tempo = source.replace(
        "</Automation></Automations>",
        "</Automation><Automation><Type>Tempo</Type><Bar>1</Bar><Position>0</Position><Value>120 3</Value></Automation></Automations>",
    );
    assert_paired_tempo_refusal(&later_tempo, 2);
    let mut host = Host::default();
    let original = open(&mut host);
    let (_, quarter_note) = upload(&mut host, &original, EXERCISE, "1");
    assert_eq!(quarter_note["editable"], true, "{quarter_note}");
    for (index, (value, code)) in [
        ("<Value>120 6</Value>", "gpTempo"),
        ("<Value>120 0</Value>", "gpTempo"),
        ("<Value>120</Value>", "gpTempo"),
        ("<Value>120 3 2</Value>", "gpTempo"),
        ("<Value>120 2 3</Value>", "gpTempo"),
        ("<Value>120.5 3</Value>", "gpTempo"),
        ("<Value>0 3</Value>", "gpTempo"),
        ("<Value>65536 3</Value>", "gpTempo"),
        ("<Value>120 bogus</Value>", "gpTempo"),
        ("<Value marker=\"extra\">120 3</Value>", "gpReference"),
    ]
    .into_iter()
    .enumerate()
    {
        let xml = source.replacen("<Value>120 2</Value>", value, 1);
        let (_, malformed) = upload(
            &mut host,
            &original,
            &archive(&xml),
            &(index + 2).to_string(),
        );
        assert_eq!(
            malformed["diagnostics"][0]["code"], code,
            "{value}: {malformed}"
        );
    }
}

fn with_tempos(xml: &str, points: &[(usize, &str, &str)]) -> String {
    use std::fmt::Write as _;

    let start = xml.find("<Automations>").unwrap() + "<Automations>".len();
    let end = start + xml[start..].find("</Automations>").unwrap();
    let mut list = String::new();
    for (bar, offset, value) in points {
        let _ = write!(
            list,
            "<Automation><Type>Tempo</Type><Bar>{bar}</Bar><Position>{offset}</Position><Value>{value}</Value></Automation>"
        );
    }
    let mut xml = xml.to_owned();
    xml.replace_range(start..end, &list);
    xml
}

#[test]
fn an_alternative_tempo_unit_cannot_hide_a_tempo_integrity_error() {
    let source = source();
    for (name, points, code, measure, variants) in [
        (
            "duplicate",
            [(0, "0", "120 2"), (0, "0", "120 2")],
            "gpTempo",
            Some(1),
            &[0, 1][..],
        ),
        (
            "descending",
            [(0, "0.5", "120 2"), (0, "0", "120 2")],
            "gpTempoOrder",
            Some(1),
            &[0, 1][..],
        ),
        (
            "dangling bar",
            [(0, "0", "120 2"), (9, "0", "120 2")],
            "gpTempo",
            None,
            &[0, 1][..],
        ),
        (
            "malformed rate",
            [(0, "0", "120 2"), (1, "0", "120.5 2")],
            "gpTempo",
            None,
            &[0][..],
        ),
    ] {
        let mut host = Host::default();
        let original = open(&mut host);
        let (token, control) = upload(
            &mut host,
            &original,
            &archive(&with_tempos(&source, &points)),
            "1",
        );
        assert_eq!(control["fatal"], 1, "{name}");
        let expected = &control["diagnostics"][0];
        assert_eq!(expected["code"], code, "{name}");
        assert_eq!(expected["location"]["measure"], json!(measure), "{name}");
        assert_eq!(
            answer(&mut host, &accept(&token, 2))["error"]["reason"],
            "importNotEditable"
        );
        for (generation, &index) in variants.iter().enumerate() {
            let mut changed = points;
            changed[index].2 = "120 3";
            let (token, report) = upload(
                &mut host,
                &original,
                &archive(&with_tempos(&source, &changed)),
                &(generation + 2).to_string(),
            );
            assert_eq!(report["fatal"], 1, "{name}, changed point {index}");
            assert_eq!(
                report["diagnostics"][0], *expected,
                "{name}, changed point {index}"
            );
            assert_eq!(
                answer(&mut host, &accept(&token, 3))["error"]["reason"],
                "importNotEditable"
            );
            assert_eq!(read(&mut host, &original, 1), original);
        }
    }

    for (points, measure) in [
        (&[(0, "0", "120 3")][..], 1),
        (&[(0, "0", "120 3"), (1, "0", "120 2")][..], 1),
        (&[(0, "0", "120 2"), (1, "0", "120 3")][..], 2),
    ] {
        assert_paired_tempo_refusal(&with_tempos(&source, points), measure);
    }
}

/// The rest that both bars of the exercise share.
const SHARED_REST: &str = "<Beat id=\"2\"><Rhythm ref=\"1\"/><Dynamic>MF</Dynamic></Beat>";

/// Adds a copy of the D5 of voice 2 as note 3 on another stop.
fn with_third_note(xml: &str, string: u8, fret: u8, step: &str) -> String {
    let start = xml.find("<Note id=\"2\">").unwrap();
    let end = start + xml[start..].find("</Note>").unwrap() + "</Note>".len();
    let third = xml[start..end]
        .replace("id=\"2\"", "id=\"3\"")
        .replace("<String>4</String>", &format!("<String>{string}</String>"))
        .replace("<Fret>3</Fret>", &format!("<Fret>{fret}</Fret>"))
        .replace("<Step>D</Step>", &format!("<Step>{step}</Step>"));
    xml.replace("</Note></Notes>", &format!("</Note>{third}</Notes>"))
}

/// Adds beat 7, an eighth, and beat 8, a quarter, whose note lists are empty.
fn with_empty_lists(voices: [&str; 4]) -> String {
    let mut lists = String::new();
    for (beat, rhythm) in [("7", 0), ("8", 3)] {
        if voices.iter().any(|beats| beats.contains(beat)) {
            lists += &format!(
                "<Beat id=\"{beat}\"><Rhythm ref=\"{rhythm}\"/><Notes/><Dynamic>MF</Dynamic></Beat>"
            );
        }
    }
    with_beats(voices).replace("</Beat></Beats>", &format!("</Beat>{lists}</Beats>"))
}

/// Changes the exercise's meters without carrying over the original beaming groups.
fn with_meters(xml: &str, meters: [&str; 2]) -> String {
    let mut xml = with_layouts(xml, "", "");
    for (bar, meter) in meters.into_iter().enumerate() {
        let original = format!("<Time>4/4</Time><Bars>{bar}</Bars>");
        assert!(xml.contains(&original));
        xml = xml.replace(
            &original,
            &format!("<Time>{meter}</Time><Bars>{bar}</Bars>"),
        );
    }
    xml
}

/// Makes beat 6 of `with_beats` a triplet quarter rest.
fn with_triplet_rests(xml: &str) -> String {
    let triplet = "<Rhythm id=\"4\"><NoteValue>Quarter</NoteValue><PrimaryTuplet num=\"3\" den=\"2\"/></Rhythm>";
    xml.replace(
        "<Beat id=\"6\"><Rhythm ref=\"3\"/>",
        "<Beat id=\"6\"><Rhythm ref=\"4\"/>",
    )
    .replace(
        "</Rhythm></Rhythms>",
        &format!("</Rhythm>{triplet}</Rhythms>"),
    )
}

#[test]
fn silence_outside_the_paired_profile_reports_the_affected_voice_or_beat() {
    let rest = gpif(WITH_REST);
    assert!(rest.contains(SHARED_REST));
    import(&mut Host::default(), &archive(&rest));
    let [melody, bass] = ["0 1 0 1 0 1 0 1", "2 3 4 4 4"];
    for (voices, at, cause) in [
        ([melody, "2 3 4 4", melody, bass], [2, 1, 0], PAIR_SHORT),
        ([melody, "6 6 6", melody, bass], [2, 1, 0], PAIR_SHORT),
        ([melody, "6 6 6 6 6", melody, bass], [2, 1, 5], PAIR_LONG),
        ([melody, bass, "0 5 0 1 0 1 0", bass], [1, 2, 0], PAIR_SHORT),
        (
            [melody, "", melody, "6 3 4 4 4"],
            [2, 1, 0],
            PAIR_EMPTY_VOICE,
        ),
        ([melody, bass, "6 6 6 6", ""], [2, 2, 0], PAIR_EMPTY_VOICE),
    ] {
        eprintln!("{voices:?}");
        assert_pair_refusal(&with_beats(voices), at, cause);
    }

    let missing_dynamic = (
        "gpDynamic",
        "Paired GP guitars need a written dynamic on every note and rest.",
    );
    for (content, cause) in [
        ("", missing_dynamic),
        (
            "<Dynamic>P</Dynamic>",
            (
                "gpDynamic",
                "A GP rest changes the dynamic. Editing requires uniform dynamics within each part.",
            ),
        ),
        (
            "<Dynamic>MF</Dynamic><Chord>0</Chord>",
            (
                "gpChordDisplay",
                "A single paired GP guitar cannot use chord labels or diagrams.",
            ),
        ),
        (
            "<Dynamic>MF</Dynamic><Slashed/>",
            (
                "gpSlash",
                "A single paired GP guitar cannot use slash notation.",
            ),
        ),
        (
            "<Dynamic>MF</Dynamic><GraceNotes>BeforeBeat</GraceNotes>",
            (
                "gpProfile",
                "GP beat techniques, effects or formatting beyond written dynamics are outside the editable profile.",
            ),
        ),
        (
            "<Dynamic>MF</Dynamic><Properties><Property name=\"VibratoWTremBar\"><Strength>Wide</Strength></Property></Properties>",
            (
                "gpVibrato",
                "Written vibrato is outside the editable profile for this file.",
            ),
        ),
    ] {
        let beat = format!(r#"<Beat id="2"><Rhythm ref="1"/>{content}</Beat>"#);
        assert_pair_refusal(&rest.replace(SHARED_REST, &beat), [2, 1, 1], cause);
    }

    for (xml, at, cause) in [
        (
            with_triplet_rests(&with_beats([melody, "6 6 6 4 4", melody, bass])),
            [2, 1, 1],
            PAIR_TUPLETS,
        ),
        (
            with_triplet_rests(&with_beats([
                melody,
                bass,
                "5 5 5 5 5 5 5 5",
                "6 6 6 5 5 5 5",
            ])),
            [2, 2, 1],
            PAIR_TUPLETS,
        ),
        (
            with_empty_lists([melody, bass, melody, "8 4 4 4"])
                .replace("<Notes/><Dynamic>MF</Dynamic>", "<Notes/>"),
            [2, 2, 1],
            missing_dynamic,
        ),
        (
            with_third_note(&rest, 3, 7, "D").replace(
                "<Beat id=\"3\"><Rhythm ref=\"2\"/><Notes>2</Notes>",
                "<Beat id=\"3\"><Rhythm ref=\"2\"/><Notes>2 3</Notes>",
            ),
            [2, 1, 2],
            PAIR_CHORD,
        ),
        (
            rest.replace(
                "<Voice id=\"3\"><Beats>2 3 4 4 4</Beats>",
                "<Voice id=\"3\"><Beats/>",
            ),
            [2, 2, 0],
            PAIR_EMPTY_VOICE,
        ),
        (
            rest.replace("40 45 50 55 59 64", "38 45 50 55 59 64"),
            [0, 0, 0],
            (
                "gpVoice",
                "Paired GP guitars need standard six-string tuning and no capo.",
            ),
        ),
        (
            rest.replace("<Program>24</Program>", "<Program>29</Program>"),
            [0, 0, 0],
            (
                "gpVoice",
                "Paired GP guitars need an explicitly declared acoustic program 24 or 25.",
            ),
        ),
        (
            rest.replace(
                "</Automations></MasterTrack>",
                "</Automations><Anacrusis/></MasterTrack>",
            ),
            [0, 1, 0],
            (
                "gpVoice",
                "Paired GP guitars need full written bars throughout.",
            ),
        ),
    ] {
        assert_ne!(xml, rest);
        assert_pair_refusal(&xml, at, cause);
    }

    assert_pair_refusal_at(
        &rest.replace("<Mode>Major</Mode>", "<Mode>Minor</Mode>"),
        json!({"part":0,"staff":0,"voice":0,"measure":1,"element":0}),
        (
            "gpVoice",
            "Paired GP guitars need a regular major-key timeline without repeats.",
        ),
    );

    let bad_meter = with_meters(
        &with_beats([melody, bass, "6 6 6 6", "6 6 6 6"]),
        ["4/4", "4/3"],
    );
    let mut host = Host::default();
    let original = open(&mut host);
    let (token, report) = upload(&mut host, &original, &archive(&bad_meter), "1");
    assert_eq!(report["diagnostics"][0]["code"], "gpMeter", "{report}");
    assert_eq!(
        report["diagnostics"][0]["location"],
        place([1, 2, 0]),
        "{report}"
    );
    assert_eq!(
        answer(&mut host, &accept(&token, 2))["error"]["reason"],
        "importNotEditable"
    );
    assert_eq!(read(&mut host, &original, 1), original);
}

#[test]
fn a_silent_bar_and_an_empty_note_list_are_refused_where_they_stand() {
    let [melody, bass] = ["0 1 0 1 0 1 0 1", "2 3 4 4 4"];
    let [no_melody, no_bass] = ["5 5 5 5 5 5 5 5", "6 6 6 6"];
    for (voices, at, diagnostic) in [
        // A bar needs a tone in one of its voices.
        ([no_melody, no_bass, melody, bass], [0, 1, 0], SILENT_BAR),
        ([melody, bass, no_melody, no_bass], [0, 2, 0], SILENT_BAR),
        ([melody, bass, no_bass, no_bass], [0, 2, 0], SILENT_BAR),
        // A note list without notes does not say whether the beat is silent.
        ([melody, bass, melody, "8 8 8 8"], [2, 2, 1], EMPTY_LIST),
        ([melody, bass, melody, "2 3 6 8 4"], [2, 2, 4], EMPTY_LIST),
        (
            ["7 1 0 1 0 1 0 1", bass, melody, bass],
            [1, 1, 1],
            EMPTY_LIST,
        ),
        ([melody, bass, "0 1 0 1 8 0 1", bass], [1, 2, 5], EMPTY_LIST),
        // Voice 1 comes first, even where its list stands later in the bar.
        (
            [melody, bass, "0 1 0 1 0 1 0 7", "8 4 4 4"],
            [1, 2, 8],
            EMPTY_LIST,
        ),
        // One definition is named at the first of its uses.
        (
            [melody, "2 3 4 8 8", melody, "8 8 4 4"],
            [2, 1, 4],
            EMPTY_LIST,
        ),
        // The list is named before the silence around it, and in a short voice.
        ([melody, bass, no_melody, "6 6 6 8"], [2, 2, 4], EMPTY_LIST),
        ([melody, bass, melody, "4 4 8"], [2, 2, 3], EMPTY_LIST),
        // The first bar with one of these problems is decided first.
        (
            [no_melody, no_bass, melody, "8 2 3 4 4"],
            [0, 1, 0],
            SILENT_BAR,
        ),
        (
            [melody, "2 3 4 4 8", no_melody, no_bass],
            [2, 1, 5],
            EMPTY_LIST,
        ),
    ] {
        eprintln!("{voices:?}");
        assert_pair_refusal(&with_empty_lists(voices), at, diagnostic);
    }

    // The meter of a bar decides how much silence fills it.
    let waltz = |melody, bass| {
        with_beats(["0 1 0 1 0 1", "2 3 4 4", melody, bass])
            .replace("<Time>4/4</Time>", "<Time>3/4</Time>")
    };
    import(
        &mut Host::default(),
        &archive(&waltz("0 1 0 1 0 1", "6 6 6")),
    );
    assert_pair_refusal(&waltz("5 5 5 5 5 5", "6 6 6"), [0, 2, 0], SILENT_BAR);

    // Both bars of the exercise with rests share the definition of beat 2.
    let rest = gpif(WITH_REST);
    let later = SHARED_REST.replace("id=\"2\"", "id=\"5\"");
    for notes in ["<Notes/>", "<Notes> \n </Notes>"] {
        let listed = |beat: &str| beat.replace("<Dynamic>", &format!("{notes}<Dynamic>"));
        let shared = rest.replace(SHARED_REST, &listed(SHARED_REST));
        assert_pair_refusal(&shared, [2, 1, 1], EMPTY_LIST);
        let last_bar = later_beat(&rest, &listed(&later), "");
        assert_pair_refusal(&last_bar, [2, 2, 1], EMPTY_LIST);
    }
    let sounded = later.replace("<Dynamic>", "<Notes>2</Notes><Dynamic>");
    import(
        &mut Host::default(),
        &archive(&later_beat(&rest, &sounded, "")),
    );
}

#[test]
fn incomplete_silence_reports_the_first_failing_voice_in_the_current_meter() {
    const SHORT: (&str, &str) = (
        "gpEmptyBeat",
        "GP notes and rests must account for the entire written bar.",
    );
    const LONG: (&str, &str) = (
        "gpBarOverflow",
        "GP notes and rests extend beyond the end of their bar.",
    );
    let [melody, bass] = ["0 1 0 1 0 1 0 1", "2 3 4 4 4"];
    let [waltz_melody, waltz_bass] = ["0 1 0 1 0 1", "2 3 4 4"];

    for (meters, [first, second], [short, complete, long, ambiguous]) in [
        (
            ["4/4", "3/4"],
            [melody, bass],
            ["6 6", "6 6 6", "6 6 6 6", "6 8"],
        ),
        (
            ["3/4", "4/4"],
            [waltz_melody, waltz_bass],
            ["6 6 6", "6 6 6 6", "6 6 6 6 6", "6 8 6"],
        ),
    ] {
        for (one, two, voice, diagnostic) in [
            (complete, short, 2, SHORT),
            (complete, long, 2, LONG),
            (short, complete, 1, SHORT),
            (long, complete, 1, LONG),
            (long, short, 1, LONG),
            (short, long, 1, SHORT),
            (complete, complete, 0, SILENT_BAR),
        ] {
            let xml = with_meters(&with_beats([first, second, one, two]), meters);
            assert_pair_refusal(&xml, [voice, 2, 0], diagnostic);
        }
        let xml = with_meters(&with_empty_lists([first, second, long, ambiguous]), meters);
        assert_pair_refusal(&xml, [2, 2, 2], EMPTY_LIST);
    }

    // Both eighth and quarter rests count by their written length.
    let eighths = "5 5 5 5 5 5 5 5";
    for (one, two, voice, diagnostic) in [
        (eighths, "6 6 6", 2, SHORT),
        ("5 5 5 5 5 5 5", "6 6 6 6", 1, SHORT),
        (eighths, "6 6 6 6 6", 2, LONG),
    ] {
        assert_pair_refusal(
            &with_beats([melody, bass, one, two]),
            [voice, 2, 0],
            diagnostic,
        );
    }
    let waltz = with_meters(
        &with_beats([waltz_melody, waltz_bass, eighths, "6 6 6 6"]),
        ["3/4", "3/4"],
    );
    assert_pair_refusal(&waltz, [1, 2, 0], LONG);
}

#[test]
fn a_meter_change_keeps_a_complete_silent_lane_editable() {
    let [melody, bass] = ["0 1 0 1 0 1 0 1", "2 3 4 4 4"];
    let [waltz_melody, waltz_bass] = ["0 1 0 1 0 1", "2 3 4 4"];
    for (meters, voices, quarters) in [
        (["4/4", "3/4"], [melody, bass, waltz_melody, "6 6 6"], 3),
        (
            ["3/4", "4/4"],
            [waltz_melody, waltz_bass, melody, "6 6 6 6"],
            4,
        ),
    ] {
        let xml = with_meters(&with_beats(voices), meters);
        let imported = import(&mut Host::default(), &archive(&xml));
        let lanes = &bar(&imported, 1)["voices"];
        assert_eq!(lanes[0]["cellCount"], quarters * 2);
        assert_eq!(lanes[1]["cellCount"], quarters);
        for cell in lanes[1]["cells"].as_array().unwrap() {
            assert_eq!(cell["kind"], "rest");
        }
    }
}

#[test]
fn a_voice_can_rest_through_the_last_bar_while_the_clicks_go_on() {
    let melody = "0 1 0 1 0 1 0 1";
    let mut host = Host::default();
    let imported = import(
        &mut host,
        &archive(&with_beats([melody, "2 3 4 4 4", melody, "6 6 6 6"])),
    );
    let second_voice = preview(&mut host, &imported, 48_000)
        .into_iter()
        .filter(|&(key, ..)| key == 62)
        .map(|(_, start, end, _)| (start, end))
        .collect::<Vec<_>>();
    assert_eq!(
        second_voice,
        [
            (0, 18_000),
            (18_000, 24_000),
            (24_000, 48_000),
            (48_000, 72_000),
            (72_000, 96_000),
        ]
    );
    let practice = call(
        &mut host,
        json!({
            "call":"preview", "session":imported["score"]["session"],
            "revision":imported["score"]["revision"], "rate":48_000,
            "practice":{"percent":100,"startBar":2,"throughBar":2,"click":"both"},
        }),
    );
    assert_eq!(
        practice["practice"]["beats"],
        json!([[96_000, 120_000, 144_000, 168_000]])
    );
}

#[test]
fn a_rest_releases_its_place_but_not_the_tone_after_it() {
    let rest = gpif(WITH_REST);
    let sixteenth = |xml: &str| {
        xml.replace(
            "<Beat id=\"3\"><Rhythm ref=\"2\"/><Notes>2</Notes>",
            "<Beat id=\"3\"><Rhythm ref=\"2\"/><Notes>3</Notes>",
        )
    };
    let quarter = |xml: &str| {
        xml.replace(
            "<Beat id=\"4\"><Rhythm ref=\"3\"/><Notes>2</Notes>",
            "<Beat id=\"4\"><Rhythm ref=\"3\"/><Notes>3</Notes>",
        )
    };
    // The sixteenth on string 2 ends where voice 1 plays the same G4 again.
    let same_key = with_third_note(&rest, 4, 8, "G");
    let mut host = Host::default();
    let imported = import(&mut host, &archive(&sixteenth(&same_key)));
    let holds = preview(&mut host, &imported, 48_000);
    assert_eq!(holds.len(), 24);
    assert!(holds.contains(&(67, 18_000, 24_000, 80)));
    assert!(holds.contains(&(67, 24_000, 36_000, 80)));
    // A quarter note later both voices would hold that key.
    assert_pair_refusal(&quarter(&same_key), [2, 1, 3], PAIR_CONFLICT);
    // String 1 already sounds in voice 1.
    assert_pair_refusal(
        &sixteenth(&with_third_note(&rest, 5, 5, "A")),
        [2, 1, 2],
        PAIR_CONFLICT,
    );

    // The voices take turns on string 1, and every rest frees it at once.
    let turns = with_beats(["0 5 0 1 0 1 0 1", "2 3 6 4 4", "0 1 0 1 0 1 0 1", "6 4 4 4"]);
    let mut host = Host::default();
    let shared_string = sixteenth(&with_third_note(&turns, 5, 5, "A"));
    let imported = import(&mut host, &archive(&shared_string));
    let holds = preview(&mut host, &imported, 48_000);
    assert_eq!(holds.len(), 7 + 8 + 4 + 3);
    assert!(holds.contains(&(67, 0, 12_000, 80)));
    assert!(holds.contains(&(69, 18_000, 24_000, 80)));
    assert!(holds.contains(&(67, 24_000, 36_000, 80)));
}

#[test]
fn gp7_pair_refuses_written_marks_and_ties() {
    let gp7 = with_gp7_declarations(&source());
    let marked = gp7.replacen("</Properties></Note>", "</Properties><LetRing/></Note>", 1);
    assert_ne!(marked, gp7);
    assert_pair_refusal(&marked, [1, 1, 1], PAIR_LET_RING);

    // The opening two beats of voice 2 use the same D with reciprocal ties.
    // Later quarter notes still use the ordinary untied D definition.
    let destination = with_third_note(&gp7, 4, 3, "D").replace(
        "<Note id=\"3\">",
        r#"<Note id="4"><Tie origin="false" destination="true"/>"#,
    );
    let tied = with_third_note(&destination, 4, 3, "D")
        .replace(
            "<Note id=\"3\">",
            r#"<Note id="3"><Tie origin="true" destination="false"/>"#,
        )
        .replace(
            r#"<Beat id="2"><Rhythm ref="1"/><Notes>2</Notes>"#,
            r#"<Beat id="2"><Rhythm ref="1"/><Notes>3</Notes>"#,
        )
        .replace(
            r#"<Beat id="3"><Rhythm ref="2"/><Notes>2</Notes>"#,
            r#"<Beat id="3"><Rhythm ref="2"/><Notes>4</Notes>"#,
        );
    assert_pair_refusal(
        &tied,
        [2, 1, 1],
        ("gpTie", "Paired GP guitars cannot use written ties."),
    );
}

#[test]
fn gp7_pair_reattacks_the_same_stop_at_the_exact_release() {
    let turns = with_beats(["0 5 0 1 0 1 0 1", "2 3 6 4 4", "0 1 0 1 0 1 0 1", "6 4 4 4"]);
    // Voice 2 uses the same G stop as voice 1 and hands it back at beat 2.
    let same_stop = turns.replace(
        r#"<Beat id="3"><Rhythm ref="2"/><Notes>2</Notes>"#,
        r#"<Beat id="3"><Rhythm ref="2"/><Notes>0</Notes>"#,
    );
    let mut host = Host::default();
    let imported = import(&mut host, &archive(&with_gp7_declarations(&same_stop)));
    let voices = &bar(&imported, 0)["voices"];
    let release = &voices[1]["cells"][1];
    let reattack = &voices[0]["cells"][2];
    assert_eq!(release["onset"], "3/4");
    assert_eq!(reattack["onset"], "1");
    assert_ne!(release["event"], reattack["event"]);
    let [first, second] = [release, reattack].map(|cell| &cell["notes"][0]);
    assert_ne!(first["note"], second["note"]);
    for note in [first, second] {
        assert_eq!(note["stop"], json!({"string":1,"fret":3}));
        assert_eq!(note["midi"], 67);
    }
    let holds = preview(&mut host, &imported, 48_000);
    assert_eq!(holds.len(), 22);
    assert!(holds.contains(&(67, 18_000, 24_000, 80)));
    assert!(holds.contains(&(67, 24_000, 36_000, 80)));
}

#[test]
fn a_rest_leaves_earlier_source_errors_in_place() {
    let rest = gpif(WITH_REST);
    let source = source();
    let bogus = |xml: &str| {
        xml.replace(
            "<Rhythm id=\"1\"><NoteValue>Eighth</NoteValue>",
            "<Rhythm id=\"1\"><NoteValue>Bogus</NoteValue>",
        )
    };
    let beat = |content: &str| {
        rest.replace(
            SHARED_REST,
            &format!("<Beat id=\"2\">{content}<Dynamic>MF</Dynamic></Beat>"),
        )
    };
    let empty_list = beat("<Rhythm ref=\"1\"/><Notes/>");
    assert_pair_refusal(&empty_list, [2, 1, 1], EMPTY_LIST);
    let first_of_voice_2 = place([2, 1, 1]);
    let [melody, bass] = ["0 1 0 1 0 1 0 1", "2 3 4 4 4"];
    for (xml, code, location) in [
        (bogus(&empty_list), "gpRhythm", &first_of_voice_2),
        (bogus(&rest), "gpRhythm", &first_of_voice_2),
        // The empty list stands in the other voice of the same bar.
        (
            bogus(&with_empty_lists([
                melody,
                "6 4 4 4",
                "7 1 0 1 0 1 0 1",
                bass,
            ])),
            "gpRhythm",
            &place([2, 2, 1]),
        ),
        (
            bogus(&with_empty_lists([
                melody,
                "6 4 4 4",
                "0 1 0 1 0 1 2 3",
                "8 4 4 4",
            ])),
            "gpRhythm",
            &place([1, 2, 7]),
        ),
        // A gap in the first bar does not keep the last bar from being read.
        (
            bogus(&with_beats([melody, "6 6 6", melody, bass])),
            "gpRhythm",
            &place([2, 2, 1]),
        ),
        (
            beat("<Rhythm ref=\"8777\"/>"),
            "gpReference",
            &first_of_voice_2,
        ),
        (
            beat("<Rhythm ref=\"1\"/><Notes>8777</Notes>"),
            "gpReference",
            &first_of_voice_2,
        ),
        (
            beat("<Rhythm ref=\"1\"/><Notes>-1</Notes>"),
            "gpReference",
            &first_of_voice_2,
        ),
        (beat(""), "gpStructure", &first_of_voice_2),
        // Silence in beat 1 leaves its F♯5 without a use.
        (
            source.replace(
                "<Beat id=\"1\"><Rhythm ref=\"0\"/><Notes>1</Notes>",
                "<Beat id=\"1\"><Rhythm ref=\"0\"/>",
            ),
            "gpReference",
            &Json::Null,
        ),
    ] {
        let mut host = Host::default();
        let original = open(&mut host);
        let (token, report) = upload(&mut host, &original, &archive(&xml), "1");
        assert_eq!(report["fatal"], 1, "{report}");
        assert_eq!(report["diagnostics"][0]["code"], code, "{report}");
        assert_eq!(report["diagnostics"][0]["location"], *location, "{report}");
        assert_eq!(
            answer(&mut host, &accept(&token, 2))["error"]["reason"],
            "importNotEditable"
        );
        assert_eq!(read(&mut host, &original, 1), original);
    }

    // A first bar outside the profile is refused before the last bar is read.
    let silent = with_beats(["5 5 5 5 5 5 5 5", "6 6 6 6", melody, bass]);
    assert_pair_refusal(&bogus(&silent), [0, 1, 0], SILENT_BAR);
    let listed = with_empty_lists([melody, "6 4 4 8", melody, bass]);
    assert_pair_refusal(&bogus(&listed), [2, 1, 4], EMPTY_LIST);
    let triplets = with_triplet_rests(&with_beats([melody, "6 6 6 4 4", melody, bass]));
    assert_pair_refusal(&bogus(&triplets), [2, 1, 1], PAIR_TUPLETS);
}

#[test]
fn a_second_voice_is_written_in_every_bar_or_in_none() {
    let rest = with_beats([
        "0 5 0 1 0 1 0 5",
        "2 3 6 4 6",
        "0 1 0 1 0 1 0 1",
        "2 3 4 4 4",
    ]);
    import(&mut Host::default(), &archive(&rest));
    assert_pair_refusal(
        &rest.replace("2 3 -1 -1", "2 -1 -1 -1"),
        [2, 2, 0],
        PAIR_MISSING_SECOND,
    );
    let mut host = Host::default();
    let original = open(&mut host);
    let first_bar_alone = rest.replace("0 1 -1 -1", "0 -1 -1 -1");
    let (_, report) = upload(&mut host, &original, &archive(&first_bar_alone), "1");
    assert_eq!(report["fatal"], 1, "{report}");
    assert_eq!(report["diagnostics"][0]["code"], "gpVoice");
    assert_eq!(report["diagnostics"][0]["location"]["measure"], 2);
    assert_eq!(read(&mut host, &original, 1), original);

    let layout = grouping(&["2", "2", "2", "2"]);
    let one_voice = with_layouts(&single_lane(&rest), &layout, &layout).replace(
        "<Beat id=\"6\"><Rhythm ref=\"3\"/><Dynamic>MF</Dynamic></Beat>",
        "",
    );
    let (token, report) = upload(&mut host, &original, &archive(&one_voice), "2");
    assert_eq!(report["editable"], true, "{report}");
    assert!(
        report["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| name == "singleGuitarStaffVoice")
    );
    let accepted = call(&mut host, accept(&token, 2))["page"].clone();
    let lanes = bar(&accepted, 0)["voices"].as_array().unwrap();
    assert_eq!(lanes.len(), 1);
    assert_eq!(lanes[0]["cells"][1]["kind"], "rest");
}
#[test]
fn reports_the_actual_later_paired_beat() {
    let source = source();
    let later = |xml: &str, notes: &str, dynamic: &str| {
        let xml = xml.replace(
            r#"<Voice id="3"><Beats>2 3 4 4 4</Beats>"#,
            r#"<Voice id="3"><Beats>2 3 4 4 5</Beats>"#,
        );
        assert!(xml.contains(r#"<Voice id="3"><Beats>2 3 4 4 5</Beats>"#));
        xml
        .replace(
            "</Beat></Beats>",
            &format!(
                r#"</Beat><Beat id="5"><Rhythm ref="3"/><Notes>{notes}</Notes><Dynamic>{dynamic}</Dynamic></Beat></Beats>"#
            ),
        )
    };
    let control = later(&source, "2", "MF");
    let mut host = Host::default();
    let imported = import(&mut host, &archive(&control));
    assert_eq!(assert_music(&imported, TWO_VOICES), (26, 26));

    let chord = later(&with_third_note(&source, 3, 0, "G"), "2 3", "MF");
    let louder = later(&source, "2", "F");
    let extra_slot = source.replace("2 3 -1 -1", "2 3 1 -1");
    assert_pair_refusal(
        &extra_slot,
        [3, 2, 0],
        (
            "gpVoice",
            "Paired GP guitars use voice slots 1 and 2. The staff bar has an additional voice.",
        ),
    );
    let marked = with_third_note(&source, 4, 3, "D")
        .replace(r#"<Note id="3">"#, r#"<Note id="3"><LetRing/>"#);
    let let_ring = later(&marked, "3", "MF");
    for (xml, diagnostic) in [
        (chord, PAIR_CHORD),
        (
            louder,
            (
                "gpDynamic",
                "A GP beat changes the dynamic. Editing requires uniform dynamics within each part.",
            ),
        ),
        (let_ring, PAIR_LET_RING),
    ] {
        assert_pair_refusal(&xml, [2, 2, 5], diagnostic);
    }
}

fn sounding_late_pair(fret: u8) -> String {
    let source = source();
    let note = with_third_note(&source, 4, fret, "D");
    let pair = later_beat(
        &note,
        r#"<Beat id="5"><Rhythm ref="1"/><Notes>3</Notes><Dynamic>MF</Dynamic></Beat>"#,
        "",
    );
    assert_ne!(pair, source);
    pair
}

#[test]
fn sounding_late_pair_positive_twin_keeps_both_voices() {
    let mut host = Host::default();
    let imported = import(&mut host, &archive(&sounding_late_pair(3)));
    assert_eq!(assert_music(&imported, TWO_VOICES), (26, 26));
}

#[test]
fn sounding_late_pair_names_the_bad_meter() {
    assert_pair_refusal(
        &with_meters(&sounding_late_pair(3), ["4/4", "4/3"]),
        [0, 2, 0],
        ("gpMeter", "invalid time signature 4/3"),
    );
}

#[test]
fn sounding_late_pair_names_the_bad_key() {
    assert_pair_refusal(
        &with_keys(&sounding_late_pair(3), 0, 8),
        [0, 2, 0],
        (
            "gpKey",
            "a key signature holds at most seven sharps or flats, got 8 fifths",
        ),
    );
}

#[test]
fn sounding_late_pair_names_the_unavailable_fret() {
    assert_pair_refusal(
        &sounding_late_pair(25),
        [2, 2, 1],
        (
            "gpStop",
            "A paired GP note exceeds the checked 24-fret neck.",
        ),
    );
}
