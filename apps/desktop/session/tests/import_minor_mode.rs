#![cfg(target_os = "linux")]

use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};

use librecompose_desktop_session::import::{Candidate, Location, Prepared, SourceFormat};
use librecompose_project_core::Step;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

#[path = "support/gp6_containers.rs"]
mod gp6_containers;
use gp6_containers::{compressed, filesystem};

const GPIF: &str = "Content/score.gpif";
const GUITAR: &[u8] = include_bytes!("../../../../tests/fixtures/import/s1-guitar-synthetic.gp");
const GP6: &str = include_str!("../../../../tests/fixtures/import/legacy/open-e.gpif");

fn gpif(input: &[u8]) -> String {
    let mut archive = ZipArchive::new(Cursor::new(input)).unwrap();
    let mut score = String::new();
    archive
        .by_name(GPIF)
        .unwrap()
        .read_to_string(&mut score)
        .unwrap();
    score
}

fn archive(score: &str) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, data) in [("VERSION", "7.0"), (GPIF, score)] {
        writer
            .start_file(path, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn worker(name: &str, data: &[u8]) -> Prepared {
    let mut child = Command::new("/usr/bin/prlimit")
        .args(["--as=1073741824", "--cpu=8", "--"])
        .arg(env!("CARGO_BIN_EXE_import-worker"))
        .arg(name)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(data).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    serde_json::from_slice::<Candidate>(&result.stdout)
        .unwrap()
        .prepare()
}

fn check_minor_twin(result: Prepared, format: SourceFormat, first_minor: Option<u16>, keys: &[i8]) {
    assert_eq!(result.report.source.format, format);
    assert!(result.report.editable, "{format:?}: {:?}", result.report);
    assert_eq!(result.report.fatal, 0);
    let complaints: Vec<_> = result
        .report
        .diagnostics
        .iter()
        .filter(|issue| issue.code == "keyMode")
        .collect();
    if let Some(measure) = first_minor {
        let [notice] = complaints.as_slice() else {
            panic!("Expected exactly one mode disclosure: {:?}", result.report);
        };
        assert!(!notice.review_only_cause);
        assert!(notice.message.contains("minor") && notice.message.contains("omitted"));
        let at = notice.location.unwrap();
        assert_eq!((at.part, at.measure), (1, measure));
    } else {
        assert!(complaints.is_empty(), "{:?}", result.report);
    }
    let project = result.project.unwrap();
    let staff = &project.score().unwrap().parts()[0].staves()[0];
    assert_eq!(
        project
            .timeline()
            .measures()
            .iter()
            .map(|measure| {
                project
                    .written_key_at(staff.id(), measure.id())
                    .unwrap()
                    .fifths()
            })
            .collect::<Vec<_>>(),
        keys
    );
    let events = staff.voices()[0].events();
    let beats_per_bar = if matches!(format, SourceFormat::Gp5 | SourceFormat::Gp6) {
        2
    } else {
        4
    };
    assert_eq!(events.len(), keys.len() * beats_per_bar);
    for bar in events.chunks_exact(beats_per_bar) {
        assert_eq!(bar[0].position().offset().to_string(), "0");
        assert_eq!(bar[0].length().value().to_string(), "1");
        assert_eq!(
            bar[0].notes().len(),
            if format == SourceFormat::Gp6 { 2 } else { 1 }
        );
        assert!(bar[1..].iter().all(|event| event.notes().is_empty()));
    }
    let high: Vec<_> = project
        .describe_notes()
        .filter(|note| note.midi() == Some(64))
        .collect();
    assert_eq!(high.len(), keys.len());
    for note in high {
        let written = note.written().unwrap();
        assert_eq!((written.step(), written.octave()), (Step::E, 5));
        let stop = note.fingering().unwrap();
        assert_eq!((stop.string().get(), stop.fret().get()), (1, 0));
    }
}

// One explicit one-sharp bar followed by a bar that inherits the same key.
fn standard_gp5(v510: bool, mode: u8) -> Vec<u8> {
    fn numbers(bytes: &mut Vec<u8>, values: &[i32]) {
        bytes.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    }
    fn pad(bytes: &mut Vec<u8>, count: usize) {
        bytes.resize(bytes.len() + count, 0);
    }
    fn fixed_text(bytes: &mut Vec<u8>, text: &[u8], width: usize) {
        bytes.push(text.len() as u8);
        bytes.extend_from_slice(text);
        pad(bytes, width - text.len());
    }

    let mut out = Vec::new();
    let version = if v510 {
        b"FICHIER GUITAR PRO v5.10"
    } else {
        b"FICHIER GUITAR PRO v5.00"
    };
    fixed_text(&mut out, version, 30);
    out.extend([1, 0, 0, 0, 0].repeat(9)); // Empty metadata.
    pad(&mut out, 48); // No notices or lyrics.
    if v510 {
        out.push(100);
        pad(&mut out, 18);
    }
    pad(&mut out, 30); // Page setup and visibility.
    out.extend([1, 0, 0, 0, 0].repeat(11)); // Empty page and tempo labels.
    numbers(&mut out, &[96]);
    pad(&mut out, if v510 { 6 } else { 5 }); // No header key or octave override.
    numbers(&mut out, &[24]);
    out.extend([13, 8]);
    pad(&mut out, 6 + 63 * 12);
    out.extend([0xff; 38]); // No navigation targets.
    numbers(&mut out, &[0, 2, 1]); // Reserved, two bars, one track.
    out.extend([0x43, 4, 4, 1, mode]); // Explicit time and key in the first bar.
    pad(&mut out, 7);
    pad(&mut out, 4); // Inherited meter and key in the second bar.
    out.push(8);
    fixed_text(&mut out, b"Guitar", 40);
    let extra_string = if v510 { -1 } else { 0 };
    numbers(
        &mut out,
        &[6, 64, 59, 55, 50, 45, 40, extra_string, 1, 1, 2, 22, 0],
    );
    pad(&mut out, 4);
    out.push(3); // Staff and TAB.
    pad(&mut out, 44);
    if v510 {
        pad(&mut out, 4);
        out.extend([1, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
    }
    for _ in 0..2 {
        out.push(0);
        numbers(&mut out, &[2]);
        out.extend([0, 0, 0x40, 0x20, 1, 0, 0, 0, 0]); // Open-string quarter.
        out.extend([0x41, 2, 0xff, 0, 0, 0]); // Dotted-half rest.
        numbers(&mut out, &[1]);
        out.extend([0x40, 0, 0, 0, 0, 0]); // Empty binary voice 2.
    }
    out
}

#[test]
fn explicit_minor_in_verified_gp5_reports_the_opening_key_once() {
    for version in [false, true] {
        let major = standard_gp5(version, 0);
        let minor = standard_gp5(version, 1);
        assert_eq!(major.iter().zip(&minor).filter(|(a, b)| a != b).count(), 1);
        check_minor_twin(
            worker("major.gp5", &major),
            SourceFormat::Gp5,
            None,
            &[1, 1],
        );
        check_minor_twin(
            worker("minor.gp5", &minor),
            SourceFormat::Gp5,
            Some(1),
            &[1, 1],
        );
        let invalid = worker("invalid-key.gp5", &standard_gp5(version, 2));
        assert!(!invalid.report.editable, "{:?}", invalid.report);
        assert!(
            invalid
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == "gpProfile")
        );
    }
}

#[test]
fn explicit_minor_in_verified_gp6_keeps_written_pitch_and_key() {
    for (mode, first) in [("Major", None), ("Minor", Some(1))] {
        let source = GP6
            .replace("<AccidentalCount>0", "<AccidentalCount>1")
            .replace("<Mode>Major", &format!("<Mode>{mode}"));
        let disk = filesystem(&[("score.gpif", source.as_bytes())]);
        for bytes in [&disk, &compressed(&disk, &[])] {
            check_minor_twin(
                worker("exercise.gpx", bytes),
                SourceFormat::Gp6,
                first,
                &[1],
            );
        }
    }
}

fn three_bar_gpif(version: &str, middle_mode: &str) -> String {
    let source = gpif(GUITAR);
    let source = if version.is_empty() {
        source
    } else {
        source.replacen(
            "<GPIF>",
            &format!("<GPIF><GPVersion>{version}</GPVersion>"),
            1,
        )
    };
    let extra_masters = format!(
        "<MasterBar><Key><AccidentalCount>-2</AccidentalCount><Mode>{middle_mode}</Mode></Key><Time>4/4</Time><Bars>1</Bars></MasterBar><MasterBar><Key><AccidentalCount>3</AccidentalCount><Mode>Major</Mode></Key><Time>4/4</Time><Bars>2</Bars></MasterBar>"
    );
    source
        .replace("</MasterBars>", &format!("{extra_masters}</MasterBars>"))
        .replace("</Bar></Bars>", r#"</Bar><Bar id="1"><Clef>G2</Clef><Voices>1 -1 -1 -1</Voices></Bar><Bar id="2"><Clef>G2</Clef><Voices>2 -1 -1 -1</Voices></Bar></Bars>"#)
        .replace("</Voice></Voices>", r#"</Voice><Voice id="1"><Beats>0 1 2 3</Beats></Voice><Voice id="2"><Beats>0 1 2 3</Beats></Voice></Voices>"#)
}

#[test]
fn explicit_minor_in_ordinary_identified_gpif_stays_at_its_written_measure() {
    for (version, format) in [("7.2", SourceFormat::Gp7), ("8.1.4", SourceFormat::Gp8)] {
        for (mode, first) in [("Major", None), ("Minor", Some(2))] {
            let source = three_bar_gpif(version, mode);
            check_minor_twin(
                worker("exercise.gp", &archive(&source)),
                format,
                first,
                &[1, -2, 3],
            );
        }
        let source = three_bar_gpif(version, "Dorian");
        let refused = worker("unsupported-mode.gp", &archive(&source));
        assert!(!refused.report.editable && refused.project.is_none());
        assert_eq!(refused.report.diagnostics[0].code, "gpKey");
    }

    let major = worker("unattributed.gp", &archive(&three_bar_gpif("", "Major")));
    assert!(major.report.editable, "{:?}", major.report);
    let minor = worker("unattributed.gp", &archive(&three_bar_gpif("", "Minor")));
    assert!(!minor.report.editable);
    assert!(
        minor
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "keyMode" && issue.review_only_cause)
    );
}

#[test]
fn explicit_minor_in_gpif_does_not_authorize_an_unknown_midi_setting() {
    for mode in ["Major", "Minor"] {
        let source = three_bar_gpif("7.2", mode).replace(
            "</GeneralMidi>",
            "<UnknownRouting>1</UnknownRouting></GeneralMidi>",
        );
        let result = worker("unverified-routing.gp", &archive(&source));
        assert!(!result.report.editable, "{mode}: {:?}", result.report);
        let issue = result
            .report
            .diagnostics
            .iter()
            .find(|issue| issue.code == "gpProfile" && issue.message.contains("MIDI settings"))
            .unwrap();
        assert_eq!(
            issue.location,
            Some(Location {
                part: 1,
                ..Location::default()
            })
        );
    }
}

#[test]
fn explicit_minor_does_not_open_specialized_gp_profiles() {
    const ROOT_CASES: &[(&[u8], &str)] = &[
        (
            include_bytes!("../../../../tests/fixtures/import/dynamics/explicit-levels.gp"),
            "gpChangingDynamics",
        ),
        (
            include_bytes!("../../../../tests/fixtures/import/paired/gp7-with-rest.gp"),
            "gpPairedVoices",
        ),
        (
            include_bytes!("../../../../tests/fixtures/import/beat-annotations/text.gp"),
            "gpBeatText",
        ),
        (
            include_bytes!("../../../../tests/fixtures/import/vibrato/mixed-reused.gp"),
            "gpWrittenVibrato",
        ),
    ];
    for &(bytes, capability) in ROOT_CASES {
        let major = worker("major.gp", bytes);
        assert!(major.report.editable, "{capability}: {:?}", major.report);
        assert!(
            major
                .report
                .capabilities
                .iter()
                .any(|name| name == capability),
            "{:?}",
            major.report
        );
        let source = gpif(bytes);
        assert!(source.contains("<Mode>Major</Mode>"));
        let minor = archive(&source.replacen("<Mode>Major</Mode>", "<Mode>Minor</Mode>", 1));
        let result = worker("minor.gp", &minor);
        assert!(!result.report.editable, "{capability}: {:?}", result.report);
        assert!(
            !result
                .report
                .capabilities
                .iter()
                .any(|name| name == capability),
            "{:?}",
            result.report
        );
        assert!(
            !result
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == "keyMode" && !issue.review_only_cause),
            "{:?}",
            result.report
        );
    }
}

fn assert_uninstallable_minor(name: &str, data: &[u8], code: &str, location: Location) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use librecompose_desktop_session::Host;
    use serde_json::{Value as Json, json};
    use std::{
        thread,
        time::{Duration, Instant},
    };

    let mut host = Host::default();
    let call = |host: &mut Host, request: Json| -> Json {
        serde_json::from_str(&host.answer(&request.to_string())).unwrap()
    };
    let view = json!({"first":1,"count":1,"step":{"base":"quarter","dots":0,"tuplet":null},"staff":null,"voice":1,"caret":null});
    let original = call(
        &mut host,
        json!({"call":"open","score":"guitar","page":view}),
    )["ok"]
        .clone();
    assert!(original["score"]["session"].is_string(), "{original}");
    let session = &original["score"]["session"];
    let reply = call(
        &mut host,
        json!({
            "call":"importStart","session":session,"generation":"1",
            "revision":original["score"]["revision"],"name":name,"size":data.len()
        }),
    );
    assert!(reply["error"].is_null(), "{reply}");
    let token = &reply["ok"]["token"];
    let chunk = call(
        &mut host,
        json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(data)}),
    );
    assert!(chunk["error"].is_null(), "{chunk}");
    let finish = call(&mut host, json!({"call":"importFinish","token":token}));
    assert!(finish["error"].is_null(), "{finish}");
    let end = Instant::now() + Duration::from_secs(12);
    let report = loop {
        let reply = call(&mut host, json!({"call":"importStatus","token":token}));
        let status = &reply["ok"];
        match status["state"].as_str() {
            Some("review") => break status["report"].clone(),
            Some("parsing") if Instant::now() < end => thread::sleep(Duration::from_millis(5)),
            _ => panic!("expected review for {name}: {reply}"),
        }
    };
    assert_eq!(report["editable"], false, "{name}: {report}");
    let cause = &report["diagnostics"][0];
    assert_eq!(cause["code"], code, "{name}: {report}");
    assert_eq!(cause["location"], serde_json::to_value(location).unwrap());
    assert!(
        cause["severity"] == "fatal" || cause["reviewOnlyCause"] == true,
        "{name}: {cause}"
    );
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|issue| issue["code"] != "keyMode" || issue["reviewOnlyCause"] == true),
        "{name}: {report}"
    );

    let accepted = call(
        &mut host,
        json!({
            "call":"importAccept","token":token,"operation":format!("{:032x}",1)
        }),
    );
    assert_eq!(
        accepted["error"]["reason"], "importNotEditable",
        "{accepted}"
    );
    assert_eq!(
        call(
            &mut host,
            json!({"call":"read","session":session,"page":view})
        )["ok"],
        original
    );
}

