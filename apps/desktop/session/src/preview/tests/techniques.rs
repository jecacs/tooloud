use super::*;
use librecompose_project_core::{FrettedArticulation, NoteContent};

fn mark(id: u128, technique: FrettedArticulation) -> Note {
    Note::new(
        NoteId::new(id).unwrap(),
        NoteContent::Fretted(guitar_tone(1, 0).with_articulation(Some(technique))),
    )
}

fn guitar(events: impl IntoIterator<Item = Event>) -> Part {
    part(
        1,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        &[voice(1, events)],
    )
}

fn stepped(tempo: &[(PerformancePosition, Rational)]) -> TempoMap {
    TempoMap::new(
        tempo
            .iter()
            .map(|&(at, tempo)| TempoChange::new(at, TempoMark::quarter(tempo).unwrap())),
    )
    .unwrap()
}

fn constant(frames_per_quarter: Rational) -> TempoMap {
    // At 44.1 kHz, quarter tempo in bpm is 2,646,000 / frames per quarter.
    let tempo = Rational::new(
        2_646_000 * frames_per_quarter.denominator() as i64,
        frames_per_quarter.numerator() as u64,
    )
    .unwrap();
    stepped(&[(q(0), tempo)])
}

fn practice(
    host: &mut Host,
    page: &Page,
    percent: u8,
    through_bar: Option<usize>,
    click: bool,
) -> Value {
    let mut request = json!({"call":"preview","session":page.score.session,"revision":page.score.revision,
        "rate":44_100,"practice":{"percent":percent,"startBar":1,"throughBar":through_bar}});
    if click {
        request["practice"]["click"] = json!("metronome");
    }
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

#[test]
fn a_tempo_cut_inside_a_picked_gate_changes_each_later_stroke_length() {
    let picked = mark(1, FrettedArticulation::TremoloSixteenth);
    for (cut, expected_at_48, expected_at_44) in [
        (
            Rational::new(1, 2).unwrap(),
            [0, 6000, 12000, 24000, 36000],
            [0, 5513, 11025, 22050, 33075],
        ),
        (
            Rational::new(3, 8).unwrap(),
            [0, 6000, 15000, 27000, 39000],
            [0, 5513, 13781, 24806, 35831],
        ),
    ] {
        let form = timeline(1).with_tempo(stepped(&[
            (q(0), q(120).quarters()),
            (PerformancePosition::new(cut), q(60).quarters()),
        ]));
        let score = project(
            form,
            &[guitar([event(
                1,
                1,
                0,
                NoteValue::Quarter,
                std::slice::from_ref(&picked),
            )])],
            &[],
        );
        for (rate, expected) in [(48_000, expected_at_48), (44_100, expected_at_44)] {
            let preview = compile(&score, rate).unwrap();
            assert_eq!(
                intervals(&preview),
                expected
                    .windows(2)
                    .map(|p| (64, p[0], p[1]))
                    .collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn two_frame_strokes_play_and_one_frame_strokes_are_refused_in_normal_and_practice() {
    let picked = mark(1, FrettedArticulation::TremoloEighth);
    for (frames, success) in [(4, true), (2, false)] {
        let form = timeline(1).with_tempo(constant(q(frames).quarters()));
        let score = project(
            form,
            &[guitar([event(
                1,
                1,
                0,
                NoteValue::Quarter,
                std::slice::from_ref(&picked),
            )])],
            &[],
        );
        let normal = compile(&score, 44_100);
        let (mut host, page) = open(score, 1);
        let looping = practice(&mut host, &page, 100, Some(1), false);
        if success {
            assert_eq!(intervals(&normal.unwrap()), [(64, 0, 2), (64, 2, 4)]);
            assert_eq!(looping["ok"]["practice"]["mode"], "integral");
        } else {
            assert_eq!(normal.unwrap_err().reason, "previewShortHold");
            assert_eq!(looping["error"]["reason"], "previewShortHold");
            assert_eq!(
                practice(&mut host, &page, 50, None, false)["ok"]["holds"]
                    .as_array()
                    .unwrap()
                    .len(),
                2
            );
        }
    }
}

#[test]
fn a_two_frame_final_stroke_must_survive_later_fractional_phases() {
    // A quarter lasts 19.2 frames. At 1/32, the first attack is at 0.6 frames.
    // The final stroke is [5.4,7), which rounds to [5,7). In pass four its
    // exact range is [235.8,237.4), which rounds to the one-frame [236,237).
    let form = timeline(1).with_tempo(constant(Rational::new(96, 5).unwrap()));
    let length = WrittenValue::with_tuplet(NoteValue::Eighth, 0, TupletRatio::TRIPLET).unwrap();
    let attack = Event::new(
        EventId::new(1).unwrap(),
        fraction_at(1, 1, 32),
        length,
        mark(1, FrettedArticulation::TremoloSixteenth),
    )
    .unwrap();
    let score = project(form, &[guitar([attack])], &[]);
    assert_eq!(
        intervals(&compile(&score, 44_100).unwrap()),
        [(64, 1, 5), (64, 5, 7)]
    );
    let (mut host, page) = open(score, 1);
    assert_eq!(
        practice(&mut host, &page, 100, None, false)["ok"]["practice"]["mode"],
        "integral"
    );
    let refused = practice(&mut host, &page, 100, Some(1), false);
    assert_eq!(refused["error"]["reason"], "previewShortHold", "{refused}");
    let slower = practice(&mut host, &page, 50, Some(1), false);
    assert_eq!(slower["ok"]["practice"]["mode"], "fractional", "{slower}");
    assert_eq!(
        slower["ok"]["practice"]["phase"]["holds"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn expansion_admits_16384_holds_and_refuses_the_very_next_hold() {
    let form = timeline(2)
        .with_form(std::iter::repeat_n(bar(1), 2_048).chain([bar(2)]))
        .unwrap()
        .with_tempo(stepped(&[(q(0), q(2_000).quarters())]));
    let picked = event(
        1,
        1,
        0,
        NoteValue::Quarter,
        &[mark(1, FrettedArticulation::TremoloThirtySecond)],
    );
    let at_limit = project(form.clone(), &[guitar([picked.clone()])], &[]);
    let preview = compile(&at_limit, 48_000).unwrap();
    assert_eq!(preview.holds.len(), 16_384);
    let last = &preview.holds[16_383];
    assert_eq!((last.start, last.end), (11_791_980, 11_792_160));
    let extra = event(2, 2, 0, NoteValue::Quarter, &[fretted(2, Step::E, 1, 0)]);
    let over_limit = project(form, &[guitar([picked, extra])], &[]);
    let refused = compile(&over_limit, 48_000).unwrap_err();
    assert_eq!(refused.reason, "previewLimit");
    assert!(refused.message.contains("16,384 note holds"));
}

#[test]
fn a_restroked_voice_counts_once_at_the_join_and_reserves_click_headroom() {
    let picked = guitar([event(
        1,
        1,
        0,
        NoteValue::Quarter,
        &[mark(1, FrettedArticulation::TremoloThirtySecond)],
    )]);
    let build = |others: usize| {
        let pitches: Vec<_> = [
            Step::C,
            Step::D,
            Step::E,
            Step::F,
            Step::G,
            Step::A,
            Step::B,
        ]
        .into_iter()
        .cycle()
        .take(others)
        .enumerate()
        .map(|(i, step)| {
            Note::pitched(
                NoteId::new(i as u128 + 100).unwrap(),
                SpelledPitch::new(step, Alteration::Natural, (i / 7) as i8).unwrap(),
            )
        })
        .collect();
        let dense = part(
            2,
            InstrumentAssignment::piano(),
            &[voice(1, [event(2, 1, 0, NoteValue::Whole, &pitches)])],
        );
        project(timeline(1), &[picked.clone(), dense], &[])
    };
    for count in [62, 63] {
        let (mut host, page) = open(build(count), 1);
        let scoped = practice(&mut host, &page, 100, Some(1), false);
        assert_eq!(scoped["ok"]["practice"]["peak"], count + 1);
        let click = practice(&mut host, &page, 100, Some(1), true);
        if count == 62 {
            assert_eq!(
                click["ok"]["practice"]["beats"],
                json!([[0, 22050, 44100, 66150]])
            );
        } else {
            assert_eq!(click["error"]["reason"], "previewClickVoices", "{click}");
        }
    }
    let refused = compile(&build(64), 48_000).unwrap_err();
    assert_eq!(refused.reason, "previewLimit");
    assert!(refused.message.contains("64 simultaneous voices"));
}

#[test]
fn a_final_stroke_collapsed_by_an_interior_tempo_change_is_refused() {
    // At 44.1 kHz, the first stroke lasts six frames. At the second
    // tempo the 1/12-quarter tail lasts a quarter frame, so it vanishes.
    let form = timeline(1).with_tempo(stepped(&[
        (q(0), q(110_250).quarters()),
        (
            PerformancePosition::new(Rational::new(1, 4).unwrap()),
            q(882_000).quarters(),
        ),
    ]));
    let triplet = WrittenValue::with_tuplet(NoteValue::Eighth, 0, TupletRatio::TRIPLET).unwrap();
    let picked = Event::new(
        EventId::new(1).unwrap(),
        at(1, 0),
        triplet,
        mark(1, FrettedArticulation::TremoloSixteenth),
    )
    .unwrap();
    let score = project(form, &[guitar([picked])], &[]);
    assert_eq!(
        compile(&score, 44_100).unwrap_err().reason,
        "previewShortHold"
    );
}
