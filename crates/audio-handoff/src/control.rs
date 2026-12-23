//! The control side: takes and their lease, workers and their generations.

use std::fmt;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use crate::capture::{Phase, Tape};
use crate::desk::{Desk, WORKERS};
use crate::{Callback, Counters, Generation, Layout, Region, Setup, TakeId, Worker};

/// The endpoint of the control side.
///
/// It arms, renews and stops takes, and it decides which worker is offered the
/// periods. Nothing here waits for the callback, and the callback never waits
/// for control.
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub struct Control<R> {
    region: R,
    layout: Layout,
    tape: Arc<Tape>,
    desk: Arc<Desk>,
    lease: u64,
    hang_limit: u64,
    /// The last generation that was given.
    last: u32,
    /// Generations that were given and never attached.
    unused: Vec<Generation>,
}

impl<R: Region> Control<R> {
    pub(crate) fn new(
        region: R,
        layout: Layout,
        tape: Arc<Tape>,
        desk: Arc<Desk>,
        setup: &Setup,
    ) -> Self {
        Self {
            region,
            layout,
            tape,
            desk,
            lease: setup.lease,
            hang_limit: setup.hang_limit,
            last: 0,
            unused: Vec::new(),
        }
    }

    /// Arms a take on some inputs, counted from 0. It starts with the first
    /// frame of the next period, and this is the first renewal of its lease.
    ///
    /// # Errors
    ///
    /// [`ArmError`] says what is wrong with the selection or stands in the way.
    /// Nothing changes then.
    pub fn arm(&mut self, take: TakeId, inputs: &[usize]) -> Result<(), ArmError> {
        if inputs.is_empty() {
            return Err(ArmError::NoInput);
        }
        for (index, input) in inputs.iter().enumerate() {
            if *input >= self.layout.inputs() {
                return Err(ArmError::UnknownInput(*input));
            }
            if inputs.iter().take(index).any(|earlier| earlier == input) {
                return Err(ArmError::RepeatedInput(*input));
            }
        }
        if self.tape.is_closed() {
            return Err(ArmError::DeviceStopped);
        }
        let status = self.tape.status();
        if status.phase != Phase::Idle {
            return Err(ArmError::NotReleased);
        }
        let armed = self.tape.arm(status, take, inputs);
        // The endpoint of the callback may have been dropped meanwhile.
        if self.tape.is_closed() && self.tape.advance(armed, Phase::Idle) {
            return Err(ArmError::DeviceStopped);
        }
        Ok(())
    }

    /// Renews the lease of the take: from the frame that the device presents
    /// next, it may go on for the prepared number of frames.
    ///
    /// # Errors
    ///
    /// [`NoTake`] if no take is armed, or if the one that was has ended.
    pub fn renew(&mut self) -> Result<(), NoTake> {
        match self.tape.status().phase {
            Phase::Idle | Phase::Ended => Err(NoTake),
            Phase::Armed | Phase::Rolling | Phase::Stopping => {
                let bound = self.tape.position().saturating_add(self.lease);
                self.tape.renew(bound);
                Ok(())
            }
        }
    }

    /// Stops the take. Before its first period this cancels it, and the
    /// consumer never hears of it. Otherwise it ends after the last period that
    /// the device has presented to it, as soon as the device calls again.
    ///
    /// # Errors
    ///
    /// [`NoTake`] if no take is armed, or if the one that was has ended.
    pub fn stop(&mut self) -> Result<Stop, NoTake> {
        let status = self.tape.status();
        if status.phase == Phase::Armed && self.tape.advance(status, Phase::Idle) {
            return Ok(Stop::Cancelled);
        }
        // It may have started in this very moment.
        let status = self.tape.status();
        match status.phase {
            Phase::Stopping => Ok(Stop::Ending),
            Phase::Rolling if self.tape.advance(status, Phase::Stopping) => Ok(Stop::Ending),
            _ => Err(NoTake),
        }
    }

    /// The frame that the device will present next: the end of its last period,
    /// and 0 before the first one.
    pub fn position(&self) -> u64 {
        self.tape.position()
    }

    /// Gives a number to a new worker. It is never given again.
    ///
    /// Start the worker after this call. An earlier one may have written over
    /// the header of the region, and a new worker would not open it then. So
    /// the header is written again here. An earlier one that is still alive and
    /// goes on writing can keep new workers out until it is gone.
    ///
    /// So many generations can be out at once, and each keeps its place until
    /// it is [reclaimed](Self::reclaim). That includes one whose worker was
    /// never started.
    ///
    /// # Errors
    ///
    /// [`EnlistError`] if too many workers are not yet proven to be gone, or
    /// if every number of the epoch was given.
    pub fn enlist(&mut self) -> Result<Generation, EnlistError> {
        for ahead in 1..=WORKERS {
            let number = self.last.saturating_add(ahead);
            let generation = Generation::new(number).ok_or(EnlistError::NoneLeft)?;
            if self.desk.admit(generation) {
                self.last = number;
                self.unused.push(generation);
                self.layout.stamp(&self.region);
                return Ok(generation);
            }
        }
        Err(EnlistError::TooManyWorkers)
    }

