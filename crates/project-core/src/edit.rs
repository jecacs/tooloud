//! Proposed replacements of a source note from a tablature or notation edit.
//!
//! These calculations are pure. They read a project snapshot and return the
//! note an edit would produce, together with a preview of how every view would
//! show it. Nothing changes. A replacement is only a preview: it proves neither
//! that it is current nor that it is allowed, so a change is requested as a
//! command, which the service recomputes on its own snapshot. The replacement
//! keeps the identity of the note and its event, so its position and rhythm
//! stay as they were.
//!
//! The part's [`InstrumentAssignment`] supplies the tuning, capo, fretboard,
//! transposition or percussion kit, and [`KeySignature`] spells a pitch chosen
//! by fret. No rule is repeated here. The [`CommandService`](crate::CommandService)
//! applies the same functions to its own snapshot when it commits an edit, so
//! a proposal and a committed command always produce the same note.

use std::fmt;

use crate::project::derive_description;
use crate::score::NoteInContext;
use crate::validation::{checked_harmonic, note_facts, written_pitch};
use crate::{
    Capo, Fingering, Fret, FrettedInstrument, FrettedNote, InstrumentAssignment, KeySignature,
    Note, NoteContent, NoteDescription, NoteId, PartId, PercussionSoundId, PitchedInstrument,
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
    /// The note can take the pitch directly (keeping its string for fretted
    /// instruments, or directly for non-fretted pitched instruments).
    Replacement(NoteReplacement),
    /// The selected string of a fretted instrument cannot play the pitch
    /// with its articulation. Eligible alternatives are listed, string 1 first.
    /// Choose a string and call [`Project::propose_written_pitch_on`].
    ChooseString(Vec<Fingering>),
    /// No string can play the pitch with the fretted instrument's capo and
    /// frets.
    Unplayable,
}

/// An edit request that cannot become a valid note.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditError {
    /// The project has no note with this identity.
    UnknownNote(NoteId),
    /// The operation does not apply to this instrument family (for example,
    /// asking for a fret edit on piano, or a written pitch on percussion).
    WrongInstrumentKind,
    /// The same fretted tone would carry more than one mark.
    ConflictingFrettedMarks(NoteId),
    /// A bend requires a playable stopped pitch.
    InvalidBendTarget(NoteId),
    /// The bend would send the note's pitch above MIDI 127.
    BendPitchOutOfRange(NoteId),
    /// An articulation needs a consistent stop and a playable harmonic touch.
    InvalidArticulationTarget(NoteId),
    /// The performed harmonic pitch exceeds MIDI 127.
    HarmonicPitchOutOfRange(NoteId),
    /// The note would become too short for two picked attacks.
    TremoloPickingTooShort(NoteId),
    /// A move preserving the base pitch would change the harmonic key.
    HarmonicKeyChanged(NoteId),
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
    /// The percussion kit does not define this sound identity.
    UnknownPercussionSound(PercussionSoundId),
}

