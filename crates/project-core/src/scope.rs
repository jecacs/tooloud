//! What a grant covers: where its holder may change the project, and what it
//! may see of it.
//!
//! A [`Target`] names part of a project. A grant holds the targets of its
//! holder and answers one question, whether it covers a [`Dependency`]. The
//! same answer guards a proposal, its approval, every change of a work version
//! and the [`View`](crate::View) of a snapshot.
//!
//! Before any command of a stage runs, the grant is asked about everything the
//! commands name. A command that names music outside the grant is refused in
//! the same words as one that names nothing at all. The reason a command
//! failed for is told only when the holder may read everything that the
//! commands and the reason name. The checks of the whole project can name any
//! music in it, so their reasons are withheld unless they are known to name
//! readable music. A voice is full by what it holds in every measure, so that
//! reason needs the whole voice, and a finding about notes that cannot be
//! played needs every one of them. A refusal therefore says that a batch
//! failed, and nothing about music the holder may not see.
//!
//! A grant of work versions covers what its targets named when it was issued.
//! What its holder changes in a version brings no more music under a target:
//! a pass that the granted snapshot plays still counts after the version has
//! changed the form, and a measure that it never plays stays outside every
//! target of passes. What a version adds itself hides nothing, so it needs no
//! target where a command would only remove or describe it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::draft::{Access, Draft, Named};
use crate::proposal::parts_by_staff;
use crate::{
    Command, CommandError, Dependency, MeasureId, Occurrence, PartId, Project, Rejection, StaffId,
    StructureError, TrackId, VoiceSlot, WorkError,
};

/// Part of a project that a grant covers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Target {
    /// Every voice of a part within the listed measures, on every pass.
    Measures {
        /// The part.
        part: PartId,
        /// The measures.
        measures: Vec<MeasureId>,
    },
    /// Every voice of a part within the listed occurrences only. A written
    /// note sounds in every occurrence of its measure, so this covers a
    /// measure only when it sounds and the grant lists every occurrence it
    /// sounds in, before and after a change: a one-pass grant cannot change a
    /// note both passes share, and no occurrence grant covers a measure the
    /// form never plays.
    Occurrences {
        /// The part.
        part: PartId,
        /// The occurrences.
        occurrences: Vec<Occurrence>,
    },
    /// The tempo map.
    Tempo,
    /// The order in which the measures play.
    Form,
    /// The clips of one audio track.
    Track(TrackId),
    /// The instrument assignment of one part (tuning, frets, capo,
    /// transposition or percussion kit MIDI mappings).
    Instrument(PartId),
    /// Staff-level clefs, written key signatures and dynamics of one staff.
    StaffMarkings(StaffId),
    /// The measure grid, measure lengths/meters, repeat markers and authored
    /// bar-relative tempo marks.
    Grid,
    /// The ordered parts of the score with their staves and voices, including
    /// adding or deleting structure and reordering parts.
    ScoreStructure,
}

/// What a grant for work versions lets its holder see and change.
///
/// The two are separate: an edit target puts nothing into a view, and a read
/// target allows no change. An edit target does not keep its music secret,
/// though: whether a command succeeds, fails or changes nothing tells its
/// holder about the music it acts on.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorkScope {
    /// What the holder may read, and copy from. A refusal can describe more
    /// than the command names, so a retuning also needs every measure of its
    /// part here, as does a percussion sound that loses its MIDI number, and
    /// a new measure length all music and markings of the measure. A clip
    /// that is linked to a pass shows where the pass starts,
    /// so it needs the form and the grid here. A new clip takes its source
    /// from a track listed here that plays it, which can be the track it is
    /// added to. A copy that names a part which has no voice before the stage
    /// needs the instrument of that part here, unless the version added the
    /// part: no measure stands for such a part, and without the right the copy
    /// is refused like one that names no existing part. A copy that reaches no
    /// voice at all is refused whatever stands here. Moving a part needs
    /// [`Target::ScoreStructure`] in both `read` and `edit`.
    pub read: Vec<Target>,
    /// Where the holder may change the project. Deleting a measure, a part
    /// or a staff needs everything here that it can hold, whether it holds
    /// any or not, apart from what the version added itself.
    pub edit: Vec<Target>,
}

/// A grant of the trusted caller.
///
/// Grants never combine with each other.
#[derive(Clone, Debug)]
pub(crate) struct Grant {
    edit: Cover,
    /// What only a grant of work versions has. The holder of a grant of
    /// proposals works in this process and reads whole snapshots.
    pub(crate) work: Option<Granted>,
    pub(crate) revoked: bool,
}

