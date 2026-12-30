//! The optional score of a project: parts, staves, voices, events and notes.
//!
//! The score is a tree of immutable values. A part owns its source staves, a
//! staff its voices, a voice its rhythmic events and an event its notes. A note
//! therefore cannot exist without its event, voice, staff and part, so these
//! parent references can never dangle. The one reference that leaves the tree,
//! the measure of each event, is checked against the timeline when a
//! [`Project`](crate::Project) is built.
//!
//! Every collection is a bounded `Arc` slice. Cloning any value of the tree is
//! cheap and shares its children, so a new snapshot can reuse unchanged
//! branches.
//!
//! Constructors here check only what a value can check on its own, including
//! collection size limits. Relations between values, such as a duplicate
//! identity, an instrument-note mismatch or an event that overflows its
//! measure, are checked when the project is built.

use std::fmt;
use std::num::NonZeroU8;
use std::sync::Arc;

use crate::media::bounded;
use crate::project::valid_single_line;
use crate::{
    EventId, Fingering, FrettedBend, FrettedTransition, GraceEventId, InstrumentAssignment,
    KeySignature, LocalOffset, MeasureId, MeasurePosition, NoteId, OrdinaryLength, PartId,
    PercussionSoundId, Rational, SpelledPitch, StaffId, StructureError, Transposition, ValueError,
    WrittenValue,
};

/// A musical clef attached to a staff.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Clef {
    /// Standard treble (G2) clef.
    Treble,
    /// Standard bass (F4) clef.
    Bass,
    /// Alto (C3) clef.
    Alto,
    /// Tenor (C4) clef.
    Tenor,
    /// Treble clef sounding one octave lower (standard guitar notation).
    TrebleOctaveDown,
    /// Bass clef sounding one octave lower (bass guitar / double bass).
    BassOctaveDown,
    /// Neutral / unpitched percussion clef.
    Percussion,
}

impl Clef {
    /// Returns whether this clef is the unpitched percussion clef.
    pub const fn is_percussion(self) -> bool {
        matches!(self, Self::Percussion)
    }
}

/// A clef setting or mid-score clef change on a staff.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ClefChange {
    position: MeasurePosition,
    clef: Clef,
}

impl ClefChange {
    /// Places `clef` starting at `position`.
    pub const fn new(position: MeasurePosition, clef: Clef) -> Self {
        Self { position, clef }
    }

    /// Returns the written position where this clef takes effect.
    pub const fn position(self) -> MeasurePosition {
        self.position
    }

    /// Returns the clef.
    pub const fn clef(self) -> Clef {
        self.clef
    }
}

/// A written key signature setting or mid-score key change on a staff.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct KeyChange {
    measure: MeasureId,
    written: KeySignature,
}

impl KeyChange {
    /// Sets `written` key signature starting at `measure`.
    pub const fn new(measure: MeasureId, written: KeySignature) -> Self {
        Self { measure, written }
    }

    /// Derives a staff's written key change from a `concert` key signature and
    /// the part's [`Transposition`].
    ///
    /// Returns [`ValueError::UnrepresentableTransposedKey`] if the transposed
    /// key exceeds seven sharps or flats.
    pub fn from_concert(
        measure: MeasureId,
        concert: KeySignature,
        transposition: Transposition,
    ) -> Result<Self, ValueError> {
        let written = transposition
            .written_key(concert)
            .ok_or(ValueError::UnrepresentableTransposedKey)?;
        Ok(Self { measure, written })
    }

    /// Returns the measure where this key signature takes effect.
    pub const fn measure(self) -> MeasureId {
        self.measure
    }

    /// Returns the written key signature shown on this staff.
    pub const fn written(self) -> KeySignature {
        self.written
    }
}

/// Standard musical dynamic levels.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Dynamic {
    /// Pianississimo (`ppp`).
    Ppp,
    /// Pianissimo (`pp`).
    Pp,
    /// Piano (`p`).
    P,
    /// Mezzo-piano (`mp`).
    Mp,
    /// Mezzo-forte (`mf`).
    Mf,
    /// Forte (`f`).
    F,
    /// Fortissimo (`ff`).
    Ff,
    /// Fortississimo (`fff`).
    Fff,
}

/// A dynamic marking attached to a written position on a staff, either
/// staff-wide (`voice == None`) or scoped to one voice (`voice == Some(v)`).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct DynamicMark {
    position: MeasurePosition,
    voice: Option<VoiceNumber>,
    dynamic: Dynamic,
}

impl DynamicMark {
    /// Creates a staff-wide dynamic marking at `position`.
    pub const fn staff(position: MeasurePosition, dynamic: Dynamic) -> Self {
        Self {
            position,
            voice: None,
            dynamic,
        }
    }

    /// Creates a voice-scoped dynamic marking at `position`.
    pub const fn voice(position: MeasurePosition, voice: VoiceNumber, dynamic: Dynamic) -> Self {
        Self {
            position,
            voice: Some(voice),
            dynamic,
        }
    }

    /// Creates a dynamic marking with explicit optional voice scope.
    pub const fn new(
        position: MeasurePosition,
        voice: Option<VoiceNumber>,
        dynamic: Dynamic,
    ) -> Self {
        Self {
            position,
            voice,
            dynamic,
        }
    }

    /// Returns the written position of this dynamic.
    pub const fn position(self) -> MeasurePosition {
        self.position
    }

    /// Returns the voice scope, or `None` for a staff-wide dynamic.
    pub const fn voice_scope(self) -> Option<VoiceNumber> {
        self.voice
    }

    /// Returns the dynamic level.
    pub const fn dynamic(self) -> Dynamic {
        self.dynamic
    }
}

/// The kind of a grace event.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GraceKind {
    /// Slashed grace note (acciaccatura).
    Acciaccatura,
    /// Unslashed grace note (appoggiatura).
    Appoggiatura,
}

/// A zero-metrical-duration grace event attached to a written
/// [`MeasurePosition`].
///
/// Grace events are stored separately from ordinary [`Event`]s so they never
/// violate ordinary positive-duration or overlap invariants. Multiple
/// consecutive grace events at the same position are ordered by `sequence`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GraceEvent {
    id: GraceEventId,
    position: MeasurePosition,
    sequence: u16,
    kind: GraceKind,
    written_value: WrittenValue,
    notes: Arc<[Note]>,
}

impl GraceEvent {
    /// Creates a grace event holding a single note.
    /// Project validation rejects a grace note carrying Let ring.
    pub fn new(
        id: GraceEventId,
        position: MeasurePosition,
        sequence: u16,
        kind: GraceKind,
        written_value: WrittenValue,
        note: Note,
    ) -> Result<Self, ValueError> {
        Ok(Self {
            id,
            position,
            sequence,
            kind,
            written_value,
            notes: Arc::from([note]),
        })
    }

