use super::*;

fn scoped(
    host: &mut Host,
    page: &Page,
    rate: u32,
    percent: u8,
    start: usize,
    through: Option<usize>,
) -> Value {
    serde_json::from_str(&host.answer(&json!({
        "call":"preview","session":page.score.session,"revision":page.score.revision,"rate":rate,
        "practice":{"percent":percent,"startBar":start,"throughBar":through}
    }).to_string())).unwrap()
}

fn short_timeline(lengths: &[i64], frames_per_quarter: &[(i64, u64)]) -> Timeline {
    let changes = frames_per_quarter
        .iter()
        .enumerate()
        .filter(|&(index, frames)| index == 0 || frames != &frames_per_quarter[index - 1])
        .map(|(index, &(numerator, denominator))| {
            let tempo = Rational::new(2_646_000 * denominator as i64, numerator as u64).unwrap();
            TempoChange::new(q(index as i64), TempoMark::quarter(tempo).unwrap())
        });
    Timeline::new(lengths.iter().enumerate().map(|(i, &length)| {
        Measure::new(
            bar(i as u128 + 1),
            OrdinaryLength::new(q(length).quarters()).unwrap(),
        )
    }))
    .unwrap()
    .with_tempo(TempoMap::new(changes).unwrap())
}

fn short_score(timeline: Timeline, voices: &[Voice], ties: &[Tie]) -> Project {
    project(
        timeline,
        &[part(1, InstrumentAssignment::piano(), voices)],
        ties,
    )
}

#[test]
fn silent_first_rounded_clip_cannot_enter_compatibility() {
    // At 44.1 kHz the loop is [4/5,21/5), the tied hold is [0,6/5).
    // First-pass rounding leaves [1,4) and [0,1), hence the old clip is silent.
    let timeline = short_timeline(&[1, 2], &[(4, 5), (2, 5), (3, 1)]);
    let tied = voice(
        1,
        [
            event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)]),
            event(2, 2, 0, NoteValue::Quarter, &[pitched(2, Step::E)]),
        ],
    );
    let tie = Tie::new(NoteId::new(1).unwrap(), NoteId::new(2).unwrap());
    let (mut host, page) = open(short_score(timeline, &[tied], &[tie]), 2);
    let ordinary: Value = serde_json::from_str(&wire_preview(&mut host, &page, 44_100)).unwrap();
    assert_eq!(
        ordinary["ok"]["bars"][1],
        json!({"number":2,"start":1,"end":4})
    );
    assert_eq!(ordinary["ok"]["holds"][0]["end"], 1);
    let refused = scoped(&mut host, &page, 44_100, 100, 2, Some(2));
    assert_eq!(refused["error"]["reason"], "previewSilentLoop");
    assert!(refused.get("ok").is_none());
}

#[test]
fn a_playable_two_frame_hold_can_shrink_after_the_first_pass() {
    let (mut host, page) = open(
        short_score(
            short_timeline(&[4], &[(3, 10), (13, 10), (1, 1), (1, 2)]),
            &[voice(
                1,
                [event(1, 1, 1, NoteValue::Quarter, &[pitched(1, Step::E)])],
            )],
            &[],
        ),
        1,
    );
    let normal = scoped(&mut host, &page, 44_100, 100, 1, Some(1));
    assert_eq!(
        normal["ok"]["practice"],
        json!({
            "percent":100,"startBar":1,"throughBar":1,"first":0,"last":0,"peak":1,"mode":"compatibility"
        })
    );
    assert_eq!(normal["ok"]["holds"][0]["start"], 0);
    assert_eq!(normal["ok"]["holds"][0]["end"], 2);
    assert_eq!(normal["ok"]["bars"][0]["end"], 3);
    let changed = scoped(&mut host, &page, 44_100, 70, 1, Some(1));
    assert_eq!(changed["error"]["reason"], "previewShortHold");
    let one_shot = scoped(&mut host, &page, 44_100, 70, 1, None);
    assert_eq!(one_shot["ok"]["practice"]["mode"], "integral");
    assert_eq!(one_shot["ok"]["holds"][0]["end"], 2);
}

#[test]
fn a_transition_wholly_outside_the_loop_refuses_compatibility() {
    // The two-frame attack in bar 1 can shrink on a later pass. The written
    // connection starts strictly after the selected bar's end.
    let timeline = short_timeline(&[4, 3], &[(3, 10), (13, 10), (1, 1), (1, 2), (4, 1)]);
    let source = fretted(2, Step::E, 1, 0);
    let target = fretted(3, Step::G, 1, 3);
    let transition = FrettedTransition::new(source.id(), target.id(), TransitionKind::LegatoSlide);
    let guitar = part(
        1,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        &[voice(
            1,
            [
                event(1, 1, 1, NoteValue::Quarter, &[fretted(1, Step::E, 1, 0)]),
                event(2, 2, 1, NoteValue::Quarter, &[source]),
                event(3, 2, 2, NoteValue::Quarter, &[target]),
            ],
        )],
    );
    let score = Score::new([guitar]).unwrap();
    let marked = score.clone().with_transitions([transition]).unwrap();
    let id = ProjectId::new(1).unwrap();
    let (mut host, page) = open(Project::new(id, timeline.clone(), Some(score)).unwrap(), 2);
    let plain = scoped(&mut host, &page, 44_100, 100, 1, Some(1));
    assert_eq!(plain["ok"]["practice"]["mode"], "compatibility");
    assert!(plain["ok"]["practice"].get("phase").is_none());
    assert_eq!(plain["ok"]["bars"][0]["end"], 3);
    assert_eq!(plain["ok"]["holds"][1]["start"], 7);

    let (mut host, page) = open(Project::new(id, timeline, Some(marked)).unwrap(), 2);
    let refused = scoped(&mut host, &page, 44_100, 100, 1, Some(1));
    assert_eq!(refused["error"]["reason"], "previewShortHold", "{refused}");
    assert!(refused.get("ok").is_none());
}

#[test]
fn a_partial_bar_transition_keeps_its_real_phase_tokens_at_both_range_edges() {
    let from = fretted(1, Step::E, 1, 0);
    let to = fretted(2, Step::G, 1, 3);
    let edge = FrettedTransition::new(from.id(), to.id(), TransitionKind::LegatoSlide);
    let guitar = part(
        1,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        &[voice(
            1,
            [
                event(1, 1, 0, NoteValue::Quarter, &[from]),
                event(2, 2, 0, NoteValue::Quarter, &[to]),
            ],
        )],
    );
    let score = Score::new([guitar])
        .unwrap()
        .with_transitions([edge])
        .unwrap();
    let (mut host, page) = open(
        Project::new(
            ProjectId::new(1).unwrap(),
            short_timeline(&[1, 2], &[(111, 10)]),
            Some(score),
        )
        .unwrap(),
        2,
    );

    // At 44.1 kHz, the written join at 11.1 frames is also the boundary of
    // the partial first bar. Point tokens include the half-frame rounding bias.
    for (start, end, denominator, bars, holds) in [
        (1, 1, 10, json!([5, 6]), json!([[5, 6], [6, 7]])),
        (1, 2, 10, json!([5, 6, 8]), json!([[5, 6], [6, 7]])),
        (2, 2, 5, json!([3, 4]), json!([[2, 3], [3, 3]])),
    ] {
        let plan = scoped(&mut host, &page, 44_100, 100, start, Some(end));
        let plan = &plan["ok"];
        assert_eq!(
            plan["holds"][0]["transition"],
            json!({"kind":"legatoSlide","to":1})
        );
        let phase = &plan["practice"]["phase"];
        assert_eq!(phase["holds"], holds);
        assert_eq!(phase["bars"], bars);
        assert_eq!(phase["denominator"], denominator);
    }
}

#[test]
fn an_initial_one_frame_clip_and_a_full_plan_collapse_are_refused() {
    let (mut host, page) = open(
        short_score(
            short_timeline(&[4], &[(2, 5), (1, 5), (3, 1), (1, 1)]),
            &[voice(
                1,
                [event(1, 1, 1, NoteValue::Quarter, &[pitched(1, Step::E)])],
            )],
            &[],
        ),
        1,
    );
    for through in [None, Some(1)] {
        assert_eq!(
            scoped(&mut host, &page, 44_100, 100, 1, through)["error"]["reason"],
            "previewShortHold"
        );
        // Changing speed from 100% to 70% maps 0.4 and 0.6 to frame 1.
        assert_eq!(
            scoped(&mut host, &page, 44_100, 70, 1, through)["error"]["reason"],
            "previewTiming"
        );
    }
}

