//! What happened in a device epoch, in numbers.

use std::sync::atomic::{AtomicU64, Ordering};

/// A number that only the callback changes and anybody may read.
#[derive(Debug, Default)]
pub(crate) struct Count(AtomicU64);

impl Count {
    pub(crate) fn add(&self, more: u64) {
        let count = self.0.load(Ordering::Relaxed);
        self.0.store(count.wrapping_add(more), Ordering::Relaxed);
    }

    fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

macro_rules! counters {
    ($($(#[$text:meta])* $name:ident,)*) => {
        /// What the callback has counted since the epoch began.
        ///
        /// While the callback runs, a reading may fall into the middle of a
        /// period. Between two periods the numbers fit together.
        #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
        pub struct Counters {
            $($(#[$text])* pub $name: u64,)*
        }

        #[derive(Debug, Default)]
        pub(crate) struct Tally {
            $(pub(crate) $name: Count,)*
        }

        impl Tally {
            pub(crate) fn read(&self) -> Counters {
                Counters { $($name: self.$name.get(),)* }
            }
        }
    };
}

counters! {
    /// Accepted calls with at least one frame.
    periods,
    /// Calls without a frame.
    empty,
    /// Calls that were refused whole.
    refused,
    /// Frames that the device lost between two periods.
    lost_frames,
    /// Frames that the take received.
    admitted_frames,
    /// Frames of the take that did not fit into the queue.
    dropped_frames,
    /// Frames for which the output was the fallback.
    fallback_frames,
    /// Periods that were offered to a worker.
    offered,
    /// Periods that played the block of a worker.
    played,
    /// Periods that had nothing to play yet.
    priming,
    /// Periods whose offer had no generation to go to.
    no_worker,
    /// Periods whose offer would not have fitted a slot.
    too_long,
    /// Periods whose offer found every slot with a worker.
    no_slot,
    /// Periods for whose offer no acceptable block was found in time.
    missed,
    /// Periods whose block held a NaN or an infinity.
    not_finite,
    /// Periods whose block had another length.
    other_length,
    /// Results of the attached generation that were found too late.
    late,
    /// Results that were found when their generation was no longer attached.
    stale,
    /// Offers that no worker had taken by the deadline.
    withdrawn,
    /// Slots that came back because their worker was proven to be gone.
    reclaimed,
}
