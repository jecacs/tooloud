//! Measure-relative musical time.
//!
//! These values count quarter notes inside a measure. They deliberately have no
//! conversion to frames or to absolute positions: a local offset only gains an
//! absolute meaning through the timeline, and later through the tempo map and
//! repeat expansion. The constant-tempo frame conversion in the crate root
//! applies to absolute positions only.

use std::fmt;
use std::num::{NonZeroU8, NonZeroU16};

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
/// negative lengths are rejected. [`GraceEvent`](crate::GraceEvent) has
/// separate written timing and takes no metrical time.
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

/// An exact rational tuplet ratio: `actual` notes in the time of `normal`
/// notes of the same written value.
///
/// For example, an eighth-note triplet is `3:2` ([`TupletRatio::TRIPLET`]):
/// three written eighth notes occupy the time of two ordinary eighth notes
/// (one quarter beat), so each note's effective length is `(1/2) * (2/3) = 1/3`
/// quarter notes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TupletRatio {
    actual: NonZeroU16,
    normal: NonZeroU16,
}

impl TupletRatio {
    /// A triplet: 3 notes in the time of 2.
    pub const TRIPLET: Self = Self {
        actual: NonZeroU16::new(3).unwrap(),
        normal: NonZeroU16::new(2).unwrap(),
    };

    /// A quintuplet: 5 notes in the time of 4.
    pub const QUINTUPLET: Self = Self {
        actual: NonZeroU16::new(5).unwrap(),
        normal: NonZeroU16::new(4).unwrap(),
    };

    /// Creates a tuplet ratio `actual:normal`.
    ///
    /// Rejects zero terms and equal counts (`actual == normal`, which is a
    /// non-tuplet value) with [`ValueError::InvalidTupletRatio`].
    pub const fn new(actual: u16, normal: u16) -> Result<Self, ValueError> {
        match (NonZeroU16::new(actual), NonZeroU16::new(normal)) {
            (Some(actual), Some(normal)) if actual.get() != normal.get() => {
                Ok(Self { actual, normal })
            }
            _ => Err(ValueError::InvalidTupletRatio { actual, normal }),
        }
    }

    /// Returns how many written notes fit in the tuplet group.
    pub const fn actual(self) -> u16 {
        self.actual.get()
    }

    /// Returns how many normal notes' time the tuplet group occupies.
    pub const fn normal(self) -> u16 {
        self.normal.get()
    }

    /// Returns the exact scaling factor `normal / actual`.
    pub fn factor(self) -> Rational {
        Rational::new(i64::from(self.normal.get()), u64::from(self.actual.get()))
            .expect("nonzero u16 ratio fits Rational")
    }
}

/// The note value written for an event, including augmentation dots and an
/// optional exact tuplet ratio.
///
/// [`WrittenValue::notated_length`] returns the written symbol duration (base
/// value plus dots) before tuplet scaling. [`WrittenValue::length`] returns
/// the effective metrical length after scaling by `tuplet.factor()`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct WrittenValue {
    base: NoteValue,
    dots: u8,
    tuplet: Option<TupletRatio>,
    notated_length: OrdinaryLength,
    length: OrdinaryLength,
}

impl WrittenValue {
    /// An undotted quarter note, one quarter note long.
    pub(crate) const QUARTER: Self = Self {
        base: NoteValue::Quarter,
        dots: 0,
        tuplet: None,
        notated_length: OrdinaryLength(Rational::integer(1)),
        length: OrdinaryLength(Rational::integer(1)),
    };

    /// The largest supported number of augmentation dots.
    pub const MAX_DOTS: u8 = 4;

    /// Creates a non-tuplet written value, rejecting more than
    /// [`Self::MAX_DOTS`] dots with [`ValueError::TooManyDots`].
    pub fn new(base: NoteValue, dots: u8) -> Result<Self, ValueError> {
        let notated_length = Self::dotted_length(base, dots)?;
        Ok(Self {
            base,
            dots,
            tuplet: None,
            notated_length,
            length: notated_length,
        })
    }

    /// Creates a written value scaled by an exact [`TupletRatio`].
    ///
    /// Rejects more than [`Self::MAX_DOTS`] dots with [`ValueError::TooManyDots`]
    /// and unrepresentable scaled fractions with
    /// [`ValueError::ArithmeticOverflow`].
    pub fn with_tuplet(base: NoteValue, dots: u8, tuplet: TupletRatio) -> Result<Self, ValueError> {
        let notated_length = Self::dotted_length(base, dots)?;
        let scaled = notated_length
            .value()
            .checked_mul(tuplet.factor())
            .ok_or(ValueError::ArithmeticOverflow)?;
        Ok(Self {
            base,
            dots,
            tuplet: Some(tuplet),
            notated_length,
            length: OrdinaryLength::new(scaled)?,
        })
    }