#[test]
fn exact_loop_peak_detects_the_sixty_fifth_voice_and_normalizes_sixty_four() {
    let timeline = short_timeline(&[6], &[(1, 1), (1, 1), (6, 5), (1, 5), (3, 1), (1, 5)]);
    let sound = |id, octave, pitch| {
        Note::pitched(
            NoteId::new(id).unwrap(),
            SpelledPitch::new(pitch, Alteration::Natural, octave).unwrap(),
        )
    };
    let chord = [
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
    .take(64)
    .enumerate()
    .map(|(i, pitch)| sound(i as u128 + 1, i as i8 / 7, pitch))
    .collect::<Vec<_>>();
    let late = voice(
        2,
        [event(2, 1, 3, NoteValue::Half, &[sound(65, 4, Step::E)])],
    );
    for count in [63, 64] {
        let early = voice(1, [event(1, 1, 0, NoteValue::Whole, &chord[..count])]);
        let score = project(
            timeline.clone(),
            &[
                part(1, InstrumentAssignment::piano(), &[early]),
                part(
                    2,
                    InstrumentAssignment::piano(),
                    std::slice::from_ref(&late),
                ),
            ],
            &[],
        );
        let (mut host, page) = open(score, 1);
        let normal = scoped(&mut host, &page, 44_100, 100, 1, Some(1));
        assert_eq!(normal["ok"]["holds"][0]["end"], 3);
        assert_eq!(normal["ok"]["holds"][count]["start"], 3);
        if count == 64 {
            assert_eq!(normal["ok"]["practice"]["mode"], "compatibility");
            assert_eq!(normal["ok"]["practice"]["peak"], 64);
            assert!(normal["ok"]["practice"].get("phase").is_none());
            let changed = scoped(&mut host, &page, 44_100, 70, 1, Some(1));
            assert_eq!(changed["error"]["reason"], "previewLimit");
        } else {
            assert_eq!(normal["ok"]["practice"]["mode"], "fractional");
            assert_eq!(normal["ok"]["practice"]["peak"], 64);
        }
    }
}

#[test]
fn an_expressive_loop_rejects_a_sixty_fifth_exact_voice_at_original_speed() {
    use librecompose_project_core::FrettedVibrato;

    let timeline = short_timeline(&[6], &[(1, 1), (1, 1), (6, 5), (1, 5), (3, 1), (1, 5)]);
    for count in [63, 64] {
        let mut parts = unison_parts(count, Some(FrettedVibrato::Slight));
        parts.push(part(
            14,
            InstrumentAssignment::piano(),
            &[voice(
                1,
                [event(14, 1, 3, NoteValue::Half, &[pitched(65, Step::E)])],
            )],
        ));
        let score = project(timeline.clone(), &parts, &[]);
        let rendered = compile(&score, 44_100).unwrap();
        assert_eq!(rendered.holds[0].end, 3);
        assert_eq!(rendered.holds[count].start, 3);
        assert_eq!(peak(rendered.holds.iter()).unwrap(), count);
        let (mut host, page) = open(score, 1);
        let looping = scoped(&mut host, &page, 44_100, 100, 1, Some(1));
        if count == 64 {
            assert_eq!(looping["error"]["reason"], "previewLimit");
            assert!(looping.get("ok").is_none());
        } else {
            assert_eq!(looping["ok"]["practice"]["mode"], "fractional");
            assert_eq!(looping["ok"]["practice"]["peak"], 64);
            assert_eq!(
                looping["ok"]["practice"]["phase"]["holds"][count],
                json!([3, 4])
            );
        }
    }
}

#[test]
fn a_later_short_hold_preserves_compatibility_only_for_the_plain_control() {
    use librecompose_project_core::{FrettedVibrato, NoteContent};

    for mark in [None, Some(FrettedVibrato::Slight)] {
        let note = Note::new(
            NoteId::new(1).unwrap(),
            NoteContent::Fretted(guitar_tone(1, 0).with_vibrato(mark)),
        );
        let score = project(
            short_timeline(&[4], &[(3, 10), (13, 10), (1, 1), (1, 2)]),
            &[part(
                1,
                InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
                &[voice(1, [event(1, 1, 1, NoteValue::Quarter, &[note])])],
            )],
            &[],
        );
        let (mut host, page) = open(score, 1);
        let result = scoped(&mut host, &page, 44_100, 100, 1, Some(1));
        if mark.is_some() {
            assert_eq!(result["error"]["reason"], "previewShortHold");
            assert!(result.get("ok").is_none());
        } else {
            assert_eq!(result["ok"]["practice"]["mode"], "compatibility");
            assert_eq!(result["ok"]["holds"][0]["end"], 2);
            assert!(result["ok"]["practice"].get("phase").is_none());
        }
    }
}

#[test]
fn a_hold_just_outside_a_rounded_boundary_keeps_the_unequal_phase() {
    let (mut host, page) = open(
        short_score(
            short_timeline(&[2, 3], &[(11, 5), (1, 1), (1, 5), (2, 1), (1, 1)]),
            &[voice(
                1,
                [
                    event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)]),
                    event(2, 2, 1, NoteValue::Quarter, &[pitched(2, Step::G)]),
                ],
            )],
            &[],
        ),
        2,
    );
    let raw = scoped(&mut host, &page, 44_100, 100, 1, Some(1));
    let plan = &raw["ok"];
    // Loop end 16/5 and outside start 17/5 both round to frame 3.
    assert_eq!(plan["bars"][0]["end"], 3);
    assert_eq!(plan["holds"][1]["start"], 3);
    assert_eq!(plan["practice"]["mode"], "fractional");
    let phase = &plan["practice"]["phase"];
    assert_eq!(phase["denominator"], 5);
    assert_eq!(phase["bars"], json!([2, 3]));
    assert_eq!(phase["holds"], json!([[2, 3], [4, 4]]));
}

#[test]
fn equal_first_pass_attacks_remain_in_exact_order_on_the_next_pass() {
    let (mut host, page) = open(
        short_score(
            short_timeline(&[3], &[(2, 5), (11, 5), (3, 5)]),
            &[
                voice(1, [event(1, 1, 0, NoteValue::Half, &[pitched(1, Step::G)])]),
                voice(
                    2,
                    [event(2, 1, 1, NoteValue::Quarter, &[pitched(2, Step::E)])],
                ),
            ],
            &[],
        ),
        1,
    );
    let plan = scoped(&mut host, &page, 44_100, 100, 1, Some(1))["ok"].clone();
    assert_eq!(plan["holds"][0]["key"], 67);
    assert_eq!(plan["holds"][1]["key"], 64);
    assert_eq!(plan["holds"][0]["start"], 0);
    assert_eq!(plan["holds"][1]["start"], 0);
    assert_eq!(plan["practice"]["phase"]["holds"], json!([[2, 0], [4, 0]]));
    // With next-pass residue 1 the start tokens 2 and 4 carry to 0 and 1.
}

#[test]
fn a_collision_in_a_later_cursor_phase_keeps_context_and_sound() {
    let rest = Event::rest(
        EventId::new(2).unwrap(),
        fraction_at(1, 5, 2),
        value(NoteValue::Eighth),
    )
    .unwrap();
    let (mut host, page) = open(
        short_score(
            short_timeline(&[4], &[(8, 5); 4]),
            &[
                voice(1, [event(1, 1, 0, NoteValue::Half, &[pitched(1, Step::E)])]),
                voice(2, [rest]),
            ],
            &[],
        ),
        1,
    );
    let ordinary: Value = serde_json::from_str(&wire_preview(&mut host, &page, 44_100)).unwrap();
    assert!(ordinary["ok"].get("cursor").is_some(), "{ordinary}");
    let result = scoped(&mut host, &page, 44_100, 100, 1, Some(1));
    let plan = &result["ok"];
    assert_eq!(plan["practice"]["mode"], "fractional", "{result}");
    assert!(plan.get("cursor").is_none());
    assert!(plan["practice"]["phase"].get("cursor").is_none());
    assert_eq!(plan["context"][0]["cuts"], json!([[0, "1653750"]]));
    assert_eq!(plan["practice"]["phase"]["context"], json!([[2]]));
}

