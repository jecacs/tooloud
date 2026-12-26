//! Checks the desktop electric guitar setup against the active part.

use std::collections::HashMap;

use librecompose_project_core::{
    Action as CoreAction, Capo, Command, CommandError, Diagnostic, Fingering, Fret,
    FrettedInstrument, MeasurePosition, Note, NoteContent, NoteId, Part, Playability, Project,
    Receipt, Request, RetuneChoice, RetunePolicy, SpelledPitch, StaffId, StringNumber,
    Transposition, Tuning,
};

use librecompose_project_io::{Error, check_electric_retune_candidate};

use crate::{
    Action, Document, Edit, MAX_RETUNE_CHOICES, Names, Pitch, Refusal, RetuneElectricEdit,
    RetuneNoteChoice, RetunePreserve, Stop, refuse, scores,
};

pub(crate) const ELECTRIC_HIGHEST_FRET: Fret = Fret::new(24);
const LEGACY_HIGHEST_FRET: Fret = Fret::new(22);
const MAX_STRINGS: usize = 9;
// Leave 24 stopped semitones plus an octave for the written pitch.
const HIGHEST_OPEN_MIDI: u8 = 91;

pub(crate) fn is_request(action: &Action) -> bool {
    matches!(action, Action::Edit { edits } if matches!(edits.as_slice(), [Edit::RetuneElectric(_)]))
}

