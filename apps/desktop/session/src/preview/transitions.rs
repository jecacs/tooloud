//! Resolves validated written connections onto the complete preview hold list.

use std::collections::{HashMap, HashSet};

use librecompose_playback_plan::PerformedNote;
use librecompose_project_core::{
    FrettedTransition, MeasureId, NoteId, Project, Timeline, TransitionKind,
};
use serde::Serialize;

use super::CallError;
use super::holds::Projected;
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

struct Visits<'a> {
    measure: MeasureId,
    holds: Vec<(usize, &'a PerformedNote)>,
}

impl<'a> Endpoints<'a> {
    pub(super) fn new(project: &'a Project, verified_repeats: bool) -> Result<Self, CallError> {
        let written: &[FrettedTransition] =
            project.score().map_or(&[], |score| score.transitions());
        if !written.is_empty() && !verified_repeats && !project.timeline().is_linear() {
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
        timeline: &Timeline,
        notes: &[PerformedNote],
        holds: &mut [Projected],
    ) -> Result<(), CallError> {
        if self.is_empty() {
            return Ok(());
        }

        // Each visit to a written endpoint needs its own hold. In performed
        // order the visits to that measure are numbered 1, 2, and so on.
        let mut endpoints = HashMap::with_capacity(self.ids.len());
        for (index, placed) in holds.iter().enumerate() {
            let Some(contributor) = placed.contributor else {
                continue;
            };
            let note = notes.get(contributor).ok_or_else(inconsistent)?;
            let first = note.segments.first().ok_or_else(inconsistent)?;
            if !self.ids.contains(&first.id.note) {
                continue;
            }
            let occurrence = first.id.occurrence;
            let visits = endpoints.entry(first.id.note).or_insert_with(|| Visits {
                measure: occurrence.measure(),
                holds: Vec::new(),
            });
            if note.segments.len() != 1
                || visits.measure != occurrence.measure()
                || occurrence.pass() as usize != visits.holds.len() + 1
            {
                return Err(inconsistent());
            }
            visits.holds.push((index, note));
        }

        let mut incoming = HashSet::with_capacity(self.written.len());
        for edge in self.written {
            let source = endpoints.get(&edge.from()).ok_or_else(inconsistent)?;
            let target = endpoints.get(&edge.to()).ok_or_else(inconsistent)?;
            let passes = source.holds.len();
            if passes != target.holds.len()
                || passes != timeline.occurrences_of(source.measure).len()
                || passes != timeline.occurrences_of(target.measure).len()
            {
                return Err(inconsistent());
            }
            for (&(from, source), &(to, target)) in source.holds.iter().zip(&target.holds) {
                // VoiceSlot identifies both the staff and the voice. Check the
                // exact performed join before comparing its rounded frames.
                if from >= to
                    || !incoming.insert(to)
                    || source.part != target.part
                    || source.voice != target.voice
                    || source.end != target.start
                {
                    return Err(inconsistent());
                }
                let [from_hold, to_hold] = holds
                    .get_disjoint_mut([from, to])
                    .map_err(|_| inconsistent())?;
                if from_hold.technique || to_hold.technique {
                    return Err(inconsistent());
                }
                let (start, end) = (&mut from_hold.hold, &to_hold.hold);
                let direction = match edge.kind() {
                    TransitionKind::ShiftSlide | TransitionKind::LegatoSlide => {
                        start.key != end.key
                    }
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
