//! What the adapter of a run gets: a handle that reads and requests, and
//! cannot start, extend, review or approve anything.

use std::fmt;
use std::num::NonZeroU64;

use librecompose_project_core::{
    ChangeId, Command, OperationId, Playability, ProposalId, View, WorkVersion, WorkVersionId,
};

use crate::run::{Cost, VersionState};
use crate::{
    CallerId, JobId, JobState, MockChangeId, MockCommand, Refusal, Right, RunKey, RunStatus, Studio,
};

/// What a caller can ask its run to do.
///
/// It has no field for a deadline, a limit or a right, so no request can
/// change one. Every action on a work version names the exact state it was
/// made for.
#[derive(Clone, Debug, PartialEq)]
pub enum RunAction {
    /// Opens a work version on the music and sound the run started with, and
    /// stages a first batch on it. A batch that fails leaves no version.
    ///
    /// It needs the right to edit, also without commands. A run that may only
    /// change the sound or render therefore cannot start work of its own.
    Open {
        /// What every stage and selection of the version promises.
        playability: Playability,
        /// The commands, which may be none.
        commands: Vec<Command>,
    },
    /// Stages another batch on the music of a work version, all of it or
    /// nothing.
    Stage {
        /// The work version.
        on: VersionState,
        /// The commands.
        commands: Vec<Command>,
    },
    /// Changes the mock sound of a work version, by all of the commands or
    /// none.
    Tune {
        /// The work version.
        on: VersionState,
        /// The commands.
        commands: Vec<MockCommand>,
    },
    /// Offers changes of a work version to the musician as a proposal on the
    /// current project.
    Propose {
        /// The work version.
        from: VersionState,
        /// The changes, with everything they require. At most
        /// [`WorkVersion::MAX_CHANGES`] can be listed.
        changes: Vec<ChangeId>,
    },
    /// Starts a private render job of a work version.
    Render {
        /// The work version.
        of: VersionState,
        /// How many frames to render.
        frames: NonZeroU64,
    },
}

impl RunAction {
    fn right(&self) -> Right {
        match self {
            Self::Open { .. } | Self::Stage { .. } => Right::Edit,
            Self::Tune { .. } => Right::Tune,
            Self::Propose { .. } => Right::Propose,
            Self::Render { .. } => Right::Render,
        }
    }

    pub(crate) fn cost(&self) -> Cost {
        let batch = |commands: usize| Cost {
            iterations: 1,
            commands: commands as u64,
            frames: 0,
        };
        let single = Cost {
            commands: 1,
            ..Cost::default()
        };
        match self {
            Self::Open { commands, .. } | Self::Stage { commands, .. } => batch(commands.len()),
            Self::Tune { commands, .. } => batch(commands.len()),
            Self::Propose { .. } => single,
            Self::Render { frames, .. } => Cost {
                frames: frames.get(),
                ..single
            },
        }
    }

    /// Returns the state of a work version that the action was made for.
    fn expected(&self) -> Option<VersionState> {
        match *self {
            Self::Open { .. } => None,
            Self::Stage { on: expected, .. }
            | Self::Tune { on: expected, .. }
            | Self::Propose { from: expected, .. }
            | Self::Render { of: expected, .. } => Some(expected),
        }
    }
}

/// What an action did. It holds identities and no music: the caller reads the
/// music under the rights it has at that moment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Reply {
    /// The music of a work version is in a new state, or in the old one when
    /// the batch changed nothing.
    Staged {
        /// The state.
        state: VersionState,
        /// The changes the batch added, in its order.
        changes: Vec<StagedChange>,
    },
    /// The mock sound of a work version is in a new state, or in the old one
    /// when the batch changed nothing.
    Tuned {
        /// The state.
        state: VersionState,
        /// The changes the batch added, one for each command.
        changes: Vec<MockChangeId>,
    },
    /// The musician has a proposal to review.
    Proposed {
        /// The proposal.
        proposal: ProposalId,
    },
    /// A render job started.
    Rendering {
        /// The job.
        job: JobId,
    },
}

/// One change of the music that a batch added.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedChange {
    /// Its stable identity.
    pub id: ChangeId,
    /// How many commands of the batch it holds, following those of the change
    /// before it.
    pub commands: usize,
    /// The earlier changes that a selection must also hold.
    pub requires: Vec<ChangeId>,
}

