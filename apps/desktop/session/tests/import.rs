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
    let fatal = result
        .report
        .diagnostics
        .iter()
        .find(|issue| issue.severity == librecompose_desktop_session::import::Severity::Fatal)
        .unwrap();
    assert_eq!(fatal.code, "unsupportedAlteration");
    assert!(fatal.message.contains("whole semitone"));
    let location = fatal.location.unwrap();
    assert_eq!(
        (
            location.part,
            location.staff,
            location.measure,
            location.element
        ),
        (1, 1, 1, 103)
    );

    for count in [99, 100, 101] {
        let source = guitar_xml().replacen(
            "<attributes>",
            &format!("{}<attributes>", "<print/>".repeat(count)),
            1,
        );
        let result = xml(&source);
        assert!(result.report.editable, "{:?}", result.report);
        assert_eq!(result.report.fatal, 0);
        assert_eq!(result.report.losses, count as u32);
        assert_eq!(result.report.diagnostics.len(), count.min(100));
        assert_eq!(result.report.omitted, count.saturating_sub(100) as u32);
    }
}

#[test]
fn the_diagnostic_cap_keeps_the_first_editing_refusal_from_either_phase() {
    use librecompose_desktop_session::import::{Candidate, Severity};

    let plain = guitar_xml();
    let capped = |source: &str, count| {
        source.replacen(
            "<attributes>",
            &format!("{}<attributes>", "<print/>".repeat(count)),
            1,
        )
    };
    let decode = |source: &str| {
        let candidate = parse_xml_or_mxl("cap.musicxml", source.as_bytes());
        serde_json::from_slice::<Candidate>(&serde_json::to_vec(&candidate).unwrap()).unwrap()
    };
    let tab = plain.replacen(
        "</note>",
        "</note><attributes><clef><sign>TAB</sign><line>5</line></clef></attributes>",
        1,
    );
    let bar = plain.replacen(
        "</note>",
        "</note><barline location=\"middle\"><bar-style>light-light</bar-style></barline>",
        1,
    );
    let sound = plain.replacen("<note>", "<sound tempo=\"90\"/><note>", 1);
    for (source, code) in [
        (&tab, "tabClefTransition"),
        (&bar, "interiorBarline"),
        (&sound, "tempoDisplay"),
    ] {
        for count in [99, 100, 101] {
            let result = decode(&capped(source, count)).prepare();
            let report = result.report;
            assert!(result.project.is_some());
            assert!(!report.editable);
            assert_eq!(
                (report.losses, report.fatal, report.omitted),
                (count as u32 + 1, 0, count as u32 - 99)
            );
            assert_eq!(report.diagnostics.len(), 100);
            let cause = &report.diagnostics[0];
            assert!(cause.review_only_cause);
            assert_eq!(cause.code, code);
            assert_eq!(cause.location.unwrap().measure, 1);
        }
    }

    let both = capped(&tab, 100).replacen("<rest/>", "<rest>pause</rest>", 1);
    let result = decode(&both).prepare();
    let report = result.report;
    assert!(result.project.is_none());
    assert_eq!((report.losses, report.fatal, report.omitted), (101, 1, 2));
    assert_eq!(report.diagnostics.len(), 100);
    assert!(report.diagnostics[0].review_only_cause);
    assert_eq!(report.diagnostics[0].code, "tabClefTransition");
    let fatal = report
        .diagnostics
        .iter()
        .find(|issue| issue.severity == Severity::Fatal)
        .unwrap();
    assert_eq!(fatal.code, "mixedXmlContent");
    assert_eq!(fatal.location.unwrap().measure, 1);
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

fn capo_setup(fret: u8) -> String {
    format!("<attributes><staff-details><capo>{fret}</capo></staff-details></attributes>")
}

fn capo_after_first_note(source: &str, fret: u8) -> String {
    source.replacen(
        "</note>",
        &format!("</note><backup><duration>1</duration></backup>{}<forward><duration>1</duration></forward>", capo_setup(fret)),
        1,
    )
}

#[cfg(target_os = "linux")]
#[test]
fn conflicting_capo_keeps_the_edited_host_and_both_history_stacks() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use librecompose_desktop_session::Host;
    use serde_json::{Value as Json, json};
    use std::{
        thread,
        time::{Duration, Instant},
    };

    fn call(host: &mut Host, request: Json) -> Json {
        serde_json::from_str(&host.answer(&request.to_string())).unwrap()
    }

    fn ok(response: Json) -> Json {
        response
            .get("ok")
            .unwrap_or_else(|| panic!("expected a successful reply: {response}"))
            .clone()
    }

    let source = guitar_xml();
    let early = source.replacen("<attributes>", &format!("{}<attributes>", capo_setup(2)), 1);
    let late = capo_after_first_note(&source.replace("<capo>0</capo>", "<capo>2</capo>"), 0);
    for input in [early, late] {
        let mut host = Host::default();
        let value = json!({"base":"quarter","dots":0,"tuplet":null});
        let mut view =
            json!({"first":1,"count":1,"step":value,"staff":null,"voice":1,"caret":null});
        let blank = ok(call(
            &mut host,
            json!({"call":"open", "score":"guitar", "page":view}),
        ));
        let session = blank["score"]["session"].clone();
        let measure = blank["score"]["measures"][0]["measure"].clone();
        view["caret"] = json!({"measure":measure,"onset":"0"});
        let insert = |onset, fret| {
            json!({"do":"edit","edits":[{
                "do":"insertFret", "at":{"staff":blank["staff"],"measure":measure,"voice":1,"onset":onset},
                "value":value,"stop":{"string":1,"fret":fret}
            }]})
        };
        let submit = |host: &mut Host, page: &Json, operation: u128, action: Json| {
            let response = ok(call(
                host,
                json!({"call":"submit","page":view,"intent":{
                    "session":session,"expected":page["score"]["revision"],"operation":format!("{operation:032x}"),"action":action
                }}),
            ));
            assert_eq!(response["reply"]["result"], "done", "{response}");
            response["page"].clone()
        };
        let first = submit(&mut host, &blank, 1, insert("0", 2));
        let second = submit(&mut host, &first, 2, insert("1", 3));
        submit(&mut host, &second, 3, json!({"do":"undo"}));
        let read = |host: &mut Host| {
            ok(call(
                host,
                json!({"call":"read","session":session,"page":view}),
            ))
        };
        let before = read(&mut host);
        assert_eq!(before["canUndo"], true);
        assert_eq!(before["canRedo"], true);
        let selected = before["caret"].as_u64().unwrap() as usize;
        assert!(before["stops"][selected]["event"].is_string());

        let token = ok(call(&mut host, json!({"call":"importStart","session":session,"generation":"1",
            "revision":before["score"]["revision"], "name":"conflicting-capo.musicxml","size":input.len() })))["token"].clone();
        ok(call(
            &mut host,
            json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(input)}),
        ));
        ok(call(
            &mut host,
            json!({"call":"importFinish","token":token}),
        ));
        let end = Instant::now() + Duration::from_secs(12);
        let report = loop {
            let result = ok(call(
                &mut host,
                json!({"call":"importStatus","token":token}),
            ));
            match result["state"].as_str() {
                Some("review") => break result["report"].clone(),
                Some("parsing") if Instant::now() < end => thread::sleep(Duration::from_millis(5)),
                _ => panic!("expected a reviewed candidate: {result}"),
            }
        };
        assert_eq!(read(&mut host), before);
        let accepted = call(
            &mut host,
            json!({"call":"importAccept","token":token,"operation":format!("{:032x}",4)}),
        );
        assert_eq!(
            accepted["error"]["reason"], "importNotEditable",
            "unexpected acceptance: {accepted}; {report}"
        );
        assert_eq!(report["editable"], false);
        assert_eq!(report["diagnostics"][0]["code"], "capoChange");
        assert_eq!(report["diagnostics"][0]["location"]["measure"], 1);
        assert_eq!(read(&mut host), before);

        let redone = submit(&mut host, &before, 5, json!({"do":"redo"}));
        assert_eq!(redone["score"]["parts"], second["score"]["parts"]);
        let undone = submit(&mut host, &redone, 6, json!({"do":"undo"}));
        assert_eq!(undone["score"]["parts"], before["score"]["parts"]);
        let empty = submit(&mut host, &undone, 7, json!({"do":"undo"}));
        assert_eq!(empty["score"]["parts"], blank["score"]["parts"]);
    }
}

