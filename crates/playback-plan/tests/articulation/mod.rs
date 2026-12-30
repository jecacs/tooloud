use super::*;
use FrettedArticulation::{Accent, Dead, HeavyAccent, Staccato, Tenuto};
use NoteValue::{Eighth, Half, Quarter, SixtyFourth};
use librecompose_project_core::{
    Capo, Fingering, Fret, FrettedArticulation, FrettedNote, NoteContent, StringNumber,
    TempoChange, TupletRatio,
};

fn e4(string: u8, fret: u8) -> FrettedNote {
    let pitch = SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap();
    let stop = Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret));
    FrettedNote::new(pitch, stop)
}

fn fretted(n: u128, string: u8, fret: u8, articulation: Option<FrettedArticulation>) -> Note {
    Note::new(
        id(n),
        NoteContent::Fretted(e4(string, fret).with_articulation(articulation)),
    )
}

fn offset(n: i64, d: u64) -> MeasurePosition {
    MeasurePosition::new(bar(1), LocalOffset::new(q(n, d).quarters()).unwrap())
}

fn stepped_tempo(change: PerformancePosition) -> TempoMap {
    let tempo = |qpm| TempoMark::quarter(q(qpm, 1).quarters()).unwrap();
    TempoMap::new([
        TempoChange::new(q(0, 1), tempo(120)),
        TempoChange::new(change, tempo(60)),
    ])
    .unwrap()
}

fn guitar(n: u128, staff: Staff) -> Part {
    part(
        n,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        &[staff],
    )
}

fn unison_chord(
    first: Option<FrettedArticulation>,
    second: Option<FrettedArticulation>,
) -> Project {
    let chord = Event::chord(
        EventId::new(1).unwrap(),
        at(bar(1), 0),
        value(Quarter),
        [fretted(1, 1, 0, first), fretted(2, 2, 5, second)],
    )
    .unwrap();
    project(bars(1), &[guitar(1, staff(1, [chord]))], &[])
}

#[test]
fn dead_unison_gets_its_own_hold() {
    let dead = Some(Dead);
    let routes = [route(1, Slot::First, 0)];
    for (first, second) in [(dead, None), (None, dead)] {
        let score = unison_chord(first, second);
        let plan = compile(&score, 48_000, &routes).unwrap();
        assert_eq!(plan.notes().len(), 2);
        assert_eq!(plan.holds().len(), 2);
        for (index, (hold, expected_dead)) in plan
            .holds()
            .iter()
            .zip([first.is_some(), second.is_some()])
            .enumerate()
        {
            assert_eq!(hold.contributors, [index]);
            let note = &plan.notes()[index];
            assert_eq!(note.segments[0].id.note, id(index as u128 + 1));
            assert_eq!((note.dead, hold.dead), (expected_dead, expected_dead));
            assert_eq!(note.percussion, None);
            assert_eq!((note.route, hold.route), (routes[0].route, routes[0].route));
            assert_eq!((note.key, hold.key), (64, 64));
            let release = if expected_dead { 3_000 } else { 24_000 };
            assert_eq!((hold.first_frame.get(), hold.end_frame.get()), (0, release));
            assert_eq!(
                (note.first_frame, note.end_frame),
                (hold.first_frame, hold.end_frame)
            );
        }
        assert!(plan.diagnostics().is_empty());
    }
}

#[test]
fn plain_unison_still_coalesces() {
    let score = unison_chord(None, None);
    let plan = compile(&score, 48_000, &[route(1, Slot::First, 0)]).unwrap();
    assert_eq!(plan.notes().len(), 2);
    let [hold] = plan.holds() else {
        panic!("one pitched hold expected");
    };
    assert_eq!(hold.contributors, [0, 1]);
    assert!(!hold.dead);
    assert!(matches!(
        plan.diagnostics(),
        [Diagnostic::SuppressedAttack { .. }]
    ));
}

