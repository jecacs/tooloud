//! Reviewable proposals: isolated candidates that the trusted caller approves
//! once.
//!
//! A proposal is a batch of commands that the
//! [`CommandService`] applied to its current snapshot
//! with the same draft, rules and validation as a manual edit, without
//! publishing the result. The [`Proposal`] keeps the exact commands, the base
//! revision, the candidate, its musical diff and diagnostics, the identities
//! it reserved for new entities and the facts it read and would write. The
//! reserved identities come from the project's one identity record and stay
//! retired whatever happens to the proposal.
//!
//! **Dependencies.** The service derives what a batch read and wrote; a client
//! never supplies them. A batch reads every voice and measure its commands
//! touched, also while empty, every other voice of the same part in those
//! measures, because two notes of one instrument may share a string, the
//! part's instrument, the measure grid and the form, which places the
//! occurrences its review shows. A tempo change reads the tempo map and the
//! form, and a clip that is added or split also reads its track, because its
//! review shows where it sounds against the written music. Unlinking a clip
//! reads its track only. A change of form
//! reads the whole document, since it moves every later occurrence. A batch
//! writes the voices and measures whose music changed and the tempo map, the
//! form or the tracks it changed. Each fact has a version: the revision of the last
//! transaction of the session that wrote it. Edits, approvals, Undo and Redo
//! all advance the versions of what they write, so a version never returns to
//! an earlier value, even when Undo restores identical music. A proposal stays
//! fresh while every fact it read keeps the version it had at the base. A
//! [`Dependency::Document`] read has the current revision as its version, so a
//! proposal whose facts the service cannot name requires an unchanged
//! revision.
//!
//! **Review and approval.** Only the holder of the service, the trusted
//! caller, records a review and approves. A review says what the musician
//! inspected: the score alone, or an audition of the sound, which also binds
//! the revision it was heard at and the sound state outside the project. An
//! audition is possible only while the proposal's base is the current
//! revision, because only then is the candidate it renders what an approval
//! publishes. Review, proposal and grant identities are not capabilities: the
//! boundary is who holds the service, so an adapter never receives one. An
//! approval publishes the reviewed change at most once. When unrelated work
//! was published since the base, it applies only what was reviewed to the
//! current snapshot: the voices and measures, the tempo map and the clips of
//! the tracks the proposal changed, never the old full candidate.
//!
//! **Delegates.** An adapter for an agent receives a [`Delegate`] bound to a
//! grant. It can propose and discard within the grant's targets and do nothing
//! else. After the project and session, the grant is checked before every
//! other step of a request, also before a retry is answered from its receipt.
//! Each caller has its own operation identities, and a delegate cannot tell a
//! proposal of another caller from a missing one. A retry of the trusted
//! caller is answered from its receipt even after the grant of the proposal
//! it approved was revoked: the approval happened.
//!
//! Previews of single edits, such as `Project::propose_fret_edit`, compute a
//! replacement note and keep nothing. A proposal here is kept by the service
//! with its candidate and facts until it is approved or discarded.

use std::collections::{HashMap, HashSet};

use crate::draft::Cell;
use crate::project::derive_description;
use crate::score::NoteInContext;
use crate::{
    Command, CommandError, CommandResult, CommandService, Diagnostic, Event, EventId, GraceEvent,
    GraceEventId, GrantId, MeasureId, Note, NoteDescription, NoteId, Occurrence, Part, PartId,
    PerformancePosition, PlacementChange, Playability, Project, ProposalId, Receipt, RegionSpan,
    Request, Revision, Staff, StaffId, Timeline, TrackId, TransactionId, Voice, VoiceSlot,
};

/// A fact of the project that a proposal reads or writes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Dependency {
    /// The ordinary and grace events of one voice within one measure, also
    /// while the voice is empty there.
    Cell {
        /// The voice.
        voice: VoiceSlot,
        /// The measure.
        measure: MeasureId,
    },
    /// Clefs, written key signatures and dynamics of one staff.
    StaffMarkings(StaffId),
    /// Ties of one voice connecting `from_measure` to `to_measure` (equal for
    /// intra-measure ties, adjacent in the form for cross-bar ties).
    Tie {
        /// The voice holding both tied notes.
        voice: VoiceSlot,
        /// The measure of the source note.
        from_measure: MeasureId,
        /// The measure of the destination note.
        to_measure: MeasureId,
    },
    /// The instrument of a part: its tuning, highest fret, capo, written
    /// transposition or percussion kit MIDI mappings.
    Instrument(PartId),
    /// The measure grid: measure order, lengths, meters, pickups, repeat
    /// markers and authored bar-relative tempo marks.
    Grid,
    /// The order in which the measures play, which places every occurrence.
    Form,
    /// The tempo map, which times every position.
    Tempo,
    /// The clips of an audio track.
    Track(TrackId),
    /// Adding or deleting staves or voices within one part.
    ///
    /// Writing this fact also advances [`Dependency::Instrument`] for the
    /// same part so open proposals touching that part's cells or markings go
    /// stale (and stay stale after Undo) while disjoint parts stay fresh.
    PartStructure(PartId),
    /// Adding or deleting parts or staves/voices of the score.
    ScoreStructure,
    /// The whole document. Every published transaction changes it, so a
    /// proposal that reads it requires an unchanged revision.
    Document,
}

