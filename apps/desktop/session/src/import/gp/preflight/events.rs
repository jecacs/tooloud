//! Materialize each checked reference as a separate beat or note occurrence.

use std::collections::btree_map::Entry;

use super::super::vibrato::Declaration;
use super::{
    references::{BeatSource, StaffBar},
    track::{Strengths, Track},
    *,
};

pub(super) const PICK_LOSS: &str =
    "GP beat pick stroke directions are outside the editable profile.";
pub(super) const BEAT_FIELDS_LOSS: &str = "GP beat techniques, effects or formatting beyond written dynamics are outside the editable profile.";
const STATIC_SOUND_OMITTED: &str =
    "The editor leaves the original guitar preset and static mixer settings behind.";

// A voice references checked, bounded values. No occurrence owns source XML.
pub(super) struct Reader<'graph, 'source> {
    beats: &'graph BTreeMap<&'source str, BeatSource<'source>>,
    rhythms: BTreeMap<&'source str, (Rhythm, BTreeSet<&'static str>)>,
    notes: BTreeMap<&'source str, CheckedNote>,
    format: SourceFormat,
    explicit_modern_version: bool,
    paired: bool,
    mixed: bool,
}

struct CheckedNote {
    value: Note,
    losses: BTreeSet<&'static str>,
    techniques: Vec<(&'static str, &'static str)>,
    vibrato: Strengths,
}

impl<'graph, 'source> Reader<'graph, 'source> {
    pub fn new(
        beats: &'graph BTreeMap<&'source str, BeatSource<'source>>,
        format: SourceFormat,
        explicit_modern_version: bool,
        paired: bool,
        mixed: bool,
    ) -> Self {
        Self {
            beats,
            rhythms: BTreeMap::new(),
            notes: BTreeMap::new(),
            format,
            explicit_modern_version,
            paired,
            mixed,
        }
    }

    pub fn tied_definitions(&self) -> usize {
        self.notes
            .values()
            .filter(|note| note.value.tie.is_present())
            .count()
    }

    pub fn note_vibrato_definitions(&self) -> usize {
        self.notes
            .values()
            .filter(|note| note.value.vibrato.width().is_some())
            .count()
    }

    pub fn transition_slots(&self) -> usize {
        self.notes
            .values()
            .filter_map(|note| note.value.transition)
            .map(transition_source::Declaration::slots)
            .sum()
    }

    pub fn bend_declarations(&self) -> usize {
        self.notes
            .values()
            .map(|note| note.value.bend.slots())
            .sum()
    }

    pub fn read(
        &mut self,
        bar: &StaffBar<'source>,
        track: &mut Track<'source>,
        bar_location: Location,
        ordinal: u8,
    ) -> Result<Vec<Beat>, Issue> {
        let voice = if ordinal == 1 {
            bar.voice
        } else {
            bar.second_voice
        };
        let Some(voice) = voice else {
            // The graph already checked the complete shape and identity.
            return Ok(Vec::new());
        };
        let mut losses = BTreeSet::new();
        let review = &mut track.guitar.review;
        let identified = modern::identified(self.format);
        if ordinal == 1 {
            extras_with(
                bar.node,
                &["Clef", "Voices"],
                &mut losses,
                "GP staff-bar markings are outside the editable profile.",
                |field| layout_metadata(field, identified, BarLayer::Staff, review, bar_location),
            );
            if self.paired {
                for message in std::mem::take(&mut losses) {
                    track.losses.entry(message).or_insert(bar_location);
                }
            }
            let clef = required(bar.node, "Clef")?;
            if clef.text() != "G2" || self.paired && !plain_field(clef) {
                return Err(problem("gpClef", "The GP guitar needs a treble clef."));
            }
        }
        extras(
            voice,
            &["Beats"],
            &mut losses,
            "GP voice markings are outside the editable profile.",
        );
        if self.paired {
            let location = Location {
                voice: ordinal,
                ..bar_location
            };
            for message in std::mem::take(&mut losses) {
                track.losses.entry(message).or_insert(location);
            }
        }

        let sources = self.beats;
        let mut beats = Vec::new();
        for (index, id) in refs(voice, "Beats")?.enumerate() {
            if let Some(beat) = track.checked_beats.get(id) {
                track.chord_label_occurrences += usize::from(beat.has_chord_label);
                beats.push(beat.clone());
                continue;
            }
            let location = Location {
                voice: ordinal,
                element: index as u32 + 1,
                ..bar_location
            };
            let beat = self
                .read_beat(&sources[id], track, &mut losses, location)
                .map_err(|issue| located(issue, location))?;
            if self.paired {
                for message in std::mem::take(&mut losses) {
                    track.losses.entry(message).or_insert(location);
                }
            }
            track.chord_label_occurrences += usize::from(beat.has_chord_label);
            track.checked_beats.insert(id, beat.clone());
            beats.push(beat);
        }
        for message in losses {
            track.losses.entry(message).or_insert(bar_location);
        }
        Ok(beats)
    }

