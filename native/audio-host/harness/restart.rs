//! Disposable Linux process fixture shared by the test and the example.

use std::fmt::Write as _;
use std::io::{self, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
#[cfg(test)]
use std::os::unix::process::ExitStatusExt;
use std::process::{self, Command, ExitStatus};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use librecompose_audio_handoff::{
    Control, Enlistment, Epoch, Generation, Given, Gone, Handoff, Mode, Output, PeriodReport,
    Polling, Region, Report, Setup, Silence, Worker,
};
use librecompose_audio_handoff_process::{
    Mapping, RegionFile, StartError, WorkerProcess, from_starter,
};
use librecompose_audio_host::fixtures::{assert_first, first_plan};
use librecompose_audio_host::{
    Clip, Descriptor, DeviceFrame, Executor, FrameMap, Prepared, ProcessorState, ProjectFrame,
    Recipient, Source, SourceFrame, Trace,
};

const WAIT: Duration = Duration::from_secs(5);
#[cfg(test)]
const WATCHDOG_CONTROL: Duration = Duration::from_millis(100);
const POLL: Duration = Duration::from_millis(1);
const FIRST: u64 = 1000;
const FRAMES: usize = 600;
const RESTART: u64 = FIRST + 2 * FRAMES as u64;
const CHILD_FLAG: &str = "--a3-worker";
const READY: u8 = b'R';
const MAX_STATUS: usize = 8192;
// This status is reachable only after Worker::take succeeds.
const EXIT_HELD: i32 = 73;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fixture {
    Crash,
    Dispatch,
    StallBeforeReady,
    StallDuringTrace,
    CloseBeforeTrace,
}

impl Fixture {
    fn name(self) -> &'static str {
        match self {
            Self::Crash => "exit-held",
            Self::Dispatch => "dispatch",
            Self::StallBeforeReady => "stall-before-ready",
            Self::StallDuringTrace => "stall-during-trace",
            Self::CloseBeforeTrace => "close-before-trace",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        [
            Self::Crash,
            Self::Dispatch,
            Self::StallBeforeReady,
            Self::StallDuringTrace,
            Self::CloseBeforeTrace,
        ]
        .into_iter()
        .find(|fixture| fixture.name() == name)
    }
}

fn setup() -> Setup {
    Setup {
        epoch: Epoch(1),
        rate: 48_000,
        inputs: 2,
        outputs: 2,
        queue_frames: 4096,
        slots: 2,
        slot_frames: FRAMES,
        mode: Mode::OnePeriodLater,
        lease: 48_000,
        hang_limit: 4800,
    }
}

fn handoff() -> (RegionFile, Handoff<Arc<Mapping>, Polling>) {
    let setup = setup();
    let file = RegionFile::create(setup.layout().unwrap()).unwrap();
    let handoff = setup
        .prepare(Arc::new(file.map().unwrap()), Polling::new())
        .unwrap();
    (file, handoff)
}

fn next_offer<R: Region>(worker: &mut Worker<R>) -> io::Result<Given> {
    let deadline = Instant::now() + WAIT;
    loop {
        // Every operation after a successful take belongs to the caller's held path.
        if let Some(given) = worker.take() {
            return Ok(given);
        }
        before(deadline)?;
    }
}

fn park() -> ! {
    loop {
        thread::park();
    }
}

/// Must be called before any threads are started in the child.
pub fn child_entry() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(CHILD_FLAG) {
        return;
    }
    let fixture = args
        .next()
        .as_deref()
        .and_then(Fixture::parse)
        .expect("owned fixture");
    let generation = args
        .next()
        .and_then(|value| value.parse().ok())
        .and_then(Generation::new)
        .expect("worker generation");
    let origin: u64 = args
        .next()
        .and_then(|value| value.parse().ok())
        .expect("device origin");
    assert!(matches!(origin, FIRST | RESTART) && args.next().is_none());
    let layout = setup().layout().unwrap();
    let (region, mut line) = from_starter(layout).expect("the starter gave a prepared region");
    let worker = Worker::open(region, layout, generation).expect("the worker is registered");
    line.write_all(&process::id().to_le_bytes()).unwrap();
    if fixture == Fixture::StallBeforeReady {
        park();
    }
    child_work(fixture, worker, line, origin);
}

