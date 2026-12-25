//! Static sound and mixer settings on the supported guitar profile.

use std::collections::BTreeSet;

use super::{container, empty, fields, no_content, plain_field, scalar, unique_fields};
use crate::import::{SourceFormat, xml::Node};

pub(super) fn master(node: &Node) -> bool {
    container(node)
        && matches!(node.children.as_slice(), [master] if master.name == "Master"
        && effect_chain(master, EffectProfile::Master))
}

pub(super) fn track(node: &Node, format: SourceFormat) -> bool {
    container(node)
        && unique_fields(node, |field| match field.name.as_str() {
            "ChannelStrip" => {
                field.attribute("version") == Some("E56")
                    && field.text().is_empty()
                    && unique_fields(field, |setting| match setting.name.as_str() {
                        "Parameters" => parameters(setting, 16),
                        "Automations" => dsp_automations(setting, &["DSPParam_11", "DSPParam_12"]),
                        _ => false,
                    })
            }
            _ if format == SourceFormat::Gp6 => legacy_track_field(field),
            _ => false,
        })
}

pub(super) fn modern_sound(sound: &Node, track: &Node, format: SourceFormat) -> bool {
    let electric = format == SourceFormat::Gp7
        && sound
            .child("Path")
            .is_some_and(|field| scalar(field, &["Stringed/Electric Guitars/Clean Guitar"]));
    let (program, path, patch, position, effects) = if electric {
        if !matches!(track.child("InstrumentSet"), Some(set) if instrument(set, "electricGuitar")) {
            return false;
        }
        (
            "27",
            "Stringed/Electric Guitars/Clean Guitar",
            "Strat-Guitar",
            "2",
            EffectProfile::CleanElectric,
        )
    } else {
        (
            "25",
            "Stringed/Acoustic Guitars/Steel Guitar",
            "D-Steel",
            "0",
            EffectProfile::Steel {
                gp7_hall: format == SourceFormat::Gp7,
            },
        )
    };
    let (Some(midi), Some(rse)) = (sound.child("MIDI"), sound.child("RSE")) else {
        return false;
    };
    midi.child("Program")
        .is_some_and(|node| scalar(node, &[program]))
        && sound
            .child("Path")
            .is_some_and(|node| scalar(node, &[path]))
        && rse
            .child("SoundbankPatch")
            .is_some_and(|node| scalar(node, &[patch]))
        && (!electric
            || rse
                .child("Pickups")
                .and_then(|node| node.child("OverloudPosition"))
                .is_some_and(|node| scalar(node, &[position])))
        && container(sound)
        && unique_fields(sound, |field| match field.name.as_str() {
            "MIDI" => fields(field, &["Program", "MSB", "LSB"], |setting| {
                setting.text().parse::<u8>().is_ok_and(|value| value <= 127)
            }),
            "Name" | "Label" => plain_field(field),
            "Path" => scalar(field, &[path]),
            "Role" => scalar(field, &["Factory", "User"]),
            "RSE" => {
                container(field)
                    && unique_fields(field, |setting| match setting.name.as_str() {
                        "EffectsChain" | "EffectChain" => effect_chain(setting, effects),
                        "SoundbankPatch" => scalar(setting, &[patch]),
                        "Pickups" => pickups(setting, position),
                        "ElementsSettings" => empty(setting),
                        _ => false,
                    })
                    && !(field.child("EffectsChain").is_some()
                        && field.child("EffectChain").is_some())
            }
            _ => false,
        })
}

pub(super) fn electric_equipment(track: &Node) -> bool {
    track
        .child("InstrumentSet")
        .is_some_and(|node| instrument(node, "electricGuitar"))
        && matches!(
            track.child("Sounds").map(|sounds| sounds.children.as_slice()),
            Some([sound]) if modern_sound(sound, track, SourceFormat::Gp7)
                && sound.child("Path").is_some_and(|node| node.text() == "Stringed/Electric Guitars/Clean Guitar")
        )
}

