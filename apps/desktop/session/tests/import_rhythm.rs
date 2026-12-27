#![cfg(target_os = "linux")]

use std::io::{Cursor, Read, Write};
use std::thread;
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::{
    Host,
    import::{Candidate, Prepared, SourceFormat, parse_xml_or_mxl},
};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

// The repository's synthetic open-E guitar exercises provide the setup and stops.
const XML: &str = include_str!("../../../../tests/fixtures/import/guitar.musicxml");
const GP: &[u8] = include_bytes!("../../../../tests/fixtures/import/s1-guitar-synthetic.gp");
const GPX: &str = include_str!("../../../../tests/fixtures/import/legacy/open-e.gpif");
const GPIF: &str = "Content/score.gpif";
const MODIFIER: &str = "<time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>";
const SHORT: &str = "<Rhythm id=\"0\"><NoteValue>Eighth</NoteValue><PrimaryTuplet num=\"3\" den=\"2\"/><AugmentationDot count=\"1\"/></Rhythm>";

fn xml_with_bar(types: &str, divisions: u32) -> String {
    let (setup, body) = XML.split_once("      <note>").unwrap();
    let (_, end) = body.split_once("    </measure>").unwrap();
    let setup = setup.replace(
        "<divisions>1</divisions>",
        &format!("<divisions>{divisions}</divisions>"),
    );
    format!("{setup}{types}</measure>{end}")
}

fn note(duration: u32, kind: &str) -> String {
    format!(
        "<note><pitch><step>E</step><octave>5</octave></pitch><duration>{duration}</duration>{kind}<notations><technical><string>1</string><fret>0</fret></technical></notations></note>"
    )
}

fn rest(duration: u32, kind: &str) -> String {
    format!("<note><rest/><duration>{duration}</duration>{kind}</note>")
}

fn triplet_bar(normal_unit: &str) -> String {
    let modifier = MODIFIER.replace(
        "</time-modification>",
        &format!("{normal_unit}</time-modification>"),
    );
    let written = format!("<type size=\"cue\">eighth</type><dot placement=\"above\"/>{modifier}");
    xml_with_bar(
        &format!(
            "{}{}",
            note(1, &written).repeat(2),
            rest(6, "<type>half</type><dot/>")
        ),
        2,
    )
}

fn reconstruct(name: &str, bytes: &[u8]) -> Prepared {
    let envelope = serde_json::to_value(parse_xml_or_mxl(name, bytes)).unwrap();
    serde_json::from_value::<Candidate>(envelope)
        .unwrap()
        .prepare()
}

fn diagnosis(result: &Prepared, code: &str) -> bool {
    result
        .report
        .diagnostics
        .iter()
        .any(|issue| issue.code == code)
}

fn assert_editable(result: &Prepared) {
    assert!(result.report.editable, "{:?}", result.report);
    assert_eq!(result.report.fatal, 0);
}

#[test]
fn musicxml_and_mxl_preserve_matching_or_implicit_normal_units() {
    for normal_unit in ["", "<normal-type>eighth</normal-type><normal-dot/>"] {
        let xml = triplet_bar(normal_unit);
        let mxl = archive(&[
            (
                "META-INF/container.xml",
                b"<container><rootfiles><rootfile full-path='score.xml'/></rootfiles></container>",
            ),
            ("score.xml", xml.as_bytes()),
        ]);
        for (name, bytes, format) in [
            ("written.musicxml", xml.as_bytes(), SourceFormat::MusicXml),
            ("written.mxl", mxl.as_slice(), SourceFormat::Mxl),
        ] {
            let result = reconstruct(name, bytes);
            assert_eq!(result.report.source.format, format);
            let project = result.project.as_ref().unwrap();
            let events = project.score().unwrap().parts()[0].staves()[0].voices()[0].events();
            assert_eq!(events[0].position().offset().to_string(), "0");
            assert_eq!(events[1].position().offset().to_string(), "1/2");
            assert_eq!(events[2].position().offset().to_string(), "1");
            assert!(events[2].is_rest());
            let value = events[1].written_value();
            assert_eq!(value.base(), librecompose_project_core::NoteValue::Eighth);
            assert_eq!(value.dots(), 1);
            let ratio = value.tuplet().unwrap();
            assert_eq!((ratio.actual(), ratio.normal()), (3, 2));
            assert_editable(&result);
        }
    }
}

