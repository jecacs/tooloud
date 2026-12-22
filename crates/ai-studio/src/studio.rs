//! The studio: the application service around one project service.

use std::collections::HashMap;
use std::fmt;
use std::num::NonZeroU64;
use std::time::Duration;

use librecompose_project_core::{
    ChangeId, Command, CommandError, CommandService, Evidence, OperationId, Playability, Project,
    ProposalId, Receipt, Request, ReviewId, SessionId, WorkDelegate, WorkRevision, WorkVersionId,
};

use crate::job::{Job, Subject};
use crate::mock::{Sounds, Trial};
use crate::run::Run;
use crate::{
    Caller, CallerId, Delivery, Generation, JobId, JobState, MockChange, MockChangeId, MockCommand,
    MockError, MockRack, Permissions, Refusal, RenderTicket, Reply, RunAction, RunId, RunKey,
    RunState, RunStatus, SoundId, StagedChange, Task, VersionState,
};

/// The one service of an open project that a desktop and the adapters of its
/// agents share.
///
/// It owns the [`CommandService`], so nothing changes the project behind its
/// back, and adds what a run of an agent needs: rights, limits, a deadline,
/// render jobs and a record of requests. What a command means, which changes
/// fit together and what an approval publishes stays with the project service.
///
/// The methods here are for the trusted side: the musician's own window and
/// the workers it starts. An adapter gets a [`Caller`].
///
/// Every call that can change something reads the clock once, before anything
/// else, and ends each run whose deadline has come. The whole call is judged
/// at that moment. An ended run has no rights left: its grant is
/// revoked and its jobs are stopped, so no request, delivery or approval of
/// its work succeeds, whichever way it takes. Work it published before stays,
/// and so do its work versions, to look at.
///
/// The studio starts no thread and has no timer. It notices a deadline at the
/// next call, so a host with real workers calls it, for example with
/// [`Studio::status`], when a deadline comes.
pub struct Studio {
    service: CommandService,
    clock: Box<dyn Fn() -> Duration + Send>,
    /// The latest time the clock has shown.
    now: Duration,
    runs: HashMap<RunId, Run>,
    /// The mock sound of every work version.
    trials: HashMap<WorkVersionId, Trial>,
    jobs: HashMap<JobId, Job>,
    sounds: Sounds,
    /// The last number given to a job or a mock change.
    issued: u64,
}

impl Studio {
    /// Opens a session of a project.
    ///
    /// The studio opens the project service itself. Every grant of the
    /// session is therefore the grant of one of its runs, with the rights,
    /// the limits and the deadline of that run, and no proposal or review
    /// exists that was made before the studio could know of it.
    ///
    /// `clock` returns the time since any fixed moment. A clock that jumps
    /// back does not give a run more time.
    pub fn new(
        project: Project,
        session: SessionId,
        clock: impl Fn() -> Duration + Send + 'static,
    ) -> Self {
        Self {
            service: CommandService::open(project, session),
            now: clock(),
            clock: Box::new(clock),
            runs: HashMap::new(),
            trials: HashMap::new(),
            jobs: HashMap::new(),
            sounds: Sounds::new(),
            issued: 0,
        }
    }

    /// Returns the project service to look at: the project, its history, work
    /// versions with their changes, and proposals with their differences.
    pub fn service(&self) -> &CommandService {
        &self.service
    }

    /// Performs a request of the trusted side, such as a manual edit, an
    /// approval, Undo or Redo, as [`CommandService::submit`] does.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`CommandService::submit`]. Approving work of a
    /// run that ended returns [`CommandError::GrantRevoked`], and
    /// [`Studio::status`] says how it ended.
    pub fn submit(&mut self, request: Request) -> Result<Receipt, CommandError> {
        self.observe();
        self.service.submit(request)
    }

