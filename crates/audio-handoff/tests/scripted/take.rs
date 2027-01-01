//! D1 to D6: what a take receives, whatever happens around it.

use std::sync::Arc;

use librecompose_audio_handoff::{
    ArmError, Capture, Captured, Control, Counters, End, Epoch, Fault, Mode, NoTake, Output,
    Polling, Report, Setup, SharedRegion, Silence, Stop, TakeId,
};

use crate::stage::{EPOCH, Heard, Plan, SAME_PERIOD, Stage, dry, dry_bits, fixture};

const T1: u128 = 0x71;
const T2: u128 = 0x72;

fn began(take: u128, inputs: &[usize], first: u64) -> Heard {
    Heard::Began {
        take: TakeId(take),
        epoch: EPOCH,
        rate: 48_000,
        inputs: inputs.to_vec(),
        first,
    }
}

/// Frames of the dry signal in one piece.
fn frames(inputs: &[u64], frames: std::ops::Range<u64>) -> Heard {
    Heard::Frames {
        first: frames.start,
        bits: dry_bits(inputs, frames),
    }
}

fn gap(frames: std::ops::Range<u64>) -> Heard {
    Heard::Gap {
        first: frames.start,
        frames: frames.end - frames.start,
    }
}

fn ended(at: u64, reason: End) -> Heard {
    Heard::Ended { at, reason }
}

/// Generation 1 is attached with plan A, and T1 is armed on inputs 1 and 2.
fn rolling(setup: Setup) -> Stage {
    let stage = Stage::new(setup);
    stage.world().attach(Plan::a());
    stage.arm(T1, &[1, 2]);
    stage
}

fn capture(stage: &mut Stage, frames: usize) -> Capture {
    stage.play(frames).period().capture
}

fn stop(stage: &Stage) -> Stop {
    stage.control(Control::stop).expect("a take is armed")
}

#[test]
fn a_take_is_whole_without_any_worker() {
    let mut stage = Stage::new(fixture(SAME_PERIOD));
    for period in 0..32 {
        match period {
            4 => stage.arm(T1, &[1, 2]),
            30 => assert_eq!(stop(&stage), Stop::Ending),
            _ => {}
        }
        let expected = match period {
            4..30 => Capture::Admitted,
            _ => Capture::NoTake,
        };
        assert_eq!(capture(&mut stage, 256), expected, "period {period}");
        stage.world().read_all();
    }

    let heard = stage.world().heard.clone();
    assert_eq!(
        heard,
        [
            began(T1, &[0, 1], 1_024),
            frames(&[1, 2], 1_024..7_680),
            ended(7_680, End::Stopped),
        ]
    );
    let Heard::Frames { bits, .. } = &heard[1] else {
        unreachable!("compared above");
    };
    let samples: Vec<f32> = bits.iter().map(|bits| f32::from_bits(*bits)).collect();
    assert_eq!(samples.len(), 2 * 6_656);
    assert_eq!(samples[..2], [8_193.0, 8_194.0]);
    assert_eq!(samples[2 * 6_655..], [61_433.0, 61_434.0]);
}

#[test]
fn the_consumer_reads_a_period_while_the_callback_still_waits() {
    let mut stage = rolling(fixture(SAME_PERIOD));
    // Nobody takes the offer, so the callback waits until its deadline at 128.
    stage.world().looking = false;
    stage.world().cue(100, |world| world.read_all());
    let call = stage.play(256);
    assert_eq!(call.sound(), Output::Silent(Silence::Missed));
    assert_eq!(
        stage.world().heard,
        [began(T1, &[0, 1], 0), frames(&[1, 2], 0..256)]
    );
}

