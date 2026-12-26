#![cfg(target_os = "linux")]

use std::collections::HashSet;
use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};

use librecompose_desktop_session::import::{
    CANDIDATE_LIMIT, Candidate, Location, Prepared, SourceFormat,
};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

const RING: &[u8] = include_bytes!("../../../../tests/fixtures/import/let-ring/ring.gp");
const DUO: &[u8] = include_bytes!("../../../../tests/fixtures/import/tracks/duo.gp");
const GUITAR: &str = include_str!("../../../../tests/fixtures/import/guitar.musicxml");
const SCORE: &str = "Content/score.gpif";
const MARK: &str = "<LetRing />";
const FIRST_CHORD: &str = "/score/parts/0/staves/0/voices/1/0/notes";

fn gpif(input: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(input)).unwrap();
    let mut xml = String::new();
    zip.by_name(SCORE)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn package(gpif: &str) -> Vec<u8> {
    archive(&[("VERSION", b"7.0"), (SCORE, gpif.as_bytes())])
}

fn worker(name: &str, input: &[u8]) -> Json {
    let mut worker = Command::new("/usr/bin/prlimit")
        .args(["--as=1073741824", "--cpu=8", "--"])
        .arg(env!("CARGO_BIN_EXE_import-worker"))
        .arg(name)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    worker.stdin.take().unwrap().write_all(input).unwrap();
    let mut output = Vec::new();
    worker
        .stdout
        .take()
        .unwrap()
        .take(CANDIDATE_LIMIT as u64 + 1)
        .read_to_end(&mut output)
        .unwrap();
    assert!(worker.wait().unwrap().success());
    assert!(output.len() <= CANDIDATE_LIMIT);
    serde_json::from_slice(&output).unwrap()
}

fn gp_worker(input: &[u8]) -> Json {
    worker("exercise.gp", input)
}

fn prepare(wire: Json) -> Prepared {
    serde_json::from_value::<Candidate>(wire).unwrap().prepare()
}

fn tones(result: &Prepared) -> Vec<(u16, u16, u32, u8, u8, bool)> {
    let project = result.project.as_ref().unwrap();
    let mut tones: Vec<_> = result
        .associations
        .iter()
        .map(|association| {
            let location = association.location;
            assert_eq!((location.staff, location.voice), (1, 1));
            let note = project.describe_note(association.note).unwrap();
            assert_eq!(Some(note.event), association.event);
            let string = note.fingering().unwrap().string().get();
            (
                location.part,
                location.measure,
                location.element,
                string,
                note.midi().unwrap(),
                note.let_ring(),
            )
        })
        .collect();
    tones.sort_unstable();
    tones
}

fn diagnostic<'a>(
    result: &'a Prepared,
    expected: &str,
) -> &'a librecompose_desktop_session::import::Diagnostic {
    result
        .report
        .diagnostics
        .iter()
        .find(|item| item.code == expected)
        .unwrap_or_else(|| panic!("expected {expected}: {:?}", result.report))
}

fn refused(wire: Json) {
    let result = prepare(wire);
    assert!(!result.report.editable, "{:?}", result.report);
    assert!(result.project.is_none(), "{:?}", result.report);
    diagnostic(&result, "gpMarkProof");
}

#[test]
fn explicit_gp7_and_gp8_keep_only_the_authored_chord_tone() {
    let xml = gpif(RING);
    let unmarked = package(&xml.replace(MARK, ""));
    let gp7 = package(&xml.replace("8.1.4", "7.2"));
    let reordered = package(&xml.replace("<Notes>1 0</Notes>", "<Notes>0 1</Notes>"));
    let expected = [
        (1, 1, 1, 1, 64, true),
        (1, 1, 1, 6, 40, false),
        (1, 1, 2, 2, 59, false),
        (1, 1, 3, 1, 64, false),
    ];
    for (input, format, version, marked) in [
        (RING, SourceFormat::Gp8, "8.1.4", true),
        (gp7.as_slice(), SourceFormat::Gp7, "7.2", true),
        (reordered.as_slice(), SourceFormat::Gp8, "8.1.4", true),
        (unmarked.as_slice(), SourceFormat::Gp8, "8.1.4", false),
    ] {
        let result = prepare(gp_worker(input));
        assert!(result.report.editable, "{:?}", result.report);
        assert_eq!(result.report.source.format, format);
        assert_eq!(result.report.source.version.as_deref(), Some(version));
        assert_eq!(
            result.report.source.content_id,
            format!("sha256:{:x}", Sha256::digest(input))
        );
        let mut wanted = expected;
        wanted[0].5 = marked;
        assert_eq!(tones(&result), wanted);
        assert_eq!(result.associations[0].event, result.associations[1].event);
        assert_eq!(
            result
                .report
                .capabilities
                .iter()
                .any(|name| name == "letRing"),
            marked
        );
        if marked {
            let warning = diagnostic(&result, "gpLetRingPreview");
            assert!(warning.message.contains("within the performed bar"));
            assert!(!warning.review_only_cause);
        }
    }
    let both = xml.replacen("</Properties></Note>", "</Properties><LetRing/></Note>", 1);
    let result = prepare(gp_worker(&package(&both)));
    assert!(result.report.editable, "{:?}", result.report);
    let mut both_expected = expected;
    both_expected[1].5 = true;
    assert_eq!(tones(&result), both_expected);

    let wire = gp_worker(RING);
    let unmarked_wire = gp_worker(&unmarked);
    let mut expected = wire["score"].clone();
    let mut dropped = false;
    for note in expected["parts"][0]["staves"][0]["voices"]["1"][0]["notes"]
        .as_array_mut()
        .unwrap()
    {
        dropped |= note.as_object_mut().unwrap().remove("mark") == Some(json!("letRing"));
    }
    assert!(dropped);
    assert_eq!(
        expected, unmarked_wire["score"],
        "written timing and fingering"
    );
    let marked = prepare(wire);
    let unmarked = prepare(unmarked_wire);
    assert_eq!(
        marked
            .associations
            .iter()
            .map(|item| (item.note, item.event, item.location))
            .collect::<Vec<_>>(),
        unmarked
            .associations
            .iter()
            .map(|item| (item.note, item.event, item.location))
            .collect::<Vec<_>>()
    );
}

