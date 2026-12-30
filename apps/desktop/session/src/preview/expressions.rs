//! Resolves authored expressions onto the first segment of each performed attack.

use std::collections::HashMap;

use librecompose_playback_plan::{MAX_INPUT_ENTRIES, PerformedNote};
use librecompose_project_core::{
    FrettedArticulation, InstrumentAssignment, NoteContent, NoteId, PartId, Project,
};

use super::{Bend, CallError, MAX_PARTS, Vibrato, limit, timing};

#[derive(Clone, Copy, Default)]
pub(super) struct Expression {
    pub(super) note: Option<Vibrato>,
    pub(super) bar: Option<Vibrato>,
    pub(super) bend: Option<Bend>,
    pub(super) technique: Option<FrettedArticulation>,
}

impl Expression {
    pub(super) fn is_plain(self) -> bool {
        self.note.is_none() && self.bar.is_none() && self.bend.is_none() && self.technique.is_none()
    }
}

type WrittenExpressions = HashMap<NoteId, Expression>;

pub(super) fn inputs(project: &Project) -> Result<(Vec<PartId>, WrittenExpressions), CallError> {
    let mut parts = Vec::new();
    let mut expressions = HashMap::new();
    let mut written = 0;
    for part in project.score().into_iter().flat_map(|score| score.parts()) {
        let events = part
            .staves()
            .iter()
            .flat_map(|staff| staff.voices())
            .flat_map(|voice| voice.events());
        for event in events {
            written += event.notes().len();
            if written > MAX_INPUT_ENTRIES {
                return Err(limit("65,536 written notes"));
            }
            if event.is_rest()
                || project
                    .timeline()
                    .occurrences_of(event.position().measure())
                    .len()
                    == 0
            {
                continue;
            }
            if matches!(part.instrument(), InstrumentAssignment::Percussion(_)) {
                return Err(CallError::new(
                    "previewPercussion",
                    "MIDI preview cannot play unpitched percussion.",
                ));
            }
            if parts.last() != Some(&part.id()) {
                parts.push(part.id());
                if parts.len() > MAX_PARTS {
                    return Err(limit("32 sounding parts"));
                }
            }
            let bar = event.tremolo_bar_vibrato().map(Vibrato::from);
            for tone in event.notes() {
                if let NoteContent::Fretted(fretted) = tone.content()
                    && fretted.articulation() != Some(FrettedArticulation::Dead)
                {
                    let expression = Expression {
                        note: fretted.vibrato().map(Vibrato::from),
                        bar,
                        bend: fretted.bend().map(Bend::from),
                        technique: fretted
                            .articulation()
                            .filter(|kind| kind.requires_playable_stop()),
                    };
                    if !expression.is_plain() {
                        expressions.insert(tone.id(), expression);
                    }
                }
            }
        }
    }
    Ok((parts, expressions))
}

/// In performed order, including distinct instances of a repeated note.
/// The common plain path borrows the compiler's existing holds.
pub(super) fn performed(
    notes: &[PerformedNote],
    expressions: &WrittenExpressions,
) -> Result<Option<Vec<Expression>>, CallError> {
    if expressions.is_empty() {
        return Ok(None);
    }
    let mut expressed = false;
    let gestures = notes
        .iter()
        .map(|note| {
            let first = note.segments.first().ok_or_else(timing)?;
            let gesture = expressions.get(&first.id.note).copied().unwrap_or_default();
            expressed |= !gesture.is_plain();
            Ok(gesture)
        })
        .collect::<Result<_, CallError>>()?;
    Ok(expressed.then_some(gestures))
}
