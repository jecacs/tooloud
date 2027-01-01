//! Score-level interpretation of the bounded XML tree.

use std::collections::{BTreeMap, HashMap, HashSet};

use librecompose_project_core::{Rational, TimeSignature, WrittenValue};

use crate::{Base, Pitch, StepName, Stop, Tuplet, Value};

use super::{MinorModePolicy, Node};
use crate::import::{Candidate, Issue, Location, NOTE_LIMIT, SourceFormat, build::*};

fn invalid(code: &'static str, message: impl Into<String>) -> Issue {
    Issue::new(code, message)
}

fn missing(field: &str) -> Issue {
    invalid(
        "missingXmlField",
        format!("A required MusicXML field is missing: {field}."),
    )
}

fn singleton<'a>(node: &'a Node, name: &str) -> Result<Option<&'a Node>, Issue> {
    let mut matching = node.children.iter().filter(|child| child.name == name);
    let first = matching.next();
    if matching.next().is_some() {
        return Err(invalid(
            "duplicateXmlField",
            format!("MusicXML repeats the {name} field."),
        ));
    }
    Ok(first)
}

fn required<'a>(node: &'a Node, name: &str) -> Result<&'a Node, Issue> {
    singleton(node, name)?.ok_or_else(|| missing(name))
}

fn scalar(node: &Node) -> Result<&str, Issue> {
    if !node.children.is_empty() || node.text().is_empty() {
        return Err(invalid(
            "invalidXmlField",
            format!("MusicXML {} must contain a single value.", node.name),
        ));
    }
    Ok(node.text())
}

fn number<T: std::str::FromStr>(node: &Node) -> Result<T, Issue> {
    from_text(scalar(node)?, &node.name)
}

fn from_text<T: std::str::FromStr>(text: &str, name: &str) -> Result<T, Issue> {
    text.parse().map_err(|_| {
        invalid(
            "invalidXmlNumber",
            format!("MusicXML {name} is outside the supported numeric range."),
        )
    })
}

fn read<T: std::str::FromStr>(node: &Node, name: &str) -> Result<Option<T>, Issue> {
    singleton(node, name)?.map(number).transpose()
}

fn only_children(node: &Node, allowed: &[&str]) -> Result<(), Issue> {
    if let Some(child) = node
        .children
        .iter()
        .find(|child| !allowed.contains(&child.name.as_str()))
    {
        return Err(invalid(
            "unsupportedXmlElement",
            format!(
                "MusicXML {} in {} is outside the import profile.",
                child.name, node.name
            ),
        ));
    }
    if !node.text().is_empty() {
        return Err(invalid(
            "mixedXmlContent",
            format!("Unexpected mixed content in {}.", node.name),
        ));
    }
    Ok(())
}

fn empty_marker(node: &Node) -> Result<(), Issue> {
    if node.children.is_empty() && node.text().is_empty() {
        return Ok(());
    }
    Err(invalid(
        "nonemptyMarker",
        format!("MusicXML {} must be empty.", node.name),
    ))
}

fn only_attributes(node: &Node, allowed: &[&str]) -> Result<(), Issue> {
    if let Some((name, _)) = node
        .attributes
        .iter()
        .find(|(name, _)| !allowed.contains(&name.as_str()))
    {
        return Err(invalid(
            "unsupportedXmlAttribute",
            format!(
                "MusicXML attribute {name} on {} is outside the import profile.",
                node.name
            ),
        ));
    }
    Ok(())
}

fn decimal(text: &str) -> Result<Rational, Issue> {
    let (a, b) = text.split_once('.').unwrap_or((text, ""));
    let whole = a.strip_prefix(['-', '+']).unwrap_or(a);
    if b.len() > 6
        || (whole.is_empty() && b.is_empty())
        || !whole.bytes().chain(b.bytes()).all(|ch| ch.is_ascii_digit())
    {
        return Err(invalid(
            "invalidXmlNumber",
            "An exact MusicXML decimal was expected (up to six decimal places).",
        ));
    }
    let magnitude = from_text::<i64>(&format!("{whole}{b}"), "decimal value")?;
    let numerator = if text.starts_with('-') {
        -magnitude
    } else {
        magnitude
    };
    Rational::new(numerator, 10_u64.pow(b.len() as u32))
        .map_err(|error| invalid("rationalRange", error.to_string()))
}

fn sum(a: Rational, b: Rational) -> Result<Rational, Issue> {
    a.checked_add(b).ok_or_else(|| {
        invalid(
            "rationalRange",
            "A cursor position exceeds the exact rational range.",
        )
    })
}

fn written_pitch(node: &Node, fields: [&str; 3]) -> Result<Pitch, Issue> {
    only_children(node, &fields)?;
    let step = match scalar(required(node, fields[0])?)? {
        "C" => StepName::C,
        "D" => StepName::D,
        "E" => StepName::E,
        "F" => StepName::F,
        "G" => StepName::G,
        "A" => StepName::A,
        "B" => StepName::B,
        _ => {
            return Err(invalid(
                "invalidPitch",
                "Expected a pitch step from A through G.",
            ));
        }
    };
    let alteration = match singleton(node, fields[1])? {
        None => 0,
        Some(value) => {
            let exact = decimal(scalar(value)?)?;
            if exact.denominator() != 1 || !(-2..=2).contains(&exact.numerator()) {
                return Err(invalid(
                    "unsupportedAlteration",
                    "A pitch alteration must be a whole semitone in the range −2 to +2.",
                ));
            }
            exact.numerator() as i8
        }
    };
    let pitch = Pitch {
        step,
        alteration,
        octave: number(required(node, fields[2])?)?,
    };
    if pitch.spelled().is_none() {
        return Err(invalid(
            "invalidPitch",
            "The source pitch lies outside the supported register.",
        ));
    }
    Ok(pitch)
}

fn note_base(name: &str) -> Result<Base, Issue> {
    match name {
        "whole" => Ok(Base::Whole),
        "half" => Ok(Base::Half),
        "quarter" => Ok(Base::Quarter),
        "eighth" => Ok(Base::Eighth),
        "16th" => Ok(Base::Sixteenth),
        "32nd" => Ok(Base::ThirtySecond),
        "64th" => Ok(Base::SixtyFourth),
        "128th" => Ok(Base::HundredTwentyEighth),
        _ => Err(invalid(
            "unsupportedWrittenValue",
            format!("The written value {name} is outside the import profile."),
        )),
    }
}

fn value_length(value: Value) -> Result<Rational, Issue> {
    WrittenValue::try_from(value)
        .map(|value| value.length().value())
        .map_err(|error| invalid("unsupportedWrittenValue", error.to_string()))
}

fn read_tuplet(node: &Node, base: Option<Base>, dots: u8) -> Result<Tuplet, Issue> {
    only_attributes(node, &[])?;
    only_children(
        node,
        &["actual-notes", "normal-notes", "normal-type", "normal-dot"],
    )?;
    let actual = required(node, "actual-notes")?;
    let normal = required(node, "normal-notes")?;
    only_attributes(actual, &[])?;
    only_attributes(normal, &[])?;
    let normal_type = singleton(node, "normal-type")?
        .map(|field| {
            only_attributes(field, &[])?;
            note_base(scalar(field)?)
        })
        .transpose()?;
    for dot in node.named("normal-dot") {
        only_attributes(dot, &[])?;
        empty_marker(dot)?;
    }
    let normal_dots = node.named("normal-dot").count();
    let matching_unit = match normal_type {
        Some(normal_base) => Some(normal_base) == base && normal_dots == usize::from(dots),
        None => normal_dots == 0,
    };
    if !matching_unit {
        return Err(invalid(
            "rhythmMismatch",
            "A declared normal tuplet value must match the note type and augmentation dots.",
        ));
    }
    Ok(Tuplet {
        actual: number(actual)?,
        normal: number(normal)?,
    })
}

