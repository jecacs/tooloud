//! W8: whatever a worker writes into the shared region, it reaches the sound
//! and nothing else.

use std::sync::Arc;

use librecompose_audio_handoff::{
    Control, Counters, ForeignRegion, Mode, Output, Region, Setup, SharedRegion, Silence, Worker,
};

use crate::stage::{
    Call, Heard, Plan, SAME_PERIOD, Stage, TICKS, World, dry, dry_bits, fixture, generation,
};

/// A sequence of numbers that a seed fixes on every machine (SplitMix64).
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mixed = (self.0 ^ self.0 >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mixed = (mixed ^ mixed >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ mixed >> 31
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u64) as usize]
    }

    /// A word that a slot could have: a state, a generation and a period that
    /// are the present ones or close to them.
    fn plausible(&mut self, period: u64) -> u64 {
        let sequence = (period + self.below(4)).saturating_sub(2);
        self.below(4) << 62 | self.below(4) << 38 | sequence
    }

    /// Overwrites something that a worker can write.
    fn strike(&mut self, world: &World, period: u64) {
        let words = world.region.words();
        let samples = world.region.samples();
        match self.below(4) {
            // The word of one of the two slots.
            0 | 1 => {
                let word = self.pick(&[16, 32]);
                let value = self.plausible(period);
                words[word].store(value);
            }
            // Any word: the header, a position, a length.
            2 => {
                let word = self.below(words.len() as u64) as usize;
                let value = self.next();
                words[word].store(self.pick(&[0, 1, u64::MAX, value]));
            }
            _ => {
                for _ in 0..16 {
                    let sample = self.below(samples.len() as u64) as usize;
                    samples[sample].store(self.next() as u32);
                }
            }
        }
    }
}

fn assert_adds_up(counters: &Counters) {
    let silent = counters.priming
        + counters.no_worker
        + counters.too_long
        + counters.no_slot
        + counters.missed
        + counters.not_finite
        + counters.other_length;
    assert_eq!(counters.played + silent, counters.periods);
    assert_eq!(counters.fallback_frames, 256 * silent);
}

/// Checks what holds for every report, however wild the region is.
fn assert_sane(call: &Call, mode: Mode, attached: u32) {
    let period = call.period();
    let start = period.first * TICKS;
    match mode {
        Mode::OnePeriodLater => assert_eq!(call.returned, start),
        Mode::SamePeriod { .. } => assert!(call.returned <= start + 128 * TICKS),
    }
    match period.output {
        Output::Played {
            generation: played,
            sequence,
        } => {
            let delay = u64::from(mode == Mode::OnePeriodLater);
            assert_eq!(played, generation(attached));
            assert_eq!(sequence + delay, period.sequence);
            assert!(
                call.output
                    .iter()
                    .flatten()
                    .all(|sample| sample.is_finite())
            );
        }
        Output::Silent(_) => assert!(call.is_silent()),
    }
}

/// Both outputs of a whole period if its worker did nothing but follow a plan
/// of one gain.
fn undisturbed(gain: f32, sequence: u64) -> [Vec<f32>; 2] {
    let frames = 256 * sequence..256 * (sequence + 1);
    [1, 2].map(|input| {
        frames
            .clone()
            .map(|frame| gain * dry(input, frame))
            .collect()
    })
}

#[test]
fn noise_in_the_region_reaches_the_sound_and_nothing_else() {
    let mut played_noise = 0;
    for mode in [SAME_PERIOD, Mode::OnePeriodLater] {
        let delay = u64::from(mode == Mode::OnePeriodLater);
        for seed in 0..60 {
            let mut noise = Noise(seed);
            let mut stage = Stage::new(fixture(mode));
            stage.world().attach(Plan::a());
            stage.arm(0x71, &[1, 2]);
            for period in 0..40 {
                // Up to three strikes at any reading of the period.
                for _ in 0..noise.below(4) {
                    let reading = 256 * period + noise.below(256);
                    let mut strike = Noise(noise.next());
                    stage
                        .world()
                        .cue(reading, move |world| strike.strike(world, period));
                }
                let call = stage.play(256);
                assert_sane(&call, mode, 1);
                if let Output::Played { sequence, .. } = call.sound()
                    && call.output != undisturbed(-1.0, sequence)
                {
                    played_noise += 1;
                }
                stage.world().read_all();
            }

            // The noise is over, and a new worker finds everything in order.
            stage.control(Control::detach);
            stage.world().bury(generation(1));
            stage.world().attach(Plan::b());
            for period in 40..48 {
                let call = stage.play(256);
                assert_sane(&call, mode, 2);
                if period >= 40 + delay {
                    let expected = undisturbed(2.0, period - delay);
                    assert_eq!(call.output, expected, "seed {seed}, period {period}");
                }
                stage.world().read_all();
            }

            let frames = Heard::Frames {
                first: 0,
                bits: dry_bits(&[1, 2], 0..256 * 48),
            };
            assert_eq!(stage.world().heard[1..], [frames], "seed {seed}");
            assert_adds_up(&stage.counters());
        }
    }
    // The noise did reach the outputs, or this test would show nothing.
    assert!(played_noise > 50, "{played_noise}");
}