    /// Starts a run on the current project and the current mock sound, and
    /// returns the key its caller needs.
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::SessionIdentitiesExhausted`].
    pub fn start(&mut self, task: &Task) -> Result<RunKey, CommandError> {
        self.observe();
        let run = RunId(self.service.grant_work(&task.permissions.music)?);
        let started = Run::new(task, self.now, self.sounds.current());
        self.runs.insert(run, started);
        Ok(self.key(run, Generation::FIRST))
    }

    /// Takes rights from a run and returns the key of the new generation. It
    /// keeps what it had before only where `permissions` has it too, so
    /// narrowing never adds a right.
    ///
    /// Jobs that are running are stopped, reviews of its proposals are revoked
    /// and requests with the old key are refused.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::UnknownRun`], [`Refusal::Expired`] or
    /// [`Refusal::Cancelled`].
    pub fn narrow(&mut self, run: RunId, permissions: &Permissions) -> Result<RunKey, Refusal> {
        self.observe();
        self.active(run)?;
        self.service.narrow_grant(run.0, &permissions.music)?;
        let held = self.run_mut(run)?;
        held.narrow(permissions);
        let generation = held.generation;
        self.stop_jobs(run);
        Ok(self.key(run, generation))
    }

    /// Cancels a run. What it published before stays.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::UnknownRun`], or [`Refusal::Expired`] or
    /// [`Refusal::Cancelled`] when the run had ended before.
    pub fn cancel(&mut self, run: RunId) -> Result<(), Refusal> {
        self.observe();
        self.active(run)?;
        self.end(run, RunState::Cancelled);
        Ok(())
    }

    /// Returns the state of a run, also of one that ended.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::UnknownRun`].
    pub fn status(&mut self, run: RunId) -> Result<RunStatus, Refusal> {
        self.observe();
        self.status_of(run)
    }

    /// Returns the state of a run at the moment the clock was last read.
    pub(crate) fn status_of(&self, run: RunId) -> Result<RunStatus, Refusal> {
        let held = self.runs.get(&run).ok_or(Refusal::UnknownRun)?;
        let versions = held.versions.iter();
        Ok(RunStatus {
            state: held.state,
            generation: held.generation,
            left: held.left(self.now, self.running(run)),
            versions: versions
                .map(|&version| self.version_state(run, version))
                .collect::<Result<_, _>>()?,
        })
    }

    /// Makes a proposal of exactly the changes the musician chose from a work
    /// version, as [`CommandService::select`] does. It costs the run nothing.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::UnknownVersion`], [`Refusal::Expired`],
    /// [`Refusal::Cancelled`], [`Refusal::Stale`], or [`Refusal::Project`]
    /// with the reason of the project service.
    pub fn select(
        &mut self,
        from: VersionState,
        changes: &[ChangeId],
    ) -> Result<ProposalId, Refusal> {
        self.observe();
        self.run_of(from)?;
        let selected = self.service.select(from.version, from.revision, changes)?;
        Ok(selected)
    }

    /// Reviews a proposal, as [`CommandService::review`] does.
    ///
    /// Work of a run counts as heard only after [`Studio::audition`] rendered
    /// exactly this proposal with the current sound of the project, and the
    /// render finished.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::Unheard`], or [`Refusal::Project`] with the reason
    /// of the project service.
    pub fn review(
        &mut self,
        proposal: ProposalId,
        evidence: Evidence,
    ) -> Result<ReviewId, Refusal> {
        self.observe();
        let shown = self.service.proposal(proposal);
        let of_run = shown.is_some_and(|proposal| proposal.grant().is_some());
        if of_run && evidence == Evidence::Audition && !self.heard(proposal) {
            return Err(Refusal::Unheard(proposal));
        }
        Ok(self.service.review(proposal, evidence)?)
    }

    /// Returns the view of the studio for the adapter of one caller.
    pub fn caller(&mut self, id: CallerId) -> Caller<'_> {
        Caller::new(self, id)
    }
}

/// Mock sound and render jobs, for the trusted side.
impl Studio {
    /// Returns the current sound of the project.
    pub fn sound(&self) -> SoundId {
        self.sounds.current()
    }

    /// Returns the devices of a sound.
    pub fn rack(&self, sound: SoundId) -> Option<&MockRack> {
        self.sounds.rack(sound).ok()
    }

    /// Sets the sound of the project, as if the musician had turned a control.
    /// Every audition so far is stale, also when the devices are the same.
    pub fn set_sound(&mut self, rack: MockRack) -> SoundId {
        self.observe();
        self.service.record_sound_change();
        self.sounds.set_current(rack)
    }

    /// Returns the mock changes of a work version, in the order they were
    /// made.
    pub fn mock_changes(&self, version: WorkVersionId) -> &[MockChange] {
        self.trials
            .get(&version)
            .map_or(&[], |trial| &trial.changes)
    }

