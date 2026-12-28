//! Exact musical time on the linear performance axis.
//!
//! # Time domains
//!
//! A note passes through several coordinates before it reaches a device. Each
//! has its own type, so one cannot be passed where another is expected:
//!
//! | Domain | Type | Meaning |
//! |---|---|---|
//! | Written position | [`MeasurePosition`](crate::MeasurePosition) | A measure and a [`LocalOffset`](crate::LocalOffset) in quarter notes from its start. It has no time of its own. |
//! | Performance position | [`PerformancePosition`] | Signed quarter notes on the linear axis of the performance, with repeats expanded. Zero is the origin and negative positions lie in pre-roll. |
//! | Elapsed time | [`ElapsedTime`] | Exact signed seconds since the origin, integrated through a [`TempoMap`]. |
//! | Output frame | [`OutputFrame`] | A signed frame at one output [`SampleRate`], rounded once from the elapsed time. [`ElapsedTime::from_frame`] converts it back exactly. |
//! | Source frame | [`SourceFrame`](crate::SourceFrame) | A frame of an immutable [`Source`](crate::Source), counted from its first frame at the source's own rate. [`Source::offset`](crate::Source::offset) gives its exact time after that first frame. |
//!
//! # Tempo map
//!
//! A [`TempoMap`] is an immutable list of [`TempoChange`]s in increasing order
//! of position, the first at the origin. Each change holds from its own
//! position up to the next change, so a position exactly on a change belongs
//! to the new tempo. Before the origin the first tempo continues into
//! pre-roll. A [`TempoMark`] keeps the beat unit, its dots and the number per
//! minute as written, next to the quarter notes per minute that time is
//! computed from: a dotted quarter at 60 plays 90 quarter notes per minute.
//!
//! # Exact integration, rounded once
//!
//! The elapsed time of a position adds the exact durations of the whole
//! segments before it and the exact part of its own segment. Only then is the
//! absolute time rounded, once, to the nearest frame with an exact half
//! rounded up: floor(seconds · rate + 1/2), also before the origin, where
//! −82,687.5 frames become −82,687. Adding frames rounded per segment would
//! drift. One quarter at 113 and one at 131 quarter notes per minute end at
//! frame 47,471 at 48 kHz, whereas the rounded segments, 25,487 and 21,985
//! frames, add up to 47,472. Assign each rounded frame to a half-open block
//! afterwards with [`OutputFrame::offset_in`].
//!
//! The exact time can need far more than 64 bits. After 61 one-quarter steps
//! from 120 down to 60 quarter notes per minute the reduced time has a 169-bit
//! numerator, too wide for a [`Rational`] or a single `i128` fraction. An
//! [`ElapsedTime`] therefore holds an exact fraction of up to
//! [`ElapsedTime::MAX_BITS`] bits per part. A map or a position whose exact
//! time would need more fails with [`TempoError::PrecisionExceeded`] rather
//! than being approximated.
//!
//! # Cost
//!
//! [`TempoMap::new`] computes the exact elapsed time at every change once. A
//! conversion then finds its segment by binary search and adds a single
//! segment to that time. When the duration of that segment, reduced, has a
//! denominator of one 64-bit word, as with integer and decimal tempi on
//! ordinary grids, the addition costs time linear in the bits of the elapsed
//! time. A longer denominator divides a bit at a time, and other exact
//! operations cost up to quadratic time: a map of 4,096 changes on a grid of
//! 40-bit steps with 31-bit tempi, whose times near the bound, builds in about
//! 0.4 s. All of them allocate, so these conversions belong to compiling a
//! performance, never to the device callback.
//!
//! # Example
//!
//! Eight bars of 4/4 start at 120 quarter notes per minute and slow to 96 at
//! bar 5, which starts after 16 quarter notes. At 48 kHz bar 5 starts at frame
//! 384,000, bar 6 at 504,000, and the eighth bar ends at 864,000.
//!
//! ```
//! use librecompose_project_core::{
//!     PerformancePosition, Rational, SampleRate, TempoChange, TempoMap, TempoMark,
//! };
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let quarters = |count| Rational::new(count, 1).map(PerformancePosition::new);
//! let map = TempoMap::new([
//!     TempoChange::new(PerformancePosition::ORIGIN, TempoMark::quarter(Rational::new(120, 1)?)?),
//!     TempoChange::new(quarters(16)?, TempoMark::quarter(Rational::new(96, 1)?)?),
//! ])?;
//! let rate = SampleRate::new(48_000)?;
//! assert_eq!(map.frame(quarters(16)?, rate)?.get(), 384_000);
//! assert_eq!(map.frame(quarters(20)?, rate)?.get(), 504_000);
//! assert_eq!(map.frame(quarters(32)?, rate)?.get(), 864_000);
//! // One bar of pre-roll at the first tempo.
//! assert_eq!(map.frame(quarters(-4)?, rate)?.get(), -96_000);
//! # Ok(())
//! # }
//! ```

