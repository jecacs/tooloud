use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use crate::{Dependency, LocalOffset, MeasurePosition, Project, Staff, StaffId, VoiceSlot};

/// Where a written change can be inspected after Undo or Redo.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum HistoryPoint {
    /// One end of a changed tie. Either visible end can explain the change.
    Tie(VoiceSlot, MeasurePosition),
    /// A mark scoped to a specific voice.
    Voice(VoiceSlot, MeasurePosition),
    /// A mark that applies to a whole staff.
    Staff(StaffId, MeasurePosition),
    /// A written mark shared by all staves.
    Timeline(MeasurePosition),
}

pub(super) fn points(
    before: &Project,
    after: &Project,
    writes: &[Dependency],
) -> Vec<HistoryPoint> {
    let mut points = Vec::new();
    if writes
        .iter()
        .any(|write| matches!(write, Dependency::Tie { .. }))
    {
        for (project, other) in [(after, before), (before, after)] {
            let present = other
                .score()
                .into_iter()
                .flat_map(|score| score.ties())
                .copied()
                .collect::<HashSet<_>>();
            let changed = project
                .score()
                .into_iter()
                .flat_map(|score| score.ties())
                .filter(|tie| !present.contains(tie))
                .flat_map(|tie| [tie.from(), tie.to()])
                .collect::<HashSet<_>>();
            if !changed.is_empty() {
                points.extend(
                    project
                        .describe_notes()
                        .filter(|note| changed.contains(&note.note))
                        .map(|note| HistoryPoint::Tie(note.voice, note.position)),
                );
            }
        }
    }

    let marked: HashSet<_> = writes
        .iter()
        .filter_map(|write| match write {
            Dependency::StaffMarkings(staff) => Some(*staff),
            _ => None,
        })
        .collect();
    if !marked.is_empty() {
        for (project, other) in [(after, before), (before, after)] {
            let other_staves: HashMap<_, _> = staves(other)
                .filter(|staff| marked.contains(&staff.id()))
                .map(|staff| (staff.id(), staff))
                .collect();
            for staff in staves(project).filter(|staff| marked.contains(&staff.id())) {
                let id = staff.id();
                let other = other_staves.get(&id).copied();
                points.extend(
                    different(staff.clefs(), other.map_or(&[], Staff::clefs), |mark| {
                        mark.position()
                    })
                    .map(|mark| HistoryPoint::Staff(id, mark.position())),
                );
                points.extend(
                    different(
                        staff.key_changes(),
                        other.map_or(&[], Staff::key_changes),
                        |mark| mark.measure(),
                    )
                    .map(|mark| {
                        HistoryPoint::Staff(
                            id,
                            MeasurePosition::new(mark.measure(), LocalOffset::ZERO),
                        )
                    }),
                );
                points.extend(
                    different(
                        staff.dynamics(),
                        other.map_or(&[], Staff::dynamics),
                        |mark| (mark.position(), mark.voice_scope()),
                    )
                    .map(|mark| match mark.voice_scope() {
                        Some(voice) => {
                            HistoryPoint::Voice(VoiceSlot::new(id, voice), mark.position())
                        }
                        None => HistoryPoint::Staff(id, mark.position()),
                    }),
                );
            }
        }
    }

    let before = before.timeline();
    let after = after.timeline();
    if before.repeat_markers() != after.repeat_markers() {
        for (here, there) in [(after, before), (before, after)] {
            points.extend(
                different(here.repeat_markers(), there.repeat_markers(), |mark| {
                    mark.measure()
                })
                .map(|mark| {
                    HistoryPoint::Timeline(MeasurePosition::new(mark.measure(), LocalOffset::ZERO))
                }),
            );
        }
    }
    if before.written_tempos() != after.written_tempos() {
        for (here, there) in [(after, before), (before, after)] {
            points.extend(
                different(here.written_tempos(), there.written_tempos(), |mark| {
                    mark.position()
                })
                .map(|mark| HistoryPoint::Timeline(mark.position())),
            );
        }
    }
    let mut seen = HashSet::new();
    points.retain(|point| seen.insert(*point));
    points
}

fn staves(project: &Project) -> impl Iterator<Item = &Staff> {
    project
        .score()
        .into_iter()
        .flat_map(|score| score.parts())
        .flat_map(|part| part.staves())
}

fn different<'a, T: Eq, K: Eq + Hash>(
    source: &'a [T],
    other: &'a [T],
    key: impl Fn(&T) -> K,
) -> impl Iterator<Item = &'a T> {
    let old: HashMap<_, _> = other.iter().map(|value| (key(value), value)).collect();
    source
        .iter()
        .filter(move |value| old.get(&key(value)).copied() != Some(*value))
}