#[test]
fn a_full_queue_drops_whole_periods_and_the_gap_can_be_stated() {
    let mut stage = rolling(Setup {
        queue_frames: 1_024,
        ..fixture(SAME_PERIOD)
    });
    for expected in [
        Capture::Admitted,
        Capture::Admitted,
        Capture::Admitted,
        Capture::Admitted,
        Capture::Full,
        Capture::Full,
    ] {
        assert_eq!(capture(&mut stage, 256), expected);
    }
    stage.world().read(256);
    assert_eq!(capture(&mut stage, 256), Capture::Admitted);
    stop(&stage);
    assert_eq!(capture(&mut stage, 256), Capture::NoTake);
    stage.world().read_all();

    assert_eq!(
        stage.world().heard,
        [
            began(T1, &[0, 1], 0),
            frames(&[1, 2], 0..1_024),
            gap(1_024..1_536),
            frames(&[1, 2], 1_536..1_792),
            ended(1_792, End::Stopped),
        ]
    );
    let counters = stage.counters();
    assert_eq!(
        (counters.admitted_frames, counters.dropped_frames),
        (1_280, 512)
    );
}

#[test]
fn a_period_one_frame_over_the_room_is_not_admitted() {
    let mut stage = rolling(Setup {
        queue_frames: 600,
        ..fixture(SAME_PERIOD)
    });
    assert_eq!(capture(&mut stage, 256), Capture::Admitted);
    assert_eq!(capture(&mut stage, 256), Capture::Admitted);
    // 88 frames are left.
    assert_eq!(capture(&mut stage, 89), Capture::Full);
    assert_eq!(capture(&mut stage, 88), Capture::Admitted);
    assert_eq!(capture(&mut stage, 1), Capture::Full);
    stage.world().read(1);
    assert_eq!(capture(&mut stage, 1), Capture::Admitted);
    stage.world().read_all();
    assert_eq!(
        stage.world().heard,
        [
            began(T1, &[0, 1], 0),
            frames(&[1, 2], 0..512),
            gap(512..601),
            frames(&[1, 2], 601..689),
            gap(689..690),
            frames(&[1, 2], 690..691),
        ]
    );
}

#[test]
fn a_gap_at_the_end_is_stated_too() {
    let mut stage = rolling(Setup {
        queue_frames: 256,
        ..fixture(SAME_PERIOD)
    });
    for _ in 0..3 {
        stage.play(256);
    }
    stop(&stage);
    stage.play(256);
    stage.world().read_all();
    assert_eq!(
        stage.world().heard,
        [
            began(T1, &[0, 1], 0),
            frames(&[1, 2], 0..256),
            gap(256..768),
            ended(768, End::Stopped),
        ]
    );
}

#[test]
fn periods_of_any_length_follow_each_other() {
    let mut stage = rolling(Setup {
        slot_frames: 1_024,
        ..fixture(SAME_PERIOD)
    });
    let lengths = [64, 127, 256, 511, 1_024, 17, 128];
    let firsts = [0, 64, 191, 447, 958, 1_982, 1_999];
    for (length, first) in lengths.into_iter().zip(firsts) {
        let period = stage.play(length).period();
        assert_eq!((period.first, period.frames), (first, length));
        assert_eq!(period.capture, Capture::Admitted);
        stage.world().read_all();
    }
    stop(&stage);
    stage.play(256);
    stage.world().read_all();
    assert_eq!(
        stage.world().heard,
        [
            began(T1, &[0, 1], 0),
            frames(&[1, 2], 0..2_127),
            ended(2_127, End::Stopped),
        ]
    );
}

#[test]
fn a_queue_holds_as_many_periods_of_one_frame_as_frames() {
    let mut stage = rolling(Setup {
        queue_frames: 1_024,
        ..fixture(SAME_PERIOD)
    });
    for frame in 0..1_024 {
        assert_eq!(capture(&mut stage, 1), Capture::Admitted, "frame {frame}");
    }
    assert_eq!(capture(&mut stage, 1), Capture::Full);
    stage.world().read_all();
    assert_eq!(stage.world().heard[1..], [frames(&[1, 2], 0..1_024)]);
}

