#![cfg(target_os = "linux")]

use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::{
    Host,
    import::{
        CANDIDATE_LIMIT, Candidate, Diagnostic, Location, Prepared, Severity, SourceFormat,
        archive::Archive, parse_xml_or_mxl,
    },
};
use librecompose_project_core::{Alteration, Dynamic, NoteValue, Rational, Step, WrittenValue};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

// The repository's original single open E quarter and three explicit rests.
const GUITAR: &[u8] = include_bytes!("../../../../tests/fixtures/import/s1-guitar-synthetic.gp");
const TEMPO: &[u8] =
    include_bytes!("../../../../tests/fixtures/import/s1-guitar-synthetic-tempo.gp");
const SCORE: &str = "Content/score.gpif";
const CONTAINER: &[u8] =
    b"<container><rootfiles><rootfile full-path='score.xml'/></rootfiles></container>";
const LABEL: &str = "<Chord>0</Chord>";
const DIAGRAM: &str = r#"<Property name="DiagramCollection"><Items>
    <Item id="0" name="Open E example"><Diagram stringCount="6" baseFret="0" fretCount="5">
    <Fret string="5" fret="0"/></Diagram></Item></Items></Property>"#;
const DYNAMIC: &str = "<Dynamic>F</Dynamic>";
const GP8_ENCODING: &str = "<Encoding><EncodingDescription>GP8</EncodingDescription></Encoding>";
const INACTIVE_LAYOUT: &str = "<Score><MultiVoice>0</MultiVoice></Score>";
const ELECTRIC_SET: &str = r#"<InstrumentSet><Name>Electric Guitar</Name>
    <Type>electricGuitar</Type><LineCount>5</LineCount>
    <Elements><Element><Name>Pitched</Name><Type>pitched</Type><SoundbankName/>
    <Articulations><Articulation><Name/><StaffLine>0</StaffLine>
    <Noteheads>noteheadBlack noteheadHalf noteheadWhole</Noteheads>
    <TechniquePlacement>outside</TechniquePlacement><TechniqueSymbol/><InputMidiNumbers/>
    <OutputRSESound/><OutputMidiNumber>0</OutputMidiNumber></Articulation></Articulations>
    </Element></Elements></InstrumentSet>"#;
const OVERDRIVE_SOUND: &str = r#"<Sound><Name>Factory practice tone</Name><Label>Practice</Label>
    <Path>Stringed/Electric Guitars/Overdrive Guitar</Path><Role>Factory</Role>
    <MIDI><Program>29</Program><MSB>0</MSB><LSB>0</LSB></MIDI>
    <RSE><SoundbankPatch>Strat-Guitar</SoundbankPatch><Pickups><OverloudPosition>4</OverloudPosition>
    <Tones>1 1</Tones><Volumes>1 1</Volumes></Pickups><ElementsSettings/>
    <EffectChain>
    <Effect id="E03_OverdriveScreamer"><Parameters>0.22 0.41 0.19</Parameters></Effect>
    <Effect id="A05_StackBritishVintage"><Parameters>1 0.75 0.5 0.25 0</Parameters></Effect>
    <Effect id="E30_EqGEq"><Parameters>0.1 0.2 0.3 0.4 0.5 0.6 0.7 0.8</Parameters></Effect>
    </EffectChain></RSE></Sound>"#;
const OPENING_SOUND: &str = r#"<Automations><Automation><Type>Sound</Type><Bar>0</Bar>
    <Position>0</Position><Linear>false</Linear>
    <Value><![CDATA[Stringed/Electric Guitars/Overdrive Guitar;Factory practice tone;Factory]]></Value>
    </Automation></Automations>"#;

fn overdrive(version: &str) -> String {
    source(GUITAR, version)
        .replace("<Program>24</Program>", "<Program>29</Program>")
        .replace(
            "</Track>",
            &format!("{ELECTRIC_SET}<Sounds>{OVERDRIVE_SOUND}</Sounds></Track>"),
        )
}

fn source(input: &[u8], version: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(input)).unwrap();
    let mut xml = String::new();
    zip.by_name(SCORE)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    if version.is_empty() {
        return xml;
    }
    xml.replacen(
        "<GPIF>",
        &format!("<GPIF><GPVersion>{version}</GPVersion>"),
        1,
    )
}

fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new_stream(Vec::new());
    for &(path, bytes) in entries {
        zip.start_file(
            path,
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn package(xml: &str) -> Vec<u8> {
    archive(&[("VERSION", b"7.0"), (SCORE, xml.as_bytes())])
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

fn prepared(wire: serde_json::Value) -> Prepared {
    serde_json::from_value::<Candidate>(wire).unwrap().prepare()
}

fn report_has(result: &Prepared, code: &str) {
    assert!(
        result
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == code),
        "Expected {code}, got {:?}",
        result.report.diagnostics
    );
}

fn assert_review_only(xml: &str, code: &str, location: Option<Location>) {
    let wire = worker(&package(xml));
    assert!(wire["score"].is_object(), "{}", wire["report"]);
    assert_eq!(wire["report"]["fatal"], 0, "{}", wire["report"]);
    assert_eq!(wire["report"]["editable"], false, "{}", wire["report"]);
    let result = prepared(wire);
    assert!(!result.report.editable, "{:?}", result.report);
    assert!(result.project.is_some());
    let cause = &result.report.diagnostics[0];
    assert!(cause.review_only_cause, "{:?}", result.report);
    assert_eq!(
        (cause.code.as_str(), cause.location),
        (code, location),
        "{cause:?}"
    );
}

fn assert_gp_refusal(xml: &str, code: &str, location: Location) -> Diagnostic {
    let wire = worker(&package(xml));
    assert!(wire["score"].is_null(), "{}", wire["report"]);
    let result = prepared(wire);
    assert!(!result.report.editable, "{:?}", result.report);
    assert_eq!(result.report.fatal, 1, "{:?}", result.report);
    assert!(result.project.is_none());
    let issue = result.report.diagnostics.into_iter().next().unwrap();
    assert_eq!(
        (issue.code.as_str(), issue.location),
        (code, Some(location)),
        "{issue:?}"
    );
    issue
}

#[test]
fn gp8_overdrive_keeps_written_score_and_discloses_static_omissions() {
    let plain = prepared(worker(GUITAR));
    assert!(plain.report.editable, "{:?}", plain.report);
    assert_eq!(plain.report.losses, 0, "{:?}", plain.report);
    assert!(plain.project.is_some());

    let xml = overdrive("8.1.5").replace("</GPIF>", &format!("{INACTIVE_LAYOUT}</GPIF>"));
    let wire = worker(&package(&xml));
    assert!(wire["score"].is_object(), "{}", wire["report"]);
    assert_eq!(wire["report"]["fatal"], 0, "{}", wire["report"]);
    assert_eq!(wire["report"]["editable"], true, "{}", wire["report"]);

    let result = prepared(wire);
    assert!(result.report.editable, "{:?}", result.report);
    assert_eq!(result.report.source.format, SourceFormat::Gp8);
    assert_eq!(result.report.source.version.as_deref(), Some("8.1.5"));
    for code in [
        "gpScoreLayout",
        "gpStaticSound",
        "gpMidiProgram",
        "gpSoundLabel",
    ] {
        report_has(&result, code);
    }

    let project = result.project.unwrap();
    let part = &project.score().unwrap().parts()[0];
    assert!(!part.instrument().fretted().unwrap().is_electric_guitar());
    let events = part.staves()[0].voices()[0].events();
    assert_eq!(events.len(), 4);
    let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
    for (index, event) in events.iter().enumerate() {
        assert_eq!(
            event.position().offset().value(),
            Rational::new(index as i64, 1).unwrap()
        );
        assert_eq!(event.written_value(), quarter);
        assert_eq!(event.is_rest(), index != 0);
    }
    let notes: Vec<_> = project.describe_notes().collect();
    let [note] = notes.as_slice() else {
        panic!("Expected one sounded note, got {notes:?}");
    };
    let written = note.written().unwrap();
    assert_eq!(
        (written.step(), written.alteration(), written.octave()),
        (Step::E, Alteration::Natural, 5)
    );
    assert_eq!(note.midi(), Some(64));
    let stop = note.fingering().unwrap();
    assert_eq!((stop.string().get(), stop.fret().get()), (1, 0));
    assert_eq!(note.note, result.associations[0].note);
}

#[test]
fn gp8_inactive_multivoice_layout_requires_an_explicit_version() {
    let plain = source(GUITAR, "8.1.5");
    let with_layout = |xml: &str, layout: &str| xml.replace("</GPIF>", &format!("{layout}</GPIF>"));
    let result = prepared(worker(&package(&with_layout(&plain, INACTIVE_LAYOUT))));
    assert!(result.report.editable, "{:?}", result.report);
    report_has(&result, "gpScoreLayout");

    for layout in [
        "<Score><MultiVoice>1</MultiVoice></Score>",
        "<Score><MultiVoice><Int>0</Int></MultiVoice></Score>",
        "<Score><MultiVoice active='true'>0</MultiVoice></Score>",
        "<Score><MultiVoice>0</MultiVoice><MultiVoice>0</MultiVoice></Score>",
        "<Score><MultiVoice>0</MultiVoice></Score><Score><MultiVoice>0</MultiVoice></Score>",
    ] {
        assert_review_only(&with_layout(&plain, layout), "gpProfile", None);
    }

    let implicit_gp8 = source(GUITAR, "").replace("<GPIF>", &format!("<GPIF>{GP8_ENCODING}"));
    for xml in [source(GUITAR, "7"), implicit_gp8, source(GUITAR, "")] {
        assert_review_only(&with_layout(&xml, INACTIVE_LAYOUT), "gpProfile", None);
    }
    for flag in ["<MultiVoice/>", "<MultiVoice>0&gt;</MultiVoice>"] {
        let gp7 = with_layout(&source(GUITAR, "7"), &format!("<Score>{flag}</Score>"));
        let result = prepared(worker(&package(&gp7)));
        assert!(result.report.editable, "{:?}", result.report);
        report_has(&result, "gpScoreLayout");
    }
}

#[test]
fn inactive_multivoice_without_opening_tempo_reports_that_prerequisite() {
    let plain = source(GUITAR, "8.1.5");
    let extra_voice = plain
        .replace("</GPIF>", &format!("{INACTIVE_LAYOUT}</GPIF>"))
        .replace("0 -1 -1 -1", "0 1 -1 -1")
        .replace(
            "</Voice></Voices>",
            "</Voice><Voice id='1'><Beats>1 0 2 3</Beats></Voice></Voices>",
        );
    assert_gp_refusal(
        &extra_voice,
        "gpTempo",
        Location {
            part: 1,
            staff: 1,
            measure: 1,
            ..Location::default()
        },
    );
}

#[test]
fn inactive_multivoice_with_supported_tempo_checks_the_actual_occupied_slots() {
    const PAIRED: &[u8] = include_bytes!("../../../../tests/fixtures/import/paired/two-voices.gp");
    let paired = source(PAIRED, "").replace("</GPIF>", &format!("{INACTIVE_LAYOUT}</GPIF>"));
    assert!(paired.contains("<Value>120 2</Value>"));
    let accepted = prepared(worker(&package(&paired)));
    assert!(accepted.report.editable, "{:?}", accepted.report);
    report_has(&accepted, "gpScoreLayout");
    assert!(
        accepted
            .report
            .capabilities
            .iter()
            .any(|name| name == "gpPairedVoices")
    );

    const SECOND_BAR: &str = "<Voices>2 3 -1 -1</Voices>";
    const ORIGINAL_SECOND_VOICE: &str = r#"<Voice id="3"><Beats>2 3 4 4 4</Beats></Voice>"#;
    assert_eq!(paired.matches(SECOND_BAR).count(), 1);
    assert_eq!(paired.matches(ORIGINAL_SECOND_VOICE).count(), 1);
    assert!(!paired.contains(r#"<Voice id="4">"#));
    assert!(!paired.contains(r#"<Beat id="5">"#));

    let with_rest_lane = paired
        .replacen(
            "</Voice></Voices>",
            r#"</Voice><Voice id="4"><Beats>5 5 5 5</Beats></Voice></Voices>"#,
            1,
        )
        .replacen(
            "</Beat></Beats>",
            r#"</Beat><Beat id="5"><Rhythm ref="3"/><Dynamic>MF</Dynamic></Beat></Beats>"#,
            1,
        );
    let second_slot = with_rest_lane
        .replacen(SECOND_BAR, "<Voices>2 4 -1 -1</Voices>", 1)
        .replacen(ORIGINAL_SECOND_VOICE, "", 1);
    let valid_rest_lane = prepared(worker(&package(&second_slot)));
    assert!(
        valid_rest_lane.report.editable,
        "{:?}",
        valid_rest_lane.report
    );
    assert!(
        valid_rest_lane
            .report
            .capabilities
            .iter()
            .any(|name| name == "gpPairedVoices")
    );

    let third_slot = with_rest_lane.replacen(SECOND_BAR, "<Voices>2 3 4 -1</Voices>", 1);
    let location = Location {
        part: 1,
        staff: 1,
        measure: 2,
        voice: 3,
        element: 0,
    };
    let issue = assert_gp_refusal(&third_slot, "gpVoice", location);
    assert_eq!(issue.severity, Severity::Fatal);
    assert_eq!(
        issue.message,
        "Paired GP guitars use voice slots 1 and 2. The staff bar has an additional voice."
    );

    let reused_second = paired
        .replacen(SECOND_BAR, "<Voices>2 1 -1 -1</Voices>", 1)
        .replacen(ORIGINAL_SECOND_VOICE, "", 1);
    let issue = assert_gp_refusal(
        &reused_second,
        "gpVoice",
        Location {
            voice: 2,
            ..location
        },
    );
    assert_eq!(issue.severity, Severity::Fatal);
    assert_eq!(
        issue.message,
        "A paired GP staff bar reuses a voice definition."
    );
}

#[test]
fn gp8_overdrive_requires_complete_matching_static_facts() {
    let track = Location {
        part: 1,
        ..Location::default()
    };
    let xml = overdrive("8.1.5");
    let opening = xml.replace("</Track>", &format!("{OPENING_SOUND}</Track>"));
    for source in [
        xml.clone(),
        opening.clone(),
        xml.replace("<Label>Practice</Label>", "")
            .replace("<ElementsSettings/>", ""),
    ] {
        let result = prepared(worker(&package(&source)));
        assert!(result.report.editable, "{:?}", result.report);
        for code in ["gpStaticSound", "gpMidiProgram", "gpSoundLabel"] {
            report_has(&result, code);
        }
        assert!(result.project.is_some());
    }

    let drive_effect =
        r#"<Effect id="E03_OverdriveScreamer"><Parameters>0.22 0.41 0.19</Parameters></Effect>"#;
    for (from, to) in [
        ("<GPVersion>8.1.5</GPVersion>", GP8_ENCODING),
        ("<GPVersion>8.1.5</GPVersion>", "<GPVersion>7</GPVersion>"),
        ("<GPVersion>8.1.5</GPVersion>", ""),
        ("<Type>electricGuitar</Type>", "<Type>steelGuitar</Type>"),
        (ELECTRIC_SET, ""),
        ("<Type>pitched</Type>", ""),
        ("<TechniqueSymbol/>", ""),
        ("<Name>Factory practice tone</Name>", "<Name/>"),
        ("<Name>Factory practice tone</Name>", ""),
        ("<Role>Factory</Role>", "<Role>User</Role>"),
        ("<Role>Factory</Role>", ""),
        ("Overdrive Guitar", "Clean Guitar"),
        ("Strat-Guitar", "D-Steel"),
        ("<Program>29</Program>", "<Program>28</Program>"),
        ("<MSB>0</MSB>", "<MSB>1</MSB>"),
        ("<MSB>0</MSB>", ""),
        ("<LSB>0</LSB>", ""),
        (
            "<OverloudPosition>4</OverloudPosition>",
            "<OverloudPosition>2</OverloudPosition>",
        ),
        ("<Tones>1 1</Tones>", ""),
        ("<Volumes>1 1</Volumes>", ""),
        ("<Volumes>1 1</Volumes>", "<Volumes>1 0.5</Volumes>"),
        (
            "<ElementsSettings/>",
            "<ElementsSettings><Other/></ElementsSettings>",
        ),
        ("<EffectChain>", "<EffectChain><Effect/>"),
        ("E03_OverdriveScreamer", "E04_Unknown"),
        ("E30_EqGEq", "E03_OverdriveScreamer"),
        ("0.22 0.41 0.19", "0.22 0.41"),
        ("0.22 0.41 0.19", "0.22 1.01 0.19"),
        ("0.22 0.41 0.19", "0.22 NaN 0.19"),
        (drive_effect, ""),
    ] {
        assert!(xml.contains(from), "{from}");
        assert_review_only(&xml.replace(from, to), "gpProfile", Some(track));
    }
    for source in [
        opening.replace(OPENING_SOUND, &format!("{OPENING_SOUND}{OPENING_SOUND}")),
        opening.replace(OPENING_SOUND, &format!("{OPENING_SOUND}<Automations/>")),
        xml.replace(ELECTRIC_SET, &format!("{ELECTRIC_SET}{ELECTRIC_SET}")),
        xml.replace(&format!("<Sounds>{OVERDRIVE_SOUND}</Sounds>"), ""),
        xml.replace("</Sounds>", &format!("{OVERDRIVE_SOUND}</Sounds>")),
        xml.replace(drive_effect, "")
            .replace("</EffectChain>", &format!("{drive_effect}</EffectChain>")),
        xml.replace("<EffectChain>", "<EffectsChain>")
            .replace("</EffectChain>", "</EffectsChain>"),
        opening.replace(";Factory practice tone;Factory", ";Other tone;Factory"),
        opening.replace("<Position>0</Position>", "<Position>0.5</Position>"),
    ] {
        assert_review_only(&source, "gpProfile", Some(track));
    }
    assert_gp_refusal(
        &xml.replace(
            "<GeneralMidi><Program>29</Program>",
            "<GeneralMidi><Program>24</Program>",
        ),
        "gpInstrument",
        track,
    );
}

#[test]
fn gp8_overdrive_cardinality_does_not_change_plain_midi_eligibility() {
    let plain = source(GUITAR, "8.1.5")
        .replace("<Program>24</Program>", "<Program>29</Program>")
        .replace(
            "</Track>",
            concat!(
                "<Sounds><Sound><MIDI><Program>29</Program></MIDI></Sound></Sounds>",
                "<Automations/><Automations/></Track>",
            ),
        );
    let result = prepared(worker(&package(&plain)));
    assert!(result.report.editable, "{:?}", result.report);
    report_has(&result, "gpMidiProgram");
    assert!(result.project.is_some());
}

#[test]
fn gp8_overdrive_does_not_authorize_unsupported_tuning_or_technique() {
    let xml = overdrive("8.1.5");
    let alternate = xml.replace("40 45 50 55 59 64", "38 45 50 55 59 64");
    let result = prepared(worker(&package(&alternate)));
    assert!(!result.report.editable, "{:?}", result.report);
    assert!(result.project.is_some());
    report_has(&result, "tuningDisplay");
    let slide = xml.replace(
        "</Properties></Note>",
        r#"<Property name="Slide"><Flags>1</Flags></Property></Properties></Note>"#,
    );
    assert_review_only(
        &slide,
        "gpSlide",
        Some(Location {
            part: 1,
            staff: 1,
            voice: 1,
            measure: 1,
            element: 1,
        }),
    );
}

fn checked_electric(tuning: &str, mask: &str) -> String {
    let high_string = tuning.split_whitespace().count() - 1;
    overdrive("8.1.5")
        .replace("40 45 50 55 59 64", tuning)
        .replace(
            "<String>5</String>",
            &format!("<String>{high_string}</String>"),
        )
        .replace(
            "</Properties></Staff>",
            &format!(
                concat!(
                    r#"<Property name="FretCount"><Number>24</Number></Property>"#,
                    r#"<Property name="PartialCapoFret"><Fret>0</Fret></Property>"#,
                    r#"<Property name="PartialCapoStringFlags"><Bitset>{}</Bitset></Property>"#,
                    "</Properties></Staff>"
                ),
                mask,
            ),
        )
}

#[test]
fn gp8_checked_electric_drop_d_preserves_the_open_stop() {
    let xml = checked_electric("38 45 50 55 59 64", "000000")
        .replace("<String>5</String>", "<String>0</String>")
        .replace("<Number>64</Number>", "<Number>38</Number>")
        .replace("<Step>E</Step>", "<Step>D</Step>")
        .replace("<Octave>5</Octave>", "<Octave>3</Octave>")
        .replace("<Octave>6</Octave>", "<Octave>4</Octave>");
    let wire = worker(&package(&xml));
    assert!(wire["score"].is_object(), "{}", wire["report"]);
    assert_eq!(wire["report"]["fatal"], 0, "{}", wire["report"]);

    let result = prepared(wire);
    assert!(result.report.editable, "{:?}", result.report);
    for code in ["gpStaticSound", "gpMidiProgram", "gpSoundLabel"] {
        report_has(&result, code);
    }
    let project = result.project.unwrap();
    let part = &project.score().unwrap().parts()[0];
    let guitar = part.instrument().fretted().unwrap();
    assert!(guitar.is_electric_guitar());
    assert_eq!(guitar.highest_fret().get(), 24);
    assert_eq!(guitar.tuning().open_strings()[5].midi(), 38);
    let note = project.describe_notes().next().unwrap();
    let stop = note.fingering().unwrap();
    assert_eq!((stop.string().get(), stop.fret().get()), (6, 0));
    assert_eq!(note.midi(), Some(38));
    assert_eq!(note.note, result.associations[0].note);
}

#[test]
fn gp8_checked_electric_standard_tuning_still_needs_explicit_setup_for_identity() {
    let xml = checked_electric("40 45 50 55 59 64", "000000");
    for (xml, electric) in [
        (xml.clone(), true),
        (
            xml.replace("<Bitset>000000</Bitset>", "<Flags>0</Flags>"),
            false,
        ),
        (
            xml.replace(r#"<Property name="CapoFret"><Fret>0</Fret></Property>"#, ""),
            false,
        ),
        (
            xml.replace(
                r#"<Property name="PartialCapoFret"><Fret>0</Fret></Property>"#,
                "",
            ),
            false,
        ),
    ] {
        let result = prepared(worker(&package(&xml)));
        assert!(result.report.editable, "{:?}", result.report);
        let project = result.project.unwrap();
        let guitar = project.score().unwrap().parts()[0]
            .instrument()
            .fretted()
            .unwrap();
        assert_eq!(guitar.is_electric_guitar(), electric);
    }
}

fn fret_24_note(id: u8, string: u8, midi: u8, pitch: (&str, &str, u8), mark: &str) -> String {
    let (step, accidental, octave) = pitch;
    let pitch = |octave| {
        format!(
            "<Pitch><Step>{step}</Step><Accidental>{accidental}</Accidental><Octave>{octave}</Octave></Pitch>"
        )
    };
    format!(
        concat!(
            "<Note id='{id}'>{mark}<Properties>",
            "<Property name='String'><String>{string}</String></Property>",
            "<Property name='Fret'><Fret>24</Fret></Property>",
            "<Property name='Midi'><Number>{midi}</Number></Property>",
            "<Property name='ConcertPitch'>{concert}</Property>",
            "<Property name='TransposedPitch'>{written}</Property></Properties></Note>"
        ),
        id = id,
        mark = mark,
        string = string,
        midi = midi,
        concert = pitch(octave),
        written = pitch(octave + 1),
    )
}

#[test]
fn gp8_checked_electric_seven_to_nine_keep_complete_ordered_tunings_and_occurrences() {
    let cases = [
        (
            "35 40 45 50 55 59 64",
            &[64, 59, 55, 50, 45, 40, 35][..],
            59,
            Step::B,
            Alteration::Natural,
            "B",
            "",
        ),
        (
            "30 35 40 45 55 50 59 64",
            &[64, 59, 50, 55, 45, 40, 35, 30][..],
            54,
            Step::F,
            Alteration::Sharp,
            "F",
            "#",
        ),
        (
            "25 30 35 40 45 50 55 55 64",
            &[64, 55, 55, 50, 45, 40, 35, 30, 25][..],
            49,
            Step::C,
            Alteration::Sharp,
            "C",
            "#",
        ),
    ];
    for (tuning, open, low_midi, step, alter, gp_step, gp_alter) in cases {
        let strings = open.len() as u8;
        let xml = checked_electric(tuning, &"0".repeat(open.len()))
            .replace("</Pitches>", "</Pitches><Label>Practice tuning</Label><LabelVisible>true</LabelVisible>")
            .replace("</Properties></Staff>", concat!(
                "<Property name='DiagramCollection'><Items/></Property>",
                "<Property name='DiagramWorkingSet'><Items/></Property></Properties></Staff>"
            ))
            .replace("<Program>29</Program></GeneralMidi>", "<Program>29</Program><PrimaryChannel>3</PrimaryChannel></GeneralMidi>")
            .replace("</MasterTrack>", concat!(
                "<Automations><Automation><Type>Tempo</Type><Linear>false</Linear><Bar>0</Bar>",
                "<Position>0</Position><Visible>true</Visible><Value>90 2</Value></Automation></Automations></MasterTrack>"
            ))
            .replace("<Notes>0</Notes></Beat>", "<Notes>1 0</Notes><Dynamic>F</Dynamic></Beat>")
            .replace("<Beat id=\"1\"><Rhythm ref=\"0\" /></Beat>", "<Beat id='1'><Rhythm ref='0'/><Notes>1</Notes><Dynamic>F</Dynamic></Beat>");
        let from = xml.find("<Notes><Note id=").unwrap();
        let after = xml.find("</Note></Notes>").unwrap() + "</Note></Notes>".len();
        let low = fret_24_note(1, 0, low_midi, (gp_step, gp_alter, 4), "<LetRing/>");
        let high = fret_24_note(0, strings - 1, 88, ("E", "", 7), "");
        let xml = format!(
            "{}<Notes>{low}{high}</Notes>{}",
            &xml[..from],
            &xml[after..]
        );

        let result = prepared(worker(&package(&xml)));
        assert!(result.report.editable, "{strings}: {:?}", result.report);
        assert_eq!(result.report.source.version.as_deref(), Some("8.1.5"));
        for code in [
            "gpTuningDisplay",
            "gpMidiRouting",
            "gpStaticSound",
            "gpSoundLabel",
            "gpTempoAppearance",
            "gpDynamicsAppearance",
        ] {
            report_has(&result, code);
        }
        let project = result.project.unwrap();
        let part = &project.score().unwrap().parts()[0];
        let guitar = part.instrument().fretted().unwrap();
        assert!(guitar.is_electric_guitar());
        assert_eq!(guitar.highest_fret().get(), 24);
        assert_eq!(guitar.capo().fret(), 0);
        assert_eq!(
            guitar
                .tuning()
                .open_strings()
                .iter()
                .map(|pitch| pitch.midi())
                .collect::<Vec<_>>(),
            open
        );
        assert_eq!(
            project.timeline().tempo().changes()[0]
                .mark()
                .quarters_per_minute(),
            Rational::new(90, 1).unwrap()
        );
        let staff = &part.staves()[0];
        assert_eq!(
            staff
                .dynamics()
                .iter()
                .map(|mark| mark.dynamic())
                .collect::<Vec<_>>(),
            [Dynamic::F, Dynamic::F]
        );
        let events = staff.voices()[0].events();
        assert_eq!(events.len(), 4);
        for (index, event) in events.iter().enumerate() {
            assert_eq!(
                event.position().offset().value(),
                Rational::new(index as i64, 1).unwrap()
            );
            assert_eq!(event.length().value(), Rational::new(1, 1).unwrap());
            assert_eq!(event.notes().len(), [2, 1, 0, 0][index]);
        }
        assert_eq!(result.associations.len(), 3);
        let mut observed = Vec::new();
        let mut ids = std::collections::HashSet::new();
        for association in &result.associations {
            assert!(ids.insert(association.note));
            let note = project.describe_note(association.note).unwrap();
            assert_eq!(Some(note.event), association.event);
            let at = association.location;
            assert_eq!((at.part, at.staff, at.voice, at.measure), (1, 1, 1, 1));
            let stop = note.fingering().unwrap();
            assert_eq!(stop.fret().get(), 24);
            let written = note.written().unwrap();
            let expected = if stop.string().get() == 1 {
                (Step::E, Alteration::Natural, 7, false)
            } else {
                (step, alter, 4, true)
            };
            assert_eq!(
                (
                    written.step(),
                    written.alteration(),
                    written.octave(),
                    note.let_ring()
                ),
                expected
            );
            observed.push((at.element, stop.string().get(), note.midi().unwrap()));
        }
        observed.sort_unstable();
        assert_eq!(
            observed,
            [(1, 1, 88), (1, strings, low_midi), (2, strings, low_midi)]
        );
    }
}

#[test]
fn gp8_checked_electric_refuses_unsupported_source_setups_and_stops() {
    let xml = checked_electric("25 30 35 40 45 50 55 59 64", "000000000");
    let track = Location {
        part: 1,
        ..Location::default()
    };
    for (tuning, mask) in [
        ("35 40 45 50 64", "00000"),
        ("23 25 30 35 40 45 50 55 59 64", "0000000000"),
    ] {
        assert_gp_refusal(&checked_electric(tuning, mask), "invalidTuning", track);
    }
    for (old, new) in [
        ("8.1.5", "7.2"),
        ("<GPVersion>8.1.5</GPVersion>", GP8_ENCODING),
        (ELECTRIC_SET, ""),
        (
            OVERDRIVE_SOUND,
            "<Sound><MIDI><Program>29</Program></MIDI></Sound>",
        ),
        ("<Role>Factory</Role>", "<Role>User</Role>"),
        ("E03_OverdriveScreamer", "E03_Unknown"),
        ("25 30 35 40 45 50 55 59 64", "25 30 35 40 45 50 55 59 92"),
        ("<Bitset>000000000</Bitset>", "<Bitset>00000000</Bitset>"),
        ("<Bitset>000000000</Bitset>", "<Bitset>000000001</Bitset>"),
        ("<Bitset>000000000</Bitset>", "<Flags>0</Flags>"),
        (
            "<Bitset>000000000</Bitset>",
            "<Bitset active='true'>000000000</Bitset>",
        ),
        (r#"name="CapoFret"><Fret>0"#, r#"name="CapoFret"><Fret>2"#),
        (
            r#"name="PartialCapoFret"><Fret>0"#,
            r#"name="PartialCapoFret"><Fret>2"#,
        ),
        ("<Number>24</Number>", "<Number>25</Number>"),
    ] {
        assert!(xml.contains(old), "{old}");
        assert_gp_refusal(&xml.replace(old, new), "invalidTuning", track);
    }
    let beat = Location {
        part: 1,
        staff: 1,
        voice: 1,
        measure: 1,
        element: 1,
    };
    let marked = xml.replace(
        "<Notes><Note id=\"0\"><Properties>",
        "<Notes><Note id='0'><LetRing/><Properties>",
    );
    assert_gp_refusal(
        &marked.replace("<String>8</String>", "<String>9</String>"),
        "gpStop",
        beat,
    );
    assert_gp_refusal(
        &marked.replace(r#"name="Fret"><Fret>0"#, r#"name="Fret"><Fret>25"#),
        "gpStop",
        beat,
    );
    assert_gp_refusal(
        &marked.replace("<Number>64</Number>", "<Number>65</Number>"),
        "gpFingeringConflict",
        beat,
    );
    assert_gp_refusal(
        &marked.replace("<Octave>6</Octave>", "<Octave>7</Octave>"),
        "gpPitchConflict",
        beat,
    );
    assert_gp_refusal(
        &marked.replace("<LetRing/>", "<Accent>32</Accent>"),
        "gpAccent",
        beat,
    );
    assert_review_only(
        &xml.replace(
            "</Properties></Note>",
            r#"<Property name="Slide"><Flags>1</Flags></Property></Properties></Note>"#,
        ),
        "gpSlide",
        Some(beat),
    );
    let with_diagram = xml.replace(
        "</Properties></Staff>",
        &format!("{DIAGRAM}</Properties></Staff>"),
    );
    assert_gp_refusal(&with_diagram, "gpChordReference", track);
    assert_review_only(
        &with_diagram.replace("DiagramCollection", "DiagramWorkingSet"),
        "gpProfile",
        Some(track),
    );
    let conflicting_frets = xml.replace(
        "<Number>24</Number></Property>",
        "<Number>24</Number></Property><Property name='FretCount'><Number>22</Number></Property>",
    );
    assert_gp_refusal(&conflicting_frets, "gpStructure", track);
}

#[test]
fn gp8_checked_electric_host_rechecks_evidence_without_tempo_or_dynamics() {
    let xml = checked_electric("25 30 35 40 45 50 55 55 64", "000000000");
    let wire = worker(&package(&xml));
    assert!(prepared(wire.clone()).report.editable);
    assert!(wire["gp_qualification"]["opening_quarter_bpm"].is_null());
    assert!(wire["gp_qualification"]["dynamics"].is_null());

    let mut missing = wire.clone();
    missing["gp_qualification"]
        .as_object_mut()
        .unwrap()
        .remove("electric_setup");
    let result = prepared(missing);
    assert!(!result.report.editable, "{:?}", result.report);
    assert!(
        !result.project.unwrap().score().unwrap().parts()[0]
            .instrument()
            .fretted()
            .unwrap()
            .is_electric_guitar()
    );

    for (path, value) in [
        ("/report/source/version", Json::Null),
        ("/gp_qualification/electric_setup/version", json!("8.1.6")),
        (
            "/gp_qualification/electric_setup/content_id",
            json!("another source"),
        ),
        ("/gp_qualification/electric_setup/program", json!(24)),
        ("/gp_qualification/electric_setup/fret_count", json!(22)),
        ("/gp_qualification/electric_setup/capo", json!(1)),
        (
            "/gp_qualification/electric_setup/partial_capo_fret",
            json!(1),
        ),
        (
            "/gp_qualification/electric_setup/partial_capo_mask",
            json!("00000000"),
        ),
        ("/gp_qualification/electric_setup/tuning/8", json!(23)),
        (
            "/gp_qualification/electric_setup/tuning",
            json!([64, 55, 55, 50, 45, 40, 35, 30]),
        ),
        (
            "/score/parts/0/tuning/2",
            json!({"step": "A", "alteration": 0, "octave": 3}),
        ),
        ("/score/parts/0/capo", json!(1)),
        ("/score/parts/0/transpose", json!([-7, -11])),
        (
            "/score/parts/0/staves/0/voices/1/0/notes/0/location/part",
            json!(2),
        ),
        (
            "/score/parts/0/staves/0/voices/1/0/notes/0/stop/string",
            json!(0),
        ),
        (
            "/score/parts/0/staves/0/voices/1/0/notes/0/stop/string",
            json!(10),
        ),
        (
            "/score/parts/0/staves/0/voices/1/0/notes/0/stop/string",
            json!(2),
        ),
        (
            "/score/parts/0/staves/0/voices/1/0/notes/0/stop/fret",
            json!(25),
        ),
    ] {
        let mut changed = wire.clone();
        *changed
            .pointer_mut(path)
            .unwrap_or_else(|| panic!("Missing {path}")) = value;
        let result = prepared(changed);
        assert!(
            !result.report.editable && result.project.is_none(),
            "{path}: {:?}",
            result.report
        );
        report_has(&result, "gpElectricProof");
    }
    let mut reordered = wire.clone();
    reordered["score"]["parts"][0]["tuning"]
        .as_array_mut()
        .unwrap()
        .swap(7, 8);
    let result = prepared(reordered);
    assert!(!result.report.editable && result.project.is_none());
    report_has(&result, "gpElectricProof");

    let mut extra = wire.clone();
    extra["gp_qualification"]["electric_setup"]["unverified"] = json!(true);
    assert!(serde_json::from_value::<Candidate>(extra).is_err());
    let mut wrong_profile = wire;
    wrong_profile["gp_qualification"]["electric_setup"]["profile"] = json!("GenericGuitar");
    assert!(serde_json::from_value::<Candidate>(wrong_profile).is_err());
}

fn descriptor(bytes: &[u8]) -> usize {
    bytes
        .windows(4)
        .rposition(|window| window == b"PK\x07\x08")
        .unwrap()
}

fn reverse_sizes(bytes: &mut [u8]) {
    let at = descriptor(bytes) + 8;
    bytes[at..at + 8].rotate_left(4);
}

#[test]
fn gp_only_descriptor_reversal_keeps_all_extent_checks() {
    let xml = source(GUITAR, "7");
    let ordinary = package(&xml);
    assert!(Archive::read(&ordinary).is_ok());
    let original = prepared(worker(&ordinary));
    assert!(original.report.editable, "{:?}", original.report);
    let mut reversed = ordinary.clone();
    reverse_sizes(&mut reversed);
    let different = prepared(worker(&reversed));
    assert!(different.report.editable, "{:?}", different.report);
    assert_eq!(different.report.source.format, SourceFormat::Gp7);
    assert_eq!(different.report.source.version.as_deref(), Some("7"));
    assert_eq!(
        different.report.source.content_id,
        format!("sha256:{:x}", Sha256::digest(&reversed))
    );
    assert_eq!(
        different.associations[0].note,
        original.associations[0].note
    );
    assert_eq!(
        Archive::read(&reversed).unwrap_err().code,
        "archiveDescriptorOrder"
    );

    for field in [4, 8, 12] {
        let mut hostile = reversed.clone();
        let at = descriptor(&hostile);
        hostile[at + field] ^= 0x80;
        let result = prepared(worker(&hostile));
        assert!(result.project.is_none());
        assert_eq!(result.report.fatal, 1, "{:?}", result.report);
    }

    // Add a byte after the raw Deflate stream. The adjusted descriptor and
    // directory still agree, but a decoder must consume the entire extent.
    let mut extra = reversed.clone();
    let at = descriptor(&extra);
    let directory = extra
        .windows(4)
        .rposition(|data| data == b"PK\x01\x02")
        .unwrap();
    let end = extra.len() - 22;
    let compressed = u32::from_le_bytes(extra[at + 12..at + 16].try_into().unwrap());
    extra[at + 12..at + 16].copy_from_slice(&(compressed + 1).to_le_bytes());
    extra[directory + 20..directory + 24].copy_from_slice(&(compressed + 1).to_le_bytes());
    let start = u32::from_le_bytes(extra[end + 16..end + 20].try_into().unwrap());
    extra[end + 16..end + 20].copy_from_slice(&(start + 1).to_le_bytes());
    extra.insert(at, 0);
    let result = prepared(worker(&extra));
    assert!(result.project.is_none());
    assert_eq!(result.report.fatal, 1);
    assert!(result.report.diagnostics[0].message.contains("extra data"));

    let mut mixed = archive(&[
        ("VERSION", b"7.0"),
        ("META-INF/container.xml", CONTAINER),
        (SCORE, xml.as_bytes()),
    ]);
    reverse_sizes(&mut mixed);
    let result = prepared(worker(&mixed));
    assert!(result.project.is_none());
    report_has(&result, "gpPayloadConflict");

    let mxl = include_bytes!("../../../../tests/fixtures/import/guitar.musicxml");
    let mut mxl = archive(&[("META-INF/container.xml", CONTAINER), ("score.xml", mxl)]);
    assert!(
        parse_xml_or_mxl("fixture.mxl", &mxl)
            .prepare()
            .report
            .editable
    );
    reverse_sizes(&mut mxl);
    let result = parse_xml_or_mxl("fixture.mxl", &mxl).prepare();
    assert!(result.project.is_none());
    report_has(&result, "archiveDescriptorOrder");
}

#[test]
fn positive_opening_tempo_and_uniform_dynamics_require_typed_source_facts() {
    let xml = source(TEMPO, "8.1.0")
        .replace(
            "<Value>90 2</Value>",
            "<Value>90 2</Value><Text>Andante</Text>",
        )
        .replace("<Notes>0</Notes>", &format!("<Notes>0</Notes>{DYNAMIC}"));
    let wire = worker(&package(&xml));
    let result = prepared(wire.clone());
    assert!(result.report.editable, "{:?}", result.report);
    assert_eq!(result.report.source.format, SourceFormat::Gp8);
    assert_eq!(result.report.source.version.as_deref(), Some("8.1.0"));
    report_has(&result, "gpTempoAppearance");
    report_has(&result, "gpDynamicsAppearance");
    let project = result.project.unwrap();
    let timeline = project.timeline();
    assert!(timeline.written_tempos().is_empty());
    assert_eq!(
        timeline.tempo().changes()[0].mark().quarters_per_minute(),
        Rational::new(90, 1).unwrap()
    );
    let score = project.score().unwrap();
    assert_eq!(
        score.parts()[0].staves()[0].dynamics()[0].dynamic(),
        Dynamic::F
    );
    let note = project.describe_notes().next().unwrap();
    assert_eq!(note.midi(), Some(64));
    let stop = note.fingering().unwrap();
    assert_eq!((stop.string().get(), stop.fret().get()), (1, 0));
    assert_eq!(note.note, result.associations[0].note);

    for mutate in [
        |wire: &mut serde_json::Value| {
            wire.as_object_mut().unwrap().remove("gp_qualification");
        },
        |wire: &mut serde_json::Value| {
            wire["gp_qualification"]["opening_quarter_bpm"] = 91.into();
        },
        |wire: &mut serde_json::Value| {
            wire["report"]["source"]["format"] = "gpFamily".into();
        },
        |wire: &mut serde_json::Value| {
            wire["gp_qualification"]["dynamics"][1] = 2.into();
        },
        |wire: &mut serde_json::Value| {
            wire["report"]["source"]["version"] = "7".into();
        },
    ] {
        let mut modified = wire.clone();
        mutate(&mut modified);
        let unqualified = prepared(modified);
        assert!(!unqualified.report.editable);
        report_has(&unqualified, "tempoDisplay");
        report_has(&unqualified, "dynamicDisplay");
        assert_eq!(
            unqualified
                .project
                .unwrap()
                .timeline()
                .written_tempos()
                .len(),
            1
        );
    }
    let absent = prepared(worker(&package(&source(GUITAR, "7"))));
    assert!(absent.report.editable);
    assert_eq!(absent.report.losses, 0, "{:?}", absent.report);
    let absent = absent.project.unwrap();
    assert!(absent.timeline().written_tempos().is_empty());
    assert!(
        absent.score().unwrap().parts()[0].staves()[0]
            .dynamics()
            .is_empty()
    );
}

#[test]
fn later_and_linear_tempos_and_changing_dynamics_keep_their_review_facts() {
    let authored = source(TEMPO, "7");
    for (xml, bpm, offset) in [
        (
            authored.replace("<Position>0</Position>", "<Position>0.5</Position>"),
            90,
            2,
        ),
        (
            authored.replace("<Linear>false</Linear>", "<Linear>true</Linear>"),
            90,
            0,
        ),
    ] {
        let result = prepared(worker(&package(&xml)));
        assert!(!result.report.editable);
        report_has(&result, "tempoDisplay");
        let project = result.project.unwrap();
        let mark = project.timeline().written_tempos()[0];
        assert_eq!(
            mark.position().offset().value(),
            Rational::new(offset, 1).unwrap()
        );
        assert_eq!(
            mark.mark().quarters_per_minute(),
            Rational::new(bpm, 1).unwrap()
        );
    }

    let later = "<Automation><Type>Tempo</Type><Linear>false</Linear><Bar>0</Bar><Position>0.5</Position><Value>137 2</Value></Automation>";
    let multi = authored.replace("</Automations>", &format!("{later}</Automations>"));
    let result = prepared(worker(&package(&multi)));
    assert!(!result.report.editable);
    let project = result.project.unwrap();
    let marks = project.timeline().written_tempos();
    assert_eq!(marks.len(), 2);
    assert_eq!(
        marks[1].position().offset().value(),
        Rational::new(2, 1).unwrap()
    );
    assert_eq!(
        marks[1].mark().quarters_per_minute(),
        Rational::new(137, 1).unwrap()
    );

    let unordered = authored.replace("<Automations>", &format!("<Automations>{later}"));
    let refusal = prepared(worker(&package(&unordered)));
    assert!(refusal.project.is_none());
    report_has(&refusal, "gpTempoOrder");

    // The rest's explicit piano mark changes the dynamic from the first beat.
    let xml = authored
        .replace("<Notes>0</Notes>", &format!("<Notes>0</Notes>{DYNAMIC}"))
        .replace(
            "<Beat id=\"1\"><Rhythm ref=\"0\" /></Beat>",
            "<Beat id=\"1\"><Rhythm ref=\"0\" /><Dynamic>P</Dynamic></Beat>",
        );
    let gp7 = prepared(worker(&package(&xml)));
    assert!(gp7.report.editable, "{:?}", gp7.report);
    report_has(&gp7, "gpDynamicsAppearance");
    let gp8 = xml.replace("<GPVersion>7</GPVersion>", "<GPVersion>8</GPVersion>");
    let result = prepared(worker(&package(&gp8)));
    assert!(!result.report.editable);
    report_has(&result, "dynamicDisplay");
    report_has(&result, "tempoDisplay");
    let project = result.project.unwrap();
    let dynamics = project.score().unwrap().parts()[0].staves()[0].dynamics();
    assert_eq!(
        dynamics
            .iter()
            .map(|mark| mark.dynamic())
            .collect::<Vec<_>>(),
        [Dynamic::F, Dynamic::P]
    );
}

#[test]
fn chord_symbols_keep_independent_notes_and_reject_ambiguous_occurrences() {
    let xml = source(GUITAR, "8.1.0")
        .replace(
            "</Properties></Staff>",
            &format!("{DIAGRAM}</Properties></Staff>"),
        )
        .replace("<Notes>0</Notes>", &format!("<Notes>0</Notes>{LABEL}"))
        .replace("<Beats>0 1 2 3</Beats>", "<Beats>0 1 0 3</Beats>")
        .replace("    <Beat id=\"2\"><Rhythm ref=\"0\" /></Beat>\n", "");
    for version in ["7.2", "8.1.0"] {
        let result = prepared(worker(&package(&xml.replace("8.1.0", version))));
        assert!(result.report.editable, "{:?}", result.report);
        let [notice] = result
            .report
            .diagnostics
            .iter()
            .filter(|issue| issue.code == "gpChordDisplay")
            .collect::<Vec<_>>()[..]
        else {
            panic!("Expected exactly one chord label disclosure.");
        };
        assert_eq!(
            notice.message,
            "The editor keeps the sounded notes and omits 2 chord labels and their diagram artwork."
        );
        let first = notice.location.unwrap();
        assert_eq!(
            (
                first.part,
                first.staff,
                first.measure,
                first.voice,
                first.element
            ),
            (1, 1, 1, 1, 1)
        );
        assert_eq!(result.associations.len(), 2);
        assert_ne!(result.associations[0].note, result.associations[1].note);
        assert_eq!(result.associations[0].location.element, 1);
        assert_eq!(result.associations[1].location.element, 3);
        let project = result.project.unwrap();
        let events = project.score().unwrap().parts()[0].staves()[0].voices()[0].events();
        for index in [0, 2] {
            assert_eq!(
                events[index].position().offset().to_string(),
                index.to_string()
            );
            assert_eq!(events[index].notes().len(), 1);
        }
        for note in project.describe_notes() {
            assert_eq!(note.midi(), Some(64));
            let stop = note.fingering().unwrap();
            assert_eq!((stop.string().get(), stop.fret().get()), (1, 0));
        }
    }

    let singular = xml.replace("<Beats>0 1 0 3</Beats>", "<Beats>0 1 1 3</Beats>");
    let singular = prepared(worker(&package(&singular)));
    let notice = singular
        .report
        .diagnostics
        .iter()
        .find(|issue| issue.code == "gpChordDisplay")
        .unwrap();
    assert_eq!(
        notice.message,
        "The editor keeps the sounded notes and omits the chord label and diagram artwork."
    );

    for broken in [
        xml.replace(LABEL, "<Chord>8</Chord>"),
        xml.replace(LABEL, &format!("{LABEL}{LABEL}")),
        xml.replace("<Notes>0</Notes>", ""),
        xml.replace("</Items>", r#"<Item id="0" name="duplicate"/></Items>"#),
    ] {
        let refused = prepared(worker(&package(&broken)));
        assert!(refused.project.is_none());
        assert_eq!(refused.report.fatal, 1);
    }

    // The occurrence of a reused definition still checks its encoded
    // pitch against its source stop.
    let broken = xml.replace("<Number>64</Number>", "<Number>65</Number>");
    let refused = prepared(worker(&package(&broken)));
    report_has(&refused, "gpFingeringConflict");
    assert!(refused.project.is_none());
}

#[test]
fn unidentified_chord_symbols_keep_the_score_available_for_review() {
    let source =
        source(GUITAR, "").replace("<Notes>0</Notes>", &format!("<Notes>0</Notes>{LABEL}"));
    for xml in [
        source.clone(),
        source.replace(
            "</Properties></Staff>",
            &format!("{DIAGRAM}</Properties></Staff>"),
        ),
    ] {
        let input = package(&xml);
        let prepared = prepared(worker(&input));
        assert_eq!(prepared.report.source.format, SourceFormat::GpFamily);
        assert!(prepared.report.source.version.is_none());
        assert_eq!(prepared.report.fatal, 0, "{:?}", prepared.report);
        assert!(!prepared.report.editable);
        report_has(&prepared, "gpProfile");
        assert_eq!(prepared.associations[0].location.element, 1);
        assert_eq!(
            prepared
                .project
                .unwrap()
                .describe_notes()
                .next()
                .unwrap()
                .midi(),
            Some(64)
        );
        assert_direct_acceptance_refused(&input);
    }
}

fn assert_direct_acceptance_refused(input: &[u8]) {
    let mut host = Host::default();
    let mut call =
        |request: Json| serde_json::from_str::<Json>(&host.answer(&request.to_string())).unwrap();
    let page = json!({"first":1,"count":1,"step":{"base":"quarter","dots":0},"staff":null,"voice":1,"caret":null});
    let current = call(json!({"call":"open","score":"guitar","page":page}))["ok"].clone();
    let session = &current["score"]["session"];
    let revision = &current["score"]["revision"];
    let token = call(
        json!({"call":"importStart","session":session,"revision":revision,
        "generation":"1","name":"fixture.gp","size":input.len()}),
    )["ok"]["token"]
        .clone();
    assert!(token.is_string());
    assert!(
        call(json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(input)}))
            .get("ok")
            .is_some()
    );
    assert!(
        call(json!({"call":"importFinish","token":token}))
            .get("ok")
            .is_some()
    );
    let deadline = Instant::now() + Duration::from_secs(12);
    let review = loop {
        let status = call(json!({"call":"importStatus","token":token}));
        match status["ok"]["state"].as_str() {
            Some("review") => break status["ok"]["report"].clone(),
            Some("parsing") if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            _ => panic!("Expected an import review, got {status}"),
        }
    };
    assert_eq!(review["fatal"], 0);
    assert_eq!(review["editable"], false);
    assert_eq!(review["diagnostics"][0]["code"], "gpProfile");
    let accept =
        call(json!({"call":"importAccept","token":token,"operation":format!("{:032x}", 1)}));
    assert_eq!(accept["error"]["reason"], "importNotEditable", "{accept}");
    let after = call(json!({"call":"read","session":session,"page":page}));
    assert_eq!(after["ok"], current);
}

#[test]
fn identified_tuning_presentation_is_disclosed_without_changing_the_open_stop() {
    for (version, presentation, disclosed) in [
        (
            "8.1.4",
            "<Label>Open guitar</Label><LabelVisible>true</LabelVisible>",
            true,
        ),
        ("8.1.4", "<LabelVisible>false</LabelVisible>", true),
        ("8.1.4", "<Flat/>", true),
        ("8.1.4", "", false),
        (
            "",
            "<Label>Open guitar</Label><LabelVisible>true</LabelVisible><Flat/>",
            false,
        ),
    ] {
        let xml =
            source(GUITAR, version).replace("</Pitches>", &format!("</Pitches>{presentation}"));
        let result = prepared(worker(&package(&xml)));
        assert!(result.report.editable, "{:?}", result.report);
        assert_eq!(result.report.losses, u32::from(disclosed));
        if disclosed {
            let item = &result.report.diagnostics[0];
            assert_eq!(item.code, "gpTuningDisplay");
            assert_eq!(
                item.location,
                Some(Location {
                    part: 1,
                    staff: 1,
                    ..Location::default()
                })
            );
        }
        let project = result.project.unwrap();
        let note = project.describe_notes().next().unwrap();
        let stop = note.fingering().unwrap();
        assert_eq!(
            (stop.string().get(), stop.fret().get(), note.midi()),
            (1, 0, Some(64))
        );
        assert_eq!(note.note, result.associations[0].note);
        assert_eq!(result.associations[0].location.element, 1);
    }
}

#[test]
fn presentation_permissions_do_not_hide_effects_or_active_preferences() {
    let xml = source(GUITAR, "7");
    let display = xml.replace("</Clef>", "</Clef><XProperties><XProperty id=\"1124139520\"><Double>0.5</Double></XProperty></XProperties>");
    let result = prepared(worker(&package(&display)));
    assert!(result.report.editable, "{:?}", result.report);
    let layout = result
        .report
        .diagnostics
        .iter()
        .find(|issue| issue.code == "gpBarLayout")
        .unwrap();
    assert!(!layout.review_only_cause);
    assert_eq!(
        layout.location,
        Some(Location {
            part: 1,
            staff: 1,
            measure: 1,
            ..Location::default()
        })
    );
    let track = Location {
        part: 1,
        ..Location::default()
    };
    assert_gp_refusal(
        &xml.replace("<Transpose>", "<Transpose><Unsupported/>"),
        "gpTranspose",
        track,
    );
    assert_gp_refusal(
        &xml.replace("<Program>24</Program>", "<Program>0</Program>"),
        "gpInstrument",
        track,
    );
    for changed in [
        display.replace("1124139520", "687935489"),
        xml.replace("<Rhythm ref=\"0\" />", "<Rhythm ref=\"0\" /><Properties><Property name=\"Brush\"><Direction>Up</Direction></Property></Properties>"),
        xml.replace("<Number>64</Number>", "<Number>63</Number>"),
        xml.replace("<Time>4/4</Time>", "<Time>4/4</Time><AlternateEndings>1</AlternateEndings>"),
    ] {
        let refused = prepared(worker(&package(&changed)));
        assert!(!refused.report.editable, "{:?}", refused.report);
    }
    for (entry, content) in [
        ("extra/second.gpif", &b"extra payload"[..]),
        (
            "Content/Preferences.json",
            &br#"{"tempo":{"isActive":true,"mode":"Constant"}}"#[..],
        ),
        (
            "Content/Preferences.json",
            &br#"{"tempo":{"isActive":true,"isActive":false,"mode":"Constant"}}"#[..],
        ),
    ] {
        let input = archive(&[
            ("VERSION", b"7.0"),
            (SCORE, xml.as_bytes()),
            (entry, content),
        ]);
        let result = prepared(worker(&input));
        assert!(!result.report.editable);
        report_has(&result, "gpProfile");
    }
}