/// What the musician inspected before the approval of a proposal.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Evidence {
    /// The score of the candidate: its notes, rhythm, fingering and
    /// diagnostics. It stays valid while the proposal is fresh.
    ScoreOnly,
    /// The sound of the candidate, heard against the current project and the
    /// current sound state outside it, such as the mix and plugin settings.
    /// It needs the proposal's base to be the current revision, because only
    /// then is the candidate what an approval publishes. Any later
    /// transaction or recorded sound change makes it stale, even when the
    /// proposal itself stays fresh.
    Audition,
}

/// Where a [`Delegate`] may propose changes.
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
    /// change to a measure only when the measure sounds and the grant lists
    /// every occurrence it sounds in, before and after the change: a one-pass
    /// grant cannot change a note both passes share, and no occurrence grant
    /// covers a measure the form never plays.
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
    /// Structural score edits: adding or deleting parts, staves or voices.
    ScoreStructure,
}

/// One note before and after a proposal, as notation, tablature and playback
/// would show it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NoteChange {
    /// The note in the base snapshot, or `None` for a new note.
    pub before: Option<NoteDescription>,
    /// The note in the candidate, or `None` for a deleted note.
    pub after: Option<NoteDescription>,
}

/// One event of a voice before and after a proposal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventChange {
    /// The voice that holds the event.
    pub voice: VoiceSlot,
    /// The event in the base snapshot, or `None` for a new event.
    pub before: Option<Event>,
    /// The event in the candidate, or `None` for a deleted event.
    pub after: Option<Event>,
}

/// One grace event of a voice before and after a proposal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GraceEventChange {
    /// The voice that holds the grace event.
    pub voice: VoiceSlot,
    /// The grace event in the base snapshot, or `None` for a new grace event.
    pub before: Option<GraceEvent>,
    /// The grace event in the candidate, or `None` for a deleted grace event.
    pub after: Option<GraceEvent>,
}

/// An isolated candidate that a batch would produce, kept for review.
///
/// Nothing in a proposal changes after it is built. The candidate shares
/// every untouched branch with the base snapshot.
#[derive(Clone, Debug)]
pub struct Proposal {
    id: ProposalId,
    base: Revision,
    commands: Vec<Command>,
    playability: Playability,
    grant: Option<GrantId>,
    candidate: Option<Project>,
    results: Vec<CommandResult>,
    region: Vec<RegionSpan>,
    placement: Vec<PlacementChange>,
    occurrences: Vec<Occurrence>,
    events: Vec<EventChange>,
    grace_events: Vec<GraceEventChange>,
    notes: Vec<NoteChange>,
    diagnostics: Vec<Diagnostic>,
    reads: Vec<Dependency>,
    writes: Vec<Dependency>,
}

impl Proposal {
    /// The most voice bars a batch records one by one as the cells it read.
    ///
    /// A batch reads every voice and measure it touches and the other voices
    /// of the same parts in those measures. A batch past this budget, such as
    /// a copy across many voices and bars, reads the whole
    /// [`Dependency::Document`] instead, so it goes stale on any later change
    /// and never lists millions of cells. What it writes is still listed cell
    /// by cell, so grants and reviews see every change. 65,536 cells take a
    /// few megabytes.
    pub const MAX_CELL_READS: usize = 65_536;

    /// Returns the identity of the proposal.
    pub fn id(&self) -> ProposalId {
        self.id
    }

    /// Returns the revision the proposal was built on.
    pub fn base(&self) -> Revision {
        self.base
    }

    /// Returns the exact commands of the proposal.
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// Returns what the proposal promises about the notes it touches.
    pub fn playability(&self) -> Playability {
        self.playability
    }

