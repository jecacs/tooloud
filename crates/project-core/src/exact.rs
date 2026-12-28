//! Exact arithmetic wider than 64 bits, for elapsed time.
//!
//! An elapsed time integrates every tempo segment before a position, so its
//! denominator collects the tempi and position denominators of the whole tempo
//! map. The reduced elapsed time after 61 one-quarter steps from 120 down to 60
//! quarter notes per minute already has a 169-bit numerator. Neither a
//! [`Rational`] nor a single `i128` fraction can hold it, and an approximation
//! could move an event to a neighbouring frame. This module provides the two
//! small types that elapsed time needs: [`Natural`], an unsigned integer of any
//! size, and [`Fraction`], a reduced signed fraction of two naturals.
//!
//! A fraction keeps its reduced numerator and its denominator within
//! [`MAX_BITS`] bits each. An operation whose exact result would need more
//! returns `None`, and the caller reports that instead of approximating. Since
//! every operand is bounded, so is every intermediate value: a product or a
//! common denominator needs at most about twice the bound.
//!
//! # Cost
//!
//! The algorithms are the schoolbook ones, chosen to be short and easy to
//! check. For `n`-bit operands stored in 64-bit limbs, addition, subtraction
//! and comparison cost O(n/64) limb operations and multiplication O((n/64)²).
//! A divisor of one limb divides one limb at a time, in O(n/64). A longer
//! divisor shifts, compares and subtracts once per quotient bit, over its
//! own length. The greatest common divisor divides once and then subtracts
//! and shifts at most twice per bit of the smaller operand. An operation on
//! two long fractions therefore costs O(n²/64) limb operations, about a
//! quarter of a million at the bound. Adding the duration of one tempo
//! segment to a long elapsed time is the common case and costs O(n/64) when
//! the duration's denominator fits one limb, because the common divisor, and
//! every division after it, then involves one limb only.

mod projection;

pub(crate) use projection::{FramePeriod, FrameResidue, FrameScale, FrameTick};

use std::cmp::Ordering;
use std::fmt;
use std::num::NonZeroU128;

use crate::Rational;

/// The most bits that the reduced numerator or the denominator of a
/// [`Fraction`] may have.
pub(crate) const MAX_BITS: u32 = 4_096;

/// [`MAX_BITS`] in the unit of [`Natural::bits`].
const LIMIT: usize = MAX_BITS as usize;

/// An unsigned integer of any size, as little-endian 64-bit limbs.
///
/// The most significant limb is never zero and zero has no limbs, so equal
/// values have equal limbs and the derived equality and hash compare values.
/// The functions never panic and are total: division by zero returns a zero
/// quotient and the dividend as the remainder, the convention under which the
/// greatest common divisor of a value and zero is the value.
#[derive(Clone, Default, Eq, Hash, PartialEq)]
struct Natural {
    limbs: Vec<u64>,
}

impl Natural {
    /// Builds a natural from little-endian limbs, dropping leading zeros.
    fn from_limbs(limbs: Vec<u64>) -> Self {
        let mut value = Self { limbs };
        value.trim();
        value
    }

    fn from_u128(value: u128) -> Self {
        // The truncating casts take the low and the high half.
        Self::from_limbs(vec![value as u64, (value >> 64) as u64])
    }

