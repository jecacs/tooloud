//! Public checks against independently derived recurring frame vectors.

use std::cmp::Ordering::{Equal, Greater, Less};

use librecompose_project_core::{
    ElapsedTime, FrameProjection, FrameProjectionError, OutputFrame, PerformancePosition, Rational,
    RecurringFrames, RecurringPoint, SampleRate, TempoChange, TempoMap, TempoMark,
};

const K: u64 = (1 << 52) - 1;

fn ratio(numerator: i64, denominator: u64) -> Rational {
    Rational::new(numerator, denominator).unwrap()
}

fn seconds(numerator: i64, denominator: u64) -> ElapsedTime {
    ElapsedTime::from_seconds(ratio(numerator, denominator))
}

fn quarter(value: i64) -> PerformancePosition {
    PerformancePosition::new(ratio(value, 1))
}

fn map(changes: &[(i64, i64)]) -> TempoMap {
    TempoMap::new(changes.iter().map(|&(at, tempo)| {
        TempoChange::new(quarter(at), TempoMark::quarter(ratio(tempo, 1)).unwrap())
    }))
    .unwrap()
}

fn projection(rate: u32, numerator: i64, denominator: u64) -> FrameProjection {
    FrameProjection::new(
        SampleRate::new(rate).unwrap(),
        ratio(numerator, denominator),
    )
    .unwrap()
}

fn on_pass(looping: &RecurringFrames, point: &RecurringPoint<'_>, k: u64) -> i128 {
    let (whole, increment, denominator) = looping.period();
    let k = i128::from(k);
    i128::from(point.frame().get())
        + k * i128::from(whole)
        + (k * i128::from(increment) + i128::from(point.offset())) / i128::from(denominator)
}

#[test]
fn stepped_tempos_round_each_wrap_with_the_same_nonzero_score_origin() {
    let tempo = map(&[(0, 137), (3, 113), (4, 131), (5, 120)]);
    let from = tempo.elapsed(quarter(3)).unwrap();
    let to = tempo.elapsed(quarter(7)).unwrap();
    // Python Fraction vectors: floor(o + 100*p + 1/2) - floor(o + 1/2)
    // with o = 180/137 seconds and p = 60/113 + 60/131 + 1 seconds.
    let at_wrap_100 = [
        (
            32_000,
            [
                25_459_056, 12_729_527, 10_607_940, 9_092_519, 7_955_955, 7_071_960, 6_364_764,
            ],
        ),
        (
            32_001,
            [
                25_459_852, 12_729_926, 10_608_272, 9_092_804, 7_956_204, 7_072_181, 6_364_963,
            ],
        ),
        (
            44_100,
            [
                35_085_761, 17_542_881, 14_619_067, 12_530_629, 10_964_300, 9_746_044, 8_771_440,
            ],
        ),
        (
            48_000,
            [
                38_188_583, 19_094_292, 15_911_910, 13_638_780, 11_933_932, 10_607_940, 9_547_146,
            ],
        ),
        (
            192_000,
            [
                152_754_334,
                76_377_166,
                63_647_639,
                54_555_120,
                47_735_730,
                42_431_759,
                38_188_583,
            ],
        ),
    ];
    for (rate, expected) in at_wrap_100 {
        for (speed, expected) in [25, 50, 60, 70, 80, 90, 100].into_iter().zip(expected) {
            let projector = projection(rate, 100, speed);
            let looping = projector.recurring(&from, &to).unwrap();
            let first = looping.point(&from).unwrap();
            let end = looping.point(&to).unwrap();
            let origin = i128::from(first.frame().get());
            assert_eq!(on_pass(&looping, &first, 100) - origin, expected);
            assert_eq!(on_pass(&looping, &end, 99) - origin, expected);
            assert_eq!(first.frame(), projector.frame(&from).unwrap());
            assert_eq!(end.frame(), projector.frame(&to).unwrap());
            if speed == 100 {
                let same_rate = SampleRate::new(rate).unwrap();
                assert_eq!(first.frame(), from.to_frame(same_rate).unwrap());
                assert_eq!(end.frame(), to.to_frame(same_rate).unwrap());
            }
        }
    }
    for (rate, expected) in [
        (44_100, [0, 125_306, 250_612, 375_919]),
        (48_000, [0, 136_388, 272_775, 409_163]),
    ] {
        let looping = projection(rate, 100, 70).recurring(&from, &to).unwrap();
        let start = looping.point(&from).unwrap();
        let origin = i128::from(start.frame().get());
        assert_eq!(
            [0, 1, 2, 3].map(|k| on_pass(&looping, &start, k) - origin),
            expected
        );
    }
}

