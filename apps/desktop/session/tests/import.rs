use librecompose_desktop_session::import::{SourceFormat, parse_xml_or_mxl};
use librecompose_project_core::{
    Action, Command, CommandService, Fingering, Fret, KeySignature, OperationId, Playability,
    Request, SessionId, Step, StringNumber,
};

const GUITAR_XML: &[u8] = include_bytes!("../../../../tests/fixtures/import/guitar.musicxml");
const GUITAR_MXL: &[u8] = include_bytes!("../../../../tests/fixtures/import/guitar.mxl");

#[test]
fn xml_and_mxl_one_linked_edit() {
    for (name, bytes, format) in [
        ("guitar.musicxml", GUITAR_XML, SourceFormat::MusicXml),
        ("guitar.mxl", GUITAR_MXL, SourceFormat::Mxl),
    ] {
        let envelope = serde_json::to_vec(&parse_xml_or_mxl(name, bytes)).unwrap();
        let prepared =
            serde_json::from_slice::<librecompose_desktop_session::import::Candidate>(&envelope)
                .unwrap()
                .prepare();
        assert_eq!(prepared.report.source.format, format);
        assert_eq!(prepared.report.source.version.as_deref(), Some("4.0"));
        assert!(
            prepared.report.editable,
            "{:?}",
            prepared.report.diagnostics
        );
        assert_eq!(prepared.report.losses, 0);
        assert_eq!(prepared.associations.len(), 1);
        let source = &prepared.associations[0];
        assert_eq!(
            (
                source.location.part,
                source.location.staff,
                source.location.voice,
                source.location.measure
            ),
            (1, 1, 1, 1)
        );
        let project = prepared.project.unwrap();
        assert_eq!(project.playback_entries(), Some(1));
        let note = project.describe_notes().next().unwrap();
        assert_eq!(note.note, source.note);
        assert_eq!(Some(note.event), source.event);
        let (note_id, event_id) = (note.note, note.event);
        let mut service = CommandService::open(project, SessionId::new(1).unwrap());
        let assert_projection = |service: &CommandService, midi, step, alteration, fret| {
            let score = service.snapshot();
            let notes: Vec<_> = score.describe_notes().collect();
            assert_eq!(notes.len(), 1);
            let note = &notes[0];
            assert_eq!((note.note, note.event), (note_id, event_id));
            let written = note.written().unwrap();
            assert_eq!(
                (written.step(), written.alteration(), written.octave()),
                (step, alteration, 5)
            );
            assert_eq!(note.midi(), Some(midi));
            let stop = note.fingering().unwrap();
            assert_eq!((stop.string().get(), stop.fret().get()), (1, fret));
        };
        let apply = |service: &mut CommandService, operation, action| {
            service.submit(Request {
                project: service.snapshot().id(),
                session: service.session(),
                expected: service.revision(),
                operation: OperationId::new(operation).unwrap(),
                action,
            })
        };
        use librecompose_project_core::Alteration::{Natural, Sharp};
        assert!(apply(&mut service, 1, Action::Undo).is_err());
        assert_projection(&service, 64, Step::E, Natural, 0);
        apply(
            &mut service,
            2,
            Action::Edit {
                commands: vec![Command::ChangeFret {
                    note: note_id,
                    fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(2)),
                    key: KeySignature::new(1).unwrap(),
                }],
                playability: Playability::Require,
            },
        )
        .unwrap();
        assert_projection(&service, 66, Step::F, Sharp, 2);
        apply(&mut service, 3, Action::Undo).unwrap();
        assert_projection(&service, 64, Step::E, Natural, 0);
        assert!(apply(&mut service, 4, Action::Undo).is_err());
        apply(&mut service, 5, Action::Redo).unwrap();
        assert_projection(&service, 66, Step::F, Sharp, 2);
    }
}

fn guitar_xml() -> &'static str {
    std::str::from_utf8(GUITAR_XML).unwrap()
}

fn xml(source: &str) -> librecompose_desktop_session::import::Prepared {
    parse_xml_or_mxl("control.musicxml", source.as_bytes()).prepare()
}