    /// Returns the grant under which a delegate proposed it, or `None` for a
    /// proposal of the trusted caller.
    pub fn grant(&self) -> Option<GrantId> {
        self.grant
    }

    /// Returns the candidate while the proposal is open: the base snapshot
    /// with the change applied, carrying the base revision. An approval at
    /// the base publishes it at a new revision. After approval or discard the
    /// service releases it, and this returns `None`.
    pub fn candidate(&self) -> Option<&Project> {
        self.candidate.as_ref()
    }

    /// Returns what each command did, with the identities reserved for new
    /// events and notes. An approval keeps exactly these identities.
    pub fn results(&self) -> &[CommandResult] {
        &self.results
    }

    /// Returns the spans whose music would change, in the order the batch
    /// first touched them, then any it changed after the budget of recorded
    /// cells in score order and grid order (see [`RegionSpan`]).
    pub fn region(&self) -> &[RegionSpan] {
        &self.region
    }

    /// Returns what would change in the timing and the clips.
    pub fn placement(&self) -> &[PlacementChange] {
        &self.placement
    }

    /// Returns every occurrence in which a changed written measure sounds,
    /// in performance order. A change to a repeated measure shows each pass
    /// it reaches, so its review covers all of them.
    pub fn occurrences(&self) -> &[Occurrence] {
        &self.occurrences
    }

    /// Returns every event that would be added, deleted or changed, by span
    /// in region order and by onset within a span.
    pub fn events(&self) -> &[EventChange] {
        &self.events
    }

    /// Returns every grace event that would be added, deleted or changed, by
    /// span in region order and by `(offset, sequence)` within a span.
    pub fn grace_events(&self) -> &[GraceEventChange] {
        &self.grace_events
    }

    /// Returns every note that would be added, deleted or changed, in the
    /// order of [`Proposal::events`]. A note of an event whose written value
    /// changes counts as changed.
    pub fn notes(&self) -> &[NoteChange] {
        &self.notes
    }

    /// Returns the playability diagnostics of the candidate that involve a
    /// note the proposal creates or changes.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Returns the facts the proposal read, which must keep their versions
    /// until approval.
    pub fn reads(&self) -> &[Dependency] {
        &self.reads
    }

    /// Returns the facts the approval would write.
    pub fn writes(&self) -> &[Dependency] {
        &self.writes
    }
}

/// A proposal as the service keeps it.
#[derive(Debug)]
pub(crate) struct Pending {
    pub(crate) proposal: Proposal,
    /// The version of each fact read, at the base.
    pub(crate) versions: Vec<Revision>,
    /// The notes the proposal creates or changes.
    pub(crate) touched: HashSet<NoteId>,
    /// The notes it creates.
    pub(crate) created: HashSet<NoteId>,
    /// The commands behind each note, as for a refused batch.
    pub(crate) contributors: HashMap<NoteId, Vec<usize>>,
    pub(crate) state: State,
}

/// Where a proposal stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum State {
    Open,
    Discarded,
    /// Approved, with the transaction it published, or `None` when its
    /// approval changed nothing.
    Consumed(Option<TransactionId>),
}

impl Pending {
    /// Releases the candidate of a proposal that can no longer be approved.
    /// Its diff, results and facts stay for inspection.
    pub(crate) fn release(&mut self) {
        self.proposal.candidate = None;
    }

    /// Builds the record of a new proposal from a checked batch.
    pub(crate) fn new(built: Built, versions: &Versions, base: &Project) -> Self {
        let reads = reads_of(base, &built.touched_cells, &built.reads);
        let writes = built.writes;
        let occurrences = occurrences_of(base.timeline(), built.candidate.timeline(), &writes);
        let current = base.revision();
        let (events, grace_events, notes) = diff(base, &built.candidate, &built.region);
        Self {
            versions: reads
                .iter()
                .map(|&fact| versions.version(fact, current))
                .collect(),
            proposal: Proposal {
                id: built.id,
                base: current,
                commands: built.commands,
                playability: built.playability,
                grant: built.grant,
                candidate: Some(built.candidate),
                results: built.results,
                region: built.region,
                placement: built.placement,
                occurrences,
                events,
                grace_events,
                notes,
                diagnostics: built.diagnostics,
                reads,
                writes,
            },
            touched: built.touched,
            created: built.created,
            contributors: built.contributors,
            state: State::Open,
        }
    }

    /// Returns the facts read whose versions changed since the base, in the
    /// order they were read.
    pub(crate) fn changed(&self, versions: &Versions, current: Revision) -> Vec<Dependency> {
        self.proposal
            .reads
            .iter()
            .zip(&self.versions)
            .filter(|&(&fact, &seen)| versions.version(fact, current) != seen)
            .map(|(&fact, _)| fact)
            .collect()
    }
}