    // Beat-level playback or presentation checks can depend on the track.
    // First use on each track supplies the location for its review.
    fn read_beat(
        &mut self,
        source: &BeatSource<'source>,
        track: &mut Track<'source>,
        losses: &mut BTreeSet<&'static str>,
        location: Location,
    ) -> Result<Beat, Issue> {
        #[cfg(test)]
        tests::record_read(tests::DefinitionRead::BeatFields);
        let review = &mut track.guitar.review;
        let mut vibrato = track.vibrato;
        let identified = modern::identified(self.format);
        let gpx = self.format == SourceFormat::Gp6;
        let beat_node = source.node;
        if self.paired && !self.mixed {
            if beat_node.child("Chord").is_some() {
                return Err(problem(
                    "gpChordDisplay",
                    "A single paired GP guitar cannot use chord labels or diagrams.",
                )
                .at(location));
            }
            if beat_node.child("Slashed").is_some() {
                return Err(problem(
                    "gpSlash",
                    "A single paired GP guitar cannot use slash notation.",
                )
                .at(location));
            }
        }
        let beat_text = (self.format == SourceFormat::Gp7 && self.explicit_modern_version)
            .then(|| annotations::read_text(beat_node))
            .flatten();
        if self.explicit_modern_version && ties::declarations(beat_node, true) != 0 {
            return Err(ties::source_error(
                "A GP tie marker belongs on an ordinary Note, outside the Beat definition.",
                location,
            ));
        }
        let (id, rhythm_node) = source.rhythm;
        let (rhythm, rhythm_losses) = match self.rhythms.entry(id) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let mut losses = BTreeSet::new();
                let rhythm = read_rhythm(rhythm_node, &mut losses, self.paired && !self.mixed)?;
                entry.insert((rhythm, losses))
            }
        };
        let rhythm = *rhythm;
        losses.extend(rhythm_losses.iter().copied());
        let properties = optional(beat_node, "Properties")?;
        let is_checked_pick = |property: &Node| {
            source.pick_stroke.is_some() && property.attribute("name") == Some("PickStroke")
        };
        if let Some(properties) = properties {
            for property in &properties.children {
                if beat_vibrato(property) {
                    technique(review, "gpVibrato", "vibrato", location);
                    vibrato.tremolo_bar.declare(property.children[0].text());
                }
                if identified && let Some(message) = named_beat_effect(property) {
                    track.losses.entry(message).or_insert(location);
                }
            }
        }
        extras_with(
            beat_node,
            &["Rhythm", "Notes", "Dynamic"],
            losses,
            BEAT_FIELDS_LOSS,
            |field| {
                if !identified {
                    track.guitar.pick_eligible_fields = false;
                    return false;
                }
                if field.name == "Chord" || !gpx && field.name == "Slashed" {
                    track.guitar.annotation_fields = false;
                    return true;
                }
                if !modern::beat(field, track.legacy_bank, beat_vibrato) {
                    // Keep the original beat loss in order. Only the exact checked
                    // FreeText declaration may later account for that loss.
                    track.guitar.annotation_fields &=
                        field.name == "FreeText" && beat_text.is_some();
                    if field.name == "Properties"
                        && source.pick_stroke.is_some()
                        && modern::beat(field, track.legacy_bank, |property| {
                            is_checked_pick(property) || beat_vibrato(property)
                        })
                    {
                        if field
                            .children
                            .iter()
                            .any(|property| !is_checked_pick(property) && !beat_vibrato(property))
                        {
                            track.guitar.pick_static_sound.get_or_insert_with(|| {
                                problem("gpStaticSound", STATIC_SOUND_OMITTED).at(location)
                            });
                        }
                    } else {
                        track.guitar.pick_eligible_fields = false;
                    }
                    return false;
                }
                if matches!(field.name.as_str(), "Bank" | "Properties") {
                    if field.name == "Properties"
                        && !field.children.is_empty()
                        && field.children.iter().all(beat_vibrato)
                    {
                        return true;
                    }
                    modern::omit(review, "gpStaticSound", STATIC_SOUND_OMITTED, location);
                } else {
                    modern::omit(
                        review,
                        "gpBarLayout",
                        "The editor leaves source scale, beaming and stem layout behind.",
                        location,
                    );
                }
                true
            },
        );
        let dynamic = optional(beat_node, "Dynamic")?
            .map(|node| read_dynamic(node, self.paired && !self.mixed))
            .transpose()
            .map_err(|issue| located(issue, location))?;
        let mut notes = Vec::with_capacity(source.notes.len());
        for &(id, node) in &source.notes {
            let parsed = self.note(id, node, losses, review, &mut vibrato.note, location)?;
            if parsed.physical_string(track.guitar.tuning.len()).is_none() {
                return Err(ties::stop_error(
                    parsed.tie,
                    "A GP note addresses an unavailable source string.",
                ));
            }
            if track.guitar.checked_electric && parsed.fret > ELECTRIC_HIGHEST_FRET.get() {
                return Err(ties::stop_error(
                    parsed.tie,
                    "A GP note exceeds the checked 24-fret neck.",
                ));
            }
            if gpx && parsed.concert.is_none() && parsed.written.is_none() {
                modern::omit(
                    review,
                    "gpInferredSpelling",
                    "Written spelling is derived from the GP6 stop and key when the source supplies no separate spelling.",
                    location,
                );
            }
            notes.push(parsed);
        }
        let chord = if identified {
            optional(beat_node, "Chord").map_err(|issue| issue.at(location))?
        } else {
            None
        };
        if let Some(chord) = chord {
            if !plain_field(chord) || !track.diagrams.contains(chord.text()) || notes.is_empty() {
                return Err(problem(
                    "gpChordReference",
                    "A GP chord diagram needs one resolved ID and independent sounded notes.",
                )
                .at(location));
            }
            modern::omit(
                review,
                "gpChordDisplay",
                "The editor keeps the sounded notes and omits the chord label and diagram artwork.",
                location,
            );
            if self.mixed {
                losses.insert("Paired GP guitars cannot use chord diagrams on written beats.");
            }
        }
        if identified
            && !gpx
            && let Some(slash) = optional(beat_node, "Slashed")?
        {
            if !plain_field(slash) || !slash.text().is_empty() || notes.is_empty() {
                return Err(problem(
                    "gpSlash",
                    "GP slash notation needs independent sounded notes to be imported.",
                )
                .at(location));
            }
            modern::omit(
                review,
                "gpSlashDisplay",
                "The editor keeps the explicit sounded notes and omits the slash display.",
                location,
            );
            if self.mixed {
                losses.insert("Paired GP guitars cannot use slash notation.");
            }
        }
        // GP8 and unidentified archives keep the general wording.
        if matches!(self.format, SourceFormat::Gp6 | SourceFormat::Gp7) {
            track.name_vibrato(vibrato);
        }

        Ok(Beat {
            rhythm,
            dynamic,
            plain_quarter: rhythm.base == 4
                && rhythm_node.children.len() == 1
                && (!notes.is_empty() || beat_node.child("Notes").is_none()),
            simple_rhythm: rhythm.tuplet.is_none()
                && !rhythm_node.has_marked_text()
                && !rhythm_node.has_normalized_attribute()
                && rhythm_node
                    .children
                    .iter()
                    .all(|field| match field.name.as_str() {
                        "NoteValue" => !field.has_marked_text(),
                        "AugmentationDot" => {
                            !field.has_marked_text()
                                && !field.has_normalized_attribute()
                                && matches!(field.attribute("count"), Some("1" | "2"))
                        }
                        _ => false,
                    })
                && (!notes.is_empty() || beat_node.child("Notes").is_none()),
            notes,
            has_chord_label: chord.is_some(),
            pick_stroke: source.pick_stroke,
            beat_text,
            vibrato: Declaration::read(
                beat_node,
                properties
                    .into_iter()
                    .flat_map(|node| &node.children)
                    .filter(|field| field.attribute("name") == Some("VibratoWTremBar")),
                |field| {
                    let properties = properties.expect("each property has a parent");
                    (field.has_only_attribute("name")
                        && !field.has_normalized_attribute()
                        && !field.has_marked_text()
                        && !field.children.first().is_some_and(Node::has_marked_text)
                        && !properties.has_attributes()
                        && !properties.has_marked_text()
                        && properties.text().is_empty()
                        && beat_vibrato(field))
                    .then(|| field.children[0].text())
                },
            ),
        })
    }

    fn note(
        &mut self,
        id: &'source str,
        node: &'source Node,
        losses: &mut BTreeSet<&'static str>,
        review: &mut Review,
        vibrato: &mut Strengths,
        location: Location,
    ) -> Result<Note, Issue> {
        let checked = match self.notes.entry(id) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let mut losses = BTreeSet::new();
                let value = read_note(
                    node,
                    &mut losses,
                    self.format == SourceFormat::Gp6,
                    self.explicit_modern_version,
                )?;
                let (mut techniques, vibrato) = note_techniques(node);
                if !matches!(value.bend, bends::source::Declaration::Absent)
                    && !techniques.iter().any(|(code, _)| *code == bends::LOSS)
                {
                    techniques.push((bends::LOSS, "bend"));
                }
                if value.tie.is_present() && (value.mark.is_some() || !techniques.is_empty()) {
                    return Err(problem(
                        "gpTie",
                        "A GP tie endpoint must be an unmarked ordinary tone.",
                    ));
                }
                entry.insert(CheckedNote {
                    value,
                    losses,
                    techniques,
                    vibrato,
                })
            }
        };
        losses.extend(checked.losses.iter().copied());
        if let Some(mark) = checked.value.mark.filter(|mark| {
            !(self.explicit_modern_version
                || self.format == SourceFormat::Gp6 && *mark == GpMark::Dead)
        }) {
            let (code, name) = mark.diagnostic();
            technique(review, code, name, location);
        }
        for &(code, name) in &checked.techniques {
            technique(review, code, name, location);
        }
        vibrato.merge(checked.vibrato);
        Ok(checked.value)
    }
}