fn headless(source: &str) -> librecompose_project_core::Project {
    let prepared = xml(source);
    assert!(!prepared.report.editable);
    assert_eq!(
        prepared.report.fatal, 0,
        "{:?}",
        prepared.report.diagnostics
    );
    prepared.project.unwrap()
}

#[test]
fn guitar_capo_uses_source_string_orientation_without_refingering() {
    let source = guitar_xml().replace("<capo>0</capo>", "<capo>2</capo>")
        .replacen("<pitch><step>E</step><octave>5</octave></pitch>", "<pitch><step>F</step><alter>1</alter><octave>5</octave></pitch>", 1)
        .replacen("<note><rest/><duration>1</duration><voice>1</voice><type>quarter</type></note>",
            "<note><pitch><step>F</step><alter>1</alter><octave>3</octave></pitch><duration>1</duration><type>quarter</type><notations><technical><string>6</string><fret>0</fret></technical></notations></note>",1);
    let project = headless(&source);
    let stops: Vec<_> = project
        .describe_notes()
        .map(|note| {
            let stop = note.fingering().unwrap();
            (
                stop.string().get(),
                stop.fret().get(),
                note.capo().unwrap().fret(),
                note.midi().unwrap(),
            )
        })
        .collect();
    assert_eq!(stops, [(1, 0, 2, 66), (6, 0, 2, 42)]);
    let conflict = xml(&source.replacen("<alter>1</alter>", "<alter>0</alter>", 1));
    assert!(!conflict.report.editable);
    assert!(
        conflict
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "fingeringConflict")
    );
    let project = conflict.project.unwrap();
    let conflict_note = project.describe_notes().next().unwrap();
    assert_eq!(conflict_note.midi(), Some(65));
    assert_eq!(conflict_note.fingering().unwrap().fret().get(), 0);
}

