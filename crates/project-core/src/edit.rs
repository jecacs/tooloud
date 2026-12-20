//! Proposed replacements of a source note from a tablature or notation edit.
//!
//! These calculations are pure. They read a project snapshot and return the
//! note an edit would produce, together with a preview of how every view would
//! show it. Nothing changes until a command builds a new project from the
//! replacement. The replacement keeps the identity of the note and its event,
//! so its position and rhythm stay as they were.
//!
//! The part's [`InstrumentAssignment`] supplies the tuning, capo, fretboard
//! and transposition, and [`KeySignature`] spells a pitch chosen by fret. No
//! rule is repeated here.

use std::fmt;

use crate::project::derive_description;
use crate::score::NoteInContext;
use crate::validation::written_pitch;
use crate::{
    Capo, Fingering, Fret, InstrumentAssignment, KeySignature, Note, NoteDescription, NoteId,
    Project, SpelledPitch, StringNumber, StructureError,
};

/// A proposed replacement of one source note. Nothing has changed yet.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NoteReplacement {
    note: Note,
    // Boxed so that every outcome of an edit stays small to move, whichever
    // variant it holds. A proposal allocates this once.
    preview: Box<NoteDescription>,
}

impl NoteReplacement {
    /// Returns the replacement note, which keeps the source note's identity.
    pub fn note(&self) -> &Note {
        &self.note
    }

    /// Returns how every view would show the note after the replacement. The
    /// event, position and rhythm are those of the source note.
    pub fn preview(&self) -> &NoteDescription {
        &self.preview
    }
}

/// The outcome of asking for a new written pitch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WrittenPitchEdit {
    /// The selected string plays the pitch, so the note keeps its string.
    Replacement(NoteReplacement),
    /// The selected string cannot play the pitch, but these can, string 1
    /// first. The list is never empty. Choose a string and call
    /// [`Project::propose_written_pitch_on`].
    ChooseString(Vec<Fingering>),
    /// No string can play the pitch with the instrument's capo and frets.
    Unplayable,
}

/// An edit request that cannot become a valid note.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditError {
    /// The project has no note with this identity.
    UnknownNote(NoteId),
    /// The instrument does not have the requested string.
    StringNotOnInstrument {
        /// The requested string.
        string: StringNumber,
        /// The number of strings on the instrument.
        string_count: usize,
    },
    /// The capo plus the requested fret reach past the highest fret.
    FretOutOfRange {
        /// The requested string and relative fret.
        fingering: Fingering,
        /// The capo of the instrument.
        capo: Capo,
        /// The highest physical fret of the instrument.
        highest_fret: Fret,
    },
    /// The requested stop or written pitch would sound outside MIDI 0 to 127,
    /// or would need more than a double sharp or flat.
    UnrepresentableSoundingPitch,
    /// The resulting written pitch would lie outside MIDI 0 to 127, or would
    /// need more than a double sharp or flat.
    UnrepresentableWrittenPitch,
    /// The chosen string cannot play the requested pitch within the fretboard.
    StringCannotPlay {
        /// The chosen string.
        string: StringNumber,
    },
}

impl fmt::Display for EditError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownNote(note) => write!(formatter, "the project has no note {note:?}"),
            Self::StringNotOnInstrument {
                string,
                string_count,
            } => write!(
                formatter,
                "string {} does not exist on an instrument with {string_count} strings",
                string.get()
            ),
            Self::FretOutOfRange {
                fingering,
                capo,
                highest_fret,
            } => write!(
                formatter,
                "fret {} above a capo at fret {} lies past the highest fret {}",
                fingering.fret().get(),
                capo.fret(),
                highest_fret.get()
            ),
            Self::UnrepresentableSoundingPitch => formatter.write_str(
                "the sounding pitch needs more than a double sharp or flat, or lies outside MIDI 0 to 127",
            ),
            Self::UnrepresentableWrittenPitch => formatter.write_str(
                "the written pitch needs more than a double sharp or flat, or lies outside MIDI 0 to 127",
            ),
            Self::StringCannotPlay { string } => write!(
                formatter,
                "string {} cannot play the requested pitch within the fretboard",
                string.get()
            ),
        }
    }
}

