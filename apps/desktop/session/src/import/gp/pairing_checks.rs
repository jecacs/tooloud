use super::*;
use crate::import::Severity;

const EXERCISE: &[u8] =
    include_bytes!("../../../../../../tests/fixtures/import/paired/two-voices.gp");
const WITH_REST: &[u8] =
    include_bytes!("../../../../../../tests/fixtures/import/paired/with-rest.gp");
const ENSEMBLE: &[u8] = include_bytes!("../../../../../../tests/fixtures/import/ensemble/mixed.gp");

#[test]
fn paired_model_and_generated_xml_keep_positions_spelling_and_roles() {
    let bytes = EXERCISE;
    let mut source = Source::new(SourceFormat::GpFamily, "two-voices.gp", bytes);
    let archive = Archive::read_gp(bytes).unwrap();
    let gpif = archive.get(SCORE_PATH).unwrap();
    let raw = checked_gpif(&mut source, gpif).unwrap();
    let inspected = preflight::check(&raw, source.format).unwrap();
    let mut scores = alpha_tab("gpif", &canonical_zip(gpif).unwrap(), Some("paired")).unwrap();
    let render = |scores: &[projection::Score]| {
        projection::score_xml(
            scores,
            Some(&inspected),
            projection::MarkProjection::Compare,
            None,
        )
    };
    let mut projected = render(&scores).unwrap();
    let xml = xml::read_tree(projected.xml.as_bytes()).unwrap();
    let part = xml.child("part").unwrap();
    assert_eq!(part.children.len(), 2);

    for (index, measure) in part.children.iter().enumerate() {
        let first = index == 0;
        let attributes = measure.child("attributes").unwrap();
        assert_eq!(attributes.child("divisions").unwrap().text(), "4");
        let directions = measure
            .children
            .iter()
            .filter(|child| child.name == "direction")
            .collect::<Vec<_>>();
        let mut offsets = vec![
            (0, 1),
            (0, 2),
            (2, 1),
            (3, 2),
            (4, 1),
            (4, 2),
            (6, 1),
            (8, 1),
            (8, 2),
            (10, 1),
            (12, 1),
            (12, 2),
            (14, 1),
        ]
        .into_iter();
        for direction in directions.iter().skip(usize::from(first)) {
            let (onset, voice) = offsets.next().unwrap();
            assert_eq!(direction.child("voice").unwrap().text(), voice.to_string());
            assert_eq!(direction.child("offset").unwrap().text(), onset.to_string());
        }
        assert!(offsets.next().is_none());
        assert_eq!(directions.len(), if first { 14 } else { 13 });
        let mut counts = [0; 5];
        for (ordinal, child) in measure.children.iter().enumerate() {
            let location = Location {
                part: 1,
                staff: 1,
                voice: 0,
                measure: index as u16 + 1,
                element: ordinal as u32 + 1,
            };
            let mapped = projected.source_child(location).unwrap();
            match child.name.as_str() {
                "attributes" => {
                    counts[0] += 1;
                    assert!(mapped.pair.is_none());
                }
                "direction"
                    if child
                        .child("direction-type")
                        .unwrap()
                        .child("metronome")
                        .is_some() =>
                {
                    counts[1] += 1;
                    assert!(mapped.pair.is_none());
                }
                "direction" => {
                    counts[2] += 1;
                    let Some(projection::PairChild::Dynamic(at)) = mapped.pair else {
                        panic!("Missing dynamic association");
                    };
                    assert_eq!(child.child("voice").unwrap().text(), at.voice.to_string());
                }
                "backup" => {
                    counts[3] += 1;
                    assert!(mapped.pair.is_none());
                    assert_eq!(child.child("duration").unwrap().text(), "16");
                }
                "note" => {
                    counts[4] += 1;
                    let Some(projection::PairChild::Note { source, consumed }) = mapped.pair else {
                        panic!("Missing note association");
                    };
                    assert!(!consumed);
                    assert_eq!(
                        child.child("voice").unwrap().text(),
                        source.voice.to_string()
                    );
                    assert!(usize::from(source.voice) <= 2 && source.element > 0);
                }
                _ => panic!("Unexpected measure child"),
            }
        }
        assert_eq!(counts, [1, usize::from(first), 13, 1, 13]);
    }

    let mut candidate = parse_musicxml(source.clone(), projected.xml.as_bytes());
    assert_eq!(candidate.report.fatal, 0);
    restore_source_locations(&mut candidate, &mut projected, true);
    assert_eq!(candidate.report.fatal, 0);
    assert!(projected.unmatched_pair_note().is_none());

    let incorrect_backup =
        projected
            .xml
            .replacen("<backup><duration>16", "<backup><duration>15", 1);
    assert_ne!(incorrect_backup, projected.xml);
    let refused = parse_musicxml(source, incorrect_backup.as_bytes());
    assert_eq!(refused.report.fatal, 1);
    assert!(refused.prepare().project.is_none());

    let second_position = scores[0].bars[0].second_voice.as_deref_mut().unwrap()[1]
        .ticks
        .as_mut()
        .unwrap();
    second_position[0] += 1;
    let refused = render(&scores).err().unwrap();
    assert_eq!(refused.code, "gpReaderDisagrees");
    assert_eq!(
        refused.location.unwrap(),
        Location {
            part: 1,
            staff: 1,
            voice: 2,
            measure: 1,
            element: 2
        }
    );
    scores[0].bars[0].second_voice.as_deref_mut().unwrap()[1]
        .ticks
        .as_mut()
        .unwrap()[0] -= 1;

    let first_accidental = &mut scores[0].bars[0].beats[1].notes[0].accidental;
    assert_eq!(*first_accidental, 3);
    *first_accidental = 5;
    let refused = render(&scores).err().unwrap();
    assert_eq!(refused.code, "gpPairSpelling");
    assert_eq!(
        refused.location.unwrap(),
        Location {
            part: 1,
            staff: 1,
            voice: 1,
            measure: 1,
            element: 2
        }
    );
}