fn written_value(note: &Node, length: Rational, measure_rest: bool) -> Result<Value, Issue> {
    for dot in note.named("dot") {
        only_attributes(
            dot,
            &[
                "placement",
                "color",
                "default-x",
                "default-y",
                "relative-x",
                "relative-y",
                "font-family",
                "font-size",
                "font-style",
                "font-weight",
            ],
        )?;
        empty_marker(dot)?;
    }
    let count = note.named("dot").count();
    let dots = u8::try_from(count)
        .map_err(|_| invalid("unsupportedWrittenValue", "Too many augmentation dots."))?;
    let explicit = singleton(note, "type")?
        .map(|node| {
            only_attributes(node, &["size"])?;
            note_base(scalar(node)?)
        })
        .transpose()?;
    let tuplet = singleton(note, "time-modification")?
        .map(|node| read_tuplet(node, explicit, dots))
        .transpose()?;
    if let Some(base) = explicit {
        return Ok(Value { base, dots, tuplet });
    }
    if !measure_rest || tuplet.is_some() || dots != 0 {
        return Err(missing("type"));
    }
    for base in [
        Base::Whole,
        Base::Half,
        Base::Quarter,
        Base::Eighth,
        Base::Sixteenth,
        Base::ThirtySecond,
        Base::SixtyFourth,
        Base::HundredTwentyEighth,
    ] {
        for dots in 0..=4 {
            let candidate = Value {
                base,
                dots,
                tuplet: None,
            };
            if value_length(candidate)? == length {
                return Ok(candidate);
            }
        }
    }
    Err(invalid(
        "unsupportedMeasureRest",
        "A measure rest cannot be represented at its source duration.",
    ))
}

fn reverse_tuning(node: &Node, lines: Option<u8>) -> Result<Vec<Pitch>, Issue> {
    let mut strings = BTreeMap::new();
    for tuning in node.named("staff-tuning") {
        only_attributes(tuning, &["line"])?;
        let line = from_text::<u8>(
            tuning
                .attribute("line")
                .ok_or_else(|| missing("staff-tuning line"))?,
            "staff-tuning line",
        )?;
        let land = written_pitch(tuning, ["tuning-step", "tuning-alter", "tuning-octave"])?;
        if line == 0 || strings.insert(line, land).is_some() {
            return Err(invalid(
                "invalidTuning",
                "Tuning must name each staff line exactly once.",
            ));
        }
    }
    if strings.is_empty() {
        return Ok(Vec::new());
    }
    if lines.is_some_and(|lines| usize::from(lines) != strings.len())
        || strings.keys().copied().ne(1..=strings.len() as u8)
    {
        return Err(invalid(
            "missingTuning",
            "Tuning must name all staff lines from bottom to top.",
        ));
    }
    Ok(strings.into_values().rev().collect())
}

#[derive(Default)]
struct PartState {
    part: PartData,
    divisions: Option<Rational>,
    meter: Option<TimeSignature>,
    staves: Option<u8>,
    explicit_capo: Option<u8>,
    used_initial_setup: bool,
    tab_staves: HashSet<u8>,
    bars: Vec<Bar>,
    tempos: Vec<TempoData>,
    instrument_names: HashMap<String, String>,
}

impl PartState {
    fn declare_capo(&mut self, fret: u8, bar: u16, cursor: Rational) -> Result<(), Issue> {
        if let Some(earlier) = self.explicit_capo
            && earlier != fret
        {
            return Err(invalid(
                "capoChange",
                format!(
                    "The capo declarations conflict: fret {earlier} and fret {fret}. Use one fixed capo setting."
                ),
            ));
        }
        if self.explicit_capo.is_none()
            && fret != 0
            && (self.used_initial_setup || bar != 0 || cursor != Rational::ZERO)
        {
            return Err(invalid(
                "capoChange",
                format!(
                    "Capo fret {fret} is declared after the initial setup. Declare the capo before the first note or rest."
                ),
            ));
        }
        self.explicit_capo = Some(fret);
        self.part.needs_tuning = true;
        Ok(())
    }

    fn set_staves(&mut self, count: u8) -> Result<(), Issue> {
        if count == 0
            || usize::from(count) > STAFF_LIMIT
            || self.staves.is_some_and(|earlier| earlier != count)
        {
            return Err(invalid(
                "staffCount",
                "The part has an unsupported number of staves or changes that number.",
            ));
        }
        self.staves = Some(count);
        self.part
            .staves
            .resize_with(usize::from(count), StaffData::default);
        Ok(())
    }

    fn staff(&mut self, number: u8) -> Result<&mut StaffData, Issue> {
        if self.staves.is_none() {
            self.set_staves(1)?;
        }
        self.part
            .staves
            .get_mut(usize::from(number.saturating_sub(1)))
            .filter(|_| number > 0)
            .ok_or_else(|| invalid("missingStaff", "The source references an undeclared staff."))
    }

    fn duration(&self, node: &Node) -> Result<Rational, Issue> {
        only_attributes(node, &[])?;
        self.ticks(node)
    }

    fn ticks(&self, node: &Node) -> Result<Rational, Issue> {
        let div = self.divisions.ok_or_else(|| missing("divisions"))?;
        let reciprocal = Rational::new(
            i64::try_from(div.denominator())
                .map_err(|_| invalid("divisionsRange", "Divisions are too large."))?,
            div.numerator() as u64,
        )
        .map_err(|error| invalid("divisionsRange", error.to_string()))?;
        decimal(scalar(node)?)?
            .checked_mul(reciprocal)
            .ok_or_else(|| {
                invalid(
                    "rationalRange",
                    "Duration or offset is outside the exact rational range.",
                )
            })
    }
}

fn transpose(node: &Node) -> Result<[i8; 2], Issue> {
    only_attributes(node, &[])?;
    only_children(node, &["diatonic", "chromatic", "octave-change"])?;
    let oct: i16 = read(node, "octave-change")?.unwrap_or(0);
    let chromatic: i16 = number(required(node, "chromatic")?)?;
    let diatonic: i16 = match read(node, "diatonic")? {
        Some(steps) => steps,
        None if chromatic == 0 => 0,
        None => {
            return Err(invalid(
                "ambiguousTransposition",
                "A nonzero MusicXML chromatic transposition needs diatonic steps to preserve its spelling.",
            ));
        }
    };
    let apply = |offset: i16, steps| {
        i8::try_from(i32::from(offset) + i32::from(oct) * steps)
            .map_err(|_| invalid("transpositionRange", "The transposition is out of range."))
    };
    Ok([apply(diatonic, 7)?, apply(chromatic, 12)?])
}

struct MinorModeNotices {
    policy: MinorModePolicy,
    disclosed: bool,
}