impl std::error::Error for EditError {}

impl Project {
    /// Proposes the note that a tablature edit to `fingering` would produce.
    ///
    /// The new stop sounds its open string raised by the capo and the relative
    /// fret. When that is the note's current pitch, the note keeps its
    /// spelling and any written override. Otherwise `key` spells the new pitch
    /// and the override, which named the old pitch, is dropped. The project is
    /// not changed. The cost is one search for the note.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::UnknownNote`], [`EditError::StringNotOnInstrument`],
    /// [`EditError::FretOutOfRange`], [`EditError::UnrepresentableSoundingPitch`]
    /// or [`EditError::UnrepresentableWrittenPitch`].
    pub fn propose_fret_edit(
        &self,
        note: NoteId,
        fingering: Fingering,
        key: KeySignature,
    ) -> Result<NoteReplacement, EditError> {
        let entry = self.find_note(note).ok_or(EditError::UnknownNote(note))?;
        let stopped = stopped_midi(entry.part.instrument(), fingering)?;
        let current = entry.note;
        let replacement = if stopped == current.sounding().midi() {
            restrung(current, fingering)
        } else {
            let sounding = key
                .spell(stopped)
                .ok_or(EditError::UnrepresentableSoundingPitch)?;
            Note::new(current.id(), sounding, fingering)
        };
        replace(&entry, replacement)
    }

    /// Proposes the note that a notation edit to `written` would produce.
    ///
    /// The sounding pitch derives from `written` through the instrument's
    /// transposition and keeps its spelling. When the selected string plays it
    /// within the fretboard, the note keeps its string. Otherwise the outcome
    /// lists the strings that can play it, or reports it unplayable. Nothing
    /// is chosen or changed on the caller's behalf. Confirming the written
    /// pitch that the views already show, with the same spelling, keeps the
    /// note's sounding spelling and written override. A note whose stop
    /// already sounds its pitch within the fretboard comes back unchanged.
    /// Otherwise the stop is found as for any other written pitch. The cost
    /// is one search for the note and one check per string.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::UnknownNote`],
    /// [`EditError::UnrepresentableSoundingPitch`] or
    /// [`EditError::UnrepresentableWrittenPitch`].
    pub fn propose_written_pitch(
        &self,
        note: NoteId,
        written: SpelledPitch,
    ) -> Result<WrittenPitchEdit, EditError> {
        let entry = self.find_note(note).ok_or(EditError::UnknownNote(note))?;
        let instrument = entry.part.instrument();
        let sounding = instrument
            .sounding_pitch(written)
            .ok_or(EditError::UnrepresentableSoundingPitch)?;
        let string = entry.note.fingering().string();
        if let Some(fret) = instrument.fret_for(string, sounding.midi()) {
            let fingering = Fingering::new(string, fret);
            let replacement = written_replacement(&entry, written, sounding, fingering)?;
            return Ok(WrittenPitchEdit::Replacement(replacement));
        }
        let choices = instrument.fingerings_for(sounding.midi());
        Ok(if choices.is_empty() {
            WrittenPitchEdit::Unplayable
        } else {
            WrittenPitchEdit::ChooseString(choices)
        })
    }

