//! The take through a failing effect, in both modes.

use librecompose_audio_handoff::{Capture, End, Mode, Output, Silence, TakeId};

use crate::script::{Run, TAKE, run};
use crate::seat::Placement;
use crate::stage::{EPOCH, Heard, SAME_PERIOD, dry, dry_bits};

/// What the wet path gave each period.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Fate {
    /// Generation 1, whose plan is A, or generation 2, whose plan is B.
    Played(u32),
    Silent(Silence),
}

fn fates(run: &Run) -> Vec<Fate> {
    let fate = |call: &crate::stage::Call| match call.sound() {
        Output::Played { generation, .. } => Fate::Played(generation.get()),
        Output::Silent(silence) => Fate::Silent(silence),
    };
    run.calls.iter().map(fate).collect()
}

/// Checks that the periods have the outcomes of the table, each period once.
fn assert_table(run: &Run, table: &[(Fate, &[u64])]) {
    let mut expected = vec![None; 32];
    for (fate, periods) in table {
        for period in *periods {
            let place = &mut expected[*period as usize];
            assert_eq!(*place, None, "period {period} is in the table twice");
            *place = Some(*fate);
        }
    }
    let expected: Vec<Fate> = expected.into_iter().map(Option::unwrap).collect();
    assert_eq!(fates(run), expected);
}

/// Checks both outputs of a period at its first and at its last frame.
fn assert_samples(run: &Run, period: usize, first: (f32, f32), last: (f32, f32)) {
    let call = &run.calls[period];
    assert_eq!((call.at(0), call.at(255)), (first, last), "period {period}");
}

/// Every sample that was played is the plan of its generation on the input of
/// the period it was made for, and everything else is +0.0.
fn assert_blocks(run: &Run, delay: u64) {
    for (period, call) in (0..).zip(&run.calls) {
        let gain = match call.sound() {
            Output::Silent(_) => {
                assert!(call.is_silent(), "period {period}");
                continue;
            }
            Output::Played {
                generation,
                sequence,
            } => {
                assert_eq!(sequence, period - delay);
                if generation.get() == 1 { -1.0 } else { 2.0 }
            }
        };
        for frame in 0..256 {
            let made_from = 256 * (period - delay) + frame;
            let expected = (gain * dry(1, made_from), gain * dry(2, made_from));
            assert_eq!(call.at(frame as usize), expected, "period {period}");
        }
    }
}

/// What the workers were given and what they completed, the same in both modes.
fn assert_workers(run: &Run) {
    let [(given, completed), (given_later, completed_later)] = &run.workers[..] else {
        panic!("two workers played");
    };
    let numbers: Vec<u64> = given.iter().map(|given| given.sequence).collect();
    let expected: Vec<u64> = (0..=14).chain(16..=22).collect();
    assert_eq!(numbers, expected);
    assert_eq!(completed.len(), 21);
    assert_eq!(completed[..], expected[..21]);
    let jumps: Vec<_> = given.iter().filter(|given| given.passed_by > 0).collect();
    assert_eq!(jumps.len(), 1);
    assert_eq!((jumps[0].first, jumps[0].passed_by), (4_096, 256));

    let numbers: Vec<u64> = given_later.iter().map(|given| given.sequence).collect();
    assert_eq!(numbers, (25..=31).collect::<Vec<u64>>());
    assert_eq!(*completed_later, numbers);
    assert!(given_later.iter().all(|given| given.passed_by == 0));
    for given in given.iter().chain(given_later) {
        assert_eq!((given.first, given.frames), (256 * given.sequence, 256));
    }
}

/// The take is the same in both modes and without any worker.
fn check_the_take(placement: Placement) {
    let same = run(placement, SAME_PERIOD, true);
    let later = run(placement, Mode::OnePeriodLater, true);
    let without = run(placement, SAME_PERIOD, false);
    let expected = [
        Heard::Began {
            take: TakeId(TAKE),
            epoch: EPOCH,
            rate: 48_000,
            inputs: vec![0, 1],
            first: 1_024,
        },
        Heard::Frames {
            first: 1_024,
            bits: dry_bits(&[1, 2], 1_024..7_680),
        },
        Heard::Ended {
            at: 7_680,
            reason: End::Stopped,
        },
    ];
    for run in [&same, &later, &without] {
        assert_eq!(run.heard, expected);
        assert_eq!(run.counters.admitted_frames, 6_656);
        assert_eq!(run.counters.dropped_frames, 0);
        for (period, call) in (0..).zip(&run.calls) {
            let expected = match period {
                4..30 => Capture::Admitted,
                _ => Capture::NoTake,
            };
            assert_eq!(call.period().capture, expected, "period {period}");
        }
    }
    assert!(without.calls.iter().all(crate::stage::Call::is_silent));
    assert_eq!(without.counters.no_worker, 32);
}