impl fmt::Display for EditError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownNote(note) => write!(formatter, "the project has no note {note:?}"),
            Self::WrongInstrumentKind => formatter
                .write_str("the requested edit does not apply to this part's instrument kind"),
            Self::ConflictingFrettedMarks(note) => write!(
                formatter,
                "fretted note {note:?} can carry only one mark. Clear the existing mark first."
            ),
            Self::InvalidBendTarget(note) => {
                write!(formatter, "a bend on note {note:?} needs a playable stopped pitch")
            }
            Self::BendPitchOutOfRange(note) => {
                write!(formatter, "a bend on note {note:?} would exceed MIDI 127")
            }
            Self::InvalidArticulationTarget(note) => write!(
                formatter,
                "the articulation on note {note:?} needs a playable stop and, for a harmonic, a valid touch fret. Clear the mark first to use this stop."
            ),
            Self::HarmonicPitchOutOfRange(note) => {
                write!(formatter, "the harmonic on note {note:?} would exceed MIDI 127")
            }
            Self::TremoloPickingTooShort(note) => write!(
                formatter,
                "tremolo picking on note {note:?} needs a duration longer than the picking interval"
            ),
            Self::HarmonicKeyChanged(note) => write!(
                formatter,
                "this stop would change the harmonic key of note {note:?}. Choose a compatible stop or clear the mark first."
            ),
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
            Self::UnknownPercussionSound(sound) => write!(
                formatter,
                "percussion sound {sound:?} is not defined in the kit"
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
    /// An existing mark stays attached and must fit the new stopped pitch.
    /// A new stop at the same base pitch must preserve the performed harmonic key.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::UnknownNote`], [`EditError::WrongInstrumentKind`],
    /// [`EditError::StringNotOnInstrument`], [`EditError::FretOutOfRange`],
    /// [`EditError::UnrepresentableSoundingPitch`] or
    /// [`EditError::UnrepresentableWrittenPitch`], [`EditError::InvalidBendTarget`]
    /// or [`EditError::BendPitchOutOfRange`]. A fretted articulation can also
    /// return [`EditError::InvalidArticulationTarget`],
    /// [`EditError::HarmonicPitchOutOfRange`] or [`EditError::HarmonicKeyChanged`].
    pub fn propose_fret_edit(
        &self,
        note: NoteId,
        fingering: Fingering,
        key: KeySignature,
    ) -> Result<NoteReplacement, EditError> {
        let entry = self.find_note(note).ok_or(EditError::UnknownNote(note))?;
        let replacement = refretted(
            entry.part.id(),
            entry.part.instrument(),
            entry.note,
            fingering,
            key,
        )?;
        replace(&entry, replacement)
    }

    /// Proposes the note that a notation edit to `written` would produce.
    ///
    /// The sounding pitch derives from `written` through the instrument's
    /// transposition and keeps its spelling. For a non-fretted pitched
    /// instrument (such as piano or clarinet), this directly returns a
    /// [`WrittenPitchEdit::Replacement`]. For a fretted instrument, when the
    /// selected string remains eligible the note keeps its string. The other
    /// choices preserve compatibility with the current mark, including the
    /// performed harmonic key for an edit that preserves the base pitch.
    /// Confirming the written pitch that the views already show, with the same
    /// spelling, keeps the note's sounding spelling and written override.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::UnknownNote`], [`EditError::WrongInstrumentKind`],
    /// [`EditError::UnrepresentableSoundingPitch`],
    /// [`EditError::UnrepresentableWrittenPitch`], [`EditError::InvalidBendTarget`]
    /// or [`EditError::BendPitchOutOfRange`]. A fretted articulation can also
    /// return [`EditError::InvalidArticulationTarget`],
    /// [`EditError::HarmonicPitchOutOfRange`] or [`EditError::HarmonicKeyChanged`].
    pub fn propose_written_pitch(
        &self,
        note: NoteId,
        written: SpelledPitch,
    ) -> Result<WrittenPitchEdit, EditError> {
        let entry = self.find_note(note).ok_or(EditError::UnknownNote(note))?;
        Ok(
            match rewritten(
                entry.part.id(),
                entry.part.instrument(),
                entry.note,
                written,
            )? {
                Rewritten::Note(replacement) => {
                    WrittenPitchEdit::Replacement(replace(&entry, replacement)?)
                }
                Rewritten::ChooseString(choices) => WrittenPitchEdit::ChooseString(choices),
                Rewritten::Unplayable => WrittenPitchEdit::Unplayable,
            },
        )
    }

    /// Proposes the note that a notation edit to `written` would produce on an
    /// explicitly chosen string of a fretted instrument, for example after
    /// [`WrittenPitchEdit::ChooseString`].
    ///
    /// # Errors
    ///
    /// Returns [`EditError::UnknownNote`], [`EditError::WrongInstrumentKind`],
    /// [`EditError::UnrepresentableSoundingPitch`],
    /// [`EditError::StringNotOnInstrument`], [`EditError::StringCannotPlay`],
    /// [`EditError::UnrepresentableWrittenPitch`], [`EditError::InvalidBendTarget`]
    /// or [`EditError::BendPitchOutOfRange`]. A fretted articulation can also
    /// return [`EditError::InvalidArticulationTarget`],
    /// [`EditError::HarmonicPitchOutOfRange`] or [`EditError::HarmonicKeyChanged`].
    pub fn propose_written_pitch_on(
        &self,
        note: NoteId,
        written: SpelledPitch,
        string: StringNumber,
    ) -> Result<NoteReplacement, EditError> {
        let entry = self.find_note(note).ok_or(EditError::UnknownNote(note))?;
        let replacement = rewritten_on(
            entry.part.id(),
            entry.part.instrument(),
            entry.note,
            written,
            string,
        )?;
        replace(&entry, replacement)
    }
}

