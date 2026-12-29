//! GPIF transition declarations before the pinned reader resolves any links.

use super::super::{Source, SourceFormat, xml::Node};
use super::{
    Review,
    preflight::{Bar, Gpif, Note, STANDARD_TUNING},
    ties::Address,
    transitions::{Kind, Link, location},
    vibrato::{Container, Declaration as Vibrato},
};
use crate::import::build::IMPORTED_GUITAR_FRET_LIMIT;
use librecompose_project_core::Score;

const NAMES: [&str; 3] = ["Slide", "HopoOrigin", "HopoDestination"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Declaration {
    Absent,
    Shift,
    Legato,
    HopoOrigin,
    HopoDestination,
    Invalid,
}

impl Declaration {
    pub(super) fn read(note: &Node, properties: &Node) -> Self {
        let mut fields = properties.children.iter().filter(|field| {
            field
                .attribute("name")
                .is_some_and(|name| NAMES.contains(&name))
        });
        let Some(field) = fields.next() else {
            return Self::Absent;
        };
        let [child] = field.children.as_slice() else {
            return Self::Invalid;
        };
        if fields.next().is_some()
            || !plain(note)
            || !note.has_only_attribute("id")
            || !plain(properties)
            || properties.has_attributes()
            || !plain(field)
            || field.name != "Property"
            || !field.has_only_attribute("name")
            || child.has_attributes()
            || !child.children.is_empty()
            || child.has_marked_text()
        {
            return Self::Invalid;
        }
        match (field.attribute("name"), child.name.as_str(), child.text()) {
            (Some("Slide"), "Flags", "1") => Self::Shift,
            (Some("Slide"), "Flags", "2") => Self::Legato,
            (Some("HopoOrigin"), "Enable", "") => Self::HopoOrigin,
            (Some("HopoDestination"), "Enable", "") => Self::HopoDestination,
            _ => Self::Invalid,
        }
    }

    pub(super) fn is_exact(self) -> bool {
        !matches!(self, Self::Absent | Self::Invalid)
    }
}

fn plain(node: &Node) -> bool {
    node.text().is_empty() && !node.has_marked_text() && !node.has_normalized_attribute()
}

pub(super) fn declarations(node: &Node) -> usize {
    usize::from(NAMES.contains(&node.name.rsplit(':').next().unwrap_or_default()))
        + usize::from(
            node.attribute("name")
                .is_some_and(|name| NAMES.contains(&name)),
        )
        + NAMES
            .iter()
            .filter(|name| node.attribute(name).is_some() || node.has_qualified_attribute(name))
            .count()
        + node.children.iter().map(declarations).sum::<usize>()
}

pub(super) fn is_technique(code: &str) -> bool {
    matches!(code, "gpSlide" | "gpHammerOnPullOff")
}

pub(super) fn disclosures_match<'a>(program: u8, codes: impl Iterator<Item = &'a str>) -> bool {
    let mut program_notice = false;
    for code in codes {
        match code {
            "gpMidiProgram" if program == 25 && !program_notice => program_notice = true,
            "gpTrackLabel" | "gpKeyDisplay" | "gpTuningDisplay" | "gpTempoLabel"
            | "gpSoundLabel" => {}
            _ => return false,
        }
    }
    program_notice == (program == 25)
}

fn on_string(notes: &[Note], string: u8) -> Option<&Note> {
    notes
        .iter()
        .find(|note| note.physical_string(STANDARD_TUNING.len()) == Some(string))
}

pub(super) fn ordinary_track(
    container: Container,
    source: &Source,
    track: &Gpif,
    review: &Review,
) -> bool {
    container == Container::Zip
        && source.format == SourceFormat::Gp7
        && source.modern_gp_version().is_some()
        && track.ordinary_program
        && track.tuning == STANDARD_TUNING
        && track.capo == 0
        && !track.checked_electric
        && !track.pickup
        && disclosures_match(
            track.program,
            review.warnings.iter().map(|issue| issue.code),
        )
}

pub(super) fn ordinary_quarter_bar(bar: &Bar) -> bool {
    bar.meter == [4, 4]
        && !bar.blank
        && !bar.minor
        && !bar.repeat_start
        && bar.repeat_count == 0
        && bar.second_voice.is_empty()
        && bar.beats.len() == 4
}

pub(super) fn links(
    container: Container,
    source: &Source,
    tracks: &[Gpif],
    review: &Review,
) -> Option<Vec<Link>> {
    let [track] = tracks else {
        return None;
    };
    if !ordinary_track(container, source, track, review)
        || !track.exact_transition_declarations
        || !review.losses.iter().all(|issue| is_technique(issue.code))
    {
        return None;
    }
    let mut links = Vec::new();
    for (bar_index, bar) in track.bars.iter().enumerate() {
        if !ordinary_quarter_bar(bar) {
            return None;
        }
        for (index, beat) in bar.beats.iter().enumerate() {
            if !beat.plain_quarter
                || !beat.simple_rhythm
                || !matches!(beat.vibrato, Vibrato::Absent)
            {
                return None;
            }
            let mut seen = [false; STANDARD_TUNING.len()];
            for note in &beat.notes {
                let string = note.physical_string(seen.len())?;
                if note.tie.is_present()
                    || note.mark.is_some()
                    || !matches!(note.vibrato, Vibrato::Absent)
                    || note.written.is_none()
                    || note.concert.is_none()
                    || note.fret > IMPORTED_GUITAR_FRET_LIMIT
                    || std::mem::replace(&mut seen[usize::from(string - 1)], true)
                {
                    return None;
                }
                let kind = match note.transition {
                    Declaration::Absent => continue,
                    Declaration::Invalid => return None,
                    Declaration::HopoDestination => {
                        let previous =
                            on_string(&bar.beats.get(index.checked_sub(1)?)?.notes, string)?;
                        if previous.transition != Declaration::HopoOrigin {
                            return None;
                        }
                        continue;
                    }
                    Declaration::Shift => Kind::ShiftSlide,
                    Declaration::Legato => Kind::LegatoSlide,
                    Declaration::HopoOrigin => {
                        let next = on_string(&bar.beats.get(index + 1)?.notes, string)?;
                        if next.transition != Declaration::HopoDestination {
                            return None;
                        }
                        if note.fret < next.fret {
                            Kind::HammerOn
                        } else {
                            Kind::PullOff
                        }
                    }
                };
                let next = on_string(&bar.beats.get(index + 1)?.notes, string)?;
                if !kind.permits(note.fret, next.fret) || links.len() == Score::MAX_TRANSITIONS {
                    return None;
                }
                links.push(Link {
                    from: Address::new(location(bar_index, index + 1), string),
                    to: Address::new(location(bar_index, index + 2), string),
                    kind,
                });
            }
        }
    }
    links.sort_unstable_by_key(|link| link.from);
    (!links.is_empty()).then_some(links)
}
