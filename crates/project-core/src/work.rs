//! Work versions: isolated alternatives that grow in stages, and the changes
//! to choose from.
//!
//! A [`WorkVersion`] starts from the snapshot its grant was issued on and
//! never changes that base. The [`CommandService`](crate::CommandService)
//! stages batches of commands on the version's own candidate, with the same
//! draft, rules, validation and identity record as a manual edit. The project,
//! its revision and its history stay as they are.
//!
//! **Changes.** The service splits every accepted stage into [`Change`]s that
//! the musician can choose one by one. A change is the shortest run of the
//! stage's commands that leaves valid music: usually one command, or two when
//! both ends of a tie move to another pitch, because either alone would break
//! the tie. The commands of a change name every entity by its identity, also
//! where the stage named it by the index of an earlier command. Leaving out a
//! change therefore never makes another one point at the wrong music.
//!
//! **Prerequisites.** A change requires every earlier change of its version
//! that altered something it acts on:
//!
//! - ordinary events of the same voice in a span they share, where an event
//!   whose tie was added or removed counts as altered,
//! - the same grace event place, clip, tempo position, or markings of the same
//!   staff and measure,
//! - the instrument of a part, the measure grid, the form or the parts of the
//!   score with their staves and voices, if it read them.
//!
//! A copy acts on the whole of every measure it reads or fills, and so does a
//! change of several commands: one of them can leave its note as an earlier
//! change made it, which the difference of the change does not show. Which
//! bars and voices a copy fills is decided where it runs, so it reads the
//! grid, the instrument of every part in its scope, also of one that holds no
//! voice, and a copy of all parts reads which parts there are: it requires the
//! change that deleted a part or a staff before it. A change that read the whole
//! [`Dependency::Document`] requires everything before it. The rule can ask
//! for a change that a cleverer one would do without, but a selection that
//! satisfies it does what the version showed.
//!
//! **Selection.** Selecting changes repeats exactly those, in the order they
//! were staged and with the identities they were given, on the current
//! project. It works only while every fact they read has the version it had at
//! the base, so an unrelated manual edit stays and a related one stops the
//! selection, also after Undo. Two checks stand under these rules, for a
//! dependency that no rule records: each change has to give the results it
//! gave in the version, and the selection may write only facts that its
//! changes wrote there. The result is an ordinary
//! [`Proposal`](crate::Proposal) that needs its own review.

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::draft::{Cell, Finished};
use crate::identity::{IdentitySequence, IdentityValue};
use crate::scope::Admitted;
use crate::{
    ChangeId, ClipId, Command, CommandError, CommandResult, Dependency, Effect, Event, GraceEvent,
    GrantId, LocalOffset, MeasureId, NoteId, PartId, PerformancePosition, Playability, Project,
    RegionSpan, Rejection, StaffId, Tie, VoiceSlot, WorkVersionId,
};

/// How many stages have changed the music of a work version.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct WorkRevision(u64);

impl WorkRevision {
    /// The revision of a new version, which holds the music of its base.
    pub const INITIAL: Self = Self(0);

    /// Creates a work revision from its number.
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the number.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// An isolated alternative to the project, built in stages under a grant.
///
/// The base never changes. The candidate holds the base with every change
/// staged so far, so a stage sees the ones before it. Neither is published:
/// only a [`Proposal`](crate::Proposal) made from selected changes can be.
#[derive(Clone, Debug)]
pub struct WorkVersion {
    id: WorkVersionId,
    grant: GrantId,
    playability: Playability,
    base: Project,
    candidate: Project,
    revision: WorkRevision,
    changes: Vec<Change>,
    trail: Trail,
}

impl WorkVersion {
    /// The most changes a version holds. A stage that could pass it is
    /// refused before any of its commands runs.
    ///
    /// It bounds how many changes there are to choose from. It does not
    /// bound the time or the memory of a stage: every change is validated as
    /// a whole candidate and keeps what it did to every event, so a stage of
    /// 1,024 commands takes seconds on a large project, and a stage of large
    /// copies holds megabytes for each of them.
    pub const MAX_CHANGES: usize = 1_024;

