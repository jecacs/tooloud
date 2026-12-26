use std::collections::HashSet;

use librecompose_project_core::{
    Diagnostic, Event, GraceEvent, Note, Part, PartId, Project, Staff,
};

use crate::Error;

/// Checks the changed candidate of a strict electric guitar setup edit.
///
/// The core checks diagnostics about affected notes. A setup change also
/// requires any untouched notes on the retuned part to be playable, even
/// when their existing stops and pitches did not change.
pub fn check_electric_retune_candidate(project: &Project, part: PartId) -> Result<(), Error> {
    let part = project
        .score()
        .and_then(|score| score.part(part))
        .ok_or(Error::Invalid("electric retune part"))?;
    let unplayable: HashSet<_> = project
        .diagnostics()
        .iter()
        .flat_map(Diagnostic::notes)
        .collect();
    if !unplayable.is_empty() && part_notes(part).any(|note| unplayable.contains(&note.id())) {
        return Err(Error::Invalid("unplayable electric retune"));
    }
    Ok(())
}

pub(crate) fn part_notes(part: &Part) -> impl Iterator<Item = &Note> {
    part.staves()
        .iter()
        .flat_map(Staff::voices)
        .flat_map(|voice| {
            voice
                .events()
                .iter()
                .flat_map(Event::notes)
                .chain(voice.grace_events().iter().flat_map(GraceEvent::notes))
        })
}
