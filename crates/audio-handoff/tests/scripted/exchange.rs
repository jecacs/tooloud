//! W1 to W6: what is offered, what plays, and who has a slot.

use librecompose_audio_handoff::{
    AttachError, Capture, Control, EnlistError, Fault, Generation, Given, Gone, Mode, Output,
    Report, Setup, Silence,
};

use crate::stage::{
    Call, Effect, Heard, Plan, SAME_PERIOD, Stage, TICKS, dry, dry_bits, fixture, generation,
};

const T1: u128 = 0x71;
const LATER: Mode = Mode::OnePeriodLater;

/// Generation 1 is attached with plan A, and T1 is armed on inputs 1 and 2.
fn playing(setup: Setup) -> Stage {
    let stage = Stage::new(setup);
    stage.world().attach(Plan::a());
    stage.arm(T1, &[1, 2]);
    stage
}

/// Presents periods of 256 frames until so many were presented, and returns
/// what became of these.
fn until(stage: &mut Stage, periods: u64) -> Vec<Output> {
    let mut outputs = Vec::new();
    while stage.next < 256 * periods {
        outputs.push(play(stage, 256).sound());
    }
    outputs
}

/// Presents one period and lets the consumer read everything.
fn play(stage: &mut Stage, frames: usize) -> Call {
    let call = stage.play(frames);
    stage.world().read_all();
    call
}

/// The block that a generation made for a period, by their numbers.
fn played(number: u32, period: u64) -> Output {
    Output::Played {
        generation: generation(number),
        sequence: period,
    }
}

const MISSED: Output = Output::Silent(Silence::Missed);
const NO_SLOT: Output = Output::Silent(Silence::NoSlot);
const NO_WORKER: Output = Output::Silent(Silence::NoWorker);
const TOO_LONG: Output = Output::Silent(Silence::TooLong);

/// Checks that a call played the dry input from `first` on, times a gain.
fn assert_plays(call: &Call, first: u64, gain: f32) {
    let frames = call.output[0].len();
    assert!(frames > 0);
    for (index, frame) in (first..).take(frames).enumerate() {
        let expected = (gain * dry(1, frame), gain * dry(2, frame));
        assert_eq!(call.at(index), expected, "frame {frame}");
    }
}

/// The first frame of every period that a generation was given, and the frames
/// that passed it by.
fn given(stage: &Stage, number: u32) -> Vec<(u64, u64)> {
    let mut world = stage.world();
    let player = world.player(generation(number));
    let pair = |given: &Given| (given.first, given.passed_by);
    player.given.iter().map(pair).collect()
}

#[test]
fn a_result_plays_up_to_one_reading_before_its_deadline() {
    let mut stage = playing(fixture(SAME_PERIOD));
    stage.world().effects.insert(2, Effect::Takes(127));
    assert_eq!(
        until(&mut stage, 4),
        (0..4).map(|p| played(1, p)).collect::<Vec<_>>()
    );
    assert_eq!((stage.counters().late, stage.counters().missed), (0, 0));

    let mut stage = playing(fixture(SAME_PERIOD));
    stage.world().effects.insert(2, Effect::Takes(128));
    until(&mut stage, 2);
    let call = play(&mut stage, 256);
    assert_eq!(call.sound(), MISSED);
    assert!(call.is_silent());
    // The callback came back at its deadline, half a period after 512.
    assert_eq!(call.returned, 640 * TICKS);
    let next = play(&mut stage, 256);
    assert_eq!(next.sound(), played(1, 3));
    assert_plays(&next, 768, -1.0);
    assert_eq!((stage.counters().late, stage.counters().missed), (1, 1));
    assert_eq!(given(&stage, 1), [(0, 0), (256, 0), (512, 0), (768, 0)]);
}