    /// Restores the invariant after an operation that may clear the top limbs.
    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }

    fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    /// Returns the number of significant bits, zero for zero.
    fn bits(&self) -> usize {
        self.limbs.last().map_or(0, |top| {
            self.limbs.len() * 64 - top.leading_zeros() as usize
        })
    }

    /// Returns bit `index`, counted from the least significant bit.
    fn bit(&self, index: usize) -> bool {
        self.limbs
            .get(index / 64)
            .is_some_and(|limb| (limb >> (index % 64)) & 1 == 1)
    }

    /// Returns the number of trailing zero bits, zero for zero.
    fn trailing_zeros(&self) -> usize {
        self.limbs
            .iter()
            .enumerate()
            .find(|(_, limb)| **limb != 0)
            .map_or(0, |(index, limb)| {
                index * 64 + limb.trailing_zeros() as usize
            })
    }

    /// Returns the value as a `u64` when it fits.
    fn to_u64(&self) -> Option<u64> {
        match self.limbs.as_slice() {
            [] => Some(0),
            [limb] => Some(*limb),
            _ => None,
        }
    }

    fn add(&self, other: &Self) -> Self {
        let (longer, shorter) = if self.limbs.len() >= other.limbs.len() {
            (self, other)
        } else {
            (other, self)
        };
        let mut shorter = shorter.limbs.iter();
        let mut carry = false;
        let mut limbs: Vec<u64> = longer
            .limbs
            .iter()
            .map(|limb| {
                let (sum, overflow) =
                    limb.carrying_add(shorter.next().copied().unwrap_or(0), carry);
                carry = overflow;
                sum
            })
            .collect();
        limbs.push(u64::from(carry));
        Self::from_limbs(limbs)
    }

    /// Subtracts `other` in place if it is not larger, and returns whether it
    /// did. A larger `other` leaves the value unchanged.
    fn try_sub_assign(&mut self, other: &Self) -> bool {
        if *self < *other {
            return false;
        }
        let mut subtrahend = other.limbs.iter();
        let mut borrow = false;
        for limb in &mut self.limbs {
            (*limb, borrow) = limb.borrowing_sub(subtrahend.next().copied().unwrap_or(0), borrow);
        }
        self.trim();
        true
    }

    /// Returns `self - other`, or `None` when `other` is larger.
    fn checked_sub(&self, other: &Self) -> Option<Self> {
        let mut difference = self.clone();
        difference.try_sub_assign(other).then_some(difference)
    }

    /// Multiplies by the schoolbook method, one row per limb of `self`.
    fn mul(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Self::default();
        }
        let mut limbs = vec![0; self.limbs.len() + other.limbs.len()];
        for (row, left) in self.limbs.iter().enumerate() {
            let mut carry = 0;
            for (slot, right) in limbs.iter_mut().skip(row).zip(&other.limbs) {
                (*slot, carry) = left.carrying_mul_add(*right, *slot, carry);
            }
            // Earlier rows end below this limb, so it still holds zero.
            if let Some(slot) = limbs.get_mut(row + other.limbs.len()) {
                *slot = carry;
            }
        }
        Self::from_limbs(limbs)
    }

    /// Doubles the value in place and adds `bit`.
    fn push_bit(&mut self, bit: bool) {
        let mut carry = u64::from(bit);
        for limb in &mut self.limbs {
            let high = *limb >> 63;
            *limb = (*limb << 1) | carry;
            carry = high;
        }
        if carry != 0 {
            self.limbs.push(carry);
        }
    }

    fn shl(&self, shift: usize) -> Self {
        let (whole, part) = (shift / 64, shift % 64);
        let mut limbs = vec![0; whole];
        let mut carry = 0;
        for limb in &self.limbs {
            if part == 0 {
                limbs.push(*limb);
            } else {
                limbs.push((limb << part) | carry);
                carry = limb >> (64 - part);
            }
        }
        limbs.push(carry);
        Self::from_limbs(limbs)
    }

    fn shr_assign(&mut self, shift: usize) {
        let (whole, part) = (shift / 64, shift % 64);
        if whole >= self.limbs.len() {
            self.limbs.clear();
            return;
        }
        self.limbs.drain(..whole);
        if part != 0 {
            let mut carry = 0;
            for limb in self.limbs.iter_mut().rev() {
                let low = *limb << (64 - part);
                *limb = (*limb >> part) | carry;
                carry = low;
            }
        }
        self.trim();
    }

    fn shr(&self, shift: usize) -> Self {
        let mut value = self.clone();
        value.shr_assign(shift);
        value
    }

    /// Returns the quotient and the remainder of a division.
    ///
    /// A divisor of one limb, such as a tempo, a rate or a common divisor of
    /// two such values, divides one limb at a time. Longer divisors use long
    /// division in base two. A zero divisor returns a zero quotient and `self`
    /// as the remainder.
    fn div_rem(&self, divisor: &Self) -> (Self, Self) {
        if divisor.is_zero() || *self < *divisor {
            return (Self::default(), self.clone());
        }
        if let [limb] = divisor.limbs[..] {
            let (quotient, remainder) = self.div_rem_limb(limb);
            return (quotient, Self::from_u128(remainder.into()));
        }
        self.long_division(divisor)
    }

    /// Divides by a nonzero divisor of one limb, from the most significant
    /// limb down.
    ///
    /// Each step divides the remainder so far, shifted up by one limb, plus
    /// the next limb, in 128 bits. The remainder stays below the divisor, so
    /// every quotient limb fits in 64 bits. This costs one 128-bit division
    /// per limb of `self`.
    fn div_rem_limb(&self, divisor: u64) -> (Self, u64) {
        let wide = u128::from(divisor);
        let mut remainder = 0_u128;
        let mut quotient = vec![0; self.limbs.len()];
        for (slot, limb) in quotient.iter_mut().zip(&self.limbs).rev() {
            let current = (remainder << 64) | u128::from(*limb);
            // The truncating cast is exact: current is below wide · 2^64.
            *slot = (current / wide) as u64;
            remainder = current % wide;
        }
        // The remainder is below the divisor, so it fits one limb.
        (Self::from_limbs(quotient), remainder as u64)
    }

    /// Long division in base two, for a nonzero divisor that is not larger
    /// than `self`.
    ///
    /// The remainder starts with the bits of `self` that lie above the
    /// quotient, then takes one bit at a time and subtracts the divisor where
    /// it fits. That costs one shift, comparison and subtraction over the
    /// length of the divisor per quotient bit.
    fn long_division(&self, divisor: &Self) -> (Self, Self) {
        // The quotient has at most `shift + 1` bits. The bits above them form
        // a number with fewer bits than the divisor, so the remainder starts
        // smaller than the divisor and one subtraction per step suffices.
        let shift = self.bits() - divisor.bits();
        let mut remainder = self.shr(shift + 1);
        let mut quotient = vec![0; shift / 64 + 1];
        for position in (0..=shift).rev() {
            remainder.push_bit(self.bit(position));
            if remainder.try_sub_assign(divisor)
                && let Some(limb) = quotient.get_mut(position / 64)
            {
                *limb |= 1 << (position % 64);
            }
        }
        (Self::from_limbs(quotient), remainder)
    }

    /// Returns the greatest common divisor, zero only when both are zero.
    ///
    /// One division first reduces a much longer operand to the length of the
    /// shorter one. Stein's binary algorithm continues from there: it removes
    /// common factors of two and then subtracts the smaller odd value from
    /// the larger one and shifts out the zeros, which shortens one operand by
    /// at least one bit per step. That takes at most twice as many steps as
    /// the shorter operand has bits.
    fn gcd(&self, other: &Self) -> Self {
        let (larger, smaller) = if self >= other {
            (self, other)
        } else {
            (other, self)
        };
        let (_, remainder) = larger.div_rem(smaller);
        let (mut left, mut right) = (smaller.clone(), remainder);
        if left.is_zero() {
            return right;
        }
        if right.is_zero() {
            return left;
        }
        let common = left.trailing_zeros().min(right.trailing_zeros());
        left.shr_assign(left.trailing_zeros());
        right.shr_assign(right.trailing_zeros());
        loop {
            match left.cmp(&right) {
                Ordering::Equal => return left.shl(common),
                Ordering::Greater => {
                    left.try_sub_assign(&right);
                    left.shr_assign(left.trailing_zeros());
                }
                Ordering::Less => {
                    right.try_sub_assign(&left);
                    right.shr_assign(right.trailing_zeros());
                }
            }
        }
    }
}

