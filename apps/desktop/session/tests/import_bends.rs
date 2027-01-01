#![cfg(target_os = "linux")]

use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::Host;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

#[path = "support/gp6_containers.rs"]
mod gp6_containers;

#[path = "support/import_blocker.rs"]
mod import_blocker;
use import_blocker::Blocker;

const SCORE: &str = "Content/score.gpif";
const MARKER: &str = r#"<Property name="Bended"><Enable /></Property>"#;
const EARLY: [[u8; 2]; 3] = [[0, 0], [50, 4], [100, 4]];
const LATE: [[u8; 2]; 3] = [[0, 0], [73, 4], [100, 4]];

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../../tests/fixtures/import/bends/",
            $name,
            ".gp"
        ))
    };
}

fn gpif(input: &[u8]) -> String {
    let mut xml = String::new();
    zip::ZipArchive::new(Cursor::new(input))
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
    for (name, data) in [("VERSION", b"7.0".as_slice()), (SCORE, xml.as_bytes())] {
        zip.start_file(name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn change(xml: &str, from: &str, to: &str) -> String {
    assert!(xml.contains(from), "fixture lacks {from}");
    xml.replacen(from, to, 1)
}

fn call(host: &mut Host, request: Value) -> Value {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn ok(host: &mut Host, request: Value) -> Value {
    let response = call(host, request.clone());
    response
        .get("ok")
        .unwrap_or_else(|| panic!("{request}: {response}"))
        .clone()
}

fn operation(id: u32) -> String {
    format!("{id:032x}")
}

fn query() -> Value {
    json!({"first":1,"count":16,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host) -> Value {
    ok(
        host,
        json!({"call":"open","score":"guitar","documentOperation":operation(1),"page":query()}),
    )
}

fn read(host: &mut Host, page: &Value) -> Value {
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":query()}),
    )
}

fn edit(host: &mut Host, page: &Value, id: u32, action: Value) -> Value {
    ok(
        host,
        json!({"call":"submit","page":query(),"intent":{
            "session":page["score"]["session"], "expected":page["score"]["revision"],
            "operation":operation(id), "action":action
        }}),
    )
}

fn upload(
    host: &mut Host,
    page: &Value,
    generation: u32,
    name: &str,
    data: &[u8],
) -> (Value, Value) {
    let started = ok(
        host,
        json!({
            "call":"importStart", "session":page["score"]["session"], "revision":page["score"]["revision"],
            "name":name, "size":data.len(), "generation":generation.to_string(),
        }),
    );
    let token = &started["token"];
    ok(
        host,
        json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(data)}),
    );
    ok(host, json!({"call":"importFinish","token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let status = ok(host, json!({"call":"importStatus","token":token}));
        match status["state"].as_str() {
            Some("review") => return (token.clone(), status["report"].clone()),
            Some("parsing") if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            _ => panic!("{name}: expected an import review, got {status}"),
        }
    }
}

fn accept(token: &Value, id: u32) -> Value {
    json!({"call":"importAccept","token":token,"operation":operation(id)})
}

fn cells(page: &Value) -> &Value {
    &page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"]
}

fn tone(page: &Value, beat: usize, string: u8) -> &Value {
    cells(page)[beat]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tone| tone["stop"]["string"] == string)
        .unwrap()
}

fn codes(report: &Value, code: &str) -> usize {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|issue| issue["code"] == code)
        .count()
}

fn check_opening_diagnostic(report: &Value, code: &str) {
    assert_eq!(codes(report, code), 1, "{report}");
    let issue = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|issue| issue["code"] == code)
        .unwrap();
    assert_eq!(
        issue["location"],
        json!({"part":1,"staff":1,"voice":1,"measure":1,"element":1}),
        "{report}"
    );
}

fn preview(host: &mut Host, page: &Value) -> Value {
    ok(
        host,
        json!({"call":"preview","session":page["score"]["session"],"revision":page["score"]["revision"],"rate":48000}),
    )
}

#[test]
fn a_gp7_bend_opens_with_master_and_staff_bar_layout() {
    let original = fixture!("gp7-rise");
    let master_scale =
        r#"<XProperties><XProperty id="1124073984"><Double>1.2</Double></XProperty></XProperties>"#;
    let staff_scale =
        r#"<XProperties><XProperty id="1124139520"><Double>1.3</Double></XProperty></XProperties>"#;
    let xml = change(
        &gpif(original),
        "<MasterBar>",
        &format!("<MasterBar>{master_scale}"),
    );
    for (name, styled, location) in [
        (
            "staff-scale.gp",
            change(&xml, "</Bar>", &format!("{staff_scale}</Bar>")),
            json!({"part":1,"staff":1,"voice":0,"measure":1,"element":0}),
        ),
        (
            "beat-stem.gp",
            change(
                &xml,
                "</Beat>",
                "<ConcertPitchStemOrientation>Upward</ConcertPitchStemOrientation></Beat>",
            ),
            json!({"part":1,"staff":1,"voice":1,"measure":1,"element":1}),
        ),
    ] {
        let bytes = archive(&styled);
        assert_ne!(bytes, original);
        let mut host = Host::default();
        let scratch = open(&mut host);
        let (token, report) = upload(&mut host, &scratch, 1, name, &bytes);
        assert_eq!(report["editable"], true, "{name}: {report}");
        assert_eq!(
            report["source"],
            json!({"format":"gp7","version":"7.2","displayName":name,
                "contentId":format!("sha256:{:x}", Sha256::digest(&bytes))})
        );
        assert_eq!(report["fatal"], 0);
        assert_eq!(report["losses"], 3);
        assert_eq!(report["omitted"], 0);
        let diagnostics = report["diagnostics"].as_array().unwrap();
        let expected = [
            (
                "gpBarLayout",
                json!({"part":0,"staff":0,"voice":0,"measure":1,"element":0}),
            ),
            ("gpBarLayout", location),
            (
                "gpBendPreview",
                json!({"part":1,"staff":1,"voice":1,"measure":1,"element":1}),
            ),
        ];
        assert_eq!(diagnostics.len(), expected.len());
        for (row, (code, location)) in diagnostics.iter().zip(expected) {
            assert_eq!(row["code"], code);
            assert_eq!(row["location"], location);
            assert_eq!(row["severity"], "loss");
            assert!(
                row.get("reviewOnlyCause")
                    .is_none_or(|value| value == false)
            );
        }

        let page = ok(&mut host, accept(&token, 2))["page"].clone();
        assert_ne!(scratch["score"]["session"], page["score"]["session"]);
        assert_eq!(read(&mut host, &scratch), scratch);
        assert_eq!(read(&mut host, &page), page);
        let note = tone(&page, 0, 1);
        let curve = json!([[0, 0], [100, 4]]);
        assert_eq!(note["bend"], curve);
        assert_eq!(note["midi"], 67);
        assert_eq!(
            note["written"],
            json!({"step":"G","octave":5,"alteration":0})
        );
        assert_eq!(note["stop"], json!({"string":1,"fret":3}));
        assert_eq!(cells(&page)[0]["onset"], "0");
        assert_eq!(
            cells(&page)[0]["value"],
            json!({"base":"quarter","dots":0,"tuplet":null})
        );
        let plan = preview(&mut host, &page);
        let bends: Vec<_> = plan["holds"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|hold| hold.get("bend").is_some())
            .collect();
        assert_eq!(bends.len(), 1);
        assert_eq!(bends[0]["key"], 67);
        assert_eq!(bends[0]["start"], 0);
        assert_eq!(bends[0]["end"], 24000);
        assert_eq!(bends[0]["bend"], curve);
    }
}

#[test]
fn each_authored_shape_opens_with_its_exact_times_and_unraised_spelling() {
    let examples = [
        (
            "clean",
            fixture!("gp7-clean").as_slice(),
            json!(null),
            "G",
            0,
            67,
            3,
        ),
        (
            "early",
            fixture!("gp7-early-sibling").as_slice(),
            json!(EARLY),
            "G",
            0,
            67,
            3,
        ),
        (
            "late",
            fixture!("gp7-late").as_slice(),
            json!(LATE),
            "G",
            0,
            67,
            3,
        ),
        (
            "rise",
            fixture!("gp7-rise").as_slice(),
            json!([[0, 0], [100, 4]]),
            "G",
            0,
            67,
            3,
        ),
        (
            "prebend",
            fixture!("gp7-prebend").as_slice(),
            json!([[0, 4], [100, 4]]),
            "G",
            0,
            67,
            3,
        ),
        (
            "release",
            fixture!("gp7-release").as_slice(),
            json!([[0, 4], [100, 0]]),
            "G",
            0,
            67,
            3,
        ),
        (
            "arch",
            fixture!("gp7-arch").as_slice(),
            json!([[0, 0], [23, 4], [100, 0]]),
            "G",
            0,
            67,
            3,
        ),
        (
            "plateau",
            fixture!("gp7-plateau").as_slice(),
            json!([[0, 0], [23, 4], [79, 4], [100, 0]]),
            "G",
            0,
            67,
            3,
        ),
        (
            "flat-quarter",
            fixture!("gp7-flat-quarter").as_slice(),
            json!([[0, 1], [100, 1]]),
            "G",
            -1,
            66,
            2,
        ),
        (
            "flat-raised",
            fixture!("gp7-flat-raised").as_slice(),
            json!([[0, 4], [100, 4]]),
            "G",
            -1,
            66,
            2,
        ),
        (
            "sharp",
            fixture!("gp7-sharp").as_slice(),
            json!(EARLY),
            "F",
            1,
            66,
            2,
        ),
    ];
    for (name, bytes, curve, step, alteration, midi, fret) in examples {
        let mut host = Host::default();
        let scratch = open(&mut host);
        let (token, report) = upload(&mut host, &scratch, 1, &format!("{name}.gp"), bytes);
        assert_eq!(report["source"]["format"], "gp7", "{name}: {report}");
        assert_eq!(report["source"]["version"], "7.2");
        assert_eq!(report["editable"], true, "{name}: {report}");
        assert_eq!(codes(&report, "gpBend"), 0);
        assert_eq!(
            codes(&report, "gpBendPreview"),
            usize::from(!curve.is_null())
        );
        let page = ok(&mut host, accept(&token, 2))["page"].clone();
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["canRedo"], false);
        assert_eq!(cells(&page).as_array().unwrap().len(), 4);
        for (index, kind) in ["notes", "notes", "rest", "rest"].into_iter().enumerate() {
            assert_eq!(cells(&page)[index]["kind"], kind);
            assert_eq!(cells(&page)[index]["onset"], index.to_string());
            assert_eq!(
                cells(&page)[index]["value"],
                json!({"base":"quarter","dots":0,"tuplet":null})
            );
        }
        let marked = tone(&page, 0, 1);
        assert_eq!(marked["bend"], curve, "{name}");
        assert_eq!(marked.get("bend").is_some(), !curve.is_null(), "{name}");
        assert_eq!(marked["midi"], midi, "{name}");
        assert_eq!(
            marked["written"],
            json!({"step":step,"octave":5,"alteration":alteration})
        );
        assert_eq!(marked["stop"], json!({"string":1,"fret":fret}));
        assert_eq!(tone(&page, 1, 1)["midi"], 64);
        assert!(tone(&page, 1, 1).get("bend").is_none());
        let plan = preview(&mut host, &page);
        let holds = plan["holds"].as_array().unwrap();
        let bends: Vec<_> = holds
            .iter()
            .filter(|hold| hold.get("bend").is_some())
            .collect();
        if curve.is_null() {
            assert!(bends.is_empty());
        } else {
            assert_eq!(bends.len(), 1);
            assert_eq!(bends[0]["key"], midi);
            assert_eq!(bends[0]["start"], 0);
            assert_eq!(bends[0]["end"], 24000);
            assert_eq!(bends[0]["bend"], curve);
        }
        if ["clean", "early"].contains(&name) {
            let sibling = tone(&page, 0, 2);
            assert_eq!(sibling["midi"], 67);
            assert_eq!(sibling["stop"], json!({"string":2,"fret":8}));
            assert_eq!(
                sibling["written"],
                json!({"step":"G","octave":5,"alteration":0})
            );
            assert!(sibling.get("bend").is_none());
            assert_eq!(
                holds
                    .iter()
                    .filter(|hold| hold["key"] == 67 && hold["start"] == 0)
                    .count(),
                if name == "early" { 2 } else { 1 },
                "{name}: {holds:?}"
            );
        }
    }
}

const FIRST_ATTACK: Option<[u16; 5]> = Some([1, 1, 1, 1, 1]);
const UNEDITABLE_BEND: Blocker = Blocker::review_only(
    "gpBend",
    "This GP bend is outside the editable import profile.",
    FIRST_ATTACK,
);
const UNOWNED_BEND: Blocker = Blocker::review_only(
    "gpBend",
    "A GP bend declaration is misplaced or has no written occurrence.",
    None,
);

fn assert_refusal(
    host: &mut Host,
    page: &Value,
    generation: u32,
    name: &str,
    bytes: &[u8],
    format: &str,
) -> Value {
    let (token, report) = upload(host, page, generation, name, bytes);
    assert_eq!(report["source"]["format"], format, "{name}: {report}");
    assert_eq!(report["editable"], false, "{name}: {report}");
    assert_eq!(codes(&report, "gpBendPreview"), 0, "{name}: {report}");
    assert_eq!(
        call(host, accept(&token, 2))["error"]["reason"],
        "importNotEditable",
        "{name}: {report}"
    );
    assert_eq!(read(host, page), *page);
    ok(host, json!({"call":"importCancel","token":token}));
    assert_eq!(
        call(host, accept(&token, 2))["error"]["reason"],
        "staleImport"
    );
    report
}

#[test]
fn out_of_profile_declarations_never_open_as_plain_notes() {
    let mut host = Host::default();
    let scratch = open(&mut host);
    let mut generation = 0;
    let mut refuse = |name: &str, bytes: &[u8], format: &str| {
        generation += 1;
        assert_refusal(&mut host, &scratch, generation, name, bytes, format)
    };
    let report = refuse("missing-marker.gp", fixture!("gp7-missing-marker"), "gp7");
    UNEDITABLE_BEND.check(&report, "missing-marker");

    let valid = gpif(fixture!("gp7-early-sibling"));
    let clean = gpif(fixture!("gp7-clean"));
    let number = r#"<Property name="BendDestinationValue"><Float>100</Float></Property>"#;
    let origin = r#"<Property name="BendOriginOffset"><Float>0</Float></Property>"#;
    let middle = r#"<Property name="BendMiddleOffset1"><Float>50</Float></Property>"#;
    let moved_marker = change(&clean, "<MasterTrack>", &format!("<MasterTrack>{MARKER}"));
    let unused = change(&valid, "<Notes>2 1</Notes>", "<Notes>2</Notes>");
    for (name, xml) in [
        ("unused", unused),
        ("misplaced", moved_marker),
        ("disabled", change(&valid, "<Enable />", "<Disable />")),
        (
            "marker-text",
            change(&valid, "<Enable />", "<Enable>1</Enable>"),
        ),
        (
            "marker-nested",
            change(&valid, "<Enable />", "<Enable><Enable /></Enable>"),
        ),
        (
            "double-marker",
            change(&valid, MARKER, &format!("{MARKER}{MARKER}")),
        ),
        ("missing-origin", change(&valid, origin, "")),
        (
            "duplicate-value",
            change(&valid, number, &format!("{number}{number}")),
        ),
        (
            "fraction-height",
            change(
                &valid,
                number,
                &number.replace(">100<", ">100.00000000000000000001<"),
            ),
        ),
        (
            "quarter-division",
            change(&valid, number, &number.replace(">100<", ">102.5<")),
        ),
        (
            "fraction-time",
            change(&valid, middle, &middle.replace(">50<", ">50.5<")),
        ),
        (
            "nonfinite",
            change(&valid, number, &number.replace(">100<", ">NaN<")),
        ),
        (
            "junky",
            change(&valid, number, &number.replace(">100<", ">100units<")),
        ),
        (
            "negative-zero",
            change(&valid, origin, &origin.replace(">0<", ">-0<")),
        ),
        (
            "wrong-child-type",
            change(&valid, number, &number.replace("Float", "Int")),
        ),
        (
            "range",
            change(&valid, number, &number.replace(">100<", ">325<")),
        ),
        (
            "hidden-dip",
            change(
                &valid,
                r#"<Property name="BendMiddleValue"><Float>100</Float>"#,
                r#"<Property name="BendMiddleValue"><Float>0</Float>"#,
            ),
        ),
        (
            "mixed",
            change(
                &valid,
                MARKER,
                &format!(r#"{MARKER}<Property name="Slide"><Flags>1</Flags></Property>"#),
            ),
        ),
        (
            "ignored-transition",
            change(
                &valid,
                "<MasterTrack>",
                r#"<MasterTrack><Property name="HopoOrigin"><Enable /></Property>"#,
            ),
        ),
        (
            "ignored-vibrato",
            change(
                &valid,
                "<MasterTrack>",
                "<MasterTrack><Vibrato>Wide</Vibrato>",
            ),
        ),
        (
            "unsupported-voices",
            change(
                &valid,
                "<Voices>0 -1 -1 -1</Voices>",
                "<Voices>0 0 -1 -1</Voices>",
            ),
        ),
    ] {
        let blocker = match name {
            "unused" | "misplaced" => UNOWNED_BEND,
            "ignored-transition" | "ignored-vibrato" => Blocker::review_only(
                "gpProfile",
                "The GP master track contains controls outside the notation profile.",
                None,
            ),
            "unsupported-voices" => Blocker::fatal(
                "gpVoice",
                "A paired GP staff bar reuses a voice definition.",
                Some([1, 1, 2, 1, 0]),
            ),
            _ => UNEDITABLE_BEND,
        };
        let report = refuse(&format!("{name}.gp"), &archive(&xml), "gp7");
        blocker.check(&report, name);
    }

    let namespaced = change(
        &valid,
        MARKER,
        &MARKER.replace("<Enable", r#"<Enable xmlns="urn:example""#),
    );
    let report = refuse("namespace.gp", &archive(&namespaced), "gpFamily");
    Blocker::fatal(
        "unsupportedXmlNamespace",
        "The GPIF payload must use unqualified element names without a default namespace.",
        None,
    )
    .check(&report, "namespace");

    // All three aliases still sound at the same G on string 1 fret 3.
    let pre = gpif(fixture!("gp7-prebend"));
    let quarter = change(&pre, number, &number.replace(">100<", ">25<"));
    let quarter = change(
        &quarter,
        r#"<Property name="BendOriginValue"><Float>100"#,
        r#"<Property name="BendOriginValue"><Float>25"#,
    );
    for (variant, xml) in [
        ("zero", gpif(fixture!("gp7-late"))),
        ("quarter", quarter),
        ("raised", pre),
    ] {
        for (step, alteration, alias) in [
            ("F", "x", "x"),
            ("F", "##", "double-sharp"),
            ("A", "bb", "double-flat"),
        ] {
            let marked = xml.replace(
                "<Step>G</Step><Accidental />",
                &format!("<Step>{step}</Step><Accidental>{alteration}</Accidental>"),
            );
            assert_ne!(marked, xml);
            let name = format!("{variant}-{alias}.gp");
            let report = refuse(&name, &archive(&marked), "gp7");
            let blocker = if variant == "raised" {
                Blocker::fatal(
                    "gpFingeringConflict",
                    "The GP reader pitch disagrees with source tuning, capo or fingering.",
                    FIRST_ATTACK,
                )
            } else {
                UNEDITABLE_BEND
            };
            blocker.check(&report, &name);
        }
    }

    let gp8 = change(
        &valid,
        "<GPVersion>7.2</GPVersion>",
        "<GPVersion>8.1</GPVersion>",
    );
    let report = refuse("exercise-gp8.gp", &archive(&gp8), "gp8");
    UNEDITABLE_BEND.check(&report, "exercise-gp8");
    let legacy = include_str!("../../../../tests/fixtures/import/legacy/open-e.gpif");
    let gpx = change(legacy, "<GPIF>", "<GPIF><GPVersion>6.1.4</GPVersion>");
    let stop = "<Fret>3</Fret></Property>";
    let gpx = change(&gpx, "<Fret>0</Fret></Property>", stop);
    let declarations = valid[valid.find(MARKER).unwrap()..]
        .split_once("</Properties>")
        .unwrap()
        .0;
    let marked_gpx = change(&gpx, stop, &format!("{stop}{declarations}"));

    for compressed in [false, true] {
        let variant = if compressed { "bcfz" } else { "bcfs" };
        let wrap = |xml: &str| {
            let bytes = gp6_containers::filesystem(&[("score.gpif", xml.as_bytes())]);
            if compressed {
                gp6_containers::compressed(&bytes, &[])
            } else {
                bytes
            }
        };
        let name = format!("bend-{variant}.gpx");
        let report = refuse(&name, &wrap(&marked_gpx), "gp6");
        UNEDITABLE_BEND.check(&report, &name);

        let mut clean_host = Host::default();
        let scratch = open(&mut clean_host);
        let name = format!("plain-{variant}.gpx");
        let (token, report) = upload(&mut clean_host, &scratch, 1, &name, &wrap(&gpx));
        assert_eq!(report["source"]["format"], "gp6", "{name}: {report}");
        assert_eq!(report["source"]["version"], "6.1.4", "{name}: {report}");
        assert_eq!(report["editable"], true, "{name}: {report}");
        assert_eq!(codes(&report, "gpBendPreview"), 0);
        let accepted = ok(&mut clean_host, accept(&token, 2));
        let high = tone(&accepted["page"], 0, 1);
        assert_eq!(high["midi"], 67);
        assert_eq!(high["stop"], json!({"string":1,"fret":3}));
        assert!(high.get("bend").is_none());
    }
}

#[test]
fn the_blocking_diagnostic_identifies_the_later_invalid_bend() {
    let source = gpif(fixture!("gp7-early-sibling"));
    let (prefix, second) = source.split_once(r#"<Note id="0">"#).unwrap();
    let (open_e, tail) = second.split_once("</Note>").unwrap();
    let stopped_a = open_e
        .replace("<Fret>0</Fret>", "<Fret>5</Fret>")
        .replace("<Number>64</Number>", "<Number>69</Number>")
        .replace("<Step>E</Step>", "<Step>A</Step>");
    let declarations = source[source.find(MARKER).unwrap()..]
        .split_once("</Properties>")
        .unwrap()
        .0;
    let with_second_bend = |second: &str, properties: &str, misplaced: &str| {
        let second = change(
            second,
            "</Properties>",
            &format!("{properties}</Properties>"),
        );
        archive(&format!(
            r#"{prefix}<Note id="0">{second}{misplaced}</Note>{tail}"#
        ))
    };
    let fraction = change(
        declarations,
        r#"<Property name="BendDestinationValue"><Float>100</Float>"#,
        r#"<Property name="BendDestinationValue"><Float>100.000000000000000001</Float>"#,
    );
    let absent = change(declarations, MARKER, "");
    let mut host = Host::default();
    let scratch = open(&mut host);
    for (index, (name, second, properties, misplaced)) in [
        ("fraction", stopped_a.as_str(), fraction.as_str(), ""),
        ("missing-marker", &stopped_a, absent.as_str(), ""),
        ("open-string", open_e, declarations, ""),
        (
            "misplaced-declaration",
            &stopped_a,
            declarations,
            "<Bended/>",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let report = assert_refusal(
            &mut host,
            &scratch,
            u32::try_from(index).unwrap() + 1,
            &format!("later-{name}.gp"),
            &with_second_bend(second, properties, misplaced),
            "gp7",
        );
        assert!(
            !report["capabilities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|name| name == "gpWrittenBends"),
            "{name}: {report}"
        );
        let blocking = &report["diagnostics"][0];
        assert_eq!(blocking["code"], "gpBend", "{name}: {report}");
        assert_eq!(blocking["reviewOnlyCause"], true, "{name}: {report}");
        assert_eq!(
            blocking["location"],
            json!({"part":1,"staff":1,"voice":1,"measure":1,"element":2}),
            "{name}: {report}"
        );
    }
    let (token, accepted) = upload(
        &mut host,
        &scratch,
        5,
        "two-bends.gp",
        &with_second_bend(&stopped_a, declarations, ""),
    );
    assert_eq!(accepted["editable"], true, "{accepted}");
    let page = ok(&mut host, accept(&token, 2))["page"].clone();
    assert_eq!(tone(&page, 0, 1)["bend"], json!(EARLY));
    assert_eq!(tone(&page, 0, 1)["stop"], json!({"string":1,"fret":3}));
    let sibling = tone(&page, 0, 2);
    assert_eq!(sibling["midi"], 67);
    assert_eq!(sibling["stop"], json!({"string":2,"fret":8}));
    assert!(sibling.get("bend").is_none());
    assert_eq!(tone(&page, 1, 1)["bend"], json!(EARLY));
    assert_eq!(tone(&page, 1, 1)["midi"], 69);
}

#[test]
fn the_bend_route_keeps_legal_opening_tempos_and_refuses_zero() {
    let source = gpif(fixture!("gp7-tempo"));
    let at_tempo = |bpm| {
        archive(&change(
            &source,
            "<Value>120 2</Value>",
            &format!("<Value>{bpm} 2</Value>"),
        ))
    };
    let mut host = Host::default();
    let scratch = open(&mut host);
    let rejected = assert_refusal(&mut host, &scratch, 1, "zero-tempo.gp", &at_tempo(0), "gp7");
    check_opening_diagnostic(&rejected, "gpBend");
    assert_eq!(rejected["diagnostics"][0]["code"], "gpBend", "{rejected}");
    assert_eq!(
        rejected["diagnostics"][0]["reviewOnlyCause"], true,
        "{rejected}"
    );
    assert!(
        !rejected["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| name == "gpWrittenBends")
    );

    for (generation, bpm) in [(2, 1), (3, 120), (4, 65535)] {
        let (token, report) = upload(
            &mut host,
            &scratch,
            generation,
            "opening-tempo.gp",
            &at_tempo(bpm),
        );
        assert_eq!(report["editable"], true, "{bpm}: {report}");
        check_opening_diagnostic(&report, "gpBendPreview");
        let page = ok(&mut host, accept(&token, generation + 10))["page"].clone();
        assert_eq!(page["constantQuarterTempo"], bpm.to_string());
        assert_eq!(tone(&page, 0, 1)["bend"], json!(EARLY));
    }
}

#[test]
fn approval_and_bend_edits_keep_other_occurrences_and_dirty_documents_intact() {
    let mut host = Host::default();
    let scratch = open(&mut host);
    let (stale, _) = upload(&mut host, &scratch, 1, "stale.gp", fixture!("gp7-reused"));
    let dirty = edit(&mut host, &scratch, 2, json!({"do":"edit","edits":[{
        "do":"insertFret","at":{"staff":scratch["staff"],"voice":1,"measure":scratch["score"]["measures"][0]["measure"],"onset":"0"},
        "stop":{"string":1,"fret":5},"value":{"base":"quarter","dots":0}
    }]}))["page"].clone();
    assert_eq!(dirty["canUndo"], true);
    assert_eq!(
        call(&mut host, accept(&stale, 3))["error"]["reason"],
        "staleImport"
    );
    assert_eq!(read(&mut host, &dirty), dirty);

    let (cancelled, report) = upload(&mut host, &dirty, 2, "cancelled.gp", fixture!("gp7-reused"));
    assert_eq!(report["editable"], true, "{report}");
    ok(&mut host, json!({"call":"importCancel","token":cancelled}));
    assert_eq!(
        call(&mut host, accept(&cancelled, 3))["error"]["reason"],
        "staleImport"
    );
    assert_eq!(read(&mut host, &dirty), dirty);

    let (replaced, _) = upload(&mut host, &dirty, 3, "replaced.gp", fixture!("gp7-reused"));
    let (token, report) = upload(&mut host, &dirty, 4, "reused.gp", fixture!("gp7-reused"));
    assert_eq!(
        call(&mut host, accept(&replaced, 3))["error"]["reason"],
        "staleImport"
    );
    assert_eq!(report["editable"], true, "{report}");
    let approved = ok(&mut host, accept(&token, 3));
    let page = &approved["page"];
    assert_eq!(page["canUndo"], false);
    assert_ne!(page["score"]["session"], dirty["score"]["session"]);
    let first = tone(page, 0, 1);
    let reused = tone(page, 2, 1);
    assert_eq!(first["bend"], json!(EARLY));
    assert_eq!(reused["bend"], json!(EARLY));
    assert_ne!(first["note"], reused["note"]);
    assert!(tone(page, 0, 2).get("bend").is_none());

    let changed = edit(
        &mut host,
        page,
        4,
        json!({"do":"edit","edits":[{
            "do":"setBend","note":first["note"],"bend":LATE
        }]}),
    );
    assert_eq!(changed["reply"]["result"], "done");
    let changed = &changed["page"];
    let mut expected = cells(page).clone();
    let marked = expected[0]["notes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|note| note["note"] == first["note"])
        .unwrap();
    marked["bend"] = json!(LATE);
    assert_eq!(cells(changed), &expected);
    let replay = ok(&mut host, accept(&token, 3));
    assert_eq!(replay["receipt"], approved["receipt"]);
    assert_eq!(replay["page"], *changed);
    assert_eq!(
        call(&mut host, accept(&token, 5))["error"]["reason"],
        "importConflict"
    );

    let failed = edit(
        &mut host,
        changed,
        6,
        json!({"do":"edit","edits":[{
            "do":"changeFret","note":first["note"],"stop":{"string":1,"fret":0}
        }]}),
    );
    assert_eq!(failed["reply"]["result"], "refused", "{failed}");
    assert_eq!(failed["reply"]["refusal"]["reason"], "bendTarget");
    assert_eq!(failed["page"], *changed);
    assert_eq!(read(&mut host, changed), *changed);
    let undone = edit(&mut host, changed, 7, json!({"do":"undo"}));
    assert_eq!(cells(&undone["page"]), cells(page));
    let redone = edit(&mut host, &undone["page"], 8, json!({"do":"redo"}));
    assert_eq!(cells(&redone["page"]), cells(changed));

    let refused = assert_refusal(
        &mut host,
        &dirty,
        5,
        "missing.gp",
        fixture!("gp7-missing-marker"),
        "gp7",
    );
    assert_eq!(codes(&refused, "gpBend"), 1);
    assert_eq!(read(&mut host, &dirty), dirty);
    assert_eq!(read(&mut host, &redone["page"]), redone["page"]);
}

fn reader(input: &[u8], mutation: Option<&str>) -> Value {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let adapter = root.join("../import/read-gp.mjs");
    let mut command = Command::new("/usr/bin/node");
    command.args(["--jitless", "--max-old-space-size=128"]);
    if let Some(mutation) = mutation {
        command
            .arg(root.join("tests/support/import_bends_reader.mjs"))
            .arg(adapter)
            .arg(mutation);
    } else {
        command.arg(adapter).args(["gpif", "bends"]);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

fn projected_chord(reply: &Value) -> &[Value] {
    reply["score"]["bars"][0]["beats"][0]["notes"]
        .as_array()
        .unwrap_or_else(|| panic!("missing projected reader chord: {reply}"))
}

#[test]
fn the_pinned_reader_evidence_distinguishes_authoring_from_normalization() {
    for (name, bytes, kind, expected, midi, written, accidental) in [
        (
            "early",
            fixture!("gp7-early-sibling").as_slice(),
            2,
            &[[0.0, 0.0], [60.0, 4.0]][..],
            67,
            79,
            2,
        ),
        (
            "late",
            fixture!("gp7-late").as_slice(),
            2,
            &[[0.0, 0.0], [60.0, 4.0]][..],
            67,
            79,
            2,
        ),
        (
            "arch",
            fixture!("gp7-arch").as_slice(),
            4,
            &[[0.0, 0.0], [13.8, 4.0], [13.8, 4.0], [60.0, 0.0]][..],
            67,
            79,
            2,
        ),
        (
            "plateau",
            fixture!("gp7-plateau").as_slice(),
            4,
            &[[0.0, 0.0], [13.8, 4.0], [47.4, 4.0], [60.0, 0.0]][..],
            67,
            79,
            2,
        ),
        (
            "prebend",
            fixture!("gp7-prebend").as_slice(),
            6,
            &[[0.0, 4.0], [60.0, 4.0]][..],
            67,
            79,
            0,
        ),
        (
            "release",
            fixture!("gp7-release").as_slice(),
            8,
            &[[0.0, 4.0], [60.0, 0.0]][..],
            67,
            79,
            0,
        ),
        (
            "quarter-flat",
            fixture!("gp7-flat-quarter").as_slice(),
            6,
            &[[0.0, 1.0], [60.0, 1.0]][..],
            66,
            78,
            5,
        ),
        (
            "raised-flat",
            fixture!("gp7-flat-raised").as_slice(),
            6,
            &[[0.0, 4.0], [60.0, 4.0]][..],
            66,
            78,
            0,
        ),
        (
            "sharp",
            fixture!("gp7-sharp").as_slice(),
            2,
            &[[0.0, 0.0], [60.0, 4.0]][..],
            66,
            78,
            3,
        ),
    ] {
        let reply = reader(bytes, None);
        let notes = projected_chord(&reply);
        let tone = notes.iter().find(|note| note["string"] == 1).unwrap();
        assert_eq!(tone["sounding"], midi, "{name}");
        assert_eq!(tone["written"], written, "{name}");
        assert_eq!(tone["accidental"], accidental, "{name}");
        assert_eq!(tone["bend"]["kind"], kind, "{name}");
        let points = tone["bend"]["points"].as_array().unwrap();
        assert_eq!(points.len(), expected.len(), "{name}");
        for (point, [offset, height]) in points.iter().zip(expected) {
            assert_eq!(point.as_array().unwrap().len(), 2);
            assert!(
                (point[0].as_f64().unwrap() - offset).abs() <= 1e-12,
                "{name}: {point}"
            );
            assert_eq!(point[1].as_f64().unwrap(), *height, "{name}");
        }
        if name == "early" {
            let sibling = notes.iter().find(|note| note["string"] == 2).unwrap();
            assert_eq!(sibling["sounding"], 67);
            assert_eq!(sibling["bend"], json!({"kind":0,"points":[]}));
        }
    }
}

#[test]
fn the_adapter_checks_reader_ownership_and_rejects_malformed_points() {
    let bytes = fixture!("gp7-early-sibling");
    let valid = reader(bytes, None);
    let reordered = reader(bytes, Some("reordered"));
    let expected: Vec<_> = projected_chord(&valid).iter().rev().collect();
    assert_eq!(
        projected_chord(&reordered).iter().collect::<Vec<_>>(),
        expected
    );
    for mutation in ["owner", "coordinates", "incomplete"] {
        let reply = reader(bytes, Some(mutation));
        assert!(reply.get("score").is_none(), "{mutation}: {reply}");
        assert!(reply["error"].is_string(), "{mutation}: {reply}");
        assert_eq!(
            reply["location"],
            json!({"part":1,"staff":1,"measure":1,"voice":1,"element":1})
        );
    }
}