mod projection;

pub use projection::{FrameProjection, FrameProjectionError, RecurringFrames, RecurringPoint};

use std::cmp::Ordering;
use std::fmt;
use std::num::{NonZeroU32, NonZeroU128};
use std::sync::Arc;

use crate::exact::{self, Fraction};
use crate::{NoteValue, Rational, WrittenValue};

/// Samples per second of an output or of a source. Never zero.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SampleRate(NonZeroU32);

impl SampleRate {
    /// Creates a rate, rejecting zero with [`TempoError::ZeroSampleRate`].
    pub const fn new(hertz: u32) -> Result<Self, TempoError> {
        match NonZeroU32::new(hertz) {
            Some(hertz) => Ok(Self(hertz)),
            None => Err(TempoError::ZeroSampleRate),
        }
    }

    /// Returns the samples per second.
    pub const fn hertz(self) -> u32 {
        self.0.get()
    }
}

/// A signed exact position in quarter notes on the linear performance axis.
///
/// The performance axis counts quarter notes as they are played, with repeats
/// expanded, so each pass through a repeated bar has its own position. The
/// [origin](Self::ORIGIN) is where the performance starts and where every
/// tempo map has its first change. Negative positions lie in pre-roll. Unlike
/// a [`LocalOffset`](crate::LocalOffset) a position is absolute, and unlike an
/// [`ElapsedTime`] it does not depend on the tempo. Positions order by value.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PerformancePosition(Rational);

impl PerformancePosition {
    /// The start of the performance.
    pub const ORIGIN: Self = Self(Rational::ZERO);

    /// Creates a position `quarters` quarter notes from the origin.
    pub const fn new(quarters: Rational) -> Self {
        Self(quarters)
    }

    /// Returns the quarter notes from the origin, negative in pre-roll.
    pub const fn quarters(self) -> Rational {
        self.0
    }

    /// Returns the position `quarters` quarter notes later, or earlier for
    /// negative `quarters`, or `None` when it cannot be represented.
    pub fn checked_add(self, quarters: Rational) -> Option<Self> {
        self.0.checked_add(quarters).map(Self)
    }
}

impl fmt::Display for PerformancePosition {
    /// Writes the quarter notes from the origin, such as `-7/2`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// Exact signed time in seconds since the performance origin.
///
/// Negative times lie in pre-roll. The value is an exact reduced fraction
/// whose numerator and denominator each have at most
/// [`MAX_BITS`](Self::MAX_BITS) bits. Equal times therefore compare and hash
/// equal whatever their source, and times order by value. An elapsed time
/// belongs to no sample rate. [`to_frame`](Self::to_frame) rounds it at one.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ElapsedTime(Fraction);

impl ElapsedTime {
    /// The most bits that the reduced numerator or the denominator of an
    /// elapsed time may have.
    ///
    /// Elapsed time sums segment durations exactly, so its denominator grows
    /// with every distinct tempo and position denominator of a map. Integer
    /// tempi stay small: a ritardando through every integer tempo from 240 to
    /// 30 quarter notes per minute needs 345 bits. Tempi with decimals grow
    /// faster: an accelerando from 60.0 to 180.0 in steps of 0.1, one per
    /// quarter, needs 2,585 bits. The bound covers such maps while keeping
    /// each exact operation short: adding two times of about 4,090 bits with
    /// unrelated denominators, the costliest, takes under 0.2 ms on the
    /// platform measured. A result that would need more fails with
    /// [`TempoError::PrecisionExceeded`], or with
    /// [`TempoError::ChangeBeyondPrecision`] while a map is built.
    pub const MAX_BITS: u32 = exact::MAX_BITS;

