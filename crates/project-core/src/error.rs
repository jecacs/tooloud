//! Errors for invalid values and invalid project structure.
//!
//! [`ValueError`] rejects a single malformed value, such as a zero denominator
//! or the reserved nil identity. [`StructureError`] rejects a project candidate
//! whose values are individually valid but do not fit together. Neither error
//! changes a project that already exists: a candidate that fails validation is
//! simply never constructed.

use std::fmt;

use crate::instrument::MAX_ELECTRIC_GUITAR_STRINGS;
use crate::{
    Alteration, Capo, Clef, ClipId, EventId, Fret, GraceEventId, KeySignature, LocalOffset,
    MeasureId, MeasurePosition, NoteId, Occurrence, OrdinaryLength, PartId, PercussionSoundId,
    Rational, SourceFrame, SourceId, SpelledPitch, StaffId, Step, StringCount, StringNumber,
    TrackId, VoiceNumber, VoiceSlot, WrittenValue,
};

/// A value that cannot represent valid project content.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueError {
    /// A bend does not have a supported number, timing or height of points.
    InvalidFrettedBend,
    /// A song credit is too long or contains surrounding whitespace or forbidden characters.
    InvalidSongMetadata,
    /// A rehearsal label is empty, too long or contains forbidden characters.
    InvalidSectionLabel,
    /// Beat text is empty, too long or contains forbidden characters.
    InvalidBeatText,
    /// Identity value zero is reserved as the nil identity.
    NilIdentity,
    /// A fraction had a zero denominator.
    ZeroDenominator,
    /// An exact arithmetic result does not fit the `i64 / u64` representation.
    ArithmeticOverflow,
    /// An ordinary length or measure length was zero or negative.
    NonPositiveLength(Rational),
    /// A measure-relative offset was negative.
    NegativeOffset(Rational),
    /// A written value had more augmentation dots than supported.
    TooManyDots(u8),
    /// A chord needs at least one note. An event without notes is a rest.
    EmptyChord,
    /// An event would hold more than [`Event::MAX_NOTES`](crate::Event::MAX_NOTES)
    /// notes.
    TooManyNotes,
    /// String number 0 does not exist. Strings are numbered from 1.
    ZeroStringNumber,
    /// Voice number 0 does not exist. Voices are numbered from 1.
    ZeroVoiceNumber,
    /// Pass 0 of a measure does not exist. Passes are counted from 1.
    ZeroPass,
    /// A source needs at least one frame.
    EmptySource,
    /// A source holds more frames than
    /// [`Source::MAX_FRAMES`](crate::Source::MAX_FRAMES).
    SourceTooLong(u64),
    /// A source range must start before it ends.
    EmptySourceRange {
        /// The first frame.
        start: SourceFrame,
        /// The exclusive end frame.
        end: SourceFrame,
    },
    /// A tuning needs at least one string.
    EmptyTuning,
    /// A tuning has more strings than a string number can address. The
    /// [`StringCount`] is exact when the size hint of the unread input fixes
    /// the length and the total fits in a `usize`, and a lower bound
    /// otherwise.
    TooManyStrings(StringCount),
    /// An electric guitar tuning has more than nine strings.
    TooManyElectricGuitarStrings(usize),
    /// A key signature has more than seven sharps or flats.
    KeySignatureOutOfRange(i8),
    /// A capo clamps a fret above the highest fret of the instrument.
    CapoBeyondFretboard {
        /// The rejected capo.
        capo: Capo,
        /// The highest physical fret of the instrument.
        highest_fret: Fret,
    },
    /// A spelled pitch lies outside MIDI 0 to 127.
    PitchOutOfRange {
        /// The step name of the rejected pitch.
        step: Step,
        /// The alteration of the rejected pitch.
        alteration: Alteration,
        /// The octave of the rejected pitch.
        octave: i8,
    },
    /// A percussion sound name was empty or whitespace-only.
    EmptyPercussionName,
    /// A percussion sound name exceeded
    /// [`PercussionSound::MAX_NAME_LEN`](crate::PercussionSound::MAX_NAME_LEN) bytes.
    PercussionNameTooLong,
    /// A MIDI note number lay outside 0 to 127.
    MidiOutOfRange(u8),
    /// A percussion kit needs at least one sound.
    EmptyPercussionKit,
    /// A percussion kit holds at most
    /// [`PercussionKit::MAX_SOUNDS`](crate::PercussionKit::MAX_SOUNDS) sounds.
    TooManyPercussionSounds,
    /// Two sounds in one percussion kit shared an identity.
    DuplicatePercussionSound(PercussionSoundId),
    /// A percussion sound identity was not found in the kit.
    UnknownPercussionSound(PercussionSoundId),
    /// An unpitched percussion note cannot hold a written pitch override.
    PercussionHasNoPitch,
    /// A time signature numerator was zero or its denominator was not a
    /// supported power of two (1, 2, 4, 8, 16, 32 or 64).
    InvalidTimeSignature {
        /// The rejected numerator.
        numerator: u8,
        /// The rejected denominator.
        denominator: u8,
    },
    /// A pickup measure was not strictly shorter than its nominal time
    /// signature.
    PickupNotShorterThanMeter {
        /// The actual length supplied.
        actual: OrdinaryLength,
        /// The nominal length of the time signature.
        nominal: OrdinaryLength,
    },
    /// A pickup measure requires an explicit time signature.
    PickupRequiresTimeSignature,
    /// A tuplet ratio had a zero term or equal actual and normal counts.
    InvalidTupletRatio {
        /// The rejected actual note count.
        actual: u16,
        /// The rejected normal note count.
        normal: u16,
    },
    /// A repeat count must be at least 2.
    InvalidRepeatCount(u8),
    /// A repeat ending must list at least one pass number.
    EmptyEnding,
    /// A repeat ending listed more than
    /// [`Ending::MAX_PASSES`](crate::Ending::MAX_PASSES) pass numbers.
    TooManyEndingPasses,
    /// A repeat ending listed pass 0; passes count from 1.
    ZeroEndingPass,
    /// A repeat ending listed the same pass number twice.
    DuplicateEndingPass(u8),
    /// Transposing a key signature moved outside seven sharps or flats.
    UnrepresentableTransposedKey,
}

