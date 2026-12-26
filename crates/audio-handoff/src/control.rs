//! The control side: takes and their lease, workers and their generations.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::thread::{self, JoinHandle};

use crate::capture::{Phase, Tape};
use crate::desk::{Desk, WORKERS};
use crate::{Callback, Counters, ForeignRegion, Generation, Layout, Region, Setup, TakeId, Worker};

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
    hang_limit: u64,
    /// The last generation that was given.
    last: u32,
    /// Generations that were given and never attached.
    unused: Vec<Generation>,
}

/// A registration for one worker in one prepared handoff.
///
/// Control and the supervisor use the registration to identify a worker.
/// The callback and any child process use its numeric [`Generation`].
#[derive(Clone, Debug)]
pub struct Enlistment(Arc<Registration>);

#[derive(Debug)]
struct Registration {
    generation: Generation,
    desk: Weak<Desk>,
    may_start: AtomicBool,
}

impl Enlistment {
    /// The number to give to the worker or compare with a callback report.
    pub fn generation(&self) -> Generation {
        self.0.generation
    }

    /// Claims the sole start for this registration.
    ///
    /// A parent-side adapter must claim before starting a worker. If the
    /// claim fails, the registration was already claimed or reclaimed.
    /// The caller needs a new registration to retry after a failed start.
    #[must_use]
    pub fn claim_start(&self) -> bool {
        self.0
            .may_start
            .compare_exchange(true, false, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    fn belongs_to(&self, desk: &Arc<Desk>) -> bool {
        std::ptr::eq(self.0.desk.as_ptr(), Arc::as_ptr(desk))
    }

    fn retire(&self) {
        self.0.may_start.store(false, Ordering::SeqCst);
    }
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
    /// [`NoTake`] if no take is armed or rolling, or its end has been claimed.
    pub fn renew(&mut self) -> Result<(), NoTake> {
        match self.tape.status().phase {
            // Arming already gives the full lease from the first period.
            Phase::Armed => Ok(()),
            Phase::Rolling if self.tape.renew() => Ok(()),
            _ => Err(NoTake),
        }
    }

    /// Stops the take. Before its first period this cancels it, and the
    /// consumer never hears of it. Otherwise it ends after the last period that
    /// the device has presented to it, when the callback sees the request or
    /// closes. A repeated stop returns [`Stop::Ending`] until the end is published.
    ///
    /// # Errors
    ///
    /// [`NoTake`] if there is no active take, or the lease or device has
    /// already claimed its end.
    pub fn stop(&mut self) -> Result<Stop, NoTake> {
        let status = self.tape.status();
        if status.phase == Phase::Armed && self.tape.advance(status, Phase::Idle) {
            return Ok(Stop::Cancelled);
        }
        // It may have started in this very moment.
        let status = self.tape.status();
        match status.phase {
            Phase::Stopping => Ok(Stop::Ending),
            Phase::Rolling if self.tape.stop(status) => Ok(Stop::Ending),
            _ => Err(NoTake),
        }
    }

    /// The frame that the device will present next: the end of its last period,
    /// and 0 before the first one.
    pub fn position(&self) -> u64 {
        self.tape.position()
    }

    /// Registers a new worker. Its number is never given again in this handoff.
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
    pub fn enlist(&mut self) -> Result<Enlistment, EnlistError> {
        for ahead in 1..=WORKERS {
            let number = self.last.saturating_add(ahead);
            let generation = Generation::new(number).ok_or(EnlistError::NoneLeft)?;
            if self.desk.admit(generation) {
                self.last = number;
                self.unused.push(generation);
                self.layout.stamp(&self.region);
                return Ok(Enlistment(Arc::new(Registration {
                    generation,
                    desk: Arc::downgrade(&self.desk),
                    may_start: AtomicBool::new(true),
                })));
            }
        }
        Err(EnlistError::TooManyWorkers)
    }

    /// Opens the worker of this registration on the local region.
    ///
    /// Call once before attachment. A worker opened here can give itself back
    /// as [`Gone::returned`].
    ///
    /// # Errors
    ///
    /// [`OpenWorkerError`] if the registration is unavailable or the worker
    /// cannot recognize the shared region.
    pub fn open_worker(&mut self, enlistment: &Enlistment) -> Result<Worker<R>, OpenWorkerError>
    where
        R: Clone,
    {
        if !self.can_attach(enlistment) {
            return Err(OpenWorkerError::Unavailable);
        }
        let region = self.region.clone();
        self.layout
            .recognize(&region)
            .map_err(OpenWorkerError::Region)?;
        if !enlistment.claim_start() {
            return Err(OpenWorkerError::Unavailable);
        }
        Ok(Worker::new(
            region,
            self.layout,
            enlistment.generation(),
            Some(enlistment.clone()),
        ))
    }

    /// Offers the coming periods to a worker that has reported ready, instead
    /// of the one that was attached.
    ///
    /// # Errors
    ///
    /// [`AttachError`] if this generation was attached before, if it was
    /// reclaimed, or if it was not given here.
    pub fn attach(&mut self, enlistment: &Enlistment) -> Result<(), AttachError> {
        if !self.can_attach(enlistment) {
            return Err(AttachError);
        }
        let generation = enlistment.generation();
        self.unused.retain(|unused| *unused != generation);
        self.desk.attach(Some(generation));
        Ok(())
    }

    fn can_attach(&self, enlistment: &Enlistment) -> bool {
        enlistment.belongs_to(&self.desk) && self.unused.contains(&enlistment.generation())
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
        let Gone(enlistment) = gone;
        let generation = enlistment.generation();
        if !enlistment.belongs_to(&self.desk) || self.desk.is_gone(generation) {
            return false;
        }
        enlistment.retire();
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

/// Proof that the worker of one registration can touch the region no more.
///
/// A timeout is no proof. A worker that is only slow, or that a scheduler has
/// not run for a while, may still write into the slot it holds.
#[derive(Debug)]
pub struct Gone(Enlistment);

impl Gone {
    /// The local worker itself came back. A registration has only one, so
    /// nobody else touches its slots.
    ///
    /// Returns `None` if the worker opened a region by number through
    /// [`Worker::open`] instead of being opened by its control.
    pub fn returned<R: Region>(worker: Worker<R>) -> Option<Self> {
        worker.into_enlistment().map(Self)
    }

    /// Waits for the thread that owned the worker of this registration, and
    /// passes on what the thread returned. A panic is an end like any other.
    ///
    /// The caller must supply the registration of the sole worker on this
    /// thread. At its end, the thread must have given up all access to the
    /// region as that worker.
    pub fn joined<T>(enlistment: Enlistment, thread: JoinHandle<T>) -> (Self, thread::Result<T>) {
        let result = thread.join();
        (Self(enlistment), result)
    }

    /// The word of somebody who has a proof of their own: that the process of
    /// the worker was reaped, or that the worker was never started.
    ///
    /// Nothing here can check it. If it is wrong, two sides write into one slot
    /// and the output is garbled.
    pub fn vouched(enlistment: Enlistment) -> Self {
        Self(enlistment)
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

/// Why a locally registered worker could not open the region.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpenWorkerError {
    /// The registration is foreign, attached, reclaimed or already claimed.
    Unavailable,
    /// The local region no longer has the prepared header.
    Region(ForeignRegion),
}

impl fmt::Display for OpenWorkerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => formatter.write_str("the registration is unavailable"),
            Self::Region(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for OpenWorkerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Unavailable => None,
            Self::Region(error) => Some(error),
        }
    }
}