#[test]
fn one_period_later_a_result_plays_up_to_one_reading_before_the_next_period() {
    let mut stage = playing(fixture(LATER));
    stage.world().effects.insert(2, Effect::Takes(255));
    let outputs = until(&mut stage, 5);
    assert_eq!(
        outputs[1..],
        [played(1, 0), played(1, 1), played(1, 2), played(1, 3)]
    );
    assert_eq!(stage.counters().late, 0);
    let without_a_jump = [(0, 0), (256, 0), (512, 0), (768, 0), (1_024, 0)];
    assert_eq!(given(&stage, 1), without_a_jump);

    let mut stage = playing(fixture(LATER));
    stage.world().effects.insert(2, Effect::Takes(256));
    let outputs = until(&mut stage, 5);
    assert_eq!(
        outputs[1..],
        [played(1, 0), played(1, 1), MISSED, played(1, 3)]
    );
    assert_eq!((stage.counters().late, stage.counters().withdrawn), (1, 0));
    assert_eq!(given(&stage, 1), without_a_jump);
}

#[test]
fn the_callback_waits_for_the_prepared_part_of_each_period() {
    // For 256 frames and for 64, in thousandths of a frame time.
    for (budget_percent, long, short) in [
        (1, 2_560, 640),
        (25, 64_000, 16_000),
        (50, 128_000, 32_000),
        (99, 253_440, 63_360),
    ] {
        let mut stage = playing(fixture(Mode::SamePeriod { budget_percent }));
        stage.world().looking = false;
        let calls = [256, 64].map(|frames| play(&mut stage, frames));
        let returned = calls.map(|call| (call.sound(), call.returned));
        let expected = [(MISSED, long), (MISSED, 256 * TICKS + short)];
        assert_eq!(returned, expected, "{budget_percent} percent");
    }
}

#[test]
fn the_budget_counts_from_before_the_dry_copy() {
    let mut stage = playing(fixture(SAME_PERIOD));
    stage.world().first_look = Some(Box::new(|world| {
        world.read_all();
        assert_eq!(world.heard, [], "the dry input came before the clock");
    }));
    play(&mut stage, 256);
    assert!(stage.world().first_look.is_none());
    assert_eq!(stage.world().heard.len(), 2);
}

#[test]
fn one_period_later_the_callback_never_waits() {
    let mut stage = playing(fixture(LATER));
    stage.world().effects.insert(2, Effect::Hangs);
    for period in 0..6 {
        let call = play(&mut stage, 256);
        assert_eq!(call.returned, 256 * period * TICKS, "period {period}");
    }
}

#[test]
fn one_period_later_a_block_plays_only_into_a_period_of_its_length() {
    let mut stage = playing(fixture(LATER));
    let spoiled = Effect::Spoils {
        output: 0,
        frame: 0,
        bits: 0x7F80_0000,
    };
    // Nobody looks into a block of another length.
    stage.world().effects.insert(1, spoiled);
    let calls = [256, 256, 128, 128, 256, 256].map(|frames| play(&mut stage, frames));
    let other_length = Output::Silent(Silence::OtherLength);
    assert_eq!(
        calls.each_ref().map(Call::sound),
        [
            Output::Silent(Silence::Priming),
            played(1, 0),
            other_length,
            played(1, 2),
            other_length,
            played(1, 4),
        ]
    );
    assert_plays(&calls[3], 512, -1.0);
    assert_plays(&calls[5], 768, -1.0);
    assert!(calls[2].is_silent() && calls[4].is_silent());
    assert_eq!(
        given(&stage, 1),
        [(0, 0), (256, 0), (512, 0), (640, 0), (768, 0), (1_024, 0)]
    );
    assert_eq!(
        (stage.counters().other_length, stage.counters().not_finite),
        (2, 0)
    );
}

#[test]
fn a_worker_finds_its_place_in_the_plan_by_the_frames_it_is_given() {
    let plan = || Plan(vec![(0, -1.0), (900, -3.0)]);
    let mut stage = Stage::new(fixture(SAME_PERIOD));
    stage.world().attach(plan());
    until(&mut stage, 3);
    let call = play(&mut stage, 256);
    assert_eq!(call.sound(), played(1, 3));
    assert_eq!(call.at(899 - 768), (-7_193.0, -7_194.0));
    assert_eq!(call.at(900 - 768), (-21_603.0, -21_606.0));

    let mut stage = Stage::new(fixture(SAME_PERIOD));
    stage.world().attach(plan());
    until(&mut stage, 3);
    let call = stage.play_at(2_048, 256);
    assert_eq!(call.sound(), played(1, 3));
    assert_eq!(call.at(0), (-49_155.0, -49_158.0));
    assert_eq!(given(&stage, 1)[3], (2_048, 1_280));
}

