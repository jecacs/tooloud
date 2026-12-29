//! Evidence for written vibrato on an ordinary GP7 or GP6 occurrence.

use librecompose_project_core::{
    FrettedVibrato, KeySignature, Rational, TimeSignature, WrittenValue,
};
use serde::{Deserialize, Deserializer, Serialize, de::IntoDeserializer};

use crate::{Base, Pitch, Stop, Value, protocol::object};

use super::super::{
    Issue, Location, Report, Source, SourceFormat,
    build::{
        BAR_LIMIT, DynamicData, EDITABLE_EVENTS_PER_BAR, Fraction, GpMark, GpQualification,
        IMPORTED_GUITAR_FRET_LIMIT, ScoreData, editable_written_value,
    },
    gpif_major,
    xml::Node,
};
use super::{
    MAX_PROJECTION, Review,
    pair::ticks,
    preflight::{Gpif, STANDARD_TUNING, complete_bar, declarations_named},
    problem, projection,
};

pub(in crate::import) const CAPABILITY: &str = "gpWrittenVibrato";
pub(in crate::import) const NOTICE: &str = "gpVibratoPreview";

fn meter_length(meter: [u8; 2]) -> Option<Rational> {
    let [beats, unit] = meter;
    match (beats, unit) {
        (2, 2 | 4) | (3 | 4, 4) | (6 | 9 | 12, 8) => TimeSignature::new(beats, unit)
            .ok()
            .map(|meter| meter.nominal_length().value()),
        _ => None,
    }
}

fn timing(onset: Rational, value: WrittenValue) -> Option<(Rational, [i64; 4])> {
    if value.tuplet().is_some() || !editable_written_value(value) {
        return None;
    }
    let length = value.length().value();
    let start = ticks(onset)?;
    let duration = ticks(length)?;
    Some((length, [start, duration, start, duration]))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::import) enum Width {
    #[default]
    Clear,
    Slight,
    Wide,
}

impl Width {
    pub(in crate::import) fn is_clear(&self) -> bool {
        *self == Self::Clear
    }

