//! The handoff of one device period: the dry input goes to a recorder first,
//! then a bounded exchange with a worker that may fail.
//!
//! A musician records a guitar through an effect. If the effect stalls or dies
//! in the middle of a take, the take is whole, and every report says whether
//! the output of its period played or was silent.
//!
//! # The four sides
//!
//! [`Setup::prepare`] checks and allocates everything for one device epoch and
//! returns three endpoints. A [`Worker`] opens the fourth one by itself.
//!
//! - The device calls [`Callback::period`] for every period. The call copies
//!   the input to capture, offers the period to the attached worker, and plays
//!   either the block that this worker made for exactly this offer or silence.
//!   It allocates nothing, takes no lock and never waits past the deadline.
//! - [`Control`] arms takes and renews their lease, and it attaches, detaches
//!   and reclaims workers by their [`Enlistment`].
//! - The [`Consumer`] reads the take: its start, its frames in order, every gap
//!   and its end. A file writer will stand here.
//! - A [`Worker`] takes a period, reads its inputs, writes its outputs and
//!   completes it. It may live on a thread or in another process.
//!
//! The callback and the workers share one flat [`Region`] of atomic words and
//! samples. Through it a worker can garble the sound that plays and nothing
//! else: the capture queue is not in it, and the callback compares what it reads
//! there and never uses it as an index or a length.
//!
//! # Example
//!
//! Here every side has its turn on one thread, and the result of a period plays
//! one period later.
//!
//! ```
//! use std::sync::Arc;
//!
//! use librecompose_audio_handoff::{
//!     Captured, Epoch, Mode, Output, Polling, Report, Setup, SharedRegion, TakeId,
//! };
//!
//! let setup = Setup {
//!     epoch: Epoch(1),
//!     rate: 48_000,
//!     inputs: 1,
//!     outputs: 1,
//!     queue_frames: 1_024,
//!     slots: 2,
//!     slot_frames: 64,
//!     mode: Mode::OnePeriodLater,
//!     lease: 48_000,
//!     hang_limit: 9_600,
//! };
//! let layout = setup.layout()?;
//! let region = Arc::new(SharedRegion::new(layout));
//! let mut handoff = setup.prepare(region, Polling::new())?;
//!
//! // Control attaches a worker once it is ready, and arms a take on input 0.
//! let enlistment = handoff.control.enlist()?;
//! let mut worker = handoff.control.open_worker(&enlistment)?;
//! handoff.control.attach(&enlistment)?;
//! handoff.control.arm(TakeId(7), &[0])?;
//!
//! // The device presents frames 0 to 63. There is nothing to play yet.
//! let guitar = [0.25; 64];
//! let mut monitor = [1.0; 64];
//! handoff.callback.period(0, 64, &[&guitar], &mut [&mut monitor]);
//! assert_eq!(monitor, [0.0; 64]);
//!
//! // The worker takes the period and makes it louder.
//! let given = worker.take().ok_or("a period is offered")?;
//! assert_eq!((given.first, given.frames), (0, 64));
//! let mut block = [0.0; 64];
//! worker.input(0, &mut block);
//! worker.output(0, &block.map(|sample| 2.0 * sample));
//! worker.complete();
//!
//! // The next period plays the result.
//! let report = handoff.callback.period(64, 64, &[&guitar], &mut [&mut monitor]);
//! let played = Output::Played { generation: enlistment.generation(), sequence: 0 };
//! assert!(matches!(report, Report::Period(period) if period.output == played));
//! assert_eq!(monitor, [0.5; 64]);
//!
//! // The take has the dry signal of both periods, with their frame numbers.
//! assert!(matches!(handoff.consumer.read(1_024), Some(Captured::Began(_))));
//! let Some(Captured::Frames(frames)) = handoff.consumer.read(1_024) else {
//!     return Err("two periods were admitted".into());
//! };
//! assert_eq!((frames.first, frames.samples.to_vec()), (0, vec![0.25; 128]));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

// R1: neither the callback nor a worker that holds a period may panic, wait for
// a lock, print or touch a file. Nothing in this crate has to, so the lints hold
// for all of it. `clippy.toml` beside the crate names the types and functions.
#![cfg_attr(
    not(test),
    deny(
        clippy::arithmetic_side_effects,
        clippy::disallowed_macros,
        clippy::disallowed_methods,
        clippy::disallowed_types,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::print_stderr,
        clippy::print_stdout,
        clippy::string_slice,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_used
    )
)]
#![cfg_attr(
    test,
    allow(
        clippy::disallowed_macros,
        clippy::disallowed_methods,
        clippy::disallowed_types
    )
)]

mod callback;
mod capture;
mod control;
mod counters;
mod desk;
mod exchange;
mod hang;
mod pace;
mod region;
mod setup;
mod slot;
#[cfg(test)]
mod walk;
mod worker;

pub use callback::{Callback, Capture, Fault, Output, PeriodReport, Report, Silence};
pub use capture::{Captured, Consumer, End, Frames, TakeId, TakeStart};
pub use control::{
    ArmError, AttachError, Control, EnlistError, Enlistment, Gone, NoTake, OpenWorkerError, Stop,
};
pub use counters::Counters;
pub use pace::{Pace, Polling};
pub use region::{ForeignRegion, LAYOUT_VERSION, Layout, Region, Sample, SharedRegion, Word};
pub use setup::{Epoch, Handoff, Mode, Setup, SetupError};
pub use slot::Generation;
pub use worker::{Given, Worker};