#[test]
fn a_changed_generated_opening_tempo_cannot_prepare() {
    let mut source = Source::new(SourceFormat::GpFamily, "two-voices.gp", EXERCISE);
    let (mut projection, qualification, _, _) =
        load(&mut source, EXERCISE, &mut Review::default()).unwrap();
    let altered = projection.xml.replacen(
        "<per-minute>120</per-minute>",
        "<per-minute>121</per-minute>",
        1,
    );
    assert_ne!(altered, projection.xml);
    let mut candidate = parse_musicxml(source, altered.as_bytes());
    assert_eq!(candidate.report.fatal, 0);
    restore_source_locations(&mut candidate, &mut projection, true);
    candidate.gp_qualification = qualification;
    candidate
        .report
        .capabilities
        .push(pair::CAPABILITY.to_owned());
    let refused = candidate.prepare();
    assert!(refused.project.is_none() && refused.associations.is_empty());
    assert_eq!(
        refused.report.diagnostics.last().unwrap().code,
        "gpPairProof"
    );
}

#[test]
fn a_pair_proof_requires_the_qualified_modern_format_and_exact_version() {
    let gp8 = with_rest();
    let gp7 = gp8
        .replace("<GPVersion>8.0.0</GPVersion>", "<GPVersion>7.2</GPVersion>")
        .replace(
            "<EncodingDescription>GP8</EncodingDescription>",
            "<EncodingDescription>GP7</EncodingDescription>",
        );
    for (xml, format, version, other_format, other_version, same_major) in [
        (
            gp7,
            SourceFormat::Gp7,
            "7.2",
            SourceFormat::Gp8,
            "8.0.0",
            "7.3",
        ),
        (
            gp8,
            SourceFormat::Gp8,
            "8.0.0",
            SourceFormat::Gp7,
            "7.2",
            "8.1.0",
        ),
    ] {
        let bytes = canonical_zip(xml.as_bytes()).unwrap();
        let mut source = Source::new(SourceFormat::GpFamily, "with-rest.gp", &bytes);
        let raw = checked_gpif(&mut source, xml.as_bytes()).unwrap();
        let inspected = preflight::check(&raw, source.format).unwrap();
        let (mut projection, qualification) =
            finish_pair(&source, inspected, &mut Review::default(), &bytes).unwrap();
        assert_eq!(source.format, format);
        assert_eq!(source.version.as_deref(), Some(version));
        let mut qualification = qualification.unwrap();
        let proof = qualification.paired_voices.clone().unwrap();
        let mut candidate = parse_musicxml(source, projection.xml.as_bytes());
        assert_eq!(candidate.report.fatal, 0);
        restore_source_locations(&mut candidate, &mut projection, true);
        candidate
            .report
            .capabilities
            .push(pair::CAPABILITY.to_owned());
        let data = candidate.score.as_ref().unwrap();
        assert_eq!(proof.check(data, &candidate, &qualification), Ok(()));

        qualification.format = other_format;
        assert_eq!(proof.check(data, &candidate, &qualification), Err(None));
        candidate.report.source.format = other_format;
        // The formats now match, but the declared major still belongs to the original format.
        assert_eq!(proof.check(data, &candidate, &qualification), Err(None));
        candidate.report.source.version = Some(other_version.into());
        assert_eq!(proof.check(data, &candidate, &qualification), Err(None));

        qualification.format = format;
        candidate.report.source.format = format;
        candidate.report.source.version = Some(same_major.into());
        assert_eq!(proof.check(data, &candidate, &qualification), Err(None));
        candidate.report.source.version = None;
        assert_eq!(proof.check(data, &candidate, &qualification), Err(None));
    }
}

