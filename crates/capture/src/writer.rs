use std::io;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use librecompose_audio_handoff::{
    Callback, Captured, Consumer, Control, Counters, Handoff, Polling, Setup, SharedRegion, Stop,
    TakeId,
};

use crate::disk::Custody;
use crate::media::{Journal, MAX_READ_FRAMES, Stats};
use crate::{Error, Finish, Point, Registration, Result, Store};

#[cfg(not(test))]
type DeviceRegion = Arc<SharedRegion>;
#[cfg(test)]
type DeviceRegion = Arc<dyn librecompose_audio_handoff::Region + Send + Sync>;
type A2aCallback = Callback<DeviceRegion, Polling>;

const IDLE_POLL: Duration = Duration::from_micros(100);
const REPORT_WAIT: Duration = Duration::from_secs(5);

/// A prepared synthetic device and its separate dry writer thread.
///
/// Only the callback endpoint enters the device period. The writer owns the
/// consumer for the entire preparation. Registration, stop and device closure
/// use the control endpoint outside device periods.
pub struct Recorder {
    callback: Option<A2aCallback>,
    control: Arc<Mutex<Control<DeviceRegion>>>,
    setup: Setup,
    writer: Option<JoinHandle<()>>,
    commands: Option<Sender<Take>>,
    active: Option<Active>,
}

/// Borrowed access to a recorder's device period.
///
/// The callback endpoint stays owned by its preparation. Borrowing it does
/// not allow exchanging endpoints between recorders.
pub struct DeviceCallback<'a> {
    endpoint: &'a mut A2aCallback,
}

impl DeviceCallback<'_> {
    /// Process one numbered period through the original A2a handoff.
    pub fn period(
        &mut self,
        first: u64,
        frames: usize,
        input: &[&[f32]],
        output: &mut [&mut [f32]],
    ) -> librecompose_audio_handoff::Report {
        self.endpoint.period(first, frames, input, output)
    }
}

/// Which checked bound limits a take.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CapacityKind {
    Journal,
    RecoveredWav,
    Timeline,
}

/// An exclusive device boundary at which the writer stopped confirming data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CaptureLimit {
    pub at: u64,
    pub kind: CapacityKind,
}

/// What the writer observed and could confirm for a take.
#[derive(Debug)]
pub struct Report {
    /// Actual first device frame, if the consumer heard a start.
    pub origin: Option<u64>,
    /// Exclusive device end and A2a reason for an ordinary end.
    pub end: Option<(u64, Finish)>,
    /// Last accepted device position when a refused input tail interrupted the take.
    pub interrupted_at: Option<u64>,
    /// A known checked capacity limit. Recovery keeps the verified prefix interrupted.
    pub limit: Option<CaptureLimit>,
    /// Frame and byte accounting, including writes without a confirmed record.
    pub stats: Stats,
    /// Number of exact gaps reported by A2a.
    pub gap_events: u64,
    /// Exact gap locations, including any received after a writer fault.
    pub gaps: Vec<Range<u64>>,
    /// Number of missing device frames reported by A2a.
    pub gap_frames: u64,
    /// Device ranges received from the queue but left without an acknowledged
    /// checkpoint after a writer fault or known capacity limit. Recovery may
    /// confirm a surviving generation for a prefix of these ranges.
    pub discarded: Vec<Range<u64>>,
    /// First fault or uncertain acknowledgment.
    pub error: Option<Error>,
    /// Additional error from closing after a fault or known capacity limit.
    pub cleanup_error: Option<Error>,
}

impl Report {
    /// Whether this take has an acknowledged end and no missing frames.
    pub fn is_complete(&self) -> bool {
        self.end.is_some()
            && self.stats.confirmed_frames > 0
            && self.error.is_none()
            && self.cleanup_error.is_none()
            && self.gap_frames == 0
            && self.discarded.is_empty()
    }
}

#[derive(Default)]
struct Signal {
    /// Control acknowledged cancellation or has taken back the closed device.
    quiescent: AtomicBool,
    /// The writer faulted and requested a stop of this take.
    faulted: AtomicBool,
}

struct Take {
    _custody: Custody,
    store: Store,
    directory: PathBuf,
    registration: Registration,
    read_frames: usize,
    checkpoint_frames: usize,
    signal: Arc<Signal>,
    reply: Sender<Report>,
}

struct Active {
    signal: Arc<Signal>,
    reply: Receiver<Report>,
}