    /// Creates a grace chord holding one or more notes (up to
    /// [`Event::MAX_NOTES`]).
    /// Project validation rejects a grace note carrying Let ring.
    pub fn chord(
        id: GraceEventId,
        position: MeasurePosition,
        sequence: u16,
        kind: GraceKind,
        written_value: WrittenValue,
        notes: impl IntoIterator<Item = Note>,
    ) -> Result<Self, ValueError> {
        let notes = bounded(notes, Event::MAX_NOTES).ok_or(ValueError::TooManyNotes)?;
        if notes.is_empty() {
            return Err(ValueError::EmptyChord);
        }
        Ok(Self {
            id,
            position,
            sequence,
            kind,
            written_value,
            notes,
        })
    }

    /// Returns the grace event identity.
    pub const fn id(&self) -> GraceEventId {
        self.id
    }

    /// Returns the written position this grace event attaches to.
    pub const fn position(&self) -> MeasurePosition {
        self.position
    }

    /// Returns the sequence order among grace events at the same position.
    pub const fn sequence(&self) -> u16 {
        self.sequence
    }

    /// Returns whether this grace event is an acciaccatura or appoggiatura.
    pub const fn kind(&self) -> GraceKind {
        self.kind
    }

    /// Returns the notated written value displayed for this grace event.
    pub const fn written_value(&self) -> WrittenValue {
        self.written_value
    }

    /// Returns the notes of this grace event in stored order.
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// Returns the same grace event with the note of the same identity
    /// replaced. Its identity, place, sequence, kind and written value stay.
    pub(crate) fn with_replaced_note(&self, note: Note) -> Self {
        Self {
            notes: replaced(&self.notes, note),
            ..self.clone()
        }
    }

    /// Returns the same grace event without `note`, or `None` if `note` was
    /// its sole note.
    pub(crate) fn without_note(&self, note: NoteId) -> Option<Self> {
        let remaining: Vec<Note> = self
            .notes
            .iter()
            .filter(|n| n.id() != note)
            .cloned()
            .collect();
        if remaining.is_empty() {
            None
        } else {
            Some(Self {
                notes: remaining.into(),
                ..self.clone()
            })
        }
    }

    /// Returns the same grace event with a different measure position and
    /// freshly minted identities.
    pub(crate) fn relocated(
        &self,
        id: GraceEventId,
        position: MeasurePosition,
        notes: Vec<Note>,
    ) -> Self {
        Self {
            id,
            position,
            sequence: self.sequence,
            kind: self.kind,
            written_value: self.written_value,
            notes: notes.into(),
        }
    }
}

/// An explicit rhythmic continuation relationship between two ordinary sounding
/// notes in the same voice.
///
/// One source note may participate in multiple outgoing ties into distinct
/// measures (for example into 1st and 2nd endings across repeats); the active
/// [`Timeline`](crate::Timeline) form resolves which continuation applies on
/// each pass without duplicating the source [`NoteId`].
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Tie {
    from: NoteId,
    to: NoteId,
}

impl Tie {
    /// Creates a tie from `from` into `to`.
    pub const fn new(from: NoteId, to: NoteId) -> Self {
        Self { from, to }
    }

    /// Returns the source note that starts or sustains the sound.
    pub const fn from(self) -> NoteId {
        self.from
    }

    /// Returns the destination note that continues the sound without a new
    /// attack.
    pub const fn to(self) -> NoteId {
        self.to
    }

    /// Checks the sounding compatibility of two endpoints before either is tied.
    pub(crate) fn check_tones(self, from: TieTone, to: TieTone) -> Result<(), StructureError> {
        match (from.pitch, to.pitch) {
            (TiePitch::Dead, _) => Err(StructureError::DeadTie(self.from)),
            (_, TiePitch::Dead) => Err(StructureError::DeadTie(self.to)),
            (TiePitch::Vibrato, _) => Err(StructureError::VibratoTie(self.from)),
            (_, TiePitch::Vibrato) => Err(StructureError::VibratoTie(self.to)),
            (TiePitch::Bend, _) => Err(StructureError::BendTie(self.from)),
            (_, TiePitch::Bend) => Err(StructureError::BendTie(self.to)),
            (TiePitch::Articulation, _) => Err(StructureError::ArticulationTie(self.from)),
            (_, TiePitch::Articulation) => Err(StructureError::ArticulationTie(self.to)),
            (TiePitch::Percussion, _) | (_, TiePitch::Percussion) => {
                Err(StructureError::PercussionTie {
                    from: self.from,
                    to: self.to,
                })
            }
            _ if from.tremolo_bar_vibrato => Err(StructureError::TremoloBarVibratoTie(self.from)),
            _ if to.tremolo_bar_vibrato => Err(StructureError::TremoloBarVibratoTie(self.to)),
            (TiePitch::Pitched(from), TiePitch::Pitched(to)) if from == to => Ok(()),
            (TiePitch::Pitched(_), TiePitch::Pitched(_)) => Err(StructureError::TiePitchMismatch {
                from: self.from,
                to: self.to,
            }),
        }
    }
}

/// A note and its attack's shared gesture for tie validation.
#[derive(Clone, Copy)]
pub(crate) struct TieTone {
    pitch: TiePitch,
    tremolo_bar_vibrato: bool,
}

/// How a note can participate in a tie.
#[derive(Clone, Copy)]
pub(crate) enum TiePitch {
    Pitched(u8),
    Percussion,
    Dead,
    Vibrato,
    Bend,
    Articulation,
}

/// Where one note of a tie sits: its measure, the length that measure holds,
/// and the note's onset and end within it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TieEnd {
    pub(crate) measure: MeasureId,
    pub(crate) measure_length: OrdinaryLength,
    pub(crate) onset: LocalOffset,
    pub(crate) end: LocalOffset,
}

/// How a tie joins two ordinary notes of one voice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TieShape {
    /// Inside one measure: the first note ends where the second starts.
    Within,
    /// Across a bar line: the first note reaches the end of its measure, the
    /// second starts its measure, and the form plays the second measure
    /// right after the first.
    Across,
}

impl TieShape {
    /// The one rule that decides whether a tie can join two notes, shared by
    /// adding a tie, validating a score, copying ties and resolving them on
    /// the form. `follows(first, second)` tells whether the form plays measure
    /// `second` right after measure `first`; it is asked only for a tie across
    /// a bar line.
    pub(crate) fn of(
        from: TieEnd,
        to: TieEnd,
        follows: impl FnOnce(MeasureId, MeasureId) -> bool,
    ) -> Option<Self> {
        if from.measure == to.measure && from.end == to.onset {
            Some(Self::Within)
        } else if from.end.value() == from.measure_length.value()
            && to.onset == LocalOffset::ZERO
            && follows(from.measure, to.measure)
        {
            Some(Self::Across)
        } else {
            None
        }
    }
}

