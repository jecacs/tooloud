#![cfg(target_os = "linux")]

use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};

use librecompose_desktop_session::import::{
    CANDIDATE_LIMIT, Candidate, Location, Prepared, SourceFormat,
};
use librecompose_project_core::{Alteration, Dynamic, Rational, Step};
use zip::write::SimpleFileOptions;

const GUITAR: &[u8] = include_bytes!("../../../../tests/fixtures/import/s1-guitar-synthetic.gp");
const TEMPO: &[u8] =
    include_bytes!("../../../../tests/fixtures/import/s1-guitar-synthetic-tempo.gp");
const DYNAMIC: &[u8] =
    include_bytes!("../../../../tests/fixtures/import/s1-guitar-synthetic-dynamic.gp");
const SCORE_PATH: &str = "Content/score.gpif";

fn parse(name: &str, input: &[u8]) -> Prepared {
    let mut child = Command::new("/usr/bin/prlimit")
        .args(["--as=1073741824", "--cpu=8", "--"])
        .arg(env!("CARGO_BIN_EXE_import-worker"))
        .arg(name)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let mut output = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .take(CANDIDATE_LIMIT as u64 + 1)
        .read_to_end(&mut output)
        .unwrap();
    assert!(child.wait().unwrap().success());
    assert!(output.len() <= CANDIDATE_LIMIT);
    serde_json::from_slice::<Candidate>(&output)
        .unwrap()
        .prepare()
}

fn assert_opening_beat(parsed: &Prepared) {
    assert_eq!(parsed.associations.len(), 1);
    assert_eq!(
        parsed.associations[0].location,
        Location {
            part: 1,
            staff: 1,
            voice: 1,
            measure: 1,
            element: 1,
        }
    );
    let capabilities = &parsed.report.capabilities;
    assert!(
        capabilities
            .iter()
            .any(|name| name == "singleGuitarStaffVoice")
    );
    assert!(capabilities.iter().any(|name| name == "writtenDynamics"));
    assert!(!capabilities.iter().any(|name| name == "ordinaryTies"));
}