#[test]
fn scoped_first_occurrence_follows_the_performed_form_and_preserves_a_silent_tail() {
    let timeline = timeline(5)
        .with_form([bar(2), bar(4), bar(2), bar(3), bar(5)])
        .unwrap();
    let (mut host, page) = open(
        short_score(
            timeline,
            &[voice(
                1,
                [event(1, 2, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
            )],
            &[],
        ),
        5,
    );
    let nonconsecutive = scoped(&mut host, &page, 44_100, 50, 2, Some(3));
    assert_eq!(nonconsecutive["error"]["reason"], "previewLoop");
    let first = scoped(&mut host, &page, 44_100, 50, 2, Some(2));
    assert_eq!(first["ok"]["practice"]["first"], 0);
    assert_eq!(first["ok"]["practice"]["last"], 0);
    assert_eq!(first["ok"]["holds"][1]["start"], 352_800);
    let tail = scoped(&mut host, &page, 44_100, 50, 5, None);
    assert_eq!(
        tail["ok"]["practice"],
        json!({
            "percent":50,"startBar":5,"throughBar":null,"first":4,"last":4,"mode":"integral","peak":1
        })
    );
    assert_eq!(tail["ok"]["endFrame"], 882_000);
    assert_eq!(tail["ok"]["bars"][4]["start"], 705_600);
    assert_eq!(tail["ok"]["bars"][4]["end"], 882_000);
    let silent = scoped(&mut host, &page, 44_100, 50, 5, Some(5));
    assert_eq!(silent["error"]["reason"], "previewSilentLoop");
    let missing = scoped(&mut host, &page, 44_100, 50, 1, None);
    assert_eq!(missing["error"]["reason"], "previewBar");
}

#[test]
fn scaled_full_duration_is_bounded_even_for_a_short_selected_loop() {
    let (mut host, page) = open(
        short_score(
            timeline(100),
            &[voice(
                1,
                [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
            )],
            &[],
        ),
        2,
    );
    let allowed = scoped(&mut host, &page, 192_000, 50, 1, Some(1));
    assert_eq!(allowed["ok"]["endFrame"], 76_800_000);
    let refused = scoped(&mut host, &page, 192_000, 25, 1, Some(1));
    assert_eq!(refused["error"]["reason"], "previewLimit");

    let clicked: Value = serde_json::from_str(&host.answer(&json!({
        "call":"preview","session":page.score.session,"revision":page.score.revision,"rate":192_000,
        "practice":{"percent":25,"startBar":1,"throughBar":1,"click":"both"}
    }).to_string())).unwrap();
    assert_eq!(clicked, refused);
}

#[test]
fn duration_limit_precedes_frame_narrowing() {
    let open_tempo = |quarters_per_minute| {
        let map = TempoMap::constant(TempoMark::quarter(quarters_per_minute).unwrap());
        let attacks = voice(
            1,
            [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
        );
        open(short_score(timeline(1).with_tempo(map), &[attacks], &[]), 1)
    };

    let (mut host, page) = open_tempo(q(1).quarters());
    let ordinary: Value = serde_json::from_str(&wire_preview(&mut host, &page, 192_000)).unwrap();
    let half = scoped(&mut host, &page, 192_000, 50, 1, Some(1));
    assert_eq!(ordinary["ok"]["endFrame"], 46_080_000);
    assert_eq!(half["ok"]["endFrame"], 92_160_000);

    let (mut host, page) = open_tempo(Rational::new(4, 5).unwrap());
    let ordinary: Value = serde_json::from_str(&wire_preview(&mut host, &page, 192_000)).unwrap();
    let half = scoped(&mut host, &page, 192_000, 50, 1, Some(1));
    let quarter = scoped(&mut host, &page, 192_000, 25, 1, Some(1));
    assert_eq!(ordinary["ok"]["endFrame"], 57_600_000);
    assert_eq!(half["ok"]["endFrame"], 115_200_000);

    let refusal = json!({
        "error":{"reason":"previewLimit","message":"MIDI preview is limited to 10 minutes."}
    });
    assert_eq!(quarter, refusal);

    // This single four-quarter bar rounds to 4,608,000,000 frames at
    // normal speed and twice that at 50%, beyond a u32 in either case.
    let (mut host, page) = open_tempo(Rational::new(1, 100).unwrap());
    let ordinary: Value = serde_json::from_str(&wire_preview(&mut host, &page, 192_000)).unwrap();
    let half = scoped(&mut host, &page, 192_000, 50, 1, Some(1));
    assert_eq!([&ordinary, &half], [&refusal, &refusal]);
}

fn wide_primes() -> Vec<i64> {
    (2..1 << 21)
        .rev()
        .step_by(2)
        .filter(|&n: &i64| (3..=n.isqrt()).step_by(2).all(|d| n % d != 0))
        .take(388)
        .collect()
}

fn wide_tempo(primes: &[i64], plateau: i64) -> TempoMap {
    let witness = |index: usize| {
        let (prime, offset) = match index {
            0..194 => (primes[index], 8),
            194..388 => (primes[index - 194], -8),
            _ => (primes[index - 194], 8),
        };
        TempoMark::quarter(Rational::new(480 * prime, (prime + offset) as u64).unwrap()).unwrap()
    };
    let prefix = (0..194).map(|i| TempoChange::new(q(i as i64), witness(i)));
    let constant = (plateau > 0)
        .then(|| TempoChange::new(q(194), TempoMark::quarter(q(480).quarters()).unwrap()));
    let suffix = (194..582).map(|i| TempoChange::new(q(i as i64 + plateau), witness(i)));
    TempoMap::new(prefix.chain(constant).chain(suffix)).unwrap()
}

fn long_bars(lengths: &[i64]) -> Timeline {
    Timeline::new(lengths.iter().enumerate().map(|(i, &length)| {
        Measure::new(
            bar(i as u128 + 1),
            OrdinaryLength::new(q(length).quarters()).unwrap(),
        )
    }))
    .unwrap()
}

#[test]
fn recurring_projection_covers_a_period_wider_than_eight_thousand_bits() {
    let primes = wide_primes();
    let tempo = wide_tempo(&primes, 0);
    for position in [q(194), q(582)] {
        assert!(tempo.elapsed(position).unwrap().exact_seconds().is_none());
    }
    let timeline = long_bars(&[194, 194, 194]).with_tempo(tempo);
    let notes = voice(
        1,
        [event(1, 2, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
    );
    let (mut host, page) = open(short_score(timeline, &[notes], &[]), 3);
    let response = scoped(&mut host, &page, 44_100, 100, 2, Some(3));
    let plan = &response["ok"];
    assert_eq!(plan["practice"]["mode"], "fractional", "{response}");
    assert_eq!(plan["holds"][0]["start"], 1_069_429);
    assert_eq!(plan["holds"][0]["end"], 1_074_942);
    assert_eq!(plan["endFrame"], 3_208_279);
    let phase = &plan["practice"]["phase"];
    let integer = |key| phase[key].as_u64().unwrap();
    let start = phase["bars"][0].as_u64().unwrap();
    let end = phase["bars"][2].as_u64().unwrap();
    assert!(integer("denominator") > (1 << 52) - 1);
    assert_eq!(end, (start + integer("increment")) % integer("denominator"));
    assert_eq!(
        3_208_279 - 1_069_429,
        integer("whole") + (start + integer("increment")) / integer("denominator"),
    );
}

#[test]
fn a_bar_that_disappears_in_a_later_phase_is_only_compatible_at_original_speed() {
    let (mut host, page) = open(
        short_score(
            short_timeline(&[1, 1], &[(31, 10), (1, 2)]),
            &[voice(
                1,
                [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
            )],
            &[],
        ),
        2,
    );
    let normal = scoped(&mut host, &page, 44_100, 100, 1, Some(2));
    assert_eq!(
        normal["ok"]["bars"][1],
        json!({"number":2,"start":3,"end":4})
    );
    assert_eq!(normal["ok"]["practice"]["mode"], "compatibility");
    assert_eq!(normal["ok"]["practice"]["peak"], 1);
    let changed = scoped(&mut host, &page, 44_100, 70, 1, Some(2));
    assert_eq!(changed["error"]["reason"], "previewLoopTiming");
}

#[test]
fn oversized_full_hold_list_is_refused_before_building_the_wire_maps() {
    let timeline = timeline(1)
        .with_form(std::iter::repeat_n(bar(1), 4_096))
        .unwrap()
        .with_tempo(TempoMap::constant(
            TempoMark::quarter(q(9_600).quarters()).unwrap(),
        ));
    let chord = [Step::C, Step::D, Step::E, Step::F, Step::G]
        .into_iter()
        .enumerate()
        .map(|(index, step)| pitched((index + 1) as u128, step))
        .collect::<Vec<_>>();
    let (mut host, page) = open(
        short_score(
            timeline,
            &[voice(1, [event(1, 1, 0, NoteValue::Quarter, &chord)])],
            &[],
        ),
        1,
    );
    let reply = scoped(&mut host, &page, 48_000, 100, 1, Some(1));
    assert_eq!(reply["error"]["reason"], "previewLimit");
    assert!(
        reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("16,384 note holds")
    );
    assert!(reply.get("ok").is_none());
}

fn scoped_click(
    host: &mut Host,
    page: &Page,
    rate: u32,
    start: usize,
    through: Option<usize>,
    click: &str,
) -> Value {
    serde_json::from_str(
        &host.answer(
            &json!({
                "call":"preview","session":page.score.session,"revision":page.score.revision,
                "rate":rate,"practice":{"percent":100,"startBar":start,"throughBar":through,"click":click}
            })
            .to_string(),
        ),
    )
    .unwrap()
}

fn click_meter_refusal(bar: usize) -> Value {
    json!({"error":{
        "reason":"previewClickMeter",
        "message":format!("Bar {bar} needs an explicit, full 2/4, 3/4, 4/4, 6/8, 9/8 or 12/8 measure for practice clicks. Choose another start or range.")
    }})
}

#[test]
fn click_needs_an_explicit_full_bar_in_a_supported_meter() {
    use librecompose_project_core::MeasureKind;

    let meter = TimeSignature::COMMON_TIME;
    let two_four = TimeSignature::new(2, 4).unwrap();
    let three_four = TimeSignature::new(3, 4).unwrap();
    let six_eight = TimeSignature::new(6, 8).unwrap();
    let nine_eight = TimeSignature::new(9, 8).unwrap();
    let twelve_eight = TimeSignature::new(12, 8).unwrap();
    let length = |n| OrdinaryLength::new(q(n).quarters()).unwrap();
    let notes = voice(
        1,
        [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
    );
    let metered = |numerator, denominator| {
        let meter = TimeSignature::new(numerator, denominator).unwrap();
        Measure::with_time_signature(bar(1), meter)
    };
    for measure in [
        Measure::new(bar(1), length(4)),
        Measure::new(bar(1), length(3)),
        Measure::new(bar(1), length(2)),
        Measure::pickup(bar(1), length(1), meter).unwrap(),
        Measure::pickup(bar(1), length(3), meter).unwrap(),
        Measure::pickup(bar(1), length(2), three_four).unwrap(),
        Measure::pickup(bar(1), length(1), two_four).unwrap(),
        Measure::pickup(bar(1), length(2), six_eight).unwrap(),
        Measure::pickup(bar(1), length(4), nine_eight).unwrap(),
        Measure::pickup(bar(1), length(5), twelve_eight).unwrap(),
        Measure::with_meter(bar(1), length(3), meter, MeasureKind::Regular).unwrap(),
        Measure::with_meter(bar(1), length(2), three_four, MeasureKind::Regular).unwrap(),
        Measure::with_meter(bar(1), length(4), three_four, MeasureKind::Regular).unwrap(),
        Measure::with_meter(bar(1), length(1), two_four, MeasureKind::Regular).unwrap(),
        Measure::with_meter(bar(1), length(2), six_eight, MeasureKind::Regular).unwrap(),
        Measure::with_meter(bar(1), length(4), nine_eight, MeasureKind::Regular).unwrap(),
        Measure::with_meter(bar(1), length(5), twelve_eight, MeasureKind::Regular).unwrap(),
        // As long as a full 4/4 bar.
        metered(2, 2),
        metered(8, 8),
        // As long as a full 3/4 bar.
        metered(12, 16),
        // As long as a full 2/4 bar.
        metered(1, 2),
        metered(4, 8),
        // Outside the supported durations.
        metered(3, 2),
        metered(3, 8),
        metered(5, 4),
        metered(5, 8),
    ] {
        let timeline = Timeline::new([measure]).unwrap();
        let (mut host, page) = open(short_score(timeline, std::slice::from_ref(&notes), &[]), 1);
        for rate in [44_100, 48_000] {
            assert!(scoped(&mut host, &page, rate, 100, 1, None)["ok"].is_object());
            for click in ["countIn", "metronome", "both"] {
                let refused = scoped_click(&mut host, &page, rate, 1, None, click);
                assert_eq!(refused, click_meter_refusal(1), "{measure:?}");
            }
        }
    }
}

#[test]
fn count_only_admits_a_later_unsupported_meter_and_an_unsupported_prefix() {
    let common_time = TimeSignature::COMMON_TIME;
    let timeline = Timeline::new([
        Measure::with_time_signature(bar(1), TimeSignature::new(6, 8).unwrap()),
        // Same duration as a full 6/8 bar.
        Measure::with_time_signature(bar(2), TimeSignature::new(12, 16).unwrap()),
        Measure::with_time_signature(bar(3), common_time),
    ])
    .unwrap();
    let notes = voice(
        1,
        [
            event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)]),
            event(2, 3, 1, NoteValue::Quarter, &[pitched(2, Step::E)]),
        ],
    );
    let (mut host, page) = open(short_score(timeline, &[notes], &[]), 3);
    for (rate, first, third) in [
        (44_100, [0, 33_075], [132_300, 154_350, 176_400, 198_450]),
        (48_000, [0, 36_000], [144_000, 168_000, 192_000, 216_000]),
    ] {
        for through in [None, Some(2)] {
            let count = scoped_click(&mut host, &page, rate, 1, through, "countIn");
            assert_eq!(count["ok"]["practice"]["beats"], json!([first]), "{count}");
            assert_eq!(count["ok"]["practice"]["beatCounts"], json!([2]));
            for click in ["metronome", "both"] {
                let refused = scoped_click(&mut host, &page, rate, 1, through, click);
                assert_eq!(refused, click_meter_refusal(2));
            }
        }
        let inside = scoped_click(&mut host, &page, rate, 2, None, "countIn");
        assert_eq!(inside, click_meter_refusal(2));
        let selected = scoped_click(&mut host, &page, rate, 3, None, "both");
        assert_eq!(selected["ok"]["practice"]["first"], 2, "{selected}");
        assert_eq!(selected["ok"]["practice"]["beats"], json!([third]));
        assert_eq!(selected["ok"]["holds"][1]["start"], third[1]);
    }
}

fn three_four_bars(bars: u128) -> Timeline {
    let meter = TimeSignature::new(3, 4).unwrap();
    Timeline::new((1..=bars).map(|id| Measure::with_time_signature(bar(id), meter))).unwrap()
}

#[test]
fn mixed_full_meters_click_in_performed_order_from_every_start() {
    let common_time = TimeSignature::COMMON_TIME;
    let timeline = Timeline::new([
        Measure::with_time_signature(bar(1), TimeSignature::new(2, 4).unwrap()),
        Measure::with_time_signature(bar(2), TimeSignature::new(3, 4).unwrap()),
        Measure::with_time_signature(bar(3), common_time),
    ])
    .unwrap();
    // Bar 3 is silent.
    let notes = voice(
        1,
        [
            event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)]),
            event(2, 2, 0, NoteValue::Quarter, &[pitched(2, Step::G)]),
        ],
    );
    let (mut host, page) = open(short_score(timeline, &[notes], &[]), 3);
    // Quarters last half a second. The bars start after 0, 1 and 2.5 seconds.
    let rows: [(u32, [&[u32]; 3]); 2] = [
        (
            44_100,
            [
                &[0, 22_050],
                &[44_100, 66_150, 88_200],
                &[110_250, 132_300, 154_350, 176_400],
            ],
        ),
        (
            48_000,
            [
                &[0, 24_000],
                &[48_000, 72_000, 96_000],
                &[120_000, 144_000, 168_000, 192_000],
            ],
        ),
    ];
    let scopes: [(usize, Option<usize>, &[u8]); 6] = [
        (1, None, &[2, 3, 4]),
        (1, Some(3), &[2, 3, 4]),
        (1, Some(2), &[2, 3]),
        (2, None, &[3, 4]),
        (2, Some(3), &[3, 4]),
        (2, Some(2), &[3]),
    ];
    for (rate, rows) in rows {
        for (start, through, counts) in scopes {
            for click in ["metronome", "both"] {
                let reply = scoped_click(&mut host, &page, rate, start, through, click);
                let practice = &reply["ok"]["practice"];
                let expected = &rows[start - 1..start - 1 + counts.len()];
                assert_eq!(practice["first"], start - 1, "{reply}");
                assert_eq!(practice["beats"], json!(expected), "{reply}");
                assert_eq!(practice["beatCounts"], json!(counts), "{reply}");
            }
        }
        // A count-in reads the first selected bar, whatever follows it.
        for (start, counts) in [(1, Some(json!([2]))), (2, Some(json!([3]))), (3, None)] {
            let reply = scoped_click(&mut host, &page, rate, start, None, "countIn");
            let practice = &reply["ok"]["practice"];
            assert_eq!(practice["beats"], json!([rows[start - 1]]), "{reply}");
            assert_eq!(practice.get("beatCounts"), counts.as_ref(), "{reply}");
        }
        let tail = scoped_click(&mut host, &page, rate, 3, None, "both");
        assert_eq!(tail["ok"]["practice"]["beats"], json!([rows[2]]), "{tail}");
        assert!(tail["ok"]["practice"].get("beatCounts").is_none());
        for click in [None, Some("both")] {
            let silent = match click {
                Some(click) => scoped_click(&mut host, &page, rate, 3, Some(3), click),
                None => scoped(&mut host, &page, rate, 100, 3, Some(3)),
            };
            assert_eq!(silent["error"]["reason"], "previewSilentLoop", "{silent}");
        }
    }
}

#[test]
fn a_silent_six_eight_bar_can_start_a_mixed_playable_range() {
    let timeline = Timeline::new([
        Measure::with_time_signature(bar(1), TimeSignature::new(3, 4).unwrap()),
        Measure::with_time_signature(bar(2), TimeSignature::new(6, 8).unwrap()),
        Measure::with_time_signature(bar(3), TimeSignature::new(2, 4).unwrap()),
        Measure::with_time_signature(bar(4), TimeSignature::COMMON_TIME),
    ])
    .unwrap();
    let notes = voice(
        1,
        [
            event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)]),
            event(2, 3, 0, NoteValue::Quarter, &[pitched(2, Step::G)]),
        ],
    );
    let (mut host, page) = open(short_score(timeline, &[notes], &[]), 4);
    // At 120 QPM and 48 kHz, the silent 6/8 starts three quarters into the score.
    let reply = scoped_click(&mut host, &page, 48_000, 2, Some(4), "both");
    let plan = &reply["ok"];
    assert_eq!(plan["practice"]["first"], 1, "{reply}");
    assert_eq!(plan["practice"]["beatCounts"], json!([2, 2, 4]));
    assert_eq!(
        plan["practice"]["beats"],
        json!([
            [72_000, 108_000],
            [144_000, 168_000],
            [192_000, 216_000, 240_000, 264_000]
        ])
    );
    assert_eq!(plan["context"][1]["meter"], json!({"beats":6,"unit":8}));
    let count = scoped_click(&mut host, &page, 48_000, 2, None, "countIn");
    assert_eq!(count["ok"]["practice"]["beats"], json!([[72_000, 108_000]]));
    assert_eq!(count["ok"]["practice"]["beatCounts"], json!([2]));
    let silent = scoped_click(&mut host, &page, 48_000, 2, Some(2), "both");
    assert_eq!(silent["error"]["reason"], "previewSilentLoop");
}