#[cfg(test)]
impl Pending {
    /// Makes the proposal depend on the whole document, as one whose facts
    /// the service could not name would.
    pub(crate) fn depend_on_document(&mut self, current: Revision) {
        self.proposal.reads = vec![Dependency::Document];
        self.versions = vec![current];
    }
}

/// A batch checked for a proposal, with everything its record keeps.
pub(crate) struct Built {
    pub(crate) id: ProposalId,
    pub(crate) commands: Vec<Command>,
    pub(crate) playability: Playability,
    pub(crate) grant: Option<GrantId>,
    /// The validated candidate, at the base revision. The base itself when
    /// the music would not change.
    pub(crate) candidate: Project,
    pub(crate) results: Vec<CommandResult>,
    pub(crate) region: Vec<RegionSpan>,
    pub(crate) placement: Vec<PlacementChange>,
    pub(crate) reads: Vec<Dependency>,
    pub(crate) writes: Vec<Dependency>,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) touched: HashSet<NoteId>,
    pub(crate) touched_cells: Vec<Cell>,
    pub(crate) created: HashSet<NoteId>,
    pub(crate) contributors: HashMap<NoteId, Vec<usize>>,
}

/// A review recorded by the trusted caller.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Review {
    pub(crate) proposal: ProposalId,
    pub(crate) heard: Heard,
    /// Revoked by the trusted caller or replaced by a later review of the
    /// same proposal.
    pub(crate) revoked: bool,
}

/// What a review covered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Heard {
    ScoreOnly,
    /// An audition at a revision. `current` turns false when the trusted
    /// caller records a change of sound outside the project.
    Audition {
        revision: Revision,
        current: bool,
    },
}

/// A grant of the trusted caller.
///
/// The targets are indexed once, when the grant is issued. The occurrence
/// targets of one part combine: together they cover what one target listing
/// all their occurrences would cover. Grants never combine with each other.
#[derive(Clone, Debug)]
pub(crate) struct Grant {
    measures: HashSet<(PartId, MeasureId)>,
    occurrences: HashSet<(PartId, Occurrence)>,
    instruments: HashSet<PartId>,
    staff_markings: HashSet<StaffId>,
    grid: bool,
    score_structure: bool,
    tempo: bool,
    form: bool,
    tracks: HashSet<TrackId>,
    pub(crate) revoked: bool,
}

impl Grant {
    /// Indexes the targets of a new grant.
    pub(crate) fn new(targets: &[Target]) -> Self {
        let mut grant = Self {
            measures: HashSet::new(),
            occurrences: HashSet::new(),
            instruments: HashSet::new(),
            staff_markings: HashSet::new(),
            grid: false,
            score_structure: false,
            tempo: false,
            form: false,
            tracks: HashSet::new(),
            revoked: false,
        };
        for target in targets {
            match target {
                Target::Measures { part, measures } => grant
                    .measures
                    .extend(measures.iter().map(|&measure| (*part, measure))),
                Target::Occurrences { part, occurrences } => grant
                    .occurrences
                    .extend(occurrences.iter().map(|&occurrence| (*part, occurrence))),
                Target::Instrument(part) => {
                    grant.instruments.insert(*part);
                }
                Target::StaffMarkings(staff) => {
                    grant.staff_markings.insert(*staff);
                }
                Target::Grid => grant.grid = true,
                Target::ScoreStructure => grant.score_structure = true,
                Target::Tempo => grant.tempo = true,
                Target::Form => grant.form = true,
                Target::Track(track) => {
                    grant.tracks.insert(*track);
                }
            }
        }
        grant
    }

    fn covers_measure(
        &self,
        part: PartId,
        measure: MeasureId,
        reached: &HashMap<MeasureId, Vec<Occurrence>>,
    ) -> bool {
        let by_measure = self.measures.contains(&(part, measure));
        // An occurrence target never covers a measure that does not sound.
        let by_occurrence = reached.get(&measure).is_some_and(|reached| {
            reached
                .iter()
                .all(|&occurrence| self.occurrences.contains(&(part, occurrence)))
        });
        by_measure || by_occurrence
    }

