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
    /// Ends when it has written half of the block.
    Dies,
    /// Neither completes it nor lets go of it.
    Hangs,
}

/// How an effect fails. The seed decides it for each period of each
/// generation, whenever the period is processed.
#[derive(Clone, Copy, Debug)]
pub struct Habits {
    pub seed: u64,
    /// It lags once in so many periods. Zero stands for never.
    pub lags: u64,
    /// By at most so many microseconds.
    pub longest_lag: u64,
    /// It returns a NaN once in so many periods.
    pub spoils: u64,
    /// It dies once in so many periods.
    pub dies: u64,
}

impl Habits {
    /// An effect that never fails.
    pub const NONE: Self = Self {
        seed: 0,
        lags: 0,
        longest_lag: 0,
        spoils: 0,
        dies: 0,
    };

    pub fn fate(&self, generation: Generation, sequence: u64) -> Fate {
        let thing = u64::from(generation.get()) << 40 | sequence;
        let mut noise = Noise::of(self.seed, thing);
        if noise.once_in(self.dies) {
            Fate::Dies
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
}

impl Effect {
    pub fn new(generation: Generation, slot_frames: usize) -> Self {
        Self {
            plan: Plan::of(generation.get()),
            block: vec![0.0; slot_frames],
        }
    }

    /// Takes the next period and completes it, if there is one. `fate` decides
    /// what else happens, and `end` ends a worker whose effect dies or hangs.
    pub fn step<R: Region>(
        &mut self,
        worker: &mut Worker<R>,
        fate: impl FnOnce(&Given) -> Fate,
        end: impl FnOnce(Fate),
    ) -> Option<Note> {
        let before = allocations();
        let given = worker.take()?;
        let fate = fate(&given);
        if let Fate::Lags(microseconds) = fate {
            work_for(Duration::from_micros(microseconds));
        }
        let block = &mut self.block[..given.frames];
        for output in 0..OUTPUTS {
            if output == 1 && matches!(fate, Fate::Dies | Fate::Hangs) {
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
pub fn work_for(time: Duration) {
    let start = Instant::now();
    while start.elapsed() < time {
        std::hint::spin_loop();
    }
}