    /// The origin, zero seconds.
    pub fn zero() -> Self {
        Self(Fraction::zero())
    }

    /// Creates an exact time of `seconds`.
    pub fn from_seconds(seconds: Rational) -> Self {
        Self(Fraction::from_rational(seconds))
    }

    /// Exposes exact seconds when the value fits a [`Rational`].
    ///
    /// Wide arithmetic can exceed this range. A storage format using this
    /// accessor must refuse those values.
    pub fn exact_seconds(&self) -> Option<Rational> {
        self.0.to_rational()
    }

    /// Returns the exact time of output frame `frame` at `rate`, `frame /
    /// rate` seconds.
    ///
    /// [`to_frame`](Self::to_frame) at the same rate returns `frame`
    /// unchanged. A source counts its own frames: convert those with
    /// [`Source::offset`](crate::Source::offset), which knows the source's
    /// rate.
    pub fn from_frame(frame: OutputFrame, rate: SampleRate) -> Self {
        Self::of_frames(frame.0.into(), rate)
    }

    /// Returns the exact time that `frames` frames last at `rate`, negative
    /// for negative `frames`.
    pub(crate) fn of_frames(frames: i128, rate: SampleRate) -> Self {
        Self(Fraction::from_ratio(frames, NonZeroU128::from(rate.0)))
    }

    /// Adds two times exactly.
    ///
    /// Returns [`TempoError::PrecisionExceeded`] when the reduced sum needs
    /// more than [`MAX_BITS`](Self::MAX_BITS) bits.
    pub fn checked_add(&self, other: &Self) -> Result<Self, TempoError> {
        self.0
            .checked_add(&other.0)
            .map(Self)
            .ok_or(TempoError::PrecisionExceeded)
    }

    /// Rounds the time to the nearest frame at `rate`, an exact half frame
    /// rounded up, also before the origin: floor(seconds · rate + 1/2).
    ///
    /// The exact time is rounded once, so the frame of an event never
    /// depends on how its time was reached. Returns
    /// [`TempoError::FrameOutOfRange`] when the frame lies outside `i64`.
    pub fn to_frame(&self, rate: SampleRate) -> Result<OutputFrame, TempoError> {
        self.0
            .round_half_up_scaled(rate.hertz().into())
            .map(OutputFrame)
            .ok_or(TempoError::FrameOutOfRange)
    }
}

impl fmt::Display for ElapsedTime {
    /// Writes the exact seconds as `n` or `n/d`, such as `-15/8`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// A signed frame at one output rate.
///
/// Frame zero is the performance origin, and negative frames lie in pre-roll.
/// A frame is rounded once from an [`ElapsedTime`], so an event keeps its
/// frame whatever the block size of the device. A frame does not carry its
/// rate: a performance is rendered at one output rate, and frames rendered at
/// different rates must not be compared.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct OutputFrame(i64);

impl OutputFrame {
    /// Creates a frame from its index.
    pub const fn new(frame: i64) -> Self {
        Self(frame)
    }

    /// Returns the frame index.
    pub const fn get(self) -> i64 {
        self.0
    }