    /// Returns the first write the grant does not cover, if any.
    ///
    /// A written cell is covered by a measure target of its part, or when
    /// its measure sounds in `sounding`, the occurrences before and after the
    /// change, and the grant holds every one of them for that part. A written
    /// tie requires coverage of both endpoint measures (and all their sounding
    /// occurrences). The proposal and its approval share this check.
    pub(crate) fn uncovered(
        &self,
        snapshot: &Project,
        sounding: &[Occurrence],
        writes: &[Dependency],
    ) -> Option<Dependency> {
        let parts = parts_by_staff(snapshot);
        let mut reached: HashMap<MeasureId, Vec<Occurrence>> = HashMap::new();
        for &occurrence in sounding {
            reached
                .entry(occurrence.measure())
                .or_default()
                .push(occurrence);
        }
        writes.iter().copied().find(|&fact| match fact {
            Dependency::Cell { voice, measure } => {
                let Some(part) = parts.get(&voice.staff()).map(|part| part.id()) else {
                    return true;
                };
                !self.covers_measure(part, measure, &reached)
            }
            Dependency::Tie {
                voice,
                from_measure,
                to_measure,
            } => {
                let Some(part) = parts.get(&voice.staff()).map(|part| part.id()) else {
                    return true;
                };
                !(self.covers_measure(part, from_measure, &reached)
                    && self.covers_measure(part, to_measure, &reached))
            }
            Dependency::StaffMarkings(staff) => !self.staff_markings.contains(&staff),
            Dependency::Tempo => !self.tempo,
            Dependency::Form => !self.form,
            Dependency::Track(track) => !self.tracks.contains(&track),
            Dependency::Instrument(part) => !self.instruments.contains(&part),
            Dependency::Grid => !self.grid,
            Dependency::PartStructure(_) | Dependency::ScoreStructure => !self.score_structure,
            Dependency::Document => true,
        })
    }
}

/// The versions of the facts the session has written.
#[derive(Debug)]
pub(crate) struct Versions {
    written: HashMap<Dependency, Revision>,
    /// The revision the session opened at: the version of every fact it has
    /// not written.
    opened: Revision,
}

impl Versions {
    pub(crate) fn new(opened: Revision) -> Self {
        Self {
            written: HashMap::new(),
            opened,
        }
    }

    /// Returns the version of a fact at the current revision.
    pub(crate) fn version(&self, fact: Dependency, current: Revision) -> Revision {
        match fact {
            Dependency::Document => current,
            _ => self.written.get(&fact).copied().unwrap_or(self.opened),
        }
    }

    /// Records that a transaction published at `revision` wrote the facts.
    ///
    /// Writing a tie also bumps both endpoint cells so open proposals reading
    /// notes at either end become stale (and stay stale after Undo). Writing
    /// a part's staff/voice skeleton also bumps [`Dependency::Instrument`] for
    /// that part so open cell, tie and marking proposals on that part become
    /// stale (and stay stale after Undo) while disjoint parts stay fresh.
    pub(crate) fn record(&mut self, writes: &[Dependency], revision: Revision) {
        for &fact in writes {
            self.written.insert(fact, revision);
            match fact {
                Dependency::Tie {
                    voice,
                    from_measure,
                    to_measure,
                } => {
                    self.written.insert(
                        Dependency::Cell {
                            voice,
                            measure: from_measure,
                        },
                        revision,
                    );
                    self.written.insert(
                        Dependency::Cell {
                            voice,
                            measure: to_measure,
                        },
                        revision,
                    );
                }
                Dependency::PartStructure(part) => {
                    self.written.insert(Dependency::Instrument(part), revision);
                }
                _ => {}
            }
        }
    }
}

