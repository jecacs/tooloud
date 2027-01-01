//! The independent instrument setup and diagnostics for one GP track.

use super::*;

pub(in crate::import::gp) const STANDARD_TUNING: [u8; 6] = [64, 59, 55, 50, 45, 40];

pub(super) struct Track<'a> {
    pub guitar: Gpif,
    pub diagrams: BTreeSet<&'a str>,
    pub checked_beats: BTreeMap<&'a str, Beat>,
    pub chord_label_occurrences: usize,
    pub legacy_bank: Option<&'a str>,
    pub losses: BTreeMap<&'static str, Location>,
    pub vibrato: Vibrato,
}

impl Track<'_> {
    pub fn describe_chord_omissions(&mut self) {
        if self.chord_label_occurrences > 1
            && let Some(notice) = self
                .guitar
                .review
                .warnings
                .iter_mut()
                .find(|issue| issue.code == "gpChordDisplay")
        {
            notice.message = format!(
                "The editor keeps the sounded notes and omits {} chord labels and their diagram artwork.",
                self.chord_label_occurrences,
            );
        }
    }

    /// Names every gesture declared so far in the track's one vibrato loss,
    /// which keeps the place and location of the first declaration.
    pub fn name_vibrato(&mut self, declared: Vibrato) {
        if declared == self.vibrato {
            return;
        }
        self.vibrato = declared;
        let mut losses = self.guitar.review.losses.iter_mut();
        if let Some(issue) = losses.find(|issue| issue.code == "gpVibrato") {
            issue.message = declared.message();
        }
    }
}

/// The vibrato a track declares on its notes and on its beats.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Vibrato {
    pub note: Strengths,
    pub tremolo_bar: Strengths,
}

impl Vibrato {
    fn message(self) -> String {
        let gestures: Vec<_> = [
            ("note vibrato", self.note),
            ("tremolo-bar vibrato", self.tremolo_bar),
        ]
        .into_iter()
        .filter_map(|(gesture, strengths)| Some(format!("{gesture} ({})", strengths.names()?)))
        .collect();
        format!(
            "This track declares {}. These markings are outside the editable profile for this file. The location shows the first recognized vibrato declaration.",
            gestures.join(" and ")
        )
    }
}

/// The recognized strengths of one gesture. Competing declarations keep both.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Strengths {
    slight: bool,
    wide: bool,
}

impl Strengths {
    pub fn declare(&mut self, strength: &str) {
        self.slight |= strength == "Slight";
        self.wide |= strength == "Wide";
    }

    pub fn merge(&mut self, other: Self) {
        self.slight |= other.slight;
        self.wide |= other.wide;
    }

    fn names(self) -> Option<&'static str> {
        match (self.slight, self.wide) {
            (false, false) => None,
            (true, false) => Some("Slight"),
            (false, true) => Some("Wide"),
            (true, true) => Some("Slight, Wide"),
        }
    }
}