/// The written music of a project.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Score {
    parts: Arc<[Part]>,
    ties: Arc<[Tie]>,
    transitions: Arc<[FrettedTransition]>,
}

impl Score {
    /// The most parts one score may hold.
    pub const MAX_PARTS: usize = 256;

    /// The most ties one score may hold.
    pub const MAX_TIES: usize = 65_536;

    /// The most written fretted transitions one score may hold.
    pub const MAX_TRANSITIONS: usize = Self::MAX_TIES;

    /// Creates a score from its parts without ties or fretted transitions.
    ///
    /// Returns [`StructureError::TooManyParts`] for more than
    /// [`MAX_PARTS`](Self::MAX_PARTS) parts. Input whose size hint already
    /// promises too many is refused unread, and other input is read up to the
    /// first part past the limit.
    pub fn new(parts: impl IntoIterator<Item = Part>) -> Result<Self, StructureError> {
        let parts = bounded(parts, Self::MAX_PARTS).ok_or(StructureError::TooManyParts)?;
        Ok(Self {
            parts,
            ties: Arc::from([]),
            transitions: Arc::from([]),
        })
    }

    /// Returns the same score with explicit ties.
    ///
    /// Returns [`StructureError::TooManyTies`] for more than
    /// [`MAX_TIES`](Self::MAX_TIES) ties. Tie compatibility (existence, voice,
    /// pitch equivalence, compatibility of endpoint marks, adjacency and
    /// non-ambiguity) is validated when the
    /// [`Project`](crate::Project) is built.
    pub fn with_ties(self, ties: impl IntoIterator<Item = Tie>) -> Result<Self, StructureError> {
        let ties = bounded(ties, Self::MAX_TIES).ok_or(StructureError::TooManyTies)?;
        Ok(Self { ties, ..self })
    }

    /// Returns the same score with a bounded list of written fretted
    /// transitions in canonical endpoint order.
    ///
    /// Returns [`StructureError::TooManyTransitions`] above the limit.
    /// The project validates endpoint compatibility with the score and form.
    pub fn with_transitions(
        self,
        transitions: impl IntoIterator<Item = FrettedTransition>,
    ) -> Result<Self, StructureError> {
        let mut transitions = bounded(transitions, Self::MAX_TRANSITIONS)
            .ok_or(StructureError::TooManyTransitions)?;
        Arc::make_mut(&mut transitions)
            .sort_unstable_by_key(|edge| (edge.from().to_bytes(), edge.to().to_bytes()));
        Ok(Self {
            transitions,
            ..self
        })
    }

    /// Returns the written fretted transitions in endpoint order.
    pub fn transitions(&self) -> &[FrettedTransition] {
        &self.transitions
    }

    /// Returns the parts.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// Returns the explicit ties.
    pub fn ties(&self) -> &[Tie] {
        &self.ties
    }

    /// Finds a part by identity, for example to reach the instrument of a
    /// tablature view.
    pub fn part(&self, id: PartId) -> Option<&Part> {
        self.parts.iter().find(|part| part.id == id)
    }

    /// Finds a staff by identity together with its owning part.
    pub(crate) fn staff_with_part(&self, id: StaffId) -> Option<(&Part, &Staff)> {
        self.parts.iter().find_map(|part| {
            part.staves
                .iter()
                .find(|staff| staff.id == id)
                .map(|staff| (part, staff))
        })
    }

    /// Finds a voice by its stable slot.
    pub fn voice(&self, slot: VoiceSlot) -> Option<&Voice> {
        self.parts
            .iter()
            .flat_map(|part| part.staves.iter())
            .find(|staff| staff.id == slot.staff)
            .and_then(|staff| staff.voice(slot.voice))
    }

    /// Visits every ordinary note in score order together with the values that
    /// hold it.
    pub(crate) fn notes_in_context(&self) -> impl Iterator<Item = NoteInContext<'_>> {
        self.parts.iter().flat_map(|part| {
            part.staves.iter().flat_map(move |staff| {
                staff.voices.iter().flat_map(move |voice| {
                    voice.events.iter().flat_map(move |event| {
                        event.notes().iter().map(move |note| {
                            #[cfg(test)]
                            visits::record();
                            NoteInContext {
                                part,
                                staff,
                                voice,
                                event,
                                note,
                            }
                        })
                    })
                })
            })
        })
    }

    /// Visits every grace note in score order together with the values that
    /// hold it.
    pub(crate) fn grace_notes_in_context(&self) -> impl Iterator<Item = GraceNoteInContext<'_>> {
        self.parts.iter().flat_map(|part| {
            part.staves.iter().flat_map(move |staff| {
                staff.voices.iter().flat_map(move |voice| {
                    voice.grace_events.iter().flat_map(move |grace| {
                        grace.notes().iter().map(move |note| GraceNoteInContext {
                            part,
                            staff,
                            voice,
                            grace,
                            note,
                        })
                    })
                })
            })
        })
    }
}

/// Counts the notes that [`Score::notes_in_context`] visits, in unit tests
/// only, so a test can show how often a traversal touches each note. Release
/// and integration builds contain no counter.
#[cfg(test)]
pub(crate) mod visits {
    use std::cell::Cell;

    thread_local! {
        static VISITED: Cell<usize> = const { Cell::new(0) };
    }

    /// Records one visited note on this thread.
    pub(crate) fn record() {
        VISITED.with(|visited| visited.set(visited.get() + 1));
    }

    /// Returns the notes visited on this thread since the last call.
    pub(crate) fn take() -> usize {
        VISITED.with(|visited| visited.replace(0))
    }
}

/// A note together with the part, staff, voice and event that hold it.
pub(crate) struct NoteInContext<'a> {
    pub(crate) part: &'a Part,
    pub(crate) staff: &'a Staff,
    pub(crate) voice: &'a Voice,
    pub(crate) event: &'a Event,
    pub(crate) note: &'a Note,
}

/// A grace note together with the part, staff, voice and grace event that hold
/// it.
pub(crate) struct GraceNoteInContext<'a> {
    pub(crate) part: &'a Part,
    pub(crate) staff: &'a Staff,
    pub(crate) voice: &'a Voice,
    pub(crate) grace: &'a GraceEvent,
    pub(crate) note: &'a Note,
}

/// The music for one instrument: its assignment and its source staves.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Part {
    id: PartId,
    instrument: InstrumentAssignment,
    staves: Arc<[Staff]>,
}