/// Derives the facts a batch read from the cells its commands touched: those
/// cells and every other voice of the same part in the same measures, the
/// staff's contextual markings, the part's instrument, the measure grid and
/// the form.
pub(crate) fn reads_of(
    snapshot: &Project,
    touched: &[Cell],
    others: &[Dependency],
) -> Vec<Dependency> {
    let mut reads = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |fact: Dependency| {
        if seen.insert(fact) {
            reads.push(fact);
        }
    };
    let parts = parts_by_staff(snapshot);
    let voices = |part: &Part| -> usize { part.staves().iter().map(|s| s.voices().len()).sum() };
    // Count the cells the reads would list before listing any: every voice
    // of a touched cell's part in its measure, each part and measure once.
    // Past the budget the whole document stands in for them.
    let mut counted = HashSet::new();
    let listed = touched.iter().fold(0_usize, |sum, &(slot, measure)| {
        match parts.get(&slot.staff()) {
            Some(part) if counted.insert((part.id(), measure)) => sum.saturating_add(voices(part)),
            Some(_) => sum,
            None => sum.saturating_add(1),
        }
    });
    if listed > Proposal::MAX_CELL_READS {
        add(Dependency::Document);
        for &fact in others {
            add(fact);
        }
        return reads;
    }
    for &(slot, measure) in touched {
        add(Dependency::Cell {
            voice: slot,
            measure,
        });
    }
    let mut expanded = HashSet::new();
    for &(slot, measure) in touched {
        let Some(part) = parts.get(&slot.staff()) else {
            // The service cannot name what this cell depends on.
            add(Dependency::Document);
            continue;
        };
        if expanded.insert((part.id(), measure)) {
            for staff in part.staves() {
                for voice in staff.voices() {
                    add(Dependency::Cell {
                        voice: VoiceSlot::new(staff.id(), voice.number()),
                        measure,
                    });
                }
            }
        }
        add(Dependency::StaffMarkings(slot.staff()));
        add(Dependency::Instrument(part.id()));
    }
    if !touched.is_empty() {
        // The measures fix where an event fits, and the form where it sounds.
        add(Dependency::Grid);
        add(Dependency::Form);
    }
    for &fact in others {
        add(fact);
    }
    reads
}

/// Maps every staff of a snapshot to the part that holds it.
fn parts_by_staff(snapshot: &Project) -> HashMap<StaffId, &Part> {
    snapshot
        .score()
        .map_or(&[][..], |score| score.parts())
        .iter()
        .flat_map(|part| part.staves().iter().map(move |staff| (staff.id(), part)))
        .collect()
}

/// Returns the facts a change writes: the voice and measure of each span,
/// then the tempo map, the form and each track whose clips changed, then the
/// other `facts` the batch wrote, each fact once.
pub(crate) fn writes_of(
    region: &[RegionSpan],
    placement: &[PlacementChange],
    facts: impl IntoIterator<Item = Dependency>,
) -> Vec<Dependency> {
    let cells = region.iter().map(|span| Dependency::Cell {
        voice: span.voice,
        measure: span.measure,
    });
    let placed = placement.iter().map(|change| match *change {
        PlacementChange::Tempo { .. } => Dependency::Tempo,
        PlacementChange::Form => Dependency::Form,
        PlacementChange::Clip { track, .. } => Dependency::Track(track),
    });
    // Each fact once, in the order first written, without a search of the
    // list per fact.
    let mut listed = HashSet::new();
    cells
        .chain(placed)
        .chain(facts)
        .filter(|&fact| listed.insert(fact))
        .collect()
}

/// Returns every occurrence in which a measure that a change writes sounds,
/// before or after the change: those of the candidate in its performance
/// order, then any that only the base plays, in its order.
pub(crate) fn occurrences_of(
    base: &Timeline,
    candidate: &Timeline,
    writes: &[Dependency],
) -> Vec<Occurrence> {
    let mut measures: HashSet<MeasureId> = HashSet::new();
    for &fact in writes {
        match fact {
            Dependency::Cell { measure, .. } => {
                measures.insert(measure);
            }
            Dependency::Tie {
                from_measure,
                to_measure,
                ..
            } => {
                measures.insert(from_measure);
                measures.insert(to_measure);
            }
            _ => {}
        }
    }
    let in_order = |timeline: &Timeline| {
        let mut found: Vec<(PerformancePosition, Occurrence)> = measures
            .iter()
            .flat_map(|&measure| timeline.occurrences_of(measure))
            .map(|(occurrence, start)| (start, occurrence))
            .collect();
        // Every occurrence of one timeline starts at its own position.
        found.sort_unstable_by_key(|&(start, _)| start);
        found.into_iter().map(|(_, occurrence)| occurrence)
    };
    let mut occurrences: Vec<Occurrence> = in_order(candidate).collect();
    let after: HashSet<Occurrence> = occurrences.iter().copied().collect();
    occurrences.extend(in_order(base).filter(|occurrence| !after.contains(occurrence)));
    occurrences
}

/// Returns the cells of a change, for a transplant.
pub(crate) fn cells_of(region: &[RegionSpan]) -> Vec<Cell> {
    region
        .iter()
        .map(|span| (span.voice, span.measure))
        .collect()
}

