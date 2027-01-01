use super::*;
use NoteValue::{Quarter, Sixteenth};
use librecompose_playback_plan::{Hold, PerformedNote};
use librecompose_project_core::{
    Capo, Fingering, Fret, FrettedNote, NoteContent, StringNumber, TempoChange,
};

fn fretted(n: u128, string: u8, fret: u8, step: Step, octave: i8, marked: bool) -> Note {
    let pitch = SpelledPitch::new(step, Alteration::Natural, octave).unwrap();
    let fingering = Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret));
    Note::new(
        id(n),
        NoteContent::Fretted(FrettedNote::new(pitch, fingering).with_let_ring(marked)),
    )
}

fn high_e(n: u128, marked: bool) -> Note {
    fretted(n, 1, 0, Step::E, 4, marked)
}

fn open_b(n: u128) -> Note {
    fretted(n, 2, 0, Step::B, 3, false)
}

fn open_g(n: u128) -> Note {
    fretted(n, 3, 0, Step::G, 3, false)
}

fn guitar(n: u128, staff: Staff) -> Part {
    part(
        n,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        &[staff],
    )
}

fn quarter_tempo(qpm: i64) -> TempoMark {
    TempoMark::quarter(q(qpm, 1).quarters()).unwrap()
}

fn quarter_event(n: u128, offset: i64, note: Note) -> Event {
    event(n, 1, offset, Quarter, note)
}

fn matching_notes(plan: &ScorePlan, note: u128) -> impl Iterator<Item = &PerformedNote> {
    plan.notes()
        .iter()
        .filter(move |entry| entry.segments[0].id.note == id(note))
}

fn note_frames(plan: &ScorePlan, note: u128) -> (i64, i64) {
    let mut notes = matching_notes(plan, note);
    let entry = notes.next().unwrap();
    assert!(notes.next().is_none());
    (entry.first_frame.get(), entry.end_frame.get())
}

#[test]
fn chord_tone_release_follows_other_strings_to_reattack_at_both_rates() {
    let build = |tempo, marked| {
        let chord = Event::chord(
            EventId::new(1).unwrap(),
            at(bar(1), 0),
            value(Quarter),
            [high_e(1, marked), open_b(2)],
        )
        .unwrap();
        project(
            bars(1).with_tempo(tempo),
            &[guitar(
                1,
                staff(
                    1,
                    [
                        chord,
                        quarter_event(2, 1, open_g(3)),
                        quarter_event(3, 2, fretted(4, 1, 3, Step::G, 4, false)),
                    ],
                ),
            )],
            &[],
        )
    };
    let constant = TempoMap::constant(quarter_tempo(120));
    let changed = TempoMap::new([
        TempoChange::new(q(0, 1), quarter_tempo(120)),
        TempoChange::new(q(3, 2), quarter_tempo(96)),
    ])
    .unwrap();
    let routes = [route(1, Slot::First, 0)];
    for (tempo, rate, quarter, reattack) in [
        (constant.clone(), 48_000, 24_000, 48_000),
        (constant, 44_100, 22_050, 44_100),
        (changed.clone(), 48_000, 24_000, 51_000),
        (changed, 44_100, 22_050, 46_856),
    ] {
        let plain = compile(&build(tempo.clone(), false), rate, &routes).unwrap();
        assert_eq!(note_frames(&plain, 1), (0, quarter));
        let marked = build(tempo, true);
        let description = marked.describe_note(id(1)).unwrap();
        assert_eq!(description.position, at(bar(1), 0));
        assert_eq!(description.written_value, value(Quarter));
        assert_eq!(description.length.value(), q(1, 1).quarters());
        assert_eq!(description.end, at(bar(1), 1).offset());

        let plan = compile(&marked, rate, &routes).unwrap();
        assert_eq!(plan.notes().len(), plain.notes().len());
        assert_eq!(note_frames(&plan, 2), (0, quarter));
        assert_eq!(plan.notes()[1..], plain.notes()[1..]);
        assert_eq!(note_frames(&plan, 4).0, reattack);
        let first = matching_notes(&plan, 1).next().unwrap();
        assert_eq!((first.key, first.velocity), (64, 80));
        assert_eq!((first.start, first.end), (q(0, 1), q(2, 1)));
        assert_eq!(note_frames(&plan, 1), (0, reattack));
        assert_eq!(first.segments, plain.notes()[0].segments);
        assert_eq!(plan.holds()[0].end_frame.get(), reattack);
        assert_eq!(plan.holds().len(), 4);
        assert!(plan.diagnostics().is_empty());
    }
}

