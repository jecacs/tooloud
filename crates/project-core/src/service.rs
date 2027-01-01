//! The command service: the one path that changes a project.
//!
//! A [`CommandService`] holds one open session of a project: the current
//! snapshot, its [`Revision`], the Undo and Redo stacks, the receipts of
//! accepted operations and the proposals, reviews and grants of the session.
//! Every change goes through [`CommandService::submit`], which checks the
//! request, computes the change on the service's own snapshot and publishes
//! all of it or nothing.
//!
//! The checks run in a fixed order. A request for another project or session
//! is refused first, so a receipt never answers a request outside its scope.
//! A request of a [`Delegate`] then needs a live grant that allows its action.
//! Then a known operation identity returns its original receipt when the
//! request is identical, or a conflict when it differs. Only a new operation
//! must name the current revision. Undo, Redo, proposals and approvals follow
//! the same rules.
//!
//! The holder of the service is the trusted caller, normally the desktop. It
//! alone records reviews, issues and revokes grants and approves proposals.
//! An adapter for an agent gets a [`Delegate`] instead, which can only
//! propose and discard within its grant, or a [`WorkDelegate`], which sees only
//! what its grant shows and works on isolated [`WorkVersion`]s. A work version
//! is not part of the history: nothing of it is published before the trusted
//! caller approves a proposal with changes selected from it.
//!
//! `submit` takes `&mut self`, so Rust lets one caller at a time change the
//! session. The checks and the publication therefore form one serialized step.
//! A caller that shares the service across threads puts it behind a lock.

mod history;
mod work;

pub use history::HistoryPoint;

pub use work::WorkDelegate;

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;

use crate::draft::{Draft, Finished, transplant_score};
use crate::identity::IdentitySequence;
use crate::proposal::{Built, Heard, Pending, Review, State, Versions};
use crate::scope::Grant;
use crate::{
    Action, Command, CommandResult, Delegate, Dependency, Diagnostic, Effect, Evidence,
    GraceNoteSource, GrantId, MeasureId, NoteId, NoteRef, NoteSource, Occurrence, OperationId,
    PlacementChange, Playability, Project, ProjectId, Proposal, ProposalId, RegionSpan, Rejection,
    Request, ReviewId, Revision, Selection, SessionId, StaffId, StructureError, Target,
    TransactionId, VoiceSlot, WorkVersion, WorkVersionId,
};

/// The record of an accepted operation, returned again for an identical retry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Receipt {
    /// The operation the receipt answers.
    pub operation: OperationId,
    /// The revision after the operation: a new one after a commit, the
    /// revision of the request when nothing changed.
    pub revision: Revision,
    /// What happened.
    pub outcome: Outcome,
}

impl Receipt {
    /// Returns the transaction of a committed change, or `None` when nothing
    /// changed.
    pub fn transaction(&self) -> Option<TransactionId> {
        match self.outcome {
            Outcome::Unchanged | Outcome::Proposed { .. } | Outcome::Discarded { .. } => None,
            Outcome::Edited { transaction, .. }
            | Outcome::Undone { transaction, .. }
            | Outcome::Redone { transaction, .. } => Some(transaction),
        }
    }
}

/// What an accepted operation did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// The batch would leave the project exactly as it was, including every
    /// spelling, stop and written override. No revision, transaction or undo
    /// step was created.
    Unchanged,
    /// The batch, or the approved proposal, was committed as one transaction
    /// and one undo step. A pending Redo was cleared.
    Edited {
        /// The new transaction.
        transaction: TransactionId,
        /// The spans the batch changed.
        region: Vec<RegionSpan>,
        /// What each command did, in the order of the commands.
        results: Vec<CommandResult>,
        /// The playability diagnostics of the result that involve a note the
        /// batch created or changed.
        diagnostics: Vec<Diagnostic>,
        /// What changed in the timing and the clips.
        placement: Vec<PlacementChange>,
    },
    /// Undo restored the music from before a transaction.
    Undone {
        /// The new transaction that records the Undo.
        transaction: TransactionId,
        /// The spans that the undone transaction changed.
        region: Vec<RegionSpan>,
        /// The transaction whose change was undone.
        undone: TransactionId,
        /// What the undone transaction changed in the timing and the clips.
        placement: Vec<PlacementChange>,
    },
    /// Redo restored the music from after a transaction.
    Redone {
        /// The new transaction that records the Redo.
        transaction: TransactionId,
        /// The spans that the redone transaction changed.
        region: Vec<RegionSpan>,
        /// The transaction whose change was redone.
        redone: TransactionId,
        /// What the redone transaction changed in the timing and the clips.
        placement: Vec<PlacementChange>,
    },
    /// A proposal was built and kept for review. Nothing was published.
    Proposed {
        /// The new proposal, which [`CommandService::proposal`] shows.
        proposal: ProposalId,
    },
    /// A proposal was withdrawn. Nothing was published.
    Discarded {
        /// The withdrawn proposal.
        proposal: ProposalId,
    },
}

/// A note that a refused playability finding names, located in the rejected
/// candidate.
///
/// A rejected batch publishes nothing, and the identities of the notes and
/// events it created were provisional: the service retired them, and no
/// snapshot holds them. The note's place and the commands that made it what it
/// is identify it instead.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnplayableNote {
    /// The note, its event, part, voice slot, position and rhythm in the
    /// rejected candidate.
    pub source: NoteSource,
    /// Whether the batch created the note. A note it did not create keeps its
    /// identity in the current snapshot.
    pub created: bool,
    /// The commands of the batch, by index, that created the note or changed
    /// it or the length of its event at their step, in order, for a note that
    /// the batch created or changed. A command that left the note and its
    /// length as they were at its step is not listed. A note that ends as it
    /// was in the snapshot lists none, even if a command changed it on the
    /// way.
    pub commands: Vec<usize>,
}

/// A grace note that a refused playability finding names, located in the
/// rejected candidate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnplayableGraceNote {
    /// The grace note, its grace event, part, voice slot and placement in the
    /// rejected candidate.
    pub source: GraceNoteSource,
    /// Whether the batch created the grace note.
    pub created: bool,
    /// The commands of the batch, by index, that created or changed the grace
    /// note at their step, in order.
    pub commands: Vec<usize>,
}