/// What a grant of work versions adds to its edit targets.
#[derive(Clone, Debug)]
pub(crate) struct Granted {
    /// The snapshot the grant was issued on, which every version under it
    /// starts from.
    pub(crate) base: Project,
    read: Cover,
    held: Held,
}

/// The staves, parts and measures of a granted snapshot, with the passes in
/// which each measure sounds. Whatever else a version holds, it added itself.
#[derive(Clone, Debug)]
struct Held {
    staves: HashSet<StaffId>,
    parts: HashSet<PartId>,
    measures: HashMap<MeasureId, Vec<Occurrence>>,
}

impl Held {
    fn of(base: &Project) -> Self {
        let timeline = base.timeline();
        let silent = timeline.measures().iter().map(|measure| measure.id());
        let mut measures: HashMap<MeasureId, Vec<Occurrence>> =
            silent.map(|measure| (measure, Vec::new())).collect();
        for (occurrence, _) in timeline.occurrences() {
            measures
                .entry(occurrence.measure())
                .or_default()
                .push(occurrence);
        }
        // A part without staves is held as well.
        let parts = base.score().map_or(&[][..], |score| score.parts());
        Self {
            parts: parts.iter().map(|part| part.id()).collect(),
            staves: parts_by_staff(base).into_keys().collect(),
            measures,
        }
    }
}

impl Grant {
    /// A grant of proposals.
    pub(crate) fn of_proposals(targets: &[Target]) -> Self {
        Self {
            edit: Cover(vec![Scope::new(targets)]),
            work: None,
            revoked: false,
        }
    }

    /// A grant of work versions on a snapshot.
    pub(crate) fn of_work(base: Project, scope: &WorkScope) -> Self {
        Self {
            work: Some(Granted {
                held: Held::of(&base),
                base,
                read: Cover(vec![Scope::new(&scope.read)]),
            }),
            ..Self::of_proposals(&scope.edit)
        }
    }

    /// Covers only what `scope` covers as well from now on.
    pub(crate) fn narrow(&mut self, scope: &WorkScope) {
        self.edit.0.push(Scope::new(&scope.edit));
        if let Some(work) = &mut self.work {
            work.read.0.push(Scope::new(&scope.read));
        }
    }

    /// Returns the first write the grant does not cover, if any. `before` and
    /// `after` hold the music around the writes, and `sounding` lists the
    /// occurrences their measures sound in, in both. A proposal, its approval
    /// and a change of a work version share this check.
    ///
    /// A staff that the writes add is found in `after`, so music in it belongs
    /// to its part like any other.
    pub(crate) fn uncovered(
        &self,
        before: &Project,
        after: &Project,
        sounding: &[Occurrence],
        writes: &[Dependency],
    ) -> Option<Dependency> {
        let layout = self.laid_out([before, after], sounding.iter().copied());
        writes
            .iter()
            .copied()
            .find(|&fact| !self.edit.covers(&layout, fact))
    }

