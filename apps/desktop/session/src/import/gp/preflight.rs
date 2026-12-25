//! The GPIF source facts that must survive alphaTab's projection unchanged.

use std::collections::{BTreeMap, BTreeSet};

use librecompose_project_core::Rational;

use super::super::{
    Issue, Location, Source, SourceFormat,
    build::{DynamicData, GpQualification},
    xml::Node,
};
use super::modern::BarLayer;
use super::{MAX_PROJECTION, Pitch, Review, modern, problem};

pub(super) struct Gpif {
    pub tuning: Vec<u8>,
    pub capo: u8,
    pub program: u8,
    pub pickup: bool,
    pub bars: Vec<Bar>,
    pub review: Review,
}

impl Gpif {
    pub(super) fn qualification(&self, format: SourceFormat) -> Option<GpQualification> {
        if !modern::identified(format) || self.capo != 0 || self.tuning != [64, 59, 55, 50, 45, 40]
        {
            return None;
        }
        let mut tempos = self
            .bars
            .iter()
            .enumerate()
            .flat_map(|(bar, source)| source.tempos.iter().map(move |tempo| (bar, tempo)));
        let opening_quarter_bpm = match (tempos.next(), tempos.next()) {
            (None, None) => None,
            (Some((0, mark)), None) if mark.ratio == Rational::ZERO => Some(mark.bpm),
            _ => return None,
        };
        let beats = || self.bars.iter().flat_map(|bar| &bar.beats);
        let dynamics = if let Some(dynamic) = beats().find_map(|beat| beat.dynamic) {
            let mut count = 0u32;
            for beat in beats() {
                match beat.dynamic {
                    Some(current) if current == dynamic => count += 1,
                    None if beat.notes.is_empty() => (),
                    _ => return None,
                }
            }
            Some((dynamic, count))
        } else {
            None
        };
        Some(GpQualification {
            format,
            opening_quarter_bpm,
            dynamics,
            final_trailing_gap: false,
        })
    }
}

pub(super) struct Bar {
    pub meter: [u8; 2],
    pub key: i8,
    pub minor: bool,
    pub repeat_start: bool,
    pub repeat_count: u8,
    pub beats: Vec<Beat>,
    pub tempos: Vec<Tempo>,
}