#[test]
fn clarinet_chromatic_spelling_and_transposition_apply_once() {
    let project = headless(
        r#"<score-partwise version="4.0">
      <part-list><score-part id="clarinet"><part-name>B-flat Clarinet</part-name></score-part></part-list>
      <part id="clarinet"><measure number="1">
        <attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time>
          <transpose><diatonic>-1</diatonic><chromatic>-2</chromatic></transpose></attributes>
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>
        <note><pitch><step>D</step><alter>1</alter><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>
        <note><pitch><step>E</step><alter>-1</alter><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>
        <note><rest/><duration>1</duration><type>quarter</type></note>
      </measure></part></score-partwise>"#,
    );
    use librecompose_project_core::Alteration::{Flat, Natural, Sharp};
    let lit: Vec<_> = project
        .describe_notes()
        .map(|note| {
            let pitch = note.written().unwrap();
            let sounding = note.sounding().unwrap();
            (
                pitch.step(),
                pitch.alteration(),
                sounding.step(),
                sounding.alteration(),
                note.midi().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        lit,
        [
            (Step::C, Natural, Step::B, Flat, 58),
            (Step::D, Sharp, Step::C, Sharp, 61),
            (Step::E, Flat, Step::D, Flat, 61)
        ]
    );
}

#[test]
fn two_staves_two_distinct_parts_and_voice_gaps() {
    let project = headless(
        r#"<score-partwise version="4.0">
      <part-list>
        <part-group type="start" number="1"><group-name>S1 parts</group-name></part-group>
        <score-part id="piano"><part-name>Piano</part-name></score-part>
        <score-part id="clarinet"><part-name>Clarinet</part-name></score-part>
        <part-group type="stop" number="1"/>
      </part-list>
      <part id="piano"><measure number="1">
        <attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time><staves>2</staves>
          <clef number="1"><sign>G</sign><line>2</line></clef><clef number="2"><sign>F</sign><line>4</line></clef></attributes>
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type><staff>1</staff></note>
        <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type><staff>1</staff></note>
        <note><rest/><duration>1</duration><type>quarter</type><staff>1</staff></note>
        <backup><duration>2</duration></backup>
        <forward><duration>1</duration><voice>2</voice><staff>1</staff></forward>
        <note><pitch><step>G</step><octave>4</octave></pitch><duration>2</duration><voice>2</voice><type>half</type><staff>1</staff></note>
        <backup><duration>3</duration></backup>
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>4</duration><type>whole</type><staff>2</staff></note>
      </measure></part>
      <part id="clarinet"><measure number="1">
        <attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time>
          <transpose><diatonic>-1</diatonic><chromatic>-2</chromatic></transpose></attributes>
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>
      </measure></part></score-partwise>"#,
    );
    let score = project.score().unwrap();
    assert_eq!(score.parts().len(), 2);
    assert_ne!(score.parts()[0].id(), score.parts()[1].id());
    assert_eq!(score.parts()[0].staves().len(), 2);
    let staff = &score.parts()[0].staves()[0];
    assert_eq!(staff.voices().len(), 2);
    assert_eq!(staff.voices()[0].events()[0].notes().len(), 2);
    assert!(staff.voices()[0].events()[1].is_rest());
    let voice_one =
        librecompose_project_core::VoiceSlot::new(staff.id(), staff.voices()[0].number());
    let measure = project.timeline().measures()[0].id();
    let parts: Vec<_> = project
        .describe_notes()
        .map(|note| (note.part, note.midi().unwrap()))
        .collect();
    assert_eq!(
        parts.iter().map(|(_, midi)| *midi).collect::<Vec<_>>(),
        [60, 64, 67, 48, 58]
    );
    let gaps = project.measure_gaps(voice_one, measure).unwrap();
    assert_eq!(gaps.len(), 1);
    assert_eq!(
        staff.voices()[1].events()[0]
            .position()
            .offset()
            .to_string(),
        "1"
    );
}

#[test]
fn pickup_and_three_triplets_use_exact_quarters() {
    let project = headless(
        r#"<score-partwise version="4.0">
      <part-list><score-part id="rhythm"><part-name>Piano</part-name></score-part></part-list>
      <part id="rhythm">
        <measure number="0" implicit="yes">
          <attributes><divisions>3</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>
          <note><pitch><step>C</step><octave>4</octave></pitch><duration>3</duration><type>quarter</type></note>
        </measure>
        <measure number="1">
          <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>eighth</type><time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification></note>
          <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><type>eighth</type><time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification></note>
          <note><pitch><step>G</step><octave>4</octave></pitch><duration>1</duration><type>eighth</type><time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification></note>
          <note><rest/><duration>9</duration><type>half</type><dot/></note>
        </measure>
      </part></score-partwise>"#,
    );
    let bars = project.timeline().measures();
    assert!(bars[0].is_pickup());
    assert_eq!(bars[0].actual_length().to_string(), "1");
    let second = librecompose_project_core::Occurrence::new(bars[1].id(), 1).unwrap();
    assert_eq!(
        project.timeline().start_of(second).unwrap().to_string(),
        "1"
    );
    let quarters: Vec<_> = project
        .describe_notes()
        .filter(|note| note.position.measure() == bars[1].id())
        .map(|note| (note.position.offset().to_string(), note.length.to_string()))
        .collect();
    assert_eq!(
        quarters,
        [
            ("0".into(), "1/3".into()),
            ("1/3".into(), "1/3".into()),
            ("2/3".into(), "1/3".into())
        ]
    );
}

#[test]
fn preserves_tie_without_a_second_attack_and_reports_undrawn_marks() {
    let source = guitar_xml();
    let first = source.find("<note>\n").unwrap();
    let end = first + source[first..].find("</note>").unwrap() + "</note>".len();
    let note = &source[first..end];
    let rest = "<note><rest/><duration>1</duration><voice>1</voice><type>quarter</type></note>";
    let tied = |direction| {
        note.replace(
            "<duration>1</duration>",
            &format!("<duration>1</duration><tie type=\"{direction}\"/>"),
        )
    };
    let first_bar = format!(
        "<barline location=\"left\"><repeat direction=\"forward\"/></barline><sound tempo=\"90\"/>{}{}",
        rest.repeat(3),
        tied("start")
    );
    let second_bar = format!(
        "<measure number=\"2\">{}<direction><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>72</per-minute></metronome><dynamics><mf/></dynamics></direction-type></direction>{}<barline><repeat direction=\"backward\" times=\"2\"/></barline></measure>",
        tied("stop"),
        rest.repeat(3)
    );
    let source = format!(
        "{}{}\n</measure>{second_bar}</part></score-partwise>",
        &source[..first],
        first_bar
    );
    let candidate = xml(&source);
    assert_eq!(
        candidate.report.fatal, 0,
        "{:?}",
        candidate.report.diagnostics
    );
    assert!(!candidate.report.editable);
    for code in [
        "tieDisplay",
        "tempoDisplay",
        "repeatDisplay",
        "dynamicDisplay",
    ] {
        assert!(
            candidate
                .report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code),
            "{code}"
        );
    }
    let project = candidate.project.unwrap();
    assert_eq!(project.describe_notes().count(), 2);
    assert_eq!(project.score().unwrap().ties().len(), 1);
    assert_eq!(project.playback_entries(), Some(1));
    assert_eq!(project.timeline().repeat_markers().len(), 2);
    let tempo: Vec<_> = project
        .timeline()
        .written_tempos()
        .iter()
        .map(|tempo| {
            (
                tempo.position().offset().to_string(),
                tempo.mark().per_minute().to_string(),
            )
        })
        .collect();
    assert_eq!(
        tempo,
        [("0".into(), "90".into()), ("1".into(), "72".into())]
    );
}

#[test]
fn unpitched_sound_keeps_name_and_separate_midi() {
    let source = r#"<score-partwise version="4.0">
      <part-list><score-part id="drums"><part-name>Drums</part-name>
        <score-instrument id="snare"><instrument-name>Snare</instrument-name></score-instrument>
        <midi-instrument id="snare"><midi-unpitched>39</midi-unpitched></midi-instrument>
      </score-part></part-list>
      <part id="drums"><measure number="1">
        <attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time><clef><sign>percussion</sign></clef></attributes>
        <note><unpitched><display-step>C</display-step><display-octave>4</display-octave></unpitched><duration>1</duration><instrument id="snare"/><type>quarter</type></note>
        <note><rest/><duration>3</duration><type>half</type><dot/></note>
      </measure></part></score-partwise>"#;
    let project = headless(source);
    let note = project.describe_notes().next().unwrap();
    assert_eq!(note.percussion().unwrap().1, "Snare");
    assert!(note.written().is_none());
    assert_eq!(note.midi(), Some(38));
}

#[test]
fn structural_and_musical_refusals_do_not_yield_candidates() {
    let source = guitar_xml();
    let omit_tuning = {
        let start = source.find("<staff-details>").unwrap();
        let end = source.find("</staff-details>").unwrap() + "</staff-details>".len();
        format!("{}{}", &source[..start], &source[end..])
    };
    for (input, code) in [
        (omit_tuning, "missingTuning"),
        (
            source.replace("<step>E</step>", "<step>E</step><alter>0.5</alter>"),
            "unsupportedAlteration",
        ),
        (
            source.replace("<step>E</step>", "<step>E</step><alter>--1</alter>"),
            "invalidXmlNumber",
        ),
        (
            source.replace("<duration>1</duration>", "<duration>2</duration>"),
            "rhythmMismatch",
        ),
        (
            source.replace(
                "<note>\n",
                "<backup><duration>1</duration></backup><note>\n",
            ),
            "cursorUnderflow",
        ),
        (source.replace("<note>\n", "<note><chord/>\n"), "chordOnset"),
        (
            source.replace("<measure number=\"1\">", "<measure number=\"1\"><harmony/>"),
            "unsupportedMeasureElement",
        ),
        (
            source.replace("</score-partwise>", "</score-timewise>"),
            "malformedXml",
        ),
        (
            source.replace(
                "<score-partwise",
                "<!DOCTYPE score-partwise SYSTEM \"file:///s3-invalid.xml\"><score-partwise",
            ),
            "xmlExternalContent",
        ),
        (
            source.replace("<part-name>Guitar", "<part-name>&external;"),
            "xmlReference",
        ),
    ] {
        let result = xml(&input);
        assert_eq!(
            result.report.fatal, 1,
            "{code}: {:?}",
            result.report.diagnostics
        );
        assert!(!result.report.editable, "{code}");
        assert!(result.project.is_none(), "{code}");
        assert!(
            result
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == code),
            "{code}: {:?}",
            result.report.diagnostics
        );
    }
}