    /// Proposes the note that a notation edit to `written` would produce on an
    /// explicitly chosen string, for example after
    /// [`WrittenPitchEdit::ChooseString`].
    ///
    /// As in [`Project::propose_written_pitch`], confirming the written pitch
    /// that the views already show keeps the note's sounding spelling and
    /// written override, so only the stop may change.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::UnknownNote`],
    /// [`EditError::UnrepresentableSoundingPitch`],
    /// [`EditError::StringNotOnInstrument`], [`EditError::StringCannotPlay`] or
    /// [`EditError::UnrepresentableWrittenPitch`].
    pub fn propose_written_pitch_on(
        &self,
        note: NoteId,
        written: SpelledPitch,
        string: StringNumber,
    ) -> Result<NoteReplacement, EditError> {
        let entry = self.find_note(note).ok_or(EditError::UnknownNote(note))?;
        let instrument = entry.part.instrument();
        let sounding = instrument
            .sounding_pitch(written)
            .ok_or(EditError::UnrepresentableSoundingPitch)?;
        if instrument.tuning().open_string(string).is_none() {
            return Err(missing_string(instrument, string));
        }
        let fret = instrument
            .fret_for(string, sounding.midi())
            .ok_or(EditError::StringCannotPlay { string })?;
        written_replacement(&entry, written, sounding, Fingering::new(string, fret))
    }
}

/// Returns the MIDI note number that a stop sounds on an instrument.
fn stopped_midi(instrument: &InstrumentAssignment, fingering: Fingering) -> Result<u8, EditError> {
    let stopped = instrument
        .stopped_pitch_number(fingering)
        .ok_or_else(|| missing_string(instrument, fingering.string()))?;
    if !instrument.fits_fretboard(fingering.fret()) {
        return Err(EditError::FretOutOfRange {
            fingering,
            capo: instrument.capo(),
            highest_fret: instrument.highest_fret(),
        });
    }
    u8::try_from(stopped)
        .ok()
        .filter(|midi| *midi <= 127)
        .ok_or(EditError::UnrepresentableSoundingPitch)
}

fn missing_string(instrument: &InstrumentAssignment, string: StringNumber) -> EditError {
    EditError::StringNotOnInstrument {
        string,
        string_count: instrument.tuning().open_strings().len(),
    }
}

/// Builds a replacement for a requested written pitch on a chosen stop.
///
/// Asking for the written pitch the views already show, in the same spelling,
/// is no respelling: the note keeps its sounding spelling and override, and
/// only its stop may change, exactly as a tablature edit to that stop would.
/// Comparing only the pitch would lose a deliberate enharmonic respelling, so
/// the whole spelling must match. Any other request takes the requested
/// spelling. The transposition gives it back whenever it can spell it, and
/// otherwise the request becomes the written override, which names the same
/// pitch.
fn written_replacement(
    entry: &NoteInContext<'_>,
    written: SpelledPitch,
    sounding: SpelledPitch,
    fingering: Fingering,
) -> Result<NoteReplacement, EditError> {
    let instrument = entry.part.instrument();
    let current = entry.note;
    let note = if written_pitch(instrument, current).ok() == Some(written) {
        restrung(current, fingering)
    } else {
        let respelled = Note::new(current.id(), sounding, fingering);
        if instrument.written_pitch(sounding) == Some(written) {
            respelled
        } else {
            respelled.with_written_override(written)
        }
    };
    replace(entry, note)
}

/// Moves a note to another stop and keeps its sounding spelling and override.
fn restrung(note: &Note, fingering: Fingering) -> Note {
    let moved = Note::new(note.id(), note.sounding(), fingering);
    match note.written_override() {
        Some(written) => moved.with_written_override(written),
        None => moved,
    }
}

/// Pairs a replacement note with its description in place of the source note.
fn replace(entry: &NoteInContext<'_>, note: Note) -> Result<NoteReplacement, EditError> {
    let in_place = NoteInContext {
        note: &note,
        ..*entry
    };
    let preview = derive_description(&in_place).map_err(|error| match error {
        StructureError::StringNotOnInstrument {
            string,
            string_count,
            ..
        } => EditError::StringNotOnInstrument {
            string,
            string_count,
        },
        // The edits check the string first and add an override only when it
        // names the same pitch, so only the written pitch can still fail.
        _ => EditError::UnrepresentableWrittenPitch,
    })?;
    Ok(NoteReplacement {
        note,
        preview: Box::new(preview),
    })
}
