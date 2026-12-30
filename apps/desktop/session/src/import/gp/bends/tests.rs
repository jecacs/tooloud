use super::super::{
    Archive, SCORE_PATH, alpha_tab, canonical_zip, checked_gpif, preflight,
    restore_source_locations,
};
use super::*;
use crate::import::parse_musicxml;

const SIBLING: &[u8] =
    include_bytes!("../../../../../../../tests/fixtures/import/bends/gp7-early-sibling.gp");

#[test]
fn reordered_reader_chord_binds_each_note_to_its_physical_string() {
    let mut source = Source::new(SourceFormat::GpFamily, "sibling.gp", SIBLING);
    let archive = Archive::read_gp(SIBLING).unwrap();
    let gpif = archive.get(SCORE_PATH).unwrap();
    let tree = checked_gpif(&mut source, gpif).unwrap();
    let guitars = preflight::check(&tree, source.format).unwrap();
    let canonical = canonical_zip(gpif).unwrap();
    let fresh = || alpha_tab("gpif", &canonical, Some("bends")).unwrap();
    let options = projection::Options {
        marks: projection::MarkProjection::Compare,
        spell_standard_tuning: true,
        written_bends: true,
        written_vibrato: false,
        written_transitions: false,
        ..projection::MarkProjection::Compare.into()
    };
    let render =
        |scores: &[projection::Score]| projection::score_xml(scores, Some(&guitars), options, None);
    let prove = |scores: &[projection::Score]| Proof::from_reader(&source, &guitars[0], scores);

    let mut reversed = fresh();
    reversed[0].bars[0].beats[0].notes.reverse();
    let proof = prove(&reversed).unwrap();
    let mut rendered = render(&reversed).unwrap();
    let mut candidate = parse_musicxml(source.clone(), rendered.xml.as_bytes());
    restore_source_locations(&mut candidate, &mut rendered, false);
    let score = candidate.score.as_mut().unwrap();
    proof.restore(score).unwrap();
    let chord = &score.parts[0].staves[0].voices[&1][0].notes;
    for (string, fret, expected) in [(1, 3, Some(&[[0, 0], [50, 4], [100, 4]][..])), (2, 8, None)] {
        let tone = chord
            .iter()
            .find(|tone| tone.stop == Some(Stop { string, fret }))
            .unwrap();
        assert_eq!(tone.bend.as_ref().map(FrettedBend::points), expected);
        assert_eq!(tone.written.unwrap().spelled().unwrap().midi(), 79);
        assert_eq!(tone.location, location(0, 1));
    }

    let mut duplicate = fresh();
    let chord = &mut duplicate[0].bars[0].beats[0].notes;
    chord[0].string = chord[1].string;
    assert_eq!(
        prove(&duplicate).unwrap_err().location,
        Some(location(0, 1))
    );
    assert!(render(&duplicate).is_err());

    let mut missing = fresh();
    missing[0].bars[0].beats[0]
        .notes
        .retain(|note| note.string != 2);
    assert_eq!(prove(&missing).unwrap_err().location, Some(location(0, 1)));
    assert!(render(&missing).is_err());

    let mut missing_evidence = fresh();
    missing_evidence[0].bars[0].beats[0]
        .notes
        .iter_mut()
        .find(|note| note.string == 2)
        .unwrap()
        .bend = None;
    assert_eq!(
        prove(&missing_evidence).unwrap_err().location,
        Some(location(0, 1))
    );
    assert!(render(&missing_evidence).is_err());
}

#[test]
fn reader_coordinates_allow_only_the_pinned_normalization() {
    let arch = FrettedBend::new(&[[0, 0], [23, 4], [100, 0]]).unwrap();
    let mut reader = ReaderBend {
        kind: 4,
        points: vec![(0.0, 0), (23.0 * 0.6, 4), (23.0 * 0.6, 4), (60.0, 0)],
    };
    assert!(reader.matches(Some(arch)));
    reader.points[2] = (13.8, 4);
    assert!(!reader.matches(Some(arch)));
    reader.points[1] = (24.0 * 0.6, 4);
    reader.points[2] = reader.points[1];
    assert!(!reader.matches(Some(arch)));
    assert!(!reader.matches(None));
}
