//! One in-process, score-only refret on a named live scratch tab.
//!
//! The trusted owner grants one page-issued note name at an explicit basis,
//! acts separately from the caller to review its change, and approves through
//! the tab's normal command service. The caller borrows the session exclusively
//! and can only see the projected note from that immutable basis. A proposal
//! handle identifies the original result of staging. Its status tells whether
//! that choice remains open, was discarded or was approved.
//!
//! Each scratch tab can issue eight grants, open sixteen work versions
//! (including versions whose stage fails), and issue 32 reviews, including
//! replacements. Only two proposals can be open at once. These local exercise
//! limits never affect manual editing. Replacement and revocation do not reset
//! the tab's totals. A successful Close or a first Save that reaches the
//! adoption fence ends the attachment. A refusal before that fence keeps it
//! live. Detached handles cannot reconcile an outcome. Approval receipts
//! are historical in-process values. There is no transport or persistent
//! receipt.

use std::{collections::HashMap, fmt, sync::Arc};

use librecompose_project_core::{
    Action, Command, CommandError, CommandService, Evidence, Fret, FrettedArticulation, GrantId,
    NoteDescription, NoteId, OperationId, Playability, Project, Proposal, ProposalId, Request,
    ReviewId, Revision, SpelledPitch, Target, WorkError, WorkRevision, WorkScope, WorkVersionId,
};
use librecompose_project_io::Error as StorageError;

use crate::{Document, Host, ProjectOperation, Session, Stop};

const MAX_NAME: usize = 96;
const MAX_GRANTS: u8 = 8;
const MAX_WORK: u8 = 16;
const MAX_REVIEWS: u8 = 32;
const MAX_OPEN: usize = 2;

/// What the holder of a permit may do.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    ReadOnly,
    ReadAndPropose,
}

/// Local refusals without other score facts or identifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The named scope or its live authority is unavailable.
    Unavailable,
    /// The basis, expected revision or a dependency is stale.
    Stale,
    /// An accepted operation already has different input.
    Conflict,
    /// Operation zero is reserved.
    InvalidOperation,
    /// The proposed fret is unchanged or cannot be represented in this scope.
    InvalidRefret,
    /// The review is missing, replaced or of another candidate.
    InvalidReview,
    /// The proposal was withdrawn.
    Withdrawn,
    /// The proposal has already been approved.
    Consumed,
    /// The tab has reached a local exercise limit.
    Limit,
}

/// The exact fretted note values visible in this exercise.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Note {
    pub string: u8,
    pub fret: u8,
    pub written: SpelledPitch,
    /// Base MIDI key of the stopped note.
    pub midi: u8,
}

impl Note {
    fn project(description: &NoteDescription) -> Result<Self, Error> {
        if !description.diagnostics.is_empty() {
            return Err(Error::Unavailable);
        }
        let stop = description.fingering().ok_or(Error::Unavailable)?;
        Ok(Self {
            string: stop.string().get(),
            fret: stop.fret().get(),
            written: description.written().ok_or(Error::Unavailable)?,
            midi: description.midi().ok_or(Error::Unavailable)?,
        })
    }
}

/// Authority for one generation of a named tab.
#[derive(Clone)]
pub struct Permit {
    session: Arc<str>,
    generation: Arc<()>,
}

impl PartialEq for Permit {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.generation, &other.generation)
    }
}

impl Eq for Permit {}

/// The original result of a successful proposal operation.
#[derive(Clone, Eq, PartialEq)]
pub struct Candidate {
    permit: Permit,
    operation: OperationId,
}

/// Score-derived attack information for the authorized note under review.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attack {
    /// MIDI key used for the attack, including the performed harmonic key.
    /// A dead stroke carries a key but is unpitched in preview.
    pub key: u8,
    /// Written articulation of the attack.
    pub articulation: Option<FrettedArticulation>,
    /// Harmonic touch fret relative to the capo, when marked.
    pub touch: Option<Fret>,
}

#[derive(Debug)]
struct ReviewedNote {
    note: Note,
    attack: Attack,
}

impl ReviewedNote {
    fn project(description: &NoteDescription) -> Result<Self, Error> {
        let articulation = description.articulation();
        let harmonic = description.harmonic();
        if articulation.is_some_and(FrettedArticulation::is_harmonic) && harmonic.is_none() {
            return Err(Error::Unavailable);
        }
        Ok(Self {
            note: Note::project(description)?,
            attack: Attack {
                key: description.attack().midi().ok_or(Error::Unavailable)?,
                articulation,
                touch: harmonic.map(|played| played.touch()),
            },
        })
    }
}