    /// Makes a sound of exactly the mock changes the musician chose from a
    /// work version, to hear in an audition. The sound of the project stays as
    /// it is.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::UnknownVersion`], [`Refusal::Expired`],
    /// [`Refusal::Cancelled`], [`Refusal::Stale`], or [`Refusal::Sound`] with
    /// [`MockError::SoundChanged`], [`MockError::UnknownChange`] or
    /// [`MockError::MissingPrerequisite`].
    pub fn select_sound(
        &mut self,
        from: VersionState,
        changes: &[MockChangeId],
    ) -> Result<SoundId, Refusal> {
        self.observe();
        let run = self.run_of(from)?;
        let base = self.active(run)?.sound;
        if base != self.sounds.current() {
            return Err(MockError::SoundChanged.into());
        }
        let trial = self.trial_mut(from.version)?;
        let commands = trial.chosen(changes)?;
        let rack = self.sounds.rack(base)?.with(&commands)?;
        Ok(self.sounds.add(rack))
    }

    /// Starts a render for the musician to hear: exactly what an approval of a
    /// run's proposal would publish now, with a sound. The limits of the run do
    /// not count it, and it stops when the run ends or is narrowed.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::UnknownRun`] for a proposal that no run made,
    /// [`Refusal::Expired`], [`Refusal::Cancelled`], [`Refusal::Project`] with
    /// an error of [`CommandService::audition`], or [`Refusal::Sound`] with
    /// [`MockError::UnknownSound`].
    pub fn audition(
        &mut self,
        proposal: ProposalId,
        sound: SoundId,
        frames: NonZeroU64,
    ) -> Result<JobId, Refusal> {
        self.observe();
        let shown = self.service.proposal(proposal);
        let shown = shown.ok_or(CommandError::UnknownProposal(proposal))?;
        let run = RunId(shown.grant().ok_or(Refusal::UnknownRun)?);
        self.active(run)?;
        self.start_job(run, Subject::Audition(proposal, sound), frames)
    }

    /// Returns what a worker needs to render a job, while the job runs.
    pub fn ticket(&mut self, job: JobId) -> Option<RenderTicket> {
        self.observe();
        self.jobs.get(&job)?.ticket().cloned()
    }

    /// Returns how far a job is.
    pub fn job(&mut self, job: JobId) -> Option<JobState> {
        self.observe();
        self.jobs.get(&job).map(Job::state)
    }

    /// Takes what a worker reports about a job, while the job runs.
    ///
    /// A job that the studio stopped takes nothing any more, and a job that
    /// started since has another identity, so a late report changes neither.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::WrongProject`], [`Refusal::WrongSession`],
    /// [`Refusal::UnknownJob`], [`Refusal::Expired`], [`Refusal::Cancelled`],
    /// or [`Refusal::JobOver`] when the job has ended already, also because
    /// its run was narrowed.
    pub fn deliver(&mut self, ticket: &RenderTicket, delivery: Delivery) -> Result<(), Refusal> {
        self.observe();
        if ticket.music().id() != self.service.snapshot().id() {
            return Err(Refusal::WrongProject);
        }
        if ticket.session != self.service.session() {
            return Err(Refusal::WrongSession);
        }
        let id = ticket.job();
        let run = self.jobs.get(&id).ok_or(Refusal::UnknownJob(id))?.run;
        self.active(run)?;
        let state = match delivery {
            Delivery::Rendered => JobState::Finished,
            Delivery::Failed => JobState::Failed,
        };
        let job = self.jobs.get_mut(&id);
        if job.is_some_and(|job| job.end(state)) {
            Ok(())
        } else {
            Err(Refusal::JobOver(id))
        }
    }
}

/// What every operation shares.
impl Studio {
    /// Reads the clock and ends every run whose deadline has come.
    fn observe(&mut self) {
        self.now = self.now.max((self.clock)());
        let over = |run: &Run| run.state == RunState::Active && self.now >= run.deadline;
        let expired: Vec<RunId> = self
            .runs
            .iter()
            .filter(|(_, run)| over(run))
            .map(|(&id, _)| id)
            .collect();
        for run in expired {
            self.end(run, RunState::Expired);
        }
    }

    /// Takes every right from a run.
    fn end(&mut self, run: RunId, state: RunState) {
        if let Some(held) = self.runs.get_mut(&run) {
            held.state = state;
        }
        // Every run has a grant, so there is always one to revoke.
        self.service.revoke_grant(run.0).ok();
        self.stop_jobs(run);
    }

    fn stop_jobs(&mut self, run: RunId) {
        for job in self.jobs.values_mut().filter(|job| job.run == run) {
            job.end(JobState::Stopped);
        }
    }

