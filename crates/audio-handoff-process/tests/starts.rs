//! What a start leaves behind in the process that starts workers.
//!
//! These tests look at everything that is open in this process. So they are
//! alone in it, and one of them runs after the other.

use std::fs;
use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use librecompose_audio_handoff::{Epoch, Generation, Layout, Mode, Polling, Setup};
use librecompose_audio_handoff_process::{NotStarted, RegionFile, WorkerProcess};

fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A program that finds nothing to do and ends by itself.
fn program() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_synthetic-worker"));
    command.stderr(Stdio::null());
    command
}

fn no_program() -> Command {
    Command::new(PathBuf::from("/there/is/no/such/program"))
}

/// How many files, sockets and so on are open in this process.
fn open() -> usize {
    fs::read_dir("/dev/fd")
        .expect("the system lists them")
        .count()
}

#[test]
fn no_start_leaves_anything_behind() {
    let _alone = alone();
    let setup = Setup {
        epoch: Epoch(1),
        rate: 48_000,
        inputs: 1,
        outputs: 1,
        queue_frames: 64,
        slots: 2,
        slot_frames: 64,
        mode: Mode::OnePeriodLater,
        lease: 48_000,
        hang_limit: 9_600,
    };
    let layout = setup.layout().expect("it is valid");
    let file = RegionFile::create(layout).expect("there is room for a region");
    let region = Arc::new(file.map().expect("it can be mapped"));
    let prepared = setup.prepare(region, Polling::new());
    let mut control = prepared.expect("it is valid").control;
    let before = open();

    // More than there are places for generations. A start that failed gives its
    // place back.
    for _ in 0..100 {
        let generation = control.enlist().expect("a place is free");
        let started = WorkerProcess::start(no_program(), &file, generation);
        let NotStarted { gone, error } = started.expect_err("there is no such program");
        assert_eq!(error.kind(), ErrorKind::NotFound);
        assert!(control.reclaim(gone));
    }
    for _ in 0..100 {
        let generation = control.enlist().expect("a place is free");
        let worker = WorkerProcess::start(program(), &file, generation);
        let (gone, _) = worker.expect("it starts").reap().expect("it ends");
        assert!(control.reclaim(gone));
    }
    assert_eq!(open(), before);
}

#[test]
fn a_line_ends_with_its_worker_while_others_are_started() {
    let _alone = alone();
    let layout = Layout::new(1, 1, 2, 64).expect("it is valid");
    let file = RegionFile::create(layout).expect("there is room for a region");
    let start_many = || {
        for number in 1..=50 {
            let generation = Generation::new(number).expect("they count from 1");
            let worker = WorkerProcess::start(program(), &file, generation);
            let mut worker = worker.expect("it starts");
            let line = worker.line().try_clone().expect("a handle is left");
            // At once, while other threads are still starting theirs.
            worker.kill().expect("it is a child of this process");
            worker.reap().expect("it ends");
            // Nobody else has the other end, not even for a moment.
            line.set_nonblocking(true).expect("a socket can do that");
            let rest = (&line).read(&mut [0; 64]).expect("the line is at its end");
            assert_eq!(rest, 0);
        }
    };
    thread::scope(|threads| {
        for _ in 0..8 {
            threads.spawn(start_many);
        }
    });
}
