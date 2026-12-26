//! A synthetic effect that follows its plan and fails now and then.

use std::time::{Duration, Instant};

use librecompose_audio_handoff::{Generation, Given, Region, Worker};

use super::counting::allocations;
use super::noise::Noise;
use super::signal::{OUTPUTS, Plan};

/// What the effect does with a period.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fate {
    /// Completes it.
    Works,
    /// Completes it after so many microseconds more than usual.
    Lags(u64),
    /// Completes it with a NaN as its last sample.
    Spoils,
    /// The worker ends when it has written half of the block.
    Ends,
    /// The same, but the process aborts.
    Aborts,
    /// Neither completes it nor lets go of it, once half of it is written.
    Hangs,
}

/// How the effects of a run fail.
#[derive(Clone, Debug, Default)]
pub struct Habits {
    /// Decides the fate of each period of each generation, whenever it is
    /// processed.
    pub seed: u64,
    /// It lags once in so many periods. Zero stands for never, here and below.
    pub lags: u64,
    /// By at most so many microseconds.
    pub longest_lag: u64,
    pub spoils: u64,
    pub ends: u64,
    pub hangs: u64,
    /// The nanoseconds that it works on every period beside its plan.
    pub load: u64,
    /// What happens for certain, each at the first period that ends behind a
    /// frame.
    pub faults: Vec<(u64, Fate)>,
}

impl Habits {
    /// Those of a worker that starts when the device is at a position. What
    /// was to happen before has happened to an earlier one.
    pub fn from(&self, position: u64) -> Self {
        let mut habits = self.clone();
        habits.faults.retain(|(frame, _)| *frame >= position);
        habits
    }

    pub fn fate(&mut self, generation: Generation, given: &Given) -> Fate {
        let end = given.first + given.frames as u64;
        if let Some(index) = self.faults.iter().position(|(frame, _)| *frame < end) {
            return self.faults.remove(index).1;
        }
        let thing = u64::from(generation.get()) << 40 | given.sequence;
        let mut noise = Noise::of(self.seed, thing);
        if noise.once_in(self.ends) {
            Fate::Ends
        } else if noise.once_in(self.hangs) {
            Fate::Hangs
        } else if noise.once_in(self.spoils) {
            Fate::Spoils
        } else if noise.once_in(self.lags) {
            Fate::Lags(noise.below(self.longest_lag))
        } else {
            Fate::Works
        }
    }
}

/// What a worker writes down when it has completed a period.
#[derive(Clone, Copy, Debug)]
pub struct Note {
    pub given: Given,
    /// Whether the slot took the block back.
    pub completed: bool,
    /// How often the worker allocated or freed anything from taking it to
    /// completing it.
    pub allocations: u64,
}

/// An effect with a plan of its own and the memory for one period.
pub struct Effect {
    plan: Plan,
    block: Vec<f32>,
    load: Duration,
}

impl Effect {
    pub fn new(generation: Generation, slot_frames: usize, load: u64) -> Self {
        Self {
            plan: Plan::of(generation.get()),
            block: vec![0.0; slot_frames],
            load: Duration::from_nanos(load),
        }
    }

    /// Takes the next period and completes it, if there is one. `fate` decides
    /// what else happens. `end` is what becomes of a worker that does not get
    /// to the second half of the block.
    pub fn step<R: Region>(
        &mut self,
        worker: &mut Worker<R>,
        fate: impl FnOnce(&Given) -> Fate,
        end: impl FnOnce(Fate),
    ) -> Option<Note> {
        let before = allocations();
        let given = worker.take()?;
        let fate = fate(&given);
        let lag = match fate {
            Fate::Lags(microseconds) => Duration::from_micros(microseconds),
            _ => Duration::ZERO,
        };
        work_for(self.load + lag);
        let block = &mut self.block[..given.frames];
        for output in 0..OUTPUTS {
            if output == 1 && matches!(fate, Fate::Ends | Fate::Aborts | Fate::Hangs) {
                end(fate);
                return None;
            }
            worker.input(output, block);
            for (frame, sample) in (given.first..).zip(&mut *block) {
                *sample *= self.plan.gain(frame);
            }
            if output == OUTPUTS - 1 && fate == Fate::Spoils {
                block[given.frames - 1] = f32::NAN;
            }
            worker.output(output, block);
        }
        let completed = worker.complete();
        Some(Note {
            given,
            completed,
            allocations: allocations() - before,
        })
    }
}

/// Keeps a core busy for a while.
fn work_for(time: Duration) {
    if !time.is_zero() {
        let start = Instant::now();
        while start.elapsed() < time {
            std::hint::spin_loop();
        }
    }
}