#[test]
fn capo_setup_is_fixed_once_notes_use_it() {
    let source = guitar_xml();
    let absent = source.replace("<capo>0</capo>", "");
    let repeated_early =
        source.replacen("<attributes>", &format!("{}<attributes>", capo_setup(0)), 1);
    for input in [
        absent.clone(),
        repeated_early,
        capo_after_first_note(source, 0),
        capo_after_first_note(&absent, 0),
    ] {
        let result = xml(&input);
        assert!(result.report.editable, "{:?}", result.report);
        let project = result.project.unwrap();
        let note = project.describe_notes().next().unwrap();
        assert_eq!(note.midi(), Some(64));
        assert_eq!(note.capo().unwrap().fret(), 0);
    }
    let fretted = absent.replace(
        "<pitch><step>E</step><octave>5</octave></pitch>",
        "<pitch><step>F</step><alter>1</alter><octave>5</octave></pitch>",
    );
    let fits_later_but_not_initial = capo_after_first_note(&fretted, 2);
    let late_no_rewind = source.replacen("</note>", &format!("</note>{}", capo_setup(2)), 1);
    for (input, message) in [
        (
            fits_later_but_not_initial,
            "Capo fret 2 is declared after the initial setup",
        ),
        (
            late_no_rewind,
            "The capo declarations conflict: fret 0 and fret 2",
        ),
    ] {
        let result = xml(&input);
        assert!(result.project.is_none());
        assert!(!result.report.editable);
        assert_eq!(result.report.fatal, 1);
        let issue = &result.report.diagnostics[0];
        assert_eq!(issue.code, "capoChange");
        assert!(issue.message.starts_with(message), "{}", issue.message);
        assert_eq!(issue.location.unwrap().measure, 1);
    }
    let raised = fretted.replace("</staff-details>", "<capo>2</capo></staff-details>");
    let repeated_raised = capo_after_first_note(&raised, 2);
    let project = headless(&repeated_raised);
    let note = project.describe_notes().next().unwrap();
    assert_eq!(note.midi(), Some(66));
    assert_eq!(note.fingering().unwrap().fret().get(), 0);
}

