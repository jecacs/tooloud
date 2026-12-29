//! Plans one checked change to a local fretted ensemble.

use librecompose_project_core::{
    Action as CoreAction, Command, Part, Playability, Project, StaffId, VoiceNumber, VoiceSlot,
};

use crate::{
    Action, Names, PartDirection, Refusal,
    measures::{MAX_FRETTED_PARTS, supports_fretted_part},
    refuse, scores, ties,
};

pub(crate) fn is_request(action: &Action) -> bool {
    matches!(
        action,
        Action::AddGuitar { .. }
            | Action::MovePart { .. }
            | Action::DeletePart { .. }
            | Action::AddVoice { .. }
    )
}

pub(crate) fn plan(
    project: &Project,
    names: &Names,
    staff: StaffId,
    action: &Action,
) -> Result<CoreAction, Refusal> {
    let parts = project.score().map_or(&[][..], |score| score.parts());
    if parts.is_empty()
        || parts.len() > MAX_FRETTED_PARTS
        || !parts.iter().all(supports_fretted_part)
        || !project.media().sources().is_empty()
        || !project.media().tracks().is_empty()
        || !ties::linear(project.timeline())
    {
        return Err(refuse(
            "unsupportedGuitarStructure",
            "Track and voice editing requires a score in written performance order with up to eight supported guitar or bass tracks and no audio tracks.",
        ));
    }
    let command = match action {
        Action::AddGuitar { part, preset } => {
            target(parts, names, staff, part)?;
            if parts.len() == MAX_FRETTED_PARTS {
                return Err(refuse(
                    "guitarPartLimit",
                    "This score already has eight tracks.",
                ));
            }
            let instrument = scores::fretted_instrument(*preset).map_err(|_| {
                refuse(
                    "unsupportedGuitarStructure",
                    "This instrument preset is unavailable.",
                )
            })?;
            Command::AddPart {
                instrument,
                staves: 1,
                voices_per_staff: 1,
            }
        }
        Action::MovePart { part, direction } => {
            let at = target(parts, names, staff, part)?;
            let before = match direction {
                PartDirection::Up if at > 0 => Some(parts[at - 1].id()),
                PartDirection::Down if at + 1 < parts.len() => parts.get(at + 2).map(Part::id),
                _ => {
                    return Err(refuse(
                        "partOrderBoundary",
                        "There is no neighboring track in that direction.",
                    ));
                }
            };
            Command::MovePart {
                part: parts[at].id(),
                before,
            }
        }
        Action::DeletePart { part, confirmed } => {
            let at = target(parts, names, staff, part)?;
            if !confirmed {
                return Err(refuse(
                    "deletePartConfirmationRequired",
                    "Confirm deletion of the active track and its music.",
                ));
            }
            if parts.len() == 1 {
                return Err(refuse(
                    "lastGuitarPart",
                    "Keep at least one track in the score.",
                ));
            }
            Command::DeletePart {
                part: parts[at].id(),
            }
        }
        Action::AddVoice { staff: name, voice } => {
            if names.staves.find(name) != Some(staff) {
                return Err(invalid_target());
            }
            let voice = VoiceNumber::new(*voice)
                .ok()
                .filter(|number| (2..=4).contains(&number.get()))
                .ok_or_else(|| refuse("invalidVoiceSlot", "Choose voice 2, 3 or 4."))?;
            if project
                .score()
                .and_then(|score| score.voice(VoiceSlot::new(staff, voice)))
                .is_some()
            {
                return Err(refuse(
                    "voiceSlotOccupied",
                    "That voice already exists on the active staff.",
                ));
            }
            Command::AddVoice { staff, voice }
        }
        _ => unreachable!("structure is a separate action"),
    };
    Ok(CoreAction::Edit {
        commands: vec![command],
        playability: Playability::Report,
    })
}

fn target(parts: &[Part], names: &Names, staff: StaffId, name: &str) -> Result<usize, Refusal> {
    let part = names.parts.find(name).ok_or_else(invalid_target)?;
    parts
        .iter()
        .position(|own| own.id() == part && own.staves()[0].id() == staff)
        .ok_or_else(invalid_target)
}

fn invalid_target() -> Refusal {
    refuse(
        "invalidStructureTarget",
        "Select the active track and staff before editing its structure.",
    )
}
