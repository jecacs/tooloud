//! Read-only views of a source note for notation, tablature and playback.
//!
//! Every view derives from one source note of a validated project and carries
//! the identities of that note and its event, so a selection in any view
//! resolves to the same editable note. A view holds no editable state of its
//! own: changing a view value changes nothing in the project. Display
//! positions, glyphs, fonts and hit-test geometry belong to the adapters.

use crate::{
    Capo, Diagnostic, EventId, Fingering, LocalOffset, MeasurePosition, NoteDescription, NoteId,
    OrdinaryLength, PartId, SpelledPitch, VoiceSlot, WrittenValue,
};

/// The identities and rhythm that every view of a note shares.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NoteSource {
    /// The source note.
    pub note: NoteId,
    /// The rhythmic event that holds the note.
    pub event: EventId,
    /// The part that plays the note.
    pub part: PartId,
    /// The voice slot of the event.
    pub voice: VoiceSlot,
    /// The measure and local onset of the event.
    pub position: MeasurePosition,
    /// The written note value of the event.
    pub written_value: WrittenValue,
    /// The effective length of the event in quarter notes.
    pub length: OrdinaryLength,
    /// The exclusive end of the event within its measure.
    pub end: LocalOffset,
}

/// What standard notation shows for one note: its written pitch and rhythm.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NotationNote {
    /// The source note, its event and its rhythm.
    pub source: NoteSource,
    /// The written spelled pitch, including a spelling override.
    pub written: SpelledPitch,
    /// Playability diagnostics about the source note.
    pub diagnostics: Vec<Diagnostic>,
}

/// What tablature shows for one note: its string, relative fret and capo.
///
/// The part's [`InstrumentAssignment`](crate::InstrumentAssignment) gives the
/// tuning and highest fret of the staff.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TabNote {
    /// The source note, its event and its rhythm.
    pub source: NoteSource,
    /// The chosen string and the fret counted from the capo.
    pub fingering: Fingering,
    /// The capo of the instrument.
    pub capo: Capo,
    /// Playability diagnostics about the source note, such as a fingering
    /// that conflicts with the pitch.
    pub diagnostics: Vec<Diagnostic>,
}

/// One potential playback attack of a note, before repeats are expanded.
///
/// Each source note yields exactly one, however many views show it. Turning
/// attacks into performance occurrences and frames belongs to playback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PotentialAttack {
    /// The source note, its event and its rhythm.
    pub source: NoteSource,
    /// The MIDI note number, derived from the sounding pitch.
    pub midi: u8,
}

impl NoteDescription {
    /// Returns the identities and rhythm that every view shares.
    pub fn source(&self) -> NoteSource {
        NoteSource {
            note: self.note,
            event: self.event,
            part: self.part,
            voice: self.voice,
            position: self.position,
            written_value: self.written_value,
            length: self.length,
            end: self.end,
        }
    }

    /// Projects the note for standard notation.
    pub fn notation(&self) -> NotationNote {
        NotationNote {
            source: self.source(),
            written: self.written,
            diagnostics: self.diagnostics.clone(),
        }
    }

    /// Projects the note for tablature.
    pub fn tablature(&self) -> TabNote {
        TabNote {
            source: self.source(),
            fingering: self.fingering,
            capo: self.capo,
            diagnostics: self.diagnostics.clone(),
        }
    }

    /// Projects the note as its one potential playback attack.
    pub fn attack(&self) -> PotentialAttack {
        PotentialAttack {
            source: self.source(),
            midi: self.midi,
        }
    }
}
