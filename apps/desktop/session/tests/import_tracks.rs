#![cfg(target_os = "linux")]

use std::collections::HashSet;
use std::fmt::Write as _;
use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};

use librecompose_desktop_session::import::{
    CANDIDATE_LIMIT, Candidate, Diagnostic, Prepared, SourceFormat,
};
use librecompose_project_core::{Alteration, Dynamic, Rational, Step};
use zip::write::SimpleFileOptions;

const DUO: &[u8] = include_bytes!("../../../../tests/fixtures/import/tracks/duo.gp");
const SCORE: &str = "Content/score.gpif";

fn gpif() -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(DUO)).unwrap();
    let mut xml = String::new();
    zip.by_name(SCORE)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn package(xml: &str) -> Vec<u8> {
    package_with_part_configuration(xml, None)
}

fn package_with_part_configuration(xml: &str, part_configuration: Option<&[u8]>) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let entries = [("VERSION", b"7.0".as_slice()), (SCORE, xml.as_bytes())];
    for (name, data) in entries
        .into_iter()
        .chain(part_configuration.map(|data| ("Content/PartConfiguration", data)))
    {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn worker(input: &[u8]) -> serde_json::Value {
    let mut child = Command::new("/usr/bin/prlimit")
        .args(["--as=1073741824", "--cpu=8", "--"])
        .arg(env!("CARGO_BIN_EXE_import-worker"))
        .arg("fixture.gp")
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
    serde_json::from_slice(&output).unwrap()
}

fn prepare(wire: serde_json::Value) -> Prepared {
    serde_json::from_value::<Candidate>(wire).unwrap().prepare()
}

fn parse(input: &[u8]) -> Prepared {
    prepare(worker(input))
}

#[test]
fn gp7_and_gp8_project_two_ordered_guitars_and_fresh_occurrences() {
    let gp7 = package(&gpif().replace("<GPVersion>8.1.4", "<GPVersion>7"));
    for (input, format, version) in [
        (gp7.as_slice(), SourceFormat::Gp7, "7"),
        (DUO, SourceFormat::Gp8, "8.1.4"),
    ] {
        let result = parse(input);
        assert!(result.report.editable, "{:?}", result.report);
        assert_eq!(result.report.source.format, format);
        assert_eq!(result.report.source.version.as_deref(), Some(version));
        assert!(
            result
                .report
                .capabilities
                .iter()
                .any(|name| name == "orderedGuitarParts")
        );
        assert!(
            !result
                .report
                .capabilities
                .iter()
                .any(|name| name == "singleGuitarStaffVoice")
        );
        let project = result.project.unwrap();
        assert_eq!(project.score().unwrap().parts().len(), 2);
        assert_eq!(project.playback_entries(), Some(3));
        assert_eq!(project.timeline().measures().len(), 1);
        assert!(project.timeline().written_tempos().is_empty());
        assert_eq!(result.associations.len(), 3);
        assert_eq!(
            result
                .associations
                .iter()
                .map(|association| {
                    let location = association.location;
                    (
                        location.part,
                        location.staff,
                        location.voice,
                        location.measure,
                        location.element,
                    )
                })
                .collect::<Vec<_>>(),
            [(1, 1, 1, 1, 1), (2, 1, 1, 1, 1), (2, 1, 1, 1, 2)]
        );
        let mut events = HashSet::new();
        let mut notes = HashSet::new();
        for association in &result.associations {
            assert!(notes.insert(association.note));
            assert!(events.insert(association.event.unwrap()));
        }
        for note in project.describe_notes() {
            assert!(notes.contains(&note.note));
            assert!(events.contains(&note.event));
            assert_eq!(note.midi(), Some(64));
            let (pitch, stop) = (note.written().unwrap(), note.fingering().unwrap());
            assert_eq!(
                (pitch.step(), pitch.alteration(), pitch.octave()),
                (Step::E, Alteration::Natural, 5)
            );
            assert_eq!((stop.string().get(), stop.fret().get()), (1, 0));
        }
    }
}

#[test]
fn part_view_omissions_are_disclosed_without_changing_music() {
    let xml = gpif();
    let known = [
        // The combined view and one separate view per guitar.
        0, 0, 0, 3, // Combined view, slash display on guitar 2.
        0, 0, 0, 0, 2, 3, 7, // Individual views, also with slash display on guitar 2.
        0, 0, 0, 0, 1, 3, 0, 0, 0, 0, 1, 7,
    ];
    let mut unknown = known.to_vec();
    unknown.push(b'x');

    let absent = parse(&package(&xml));
    let decoded = parse(&package_with_part_configuration(&xml, Some(&known)));
    let unrecognized = parse(&package_with_part_configuration(&xml, Some(&unknown)));
    for result in [&absent, &decoded, &unrecognized] {
        assert!(result.report.editable, "{:?}", result.report);
        assert_eq!(result.project, absent.project);
    }
    assert_eq!(absent.project.as_ref().unwrap().playback_entries(), Some(3));

    fn part_view_diagnostics(result: &Prepared) -> Vec<(&str, u16)> {
        result
            .report
            .diagnostics
            .iter()
            .filter(|item| matches!(item.code.as_str(), "gpSlashDisplay" | "gpPartConfiguration"))
            .map(|item| (item.code.as_str(), item.location.unwrap().part))
            .collect()
    }
    assert_eq!(part_view_diagnostics(&decoded), [("gpSlashDisplay", 2)]);
    assert_eq!(
        part_view_diagnostics(&unrecognized),
        [("gpPartConfiguration", 0)]
    );
    let omission = diagnostic(&unrecognized, "gpPartConfiguration");
    assert_eq!(omission.location, Some(Default::default()));
    assert!(omission.message.contains("slash notation"));
    assert!(part_view_diagnostics(&absent).is_empty());

    let unsupported = xml.replacen("<Program>24</Program>", "<Program>40</Program>", 1);
    let rejected = parse(&package_with_part_configuration(
        &unsupported,
        Some(&unknown),
    ));
    assert!(!rejected.report.editable);
    assert!(rejected.project.is_none());
    assert_eq!(
        diagnostic(&rejected, "gpInstrument").location.unwrap().part,
        2
    );
}

#[test]
fn unsupported_sibling_refuses_the_whole_duo() {
    let xml = gpif().replacen("<Program>24</Program>", "<Program>40</Program>", 1);
    let result = parse(&package(&xml));
    assert!(!result.report.editable);
    assert!(result.project.is_none());
    assert_eq!(
        diagnostic(&result, "gpInstrument").location.unwrap().part,
        2
    );
}

fn with_body(mut xml: String, container: &str, body: &str) -> String {
    let opening = format!("<{container}>");
    let closing = format!("</{container}>");
    let start = xml.rfind(&opening).unwrap() + opening.len();
    let end = start + xml[start..].find(&closing).unwrap();
    xml.replace_range(start..end, body);
    xml
}

fn grid(parts: usize, measures: usize, repeated_rest: bool) -> String {
    let xml = gpif();
    let part_ids = [9, 3, 14, 1, 5, 27, 42, 26, 82];
    let track_start = xml.find("<Track id=\"9\">").unwrap();
    let track_end = track_start + xml[track_start..].find("</Track>").unwrap() + "</Track>".len();
    let mut tracks = String::new();
    let mut bars = String::new();
    let mut master_bars = String::new();
    let mut voices = String::new();
    let ids = (0..parts)
        .map(|index| part_ids[index].to_string())
        .collect::<Vec<_>>()
        .join(" ");
    for index in (0..parts).rev() {
        tracks.push_str(&xml[track_start..track_end].replacen(
            "id=\"9\"",
            &format!("id=\"{}\"", part_ids[index]),
            1,
        ));
    }
    let rest_refs = ["1"; 128].join(" ");
    for measure in 0..measures {
        let mut bar_ids = Vec::new();
        for part in 0..parts {
            let id = 10 + measure * parts + part;
            bar_ids.push(id.to_string());
            write!(
                &mut bars,
                "<Bar id=\"{id}\"><Clef>G2</Clef><Voices>{id} -1 -1 -1</Voices></Bar>"
            )
            .unwrap();
            let refs = if repeated_rest {
                &rest_refs
            } else if part % 2 == 0 {
                "0 1 2 3"
            } else {
                "0 0 2 3"
            };
            write!(
                &mut voices,
                "<Voice id=\"{id}\"><Beats>{refs}</Beats></Voice>"
            )
            .unwrap();
        }
        let refs = bar_ids.join(" ");
        write!(
            &mut master_bars,
            "<MasterBar><Key><AccidentalCount>1</AccidentalCount><Mode>Major</Mode></Key><Time>4/4</Time><Bars>{refs}</Bars></MasterBar>"
        )
        .unwrap();
    }
    let xml = xml.replace("<Tracks>9 3</Tracks>", &format!("<Tracks>{ids}</Tracks>"));
    let xml = with_body(xml, "Tracks", &tracks);
    let xml = with_body(xml, "Bars", &bars);
    let xml = with_body(xml, "Voices", &voices);
    let xml = with_body(xml, "MasterBars", &master_bars);
    if repeated_rest {
        let xml = with_body(xml, "Notes", "");
        let xml = with_body(xml, "Beats", "<Beat id=\"1\"><Rhythm ref=\"0\" /></Beat>");
        return xml.replace(
            "<NoteValue>Quarter</NoteValue>",
            "<NoteValue>128th</NoteValue>",
        );
    }
    xml
}

fn diagnostic<'a>(result: &'a Prepared, code: &str) -> &'a Diagnostic {
    result
        .report
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == code)
        .unwrap_or_else(|| panic!("expected {code}, got {:?}", result.report))
}

