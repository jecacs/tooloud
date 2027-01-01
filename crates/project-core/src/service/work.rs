//! Grants of work versions, what their holder does under them and what the
//! trusted caller chooses from the result.
//!
//! Nothing here publishes. A selection becomes a proposal, and
//! [`CommandService::submit`] approves it like any other.

use std::collections::HashSet;

use super::{Checked, CommandError, CommandService, build, check};
use crate::draft::{Draft, bound};
use crate::proposal::State;
use crate::scope::{Admitted, Grant, Granted};
use crate::work::{Footprint, Staged};
use crate::{
    Change, ChangeId, Command, CommandResult, Dependency, Effect, GrantId, Playability, Project,
    ProposalId, Revision, Selection, View, WorkError, WorkRevision, WorkScope, WorkVersion,
    WorkVersionId,
};

impl CommandService {
    /// Issues a grant for work versions on the current snapshot.
    ///
    /// An adapter that acts for its holder gets a [`WorkDelegate`]. A
    /// [`Delegate`](crate::Delegate), which reads whole snapshots, refuses
    /// such a grant.
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::SessionIdentitiesExhausted`].
    pub fn grant_work(&mut self, scope: &WorkScope) -> Result<GrantId, CommandError> {
        let mut issued = self.issued;
        let grant = issued
            .issue()
            .ok_or(CommandError::SessionIdentitiesExhausted)?;
        self.grants
            .insert(grant, Grant::of_work(self.snapshot.clone(), scope));
        self.issued = issued;
        Ok(grant)
    }

    /// Narrows a grant of work versions to what `scope` covers as well. A
    /// target that the grant did not cover before adds nothing, so narrowing
    /// never widens a grant.
    ///
    /// Every review of a proposal made under the grant is revoked. The trusted
    /// caller reviews a proposal again to approve it, which works only while
    /// the narrower grant still covers it.
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::UnknownGrant`], [`CommandError::GrantRevoked`],
    /// or [`CommandError::Denied`] for a grant of proposals.
    pub fn narrow_grant(&mut self, grant: GrantId, scope: &WorkScope) -> Result<(), CommandError> {
        self.work_grant(grant)?;
        if let Some(held) = self.grants.get_mut(&grant) {
            held.narrow(scope);
        }
        for review in self.reviews.values_mut() {
            let proposal = self.proposals.get(&review.proposal);
            if proposal.and_then(|pending| pending.proposal.grant()) == Some(grant) {
                review.revoked = true;
            }
        }
        Ok(())
    }

    /// Returns the view of the service that an adapter acting under a grant of
    /// work versions receives. The grant is checked on every call, not here.
    pub fn work_delegate(&mut self, grant: GrantId) -> WorkDelegate<'_> {
        WorkDelegate {
            service: self,
            grant,
        }
    }

    /// Returns a work version of the session until it is discarded, also
    /// after its grant was revoked. It holds whole snapshots, for the trusted
    /// caller only.
    pub fn work(&self, work: WorkVersionId) -> Option<&WorkVersion> {
        self.works.get(&work)?.1.as_ref()
    }

    /// Makes a proposal of exactly the selected changes on the current
    /// project. Nothing is published: the proposal needs its own review and
    /// approval.
    ///
    /// The changes apply in the order they were staged, each once, whatever
    /// order the selection lists them in and however often, with the
    /// identities they were given. Work that
    /// was published since the base stays as it is, as long as it left every
    /// fact alone that the selected changes read.
    ///
    /// Prerequisites, grant targets and facts are checked first. Then each
    /// change has to give the results it gave in the version, and together
    /// they may write only facts that they wrote there: whatever a command
    /// depends on without a record of it, a selection never changes music
    /// that no selected change touched.
    ///
    /// # Errors
    ///
    /// Returns [`WorkError::UnknownWork`], [`WorkError::WorkDiscarded`],
    /// [`WorkError::StaleWork`], [`WorkError::NothingSelected`],
    /// [`WorkError::UnknownChange`], [`WorkError::MissingPrerequisites`],
    /// [`WorkError::BaseChanged`], [`WorkError::NotRepeatable`], or
    /// [`WorkError::Command`] when the grant is revoked or the result is
    /// invalid, breaks the playability promise or lies outside the grant.
    pub fn select(
        &mut self,
        work: WorkVersionId,
        expected: WorkRevision,
        changes: &[ChangeId],
    ) -> Result<ProposalId, WorkError> {
        let version = self.live_version(work, expected)?;
        let chosen = version.chosen(changes)?;
        let selection = Selection {
            work,
            revision: expected,
            changes: chosen.iter().map(|change| change.id()).collect(),
        };
        self.check_selected_targets(version.grant(), &selection)?;
        // The facts are compared with the base they were read from, before
        // the changes meet the current project.
        let reads = chosen.iter().flat_map(|change| &change.effect().reads);
        let changed = self.changed_since(version.base().revision(), reads);
        if !changed.is_empty() {
            return Err(WorkError::BaseChanged { work, changed });
        }
        let mut draft = Draft::new(&self.snapshot);
        let mut commands = Vec::new();
        for change in &chosen {
            let reason = match draft.replay(change.commands(), change.identities()) {
                Ok(results) if results == change.results() => {
                    commands.extend_from_slice(change.commands());
                    continue;
                }
                Ok(_) => None,
                Err((_, reason)) => Some(reason),
            };
            return Err(WorkError::NotRepeatable {
                change: change.id(),
                reason,
            });
        }
        let finished = draft.finish();
        if let Some(change) = self.stray(&chosen, &finished.writes) {
            return Err(WorkError::NotRepeatable {
                change,
                reason: None,
            });
        }
        let checked = check(&self.snapshot, finished, version.playability())?;
        let (pending, issued) = self.pending(
            Some(version.grant()),
            Some(selection),
            commands,
            version.playability(),
            checked,
        )?;
        Ok(self.keep(pending, issued))
    }

    /// Drops a work version and withdraws every open proposal selected from it.
    /// The identities it issued stay retired.
    ///
    /// # Errors
    ///
    /// Returns [`WorkError::UnknownWork`] or [`WorkError::WorkDiscarded`].
    pub fn discard_work(&mut self, work: WorkVersionId) -> Result<(), WorkError> {
        self.version(work)?;
        if let Some((_, version)) = self.works.get_mut(&work) {
            *version = None;
        }
        for pending in self.proposals.values_mut() {
            let selection = pending.proposal.selection();
            if pending.state == State::Open && selection.is_some_and(|from| from.work == work) {
                pending.state = State::Discarded;
                pending.release();
            }
        }
        Ok(())
    }

    /// Returns a live grant of work versions with what makes it one.
    fn work_grant(&self, grant: GrantId) -> Result<(&Grant, &Granted), CommandError> {
        let held = self.live_grant(grant)?;
        Ok((held, held.work.as_ref().ok_or(CommandError::Denied)?))
    }

    /// Returns the change that strays when the chosen changes, repeated on
    /// the current project, write a fact that none of them wrote in the
    /// version: the first one, in staged order, after which any such fact is
    /// written. `writes` lists what the whole repetition writes.
    ///
    /// Only a refusal pays for finding the change, by repeating the changes
    /// once more.
    fn stray(&self, chosen: &[&Change], writes: &[Dependency]) -> Option<ChangeId> {
        let staged = chosen.iter().flat_map(|change| &change.effect().writes);
        let staged: HashSet<&Dependency> = staged.collect();
        let strays = |writes: &[Dependency]| writes.iter().any(|fact| !staged.contains(fact));
        if !strays(writes) {
            return None;
        }
        let mut draft = Draft::new(&self.snapshot);
        // The same changes were repeated a moment ago, and one of them wrote
        // such a fact. Should that ever not hold, the selection is still
        // refused.
        let first = chosen.iter().find(|change| {
            let repeated = draft.replay(change.commands(), change.identities());
            repeated.is_err() || strays(&draft.clone().finish().writes)
        });
        first.or(chosen.last()).map(|change| change.id())
    }

    /// Opens a version on the snapshot its grant was issued on.
    fn open_work(
        &mut self,
        grant: GrantId,
        playability: Playability,
    ) -> Result<WorkVersionId, CommandError> {
        let base = self.work_grant(grant)?.1.base.clone();
        let mut issued = self.issued;
        let id = issued
            .issue()
            .ok_or(CommandError::SessionIdentitiesExhausted)?;
        let version = WorkVersion::new(id, grant, base, playability);
        self.works.insert(id, (grant, Some(version)));
        self.issued = issued;
        Ok(id)
    }

    /// Applies a batch to the candidate of a version, all of it or nothing.
    fn stage(
        &mut self,
        work: WorkVersionId,
        expected: WorkRevision,
        commands: &[Command],
    ) -> Result<WorkRevision, WorkError> {
        let version = self.live_version(work, expected)?;
        if version.changes().len().saturating_add(commands.len()) > WorkVersion::MAX_CHANGES {
            return Err(WorkError::TooManyChanges(work));
        }
        let (grant, playability) = (version.grant(), version.playability());
        let start = version
            .candidate()
            .clone()
            .with_identity_sequence(self.snapshot.identity_sequence());
        let admitted = self.live_grant(grant)?.admits(&start, commands)?;
        let (checked, issued) = build(&start, commands, playability);
        self.retire(issued);
        if checked?.candidate.is_none() {
            return Ok(expected);
        }
        let (staged, candidate) = self.split(grant, start, commands, admitted)?;
        let mut issued = self.issued;
        let mut changes = Vec::with_capacity(staged.len());
        for change in staged {
            let id: ChangeId = issued
                .issue()
                .ok_or(CommandError::SessionIdentitiesExhausted)?;
            changes.push((id, change));
        }
        let Some((_, Some(version))) = self.works.get_mut(&work) else {
            return Err(WorkError::UnknownWork(work));
        };
        version.accept(changes, candidate);
        self.issued = issued;
        Ok(version.revision())
    }

    /// Returns a version that was not discarded.
    fn version(&self, work: WorkVersionId) -> Result<&WorkVersion, WorkError> {
        match self.works.get(&work) {
            Some((_, Some(version))) => Ok(version),
            Some((_, None)) => Err(WorkError::WorkDiscarded(work)),
            None => Err(WorkError::UnknownWork(work)),
        }
    }

    /// Returns a version under a live grant, at the work revision the request
    /// expects.
    fn live_version(
        &self,
        work: WorkVersionId,
        expected: WorkRevision,
    ) -> Result<&WorkVersion, WorkError> {
        let version = self.version(work)?;
        self.live_grant(version.grant())?;
        if version.revision() != expected {
            return Err(WorkError::StaleWork {
                expected,
                current: version.revision(),
            });
        }
        Ok(version)
    }

    /// Splits an accepted batch into its changes. Also returns the music they
    /// lead to.
    fn split(
        &self,
        grant: GrantId,
        start: Project,
        commands: &[Command],
        admitted: Vec<Admitted>,
    ) -> Result<(Vec<Staged>, Project), CommandError> {
        let mut before = start;
        let mut staged = Vec::new();
        // What every command did so far, for references between them.
        let mut results: Vec<CommandResult> = Vec::with_capacity(commands.len());
        let mut next = 0;
        let mut admitted = admitted.into_iter();
        while next < commands.len() {
            let (change, after) = self.next_change(
                grant,
                &before,
                commands,
                &mut next,
                &mut results,
                &mut admitted,
            )?;
            staged.push(change);
            before = after;
        }
        Ok((staged, before))
    }

    /// Takes the commands from `next` on that make one change after `before`,
    /// and returns it with the music it leads to.
    ///
    /// Commands join one change until the music is valid, so every change can
    /// be published with what it requires and nothing else. The change starts
    /// at the identity the batch had reached and issues the same ones again.
    /// One draft goes on from command to command, so a long change applies
    /// each of its commands once.
    fn next_change(
        &self,
        grant: GrantId,
        before: &Project,
        commands: &[Command],
        next: &mut usize,
        results: &mut Vec<CommandResult>,
        admitted: &mut impl Iterator<Item = Admitted>,
    ) -> Result<(Staged, Project), CommandError> {
        let first = *next;
        let identities = before.identity_sequence();
        let mut draft = Draft::new(before);
        let mut open: Vec<Command> = Vec::new();
        loop {
            let index = *next;
            let command = bound(&commands[index], results);
            let from = if open.is_empty() {
                identities
            } else {
                draft.identities()
            };
            draft
                .replay(std::slice::from_ref(&command), from)
                .map_err(|(_, reason)| CommandError::Rejected {
                    command: index,
                    reason,
                })?;
            open.push(command);
            *next += 1;
            let finished = draft.clone().finish();
            results.truncate(first);
            results.extend_from_slice(&finished.results);
            let reached = finished.identities;
            let Checked {
                candidate,
                diagnostics,
                mut finished,
            } = match check(before, finished, Playability::Report) {
                Err(CommandError::Invalid(_)) if *next < commands.len() => continue,
                checked => checked?,
            };
            let after = candidate
                .unwrap_or_else(|| before.clone())
                .with_revision(before.revision())
                .with_identity_sequence(reached);
            let effect = Effect::derive(before, &after, &mut finished, diagnostics);
            self.within(grant, before, &after, &effect.writes, &effect.occurrences)?;
            let transition_reads = self
                .live_grant(grant)?
                .admit_transition_reads(before, finished.input_transition_cells())
                .map_err(|dependency| CommandError::OutOfScope { grant, dependency })?;
            let footprint = Footprint::of(before, &after, &open, &finished, &effect);
            let change = Staged {
                admitted: admitted
                    .by_ref()
                    .take(open.len())
                    .chain(transition_reads)
                    .collect(),
                commands: open,
                results: finished.results,
                effect,
                identities,
                footprint,
            };
            return Ok((change, after));
        }
    }

    /// Checks the original admission targets of exactly the selected changes.
    /// Their requirements are stable even if the version was edited again.
    pub(super) fn check_selected_targets(
        &self,
        grant: GrantId,
        selection: &Selection,
    ) -> Result<(), CommandError> {
        let version = self.work(selection.work).ok_or(CommandError::Denied)?;
        let held = self.live_grant(grant)?;
        for &id in &selection.changes {
            let change = version.change(id).ok_or(CommandError::Denied)?;
            if let Some(dependency) = change
                .admitted
                .iter()
                .find_map(|named| held.uncovered_admission(named))
            {
                return Err(CommandError::OutOfScope { grant, dependency });
            }
        }
        Ok(())
    }

    /// Returns the facts whose versions changed after a revision, each once,
    /// in the order they were read. A version never returns to an earlier
    /// value, so Undo does not hide a change.
    fn changed_since<'a>(
        &self,
        base: Revision,
        reads: impl Iterator<Item = &'a Dependency>,
    ) -> Vec<Dependency> {
        let current = self.revision();
        let mut seen = HashSet::new();
        reads
            .copied()
            .filter(|&fact| self.versions.version(fact, current) > base && seen.insert(fact))
            .collect()
    }
}