impl Part {
    /// The most source staves one part may hold.
    pub const MAX_STAVES: usize = 32;

    /// Creates a part with one initial instrument assignment.
    ///
    /// Returns [`StructureError::TooManyStaves`] for more than
    /// [`MAX_STAVES`](Self::MAX_STAVES) staves. Input whose size hint already
    /// promises too many is refused unread, and other input is read up to the
    /// first staff past the limit.
    pub fn new(
        id: PartId,
        instrument: InstrumentAssignment,
        staves: impl IntoIterator<Item = Staff>,
    ) -> Result<Self, StructureError> {
        let staves = bounded(staves, Self::MAX_STAVES).ok_or(StructureError::TooManyStaves(id))?;
        Ok(Self {
            id,
            instrument,
            staves,
        })
    }

    /// Returns the part identity.
    pub fn id(&self) -> PartId {
        self.id
    }

    /// Returns the instrument assignment that covers the whole part.
    pub fn instrument(&self) -> &InstrumentAssignment {
        &self.instrument
    }

    /// Returns the source staves.
    pub fn staves(&self) -> &[Staff] {
        &self.staves
    }

    /// Returns the same part with another instrument assignment, keeping its
    /// identity and staves shared.
    pub(crate) fn with_instrument(&self, instrument: InstrumentAssignment) -> Self {
        Self {
            id: self.id,
            instrument,
            staves: Arc::clone(&self.staves),
        }
    }

    /// Returns the same part with updated staves, keeping its identity and
    /// instrument.
    pub(crate) fn with_staves(&self, staves: Vec<Staff>) -> Self {
        Self {
            id: self.id,
            instrument: self.instrument.clone(),
            staves: staves.into(),
        }
    }
}

/// A source staff, which owns the written music of its voices together with
/// staff-level clefs, written key signatures and dynamic markings.
///
/// Standard notation and tablature are views of this one staff, so they can
/// never hold diverging copies of a note.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Staff {
    id: StaffId,
    voices: Arc<[Voice]>,
    clefs: Arc<[ClefChange]>,
    key_changes: Arc<[KeyChange]>,
    dynamics: Arc<[DynamicMark]>,
}

impl Staff {
    /// The most voices one staff may hold, matching the range of
    /// [`VoiceNumber`].
    pub const MAX_VOICES: usize = u8::MAX as usize;

    /// The most clef changes one staff may hold.
    pub const MAX_CLEFS: usize = 4_096;

    /// The most key signature changes one staff may hold.
    pub const MAX_KEY_CHANGES: usize = 4_096;

    /// The most dynamic markings one staff may hold.
    pub const MAX_DYNAMICS: usize = 16_384;

    /// Creates a staff with its voices and no explicit markings.
    ///
    /// Returns [`StructureError::TooManyVoices`] for more than
    /// [`MAX_VOICES`](Self::MAX_VOICES) voices. Input whose size hint already
    /// promises too many is refused unread, and other input is read up to the
    /// first voice past the limit.
    pub fn new(
        id: StaffId,
        voices: impl IntoIterator<Item = Voice>,
    ) -> Result<Self, StructureError> {
        let voices = bounded(voices, Self::MAX_VOICES).ok_or(StructureError::TooManyVoices(id))?;
        Ok(Self {
            id,
            voices,
            clefs: Arc::from([]),
            key_changes: Arc::from([]),
            dynamics: Arc::from([]),
        })
    }

    /// Returns the same staff with clef changes in timeline order.
    pub fn with_clefs(
        self,
        clefs: impl IntoIterator<Item = ClefChange>,
    ) -> Result<Self, StructureError> {
        let clefs = bounded(clefs, Self::MAX_CLEFS).ok_or(StructureError::TooManyClefs(self.id))?;
        Ok(Self { clefs, ..self })
    }

    /// Returns the same staff with written key signature changes in timeline
    /// order.
    pub fn with_key_changes(
        self,
        key_changes: impl IntoIterator<Item = KeyChange>,
    ) -> Result<Self, StructureError> {
        let key_changes = bounded(key_changes, Self::MAX_KEY_CHANGES)
            .ok_or(StructureError::TooManyKeyChanges(self.id))?;
        Ok(Self {
            key_changes,
            ..self
        })
    }

    /// Returns the same staff with dynamic markings in timeline order.
    pub fn with_dynamics(
        self,
        dynamics: impl IntoIterator<Item = DynamicMark>,
    ) -> Result<Self, StructureError> {
        let dynamics = bounded(dynamics, Self::MAX_DYNAMICS)
            .ok_or(StructureError::TooManyDynamics(self.id))?;
        Ok(Self { dynamics, ..self })
    }

    /// Returns the same staff with updated voices, preserving markings.
    pub(crate) fn with_voices(&self, voices: Vec<Voice>) -> Self {
        Self {
            id: self.id,
            voices: voices.into(),
            clefs: Arc::clone(&self.clefs),
            key_changes: Arc::clone(&self.key_changes),
            dynamics: Arc::clone(&self.dynamics),
        }
    }

    /// Returns the same staff with updated markings, sharing its voices.
    pub(crate) fn with_markings(
        &self,
        clefs: Arc<[ClefChange]>,
        key_changes: Arc<[KeyChange]>,
        dynamics: Arc<[DynamicMark]>,
    ) -> Self {
        Self {
            id: self.id,
            voices: Arc::clone(&self.voices),
            clefs,
            key_changes,
            dynamics,
        }
    }

    /// Returns the staff identity.
    pub fn id(&self) -> StaffId {
        self.id
    }

    /// Returns the voices.
    pub fn voices(&self) -> &[Voice] {
        &self.voices
    }

    /// Returns the clef changes in stored order.
    pub fn clefs(&self) -> &[ClefChange] {
        &self.clefs
    }

    /// Returns the written key signature changes in stored order.
    pub fn key_changes(&self) -> &[KeyChange] {
        &self.key_changes
    }

    /// Returns the dynamic markings in stored order.
    pub fn dynamics(&self) -> &[DynamicMark] {
        &self.dynamics
    }

    /// Finds a voice by number.
    pub fn voice(&self, number: VoiceNumber) -> Option<&Voice> {
        self.voices.iter().find(|voice| voice.number == number)
    }
}

/// The number of a voice within its staff, starting at 1.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct VoiceNumber(NonZeroU8);

impl VoiceNumber {
    /// Creates a voice number, rejecting 0 with
    /// [`ValueError::ZeroVoiceNumber`].
    pub const fn new(number: u8) -> Result<Self, ValueError> {
        match NonZeroU8::new(number) {
            Some(number) => Ok(Self(number)),
            None => Err(ValueError::ZeroVoiceNumber),
        }
    }

