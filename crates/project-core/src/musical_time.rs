//! Measure-relative musical time.
//!
//! These values count quarter notes inside a measure. They deliberately have no
//! conversion to frames or to absolute positions: a local offset only gains an
//! absolute meaning through the timeline, and later through the tempo map and
//! repeat expansion. The constant-tempo frame conversion in the crate root
//! applies to absolute positions only.

use crate::{Rational, ValueError};

/// A positive exact length in quarter notes.
///
/// This is the effective length of an ordinary (non-grace) event, and the
/// actual length of a measure, including a shortened pickup measure. Zero and
/// negative lengths are rejected. Grace events, which take no metrical time,
/// will need their own representation.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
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