    /// Counts the jobs of a run's caller that are still running.
    fn running(&self, run: RunId) -> u64 {
        let jobs = self.jobs.values();
        jobs.filter(|job| job.is_private_to(run) && job.state() == JobState::Running)
            .count() as u64
    }

    fn key(&self, run: RunId, generation: Generation) -> RunKey {
        RunKey {
            project: self.service.snapshot().id(),
            session: self.service.session(),
            run,
            generation,
        }
    }

    /// Returns a run that a caller may use with a key.
    pub(crate) fn admit(&mut self, caller: CallerId, key: RunKey) -> Result<&Run, Refusal> {
        self.observe();
        if key.project != self.service.snapshot().id() {
            return Err(Refusal::WrongProject);
        }
        if key.session != self.service.session() {
            return Err(Refusal::WrongSession);
        }
        let run = self.runs.get(&key.run);
        let run = run
            .filter(|run| run.caller == caller)
            .ok_or(Refusal::UnknownRun)?;
        run.is_active()?;
        if run.generation != key.generation {
            return Err(Refusal::Superseded {
                current: run.generation,
            });
        }
        Ok(run)
    }

    fn active(&self, run: RunId) -> Result<&Run, Refusal> {
        let run = self.runs.get(&run).ok_or(Refusal::UnknownRun)?;
        run.is_active()?;
        Ok(run)
    }

    pub(crate) fn run_mut(&mut self, run: RunId) -> Result<&mut Run, Refusal> {
        self.runs.get_mut(&run).ok_or(Refusal::UnknownRun)
    }

    fn trial_mut(&mut self, version: WorkVersionId) -> Result<&mut Trial, Refusal> {
        let trial = self.trials.get_mut(&version);
        trial.ok_or(Refusal::UnknownVersion(version))
    }

    pub(crate) fn delegate(&mut self, run: RunId) -> WorkDelegate<'_> {
        self.service.work_delegate(run.0)
    }

    /// Returns the current state of a work version of a run.
    pub(crate) fn version_state(
        &self,
        run: RunId,
        version: WorkVersionId,
    ) -> Result<VersionState, Refusal> {
        let work = self.service.work(version);
        let work = work.filter(|work| work.grant() == run.0);
        match (work, self.trials.get(&version)) {
            (Some(work), Some(trial)) => Ok(VersionState {
                version,
                revision: work.revision(),
                sound: trial.sound,
            }),
            _ => Err(Refusal::UnknownVersion(version)),
        }
    }

    /// Checks that a work version of a run is still in a state.
    pub(crate) fn expect(&self, run: RunId, expected: VersionState) -> Result<(), Refusal> {
        let current = self.version_state(run, expected.version)?;
        if current == expected {
            Ok(())
        } else {
            Err(Refusal::Stale { current })
        }
    }

    /// Returns the active run of a work version that is still in a state.
    fn run_of(&self, expected: VersionState) -> Result<RunId, Refusal> {
        let work = self.service.work(expected.version);
        let work = work.ok_or(Refusal::UnknownVersion(expected.version))?;
        let run = RunId(work.grant());
        self.active(run)?;
        self.expect(run, expected)?;
        Ok(run)
    }

    fn heard(&self, proposal: ProposalId) -> bool {
        let exact = Subject::Audition(proposal, self.sounds.current());
        let mut jobs = self.jobs.values();
        jobs.any(|job| job.state() == JobState::Finished && job.subject == exact)
    }
}

/// The actions of a caller.
impl Studio {
    /// Charges an action, runs it and keeps the reply for a retry.
    pub(crate) fn perform(
        &mut self,
        run: RunId,
        operation: OperationId,
        action: RunAction,
    ) -> Result<Reply, Refusal> {
        // A request past a limit can never pass. A busy one can, later.
        let cost = action.cost();
        self.active(run)?.affords(cost)?;
        if matches!(action, RunAction::Render { .. }) && self.status_of(run)?.left.jobs == 0 {
            return Err(Refusal::Busy);
        }
        self.run_mut(run)?.charge(cost)?;
        let reply = match &action {
            RunAction::Open {
                playability,
                commands,
            } => self.open(run, *playability, commands),
            RunAction::Stage { on, commands } => self.stage(run, *on, commands),
            RunAction::Tune { on, commands } => self.tune(run, *on, commands),
            RunAction::Propose { from, changes } => self.propose(run, *from, changes),
            RunAction::Render { of, frames } => self.render(run, *of, *frames),
        };
        self.run_mut(run)?.record(operation, action, reply.clone());
        reply
    }

