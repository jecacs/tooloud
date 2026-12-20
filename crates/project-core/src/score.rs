//! The optional score of a project: parts, staves, voices, events and notes.
//!
//! The score is a tree of immutable values. A part owns its source staves, a
//! staff its voices, a voice its rhythmic events and an event its notes. A note
//! therefore cannot exist without its event, voice, staff and part, so these
//! parent references can never dangle. The one reference that leaves the tree,
//! the measure of each event, is checked against the timeline when a
//! [`Project`](crate::Project) is built.
//!
//! Every collection is an `Arc` slice. Cloning any value of the tree is cheap
//! and shares its children, so a new snapshot can reuse unchanged branches.
//!
//! Constructors here check only what a value can check on its own. Relations
//! between values, such as a duplicate identity or an event that overflows its
//! measure, are checked when the project is built.

use std::num::NonZeroU8;
use std::sync::Arc;

use crate::{
    EventId, Fingering, InstrumentAssignment, LocalOffset, MeasurePosition, NoteId, OrdinaryLength,
    PartId, SpelledPitch, StaffId, ValueError, WrittenValue,
};

/// The written music of a project.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Score {
    parts: Arc<[Part]>,
}

impl Score {
    /// Creates a score from its parts.
    pub fn new(parts: impl IntoIterator<Item = Part>) -> Self {
        Self {
            parts: parts.into_iter().collect(),
        }
    }

    /// Returns the parts.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// Finds a part by identity, for example to reach the instrument of a
    /// tablature view.
    pub fn part(&self, id: PartId) -> Option<&Part> {
        self.parts.iter().find(|part| part.id == id)
    }

    /// Finds a voice by its stable slot.
    pub fn voice(&self, slot: VoiceSlot) -> Option<&Voice> {
        self.parts
            .iter()
            .flat_map(|part| part.staves.iter())
            .find(|staff| staff.id == slot.staff)
            .and_then(|staff| staff.voice(slot.voice))
    }

    /// Visits every note in score order together with the values that hold it.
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

/// The music for one instrument: its assignment and its source staves.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Part {
    id: PartId,
    instrument: InstrumentAssignment,
    staves: Arc<[Staff]>,
}

impl Part {
    /// Creates a part with one initial instrument assignment.
    pub fn new(
        id: PartId,
        instrument: InstrumentAssignment,
        staves: impl IntoIterator<Item = Staff>,
    ) -> Self {
        Self {
            id,
            instrument,
            staves: staves.into_iter().collect(),
        }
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
}

/// A source staff, which owns the written music of its voices.
///
/// Standard notation and tablature are views of this one staff, so they can
/// never hold diverging copies of a note.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Staff {
    id: StaffId,
    voices: Arc<[Voice]>,
}

impl Staff {
    /// Creates a staff with its voices.
    pub fn new(id: StaffId, voices: impl IntoIterator<Item = Voice>) -> Self {
        Self {
            id,
            voices: voices.into_iter().collect(),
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
/// A new voice has no events. Events are listed in time order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Voice {
    number: VoiceNumber,
    events: Arc<[Event]>,
}

impl Voice {
    /// Creates a voice with its events in time order.
    pub fn new(number: VoiceNumber, events: impl IntoIterator<Item = Event>) -> Self {
        Self {
            number,
            events: events.into_iter().collect(),
        }
    }

    /// Returns the voice number within its staff.
    pub fn number(&self) -> VoiceNumber {
        self.number
    }

    /// Returns the events in time order.
    pub fn events(&self) -> &[Event] {
        &self.events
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
        let mut notes = notes.into_iter();
        if notes.size_hint().0 > Self::MAX_NOTES {
            return Err(ValueError::TooManyNotes);
        }
        let notes: Vec<Note> = notes.by_ref().take(Self::MAX_NOTES + 1).collect();
        if notes.len() > Self::MAX_NOTES {
            return Err(ValueError::TooManyNotes);
        }
        if notes.is_empty() {
            return Err(ValueError::EmptyChord);
        }
        Self::holding(id, position, written_value, notes.into())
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

    /// Returns the same event with another written value, keeping its
    /// identity, onset and notes.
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
        let notes = self
            .notes
            .iter()
            .map(|present| {
                if present.id() == note.id() {
                    note.clone()
                } else {
                    present.clone()
                }
            })
            .collect();
        Self {
            notes,
            ..self.clone()
        }
    }
}

/// One musical note: its spelled sounding pitch and its chosen stop.
///
/// The sounding pitch is the musical target. Standard notation, tablature and
/// playback all derive from this one note, so the note keeps no separate
/// MIDI pitch. The written pitch derives through the transposition of the part,
/// and an optional override may respell it, for example as D♭5 instead of C♯5.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Note {
    id: NoteId,
    sounding: SpelledPitch,
    fingering: Fingering,
    written_override: Option<SpelledPitch>,
}

impl Note {
    /// Creates a note from its spelled sounding pitch and chosen stop.
    pub fn new(id: NoteId, sounding: SpelledPitch, fingering: Fingering) -> Self {
        Self {
            id,
            sounding,
            fingering,
            written_override: None,
        }
    }

    /// Respells the written pitch of the note.
    ///
    /// The override must name the same pitch as the transposed sounding pitch,
    /// in another spelling. The project rejects any other pitch with
    /// [`StructureError::WrittenOverrideMismatch`](crate::StructureError::WrittenOverrideMismatch).
    pub fn with_written_override(self, written: SpelledPitch) -> Self {
        Self {
            written_override: Some(written),
            ..self
        }
    }

    /// Returns the note identity.
    pub fn id(&self) -> NoteId {
        self.id
    }

    /// Returns the spelled sounding pitch.
    pub fn sounding(&self) -> SpelledPitch {
        self.sounding
    }

    /// Returns the chosen string and fret.
    pub fn fingering(&self) -> Fingering {
        self.fingering
    }

    /// Returns the written spelling override, if the note has one.
    pub fn written_override(&self) -> Option<SpelledPitch> {
        self.written_override
    }
}
