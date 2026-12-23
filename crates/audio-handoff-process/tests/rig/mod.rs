//! A synthetic studio around the handoff.
//!
//! A device, a consumer, workers and a control side run in loops of their own,
//! and the scheduler decides the order. Each one writes down what it saw. When
//! the run is over, [`check`] compares the books. What it asserts holds in
//! every order, so it does not matter how fast the machine is or what else it
//! does.

// Each program uses its own part of this.
#![allow(dead_code)]

use std::path::Path;
use std::process::Command;

pub mod check;
pub mod consumer;
pub mod counting;
pub mod device;
pub mod effect;
pub mod noise;
pub mod processes;
pub mod signal;
pub mod supervisor;
pub mod threads;

/// A command that runs a program in which something is going to abort. A shell
/// forbids it, and whatever it starts, to leave a core dump.
pub fn that_may_abort(program: impl AsRef<Path>) -> Command {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", r#"ulimit -c 0; exec "$0" "$@""#]);
    command.arg(program.as_ref());
    command
}