#[test]
fn release_stops_at_passage_end_or_the_start_of_a_rest_or_gap() {
    let start = || quarter_event(1, 0, high_e(1, true));
    let rest = Event::rest(EventId::new(2).unwrap(), at(bar(1), 1), value(Quarter)).unwrap();
    for (events, expected) in [
        (
            vec![
                start(),
                quarter_event(2, 1, open_b(2)),
                quarter_event(3, 2, open_g(3)),
            ],
            72_000,
        ),
        (vec![start(), rest, quarter_event(3, 2, open_g(3))], 24_000),
        (vec![start(), quarter_event(3, 2, open_g(3))], 24_000),
    ] {
        let score = project(bars(1), &[guitar(1, staff(1, events))], &[]);
        let plan = compile(&score, 48_000, &[route(1, Slot::First, 0)]).unwrap();
        assert_eq!(note_frames(&plan, 1), (0, expected));
        assert_eq!(note_frames(&plan, 3), (48_000, 72_000));
    }
}

#[test]
fn subframe_gap_still_stops_the_release() {
    let after_gap = MeasurePosition::new(
        bar(1),
        LocalOffset::new(q(10_001, 10_000).quarters()).unwrap(),
    );
    let score = project(
        bars(1),
        &[guitar(
            1,
            staff(
                1,
                [
                    quarter_event(1, 0, high_e(1, true)),
                    Event::new(
                        EventId::new(2).unwrap(),
                        after_gap,
                        value(Quarter),
                        open_b(2),
                    )
                    .unwrap(),
                ],
            ),
        )],
        &[],
    );
    let plan = compile(&score, 1_000, &[route(1, Slot::First, 0)]).unwrap();
    assert_eq!(note_frames(&plan, 1), (0, 500));
    assert_eq!(note_frames(&plan, 2).0, 500);
    assert_eq!(plan.notes()[0].end, q(1, 1));
    assert_eq!(plan.notes()[1].start, q(10_001, 10_000));
}

#[test]
fn adjacent_events_in_other_voices_and_parts_do_not_extend_the_release() {
    let two_voices = Staff::new(
        StaffId::new(1).unwrap(),
        [
            Voice::new(
                VoiceNumber::new(1).unwrap(),
                [quarter_event(1, 0, high_e(1, true))],
            )
            .unwrap(),
            Voice::new(
                VoiceNumber::new(2).unwrap(),
                [quarter_event(2, 1, open_b(2))],
            )
            .unwrap(),
        ],
    )
    .unwrap();
    let score = project(
        bars(1),
        &[
            guitar(1, two_voices),
            guitar(2, staff(2, [quarter_event(3, 1, open_g(3))])),
            part(
                3,
                InstrumentAssignment::piano(),
                &[staff(3, [quarter_event(4, 1, note(4))])],
            ),
        ],
        &[],
    );
    let routes = [
        route(1, Slot::First, 0),
        route(2, Slot::First, 1),
        route(3, Slot::Second, 0),
    ];
    let plan = compile(&score, 48_000, &routes).unwrap();
    assert_eq!(note_frames(&plan, 1), (0, 24_000));
    for n in 2..=4 {
        assert_eq!(note_frames(&plan, n), (24_000, 48_000));
    }
}