#[test]
fn shortened_span_that_rounds_to_no_frames_is_rejected() {
    let routes = [route(1, Slot::First, 0)];
    let plain = compile(&unison_chord(None, None), 1, &routes).unwrap();
    assert_eq!(plain.holds()[0].end_frame.get(), 1);
    for articulation in [Dead, Staccato] {
        assert!(matches!(
            compile(&unison_chord(Some(articulation), None), 1, &routes),
            Err(Error::NoteRange(note)) if note.note == id(1)
        ));
    }
}

#[test]
fn each_mark_shapes_the_release_and_velocity_of_its_own_attack() {
    let routes = [route(1, Slot::First, 0)];
    for (articulation, end, frame, velocity) in [
        (Dead, q(1, 8), 3_000, 80),
        (Staccato, q(1, 2), 12_000, 80),
        (Tenuto, q(1, 1), 24_000, 84),
        (Accent, q(1, 1), 24_000, 96),
        (HeavyAccent, q(1, 1), 24_000, 112),
    ] {
        let score = project(
            bars(1),
            &[guitar(
                1,
                staff(
                    1,
                    [event(
                        1,
                        1,
                        0,
                        Quarter,
                        fretted(1, 1, 0, Some(articulation)),
                    )],
                ),
            )],
            &[],
        );
        let plan = compile(&score, 48_000, &routes).unwrap();
        let note = &plan.notes()[0];
        let hold = &plan.holds()[0];
        assert_eq!((note.start, note.end), (q(0, 1), end));
        assert_eq!((hold.start, hold.end), (q(0, 1), end));
        assert_eq!((hold.first_frame.get(), hold.end_frame.get()), (0, frame));
        assert_eq!((note.velocity, hold.velocity), (velocity, velocity));
    }
}

#[test]
fn dead_caps_the_musical_length_and_rounds_the_absolute_end() {
    let routes = [route(1, Slot::First, 0)];
    for (onset, written, rate, start, end, frames) in [
        (offset(0, 1), Quarter, 44_100, q(0, 1), q(1, 8), (0, 2_756)),
        // The exact onset is 0.25 frames and the exact release is 2756.5.
        (
            offset(1, 88_200),
            Quarter,
            44_100,
            q(1, 88_200),
            q(5_513, 44_100),
            (0, 2_757),
        ),
        (
            offset(0, 1),
            SixtyFourth,
            48_000,
            q(0, 1),
            q(1, 16),
            (0, 1_500),
        ),
    ] {
        let attack = Event::new(
            EventId::new(1).unwrap(),
            onset,
            value(written),
            fretted(1, 1, 0, Some(Dead)),
        )
        .unwrap();
        let score = project(bars(1), &[guitar(1, staff(1, [attack]))], &[]);
        let plan = compile(&score, rate, &routes).unwrap();
        let hold = &plan.holds()[0];
        assert_eq!((hold.start, hold.end), (start, end));
        assert_eq!((hold.first_frame.get(), hold.end_frame.get()), frames);
    }
}

#[test]
fn gates_use_exact_lengths_through_tempo_steps() {
    let routes = [route(1, Slot::First, 0)];
    let triplet = WrittenValue::with_tuplet(Eighth, 0, TupletRatio::TRIPLET).unwrap();
    for (mark, onset, written, tempo_step, end, frames) in [
        (
            Dead,
            offset(0, 1),
            value(Quarter),
            q(1, 16),
            q(1, 8),
            (0, 4_500),
        ),
        (
            Staccato,
            offset(1, 3),
            triplet,
            q(5, 12),
            q(1, 2),
            (8_000, 14_000),
        ),
    ] {
        let attack = Event::new(
            EventId::new(1).unwrap(),
            onset,
            written,
            fretted(1, 1, 0, Some(mark)),
        )
        .unwrap();
        let timeline = bars(1).with_tempo(stepped_tempo(tempo_step));
        let score = project(timeline, &[guitar(1, staff(1, [attack]))], &[]);
        let plan = compile(&score, 48_000, &routes).unwrap();
        let hold = &plan.holds()[0];
        assert_eq!(hold.end, end);
        assert_eq!((hold.first_frame.get(), hold.end_frame.get()), frames);
    }
}

