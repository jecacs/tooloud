//! The project aggregate: one validated, immutable snapshot.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use crate::identity::IdentitySequence;
use crate::score::{GraceNoteInContext, NoteInContext, TieEnd, TieShape};
use crate::validation::{note_facts, validate};
use crate::{
    Capo, Clef, Dynamic, EventId, Fingering, FrettedArticulation, FrettedBend, FrettedVibrato,
    GraceEventId, GraceKind, HarmonicProjection, InstrumentAssignment, KeySignature, LocalOffset,
    MeasureGap, MeasureId, MeasurePosition, Media, NoteId, Occurrence, OrdinaryLength, PartId,
    PercussionSoundId, ProjectId, Rational, Score, SpelledPitch, StaffId, StructureError, Timeline,
    ValueError, VoiceSlot, WrittenValue,
};

/// A playability or mapping finding about musical data that is valid and kept
/// as it is.
///
/// A diagnostic never rejects a project. It reports music that a player or
/// playback mapping would find impossible or doubtful, for example an imported
/// fingering that does not match the pitch or an unmapped drum sound, so the
/// musician can inspect and fix it.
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
    /// A percussion note references a valid kit sound that currently has no
    /// MIDI note mapping.
    UnmappedPercussionSound {
        /// The percussion note.
        note: NoteId,
        /// The sound identity whose MIDI mapping is absent.
        sound: PercussionSoundId,
    },
    /// A regular metered measure's `actual_length` differs from the nominal
    /// length of its time signature.
    ///
    /// Explicit pickup measures do not emit this diagnostic.
    IncompleteMeasure {
        /// The irregular or incomplete measure.
        measure: MeasureId,
        /// The actual length stored on the measure.
        actual: OrdinaryLength,
        /// The nominal length implied by its time signature.
        nominal: OrdinaryLength,
    },
    /// A voice that contains ordinary events in a metered measure occupies
    /// less total time than the measure's `actual_length`.
    IncompleteVoice {
        /// The underfilled voice.
        voice: VoiceSlot,
        /// The metered measure.
        measure: MeasureId,
        /// Exact total duration occupied by notes and written rests in this
        /// voice and measure, or `None` if that sum does not fit a 64-bit
        /// [`Rational`].
        filled: Option<Rational>,
        /// The measure's `actual_length`.
        expected: OrdinaryLength,
    },
}

impl Diagnostic {
    /// Returns the notes the finding is about.
    pub fn notes(&self) -> impl Iterator<Item = NoteId> {
        let (note, other) = match *self {
            Self::FingeringConflict { note }
            | Self::FretOutOfRange { note }
            | Self::UnmappedPercussionSound { note, .. } => (Some(note), None),
            Self::StringConflict { note, other } => (Some(note), Some(other)),
            Self::IncompleteMeasure { .. } | Self::IncompleteVoice { .. } => (None, None),
        };
        note.into_iter().chain(other)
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

/// The title, artist and composer credit authored for a song.
///
/// An empty field represents an absent credit. Clones share their text.
#[derive(Clone, Default, Eq, PartialEq)]
pub struct SongMetadata(Option<Arc<SongMetadataFields>>);

#[derive(Eq, PartialEq)]
struct SongMetadataFields {
    title: String,
    artist: String,
    author: String,
}

impl fmt::Debug for SongMetadata {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SongMetadata")
            .finish_non_exhaustive()
    }
}

impl SongMetadata {
    /// Validates and stores each field as supplied.
    ///
    /// Each field may have at most 160 Unicode scalar values. Leading or
    /// trailing whitespace, control characters, line and paragraph separators,
    /// and directional embeddings, overrides and isolates are refused.
    pub fn new(title: &str, artist: &str, author: &str) -> Result<Self, ValueError> {
        const MAX_FIELD_SCALARS: usize = 160;
        for field in [title, artist, author] {
            if !valid_single_line(field, MAX_FIELD_SCALARS) {
                return Err(ValueError::InvalidSongMetadata);
            }
        }
        if [title, artist, author] == ["", "", ""] {
            return Ok(Self::default());
        }
        Ok(Self(Some(Arc::new(SongMetadataFields {
            title: title.into(),
            artist: artist.into(),
            author: author.into(),
        }))))
    }

    /// Returns the authored title.
    pub fn title(&self) -> &str {
        self.0.as_deref().map_or("", |fields| &fields.title)
    }

    /// Returns the authored artist.
    pub fn artist(&self) -> &str {
        self.0.as_deref().map_or("", |fields| &fields.artist)
    }