    /// Starts a version on the base of its grant.
    pub(crate) fn new(
        id: WorkVersionId,
        grant: GrantId,
        base: Project,
        playability: Playability,
    ) -> Self {
        Self {
            id,
            grant,
            playability,
            candidate: base.clone(),
            base,
            revision: WorkRevision::INITIAL,
            changes: Vec::new(),
            trail: Trail::default(),
        }
    }

    /// Returns the identity of the version.
    pub fn id(&self) -> WorkVersionId {
        self.id
    }

    /// Returns the grant the version was opened under.
    pub fn grant(&self) -> GrantId {
        self.grant
    }

    /// Returns what every stage and every selection of the version promises
    /// about the notes it touches.
    pub fn playability(&self) -> Playability {
        self.playability
    }

    /// Returns the snapshot the version started from: the current one when
    /// its grant was issued.
    pub fn base(&self) -> &Project {
        &self.base
    }

    /// Returns the base with every change of the version. It carries the
    /// revision of the base.
    pub fn candidate(&self) -> &Project {
        &self.candidate
    }

    /// Returns the current work revision.
    pub fn revision(&self) -> WorkRevision {
        self.revision
    }

    /// Returns every change of the version, in the order they were staged.
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// Returns a change of the version.
    pub fn change(&self, id: ChangeId) -> Option<&Change> {
        self.index_of(id).map(|index| &self.changes[index])
    }

    /// Finds a change. Identities are issued in ascending order.
    fn index_of(&self, id: ChangeId) -> Option<usize> {
        self.changes
            .binary_search_by_key(&id.value(), |change| change.id.value())
            .ok()
    }

    /// Adds the changes of an accepted stage and the music they lead to.
    pub(crate) fn accept(&mut self, staged: Vec<(ChangeId, Staged)>, candidate: Project) {
        self.revision = WorkRevision(self.revision.0 + 1);
        for (id, change) in staged {
            let requires = self.direct(self.trail.prerequisites(&change.footprint));
            self.trail.record(self.changes.len(), &change.footprint);
            self.changes.push(Change {
                id,
                stage: self.revision,
                commands: change.commands,
                results: change.results,
                effect: change.effect,
                requires,
                identities: change.identities,
                admitted: change.admitted,
            });
        }
        self.candidate = candidate;
    }

    /// Returns the changes to name as prerequisites. A change that another
    /// one already requires is left out.
    fn direct(&self, prerequisites: Prerequisites) -> Vec<ChangeId> {
        let mut indices = match prerequisites {
            Prerequisites::Everything => (0..self.changes.len()).collect(),
            Prerequisites::Changes(changes) => changes,
        };
        indices.sort_unstable();
        let mut covered = HashSet::new();
        let mut direct = Vec::new();
        while let Some(index) = indices.pop() {
            if !covered.contains(&index) {
                direct.push(self.changes[index].id);
                self.cover(index, &mut covered);
            }
        }
        direct.reverse();
        direct
    }

    /// Adds a change and everything it requires, directly or not.
    fn cover(&self, index: usize, covered: &mut HashSet<usize>) {
        let mut open = vec![index];
        while let Some(index) = open.pop() {
            if covered.insert(index) {
                let requires = &self.changes[index].requires;
                open.extend(requires.iter().filter_map(|&id| self.index_of(id)));
            }
        }
    }