#[test]
fn frames_that_the_device_lost_are_a_gap_and_no_frame_comes_twice() {
    let mut stage = rolling(fixture(SAME_PERIOD));
    for _ in 0..10 {
        stage.play(256);
        stage.world().read_all();
    }
    let jumped = stage.play_at(4_736, 256).period();
    assert_eq!((jumped.first, jumped.lost), (4_736, 2_176));
    assert_eq!(jumped.capture, Capture::Admitted);
    stage.world().read_all();

    let before = stage.counters();
    let back = stage.play_at(4_000, 256);
    assert_eq!(back.report, Report::Refused(Fault::Position));
    assert!(back.is_silent());
    let after = stage.counters();
    assert_eq!(after.refused, before.refused + 1);
    assert_eq!(after.periods, before.periods);
    assert_eq!(stage.control(|control| control.position()), 4_992);

    let next = stage.play_at(4_992, 256).period();
    assert_eq!((next.sequence, next.lost), (jumped.sequence + 1, 0));
    stop(&stage);
    stage.play_at(5_248, 256);
    stage.world().read_all();
    assert_eq!(
        stage.world().heard,
        [
            began(T1, &[0, 1], 0),
            frames(&[1, 2], 0..2_560),
            gap(2_560..4_736),
            frames(&[1, 2], 4_736..5_248),
            ended(5_248, End::Stopped),
        ]
    );
    assert_eq!(stage.counters().lost_frames, 2_176);
}

#[test]
fn an_epoch_starts_at_any_frame() {
    let mut stage = Stage::new(fixture(SAME_PERIOD));
    stage.arm(T1, &[1, 2]);
    // Nobody can tell yet where the device will start.
    assert_eq!(stage.control(|control| control.position()), 0);
    let first = stage.play_at(90_000, 256).period();
    assert_eq!(stage.control(|control| control.position()), 90_256);
    assert_eq!((first.sequence, first.lost), (0, 0));
    stage.world().read_all();
    assert_eq!(
        stage.world().heard,
        [began(T1, &[0, 1], 90_000), frames(&[1, 2], 90_000..90_256)]
    );
}

#[test]
fn the_name_of_a_take_its_epoch_and_its_rate_arrive_whole() {
    let epoch = Epoch(0x89AB_CDEF_0123_4567);
    let take = 0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210;
    let mut stage = Stage::new(Setup {
        epoch,
        rate: 44_100,
        ..fixture(Mode::OnePeriodLater)
    });
    stage.arm(take, &[5]);
    stage.play(256);
    stage.world().read(1);
    let began = Heard::Began {
        take: TakeId(take),
        epoch,
        rate: 44_100,
        inputs: vec![4],
        first: 0,
    };
    assert_eq!(stage.world().heard[0], began);
}

#[test]
fn a_long_backlog_arrives_whole() {
    let mut stage = rolling(fixture(SAME_PERIOD));
    // The queue holds 16,384 frames. Its end lies inside the backlog.
    for _ in 0..47 {
        stage.play(256);
    }
    stage.world().read_all();
    for _ in 47..108 {
        assert_eq!(capture(&mut stage, 256), Capture::Admitted);
    }
    stage.world().read_all();
    assert_eq!(stage.world().heard[1..], [frames(&[1, 2], 0..27_648)]);
}

#[test]
fn each_sparse_read_obeys_both_frame_limits() {
    let setup = fixture(Mode::OnePeriodLater);
    let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
    let mut handoff = setup.prepare(region, Polling::new()).unwrap();
    handoff.control.arm(TakeId(T1), &[4]).unwrap();
    for first in (0..5_120).step_by(256) {
        let selected: [f32; 256] = std::array::from_fn(|offset| dry(5, first + offset as u64));
        let other = [0.0; 256];
        let input = [&other, &other, &other, &other, &selected, &other].map(<[f32; 256]>::as_slice);
        let mut output = [[0.0; 256]; 2];
        let mut output = output.each_mut().map(<[f32; 256]>::as_mut_slice);
        let report = handoff.callback.period(first, 256, &input, &mut output);
        assert!(matches!(report, Report::Period(info) if info.capture == Capture::Admitted));
    }

    let consumer = &mut handoff.consumer;
    assert!(matches!(consumer.read(0), Some(Captured::Began(_))));
    for (limit, expected) in [
        (0, 0..0),
        (1, 0..1),
        (8_192, 1..4_097),
        (1_024, 4_097..5_120),
    ] {
        let reply = consumer.read(limit);
        if expected.is_empty() {
            assert_eq!(reply, None, "a zero limit must leave the backlog untouched");
            continue;
        }
        let Some(Captured::Frames(block)) = reply else {
            panic!("expected frames {expected:?}, got {reply:?}");
        };
        assert_eq!(block.first, expected.start);
        assert_eq!(block.count() as u64, expected.end - expected.start);
        assert!(
            block
                .samples
                .iter()
                .copied()
                .eq(expected.map(|frame| dry(5, frame)))
        );
    }
    assert_eq!(consumer.read(usize::MAX), None);
}

