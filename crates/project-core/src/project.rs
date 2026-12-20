//! The project aggregate: one validated, immutable snapshot.

use std::sync::Arc;

use crate::identity::IdentitySequence;
use crate::score::NoteInContext;
use crate::validation::{note_facts, validate};
use crate::{
    Capo, EventId, Fingering, LocalOffset, MeasurePosition, Media, NoteId, OrdinaryLength, PartId,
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
    /// Two notes of one instrument sound on the same string at the same time.
    ///
    /// A string sounds one pitch at a time, so a player cannot perform both
    /// notes as stored. The notes may share a chord or lie in different
    /// voices or staves of the part. Both keep their pitch, spelling and
    /// fingering. Only [`Project::diagnostics`] reports this finding, because
    /// it concerns two notes: a [`NoteDescription`] lists the findings about
    /// its note alone.
    StringConflict {
        /// The note that starts later, or comes later in score order when
        /// both start together.
        note: NoteId,
        /// The earlier note that still sounds on the string.
        other: NoteId,
    },
}

impl Diagnostic {
    /// Returns the notes the finding is about.
    pub fn notes(&self) -> impl Iterator<Item = NoteId> {
        let (note, other) = match *self {
            Self::FingeringConflict { note } | Self::FretOutOfRange { note } => (note, None),
            Self::StringConflict { note, other } => (note, Some(other)),
        };
        std::iter::once(note).chain(other)
    }
}

/// The revision of a project's document.
///
/// A project built by [`Project::new`] is at [`Revision::INITIAL`], and every
/// snapshot carries the revision that published it. Every committed edit, Undo
/// and Redo publishes the next revision, even when Undo brings back music that
/// an earlier revision held. A rejected request or a request that changes
/// nothing keeps the revision. A session opened on a snapshot continues from
/// its revision, so one sequence orders the changes of successive sessions,
/// and a late duplicate of a request that advanced the revision finds it
/// stale. A duplicate of an accepted request that changed nothing does not, so
/// every session needs a fresh [`SessionId`](crate::SessionId).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Revision(u64);

impl Revision {
    /// The revision of the snapshot a session opens with.
    pub const INITIAL: Self = Self(0);

    /// Creates a revision from its number.
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the revision number.
    pub fn get(self) -> u64 {
        self.0
    }

    /// Returns the next revision, or `None` past the last representable one.
    pub(crate) fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// One immutable project snapshot.
///
/// A project owns its timeline, so the measure grid exists without a score.
/// The only way to obtain a project is [`Project::new`], which validates the
/// whole candidate. A project has no mutating methods. Cloning is cheap and
/// shares all data with the original.
///
/// A project also carries two records of its history. Its [`Revision`] says
/// which change of the document published it, and the identity record says
/// which identity values have been given to entities, including entities that
/// Undo has since removed. The [`CommandService`](crate::CommandService)
/// continues both when it opens a session on the snapshot, so revisions keep
/// increasing and no identity is ever issued twice. Equality compares the
/// project identity, timeline and score, the music itself. The two records
/// take no part, so music that Undo restores equals the music it replaced.
#[derive(Clone, Debug)]
pub struct Project {
    id: ProjectId,
    timeline: Timeline,
    score: Option<Score>,
    media: Media,
    diagnostics: Arc<[Diagnostic]>,
    revision: Revision,
    identities: IdentitySequence,
}

impl PartialEq for Project {
    fn eq(&self, other: &Self) -> bool {
        // The diagnostics derive from the timeline and score, so they agree
        // whenever those do.
        self.id == other.id
            && self.timeline == other.timeline
            && self.score == other.score
            && self.media == other.media
    }
}

impl Eq for Project {}

impl Project {
    /// The most pairs of notes that may share a string at once in one
    /// project.
    ///
    /// Each pair is one [`Diagnostic::StringConflict`]. Simultaneous notes on
    /// one string make pairs that grow with the square of their count, so the
    /// limit bounds the memory and work of validation, also for malformed
    /// input that a chord limit alone cannot bound across voices and staves.
    /// Imported music with up to this many conflicting pairs stays valid and
    /// reported. 4,096 findings take 192 KiB, far more conflicts than a
    /// player could resolve by hand, yet the validation of a project at the
    /// limit stays in the order of milliseconds.
    pub const MAX_STRING_CONFLICTS: usize = 4_096;

