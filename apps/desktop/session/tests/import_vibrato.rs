#![cfg(target_os = "linux")]

use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};
use std::thread;
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::Host;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

#[path = "support/gp6_containers.rs"]
mod gp6_containers;
use gp6_containers::{SECTOR, compressed, filesystem};

const FIXTURES: [(&str, &[u8]); 6] = [
    (
        "mixed-reused.gp",
        include_bytes!("../../../../tests/fixtures/import/vibrato/mixed-reused.gp"),
    ),
    (
        "mixed-reversed.gp",
        include_bytes!("../../../../tests/fixtures/import/vibrato/mixed-reversed.gp"),
    ),
    (
        "mixed-reused-bcfs.gpx",
        include_bytes!("../../../../tests/fixtures/import/vibrato/mixed-reused-bcfs.gpx"),
    ),
    (
        "mixed-reversed-bcfs.gpx",
        include_bytes!("../../../../tests/fixtures/import/vibrato/mixed-reversed-bcfs.gpx"),
    ),
    (
        "mixed-reused-bcfz.gpx",
        include_bytes!("../../../../tests/fixtures/import/vibrato/mixed-reused-bcfz.gpx"),
    ),
    (
        "mixed-reversed-bcfz.gpx",
        include_bytes!("../../../../tests/fixtures/import/vibrato/mixed-reversed-bcfz.gpx"),
    ),
];

fn answer(host: &mut Host, request: &Value) -> Value {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn call(host: &mut Host, request: Value) -> Value {
    let reply = answer(host, &request);
    assert!(reply.get("ok").is_some(), "{request}: {reply}");
    reply["ok"].clone()
}

fn operation(id: u32) -> String {
    format!("{id:032x}")
}

fn page_query() -> Value {
    json!({"first":1,"count":2,"step":{"base":"quarter","dots":0},"voice":1})
}

fn scratch(host: &mut Host) -> Value {
    call(
        host,
        json!({"call":"open","score":"guitar","documentOperation":operation(1),"page":page_query()}),
    )
}

fn upload(
    host: &mut Host,
    from: &Value,
    name: &str,
    data: &[u8],
    generation: u32,
) -> (Value, Value) {
    let token = call(host, json!({
        "call":"importStart","session":from["score"]["session"],"revision":from["score"]["revision"],
        "name":name,"size":data.len(),"generation":generation.to_string(),
    }))["token"].clone();
    call(
        host,
        json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(data)}),
    );
    call(host, json!({"call":"importFinish","token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let status = call(host, json!({"call":"importStatus","token":token}));
        match status["state"].as_str() {
            Some("review") => return (token, status["report"].clone()),
            Some("parsing") if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            _ => panic!("{name}: expected an import review, got {status}"),
        }
    }
}

fn approval(token: &Value, id: u32) -> Value {
    json!({"call":"importAccept","token":token,"operation":operation(id)})
}

#[test]
fn written_occurrences_open_in_gp7_and_both_gpx_envelopes() {
    for (name, input) in FIXTURES {
        let mut host = Host::default();
        let original = scratch(&mut host);
        let before = scratch_edit(&mut host, &original);
        let (token, report) = upload(&mut host, &before, name, input, 1);
        let gp7 = name.ends_with(".gp");
        let (format, version) = if gp7 {
            ("gp7", "7.2")
        } else {
            ("gp6", "6.1.4")
        };
        assert_eq!(
            report["source"],
            json!({"displayName":name,"contentId":format!("sha256:{:x}", Sha256::digest(input)),
                "format":format,"version":version})
        );
        assert_eq!(read(&mut host, &before), before);

        assert_eq!(report["editable"], true, "{name}: {report}");
        assert_preview_disclosure(&report);
        assert!(
            diagnostic(
                &report,
                if gp7 {
                    "gpPalmMutePreview"
                } else {
                    "gpDeadPreview"
                }
            )
            .is_some()
        );
        let reply = call(&mut host, approval(&token, 2));
        let imported = &reply["page"];
        assert_ne!(imported["score"]["session"], before["score"]["session"]);
        assert_eq!(imported["score"]["session"], reply["receipt"]["session"]);
        assert_eq!(imported["canUndo"], false);
        assert_eq!(imported["canRedo"], false);
        assert_music(imported, gp7, VibratoKinds::Both);
        assert_eq!(call(&mut host, approval(&token, 2)), reply);
        assert_eq!(read(&mut host, &before), before);
    }
}

fn diagnostic<'a>(report: &'a Value, code: &str) -> Option<&'a Value> {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["code"] == code)
}