impl MinorModeNotices {
    fn accepts_minor(&mut self, candidate: &mut Candidate, location: Location) -> bool {
        match self.policy {
            MinorModePolicy::RequireReview => return false,
            MinorModePolicy::DiscloseFirst if self.disclosed => return true,
            MinorModePolicy::DiscloseEach | MinorModePolicy::DiscloseFirst => {}
        }
        candidate.warning(
            "keyMode",
            "The key signature is preserved. The source's minor mode label is omitted.",
            Some(location),
        );
        self.disclosed = true;
        true
    }
}

fn key(
    node: &Node,
    candidate: &mut Candidate,
    location: Location,
    minor_modes: &mut MinorModeNotices,
) -> Result<i8, Issue> {
    only_attributes(node, &["number"])?;
    only_children(node, &["fifths", "mode"])?;
    let fifths = required(node, "fifths");
    let plain_fifths = fifths
        .as_ref()
        .is_ok_and(|field| !field.has_attributes() && !field.has_marked_text());
    let fifths = fifths.and_then(number);
    if let Some(mode) = singleton(node, "mode")? {
        let label = scalar(mode)?;
        let checked_minor = label == "minor"
            && !mode.has_attributes()
            && !mode.has_marked_text()
            && plain_fifths
            && fifths.is_ok();
        if label != "major" && !(checked_minor && minor_modes.accepts_minor(candidate, location)) {
            candidate.loss(
                "keyMode",
                format!(
                    "The key signature is preserved. Its mode '{label}' is not stored separately."
                ),
                Some(location),
            );
        }
    }
    fifths
}

fn clef(node: &Node) -> Result<Option<ClefData>, Issue> {
    only_attributes(node, &["number"])?;
    only_children(node, &["sign", "line", "clef-octave-change"])?;
    let line = read::<u8>(node, "line")?;
    let octave = read::<i8>(node, "clef-octave-change")?.unwrap_or(0);
    match (scalar(required(node, "sign")?)?, line, octave) {
        ("G", Some(2), 0) => Ok(Some(ClefData::Treble)),
        ("G", Some(2), -1) => Ok(Some(ClefData::TrebleOctaveDown)),
        ("F", Some(4), 0) => Ok(Some(ClefData::Bass)),
        ("F", Some(4), -1) => Ok(Some(ClefData::BassOctaveDown)),
        ("C", Some(3), 0) => Ok(Some(ClefData::Alto)),
        ("C", Some(4), 0) => Ok(Some(ClefData::Tenor)),
        ("percussion", None | Some(2 | 3), 0) => Ok(Some(ClefData::Percussion)),
        ("TAB", _, 0) => Ok(None),
        _ => Err(invalid(
            "unsupportedClef",
            "The named clef, line or octave displacement is outside the import profile.",
        )),
    }
}

