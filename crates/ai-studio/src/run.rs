//! One delegated task: what it may do, how much, until when, and what it did.

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use librecompose_project_core::{
    CommandError, GrantId, OperationId, PartId, ProjectId, ProposalId, SessionId, WorkError,
    WorkRevision, WorkScope, WorkVersionId,
};

use crate::caller::{Reply, RunAction};
use crate::{JobId, MockError, SoundId};

/// Identifies who asks: the attachment or adapter that the trusted side has
/// authenticated.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct CallerId(u128);

impl CallerId {
    /// Creates an identity from the value the trusted side gave the caller.
    pub const fn new(value: u128) -> Self {
        Self(value)
    }
}

/// Identifies a run within its session.
///
/// A run is one grant of the project service, so its identity comes from the
/// same record as every other identity of the session.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RunId(pub(crate) GrantId);

/// Counts how often the permissions of a run changed. A request of an earlier
/// generation has no effect.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Generation(u64);

impl Generation {
    /// The generation a run starts with.
    pub const FIRST: Self = Self(1);

    /// Returns the number.
    pub fn get(self) -> u64 {
        self.0
    }

    pub(crate) fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// Names a run the way its caller has to name it on every request.
///
/// It gives no right by itself: the studio checks each field, and that the
/// run belongs to the caller who asks.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RunKey {
    /// The project.
    pub project: ProjectId,
    /// The session of the project.
    pub session: SessionId,
    /// The run.
    pub run: RunId,
    /// The generation of its permissions that the caller knows.
    pub generation: Generation,
}

/// What a run may do. Each part is a right of its own and implies no other.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Permissions {
    /// The music it may read, and the music it may change on its own work
    /// versions.
    pub music: WorkScope,
    /// The parts whose mock sound it may change on its own work versions.
    pub tune: Vec<PartId>,
    /// Whether it may offer changes to the musician as a proposal.
    pub propose: bool,
    /// Whether it may start render jobs of its own work versions. A run whose
    /// limits allow no job has no such right, whatever is set here.
    pub render: bool,
}

/// A right that a run can lack.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Right {
    /// To read music.
    Read,
    /// To change music on its work versions.
    Edit,
    /// To change the mock sound of a part on its work versions.
    Tune,
    /// To make proposals.
    Propose,
    /// To start render jobs.
    Render,
}

/// Bounds of a whole run, or what is left of them. All of them are finite, and
/// only starting a new run gives more.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    /// Time from the start of the run to its deadline.
    pub duration: Duration,
    /// How many batches of music or sound it may stage, over all its work
    /// versions.
    pub iterations: u64,
    /// How many commands it may send. Every member of a batch counts, and so
    /// does every proposal and every render.
    pub commands: u64,
    /// How many of its render jobs may run at the same time. A run with none
    /// can never render: its request is refused with [`Refusal::Denied`],
    /// not with [`Refusal::Busy`].
    pub jobs: u64,
    /// How many frames it may render in total.
    pub frames: u64,
}

/// A limit that adds up over a run.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Resource {
    /// [`Limits::iterations`].
    Iterations,
    /// [`Limits::commands`].
    Commands,
    /// [`Limits::frames`].
    Frames,
}

/// A task the musician delegates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Task {
    /// Who works on it.
    pub caller: CallerId,
    /// What the caller may do.
    pub permissions: Permissions,
    /// How much of it.
    pub limits: Limits,
}

/// Whether a run may still do anything.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunState {
    /// Yes, within its rights and limits.
    Active,
    /// No: its deadline has come.
    Expired,
    /// No: the musician cancelled it.
    Cancelled,
}

/// One exact state of a work version: its music and its mock sound.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VersionState {
    /// The work version.
    pub version: WorkVersionId,
    /// The work revision of its music.
    pub revision: WorkRevision,
    /// Its mock sound.
    pub sound: SoundId,
}

/// What a run looks like at one moment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RunStatus {
    /// Whether it may still do anything.
    pub state: RunState,
    /// The generation of its permissions.
    pub generation: Generation,
    /// What is left of its limits: the time to its deadline, and the jobs that
    /// could start now. Once the run has ended, neither is left, as nothing
    /// of it can start any more. The iterations, commands and frames then
    /// say what it did not use.
    pub left: Limits,
    /// The latest state of each work version, in the order they were opened.
    /// It stays available after the run ended.
    pub versions: Vec<VersionState>,
}