    /// Returns the authored composer credit.
    pub fn author(&self) -> &str {
        self.0.as_deref().map_or("", |fields| &fields.author)
    }

    /// Returns whether all three fields are empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

/// Validates authored display text without changing its spelling.
pub(crate) fn valid_single_line(text: &str, max_scalars: usize) -> bool {
    !text.chars().enumerate().any(|(index, c)| {
        index == max_scalars
            || c.is_control()
            || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) && text.trim() == text
}

/// One immutable project snapshot.
///
/// A project owns its timeline, so the measure grid exists without a score.
/// Construction through [`Project::new`] or [`Project::with_media`] validates
/// the whole candidate. [`Project::resume`] additionally checks historical
/// metadata on an already validated document. A project has
/// no mutating methods. Cloning is cheap and shares all data with the original.
///
/// A project also carries two records of its history. Its [`Revision`] says
/// which change of the document published it, and the identity record says
/// which identity values have been given to entities, including entities that
/// Undo has since removed. The [`CommandService`](crate::CommandService)
/// continues both when it opens a session on the snapshot, so revisions keep
/// increasing and no identity is ever issued twice. Equality compares the
/// project identity, timeline, score, media and song credits. The two records
/// take no part, so Undo can return to content equal to a prior snapshot.
#[derive(Clone, Debug)]
pub struct Project {
    id: ProjectId,
    timeline: Timeline,
    score: Option<Score>,
    media: Media,
    song_metadata: SongMetadata,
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
            && self.song_metadata == other.song_metadata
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
            song_metadata: SongMetadata::default(),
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

    /// Returns whether the project meets the shared musical profile for
    /// stored and desktop-edited repeat sections. Requires a regular metered
    /// grid and a constant performed quarter-note rate, with any later
    /// equal-rate tempo points still inside the form. Excludes media, written
    /// tempos, grace events and percussion. The caller checks canonical form,
    /// the performed length cap and its own instrument capabilities.
    pub fn has_repeat_editing_profile(&self) -> bool {
        let timeline = &self.timeline;
        let quarter_rate = timeline
            .tempo()
            .mark_at(crate::PerformancePosition::ORIGIN)
            .quarters_per_minute();
        self.media.sources().is_empty()
            && self.media.tracks().is_empty()
            && timeline.written_tempos().is_empty()
            && timeline.measures().iter().all(|measure| {
                !measure.is_pickup()
                    && measure
                        .time_signature()
                        .is_some_and(|meter| meter.nominal_length() == measure.actual_length())
            })
            && timeline.tempo().changes().iter().all(|change| {
                change.at() < timeline.end() && change.mark().quarters_per_minute() == quarter_rate
            })
            && self.score().is_none_or(|score| {
                score.parts().iter().all(|part| {
                    !matches!(part.instrument(), InstrumentAssignment::Percussion(_))
                        && part
                            .staves()
                            .iter()
                            .flat_map(|staff| staff.voices())
                            .all(|voice| voice.grace_events().is_empty())
                })
            })
    }

    /// Returns the score, if the project has one.
    pub fn score(&self) -> Option<&Score> {
        self.score.as_ref()
    }

    /// Returns the sources and audio tracks.
    pub fn media(&self) -> &Media {
        &self.media
    }

    /// Returns the authored song credits.
    pub fn song_metadata(&self) -> &SongMetadata {
        &self.song_metadata
    }

    /// Attaches validated song credits when reconstructing a snapshot.
    ///
    /// A session uses [the song credits command](crate::Command::SetSongMetadata)
    /// to publish an edit and record it in history.
    pub fn with_song_metadata(self, song_metadata: SongMetadata) -> Self {
        Self {
            song_metadata,
            ..self
        }
    }

    /// Returns the diagnostics found when the project was validated.
    ///
    /// Incomplete measures come first. The score traversal then reports
    /// findings for each part, including string conflicts within a grace
    /// chord, followed by the part's ordinary-duration string conflicts.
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

    /// Returns the largest retired entity identity as opaque big-endian bytes.
    ///
    /// All-ones denotes exhaustion. The adapter stores this separately from
    /// musical content because entities removed by Undo still retire identities.
    pub fn identity_watermark(&self) -> [u8; 16] {
        self.identities.watermark().to_be_bytes()
    }

    /// Applies checked historical metadata to a validated snapshot.
    ///
    /// The caller must establish the lineage and authenticity of historical
    /// metadata. A stale revision or a watermark below an already retired
    /// identity (including every live entity) is rejected.
    pub fn resume(self, revision: Revision, watermark: [u8; 16]) -> Result<Self, StructureError> {
        let issued = IdentitySequence::after(u128::from_be_bytes(watermark));
        if revision < self.revision || issued.watermark() < self.identities.watermark() {
            return Err(StructureError::HistoricalMetadataRegressed);
        }
        Ok(self.with_revision(revision).with_identity_sequence(issued))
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

    /// Derives a read-only description of every grace note, in score order.
    pub fn describe_grace_notes(&self) -> impl Iterator<Item = GraceNoteDescription> + '_ {
        self.score
            .iter()
            .flat_map(Score::grace_notes_in_context)
            .filter_map(|entry| describe_grace(&entry))
    }

    /// Derives a read-only description of one grace note.
    pub fn describe_grace_note(&self, note: NoteId) -> Option<GraceNoteDescription> {
        let entry = self
            .score
            .as_ref()?
            .grace_notes_in_context()
            .find(|entry| entry.note.id() == note)?;
        describe_grace(&entry)
    }

    /// Returns the empty (unoccupied) half-open intervals of `slot` within
    /// `measure`, distinguishing empty space from explicit written rests.
    ///
    /// Written rests occupy their duration and are not reported as gaps.
    /// Returns `None` if `slot` or `measure` does not exist in this project.
    pub fn measure_gaps(&self, slot: VoiceSlot, measure: MeasureId) -> Option<Vec<MeasureGap>> {
        let measure_def = self.timeline.measure(measure)?;
        let voice = self.score.as_ref()?.voice(slot)?;
        let end_of_bar = LocalOffset::new(measure_def.actual_length().value()).ok()?;
        let mut cursor = LocalOffset::ZERO;
        let mut gaps = Vec::new();
        for event in voice
            .events()
            .iter()
            .filter(|e| e.position().measure() == measure)
        {
            if event.position().offset() > cursor {
                gaps.push(MeasureGap {
                    start: cursor,
                    end: event.position().offset(),
                });
            }
            cursor = event.end();
        }
        if cursor < end_of_bar {
            gaps.push(MeasureGap {
                start: cursor,
                end: end_of_bar,
            });
        }
        Some(gaps)
    }

    /// Returns the effective clef on `staff` at `position`, or `None` if the
    /// staff/position is unknown, `position` lies past the end of its measure,
    /// or no clef has been set at or before `position`.
    pub fn clef_at(&self, staff: StaffId, position: MeasurePosition) -> Option<Clef> {
        let (_, staff_ref) = self.score.as_ref()?.staff_with_part(staff)?;
        let (target_index, target_measure) = self
            .timeline
            .measures()
            .iter()
            .enumerate()
            .find(|(_, m)| m.id() == position.measure())?;
        if position.offset().value() > target_measure.actual_length().value() {
            return None;
        }
        let measure_index: HashMap<MeasureId, usize> = self
            .timeline
            .measures()
            .iter()
            .enumerate()
            .map(|(i, m)| (m.id(), i))
            .collect();
        let target = (target_index, position.offset());
        let mut active = None;
        for change in staff_ref.clefs() {
            let idx = *measure_index.get(&change.position().measure())?;
            if (idx, change.position().offset()) <= target {
                active = Some(change.clef());
            } else {
                break;
            }
        }
        active
    }

    /// Returns the effective written key signature on `staff` in `measure`, or
    /// `None` if the staff/measure is unknown or no key change applies.
    pub fn written_key_at(&self, staff: StaffId, measure: MeasureId) -> Option<KeySignature> {
        let (_, staff_ref) = self.score.as_ref()?.staff_with_part(staff)?;
        let target_index = self
            .timeline
            .measures()
            .iter()
            .position(|m| m.id() == measure)?;
        let measure_index: HashMap<MeasureId, usize> = self
            .timeline
            .measures()
            .iter()
            .enumerate()
            .map(|(i, m)| (m.id(), i))
            .collect();
        let mut active = None;
        for change in staff_ref.key_changes() {
            let idx = *measure_index.get(&change.measure())?;
            if idx <= target_index {
                active = Some(change.written());
            } else {
                break;
            }
        }
        active
    }

    /// Returns the effective concert (sounding) key signature on `staff` in
    /// `measure`, derived from [`Project::written_key_at`] and the part's
    /// transposition. Returns `None` for percussion parts or when no key change
    /// applies.
    pub fn concert_key_at(&self, staff: StaffId, measure: MeasureId) -> Option<KeySignature> {
        let (part, _) = self.score.as_ref()?.staff_with_part(staff)?;
        let transposition = part.instrument().transposition()?;
        let written = self.written_key_at(staff, measure)?;
        transposition.concert_key(written)
    }

    /// Returns the effective dynamic for `slot` at `position`, preferring a
    /// voice-scoped marking over a staff-wide marking at the same position.
    ///
    /// Returns `None` if `slot` or `position` is unknown, `position` lies past
    /// the end of its measure, or no dynamic applies at or before `position`.
    pub fn dynamic_at(&self, slot: VoiceSlot, position: MeasurePosition) -> Option<Dynamic> {
        let (_, staff_ref) = self.score.as_ref()?.staff_with_part(slot.staff())?;
        staff_ref.voice(slot.voice())?;
        let (target_index, target_measure) = self
            .timeline
            .measures()
            .iter()
            .enumerate()
            .find(|(_, m)| m.id() == position.measure())?;
        if position.offset().value() > target_measure.actual_length().value() {
            return None;
        }
        let measure_index: HashMap<MeasureId, usize> = self
            .timeline
            .measures()
            .iter()
            .enumerate()
            .map(|(i, m)| (m.id(), i))
            .collect();
        let target = (target_index, position.offset());
        let mut active = None;
        for mark in staff_ref.dynamics() {
            let idx = *measure_index.get(&mark.position().measure())?;
            if (idx, mark.position().offset()) > target {
                break;
            }
            if mark.voice_scope().is_none() || mark.voice_scope() == Some(slot.voice()) {
                active = Some(mark.dynamic());
            }
        }
        active
    }

    /// Lists every resolved tie continuation across the current [`Timeline`]
    /// form in performance order: by the occurrence of the first note, then
    /// by that note's onset in its measure, then by score order.
    ///
    /// # Errors
    ///
    /// Returns [`PlaybackError::TooManyEntries`](crate::PlaybackError::TooManyEntries)
    /// when the expanded list would exceed
    /// [`Playback::MAX_ENTRIES`](crate::Playback::MAX_ENTRIES), before
    /// allocating it. Single-note queries ([`Project::tie_destination`] and
    /// [`Project::is_tie_continuation`]) and [`Project::playback`] never
    /// materialize the full expansion.
    pub fn tie_continuations(&self) -> Result<Vec<TieContinuation>, crate::PlaybackError> {
        let Some(score) = self.score.as_ref() else {
            return Ok(Vec::new());
        };
        let count = count_suppressed_ties(&self.timeline, score);
        if !count.is_some_and(|n| n <= crate::Playback::MAX_ENTRIES) {
            return Err(crate::PlaybackError::TooManyEntries { entries: count });
        }
        Ok(resolve_ties(&self.timeline, score))
    }

    /// Returns the destination `(note, occurrence)` that `(note, occurrence)`
    /// ties into on the current [`Timeline`] form, if any.
    ///
    /// Resolves directly in `O(notes + ties)` without expanding the full form.
    pub fn tie_destination(
        &self,
        note: NoteId,
        occurrence: Occurrence,
    ) -> Option<(NoteId, Occurrence)> {
        let score = self.score.as_ref()?;
        if score.ties().is_empty() {
            return None;
        }
        let form_index = self.timeline.form_index_of(occurrence)?;
        let outgoing: Vec<NoteId> = score
            .ties()
            .iter()
            .copied()
            .filter(|tie| tie.from() == note)
            .map(crate::Tie::to)
            .collect();
        if outgoing.is_empty() {
            return None;
        }
        let mut from_span: Option<(MeasureId, LocalOffset)> = None;
        let mut to_spans: HashMap<NoteId, (MeasureId, LocalOffset)> =
            HashMap::with_capacity(outgoing.len());
        let outgoing_set: HashSet<NoteId> = outgoing.iter().copied().collect();
        for entry in score.notes_in_context() {
            let id = entry.note.id();
            if id == note {
                from_span = Some((entry.event.position().measure(), entry.event.end()));
            }
            if outgoing_set.contains(&id) {
                to_spans.insert(
                    id,
                    (
                        entry.event.position().measure(),
                        entry.event.position().offset(),
                    ),
                );
            }
        }
        let (from_m, from_end) = from_span?;
        if from_m != occurrence.measure() {
            return None;
        }
        let from_len = self.timeline.measure(from_m)?.actual_length();
        let next_occ = self
            .timeline
            .form_order()
            .get(form_index + 1)
            .map(|&(occ, _)| occ);
        for to_id in outgoing {
            let Some(&(to_m, to_onset)) = to_spans.get(&to_id) else {
                continue;
            };
            if to_m == from_m && from_end == to_onset {
                return Some((to_id, occurrence));
            }
            if let Some(next) = next_occ
                && from_end.value() == from_len.value()
                && to_m == next.measure()
                && to_onset == LocalOffset::ZERO
            {
                return Some((to_id, next));
            }
        }
        None
    }

    /// Returns whether `(note, occurrence)` continues an earlier tied note on
    /// the current [`Timeline`] form (and therefore suppresses its own attack).
    ///
    /// Resolves directly in `O(notes + ties)` without expanding the full form.
    pub fn is_tie_continuation(&self, note: NoteId, occurrence: Occurrence) -> bool {
        let Some(score) = self.score.as_ref() else {
            return false;
        };
        if score.ties().is_empty() {
            return false;
        }
        let Some(form_index) = self.timeline.form_index_of(occurrence) else {
            return false;
        };
        let incoming: Vec<NoteId> = score
            .ties()
            .iter()
            .copied()
            .filter(|tie| tie.to() == note)
            .map(crate::Tie::from)
            .collect();
        if incoming.is_empty() {
            return false;
        }
        let mut to_span: Option<(MeasureId, LocalOffset)> = None;
        let mut from_spans: HashMap<NoteId, (MeasureId, LocalOffset)> =
            HashMap::with_capacity(incoming.len());
        let incoming_set: HashSet<NoteId> = incoming.iter().copied().collect();
        for entry in score.notes_in_context() {
            let id = entry.note.id();
            if id == note {
                to_span = Some((
                    entry.event.position().measure(),
                    entry.event.position().offset(),
                ));
            }
            if incoming_set.contains(&id) {
                from_spans.insert(id, (entry.event.position().measure(), entry.event.end()));
            }
        }
        let Some((to_m, to_onset)) = to_span else {
            return false;
        };
        if to_m != occurrence.measure() {
            return false;
        }
        let prev_measure = form_index
            .checked_sub(1)
            .map(|idx| self.timeline.form_order()[idx].0.measure());
        for from_id in incoming {
            let Some(&(from_m, from_end)) = from_spans.get(&from_id) else {
                continue;
            };
            if from_m == to_m && from_end == to_onset {
                return true;
            }
            if to_onset == LocalOffset::ZERO
                && prev_measure == Some(from_m)
                && self
                    .timeline
                    .measure(from_m)
                    .is_some_and(|m| from_end.value() == m.actual_length().value())
            {
                return true;
            }
        }
        false
    }
}

/// Counts exact resolved tie continuations across `timeline`'s explicit form
/// without allocating the continuation list. Runs in O(form + notes + ties).
pub(crate) fn count_suppressed_ties(timeline: &Timeline, score: &Score) -> Option<u64> {
    if score.ties().is_empty() {
        return Some(0);
    }
    let mut note_spans: HashMap<NoteId, (MeasureId, LocalOffset, LocalOffset)> = HashMap::new();
    for entry in score.notes_in_context() {
        note_spans.insert(
            entry.note.id(),
            (
                entry.event.position().measure(),
                entry.event.position().offset(),
                entry.event.end(),
            ),
        );
    }
    let adjacent_pairs = timeline.adjacent_form_pairs();
    let mut suppressed: u64 = 0;
    for &tie in score.ties() {
        let Some(&(from_m, _, from_end)) = note_spans.get(&tie.from()) else {
            continue;
        };
        let Some(&(to_m, to_onset, _)) = note_spans.get(&tie.to()) else {
            continue;
        };
        let count = if from_m == to_m && from_end == to_onset {
            timeline.occurrences_of(to_m).len()
        } else {
            adjacent_pairs.get(&(from_m, to_m)).copied().unwrap_or(0)
        };
        suppressed = suppressed.checked_add(u64::try_from(count).ok()?)?;
    }
    Some(suppressed)
}

/// One resolved tie continuation in performance order.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TieContinuation {
    /// The note that begins or sustains the tied sound.
    pub from_note: NoteId,
    /// The occurrence in which `from_note` sounds.
    pub from_occurrence: Occurrence,
    /// The note that continues the sound without a fresh attack.
    pub to_note: NoteId,
    /// The occurrence in which `to_note` continues.
    pub to_occurrence: Occurrence,
}

/// Resolves all score ties across `timeline`'s explicit form into
/// [`TieContinuation`]s in performance order: by the occurrence of the first
/// note, then by that note's onset in its measure, then by score order, so
/// chord tones that start together keep their order in the score.
pub(crate) fn resolve_ties(timeline: &Timeline, score: &Score) -> Vec<TieContinuation> {
    if score.ties().is_empty() {
        return Vec::new();
    }
    let lengths: HashMap<MeasureId, OrdinaryLength> = timeline
        .measures()
        .iter()
        .map(|measure| (measure.id(), measure.actual_length()))
        .collect();
    // Where each note sits for the tie rule, with its rank in score order.
    let mut note_ends: HashMap<NoteId, (TieEnd, usize)> = HashMap::new();
    for (rank, entry) in score.notes_in_context().enumerate() {
        let measure = entry.event.position().measure();
        let Some(&measure_length) = lengths.get(&measure) else {
            continue;
        };
        let end = TieEnd {
            measure,
            measure_length,
            onset: entry.event.position().offset(),
            end: entry.event.end(),
        };
        note_ends.insert(entry.note.id(), (end, rank));
    }
    // Each list holds ((onset, rank) of the first note, from, to).
    type Keyed = ((LocalOffset, usize), NoteId, NoteId);
    let mut intra_by_measure: HashMap<MeasureId, Vec<Keyed>> = HashMap::new();
    let mut cross_by_pair: HashMap<(MeasureId, MeasureId), Vec<Keyed>> = HashMap::new();
    for &tie in score.ties() {
        let Some(&(from, rank)) = note_ends.get(&tie.from()) else {
            continue;
        };
        let Some(&(to, _)) = note_ends.get(&tie.to()) else {
            continue;
        };
        let keyed = ((from.onset, rank), tie.from(), tie.to());
        // A validated tie has a shape; only which one is asked here.
        if TieShape::of(from, to, |_, _| true) == Some(TieShape::Within) {
            intra_by_measure
                .entry(from.measure)
                .or_default()
                .push(keyed);
        } else {
            cross_by_pair
                .entry((from.measure, to.measure))
                .or_default()
                .push(keyed);
        }
    }
    for list in intra_by_measure
        .values_mut()
        .chain(cross_by_pair.values_mut())
    {
        list.sort_unstable_by_key(|&(key, ..)| key);
    }
    let order = timeline.form_order();
    let mut out = Vec::new();
    for (idx, &(occ, _)) in order.iter().enumerate() {
        let next = order.get(idx + 1).map(|&(next, _)| next);
        let within = intra_by_measure
            .get(&occ.measure())
            .map_or(&[][..], Vec::as_slice);
        let across = next
            .and_then(|next| cross_by_pair.get(&(occ.measure(), next.measure())))
            .map_or(&[][..], Vec::as_slice);
        // Both lists are sorted; merge them by the first note's place.
        let (mut a, mut b) = (0, 0);
        while a < within.len() || b < across.len() {
            let take_within = b == across.len() || (a < within.len() && within[a].0 <= across[b].0);
            if take_within {
                let (_, from_note, to_note) = within[a];
                out.push(TieContinuation {
                    from_note,
                    from_occurrence: occ,
                    to_note,
                    to_occurrence: occ,
                });
                a += 1;
            } else if let Some(next) = next {
                let (_, from_note, to_note) = across[b];
                out.push(TieContinuation {
                    from_note,
                    from_occurrence: occ,
                    to_note,
                    to_occurrence: next,
                });
                b += 1;
            }
        }
    }
    out
}

/// Builds the description of a grace note that belongs to a validated project.
fn describe_grace(entry: &GraceNoteInContext<'_>) -> Option<GraceNoteDescription> {
    let GraceNoteInContext {
        part,
        staff,
        voice,
        grace,
        note,
    } = *entry;
    let facts = note_facts(part.id(), part.instrument(), note);
    debug_assert!(
        facts.is_ok(),
        "a validated project holds a grace note it cannot describe"
    );
    let facts = facts.ok()?;
    Some(GraceNoteDescription {
        note: note.id(),
        grace_event: grace.id(),
        part: part.id(),
        voice: VoiceSlot::new(staff.id(), voice.number()),
        position: grace.position(),
        sequence: grace.sequence(),
        kind: grace.kind(),
        written_value: grace.written_value(),
        content: facts.content,
        diagnostics: facts.diagnostics,
    })
}

/// Read-only facts about one grace note, derived from a project snapshot.
///
/// Unlike [`NoteDescription`], a grace note occupies zero metrical duration and
/// therefore has no `length` or `end` offset.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GraceNoteDescription {
    /// The note identity.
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
    /// The instrument-specific derived content of the note.
    pub content: DescribedContent,
    /// Playability or mapping diagnostics about this note.
    pub diagnostics: Vec<Diagnostic>,
}

impl GraceNoteDescription {
    /// Returns the spelled sounding pitch, or `None` for unpitched percussion.
    pub fn sounding(&self) -> Option<SpelledPitch> {
        match self.content {
            DescribedContent::Fretted { sounding, .. }
            | DescribedContent::Pitched { sounding, .. } => Some(sounding),
            DescribedContent::Percussion { .. } => None,
        }
    }