    /// Returns the offset of this frame inside the half-open block that
    /// starts at `block_start` and holds `block_frames` frames.
    ///
    /// The first frame of a block has offset `Some(0)`. A frame before the
    /// start or at the exclusive end of the block returns `None`, and an empty
    /// block contains no frame. Like [`block_offset`](crate::block_offset)
    /// for unsigned frames, this compares a checked difference and never
    /// computes the end of the block, which could overflow near the limits of
    /// `i64`.
    pub fn offset_in(self, block_start: OutputFrame, block_frames: u32) -> Option<u32> {
        // An overflowing difference lies beyond i64 and so outside any block.
        let offset = u32::try_from(self.0.checked_sub(block_start.0)?).ok()?;
        (offset < block_frames).then_some(offset)
    }
}

/// A tempo as written: a beat unit with its dots, and a number per minute.
///
/// The marking stays as written for display, while
/// [`quarters_per_minute`](Self::quarters_per_minute) gives the speed that
/// time is computed from. A dotted quarter at 60 and a quarter at 90 have the
/// same speed but are different markings, so they compare unequal.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TempoMark {
    beat: WrittenValue,
    per_minute: Rational,
    quarters_per_minute: Rational,
}

impl TempoMark {
    /// A quarter note at 120 per minute, the tempo that MIDI assumes when a
    /// file names none. A timeline plays at it until given a tempo map.
    pub const DEFAULT: Self = Self {
        beat: WrittenValue::QUARTER,
        per_minute: Rational::integer(120),
        quarters_per_minute: Rational::integer(120),
    };

    /// Creates a marking of `per_minute` beats of `beat` per minute.
    ///
    /// Returns [`TempoError::NonPositiveTempo`] for a number that is not
    /// positive and [`TempoError::ArithmeticOverflow`] when the speed in
    /// quarter notes per minute does not fit a [`Rational`].
    pub fn new(beat: WrittenValue, per_minute: Rational) -> Result<Self, TempoError> {
        if per_minute.numerator() <= 0 {
            return Err(TempoError::NonPositiveTempo(per_minute));
        }
        let quarters_per_minute = per_minute
            .checked_mul(beat.length().value())
            .ok_or(TempoError::ArithmeticOverflow)?;
        Ok(Self {
            beat,
            per_minute,
            quarters_per_minute,
        })
    }

    /// Creates a marking with an undotted quarter-note beat, whose number
    /// per minute is the speed in quarter notes per minute.
    ///
    /// Returns [`TempoError::NonPositiveTempo`] for a number that is not
    /// positive.
    pub fn quarter(per_minute: Rational) -> Result<Self, TempoError> {
        // An undotted quarter is always a valid written value, so this error
        // is unreachable. It keeps the constructor free of panics.
        let quarter =
            WrittenValue::new(NoteValue::Quarter, 0).map_err(|_| TempoError::ArithmeticOverflow)?;
        Self::new(quarter, per_minute)
    }

    /// Returns the beat unit as written, with its dots.
    pub fn beat(self) -> WrittenValue {
        self.beat
    }

    /// Returns the number of beats per minute as written.
    pub fn per_minute(self) -> Rational {
        self.per_minute
    }

    /// Returns the speed in quarter notes per minute: the number per minute
    /// times the length of the beat in quarter notes.
    pub fn quarters_per_minute(self) -> Rational {
        self.quarters_per_minute
    }
}

/// One change of a tempo map: from `at` on, `mark` applies, up to the next
/// change. A position exactly on the change belongs to it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TempoChange {
    at: PerformancePosition,
    mark: TempoMark,
}

impl TempoChange {
    /// Creates a change to `mark` at `at`.
    pub fn new(at: PerformancePosition, mark: TempoMark) -> Self {
        Self { at, mark }
    }

    /// Returns the position where the change applies.
    pub fn at(self) -> PerformancePosition {
        self.at
    }

    /// Returns the marking that applies from the change on.
    pub fn mark(self) -> TempoMark {
        self.mark
    }
}