#[test]
fn the_last_frames_that_have_a_number_are_recorded() {
    // Both renewed leases extend beyond the final position. The third lease
    // ends exactly there, so it expires even though the last period fits.
    record_the_last_frames(300, true, End::Stopped);
    record_the_last_frames(600, true, End::Stopped);
    record_the_last_frames(512, false, End::LeaseRanOut);
}

fn record_the_last_frames(lease: u64, renew: bool, reason: End) {
    let mut stage = Stage::new(Setup {
        lease,
        ..fixture(Mode::OnePeriodLater)
    });
    stage.arm(T1, &[1]);
    let input = [[0.5; 256]; 6];
    let input: Vec<&[f32]> = input.iter().map(<[f32; 256]>::as_slice).collect();
    let play = |stage: &mut Stage, first: u64| {
        let mut output = [[1.0; 256]; 2];
        let mut channels = output.each_mut().map(<[f32; 256]>::as_mut_slice);
        // No clock can follow a device this far.
        let report = stage.callback().period(first, 256, &input, &mut channels);
        assert_eq!(output, [[0.0; 256]; 2]);
        report
    };
    let first = u64::MAX - 512;
    assert!(matches!(play(&mut stage, first), Report::Period(_)));
    if renew {
        stage.control(Control::renew).expect("the take goes on");
    }
    // The position after this period is u64::MAX, and that is the last one.
    let last = play(&mut stage, u64::MAX - 256);
    assert!(matches!(last, Report::Period(_)));
    let refused = Report::Refused(Fault::Position);
    assert_eq!(play(&mut stage, u64::MAX), refused);
    assert_eq!(play(&mut stage, u64::MAX - 254), refused);
    if reason == End::Stopped {
        assert_eq!(stop(&stage), Stop::Ending);
    } else {
        assert_eq!(stage.control(Control::stop), Err(NoTake));
        assert_eq!(stage.control(Control::renew), Err(NoTake));
    }
    stage.stop_device();
    stage.world().read_all();
    let bits = vec![0.5_f32.to_bits(); 512];
    let terminal = if renew {
        Heard::Interrupted { at: u64::MAX }
    } else {
        ended(u64::MAX, reason)
    };
    assert_eq!(
        stage.world().heard[1..],
        [Heard::Frames { first, bits }, terminal]
    );
}

#[test]
fn bits_of_the_dry_signal_arrive_unchanged() {
    let patterns: [u32; 6] = [
        0x7FC0_0001,
        0x7FA0_0000,
        0x7F80_0000,
        0xFF80_0000,
        0x8000_0000,
        0x0000_0001,
    ];
    let mut stage = rolling(fixture(SAME_PERIOD));
    let channel = |channel: usize| {
        let sample = |frame: usize| f32::from_bits(patterns[(frame + channel) % 6]);
        (0..256).map(sample).collect()
    };
    let input = (0..6).map(channel).collect();
    let call = stage.play_block(0, 256, input);
    assert_eq!(call.period().capture, Capture::Admitted);
    stage.world().read_all();
    let expected = (0..256)
        .flat_map(|frame| [patterns[frame % 6], patterns[(frame + 1) % 6]])
        .collect();
    assert_eq!(
        stage.world().heard[1..],
        [Heard::Frames {
            first: 0,
            bits: expected
        }]
    );
}

#[test]
fn only_the_selected_inputs_are_copied() {
    let mut stage = Stage::new(Setup {
        queue_frames: 1_024,
        ..fixture(SAME_PERIOD)
    });
    stage.arm(T1, &[2, 5]);
    for _ in 0..4 {
        assert_eq!(capture(&mut stage, 256), Capture::Admitted);
    }
    // Two inputs fill the queue exactly as six would.
    assert_eq!(capture(&mut stage, 1), Capture::Full);
    stage.world().read_all();
    let expected = (0..1_024).flat_map(|frame| [dry(2, frame).to_bits(), dry(5, frame).to_bits()]);
    assert_eq!(
        stage.world().heard,
        [
            began(T1, &[1, 4], 0),
            Heard::Frames {
                first: 0,
                bits: expected.collect()
            },
        ]
    );
}