#[test]
fn a_worker_learns_a_frame_number_of_any_size() {
    let mut stage = playing(fixture(SAME_PERIOD));
    // Days at 48 kHz, on both sides of what 32 bits hold.
    let far = [4_294_967_040, 4_294_967_296, 9_000_000_000];
    for first in far {
        stage.play_at(first, 256);
    }
    let expected = [(far[0], 0), (far[1], 0), (far[2], 4_705_032_448)];
    assert_eq!(given(&stage, 1), expected);
}

#[test]
fn every_output_of_the_device_plays() {
    for mode in [SAME_PERIOD, LATER] {
        let mut stage = playing(Setup {
            outputs: 5,
            ..fixture(mode)
        });
        play(&mut stage, 256);
        let call = play(&mut stage, 256);
        let first = if mode == LATER { 0 } else { 256 };
        for (output, input) in call.output.iter().zip(1..) {
            let expected: Vec<f32> = (first..first + 256).map(|at| -dry(input, at)).collect();
            assert_eq!(*output, expected, "{mode:?}, output {input}");
        }
        assert_eq!(call.output.len(), 5);
    }
}

#[test]
fn a_block_does_not_play_once_its_worker_is_detached() {
    for successor in [false, true] {
        let mut stage = playing(fixture(SAME_PERIOD));
        until(&mut stage, 5);
        // The callback waits for the result, which comes at 1,344.
        stage.world().cue(1_300, move |world| {
            world.control(Control::detach);
            if successor {
                world.attach(Plan::b());
            }
        });
        let call = play(&mut stage, 256);
        assert_eq!(call.sound(), MISSED);
        assert!(call.is_silent());
        let counters = stage.counters();
        assert_eq!((counters.stale, counters.late), (1, 0));
        let next = play(&mut stage, 256);
        if successor {
            assert_eq!(next.sound(), played(2, 6));
            assert_plays(&next, 1_536, 2.0);
        } else {
            assert_eq!(next.sound(), NO_WORKER);
        }
    }
}

#[test]
fn one_period_later_a_block_does_not_play_once_its_worker_is_detached() {
    for successor in [false, true] {
        let mut stage = playing(fixture(LATER));
        until(&mut stage, 6);
        // The result of period 5 is ready since 1,344, and period 6 is to play
        // it at 1,536.
        stage.world().cue(1_500, move |world| {
            world.control(Control::detach);
            if successor {
                world.attach(Plan::b());
            }
        });
        let call = play(&mut stage, 256);
        assert_eq!(call.sound(), MISSED);
        assert!(call.is_silent());
        let counters = stage.counters();
        assert_eq!((counters.stale, counters.late), (1, 0));
        let next = play(&mut stage, 256);
        if successor {
            assert_eq!(next.sound(), played(2, 6));
            assert_plays(&next, 1_536, 2.0);
        } else {
            assert_eq!(next.sound(), NO_WORKER);
        }
    }
}

#[test]
fn a_detachment_after_the_block_was_taken_changes_nothing() {
    let mut stage = playing(fixture(SAME_PERIOD));
    until(&mut stage, 5);
    let call = play(&mut stage, 256);
    stage.control(Control::detach);
    assert_eq!(call.sound(), played(1, 5));
    assert_plays(&call, 1_280, -1.0);
    assert_eq!(play(&mut stage, 256).sound(), NO_WORKER);
    let counters = stage.counters();
    assert_eq!((counters.stale, counters.late, counters.played), (0, 0, 6));
}

#[test]
fn a_late_result_of_a_detached_worker_is_stale() {
    for mode in [SAME_PERIOD, LATER] {
        let mut stage = playing(fixture(mode));
        stage.world().effects.insert(5, Effect::Takes(300));
        until(&mut stage, 6);
        stage.control(Control::detach);
        until(&mut stage, 8);
        let counters = stage.counters();
        assert_eq!((counters.stale, counters.late), (1, 0), "{mode:?}");
    }
}