fn attributes(
    state: &mut PartState,
    node: &Node,
    bar: u16,
    cursor: Rational,
    location: Location,
    candidate: &mut Candidate,
    minor_modes: &mut MinorModeNotices,
) -> Result<(), Issue> {
    only_children(
        node,
        &[
            "divisions",
            "staves",
            "key",
            "time",
            "clef",
            "staff-details",
            "transpose",
        ],
    )?;
    if let Some(value) = singleton(node, "divisions")? {
        only_attributes(value, &[])?;
        if cursor != Rational::ZERO {
            return Err(invalid(
                "divisionsChange",
                "Changing divisions within a measure is outside the import profile.",
            ));
        }
        let div = decimal(scalar(value)?)?;
        if div <= Rational::ZERO || div.numerator() > 1_000_000 {
            return Err(invalid(
                "divisionsRange",
                "Divisions must be positive and within the supported exact range.",
            ));
        }
        state.divisions = Some(div);
    }
    if let Some(count) = read(node, "staves")? {
        if cursor != Rational::ZERO {
            return Err(invalid(
                "staffCount",
                "A staff declaration must be at the start of a measure.",
            ));
        }
        state.set_staves(count)?;
    } else if state.staves.is_none() {
        state.set_staves(1)?;
    }
    if let Some(time) = singleton(node, "time")? {
        only_attributes(time, &["number", "symbol"])?;
        if let Some(symbol) = time.attribute("symbol") {
            if !matches!(symbol, "normal" | "common" | "cut") {
                return Err(invalid(
                    "unsupportedMeter",
                    "The time-signature display convention is unsupported.",
                ));
            }
            if symbol != "normal" {
                candidate.warning(
                    "meterSymbol",
                    "The time signature is preserved. The editor displays it numerically.",
                    Some(location),
                );
            }
        }
        only_children(time, &["beats", "beat-type"])?;
        if cursor != Rational::ZERO || time.attribute("number").is_some() {
            return Err(invalid(
                "unsupportedMeter",
                "A meter must apply to the whole part at the start of a measure.",
            ));
        }
        let beats = number(required(time, "beats")?)?;
        let unit = number(required(time, "beat-type")?)?;
        state.meter = Some(
            TimeSignature::new(beats, unit)
                .map_err(|error| invalid("unsupportedMeter", error.to_string()))?,
        );
    }
    for marker in node.named("key") {
        if cursor != Rational::ZERO {
            return Err(invalid(
                "midBarKey",
                "A key signature change within a measure is outside the import profile.",
            ));
        }
        let fifths = key(marker, candidate, location, minor_modes)?;
        if let Some(staff) = marker.attribute("number") {
            state
                .staff(from_text(staff, "key staff")?)?
                .keys
                .push((bar, fifths));
        } else {
            for staff in &mut state.part.staves {
                staff.keys.push((bar, fifths));
            }
        }
    }
    for marker in node.named("clef") {
        let number = marker
            .attribute("number")
            .map_or(Ok(1), |value| from_text(value, "clef staff"))?;
        let location = Some(Location {
            staff: number,
            ..location
        });
        let clef = clef(marker)?;
        let follows_notation = !state.staff(number)?.clefs.is_empty();
        let switched_tab = if let Some(clef) = clef {
            state.staff(number)?.clefs.push((bar, cursor.into(), clef));
            state.tab_staves.remove(&number)
        } else {
            state.part.needs_tuning = true;
            if state.tab_staves.insert(number) {
                let initial = bar == 0
                    && cursor == Rational::ZERO
                    && !state.used_initial_setup
                    && !follows_notation;
                if initial {
                    candidate.warning(
                        "tabClef",
                        "The initial TAB clef is represented by linked tablature.",
                        location,
                    );
                }
                !initial
            } else {
                false
            }
        };
        if switched_tab {
            candidate.loss(
                "tabClefTransition",
                "The editor cannot show a change between TAB and a notation clef.",
                location,
            );
        }
    }
    if let Some(details) = singleton(node, "staff-details")? {
        only_attributes(details, &["number"])?;
        only_children(
            details,
            &["staff-lines", "staff-tuning", "capo", "staff-type"],
        )?;
        if details
            .attribute("number")
            .is_some_and(|staff| staff != "1")
        {
            return Err(invalid(
                "unsupportedTuning",
                "Only a fixed shared tuning is supported for a part.",
            ));
        }
        if let Some(capo) = read(details, "capo")? {
            state.declare_capo(capo, bar, cursor)?;
        }
        if cursor != Rational::ZERO && details.children.iter().any(|child| child.name != "capo") {
            return Err(invalid(
                "unsupportedTuning",
                "Only a fixed shared tuning is supported for a part.",
            ));
        }
        if singleton(details, "staff-type")?
            .map(scalar)
            .transpose()?
            .is_some_and(|kind| kind != "regular")
        {
            return Err(invalid(
                "staffType",
                "Only a regular staff can be imported.",
            ));
        }
        let staff_lines = read(details, "staff-lines")?;
        let pitch_tuning = reverse_tuning(details, staff_lines)?;
        if pitch_tuning.is_empty() && staff_lines.is_some_and(|count| count != 5) {
            candidate.loss(
                "staffLines",
                "The editor cannot preserve this custom staff line count.",
                Some(location),
            );
        }
        if !pitch_tuning.is_empty() {
            if !state.part.tuning.is_empty() && state.part.tuning != pitch_tuning
                || bar != 0 && state.part.tuning.is_empty()
            {
                return Err(invalid(
                    "retuning",
                    "A tuning change after the start of a score is outside the import profile.",
                ));
            }
            state.part.tuning = pitch_tuning;
            state.part.needs_tuning = true;
        }
    }
    if let Some(transposition) = singleton(node, "transpose")? {
        let new = transpose(transposition)?;
        let already_authored = state
            .part
            .staves
            .iter()
            .any(|staff| !staff.voices.is_empty());
        let conflicts = match state.part.transpose {
            Some(earlier) => earlier != new,
            None => bar != 0 || already_authored,
        };
        if cursor != Rational::ZERO || conflicts {
            return Err(invalid(
                "transpositionChange",
                "A written transposition must stay fixed for a part.",
            ));
        }
        state.part.transpose = Some(new);
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Previous {
    staff: u8,
    voice: u8,
    index: usize,
    onset: Rational,
}

struct MeasureState {
    cursor: Rational,
    high_water: Rational,
    previous: Option<Previous>,
    grace_sequence: u16,
    repeat_start: bool,
    repeat_end: Option<u8>,
}

impl Default for MeasureState {
    fn default() -> Self {
        Self {
            cursor: Rational::ZERO,
            high_water: Rational::ZERO,
            previous: None,
            grace_sequence: 0,
            repeat_start: false,
            repeat_end: None,
        }
    }
}

fn ties(note: &Node, notations: Option<&Node>) -> Result<(bool, bool), Issue> {
    let read = |markers: Vec<&Node>| -> Result<(bool, bool), Issue> {
        let mut start = false;
        let mut stop = false;
        for marker in markers {
            empty_marker(marker)?;
            only_attributes(marker, &["type", "number", "placement", "orientation"])?;
            if marker
                .attribute("number")
                .is_some_and(|number| number != "1")
            {
                return Err(invalid(
                    "invalidTie",
                    "Numbered simultaneous ties are outside the import profile.",
                ));
            }
            match marker.attribute("type") {
                Some("start") if !start => start = true,
                Some("stop") if !stop => stop = true,
                Some("continue") if !start && !stop && marker.name == "tied" => {
                    start = true;
                    stop = true;
                }
                _ => {
                    return Err(invalid(
                        "invalidTie",
                        "The source contains an unsupported or duplicate tie marker.",
                    ));
                }
            }
        }
        Ok((start, stop))
    };
    let playback = read(note.named("tie").collect())?;
    let printed = read(
        notations
            .into_iter()
            .flat_map(|node| node.named("tied"))
            .collect(),
    )?;
    if playback != (false, false) && printed != (false, false) && playback != printed {
        return Err(invalid(
            "invalidTie",
            "The sounding and written tie markers disagree.",
        ));
    }
    Ok((playback.0 || printed.0, playback.1 || printed.1))
}

fn fretting(notations: Option<&Node>) -> Result<Option<Stop>, Issue> {
    let Some(technical) = notations
        .map(|parent| singleton(parent, "technical"))
        .transpose()?
        .flatten()
    else {
        return Ok(None);
    };
    only_children(technical, &["string", "fret"])?;
    Ok(Some(Stop {
        string: number(required(technical, "string")?)?,
        fret: number(required(technical, "fret")?)?,
    }))
}

fn written_note(
    part: &mut PartState,
    note: &Node,
    location: Location,
    candidate: &mut Candidate,
) -> Result<Option<NoteData>, Issue> {
    let notations = singleton(note, "notations")?;
    if let Some(notations) = notations {
        only_children(notations, &["tied", "technical", "tuplet"])?;
        if notations.child("tuplet").is_some() {
            return Err(invalid(
                "unsupportedTupletGrouping",
                "Explicit tuplet groups are outside the import profile. Exact per-note time modification is supported.",
            ));
        }
    }
    let (tie_start, tie_stop) = ties(note, notations)?;
    let stop = fretting(notations)?;
    let pitch = singleton(note, "pitch")?;
    let unpitched = singleton(note, "unpitched")?;
    let rest = singleton(note, "rest")?;
    if [pitch, unpitched, rest].into_iter().flatten().count() != 1 {
        return Err(invalid(
            "invalidNote",
            "A source note must be exactly one pitch, named unpitched sound or written rest.",
        ));
    }
    if let Some(rest) = rest {
        only_attributes(rest, &["measure"])?;
        if !matches!(rest.attribute("measure"), None | Some("yes" | "no")) {
            return Err(invalid(
                "invalidRest",
                "The measure-rest flag must be yes or no.",
            ));
        }
        only_children(rest, &["display-step", "display-octave"])?;
        if stop.is_some() || tie_start || tie_stop {
            return Err(invalid(
                "invalidRest",
                "A rest cannot have fingering or ties.",
            ));
        }
        if !rest.children.is_empty() {
            let [step, octave] = rest.children.as_slice() else {
                return Err(invalid(
                    "invalidRest",
                    "A rest's staff position requires a display step and octave.",
                ));
            };
            if step.name != "display-step"
                || octave.name != "display-octave"
                || !matches!(scalar(step)?, "A" | "B" | "C" | "D" | "E" | "F" | "G")
                || number::<u8>(octave)? > 9
            {
                return Err(invalid(
                    "invalidRest",
                    "A rest's staff position must name a valid display step followed by octave 0–9.",
                ));
            }
            return Err(invalid(
                "unsupportedRestPlacement",
                "An explicitly placed rest is outside the import profile.",
            ));
        }
        return Ok(None);
    }
    if let Some(unpitched) = unpitched {
        only_children(unpitched, &["display-step", "display-octave"])?;
        if !unpitched.children.is_empty() {
            candidate.loss(
                "unpitchedDisplay",
                "The named percussion sound is retained. Its custom staff position is unavailable.",
                Some(location),
            );
        }
        let instrument = required(note, "instrument")?
            .attribute("id")
            .ok_or_else(|| missing("instrument id"))?;
        let sound = match part
            .part
            .sounds
            .iter()
            .position(|sound| sound.source == instrument)
        {
            Some(sound) => sound,
            None => {
                let name = part.instrument_names.get(instrument).ok_or_else(|| {
                    invalid(
                        "unknownPercussion",
                        "An unpitched note refers to an undeclared named sound.",
                    )
                })?;
                let sound = part.part.sounds.len();
                part.part.sounds.push(Sound {
                    source: instrument.to_owned(),
                    name: name.clone(),
                    midi: None,
                });
                sound
            }
        };
        return Ok(Some(NoteData {
            written: None,
            stop,
            sound: Some(sound as u16),
            tie_start,
            tie_stop,
            mark: None,
            vibrato: Default::default(),
            bend: None,
            location,
        }));
    }
    if let Some(instrument) = singleton(note, "instrument")? {
        let id = instrument
            .attribute("id")
            .ok_or_else(|| missing("instrument id"))?;
        if !part.instrument_names.contains_key(id) {
            return Err(invalid(
                "unknownInstrument",
                "The note refers to an undeclared score instrument.",
            ));
        }
        candidate.loss("instrumentChange", "The note's pitch is retained. The editor cannot show individual pitched instrument assignments.", Some(location));
    }
    if !part.part.sounds.is_empty() {
        return Err(invalid(
            "mixedInstrument",
            "Pitched notes and a named percussion kit cannot share a part.",
        ));
    }
    let written = pitch
        .map(|pitch| written_pitch(pitch, ["step", "alter", "octave"]))
        .transpose()?;
    if let Some(accidental) = singleton(note, "accidental")? {
        let alteration = match scalar(accidental)? {
            "flat-flat" => -2,
            "flat" => -1,
            "natural" => 0,
            "sharp" => 1,
            "double-sharp" | "sharp-sharp" => 2,
            _ => {
                return Err(invalid(
                    "unsupportedAccidental",
                    "The printed accidental is outside the import profile.",
                ));
            }
        };
        if !written.is_some_and(|pitch| pitch.alteration == alteration) {
            return Err(invalid(
                "accidentalConflict",
                "The written accidental and the pitch spelling disagree.",
            ));
        }
    }
    Ok(Some(NoteData {
        written,
        stop,
        sound: None,
        tie_start,
        tie_stop,
        mark: None,
        vibrato: Default::default(),
        bend: None,
        location,
    }))
}

fn measure_note(
    part: &mut PartState,
    measure: &mut MeasureState,
    node: &Node,
    bar: u16,
    mut location: Location,
    candidate: &mut Candidate,
) -> Result<(), Issue> {
    only_children(
        node,
        &[
            "pitch",
            "unpitched",
            "rest",
            "duration",
            "type",
            "voice",
            "staff",
            "dot",
            "chord",
            "grace",
            "tie",
            "notations",
            "time-modification",
            "instrument",
            "stem",
            "beam",
            "accidental",
        ],
    )?;
    only_attributes(
        node,
        &[
            "default-x",
            "default-y",
            "relative-x",
            "relative-y",
            "font-family",
            "font-size",
            "font-style",
            "font-weight",
            "color",
            "id",
        ],
    )?;
    let voice = read(node, "voice")?.unwrap_or(1_u8);
    let staff_number = read(node, "staff")?.unwrap_or(1_u8);
    location.voice = voice;
    location.staff = staff_number;
    if voice == 0 || voice > VOICE_LIMIT {
        return Err(invalid("voiceLimit", "Voice numbers must be between 1 and 16.").at(location));
    }
    for layout in ["stem", "beam", "accidental"] {
        if node.child(layout).is_some() {
            candidate.warning(
                "notePresentation",
                format!(
                    "The editor derives {layout} presentation from the retained pitch and rhythm."
                ),
                Some(location),
            );
        }
    }
    let source =
        written_note(part, node, location, candidate).map_err(|issue| issue.at(location))?;
    if source.as_ref().is_some_and(|note| note.stop.is_some()) {
        part.part.needs_tuning = true;
    }
    let grace = singleton(node, "grace")?;
    let grace_slash = grace
        .map(|item| {
            empty_marker(item)?;
            only_attributes(item, &["slash"])?;
            match item.attribute("slash") {
                None | Some("no") => Ok(false),
                Some("yes") => Ok(true),
                _ => Err(invalid(
                    "invalidGrace",
                    "The grace slash must be yes or no.",
                )),
            }
        })
        .transpose()?;
    let length = match (grace, singleton(node, "duration")?) {
        (Some(_), None) => Rational::ZERO,
        (None, Some(value)) => part.duration(value)?,
        _ => {
            return Err(invalid(
                "invalidDuration",
                "Each ordinary event requires a duration. Grace notes cannot have a duration.",
            ));
        }
    };
    if grace.is_none() && length <= Rational::ZERO || grace.is_some() && source.is_none() {
        return Err(invalid(
            "invalidDuration",
            "Ordinary notes and rests require positive duration. Grace rests are unsupported.",
        ));
    }
    let measure_rest = node
        .child("rest")
        .is_some_and(|rest| rest.attribute("measure") == Some("yes"));
    if measure_rest {
        let meter = part.meter.ok_or_else(|| missing("time signature"))?;
        if measure.cursor != Rational::ZERO || length != meter.nominal_length().value() {
            return Err(invalid(
                "invalidMeasureRest",
                "A full-measure rest must start at the measure's beginning and occupy the entire declared meter.",
            ));
        }
    }
    let value = written_value(node, length, measure_rest)?;
    if measure_rest && (value.base != Base::Whole || value.dots != 0 || value.tuplet.is_some()) {
        candidate.loss(
            "measureRestGlyph",
            "The full-measure rest duration is preserved. Its rest symbol is outside the editable profile.",
            Some(location),
        );
    }
    if grace.is_none() && value_length(value)? != length {
        return Err(invalid(
            "rhythmMismatch",
            "Written value and effective duration disagree.",
        ));
    }
    let events = part.staff(staff_number)?.voices.entry(voice).or_default();
    if let Some(marker) = singleton(node, "chord")? {
        empty_marker(marker)?;
        let previous = measure
            .previous
            .filter(|prev| prev.staff == staff_number && prev.voice == voice)
            .ok_or_else(|| {
                invalid(
                    "chordOnset",
                    "The chord has no preceding note in its voice and staff.",
                )
            })?;
        let chord = &mut events[previous.index];
        if chord.notes.is_empty()
            || chord.value != value
            || chord.length != length.into()
            || chord.grace.map(|grace| grace.slashed) != grace_slash
            || chord.onset != previous.onset.into()
        {
            return Err(invalid(
                "chordRhythm",
                "Chord members must agree on onset, written value and duration.",
            ));
        }
        chord
            .notes
            .push(source.ok_or_else(|| invalid("invalidChord", "A chord cannot contain a rest."))?);
        if chord.notes.len() > librecompose_project_core::Event::MAX_NOTES {
            return Err(invalid(
                "chordLimit",
                "A chord may contain at most 128 notes.",
            ));
        }
    } else {
        let mut grace = None;
        if let Some(slashed) = grace_slash {
            let sequence = measure.grace_sequence;
            measure.grace_sequence = sequence
                .checked_add(1)
                .ok_or_else(|| invalid("graceLimit", "Too many grace events in a measure."))?;
            grace = Some(GraceData { sequence, slashed });
        }
        let onset = measure.cursor;
        measure.previous = Some(Previous {
            staff: staff_number,
            voice,
            index: events.len(),
            onset,
        });
        events.push(EventData {
            bar,
            onset: onset.into(),
            length: length.into(),
            value,
            notes: source.into_iter().collect(),
            grace,
            tremolo_bar_vibrato: Default::default(),
            pick_stroke: None,
            beat_text: None,
        });
        measure.cursor = sum(measure.cursor, length)?;
        measure.high_water = measure.high_water.max(measure.cursor);
    }
    Ok(())
}

fn move_cursor(part: &mut PartState, measure: &mut MeasureState, node: &Node) -> Result<(), Issue> {
    only_children(
        node,
        if node.name == "forward" {
            &["duration", "voice", "staff"]
        } else {
            &["duration"]
        },
    )?;
    if node.name == "forward" {
        let voice = read::<u8>(node, "voice")?;
        let staff = read::<u8>(node, "staff")?;
        if let Some(voice) = voice
            && (voice == 0 || voice > VOICE_LIMIT)
        {
            return Err(invalid(
                "voiceLimit",
                "Voice numbers must be between 1 and 16.",
            ));
        }
        if voice.is_some() || staff.is_some() {
            part.staff(staff.unwrap_or(1))?
                .voices
                .entry(voice.unwrap_or(1))
                .or_default();
        }
    }
    let duration = part.duration(required(node, "duration")?)?;
    if duration <= Rational::ZERO {
        return Err(invalid(
            "invalidDuration",
            "A cursor move needs a positive duration.",
        ));
    }
    let direction =
        Rational::new(if node.name == "forward" { 1 } else { -1 }, 1).expect("valid sign");
    measure.cursor = sum(
        measure.cursor,
        duration
            .checked_mul(direction)
            .ok_or_else(|| invalid("rationalRange", "Cursor move exceeds the exact range."))?,
    )?;
    if measure.cursor < Rational::ZERO {
        return Err(invalid(
            "cursorUnderflow",
            "A backup moved before the start of its measure.",
        ));
    }
    measure.high_water = measure.high_water.max(measure.cursor);
    measure.previous = None;
    Ok(())
}

fn dynamic(node: &Node) -> Result<DynamicData, Issue> {
    let [mark] = node.children.as_slice() else {
        return Err(invalid(
            "unsupportedDynamic",
            "Expected one named dynamic level.",
        ));
    };
    empty_marker(mark)?;
    match mark.name.as_str() {
        "ppp" => Ok(DynamicData::Ppp),
        "pp" => Ok(DynamicData::Pp),
        "p" => Ok(DynamicData::P),
        "mp" => Ok(DynamicData::Mp),
        "mf" => Ok(DynamicData::Mf),
        "f" => Ok(DynamicData::F),
        "ff" => Ok(DynamicData::Ff),
        "fff" => Ok(DynamicData::Fff),
        _ => Err(invalid(
            "unsupportedDynamic",
            "The authored dynamic is outside the import profile.",
        )),
    }
}

fn sound_tempo(sound: &Node) -> Result<Option<Rational>, Issue> {
    only_attributes(sound, &["tempo"])?;
    only_children(sound, &[])?;
    sound.attribute("tempo").map(decimal).transpose()
}

fn tempo_direction(
    part: &mut PartState,
    node: &Node,
    bar: u16,
    cursor: Rational,
) -> Result<(), Issue> {
    only_children(
        node,
        &["direction-type", "offset", "voice", "staff", "sound"],
    )?;
    let mut types = node.named("direction-type").peekable();
    if types.peek().is_none() {
        return Err(missing("direction-type"));
    }
    let (offset, affects_sound) = if let Some(item) = singleton(node, "offset")? {
        only_attributes(item, &["sound"])?;
        let affects_sound = match item.attribute("sound") {
            Some("yes") => true,
            None | Some("no") => false,
            _ => {
                return Err(invalid(
                    "invalidDirectionOffset",
                    "An offset's sound attribute must be yes or no.",
                ));
            }
        };
        (part.ticks(item)?, affects_sound)
    } else {
        (Rational::ZERO, false)
    };
    let written_onset = sum(cursor, offset)?;
    if written_onset < Rational::ZERO {
        return Err(invalid(
            "invalidDirectionOffset",
            "A direction offset is before the start of a measure.",
        ));
    }
    let sounding_onset = if affects_sound { written_onset } else { cursor };
    let sounded = singleton(node, "sound")?
        .map(sound_tempo)
        .transpose()?
        .flatten();
    let mut printed = None;
    let channel = read(node, "voice")?;
    let staff = read(node, "staff")?.unwrap_or(1);
    for kinds in types {
        only_children(kinds, &["metronome", "dynamics"])?;
        if kinds.children.is_empty() {
            return Err(invalid(
                "invalidDirectionType",
                "A MusicXML direction-type must contain a supported mark.",
            ));
        }
        if let Some(dynamics) = singleton(kinds, "dynamics")? {
            part.staff(staff)?.dynamics.push((
                bar,
                written_onset.into(),
                channel,
                dynamic(dynamics)?,
            ));
        }
        if let Some(metronome) = singleton(kinds, "metronome")? {
            only_children(metronome, &["beat-unit", "beat-unit-dot", "per-minute"])?;
            let base = note_base(scalar(required(metronome, "beat-unit")?)?)?;
            for dot in metronome.named("beat-unit-dot") {
                empty_marker(dot)?;
            }
            let dots = u8::try_from(metronome.named("beat-unit-dot").count())
                .map_err(|_| invalid("invalidTempo", "Too many dots on a tempo mark."))?;
            let speed = decimal(scalar(required(metronome, "per-minute")?)?)?;
            if printed
                .replace((
                    Value {
                        base,
                        dots,
                        tuplet: None,
                    },
                    speed,
                ))
                .is_some()
            {
                return Err(invalid(
                    "invalidTempo",
                    "A direction cannot contain two written tempo marks.",
                ));
            }
        }
    }
    match (printed, sounded) {
        (Some((beat, speed)), played) => {
            if played.is_some() && written_onset != sounding_onset {
                return Err(invalid(
                    "tempoPositionConflict",
                    format!(
                        "The written tempo is at measure offset {written_onset}, but its sound is at {sounding_onset}. This importer requires one position for both."
                    ),
                ));
            }
            let beat_length = value_length(beat)?;
            if played.is_some_and(|played| speed.checked_mul(beat_length) != Some(played)) {
                return Err(invalid(
                    "tempoConflict",
                    "The written and sounding tempos disagree.",
                ));
            }
            part.tempos.push(TempoData {
                bar,
                onset: written_onset.into(),
                beat,
                per_minute: speed.into(),
            });
        }
        (None, Some(speed)) => push_quarter_tempo(part, bar, sounding_onset, speed),
        (None, None) => {}
    }
    Ok(())
}

fn push_quarter_tempo(part: &mut PartState, bar: u16, onset: Rational, speed: Rational) {
    part.tempos.push(TempoData {
        bar,
        onset: onset.into(),
        beat: Value {
            base: Base::Quarter,
            dots: 0,
            tuplet: None,
        },
        per_minute: speed.into(),
    });
}

fn repeat(
    measure: &mut MeasureState,
    barline: &Node,
    candidate: &mut Candidate,
    location: Location,
) -> Result<(), Issue> {
    only_children(barline, &["bar-style", "repeat"])?;
    let side = barline.attribute("location").unwrap_or("right");
    if !matches!(side, "left" | "right" | "middle") {
        return Err(invalid(
            "invalidBarline",
            "A barline location must be left, right or middle.",
        ));
    }
    if let Some(repeat) = singleton(barline, "repeat")? {
        empty_marker(repeat)?;
        only_attributes(repeat, &["direction", "times"])?;
        match (side, repeat.attribute("direction")) {
            ("left", Some("forward"))
                if !measure.repeat_start && repeat.attribute("times").is_none() =>
            {
                measure.repeat_start = true
            }
            ("right", Some("backward")) if measure.repeat_end.is_none() => {
                measure.repeat_end = Some(
                    repeat
                        .attribute("times")
                        .map_or(Ok(2), |times| from_text(times, "repeat times"))?,
                );
            }
            _ => {
                return Err(invalid(
                    "invalidRepeat",
                    "The repeat location, direction or count is unsupported.",
                ));
            }
        }
    }
    if side == "middle" {
        candidate.loss(
            "interiorBarline",
            "The editor cannot show an interior barline at its source position.",
            Some(location),
        );
    } else if barline.child("bar-style").is_some() {
        candidate.warning(
            "barlineStyle",
            "Custom barline appearance is not retained.",
            Some(location),
        );
    }
    Ok(())
}

fn read_measure(
    part: &mut PartState,
    node: &Node,
    part_number: u16,
    candidate: &mut Candidate,
    notes: &mut usize,
    minor_modes: &mut MinorModeNotices,
) -> Result<(), Issue> {
    if part.bars.len() >= BAR_LIMIT {
        return Err(invalid(
            "measureLimit",
            "A part may contain at most 1024 measures.",
        ));
    }
    let bar = part.bars.len() as u16;
    let start = Location {
        part: part_number,
        measure: bar + 1,
        ..Location::default()
    };
    let number = node
        .attribute("number")
        .filter(|number| !number.is_empty() && number.len() <= 64)
        .ok_or_else(|| missing("measure number"))?
        .to_owned();
    let pickup = match node.attribute("implicit") {
        Some("yes") if bar == 0 => true,
        Some("yes") => {
            return Err(invalid(
                "unsupportedImplicitMeasure",
                "Only a first-measure pickup can be implicit.",
            )
            .at(start));
        }
        None | Some("no") => false,
        _ => {
            return Err(invalid(
                "invalidMeasure",
                "A measure's implicit attribute must be yes or no.",
            )
            .at(start));
        }
    };
    let mut measure = MeasureState::default();
    for (index, item) in node.children.iter().enumerate() {
        let location = Location {
            element: index as u32 + 1,
            ..start
        };
        if !matches!(item.name.as_str(), "note" | "direction" | "sound") {
            measure.previous = None;
        }
        let outcome = match item.name.as_str() {
            "attributes" => attributes(
                part,
                item,
                bar,
                measure.cursor,
                location,
                candidate,
                minor_modes,
            ),
            "note" => {
                *notes += 1;
                if *notes > NOTE_LIMIT {
                    return Err(invalid(
                        "noteLimit",
                        "A file may contain at most 65,536 source notes and rests.",
                    )
                    .at(location));
                }
                part.used_initial_setup = true;
                measure_note(part, &mut measure, item, bar, location, candidate)
            }
            "forward" | "backup" => move_cursor(part, &mut measure, item),
            "direction" => tempo_direction(part, item, bar, measure.cursor),
            "sound" => sound_tempo(item).map(|tempo| {
                if let Some(speed) = tempo {
                    push_quarter_tempo(part, bar, measure.cursor, speed);
                }
            }),
            "barline" => repeat(&mut measure, item, candidate, location),
            "print" => {
                candidate.warning(
                    "pageLayout",
                    "Source page layout is left to the editor.",
                    Some(location),
                );
                Ok(())
            }
            _ => Err(invalid(
                "unsupportedMeasureElement",
                format!("Unsupported MusicXML measure content: {}.", item.name),
            )),
        };
        outcome.map_err(|issue| {
            if issue.location.is_some() {
                issue
            } else {
                issue.at(location)
            }
        })?;
    }
    let meter = part
        .meter
        .ok_or_else(|| missing("time signature").at(start))?;
    if measure.high_water > meter.nominal_length().value() {
        return Err(invalid(
            "measureOverrun",
            "A note or cursor exceeds the declared meter.",
        )
        .at(start));
    }
    let length = if pickup {
        measure.high_water
    } else {
        meter.nominal_length().value()
    };
    part.bars.push(Bar {
        number,
        beats: meter.numerator(),
        beat_type: meter.denominator(),
        length: length.into(),
        pickup,
        repeat_start: measure.repeat_start,
        repeat_end: measure.repeat_end,
    });
    Ok(())
}

struct DeclaredPart<'a> {
    id: &'a str,
    sounds: Vec<Sound>,
    instrument_names: HashMap<String, String>,
    fretted_program: bool,
    other_pitched_program: bool,
}

fn declared_parts<'a>(
    list: &'a Node,
    candidate: &mut Candidate,
) -> Result<Vec<DeclaredPart<'a>>, Issue> {
    only_children(list, &["part-group", "score-part"])?;
    let mut result = Vec::new();
    let mut seen_parts = HashSet::new();
    let mut open_groups = HashSet::new();
    for definition in &list.children {
        if definition.name == "part-group" {
            let number = definition.attribute("number").unwrap_or("1");
            match definition.attribute("type") {
                Some("start") if open_groups.insert(number) => candidate.warning(
                    "partGrouping",
                    "Grouped parts stay distinct. The visual group bracket is not stored.",
                    None,
                ),
                Some("stop") if open_groups.remove(number) => {}
                _ => {
                    return Err(invalid(
                        "invalidPartGroup",
                        "The source has unbalanced or overlapping group identifiers.",
                    ));
                }
            }
            continue;
        }
        let id = definition
            .attribute("id")
            .filter(|id| !id.is_empty() && id.len() <= 128)
            .ok_or_else(|| missing("score-part id"))?;
        if result.len() >= PART_LIMIT || !seen_parts.insert(id) {
            return Err(invalid(
                "partLimit",
                "The score repeats a part identifier or has more than 32 parts.",
            ));
        }
        only_children(
            definition,
            &[
                "part-name",
                "part-abbreviation",
                "score-instrument",
                "midi-instrument",
                "midi-device",
            ],
        )?;
        let name = scalar(required(definition, "part-name")?)?;
        if matches!(
            candidate.source().format,
            SourceFormat::MusicXml | SourceFormat::Mxl
        ) && (name != "Guitar"
            || definition
                .named("part-abbreviation")
                .any(|label| !label.text().is_empty()))
        {
            candidate.warning(
                "partLabel",
                "The source part name or abbreviation is omitted. The editor uses its own part label.",
                Some(Location {
                    part: result.len() as u16 + 1,
                    ..Location::default()
                }),
            );
        }
        let mut names = HashMap::new();
        for instrument in definition.named("score-instrument") {
            let id = instrument
                .attribute("id")
                .ok_or_else(|| missing("score instrument id"))?;
            let name = scalar(required(instrument, "instrument-name")?)?;
            if names.insert(id, name).is_some() || names.len() > 256 {
                return Err(invalid(
                    "instrumentLimit",
                    "The score repeats an instrument identifier or has too many named sounds.",
                ));
            }
        }
        let mut sounds = Vec::new();
        let mut seen_midi = HashSet::new();
        let mut fretted_program = false;
        let mut other_pitched_program = false;
        if definition.child("midi-device").is_some() {
            candidate.warning(
                "midiDevice",
                "The source MIDI device is omitted from the candidate.",
                None,
            );
        }
        for midi in definition.named("midi-instrument") {
            only_children(
                midi,
                &[
                    "midi-channel",
                    "midi-name",
                    "midi-bank",
                    "midi-program",
                    "midi-unpitched",
                    "volume",
                    "pan",
                    "elevation",
                ],
            )?;
            let id = midi
                .attribute("id")
                .ok_or_else(|| missing("midi instrument id"))?;
            let name = names
                .get(id)
                .ok_or_else(|| missing("MIDI score instrument name"))?;
            if !seen_midi.insert(id) {
                return Err(invalid(
                    "duplicateMidiInstrument",
                    "The same MIDI instrument has more than one declaration.",
                ));
            }
            if let Some(unpitched) = read::<u8>(midi, "midi-unpitched")? {
                if !(1..=128).contains(&unpitched) {
                    return Err(invalid(
                        "invalidPercussion",
                        "An unpitched MIDI instrument is out of range.",
                    ));
                }
                sounds.push(Sound {
                    source: id.to_owned(),
                    name: (*name).to_owned(),
                    midi: Some(unpitched - 1),
                });
            }
            if let Some(program) = read::<u8>(midi, "midi-program")? {
                if !(1..=128).contains(&program) {
                    return Err(invalid(
                        "invalidMidiProgram",
                        "A MIDI instrument program is outside 1–128.",
                    ));
                }
                if midi.child("midi-unpitched").is_none() {
                    fretted_program |= (25..=32).contains(&program);
                    other_pitched_program |= !(25..=32).contains(&program);
                }
            }
            if midi
                .children
                .iter()
                .any(|child| child.name != "midi-unpitched")
            {
                candidate.warning(
                    "midiSettings",
                    "Playback settings other than the named percussion MIDI note are omitted.",
                    None,
                );
            }
        }
        let instrument_names = names
            .into_iter()
            .map(|(id, name)| (id.to_owned(), name.to_owned()))
            .collect();
        result.push(DeclaredPart {
            id,
            sounds,
            instrument_names,
            fretted_program,
            other_pitched_program,
        });
    }
    if !open_groups.is_empty() || result.is_empty() {
        return Err(invalid(
            "invalidPartList",
            "The part list is empty or has an unclosed group.",
        ));
    }
    Ok(result)
}