#[test]
fn fatal_after_report_limit_still_blocks_acceptance() {
    let source = guitar_xml()
        .replace(
            "<attributes>",
            &format!("{}<attributes>", "<print/>".repeat(101)),
        )
        .replace("<step>E</step>", "<step>E</step><alter>0.5</alter>");
    let result = xml(&source);
    assert_eq!(result.report.diagnostics.len(), 100);
    assert_eq!(
        (
            result.report.losses,
            result.report.fatal,
            result.report.omitted
        ),
        (101, 1, 2)
    );
    assert!(!result.report.editable);
    assert!(result.project.is_none());
}

#[test]
fn source_and_xml_structure_limits_have_adjacent_controls() {
    use librecompose_desktop_session::import::{SOURCE_LIMIT, xml::read_tree};
    let source = guitar_xml();
    let with_padding = |padding| {
        source.replace(
            "<score-partwise",
            &format!("<!--{}--><score-partwise", "a".repeat(padding)),
        )
    };
    let exact = with_padding(SOURCE_LIMIT - source.len() - "<!---->".len());
    assert_eq!(exact.len(), SOURCE_LIMIT);
    assert!(xml(&exact).report.editable);
    let oversized = xml(&format!("{exact} "));
    assert_eq!(oversized.report.diagnostics[0].code, "sourceLimit");
    let deep = |levels| format!("{}<a/>{}", "<a>".repeat(levels), "</a>".repeat(levels));
    assert!(read_tree(deep(63).as_bytes()).is_ok());
    assert_eq!(
        read_tree(deep(64).as_bytes()).unwrap_err().code,
        "xmlStructureLimit"
    );
    let many = |count| format!("<a>{}</a>", "<b/>".repeat(count));
    assert!(read_tree(many(249_999).as_bytes()).is_ok());
    assert_eq!(
        read_tree(many(250_000).as_bytes()).unwrap_err().code,
        "xmlStructureLimit"
    );
}