#[test]
fn a_block_with_one_sample_that_is_not_finite_does_not_play() {
    for mode in [SAME_PERIOD, LATER] {
        let mut stage = playing(fixture(mode));
        let places = [(0, 0), (1, 0), (0, 255), (1, 255)];
        let patterns = [0x7FC0_0001, 0x7FA0_0000, 0x7F80_0000, 0xFF80_0000];
        let every = patterns
            .iter()
            .flat_map(|bits| places.map(|place| (place, *bits)));
        for (period, ((output, frame), bits)) in (0..).zip(every) {
            let spoils = Effect::Spoils {
                output,
                frame,
                bits,
            };
            stage.world().effects.insert(period, spoils);
        }
        let mut calls: Vec<Call> = (0..17).map(|_| play(&mut stage, 256)).collect();
        if mode == LATER {
            calls.remove(0);
        } else {
            calls.pop();
        }
        for (period, call) in calls.iter().enumerate() {
            let expected = Output::Silent(Silence::NotFinite);
            assert_eq!(call.sound(), expected, "{mode:?}, period {period}");
            assert!(call.is_silent());
        }
        assert_eq!(stage.counters().not_finite, 16);
    }
}

#[test]
fn a_negative_zero_and_the_smallest_number_of_a_block_play_unchanged() {
    let mut stage = playing(fixture(SAME_PERIOD));
    for (period, bits) in [(0, 0x8000_0000), (1, 0x0000_0001)] {
        let effect = Effect::Spoils {
            output: 1,
            frame: 255,
            bits,
        };
        stage.world().effects.insert(period, effect);
        let call = play(&mut stage, 256);
        assert_eq!(call.sound(), played(1, period));
        assert_eq!(call.output[1][255].to_bits(), bits);
    }
}

#[test]
fn a_period_longer_than_a_slot_is_recorded_and_not_offered() {
    let mut stage = playing(Setup {
        queue_frames: 4_096,
        ..fixture(SAME_PERIOD)
    });
    let outcome = |call: &Call| (call.period().first, call.period().capture, call.sound());
    let admitted = Capture::Admitted;
    assert_eq!(outcome(&stage.play(256)), (0, admitted, played(1, 0)));
    assert_eq!(outcome(&stage.play(600)), (256, admitted, TOO_LONG));
    let empty = stage.play(0);
    assert_eq!(empty.report, Report::Empty);
    assert_eq!(outcome(&stage.play(256)), (856, admitted, played(1, 2)));
    let huge = stage.play(5_000);
    assert_eq!(outcome(&huge), (1_112, Capture::Full, TOO_LONG));
    assert!(huge.is_silent());
    assert_eq!(outcome(&stage.play(256)), (6_112, admitted, played(1, 4)));
    assert_eq!(given(&stage, 1), [(0, 0), (856, 600), (6_112, 5_000)]);

    // The queue holds 1,368 frames, which the consumer reads only now.
    stage.world().read_all();
    let frames = |frames: std::ops::Range<u64>| Heard::Frames {
        first: frames.start,
        bits: dry_bits(&[1, 2], frames),
    };
    let gap = Heard::Gap {
        first: 1_112,
        frames: 5_000,
    };
    assert_eq!(
        stage.world().heard[1..],
        [frames(0..1_112), gap, frames(6_112..6_368)]
    );
    assert_eq!(stage.counters().admitted_frames, 1_368);
}

#[test]
fn calls_that_are_no_periods_leave_a_waiting_result_as_it_was() {
    let mut stage = playing(fixture(LATER));
    play(&mut stage, 256);
    // The result of period 0 waits for the next period.
    let samples = |frames| (vec![vec![1.0; frames]; 6], vec![vec![1.0; frames]; 2]);
    let (input, output) = samples(0);
    let empty = stage.call(256, 0, input, output);
    assert_eq!((empty.report, empty.is_silent()), (Report::Empty, true));
    let (input, output) = samples(256);
    let behind = stage.call(255, 256, input.clone(), output.clone());
    assert_eq!(behind.report, Report::Refused(Fault::Position));
    assert!(behind.is_silent());
    let short = stage.call(256, 255, input, output);
    assert_eq!(short.report, Report::Refused(Fault::Buffers));
    assert!(short.is_silent());
    let next = play(&mut stage, 256);
    assert_eq!(next.sound(), played(1, 0));
    assert_plays(&next, 0, -1.0);
    assert_eq!(given(&stage, 1), [(0, 0), (256, 0)]);
}