#[test]
fn musicxml_refuses_contradictory_normal_units_and_open_scalar_shapes() {
    let original = triplet_bar("<normal-type>eighth</normal-type><normal-dot/>");
    for (from, to, code) in [
        (
            "<normal-type>eighth",
            "<normal-type>quarter",
            "rhythmMismatch",
        ),
        ("<normal-dot/>", "", "rhythmMismatch"),
        (
            "<normal-dot/>",
            "<normal-dot/><normal-dot/>",
            "rhythmMismatch",
        ),
        ("<normal-type>eighth</normal-type>", "", "rhythmMismatch"),
        (
            "<normal-dot/>",
            "<normal-dot>extra</normal-dot>",
            "nonemptyMarker",
        ),
        (
            "<normal-dot/>",
            "<normal-dot extra='yes'/>",
            "unsupportedXmlAttribute",
        ),
        (
            "<normal-type>eighth",
            "<normal-type extra='yes'>eighth",
            "unsupportedXmlAttribute",
        ),
        (
            "<normal-type>eighth",
            "<normal-type>eighth<unknown/>",
            "invalidXmlField",
        ),
        (
            "<normal-type>eighth</normal-type>",
            "<normal-type>eighth</normal-type><normal-type>eighth</normal-type>",
            "duplicateXmlField",
        ),
        (
            "<actual-notes>3",
            "<actual-notes override='yes'>3",
            "unsupportedXmlAttribute",
        ),
        ("<actual-notes>3", "<actual-notes>three", "invalidXmlNumber"),
        (
            "<normal-notes>2",
            "<normal-notes>2<unknown/>",
            "invalidXmlField",
        ),
        (
            "<normal-notes>2</normal-notes>",
            "<normal-notes>2</normal-notes><normal-notes>2</normal-notes>",
            "duplicateXmlField",
        ),
        (
            "<time-modification>",
            "<time-modification active='false'>",
            "unsupportedXmlAttribute",
        ),
        (
            "<time-modification>",
            "<time-modification>extra",
            "mixedXmlContent",
        ),
        (
            "<time-modification>",
            "<time-modification><unknown/>",
            "unsupportedXmlElement",
        ),
        (
            "<type size=\"cue\">",
            "<type size=\"cue\" custom='duration'>",
            "unsupportedXmlAttribute",
        ),
        (
            "<dot placement=\"above\"/>",
            "<dot custom='count'/>",
            "unsupportedXmlAttribute",
        ),
        (
            "<duration>1",
            "<duration custom='ticks'>1",
            "unsupportedXmlAttribute",
        ),
    ] {
        let changed = original.replacen(from, to, 1);
        assert_ne!(changed, original, "{from}");
        let result = reconstruct("changed.musicxml", changed.as_bytes());
        assert!(!result.report.editable);
        assert!(
            diagnosis(&result, code),
            "{to}: expected {code}, got {:?}",
            result.report
        );
    }
}

fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for &(path, bytes) in entries {
        zip.start_file(path, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn gp_template() -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(GP)).unwrap();
    let mut source = String::new();
    zip.by_name(GPIF)
        .unwrap()
        .read_to_string(&mut source)
        .unwrap();
    source
}

fn gp_source(version: &str) -> String {
    gp_template()
        .replace("<GPIF>", &format!("<GPIF>{version}"))
        // Three quarter rests plus two dotted eighth triplets fill the bar.
        .replace("<Beats>0 1 2 3</Beats>", "<Beats>1 2 3 0 0</Beats>")
        .replace(
            "<Rhythm id=\"0\"><NoteValue>Quarter</NoteValue></Rhythm>",
            &format!("{SHORT}<Rhythm id=\"1\"><NoteValue>Quarter</NoteValue></Rhythm>"),
        )
        .replace("<Rhythm ref=\"0\" /></Beat>", "<Rhythm ref=\"1\" /></Beat>")
}

