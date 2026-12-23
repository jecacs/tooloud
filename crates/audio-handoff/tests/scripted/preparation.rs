//! R3: preparation validates and bounds every size before it allocates.

use std::sync::Arc;

use librecompose_audio_handoff::{
    Captured, Mode, Output, Pace, Region, Sample, Setup, SetupError, SharedRegion, TakeId, Word,
};

use crate::stage::{Plan, SAME_PERIOD, Stage, fixture};

/// A clock that stands still.
struct Still(u64);

impl Pace for Still {
    fn ticks_per_second(&self) -> u64 {
        self.0
    }

    fn now(&mut self) -> u64 {
        0
    }

    fn offered(&mut self) {}

    fn wait(&mut self, _deadline: u64) {}
}

/// A region without a word, for a setup that must fail before it is used.
#[derive(Clone)]
struct Nothing;

impl Region for Nothing {
    fn words(&self) -> &[Word] {
        &[]
    }

    fn samples(&self) -> &[Sample] {
        &[]
    }
}

fn refusal(setup: Setup) -> SetupError {
    match setup.prepare(Nothing, Still(1_000)) {
        Ok(_) => panic!("{setup:?} is refused"),
        Err(refusal) => refusal,
    }
}

#[test]
fn each_size_that_makes_no_sense_is_refused_by_name() {
    let valid = fixture(SAME_PERIOD);
    let later = fixture(Mode::OnePeriodLater);
    let cases = [
        (Setup { rate: 0, ..valid }, SetupError::Rate),
        (Setup { rate: 0, ..later }, SetupError::Rate),
        (Setup { inputs: 0, ..valid }, SetupError::Channels),
        (
            Setup {
                outputs: 0,
                ..valid
            },
            SetupError::Channels,
        ),
        (
            Setup {
                queue_frames: 0,
                ..valid
            },
            SetupError::Queue,
        ),
        (
            Setup {
                slot_frames: 0,
                ..valid
            },
            SetupError::Slot,
        ),
        (Setup { slots: 0, ..valid }, SetupError::Slots),
        (Setup { slots: 1, ..valid }, SetupError::Slots),
        (Setup { lease: 0, ..valid }, SetupError::Lease),
        (
            Setup {
                hang_limit: 0,
                ..valid
            },
            SetupError::HangLimit,
        ),
        (
            Setup {
                hang_limit: 256,
                ..valid
            },
            SetupError::HangLimit,
        ),
        // No worker can owe that much, so none would ever hang.
        (
            Setup {
                hang_limit: 1 << 40,
                ..valid
            },
            SetupError::HangLimit,
        ),
    ];
    for (setup, expected) in cases {
        assert_eq!(refusal(setup), expected, "{setup:?}");
    }
    for budget_percent in [0, 100, 101, 255] {
        let mode = Mode::SamePeriod { budget_percent };
        assert_eq!(refusal(fixture(mode)), SetupError::Budget);
    }
}

#[test]
fn sizes_whose_product_does_not_fit_are_refused() {
    let valid = fixture(SAME_PERIOD);
    let huge = usize::MAX / 2;
    let cases = [
        Setup {
            inputs: huge,
            ..valid
        },
        Setup {
            outputs: huge,
            ..valid
        },
        Setup {
            queue_frames: huge,
            ..valid
        },
        Setup {
            slot_frames: huge,
            hang_limit: u64::MAX,
            ..valid
        },
        // Each of these fits, and what they ask for together does not.
        Setup {
            inputs: 1 << 14,
            queue_frames: 1 << 14,
            ..valid
        },
        Setup {
            inputs: 1 << 10,
            slot_frames: 1 << 17,
            ..valid
        },
    ];
    for setup in cases {
        assert_eq!(refusal(setup), SetupError::TooLarge, "{setup:?}");
    }
    assert_eq!(
        refusal(Setup {
            slots: huge,
            ..valid
        }),
        SetupError::Slots
    );
}

