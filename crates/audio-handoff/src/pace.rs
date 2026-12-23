//! How the callback tells the time inside a period, and how it waits.

use std::time::Instant;

/// The clock of a deadline, and the seam between the callback and whatever
/// wakes it.
///
/// Only the mode "same period" waits, once in a period. Everything else about
/// time is counted in device frames. Which mechanism wakes the two sides is a
/// choice of each platform.
///
/// Everything here runs on the thread of the device. It must not allocate, take
/// a lock or panic, and only [`wait`](Self::wait) may let time pass.
pub trait Pace {
    /// The readings of this clock in one second. It is asked once, at the
    /// preparation.
    fn ticks_per_second(&self) -> u64;

    /// The reading of a clock that never goes back. While the callback waits
    /// the clock has to go on, or the callback never returns.
    fn now(&mut self) -> u64;

    /// An offer was made: wakes the worker, if it has to be woken.
    fn offered(&mut self);

    /// Passes some time between two looks for a result. It may return at any
    /// moment, and it returns once the clock has reached `deadline`.
    fn wait(&mut self, deadline: u64);
}

/// Polls: nobody is woken, and between two looks the callback lets other
/// threads run.
///
/// It works on a thread and across processes. It keeps a core busy for as long
/// as the callback waits. Its clock is that of the standard library, which
/// panics if the system cannot tell the time.
#[derive(Clone, Copy, Debug)]
pub struct Polling {
    start: Instant,
}

impl Polling {
    /// A clock that counts nanoseconds from now on.
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Default for Polling {
    fn default() -> Self {
        Self::new()
    }
}

impl Pace for Polling {
    fn ticks_per_second(&self) -> u64 {
        1_000_000_000
    }

    fn now(&mut self) -> u64 {
        u64::try_from(self.start.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }

    fn offered(&mut self) {}

    fn wait(&mut self, _deadline: u64) {
        std::thread::yield_now();
    }
}