    /// Validates a candidate and returns it as a project snapshot.
    ///
    /// Rejects the first structural problem found, in a fixed order, with a
    /// [`StructureError`]. Playability findings do not reject the candidate.
    /// They are kept as [`Project::diagnostics`]. Failure has no side effects:
    /// the candidate values are dropped and every existing project is
    /// unchanged. Identities issued later for new entities follow the largest
    /// identity value in the candidate.
    pub fn new(
        id: ProjectId,
        timeline: Timeline,
        score: Option<Score>,
    ) -> Result<Self, StructureError> {
        Self::with_media(id, timeline, score, Media::default())
    }

    /// Validates a candidate with sources and audio tracks and returns it as
    /// a project snapshot.
    ///
    /// Besides the checks of [`Project::new`], every source, track and clip
    /// needs its own identity, a clip must play a source the project holds,
    /// within its frames, and a clip's link must name an occurrence that the
    /// form starts where the link says. A project made only of recordings has
    /// no score.
    pub fn with_media(
        id: ProjectId,
        timeline: Timeline,
        score: Option<Score>,
        media: Media,
    ) -> Result<Self, StructureError> {
        let findings = validate(&timeline, score.as_ref(), &media)?;
        Ok(Self {
            id,
            timeline,
            score,
            media,
            diagnostics: findings.diagnostics.into(),
            revision: Revision::INITIAL,
            identities: IdentitySequence::after(findings.largest_identity),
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

    /// Returns the sources and audio tracks.
    pub fn media(&self) -> &Media {
        &self.media
    }

    /// Returns the playability diagnostics found when the project was validated.
    ///
    /// For each part, the findings about single notes come first, in score
    /// order, followed by the part's string conflicts, ordered by measure,
    /// string and onset.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Returns the same project sharing `other`'s diagnostics when both lists
    /// are equal, so an edit that leaves every finding as it was keeps no
    /// second copy of them.
    pub(crate) fn sharing_diagnostics(self, other: &Project) -> Self {
        if self.diagnostics == other.diagnostics {
            Self {
                diagnostics: Arc::clone(&other.diagnostics),
                ..self
            }
        } else {
            self
        }
    }

    /// Returns the revision of the document that published this snapshot.
    ///
    /// A project built by [`Project::new`] is at [`Revision::INITIAL`]. The
    /// [`CommandService`](crate::CommandService) gives every snapshot it
    /// publishes the next revision.
    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// Returns the same project published at another revision.
    pub(crate) fn with_revision(self, revision: Revision) -> Self {
        Self { revision, ..self }
    }

    /// Returns the sequence of identity values still free for new entities.
    pub(crate) fn identity_sequence(&self) -> IdentitySequence {
        self.identities
    }

    /// Returns the same project with every value that `issued` has retired
    /// also retired here.
    pub(crate) fn with_identity_sequence(self, issued: IdentitySequence) -> Self {
        Self {
            identities: self.identities.max(issued),
            ..self
        }
    }

    /// Derives a read-only description of every note, in score order.
    ///
    /// One lazy pass visits parts, staves, voices, events and notes in their
    /// stored order and reuses each part's instrument for its notes, so the
    /// cost is linear in the size of the score and nothing is collected in
    /// between. Use this to project a whole score or passage rather than
    /// calling [`Project::describe_note`] for every note, which searches from
    /// the start each time and makes the total cost quadratic.
    pub fn describe_notes(&self) -> impl Iterator<Item = NoteDescription> + '_ {
        self.score
            .iter()
            .flat_map(Score::notes_in_context)
            .filter_map(|entry| describe(&entry))
    }

    /// Derives a read-only description of one note.
    ///
    /// Returns `None` when the project has no note with this identity. The
    /// lookup searches the score in order, so its cost grows with the number
    /// of notes before the one requested.
    pub fn describe_note(&self, note: NoteId) -> Option<NoteDescription> {
        self.find_note(note).and_then(|entry| describe(&entry))
    }

    /// Finds a note with the part, staff, voice and event that hold it.
    ///
    /// The search visits notes in score order and stops at the match.
    pub(crate) fn find_note(&self, note: NoteId) -> Option<NoteInContext<'_>> {
        self.score
            .as_ref()?
            .notes_in_context()
            .find(|entry| entry.note.id() == note)
    }
}

/// Builds the description of a note that belongs to a validated project.
fn describe(entry: &NoteInContext<'_>) -> Option<NoteDescription> {
    // Validation derived the same facts for every stored note, so a failure
    // here would mean an invalid project exists. Debug builds stop on it.
    let description = derive_description(entry);
    debug_assert!(
        description.is_ok(),
        "a validated project holds a note it cannot describe"
    );
    description.ok()
}

/// Derives the description of a note in its context.
///
/// The note may be a proposed replacement that no project holds yet, so the
/// derivation reports a note its instrument cannot describe as an error.
pub(crate) fn derive_description(
    entry: &NoteInContext<'_>,
) -> Result<NoteDescription, StructureError> {
    let NoteInContext {
        part,
        staff,
        voice,
        event,
        note,
    } = *entry;
    let instrument = part.instrument();
    let facts = note_facts(instrument, note)?;
    Ok(NoteDescription {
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

#[cfg(test)]
mod tests {
    use crate::score::visits;
    use crate::{
        Alteration, Capo, Event, EventId, Fingering, Fret, InstrumentAssignment, LocalOffset,
        Measure, MeasureId, MeasurePosition, Note, NoteId, NoteValue, OrdinaryLength, Part, PartId,
        Project, ProjectId, Rational, Score, SpelledPitch, Staff, StaffId, Step, StringNumber,
        Timeline, Voice, VoiceNumber, WrittenValue,
    };

    /// A one-voice guitar part with `bars` measures of four quarter notes.
    fn project_with_bars(bars: u64) -> Project {
        let length = OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap();
        let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
        let e4 = SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap();
        let open_first = Fingering::new(StringNumber::new(1).unwrap(), Fret::OPEN);
        let mut measures = Vec::new();
        let mut events = Vec::new();
        for bar in 0..bars {
            let measure = MeasureId::new(u128::from(bar) + 1).unwrap();
            measures.push(Measure::new(measure, length));
            for beat in 0..4 {
                let index = u128::from(bar * 4 + beat) + 1;
                let onset =
                    LocalOffset::new(Rational::new(i64::try_from(beat).unwrap(), 1).unwrap());
                let note = Note::new(NoteId::new(index).unwrap(), e4, open_first);
                let position = MeasurePosition::new(measure, onset.unwrap());
                events.push(
                    Event::new(EventId::new(index).unwrap(), position, quarter, note).unwrap(),
                );
            }
        }
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), events);
        let staff = Staff::new(StaffId::new(1).unwrap(), [voice]);
        let guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
        let part = Part::new(PartId::new(1).unwrap(), guitar, [staff]);
        let timeline = Timeline::new(measures).unwrap();
        Project::new(
            ProjectId::new(1).unwrap(),
            timeline,
            Some(Score::new([part])),
        )
        .unwrap()
    }

    #[test]
    fn describing_all_notes_visits_each_note_once() {
        let project = project_with_bars(16);
        visits::take();

        let described = project.describe_notes().count();

        assert_eq!(described, 64);
        assert_eq!(visits::take(), 64);
    }

    #[test]
    fn describing_notes_one_by_one_visits_a_quadratic_number_of_notes() {
        let project = project_with_bars(16);
        let identities: Vec<_> = project.describe_notes().map(|note| note.note).collect();
        visits::take();

        for identity in identities {
            assert!(project.describe_note(identity).is_some());
        }

        // The k-th note is found after visiting k notes: 1 + 2 + ... + 64.
        assert_eq!(visits::take(), 64 * 65 / 2);
    }
}