#[test]
fn integral_period_and_score_origin_half_ties() {
    let linear = projection(1, 1, 1);
    let looping = linear.recurring(&seconds(1, 2), &seconds(9, 2)).unwrap();
    assert_eq!(looping.period(), (4, 0, 1));
    for (input, expected) in [(49, 0), (50, 1), (51, 1), (449, 4), (450, 5), (451, 5)] {
        let elapsed = seconds(input, 100);
        let point = looping.point(&elapsed).unwrap();
        assert_eq!(point.frame(), OutputFrame::new(expected));
        assert_eq!(point.frame(), linear.frame(&elapsed).unwrap());
        assert_eq!(point.offset(), 0);
        assert_eq!(on_pass(&looping, &point, 3), i128::from(expected + 12));
    }
    assert_eq!(
        projection(32_001, i64::MAX, u64::MAX)
            .frame(&seconds(1, 1))
            .unwrap()
            .get(),
        16_000
    );
}

#[test]
fn a_two_frame_hold_can_lose_a_frame_and_integer_shifts_keep_its_phase() {
    let looping = projection(1, 1, 1)
        .recurring(&seconds(0, 1), &seconds(28, 5))
        .unwrap();
    let attack = looping.point(&seconds(0, 1)).unwrap();
    let release = looping.point(&seconds(8, 5)).unwrap();
    let later_attack = attack.clone().checked_shift(2).unwrap();
    assert_eq!(release.frame().get(), 2);
    assert_eq!(release.compare_phase(&attack), Some(Less));
    assert_eq!(release.compare(&attack), Some(Greater));
    assert_eq!(release.compare(&later_attack), Some(Less));
    assert_eq!(attack.compare_phase(&later_attack), Some(Equal));
    assert_eq!(attack.offset(), later_attack.offset());
    let widths =
        [0, 1, 2, 3, 4].map(|k| on_pass(&looping, &release, k) - on_pass(&looping, &attack, k));
    assert_eq!(widths, [2, 1, 2, 1, 2]);
    let different = projection(1, 1, 1)
        .recurring(&seconds(0, 1), &seconds(28, 5))
        .unwrap();
    let different_attack = different.point(&seconds(0, 1)).unwrap();
    assert_eq!(attack.compare(&different_attack), None);
    assert_eq!(attack.compare_phase(&different_attack), None);
}

#[test]
fn a_five_tempo_period_keeps_its_more_than_32_bit_denominator() {
    let tempo = map(&[(0, 137), (3, 101), (4, 103), (5, 107), (6, 109), (7, 113)]);
    let a = tempo.elapsed(quarter(3)).unwrap();
    let b = tempo.elapsed(quarter(8)).unwrap();
    let recurring = projection(44_100, 1, 1).recurring(&a, &b).unwrap();
    assert_eq!(recurring.period().2, 13_710_311_357);
    let point = recurring.point(&a).unwrap();
    assert_eq!(
        [0, 1, 2, 100, 123_456_789, K - 1]
            .map(|k| { on_pass(&recurring, &point, k) - i128::from(point.frame().get()) }),
        [
            0,
            124_307,
            248_615,
            12_430_747,
            15_346_601_183_097,
            559_831_078_788_220_374_126
        ],
    );
}