#[test]
fn each_repeat_places_a_new_transient_at_its_own_tempo() {
    let timeline = bars(2)
        .with_form([bar(1), bar(2), bar(1)])
        .unwrap()
        .with_tempo(stepped_tempo(q(8, 1)));
    let attack = event(1, 1, 2, Quarter, fretted(1, 1, 0, Some(Dead)));
    let score = project(timeline, &[guitar(1, staff(1, [attack]))], &[]);
    let plan = compile(&score, 48_000, &[route(1, Slot::First, 0)]).unwrap();
    let spans = plan
        .holds()
        .iter()
        .map(|hold| {
            let note = &plan.notes()[hold.contributors[0]];
            (
                note.segments[0].id.occurrence.pass(),
                hold.dead,
                hold.start,
                hold.end,
                hold.first_frame.get(),
                hold.end_frame.get(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        spans,
        [
            (1, true, q(2, 1), q(17, 8), 48_000, 51_000),
            (2, true, q(10, 1), q(81, 8), 288_000, 294_000),
        ]
    );
}

#[test]
fn overlapping_dead_strokes_keep_two_separate_transients() {
    let first = event(1, 1, 0, Quarter, fretted(1, 1, 0, Some(Dead)));
    let second = Event::new(
        EventId::new(2).unwrap(),
        offset(1, 16),
        value(Quarter),
        fretted(2, 2, 5, Some(Dead)),
    )
    .unwrap();
    let score = project(
        bars(1),
        &[guitar(1, staff(1, [first])), guitar(2, staff(2, [second]))],
        &[],
    );
    let routes = [route(1, Slot::First, 0), route(2, Slot::First, 0)];
    let plan = compile(&score, 48_000, &routes).unwrap();
    let [first, second] = plan.holds() else {
        panic!("each dead stroke must have a hold");
    };
    assert!(first.dead && second.dead);
    assert_eq!((first.key, second.key), (64, 64));
    assert_eq!((first.first_frame.get(), first.end_frame.get()), (0, 3_000));
    assert_eq!(
        (second.first_frame.get(), second.end_frame.get()),
        (1_500, 4_500)
    );
    assert_eq!(first.contributors, [0]);
    assert_eq!(second.contributors, [1]);
    assert!(plan.diagnostics().is_empty());
}

#[test]
fn dead_between_pitched_attacks_keeps_the_active_pitched_hold() {
    let first = event(1, 1, 0, Half, fretted(1, 1, 0, Some(Accent)));
    let dead = Event::new(
        EventId::new(2).unwrap(),
        offset(1, 2),
        value(Quarter),
        fretted(2, 2, 5, Some(Dead)),
    )
    .unwrap();
    let last = Event::new(
        EventId::new(3).unwrap(),
        offset(3, 2),
        value(Quarter),
        fretted(3, 1, 0, Some(HeavyAccent)),
    )
    .unwrap();
    let score = project(
        bars(1),
        &[
            guitar(1, staff(1, [first])),
            guitar(2, staff(2, [dead, last])),
        ],
        &[],
    );
    let routes = [route(1, Slot::First, 0), route(2, Slot::First, 0)];
    let plan = compile(&score, 48_000, &routes).unwrap();
    let [pitched, dead] = plan.holds() else {
        panic!("one pitched hold and one transient expected");
    };
    assert!(!pitched.dead && dead.dead);
    assert_eq!(pitched.contributors, [0, 2]);
    assert_eq!(dead.contributors, [1]);
    assert_eq!(
        pitched
            .contributors
            .iter()
            .map(|&i| plan.notes()[i].segments[0].id.note)
            .collect::<Vec<_>>(),
        [id(1), id(3)]
    );
    assert_eq!(plan.notes()[2].velocity, 112);
    assert_eq!(pitched.velocity, 96);
    assert_eq!(
        (pitched.first_frame.get(), pitched.end_frame.get()),
        (0, 60_000)
    );
    assert_eq!(
        (dead.first_frame.get(), dead.end_frame.get()),
        (12_000, 15_000)
    );
    assert_eq!(
        plan.diagnostics(),
        [Diagnostic::SuppressedAttack {
            attack: plan.notes()[2].segments[0].id,
            held_by: plan.notes()[0].segments[0].id,
        }]
    );
}

#[test]
fn dead_reattack_ends_let_ring_on_its_string() {
    let ring = Note::new(id(1), NoteContent::Fretted(e4(1, 0).with_let_ring(true)));
    let score = project(
        bars(1),
        &[guitar(
            1,
            staff(
                1,
                [
                    event(1, 1, 0, Quarter, ring),
                    event(2, 1, 1, Quarter, fretted(2, 2, 5, None)),
                    event(3, 1, 2, Quarter, fretted(3, 1, 0, Some(Dead))),
                    event(4, 1, 3, Quarter, fretted(4, 2, 5, None)),
                ],
            ),
        )],
        &[],
    );
    let plan = compile(&score, 48_000, &[route(1, Slot::First, 0)]).unwrap();
    let ring = &plan.notes()[0];
    let dead = &plan.notes()[2];
    assert_eq!(ring.segments[0].id.note, id(1));
    assert_eq!(dead.segments[0].id.note, id(3));
    assert_eq!(
        (ring.end, dead.start, dead.end),
        (q(2, 1), q(2, 1), q(17, 8))
    );
    assert_eq!(
        (
            ring.end_frame.get(),
            dead.first_frame.get(),
            dead.end_frame.get()
        ),
        (48_000, 48_000, 51_000)
    );
}

#[test]
fn ties_keep_the_chain_and_only_the_initiating_attack_emphasis() {
    let routes = [route(1, Slot::First, 0)];
    for (first, second, velocity) in [(Staccato, HeavyAccent, 80), (Accent, Tenuto, 96)] {
        let score = project(
            bars(1),
            &[guitar(
                1,
                staff(
                    1,
                    [
                        event(1, 1, 0, Quarter, fretted(1, 1, 0, Some(first))),
                        event(2, 1, 1, Quarter, fretted(2, 1, 0, Some(second))),
                    ],
                ),
            )],
            &[Tie::new(id(1), id(2))],
        );
        let plan = compile(&score, 48_000, &routes).unwrap();
        let [note] = plan.notes() else {
            panic!("one tied attack expected");
        };
        assert_eq!(
            note.segments
                .iter()
                .map(|segment| segment.id.note)
                .collect::<Vec<_>>(),
            [id(1), id(2)]
        );
        assert_eq!(note.end, q(2, 1));
        assert_eq!(
            (note.velocity, plan.holds()[0].velocity),
            (velocity, velocity)
        );
        assert_eq!((note.first_frame.get(), note.end_frame.get()), (0, 48_000));
    }
}

#[test]
fn velocity_saturates_and_equal_keys_across_routes_stay_independent() {
    let track = |n, mark, dynamic| {
        let attack = event(n, 1, 0, Quarter, fretted(n, 1, 0, Some(mark)));
        let staff = staff(n, [attack])
            .with_dynamics([DynamicMark::staff(at(bar(1), 0), dynamic)])
            .unwrap();
        guitar(n, staff)
    };
    let score = project(
        bars(1),
        &[
            track(1, HeavyAccent, Dynamic::F),
            track(2, Accent, Dynamic::Ff),
            track(3, Tenuto, Dynamic::Fff),
            track(4, Staccato, Dynamic::P),
        ],
        &[],
    );
    let routes = [
        route(1, Slot::First, 0),
        route(2, Slot::First, 1),
        route(3, Slot::Second, 0),
        route(4, Slot::Second, 1),
    ];
    let plan = compile(&score, 48_000, &routes).unwrap();
    assert_eq!(plan.holds().len(), routes.len());
    for (index, (binding, velocity, end)) in [
        (routes[0], 127, 24_000),
        (routes[1], 127, 24_000),
        (routes[2], 127, 24_000),
        (routes[3], 48, 12_000),
    ]
    .into_iter()
    .enumerate()
    {
        let hold = &plan.holds()[index];
        assert_eq!(
            (hold.route, hold.key, hold.velocity),
            (binding.route, 64, velocity)
        );
        assert_eq!((hold.first_frame.get(), hold.end_frame.get()), (0, end));
        assert_eq!(hold.contributors, [index]);
    }
    assert!(plan.diagnostics().is_empty());
}

#[test]
fn ghost_reduces_the_effective_dynamic_without_changing_the_gate() {
    for (dynamic, expected) in [(Dynamic::Ppp, 8), (Dynamic::Mf, 40), (Dynamic::Fff, 64)] {
        let staff = staff(
            1,
            [event(
                1,
                1,
                0,
                Quarter,
                fretted(1, 1, 0, Some(FrettedArticulation::Ghost)),
            )],
        )
        .with_dynamics([DynamicMark::staff(at(bar(1), 0), dynamic)])
        .unwrap();
        let score = project(bars(1), &[guitar(1, staff)], &[]);
        for (rate, release) in [(44_100, 22_050), (48_000, 24_000)] {
            let plan = compile(&score, rate, &[route(1, Slot::First, 0)]).unwrap();
            assert_eq!(plan.notes().len(), 1);
            let note = &plan.notes()[0];
            assert_eq!((note.key, note.velocity, note.dead), (64, expected, false));
            assert_eq!((note.first_frame.get(), note.end_frame.get()), (0, release));
        }
    }
}

#[test]
fn a_harmonic_has_the_derived_key_and_picking_retains_one_neutral_attack_per_visit() {
    let b4 = SpelledPitch::new(Step::B, Alteration::Natural, 4).unwrap();
    let harmonic = Note::new(
        id(1),
        NoteContent::Fretted(
            FrettedNote::new(
                b4,
                Fingering::new(StringNumber::new(1).unwrap(), Fret::new(7)),
            )
            .with_articulation(Some(FrettedArticulation::NaturalHarmonic)),
        ),
    );
    let score = project(
        bars(2).with_form([bar(1), bar(2), bar(1)]).unwrap(),
        &[guitar(
            1,
            staff(
                1,
                [
                    event(1, 1, 0, Quarter, harmonic),
                    event(
                        2,
                        1,
                        1,
                        Quarter,
                        fretted(2, 1, 0, Some(FrettedArticulation::TremoloSixteenth)),
                    ),
                ],
            ),
        )],
        &[],
    );
    let described = score.describe_notes().next().unwrap();
    assert_eq!(described.midi(), Some(71));
    let plan = compile(&score, 48_000, &[route(1, Slot::First, 0)]).unwrap();
    let attacks: Vec<_> = plan
        .notes()
        .iter()
        .map(|note| {
            let [segment] = note.segments.as_slice() else {
                panic!("one written contributor")
            };
            (
                segment.id.note,
                segment.id.occurrence.pass(),
                note.key,
                note.first_frame.get(),
                note.end_frame.get(),
            )
        })
        .collect();
    assert_eq!(
        attacks,
        [
            (id(1), 1, 83, 0, 24_000),
            (id(2), 1, 64, 24_000, 48_000),
            (id(1), 2, 83, 192_000, 216_000),
            (id(2), 2, 64, 216_000, 240_000),
        ]
    );
    assert_eq!(plan.holds().len(), attacks.len());
}