    /// Returns where the staves of a snapshot belong and its measures sound,
    /// as the grant counts them.
    pub(crate) fn layout(&self, snapshot: &Project) -> Layout<'_> {
        let occurrences = snapshot.timeline().occurrences();
        self.laid_out([snapshot], occurrences.map(|(occurrence, _)| occurrence))
    }

    /// A grant of work versions counts the passes of the snapshot it was
    /// issued on as well, whatever a version did to the form since.
    fn laid_out<'b>(
        &self,
        snapshots: impl IntoIterator<Item = &'b Project>,
        sounding: impl Iterator<Item = Occurrence>,
    ) -> Layout<'_> {
        let held = self.work.as_ref().map(|work| &work.held);
        let granted = held.into_iter().flat_map(|held| held.measures.values());
        Layout::new(snapshots, sounding.chain(granted.flatten().copied()), held)
    }

    /// Whether the holder may read every one of the facts of a snapshot.
    pub(crate) fn shows<'a>(
        &self,
        snapshot: &Project,
        mut facts: impl Iterator<Item = &'a Dependency>,
    ) -> bool {
        let layout = self.layout(snapshot);
        facts.all(|&fact| self.reads(&layout, fact))
    }

    pub(crate) fn reads(&self, layout: &Layout<'_>, fact: Dependency) -> bool {
        let work = self.work.as_ref();
        work.is_none_or(|work| work.read.covers(layout, fact))
    }

    /// Checks and records everything a stage names before any command runs.
    /// The record uses the stage's starting layout and excludes references to
    /// earlier commands in the same batch.
    pub(crate) fn admits(
        &self,
        snapshot: &Project,
        commands: &[Command],
    ) -> Result<Vec<Admitted>, WorkError> {
        if let Some(command) = commands
            .iter()
            .position(|command| !Draft::supports_work(command))
        {
            return Err(WorkError::UnsupportedCommand { command });
        }
        let layout = self.layout(snapshot);
        let mut draft = Draft::new(snapshot);
        let mut required = Vec::with_capacity(commands.len());
        for (index, command) in commands.iter().enumerate() {
            let mut names = Vec::new();
            let allows = |named| {
                let allowed = self.uncovered_name(&layout, &named, false).is_none();
                names.push(named);
                allowed
            };
            if !draft.names_only(command, allows) {
                return Err(WorkError::OutOfScope { command: index });
            }
            required.push(names);
        }
        let places = Arc::new(layout.places.named_by(required.iter().flatten()));
        Ok(required
            .into_iter()
            .map(|names| Admitted {
                places: places.clone(),
                names,
                scope_count: self.edit.0.len(),
            })
            .collect())
    }

    /// Admits the endpoint reads discovered by an edit and keeps the original
    /// cell context for any later narrowing of the grant.
    pub(crate) fn admit_transition_reads(
        &self,
        snapshot: &Project,
        cells: impl Iterator<Item = crate::draft::Cell>,
    ) -> Result<Option<Admitted>, Dependency> {
        let mut seen = HashSet::new();
        let names: Vec<_> = cells
            .filter(|&cell| seen.insert(cell))
            .map(|(voice, measure)| Named::Fact(Access::Read, Dependency::Cell { voice, measure }))
            .collect();
        if names.is_empty() {
            return Ok(None);
        }
        let layout = self.layout(snapshot);
        if let Some(dependency) = names
            .iter()
            .find_map(|named| self.uncovered_name(&layout, named, false))
        {
            return Err(dependency);
        }
        Ok(Some(Admitted {
            places: Arc::new(layout.places.named_by(names.iter())),
            names,
            scope_count: self.edit.0.len(),
        }))
    }

    /// The first target of an admitted command that narrowing took away.
    pub(crate) fn uncovered_admission(&self, admitted: &Admitted) -> Option<Dependency> {
        if self.edit.0.len() == admitted.scope_count {
            return None;
        }
        let layout = Layout {
            places: admitted.places.clone(),
            held: self.work.as_ref().map(|work| &work.held),
        };
        admitted
            .names
            .iter()
            .find_map(|named| self.uncovered_name(&layout, named, false))
    }

    fn uncovered_name(
        &self,
        layout: &Layout<'_>,
        named: &Named,
        explaining: bool,
    ) -> Option<Dependency> {
        let covers = |access, fact| {
            let added = matches!(access, Access::Describe | Access::Remove) && layout.adds(fact);
            added
                || if explaining || matches!(access, Access::Read | Access::Describe) {
                    self.reads(layout, fact)
                } else {
                    self.edit.covers(layout, fact)
                }
        };
        match named {
            Named::Fact(access, fact) => (!covers(*access, *fact)).then_some(*fact),
            Named::Cells {
                access,
                voices,
                measures,
            } => {
                let cells = voices.iter().flat_map(|&voice| {
                    measures
                        .iter()
                        .map(move |&measure| Dependency::Cell { voice, measure })
                });
                cells.into_iter().find(|&fact| !covers(*access, fact))
            }
            Named::Source(tracks) => {
                let mut facts = tracks.iter().copied().map(Dependency::Track);
                if facts.clone().any(|fact| covers(Access::Read, fact)) {
                    None
                } else {
                    Some(facts.next().unwrap_or(Dependency::Document))
                }
            }
        }
    }

    /// Whether the current stage's grant covers the domain of every possible tie.
    fn reads_tie_capacity(&self, snapshot: &Project, layout: &Layout<'_>) -> bool {
        if !self.reads(layout, Dependency::Grid) || !self.reads(layout, Dependency::ScoreStructure)
        {
            return false;
        }
        let measures = snapshot.timeline().measures();
        let parts = snapshot.score().map_or(&[][..], |score| score.parts());
        parts.iter().all(|part| {
            // Targets cover every voice of one part for each covered bar.
            let voice = part.staves().iter().find_map(|staff| {
                let voice = staff.voices().first()?;
                Some(VoiceSlot::new(staff.id(), voice.number()))
            });
            voice.is_none_or(|voice| {
                measures.iter().all(|measure| {
                    self.reads(
                        layout,
                        Dependency::Cell {
                            voice,
                            measure: measure.id(),
                        },
                    )
                })
            })
        })
    }

    /// Whether the holder may learn why a batch for `snapshot`, the candidate
    /// of one of its versions, failed: when it may read everything that the
    /// commands and the reason name.
    ///
    /// Every kind of reason is listed, so a new one is told or withheld by a
    /// decision and not by default.
    pub(crate) fn may_tell(
        &self,
        snapshot: &Project,
        stage: Option<&[Command]>,
        reason: &CommandError,
    ) -> bool {
        let layout = self.layout(snapshot);
        let mut draft = None;
        let reads = |fact| self.reads(&layout, fact);
        let can_explain = |named| self.uncovered_name(&layout, &named, true).is_none();
        let mut readable = |command: &Command| {
            draft
                .get_or_insert_with(|| Draft::new(snapshot))
                .names_only(command, can_explain)
        };
        let reason = match reason {
            CommandError::OutOfScope { dependency, .. } => reads(*dependency),
            CommandError::Rejected { reason, .. } => match *reason {
                Rejection::LinkedOccurrence { clip, .. } => readable(&Command::UnlinkClip { clip }),
                Rejection::LetRingOnGrace(_)
                | Rejection::PalmMuteOnGrace(_)
                | Rejection::ArticulationOnGrace(_)
                | Rejection::VibratoOnGrace(_)
                | Rejection::BendOnGrace(_)
                | Rejection::PlacedBendTarget
                | Rejection::PlacedBendPitchOutOfRange
                | Rejection::PlacedBendConflictingMarks
                | Rejection::PlacedArticulationTarget
                | Rejection::PlacedHarmonicPitchOutOfRange
                | Rejection::PlacedTremoloPickingTooShort
                | Rejection::PlacedArticulationConflictingMarks
                | Rejection::InvalidOpeningInsertion
                | Rejection::NotPlacedNote { .. } => false,
                // A voice is full by what it holds in every measure.
                Rejection::TooManyEvents(voice) | Rejection::TooManyGraceEvents(voice) => {
                    let mut measures = snapshot.timeline().measures().iter();
                    measures.all(|measure| {
                        reads(Dependency::Cell {
                            voice,
                            measure: measure.id(),
                        })
                    })
                }
                Rejection::InvalidTie(ref error) if **error == StructureError::TooManyTies => {
                    stage.is_some() && self.reads_tie_capacity(snapshot, &layout)
                }
                // Transition capacity is shared by the whole score.
                Rejection::InvalidStructure(ref error)
                    if **error == StructureError::TooManyTransitions =>
                {
                    reads(Dependency::Document)
                }
                // These tell of what their command names, which the holder
                // has to be able to read as well.
                Rejection::UnknownVoice { .. }
                | Rejection::UnknownMeasure { .. }
                | Rejection::UnknownEvent { .. }
                | Rejection::UnknownNote { .. }
                | Rejection::NotInserted { .. }
                | Rejection::NotInsertedMeasure { .. }
                | Rejection::RestHasNoNotes { .. }
                | Rejection::MeasureOverflow { .. }
                | Rejection::Overlap { .. }
                | Rejection::Value { .. }
                | Rejection::Note { .. }
                | Rejection::TransitionTarget
                | Rejection::TremoloBarVibratoTarget
                | Rejection::PickStrokeTarget
                | Rejection::BeatTextTarget
                | Rejection::ChooseString { .. }
                | Rejection::NoPlayableString
                | Rejection::IdentitiesExhausted
                | Rejection::Tempo { .. }
                | Rejection::NoTempoChange { .. }
                | Rejection::OriginTempo
                | Rejection::Form { .. }
                | Rejection::MissingOccurrence { .. }
                | Rejection::UnknownTrack { .. }
                | Rejection::UnknownSource { .. }
                | Rejection::UnknownClip { .. }
                | Rejection::TooManyClips { .. }
                | Rejection::RangeBeyondSource { .. }
                | Rejection::SplitOutsideClip { .. }
                | Rejection::UnknownPart { .. }
                | Rejection::NotFrettedPart { .. }
                | Rejection::NotPercussionPart { .. }
                | Rejection::DuplicateRetuneChoice { .. }
                | Rejection::RetuneChoiceNotInPart { .. }
                | Rejection::RetuneChoices { .. }
                | Rejection::RetuneNeedsSeparateBatch { .. }
                | Rejection::UnknownGraceEvent { .. }
                | Rejection::GraceOutOfMeasure { .. }
                | Rejection::DuplicateGracePosition { .. }
                | Rejection::NotInsertedNote { .. }
                | Rejection::UnknownTie { .. }
                | Rejection::InvalidTie { .. }
                | Rejection::UnknownStaff { .. }
                | Rejection::DuplicateVoice { .. }
                | Rejection::MissingMarking
                | Rejection::InvalidMarking { .. }
                | Rejection::InvalidStructure { .. }
                | Rejection::LastMeasure { .. }
                | Rejection::AmbiguousFormPlacement { .. }
                | Rejection::EmptyCopySource
                | Rejection::CopyTooLarge { .. }
                | Rejection::CopyTargetOutOfRange
                | Rejection::EmptyCopyScope
                | Rejection::ZeroStaves
                | Rejection::TooManyNewStaves => true,
            },
            // The whole project was checked, so these can name anything in
            // it. Only the ones known to name readable music are told.
            CommandError::Invalid(invalid) => match *invalid {
                StructureError::TooManyTies => {
                    stage.is_some() && self.reads_tie_capacity(snapshot, &layout)
                }
                StructureError::TooManyTransitions => reads(Dependency::Document),
                StructureError::TiePitchMismatch { from, to }
                | StructureError::InvalidTieAdjacency { from, to } => {
                    readable(&Command::RemoveTie { from, to })
                }
                StructureError::UnrepresentableConcertKey { staff, .. } => {
                    reads(Dependency::StaffMarkings(staff))
                }
                _ => false,
            },
            // A finding can be about any note of a part.
            CommandError::Unplayable {
                notes, grace_notes, ..
            } => {
                let ordinary = notes.iter().map(|named| &named.source);
                let ordinary = ordinary.map(|source| (source.voice, source.position));
                let grace = grace_notes.iter().map(|named| &named.source);
                let grace = grace.map(|source| (source.voice, source.position));
                ordinary.chain(grace).all(|(voice, position)| {
                    reads(Dependency::Cell {
                        voice,
                        measure: position.measure(),
                    })
                })
            }
            // These tell of the session or of the grant itself.
            CommandError::SessionIdentitiesExhausted
            | CommandError::Denied
            | CommandError::UnknownGrant(_)
            | CommandError::GrantRevoked(_) => true,
            // No stage and no selection ends in one of these. If one ever
            // does, it is not told.
            CommandError::WrongProject(_)
            | CommandError::WrongSession(_)
            | CommandError::OperationConflict(_)
            | CommandError::StaleRevision { .. }
            | CommandError::NothingToUndo
            | CommandError::NothingToRedo
            | CommandError::NotHistoryHead { .. }
            | CommandError::RevisionsExhausted
            | CommandError::TransactionsExhausted
            | CommandError::UnknownProposal(_)
            | CommandError::ProposalDiscarded(_)
            | CommandError::ProposalConsumed { .. }
            | CommandError::StaleProposal { .. }
            | CommandError::UnknownReview(_)
            | CommandError::ReviewMismatch { .. }
            | CommandError::ReviewRevoked(_)
            | CommandError::AuditionStale(_)
            | CommandError::AuditionNotCurrent { .. } => false,
        };
        reason && stage.unwrap_or_default().iter().all(readable)
    }
}