fn response(host: &mut Host, request: Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn call(host: &mut Host, request: Json) -> Json {
    let reply = response(host, request);
    assert!(reply.get("ok").is_some(), "{reply}");
    reply["ok"].clone()
}

fn upload(
    host: &mut Host,
    page: &Json,
    name: &str,
    bytes: &[u8],
    generation: &str,
) -> (Json, Json) {
    let token = call(host, json!({
        "call":"importStart", "session":page["score"]["session"], "revision":page["score"]["revision"],
        "name":name, "generation":generation, "size":bytes.len(),
    }))["token"].clone();
    call(
        host,
        json!({
            "call":"importChunk", "token":token, "offset":0, "data":STANDARD.encode(bytes),
        }),
    );
    call(host, json!({"call":"importFinish", "token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let reply = call(host, json!({"call":"importStatus", "token":token}));
        match reply["state"].as_str() {
            Some("review") => return (token, reply["report"].clone()),
            Some("parsing") if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10))
            }
            _ => panic!("The source did not reach review: {reply}"),
        }
    }
}

fn page_request() -> Json {
    json!({"first":1, "count":1, "step":{"base":"quarter","dots":0,"tuplet":null}, "voice":1})
}

fn open(host: &mut Host) -> Json {
    call(
        host,
        json!({
            "call":"open", "score":"guitar", "documentOperation":"00000000000000000000000000000001",
            "page":page_request(),
        }),
    )
}

fn codes(report: &Json) -> Vec<&str> {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["code"].as_str().unwrap())
        .collect()
}

fn accept_request(token: &Json) -> Json {
    json!({"call":"importAccept", "token":token, "operation":"00000000000000000000000000000002"})
}

#[test]
fn approved_gp_triplets_keep_original_stops_identity_and_history() {
    for (declaration, format, version) in [
        ("<GPVersion>7.5</GPVersion>", "gp7", json!("7.5")),
        ("<GPVersion>8.1.5</GPVersion>", "gp8", json!("8.1.5")),
        ("", "gpFamily", Json::Null),
    ] {
        let source = gp_source(declaration);
        let source = if format == "gp8" {
            source.replace("num=\"3\" den=\"2\"", "den=\"2\" num=\"3\"")
        } else {
            source
        };
        let bytes = archive(&[("VERSION", b"7.0"), (GPIF, source.as_bytes())]);
        let mut host = Host::default();
        let original = open(&mut host);
        let read_original =
            json!({"call":"read", "session":original["score"]["session"], "page":page_request()});
        let (cancelled, report) = upload(&mut host, &original, "dotted.gp", &bytes, "1");
        assert_eq!(report["source"]["format"], format);
        assert_eq!(report["source"]["version"], version);
        assert_eq!(
            report["source"]["contentId"],
            format!("sha256:{:x}", Sha256::digest(&bytes))
        );
        assert_eq!(report["editable"], true, "{format}: {:?}", codes(&report));
        assert_eq!(call(&mut host, read_original.clone()), original);
        call(&mut host, json!({"call":"importCancel", "token":cancelled}));
        assert!(
            response(&mut host, accept_request(&cancelled))
                .get("error")
                .is_some()
        );
        assert_eq!(call(&mut host, read_original.clone()), original);

        let (token, _) = upload(&mut host, &original, "dotted.gp", &bytes, "2");
        let accepted = call(&mut host, accept_request(&token));
        assert_eq!(call(&mut host, accept_request(&token)), accepted);
        let page = &accepted["page"];
        let session = &page["score"]["session"];
        assert_ne!(session, &original["score"]["session"]);
        assert_eq!(*session, accepted["receipt"]["session"]);
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["canRedo"], false);
        let cells = page
            .pointer("/score/parts/0/staves/0/bars/0/voices/0/cells")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(cells.len(), 5);
        for (index, onset) in ["0", "1", "2"].into_iter().enumerate() {
            assert_eq!(cells[index]["kind"], "rest");
            assert_eq!(cells[index]["onset"], onset);
        }
        for (cell, onset) in cells[3..].iter().zip(["3", "7/2"]) {
            assert_eq!(cell["onset"], onset);
            assert_eq!(
                cell["value"],
                json!({"base":"eighth","dots":1,"tuplet":{"actual":3,"normal":2}})
            );
            assert_eq!(cell["notes"][0]["stop"], json!({"string":1,"fret":0}));
        }
        assert_ne!(cells[3]["event"], cells[4]["event"]);
        assert_ne!(cells[3]["notes"][0]["note"], cells[4]["notes"][0]["note"]);
        assert_eq!(call(&mut host, read_original), original);
    }
}