    /// Returns the written spelled pitch, or `None` for unpitched percussion.
    pub fn written(&self) -> Option<SpelledPitch> {
        match self.content {
            DescribedContent::Fretted { written, .. }
            | DescribedContent::Pitched { written, .. } => Some(written),
            DescribedContent::Percussion { .. } => None,
        }
    }

    /// Returns the derived MIDI note number, or `None` for unmapped percussion.
    pub fn midi(&self) -> Option<u8> {
        match self.content {
            DescribedContent::Fretted { midi, .. } | DescribedContent::Pitched { midi, .. } => {
                Some(midi)
            }
            DescribedContent::Percussion { midi, .. } => midi,
        }
    }

    /// Returns the chosen string and fret, or `None` for non-fretted notes.
    pub fn fingering(&self) -> Option<Fingering> {
        match self.content {
            DescribedContent::Fretted { fingering, .. } => Some(fingering),
            DescribedContent::Pitched { .. } | DescribedContent::Percussion { .. } => None,
        }
    }

    /// Returns the capo of a fretted note's instrument, or `None` for
    /// non-fretted notes.
    pub fn capo(&self) -> Option<Capo> {
        match self.content {
            DescribedContent::Fretted { capo, .. } => Some(capo),
            DescribedContent::Pitched { .. } | DescribedContent::Percussion { .. } => None,
        }
    }

