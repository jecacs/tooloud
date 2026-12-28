//! Finite frame projections use wider temporary integers than elapsed time.

use std::cmp::Ordering;

use super::{Fraction, Natural};

// A clock with at most 2^53 - 1 frames cannot reach pass K with at least
// two lead frames and at least two frames per pass. Include K in the arithmetic proof
// so that the last reachable pass can also project its end at the next seam.
const HORIZON: u64 = (1 << 52) - 1;

#[derive(Clone, Debug)]
pub(crate) struct FrameScale {
    numerator: Natural,
    denominator: Natural,
}

/// The exact fractional part after the half-frame shift.
pub(crate) struct FrameResidue {
    numerator: Natural,
    denominator: Natural,
}

/// The comparable tick for one period. The public wrapper scopes its use.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct FrameTick(Natural);

impl FrameScale {
    pub(crate) fn new(rate: u32, numerator: u64, denominator: u64) -> Self {
        let numerator = u128::from(rate) * u128::from(numerator);
        Self {
            numerator: Natural::from_u128(numerator),
            denominator: Natural::from_u128(denominator.into()),
        }
    }

    pub(crate) fn split(&self, time: &Fraction) -> Option<(i64, FrameResidue)> {
        // For n/d seconds and scale u/v, round (2nu + dv) / 2dv. The
        // denominator is at most 4,161 bits, with no bound on its reduction.
        let scaled_denominator = time.denominator.mul(&self.denominator);
        let numerator = time
            .numerator
            .mul(&self.numerator)
            .shl(1)
            .add(&scaled_denominator);
        let denominator = scaled_denominator.shl(1);
        let (whole, numerator) = numerator.projection_div_rem(&denominator);
        let frame = i64::try_from(whole.to_u64()?).ok()?;
        Some((
            frame,
            FrameResidue {
                numerator,
                denominator,
            },
        ))
    }

    pub(crate) fn period(&self, start: &Fraction, end: &Fraction) -> Option<FramePeriod> {
        // Subtract the endpoint values before rounding. Even two valid
        // ElapsedTimes can have an irreducible difference beyond 4,096 bits.
        // The temporary denominator is at most 8,256 bits, including scale.
        let common = start.denominator.gcd(&end.denominator);
        let start_factor = end.denominator.projection_div_rem(&common).0;
        let end_factor = start.denominator.projection_div_rem(&common).0;
        let left = end.numerator.mul(&end_factor);
        let right = start.numerator.mul(&start_factor);
        let numerator = left.checked_sub(&right)?.mul(&self.numerator);
        let denominator = end.denominator.mul(&end_factor).mul(&self.denominator);
        let (whole, remainder) = numerator.projection_div_rem(&denominator);
        let factor = remainder.gcd(&denominator);
        let remainder = remainder.projection_div_rem(&factor).0;
        let denominator = denominator.projection_div_rem(&factor).0;
        FramePeriod::new(whole.to_u64()?, remainder, denominator, HORIZON)
    }
}

#[derive(Debug)]
pub(crate) struct FramePeriod {
    whole: u64,
    increment: u64,
    denominator: u64,
    ticks: Natural,
    correction: Option<Correction>,
}

impl FramePeriod {
    fn new(whole: u64, r: Natural, q: Natural, horizon: u64) -> Option<Self> {
        let (increment, denominator, correction) =
            if let Some(q) = q.to_u64().filter(|&q| q <= horizon) {
                (r.to_u64()?, q, None)
            } else {
                let (increment, denominator, correction) = Correction::new(&r, &q, horizon)?;
                (increment, denominator, Some(correction))
            };
        Some(Self {
            whole,
            increment,
            denominator,
            ticks: q,
            correction,
        })
    }

    pub(crate) fn components(&self) -> (u64, u64, u64) {
        (self.whole, self.increment, self.denominator)
    }