/// Compares the base and the candidate in the changed spans, by event, grace
/// event and note.
///
/// Separate measure maps are built for `base` and `candidate`, so measure
/// insertions or deletions never corrupt cell lookup.
fn diff(
    base: &Project,
    candidate: &Project,
    region: &[RegionSpan],
) -> (Vec<EventChange>, Vec<GraceEventChange>, Vec<NoteChange>) {
    let base_measures: HashMap<MeasureId, usize> = base
        .timeline()
        .measures()
        .iter()
        .enumerate()
        .map(|(index, measure)| (measure.id(), index))
        .collect();
    let candidate_measures: HashMap<MeasureId, usize> = candidate
        .timeline()
        .measures()
        .iter()
        .enumerate()
        .map(|(index, measure)| (measure.id(), index))
        .collect();
    let mut events = Vec::new();
    let mut grace_events = Vec::new();
    let mut notes = Vec::new();
    for span in region {
        let before = in_cell(base, span, &base_measures);
        let after = in_cell(candidate, span, &candidate_measures);
        let old_events = before.as_ref().map_or(&[][..], |cell| cell.events);
        let new_events = after.as_ref().map_or(&[][..], |cell| cell.events);
        let mut remaining: HashMap<EventId, &Event> =
            old_events.iter().map(|event| (event.id(), event)).collect();
        let mut changes: Vec<(Option<&Event>, Option<&Event>)> = Vec::new();
        for event in new_events {
            match remaining.remove(&event.id()) {
                Some(old) if old == event => {}
                old => changes.push((old, Some(event))),
            }
        }
        changes.extend(
            old_events
                .iter()
                .filter(|event| remaining.contains_key(&event.id()))
                .map(|event| (Some(event), None)),
        );
        changes.sort_by_key(|(old, new)| new.or(*old).map(|event| event.position().offset()));
        for (old, new) in changes {
            events.push(EventChange {
                voice: span.voice,
                before: old.cloned(),
                after: new.cloned(),
            });
            let describe_old = |note| describe_in(before.as_ref()?, old?, note);
            let describe_new = |note| describe_in(after.as_ref()?, new?, note);
            let old_notes = old.map_or(&[][..], Event::notes);
            let new_notes = new.map_or(&[][..], Event::notes);
            let same_length = match (old, new) {
                (Some(old), Some(new)) => old.written_value() == new.written_value(),
                _ => false,
            };
            for note in new_notes {
                let earlier = old_notes.iter().find(|earlier| earlier.id() == note.id());
                match earlier {
                    Some(earlier) if same_length && earlier == note => {}
                    _ => notes.push(NoteChange {
                        before: earlier.and_then(describe_old),
                        after: describe_new(note),
                    }),
                }
            }
            for note in old_notes {
                if !new_notes.iter().any(|later| later.id() == note.id()) {
                    notes.push(NoteChange {
                        before: describe_old(note),
                        after: None,
                    });
                }
            }
        }

        // Diff grace events in this cell as well.
        let old_graces = before.as_ref().map_or(&[][..], |cell| cell.grace_events);
        let new_graces = after.as_ref().map_or(&[][..], |cell| cell.grace_events);
        let mut rem_graces: HashMap<GraceEventId, &GraceEvent> =
            old_graces.iter().map(|grace| (grace.id(), grace)).collect();
        let mut grace_changes: Vec<(Option<&GraceEvent>, Option<&GraceEvent>)> = Vec::new();
        for grace in new_graces {
            match rem_graces.remove(&grace.id()) {
                Some(old) if old == grace => {}
                old => grace_changes.push((old, Some(grace))),
            }
        }
        grace_changes.extend(
            old_graces
                .iter()
                .filter(|grace| rem_graces.contains_key(&grace.id()))
                .map(|grace| (Some(grace), None)),
        );
        grace_changes.sort_by_key(|(old, new)| {
            new.or(*old)
                .map(|grace| (grace.position().offset(), grace.sequence()))
        });
        for (old, new) in grace_changes {
            grace_events.push(GraceEventChange {
                voice: span.voice,
                before: old.cloned(),
                after: new.cloned(),
            });
        }
    }
    (events, grace_events, notes)
}

/// The events and grace events of one voice within one measure, with the part,
/// staff and voice that hold them.
struct InCell<'a> {
    part: &'a Part,
    staff: &'a Staff,
    voice: &'a Voice,
    events: &'a [Event],
    grace_events: &'a [GraceEvent],
}