/// Why the service refused a request.
///
/// The refusal changes no music, revision, stack, receipt, proposal, review
/// or grant. A rejected batch or proposal still retires the identities it
/// issued: its error may name them, and no issued identity is ever issued
/// again.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommandError {
    /// The request names another project.
    WrongProject(ProjectId),
    /// The request names a session other than the open one, for example a
    /// session that ended. Its outcome there is unknown here, so the client
    /// must read the current state before it asks again.
    WrongSession(SessionId),
    /// The operation identity was accepted earlier with a different request,
    /// or from another caller.
    OperationConflict(OperationId),
    /// A new operation was based on a revision that is no longer current.
    StaleRevision {
        /// The revision the request named.
        expected: Revision,
        /// The current revision.
        current: Revision,
    },
    /// The Undo stack is empty.
    NothingToUndo,
    /// The Redo stack is empty.
    NothingToRedo,
    /// A targeted Undo named a transaction that is not the most recent one on
    /// the Undo stack, so undoing it would also undo later work.
    NotHistoryHead {
        /// The transaction the request named.
        requested: TransactionId,
        /// The most recent transaction on the Undo stack, if any.
        head: Option<TransactionId>,
    },
    /// One command of the batch could not apply.
    Rejected {
        /// The index of the failed command in the batch.
        command: usize,
        /// Why it failed.
        reason: Rejection,
    },
    /// The batch required a playable result, but these diagnostics involve
    /// notes it creates or changes. A finding about two notes can have
    /// several contributing commands, so no single command is blamed.
    Unplayable {
        /// The findings about notes the batch creates or changes, in the
        /// order of [`Project::diagnostics`].
        diagnostics: Vec<Diagnostic>,
        /// Every ordinary note that the findings name, located in the rejected
        /// candidate, in the order the findings first name them.
        notes: Vec<UnplayableNote>,
        /// Every grace note that the findings name, located in the rejected
        /// candidate, in the order the findings first name them.
        grace_notes: Vec<UnplayableGraceNote>,
    },
    /// The candidate failed validation as a whole. The checks of each command
    /// catch most structural problems first. What is left is what only the
    /// finished batch can show, such as a tie whose ends no longer match or
    /// meet ([`StructureError::TiePitchMismatch`],
    /// [`StructureError::InvalidTieAdjacency`]) or a written key that does not
    /// fit a new transposition ([`StructureError::UnrepresentableConcertKey`]).
    /// A later command could still have put these right. Only the whole
    /// project can count its string conflicts
    /// ([`StructureError::TooManyStringConflicts`]).
    Invalid(StructureError),
    /// The project's revision sequence has reached its last representable
    /// revision.
    RevisionsExhausted,
    /// The session has issued every transaction identity.
    TransactionsExhausted,
    /// The session has issued every proposal, review and grant identity.
    SessionIdentitiesExhausted,
    /// A delegate asked for an action that only the trusted caller may take,
    /// or for a proposal made under another grant. Also a grant of proposals
    /// used for a work version, or the other way round, or a request that
    /// proposes a local-only command.
    Denied,
    /// The session has no grant with this identity.
    UnknownGrant(GrantId),
    /// The trusted caller revoked the grant.
    GrantRevoked(GrantId),
    /// The grant no longer covers a target of a selected command or does not
    /// cover a proposed write.
    OutOfScope {
        /// The grant.
        grant: GrantId,
        /// The first fact outside it.
        dependency: Dependency,
    },
    /// The session has no proposal with this identity.
    UnknownProposal(ProposalId),
    /// The proposal was discarded and can never be approved.
    ProposalDiscarded(ProposalId),
    /// The proposal was approved already. A proposal is consumed once,
    /// whatever operation identity a later approval uses.
    ProposalConsumed {
        /// The proposal.
        proposal: ProposalId,
        /// The transaction its approval published, or `None` when the
        /// approval changed nothing.
        transaction: Option<TransactionId>,
    },
    /// A fact that the proposal read has changed since its base, so the
    /// reviewed candidate is no longer what an approval would publish. A new
    /// proposal is needed. Undo does not make it fresh again.
    StaleProposal {
        /// The proposal.
        proposal: ProposalId,
        /// The facts read whose versions changed, in the order they were
        /// read.
        changed: Vec<Dependency>,
    },
    /// The session has no review with this identity.
    UnknownReview(ReviewId),
    /// The review is of another proposal.
    ReviewMismatch {
        /// The review.
        review: ReviewId,
        /// The proposal the approval named.
        proposal: ProposalId,
    },
    /// The trusted caller revoked the review or replaced it with a later
    /// review of the same proposal.
    ReviewRevoked(ReviewId),
    /// The review was an audition, and the project or the sound outside it
    /// changed since, so the approval cannot count as heard. A score-only
    /// review can still approve the proposal while it is fresh.
    AuditionStale(ReviewId),
    /// An audition renders the proposal's candidate, which is what an
    /// approval would publish only while nothing was published since the
    /// base. Build a new proposal on the current revision to hear it, or
    /// review the score only.
    AuditionNotCurrent {
        /// The proposal.
        proposal: ProposalId,
        /// Its base revision.
        base: Revision,
        /// The current revision.
        current: Revision,
    },
}

impl fmt::Display for CommandError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongProject(project) => {
                write!(formatter, "the session does not hold project {project:?}")
            }
            Self::WrongSession(session) => {
                write!(formatter, "session {session:?} is not the open session")
            }
            Self::OperationConflict(operation) => write!(
                formatter,
                "operation {operation:?} was accepted with a different request"
            ),
            Self::StaleRevision { expected, current } => write!(
                formatter,
                "the request is based on revision {}, but the current revision is {}",
                expected.get(),
                current.get()
            ),
            Self::NothingToUndo => formatter.write_str("there is nothing to undo"),
            Self::NothingToRedo => formatter.write_str("there is nothing to redo"),
            Self::NotHistoryHead { requested, head } => write!(
                formatter,
                "transaction {requested:?} is not the most recent one to undo, which is {head:?}"
            ),
            Self::Rejected { command, reason } => {
                write!(formatter, "command {command} of the batch failed: {reason}")
            }
            Self::Unplayable { diagnostics, .. } => write!(
                formatter,
                "the batch required a playable result, but {} diagnostics involve its notes",
                diagnostics.len()
            ),
            Self::Invalid(error) => write!(formatter, "the result is invalid: {error}"),
            Self::RevisionsExhausted => {
                formatter.write_str("the project has used every revision number")
            }
            Self::TransactionsExhausted => {
                formatter.write_str("the session has issued every transaction identity")
            }
            Self::SessionIdentitiesExhausted => formatter
                .write_str("the session has issued every proposal, review and grant identity"),
            Self::Denied => formatter.write_str("the command service denied this request"),
            Self::UnknownGrant(grant) => write!(formatter, "the session has no grant {grant:?}"),
            Self::GrantRevoked(grant) => write!(formatter, "grant {grant:?} was revoked"),
            Self::OutOfScope { grant, dependency } => {
                write!(formatter, "grant {grant:?} does not cover {dependency:?}")
            }
            Self::UnknownProposal(proposal) => {
                write!(formatter, "the session has no proposal {proposal:?}")
            }
            Self::ProposalDiscarded(proposal) => {
                write!(formatter, "proposal {proposal:?} was discarded")
            }
            Self::ProposalConsumed { proposal, .. } => {
                write!(formatter, "proposal {proposal:?} was approved already")
            }
            Self::StaleProposal { proposal, changed } => write!(
                formatter,
                "proposal {proposal:?} is stale: {} facts it read have changed",
                changed.len()
            ),
            Self::UnknownReview(review) => {
                write!(formatter, "the session has no review {review:?}")
            }
            Self::ReviewMismatch { review, proposal } => write!(
                formatter,
                "review {review:?} is not a review of proposal {proposal:?}"
            ),
            Self::ReviewRevoked(review) => {
                write!(formatter, "review {review:?} was revoked or replaced")
            }
            Self::AuditionStale(review) => write!(
                formatter,
                "the audition of review {review:?} no longer matches what would be published"
            ),
            Self::AuditionNotCurrent {
                proposal,
                base,
                current,
            } => write!(
                formatter,
                "proposal {proposal:?} was built on revision {}, but the current revision is {}",
                base.get(),
                current.get()
            ),
        }
    }
}

impl std::error::Error for CommandError {}

/// One open session of a project and the only path that changes it.
///
/// The service owns the current snapshot and publishes each change as a new
/// immutable snapshot. A snapshot obtained earlier keeps its values. Undo and
/// Redo belong to the session: a service opened on any snapshot, including
/// the latest snapshot of an earlier session, starts with empty stacks.
/// Receipts, proposals, reviews and grants also live only as long as the
/// session. Durable receipts belong to persistent storage.
///
/// The service is the one authority for identities. Its proposals reserve
/// identities from the same record as its edits, so a proposal, another
/// proposal and a manual edit never receive the same identity. A second
/// service opened on a clone of the snapshot would issue from an independent
/// copy of that record, so the proposals of a session belong to its service.
#[derive(Debug)]
pub struct CommandService {
    session: SessionId,
    /// The current snapshot. It also carries the current revision and the
    /// record of every identity issued so far.
    snapshot: Project,
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    undo_history_truncated: bool,
    /// The receipts of accepted operations, by caller: the trusted caller,
    /// or the grant of a delegate. Each caller has its own operation
    /// identities, so no caller learns what another has asked.
    receipts: HashMap<(Option<GrantId>, OperationId), Accepted>,
    transactions: IdentitySequence,
    /// The identities of proposals, reviews and grants issued in the session.
    issued: IdentitySequence,
    proposals: HashMap<ProposalId, Pending>,
    reviews: HashMap<ReviewId, Review>,
    /// The latest review of each proposal, the only one an approval accepts.
    latest: HashMap<ProposalId, ReviewId>,
    /// The auditions that a sound change outside the project would spoil.
    auditions: Vec<ReviewId>,
    grants: HashMap<GrantId, Grant>,
    /// Every work version of the session with the grant it was opened
    /// under, and `None` in place of a discarded one.
    works: HashMap<WorkVersionId, (GrantId, Option<WorkVersion>)>,
    /// The version of every fact the session has written.
    versions: Versions,
}

/// One undoable transaction: the snapshots before and after it.
///
/// Both snapshots share every untouched branch with their neighbours in the
/// history, so a step costs about the size of the branches it changed.
#[derive(Debug)]
struct Step {
    transaction: TransactionId,
    before: Project,
    after: Project,
    region: Vec<RegionSpan>,
    placement: Vec<PlacementChange>,
    /// The facts the transaction wrote. Undo and Redo write them again.
    writes: Vec<Dependency>,
    points: Vec<HistoryPoint>,
}