pub(super) fn instrument(node: &Node, equipment: &str) -> bool {
    if node.child("Type").map(Node::text) != Some(equipment)
        || equipment == "electricGuitar"
            && !["Name", "LineCount", "Elements"]
                .iter()
                .all(|field| node.child(field).is_some())
    {
        return false;
    }
    container(node)
        && unique_fields(node, |field| match field.name.as_str() {
            "Type" => scalar(field, &[equipment]),
            "Name" => plain_field(field),
            "LineCount" => scalar(field, &["5"]),
            "Elements" => {
                container(field)
                    && matches!(field.children.as_slice(), [element]
                    if element.name == "Element" && container(element) && unique_fields(element, |setting| match setting.name.as_str() {
                        "Name" => scalar(setting, &["Pitched"]),
                        "Type" => scalar(setting, &["pitched"]),
                        "SoundbankName" => empty(setting),
                        "Articulations" => container(setting) && matches!(setting.children.as_slice(), [articulation]
                            if articulation.name == "Articulation" && fields(articulation, &[
                                "InputMidiNumbers", "Name", "TechniqueSymbol", "OutputRSESound", "StaffLine",
                                "OutputMidiNumber", "Noteheads", "TechniquePlacement",
                            ], |field| match field.name.as_str() {
                                "StaffLine" | "OutputMidiNumber" => field.text() == "0",
                                "Noteheads" => field.text() == "noteheadBlack noteheadHalf noteheadWhole",
                                "TechniquePlacement" => field.text() == "outside",
                                _ => field.text().is_empty(),
                            })),
                        _ => false,
                    }))
            }
            _ => false,
        })
}

pub(super) fn opening_sound(node: &Node, track: &Node) -> bool {
    if empty(node) {
        return true;
    }
    let Some([sound]) = track
        .child("Sounds")
        .map(|sounds| sounds.children.as_slice())
    else {
        return false;
    };
    let (Some(path), Some(name), Some(role)) = (
        sound.child("Path"),
        sound.child("Name"),
        sound.child("Role"),
    ) else {
        return false;
    };
    let identity = format!("{};{};{}", path.text(), name.text(), role.text());
    container(node)
        && matches!(node.children.as_slice(), [change] if opening_automation(change, |key, value| key == "Sound" && value == identity))
}

fn parameters(node: &Node, count: usize) -> bool {
    plain_field(node)
        && node.text().split_whitespace().count() == count
        && node.text().split_whitespace().all(normalized)
}

fn normalized(text: &str) -> bool {
    text.parse::<f64>()
        .is_ok_and(|number| (0.0..=1.0).contains(&number))
}

fn pickups(node: &Node, position: &str) -> bool {
    fields(
        node,
        &["OverloudPosition", "Tones", "Volumes"],
        |field| match field.name.as_str() {
            "OverloudPosition" => field.text() == position,
            _ => field.text() == "1 1",
        },
    )
}

#[derive(Clone, Copy)]
enum EffectProfile {
    Master,
    Steel { gp7_hall: bool },
    CleanElectric,
}

fn effect_chain(node: &Node, profile: EffectProfile) -> bool {
    container(node) && effects(node, profile)
}

