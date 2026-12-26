//! A worker with a synthetic effect, which the tests start and kill.

#[path = "../../tests/rig/mod.rs"]
mod rig;

use std::process::ExitCode;

use rig::counting::Counting;
use rig::processes::{LOSES, STARTER, lose_one, start_two, work_if_asked};

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn main() -> ExitCode {
    work_if_asked();
    let mut arguments = std::env::args();
    let program = arguments.next().unwrap_or_default();
    let Err(error) = match arguments.next().as_deref() {
        Some(STARTER) => start_two(program.into()),
        Some(LOSES) => lose_one(program.into()),
        _ => Err("only a test starts this program".into()),
    };
    eprintln!("{error}");
    ExitCode::FAILURE
}
