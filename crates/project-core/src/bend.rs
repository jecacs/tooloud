//! A checked, written curve owned by one stopped fretted tone.

use crate::ValueError;

/// Two to four bend points over one performed note.
///
/// Each pair is a time in percent and a height in 50-cent steps. Segments
/// interpolate linearly in cents in the order written.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FrettedBend {
    points: [[u8; 2]; 4],
    len: u8,
}

impl FrettedBend {
    /// Validates and copies the curve in its written order. Time must increase
    /// strictly from 0 to 100. Heights range from 0 to 12, with at least one
    /// positive point.
    pub fn new(points: &[[u8; 2]]) -> Result<Self, ValueError> {
        let len = points.len();
        if !(2..=4).contains(&len)
            || points[0][0] != 0
            || points[len - 1][0] != 100
            || points.windows(2).any(|pair| pair[0][0] >= pair[1][0])
            || points.iter().any(|point| point[1] > 12)
            || points.iter().all(|point| point[1] == 0)
        {
            return Err(ValueError::InvalidFrettedBend);
        }
        let mut stored = [[0; 2]; 4];
        stored[..len].copy_from_slice(points);
        Ok(Self {
            points: stored,
            len: len as u8,
        })
    }

    /// Returns the exact time and height of every authored point.
    pub fn points(&self) -> &[[u8; 2]] {
        &self.points[..usize::from(self.len)]
    }

    pub(crate) fn fits_midi(&self, pitch: u8) -> bool {
        let base = 2 * u16::from(pitch);
        self.points()
            .iter()
            .all(|point| base + u16::from(point[1]) <= 2 * 127)
    }
}