/// A trusted review of the exact selected change.
pub struct Review {
    candidate: Candidate,
    id: ReviewId,
    before: ReviewedNote,
    after: ReviewedNote,
}

impl Review {
    /// The note before the selected change.
    pub fn before(&self) -> &Note {
        &self.before.note
    }

    /// The note after the selected change.
    pub fn after(&self) -> &Note {
        &self.after.note
    }

    /// The attack of the note before the selected change.
    pub fn before_attack(&self) -> Attack {
        self.before.attack
    }

    /// The attack of the note after the selected change.
    pub fn after_attack(&self) -> Attack {
        self.after.attack
    }
}

/// The historical result of one accepted approval.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApprovalReceipt {
    /// The working revision at publication.
    pub revision: u64,
    /// The ordinary transaction identity.
    pub transaction: u128,
}

/// An open choice may still be stale. Terminal choices can never reopen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    Open,
    Discarded,
    Approved,
}

/// An exclusive, short borrow limited to one authorized note.
pub struct Caller<'host> {
    session: &'host mut Session,
}

impl fmt::Debug for Permit {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Permit").finish_non_exhaustive()
    }
}

impl fmt::Debug for Candidate {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Candidate").finish_non_exhaustive()
    }
}

impl fmt::Debug for Review {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Review")
            .field("before", &self.before)
            .field("after", &self.after)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Caller<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Caller").finish_non_exhaustive()
    }
}

#[derive(Default, Debug)]
pub(crate) struct Refrets {
    active: Option<Attachment>,
    grants: u8,
    work: u8,
    reviews: u8,
}

impl Refrets {
    fn attachment(&self) -> &Attachment {
        self.active.as_ref().expect("validated attachment")
    }

    pub(crate) fn retire(&mut self, service: &mut CommandService) {
        if let Some(attached) = self.active.take() {
            for entry in attached.candidates.into_values() {
                if let State::Open(work) = entry.state {
                    let _ = service.discard_work(work);
                }
            }
            let _ = service.revoke_grant(attached.grant);
        }
    }
}

#[derive(Debug)]
struct Attachment {
    permit: Permit,
    access: Access,
    basis: Revision,
    name: String,
    note: NoteId,
    stop: Stop,
    grant: GrantId,
    candidates: HashMap<OperationId, Entry>,
}

impl Attachment {
    fn check_note(&self, name: &str) -> Result<(), Error> {
        if bounded(name) && self.name == name {
            Ok(())
        } else {
            Err(Error::Unavailable)
        }
    }

    fn entry(&self, candidate: &Candidate) -> Result<&Entry, Error> {
        if self.permit != candidate.permit || self.access != Access::ReadAndPropose {
            return Err(Error::Unavailable);
        }
        self.candidates
            .get(&candidate.operation)
            .ok_or(Error::Unavailable)
    }
}

#[derive(Debug)]
struct Entry {
    fret: u8,
    proposal: ProposalId,
    state: State,
}

#[derive(Clone, Copy, Debug)]
enum State {
    Open(WorkVersionId),
    Discarded,
    Approved,
}

impl State {
    fn status(self) -> Status {
        match self {
            Self::Open(_) => Status::Open,
            Self::Discarded => Status::Discarded,
            Self::Approved => Status::Approved,
        }
    }

    fn open_work(self) -> Result<WorkVersionId, Error> {
        match self {
            Self::Open(work) => Ok(work),
            Self::Discarded => Err(Error::Withdrawn),
            Self::Approved => Err(Error::Consumed),
        }
    }
}

#[derive(Debug)]
pub(crate) struct AcceptedApproval {
    proposal: ProposalId,
    review: ReviewId,
    expected: Revision,
    receipt: ApprovalReceipt,
}