/// What a written-pitch edit makes of a note without a newly named string.
pub(crate) enum Rewritten {
    /// The note takes the pitch directly.
    Note(Note),
    /// The current string of a fretted instrument cannot play the pitch, but
    /// these can, string 1 first. The list is never empty.
    ChooseString(Vec<Fingering>),
    /// No string of a fretted instrument can play the pitch.
    Unplayable,
}

/// Returns the note a tablature edit of `current` to `fingering` produces.
pub(crate) fn refretted(
    _part: PartId,
    instrument: &InstrumentAssignment,
    current: &Note,
    fingering: Fingering,
    key: KeySignature,
) -> Result<Note, EditError> {
    let (InstrumentAssignment::Fretted(fretted), NoteContent::Fretted(entry)) =
        (instrument, current.content())
    else {
        return Err(EditError::WrongInstrumentKind);
    };
    let stopped = stopped_midi(fretted, fingering)?;
    check_articulated_move(current.id(), entry, fretted, fretted, stopped, fingering)?;
    if stopped == entry.sounding().midi() {
        return Ok(restrung(current, fingering));
    }
    let sounding = spell_stopped_pitch(stopped, key)?;
    let fretted = entry.with_stop_at_pitch(sounding, fingering);
    Ok(Note::new(current.id(), NoteContent::Fretted(fretted)))
}

/// Returns a new fretted note that sounds the pitch its stop gives, spelled by
/// `key`.
pub(crate) fn fretted(
    instrument: &InstrumentAssignment,
    id: NoteId,
    fingering: Fingering,
    key: KeySignature,
) -> Result<Note, EditError> {
    let InstrumentAssignment::Fretted(fretted) = instrument else {
        return Err(EditError::WrongInstrumentKind);
    };
    let stopped = stopped_midi(fretted, fingering)?;
    let sounding = spell_stopped_pitch(stopped, key)?;
    Ok(Note::fretted(id, sounding, fingering))
}

/// Returns what a notation edit of `current` to `written` produces.
pub(crate) fn rewritten(
    part: PartId,
    instrument: &InstrumentAssignment,
    current: &Note,
    written: SpelledPitch,
) -> Result<Rewritten, EditError> {
    match (instrument, current.content()) {
        (InstrumentAssignment::Fretted(fretted), NoteContent::Fretted(entry)) => {
            let sounding = fretted
                .sounding_pitch(written)
                .ok_or(EditError::UnrepresentableSoundingPitch)?;
            let string = entry.fingering().string();
            let check = |stop| {
                check_articulated_move(current.id(), entry, fretted, fretted, sounding.midi(), stop)
            };
            let mut refused = None;
            if let Some(fret) = fretted.fret_for(string, sounding.midi()) {
                let fingering = Fingering::new(string, fret);
                match check(fingering) {
                    Ok(()) => {
                        let note = fretted_written_replacement(
                            part,
                            instrument,
                            fretted,
                            current,
                            written,
                            entry.with_stop_at_pitch(sounding, fingering),
                        );
                        return Ok(Rewritten::Note(note));
                    }
                    Err(error) => refused = Some(error),
                }
            }
            let mut choices = fretted.fingerings_for(sounding.midi());
            choices.retain(|&stop| match check(stop) {
                Ok(()) => true,
                Err(error) => {
                    refused.get_or_insert(error);
                    false
                }
            });
            match (choices.is_empty(), refused) {
                (true, Some(error)) => Err(error),
                (true, None) => Ok(Rewritten::Unplayable),
                (false, _) => Ok(Rewritten::ChooseString(choices)),
            }
        }
        (InstrumentAssignment::Pitched(pitched), NoteContent::Pitched(_)) => {
            let sounding = pitched
                .sounding_pitch(written)
                .ok_or(EditError::UnrepresentableSoundingPitch)?;
            if written_pitch(part, instrument, current).ok() == Some(written) {
                return Ok(Rewritten::Note(current.clone()));
            }
            let note = pitched_as_written(*pitched, Note::pitched(current.id(), sounding), written);
            Ok(Rewritten::Note(note))
        }
        _ => Err(EditError::WrongInstrumentKind),
    }
}