#[test]
fn shared_source_definitions_keep_independent_marked_occurrences() {
    let xml = gpif(DUO).replacen("</Properties></Note>", "</Properties><LetRing/></Note>", 1);
    let result = prepare(gp_worker(&package(&xml)));
    assert!(result.report.editable, "{:?}", result.report);
    assert_eq!(
        tones(&result),
        [
            (1, 1, 1, 1, 64, true),
            (2, 1, 1, 1, 64, true),
            (2, 1, 2, 1, 64, true),
        ]
    );
    assert_eq!(
        result
            .associations
            .iter()
            .map(|item| item.note)
            .collect::<HashSet<_>>()
            .len(),
        3
    );
    assert_eq!(
        result
            .associations
            .iter()
            .map(|item| item.event.unwrap())
            .collect::<HashSet<_>>()
            .len(),
        3
    );
}

#[test]
fn versionless_gp8_encoding_does_not_authorize_marked_notes() {
    let xml = gpif(RING);
    for (header, format) in [
        ("", SourceFormat::GpFamily),
        (
            "<Encoding><EncodingDescription>GP8</EncodingDescription></Encoding>",
            SourceFormat::Gp8,
        ),
    ] {
        let input = package(&xml.replace("<GPVersion>8.1.4</GPVersion>", header));
        let result = prepare(gp_worker(&input));
        assert!(!result.report.editable, "{:?}", result.report);
        assert_eq!(result.report.source.format, format);
        assert_eq!(result.report.source.version, None);
        let issue = diagnostic(&result, "gpLetRing");
        assert_eq!(
            issue.location,
            Some(Location {
                part: 1,
                staff: 1,
                voice: 1,
                measure: 1,
                element: 1
            })
        );
        assert!(tones(&result).iter().all(|tone| !tone.5));
    }
}

#[test]
fn malformed_unsounded_or_unsupported_raw_markings_cannot_be_edited() {
    let xml = gpif(RING);
    for (input, code) in [
        (
            xml.replace("<Notes>1 0</Notes>", "<Notes>3 0</Notes>"),
            "gpStringConflict",
        ),
        (xml.replace(MARK, "<LetRing/><LetRing/>"), "gpStructure"),
        (xml.replace(MARK, "<LetRing enabled='false'/>"), "gpLetRing"),
        (
            xml.replace("<Note id=\"0\">", "<Note id=\"0\" LetRing='false'>"),
            "gpLetRing",
        ),
        (xml.replace(MARK, "<LetRing>false</LetRing>"), "gpLetRing"),
        (
            xml.replace(MARK, "<LetRing><Enable/></LetRing>"),
            "gpLetRing",
        ),
        (xml.replace(MARK, "<LetRing/><Tie origin='true'/>"), "gpTie"),
        (
            xml.replace(
                "<Beat id=\"0\">",
                "<Beat id=\"0\"><GraceNotes>BeforeBeat</GraceNotes>",
            ),
            "gpReaderRefused",
        ),
        (
            xml.replace(MARK, "<LetRing/><Vibrato>Wide</Vibrato>"),
            "gpVibrato",
        ),
        (xml.replace("8.1.4", "9.0"), "gpVersionConflict"),
        (xml.replace("8.1.4", "preview"), "gpVersion"),
        (
            xml.replace(
                "</GPVersion>",
                "</GPVersion><Encoding><EncodingDescription>GP7</EncodingDescription></Encoding>",
            ),
            "gpVersionConflict",
        ),
        (
            xml.replace("<Notes>1 0</Notes>", "<Notes>1</Notes>"),
            "gpProfile",
        ),
        (
            xml.replace(MARK, "")
                .replace("<Beat id=\"0\">", "<Beat id=\"0\"><LetRing/>"),
            "gpProfile",
        ),
    ] {
        let result = prepare(gp_worker(&package(&input)));
        assert!(!result.report.editable, "{:?}", result.report);
        diagnostic(&result, code);
        if result.project.is_some() {
            assert!(tones(&result).iter().all(|tone| !tone.5));
        }
    }
}