#[test]
fn paired_layout_checks_the_finalized_base_and_every_group() {
    let bytes = EXERCISE;
    let mut source = Source::new(SourceFormat::GpFamily, "two-voices.gp", bytes);
    let archive = Archive::read_gp(bytes).unwrap();
    let gpif = archive.get(SCORE_PATH).unwrap();
    let raw = checked_gpif(&mut source, gpif).unwrap();
    let inspected = preflight::check(&raw, source.format).unwrap();
    let mut scores = alpha_tab("gpif", &canonical_zip(gpif).unwrap(), Some("paired")).unwrap();
    let render = |scores: &[projection::Score]| {
        projection::score_xml(
            scores,
            Some(&inspected),
            projection::MarkProjection::Compare,
            None,
        )
    };
    assert!(render(&scores).is_ok());
    assert_eq!(scores[0].bars[1].beaming, Some((8, vec![2, 2, 2, 2])));
    // Preserve the reader's rule identity while independently changing its data.
    for bad in [
        (4, vec![2, 2, 2, 2]),
        (8, vec![3, 3, 2]),
        (8, vec![2, 2, 2, 2, 0]),
    ] {
        scores[0].bars[1].beaming = Some(bad);
        let refused = render(&scores).err().unwrap();
        assert_eq!(refused.code, "gpPairReaderBeaming");
        assert_eq!(refused.location.unwrap().measure, 2);
    }
    scores[0].bars[1].beaming = Some((8, vec![2, 2, 2, 2]));
    scores[0].program = 25;
    assert_eq!(render(&scores).err().unwrap().code, "gpReaderDisagrees");
}

fn with_rest() -> String {
    let archive = Archive::read_gp(WITH_REST).unwrap();
    String::from_utf8(archive.get(SCORE_PATH).unwrap().to_vec()).unwrap()
}

/// The independently read source and reader model of a paired score.
fn read_pair(gpif: &str) -> (Source, Vec<preflight::Gpif>, Vec<projection::Score>) {
    let bytes = canonical_zip(gpif.as_bytes()).unwrap();
    let mut source = Source::new(SourceFormat::GpFamily, "rests.gp", &bytes);
    let raw = checked_gpif(&mut source, gpif.as_bytes()).unwrap();
    let inspected = preflight::check(&raw, source.format).unwrap();
    let scores = alpha_tab("gpif", &bytes, Some("paired")).unwrap();
    (source, inspected, scores)
}

fn render(
    scores: &[projection::Score],
    inspected: &[preflight::Gpif],
) -> Result<projection::Projection, Issue> {
    projection::score_xml(
        scores,
        Some(inspected),
        projection::MarkProjection::Compare,
        None,
    )
}

#[test]
fn written_rests_keep_reader_time_and_stay_without_a_tone_in_the_generated_xml() {
    let shared_rest = with_rest();
    // Beat 6 is a quarter rest.
    let first_bar = |melody: &str, bass: &str| {
        let voice = |id: u8, beats: &str| format!("<Voice id=\"{id}\"><Beats>{beats}</Beats>");
        shared_rest
            .replace(&voice(0, "0 1 0 1 0 1 0 1"), &voice(0, melody))
            .replace(&voice(1, "2 3 4 4 4"), &voice(1, bass))
            .replace(
                "</Beat></Beats>",
                "</Beat><Beat id=\"6\"><Rhythm ref=\"3\"/><Dynamic>MF</Dynamic></Beat></Beats>",
            )
    };
    // Voice, start and length in sixteenths of every rest in the first bar.
    for (gpif, rests, marks) in [
        (shared_rest.clone(), vec![(2, 0, 3)], 13),
        (
            first_bar("0 1 0 1 0 1 0 1", "6 6 6 6"),
            vec![(2, 0, 4), (2, 4, 4), (2, 8, 4), (2, 12, 4)],
            12,
        ),
        (
            first_bar("6 0 1 0 1 6", "6 4 4 4"),
            vec![(1, 0, 4), (1, 12, 4), (2, 0, 4)],
            10,
        ),
    ] {
        let (source, inspected, scores) = read_pair(&gpif);
        let bar = &scores[0].bars[0];
        let mut silent = Vec::new();
        for (voice, lane) in [(1, &bar.beats), (2, bar.second_voice.as_ref().unwrap())] {
            for beat in lane {
                assert!(!beat.empty);
                assert_eq!(beat.dynamic, Some(4));
                let [display, length, played, played_length] = beat.ticks.unwrap();
                assert_eq!((display, length), (played, played_length));
                if beat.notes.is_empty() {
                    silent.push((voice, display / 240, length / 240));
                }
            }
        }
        assert_eq!(silent, rests);

        let mut projected = render(&scores, &inspected).unwrap();
        let xml = xml::read_tree(projected.xml.as_bytes()).unwrap();
        let measure = &xml.child("part").unwrap().children[0];
        let attributes = measure.child("attributes").unwrap();
        let quarter = attributes.child("divisions").unwrap().text();
        let quarter = quarter.parse::<i64>().unwrap();
        let backup = format!("<backup><duration>{}<", quarter * 4);
        assert!(projected.xml.contains(&backup));
        let mut scoped = 0;
        let mut written = Vec::new();
        let mut cursor = 0;
        for (ordinal, child) in measure.children.iter().enumerate() {
            let mapped = projected
                .source_child(Location {
                    part: 1,
                    staff: 1,
                    voice: 0,
                    measure: 1,
                    element: ordinal as u32 + 1,
                })
                .unwrap();
            match child.name.as_str() {
                "direction" => {
                    scoped += usize::from(matches!(
                        mapped.pair,
                        Some(projection::PairChild::Dynamic(_))
                    ));
                }
                "backup" => cursor = 0,
                "note" => {
                    let voice = child.child("voice").unwrap().text().parse().unwrap();
                    let length = child
                        .child("duration")
                        .unwrap()
                        .text()
                        .parse::<i64>()
                        .unwrap();
                    if child.child("rest").is_some() {
                        written.push((voice, cursor * 4 / quarter, length * 4 / quarter));
                        // Silence cannot stand in for a source tone.
                        assert!(matches!(
                            mapped.pair,
                            Some(projection::PairChild::Rest(source))
                                if source.voice == voice && source.element == mapped.source_beat
                        ));
                        assert!(child.child("pitch").is_none());
                        assert!(child.child("notations").is_none());
                    } else {
                        assert!(matches!(
                            mapped.pair,
                            Some(projection::PairChild::Note { source, consumed: false })
                                if source.voice == voice && source.element == mapped.source_beat
                        ));
                    }
                    cursor += length;
                }
                _ => assert!(mapped.pair.is_none()),
            }
        }
        assert_eq!(written, rests);
        assert_eq!(scoped, marks);

        let mut candidate = parse_musicxml(source.clone(), projected.xml.as_bytes());
        restore_source_locations(&mut candidate, &mut projected, true);
        assert_eq!(candidate.report.fatal, 0);
        assert!(projected.unmatched_pair_note().is_none());
        let short = format!("<backup><duration>{}<", quarter * 4 - 1);
        let short = projected.xml.replacen(&backup, &short, 1);
        assert_eq!(parse_musicxml(source, short.as_bytes()).report.fatal, 1);
    }
}