impl Ord for Natural {
    fn cmp(&self, other: &Self) -> Ordering {
        // Without leading zero limbs, the longer value is the larger one.
        self.limbs
            .len()
            .cmp(&other.limbs.len())
            .then_with(|| self.limbs.iter().rev().cmp(other.limbs.iter().rev()))
    }
}

impl PartialOrd for Natural {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Natural {
    /// Writes the value in decimal.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Each division by 10^19, the largest power of ten in one limb, peels
        // off nineteen digits, least significant first.
        let chunk = Self::from_u128(10_000_000_000_000_000_000);
        let mut chunks = Vec::new();
        let mut rest = self.clone();
        while !rest.is_zero() {
            let (quotient, remainder) = rest.div_rem(&chunk);
            chunks.push(remainder.to_u64().unwrap_or(0));
            rest = quotient;
        }
        match chunks.split_last() {
            None => formatter.write_str("0"),
            Some((top, lower)) => {
                write!(formatter, "{top}")?;
                lower
                    .iter()
                    .rev()
                    .try_for_each(|chunk| write!(formatter, "{chunk:019}"))
            }
        }
    }
}

impl fmt::Debug for Natural {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

/// A reduced signed fraction of two naturals.
///
/// The numerator and denominator are coprime, the denominator is positive and
/// zero is 0/1 without a sign, so equal values have equal fields and the
/// derived equality and hash compare values. The order compares values too.
/// Neither part has more than [`MAX_BITS`] bits.
#[derive(Clone, Eq, Hash, PartialEq)]
pub(crate) struct Fraction {
    negative: bool,
    numerator: Natural,
    denominator: Natural,
}

impl Fraction {
    pub(crate) fn is_negative(&self) -> bool {
        self.negative
    }

    pub(crate) fn zero() -> Self {
        Self {
            negative: false,
            numerator: Natural::default(),
            denominator: Natural::from_u128(1),
        }
    }

    /// Converts a rational exactly.
    pub(crate) fn from_rational(value: Rational) -> Self {
        // A rational is already reduced with a positive denominator, and each
        // of its parts has at most 64 bits.
        Self {
            negative: value.numerator() < 0,
            numerator: Natural::from_u128(value.numerator().unsigned_abs().into()),
            denominator: Natural::from_u128(value.denominator().into()),
        }
    }

    /// Converts the exact reduced fraction back to a [`Rational`] when both
    /// parts fit `i64 / u64`.
    pub(crate) fn to_rational(&self) -> Option<Rational> {
        let denominator = self.denominator.to_u64()?;
        let magnitude = self.numerator.to_u64()?;
        let numerator = if self.negative {
            if magnitude == (i64::MAX as u64) + 1 {
                i64::MIN
            } else {
                -i64::try_from(magnitude).ok()?
            }
        } else {
            i64::try_from(magnitude).ok()?
        };
        Rational::new(numerator, denominator).ok()
    }

    /// Creates the reduced fraction `numerator / denominator`.
    pub(crate) fn from_ratio(numerator: i128, denominator: NonZeroU128) -> Self {
        // At most 128 bits per part stay far within the bound.
        let magnitude = Natural::from_u128(numerator.unsigned_abs());
        let denominator = Natural::from_u128(denominator.get());
        let divisor = magnitude.gcd(&denominator);
        Self {
            negative: numerator < 0,
            numerator: magnitude.div_rem(&divisor).0,
            denominator: denominator.div_rem(&divisor).0,
        }
    }

