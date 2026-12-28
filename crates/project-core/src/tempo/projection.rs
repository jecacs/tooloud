//! Score-origin frame projection with a positive duration multiplier.

use std::{cmp::Ordering, fmt, ptr};

use crate::Rational;
use crate::exact::{FramePeriod, FrameResidue, FrameScale, FrameTick};

use super::{ElapsedTime, OutputFrame, SampleRate};

/// A checked conversion from nonnegative elapsed seconds to output frames.
///
/// The positive duration multiplier is exact. A multiplier of two takes twice
/// as long, at the same sample rate. All frames round half-up from the score
/// origin, even when playback starts elsewhere.
#[derive(Clone, Debug)]
pub struct FrameProjection(FrameScale);

impl FrameProjection {
    /// Constructs a projection at `rate` using a positive duration multiplier.
    /// Returns [`FrameProjectionError::NonPositiveScale`] for zero or less.
    pub fn new(rate: SampleRate, duration_scale: Rational) -> Result<Self, FrameProjectionError> {
        let numerator = u64::try_from(duration_scale.numerator())
            .ok()
            .filter(|&numerator| numerator != 0)
            .ok_or(FrameProjectionError::NonPositiveScale)?;
        Ok(Self(FrameScale::new(
            rate.hertz(),
            numerator,
            duration_scale.denominator(),
        )))
    }

    /// Returns `floor(elapsed · rate · scale + 1/2)` as a signed output frame.
    /// Rejects negative elapsed time and results above `i64::MAX`.
    pub fn frame(&self, elapsed: &ElapsedTime) -> Result<OutputFrame, FrameProjectionError> {
        let (frame, _) = self.split(elapsed)?;
        Ok(frame)
    }

    /// Creates a projection for one recurring interval `[start, end)`.
    ///
    /// Both boundaries must be nonnegative and project to representable
    /// output frames. The end must follow the start, and the scaled period
    /// must last at least one frame on every pass.
    pub fn recurring(
        &self,
        start: &ElapsedTime,
        end: &ElapsedTime,
    ) -> Result<RecurringFrames, FrameProjectionError> {
        use FrameProjectionError::ArithmeticOverflow;

        let (first, start_residue) = self.split(start)?;
        let (last, end_residue) = self.split(end)?;
        if start >= end {
            return Err(FrameProjectionError::EmptyPeriod);
        }
        let period = self.0.period(&start.0, &end.0).ok_or(ArithmeticOverflow)?;
        let (whole, increment, denominator) = period.components();
        if whole == 0 {
            return Err(FrameProjectionError::CollapsedPeriod);
        }
        let (start_tick, start_offset) = period.phase(&start_residue).ok_or(ArithmeticOverflow)?;
        let (end_tick, _) = period.phase(&end_residue).ok_or(ArithmeticOverflow)?;
        // A loop's end and its next start name the same frame and compact
        // phase. The raw end and this equivalent token can be different.
        let wrap = start_offset + increment;
        let end_offset = wrap % denominator;
        if u64::try_from(last.get() - first.get()) != Ok(whole + wrap / denominator)
            || clamp_offset(&start_tick, start_offset, &end_tick, end_offset) != start_offset
        {
            return Err(ArithmeticOverflow);
        }
        Ok(RecurringFrames {
            scale: self.clone(),
            period,
            end_tick,
            end_offset,
        })
    }

    fn split(
        &self,
        elapsed: &ElapsedTime,
    ) -> Result<(OutputFrame, FrameResidue), FrameProjectionError> {
        if elapsed.0.is_negative() {
            return Err(FrameProjectionError::NegativeElapsed);
        }
        let (frame, residue) = self
            .0
            .split(&elapsed.0)
            .ok_or(FrameProjectionError::FrameOutOfRange)?;
        Ok((OutputFrame::new(frame), residue))
    }
}

/// A checked loop period and the shared phase of its projected edges.
#[derive(Debug)]
pub struct RecurringFrames {
    scale: FrameProjection,
    period: FramePeriod,
    end_tick: FrameTick,
    end_offset: u64,
}

impl RecurringFrames {
    /// Returns `(whole frames, fractional increment, fractional denominator)`.
    ///
    /// For an edge `(frame, offset)` the frame on pass `k` is
    /// `frame + k * whole + floor((k * increment + offset) / denominator)`.
    /// This agrees with exact score-origin rounding for passes below
    /// `2^52 - 1`. A clock bounded to `2^53 - 1` frames, with at least two
    /// lead frames and two frames per pass, stays below that pass index.
    /// An integral period returns an increment of zero and denominator one.
    /// The caller checks the range of its final absolute frame sums.
    pub fn period(&self) -> (u64, u64, u64) {
        self.period.components()
    }