#[test]
fn a_position_and_a_length_that_a_worker_changes_are_never_read_back() {
    for (first, frames) in [(u64::MAX, u64::MAX), (0, 0), (4_096, 17)] {
        let mut stage = Stage::new(fixture(SAME_PERIOD));
        stage.world().attach(Plan::a());
        for period in 0..8 {
            // The worker has taken the period and will complete it 64 later.
            stage.world().cue(256 * period + 10, move |world| {
                for slot in [16, 32] {
                    world.region.words()[slot + 1].store(first);
                    world.region.words()[slot + 2].store(frames);
                }
            });
            let call = stage.play(256);
            assert_eq!(call.period().first, 256 * period);
            assert!(matches!(call.sound(), Output::Played { .. }), "{frames}");
            assert_eq!(call.output, undisturbed(-1.0, period));
        }
    }
}

#[test]
fn a_word_of_another_offer_is_no_result() {
    // Period 5 is offered to generation 1 in the first slot. These words say
    // that something came back, but it is not this offer.
    let word = |state: u64, generation: u64, period: u64| state << 62 | generation << 38 | period;
    let wrong = [
        word(3, 1, 4),
        word(3, 1, 6),
        word(3, 2, 5),
        word(3, 0, 5),
        word(2, 2, 5),
        word(1, 1, 5) + (1 << 37),
        u64::MAX,
        0,
    ];
    for wrong in wrong {
        let mut stage = Stage::new(fixture(SAME_PERIOD));
        stage.world().attach(Plan::a());
        for _ in 0..5 {
            stage.play(256);
        }
        stage
            .world()
            .cue(1_290, move |world| world.region.words()[16].store(wrong));
        let call = stage.play(256);
        assert_eq!(call.sound(), Output::Silent(Silence::Missed), "{wrong:X}");
        assert_eq!(call.returned, 1_408 * TICKS);
        // Nobody can tell who has the first slot now, so it stays out. The
        // second one goes on.
        assert!(matches!(stage.play(256).sound(), Output::Played { .. }));
        // Only proof brings the first one back.
        assert_eq!(stage.counters().reclaimed, 0);
        stage.world().bury(generation(1));
        stage.play(256);
        assert_eq!(stage.counters().reclaimed, 1, "{wrong:X}");
    }
}

#[test]
fn a_worker_that_wrote_over_the_header_does_not_keep_its_successor_out() {
    let mut stage = Stage::new(fixture(SAME_PERIOD));
    stage.world().attach(Plan::a());
    stage.play(256);
    for word in &stage.world().region.words()[..16] {
        word.store(u64::MAX);
    }
    // The first worker has opened the region already and goes on.
    assert!(matches!(stage.play(256).sound(), Output::Played { .. }));
    stage.world().bury(generation(1));
    let second = stage.world().attach(Plan::b());
    let played = Output::Played {
        generation: second,
        sequence: 2,
    };
    assert_eq!(stage.play(256).sound(), played);
}

#[test]
fn a_worker_opens_only_the_region_it_was_built_for() {
    let setup = fixture(SAME_PERIOD);
    let layout = |setup: Setup| setup.layout().expect("it is valid");
    let open = |region: &Arc<SharedRegion>, setup: Setup| {
        let opened = Worker::open(Arc::clone(region), layout(setup), generation(1));
        opened.map(drop)
    };

    let blank = Arc::new(SharedRegion::new(layout(setup)));
    assert_eq!(open(&blank, setup), Err(ForeignRegion::Unprepared));

    let stage = Stage::new(setup);
    let region = Arc::clone(&stage.world().region);
    assert_eq!(open(&region, setup), Ok(()));
    let others = [
        // These have the same size.
        Setup {
            inputs: 2,
            outputs: 6,
            ..setup
        },
        Setup {
            inputs: 7,
            outputs: 1,
            ..setup
        },
        // These do not.
        Setup { inputs: 5, ..setup },
        Setup {
            slot_frames: 128,
            ..setup
        },
        Setup { slots: 3, ..setup },
        Setup {
            slots: 4,
            slot_frames: 128,
            ..setup
        },
    ];
    for other in others {
        let refused = open(&region, other);
        assert_eq!(refused, Err(ForeignRegion::Dimensions), "{other:?}");
    }

    // The right header does not help if the memory has another size.
    for slot_frames in [255, 257] {
        let size = layout(Setup {
            slot_frames,
            ..setup
        });
        let other = Arc::new(SharedRegion::new(size));
        for (word, right) in other.words().iter().zip(region.words()).take(16) {
            word.store(right.load());
        }
        let refused = open(&other, setup);
        assert_eq!(refused, Err(ForeignRegion::Dimensions), "{slot_frames}");
    }

    // The version stands beside the dimensions, and it is asked first.
    region.words()[1].store(2);
    assert_eq!(open(&region, setup), Err(ForeignRegion::Version(2)));
    region.words()[2].store(9);
    assert_eq!(open(&region, setup), Err(ForeignRegion::Version(2)));
    region.words()[1].store(1);
    assert_eq!(open(&region, setup), Err(ForeignRegion::Dimensions));
    region.words()[0].store(0);
    assert_eq!(open(&region, setup), Err(ForeignRegion::Unprepared));
}
