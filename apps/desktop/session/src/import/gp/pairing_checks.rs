use super::*;

const EXERCISE: &[u8] =
    include_bytes!("../../../../../../tests/fixtures/import/paired/two-voices.gp");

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
    let (mut projection, qualification) =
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