fn child_work(
    fixture: Fixture,
    mut worker: Worker<Mapping>,
    mut line: UnixStream,
    origin: u64,
) -> ! {
    if fixture == Fixture::CloseBeforeTrace {
        line.write_all(&[READY]).unwrap();
        line.shutdown(Shutdown::Write).unwrap();
        park();
    }
    if fixture == Fixture::StallDuringTrace {
        line.write_all(&[READY]).unwrap();
        line.write_all(&2u32.to_le_bytes()).unwrap();
        line.write_all(b"x").unwrap();
        park();
    }
    let prepared = prepare();
    let acknowledgment = acknowledgment(prepared.descriptor());
    let mut executor = executor(prepared, origin);
    line.write_all(&[READY]).unwrap();
    write_packet(&mut line, &acknowledgment).unwrap();
    if fixture == Fixture::Crash {
        let _held = next_offer(&mut worker).expect("the callback offered a block");
        process::exit(EXIT_HELD);
    }
    dispatch_in_child(&mut executor, &mut worker, line, origin)
}

struct Child {
    process: Option<WorkerProcess>,
}

struct Ended {
    gone: Gone,
    status: ExitStatus,
    timed_out: bool,
}

impl Child {
    fn start(
        file: &RegionFile,
        control: &mut Control<Arc<Mapping>>,
        fixture: Fixture,
        origin: u64,
    ) -> (Self, Enlistment) {
        let enlistment = control.enlist().unwrap();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args([
            CHILD_FLAG,
            fixture.name(),
            &enlistment.generation().get().to_string(),
            &origin.to_string(),
        ]);
        let process = match WorkerProcess::start(command, file, &enlistment) {
            Ok(process) => process,
            Err(StartError::NotStarted(error)) => {
                assert!(control.reclaim(error.gone));
                panic!("disposable worker start failed: {}", error.error);
            }
            Err(StartError::Unavailable) => panic!("fresh worker registration was unavailable"),
        };
        let child = Self {
            process: Some(process),
        };
        child.line().set_nonblocking(true).unwrap();
        (child, enlistment)
    }

    fn line(&self) -> &UnixStream {
        self.process.as_ref().unwrap().line()
    }

    fn pid(&self) -> io::Result<u32> {
        let mut bytes = [0; 4];
        read_before(self.line(), &mut bytes, Instant::now() + WAIT)?;
        let pid = u32::from_le_bytes(bytes);
        if pid == 0 {
            return Err(io::Error::other("invalid disposable worker PID"));
        }
        Ok(pid)
    }

    fn ready(&self, allowance: Duration) -> io::Result<()> {
        let mut ready = [0];
        read_before(self.line(), &mut ready, Instant::now() + allowance)?;
        if ready != [READY] {
            return Err(io::Error::other("invalid disposable worker readiness"));
        }
        Ok(())
    }

