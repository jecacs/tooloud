use super::*;

const TEXT: &[u8] =
    include_bytes!("../../../../../../tests/fixtures/import/beat-annotations/text.gp");
const PADDED: &[u8] =
    include_bytes!("../../../../../../tests/fixtures/import/beat-annotations/padded.gp");

fn inspected(bytes: &[u8]) -> (Vec<preflight::Gpif>, Vec<u8>) {
    let mut source = Source::new(SourceFormat::GpFamily, "exercise.gp", bytes);
    let archive = Archive::read_gp(bytes).unwrap();
    let gpif = archive.get(SCORE_PATH).unwrap();
    let tree = checked_gpif(&mut source, gpif).unwrap();
    let tracks =
        preflight::check_with_review(&tree, source.format, &mut Review::default()).unwrap();
    (tracks, canonical_zip(gpif).unwrap())
}

#[test]
fn exact_padded_reader_grouping_is_required_on_every_master_including_the_blank() {
    let (source, zip) = inspected(PADDED);
    let mode = annotations::Mode::PaddedBeaming;
    let read = || alpha_tab("gpif", &zip, Some(mode.evidence())).unwrap();
    let render = |scores: &[projection::Score]| {
        projection::score_xml(scores, Some(&source), mode.options(), None)
    };
    let scores = read();
    assert!(scores[0].bars[3].empty_placeholder);
    assert!(
        scores[0]
            .bars
            .iter()
            .all(|bar| bar.beaming.as_ref() == Some(&(4, vec![1, 1]))
                && bar.beaming_id.as_deref() == Some("2_4__4_1_1"))
    );
    assert!(render(&scores).is_ok());

    let mut changed = read();
    changed[0].bars[1].beaming = None;
    assert_eq!(render(&changed).err().unwrap().location.unwrap().measure, 2);
    let mut changed = read();
    changed[0].bars[3].beaming.as_mut().unwrap().1 = vec![2];
    assert_eq!(render(&changed).err().unwrap().location.unwrap().measure, 4);
    let mut changed = read();
    changed[0].bars[3].beaming_id = Some("4_4__4_1_1".into());
    assert_eq!(render(&changed).err().unwrap().location.unwrap().measure, 4);
    let mut changed = read();
    changed[0].bars[3].beaming_id = None;
    assert_eq!(render(&changed).err().unwrap().location.unwrap().measure, 4);
    let mut changed = read();
    changed[0].bars[0].beats[0].ticks = Some([0, 960, 0, 960]);
    let issue = render(&changed).err().unwrap();
    assert_eq!(issue.code, "gpReaderDisagrees");
    assert_eq!(issue.location.unwrap().measure, 1);
    let mut changed = read();
    changed[0].bars[3].empty_placeholder = false;
    assert_eq!(render(&changed).err().unwrap().location.unwrap().measure, 4);
}

#[test]
fn a_padded_blank_rejects_all_unexpected_beat_evidence() {
    let (source, zip) = inspected(PADDED);
    let mode = annotations::Mode::PaddedBeaming;
    type Mutation = (&'static str, fn(&mut projection::Beat));
    let changes: [Mutation; 5] = [
        ("dynamic", |beat| beat.dynamic = Some(4)),
        ("ticks", |beat| beat.ticks = Some([0, 960, 0, 960])),
        ("vibrato", |beat| {
            beat.vibrato = Some(projection::VibratoEvidence {
                width: 0,
                level: 4,
                ticks: [0, 960, 0, 960],
            });
        }),
        ("pick", |beat| beat.pick = Some(0)),
        ("text", |beat| beat.beat_text = Some(String::new())),
    ];
    for (field, mutate) in changes {
        let mut scores = alpha_tab("gpif", &zip, Some(mode.evidence())).unwrap();
        mutate(&mut scores[0].bars[3].beats[0]);
        let issue = projection::score_xml(&scores, Some(&source), mode.options(), None)
            .err()
            .unwrap_or_else(|| panic!("blank accepted evidence for {field}"));
        assert_eq!(issue.code, "gpReaderDisagrees", "{field}");
        assert_eq!(issue.location.unwrap().measure, 4, "{field}");
    }
}

#[test]
fn beat_text_reader_attests_every_marked_and_unmarked_owner_and_tick() {
    let (source, zip) = inspected(TEXT);
    let mode = annotations::Mode::BeatText;
    let read = || alpha_tab("gpif", &zip, Some(mode.evidence())).unwrap();
    let render = |scores: &[projection::Score]| {
        projection::score_xml(scores, Some(&source), mode.options(), None)
    };
    let mut scores = read();
    assert_eq!(
        scores[0].bars[0]
            .beats
            .iter()
            .map(|beat| beat.beat_text.as_deref())
            .collect::<Vec<_>>(),
        [
            Some("Lightly"),
            Some(""),
            Some("Lightly"),
            Some(""),
            Some(""),
            Some("")
        ]
    );
    scores[0].bars[0].beats[4].notes.reverse();
    assert!(render(&scores).is_ok());
    assert!(
        projection::score_xml(
            &scores,
            Some(&source),
            projection::MarkProjection::Compare,
            None
        )
        .is_err()
    );

    type Mutation = (usize, fn(&mut projection::Beat));
    let changes: [Mutation; 9] = [
        (0, |beat| beat.beat_text = None),
        (2, |beat| beat.beat_text = Some(String::new())),
        (1, |beat| beat.beat_text = Some("Extra".into())),
        (4, |beat| beat.beat_text = Some("Extra".into())),
        (5, |beat| beat.beat_text = Some("Extra".into())),
        (2, |beat| beat.ticks.as_mut().unwrap()[2] -= 480),
        (3, |beat| beat.ticks.as_mut().unwrap()[3] += 1),
        (0, |beat| beat.notes[0].sounding += 1),
        (4, |beat| beat.notes[1].string = beat.notes[0].string),
    ];
    for (index, mutate) in changes {
        let mut scores = read();
        mutate(&mut scores[0].bars[0].beats[index]);
        assert!(render(&scores).is_err(), "mutation for beat index {index}");
    }
    let mut wrong_voice = read();
    wrong_voice[0].bars[0].second_voice = Some(Vec::new());
    assert!(render(&wrong_voice).is_err());
    let mut dropped = read();
    dropped[0].bars[0].beats.remove(2);
    assert!(render(&dropped).is_err());
}
