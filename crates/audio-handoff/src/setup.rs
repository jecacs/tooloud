//! What is fixed before the first period of a device epoch.

use std::fmt;
use std::num::NonZeroU64;
use std::sync::Arc;

use crate::capture::{Recorder, Tape};
use crate::desk::Desk;
use crate::exchange::{Exchange, Timing};
use crate::hang::MOST_OWED;
use crate::region::MAX_SAMPLES;
use crate::{Callback, Consumer, Control, Layout, Pace, Region};

/// Names the time in which a device keeps its rate, its channels and its
/// counter. A device that changes one of them starts a new epoch, and that
/// needs a new preparation.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Epoch(pub u64);

/// When the device plays the result of a period.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    /// In the same period. The callback waits for the result until so many
    /// percent of the period have passed since it started, from 1 to 99.
    SamePeriod {
        /// The budget of a period in percent of its length.
        budget_percent: u8,
    },
    /// One period later. The callback looks once, when it starts, and never
    /// waits.
    OnePeriodLater,
}

/// Everything that is fixed for a device epoch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Setup {
    /// The device epoch, as the consumer will learn it.
    pub epoch: Epoch,
    /// The frames that the device presents in a second.
    pub rate: u32,
    /// The input channels of the device.
    pub inputs: usize,
    /// The output channels of the device.
    pub outputs: usize,
    /// The frames that capture can hold until the consumer reads them.
    pub queue_frames: usize,
    /// The periods that can be out with workers at once, at least two.
    pub slots: usize,
    /// The frames of the longest period that a worker can be offered.
    pub slot_frames: usize,
    /// When a result is played.
    pub mode: Mode,
    /// The frames that a take goes on after the last renewal.
    pub lease: u64,
    /// The frames that a worker may owe before it counts as hung. More than a
    /// slot: one period later, a worker that answers every period always owes
    /// the last one.
    pub hang_limit: u64,
}

/// The endpoints of a prepared handoff, one for each side.
#[derive(Debug)]
pub struct Handoff<R, P> {
    /// For the device.
    pub callback: Callback<R, P>,
    /// For whoever arms takes and looks after workers.
    pub control: Control<R>,
    /// For whoever keeps the takes.
    pub consumer: Consumer,
}

impl Setup {
    /// The region that this setup needs.
    ///
    /// # Errors
    ///
    /// [`SetupError`] names what is wrong with the channels or the slots.
    pub fn layout(&self) -> Result<Layout, SetupError> {
        Layout::new(self.inputs, self.outputs, self.slots, self.slot_frames)
    }

    /// Checks everything, then allocates everything that the epoch will need,
    /// and prepares the region. The callback and control each keep a handle to
    /// it, so an [`Arc`] is what most callers pass.
    ///
    /// The region has to be new, with zero in every word. The numbers of the
    /// generations and of the periods start again here, so a worker that still
    /// has a slot of an earlier epoch could answer an offer of this one.
    ///
    /// # Errors
    ///
    /// [`SetupError`] names the first thing that makes no sense. Nothing was
    /// allocated then, and the region is as it was.
    pub fn prepare<R: Region + Clone, P: Pace>(
        &self,
        region: R,
        pace: P,
    ) -> Result<Handoff<R, P>, SetupError> {
        if self.rate == 0 {
            return Err(SetupError::Rate);
        }
        let layout = self.layout()?;
        if self.queue_frames == 0 {
            return Err(SetupError::Queue);
        }
        match self.queue_frames.checked_mul(self.inputs) {
            Some(samples) if samples <= MAX_SAMPLES => {}
            _ => return Err(SetupError::TooLarge),
        }
        if self.lease == 0 {
            return Err(SetupError::Lease);
        }
        if self.hang_limit <= self.slot_frames as u64 || self.hang_limit > MOST_OWED {
            return Err(SetupError::HangLimit);
        }
        let timing = self.timing(&pace)?;
        if !layout.fits(&region) {
            return Err(SetupError::Region);
        }
        if region.words().iter().any(|word| word.load() != 0) {
            return Err(SetupError::UsedRegion);
        }

        layout.stamp(&region);
        let tape = Arc::new(Tape::new(self));
        let desk = Arc::new(Desk::new());
        let recorder = Recorder::new(self);
        let exchange = Exchange::new(layout, timing);
        let control = Control::new(
            region.clone(),
            layout,
            Arc::clone(&tape),
            Arc::clone(&desk),
            self,
        );
        Ok(Handoff {
            callback: Callback::new(
                region,
                pace,
                Arc::clone(&tape),
                desk,
                recorder,
                exchange,
                layout,
            ),
            control,
            consumer: Consumer::new(tape),
        })
    }

    /// When a result has to be there, by the clock of the callback.
    pub(crate) fn timing<P: Pace>(&self, pace: &P) -> Result<Timing, SetupError> {
        let percent = match self.mode {
            Mode::OnePeriodLater => return Ok(Timing::OnePeriodLater),
            Mode::SamePeriod { budget_percent } => budget_percent,
        };
        if !(1..=99).contains(&percent) {
            return Err(SetupError::Budget);
        }
        let ticks = pace.ticks_per_second().checked_mul(u64::from(percent));
        let ticks = ticks.ok_or(SetupError::Clock)?;
        let frames = NonZeroU64::new(u64::from(self.rate) * 100).ok_or(SetupError::Rate)?;
        // Every other period that is offered is shorter than this one.
        match ticks.checked_mul(self.slot_frames as u64) {
            Some(longest) if longest / frames > 0 => {
                Ok(Timing::SamePeriod(Budget { ticks, frames }))
            }
            _ => Err(SetupError::Clock),
        }
    }
}

/// The part of a period in which its result has to come: so many ticks for so
/// many frames.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Budget {
    ticks: u64,
    frames: NonZeroU64,
}

impl Budget {
    /// The budget of a period. For one that fits a slot, the preparation has
    /// checked that the product fits too.
    pub(crate) fn of(self, frames: usize) -> u64 {
        self.ticks.saturating_mul(frames as u64) / self.frames
    }
}

/// Why a setup was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetupError {
    /// The device presents no frames.
    Rate,
    /// There is no input or no output channel.
    Channels,
    /// The capture queue holds no frame.
    Queue,
    /// A slot holds no frame.
    Slot,
    /// There are fewer than two slots, or more than 64.
    Slots,
    /// The budget is not a part of the period.
    Budget,
    /// A take would end before its first frame.
    Lease,
    /// The hang limit is not longer than a slot, or longer than a worker can
    /// owe.
    HangLimit,
    /// The queue or the region would have more samples than allowed.
    TooLarge,
    /// The clock is too coarse or too fine to measure the budget.
    Clock,
    /// The memory for the region has another size.
    Region,
    /// The memory for the region is not new. A worker of the epoch that had it
    /// may still write into it.
    UsedRegion,
}

impl fmt::Display for SetupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Rate => "the device has no frame rate",
            Self::Channels => "there is no input or no output channel",
            Self::Queue => "the capture queue holds no frame",
            Self::Slot => "a slot holds no frame",
            Self::Slots => "an exchange has 2 to 64 slots",
            Self::Budget => "the budget of a period is 1 to 99 percent of it",
            Self::Lease => "the lease of a take is empty",
            Self::HangLimit => "the hang limit has to be longer than a slot",
            Self::TooLarge => "the queue or the region is too large",
            Self::Clock => "the clock cannot measure the budget",
            Self::Region => "the memory of the region has another size",
            Self::UsedRegion => "the memory of the region is not new",
        })
    }
}

impl std::error::Error for SetupError {}