pub(super) fn read(
    track: &Node,
    track_location: Location,
    format: SourceFormat,
    explicit_modern_version: bool,
    multipart: bool,
) -> Result<Track<'_>, Issue> {
    let identified = modern::identified(format);
    let gpx = format == SourceFormat::Gp6;
    let staff_location = Location {
        staff: 1,
        ..track_location
    };
    let mut losses = BTreeSet::new();
    let mut review = Review::default();
    if multipart {
        let mut fields = BTreeSet::new();
        if track
            .children
            .iter()
            .any(|field| !fields.insert(&field.name))
        {
            return Err(problem(
                "gpStructure",
                "A GP guitar repeats a unique track setting.",
            ));
        }
    }
    let explicit_gp8 = format == SourceFormat::Gp8 && explicit_modern_version;
    let repeated_overdrive_settings = explicit_gp8 && modern::repeated_overdrive_settings(track);
    let MidiProfile {
        program,
        modern_preset,
        ordinary_program,
        pick_midi_routing,
    } = program(
        track,
        &mut losses,
        &mut review,
        track_location,
        format,
        explicit_gp8 && !repeated_overdrive_settings,
    )?;
    let overdrive_preset = explicit_gp8 && program == 29 && modern_preset;
    extras_with(
        track,
        &[
            "Name",
            "ShortName",
            "Transpose",
            "PartSounding",
            "GeneralMidi",
            "MidiConnection",
            "MIDISettings",
            "Sounds",
            "Staves",
        ],
        &mut losses,
        "GP track settings, effects, lyrics or playback state are outside the notation profile.",
        |field| {
            if gpx && field.name == "Properties" {
                return true;
            }
            if !identified
                || repeated_overdrive_settings
                    && matches!(field.name.as_str(), "InstrumentSet" | "Automations")
                || !modern::track(field, track, format, overdrive_preset, program)
            {
                return false;
            }
            if modern::track_layout(&field.name) {
                modern::omit(
                    &mut review,
                    "gpTrackLayout",
                    "The editor leaves track layout, display settings and empty lyric slots behind.",
                    track_location,
                );
            } else {
                modern::omit(
                    &mut review,
                    "gpStaticSound",
                    "The editor leaves the original guitar preset and static mixer settings behind.",
                    track_location,
                );
            }
            true
        },
    );
    let output_label = multipart.then(|| format!("Guitar {}", track_location.part));
    let mut renamed = false;
    for field in ["Name", "ShortName"] {
        if let Some(label) = optional(track, field)? {
            if multipart && !plain_field(label) {
                return Err(problem(
                    "gpTrackLabel",
                    "A GP track label must be plain text.",
                ));
            }
            let published = output_label.as_deref().unwrap_or("Guitar");
            renamed |= !label.text().is_empty() && label.text() != published;
        }
    }
    if renamed {
        let detail = if multipart {
            "The editor uses its numbered Guitar label in place of the source track label."
        } else {
            "The editor leaves the original track label behind."
        };
        review
            .warnings
            .push(problem("gpTrackLabel", detail).at(track_location));
    }
    let transpose = optional(track, "Transpose")?;
    let part_sounding = optional(track, "PartSounding")?;
    if transpose.is_none() && !gpx
        || transpose.is_some_and(|node| !plain_container(node, &["Octave", "Chromatic"]))
        || part_sounding
            .is_some_and(|node| !plain_container(node, &["NominalKey", "TranspositionPitch"]))
        || transpose
            .map(|node| {
                Ok::<_, Issue>((
                    integer::<i8>(node, "Octave")?,
                    integer::<i8>(node, "Chromatic")?,
                ))
            })
            .transpose()?
            .is_some_and(|value| value != (-1, 0))
        || gpx && part_sounding.is_none()
        || part_sounding
            .map(|node| {
                Ok::<_, Issue>((
                    required(node, "NominalKey")?.text(),
                    integer::<i8>(node, "TranspositionPitch")?,
                ))
            })
            .transpose()?
            .is_some_and(|value| value != ("C", -12))
    {
        return Err(problem("gpTranspose", "GP guitar needs consistent octave-down written transposition and neutral key transposition.").at(track_location));
    }
    let properties = if gpx {
        if optional(track, "Staves")?.is_some() {
            return Err(problem(
                "gpStaff",
                "GP6 staff and track properties must identify one unambiguous guitar.",
            ));
        }
        required(track, "Properties")?
    } else {
        let staves = required(track, "Staves")?;
        let [staff] = staves.children.as_slice() else {
            return Err(problem("gpStaff", "GP guitar needs one declared staff."));
        };
        if staff.name != "Staff" {
            return Err(problem("gpStaff", "GP guitar needs one declared staff."));
        }
        extras(
            staff,
            &["Properties"],
            &mut losses,
            "GP staff markings are outside the editable profile.",
        );
        required(staff, "Properties")?
    };
    let tuning_field = property(properties, "Tuning")?
        .ok_or_else(|| problem("missingTuning", "GP guitar has no explicit tuning."))?;
    let pitches = required(tuning_field, "Pitches")?;
    let tuning = pitches
        .text()
        .split_whitespace()
        .map(str::parse::<u8>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| {
            problem(
                "invalidTuning",
                "The GP tuning must name a MIDI value for every open string.",
            )
        })?;
    let capo_field = property(properties, "CapoFret")?;
    let fret_field = property(properties, "FretCount")?;
    let checked_electric = !multipart
        && overdrive_preset
        && GpElectricSetup::supports_tuning(&tuning)
        && !properties.has_attributes()
        && properties.text().is_empty()
        && tuning_field.has_only_attribute("name")
        && plain_field(pitches)
        && setup_setting(capo_field, "Fret") == Some("0")
        && setup_setting(fret_field, "Number") == Some("24")
        && setup_setting(property(properties, "PartialCapoFret")?, "Fret") == Some("0")
        && setup_setting(property(properties, "PartialCapoStringFlags")?, "Bitset")
            .is_some_and(|mask| GpElectricSetup::zero_mask(mask, tuning.len()));
    if !checked_electric && (tuning.len() != 6 || tuning.iter().any(|pitch| *pitch > 127)) {
        return Err(problem(
            "invalidTuning",
            "The GP tuning needs six MIDI pitches or a checked GP8 electric setup with seven to nine strings.",
        ));
    }
    let strings = tuning.len();
    let tuning = tuning.into_iter().rev().collect();
    let capo = capo_field
        .map(|node| integer(node, "Fret"))
        .transpose()?
        .unwrap_or(0);
    let fret_count = fret_field.map(|node| integer(node, "Number")).transpose()?;
    let mut property_names = BTreeSet::new();
    for field in &properties.children {
        let name = field.attribute("name");
        if !property_names.insert((field.name.as_str(), name)) {
            return Err(problem(
                "gpStructure",
                "A GP guitar repeats a unique staff property.",
            )
            .at(staff_location));
        }
        let supported = match name {
            Some("Tuning") if field.name == "Property" => {
                !identified || modern::tuning(field, &mut review, staff_location)
            }
            Some("CapoFret") if field.name == "Property" => plain_property(field, "Fret"),
            _ if identified && modern::staff_property(field, fret_count, strings) => {
                modern::omit(
                    &mut review,
                    "gpStaffLayout",
                    "The editor leaves the source staff and tuning display settings behind.",
                    staff_location,
                );
                true
            }
            _ => false,
        };
        if !supported {
            losses.insert("GP staff properties such as fret count or partial capo are outside the editable profile.");
        }
    }
    if multipart && (capo != 0 || tuning != STANDARD_TUNING) {
        return Err(problem(
            "gpTrackSetup",
            "A GP guitar in a multipart score needs six standard-tuned strings and no capo.",
        )
        .at(staff_location));
    }
    let diagrams = if identified {
        modern::diagrams(properties, strings)?
    } else {
        BTreeSet::new()
    };
    let has_diagram_catalog = properties.children.iter().any(|property| {
        property.name == "Property"
            && matches!(
                property.attribute("name"),
                Some(
                    "ChordCollection"
                        | "DiagramCollection"
                        | "ChordWorkingSet"
                        | "DiagramWorkingSet"
                )
            )
            && property
                .child("Items")
                .is_some_and(|items| !items.children.is_empty())
    });
    let legacy_bank = if gpx {
        optional(track, "RSE")?
            .and_then(|rse| rse.child("Bank"))
            .map(Node::text)
    } else {
        None
    };
    Ok(Track {
        guitar: Gpif {
            tuning,
            capo,
            program,
            checked_electric,
            ordinary_program,
            pick_midi_routing,
            exact_vibrato_declarations: false,
            exact_transition_declarations: false,
            exact_bend_declarations: false,
            exact_pick_declarations: false,
            pick_eligible_fields: true,
            pick_loss_indices: Vec::new(),
            padded_beaming_loss_indices: Vec::new(),
            beat_text_loss_indices: Vec::new(),
            annotation_fields: true,
            text_declarations: 0,
            exact_beat_text_declarations: false,
            pick_static_sound: None,
            has_diagram_catalog,
            has_competing_pick_techniques: false,
            has_unchecked_minor_key: false,
            pickup: false,
            bars: Vec::new(),
            review,
        },
        diagrams,
        checked_beats: BTreeMap::new(),
        chord_label_occurrences: 0,
        legacy_bank,
        losses: losses
            .into_iter()
            .map(|message| (message, track_location))
            .collect(),
        vibrato: Vibrato::default(),
    })
}