/// Returns the note a notation edit of `current` to `written` produces on a
/// chosen string of a fretted instrument.
pub(crate) fn rewritten_on(
    part: PartId,
    instrument: &InstrumentAssignment,
    current: &Note,
    written: SpelledPitch,
    string: StringNumber,
) -> Result<Note, EditError> {
    let (InstrumentAssignment::Fretted(fretted), NoteContent::Fretted(entry)) =
        (instrument, current.content())
    else {
        return Err(EditError::WrongInstrumentKind);
    };
    let (sounding, fingering) = stop_on(fretted, written, string)?;
    check_articulated_move(
        current.id(),
        entry,
        fretted,
        fretted,
        sounding.midi(),
        fingering,
    )?;
    Ok(fretted_written_replacement(
        part,
        instrument,
        fretted,
        current,
        written,
        entry.with_stop_at_pitch(sounding, fingering),
    ))
}

/// Returns a new fretted note that plays `written` on a chosen string, keeping
/// the requested spelling.
pub(crate) fn written_note(
    instrument: &InstrumentAssignment,
    id: NoteId,
    written: SpelledPitch,
    string: StringNumber,
) -> Result<Note, EditError> {
    let InstrumentAssignment::Fretted(fretted) = instrument else {
        return Err(EditError::WrongInstrumentKind);
    };
    let (sounding, fingering) = stop_on(fretted, written, string)?;
    Ok(fretted_as_written(
        fretted,
        Note::fretted(id, sounding, fingering),
        written,
    ))
}

/// Returns a new non-fretted pitched note from its written pitch, applying the
/// instrument's transposition once and preserving spelling.
pub(crate) fn pitched_note(
    instrument: &InstrumentAssignment,
    id: NoteId,
    written: SpelledPitch,
) -> Result<Note, EditError> {
    let InstrumentAssignment::Pitched(pitched) = instrument else {
        return Err(EditError::WrongInstrumentKind);
    };
    let sounding = pitched
        .sounding_pitch(written)
        .ok_or(EditError::UnrepresentableSoundingPitch)?;
    Ok(pitched_as_written(
        *pitched,
        Note::pitched(id, sounding),
        written,
    ))
}

/// Returns a new unpitched percussion note after checking the kit defines
/// `sound`.
pub(crate) fn percussion_note(
    instrument: &InstrumentAssignment,
    id: NoteId,
    sound: PercussionSoundId,
) -> Result<Note, EditError> {
    let InstrumentAssignment::Percussion(kit) = instrument else {
        return Err(EditError::WrongInstrumentKind);
    };
    if kit.sound(sound).is_none() {
        return Err(EditError::UnknownPercussionSound(sound));
    }
    Ok(Note::percussion(id, sound))
}