fn note_techniques(note: &Node) -> (Vec<(&'static str, &'static str)>, Strengths) {
    let mut techniques = Vec::new();
    let mut vibrato = Strengths::default();
    let mut add = |pair| {
        if !techniques.contains(&pair) {
            techniques.push(pair);
        }
    };
    for node in &note.children {
        if note_vibrato(node) {
            add(("gpVibrato", "vibrato"));
            vibrato.declare(node.text());
        } else if node.name == "Properties" {
            for property in &node.children {
                if let Some(pair) = note_property_technique(property) {
                    add(pair);
                }
            }
        }
    }
    (techniques, vibrato)
}

fn technique(review: &mut Review, code: &'static str, name: &'static str, location: Location) {
    if !review.losses.iter().any(|issue| issue.code == code) {
        review.losses.push(
            problem(
                code,
                if code == "gpVibrato" {
                    "Written vibrato is outside the editable profile for this file.".into()
                } else {
                    match code {
                        "gpSlide" => "This GP slide is outside the editable profile for Shift and Legato slides.".into(),
                        "gpHammerOnPullOff" => "This GP hammer-on or pull-off is outside the editable profile for explicitly paired endpoints.".into(),
                        "gpBend" => "This GP bend is outside the editable import profile.".into(),
                        _ => format!("The source uses the {name} technique, which the editor cannot represent."),
                    }
                },
            )
            .at(location),
        );
    }
}

