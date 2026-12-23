//! A synthetic device: it presents the dry signal and checks what it is given
//! to play.

use std::time::{Duration, Instant};

use librecompose_audio_handoff::{Callback, Fault, Output, Pace, PeriodReport, Region, Report};

use super::counting::allocations;
use super::noise::Noise;
use super::signal::{INPUTS, OUTPUTS, Plan, dry};

/// The longest period of the device.
pub const LONGEST: usize = 1_024;

/// How the device behaves.
#[derive(Clone, Copy, Debug)]
pub struct Device {
    pub seed: u64,
    /// Frames in a second of real time.
    pub rate: u32,
    pub lengths: Lengths,
    /// It stops after so many periods.
    pub periods: usize,
    /// Once in so many periods it loses frames, or its adapter makes a call
    /// that is no period. Zero stands for never.
    pub slips: u64,
    /// Whether a result plays one period later.
    pub later: bool,
}

/// The lengths of its periods.
#[derive(Clone, Copy, Debug)]
pub enum Lengths {
    /// All the same.
    Always(usize),
    /// At most so many frames. A length stays for some periods, then the device
    /// changes it.
    UpTo(usize),
}

/// What the device wrote down.
pub struct Book {
    /// The report of every period, in order.
    pub periods: Vec<PeriodReport>,
    /// When the callback of each period started, in nanoseconds since the
    /// first one.
    pub started: Vec<u64>,
    /// How long the callback of each period took, in nanoseconds.
    pub spent: Vec<u64>,
    /// Calls that were no periods: without frames, and refused.
    pub empty: u64,
    pub refused: u64,
    /// The first sample that was not what the report says.
    pub wrong: Option<Wrong>,
    /// How often the thread of the device allocated or freed anything, from
    /// before its first period until after its last one.
    pub allocations: u64,
}

/// A sample that should not have been played.
#[derive(Clone, Copy, Debug)]
pub struct Wrong {
    pub report: Option<PeriodReport>,
    pub output: usize,
    pub frame: usize,
    pub played: f32,
    pub expected: f32,
}

type Channels<const COUNT: usize> = Box<[[f32; LONGEST]; COUNT]>;

impl Device {
    /// Presents its periods, then hands the endpoint back with its book.
    pub fn run<R: Region, P: Pace>(&self, mut callback: Callback<R, P>) -> (Callback<R, P>, Book) {
        let mut noise = Noise::new(self.seed);
        let mut input: Channels<INPUTS> = Box::new([[0.0; LONGEST]; INPUTS]);
        let mut output: Channels<OUTPUTS> = Box::new([[0.0; LONGEST]; OUTPUTS]);
        let mut book = Book {
            periods: Vec::with_capacity(self.periods),
            started: Vec::with_capacity(self.periods),
            spent: Vec::with_capacity(self.periods),
            empty: 0,
            refused: 0,
            wrong: None,
            allocations: 0,
        };
        let mut first = 0;
        let mut frames = match self.lengths {
            Lengths::Always(frames) | Lengths::UpTo(frames) => frames,
        };
        let mut schedule = Schedule::new(self.rate);

        let before = allocations();
        while book.periods.len() < self.periods {
            if let Lengths::UpTo(most) = self.lengths
                && noise.once_in(10)
            {
                frames = 1 + noise.below(most as u64) as usize;
            }
            if noise.once_in(self.slips) {
                match noise.below(3) {
                    0 => first += 1 + noise.below(5_000),
                    1 => book.make_a_call_without_frames(&mut callback, first),
                    _ => book.make_a_wrong_call(&mut callback, first),
                }
            }
            for (channel, samples) in input.iter_mut().enumerate() {
                for (frame, sample) in (first..).zip(&mut samples[..frames]) {
                    *sample = dry(channel, frame);
                }
            }
            for channel in output.iter_mut() {
                channel.fill(f32::NAN);
            }

            schedule.wait_for_the_next(frames);
            let started = schedule.start.elapsed();
            let report = {
                let input = input.each_ref().map(|channel| &channel[..frames]);
                let [left, right] = output.each_mut().map(|channel| &mut channel[..frames]);
                callback.period(first, frames, &input, &mut [left, right])
            };
            let ended = schedule.start.elapsed();

            let Report::Period(period) = report else {
                panic!("a period at {first} with {frames} frames got {report:?}");
            };
            book.periods.push(period);
            book.started.push(started.as_nanos() as u64);
            book.spent.push((ended - started).as_nanos() as u64);
            book.check_output(&period, &output, self.later);
            first += frames as u64;
        }
        book.allocations = allocations() - before;
        (callback, book)
    }
}