#[test]
fn a_selection_that_names_no_input_or_a_wrong_one_is_refused() {
    let mut stage = Stage::new(fixture(SAME_PERIOD));
    let cases: [(&[usize], ArmError); 4] = [
        (&[], ArmError::NoInput),
        (&[0, 6], ArmError::UnknownInput(6)),
        (&[2, 0, 2], ArmError::RepeatedInput(2)),
        (&[0, 1, 2, 3, 4, 5, 0], ArmError::RepeatedInput(0)),
    ];
    for (inputs, expected) in cases {
        let refused = stage.control(|control| control.arm(TakeId(T1), inputs));
        assert_eq!(refused, Err(expected), "{inputs:?}");
        assert_eq!(capture(&mut stage, 256), Capture::NoTake);
    }
    stage.world().read_all();
    assert_eq!(stage.world().heard, []);
    // Nothing is left of the refused ones, and all six inputs are welcome.
    stage.arm(T2, &[6, 1, 2, 3, 4, 5]);
    assert_eq!(capture(&mut stage, 256), Capture::Admitted);
    stage.world().read_all();
    assert_eq!(
        stage.world().heard,
        [
            began(T2, &[5, 0, 1, 2, 3, 4], 1_024),
            frames(&[6, 1, 2, 3, 4, 5], 1_024..1_280),
        ]
    );
}

#[test]
fn a_stop_before_the_first_period_cancels_the_take() {
    let mut stage = Stage::new(fixture(SAME_PERIOD));
    stage.play(256);
    stage.arm(T1, &[1, 2]);
    assert_eq!(stop(&stage), Stop::Cancelled);
    stage.arm(T2, &[3]);
    assert_eq!(capture(&mut stage, 256), Capture::Admitted);
    stage.world().read_all();
    assert_eq!(
        stage.world().heard,
        [began(T2, &[2], 256), frames(&[3], 256..512)]
    );
}

#[test]
fn a_take_ends_when_control_is_lost() {
    let mut stage = rolling(Setup {
        lease: 24_000,
        ..fixture(SAME_PERIOD)
    });
    for period in 0..133 {
        // Between two periods control renews, until the position is 10,240.
        if period <= 40 {
            assert_eq!(stage.control(|control| control.position()), 256 * period);
            assert_eq!(stage.control(Control::renew), Ok(()));
        }
        assert_eq!(capture(&mut stage, 256), Capture::Admitted);
        stage.world().read_all();
    }
    // The bound is 34,240, and the period at 34,048 would end at 34,304.
    assert_eq!(stage.next, 34_048);
    assert_eq!(capture(&mut stage, 256), Capture::NoTake);
    assert_eq!(stage.control(Control::renew), Err(NoTake));
    assert_eq!(capture(&mut stage, 256), Capture::NoTake);

    // The take is over, and it blocks the next one until it is released.
    let refused = stage.control(|control| control.arm(TakeId(T2), &[2]));
    assert_eq!(refused, Err(ArmError::NotReleased));
    assert!(!stage.world().release(), "its end was not read");
    stage.world().read_all();
    let refused = stage.control(|control| control.arm(TakeId(T2), &[2]));
    assert_eq!(refused, Err(ArmError::NotReleased));
    assert!(stage.world().release());
    stage.arm(T2, &[3]);
    assert_eq!(stage.next, 34_560);
    assert_eq!(capture(&mut stage, 256), Capture::Admitted);
    stage.world().read_all();
    assert_eq!(
        stage.world().heard,
        [
            began(T1, &[0, 1], 0),
            frames(&[1, 2], 0..34_048),
            ended(34_048, End::LeaseRanOut),
            began(T2, &[2], 34_560),
            frames(&[3], 34_560..34_816),
        ]
    );
}