fn setup_setting<'a>(property: Option<&'a Node>, field: &str) -> Option<&'a str> {
    property
        .filter(|node| node.has_only_attribute("name") && plain_property(node, field))
        .and_then(|node| node.child(field))
        .map(Node::text)
}

struct MidiProfile {
    program: u8,
    modern_preset: bool,
    ordinary_program: bool,
    pick_midi_routing: Option<bool>,
}

fn program(
    track: &Node,
    losses: &mut BTreeSet<&'static str>,
    review: &mut Review,
    location: Location,
    format: SourceFormat,
    allow_overdrive: bool,
) -> Result<MidiProfile, Issue> {
    let mut declared = BTreeSet::new();
    let mut canonical_acoustic = true;
    let mut nondefault_route = false;
    let mut pick_routing_valid = true;
    for name in ["GeneralMidi", "MidiConnection", "MIDISettings"] {
        if let Some(node) = optional(track, name)? {
            if node.attribute("table") == Some("Percussion") {
                return Err(problem(
                    "gpInstrument",
                    "The declared GP instrument is percussion.",
                ));
            }
            let scalar = |field: &str| {
                let setting = optional(node, field)?;
                if setting.is_some_and(|setting| !plain_field(setting)) {
                    return Err(problem(
                        "gpMidiSetting",
                        format!("The GP MIDI {field} setting must be a plain value."),
                    )
                    .at(location));
                }
                Ok(setting)
            };
            if let Some(setting) = scalar("Program")? {
                declared.insert(integer::<u8>(node, "Program")?);
                canonical_acoustic &= matches!(setting.text(), "24" | "25");
            }
            // alphaTab's PlaybackInformation defaults are port 1, channels 0.
            for (field, default) in [("Port", 1), ("PrimaryChannel", 0), ("SecondaryChannel", 0)] {
                if let Some(setting) = scalar(field)? {
                    let text = setting.text();
                    nondefault_route |= text.parse::<i64>() != Ok(default);
                    // The ordinary importer stays permissive about omitted MIDI
                    // routing. Admission with an exact written proof checks it.
                    pick_routing_valid &= !setting.has_marked_text()
                        && text.bytes().all(|byte| byte.is_ascii_digit())
                        && text.parse::<u32>().is_ok();
                }
            }
            let basic_fields = [
                "Program",
                "Port",
                "PrimaryChannel",
                "SecondaryChannel",
                "ForeOneChannelPerString",
            ];
            let fields = if name == "MidiConnection"
                || format == SourceFormat::Gp6 && name == "GeneralMidi"
            {
                if let Some(flag) = scalar("ForeOneChannelPerString")? {
                    if !matches!(flag.text(), "true" | "false") {
                        return Err(problem(
                            "gpMidiRouting",
                            "The GP per-string channel setting must be true or false.",
                        )
                        .at(location));
                    }
                    nondefault_route |= flag.text() == "true";
                    pick_routing_valid &= !flag.has_marked_text();
                }
                &basic_fields[..]
            } else {
                &basic_fields[..4]
            };
            extras(
                node,
                fields,
                losses,
                "GP MIDI settings beyond the declared instrument program are outside the notation profile.",
            );
        }
    }
    let mut modern_preset = false;
    if let Some(sounds) = optional(track, "Sounds")? {
        for sound in &sounds.children {
            if sound.name == "Sound"
                && let Some(midi) = optional(sound, "MIDI")?
            {
                let setting = required(midi, "Program")?;
                declared.insert(integer::<u8>(midi, "Program")?);
                canonical_acoustic &= plain_field(setting) && matches!(setting.text(), "24" | "25");
            }
        }
        if !plain_sound_metadata(sounds, review, location)? {
            modern_preset = modern::identified(format)
                && !sounds.has_attributes()
                && sounds.text().is_empty()
                && matches!(sounds.children.as_slice(), [sound] if sound.name == "Sound"
                    && modern::modern_sound(sound, track, format, allow_overdrive));
            if modern_preset {
                if sounds.children[0].children.iter().any(|field| {
                    matches!(field.name.as_str(), "Name" | "Label") && !field.text().is_empty()
                }) {
                    modern::omit(
                        review,
                        "gpSoundLabel",
                        "The editor leaves the original guitar preset label behind.",
                        location,
                    );
                }
                modern::omit(
                    review,
                    "gpStaticSound",
                    "The editor leaves the original guitar preset and static mixer settings behind.",
                    location,
                );
            } else {
                losses.insert("GP sound definitions beyond one plain MIDI preset are outside the notation profile.");
            }
        }
    }
    let Some(program) = declared.first().copied() else {
        return Err(problem(
            "gpInstrument",
            "The GP file does not declare a guitar instrument program.",
        ));
    };
    if declared.len() != 1 || !(24..=31).contains(&program) {
        return Err(problem(
            "gpInstrument",
            "The GP file has conflicting or unsupported instrument programs.",
        ));
    }
    if program != 24 {
        review.warnings.push(problem("gpMidiProgram", format!("The editor keeps the guitar notation and leaves source MIDI program {program} behind.")).at(location));
    }
    if nondefault_route {
        review.warnings.push(
            problem(
                "gpMidiRouting",
                "The editor leaves the source MIDI port, channel and per-string routing settings behind.",
            )
            .at(location),
        );
    }
    Ok(MidiProfile {
        program,
        modern_preset,
        ordinary_program: canonical_acoustic,
        pick_midi_routing: pick_routing_valid.then_some(nondefault_route),
    })
}

