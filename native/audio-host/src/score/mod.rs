//! Lower a committed score to A3 and fence its stopped-state installation.

mod lower;

use std::sync::atomic::{AtomicU64, Ordering};

use librecompose_audio_handoff::{Callback, Consumer, Epoch, Pace, Region, Setup, SetupError};
use librecompose_playback_plan::Diagnostic;
pub use librecompose_playback_plan::{PartRoute, Route, ScorePlan, Slot, Sustain};
use librecompose_project_core::{
    EventId, FrettedArticulation, FrettedTransition, NoteId, Project, ProjectId, SampleRate,
    SessionId, SourceId,
};

use crate::lifecycle::{
    Acknowledgment, ControlledHandoff, Document, Lifecycle, LifecycleError, ReturnedWorker,
    SavedState, ScannerSnapshot, StartingWorker,
};
use crate::{Config, Descriptor, PrepareError, Prepared, Target};

/// Maximum markers in a capacity-sized A3 window including its reset reserve.
pub const MAX_MARKERS: usize = 2_048;

// A different stopped device owner in this process must not accept our
// tickets even if its document and settings happen to be equal.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Bind a typed media route to the numeric identity carried by A3.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceBinding {
    pub source: SourceId,
    pub raw: u128,
    pub slot: Slot,
}

/// Complete stopped-state configuration for one preparation.
#[derive(Clone, Debug)]
pub struct Settings {
    pub epoch: Epoch,
    pub rate: SampleRate,
    pub graph_revision: u64,
    pub audio_revision: u64,
    pub targets: [Target; 2],
    pub latency: usize,
    pub saved: SavedState,
    pub limits: Config,
    pub parts: Vec<PartRoute>,
    pub sources: Vec<SourceBinding>,
    pub sustain: Vec<Sustain>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ScoreError {
    Plan(librecompose_playback_plan::Error),
    /// A performed Dead stroke requires an unpitched onset outside the event protocol.
    UnsupportedDeadStroke,
    A3(PrepareError),
    SourceIdentity(SourceId),
    RateConversion(SourceId),
    ClipRange(librecompose_project_core::ClipId),
    Meter(librecompose_project_core::MeasureId),
    Tempo(librecompose_project_core::PerformancePosition),
    CollapsedContext(librecompose_project_core::PerformancePosition),
    Capacity,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivationError {
    Document,
    Device,
    StaleGeneration,
    GenerationExhausted,
    /// Number of authored tempo marks counted by the score compiler.
    UnsupportedWrittenTempos(usize),
    /// Number of authored repeat marks counted by the score compiler.
    UnsupportedRepeatMarks(usize),
    /// Number of grace events, including those outside the performed form.
    UnsupportedGraceEvents(usize),
    UnsupportedFrettedTechnique(FrettedTechnique),
    Lifecycle(LifecycleError),
}

/// A performed mark the native event protocol cannot realize.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrettedTechnique {
    Bend(NoteId),
    NoteVibrato(NoteId),
    TremoloBarVibrato(EventId),
    TremoloPicking {
        note: NoteId,
        articulation: FrettedArticulation,
    },
    Transition(FrettedTransition),
}

impl From<LifecycleError> for ActivationError {
    fn from(error: LifecycleError) -> Self {
        Self::Lifecycle(error)
    }
}

/// One request, bound to its exact committed snapshot before preparation.
pub struct Ticket {
    project: Project,
    session: SessionId,
    document: Document,
    generation: u64,
    settings: Settings,
}

impl Ticket {
    /// Build immutable score and A3 storage outside the held worker. The
    /// caller can perform this synchronously before starting the worker.
    pub fn compile(self) -> Result<Compilation, ScoreError> {
        lower::compile(self)
    }
}

/// Single-use eligibility to start exactly one immutable preparation.
pub struct Compilation {
    score: ScorePlan,
    prepared: Prepared,
    saved: SavedState,
    unsupported: Option<FrettedTechnique>,
}

impl Compilation {
    pub fn score(&self) -> &ScorePlan {
        &self.score
    }

    pub fn descriptor(&self) -> &Descriptor {
        self.prepared.descriptor()
    }