#[test]
fn the_largest_sizes_are_accepted_and_nothing_beyond_them() {
    // 2²⁷ samples in the queue, and as many in the region.
    let largest = Setup {
        inputs: 1,
        outputs: 1,
        queue_frames: 1 << 27,
        slots: 64,
        slot_frames: 1 << 20,
        ..fixture(SAME_PERIOD)
    };
    // The memory is looked at after every size.
    assert_eq!(refusal(largest), SetupError::Region);
    let larger = [
        Setup {
            queue_frames: (1 << 27) + 1,
            ..largest
        },
        Setup {
            slot_frames: (1 << 20) + 1,
            ..largest
        },
    ];
    for setup in larger {
        assert_eq!(refusal(setup), SetupError::TooLarge, "{setup:?}");
    }
    let more_slots = Setup {
        slots: 65,
        ..largest
    };
    assert_eq!(refusal(more_slots), SetupError::Slots);
}

#[test]
fn the_consumer_keeps_no_more_than_4096_frames() {
    const FRAMES: usize = 5_000;
    let setup = Setup {
        inputs: 1,
        outputs: 1,
        queue_frames: FRAMES,
        ..fixture(Mode::OnePeriodLater)
    };
    let layout = setup.layout().expect("it is valid");
    let prepared = setup.prepare(Arc::new(SharedRegion::new(layout)), Still(1));
    let mut handoff = prepared.expect("it is valid");
    let armed = handoff.control.arm(TakeId(1), &[0]);
    armed.expect("no take is in the way");
    let mut output = [0.0; FRAMES];
    let (input, output) = ([&[0.0; FRAMES][..]], &mut [&mut output[..]]);
    handoff.callback.period(0, FRAMES, &input, output);

    let mut counts = Vec::new();
    while let Some(captured) = handoff.consumer.read(usize::MAX) {
        if let Captured::Frames(frames) = captured {
            counts.push(frames.count());
        }
    }
    assert_eq!(counts, [4_096, 904]);
}

#[test]
fn a_clock_that_cannot_measure_the_budget_is_refused() {
    let setup = fixture(SAME_PERIOD);
    // Half of 256 frames is one tick at 375 ticks per second, and none below.
    for ticks_per_second in [0, 1, 374, u64::MAX] {
        let prepared = setup.prepare(Nothing, Still(ticks_per_second));
        assert_eq!(prepared.err(), Some(SetupError::Clock));
    }
    let prepared = setup.prepare(Nothing, Still(375));
    assert_eq!(prepared.err(), Some(SetupError::Region));
}

#[test]
fn a_region_of_another_size_is_refused() {
    let setup = fixture(SAME_PERIOD);
    assert_eq!(refusal(setup), SetupError::Region);

    let smaller = Setup {
        slot_frames: 255,
        ..setup
    };
    let layout = smaller.layout().expect("it is valid by itself");
    let region = Arc::new(SharedRegion::new(layout));
    let prepared = setup.prepare(Arc::clone(&region), Still(1_000));
    assert_eq!(prepared.err(), Some(SetupError::Region));
    assert!(smaller.prepare(region, Still(1_000)).is_ok());
}

#[test]
fn a_region_serves_one_epoch() {
    let setup = fixture(SAME_PERIOD);
    let mut stage = Stage::new(setup);
    stage.world().attach(Plan::a());
    stage.play(256);
    // The worker may still have a slot when the next epoch begins, and there
    // the numbers of generations and periods start again.
    let region = Arc::clone(&stage.world().region);
    let again = setup.prepare(region, Still(1_000));
    assert_eq!(again.err(), Some(SetupError::UsedRegion));
    // The first epoch notices nothing of it.
    assert!(matches!(stage.play(256).sound(), Output::Played { .. }));

    let layout = setup.layout().expect("it is valid");
    for word in 0..layout.words() {
        let region = Arc::new(SharedRegion::new(layout));
        region.words()[word].store(1);
        let prepared = setup.prepare(region, Still(1_000));
        assert_eq!(prepared.err(), Some(SetupError::UsedRegion), "{word}");
    }
}

#[test]
fn the_smallest_sizes_and_the_longest_limits_are_accepted() {
    let smallest = Setup {
        rate: 1,
        inputs: 1,
        outputs: 1,
        queue_frames: 1,
        slots: 2,
        slot_frames: 1,
        lease: 1,
        hang_limit: 2,
        ..fixture(Mode::SamePeriod { budget_percent: 1 })
    };
    let longest = Setup {
        lease: u64::MAX,
        hang_limit: (1 << 40) - 1,
        ..smallest
    };
    for setup in [smallest, longest] {
        let layout = setup.layout().expect("it is valid");
        let region = Arc::new(SharedRegion::new(layout));
        assert!(setup.prepare(region, Still(100)).is_ok(), "{setup:?}");
    }
}