    /// Returns the chosen changes in the order they were staged, each once,
    /// when they bring everything they require.
    pub(crate) fn chosen(&self, changes: &[ChangeId]) -> Result<Vec<&Change>, WorkError> {
        if changes.is_empty() {
            return Err(WorkError::NothingSelected);
        }
        let mut chosen = Vec::with_capacity(changes.len());
        for &id in changes {
            chosen.push(self.index_of(id).ok_or(WorkError::UnknownChange(id))?);
        }
        chosen.sort_unstable();
        chosen.dedup();
        for &index in &chosen {
            let mut required = HashSet::new();
            self.cover(index, &mut required);
            let mut missing: Vec<usize> = required
                .into_iter()
                .filter(|required| chosen.binary_search(required).is_err())
                .collect();
            if !missing.is_empty() {
                missing.sort_unstable();
                return Err(WorkError::MissingPrerequisites {
                    change: self.changes[index].id,
                    missing: missing
                        .into_iter()
                        .map(|index| self.changes[index].id)
                        .collect(),
                });
            }
        }
        Ok(chosen
            .into_iter()
            .map(|index| &self.changes[index])
            .collect())
    }
}

#[cfg(test)]
impl WorkVersion {
    /// Makes a change forget the facts it read and the changes it requires,
    /// as a command would leave it whose dependency the service does not
    /// record.
    pub(crate) fn forget_dependencies(&mut self, id: ChangeId) {
        let index = self.index_of(id).expect("a change of the version");
        let change = &mut self.changes[index];
        change.requires.clear();
        change.effect.reads.clear();
    }
}

/// One change of a work version that the musician can choose on its own.
#[derive(Clone, Debug)]
pub struct Change {
    id: ChangeId,
    stage: WorkRevision,
    commands: Vec<Command>,
    results: Vec<CommandResult>,
    effect: Effect,
    requires: Vec<ChangeId>,
    /// Where the identities of its new entities start.
    identities: IdentitySequence,
    pub(crate) admitted: Vec<Admitted>,
}

impl Change {
    /// Returns the stable identity of the change.
    pub fn id(&self) -> ChangeId {
        self.id
    }

    /// Returns the work revision that its stage led to.
    pub fn stage(&self) -> WorkRevision {
        self.stage
    }

    /// Returns its commands, which name every entity by its identity.
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// Returns what each command did, with the identities it gave to new
    /// entities. A selection keeps exactly these identities.
    pub fn results(&self) -> &[CommandResult] {
        &self.results
    }

    /// Returns what the change does to the music that the changes before it
    /// left.
    pub fn effect(&self) -> &Effect {
        &self.effect
    }

    /// Returns the earlier changes that a selection must also hold. One that
    /// another of them requires in turn is not listed.
    pub fn requires(&self) -> &[ChangeId] {
        &self.requires
    }

    /// Returns where the identities of its new entities start.
    pub(crate) fn identities(&self) -> IdentitySequence {
        self.identities
    }
}

/// The part of a stage that becomes one change, before it has an identity.
pub(crate) struct Staged {
    pub(crate) commands: Vec<Command>,
    pub(crate) results: Vec<CommandResult>,
    pub(crate) effect: Effect,
    pub(crate) identities: IdentitySequence,
    pub(crate) footprint: Footprint,
    pub(crate) admitted: Vec<Admitted>,
}

/// The changes of a work version that a [`Proposal`](crate::Proposal) holds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Selection {
    /// The work version.
    pub work: WorkVersionId,
    /// The work revision the changes were selected from.
    pub revision: WorkRevision,
    /// The selected changes, in the order they were staged.
    pub changes: Vec<ChangeId>,
}

/// Why the service refused to open, stage, select or discard work.
///
/// A refusal changes no project, work version, proposal or history. A stage
/// that failed still retires the identities it issued.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkError {
    /// The grant, a command or the result does not allow it, for the same
    /// reasons as an edit or a proposal. An index counts through the commands
    /// of the stage, or through those of the selected changes in order.
    Command(Box<CommandError>),
    /// A command kind requires trusted local editing. No target was checked
    /// and no command ran.
    UnsupportedCommand {
        /// The index of the first command of an unsupported kind.
        command: usize,
    },
    /// A command of the stage names music or another part of the project that
    /// the grant does not cover, or that the version does not have. The two
    /// are not told apart, and no command ran.
    OutOfScope {
        /// The index of the first such command.
        command: usize,
    },
    /// The commands failed for a reason that could name something the grant
    /// does not let its holder read, so it is not told. A delegate also gets
    /// this answer for a change that cannot be repeated.
    Withheld,
    /// The session has no work version with this identity.
    UnknownWork(WorkVersionId),
    /// The work version was discarded.
    WorkDiscarded(WorkVersionId),
    /// The request was based on another work revision than the current one.
    StaleWork {
        /// The work revision the request named.
        expected: WorkRevision,
        /// The current work revision.
        current: WorkRevision,
    },
    /// The stage could take the version past [`WorkVersion::MAX_CHANGES`].
    TooManyChanges(WorkVersionId),
    /// The selection names no change.
    NothingSelected,
    /// The work version has no change with this identity.
    UnknownChange(ChangeId),
    /// A selected change builds on others that are not selected. The service
    /// never adds them by itself.
    MissingPrerequisites {
        /// The first selected change, in staged order, that lacks some.
        change: ChangeId,
        /// Everything it still needs, in staged order.
        missing: Vec<ChangeId>,
    },
    /// Facts that the selected changes read have changed in the project since
    /// the base of the version, so the changes no longer apply to what they
    /// were made for. Undo does not make them fresh again.
    BaseChanged {
        /// The work version.
        work: WorkVersionId,
        /// The facts, in the order the changes read them. A delegate whose
        /// grant does not show all of them gets [`WorkError::Withheld`].
        changed: Vec<Dependency>,
    },
    /// A selected change cannot be repeated on the current project as it was
    /// staged, for example because the project reached a limit meanwhile.
    NotRepeatable {
        /// The change: the first one, in staged order, that fails, gives
        /// other results or writes a fact that no selected change wrote in
        /// the version.
        change: ChangeId,
        /// Why a command failed, or `None` when it would do something else.
        reason: Option<Rejection>,
    },
}

