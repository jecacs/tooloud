//! Acceptance tests for M0.5a, exact musical time.
//!
//! Each module follows one requirement of M0.5a in `docs/plan/core.md`. The
//! tests use only the public API. Expected frames are literals computed with
//! an exact reference of Python fractions, so a faulty conversion cannot also
//! produce the value it is compared with. A separate oracle of small `i128`
//! fractions checks thousands of generated maps.

use librecompose_project_core::{
    ElapsedTime, NoteValue, OutputFrame, PerformancePosition, Rational, SampleRate, TempoChange,
    TempoError, TempoMap, TempoMark, WrittenValue,
};

/// The output rates of the reference vectors: 44.1, 48 and 192 kHz.
const RATES: [u32; 3] = [44_100, 48_000, 192_000];

fn rational(numerator: i64, denominator: u64) -> Rational {
    Rational::new(numerator, denominator).unwrap()
}

/// An exact position in quarter notes on the performance axis.
fn quarters(numerator: i64, denominator: u64) -> PerformancePosition {
    PerformancePosition::new(rational(numerator, denominator))
}

/// A position of a whole number of quarter notes.
fn at(whole: i64) -> PerformancePosition {
    quarters(whole, 1)
}

/// A tempo of `numerator / denominator` quarter notes per minute.
fn quarter_tempo(numerator: i64, denominator: u64) -> TempoMark {
    TempoMark::quarter(rational(numerator, denominator)).unwrap()
}

/// A tempo map of changes in whole quarter notes per minute.
fn tempo_map(changes: &[(PerformancePosition, i64)]) -> TempoMap {
    TempoMap::new(
        changes.iter().map(|&(position, per_minute)| {
            TempoChange::new(position, quarter_tempo(per_minute, 1))
        }),
    )
    .unwrap()
}

fn rate(hertz: u32) -> SampleRate {
    SampleRate::new(hertz).unwrap()
}

/// The frames of a position at 44.1, 48 and 192 kHz.
fn frames(map: &TempoMap, position: PerformancePosition) -> [i64; 3] {
    RATES.map(|hertz| map.frame(position, rate(hertz)).unwrap().get())
}

/// The reference vectors of M0.5, one test per group. Tempo changes are
/// given as quarter = QPM from the origin, positions in quarter notes and
/// frames at 44.1, 48 and 192 kHz.
mod reference_vectors {
    use super::*;

    #[test]
    fn eight_bars_slowing_from_120_to_96_at_bar_5() {
        let map = tempo_map(&[(at(0), 120), (at(16), 96)]);
        // Bar 5, bar 6 and the exclusive end of bar 8.
        assert_eq!(frames(&map, at(16)), [352_800, 384_000, 1_536_000]);
        assert_eq!(frames(&map, at(20)), [463_050, 504_000, 2_016_000]);
        assert_eq!(frames(&map, at(32)), [793_800, 864_000, 3_456_000]);
    }

    #[test]
    fn bar_5_after_changing_the_first_tempo_to_96() {
        let map = tempo_map(&[(at(0), 96)]);
        assert_eq!(frames(&map, at(16)), [441_000, 480_000, 1_920_000]);
    }

    #[test]
    fn one_quarter_at_113_then_one_at_131() {
        let map = tempo_map(&[(at(0), 113), (at(1), 131)]);
        assert_eq!(frames(&map, at(1)), [23_416, 25_487, 101_947]);
        assert_eq!(frames(&map, at(2)), [43_614, 47_471, 189_886]);
    }

    #[test]
    fn five_quarters_at_61_then_one_at_62() {
        let map = tempo_map(&[(at(0), 61), (at(5), 62)]);
        assert_eq!(frames(&map, at(6)), [259_563, 282_517, 1_130_069]);
    }

    #[test]
    fn eleven_eighths_at_176_on_both_sides_of_the_origin() {
        let map = tempo_map(&[(at(0), 176)]);
        assert_eq!(frames(&map, quarters(11, 2)), [82_688, 90_000, 360_000]);
        assert_eq!(frames(&map, quarters(-11, 2)), [-82_687, -90_000, -360_000]);
    }

    #[test]
    fn a_change_a_third_of_a_quarter_after_the_origin() {
        let map = TempoMap::new([
            TempoChange::new(at(0), quarter_tempo(120, 1)),
            TempoChange::new(quarters(1, 3), quarter_tempo(97, 1)),
        ])
        .unwrap();
        assert_eq!(frames(&map, quarters(2, 3)), [16_443, 17_897, 71_588]);
    }

    #[test]
    fn ninety_quarters_per_minute() {
        let map = tempo_map(&[(at(0), 90)]);
        assert_eq!(frames(&map, at(1)), [29_400, 32_000, 128_000]);
    }