/// What every one of some scopes covers. Narrowing adds a scope, so no later
/// one can widen a grant.
#[derive(Clone, Debug)]
struct Cover(Vec<Scope>);

impl Cover {
    fn covers(&self, layout: &Layout<'_>, fact: Dependency) -> bool {
        self.0.iter().all(|scope| scope.covers(layout, fact))
    }
}

/// The named targets of one admitted command and the part and occurrence
/// context they were admitted in. Changes of one stage share that context.
#[derive(Clone, Debug)]
pub(crate) struct Admitted {
    places: Arc<Places>,
    names: Vec<Named>,
    scope_count: usize,
}

/// The parts of staves and the sounding passes of measures.
#[derive(Debug, Default)]
struct Places {
    parts: HashMap<StaffId, PartId>,
    sounding: HashMap<MeasureId, Sounding>,
}

#[derive(Debug)]
enum Sounding {
    Listed(Vec<Occurrence>),
    /// Admission uses all passes of the granted snapshot and the candidate
    /// at the start of the stage. Their union has no gaps in pass numbers.
    Through(u32),
}

impl Places {
    /// Keeps only the layout of the staves and measures that admission asked
    /// about. No score, event or media data is needed again.
    fn named_by<'a>(&self, names: impl Iterator<Item = &'a Named>) -> Self {
        let mut places = Self::default();
        for named in names {
            match named {
                Named::Cells {
                    voices, measures, ..
                } => {
                    for voice in voices {
                        places.keep_staff(self, voice.staff());
                    }
                    for &measure in measures {
                        places.keep_measure(self, measure);
                    }
                }
                Named::Fact(_, Dependency::Cell { voice, measure }) => {
                    places.keep_staff(self, voice.staff());
                    places.keep_measure(self, *measure);
                }
                Named::Fact(
                    _,
                    Dependency::Tie {
                        voice,
                        from_measure,
                        to_measure,
                    },
                ) => {
                    places.keep_staff(self, voice.staff());
                    places.keep_measure(self, *from_measure);
                    places.keep_measure(self, *to_measure);
                }
                Named::Fact(..) | Named::Source(_) => {}
            }
        }
        places
    }

    fn keep_staff(&mut self, from: &Self, staff: StaffId) {
        if let Some(&part) = from.parts.get(&staff) {
            self.parts.insert(staff, part);
        }
    }

    fn keep_measure(&mut self, from: &Self, measure: MeasureId) {
        if let Some(Sounding::Listed(passes)) = from.sounding.get(&measure) {
            self.sounding.entry(measure).or_insert_with(|| {
                let last = passes.iter().map(|pass| pass.pass()).max().unwrap_or(0);
                Sounding::Through(last)
            });
        }
    }
}