#[test]
fn tab_transitions_and_interior_barlines_stay_review_only_in_xml_and_mxl() {
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;

    const TAB: &str = "<clef><sign>TAB</sign><line>5</line></clef>";
    const TREBLE: &str =
        "<clef><sign>G</sign><line>2</line><clef-octave-change>-1</clef-octave-change></clef>";
    let source = guitar_xml();
    assert!(source.contains(TREBLE));
    let initial_tab = source.replace(TREBLE, TAB);
    let after_note =
        |source: &str, markup: &str| source.replacen("</note>", &format!("</note>{markup}"), 1);
    let to_tab = after_note(source, &format!("<attributes>{TAB}</attributes>"));
    let to_staff = after_note(&initial_tab, &format!("<attributes>{TREBLE}</attributes>"));
    let middle_barline = after_note(
        source,
        "<barline location=\"middle\"><bar-style>light-light</bar-style></barline>",
    );
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [
        ("META-INF/container.xml", br#"<container><rootfiles><rootfile full-path="guitar.musicxml"/></rootfiles></container>"#.as_slice()),
        ("guitar.musicxml", to_tab.as_bytes()),
    ] {
        archive.start_file(name, SimpleFileOptions::default()).unwrap();
        archive.write_all(data).unwrap();
    }
    let mxl = archive.finish().unwrap().into_inner();
    for (name, data, code, staff) in [
        ("tab.musicxml", to_tab.as_bytes(), "tabClefTransition", 1),
        ("tab.mxl", mxl.as_slice(), "tabClefTransition", 1),
        (
            "staff.musicxml",
            to_staff.as_bytes(),
            "tabClefTransition",
            1,
        ),
        (
            "barline.musicxml",
            middle_barline.as_bytes(),
            "interiorBarline",
            0,
        ),
    ] {
        let result = parse_xml_or_mxl(name, data).prepare();
        assert!(!result.report.editable);
        assert_eq!(result.report.fatal, 0, "{name}: {:?}", result.report);
        assert_eq!(
            result
                .project
                .unwrap()
                .describe_notes()
                .next()
                .unwrap()
                .midi(),
            Some(64)
        );
        let location = result
            .report
            .diagnostics
            .iter()
            .find(|issue| issue.code == code)
            .unwrap()
            .location
            .unwrap();
        assert_eq!(
            (
                location.part,
                location.staff,
                location.measure,
                location.element
            ),
            (1, staff, 1, 3)
        );
    }
    let boundary_style = source.replace(
        "</measure>",
        "<barline location=\"right\"><bar-style>light-light</bar-style></barline></measure>",
    );
    for (source, code) in [
        (initial_tab, "tabClef"),
        (boundary_style, "barlineStyle"),
        (
            source.replacen("</attributes>", "</attributes><print/>", 1),
            "pageLayout",
        ),
    ] {
        let result = xml(&source);
        assert!(result.report.editable, "{:?}", result.report);
        assert!(
            result
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == code)
        );
    }
}