/// An immutable step-tempo map, ordered by position.
///
/// The first change lies at the [origin](PerformancePosition::ORIGIN) and
/// positions strictly increase. Each change holds from its own position up
/// to the next change, and the first one also before the origin, in pre-roll.
/// The map computes the exact elapsed time at each change when it is built.
/// Cloning shares the changes and those times through an [`Arc`] instead of
/// copying them. Two maps are equal when their changes are, and their debug
/// form shows the changes only.
#[derive(Clone)]
pub struct TempoMap {
    /// The changes in increasing order of position, the first at the origin.
    changes: Arc<[TempoChange]>,
    /// The exact elapsed time at each change, in the same order.
    starts: Arc<[Fraction]>,
}

impl TempoMap {
    /// The most changes a map may hold.
    ///
    /// This bounds the memory and the time of building a map, as
    /// [`ElapsedTime::MAX_BITS`] bounds each exact time. 4,096 changes allow
    /// a change on every beat of over half an hour of music at 120 quarter
    /// notes per minute, or a dense imported tempo track.
    pub const MAX_CHANGES: usize = 4_096;

    /// Builds a map from changes in increasing order of position.
    ///
    /// The checks run in this order, and the first failure is returned:
    ///
    /// - [`TempoError::TooManyChanges`] for more than
    ///   [`MAX_CHANGES`](Self::MAX_CHANGES) changes. Input whose size hint
    ///   already promises too many is rejected unread, and other input is
    ///   read up to the first change past the limit and no further.
    /// - [`TempoError::MissingOrigin`] when the first change does not lie
    ///   exactly at the origin, including for no changes at all.
    /// - [`TempoError::DuplicateChange`] or [`TempoError::OutOfOrder`] for the
    ///   first change whose position equals or precedes that of the change
    ///   before it.
    /// - [`TempoError::ChangeBeyondPrecision`] for the first change whose
    ///   exact elapsed time needs more than [`ElapsedTime::MAX_BITS`] bits.
    pub fn new(changes: impl IntoIterator<Item = TempoChange>) -> Result<Self, TempoError> {
        let mut changes = changes.into_iter();
        if changes.size_hint().0 > Self::MAX_CHANGES {
            return Err(TempoError::TooManyChanges);
        }
        let changes: Vec<TempoChange> = changes.by_ref().take(Self::MAX_CHANGES + 1).collect();
        if changes.len() > Self::MAX_CHANGES {
            return Err(TempoError::TooManyChanges);
        }
        if changes.first().map(|first| first.at) != Some(PerformancePosition::ORIGIN) {
            return Err(TempoError::MissingOrigin);
        }
        let pairs = || changes.iter().zip(changes.iter().skip(1));
        for (previous, next) in pairs() {
            match next.at.cmp(&previous.at) {
                Ordering::Greater => {}
                Ordering::Equal => return Err(TempoError::DuplicateChange(next.at)),
                Ordering::Less => return Err(TempoError::OutOfOrder(next.at)),
            }
        }
        let mut start = Fraction::zero();
        let mut starts = Vec::with_capacity(changes.len());
        starts.push(start.clone());
        for (previous, next) in pairs() {
            start = seconds_between(previous.at, next.at, previous.mark)
                .and_then(|duration| start.checked_add(&duration))
                .ok_or(TempoError::ChangeBeyondPrecision(next.at))?;
            starts.push(start.clone());
        }
        Ok(Self {
            changes: changes.into(),
            starts: starts.into(),
        })
    }

    /// Creates a map with one tempo throughout, including pre-roll.
    pub fn constant(mark: TempoMark) -> Self {
        Self {
            changes: Arc::from([TempoChange::new(PerformancePosition::ORIGIN, mark)]),
            starts: Arc::from([Fraction::zero()]),
        }
    }

    /// Returns the changes in order, the first at the origin.
    pub fn changes(&self) -> &[TempoChange] {
        &self.changes
    }

    /// Returns the marking in force at `at`: that of the last change at or
    /// before it, so a position on a change gets the new marking. Before the
    /// origin the first marking holds.
    pub fn mark_at(&self, at: PerformancePosition) -> TempoMark {
        self.in_force(at).0.mark
    }