#[test]
fn gpif_rhythm_definitions_and_references_require_closed_shapes() {
    let original = gp_source("<GPVersion>8.1.5</GPVersion>");
    for (from, to, expected) in [
        (
            "<Rhythm id=\"0\">",
            "<Rhythm id=\"0\" secondary='1'>",
            "gpRhythm",
        ),
        (
            "<Rhythm id=\"0\">",
            "<Rhythm id=\"0\">unexpected",
            "gpRhythm",
        ),
        (
            "<NoteValue>Eighth",
            "<NoteValue override='true'>Eighth",
            "gpRhythm",
        ),
        (
            "<NoteValue>Eighth",
            "<NoteValue>Eighth<Secondary/>",
            "gpRhythm",
        ),
        (
            "<PrimaryTuplet num=\"3\" den=\"2\"/>",
            "<PrimaryTuplet num='3' den='2' extra='1'/>",
            "gpRhythm",
        ),
        (
            "<PrimaryTuplet num=\"3\" den=\"2\"/>",
            "<PrimaryTuplet num='3' den='2'>extra</PrimaryTuplet>",
            "gpRhythm",
        ),
        (
            "<PrimaryTuplet num=\"3\" den=\"2\"/>",
            "<PrimaryTuplet num='3' den='2'><Secondary/></PrimaryTuplet>",
            "gpRhythm",
        ),
        (" num=\"3\"", "", "gpRhythm"),
        (" den=\"2\"", "", "gpRhythm"),
        ("num=\"3\"", "num='three'", "gpRhythm"),
        (
            "<AugmentationDot count=\"1\"/>",
            "<AugmentationDot count='1' extra='2'/>",
            "gpRhythm",
        ),
        (
            "<AugmentationDot count=\"1\"/>",
            "<AugmentationDot count='1'>2</AugmentationDot>",
            "gpRhythm",
        ),
        (
            "<AugmentationDot count=\"1\"/>",
            "<AugmentationDot count='1'><Secondary/></AugmentationDot>",
            "gpRhythm",
        ),
        ("count=\"1\"", "count='one'", "gpRhythm"),
        (
            "<Rhythm ref=\"0\" />",
            "<Rhythm ref='0' extra='1'/>",
            "gpRhythm",
        ),
        (
            "<Rhythm ref=\"0\" />",
            "<Rhythm ref='0'>1</Rhythm>",
            "gpRhythm",
        ),
        (
            "<Rhythm ref=\"0\" />",
            "<Rhythm ref='0'><Secondary/></Rhythm>",
            "gpRhythm",
        ),
        (
            "<AugmentationDot count=\"1\"/>",
            "<AugmentationDot count='1'/><AugmentationDot count='1'/>",
            "gpStructure",
        ),
        (
            "<Note id=\"0\">",
            "<Note id=\"0\"><Tie origin='true'/>",
            "gpTie",
        ),
        (
            "<Voices>0 -1 -1 -1</Voices>",
            "<Voices>0 0 -1 -1</Voices>",
            "gpVoice",
        ),
        (
            "</NoteValue><PrimaryTuplet",
            "</NoteValue><SecondaryTuplet/><PrimaryTuplet",
            "gpProfile",
        ),
    ] {
        let changed = original.replacen(from, to, 1);
        assert_ne!(changed, original, "{from}");
        let bytes = archive(&[("VERSION", b"7.0"), (GPIF, changed.as_bytes())]);
        let mut host = Host::default();
        let original = open(&mut host);
        let (token, report) = upload(&mut host, &original, "shape.gp", &bytes, "1");
        assert_eq!(report["editable"], false, "{to}: {report}");
        assert!(
            codes(&report).contains(&expected),
            "{to}: expected {expected}, got {report}"
        );
        assert_eq!(
            response(&mut host, accept_request(&token))["error"]["reason"],
            "importNotEditable"
        );
    }
}