/// The view of a [`CommandService`] that an adapter acting under a grant of
/// work versions receives.
///
/// It reads what the grant shows, stages and selects within it, and nothing
/// else: it neither approves nor publishes, and issues no grant. A version of
/// another grant looks like a missing one. The debug form shows the grant
/// alone.
pub struct WorkDelegate<'a> {
    service: &'a mut CommandService,
    grant: GrantId,
}

impl std::fmt::Debug for WorkDelegate<'_> {
    /// Writes the grant alone, never the service it borrows.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorkDelegate")
            .field("grant", &self.grant)
            .finish_non_exhaustive()
    }
}

impl WorkDelegate<'_> {
    /// Returns the grant the delegate acts under.
    pub fn grant(&self) -> GrantId {
        self.grant
    }

    /// Returns what the grant shows of one of its work versions, or of the
    /// snapshot it was issued on. Nothing that was published since appears in
    /// either.
    ///
    /// # Errors
    ///
    /// Returns [`WorkError::Command`] with [`CommandError::UnknownGrant`],
    /// [`CommandError::GrantRevoked`] or [`CommandError::Denied`] for a grant
    /// of proposals, then [`WorkError::UnknownWork`] or
    /// [`WorkError::WorkDiscarded`].
    pub fn view(&self, work: Option<WorkVersionId>) -> Result<View, WorkError> {
        let (held, granted) = self.service.work_grant(self.grant)?;
        let snapshot = match work {
            None => &granted.base,
            Some(work) => self.own(work)?.candidate(),
        };
        Ok(View::new(snapshot, held))
    }

    /// Opens a work version on the snapshot that was current when the grant
    /// was issued. Every version of one grant has the same base, whatever was
    /// published since.
    ///
    /// Each stage and each selection of the version keeps the promise about
    /// playable notes.
    ///
    /// # Errors
    ///
    /// Returns [`WorkError::Command`] with an error of the grant as for
    /// [`WorkDelegate::view`], or with
    /// [`CommandError::SessionIdentitiesExhausted`].
    pub fn open(&mut self, playability: Playability) -> Result<WorkVersionId, WorkError> {
        Ok(self.service.open_work(self.grant, playability)?)
    }

    /// Applies a batch to the candidate of a work version, all of it or
    /// nothing, and returns the work revision it leads to.
    ///
    /// The batch follows the rules of [`Action::Edit`](crate::Action::Edit).
    /// Everything its commands name must lie within the grant, which is
    /// checked before any of them runs, and so must everything that each
    /// change then writes. A trusted-local command kind is rejected before
    /// any named target is checked. New entities take identities from the project's one
    /// record, so no other version, proposal or edit ever receives the same
    /// ones. The project is not published and its history does not change. A
    /// batch that leaves the music of the version as it was keeps the work
    /// revision and adds no change.
    ///
    /// The whole candidate is validated once for the batch and once for each
    /// command, to find the changes.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`WorkDelegate::view`],
    /// [`WorkError::StaleWork`], [`WorkError::TooManyChanges`],
    /// [`WorkError::UnsupportedCommand`], [`WorkError::OutOfScope`], or
    /// [`WorkError::Command`] when a command
    /// fails, the result breaks its playability promise or a write lies
    /// outside the grant. [`WorkError::Withheld`] replaces a reason that could
    /// name music the grant does not show. The version keeps its last
    /// candidate, work revision and changes.
    pub fn stage(
        &mut self,
        work: WorkVersionId,
        expected: WorkRevision,
        commands: &[Command],
    ) -> Result<WorkRevision, WorkError> {
        self.own(work)?;
        let result = self.service.stage(work, expected, commands);
        // A failed stage left the candidate as it was.
        result.map_err(|error| self.told(work, Some(commands), &[], error))
    }

    /// Makes a proposal of the selected changes, as
    /// [`CommandService::select`] does.
    ///
    /// The holder never reads the current project, so it learns less of a
    /// refusal than the trusted caller does.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`CommandService::select`], with
    /// [`WorkError::Withheld`] in place of [`WorkError::NotRepeatable`], of
    /// [`WorkError::BaseChanged`] with a fact that the grant does not show,
    /// and of a reason that could name music the grant does not show.
    pub fn select(
        &mut self,
        work: WorkVersionId,
        expected: WorkRevision,
        changes: &[ChangeId],
    ) -> Result<ProposalId, WorkError> {
        self.own(work)?;
        let result = self.service.select(work, expected, changes);
        result.map_err(|error| self.told(work, None, changes, error))
    }

    /// Returns what the holder may learn of a refusal: the error itself when
    /// the grant shows everything that the request and the error name, and
    /// [`WorkError::Withheld`] otherwise. A stage checks the work candidate.
    /// A selection checks current main, so its score-wide capacity failure
    /// cannot be explained using the candidate's read scope.
    ///
    /// Every kind of error is listed, so a new one is withheld or told by a
    /// decision and not by default.
    fn told(
        &self,
        work: WorkVersionId,
        stage: Option<&[Command]>,
        changes: &[ChangeId],
        error: WorkError,
    ) -> WorkError {
        let (Ok(version), Ok(held)) = (self.own(work), self.service.live_grant(self.grant)) else {
            return WorkError::Withheld;
        };
        let music = version.candidate();
        let told = match &error {
            WorkError::BaseChanged { changed, .. } => held.shows(music, changed.iter()),
            WorkError::Command(reason) => {
                let chosen = changes.iter().filter_map(|&id| version.change(id));
                let writes = chosen.flat_map(|change| &change.effect().writes);
                held.shows(music, writes) && held.may_tell(music, stage, reason)
            }
            // What no longer fits is decided by music the change never read.
            WorkError::NotRepeatable { .. } => false,
            // These tell of the request and of the holder's own work.
            WorkError::UnsupportedCommand { .. }
            | WorkError::OutOfScope { .. }
            | WorkError::Withheld
            | WorkError::UnknownWork(_)
            | WorkError::WorkDiscarded(_)
            | WorkError::StaleWork { .. }
            | WorkError::TooManyChanges(_)
            | WorkError::NothingSelected
            | WorkError::UnknownChange(_)
            | WorkError::MissingPrerequisites { .. } => true,
        };
        if told { error } else { WorkError::Withheld }
    }

    /// Discards a work version, as [`CommandService::discard_work`] does.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`WorkDelegate::view`].
    pub fn discard(&mut self, work: WorkVersionId) -> Result<(), WorkError> {
        self.own(work)?;
        self.service.discard_work(work)
    }

    /// Returns a version of the grant while the grant is live. A version of
    /// another grant looks like a missing one, also once it was discarded.
    fn own(&self, work: WorkVersionId) -> Result<&WorkVersion, WorkError> {
        self.service.work_grant(self.grant)?;
        match self.service.works.get(&work) {
            Some((grant, _)) if *grant == self.grant => self.service.version(work),
            _ => Err(WorkError::UnknownWork(work)),
        }
    }
}