impl Book {
    /// Compares every sample with what the report says.
    fn check_output(&mut self, period: &PeriodReport, output: &Channels<OUTPUTS>, later: bool) {
        // The period that the block was made from, and the plan it follows.
        let made = match period.output {
            Output::Silent(_) => None,
            Output::Played {
                generation,
                sequence,
            } => {
                assert_eq!(sequence + u64::from(later), period.sequence);
                let source = self.periods[sequence as usize];
                assert_eq!(source.frames, period.frames);
                Some((source.first, Plan::of(generation.get())))
            }
        };
        for (channel, samples) in output.iter().enumerate() {
            for (frame, played) in samples[..period.frames].iter().enumerate() {
                let expected = made.map_or(0.0, |(first, plan)| {
                    let at = first + frame as u64;
                    dry(channel, at) * plan.gain(at)
                });
                if played.to_bits() != expected.to_bits() && self.wrong.is_none() {
                    self.wrong = Some(Wrong {
                        report: Some(*period),
                        output: channel,
                        frame,
                        played: *played,
                        expected,
                    });
                }
            }
        }
    }

    fn make_a_call_without_frames<R: Region, P: Pace>(
        &mut self,
        callback: &mut Callback<R, P>,
        first: u64,
    ) {
        let nothing: [&[f32]; INPUTS] = [&[]; INPUTS];
        let report = callback.period(first, 0, &nothing, &mut [&mut [], &mut []]);
        assert_eq!(report, Report::Empty);
        self.empty += 1;
    }

    /// The adapter forgets half of a buffer.
    fn make_a_wrong_call<R: Region, P: Pace>(&mut self, callback: &mut Callback<R, P>, first: u64) {
        let short: [&[f32]; INPUTS] = [&[f32::NAN; 32]; INPUTS];
        let [mut left, mut right] = [[f32::NAN; 64]; OUTPUTS];
        let mut output: [&mut [f32]; OUTPUTS] = [&mut left, &mut right];
        let report = callback.period(first, 64, &short, &mut output);
        assert_eq!(report, Report::Refused(Fault::Buffers));
        self.refused += 1;
        for (channel, samples) in [left, right].iter().enumerate() {
            let sounds = |sample: &f32| sample.to_bits() != 0;
            if let Some(frame) = samples.iter().position(sounds) {
                self.wrong = self.wrong.or(Some(Wrong {
                    report: None,
                    output: channel,
                    frame,
                    played: samples[frame],
                    expected: 0.0,
                }));
            }
        }
    }
}

/// When the periods of a device start.
struct Schedule {
    start: Instant,
    rate: u32,
    /// The frames of all periods so far.
    frames: u64,
    /// By how much the device has fallen behind for good.
    behind: Duration,
}

impl Schedule {
    fn new(rate: u32) -> Self {
        Self {
            start: Instant::now(),
            rate,
            frames: 0,
            behind: Duration::ZERO,
        }
    }

    /// Waits until the last period is over, and books the next one.
    fn wait_for_the_next(&mut self, frames: usize) {
        let nanoseconds = u128::from(self.frames) * 1_000_000_000 / u128::from(self.rate);
        let due = Duration::from_nanos(nanoseconds as u64) + self.behind;
        loop {
            let left = due.saturating_sub(self.start.elapsed());
            if left.is_zero() {
                break;
            } else if left > Duration::from_micros(300) {
                std::thread::sleep(left - Duration::from_micros(200));
            } else {
                std::thread::yield_now();
            }
        }
        // A device does not catch up on periods that it was too late for.
        let late = self.start.elapsed() - due;
        let period = Duration::from_secs(frames as u64) / self.rate;
        if late > period {
            self.behind += late;
        }
        self.frames += frames as u64;
    }
}