    #[test]
    fn a_ritardando_of_61_one_quarter_steps_from_120_to_60() {
        let steps: Vec<_> = (0..=60).map(|step| (at(step), 120 - step)).collect();
        let map = tempo_map(&steps);
        assert_eq!(map.changes().len(), 61);
        assert_eq!(frames(&map, at(61)), [1_867_188, 2_032_314, 8_129_256]);
        // The exact time is kept whole: its reduced numerator has 169 bits.
        assert_eq!(
            map.elapsed(at(61)).unwrap().to_string(),
            "674536303757481856216261951491460083313628777612449/15931467538770474325225183970938005896610442242960"
        );
    }

    #[test]
    fn both_passes_of_bar_2_in_a_repeated_four_bar_section() {
        let map = tempo_map(&[(at(0), 120)]);
        assert_eq!(frames(&map, at(4)), [88_200, 96_000, 384_000]);
        assert_eq!(frames(&map, at(20)), [441_000, 480_000, 1_920_000]);
    }

    #[test]
    fn a_fine_offset_after_48_hours() {
        // 345,600 quarters at 120 QPM last 48 hours. The position lies a
        // further 2^-31 quarters later.
        let map = tempo_map(&[(at(0), 120), (at(345_600), 176)]);
        let position = quarters(742_170_348_748_801, 2_147_483_648);
        assert_eq!(
            frames(&map, position),
            [7_620_480_000, 8_294_400_000, 33_177_600_000]
        );
    }

    #[test]
    fn just_below_and_just_above_a_half_frame() {
        let map = tempo_map(&[(at(0), 176)]);
        let below = quarters(5_905_580_031, 1_073_741_824);
        let above = quarters(5_905_580_033, 1_073_741_824);
        assert_eq!(frames(&map, below), [82_687, 90_000, 360_000]);
        assert_eq!(frames(&map, above), [82_688, 90_000, 360_000]);
        let before_origin_below = quarters(-5_905_580_031, 1_073_741_824);
        let before_origin_above = quarters(-5_905_580_033, 1_073_741_824);
        assert_eq!(
            frames(&map, before_origin_below),
            [-82_687, -90_000, -360_000]
        );
        assert_eq!(
            frames(&map, before_origin_above),
            [-82_688, -90_000, -360_000]
        );
    }
}

/// Tempo marks keep the marking as written next to the normalized speed.
mod tempo_marks {
    use super::*;

    #[test]
    fn a_dotted_quarter_at_60_plays_90_quarters_per_minute_and_keeps_its_marking() {
        let dotted_quarter = WrittenValue::new(NoteValue::Quarter, 1).unwrap();
        let mark = TempoMark::new(dotted_quarter, rational(60, 1)).unwrap();
        assert_eq!(mark.quarters_per_minute(), rational(90, 1));
        assert_eq!(mark.beat(), dotted_quarter);
        assert_eq!(
            (mark.beat().base(), mark.beat().dots()),
            (NoteValue::Quarter, 1)
        );
        assert_eq!(mark.per_minute(), rational(60, 1));
        // A quarter at 90 has the same speed but is another marking.
        assert_ne!(mark, quarter_tempo(90, 1));
        assert_eq!(
            mark.quarters_per_minute(),
            quarter_tempo(90, 1).quarters_per_minute()
        );

        let map = TempoMap::constant(mark);
        assert_eq!(frames(&map, at(1)), [29_400, 32_000, 128_000]);
        assert_eq!(map.mark_at(at(1)), mark);
        assert_eq!(map.changes()[0].mark().beat().dots(), 1);
    }

    #[test]
    fn beat_units_normalize_to_quarter_notes_per_minute() {
        let normalized = |base, dots, per_minute| {
            let beat = WrittenValue::new(base, dots).unwrap();
            TempoMark::new(beat, per_minute)
                .unwrap()
                .quarters_per_minute()
        };
        assert_eq!(
            normalized(NoteValue::Half, 0, rational(60, 1)),
            rational(120, 1)
        );
        assert_eq!(
            normalized(NoteValue::Eighth, 0, rational(120, 1)),
            rational(60, 1)
        );
        assert_eq!(
            normalized(NoteValue::Eighth, 1, rational(80, 1)),
            rational(60, 1)
        );
        assert_eq!(
            normalized(NoteValue::Quarter, 2, rational(40, 1)),
            rational(70, 1)
        );
        assert_eq!(
            normalized(NoteValue::Whole, 0, rational(15, 1)),
            rational(60, 1)
        );
        assert_eq!(
            normalized(NoteValue::Quarter, 0, rational(241, 2)),
            rational(241, 2)
        );
    }

    #[test]
    fn a_tempo_must_be_positive() {
        assert_eq!(
            TempoMark::quarter(Rational::ZERO),
            Err(TempoError::NonPositiveTempo(Rational::ZERO))
        );
        assert_eq!(
            TempoMark::quarter(rational(-60, 1)),
            Err(TempoError::NonPositiveTempo(rational(-60, 1)))
        );
        let dotted_quarter = WrittenValue::new(NoteValue::Quarter, 1).unwrap();
        assert_eq!(
            TempoMark::new(dotted_quarter, rational(-1, 2)),
            Err(TempoError::NonPositiveTempo(rational(-1, 2)))
        );
    }

