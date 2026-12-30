//! An allowlist of GPIF presentation fields and static guitar preset data.
//! Unknown settings still make an import review-only.

use std::collections::BTreeSet;

use super::super::{Issue, Location, SourceFormat, build::GpElectricSetup, xml::Node};
use super::{
    Review,
    preflight::{by_id, optional, plain_field},
    problem,
};

mod sound;

pub(super) fn identified(format: SourceFormat) -> bool {
    matches!(
        format,
        SourceFormat::Gp6 | SourceFormat::Gp7 | SourceFormat::Gp8
    )
}

pub(super) fn omit(
    review: &mut Review,
    code: &'static str,
    text: &'static str,
    location: Location,
) {
    if !review.warnings.iter().any(|issue| issue.code == code) {
        review.warnings.push(problem(code, text).at(location));
    }
}

pub(super) fn auxiliary(name: &str, data: &[u8]) -> bool {
    match name {
        "Content/BinaryStylesheet"
        | "Content/LayoutConfiguration"
        | "Content/PartConfiguration" => true,
        "Content/Preferences.json" => plain_preferences(data),
        "meta.json" => serde_json::from_slice::<serde_json::Value>(data)
            .is_ok_and(|value| value.as_object().is_some_and(|object| object.is_empty())),
        _ => {
            if let Some(view) = name
                .strip_prefix("Content/ScoreViews/")
                .and_then(|path| path.strip_suffix(".gpsv"))
            {
                return bounded_id(view);
            }
            if let Some(sheet) = name
                .strip_prefix("Content/Stylesheets/")
                .and_then(|path| path.strip_suffix(".gpss"))
            {
                return sheet == "score" || sheet.strip_prefix("scoreview").is_some_and(bounded_id);
            }
            false
        }
    }
}

/// Decode the known GP7/8 part-view layout only far enough to disclose slash display.
/// The first view lists all source tracks. Each following view lists its own track.
pub(super) fn slash_parts(mut bytes: &[u8], track_count: usize) -> Option<Vec<u16>> {
    fn number(bytes: &mut &[u8]) -> Option<usize> {
        let (value, rest) = bytes.split_first_chunk::<4>()?;
        *bytes = rest;
        usize::try_from(u32::from_be_bytes(*value)).ok()
    }

    if !(1..=super::super::build::GP_TRACK_LIMIT).contains(&track_count) {
        return None;
    }
    let views = number(&mut bytes)?;
    if views != track_count + 1 {
        return None;
    }
    let mut slash = vec![false; track_count];
    for view in 0..views {
        let (&multi_rest, remaining) = bytes.split_first()?;
        bytes = remaining;
        let width = number(&mut bytes)?;
        if multi_rest > 1 || width != if view == 0 { track_count } else { 1 } {
            return None;
        }
        let (flags, remaining) = bytes.split_at_checked(width)?;
        bytes = remaining;
        for (index, &flags) in flags.iter().enumerate() {
            if flags & !0x0f != 0 {
                return None;
            }
            let part = if view == 0 { index } else { view - 1 };
            slash[part] |= flags & 0x04 != 0;
        }
    }
    if !bytes.is_empty() && (number(&mut bytes)? >= views || !bytes.is_empty()) {
        return None;
    }
    Some(
        slash
            .iter()
            .enumerate()
            .filter(|(_, enabled)| **enabled)
            .map(|(index, _)| index as u16 + 1)
            .collect(),
    )
}

