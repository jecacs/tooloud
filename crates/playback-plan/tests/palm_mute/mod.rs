use super::*;
use NoteValue::{Eighth, Half, Quarter, Sixteenth};
use librecompose_playback_plan::{Hold, PerformedNote};
use librecompose_project_core::{
    Capo, Fingering, Fret, FrettedNote, NoteContent, StringNumber, TempoChange, TupletRatio,
};

fn fretted(string: u8, fret: u8, step: Step, octave: i8) -> FrettedNote {
    let pitch = SpelledPitch::new(step, Alteration::Natural, octave).unwrap();
    let fingering = Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret));
    FrettedNote::new(pitch, fingering)
}

fn high_e(n: u128, muted: bool) -> Note {
    Note::new(
        id(n),
        NoteContent::Fretted(fretted(1, 0, Step::E, 4).with_palm_mute(muted)),
    )
}

fn open_b(n: u128) -> Note {
    Note::new(id(n), NoteContent::Fretted(fretted(2, 0, Step::B, 3)))
}

fn stopped_e(n: u128, muted: bool) -> Note {
    Note::new(
        id(n),
        NoteContent::Fretted(fretted(2, 5, Step::E, 4).with_palm_mute(muted)),
    )
}

fn guitar(n: u128, staff: Staff) -> Part {
    part(
        n,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        &[staff],
    )
}

fn quarter_chord(timeline: Timeline, muted: bool) -> Project {
    let chord = Event::chord(
        EventId::new(1).unwrap(),
        at(bar(1), 0),
        value(Quarter),
        [high_e(1, muted), open_b(2)],
    )
    .unwrap();
    project(timeline, &[guitar(1, staff(1, [chord]))], &[])
}

fn played_note(plan: &ScorePlan, n: u128) -> &PerformedNote {
    let mut notes = plan
        .notes()
        .iter()
        .filter(|note| note.segments[0].id.note == id(n));
    let note = notes.next().unwrap();
    assert!(notes.next().is_none());
    note
}

fn frames(note: &PerformedNote) -> (i64, i64) {
    (note.first_frame.get(), note.end_frame.get())
}

fn hold_frames(hold: &Hold) -> (i64, i64) {
    (hold.first_frame.get(), hold.end_frame.get())
}

fn offset(numerator: i64, denominator: u64) -> MeasurePosition {
    MeasurePosition::new(
        bar(1),
        LocalOffset::new(q(numerator, denominator).quarters()).unwrap(),
    )
}

fn stepped_tempo(change: PerformancePosition) -> TempoMap {
    let tempo = |qpm| TempoMark::quarter(q(qpm, 1).quarters()).unwrap();
    TempoMap::new([
        TempoChange::new(q(0, 1), tempo(120)),
        TempoChange::new(change, tempo(60)),
    ])
    .unwrap()
}

#[test]
fn quarter_chord_gates_only_the_marked_tone_at_both_rates() {
    let routes = [route(1, Slot::First, 0)];
    let score = quarter_chord(bars(1), true);
    let description = score.describe_note(id(1)).unwrap();
    assert!(description.palm_mute());
    assert_eq!(description.position, at(bar(1), 0));
    assert_eq!(description.written_value, value(Quarter));
    assert_eq!(description.length.value(), q(1, 1).quarters());
    assert_eq!(description.end, at(bar(1), 1).offset());

    let sustain = [Sustain {
        at: q(1, 4),
        route: routes[0].route,
        on: true,
    }];
    for (rate, muted_end, plain_end) in [(48_000, 12_000, 24_000), (44_100, 11_025, 22_050)] {
        let plan = ScorePlan::compile(
            &score,
            SessionId::new(1).unwrap(),
            SampleRate::new(rate).unwrap(),
            &routes,
            &[],
            &sustain,
        )
        .unwrap();
        assert_eq!(frames(played_note(&plan, 2)), (0, plain_end));
        let muted = played_note(&plan, 1);
        assert_eq!(frames(muted), (0, muted_end));
        assert_eq!((muted.start, muted.end), (q(0, 1), q(1, 2)));
        assert_eq!(
            (muted.route, muted.key, muted.velocity),
            (routes[0].route, 64, 80)
        );
        assert_eq!(plan.sustain()[0].change, sustain[0]);
        assert_eq!(plan.holds().len(), 2);
        assert_eq!(hold_frames(&plan.holds()[0]), (0, muted_end));
        assert_eq!(hold_frames(&plan.holds()[1]), (0, plain_end));
        assert!(plan.diagnostics().is_empty());
    }
}

