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
    assert_eq!(parsed.report.losses, 0);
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
fn gpif_noninitial_tempo_keeps_its_exact_source_offset() {
    let source = gpif(TEMPO).replace("<Position>0</Position>", "<Position>0.5</Position>");
    let input = compressed(&[("VERSION", b"7.0"), (SCORE_PATH, source.as_bytes())]);
    let parsed = parse("later-tempo.gp", &input);
    assert_eq!(parsed.report.fatal, 0, "{:?}", parsed.report.diagnostics);
    assert!(!parsed.report.editable);
    let project = parsed.project.unwrap();
    let tempos = project.timeline().written_tempos();
    assert_eq!(tempos.len(), 1);
    assert_eq!(
        tempos[0].position().offset().value(),
        Rational::new(2, 1).unwrap()
    );
    assert_eq!(
        tempos[0].mark().quarters_per_minute(),
        Rational::new(90, 1).unwrap()
    );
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

// The authorized S1 open E quarter, split into two eighths, and the same three
// quarter rests. Only the second note's GP5 type differs in the two variants.
fn gp5_open_guitar(note_types: [u8; 2]) -> Vec<u8> {
    fn integers(out: &mut Vec<u8>, values: &[i32]) {
        out.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    }
    fn zeros(out: &mut Vec<u8>, count: usize) {
        out.resize(out.len() + count, 0);
    }
    fn field(out: &mut Vec<u8>, width: usize, text: &[u8]) {
        out.push(text.len() as u8);
        out.extend_from_slice(text);
        zeros(out, width - text.len());
    }
    fn empty_string(out: &mut Vec<u8>) {
        integers(out, &[1]);
        out.push(0);
    }
    let mut out = Vec::new();
    field(&mut out, 30, b"FICHIER GUITAR PRO v5.00");
    zeros(&mut out, 9 * 5 + 4); // Nine empty text fields and no notice lines.
    zeros(&mut out, 4 + 5 * 8); // No lyrics track and five empty lyric slots.
    zeros(&mut out, 28 + 2); // Page setup and visibility flags.
    for _ in 0..10 {
        empty_string(&mut out);
    }
    empty_string(&mut out); // Tempo label.
    integers(&mut out, &[120, 0]);
    out.push(0); // Tempo, key and octave fields.
    integers(&mut out, &[24]); // MIDI program in the first of 64 channels.
    zeros(&mut out, 8 + 63 * 12);
    out.extend([-1_i16; 19].into_iter().flat_map(i16::to_le_bytes)); // No navigation targets.
    zeros(&mut out, 4);
    integers(&mut out, &[1, 1]); // One measure and one track.
    out.extend([0x43, 4, 4, 1, 0]); // 4/4 and G major.
    zeros(&mut out, 4 + 3); // Beaming, endings and swing.
    out.push(0); // Track flags.
    field(&mut out, 40, b"Guitar");
    integers(&mut out, &[6, 64, 59, 55, 50, 45, 40, 0]); // High-to-low open strings.
    integers(&mut out, &[1, 1, 2, 22, 0]); // MIDI route, fret count and capo.
    zeros(&mut out, 4); // Track color.
    out.push(3); // Show standard notation and TAB.
    zeros(&mut out, 4 + 12 + 10 + 2 + 16); // Track display and effect fields.
    out.push(0); // Measure separator.
    integers(&mut out, &[5]); // First voice beat count.
    for note_type in note_types {
        out.extend([0, 1, 0x40, 0x20, note_type, 0, 0, 0, 0]); // Open high E eighth.
    }
    zeros(&mut out, 5 * 3); // Three quarter rests.
    integers(&mut out, &[0]); // No second voice.
    out
}

#[test]
fn gp5_tied_continuation_is_refused_before_it_can_become_a_second_attack() {
    let tied = gp5_open_guitar([1, 2]);
    let untied = gp5_open_guitar([1, 1]);
    assert_eq!(tied.len(), untied.len());
    assert_eq!(
        tied.iter()
            .zip(&untied)
            .filter(|(left, right)| left != right)
            .count(),
        1
    );

    let (header, voices) = tied.split_at(tied.len() - 41);
    let (five_beats, empty) = voices.split_at(voices.len() - 4);
    assert_eq!(five_beats[..4], [5, 0, 0, 0]);
    assert_eq!(empty, [0; 4]);
    let relocated = [header, empty, five_beats].concat();
    for (input, voice) in [(&tied, 1), (&relocated, 2)] {
        let parsed = parse("tied.gp5", input);
        assert_eq!(parsed.report.source.format, SourceFormat::Gp5);
        assert_eq!(parsed.report.fatal, 1, "{:?}", parsed.report.diagnostics);
        assert!(!parsed.report.editable && parsed.project.is_none());
        let tie = &parsed.report.diagnostics[0];
        assert_eq!(tie.code, "gpTie");
        assert_eq!(
            tie.location,
            Some(Location {
                part: 1,
                staff: 1,
                voice,
                measure: 1,
                element: 2
            })
        );
    }

    // The pinned reader's finalizer clears a continuation with no origin.
    let parsed = parse("orphaned.gp5", &gp5_open_guitar([2, 1]));
    assert!(parsed.project.is_none());
    assert_eq!(parsed.report.diagnostics[0].code, "gpTie");
    assert_eq!(parsed.report.diagnostics[0].location.unwrap().element, 1);
    assert_eq!(parsed.report.diagnostics[0].location.unwrap().voice, 1);

    let parsed = parse("untied.gp5", &untied);
    assert_eq!(parsed.report.source.format, SourceFormat::Gp5);
    assert_eq!(parsed.report.fatal, 0, "{:?}", parsed.report.diagnostics);
    assert!(!parsed.report.editable);
    let project = parsed.project.unwrap();
    assert_eq!(project.playback_entries(), Some(2));
    assert_eq!(
        project
            .describe_notes()
            .map(|note| note.midi())
            .collect::<Vec<_>>(),
        [Some(64), Some(64)]
    );
}

#[test]
fn gpif_nondefault_labels_and_midi_settings_are_disclosed_without_blocking() {
    for (from, to, code) in [
        (
            "<Name>Guitar</Name>",
            "<Name>Lead guitar</Name>",
            "gpTrackLabel",
        ),
        (
            "<Program>24</Program>",
            "<Program>25</Program>",
            "gpMidiProgram",
        ),
        (
            "</GeneralMidi>",
            "<Port>2</Port><PrimaryChannel>3</PrimaryChannel></GeneralMidi>",
            "gpMidiRouting",
        ),
        (
            "</GeneralMidi>",
            "</GeneralMidi><Sounds><Sound><Name>Guitar</Name><MIDI><Program>24</Program><MSB>1</MSB><LSB>0</LSB></MIDI></Sound></Sounds>",
            "gpMidiBank",
        ),
        (
            "</GeneralMidi>",
            "</GeneralMidi><MidiConnection><ForeOneChannelPerString>true</ForeOneChannelPerString></MidiConnection>",
            "gpMidiRouting",
        ),
    ] {
        let parsed = parse(
            "metadata.gp",
            &edited_source(|xml| xml.replacen(from, to, 1)),
        );
        assert_eq!(parsed.report.fatal, 0, "{:?}", parsed.report.diagnostics);
        assert!(parsed.report.editable);
        assert_eq!(parsed.report.losses, 1, "{:?}", parsed.report.diagnostics);
        let diagnostic = &parsed.report.diagnostics[0];
        assert_eq!(diagnostic.code, code);
        assert_eq!(
            diagnostic.location,
            Some(Location {
                part: 1,
                ..Location::default()
            })
        );
        assert_eq!(parsed.project.unwrap().playback_entries(), Some(1));
    }
}

#[test]
fn gpif_let_ring_is_review_only_with_its_source_beat() {
    let input = edited_source(|xml| {
        xml.replacen("</Properties></Note>", "</Properties><LetRing/></Note>", 1)
    });
    let parsed = parse("ring.gp", &input);
    assert_eq!(parsed.report.fatal, 0, "{:?}", parsed.report.diagnostics);
    assert!(!parsed.report.editable);
    assert_eq!(parsed.report.losses, 1);
    assert_opening_beat(&parsed);
    let diagnostic = &parsed.report.diagnostics[0];
    assert_eq!(diagnostic.code, "gpLetRing");
    assert!(diagnostic.message.contains("let ring"));
    assert_eq!(
        diagnostic.location,
        Some(Location {
            part: 1,
            staff: 1,
            voice: 1,
            measure: 1,
            element: 1
        })
    );
}

#[test]
fn gpif_only_plain_single_sound_and_known_routing_metadata_are_disclosed() {
    let sound = "<Sound><Name>Guitar</Name><MIDI><Program>24</Program><MSB>0</MSB><LSB>0</LSB></MIDI></Sound>";
    let midi_defaults = format!(
        "</GeneralMidi><Sounds>{sound}</Sounds><MidiConnection><ForeOneChannelPerString>false</ForeOneChannelPerString></MidiConnection><MIDISettings><Port>1</Port><PrimaryChannel>0</PrimaryChannel><SecondaryChannel>0</SecondaryChannel></MIDISettings>"
    );
    let parsed = parse(
        "defaults.gp",
        &edited_source(|xml| xml.replacen("</GeneralMidi>", &midi_defaults, 1)),
    );
    assert!(parsed.report.editable, "{:?}", parsed.report.diagnostics);
    assert_eq!(parsed.report.losses, 0);

    for (fields, field) in [
        ("<Port>1<Unsupported/></Port>", "Port"),
        ("<Program>24<Unsupported/></Program>", "Program"),
        (
            "<PrimaryChannel mode=\"custom\">0</PrimaryChannel>",
            "PrimaryChannel",
        ),
        (
            "<SecondaryChannel>0<Unsupported/></SecondaryChannel>",
            "SecondaryChannel",
        ),
    ] {
        let parsed = parse(
            "nested-midi.gp",
            &edited_source(|xml| {
                xml.replacen(
                    "</GeneralMidi>",
                    &format!("</GeneralMidi><MIDISettings>{fields}</MIDISettings>"),
                    1,
                )
            }),
        );
        assert!(!parsed.report.editable && parsed.project.is_none());
        assert_eq!(parsed.report.fatal, 1);
        let issue = &parsed.report.diagnostics[0];
        assert_eq!(issue.code, "gpMidiSetting");
        assert!(issue.message.contains(field));
        assert_eq!(issue.location.unwrap().part, 1);
    }

    for unsupported in [
        format!("<Sounds>{sound}{sound}</Sounds>"),
        format!(
            "<Sounds>{}</Sounds>",
            sound.replace("</Sound>", "<Effects/><State>On</State></Sound>")
        ),
        format!(
            "<Sounds>{}</Sounds>",
            sound.replace("</MIDI>", "<OtherControl>1</OtherControl></MIDI>")
        ),
        "<MidiConnection><UnknownChannelControl>true</UnknownChannelControl></MidiConnection>"
            .into(),
    ] {
        let input = edited_source(|xml| {
            xml.replacen("</GeneralMidi>", &format!("</GeneralMidi>{unsupported}"), 1)
        });
        let parsed = parse("unsupported.gp", &input);
        assert!(!parsed.report.editable);
        assert!(
            parsed
                .report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "gpProfile")
        );
    }

    let conflict = edited_source(|xml| {
        xml.replacen(
            "</GeneralMidi>",
            &format!(
                "</GeneralMidi><Sounds>{}</Sounds>",
                sound.replace("<Program>24</Program>", "<Program>25</Program>")
            ),
            1,
        )
    });
    refused(&conflict, "gpInstrument");
}