pub(in crate::import) fn score(
    root: &Node,
    candidate: &mut Candidate,
    minor_mode: MinorModePolicy,
) -> Result<ScoreData, Issue> {
    if root.has_default_namespace() {
        return Err(invalid(
            "unsupportedXmlNamespace",
            "The MusicXML 4.0 partwise profile uses unqualified element names without a default namespace.",
        ));
    }
    if root.name != "score-partwise" || root.attribute("version") != Some("4.0") {
        return Err(invalid(
            "unsupportedMusicXml",
            "Expected a MusicXML 4.0 score-partwise document.",
        ));
    }
    if matches!(
        candidate.report.source.format,
        SourceFormat::MusicXml | SourceFormat::Mxl
    ) {
        candidate.report.source.version = Some("4.0".to_owned());
    }
    only_children(
        root,
        &[
            "work",
            "movement-number",
            "movement-title",
            "identification",
            "defaults",
            "credit",
            "part-list",
            "part",
        ],
    )?;
    if singleton(root, "defaults")?
        .is_some_and(|defaults| defaults.child("concert-score").is_some())
    {
        return Err(invalid(
            "unsupportedConcertScore",
            "MusicXML with an explicit concert-score convention is outside the written-pitch import profile.",
        ));
    }
    if root
        .children
        .iter()
        .any(|child| !matches!(child.name.as_str(), "part-list" | "part"))
    {
        candidate.warning(
            "documentMetadata",
            "Titles, credits and page settings are omitted from the editable score.",
            None,
        );
    }
    let declarations = declared_parts(required(root, "part-list")?, candidate)?;
    let mut score = ScoreData {
        bars: Vec::new(),
        parts: Vec::new(),
        tempos: Vec::new(),
        gp_transitions: Vec::new(),
    };
    let mut notes = 0;
    let mut minor_modes = MinorModeNotices {
        policy: minor_mode,
        disclosed: false,
    };
    let mut bodies = root.named("part");
    for (
        index,
        DeclaredPart {
            id,
            sounds,
            instrument_names,
            fretted_program,
            other_pitched_program,
        },
    ) in declarations.into_iter().enumerate()
    {
        let source = bodies
            .next()
            .filter(|part| part.attribute("id") == Some(id))
            .ok_or_else(|| {
                invalid(
                    "partOrder",
                    "Score parts must match declarations exactly once in score order.",
                )
            })?;
        only_children(source, &["measure"])?;
        let mut part = PartState {
            part: PartData {
                sounds,
                needs_tuning: fretted_program,
                ..PartData::default()
            },
            instrument_names,
            ..PartState::default()
        };
        for measure in source.named("measure") {
            read_measure(
                &mut part,
                measure,
                index as u16 + 1,
                candidate,
                &mut notes,
                &mut minor_modes,
            )?;
        }
        if other_pitched_program && part.part.needs_tuning {
            candidate.loss(
                "instrumentProgramConflict",
                "The fretted notes are preserved. A source MIDI program names a non-guitar pitched instrument, so this part is review-only.",
                Some(Location { part: index as u16 + 1, ..Location::default() }),
            );
        }
        if part.bars.is_empty() {
            return Err(invalid(
                "emptyPart",
                "Each declared part needs at least one measure.",
            ));
        }
        if index == 0 {
            score.bars = part.bars;
        } else {
            if score.bars.len() != part.bars.len() {
                return Err(invalid(
                    "measureAlignment",
                    "Parts disagree about the number of measures.",
                ));
            }
            for (global, local) in score.bars.iter_mut().zip(part.bars) {
                let Bar {
                    repeat_start,
                    repeat_end,
                    ..
                } = local;
                if (global.repeat_end.is_some()
                    && repeat_end.is_some()
                    && global.repeat_end != repeat_end)
                    || global.number != local.number
                    || global.beats != local.beats
                    || global.beat_type != local.beat_type
                    || global.pickup != local.pickup
                {
                    return Err(invalid(
                        "measureAlignment",
                        "Parts have inconsistent measure numbering, meter, pickup or repeats.",
                    ));
                }
                if local.pickup && local.length.checked()? > global.length.checked()? {
                    global.length = local.length;
                }
                global.repeat_start |= repeat_start;
                global.repeat_end = global.repeat_end.or(repeat_end);
            }
        }
        score.tempos.extend(part.tempos);
        part.part.capo = part.explicit_capo.unwrap_or(0);
        score.parts.push(part.part);
    }
    if bodies.next().is_some() {
        return Err(invalid(
            "undeclaredPart",
            "The score includes a part absent from its part list.",
        ));
    }
    let mut tempos = BTreeMap::new();
    for tempo in score.tempos.drain(..) {
        let at = (tempo.bar, tempo.onset.checked()?);
        if tempos
            .insert(at, tempo)
            .is_some_and(|earlier| earlier != tempo)
        {
            return Err(invalid(
                "tempoConflict",
                "The score has different tempos at one source position.",
            ));
        }
    }
    score.tempos = tempos.into_values().collect();
    candidate.report.capabilities = [
        "writtenPitch",
        "exactRhythm",
        "tuningAndFret",
        "staffAndVoice",
        "ordinaryTies",
        "writtenTempo",
        "ordinaryRepeats",
        "reviewBeforeReplace",
    ]
    .map(str::to_owned)
    .into();
    Ok(score)
}