#[test]
fn repeated_occurrences_resolve_each_release_at_its_own_bar_end() {
    let timeline = bars(2)
        .with_form([bar(1), bar(2), bar(1)])
        .unwrap()
        .with_tempo(
            TempoMap::new([
                TempoChange::new(q(0, 1), quarter_tempo(120)),
                TempoChange::new(q(8, 1), quarter_tempo(60)),
            ])
            .unwrap(),
        );
    let score = project(
        timeline,
        &[guitar(
            1,
            staff(
                1,
                [
                    quarter_event(1, 2, high_e(1, true)),
                    quarter_event(2, 3, open_b(2)),
                    event(3, 2, 0, Quarter, open_g(3)),
                ],
            ),
        )],
        &[],
    );
    let plan = compile(&score, 48_000, &[route(1, Slot::First, 0)]).unwrap();
    assert_eq!(
        matching_notes(&plan, 1)
            .map(|note| (
                note.segments[0].id.occurrence.pass(),
                note.start,
                note.end,
                note.first_frame.get(),
                note.end_frame.get()
            ))
            .collect::<Vec<_>>(),
        [
            (1, q(2, 1), q(4, 1), 48_000, 96_000),
            (2, q(10, 1), q(12, 1), 288_000, 384_000),
        ]
    );
    assert_eq!(note_frames(&plan, 3), (96_000, 120_000));
}

#[test]
fn existing_tie_chain_has_precedence_over_either_marked_note() {
    let build = |marked| {
        project(
            bars(1),
            &[guitar(
                1,
                staff(
                    1,
                    [
                        quarter_event(1, 0, high_e(1, marked)),
                        quarter_event(2, 1, fretted(2, 2, 5, Step::E, 4, marked)),
                        quarter_event(3, 2, open_g(3)),
                    ],
                ),
            )],
            &[Tie::new(id(1), id(2))],
        )
    };
    let routes = [route(1, Slot::First, 0)];
    let plain = compile(&build(false), 48_000, &routes).unwrap();
    let plan = compile(&build(true), 48_000, &routes).unwrap();
    assert_eq!(plan, plain);
    assert_eq!(note_frames(&plan, 1), (0, 48_000));
    assert_eq!(matching_notes(&plan, 2).count(), 0);
    assert_eq!(plan.notes()[0].segments.len(), 2);
}

