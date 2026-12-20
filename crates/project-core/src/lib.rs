//! Common project primitives independent of the UI, renderer and audio engine.
//!
//! The initial timing primitive describes non-negative absolute positions from
//! the musical origin at one constant tempo. Tempo changes, negative pre-roll,
//! clip anchors and time stretching require separate contracts.

mod error;
mod identity;
mod instrument;
mod musical_time;
mod pitch;
mod project;
mod rational;
mod score;
mod timeline;
mod validation;

pub use error::{StructureError, ValueError};
pub use identity::{EventId, MeasureId, NoteId, PartId, ProjectId, StaffId};
pub use instrument::{Capo, Fingering, Fret, InstrumentAssignment, StringNumber, Tuning};
pub use musical_time::{LocalOffset, MeasurePosition, NoteValue, OrdinaryLength, WrittenValue};
pub use pitch::{Alteration, SpelledPitch, Step};
pub use project::{Diagnostic, NoteDescription, Project};
pub use rational::Rational;
pub use score::{Event, Note, Part, Score, Staff, Voice, VoiceNumber, VoiceSlot};
pub use timeline::{Measure, Timeline};

use std::fmt;
use std::num::NonZeroU32;

/// A non-negative exact position in quarter-note units.
///
/// Fractions are reduced so equivalent positions have the same identity. This
/// initial representation limits the reduced numerator and denominator to u32.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BeatPosition {
    numerator: u32,
    denominator: NonZeroU32,
}

impl BeatPosition {
    /// Constructs a position, rejecting a zero denominator.
    pub fn new(numerator: u32, denominator: u32) -> Result<Self, TimeError> {
        let denominator = NonZeroU32::new(denominator).ok_or(TimeError::ZeroDenominator)?;
        let divisor = gcd(numerator, denominator.get());
        Ok(Self {
            numerator: numerator / divisor,
            // Both the original denominator and its divisor are positive.
            denominator: NonZeroU32::new(denominator.get() / divisor)
                .ok_or(TimeError::ZeroDenominator)?,
        })
    }

    /// Returns the reduced numerator in quarter-note units.
    pub fn numerator(self) -> u32 {
        self.numerator
    }

    /// Returns the reduced, nonzero denominator in quarter-note units.
    pub fn denominator(self) -> u32 {
        self.denominator.get()
    }

    /// Converts this absolute position to a frame at one constant tempo.
    ///
    /// `quarter_notes_per_minute` and `sample_rate` must both be nonzero. The
    /// calculation uses exact u128 intermediates and rounds once to the nearest
    /// frame, with an exact half rounded upward. Every product and rounding
    /// addition fits u128 for the u32 inputs. A result beyond u64 is rejected.
    ///
    /// Convert each event's absolute position independently. Adding repeatedly
    /// rounded durations can shift later events away from their intended frame.
    /// This method does not integrate a tempo map.
    pub fn to_frame(
        self,
        quarter_notes_per_minute: u32,
        sample_rate: u32,
    ) -> Result<u64, TimeError> {
        if quarter_notes_per_minute == 0 {
            return Err(TimeError::ZeroTempo);
        }
        if sample_rate == 0 {
            return Err(TimeError::ZeroSampleRate);
        }

        let numerator = u128::from(self.numerator) * u128::from(sample_rate) * 60;
        let denominator = u128::from(self.denominator.get()) * u128::from(quarter_notes_per_minute);
        let rounded = (numerator + denominator / 2) / denominator;
        u64::try_from(rounded).map_err(|_| TimeError::FrameOutOfRange)
    }
}

/// Returns an event's offset inside the half-open block starting at `block_start`.
///
/// A zero-length block contains no events. An event at the exclusive end belongs
/// to the next block. Comparing a checked difference avoids calculating an end
/// frame that could overflow near u64::MAX. If a conceptual block extends beyond
/// that limit, representable event frames still have their ordinary offsets.
pub fn block_offset(frame: u64, block_start: u64, block_frames: u32) -> Option<u32> {
    let offset = frame.checked_sub(block_start)?;
    if offset < u64::from(block_frames) {
        u32::try_from(offset).ok()
    } else {
        None
    }
}

/// Invalid timing input or a frame outside the representable range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeError {
    ZeroDenominator,
    ZeroTempo,
    ZeroSampleRate,
    FrameOutOfRange,
}

impl fmt::Display for TimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::ZeroDenominator => "beat position denominator must be nonzero",
            Self::ZeroTempo => "quarter notes per minute must be nonzero",
            Self::ZeroSampleRate => "sample rate must be nonzero",
            Self::FrameOutOfRange => "absolute frame exceeds u64 range",
        })
    }
}

impl std::error::Error for TimeError {}

fn gcd(mut left: u32, mut right: u32) -> u32 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

#[cfg(test)]
mod tests {
    use super::{BeatPosition, TimeError, block_offset};

    fn beat(numerator: u32, denominator: u32) -> BeatPosition {
        BeatPosition::new(numerator, denominator).expect("valid test position")
    }