fn assert_preview_disclosure(report: &Value) {
    assert_eq!(report["fatal"], 0, "{report}");
    assert!(diagnostic(report, "gpVibrato").is_none(), "{report}");
    let disclosure = diagnostic(report, "gpVibratoPreview").expect("vibrato preview disclosure");
    assert_ne!(disclosure["reviewOnlyCause"], true);
    let text = disclosure["message"].as_str().unwrap().to_lowercase();
    assert!(
        text.contains("modulates preview pitch on sounding tones"),
        "{disclosure}"
    );
    assert_eq!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["code"] == "gpVibratoPreview")
            .count(),
        1,
    );
}

#[derive(Clone, Copy)]
enum VibratoKinds {
    Neither,
    Notes,
    Events,
    Both,
}

fn assert_music(page: &Value, gp7: bool, marks: VibratoKinds) {
    let parts = page["score"]["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 1);
    let staves = parts[0]["staves"].as_array().unwrap();
    assert_eq!(staves.len(), 1);
    let bars = staves[0]["bars"].as_array().unwrap();
    assert_eq!(bars.len(), 2);
    let dynamics = if gp7 {
        [["f", "p", "f", "mf"], ["mf", "p", "f", "p"]]
    } else {
        [["f"; 4]; 2]
    };
    let slight = matches!(marks, VibratoKinds::Notes | VibratoKinds::Both).then_some("slight");
    let wide = matches!(marks, VibratoKinds::Notes | VibratoKinds::Both).then_some("wide");
    let bar_slight = matches!(marks, VibratoKinds::Events | VibratoKinds::Both).then_some("slight");
    let bar_wide = matches!(marks, VibratoKinds::Events | VibratoKinds::Both).then_some("wide");
    let low = json!([
        6,
        0,
        40,
        null,
        gp7.then_some(true),
        (!gp7).then_some("dead")
    ]);
    let high = json!([1, 0, 64, slight, null, null]);
    let notes = [
        [
            json!([high, low]),
            json!([]),
            json!([high, low]),
            json!([[1, 0, 64, null, null, null], [2, 1, 60, wide, null, null]]),
        ],
        [
            json!([high]),
            json!([]),
            json!([[5, 2, 47, null, null, null]]),
            json!([]),
        ],
    ];
    let mut event_ids = BTreeSet::new();
    let mut note_ids = BTreeSet::new();
    for (bar_index, bar) in bars.iter().enumerate() {
        let voices = bar["voices"].as_array().unwrap();
        assert_eq!(voices.len(), 1);
        assert_eq!(voices[0]["voice"], 1);
        assert_eq!(voices[0]["hasGap"], false);
        let cells = voices[0]["cells"].as_array().unwrap();
        assert_eq!(cells.len(), 4);
        let expected_dynamics: Vec<_> = dynamics[bar_index]
            .iter()
            .enumerate()
            .map(|(index, level)| json!({"level":level,"onset":index.to_string(),"voice":null}))
            .collect();
        assert_eq!(bar["dynamics"], json!(expected_dynamics));
        for (index, cell) in cells.iter().enumerate() {
            let at = (bar_index + 1, index + 1);
            let expected = &notes[bar_index][index];
            assert_eq!(
                cell["kind"],
                if expected.as_array().unwrap().is_empty() {
                    "rest"
                } else {
                    "notes"
                },
                "{at:?}"
            );
            assert_eq!(cell["onset"], index.to_string(), "{at:?}");
            assert_eq!(
                cell["value"],
                json!({"base":"quarter","dots":0,"tuplet":null}),
                "{at:?}"
            );
            assert!(
                event_ids.insert(cell["event"].as_str().unwrap()),
                "reused event ID at {at:?}"
            );
            assert_eq!(
                cell["tremoloBarVibrato"],
                json!([[bar_wide, None, bar_wide, bar_slight], [None; 4]][bar_index][index]),
                "{at:?}"
            );
            let mut observed = vec![];
            for note in cell["notes"].as_array().into_iter().flatten() {
                assert!(
                    note_ids.insert(note["note"].as_str().unwrap()),
                    "reused note ID at {at:?}"
                );
                for absent in ["tieFrom", "tieTo", "tieEndpoint", "letRing", "percussion"] {
                    assert!(note[absent].is_null(), "{at:?}: {note}");
                }
                observed.push(json!([
                    note["stop"]["string"],
                    note["stop"]["fret"],
                    note["midi"],
                    note["vibrato"],
                    note["palmMute"],
                    note["articulation"]
                ]));
            }
            observed.sort_by_key(|note| note[0].as_u64().unwrap());
            assert_eq!(json!(observed), *expected, "written notes at {at:?}");
        }
    }
}

fn read(host: &mut Host, page: &Value) -> Value {
    call(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":page_query()}),
    )
}

fn submit(host: &mut Host, page: &Value, id: u32, action: Value) -> Value {
    let reply = call(
        host,
        json!({"call":"submit","page":page_query(),"intent":{
            "session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":operation(id),"action":action
        }}),
    );
    assert_eq!(reply["reply"]["result"], "done", "{reply}");
    reply["page"].clone()
}

fn scratch_edit(host: &mut Host, original: &Value) -> Value {
    let before = submit(
        host,
        original,
        20,
        json!({"do":"edit","edits":[{
            "do":"insertFret","at":{"staff":original["staff"],"voice":1,
                "measure":original["score"]["measures"][0]["measure"],"onset":"0"},
            "stop":{"string":1,"fret":5},"value":{"base":"quarter","dots":0}
        }]}),
    );
    assert_eq!(before["canUndo"], true);
    assert_eq!(before["canRedo"], false);
    before
}

const SCORE: &str = "Content/score.gpif";
const NOTE_SLIGHT: &str = "<Vibrato>Slight</Vibrato>";
const NOTE_WIDE: &str = "<Vibrato>Wide</Vibrato>";
const BAR_WIDE: &str = r#"<Property name="VibratoWTremBar"><Strength>Wide</Strength></Property>"#;
const BAR_SLIGHT: &str =
    r#"<Property name="VibratoWTremBar"><Strength>Slight</Strength></Property>"#;

fn source(bytes: &[u8]) -> String {
    let mut xml = String::new();
    zip::ZipArchive::new(Cursor::new(bytes))
        .unwrap()
        .by_name(SCORE)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn archive(xml: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in [("VERSION", "7.0"), (SCORE, xml)] {
        zip.start_file(name, options).unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn without_notes(xml: &str) -> String {
    xml.replace(NOTE_SLIGHT, "").replace(NOTE_WIDE, "")
}

fn without_events(xml: &str) -> String {
    xml.replace(&format!("<Properties>{BAR_SLIGHT}</Properties>"), "")
        .replace(&format!("<Properties>{BAR_WIDE}</Properties>"), "")
}

fn unmarked(xml: &str) -> String {
    without_events(&without_notes(xml))
}

#[derive(Clone, Copy)]
enum Envelope {
    Gp7,
    Bcfs,
    Bcfz,
}

impl Envelope {
    fn named(self, stem: &str) -> String {
        match self {
            Self::Gp7 => format!("{stem}.gp"),
            Self::Bcfs => format!("{stem}-bcfs.gpx"),
            Self::Bcfz => format!("{stem}-bcfz.gpx"),
        }
    }

    fn write(self, xml: &str) -> Vec<u8> {
        match self {
            Self::Gp7 => archive(xml),
            Self::Bcfs | Self::Bcfz => {
                let plain = filesystem(&[("score.gpif", xml.as_bytes())]);
                if matches!(self, Self::Bcfz) {
                    compressed(&plain, &[])
                } else {
                    plain
                }
            }
        }
    }

    fn original(self) -> String {
        if matches!(self, Self::Gp7) {
            return source(FIXTURES[0].1);
        }
        // The supplied BCFS exercise has the single-file layout used by
        // `filesystem` and its generator. Read the original XML before changing it.
        let input = FIXTURES[2].1;
        assert_eq!(&input[..4], b"BCFS");
        let read_word =
            |offset| u32::from_le_bytes(input[offset..offset + 4].try_into().unwrap()) as usize;
        let entry = 4 + 2 * SECTOR;
        let size = read_word(entry + 0x8c);
        let start = 4 + read_word(entry + 0x94) * SECTOR;
        assert!(size <= SECTOR);
        String::from_utf8(input[start..start + size].to_vec()).unwrap()
    }
}

const ENVELOPES: [Envelope; 3] = [Envelope::Gp7, Envelope::Bcfs, Envelope::Bcfz];

#[test]
fn either_written_kind_opens_without_the_other_and_program_25_still_qualifies() {
    for envelope in ENVELOPES {
        let gp7 = matches!(envelope, Envelope::Gp7);
        let mixed = envelope.original();
        assert!(mixed.contains("<Program>24</Program>"));
        let program_25 = mixed.replace("<Program>24</Program>", "<Program>25</Program>");
        for (stem, xml, marks) in [
            ("unmarked", unmarked(&mixed), VibratoKinds::Neither),
            ("note-only", without_events(&mixed), VibratoKinds::Notes),
            ("event-only", without_notes(&mixed), VibratoKinds::Events),
            ("acoustic-25", program_25, VibratoKinds::Both),
        ] {
            let name = envelope.named(stem);
            let mut host = Host::default();
            let before = scratch(&mut host);
            let (token, report) = upload(&mut host, &before, &name, &envelope.write(&xml), 1);
            assert_eq!(report["editable"], true, "{name}: {report}");
            if matches!(marks, VibratoKinds::Neither) {
                assert!(
                    diagnostic(&report, "gpVibratoPreview").is_none(),
                    "{report}"
                );
            } else {
                assert_preview_disclosure(&report);
            }
            let imported = call(&mut host, approval(&token, 2));
            assert_music(&imported["page"], gp7, marks);
        }
    }
}

fn insert_field(xml: &str, element: &str, id: u8, added: &str) -> String {
    let start = xml.find(&format!(r#"<{element} id="{id}">"#)).unwrap();
    let end = start + xml[start..].find(&format!("</{element}>")).unwrap();
    let mut result = xml.to_owned();
    result.insert_str(end, added);
    result
}

fn add_note_property(xml: &str, id: u8, property: &str) -> String {
    let (definition, body) = xml.split_once(&format!(r#"<Note id="{id}">"#)).unwrap();
    let end = definition.len()
        + format!(r#"<Note id="{id}">"#).len()
        + body.find("</Properties>").unwrap();
    let mut result = xml.to_owned();
    result.insert_str(end, property);
    result
}

fn event_mark(property: &str) -> String {
    format!("<Properties>{property}</Properties>")
}

fn assert_closed(host: &mut Host, before: &Value, token: &Value, report: &Value, name: &str) {
    assert_eq!(report["editable"], false, "{name}: {report}");
    assert!(
        diagnostic(report, "gpVibratoPreview").is_none(),
        "{name}: {report}"
    );
    let approve = approval(token, 2);
    for _ in 0..2 {
        assert_eq!(
            answer(host, &approve)["error"]["reason"],
            "importNotEditable",
            "{name}"
        );
        assert_eq!(read(host, before), *before, "{name}");
    }
    call(host, json!({"call":"importCancel","token":token}));
    assert_eq!(
        answer(host, &approve)["error"]["reason"],
        "staleImport",
        "{name}"
    );
    assert_eq!(read(host, before), *before, "{name}");
}

fn at_beat((measure, beat, voice): (u8, u8, u8)) -> Value {
    json!({"part":1,"staff":1,"voice":voice,"measure":measure,"element":beat})
}

fn assert_refusal(envelope: Envelope, stem: &str, xml: &str, code: &str, at: Value) -> Value {
    let name = envelope.named(stem);
    let mut host = Host::default();
    let original = scratch(&mut host);
    let before = scratch_edit(&mut host, &original);
    let (token, report) = upload(&mut host, &before, &name, &envelope.write(xml), 1);
    let first = &report["diagnostics"][0];
    assert_eq!(first["code"], code, "{name}: {report}");
    assert_eq!(first["location"], at, "{name}: {report}");
    assert!(
        first["reviewOnlyCause"] == true || first["severity"] == "fatal",
        "{name}: {report}"
    );
    assert_closed(&mut host, &before, &token, &report, &name);
    let undone = submit(&mut host, &before, 21, json!({"do":"undo"}));
    assert_eq!(
        undone["score"]["parts"], original["score"]["parts"],
        "{name}"
    );
    assert_eq!(undone["canUndo"], false, "{name}");
    assert_eq!(undone["canRedo"], true, "{name}");
    let redone = submit(&mut host, &undone, 22, json!({"do":"redo"}));
    assert_eq!(redone["score"]["parts"], before["score"]["parts"], "{name}");
    report
}

#[test]
fn ambiguous_and_non_sounding_owners_remain_closed_in_every_envelope() {
    for envelope in ENVELOPES {
        let mixed = envelope.original();
        let plain = unmarked(&mixed);
        let identical_note = mixed.replace(NOTE_SLIGHT, &format!("{NOTE_SLIGHT}{NOTE_SLIGHT}"));
        let identical_event = mixed.replace(BAR_WIDE, &format!("{BAR_WIDE}{BAR_WIDE}"));
        let conflicting_note = mixed.replace(NOTE_SLIGHT, &format!("{NOTE_SLIGHT}{NOTE_WIDE}"));
        let conflicting_event = mixed.replace(BAR_WIDE, &format!("{BAR_WIDE}{BAR_SLIGHT}"));
        let unknown = without_notes(&mixed).replace(&event_mark(BAR_WIDE), "");
        let unknown = insert_field(&unknown, "Note", 0, "<Vibrato>UnknownWidth</Vibrato>");
        let missing = insert_field(
            &plain,
            "Beat",
            0,
            &event_mark(r#"<Property name="VibratoWTremBar"/>"#),
        );
        let duplicate_stop = mixed.replace("<Notes>0 1</Notes>", "<Notes>0 1 2</Notes>");
        let conflicted_tone = mixed.replace("<Notes>0 1</Notes>", "<Notes>1</Notes>");
        let conflicted_tone = insert_field(&conflicted_tone, "Note", 1, NOTE_SLIGHT);
        let on_rest = insert_field(&plain, "Beat", 1, &event_mark(BAR_WIDE));
        // The last attack is a lone note. Making it Dead leaves the event
        // without any sounding tone that could own a tremolo-bar gesture.
        let all_dead = plain
            .replace("<Dynamic>P</Dynamic>", "<Dynamic>F</Dynamic>")
            .replace("<Dynamic>MF</Dynamic>", "<Dynamic>F</Dynamic>");
        let all_dead = add_note_property(
            &all_dead,
            4,
            r#"<Property name="Muted"><Enable/></Property>"#,
        );
        assert_ne!(all_dead, plain);
        assert_editable_twin(envelope, "all-dead-without-vibrato", &all_dead);
        let on_dead = insert_field(&all_dead, "Beat", 4, &event_mark(BAR_WIDE));
        for (stem, xml, code, location) in [
            ("identical-note", identical_note, "gpVibrato", (1, 1, 1)),
            ("identical-event", identical_event, "gpVibrato", (1, 1, 1)),
            ("conflicting-note", conflicting_note, "gpVibrato", (1, 1, 1)),
            (
                "conflicting-event",
                conflicting_event,
                "gpVibrato",
                (1, 1, 1),
            ),
            ("invalid-note-width", unknown, "gpVibrato", (1, 4, 1)),
            ("missing-event-width", missing, "gpProfile", (1, 0, 0)),
            (
                "two-notes-on-one-string",
                duplicate_stop,
                "gpStringConflict",
                (1, 1, 1),
            ),
            (
                "note-with-companion-mark",
                conflicted_tone,
                "gpVibrato",
                (1, 1, 1),
            ),
            ("rest-with-event-width", on_rest, "gpVibrato", (1, 2, 1)),
            ("all-dead-with-event-width", on_dead, "gpVibrato", (2, 3, 1)),
        ] {
            assert_ne!(xml, mixed, "{stem}");
            let report = assert_refusal(envelope, stem, &xml, code, at_beat(location));
            if stem == "invalid-note-width" {
                assert!(diagnostic(&report, "gpProfile").is_some(), "{report}");
            }
        }
    }
}

fn assert_editable_twin(envelope: Envelope, stem: &str, xml: &str) {
    let name = envelope.named(stem);
    let mut host = Host::default();
    let before = scratch(&mut host);
    let (token, report) = upload(&mut host, &before, &name, &envelope.write(xml), 1);
    assert_eq!(report["editable"], true, "{name}: {report}");
    assert!(
        diagnostic(&report, "gpVibrato").is_none(),
        "{name}: {report}"
    );
    let opened = call(&mut host, approval(&token, 2));
    assert_eq!(opened["page"]["canUndo"], false, "{name}");
}

#[test]
fn cut_time_and_split_written_eighth_rests_are_editable() {
    let envelope = Envelope::Gp7;
    let mixed = envelope.original();
    let uniform = mixed
        .replace("<Dynamic>P</Dynamic>", "<Dynamic>F</Dynamic>")
        .replace("<Dynamic>MF</Dynamic>", "<Dynamic>F</Dynamic>");
    let cut_time = uniform.replace("<Time>4/4</Time>", "<Time>2/2</Time>");
    // Split each occurrence of beat definition 1 into two explicit eighth rests.
    let eighths = uniform
        .replace("<Beats>0 1 0 3</Beats>", "<Beats>0 1 1 0 3</Beats>")
        .replace("<Beats>2 1 4 1</Beats>", "<Beats>2 1 1 4 1 1</Beats>")
        .replace(
            r#"<Beat id="1"><Rhythm ref="0" />"#,
            r#"<Beat id="1"><Rhythm ref="1" />"#,
        )
        .replace(
            "</Rhythms>",
            r#"<Rhythm id="1"><NoteValue>Eighth</NoteValue></Rhythm></Rhythms>"#,
        );
    for (stem, marked, beats, unit, expected_counts) in [
        ("cut-time", cut_time, 2, 2, [4, 4]),
        ("eighth-rests", eighths, 4, 4, [5, 6]),
    ] {
        assert_editable_twin(envelope, stem, &unmarked(&marked));
        let mut host = Host::default();
        let before = scratch(&mut host);
        let name = envelope.named(stem);
        let (token, report) = upload(&mut host, &before, &name, &envelope.write(&marked), 1);
        assert_eq!(report["editable"], true, "{name}: {report}");
        assert_preview_disclosure(&report);
        let reply = call(&mut host, approval(&token, 2));
        let page = &reply["page"];
        assert_eq!(
            page["score"]["measures"][0]["meter"],
            json!({ "beats":beats, "unit":unit })
        );
        let bars = page["score"]["parts"][0]["staves"][0]["bars"]
            .as_array()
            .unwrap();
        assert_eq!(
            bars.iter()
                .map(|bar| bar["voices"][0]["cells"].as_array().unwrap().len())
                .collect::<Vec<_>>(),
            expected_counts
        );
        if stem == "eighth-rests" {
            let cells = bars[0]["voices"][0]["cells"].as_array().unwrap();
            for (index, onset) in [(1, "1"), (2, "3/2")] {
                assert_eq!(cells[index]["kind"], "rest");
                assert_eq!(cells[index]["onset"], onset);
                assert_eq!(
                    cells[index]["value"],
                    json!({ "base":"eighth", "dots":0, "tuplet":null })
                );
            }
        }
    }
}

#[test]
fn unsupported_formats_and_meters_keep_the_existing_review() {
    let envelope = Envelope::Gp7;
    let uniform = envelope
        .original()
        .replace("<Dynamic>P</Dynamic>", "<Dynamic>F</Dynamic>")
        .replace("<Dynamic>MF</Dynamic>", "<Dynamic>F</Dynamic>");
    let gp8 = uniform.replace("<GPVersion>7.2</GPVersion>", "<GPVersion>8.1.4</GPVersion>");
    let eight_eighths = uniform.replace("<Time>4/4</Time>", "<Time>8/8</Time>");
    for (stem, marked, format) in [("gp8", gp8, "gp8"), ("eight-eighths", eight_eighths, "gp7")] {
        assert_ne!(marked, uniform, "{stem}");
        assert_editable_twin(envelope, stem, &unmarked(&marked));
        let report = assert_refusal(envelope, stem, &marked, "gpVibrato", at_beat((1, 1, 1)));
        assert_eq!(report["source"]["format"], format);
    }

    for envelope in [Envelope::Bcfs, Envelope::Bcfz] {
        let xml = envelope
            .original()
            .replace("<GPVersion>6.1.4</GPVersion>", "");
        assert_editable_twin(envelope, "unversioned", &unmarked(&xml));
        let report = assert_refusal(
            envelope,
            "unversioned",
            &xml,
            "gpVibrato",
            at_beat((1, 1, 1)),
        );
        assert!(report["source"]["version"].is_null());
    }
}

#[test]
fn existing_guitar_setups_and_score_structures_keep_their_unmarked_decisions() {
    let single = source(include_bytes!(
        "../../../../tests/fixtures/import/s1-guitar-synthetic.gp"
    ))
    .replace("<GPIF>", "<GPIF><GPVersion>7.2</GPVersion>");
    let capo = single
        .replace(r#"CapoFret"><Fret>0"#, r#"CapoFret"><Fret>2"#)
        .replace("<Number>64</Number>", "<Number>66</Number>")
        .replace(
            "<Step>E</Step><Accidental />",
            "<Step>F</Step><Accidental>#</Accidental>",
        );
    let pickup = single
        .replace("<MasterTrack>", "<MasterTrack><Anacrusis/>")
        .replace("<Beats>0 1 2 3</Beats>", "<Beats>0 1 2</Beats>")
        .replace(r#"<Beat id="3"><Rhythm ref="0" /></Beat>"#, "");
    let tuning = single.replace("40 45 50 55 59 64", "39 45 50 55 59 64");
    let duo = source(include_bytes!(
        "../../../../tests/fixtures/import/tracks/duo.gp"
    ))
    .replace("8.1.4", "7.2");
    let paired = source(include_bytes!(
        "../../../../tests/fixtures/import/paired/gp7-with-rest.gp"
    ));
    for (stem, xml, clean_refusal, code, location) in [
        (
            "capo",
            capo,
            Some(("tuningDisplay", Value::Null)),
            "gpVibrato",
            (1, 1, 1),
        ),
        (
            "alternate-tuning",
            tuning,
            Some(("tuningDisplay", Value::Null)),
            "gpVibrato",
            (1, 1, 1),
        ),
        (
            "pickup",
            pickup,
            Some((
                "pickupDisplay",
                json!({"part":0,"staff":0,"measure":1,"element":0,"voice":0}),
            )),
            "gpVibrato",
            (1, 1, 1),
        ),
        ("second-part", duo, None, "gpVibrato", (1, 1, 1)),
        ("second-voice", paired, None, "gpVibrato", (1, 1, 1)),
    ] {
        assert_ne!(xml, single, "{stem}");
        if let Some((clean_code, ref clean_at)) = clean_refusal {
            assert_refusal(Envelope::Gp7, stem, &xml, clean_code, clean_at.clone());
        } else {
            assert_editable_twin(Envelope::Gp7, stem, &xml);
        }
        let marked = insert_field(&xml, "Note", 0, NOTE_SLIGHT);
        let review = assert_refusal(Envelope::Gp7, stem, &marked, code, at_beat(location));
        if let Some((clean_code, _)) = clean_refusal {
            assert!(
                diagnostic(&review, clean_code).is_some(),
                "{stem}: {review}"
            );
        }
    }
}

#[test]
fn written_vibrato_does_not_hide_an_additional_tempo() {
    let source = Envelope::Gp7.original();
    let changed = source.replace(
        "</Automations>",
        "<Automation><Type>Tempo</Type><Linear>false</Linear><Bar>1</Bar><Position>0</Position><Value>99 2</Value></Automation></Automations>",
    );
    assert_ne!(source, changed);
    for (name, xml) in [
        ("extra-tempo.gp", unmarked(&changed)),
        ("vibrato-and-extra-tempo.gp", changed),
    ] {
        let mut host = Host::default();
        let original = scratch(&mut host);
        let before = scratch_edit(&mut host, &original);
        let (token, report) = upload(&mut host, &before, name, &archive(&xml), 1);
        let tempo = diagnostic(&report, "gpTempo").expect("preserved tempo refusal");
        assert_eq!(
            tempo["location"],
            json!({"part":0,"staff":0,"voice":0,"measure":2,"element":0}),
            "{report}"
        );
        if name.starts_with("vibrato") {
            let vibrato = diagnostic(&report, "gpVibrato").expect("preserved vibrato refusal");
            assert_eq!(vibrato["location"], at_beat((1, 1, 1)), "{report}");
        }
        assert_closed(&mut host, &before, &token, &report, name);
    }
}

#[path = "support/vibrato_rhythms.rs"]
mod vibrato_rhythms;