impl From<CommandError> for WorkError {
    fn from(error: CommandError) -> Self {
        Self::Command(Box::new(error))
    }
}

impl fmt::Display for WorkError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Command(error) => error.fmt(formatter),
            Self::UnsupportedCommand { command } => {
                write!(
                    formatter,
                    "command {command} is unsupported in delegated work"
                )
            }
            Self::OutOfScope { command } => write!(
                formatter,
                "command {command} names something outside the grant"
            ),
            Self::Withheld => {
                formatter.write_str("the commands failed for a reason the grant does not show")
            }
            Self::UnknownWork(work) => {
                write!(formatter, "the session has no work version {work:?}")
            }
            Self::WorkDiscarded(work) => write!(formatter, "work version {work:?} was discarded"),
            Self::StaleWork { expected, current } => write!(
                formatter,
                "the request is based on work revision {}, but the current one is {}",
                expected.get(),
                current.get()
            ),
            Self::TooManyChanges(work) => write!(
                formatter,
                "work version {work:?} would hold more than {} changes",
                WorkVersion::MAX_CHANGES
            ),
            Self::NothingSelected => formatter.write_str("the selection names no change"),
            Self::UnknownChange(change) => {
                write!(formatter, "the work version has no change {change:?}")
            }
            Self::MissingPrerequisites { change, missing } => write!(
                formatter,
                "change {change:?} needs {} changes that are not selected",
                missing.len()
            ),
            Self::BaseChanged { work, changed } => write!(
                formatter,
                "work version {work:?} is stale: {} facts the selection read have changed",
                changed.len()
            ),
            Self::NotRepeatable { change, reason } => {
                write!(
                    formatter,
                    "change {change:?} cannot be repeated as it was staged"
                )?;
                match reason {
                    Some(reason) => write!(formatter, ": {reason}"),
                    None => Ok(()),
                }
            }
        }
    }
}

impl std::error::Error for WorkError {}

/// What a change acts on inside its version.
pub(crate) struct Footprint {
    /// What it altered.
    altered: Marks,
    /// What it only relied on.
    relied: Marks,
    /// Whether it read the whole document.
    document: bool,
}

/// Places in the music that changes can share.
#[derive(Default)]
struct Marks {
    music: Vec<(Cell, Stretch)>,
    places: Vec<Place>,
}

/// Part of one voice within one measure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Stretch {
    /// Everything the voice holds there.
    Whole,
    /// The span of an ordinary event.
    Span(LocalOffset, LocalOffset),
    /// The place of a grace event.
    Grace(LocalOffset, u16),
}

impl Stretch {
    fn meets(self, other: Self) -> bool {
        match (self, other) {
            (Self::Whole, _) | (_, Self::Whole) => true,
            (Self::Span(start, end), Self::Span(other_start, other_end)) => {
                start < other_end && other_start < end
            }
            (Self::Grace(..), Self::Grace(..)) => self == other,
            _ => false,
        }
    }