#[test]
fn frames_that_the_device_lost_are_a_jump_for_the_worker() {
    let mut stage = playing(fixture(SAME_PERIOD));
    until(&mut stage, 10);
    let call = stage.play_at(4_736, 256);
    assert_eq!(call.sound(), played(1, 10));
    assert_plays(&call, 4_736, -1.0);
    assert_eq!(given(&stage, 1)[10], (4_736, 2_176));
}

/// Periods of 64 frames whose deadline is 32 frame times after their start.
/// Generation 1 is dead at the start of period 3 or dies soon after, and
/// generation 2 is ready 10 frame times into it.
fn replacement_within_a_budget(mode: Mode, holds_the_period: bool) -> (Stage, Vec<Call>) {
    let mut stage = playing(Setup {
        slot_frames: 64,
        ..fixture(mode)
    });
    for period in 0..8 {
        stage.world().effects.insert(period, Effect::Takes(8));
    }
    let mut calls: Vec<Call> = (0..3).map(|_| play(&mut stage, 64)).collect();
    if holds_the_period {
        stage.world().effects.insert(3, Effect::Dies(4));
    } else {
        stage.world().cue(191, |world| world.kill(generation(1)));
    }
    stage
        .world()
        .cue(192 + 6, |world| world.bury(generation(1)));
    stage.world().cue(192 + 10, |world| {
        world.attach(Plan::b());
    });
    calls.extend((3..8).map(|_| play(&mut stage, 64)));
    (stage, calls)
}

#[test]
fn a_new_worker_never_answers_the_offer_of_its_predecessor() {
    for holds_the_period in [true, false] {
        let (stage, calls) = replacement_within_a_budget(SAME_PERIOD, holds_the_period);
        let sounds: Vec<Output> = calls.iter().map(Call::sound).collect();
        let ours = (4..8).map(|period| played(2, period));
        let before = (0..3).map(|period| played(1, period));
        let expected: Vec<Output> = before.chain([MISSED]).chain(ours).collect();
        assert_eq!(sounds, expected);
        assert!(calls[3].is_silent());
        assert_plays(&calls[4], 256, 2.0);
        assert_plays(&calls[5], 320, 2.0);
        assert_eq!(given(&stage, 2)[0], (256, 0));
        let counters = stage.counters();
        let expected = if holds_the_period { (1, 0) } else { (0, 1) };
        assert_eq!((counters.reclaimed, counters.withdrawn), expected);
    }
}

#[test]
fn one_period_later_a_new_worker_never_answers_the_offer_of_its_predecessor() {
    for holds_the_period in [true, false] {
        let (stage, calls) = replacement_within_a_budget(LATER, holds_the_period);
        let sounds: Vec<Output> = calls.iter().map(Call::sound).collect();
        let ours = (4..7).map(|period| played(2, period));
        let before = (0..3).map(|period| played(1, period));
        let expected: Vec<Output> = before.chain([MISSED]).chain(ours).collect();
        assert_eq!(sounds[1..], expected);
        assert!(calls[4].is_silent());
        assert_plays(&calls[5], 256, 2.0);
        assert_eq!(given(&stage, 2)[0], (256, 0));
    }
}

#[test]
fn a_hung_thread_keeps_its_slot_for_good() {
    let mut stage = playing(fixture(SAME_PERIOD));
    stage.world().effects.insert(2, Effect::Hangs);
    stage.world().effects.insert(7, Effect::Hangs);
    let mut outputs = until(&mut stage, 5);
    stage.control(Control::detach);
    stage.world().attach(Plan::b());
    outputs.extend(until(&mut stage, 10));
    stage.control(Control::detach);
    stage.world().attach(Plan::a());
    outputs.extend(until(&mut stage, 13));
    assert_eq!(
        outputs,
        [
            played(1, 0),
            played(1, 1),
            MISSED,
            MISSED,
            MISSED,
            played(2, 5),
            played(2, 6),
            MISSED,
            NO_SLOT,
            NO_SLOT,
            NO_SLOT,
            NO_SLOT,
            NO_SLOT,
        ]
    );
    assert_eq!(stage.counters().reclaimed, 0);
    // The take has all 13 periods.
    let frames = Heard::Frames {
        first: 0,
        bits: dry_bits(&[1, 2], 0..3_328),
    };
    assert_eq!(stage.world().heard[1..], [frames]);
}