impl fmt::Display for ValueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFrettedBend => formatter.write_str("invalid fretted bend curve"),
            Self::InvalidSectionLabel => formatter.write_str("invalid section label"),
            Self::InvalidBeatText => formatter.write_str("invalid beat text"),
            Self::InvalidSongMetadata => formatter.write_str(
                "song credits must be single lines of at most 160 characters without surrounding whitespace or forbidden characters",
            ),
            Self::NilIdentity => formatter.write_str("identity value zero is reserved"),
            Self::ZeroDenominator => formatter.write_str("fraction denominator must be nonzero"),
            Self::ArithmeticOverflow => {
                formatter.write_str("exact musical arithmetic exceeds the representable range")
            }
            Self::NonPositiveLength(length) => {
                write!(
                    formatter,
                    "length must be positive, got {length} quarter notes"
                )
            }
            Self::NegativeOffset(offset) => {
                write!(
                    formatter,
                    "local offset must not be negative, got {offset} quarter notes"
                )
            }
            Self::TooManyDots(dots) => write!(
                formatter,
                "a written value supports at most {} dots, got {dots}",
                WrittenValue::MAX_DOTS
            ),
            Self::TooManyNotes => write!(
                formatter,
                "an event holds at most {} notes",
                crate::Event::MAX_NOTES
            ),
            Self::EmptyChord => formatter
                .write_str("a chord needs at least one note; an event without notes is a rest"),
            Self::ZeroStringNumber => formatter.write_str("strings are numbered from 1"),
            Self::ZeroVoiceNumber => formatter.write_str("voices are numbered from 1"),
            Self::ZeroPass => formatter.write_str("passes are counted from 1"),
            Self::EmptySource => formatter.write_str("a source needs at least one frame"),
            Self::SourceTooLong(frames) => write!(
                formatter,
                "a source holds at most {} frames, got {frames}",
                crate::Source::MAX_FRAMES
            ),
            Self::EmptySourceRange { start, end } => write!(
                formatter,
                "a source range must start before it ends, got {} to {}",
                start.get(),
                end.get()
            ),
            Self::EmptyTuning => formatter.write_str("a tuning needs at least one string"),
            Self::TooManyStrings(count) => write!(
                formatter,
                "a tuning holds at most {} strings, got {count}",
                u8::MAX
            ),
            Self::TooManyElectricGuitarStrings(count) => write!(
                formatter,
                "an electric guitar holds at most {MAX_ELECTRIC_GUITAR_STRINGS} strings, got {count}"
            ),
            Self::KeySignatureOutOfRange(fifths) => write!(
                formatter,
                "a key signature holds at most seven sharps or flats, got {fifths} fifths"
            ),
            Self::CapoBeyondFretboard { capo, highest_fret } => write!(
                formatter,
                "a capo at fret {} lies beyond the highest fret {}",
                capo.fret(),
                highest_fret.get()
            ),
            Self::PitchOutOfRange {
                step,
                alteration,
                octave,
            } => write!(
                formatter,
                "pitch {step:?} {alteration:?} {octave} lies outside MIDI 0 to 127"
            ),
            Self::EmptyPercussionName => {
                formatter.write_str("a percussion sound name must not be empty")
            }
            Self::PercussionNameTooLong => write!(
                formatter,
                "a percussion sound name may be at most {} bytes",
                crate::PercussionSound::MAX_NAME_LEN
            ),
            Self::MidiOutOfRange(midi) => {
                write!(formatter, "MIDI note {midi} lies outside 0 to 127")
            }
            Self::EmptyPercussionKit => {
                formatter.write_str("a percussion kit needs at least one sound")
            }
            Self::TooManyPercussionSounds => write!(
                formatter,
                "a percussion kit holds at most {} sounds",
                crate::PercussionKit::MAX_SOUNDS
            ),
            Self::DuplicatePercussionSound(sound) => {
                write!(
                    formatter,
                    "percussion sound {sound:?} appears twice in the kit"
                )
            }
            Self::UnknownPercussionSound(sound) => {
                write!(formatter, "percussion sound {sound:?} is not in the kit")
            }
            Self::PercussionHasNoPitch => {
                formatter.write_str("an unpitched percussion note has no written pitch override")
            }
            Self::InvalidTimeSignature {
                numerator,
                denominator,
            } => write!(
                formatter,
                "invalid time signature {numerator}/{denominator}"
            ),
            Self::PickupNotShorterThanMeter { actual, nominal } => write!(
                formatter,
                "pickup measure length {actual} must be shorter than nominal meter length {nominal}"
            ),
            Self::PickupRequiresTimeSignature => {
                formatter.write_str("a pickup measure requires a time signature")
            }
            Self::InvalidTupletRatio { actual, normal } => write!(
                formatter,
                "invalid tuplet ratio {actual}:{normal}; counts must be nonzero and distinct"
            ),
            Self::InvalidRepeatCount(times) => {
                write!(formatter, "repeat count must be at least 2, got {times}")
            }
            Self::EmptyEnding => formatter.write_str("a repeat ending needs at least one pass"),
            Self::TooManyEndingPasses => write!(
                formatter,
                "a repeat ending holds at most {} pass numbers",
                crate::Ending::MAX_PASSES
            ),
            Self::ZeroEndingPass => formatter.write_str("repeat ending pass numbers start at 1"),
            Self::DuplicateEndingPass(pass) => {
                write!(formatter, "repeat ending lists pass {pass} more than once")
            }
            Self::UnrepresentableTransposedKey => {
                formatter.write_str("transposed key signature lies outside seven sharps or flats")
            }
        }
    }
}