    /// Returns the percussion sound identity and kit name, or `None` for
    /// pitched notes.
    pub fn percussion(&self) -> Option<(PercussionSoundId, &str)> {
        match &self.content {
            DescribedContent::Percussion { sound, name, .. } => Some((*sound, name)),
            DescribedContent::Fretted { .. } | DescribedContent::Pitched { .. } => None,
        }
    }
}

/// Builds the description of a note that belongs to a validated project.
pub(crate) fn describe(entry: &NoteInContext<'_>) -> Option<NoteDescription> {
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
    let facts = note_facts(part.id(), part.instrument(), note)?;
    Ok(NoteDescription {
        note: note.id(),
        event: event.id(),
        part: part.id(),
        voice: VoiceSlot::new(staff.id(), voice.number()),
        position: event.position(),
        written_value: event.written_value(),
        length: event.length(),
        end: event.end(),
        content: facts.content,
        diagnostics: facts.diagnostics,
    })
}

/// The instrument-specific derived musical content of a described note.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DescribedContent {
    /// A note on a fretted instrument (guitar, bass, ...).
    Fretted {
        /// The spelled sounding pitch stored on the note.
        sounding: SpelledPitch,
        /// The written pitch, derived through the instrument's transposition
        /// or respelled by a written override.
        written: SpelledPitch,
        /// The MIDI note number, derived from the sounding pitch.
        midi: u8,
        /// The chosen string and relative fret.
        fingering: Fingering,
        /// The capo of the instrument.
        capo: Capo,
        /// Whether the note carries Let ring.
        let_ring: bool,
        /// Whether the note carries Palm mute.
        palm_mute: bool,
        /// The articulation of the tone, if any.
        articulation: Option<FrettedArticulation>,
        /// Checked performance facts for a marked harmonic.
        harmonic: Option<HarmonicProjection>,
        /// The written vibrato of the tone, if any.
        vibrato: Option<FrettedVibrato>,
        /// The written bend of this tone, when present.
        bend: Option<FrettedBend>,
    },
    /// A note on a non-fretted pitched instrument (piano, clarinet, ...).
    Pitched {
        /// The spelled sounding pitch stored on the note.
        sounding: SpelledPitch,
        /// The written pitch, derived through the instrument's transposition
        /// or respelled by a written override.
        written: SpelledPitch,
        /// The MIDI note number, derived from the sounding pitch.
        midi: u8,
    },
    /// An unpitched percussion note.
    Percussion {
        /// The stable drum sound identity.
        sound: PercussionSoundId,
        /// The kit's display name for this sound.
        name: Arc<str>,
        /// The mapped MIDI note number, or `None` when unmapped.
        midi: Option<u8>,
    },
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
    /// The instrument-specific derived content of the note.
    pub content: DescribedContent,
    /// Playability or mapping diagnostics about this note.
    pub diagnostics: Vec<Diagnostic>,
}