#[test]
fn six_eight_projects_the_second_pulse_through_an_earlier_tempo_cut() {
    let tempo = [(0, 120), (1, 60)].map(|(at, tempo)| {
        TempoChange::new(q(at), TempoMark::quarter(q(tempo).quarters()).unwrap())
    });
    let meter = TimeSignature::new(6, 8).unwrap();
    let timeline = Timeline::new([Measure::with_time_signature(bar(1), meter)])
        .unwrap()
        .with_tempo(TempoMap::new(tempo).unwrap());
    let notes = voice(
        1,
        [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
    );
    let (mut host, page) = open(short_score(timeline, &[notes], &[]), 1);
    for (rate, second, end) in [(44_100, 44_100, 110_250), (48_000, 48_000, 120_000)] {
        for through in [None, Some(1)] {
            for click in ["countIn", "metronome", "both"] {
                let reply = scoped_click(&mut host, &page, rate, 1, through, click);
                assert_eq!(
                    reply["ok"]["practice"]["beats"],
                    json!([[0, second]]),
                    "{reply}"
                );
                assert_eq!(reply["ok"]["endFrame"], end);
            }
        }
    }
}

#[test]
fn twelve_eight_projects_pulses_across_a_tempo_change_inside_the_first_beat() {
    let meter = TimeSignature::new(12, 8).unwrap();
    let tempo = [(0, 120), (1, 60)].map(|(eighth, tempo)| {
        let at = PerformancePosition::new(Rational::new(eighth, 2).unwrap());
        TempoChange::new(at, TempoMark::quarter(q(tempo).quarters()).unwrap())
    });
    let timeline = Timeline::new([Measure::with_time_signature(bar(1), meter)])
        .unwrap()
        .with_tempo(TempoMap::new(tempo).unwrap());
    let length = value(NoteValue::Eighth);
    let rests = (1..12).map(|eighth| {
        Event::rest(
            EventId::new(eighth as u128 + 1).unwrap(),
            fraction_at(1, eighth, 2),
            length,
        )
        .unwrap()
    });
    let notes = voice(
        1,
        [event(1, 1, 0, NoteValue::Eighth, &[pitched(1, Step::E)])]
            .into_iter()
            .chain(rests),
    );
    let (mut host, page) = open(short_score(timeline, &[notes], &[]), 1);
    // The opening eighth lasts 1/4 second. Each remaining eighth lasts 1/2 second.
    for (rate, row, end) in [
        (44_100, [0, 55_125, 121_275, 187_425], 253_575),
        (48_000, [0, 60_000, 132_000, 204_000], 276_000),
    ] {
        let reply = scoped_click(&mut host, &page, rate, 1, Some(1), "both");
        let plan = &reply["ok"];
        assert_eq!(plan["practice"]["beats"], json!([row]), "{reply}");
        assert!(plan["practice"].get("beatCounts").is_none());
        assert_eq!(plan["bars"][0]["end"], end);
    }
}

#[test]
fn three_four_clicks_track_a_tempo_cut_a_repeat_and_a_silent_tail() {
    let tempo = [
        (q(0), 120),
        (PerformancePosition::new(Rational::new(3, 2).unwrap()), 90),
        (q(3), 150),
    ]
    .map(|(at, tempo)| TempoChange::new(at, TempoMark::quarter(q(tempo).quarters()).unwrap()));
    let timeline = three_four_bars(2)
        .with_form([bar(1), bar(1), bar(2)])
        .unwrap()
        .with_tempo(TempoMap::new(tempo).unwrap());
    let notes = voice(
        1,
        [event(1, 1, 2, NoteValue::Quarter, &[pitched(1, Step::E)])],
    );
    let (mut host, page) = open(short_score(timeline, &[notes], &[]), 2);
    // The first three onsets are 0, 1/2 and 13/12 seconds. The repeated bar
    // begins at 7/4 seconds, then quarters are 2/5 s.
    for (rate, expected, end) in [
        (
            44_100,
            [
                [0, 22_050, 47_775],
                [77_175, 94_815, 112_455],
                [130_095, 147_735, 165_375],
            ],
            183_015,
        ),
        (
            48_000,
            [
                [0, 24_000, 52_000],
                [84_000, 103_200, 122_400],
                [141_600, 160_800, 180_000],
            ],
            199_200,
        ),
    ] {
        let reply = scoped_click(&mut host, &page, rate, 1, None, "both");
        let plan = &reply["ok"];
        assert_eq!(plan["practice"]["beats"], json!(expected), "{reply}");
        assert_eq!(plan["practice"]["beatCounts"], json!([3, 3, 3]));
        assert_eq!(plan["bars"][0]["end"], expected[1][0]);
        assert_eq!(plan["bars"][1]["number"], 1);
        assert_eq!(plan["holds"][0]["start"], expected[0][2]);
        assert_eq!(plan["holds"][1]["start"], expected[1][2]);
        assert_eq!(plan["endFrame"], end);

        let tail = scoped_click(&mut host, &page, rate, 2, None, "metronome");
        assert_eq!(tail["ok"]["practice"]["beats"], json!([expected[2]]));
        assert_eq!(tail["ok"]["practice"]["beatCounts"], json!([3]));
        let silent = scoped_click(&mut host, &page, rate, 2, Some(2), "metronome");
        assert_eq!(silent["error"]["reason"], "previewSilentLoop");
    }
}

#[test]
fn a_fractional_three_four_loop_keeps_exact_beats_through_pass_one_hundred() {
    let tempo = TempoMap::constant(TempoMark::quarter(q(137).quarters()).unwrap());
    let notes = voice(
        1,
        [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
    );
    let (mut host, page) = open(
        short_score(three_four_bars(1).with_tempo(tempo), &[notes], &[]),
        1,
    );
    let count = scoped_click(&mut host, &page, 48_000, 1, Some(1), "countIn");
    let running = scoped_click(&mut host, &page, 48_000, 1, Some(1), "both");
    for reply in [&count, &running] {
        let practice = &reply["ok"]["practice"];
        assert_eq!(practice["mode"], "fractional", "{reply}");
        assert_eq!(practice["beats"], json!([[0, 21_022, 42_044]]));
        assert_eq!(practice["beatCounts"], json!([3]));
        assert_eq!(reply["ok"]["bars"][0]["end"], 63_066);
        assert!(practice["phase"].get("beatCounts").is_none());
    }
    assert!(count["ok"]["practice"]["phase"].get("beats").is_none());

    // One pass lasts 8,640,000/137 frames, so a quarter lasts 2,880,000/137.
    let phase = &running["ok"]["practice"]["phase"];
    assert_eq!(phase["whole"], 63_065);
    assert_eq!(phase["increment"], 95);
    assert_eq!(phase["denominator"], 137);
    assert_eq!(phase["bars"], json!([68, 26]));
    assert_eq!(phase["beats"], json!([[68, 54, 40]]));
    let nearest = |quarters: u64| (2 * quarters * 2_880_000 + 137) / (2 * 137);
    assert_eq!(nearest(300), 6_306_569);
    for pass in 0..=100 {
        for (beat, first) in [0, 21_022, 42_044].into_iter().enumerate() {
            let token = phase["beats"][0][beat].as_u64().unwrap();
            assert_eq!(
                first + pass * 63_065 + (token + pass * 95) / 137,
                nearest(3 * pass + beat as u64),
                "pass {pass}, beat {beat}"
            );
        }
    }
}

#[test]
fn a_fractional_two_four_loop_keeps_its_quarter_edges_and_exclusive_end() {
    let meter = TimeSignature::new(2, 4).unwrap();
    let tempo = TempoMap::constant(TempoMark::quarter(q(137).quarters()).unwrap());
    let timeline = Timeline::new([Measure::with_time_signature(bar(1), meter)])
        .unwrap()
        .with_tempo(tempo);
    let notes = voice(
        1,
        [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
    );
    let (mut host, page) = open(short_score(timeline, &[notes], &[]), 1);
    let count = scoped_click(&mut host, &page, 48_000, 1, Some(1), "countIn");
    let running = scoped_click(&mut host, &page, 48_000, 1, Some(1), "both");
    for reply in [&count, &running] {
        let practice = &reply["ok"]["practice"];
        assert_eq!(practice["mode"], "fractional", "{reply}");
        assert_eq!(practice["beats"], json!([[0, 21_022]]));
        assert_eq!(practice["beatCounts"], json!([2]));
        assert_eq!(reply["ok"]["bars"][0]["end"], 42_044);
    }
    assert!(count["ok"]["practice"]["phase"].get("beats").is_none());
    let phase = &running["ok"]["practice"]["phase"];
    // At 137 QPM a quarter lasts 2,880,000/137 frames at 48 kHz.
    assert_eq!(phase["whole"], 42_043);
    assert_eq!(phase["increment"], 109);
    assert_eq!(phase["denominator"], 137);
    assert_eq!(phase["bars"], json!([68, 40]));
    assert_eq!(phase["beats"], json!([[68, 54]]));
    for (first, token, expected) in [
        (0, 68, 4_204_380),
        (21_022, 54, 4_225_401),
        (42_044, 40, 4_246_423),
    ] {
        assert_eq!(first + 100 * 42_043 + (token + 100 * 109) / 137, expected);
    }
}

#[test]
fn a_fractional_mixed_loop_matches_each_phase_row_to_its_bar() {
    let bars = [(1, 4), (2, 3)].map(|(id, beats)| {
        Measure::with_time_signature(bar(id), TimeSignature::new(beats, 4).unwrap())
    });
    let tempo = TempoMap::constant(TempoMark::quarter(q(137).quarters()).unwrap());
    let notes = voice(
        1,
        [
            event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)]),
            event(2, 2, 0, NoteValue::Quarter, &[pitched(2, Step::G)]),
        ],
    );
    let timeline = Timeline::new(bars).unwrap().with_tempo(tempo);
    let (mut host, page) = open(short_score(timeline, &[notes], &[]), 2);
    // Both bars last 20,160,000/137 frames, the second alone 8,640,000/137.
    for (start, beats, counts, tokens, edges, (whole, increment)) in [
        (
            1,
            json!([[0, 21_022, 42_044, 63_066], [84_088, 105_109, 126_131]]),
            json!([4, 3]),
            json!([[68, 54, 40, 26], [12, 135, 121]]),
            json!([68, 12, 107]),
            (147_153, 39),
        ),
        (
            2,
            json!([[84_088, 105_109, 126_131]]),
            json!([3]),
            json!([[12, 135, 121]]),
            json!([12, 107]),
            (63_065, 95),
        ),
    ] {
        let reply = scoped_click(&mut host, &page, 48_000, start, Some(2), "both");
        let practice = &reply["ok"]["practice"];
        let phase = &practice["phase"];
        assert_eq!(practice["beats"], beats, "{reply}");
        assert_eq!(practice["beatCounts"], counts);
        assert_eq!(phase["beats"], tokens);
        assert_eq!(phase["bars"], edges);
        assert_eq!(phase["whole"], whole);
        assert_eq!(phase["increment"], increment);
        assert_eq!(phase["denominator"], 137);
    }
}