impl std::error::Error for ValueError {}

/// A project candidate whose values do not fit together.
///
/// Validation reports the first problem in a fixed traversal order, so the
/// same candidate always produces the same error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StructureError {
    /// Historical metadata predates an existing revision or retired identity.
    HistoricalMetadataRegressed,
    /// A timeline must contain at least one measure.
    EmptyTimeline,
    /// Two measures of the timeline share an identity.
    DuplicateMeasure(MeasureId),
    /// A form must play at least one measure.
    EmptyForm,
    /// A form plays a measure that the grid does not contain.
    UnknownFormMeasure(MeasureId),
    /// A form has more entries than
    /// [`Timeline::MAX_OCCURRENCES`](crate::Timeline::MAX_OCCURRENCES), also
    /// the form of a new timeline, which plays every measure of its grid once.
    FormTooLong,
    /// A project would hold more sources than
    /// [`Media::MAX_SOURCES`](crate::Media::MAX_SOURCES).
    TooManySources,
    /// A project would hold more audio tracks than
    /// [`Media::MAX_TRACKS`](crate::Media::MAX_TRACKS).
    TooManyTracks,
    /// The track given would hold more clips than
    /// [`Track::MAX_CLIPS`](crate::Track::MAX_CLIPS).
    TooManyClips(TrackId),
    /// The end of the performance, the sum of the lengths the form plays,
    /// does not fit the exact representation of a position.
    PerformanceTooLong,
    /// Two sources share an identity.
    DuplicateSource(SourceId),
    /// Two audio tracks share an identity.
    DuplicateTrack(TrackId),
    /// Two clips share an identity, even on different tracks.
    DuplicateClip(ClipId),
    /// A clip plays a source the project does not hold.
    MissingSource {
        /// The clip.
        clip: ClipId,
        /// The source it names.
        source: SourceId,
    },
    /// A clip's range ends after the last frame of its source.
    RangeBeyondSource {
        /// The clip.
        clip: ClipId,
        /// The exclusive end of its range.
        end: SourceFrame,
        /// The number of frames the source holds.
        frames: u64,
    },
    /// A clip links to an occurrence that the form no longer starts where the
    /// link says. The link must be resolved before the form can change.
    StaleOccurrenceLink {
        /// The clip.
        clip: ClipId,
        /// The occurrence it links to.
        occurrence: Occurrence,
    },
    /// Two parts of the score share an identity.
    DuplicatePart(PartId),
    /// A score would hold more parts than
    /// [`Score::MAX_PARTS`](crate::Score::MAX_PARTS).
    TooManyParts,
    /// A part would hold more staves than
    /// [`Part::MAX_STAVES`](crate::Part::MAX_STAVES).
    TooManyStaves(PartId),
    /// A staff would hold more voices than
    /// [`Staff::MAX_VOICES`](crate::Staff::MAX_VOICES).
    TooManyVoices(StaffId),
    /// A voice would hold more ordinary events than
    /// [`Voice::MAX_EVENTS`](crate::Voice::MAX_EVENTS).
    TooManyEvents(VoiceNumber),
    /// Two staves of the score share an identity, even in different parts.
    DuplicateStaff(StaffId),
    /// A staff has two voices with the same number.
    DuplicateVoice(VoiceSlot),
    /// Two events of the score share an identity.
    DuplicateEvent(EventId),
    /// Two notes of the score share an identity.
    DuplicateNote(NoteId),
    /// An event refers to a measure that the timeline does not contain.
    MissingMeasure {
        /// The event with the dangling measure reference.
        event: EventId,
        /// The measure that does not exist.
        measure: MeasureId,
    },
    /// An event ends after the actual end of its measure.
    MeasureOverflow {
        /// The event that does not fit.
        event: EventId,
        /// The measure and local onset of the event.
        position: MeasurePosition,
        /// The exclusive end of the event.
        end: LocalOffset,
        /// The actual length of the measure.
        measure_length: OrdinaryLength,
    },
    /// An event starts before the previous event of its voice ends.
    ///
    /// The events of a voice must be listed in time order without overlap.
    /// Simultaneous notes belong in another voice or, later, in a chord.
    EventOutOfSequence {
        /// The voice that holds both events.
        voice: VoiceSlot,
        /// The event listed first.
        previous: EventId,
        /// The event that starts too early.
        event: EventId,
    },
    /// A note uses a string that its instrument does not have.
    StringNotOnInstrument {
        /// The note with the invalid string.
        note: NoteId,
        /// The string the note names.
        string: StringNumber,
        /// The number of strings on the instrument.
        string_count: usize,
    },
    /// More pairs of notes share a string at once than validation reports.
    ///
    /// Each such pair is one
    /// [`Diagnostic::StringConflict`](crate::Diagnostic::StringConflict).
    /// Simultaneous notes on one string make a number of pairs that grows with
    /// the square of their count, across chords, voices and staves alike, so
    /// validation stops at
    /// [`Project::MAX_STRING_CONFLICTS`](crate::Project::MAX_STRING_CONFLICTS)
    /// pairs instead of reporting an incomplete result.
    TooManyStringConflicts {
        /// The part where the running count, taken over the parts in score
        /// order, passed the limit. It need not be the part that a batch
        /// changed, since every part's conflicts count.
        part: PartId,
        /// The most pairs a project may hold.
        limit: usize,
    },
    /// The written pitch of a note needs more than a double sharp or flat, or
    /// lies outside MIDI 0 to 127.
    UnrepresentableWrittenPitch {
        /// The note whose written pitch cannot be spelled.
        note: NoteId,
    },
    /// A written spelling override names a pitch other than the one the
    /// transposition gives. An override may only respell that pitch.
    WrittenOverrideMismatch {
        /// The note with the override.
        note: NoteId,
        /// The rejected written spelling.
        written: SpelledPitch,
    },
    /// A note's content kind (fretted, pitched or percussion) does not match
    /// the instrument assigned to its part.
    NoteInstrumentMismatch {
        /// The mismatched note.
        note: NoteId,
        /// The part whose instrument disagrees with the note kind.
        part: PartId,
    },
    /// A percussion note names a sound identity that its part's kit lacks.
    UnknownPercussionSound {
        /// The note.
        note: NoteId,
        /// The missing sound identity.
        sound: PercussionSoundId,
    },
    /// A voice would hold more grace events than
    /// [`Voice::MAX_GRACE_EVENTS`](crate::Voice::MAX_GRACE_EVENTS).
    TooManyGraceEvents(VoiceNumber),
    /// A staff would hold more clef changes than
    /// [`Staff::MAX_CLEFS`](crate::Staff::MAX_CLEFS).
    TooManyClefs(StaffId),
    /// A staff would hold more key changes than
    /// [`Staff::MAX_KEY_CHANGES`](crate::Staff::MAX_KEY_CHANGES).
    TooManyKeyChanges(StaffId),
    /// A staff would hold more dynamic markings than
    /// [`Staff::MAX_DYNAMICS`](crate::Staff::MAX_DYNAMICS).
    TooManyDynamics(StaffId),
    /// A score would hold more ties than [`Score::MAX_TIES`](crate::Score::MAX_TIES).
    TooManyTies,
    /// The score has more than [`Score::MAX_TRANSITIONS`](crate::Score::MAX_TRANSITIONS) relations.
    TooManyTransitions,
    /// A written fretted transition has incompatible or conflicting endpoints.
    InvalidTransition,
    /// A timeline would hold more written tempo marks than
    /// [`Timeline::MAX_WRITTEN_TEMPOS`](crate::Timeline::MAX_WRITTEN_TEMPOS).
    TooManyWrittenTempos,
    /// A timeline would hold more repeat markers than
    /// [`Timeline::MAX_OCCURRENCES`](crate::Timeline::MAX_OCCURRENCES).
    TooManyRepeatMarkers,
    /// Section labels exceed the maximum size of the written grid.
    TooManySectionLabels,
    /// A section label names a measure outside the written grid.
    UnknownSectionMeasure(MeasureId),
    /// A measure has more than one section label.
    DuplicateSectionLabel(MeasureId),
    /// Two grace events share an identity.
    DuplicateGraceEvent(GraceEventId),
    /// Two grace events in one voice share the same position and sequence slot.
    DuplicateGracePosition {
        /// The voice.
        voice: VoiceSlot,
        /// The shared position.
        position: MeasurePosition,
        /// The shared sequence number.
        sequence: u16,
    },
    /// A grace event is listed before an earlier grace event in its voice.
    GraceOutOfSequence {
        /// The voice.
        voice: VoiceSlot,
        /// The earlier grace event.
        previous: GraceEventId,
        /// The out-of-order grace event.
        grace: GraceEventId,
    },
    /// A grace event refers to a measure that the timeline lacks.
    MissingGraceMeasure {
        /// The grace event.
        grace: GraceEventId,
        /// The missing measure.
        measure: MeasureId,
    },
    /// A grace event's local offset lies past the end of its measure.
    GraceOutOfMeasure {
        /// The grace event.
        grace: GraceEventId,
        /// Its position.
        position: MeasurePosition,
        /// The actual length of the measure.
        measure_length: OrdinaryLength,
    },
    /// A grace note carries Let ring, which requires an ordinary event.
    LetRingOnGrace(NoteId),
    /// A grace note carries Palm mute, which requires an ordinary event.
    PalmMuteOnGrace(NoteId),
    /// A grace note carries an articulation that requires an ordinary event.
    ArticulationOnGrace(NoteId),
    /// A grace note carries written vibrato, which requires an ordinary event.
    VibratoOnGrace(NoteId),
    /// A grace note carries a bend, which requires an ordinary event.
    BendOnGrace(NoteId),
    /// A note with a bend is open or has an invalid or mismatched stop.
    InvalidBendTarget(NoteId),
    /// The bend sends the note's pitch above MIDI 127.
    BendPitchOutOfRange(NoteId),
    /// A new fretted articulation needs a consistent stop and a playable harmonic touch.
    InvalidArticulationTarget(NoteId),
    /// The performed harmonic pitch exceeds MIDI 127.
    HarmonicPitchOutOfRange(NoteId),
    /// Tremolo picking needs more time than one picking interval.
    TremoloPickingTooShort(NoteId),
    /// A tremolo-bar gesture requires a sounding fretted attack without incompatible marks.
    InvalidTremoloBarVibrato(EventId),
    /// A pick direction requires fretted notes on a fretted instrument.
    InvalidPickStroke(EventId),
    /// Beat text requires fretted notes on a fretted instrument.
    InvalidBeatText(EventId),
    /// The same fretted tone carries more than one mark.
    ConflictingFrettedMarks(NoteId),
    /// A staff has two clef changes at the same position.
    DuplicateClefChange {
        /// The staff.
        staff: StaffId,
        /// The duplicated position.
        position: MeasurePosition,
    },
    /// A staff clef change is listed out of timeline order.
    ClefOutOfOrder {
        /// The staff.
        staff: StaffId,
        /// The out-of-order position.
        position: MeasurePosition,
    },
    /// A clef does not match the part's pitched vs percussion instrument family.
    ClefOnWrongInstrument {
        /// The part.
        part: PartId,
        /// The staff.
        staff: StaffId,
        /// The incompatible clef.
        clef: Clef,
    },
    /// A staff has two key changes in the same measure.
    DuplicateKeyChange {
        /// The staff.
        staff: StaffId,
        /// The measure.
        measure: MeasureId,
    },
    /// A staff key change is listed out of timeline order.
    KeyChangeOutOfOrder {
        /// The staff.
        staff: StaffId,
        /// The measure.
        measure: MeasureId,
    },
    /// An unpitched percussion part cannot carry key signatures.
    KeySignatureOnPercussion {
        /// The percussion part.
        part: PartId,
        /// The staff carrying the key change.
        staff: StaffId,
    },
    /// A written key signature on a transposing staff yields an unrepresentable
    /// concert key signature outside seven sharps or flats.
    UnrepresentableConcertKey {
        /// The part.
        part: PartId,
        /// The staff.
        staff: StaffId,
        /// The measure.
        measure: MeasureId,
        /// The written key signature.
        written: KeySignature,
    },
    /// A staff has two dynamics with the same position and voice scope.
    DuplicateDynamic {
        /// The staff.
        staff: StaffId,
        /// The position.
        position: MeasurePosition,
        /// The voice scope (`None` for staff-wide).
        voice: Option<VoiceNumber>,
    },
    /// A staff dynamic marking is listed out of timeline order.
    DynamicOutOfOrder {
        /// The staff.
        staff: StaffId,
        /// The out-of-order position.
        position: MeasurePosition,
    },
    /// A dynamic marking targets a voice number the staff does not contain.
    UnknownDynamicVoice {
        /// The staff.
        staff: StaffId,
        /// The missing voice number.
        voice: VoiceNumber,
    },
    /// A contextual marking refers to a measure that the timeline lacks.
    UnknownMarkingMeasure(MeasureId),
    /// A contextual marking lies at or past the end of its measure.
    MarkingOutOfMeasure {
        /// The position.
        position: MeasurePosition,
        /// The actual length of the measure.
        measure_length: OrdinaryLength,
    },
    /// A tie references a note that is not an ordinary note in the score.
    UnknownTieNote(NoteId),
    /// A tie starts and ends on the same note.
    SelfTie(NoteId),
    /// A tie connects notes in different voices.
    CrossVoiceTie {
        /// The source note.
        from: NoteId,
        /// The destination note.
        to: NoteId,
    },
    /// An endpoint of a tie carries the Dead articulation.
    DeadTie(NoteId),
    /// An endpoint of a tie carries written vibrato.
    VibratoTie(NoteId),
    /// An endpoint of a tie carries a written bend.
    BendTie(NoteId),
    /// An endpoint of a tie carries Ghost, a harmonic or tremolo picking.
    ArticulationTie(NoteId),
    /// An endpoint of a tie belongs to an attack with tremolo-bar vibrato.
    TremoloBarVibratoTie(NoteId),
    /// A tie involves an unpitched percussion note.
    PercussionTie {
        /// The source note.
        from: NoteId,
        /// The destination note.
        to: NoteId,
    },
    /// A tie connects notes with different sounding MIDI pitches.
    TiePitchMismatch {
        /// The source note.
        from: NoteId,
        /// The destination note.
        to: NoteId,
    },
    /// A tie connects notes that are not rhythmically contiguous in the same
    /// measure or across an adjacent pair of measures in the form.
    InvalidTieAdjacency {
        /// The source note.
        from: NoteId,
        /// The destination note.
        to: NoteId,
    },
    /// The same tie appears more than once in the score.
    DuplicateTie {
        /// The source note.
        from: NoteId,
        /// The destination note.
        to: NoteId,
    },
    /// Two ties share a source note into the same destination measure, or share
    /// a destination note from the same source measure.
    AmbiguousTie {
        /// The source note.
        from: NoteId,
        /// The destination note.
        to: NoteId,
    },
    /// A repeat marker refers to a measure the timeline lacks.
    UnknownRepeatMeasure(MeasureId),
    /// Two repeat markers refer to the same measure.
    DuplicateRepeatMarker(MeasureId),
    /// The signs and performed order do not describe an editable repeat form.
    NoncanonicalRepeatForm,
    /// The edit has no target or its written boundaries are out of order.
    InvalidRepeatSection,
    /// The written extents of two complete sections intersect.
    RepeatSectionOverlap,
    /// No repeat section starts at the measure named for replacement.
    UnknownRepeatSection(MeasureId),
    /// Shortening the form would move a valid linear tempo point beyond it.
    RepeatTempoOutsideForm,
    /// Two written tempo marks share the same measure position.
    DuplicateWrittenTempo(MeasurePosition),
}