    /// Returns the exact elapsed time at `at`, integrating every segment
    /// from the origin.
    ///
    /// Before the origin the time is negative, at the first tempo. Returns
    /// [`TempoError::PrecisionExceeded`] when the exact time needs more than
    /// [`ElapsedTime::MAX_BITS`] bits.
    pub fn elapsed(&self, at: PerformancePosition) -> Result<ElapsedTime, TempoError> {
        let (change, start) = self.in_force(at);
        seconds_between(change.at, at, change.mark)
            .and_then(|since_change| start.checked_add(&since_change))
            .map(ElapsedTime)
            .ok_or(TempoError::PrecisionExceeded)
    }

    /// Returns the frame of `at` at `rate`, rounding the exact elapsed time
    /// once. This equals `self.elapsed(at)?.to_frame(rate)`.
    ///
    /// Returns [`TempoError::PrecisionExceeded`] or
    /// [`TempoError::FrameOutOfRange`] as those two steps do.
    pub fn frame(
        &self,
        at: PerformancePosition,
        rate: SampleRate,
    ) -> Result<OutputFrame, TempoError> {
        self.elapsed(at)?.to_frame(rate)
    }

    /// Returns the last change at or before `at` with the exact elapsed time
    /// at its position. Before the origin that is the first change, whose
    /// tempo runs backwards from the origin, at time zero, into pre-roll.
    fn in_force(&self, at: PerformancePosition) -> (&TempoChange, &Fraction) {
        let started = self.changes.partition_point(|change| change.at <= at);
        // Every map has a change at the origin, so the index is in range.
        let index = started.saturating_sub(1);
        (&self.changes[index], &self.starts[index])
    }
}

impl Default for TempoMap {
    /// Returns a map with [`TempoMark::DEFAULT`] throughout.
    fn default() -> Self {
        Self::constant(TempoMark::DEFAULT)
    }
}

impl fmt::Debug for TempoMap {
    /// Writes the changes, as equality compares them. The exact times at the
    /// changes derive from them and can run to thousands of digits each.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TempoMap")
            .field("changes", &self.changes)
            .finish_non_exhaustive()
    }
}

impl PartialEq for TempoMap {
    /// Compares the changes. The other fields derive from them.
    fn eq(&self, other: &Self) -> bool {
        self.changes == other.changes
    }
}

impl Eq for TempoMap {}

/// Returns the exact seconds from `from` to `to` at the constant speed of
/// `mark`, negative when `to` lies before `from`, or `None` beyond the
/// precision bound.
fn seconds_between(
    from: PerformancePosition,
    to: PerformancePosition,
    mark: TempoMark,
) -> Option<Fraction> {
    let quarters = Fraction::from_rational(to.0).checked_sub(&Fraction::from_rational(from.0))?;
    let seconds_per_minute = Fraction::from_ratio(60, NonZeroU128::MIN);
    quarters
        .checked_mul(&seconds_per_minute)?
        .checked_div(&Fraction::from_rational(mark.quarters_per_minute))
}

/// Invalid time input, or a result outside the supported range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TempoError {
    /// A sample rate was zero.
    ZeroSampleRate,
    /// A tempo marking had zero or fewer beats per minute.
    NonPositiveTempo(Rational),
    /// The first change of a tempo map does not lie at the origin, or the map
    /// has no change.
    MissingOrigin,
    /// Two changes of a tempo map lie at the same position, the one given.
    DuplicateChange(PerformancePosition),
    /// A change of a tempo map, at the position given, precedes the change
    /// listed before it.
    OutOfOrder(PerformancePosition),
    /// A tempo map would hold more than
    /// [`TempoMap::MAX_CHANGES`] changes.
    TooManyChanges,
    /// A speed in quarter notes per minute, or a performance position, does
    /// not fit the `i64 / u64` representation of a [`Rational`].
    ArithmeticOverflow,
    /// An exact elapsed time would need more than
    /// [`ElapsedTime::MAX_BITS`] bits in its numerator or denominator.
    PrecisionExceeded,
    /// The exact elapsed time at the change of a tempo map at the position
    /// given would need more than [`ElapsedTime::MAX_BITS`] bits.
    ChangeBeyondPrecision(PerformancePosition),
    /// A frame lies outside the range of `i64`.
    FrameOutOfRange,
}