/// Retunes one fretted note while preserving its string and relative fret.
///
/// - If the note's string does not exist on `new_instrument`, fails with
///   [`EditError::StringNotOnInstrument`].
/// - If the note's previous stop was already inconsistent with its stored
///   sounding pitch, the stored sounding pitch and fingering are preserved so
///   its imported diagnostic survives; a stale written override under a new
///   transposition is dropped.
/// - Otherwise, if the new stopped pitch equals the old one, the note keeps
///   its exact spelling and override; if the stopped pitch changed, `key`
///   spells the new pitch (keeping the fingering even past the fretboard so
///   representable `FretOutOfRange` diagnostics survive under `Report` and
///   roll back under `Require`).
pub(crate) fn retune_note_preserve_frets(
    old_instrument: &FrettedInstrument,
    new_instrument: &FrettedInstrument,
    current: &Note,
    key: KeySignature,
) -> Result<Note, EditError> {
    let NoteContent::Fretted(entry) = current.content() else {
        return Err(EditError::WrongInstrumentKind);
    };
    let fingering = entry.fingering();
    let new_stopped = new_instrument
        .stopped_pitch_number(fingering)
        .ok_or_else(|| missing_string(new_instrument, fingering.string()))?;
    let old_stopped = old_instrument.stopped_pitch_number(fingering);
    let was_consistent = old_stopped == Some(u16::from(entry.sounding().midi()));

    let updated = if !was_consistent {
        // Keep imported sounding pitch and fingering intact.
        drop_invalid_override(new_instrument, current.clone())
    } else if new_stopped == u16::from(entry.sounding().midi()) {
        drop_invalid_override(new_instrument, current.clone())
    } else {
        let midi = u8::try_from(new_stopped)
            .ok()
            .filter(|midi| *midi <= 127)
            .ok_or(EditError::UnrepresentableSoundingPitch)?;
        let sounding = spell_stopped_pitch(midi, key)?;
        let fretted = entry.with_stop_at_pitch(sounding, fingering);
        Note::new(current.id(), NoteContent::Fretted(fretted))
    };
    Ok(updated)
}

/// Outcome of adapting one fretted note under `RetunePolicy::PreservePitches`.
pub(crate) enum RetunedPitchNote {
    /// Note updated (or preserved with representable diagnostic if no string
    /// on the new neck can play its pitch).
    Note(Note),
    /// Current string cannot play the pitch, and these stops can, string 1
    /// first. Caller must supply an explicit string choice.
    Ambiguous {
        note: NoteId,
        sounding: SpelledPitch,
        choices: Vec<Fingering>,
    },
}