    /// Returns the voice number, starting at 1.
    pub fn get(self) -> u8 {
        self.0.get()
    }
}

/// The stable identity of a voice: its staff and its voice number.
///
/// A slot spans every measure. No measure allocates its own voice identity,
/// and moving music to another slot is an edit.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct VoiceSlot {
    staff: StaffId,
    voice: VoiceNumber,
}

impl VoiceSlot {
    /// Pairs a staff with a voice number.
    pub fn new(staff: StaffId, voice: VoiceNumber) -> Self {
        Self { staff, voice }
    }

    /// Returns the staff.
    pub fn staff(self) -> StaffId {
        self.staff
    }

    /// Returns the voice number.
    pub fn voice(self) -> VoiceNumber {
        self.voice
    }
}

/// One rhythmic stream of a staff across every measure.
///
/// A new voice has no events. Ordinary events are listed in time order;
/// zero-duration grace events are stored separately in `(position, sequence)`
/// order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Voice {
    number: VoiceNumber,
    events: Arc<[Event]>,
    grace_events: Arc<[GraceEvent]>,
}

impl Voice {
    /// The most ordinary events one voice may hold.
    pub const MAX_EVENTS: usize = 65_536;

    /// The most grace events one voice may hold.
    pub const MAX_GRACE_EVENTS: usize = 16_384;

    /// Creates a voice with its ordinary events in time order and no grace
    /// events.
    ///
    /// Returns [`StructureError::TooManyEvents`] for more than
    /// [`MAX_EVENTS`](Self::MAX_EVENTS) events. Input whose size hint already
    /// promises too many is refused unread, and other input is read up to the
    /// first event past the limit.
    pub fn new(
        number: VoiceNumber,
        events: impl IntoIterator<Item = Event>,
    ) -> Result<Self, StructureError> {
        let events =
            bounded(events, Self::MAX_EVENTS).ok_or(StructureError::TooManyEvents(number))?;
        Ok(Self {
            number,
            events,
            grace_events: Arc::from([]),
        })
    }

    /// Returns the same voice with grace events in `(position, sequence)` order.
    pub fn with_grace_events(
        self,
        grace_events: impl IntoIterator<Item = GraceEvent>,
    ) -> Result<Self, StructureError> {
        let grace_events = bounded(grace_events, Self::MAX_GRACE_EVENTS)
            .ok_or(StructureError::TooManyGraceEvents(self.number))?;
        Ok(Self {
            grace_events,
            ..self
        })
    }

    /// Returns the same voice with updated ordinary and grace events.
    pub(crate) fn with_events_and_graces(
        &self,
        events: Option<Vec<Event>>,
        grace_events: Option<Vec<GraceEvent>>,
    ) -> Self {
        Self {
            number: self.number,
            events: events.map_or_else(|| Arc::clone(&self.events), Into::into),
            grace_events: grace_events.map_or_else(|| Arc::clone(&self.grace_events), Into::into),
        }
    }

    /// Returns the voice number within its staff.
    pub fn number(&self) -> VoiceNumber {
        self.number
    }

    /// Returns the ordinary events in time order.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// Returns the grace events in `(position, sequence)` order.
    pub fn grace_events(&self) -> &[GraceEvent] {
        &self.grace_events
    }
}

/// A nonempty plain-text instruction on one written fretted event.
#[derive(Clone, Eq, PartialEq)]
pub struct BeatText(Arc<str>);

impl BeatText {
    /// The greatest number of Unicode scalar values in one instruction.
    pub const MAX_SCALARS: usize = 32;

    /// Preserves the supplied text after validating it as one line.
    ///
    /// Returns [`ValueError::InvalidBeatText`] for empty or oversized text,
    /// surrounding whitespace, control characters, line and paragraph
    /// separators, directional embeddings, overrides and isolates, or angle brackets.
    pub fn new(text: &str) -> Result<Self, ValueError> {
        if text.is_empty()
            || !valid_single_line(text, Self::MAX_SCALARS)
            || text.contains(['<', '>'])
        {
            return Err(ValueError::InvalidBeatText);
        }
        Ok(Self(text.into()))
    }

    /// Returns the original text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for BeatText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("BeatText").finish_non_exhaustive()
    }
}

/// A rhythmic event: an onset in a measure, a written value and its notes.
///
/// The event identity is separate from the note identities. An ordinary note
/// is an event with one note. A chord is one event whose notes share its onset
/// and length, each with its own identity. A rest is an event without notes:
/// it occupies its time in the voice but sounds nothing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Event {
    id: EventId,
    position: MeasurePosition,
    written_value: WrittenValue,
    end: LocalOffset,
    notes: Arc<[Note]>,
    tremolo_bar_vibrato: Option<FrettedVibrato>,
    pick_stroke: Option<PickStroke>,
    beat_text: Option<BeatText>,
}

impl Event {
    /// The most notes one event can hold.
    ///
    /// This bounds the memory and work of a chord. It is not a rule of
    /// playability, which validation reports separately. 128 is the number of
    /// MIDI note numbers, so a larger chord would have to repeat a pitch. It
    /// leaves room for imported chords with conflicting notes on one string
    /// and for instruments with more strings or keys than a guitar.
    pub const MAX_NOTES: usize = 128;

    /// Creates an event that holds one note.
    ///
    /// The effective length is the length of the written value. Returns
    /// [`ValueError::ArithmeticOverflow`] when the end of the event, its onset
    /// plus its length, cannot be represented. Whether the event fits its
    /// measure is checked against the timeline when the project is built.
    pub fn new(
        id: EventId,
        position: MeasurePosition,
        written_value: WrittenValue,
        note: Note,
    ) -> Result<Self, ValueError> {
        Self::holding(id, position, written_value, Arc::from([note]))
    }

    /// Creates a rest: an event that occupies its time without a note.
    ///
    /// Returns [`ValueError::ArithmeticOverflow`] when the end of the rest
    /// cannot be represented.
    pub fn rest(
        id: EventId,
        position: MeasurePosition,
        written_value: WrittenValue,
    ) -> Result<Self, ValueError> {
        Self::holding(id, position, written_value, Arc::from([]))
    }

