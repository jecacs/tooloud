//! Exact signed rational numbers for musical values.

use std::cmp::Ordering;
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

    /// The whole number `value`, which is always in lowest terms.
    pub(crate) const fn integer(value: i64) -> Self {
        Self {
            numerator: value,
            denominator: NonZeroU64::MIN,
        }
    }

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

    /// Adds two values exactly.
    ///
    /// Returns `None` when the reduced sum does not fit the `i64 / u64`
    /// representation. The result never wraps or rounds.
    pub fn checked_add(self, other: Self) -> Option<Self> {
        let left_denominator = u128::from(self.denominator.get());
        let right_denominator = u128::from(other.denominator.get());
        // a/b + c/d = (a·(d/g) + c·(b/g)) / ((b/g)·d) with g = gcd(b, d).
        let common = gcd(left_denominator, right_denominator);
        let left_scale = right_denominator / common;
        let right_scale = left_denominator / common;
        // Each product stays below 2^127 in magnitude because |numerator| is at
        // most 2^63 and each scale is below 2^64.
        let left = i128::from(self.numerator).checked_mul(i128::try_from(left_scale).ok()?)?;
        let right = i128::from(other.numerator).checked_mul(i128::try_from(right_scale).ok()?)?;
        // The sum can leave i128 only when both scales are at least 2 and add up
        // to more than 2^64. The reduced denominator is then at least their
        // product, which exceeds u64, so this rejects no representable sum.
        let numerator = left.checked_add(right)?;
        let denominator = right_scale.checked_mul(right_denominator)?;
        reduce(numerator, denominator)
    }

    /// Multiplies two values exactly.
    ///
    /// Returns `None` when the reduced product does not fit the `i64 / u64`
    /// representation. The result never wraps or rounds.
    pub fn checked_mul(self, other: Self) -> Option<Self> {
        // The magnitude of each numerator is at most 2^63 and each denominator
        // is below 2^64, so neither product can overflow 128 bits.
        let numerator = i128::from(self.numerator) * i128::from(other.numerator);
        let denominator = u128::from(self.denominator.get()) * u128::from(other.denominator.get());
        reduce(numerator, denominator)
    }
}