#[test]
fn periods_on_either_side_of_the_clock_horizon_match_exact_sums() {
    let scale = projection(1, 1, 1);
    for q in [K - 1, K, K + 1, 3 * K + 1] {
        for direction in [-1, 1] {
            let q = i128::from(q);
            let p = 3 * q + direction;
            let from = seconds(0, 1);
            let to = seconds(p.try_into().unwrap(), q.try_into().unwrap());
            let recurring = scale.recurring(&from, &to).unwrap();
            let (_, increment, denominator) = recurring.period();
            if q <= i128::from(K) {
                assert_eq!(i128::from(denominator), q);
            } else {
                assert!(K < denominator && denominator <= 2 * K);
            }
            for k in [0, 1, 2, K - 2, K - 1] {
                for numerator in [0, 1, q / 2 - 1, q / 2, q, p, p + 1] {
                    let elapsed = seconds(numerator.try_into().unwrap(), q.try_into().unwrap());
                    let point = recurring.point(&elapsed).unwrap();
                    let independently_rounded = (2 * (numerator + i128::from(k) * p) + q) / (2 * q);
                    assert_eq!(
                        on_pass(&recurring, &point, k),
                        independently_rounded,
                        "q={q} direction={direction} k={k} numerator={numerator}"
                    );
                }
            }
            let first = recurring.point(&from).unwrap();
            let end = recurring.point(&to).unwrap();
            assert_eq!((first.offset() + increment) % denominator, end.offset());
        }
    }
}

#[test]
fn a_compact_collision_preserves_exact_order_and_the_displaced_end_token() {
    let q = 3 * K + 1;
    let a = seconds(3, 1);
    let b = seconds((5 * q + 1).try_into().unwrap(), q);
    let looping = projection(1, 1, 1).recurring(&a, &b).unwrap();
    let start = looping.point(&a).unwrap();
    let before = looping
        .point(&seconds((3 * q - 1).try_into().unwrap(), q))
        .unwrap();
    let end = looping.point(&b).unwrap();
    assert_eq!(start.frame(), before.frame());
    assert_eq!(start.offset(), before.offset());
    assert_eq!(before.compare(&start), Some(Less));
    assert_eq!(before.compare_phase(&start), Some(Less));
    assert_eq!(start.offset(), 0);
    assert_eq!(end.offset(), 1);
    assert_eq!(on_pass(&looping, &end, K - 1), on_pass(&looping, &start, K));
}

#[test]
fn invalid_inputs_and_output_overflow_fail_explicitly() {
    let rate = SampleRate::new(1).unwrap();
    for duration in [ratio(0, 1), ratio(-1, 1)] {
        assert_eq!(
            FrameProjection::new(rate, duration).unwrap_err(),
            FrameProjectionError::NonPositiveScale
        );
    }
    let linear = projection(1, 1, 1);
    let zero = seconds(0, 1);
    let one = seconds(1, 1);
    assert_eq!(
        linear.frame(&seconds(-1, 3)),
        Err(FrameProjectionError::NegativeElapsed)
    );
    assert_eq!(
        linear.recurring(&one, &zero).unwrap_err(),
        FrameProjectionError::EmptyPeriod
    );
    assert_eq!(
        linear.recurring(&one, &one).unwrap_err(),
        FrameProjectionError::EmptyPeriod
    );
    assert_eq!(
        linear.recurring(&zero, &seconds(9, 10)).unwrap_err(),
        FrameProjectionError::CollapsedPeriod
    );
    let max = seconds(i64::MAX, 1);
    assert_eq!(linear.frame(&max).unwrap().get(), i64::MAX);
    let recurring = linear.recurring(&zero, &one).unwrap();
    assert_eq!(
        recurring.point(&max).unwrap().checked_shift(1).unwrap_err(),
        FrameProjectionError::FrameOutOfRange
    );
    assert_eq!(
        recurring
            .point(&zero)
            .unwrap()
            .checked_shift(i64::MIN)
            .unwrap()
            .checked_shift(-1)
            .unwrap_err(),
        FrameProjectionError::FrameOutOfRange
    );
    let fast = projection(u32::MAX, i64::MAX, 1);
    assert_eq!(fast.frame(&max), Err(FrameProjectionError::FrameOutOfRange));
    assert_eq!(
        fast.recurring(&zero, &max).unwrap_err(),
        FrameProjectionError::FrameOutOfRange
    );
}
