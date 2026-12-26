//! Render jobs of a run.
//!
//! The studio admits a job and later takes its result. It renders nothing: a
//! worker does, on an immutable copy of the music and the sound. Until real
//! rendering arrives the worker is a mock that only reports back.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use librecompose_project_core::{Project, ProposalId, SessionId};

use crate::run::{RunId, VersionState};
use crate::{MockRack, SoundId};

/// Identifies a render job within its session.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct JobId(pub(crate) u64);

/// How far a job is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobState {
    /// A worker may be rendering it.
    Running,
    /// The worker rendered all of it.
    Finished,
    /// The worker gave up.
    Failed,
    /// The studio stopped it: its run ended, was narrowed or the studio closed. Whatever the
    /// worker reports later is refused.
    Stopped,
}

/// What a worker reports about a job.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Delivery {
    /// It rendered every frame.
    Rendered,
    /// It gave up.
    Failed,
}

/// What a worker gets to render one job.
///
/// It holds immutable copies, so a later edit does not reach the worker.
#[derive(Clone, Debug)]
pub struct RenderTicket {
    pub(crate) session: SessionId,
    pub(crate) job: JobId,
    music: Project,
    sound: MockRack,
    frames: NonZeroU64,
    stop: Arc<AtomicBool>,
}

impl RenderTicket {
    pub(crate) fn new(
        session: SessionId,
        job: JobId,
        music: Project,
        sound: MockRack,
        frames: NonZeroU64,
    ) -> Self {
        Self {
            session,
            job,
            music,
            sound,
            frames,
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Returns the job to report about.
    pub fn job(&self) -> JobId {
        self.job
    }

    /// Returns the music to render.
    pub fn music(&self) -> &Project {
        &self.music
    }

    /// Returns the mock sound to render it with.
    pub fn sound(&self) -> &MockRack {
        &self.sound
    }

    /// Returns how many frames to render.
    pub fn frames(&self) -> NonZeroU64 {
        self.frames
    }

    /// Whether the studio stopped the job. A worker looks at it between
    /// blocks, on its own thread. The studio has no timer: it notices a
    /// deadline at the next call to it, so the host calls it at the deadline.
    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

/// What a job renders.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Subject {
    /// A state of a work version, for the caller of the run.
    Version(VersionState),
    /// The exact result of a proposal with a sound, for the musician.
    Audition(ProposalId, SoundId),
}

/// The studio's record of a job.
#[derive(Debug)]
pub(crate) struct Job {
    pub(crate) run: RunId,
    pub(crate) subject: Subject,
    state: JobState,
    /// Kept while the job runs, so an ended one holds no old music.
    ticket: Option<RenderTicket>,
}

impl Job {
    pub(crate) fn new(run: RunId, subject: Subject, ticket: RenderTicket) -> Self {
        Self {
            run,
            subject,
            state: JobState::Running,
            ticket: Some(ticket),
        }
    }

    pub(crate) fn state(&self) -> JobState {
        self.state
    }

    /// Whether the caller of a run started the job. An audition is the
    /// musician's.
    pub(crate) fn is_private_to(&self, run: RunId) -> bool {
        self.run == run && matches!(self.subject, Subject::Version(_))
    }

    pub(crate) fn ticket(&self) -> Option<&RenderTicket> {
        self.ticket.as_ref()
    }

    /// Ends the job, and tells its worker when the studio stopped it. Returns
    /// false when it had ended before.
    pub(crate) fn end(&mut self, state: JobState) -> bool {
        let Some(ticket) = self.ticket.take() else {
            return false;
        };
        if state == JobState::Stopped {
            ticket.stop.store(true, Ordering::Release);
        }
        self.state = state;
        true
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.end(JobState::Stopped);
    }
}