    /// Projects any nonnegative elapsed time, including outside this interval.
    /// Rejects negative elapsed time and results above `i64::MAX`.
    pub fn point(&self, elapsed: &ElapsedTime) -> Result<RecurringPoint<'_>, FrameProjectionError> {
        let (frame, residue) = self.scale.split(elapsed)?;
        let (tick, offset) = self
            .period
            .phase(&residue)
            .ok_or(FrameProjectionError::ArithmeticOverflow)?;
        let offset = clamp_offset(&tick, offset, &self.end_tick, self.end_offset);
        Ok(RecurringPoint {
            owner: self,
            frame,
            tick,
            offset,
        })
    }
}

fn clamp_offset(tick: &FrameTick, offset: u64, end_tick: &FrameTick, end_offset: u64) -> u64 {
    // The raw and seam-corrected end agree on all reachable crossings. A
    // monotone clamp moves any affected token only between those two values.
    match tick.cmp(end_tick) {
        Ordering::Less => offset.min(end_offset),
        Ordering::Equal => end_offset,
        Ordering::Greater => offset.max(end_offset),
    }
}

/// One score-origin frame with its exact loop tick and compact recurring offset.
///
/// For a reduced period denominator `q`, the phase is the integer tick
/// `floor(q × frac(frame_position + 1/2))`. Distinct positions within one
/// tick compare equal in phase. An integral period has a single tick.
#[derive(Clone, Debug)]
pub struct RecurringPoint<'a> {
    owner: &'a RecurringFrames,
    frame: OutputFrame,
    tick: FrameTick,
    offset: u64,
}

impl RecurringPoint<'_> {
    /// Returns the score-origin output frame on the first pass.
    pub fn frame(&self) -> OutputFrame {
        self.frame
    }

    /// Returns the compact offset in `[0, denominator)` for recurring frames.
    /// Compare exact phases with [`Self::compare_phase`]. Distinct phases can
    /// share a compact offset when their crossings agree on the finite clock.
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// Orders by frame and then exact loop tick, or returns `None` for points
    /// created by different projections.
    pub fn compare(&self, other: &Self) -> Option<Ordering> {
        ptr::eq(self.owner, other.owner).then(|| {
            self.frame
                .cmp(&other.frame)
                .then_with(|| self.tick.cmp(&other.tick))
        })
    }

    /// Orders exact loop ticks within the same period, independently of the
    /// integer frames. Returns `None` for separately created projections.
    pub fn compare_phase(&self, other: &Self) -> Option<Ordering> {
        ptr::eq(self.owner, other.owner).then(|| self.tick.cmp(&other.tick))
    }

    /// Shifts by signed whole frames while retaining both phase and offset.
    /// Returns [`FrameProjectionError::FrameOutOfRange`] on signed overflow.
    pub fn checked_shift(mut self, frames: i64) -> Result<Self, FrameProjectionError> {
        self.frame = self
            .frame
            .get()
            .checked_add(frames)
            .map(OutputFrame::new)
            .ok_or(FrameProjectionError::FrameOutOfRange)?;
        Ok(self)
    }
}

/// Invalid input or an unrepresentable result for a scaled frame projection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameProjectionError {
    /// The duration scale was zero or negative.
    NonPositiveScale,
    /// The elapsed time precedes the score origin.
    NegativeElapsed,
    /// The end of the recurring interval does not follow its start.
    EmptyPeriod,
    /// The recurring interval would have a zero-frame pass.
    CollapsedPeriod,
    /// The output frame is outside the signed frame range.
    FrameOutOfRange,
    /// An intermediate value could not be represented within the projection.
    ArithmeticOverflow,
}

impl fmt::Display for FrameProjectionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::NonPositiveScale => "a frame projection needs a positive duration scale",
            Self::NegativeElapsed => "elapsed time precedes the score origin",
            Self::EmptyPeriod => "the recurring interval must have a positive duration",
            Self::CollapsedPeriod => "the recurring interval has a zero-frame pass",
            Self::FrameOutOfRange => "a frame lies outside the range of i64",
            Self::ArithmeticOverflow => {
                "the recurring frame projection exceeds its arithmetic bounds"
            }
        })
    }
}

impl std::error::Error for FrameProjectionError {}
