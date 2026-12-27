//! Static sound and mixer settings on the supported guitar profile.

use std::collections::BTreeSet;

use super::{container, empty, fields, no_content, plain_field, scalar, unique_fields};
use crate::import::{SourceFormat, xml::Node};

const CLEAN_PATH: &str = "Stringed/Electric Guitars/Clean Guitar";
const OVERDRIVE_PATH: &str = "Stringed/Electric Guitars/Overdrive Guitar";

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

pub(super) fn modern_sound(
    sound: &Node,
    track: &Node,
    format: SourceFormat,
    allow_overdrive: bool,
) -> bool {
    let path = sound.child("Path").filter(|field| plain_field(field));
    let (program, path, patch, position, effects) = match (format, path.map(Node::text)) {
        (SourceFormat::Gp7, Some(CLEAN_PATH)) => (
            "27",
            CLEAN_PATH,
            "Strat-Guitar",
            "2",
            EffectProfile::CleanElectric,
        ),
        (SourceFormat::Gp8, Some(OVERDRIVE_PATH)) if allow_overdrive => (
            "29",
            OVERDRIVE_PATH,
            "Strat-Guitar",
            "4",
            EffectProfile::OverdriveElectric,
        ),
        _ => (
            "25",
            "Stringed/Acoustic Guitars/Steel Guitar",
            "D-Steel",
            "0",
            EffectProfile::Steel {
                gp7_hall: format == SourceFormat::Gp7,
            },
        ),
    };
    let electric = matches!(
        effects,
        EffectProfile::CleanElectric | EffectProfile::OverdriveElectric
    );
    let overdrive = matches!(effects, EffectProfile::OverdriveElectric);
    if electric
        && !track
            .child("InstrumentSet")
            .is_some_and(|set| instrument(set, "electricGuitar", overdrive))
    {
        return false;
    }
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
        && (!overdrive
            || (sound.child("Name").is_some()
                && sound.child("Role").is_some()
                && rse.child("EffectChain").is_some()))
        && container(sound)
        && unique_fields(sound, |field| match field.name.as_str() {
            "MIDI" if overdrive => {
                field.children.len() == 3
                    && fields(field, &["Program", "MSB", "LSB"], |setting| {
                        setting.text()
                            == if setting.name == "Program" {
                                program
                            } else {
                                "0"
                            }
                    })
            }
            "MIDI" => fields(field, &["Program", "MSB", "LSB"], |setting| {
                setting.text().parse::<u8>().is_ok_and(|value| value <= 127)
            }),
            "Name" if overdrive => plain_field(field) && !field.text().is_empty(),
            "Name" | "Label" => plain_field(field),
            "Path" => scalar(field, &[path]),
            "Role" if overdrive => scalar(field, &["Factory"]),
            "Role" => scalar(field, &["Factory", "User"]),
            "RSE" => {
                container(field)
                    && unique_fields(field, |setting| match setting.name.as_str() {
                        "EffectChain" => effect_chain(setting, effects),
                        "EffectsChain" if !overdrive => effect_chain(setting, effects),
                        "SoundbankPatch" => scalar(setting, &[patch]),
                        "Pickups" => {
                            (!overdrive || setting.children.len() == 3)
                                && pickups(setting, position)
                        }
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
    matches!(
        track.child("Sounds").map(|sounds| sounds.children.as_slice()),
        Some([sound]) if sound.child("Path").is_some_and(|node| scalar(node, &[CLEAN_PATH]))
            && modern_sound(sound, track, SourceFormat::Gp7, false)
    )
}

pub(super) fn repeated_overdrive_settings(track: &Node) -> bool {
    let Some([sound]) = track
        .child("Sounds")
        .map(|sounds| sounds.children.as_slice())
    else {
        return false;
    };
    if sound.name != "Sound"
        || !sound
            .child("Path")
            .is_some_and(|field| scalar(field, &[OVERDRIVE_PATH]))
        || !sound
            .child("MIDI")
            .and_then(|midi| midi.child("Program"))
            .is_some_and(|field| scalar(field, &["29"]))
    {
        return false;
    }

    let mut instrument = false;
    let mut automations = false;
    track
        .children
        .iter()
        .any(|field| match field.name.as_str() {
            "InstrumentSet" => std::mem::replace(&mut instrument, true),
            "Automations" => std::mem::replace(&mut automations, true),
            _ => false,
        })
}

pub(super) fn instrument(node: &Node, equipment: &str, complete: bool) -> bool {
    const ARTICULATION_FIELDS: &[&str] = &[
        "InputMidiNumbers",
        "Name",
        "TechniqueSymbol",
        "OutputRSESound",
        "StaffLine",
        "OutputMidiNumber",
        "Noteheads",
        "TechniquePlacement",
    ];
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
                    if element.name == "Element" && container(element)
                    && (!complete || element.children.len() == 4)
                    && unique_fields(element, |setting| match setting.name.as_str() {
                        "Name" => scalar(setting, &["Pitched"]),
                        "Type" => scalar(setting, &["pitched"]),
                        "SoundbankName" => empty(setting),
                        "Articulations" => container(setting) && matches!(setting.children.as_slice(), [articulation]
                            if articulation.name == "Articulation"
                            && (!complete || articulation.children.len() == ARTICULATION_FIELDS.len())
                            && fields(articulation, ARTICULATION_FIELDS, |field| match field.name.as_str() {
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
    OverdriveElectric,
}

fn effect_chain(node: &Node, profile: EffectProfile) -> bool {
    container(node) && effects(node, profile)
}

fn effects(node: &Node, profile: EffectProfile) -> bool {
    const OVERDRIVE: [(&str, usize); 3] = [
        ("E03_OverdriveScreamer", 3),
        ("A05_StackBritishVintage", 5),
        ("E30_EqGEq", 8),
    ];
    let overdrive = matches!(profile, EffectProfile::OverdriveElectric);
    if node.children.len() > 8 || overdrive && node.children.len() != OVERDRIVE.len() {
        return false;
    }
    let mut ids = BTreeSet::new();
    node.children.iter().enumerate().all(|(index, effect)| {
        if effect.name != "Effect" || !effect.text().is_empty() {
            return false;
        }
        let Some(id) = effect.attribute("id") else {
            return !overdrive && empty(effect);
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
            (EffectProfile::OverdriveElectric, id)
                if effect.has_only_attribute("id") && id == OVERDRIVE[index].0 =>
            {
                OVERDRIVE[index].1
            }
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
