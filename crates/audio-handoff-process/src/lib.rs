//! The handoff of a device period to a worker in another process.
//!
//! The rules are those of [`librecompose_audio_handoff`], and it is the same
//! code that applies them. This crate adds what safe Rust cannot do, or what
//! only makes sense between processes:
//!
//! - [`RegionFile`] and [`Mapping`]: the region in memory that two processes
//!   share.
//! - [`WorkerProcess`]: a worker that can be killed, and the proof that it is
//!   gone, without which nobody uses its slot again.
//! - [`from_starter`]: the other side of it, which ends a worker whose starter
//!   is gone.
//!
//! All `unsafe` code of the handoff is here: the mapping, one line that closes
//! a file, and the allocator with which the tests count what a thread
//! allocates.
//!
//! What watches a worker and decides when to kill and replace it is not here.
//! The tests have a supervisor of their own. The program `synthetic-worker` is
//! what they start: an effect that follows a plan and fails when it is told to.

#[cfg(not(all(unix, target_pointer_width = "64")))]
compile_error!("a handoff between processes is there for 64-bit Linux and macOS only");

mod mapping;
mod process;

pub use mapping::{Mapping, RegionFile};
pub use process::{NotStarted, StartError, WorkerProcess, from_starter};