#[test]
fn empty_guitar_measure_and_corrupt_diagnostic_counts_cannot_be_accepted() {
    let source = guitar_xml().replace(
        "</part>",
        "<measure number=\"2\"><forward><duration>4</duration></forward></measure></part>",
    );
    let review = xml(&source);
    assert!(review.project.is_some());
    assert!(!review.report.editable);
    assert!(
        review
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "emptyMeasure")
    );

    let mut wire = serde_json::to_value(parse_xml_or_mxl("guitar.musicxml", GUITAR_XML)).unwrap();
    wire["report"]["losses"] = 1.into();
    wire["report"]["diagnostics"] =
        serde_json::json!([{"severity":"fatal", "code":"test", "message":"test", "location":null}]);
    let result = serde_json::from_value::<librecompose_desktop_session::import::Candidate>(wire)
        .unwrap()
        .prepare();
    assert!(!result.report.editable);
    assert!(result.project.is_none());
}

#[test]
fn a_zip_cannot_claim_both_mxl_and_guitar_pro() {
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [
        (
            "META-INF/container.xml",
            br#"<container><rootfiles><rootfile full-path="guitar.musicxml"/></rootfiles></container>"#.as_slice(),
        ),
        ("guitar.musicxml", GUITAR_XML),
        ("Content/score.gpif", b"<GPIF/>"),
        ("VERSION", b"7.0"),
    ] {
        archive.start_file(name, SimpleFileOptions::default()).unwrap();
        archive.write_all(data).unwrap();
    }
    let bytes = archive.finish().unwrap().into_inner();
    let candidate = parse_xml_or_mxl("hybrid.mxl", &bytes).prepare();
    assert!(candidate.project.is_none());
    assert_eq!(candidate.report.diagnostics[0].code, "conflictingFormats");
}