fn plain_sound_metadata(
    sounds: &Node,
    review: &mut Review,
    location: Location,
) -> Result<bool, Issue> {
    let [sound] = sounds.children.as_slice() else {
        return Ok(false);
    };
    if sound.name != "Sound"
        || sounds.has_attributes()
        || !sounds.text().is_empty()
        || sound.has_attributes()
        || !sound.text().is_empty()
        || sound
            .children
            .iter()
            .any(|field| !matches!(field.name.as_str(), "Name" | "MIDI"))
    {
        return Ok(false);
    }
    let Some(midi) = optional(sound, "MIDI")? else {
        return Ok(false);
    };
    let label = optional(sound, "Name")?;
    if label.is_some_and(|field| !plain_field(field))
        || midi.has_attributes()
        || !midi.text().is_empty()
        || midi.children.iter().any(|field| {
            !matches!(field.name.as_str(), "Program" | "MSB" | "LSB") || !plain_field(field)
        })
    {
        return Ok(false);
    }
    let mut nondefault_bank = false;
    for key in ["MSB", "LSB"] {
        if let Some(field) = optional(midi, key)? {
            let value = field
                .text()
                .parse::<u8>()
                .ok()
                .filter(|value| *value <= 127)
                .ok_or_else(|| {
                    problem(
                        "gpMidiBank",
                        "A GP MIDI bank value must be between 0 and 127.",
                    )
                    .at(location)
                })?;
            nondefault_bank |= value != 0;
        }
    }
    if nondefault_bank {
        review.warnings.push(
            problem(
                "gpMidiBank",
                "The editor leaves the source MIDI bank setting behind.",
            )
            .at(location),
        );
    }
    if label.is_some_and(|name| !matches!(name.text(), "" | "Guitar")) {
        review.warnings.push(
            problem(
                "gpSoundLabel",
                "The editor leaves the source MIDI sound label behind.",
            )
            .at(location),
        );
    }
    Ok(true)
}
