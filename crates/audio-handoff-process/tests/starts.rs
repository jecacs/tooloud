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

use librecompose_audio_handoff::{Control, Epoch, Gone, Mode, OpenWorkerError, Polling, Setup};
use librecompose_audio_handoff_process::{
    Mapping, NotStarted, RegionFile, StartError, WorkerProcess,
};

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

const SETUP: Setup = Setup {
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

fn prepared() -> (RegionFile, Control<Arc<Mapping>>) {
    let layout = SETUP.layout().expect("it is valid");
    let file = RegionFile::create(layout).expect("there is room for a region");
    let region = Arc::new(file.map().expect("it can be mapped"));
    let prepared = SETUP.prepare(region, Polling::new());
    (file, prepared.expect("it is valid").control)
}

#[test]
fn no_start_leaves_anything_behind() {
    let _alone = alone();
    let (file, mut control) = prepared();
    let before = open();

    // More than there are places for generations. A start that failed gives its
    // place back.
    for _ in 0..100 {
        let enlistment = control.enlist().expect("a place is free");
        let started = WorkerProcess::start(no_program(), &file, &enlistment);
        let StartError::NotStarted(NotStarted { gone, error }) =
            started.expect_err("there is no such program")
        else {
            panic!("the worker should have claimed its registration");
        };
        assert_eq!(error.kind(), ErrorKind::NotFound);
        assert!(matches!(
            WorkerProcess::start(program(), &file, &enlistment),
            Err(StartError::Unavailable)
        ));
        assert!(control.reclaim(gone));
    }
    for _ in 0..100 {
        let enlistment = control.enlist().expect("a place is free");
        let worker = WorkerProcess::start(program(), &file, &enlistment);
        let (gone, _) = worker.expect("it starts").reap().expect("it ends");
        assert!(control.reclaim(gone));
    }
    assert_eq!(open(), before);
}

#[test]
fn a_line_ends_with_its_worker_while_others_are_started() {
    let _alone = alone();
    let start_many = || {
        let (file, mut control) = prepared();
        for _ in 1..=50 {
            let enlistment = control.enlist().expect("a place is free");
            let worker = WorkerProcess::start(program(), &file, &enlistment);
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

#[test]
fn a_failed_second_start_cannot_reclaim_the_running_worker() {
    let _alone = alone();
    let (file, mut control) = prepared();
    let enlistment = control.enlist().unwrap();

    // The line from the starter is bidirectional. Wait on it so the child
    // stays alive until after the second start was attempted.
    let mut waiting = Command::new("sh");
    waiting.args(["-c", "printf ready; read -r line <&1"]);
    let mut worker = WorkerProcess::start(waiting, &file, &enlistment).unwrap();
    let mut ready = [0; 5];
    worker.line().read_exact(&mut ready).unwrap();
    assert_eq!(&ready, b"ready");
    assert_eq!(
        control.open_worker(&enlistment).unwrap_err(),
        OpenWorkerError::Unavailable
    );
    control.attach(&enlistment).unwrap();
    let repeated = enlistment.clone();
    assert!(matches!(
        WorkerProcess::start(no_program(), &file, &repeated),
        Err(StartError::Unavailable)
    ));
    assert!(matches!(
        WorkerProcess::start(program(), &file, &repeated),
        Err(StartError::Unavailable)
    ));
    assert_eq!(control.owed(), Some((enlistment.generation(), 0)));
    worker.kill().unwrap();
    let (gone, status) = worker.reap().unwrap();
    assert!(!status.success());
    assert!(control.reclaim(gone));
}

#[test]
fn opening_locally_prevents_a_process_from_claiming_the_same_registration() {
    let _alone = alone();
    let (file, mut control) = prepared();
    let enlistment = control.enlist().unwrap();
    let worker = control.open_worker(&enlistment).unwrap();

    assert!(matches!(
        WorkerProcess::start(no_program(), &file, &enlistment),
        Err(StartError::Unavailable)
    ));
    control.attach(&enlistment).unwrap();
    assert!(control.reclaim(Gone::returned(worker).unwrap()));
}

#[test]
fn a_never_started_worker_cannot_start_after_reclaim() {
    let _alone = alone();
    let (file, mut control) = prepared();
    let enlistment = control.enlist().unwrap();
    assert!(control.reclaim(Gone::vouched(enlistment.clone())));
    assert!(matches!(
        WorkerProcess::start(program(), &file, &enlistment),
        Err(StartError::Unavailable)
    ));
}