impl Ord for Rational {
    /// Orders by value, never by numerator and denominator.
    fn cmp(&self, other: &Self) -> Ordering {
        // Compare a/b with c/d as a·d with c·b, which preserves the order
        // because both denominators are positive. Each product is below 2^127
        // in magnitude, so i128 holds it exactly.
        let left = i128::from(self.numerator) * i128::from(other.denominator.get());
        let right = i128::from(other.numerator) * i128::from(self.denominator.get());
        left.cmp(&right)
    }
}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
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

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::Rational;

    const TWO_POW_62: i64 = 1 << 62;
    const TWO_POW_63: u64 = 1 << 63;

    fn r(numerator: i64, denominator: u64) -> Rational {
        Rational::new(numerator, denominator).expect("valid test fraction")
    }

    fn parts(value: Rational) -> (i64, u64) {
        (value.numerator(), value.denominator())
    }

    #[test]
    fn reduction_handles_the_minimum_signed_numerator() {
        assert_eq!(parts(r(i64::MIN, 1)), (i64::MIN, 1));
        assert_eq!(parts(r(i64::MIN, 2)), (-TWO_POW_62, 1));
        assert_eq!(parts(r(i64::MIN, TWO_POW_63)), (-1, 1));
        // 2^63 and 2^64 - 1 are coprime, so nothing reduces.
        assert_eq!(parts(r(i64::MIN, u64::MAX)), (i64::MIN, u64::MAX));
        assert_eq!(parts(r(i64::MAX, u64::MAX)), (i64::MAX, u64::MAX));
        assert_eq!(parts(r(0, u64::MAX)), (0, 1));
    }

    #[test]
    fn order_follows_value_rather_than_numerator_and_denominator() {
        // Lexicographic (numerator, denominator) order would put 1/3 after 1/2.
        assert!(r(1, 3) < r(1, 2));
        assert!(r(2, 3) > r(1, 2));
        assert!(r(-1, 2) < r(1, 3));
        assert!(r(-1, 2) < r(-1, 3));
        assert_eq!(r(2, 4).cmp(&r(1, 2)), Ordering::Equal);
    }

    #[test]
    fn order_is_exact_at_the_representable_limits() {
        // Each cross product is close to 2^127, the edge of i128.
        let ascending = [
            r(i64::MIN, 1),
            r(i64::MIN, 3),
            r(i64::MIN, u64::MAX),
            r(-1, u64::MAX),
            Rational::ZERO,
            r(1, u64::MAX),
            r(i64::MAX, u64::MAX),
            r(i64::MAX, u64::MAX - 1),
            r(i64::MAX, 3),
            r(i64::MAX, 1),
        ];
        for pair in ascending.windows(2) {
            assert!(pair[0] < pair[1], "{} < {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn addition_is_exact_and_reduced() {
        assert_eq!(r(1, 2).checked_add(r(1, 3)), Some(r(5, 6)));
        assert_eq!(r(1, 6).checked_add(r(1, 3)), Some(r(1, 2)));
        assert_eq!(r(-1, 2).checked_add(r(1, 2)), Some(Rational::ZERO));
        assert_eq!(r(3, 1).checked_add(r(1, 1)), Some(r(4, 1)));
        assert_eq!(
            r(1, 1 << 63).checked_add(r(1, 1 << 63)),
            Some(r(1, 1 << 62))
        );
        assert_eq!(
            r(1, u64::MAX).checked_add(r(1, u64::MAX)),
            Some(r(2, u64::MAX))
        );
    }

    #[test]
    fn addition_reaches_the_signed_limits_without_wrapping() {
        assert_eq!(
            r(i64::MAX - 1, 1).checked_add(r(1, 1)),
            Some(r(i64::MAX, 1))
        );
        assert_eq!(
            r(i64::MIN + 1, 1).checked_add(r(-1, 1)),
            Some(r(i64::MIN, 1))
        );
        assert_eq!(r(i64::MAX, 1).checked_add(r(i64::MIN, 1)), Some(r(-1, 1)));
        assert_eq!(
            r(i64::MAX, u64::MAX).checked_add(r(i64::MIN, u64::MAX)),
            Some(r(-1, u64::MAX))
        );
    }

    #[test]
    fn sums_with_large_shared_denominators_are_not_rejected() {
        // Both fractions have denominator 2^64 - 1. Cross-multiplying without
        // first dividing by the common factor needs a 128-bit numerator, which
        // overflows i128, although the exact sum is 2/3.
        let left = r(6_148_914_691_236_517_208, u64::MAX);
        let right = r(6_148_914_691_236_517_202, u64::MAX);

        assert_eq!(left.checked_add(right), Some(r(2, 3)));
    }

    #[test]
    fn unrepresentable_sums_are_rejected() {
        assert_eq!(r(i64::MAX, 1).checked_add(r(1, 1)), None);
        assert_eq!(r(i64::MIN, 1).checked_add(r(-1, 1)), None);
        assert_eq!(r(i64::MIN, 1).checked_add(r(i64::MIN, 1)), None);
        // Coprime denominators near 2^64 need a denominator near 2^128.
        assert_eq!(r(1, u64::MAX).checked_add(r(1, u64::MAX - 1)), None);
        // The unreduced numerator exceeds 128 bits. The result is
        // unrepresentable too, because its denominator exceeds u64.
        assert_eq!(
            r(i64::MAX, u64::MAX).checked_add(r(i64::MAX, u64::MAX - 2)),
            None
        );
        assert_eq!(
            r(i64::MIN, u64::MAX).checked_add(r(i64::MIN, u64::MAX - 2)),
            None
        );
    }

    /// Compares every sum and ordering of small fractions with a separate,
    /// naive model: cross-multiplication in i64 and an independent gcd.
    #[test]
    fn small_fractions_match_an_independent_model() {
        fn model_gcd(left: i64, right: i64) -> i64 {
            if right == 0 {
                left.abs()
            } else {
                model_gcd(right, left % right)
            }
        }
        fn model_reduce(numerator: i64, denominator: i64) -> (i64, u64) {
            let divisor = model_gcd(numerator, denominator);
            let denominator = u64::try_from(denominator / divisor).unwrap();
            (numerator / divisor, denominator)
        }

        let mut checked = 0;
        for a in -12_i64..=12 {
            for b in 1_i64..=12 {
                for c in -12_i64..=12 {
                    for d in 1_i64..=12 {
                        let left = r(a, b.unsigned_abs());
                        let right = r(c, d.unsigned_abs());
                        let sum = left.checked_add(right).expect("small sums fit");
                        assert_eq!(parts(sum), model_reduce(a * d + c * b, b * d));
                        assert_eq!(left.cmp(&right), (a * d).cmp(&(c * b)));
                        assert_eq!(left == right, a * d == c * b);
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 25 * 12 * 25 * 12);
    }

    #[test]
    fn multiplication_is_exact_and_reduced() {
        assert_eq!(r(2, 3).checked_mul(r(3, 4)), Some(r(1, 2)));
        assert_eq!(r(-3, 2).checked_mul(r(2, 3)), Some(r(-1, 1)));
        assert_eq!(r(-3, 2).checked_mul(r(-1, 3)), Some(r(1, 2)));
        assert_eq!(r(5, 7).checked_mul(Rational::ZERO), Some(Rational::ZERO));
        assert_eq!(r(i64::MIN, 1).checked_mul(r(1, 1)), Some(r(i64::MIN, 1)));
        assert_eq!(r(i64::MIN, 1).checked_mul(r(-1, 2)), Some(r(TWO_POW_62, 1)));
        // Large factors cancel to one.
        assert_eq!(
            r(i64::MAX, 3).checked_mul(r(3, i64::MAX.unsigned_abs())),
            Some(r(1, 1))
        );
        assert_eq!(
            r(i64::MIN, u64::MAX).checked_mul(r(-1, TWO_POW_63)),
            Some(r(1, u64::MAX))
        );
    }

    #[test]
    fn unrepresentable_products_are_rejected() {
        // 2^63 exceeds the numerator by one.
        assert_eq!(r(i64::MIN, 1).checked_mul(r(-1, 1)), None);
        assert_eq!(r(i64::MAX, 1).checked_mul(r(2, 1)), None);
        assert_eq!(r(i64::MIN, 1).checked_mul(r(i64::MIN, 1)), None);
        assert_eq!(r(1, u64::MAX).checked_mul(r(1, 2)), None);
        assert_eq!(r(1, u64::MAX).checked_mul(r(1, u64::MAX)), None);
    }

    /// Compares every product of small fractions with a separate model:
    /// multiplication in i64 and an independent gcd.
    #[test]
    fn small_products_match_an_independent_model() {
        fn model_gcd(left: i64, right: i64) -> i64 {
            if right == 0 {
                left.abs()
            } else {
                model_gcd(right, left % right)
            }
        }

        let mut checked = 0;
        for a in -12_i64..=12 {
            for b in 1_i64..=12 {
                for c in -12_i64..=12 {
                    for d in 1_i64..=12 {
                        let product = r(a, b.unsigned_abs())
                            .checked_mul(r(c, d.unsigned_abs()))
                            .expect("small products fit");
                        let divisor = model_gcd(a * c, b * d);
                        let expected = ((a * c) / divisor, ((b * d) / divisor).unsigned_abs());
                        assert_eq!(parts(product), expected);
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 25 * 12 * 25 * 12);
    }

    #[test]
    fn display_writes_integers_and_reduced_fractions() {
        assert_eq!(r(8, 2).to_string(), "4");
        assert_eq!(r(-6, 8).to_string(), "-3/4");
        assert_eq!(r(7, 2).to_string(), "7/2");
        assert_eq!(Rational::ZERO.to_string(), "0");
    }
}
