//! The command service: the one path that changes a project.
//!
//! A [`CommandService`] holds one open session of a project: the current
//! snapshot, its [`Revision`], the Undo and Redo stacks and the receipts of
//! accepted operations. Every change goes through [`CommandService::submit`],
//! which checks the request, computes the change on the service's own
//! snapshot and publishes all of it or nothing.
//!
//! The checks run in a fixed order. A request for another project or session
//! is refused first, so a receipt never answers a request outside its scope.
//! Then a known operation identity returns its original receipt when the
//! request is identical, or a conflict when it differs. Only a new operation
//! must name the current revision. Undo and Redo follow the same rules.
//!
//! `submit` takes `&mut self`, so Rust lets one caller at a time change the
//! session. The checks and the publication therefore form one serialized step.
//! A caller that shares the service across threads puts it behind a lock.

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::draft::{Draft, Finished};
use crate::identity::IdentitySequence;
use crate::{
    Action, Command, CommandResult, Diagnostic, NoteId, NoteSource, OperationId, Playability,
    Project, ProjectId, RegionSpan, Rejection, Request, Revision, SessionId, StructureError,
    TransactionId,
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
            Outcome::Unchanged => None,
            Outcome::Edited { transaction, .. }
            | Outcome::Undone { transaction, .. }
            | Outcome::Redone { transaction, .. } => Some(transaction),
        }
    }
}

/// What an accepted operation did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// The batch would leave the music exactly as it was, including every
    /// spelling, stop and written override. No revision, transaction or undo
    /// step was created.
    Unchanged,
    /// The batch was committed as one transaction and one undo step. A
    /// pending Redo was cleared.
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
    },
    /// Undo restored the music from before a transaction.
    Undone {
        /// The new transaction that records the Undo.
        transaction: TransactionId,
        /// The spans that the undone transaction changed.
        region: Vec<RegionSpan>,
        /// The transaction whose change was undone.
        undone: TransactionId,
    },
    /// Redo restored the music from after a transaction.
    Redone {
        /// The new transaction that records the Redo.
        transaction: TransactionId,
        /// The spans that the redone transaction changed.
        region: Vec<RegionSpan>,
        /// The transaction whose change was redone.
        redone: TransactionId,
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

/// Why the service refused a request.
///
/// The refusal changes no music, revision, stack or receipt. A rejected batch
/// still retires the identities it issued, because the error may name them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommandError {
    /// The request names another project.
    WrongProject(ProjectId),
    /// The request names a session other than the open one, for example a
    /// session that ended. Its outcome there is unknown here, so the client
    /// must read the current state before it asks again.
    WrongSession(SessionId),
    /// The operation identity was accepted earlier with a different request.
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
        /// Every note that the findings name, located in the rejected
        /// candidate, in the order the findings first name them.
        notes: Vec<UnplayableNote>,
    },
    /// The candidate failed validation as a whole. The checks of each command
    /// catch every other structural problem first, so in practice this
    /// reports [`StructureError::TooManyStringConflicts`]: only the whole
    /// project can count its conflicts.
    Invalid(StructureError),
    /// The project's revision sequence has reached its last representable
    /// revision.
    RevisionsExhausted,
    /// The session has issued every transaction identity.
    TransactionsExhausted,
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
/// Receipts also live only as long as the session. Durable receipts belong to
/// persistent storage.
#[derive(Debug)]
pub struct CommandService {
    session: SessionId,
    /// The current snapshot. It also carries the current revision and the
    /// record of every identity issued so far.
    snapshot: Project,
    undo: Vec<Step>,
    redo: Vec<Step>,
    receipts: HashMap<OperationId, Accepted>,
    transactions: IdentitySequence,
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
}

/// An accepted request and its receipt.
#[derive(Debug)]
struct Accepted {
    request: Request,
    receipt: Receipt,
}