// One checked GP6 BCFS file holding the complete repository-owned GPIF exercise.
fn gpx_container(source: &str) -> Vec<u8> {
    const SECTOR: usize = 4096;
    assert!(source.len() <= SECTOR);
    let mut bytes = vec![0; 4 + 5 * SECTOR];
    bytes[..4].copy_from_slice(b"BCFS");
    bytes[4..4 + SECTOR].fill(0xff);
    bytes[4] = 0xf0;
    for (sector, kind, name, size, block) in [
        (1, 1_u32, "/", 4, 3_u32),
        (2, 2, "score.gpif", source.len() as u32, 4),
    ] {
        let start = 4 + sector * SECTOR;
        let descriptor = &mut bytes[start..start + SECTOR];
        descriptor[..4].copy_from_slice(&kind.to_le_bytes());
        descriptor[4..4 + name.len()].copy_from_slice(name.as_bytes());
        descriptor[0x88..0x8c].copy_from_slice(&1_u32.to_le_bytes());
        descriptor[0x8c..0x90].copy_from_slice(&size.to_le_bytes());
        descriptor[0x94..0x98].copy_from_slice(&block.to_le_bytes());
    }
    bytes[4 + 3 * SECTOR..8 + 3 * SECTOR].copy_from_slice(&2_u32.to_le_bytes());
    bytes[4 + 4 * SECTOR..4 + 4 * SECTOR + source.len()].copy_from_slice(source.as_bytes());
    bytes
}

#[test]
fn legacy_gpx_keeps_its_checked_source_and_uses_the_common_rhythm_rule() {
    let source = GPX
        .replace("<Beats>0 1</Beats>", "<Beats>0 0 1</Beats>")
        .replace(
            "<Rhythm id=\"0\"><NoteValue>Quarter</NoteValue></Rhythm>",
            SHORT,
        );
    for (input, count, reason) in [
        (gpx_container(GPX), 2, None),
        (gpx_container(&source), 3, None),
        (
            gpx_container(&source.replace("<NoteValue>Eighth", "<NoteValue extra='1'>Eighth")),
            0,
            Some("gpRhythm"),
        ),
    ] {
        let mut host = Host::default();
        let original = open(&mut host);
        let (token, report) = upload(&mut host, &original, "open-e.gpx", &input, "1");
        assert_eq!(report["source"]["format"], "gp6");
        assert_eq!(
            report["source"]["contentId"],
            format!("sha256:{:x}", Sha256::digest(&input))
        );
        assert_eq!(report["editable"], reason.is_none(), "{report}");
        if let Some(reason) = reason {
            assert!(codes(&report).contains(&reason), "{report}");
            assert_eq!(
                response(&mut host, accept_request(&token))["error"]["reason"],
                "importNotEditable"
            );
        } else {
            let accepted = call(&mut host, accept_request(&token));
            let cells = accepted
                .pointer("/page/score/parts/0/staves/0/bars/0/voices/0/cells")
                .unwrap();
            assert_eq!(cells[0]["notes"][0]["stop"], json!({"string":1,"fret":0}));
            assert_eq!(cells[0]["notes"][1]["stop"], json!({"string":6,"fret":0}));
            assert_eq!(cells.as_array().unwrap().len(), count);
            if count == 3 {
                assert_eq!(cells[1]["onset"], "1/2");
                assert_eq!(
                    cells[1]["value"],
                    json!({"base":"eighth","dots":1,"tuplet":{"actual":3,"normal":2}})
                );
                assert_eq!(cells[2]["onset"], "1");
                assert_eq!(cells[2]["kind"], "rest");
            }
        }
    }
}