#[test]
fn empty_musicxml_markers_require_empty_content() {
    let source = guitar_xml();
    let rest = |element| source.replacen("<rest/>", element, 1);
    let note = |marker| source.replacen("<note>", &format!("<note>{marker}"), 1);
    for (input, code) in [
        (rest("<rest>pause</rest>"), "mixedXmlContent"),
        (rest("<rest>&#xA0;</rest>"), "mixedXmlContent"),
        (rest("<rest><display-step>C</display-step></rest>"), "invalidRest"),
        (rest("<rest><display-step>C</display-step><display-octave>4</display-octave></rest>"), "unsupportedRestPlacement"),
        (note("<dot>point</dot>"), "nonemptyMarker"),
        (note("<chord>together</chord>"), "nonemptyMarker"),
        (note("<grace><unexpected/></grace>"), "nonemptyMarker"),
        (note("<tie type=\"start\">hold</tie>"), "nonemptyMarker"),
        (source.replacen("<attributes>", "<barline location=\"left\"><repeat direction=\"forward\">again</repeat></barline><attributes>", 1), "nonemptyMarker"),
    ] {
        let result = xml(&input);
        assert!(!result.report.editable);
        assert_eq!(result.report.fatal, 1);
        assert_eq!(result.report.diagnostics[0].code, code, "{:?}", result.report);
        assert!(result.project.is_none());
    }
    let result = xml(&rest("<rest>\n\t \r</rest>"));
    assert!(result.report.editable, "{:?}", result.report);
    assert_eq!(result.report.losses, 0);
    let label = librecompose_desktop_session::import::xml::read_tree(
        "<label> \t&#xA0;Élan&#xA0;\n</label>".as_bytes(),
    )
    .unwrap();
    assert_eq!(label.text(), "\u{a0}Élan\u{a0}");
}

#[test]
fn tempo_offsets_keep_written_and_sounding_positions_distinct() {
    const PRINTED: &str = "<direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>90</per-minute></metronome></direction-type>";
    const DYNAMIC: &str = "<direction-type><dynamics><mf/></dynamics></direction-type>";
    const SOUND: &str = "<sound tempo=\"90\"/>";
    let source = guitar_xml();
    let direction = |printed, offset, sound| {
        source.replacen(
            "<note>",
            &format!("<direction>{printed}{offset}{sound}</direction><note>"),
            1,
        )
    };
    for (offset, code) in [
        ("<offset sound=\"no\">1</offset>", "tempoPositionConflict"),
        ("<offset>1</offset>", "tempoPositionConflict"),
        (
            "<offset sound=\"true\">1</offset>",
            "invalidDirectionOffset",
        ),
    ] {
        let result = xml(&direction(PRINTED, offset, SOUND));
        assert!(!result.report.editable);
        assert!(result.project.is_none());
        let issue = &result.report.diagnostics[0];
        assert_eq!(issue.code, code);
        let location = issue.location.unwrap();
        assert_eq!(
            (location.part, location.measure, location.element),
            (1, 1, 2)
        );
    }
    for (input, onset) in [
        (
            direction(PRINTED, "<offset sound=\"yes\">1</offset>", SOUND),
            "1",
        ),
        (direction(PRINTED, "<offset>0</offset>", SOUND), "0"),
        (direction(PRINTED, "<offset>1</offset>", ""), "1"),
        (direction(DYNAMIC, "<offset>1</offset>", SOUND), "0"),
        (
            direction(DYNAMIC, "<offset sound=\"no\">1</offset>", SOUND),
            "0",
        ),
        (
            direction(DYNAMIC, "<offset sound=\"yes\">1</offset>", SOUND),
            "1",
        ),
        (
            source.replacen("</note>", &format!("</note>{SOUND}"), 1),
            "1",
        ),
        (
            source.replacen(
                "</note>",
                &format!(
                    "</note><direction>{PRINTED}<offset sound=\"no\">0</offset>{SOUND}</direction>"
                ),
                1,
            ),
            "1",
        ),
    ] {
        let result = xml(&input);
        assert!(!result.report.editable);
        assert_eq!(result.report.fatal, 0, "{:?}", result.report);
        assert!(
            result
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == "tempoDisplay")
        );
        let project = result.project.unwrap();
        let [tempo] = project.timeline().written_tempos() else {
            panic!("expected one retained tempo");
        };
        assert_eq!(tempo.position().offset().to_string(), onset);
        assert_eq!(tempo.mark().per_minute().to_string(), "90");
        if input.contains(DYNAMIC) {
            let [dynamic] = project.score().unwrap().parts()[0].staves()[0].dynamics() else {
                panic!("expected one retained dynamic");
            };
            assert_eq!(dynamic.dynamic(), librecompose_project_core::Dynamic::Mf);
            assert_eq!(dynamic.position().offset().to_string(), "1");
        }
    }

    for (input, code) in [
        (direction("", "", ""), "missingXmlField"),
        (
            direction("<direction-type/>", "", ""),
            "invalidDirectionType",
        ),
        (
            direction("", "<offset>1</offset>", SOUND),
            "missingXmlField",
        ),
    ] {
        let result = xml(&input);
        assert!(result.project.is_none());
        assert!(!result.report.editable);
        assert_eq!(result.report.fatal, 1);
        let issue = &result.report.diagnostics[0];
        assert_eq!(issue.code, code);
        assert!(issue.message.contains("direction-type"));
        assert_eq!(issue.location.unwrap().measure, 1);
    }
}