    /// Whether everything that meets `other` meets this as well.
    fn covers(self, other: Self) -> bool {
        match (self, other) {
            (Self::Whole, _) => true,
            (Self::Span(start, end), Self::Span(other_start, other_end)) => {
                start <= other_start && other_end <= end
            }
            _ => self == other,
        }
    }
}

/// Something outside the voices that a change alters or relies on.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Place {
    Instrument(PartId),
    Grid,
    Form,
    /// The parts of the score with their staves and voices.
    Structure,
    Markings(StaffId, MeasureId),
    Tempo(PerformancePosition),
    Clip(ClipId),
}

impl Footprint {
    /// Finds what the commands of one change acted on between `before` and
    /// `after`, from what they did and what the finished batch recorded.
    pub(crate) fn of(
        before: &Project,
        after: &Project,
        commands: &[Command],
        finished: &Finished,
        effect: &Effect,
    ) -> Self {
        let mut altered = Marks::default();
        for change in &effect.events {
            for event in change.before.iter().chain(&change.after) {
                altered.music.push(span(change.voice, event));
            }
        }
        for change in &effect.grace_events {
            for grace in change.before.iter().chain(&change.after) {
                altered.music.push(grace_place(change.voice, grace));
            }
        }
        altered.music.extend(retied(before, after));
        let endpoint_span = |span: &RegionSpan| {
            (
                (span.voice, span.measure),
                Stretch::Span(span.start, span.end),
            )
        };
        altered
            .music
            .extend(finished.transition_writes.iter().map(endpoint_span));
        for &fact in &effect.writes {
            altered.places.extend(shared_place(fact));
        }

        let mut relied = Marks::default();
        // A surviving edge depends on its partner's note, even in another
        // cell. This leaves edits with a shared unmodified partner independent.
        relied
            .music
            .extend(finished.transition_reads.iter().map(endpoint_span));
        // What several commands altered together does not say what each of
        // them found, and a copy depends on all that it read.
        let whole = commands.len() > 1
            || commands
                .iter()
                .any(|command| matches!(command, Command::CopyMeasures { .. }));
        let seen: HashSet<Cell> = altered.music.iter().map(|&(cell, _)| cell).collect();
        for &cell in &finished.touched_cells {
            // A command that left its event as it was still depends on what
            // the voice held.
            if whole || !seen.contains(&cell) {
                relied.music.push((cell, Stretch::Whole));
            }
        }
        for &fact in &effect.reads {
            relied.places.extend(shared_place(fact));
        }

        for (command, result) in commands.iter().zip(&finished.results) {
            altered.places.extend(own_places(command, result));
        }
        Self {
            altered,
            relied,
            document: effect.reads.contains(&Dependency::Document),
        }
    }
}

/// The voice, measure and span of an event.
fn span(voice: VoiceSlot, event: &Event) -> (Cell, Stretch) {
    let position = event.position();
    (
        (voice, position.measure()),
        Stretch::Span(position.offset(), event.end()),
    )
}

/// The voice, measure and place of a grace event.
fn grace_place(voice: VoiceSlot, grace: &GraceEvent) -> (Cell, Stretch) {
    let position = grace.position();
    (
        (voice, position.measure()),
        Stretch::Grace(position.offset(), grace.sequence()),
    )
}

/// Returns the events left by a change that lost or gained a tie. One that the
/// change deleted counts as altered already.
fn retied(before: &Project, after: &Project) -> Vec<(Cell, Stretch)> {
    let ties = |project: &Project| -> HashSet<Tie> {
        let score = project.score();
        score
            .map_or(&[][..], |score| score.ties())
            .iter()
            .copied()
            .collect()
    };
    let (old, new) = (ties(before), ties(after));
    let notes: HashSet<NoteId> = old
        .symmetric_difference(&new)
        .flat_map(|tie| [tie.from(), tie.to()])
        .collect();
    let Some(score) = after.score().filter(|_| !notes.is_empty()) else {
        return Vec::new();
    };
    score
        .notes_in_context()
        .filter(|entry| notes.contains(&entry.note.id()))
        .map(|entry| {
            let voice = VoiceSlot::new(entry.staff.id(), entry.voice.number());
            span(voice, entry.event)
        })
        .collect()
}