#[test]
fn shortest_editable_values_preserve_the_event_density_limit() {
    const TYPE: &str = "<type>128th</type>";
    let cases = [
        (xml_with_bar(&note(1, TYPE).repeat(128), 32), 128, None),
        (
            xml_with_bar(
                &format!(
                    "{}{}",
                    note(3, TYPE).repeat(126),
                    note(2, &format!("{TYPE}{MODIFIER}")).repeat(3)
                ),
                96,
            ),
            129,
            Some("displayDensity"),
        ),
        (
            xml_with_bar(
                &format!(
                    "{}{}{}",
                    note(7, &format!("{TYPE}<dot/><dot/>")).repeat(2),
                    rest(6, &format!("{TYPE}<dot/>")),
                    rest(4, TYPE).repeat(123)
                ),
                128,
            ),
            126,
            None,
        ),
        (
            xml_with_bar(
                &format!(
                    "{}{}{}",
                    note(7, &format!("{TYPE}<dot/><dot/>{MODIFIER}")).repeat(3),
                    rest(9, &format!("{TYPE}<dot/>")),
                    rest(6, TYPE).repeat(123)
                ),
                192,
            ),
            127,
            None,
        ),
    ];
    for (xml, count, reason) in cases {
        let result = reconstruct("short.musicxml", xml.as_bytes());
        let project = result.project.as_ref().unwrap();
        let events = project.score().unwrap().parts()[0].staves()[0].voices()[0].events();
        assert_eq!(events.len(), count);
        assert_eq!(
            result.report.editable,
            reason.is_none(),
            "{:?}",
            result.report
        );
        assert_eq!(result.report.fatal, 0);
        let loss: Vec<_> = result
            .report
            .diagnostics
            .iter()
            .filter(|issue| issue.review_only_cause)
            .map(|issue| issue.code.as_str())
            .collect();
        assert!(loss.iter().all(|code| Some(*code) == reason));
        if let Some(code) = reason {
            assert!(diagnosis(&result, code));
        }
    }
}

const PRINTED_DOT: &str = r##"<dot placement="below" color="#FF0000" default-x="7" default-y="0" relative-x="1" relative-y="2" font-family="Serif" font-size="12" font-style="normal" font-weight="bold"/>"##;

fn dotted_half(markers: &str, attack_ticks: u32, rest_ticks: u32, rest_type: &str) -> String {
    xml_with_bar(
        &format!(
            "{}{}",
            note(attack_ticks, &format!("<type>half</type>{markers}")),
            rest(rest_ticks, rest_type)
        ),
        2,
    )
}

#[test]
fn ordinary_musicxml_dot_layout_keeps_exact_notes_and_rests() {
    let source = dotted_half(PRINTED_DOT, 6, 2, "<type>quarter</type>");
    let mxl = archive(&[
        (
            "META-INF/container.xml",
            b"<container><rootfiles><rootfile full-path='score.xml'/></rootfiles></container>",
        ),
        ("score.xml", source.as_bytes()),
    ]);
    let double = dotted_half(&format!("<dot/>{PRINTED_DOT}"), 7, 1, "<type>eighth</type>");
    for (name, bytes, dots, rest_onset, rest_base) in [
        ("layout.musicxml", source.as_bytes(), 1, "3", "quarter"),
        ("layout.mxl", mxl.as_slice(), 1, "3", "quarter"),
        ("double-dot.musicxml", double.as_bytes(), 2, "7/2", "eighth"),
    ] {
        let mut host = Host::default();
        let original = open(&mut host);
        let (token, report) = upload(&mut host, &original, name, bytes, "1");
        assert_eq!(report["editable"], true, "{name}: {report}");
        let accepted = call(&mut host, accept_request(&token));
        let cells = accepted
            .pointer("/page/score/parts/0/staves/0/bars/0/voices/0/cells")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0]["kind"], "notes");
        assert_eq!(cells[0]["onset"], "0");
        assert_eq!(
            cells[0]["value"],
            json!({"base":"half","dots":dots,"tuplet":null})
        );
        let notes = cells[0]["notes"].as_array().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0]["stop"], json!({"string":1,"fret":0}));
        assert_eq!(cells[1]["kind"], "rest");
        assert_eq!(cells[1]["onset"], rest_onset);
        assert_eq!(
            cells[1]["value"],
            json!({"base":rest_base,"dots":0,"tuplet":null})
        );
        assert_ne!(
            accepted["page"]["score"]["session"],
            original["score"]["session"]
        );
        assert_eq!(accepted["page"]["canUndo"], false);
        assert_eq!(accepted["page"]["canRedo"], false);
    }
}