fn plain_preferences(data: &[u8]) -> bool {
    serde_json::from_slice::<Preferences>(data).is_ok_and(|prefs| {
        prefs.tonality.is_none_or(|tonality| !tonality.is_active)
            && prefs.tempo.is_none_or(|tempo| !tempo.is_active)
            && prefs.view.is_none_or(|view| !view.backing_track_visible)
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Preferences {
    tonality: Option<TonalityPreference>,
    tempo: Option<TempoPreference>,
    view: Option<ViewPreferences>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TonalityPreference {
    #[serde(rename = "isActive")]
    is_active: bool,
    #[serde(rename = "value")]
    _value: Option<i16>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TempoPreference {
    #[serde(rename = "isActive")]
    is_active: bool,
    #[serde(rename = "mode")]
    _mode: Option<TempoPreferenceMode>,
    #[serde(rename = "constantTempo")]
    _constant_tempo: Option<u16>,
    #[serde(rename = "constantBPM")]
    _constant_bpm: Option<u16>,
    #[serde(rename = "fromTempo")]
    _from_tempo: Option<u16>,
    #[serde(rename = "toTempo")]
    _to_tempo: Option<u16>,
    #[serde(rename = "step")]
    _step: Option<u16>,
    #[serde(rename = "repeatCount")]
    _repeat_count: Option<u16>,
}

#[derive(serde::Deserialize)]
enum TempoPreferenceMode {
    Constant,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ViewPreferences {
    #[serde(default, rename = "backingTrackVisible")]
    backing_track_visible: bool,
    #[serde(rename = "backingTrackHeight")]
    _backing_track_height: Option<i16>,
    #[serde(rename = "globalViewHeight")]
    _global_view_height: Option<i16>,
    #[serde(rename = "globalViewCurrentTrackFocusFactor")]
    _global_view_current_track_focus_factor: Option<f64>,
}

pub(super) fn root(node: &Node, allow_inactive_layout: bool) -> bool {
    match node.name.as_str() {
        "AudioTracks" => empty(node),
        "ScoreViews" => {
            container(node)
                && node.children.iter().all(|view| {
                    view.name == "ScoreView"
                        && no_content(view)
                        && view.attribute("id").is_some_and(bounded_id)
                })
        }
        "Score" => {
            container(node)
                && unique_fields(node, |field| match field.name.as_str() {
                    "MultiVoice" => {
                        scalar(field, &["", "0>"]) || allow_inactive_layout && scalar(field, &["0"])
                    }
                    "ScoreSystemsLayout" => plain_field(field) && uints(field),
                    "ScoreSystemsDefaultLayout" => {
                        plain_field(field) && field.text().parse::<u16>().is_ok()
                    }
                    "ScoreZoom" => plain_field(field) && positive_float(field),
                    "ScoreZoomPolicy" => scalar(field, &["Value"]),
                    "PageSetup" => fields(
                        field,
                        &[
                            "Width",
                            "Height",
                            "Orientation",
                            "TopMargin",
                            "LeftMargin",
                            "RightMargin",
                            "BottomMargin",
                            "Scale",
                        ],
                        |setting| match setting.name.as_str() {
                            "Orientation" => matches!(setting.text(), "Portrait" | "Landscape"),
                            "Scale" => positive_float(setting),
                            _ => setting.text().parse::<u16>().is_ok(),
                        },
                    ),
                    "Title" | "SubTitle" | "Artist" | "Album" | "Words" | "Music"
                    | "WordsAndMusic" | "Copyright" | "Tabber" | "Instructions" | "Notices"
                    | "FirstPageHeader" | "FirstPageFooter" | "PageHeader" | "PageFooter" => {
                        plain_field(field)
                    }
                    _ => false,
                })
        }
        _ => false,
    }
}

pub(super) fn master(node: &Node) -> bool {
    node.name == "RSE" && sound::master(node)
}

pub(super) fn track(
    node: &Node,
    track: &Node,
    format: SourceFormat,
    overdrive_preset: bool,
    program: u8,
) -> bool {
    match node.name.as_str() {
        "Color" => {
            plain_field(node)
                && node.text().split_whitespace().count() == 3
                && node
                    .text()
                    .split_whitespace()
                    .all(|item| item.parse::<u8>().is_ok())
        }
        "IconId" | "SystemsDefautLayout" => plain_field(node) && node.text().parse::<u16>().is_ok(),
        "SystemsLayout" => plain_field(node) && uints(node),
        "Lyrics" => {
            node.text().is_empty()
                && matches!(node.attribute("dispatched"), Some("true" | "false") | None)
                && node.children.len() <= 5
                && node.children.iter().all(|line| {
                    line.name == "Line"
                        && fields(line, &["Offset", "Text"], |item| match item.name.as_str() {
                            "Offset" => item.text() == "0",
                            _ => item.text().is_empty(),
                        })
                })
        }
        "PlaybackState" => scalar(node, &["Default"]),
        "AudioEngineState" => scalar(node, &["RSE", "MIDI"]),
        "PlayingStyle" => scalar(node, &["Default", "StringedPick"]),
        "PalmMute" => scalar(node, &["0", "0.3"]),
        "AutoAccentuation" => scalar(node, &["0.2"]),
        "AutoBrush" | "UseOneChannelPerString" => empty(node),
        "ForcedSound" => scalar(node, &["-1"]),
        "Instrument" => {
            format == SourceFormat::Gp6
                && no_content(node)
                && node.attribute("ref") == Some("s-gtr6")
        }
        "InstrumentSet" => match (format, program) {
            (_, 25) => sound::instrument(node, "steelGuitar", false),
            (SourceFormat::Gp7, 27) => sound::electric_equipment(track),
            (SourceFormat::Gp8, 29) => overdrive_preset,
            _ => false,
        },
        "Automations" => sound::opening_sound(node, track),
        "RSE" => sound::track(node, format),
        _ => false,
    }
}

pub(super) fn modern_sound(
    sound: &Node,
    track: &Node,
    format: SourceFormat,
    allow_overdrive: bool,
) -> bool {
    sound::modern_sound(sound, track, format, allow_overdrive)
}

pub(super) fn repeated_overdrive_settings(track: &Node) -> bool {
    sound::repeated_overdrive_settings(track)
}

pub(super) fn track_layout(name: &str) -> bool {
    matches!(
        name,
        "Color" | "IconId" | "SystemsDefautLayout" | "SystemsLayout" | "Lyrics"
    )
}

pub(super) fn tuning(node: &Node, review: &mut Review, location: Location) -> bool {
    let supported = node.text().is_empty()
        && unique_fields(node, |field| match field.name.as_str() {
            "Pitches" | "Label" => plain_field(field),
            "Instrument" => scalar(field, &["1", "Guitar"]),
            "LabelVisible" => scalar(field, &["true", "false"]),
            "Flat" => empty(field),
            _ => false,
        });
    if supported
        && node.children.iter().any(|field| match field.name.as_str() {
            "Label" => !field.text().is_empty(),
            "LabelVisible" | "Flat" => true,
            _ => false,
        })
    {
        omit(
            review,
            "gpTuningDisplay",
            "The editor keeps the source tuning and leaves its label, visibility and display spelling settings behind.",
            location,
        );
    }
    supported
}

pub(super) fn staff_property(node: &Node, fret_count: Option<u8>, strings: usize) -> bool {
    if node.name == "Name" {
        return plain_field(node);
    }
    if !node.text().is_empty() {
        return false;
    }
    let [field] = node.children.as_slice() else {
        return false;
    };
    node.name == "Property"
        && match node.attribute("name") {
            Some("FretCount") => {
                fret_count == Some(24) && field.name == "Number" && scalar(field, &["24"])
            }
            Some("PartialCapoFret") => field.name == "Fret" && scalar(field, &["0"]),
            Some("PartialCapoStringFlags") => match field.name.as_str() {
                "Bitset" => plain_field(field) && GpElectricSetup::zero_mask(field.text(), strings),
                "Flags" => scalar(field, &["0"]),
                _ => false,
            },
            Some("TuningFlat") => field.name == "Enable" && empty(field),
            Some("ChordCollection" | "DiagramCollection") => {
                field.name == "Items" && container(field)
            }
            Some("ChordWorkingSet" | "DiagramWorkingSet") => {
                field.name == "Items"
                    && container(field)
                    && (strings == 6 || field.children.is_empty())
                    && field
                        .children
                        .iter()
                        .all(|item| item.name == "Item" && diagram(item))
            }
            _ => false,
        }
}

pub(super) fn diagrams(properties: &Node, strings: usize) -> Result<BTreeSet<&str>, Issue> {
    let mut ids = BTreeSet::new();
    for property in &properties.children {
        if property.name != "Property"
            || !matches!(
                property.attribute("name"),
                Some("ChordCollection" | "DiagramCollection")
            )
        {
            continue;
        }
        let Some(items) = optional(property, "Items")? else {
            return Err(problem(
                "gpChordReference",
                "A GP chord collection has no items.",
            ));
        };
        for (id, item) in by_id(items, "Item")? {
            // Different numeric spellings must not give the same identifier
            // different meanings in downstream readers.
            if strings != 6 || !bounded_id(id) || !ids.insert(id) || !diagram(item) {
                return Err(problem(
                    "gpChordReference",
                    "A GP chord diagram has an invalid or ambiguous definition.",
                ));
            }
        }
    }
    Ok(ids)
}

fn diagram(item: &Node) -> bool {
    if !item.text().is_empty() || item.attribute("name").is_none() {
        return false;
    }
    unique_fields(item, |child| match child.name.as_str() {
        "Chord" => {
            container(child)
                && child.children.iter().all(|chord| {
                    no_content(chord)
                        && matches!(chord.name.as_str(), "KeyNote" | "BassNote" | "Degree")
                })
        }
        "Diagram" => {
            child.text().is_empty()
                && child.attribute("stringCount") == Some("6")
                && child.attribute("baseFret").is_some_and(bounded_id)
                && child.attribute("fretCount").is_some_and(bounded_id)
                && child
                    .children
                    .iter()
                    .all(|field| match field.name.as_str() {
                        "Fret" => diagram_position(field, false),
                        "Fingering" => {
                            container(field)
                                && field.children.iter().all(|position| {
                                    position.name == "Position" && diagram_position(position, true)
                                })
                        }
                        "Property" => {
                            no_content(field)
                                && matches!(
                                    field.attribute("name"),
                                    Some("ShowDiagram" | "ShowFingering" | "ShowName")
                                )
                                && field.attribute("type") == Some("bool")
                                && matches!(field.attribute("value"), Some("true" | "false"))
                        }
                        _ => false,
                    })
        }
        _ => false,
    })
}

fn diagram_position(node: &Node, fingering: bool) -> bool {
    no_content(node)
        && node
            .attribute("string")
            .and_then(|text| text.parse::<u8>().ok())
            .is_some_and(|string| string < 6)
        && (node
            .attribute("fret")
            .and_then(|text| text.parse::<u8>().ok())
            .is_some_and(|fret| fret <= 24)
            || fingering && node.attribute("fret") == Some("4294967295"))
}

pub(super) fn bar_property(node: &Node, layer: BarLayer) -> bool {
    node.name == "XProperties" && container(node) && {
        let mut ids = BTreeSet::new();
        node.children.iter().all(|item| {
            let Some(id) = item.attribute("id").and_then(|id| id.parse::<u32>().ok()) else {
                return false;
            };
            let [value] = item.children.as_slice() else {
                return false;
            };
            item.name == "XProperty"
                && item.text().is_empty()
                && plain_field(value)
                && ids.insert(id)
                && match (layer, id) {
                    (BarLayer::Staff, 1124139520) | (BarLayer::Master, 1124073984) => {
                        matches!(value.name.as_str(), "Double" | "Float") && positive_float(value)
                    }
                    (BarLayer::Master, 1124139010) => {
                        value.name == "Int"
                            && value.text().parse::<u16>().is_ok_and(|base| {
                                matches!(base, 1 | 2 | 4 | 8 | 16 | 32 | 64 | 128)
                            })
                    }
                    (BarLayer::Master, 1124139264..=1124139295) => {
                        value.name == "Int" && value.text().parse::<u8>().is_ok_and(|size| size > 0)
                    }
                    (BarLayer::Beat, 1124204546) => {
                        value.name == "Int" && matches!(value.text(), "1" | "2")
                    }
                    (BarLayer::Beat, 1124204545 | 1124204552) => {
                        value.name == "Int" && matches!(value.text(), "0" | "1")
                    }
                    _ => false,
                }
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum BarLayer {
    Master,
    Staff,
    Beat,
}

pub(super) fn beat(
    node: &Node,
    legacy_bank: Option<&str>,
    recognized_technique: impl Fn(&Node) -> bool,
) -> bool {
    match node.name.as_str() {
        "ConcertPitchStemOrientation" | "TransposedPitchStemOrientation" => {
            scalar(node, &["Undefined", "Upward", "Downward"])
        }
        "XProperties" => bar_property(node, BarLayer::Beat),
        "Bank" => plain_field(node) && legacy_bank == Some(node.text()),
        "Properties" => {
            container(node)
                && {
                    let mut pickup = BTreeSet::new();
                    node.children.iter().all(|property| {
                if recognized_technique(property) {
                    return true;
                }
                let Some(name @ ("PrimaryPickupTone" | "PrimaryPickupVolume")) = property.attribute("name") else {
                    return false;
                };
                property.name == "Property" && property.text().is_empty() && pickup.insert(name)
                    && matches!(property.children.as_slice(), [field] if field.name == "Float" && scalar(field, &["0.500000", "0.5"]))
            })
                }
        }
        _ => false,
    }
}

fn bounded_id(text: &str) -> bool {
    text.parse::<u32>().is_ok_and(|id| id.to_string() == text)
}

fn uints(node: &Node) -> bool {
    node.text()
        .split_whitespace()
        .all(|item| item.parse::<u16>().is_ok())
}

fn positive_float(node: &Node) -> bool {
    node.text()
        .parse::<f64>()
        .is_ok_and(|number| number.is_finite() && number > 0.0)
}

fn scalar(node: &Node, allowed: &[&str]) -> bool {
    plain_field(node) && allowed.contains(&node.text())
}

fn no_content(node: &Node) -> bool {
    node.children.is_empty() && node.text().is_empty()
}

fn container(node: &Node) -> bool {
    node.text().is_empty() && !node.has_attributes()
}

fn empty(node: &Node) -> bool {
    no_content(node) && !node.has_attributes()
}

fn fields(node: &Node, names: &[&str], predicate: impl Fn(&Node) -> bool) -> bool {
    container(node)
        && unique_fields(node, |field| {
            plain_field(field) && names.contains(&field.name.as_str()) && predicate(field)
        })
}

fn unique_fields(node: &Node, predicate: impl Fn(&Node) -> bool) -> bool {
    let mut names = BTreeSet::new();
    node.children
        .iter()
        .all(|field| names.insert(field.name.as_str()) && predicate(field))
}