/// Why the studio did not do what it was asked.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Refusal {
    /// The request names another project.
    WrongProject,
    /// The request names another session of the project.
    WrongSession,
    /// The session has no such run, or the run belongs to another caller. The
    /// two are not told apart.
    UnknownRun,
    /// The run has reached its deadline.
    Expired,
    /// The musician cancelled the run.
    Cancelled,
    /// The permissions of the run changed since the caller got its key.
    Superseded {
        /// The current generation.
        current: Generation,
    },
    /// The run does not have the right.
    Denied(Right),
    /// The operation identity already belongs to another request of the run.
    OperationConflict(OperationId),
    /// The request lists more changes than a work version can hold. It was
    /// not admitted.
    TooManyListed {
        /// How many changes a request may list.
        limit: usize,
    },
    /// The run has no such work version.
    UnknownVersion(WorkVersionId),
    /// The work version has moved on from the state the request names.
    Stale {
        /// Its current state.
        current: VersionState,
    },
    /// The request needs more than is left of a limit. None of it ran.
    OverBudget {
        /// The limit.
        resource: Resource,
        /// What the request needs.
        requested: u64,
        /// What is left.
        left: u64,
    },
    /// The run has as many jobs running as it may. The request is not queued:
    /// it can be made again later.
    Busy,
    /// The project service refused.
    Project(WorkError),
    /// The mock sound refused.
    Sound(MockError),
    /// The run has no such job.
    UnknownJob(JobId),
    /// The job is no longer running.
    JobOver(JobId),
    /// No finished render of exactly this proposal with the current sound of
    /// the project exists, so nobody has heard it.
    Unheard(ProposalId),
}

impl From<WorkError> for Refusal {
    fn from(error: WorkError) -> Self {
        Self::Project(error)
    }
}

impl From<CommandError> for Refusal {
    fn from(error: CommandError) -> Self {
        Self::Project(error.into())
    }
}

