//! Resolves validated written connections onto the complete preview hold list.

use std::collections::{HashMap, HashSet};

use librecompose_playback_plan::{Hold as PlannedHold, PerformedNote};
use librecompose_project_core::{FrettedTransition, NoteId, Project, TransitionKind};
use serde::Serialize;

use super::{CallError, Hold};
use crate::protocol::TransitionMark;

#[derive(Debug, PartialEq, Serialize)]
pub(super) struct Transition {
    pub(super) kind: TransitionMark,
    pub(super) to: usize,
}

pub(super) struct Endpoints<'a> {
    written: &'a [FrettedTransition],
    ids: HashSet<NoteId>,
}

impl<'a> Endpoints<'a> {
    pub(super) fn new(project: &'a Project) -> Result<Self, CallError> {
        let written: &[FrettedTransition] =
            project.score().map_or(&[], |score| score.transitions());
        if !written.is_empty() && !project.timeline().is_linear() {
            return Err(inconsistent());
        }
        let ids = written
            .iter()
            .flat_map(|edge| [edge.from(), edge.to()])
            .collect();
        Ok(Self { written, ids })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.written.is_empty()
    }

    pub(super) fn contains(&self, note: &PerformedNote) -> bool {
        note.segments
            .first()
            .is_some_and(|segment| self.ids.contains(&segment.id.note))
    }

    pub(super) fn apply(
        &self,
        notes: &[PerformedNote],
        planned: &[PlannedHold],
        holds: &mut [Hold],
    ) -> Result<(), CallError> {
        if self.is_empty() {
            return Ok(());
        }

        // Each endpoint has one occurrence in a linear score and must have
        // its own hold. A tied continuation never supplies an attack identity.
        let mut endpoints = HashMap::with_capacity(self.ids.len());
        for (index, hold) in planned.iter().enumerate() {
            let [contributor] = hold.contributors.as_slice() else {
                continue;
            };
            let note = notes.get(*contributor).ok_or_else(inconsistent)?;
            let first = note.segments.first().ok_or_else(inconsistent)?;
            let id = first.id.note;
            if self.ids.contains(&id)
                && (note.segments.len() != 1 || endpoints.insert(id, (index, note)).is_some())
            {
                return Err(inconsistent());
            }
        }

        let mut incoming = HashSet::with_capacity(self.written.len());
        for edge in self.written {
            let &(from, source) = endpoints.get(&edge.from()).ok_or_else(inconsistent)?;
            let &(to, target) = endpoints.get(&edge.to()).ok_or_else(inconsistent)?;
            // VoiceSlot identifies both the staff and the voice. Check the
            // exact performed join before comparing its rounded output frames.
            if from >= to
                || !incoming.insert(to)
                || source.part != target.part
                || source.voice != target.voice
                || source.end != target.start
            {
                return Err(inconsistent());
            }
            let [start, end] = holds
                .get_disjoint_mut([from, to])
                .map_err(|_| inconsistent())?;
            let direction = match edge.kind() {
                TransitionKind::ShiftSlide | TransitionKind::LegatoSlide => start.key != end.key,
                TransitionKind::HammerOn => start.key < end.key,
                TransitionKind::PullOff => start.key > end.key,
            };
            if !direction
                || start.end != end.start
                || start.transition.is_some()
                || start.dead
                || end.dead
                || start.has_expression()
                || end.has_expression()
            {
                return Err(inconsistent());
            }
            start.transition = Some(Transition {
                kind: edge.kind().into(),
                to,
            });
        }
        Ok(())
    }
}

fn inconsistent() -> CallError {
    CallError::new(
        "previewTransition",
        "The performance contains an inconsistent fretted transition.",
    )
}