/// The two checks of a selection that stand under its prerequisites and its
/// facts.
///
/// A complete record of what the commands depend on leaves these checks
/// nothing to refuse, and no request is known to reach them from outside.
/// The tests here therefore make a change forget what it read and what it
/// requires, as a command with a dependency that the service does not record
/// would leave it.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Action, Alteration, Capo, Clef, CopyScope, Event, EventId, EventRef, Fingering, Fret,
        InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition, Note,
        NoteId, NoteInput, NoteValue, OperationId, OrdinaryLength, Outcome, Part, PartId,
        ProjectId, Rational, Request, Score, SessionId, SpelledPitch, Staff, StaffId, Step,
        StringNumber, Target, Timeline, Voice, VoiceNumber, VoiceSlot, WrittenValue,
    };

    const GUITAR_STAFF: u128 = 1;
    const PIANO_STAFF: u128 = 2;

    fn bar(number: u128) -> MeasureId {
        MeasureId::new(number).unwrap()
    }

    fn guitar() -> PartId {
        PartId::new(1).unwrap()
    }

    fn piano() -> PartId {
        PartId::new(2).unwrap()
    }

    fn staff(id: u128) -> StaffId {
        StaffId::new(id).unwrap()
    }

    fn voice(id: u128) -> VoiceSlot {
        VoiceSlot::new(staff(id), VoiceNumber::new(1).unwrap())
    }

    fn quarter() -> WrittenValue {
        WrittenValue::new(NoteValue::Quarter, 0).unwrap()
    }

    fn open_first_string() -> Fingering {
        Fingering::new(StringNumber::new(1).unwrap(), Fret::new(0))
    }

    /// Four bars of 4/4. The guitar opens bar 1 with E4 on its open first
    /// string. The piano opens bar 2 with C4, and its bar 1 is empty.
    fn duo() -> Project {
        let length = OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap();
        let pitch = |step| SpelledPitch::new(step, Alteration::Natural, 4).unwrap();
        let opening = |number, event: u128, note| {
            let position = MeasurePosition::new(bar(number), LocalOffset::ZERO);
            Event::new(EventId::new(event).unwrap(), position, quarter(), note).unwrap()
        };
        let staff = |id: u128, event| {
            let voice = Voice::new(VoiceNumber::new(1).unwrap(), [event]).unwrap();
            Staff::new(StaffId::new(id).unwrap(), [voice]).unwrap()
        };
        let e4 = Note::fretted(
            NoteId::new(0x11).unwrap(),
            pitch(Step::E),
            open_first_string(),
        );
        let c4 = Note::pitched(NoteId::new(0x21).unwrap(), pitch(Step::C));
        let parts = [
            Part::new(
                guitar(),
                InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
                [staff(GUITAR_STAFF, opening(1, 0x10, e4))],
            )
            .unwrap(),
            Part::new(
                piano(),
                InstrumentAssignment::piano(),
                [staff(PIANO_STAFF, opening(2, 0x20, c4))],
            )
            .unwrap(),
        ];
        let measures = (1..=4).map(|number| Measure::new(bar(number), length));
        Project::new(
            ProjectId::new(1).unwrap(),
            Timeline::new(measures).unwrap(),
            Some(Score::new(parts).unwrap()),
        )
        .unwrap()
    }

    /// One session with one work version under a grant over everything.
    struct Bench {
        service: CommandService,
        work: WorkVersionId,
    }

    impl Bench {
        fn new() -> Self {
            Self::promising(Playability::Report)
        }

        /// The version keeps the given promise about playable notes.
        fn promising(playability: Playability) -> Self {
            let mut targets = vec![
                Target::ScoreStructure,
                Target::StaffMarkings(staff(PIANO_STAFF)),
            ];
            for part in [guitar(), piano()] {
                targets.push(Target::Instrument(part));
                targets.push(Target::Measures {
                    part,
                    measures: (1..=4).map(bar).collect(),
                });
            }
            let scope = WorkScope {
                read: targets.clone(),
                edit: targets,
            };
            let mut service = CommandService::open(duo(), SessionId::new(1).unwrap());
            let grant = service.grant_work(&scope).unwrap();
            let work = service.open_work(grant, playability).unwrap();
            Self { service, work }
        }

        fn revision(&self) -> WorkRevision {
            self.service.work(self.work).unwrap().revision()
        }

        /// Stages one command and returns the change it became.
        fn stage(&mut self, command: Command) -> ChangeId {
            let expected = self.revision();
            self.service.stage(self.work, expected, &[command]).unwrap();
            let version = self.service.work(self.work).unwrap();
            version.changes().last().unwrap().id()
        }

        fn forget(&mut self, change: ChangeId) {
            let Some((_, Some(version))) = self.service.works.get_mut(&self.work) else {
                panic!("the version is live");
            };
            version.forget_dependencies(change);
        }

        fn select(&mut self, changes: &[ChangeId]) -> Result<ProposalId, WorkError> {
            let expected = self.revision();
            self.service.select(self.work, expected, changes)
        }

        /// Edits the project by hand, past the version, and returns what the
        /// commands did.
        fn by_hand(&mut self, commands: impl IntoIterator<Item = Command>) -> Vec<CommandResult> {
            let expected = self.service.revision();
            let by_hand = Request {
                project: self.service.snapshot().id(),
                session: self.service.session(),
                expected,
                operation: OperationId::new(u128::from(expected.get()) + 1).unwrap(),
                action: Action::Edit {
                    commands: commands.into_iter().collect(),
                    playability: Playability::Report,
                },
            };
            match self.service.submit(by_hand).unwrap().outcome {
                Outcome::Edited { results, .. } => results,
                other => panic!("expected an edit, got {other:?}"),
            }
        }
    }

    /// The refusal of a selection that names a change without a reason: what
    /// each of the two checks answers.
    fn not_repeatable(change: ChangeId) -> Result<ProposalId, WorkError> {
        Err(WorkError::NotRepeatable {
            change,
            reason: None,
        })
    }

    /// Copies one bar onto another.
    fn copy(source: u128, target: u128, scope: CopyScope) -> Command {
        Command::CopyMeasures {
            source: vec![bar(source)],
            target_start: bar(target),
            scope,
        }
    }

    fn copy_bar_one_onto_bar_two(scope: CopyScope) -> Command {
        copy(1, 2, scope)
    }

    /// A quarter note of the guitar on a beat of a bar.
    fn guitar_note(number: u128, beat: i64) -> Command {
        open_string_at(voice(GUITAR_STAFF), number, beat)
    }

    /// A quarter note on the open first string of a guitar.
    fn open_string_at(voice: VoiceSlot, number: u128, beat: i64) -> Command {
        let onset = LocalOffset::new(Rational::new(beat, 1).unwrap()).unwrap();
        Command::InsertNote {
            voice,
            position: MeasurePosition::new(bar(number), onset),
            value: quarter(),
            input: NoteInput::Fret {
                fingering: open_first_string(),
                key: KeySignature::new(0).unwrap(),
            },
        }
    }

    fn a_clef_in_bar_three(id: u128) -> Command {
        Command::SetClef {
            staff: staff(id),
            position: MeasurePosition::new(bar(3), LocalOffset::ZERO),
            clef: Clef::Bass,
        }
    }

    /// By hand, bar 1 of the guitar gets a second note. A copy of that bar
    /// which forgot that it read it is repeated, and makes two events where
    /// the version showed one. The refusal names the change by its results.
    /// Without comparing them it would come later and name none: the second
    /// event takes the identity of the note that was added by hand.
    #[test]
    fn a_change_that_would_give_other_results_is_not_repeated() {
        let mut bench = Bench::new();
        let scope = CopyScope::Parts(vec![guitar()]);
        let copy = bench.stage(copy_bar_one_onto_bar_two(scope));
        bench.by_hand([guitar_note(1, 2)]);
        let stale = bench.select(&[copy]);
        assert!(
            matches!(stale, Err(WorkError::BaseChanged { .. })),
            "{stale:?}"
        );

        bench.forget(copy);
        let main = bench.service.snapshot().clone();
        assert_eq!(bench.select(&[copy]), not_repeatable(copy));
        assert_eq!(bench.service.snapshot(), &main);
    }

    /// By hand the only note of the guitar is deleted, so the copy of its bar
    /// would make nothing where the version showed a note. The project stays
    /// valid and nothing strays: only the results tell.
    #[test]
    fn a_change_that_would_do_less_than_the_version_showed_is_not_repeated() {
        let mut bench = Bench::new();
        let scope = CopyScope::Parts(vec![guitar()]);
        let copy = bench.stage(copy_bar_one_onto_bar_two(scope));
        bench.by_hand([Command::DeleteEvent {
            event: EventRef::Existing(EventId::new(0x10).unwrap()),
        }]);
        bench.forget(copy);
        assert_eq!(bench.select(&[copy]), not_repeatable(copy));
    }

    /// In the version the piano is deleted before bar 1 is copied onto bar 2
    /// of all parts. A copy that forgot that it requires the deletion gives
    /// alone the results the version showed, as bar 1 of the piano is empty,
    /// and would empty bar 2 of the piano, which no selected change wrote.
    #[test]
    fn a_selection_writes_only_what_its_changes_wrote_in_the_version() {
        let mut bench = Bench::new();
        let deletion = bench.stage(Command::DeletePart { part: piano() });
        let copy = bench.stage(copy_bar_one_onto_bar_two(CopyScope::AllParts));
        assert_eq!(
            bench.select(&[copy]),
            Err(WorkError::MissingPrerequisites {
                change: copy,
                missing: vec![deletion],
            })
        );

        bench.forget(copy);
        let main = bench.service.snapshot().clone();
        assert_eq!(bench.select(&[copy]), not_repeatable(copy));
        assert_eq!(bench.service.snapshot(), &main);
        // With the deletion, the bar of the piano is among the facts written.
        assert!(bench.select(&[deletion, copy]).is_ok());
    }

    /// Not only bars can stray. By hand the staff of the piano gets a clef,
    /// and the deletion of the staff, made without it, would take it along.
    #[test]
    fn a_selection_takes_no_markings_along_that_the_version_never_had() {
        let mut bench = Bench::new();
        let deletion = bench.stage(Command::DeleteStaff {
            staff: staff(PIANO_STAFF),
        });
        bench.by_hand([a_clef_in_bar_three(PIANO_STAFF)]);
        bench.forget(deletion);
        assert_eq!(bench.select(&[deletion]), not_repeatable(deletion));
    }

    /// What a chosen change only read may not be written either. The first
    /// copy read bar 2 of the piano. The last one was made without the piano
    /// and would empty that bar.
    #[test]
    fn a_selection_does_not_write_what_its_changes_only_read() {
        let mut bench = Bench::new();
        let first = bench.stage(copy(2, 3, CopyScope::Parts(vec![piano()])));
        bench.stage(Command::DeletePart { part: piano() });
        let last = bench.stage(copy_bar_one_onto_bar_two(CopyScope::AllParts));
        bench.forget(last);
        assert_eq!(bench.select(&[first, last]), not_repeatable(last));
    }

    /// The version promises playable notes. By hand a second voice of the
    /// guitar takes the string that the note of the version needs, so that
    /// note alone is refused for its result. Together with the copy that
    /// strays, the copy is named: what a selection writes is compared before
    /// its result is checked.
    #[test]
    fn a_change_that_strays_is_named_before_the_result_is_checked() {
        let mut bench = Bench::promising(Playability::Require);
        bench.stage(Command::DeletePart { part: piano() });
        let note = bench.stage(guitar_note(3, 0));
        let copy = bench.stage(copy_bar_one_onto_bar_two(CopyScope::AllParts));
        let second = VoiceSlot::new(staff(GUITAR_STAFF), VoiceNumber::new(2).unwrap());
        bench.by_hand([Command::AddVoice {
            staff: second.staff(),
            voice: second.voice(),
        }]);
        bench.by_hand([open_string_at(second, 3, 0)]);
        bench.forget(note);
        bench.forget(copy);
        let alone = bench.select(&[note]);
        assert!(matches!(alone, Err(WorkError::Command(_))), "{alone:?}");
        assert_eq!(bench.select(&[note, copy]), not_repeatable(copy));
    }

    /// The refusal names the change that strays: neither the first nor the
    /// last of the selection, which only add a note to the guitar.
    #[test]
    fn a_selection_that_strays_names_the_change_that_does() {
        let mut bench = Bench::new();
        bench.stage(Command::DeletePart { part: piano() });
        let before = bench.stage(guitar_note(3, 0));
        let copy = bench.stage(copy_bar_one_onto_bar_two(CopyScope::AllParts));
        let after = bench.stage(guitar_note(4, 0));
        bench.forget(copy);
        assert_eq!(bench.select(&[before, copy, after]), not_repeatable(copy));
    }

    /// The changes are repeated one after the other: the second one gives the
    /// note of the first another length and could not be repeated without it.
    #[test]
    fn a_change_that_builds_on_another_is_not_named_for_the_one_that_strays() {
        let mut bench = Bench::new();
        bench.stage(Command::DeletePart { part: piano() });
        let note = bench.stage(guitar_note(3, 0));
        let version = bench.service.work(bench.work).unwrap();
        let CommandResult::NoteInserted { event, .. } = version.change(note).unwrap().results()[0]
        else {
            panic!("expected a note");
        };
        let longer = bench.stage(Command::ChangeDuration {
            event: EventRef::Existing(event),
            value: WrittenValue::new(NoteValue::Half, 0).unwrap(),
        });
        let copy = bench.stage(copy_bar_one_onto_bar_two(CopyScope::AllParts));
        bench.forget(copy);
        assert_eq!(bench.select(&[note, longer, copy]), not_repeatable(copy));
    }

    /// Both changes stray. By hand the staff that the version deleted got a
    /// clef, which the deletion would take along, and the score got a part
    /// with a note in bar 2, which the copy would delete. The refusal names
    /// the deletion, staged first, although the list of writes begins with
    /// the bar that the copy empties.
    #[test]
    fn of_two_changes_that_stray_the_first_one_staged_is_named() {
        let mut bench = Bench::new();
        let deletion = bench.stage(Command::DeleteStaff {
            staff: staff(PIANO_STAFF),
        });
        let copy = bench.stage(copy_bar_one_onto_bar_two(CopyScope::AllParts));
        bench.by_hand([a_clef_in_bar_three(PIANO_STAFF)]);
        let made = bench.by_hand([Command::AddPart {
            instrument: InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            staves: 1,
            voices_per_staff: 1,
        }]);
        let [CommandResult::PartAdded { staves, .. }] = &made[..] else {
            panic!("expected a part, got {made:?}");
        };
        let new_voice = VoiceSlot::new(staves[0], VoiceNumber::new(1).unwrap());
        bench.by_hand([open_string_at(new_voice, 2, 0)]);
        bench.forget(deletion);
        bench.forget(copy);
        assert_eq!(bench.select(&[deletion]), not_repeatable(deletion));
        assert_eq!(bench.select(&[copy]), not_repeatable(copy));
        assert_eq!(bench.select(&[deletion, copy]), not_repeatable(deletion));
    }
}
