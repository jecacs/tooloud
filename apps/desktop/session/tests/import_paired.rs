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
use paired::{EXERCISE, archive, regular_source, source};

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

fn compare_preview(host: &mut Host, page: &Json) {
    for rate in [44_100, 48_000] {
        let mut expected = Vec::new();
        // Units are quarters of a quarter note. One quarter lasts half a second.
        let frame = |position| (position * u64::from(rate) + 4) / 8;
        for start in [0, 16] {
            for index in 0..8 {
                let midi = if index % 2 == 0 { 67 } else { 66 };
                expected.push((
                    midi,
                    frame(start + 2 * index),
                    frame(start + 2 * (index + 1)),
                    80,
                ));
            }
            for (begin, end) in [(0, 3), (3, 4), (4, 8), (8, 12), (12, 16)] {
                expected.push((62, frame(start + begin), frame(start + end), 80));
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

fn assert_exercise(page: &Json) {
    let mut events = HashSet::new();
    let mut notes = HashSet::new();
    for index in 0..2 {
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
        for (voice, (lane, times)) in lanes
            .iter()
            .zip([
                [
                    (0, "0"),
                    (2, "1/2"),
                    (4, "1"),
                    (6, "3/2"),
                    (8, "2"),
                    (10, "5/2"),
                    (12, "3"),
                    (14, "7/2"),
                ]
                .as_slice(),
                [(0, "0"), (3, "3/4"), (4, "1"), (8, "2"), (12, "3")].as_slice(),
            ])
            .enumerate()
        {
            let cells = lane["cells"].as_array().unwrap();
            assert_eq!(cells.len(), times.len());
            for (ordinal, (cell, &(time, onset))) in cells.iter().zip(times).enumerate() {
                let tone = &cell["notes"][0];
                assert_eq!(cell["notes"].as_array().unwrap().len(), 1);
                assert_eq!(cell["onset"], onset);
                let (string, fret, midi, name, alter, base, dots) = match (voice, ordinal) {
                    (0, i) if i % 2 == 0 => (1, 3, 67, "G", 0, "eighth", 0),
                    (0, _) => (1, 2, 66, "F", 1, "eighth", 0),
                    (_, 0) => (2, 3, 62, "D", 0, "eighth", 1),
                    (_, 1) => (2, 3, 62, "D", 0, "sixteenth", 0),
                    _ => (2, 3, 62, "D", 0, "quarter", 0),
                };
                assert_eq!(
                    cell["value"],
                    json!({"base":base,"dots":dots,"tuplet":null})
                );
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
                assert!(events.insert(cell["event"].as_str().unwrap()));
                assert!(notes.insert(tone["note"].as_str().unwrap()));
                expected_marks.push((time, voice + 1, onset));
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
    assert_eq!((events.len(), notes.len()), (26, 26));
}

fn edit_second_voice(host: &mut Host, initial: &Json) -> Json {
    let note = &bar(initial, 0)["voices"][1]["cells"][1]["notes"][0]["note"];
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
    let mut expected = bar(&edited, 0).clone();
    let changed = &mut expected["voices"][1]["cells"][1]["notes"][0];
    assert_eq!(changed["note"], *note);
    assert_eq!(changed["midi"], 63);
    assert_eq!(changed["stop"], json!({"string":2,"fret":4}));
    *changed = bar(initial, 0)["voices"][1]["cells"][1]["notes"][0].clone();
    assert_eq!(written_bar(expected), written_bar(bar(initial, 0).clone()));
    assert_eq!(bar(&edited, 1), bar(initial, 1));
    edited
}

#[test]
fn guarded_import_edit_receipt_and_fresh_reopen_keep_both_original_voices() {
    let library = Library::new();
    let mut host = library.host();
    let original = open(&mut host);
    let (token, report) = upload(&mut host, &original, EXERCISE, "1");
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
    let initial = read(&mut host, &accepted["page"], 2);
    assert_exercise(&initial);
    compare_preview(&mut host, &initial);
    let edited = edit_second_voice(&mut host, &initial);
    let replay = call(&mut host, approval);
    assert_eq!(replay["receipt"], accepted["receipt"]);
    assert_eq!(bar(&replay["page"], 0), bar(&edited, 0));

    let undone = submit(&mut host, &edited, 2, 4, json!({"do":"undo"}))["page"].clone();
    assert_eq!(bar(&undone, 0), bar(&initial, 0));
    let redone = submit(&mut host, &undone, 2, 5, json!({"do":"redo"}))["page"].clone();
    assert_eq!(bar(&redone, 0), bar(&edited, 0));
    let saved = project(
        &mut host,
        &redone,
        json!({"action":"save","operation":operation(6)}),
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
    for measure in 0..2 {
        assert_eq!(
            bar(&restored, measure)["dynamics"],
            bar(&redone, measure)["dynamics"]
        );
        for voice in 0..2 {
            let music = |page: &Json| {
                bar(page, measure)["voices"][voice]["cells"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|cell| {
                        json!([
                            cell["onset"],
                            cell["value"],
                            cell["notes"][0]["written"],
                            cell["notes"][0]["stop"],
                            cell["notes"][0]["midi"]
                        ])
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(music(&restored), music(&redone));
        }
    }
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
        assert_exercise(&imported);
        compare_preview(&mut host, &imported);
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
        (with_keys(&source, -8, -8), "gpVoice"),
        (with_keys(&source, 8, 8), "gpVoice"),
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
fn guarded_acoustic_layout_controls_keep_stock_refusals() {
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
            (
                "rest in slot 2",
                source.replacen(
                    "<Notes>2</Notes><Dynamic>MF</Dynamic>",
                    "<Dynamic>MF</Dynamic>",
                    1,
                ),
            ),
        ])
    {
        let mut host = library.host();
        let original = open(&mut host);
        let (token, report) = upload(&mut host, &original, &archive(&xml), "1");
        assert_eq!(report["editable"], false, "{name}: {report}");
        assert_eq!(
            report["diagnostics"][0]["code"], "gpVoice",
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
    let library = Library::new();
    let mut host = library.host();
    let original = open(&mut host);
    let insert = |onset, fret| {
        json!({"do":"edit","edits":[{
            "do":"insertFret",
            "at":{"staff":original["staff"],"measure":original["score"]["measures"][0]["measure"],
                  "voice":1,"onset":onset},
            "value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":fret}
        }]})
    };
    let first = submit(&mut host, &original, 1, 2, insert("0", 2))["page"].clone();
    let second = submit(&mut host, &first, 1, 3, insert("1", 3))["page"].clone();
    let changed = submit(&mut host, &second, 1, 4, json!({"do":"undo"}))["page"].clone();
    let changed = read(&mut host, &changed, 1);
    assert_eq!(changed["canUndo"], true);
    assert_eq!(changed["canRedo"], true);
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
    let superseded = finish_upload(&mut host, &changed, EXERCISE, "1");
    let (current, report) = upload(&mut host, &changed, EXERCISE, "2");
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

    let (stale, _) = upload(&mut host, &changed, EXERCISE, "3");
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
fn paired_out_of_profile_syntax_preserves_the_stock_first_refusal() {
    let source = source();
    let late_clef = source.replace(
        "<Bar id=\"1\"><Clef>G2</Clef>",
        "<Bar id=\"1\"><Clef>F4</Clef>",
    );
    for (name, xml) in [
        (
            "sforzando",
            source.replacen("<Dynamic>MF</Dynamic>", "<Dynamic>SFZ</Dynamic>", 1),
        ),
        (
            "bass clef",
            source.replacen("<Clef>G2</Clef>", "<Clef>F4</Clef>", 1),
        ),
        (
            "256th",
            source.replacen(
                "<NoteValue>Eighth</NoteValue>",
                "<NoteValue>256th</NoteValue>",
                1,
            ),
        ),
        (
            "later sforzando",
            later_beat(
                &source,
                "<Beat id=\"5\"><Rhythm ref=\"1\"/><Notes>2</Notes><Dynamic>SFZ</Dynamic></Beat>",
                "",
            ),
        ),
        ("later bass clef", late_clef),
        (
            "later 256th",
            later_beat(
                &source,
                "<Beat id=\"5\"><Rhythm ref=\"4\"/><Notes>2</Notes><Dynamic>MF</Dynamic></Beat>",
                "<Rhythm id=\"4\"><NoteValue>256th</NoteValue></Rhythm>",
            ),
        ),
    ] {
        let mut host = Host::default();
        let original = open(&mut host);
        let (_, report) = upload(&mut host, &original, &archive(&xml), "1");
        assert_eq!(report["fatal"], 1, "{name}");
        let issue = &report["diagnostics"][0];
        assert_eq!(issue["code"], "gpVoice", "{name}");
        assert_eq!(issue["location"]["measure"], 1, "{name}");
        assert_eq!(issue["location"]["voice"], 0, "{name}");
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

fn assert_stock_pair_refusal(xml: &str) {
    let mut host = Host::default();
    let original = open(&mut host);
    let (token, report) = upload(&mut host, &original, &archive(xml), "1");
    assert_eq!(report["fatal"], 1, "{report}");
    assert_eq!(report["diagnostics"][0]["code"], "gpVoice", "{report}");
    assert_eq!(
        report["diagnostics"][0]["location"],
        json!({
            "part":1,"staff":1,"voice":0,"measure":1,"element":0,
        })
    );
    assert_eq!(
        report["diagnostics"][0]["message"],
        "A GP staff bar has an additional voice. Editing requires one voice per staff bar."
    );
    assert_eq!(
        answer(&mut host, &accept(&token, 2))["error"]["reason"],
        "importNotEditable"
    );
    assert_eq!(read(&mut host, &original, 1), original);
}

#[test]
fn recognized_long_and_short_values_keep_the_stock_extra_voice_refusal() {
    let source = source();
    for value in ["Long", "DoubleWhole", "256th"] {
        let early = source.replacen(
            "<NoteValue>Eighth</NoteValue>",
            &format!("<NoteValue>{value}</NoteValue>"),
            1,
        );
        assert_stock_pair_refusal(&early);
        let late = later_beat(
            &source,
            "<Beat id=\"5\"><Rhythm ref=\"4\"/><Notes>2</Notes><Dynamic>MF</Dynamic></Beat>",
            &format!("<Rhythm id=\"4\"><NoteValue>{value}</NoteValue></Rhythm>"),
        );
        assert_stock_pair_refusal(&late);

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
fn alternative_tempo_units_keep_the_stock_refusal_only_for_well_formed_pairs() {
    let source = source();
    for value in ["120 1", "120 3", "120 4", "120 5", "9999 3"] {
        let changed = source.replacen(
            "<Value>120 2</Value>",
            &format!("<Value>{value}</Value>"),
            1,
        );
        assert_stock_pair_refusal(&changed);
        let mut host = Host::default();
        let original = open(&mut host);
        let (_, one_voice) = upload(&mut host, &original, &archive(&single_lane(&changed)), "1");
        assert_eq!(one_voice["diagnostics"][0]["code"], "gpTempo", "{value}");
    }
    let later_tempo = source.replace(
        "</Automation></Automations>",
        "</Automation><Automation><Type>Tempo</Type><Bar>1</Bar><Position>0</Position><Value>120 3</Value></Automation></Automations>",
    );
    assert_stock_pair_refusal(&later_tempo);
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

    for points in [
        &[(0, "0", "120 3")][..],
        &[(0, "0", "120 3"), (1, "0", "120 2")][..],
        &[(0, "0", "120 2"), (1, "0", "120 3")][..],
    ] {
        assert_stock_pair_refusal(&with_tempos(&source, points));
    }
}
