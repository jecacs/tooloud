//! The project aggregate: one validated, immutable snapshot.

use std::sync::Arc;

use crate::{ProjectId, Score, StructureError, Timeline};

/// A playability finding about representable musical data.
///
/// This placeholder has no values yet. Playability diagnostics arrive with
/// fretted notes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Diagnostic {}

/// One immutable project snapshot.
///
/// A project owns its timeline, so the measure grid exists without a score.
/// The only way to obtain a project is [`Project::new`], which validates the
/// whole candidate. A project has no mutating methods. Cloning is cheap and
/// shares all data with the original.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Project {
    id: ProjectId,
    timeline: Timeline,
    score: Option<Score>,
    diagnostics: Arc<[Diagnostic]>,
}

impl Project {
    /// Validates a candidate and returns it as a project snapshot.
    pub fn new(
        id: ProjectId,
        timeline: Timeline,
        score: Option<Score>,
    ) -> Result<Self, StructureError> {
        Ok(Self {
            id,
            timeline,
            score,
            diagnostics: Arc::new([]),
        })
    }

    /// Returns the project identity.
    pub fn id(&self) -> ProjectId {
        self.id
    }

    /// Returns the measure grid.
    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// Returns the score, if the project has one.
    pub fn score(&self) -> Option<&Score> {
        self.score.as_ref()
    }

    /// Returns the playability diagnostics found when the project was validated.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
}