impl fmt::Display for TempoError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroSampleRate => formatter.write_str("sample rate must be nonzero"),
            Self::NonPositiveTempo(per_minute) => write!(
                formatter,
                "a tempo needs a positive number of beats per minute, got {per_minute}"
            ),
            Self::MissingOrigin => {
                formatter.write_str("the first tempo change must lie at the performance origin")
            }
            Self::DuplicateChange(at) => {
                write!(formatter, "two tempo changes lie at quarter note {at}")
            }
            Self::OutOfOrder(at) => write!(
                formatter,
                "the tempo change at quarter note {at} precedes the change before it"
            ),
            Self::TooManyChanges => write!(
                formatter,
                "a tempo map holds at most {} changes",
                TempoMap::MAX_CHANGES
            ),
            Self::ArithmeticOverflow => formatter.write_str(
                "a speed in quarter notes per minute or a position exceeds the representable range",
            ),
            Self::PrecisionExceeded => write!(
                formatter,
                "an exact elapsed time needs more than {} bits",
                ElapsedTime::MAX_BITS
            ),
            Self::ChangeBeyondPrecision(at) => write!(
                formatter,
                "the exact time of the tempo change at quarter note {at} needs more than {} bits",
                ElapsedTime::MAX_BITS
            ),
            Self::FrameOutOfRange => formatter.write_str("a frame lies outside the range of i64"),
        }
    }
}

impl std::error::Error for TempoError {}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{ElapsedTime, PerformancePosition, TempoChange, TempoMap, TempoMark};
    use crate::Rational;

    fn at(quarters: i64) -> PerformancePosition {
        PerformancePosition::new(Rational::new(quarters, 1).unwrap())
    }

    fn quarter(per_minute: i64) -> TempoMark {
        TempoMark::quarter(Rational::new(per_minute, 1).unwrap()).unwrap()
    }

    fn ritardando() -> TempoMap {
        TempoMap::new((0..=60).map(|step| TempoChange::new(at(step), quarter(120 - step)))).unwrap()
    }

    #[test]
    fn the_61_step_ritardando_keeps_its_169_bit_numerator() {
        let elapsed = ritardando().elapsed(at(61)).unwrap();
        // The reduced value from Python fractions. No i128 fraction holds it.
        assert_eq!(elapsed.0.numerator_bits(), 169);
        assert_eq!(elapsed.0.denominator_bits(), 164);
        assert_eq!(
            elapsed.to_string(),
            "674536303757481856216261951491460083313628777612449/15931467538770474325225183970938005896610442242960"
        );
    }

    #[test]
    fn a_map_stores_the_exact_time_at_each_change() {
        let map = TempoMap::new([
            TempoChange::new(at(0), quarter(120)),
            TempoChange::new(at(16), quarter(96)),
            TempoChange::new(at(20), quarter(60)),
        ])
        .unwrap();
        let seconds = |numerator, denominator| {
            ElapsedTime::from_seconds(Rational::new(numerator, denominator).unwrap()).0
        };
        // 16 quarters at 120 last 8 seconds, then 4 quarters at 96 last 5/2.
        assert_eq!(
            &*map.starts,
            &[seconds(0, 1), seconds(8, 1), seconds(21, 2)]
        );
        assert_eq!(ritardando().starts.len(), 61);
    }

    #[test]
    fn clones_share_the_changes_and_their_times() {
        let map = ritardando();
        let copy = map.clone();
        assert!(Arc::ptr_eq(&map.changes, &copy.changes));
        assert!(Arc::ptr_eq(&map.starts, &copy.starts));
    }
}