#[test]
fn reconstruction_requires_symmetric_scoped_proof_and_an_ordinary_fretted_note() {
    let wire = gp_worker(RING);
    let marked = wire
        .pointer(FIRST_CHORD)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .position(|note| note["mark"] == "letRing")
        .unwrap();
    let note = format!("{FIRST_CHORD}/{marked}");
    let other = format!("{FIRST_CHORD}/{}", 1 - marked);
    for (field, value) in [
        (format!("{note}/mark"), Json::Null),
        (format!("{note}/location/element"), json!(2)),
        (format!("{note}/stop"), Json::Null),
        (format!("{note}/tie_start"), json!(true)),
        (format!("{note}/tie_stop"), json!(true)),
        (format!("{note}/sound"), json!(0)),
        (format!("{note}/written"), Json::Null),
        ("/gp_qualification/marks/tones".to_owned(), json!([])),
        (
            "/gp_qualification/marks/tones/0/location/part".to_owned(),
            json!(2),
        ),
        (
            "/gp_qualification/marks/tones/0/location/measure".to_owned(),
            json!(2),
        ),
        (
            "/gp_qualification/marks/tones/0/stop/string".to_owned(),
            json!(6),
        ),
        ("/gp_qualification/marks/version".to_owned(), json!("8.1")),
        ("/report/source/version".to_owned(), Json::Null),
        ("/report/source/version".to_owned(), json!("7.2")),
        ("/report/source/format".to_owned(), json!("mxl")),
        (
            "/score/parts/0/staves/0/voices/1/0/grace".to_owned(),
            json!({"sequence": 1, "slashed": false}),
        ),
    ] {
        let mut changed = wire.clone();
        *changed.pointer_mut(&field).unwrap() = value;
        refused(changed);
    }

    for field in ["gp_qualification", "marks"] {
        let mut changed = wire.clone();
        if field == "gp_qualification" {
            changed.as_object_mut().unwrap().remove(field);
        } else {
            changed["gp_qualification"]
                .as_object_mut()
                .unwrap()
                .remove(field);
        }
        refused(changed);
    }

    let mut dropped = wire.clone();
    dropped
        .pointer_mut(&note)
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("mark");
    refused(dropped);

    let mut inserted = wire.clone();
    inserted.pointer_mut(&other).unwrap()["mark"] = json!("letRing");
    refused(inserted);

    let mut moved = wire.clone();
    moved.pointer_mut(&note).unwrap()["mark"] = Json::Null;
    moved.pointer_mut(&other).unwrap()["mark"] = json!("letRing");
    refused(moved);

    let mut duplicated = wire.clone();
    let proof = duplicated["gp_qualification"]["marks"]["tones"]
        .as_array_mut()
        .unwrap();
    proof.push(proof[0].clone());
    refused(duplicated);

    let mut old_schema = wire;
    old_schema["schema"] = json!(2);
    let result = prepare(old_schema);
    assert!(result.project.is_none());
    diagnostic(&result, "invalidCandidate");
}

#[test]
fn xml_and_mxl_never_gain_a_gp_mark() {
    const CONTAINER: &[u8] =
        b"<container><rootfiles><rootfile full-path='score.xml'/></rootfiles></container>";
    let compressed = |xml: &str| {
        archive(&[
            ("META-INF/container.xml", CONTAINER),
            ("score.xml", xml.as_bytes()),
        ])
    };
    let mxl = compressed(GUITAR);
    for (name, input) in [("plain.musicxml", GUITAR.as_bytes()), ("plain.mxl", &mxl)] {
        let wire = worker(name, input);
        let result = prepare(wire.clone());
        assert!(result.report.editable, "{:?}", result.report);
        assert!(
            result
                .project
                .unwrap()
                .describe_notes()
                .all(|note| !note.let_ring() && !note.palm_mute())
        );
        for mark in [
            "letRing",
            "palmMute",
            "dead",
            "staccato",
            "accent",
            "heavyAccent",
            "tenuto",
        ] {
            let mut forged = wire.clone();
            forged.pointer_mut(FIRST_CHORD).unwrap()[0]["mark"] = json!(mark);
            refused(forged);
        }
    }

    for mark in [
        "<LetRing/>",
        r#"<Property name="PalmMuted"><Enable/></Property>"#,
    ] {
        let extension = GUITAR.replace("</technical>", &format!("{mark}</technical>"));
        let mxl_extension = compressed(&extension);
        for (name, input) in [
            ("extension.musicxml", extension.as_bytes()),
            ("extension.mxl", &mxl_extension),
        ] {
            let result = prepare(worker(name, input));
            assert!(!result.report.editable, "{:?}", result.report);
            assert!(result.project.is_none(), "{:?}", result.report);
        }
    }
}