    pub fn unsupported_fretted_technique(&self) -> Option<FrettedTechnique> {
        self.unsupported
    }
}

/// The stopped-state score owner and the unchanged A2a endpoints.
pub struct ScoreHandoff<R: Region, P> {
    pub owner: ScoreLifecycle<R>,
    pub callback: Callback<R, P>,
    pub consumer: Consumer,
}

/// A score controller owns access to the wrapped Lifecycle. Both installing
/// prepared storage and attaching a restored worker require the current ticket.
pub struct ScoreLifecycle<R: Region> {
    inner: Lifecycle<R>,
    project: ProjectId,
    session: SessionId,
    document: Document,
    setup: Setup,
    pending_generation: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpenError {
    Document,
    Setup(SetupError),
}

impl<R: Region + Clone> ScoreLifecycle<R> {
    /// Bind the outer numeric identities to the authoritative typed values.
    pub fn open<P: Pace>(
        setup: Setup,
        region: R,
        pace: P,
        document: Document,
        project: &Project,
        session: SessionId,
    ) -> Result<ScoreHandoff<R, P>, OpenError> {
        if ProjectId::new(document.project) != Ok(project.id())
            || SessionId::new(document.session) != Ok(session)
            || document.revision != project.revision().get()
        {
            return Err(OpenError::Document);
        }
        let ControlledHandoff {
            owner: inner,
            callback,
            consumer,
        } = Lifecycle::open(setup, region, pace, document).map_err(OpenError::Setup)?;
        let owner = Self {
            inner,
            project: project.id(),
            session,
            document,
            setup,
            pending_generation: None,
        };
        Ok(ScoreHandoff {
            owner,
            callback,
            consumer,
        })
    }

    /// Retire the earlier selection, including an unacknowledged start at the
    /// same project revision, and issue a new ticket for these exact inputs.
    pub fn request(
        &mut self,
        project: &Project,
        settings: Settings,
    ) -> Result<Ticket, ActivationError> {
        self.observe(project)?;
        self.cancel();
        if settings.epoch != self.setup.epoch || settings.rate.hertz() != self.setup.rate {
            return Err(ActivationError::Device);
        }
        let generation = GENERATION
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
                last.checked_add(1)
            })
            .map_err(|_| ActivationError::GenerationExhausted)?
            + 1;
        self.pending_generation = Some(generation);
        Ok(Ticket {
            project: project.clone(),
            session: self.session,
            document: self.document,
            generation,
            settings,
        })
    }

    /// Observe the command service's committed snapshot after an edit, Undo
    /// or Redo. A newer revision retires every previously issued ticket.
    pub fn observe(&mut self, project: &Project) -> Result<(), ActivationError> {
        let revision = project.revision().get();
        if project.id() != self.project || revision < self.document.revision {
            return Err(ActivationError::Document);
        }
        if revision != self.document.revision {
            self.inner.observe_revision(revision)?;
            self.document.revision = revision;
            self.pending_generation = None;
        }
        Ok(())
    }

    /// Begin restore for the current plan if its written intent is supported.
    /// The first taken device period supplies this score's origin. The previous
    /// acknowledgment remains visible until another worker is attached.
    pub fn start(
        &mut self,
        compilation: Compilation,
        scanner: &ScannerSnapshot,
    ) -> Result<StartingWorker<R>, ActivationError> {
        self.require_current(compilation.descriptor())?;
        for diagnostic in compilation.score().diagnostics() {
            let error = match *diagnostic {
                Diagnostic::WrittenTemposIgnored(count) => {
                    ActivationError::UnsupportedWrittenTempos(count)
                }
                Diagnostic::RepeatMarksIgnored(count) => {
                    ActivationError::UnsupportedRepeatMarks(count)
                }
                Diagnostic::GraceRealizationUnsupported(count) => {
                    ActivationError::UnsupportedGraceEvents(count)
                }
                Diagnostic::SuppressedAttack { .. } => continue,
            };
            self.pending_generation = None;
            return Err(error);
        }
        if let Some(technique) = compilation.unsupported_fretted_technique() {
            self.pending_generation = None;
            return Err(ActivationError::UnsupportedFrettedTechnique(technique));
        }
        Ok(self
            .inner
            .prepare_score(compilation.prepared, scanner, compilation.saved)?)
    }

    /// Attach only the worker restored for the current committed selection.
    pub fn acknowledge(
        &mut self,
        acknowledgment: &Acknowledgment,
        scanner: &ScannerSnapshot,
    ) -> Result<(), ActivationError> {
        self.require_current(acknowledgment.descriptor())?;
        if scanner.targets != acknowledgment.descriptor().targets {
            self.cancel();
            return Err(ActivationError::Lifecycle(LifecycleError::Targets));
        }
        self.inner.acknowledge(acknowledgment)?;
        // An attached worker has no pending scanner decision. A replay must
        // be rejected before it can cancel that live registration.
        self.pending_generation = None;
        Ok(())
    }

    pub fn cancel(&mut self) {
        self.pending_generation = None;
        self.inner.stop();
    }

    pub fn retire(&mut self, returned: ReturnedWorker) -> Result<(), ReturnedWorker> {
        self.inner.retire(returned)
    }

    /// The last acknowledged descriptor, including after a stop or refusal.
    pub fn acknowledged(&self) -> Option<&Descriptor> {
        self.inner.acknowledged()
    }

    /// Current device position in this handoff epoch.
    pub fn position(&self) -> u64 {
        self.inner.position()
    }

    fn require_current(&self, descriptor: &Descriptor) -> Result<(), ActivationError> {
        if Some(descriptor.plan) != self.pending_generation {
            return Err(ActivationError::StaleGeneration);
        }
        Ok(())
    }
}