    /// Checks the bound on the reduced parts of a nonzero result. The
    /// operations return [`zero`](Self::zero) themselves, which also needs
    /// the denominator 1.
    fn bounded(negative: bool, numerator: Natural, denominator: Natural) -> Option<Self> {
        (numerator.bits() <= LIMIT && denominator.bits() <= LIMIT).then_some(Self {
            negative,
            numerator,
            denominator,
        })
    }

    /// Adds exactly, or returns `None` when the reduced sum exceeds the bound.
    ///
    /// For a/b + c/d with g = gcd(b, d), the sum is t / ((b/g)·d) with
    /// t = a·(d/g) ± c·(b/g). Since both operands are reduced, the only
    /// common factors of t and that denominator divide g (Knuth, The Art of
    /// Computer Programming, 4.5.1), so reducing needs only gcd(t, g). Both
    /// greatest common divisors involve one denominator only, which keeps
    /// adding a short duration to a long time cheap.
    pub(crate) fn checked_add(&self, other: &Self) -> Option<Self> {
        let common = self.denominator.gcd(&other.denominator);
        let (left_scale, _) = other.denominator.div_rem(&common);
        let (right_scale, _) = self.denominator.div_rem(&common);
        let left = self.numerator.mul(&left_scale);
        let right = other.numerator.mul(&right_scale);
        let (negative, sum) = if self.negative == other.negative {
            (self.negative, left.add(&right))
        } else if left >= right {
            (self.negative, left.checked_sub(&right)?)
        } else {
            (other.negative, right.checked_sub(&left)?)
        };
        if sum.is_zero() {
            return Some(Self::zero());
        }
        let divisor = sum.gcd(&common);
        let (numerator, _) = sum.div_rem(&divisor);
        let (rest, _) = other.denominator.div_rem(&divisor);
        Self::bounded(negative, numerator, right_scale.mul(&rest))
    }

    /// Subtracts exactly, or returns `None` beyond the bound.
    pub(crate) fn checked_sub(&self, other: &Self) -> Option<Self> {
        let negated = Self {
            negative: !other.negative && !other.numerator.is_zero(),
            ..other.clone()
        };
        self.checked_add(&negated)
    }

    /// Multiplies exactly, or returns `None` when the product exceeds the
    /// bound.
    ///
    /// Cancelling each numerator against the other denominator first leaves
    /// a reduced product without a full reduction.
    pub(crate) fn checked_mul(&self, other: &Self) -> Option<Self> {
        if self.numerator.is_zero() || other.numerator.is_zero() {
            return Some(Self::zero());
        }
        let first = self.numerator.gcd(&other.denominator);
        let second = other.numerator.gcd(&self.denominator);
        let numerator = self
            .numerator
            .div_rem(&first)
            .0
            .mul(&other.numerator.div_rem(&second).0);
        let denominator = self
            .denominator
            .div_rem(&second)
            .0
            .mul(&other.denominator.div_rem(&first).0);
        Self::bounded(self.negative != other.negative, numerator, denominator)
    }

    /// Divides exactly, or returns `None` for a zero divisor or a quotient
    /// beyond the bound.
    pub(crate) fn checked_div(&self, divisor: &Self) -> Option<Self> {
        if divisor.numerator.is_zero() {
            return None;
        }
        let reciprocal = Self {
            negative: divisor.negative,
            numerator: divisor.denominator.clone(),
            denominator: divisor.numerator.clone(),
        };
        self.checked_mul(&reciprocal)
    }

    /// Returns floor(self · scale + 1/2), the integer nearest to the scaled
    /// value with an exact half rounded up, also below zero, or `None` when it
    /// lies outside `i64`.
    ///
    /// The scaled value is rounded once, exactly. Its intermediate values may
    /// exceed the bound by the bits of `scale`.
    pub(crate) fn round_half_up_scaled(&self, scale: u64) -> Option<i64> {
        // For the magnitude n/d, self · scale + 1/2 = (±2·n·scale + d) / 2d.
        let twice = self.numerator.mul(&Natural::from_u128(scale.into())).shl(1);
        let divisor = self.denominator.shl(1);
        if self.negative {
            // With 2·n·scale ≤ d the numerator d − 2·n·scale is not negative
            // and less than 2d, so the result is zero.
            let Some(excess) = twice.checked_sub(&self.denominator) else {
                return Some(0);
            };
            // floor(−excess / 2d) = −ceil(excess / 2d)
            let (quotient, remainder) = excess.div_rem(&divisor);
            let magnitude = quotient
                .to_u64()?
                .checked_add(u64::from(!remainder.is_zero()))?;
            0_i64.checked_sub_unsigned(magnitude)
        } else {
            let (quotient, _) = twice.add(&self.denominator).div_rem(&divisor);
            i64::try_from(quotient.to_u64()?).ok()
        }
    }

    /// Returns the number of bits of the reduced numerator.
    #[cfg(test)]
    pub(crate) fn numerator_bits(&self) -> usize {
        self.numerator.bits()
    }

    /// Returns the number of bits of the reduced denominator.
    #[cfg(test)]
    pub(crate) fn denominator_bits(&self) -> usize {
        self.denominator.bits()
    }
}

impl Ord for Fraction {
    /// Orders by value, comparing a/b with c/d as a·d with c·b.
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (negative, _) => {
                let left = self.numerator.mul(&other.denominator);
                let right = other.numerator.mul(&self.denominator);
                if negative {
                    right.cmp(&left)
                } else {
                    left.cmp(&right)
                }
            }
        }
    }
}