#[test]
fn every_slot_is_offered_and_comes_back() {
    for slots in [2, 3, 64] {
        let mut stage = playing(Setup {
            slots: slots as usize,
            ..fixture(SAME_PERIOD)
        });
        // One worker after the other takes one period, and all of them come
        // back 10 frame times into period `slots` + 1.
        for period in 0..slots {
            let time = 256 * (slots + 1 - period) + 10;
            stage.world().effects.insert(period, Effect::Takes(time));
            assert_eq!(play(&mut stage, 256).sound(), MISSED, "{slots} slots");
            if period + 1 < slots {
                stage.world().attach(Plan::a());
            }
        }
        assert_eq!(play(&mut stage, 256).sound(), NO_SLOT);
        assert_eq!(play(&mut stage, 256).sound(), NO_SLOT);
        let call = play(&mut stage, 256);
        assert_eq!(call.sound(), played(slots as u32, slots + 2));
        let counters = stage.counters();
        assert_eq!((counters.late, counters.stale), (1, slots - 1));
    }
}

#[test]
fn a_slot_of_a_dead_worker_is_used_again_only_with_proof() {
    for mode in [SAME_PERIOD, LATER] {
        let mut stage = playing(fixture(mode));
        stage.world().effects.insert(1, Effect::Dies(1));
        stage.world().effects.insert(3, Effect::Dies(1));
        until(&mut stage, 3);
        stage.control(Control::detach);
        stage.world().attach(Plan::b());
        // Both workers are dead, and nobody has the proof.
        let outputs = until(&mut stage, 9);
        assert_eq!(outputs[3..], [NO_SLOT; 3], "{mode:?}");
        let mut slots = stage.counters().offered;
        assert_eq!(play(&mut stage, 256).sound(), NO_SLOT);
        assert_eq!(stage.counters().offered, slots);

        // The proof for one of them frees one slot, for a new generation.
        stage.world().bury(generation(1));
        stage.control(Control::detach);
        stage.world().attach(Plan::a());
        play(&mut stage, 256);
        play(&mut stage, 256);
        slots += 2;
        assert_eq!(stage.counters().offered, slots);
        assert_eq!(stage.counters().reclaimed, 1);
        assert!(matches!(
            play(&mut stage, 256).sound(),
            Output::Played { generation, .. } if generation.get() == 3
        ));
    }
}

#[test]
fn a_result_counts_even_if_its_worker_is_proven_to_be_gone_by_then() {
    for mode in [SAME_PERIOD, LATER] {
        let mut stage = playing(fixture(mode));
        // The worker gives period 0 back late, takes period 1 and ends.
        stage.world().effects.insert(0, Effect::Takes(300));
        stage.world().cue(301, |world| world.bury(generation(1)));
        until(&mut stage, 3);
        let counters = stage.counters();
        assert_eq!((counters.stale, counters.reclaimed), (1, 1), "{mode:?}");
    }
}

#[test]
fn the_first_reason_against_an_offer_is_reported() {
    let mut stage = playing(fixture(SAME_PERIOD));
    stage.world().effects.insert(0, Effect::Hangs);
    stage.world().effects.insert(1, Effect::Hangs);
    play(&mut stage, 256);
    stage.control(Control::detach);
    stage.world().attach(Plan::b());
    play(&mut stage, 256);
    // Two hung threads hold both slots.
    assert_eq!(play(&mut stage, 300).sound(), TOO_LONG);
    assert_eq!(play(&mut stage, 256).sound(), NO_SLOT);
    stage.control(Control::detach);
    assert_eq!(play(&mut stage, 300).sound(), NO_WORKER);
    assert_eq!(play(&mut stage, 256).sound(), NO_WORKER);
    let counters = stage.counters();
    assert_eq!((counters.missed, counters.too_long), (2, 1));
    assert_eq!((counters.no_slot, counters.no_worker), (1, 2));
}

