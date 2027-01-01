use super::*;

const PLAIN: &[u8] = include_bytes!("../../../../../../tests/fixtures/import/transitions/clean.gp");

fn exercise(properties: &str) -> Vec<u8> {
    rewrite_gpif(PLAIN, |gpif| {
        let tag = r#"<Beat id="0">"#;
        assert!(gpif.contains(tag));
        gpif.replace(tag, &format!("{tag}{properties}"))
    })
}

fn rewrite_gpif(bytes: &[u8], rewrite: impl FnOnce(&str) -> String) -> Vec<u8> {
    let source = Archive::read_gp(bytes).unwrap();
    let gpif = std::str::from_utf8(source.get(SCORE_PATH).unwrap()).unwrap();
    let gpif = rewrite(gpif);
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file("VERSION", stored).unwrap();
    zip.write_all(b"7.0").unwrap();
    zip.start_file(SCORE_PATH, stored).unwrap();
    zip.write_all(gpif.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

const UP: &str =
    r#"<Properties><Property name="PickStroke"><Direction>Up</Direction></Property></Properties>"#;

#[test]
fn pick_stroke_keeps_its_written_attack_in_the_rebuilt_project() {
    assert!(parse_gp("plain.gp", PLAIN).prepare().report.editable);
    let marked = parse_gp("marked.gp", &exercise(UP)).prepare();
    assert!(marked.report.editable, "{:?}", marked.report);
    assert!(
        marked
            .report
            .capabilities
            .iter()
            .any(|name| name == "gpPickStroke")
    );
}

#[test]
fn pick_stroke_reader_attests_every_written_beat_and_stop() {
    let source_bytes =
        include_bytes!("../../../../../../tests/fixtures/import/pick-stroke/repeated.gp");
    let mut source = Source::new(SourceFormat::GpFamily, "repeated.gp", source_bytes);
    let archive = Archive::read_gp(source_bytes).unwrap();
    let gpif = archive.get(SCORE_PATH).unwrap();
    let tree = checked_gpif(&mut source, gpif).unwrap();
    let mut review = Review::default();
    let inspected = preflight::check_with_review(&tree, source.format, &mut review).unwrap();
    let container = vibrato::Container::Zip;
    let qualification = pick::qualification(container, &source, &inspected, &review).unwrap();
    let zip = canonical_zip(gpif).unwrap();
    let read = || alpha_tab("gpif", &zip, Some(pick::EVIDENCE)).unwrap();
    let prove = |scores: &[projection::Score]| {
        pick::Proof::from_reader(container, &source, &inspected[0], scores, &qualification)
    };
    let mut scores = read();
    assert_eq!(
        scores[0].bars[0]
            .beats
            .iter()
            .map(|beat| beat.pick)
            .collect::<Vec<_>>(),
        [Some(1), Some(2), Some(1), Some(2), Some(0), Some(0)],
    );
    scores[0].bars[0].beats[4].notes.reverse();
    assert!(prove(&scores).is_ok());

    type Mutation = (usize, fn(&mut projection::Beat));
    let changes: [Mutation; 9] = [
        (0, |beat| beat.pick = None),
        (1, |beat| beat.pick = Some(0)),
        (2, |beat| beat.pick = Some(2)),
        (4, |beat| beat.pick = Some(1)),
        (5, |beat| beat.pick = Some(2)),
        (2, |beat| beat.ticks.as_mut().unwrap()[2] -= 480),
        (3, |beat| beat.ticks.as_mut().unwrap()[1] += 1),
        (0, |beat| beat.notes[0].sounding += 1),
        (4, |beat| beat.notes[1].string = beat.notes[0].string),
    ];
    for (index, mutate) in changes {
        let mut scores = read();
        mutate(&mut scores[0].bars[0].beats[index]);
        let error = prove(&scores).unwrap_err();
        assert_eq!(error.location.unwrap().element, index as u32 + 1);
    }
    let mut dropped = read();
    dropped[0].bars[0].beats.remove(2);
    assert_eq!(prove(&dropped).unwrap_err().location.unwrap().element, 0);
}

#[test]
fn pick_stroke_preserves_supported_nondefault_midi_routing_disclosure() {
    use crate::import::Severity;
    use librecompose_project_core::PickStroke;

    const MARKED: &[u8] =
        include_bytes!("../../../../../../tests/fixtures/import/pick-stroke/repeated.gp");
    const MIDI: &str = "<GeneralMidi>\n        <Program>24</Program>\n      </GeneralMidi>";
    const ROUTING: &str = "<MidiConnection><Program>25</Program><Port>2</Port><PrimaryChannel>3</PrimaryChannel><SecondaryChannel>4</SecondaryChannel><ForeOneChannelPerString>true</ForeOneChannelPerString></MidiConnection>";
    let routed = |routing: &str| {
        rewrite_gpif(MARKED, |gpif| {
            assert!(gpif.contains(MIDI));
            gpif.replace(MIDI, routing)
        })
    };
    let candidate = parse_gp("routed.gp", &routed(ROUTING));
    let result = candidate.prepare();
    assert!(result.report.editable, "{:?}", result.report);
    let at = Some(Location {
        part: 1,
        ..Location::default()
    });
    let midi_notices: Vec<_> = result
        .report
        .diagnostics
        .iter()
        .filter(|issue| issue.code.starts_with("gpMidi"))
        .map(|issue| {
            (
                issue.code.as_str(),
                issue.severity.clone(),
                issue.location,
                issue.message.as_str(),
                issue.review_only_cause,
            )
        })
        .collect();
    assert_eq!(
        midi_notices,
        [
            (
                "gpMidiProgram",
                Severity::Loss,
                at,
                "The editor keeps the guitar notation and leaves source MIDI program 25 behind.",
                false
            ),
            (
                "gpMidiRouting",
                Severity::Loss,
                at,
                "The editor leaves the source MIDI port, channel and per-string routing settings behind.",
                false
            ),
        ]
    );
    assert_eq!(
        result.project.unwrap().score().unwrap().parts()[0].staves()[0].voices()[0]
            .events()
            .iter()
            .map(|event| event.pick_stroke())
            .collect::<Vec<_>>(),
        [
            Some(PickStroke::Up),
            Some(PickStroke::Down),
            Some(PickStroke::Up),
            Some(PickStroke::Down),
            None,
            None,
        ]
    );

    for (from, to, code) in [
        (">true<", ">yes<", "gpMidiRouting"),
        ("<PrimaryChannel>3", "<PrimaryChannel>3x", "gpMidiRouting"),
        (
            "<SecondaryChannel>4",
            "<SecondaryChannel>-1",
            "gpMidiRouting",
        ),
        ("<Port>2", "<Port><![CDATA[2]]>", "gpMidiRouting"),
        (
            "<Program>25</Program>",
            "<Program>25</Program><Bank>1</Bank>",
            "gpProfile",
        ),
    ] {
        let denied = parse_gp("denied.gp", &routed(&ROUTING.replace(from, to))).prepare();
        assert!(!denied.report.editable, "{to}");
        assert!(
            !denied
                .report
                .capabilities
                .iter()
                .any(|name| name == pick::CAPABILITY),
            "{to}"
        );
        assert!(
            denied
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == code),
            "{to}: {:?}",
            denied.report
        );
    }

    let mut forged = parse_gp("routed.gp", &routed(ROUTING));
    forged
        .report
        .diagnostics
        .retain(|issue| issue.code != "gpMidiRouting");
    forged.report.losses -= 1;
    let denied = forged.prepare();
    assert!(!denied.report.editable && denied.project.is_none());
}

#[test]
fn pick_stroke_unowned_declaration_survives_other_technique_qualification() {
    let vibrato = vibrato_checks::fixture("");
    let accepted = parse_gp("vibrato.gp", &vibrato).prepare();
    assert!(accepted.report.editable, "{:?}", accepted.report);
    assert!(
        accepted
            .report
            .capabilities
            .iter()
            .any(|name| name == vibrato::CAPABILITY)
    );
    let misplaced = rewrite_gpif(&vibrato, |gpif| {
        gpif.replace(
        "<GPIF>",
        r#"<GPIF><GPRevision><Property name="PickStroke"><Direction>Up</Direction></Property></GPRevision>"#,
    )
    });
    assert_ne!(misplaced, vibrato);
    let denied = parse_gp("unowned.gp", &misplaced).prepare();
    assert!(!denied.report.editable, "{:?}", denied.report);
    assert_eq!(denied.report.fatal, 0);
    let primary = &denied.report.diagnostics[0];
    assert!(primary.review_only_cause);
    assert_eq!(primary.code, "gpVibrato");
    assert_eq!(
        primary.location,
        Some(Location {
            part: 1,
            staff: 1,
            voice: 1,
            measure: 1,
            element: 1
        })
    );
    let unowned = denied
        .report
        .diagnostics
        .iter()
        .find(|issue| issue.code == "gpPickStrokeDeclaration")
        .unwrap();
    assert_eq!(
        unowned.message,
        "A GP pick stroke declaration is malformed, misplaced or has no written occurrence."
    );
    assert_eq!(unowned.location, None);
    assert!(!unowned.review_only_cause);
}

#[test]
fn pick_stroke_keeps_standard_tuning_in_major_keys_with_six_or_seven_flats() {
    use librecompose_project_core::{InstrumentAssignment, KeySignature, Tuning};

    const MARKED: &[u8] =
        include_bytes!("../../../../../../tests/fixtures/import/pick-stroke/repeated.gp");
    let source = parse_gp("marked.gp", MARKED).prepare();
    let source = source.project.unwrap();
    let expected = source.score().unwrap().parts()[0].staves()[0].voices()[0].events();
    for key in [-6, -7] {
        let flat = rewrite_gpif(MARKED, |gpif| {
            gpif.replace(
                "<AccidentalCount>0</AccidentalCount>",
                &format!("<AccidentalCount>{key}</AccidentalCount>"),
            )
        });
        let parsed = parse_gp("flat.gp", &flat).prepare();
        assert!(parsed.report.editable, "{key}: {:?}", parsed.report);
        let project = parsed.project.unwrap();
        let part = &project.score().unwrap().parts()[0];
        let InstrumentAssignment::Fretted(instrument) = part.instrument() else {
            panic!("standard guitar")
        };
        assert_eq!(instrument.tuning(), &Tuning::standard_guitar());
        let staff = &part.staves()[0];
        assert_eq!(
            staff.key_changes()[0].written(),
            KeySignature::new(key).unwrap()
        );
        let events = staff.voices()[0].events();
        assert_eq!(events.len(), expected.len());
        for (event, source) in events.iter().zip(expected) {
            assert_eq!(event.pick_stroke(), source.pick_stroke());
            assert!(
                event
                    .notes()
                    .iter()
                    .map(|note| note.content())
                    .eq(source.notes().iter().map(|note| note.content()))
            );
        }
    }
}
