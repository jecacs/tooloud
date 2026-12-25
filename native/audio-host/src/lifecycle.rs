//! Control-thread ownership of the local test worker and its prepared sound.

use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};

use librecompose_audio_handoff::{
    AttachError, Callback, Consumer, Control, EnlistError, Enlistment, Generation, Gone, Handoff,
    OpenWorkerError, Pace, Region, Setup, SetupError, Worker,
};

use crate::executor::StartOrigin;
use crate::{
    Completed, Descriptor, DeviceFrame, Executor, FrameMap, PrepareError, Prepared, ProcessorState,
    Readback, Target, Trace,
};

/// Document whose committed revision controls eligibility to play.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Document {
    pub project: u128,
    pub session: u128,
    pub revision: u64,
}

/// Synthetic scanner inventory of the two supported processor routes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScannerSnapshot {
    pub targets: [Target; 2],
}

impl ScannerSnapshot {
    pub fn new(targets: [Target; 2]) -> Self {
        Self { targets }
    }
}

/// Versioned controlled processor state passed before starting any work.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SavedState {
    pub format: u16,
    pub processor: ProcessorState,
}

impl SavedState {
    pub const FORMAT: u16 = 1;

    pub fn current(processor: ProcessorState) -> Self {
        Self {
            format: Self::FORMAT,
            processor,
        }
    }
}

/// The device and capture consumer remain A2a endpoints.
pub struct ControlledHandoff<R: Region, P> {
    pub owner: Lifecycle<R>,
    pub callback: Callback<R, P>,
    pub consumer: Consumer,
}

/// Control owner for a single prepared device epoch.
///
/// The owner stays on its opening thread. Starting and restored workers may
/// move to a separate processing thread. Only this owner attaches a worker.
pub struct Lifecycle<R: Region> {
    control: Control<R>,
    setup: Setup,
    document: Document,
    registration: Option<(Phase, Arc<Registration>)>,
    acknowledged: Option<Descriptor>,
    thread: ThreadId,
    _thread_bound: PhantomData<Rc<()>>,
}

impl<R: Region> Drop for Lifecycle<R> {
    fn drop(&mut self) {
        self.control.detach();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Awaiting,
    Active,
    Retiring,
}

#[derive(Debug)]
struct Registration {
    enlistment: Enlistment,
    descriptor: Descriptor,
    prepared_on: ThreadId,
    /// Serializes attachment with readiness withdrawal outside held work.
    state: Mutex<RegistrationState>,
}

#[derive(Debug, Default)]
struct RegistrationState {
    ready: bool,
    abandoned: Option<Gone>,
}

impl Registration {
    fn state(&self) -> MutexGuard<'_, RegistrationState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn deposit(&self, gone: Gone) {
        self.state().abandoned = Some(gone);
    }
}

/// Which handoff operation prevented installation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LifecycleError {
    /// Stop and prove the earlier worker gone first.
    OutstandingWorker,
    /// The plan does not match the currently committed document revision.
    Document,
    /// The plan does not match the prepared device epoch or dimensions.
    Device,
    /// The synthetic scanner inventory does not include these exact routes.
    Targets,
    /// The acknowledgment belongs to another start, or the worker returned.
    StaleAcknowledgment,
    /// The handoff has no registration to give.
    Enlist(EnlistError),
    /// The registered worker could not recognize or claim its region.
    Open(OpenWorkerError),
    /// The handoff rejected attachment.
    Attach(AttachError),
}

impl<R: Region + Clone> Lifecycle<R> {
    /// Prepare a fresh A2a region and retain its actual negotiation on the owner.
    pub fn open<P: Pace>(
        setup: Setup,
        region: R,
        pace: P,
        document: Document,
    ) -> Result<ControlledHandoff<R, P>, SetupError> {
        let Handoff {
            control,
            callback,
            consumer,
        } = setup.prepare(region, pace)?;
        let owner = Self {
            control,
            setup,
            document,
            registration: None,
            acknowledged: None,
            thread: thread::current().id(),
            _thread_bound: PhantomData,
        };
        Ok(ControlledHandoff {
            owner,
            callback,
            consumer,
        })
    }

    /// Check a prepared plan against the current document and scanner inventory.
    /// The returned worker cannot receive callback offers until acknowledged.
    pub fn prepare(
        &mut self,
        prepared: Prepared,
        mapping: FrameMap,
        scanner: &ScannerSnapshot,
        saved: SavedState,
    ) -> Result<StartingWorker<R>, LifecycleError> {
        self.prepare_with_origin(prepared, StartOrigin::Fixed(mapping), scanner, saved)
    }

    pub(crate) fn prepare_score(
        &mut self,
        prepared: Prepared,
        scanner: &ScannerSnapshot,
        saved: SavedState,
    ) -> Result<StartingWorker<R>, LifecycleError> {
        let provisional = DeviceFrame(self.position());
        self.prepare_with_origin(
            prepared,
            StartOrigin::FirstTake { provisional },
            scanner,
            saved,
        )
    }