/// Where the staves of a snapshot belong and its measures sound, and what the
/// snapshot of a grant of work versions held.
pub(crate) struct Layout<'a> {
    places: Arc<Places>,
    held: Option<&'a Held>,
}

impl<'a> Layout<'a> {
    fn new<'b>(
        snapshots: impl IntoIterator<Item = &'b Project>,
        occurrences: impl Iterator<Item = Occurrence>,
        held: Option<&'a Held>,
    ) -> Self {
        let mut sounding: HashMap<MeasureId, Vec<Occurrence>> = HashMap::new();
        for occurrence in occurrences {
            sounding
                .entry(occurrence.measure())
                .or_default()
                .push(occurrence);
        }
        let staves = snapshots.into_iter().flat_map(parts_by_staff);
        let places = Places {
            parts: staves.map(|(staff, part)| (staff, part.id())).collect(),
            sounding: sounding
                .into_iter()
                .map(|(measure, passes)| (measure, Sounding::Listed(passes)))
                .collect(),
        };
        Self {
            places: Arc::new(places),
            held,
        }
    }

    /// Whether a fact is about a staff, a part or a measure that the granted
    /// snapshot does not have. In a version only its holder can have added
    /// it, so it hides nothing.
    fn adds(&self, fact: Dependency) -> bool {
        let Some(held) = self.held else {
            return false;
        };
        match fact {
            Dependency::Cell { voice, measure } => {
                !held.staves.contains(&voice.staff()) || !held.measures.contains_key(&measure)
            }
            Dependency::StaffMarkings(staff) => !held.staves.contains(&staff),
            Dependency::Instrument(part) => !held.parts.contains(&part),
            Dependency::Tie { .. }
            | Dependency::Tempo
            | Dependency::Form
            | Dependency::Track(_)
            | Dependency::Grid
            | Dependency::PartStructure(_)
            | Dependency::ScoreStructure
            | Dependency::SongMetadata
            | Dependency::SectionLabels
            | Dependency::Document => false,
        }
    }

    /// Whether the granted snapshot has the measure and never plays it.
    fn silent(&self, measure: MeasureId) -> bool {
        let passes = self.held.and_then(|held| held.measures.get(&measure));
        passes.is_some_and(Vec::is_empty)
    }
}