#[test]
fn unmarked_quarter_chord_keeps_full_length() {
    let routes = [route(1, Slot::First, 0)];
    let score = quarter_chord(bars(1), false);
    for (rate, end) in [(48_000, 24_000), (44_100, 22_050)] {
        let plan = compile(&score, rate, &routes).unwrap();
        assert_eq!(frames(played_note(&plan, 1)), (0, end));
        assert_eq!(frames(played_note(&plan, 2)), (0, end));
    }
}

#[test]
fn shortened_span_that_rounds_to_no_frames_is_rejected() {
    let routes = [route(1, Slot::First, 0)];
    let plain = compile(&quarter_chord(bars(1), false), 1, &routes).unwrap();
    assert_eq!(frames(played_note(&plain, 1)), (0, 1));
    assert!(matches!(
        compile(&quarter_chord(bars(1), true), 1, &routes),
        Err(Error::NoteRange(note)) if note.note == id(1)
    ));

    let score = project(
        bars(1),
        &[guitar(
            1,
            staff(1, [event(1, 1, 0, Sixteenth, high_e(1, true))]),
        )],
        &[],
    );
    assert!(
        matches!(compile(&score, 1, &routes), Err(Error::NoteRange(note)) if note.note == id(1))
    );
}

#[test]
fn release_maps_the_musical_midpoint_through_the_tempo_step() {
    let score = quarter_chord(bars(1).with_tempo(stepped_tempo(q(1, 4))), true);
    let plan = compile(&score, 48_000, &[route(1, Slot::First, 0)]).unwrap();
    let muted = played_note(&plan, 1);
    assert_eq!((muted.start, muted.end), (q(0, 1), q(1, 2)));
    assert_eq!(frames(muted), (0, 18_000));
    assert_eq!(frames(played_note(&plan, 2)), (0, 42_000));
}

#[test]
fn release_halves_the_effective_tuplet_length() {
    let chord = Event::chord(
        EventId::new(1).unwrap(),
        offset(1, 3),
        WrittenValue::with_tuplet(Eighth, 0, TupletRatio::TRIPLET).unwrap(),
        [high_e(1, true), open_b(2)],
    )
    .unwrap();
    let score = project(bars(1), &[guitar(1, staff(1, [chord]))], &[]);
    let plan = compile(&score, 48_000, &[route(1, Slot::First, 0)]).unwrap();
    let muted = played_note(&plan, 1);
    assert_eq!((muted.start, muted.end), (q(1, 3), q(1, 2)));
    assert_eq!(frames(muted), (8_000, 12_000));
    assert_eq!(frames(played_note(&plan, 2)), (8_000, 16_000));
}

#[test]
fn rounds_the_absolute_release_once() {
    let attack = Event::new(
        EventId::new(1).unwrap(),
        offset(1, 10),
        value(Quarter),
        high_e(1, true),
    )
    .unwrap();
    let score = project(bars(1), &[guitar(1, staff(1, [attack]))], &[]);
    let plan = compile(&score, 5, &[route(1, Slot::First, 0)]).unwrap();
    let muted = played_note(&plan, 1);
    assert_eq!((muted.start, muted.end), (q(1, 10), q(3, 5)));
    // At 5 Hz the exact start is 0.25 frames and the exact release is 1.5 frames.
    assert_eq!(frames(muted), (0, 2));
}

