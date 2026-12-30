//! Read-only views of a source note for notation, tablature and playback.
//!
//! Every view derives from one source note of a validated project and carries
//! the identities of that note and its event, so a selection in any view
//! resolves to the same editable note. A view holds no editable state of its
//! own: changing a view value changes nothing in the project. Display
//! positions, glyphs, fonts and hit-test geometry belong to the adapters.

use std::sync::Arc;

use crate::{
    Capo, DescribedContent, Diagnostic, EventId, Fingering, GraceEventId, GraceKind,
    GraceNoteDescription, LocalOffset, MeasurePosition, NoteDescription, NoteId, OrdinaryLength,
    PartId, PercussionSoundId, SpelledPitch, VoiceSlot, WrittenValue,
};

/// The identities and rhythm that every view of an ordinary note shares.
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

/// The identities and placement that views of a grace note share.
///
/// Unlike [`NoteSource`], a grace note occupies zero metrical duration and has
/// no ordinary length or exclusive end offset.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GraceNoteSource {
    /// The source grace note.
    pub note: NoteId,
    /// The grace event that holds the note.
    pub grace_event: GraceEventId,
    /// The part that plays the note.
    pub part: PartId,
    /// The voice slot of the grace event.
    pub voice: VoiceSlot,
    /// The written position this grace event attaches to.
    pub position: MeasurePosition,
    /// The order among grace events at the same position.
    pub sequence: u16,
    /// Whether the grace event is an acciaccatura or appoggiatura.
    pub kind: GraceKind,
    /// The notated value displayed for the grace event.
    pub written_value: WrittenValue,
}

impl GraceNoteDescription {
    /// Returns the identities and placement that views of this grace note share.
    pub fn source(&self) -> GraceNoteSource {
        GraceNoteSource {
            note: self.note,
            grace_event: self.grace_event,
            part: self.part,
            voice: self.voice,
            position: self.position,
            sequence: self.sequence,
            kind: self.kind,
            written_value: self.written_value,
        }
    }
}

/// What standard notation shows for the pitch or percussion identity of a note.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NotationPitch {
    /// A pitched or fretted note's written spelled pitch (with any override).
    Pitched(SpelledPitch),
    /// An unpitched percussion sound's stable identity and kit display name.
    Percussion {
        /// The stable drum sound identity.
        sound: PercussionSoundId,
        /// The sound name in the kit.
        name: Arc<str>,
    },
}

/// What standard notation shows for one note: its pitch or drum sound and rhythm.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NotationNote {
    /// The source note, its event and its rhythm.
    pub source: NoteSource,
    /// The written spelled pitch or unpitched percussion sound.
    pub pitch: NotationPitch,
    /// Playability or mapping diagnostics about the source note.
    pub diagnostics: Vec<Diagnostic>,
}

impl NotationNote {
    /// Returns the written spelled pitch, or `None` for unpitched percussion.
    pub fn written(&self) -> Option<SpelledPitch> {
        match self.pitch {
            NotationPitch::Pitched(written) => Some(written),
            NotationPitch::Percussion { .. } => None,
        }
    }

    /// Returns the percussion sound identity and name, or `None` for pitched
    /// notes.
    pub fn percussion(&self) -> Option<(PercussionSoundId, &str)> {
        match &self.pitch {
            NotationPitch::Percussion { sound, name } => Some((*sound, name)),
            NotationPitch::Pitched(_) => None,
        }
    }
}

/// What tablature shows for one fretted note: its string, relative fret and capo.
///
/// The part's [`InstrumentAssignment`](crate::InstrumentAssignment) gives the
/// tuning and highest fret of the staff. Non-fretted instruments produce no
/// tablature view.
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

/// The sounding target of one potential playback attack.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AttackSound {
    /// A pitched or fretted note, sounding at its derived MIDI note number.
    Pitched {
        /// The performed MIDI key. For a harmonic this comes from the touch fret.
        midi: u8,
    },
    /// An unpitched percussion sound, retaining its identity independently of
    /// its optional MIDI mapping.
    Percussion {
        /// The stable percussion sound identity.
        sound: PercussionSoundId,
        /// The mapped MIDI note number, or `None` when unmapped.
        midi: Option<u8>,
    },
}

/// One potential playback attack of a note, before repeats are expanded.
///
/// Each source note yields exactly one, however many views show it. Turning
/// attacks into performance occurrences and frames belongs to playback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PotentialAttack {
    /// The source note, its event and its rhythm.
    pub source: NoteSource,
    /// The sounding pitch or percussion target.
    pub sound: AttackSound,
}

impl PotentialAttack {
    /// Returns the derived MIDI note number, or `None` for an unmapped
    /// percussion sound.
    pub const fn midi(self) -> Option<u8> {
        match self.sound {
            AttackSound::Pitched { midi } => Some(midi),
            AttackSound::Percussion { midi, .. } => midi,
        }
    }

    /// Returns the percussion sound identity, or `None` for a pitched attack.
    pub const fn percussion_sound(self) -> Option<PercussionSoundId> {
        match self.sound {
            AttackSound::Percussion { sound, .. } => Some(sound),
            AttackSound::Pitched { .. } => None,
        }
    }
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
        let pitch = match &self.content {
            DescribedContent::Fretted { written, .. }
            | DescribedContent::Pitched { written, .. } => NotationPitch::Pitched(*written),
            DescribedContent::Percussion { sound, name, .. } => NotationPitch::Percussion {
                sound: *sound,
                name: Arc::clone(name),
            },
        };
        NotationNote {
            source: self.source(),
            pitch,
            diagnostics: self.diagnostics.clone(),
        }
    }

    /// Projects a fretted note for tablature, or returns `None` for non-fretted
    /// instruments (piano, clarinet, percussion).
    pub fn tablature(&self) -> Option<TabNote> {
        let DescribedContent::Fretted {
            fingering, capo, ..
        } = self.content
        else {
            return None;
        };
        Some(TabNote {
            source: self.source(),
            fingering,
            capo,
            diagnostics: self.diagnostics.clone(),
        })
    }

    /// Projects the note as its one potential playback attack, using the
    /// performed harmonic key when marked. The description retains the base pitch.
    pub fn attack(&self) -> PotentialAttack {
        let sound = match self.content {
            DescribedContent::Fretted {
                harmonic: Some(harmonic),
                ..
            } => AttackSound::Pitched {
                midi: harmonic.key(),
            },
            DescribedContent::Fretted { midi, .. } | DescribedContent::Pitched { midi, .. } => {
                AttackSound::Pitched { midi }
            }
            DescribedContent::Percussion { sound, midi, .. } => {
                AttackSound::Percussion { sound, midi }
            }
        };
        PotentialAttack {
            source: self.source(),
            sound,
        }
    }
}
