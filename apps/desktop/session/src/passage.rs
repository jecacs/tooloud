//! Compiles exact written-event gestures into one checked score edit.

mod selection;
mod transfer;
mod wire;

use std::collections::HashSet;

use librecompose_project_core::{
    Action, Command, Event, EventRef, FrettedArticulation, FrettedNote, Note, NoteContent,
    Playability, Project, Tie, VoiceSlot,
};

use crate::{MAX_TRANSFER_COMMANDS as MAX_COMMANDS, Names, Refusal, refuse, transitions};
use selection::{Selection, Targets};
pub(crate) use transfer::Capture;
use transfer::check_stop;
pub use wire::Passage;
use wire::Technique;

const MAX_BARS: usize = 16;
const MAX_NEW_IDS: usize = 1_024;
const MAX_CHORD_TONES: usize = 16;

pub(crate) enum Plan {
    Copy(Capture),
    Change(Action, Option<Capture>),
}

pub(crate) fn plan(
    project: &Project,
    names: &Names,
    active: VoiceSlot,
    passage: &Passage,
    clipboard: Option<&Capture>,
) -> Result<Plan, Refusal> {
    let targets = Targets {
        score: project
            .score()
            .ok_or_else(|| refuse("noScore", "Open a score to edit written beats."))?,
        grid: project.timeline().measures(),
        names,
        active,
    };
    let ties = targets.score.ties();
    let links = targets.score.transitions();
    let mut capture = None;
    let commands = match passage {
        Passage::Copy { range, .. } => {
            return Ok(Plan::Copy(Capture::read(
                &targets.selection(range)?,
                targets.score,
            )?));
        }
        Passage::Cut { range, .. } => {
            let selected = targets.selection(range)?;
            let commands = clear(&selected, active)?;
            let captured = Capture::read(&selected, targets.score)?;
            transitions::check_boundary(selected.events.iter(), links)?;
            capture = Some(captured);
            commands
        }
        Passage::Clear { range } => {
            let selected = targets.selection(range)?;
            let commands = clear(&selected, active)?;
            check_tie_boundary(selected.events.iter(), ties)?;
            transitions::check_boundary(selected.events.iter(), links)?;
            commands
        }
        Passage::Paste {
            at, range, replace, ..
        } => {
            let captured = clipboard.ok_or_else(|| {
                refuse("beatClipboardChanged", "Copy written beats before pasting.")
            })?;
            let (scope, start) = targets.caret(at)?;
            let range = range
                .as_ref()
                .map(|range| targets.selection(range))
                .transpose()?;
            captured.paste(&targets, project.timeline(), scope, start, range, *replace)?
        }
        Passage::Technique {
            range,
            technique,
            enabled,
        } => mark(&targets.selection(range)?, ties, *technique, *enabled)?,
    };
    Ok(Plan::Change(
        Action::Edit {
            commands,
            playability: Playability::Report,
        },
        capture,
    ))
}

fn clear(selected: &Selection<'_>, voice: VoiceSlot) -> Result<Vec<Command>, Refusal> {
    let sounding = selected.events.iter().filter(|event| !event.is_rest());
    let count = sounding.clone().count();
    if count == 0 {
        return Err(refuse(
            "beatNoChange",
            "These written beats are already rests.",
        ));
    }
    if count > MAX_COMMANDS / 2 {
        return Err(limit());
    }
    let mut commands = Vec::with_capacity(count * 2);
    for event in sounding {
        commands.push(delete(event));
        commands.push(Command::InsertRest {
            voice,
            position: event.position(),
            value: event.written_value(),
        });
    }
    Ok(commands)
}

fn delete(event: &Event) -> Command {
    Command::DeleteEvent {
        event: EventRef::Existing(event.id()),
    }
}

fn notes<'a>(events: impl IntoIterator<Item = &'a Event>) -> impl Iterator<Item = &'a Note> {
    events.into_iter().flat_map(|event| event.notes())
}