    fn from_reader(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Clear),
            1 => Some(Self::Slight),
            2 => Some(Self::Wide),
            _ => None,
        }
    }

    pub(in crate::import) fn fretted(self) -> Option<FrettedVibrato> {
        match self {
            Self::Clear => None,
            Self::Slight => Some(FrettedVibrato::Slight),
            Self::Wide => Some(FrettedVibrato::Wide),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) enum Declaration {
    #[default]
    Absent,
    Written(Width),
    Invalid,
}

impl Declaration {
    pub(super) fn read<'a>(
        owner: &Node,
        mut declarations: impl Iterator<Item = &'a Node>,
        strength: impl FnOnce(&'a Node) -> Option<&'a str>,
    ) -> Self {
        let Some(declaration) = declarations.next() else {
            return Self::Absent;
        };
        if declarations.next().is_some()
            || !owner.has_only_attribute("id")
            || owner.has_marked_text()
            || !owner.text().is_empty()
        {
            return Self::Invalid;
        }
        match strength(declaration) {
            Some("Slight") => Self::Written(Width::Slight),
            Some("Wide") => Self::Written(Width::Wide),
            _ => Self::Invalid,
        }
    }

    pub(super) fn width(self) -> Option<Width> {
        match self {
            Self::Written(width) => Some(width),
            Self::Absent | Self::Invalid => None,
        }
    }
}

pub(super) fn declarations(node: &Node) -> usize {
    declarations_named(node, &["Vibrato", "VibratoWTremBar"])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::import) enum Container {
    Zip,
    Bcfs,
    Bcfz,
}

impl Container {
    pub(in crate::import) fn identify(bytes: &[u8]) -> Option<Self> {
        match bytes.get(..4) {
            Some(b"BCFS") => Some(Self::Bcfs),
            Some(b"BCFZ") => Some(Self::Bcfz),
            Some(b"PK\x03\x04") => Some(Self::Zip),
            _ => None,
        }
    }

    fn version(self, source: &Source) -> Option<&str> {
        let expected = match (self, source.format) {
            (Self::Zip, SourceFormat::Gp7) => "7",
            (Self::Bcfs | Self::Bcfz, SourceFormat::Gp6) => "6",
            _ => return None,
        };
        source
            .version
            .as_deref()
            .filter(|version| gpif_major(version) == Some(expected))
    }
}

pub(super) fn eligible(
    container: Container,
    source: &Source,
    tracks: &[Gpif],
    review: &Review,
) -> bool {
    let [track] = tracks else { return false };
    container.version(source).is_some()
        && track.exact_vibrato_declarations
        && track.ordinary_program
        && track.tuning == STANDARD_TUNING
        && track.capo == 0
        && !track.checked_electric
        && !track.pickup
        && review.losses.iter().all(|issue| issue.code == "gpVibrato")
        && review
            .warnings
            .iter()
            .all(|issue| permitted_disclosure(issue.code))
        && track.bars.iter().all(|bar| {
            meter_length(bar.meter).is_some()
                && !bar.blank
                && !bar.minor
                && !bar.repeat_start
                && bar.repeat_count == 0
                && bar.second_voice.is_empty()
                && (1..=EDITABLE_EVENTS_PER_BAR).contains(&bar.beats.len())
                && complete_bar(&bar.beats, bar.meter, false).is_ok()
                && bar.beats.iter().all(|beat| {
                    let mut strings = [false; 6];
                    beat.simple_rhythm
                        && beat
                            .rhythm
                            .written_value()
                            .is_ok_and(|(value, _)| timing(Rational::ZERO, value).is_some())
                        && !matches!(beat.vibrato, Declaration::Invalid)
                        && (beat.vibrato.width().is_none()
                            || beat
                                .notes
                                .iter()
                                .any(|note| note.mark != Some(GpMark::Dead)))
                        && beat.notes.iter().all(|note| {
                            !note.tie.is_present()
                                && note.fret <= IMPORTED_GUITAR_FRET_LIMIT
                                && !matches!(note.vibrato, Declaration::Invalid)
                                && (note.vibrato.width().is_none() || note.mark.is_none())
                                && note.physical_string(strings.len()).is_some_and(|string| {
                                    !std::mem::replace(&mut strings[usize::from(string - 1)], true)
                                })
                        })
                })
        })
}

fn permitted_disclosure(code: &str) -> bool {
    matches!(
        code,
        "gpArchiveLayout"
            | "gpPresentation"
            | "gpPartConfiguration"
            | "gpScoreLayout"
            | "gpTrackLayout"
            | "gpStaffLayout"
            | "gpBarLayout"
            | "gpKeyDisplay"
            | "gpTempoLabel"
            | "gpTrackLabel"
            | "gpTuningDisplay"
            | "gpSlashDisplay"
            | "gpChordDisplay"
            | "gpStaticSound"
            | "gpSoundLabel"
            | "gpMidiProgram"
            | "gpInferredSpelling"
    )
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct Proof {
    container: Container,
    format: SourceFormat,
    version: String,
    content_id: String,
    program: u8,
    bars: Vec<Bar>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Bar {
    meter: [u8; 2],
    key: i8,
    beats: Vec<Occurrence>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Occurrence {
    #[serde(deserialize_with = "object")]
    value: SimpleRhythm,
    ticks: [i64; 4],
    vibrato: Width,
    dynamic: Option<DynamicData>,
    tones: Vec<Tone>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SimpleRhythm {
    #[serde(deserialize_with = "read_base")]
    base: Base,
    dots: u8,
}

fn read_base<'de, D: Deserializer<'de>>(input: D) -> Result<Base, D::Error> {
    Base::deserialize(String::deserialize(input)?.into_deserializer())
}

impl From<SimpleRhythm> for Value {
    fn from(rhythm: SimpleRhythm) -> Self {
        Self {
            base: rhythm.base,
            dots: rhythm.dots,
            tuplet: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Tone {
    stop: Stop,
    written: Pitch,
    companion: Option<GpMark>,
    vibrato: Width,
}

pub(in crate::import) fn proof_issue(location: Option<Location>) -> Issue {
    let mut issue = problem(
        "gpVibratoProof",
        "The GP vibrato differs from the checked source occurrences.",
    );
    issue.location = location;
    issue
}

fn location(bar: usize, beat: usize) -> Location {
    Location {
        part: 1,
        staff: 1,
        voice: u8::from(beat != 0),
        measure: bar as u16 + 1,
        element: beat as u32,
    }
}

impl Proof {
    pub(super) fn from_reader(
        container: Container,
        source: &Source,
        guitar: &Gpif,
        scores: &[projection::Score],
    ) -> Result<Self, Issue> {
        Self::read_occurrences(container, source, guitar, scores, false)
    }

    pub(super) fn from_combined_reader(
        source: &Source,
        guitar: &Gpif,
        scores: &[projection::Score],
    ) -> Result<Self, Issue> {
        Self::read_occurrences(Container::Zip, source, guitar, scores, true)
    }

    fn read_occurrences(
        container: Container,
        source: &Source,
        guitar: &Gpif,
        scores: &[projection::Score],
        combined: bool,
    ) -> Result<Self, Issue> {
        let [score] = scores else {
            return Err(proof_issue(None));
        };
        let version = container.version(source).ok_or_else(|| proof_issue(None))?;
        if score.program != guitar.program
            || score.capo != guitar.capo
            || score.tuning != guitar.tuning
            || score.bars.len() != guitar.bars.len()
            || score.bars.len() > BAR_LIMIT
        {
            return Err(proof_issue(None));
        }
        let mut bars = Vec::with_capacity(guitar.bars.len());
        let mut occurrences = 0;
        let mut marked_note = false;
        for (index, (written, modeled)) in guitar.bars.iter().zip(&score.bars).enumerate() {
            let bar_issue = || proof_issue(Some(location(index, 0)));
            let nominal_length = meter_length(written.meter).ok_or_else(bar_issue)?;
            if !(1..=EDITABLE_EVENTS_PER_BAR).contains(&written.beats.len())
                || modeled.beats.len() != written.beats.len()
                || modeled.second_voice.is_some()
                || modeled.empty_placeholder
                || modeled.meter != written.meter
                || modeled.key != written.key
                || modeled.minor
                || modeled.pickup
                || modeled.repeat_start
                || modeled.repeat_count != 0
            {
                return Err(bar_issue());
            }
            let key = KeySignature::new(written.key).map_err(|_| bar_issue())?;
            let mut beats = Vec::with_capacity(written.beats.len());
            let mut onset = Rational::ZERO;
            for (beat, (raw, read)) in written.beats.iter().zip(&modeled.beats).enumerate() {
                let at = location(index, beat + 1);
                let disagree = || {
                    problem(
                        "gpVibratoReader",
                        "The pinned GP reader changed an occurrence required for written vibrato.",
                    )
                    .at(at)
                };
                let (value, _) = raw.rhythm.written_value().map_err(|_| disagree())?;
                let (length, expected_ticks) = timing(onset, value).ok_or_else(disagree)?;
                let end = onset.checked_add(length).ok_or_else(disagree)?;
                let vibrato = raw.vibrato.width().unwrap_or_default();
                let evidence = read.vibrato.as_ref().ok_or_else(disagree)?;
                let timing_agrees = if combined {
                    matches!(raw.vibrato, Declaration::Absent)
                        && read.ticks == Some(evidence.ticks)
                        && read.dynamic == Some(evidence.level)
                } else {
                    read.ticks.is_none()
                };
                occurrences += 1 + read.notes.len();
                if occurrences > MAX_PROJECTION
                    || !raw.simple_rhythm
                    || end > nominal_length
                    || read.empty
                    || !timing_agrees
                    || raw.rhythm != read.rhythm()
                    || raw.notes.len() != read.notes.len()
                    || evidence.ticks != expected_ticks
                    || Width::from_reader(evidence.width) != Some(vibrato)
                    || evidence.level > DynamicData::Fff as u8
                    || raw
                        .dynamic
                        .is_some_and(|level| level as u8 != evidence.level)
                {
                    return Err(disagree());
                }
                let mut by_string = [None; 6];
                for note in &raw.notes {
                    let string = note.physical_string(by_string.len()).ok_or_else(disagree)?;
                    if by_string[usize::from(string - 1)].replace(note).is_some() {
                        return Err(disagree());
                    }
                }
                let mut tones: [Option<Tone>; 6] = Default::default();
                for note in &read.notes {
                    let slot = note
                        .string
                        .checked_sub(1)
                        .map(usize::from)
                        .ok_or_else(disagree)?;
                    let raw = by_string
                        .get_mut(slot)
                        .and_then(Option::take)
                        .ok_or_else(disagree)?;
                    let width = raw.vibrato.width().unwrap_or_default();
                    if note.tie.is_some()
                        || !note.matches_mark(raw.mark)
                        || note.vibrato.and_then(Width::from_reader) != Some(width)
                        || combined != note.transition.is_some()
                        || combined && matches!(raw.vibrato, Declaration::Invalid)
                    {
                        return Err(disagree());
                    }
                    let written = projection::written_note(score, key, note, Some(raw))
                        .and_then(super::Pitch::spelled)
                        .map_err(|issue| issue.at(at))?
                        .into();
                    tones[slot] = Some(Tone {
                        stop: Stop {
                            string: note.string,
                            fret: note.fret,
                        },
                        written,
                        companion: raw.mark,
                        vibrato: width,
                    });
                    marked_note |= !width.is_clear();
                }
                let Value { base, dots, .. } = value.into();
                beats.push(Occurrence {
                    value: SimpleRhythm { base, dots },
                    ticks: evidence.ticks,
                    vibrato,
                    dynamic: raw.dynamic,
                    tones: tones.into_iter().flatten().collect(),
                });
                onset = end;
            }
            if onset != nominal_length {
                return Err(bar_issue());
            }
            bars.push(Bar {
                meter: written.meter,
                key: written.key,
                beats,
            });
        }
        if combined && !marked_note {
            return Err(proof_issue(None));
        }
        Ok(Self {
            container,
            format: source.format,
            version: version.to_owned(),
            content_id: source.content_id.clone(),
            program: guitar.program,
            bars,
        })
    }

    #[cfg(target_os = "linux")]
    pub(in crate::import) fn matches_container(&self, bytes: &[u8]) -> bool {
        Container::identify(bytes) == Some(self.container)
    }

    pub(super) fn restore(&self, data: &mut ScoreData) -> Result<(), Issue> {
        self.match_occurrences(data, true)
    }

    pub(in crate::import) fn check(
        &self,
        data: &mut ScoreData,
        report: &Report,
        qualification: &GpQualification,
    ) -> Result<(), Issue> {
        // Only the worker's disclosures are present here. Project construction
        // adds its own preview and display disclosures after checking the proof.
        let source = &report.source;
        if report.omitted != 0
            || report
                .diagnostics
                .iter()
                .any(|issue| !permitted_disclosure(&issue.code))
            || self.format != source.format
            || self.container.version(source) != Some(self.version.as_str())
            || source.content_id != self.content_id
            || !matches!(self.program, 24 | 25)
            || qualification.paired_voices.is_some()
            || qualification.blank_suffix.is_some()
            || qualification.electric_setup.is_some()
            || qualification.ties.is_some()
            || qualification
                .written_transitions
                .as_ref()
                .is_some_and(|transitions| self.program != transitions.program())
            || qualification.final_trailing_gap
        {
            return Err(proof_issue(None));
        }
        self.match_occurrences(data, false)
    }

    fn match_occurrences(&self, data: &mut ScoreData, restore: bool) -> Result<(), Issue> {
        let [part] = data.parts.as_mut_slice() else {
            return Err(proof_issue(None));
        };
        let [staff] = part.staves.as_mut_slice() else {
            return Err(proof_issue(None));
        };
        if staff.voices.len() != 1
            || self.bars.is_empty()
            || self.bars.len() > BAR_LIMIT
            || self.bars.len() != data.bars.len()
            || self.bars.len() != staff.keys.len()
        {
            return Err(proof_issue(None));
        }
        let mut events = staff
            .voices
            .get_mut(&1)
            .ok_or_else(|| proof_issue(None))?
            .iter_mut();
        let mut dynamics = staff.dynamics.iter();
        let mut marked = false;
        let mut occurrences = 0;
        for (index, (bar, proof)) in data.bars.iter().zip(&self.bars).enumerate() {
            let bar_issue = || proof_issue(Some(location(index, 0)));
            let nominal_length = meter_length(proof.meter).ok_or_else(bar_issue)?;
            if [bar.beats, bar.beat_type] != proof.meter
                || bar.length != nominal_length.into()
                || bar.pickup
                || bar.repeat_start
                || bar.repeat_end.is_some()
                || staff.keys[index] != (index as u16, proof.key)
                || KeySignature::new(proof.key).is_err()
                || !(1..=EDITABLE_EVENTS_PER_BAR).contains(&proof.beats.len())
            {
                return Err(bar_issue());
            }
            let mut onset = Rational::ZERO;
            for (offset, expected) in proof.beats.iter().enumerate() {
                let at = location(index, offset + 1);
                let mismatch = || proof_issue(Some(at));
                let event = events.next().ok_or_else(mismatch)?;
                let expected_value = Value::from(expected.value);
                let value = WrittenValue::try_from(expected_value).map_err(|_| mismatch())?;
                let (length, expected_ticks) = timing(onset, value).ok_or_else(mismatch)?;
                let end = onset.checked_add(length).ok_or_else(mismatch)?;
                occurrences += 1 + event.notes.len();
                if occurrences > MAX_PROJECTION
                    || end > nominal_length
                    || expected.ticks != expected_ticks
                    || event.bar != index as u16
                    || event.onset != onset.into()
                    || event.length != length.into()
                    || event.value != expected_value
                    || event.grace.is_some()
                    || event.notes.len() != expected.tones.len()
                    || event.notes.len() > STANDARD_TUNING.len()
                    || expected
                        .tones
                        .windows(2)
                        .any(|pair| pair[0].stop.string >= pair[1].stop.string)
                    || expected.vibrato != Width::Clear
                        && expected
                            .tones
                            .iter()
                            .all(|tone| tone.companion == Some(GpMark::Dead))
                {
                    return Err(mismatch());
                }
                if let Some(level) = expected.dynamic
                    && dynamics.next() != Some(&(index as u16, Fraction::from(onset), None, level))
                {
                    return Err(mismatch());
                }
                match_width(&mut event.tremolo_bar_vibrato, expected.vibrato, restore)
                    .ok_or_else(mismatch)?;
                marked |= expected.vibrato != Width::Clear;
                let mut seen = [false; STANDARD_TUNING.len()];
                for note in &mut event.notes {
                    let stop = note.stop.ok_or_else(mismatch)?;
                    let slot = stop
                        .string
                        .checked_sub(1)
                        .map(usize::from)
                        .ok_or_else(mismatch)?;
                    let open = STANDARD_TUNING.get(slot).copied().ok_or_else(mismatch)?;
                    let pitch = note.written.and_then(Pitch::spelled).ok_or_else(mismatch)?;
                    let index = expected
                        .tones
                        .binary_search_by_key(&stop.string, |tone| tone.stop.string)
                        .map_err(|_| mismatch())?;
                    let tone = &expected.tones[index];
                    if std::mem::replace(&mut seen[slot], true)
                        || note.location != at
                        || note.tie_start
                        || note.tie_stop
                        || note.sound.is_some()
                        || stop.fret > IMPORTED_GUITAR_FRET_LIMIT
                        || tone.stop != stop
                        || Some(tone.written) != note.written
                        || u16::from(pitch.midi()) != u16::from(open) + u16::from(stop.fret) + 12
                        || tone.companion != note.mark
                        || tone.vibrato != Width::Clear && tone.companion.is_some()
                    {
                        return Err(mismatch());
                    }
                    match_width(&mut note.vibrato, tone.vibrato, restore).ok_or_else(mismatch)?;
                    marked |= tone.vibrato != Width::Clear;
                }
                onset = end;
            }
            if onset != nominal_length {
                return Err(bar_issue());
            }
        }
        if !marked || dynamics.next().is_some() || events.next().is_some() {
            return Err(proof_issue(None));
        }
        Ok(())
    }
}

fn match_width(written: &mut Width, expected: Width, restore: bool) -> Option<()> {
    if restore && *written == Width::Clear {
        *written = expected;
    }
    (*written == expected).then_some(())
}