#[test]
fn unchecked_gpif_minor_declarations_cannot_be_installed() {
    for (version, format) in [("7.2", SourceFormat::Gp7), ("8.1.4", SourceFormat::Gp8)] {
        let major = three_bar_gpif(version, "Major");
        let minor = three_bar_gpif(version, "Minor");
        check_minor_twin(
            worker("major.gp", &archive(&major)),
            format,
            None,
            &[1, -2, 3],
        );
        let displayed = minor.replacen(
            "<Mode>Minor</Mode>",
            "<Mode>Minor</Mode><TransposeAs>Flats</TransposeAs>",
            1,
        );
        let supported = worker("minor.gp", &archive(&displayed));
        assert!(
            supported
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == "gpKeyDisplay")
        );
        check_minor_twin(supported, format, Some(2), &[1, -2, 3]);

        for (old, new) in [
            ("<Mode>Minor", "<Mode extra=\"unverified\">Minor"),
            (
                "<AccidentalCount>-2",
                "<AccidentalCount extra=\"unverified\">-2",
            ),
            (
                "<Key><AccidentalCount>-2",
                "<Key extra=\"unverified\"><AccidentalCount>-2",
            ),
        ] {
            let unchecked = minor.replacen(old, new, 1);
            assert_ne!(unchecked, minor);
            let unchanged_major_profile = unchecked.replace("Minor</Mode>", "Major</Mode>");
            check_minor_twin(
                worker("major.gp", &archive(&unchanged_major_profile)),
                format,
                None,
                &[1, -2, 3],
            );
            assert_uninstallable_minor(
                "unchecked-minor.gp",
                &archive(&unchecked),
                "keyMode",
                Location {
                    part: 1,
                    measure: 2,
                    ..Location::default()
                },
            );
        }
    }
}

