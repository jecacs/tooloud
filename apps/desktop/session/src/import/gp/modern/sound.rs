//! Static sound and mixer settings on the supported guitar profile.

use std::collections::BTreeSet;

use super::{container, empty, fields, no_content, plain_field, scalar, unique_fields};
use crate::import::{SourceFormat, xml::Node};

pub(super) fn master(node: &Node) -> bool {
    container(node)
        && matches!(node.children.as_slice(), [master] if master.name == "Master"
        && effect_chain(master, true))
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

pub(super) fn modern_sound(sound: &Node) -> bool {
    sound.children.iter().any(|field| field.name == "RSE")
        && container(sound)
        && unique_fields(sound, |field| match field.name.as_str() {
            "MIDI" => fields(field, &["Program", "MSB", "LSB"], |setting| {
                setting.text().parse::<u8>().is_ok_and(|value| value <= 127)
            }),
            "Name" | "Label" => plain_field(field),
            "Path" => scalar(field, &["Stringed/Acoustic Guitars/Steel Guitar"]),
            "Role" => scalar(field, &["Factory", "User"]),
            "RSE" => {
                container(field)
                    && unique_fields(field, |setting| match setting.name.as_str() {
                        "EffectsChain" | "EffectChain" => effect_chain(setting, false),
                        "SoundbankPatch" => scalar(setting, &["D-Steel"]),
                        "Pickups" => pickups(setting),
                        "ElementsSettings" => empty(setting),
                        _ => false,
                    })
            }
            _ => false,
        })
}

pub(super) fn instrument(node: &Node) -> bool {
    let Some("steelGuitar") = node.child("Type").map(Node::text) else {
        return false;
    };
    container(node)
        && unique_fields(node, |field| match field.name.as_str() {
            "Type" => scalar(field, &["steelGuitar"]),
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

fn pickups(node: &Node) -> bool {
    fields(
        node,
        &["OverloudPosition", "Tones", "Volumes"],
        |field| match field.name.as_str() {
            "OverloudPosition" => field.text() == "0",
            _ => field.text() == "1 1",
        },
    )
}

fn effect_chain(node: &Node, master: bool) -> bool {
    container(node) && effects(node, master)
}

fn effects(node: &Node, master: bool) -> bool {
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
        let count = match (master, id) {
            (true, "M06_DynamicAnalogDynamic") => 8,
            (true, "M03_StudioReverbRoomStudioA") => 5,
            (true, "M08_GraphicEQ10Band") => 13,
            (true, "I01_VolumeAndPan") => 2,
            (false, "E30_EqGEq") => 8,
            (false, "M07_DynamicClassicDynamic") => 3,
            (false, "M04_StudioReverbRoomAmbience") => 5,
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
                                && if index == 0 { effects(rail, false) }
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