#[test]
fn the_shared_grid_and_track_count_cover_the_supported_range() {
    for (parts, measures) in [(3, 1), (8, 1), (2, 20)] {
        let result = parse(&package(&grid(parts, measures, false)));
        assert!(result.report.editable, "{:?}", result.report);
        let project = result.project.unwrap();
        assert_eq!(project.score().unwrap().parts().len(), parts);
        assert_eq!(project.timeline().measures().len(), measures);
        assert_eq!(result.associations.len(), measures * (parts + parts / 2));
        let mut ids = HashSet::new();
        for association in &result.associations {
            assert!(ids.insert(association.note));
            assert!(usize::from(association.location.part) <= parts);
            assert!(usize::from(association.location.measure) <= measures);
            assert_eq!(association.location.staff, 1);
            assert_eq!(association.location.voice, 1);
        }
        let last = result.associations.last().unwrap().location;
        assert_eq!(
            (usize::from(last.part), usize::from(last.measure)),
            (parts, measures)
        );
    }
    let result = parse(&package(&grid(9, 1, false)));
    assert!(result.project.is_none());
    assert!(!result.report.editable);
    diagnostic(&result, "gpTrack");
}

#[test]
fn edition_and_master_grid_controls_refuse_the_whole_file() {
    let xml = gpif();
    for (changed, code) in [
        (xml.replace("<GPVersion>8.1.4</GPVersion>", ""), "gpTrack"),
        (xml.replace("<GPVersion>8.1.4</GPVersion>", "<Encoding><EncodingDescription>GP8</EncodingDescription></Encoding>"), "gpVersion"),
        (xml.replace("<GPVersion>8.1.4</GPVersion>", "<GPVersion>8.1.4</GPVersion><Encoding><EncodingDescription>GP7</EncodingDescription></Encoding>"), "gpVersionConflict"),
        (xml.replace("<Bars>10 11</Bars>", "<Bars>10</Bars>"), "gpStructure"),
        (xml.replace("<Bars>10 11</Bars>", "<Bars>10 10</Bars>"), "gpBarReuse"),
    ] {
        let result = parse(&package(&changed));
        assert!(result.project.is_none());
        assert!(!result.report.editable);
        diagnostic(&result, code);
    }
}