fn effects(node: &Node, profile: EffectProfile) -> bool {
    if node.children.len() > 8 {
        return false;
    }
    let mut ids = BTreeSet::new();
    node.children.iter().all(|effect| {
        if effect.name != "Effect" || !effect.text().is_empty() {
            return false;
        }
        let Some(id) = effect.attribute("id") else {
            return empty(effect);
        };
        let count = match (profile, id) {
            (EffectProfile::Master, "M06_DynamicAnalogDynamic") => 8,
            (EffectProfile::Master, "M03_StudioReverbRoomStudioA") => 5,
            (EffectProfile::Master, "M08_GraphicEQ10Band") => 13,
            (EffectProfile::Master, "I01_VolumeAndPan") => 2,
            (EffectProfile::Steel { .. } | EffectProfile::CleanElectric, "E30_EqGEq") => 8,
            (EffectProfile::Steel { .. }, "M07_DynamicClassicDynamic") => 3,
            (EffectProfile::Steel { .. }, "M04_StudioReverbRoomAmbience") => 5,
            (EffectProfile::Steel { gp7_hall: true }, "M01_StudioReverbHallConcertHall") => 6,
            (EffectProfile::CleanElectric, "A01_ComboTop30") => 8,
            _ => return false,
        };
        ids.insert(id)
            && effect.child("Parameters").is_some()
            && unique_fields(effect, |field| match field.name.as_str() {
                "Parameters" => parameters(field, count),
                "ByPass" => empty(field),
                "Automations" if id == "I01_VolumeAndPan" => {
                    dsp_automations(field, &["DSPParam_00", "DSPParam_01"])
                }
                _ => false,
            })
    })
}

fn opening_automation(node: &Node, valid: impl FnOnce(&str, &str) -> bool) -> bool {
    node.name == "Automation"
        && fields(
            node,
            &["Type", "Bar", "Position", "Linear", "Visible", "Value"],
            |field| match field.name.as_str() {
                "Bar" | "Position" => field.text() == "0",
                "Linear" => field.text() == "false",
                "Visible" => matches!(field.text(), "true" | "false"),
                _ => true,
            },
        )
        && ["Bar", "Position", "Linear"]
            .iter()
            .all(|field| node.child(field).is_some())
        && node
            .child("Type")
            .zip(node.child("Value"))
            .is_some_and(|(key, value)| valid(key.text(), value.text()))
}

fn dsp_automations(node: &Node, allowed: &[&str]) -> bool {
    let mut types = BTreeSet::new();
    container(node)
        && node.children.iter().all(|change| {
            opening_automation(change, |key, value| {
                allowed.contains(&key) && normalized(value)
            }) && change
                .child("Type")
                .is_some_and(|kind| types.insert(kind.text()))
        })
}

fn legacy_track_field(field: &Node) -> bool {
    match field.name.as_str() {
        "Bank" => scalar(field, &["D-Steel"]),
        "BankChanges" => {
            container(field)
                && matches!(field.children.as_slice(), [change]
            if change.name == "BankChange" && change.text().is_empty()
                && change.attribute("barIndex") == Some("0") && change.attribute("tickOffset") == Some("0")
                && change.attribute("bankId") == Some("D-Steel")
                && matches!(change.children.as_slice(), [pickups] if legacy_pickups(pickups)))
        }
        "Pickups" => legacy_pickups(field),
        "EffectChains" => {
            let titles = [
                "Acoustic Guitar (Steel)",
                "Variation 2",
                "Variation 3",
                "Variation 4",
            ];
            container(field) && field.children.len() <= titles.len()
                && field.children.iter().zip(titles).enumerate().all(|(index, (chain, title))| {
                    chain.name == "EffectChain" && container(chain)
                        && matches!(chain.children.as_slice(), [name, rail]
                            if name.name == "Name" && scalar(name, &[title]) && rail.name == "Rail"
                                && rail.attribute("name") == Some("FirstRail") && rail.text().is_empty()
                                && if index == 0 { effects(rail, EffectProfile::Steel { gp7_hall: false }) }
                                    else { rail.children.len() <= 8 && rail.children.iter().all(|effect| effect.name == "Effect" && empty(effect)) })
                })
        }
        _ => false,
    }
}

fn legacy_pickups(node: &Node) -> bool {
    node.name == "Pickups"
        && container(node)
        && matches!(node.children.as_slice(), [first, second]
        if [first, second].into_iter().zip(["0", "-1"]).all(|(pickup, id)| pickup.name == "Pickup"
            && no_content(pickup) && pickup.attribute("id") == Some(id)
            && pickup.attribute("volume") == Some("1") && pickup.attribute("tone") == Some("1")))
}