#[test]
fn invalid_group_rest_cursor_transposition_and_namespace_refuse_installation() {
    let source = guitar_xml();
    let octave = "<transpose><diatonic>0</diatonic><chromatic>0</chromatic><octave-change>-1</octave-change></transpose>";
    let concert = "<transpose><diatonic>0</diatonic><chromatic>0</chromatic></transpose>";
    let conflicting = source.replacen(octave, concert, 1).replacen("<note><rest/>", &format!("<backup><duration>1</duration></backup><attributes>{octave}</attributes><forward><duration>1</duration></forward><note><rest/>"), 1);
    for (input, code) in [
        (source.replacen("</technical>", "</technical><tuplet type=\"start\"/>", 1), "unsupportedTupletGrouping"),
        (source.replacen("<rest/>", "<rest measure=\"yes\"/>", 1), "invalidMeasureRest"),
        (source.replacen("<key>", "<key print-object=\"no\">", 1), "unsupportedXmlAttribute"),
        (conflicting, "transpositionChange"),
        (source.replacen("</attributes>", "</attributes><forward><duration>1</duration><voice>2</voice><staff>2</staff></forward><backup><duration>1</duration></backup>", 1), "missingStaff"),
        (source.replacen("<score-partwise version=\"4.0\">", "<score-partwise version=\"4.0\" xmlns=\"urn:not-a-score\">", 1), "unsupportedXmlNamespace"),
        (source.replacen("<pitch>", "<pitch xmlns=\"urn:not-a-score\">", 1), "unsupportedXmlNamespace"),
        (source.replacen("<part-list>", "<defaults><concert-score/></defaults><part-list>", 1), "unsupportedConcertScore"),
    ] {
        let result = xml(&input);
        assert!(!result.report.editable, "{code}: {:?}", result.report);
        assert_eq!(result.report.fatal, 1, "{code}: {:?}", result.report);
        assert!(result.project.is_none(), "{code}: {:?}", result.report);
        assert!(result.report.diagnostics.iter().any(|issue| issue.code == code), "{code}: {:?}", result.report.diagnostics);
    }
    let explicit_voice = source.replacen("</attributes>", "</attributes><forward><duration>1</duration><voice>2</voice><staff>1</staff></forward><backup><duration>1</duration></backup>", 1);
    let review = xml(&explicit_voice);
    assert!(!review.report.editable);
    assert_eq!(review.report.fatal, 0);
    let project = review.project.unwrap();
    let voices = project.score().unwrap().parts()[0].staves()[0].voices();
    assert_eq!(voices[1].number().get(), 2);
    assert!(voices[1].events().is_empty());

    let flute = source.replacen("</score-part>", r#"<score-instrument id="flute"><instrument-name>Flute</instrument-name></score-instrument><midi-instrument id="flute"><midi-program>74</midi-program></midi-instrument></score-part>"#, 1);
    let review = xml(&flute);
    assert!(!review.report.editable);
    assert_eq!(review.report.fatal, 0);
    assert!(
        review
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "instrumentProgramConflict")
    );
    assert_eq!(
        review
            .project
            .unwrap()
            .describe_notes()
            .next()
            .unwrap()
            .midi(),
        Some(64)
    );

    let start = source.find("<note>").unwrap();
    let end = source.find("</measure>").unwrap();
    let full_bar = format!(
        "{}<note><rest measure=\"yes\"/><duration>4</duration></note>{}",
        &source[..start],
        &source[end..]
    );
    let positive = xml(&full_bar);
    assert!(positive.report.editable, "{:?}", positive.report);
    let project = positive.project.unwrap();
    let rests = project.score().unwrap().parts()[0].staves()[0].voices()[0].events();
    assert_eq!(rests.len(), 1);
    assert!(rests[0].is_rest());
    assert_eq!(rests[0].length().to_string(), "4");
}