#[test]
fn repeated_bar_uses_each_occurrence_position_and_tempo() {
    let timeline = bars(2)
        .with_form([bar(1), bar(2), bar(1)])
        .unwrap()
        .with_tempo(stepped_tempo(q(8, 1)));
    let attack = event(1, 1, 2, Quarter, high_e(1, true));
    let score = project(timeline, &[guitar(1, staff(1, [attack]))], &[]);
    let plan = compile(&score, 48_000, &[route(1, Slot::First, 0)]).unwrap();
    let performed = plan
        .notes()
        .iter()
        .map(|note| {
            (
                note.segments[0].id.occurrence.pass(),
                note.start,
                note.end,
                frames(note),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        performed,
        [
            (1, q(2, 1), q(5, 2), (48_000, 60_000)),
            (2, q(10, 1), q(21, 2), (288_000, 312_000))
        ]
    );
}

#[test]
fn marked_tie_segments_keep_the_full_chain_with_one_attack() {
    let build = |first_muted, second_muted| {
        let first = event(1, 1, 0, Quarter, high_e(1, first_muted));
        let second = event(2, 1, 1, Quarter, stopped_e(2, second_muted));
        project(
            bars(1),
            &[guitar(1, staff(1, [first, second]))],
            &[Tie::new(id(1), id(2))],
        )
    };
    let routes = [route(1, Slot::First, 0)];
    let plain = compile(&build(false, false), 48_000, &routes).unwrap();
    assert_eq!(plain.notes().len(), 1);
    assert_eq!(plain.holds().len(), 1);
    assert_eq!(hold_frames(&plain.holds()[0]), (0, 48_000));
    assert_eq!(plain.notes()[0].segments.len(), 2);
    for (first, second) in [(true, false), (false, true), (true, true)] {
        assert_eq!(
            compile(&build(first, second), 48_000, &routes).unwrap(),
            plain
        );
    }
}

#[test]
fn rest_or_gap_keeps_the_let_ring_and_muted_tone_releases_independent() {
    let ringing = Note::new(
        id(1),
        NoteContent::Fretted(fretted(1, 0, Step::E, 4).with_let_ring(true)),
    );
    let muted = Note::new(
        id(2),
        NoteContent::Fretted(fretted(2, 0, Step::B, 3).with_palm_mute(true)),
    );
    let chord = Event::chord(
        EventId::new(1).unwrap(),
        at(bar(1), 0),
        value(Quarter),
        [ringing, muted],
    )
    .unwrap();
    let rest = Event::rest(EventId::new(2).unwrap(), at(bar(1), 1), value(Quarter)).unwrap();
    let later = event(3, 1, 2, Quarter, high_e(3, true));
    for events in [vec![chord.clone(), rest, later.clone()], vec![chord, later]] {
        let score = project(bars(1), &[guitar(1, staff(1, events))], &[]);
        let plan = compile(&score, 48_000, &[route(1, Slot::First, 0)]).unwrap();
        assert_eq!(frames(played_note(&plan, 1)), (0, 24_000));
        assert_eq!(frames(played_note(&plan, 2)), (0, 12_000));
        assert_eq!(frames(played_note(&plan, 3)), (48_000, 60_000));
    }
}

#[test]
fn palm_mute_reattack_stops_the_prior_ring_on_its_string() {
    let ringing = Note::new(
        id(1),
        NoteContent::Fretted(fretted(1, 0, Step::E, 4).with_let_ring(true)),
    );
    let events = [
        event(1, 1, 0, Quarter, ringing),
        event(2, 1, 1, Quarter, open_b(2)),
        event(3, 1, 2, Quarter, high_e(3, true)),
        event(4, 1, 3, Quarter, open_b(4)),
    ];
    let score = project(bars(1), &[guitar(1, staff(1, events))], &[]);
    let plan = compile(&score, 48_000, &[route(1, Slot::First, 0)]).unwrap();
    assert_eq!(frames(played_note(&plan, 1)), (0, 48_000));
    assert_eq!(frames(played_note(&plan, 3)), (48_000, 60_000));
    let holds = plan
        .holds()
        .iter()
        .filter(|hold| hold.key == 64)
        .map(hold_frames)
        .collect::<Vec<_>>();
    assert_eq!(holds, [(0, 48_000), (48_000, 60_000)]);
    assert!(plan.diagnostics().is_empty());
}

#[test]
fn same_route_unison_keeps_the_longer_hold_in_both_chord_orders() {
    let routes = [route(1, Slot::First, 0)];
    let muted = high_e(1, true);
    let plain = stopped_e(2, false);
    for (notes, first, second) in [
        ([muted.clone(), plain.clone()], 1, 2),
        ([plain, muted], 2, 1),
    ] {
        let chord = Event::chord(
            EventId::new(1).unwrap(),
            at(bar(1), 0),
            value(Quarter),
            notes,
        )
        .unwrap();
        let score = project(bars(1), &[guitar(1, staff(1, [chord]))], &[]);
        let plan = compile(&score, 48_000, &routes).unwrap();
        let muted = played_note(&plan, 1);
        let plain = played_note(&plan, 2);
        assert_eq!((muted.key, plain.key), (64, 64));
        assert_eq!(frames(muted), (0, 12_000));
        assert_eq!(frames(plain), (0, 24_000));
        let [hold] = plan.holds() else {
            panic!("expected one shared hold");
        };
        assert_eq!(hold_frames(hold), (0, 24_000));
        assert_eq!(hold.contributors, [0, 1]);
        assert_eq!(
            plan.diagnostics(),
            [Diagnostic::SuppressedAttack {
                attack: played_note(&plan, second).segments[0].id,
                held_by: played_note(&plan, first).segments[0].id,
            }]
        );
    }
}

#[test]
fn equal_keys_on_distinct_routes_keep_independent_releases() {
    let score = project(
        bars(1),
        &[
            guitar(1, staff(1, [event(1, 1, 0, Quarter, high_e(1, true))])),
            guitar(2, staff(2, [event(2, 1, 0, Quarter, stopped_e(2, false))])),
        ],
        &[],
    );
    let routes = [route(1, Slot::First, 0), route(2, Slot::First, 1)];
    let plan = compile(&score, 48_000, &routes).unwrap();
    let [muted, plain] = plan.holds() else {
        panic!("expected separate holds");
    };
    assert_eq!((muted.key, plain.key), (64, 64));
    assert_eq!(
        (muted.route, plain.route),
        (routes[0].route, routes[1].route)
    );
    assert_eq!(hold_frames(muted), (0, 12_000));
    assert_eq!(hold_frames(plain), (0, 24_000));
    assert_eq!(muted.contributors, [0]);
    assert_eq!(plain.contributors, [1]);
    assert!(plan.diagnostics().is_empty());
}

#[test]
fn another_voice_inside_the_limited_hold_merges_but_at_the_end_reattacks() {
    let routes = [route(1, Slot::First, 0)];
    let build = |at| {
        let muted = event(1, 1, 0, Quarter, high_e(1, true));
        let plain = Event::new(
            EventId::new(2).unwrap(),
            at,
            value(Quarter),
            stopped_e(2, false),
        )
        .unwrap();
        let staff = Staff::new(
            StaffId::new(1).unwrap(),
            [
                Voice::new(VoiceNumber::new(1).unwrap(), [muted]).unwrap(),
                Voice::new(VoiceNumber::new(2).unwrap(), [plain]).unwrap(),
            ],
        )
        .unwrap();
        project(bars(1), &[guitar(1, staff)], &[])
    };
    let inside = compile(&build(offset(1, 4)), 48_000, &routes).unwrap();
    let [held] = inside.holds() else {
        panic!("expected one overlapping hold");
    };
    assert_eq!(frames(played_note(&inside, 1)), (0, 12_000));
    assert_eq!(frames(played_note(&inside, 2)), (6_000, 30_000));
    assert_eq!(hold_frames(held), (0, 30_000));
    assert_eq!(held.contributors, [0, 1]);
    assert_eq!(
        inside.diagnostics(),
        [Diagnostic::SuppressedAttack {
            attack: played_note(&inside, 2).segments[0].id,
            held_by: played_note(&inside, 1).segments[0].id,
        }]
    );

    let boundary = compile(&build(offset(1, 2)), 48_000, &routes).unwrap();
    let [first, second] = boundary.holds() else {
        panic!("expected two attacks at the exact boundary");
    };
    assert_eq!(hold_frames(first), (0, 12_000));
    assert_eq!(hold_frames(second), (12_000, 36_000));
    assert_eq!(first.contributors, [0]);
    assert_eq!(second.contributors, [1]);
    assert!(boundary.diagnostics().is_empty());
}

#[test]
fn a_muted_reattack_cannot_shorten_a_longer_hold_on_its_route() {
    let score = project(
        bars(1),
        &[
            guitar(1, staff(1, [event(1, 1, 0, Half, high_e(1, false))])),
            guitar(2, staff(2, [event(2, 1, 1, Quarter, stopped_e(2, true))])),
        ],
        &[],
    );
    let routes = [route(1, Slot::First, 0), route(2, Slot::First, 0)];
    let plan = compile(&score, 48_000, &routes).unwrap();
    let [hold] = plan.holds() else {
        panic!("expected one overlapping hold");
    };
    assert_eq!(frames(played_note(&plan, 2)), (24_000, 36_000));
    assert_eq!(hold_frames(hold), (0, 48_000));
    assert_eq!(hold.contributors, [0, 1]);
    assert_eq!(
        plan.diagnostics(),
        [Diagnostic::SuppressedAttack {
            attack: played_note(&plan, 2).segments[0].id,
            held_by: played_note(&plan, 1).segments[0].id,
        }]
    );
}
