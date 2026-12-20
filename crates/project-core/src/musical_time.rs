//! Measure-relative musical time.
//!
//! These values count quarter notes inside a measure. They deliberately have no
//! conversion to frames or to absolute positions: a local offset only gains an
//! absolute meaning through the timeline, and later through the tempo map and
//! repeat expansion. The constant-tempo frame conversion in the crate root
//! applies to absolute positions only.

use std::fmt;

use crate::{MeasureId, Rational, ValueError};

/// A nonnegative exact offset from the start of a measure, in quarter notes.
///
/// Zero is the first beat of the measure. Negative offsets are rejected.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct LocalOffset(Rational);

impl LocalOffset {
    /// The start of a measure.
    pub const ZERO: Self = Self(Rational::ZERO);

    /// Creates an offset, rejecting negative values with
    /// [`ValueError::NegativeOffset`].
    pub fn new(offset: Rational) -> Result<Self, ValueError> {
        if offset.numerator() < 0 {
            Err(ValueError::NegativeOffset(offset))
        } else {
            Ok(Self(offset))
        }
    }

    /// Returns the offset in quarter notes.
    pub fn value(self) -> Rational {
        self.0
    }
}

impl fmt::Display for LocalOffset {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// A positive exact length in quarter notes.
///
/// This is the effective length of an ordinary (non-grace) event, and the
/// actual length of a measure, including a shortened pickup measure. Zero and
/// negative lengths are rejected. Grace events, which take no metrical time,
/// will need their own representation.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct OrdinaryLength(Rational);

impl OrdinaryLength {
    /// Creates a length, rejecting zero and negative values with
    /// [`ValueError::NonPositiveLength`].
    pub fn new(length: Rational) -> Result<Self, ValueError> {
        if length.numerator() > 0 {
            Ok(Self(length))
        } else {
            Err(ValueError::NonPositiveLength(length))
        }
    }

    /// Returns the length in quarter notes.
    pub fn value(self) -> Rational {
        self.0
    }
}

impl fmt::Display for OrdinaryLength {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// An exact position inside a specific measure.
///
/// The measure identity and the local offset form the position together, so
/// two events at local zero in different measures have different positions.
/// Inserting an earlier measure changes neither part. Positions in different
/// measures are ordered by the timeline rather than by their identities, so
/// this type deliberately has no ordering of its own.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MeasurePosition {
    measure: MeasureId,
    offset: LocalOffset,
}

impl MeasurePosition {
    /// Pairs a measure with an offset inside it.
    pub fn new(measure: MeasureId, offset: LocalOffset) -> Self {
        Self { measure, offset }
    }

    /// Returns the measure that contains this position.
    pub fn measure(self) -> MeasureId {
        self.measure
    }

    /// Returns the offset from the start of the measure.
    pub fn offset(self) -> LocalOffset {
        self.offset
    }
}

/// An undotted written note value, such as a quarter note.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum NoteValue {
    /// Four quarter notes.
    Whole,
    /// Two quarter notes.
    Half,
    /// One quarter note.
    Quarter,
    /// One half of a quarter note.
    Eighth,
    /// One quarter of a quarter note.
    Sixteenth,
    /// One eighth of a quarter note.
    ThirtySecond,
    /// One sixteenth of a quarter note.
    SixtyFourth,
    /// One thirty-second of a quarter note.
    HundredTwentyEighth,
}

impl NoteValue {
    /// Returns the length in quarter notes as a numerator and a power-of-two
    /// denominator.
    const fn quarters(self) -> (i64, u64) {
        match self {
            Self::Whole => (4, 1),
            Self::Half => (2, 1),
            Self::Quarter => (1, 1),
            Self::Eighth => (1, 2),
            Self::Sixteenth => (1, 4),
            Self::ThirtySecond => (1, 8),
            Self::SixtyFourth => (1, 16),
            Self::HundredTwentyEighth => (1, 32),
        }
    }
}

/// The note value written for an event, including augmentation dots.
///
/// The effective length of an event derives from its written value. Each dot
/// adds half of the previous addition, so a dotted quarter lasts 3/2 quarter
/// notes and a double-dotted quarter 7/4. Tuplets will scale the effective
/// length by an explicit ratio when they are introduced.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct WrittenValue {
    base: NoteValue,
    dots: u8,
    length: OrdinaryLength,
}

impl WrittenValue {
    /// An undotted quarter note, one quarter note long.
    pub(crate) const QUARTER: Self = Self {
        base: NoteValue::Quarter,
        dots: 0,
        length: OrdinaryLength(Rational::integer(1)),
    };

    /// The largest supported number of augmentation dots.
    pub const MAX_DOTS: u8 = 4;

    /// Creates a written value, rejecting more than [`Self::MAX_DOTS`] dots
    /// with [`ValueError::TooManyDots`].
    pub fn new(base: NoteValue, dots: u8) -> Result<Self, ValueError> {
        if dots > Self::MAX_DOTS {
            return Err(ValueError::TooManyDots(dots));
        }
        let (numerator, denominator) = base.quarters();
        // n dots multiply the undotted length by (2^(n+1) - 1) / 2^n. With at
        // most four dots the factors stay far below the integer limits.
        let length = Rational::new(numerator * ((1 << (dots + 1)) - 1), denominator << dots)?;
        Ok(Self {
            base,
            dots,
            length: OrdinaryLength::new(length)?,
        })
    }

    /// Returns the undotted note value.
    pub fn base(self) -> NoteValue {
        self.base
    }

    /// Returns the number of augmentation dots.
    pub fn dots(self) -> u8 {
        self.dots
    }

    /// Returns the exact length in quarter notes.
    pub fn length(self) -> OrdinaryLength {
        self.length
    }
}