    fn expect_exit(mut self, pid: u32, allowance: Duration) -> io::Result<Ended> {
        let deadline = Instant::now() + allowance;
        loop {
            match child_is_zombie(pid) {
                Ok(true) => return self.reap(false),
                Ok(false) => {
                    if before(deadline).is_err() {
                        return self.kill_and_reap(true);
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn kill_and_reap(&mut self, timed_out: bool) -> io::Result<Ended> {
        let kill = self.process.as_mut().unwrap().kill();
        self.reap(timed_out).map_err(|reap| match kill {
            Ok(()) => reap,
            Err(kill) => {
                io::Error::other(format!("worker kill failed: {kill}, reap failed: {reap}"))
            }
        })
    }

    fn reap(&mut self, timed_out: bool) -> io::Result<Ended> {
        let abort_line = self.line().try_clone()?;
        let process = self.process.take().unwrap();
        let (sender, receiver) = mpsc::sync_channel(1);
        let reaper = thread::spawn(move || {
            let _ = sender.send(process.reap());
        });
        let outcome = match receiver.recv_timeout(WAIT) {
            Ok(outcome) => outcome,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // The worker has a monitor in from_starter. This is a fallback
                // if wait fails to return after zombie observation or SIGKILL.
                let _ = abort_line.shutdown(Shutdown::Write);
                receiver.recv_timeout(WAIT).map_err(io::Error::other)?
            }
            Err(error) => return Err(io::Error::other(error)),
        };
        reaper
            .join()
            .map_err(|_| io::Error::other("disposable worker reaper panicked"))?;
        let (gone, status) = outcome?;
        Ok(Ended {
            gone,
            status,
            timed_out,
        })
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        if self.process.is_some()
            && let Err(error) = self.kill_and_reap(true)
        {
            eprintln!("disposable A3 worker cleanup failed: {error}");
        }
    }
}

fn before(deadline: Instant) -> io::Result<()> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::Error::new(
            ErrorKind::TimedOut,
            "disposable worker deadline",
        ));
    }
    thread::sleep(POLL.min(remaining));
    Ok(())
}

fn read_before(mut line: &UnixStream, mut buffer: &mut [u8], deadline: Instant) -> io::Result<()> {
    while !buffer.is_empty() {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                ErrorKind::TimedOut,
                "disposable worker status deadline",
            ));
        }
        match line.read(buffer) {
            Ok(0) => {
                return Err(io::Error::new(
                    ErrorKind::UnexpectedEof,
                    "worker status line closed",
                ));
            }
            Ok(count) => buffer = &mut buffer[count..],
            Err(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
            {
                before(deadline)?
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Scheduling hint for the blocking reap only. The child PID came from our
/// one-way fixture line and its kernel parent must still be this process.
fn child_is_zombie(pid: u32) -> io::Result<bool> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
    let (_, stat) = stat
        .rsplit_once(')')
        .ok_or_else(|| io::Error::other("invalid process stat"))?;
    let mut fields = stat.split_whitespace();
    let state = fields
        .next()
        .ok_or_else(|| io::Error::other("missing process state"))?;
    let parent = fields.next().and_then(|id| id.parse().ok());
    if parent != Some(process::id()) {
        return Err(io::Error::other("status PID is not a child of this test"));
    }
    Ok(matches!(state, "Z" | "X"))
}

#[cfg(test)]
fn assert_killed(ended: Ended, pid: u32, control: &mut Control<Arc<Mapping>>) {
    assert!(ended.timed_out);
    assert_eq!(ended.status.signal(), Some(9));
    assert!(control.reclaim(ended.gone));
    assert!(matches!(child_is_zombie(pid), Err(error) if error.kind() == ErrorKind::NotFound));
}

#[cfg(test)]
pub fn readiness_timeout_kills_and_reaps_only_the_child() {
    let (file, mut handoff) = handoff();
    let (mut child, enlistment) = Child::start(
        &file,
        &mut handoff.control,
        Fixture::StallBeforeReady,
        FIRST,
    );
    let pid = child.pid().unwrap();
    assert_eq!(
        child.ready(WATCHDOG_CONTROL).unwrap_err().kind(),
        ErrorKind::TimedOut
    );
    assert!(!child_is_zombie(pid).unwrap());
    let ended = child.kill_and_reap(true).unwrap();
    assert_killed(ended, pid, &mut handoff.control);
    assert!(handoff.control.attach(&enlistment).is_err());
}

#[cfg(test)]
pub fn eof_while_alive_still_requires_the_watchdog_and_reap() {
    let (file, mut handoff) = handoff();
    let (child, enlistment) = Child::start(
        &file,
        &mut handoff.control,
        Fixture::CloseBeforeTrace,
        FIRST,
    );
    let pid = child.pid().unwrap();
    child.ready(WAIT).unwrap();
    assert_eq!(
        read_packet(child.line(), WAIT).unwrap_err().kind(),
        ErrorKind::UnexpectedEof
    );
    assert!(!child_is_zombie(pid).unwrap());
    let ended = child.expect_exit(pid, WATCHDOG_CONTROL).unwrap();
    assert_killed(ended, pid, &mut handoff.control);
    assert!(handoff.control.attach(&enlistment).is_err());
}

#[cfg(test)]
pub fn incomplete_trace_times_out_and_reaps_the_live_child() {
    let (file, mut handoff) = handoff();
    let (mut child, _) = Child::start(
        &file,
        &mut handoff.control,
        Fixture::StallDuringTrace,
        FIRST,
    );
    let pid = child.pid().unwrap();
    child.ready(WAIT).unwrap();
    assert_eq!(
        read_packet(child.line(), WATCHDOG_CONTROL)
            .unwrap_err()
            .kind(),
        ErrorKind::TimedOut
    );
    assert!(!child_is_zombie(pid).unwrap());
    let ended = child.kill_and_reap(true).unwrap();
    assert_killed(ended, pid, &mut handoff.control);
}

fn write_packet(line: &mut UnixStream, message: &str) -> io::Result<()> {
    assert!(message.len() <= MAX_STATUS);
    line.write_all(&(message.len() as u32).to_le_bytes())?;
    line.write_all(message.as_bytes())
}

fn read_packet(line: &UnixStream, allowance: Duration) -> io::Result<String> {
    let deadline = Instant::now() + allowance;
    let mut length = [0; 4];
    read_before(line, &mut length, deadline)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_STATUS {
        return Err(io::Error::other(
            "disposable worker packet exceeds its bound",
        ));
    }
    let mut bytes = vec![0; length];
    read_before(line, &mut bytes, deadline)?;
    String::from_utf8(bytes).map_err(io::Error::other)
}

fn prepare() -> Prepared {
    let mut plan = first_plan();
    plan.descriptor.epoch = setup().epoch;
    plan.descriptor.sources.push(Source {
        id: 67,
        rate: 48_000,
        frames: 480,
    });
    plan.clips.push(Clip {
        source: 67,
        target: Recipient::Second,
        at: ProjectFrame(1224),
        source_start: SourceFrame(15),
        frames: 80,
    });
    Prepared::new(plan).unwrap()
}

const STATE: ProcessorState = ProcessorState {
    gain: 3,
    align_branches: false,
};

fn acknowledgment(descriptor: &Descriptor) -> String {
    format!("{descriptor:?} {STATE:?}")
}

fn executor(prepared: Prepared, origin: u64) -> Executor {
    let mapping = FrameMap {
        device: DeviceFrame(origin),
        project: ProjectFrame(FIRST as i64),
    };
    Executor::new(prepared, mapping, STATE).unwrap()
}

fn normalized(executor: &Executor, origin: u64) -> String {
    let mut trace = String::new();
    for record in executor.trace() {
        match record {
            Trace::Block {
                device,
                project,
                frames,
                quarter,
                tempo_qpm,
                meter,
            } => {
                let offset = device.0.checked_sub(origin).unwrap();
                writeln!(
                    trace,
                    "device+{offset} project={} length={frames} quarter={}/{} tempo={tempo_qpm} meter={}/{}",
                    project.0,
                    quarter.numerator(),
                    quarter.denominator(),
                    meter.0,
                    meter.1,
                )
                .unwrap();
            }
            other => writeln!(trace, "{other:?}").unwrap(),
        }
    }
    writeln!(trace, "readback {:?}", executor.readback()).unwrap();
    trace
}

fn dispatch_in_child(
    executor: &mut Executor,
    worker: &mut Worker<Mapping>,
    mut line: UnixStream,
    origin: u64,
) -> ! {
    let deadline = Instant::now() + WAIT;
    let completed = loop {
        if let Some(completed) = executor.run(worker) {
            break completed;
        }
        before(deadline).expect("the callback offered the first replacement block");
    };
    assert!(completed.returned && completed.status.is_ok());
    assert_eq!(
        (
            completed.given.first,
            completed.given.frames,
            completed.given.passed_by
        ),
        (origin, FRAMES, 0)
    );
    write_packet(&mut line, &normalized(executor, origin)).unwrap();
    process::exit(0);
}

type Stereo = [[f32; FRAMES]; 2];

fn offered_samples() -> Stereo {
    std::array::from_fn(|channel| {
        std::array::from_fn(|frame| (1 + frame + channel * FRAMES) as f32 / 2048.0)
    })
}

fn period(
    handoff: &mut Handoff<Arc<Mapping>, Polling>,
    first: u64,
    input: &Stereo,
) -> (PeriodReport, Stereo) {
    let mut output = [[-1.0; FRAMES]; 2];
    let [left, right] = &mut output;
    let Report::Period(report) =
        handoff
            .callback
            .period(first, FRAMES, &[&input[0], &input[1]], &mut [left, right])
    else {
        panic!("the monotonic fixture period must be accepted");
    };
    assert_eq!((report.first, report.lost), (first, 0));
    (report, output)
}

fn silence(result: (PeriodReport, Stereo), reason: Silence) {
    assert_eq!(result.0.output, Output::Silent(reason));
    assert!(
        result
            .1
            .iter()
            .flatten()
            .all(|sample| sample.to_bits() == 0)
    );
}

fn reference(crashed: &Enlistment, prepared: Prepared, input: &Stereo) -> (String, Stereo) {
    let (_file, mut handoff) = handoff();
    let local = handoff.control.enlist().unwrap();
    assert_eq!(
        local.generation(),
        crashed.generation(),
        "numeric generation recurs in a fresh preparation"
    );
    assert!(
        handoff.control.attach(crashed).is_err(),
        "opaque foreign registration is refused"
    );
    let mut worker = handoff.control.open_worker(&local).unwrap();
    handoff.control.attach(&local).unwrap();
    let mut executor = executor(prepared, FIRST);
    silence(period(&mut handoff, FIRST, input), Silence::Priming);
    let completed = executor.run(&mut worker).unwrap();
    assert!(completed.returned && completed.status.is_ok());
    assert_first(executor.trace());
    let clips: Vec<_> = executor
        .trace()
        .iter()
        .filter(|record| matches!(record, Trace::Clip { .. }))
        .copied()
        .collect();
    assert_eq!(
        clips,
        [
            Trace::Clip {
                source: 67,
                recipient: Recipient::Second,
                offset: 224,
                source_start: SourceFrame(15),
                frames: 32
            },
            Trace::Clip {
                source: 67,
                recipient: Recipient::Second,
                offset: 0,
                source_start: SourceFrame(47),
                frames: 48
            },
        ]
    );
    let readback = executor.readback();
    assert_eq!(readback.processed_slices, 3);
    assert_eq!((readback.held_keys, readback.sustained_channels), (2, 0));
    assert_eq!(readback.delivered_events, [5, 5]);
    assert_eq!(readback.delivered_clip_frames, [0, 80]);
    assert_eq!(readback.state, STATE);
    let (report, output) = period(&mut handoff, FIRST + FRAMES as u64, input);
    assert_eq!(
        report.output,
        Output::Played {
            generation: local.generation(),
            sequence: 0
        }
    );
    for (incoming, rendered) in input.iter().flatten().zip(output.iter().flatten()) {
        assert_eq!(
            rendered.to_bits(),
            (incoming * f32::from(STATE.gain)).to_bits()
        );
    }
    assert!(handoff.control.reclaim(Gone::returned(worker).unwrap()));
    (normalized(&executor, FIRST), output)
}

pub fn held_exit_and_restart_match_a_clean_reference() {
    let prepared = prepare();
    let acknowledgment = acknowledgment(prepared.descriptor());
    let input = offered_samples();
    let (file, mut handoff) = handoff();

    let (crash, crashed) = Child::start(&file, &mut handoff.control, Fixture::Crash, FIRST);
    let crashed_pid = crash.pid().unwrap();
    crash.ready(WAIT).unwrap();
    assert_eq!(read_packet(crash.line(), WAIT).unwrap(), acknowledgment);
    handoff.control.attach(&crashed).unwrap();
    silence(period(&mut handoff, FIRST, &input), Silence::Priming);
    let mut byte = [0];
    assert_eq!(
        read_before(crash.line(), &mut byte, Instant::now() + WAIT)
            .unwrap_err()
            .kind(),
        ErrorKind::UnexpectedEof
    );
    silence(
        period(&mut handoff, FIRST + FRAMES as u64, &input),
        Silence::Missed,
    );
    assert_eq!(
        handoff.control.counters().withdrawn,
        0,
        "the exited worker held the slot"
    );
    assert_eq!(
        handoff.control.counters().reclaimed,
        0,
        "EOF is no reclamation proof"
    );
    let ended = crash.expect_exit(crashed_pid, WAIT).unwrap();
    assert!(!ended.timed_out);
    assert_eq!(ended.status.code(), Some(EXIT_HELD));
    assert!(handoff.control.reclaim(ended.gone));
    assert!(handoff.control.attach(&crashed).is_err());

    let (clean_trace, expected) = reference(&crashed, prepared, &input);
    let (successor, replacement) =
        Child::start(&file, &mut handoff.control, Fixture::Dispatch, RESTART);
    let successor_pid = successor.pid().unwrap();
    successor.ready(WAIT).unwrap();
    assert_eq!(read_packet(successor.line(), WAIT).unwrap(), acknowledgment);
    assert_ne!(replacement.generation(), crashed.generation());
    handoff.control.attach(&replacement).unwrap();
    silence(period(&mut handoff, RESTART, &input), Silence::Missed);
    assert_eq!(handoff.control.counters().reclaimed, 1);
    let trace = read_packet(successor.line(), WAIT).unwrap();
    assert_eq!(trace, clean_trace);
    let (report, output) = period(&mut handoff, RESTART + FRAMES as u64, &input);
    assert_eq!(
        report.output,
        Output::Played {
            generation: replacement.generation(),
            sequence: 2
        }
    );
    assert_eq!(
        output.map(|channel| channel.map(f32::to_bits)),
        expected.map(|channel| channel.map(f32::to_bits))
    );
    let ended = successor.expect_exit(successor_pid, WAIT).unwrap();
    assert!(!ended.timed_out && ended.status.success());
    assert!(handoff.control.reclaim(ended.gone));
    println!(
        "Worker {} exited holding a slot with status {EXIT_HELD}. Reap enabled one reclamation.",
        crashed.generation().get(),
    );
    println!(
        "Worker {} dispatched device {RESTART}..{} mapped to project {FIRST}..{}.",
        replacement.generation().get(),
        RESTART + FRAMES as u64,
        FIRST + FRAMES as u64,
    );
    println!(
        "Sequence 2 played. Both output channels match the clean reference bit for bit.\n{trace}"
    );
}