    /// Creates a chord: one event whose notes sound together.
    ///
    /// The notes keep the given order. Returns [`ValueError::EmptyChord`]
    /// without notes, because an event without notes is a
    /// [rest](Event::rest), [`ValueError::TooManyNotes`] for more than
    /// [`Event::MAX_NOTES`] notes, and [`ValueError::ArithmeticOverflow`] when
    /// the end cannot be represented. Input whose size hint already promises
    /// too many notes is rejected unread, and other input is read up to the
    /// first note past the limit and no further. Duplicate note identities
    /// are rejected when the project is built. Two notes on one string stay
    /// valid and are reported as
    /// [`Diagnostic::StringConflict`](crate::Diagnostic::StringConflict).
    pub fn chord(
        id: EventId,
        position: MeasurePosition,
        written_value: WrittenValue,
        notes: impl IntoIterator<Item = Note>,
    ) -> Result<Self, ValueError> {
        let notes = bounded(notes, Self::MAX_NOTES).ok_or(ValueError::TooManyNotes)?;
        if notes.is_empty() {
            return Err(ValueError::EmptyChord);
        }
        Self::holding(id, position, written_value, notes)
    }

    /// Creates an event with its notes, checking that its end is
    /// representable.
    fn holding(
        id: EventId,
        position: MeasurePosition,
        written_value: WrittenValue,
        notes: Arc<[Note]>,
    ) -> Result<Self, ValueError> {
        let end = position
            .offset()
            .value()
            .checked_add(written_value.length().value())
            .ok_or(ValueError::ArithmeticOverflow)?;
        Ok(Self {
            id,
            position,
            written_value,
            end: LocalOffset::new(end)?,
            notes,
            tremolo_bar_vibrato: None,
            pick_stroke: None,
            beat_text: None,
        })
    }

    /// Returns the event identity.
    pub fn id(&self) -> EventId {
        self.id
    }

    /// Returns the measure and local onset.
    pub fn position(&self) -> MeasurePosition {
        self.position
    }

    /// Returns the written note value.
    pub fn written_value(&self) -> WrittenValue {
        self.written_value
    }

    /// Returns the effective length in quarter notes.
    pub fn length(&self) -> OrdinaryLength {
        self.written_value.length()
    }

    /// Returns the exclusive end offset within the measure.
    pub fn end(&self) -> LocalOffset {
        self.end
    }

    /// Returns the notes of the event in stored order. A rest has none.
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// Returns whether the event is a rest, an event without notes.
    pub fn is_rest(&self) -> bool {
        self.notes.is_empty()
    }

    /// Returns the written tremolo-bar gesture shared by this attack.
    pub fn tremolo_bar_vibrato(&self) -> Option<FrettedVibrato> {
        self.tremolo_bar_vibrato
    }

    /// Assigns a written tremolo-bar gesture for score assembly or removes it.
    /// The project checks its eligibility against the notes and ties.
    pub fn with_tremolo_bar_vibrato(mut self, vibrato: Option<FrettedVibrato>) -> Self {
        self.tremolo_bar_vibrato = vibrato;
        self
    }

    /// Returns the written pick direction shared by this fretted event.
    pub fn pick_stroke(&self) -> Option<PickStroke> {
        self.pick_stroke
    }

    /// Assigns or clears the pick direction for score assembly.
    /// The project checks that a marked event has fretted notes on a fretted instrument.
    pub fn with_pick_stroke(mut self, pick_stroke: Option<PickStroke>) -> Self {
        self.pick_stroke = pick_stroke;
        self
    }

    /// Returns the plain-text instruction on this event, if present.
    pub fn beat_text(&self) -> Option<&BeatText> {
        self.beat_text.as_ref()
    }

    /// Assigns or clears the beat text for score assembly.
    /// The project checks that a marked event has fretted notes on a fretted instrument.
    pub fn with_beat_text(mut self, beat_text: Option<BeatText>) -> Self {
        self.beat_text = beat_text;
        self
    }

    /// Retains event-level marks when reconstructing an event.
    pub(crate) fn with_marks_from(self, source: &Self) -> Self {
        self.with_tremolo_bar_vibrato(source.tremolo_bar_vibrato)
            .with_pick_stroke(source.pick_stroke)
            .with_beat_text(source.beat_text.clone())
    }

    pub(crate) fn is_fretted_chord(&self) -> bool {
        is_fretted_chord(self.notes.iter().map(Note::content))
    }

    pub(crate) fn supports_tremolo_bar_vibrato(&self) -> bool {
        supports_tremolo_bar_vibrato(self.notes.iter().map(Note::content))
    }

    pub(crate) fn has_valid_tremolo_bar_vibrato(&self) -> bool {
        self.tremolo_bar_vibrato.is_none() || self.supports_tremolo_bar_vibrato()
    }

    pub(crate) fn short_tremolo_picking_note(&self) -> Option<NoteId> {
        self.notes()
            .iter()
            .find(|note| !note.has_enough_time_for_tremolo_picking(self.length()))
            .map(Note::id)
    }

    pub(crate) fn tie_tone(&self, note: &Note) -> TieTone {
        TieTone {
            pitch: note.tie_pitch(),
            tremolo_bar_vibrato: self.tremolo_bar_vibrato.is_some(),
        }
    }

    /// Returns the same event with another written value, keeping its
    /// identity, onset, notes and event-level marks.
    pub(crate) fn with_written_value(
        &self,
        written_value: WrittenValue,
    ) -> Result<Self, ValueError> {
        Self::holding(
            self.id,
            self.position,
            written_value,
            Arc::clone(&self.notes),
        )
        .map(|event| event.with_marks_from(self))
    }

    /// Returns the same event with one more note after its present notes, or
    /// [`ValueError::TooManyNotes`] when it already holds
    /// [`Event::MAX_NOTES`].
    pub(crate) fn with_added_note(&self, note: Note) -> Result<Self, ValueError> {
        if self.notes.len() >= Self::MAX_NOTES {
            return Err(ValueError::TooManyNotes);
        }
        let notes = self.notes.iter().cloned().chain([note]).collect();
        Ok(Self {
            notes,
            ..self.clone()
        })
    }

    /// Returns the same event with the note of the same identity replaced.
    pub(crate) fn with_replaced_note(&self, note: Note) -> Self {
        Self {
            notes: replaced(&self.notes, note),
            ..self.clone()
        }
    }

    /// Returns the same event without `note`, or `None` if `note` was its sole
    /// note.
    pub(crate) fn without_note(&self, note: NoteId) -> Option<Self> {
        let remaining: Vec<Note> = self
            .notes
            .iter()
            .filter(|n| n.id() != note)
            .cloned()
            .collect();
        if remaining.is_empty() {
            None
        } else {
            Some(Self {
                notes: remaining.into(),
                ..self.clone()
            })
        }
    }
}

fn is_fretted_chord(mut notes: impl ExactSizeIterator<Item = NoteContent>) -> bool {
    notes.len() > 0 && notes.all(|note| matches!(note, NoteContent::Fretted(_)))
}

pub(crate) fn is_fretted_event(
    instrument: &InstrumentAssignment,
    notes: impl ExactSizeIterator<Item = NoteContent>,
) -> bool {
    instrument.fretted().is_some() && is_fretted_chord(notes)
}

