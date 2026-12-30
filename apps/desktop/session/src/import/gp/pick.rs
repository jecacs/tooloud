//! Independent source and reader evidence for written GP7 pick direction.

use librecompose_project_core::{KeySignature, PickStroke, Rational, TimeSignature, WrittenValue};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::IntoDeserializer};

use crate::{Base, Pitch, Stop, Value};

use super::super::{
    Issue, Location, Report, Source, SourceFormat,
    build::{
        BAR_LIMIT, DynamicData, EDITABLE_EVENTS_PER_BAR, Fraction, GpQualification,
        IMPORTED_GUITAR_FRET_LIMIT, ScoreData,
    },
};
use super::{
    MAX_PROJECTION, Review, bends,
    pair::{ticks, valid_quarter_tempo},
    preflight::{Gpif, STANDARD_TUNING, complete_bar},
    problem, projection,
    transitions::{object_vec, read_pitch, read_stop},
    vibrato::{Container, Declaration as Vibrato},
};

pub(in crate::import) const CAPABILITY: &str = "gpPickStroke";
pub(super) const EVIDENCE: &str = "pickStroke";
const METER: [u8; 2] = [4, 4];

pub(in crate::import) fn proof_issue(location: Option<Location>) -> Issue {
    let mut issue = problem(
        "gpPickStrokeProof",
        "The GP pick direction differs from its checked written occurrence.",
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

fn disclosures_match<'a>(
    program: u8,
    midi_routing_omitted: bool,
    codes: impl Iterator<Item = &'a str>,
) -> bool {
    let mut alternate_program = false;
    let mut routing_notice = false;
    for code in codes {
        match code {
            "gpMidiProgram" if program == 25 && !alternate_program => alternate_program = true,
            "gpMidiRouting" if midi_routing_omitted && !routing_notice => routing_notice = true,
            "gpArchiveLayout" | "gpScoreLayout" | "gpTrackLayout" | "gpStaffLayout"
            | "gpBarLayout" | "gpTrackLabel" | "gpKeyDisplay" | "gpTuningDisplay"
            | "gpTempoLabel" | "gpSoundLabel" | "gpStaticSound" => {}
            _ => return false,
        }
    }
    matches!(program, 24 | 25)
        && alternate_program == (program == 25)
        && routing_notice == midi_routing_omitted
}

pub(super) fn supported_base(base: Base) -> bool {
    matches!(
        base,
        Base::Whole | Base::Half | Base::Quarter | Base::Eighth | Base::Sixteenth
    )
}

fn exact_timing(onset: Rational, value: WrittenValue) -> Option<[i64; 4]> {
    let start = ticks(onset)?;
    let length = ticks(value.length().value())?;
    Some([start, length, start, length])
}

pub(super) fn qualification(
    container: Container,
    source: &Source,
    tracks: &[Gpif],
    review: &Review,
) -> Option<GpQualification> {
    let [track] = tracks else { return None };
    let midi_routing_omitted = track.pick_midi_routing?;
    if container != Container::Zip
        || source.format != SourceFormat::Gp7
        || source.modern_gp_version().is_none()
        || !track.ordinary_program
        || track.tuning != STANDARD_TUNING
        || track.capo != 0
        || track.checked_electric
        || track.pickup
        || !track.exact_pick_declarations
        || !track.pick_eligible_fields
        || track.has_diagram_catalog
        || track.has_competing_pick_techniques
        || !review.losses.is_empty()
        || track.review.losses.len() != 2
        || track.pick_loss_indices != [0, 1]
        || !disclosures_match(
            track.program,
            midi_routing_omitted,
            review
                .warnings
                .iter()
                .chain(&track.review.warnings)
                .map(|issue| issue.code),
        )
        || !(1..=BAR_LIMIT).contains(&track.bars.len())
    {
        return None;
    }
    let mut marked = false;
    for bar in &track.bars {
        if bar.meter != METER
            || bar.blank
            || bar.minor
            || bar.repeat_start
            || bar.repeat_count != 0
            || !bar.second_voice.is_empty()
            || !(1..=EDITABLE_EVENTS_PER_BAR).contains(&bar.beats.len())
            || complete_bar(&bar.beats, METER, false).is_err()
        {
            return None;
        }
        for beat in &bar.beats {
            let is_marked = beat.pick_stroke.is_some();
            let (value, _) = beat.rhythm.written_value().ok()?;
            let value = Value::from(value);
            if !beat.simple_rhythm
                || value.dots != 0
                || value.tuplet.is_some()
                || !supported_base(value.base)
                || !matches!(beat.vibrato, Vibrato::Absent)
                || is_marked && beat.notes.len() != 1
            {
                return None;
            }
            let mut used = [false; STANDARD_TUNING.len()];
            for note in &beat.notes {
                let string = note.physical_string(used.len())?;
                if std::mem::replace(&mut used[usize::from(string - 1)], true)
                    || note.fret > IMPORTED_GUITAR_FRET_LIMIT
                    || note.tie.is_present()
                    || note.mark.is_some()
                    || !matches!(note.vibrato, Vibrato::Absent)
                    || !matches!(note.bend, bends::source::Declaration::Absent)
                    || !note.transition.is_some_and(|roles| roles.slots() == 0)
                {
                    return None;
                }
            }
            marked |= is_marked;
        }
    }
    let mut attempt = Review::default();
    let (qualification, false) = track.qualification(source, 1, false, &mut attempt)? else {
        return None;
    };
    (marked
        && attempt.losses.is_empty()
        && qualification
            .opening_quarter_bpm
            .is_none_or(valid_quarter_tempo))
    .then_some(qualification)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Direction {
    Unmarked,
    Up,
    Down,
}

impl Direction {
    fn pick(self) -> Option<PickStroke> {
        match self {
            Self::Unmarked => None,
            Self::Up => Some(PickStroke::Up),
            Self::Down => Some(PickStroke::Down),
        }
    }
}

impl From<Option<PickStroke>> for Direction {
    fn from(pick: Option<PickStroke>) -> Self {
        match pick {
            None => Self::Unmarked,
            Some(PickStroke::Up) => Self::Up,
            Some(PickStroke::Down) => Self::Down,
        }
    }
}

fn read_direction<'de, D: Deserializer<'de>>(input: D) -> Result<Direction, D::Error> {
    match String::deserialize(input)?.as_str() {
        "unmarked" => Ok(Direction::Unmarked),
        "up" => Ok(Direction::Up),
        "down" => Ok(Direction::Down),
        _ => Err(serde::de::Error::custom("invalid pick direction")),
    }
}

pub(in crate::import) fn read_mark<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<PickStroke>, D::Error> {
    read_direction(input)?
        .pick()
        .map(Some)
        .ok_or_else(|| serde::de::Error::custom("a pick mark requires up or down"))
}

pub(in crate::import) fn write_mark<S: Serializer>(
    pick: &Option<PickStroke>,
    output: S,
) -> Result<S::Ok, S::Error> {
    Direction::from(*pick).serialize(output)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct Proof {
    container: Container,
    version: String,
    content_id: String,
    program: u8,
    midi_routing_omitted: bool,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    opening_quarter_bpm: Option<u16>,
    #[serde(deserialize_with = "object_vec")]
    bars: Vec<Bar>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Bar {
    key: i8,
    #[serde(deserialize_with = "object_vec")]
    beats: Vec<Occurrence>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Occurrence {
    #[serde(deserialize_with = "read_base")]
    base: Base,
    ticks: [i64; 4],
    #[serde(deserialize_with = "read_direction")]
    direction: Direction,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    dynamic: Option<DynamicData>,
    #[serde(deserialize_with = "object_vec")]
    tones: Vec<Tone>,
}

pub(super) fn read_base<'de, D: Deserializer<'de>>(input: D) -> Result<Base, D::Error> {
    Base::deserialize(String::deserialize(input)?.into_deserializer())
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Tone {
    #[serde(deserialize_with = "read_stop")]
    stop: Stop,
    #[serde(deserialize_with = "read_pitch")]
    written: Pitch,
}

impl Proof {
    pub(super) fn from_reader(
        container: Container,
        source: &Source,
        guitar: &Gpif,
        scores: &[projection::Score],
        qualification: &GpQualification,
    ) -> Result<Self, Issue> {
        let [score] = scores else {
            return Err(proof_issue(None));
        };
        let version = source
            .modern_gp_version()
            .ok_or_else(|| proof_issue(None))?;
        if container != Container::Zip
            || source.format != SourceFormat::Gp7
            || score.program != guitar.program
            || score.tuning != guitar.tuning
            || score.capo != guitar.capo
            || score.bars.len() != guitar.bars.len()
            || !(1..=BAR_LIMIT).contains(&score.bars.len())
        {
            return Err(proof_issue(None));
        }
        let mut bars = Vec::with_capacity(guitar.bars.len());
        let mut occurrences = 0;
        let mut marked = false;
        for (index, (written, modeled)) in guitar.bars.iter().zip(&score.bars).enumerate() {
            let bar_issue = || proof_issue(Some(location(index, 0)));
            if modeled.beats.len() != written.beats.len()
                || modeled.second_voice.is_some()
                || modeled.empty_placeholder
                || modeled.meter != METER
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
            for (offset, (raw, read)) in written.beats.iter().zip(&modeled.beats).enumerate() {
                let at = location(index, offset + 1);
                let disagree = || {
                    problem("gpPickStrokeReader", "The pinned GP reader changed an occurrence required for written pick direction.").at(at)
                };
                let (value, _) = raw.rhythm.written_value().map_err(|_| disagree())?;
                let ticks = exact_timing(onset, value).ok_or_else(disagree)?;
                onset = onset
                    .checked_add(value.length().value())
                    .ok_or_else(disagree)?;
                let direction = Direction::from(raw.pick_stroke);
                let expected = match direction {
                    Direction::Unmarked => 0,
                    Direction::Up => 1,
                    Direction::Down => 2,
                };
                occurrences += 1 + read.notes.len();
                if occurrences > MAX_PROJECTION
                    || read.empty
                    || read.ticks != Some(ticks)
                    || read.pick != Some(expected)
                    || read.dynamic.is_some()
                    || read.vibrato.is_some()
                    || read.rhythm() != raw.rhythm
                    || read.notes.len() != raw.notes.len()
                    || direction != Direction::Unmarked && read.notes.len() != 1
                {
                    return Err(disagree());
                }
                let mut by_string = [None; STANDARD_TUNING.len()];
                for note in &raw.notes {
                    let string = note.physical_string(by_string.len()).ok_or_else(disagree)?;
                    if by_string[usize::from(string - 1)].replace(note).is_some() {
                        return Err(disagree());
                    }
                }
                let mut tones = Vec::with_capacity(read.notes.len());
                for note in &read.notes {
                    let raw = note
                        .string
                        .checked_sub(1)
                        .and_then(|string| by_string.get_mut(usize::from(string)))
                        .and_then(Option::take)
                        .ok_or_else(disagree)?;
                    if !note.matches_mark(None)
                        || note.tie.is_some()
                        || note.vibrato.is_some()
                        || note.transition.is_some()
                        || note.bend.is_some()
                    {
                        return Err(disagree());
                    }
                    let written = projection::written_note(score, key, note, Some(raw))
                        .and_then(super::Pitch::spelled)
                        .map_err(|issue| issue.at(at))?
                        .into();
                    tones.push(Tone {
                        stop: Stop {
                            string: note.string,
                            fret: note.fret,
                        },
                        written,
                    });
                }
                tones.sort_by_key(|tone| tone.stop.string);
                marked |= direction != Direction::Unmarked;
                beats.push(Occurrence {
                    base: Value::from(value).base,
                    ticks,
                    direction,
                    dynamic: raw.dynamic,
                    tones,
                });
            }
            if onset != TimeSignature::COMMON_TIME.nominal_length().value() {
                return Err(bar_issue());
            }
            bars.push(Bar {
                key: written.key,
                beats,
            });
        }
        if !marked {
            return Err(proof_issue(None));
        }
        Ok(Self {
            container,
            version: version.to_owned(),
            content_id: source.content_id.clone(),
            program: guitar.program,
            midi_routing_omitted: guitar.pick_midi_routing.ok_or_else(|| proof_issue(None))?,
            opening_quarter_bpm: qualification.opening_quarter_bpm,
            bars,
        })
    }

    #[cfg(target_os = "linux")]
    pub(in crate::import) fn matches_container(&self, bytes: &[u8]) -> bool {
        self.container == Container::Zip && Container::identify(bytes) == Some(Container::Zip)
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
        let source = &report.source;
        if report.omitted != 0
            || !disclosures_match(
                self.program,
                self.midi_routing_omitted,
                report.diagnostics.iter().map(|issue| issue.code.as_str()),
            )
            || self.container != Container::Zip
            || source.format != SourceFormat::Gp7
            || source.modern_gp_version() != Some(self.version.as_str())
            || source.content_id != self.content_id
            || self.opening_quarter_bpm != qualification.opening_quarter_bpm
            || !self.opening_quarter_bpm.is_none_or(valid_quarter_tempo)
            || !qualification.additional_dynamics.is_empty()
            || qualification.final_trailing_gap
            || qualification.marks.is_some()
            || qualification.ties.is_some()
            || qualification.blank_suffix.is_some()
            || qualification.electric_setup.is_some()
            || qualification.paired_voices.is_some()
            || qualification.changing_dynamics.is_some()
            || qualification.written_vibrato.is_some()
            || qualification.written_transitions.is_some()
            || qualification.written_bends.is_some()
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
            || !(1..=BAR_LIMIT).contains(&self.bars.len())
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
        let nominal = TimeSignature::COMMON_TIME.nominal_length().value();
        for (index, (bar, proof)) in data.bars.iter().zip(&self.bars).enumerate() {
            let bar_issue = || proof_issue(Some(location(index, 0)));
            if [bar.beats, bar.beat_type] != METER
                || bar.length != nominal.into()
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
                let spelling = Value {
                    base: expected.base,
                    dots: 0,
                    tuplet: None,
                };
                let value = WrittenValue::try_from(spelling).map_err(|_| mismatch())?;
                let pick = expected.direction.pick();
                occurrences += 1 + expected.tones.len();
                if occurrences > MAX_PROJECTION
                    || event.grace.is_some()
                    || !event.tremolo_bar_vibrato.is_clear()
                    || event.bar != index as u16
                    || event.onset != Fraction::from(onset)
                    || !supported_base(expected.base)
                    || event.value != spelling
                    || event.length != value.length().value().into()
                    || exact_timing(onset, value) != Some(expected.ticks)
                    || event.notes.len() != expected.tones.len()
                    || pick.is_some() && event.notes.len() != 1
                    || event.pick_stroke != if restore { None } else { pick }
                {
                    return Err(mismatch());
                }
                if let Some(level) = expected.dynamic
                    && dynamics.next() != Some(&(event.bar, event.onset, None, level))
                {
                    return Err(mismatch());
                }
                let mut tones = [None; STANDARD_TUNING.len()];
                for note in &event.notes {
                    let stop = note.stop.ok_or_else(mismatch)?;
                    let written = note.written.ok_or_else(mismatch)?;
                    let slot = stop
                        .string
                        .checked_sub(1)
                        .and_then(|string| tones.get_mut(usize::from(string)))
                        .ok_or_else(mismatch)?;
                    if note.location != at
                        || note.sound.is_some()
                        || note.tie_start
                        || note.tie_stop
                        || note.mark.is_some()
                        || !note.vibrato.is_clear()
                        || note.bend.is_some()
                        || stop.fret > IMPORTED_GUITAR_FRET_LIMIT
                        || slot.replace(Tone { stop, written }).is_some()
                    {
                        return Err(mismatch());
                    }
                }
                if tones
                    .into_iter()
                    .flatten()
                    .ne(expected.tones.iter().copied())
                {
                    return Err(mismatch());
                }
                if restore {
                    event.pick_stroke = pick;
                }
                marked |= pick.is_some();
                onset = onset
                    .checked_add(value.length().value())
                    .ok_or_else(mismatch)?;
            }
            if onset != nominal {
                return Err(bar_issue());
            }
        }
        if !marked || events.next().is_some() || dynamics.next().is_some() {
            return Err(proof_issue(None));
        }
        Ok(())
    }
}