impl Host {
    /// Grants exactly one page-issued ordinary note in an open scratch tab.
    /// A valid replacement retires the previous generation in that tab.
    pub fn grant_refret(
        &mut self,
        session: &str,
        basis: u64,
        note: &str,
        access: Access,
    ) -> Result<Permit, Error> {
        if !bounded(session) || !bounded(note) {
            return Err(Error::Unavailable);
        }
        let owner = self.sessions.get_mut(session).ok_or(Error::Unavailable)?;
        if owner.tab.is_none() {
            return Err(Error::Unavailable);
        }
        let service = owner.editor.scratch_mut()?;
        let basis = Revision::new(basis);
        if service.revision() != basis {
            return Err(Error::Stale);
        }
        let note_id = owner.names.notes.find(note).ok_or(Error::Unavailable)?;
        let (target, stop) = scope(service.snapshot(), note_id)?;
        if owner.refrets.grants >= MAX_GRANTS {
            return Err(Error::Limit);
        }
        let scope = WorkScope {
            read: vec![target.clone()],
            edit: if access == Access::ReadAndPropose {
                vec![target]
            } else {
                Vec::new()
            },
        };
        let grant = service.grant_work(&scope).map_err(command_error)?;
        owner.refrets.retire(service);
        owner.refrets.grants += 1;
        let permit = Permit {
            session: Arc::from(session),
            generation: Arc::new(()),
        };
        owner.refrets.active = Some(Attachment {
            permit: permit.clone(),
            access,
            basis,
            name: note.to_owned(),
            note: note_id,
            stop,
            grant,
            candidates: HashMap::new(),
        });
        Ok(permit)
    }

    /// Borrows the caller for this live generation.
    pub fn refret_caller(&mut self, permit: &Permit) -> Result<Caller<'_>, Error> {
        Ok(Caller {
            session: owner(&mut self.sessions, permit)?,
        })
    }

    /// Retires this exact generation. A superseded permit has no effect.
    pub fn revoke_refret(&mut self, permit: &Permit) -> Result<(), Error> {
        let session = owner(&mut self.sessions, permit)?;
        session.refrets.retire(session.editor.scratch_mut()?);
        Ok(())
    }

    /// Issues or replaces the trusted score-only review for an open choice.
    pub fn review_refret(&mut self, candidate: &Candidate) -> Result<Review, Error> {
        let session = owner(&mut self.sessions, &candidate.permit)?;
        let attachment = session.refrets.attachment();
        let entry = attachment.entry(candidate)?;
        let work = entry.state.open_work()?;
        let service = session.editor.scratch_mut()?;
        let proposal = service.proposal(entry.proposal).ok_or(Error::Unavailable)?;
        let (before, after) =
            reviewed_notes(proposal, work, attachment.note, attachment.stop, entry.fret)?;
        if session.refrets.reviews >= MAX_REVIEWS {
            return Err(Error::Limit);
        }
        let id = service
            .review(entry.proposal, Evidence::ScoreOnly)
            .map_err(command_error)?;
        session.refrets.reviews += 1;
        Ok(Review {
            candidate: candidate.clone(),
            id,
            before,
            after,
        })
    }

    /// Withdraws an open proposal. An already discarded choice is unchanged.
    pub fn reject_refret(&mut self, candidate: &Candidate) -> Result<Status, Error> {
        owner(&mut self.sessions, &candidate.permit)?.discard_refret(candidate)
    }

    /// Approves this exact review through the tab's ordinary command service.
    /// On that live attachment an exact accepted retry returns its receipt.
    pub fn approve_refret(
        &mut self,
        candidate: &Candidate,
        review: &Review,
        operation: u128,
        expected: u64,
    ) -> Result<ApprovalReceipt, Error> {
        let session = owner(&mut self.sessions, &candidate.permit)?;
        let entry = session.refrets.attachment().entry(candidate)?;
        if review.candidate != *candidate {
            return Err(Error::InvalidReview);
        }
        let operation_id = operation_id(operation)?;
        let expected = Revision::new(expected);
        let proposal = entry.proposal;
        let state = entry.state;
        if let Some(accepted) = session.project_operations.get(&operation_id) {
            return match accepted {
                ProjectOperation::Approval(approved)
                    if approved.proposal == proposal
                        && approved.review == review.id
                        && approved.expected == expected =>
                {
                    Ok(approved.receipt)
                }
                _ => Err(Error::Conflict),
            };
        }
        if self.close_bindings.contains_key(&operation_id)
            || session.accepted_edit_operation(operation_id)
        {
            return Err(Error::Conflict);
        }
        let before = session.revision();
        if before != expected {
            return Err(Error::Stale);
        }
        let work = state.open_work()?;
        let request = Request {
            project: session.snapshot().id(),
            session: session.editor.session(),
            operation: operation_id,
            expected,
            action: Action::Approve {
                proposal,
                review: review.id,
            },
        };
        let receipt = session
            .editor
            .submit(request)
            .map_err(|error| match error {
                StorageError::Command(error) => command_error(*error),
                _ => Error::Unavailable,
            })?
            .expect("a scratch editor returns its receipt");
        let receipt = ApprovalReceipt {
            revision: receipt.revision.get(),
            transaction: u128::from_be_bytes(
                receipt
                    .transaction()
                    .expect("the selected single-note change commits a transaction")
                    .to_bytes(),
            ),
        };
        session.project_operations.insert(
            operation_id,
            ProjectOperation::Approval(AcceptedApproval {
                proposal,
                review: review.id,
                expected,
                receipt,
            }),
        );
        let _ = session
            .editor
            .scratch_mut()
            .expect("validated scratch editor")
            .discard_work(work);
        session.set_refret_state(candidate, State::Approved);
        session.last_operation = Some(format!("{operation:032x}"));
        session.update_scratch_dirty(before);
        self.invalidate_choices(&candidate.permit.session);
        Ok(receipt)
    }
}