fn second_lane(scores: &mut [projection::Score]) -> &mut Vec<projection::Beat> {
    scores[0].bars[0].second_voice.as_mut().unwrap()
}

fn ensemble() -> String {
    let archive = Archive::read_gp(ENSEMBLE).unwrap();
    String::from_utf8(archive.get(SCORE_PATH).unwrap().to_vec()).unwrap()
}

fn ensemble_place(part: u16, voice: u8, measure: u16, element: u32) -> Location {
    Location {
        part,
        staff: 1,
        voice,
        measure,
        element,
    }
}

fn check_mixed_zip_review(gpif: &str, fault: Option<(&str, Location)>) {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [
        ("VERSION", b"7.0".as_slice()),
        (SCORE_PATH, gpif.as_bytes()),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let prepared = parse_gp("mixed.gp", &bytes).prepare();
    assert_eq!(
        prepared.project.is_some(),
        fault.is_none(),
        "{:?}",
        prepared.report.diagnostics,
    );
    assert_eq!(prepared.report.editable, fault.is_none());
    if let Some((code, location)) = fault {
        let first = &prepared.report.diagnostics[0];
        assert_eq!(
            (first.code.as_str(), &first.severity, first.location),
            (code, &Severity::Fatal, Some(location)),
        );
    }
    let diagnostics = prepared
        .report
        .diagnostics
        .iter()
        .filter(|item| {
            item.severity == Severity::Fatal
                || matches!(item.code.as_str(), "gpMidiProgram" | "gpTrackLabel")
        })
        .map(|item| (item.code.as_str(), &item.severity, item.location))
        .collect::<Vec<_>>();
    let part = Location {
        part: 2,
        ..Location::default()
    };
    let expected = fault
        .map(|(code, at)| (code, &Severity::Fatal, Some(at)))
        .into_iter()
        .chain([
            ("gpMidiProgram", &Severity::Loss, Some(part)),
            ("gpTrackLabel", &Severity::Loss, Some(part)),
        ])
        .collect::<Vec<_>>();
    assert_eq!(diagnostics, expected);
}

#[test]
fn mixed_zip_reviews_keep_checked_track_disclosures_after_a_fatal() {
    let gpif = ensemble().replacen("<Name>Guitar 2</Name>", "<Name>Original label</Name>", 1);
    check_mixed_zip_review(&gpif, None);
    let short = gpif.replacen(
        "<Voice id=\"7\"><Beats>2 3 4 4 4</Beats>",
        "<Voice id=\"7\"><Beats>2 3 4 4</Beats>",
        1,
    );
    check_mixed_zip_review(&short, Some(("gpEmptyBeat", ensemble_place(2, 2, 2, 0))));
    let marked = gpif.replacen("</Properties></Note>", "</Properties><LetRing/></Note>", 1);
    check_mixed_zip_review(&marked, Some(("gpLetRing", ensemble_place(1, 1, 1, 1))));
}

#[test]
fn mixed_zip_reviews_locate_unsupported_master_controls_in_their_measure() {
    let gpif = ensemble()
        .replacen("<Name>Guitar 2</Name>", "<Name>Original label</Name>", 1)
        .replacen(
            "<Bars>2 3</Bars>",
            "<Bars>2 3</Bars><CustomPresentation/>",
            1,
        );
    check_mixed_zip_review(
        &gpif,
        Some((
            "gpProfile",
            Location {
                measure: 2,
                ..Location::default()
            },
        )),
    );
}

#[test]
fn mixed_reader_keeps_the_order_and_exact_evidence_of_a_single_voice_sibling() {
    let gpif = ensemble()
        .replacen("<Voice id=\"4\"><Beats>0 ", "<Voice id=\"4\"><Beats>5 ", 1)
        .replacen(
            "</Beat></Beats>",
            "</Beat><Beat id=\"5\"><Rhythm ref=\"0\"/><Dynamic>MF</Dynamic></Beat></Beats>",
            1,
        );
    let (source, inspected, mut scores) = read_pair(&gpif);
    let projected = render(&scores, &inspected).unwrap();
    let data = parse_musicxml(source, projected.xml.as_bytes())
        .score
        .unwrap();
    assert_eq!(projected.xml.matches("<backup>").count(), 2);
    assert_eq!(data.tempos.len(), 1);
    let first = &data.parts[0].staves[0];
    let second = &data.parts[1].staves[0];
    assert!(first.voices.keys().copied().eq([1]));
    assert!(second.voices.keys().copied().eq([1, 2]));
    assert_eq!(first.dynamics.len(), 16);
    assert_eq!(second.dynamics.len(), 26);
    assert!(first.dynamics.iter().all(|mark| mark.2.is_none()));
    assert!(second.dynamics.iter().all(|mark| mark.2.is_some()));
    assert!(first.voices[&1][8].notes.is_empty());
    assert_eq!(
        first.voices[&1][0].notes[0].written,
        second.voices[&1][1].notes[0].written
    );
    assert_eq!(
        first.voices[&1][0].notes[0].stop,
        second.voices[&1][1].notes[0].stop
    );

    let refused = |scores: &[projection::Score], code, at| {
        let issue = render(scores, &inspected).err().unwrap();
        assert_eq!((issue.code, issue.location), (code, Some(at)));
    };
    scores.swap(0, 1);
    refused(
        &scores,
        "gpReaderDisagrees",
        Location {
            part: 1,
            ..Location::default()
        },
    );
    scores.swap(0, 1);
    let rest = &mut scores[0].bars[1].beats[0];
    assert!(rest.notes.is_empty());
    assert_eq!(rest.ticks, Some([0, 480, 0, 480]));
    let level = rest.dynamic.replace(1);
    refused(&scores, "gpReaderDisagrees", ensemble_place(1, 1, 2, 1));
    let rest = &mut scores[0].bars[1].beats[0];
    rest.dynamic = level;
    let ticks = rest.ticks.replace([0, 480, 0, 479]);
    refused(&scores, "gpReaderDisagrees", ensemble_place(1, 1, 2, 1));
    scores[0].bars[1].beats[0].ticks = ticks;

    let first = &mut scores[0].bars[1];
    let first_tone = first.beats[1].notes[0].accidental;
    first.beats[1].notes[0].accidental = 5;
    refused(&scores, "gpPairSpelling", ensemble_place(1, 1, 2, 2));
    scores[0].bars[1].beats[1].notes[0].accidental = first_tone;
    let first = &mut scores[0].bars[1];
    first.beats.swap(1, 2);
    refused(&scores, "gpReaderDisagrees", ensemble_place(1, 1, 2, 2));
    scores[0].bars[1].beats.swap(1, 2);

    let second = scores[1].bars[1].second_voice.take();
    refused(&scores, "gpReaderDisagrees", ensemble_place(2, 2, 2, 0));
    scores[1].bars[1].second_voice = Some(Vec::new());
    refused(&scores, "gpReaderDisagrees", ensemble_place(2, 2, 2, 0));
    scores[0].bars[1].second_voice = second;
    refused(&scores, "gpReaderDisagrees", ensemble_place(1, 2, 2, 0));
}

#[test]
fn mixed_reader_checks_master_beaming_in_the_single_voice_sibling() {
    let original = with_rest();
    let (_, rule) = original.split_once("<XProperties>").unwrap();
    let (rule, _) = rule.split_once("</XProperties>").unwrap();
    for (declared_at, inherited) in [(0, true), (1, false)] {
        let gpif = ensemble().replacen(
            if declared_at == 0 {
                "<Bars>0 1</Bars>"
            } else {
                "<Bars>2 3</Bars>"
            },
            &format!(
                "<Bars>{}</Bars><XProperties>{rule}</XProperties>",
                if declared_at == 0 { "0 1" } else { "2 3" },
            ),
            1,
        );
        let (_, inspected, mut scores) = read_pair(&gpif);
        assert!(render(&scores, &inspected).is_ok());
        for score in &scores {
            assert_eq!(score.bars[0].beaming.is_some(), inherited);
            assert_eq!(score.bars[1].beaming, Some((8, vec![2, 2, 2, 2])));
        }
        scores[0].bars[1].beaming_id = Some("unrelated-rule".into());
        let issue = render(&scores, &inspected).err().unwrap();
        assert_eq!(
            (issue.code, issue.location),
            ("gpPairReaderBeaming", Some(ensemble_place(1, 1, 2, 0))),
        );
    }
}

#[test]
fn mixed_reader_restores_diagnostics_and_requires_each_associated_tone_once() {
    let (source, inspected, scores) = read_pair(&ensemble());
    for (before, after, code, location) in [
        (
            "<dynamics><mf/>",
            "<dynamics><sfz/>",
            "unsupportedDynamic",
            ensemble_place(1, 1, 1, 1),
        ),
        (
            "<note><rest/>",
            "<note><rest><display-step>D</display-step><display-octave>4</display-octave></rest>",
            "unsupportedRestPlacement",
            ensemble_place(2, 2, 1, 1),
        ),
    ] {
        let mut projected = render(&scores, &inspected).unwrap();
        let altered = projected.xml.replacen(before, after, 1);
        assert_ne!(altered, projected.xml);
        let mut candidate = parse_musicxml(source.clone(), altered.as_bytes());
        restore_source_locations(&mut candidate, &mut projected, true);
        let diagnostic = candidate.report.diagnostics.last().unwrap();
        assert_eq!(
            (diagnostic.code.as_str(), diagnostic.location),
            (code, Some(location))
        );
    }
    for duplicate in [false, true] {
        let mut projected = render(&scores, &inspected).unwrap();
        let mut candidate = parse_musicxml(source.clone(), projected.xml.as_bytes());
        let staff = &mut candidate.score.as_mut().unwrap().parts[0].staves[0];
        let lane = staff.voices.get_mut(&1).unwrap();
        if duplicate {
            lane[1].notes[0].location = lane[0].notes[0].location;
        } else {
            lane[0].notes.clear();
        }
        restore_source_locations(&mut candidate, &mut projected, true);
        let diagnostic = candidate.report.diagnostics.last().unwrap();
        assert_eq!(diagnostic.code, "gpPairProof");
        assert_eq!(diagnostic.location, Some(ensemble_place(1, 1, 1, 1)));
    }
}

#[test]
fn a_reader_that_changes_a_written_rest_is_refused_at_its_place() {
    let (_, inspected, mut scores) = read_pair(&with_rest());
    let rest = || projection::Beat {
        beat_text: None,
        empty: false,
        base: 8,
        dots: 1,
        tuplet: None,
        notes: Vec::new(),
        ticks: Some([0, 720, 0, 720]),
        dynamic: Some(4),
        vibrato: None,
        pick: None,
    };
    let refused_at = |scores: &[projection::Score], code: &str, voice, element| {
        let refused = render(scores, &inspected).err().unwrap();
        assert_eq!(refused.code, code);
        assert_eq!(
            refused.location.unwrap(),
            Location {
                part: 1,
                staff: 1,
                voice,
                measure: 1,
                element,
            }
        );
    };
    second_lane(&mut scores)[0] = rest();
    assert!(render(&scores, &inspected).is_ok());

    type Change = (&'static str, fn(&mut projection::Beat));
    let changes: [Change; 9] = [
        ("gpEmptyBeat", |rest| rest.empty = true),
        ("gpReaderDisagrees", |rest| rest.ticks = None),
        ("gpReaderDisagrees", |rest| {
            rest.ticks = Some([1, 720, 0, 720])
        }),
        ("gpReaderDisagrees", |rest| {
            rest.ticks = Some([0, 719, 0, 720])
        }),
        ("gpReaderDisagrees", |rest| {
            rest.ticks = Some([0, 720, 1, 720])
        }),
        ("gpReaderDisagrees", |rest| {
            rest.ticks = Some([0, 720, 0, 719])
        }),
        ("gpReaderDisagrees", |rest| rest.dots = 0),
        ("gpReaderDisagrees", |rest| rest.dynamic = Some(5)),
        ("gpReaderDisagrees", |rest| rest.dynamic = None),
    ];
    for (code, change) in changes {
        let mut changed = rest();
        change(&mut changed);
        second_lane(&mut scores)[0] = changed;
        refused_at(&scores, code, 2, 1);
    }

    // Two eighths fill the same time exactly, but the source wrote neither.
    second_lane(&mut scores)[0] = projection::Beat {
        beat_text: None,
        dots: 0,
        ticks: Some([0, 480, 0, 480]),
        ..rest()
    };
    let sixteenth = &mut second_lane(&mut scores)[1];
    let ticks = sixteenth.ticks.replace([480, 480, 480, 480]);
    sixteenth.base = 8;
    refused_at(&scores, "gpReaderDisagrees", 2, 1);
    let sixteenth = &mut second_lane(&mut scores)[1];
    sixteenth.ticks = ticks;
    sixteenth.base = 16;
    second_lane(&mut scores)[0] = rest();

    // The tone goes silent, then sounds in place of the rest.
    let tone = second_lane(&mut scores)[1].notes.remove(0);
    refused_at(&scores, "gpReaderDisagrees", 2, 2);
    second_lane(&mut scores)[0].notes.push(tone);
    refused_at(&scores, "gpReaderDisagrees", 2, 1);
    let tone = second_lane(&mut scores)[0].notes.remove(0);
    second_lane(&mut scores)[1].notes.push(tone);

    // The rest, an extra one and the whole voice cannot come or go.
    second_lane(&mut scores).remove(0);
    refused_at(&scores, "gpReaderDisagrees", 1, 0);
    second_lane(&mut scores).insert(0, rest());
    second_lane(&mut scores).push(rest());
    refused_at(&scores, "gpReaderDisagrees", 1, 0);
    second_lane(&mut scores).pop();
    let lane = scores[0].bars[0].second_voice.take();
    refused_at(&scores, "gpReaderDisagrees", 1, 0);
    scores[0].bars[0].second_voice = lane;
    assert!(render(&scores, &inspected).is_ok());
}

#[test]
fn the_source_proof_counts_every_written_event_up_to_its_own_ceiling() {
    let (source, mut inspected, _) = read_pair(&with_rest());
    let guitar = &mut inspected[0];
    let first = guitar.bars[0].beats[0].clone();
    let [rest, second] = [0, 1].map(|beat| guitar.bars[0].second_voice[beat].clone());
    // Fills a 4/4 bar with 128ths, and with 64ths where it needs fewer events.
    let lane = |opening: &preflight::Beat, others: &preflight::Beat, events: usize| {
        (0..events)
            .map(|index| preflight::Beat {
                rhythm: preflight::Rhythm {
                    base: if index < 2 * events - 128 { 128 } else { 64 },
                    dots: 0,
                    tuplet: None,
                },
                ..if index == 0 { opening } else { others }.clone()
            })
            .collect::<Vec<_>>()
    };
    // Each lane opens with a tone. Tones fill it the first time, rests the second.
    for others in [[&first, &second], [&rest, &rest]] {
        for (last, total) in [(124, 32_768), (125, 32_769)] {
            let mut bars = vec![[128, 128]; 126];
            bars.extend([[65, 65], [65, 65], [last, 128]]);
            assert_eq!(bars.iter().flatten().sum::<usize>(), total);
            guitar.bars = bars
                .iter()
                .map(|events| preflight::Bar {
                    meter: [4, 4],
                    key: 0,
                    minor: false,
                    repeat_start: false,
                    repeat_count: 0,
                    blank: false,
                    beats: lane(&first, others[0], events[0]),
                    second_voice: lane(&second, others[1], events[1]),
                    beaming: None,
                    tempos: Vec::new(),
                })
                .collect();
            let checked = pair::Proof::from_source(&source, guitar);
            if total == 32_768 {
                assert!(checked.is_ok());
            } else {
                assert_eq!(checked.err().unwrap().code, "gpProjectionLimit");
            }
        }
    }
}

const CHORDS: [&[u8]; 2] = [
    include_bytes!("../../../../../../tests/fixtures/import/ensemble/chords-gp7.gp"),
    include_bytes!("../../../../../../tests/fixtures/import/ensemble/chords.gp"),
];

fn chord_gpif(bytes: &[u8]) -> String {
    let archive = Archive::read_gp(bytes).unwrap();
    String::from_utf8(archive.get(SCORE_PATH).unwrap().to_vec()).unwrap()
}

fn projected_chord(scores: &mut [projection::Score]) -> &mut projection::Beat {
    &mut scores[1].bars[0].second_voice.as_mut().unwrap()[2]
}

#[test]
fn paired_chord_rejects_unknown_accidentals_and_unclaimed_transitions_on_second_member() {
    let mut admitted = Vec::new();
    for (major, bytes) in (7..=8).zip(CHORDS) {
        let (_, inspected, mut scores) = read_pair(&chord_gpif(bytes));
        for reverse in [false, true] {
            if reverse {
                projected_chord(&mut scores).notes.reverse();
            }
            assert!(render(&scores, &inspected).is_ok());
            let g = projected_chord(&mut scores)
                .notes
                .iter()
                .position(|tone| tone.string == 3)
                .unwrap();
            let accidental = projected_chord(&mut scores).notes[g].accidental;
            projected_chord(&mut scores).notes[g].accidental = 255;
            let failure = render(&scores, &inspected).err();
            projected_chord(&mut scores).notes[g].accidental = accidental;
            if let Some(issue) = failure {
                assert_eq!(issue.code, "gpReaderDisagrees");
                assert_eq!(issue.location, Some(ensemble_place(2, 2, 1, 3)));
            } else {
                admitted.push((major, reverse, "unknown accidental"));
            }

            projected_chord(&mut scores).notes[g].transition = Some(serde_json::from_value(
                serde_json::json!({"kind":"shiftSlide","next":{"part":2,"staff":1,"voice":2,"measure":1,"beat":4,"string":3}})
            ).unwrap());
            let failure = render(&scores, &inspected).err();
            projected_chord(&mut scores).notes[g].transition = None;
            if let Some(issue) = failure {
                assert_eq!(issue.code, "gpReaderDisagrees");
                assert_eq!(issue.location, Some(ensemble_place(2, 2, 1, 3)));
            } else {
                admitted.push((major, reverse, "unclaimed transition"));
            }
        }
    }
    assert!(
        admitted.is_empty(),
        "Unsupported reader evidence was admitted: {admitted:?}"
    );
}

#[test]
fn paired_projection_consumes_each_chord_tone_once_in_either_reader_order() {
    for bytes in CHORDS {
        let (source, inspected, mut scores) = read_pair(&chord_gpif(bytes));
        for reverse in [false, true] {
            if reverse {
                projected_chord(&mut scores).notes.reverse();
            }
            let mut projected = render(&scores, &inspected).unwrap();
            let xml = xml::read_tree(projected.xml.as_bytes()).unwrap();
            let guitar = xml
                .children
                .iter()
                .filter(|node| node.name == "part")
                .nth(1)
                .unwrap();
            for (bar, measure) in guitar.children.iter().enumerate() {
                let mut attacks = Vec::new();
                for (ordinal, child) in measure.children.iter().enumerate() {
                    let child_location = ensemble_place(2, 0, bar as u16 + 1, ordinal as u32 + 1);
                    let Some(mapped) = projected.source_child(child_location) else {
                        continue;
                    };
                    if let Some(projection::PairChild::Note { source, consumed }) = mapped.pair
                        && source.voice == 2
                        && source.element >= 3
                    {
                        assert!(!consumed);
                        let string = child
                            .child("notations")
                            .unwrap()
                            .child("technical")
                            .unwrap()
                            .child("string")
                            .unwrap()
                            .text()
                            .parse::<u8>()
                            .unwrap();
                        attacks.push((source.element, child.child("chord").is_some(), string));
                    }
                }
                let order = if bar == 0 && reverse { [3, 2] } else { [2, 3] };
                let expected = (3..=5)
                    .flat_map(|element| {
                        let [first, second] = if element == 3 { order } else { [2, 3] };
                        [(element, false, first), (element, true, second)]
                    })
                    .collect::<Vec<_>>();
                assert_eq!(attacks, expected);
            }
            let mut candidate = parse_musicxml(source.clone(), projected.xml.as_bytes());
            restore_source_locations(&mut candidate, &mut projected, true);
            assert!(projected.unmatched_pair_note().is_none());
            assert_eq!(candidate.report.fatal, 0);
            let occurrence = &candidate.score.as_ref().unwrap().parts[1].staves[0].voices[&2][2];
            assert_eq!(occurrence.notes.len(), 2);
            assert!(
                occurrence
                    .notes
                    .iter()
                    .all(|note| note.location == ensemble_place(2, 2, 1, 3))
            );
        }

        for fault in [
            "missing",
            "extra",
            "duplicated",
            "fret",
            "sounding",
            "written",
            "rhythm",
            "level",
            "onset",
        ] {
            let (_, _, mut scores) = read_pair(&chord_gpif(bytes));
            let beat = projected_chord(&mut scores);
            match fault {
                "missing" => {
                    beat.notes.pop();
                }
                "extra" => {
                    beat.notes.push(serde_json::from_value(serde_json::json!({
                    "string":3,"fret":0,"sounding":55,"written":67,"accidental":0,
                    "letRing":false,"palmMute":false,"dead":false,"staccato":false,"accentuated":0
                })).unwrap());
                }
                "duplicated" => beat.notes[1].string = beat.notes[0].string,
                "fret" => beat.notes[1].fret += 1,
                "sounding" => beat.notes[1].sounding += 1,
                "written" => beat.notes[1].written += 1,
                "rhythm" => beat.dots = 1,
                "level" => beat.dynamic = Some(6),
                "onset" => beat.ticks.as_mut().unwrap()[2] += 1,
                _ => unreachable!(),
            }
            let issue = render(&scores, &inspected).err().unwrap();
            assert_eq!(issue.location, Some(ensemble_place(2, 2, 1, 3)), "{fault}");
        }
    }
}

#[test]
fn a_forged_chord_child_coordinate_cannot_consume_a_sibling_note() {
    for bytes in CHORDS {
        let (source, inspected, scores) = read_pair(&chord_gpif(bytes));
        for remove in [false, true] {
            let mut projection = render(&scores, &inspected).unwrap();
            let mut candidate = parse_musicxml(source.clone(), projection.xml.as_bytes());
            let notes = &mut candidate.score.as_mut().unwrap().parts[1].staves[0]
                .voices
                .get_mut(&2)
                .unwrap()[2]
                .notes;
            if remove {
                notes.pop();
            } else {
                notes[1].location = notes[0].location;
            }
            restore_source_locations(&mut candidate, &mut projection, true);
            let failure = candidate.report.diagnostics.last().unwrap();
            assert_eq!(failure.code, "gpPairProof");
            assert_eq!(failure.location, Some(ensemble_place(2, 2, 1, 3)));
            assert!(candidate.prepare().project.is_none());
        }
    }
}