/// Returns the place of a fact that any command of a version can share with
/// another. The finer places of voices, markings, tempos and clips stand in
/// for the facts that hold them.
fn shared_place(fact: Dependency) -> Option<Place> {
    match fact {
        // Adding or deleting a staff or voice changes what the instrument of
        // the part can write to. A new part writes this fact as well, so
        // music written into it relies on the change that added it.
        Dependency::Instrument(part) | Dependency::PartStructure(part) => {
            Some(Place::Instrument(part))
        }
        Dependency::Grid => Some(Place::Grid),
        Dependency::Form => Some(Place::Form),
        // A copy of all parts fills the voices of whichever parts there are.
        Dependency::ScoreStructure => Some(Place::Structure),
        Dependency::Cell { .. }
        | Dependency::StaffMarkings(_)
        | Dependency::Tie { .. }
        | Dependency::Tempo
        | Dependency::Track(_)
        | Dependency::SongMetadata
        | Dependency::SectionLabels
        | Dependency::Document => None,
    }
}

/// Returns the places that a command names or creates itself.
///
/// Every command and every result is listed, so a new one gets its places by
/// a decision and not by default.
fn own_places(command: &Command, result: &CommandResult) -> Vec<Place> {
    let named = match *command {
        Command::SetClef {
            staff, position, ..
        }
        | Command::RemoveClef { staff, position }
        | Command::SetDynamic {
            staff, position, ..
        }
        | Command::RemoveDynamic {
            staff, position, ..
        } => Some(Place::Markings(staff, position.measure())),
        Command::SetWrittenKey { staff, measure, .. }
        | Command::RemoveWrittenKey { staff, measure } => Some(Place::Markings(staff, measure)),
        Command::SetTempo { at, .. } | Command::RemoveTempo { at } => Some(Place::Tempo(at)),
        // What these act on is found in the music they changed, in the cells
        // they touched and in the facts they read and wrote. A clip is named
        // by the result.
        Command::InsertNote { .. }
        | Command::InsertRest { .. }
        | Command::InsertGraceNote { .. }
        | Command::AddChordTone { .. }
        | Command::ChangeFret { .. }
        | Command::ChangeWrittenPitch { .. }
        | Command::ChangePercussionSound { .. }
        | Command::ChangeAccidental { .. }
        | Command::ChangeDuration { .. }
        | Command::DeleteEvent { .. }
        | Command::DeleteNote { .. }
        | Command::DeleteGraceEvent { .. }
        | Command::AddTie { .. }
        | Command::RemoveTie { .. }
        | Command::ChangeForm { .. }
        | Command::SetWrittenTempo { .. }
        | Command::RemoveWrittenTempo { .. }
        | Command::SetRepeatMarkers { .. }
        | Command::SetRepeatSection { .. }
        | Command::InsertMeasure { .. }
        | Command::DeleteMeasure { .. }
        | Command::SetMeasureLength { .. }
        | Command::AddPart { .. }
        | Command::DeletePart { .. }
        | Command::MovePart { .. }
        | Command::AddStaff { .. }
        | Command::DeleteStaff { .. }
        | Command::AddVoice { .. }
        | Command::AddClip { .. }
        | Command::SplitClip { .. }
        | Command::UnlinkClip { .. }
        | Command::RemapPercussion { .. }
        | Command::RetunePart { .. }
        | Command::CopyMeasures { .. }
        | Command::PlaceEvent { .. }
        | Command::SetLetRing { .. }
        | Command::SetPalmMute { .. }
        | Command::SetArticulation { .. }
        | Command::SetVibrato { .. }
        | Command::SetBend { .. }
        | Command::SetTremoloBarVibrato { .. }
        | Command::SetTransition { .. }
        | Command::SetSongMetadata { .. }
        | Command::SetSection { .. } => None,
    };
    let (first, second) = match *result {
        CommandResult::ClipAdded { clip, .. } | CommandResult::ClipUnlinked { clip } => {
            (Some(Place::Clip(clip)), None)
        }
        CommandResult::ClipSplit { clip, piece } => {
            (Some(Place::Clip(clip)), Some(Place::Clip(piece)))
        }
        CommandResult::NoteInserted { .. }
        | CommandResult::RestInserted { .. }
        | CommandResult::EventPlaced { .. }
        | CommandResult::ChordToneAdded { .. }
        | CommandResult::FretChanged { .. }
        | CommandResult::LetRingChanged { .. }
        | CommandResult::PalmMuteChanged { .. }
        | CommandResult::ArticulationChanged { .. }
        | CommandResult::VibratoChanged { .. }
        | CommandResult::BendChanged { .. }
        | CommandResult::TremoloBarVibratoChanged { .. }
        | CommandResult::WrittenPitchChanged { .. }
        | CommandResult::DurationChanged { .. }
        | CommandResult::EventDeleted { .. }
        | CommandResult::TempoSet { .. }
        | CommandResult::TempoRemoved { .. }
        | CommandResult::FormChanged
        | CommandResult::PercussionSoundChanged { .. }
        | CommandResult::PartRetuned { .. }
        | CommandResult::PercussionRemapped { .. }
        | CommandResult::AccidentalChanged { .. }
        | CommandResult::NoteDeleted { .. }
        | CommandResult::GraceNoteInserted { .. }
        | CommandResult::GraceEventDeleted { .. }
        | CommandResult::TieAdded { .. }
        | CommandResult::TieRemoved { .. }
        | CommandResult::TransitionSet { .. }
        | CommandResult::ClefSet { .. }
        | CommandResult::ClefRemoved { .. }
        | CommandResult::WrittenKeySet { .. }
        | CommandResult::WrittenKeyRemoved { .. }
        | CommandResult::DynamicSet { .. }
        | CommandResult::DynamicRemoved { .. }
        | CommandResult::WrittenTempoSet { .. }
        | CommandResult::WrittenTempoRemoved { .. }
        | CommandResult::RepeatMarkersSet { .. }
        | CommandResult::RepeatSectionChanged
        | CommandResult::PartAdded { .. }
        | CommandResult::PartDeleted { .. }
        | CommandResult::PartMoved { .. }
        | CommandResult::StaffAdded { .. }
        | CommandResult::StaffDeleted { .. }
        | CommandResult::VoiceAdded { .. }
        | CommandResult::MeasureInserted { .. }
        | CommandResult::MeasureLengthChanged { .. }
        | CommandResult::MeasureDeleted { .. }
        | CommandResult::MeasuresCopied { .. }
        | CommandResult::SongMetadataSet
        | CommandResult::SectionSet { .. } => (None, None),
    };
    named.into_iter().chain(first).chain(second).collect()
}

