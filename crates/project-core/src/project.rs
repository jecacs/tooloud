//! The project aggregate: one validated, immutable snapshot.

use std::sync::Arc;

use crate::score::NoteInContext;
use crate::validation::{note_facts, validate};
use crate::{
    Capo, EventId, Fingering, LocalOffset, MeasurePosition, NoteId, OrdinaryLength, PartId,
    ProjectId, Score, SpelledPitch, StructureError, Timeline, VoiceSlot, WrittenValue,
};

/// A playability finding about musical data that is valid and kept as it is.
///
/// A diagnostic never rejects a project. It reports music that a player would
/// find impossible or doubtful, for example an imported fingering that does
/// not match the pitch, so the musician can inspect and fix it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Diagnostic {
    /// The chosen string and fret do not stop the stored sounding pitch.
    ///
    /// For an ordinary note the stopped pitch is the open string raised by
    /// the capo and the fret. The note keeps its pitch, spelling and
    /// fingering unchanged.
    FingeringConflict {
        /// The note whose fingering conflicts with its pitch.
        note: NoteId,
    },
    /// The capo plus the relative fret reach past the highest fret.
    ///
    /// Imported music may name a fret the instrument definition lacks. The
    /// note keeps its pitch and fingering, so the musician can choose another
    /// stop or another instrument definition.
    FretOutOfRange {
        /// The note whose stop lies past the fretboard.
        note: NoteId,
    },
}

/// One immutable project snapshot.
///
/// A project owns its timeline, so the measure grid exists without a score.
/// The only way to obtain a project is [`Project::new`], which validates the
/// whole candidate. A project has no mutating methods. Cloning is cheap and
/// shares all data with the original.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Project {
    id: ProjectId,
    timeline: Timeline,
    score: Option<Score>,
    diagnostics: Arc<[Diagnostic]>,
}

impl Project {
    /// Validates a candidate and returns it as a project snapshot.
    ///
    /// Rejects the first structural problem found, in a fixed order, with a
    /// [`StructureError`]. Playability findings do not reject the candidate.
    /// They are kept as [`Project::diagnostics`]. Failure has no side effects:
    /// the candidate values are dropped and every existing project is
    /// unchanged.
    pub fn new(
        id: ProjectId,
        timeline: Timeline,
        score: Option<Score>,
    ) -> Result<Self, StructureError> {
        let diagnostics = match &score {
            Some(score) => validate(&timeline, score)?,
            None => Vec::new(),
        };
        Ok(Self {
            id,
            timeline,
            score,
            diagnostics: diagnostics.into(),
        })
    }

    /// Returns the project identity.
    pub fn id(&self) -> ProjectId {
        self.id
    }

    /// Returns the measure grid.
    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// Returns the score, if the project has one.
    pub fn score(&self) -> Option<&Score> {
        self.score.as_ref()
    }

    /// Returns the playability diagnostics found when the project was validated.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Derives a read-only description of one note.
    ///
    /// Returns `None` when the project has no note with this identity.
    pub fn describe_note(&self, note: NoteId) -> Option<NoteDescription> {
        self.score
            .as_ref()?
            .notes_in_context()
            .find(|entry| entry.note.id() == note)
            .and_then(|entry| describe(&entry))
    }
}

/// Builds the description of a note that belongs to a validated project.
fn describe(entry: &NoteInContext<'_>) -> Option<NoteDescription> {
    let NoteInContext {
        part,
        staff,
        voice,
        event,
        note,
    } = *entry;
    let instrument = part.instrument();
    // Validation derived the same facts for every stored note, so a failure
    // here would mean an invalid project exists. Debug builds stop on it.
    let facts = note_facts(instrument, note);
    debug_assert!(
        facts.is_ok(),
        "a validated project holds a note it cannot describe"
    );
    let facts = facts.ok()?;
    Some(NoteDescription {
        note: note.id(),
        event: event.id(),
        part: part.id(),
        voice: VoiceSlot::new(staff.id(), voice.number()),
        position: event.position(),
        written_value: event.written_value(),
        length: event.length(),
        end: event.end(),
        sounding: note.sounding(),
        written: facts.written,
        midi: note.sounding().midi(),
        fingering: note.fingering(),
        capo: instrument.capo(),
        diagnostics: facts.diagnostics,
    })
}

/// Read-only facts about one note, derived from a project snapshot.
///
/// A description is computed on request and never stored. It is a convenient
/// value to compare with literal expectations in tests.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NoteDescription {
    /// The note identity.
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
    /// The spelled sounding pitch stored on the note.
    pub sounding: SpelledPitch,
    /// The written pitch, derived through the transposition of the part.
    pub written: SpelledPitch,
    /// The MIDI note number, derived from the sounding pitch.
    pub midi: u8,
    /// The chosen string and fret.
    pub fingering: Fingering,
    /// The capo of the instrument.
    pub capo: Capo,
    /// Playability diagnostics about this note.
    pub diagnostics: Vec<Diagnostic>,
}