#[test]
fn one_period_later_a_period_reports_why_the_one_before_was_not_offered() {
    let mut stage = Stage::new(fixture(LATER));
    let mut sounds = vec![play(&mut stage, 256).sound()];
    stage.world().attach(Plan::a());
    for frames in [256, 300, 256, 256] {
        sounds.push(play(&mut stage, frames).sound());
    }
    assert_eq!(
        sounds,
        [
            Output::Silent(Silence::Priming),
            NO_WORKER,
            // The block of period 1 has 256 frames and period 2 has 300.
            Output::Silent(Silence::OtherLength),
            TOO_LONG,
            played(1, 3),
        ]
    );
}

#[test]
fn a_generation_is_attached_once_and_reclaimed_once() {
    let stage = Stage::new(fixture(SAME_PERIOD));
    let first = stage.world().attach(Plan::a());
    let second = stage.world().enlist(Plan::b());
    assert_eq!((first.get(), second.get()), (1, 2));
    let attach = |generation| {
        let enlistment = stage.world().player(generation).enlistment.clone();
        stage.control(move |control| control.attach(&enlistment))
    };
    assert_eq!(attach(first), Err(AttachError));
    assert_eq!(stage.control(Control::detach), Some(first));
    assert_eq!(attach(first), Err(AttachError));

    // The second one is gone before anybody attached it.
    stage.world().bury(second);
    assert_eq!(attach(second), Err(AttachError));
    let enlistment = stage.world().player(second).enlistment.clone();
    assert!(!stage.control(move |control| control.reclaim(Gone::vouched(enlistment))));
    assert_eq!(stage.world().enlist(Plan::a()).get(), 3);
}

#[test]
fn a_worker_that_is_reclaimed_while_attached_is_detached() {
    let mut stage = playing(fixture(SAME_PERIOD));
    until(&mut stage, 2);
    let first = stage.world().attach(Plan::b());
    stage.world().bury(first);
    assert_eq!(stage.control(Control::detach), None);
    assert_eq!(play(&mut stage, 256).sound(), NO_WORKER);
}

#[test]
fn the_end_of_a_replaced_worker_leaves_its_successor_attached() {
    let mut stage = playing(fixture(SAME_PERIOD));
    until(&mut stage, 2);
    let second = stage.world().attach(Plan::b());
    stage.world().bury(generation(1));
    assert_eq!(play(&mut stage, 256).sound(), played(2, 2));
    assert_eq!(stage.control(Control::detach), Some(second));
}

#[test]
fn so_many_workers_may_be_alive_and_no_more() {
    let stage = Stage::new(fixture(SAME_PERIOD));
    let workers: Vec<_> = (0..64).map(|_| stage.world().enlist(Plan::a())).collect();
    let refused = stage.control(Control::enlist);
    assert_eq!(refused.unwrap_err(), EnlistError::TooManyWorkers);
    // One of them is proven to be gone, whichever it is.
    stage.world().bury(workers[40]);
    let next = stage.world().enlist(Plan::a());
    assert!(workers.iter().all(|earlier| *earlier < next));
    let refused = stage.control(Control::enlist);
    assert_eq!(refused.unwrap_err(), EnlistError::TooManyWorkers);
}

#[test]
fn a_worker_stays_gone_after_another_one_got_its_place() {
    let mut stage = playing(fixture(SAME_PERIOD));
    stage.world().effects.insert(0, Effect::Dies(1));
    play(&mut stage, 256);
    stage.world().bury(generation(1));
    // The last of 64 more gets the place that the first one had.
    for _ in 0..64 {
        stage.world().enlist(Plan::a());
    }
    play(&mut stage, 256);
    assert_eq!(stage.counters().reclaimed, 1);
    let reclaim = |number| {
        let enlistment = stage.world().player(generation(number)).enlistment.clone();
        let gone = Gone::vouched(enlistment);
        stage.control(move |control| control.reclaim(gone))
    };
    assert!(!reclaim(1));
    assert!(reclaim(65));
}

#[test]
fn the_number_of_a_generation_has_24_bits() {
    let largest = (1 << 24) - 1;
    for (number, is_one) in [(0, false), (1, true), (largest, true), (largest + 1, false)] {
        let generation = Generation::new(number);
        assert_eq!(generation.map(Generation::get), is_one.then_some(number));
    }
}