#[test]
fn malformed_ordinary_musicxml_dots_leave_the_source_and_history_intact() {
    let mut host = Host::default();
    let original = open(&mut host);
    let session = &original["score"]["session"];
    let measure = &original["score"]["measures"][0]["measure"];
    let submit = |host: &mut Host, previous: &Json, op: u8, action: Json| {
        let submitted = call(
            host,
            json!({
                "call":"submit", "page":page_request(), "intent":{
                    "session":session, "expected":previous["score"]["revision"],
                    "operation":format!("{op:032x}"), "action":action,
                },
            }),
        );
        assert_eq!(submitted["reply"]["result"], "done");
        submitted["page"].clone()
    };
    let insert = |onset, fret| {
        json!({"do":"edit","edits":[{
            "do":"insertFret",
            "at":{"staff":original["staff"],"measure":measure,"voice":1,"onset":onset},
            "value":{"base":"quarter","dots":0,"tuplet":null},
            "stop":{"string":1,"fret":fret},
        }]})
    };
    let first = submit(&mut host, &original, 3, insert("0", 2));
    let second = submit(&mut host, &first, 4, insert("1", 3));
    submit(&mut host, &second, 5, json!({"do":"undo"}));
    let read = json!({"call":"read", "session":session, "page":page_request()});
    let before = call(&mut host, read.clone());
    assert_eq!(before["canUndo"], true);
    assert_eq!(before["canRedo"], true);
    for (generation, marker, code) in [
        ("1", "<dot duration='7'/>", "unsupportedXmlAttribute"),
        ("2", "<dot>7</dot>", "nonemptyMarker"),
        ("3", "<dot><duration>7</duration></dot>", "nonemptyMarker"),
    ] {
        let changed = dotted_half(marker, 6, 2, "<type>quarter</type>");
        let (token, report) = upload(
            &mut host,
            &before,
            "bad-dot.musicxml",
            changed.as_bytes(),
            generation,
        );
        assert_eq!(report["editable"], false, "{report}");
        assert_eq!(report["fatal"], 1, "{report}");
        assert_eq!(codes(&report), [code]);
        assert_eq!(
            response(&mut host, accept_request(&token))["error"]["reason"],
            "importNotEditable"
        );
        assert_eq!(call(&mut host, read.clone()), before);
        call(&mut host, json!({"call":"importCancel", "token":token}));
    }
}

fn shortest_xml(triplet: bool) -> String {
    const TYPE: &str = "<type>128th</type>";
    let modifier = if triplet { MODIFIER } else { "" };
    let written = format!("{TYPE}<dot/><dot/>{modifier}");
    let ticks = if triplet { 14 } else { 21 };
    let mut bar = format!(
        "{}{}{}",
        note(ticks, &written),
        rest(ticks, &written),
        note(ticks, &written)
    );
    if triplet {
        bar.push_str(&rest(18, &format!("{TYPE}<dot/>")));
    } else {
        bar.push_str(&rest(ticks, &written));
    }
    bar.push_str(&rest(12, TYPE));
    if triplet {
        bar.push_str(&rest(24, "<type>64th</type>"));
    }
    bar.push_str(&rest(288, "<type>eighth</type><dot/>"));
    bar.push_str(&rest(384, "<type>quarter</type>").repeat(3));
    xml_with_bar(&bar, 384)
}