fn owner<'a>(
    sessions: &'a mut HashMap<String, Session>,
    permit: &Permit,
) -> Result<&'a mut Session, Error> {
    let session = sessions
        .get_mut(permit.session.as_ref())
        .ok_or(Error::Unavailable)?;
    if session.tab.is_none()
        || !session
            .refrets
            .active
            .as_ref()
            .is_some_and(|attached| attached.permit == *permit)
    {
        return Err(Error::Unavailable);
    }
    session.editor.scratch_mut()?;
    Ok(session)
}

impl Caller<'_> {
    /// Reads the one authorized note from the original frozen grant basis.
    pub fn read(&mut self, note: &str) -> Result<Note, Error> {
        let attached = self.session.refrets.attachment();
        attached.check_note(note)?;
        let view = self
            .session
            .editor
            .scratch_mut()?
            .work_delegate(attached.grant)
            .view(None)
            .map_err(|_| Error::Unavailable)?;
        let description = view
            .notes
            .iter()
            .find(|own| own.note == attached.note)
            .ok_or(Error::Unavailable)?;
        Note::project(description)
    }

    /// Stages one refret on the original string and chooses that single change.
    /// A successful exact retry yields its original handle, even after discard.
    pub fn propose(
        &mut self,
        operation: u128,
        basis: u64,
        note: &str,
        fret: u8,
    ) -> Result<Candidate, Error> {
        let session = &mut self.session;
        let attached = session
            .refrets
            .active
            .as_ref()
            .expect("borrowed attachment");
        attached.check_note(note)?;
        if attached.access != Access::ReadAndPropose {
            return Err(Error::Unavailable);
        }
        let operation = operation_id(operation)?;
        let basis = Revision::new(basis);
        let candidate = Candidate {
            permit: attached.permit.clone(),
            operation,
        };
        if let Some(previous) = attached.candidates.get(&operation) {
            return if attached.basis == basis && previous.fret == fret {
                Ok(candidate)
            } else {
                Err(Error::Conflict)
            };
        }
        if basis != attached.basis || basis != session.revision() {
            return Err(Error::Stale);
        }
        if session.refrets.work >= MAX_WORK
            || attached
                .candidates
                .values()
                .filter(|entry| matches!(entry.state, State::Open(_)))
                .count()
                >= MAX_OPEN
        {
            return Err(Error::Limit);
        }
        if fret == attached.stop.fret {
            return Err(Error::InvalidRefret);
        }
        let stop = Stop {
            fret,
            ..attached.stop
        };
        let command = session
            .change_fret(attached.note, stop)
            .map_err(|_| Error::InvalidRefret)?;
        let service = session.editor.scratch_mut()?;
        let work = service
            .work_delegate(attached.grant)
            .open(Playability::Report)
            .map_err(work_error)?;
        session.refrets.work += 1;
        let proposal = stage(service, attached, work, command, fret).inspect_err(|_| {
            let _ = service.discard_work(work);
        })?;
        session
            .refrets
            .active
            .as_mut()
            .expect("borrowed attachment")
            .candidates
            .insert(
                operation,
                Entry {
                    fret,
                    proposal,
                    state: State::Open(work),
                },
            );
        Ok(candidate)
    }

    /// Reads the current lifecycle state of this holder's original choice.
    pub fn status(&self, candidate: &Candidate) -> Result<Status, Error> {
        Ok(self
            .session
            .refrets
            .attachment()
            .entry(candidate)?
            .state
            .status())
    }

    /// Withdraws this holder's choice and retires its work version.
    pub fn discard(&mut self, candidate: &Candidate) -> Result<Status, Error> {
        self.session.discard_refret(candidate)
    }
}