/// An accepted request and its receipt.
#[derive(Debug)]
struct Accepted {
    expected: Revision,
    intent: AcceptedIntent,
    receipt: Receipt,
}

#[derive(Debug)]
enum AcceptedIntent {
    Action(Action),
    Restore(Box<Project>),
}

/// The effect of an operation that passed every check, ready to commit.
enum Plan {
    /// Records the receipt and changes no music.
    Keep(Outcome),
    /// Publishes a new snapshot at a new revision.
    Publish(Box<Publication>),
}

/// A new snapshot to publish at a new revision, with its effect on the
/// history. Boxed, because a snapshot is much larger than a kept outcome.
struct Publication {
    snapshot: Project,
    transactions: IdentitySequence,
    history: History,
    outcome: Outcome,
    /// The facts the publication writes.
    writes: Vec<Dependency>,
}

/// How a published change moves the history.
enum History {
    /// Pushes a step from the current to the published snapshot and clears
    /// Redo.
    Edit {
        transaction: TransactionId,
        region: Vec<RegionSpan>,
        placement: Vec<PlacementChange>,
    },
    /// Moves the top step from Undo to Redo.
    Undo,
    /// Moves the top step from Redo to Undo.
    Redo,
}

/// What an operation does to the proposals of the session, in the same
/// commit as its plan.
enum Settle {
    Nothing,
    /// Keeps a new proposal and the identities issued for it.
    Store {
        pending: Box<Pending>,
        issued: IdentitySequence,
    },
    /// Marks an approved proposal as consumed.
    Consume {
        proposal: ProposalId,
        transaction: Option<TransactionId>,
    },
    /// Marks a proposal as discarded.
    Discard(ProposalId),
}

/// A batch applied to a snapshot and checked, not yet published.
struct Checked {
    /// The validated candidate, or `None` when the music would not change.
    candidate: Option<Project>,
    /// The diagnostics of the candidate that involve a touched note.
    diagnostics: Vec<Diagnostic>,
    /// The rest of the finished draft. Its score has moved to `candidate`.
    finished: Finished,
}

impl CommandService {
    /// The number of reversible transactions kept across Undo and Redo.
    pub const HISTORY_LIMIT: usize = 64;

    /// Whether this open session has discarded earlier Undo steps.
    pub fn undo_history_truncated(&self) -> bool {
        self.undo_history_truncated
    }

    /// The navigation points recorded with a retained transaction.
    pub fn history_points(&self, transaction: TransactionId) -> &[HistoryPoint] {
        self.undo
            .iter()
            .chain(&self.redo)
            .find(|step| step.transaction == transaction)
            .map_or(&[], |step| step.points.as_slice())
    }

    /// Opens a session on a snapshot, with empty Undo and Redo stacks and no
    /// receipts, proposals, reviews or grants. The session continues from the
    /// snapshot's revision and identity record.
    ///
    /// The caller chooses a session identity that no other session of the
    /// project has used. Open a later session on the latest snapshot of the
    /// earlier one, for example the result of [`CommandService::close`], so
    /// that its revisions and identities continue from there.
    pub fn open(snapshot: Project, session: SessionId) -> Self {
        let opened = snapshot.revision();
        Self {
            session,
            snapshot,
            undo: VecDeque::new(),
            redo: Vec::new(),
            undo_history_truncated: false,
            receipts: HashMap::new(),
            transactions: IdentitySequence::after(0),
            issued: IdentitySequence::after(0),
            proposals: HashMap::new(),
            reviews: HashMap::new(),
            latest: HashMap::new(),
            auditions: Vec::new(),
            grants: HashMap::new(),
            works: HashMap::new(),
            versions: Versions::new(opened),
        }
    }

    /// Ends the session and returns its final snapshot, which carries the
    /// latest revision and every identity the session issued or reserved.
    /// Undo, Redo, the receipts and the proposals end with the session.
    pub fn close(self) -> Project {
        self.snapshot
    }

    /// Returns the identity of the open session.
    pub fn session(&self) -> SessionId {
        self.session
    }

    /// Returns the current revision.
    pub fn revision(&self) -> Revision {
        self.snapshot.revision()
    }

    /// Returns the current snapshot. Cloning it is cheap, and the clone keeps
    /// its values whatever the service does later.
    pub fn snapshot(&self) -> &Project {
        &self.snapshot
    }