fn interchange_mxl(score: &str) -> Vec<u8> {
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;

    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [
        (
            "META-INF/container.xml",
            r#"<container><rootfiles><rootfile full-path="exercise.musicxml"/></rootfiles></container>"#,
        ),
        ("exercise.musicxml", score),
    ] {
        archive
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(data.as_bytes()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

#[test]
fn interchange_reports_omitted_part_labels_without_blocking() {
    let source = guitar_xml();
    for (label, losses) in [
        ("<part-name>Guitar</part-name>", 0),
        ("<part-name>Lead Solo</part-name>", 1),
        (
            "<part-name>Guitar</part-name><part-abbreviation>Gtr.</part-abbreviation>",
            1,
        ),
        (
            "<part-name>Lead Solo</part-name><part-abbreviation>Lead</part-abbreviation>",
            1,
        ),
    ] {
        let renamed = source.replace("<part-name>Guitar</part-name>", label);
        let packed = interchange_mxl(&renamed);
        for (name, data) in [
            ("exercise.musicxml", renamed.as_bytes()),
            ("exercise.mxl", packed.as_slice()),
        ] {
            let result = parse_xml_or_mxl(name, data).prepare();
            assert!(result.report.editable, "{:?}", result.report);
            assert_eq!(result.report.fatal, 0, "{label}");
            assert_eq!(result.report.losses, losses, "{label}");
            if losses == 1 {
                let [issue] = result.report.diagnostics.as_slice() else {
                    panic!("Expected one disclosure: {:?}", result.report);
                };
                assert_eq!(issue.code, "partLabel");
                assert!(!issue.review_only_cause);
                assert_eq!(issue.location.unwrap().part, 1);
            }
            let project = result.project.unwrap();
            let note = project.describe_notes().next().unwrap();
            assert_eq!(note.midi(), Some(64));
            assert_eq!(note.fingering().unwrap().string().get(), 1);
        }
    }
}

#[test]
fn interchange_locates_a_label_on_the_second_declared_part() {
    let source = guitar_xml();
    let part_start = source.find(r#"<part id="guitar">"#).unwrap();
    let part_end = source.find("</part>").unwrap() + "</part>".len();
    let second = source[part_start..part_end].replace(r#"id="guitar""#, r#"id="second""#);
    let source = source
        .replace(
            "</part-list>",
            r#"<score-part id="second"><part-name>Lead Solo</part-name></score-part></part-list>"#,
        )
        .replace("</score-partwise>", &format!("{second}</score-partwise>"));
    let result = xml(&source);
    let [notice] = result
        .report
        .diagnostics
        .iter()
        .filter(|issue| issue.code == "partLabel")
        .collect::<Vec<_>>()[..]
    else {
        panic!("Expected one label notice: {:?}", result.report);
    };
    assert_eq!(
        notice.location.unwrap(),
        librecompose_desktop_session::import::Location {
            part: 2,
            ..Default::default()
        },
    );
    assert!(!notice.review_only_cause);
    assert!(!result.report.editable);
    assert_eq!(result.report.fatal, 0);
    assert_eq!(result.project.unwrap().describe_notes().count(), 2);
}

#[test]
fn interchange_accepts_the_exporters_octave_only_transposition() {
    let source = guitar_xml();
    let octave_only = source.replace("<diatonic>0</diatonic>", "");
    assert!(octave_only.contains(
        "<transpose><chromatic>0</chromatic><octave-change>-1</octave-change></transpose>"
    ));
    let packed = interchange_mxl(&octave_only);
    for (name, bytes) in [
        ("explicit.musicxml", source.as_bytes()),
        ("octave-only.musicxml", octave_only.as_bytes()),
        ("octave-only.mxl", packed.as_slice()),
    ] {
        let result = parse_xml_or_mxl(name, bytes).prepare();
        assert!(result.report.editable, "{name}: {:?}", result.report);
        assert_eq!(result.report.losses, 0);
        let project = result.project.unwrap();
        let note = project.describe_notes().next().unwrap();
        let written = note.written().unwrap();
        assert_eq!(written.step(), Step::E);
        assert_eq!(written.octave(), 5);
        assert_eq!(note.midi(), Some(64));
        let stop = note.fingering().unwrap();
        assert_eq!((stop.string().get(), stop.fret().get()), (1, 0));
        let events = project.score().unwrap().parts()[0].staves()[0].voices()[0].events();
        assert_eq!(events.len(), 4);
        for (index, event) in events.iter().enumerate() {
            assert_eq!(event.position().offset().to_string(), index.to_string());
            assert_eq!(event.length().value().to_string(), "1");
            assert_eq!(event.notes().len(), usize::from(index == 0));
        }
    }
}

#[test]
fn interchange_refuses_ambiguous_or_invalid_transposition() {
    let source = guitar_xml();
    let original = "<transpose><diatonic>0</diatonic><chromatic>0</chromatic><octave-change>-1</octave-change></transpose>";
    assert!(source.contains(original));
    for (fields, code) in [
        ("<octave-change>-1</octave-change>", "missingXmlField"),
        (
            "<chromatic>1</chromatic><octave-change>-1</octave-change>",
            "ambiguousTransposition",
        ),
        (
            "<diatonic>0</diatonic><diatonic>0</diatonic><chromatic>0</chromatic>",
            "duplicateXmlField",
        ),
        (
            "<diatonic>unknown</diatonic><chromatic>0</chromatic>",
            "invalidXmlNumber",
        ),
        (
            "<chromatic>0</chromatic><octave-change>32767</octave-change>",
            "transpositionRange",
        ),
    ] {
        let result = xml(&source.replace(original, &format!("<transpose>{fields}</transpose>")));
        assert!(!result.report.editable, "{fields}: {:?}", result.report);
        assert!(result.project.is_none(), "{fields}");
        assert_eq!(result.report.diagnostics[0].code, code, "{fields}");
        assert_eq!(
            result.report.diagnostics[0].location.unwrap().measure,
            1,
            "{fields}"
        );
    }

    let wrong_stop = source
        .replace("<diatonic>0</diatonic>", "")
        .replace("<string>1</string>", "<string>2</string>");
    let result = xml(&wrong_stop);
    assert!(!result.report.editable, "{:?}", result.report);
    assert!(
        result
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "fingeringConflict")
    );
}

#[test]
fn interchange_keeps_document_type_and_processing_instruction_refusals() {
    assert!(xml(guitar_xml()).report.editable);
    for declaration in [
        r#"<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">"#,
        r#"<!DOCTYPE score-partwise [<!ENTITY example "Guitar">]>"#,
        r#"<?source exercise?>"#,
    ] {
        let source = guitar_xml().replace(
            "<score-partwise",
            &format!("{declaration}\n<score-partwise"),
        );
        let packed = interchange_mxl(&source);
        for (name, bytes) in [
            ("exercise.musicxml", source.as_bytes()),
            ("exercise.mxl", packed.as_slice()),
        ] {
            let result = parse_xml_or_mxl(name, bytes).prepare();
            assert!(!result.report.editable, "{declaration}");
            assert!(result.project.is_none(), "{declaration}");
            let [issue] = result.report.diagnostics.as_slice() else {
                panic!("Unexpected report: {:?}", result.report);
            };
            assert_eq!(issue.code, "xmlExternalContent", "{declaration}");
        }
    }
}

#[test]
fn explicit_minor_in_musicxml_and_mxl_discloses_the_mode_but_keeps_written_music() {
    let source = guitar_xml();
    for (mode, losses) in [
        ("<mode>major</mode>", 0),
        ("<mode>minor</mode>", 1),
        ("", 0),
    ] {
        let score = source.replace("<mode>major</mode>", mode);
        let packed = interchange_mxl(&score);
        for (name, data) in [
            ("exercise.musicxml", score.as_bytes()),
            ("exercise.mxl", packed.as_slice()),
        ] {
            let result = parse_xml_or_mxl(name, data).prepare();
            assert!(result.report.editable, "{name} {mode}: {:?}", result.report);
            assert_eq!(result.report.fatal, 0);
            assert_eq!(result.report.losses, losses);
            if losses == 1 {
                let [notice] = result.report.diagnostics.as_slice() else {
                    panic!("Expected one disclosure: {:?}", result.report);
                };
                assert_eq!(notice.code, "keyMode");
                assert!(!notice.review_only_cause);
                let at = notice.location.unwrap();
                assert_eq!((at.part, at.measure), (1, 1));
                assert!(notice.message.contains("minor"));
                assert!(notice.message.contains("omitted"));
            }
            let project = result.project.unwrap();
            let staff = &project.score().unwrap().parts()[0].staves()[0];
            let measure = project.timeline().measures()[0].id();
            assert_eq!(
                project
                    .written_key_at(staff.id(), measure)
                    .unwrap()
                    .fifths(),
                1
            );
            let note = project.describe_notes().next().unwrap();
            let written = note.written().unwrap();
            assert_eq!((written.step(), written.octave()), (Step::E, 5));
            assert_eq!(note.midi(), Some(64));
            let stop = note.fingering().unwrap();
            assert_eq!((stop.string().get(), stop.fret().get()), (1, 0));
            let events = staff.voices()[0].events();
            assert_eq!(
                events
                    .iter()
                    .map(|event| event.notes().len())
                    .collect::<Vec<_>>(),
                [1, 0, 0, 0]
            );
            assert!(
                events
                    .iter()
                    .all(|event| event.length().value().to_string() == "1")
            );
        }
    }
}

#[test]
fn explicit_minor_does_not_hide_an_independent_musicxml_review_cause() {
    let source = guitar_xml().replace("<mode>major</mode>", "<mode>minor</mode>");
    let rests =
        "<note><rest/><duration>1</duration><voice>1</voice><type>quarter</type></note>".repeat(4);
    let measure = format!(
        "<measure number=\"2\"><attributes><key><fifths>-2</fifths><mode>dorian</mode></key></attributes>{rests}</measure>"
    );
    let source = source.replace("</part>", &format!("{measure}</part>"));
    let result = xml(&source);
    assert!(!result.report.editable);
    assert_eq!(result.report.fatal, 0, "{:?}", result.report);
    let [cause, notice] = result.report.diagnostics.as_slice() else {
        panic!("Expected two mode diagnostics: {:?}", result.report);
    };
    assert_eq!(cause.code, "keyMode");
    assert!(cause.review_only_cause);
    assert!(cause.message.contains("dorian"));
    assert_eq!(cause.location.unwrap().measure, 2);
    assert_eq!(notice.code, "keyMode");
    assert!(!notice.review_only_cause);
    assert!(notice.message.contains("minor"));
    assert_eq!(notice.location.unwrap().measure, 1);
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
        [1, -2]
    );
}

#[test]
fn explicit_minor_still_blocks_a_direct_gp_projection_parse() {
    use librecompose_desktop_session::import::{Source, parse_musicxml};

    let xml = guitar_xml().replace("<mode>major</mode>", "<mode>minor</mode>");
    let source = Source::new(SourceFormat::Gp7, "projection.gp", xml.as_bytes());
    let result = parse_musicxml(source, xml.as_bytes()).prepare();
    assert!(!result.report.editable);
    let issue = &result.report.diagnostics[0];
    assert_eq!(issue.code, "keyMode");
    assert!(issue.review_only_cause);
}