#[test]
fn click_tracks_an_interior_tempo_cut_repeated_occurrences_and_a_silent_tail() {
    let timeline = timeline(2)
        .with_form([bar(1), bar(1), bar(2)])
        .unwrap()
        .with_tempo(
            TempoMap::new(
                [
                    (q(0), 120),
                    (PerformancePosition::new(Rational::new(3, 2).unwrap()), 90),
                    (q(4), 150),
                ]
                .map(|(at, tempo)| {
                    TempoChange::new(at, TempoMark::quarter(q(tempo).quarters()).unwrap())
                }),
            )
            .unwrap(),
        );
    let notes = voice(
        1,
        [event(1, 1, 2, NoteValue::Quarter, &[pitched(1, Step::E)])],
    );
    let (mut host, page) = open(short_score(timeline, &[notes], &[]), 2);
    // The first four onsets are 0, 1/2, 13/12 and 7/4 seconds. The
    // repeated bar begins at 29/12 seconds, then quarters are 2/5 s.
    for (rate, expected, end) in [
        (
            44_100,
            [
                [0, 22_050, 47_775, 77_175],
                [106_575, 124_215, 141_855, 159_495],
                [177_135, 194_775, 212_415, 230_055],
            ],
            247_695,
        ),
        (
            48_000,
            [
                [0, 24_000, 52_000, 84_000],
                [116_000, 135_200, 154_400, 173_600],
                [192_800, 212_000, 231_200, 250_400],
            ],
            269_600,
        ),
    ] {
        let reply = scoped_click(&mut host, &page, rate, 1, None, "both");
        let plan = &reply["ok"];
        assert_eq!(plan["practice"]["beats"], json!(expected), "{reply}");
        assert_eq!(plan["practice"]["last"], 2);
        assert_eq!(plan["bars"][1]["number"], 1);
        assert_eq!(plan["bars"][2]["number"], 2);
        assert_eq!(plan["holds"].as_array().unwrap().len(), 2);
        assert_eq!(plan["holds"][0]["start"], expected[0][2]);
        assert_eq!(plan["holds"][1]["start"], expected[1][2]);
        assert_eq!(plan["endFrame"], end);

        let tail = scoped_click(&mut host, &page, rate, 2, None, "metronome");
        assert_eq!(
            tail["ok"]["practice"]["beats"],
            json!([expected[2]]),
            "{tail}"
        );
        let silent = scoped_click(&mut host, &page, rate, 2, Some(2), "metronome");
        assert_eq!(silent["error"]["reason"], "previewSilentLoop");
    }
}