    /// Returns the transactions that Undo would undo, oldest first. The last
    /// one is undone next.
    pub fn undo_stack(&self) -> impl ExactSizeIterator<Item = TransactionId> + '_ {
        self.undo.iter().map(|step| step.transaction)
    }

    /// Returns the transactions that Redo would redo, in the order they were
    /// undone. The last one is redone next.
    pub fn redo_stack(&self) -> impl ExactSizeIterator<Item = TransactionId> + '_ {
        self.redo.iter().map(|step| step.transaction)
    }

    /// Returns a proposal of the session, whatever its state.
    pub fn proposal(&self, proposal: ProposalId) -> Option<&Proposal> {
        self.proposals
            .get(&proposal)
            .map(|pending| &pending.proposal)
    }

    /// Checks and performs one request of the trusted caller: a batch of
    /// commands, Undo or Redo, or a proposal, its approval or its discard.
    ///
    /// A batch applies its commands in order to one candidate. The service
    /// publishes the candidate as one transaction and one undo step only when
    /// every command applied and the whole candidate is valid. A batch that
    /// leaves the project unchanged gets an [`Outcome::Unchanged`] receipt and
    /// keeps the revision and both stacks. A fresh commit clears Redo. A
    /// proposal builds the same candidate and publishes nothing. An approval
    /// publishes a reviewed proposal like a batch, at most once.
    ///
    /// An identical retry of an accepted operation returns the original
    /// receipt, even after Undo or later edits, and changes nothing.
    ///
    /// # Errors
    ///
    /// Returns a [`CommandError`] when the project or session differ, the
    /// operation identity was used for another request, the revision is
    /// stale, the history is empty or its head is not the named transaction,
    /// a command fails, the promised playability fails, a proposal, review or
    /// grant does not allow the approval, or a sequence is exhausted. A
    /// refusal changes no music, revision, stack, receipt, proposal, review or
    /// grant.
    pub fn submit(&mut self, request: Request) -> Result<Receipt, CommandError> {
        self.serve(None, request)
    }

    /// Checks a candidate snapshot in the trusted host before publishing it.
    ///
    /// The check runs only when this request would publish a new snapshot,
    /// after the usual scope, retry and candidate checks. Returning an error
    /// leaves music, revision, receipt and history untouched. Entity identities
    /// already issued are still retired, just as on a rejected batch.
    pub fn submit_checked<E>(
        &mut self,
        request: Request,
        check: impl FnOnce(&Project) -> Result<(), E>,
    ) -> Result<Result<Receipt, E>, CommandError> {
        self.serve_checked(None, request, check)
    }

    /// Publishes an earlier validated snapshot as one ordinary undoable edit.
    ///
    /// The trusted host must resolve a specific stored version and establish
    /// that it belongs to the same lineage before calling. A delegate cannot
    /// call this method. Complete content equality preserves both stacks.
    /// The publication preserves the largest retired identity watermark.
    pub fn restore_trusted(
        &mut self,
        candidate: Project,
        session: SessionId,
        expected: Revision,
        operation: OperationId,
    ) -> Result<Receipt, CommandError> {
        let project = candidate.id();
        if project != self.snapshot.id() {
            return Err(CommandError::WrongProject(project));
        }
        if session != self.session {
            return Err(CommandError::WrongSession(session));
        }
        if let Some(accepted) = self.receipts.get(&(None, operation)) {
            return match &accepted.intent {
                AcceptedIntent::Restore(held)
                    if accepted.expected == expected
                        && held.as_ref() == &candidate
                        && held.revision() == candidate.revision()
                        && held.identity_watermark() == candidate.identity_watermark() =>
                {
                    Ok(accepted.receipt.clone())
                }
                _ => Err(CommandError::OperationConflict(operation)),
            };
        }
        if expected != self.revision() {
            return Err(CommandError::StaleRevision {
                expected,
                current: self.revision(),
            });
        }
        let plan = if candidate == self.snapshot {
            Plan::Keep(Outcome::Unchanged)
        } else {
            self.plan_publication(
                candidate
                    .clone()
                    .with_identity_sequence(self.snapshot.identity_sequence()),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                vec![Dependency::Document],
            )?
        };
        Ok(self.commit(
            operation,
            None,
            expected,
            AcceptedIntent::Restore(Box::new(candidate)),
            plan,
            Settle::Nothing,
        ))
    }

    /// Records that the musician reviewed a proposal, and returns the review
    /// an approval names.
    ///
    /// Only the trusted caller reviews. A score-only review stays valid while
    /// the proposal is fresh. An audition also binds the current revision and
    /// the current sound outside the project: any later transaction or
    /// [`CommandService::record_sound_change`] makes it stale. A new review of
    /// a proposal replaces its earlier reviews.
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::UnknownProposal`], [`CommandError::ProposalDiscarded`]
    /// or [`CommandError::ProposalConsumed`] for a proposal that cannot be
    /// approved, [`CommandError::GrantRevoked`] when its grant was revoked,
    /// [`CommandError::StaleProposal`] when a fact it read has changed,
    /// [`CommandError::AuditionNotCurrent`] for an audition of a proposal
    /// whose base is no longer the current revision, [`CommandError::OutOfScope`]
    /// when the grant no longer covers the proposal to audition, and
    /// [`CommandError::SessionIdentitiesExhausted`].
    pub fn review(
        &mut self,
        proposal: ProposalId,
        evidence: Evidence,
    ) -> Result<ReviewId, CommandError> {
        match evidence {
            Evidence::ScoreOnly => {
                self.reviewable(proposal)?;
            }
            Evidence::Audition => {
                self.audition(proposal)?;
            }
        }
        let mut issued = self.issued;
        let review = issued
            .issue()
            .ok_or(CommandError::SessionIdentitiesExhausted)?;
        let heard = match evidence {
            Evidence::ScoreOnly => Heard::ScoreOnly,
            Evidence::Audition => Heard::Audition {
                revision: self.revision(),
                current: true,
            },
        };
        if let Some(earlier) = self.latest.insert(proposal, review)
            && let Some(replaced) = self.reviews.get_mut(&earlier)
        {
            replaced.revoked = true;
        }
        if evidence == Evidence::Audition {
            self.auditions.push(review);
        }
        self.reviews.insert(
            review,
            Review {
                proposal,
                heard,
                revoked: false,
            },
        );
        self.issued = issued;
        Ok(review)
    }

    /// Returns the music to render for an audition of a proposal: exactly what
    /// an approval would publish now.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`CommandService::review`] for an audition, apart
    /// from the last one.
    pub fn audition(&self, proposal: ProposalId) -> Result<&Project, CommandError> {
        let shown = &self.reviewable(proposal)?.proposal;
        match shown.candidate() {
            // Work published since the base would join the candidate.
            Some(candidate) if shown.base() == self.revision() => {
                self.check_proposal_grant(shown)?;
                Ok(candidate)
            }
            _ => Err(CommandError::AuditionNotCurrent {
                proposal,
                base: shown.base(),
                current: self.revision(),
            }),
        }
    }

    /// Revokes a review, so that no approval can name it.
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::UnknownReview`] for a review the session does
    /// not hold.
    pub fn revoke_review(&mut self, review: ReviewId) -> Result<(), CommandError> {
        let held = self
            .reviews
            .get_mut(&review)
            .ok_or(CommandError::UnknownReview(review))?;
        held.revoked = true;
        Ok(())
    }

    /// Records that the sound outside the project changed, for example the
    /// mix or a plugin setting, so that every audition reviewed before is
    /// stale. Score-only reviews keep their meaning.
    pub fn record_sound_change(&mut self) {
        for review in self.auditions.drain(..) {
            if let Some(Review {
                heard: Heard::Audition { current, .. },
                ..
            }) = self.reviews.get_mut(&review)
            {
                *current = false;
            }
        }
    }

    /// Returns the facts a proposal read that have changed since its base,
    /// in the order it read them, without recording anything. An empty list
    /// means its facts are fresh, whatever the proposal's state: an approval
    /// also needs an open proposal, a live review and a live grant, and an
    /// approved proposal lists the facts its own approval wrote.
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::UnknownProposal`] for a proposal the session
    /// does not hold.
    pub fn changed(&self, proposal: ProposalId) -> Result<Vec<Dependency>, CommandError> {
        let pending = self
            .proposals
            .get(&proposal)
            .ok_or(CommandError::UnknownProposal(proposal))?;
        Ok(pending.changed(&self.versions, self.revision()))
    }

    /// Issues a grant that lets a [`Delegate`] propose changes within the
    /// targets.
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::SessionIdentitiesExhausted`].
    pub fn grant(&mut self, targets: Vec<Target>) -> Result<GrantId, CommandError> {
        let mut issued = self.issued;
        let grant = issued
            .issue()
            .ok_or(CommandError::SessionIdentitiesExhausted)?;
        self.grants.insert(grant, Grant::of_proposals(&targets));
        self.issued = issued;
        Ok(grant)
    }

    /// Revokes a grant. Its delegate can do nothing more, and its proposals
    /// can no longer be reviewed or approved.
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::UnknownGrant`] for a grant the session does not
    /// hold.
    pub fn revoke_grant(&mut self, grant: GrantId) -> Result<(), CommandError> {
        let held = self
            .grants
            .get_mut(&grant)
            .ok_or(CommandError::UnknownGrant(grant))?;
        held.revoked = true;
        Ok(())
    }

    /// Returns the view of the service that an adapter acting under a grant
    /// receives. The grant is checked on every request, not here.
    pub fn delegate(&mut self, grant: GrantId) -> Delegate<'_> {
        Delegate {
            service: self,
            grant,
        }
    }

    /// Serves a request of the trusted caller, or of a delegate under a
    /// grant.
    pub(crate) fn serve(
        &mut self,
        delegate: Option<GrantId>,
        request: Request,
    ) -> Result<Receipt, CommandError> {
        self.serve_checked(delegate, request, |_| Ok::<_, std::convert::Infallible>(()))
            .map(|checked| checked.unwrap_or_else(|impossible| match impossible {}))
    }

    fn serve_checked<E>(
        &mut self,
        delegate: Option<GrantId>,
        request: Request,
        check: impl FnOnce(&Project) -> Result<(), E>,
    ) -> Result<Result<Receipt, E>, CommandError> {
        if request.project != self.snapshot.id() {
            return Err(CommandError::WrongProject(request.project));
        }
        if request.session != self.session {
            return Err(CommandError::WrongSession(request.session));
        }
        // The grant of a delegate is its scope: it is checked before a
        // receipt can answer, so a revoked grant stops a retry too.
        if let Some(grant) = delegate {
            self.delegated(grant)?;
            if !matches!(
                request.action,
                Action::Propose { .. } | Action::Discard { .. }
            ) {
                return Err(CommandError::Denied);
            }
        }
        if let Some(accepted) = self.receipts.get(&(delegate, request.operation)) {
            return if accepted.expected == request.expected
                && matches!(&accepted.intent, AcceptedIntent::Action(action) if *action == request.action)
            {
                Ok(Ok(accepted.receipt.clone()))
            } else {
                Err(CommandError::OperationConflict(request.operation))
            };
        }
        if request.expected != self.revision() {
            return Err(CommandError::StaleRevision {
                expected: request.expected,
                current: self.revision(),
            });
        }
        let (plan, settle) = match &request.action {
            Action::Edit {
                commands,
                playability,
            } => {
                let (checked, issued) = build(&self.snapshot, commands, *playability);
                // A batch retires the identities it issued even when it fails
                // or changes nothing, because its error may name one of them.
                // The current snapshot records them for any later session.
                self.retire(issued);
                (self.plan_edit(checked?)?, Settle::Nothing)
            }
            Action::Undo => (self.plan_undo(None)?, Settle::Nothing),
            Action::UndoTransaction(transaction) => {
                (self.plan_undo(Some(*transaction))?, Settle::Nothing)
            }
            Action::Redo => (self.plan_redo()?, Settle::Nothing),
            Action::Propose {
                commands,
                playability,
            } => {
                if commands.iter().any(|command| {
                    matches!(
                        command,
                        Command::PlaceEvent { .. }
                            | Command::AddTie {
                                from: NoteRef::Placed { .. },
                                ..
                            }
                            | Command::AddTie {
                                to: NoteRef::Placed { .. },
                                ..
                            }
                            | Command::SetLetRing { .. }
                            | Command::SetPalmMute { .. }
                            | Command::SetArticulation { .. }
                            | Command::SetVibrato { .. }
                            | Command::SetBend { .. }
                            | Command::SetTremoloBarVibrato { .. }
                            | Command::SetTransition { .. }
                            | Command::SetSongMetadata { .. }
                            | Command::SetSection { .. }
                            | Command::SetRepeatSection { .. }
                            | Command::InsertMeasure {
                                form: crate::MeasureFormPlacement::InFormWithOpeningContext,
                                ..
                            }
                    )
                }) {
                    return Err(CommandError::Denied);
                }
                // Even a move that changes nothing can reveal a named part's
                // existence. Check the delegate's scope before resolving IDs.
                if let Some(grant) = delegate
                    && commands
                        .iter()
                        .any(|command| matches!(command, Command::MovePart { .. }))
                {
                    self.within(
                        grant,
                        &self.snapshot,
                        &self.snapshot,
                        &[Dependency::ScoreStructure],
                        &[],
                    )?;
                }
                let (checked, issued) = build(&self.snapshot, commands, *playability);
                // A proposal reserves its identities in the same record: they
                // stay retired whatever happens to the proposal.
                self.retire(issued);
                let commands = commands.clone();
                let (pending, issued) =
                    self.pending(delegate, None, commands, *playability, checked?)?;
                let proposal = pending.proposal.id();
                (
                    Plan::Keep(Outcome::Proposed { proposal }),
                    Settle::Store {
                        pending: Box::new(pending),
                        issued,
                    },
                )
            }
            Action::Approve { proposal, review } => self.plan_approval(*proposal, *review)?,
            Action::Discard { proposal } => self.plan_discard(delegate, *proposal)?,
        };
        if let Plan::Publish(publication) = &plan
            && let Err(error) = check(&publication.snapshot)
        {
            return Ok(Err(error));
        }
        Ok(Ok(self.commit(
            request.operation,
            delegate,
            request.expected,
            AcceptedIntent::Action(request.action),
            plan,
            settle,
        )))
    }

    /// Keeps a new proposal and the session identities issued for it.
    fn keep(&mut self, pending: Pending, issued: IdentitySequence) -> ProposalId {
        let id = pending.proposal.id();
        self.issued = issued;
        self.proposals.insert(id, pending);
        id
    }

    /// Records in the current snapshot every identity a batch issued.
    fn retire(&mut self, issued: IdentitySequence) {
        self.snapshot = self.snapshot.clone().with_identity_sequence(issued);
    }

    /// Checks that a delegate may act under a grant: a live one of proposals.
    /// The holder of a grant of work versions sees less than a delegate does.
    pub(crate) fn delegated(&self, grant: GrantId) -> Result<(), CommandError> {
        match self.live_grant(grant)?.work {
            None => Ok(()),
            Some(_) => Err(CommandError::Denied),
        }
    }

    /// Returns a grant that has not been revoked.
    fn live_grant(&self, grant: GrantId) -> Result<&Grant, CommandError> {
        let held = self
            .grants
            .get(&grant)
            .ok_or(CommandError::UnknownGrant(grant))?;
        if held.revoked {
            return Err(CommandError::GrantRevoked(grant));
        }
        Ok(held)
    }

    /// Checks that a live grant covers every fact that a change from `before`
    /// to `after` writes, and every occurrence its written measures sound in.
    fn within(
        &self,
        grant: GrantId,
        before: &Project,
        after: &Project,
        writes: &[Dependency],
        sounding: &[Occurrence],
    ) -> Result<(), CommandError> {
        match self
            .live_grant(grant)?
            .uncovered(before, after, sounding, writes)
        {
            Some(dependency) => Err(CommandError::OutOfScope { grant, dependency }),
            None => Ok(()),
        }
    }

    /// Checks the grant against the writes of an open proposal and the
    /// original targets of its selected work changes, if any.
    fn check_proposal_grant(&self, proposal: &Proposal) -> Result<(), CommandError> {
        let Some(grant) = proposal.grant() else {
            return Ok(());
        };
        let selection = proposal.selection();
        // A selection may add a staff that its candidate knows and the
        // current project does not.
        let after = selection
            .and(proposal.candidate())
            .unwrap_or(&self.snapshot);
        self.within(
            grant,
            &self.snapshot,
            after,
            proposal.writes(),
            proposal.occurrences(),
        )?;
        if let Some(selection) = selection {
            self.check_selected_targets(grant, selection)?;
        }
        Ok(())
    }

    /// Returns a proposal that can still be reviewed or approved.
    fn open_proposal(&self, proposal: ProposalId) -> Result<&Pending, CommandError> {
        let pending = self
            .proposals
            .get(&proposal)
            .ok_or(CommandError::UnknownProposal(proposal))?;
        match pending.state {
            State::Open => Ok(pending),
            State::Discarded => Err(CommandError::ProposalDiscarded(proposal)),
            State::Consumed(transaction) => Err(CommandError::ProposalConsumed {
                proposal,
                transaction,
            }),
        }
    }

    /// Returns an open proposal under a live grant, if any, whose facts are
    /// fresh.
    fn reviewable(&self, proposal: ProposalId) -> Result<&Pending, CommandError> {
        let pending = self.open_proposal(proposal)?;
        if let Some(grant) = pending.proposal.grant() {
            self.live_grant(grant)?;
        }
        let changed = pending.changed(&self.versions, self.revision());
        if !changed.is_empty() {
            return Err(CommandError::StaleProposal { proposal, changed });
        }
        Ok(pending)
    }

    /// Plans to publish a checked batch.
    fn plan_edit(&self, checked: Checked) -> Result<Plan, CommandError> {
        let Some(candidate) = checked.candidate else {
            return Ok(Plan::Keep(Outcome::Unchanged));
        };
        let finished = checked.finished;
        self.plan_publication(
            candidate,
            finished.region,
            finished.placement,
            finished.results,
            checked.diagnostics,
            finished.writes,
        )
    }

    /// Plans to publish a candidate as one transaction and one undo step.
    fn plan_publication(
        &self,
        candidate: Project,
        region: Vec<RegionSpan>,
        placement: Vec<PlacementChange>,
        results: Vec<CommandResult>,
        diagnostics: Vec<Diagnostic>,
        writes: Vec<Dependency>,
    ) -> Result<Plan, CommandError> {
        let (revision, transactions, transaction) = self.next_transaction()?;
        Ok(Plan::Publish(Box::new(Publication {
            snapshot: candidate.with_revision(revision),
            transactions,
            writes,
            history: History::Edit {
                transaction,
                region: region.clone(),
                placement: placement.clone(),
            },
            outcome: Outcome::Edited {
                transaction,
                region,
                results,
                diagnostics,
                placement,
            },
        })))
    }

    /// Makes a proposal of the trusted caller, or of a delegate's grant,
    /// from a batch checked on the current snapshot. Also returns the session
    /// identities still free after it. The caller stores both.
    fn pending(
        &self,
        grant: Option<GrantId>,
        selection: Option<Selection>,
        commands: Vec<Command>,
        playability: Playability,
        checked: Checked,
    ) -> Result<(Pending, IdentitySequence), CommandError> {
        let mut finished = checked.finished;
        let candidate = checked
            .candidate
            .unwrap_or_else(|| self.snapshot.clone())
            .with_identity_sequence(self.snapshot.identity_sequence())
            .with_revision(self.revision());
        let effect = Effect::derive(
            &self.snapshot,
            &candidate,
            &mut finished,
            checked.diagnostics,
        );
        if let Some(grant) = grant {
            self.within(
                grant,
                &self.snapshot,
                &candidate,
                &effect.writes,
                &effect.occurrences,
            )?;
        }
        let mut issued = self.issued;
        let id = issued
            .issue()
            .ok_or(CommandError::SessionIdentitiesExhausted)?;
        let built = Built {
            id,
            commands,
            playability,
            grant,
            selection,
            candidate,
            results: finished.results,
            effect,
            touched: finished.touched,
            created: finished.created_notes,
            contributors: finished.contributors,
        };
        Ok((Pending::new(built, &self.versions), issued))
    }

    /// Plans to publish a reviewed proposal once.
    ///
    /// Everything the approval relies on is checked here, inside the same
    /// serialized step as the publication: the proposal is open, the review
    /// is its live review, the grant still covers its targets and writes,
    /// every fact it read keeps its version and an audition still matches.
    /// When other work was published since the base, only what was reviewed
    /// is applied to the current snapshot: the voices and measures, the tempo
    /// map and the clips of the tracks the proposal changed.
    fn plan_approval(
        &self,
        proposal: ProposalId,
        review: ReviewId,
    ) -> Result<(Plan, Settle), CommandError> {
        let pending = self.open_proposal(proposal)?;
        let held = self
            .reviews
            .get(&review)
            .ok_or(CommandError::UnknownReview(review))?;
        if held.proposal != proposal {
            return Err(CommandError::ReviewMismatch { review, proposal });
        }
        if held.revoked {
            return Err(CommandError::ReviewRevoked(review));
        }
        let reviewed = &pending.proposal;
        self.check_proposal_grant(reviewed)?;
        let changed = pending.changed(&self.versions, self.revision());
        if !changed.is_empty() {
            return Err(CommandError::StaleProposal { proposal, changed });
        }
        if let Heard::Audition { revision, current } = held.heard
            && (revision != self.revision() || !current)
        {
            return Err(CommandError::AuditionStale(review));
        }
        if reviewed.writes().is_empty() {
            let consume = Settle::Consume {
                proposal,
                transaction: None,
            };
            return Ok((Plan::Keep(Outcome::Unchanged), consume));
        }
        // An open proposal keeps its candidate. A transplant that finds a
        // voice or measure missing meets a change no fact names.
        let unnamed = CommandError::StaleProposal {
            proposal,
            changed: vec![Dependency::Document],
        };
        let reviewed_candidate = reviewed.candidate().ok_or(unnamed.clone())?;
        let candidate = if reviewed.base() == self.revision() {
            // Nothing was published since the base: the reviewed candidate
            // is exactly what the approval publishes.
            reviewed_candidate.clone()
        } else {
            self.rebased(reviewed, reviewed_candidate)
                .ok_or(unnamed)?
                .map_err(CommandError::Invalid)?
        }
        .with_identity_sequence(self.snapshot.identity_sequence())
        .sharing_diagnostics(&self.snapshot);
        let diagnostics = involving(candidate.diagnostics(), &pending.touched);
        if reviewed.playability() == Playability::Require && !diagnostics.is_empty() {
            return Err(unplayable(
                &candidate,
                diagnostics,
                &pending.created,
                &pending.touched,
                &pending.contributors,
            ));
        }
        let plan = self.plan_publication(
            candidate,
            reviewed.region().to_vec(),
            reviewed.placement().to_vec(),
            reviewed.results().to_vec(),
            diagnostics,
            reviewed.writes().to_vec(),
        )?;
        let transaction = match &plan {
            Plan::Publish(publication) => match publication.outcome {
                Outcome::Edited { transaction, .. } => Some(transaction),
                _ => None,
            },
            Plan::Keep(_) => None,
        };
        Ok((
            plan,
            Settle::Consume {
                proposal,
                transaction,
            },
        ))
    }

    /// Applies only what a proposal changed to the current snapshot: its
    /// voices and measures (events, grace events and fretted transitions), its
    /// staff markings, its ties, its tempo map and the clips of its tracks. Every other branch
    /// stays as the current snapshot has it. Returns `None` when a changed
    /// voice, measure, staff or track no longer exists, or when the proposal
    /// writes a structural fact (`Form`, `Grid`, `Instrument`,
    /// `ScoreStructure`, `Document`).
    fn rebased(
        &self,
        reviewed: &Proposal,
        candidate: &Project,
    ) -> Option<Result<Project, StructureError>> {
        let mut cells = Vec::new();
        let mut written_markings: Vec<StaffId> = Vec::new();
        let mut written_ties: Vec<(VoiceSlot, MeasureId, MeasureId)> = Vec::new();
        let mut timeline = self.snapshot.timeline().clone();
        let mut media = self.snapshot.media().clone();
        for fact in reviewed.writes() {
            match *fact {
                Dependency::Cell { voice, measure } => cells.push((voice, measure)),
                Dependency::StaffMarkings(staff) => written_markings.push(staff),
                Dependency::Tie {
                    voice,
                    from_measure,
                    to_measure,
                } => written_ties.push((voice, from_measure, to_measure)),
                Dependency::Tempo => {
                    timeline = timeline.with_tempo(candidate.timeline().tempo().clone());
                }
                Dependency::Track(track) => {
                    let clips = candidate.media().track(track)?.clips().to_vec();
                    media.track(track)?;
                    media = media.with_track(track, clips);
                }
                // Structural writes require an unchanged base revision until
                // an explicit safe merge exists; never drop a structural delta.
                Dependency::Form
                | Dependency::Grid
                | Dependency::Instrument(_)
                | Dependency::PartStructure(_)
                | Dependency::ScoreStructure
                | Dependency::SongMetadata
                | Dependency::SectionLabels
                | Dependency::Document => return None,
            }
        }
        let score = if cells.is_empty() && written_markings.is_empty() && written_ties.is_empty() {
            self.snapshot.score().cloned()
        } else {
            match transplant_score(
                &self.snapshot,
                candidate,
                &cells,
                &written_markings,
                &written_ties,
            )? {
                Ok(score) => Some(score),
                Err(error) => return Some(Err(error)),
            }
        };
        Some(
            Project::with_media(self.snapshot.id(), timeline, score, media)
                .map(|project| project.with_song_metadata(self.snapshot.song_metadata().clone())),
        )
    }

    /// Plans to withdraw an open proposal. A delegate may withdraw only a
    /// proposal made under its own grant.
    fn plan_discard(
        &self,
        delegate: Option<GrantId>,
        proposal: ProposalId,
    ) -> Result<(Plan, Settle), CommandError> {
        let known = self
            .proposals
            .get(&proposal)
            .ok_or(CommandError::UnknownProposal(proposal))?;
        // A proposal of another caller is unknown to a delegate, so the
        // refusal reveals nothing about it.
        if delegate.is_some() && known.proposal.grant() != delegate {
            return Err(CommandError::UnknownProposal(proposal));
        }
        self.open_proposal(proposal)?;
        Ok((
            Plan::Keep(Outcome::Discarded { proposal }),
            Settle::Discard(proposal),
        ))
    }

    /// Plans to restore the music from before the top Undo step. A targeted
    /// Undo names that step's transaction.
    fn plan_undo(&self, target: Option<TransactionId>) -> Result<Plan, CommandError> {
        let top = self.undo.back();
        if let Some(requested) = target {
            let head = top.map(|step| step.transaction);
            if head != Some(requested) {
                return Err(CommandError::NotHistoryHead { requested, head });
            }
        }
        let step = top.ok_or(CommandError::NothingToUndo)?;
        let (revision, transactions, transaction) = self.next_transaction()?;
        Ok(Plan::Publish(Box::new(Publication {
            snapshot: self.restored(&step.before, revision),
            transactions,
            history: History::Undo,
            outcome: Outcome::Undone {
                transaction,
                region: step.region.clone(),
                undone: step.transaction,
                placement: step.placement.clone(),
            },
            writes: step.writes.clone(),
        })))
    }

    /// Plans to restore the music from after the top Redo step.
    fn plan_redo(&self) -> Result<Plan, CommandError> {
        let step = self.redo.last().ok_or(CommandError::NothingToRedo)?;
        let (revision, transactions, transaction) = self.next_transaction()?;
        Ok(Plan::Publish(Box::new(Publication {
            snapshot: self.restored(&step.after, revision),
            transactions,
            history: History::Redo,
            outcome: Outcome::Redone {
                transaction,
                region: step.region.clone(),
                redone: step.transaction,
                placement: step.placement.clone(),
            },
            writes: step.writes.clone(),
        })))
    }

    /// Returns the music of a stored snapshot, published at `revision` with
    /// every identity issued so far still retired, so Undo never frees an
    /// identity for reuse.
    fn restored(&self, stored: &Project, revision: Revision) -> Project {
        stored
            .clone()
            .with_identity_sequence(self.snapshot.identity_sequence())
            .with_revision(revision)
    }

    /// Returns the next revision and transaction identity without using them.
    fn next_transaction(
        &self,
    ) -> Result<(Revision, IdentitySequence, TransactionId), CommandError> {
        let revision = self
            .revision()
            .next()
            .ok_or(CommandError::RevisionsExhausted)?;
        let mut transactions = self.transactions;
        let transaction = transactions
            .issue()
            .ok_or(CommandError::TransactionsExhausted)?;
        Ok((revision, transactions, transaction))
    }

    /// Applies a checked plan and records its receipt. Nothing here can fail,
    /// so the snapshot, revision, history, versions, proposals and receipt
    /// change together.
    fn commit(
        &mut self,
        operation: OperationId,
        delegate: Option<GrantId>,
        expected: Revision,
        intent: AcceptedIntent,
        plan: Plan,
        settle: Settle,
    ) -> Receipt {
        let outcome = match plan {
            Plan::Keep(outcome) => outcome,
            Plan::Publish(publication) => {
                let Publication {
                    snapshot,
                    transactions,
                    history,
                    outcome,
                    writes,
                } = *publication;
                let before = std::mem::replace(&mut self.snapshot, snapshot);
                match history {
                    History::Edit {
                        transaction,
                        region,
                        placement,
                    } => {
                        let points = history::points(&before, &self.snapshot, &writes);
                        self.undo.push_back(Step {
                            transaction,
                            before,
                            after: self.snapshot.clone(),
                            region,
                            placement,
                            writes: writes.clone(),
                            points,
                        });
                        self.redo.clear();
                        if self.undo.len() > Self::HISTORY_LIMIT {
                            self.undo.pop_front();
                            self.undo_history_truncated = true;
                        }
                    }
                    History::Undo => {
                        if let Some(step) = self.undo.pop_back() {
                            self.redo.push(step);
                        }
                    }
                    History::Redo => {
                        if let Some(step) = self.redo.pop() {
                            self.undo.push_back(step);
                        }
                    }
                }
                self.versions.record(&writes, self.snapshot.revision());
                self.transactions = transactions;
                outcome
            }
        };
        match settle {
            Settle::Nothing => {}
            Settle::Store { pending, issued } => {
                self.keep(*pending, issued);
            }
            Settle::Consume {
                proposal,
                transaction,
            } => {
                if let Some(pending) = self.proposals.get_mut(&proposal) {
                    pending.state = State::Consumed(transaction);
                    pending.release();
                }
            }
            Settle::Discard(proposal) => {
                if let Some(pending) = self.proposals.get_mut(&proposal) {
                    pending.state = State::Discarded;
                    pending.release();
                }
            }
        }
        let receipt = Receipt {
            operation,
            revision: self.revision(),
            outcome,
        };
        self.receipts.insert(
            (delegate, operation),
            Accepted {
                expected,
                intent,
                receipt: receipt.clone(),
            },
        );
        receipt
    }
}

/// Applies a batch to a snapshot and checks the candidate without changing
/// anything. Also returns the identities still free after the batch, whatever
/// its outcome.
fn build(
    base: &Project,
    commands: &[Command],
    playability: Playability,
) -> (Result<Checked, CommandError>, IdentitySequence) {
    let mut draft = Draft::new(base);
    for (index, command) in commands.iter().enumerate() {
        if let Err(reason) = draft.apply(command) {
            let rejected = CommandError::Rejected {
                command: index,
                reason,
            };
            return (Err(rejected), draft.identities());
        }
    }
    let finished = draft.finish();
    let issued = finished.identities;
    (check(base, finished, playability), issued)
}

/// Validates the result of a batch whose commands all applied to `base` and
/// holds it to its playability promise.
fn check(
    base: &Project,
    mut finished: Finished,
    playability: Playability,
) -> Result<Checked, CommandError> {
    let song_metadata = finished.song_metadata.take();
    if finished.score.is_none() && finished.timeline.is_none() && finished.media.is_none() {
        // Nothing musical changed. The previously validated branches and
        // their diagnostics can be shared as they are.
        let candidate = song_metadata.map(|metadata| {
            base.clone()
                .with_song_metadata(metadata)
                .with_identity_sequence(finished.identities)
        });
        return Ok(Checked {
            candidate,
            diagnostics: Vec::new(),
            finished,
        });
    }
    let score = match finished.score.take() {
        Some(score) => score,
        None => base.score().cloned(),
    };
    let timeline = finished
        .timeline
        .take()
        .unwrap_or_else(|| base.timeline().clone());
    let media = finished
        .media
        .take()
        .unwrap_or_else(|| base.media().clone());
    let candidate = Project::with_media(base.id(), timeline, score, media)
        .map_err(CommandError::Invalid)?
        .with_song_metadata(song_metadata.unwrap_or_else(|| base.song_metadata().clone()))
        .with_identity_sequence(finished.identities)
        .sharing_diagnostics(base);
    let diagnostics = involving(candidate.diagnostics(), &finished.touched);
    if playability == Playability::Require && !diagnostics.is_empty() {
        return Err(unplayable(
            &candidate,
            diagnostics,
            &finished.created_notes,
            &finished.touched,
            &finished.contributors,
        ));
    }
    Ok(Checked {
        candidate: Some(candidate),
        diagnostics,
        finished,
    })
}

/// Returns the diagnostics that name at least one of the notes.
fn involving(diagnostics: &[Diagnostic], notes: &HashSet<NoteId>) -> Vec<Diagnostic> {
    diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.notes().any(|note| notes.contains(&note)))
        .copied()
        .collect()
}

/// Refuses a batch that promised a playable result and locates every note
/// that the findings name.
///
/// The identities of notes and events that the batch created were provisional
/// and appear in no snapshot, so each note also gets its place in the
/// rejected candidate and the commands that made it what it is. One pass over
/// the candidate finds them all.
fn unplayable(
    candidate: &Project,
    diagnostics: Vec<Diagnostic>,
    created: &HashSet<NoteId>,
    touched: &HashSet<NoteId>,
    contributors: &HashMap<NoteId, Vec<usize>>,
) -> CommandError {
    let mut named = HashSet::new();
    let order: Vec<NoteId> = diagnostics
        .iter()
        .flat_map(Diagnostic::notes)
        .filter(|note| named.insert(*note))
        .collect();
    let mut sources: HashMap<NoteId, NoteSource> = candidate
        .describe_notes()
        .filter(|description| named.contains(&description.note))
        .map(|description| (description.note, description.source()))
        .collect();
    let mut grace_sources: HashMap<NoteId, GraceNoteSource> = candidate
        .describe_grace_notes()
        .filter(|description| named.contains(&description.note))
        .map(|description| (description.note, description.source()))
        .collect();
    let mut notes = Vec::new();
    let mut grace_notes = Vec::new();
    for note in order {
        let is_created = created.contains(&note);
        // A note the batch left as it was has no contributing
        // command, even if a command named it on the way.
        let commands = if is_created || touched.contains(&note) {
            contributors.get(&note).cloned().unwrap_or_default()
        } else {
            Vec::new()
        };
        if let Some(source) = sources.remove(&note) {
            notes.push(UnplayableNote {
                source,
                created: is_created,
                commands,
            });
        } else if let Some(source) = grace_sources.remove(&note) {
            grace_notes.push(UnplayableGraceNote {
                source,
                created: is_created,
                commands,
            });
        }
    }
    CommandError::Unplayable {
        diagnostics,
        notes,
        grace_notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::score::visits;
    use crate::{
        Alteration, Capo, Event, EventId, Fingering, Fret, InstrumentAssignment, KeySignature,
        LocalOffset, Measure, MeasureId, MeasurePosition, Note, NoteValue, OrdinaryLength, Part,
        PartId, Rational, Score, SpelledPitch, Staff, StaffId, Step, StringNumber, Timeline, Voice,
        VoiceNumber, VoiceSlot, WrittenValue,
    };

    const SESSION: u128 = 0x6401;

    fn fingering(string: u8, fret: u8) -> Fingering {
        Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret))
    }

    /// A one-voice guitar part with `bars` measures of four quarter notes,
    /// each E4 on the open first string. Note and event `n` use identity
    /// `first + n`.
    fn project_with_bars(bars: u64, first: u128) -> Project {
        let length = OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap();
        let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
        let e4 = SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap();
        let mut measures = Vec::new();
        let mut events = Vec::new();
        for bar in 0..bars {
            let measure = MeasureId::new(u128::from(bar) + 1).unwrap();
            measures.push(Measure::new(measure, length));
            for beat in 0..4 {
                let id = first + u128::from(bar * 4 + beat);
                let onset = Rational::new(i64::try_from(beat).unwrap(), 1).unwrap();
                let position = MeasurePosition::new(measure, LocalOffset::new(onset).unwrap());
                let note = Note::fretted(crate::NoteId::new(id).unwrap(), e4, fingering(1, 0));
                events
                    .push(Event::new(EventId::new(id).unwrap(), position, quarter, note).unwrap());
            }
        }
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
        let staff = Staff::new(StaffId::new(1).unwrap(), [voice]).unwrap();
        let guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
        let part = Part::new(PartId::new(1).unwrap(), guitar, [staff]).unwrap();
        Project::new(
            ProjectId::new(1).unwrap(),
            Timeline::new(measures).unwrap(),
            Some(Score::new([part]).unwrap()),
        )
        .unwrap()
    }

    fn request(service: &CommandService, operation: u128, action: Action) -> Request {
        Request {
            project: service.snapshot().id(),
            session: service.session(),
            expected: service.revision(),
            operation: OperationId::new(operation).unwrap(),
            action,
        }
    }

    fn edit(commands: impl IntoIterator<Item = Command>) -> Action {
        Action::Edit {
            commands: commands.into_iter().collect(),
            playability: Playability::Report,
        }
    }

    /// Moves the note with identity `note` to fret 1 of the first string.
    fn fret_one(note: u128) -> Command {
        Command::ChangeFret {
            note: crate::NoteId::new(note).unwrap(),
            fingering: fingering(1, 1),
            key: KeySignature::new(0).unwrap(),
        }
    }

    fn insert_in_bar_one_at(beat: i64) -> Command {
        let onset = LocalOffset::new(Rational::new(beat, 1).unwrap()).unwrap();
        Command::InsertRest {
            voice: VoiceSlot::new(StaffId::new(1).unwrap(), VoiceNumber::new(1).unwrap()),
            position: MeasurePosition::new(MeasureId::new(1).unwrap(), onset),
            value: WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
        }
    }

    fn open(project: Project) -> CommandService {
        CommandService::open(project, SessionId::new(SESSION).unwrap())
    }

    fn propose(commands: impl IntoIterator<Item = Command>) -> Action {
        Action::Propose {
            commands: commands.into_iter().collect(),
            playability: Playability::Report,
        }
    }

    fn proposed(receipt: Receipt) -> ProposalId {
        match receipt.outcome {
            Outcome::Proposed { proposal } => proposal,
            other => panic!("expected a proposal, got {other:?}"),
        }
    }

    /// The project with its only part tuned a tone lower on the sixth
    /// string, as a future retune command could leave it.
    fn retuned(project: &Project) -> Project {
        let pitch = |step, octave| SpelledPitch::new(step, Alteration::Natural, octave).unwrap();
        let drop_d = crate::Tuning::new([
            pitch(Step::E, 4),
            pitch(Step::B, 3),
            pitch(Step::G, 3),
            pitch(Step::D, 3),
            pitch(Step::A, 2),
            pitch(Step::D, 2),
        ])
        .unwrap();
        let instrument = InstrumentAssignment::guitar(drop_d, Fret::new(24), Capo::NONE).unwrap();
        let part = &project.score().unwrap().parts()[0];
        let part = Part::new(part.id(), instrument, part.staves().iter().cloned()).unwrap();
        Project::new(
            project.id(),
            project.timeline().clone(),
            Some(Score::new([part]).unwrap()),
        )
        .unwrap()
    }

    #[test]
    fn a_retuned_instrument_makes_a_proposal_for_its_part_stale() {
        let mut service = open(project_with_bars(1, 0x100));
        let proposal = proposed(
            service
                .submit(request(&service, 1, propose([fret_one(0x100)])))
                .unwrap(),
        );
        // Publish the retuned part through the ordinary commit, writing the
        // instrument as a retune transaction would.
        let (revision, transactions, transaction) = service.next_transaction().unwrap();
        let plan = Plan::Publish(Box::new(Publication {
            snapshot: retuned(service.snapshot()).with_revision(revision),
            transactions,
            history: History::Edit {
                transaction,
                region: Vec::new(),
                placement: Vec::new(),
            },
            outcome: Outcome::Unchanged,
            writes: vec![Dependency::Instrument(PartId::new(1).unwrap())],
        }));
        let retune = request(&service, 2, edit([]));
        service.commit(
            retune.operation,
            None,
            retune.expected,
            super::AcceptedIntent::Action(retune.action),
            plan,
            Settle::Nothing,
        );

        assert_eq!(
            service.review(proposal, Evidence::ScoreOnly),
            Err(CommandError::StaleProposal {
                proposal,
                changed: vec![Dependency::Instrument(PartId::new(1).unwrap())],
            })
        );
    }

    #[test]
    fn a_proposal_whose_facts_are_unknown_requires_an_unchanged_revision() {
        let mut service = open(project_with_bars(2, 0x100));
        let proposal = proposed(
            service
                .submit(request(&service, 1, propose([fret_one(0x100)])))
                .unwrap(),
        );
        let current = service.revision();
        service
            .proposals
            .get_mut(&proposal)
            .unwrap()
            .depend_on_document(current);
        let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
        // An edit of bar 2 is disjoint from bar 1, but the proposal cannot
        // show it.
        service
            .submit(request(&service, 2, edit([fret_one(0x104)])))
            .unwrap();

        let approval = request(&service, 3, Action::Approve { proposal, review });

        assert_eq!(
            service.submit(approval),
            Err(CommandError::StaleProposal {
                proposal,
                changed: vec![Dependency::Document],
            })
        );
    }

    #[test]
    fn the_last_revision_refuses_further_changes_without_wrapping() {
        let mut service = open(project_with_bars(1, 0x100));
        service.snapshot = service
            .snapshot
            .clone()
            .with_revision(Revision::new(u64::MAX));
        let held = service.snapshot().clone();

        let refused = service.submit(request(&service, 1, edit([fret_one(0x100)])));

        assert_eq!(refused, Err(CommandError::RevisionsExhausted));
        assert_eq!(service.revision(), Revision::new(u64::MAX));
        assert_eq!(service.snapshot(), &held);
        assert_eq!(service.undo_stack().len(), 0);
        assert!(service.receipts.is_empty());
    }

    #[test]
    fn the_last_transaction_identity_refuses_further_changes() {
        let mut service = open(project_with_bars(1, 0x100));
        service
            .submit(request(&service, 1, edit([fret_one(0x100)])))
            .unwrap();
        service.transactions = IdentitySequence::after(u128::MAX);
        let held = service.snapshot().clone();

        let refused = service.submit(request(&service, 2, Action::Undo));

        assert_eq!(refused, Err(CommandError::TransactionsExhausted));
        assert_eq!(service.revision(), Revision::new(1));
        assert_eq!(service.snapshot(), &held);
        assert_eq!(service.undo_stack().len(), 1);
    }

    #[test]
    fn a_project_without_free_identities_still_edits_existing_notes() {
        let mut service = open(project_with_bars(1, u128::MAX - 3));

        let refused = service.submit(request(&service, 1, edit([insert_in_bar_one_at(0)])));
        let changed = service.submit(request(&service, 2, edit([fret_one(u128::MAX)])));

        assert_eq!(
            refused,
            Err(CommandError::Rejected {
                command: 0,
                reason: Rejection::IdentitiesExhausted,
            })
        );
        assert_eq!(changed.unwrap().revision, Revision::new(1));
    }

    #[test]
    fn a_batch_finds_its_targets_with_one_pass_over_the_score() {
        let mut service = open(project_with_bars(16, 0x100));
        let every_note = (0..64).map(|note| fret_one(0x100 + note));
        visits::take();

        service
            .submit(request(&service, 1, edit(every_note)))
            .unwrap();

        // One index of the 64 notes, instead of one search per command,
        // which would visit 1 + 2 + ... + 64 = 2,080 notes.
        assert_eq!(visits::take(), 64);
    }

    #[test]
    fn an_insertion_checks_its_voice_without_indexing_the_score() {
        let mut service = open(project_with_bars(16, 0x100));
        visits::take();

        // Every beat is taken, so the rest overlaps the first note.
        let refused = service
            .submit(request(&service, 1, edit([insert_in_bar_one_at(0)])))
            .unwrap_err();

        assert!(matches!(
            refused,
            CommandError::Rejected {
                command: 0,
                reason: Rejection::Overlap { .. },
            }
        ));
        assert_eq!(visits::take(), 0);
    }
}
