//! Errors for invalid values and invalid project structure.
//!
//! [`ValueError`] rejects a single malformed value, such as a zero denominator
//! or the reserved nil identity. [`StructureError`] rejects a project candidate
//! whose values are individually valid but do not fit together. Neither error
//! changes a project that already exists: a candidate that fails validation is
//! simply never constructed.

use std::fmt;

use crate::{Alteration, MeasureId, Rational, Step};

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
    /// String number 0 does not exist. Strings are numbered from 1.
    ZeroStringNumber,
    /// Voice number 0 does not exist. Voices are numbered from 1.
    ZeroVoiceNumber,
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
                "a written value supports at most four dots, got {dots}"
            ),
            Self::ZeroStringNumber => formatter.write_str("strings are numbered from 1"),
            Self::ZeroVoiceNumber => formatter.write_str("voices are numbered from 1"),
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
}

impl fmt::Display for StructureError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTimeline => formatter.write_str("a timeline needs at least one measure"),
            Self::DuplicateMeasure(measure) => {
                write!(formatter, "measure identity {measure:?} appears twice")
            }
        }
    }
}

impl std::error::Error for StructureError {}