    pub(crate) fn phase(&self, residue: &FrameResidue) -> Option<(FrameTick, u64)> {
        // Discarding less than one tick cannot cross a multiple of q after
        // adding kr. This gives the true subframe order as well as a raw token.
        // The residue product has at most 12,417 bits (4,161 + 8,256).
        let tick = residue
            .numerator
            .mul(&self.ticks)
            .projection_div_rem(&residue.denominator)
            .0;
        let token = match &self.correction {
            Some(correction) => correction.token(&tick, &self.ticks, self.denominator)?,
            None => tick.to_u64()?,
        };
        Some((FrameTick(tick), token))
    }
}

#[derive(Debug)]
struct Correction {
    divisor: Natural,
    divisor_limb: u64,
    magnitude: Natural,
    reachable_delta: Natural,
    positive: bool,
    horizon: u64,
}

impl Correction {
    fn new(r: &Natural, q: &Natural, horizon: u64) -> Option<(u64, u64, Self)> {
        // Adjacent continued fraction convergents (a/d, prior_a/prior_d).
        // The coefficient must fit the remaining denominator budget before
        // it is multiplied into either term. A coefficient wider than u64
        // exceeds the budget just as surely as a narrowed one above it.
        let (mut a, mut d) = (0, 1);
        let (mut prior_a, mut prior_d) = (1, 0);
        let (mut x, mut y) = (r.clone(), q.clone());
        while !x.is_zero() {
            let (quotient, remaining) = y.projection_div_rem(&x);
            let budget = (horizon - prior_d) / d;
            let Some(coefficient) = quotient.to_u64().filter(|&value| value <= budget) else {
                break;
            };
            (a, prior_a) = (coefficient * a + prior_a, a);
            (d, prior_d) = (coefficient * d + prior_d, d);
            (x, y) = (remaining, x);
        }
        // Both candidate terms fit 2K, since C is one more than the largest
        // coefficient that kept the denominator at or below K.
        let c = (horizon - prior_d) / d + 1;
        let increment = c * a + prior_a;
        let denominator = c * d + prior_d;
        let divisor = Natural::from_u128(d.into());
        let left = r.mul(&divisor);
        let right = q.mul(&Natural::from_u128(a.into()));
        let (positive, magnitude) = match left.cmp(&right) {
            Ordering::Greater => (true, left.checked_sub(&right)?),
            Ordering::Less => (false, right.checked_sub(&left)?),
            Ordering::Equal => return None,
        };
        let reachable_delta = magnitude.mul(&Natural::from_u128(horizon.into()));
        let determinant_left = u128::from(d) * u128::from(increment);
        let determinant_right = u128::from(a) * u128::from(denominator);
        let determinant_ok = if positive {
            determinant_left == determinant_right + 1
        } else {
            determinant_right == determinant_left + 1
        };
        if !determinant_ok
            || reachable_delta >= *q
            || denominator <= horizon
            || denominator > 2 * horizon
            || increment == 0
            || increment >= denominator
        {
            return None;
        }
        Some((
            increment,
            denominator,
            Self {
                divisor,
                divisor_limb: d,
                magnitude,
                reachable_delta,
                positive,
                horizon,
            },
        ))
    }

    fn token(&self, tick: &Natural, q: &Natural, denominator: u64) -> Option<u64> {
        let (n, residue) = tick.mul(&self.divisor).projection_div_rem(q);
        let n = u128::from(n.to_u64()?);
        let d = u128::from(self.divisor_limb);
        let denominator = u128::from(denominator);
        // The residual (u ± kc)/q crosses at most once through the inclusive
        // horizon. The positive crossing includes equality, the negative
        // one excludes it. A transition after the horizon uses K + 1.
        let k0 = if self.positive {
            let need = q.checked_sub(&residue)?;
            if need > self.reachable_delta {
                self.horizon + 1
            } else {
                let (quotient, remainder) = need.projection_div_rem(&self.magnitude);
                quotient.to_u64()? + u64::from(!remainder.is_zero())
            }
        } else if residue >= self.reachable_delta {
            self.horizon + 1
        } else {
            1 + residue.projection_div_rem(&self.magnitude).0.to_u64()?
        };
        let k0 = u128::from(k0);
        // Replacing that step by its fractional linear crossing fits in the
        // outer floor because dA - aD = ±1. The products need at most 105
        // bits: n < d <= K and D <= 2K. The resulting token lies in [0,D).
        let token = if self.positive {
            ((n + 1) * denominator).checked_sub(k0)? / d
        } else {
            (n * denominator + k0 - 1) / d
        };
        (token < denominator).then_some(token as u64)
    }
}