/// Which changes of a version altered what, so that a later change finds its
/// prerequisites without a comparison with every earlier one.
///
/// A change that alters a stretch or a place requires every earlier change
/// that altered something there. Only the last of them is kept, as whoever
/// meets an earlier one meets the last one too and requires the others
/// through it. A stage therefore takes no longer on a version that has
/// altered the same music many times.
#[derive(Clone, Debug, Default)]
struct Trail {
    music: HashMap<Cell, Vec<(Stretch, usize)>>,
    places: HashMap<Place, usize>,
}

/// The earlier changes that a change requires.
enum Prerequisites {
    Everything,
    Changes(Vec<usize>),
}

impl Trail {
    /// Records what a change altered.
    fn record(&mut self, change: usize, footprint: &Footprint) {
        for &(cell, stretch) in &footprint.altered.music {
            let marks = self.music.entry(cell).or_default();
            marks.retain(|&(earlier, _)| !stretch.covers(earlier));
            marks.push((stretch, change));
        }
        for &place in &footprint.altered.places {
            self.places.insert(place, change);
        }
    }

    /// Finds the changes that altered something the footprint names.
    fn prerequisites(&self, footprint: &Footprint) -> Prerequisites {
        if footprint.document {
            return Prerequisites::Everything;
        }
        let mut found = HashSet::new();
        for marks in [&footprint.altered, &footprint.relied] {
            for (cell, stretch) in &marks.music {
                for (altered, change) in self.music.get(cell).into_iter().flatten() {
                    if altered.meets(*stretch) {
                        found.insert(*change);
                    }
                }
            }
            for place in &marks.places {
                found.extend(self.places.get(place).copied());
            }
        }
        Prerequisites::Changes(found.into_iter().collect())
    }
}