impl NoteDescription {
    /// Returns whether this ordinary fretted note carries Let ring.
    /// Non-fretted notes return `false`.
    pub fn let_ring(&self) -> bool {
        matches!(
            self.content,
            DescribedContent::Fretted { let_ring: true, .. }
        )
    }

    /// Returns whether this ordinary fretted note carries Palm mute.
    /// Non-fretted notes return `false`.
    pub fn palm_mute(&self) -> bool {
        matches!(
            self.content,
            DescribedContent::Fretted {
                palm_mute: true,
                ..
            }
        )
    }

    /// Returns the articulation of this ordinary fretted note, if any.
    pub fn articulation(&self) -> Option<FrettedArticulation> {
        match self.content {
            DescribedContent::Fretted { articulation, .. } => articulation,
            DescribedContent::Pitched { .. } | DescribedContent::Percussion { .. } => None,
        }
    }

    /// Returns the performed key and touch fret of a marked harmonic.
    pub fn harmonic(&self) -> Option<HarmonicProjection> {
        match self.content {
            DescribedContent::Fretted { harmonic, .. } => harmonic,
            DescribedContent::Pitched { .. } | DescribedContent::Percussion { .. } => None,
        }
    }

    /// Returns the written vibrato of this ordinary fretted note, if any.
    pub fn vibrato(&self) -> Option<FrettedVibrato> {
        match self.content {
            DescribedContent::Fretted { vibrato, .. } => vibrato,
            DescribedContent::Pitched { .. } | DescribedContent::Percussion { .. } => None,
        }
    }