    fn open(
        &mut self,
        run: RunId,
        playability: Playability,
        commands: &[Command],
    ) -> Result<Reply, Refusal> {
        let sound = self.active(run)?.sound;
        let mut delegate = self.delegate(run);
        let version = delegate.open(playability)?;
        if let Err(error) = delegate.stage(version, WorkRevision::INITIAL, commands) {
            delegate.discard(version)?;
            return Err(error.into());
        }
        let trial = Trial {
            changes: Vec::new(),
            sound,
        };
        self.trials.insert(version, trial);
        self.run_mut(run)?.versions.push(version);
        self.staged(run, version, WorkRevision::INITIAL)
    }

    fn stage(
        &mut self,
        run: RunId,
        on: VersionState,
        commands: &[Command],
    ) -> Result<Reply, Refusal> {
        self.delegate(run)
            .stage(on.version, on.revision, commands)?;
        self.staged(run, on.version, on.revision)
    }

    /// Reports what a stage added after a work revision.
    fn staged(
        &self,
        run: RunId,
        version: WorkVersionId,
        before: WorkRevision,
    ) -> Result<Reply, Refusal> {
        let work = self.service.work(version);
        let changes = work.map_or(&[][..], |work| work.changes()).iter();
        Ok(Reply::Staged {
            state: self.version_state(run, version)?,
            changes: changes
                .filter(|change| change.stage() > before)
                .map(|change| StagedChange {
                    id: change.id(),
                    commands: change.commands().len(),
                    requires: change.requires().to_vec(),
                })
                .collect(),
        })
    }

    fn tune(
        &mut self,
        run: RunId,
        on: VersionState,
        commands: &[MockCommand],
    ) -> Result<Reply, Refusal> {
        let before = self.sounds.rack(on.sound)?;
        let after = before.with(commands)?;
        if after == *before {
            return Ok(Reply::Tuned {
                state: on,
                changes: Vec::new(),
            });
        }
        let sound = self.sounds.add(after);
        let mut issued = self.issued;
        let trial = self.trial_mut(on.version)?;
        let known = trial.changes.len();
        let issue = || {
            issued += 1;
            MockChangeId(issued)
        };
        trial.accept(commands, issue, sound);
        let changes = trial.changes[known..].iter();
        let changes = changes.map(|change| change.id).collect();
        self.issued = issued;
        Ok(Reply::Tuned {
            state: self.version_state(run, on.version)?,
            changes,
        })
    }

    fn propose(
        &mut self,
        run: RunId,
        from: VersionState,
        changes: &[ChangeId],
    ) -> Result<Reply, Refusal> {
        let mut delegate = self.delegate(run);
        let proposal = delegate.select(from.version, from.revision, changes)?;
        Ok(Reply::Proposed { proposal })
    }

    fn render(
        &mut self,
        run: RunId,
        of: VersionState,
        frames: NonZeroU64,
    ) -> Result<Reply, Refusal> {
        let job = self.start_job(run, Subject::Version(of), frames)?;
        Ok(Reply::Rendering { job })
    }

    /// Starts a job on immutable copies of what it renders.
    fn start_job(
        &mut self,
        run: RunId,
        subject: Subject,
        frames: NonZeroU64,
    ) -> Result<JobId, Refusal> {
        let (music, sound) = match subject {
            Subject::Version(of) => {
                let work = self.service.work(of.version);
                let work = work.ok_or(Refusal::UnknownVersion(of.version))?;
                (work.candidate(), of.sound)
            }
            Subject::Audition(proposal, sound) => (self.service.audition(proposal)?, sound),
        };
        let sound = self.sounds.rack(sound)?.clone();
        let session = self.service.session();
        self.issued += 1;
        let id = JobId(self.issued);
        let ticket = RenderTicket::new(session, id, music.clone(), sound, frames);
        self.jobs.insert(id, Job::new(run, subject, ticket));
        Ok(id)
    }

    /// Returns how far a job is that the caller of a run started. Any other
    /// job looks like a missing one.
    pub(crate) fn own_job(&self, run: RunId, id: JobId) -> Result<JobState, Refusal> {
        let job = self.jobs.get(&id).filter(|job| job.is_private_to(run));
        job.map(Job::state).ok_or(Refusal::UnknownJob(id))
    }
}

impl fmt::Debug for Studio {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Studio")
            .field("service", &self.service)
            .field("now", &self.now)
            .field("runs", &self.runs)
            .field("jobs", &self.jobs)
            .finish_non_exhaustive()
    }
}
