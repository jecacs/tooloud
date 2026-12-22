//! Bounded work of an agent on an open project, next to a musician who keeps
//! the last word.
//!
//! A [`Studio`] owns the one [`CommandService`](librecompose_project_core::CommandService)
//! of a session. The musician's side edits, reviews, approves and undoes
//! through it. An agent reaches it through a [`Caller`] and only within a
//! *run*: a [`Task`] with rights, limits and a deadline that the musician's
//! side started. The project service still decides what a command means, which
//! changes fit together and what an approval publishes. This crate decides who
//! may ask, for how long and how much.
//!
//! # A run
//!
//! - **Start.** [`Studio::start`] gives a run the music and the sound of that
//!   moment. Its caller gets a [`RunKey`] and has to show it on every request.
//! - **Work.** The caller opens work versions and stages batches on them with
//!   [`Caller::submit`]. The project does not change, and each version keeps
//!   the base it started from while the musician goes on editing.
//! - **Choice.** The musician picks changes of a version with
//!   [`Studio::select`], or looks at what the caller offered. Either way the
//!   result is a proposal on the current project, made of exactly those
//!   changes.
//! - **Approval.** [`Studio::review`] and an approval through
//!   [`Studio::submit`] publish it as one transaction and one Undo step.
//! - **End.** A run ends when the musician cancels it or its deadline comes.
//!   It can then change and publish nothing, whichever way is tried. Its work
//!   versions stay, to look at.
//!
//! Every admitted request is charged against the [`Limits`] before it runs.
//! What fails, is stopped or is cancelled stays charged. A retry with the same
//! operation identity returns the first reply and costs nothing.
//!
//! # What is a stand-in
//!
//! Sound and rendering are mocks. A [`MockRack`] stands in for the state of
//! plugins, and a [`RenderTicket`] for the work of a renderer, so that rights,
//! budgets, selection and cancellation can be exercised without audio. Nothing
//! here publishes a mock sound. There is no model, no network and no storage:
//! a run lives in memory until the studio closes.
//!
//! # Example
//!
//! A caller tries fret 2 for `g1`, and the musician keeps it.
//!
//! ```
//! use std::time::Duration;
//!
//! use librecompose_ai_studio::{
//!     CallerId, Limits, Permissions, Refusal, Reply, RunAction, Studio, Task,
//! };
//! use librecompose_project_core::{
//!     Action, Alteration, Capo, Command, CommandService, Event, EventId, Evidence, Fingering,
//!     Fret, InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition,
//!     Note, NoteId, NoteValue, OperationId, OrdinaryLength, Part, PartId, Playability, Project,
//!     ProjectId, Rational, Request, Score, SessionId, SpelledPitch, Staff, StaffId, Step,
//!     StringNumber, Target, Timeline, Voice, VoiceNumber, WorkScope, WrittenValue,
//! };
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let bar = MeasureId::new(0x1001)?;
//! # let four_quarters = OrdinaryLength::new(Rational::new(4, 1)?)?;
//! # let timeline = Timeline::new([Measure::new(bar, four_quarters)])?;
//! # let g1 = NoteId::new(0x5001)?;
//! # let guitar = PartId::new(0x2001)?;
//! # let e4 = SpelledPitch::new(Step::E, Alteration::Natural, 4)?;
//! # let open_first_string = Fingering::new(StringNumber::new(1)?, Fret::OPEN);
//! # let event = Event::new(
//! #     EventId::new(0x4001)?,
//! #     MeasurePosition::new(bar, LocalOffset::ZERO),
//! #     WrittenValue::new(NoteValue::Quarter, 0)?,
//! #     Note::fretted(g1, e4, open_first_string),
//! # )?;
//! # let voice = Voice::new(VoiceNumber::new(1)?, [event])?;
//! # let staff = Staff::new(StaffId::new(0x3001)?, [voice])?;
//! # let part = Part::new(guitar, InstrumentAssignment::standard_guitar(Capo::NONE)?, [staff])?;
//! # let project = Project::new(ProjectId::new(0x7001)?, timeline, Some(Score::new([part])?))?;
//! // `project` holds the note g1 of a guitar on the open first string.
//! let session = SessionId::new(1)?;
//! let service = CommandService::open(project.clone(), session);
//! // A real clock measures from a fixed moment. This one stands still.
//! let mut studio = Studio::new(service, || Duration::ZERO);
//! let bar_one = vec![Target::Measures { part: guitar, measures: vec![bar] }];
//! let agent = CallerId::new(1);
//! let key = studio.start(&Task {
//!     caller: agent,
//!     permissions: Permissions {
//!         music: WorkScope { read: bar_one.clone(), edit: bar_one },
//!         ..Permissions::default()
//!     },
//!     limits: Limits {
//!         duration: Duration::from_secs(30),
//!         iterations: 3,
//!         commands: 12,
//!         jobs: 1,
//!         frames: 96_000,
//!     },
//! })?;
//!
//! let fret_two = Command::ChangeFret {
//!     note: g1,
//!     fingering: Fingering::new(StringNumber::new(1)?, Fret::new(2)),
//!     key: KeySignature::new(1)?,
//! };
//! let action = RunAction::Open {
//!     playability: Playability::Report,
//!     commands: vec![fret_two],
//! };
//! let reply = studio.caller(agent).submit(key, OperationId::new(1)?, action)?;
//! let Reply::Staged { state, changes } = reply else {
//!     panic!("a first batch is staged");
//! };
//! assert_eq!(studio.service().snapshot(), &project);
//!
//! // The musician keeps the change.
//! let proposal = studio.select(state, &[changes[0].id])?;
//! let review = studio.review(proposal, Evidence::ScoreOnly)?;
//! studio.submit(Request {
//!     project: project.id(),
//!     session,
//!     expected: studio.service().revision(),
//!     operation: OperationId::new(1)?,
//!     action: Action::Approve { proposal, review },
//! })?;
//! let kept = studio.service().snapshot().describe_note(g1).expect("g1 keeps its identity");
//! assert_eq!(kept.midi(), Some(66));
//!
//! // Once the musician cancels the run, its caller can do nothing.
//! studio.cancel(key.run)?;
//! assert_eq!(studio.caller(agent).read(key, None), Err(Refusal::Cancelled));
//! # Ok(())
//! # }
//! ```
//!
//! # What a caller cannot do
//!
//! An adapter gets a [`Caller`] and never the studio, and a caller has no
//! method that starts or narrows a run, reviews, approves or edits. Each
//! example below fails to compile. The last one compiles.
//!
//! ```compile_fail,E0599
//! # use librecompose_ai_studio::{Caller, Task};
//! fn grant_itself_a_run(caller: &mut Caller<'_>, task: &Task) {
//!     caller.start(task);
//! }
//! ```
//!
//! ```compile_fail,E0599
//! # use librecompose_ai_studio::Caller;
//! # use librecompose_project_core::{Evidence, ProposalId};
//! fn review_its_own_work(caller: &mut Caller<'_>, proposal: ProposalId) {
//!     caller.review(proposal, Evidence::ScoreOnly);
//! }
//! ```
//!
//! ```compile_fail,E0061
//! # use librecompose_ai_studio::Caller;
//! # use librecompose_project_core::Request;
//! fn approve_or_edit(caller: &mut Caller<'_>, request: Request) {
//!     caller.submit(request);
//! }
//! ```
//!
//! ```compile_fail,E0616
//! # use librecompose_ai_studio::{Caller, Studio};
//! fn reach_the_studio<'a>(caller: Caller<'a>) -> &'a mut Studio {
//!     caller.studio
//! }
//! ```
//!
//! ```
//! # use librecompose_ai_studio::{Caller, Refusal, Reply, RunAction, RunKey};
//! # use librecompose_project_core::OperationId;
//! fn work(
//!     caller: &mut Caller<'_>,
//!     key: RunKey,
//!     operation: OperationId,
//!     action: RunAction,
//! ) -> Result<Reply, Refusal> {
//!     caller.submit(key, operation, action)
//! }
//! ```

mod caller;
mod job;
mod mock;
mod run;
mod studio;

pub use caller::{Caller, Reply, RunAction, StagedChange};
pub use job::{Delivery, JobId, JobState, RenderTicket};
pub use mock::{
    MockChange, MockChangeId, MockCommand, MockDevice, MockError, MockRack, MockUnit, Percent,
    SoundId,
};
pub use run::{
    CallerId, Generation, Limits, Permissions, Refusal, Resource, Right, RunId, RunKey, RunState,
    RunStatus, Task, VersionState,
};
pub use studio::Studio;