/// Some targets, indexed once.
///
/// The occurrence targets of one part combine: together they cover what one
/// target listing all their occurrences would cover.
#[derive(Clone, Debug)]
struct Scope {
    measures: HashSet<(PartId, MeasureId)>,
    occurrences: HashSet<(PartId, Occurrence)>,
    instruments: HashSet<PartId>,
    staff_markings: HashSet<StaffId>,
    grid: bool,
    score_structure: bool,
    tempo: bool,
    form: bool,
    tracks: HashSet<TrackId>,
}

impl Scope {
    fn new(targets: &[Target]) -> Self {
        let mut scope = Self {
            measures: HashSet::new(),
            occurrences: HashSet::new(),
            instruments: HashSet::new(),
            staff_markings: HashSet::new(),
            grid: false,
            score_structure: false,
            tempo: false,
            form: false,
            tracks: HashSet::new(),
        };
        for target in targets {
            match target {
                Target::Measures { part, measures } => scope
                    .measures
                    .extend(measures.iter().map(|&measure| (*part, measure))),
                Target::Occurrences { part, occurrences } => scope
                    .occurrences
                    .extend(occurrences.iter().map(|&occurrence| (*part, occurrence))),
                Target::Instrument(part) => {
                    scope.instruments.insert(*part);
                }
                Target::StaffMarkings(staff) => {
                    scope.staff_markings.insert(*staff);
                }
                Target::Grid => scope.grid = true,
                Target::ScoreStructure => scope.score_structure = true,
                Target::Tempo => scope.tempo = true,
                Target::Form => scope.form = true,
                Target::Track(track) => {
                    scope.tracks.insert(*track);
                }
            }
        }
        scope
    }