fn gpif(input: &[u8]) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(input)).unwrap();
    let mut xml = String::new();
    archive
        .by_name(SCORE_PATH)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn compressed(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for &(path, bytes) in entries {
        zip.start_file(path, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn edited_source(edit: impl FnOnce(String) -> String) -> Vec<u8> {
    let changed = edit(gpif(GUITAR));
    compressed(&[("VERSION", b"7.0"), (SCORE_PATH, changed.as_bytes())])
}

fn refused(input: &[u8], code: &str) {
    let result = parse("claimed.gp", input);
    assert!(result.project.is_none(), "{:?}", result.report);
    assert!(!result.report.editable);
    assert!(
        result
            .report
            .diagnostics
            .iter()
            .any(|message| message.code == code),
        "{:?}",
        result.report.diagnostics
    );
}

#[test]
fn synthetic_gpif_preserves_the_original_s1_guitar_note() {
    let source = gpif(GUITAR);
    for marker in [
        "Dynamic",
        "Automation",
        "GraceNotes",
        "Repeat",
        "Tie",
        "Directions",
    ] {
        assert!(!source.contains(&format!("<{marker}")));
    }
    let parsed = parse("s1-guitar-synthetic.gp", GUITAR);
    assert_eq!(parsed.report.source.format, SourceFormat::GpFamily);
    assert_eq!(parsed.report.source.version, None);
    assert!(parsed.report.editable, "{:?}", parsed.report.diagnostics);
    assert_opening_beat(&parsed);
    let project = parsed.project.unwrap();
    let notes: Vec<_> = project.describe_notes().collect();
    assert_eq!(notes.len(), 1);
    assert_eq!(project.playback_entries(), Some(1));
    let written = notes[0].written().unwrap();
    assert_eq!(
        (written.step(), written.alteration(), written.octave()),
        (Step::E, Alteration::Natural, 5)
    );
    assert_eq!(notes[0].midi(), Some(64));
    let stop = notes[0].fingering().unwrap();
    assert_eq!((stop.string().get(), stop.fret().get()), (1, 0));
    assert_eq!(notes[0].note, parsed.associations[0].note);
    assert_eq!(Some(notes[0].event), parsed.associations[0].event);
    assert!(project.timeline().written_tempos().is_empty());
    assert!(
        project.score().unwrap().parts()[0].staves()[0]
            .dynamics()
            .is_empty()
    );
}

#[test]
fn encoded_tempo_and_dynamic_survive_but_block_installation() {
    let parsed = parse("tempo.gp", TEMPO);
    assert_eq!(parsed.report.fatal, 0, "{:?}", parsed.report.diagnostics);
    assert!(!parsed.report.editable);
    assert_opening_beat(&parsed);
    let project = parsed.project.unwrap();
    let tempos = project.timeline().written_tempos();
    assert_eq!(tempos.len(), 1);
    assert_eq!(
        tempos[0].mark().quarters_per_minute(),
        Rational::new(90, 1).unwrap()
    );
    assert_eq!(tempos[0].position().offset().value(), Rational::ZERO);

    let parsed = parse("dynamic.gp", DYNAMIC);
    assert_eq!(parsed.report.fatal, 0, "{:?}", parsed.report.diagnostics);
    assert!(!parsed.report.editable);
    assert_opening_beat(&parsed);
    let project = parsed.project.unwrap();
    let dynamics = project.score().unwrap().parts()[0].staves()[0].dynamics();
    assert_eq!(dynamics.len(), 1);
    assert_eq!(dynamics[0].dynamic(), Dynamic::F);
}

#[test]
fn format_and_payload_ambiguity_stop_before_reader_selection() {
    let xml = gpif(GUITAR);
    refused(
        &compressed(&[
            ("VERSION", b"7.0"),
            (SCORE_PATH, xml.as_bytes()),
            ("META-INF/container.xml", b"<container/>"),
        ]),
        "gpPayloadConflict",
    );
    refused(b"<score-partwise version=\"4.0\"/>", "gpFormat");
    refused(
        &edited_source(|xml| xml.replace("<GPIF>", "<GPIF xmlns=\"urn:foreign\">")),
        "unsupportedXmlNamespace",
    );
    refused(
        &compressed(&[("VERSION", b"7.0"), ("other/score.gpif", xml.as_bytes())]),
        "gpPayloadConflict",
    );
    for basename in [
        "score.gpif",
        "BinaryStylesheet",
        "PartConfiguration",
        "LayoutConfiguration",
    ] {
        let conflict = format!("another/{basename}");
        refused(
            &compressed(&[
                ("VERSION", b"7.0"),
                (SCORE_PATH, xml.as_bytes()),
                (&conflict, b"untrusted"),
            ]),
            "gpPayloadConflict",
        );
    }
    refused(
        &edited_source(|xml| {
            xml.replace("<GPIF>", "<other>")
                .replace("</GPIF>", "</other>")
        }),
        "gpPayload",
    );
    refused(
        &edited_source(|xml| {
            xml.replace("<GPIF>", "<GPIF><GPVersion>7</GPVersion><Encoding><EncodingDescription>GP8</EncodingDescription></Encoding>")
        }),
        "gpVersionConflict",
    );
}

#[test]
fn projected_reader_defaults_cannot_erase_or_change_source_content() {
    refused(
        &edited_source(|xml| xml.replace("<Number>64</Number>", "<Number>65</Number>")),
        "gpFingeringConflict",
    );
    refused(
        &edited_source(|xml| xml.replace("<Octave>6</Octave>", "<Octave>5</Octave>")),
        "gpPitchConflict",
    );
    refused(
        &edited_source(|xml| {
            xml.replace("<Time>4/4</Time>", "<Time>4/4</Time><Repeat end=\"true\"/>")
        }),
        "gpRepeat",
    );
    refused(
        &edited_source(|xml| {
            xml.replace(
                "<Program>24</Program>",
                "<Program>24</Program><Program>25</Program>",
            )
        }),
        "gpStructure",
    );
    refused(
        &edited_source(|xml| {
            xml.replace(
                "<Pitches>40 45 50 55 59 64</Pitches>",
                "<Pitches>40 45 50 55 59</Pitches>",
            )
        }),
        "invalidTuning",
    );
    let parsed = parse(
        "effects.gp",
        &edited_source(|xml| {
            xml.replace(
                "<Rhythm ref=\"0\" />",
                "<Rhythm ref=\"0\" /><FreeText>Unsupported marking</FreeText>",
            )
        }),
    );
    assert!(!parsed.report.editable);
    assert!(
        parsed
            .report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "gpProfile")
    );
}

#[test]
fn gpif_capo_applies_once_to_the_original_high_string() {
    let input = edited_source(|xml| {
        xml.replace("CapoFret\"><Fret>0", "CapoFret\"><Fret>2")
            .replace("<Number>64</Number>", "<Number>66</Number>")
            .replace(
                "<Step>E</Step><Accidental />",
                "<Step>F</Step><Accidental>#</Accidental>",
            )
    });
    let parsed = parse("capo.gp", &input);
    assert_eq!(parsed.report.fatal, 0, "{:?}", parsed.report.diagnostics);
    assert!(!parsed.report.editable);
    let project = parsed.project.unwrap();
    let note = project.describe_notes().next().unwrap();
    let written = note.written().unwrap();
    let stop = note.fingering().unwrap();
    assert_eq!(
        (written.step(), written.alteration(), written.octave()),
        (Step::F, Alteration::Sharp, 5)
    );
    assert_eq!(
        (stop.string().get(), stop.fret().get(), note.midi()),
        (1, 0, Some(66))
    );
}

#[test]
fn a_later_gp_note_and_its_refusal_use_the_source_beat_ordinal() {
    let move_note = |xml: String| {
        xml.replace("<Notes>0</Notes>", "").replace(
            "<Beat id=\"2\"><Rhythm ref=\"0\" /></Beat>",
            "<Beat id=\"2\"><Rhythm ref=\"0\" /><Notes>0</Notes></Beat>",
        )
    };
    let parsed = parse("later.gp", &edited_source(move_note));
    assert!(parsed.report.editable, "{:?}", parsed.report.diagnostics);
    assert_eq!(parsed.associations.len(), 1);
    assert_eq!(parsed.associations[0].location.element, 3);

    let conflicting =
        edited_source(|xml| move_note(xml).replace("<Number>64</Number>", "<Number>65</Number>"));
    let parsed = parse("later.gp", &conflicting);
    let diagnostic = parsed
        .report
        .diagnostics
        .iter()
        .find(|item| item.code == "gpFingeringConflict")
        .unwrap();
    assert_eq!(
        diagnostic.location,
        Some(Location {
            part: 1,
            staff: 1,
            voice: 1,
            measure: 1,
            element: 3
        })
    );
}