impl Natural {
    /// Normalized limb division for the potentially 12,417-bit projection.
    /// Use the ordinary division when one limb or no quotient is sufficient.
    /// With a normalized divisor its top two limbs give a quotient estimate
    /// at most one too large after correction (Knuth's Algorithm D).
    fn projection_div_rem(&self, divisor: &Self) -> (Self, Self) {
        if divisor.limbs.len() < 2 || self < divisor {
            return self.div_rem(divisor);
        }
        let n = divisor.limbs.len();
        let shift = divisor.limbs[n - 1].leading_zeros() as usize;
        let v = divisor.shl(shift);
        let mut u = self.shl(shift);
        u.limbs.resize(self.limbs.len() + 1, 0);
        let mut quotient = vec![0; u.limbs.len() - n];
        let top = u128::from(v.limbs[n - 1]);
        let next = u128::from(v.limbs[n - 2]);
        const BASE: u128 = 1 << 64;
        for (j, out) in quotient.iter_mut().enumerate().rev() {
            let high = u128::from(u.limbs[j + n]);
            let middle = u128::from(u.limbs[j + n - 1]);
            let low = u128::from(u.limbs[j + n - 2]);
            let (mut trial, mut residue) = if high == top {
                (BASE - 1, middle + top)
            } else {
                let head = high * BASE + middle;
                (head / top, head % top)
            };
            while residue < BASE && trial * next > residue * BASE + low {
                trial -= 1;
                residue += top;
            }
            // The estimate and the normalized digits are single limbs. The
            // incoming product borrow is at most the trial digit, which fits
            // even after subtracting the low product limb from the dividend.
            let trial = trial as u64;
            let mut borrow = 0;
            for (slot, &digit) in u.limbs[j..j + n].iter_mut().zip(&v.limbs) {
                let (low, high) = trial.carrying_mul_add(digit, borrow, 0);
                let (difference, underflow) = slot.overflowing_sub(low);
                *slot = difference;
                borrow = high + u64::from(underflow);
            }
            let (difference, underflow) = u.limbs[j + n].overflowing_sub(borrow);
            u.limbs[j + n] = difference;
            if underflow {
                let mut carry = false;
                for (slot, &digit) in u.limbs[j..j + n].iter_mut().zip(&v.limbs) {
                    (*slot, carry) = slot.carrying_add(digit, carry);
                }
                u.limbs[j + n] = difference.wrapping_add(u64::from(carry));
            }
            *out = trial - u64::from(underflow);
        }
        u.limbs.truncate(n);
        u.shr_assign(shift);
        (Self::from_limbs(quotient), u)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn natural(value: u64) -> Natural {
        Natural::from_u128(value.into())
    }

    #[test]
    fn normalized_projection_division_matches_the_original_exact_division() {
        let mut state = 0xffab_1d4e_165a_ed0b_u64;
        let mut many_limbs = |count: usize| {
            Natural::from_limbs(
                (0..count)
                    .map(|_| {
                        state ^= state << 13;
                        state ^= state >> 7;
                        state ^= state << 17;
                        state
                    })
                    .collect(),
            )
        };
        for trial in 0..256 {
            let n = 1 + (trial * 37) % 194;
            let d = 1 + (trial * 73) % 130;
            let numerator = many_limbs(n);
            let denominator = many_limbs(d);
            assert_eq!(
                numerator.projection_div_rem(&denominator),
                numerator.div_rem(&denominator)
            );
        }
        // Equal leading limb estimates, nearly exact divisions, and maximal
        // product borrows. Leading zero dividend limbs must not leak out.
        for denominator in [
            Natural::from_limbs(vec![u64::MAX; 3]),
            Natural::from_limbs(vec![1, 0, 1 << 63]),
            Natural::from_limbs(vec![u64::MAX, 1]),
        ] {
            let product = denominator.mul(&Natural::from_limbs(vec![u64::MAX; 3]));
            for numerator in [
                product.checked_sub(&natural(1)).unwrap(),
                product.clone(),
                product.add(&natural(1)),
            ] {
                assert_eq!(
                    numerator.projection_div_rem(&denominator),
                    numerator.div_rem(&denominator)
                );
            }
        }
    }

    #[test]
    fn every_small_tick_matches_an_independent_integer_floor_through_the_horizon() {
        let mut signs = [false; 2];
        for horizon in 1..=16 {
            for q in 2..=23 {
                for r in 1..q {
                    if natural(r).gcd(&natural(q)) != natural(1) {
                        continue;
                    }
                    let period = FramePeriod::new(1, natural(r), natural(q), horizon).unwrap();
                    if let Some(correction) = &period.correction {
                        signs[usize::from(correction.positive)] = true;
                    }
                    let (_, a, d) = period.components();
                    let mut previous_offset = 0;
                    for tick in 0..q {
                        let (rank, offset) = period
                            .phase(&FrameResidue {
                                numerator: natural(tick),
                                denominator: natural(q),
                            })
                            .unwrap();
                        assert_eq!(rank, FrameTick(natural(tick)));
                        assert!(previous_offset <= offset && offset < d);
                        previous_offset = offset;
                        for k in 0..=horizon {
                            assert_eq!(
                                (k * a + offset) / d,
                                (k * r + tick) / q,
                                "K={horizon}, r={r}, q={q}, tick={tick}, k={k}"
                            );
                        }
                    }
                }
            }
        }
        assert_eq!(signs, [true; 2]);
    }

    #[test]
    fn a_fractional_residue_crosses_on_the_equality_pass() {
        // floor(qy) keeps the crossing of y + k/3 at k=2, for y=3/5.
        let period = FramePeriod::new(1, natural(1), natural(3), 2).unwrap();
        let (_, offset) = period
            .phase(&FrameResidue {
                numerator: natural(3),
                denominator: natural(5),
            })
            .unwrap();
        let (_, a, d) = period.components();
        assert_eq!([0, 1, 2].map(|k| (k * a + offset) / d), [0, 0, 1]);
    }

    #[test]
    fn endpoint_difference_and_scale_use_more_than_the_elapsed_time_bound() {
        let a_den = natural(1).shl(4095).add(&natural(1));
        let b_den = a_den.add(&natural(1));
        let a = Fraction::bounded(false, natural(1), a_den).unwrap();
        let b = Fraction::bounded(false, b_den.checked_sub(&natural(1)).unwrap(), b_den).unwrap();
        assert!(a.to_rational().is_none() && b.to_rational().is_none());
        assert!(b.checked_sub(&a).is_none());
        let scale = FrameScale::new(191_999, i64::MAX.unsigned_abs(), u64::MAX - 58);
        let period = scale.period(&a, &b).unwrap();
        assert_eq!(period.ticks.bits(), 8254);
        let (first, a_residue) = scale.split(&a).unwrap();
        let (end, b_residue) = scale.split(&b).unwrap();
        assert_eq!(a_residue.denominator.bits(), 4160);
        assert_eq!(b_residue.denominator.bits(), 4160);
        let (whole, increment, denominator) = period.components();
        let (_, offset) = period.phase(&a_residue).unwrap();
        assert_eq!((first, end, whole), (0, 96_000, 95_999));
        for (k, expected) in [
            (0_u128, 0),
            (1, 96_000),
            (2, 191_999),
            (100, 9_599_950),
            (123_456_789, 11_851_790_015_606),
        ] {
            let observed = k * u128::from(whole)
                + (k * u128::from(increment) + u128::from(offset)) / u128::from(denominator);
            assert_eq!(observed, expected);
        }
    }
}