impl fmt::Display for StructureError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HistoricalMetadataRegressed => {
                formatter.write_str("historical revision or entity watermark regressed")
            }
            Self::EmptyTimeline => formatter.write_str("a timeline needs at least one measure"),
            Self::DuplicateMeasure(measure) => {
                write!(formatter, "measure identity {measure:?} appears twice")
            }
            Self::EmptyForm => formatter.write_str("a form needs at least one measure"),
            Self::UnknownFormMeasure(measure) => {
                write!(
                    formatter,
                    "the form plays measure {measure:?}, which the grid lacks"
                )
            }
            Self::FormTooLong => write!(
                formatter,
                "a form holds at most {} entries",
                crate::Timeline::MAX_OCCURRENCES
            ),
            Self::TooManySources => write!(
                formatter,
                "a project holds at most {} sources",
                crate::Media::MAX_SOURCES
            ),
            Self::TooManyTracks => write!(
                formatter,
                "a project holds at most {} audio tracks",
                crate::Media::MAX_TRACKS
            ),
            Self::TooManyClips(track) => write!(
                formatter,
                "track {track:?} holds at most {} clips",
                crate::Track::MAX_CLIPS
            ),
            Self::PerformanceTooLong => {
                formatter.write_str("the end of the performance cannot be represented")
            }
            Self::DuplicateSource(source) => {
                write!(formatter, "source identity {source:?} appears twice")
            }
            Self::DuplicateTrack(track) => {
                write!(formatter, "track identity {track:?} appears twice")
            }
            Self::DuplicateClip(clip) => write!(formatter, "clip identity {clip:?} appears twice"),
            Self::MissingSource { clip, source } => write!(
                formatter,
                "clip {clip:?} plays source {source:?}, which the project lacks"
            ),
            Self::RangeBeyondSource { clip, end, frames } => write!(
                formatter,
                "clip {clip:?} plays up to frame {}, but its source holds {frames} frames",
                end.get()
            ),
            Self::StaleOccurrenceLink { clip, occurrence } => write!(
                formatter,
                "clip {clip:?} links to {occurrence:?}, which the form no longer places there"
            ),
            Self::DuplicatePart(part) => write!(formatter, "part identity {part:?} appears twice"),
            Self::TooManyParts => write!(
                formatter,
                "a score holds at most {} parts",
                crate::Score::MAX_PARTS
            ),
            Self::TooManyStaves(part) => write!(
                formatter,
                "part {part:?} holds at most {} staves",
                crate::Part::MAX_STAVES
            ),
            Self::TooManyVoices(staff) => write!(
                formatter,
                "staff {staff:?} holds at most {} voices",
                crate::Staff::MAX_VOICES
            ),
            Self::TooManyEvents(voice) => write!(
                formatter,
                "voice {} holds at most {} events",
                voice.get(),
                crate::Voice::MAX_EVENTS
            ),
            Self::DuplicateStaff(staff) => {
                write!(formatter, "staff identity {staff:?} appears twice")
            }
            Self::DuplicateVoice(voice) => write!(formatter, "voice slot {voice:?} appears twice"),
            Self::DuplicateEvent(event) => {
                write!(formatter, "event identity {event:?} appears twice")
            }
            Self::DuplicateNote(note) => write!(formatter, "note identity {note:?} appears twice"),
            Self::MissingMeasure { event, measure } => write!(
                formatter,
                "event {event:?} refers to measure {measure:?}, which the timeline lacks"
            ),
            Self::MeasureOverflow {
                event,
                position,
                end,
                measure_length,
            } => write!(
                formatter,
                "event {event:?} starts at {} and ends at {end} quarter notes into measure {:?}, which holds {measure_length} quarter notes",
                position.offset(),
                position.measure()
            ),
            Self::EventOutOfSequence {
                voice,
                previous,
                event,
            } => write!(
                formatter,
                "event {event:?} in voice {voice:?} starts before event {previous:?} ends"
            ),
            Self::StringNotOnInstrument {
                note,
                string,
                string_count,
            } => write!(
                formatter,
                "note {note:?} uses string {}, but the instrument has {string_count} strings",
                string.get()
            ),
            Self::TooManyStringConflicts { part, limit } => write!(
                formatter,
                "part {part:?} brings the project past {limit} pairs of notes that share a string at once"
            ),
            Self::UnrepresentableWrittenPitch { note } => write!(
                formatter,
                "the written pitch of note {note:?} needs more than a double sharp or flat, or lies outside MIDI 0 to 127"
            ),
            Self::WrittenOverrideMismatch { note, written } => write!(
                formatter,
                "written override {written:?} of note {note:?} is not the transposed pitch"
            ),
            Self::NoteInstrumentMismatch { note, part } => write!(
                formatter,
                "note {note:?} does not match the instrument kind of part {part:?}"
            ),
            Self::UnknownPercussionSound { note, sound } => write!(
                formatter,
                "note {note:?} names percussion sound {sound:?}, which its kit lacks"
            ),
            Self::TooManyGraceEvents(voice) => write!(
                formatter,
                "voice {} holds at most {} grace events",
                voice.get(),
                crate::Voice::MAX_GRACE_EVENTS
            ),
            Self::TooManyClefs(staff) => write!(
                formatter,
                "staff {staff:?} holds at most {} clef changes",
                crate::Staff::MAX_CLEFS
            ),
            Self::TooManyKeyChanges(staff) => write!(
                formatter,
                "staff {staff:?} holds at most {} key changes",
                crate::Staff::MAX_KEY_CHANGES
            ),
            Self::TooManyDynamics(staff) => write!(
                formatter,
                "staff {staff:?} holds at most {} dynamic markings",
                crate::Staff::MAX_DYNAMICS
            ),
            Self::TooManyTransitions => write!(
                formatter,
                "a score can have at most {} written fretted transitions",
                crate::Score::MAX_TRANSITIONS
            ),
            Self::InvalidTransition => formatter.write_str("invalid written fretted transition"),
            Self::TooManyTies => write!(
                formatter,
                "a score holds at most {} ties",
                crate::Score::MAX_TIES
            ),
            Self::TooManyWrittenTempos => write!(
                formatter,
                "a timeline holds at most {} written tempo marks",
                crate::Timeline::MAX_WRITTEN_TEMPOS
            ),
            Self::TooManySectionLabels => formatter.write_str("too many section labels"),
            Self::UnknownSectionMeasure(measure) => {
                write!(formatter, "section label for unknown measure {measure:?}")
            }
            Self::DuplicateSectionLabel(measure) => {
                write!(formatter, "multiple section labels for measure {measure:?}")
            }
            Self::TooManyRepeatMarkers => write!(
                formatter,
                "a timeline holds at most {} repeat markers",
                crate::Timeline::MAX_OCCURRENCES
            ),
            Self::DuplicateGraceEvent(grace) => {
                write!(formatter, "grace event identity {grace:?} appears twice")
            }
            Self::DuplicateGracePosition {
                voice,
                position,
                sequence,
            } => write!(
                formatter,
                "voice {voice:?} has two grace events at {position:?} sequence {sequence}"
            ),
            Self::GraceOutOfSequence {
                voice,
                previous,
                grace,
            } => write!(
                formatter,
                "grace event {grace:?} in voice {voice:?} appears before {previous:?}"
            ),
            Self::MissingGraceMeasure { grace, measure } => write!(
                formatter,
                "grace event {grace:?} refers to measure {measure:?}, which the timeline lacks"
            ),
            Self::GraceOutOfMeasure {
                grace,
                position,
                measure_length,
            } => write!(
                formatter,
                "grace event {grace:?} at offset {} lies past measure length {measure_length}",
                position.offset()
            ),
            Self::LetRingOnGrace(note) => {
                write!(formatter, "grace note {note:?} cannot carry Let ring")
            }
            Self::PalmMuteOnGrace(note) => {
                write!(formatter, "grace note {note:?} cannot carry Palm mute")
            }
            Self::ArticulationOnGrace(note) => {
                write!(
                    formatter,
                    "grace note {note:?} cannot carry a fretted articulation"
                )
            }
            Self::VibratoOnGrace(note) => {
                write!(formatter, "grace note {note:?} cannot carry vibrato")
            }
            Self::BendOnGrace(note) => {
                write!(formatter, "grace note {note:?} cannot carry a bend")
            }
            Self::InvalidBendTarget(note) => {
                write!(
                    formatter,
                    "a bend on note {note:?} needs a playable stopped pitch"
                )
            }
            Self::BendPitchOutOfRange(note) => {
                write!(formatter, "a bend on note {note:?} would exceed MIDI 127")
            }
            Self::InvalidArticulationTarget(note) => write!(
                formatter,
                "the articulation on note {note:?} needs a playable stop and, for a harmonic, a valid touch fret"
            ),
            Self::HarmonicPitchOutOfRange(note) => {
                write!(
                    formatter,
                    "the harmonic on note {note:?} would exceed MIDI 127"
                )
            }
            Self::TremoloPickingTooShort(note) => write!(
                formatter,
                "tremolo picking on note {note:?} needs a duration longer than the picking interval"
            ),
            Self::InvalidTremoloBarVibrato(event) => {
                write!(
                    formatter,
                    "event {event:?} cannot carry tremolo-bar vibrato"
                )
            }
            Self::InvalidPickStroke(event) => {
                write!(formatter, "event {event:?} cannot carry a pick direction")
            }
            Self::InvalidBeatText(event) => {
                write!(formatter, "event {event:?} cannot carry beat text")
            }
            Self::ConflictingFrettedMarks(note) => {
                write!(formatter, "fretted note {note:?} can carry only one mark")
            }
            Self::DuplicateClefChange { staff, position } => write!(
                formatter,
                "staff {staff:?} has two clef changes at {position:?}"
            ),
            Self::ClefOutOfOrder { staff, position } => write!(
                formatter,
                "clef change at {position:?} on staff {staff:?} is out of timeline order"
            ),
            Self::ClefOnWrongInstrument { part, staff, clef } => write!(
                formatter,
                "clef {clef:?} on staff {staff:?} does not match the instrument of part {part:?}"
            ),
            Self::DuplicateKeyChange { staff, measure } => write!(
                formatter,
                "staff {staff:?} has two key changes in measure {measure:?}"
            ),
            Self::KeyChangeOutOfOrder { staff, measure } => write!(
                formatter,
                "key change in measure {measure:?} on staff {staff:?} is out of timeline order"
            ),
            Self::KeySignatureOnPercussion { part, staff } => write!(
                formatter,
                "percussion part {part:?} staff {staff:?} cannot hold key signatures"
            ),
            Self::UnrepresentableConcertKey {
                part,
                staff,
                measure,
                written,
            } => write!(
                formatter,
                "written key {written:?} on part {part:?} staff {staff:?} measure {measure:?} transposes outside seven sharps or flats"
            ),
            Self::DuplicateDynamic {
                staff,
                position,
                voice,
            } => write!(
                formatter,
                "staff {staff:?} has two dynamics at {position:?} for voice {voice:?}"
            ),
            Self::DynamicOutOfOrder { staff, position } => write!(
                formatter,
                "dynamic at {position:?} on staff {staff:?} is out of timeline order"
            ),
            Self::UnknownDynamicVoice { staff, voice } => write!(
                formatter,
                "dynamic on staff {staff:?} targets unknown voice {}",
                voice.get()
            ),
            Self::UnknownMarkingMeasure(measure) => write!(
                formatter,
                "marking refers to measure {measure:?}, which the timeline lacks"
            ),
            Self::MarkingOutOfMeasure {
                position,
                measure_length,
            } => write!(
                formatter,
                "marking at offset {} lies outside measure length {measure_length}",
                position.offset()
            ),
            Self::UnknownTieNote(note) => write!(
                formatter,
                "tie references note {note:?}, which is not an ordinary note in the score"
            ),
            Self::SelfTie(note) => write!(formatter, "note {note:?} cannot tie to itself"),
            Self::CrossVoiceTie { from, to } => write!(
                formatter,
                "tie from {from:?} to {to:?} crosses between voices"
            ),
            Self::DeadTie(note) => write!(formatter, "dead note {note:?} cannot be tied"),
            Self::VibratoTie(note) => {
                write!(formatter, "note {note:?} with vibrato cannot be tied")
            }
            Self::BendTie(note) => {
                write!(formatter, "note {note:?} with a bend cannot be tied")
            }
            Self::ArticulationTie(note) => {
                write!(
                    formatter,
                    "note {note:?} with this articulation cannot be tied"
                )
            }
            Self::TremoloBarVibratoTie(note) => {
                write!(
                    formatter,
                    "note {note:?} belongs to an attack with tremolo-bar vibrato and cannot be tied"
                )
            }
            Self::PercussionTie { from, to } => write!(
                formatter,
                "tie from {from:?} to {to:?} involves unpitched percussion"
            ),
            Self::TiePitchMismatch { from, to } => write!(
                formatter,
                "tie from {from:?} to {to:?} connects different sounding pitches"
            ),
            Self::InvalidTieAdjacency { from, to } => write!(
                formatter,
                "tie from {from:?} to {to:?} is not rhythmically contiguous in the score or form"
            ),
            Self::DuplicateTie { from, to } => {
                write!(formatter, "tie from {from:?} to {to:?} appears twice")
            }
            Self::AmbiguousTie { from, to } => {
                write!(formatter, "tie from {from:?} to {to:?} is ambiguous")
            }
            Self::UnknownRepeatMeasure(measure) => write!(
                formatter,
                "repeat marker refers to measure {measure:?}, which the timeline lacks"
            ),
            Self::DuplicateRepeatMarker(measure) => write!(
                formatter,
                "measure {measure:?} has more than one repeat marker"
            ),
            Self::NoncanonicalRepeatForm => {
                formatter.write_str("repeat signs and form do not describe an editable repeat form")
            }
            Self::InvalidRepeatSection => formatter
                .write_str("repeat section lacks a target or its boundaries are out of order"),
            Self::RepeatSectionOverlap => {
                formatter.write_str("repeat sections overlap in written order")
            }
            Self::UnknownRepeatSection(measure) => {
                write!(formatter, "no repeat section starts at {measure:?}")
            }
            Self::RepeatTempoOutsideForm => {
                formatter.write_str("a tempo point lies outside the shortened repeat form")
            }
            Self::DuplicateWrittenTempo(position) => write!(
                formatter,
                "more than one written tempo mark sits at {position:?}"
            ),
        }
    }
}

impl std::error::Error for StructureError {}