    #[test]
    fn a_speed_beyond_the_representable_range_is_rejected() {
        let whole = WrittenValue::new(NoteValue::Whole, 0).unwrap();
        assert_eq!(
            TempoMark::new(whole, rational(i64::MAX, 1)),
            Err(TempoError::ArithmeticOverflow)
        );
        let shortest = WrittenValue::new(NoteValue::HundredTwentyEighth, 4).unwrap();
        assert_eq!(
            TempoMark::new(shortest, rational(1, u64::MAX)),
            Err(TempoError::ArithmeticOverflow)
        );
        assert_eq!(
            TempoMark::new(whole, rational(i64::MAX / 4, 1)).map(TempoMark::quarters_per_minute),
            Ok(rational(i64::MAX / 4 * 4, 1))
        );
    }
}

/// Elapsed time is integrated exactly and rounded once per position.
mod rounding {
    use super::*;

    #[test]
    fn the_integrated_time_rounds_once_rather_than_once_per_segment() {
        let map = tempo_map(&[(at(0), 113), (at(1), 131)]);
        let at_48_khz = rate(48_000);
        let first = map.frame(at(1), at_48_khz).unwrap().get();
        let second_alone = tempo_map(&[(at(0), 131)])
            .frame(at(1), at_48_khz)
            .unwrap()
            .get();
        assert_eq!((first, second_alone), (25_487, 21_985));
        // Adding the rounded segments would land one frame late.
        assert_eq!(first + second_alone, 47_472);
        assert_eq!(map.frame(at(2), at_48_khz).unwrap().get(), 47_471);

        let map = tempo_map(&[(at(0), 61), (at(5), 62)]);
        let one_at_62 = tempo_map(&[(at(0), 62)]);
        for (hertz, exact, summed) in [
            (44_100, 259_563, 259_562),
            (48_000, 282_517, 282_518),
            (192_000, 1_130_069, 1_130_068),
        ] {
            let segments = map.frame(at(5), rate(hertz)).unwrap().get()
                + one_at_62.frame(at(1), rate(hertz)).unwrap().get();
            assert_eq!(segments, summed);
            assert_eq!(map.frame(at(6), rate(hertz)).unwrap().get(), exact);
        }
    }

    #[test]
    fn an_exact_half_frame_rounds_up_on_both_sides_of_the_origin() {
        // At 176 QPM 11/2 quarters last 15/8 seconds, exactly 82,687.5
        // frames at 44.1 kHz.
        let map = tempo_map(&[(at(0), 176)]);
        let at_44_1_khz = rate(44_100);
        assert_eq!(
            map.elapsed(quarters(11, 2)),
            Ok(ElapsedTime::from_seconds(rational(15, 8)))
        );
        assert_eq!(
            map.elapsed(quarters(-11, 2)),
            Ok(ElapsedTime::from_seconds(rational(-15, 8)))
        );
        assert_eq!(
            map.frame(quarters(11, 2), at_44_1_khz),
            Ok(OutputFrame::new(82_688))
        );
        assert_eq!(
            map.frame(quarters(-11, 2), at_44_1_khz),
            Ok(OutputFrame::new(-82_687))
        );
    }
}

/// Each change owns its position, and the first tempo extends into pre-roll.
mod segments {
    use super::*;

    #[test]
    fn a_position_on_a_change_belongs_to_the_new_segment() {
        let map = tempo_map(&[(at(0), 113), (at(1), 131)]);
        assert_eq!(map.mark_at(at(0)), quarter_tempo(113, 1));
        assert_eq!(
            map.mark_at(quarters(999_999, 1_000_000)),
            quarter_tempo(113, 1)
        );
        assert_eq!(map.mark_at(at(1)), quarter_tempo(131, 1));
        assert_eq!(map.mark_at(at(1_000)), quarter_tempo(131, 1));
        // Elapsed time is continuous across the change.
        assert_eq!(
            map.elapsed(at(1)),
            Ok(ElapsedTime::from_seconds(rational(60, 113)))
        );
        assert_eq!(
            map.elapsed(at(2)),
            Ok(ElapsedTime::from_seconds(rational(
                60 * 131 + 60 * 113,
                113 * 131
            )))
        );
    }

    #[test]
    fn pre_roll_extends_the_first_tempo_before_the_origin() {
        let map = tempo_map(&[(at(0), 120), (at(16), 96)]);
        assert_eq!(map.mark_at(at(-4)), quarter_tempo(120, 1));
        assert_eq!(
            map.elapsed(PerformancePosition::ORIGIN),
            Ok(ElapsedTime::zero())
        );
        assert_eq!(
            map.elapsed(at(-4)),
            Ok(ElapsedTime::from_seconds(rational(-2, 1)))
        );
        assert_eq!(frames(&map, at(-4)), [-88_200, -96_000, -384_000]);
        assert_eq!(frames(&map, quarters(-1, 3)), [-7_350, -8_000, -32_000]);
    }