#[test]
fn a_take_that_nobody_renews_ends_within_its_lease() {
    let mut stage = Stage::new(Setup {
        lease: 24_000,
        ..fixture(SAME_PERIOD)
    });
    for _ in 0..4 {
        stage.play(256);
    }
    stage.arm(T1, &[1, 2]);
    for _ in 0..100 {
        stage.play(256);
        stage.world().read_all();
    }
    assert_eq!(
        stage.world().heard,
        [
            began(T1, &[0, 1], 1_024),
            frames(&[1, 2], 1_024..24_832),
            ended(24_832, End::LeaseRanOut),
        ]
    );
}

#[test]
fn a_period_may_end_at_the_bound_and_no_frame_later() {
    let mut stage = rolling(Setup {
        lease: 512,
        ..fixture(SAME_PERIOD)
    });
    assert_eq!(capture(&mut stage, 256), Capture::Admitted);
    assert_eq!(capture(&mut stage, 256), Capture::Admitted);
    assert_eq!(stage.control(Control::renew), Err(NoTake));
    assert_eq!(stage.control(Control::stop), Err(NoTake));
    stage.world().read_all();
    assert_eq!(
        stage.world().heard,
        [
            began(T1, &[0, 1], 0),
            frames(&[1, 2], 0..512),
            ended(512, End::LeaseRanOut),
        ]
    );
    assert_eq!(capture(&mut stage, 1), Capture::NoTake);

    let mut stage = rolling(Setup {
        lease: 255,
        ..fixture(SAME_PERIOD)
    });
    assert_eq!(capture(&mut stage, 256), Capture::NoTake);
    stage.world().read_all();
    // It started with its first period and could not keep a frame of it.
    assert_eq!(
        stage.world().heard,
        [began(T1, &[0, 1], 0), ended(0, End::LeaseRanOut)]
    );
}

#[test]
fn closing_at_a_renewed_bound_keeps_the_lease_end() {
    let mut stage = rolling(Setup {
        lease: 512,
        ..fixture(SAME_PERIOD)
    });
    assert_eq!(capture(&mut stage, 256), Capture::Admitted);
    assert_eq!(stage.control(Control::renew), Ok(()));
    assert_eq!(capture(&mut stage, 256), Capture::Admitted);
    assert_eq!(capture(&mut stage, 256), Capture::Admitted);
    stage.stop_device();
    stage.world().read_all();
    assert_eq!(
        stage.world().heard.last(),
        Some(&ended(768, End::LeaseRanOut))
    );
}

#[test]
fn the_device_stops_during_a_take() {
    let mut stage = rolling(fixture(SAME_PERIOD));
    for _ in 0..3 {
        stage.play(256);
    }
    stage.world().read_all();
    assert_eq!(stage.world().heard.len(), 2, "no end is in sight");
    stage.stop_device();
    stage.world().read_all();
    assert_eq!(
        stage.world().heard,
        [
            began(T1, &[0, 1], 0),
            frames(&[1, 2], 0..768),
            ended(768, End::DeviceStopped),
        ]
    );
    assert!(stage.world().release());
    let refused = stage.control(|control| control.arm(TakeId(T2), &[2]));
    assert_eq!(refused, Err(ArmError::DeviceStopped));
}

#[test]
fn a_device_that_stops_before_the_first_period_cancels_the_take() {
    let mut stage = Stage::new(fixture(SAME_PERIOD));
    stage.play(256);
    stage.arm(T1, &[1, 2]);
    stage.stop_device();
    stage.world().read_all();
    assert_eq!(stage.world().heard, []);
    assert_eq!(stage.control(Control::stop), Err(NoTake));
}

#[test]
fn a_stop_that_the_device_did_not_see_is_still_a_stop() {
    let mut stage = rolling(fixture(SAME_PERIOD));
    stage.play(256);
    assert_eq!(stop(&stage), Stop::Ending);
    assert_eq!(stop(&stage), Stop::Ending, "asking twice is no fault");
    assert_eq!(stage.control(Control::renew), Err(NoTake));
    stage.stop_device();
    stage.world().read_all();
    assert_eq!(stage.world().heard.last(), Some(&ended(256, End::Stopped)));
}