    #[test]
    fn equivalent_positions_and_zero_have_canonical_fractions() {
        assert_eq!(beat(2, 6), beat(1, 3));
        assert_eq!(beat(0, u32::MAX), beat(0, 1));
        assert_eq!(beat(2, 6).numerator(), 1);
        assert_eq!(beat(2, 6).denominator(), 3);
        assert_eq!(beat(0, 1).to_frame(120, 48_000), Ok(0));
    }

    #[test]
    fn invalid_inputs_fail_explicitly() {
        assert_eq!(BeatPosition::new(1, 0), Err(TimeError::ZeroDenominator));
        assert_eq!(beat(1, 1).to_frame(0, 48_000), Err(TimeError::ZeroTempo));
        assert_eq!(beat(1, 1).to_frame(120, 0), Err(TimeError::ZeroSampleRate));
        assert_eq!(beat(0, 1).to_frame(0, 0), Err(TimeError::ZeroTempo));
    }

    #[test]
    fn quarter_note_lands_inside_256_frame_block_at_offset_192() {
        let frame = beat(1, 1).to_frame(120, 48_000).unwrap();
        assert_eq!(frame, 24_000);
        assert_eq!(block_offset(frame, 23_808, 256), Some(192));
    }

    #[test]
    fn event_frames_do_not_depend_on_block_size() {
        let event_frames = [0, 1, 63, 64, 65, 24_000, 32_000];
        for block_frames in [1, 64, 127, 256, 1_024] {
            for frame in event_frames {
                let start = frame / u64::from(block_frames) * u64::from(block_frames);
                let offset = block_offset(frame, start, block_frames).unwrap();
                assert_eq!(start + u64::from(offset), frame);
            }
        }
    }

    #[test]
    fn absolute_triplet_positions_avoid_accumulated_rounding() {
        // At 44.1 kHz and 120 QPM, each triplet eighth is exactly 7,350 frames.
        let frames: Vec<_> = (0..=3)
            .map(|index| beat(index, 3).to_frame(120, 44_100).unwrap())
            .collect();
        assert_eq!(frames, [0, 7_350, 14_700, 22_050]);

        // At 1 Hz and 60 QPM a third rounds to zero. Independent absolute
        // conversion still places the third event at frame one.
        let frames: Vec<_> = (0..=3)
            .map(|index| beat(index, 3).to_frame(60, 1).unwrap())
            .collect();
        assert_eq!(frames, [0, 0, 1, 1]);

        // A practical nonintegral triplet duration must return to the exact
        // whole-beat boundary even after 1,000 triplet groups.
        let rounded_third = beat(1, 3).to_frame(137, 44_100).unwrap();
        let absolute = beat(3_000, 3).to_frame(137, 44_100).unwrap();
        assert_eq!(absolute, 19_313_869);
        assert_ne!(absolute, rounded_third * 3_000);
    }

    #[test]
    fn rounding_is_nearest_with_half_up() {
        // At 1 Hz and 60 QPM, quarter-note units are seconds.
        assert_eq!(beat(49, 100).to_frame(60, 1), Ok(0));
        assert_eq!(beat(1, 2).to_frame(60, 1), Ok(1));
        assert_eq!(beat(3, 2).to_frame(60, 1), Ok(2));
        assert_eq!(beat(1, 3).to_frame(60, 1), Ok(0));
        assert_eq!(beat(2, 3).to_frame(60, 1), Ok(1));
        assert_eq!(beat(1, 1).to_frame(120, 44_100), Ok(22_050));
    }

    #[test]
    fn bar_five_absolute_frame_changes_with_constant_tempo() {
        // Four complete 4/4 bars precede bar 5.
        let bar_five = beat(16, 1);
        assert_eq!(bar_five.to_frame(120, 48_000), Ok(384_000));
        assert_eq!(bar_five.to_frame(96, 48_000), Ok(480_000));
    }

    #[test]
    fn extreme_inputs_use_wide_intermediates_and_reject_large_results() {
        assert_eq!(
            beat(u32::MAX, 1).to_frame(u32::MAX, u32::MAX),
            Ok(u64::from(u32::MAX) * 60)
        );
        assert_eq!(
            beat(u32::MAX, 1).to_frame(1, u32::MAX),
            Err(TimeError::FrameOutOfRange)
        );
        assert_eq!(beat(1, u32::MAX).to_frame(u32::MAX, 1), Ok(0));
        assert_eq!(beat(u32::MAX, u32::MAX).to_frame(1, 1), Ok(60));
    }

    #[test]
    fn blocks_are_half_open_including_at_maximum_frame() {
        assert_eq!(block_offset(999, 1_000, 256), None);
        assert_eq!(block_offset(1_000, 1_000, 0), None);
        assert_eq!(block_offset(1_000, 1_000, 256), Some(0));
        assert_eq!(block_offset(1_255, 1_000, 256), Some(255));
        assert_eq!(block_offset(1_256, 1_000, 256), None);
        assert_eq!(block_offset(u64::MAX, u64::MAX, 1), Some(0));
        assert_eq!(block_offset(u64::MAX, u64::MAX - 10, 16), Some(10));
        assert_eq!(block_offset(u64::MAX, 0, u32::MAX), None);
        assert_eq!(block_offset(0, u64::MAX, u32::MAX), None);
    }
}