    fn prepare_with_origin(
        &mut self,
        prepared: Prepared,
        origin: StartOrigin,
        scanner: &ScannerSnapshot,
        saved: SavedState,
    ) -> Result<StartingWorker<R>, LifecycleError> {
        self.collect_abandoned();
        if self.registration.is_some() {
            return Err(LifecycleError::OutstandingWorker);
        }
        let descriptor = prepared.descriptor();
        if !self.matches_document(descriptor) {
            return Err(LifecycleError::Document);
        }
        if descriptor.epoch != self.setup.epoch
            || descriptor.rate != self.setup.rate
            || prepared.period_capacity() < self.setup.slot_frames
            || self.setup.inputs != 2
            || self.setup.outputs != 2
        {
            return Err(LifecycleError::Device);
        }
        if descriptor.targets != scanner.targets {
            return Err(LifecycleError::Targets);
        }
        let enlistment = self.control.enlist().map_err(LifecycleError::Enlist)?;
        let worker = match self.control.open_worker(&enlistment) {
            Ok(worker) => worker,
            Err(error) => {
                // A failed local open has exposed nobody to this registration.
                self.control.reclaim(Gone::vouched(enlistment));
                return Err(LifecycleError::Open(error));
            }
        };
        let registration = Arc::new(Registration {
            enlistment,
            descriptor: descriptor.clone(),
            prepared_on: self.thread,
            state: Mutex::default(),
        });
        self.registration = Some((Phase::Awaiting, Arc::clone(&registration)));
        Ok(StartingWorker {
            worker: LocalWorker {
                endpoint: Some(worker),
                registration,
            },
            prepared,
            origin,
            saved,
        })
    }

    /// Accept the acknowledgment of the currently pending worker only.
    pub fn acknowledge(&mut self, acknowledgment: &Acknowledgment) -> Result<(), LifecycleError> {
        let Some((Phase::Awaiting, pending)) = &self.registration else {
            return Err(LifecycleError::StaleAcknowledgment);
        };
        if !Arc::ptr_eq(pending, &acknowledgment.registration)
            || !self.matches_document(&pending.descriptor)
        {
            return Err(LifecycleError::StaleAcknowledgment);
        }
        // The private registration binds the entire immutable descriptor to
        // this acknowledgment, including fields outside the document identity.
        let state = pending.state();
        if !state.ready {
            return Err(LifecycleError::StaleAcknowledgment);
        }
        self.control
            .attach(&pending.enlistment)
            .map_err(LifecycleError::Attach)?;
        self.acknowledged = Some(pending.descriptor.clone());
        drop(state);
        self.registration = Some((Phase::Active, Arc::clone(pending)));
        Ok(())
    }

    /// Observe a committed revision from the authoritative document.
    /// An actual change detaches playback and invalidates a pending start.
    pub fn observe_revision(&mut self, revision: u64) -> Result<(), LifecycleError> {
        match revision.cmp(&self.document.revision) {
            std::cmp::Ordering::Less => Err(LifecycleError::Document),
            std::cmp::Ordering::Equal => Ok(()),
            std::cmp::Ordering::Greater => {
                self.stop();
                self.document.revision = revision;
                Ok(())
            }
        }
    }

    /// Detach playback and cancel any pending acknowledgment. The owner needs
    /// the worker's proof before another preparation may start.
    pub fn stop(&mut self) {
        self.control.detach();
        if let Some((phase, _)) = &mut self.registration {
            *phase = Phase::Retiring;
        }
        self.collect_abandoned();
    }

    /// Retire the exact detached or never-attached registration upon return.
    /// A proof for another registration is returned intact to its caller.
    pub fn retire(&mut self, mut returned: ReturnedWorker) -> Result<(), ReturnedWorker> {
        let Some((phase, pending)) = &self.registration else {
            return Err(returned);
        };
        if *phase == Phase::Active || !Arc::ptr_eq(pending, &returned.registration) {
            return Err(returned);
        }
        let gone = returned.gone.take().expect("unconsumed local return");
        self.reclaim(gone);
        Ok(())
    }

    fn collect_abandoned(&mut self) {
        let Some((Phase::Retiring, pending)) = &self.registration else {
            return;
        };
        let gone = pending.state().abandoned.take();
        if let Some(gone) = gone {
            self.reclaim(gone);
        }
    }

    fn reclaim(&mut self, gone: Gone) {
        assert!(
            self.control.reclaim(gone),
            "lifecycle owns the sole unreclaimed registration"
        );
        self.registration = None;
    }

    /// The descriptor most recently acknowledged, available after detachment.
    pub fn acknowledged(&self) -> Option<&Descriptor> {
        self.acknowledged.as_ref()
    }

    /// A committed document revision different from the acknowledged sound.
    pub fn is_mismatched(&self) -> bool {
        self.acknowledged
            .as_ref()
            .is_some_and(|descriptor| !self.matches_document(descriptor))
    }

    /// The current A2a device position, unchanged by stop or worker rotation.
    pub fn position(&self) -> u64 {
        self.control.position()
    }

