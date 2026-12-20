//! Exact signed rational numbers for musical values.

use std::fmt;
use std::num::NonZeroU64;

use crate::ValueError;

/// An exact signed fraction in lowest terms with a positive denominator.
///
/// Musical durations and positions use this type so that equivalent fractions
/// such as 2/4 and 1/2 are the same value and arithmetic never rounds. The
/// numerator is an `i64` and the denominator a nonzero `u64`. Construction
/// reduces the fraction, so the derived equality and hash compare values.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Rational {
    numerator: i64,
    denominator: NonZeroU64,
}

impl Rational {
    /// Zero, stored as 0/1.
    pub const ZERO: Self = Self {
        numerator: 0,
        denominator: NonZeroU64::MIN,
    };

    /// Creates the reduced fraction `numerator / denominator`.
    ///
    /// Returns [`ValueError::ZeroDenominator`] for a zero denominator. Every
    /// other input is representable, including an `i64::MIN` numerator,
    /// because reducing a fraction never enlarges its numerator or denominator.
    pub fn new(numerator: i64, denominator: u64) -> Result<Self, ValueError> {
        if denominator == 0 {
            return Err(ValueError::ZeroDenominator);
        }
        // Reduction cannot overflow here, so the error below is unreachable.
        // It keeps the constructor free of panics.
        reduce(i128::from(numerator), u128::from(denominator)).ok_or(ValueError::ArithmeticOverflow)
    }

    /// Returns the reduced numerator.
    pub fn numerator(self) -> i64 {
        self.numerator
    }

    /// Returns the reduced denominator, which is always positive.
    pub fn denominator(self) -> u64 {
        self.denominator.get()
    }
}

impl fmt::Display for Rational {
    /// Writes `n` for an integer and `n/d` otherwise, for example `-3/4`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.denominator == NonZeroU64::MIN {
            write!(formatter, "{}", self.numerator)
        } else {
            write!(formatter, "{}/{}", self.numerator, self.denominator)
        }
    }
}

/// Reduces a wide fraction and narrows it to a [`Rational`].
///
/// Returns `None` for a zero denominator or when the reduced numerator or
/// denominator does not fit `i64` or `u64`.
fn reduce(numerator: i128, denominator: u128) -> Option<Rational> {
    if denominator == 0 {
        return None;
    }
    if numerator == 0 {
        return Some(Rational::ZERO);
    }
    let divisor = gcd(numerator.unsigned_abs(), denominator);
    let magnitude = u64::try_from(numerator.unsigned_abs() / divisor).ok()?;
    let numerator = if numerator < 0 {
        // 0 - magnitude reaches i64::MIN for a magnitude of 2^63 without
        // negating a positive value that does not fit.
        0_i64.checked_sub_unsigned(magnitude)?
    } else {
        i64::try_from(magnitude).ok()?
    };
    let denominator = NonZeroU64::new(u64::try_from(denominator / divisor).ok()?)?;
    Some(Rational {
        numerator,
        denominator,
    })
}

/// Greatest common divisor by Euclid's algorithm.
fn gcd(mut left: u128, mut right: u128) -> u128 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}