    #[test]
    fn a_map_keeps_its_changes_in_order_with_their_markings() {
        let dotted_quarter = WrittenValue::new(NoteValue::Quarter, 1).unwrap();
        let dotted = TempoMark::new(dotted_quarter, rational(60, 1)).unwrap();
        let changes = [
            TempoChange::new(at(0), quarter_tempo(120, 1)),
            TempoChange::new(at(8), dotted),
        ];
        let map = TempoMap::new(changes).unwrap();
        assert_eq!(map.changes(), &changes);
        assert_eq!(
            (map.changes()[1].at(), map.changes()[1].mark()),
            (at(8), dotted)
        );
        assert_eq!(map.clone(), map);
        assert_ne!(map, TempoMap::constant(quarter_tempo(120, 1)));
        assert_eq!(
            TempoMap::constant(quarter_tempo(120, 1)),
            TempoMap::new([changes[0]]).unwrap()
        );
    }
}

/// Frames belong to half-open blocks after rounding, with exact offsets.
mod blocks {
    use super::*;

    fn frame(value: i64) -> OutputFrame {
        OutputFrame::new(value)
    }

    #[test]
    fn blocks_are_half_open_around_the_rounded_ties() {
        let map = tempo_map(&[(at(0), 176)]);
        let late = map.frame(quarters(11, 2), rate(44_100)).unwrap();
        assert_eq!(late, frame(82_688));
        assert_eq!(late.offset_in(frame(82_688), 256), Some(0));
        assert_eq!(late.offset_in(frame(82_432), 256), None);
        assert_eq!(late.offset_in(frame(82_433), 256), Some(255));
        assert_eq!(late.offset_in(frame(82_689), 256), None);
        let early = map.frame(quarters(-11, 2), rate(44_100)).unwrap();
        assert_eq!(early, frame(-82_687));
        assert_eq!(early.offset_in(frame(-82_687), 256), Some(0));
        assert_eq!(early.offset_in(frame(-82_688), 256), Some(1));
        assert_eq!(early.offset_in(frame(-82_942), 256), Some(255));
        assert_eq!(early.offset_in(frame(-82_943), 256), None);
        assert_eq!(early.offset_in(frame(-82_686), 256), None);
    }

    #[test]
    fn block_offsets_stay_exact_at_the_signed_limits() {
        assert_eq!(frame(i64::MAX).offset_in(frame(i64::MAX), 1), Some(0));
        assert_eq!(
            frame(i64::MAX).offset_in(frame(i64::MAX - 10), 16),
            Some(10)
        );
        assert_eq!(frame(i64::MIN).offset_in(frame(i64::MIN), 1), Some(0));
        assert_eq!(frame(i64::MIN + 5).offset_in(frame(i64::MIN), 16), Some(5));
        assert_eq!(frame(i64::MAX).offset_in(frame(i64::MIN), u32::MAX), None);
        assert_eq!(frame(i64::MIN).offset_in(frame(i64::MAX), u32::MAX), None);
        let widest_start = frame(i64::MAX - i64::from(u32::MAX));
        assert_eq!(frame(i64::MAX).offset_in(widest_start, u32::MAX), None);
        assert_eq!(
            frame(i64::MAX - 1).offset_in(widest_start, u32::MAX),
            Some(u32::MAX - 1)
        );
        assert_eq!(frame(0).offset_in(frame(0), 0), None);
        assert_eq!(frame(-1).offset_in(frame(-256), 256), Some(255));
        assert_eq!(frame(0).offset_in(frame(-256), 256), None);
        assert_eq!(frame(99).offset_in(frame(100), 256), None);
    }

    #[test]
    fn event_frames_do_not_depend_on_the_block_size() {
        let events: [i64; 8] = [-360_000, -82_687, -1, 0, 1, 25_487, 47_471, 82_688];
        for block_frames in [1_u32, 64, 127, 256, 1_024] {
            for event in events {
                let length = i64::from(block_frames);
                let start = event.div_euclid(length) * length;
                let offset = frame(event).offset_in(frame(start), block_frames).unwrap();
                assert_eq!(start + i64::from(offset), event);
            }
        }
    }
}

/// Elapsed time compares by value and converts losslessly from output frames.
mod elapsed_time {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn eight_seconds_at_48_khz_is_frame_384_000() {
        assert_eq!(
            ElapsedTime::from_seconds(rational(8, 1)).to_frame(rate(48_000)),
            Ok(OutputFrame::new(384_000))
        );
    }

    #[test]
    fn frames_round_trip_at_their_own_rate() {
        for hertz in [1, 44_100, 48_000, 192_000, u32::MAX] {
            for frames in [0, 1, -1, 23_999, 82_687, -82_687, i64::MAX, i64::MIN] {
                let time = ElapsedTime::from_frame(OutputFrame::new(frames), rate(hertz));
                assert_eq!(
                    time.to_frame(rate(hertz)),
                    Ok(OutputFrame::new(frames)),
                    "{frames} frames at {hertz} Hz"
                );
            }
        }
    }

