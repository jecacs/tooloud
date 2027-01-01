//! Plans a checked tuning or full-capo change on the active guitar.

use std::collections::HashMap;

use librecompose_project_core::{
    Action as CoreAction, Alteration, Capo, Command, CommandError, Diagnostic, Fingering, Fret,
    FrettedInstrument, MeasurePosition, Note, NoteContent, NoteId, Part, Playability, Project,
    Request, RetuneChoice, RetunePolicy, SpelledPitch, StaffId, StringNumber, Transposition,
    Tuning,
};

use librecompose_project_io::{Error, check_electric_retune_candidate};

use crate::{
    Action, Document, Edit, MAX_RETUNE_CHOICES, Names, Pitch, Refusal, RetuneNoteChoice,
    RetunePreserve, RetuneStringChoice, Stop, TuningPitch, measures::supports_guitar_part,
    project::EditAcceptance, refusal::harmonic_key_changed, refuse, scores,
};

pub(crate) const ELECTRIC_HIGHEST_FRET: Fret = Fret::new(24);
const LEGACY_HIGHEST_FRET: Fret = Fret::new(22);
const MAX_STRINGS: usize = 9;
// Leave 24 stopped semitones plus an octave for the written pitch.
const HIGHEST_OPEN_MIDI: u8 = 91;

pub(crate) fn is_request(action: &Action) -> bool {
    matches!(action, Action::Edit { edits } if matches!(edits.as_slice(), [edit] if edit.is_setup()))
}

enum Setup<'a> {
    Tuning(&'a [TuningPitch]),
    Capo(u8),
}

pub(crate) fn plan(
    project: &Project,
    names: &mut Names,
    staff: StaffId,
    edit: &Edit,
) -> Result<CoreAction, Refusal> {
    let (name, setup, preserve, choices) = match edit {
        Edit::RetuneElectric(edit) => (
            &edit.part,
            Setup::Tuning(&edit.tuning),
            edit.preserve,
            edit.choices.as_slice(),
        ),
        Edit::SetCapo(edit) => (
            &edit.part,
            Setup::Capo(edit.capo),
            edit.preserve,
            edit.choices.as_slice(),
        ),
        _ => unreachable!("setup is a separate edit"),
    };
    let part = names
        .parts
        .find(name)
        .and_then(|id| project.score()?.part(id))
        .filter(|part| part.staves().iter().any(|own| own.id() == staff))
        .ok_or_else(|| refuse("invalidRetunePart", "Select the active guitar track."))?;
    let old = part
        .instrument()
        .fretted()
        .filter(|guitar| match setup {
            Setup::Capo(_) => supports_guitar_part(part),
            Setup::Tuning(_) => supported_electric(guitar),
        })
        .ok_or_else(|| {
            refuse(
                "unsupportedRetuneInstrument",
                "This track does not have a supported guitar setup for this change.",
            )
        })?;
    let target = match setup {
        Setup::Capo(fret) => capo_target(old, fret)?,
        Setup::Tuning(tuning) => tuning_target(old, tuning)?,
    };
    if target.tuning().open_strings().iter().any(|pitch| {
        pitch.midi() > HIGHEST_OPEN_MIDI
            || matches!(
                pitch.alteration(),
                Alteration::DoubleFlat | Alteration::DoubleSharp
            )
    }) {
        return Err(invalid_open_pitch());
    }

    let policy = match preserve {
        RetunePreserve::Frets if choices.is_empty() => RetunePolicy::PreserveFrets {
            fallback_key: scores::no_sharps_or_flats(),
        },
        RetunePreserve::Frets => return Err(invalid_choice()),
        RetunePreserve::Pitches if *old == target => {
            if !choices.is_empty() {
                return Err(invalid_choice());
            }
            RetunePolicy::PreservePitches {
                choices: Vec::new(),
            }
        }
        RetunePreserve::Pitches => RetunePolicy::PreservePitches {
            choices: pitch_choices(project, names, part, old, &target, choices)?,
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

fn supported_electric(guitar: &FrettedInstrument) -> bool {
    guitar.is_electric_guitar()
        && guitar.transposition() == Transposition::OCTAVE_DOWN
        && matches!(
            guitar.highest_fret(),
            LEGACY_HIGHEST_FRET | ELECTRIC_HIGHEST_FRET
        )
        && (6..=MAX_STRINGS).contains(&guitar.tuning().open_strings().len())
}

fn capo_target(old: &FrettedInstrument, fret: u8) -> Result<FrettedInstrument, Refusal> {
    let build = if old.is_electric_guitar() {
        FrettedInstrument::electric_guitar
    } else {
        FrettedInstrument::new
    };
    build(
        old.tuning().clone(),
        old.highest_fret(),
        Capo::at_fret(fret),
        old.transposition(),
    )
    .map_err(|_| {
        refuse(
            "invalidCapo",
            "Choose a capo fret from zero through the highest physical fret.",
        )
    })
}

fn tuning_target(
    old: &FrettedInstrument,
    pitches: &[TuningPitch],
) -> Result<FrettedInstrument, Refusal> {
    if old.tuning().open_strings().len() != pitches.len() {
        return Err(refuse(
            "invalidRetuneTuning",
            "Enter one open pitch per existing string.",
        ));
    }
    let open = pitches
        .iter()
        .map(|entry| {
            Pitch {
                step: entry.step,
                alteration: entry.alteration,
                octave: entry.octave,
            }
            .spelled()
            .ok_or_else(invalid_open_pitch)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Tuning::new(open)
        .and_then(|tuning| {
            let neck = if old.capo() != Capo::NONE && &tuning == old.tuning() {
                old.highest_fret()
            } else {
                ELECTRIC_HIGHEST_FRET
            };
            FrettedInstrument::electric_guitar(tuning, neck, old.capo(), old.transposition())
        })
        .map_err(|_| {
            refuse(
                "invalidRetuneTuning",
                "These open pitches do not fit this guitar.",
            )
        })
}

fn invalid_open_pitch() -> Refusal {
    refuse(
        "invalidRetunePitch",
        "Use an open pitch from C−1 through G6 with at most one sharp or flat.",
    )
}

pub(crate) fn submit(
    editor: &mut Document,
    request: Request,
) -> Result<Option<EditAcceptance>, Error> {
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
        return Ok(Some(EditAcceptance::scratch(receipt)));
    }
    editor.submit_with_replay(request)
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
    choices: &[RetuneStringChoice],
) -> Result<Vec<RetuneChoice>, Refusal> {
    let choices = choices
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
            let mut stops = target.fingerings_for(pitch.midi());
            if let Some(kind) = tone.articulation().filter(|kind| kind.is_harmonic()) {
                let current = old
                    .harmonic_projection(kind, pitch.midi(), tone.fingering())
                    .map_err(|_| unplayable())?;
                stops.retain(|stop| {
                    target
                        .harmonic_projection(kind, pitch.midi(), *stop)
                        .is_ok_and(|proposed| {
                            proposed.map(|harmonic| harmonic.key())
                                == current.map(|harmonic| harmonic.key())
                        })
                });
                if stops.is_empty() && chosen.is_none() {
                    return Err(harmonic_key_changed());
                }
            }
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
                    u16::from(open.midi())
                        + u16::from(old.capo().fret())
                        + u16::from(stop.fret().get())
                        != u16::from(pitch.midi())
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
