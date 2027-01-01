use std::io::{self, Read};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use librecompose_audio_handoff::{Enlistment, Gone, Layout, Setup};
use librecompose_audio_handoff_process::{RegionFile, StartError, WorkerProcess};

use super::super::{Recorder, Report, control};
use super::protocol::{FRAMES, HELD_EXIT, POLL, READY, Status, WAIT, time_left};
use crate::temp::Temp;
use crate::{Hooks, Point, Record, Registration, Store};

pub(super) fn helper_path() -> PathBuf {
    let value = std::env::var_os("TOO_LOUD_A5_WORKER").expect("TOO_LOUD_A5_WORKER is required");
    let path = PathBuf::from(value);
    assert!(path.is_absolute(), "TOO_LOUD_A5_WORKER must be absolute");
    let path = path
        .canonicalize()
        .expect("cannot resolve TOO_LOUD_A5_WORKER");
    let profile = path
        .parent()
        .and_then(Path::parent)
        .expect("helper profile directory");
    let test = std::env::current_exe().unwrap().canonicalize().unwrap();
    assert!(
        path.ends_with("examples/dsp_worker") && test.starts_with(profile),
        "TOO_LOUD_A5_WORKER must point to the dsp_worker example for this build profile"
    );
    let metadata = path.metadata().expect("cannot inspect TOO_LOUD_A5_WORKER");
    assert!(
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0,
        "TOO_LOUD_A5_WORKER must be an executable file"
    );
    path
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum RangeEvent {
    First(Instant),
    Released,
    Second,
}

enum HoldDecision {
    Release,
    Abort,
}

struct CommitHook {
    commits: AtomicUsize,
    events: SyncSender<RangeEvent>,
    resume: Mutex<Option<Receiver<HoldDecision>>>,
}

impl Hooks for CommitHook {
    fn checkpoint_frames(&self) -> usize {
        256
    }

    fn check(&self, point: Point) -> io::Result<()> {
        if point != Point::Committed(Record::Range) {
            return Ok(());
        }
        match self.commits.fetch_add(1, Ordering::Relaxed) {
            0 => {
                let resume = self.resume.lock().unwrap().take().unwrap();
                self.events
                    .try_send(RangeEvent::First(Instant::now() + WAIT))
                    .map_err(io::Error::other)?;
                // Only the parent may expire this hold. It keeps the sender
                // through successor startup, and dropping it aborts the hold.
                if !matches!(resume.recv(), Ok(HoldDecision::Release)) {
                    return Err(io::Error::other("writer hold aborted after publication"));
                }
                self.events
                    .try_send(RangeEvent::Released)
                    .map_err(io::Error::other)
            }
            1 => self
                .events
                .try_send(RangeEvent::Second)
                .map_err(io::Error::other),
            _ => Ok(()),
        }
    }
}

pub(super) enum Role {
    First,
    Successor,
    Interrupt,
}

pub(super) struct Reaper {
    handoff: SyncSender<WorkerProcess>,
    outcome: Receiver<io::Result<(Gone, ExitStatus)>>,
    thread: JoinHandle<()>,
}

#[derive(Debug)]
pub(super) enum ReapFailure {
    Watchdog {
        error: io::Error,
        kill: io::Result<()>,
        reap: io::Result<ExitStatus>,
    },
    Wait(io::Error),
}

impl Reaper {
    pub(super) fn reserve() -> io::Result<Self> {
        let (handoff, worker) = mpsc::sync_channel::<WorkerProcess>(1);
        let (send, outcome) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("dsp-fixture-reaper".into())
            .spawn(move || {
                if let Ok(worker) = worker.recv() {
                    let _ = send.send(worker.reap());
                }
            })?;
        Ok(Self {
            handoff,
            outcome,
            thread,
        })
    }

    fn cancel(self) -> io::Result<()> {
        drop(self.handoff);
        join_before(self.thread, Instant::now() + WAIT)
    }
}

/// Owns the fixture until its writer has finished and all started children
/// have been reaped. The registration remains outstanding until true proof
/// reaches the original preparation.
pub(super) struct Fixture {
    temp: Option<Temp>,
    pub(super) recorder: Recorder,
    layout: Layout,
    file: RegionFile,
    worker: Option<WorkerProcess>,
    reaper: Option<Reaper>,
    outstanding: bool,
    first_reaped: bool,
    report_confirmed: bool,
    pub(super) start_attempts: usize,
    events: Receiver<RangeEvent>,
    release: Option<SyncSender<HoldDecision>>,
    hold_deadline: Option<Instant>,
}

impl Fixture {
    pub(super) fn new(setup: Setup, registration: &Registration) -> Self {
        let layout = setup.layout().unwrap();
        let file = RegionFile::create(layout).unwrap();
        let (events, observed) = mpsc::sync_channel(3);
        let (release, resume) = mpsc::sync_channel(1);
        let mut fixture = Self {
            temp: Some(Temp::new()),
            recorder: Recorder::prepare_in(setup, Arc::new(file.map().unwrap())).unwrap(),
            layout,
            file,
            worker: None,
            reaper: None,
            outstanding: false,
            first_reaped: false,
            report_confirmed: false,
            start_attempts: 0,
            events: observed,
            release: Some(release),
            hold_deadline: None,
        };
        let store = Store::new(fixture.path(), registration.lineage).with_hooks(CommitHook {
            commits: AtomicUsize::new(0),
            events,
            resume: Mutex::new(Some(resume)),
        });
        fixture
            .recorder
            .arm(&store, registration.clone(), FRAMES)
            .unwrap();
        fixture
    }

    pub(super) fn path(&self) -> &Path {
        self.temp.as_ref().unwrap().path()
    }

    pub(super) fn expect_range(&self, expected: RangeEvent) {
        assert_eq!(self.next_range(), expected);
    }

    fn next_range(&self) -> RangeEvent {
        let deadline = Instant::now() + WAIT;
        self.events
            .recv_timeout(time_left(deadline).unwrap())
            .expect("writer range event")
    }

    pub(super) fn release_writer(&mut self) {
        self.decide_hold(HoldDecision::Release)
            .expect("writer still held");
        self.expect_range(RangeEvent::Released);
    }

    pub(super) fn hold_writer(&mut self) -> Instant {
        let RangeEvent::First(deadline) = self.next_range() else {
            panic!("expected the first committed range");
        };
        self.hold_deadline = Some(deadline);
        deadline
    }

    fn decide_hold(&mut self, decision: HoldDecision) -> io::Result<()> {
        self.hold_deadline = None;
        self.release
            .take()
            .ok_or_else(|| io::Error::other("writer hold already decided"))?
            .try_send(decision)
            .map_err(io::Error::other)
    }

    pub(super) fn start_worker(&mut self, helper: &Path, role: Role) -> io::Result<Enlistment> {
        self.start_worker_with(helper, role, Instant::now, Reaper::reserve)
    }

    pub(super) fn start_worker_with(
        &mut self,
        helper: &Path,
        role: Role,
        now: impl FnOnce() -> Instant,
        reserve: impl FnOnce() -> io::Result<Reaper>,
    ) -> io::Result<Enlistment> {
        assert!(!self.outstanding && self.worker.is_none() && self.reaper.is_none());
        let role = match role {
            Role::First => "first",
            Role::Interrupt => "interrupt",
            Role::Successor => {
                self.grant_successor(now)?;
                "successor"
            }
        };
        self.reaper = Some(reserve()?);
        let enlisted = control(&self.recorder.control).enlist();
        let enlistment = match enlisted {
            Ok(enlistment) => enlistment,
            Err(error) => {
                self.cancel_reaper()?;
                return Err(io::Error::other(error));
            }
        };
        self.outstanding = true;
        let generation = enlistment.generation().get();
        let mut command = Command::new(helper);
        command.env_clear().arg(role).args([
            generation.to_string(),
            self.layout.inputs().to_string(),
            self.layout.outputs().to_string(),
            self.layout.slots().to_string(),
            self.layout.slot_frames().to_string(),
        ]);
        self.start_attempts += 1;
        match WorkerProcess::start(command, &self.file, &enlistment) {
            Ok(worker) => self.worker = Some(worker),
            Err(StartError::NotStarted(failed)) => {
                self.outstanding = !control(&self.recorder.control).reclaim(failed.gone);
                self.cancel_reaper()?;
                return Err(failed.error);
            }
            Err(StartError::Unavailable) => {
                self.cancel_reaper()?;
                return Err(io::Error::other("worker registration is unavailable"));
            }
        }
        self.expect_status([READY, generation.into(), 0, 0, 0]);
        control(&self.recorder.control).attach(&enlistment).unwrap();
        Ok(enlistment)
    }

    fn grant_successor(&mut self, now: impl FnOnce() -> Instant) -> io::Result<()> {
        if !self.first_reaped
            || self.recorder.has_fault()
            || self
                .recorder
                .writer
                .as_ref()
                .is_none_or(JoinHandle::is_finished)
        {
            return Err(io::Error::other(
                "successor requires a reaped first child and active writer",
            ));
        }
        let deadline = self
            .hold_deadline
            .take()
            .ok_or_else(|| io::Error::other("successor requires the first committed range hold"))?;
        if now() >= deadline {
            self.decide_hold(HoldDecision::Abort)?;
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "writer hold expired before replacement",
            ));
        }
        // The writer is blocked on our sole sender. The grant remains valid
        // until we release it after callback 3 or abort on unwind.
        Ok(())
    }

    fn cancel_reaper(&mut self) -> io::Result<()> {
        if let Some(reaper) = self.reaper.take() {
            reaper.cancel()?;
        }
        Ok(())
    }

    pub(super) fn expect_status(&self, expected: Status) {
        let mut line = self.worker.as_ref().unwrap().line();
        let deadline = Instant::now() + WAIT;
        let mut bytes = [0; 40];
        let mut remaining = bytes.as_mut_slice();
        while !remaining.is_empty() {
            line.set_read_timeout(Some(time_left(deadline).expect("worker status deadline")))
                .unwrap();
            match line.read(remaining) {
                Ok(0) => panic!("worker status line closed before record {expected:?}"),
                Ok(count) => remaining = &mut remaining[count..],
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => panic!("worker status read for {expected:?}: {error}"),
            }
        }
        let words = bytes.as_chunks::<8>().0;
        let actual: Status = std::array::from_fn(|index| u64::from_le_bytes(words[index]));
        assert_eq!(actual, expected);
    }

    pub(super) fn expect_exit(&mut self, expected: u8) {
        let actual = match self.reap_worker_with(UnixStream::try_clone) {
            Ok(status) => status,
            Err(ReapFailure::Wait(error)) => panic!("prove worker exit: {error}"),
            Err(error) => panic!("prove worker exit: {error:?}"),
        };
        assert_eq!(
            actual.code(),
            Some(expected.into()),
            "worker exit was {actual}"
        );
        if expected == HELD_EXIT {
            self.first_reaped = true;
        }
    }

    pub(super) fn expect_worker_eof(&self) {
        let deadline = Instant::now() + WAIT;
        let mut line = self.worker.as_ref().unwrap().line();
        loop {
            line.set_read_timeout(Some(time_left(deadline).expect("worker EOF deadline")))
                .unwrap();
            match line.read(&mut [0]) {
                Ok(0) => break,
                Ok(_) => panic!("unexpected status after final worker record"),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => panic!("worker EOF read: {error}"),
            }
        }
    }

    pub(super) fn reap_worker_with(
        &mut self,
        duplicate: impl FnOnce(&UnixStream) -> io::Result<UnixStream>,
    ) -> std::result::Result<ExitStatus, ReapFailure> {
        let worker = self.worker.as_mut().expect("owned worker");
        match duplicate(worker.line()) {
            Ok(abort_line) => self
                .transfer_and_reap(Some(&abort_line))
                .map_err(ReapFailure::Wait),
            Err(error) => {
                let kill = worker.kill();
                let reap = self.transfer_and_reap(None);
                Err(ReapFailure::Watchdog { error, kill, reap })
            }
        }
    }

    fn transfer_and_reap(&mut self, abort_line: Option<&UnixStream>) -> io::Result<ExitStatus> {
        let Reaper {
            handoff,
            outcome,
            thread,
        } = match self.reaper.take() {
            Some(reserved) => reserved,
            // Cleanup can retry reservation if the original transfer failed.
            None => Reaper::reserve()?,
        };
        let process = self
            .worker
            .take()
            .ok_or_else(|| io::Error::other("no owned worker"))?;
        if let Err(TrySendError::Full(worker) | TrySendError::Disconnected(worker)) =
            handoff.try_send(process)
        {
            self.worker = Some(worker);
            drop(handoff);
            join_before(thread, Instant::now() + WAIT)?;
            return Err(io::Error::other("reserved reaper refused the owned worker"));
        }
        drop(handoff);
        let mut deadline = Instant::now() + WAIT;
        let mut timed_out = false;
        let result = match (outcome.recv_timeout(time_left(deadline)?), abort_line) {
            (Err(RecvTimeoutError::Timeout), Some(line)) => {
                timed_out = true;
                let _ = line.shutdown(Shutdown::Write);
                deadline = Instant::now() + WAIT;
                outcome.recv_timeout(time_left(deadline)?)
            }
            (other, _) => other,
        };
        join_before(thread, deadline)?;
        let (gone, status) = result.map_err(io::Error::other)??;
        self.outstanding = !control(&self.recorder.control).reclaim(gone);
        if self.outstanding || timed_out {
            return Err(io::Error::other(
                "worker reap exceeded its deadline or reclaim failed",
            ));
        }
        Ok(status)
    }

    pub(super) fn finish_writer(&mut self) -> Report {
        self.assert_no_worker();
        self.recorder.close();
        let report = self.recorder.join();
        self.shutdown_writer().expect("finish writer thread");
        let report = report.expect("receive writer report");
        self.report_confirmed = report.error.is_none() && report.cleanup_error.is_none();
        report
    }

    pub(super) fn assert_no_worker(&self) {
        assert!(!self.outstanding && self.worker.is_none() && self.reaper.is_none());
    }

    fn shutdown_writer(&mut self) -> io::Result<()> {
        self.recorder.close();
        drop(self.recorder.commands.take());
        if let Some(writer) = self.recorder.writer.take() {
            join_before(writer, Instant::now() + WAIT)?;
        }
        Ok(())
    }

    pub(super) fn remove(mut self) {
        assert!(self.report_confirmed && self.recorder.writer.is_none());
        self.assert_no_worker();
        let temp = self.temp.take().expect("owned fixture");
        let path = temp.path().to_owned();
        drop(self);
        drop(temp);
        assert!(
            matches!(path.symlink_metadata(), Err(error) if error.kind() == io::ErrorKind::NotFound),
            "fixture was retained at {}",
            path.display()
        );
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        drop(self.release.take());
        if let Some(worker) = self.worker.as_mut() {
            let kill = worker.kill();
            // The owned handle can be killed and handed over without another
            // attempt to allocate a watchdog descriptor.
            match self.transfer_and_reap(None) {
                Ok(status)
                    if status.signal() == Some(nix::libc::SIGKILL)
                        || status.success()
                        || status.code() == Some(HELD_EXIT.into()) => {}
                result => eprintln!("DSP fixture cleanup: kill {kill:?}, reap {result:?}"),
            }
        }
        if let Err(error) = self.cancel_reaper() {
            eprintln!("DSP fixture reaper cleanup: {error}");
        }
        if let Err(error) = self.shutdown_writer() {
            eprintln!("DSP fixture writer cleanup: {error}");
        }
        if let Some(temp) = self.temp.take() {
            eprintln!(
                "preserving unresolved DSP fixture at {}",
                temp.path().display()
            );
            // Only explicit verified success may remove the fixture.
            std::mem::forget(temp);
        }
    }
}

fn join_before(thread: thread::JoinHandle<()>, deadline: Instant) -> io::Result<()> {
    while !thread.is_finished() {
        thread::sleep(POLL.min(time_left(deadline)?));
    }
    thread
        .join()
        .map_err(|_| io::Error::other("DSP fixture thread panicked"))
}