fn automation(bar: u16, position: &str, bpm: u16) -> String {
    format!(
        "<Automation><Type>Tempo</Type><Linear>false</Linear><Bar>{bar}</Bar><Position>{position}</Position><Visible>true</Visible><Value>{bpm} 2</Value></Automation>"
    )
}

fn with_tempos(xml: &str, marks: &str) -> String {
    xml.replace(
        "</MasterTrack>",
        &format!("<Automations>{marks}</Automations></MasterTrack>"),
    )
}

#[test]
fn dynamics_and_nonuniform_beats_remain_local_and_tempo_is_authored_once() {
    let xml = with_body(
        gpif(),
        "Voices",
        r#"<Voice id="10"><Beats>0 1 1 1</Beats></Voice><Voice id="11"><Beats>2 2 3</Beats></Voice>"#,
    );
    let xml = with_body(
        xml,
        "Beats",
        r#"<Beat id="0"><Rhythm ref="0"/><Notes>0</Notes><Dynamic>F</Dynamic></Beat>
        <Beat id="1"><Rhythm ref="0"/></Beat>
        <Beat id="2"><Rhythm ref="1"/><Notes>0</Notes><Dynamic>PP</Dynamic></Beat>
        <Beat id="3"><Rhythm ref="2"/></Beat>"#,
    );
    let xml = with_body(
        xml,
        "Rhythms",
        r#"<Rhythm id="0"><NoteValue>Quarter</NoteValue></Rhythm>
        <Rhythm id="1"><NoteValue>Eighth</NoteValue></Rhythm>
        <Rhythm id="2"><NoteValue>Half</NoteValue><AugmentationDot count="1"/></Rhythm>"#,
    );
    let xml = with_tempos(&xml, &automation(0, "0", 96));
    let wire = worker(&package(&xml));
    assert_eq!(wire["score"]["tempos"].as_array().unwrap().len(), 1);
    assert_eq!(wire["gp_qualification"]["opening_quarter_bpm"], 96);
    assert_eq!(
        wire["gp_qualification"]["dynamics"],
        serde_json::json!(["F", 1])
    );
    assert_eq!(
        wire["gp_qualification"]["additional_dynamics"],
        serde_json::json!([["Pp", 2]])
    );
    let result = prepare(wire);
    assert!(result.report.editable, "{:?}\n{xml}", result.report);
    let conductor = diagnostic(&result, "gpTempoAppearance").location.unwrap();
    assert_eq!((conductor.part, conductor.measure), (0, 1));
    let dynamics_parts = result
        .report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "gpDynamicsAppearance")
        .map(|diagnostic| diagnostic.location.unwrap().part)
        .collect::<Vec<_>>();
    assert_eq!(dynamics_parts, [1, 2]);
    let project = result.project.unwrap();
    assert!(project.timeline().written_tempos().is_empty());
    assert_eq!(
        project.timeline().tempo().changes()[0]
            .mark()
            .quarters_per_minute(),
        Rational::new(96, 1).unwrap()
    );
    let parts = project.score().unwrap().parts();
    let dynamics = |part: usize| {
        parts[part].staves()[0]
            .dynamics()
            .iter()
            .map(|mark| mark.dynamic())
            .collect::<Vec<_>>()
    };
    assert_eq!(dynamics(0), [Dynamic::F]);
    assert_eq!(dynamics(1), [Dynamic::Pp, Dynamic::Pp]);
    assert_eq!(
        project
            .describe_notes()
            .map(|note| (note.position.offset().value(), note.length.value()))
            .collect::<Vec<_>>(),
        [
            (Rational::ZERO, Rational::new(1, 1).unwrap()),
            (Rational::ZERO, Rational::new(1, 2).unwrap()),
            (Rational::new(1, 2).unwrap(), Rational::new(1, 2).unwrap())
        ]
    );
    let wire = worker(&package(&xml.replace("<Dynamic>PP</Dynamic>", "")));
    assert_eq!(
        wire["gp_qualification"]["additional_dynamics"],
        serde_json::json!([null])
    );
    assert!(prepare(wire).report.editable);
    let result = parse(&package(&with_tempos(
        &gpif(),
        &(automation(0, "0", 96) + &automation(0, "0.5", 120)),
    )));
    assert!(!result.report.editable);
    assert!(result.project.is_none());
    diagnostic(&result, "gpTempo");
}