fn check_the_output_of_the_same_period(placement: Placement) {
    let run = run(placement, SAME_PERIOD, true);
    assert_table(
        &run,
        &[
            (
                Fate::Played(1),
                &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 16, 17, 18, 19, 21],
            ),
            (Fate::Played(2), &[25, 26, 27, 28, 29, 30, 31]),
            (Fate::Silent(Silence::Missed), &[10, 14, 15, 22]),
            (Fate::Silent(Silence::NotFinite), &[20]),
            (Fate::Silent(Silence::NoWorker), &[23, 24]),
        ],
    );
    assert_eq!(
        run.silent_stretches(),
        [2_560..2_816, 3_584..4_096, 5_120..5_376, 5_632..6_400]
    );

    let counters = run.counters;
    assert_eq!((counters.periods, counters.played), (32, 25));
    assert_eq!(counters.fallback_frames, 1_792);
    assert_eq!((counters.late, counters.stale), (2, 0));
    assert_eq!(counters.withdrawn, 1);
    assert_eq!(counters.reclaimed, 1);

    assert_samples(&run, 0, (-1.0, -2.0), (-2_041.0, -2_042.0));
    assert_samples(&run, 11, (-22_529.0, -22_530.0), (-24_569.0, -24_570.0));
    assert_samples(&run, 16, (-32_769.0, -32_770.0), (-34_809.0, -34_810.0));
    assert_samples(&run, 25, (102_402.0, 102_404.0), (106_482.0, 106_484.0));
    assert_samples(&run, 31, (126_978.0, 126_980.0), (131_058.0, 131_060.0));
    assert_blocks(&run, 0);
    assert_workers(&run);
}

fn check_the_output_one_period_later(placement: Placement) {
    let run = run(placement, Mode::OnePeriodLater, true);
    assert_table(
        &run,
        &[
            (
                Fate::Played(1),
                &[
                    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 17, 18, 19, 20, 22,
                ],
            ),
            (Fate::Played(2), &[26, 27, 28, 29, 30, 31]),
            (Fate::Silent(Silence::Priming), &[0]),
            (Fate::Silent(Silence::Missed), &[15, 16, 23]),
            (Fate::Silent(Silence::NotFinite), &[21]),
            (Fate::Silent(Silence::NoWorker), &[24, 25]),
        ],
    );
    assert_eq!(
        run.silent_stretches(),
        [0..256, 3_840..4_352, 5_376..5_632, 5_888..6_656]
    );

    let counters = run.counters;
    assert_eq!((counters.periods, counters.played), (32, 25));
    assert_eq!(counters.fallback_frames, 1_792);
    assert_eq!((counters.late, counters.stale), (1, 0));
    assert_eq!(counters.withdrawn, 1);
    assert_eq!(counters.reclaimed, 1);

    assert_samples(&run, 1, (-1.0, -2.0), (-2_041.0, -2_042.0));
    assert_samples(&run, 11, (-20_481.0, -20_482.0), (-22_521.0, -22_522.0));
    assert_samples(&run, 17, (-32_769.0, -32_770.0), (-34_809.0, -34_810.0));
    assert_samples(&run, 26, (102_402.0, 102_404.0), (106_482.0, 106_484.0));
    assert_samples(&run, 31, (122_882.0, 122_884.0), (126_962.0, 126_964.0));
    assert_blocks(&run, 1);
    // The worker completed period 31, and the device stopped before it.
    assert_workers(&run);
}

#[test]
fn the_take_is_whole_whatever_the_effect_does() {
    check_the_take(Placement::OneThread);
}

#[test]
fn in_the_same_period_the_monitor_is_silent_exactly_where_the_table_says() {
    check_the_output_of_the_same_period(Placement::OneThread);
}

#[test]
fn one_period_later_the_monitor_is_silent_exactly_where_the_table_says() {
    check_the_output_one_period_later(Placement::OneThread);
}

#[test]
fn on_threads_the_take_is_whole_whatever_the_effect_does() {
    check_the_take(Placement::Threads);
}

#[test]
fn on_threads_the_monitor_of_the_same_period_is_silent_where_the_table_says() {
    check_the_output_of_the_same_period(Placement::Threads);
}

#[test]
fn on_threads_the_monitor_one_period_later_is_silent_where_the_table_says() {
    check_the_output_one_period_later(Placement::Threads);
}