impl Session {
    fn set_refret_state(&mut self, candidate: &Candidate, state: State) {
        self.refrets
            .active
            .as_mut()
            .expect("validated attachment")
            .candidates
            .get_mut(&candidate.operation)
            .expect("validated choice")
            .state = state;
    }

    fn discard_refret(&mut self, candidate: &Candidate) -> Result<Status, Error> {
        let state = self.refrets.attachment().entry(candidate)?.state;
        if matches!(state, State::Discarded) {
            return Ok(Status::Discarded);
        }
        let work = state.open_work()?;
        self.editor
            .scratch_mut()?
            .discard_work(work)
            .map_err(work_error)?;
        self.set_refret_state(candidate, State::Discarded);
        Ok(Status::Discarded)
    }
}

impl Document {
    fn scratch_mut(&mut self) -> Result<&mut CommandService, Error> {
        match self {
            Self::Scratch(service) => service.as_mut().as_mut().ok_or(Error::Unavailable),
            Self::Managed(_) => Err(Error::Unavailable),
        }
    }
}

fn bounded(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME && name.is_ascii()
}

fn operation_id(value: u128) -> Result<OperationId, Error> {
    OperationId::new(value).map_err(|_| Error::InvalidOperation)
}

fn scope(project: &Project, note: NoteId) -> Result<(Target, Stop), Error> {
    let description = project.describe_note(note).ok_or(Error::Unavailable)?;
    let value = Note::project(&description)?;
    // The full project also reports conflicts involving two notes.
    if project
        .diagnostics()
        .iter()
        .any(|finding| finding.notes().any(|affected| affected == note))
    {
        return Err(Error::Unavailable);
    }
    let score = project.score().ok_or(Error::Unavailable)?;
    if score
        .ties()
        .iter()
        .any(|tie| tie.from() == note || tie.to() == note)
        || score
            .transitions()
            .iter()
            .any(|link| link.from() == note || link.to() == note)
    {
        return Err(Error::Unavailable);
    }
    let mut occurrences = project
        .timeline()
        .occurrences_of(description.position.measure());
    if occurrences.len() != 1 {
        return Err(Error::Unavailable);
    }
    let (occurrence, _) = occurrences.next().expect("one occurrence");
    Ok((
        Target::Occurrences {
            part: description.part,
            occurrences: vec![occurrence],
        },
        Stop {
            string: value.string,
            fret: value.fret,
        },
    ))
}

fn stage(
    service: &mut CommandService,
    attached: &Attachment,
    work: WorkVersionId,
    command: Command,
    fret: u8,
) -> Result<ProposalId, Error> {
    let at = service
        .work_delegate(attached.grant)
        .stage(work, WorkRevision::INITIAL, &[command])
        .map_err(work_error)?;
    let version = service.work(work).ok_or(Error::Unavailable)?;
    let [change] = version.changes() else {
        return Err(Error::InvalidRefret);
    };
    let change = change.id();
    let proposal = service
        .work_delegate(attached.grant)
        .select(work, at, &[change])
        .map_err(work_error)?;
    let selected = service.proposal(proposal).ok_or(Error::Unavailable)?;
    reviewed_notes(selected, work, attached.note, attached.stop, fret)?;
    Ok(proposal)
}

fn reviewed_notes(
    proposal: &Proposal,
    work: WorkVersionId,
    note: NoteId,
    stop: Stop,
    fret: u8,
) -> Result<(ReviewedNote, ReviewedNote), Error> {
    let [change] = proposal.notes() else {
        return Err(Error::InvalidRefret);
    };
    let (Some(before), Some(after)) = (&change.before, &change.after) else {
        return Err(Error::InvalidRefret);
    };
    if proposal
        .selection()
        .is_none_or(|selection| selection.work != work)
        || !proposal.diagnostics().is_empty()
        || before.note != note
        || after.note != note
        || before.event != after.event
        || before.part != after.part
        || before.voice != after.voice
        || before.position != after.position
        || before.written_value != after.written_value
        || before.length != after.length
        || before.end != after.end
    {
        return Err(Error::InvalidRefret);
    }
    let before = ReviewedNote::project(before).map_err(|_| Error::InvalidRefret)?;
    let after = ReviewedNote::project(after).map_err(|_| Error::InvalidRefret)?;
    if before.note.string != stop.string
        || before.note.fret != stop.fret
        || after.note.string != stop.string
        || after.note.fret != fret
    {
        return Err(Error::InvalidRefret);
    }
    Ok((before, after))
}