fn shortest_gp8(triplet: bool) -> Vec<u8> {
    let source = gp_template();
    let (header, after) = source.split_once("\n  <Beats>").unwrap();
    let (_, after) = after.split_once("</Beats>").unwrap();
    let (notes, _) = after.split_once("<Rhythms>").unwrap();
    let (sequence, modifier, extra) = if triplet {
        (
            "0 1 0 5 4 6 2 3 3 3",
            r#"<PrimaryTuplet num="3" den="2"/>"#,
            &[(5, "128th", 1), (6, "64th", 0)][..],
        )
    } else {
        ("0 1 0 1 4 2 3 3 3", "", &[][..])
    };
    let header = header
        .replace("<GPIF>", "<GPIF><GPVersion>8.1.5</GPVersion>")
        .replace(
            "<Beats>0 1 2 3</Beats>",
            &format!("<Beats>{sequence}</Beats>"),
        );
    let mut beats = String::new();
    let mut rhythms = format!(
        r#"<Rhythm id="0"><NoteValue>128th</NoteValue><AugmentationDot count="2"/>{modifier}</Rhythm>"#
    );
    for (id, name, dots) in [(2, "Eighth", 1), (3, "Quarter", 0), (4, "128th", 0)]
        .iter()
        .chain(extra)
    {
        let dots = if *dots == 0 {
            String::new()
        } else {
            format!(r#"<AugmentationDot count="{dots}"/>"#)
        };
        rhythms.push_str(&format!(
            r#"<Rhythm id="{id}"><NoteValue>{name}</NoteValue>{dots}</Rhythm>"#
        ));
        beats.push_str(&format!(r#"<Beat id="{id}"><Rhythm ref="{id}"/></Beat>"#));
    }
    let gpif = format!(
        r#"{header}<Beats><Beat id="0"><Rhythm ref="0"/><Notes>0</Notes></Beat><Beat id="1"><Rhythm ref="0"/></Beat>{beats}</Beats>{notes}<Rhythms>{rhythms}</Rhythms></GPIF>"#
    );
    archive(&[("VERSION", b"7.0"), (GPIF, gpif.as_bytes())])
}

#[test]
fn opens_both_double_dotted_128ths_and_preserves_written_rests() {
    for triplet in [false, true] {
        let xml = shortest_xml(triplet);
        let gp8 = shortest_gp8(triplet);
        let (onsets, ratio, attacks) = if triplet {
            (
                &[
                    "0", "7/192", "7/96", "7/64", "5/32", "3/16", "1/4", "1", "2", "3",
                ][..],
                json!({"actual":3,"normal":2}),
                3,
            )
        } else {
            (
                &["0", "7/128", "7/64", "21/128", "7/32", "1/4", "1", "2", "3"][..],
                Json::Null,
                4,
            )
        };
        for (name, bytes) in [
            ("short.musicxml", xml.as_bytes()),
            ("short.gp8", gp8.as_slice()),
        ] {
            let mut host = Host::default();
            let original = open(&mut host);
            let (token, report) = upload(&mut host, &original, name, bytes, "1");
            assert_eq!(report["fatal"], 0, "{name}, triplet={triplet}: {report}");
            assert_eq!(
                report["editable"],
                true,
                "{name}, triplet={triplet}: {:?}",
                codes(&report)
            );
            let accepted = call(&mut host, accept_request(&token));
            assert_eq!(call(&mut host, accept_request(&token)), accepted);
            let page = &accepted["page"];
            let cells = page
                .pointer("/score/parts/0/staves/0/bars/0/voices/0/cells")
                .unwrap()
                .as_array()
                .unwrap();
            assert_eq!(
                cells
                    .iter()
                    .map(|cell| cell["onset"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                onsets
            );
            for (index, cell) in cells.iter().enumerate() {
                if index < attacks {
                    assert_eq!(
                        cell["value"],
                        json!({"base":"hundredTwentyEighth","dots":2,"tuplet":ratio})
                    );
                }
                if index == 0 || index == 2 {
                    assert_eq!(cell["kind"], "notes");
                    assert_eq!(cell["notes"].as_array().unwrap().len(), 1);
                    assert_eq!(cell["notes"][0]["stop"], json!({"string":1,"fret":0}));
                } else {
                    assert_eq!(cell["kind"], "rest");
                }
            }
            assert_ne!(cells[0]["event"], cells[2]["event"]);
            assert_ne!(page["score"]["session"], original["score"]["session"]);
            assert_eq!(page["canUndo"], false);
            assert_eq!(page["canRedo"], false);
            assert_eq!(
                call(
                    &mut host,
                    json!({"call":"read", "session":original["score"]["session"], "page":page_request()})
                ),
                original
            );
        }
    }
}