#[test]
fn the_end_reaches_the_consumer_across_a_full_queue() {
    let mut stage = rolling(Setup {
        queue_frames: 256,
        lease: 1_024,
        ..fixture(SAME_PERIOD)
    });
    for _ in 0..5 {
        stage.play(256);
    }
    stage.world().read_all();
    assert_eq!(
        stage.world().heard,
        [
            began(T1, &[0, 1], 0),
            frames(&[1, 2], 0..256),
            gap(256..1_024),
            ended(1_024, End::LeaseRanOut),
        ]
    );
}

#[test]
fn a_call_without_frames_changes_nothing_wherever_it_claims_to_be() {
    let mut stage = rolling(fixture(SAME_PERIOD));
    stage.play(256);
    let before = stage.counters();
    let input: [&[f32]; 6] = [&[]; 6];
    for first in [0, 255, 256, 10_000, u64::MAX] {
        let mut output: [&mut [f32]; 2] = [&mut [], &mut []];
        let report = stage.callback().period(first, 0, &input, &mut output);
        assert_eq!(report, Report::Empty, "{first}");
    }
    assert_eq!(stage.counters(), Counters { empty: 5, ..before });
    let next = stage.play(256).period();
    assert_eq!((next.sequence, next.first, next.lost), (1, 256, 0));
    stage.world().read_all();
    assert_eq!(stage.world().heard[1..], [frames(&[1, 2], 0..512)]);
}

#[test]
fn a_call_whose_buffers_do_not_have_its_length_is_refused_whole() {
    let mut stage = rolling(fixture(SAME_PERIOD));
    stage.play(256);
    let input = |lengths: [usize; 6]| lengths.map(|length| vec![1.0; length]).to_vec();
    let output = |lengths: &[usize]| -> Vec<Vec<f32>> {
        lengths.iter().map(|length| vec![1.0; *length]).collect()
    };
    let right = [256; 6];
    let cases = [
        (input([256, 256, 256, 255, 256, 256]), output(&[256, 256])),
        (input([257; 6]), output(&[256, 256])),
        (input(right)[..5].to_vec(), output(&[256, 256])),
        ([input(right), input(right)].concat(), output(&[256, 256])),
        (input(right), output(&[256, 100])),
        (input(right), output(&[256])),
        (input(right), output(&[256, 256, 256])),
    ];
    for (index, (input, output)) in cases.into_iter().enumerate() {
        let call = stage.call(256, 256, input, output);
        assert_eq!(call.report, Report::Refused(Fault::Buffers), "case {index}");
        assert!(call.is_silent(), "case {index}");
    }
    assert_eq!(stage.counters().refused, 7);
    assert_eq!(stage.control(|control| control.position()), 256);
    assert_eq!(stage.play(256).period().sequence, 1);
    stage.world().read_all();
    assert_eq!(stage.world().heard[1..], [frames(&[1, 2], 0..512)]);
}

#[test]
fn without_a_take_there_is_nothing_to_renew_stop_or_release() {
    let mut stage = Stage::new(fixture(SAME_PERIOD));
    stage.play(256);
    assert_eq!(stage.control(Control::renew), Err(NoTake));
    assert_eq!(stage.control(Control::stop), Err(NoTake));
    assert!(!stage.world().release());
}

#[test]
fn a_refused_tail_serves_the_pending_stop_without_changing_device_time() {
    for mode in [SAME_PERIOD, Mode::OnePeriodLater] {
        let mut stage = rolling(fixture(mode));
        stage.play(256);
        let refuse = |stage: &mut Stage| {
            let call = stage.call(256, 256, vec![vec![0.5; 256]; 6], vec![vec![1.0; 255]; 2]);
            assert_eq!(call.report, Report::Refused(Fault::Buffers));
            assert!(call.is_silent());
        };
        refuse(&mut stage);
        assert_eq!(stop(&stage), Stop::Ending);
        refuse(&mut stage);
        assert_eq!(stage.control(|control| control.position()), 256);
        stage.world().read_all();
        assert_eq!(
            stage.world().heard,
            [
                began(T1, &[0, 1], 0),
                frames(&[1, 2], 0..256),
                Heard::Interrupted { at: 256 }
            ]
        );
        assert!(stage.world().release());
    }
}