fn command_error(error: CommandError) -> Error {
    match error {
        CommandError::StaleRevision { .. } | CommandError::StaleProposal { .. } => Error::Stale,
        CommandError::ProposalDiscarded(_) => Error::Withdrawn,
        CommandError::ProposalConsumed { .. } => Error::Consumed,
        CommandError::ReviewMismatch { .. }
        | CommandError::ReviewRevoked(_)
        | CommandError::UnknownReview(_) => Error::InvalidReview,
        CommandError::OperationConflict(_) => Error::Conflict,
        CommandError::SessionIdentitiesExhausted
        | CommandError::RevisionsExhausted
        | CommandError::TransactionsExhausted => Error::Limit,
        CommandError::Rejected { .. }
        | CommandError::Unplayable { .. }
        | CommandError::Invalid(_) => Error::InvalidRefret,
        _ => Error::Unavailable,
    }
}

fn work_error(error: WorkError) -> Error {
    match error {
        WorkError::BaseChanged { .. } => Error::Stale,
        WorkError::Command(command) => command_error(*command),
        WorkError::Withheld | WorkError::NothingSelected | WorkError::OutOfScope { .. } => {
            Error::InvalidRefret
        }
        _ => Error::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{DocumentMode, PageRequest, ScoreChoice, scores};

    #[test]
    fn one_played_occurrence_is_required_for_the_same_ordinary_note() {
        let duo = scores::project(ScoreChoice::GuitarDuo).unwrap();
        let first = duo.describe_notes().next().unwrap();
        let measure = first.position.measure();
        let other_measure = duo.timeline().form().nth(1).unwrap();
        let page_request: PageRequest = serde_json::from_value(json!({
            "first": 1, "count": 4, "voice": 1, "step": {"base": "quarter", "dots": 0}
        }))
        .unwrap();
        for order in [vec![other_measure], vec![measure, measure], vec![measure]] {
            let timeline = duo.timeline().clone().with_form(order).unwrap();
            let passes = timeline.occurrences_of(measure).len();
            let project = Project::new(duo.id(), timeline, duo.score().cloned()).unwrap();
            assert_eq!(project.describe_note(first.note).unwrap(), first);
            let session = Session::open(project, 1, "s1".into(), DocumentMode::Tabs).unwrap();
            let mut host = Host::default();
            host.install_session(1, session);
            host.document_page("s1", &page_request).unwrap();
            let note = host
                .sessions
                .get_mut("s1")
                .unwrap()
                .names
                .notes
                .name(first.note);
            let result = host.grant_refret("s1", 0, &note, Access::ReadAndPropose);
            if passes == 1 {
                let permit = result.unwrap();
                assert_eq!(
                    host.refret_caller(&permit)
                        .unwrap()
                        .read(&note)
                        .unwrap()
                        .midi,
                    64
                );
            } else {
                assert_eq!(result, Err(Error::Unavailable));
            }
        }
    }

    #[test]
    fn an_absent_scratch_service_cannot_replay_an_accepted_receipt() {
        let project = scores::project(ScoreChoice::GuitarDuo).unwrap();
        let note = project.describe_notes().next().unwrap().note;
        let mut session = Session::open(project, 1, "s1".into(), DocumentMode::Tabs).unwrap();
        let name = session.names.notes.name(note);
        let mut host = Host::default();
        host.install_session(1, session);
        let permit = host
            .grant_refret("s1", 1, &name, Access::ReadAndPropose)
            .unwrap();
        let candidate = host
            .refret_caller(&permit)
            .unwrap()
            .propose(1, 1, &name, 2)
            .unwrap();
        let review = host.review_refret(&candidate).unwrap();
        let receipt = host.approve_refret(&candidate, &review, 101, 1).unwrap();
        assert_eq!(
            host.approve_refret(&candidate, &review, 101, 1),
            Ok(receipt)
        );
        let Document::Scratch(service) = &mut host.sessions.get_mut("s1").unwrap().editor else {
            panic!("expected scratch project");
        };
        let _owned_service = service.take().unwrap();
        assert_eq!(host.refret_caller(&permit).unwrap_err(), Error::Unavailable);
        assert_eq!(
            host.approve_refret(&candidate, &review, 101, 1),
            Err(Error::Unavailable)
        );
    }
}
