//! Bounded, immutable performance data derived from a committed score snapshot.

mod compile;

use librecompose_project_core::{
    ClipId, EventId, InstrumentAssignment, MeasureId, NoteId, Occurrence, OutputFrame, PartId,
    PercussionSoundId, PerformancePosition, PlaybackError, Project, ProjectId, Revision,
    SampleRate, SessionId, SourceId, SourceRange, StringNumber, TempoError, TempoMark,
    TimeSignature, TrackId, Unplaced, VoiceSlot,
};

/// Maximum written descriptions, performed note occurrences plus clips, and
/// dynamic or grace entries inspected by one preparation (each independently).
pub const MAX_INPUT_ENTRIES: usize = 65_536;
/// Maximum explicit sustain transitions in a preparation.
pub const MAX_SUSTAIN: usize = 65_536;
/// Maximum source comparisons allowed for core's linear lookup per clip.
pub const MAX_MEDIA_LOOKUPS: usize = 4_194_304;

/// Slot in the caller's two-destination configuration.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Slot {
    First,
    Second,
}

/// A destination slot and its zero-based channel.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Route {
    pub slot: Slot,
    pub channel: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PartRoute {
    pub part: PartId,
    pub route: Route,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceRoute {
    pub source: SourceId,
    pub slot: Slot,
}

/// Explicit sustain switch on the continuous performance axis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sustain {
    pub at: PerformancePosition,
    pub route: Route,
    pub on: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlacedSustain {
    pub change: Sustain,
    pub frame: OutputFrame,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PerformedId {
    pub note: NoteId,
    pub occurrence: Occurrence,
}

/// Identity of one written segment of a performed note.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Segment {
    pub id: PerformedId,
    pub event: EventId,
}

/// An attack and its exact sounding span after resolving ties and articulations.
/// A harmonic uses its performed key, Ghost uses its reduced dynamic and a
/// picked tremolo retains one attack per occurrence for local preview expansion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PerformedNote {
    pub part: PartId,
    pub voice: VoiceSlot,
    pub percussion: Option<PercussionSoundId>,
    pub route: Route,
    pub key: u8,
    /// An unpitched fretted stroke. The key still describes the original stop.
    pub dead: bool,
    pub velocity: u8,
    pub start: PerformancePosition,
    pub end: PerformancePosition,
    pub first_frame: OutputFrame,
    pub end_frame: OutputFrame,
    pub segments: Vec<Segment>,
    /// The physical string of the root attack, when fretted.
    pub string: Option<StringNumber>,
    /// Start of the actual extension beyond the original release.
    pub ring_start: Option<PerformancePosition>,
}

/// One prepared attack interval. Contributor indices refer to [`ScorePlan::notes`].
/// The first contributor supplies the velocity and the attack.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Hold {
    pub contributors: Vec<usize>,
    pub route: Route,
    pub key: u8,
    /// An unpitched fretted stroke with exactly one contributor and its original key.
    pub dead: bool,
    pub velocity: u8,
    pub start: PerformancePosition,
    pub end: PerformancePosition,
    pub first_frame: OutputFrame,
    pub end_frame: OutputFrame,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Instrument {
    pub binding: PartRoute,
    pub assignment: InstrumentAssignment,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlacedClip {
    pub track: TrackId,
    pub clip: ClipId,
    pub source: SourceId,
    pub slot: Slot,
    pub rate: SampleRate,
    pub source_frames: u64,
    pub range: SourceRange,
    pub start: OutputFrame,
    pub end: OutputFrame,
}

/// An exact tempo or occurrence anchor on the continuous performance axis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Context {
    pub at: PerformancePosition,
    pub frame: OutputFrame,
    pub occurrence: Occurrence,
    pub meter: Option<TimeSignature>,
    pub tempo: TempoMark,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Diagnostic {
    WrittenTemposIgnored(usize),
    RepeatMarksIgnored(usize),
    GraceRealizationUnsupported(usize),
    SuppressedAttack {
        attack: PerformedId,
        held_by: PerformedId,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Bound {
    WrittenNotes,
    NoteOccurrencesAndClips,
    MediaLookups,
    Dynamics,
    GraceEvents,
    Sustain,
    Routes,
    Contexts,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    Bound(Bound),
    Playback(PlaybackError),
    Unplaced(Unplaced),
    Time(TempoError),
    EmptyRange,
    NoteRange(PerformedId),
    Tie(PerformedId),
    UnmappedPercussion(PerformedId),
    MissingPart(PartId),
    DuplicatePart(PartId),
    UnusedPart(PartId),
    InvalidPartRoute(PartRoute),
    MissingSource(SourceId),
    DuplicateSource(SourceId),
    UnusedSource(SourceId),
    InvalidSustainRoute(Route),
    SustainRange(Sustain),
    SustainOrder(Sustain),
    MissingMeasure(MeasureId),
}

/// One full build for one project revision, session and output rate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScorePlan {
    project: ProjectId,
    revision: Revision,
    session: SessionId,
    rate: SampleRate,
    end: PerformancePosition,
    end_frame: OutputFrame,
    instruments: Vec<Instrument>,
    notes: Vec<PerformedNote>,
    holds: Vec<Hold>,
    clips: Vec<PlacedClip>,
    sustain: Vec<PlacedSustain>,
    contexts: Vec<Context>,
    diagnostics: Vec<Diagnostic>,
}

impl ScorePlan {
    pub fn compile(
        project: &Project,
        session: SessionId,
        rate: SampleRate,
        parts: &[PartRoute],
        sources: &[SourceRoute],
        sustain: &[Sustain],
    ) -> Result<Self, Error> {
        compile::compile(project, session, rate, parts, sources, sustain)
    }

    pub fn project(&self) -> ProjectId {
        self.project
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn session(&self) -> SessionId {
        self.session
    }

    pub fn rate(&self) -> SampleRate {
        self.rate
    }

    pub fn end(&self) -> PerformancePosition {
        self.end
    }

    pub fn end_frame(&self) -> OutputFrame {
        self.end_frame
    }

    pub fn instruments(&self) -> &[Instrument] {
        &self.instruments
    }

    pub fn notes(&self) -> &[PerformedNote] {
        &self.notes
    }

    pub fn holds(&self) -> &[Hold] {
        &self.holds
    }

    /// Projects holds for a consumer that needs some attacks to sound independently.
    ///
    /// The predicate receives the index in [`Self::notes`]. A selected attack
    /// keeps its own span and cannot extend or absorb a grouped hold. Other
    /// pitched attacks still group on strict overlap within their route and
    /// key. Dead strokes always remain independent. The plan's original
    /// holds and suppression diagnostics are unchanged.
    pub fn holds_with_independent_attacks(
        &self,
        mut independent: impl FnMut(usize) -> bool,
    ) -> Vec<Hold> {
        compile::holds(
            &self.notes,
            |index| !independent(index),
            |_| false,
            |_, _| {},
        )
    }

    /// Projects local preview holds with distinct plucks during another string's
    /// active Let ring extension. The ordinary MIDI holds remain unchanged.
    pub fn preview_holds(&self, independent: impl FnMut(usize) -> bool) -> Vec<Hold> {
        compile::preview_holds(&self.notes, independent)
    }

    pub fn clips(&self) -> &[PlacedClip] {
        &self.clips
    }

    pub fn sustain(&self) -> &[PlacedSustain] {
        &self.sustain
    }

    pub fn contexts(&self) -> &[Context] {
        &self.contexts
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
}