fn control(shared: &Mutex<Control<DeviceRegion>>) -> MutexGuard<'_, Control<DeviceRegion>> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Recorder {
    /// Prepare a fresh A2a region and start its writer thread.
    pub fn prepare(setup: Setup) -> Result<Self> {
        let layout = setup
            .layout()
            .map_err(|error| io::Error::other(error.to_string()))?;
        Self::prepare_in(setup, Arc::new(SharedRegion::new(layout)))
    }

    fn prepare_in(setup: Setup, region: DeviceRegion) -> Result<Self> {
        let Handoff {
            callback,
            control,
            mut consumer,
        } = setup
            .prepare(region, Polling::new())
            .map_err(|error| io::Error::other(error.to_string()))?;
        let control = Arc::new(Mutex::new(control));
        let writer_control = Arc::clone(&control);
        let (commands, requests) = mpsc::channel::<Take>();
        let writer = thread::Builder::new()
            .name("dry-take-writer".to_owned())
            .spawn(move || {
                while let Ok(take) = requests.recv() {
                    let report = drain(&mut consumer, &writer_control, &take);
                    let Take {
                        _custody: custody,
                        reply,
                        ..
                    } = take;
                    drop(custody);
                    let _ = reply.send(report);
                }
            })?;
        Ok(Self {
            callback: Some(callback),
            control,
            setup,
            writer: Some(writer),
            commands: Some(commands),
            active: None,
        })
    }

    /// Borrow the original A2a callback without touching writer state.
    ///
    /// ```compile_fail,E0308
    /// use librecompose_capture::Recorder;
    ///
    /// fn exchange(a: &mut Recorder, b: &mut Recorder) {
    ///     std::mem::swap(a.callback().unwrap(), b.callback().unwrap());
    /// }
    /// ```
    pub fn callback(&mut self) -> Result<DeviceCallback<'_>> {
        self.callback
            .as_mut()
            .map(|endpoint| DeviceCallback { endpoint })
            .ok_or(Error::Invalid("device is closed"))
    }

    /// A2a counters for the current preparation.
    pub fn counters(&self) -> Counters {
        control(&self.control).counters()
    }

    /// Register and durably confirm placement before admitting input.
    ///
    /// The read cap counts full channel frames. A previous take's report must
    /// be collected before arming another registration on this recorder.
    pub fn arm(&mut self, store: &Store, reg: Registration, read_frames: usize) -> Result<()> {
        if self.active.is_some() {
            return Err(Error::Busy);
        }
        let commands = self
            .commands
            .as_ref()
            .filter(|_| {
                self.writer
                    .as_ref()
                    .is_some_and(|writer| !writer.is_finished())
            })
            .ok_or(Error::Invalid("writer is unavailable"))?;
        if !(1..=MAX_READ_FRAMES).contains(&read_frames) {
            return Err(Error::Invalid("consumer read size is outside 1..=4096"));
        }
        if reg.epoch != self.setup.epoch.0 || reg.rate != self.setup.rate {
            return Err(Error::Invalid(
                "registration differs from device preparation",
            ));
        }
        let checkpoint_frames = store.checkpoint_frames()?;
        let directory = store.directory(reg.take)?;
        let custody = store.register(&reg)?;
        store
            .hooks
            .check(Point::Registered)
            .map_err(|_| Error::Unknown("registration confirmed without an acknowledgment"))?;
        let armed = control(&self.control).arm(TakeId(reg.take), &reg.inputs);
        if let Err(error) = armed {
            Journal::new(store.clone(), reg, directory).cancel()?;
            return Err(Error::Arm(error));
        }
        let signal = Arc::new(Signal::default());
        let (reply, result) = mpsc::channel();
        let take = Take {
            _custody: custody,
            store: store.clone(),
            directory,
            registration: reg,
            read_frames,
            checkpoint_frames,
            signal: Arc::clone(&signal),
            reply,
        };
        if let Err(failed) = commands.send(take) {
            self.close();
            // The thread is gone. Keep this registration interrupted because
            // it could already have admitted frames before the device closed.
            drop(failed);
            return Err(Error::Unknown("writer ended after device arm"));
        }
        self.active = Some(Active {
            signal,
            reply: result,
        });
        Ok(())
    }

    /// Cancel an unstarted take or request an end at the next callback.
    pub fn stop(&mut self) -> Result<Stop> {
        let active = self
            .active
            .as_ref()
            .ok_or(Error::Invalid("no active take"))?;
        stop(&self.control, &active.signal)
    }

    /// Renew the active or armed take by the lease negotiated at preparation.
    pub fn renew(&mut self) -> Result<()> {
        if self.active.is_none() {
            return Err(Error::Invalid("no active take"));
        }
        control(&self.control)
            .renew()
            .map_err(|_| Error::Invalid("take has already ended"))
    }

    /// Whether an active writer has faulted and requested a stop.
    pub fn has_fault(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.signal.faulted.load(Ordering::Acquire))
    }

    /// Stop the device and acknowledge quiescence to the writer. An active
    /// take still drains its announced end. Later captures need preparation.
    pub fn close(&mut self) {
        if let Some(callback) = self.callback.take() {
            control(&self.control).close(callback);
            if let Some(active) = &self.active {
                active.signal.quiescent.store(true, Ordering::Release);
            }
        }
    }

    /// Collect the report after driving the closing period or closing the
    /// device. A bounded wait returns Busy while the take still owns custody.
    pub fn join(&mut self) -> Result<Report> {
        let active = self
            .active
            .as_ref()
            .ok_or(Error::Invalid("no active take"))?;
        let report = match active.reply.recv_timeout(REPORT_WAIT) {
            Ok(report) => Ok(report),
            Err(RecvTimeoutError::Disconnected) => {
                Err(Error::Unknown("writer ended without a report"))
            }
            Err(RecvTimeoutError::Timeout) => return Err(Error::Busy),
        };
        self.active = None;
        report
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.close();
        drop(self.commands.take());
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

fn stop(shared: &Mutex<Control<DeviceRegion>>, signal: &Signal) -> Result<Stop> {
    let outcome = control(shared)
        .stop()
        .map_err(|_| Error::Invalid("take has already ended"))?;
    if outcome == Stop::Cancelled {
        signal.quiescent.store(true, Ordering::Release);
    }
    Ok(outcome)
}

fn fail(report: &mut Report, shared: &Mutex<Control<DeviceRegion>>, signal: &Signal, error: Error) {
    if report.error.is_none() {
        report.error = Some(error);
        let _ = stop(shared, signal);
        signal.faulted.store(true, Ordering::Release);
    }
}

fn discard(report: &mut Report, range: Range<u64>) {
    if range.is_empty() {
        return;
    }
    if let Some(last) = report.discarded.last_mut()
        && last.end == range.start
    {
        last.end = range.end;
    } else {
        report.discarded.push(range);
    }
}

struct Checkpoint {
    first: u64,
    frames: usize,
    samples: Vec<f32>,
}

impl Checkpoint {
    fn new(capacity: usize) -> Self {
        Self {
            first: 0,
            frames: 0,
            samples: Vec::with_capacity(capacity),
        }
    }

    fn add(&mut self, frames: librecompose_audio_handoff::Frames<'_>) {
        if self.frames == 0 {
            self.first = frames.first;
        }
        self.frames += frames.count();
        self.samples.extend_from_slice(frames.samples);
    }

    fn flush(&mut self, journal: &mut Journal) -> Result<()> {
        if self.frames != 0 {
            journal.frames(self.first, self.frames, &self.samples)?;
            self.frames = 0;
            self.samples.clear();
        }
        Ok(())
    }

    fn account_unconfirmed(&mut self, report: &mut Report) {
        discard(report, self.first..self.first + self.frames as u64);
        self.frames = 0;
        self.samples.clear();
    }
}

fn reached_limit(
    report: &mut Report,
    shared: &Mutex<Control<DeviceRegion>>,
    signal: &Signal,
    journal: &Journal,
    kind: CapacityKind,
) {
    if let Some(at) = journal.checked_end() {
        report.limit = Some(CaptureLimit { at, kind });
    }
    let _ = stop(shared, signal);
}

fn drain(consumer: &mut Consumer, shared: &Mutex<Control<DeviceRegion>>, take: &Take) -> Report {
    let reg = &take.registration;
    let mut journal = Journal::new(take.store.clone(), reg.clone(), take.directory.clone());
    let mut pending = Checkpoint::new(take.checkpoint_frames * reg.inputs.len());
    let mut report = Report {
        origin: None,
        end: None,
        interrupted_at: None,
        limit: None,
        stats: journal.stats(),
        gap_events: 0,
        gaps: Vec::new(),
        gap_frames: 0,
        discarded: Vec::new(),
        error: None,
        cleanup_error: None,
    };
    loop {
        if report.error.is_none()
            && let Err(error) = take.store.hooks.check(Point::BeforeRead)
        {
            fail(&mut report, shared, &take.signal, error.into());
        }
        // Acquire the proof before reading. An earlier empty read could have
        // raced with the callback publishing Began and its real end.
        let quiescent = take.signal.quiescent.load(Ordering::Acquire);
        let room = if report.origin.is_some() && report.error.is_none() && report.limit.is_none() {
            match journal.checkpoint_room(take.checkpoint_frames) {
                Ok(room) => Some(room),
                Err(error) => {
                    fail(&mut report, shared, &take.signal, error);
                    None
                }
            }
        } else {
            None
        };
        let read = match room {
            Some(Ok(room)) => take.read_frames.min(room - pending.frames),
            // Gaps and terminal events have priority over frame reads. Read a
            // single frame only to prove that capacity actually excluded input.
            Some(Err(_)) => 1,
            None => take.read_frames,
        };
        match consumer.read(read) {
            Some(Captured::Began(start)) => {
                report.origin = Some(start.first);
                let result = if start.take != TakeId(reg.take)
                    || start.epoch.0 != reg.epoch
                    || start.rate != reg.rate
                    || start.inputs != reg.inputs
                {
                    Err(Error::Invalid("take start differs from registration"))
                } else if report.error.is_none() {
                    journal.begin(start.first)
                } else {
                    Ok(())
                };
                if let Err(error) = result {
                    fail(&mut report, shared, &take.signal, error);
                }
            }
            Some(Captured::Frames(frames)) => match room {
                Some(Ok(room)) => {
                    pending.add(frames);
                    if pending.frames == room
                        && let Err(error) = pending.flush(&mut journal)
                    {
                        fail(&mut report, shared, &take.signal, error);
                        pending.account_unconfirmed(&mut report);
                    }
                }
                Some(Err(kind)) => {
                    reached_limit(&mut report, shared, &take.signal, &journal, kind);
                    discard(
                        &mut report,
                        frames.first..frames.first + frames.count() as u64,
                    );
                }
                None => {
                    pending.account_unconfirmed(&mut report);
                    discard(
                        &mut report,
                        frames.first..frames.first + frames.count() as u64,
                    );
                }
            },
            Some(Captured::Gap { first, frames }) => {
                report.gap_events += 1;
                report.gap_frames += frames;
                report.gaps.push(first..first + frames);
                if report.error.is_none() && report.limit.is_none() {
                    let result = pending
                        .flush(&mut journal)
                        .and_then(|()| journal.gap_limit(frames));
                    match result {
                        Ok(Some(kind)) => {
                            reached_limit(&mut report, shared, &take.signal, &journal, kind)
                        }
                        Ok(None) => {
                            if let Err(error) = journal.gap(first, frames) {
                                fail(&mut report, shared, &take.signal, error);
                            }
                        }
                        Err(error) => fail(&mut report, shared, &take.signal, error),
                    }
                }
                if report.error.is_some() {
                    pending.account_unconfirmed(&mut report);
                }
            }
            Some(Captured::Ended { at, reason }) => {
                if report.limit.is_none() {
                    let reason = reason.into();
                    report.end = Some((at, reason));
                    if report.error.is_none()
                        && let Err(error) = pending
                            .flush(&mut journal)
                            .and_then(|()| journal.finish(at, reason))
                    {
                        report.error = Some(error);
                    }
                } else if let Err(error) = journal.seal() {
                    report.cleanup_error = Some(error);
                }
                if report.error.is_some() {
                    pending.account_unconfirmed(&mut report);
                    report.cleanup_error = journal.abort().err().or(report.cleanup_error);
                }
                break;
            }
            Some(Captured::Interrupted { at }) => {
                if report.limit.is_none() {
                    report.interrupted_at = Some(at);
                    if report.error.is_none()
                        && let Err(error) = pending.flush(&mut journal)
                    {
                        report.error = Some(error);
                    }
                    pending.account_unconfirmed(&mut report);
                    report.cleanup_error = journal.abort().err();
                } else {
                    report.cleanup_error = journal.seal().err();
                }
                break;
            }
            None if quiescent && report.origin.is_none() => {
                let cancellation_error = journal.cancel().err();
                if report.error.is_some() {
                    report.cleanup_error = cancellation_error;
                } else {
                    report.error = cancellation_error;
                }
                break;
            }
            None => thread::sleep(IDLE_POLL),
        }
    }
    if (report.end.is_some() || report.interrupted_at.is_some() || report.limit.is_some())
        && !consumer.release()
    {
        report
            .error
            .get_or_insert(Error::Unknown("consumer release failed"));
    }
    report.stats = journal.stats();
    report
}

#[cfg(all(test, unix, target_pointer_width = "64"))]
mod dsp_continuity;

#[cfg(test)]
mod tests;
