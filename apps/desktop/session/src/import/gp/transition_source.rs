//! GPIF transition declarations before the pinned reader resolves any links.

use super::super::{Location, Source, SourceFormat, xml::Node};
use super::{
    Review,
    preflight::{Bar, Gpif, Note, STANDARD_TUNING, declarations_named},
    ties::Address,
    transitions::{Kind, Link, location, next_quarter},
    vibrato::{Container, Declaration as Vibrato},
};
use crate::import::build::IMPORTED_GUITAR_FRET_LIMIT;
use librecompose_project_core::Score;

const NAMES: [&str; 3] = ["Slide", "HopoOrigin", "HopoDestination"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outgoing {
    Shift,
    Legato,
    Hopo,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Declaration {
    outgoing: Option<Outgoing>,
    hopo_destination: bool,
}

impl Declaration {
    pub(super) fn read(note: &Node, properties: &Node) -> Option<Self> {
        let mut fields = properties
            .children
            .iter()
            .filter(|field| {
                field
                    .attribute("name")
                    .is_some_and(|name| NAMES.contains(&name))
            })
            .peekable();
        if fields.peek().is_some()
            && (!plain(note)
                || !note.has_only_attribute("id")
                || !plain(properties)
                || properties.has_attributes())
        {
            return None;
        }
        let mut declaration = Self::default();
        for field in fields {
            let [child] = field.children.as_slice() else {
                return None;
            };
            if !plain(field)
                || field.name != "Property"
                || !field.has_only_attribute("name")
                || child.has_attributes()
                || !child.children.is_empty()
                || child.has_marked_text()
            {
                return None;
            }
            let outgoing = match (field.attribute("name"), child.name.as_str(), child.text()) {
                (Some("Slide"), "Flags", "1") => Outgoing::Shift,
                (Some("Slide"), "Flags", "2") => Outgoing::Legato,
                (Some("HopoOrigin"), "Enable", "") => Outgoing::Hopo,
                (Some("HopoDestination"), "Enable", "") if !declaration.hopo_destination => {
                    declaration.hopo_destination = true;
                    continue;
                }
                _ => return None,
            };
            if declaration.outgoing.replace(outgoing).is_some() {
                return None;
            }
        }
        Some(declaration)
    }

    pub(super) fn slots(self) -> usize {
        usize::from(self.outgoing.is_some()) + usize::from(self.hopo_destination)
    }
}

fn plain(node: &Node) -> bool {
    node.text().is_empty() && !node.has_marked_text() && !node.has_normalized_attribute()
}

pub(super) fn declarations(node: &Node) -> usize {
    declarations_named(node, &NAMES)
}

pub(super) fn is_technique(code: &str) -> bool {
    matches!(code, "gpSlide" | "gpHammerOnPullOff")
}

pub(super) fn disclosures_match<'a>(
    program: u8,
    bar_count: usize,
    issues: impl Iterator<Item = (&'a str, Option<Location>)>,
) -> bool {
    let mut program_notice = false;
    let mut archive_layout = false;
    let mut score_layout = false;
    let mut track_layout = false;
    let mut staff_layout = false;
    let mut master_bar_layout = false;
    let mut track_bar_layout = false;
    let in_score = |measure| (1..=bar_count).contains(&usize::from(measure));
    for (code, location) in issues {
        let scope = location.map(|at| (at.part, at.staff, at.voice, at.measure, at.element));
        let seen = match (code, scope) {
            ("gpMidiProgram", _) if program == 25 => &mut program_notice,
            (
                "gpTrackLabel" | "gpKeyDisplay" | "gpTuningDisplay" | "gpTempoLabel"
                | "gpSoundLabel",
                _,
            ) => continue,
            ("gpArchiveLayout", Some((0, 0, 0, 0, 0))) => &mut archive_layout,
            ("gpScoreLayout", Some((0, 0, 0, 0, 0))) => &mut score_layout,
            ("gpTrackLayout", Some((1, 0, 0, 0, 0))) => &mut track_layout,
            ("gpStaffLayout", Some((1, 1, 0, 0, 0))) => &mut staff_layout,
            // The master review comes first. Staff-bar and beat notices share one track slot.
            ("gpBarLayout", Some((0, 0, 0, measure, 0)))
                if in_score(measure) && !track_bar_layout =>
            {
                &mut master_bar_layout
            }
            ("gpBarLayout", Some((1, 1, 0, measure, 0) | (1, 1, 1, measure, 1..=4)))
                if in_score(measure) =>
            {
                &mut track_bar_layout
            }
            _ => return false,
        };
        if std::mem::replace(seen, true) {
            return false;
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
            track.bars.len(),
            review
                .warnings
                .iter()
                .map(|issue| (issue.code, issue.location)),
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

pub(super) struct Qualification {
    pub links: Vec<Link>,
    pub combined_vibrato: bool,
}

pub(super) fn links(
    container: Container,
    source: &Source,
    tracks: &[Gpif],
    review: &Review,
) -> Option<Qualification> {
    let [track] = tracks else {
        return None;
    };
    if !ordinary_track(container, source, track, review)
        || !track.exact_transition_declarations
        || !review.losses.iter().all(|issue| {
            is_technique(issue.code)
                || track.exact_vibrato_declarations && issue.code == "gpVibrato"
        })
    {
        return None;
    }
    let mut links = Vec::new();
    let mut combined_vibrato = false;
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
                    || matches!(note.vibrato, Vibrato::Invalid)
                    || note.written.is_none()
                    || note.concert.is_none()
                    || note.fret > IMPORTED_GUITAR_FRET_LIMIT
                    || std::mem::replace(&mut seen[usize::from(string - 1)], true)
                {
                    return None;
                }
                combined_vibrato |= note.vibrato.width().is_some();
                let declaration = note.transition?;
                if declaration.hopo_destination {
                    let previous = if index == 0 {
                        track.bars.get(bar_index.checked_sub(1)?)?.beats.get(3)?
                    } else {
                        bar.beats.get(index - 1)?
                    };
                    if on_string(&previous.notes, string)?.transition?.outgoing
                        != Some(Outgoing::Hopo)
                    {
                        return None;
                    }
                }
                let Some(outgoing) = declaration.outgoing else {
                    continue;
                };
                let (next_measure, next_beat) =
                    next_quarter(bar_index + 1, index + 1, track.bars.len())?;
                let next_notes = &track
                    .bars
                    .get(next_measure - 1)?
                    .beats
                    .get(next_beat - 1)?
                    .notes;
                let next = on_string(next_notes, string)?;
                let kind = match (outgoing, next.transition?.hopo_destination) {
                    (Outgoing::Shift, false) => Kind::ShiftSlide,
                    (Outgoing::Legato, false) => Kind::LegatoSlide,
                    (Outgoing::Hopo, true) if note.fret < next.fret => Kind::HammerOn,
                    (Outgoing::Hopo, true) => Kind::PullOff,
                    _ => return None,
                };
                if !kind.permits(note.fret, next.fret)
                    || !matches!(note.vibrato, Vibrato::Absent)
                    || !matches!(next.vibrato, Vibrato::Absent)
                    || links.len() == Score::MAX_TRANSITIONS
                {
                    return None;
                }
                links.push(Link {
                    from: Address::new(location(bar_index, index + 1), string),
                    to: Address::new(location(next_measure - 1, next_beat), string),
                    kind,
                });
            }
        }
    }
    links.sort_unstable_by_key(|link| link.from);
    (!links.is_empty() && combined_vibrato == track.exact_vibrato_declarations).then_some(
        Qualification {
            links,
            combined_vibrato,
        },
    )
}