    fn matches_document(&self, descriptor: &Descriptor) -> bool {
        (descriptor.project, descriptor.session, descriptor.revision)
            == (
                self.document.project,
                self.document.session,
                self.document.revision,
            )
    }
}

/// A locally registered worker awaiting controlled processor state restoration.
pub struct StartingWorker<R: Region> {
    worker: LocalWorker<R>,
    prepared: Prepared,
    origin: StartOrigin,
    saved: SavedState,
}

/// Ready signal from a successful restore, tied to that worker's registration.
#[derive(Clone, Debug)]
pub struct Acknowledgment {
    registration: Arc<Registration>,
    restored_on: ThreadId,
}

impl Acknowledgment {
    pub fn descriptor(&self) -> &Descriptor {
        &self.registration.descriptor
    }

    pub fn prepared_on(&self) -> ThreadId {
        self.registration.prepared_on
    }

    pub fn restored_on(&self) -> ThreadId {
        self.restored_on
    }
}

/// Why the processor did not restore, and proof the registered worker returned.
#[derive(Debug)]
pub struct RestoreFailure {
    pub reason: RestoreError,
    pub returned: ReturnedWorker,
}

/// Separate from the exchange's outcome for accepted periods.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RestoreError {
    UnknownFormat,
    Executor(PrepareError),
}

impl<R: Region> StartingWorker<R> {
    /// Restore the mock processor before any offer is held. A failure returns
    /// ownership of the registered worker without creating an acknowledgment.
    pub fn restore(self) -> Result<(RestoredWorker<R>, Acknowledgment), RestoreFailure> {
        let Self {
            worker,
            prepared,
            origin,
            saved,
        } = self;
        let opened = if saved.format == SavedState::FORMAT {
            Executor::with_origin(prepared, origin, saved.processor).map_err(RestoreError::Executor)
        } else {
            Err(RestoreError::UnknownFormat)
        };
        let executor = match opened {
            Ok(executor) => executor,
            Err(reason) => {
                return Err(RestoreFailure {
                    reason,
                    returned: worker.return_to_owner(),
                });
            }
        };
        worker.registration.state().ready = true;
        let acknowledgment = Acknowledgment {
            registration: Arc::clone(&worker.registration),
            restored_on: thread::current().id(),
        };
        Ok((RestoredWorker { worker, executor }, acknowledgment))
    }

    /// Cancel before restore. The owner still consumes this proof.
    pub fn return_to_owner(self) -> ReturnedWorker {
        self.worker.return_to_owner()
    }
}

/// The restored executor and A2a worker together.
pub struct RestoredWorker<R: Region> {
    worker: LocalWorker<R>,
    executor: Executor,
}

/// Owns the sole registered endpoint from local open through return.
struct LocalWorker<R: Region> {
    endpoint: Option<Worker<R>>,
    registration: Arc<Registration>,
}

impl<R: Region> LocalWorker<R> {
    fn take_proof(&mut self) -> Option<Gone> {
        let worker = self.endpoint.take()?;
        self.registration.state().ready = false;
        // The lock is released before returning and destroying the endpoint.
        Gone::returned(worker)
    }

    fn return_to_owner(mut self) -> ReturnedWorker {
        let gone = self.take_proof().expect("sole locally opened endpoint");
        ReturnedWorker {
            gone: Some(gone),
            registration: Arc::clone(&self.registration),
        }
    }
}

impl<R: Region> Drop for LocalWorker<R> {
    fn drop(&mut self) {
        if let Some(gone) = self.take_proof() {
            self.registration.deposit(gone);
        }
    }
}

impl<R: Region> RestoredWorker<R> {
    pub fn run(&mut self) -> Option<Completed> {
        self.executor
            .run(self.worker.endpoint.as_mut().expect("live local endpoint"))
    }

    pub fn generation(&self) -> Generation {
        self.worker
            .endpoint
            .as_ref()
            .expect("live local endpoint")
            .generation()
    }

    pub fn trace(&self) -> &[Trace] {
        self.executor.trace()
    }

    pub fn clear_trace(&mut self) {
        self.executor.clear_trace();
    }

    pub fn readback(&self) -> Readback {
        self.executor.readback()
    }

    pub fn latency(&self) -> usize {
        self.executor.latency()
    }

    pub fn request_stop(&mut self, at: DeviceFrame) -> bool {
        self.executor.request_stop(at)
    }

    /// Release held musical state after detaching, at a checked device position.
    pub fn stop_now(&mut self, at: DeviceFrame) -> bool {
        self.executor.stop_now(at)
    }

    /// Return the local endpoint after the caller stops scheduling it.
    pub fn return_to_owner(mut self) -> ReturnedWorker {
        let returned = self.worker.return_to_owner();
        self.executor.release_on_return();
        returned
    }
}

/// Return of the sole local endpoint opened by this owner.
#[derive(Debug)]
pub struct ReturnedWorker {
    gone: Option<Gone>,
    registration: Arc<Registration>,
}

impl Drop for ReturnedWorker {
    fn drop(&mut self) {
        if let Some(gone) = self.gone.take() {
            self.registration.deposit(gone);
        }
    }
}
