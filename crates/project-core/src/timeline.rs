//! The project timeline and its ordered measure grid.
//!
//! The project owns the timeline, so the grid exists even when the project has
//! no score, for example in an audio-only project. The timeline is the future
//! home of the tempo map. M0.1 uses one measure grid shared by every part.

use std::collections::HashSet;
use std::sync::Arc;

use crate::{MeasureId, OrdinaryLength, StructureError};

/// One measure of the grid, identified independently of its index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Measure {
    id: MeasureId,
    actual_length: OrdinaryLength,
}

impl Measure {
    /// Creates a measure with its actual length in quarter notes.
    ///
    /// The actual length is what the measure holds, for example 4 for a full
    /// 4/4 measure and 1 for a one-beat pickup. Events are validated against it.
    pub fn new(id: MeasureId, actual_length: OrdinaryLength) -> Self {
        Self { id, actual_length }
    }

    /// Returns the stable identity of this measure.
    pub fn id(&self) -> MeasureId {
        self.id
    }

    /// Returns the length this measure actually holds, in quarter notes.
    pub fn actual_length(&self) -> OrdinaryLength {
        self.actual_length
    }
}

/// The ordered measure grid of a project.
///
/// The order of the measures is the written order. Cloning a timeline is cheap:
/// the measures are shared, never copied.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Timeline {
    measures: Arc<[Measure]>,
}

impl Timeline {
    /// Creates a timeline from measures in written order.
    ///
    /// Rejects an empty grid with [`StructureError::EmptyTimeline`] and a
    /// repeated identity with [`StructureError::DuplicateMeasure`].
    pub fn new(measures: impl IntoIterator<Item = Measure>) -> Result<Self, StructureError> {
        let measures: Arc<[Measure]> = measures.into_iter().collect();
        if measures.is_empty() {
            return Err(StructureError::EmptyTimeline);
        }
        let mut seen = HashSet::with_capacity(measures.len());
        for measure in measures.iter() {
            if !seen.insert(measure.id) {
                return Err(StructureError::DuplicateMeasure(measure.id));
            }
        }
        Ok(Self { measures })
    }

    /// Returns the measures in written order.
    pub fn measures(&self) -> &[Measure] {
        &self.measures
    }

    /// Finds a measure by identity.
    pub fn measure(&self, id: MeasureId) -> Option<&Measure> {
        self.measures.iter().find(|measure| measure.id == id)
    }
}