    fn dotted_length(base: NoteValue, dots: u8) -> Result<OrdinaryLength, ValueError> {
        if dots > Self::MAX_DOTS {
            return Err(ValueError::TooManyDots(dots));
        }
        let (numerator, denominator) = base.quarters();
        // n dots multiply the undotted length by (2^(n+1) - 1) / 2^n. With at
        // most four dots the factors stay far below the integer limits.
        let length = Rational::new(numerator * ((1 << (dots + 1)) - 1), denominator << dots)?;
        OrdinaryLength::new(length)
    }

    /// Returns the undotted note value.
    pub const fn base(self) -> NoteValue {
        self.base
    }

    /// Returns the number of augmentation dots.
    pub const fn dots(self) -> u8 {
        self.dots
    }

    /// Returns the tuplet ratio, if any.
    pub const fn tuplet(self) -> Option<TupletRatio> {
        self.tuplet
    }

    /// Returns the written symbol length in quarter notes, before tuplet scaling.
    pub const fn notated_length(self) -> OrdinaryLength {
        self.notated_length
    }

    /// Returns the exact effective metrical length in quarter notes.
    pub const fn length(self) -> OrdinaryLength {
        self.length
    }
}

/// A written time signature (`numerator / denominator`).
///
/// The nominal length in quarter notes is `numerator * 4 / denominator`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TimeSignature {
    numerator: NonZeroU8,
    denominator: NonZeroU8,
    nominal_length: OrdinaryLength,
}

impl TimeSignature {
    /// Common time: 4/4 (nominal length 4 quarter notes).
    pub const COMMON_TIME: Self = Self {
        numerator: NonZeroU8::new(4).unwrap(),
        denominator: NonZeroU8::new(4).unwrap(),
        nominal_length: OrdinaryLength(Rational::integer(4)),
    };

    /// Creates a time signature.
    ///
    /// Rejects a zero numerator or a denominator outside `{1, 2, 4, 8, 16, 32, 64}`
    /// with [`ValueError::InvalidTimeSignature`].
    pub fn new(numerator: u8, denominator: u8) -> Result<Self, ValueError> {
        let valid_denom = denominator.is_power_of_two() && denominator <= 64;
        let Some(num) = NonZeroU8::new(numerator) else {
            return Err(ValueError::InvalidTimeSignature {
                numerator,
                denominator,
            });
        };
        if !valid_denom {
            return Err(ValueError::InvalidTimeSignature {
                numerator,
                denominator,
            });
        }
        let denom = NonZeroU8::new(denominator).expect("power of two is nonzero");
        let nominal = Rational::new(i64::from(numerator) * 4, u64::from(denominator))?;
        Ok(Self {
            numerator: num,
            denominator: denom,
            nominal_length: OrdinaryLength::new(nominal)?,
        })
    }

    /// Returns the numerator (beats per measure as written).
    pub const fn numerator(self) -> u8 {
        self.numerator.get()
    }

    /// Returns the denominator (beat unit as written, a power of two up to 64).
    pub const fn denominator(self) -> u8 {
        self.denominator.get()
    }

    /// Returns the nominal measure length in quarter notes.
    pub const fn nominal_length(self) -> OrdinaryLength {
        self.nominal_length
    }
}

/// Whether a measure is a regular bar or an explicit pickup (anacrusis).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MeasureKind {
    /// A regular measure; when metered, an `actual_length` differing from the
    /// nominal time signature is reported as [`Diagnostic::IncompleteMeasure`](crate::Diagnostic::IncompleteMeasure).
    Regular,
    /// An explicit pickup measure, strictly shorter than its nominal time
    /// signature without fake leading silence padding.
    Pickup,
}

/// An unoccupied half-open time interval `[start, end)` within one voice of a
/// measure.
///
/// Written rests occupy time and are never reported as gaps; only true empty
/// intervals appear here.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MeasureGap {
    /// Inclusive start offset of the empty interval.
    pub start: LocalOffset,
    /// Exclusive end offset of the empty interval.
    pub end: LocalOffset,
}