pub(crate) fn supports_tremolo_bar_vibrato(notes: impl IntoIterator<Item = NoteContent>) -> bool {
    let mut sounding = false;
    for content in notes {
        let NoteContent::Fretted(note) = content else {
            return false;
        };
        if note.bend().is_some()
            || note
                .articulation()
                .is_some_and(FrettedArticulation::requires_playable_stop)
        {
            return false;
        }
        sounding |= note.articulation() != Some(FrettedArticulation::Dead);
    }
    sounding
}

/// An articulation on one ordinary fretted tone.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FrettedArticulation {
    /// A dead note. Its written pitch and stop are retained for editing.
    Dead,
    /// A staccato mark.
    Staccato,
    /// An accent mark.
    Accent,
    /// A heavy accent mark.
    HeavyAccent,
    /// A tenuto mark.
    Tenuto,
    /// A pitched ghost note, played more quietly.
    Ghost,
    /// A natural harmonic at a supported relative touch fret.
    NaturalHarmonic,
    /// A stopped note with an octave harmonic touched twelve frets higher.
    ArtificialHarmonic,
    /// Tremolo picking at eighth-note intervals.
    TremoloEighth,
    /// Tremolo picking at sixteenth-note intervals.
    TremoloSixteenth,
    /// Tremolo picking at thirty-second-note intervals.
    TremoloThirtySecond,
}

impl FrettedArticulation {
    /// Reports whether the mark needs a playable stop and excludes ties and
    /// event-wide tremolo-bar vibrato.
    pub const fn requires_playable_stop(self) -> bool {
        self.is_harmonic()
            || matches!(
                self,
                Self::Ghost
                    | Self::TremoloEighth
                    | Self::TremoloSixteenth
                    | Self::TremoloThirtySecond
            )
    }

    /// Reports whether this mark derives a harmonic target from the stop.
    pub const fn is_harmonic(self) -> bool {
        matches!(self, Self::NaturalHarmonic | Self::ArtificialHarmonic)
    }

    /// Returns the spacing between picked attacks in exact quarter notes.
    pub fn tremolo_interval(self) -> Option<Rational> {
        let denominator = match self {
            Self::TremoloEighth => 2,
            Self::TremoloSixteenth => 4,
            Self::TremoloThirtySecond => 8,
            _ => return None,
        };
        Rational::new(1, denominator).ok()
    }
}

/// Strength of written vibrato on a fretted tone or a whole fretted attack.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FrettedVibrato {
    /// A slight vibrato mark.
    Slight,
    /// A wide vibrato mark.
    Wide,
}

/// A written pick direction on an ordinary fretted event.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PickStroke {
    /// An upstroke.
    Up,
    /// A downstroke.
    Down,
}

/// Content of a note on a fretted instrument.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FrettedNote {
    sounding: SpelledPitch,
    fingering: Fingering,
    written_override: Option<SpelledPitch>,
    let_ring: bool,
    palm_mute: bool,
    articulation: Option<FrettedArticulation>,
    vibrato: Option<FrettedVibrato>,
    bend: Option<FrettedBend>,
}

impl FrettedNote {
    /// Creates fretted note content with the instrument's written spelling and no technique marks.
    pub const fn new(sounding: SpelledPitch, fingering: Fingering) -> Self {
        Self {
            sounding,
            fingering,
            written_override: None,
            let_ring: false,
            palm_mute: false,
            articulation: None,
            vibrato: None,
            bend: None,
        }
    }

    /// Respells the written pitch.
    pub const fn with_written_override(self, written: SpelledPitch) -> Self {
        Self {
            written_override: Some(written),
            ..self
        }
    }

    /// Sets or clears Let ring. Project validation requires an ordinary event
    /// with at most one mark.
    pub const fn with_let_ring(self, enabled: bool) -> Self {
        Self {
            let_ring: enabled,
            ..self
        }
    }

    /// Returns whether the note carries Let ring.
    pub const fn let_ring(self) -> bool {
        self.let_ring
    }

    /// Sets or clears Palm mute. Project validation requires an ordinary event
    /// with at most one mark.
    pub const fn with_palm_mute(self, enabled: bool) -> Self {
        Self {
            palm_mute: enabled,
            ..self
        }
    }

    /// Returns whether the note carries Palm mute.
    pub const fn palm_mute(self) -> bool {
        self.palm_mute
    }

    /// Sets or clears the articulation in raw note content. Project validation
    /// requires an ordinary event with at most one mark. Dead, Ghost, harmonics
    /// and tremolo picking cannot be tied.
    pub const fn with_articulation(self, articulation: Option<FrettedArticulation>) -> Self {
        Self {
            articulation,
            ..self
        }
    }

    /// Returns the note's articulation, if any.
    pub const fn articulation(self) -> Option<FrettedArticulation> {
        self.articulation
    }

    /// Sets or clears written vibrato in raw note content. Project validation
    /// requires an untied ordinary event tone with at most one mark.
    pub const fn with_vibrato(self, vibrato: Option<FrettedVibrato>) -> Self {
        Self { vibrato, ..self }
    }

    /// Returns the note's written vibrato, if any.
    pub const fn vibrato(self) -> Option<FrettedVibrato> {
        self.vibrato
    }

    /// Sets or clears a written bend. Project validation checks the stop and
    /// requires an ordinary tone without competing marks or links.
    pub const fn with_bend(self, bend: Option<FrettedBend>) -> Self {
        Self { bend, ..self }
    }

    /// Returns the note's written bend, if any.
    pub const fn bend(self) -> Option<FrettedBend> {
        self.bend
    }

    /// Changes the stop while retaining the pitch and its written spelling.
    pub(crate) const fn with_fingering(self, fingering: Fingering) -> Self {
        Self { fingering, ..self }
    }

    /// Replaces the pitch and stop and clears the old written override.
    pub(crate) const fn with_stop_at_pitch(
        self,
        sounding: SpelledPitch,
        fingering: Fingering,
    ) -> Self {
        Self {
            sounding,
            fingering,
            written_override: None,
            ..self
        }
    }

    /// Drops the override so the instrument derives the written pitch.
    pub(crate) const fn without_written_override(self) -> Self {
        Self {
            written_override: None,
            ..self
        }
    }

    /// Returns the spelled sounding pitch.
    pub const fn sounding(self) -> SpelledPitch {
        self.sounding
    }

    /// Returns the chosen string and relative fret.
    pub const fn fingering(self) -> Fingering {
        self.fingering
    }

    /// Returns the written spelling override, if any.
    pub const fn written_override(self) -> Option<SpelledPitch> {
        self.written_override
    }
}