    #[test]
    fn equal_times_are_equal_whatever_their_source() {
        let half = ElapsedTime::from_seconds(rational(1, 2));
        assert_eq!(
            ElapsedTime::from_frame(OutputFrame::new(24_000), rate(48_000)),
            half
        );
        assert_eq!(
            ElapsedTime::from_frame(OutputFrame::new(22_050), rate(44_100)),
            half
        );
        assert_eq!(ElapsedTime::from_seconds(rational(2, 4)), half);
        let distinct: HashSet<ElapsedTime> = [
            half.clone(),
            ElapsedTime::from_frame(OutputFrame::new(24_000), rate(48_000)),
            ElapsedTime::zero(),
            ElapsedTime::from_seconds(Rational::ZERO),
            ElapsedTime::from_frame(OutputFrame::new(0), rate(7)),
        ]
        .into_iter()
        .collect();
        assert_eq!(distinct.len(), 2);
        assert_eq!(half.to_string(), "1/2");
        assert_eq!(
            ElapsedTime::from_seconds(rational(-15, 8)).to_string(),
            "-15/8"
        );
        assert_eq!(
            ElapsedTime::from_frame(OutputFrame::new(96_000), rate(48_000)).to_string(),
            "2"
        );
    }

    #[test]
    fn times_are_ordered_by_value() {
        let ascending = [
            ElapsedTime::from_frame(OutputFrame::new(i64::MIN), rate(1)),
            ElapsedTime::from_seconds(rational(-1, 2)),
            ElapsedTime::from_seconds(rational(-1, 3)),
            ElapsedTime::zero(),
            ElapsedTime::from_frame(OutputFrame::new(1), rate(48_000)),
            ElapsedTime::from_seconds(rational(1, 3)),
            ElapsedTime::from_seconds(rational(1, 2)),
            ElapsedTime::from_seconds(rational(2, 3)),
            ElapsedTime::from_frame(OutputFrame::new(i64::MAX), rate(1)),
        ];
        for pair in ascending.windows(2) {
            assert!(pair[0] < pair[1], "{} < {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn times_add_exactly() {
        let third = ElapsedTime::from_seconds(rational(1, 3));
        let sixth = ElapsedTime::from_seconds(rational(1, 6));
        assert_eq!(
            third.checked_add(&sixth),
            Ok(ElapsedTime::from_seconds(rational(1, 2)))
        );
        assert_eq!(ElapsedTime::zero().checked_add(&third), Ok(third.clone()));
        assert_eq!(
            third.checked_add(&ElapsedTime::from_seconds(rational(-1, 3))),
            Ok(ElapsedTime::zero())
        );
        // 1,000 frames of a 44.1 kHz source after a take at 8 seconds land
        // on one output frame at 48 kHz.
        let take = ElapsedTime::from_seconds(rational(8, 1));
        let offset = ElapsedTime::from_seconds(rational(1_000, 44_100));
        assert_eq!(
            take.checked_add(&offset).unwrap().to_frame(rate(48_000)),
            Ok(OutputFrame::new(385_088))
        );
    }

    #[test]
    fn frames_beyond_the_signed_range_are_rejected() {
        assert_eq!(
            ElapsedTime::from_seconds(rational(i64::MAX, 1)).to_frame(rate(48_000)),
            Err(TempoError::FrameOutOfRange)
        );
        assert_eq!(
            ElapsedTime::from_seconds(rational(i64::MIN, 1)).to_frame(rate(2)),
            Err(TempoError::FrameOutOfRange)
        );
        assert_eq!(
            ElapsedTime::from_frame(OutputFrame::new(i64::MAX), rate(48_000))
                .to_frame(rate(96_000)),
            Err(TempoError::FrameOutOfRange)
        );
        let slow = TempoMap::constant(quarter_tempo(1, 1_000));
        assert_eq!(
            slow.frame(at(i64::MAX), rate(48_000)),
            Err(TempoError::FrameOutOfRange)
        );
        assert_eq!(
            slow.frame(at(i64::MIN), rate(48_000)),
            Err(TempoError::FrameOutOfRange)
        );
    }
}

/// A map, its positions and its rates reject invalid input explicitly.
mod validation {
    use std::collections::HashSet;

    use super::*;

    fn change(position: PerformancePosition, per_minute: i64) -> TempoChange {
        TempoChange::new(position, quarter_tempo(per_minute, 1))
    }

    #[test]
    fn a_map_starts_with_a_change_at_the_origin() {
        assert_eq!(TempoMap::new([]), Err(TempoError::MissingOrigin));
        assert_eq!(
            TempoMap::new([change(at(1), 120)]),
            Err(TempoError::MissingOrigin)
        );
        assert_eq!(
            TempoMap::new([change(at(-1), 100), change(at(0), 120)]),
            Err(TempoError::MissingOrigin)
        );
        assert_eq!(
            TempoMap::new([change(PerformancePosition::ORIGIN, 120)])
                .map(|map| map.changes().len()),
            Ok(1)
        );
    }

    #[test]
    fn changes_strictly_increase_in_the_given_order() {
        assert_eq!(
            TempoMap::new([change(at(0), 120), change(at(4), 100), change(at(4), 90)]),
            Err(TempoError::DuplicateChange(at(4)))
        );
        assert_eq!(
            TempoMap::new([change(at(0), 120), change(at(0), 90)]),
            Err(TempoError::DuplicateChange(at(0)))
        );
        assert_eq!(
            TempoMap::new([change(at(0), 120), change(at(4), 100), change(at(2), 90)]),
            Err(TempoError::OutOfOrder(at(2)))
        );
        assert_eq!(
            TempoMap::new([change(at(0), 120), change(at(-4), 100)]),
            Err(TempoError::OutOfOrder(at(-4)))
        );
        // Equivalent fractions name one position.
        assert_eq!(
            TempoMap::new([
                change(at(0), 120),
                change(quarters(1, 2), 100),
                change(quarters(2, 4), 90)
            ]),
            Err(TempoError::DuplicateChange(quarters(1, 2)))
        );
        // The first problem in the given order is reported.
        assert_eq!(
            TempoMap::new([
                change(at(0), 120),
                change(at(4), 100),
                change(at(4), 90),
                change(at(2), 80)
            ]),
            Err(TempoError::DuplicateChange(at(4)))
        );
        assert_eq!(
            TempoMap::new([
                change(at(0), 120),
                change(at(4), 100),
                change(at(2), 90),
                change(at(2), 80)
            ]),
            Err(TempoError::OutOfOrder(at(2)))
        );
    }

    #[test]
    fn too_many_changes_are_refused_before_the_origin_is_checked() {
        let late = (1..=4_097).map(|index| change(at(index), 120));
        assert_eq!(TempoMap::new(late), Err(TempoError::TooManyChanges));
        let unknown_length = (1..=4_097)
            .map(|index| change(at(index), 120))
            .filter(|_| true);
        assert_eq!(
            TempoMap::new(unknown_length),
            Err(TempoError::TooManyChanges)
        );
    }

    #[test]
    fn a_sample_rate_is_nonzero() {
        assert_eq!(SampleRate::new(0), Err(TempoError::ZeroSampleRate));
        assert_eq!(SampleRate::new(48_000).map(SampleRate::hertz), Ok(48_000));
    }

    #[test]
    fn positions_order_by_value_and_add_exactly() {
        assert!(quarters(1, 3) < quarters(1, 2));
        assert!(quarters(-1, 2) < PerformancePosition::ORIGIN);
        assert_eq!(PerformancePosition::ORIGIN.quarters(), Rational::ZERO);
        assert_eq!(
            quarters(1, 3).checked_add(rational(1, 6)),
            Some(quarters(1, 2))
        );
        assert_eq!(at(i64::MAX).checked_add(rational(1, 1)), None);
        assert_eq!(quarters(-7, 2).to_string(), "-7/2");
    }

    #[test]
    fn every_error_explains_itself() {
        let errors = [
            TempoError::ZeroSampleRate,
            TempoError::NonPositiveTempo(rational(-60, 1)),
            TempoError::MissingOrigin,
            TempoError::DuplicateChange(at(4)),
            TempoError::OutOfOrder(quarters(7, 2)),
            TempoError::TooManyChanges,
            TempoError::ArithmeticOverflow,
            TempoError::PrecisionExceeded,
            TempoError::ChangeBeyondPrecision(at(633)),
            TempoError::FrameOutOfRange,
        ];
        let messages: Vec<String> = errors.iter().map(ToString::to_string).collect();
        assert!(messages[1].contains("-60"));
        assert!(messages[3].contains('4'));
        assert!(messages[4].contains("7/2"));
        assert!(messages[5].contains("4096"));
        assert!(messages[7].contains("4096"));
        assert!(messages[8].contains("633") && messages[8].contains("4096"));
        for error in &errors {
            let error: &dyn std::error::Error = error;
            assert!(error.source().is_none());
        }
        let distinct: HashSet<&String> = messages.iter().collect();
        assert_eq!(distinct.len(), errors.len());
    }
}

/// Construction reads a bounded number of changes.
mod bounded_reads {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn a_map_holds_at_most_4096_changes_and_reads_no_further() {
        let changing = |index: i64| TempoChange::new(at(index), quarter_tempo(60 + index % 181, 1));
        let declared_reads = Cell::new(0);
        let declared = TempoMap::new(
            std::iter::repeat_n(changing(0), TempoMap::MAX_CHANGES + 1)
                .inspect(|_| declared_reads.set(declared_reads.get() + 1)),
        );
        let reads = Cell::new(0);
        let hidden = (0..)
            .map(changing)
            .inspect(|_| reads.set(reads.get() + 1))
            .filter(|_| true);
        let unknown = TempoMap::new(hidden);
        let full = TempoMap::new((0..4_096).map(changing));

        assert_eq!(TempoMap::MAX_CHANGES, 4_096);
        assert_eq!(declared, Err(TempoError::TooManyChanges));
        assert_eq!(declared_reads.get(), 0);
        assert_eq!(unknown, Err(TempoError::TooManyChanges));
        assert_eq!(reads.get(), 4_097);
        assert_eq!(full.map(|map| map.changes().len()), Ok(4_096));
    }
}

/// Exact time stops at an explicit precision bound instead of approximating.
mod precision {
    use super::*;

    /// An accelerando by a hundredth of a quarter note per minute on every
    /// quarter: change `index` lies at quarter `index`, at
    /// (12,000 + `index`) / 100 quarter notes per minute.
    fn accelerando(changes: i64) -> Result<TempoMap, TempoError> {
        TempoMap::new(
            (0..changes)
                .map(|index| TempoChange::new(at(index), quarter_tempo(12_000 + index, 100))),
        )
    }

    #[test]
    fn the_order_of_changes_is_checked_before_their_times() {
        // Change 633 would pass the bound, but the duplicate at 698 is found
        // first.
        let changes = (0..699)
            .map(|index| TempoChange::new(at(index), quarter_tempo(12_000 + index, 100)))
            .chain([TempoChange::new(at(698), quarter_tempo(60, 1))]);
        assert_eq!(
            TempoMap::new(changes),
            Err(TempoError::DuplicateChange(at(698)))
        );
    }

    #[test]
    fn the_debug_form_of_a_map_shows_its_changes_only() {
        // The exact times at the changes run to thousands of digits here.
        let map = accelerando(633).unwrap();
        let changes = format!("{:?}", map.changes());
        assert_eq!(
            format!("{map:?}"),
            format!("TempoMap {{ changes: {changes}, .. }}")
        );
    }

    #[test]
    fn the_bound_is_public() {
        assert_eq!(ElapsedTime::MAX_BITS, 4_096);
    }

    #[test]
    fn exact_time_reaches_the_bound_explicitly() {
        // The exact time at change 632 needs 4,093 bits. Python fractions
        // give the expected frames.
        let map = accelerando(633).unwrap();
        assert_eq!(frames(&map, at(632)), [13_581_577, 14_782_669, 59_130_676]);
        assert_eq!(
            frames(&map, quarters(1_263, 2)),
            [13_571_103, 14_771_268, 59_085_074]
        );
        assert_eq!(frames(&map, quarters(-7, 2)), [-77_175, -84_000, -336_000]);
        // Later positions need more than 4,096 bits.
        assert_eq!(map.elapsed(at(633)), Err(TempoError::PrecisionExceeded));
        assert_eq!(
            map.frame(quarters(1_265, 2), rate(48_000)),
            Err(TempoError::PrecisionExceeded)
        );
        // So does a further change, which the error names.
        assert_eq!(
            accelerando(634),
            Err(TempoError::ChangeBeyondPrecision(at(633)))
        );

        let latest = map.elapsed(at(632)).unwrap();
        let fine = ElapsedTime::from_seconds(rational(1, (1 << 61) - 1));
        assert_eq!(
            latest.checked_add(&fine),
            Err(TempoError::PrecisionExceeded)
        );
        assert_eq!(latest.checked_add(&ElapsedTime::zero()), Ok(latest.clone()));
    }
}

/// Generated maps compared with an independent oracle.
mod generated_maps {
    use super::*;

    /// SplitMix64, a small deterministic generator, so that every run checks
    /// the same maps.
    struct Generator(u64);

    impl Generator {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut mixed = self.0;
            mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            mixed ^ (mixed >> 31)
        }

        fn below(&mut self, bound: usize) -> usize {
            usize::try_from(self.next() % u64::try_from(bound).unwrap()).unwrap()
        }

        fn between(&mut self, low: i64, high: i64) -> i64 {
            low + i64::try_from(self.below(usize::try_from(high - low + 1).unwrap())).unwrap()
        }
    }

    /// A reduced fraction of `i128` values with a positive denominator,
    /// separate from the crate's arithmetic. An overflow gives `None`, so the
    /// oracle never guesses.
    #[derive(Clone, Copy, Debug)]
    struct Exact {
        numerator: i128,
        denominator: i128,
    }

    impl Exact {
        fn new(numerator: i128, denominator: i128) -> Option<Self> {
            let (mut left, mut right) = (numerator.unsigned_abs(), denominator.unsigned_abs());
            while right != 0 {
                (left, right) = (right, left % right);
            }
            let divisor = i128::try_from(left).ok().filter(|divisor| *divisor != 0)?;
            let sign = denominator.signum();
            Some(Self {
                numerator: sign.checked_mul(numerator)? / divisor,
                denominator: sign.checked_mul(denominator)? / divisor,
            })
        }

        fn add(self, other: Self) -> Option<Self> {
            let left = self.numerator.checked_mul(other.denominator)?;
            let right = other.numerator.checked_mul(self.denominator)?;
            Self::new(
                left.checked_add(right)?,
                self.denominator.checked_mul(other.denominator)?,
            )
        }

        fn sub(self, other: Self) -> Option<Self> {
            self.add(Self::new(
                other.numerator.checked_neg()?,
                other.denominator,
            )?)
        }

        fn mul(self, other: Self) -> Option<Self> {
            Self::new(
                self.numerator.checked_mul(other.numerator)?,
                self.denominator.checked_mul(other.denominator)?,
            )
        }

        fn div(self, other: Self) -> Option<Self> {
            Self::new(
                self.numerator.checked_mul(other.denominator)?,
                self.denominator.checked_mul(other.numerator)?,
            )
        }

        fn at_most(self, other: Self) -> Option<bool> {
            Some(
                self.numerator.checked_mul(other.denominator)?
                    <= other.numerator.checked_mul(self.denominator)?,
            )
        }

        /// floor(self · rate + 1/2). Euclidean division floors for a
        /// positive divisor, also below zero.
        fn frame(self, hertz: u32) -> Option<i64> {
            let twice = self
                .numerator
                .checked_mul(2 * i128::from(hertz))?
                .checked_add(self.denominator)?;
            i64::try_from(twice.div_euclid(2 * self.denominator)).ok()
        }

        fn rational(self) -> Option<Rational> {
            let numerator = i64::try_from(self.numerator).ok()?;
            Rational::new(numerator, u64::try_from(self.denominator).ok()?).ok()
        }
    }

    /// Returns the index of the change in force and the elapsed seconds,
    /// walking whole segments from the origin before the partial one. Before
    /// the origin the first tempo applies.
    fn oracle(changes: &[(Exact, Exact)], position: Exact) -> Option<(usize, Exact)> {
        let seconds_per_minute = Exact::new(60, 1)?;
        let seconds = |from: Exact, to: Exact, per_minute: Exact| {
            to.sub(from)?.mul(seconds_per_minute)?.div(per_minute)
        };
        let mut elapsed = Exact::new(0, 1)?;
        let mut current = 0;
        for (index, pair) in changes.windows(2).enumerate() {
            let ((start, per_minute), (next, _)) = (pair[0], pair[1]);
            if !next.at_most(position)? {
                break;
            }
            elapsed = elapsed.add(seconds(start, next, per_minute)?)?;
            current = index + 1;
        }
        let (start, per_minute) = changes[current];
        Some((current, elapsed.add(seconds(start, position, per_minute)?)?))
    }

    #[test]
    fn generated_maps_match_an_independent_oracle() {
        // Beat units with their length in quarter notes.
        let beats = [
            (NoteValue::Quarter, 0, (1, 1)),
            (NoteValue::Quarter, 1, (3, 2)),
            (NoteValue::Half, 0, (2, 1)),
            (NoteValue::Half, 1, (3, 1)),
            (NoteValue::Eighth, 0, (1, 2)),
            (NoteValue::Eighth, 1, (3, 4)),
        ];
        let denominators: [i64; 7] = [1, 2, 3, 4, 5, 6, 8];
        let rates = [1, 7, 22_050, 44_100, 48_000, 96_000, 192_000];
        let mut generator = Generator(0x5eed);
        let (mut compared, mut skipped) = (0, 0);
        for _ in 0..600 {
            let mut changes = Vec::new();
            let mut model = Vec::new();
            let mut position = Exact::new(0, 1).unwrap();
            for index in 0..=generator.below(4) {
                if index > 0 {
                    let denominator = denominators[generator.below(denominators.len())];
                    let numerator = generator.between(1, 12);
                    let step = Exact::new(numerator.into(), denominator.into()).unwrap();
                    position = position.add(step).unwrap();
                }
                let (base, dots, (length, per)) = beats[generator.below(beats.len())];
                let per_minute = generator.between(20, 300);
                let beat = WrittenValue::new(base, dots).unwrap();
                let mark = TempoMark::new(beat, rational(per_minute, 1)).unwrap();
                let at = PerformancePosition::new(position.rational().unwrap());
                changes.push(TempoChange::new(at, mark));
                let speed = Exact::new(i128::from(per_minute) * length, per).unwrap();
                model.push((position, speed));
            }
            let map = TempoMap::new(changes).unwrap();
            for _ in 0..6 {
                let denominator = denominators[generator.below(denominators.len())];
                let numerator = generator.between(-8 * denominator, 40 * denominator);
                let position = quarters(numerator, denominator.unsigned_abs());
                let exact = Exact::new(numerator.into(), denominator.into()).unwrap();
                let Some((current, seconds)) = oracle(&model, exact) else {
                    skipped += 1;
                    continue;
                };
                assert_eq!(map.mark_at(position), map.changes()[current].mark());
                if let Some(seconds) = seconds.rational() {
                    assert_eq!(
                        map.elapsed(position),
                        Ok(ElapsedTime::from_seconds(seconds))
                    );
                }
                for hertz in rates {
                    let Some(expected) = seconds.frame(hertz) else {
                        skipped += 1;
                        continue;
                    };
                    assert_eq!(
                        map.frame(position, rate(hertz)),
                        Ok(OutputFrame::new(expected)),
                        "{position} at {hertz} Hz in {map:?}"
                    );
                    compared += 1;
                }
            }
        }
        assert!(compared >= 20_000, "compared {compared}, skipped {skipped}");
    }
}