fn note_property_technique(node: &Node) -> Option<(&'static str, &'static str)> {
    if node.name != "Property" {
        return None;
    }
    match node.attribute("name")? {
        "Slide"
            if plain_property(node, "Flags")
                && node.children[0]
                    .text()
                    .parse::<u8>()
                    .is_ok_and(|flags| flags != 0) =>
        {
            Some(("gpSlide", "slide"))
        }
        "Bended" => Some(("gpBend", "bend")),
        "BendOriginValue"
        | "BendOriginOffset"
        | "BendMiddleValue"
        | "BendMiddleOffset1"
        | "BendMiddleOffset2"
        | "BendDestinationValue"
        | "BendDestinationOffset"
            if plain_property(node, "Float") =>
        {
            Some(("gpBend", "bend"))
        }
        "HopoOrigin" | "HopoDestination" if enabled(node) => {
            Some(("gpHammerOnPullOff", "hammer-on/pull-off"))
        }
        _ => None,
    }
}

fn enabled(node: &Node) -> bool {
    plain_property(node, "Enable") && node.children[0].text().is_empty()
}

fn note_vibrato(node: &Node) -> bool {
    node.name == "Vibrato" && plain_field(node) && matches!(node.text(), "Slight" | "Wide")
}

fn beat_vibrato(node: &Node) -> bool {
    node.name == "Property"
        && node.attribute("name") == Some("VibratoWTremBar")
        && plain_property(node, "Strength")
        && matches!(node.children[0].text(), "Slight" | "Wide")
}

