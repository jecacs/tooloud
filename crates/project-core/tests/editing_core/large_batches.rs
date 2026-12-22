//! A batch lists what it changed even when it reaches across more bars than it
//! records one by one.

use super::*;

#[test]
fn changes_past_the_recorded_cells_follow_in_score_and_grid_order() {
    // 255 voices over 261 bars, almost all of them empty. Voice 1 plays in
    // bars 1, 2 and 261 and voice 2 in bar 1.
    let c4 = pitch(Step::C, 4);
    let whole = |id, measure| tone(id, at(measure, 0, 1), NoteValue::Whole, c4);
    let mut voices = vec![
        voice(1, vec![whole(1, 1), whole(2, 2), whole(3, 261)], vec![]),
        voice(2, vec![whole(4, 1)], vec![]),
    ];
    voices.extend((3..=255).map(|number| voice(number, vec![], vec![])));
    let part = Part::new(
        part_id(PIANO),
        InstrumentAssignment::piano(),
        [staff(TREBLE, voices, Markings::default())],
    )
    .unwrap();
    let timeline = Timeline::new(plain_bars(261)).unwrap();
    let start = project(timeline, vec![part], vec![]);

    // The note in bar 260 is recorded. The copy then reads and fills 258
    // bars in 255 voices, which is 65,790 cells and past the 65,536 that a
    // batch records.
    let batch = || {
        vec![
            Command::InsertNote {
                voice: slot(TREBLE, 2),
                position: at(260, 0, 1),
                value: written(NoteValue::Whole),
                input: NoteInput::Pitched { written: c4 },
            },
            Command::CopyMeasures {
                source: (1..=129).map(bar).collect(),
                target_start: bar(130),
                scope: CopyScope::AllParts,
            },
            Command::DeleteMeasure { measure: bar(261) },
        ]
    };
    let committed = commit(&start, batch());
    let changed = [(2, 260), (1, 130), (1, 131), (1, 261), (2, 130)];
    assert_eq!(
        committed.region,
        changed.map(|(voice, measure)| { span(slot(TREBLE, voice), measure, r(0, 1), r(4, 1)) })
    );
    // The batch depends on the whole project, and still names every cell
    // that it writes.
    let (reads, writes) = facts(&start, batch());
    assert!(reads.contains(&Dependency::Document));
    let cells: HashSet<Dependency> = writes
        .into_iter()
        .filter(|fact| matches!(fact, Dependency::Cell { .. }))
        .collect();
    assert_eq!(
        cells,
        changed
            .map(|(voice, measure)| cell(slot(TREBLE, voice), measure))
            .into()
    );
}