#[test]
fn running_click_checks_every_pass_and_the_final_beat_width() {
    let attack = voice(
        1,
        [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
    );
    let tempos = short_timeline(&[4], &[(32, 10), (15, 10), (24, 10), (32, 10)]);
    let timeline = timeline(1).with_tempo(tempos.tempo().clone());
    let (mut host, page) = open(short_score(timeline, std::slice::from_ref(&attack), &[]), 1);
    // First pass edges round to [0,3,5,7,10]. With the exact 10.3-frame
    // period the next pass is [10,14,15,17,21], so its second beat shrinks.
    let one_shot = scoped_click(&mut host, &page, 44_100, 1, None, "metronome");
    assert_eq!(
        one_shot["ok"]["practice"]["beats"],
        json!([[0, 3, 5, 7]]),
        "{one_shot}"
    );
    let count = scoped_click(&mut host, &page, 44_100, 1, Some(1), "countIn");
    assert_eq!(
        count["ok"]["practice"]["beats"],
        json!([[0, 3, 5, 7]]),
        "{count}"
    );
    assert_eq!(count["ok"]["practice"]["mode"], "fractional");
    assert!(count["ok"]["practice"]["phase"].get("beats").is_none());
    let running = scoped_click(&mut host, &page, 44_100, 1, Some(1), "both");
    assert_eq!(
        running["error"]["reason"], "previewClickTiming",
        "{running}"
    );

    let tempos = short_timeline(&[4], &[(3, 1), (3, 1), (3, 1), (1, 1)]);
    let bars = super::timeline(1).with_tempo(tempos.tempo().clone());
    let (mut host, page) = open(short_score(bars, &[attack], &[]), 1);
    for click in ["countIn", "metronome"] {
        let refused = scoped_click(&mut host, &page, 44_100, 1, None, click);
        assert_eq!(
            refused["error"]["reason"], "previewClickTiming",
            "{refused}"
        );
    }
}

#[test]
fn three_four_clicks_check_the_width_before_the_bar_end_on_every_pass() {
    let attack = voice(
        1,
        [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
    );
    let opened = |frames_per_quarter| {
        let tempos = short_timeline(&[3], frames_per_quarter);
        let bars = three_four_bars(1).with_tempo(tempos.tempo().clone());
        open(short_score(bars, std::slice::from_ref(&attack), &[]), 1)
    };
    // The third beat starts at frame 6 of a seven-frame bar.
    let (mut host, page) = opened(&[(3, 1), (3, 1), (1, 1)]);
    for click in ["countIn", "metronome", "both"] {
        for through in [None, Some(1)] {
            let refused = scoped_click(&mut host, &page, 44_100, 1, through, click);
            assert_eq!(
                refused["error"]["reason"], "previewClickTiming",
                "{refused}"
            );
        }
    }

    // First pass edges round to [0,3,6,8]. With the exact 7.6-frame period
    // the next pass is [8,11,14,15], so its third beat shrinks.
    let (mut host, page) = opened(&[(3, 1), (3, 1), (8, 5)]);
    for (through, click) in [(None, "metronome"), (None, "both"), (Some(1), "countIn")] {
        let admitted = scoped_click(&mut host, &page, 44_100, 1, through, click);
        let practice = &admitted["ok"]["practice"];
        assert_eq!(practice["beats"], json!([[0, 3, 6]]), "{admitted}");
        assert_eq!(practice["beatCounts"], json!([3]));
        assert_eq!(admitted["ok"]["bars"][0]["end"], 8);
    }
    for click in ["metronome", "both"] {
        let refused = scoped_click(&mut host, &page, 44_100, 1, Some(1), click);
        assert_eq!(
            refused["error"]["reason"], "previewClickTiming",
            "{refused}"
        );
    }
}

#[test]
fn six_eight_rejects_a_pulse_that_shrinks_below_two_frames_on_a_later_pass() {
    let attack = voice(
        1,
        [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
    );
    let meter = TimeSignature::new(6, 8).unwrap();
    let tempos = short_timeline(&[3], &[(2, 1), (12, 5), (1, 2)]);
    let timeline = Timeline::new([Measure::with_time_signature(bar(1), meter)])
        .unwrap()
        .with_tempo(tempos.tempo().clone());
    let (mut host, page) = open(short_score(timeline, &[attack], &[]), 1);
    // Exact edges [0, 3.2, 4.9] round to [0, 3, 5], but the final pulse falls
    // below two frames on a later pass of the 4.9-frame loop.
    for (through, click) in [(None, "both"), (Some(1), "countIn")] {
        let admitted = scoped_click(&mut host, &page, 44_100, 1, through, click);
        assert_eq!(
            admitted["ok"]["practice"]["beats"],
            json!([[0, 3]]),
            "{admitted}"
        );
        assert_eq!(admitted["ok"]["bars"][0]["end"], 5);
    }
    for click in ["metronome", "both"] {
        let refused = scoped_click(&mut host, &page, 44_100, 1, Some(1), click);
        assert_eq!(
            refused["error"]["reason"], "previewClickTiming",
            "{refused}"
        );
    }
}

#[test]
fn a_compatibility_loop_can_count_in_but_cannot_run_a_metronome() {
    let tempos = short_timeline(
        &[4, 4],
        &[
            (3, 1),
            (3, 1),
            (3, 1),
            (3, 1),
            (3, 10),
            (13, 10),
            (1, 1),
            (1, 2),
        ],
    );
    let timeline = timeline(2).with_tempo(tempos.tempo().clone());
    let notes = voice(
        1,
        [
            event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)]),
            event(2, 2, 1, NoteValue::Quarter, &[pitched(2, Step::G)]),
        ],
    );
    let (mut host, page) = open(short_score(timeline, &[notes], &[]), 2);
    let count = scoped_click(&mut host, &page, 44_100, 1, Some(2), "countIn");
    let practice = &count["ok"]["practice"];
    assert_eq!(practice["mode"], "compatibility", "{count}");
    assert_eq!(practice["beats"], json!([[0, 3, 6, 9]]));
    assert!(practice.get("phase").is_none());
    for click in ["metronome", "both"] {
        let refused = scoped_click(&mut host, &page, 44_100, 1, Some(2), click);
        assert_eq!(
            refused["error"]["reason"], "previewClickCompatibility",
            "{refused}"
        );
    }
}