/// Retunes one fretted note while preserving its spelled sounding pitch.
pub(crate) fn retune_note_preserve_pitches(
    old_instrument: &FrettedInstrument,
    new_instrument: &FrettedInstrument,
    current: &Note,
    explicit_string: Option<StringNumber>,
) -> Result<RetunedPitchNote, EditError> {
    let NoteContent::Fretted(entry) = current.content() else {
        return Err(EditError::WrongInstrumentKind);
    };
    let sounding = entry.sounding();
    let check = |fingering| {
        check_articulated_move(
            current.id(),
            entry,
            old_instrument,
            new_instrument,
            sounding.midi(),
            fingering,
        )
    };
    if let Some(string) = explicit_string {
        if new_instrument.tuning().open_string(string).is_none() {
            return Err(missing_string(new_instrument, string));
        }
        let fret = new_instrument
            .fret_for(string, sounding.midi())
            .ok_or(EditError::StringCannotPlay { string })?;
        let fingering = Fingering::new(string, fret);
        check(fingering)?;
        let moved = restrung(current, fingering);
        return Ok(RetunedPitchNote::Note(drop_invalid_override(
            new_instrument,
            moved,
        )));
    }

    let old_stopped = old_instrument.stopped_pitch_number(entry.fingering());
    let was_consistent = old_stopped == Some(u16::from(sounding.midi()));
    if !was_consistent
        && new_instrument
            .tuning()
            .open_string(entry.fingering().string())
            .is_some()
    {
        // Preserve imported inconsistent fingering and its diagnostic.
        return Ok(RetunedPitchNote::Note(drop_invalid_override(
            new_instrument,
            current.clone(),
        )));
    }

    let current_string = entry.fingering().string();
    let mut refused = None;
    if let Some(fret) = new_instrument.fret_for(current_string, sounding.midi()) {
        let fingering = Fingering::new(current_string, fret);
        match check(fingering) {
            Ok(()) => {
                let moved = restrung(current, fingering);
                return Ok(RetunedPitchNote::Note(drop_invalid_override(
                    new_instrument,
                    moved,
                )));
            }
            Err(error) => refused = Some(error),
        }
    }

    let mut choices = new_instrument.fingerings_for(sounding.midi());
    if entry
        .articulation()
        .is_some_and(crate::FrettedArticulation::requires_playable_stop)
    {
        choices.retain(|&stop| match check(stop) {
            Ok(()) => true,
            Err(error) => {
                refused.get_or_insert(error);
                false
            }
        });
        if choices.is_empty() {
            return Err(refused.unwrap_or(EditError::InvalidArticulationTarget(current.id())));
        }
    }
    if !choices.is_empty() {
        return Ok(RetunedPitchNote::Ambiguous {
            note: current.id(),
            sounding,
            choices,
        });
    }

    // No string can play this pitch within the new fretboard. If the current
    // string still exists on the instrument, keep the stored fingering so
    // `Report` preserves it with a diagnostic and `Require` rolls back.
    if new_instrument
        .tuning()
        .open_string(current_string)
        .is_some()
    {
        Ok(RetunedPitchNote::Note(drop_invalid_override(
            new_instrument,
            current.clone(),
        )))
    } else {
        Err(missing_string(new_instrument, current_string))
    }
}

/// Checks the retained articulation and compares harmonic keys only when the
/// move preserves the base pitch.
fn check_articulated_move(
    note: NoteId,
    current: FrettedNote,
    old: &FrettedInstrument,
    new: &FrettedInstrument,
    midi: u8,
    stop: Fingering,
) -> Result<(), EditError> {
    let articulation = current.articulation();
    let candidate = checked_harmonic(new, note, articulation, midi, stop).map_err(edit_error)?;
    if let Some(candidate) = candidate
        && midi == current.sounding().midi()
    {
        let original = checked_harmonic(old, note, articulation, midi, current.fingering())
            .map_err(edit_error)?;
        if original.is_some_and(|harmonic| harmonic.key() != candidate.key()) {
            return Err(EditError::HarmonicKeyChanged(note));
        }
    }
    Ok(())
}

/// Drops a written override if it no longer matches the new transposition's
/// written pitch number.
fn drop_invalid_override(instrument: &FrettedInstrument, note: Note) -> Note {
    let NoteContent::Fretted(entry) = note.content() else {
        return note;
    };
    match entry.written_override() {
        Some(written)
            if i32::from(written.midi()) != instrument.written_pitch_number(entry.sounding()) =>
        {
            Note::new(
                note.id(),
                NoteContent::Fretted(entry.without_written_override()),
            )
        }
        _ => note,
    }
}

/// Checks that an instrument can show a note: its content kind matches, its
/// string or percussion sound exists, its written pitch is representable and
/// any bend or articulation fits the stopped pitch.
/// Returns the note unchanged.
pub(crate) fn checked(
    part: PartId,
    instrument: &InstrumentAssignment,
    note: Note,
) -> Result<Note, EditError> {
    note_facts(part, instrument, &note).map_err(edit_error)?;
    Ok(note)
}