fn package_mxl(source: &str) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, data) in [
        (
            "META-INF/container.xml",
            r#"<container><rootfiles><rootfile full-path="exercise.musicxml"/></rootfiles></container>"#,
        ),
        ("exercise.musicxml", source),
    ] {
        writer
            .start_file(path, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn unchecked_musicxml_minor_declarations_cannot_be_installed() {
    let major = include_str!("../../../../tests/fixtures/import/guitar.musicxml");
    let minor = major.replace("<mode>major", "<mode>minor");
    let scoped_minor = minor.replace("<key>", r#"<key number="1">"#);
    for score in [major, &minor, &scoped_minor] {
        let mxl = package_mxl(score);
        for (name, data) in [
            ("exercise.musicxml", score.as_bytes()),
            ("exercise.mxl", mxl.as_slice()),
        ] {
            let result = worker(name, data);
            assert!(result.report.editable, "{name}: {:?}", result.report);
            assert_eq!(result.report.losses, u32::from(score != major));
        }
    }
    for (old, new, blocker) in [
        ("<mode>", r#"<mode extra="unverified">"#, "keyMode"),
        ("<fifths>", r#"<fifths extra="unverified">"#, "keyMode"),
        (
            "<key>",
            r#"<key extra="unverified">"#,
            "unsupportedXmlAttribute",
        ),
    ] {
        let unchecked = minor.replacen(old, new, 1);
        assert_ne!(unchecked, minor);
        let mxl = package_mxl(&unchecked);
        let location = Location {
            part: 1,
            measure: 1,
            element: 1,
            ..Location::default()
        };
        assert_uninstallable_minor(
            "unchecked.musicxml",
            unchecked.as_bytes(),
            blocker,
            location,
        );
        assert_uninstallable_minor("unchecked.mxl", &mxl, blocker, location);
    }
}