/// The effect of an operation that passed every check, ready to commit.
enum Plan {
    /// Records the receipt and changes nothing else.
    Keep(Outcome),
    /// Publishes a new snapshot at a new revision.
    Publish {
        snapshot: Project,
        transactions: IdentitySequence,
        history: History,
        outcome: Outcome,
    },
}

/// How a published change moves the history.
enum History {
    /// Pushes a step from the current to the published snapshot and clears
    /// Redo.
    Edit {
        transaction: TransactionId,
        region: Vec<RegionSpan>,
    },
    /// Moves the top step from Undo to Redo.
    Undo,
    /// Moves the top step from Redo to Undo.
    Redo,
}

impl CommandService {
    /// Opens a session on a snapshot, with empty Undo and Redo stacks and no
    /// receipts. The session continues from the snapshot's revision and
    /// identity record.
    ///
    /// The caller chooses a session identity that no other session of the
    /// project has used. Open a later session on the latest snapshot of the
    /// earlier one, for example the result of [`CommandService::close`], so
    /// that its revisions and identities continue from there.
    pub fn open(snapshot: Project, session: SessionId) -> Self {
        Self {
            session,
            snapshot,
            undo: Vec::new(),
            redo: Vec::new(),
            receipts: HashMap::new(),
            transactions: IdentitySequence::after(0),
        }
    }

    /// Ends the session and returns its final snapshot, which carries the
    /// latest revision and every identity the session issued. Undo, Redo and
    /// the receipts end with the session.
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

