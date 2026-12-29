//! Exact quarter-note grids and bounded output shared by the score writers.

use librecompose_project_core::Rational;

use super::model::{Issue, Location};

pub(super) const MAX_BYTES: usize = 16 * 1024 * 1024;

/// Tracks the minimum common resolution incrementally without rounding any
/// coordinate or constructing a product larger than the format can hold.
pub(super) struct ExactGrid {
    minimum: u32,
    max: u32,
}

impl ExactGrid {
    pub(super) fn new(max: u32) -> Self {
        debug_assert!(max > 0);
        Self { minimum: 1, max }
    }

    pub(super) fn include(&mut self, quarters: Rational, location: Location) -> Result<(), Issue> {
        if quarters.numerator() < 0 {
            return Err(timing_issue(location));
        }
        let minimum = least_common_multiple(u64::from(self.minimum), quarters.denominator())
            .filter(|minimum| *minimum <= u64::from(self.max))
            .ok_or_else(|| timing_issue(location))?;
        self.minimum = u32::try_from(minimum).map_err(|_| timing_issue(location))?;
        Ok(())
    }

    pub(super) fn resolution(self, preferred: u32) -> u32 {
        if preferred == 0 {
            return self.minimum;
        }
        least_common_multiple(u64::from(self.minimum), u64::from(preferred))
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value <= self.max)
            .unwrap_or(self.minimum)
    }
}

/// Converts an already included coordinate to format units. Oversized values
/// or coordinates not exactly represented by this resolution fail closed.
pub(super) fn units(quarters: Rational, resolution: u32, location: Location) -> Result<u64, Issue> {
    let count = u64::from(resolution);
    let denominator = quarters.denominator();
    if count == 0 || !count.is_multiple_of(denominator) {
        return Err(timing_issue(location));
    }
    u64::try_from(quarters.numerator())
        .ok()
        .and_then(|numerator| numerator.checked_mul(count / denominator))
        .ok_or_else(|| timing_issue(location))
}

fn least_common_multiple(left: u64, right: u64) -> Option<u64> {
    let (mut a, mut b) = (left, right);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    (left / a).checked_mul(right)
}

fn timing_issue(location: Location) -> Issue {
    Issue::new(
        "exactTiming",
        "This timing does not fit the exact grid of the selected format.",
        location,
    )
}

pub(super) struct ByteSink {
    bytes: Vec<u8>,
    limit: usize,
}

impl ByteSink {
    pub(super) fn new() -> Self {
        Self {
            bytes: Vec::new(),
            limit: MAX_BYTES,
        }
    }

    #[cfg(test)]
    pub(super) fn with_limit(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit: limit.min(MAX_BYTES),
        }
    }

    pub(super) fn extend(&mut self, bytes: &[u8]) -> Result<(), Issue> {
        let needed = self
            .len()
            .checked_add(bytes.len())
            .filter(|size| *size <= self.limit)
            .ok_or_else(byte_limit_issue)?;
        let capacity = self.bytes.capacity();
        if needed > capacity {
            let new_capacity = capacity
                .saturating_mul(2)
                .max(64)
                .max(needed)
                .min(self.limit);
            self.bytes
                .try_reserve_exact(new_capacity - self.len())
                .map_err(|_| byte_limit_issue())?;
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    pub(super) fn len(&self) -> usize {
        self.bytes.len()
    }

    pub(super) fn as_slice(&self) -> &[u8] {
        &self.bytes
    }

    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

fn byte_limit_issue() -> Issue {
    Issue::new(
        "outputSize",
        "The export cannot fit in the 16 MiB output budget.",
        Location::default(),
    )
}