pub(crate) fn plan(
    project: &Project,
    names: &mut Names,
    staff: StaffId,
    edit: &RetuneElectricEdit,
) -> Result<CoreAction, Refusal> {
    let part = names
        .parts
        .find(&edit.part)
        .and_then(|id| project.score()?.part(id))
        .filter(|part| part.staves().iter().any(|own| own.id() == staff))
        .ok_or_else(|| {
            refuse(
                "invalidRetunePart",
                "Select the active electric guitar track.",
            )
        })?;
    let old = part
        .instrument()
        .fretted()
        .filter(|guitar| {
            guitar.is_electric_guitar()
                && guitar.capo() == Capo::NONE
                && guitar.transposition() == Transposition::OCTAVE_DOWN
                && matches!(
                    guitar.highest_fret(),
                    LEGACY_HIGHEST_FRET | ELECTRIC_HIGHEST_FRET
                )
                && (6..=MAX_STRINGS).contains(&guitar.tuning().open_strings().len())
        })
        .ok_or_else(|| {
            refuse(
                "unsupportedRetuneInstrument",
                "This track does not have a supported electric guitar setup.",
            )
        })?;
    if old.tuning().open_strings().len() != edit.tuning.len() {
        return Err(refuse(
            "invalidRetuneTuning",
            "Enter one open pitch per existing string.",
        ));
    }
    let open = edit
        .tuning
        .iter()
        .map(|entry| {
            Pitch {
                step: entry.step,
                alteration: entry.alteration,
                octave: entry.octave,
            }
            .spelled()
            .filter(|pitch| {
                entry.alteration.unsigned_abs() <= 1 && pitch.midi() <= HIGHEST_OPEN_MIDI
            })
            .ok_or_else(|| {
                refuse(
                    "invalidRetunePitch",
                    "Use an open pitch from C−1 through G6 with at most one sharp or flat.",
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let target = Tuning::new(open)
        .and_then(|tuning| {
            FrettedInstrument::electric_guitar(
                tuning,
                ELECTRIC_HIGHEST_FRET,
                old.capo(),
                old.transposition(),
            )
        })
        .map_err(|_| {
            refuse(
                "invalidRetuneTuning",
                "These open pitches do not fit this guitar.",
            )
        })?;

    let policy = match edit.preserve {
        RetunePreserve::Frets if edit.choices.is_empty() => RetunePolicy::PreserveFrets {
            fallback_key: scores::no_sharps_or_flats(),
        },
        RetunePreserve::Frets => return Err(invalid_choice()),
        RetunePreserve::Pitches if *old == target => {
            if !edit.choices.is_empty() {
                return Err(invalid_choice());
            }
            RetunePolicy::PreservePitches {
                choices: Vec::new(),
            }
        }
        RetunePreserve::Pitches => RetunePolicy::PreservePitches {
            choices: pitch_choices(project, names, part, old, &target, edit)?,
        },
    };

    Ok(CoreAction::Edit {
        commands: vec![Command::RetunePart {
            part: part.id(),
            instrument: target,
            policy,
        }],
        playability: Playability::Require,
    })
}

pub(crate) fn submit(editor: &mut Document, request: Request) -> Result<Option<Receipt>, Error> {
    if let (Document::Scratch(service), CoreAction::Edit { commands, .. }) =
        (&mut *editor, &request.action)
        && let [Command::RetunePart { part, .. }] = commands.as_slice()
    {
        let part = *part;
        let receipt = service
            .as_mut()
            .as_mut()
            .expect("scratch service")
            .submit_checked(request, |candidate| {
                check_electric_retune_candidate(candidate, part)
            })??;
        return Ok(Some(receipt));
    }
    editor.submit(request)
}

pub(crate) fn unplayable() -> Refusal {
    refuse(
        "unplayableRetune",
        "These pitches and fingerings cannot be played in the new tuning.",
    )
}

pub(crate) fn refusal(error: &CommandError) -> Refusal {
    match error {
        CommandError::Unplayable { diagnostics, .. }
            if diagnostics
                .iter()
                .any(|d| matches!(d, Diagnostic::StringConflict { .. })) =>
        {
            string_conflict()
        }
        CommandError::Unplayable { .. } => unplayable(),
        _ => crate::refusal(error),
    }
}

fn chords(part: &Part) -> impl Iterator<Item = (MeasurePosition, &[Note])> {
    part.staves()
        .iter()
        .flat_map(|staff| staff.voices())
        .flat_map(|voice| {
            voice
                .events()
                .iter()
                .map(|event| (event.position(), event.notes()))
                .chain(
                    voice
                        .grace_events()
                        .iter()
                        .map(|event| (event.position(), event.notes())),
                )
        })
}

struct Pending {
    id: NoteId,
    pitch: SpelledPitch,
    original: StringNumber,
    stops: Vec<Fingering>,
}

fn pitch_choices(
    project: &Project,
    names: &mut Names,
    part: &Part,
    old: &FrettedInstrument,
    target: &FrettedInstrument,
    edit: &RetuneElectricEdit,
) -> Result<Vec<RetuneChoice>, Refusal> {
    let choices = edit
        .choices
        .iter()
        .map(|choice| {
            Ok(RetuneChoice {
                note: names.notes.find(&choice.note).ok_or_else(invalid_choice)?,
                string: StringNumber::new(choice.string).map_err(|_| invalid_choice())?,
            })
        })
        .collect::<Result<Vec<_>, Refusal>>()?;
    let mut supplied: HashMap<_, _> = choices.iter().map(|own| (own.note, own.string)).collect();
    if supplied.len() != choices.len() {
        return Err(invalid_choice());
    }

    let mut needed = 0;
    let mut missing = Vec::new();
    for (position, notes) in chords(part) {
        let mut occupied = Vec::new();
        let mut undecided = Vec::new();
        for note in notes {
            let NoteContent::Fretted(tone) = note.content() else {
                return Err(no_playable_string());
            };
            let pitch = tone.sounding();
            let original = tone.fingering().string();
            let chosen = supplied.remove(&note.id());
            let stops = target.fingerings_for(pitch.midi());
            if stops.iter().any(|stop| stop.string() == original) {
                if chosen.is_some() {
                    return Err(invalid_choice());
                }
                occupy(&mut occupied, original)?;
                continue;
            }

            // Imported inconsistent stops do not produce core choices.
            let stop = tone.fingering();
            if old
                .tuning()
                .open_strings()
                .get(usize::from(original.get() - 1))
                .is_none_or(|open| {
                    u16::from(open.midi()) + u16::from(stop.fret().get()) != u16::from(pitch.midi())
                })
            {
                return Err(unplayable());
            }
            needed += 1;
            if needed > MAX_RETUNE_CHOICES {
                return Err(refuse(
                    "retuneChoiceLimit",
                    "More than 256 notes need new strings. Choose a different tuning.",
                ));
            }
            if let Some(string) = chosen {
                if !stops.iter().any(|stop| stop.string() == string) {
                    return Err(invalid_choice());
                }
                occupy(&mut occupied, string)?;
            } else {
                if stops.is_empty() {
                    return Err(no_playable_string());
                }
                undecided.push(Pending {
                    id: note.id(),
                    pitch,
                    original,
                    stops,
                });
            }
        }
        viable_stops(&mut undecided, &occupied)?;
        missing.extend(undecided.into_iter().map(|pending| (position, pending)));
    }

    if !supplied.is_empty() {
        return Err(invalid_choice());
    }
    if missing.is_empty() {
        return Ok(choices);
    }

    let bars: HashMap<_, _> = project
        .timeline()
        .measures()
        .iter()
        .enumerate()
        .map(|(index, measure)| (measure.id(), index + 1))
        .collect();
    let mut result = refuse(
        "retuneChoices",
        "Choose a new string for each of these notes to keep its pitch.",
    );
    result.retune_choices = missing
        .into_iter()
        .map(|(position, pending)| RetuneNoteChoice {
            note: names.notes.name(pending.id),
            bar: bars[&position.measure()],
            onset: position.offset().value().to_string(),
            string: pending.original.get(),
            pitch: pending.pitch.into(),
            stops: pending
                .stops
                .into_iter()
                .map(|stop| Stop {
                    string: stop.string().get(),
                    fret: stop.fret().get(),
                })
                .collect(),
        })
        .collect();
    Err(result)
}

fn viable_stops(pending: &mut [Pending], occupied: &[StringNumber]) -> Result<(), Refusal> {
    for tone in pending.iter_mut() {
        tone.stops.retain(|stop| !occupied.contains(&stop.string()));
        if tone.stops.is_empty() {
            return Err(string_conflict());
        }
    }
    if pending.len() < 2 {
        return Ok(());
    }
    if !can_assign(pending, None) {
        return Err(string_conflict());
    }
    for tone in 0..pending.len() {
        // Keep only stops that can be part of a complete chord fingering.
        pending[tone].stops = pending[tone]
            .stops
            .iter()
            .copied()
            .filter(|stop| can_assign(pending, Some((tone, stop.string()))))
            .collect();
    }
    Ok(())
}

fn can_assign(pending: &[Pending], held: Option<(usize, StringNumber)>) -> bool {
    if pending.len() > MAX_STRINGS {
        return false;
    }
    let mut matched = [None; MAX_STRINGS];
    let mut blocked = [false; MAX_STRINGS];
    let held_tone = held.map(|(tone, string)| {
        blocked[usize::from(string.get() - 1)] = true;
        tone
    });
    (0..pending.len()).all(|tone| {
        let mut visited = blocked;
        Some(tone) == held_tone || match_string(pending, tone, &mut matched, &mut visited)
    })
}

/// Finds a free string, moving one of the tentative matches if necessary.
/// Each search visits at most nine strings. These matches never enter the edit.
fn match_string(
    pending: &[Pending],
    tone: usize,
    matched: &mut [Option<usize>; MAX_STRINGS],
    visited: &mut [bool; MAX_STRINGS],
) -> bool {
    for stop in &pending[tone].stops {
        let string = usize::from(stop.string().get() - 1);
        if visited[string] {
            continue;
        }
        visited[string] = true;
        if matched[string].is_none_or(|other| match_string(pending, other, matched, visited)) {
            matched[string] = Some(tone);
            return true;
        }
    }
    false
}

fn occupy(occupied: &mut Vec<StringNumber>, string: StringNumber) -> Result<(), Refusal> {
    if occupied.contains(&string) {
        return Err(string_conflict());
    }
    occupied.push(string);
    Ok(())
}

fn invalid_choice() -> Refusal {
    refuse(
        "invalidRetuneChoice",
        "Choose one available string only for each note that needs a new string.",
    )
}

fn no_playable_string() -> Refusal {
    refuse(
        "noPlayableString",
        "A note has no playable string in the new tuning.",
    )
}

fn string_conflict() -> Refusal {
    refuse(
        "retuneStringConflict",
        "Two notes would need the same string at the same time.",
    )
}