/// Finds the events and grace events of a span's voice and measure.
fn in_cell<'a>(
    project: &'a Project,
    span: &RegionSpan,
    measures: &HashMap<MeasureId, usize>,
) -> Option<InCell<'a>> {
    let (part, staff) = project.score()?.parts().iter().find_map(|part| {
        part.staves()
            .iter()
            .find(|staff| staff.id() == span.voice.staff())
            .map(|staff| (part, staff))
    })?;
    let voice = staff.voice(span.voice.voice())?;
    let index = *measures.get(&span.measure)?;
    let key = |m: MeasureId| measures.get(&m).copied();
    let all = voice.events();
    let first = all.partition_point(|event| key(event.position().measure()) < Some(index));
    let last = all.partition_point(|event| key(event.position().measure()) <= Some(index));
    let all_graces = voice.grace_events();
    let g_first = all_graces.partition_point(|grace| key(grace.position().measure()) < Some(index));
    let g_last = all_graces.partition_point(|grace| key(grace.position().measure()) <= Some(index));
    Some(InCell {
        part,
        staff,
        voice,
        events: &all[first..last],
        grace_events: &all_graces[g_first..g_last],
    })
}

/// Describes a note of an event within its cell.
fn describe_in(cell: &InCell<'_>, event: &Event, note: &Note) -> Option<NoteDescription> {
    derive_description(&NoteInContext {
        part: cell.part,
        staff: cell.staff,
        voice: cell.voice,
        event,
        note,
    })
    .ok()
}

/// The service as an adapter for an agent sees it: bound to one grant, able
/// to propose and discard within it and nothing else.
///
/// A delegate borrows the service, so its requests take the same serialized
/// path as those of the trusted caller. After the project and session, the
/// grant is checked before a retry is answered from its receipt, so a revoked
/// grant stops even a retry.
/// A delegate cannot review, approve, edit, undo or redo: those requests are
/// refused with [`CommandError::Denied`].
///
/// **What a live delegate may read.** While its grant is live, a delegate
/// reads the current snapshot and revision, which it needs to propose, and
/// the proposals made under its own grant. Every read checks the grant
/// first, as a request does, so once the grant is revoked, or for an unknown
/// grant, no read returns project state. Revocation cannot retract a value
/// returned earlier, such as a cloned snapshot. These reads serve an adapter
/// in the same process, which the trusted caller hands the delegate to. They
/// are not a disclosure policy: an adapter for a remote caller decides what
/// it forwards, never a whole snapshot to a remote caller by default, and B1
/// adds purpose-specific reads and connection authorization. The debug form
/// shows the grant alone.
pub struct Delegate<'a> {
    pub(crate) service: &'a mut CommandService,
    pub(crate) grant: GrantId,
}

impl std::fmt::Debug for Delegate<'_> {
    /// Writes the grant alone, never the service it borrows.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Delegate")
            .field("grant", &self.grant)
            .finish_non_exhaustive()
    }
}

impl Delegate<'_> {
    /// Returns the grant the delegate acts under.
    pub fn grant(&self) -> GrantId {
        self.grant
    }

    /// Returns the current snapshot while the grant is live.
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::UnknownGrant`] or [`CommandError::GrantRevoked`].
    pub fn snapshot(&self) -> Result<&Project, CommandError> {
        self.service.live_grant(self.grant)?;
        Ok(self.service.snapshot())
    }

    /// Returns the current revision while the grant is live.
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::UnknownGrant`] or [`CommandError::GrantRevoked`].
    pub fn revision(&self) -> Result<Revision, CommandError> {
        self.service.live_grant(self.grant)?;
        Ok(self.service.revision())
    }

    /// Returns a proposal made under the delegate's grant while the grant is
    /// live.
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::UnknownGrant`] or [`CommandError::GrantRevoked`]
    /// first, then [`CommandError::UnknownProposal`] for a proposal of another
    /// caller, as for a missing one.
    pub fn proposal(&self, id: ProposalId) -> Result<&Proposal, CommandError> {
        self.service.live_grant(self.grant)?;
        self.service
            .proposal(id)
            .filter(|proposal| proposal.grant() == Some(self.grant))
            .ok_or(CommandError::UnknownProposal(id))
    }

    /// Submits a request under the grant: [`Action::Propose`] or
    /// [`Action::Discard`] of a proposal made under the same grant.
    ///
    /// [`Action::Propose`]: crate::Action::Propose
    /// [`Action::Discard`]: crate::Action::Discard
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::UnknownGrant`] or [`CommandError::GrantRevoked`]
    /// before any check after the project and session,
    /// [`CommandError::UnknownProposal`] for a proposal of another caller, as
    /// for a missing one, [`CommandError::Denied`] for any other action
    /// and [`CommandError::OutOfScope`] for a proposal that would write
    /// outside the grant, as well as every error of
    /// [`CommandService::submit`].
    pub fn submit(&mut self, request: Request) -> Result<Receipt, CommandError> {
        self.service.serve(Some(self.grant), request)
    }
}