impl From<MockError> for Refusal {
    fn from(error: MockError) -> Self {
        Self::Sound(error)
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongProject => formatter.write_str("the request names another project"),
            Self::WrongSession => formatter.write_str("the request names another session"),
            Self::UnknownRun => formatter.write_str("the caller has no such run"),
            Self::Expired => formatter.write_str("the run has reached its deadline"),
            Self::Cancelled => formatter.write_str("the run was cancelled"),
            Self::Superseded { current } => write!(
                formatter,
                "the permissions of the run changed: the current generation is {}",
                current.get()
            ),
            Self::Denied(right) => write!(formatter, "the run may not {right:?}"),
            Self::OperationConflict(operation) => write!(
                formatter,
                "operation {operation:?} was already used for another request"
            ),
            Self::TooManyListed { limit } => {
                write!(formatter, "the request lists more than {limit} changes")
            }
            Self::UnknownVersion(version) => {
                write!(formatter, "the run has no work version {version:?}")
            }
            Self::Stale { current } => write!(
                formatter,
                "the work version has moved on to work revision {} and {:?}",
                current.revision.get(),
                current.sound
            ),
            Self::OverBudget {
                resource,
                requested,
                left,
            } => write!(
                formatter,
                "the request needs {requested} {resource:?}, but {left} are left"
            ),
            Self::Busy => formatter.write_str("every render job of the run is taken"),
            Self::Project(error) => error.fmt(formatter),
            Self::Sound(error) => error.fmt(formatter),
            Self::UnknownJob(job) => write!(formatter, "there is no job {job:?}"),
            Self::JobOver(job) => write!(formatter, "job {job:?} is no longer running"),
            Self::Unheard(proposal) => write!(
                formatter,
                "proposal {proposal:?} was not rendered with the current sound"
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// What one request takes from the limits.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cost {
    pub(crate) iterations: u64,
    pub(crate) commands: u64,
    pub(crate) frames: u64,
}

/// What a request did, kept for a retry.
#[derive(Debug)]
struct Entry {
    generation: Generation,
    action: RunAction,
    reply: Result<Reply, Refusal>,
}

/// The studio's record of a run.
#[derive(Debug)]
pub(crate) struct Run {
    pub(crate) caller: CallerId,
    pub(crate) generation: Generation,
    pub(crate) state: RunState,
    /// When it expires, on the studio's clock.
    pub(crate) deadline: Duration,
    /// The sound of the project when it started. Every work version starts
    /// from it, as its music starts from the granted snapshot.
    pub(crate) sound: SoundId,
    /// Its work versions, in the order they were opened.
    pub(crate) versions: Vec<WorkVersionId>,
    reads: bool,
    edits: bool,
    tunes: Vec<PartId>,
    proposes: bool,
    renders: bool,
    /// What is left of its limits, apart from the time and the jobs: the
    /// deadline tells one, and the studio counts the other.
    left: Limits,
    /// Every request it admitted. A request costs an iteration, a command or
    /// both, so the limits bound the ledger too.
    ledger: HashMap<OperationId, Entry>,
}

impl Run {
    pub(crate) fn new(task: &Task, now: Duration, sound: SoundId) -> Self {
        let permissions = &task.permissions;
        Self {
            caller: task.caller,
            generation: Generation::FIRST,
            state: RunState::Active,
            deadline: now.saturating_add(task.limits.duration),
            sound,
            versions: Vec::new(),
            reads: !permissions.music.read.is_empty(),
            edits: !permissions.music.edit.is_empty(),
            tunes: permissions.tune.clone(),
            proposes: permissions.propose,
            // Without a job to run in, no render can ever start.
            renders: permissions.render && task.limits.jobs > 0,
            left: task.limits,
            ledger: HashMap::new(),
        }
    }

    /// Keeps only the rights that `permissions` holds as well.
    pub(crate) fn narrow(&mut self, permissions: &Permissions) {
        self.reads &= !permissions.music.read.is_empty();
        self.edits &= !permissions.music.edit.is_empty();
        self.tunes.retain(|part| permissions.tune.contains(part));
        self.proposes &= permissions.propose;
        self.renders &= permissions.render;
        self.generation = self.generation.next();
    }

    /// Checks a right. A right to edit or read says nothing about where: the
    /// project service checks that.
    pub(crate) fn allows(&self, right: Right) -> Result<(), Refusal> {
        let held = match right {
            Right::Read => self.reads,
            Right::Edit => self.edits,
            Right::Tune => !self.tunes.is_empty(),
            Right::Propose => self.proposes,
            Right::Render => self.renders,
        };
        if held {
            Ok(())
        } else {
            Err(Refusal::Denied(right))
        }
    }

    pub(crate) fn may_tune(&self, part: PartId) -> bool {
        self.tunes.contains(&part)
    }

    /// Returns an error once the run has ended.
    pub(crate) fn is_active(&self) -> Result<(), Refusal> {
        match self.state {
            RunState::Active => Ok(()),
            RunState::Expired => Err(Refusal::Expired),
            RunState::Cancelled => Err(Refusal::Cancelled),
        }
    }

    /// Returns what is left of the limits when `running` jobs of the run are
    /// running. An ended run has no time left. Only an active run with the
    /// caller's render right has jobs left to start.
    pub(crate) fn left(&self, now: Duration, running: u64) -> Limits {
        let (duration, jobs) = match self.state {
            RunState::Active => {
                let jobs = if self.renders { self.left.jobs } else { 0 };
                (self.deadline.saturating_sub(now), jobs)
            }
            RunState::Expired | RunState::Cancelled => (Duration::ZERO, 0),
        };
        Limits {
            duration,
            jobs: jobs.saturating_sub(running),
            ..self.left
        }
    }

    /// Returns what an operation did, when it was admitted before.
    pub(crate) fn recorded(
        &self,
        operation: OperationId,
        generation: Generation,
        action: &RunAction,
    ) -> Option<Result<Reply, Refusal>> {
        let entry = self.ledger.get(&operation)?;
        if entry.generation == generation && entry.action == *action {
            Some(entry.reply.clone())
        } else {
            Some(Err(Refusal::OperationConflict(operation)))
        }
    }

    pub(crate) fn record(
        &mut self,
        operation: OperationId,
        action: RunAction,
        reply: Result<Reply, Refusal>,
    ) {
        let entry = Entry {
            generation: self.generation,
            action,
            reply,
        };
        self.ledger.insert(operation, entry);
    }

    /// Checks that the limits cover the whole cost of a request.
    pub(crate) fn affords(&self, cost: Cost) -> Result<(), Refusal> {
        let left = &self.left;
        let bounds = [
            (Resource::Iterations, cost.iterations, left.iterations),
            (Resource::Commands, cost.commands, left.commands),
            (Resource::Frames, cost.frames, left.frames),
        ];
        let over = bounds
            .into_iter()
            .find(|&(_, requested, left)| requested > left);
        match over {
            Some((resource, requested, left)) => Err(Refusal::OverBudget {
                resource,
                requested,
                left,
            }),
            None => Ok(()),
        }
    }

    /// Takes the whole cost of a request from the limits, or nothing. Nothing
    /// is ever given back.
    pub(crate) fn charge(&mut self, cost: Cost) -> Result<(), Refusal> {
        self.affords(cost)?;
        self.left.iterations -= cost.iterations;
        self.left.commands -= cost.commands;
        self.left.frames -= cost.frames;
        Ok(())
    }
}