    /// Returns the written bend of this ordinary fretted note, if any.
    pub fn bend(&self) -> Option<FrettedBend> {
        match self.content {
            DescribedContent::Fretted { bend, .. } => bend,
            DescribedContent::Pitched { .. } | DescribedContent::Percussion { .. } => None,
        }
    }

    /// Returns the spelled base sounding pitch, or `None` for percussion.
    pub fn sounding(&self) -> Option<SpelledPitch> {
        match self.content {
            DescribedContent::Fretted { sounding, .. }
            | DescribedContent::Pitched { sounding, .. } => Some(sounding),
            DescribedContent::Percussion { .. } => None,
        }
    }

    /// Returns the written spelled pitch, or `None` for unpitched percussion.
    pub fn written(&self) -> Option<SpelledPitch> {
        match self.content {
            DescribedContent::Fretted { written, .. }
            | DescribedContent::Pitched { written, .. } => Some(written),
            DescribedContent::Percussion { .. } => None,
        }
    }

    /// Returns the base MIDI key, or `None` for unmapped percussion.
    /// A harmonic can perform at a different key from its stopped pitch.
    pub fn midi(&self) -> Option<u8> {
        match self.content {
            DescribedContent::Fretted { midi, .. } | DescribedContent::Pitched { midi, .. } => {
                Some(midi)
            }
            DescribedContent::Percussion { midi, .. } => midi,
        }
    }