#[test]
fn inner_definitions_do_not_reset_the_combined_source_budget() {
    // Every 4/4 bar is filled with 128 written thirty-second-of-a-quarter rests.
    // The eight individually in-range tracks jointly expand beyond 65,536 beats.
    let result = parse(&package(&grid(8, 65, true)));
    assert!(!result.report.editable);
    assert!(result.project.is_none());
    diagnostic(&result, "gpProjectionLimit");
}

#[test]
fn source_conflicts_on_the_second_guitar_keep_their_own_beat() {
    let xml = gpif().replace("<Beats>0 0 2 3</Beats>", "<Beats>0 4 2 3</Beats>");
    let note_start = xml.find("<Note id=\"0\">").unwrap();
    let note_end = xml.find("</Notes>\n  <Rhythms>").unwrap();
    let conflict = xml[note_start..note_end]
        .replace("<Note id=\"0\">", "<Note id=\"1\">")
        .replace("<Number>64</Number>", "<Number>65</Number>");
    let mut xml = xml;
    xml.insert_str(note_end, &conflict);
    let xml = xml.replacen(
        "</Beats>\n  <Notes>",
        "<Beat id=\"4\"><Rhythm ref=\"0\"/><Notes>1</Notes></Beat></Beats>\n  <Notes>",
        1,
    );
    let result = parse(&package(&xml));
    assert!(result.project.is_none());
    let location = diagnostic(&result, "gpFingeringConflict").location.unwrap();
    assert_eq!(
        (location.part, location.measure, location.element),
        (2, 1, 2)
    );
}
