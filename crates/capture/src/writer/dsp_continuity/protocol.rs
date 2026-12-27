use std::io;
use std::time::{Duration, Instant};

pub const FRAMES: usize = 256;
pub const HELD_EXIT: u8 = 42;
pub const WAIT: Duration = Duration::from_secs(8);
pub const POLL: Duration = Duration::from_millis(1);
pub const READY: u64 = 1;
pub const HELD: u64 = 2;
pub const COMPLETED: u64 = 3;

/// Record kind, generation, period sequence, first device frame and length.
/// The three period fields are zero for readiness.
pub type Status = [u64; 5];

pub fn time_left(deadline: Instant) -> io::Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "DSP fixture deadline",
        ));
    }
    Ok(remaining)
}