#[test]
fn a_three_four_compatibility_loop_counts_three_beats_without_a_metronome() {
    let tempos = short_timeline(
        &[3, 3],
        &[(3, 1), (3, 1), (3, 1), (3, 10), (13, 10), (3, 2)],
    );
    let timeline = three_four_bars(2).with_tempo(tempos.tempo().clone());
    // The second note lasts from frame 9.3 to 10.6 of a 12.1-frame loop. It
    // shrinks to one output frame on the third pass.
    let notes = voice(
        1,
        [
            event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)]),
            event(2, 2, 1, NoteValue::Quarter, &[pitched(2, Step::G)]),
        ],
    );
    let (mut host, page) = open(short_score(timeline, &[notes], &[]), 2);
    let count = scoped_click(&mut host, &page, 44_100, 1, Some(2), "countIn");
    let practice = &count["ok"]["practice"];
    assert_eq!(practice["mode"], "compatibility", "{count}");
    assert_eq!(practice["beats"], json!([[0, 3, 6]]));
    assert_eq!(practice["beatCounts"], json!([3]));
    assert!(practice.get("phase").is_none());
    for click in ["metronome", "both"] {
        let refused = scoped_click(&mut host, &page, 44_100, 1, Some(2), click);
        assert_eq!(
            refused["error"]["reason"], "previewClickCompatibility",
            "{refused}"
        );
    }
}