impl PartialOrd for Fraction {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Fraction {
    /// Writes `n` for an integer and `n/d` otherwise, like a
    /// [`Rational`].
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.negative {
            formatter.write_str("-")?;
        }
        if self.denominator == Natural::from_u128(1) {
            write!(formatter, "{}", self.numerator)
        } else {
            write!(formatter, "{}/{}", self.numerator, self.denominator)
        }
    }
}

impl fmt::Debug for Fraction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;
    use std::num::NonZeroU128;

    use super::{Fraction, MAX_BITS, Natural};
    use crate::Rational;

    /// SplitMix64, a small deterministic generator, so that every run checks
    /// the same values.
    struct Generator(u64);

    impl Generator {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut mixed = self.0;
            mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            mixed ^ (mixed >> 31)
        }

        /// A value of random bit length, so that small values, limb
        /// boundaries and full widths all occur.
        fn wide(&mut self) -> u128 {
            let value = (u128::from(self.next()) << 64) | u128::from(self.next());
            match self.next() % 129 {
                128 => value,
                bits => value & ((1 << bits) - 1),
            }
        }

        /// A natural of up to `limbs` random limbs.
        fn natural(&mut self, limbs: u64) -> Natural {
            let count = self.next() % (limbs + 1);
            Natural::from_limbs((0..count).map(|_| self.next()).collect())
        }
    }

    fn n(value: u128) -> Natural {
        Natural::from_u128(value)
    }

    /// Parses a decimal literal, for example one computed with Python.
    fn decimal(digits: &str) -> Natural {
        digits.bytes().fold(Natural::default(), |value, digit| {
            value.mul(&n(10)).add(&n(u128::from(digit - b'0')))
        })
    }

    /// Euclid's algorithm on u128, independent of the binary algorithm under
    /// test.
    fn model_gcd(mut left: u128, mut right: u128) -> u128 {
        while right != 0 {
            (left, right) = (right, left % right);
        }
        left
    }

    fn fraction(numerator: i128, denominator: u128) -> Fraction {
        Fraction::from_ratio(numerator, NonZeroU128::new(denominator).unwrap())
    }

    /// Writes the reduced model fraction as `Fraction` displays it.
    fn model(numerator: i128, denominator: i128) -> String {
        let divisor = i128::try_from(model_gcd(
            numerator.unsigned_abs(),
            denominator.unsigned_abs(),
        ))
        .unwrap();
        let sign = denominator.signum();
        let (numerator, denominator) = (sign * numerator / divisor, sign * denominator / divisor);
        if denominator == 1 {
            numerator.to_string()
        } else {
            format!("{numerator}/{denominator}")
        }
    }

    /// A fraction built with plain multiplication and one full reduction,
    /// to compare with the shortcuts of the operations.
    fn naive(negative: bool, numerator: &Natural, denominator: &Natural) -> Fraction {
        let divisor = numerator.gcd(denominator);
        Fraction {
            negative: negative && !numerator.is_zero(),
            numerator: numerator.div_rem(&divisor).0,
            denominator: denominator.div_rem(&divisor).0,
        }
    }

    fn power_of_two(exponent: usize) -> Natural {
        n(1).shl(exponent)
    }

    #[test]
    fn naturals_match_u128_arithmetic() {
        let mut generator = Generator(1);
        let mut values = vec![
            0,
            1,
            2,
            3,
            u128::from(u64::MAX) - 1,
            u128::from(u64::MAX),
            1 << 64,
            (1 << 64) + 1,
            u128::MAX / 3,
            u128::MAX - 1,
            u128::MAX,
        ];
        values.extend((0..150).map(|_| generator.wide()));
        for &left in &values {
            let a = n(left);
            assert_eq!(
                a.bits(),
                usize::try_from(128 - left.leading_zeros()).unwrap()
            );
            assert_eq!(a.is_zero(), left == 0);
            assert_eq!(a.to_u64(), u64::try_from(left).ok());
            assert_eq!(a.to_string(), left.to_string());
            for shift in [0_u32, 1, 7, 63, 64, 65, 127, 128, 200] {
                let bits = usize::try_from(shift).unwrap();
                assert_eq!(a.shr(bits), n(left.checked_shr(shift).unwrap_or(0)));
                if left == 0 || left.leading_zeros() >= shift {
                    assert_eq!(a.shl(bits), n(left.checked_shl(shift).unwrap_or(0)));
                }
            }
            for &right in &values {
                let b = n(right);
                assert_eq!(a.cmp(&b), left.cmp(&right), "{left} <=> {right}");
                assert_eq!(a == b, left == right);
                if let Some(sum) = left.checked_add(right) {
                    assert_eq!(a.add(&b), n(sum), "{left} + {right}");
                }
                assert_eq!(a.checked_sub(&b), left.checked_sub(right).map(n));
                if let (Some(quotient), Some(remainder)) =
                    (left.checked_div(right), left.checked_rem(right))
                {
                    assert_eq!(a.div_rem(&b), (n(quotient), n(remainder)));
                }
                assert_eq!(a.gcd(&b), n(model_gcd(left, right)), "gcd({left}, {right})");
                let (low_left, low_right) = (left as u64, right as u64);
                assert_eq!(
                    n(low_left.into()).mul(&n(low_right.into())),
                    n(u128::from(low_left) * u128::from(low_right))
                );
            }
        }
    }

    #[test]
    fn division_by_zero_leaves_the_dividend_and_gcd_of_zero_is_the_other_value() {
        assert_eq!(n(7).div_rem(&n(0)), (n(0), n(7)));
        assert_eq!(n(0).div_rem(&n(0)), (n(0), n(0)));
        assert_eq!(n(7).gcd(&n(0)), n(7));
        assert_eq!(n(0).gcd(&n(7)), n(7));
        assert_eq!(n(0).gcd(&n(0)), n(0));
    }

    #[test]
    fn large_values_match_an_exact_reference() {
        // Literals from Python integers.
        let a = decimal("1606938044258990275541962092341162602522221440526866544865337");
        assert_eq!(a, power_of_two(200).add(&power_of_two(64)).add(&n(12_345)));
        let b = decimal("1427247692705959881058285969449495136382746623");
        assert_eq!(Some(b.clone()), power_of_two(150).checked_sub(&n(1)));
        assert_eq!(
            a.mul(&b).to_string(),
            "2293498615990071511610820895302086940796591315634260218792892416118336776087066469614501267319717726506951"
        );

        let power = (0..300).fold(n(1), |power, _| power.mul(&n(3)));
        assert_eq!(
            power.to_string(),
            "136891479058588375991326027382088315966463695625337436471480190078368997177499076593800206155688941388250484440597994042813512732765695774566001"
        );
        let divisor = (0..50).fold(n(1), |power, _| power.mul(&n(7))).add(&n(1));
        assert_eq!(
            divisor.to_string(),
            "1798465042647412146620280340569649349251250"
        );
        let (quotient, remainder) = power.div_rem(&divisor);
        assert_eq!(
            quotient.to_string(),
            "76115729698631600110671441758749569297726037694459687134812141033316539134007793055375550236451132460"
        );
        assert_eq!(
            remainder.to_string(),
            "838057369845284899265385659705580203991001"
        );
        assert_eq!(
            power_of_two(256).to_string(),
            "115792089237316195423570985008687907853269984665640564039457584007913129639936"
        );
        assert_eq!(power_of_two(256).bits(), 257);
        assert_eq!(
            power_of_two(256)
                .checked_sub(&n(1))
                .map(|value| value.bits()),
            Some(256)
        );
    }

    #[test]
    fn greatest_common_divisors_of_large_values() {
        let mersenne = |exponent| power_of_two(exponent).checked_sub(&n(1)).unwrap();
        let (m61, m89, m107, m127) = (mersenne(61), mersenne(89), mersenne(107), mersenne(127));
        let first = m127.mul(&m61).mul(&m89);
        let second = m127.mul(&m107);
        assert_eq!(
            first.to_string(),
            "242833611528216133759620446292063818169288031935545392467132220594603050843502542847"
        );
        assert_eq!(first.gcd(&second), m127);
        assert_eq!(second.gcd(&first), m127);
        assert_eq!(m61.gcd(&m89), n(1));
        // Common powers of two: gcd(2^300 · 3, 2^200 · 9) = 2^200 · 3.
        let left = power_of_two(300).mul(&n(3));
        let right = power_of_two(200).mul(&n(9));
        assert_eq!(left.gcd(&right), power_of_two(200).mul(&n(3)));
        // A long value against a short one.
        assert_eq!(first.gcd(&n(1)), n(1));
        assert_eq!(first.mul(&n(6)).gcd(&n(4)), n(2));
        assert_eq!(first.gcd(&first), first);
    }

    #[test]
    fn division_by_one_limb_matches_long_division_in_base_two() {
        let mut generator = Generator(3);
        for _ in 0..3_000 {
            let dividend = generator.natural(150);
            let divisor = match generator.next() % 4 {
                0 => 1,
                1 => u64::MAX,
                2 => generator.next() >> (generator.next() % 64),
                _ => generator.next(),
            }
            .max(1);
            let wide = n(divisor.into());
            let (quotient, remainder) = dividend.div_rem_limb(divisor);
            assert!(remainder < divisor);
            assert_eq!(quotient.mul(&wide).add(&n(remainder.into())), dividend);
            let long = if dividend < wide {
                (n(0), dividend.clone())
            } else {
                dividend.long_division(&wide)
            };
            assert_eq!((quotient, n(remainder.into())), long);
        }
    }

    #[test]
    fn random_large_values_satisfy_the_arithmetic_identities() {
        let mut generator = Generator(2);
        for _ in 0..300 {
            let a = generator.natural(20);
            let b = generator.natural(20);
            assert_eq!(a.add(&b).checked_sub(&b), Some(a.clone()));
            assert_eq!(a.mul(&b), b.mul(&a));
            let shift = usize::try_from(generator.next() % 300).unwrap();
            assert_eq!(a.shl(shift).shr(shift), a);
            if b.is_zero() {
                continue;
            }
            let (quotient, remainder) = a.div_rem(&b);
            assert!(remainder < b);
            assert_eq!(quotient.mul(&b).add(&remainder), a);
            assert_eq!(a.mul(&b).div_rem(&b), (a.clone(), n(0)));
            let divisor = a.gcd(&b);
            let (left, left_rest) = a.div_rem(&divisor);
            let (right, right_rest) = b.div_rem(&divisor);
            assert!(left_rest.is_zero() && right_rest.is_zero());
            assert_eq!(left.gcd(&right), n(1));
        }
    }

    #[test]
    fn small_fractions_match_an_i128_model() {
        let mut checked = 0;
        for a in -9_i128..=9 {
            for b in 1_i128..=9 {
                let left = fraction(a, b.unsigned_abs());
                assert_eq!(left.to_string(), model(a, b));
                for scale in [1, 2, 3, 7] {
                    let expected = (2 * a * scale + b).div_euclid(2 * b);
                    assert_eq!(
                        left.round_half_up_scaled(scale.unsigned_abs().try_into().unwrap()),
                        Some(i64::try_from(expected).unwrap()),
                        "{a}/{b} * {scale}"
                    );
                }
                for c in -9_i128..=9 {
                    for d in 1_i128..=9 {
                        let right = fraction(c, d.unsigned_abs());
                        let sum = left.checked_add(&right).unwrap();
                        assert_eq!(sum.to_string(), model(a * d + c * b, b * d));
                        let difference = left.checked_sub(&right).unwrap();
                        assert_eq!(difference.to_string(), model(a * d - c * b, b * d));
                        let product = left.checked_mul(&right).unwrap();
                        assert_eq!(product.to_string(), model(a * c, b * d));
                        let quotient = left.checked_div(&right);
                        if c == 0 {
                            assert_eq!(quotient, None);
                        } else {
                            assert_eq!(quotient.unwrap().to_string(), model(a * d, b * c));
                        }
                        assert_eq!(left.cmp(&right), (a * d).cmp(&(c * b)));
                        assert_eq!(left == right, a * d == c * b);
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 19 * 9 * 19 * 9);
    }

    #[test]
    fn zero_has_one_form() {
        let zeros = [
            Fraction::zero(),
            fraction(0, 5),
            fraction(1, 2).checked_sub(&fraction(1, 2)).unwrap(),
            fraction(-3, 4).checked_add(&fraction(3, 4)).unwrap(),
            fraction(0, 1).checked_mul(&fraction(-5, 1)).unwrap(),
            fraction(-3, 1).checked_mul(&fraction(0, 7)).unwrap(),
            fraction(0, 3).checked_div(&fraction(-2, 1)).unwrap(),
            Fraction::from_rational(Rational::ZERO),
        ];
        for zero in &zeros {
            assert_eq!(zero, &Fraction::zero());
            assert_eq!(zero.to_string(), "0");
            assert!(zero > &fraction(-1, 2) && zero < &fraction(1, 2));
        }
    }

    #[test]
    fn rationals_convert_exactly() {
        let convert = |numerator, denominator| {
            Fraction::from_rational(Rational::new(numerator, denominator).unwrap()).to_string()
        };
        assert_eq!(convert(i64::MIN, 1), "-9223372036854775808");
        assert_eq!(
            convert(i64::MAX, u64::MAX),
            "9223372036854775807/18446744073709551615"
        );
        assert_eq!(convert(-6, 8), "-3/4");
        assert_eq!(
            fraction(i128::MIN, u128::MAX).to_string(),
            format!("{}/{}", i128::MIN, u128::MAX)
        );
        assert_eq!(fraction(-6, 8), fraction(-3, 4));
    }

    #[test]
    fn rounding_takes_the_nearest_integer_with_halves_rounded_up() {
        let round = |numerator, denominator, scale| {
            fraction(numerator, denominator).round_half_up_scaled(scale)
        };
        assert_eq!(round(1, 2, 1), Some(1));
        assert_eq!(round(-1, 2, 1), Some(0));
        assert_eq!(round(3, 2, 1), Some(2));
        assert_eq!(round(-3, 2, 1), Some(-1));
        assert_eq!(round(-5, 2, 1), Some(-2));
        assert_eq!(round(2, 5, 1), Some(0));
        assert_eq!(round(-2, 5, 1), Some(0));
        assert_eq!(round(3, 5, 1), Some(1));
        assert_eq!(round(-3, 5, 1), Some(-1));
        // 11/2 quarters at 176 quarters per minute last 15/8 seconds, which
        // is 82,687.5 frames at 44.1 kHz.
        assert_eq!(round(15, 8, 44_100), Some(82_688));
        assert_eq!(round(-15, 8, 44_100), Some(-82_687));
        assert_eq!(round(15, 8, 0), Some(0));
    }

    #[test]
    fn rounding_reaches_the_signed_limits_and_rejects_beyond() {
        let max = i128::from(i64::MAX);
        let min = i128::from(i64::MIN);
        let round =
            |numerator, denominator| fraction(numerator, denominator).round_half_up_scaled(1);
        assert_eq!(round(max, 1), Some(i64::MAX));
        assert_eq!(round(2 * max - 1, 2), Some(i64::MAX));
        assert_eq!(round(2 * max + 1, 2), None);
        assert_eq!(round(min, 1), Some(i64::MIN));
        assert_eq!(round(2 * min - 1, 2), Some(i64::MIN));
        assert_eq!(round(2 * min - 3, 2), None);
        assert_eq!(fraction(1, 1).round_half_up_scaled(u64::MAX), None);
        let huge = Fraction {
            negative: false,
            numerator: power_of_two(4_000),
            denominator: n(1),
        };
        assert_eq!(huge.round_half_up_scaled(1), None);
        let tiny = Fraction {
            negative: true,
            numerator: n(1),
            denominator: power_of_two(4_000),
        };
        assert_eq!(tiny.round_half_up_scaled(u64::MAX), Some(0));
    }

    #[test]
    fn results_beyond_the_bound_are_rejected() {
        let bound = usize::try_from(MAX_BITS).unwrap();
        let widest = Fraction {
            negative: false,
            numerator: power_of_two(bound - 1),
            denominator: n(1),
        };
        assert_eq!(widest.numerator_bits(), bound);
        assert_eq!(widest.denominator_bits(), 1);
        let two = fraction(2, 1);
        assert_eq!(widest.checked_mul(&two), None);
        assert_eq!(widest.checked_add(&widest), None);
        let finest = fraction(1, 1).checked_div(&widest).unwrap();
        assert_eq!(finest.denominator_bits(), bound);
        assert_eq!(finest.checked_div(&two), None);
        assert_eq!(finest.checked_add(&fraction(1, 3)), None);
        // Results that reduce back within the bound are exact.
        assert_eq!(widest.checked_mul(&finest), Some(fraction(1, 1)));
        assert_eq!(widest.checked_sub(&widest), Some(Fraction::zero()));
        let third = widest.checked_div(&fraction(3, 1)).unwrap();
        assert_eq!(third.checked_mul(&fraction(3, 1)), Some(widest.clone()));
        assert_eq!(third.checked_sub(&third), Some(Fraction::zero()));
        // Two thirds of 2^4095 need 4,097 bits, however they are reached.
        assert_eq!(third.checked_add(&third), None);
        assert_eq!(widest.checked_sub(&third), None);
        assert_eq!(
            finest
                .checked_add(&finest)
                .map(|sum| sum.denominator_bits()),
            Some(bound - 1)
        );
    }

    #[test]
    fn sums_and_products_match_one_full_reduction() {
        let mut generator = Generator(3);
        for _ in 0..200 {
            let parts: Vec<Natural> = (0_u32..4)
                .map(|index| {
                    let value = generator.natural(if index.is_multiple_of(2) { 12 } else { 3 });
                    if index % 2 == 1 && value.is_zero() {
                        n(1)
                    } else {
                        value
                    }
                })
                .collect();
            let [a, b, c, d] = <[Natural; 4]>::try_from(parts).unwrap();
            let (b, d) = (
                if b.is_zero() { n(1) } else { b },
                if d.is_zero() { n(1) } else { d },
            );
            let (left_negative, right_negative) = (
                generator.next().is_multiple_of(2),
                generator.next().is_multiple_of(2),
            );
            let left = naive(left_negative, &a, &b);
            let right = naive(right_negative, &c, &d);

            let (cross_left, cross_right) = (
                left.numerator.mul(&right.denominator),
                right.numerator.mul(&left.denominator),
            );
            let denominator = left.denominator.mul(&right.denominator);
            let expected_sum = if left.negative == right.negative {
                naive(left.negative, &cross_left.add(&cross_right), &denominator)
            } else if cross_left >= cross_right {
                naive(
                    left.negative,
                    &cross_left.checked_sub(&cross_right).unwrap(),
                    &denominator,
                )
            } else {
                naive(
                    right.negative,
                    &cross_right.checked_sub(&cross_left).unwrap(),
                    &denominator,
                )
            };
            assert_eq!(left.checked_add(&right), Some(expected_sum));

            let expected_product = naive(
                left.negative != right.negative,
                &left.numerator.mul(&right.numerator),
                &denominator,
            );
            assert_eq!(left.checked_mul(&right), Some(expected_product));

            let expected_order = match (
                left.negative && !left.numerator.is_zero(),
                right.negative && !right.numerator.is_zero(),
            ) {
                (false, true) => Ordering::Greater,
                (true, false) => Ordering::Less,
                (false, false) => cross_left.cmp(&cross_right),
                (true, true) => cross_right.cmp(&cross_left),
            };
            assert_eq!(left.cmp(&right), expected_order);
        }
    }

    #[test]
    fn fractions_display_like_rationals() {
        assert_eq!(fraction(-6, 8).to_string(), "-3/4");
        assert_eq!(fraction(8, 2).to_string(), "4");
        assert_eq!(format!("{:?}", fraction(7, 2)), "7/2");
        assert_eq!(format!("{:?}", n(12)), "12");
    }
}
