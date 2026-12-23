//! Acceptance tests for A2a in scripted time. Nothing here depends on the speed
//! of a machine: the clock moves only when a test says so. The walkthrough also
//! runs with every side on a thread of its own, in the same order.
//!
//! Every frame, sample and count is a literal worked out by hand from the
//! signal 8 × frame + input, with inputs counted from 1.

// What the library must not use, a test may.
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types
)]

mod exchange;
mod hang;
mod hostile;
mod preparation;
mod script;
mod seat;
mod stage;
mod take;
mod walkthrough;
mod worker;