#[test]
fn click_remains_exact_when_display_cuts_collapse() {
    let tempo = TempoMap::new([
        TempoChange::new(q(0), TempoMark::quarter(q(661_500).quarters()).unwrap()),
        TempoChange::new(
            PerformancePosition::new(Rational::new(1, 10).unwrap()),
            TempoMark::quarter(q(826_875).quarters()).unwrap(),
        ),
    ])
    .unwrap();
    let notes = voice(
        1,
        [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
    );
    let (mut host, page) = open(short_score(timeline(1).with_tempo(tempo), &[notes], &[]), 1);
    let reply = scoped_click(&mut host, &page, 44_100, 1, Some(1), "metronome");
    let plan = &reply["ok"];
    // The tempo cut at 0.4 frames is rounded to zero. Quarter edges occur
    // at 0, 3.28, 6.48, 9.68 and 12.88 frames, with a 22/25-frame residue.
    assert!(plan.get("context").is_none());
    assert!(plan.get("cursor").is_none());
    assert_eq!(plan["bars"][0]["end"], 13, "{reply}");
    assert_eq!(plan["practice"]["beats"], json!([[0, 3, 6, 10]]));
    let phase = &plan["practice"]["phase"];
    assert_eq!(phase["beats"], json!([[12, 19, 24, 4]]));
    assert_eq!(phase["increment"], 22);
    assert_eq!(phase["denominator"], 25);
    assert!(phase.get("context").is_none());
    assert!(phase.get("cursor").is_none());
}

#[test]
fn three_four_clicks_do_not_need_the_display_maps() {
    let tempo = TempoMap::new([
        TempoChange::new(q(0), TempoMark::quarter(q(661_500).quarters()).unwrap()),
        TempoChange::new(
            PerformancePosition::new(Rational::new(1, 10).unwrap()),
            TempoMark::quarter(q(826_875).quarters()).unwrap(),
        ),
    ])
    .unwrap();
    let notes = voice(
        1,
        [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
    );
    let bars = three_four_bars(1).with_tempo(tempo);
    let (mut host, page) = open(short_score(bars, &[notes], &[]), 1);
    let reply = scoped_click(&mut host, &page, 44_100, 1, Some(1), "metronome");
    let plan = &reply["ok"];
    // The tempo cut at 0.4 frames is rounded to zero. Quarter edges occur
    // at 0, 3.28, 6.48 and 9.68 frames, with a 17/25-frame residue.
    assert!(plan.get("context").is_none());
    assert!(plan.get("cursor").is_none());
    assert_eq!(plan["bars"][0]["end"], 10, "{reply}");
    assert_eq!(plan["practice"]["beats"], json!([[0, 3, 6]]));
    assert_eq!(plan["practice"]["beatCounts"], json!([3]));
    let phase = &plan["practice"]["phase"];
    assert_eq!(phase["beats"], json!([[12, 19, 24]]));
    assert_eq!(phase["bars"], json!([12, 4]));
    assert_eq!(phase["increment"], 17);
    assert_eq!(phase["denominator"], 25);
}

#[test]
fn running_click_reserves_one_voice_from_the_authoritative_peak() {
    for peak in [63, 64] {
        let chord = [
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
        .take(peak)
        .enumerate()
        .map(|(i, step)| {
            Note::pitched(
                NoteId::new(i as u128 + 1).unwrap(),
                SpelledPitch::new(step, Alteration::Natural, i as i8 / 7).unwrap(),
            )
        })
        .collect::<Vec<_>>();
        let notes = voice(
            1,
            [
                event(1, 1, 0, NoteValue::Whole, &chord),
                event(2, 2, 0, NoteValue::Quarter, &[pitched(65, Step::E)]),
            ],
        );
        let (mut host, page) = open(short_score(timeline(2), &[notes], &[]), 2);
        let count = scoped_click(&mut host, &page, 48_000, 1, Some(1), "countIn");
        assert_eq!(count["ok"]["practice"]["peak"], peak, "{count}");
        let running = scoped_click(&mut host, &page, 48_000, 2, Some(2), "metronome");
        if peak == 63 {
            assert_eq!(running["ok"]["practice"]["peak"], 63, "{running}");
            assert_eq!(
                running["ok"]["practice"]["beats"],
                json!([[96_000, 120_000, 144_000, 168_000]])
            );
        } else {
            assert_eq!(
                running["error"]["reason"], "previewClickVoices",
                "{running}"
            );
        }
    }
}

#[test]
fn running_click_reserves_the_sixty_fourth_voice_for_marked_holds() {
    use librecompose_project_core::FrettedVibrato;

    for count in [63, 64] {
        let score = project(
            timeline(1),
            &unison_parts(count, Some(FrettedVibrato::Wide)),
            &[],
        );
        let (mut host, page) = open(score, 1);
        let count_in = scoped_click(&mut host, &page, 48_000, 1, Some(1), "countIn");
        assert_eq!(count_in["ok"]["practice"]["peak"], count);
        assert_eq!(count_in["ok"]["holds"].as_array().unwrap().len(), count);
        let running = scoped_click(&mut host, &page, 48_000, 1, Some(1), "both");
        if count == 63 {
            assert_eq!(running["ok"]["practice"]["peak"], 63);
            assert_eq!(
                running["ok"]["practice"]["beats"],
                json!([[0, 24_000, 48_000, 72_000]])
            );
        } else {
            assert_eq!(running["error"]["reason"], "previewClickVoices");
            assert!(running.get("ok").is_none());
        }
    }
}

#[test]
fn running_click_keeps_the_existing_loop_bar_limit() {
    let notes = voice(
        1,
        [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
    );
    let (mut host, page) = open(short_score(timeline(65), &[notes], &[]), 2);
    let allowed = scoped_click(&mut host, &page, 48_000, 1, Some(64), "both");
    let beats = &allowed["ok"]["practice"]["beats"];
    assert_eq!(beats.as_array().unwrap().len(), 64, "{allowed}");
    assert_eq!(
        beats[63],
        json!([6_048_000, 6_072_000, 6_096_000, 6_120_000])
    );
    let refused = scoped_click(&mut host, &page, 48_000, 1, Some(65), "both");
    assert_eq!(refused["error"]["reason"], "previewLoop", "{refused}");
}

#[test]
fn a_bend_wholly_outside_a_loop_refuses_compatibility() {
    use librecompose_project_core::{FrettedBend, NoteContent};

    let timeline = short_timeline(&[4, 3], &[(3, 10), (13, 10), (1, 1), (1, 2), (4, 1)]);
    let stopped = fretted(2, Step::G, 1, 3);
    let NoteContent::Fretted(tone) = stopped.content() else {
        unreachable!()
    };
    let bend = FrettedBend::new(&[[0, 4], [100, 0]]).unwrap();
    let bent = Note::new(
        stopped.id(),
        NoteContent::Fretted(tone.with_bend(Some(bend))),
    );
    let score = |outside: Note| {
        project(
            timeline.clone(),
            &[part(
                1,
                InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
                &[voice(
                    1,
                    [
                        event(1, 1, 1, NoteValue::Quarter, &[fretted(1, Step::E, 1, 0)]),
                        event(2, 2, 1, NoteValue::Quarter, &[outside]),
                    ],
                )],
            )],
            &[],
        )
    };
    let (mut plain, page) = open(score(stopped), 2);
    assert_eq!(
        scoped(&mut plain, &page, 44_100, 100, 1, Some(1))["ok"]["practice"]["mode"],
        "compatibility"
    );
    let (mut marked, page) = open(score(bent), 2);
    let refusal = scoped(&mut marked, &page, 44_100, 100, 1, Some(1));
    assert_eq!(refusal["error"]["reason"], "previewShortHold", "{refusal}");
}