    /// Offers the coming periods to a worker that has reported ready, instead
    /// of the one that was attached.
    ///
    /// # Errors
    ///
    /// [`AttachError`] if this generation was attached before, if it was
    /// reclaimed, or if it was not given here.
    pub fn attach(&mut self, generation: Generation) -> Result<(), AttachError> {
        if !self.unused.contains(&generation) {
            return Err(AttachError);
        }
        self.unused.retain(|unused| *unused != generation);
        self.desk.attach(Some(generation));
        Ok(())
    }

    /// Offers the coming periods to nobody. What the worker still completes
    /// will not be played. It keeps the slots it holds.
    pub fn detach(&mut self) -> Option<Generation> {
        let current = self.desk.current();
        self.desk.attach(None);
        current
    }

    /// Takes back whatever a worker held that is proven to be gone, and
    /// detaches it if it was attached. Returns whether its generation was
    /// given here and not reclaimed before.
    pub fn reclaim(&mut self, gone: Gone) -> bool {
        let Gone(generation) = gone;
        if self.desk.is_gone(generation) {
            return false;
        }
        if self.desk.current() == Some(generation) {
            self.desk.attach(None);
        }
        self.unused.retain(|unused| *unused != generation);
        self.desk.dismiss(generation);
        true
    }

    /// The attached generation and the frames it owes: the length of the
    /// periods it left without a result since its last one.
    pub fn owed(&self) -> Option<(Generation, u64)> {
        self.desk.owed()
    }

    /// The attached generation, if it owes the hang limit or more. What to do
    /// about it is up to the caller. A worker that never gets to an offer in
    /// time looks the same as a hung one.
    pub fn hung(&self) -> Option<Generation> {
        let (generation, owed) = self.owed()?;
        (owed >= self.hang_limit).then_some(generation)
    }

    /// What the callback has counted.
    pub fn counters(&self) -> Counters {
        self.desk.tally.read()
    }

    /// Takes the callback's endpoint back after the device has stopped. A take
    /// that was still going ends after the last period, and an armed one is
    /// cancelled.
    ///
    /// Only this frees the memory of the callback, and it waits for nobody: a
    /// worker that holds a slot keeps its own hold on the region.
    pub fn close<P>(&mut self, callback: Callback<R, P>) {
        drop(callback);
    }
}

/// What a stop did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stop {
    /// The take had not started, and it never will.
    Cancelled,
    /// The take ends with the last period presented to it.
    Ending,
}

/// Proof that the worker of a generation can touch the region no more.
///
/// A timeout is no proof. A worker that is only slow, or that a scheduler has
/// not run for a while, may still write into the slot it holds.
#[derive(Debug)]
pub struct Gone(Generation);

impl Gone {
    /// The worker itself came back. A generation has only one, so nobody else
    /// touches its slots.
    pub fn returned<R>(worker: Worker<R>) -> Self
    where
        R: Region,
    {
        Self(worker.generation())
    }

    /// Waits for the thread that owned the worker of a generation, and passes
    /// on what the thread returned. A panic is an end like any other.
    pub fn joined<T>(generation: Generation, thread: JoinHandle<T>) -> (Self, thread::Result<T>) {
        let result = thread.join();
        (Self(generation), result)
    }

    /// The word of somebody who has a proof of their own: that the process of
    /// the worker was reaped, or that the worker was never started.
    ///
    /// Nothing here can check it. If it is wrong, two sides write into one slot
    /// and the output is garbled.
    pub fn vouched(generation: Generation) -> Self {
        Self(generation)
    }
}

/// Why a take was not armed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArmError {
    /// No input was selected.
    NoInput,
    /// The device has no such input.
    UnknownInput(usize),
    /// The input was selected twice.
    RepeatedInput(usize),
    /// The take before is still armed, or its consumer has not released it. A
    /// consumer that was dropped never does.
    NotReleased,
    /// The device has stopped, so no period will come.
    DeviceStopped,
}

impl fmt::Display for ArmError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoInput => write!(formatter, "a take needs an input"),
            Self::UnknownInput(input) => write!(formatter, "the device has no input {input}"),
            Self::RepeatedInput(input) => write!(formatter, "input {input} is selected twice"),
            Self::NotReleased => write!(formatter, "the take before was not released"),
            Self::DeviceStopped => write!(formatter, "the device has stopped"),
        }
    }
}

impl std::error::Error for ArmError {}

/// No take is armed, or the one that was has ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NoTake;

impl fmt::Display for NoTake {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "no take is armed")
    }
}

impl std::error::Error for NoTake {}

/// Why there is no number for another worker.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EnlistError {
    /// So many workers are not proven to be gone that no place is left.
    TooManyWorkers,
    /// Every number of this epoch was given.
    NoneLeft,
}

impl fmt::Display for EnlistError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::TooManyWorkers => "too many workers are not known to be gone",
            Self::NoneLeft => "every generation of the epoch was used",
        })
    }
}

impl std::error::Error for EnlistError {}

/// The generation is not one that waits to be attached.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AttachError;

impl fmt::Display for AttachError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the generation does not wait to be attached")
    }
}

impl std::error::Error for AttachError {}
