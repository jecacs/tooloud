//! Authored GPIF bend declarations before the pinned reader normalizes them.

use librecompose_project_core::FrettedBend;

use crate::import::{Location, xml::Node};

use super::super::{Pitch, preflight::Bar};
use super::{shape, supported_fret};

const NAMES: [&str; 8] = [
    "Bended",
    "BendOriginOffset",
    "BendOriginValue",
    "BendDestinationOffset",
    "BendDestinationValue",
    "BendMiddleOffset1",
    "BendMiddleValue",
    "BendMiddleOffset2",
];

#[derive(Clone, Copy)]
pub(in crate::import::gp) enum Declaration {
    Absent,
    Invalid,
    Curve(FrettedBend),
}

impl Declaration {
    pub(in crate::import::gp) fn read(
        note: &Node,
        properties: &Node,
        concert: Option<Pitch>,
        written: Option<Pitch>,
    ) -> Self {
        let fields = properties.children.iter().filter_map(|field| {
            let index = NAMES
                .iter()
                .position(|name| field.attribute("name") == Some(name))?;
            Some((index, field))
        });
        if fields.clone().next().is_none() {
            return if declarations(note) == 0 {
                Self::Absent
            } else {
                Self::Invalid
            };
        }
        if note.name != "Note"
            || !plain(note)
            || !note.has_only_attribute("id")
            || !plain(properties)
            || properties.has_attributes()
            || !concert.zip(written).is_some_and(|(concert, written)| {
                (concert.step, concert.alter) == (written.step, written.alter)
                    && (-1..=1).contains(&written.alter)
                    && concert.octave.checked_add(1) == Some(written.octave)
            })
            || !["ConcertPitch", "TransposedPitch"]
                .iter()
                .all(|name| complete_spelling(properties, name))
        {
            return Self::Invalid;
        }
        let mut values = [None; NAMES.len()];
        for (index, field) in fields {
            let [value] = field.children.as_slice() else {
                return Self::Invalid;
            };
            if field.name != "Property"
                || !plain(field)
                || !field.has_only_attribute("name")
                || !scalar(value)
                || values[index].is_some()
            {
                return Self::Invalid;
            }
            values[index] = if index == 0 && value.name == "Enable" && value.text().is_empty() {
                Some(1)
            } else if index != 0 && value.name == "Float" {
                integer(value.text())
            } else {
                None
            };
            if values[index].is_none() {
                return Self::Invalid;
            }
        }
        // Check the whole note so a declaration outside Properties can be
        // reported at the occurrence of this definition.
        curve(values)
            .map(Self::Curve)
            .filter(|declaration| declarations(note) == declaration.slots())
            .unwrap_or(Self::Invalid)
    }

    pub(in crate::import::gp) fn slots(self) -> usize {
        match self {
            Self::Curve(bend) => [5, 7, 8][bend.points().len() - 2],
            _ => 0,
        }
    }
}

fn plain(node: &Node) -> bool {
    node.text().is_empty() && !node.has_marked_text() && !node.has_normalized_attribute()
}

fn scalar(node: &Node) -> bool {
    !node.has_marked_text() && !node.has_attributes() && node.children.is_empty()
}

fn complete_spelling(properties: &Node, name: &str) -> bool {
    let Some(property) = properties
        .children
        .iter()
        .find(|field| field.attribute("name") == Some(name))
    else {
        return false;
    };
    let [pitch] = property.children.as_slice() else {
        return false;
    };
    property.name == "Property"
        && plain(property)
        && property.has_only_attribute("name")
        && pitch.name == "Pitch"
        && plain(pitch)
        && !pitch.has_attributes()
        && pitch.children.len() == 3
        && ["Step", "Accidental", "Octave"]
            .iter()
            .all(|name| pitch.child(name).is_some_and(scalar))
}

fn integer(text: &str) -> Option<u16> {
    let whole = if let Some((whole, fraction)) = text.split_once('.') {
        // Match exact decimal text before the reader's floating-point conversion.
        if fraction.is_empty() || fraction.len() > 8 || !fraction.bytes().all(|byte| byte == b'0') {
            return None;
        }
        whole
    } else {
        text
    };
    whole
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| whole.parse().ok())
        .flatten()
}

fn curve(
    [marker, start, from, end, to, middle1, middle, middle2]: [Option<u16>; 8],
) -> Option<FrettedBend> {
    if marker != Some(1) || start != Some(0) || end != Some(100) {
        return None;
    }
    let height = |n: u16| (n <= 300 && n.is_multiple_of(25)).then_some((n / 25) as u8);
    let first = [0, height(from?)?];
    let last = [100, height(to?)?];
    let mut points = Vec::with_capacity(4);
    points.push(first);
    match (middle1, middle, middle2) {
        (None, None, None) => {}
        (Some(t), Some(y), remaining) => {
            let y = height(y)?;
            points.push([u8::try_from(t).ok()?, y]);
            if let Some(t) = remaining {
                points.push([u8::try_from(t).ok()?, y]);
            }
        }
        _ => return None,
    }
    points.push(last);
    let bend = FrettedBend::new(&points).ok()?;
    shape(bend)?;
    Some(bend)
}

pub(in crate::import::gp) fn declarations(root: &Node) -> usize {
    declarations_named(root, &NAMES)
}

pub(in crate::import::gp) fn first_invalid_occurrence(bars: &[Bar], part: u16) -> Option<Location> {
    // Definitions may be used on multiple beats. A refusal names the first
    // written occurrence of an invalid declaration or unsupported bend stop.
    for (bar_index, bar) in bars.iter().enumerate() {
        for (voice_index, lane) in [&bar.beats, &bar.second_voice].into_iter().enumerate() {
            if let Some(beat) = lane.iter().position(|beat| {
                beat.notes.iter().any(|note| match note.bend {
                    Declaration::Absent => false,
                    Declaration::Invalid => true,
                    Declaration::Curve(_) => !supported_fret(note.fret),
                })
            }) {
                return Some(Location {
                    part,
                    staff: 1,
                    voice: voice_index as u8 + 1,
                    measure: bar_index as u16 + 1,
                    element: beat as u32 + 1,
                });
            }
        }
    }
    None
}

pub(in crate::import::gp) fn competing_declarations(root: &Node) -> bool {
    declarations_named(
        root,
        &[
            "Slide",
            "HopoOrigin",
            "HopoDestination",
            "Vibrato",
            "VibratoWTremBar",
        ],
    ) != 0
}

fn declarations_named(node: &Node, names: &[&str]) -> usize {
    usize::from(names.contains(&node.name.rsplit(':').next().unwrap_or_default()))
        + node
            .attributes_with_local_name("name")
            .filter(|value| names.contains(&value.trim()))
            .count()
        + names
            .iter()
            .map(|name| node.attributes_with_local_name(name).count())
            .sum::<usize>()
        + node
            .children
            .iter()
            .map(|child| declarations_named(child, names))
            .sum::<usize>()
}