/// Content of a note on a non-fretted pitched instrument (such as piano or
/// clarinet): spelled sounding pitch and optional written spelling override.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PitchedNote {
    sounding: SpelledPitch,
    written_override: Option<SpelledPitch>,
}

impl PitchedNote {
    /// Creates pitched note content without a written spelling override.
    pub const fn new(sounding: SpelledPitch) -> Self {
        Self {
            sounding,
            written_override: None,
        }
    }

    /// Respells the written pitch.
    pub const fn with_written_override(self, written: SpelledPitch) -> Self {
        Self {
            written_override: Some(written),
            ..self
        }
    }

    /// Returns the spelled sounding pitch.
    pub const fn sounding(self) -> SpelledPitch {
        self.sounding
    }

    /// Returns the written spelling override, if any.
    pub const fn written_override(self) -> Option<SpelledPitch> {
        self.written_override
    }
}

/// Content of an unpitched percussion note: a stable sound identity independent
/// of MIDI mapping.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PercussionNote {
    sound: PercussionSoundId,
}

impl PercussionNote {
    /// Creates percussion note content referencing `sound`.
    pub const fn new(sound: PercussionSoundId) -> Self {
        Self { sound }
    }

    /// Returns the stable percussion sound identity.
    pub const fn sound(self) -> PercussionSoundId {
        self.sound
    }
}

/// The instrument-family-specific content of one musical [`Note`].
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum NoteContent {
    /// A note on a fretted instrument (guitar, bass, ...).
    Fretted(FrettedNote),
    /// A note on a non-fretted pitched instrument (piano, clarinet, ...).
    Pitched(PitchedNote),
    /// An unpitched percussion note.
    Percussion(PercussionNote),
}

/// One musical note: its stable identity and instrument-appropriate content.
///
/// Standard notation, tablature (for fretted instruments) and playback all
/// derive from this one note, so no note stores a separate MIDI number or
/// duplicated view state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Note {
    id: NoteId,
    content: NoteContent,
}

impl Note {
    /// Creates a note from its identity and typed content.
    pub const fn new(id: NoteId, content: NoteContent) -> Self {
        Self { id, content }
    }

    /// Creates a fretted note from its spelled sounding pitch and chosen stop.
    pub const fn fretted(id: NoteId, sounding: SpelledPitch, fingering: Fingering) -> Self {
        Self::new(
            id,
            NoteContent::Fretted(FrettedNote::new(sounding, fingering)),
        )
    }

    /// Creates a non-fretted pitched note from its spelled sounding pitch.
    pub const fn pitched(id: NoteId, sounding: SpelledPitch) -> Self {
        Self::new(id, NoteContent::Pitched(PitchedNote::new(sounding)))
    }

    /// Creates an unpitched percussion note from its stable sound identity.
    pub const fn percussion(id: NoteId, sound: PercussionSoundId) -> Self {
        Self::new(id, NoteContent::Percussion(PercussionNote::new(sound)))
    }

    /// Respells the written pitch of a fretted or pitched note.
    ///
    /// Returns [`ValueError::PercussionHasNoPitch`] for an unpitched percussion
    /// note. The override must name the same pitch as the transposed sounding
    /// pitch, in another spelling; otherwise project validation rejects it with
    /// [`StructureError::WrittenOverrideMismatch`].
    pub fn with_written_override(self, written: SpelledPitch) -> Result<Self, ValueError> {
        let content = match self.content {
            NoteContent::Fretted(note) => NoteContent::Fretted(note.with_written_override(written)),
            NoteContent::Pitched(note) => NoteContent::Pitched(note.with_written_override(written)),
            NoteContent::Percussion(_) => return Err(ValueError::PercussionHasNoPitch),
        };
        Ok(Self {
            id: self.id,
            content,
        })
    }

    /// Returns the note identity.
    pub const fn id(&self) -> NoteId {
        self.id
    }

    /// Returns the typed content of the note.
    pub const fn content(&self) -> NoteContent {
        self.content
    }

    /// Returns the spelled sounding pitch, or `None` for unpitched percussion.
    pub const fn sounding(&self) -> Option<SpelledPitch> {
        match self.content {
            NoteContent::Fretted(note) => Some(note.sounding()),
            NoteContent::Pitched(note) => Some(note.sounding()),
            NoteContent::Percussion(_) => None,
        }
    }

    /// Returns the chosen string and fret, or `None` for non-fretted notes.
    pub const fn fingering(&self) -> Option<Fingering> {
        match self.content {
            NoteContent::Fretted(note) => Some(note.fingering()),
            NoteContent::Pitched(_) | NoteContent::Percussion(_) => None,
        }
    }

    /// Returns the written spelling override, if any.
    pub const fn written_override(&self) -> Option<SpelledPitch> {
        match self.content {
            NoteContent::Fretted(note) => note.written_override(),
            NoteContent::Pitched(note) => note.written_override(),
            NoteContent::Percussion(_) => None,
        }
    }

    /// Returns this note's category for tie validation.
    pub(crate) fn tie_pitch(&self) -> TiePitch {
        match self.content {
            NoteContent::Fretted(note) => match note.articulation() {
                Some(FrettedArticulation::Dead) => TiePitch::Dead,
                Some(mark) if mark.requires_playable_stop() => TiePitch::Articulation,
                _ if note.vibrato().is_some() => TiePitch::Vibrato,
                _ if note.bend().is_some() => TiePitch::Bend,
                _ => TiePitch::Pitched(note.sounding().midi()),
            },
            NoteContent::Pitched(note) => TiePitch::Pitched(note.sounding().midi()),
            NoteContent::Percussion(_) => TiePitch::Percussion,
        }
    }

    pub(crate) fn has_enough_time_for_tremolo_picking(&self, length: OrdinaryLength) -> bool {
        let NoteContent::Fretted(tone) = self.content() else {
            return true;
        };
        tone.articulation()
            .and_then(FrettedArticulation::tremolo_interval)
            .is_none_or(|interval| length.value() > interval)
    }

    /// Returns the percussion sound identity, or `None` for pitched notes.
    pub const fn percussion_sound(&self) -> Option<PercussionSoundId> {
        match self.content {
            NoteContent::Percussion(note) => Some(note.sound()),
            NoteContent::Fretted(_) | NoteContent::Pitched(_) => None,
        }
    }
}

/// Returns `notes` with the note of the same identity as `note` replaced by it,
/// for ordinary and grace events alike.
fn replaced(notes: &[Note], note: Note) -> Arc<[Note]> {
    notes
        .iter()
        .map(|present| {
            if present.id() == note.id() {
                note.clone()
            } else {
                present.clone()
            }
        })
        .collect()
}