fn named_beat_effect(node: &Node) -> Option<&'static str> {
    if node.name != "Property"
        || !plain_property(node, "Direction")
        || !matches!(node.children[0].text(), "Up" | "Down")
    {
        return None;
    }
    match node.attribute("name")? {
        "Brush" => Some("GP beat brush strokes are outside the editable profile."),
        "PickStroke" => Some(PICK_LOSS),
        _ => None,
    }
}

fn read_rhythm(
    node: &Node,
    losses: &mut BTreeSet<&'static str>,
    paired: bool,
) -> Result<Rhythm, Issue> {
    #[cfg(test)]
    tests::record_read(tests::DefinitionRead::Rhythm);
    if !node.has_only_attribute("id") || !node.text().is_empty() {
        return Err(problem(
            "gpRhythm",
            "A GP rhythm definition must have only an ID and rhythm fields.",
        ));
    }
    extras(
        node,
        &["NoteValue", "PrimaryTuplet", "AugmentationDot"],
        losses,
        "GP compound notation values outside ordinary rhythms and primary tuplets are excluded.",
    );
    let value = required(node, "NoteValue")?;
    if !plain_field(value) {
        return Err(problem(
            "gpRhythm",
            "A GP note value must be a plain scalar.",
        ));
    }
    let base = match value.text() {
        "Whole" => Some(1),
        "Half" => Some(2),
        "Quarter" => Some(4),
        "Eighth" => Some(8),
        "16th" => Some(16),
        "32nd" => Some(32),
        "64th" => Some(64),
        "128th" => Some(128),
        "Long" | "DoubleWhole" | "256th" if paired => None,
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
        .map(|element| {
            if !element.has_only_attribute("count") || !empty_rhythm_marker(element) {
                return Err(problem(
                    "gpRhythm",
                    "A GP augmentation dot needs only its count.",
                ));
            }
            read(element, "count")
        })
        .transpose()?
        .unwrap_or(0);
    let dots = u8::try_from(dots)
        .map_err(|_| problem("gpRhythm", "A GP augmentation-dot count is invalid."))?;
    let tuplet = optional(node, "PrimaryTuplet")?
        .map(|element| {
            if !element.has_exact_attributes(&["num", "den"]) || !empty_rhythm_marker(element) {
                return Err(problem(
                    "gpRhythm",
                    "A GP primary tuplet needs only its two counts.",
                ));
            }
            Ok([read(element, "num")?, read(element, "den")?])
        })
        .transpose()?;
    let base = base.ok_or_else(|| {
        problem(
            "gpRhythm",
            "A GP note value is outside the paired rhythm profile.",
        )
    })?;
    Ok(Rhythm { base, dots, tuplet })
}

fn empty_rhythm_marker(node: &Node) -> bool {
    node.children.is_empty() && node.text().is_empty()
}

fn read_note(
    node: &Node,
    losses: &mut BTreeSet<&'static str>,
    gpx: bool,
    explicit_modern_version: bool,
) -> Result<Note, Issue> {
    #[cfg(test)]
    tests::record_read(tests::DefinitionRead::Note);
    let tie = ties::read_role(node, explicit_modern_version)?;
    let let_ring = optional(node, "LetRing")?;
    if node.attribute("LetRing").is_some()
        || let_ring.is_some_and(|mark| !plain_field(mark) || !mark.text().is_empty())
    {
        return Err(problem(
            "gpLetRing",
            "A GP LetRing marker must be an empty note field.",
        ));
    }
    extras_with(
        node,
        &[
            "Properties",
            "InstrumentArticulation",
            "LetRing",
            "Accent",
            "Tie",
        ],
        losses,
        "GP note markings or techniques outside pitches and positions are excluded.",
        note_vibrato,
    );
    if optional(node, "InstrumentArticulation")?
        .is_some_and(|node| !plain_field(node) || node.text() != "0")
    {
        losses.insert("GP non-default note articulation is outside the editable profile.");
    }
    let properties = required(node, "Properties")?;
    let enabled_mark = |name, code| {
        let property = property(properties, name)?;
        if node.attribute(name).is_some()
            || property.is_some_and(|property| {
                !property.has_only_attribute("name")
                    || !enabled(property)
                    || !properties.text().is_empty()
            })
        {
            return Err(problem(
                code,
                format!(
                    "A GP {name} note property needs one empty Enable field and only its name attribute."
                ),
            ));
        }
        Ok(property.is_some())
    };
    let palm_mute = enabled_mark("PalmMuted", "gpPalmMute")?;
    let dead = enabled_mark("Muted", "gpDead")?;
    let invalid_accent = || {
        problem(
            "gpAccent",
            "A GP Accent note field needs exactly one plain value: 1, 4, 8 or 16.",
        )
    };
    if node.attribute("Accent").is_some() {
        return Err(invalid_accent());
    }
    let accent = optional(node, "Accent")?
        .map(|field| match (plain_field(field), field.text()) {
            (true, "1") => Ok(GpMark::Staccato),
            (true, "4") => Ok(GpMark::HeavyAccent),
            (true, "8") => Ok(GpMark::Accent),
            (true, "16") => Ok(GpMark::Tenuto),
            _ => Err(invalid_accent()),
        })
        .transpose()?;
    let mut marks = [
        let_ring.map(|_| GpMark::LetRing),
        palm_mute.then_some(GpMark::PalmMute),
        dead.then_some(GpMark::Dead),
        accent,
    ]
    .into_iter()
    .flatten();
    let mark = marks.next();
    if let (Some(first), Some(conflict)) = (mark, marks.next()) {
        return Err(problem(
            "gpMarkConflict",
            format!(
                "A GP note cannot carry both {} and {}.",
                first.diagnostic().1,
                conflict.diagnostic().1
            ),
        ));
    }
    if properties.children.iter().any(|node| {
        node.name != "Property"
            || !(matches!(
                node.attribute("name"),
                Some(
                    "String"
                        | "Fret"
                        | "Midi"
                        | "ConcertPitch"
                        | "TransposedPitch"
                        | "PalmMuted"
                        | "Muted"
                )
            ) || note_property_technique(node).is_some())
    }) {
        losses.insert("GP note properties outside source pitch and fingering are excluded.");
    }
    let stop = |name| {
        let missing = || ties::stop_error(tie, "A GP note is missing its string or fret.");
        let issue = |error| if tie.is_present() { missing() } else { error };
        property(properties, name)
            .map_err(issue)?
            .filter(|node| plain_property(node, name))
            .map(|node| integer::<u8>(node, name))
            .transpose()
            .map_err(issue)?
            .ok_or_else(missing)
    };
    // Keep the GPIF index in the shared definition. Its physical string is
    // checked for each track that references it.
    let source_string = stop("String")?;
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
        source_string,
        fret,
        midi,
        concert,
        written,
        mark,
        tie,
        transition: transition_source::Declaration::read(node, properties),
        bend: bends::source::Declaration::read(node, properties, concert, written),
        vibrato: Declaration::read(
            node,
            node.children.iter().filter(|field| field.name == "Vibrato"),
            |field| (note_vibrato(field) && !field.has_marked_text()).then(|| field.text()),
        ),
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

fn read_dynamic(node: &Node, paired: bool) -> Result<DynamicData, Issue> {
    Ok(match node.text() {
        "PPP" if plain_field(node) => DynamicData::Ppp,
        "PP" if plain_field(node) => DynamicData::Pp,
        "P" if plain_field(node) => DynamicData::P,
        "MP" if plain_field(node) => DynamicData::Mp,
        "MF" if plain_field(node) => DynamicData::Mf,
        "F" if plain_field(node) => DynamicData::F,
        "FF" if plain_field(node) => DynamicData::Ff,
        "FFF" if plain_field(node) => DynamicData::Fff,
        "PPPP" | "PPPPP" | "PPPPPP" | "FFFF" | "FFFFF" | "FFFFFF" | "SF" | "SFP" | "SFPP"
        | "FP" | "RF" | "RFZ" | "SFZ" | "SFFZ" | "FZ" | "N" | "PF" | "SFZP"
            if paired && plain_field(node) =>
        {
            return Err(problem(
                "gpDynamic",
                "A GP dynamic marking is outside the paired dynamic profile.",
            ));
        }
        _ => {
            return Err(problem(
                "gpDynamic",
                "A GP beat has an unsupported dynamic marking.",
            ));
        }
    })
}