/// The view of a [`Studio`] that the adapter of one caller receives.
///
/// It reaches the runs of that caller and nothing else. The studio checks
/// every call against the run as it is at that moment, in this order: the
/// project, the session, the run and its caller, whether the run is active,
/// the generation, and the right.
pub struct Caller<'a> {
    studio: &'a mut Studio,
    id: CallerId,
}

/// Shows who the caller is and nothing of the studio, which holds every run
/// and all the music.
impl fmt::Debug for Caller<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Caller")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl<'a> Caller<'a> {
    pub(crate) fn new(studio: &'a mut Studio, id: CallerId) -> Self {
        Self { studio, id }
    }

    /// Returns the state of a run and what is left of its limits.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::WrongProject`], [`Refusal::WrongSession`],
    /// [`Refusal::UnknownRun`], [`Refusal::Expired`], [`Refusal::Cancelled`]
    /// or [`Refusal::Superseded`].
    pub fn status(&mut self, key: RunKey) -> Result<RunStatus, Refusal> {
        self.studio.admit(self.id, key)?;
        self.studio.status_of(key.run)
    }

    /// Returns what the run may read of one of its work versions, or of the
    /// project as it was when the run started. It never shows what the
    /// musician did since.
    ///
    /// Reading costs nothing.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Caller::status`], [`Refusal::Denied`] with
    /// [`Right::Read`], or [`Refusal::UnknownVersion`].
    pub fn read(&mut self, key: RunKey, version: Option<WorkVersionId>) -> Result<View, Refusal> {
        self.studio.admit(self.id, key)?.allows(Right::Read)?;
        if let Some(version) = version {
            self.studio.version_state(key.run, version)?;
        }
        Ok(self.studio.delegate(key.run).view(version)?)
    }

    /// Returns how far a render job is that the caller started. It never gets
    /// the sound or a measurement of it.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Caller::status`], or [`Refusal::UnknownJob`].
    pub fn job(&mut self, key: RunKey, job: JobId) -> Result<JobState, Refusal> {
        self.studio.admit(self.id, key)?;
        self.studio.own_job(key.run, job)
    }

    /// Asks the run to do something, at most once for each operation identity.
    ///
    /// After the checks that every call makes, an operation that was admitted
    /// before returns its first reply again, also when it failed, and costs
    /// nothing. The same identity with another request, or under a later
    /// generation, is an [`Refusal::OperationConflict`]. A proposal that lists
    /// more changes than a version can hold is refused before that and is not
    /// recorded. The record keeps every admitted request as it came, so an
    /// adapter has to bound the size of a request. Then the studio checks
    /// that the work
    /// version is still in the state the request names, that the limits cover
    /// the whole request, and that a render finds a free job. A request that
    /// passes is admitted: it is charged in full before
    /// anything runs, and nothing is given back when it fails, is stopped or
    /// is cancelled. A request that does not pass costs nothing and is not
    /// recorded, and the studio never tries it again by itself.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Caller::status`], [`Refusal::Denied`],
    /// [`Refusal::TooManyListed`], [`Refusal::OperationConflict`],
    /// [`Refusal::UnknownVersion`],
    /// [`Refusal::Stale`], [`Refusal::OverBudget`] or [`Refusal::Busy`] for a
    /// request that was not admitted, and [`Refusal::Project`] or
    /// [`Refusal::Sound`] for one that failed.
    pub fn submit(
        &mut self,
        key: RunKey,
        operation: OperationId,
        action: RunAction,
    ) -> Result<Reply, Refusal> {
        let run = self.studio.admit(self.id, key)?;
        run.allows(action.right())?;
        if let RunAction::Tune { commands, .. } = &action
            && !commands.iter().all(|command| run.may_tune(command.part()))
        {
            return Err(Refusal::Denied(Right::Tune));
        }
        if let RunAction::Propose { changes, .. } = &action
            && changes.len() > WorkVersion::MAX_CHANGES
        {
            return Err(Refusal::TooManyListed {
                limit: WorkVersion::MAX_CHANGES,
            });
        }
        if let Some(reply) = run.recorded(operation, key.generation, &action) {
            return reply;
        }
        if let Some(expected) = action.expected() {
            self.studio.expect(key.run, expected)?;
        }
        self.studio.perform(key.run, operation, action)
    }
}