    /// A cell is covered by a measure target of its part, or when its measure
    /// sounds and the scope holds every occurrence of it for that part. A tie
    /// requires both of its measures.
    fn covers(&self, layout: &Layout<'_>, fact: Dependency) -> bool {
        match fact {
            Dependency::Cell { voice, measure } => {
                self.covers_measure(layout, voice.staff(), measure)
            }
            Dependency::Tie {
                voice,
                from_measure,
                to_measure,
            } => {
                self.covers_measure(layout, voice.staff(), from_measure)
                    && self.covers_measure(layout, voice.staff(), to_measure)
            }
            Dependency::StaffMarkings(staff) => self.staff_markings.contains(&staff),
            Dependency::Tempo => self.tempo,
            Dependency::Form => self.form,
            Dependency::Track(track) => self.tracks.contains(&track),
            Dependency::Instrument(part) => self.instruments.contains(&part),
            Dependency::Grid => self.grid,
            Dependency::PartStructure(_) | Dependency::ScoreStructure => self.score_structure,
            Dependency::SongMetadata | Dependency::SectionLabels | Dependency::Document => false,
        }
    }

    fn covers_measure(&self, layout: &Layout<'_>, staff: StaffId, measure: MeasureId) -> bool {
        let Some(&part) = layout.places.parts.get(&staff) else {
            return false;
        };
        let by_measure = self.measures.contains(&(part, measure));
        // An occurrence target never covers a measure that does not sound, or
        // that did not when a grant of work versions was issued.
        let covered = |occurrence| self.occurrences.contains(&(part, occurrence));
        let all_passes = |sounding: &Sounding| match sounding {
            Sounding::Listed(passes) => passes.iter().copied().all(covered),
            Sounding::Through(last) => {
                (1..=*last).all(|pass| Occurrence::new(measure, pass).is_ok_and(covered))
            }
        };
        let sounding = layout.places.sounding.get(&measure);
        let by_occurrence = !layout.silent(measure) && sounding.is_some_and(all_passes);
        by_measure || by_occurrence
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProjectId, Timeline};

    #[test]
    fn score_capacity_validation_in_a_selection_has_no_authorized_stage_basis() {
        let project = Project::new(
            ProjectId::new(1).unwrap(),
            Timeline::new([crate::Measure::with_time_signature(
                MeasureId::new(1).unwrap(),
                crate::TimeSignature::COMMON_TIME,
            )])
            .unwrap(),
            None,
        )
        .unwrap();
        let held = Grant::of_work(
            project.clone(),
            &WorkScope {
                read: vec![Target::Grid, Target::ScoreStructure],
                edit: vec![],
            },
        );
        let invalid = CommandError::Invalid(StructureError::TooManyTies);
        assert!(held.may_tell(&project, Some(&[]), &invalid));
        assert!(!held.may_tell(&project, None, &invalid));
    }
}