    /// Returns the chosen string and fret, or `None` for non-fretted notes.
    pub fn fingering(&self) -> Option<Fingering> {
        match self.content {
            DescribedContent::Fretted { fingering, .. } => Some(fingering),
            DescribedContent::Pitched { .. } | DescribedContent::Percussion { .. } => None,
        }
    }

    /// Returns the capo of a fretted note's instrument, or `None` for
    /// non-fretted notes.
    pub fn capo(&self) -> Option<Capo> {
        match self.content {
            DescribedContent::Fretted { capo, .. } => Some(capo),
            DescribedContent::Pitched { .. } | DescribedContent::Percussion { .. } => None,
        }
    }

    /// Returns the percussion sound identity and kit name, or `None` for
    /// pitched notes.
    pub fn percussion(&self) -> Option<(PercussionSoundId, &str)> {
        match &self.content {
            DescribedContent::Percussion { sound, name, .. } => Some((*sound, name)),
            DescribedContent::Fretted { .. } | DescribedContent::Pitched { .. } => None,
        }
    }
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
                let note = Note::fretted(NoteId::new(index).unwrap(), e4, open_first);
                let position = MeasurePosition::new(measure, onset.unwrap());
                events.push(
                    Event::new(EventId::new(index).unwrap(), position, quarter, note).unwrap(),
                );
            }
        }
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
        let staff = Staff::new(StaffId::new(1).unwrap(), [voice]).unwrap();
        let guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
        let part = Part::new(PartId::new(1).unwrap(), guitar, [staff]).unwrap();
        let timeline = Timeline::new(measures).unwrap();
        Project::new(
            ProjectId::new(1).unwrap(),
            timeline,
            Some(Score::new([part]).unwrap()),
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