/// Returns the MIDI note number that a stop sounds on a fretted instrument.
fn stopped_midi(instrument: &FrettedInstrument, fingering: Fingering) -> Result<u8, EditError> {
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

/// Spells a stopped pitch in the concert key.
fn spell_stopped_pitch(midi: u8, key: KeySignature) -> Result<SpelledPitch, EditError> {
    key.spell(midi)
        .ok_or(EditError::UnrepresentableSoundingPitch)
}

/// Finds the stop on a chosen string for a requested written pitch.
fn stop_on(
    instrument: &FrettedInstrument,
    written: SpelledPitch,
    string: StringNumber,
) -> Result<(SpelledPitch, Fingering), EditError> {
    let sounding = instrument
        .sounding_pitch(written)
        .ok_or(EditError::UnrepresentableSoundingPitch)?;
    if instrument.tuning().open_string(string).is_none() {
        return Err(missing_string(instrument, string));
    }
    let fret = instrument
        .fret_for(string, sounding.midi())
        .ok_or(EditError::StringCannotPlay { string })?;
    Ok((sounding, Fingering::new(string, fret)))
}

fn missing_string(instrument: &FrettedInstrument, string: StringNumber) -> EditError {
    EditError::StringNotOnInstrument {
        string,
        string_count: instrument.tuning().open_strings().len(),
    }
}

/// Builds a replacement for a requested written pitch on a chosen stop.
fn fretted_written_replacement(
    part: PartId,
    instrument: &InstrumentAssignment,
    fretted: &FrettedInstrument,
    current: &Note,
    written: SpelledPitch,
    replacement: FrettedNote,
) -> Note {
    if written_pitch(part, instrument, current).ok() == Some(written) {
        restrung(current, replacement.fingering())
    } else {
        fretted_as_written(
            fretted,
            Note::new(current.id(), NoteContent::Fretted(replacement)),
            written,
        )
    }
}

fn fretted_as_written(instrument: &FrettedInstrument, note: Note, written: SpelledPitch) -> Note {
    if note.sounding().and_then(|s| instrument.written_pitch(s)) == Some(written) {
        note
    } else {
        note.with_written_override(written)
            .expect("fretted notes accept written overrides")
    }
}

fn pitched_as_written(instrument: PitchedInstrument, note: Note, written: SpelledPitch) -> Note {
    if note.sounding().and_then(|s| instrument.written_pitch(s)) == Some(written) {
        note
    } else {
        note.with_written_override(written)
            .expect("pitched notes accept written overrides")
    }
}

/// Moves a fretted note to another stop and keeps its sounding spelling and
/// override.
fn restrung(note: &Note, fingering: Fingering) -> Note {
    let NoteContent::Fretted(entry) = note.content() else {
        return note.clone();
    };
    Note::new(
        note.id(),
        NoteContent::Fretted(entry.with_fingering(fingering)),
    )
}

/// Pairs a replacement note with its description in place of the source note.
fn replace(entry: &NoteInContext<'_>, note: Note) -> Result<NoteReplacement, EditError> {
    let in_place = NoteInContext {
        note: &note,
        ..*entry
    };
    let preview = derive_description(&in_place).map_err(edit_error)?;
    Ok(NoteReplacement {
        note,
        preview: Box::new(preview),
    })
}

/// Names the edit failure behind a note that an instrument cannot show.
fn edit_error(error: StructureError) -> EditError {
    match error {
        StructureError::StringNotOnInstrument {
            string,
            string_count,
            ..
        } => EditError::StringNotOnInstrument {
            string,
            string_count,
        },
        StructureError::NoteInstrumentMismatch { .. } => EditError::WrongInstrumentKind,
        StructureError::ConflictingFrettedMarks(note) => EditError::ConflictingFrettedMarks(note),
        StructureError::InvalidBendTarget(note) => EditError::InvalidBendTarget(note),
        StructureError::BendPitchOutOfRange(note) => EditError::BendPitchOutOfRange(note),
        StructureError::InvalidArticulationTarget(note) => {
            EditError::InvalidArticulationTarget(note)
        }
        StructureError::HarmonicPitchOutOfRange(note) => EditError::HarmonicPitchOutOfRange(note),
        StructureError::UnknownPercussionSound { sound, .. } => {
            EditError::UnknownPercussionSound(sound)
        }
        // The edits check the string and kind first and add an override only
        // when it names the same pitch, so only the written pitch can still fail.
        _ => EditError::UnrepresentableWrittenPitch,
    }
}