pub(super) struct Beat {
    pub rhythm: Rhythm,
    pub notes: Vec<Note>,
    pub dynamic: Option<DynamicData>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Rhythm {
    pub base: u16,
    pub dots: u8,
    pub tuplet: Option<[u16; 2]>,
}

pub(super) struct Note {
    pub string: u8,
    pub fret: u8,
    pub midi: Option<u8>,
    pub concert: Option<Pitch>,
    pub written: Option<Pitch>,
}

pub(super) struct Tempo {
    pub ratio: Rational,
    pub bpm: u16,
}

pub(super) fn version(root: &Node, source: &mut Source) -> Result<(), Issue> {
    if root.name != "GPIF" {
        return Err(problem(
            "gpPayload",
            "Content/score.gpif needs a GPIF root.",
        ));
    }
    let gpx = source.format == SourceFormat::Gp6;
    let version_node = optional(root, "GPVersion")?;
    let encoding_node = optional(root, "Encoding")?;
    let encoding = encoding_node
        .map(|node| optional(node, "EncodingDescription"))
        .transpose()?
        .flatten();
    if version_node.is_some_and(|node| !plain_field(node))
        || encoding_node.is_some_and(|node| !plain_container(node, &["EncodingDescription"]))
    {
        return Err(problem(
            "gpVersion",
            "The GPIF declarations must contain plain version and encoding fields.",
        ));
    }
    let version = version_node.map(Node::text);
    let encoding = encoding.map(Node::text);
    let declared_major = version.and_then(|value| {
        (value.len() <= 24
            && value.split('.').all(|segment| {
                !segment.is_empty() && segment.bytes().all(|byte| byte.is_ascii_digit())
            }))
        .then(|| value.split('.').next().unwrap_or_default())
    });
    if version.is_some() && declared_major.is_none() {
        return Err(problem(
            "gpVersion",
            "This file declares an unsupported GPIF version.",
        ));
    }
    let encoded_major = match encoding {
        Some("GP6") => Some("6"),
        Some("GP7") => Some("7"),
        Some("GP8") => Some("8"),
        Some(_) => {
            return Err(problem(
                "gpVersion",
                "This file declares an unsupported GPIF encoding.",
            ));
        }
        None => None,
    };
    if declared_major.is_some() && encoded_major.is_some() && declared_major != encoded_major {
        return Err(problem(
            "gpVersionConflict",
            "GPIF version and encoding declarations disagree.",
        ));
    }
    let major = declared_major.or(encoded_major);
    if gpx && !matches!(major, Some("6") | None) || !gpx && !matches!(major, Some("7" | "8") | None)
    {
        return Err(problem(
            "gpVersionConflict",
            "The GPIF declarations disagree with the identified container.",
        ));
    }
    source.format = match major {
        _ if gpx => SourceFormat::Gp6,
        Some("7") => SourceFormat::Gp7,
        Some("8") => SourceFormat::Gp8,
        _ => SourceFormat::GpFamily,
    };
    source.version = version.map(str::to_owned);
    Ok(())
}

pub(super) fn check(root: &Node, format: SourceFormat) -> Result<Gpif, Issue> {
    let identified = modern::identified(format);
    let gpx = format == SourceFormat::Gp6;
    let mut losses = BTreeSet::new();
    let mut review = Review::default();
    let mut let_ring = None;
    extras_with(
        root,
        &[
            "GPVersion",
            "GPRevision",
            "Encoding",
            "MasterTrack",
            "Tracks",
            "MasterBars",
            "Bars",
            "Voices",
            "Beats",
            "Notes",
            "Rhythms",
        ],
        &mut losses,
        "The GPIF contains score metadata, presentation or assets outside the editable profile.",
        |field| {
            if identified && modern::root(field) {
                modern::omit(
                    &mut review,
                    "gpScoreLayout",
                    "The editor leaves page layout and score presentation metadata behind.",
                    Location::default(),
                );
                true
            } else {
                false
            }
        },
    );
    let master = required(root, "MasterTrack")?;
    extras_with(
        master,
        &["Tracks", "Automations", "Anacrusis"],
        &mut losses,
        "The GP master track contains controls outside the notation profile.",
        |field| {
            if identified && modern::master(field) {
                modern::omit(
                    &mut review,
                    "gpStaticSound",
                    "The editor leaves the original guitar preset and static mixer settings behind.",
                    Location::default(),
                );
                true
            } else {
                false
            }
        },
    );
    let track_id = exactly_one(
        refs(master, "Tracks")?,
        "GP master track needs one guitar track.",
    )?;
    let tracks = by_id(required(root, "Tracks")?, "Track")?;
    if tracks.len() != 1 {
        return Err(problem(
            "gpTrack",
            "The bounded GP profile supports one guitar track.",
        ));
    }
    let track = lookup(&tracks, track_id)?;
    let track_location = Location {
        part: 1,
        ..Location::default()
    };
    let staff_location = Location {
        staff: 1,
        ..track_location
    };
    let program = program(track, &mut losses, &mut review, track_location, format)?;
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
            if !identified || !modern::track(field, track, format, program) {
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
    let mut renamed = false;
    for field in ["Name", "ShortName"] {
        renamed |=
            optional(track, field)?.is_some_and(|label| !matches!(label.text(), "" | "Guitar"));
    }
    if renamed {
        review.warnings.push(
            problem(
                "gpTrackLabel",
                "The editor uses its Guitar label in place of the source track label.",
            )
            .at(track_location),
        );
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
        let staff = exactly_one(
            staves.children.iter(),
            "GP guitar needs one declared staff.",
        )?;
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
    let tuning = required(tuning_field, "Pitches")?
        .text()
        .split_whitespace()
        .map(str::parse::<u8>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| {
            problem(
                "invalidTuning",
                "The GP tuning must name MIDI values for six open strings.",
            )
        })?;
    if tuning.len() != 6 || tuning.iter().any(|pitch| *pitch > 127) {
        return Err(problem(
            "invalidTuning",
            "The GP tuning must name MIDI values for six open strings.",
        ));
    }
    let tuning = tuning.into_iter().rev().collect();
    let capo = property(properties, "CapoFret")?
        .map(|node| integer(node, "Fret"))
        .transpose()?
        .unwrap_or(0);
    let fret_count = property(properties, "FretCount")?
        .map(|node| integer(node, "Number"))
        .transpose()?;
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
            _ if identified && modern::staff_property(field, fret_count) => {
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
    let diagrams = if identified {
        modern::diagrams(properties)?
    } else {
        BTreeSet::new()
    };
    let legacy_bank = if gpx {
        optional(track, "RSE")?
            .and_then(|rse| rse.child("Bank"))
            .map(Node::text)
    } else {
        None
    };
    let rhythm_nodes = by_id(required(root, "Rhythms")?, "Rhythm")?;
    let beat_nodes = by_id(required(root, "Beats")?, "Beat")?;
    let note_nodes = by_id(required(root, "Notes")?, "Note")?;
    let bar_nodes = by_id(required(root, "Bars")?, "Bar")?;
    let voice_nodes = by_id(required(root, "Voices")?, "Voice")?;
    let master_bars = required(root, "MasterBars")?;
    if master_bars.children.is_empty() || master_bars.children.len() > 1024 {
        return Err(problem(
            "gpBars",
            "The GP score needs between 1 and 1024 master bars.",
        ));
    }
    let mut tempos = tempos(
        master,
        master_bars.children.len(),
        &mut losses,
        &mut review,
        identified,
    )?;
    let mut count = 0usize;
    let mut referenced_bars = BTreeSet::new();
    let mut referenced_voices = BTreeSet::new();
    let mut referenced_beats = BTreeSet::new();
    let mut referenced_notes = BTreeSet::new();
    let mut referenced_rhythms = BTreeSet::new();
    let mut bars = Vec::with_capacity(master_bars.children.len());
    for (index, node) in master_bars.children.iter().enumerate() {
        if node.name != "MasterBar" {
            return Err(problem(
                "gpBars",
                "The GP master bar list has an unexpected entry.",
            ));
        }
        let bar_location = Location {
            measure: index as u16 + 1,
            ..staff_location
        };
        extras_with(
            node,
            &["Key", "Time", "Bars", "Repeat"],
            &mut losses,
            "GP bar markings or navigation beyond ordinary repeats are outside the editable profile.",
            |field| {
                layout_metadata(
                    field,
                    identified,
                    BarLayer::Master,
                    &mut review,
                    bar_location,
                )
            },
        );
        let time = required(node, "Time")?
            .text()
            .split_once('/')
            .ok_or_else(|| problem("gpMeter", "A GP bar has an invalid time signature."))?;
        let meter = [time.0.parse::<u8>(), time.1.parse::<u8>()];
        let [Ok(numerator), Ok(denominator)] = meter else {
            return Err(problem(
                "gpMeter",
                "A GP bar has an invalid time signature.",
            ));
        };
        let key = required(node, "Key")?;
        let minor = match required(key, "Mode")?.text() {
            "Major" | "major" => false,
            "Minor" | "minor" => true,
            _ => {
                return Err(problem(
                    "gpKey",
                    "A GP bar does not declare a supported key mode.",
                ));
            }
        };
        if identified {
            extras_with(
                key,
                &["AccidentalCount", "Mode"],
                &mut losses,
                "GP key settings change accidentals outside the editable profile.",
                |field| {
                    let display = field.name == "TransposeAs"
                        && plain_field(field)
                        && matches!(field.text(), "Sharps" | "Flats");
                    if display {
                        modern::omit(
                            &mut review,
                            "gpKeyDisplay",
                            "The editor leaves the source preference for drawing a transposed key signature behind.",
                            bar_location,
                        );
                    }
                    display
                },
            );
            let _ = optional(key, "TransposeAs")?;
        }
        let key = integer(key, "AccidentalCount")?;
        let (repeat_start, repeat_count) = repeat(node)?;
        let bar_id = exactly_one(refs(node, "Bars")?, "A GP master bar needs one staff bar.")?;
        if !referenced_bars.insert(bar_id) {
            return Err(problem(
                "gpBarReuse",
                "A GP staff bar is referenced more than once.",
            ));
        }
        let bar = lookup(&bar_nodes, bar_id)?;
        extras_with(
            bar,
            &["Clef", "Voices"],
            &mut losses,
            "GP staff-bar markings are outside the editable profile.",
            |field| {
                layout_metadata(
                    field,
                    identified,
                    BarLayer::Staff,
                    &mut review,
                    bar_location,
                )
            },
        );
        if required(bar, "Clef")?.text() != "G2" {
            return Err(problem("gpClef", "The GP guitar needs a treble clef."));
        }
        let mut voices = refs(bar, "Voices")?;
        let voice_id = voices
            .next()
            .filter(|id| *id != "-1")
            .ok_or_else(|| problem("gpVoice", "GP guitar needs voice 1 in every bar."))?;
        if voices.any(|id| id != "-1") || !referenced_voices.insert(voice_id) {
            return Err(problem(
                "gpVoice",
                "The GP score needs one independent voice per bar.",
            ));
        }
        let voice = lookup(&voice_nodes, voice_id)?;
        extras(
            voice,
            &["Beats"],
            &mut losses,
            "GP voice markings are outside the editable profile.",
        );
        let mut beats = Vec::new();
        for (beat_index, beat_id) in refs(voice, "Beats")?.enumerate() {
            let location = Location {
                part: 1,
                staff: 1,
                voice: 1,
                measure: index as u16 + 1,
                element: beat_index as u32 + 1,
            };
            count += 1;
            if count > MAX_PROJECTION {
                return Err(problem(
                    "gpProjectionLimit",
                    "The GP source expands to too many beats and notes.",
                ));
            }
            referenced_beats.insert(beat_id);
            let beat_node = lookup(&beat_nodes, beat_id)?;
            let rhythm_id = required(beat_node, "Rhythm")?
                .attribute("ref")
                .ok_or_else(|| problem("gpRhythm", "A GP beat is missing its rhythm reference."))?;
            referenced_rhythms.insert(rhythm_id);
            let rhythm = read_rhythm(lookup(&rhythm_nodes, rhythm_id)?, &mut losses)?;
            extras_with(
                beat_node,
                &["Rhythm", "Notes", "Dynamic"],
                &mut losses,
                "GP beat techniques, effects or formatting beyond written dynamics are outside the editable profile.",
                |field| {
                    if !identified {
                        return false;
                    }
                    if field.name == "Chord" {
                        return true;
                    }
                    if !modern::beat(field, legacy_bank) {
                        return false;
                    }
                    if matches!(field.name.as_str(), "Bank" | "Properties") {
                        modern::omit(
                            &mut review,
                            "gpStaticSound",
                            "The editor leaves the original guitar preset and static mixer settings behind.",
                            location,
                        );
                    } else {
                        modern::omit(
                            &mut review,
                            "gpBarLayout",
                            "The editor leaves source scale, beaming and stem layout behind.",
                            location,
                        );
                    }
                    true
                },
            );
            let dynamic = optional(beat_node, "Dynamic")?
                .map(read_dynamic)
                .transpose()?;
            let mut notes = Vec::new();
            if let Some(note_refs) = optional(beat_node, "Notes")? {
                let mut in_beat = BTreeSet::new();
                for note_id in note_refs.text().split_whitespace() {
                    if !in_beat.insert(note_id) {
                        return Err(problem(
                            "gpNoteReuse",
                            "A GP note is referenced twice in one beat.",
                        ));
                    }
                    count += 1;
                    if count > MAX_PROJECTION {
                        return Err(problem(
                            "gpProjectionLimit",
                            "The GP source expands to too many beats and notes.",
                        ));
                    }
                    referenced_notes.insert(note_id);
                    let note = lookup(&note_nodes, note_id)?;
                    if optional(note, "LetRing")?.is_some() {
                        let_ring.get_or_insert(location);
                    }
                    let parsed =
                        read_note(note, &mut losses, gpx).map_err(|issue| issue.at(location))?;
                    if gpx && parsed.concert.is_none() && parsed.written.is_none() {
                        modern::omit(
                            &mut review,
                            "gpInferredSpelling",
                            "Written spelling is derived from the GP6 stop and key when the source supplies no separate spelling.",
                            location,
                        );
                    }
                    notes.push(parsed);
                }
            }
            if identified
                && let Some(chord) =
                    optional(beat_node, "Chord").map_err(|issue| issue.at(location))?
            {
                if !plain_field(chord) || !diagrams.contains(chord.text()) || notes.is_empty() {
                    return Err(problem(
                        "gpChordReference",
                        "A GP chord diagram needs one resolved ID and independent sounded notes.",
                    )
                    .at(location));
                }
                modern::omit(
                    &mut review,
                    "gpChordDisplay",
                    "The editor keeps the sounded notes and omits the chord label and diagram artwork.",
                    location,
                );
            }
            beats.push(Beat {
                rhythm,
                notes,
                dynamic,
            });
        }
        bars.push(Bar {
            meter: [numerator, denominator],
            key,
            minor,
            repeat_start,
            repeat_count,
            beats,
            tempos: std::mem::take(&mut tempos[index]),
        });
    }
    if referenced_bars.len() != bar_nodes.len()
        || referenced_voices.len() != voice_nodes.len()
        || referenced_beats.len() != beat_nodes.len()
        || referenced_notes.len() != note_nodes.len()
        || referenced_rhythms.len() != rhythm_nodes.len()
    {
        losses.insert(
            "The GPIF contains unreferenced score definitions outside the projected score.",
        );
    }
    if let Some(location) = let_ring {
        review.losses.push(
            problem(
                "gpLetRing",
                "The source uses the let ring technique, which the editor cannot represent.",
            )
            .at(location),
        );
    }
    review.losses.extend(
        losses
            .into_iter()
            .map(|message| problem("gpProfile", message)),
    );
    Ok(Gpif {
        tuning,
        capo,
        program,
        bars,
        pickup: optional(master, "Anacrusis")?.is_some(),
        review,
    })
}

fn program(
    track: &Node,
    losses: &mut BTreeSet<&'static str>,
    review: &mut Review,
    location: Location,
    format: SourceFormat,
) -> Result<u8, Issue> {
    let mut declared = BTreeSet::new();
    let mut nondefault_route = false;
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
            if scalar("Program")?.is_some() {
                declared.insert(integer::<u8>(node, "Program")?);
            }
            // alphaTab's PlaybackInformation defaults are port 1, channels 0.
            for (field, default) in [("Port", 1), ("PrimaryChannel", 0), ("SecondaryChannel", 0)] {
                nondefault_route |= scalar(field)?
                    .is_some_and(|setting| setting.text().parse::<i64>() != Ok(default));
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
    if let Some(sounds) = optional(track, "Sounds")? {
        for sound in &sounds.children {
            if sound.name == "Sound"
                && let Some(midi) = optional(sound, "MIDI")?
            {
                declared.insert(integer::<u8>(midi, "Program")?);
            }
        }
        if !plain_sound_metadata(sounds, review, location)? {
            let modern_preset = modern::identified(format)
                && !sounds.has_attributes()
                && sounds.text().is_empty()
                && matches!(sounds.children.as_slice(), [sound] if sound.name == "Sound" && modern::modern_sound(sound));
            if modern_preset {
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
    Ok(program)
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

pub(super) fn plain_field(node: &Node) -> bool {
    node.children.is_empty() && !node.has_attributes()
}

fn repeat(bar: &Node) -> Result<(bool, u8), Issue> {
    let Some(node) = optional(bar, "Repeat")? else {
        return Ok((false, 0));
    };
    let flag = |name| match node.attribute(name) {
        Some("true") => Ok(true),
        Some("false") | None => Ok(false),
        _ => Err(problem(
            "gpRepeat",
            "The GP repeat needs an explicit start or end flag.",
        )),
    };
    let start = flag("start")?;
    let end = flag("end")?;
    if !start && !end || (!end && node.attribute("count").is_some()) {
        return Err(problem(
            "gpRepeat",
            "The GP repeat start, end and count disagree.",
        ));
    }
    let count = if end {
        node.attribute("count")
            .and_then(|count| count.parse::<u8>().ok())
            .filter(|count| *count >= 2)
            .ok_or_else(|| {
                problem(
                    "gpRepeat",
                    "A GP repeat end needs an explicit bounded repeat count.",
                )
            })?
    } else {
        0
    };
    Ok((start, count))
}

fn tempos(
    master: &Node,
    count: usize,
    losses: &mut BTreeSet<&'static str>,
    review: &mut Review,
    identified: bool,
) -> Result<Vec<Vec<Tempo>>, Issue> {
    let mut result: Vec<Vec<Tempo>> = (0..count).map(|_| Vec::new()).collect();
    let Some(automations) = optional(master, "Automations")? else {
        return Ok(result);
    };
    if identified && (automations.has_attributes() || !automations.text().is_empty()) {
        losses.insert("GP master automation carries unsupported controls.");
    }
    let mut previous = None;
    for node in &automations.children {
        if node.name != "Automation" || required(node, "Type")?.text() != "Tempo" {
            losses.insert("Non-tempo GP master automation is outside the notation profile.");
            continue;
        }
        if optional(node, "Linear")?.is_some_and(|item| item.text() != "false") {
            losses.insert("A GP tempo ramp has no equivalent step-tempo envelope.");
        }
        let presentation = optional(node, "Text")?;
        let visibility = optional(node, "Visible")?;
        if identified
            && !plain_container(
                node,
                &[
                    "Type", "Linear", "Bar", "Position", "Value", "Text", "Visible",
                ],
            )
        {
            losses.insert("A GP tempo automation carries unsupported controls.");
        }
        if !identified
            && (presentation.is_some_and(|item| !item.text().is_empty())
                || visibility.is_some_and(|item| item.text() != "true"))
            || identified && visibility.is_some_and(|item| !matches!(item.text(), "false" | "true"))
        {
            losses
                .insert("GP tempo text and visibility settings are outside the notation profile.");
        }
        let bar = integer::<usize>(node, "Bar")?;
        let Some(current) = result.get_mut(bar) else {
            return Err(problem(
                "gpTempo",
                "A GP tempo refers to a nonexistent bar.",
            ));
        };
        let location = Location {
            measure: bar as u16 + 1,
            ..Location::default()
        };
        if identified
            && (presentation.is_some_and(|field| !field.text().is_empty())
                || visibility.is_some_and(|field| field.text() == "false"))
        {
            modern::omit(
                review,
                "gpTempoLabel",
                "The editor leaves the original tempo label and any hidden-mark setting behind.",
                location,
            );
        }
        let position = decimal_ratio(required(node, "Position")?.text())
            .map_err(|issue| issue.at(location))?;
        let mut value = refs(node, "Value")?;
        let bpm = value
            .next()
            .and_then(|bpm| bpm.parse::<u16>().ok())
            .ok_or_else(|| problem("gpTempo", "GP tempo must have a whole quarter-note rate."))?;
        if value.next() != Some("2") || value.next().is_some() {
            return Err(problem(
                "gpTempo",
                "Only explicit quarter-note GP tempo units are supported.",
            ));
        }
        let point = (bar, position);
        if previous == Some(point) {
            return Err(problem(
                "gpTempo",
                "Multiple source tempos share one GP bar position.",
            )
            .at(location));
        }
        if previous.is_some_and(|last| last > point) {
            return Err(problem(
                "gpTempoOrder",
                "Source tempos must be in chronological order.",
            )
            .at(location));
        }
        previous = Some(point);
        current.push(Tempo {
            ratio: position,
            bpm,
        });
    }
    Ok(result)
}

pub(super) fn decimal_ratio(text: &str) -> Result<Rational, Issue> {
    let (integer, fraction) = text.split_once('.').unwrap_or((text, ""));
    if integer != "0" || fraction.len() > 8 || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(problem(
            "gpTempoPosition",
            "A GP tempo position must be within its bar and have at most eight decimal places.",
        ));
    }
    let numerator = if fraction.is_empty() {
        0
    } else {
        fraction
            .parse::<i64>()
            .map_err(|_| problem("gpTempoPosition", "Invalid GP tempo position."))?
    };
    Rational::new(numerator, 10u64.pow(fraction.len() as u32))
        .map_err(|error| problem("gpTempoPosition", error.to_string()))
}

fn read_rhythm(node: &Node, losses: &mut BTreeSet<&'static str>) -> Result<Rhythm, Issue> {
    extras(
        node,
        &["NoteValue", "PrimaryTuplet", "AugmentationDot"],
        losses,
        "GP compound notation values outside ordinary rhythms and primary tuplets are excluded.",
    );
    let base = match required(node, "NoteValue")?.text() {
        "Whole" => 1,
        "Half" => 2,
        "Quarter" => 4,
        "Eighth" => 8,
        "16th" => 16,
        "32nd" => 32,
        "64th" => 64,
        "128th" => 128,
        _ => {
            return Err(problem(
                "gpRhythm",
                "A GP note value is outside the supported rhythm profile.",
            ));
        }
    };
    let read = |element: &Node, name| {
        element
            .attribute(name)
            .and_then(|value| value.parse::<u16>().ok())
            .ok_or_else(|| problem("gpRhythm", "A GP rhythm modifier is invalid."))
    };
    let dots = optional(node, "AugmentationDot")?
        .map(|element| read(element, "count"))
        .transpose()?
        .unwrap_or(0);
    let dots = u8::try_from(dots)
        .map_err(|_| problem("gpRhythm", "A GP augmentation-dot count is invalid."))?;
    let tuplet = optional(node, "PrimaryTuplet")?
        .map(|element| -> Result<_, Issue> { Ok([read(element, "num")?, read(element, "den")?]) })
        .transpose()?;
    Ok(Rhythm { base, dots, tuplet })
}

fn read_note(node: &Node, losses: &mut BTreeSet<&'static str>, gpx: bool) -> Result<Note, Issue> {
    if optional(node, "Tie")?.is_some() {
        return Err(problem(
            "gpTie",
            "GP ties are outside this bounded guitar projection.",
        ));
    }
    extras(
        node,
        &["Properties", "InstrumentArticulation", "LetRing"],
        losses,
        "GP note markings or techniques outside pitches and positions are excluded.",
    );
    if optional(node, "InstrumentArticulation")?
        .is_some_and(|node| !plain_field(node) || node.text() != "0")
    {
        losses.insert("GP non-default note articulation is outside the editable profile.");
    }
    let properties = required(node, "Properties")?;
    if properties.children.iter().any(|node| {
        !matches!(
            node.attribute("name"),
            Some("String" | "Fret" | "Midi" | "ConcertPitch" | "TransposedPitch")
        )
    }) {
        losses.insert("GP note properties outside source pitch and fingering are excluded.");
    }
    let stop = |name| {
        property(properties, name)?
            .filter(|node| plain_property(node, name))
            .map(|node| integer::<u8>(node, name))
            .transpose()?
            .ok_or_else(|| problem("gpStop", "A GP note is missing its string or fret."))
    };
    let string = 6u8
        .checked_sub(stop("String")?)
        .filter(|string| *string > 0)
        .ok_or_else(|| problem("gpStop", "A GP note lies outside its six strings."))?;
    let fret = stop("Fret")?;
    let midi = property(properties, "Midi")?
        .map(|node| {
            if !plain_property(node, "Number") {
                return Err(problem(
                    "gpPitch",
                    "An encoded GP MIDI value must be a plain number.",
                ));
            }
            integer(node, "Number")
        })
        .transpose()?;
    let concert = property(properties, "ConcertPitch")?
        .map(read_pitch)
        .transpose()?;
    let written = property(properties, "TransposedPitch")?
        .map(read_pitch)
        .transpose()?;
    if (!gpx || concert.is_some() || written.is_some()) && (concert.is_none() || written.is_none())
    {
        losses.insert("The GP source omits an explicit written or concert spelling.");
    }
    Ok(Note {
        string,
        fret,
        midi,
        concert,
        written,
    })
}

fn read_pitch(property: &Node) -> Result<Pitch, Issue> {
    let node = required(property, "Pitch")?;
    if !property.text().is_empty()
        || property.children.len() != 1
        || !plain_container(node, &["Step", "Accidental", "Octave"])
    {
        return Err(problem(
            "gpPitch",
            "An encoded GP spelling must contain only step, accidental and octave.",
        ));
    }
    let step = match required(node, "Step")?.text() {
        "C" => 'C',
        "D" => 'D',
        "E" => 'E',
        "F" => 'F',
        "G" => 'G',
        "A" => 'A',
        "B" => 'B',
        _ => {
            return Err(problem(
                "gpPitch",
                "A GP pitch uses an unsupported step name.",
            ));
        }
    };
    let alter = match optional(node, "Accidental")?
        .map(Node::text)
        .unwrap_or_default()
    {
        "bb" => -2,
        "b" => -1,
        "" => 0,
        "#" => 1,
        "x" | "##" => 2,
        _ => {
            return Err(problem(
                "gpAccidental",
                "A GP pitch uses an unsupported accidental.",
            ));
        }
    };
    let octave = integer::<i8>(node, "Octave")?
        .checked_sub(1)
        .ok_or_else(|| problem("gpOctave", "A GP pitch uses an unsupported octave."))?;
    Ok(Pitch {
        step,
        alter,
        octave,
    })
}

fn read_dynamic(node: &Node) -> Result<DynamicData, Issue> {
    Ok(match node.text() {
        "PPP" if plain_field(node) => DynamicData::Ppp,
        "PP" if plain_field(node) => DynamicData::Pp,
        "P" if plain_field(node) => DynamicData::P,
        "MP" if plain_field(node) => DynamicData::Mp,
        "MF" if plain_field(node) => DynamicData::Mf,
        "F" if plain_field(node) => DynamicData::F,
        "FF" if plain_field(node) => DynamicData::Ff,
        "FFF" if plain_field(node) => DynamicData::Fff,
        _ => {
            return Err(problem(
                "gpDynamic",
                "A GP beat has an unsupported dynamic marking.",
            ));
        }
    })
}

fn extras(node: &Node, names: &[&str], losses: &mut BTreeSet<&'static str>, reason: &'static str) {
    extras_with(node, names, losses, reason, |_| false);
}

fn extras_with(
    node: &Node,
    names: &[&str],
    losses: &mut BTreeSet<&'static str>,
    reason: &'static str,
    mut recognized: impl FnMut(&Node) -> bool,
) {
    for child in &node.children {
        if !names.contains(&child.name.as_str()) && !recognized(child) {
            losses.insert(reason);
        }
    }
}

fn plain_container(node: &Node, names: &[&str]) -> bool {
    let mut seen = BTreeSet::new();
    !node.has_attributes()
        && node.text().is_empty()
        && node.children.iter().all(|field| {
            plain_field(field)
                && names.contains(&field.name.as_str())
                && seen.insert(field.name.as_str())
        })
}

fn plain_property(node: &Node, name: &str) -> bool {
    node.text().is_empty()
        && matches!(node.children.as_slice(), [field] if field.name == name && plain_field(field))
}

fn layout_metadata(
    node: &Node,
    identified: bool,
    layer: BarLayer,
    review: &mut Review,
    location: Location,
) -> bool {
    if !identified || !modern::bar_property(node, layer) {
        return false;
    }
    modern::omit(
        review,
        "gpBarLayout",
        "The editor leaves source scale, beaming and stem layout behind.",
        location,
    );
    true
}

pub(super) fn by_id<'a>(
    parent: &'a Node,
    name: &str,
) -> Result<BTreeMap<&'a str, &'a Node>, Issue> {
    let mut map = BTreeMap::new();
    for node in &parent.children {
        let id = node
            .attribute("id")
            .filter(|id| {
                !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()) && id.len() <= 10
            })
            .ok_or_else(|| {
                problem(
                    "gpIdentity",
                    "A GP record is missing a bounded numeric source ID.",
                )
            })?;
        if node.name != name || map.insert(id, node).is_some() {
            return Err(problem(
                "gpIdentity",
                "Unexpected or duplicate GP record identity.",
            ));
        }
    }
    Ok(map)
}

fn lookup<'a>(ids: &BTreeMap<&str, &'a Node>, id: &str) -> Result<&'a Node, Issue> {
    ids.get(id).copied().ok_or_else(|| {
        problem(
            "gpReference",
            "A GP source reference has no corresponding record.",
        )
    })
}

fn exactly_one<T>(mut values: impl Iterator<Item = T>, message: &'static str) -> Result<T, Issue> {
    match (values.next(), values.next()) {
        (Some(value), None) => Ok(value),
        _ => Err(problem("gpStructure", message)),
    }
}

fn refs<'a>(node: &'a Node, name: &str) -> Result<impl Iterator<Item = &'a str>, Issue> {
    Ok(required(node, name)?.text().split_whitespace())
}

fn integer<T: std::str::FromStr>(node: &Node, name: &str) -> Result<T, Issue> {
    required(node, name)?.text().parse().map_err(|_| {
        problem(
            "gpNumber",
            format!("A GPIF {name} field has an invalid number."),
        )
    })
}

fn property<'a>(node: &'a Node, name: &str) -> Result<Option<&'a Node>, Issue> {
    unique(
        node.children
            .iter()
            .filter(|item| item.name == "Property" && item.attribute("name") == Some(name)),
    )
}

pub(super) fn optional<'a>(node: &'a Node, name: &str) -> Result<Option<&'a Node>, Issue> {
    unique(node.children.iter().filter(|item| item.name == name))
}

fn required<'a>(node: &'a Node, name: &str) -> Result<&'a Node, Issue> {
    optional(node, name)?.ok_or_else(|| {
        problem(
            "gpStructure",
            format!("The GPIF is missing a required {name} field."),
        )
    })
}

fn unique<'a>(mut items: impl Iterator<Item = &'a Node>) -> Result<Option<&'a Node>, Issue> {
    let first = items.next();
    if items.next().is_some() {
        return Err(problem(
            "gpStructure",
            "A GPIF record repeats a unique field.",
        ));
    }
    Ok(first)
}