fn check_tie_boundary<'a>(
    events: impl IntoIterator<Item = &'a Event>,
    ties: &[Tie],
) -> Result<(), Refusal> {
    if !ties.is_empty() {
        let selected: HashSet<_> = notes(events).map(Note::id).collect();
        if ties
            .iter()
            .any(|tie| selected.contains(&tie.from()) != selected.contains(&tie.to()))
        {
            return Err(tie_boundary());
        }
    }
    Ok(())
}

fn tie_boundary() -> Refusal {
    refuse(
        "beatTieBoundary",
        "A tie crosses this passage boundary. Include both ends of the tie.",
    )
}

fn limit() -> Refusal {
    refuse(
        "beatPassageLimit",
        "Use at most 16 bars, 256 commands and 1024 new score items in one written passage.",
    )
}

fn mark(
    selected: &Selection<'_>,
    ties: &[Tie],
    technique: Technique,
    enabled: bool,
) -> Result<Vec<Command>, Refusal> {
    let no_tones = || {
        refuse(
            "beatNoChange",
            "Select at least one fretted tone to apply a mark.",
        )
    };
    let instrument = selected
        .scope
        .part
        .instrument()
        .fretted()
        .ok_or_else(no_tones)?;
    let mut has_tones = false;
    let mut should_enable = false;
    let mut changes = 0_usize;
    for tone in notes(selected.events) {
        let NoteContent::Fretted(note) = tone.content() else {
            return Err(no_tones());
        };
        check_stop(instrument, note)?;
        has_tones = true;
        let present = technique.present(note);
        should_enable |= !present;
        if present != enabled {
            changes = changes.checked_add(1).ok_or_else(limit)?;
        }
    }
    if !has_tones {
        return Err(no_tones());
    }
    if enabled != should_enable {
        return Err(refuse(
            "beatTechniqueState",
            "The marks in these beats do not match this toggle. Check the selection and try again.",
        ));
    }
    if changes > MAX_COMMANDS {
        return Err(limit());
    }
    let mut commands = Vec::with_capacity(changes);
    let mut dead = HashSet::new();
    for tone in notes(selected.events) {
        let NoteContent::Fretted(note) = tone.content() else {
            return Err(no_tones());
        };
        if technique.present(note) == enabled {
            continue;
        }
        if enabled
            && (note.let_ring()
                || note.palm_mute()
                || note.articulation().is_some()
                || note.vibrato().is_some()
                || note.bend().is_some())
        {
            return Err(refuse(
                "conflictingFrettedMarks",
                "Clear the existing mark from each affected tone before applying another.",
            ));
        }
        if enabled && technique == Technique::Dead {
            dead.insert(tone.id());
        }
        commands.push(technique.command(tone, enabled));
    }
    if !dead.is_empty()
        && ties
            .iter()
            .any(|tie| dead.contains(&tie.from()) || dead.contains(&tie.to()))
    {
        return Err(refuse(
            "deadTie",
            "Remove the tie before marking its tone as a dead note.",
        ));
    }
    Ok(commands)
}

impl Technique {
    fn articulation(self) -> Option<FrettedArticulation> {
        Some(match self {
            Self::SetLetRing | Self::SetPalmMute => return None,
            Self::Dead => FrettedArticulation::Dead,
            Self::Staccato => FrettedArticulation::Staccato,
            Self::Accent => FrettedArticulation::Accent,
            Self::HeavyAccent => FrettedArticulation::HeavyAccent,
            Self::Tenuto => FrettedArticulation::Tenuto,
        })
    }

    fn present(self, note: FrettedNote) -> bool {
        match self {
            Self::SetLetRing => note.let_ring(),
            Self::SetPalmMute => note.palm_mute(),
            _ => note.articulation() == self.articulation(),
        }
    }

    fn command(self, tone: &Note, enabled: bool) -> Command {
        let note = tone.id();
        match self.articulation() {
            Some(articulation) => Command::SetArticulation {
                note,
                articulation,
                enabled,
            },
            None if self == Self::SetLetRing => Command::SetLetRing { note, enabled },
            None => Command::SetPalmMute { note, enabled },
        }
    }
}

#[cfg(test)]
mod tests;