    /// Checks and performs one request: a batch of commands, Undo or Redo.
    ///
    /// A batch applies its commands in order to one candidate. The service
    /// publishes the candidate as one transaction and one undo step only when
    /// every command applied and the whole candidate is valid. A batch that
    /// leaves the music unchanged gets an [`Outcome::Unchanged`] receipt and
    /// keeps the revision and both stacks. A fresh commit clears Redo.
    ///
    /// An identical retry of an accepted operation returns the original
    /// receipt, even after Undo or later edits, and changes nothing.
    ///
    /// # Errors
    ///
    /// Returns a [`CommandError`] when the project or session differ, the
    /// operation identity was used for another request, the revision is
    /// stale, the history is empty, a command fails, the promised playability
    /// fails or a sequence is exhausted. A refusal changes no music, revision,
    /// stack or receipt.
    pub fn submit(&mut self, request: Request) -> Result<Receipt, CommandError> {
        if request.project != self.snapshot.id() {
            return Err(CommandError::WrongProject(request.project));
        }
        if request.session != self.session {
            return Err(CommandError::WrongSession(request.session));
        }
        if let Some(accepted) = self.receipts.get(&request.operation) {
            return if accepted.request == request {
                Ok(accepted.receipt.clone())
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
        let plan = match &request.action {
            Action::Edit {
                commands,
                playability,
            } => {
                let (plan, issued) = self.plan_edit(commands, *playability);
                // A batch retires the identities it issued even when it fails
                // or changes nothing, because its error may name one of them.
                // The current snapshot records them for any later session.
                self.snapshot = self.snapshot.clone().with_identity_sequence(issued);
                plan?
            }
            Action::Undo => self.plan_undo()?,
            Action::Redo => self.plan_redo()?,
        };
        Ok(self.commit(request, plan))
    }

    /// Builds and checks the candidate of a batch without changing anything.
    /// Also returns the identities still free after the batch, whatever its
    /// outcome.
    fn plan_edit(
        &self,
        commands: &[Command],
        playability: Playability,
    ) -> (Result<Plan, CommandError>, IdentitySequence) {
        let mut draft = Draft::new(&self.snapshot);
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
        (self.plan_candidate(finished, playability), issued)
    }

    /// Checks the result of a batch whose commands all applied.
    fn plan_candidate(
        &self,
        finished: Finished,
        playability: Playability,
    ) -> Result<Plan, CommandError> {
        let Some(score) = finished.score else {
            // The music is unchanged, so no note changed and the promise of a
            // playable result holds.
            return Ok(Plan::Keep(Outcome::Unchanged));
        };
        let candidate = Project::new(
            self.snapshot.id(),
            self.snapshot.timeline().clone(),
            Some(score),
        )
        .map_err(CommandError::Invalid)?
        .with_identity_sequence(finished.identities)
        .sharing_diagnostics(&self.snapshot);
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
        let (revision, transactions, transaction) = self.next_transaction()?;
        Ok(Plan::Publish {
            snapshot: candidate.with_revision(revision),
            transactions,
            history: History::Edit {
                transaction,
                region: finished.region.clone(),
            },
            outcome: Outcome::Edited {
                transaction,
                region: finished.region,
                results: finished.results,
                diagnostics,
            },
        })
    }

    /// Plans to restore the music from before the top Undo step.
    fn plan_undo(&self) -> Result<Plan, CommandError> {
        let step = self.undo.last().ok_or(CommandError::NothingToUndo)?;
        let (revision, transactions, transaction) = self.next_transaction()?;
        Ok(Plan::Publish {
            snapshot: self.restored(&step.before, revision),
            transactions,
            history: History::Undo,
            outcome: Outcome::Undone {
                transaction,
                region: step.region.clone(),
                undone: step.transaction,
            },
        })
    }

    /// Plans to restore the music from after the top Redo step.
    fn plan_redo(&self) -> Result<Plan, CommandError> {
        let step = self.redo.last().ok_or(CommandError::NothingToRedo)?;
        let (revision, transactions, transaction) = self.next_transaction()?;
        Ok(Plan::Publish {
            snapshot: self.restored(&step.after, revision),
            transactions,
            history: History::Redo,
            outcome: Outcome::Redone {
                transaction,
                region: step.region.clone(),
                redone: step.transaction,
            },
        })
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
    /// so the snapshot, revision, history and receipt change together.
    fn commit(&mut self, request: Request, plan: Plan) -> Receipt {
        let outcome = match plan {
            Plan::Keep(outcome) => outcome,
            Plan::Publish {
                snapshot,
                transactions,
                history,
                outcome,
            } => {
                let before = std::mem::replace(&mut self.snapshot, snapshot);
                match history {
                    History::Edit {
                        transaction,
                        region,
                    } => {
                        self.undo.push(Step {
                            transaction,
                            before,
                            after: self.snapshot.clone(),
                            region,
                        });
                        self.redo.clear();
                    }
                    History::Undo => {
                        if let Some(step) = self.undo.pop() {
                            self.redo.push(step);
                        }
                    }
                    History::Redo => {
                        if let Some(step) = self.redo.pop() {
                            self.undo.push(step);
                        }
                    }
                }
                self.transactions = transactions;
                outcome
            }
        };
        let receipt = Receipt {
            operation: request.operation,
            revision: self.revision(),
            outcome,
        };
        self.receipts.insert(
            request.operation,
            Accepted {
                request,
                receipt: receipt.clone(),
            },
        );
        receipt
    }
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
    let notes = order
        .into_iter()
        .filter_map(|note| {
            Some(UnplayableNote {
                source: sources.remove(&note)?,
                created: created.contains(&note),
                // A note the batch left as it was has no contributing
                // command, even if a command named it on the way.
                commands: if created.contains(&note) || touched.contains(&note) {
                    contributors.get(&note).cloned().unwrap_or_default()
                } else {
                    Vec::new()
                },
            })
        })
        .collect();
    CommandError::Unplayable { diagnostics, notes }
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
                let note = Note::new(crate::NoteId::new(id).unwrap(), e4, fingering(1, 0));
                events
                    .push(Event::new(EventId::new(id).unwrap(), position, quarter, note).unwrap());
            }
        }
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), events);
        let staff = Staff::new(StaffId::new(1).unwrap(), [voice]);
        let guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
        let part = Part::new(PartId::new(1).unwrap(), guitar, [staff]);
        Project::new(
            ProjectId::new(1).unwrap(),
            Timeline::new(measures).unwrap(),
            Some(Score::new([part])),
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