#[test]
fn longer_hold_keeps_the_existing_equal_key_policy_for_both_routes() {
    let score = project(
        bars(1),
        &[
            guitar(
                1,
                staff(
                    1,
                    [
                        quarter_event(1, 0, high_e(1, true)),
                        quarter_event(2, 1, open_b(2)),
                    ],
                ),
            ),
            guitar(2, staff(2, [quarter_event(3, 1, high_e(3, false))])),
            guitar(3, staff(3, [quarter_event(4, 1, high_e(4, false))])),
        ],
        &[],
    );
    let routes = [
        route(1, Slot::First, 0),
        route(2, Slot::First, 0),
        route(3, Slot::Second, 0),
    ];
    let plan = compile(&score, 48_000, &routes).unwrap();
    let holds = plan
        .holds()
        .iter()
        .filter(|hold| hold.key == 64)
        .map(|hold| {
            (
                hold.route.slot,
                hold.first_frame.get(),
                hold.end_frame.get(),
                hold.contributors.len(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        holds,
        [
            (Slot::First, 0, 48_000, 2),
            (Slot::Second, 24_000, 48_000, 1)
        ]
    );
    let suppressed = plan
        .diagnostics()
        .iter()
        .filter_map(|entry| match entry {
            Diagnostic::SuppressedAttack { attack, held_by } => Some((attack.note, held_by.note)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(suppressed, [(id(3), id(1))]);
}

#[test]
fn longer_release_keeps_the_zero_frame_written_span_error() {
    let position = MeasurePosition::new(bar(1), LocalOffset::new(q(1, 4).quarters()).unwrap());
    let score = project(
        bars(1),
        &[guitar(
            1,
            staff(
                1,
                [
                    event(1, 1, 0, Sixteenth, high_e(1, true)),
                    Event::new(
                        EventId::new(2).unwrap(),
                        position,
                        value(NoteValue::Half),
                        open_b(2),
                    )
                    .unwrap(),
                ],
            ),
        )],
        &[],
    );
    assert!(
        matches!(compile(&score, 1, &[route(1, Slot::First, 0)]), Err(Error::NoteRange(note)) if note.note == id(1))
    );
}

#[test]
fn preview_restarts_a_later_unison_cohort_while_two_strings_ring() {
    let e = |id, string, fret, marked| fretted(id, string, fret, Step::E, 4, marked);
    let staves = Staff::new(
        StaffId::new(1).unwrap(),
        [
            Voice::new(
                VoiceNumber::new(1).unwrap(),
                [
                    quarter_event(1, 0, e(1, 1, 0, true)),
                    quarter_event(2, 1, open_g(2)),
                    quarter_event(3, 2, open_g(3)),
                    quarter_event(4, 3, e(4, 1, 0, false)),
                ],
            )
            .unwrap(),
            Voice::new(
                VoiceNumber::new(2).unwrap(),
                [
                    quarter_event(5, 0, e(5, 2, 5, true)),
                    quarter_event(6, 1, open_g(6)),
                    quarter_event(7, 2, e(7, 3, 9, false)),
                    quarter_event(8, 3, open_b(8)),
                ],
            )
            .unwrap(),
            Voice::new(
                VoiceNumber::new(3).unwrap(),
                [event(9, 1, 1, NoteValue::Half, e(9, 4, 14, false))],
            )
            .unwrap(),
            Voice::new(
                VoiceNumber::new(4).unwrap(),
                [quarter_event(10, 2, e(10, 5, 19, false))],
            )
            .unwrap(),
        ],
    )
    .unwrap();
    let score = project(bars(1), &[guitar(1, staves)], &[]);
    let plan = compile(&score, 48_000, &[route(1, Slot::First, 0)]).unwrap();
    let unisons = |holds: &[Hold]| {
        holds
            .iter()
            .filter(|hold| hold.key == 64)
            .map(|hold| {
                (
                    hold.first_frame.get(),
                    hold.end_frame.get(),
                    hold.contributors.len(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(unisons(plan.holds()), [(0, 72_000, 5), (72_000, 96_000, 1)]);
    assert_eq!(
        unisons(&plan.preview_holds(|_| false)),
        [
            (0, 72_000, 2),
            (24_000, 72_000, 1),
            (48_000, 72_000, 2),
            (72_000, 96_000, 1),
        ]
    );
}

#[test]
fn short_retrigger_leaves_a_longer_hold_available_after_the_ring_ends() {
    let preview_and_midi = |ring| {
        let voices = [
            [
                quarter_event(1, 0, high_e(1, ring)),
                quarter_event(2, 1, open_g(2)),
                quarter_event(
                    3,
                    2,
                    Note::fretted(
                        id(3),
                        SpelledPitch::new(Step::F, Alteration::Sharp, 4).unwrap(),
                        Fingering::new(StringNumber::new(1).unwrap(), Fret::new(2)),
                    ),
                ),
            ]
            .to_vec(),
            vec![event(
                4,
                1,
                0,
                NoteValue::Whole,
                fretted(4, 4, 14, Step::E, 4, false),
            )],
            vec![
                quarter_event(5, 1, fretted(5, 2, 5, Step::E, 4, false)),
                quarter_event(6, 3, fretted(6, 2, 5, Step::E, 4, false)),
            ],
        ]
        .into_iter()
        .enumerate()
        .map(|(index, events)| {
            Voice::new(VoiceNumber::new(index as u8 + 1).unwrap(), events).unwrap()
        });
        let staff = Staff::new(StaffId::new(1).unwrap(), voices).unwrap();
        let score = project(bars(1), &[guitar(1, staff)], &[]);
        let plan = compile(&score, 48_000, &[route(1, Slot::First, 0)]).unwrap();
        let e4 = |holds: &[Hold]| {
            holds
                .iter()
                .filter(|hold| hold.key == 64)
                .map(|hold| (hold.first_frame.get(), hold.end_frame.get()))
                .collect::<Vec<_>>()
        };
        (e4(&plan.preview_holds(|_| false)), e4(plan.holds()))
    };

    let (preview, midi) = preview_and_midi(false);
    assert_eq!(preview, [(0, 96_000)]);
    assert_eq!(midi, [(0, 96_000)]);
    let (preview, midi) = preview_and_midi(true);
    assert_eq!(midi, [(0, 96_000)]);
    assert_eq!(preview, [(0, 96_000), (24_000, 48_000)]);
}
