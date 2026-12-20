//! Errors for invalid values and invalid project structure.
//!
//! [`ValueError`] rejects a single malformed value, such as a zero denominator
//! or the reserved nil identity. [`StructureError`] rejects a project candidate
//! whose values are individually valid but do not fit together. Neither error
//! changes a project that already exists: a candidate that fails validation is
//! simply never constructed.

use std::fmt;

use crate::{
    Alteration, Capo, ClipId, EventId, Fret, LocalOffset, MeasureId, MeasurePosition, NoteId,
    Occurrence, OrdinaryLength, PartId, Rational, SourceFrame, SourceId, SpelledPitch, StaffId,
    Step, StringCount, StringNumber, TrackId, VoiceSlot, WrittenValue,
};

/// A value that cannot represent a valid musical coordinate, identity or pitch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueError {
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
}

impl fmt::Display for ValueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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
}

impl fmt::Display for StructureError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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
        }
    }
}

impl std::error::Error for StructureError {}
