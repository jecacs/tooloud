use super::*;

pub(crate) fn fixture(extra_note_width: &str) -> Vec<u8> {
    let source =
        include_bytes!("../../../../../../tests/fixtures/import/dynamics/explicit-levels.gp");
    rewrite_gpif(source, |xml| {
        xml.replace(
            r#"<Beat id="0">"#,
            r#"<Beat id="0"><Properties><Property name="VibratoWTremBar"><Strength>Wide</Strength></Property></Properties>"#,
        )
        .replace(
            r#"<Note id="0">"#,
            &format!(r#"<Note id="0"><Vibrato>Slight</Vibrato>{extra_note_width}"#),
        )
    })
}

fn rewrite_gpif(source: &[u8], change: impl FnOnce(&str) -> String) -> Vec<u8> {
    let archive = Archive::read_gp(source).unwrap();
    let xml = change(std::str::from_utf8(archive.get(SCORE_PATH).unwrap()).unwrap());
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file("VERSION", stored).unwrap();
    zip.write_all(b"7.0").unwrap();
    zip.start_file(SCORE_PATH, stored).unwrap();
    zip.write_all(xml.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

#[test]
fn written_note_and_bar_marks_keep_independent_owners() {
    let good = parse_gp("marked.gp", &fixture("")).prepare();
    let duplicate = parse_gp("duplicate.gp", &fixture("<Vibrato>Slight</Vibrato>")).prepare();
    assert!(!duplicate.report.editable);
    let at = duplicate
        .report
        .diagnostics
        .iter()
        .find(|row| row.code == "gpVibrato");
    assert_eq!(
        at.and_then(|row| row.location).map(|at| at.element),
        Some(1)
    );
    assert!(good.report.editable, "{:?}", good.report);
}

#[test]
fn the_unmarked_control_uses_the_ordinary_reader_without_vibrato_proof() {
    let source =
        include_bytes!("../../../../../../tests/fixtures/import/dynamics/explicit-levels.gp");
    let candidate = parse_gp("plain.gp", source);
    let response = serde_json::to_value(&candidate).unwrap();
    let qualification = &response["gp_qualification"];
    assert!(qualification.get("written_vibrato").is_none());
    assert!(qualification.get("changing_dynamics").is_some());
    let event = &response["score"]["parts"][0]["staves"][0]["voices"]["1"][0];
    assert!(event.get("tremolo_bar_vibrato").is_none());
    assert!(event["notes"][0].get("vibrato").is_none());
    let prepared = candidate.prepare();
    assert!(prepared.report.editable, "{:?}", prepared.report);
    assert!(
        !prepared
            .report
            .capabilities
            .iter()
            .any(|name| name == vibrato::CAPABILITY)
    );
    assert!(
        !prepared
            .report
            .diagnostics
            .iter()
            .any(|row| row.code.starts_with("gpVibrato"))
    );
}

#[test]
fn altered_pinned_reader_evidence_is_refused_at_the_written_occurrence() {
    let bytes = rewrite_gpif(&fixture(""), |xml| {
        xml.replace("<Time>4/4</Time>", "<Time>12/8</Time>")
            .replace(
                "</NoteValue>",
                r#"</NoteValue><AugmentationDot count="1"/>"#,
            )
    });
    let mut source = Source::new(SourceFormat::GpFamily, "mixed.gp", &bytes);
    let archive = Archive::read_gp(&bytes).unwrap();
    let gpif = archive.get(SCORE_PATH).unwrap();
    let tree = checked_gpif(&mut source, gpif).unwrap();
    let guitar = preflight::check(&tree, source.format).unwrap().remove(0);
    let read = || {
        alpha_tab(
            "gpif",
            &canonical_zip(gpif).unwrap(),
            Some("vibratoChangingDynamics"),
        )
        .unwrap()
    };
    let prove = |scores: &[projection::Score]| {
        vibrato::Proof::from_reader(vibrato::Container::Zip, &source, &guitar, scores)
    };

    let mut reordered = read();
    reordered[0].bars[0].beats[0].notes.reverse();
    assert_eq!(
        reordered[0].bars[0].beats[2]
            .vibrato
            .as_ref()
            .unwrap()
            .ticks,
        [2880, 1440, 2880, 1440],
    );
    assert!(prove(&reordered).is_ok());

    type Change = (u32, &'static str, fn(&mut projection::Beat));
    let changes: [Change; 13] = [
        (1, "wrong physical string", |beat| {
            beat.notes[0].string = beat.notes[1].string
        }),
        (1, "wrong width", |beat| {
            beat.vibrato.as_mut().unwrap().width = 1
        }),
        (1, "missing beat evidence", |beat| beat.vibrato = None),
        (1, "lost companion", |beat| {
            beat.notes
                .iter_mut()
                .find(|note| note.string == 6)
                .unwrap()
                .palm_mute = false;
        }),
        (2, "placed on written rest", |beat| {
            beat.vibrato.as_mut().unwrap().width = 2
        }),
        (2, "changed onset", |beat| {
            beat.vibrato.as_mut().unwrap().ticks[0] += 1
        }),
        (2, "changed playback onset", |beat| {
            beat.vibrato.as_mut().unwrap().ticks[2] += 1
        }),
        (2, "changed display duration", |beat| {
            beat.vibrato.as_mut().unwrap().ticks[1] -= 1
        }),
        (
            2,
            "empty reader placeholder instead of written rest",
            |beat| beat.empty = true,
        ),
        (3, "changed dotted duration spelling", |beat| beat.dots = 0),
        (2, "lost rest dynamic", |beat| {
            beat.vibrato.as_mut().unwrap().level = 5
        }),
        (3, "missing reused tone width", |beat| {
            beat.notes[0].vibrato = None
        }),
        (3, "changed duration", |beat| {
            beat.vibrato.as_mut().unwrap().ticks[3] -= 1
        }),
    ];
    for (beat, label, change) in changes {
        let mut scores = read();
        change(&mut scores[0].bars[0].beats[(beat - 1) as usize]);
        let error = prove(&scores).unwrap_err();
        assert_eq!(error.code, "gpVibratoReader", "{label}");
        assert_eq!(
            error.location,
            Some(Location {
                part: 1,
                staff: 1,
                voice: 1,
                measure: 1,
                element: beat
            }),
            "{label}"
        );
    }

    let mut scores = read();
    scores[0].bars[0].meter = [6, 4];
    let mismatch = prove(&scores).unwrap_err();
    assert_eq!(mismatch.code, "gpVibratoProof");
    assert_eq!(
        mismatch.location,
        Some(Location {
            part: 1,
            staff: 1,
            measure: 1,
            ..Location::default()
        })
    );
}

#[test]
fn presentation_disclosures_keep_written_vibrato_editable() {
    let marked = fixture("");
    for (code, authored, changed) in [
        (
            "gpKeyDisplay",
            "</Mode>",
            "</Mode><TransposeAs>Flats</TransposeAs>",
        ),
        (
            "gpTempoLabel",
            "</Visible>",
            "</Visible><Text>Practice</Text>",
        ),
        (
            "gpTrackLabel",
            "<Name>Guitar</Name>",
            "<Name>Acoustic</Name>",
        ),
    ] {
        let presented = rewrite_gpif(&marked, |xml| {
            assert!(xml.contains(authored));
            xml.replacen(authored, changed, 1)
        });
        let result = parse_gp("presentation.gp", &presented).prepare();
        assert!(result.report.diagnostics.iter().any(|row| row.code == code));
        assert!(
            result.report.editable && result.project.is_some(),
            "{code}: {:?}",
            result.report
        );
        assert!(
            result
                .report
                .capabilities
                .iter()
                .any(|claim| claim == vibrato::CAPABILITY)
        );
        assert!(
            result
                .report
                .diagnostics
                .iter()
                .any(|row| row.code == "gpVibratoPreview")
        );
    }
}

#[test]
fn writing_vibrato_does_not_authorize_omitting_playback_routing_or_bank() {
    let marked = fixture("");
    for (code, playback) in [
        (
            "gpMidiRouting",
            "<GeneralMidi><PrimaryChannel>1</PrimaryChannel><Program>24</Program></GeneralMidi>",
        ),
        (
            "gpMidiBank",
            "<GeneralMidi><Program>24</Program></GeneralMidi><Sounds><Sound><MIDI><Program>24</Program><MSB>1</MSB></MIDI></Sound></Sounds>",
        ),
    ] {
        let presented = rewrite_gpif(&marked, |xml| {
            let midi = "<GeneralMidi><Program>24</Program></GeneralMidi>";
            assert!(xml.contains(midi));
            xml.replacen(midi, playback, 1)
        });
        let result = parse_gp("playback.gp", &presented).prepare();
        assert!(!result.report.editable, "{code}: {:?}", result.report);
        assert_eq!(result.report.fatal, 0);
        let primary = &result.report.diagnostics[0];
        assert_eq!(primary.code, "gpVibrato");
        assert!(primary.review_only_cause);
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
        let disclosure = result
            .report
            .diagnostics
            .iter()
            .find(|row| row.code == code)
            .unwrap();
        assert_eq!(
            disclosure.location,
            Some(Location {
                part: 1,
                ..Location::default()
            })
        );
        assert!(!disclosure.review_only_cause);
    }
}
