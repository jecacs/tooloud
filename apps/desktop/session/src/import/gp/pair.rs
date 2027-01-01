//! An ordered, source-bound proof for GP7 and GP8 guitar scores with paired voices.

use std::{collections::BTreeMap, fmt, marker::PhantomData};

use librecompose_project_core::{
    KeySignature, Rational, Staff, TempoMark, TimeSignature, Tuning, WrittenValue,
};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error as _, IgnoredAny, SeqAccess, Visitor},
};

use crate::{
    Pitch, Stop, Value,
    protocol::{Base, StepName, object},
};

use super::super::{
    Candidate, Issue, Location, Source,
    build::{
        BAR_LIMIT, ClefData, DynamicData, EDITABLE_EVENTS_PER_BAR, Fraction, GP_TRACK_LIMIT,
        GpQualification, NoteData, PartData, ScoreData, editor_measure_length,
    },
};
use super::{
    BASE_CAPABILITIES, MAX_PROJECTION,
    preflight::{self, Beat, Gpif, Note, STANDARD_TUNING, plain_paired_chord, references},
    problem,
};

pub(in crate::import) const CAPABILITY: &str = "gpPairedVoices";
/// The aggregate written-event budget includes rests. The projection budget
/// counts both beats and sounding tones.
pub(super) const WRITTEN_EVENT_LIMIT: usize = MAX_PROJECTION / 2;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct Proof {
    version: String,
    content_id: String,
    program: u8,
    bars: Vec<Bar>,
    #[serde(
        default,
        deserialize_with = "additional_parts",
        skip_serializing_if = "Vec::is_empty"
    )]
    additional_parts: Vec<Part>,
}

pub(in crate::import) fn optional_proof<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<Proof>, D::Error> {
    let proof = Option::<Proof>::deserialize(input)?;
    if proof.as_ref().is_some_and(|proof| {
        proof.additional_parts.is_empty() && proof.bars.iter().any(|bar| bar.lanes.len() != 2)
    }) {
        return Err(D::Error::custom(
            "a single-guitar paired proof requires both lanes in each bar",
        ));
    }
    Ok(proof)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Part {
    program: u8,
    bars: Vec<Bar>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Bar {
    meter: [u8; 2],
    key: i8,
    #[serde(deserialize_with = "lanes")]
    lanes: Vec<Vec<Written>>,
}

#[derive(Deserialize)]
#[serde(transparent)]
struct PartObject(#[serde(deserialize_with = "object")] Part);

fn additional_parts<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<Part>, D::Error> {
    nonempty_vec::<_, PartObject, { GP_TRACK_LIMIT - 1 }>(input)
        .map(|parts| parts.into_iter().map(|PartObject(part)| part).collect())
}

fn lanes<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<Vec<Written>>, D::Error> {
    nonempty_vec::<_, _, 2>(input)
}

fn nonempty_vec<'de, D, T, const MAX: usize>(input: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Bounded<T, const MAX: usize>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>, const MAX: usize> Visitor<'de> for Bounded<T, MAX> {
        type Value = Vec<T>;

        fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(out, "a list of 1 to {MAX} items")
        }

        fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Vec<T>, S::Error> {
            let mut items = Vec::new();
            while items.len() < MAX {
                match seq.next_element()? {
                    Some(item) => items.push(item),
                    None if items.is_empty() => return Err(S::Error::invalid_length(0, &self)),
                    None => return Ok(items),
                }
            }
            if seq.next_element::<IgnoredAny>()?.is_some() {
                return Err(S::Error::invalid_length(MAX + 1, &self));
            }
            Ok(items)
        }
    }

    input.deserialize_seq(Bounded::<T, MAX>(PhantomData))
}

/// One event of a lane, always an object. A tone keeps its untagged form on
/// the wire.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
enum Written {
    Tone(#[serde(deserialize_with = "object")] Tone),
    Rest(#[serde(deserialize_with = "object")] Rest),
    Chord(#[serde(deserialize_with = "object")] Chord),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Tone {
    value: Value,
    stop: Stop,
    written: Pitch,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Rest {
    value: Value,
    #[serde(deserialize_with = "present_true")]
    rest: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Chord {
    #[serde(deserialize_with = "chord_value")]
    value: Value,
    members: [ChordMemberObject; 2],
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(transparent)]
struct ChordMemberObject(#[serde(deserialize_with = "object")] ChordMember);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ChordMember {
    #[serde(deserialize_with = "chord_stop")]
    stop: Stop,
    #[serde(deserialize_with = "chord_pitch")]
    written: Pitch,
}

fn chord_value<'de, D: Deserializer<'de>>(input: D) -> Result<Value, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fields {
        base: Base,
        dots: u8,
        #[serde(deserialize_with = "Deserialize::deserialize")]
        tuplet: (),
    }
    let Fields {
        base,
        dots,
        tuplet: (),
    } = object(input)?;
    Ok(Value {
        base,
        dots,
        tuplet: None,
    })
}

fn chord_stop<'de, D: Deserializer<'de>>(input: D) -> Result<Stop, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fields {
        string: u8,
        fret: u8,
    }
    let Fields { string, fret } = object(input)?;
    Ok(Stop { string, fret })
}

fn chord_pitch<'de, D: Deserializer<'de>>(input: D) -> Result<Pitch, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fields {
        step: StepName,
        alteration: i8,
        octave: i8,
    }
    let Fields {
        step,
        alteration,
        octave,
    } = object(input)?;
    Ok(Pitch {
        step,
        alteration,
        octave,
    })
}

fn present_true<'de, D: Deserializer<'de>>(input: D) -> Result<bool, D::Error> {
    if bool::deserialize(input)? {
        Ok(true)
    } else {
        Err(D::Error::custom("a written rest is always marked true"))
    }
}

impl Written {
    fn value(&self) -> Value {
        match self {
            Self::Tone(tone) => tone.value,
            Self::Rest(rest) => rest.value,
            Self::Chord(chord) => chord.value,
        }
    }

    fn tone_count(&self) -> usize {
        match self {
            Self::Rest(_) => 0,
            Self::Tone(_) => 1,
            Self::Chord(_) => 2,
        }
    }

    fn tones(&self) -> [Option<(Stop, Pitch)>; 2] {
        match self {
            Self::Rest(_) => [None; 2],
            Self::Tone(tone) => [Some((tone.stop, tone.written)), None],
            Self::Chord(chord) => chord
                .members
                .each_ref()
                .map(|member| Some((member.0.stop, member.0.written))),
        }
    }

    fn allowed_in(&self, multipart: bool) -> bool {
        !matches!(self, Self::Chord(chord) if !multipart || chord.value != QUARTER)
    }
}

const QUARTER: Value = Value {
    base: Base::Quarter,
    dots: 0,
    tuplet: None,
};

pub(super) fn ineligible() -> Issue {
    problem(
        "gpVoice",
        "This score is outside the editable paired GP voice profile.",
    )
}

pub(super) fn ticks(value: Rational) -> Option<i64> {
    const QUARTER: u64 = 960;
    let denominator = value.denominator();
    if !QUARTER.is_multiple_of(denominator) {
        return None;
    }
    value
        .numerator()
        .checked_mul(i64::try_from(QUARTER / denominator).ok()?)
}

pub(super) fn valid_quarter_tempo(bpm: u16) -> bool {
    Rational::new(i64::from(bpm), 1).is_ok_and(|rate| TempoMark::quarter(rate).is_ok())
}

pub(in crate::import) fn proof_issue(location: Option<Location>) -> Issue {
    let mut issue = problem(
        "gpPairProof",
        "The paired GP voices differ from the checked source occurrences.",
    );
    issue.location = location;
    issue
}

#[derive(Default)]
struct Budget {
    written: usize,
    tones: usize,
}

impl Budget {
    fn add(&mut self, written: usize, tones: usize) -> Option<()> {
        self.written = self.written.checked_add(written)?;
        self.tones = self.tones.checked_add(tones)?;
        (self.written <= WRITTEN_EVENT_LIMIT
            && self.written.checked_add(self.tones)? <= MAX_PROJECTION)
            .then_some(())
    }
}

impl Proof {
    #[cfg(test)]
    pub(super) fn from_source(source: &Source, guitar: &Gpif) -> Result<Self, Issue> {
        Self::from_tracks(source, std::slice::from_ref(guitar))
    }

    pub(super) fn from_tracks(source: &Source, tracks: &[Gpif]) -> Result<Self, Issue> {
        let version = source
            .modern_gp_version()
            .ok_or_else(|| proof_issue(None))?;
        let [first, additional @ ..] = tracks else {
            return Err(proof_issue(None));
        };
        if tracks.len() > GP_TRACK_LIMIT {
            return Err(proof_issue(None));
        }
        let multipart = !additional.is_empty();
        let mut budget = Budget::default();
        let mut paired = false;
        for (part, track) in tracks.iter().enumerate() {
            let part = part as u16 + 1;
            let has_second = track
                .bars
                .first()
                .is_some_and(|bar| !bar.second_voice.is_empty());
            paired |= has_second;
            if track.bars.is_empty()
                || track.bars.len() != first.bars.len()
                || track.bars.len() > BAR_LIMIT
                || !matches!(track.program, 24..=25)
            {
                return Err(proof_issue(multipart.then(|| staff_location(part))));
            }
            let written_before = budget.written;
            for (index, bar) in track.bars.iter().enumerate() {
                if has_second == bar.second_voice.is_empty() {
                    return Err(pair_source_issue(part, index, Some(2)));
                }
                for lane in [&bar.beats, &bar.second_voice] {
                    for beat in lane {
                        if budget.add(1, beat.notes.len()).is_none() {
                            return Err(projection_limit());
                        }
                    }
                }
            }
            if multipart && budget.written - written_before > Staff::MAX_DYNAMICS {
                return Err(projection_limit().at(staff_location(part)));
            }
        }
        if !paired {
            return Err(ineligible());
        }
        Ok(Self {
            version: version.to_owned(),
            content_id: source.content_id.clone(),
            program: first.program,
            bars: source_bars(first, 1, multipart)?,
            additional_parts: additional
                .iter()
                .enumerate()
                .map(|(index, track)| {
                    Ok(Part {
                        program: track.program,
                        bars: source_bars(track, index as u16 + 2, multipart)?,
                    })
                })
                .collect::<Result<_, Issue>>()?,
        })
    }

    #[cfg(target_os = "linux")]
    pub(in crate::import) fn matches_container(&self, bytes: &[u8]) -> bool {
        use super::vibrato::Container;

        self.additional_parts.is_empty() || Container::identify(bytes) == Some(Container::Zip)
    }

    fn parts(&self) -> impl Iterator<Item = (u8, &[Bar])> {
        std::iter::once((self.program, self.bars.as_slice())).chain(
            self.additional_parts
                .iter()
                .map(|part| (part.program, part.bars.as_slice())),
        )
    }

    pub(in crate::import) fn check_keys(&self, data: &ScoreData) -> Result<(), Option<Location>> {
        if self.additional_parts.len() + 1 != data.parts.len() {
            return Err(None);
        }
        for (index, ((_, bars), part)) in self.parts().zip(&data.parts).enumerate() {
            let part_number = index as u16 + 1;
            let [staff] = part.staves.as_slice() else {
                return Err(Some(staff_location(part_number)));
            };
            if bars.len() != data.bars.len() {
                return Err(None);
            }
            // Locate a local mismatch before using the first part's proved
            // sequence as the reference for cross-part agreement.
            for (index, bar) in bars.iter().enumerate() {
                if staff.keys.get(index) != Some(&(index as u16, bar.key))
                    || KeySignature::new(bar.key).is_err()
                {
                    return Err(Some(bar_location(part_number, index, None)));
                }
            }
            if staff.keys.len() > bars.len() {
                return Err(Some(bar_location(part_number, bars.len(), None)));
            }
        }
        for (index, part) in self.additional_parts.iter().enumerate() {
            if let Some(bar) = part
                .bars
                .iter()
                .zip(&self.bars)
                .position(|(bar, first)| bar.key != first.key)
            {
                return Err(Some(bar_location(index as u16 + 2, bar, None)));
            }
        }
        Ok(())
    }

    pub(in crate::import) fn check(
        &self,
        data: &ScoreData,
        candidate: &Candidate,
        qualification: &GpQualification,
    ) -> Result<(), Option<Location>> {
        let source = candidate.source();
        let multipart = !self.additional_parts.is_empty();
        if self.additional_parts.len() >= GP_TRACK_LIMIT
            || self.additional_parts.len() + 1 != data.parts.len()
            || self.additional_parts.len() != qualification.additional_dynamics.len()
            || qualification.format != source.format
            || source.modern_gp_version() != Some(&self.version)
            || source.content_id != self.content_id
            || !qualification
                .opening_quarter_bpm
                .is_some_and(valid_quarter_tempo)
            || qualification.marks.is_some()
            || qualification.ties.is_some()
            || qualification.blank_suffix.is_some()
            || qualification.electric_setup.is_some()
            || candidate
                .report
                .capabilities
                .iter()
                .filter(|name| *name == CAPABILITY)
                .count()
                != 1
            || candidate.report.capabilities.iter().any(|name| {
                matches!(
                    name.as_str(),
                    "singleGuitarStaffVoice" | "orderedGuitarParts"
                )
            })
            || multipart && !ensemble_capabilities_match(candidate)
        {
            return Err(None);
        }
        let dynamics = std::iter::once(qualification.dynamics)
            .chain(qualification.additional_dynamics.iter().copied());
        let mut paired = false;
        let mut budget = Budget::default();
        for (index, (((program, bars), part), dynamic)) in
            self.parts().zip(&data.parts).zip(dynamics).enumerate()
        {
            let part_number = index as u16 + 1;
            let at = multipart.then(|| staff_location(part_number));
            let voice_count = bars.first().map_or(0, |bar| bar.lanes.len());
            paired |= voice_count == 2;
            if !matches!(program, 24..=25)
                || bars.len() != data.bars.len()
                || !(1..=2).contains(&voice_count)
                || !multipart && voice_count != 2
            {
                return Err(at);
            }
            let (level, count) = dynamic.ok_or(at)?;
            let written =
                check_part_budget(bars, voice_count, part_number, multipart, &mut budget)?;
            if count as usize != written || multipart && written > Staff::MAX_DYNAMICS {
                return Err(at);
            }
            check_part(data, part, part_number, bars, level, written, multipart)?;
        }
        paired.then_some(()).ok_or(None)
    }
}

fn ensemble_capabilities_match(candidate: &Candidate) -> bool {
    let claims = &candidate.report.capabilities;
    BASE_CAPABILITIES
        .into_iter()
        .chain(["writtenDynamics", CAPABILITY])
        .all(|capability| claims.iter().filter(|claim| *claim == capability).count() == 1)
        && claims.len() == BASE_CAPABILITIES.len() + 2
}

fn projection_limit() -> Issue {
    problem(
        "gpProjectionLimit",
        "The GP source expands to too many beats and notes.",
    )
}

fn staff_location(part: u16) -> Location {
    Location {
        part,
        staff: 1,
        ..Location::default()
    }
}

fn bar_location(part: u16, index: usize, voice: Option<u8>) -> Location {
    Location {
        measure: index as u16 + 1,
        voice: voice.unwrap_or(0),
        ..staff_location(part)
    }
}

fn pair_source_issue(part: u16, index: usize, voice: Option<u8>) -> Issue {
    problem(
        "gpVoice",
        "The occupied voice slots of a paired GP guitar must stay the same in every bar.",
    )
    .at(bar_location(part, index, voice))
}

fn paired_bar_span(key: i8, meter: [u8; 2]) -> Result<(Rational, i64), Issue> {
    KeySignature::new(key).map_err(|error| problem("gpKey", error.to_string()))?;
    let length = TimeSignature::new(meter[0], meter[1])
        .map_err(|error| problem("gpMeter", error.to_string()))?
        .nominal_length()
        .value();
    if !editor_measure_length(length) {
        return Err(problem(
            "gpVoice",
            "A paired GP bar may contain at most 32 quarter notes of time.",
        ));
    }
    let limit = ticks(length).ok_or_else(|| {
        problem(
            "gpMeter",
            "A paired GP bar length must fit the exact GP tick grid.",
        )
    })?;
    Ok((length, limit))
}

fn source_bar_issue(bar: &preflight::Bar, location: Location) -> Issue {
    if location.voice == 0 {
        return paired_bar_span(bar.key, bar.meter)
            .err()
            .unwrap_or_else(ineligible)
            .at(location);
    }
    let lane = if location.voice == 1 {
        &bar.beats
    } else {
        &bar.second_voice
    };
    if lane.len() > EDITABLE_EVENTS_PER_BAR {
        return problem(
            "gpVoice",
            "A paired GP voice may contain at most 128 written events in one bar.",
        )
        .at(location);
    }
    if let Some(beat) = location
        .element
        .checked_sub(1)
        .and_then(|index| lane.get(index as usize))
        && let Ok((value, _)) = beat.rhythm.written_value()
        && ticks(value.length().value()).is_none()
    {
        return problem(
            "gpRhythm",
            "A paired GP written value must fit the exact GP tick grid.",
        )
        .at(location);
    }
    if let Err(issue) = preflight::complete_bar(lane, bar.meter, false) {
        return issue.at(location);
    }
    problem(
        "gpVoice",
        "Paired GP tones need matching written pitches and independent strings and sounding keys.",
    )
    .at(location)
}

fn source_bars(guitar: &Gpif, part: u16, multipart: bool) -> Result<Vec<Bar>, Issue> {
    guitar
        .bars
        .iter()
        .enumerate()
        .map(|(index, bar)| {
            let lane = |beats: &[Beat], voice| {
                beats
                    .iter()
                    .enumerate()
                    .map(|(beat_number, beat)| {
                        source_beat(beat, multipart).map_err(|issue| {
                            issue.at(Location {
                                element: beat_number as u32 + 1,
                                ..bar_location(part, index, Some(voice))
                            })
                        })
                    })
                    .collect::<Result<Vec<_>, Issue>>()
            };
            let mut lanes = vec![lane(&bar.beats, 1)?];
            if !bar.second_voice.is_empty() {
                lanes.push(lane(&bar.second_voice, 2)?);
            }
            let checked = Bar {
                meter: bar.meter,
                key: bar.key,
                lanes,
            };
            checked
                .validate(bar_location(part, index, None), multipart)
                .map_err(|location| {
                    if multipart {
                        references::additional_voice().at(location)
                    } else {
                        source_bar_issue(bar, location)
                    }
                })?;
            Ok(checked)
        })
        .collect()
}

fn source_beat(beat: &Beat, multipart: bool) -> Result<Written, Issue> {
    let value = beat.rhythm.written_value()?.0.into();
    Ok(match beat.notes.as_slice() {
        [] => Written::Rest(Rest { value, rest: true }),
        [note] => {
            let (stop, written) = source_tone(note)?;
            Written::Tone(Tone {
                value,
                stop,
                written,
            })
        }
        [first, second] if multipart && value == QUARTER && plain_paired_chord(beat) => {
            let member = |note| {
                let (stop, written) = source_tone(note)?;
                Ok(ChordMemberObject(ChordMember { stop, written }))
            };
            Written::Chord(Chord {
                value,
                members: [member(first)?, member(second)?],
            })
        }
        _ => return Err(proof_issue(None)),
    })
}

fn check_part_budget(
    bars: &[Bar],
    voice_count: usize,
    part: u16,
    multipart: bool,
    budget: &mut Budget,
) -> Result<usize, Option<Location>> {
    let start = budget.written;
    for (index, bar) in bars.iter().enumerate() {
        if bar.lanes.len() != voice_count {
            return Err(Some(bar_location(part, index, None)));
        }
        for (voice, lane) in bar.lanes.iter().enumerate() {
            if lane.len() > WRITTEN_EVENT_LIMIT - budget.written {
                return Err(None);
            }
            let mut tones = 0;
            for (ordinal, event) in lane.iter().enumerate() {
                if !event.allowed_in(multipart) {
                    return Err(Some(Location {
                        element: ordinal as u32 + 1,
                        ..bar_location(part, index, Some(voice as u8 + 1))
                    }));
                }
                tones += event.tone_count();
            }
            budget.add(lane.len(), tones).ok_or(None)?;
        }
    }
    Ok(budget.written - start)
}

fn check_part(
    data: &ScoreData,
    part: &PartData,
    part_number: u16,
    bars: &[Bar],
    dynamic: DynamicData,
    written: usize,
    multipart: bool,
) -> Result<(), Option<Location>> {
    let at = multipart.then(|| staff_location(part_number));
    let [staff] = part.staves.as_slice() else {
        return Err(at);
    };
    let voice_count = bars[0].lanes.len();
    if !staff.voices.keys().copied().eq(1..=voice_count as u8)
        || part.capo != 0
        || part.transpose != Some([-7, -12])
        || !part.needs_tuning
        || !part.sounds.is_empty()
        || !part.tuning.iter().copied().eq(Tuning::standard_guitar()
            .open_strings()
            .iter()
            .copied()
            .map(Pitch::from))
        || staff.clefs.as_slice() != [(0, Fraction::ZERO, ClefData::TrebleOctaveDown)]
        || !multipart
            && !staff.keys.iter().copied().eq(bars
                .iter()
                .enumerate()
                .map(|(index, bar)| (index as u16, bar.key)))
        || staff.dynamics.len() != written
    {
        return Err(at);
    }
    let mut lanes = staff
        .voices
        .values()
        .map(|events| events.iter())
        .collect::<Vec<_>>();
    let mut directions = staff.dynamics.iter();
    let mut misplaced_mark = None;
    for (index, (bar, projected)) in bars.iter().zip(&data.bars).enumerate() {
        let location = bar_location(part_number, index, None);
        let length = bar
            .validate(location, multipart)
            .map_err(|at| Some(if multipart { at } else { location }))?;
        if bar.meter != [projected.beats, projected.beat_type] || projected.length != length.into()
        {
            return Err(multipart.then(|| bar_location(part_number, index, None)));
        }
        let mut marks = BTreeMap::new();
        for (voice, (lane, events)) in bar.lanes.iter().zip(&mut lanes).enumerate() {
            let mut onset = Rational::ZERO;
            let voice = voice as u8 + 1;
            for (ordinal, written) in lane.iter().enumerate() {
                let location = Location {
                    element: ordinal as u32 + 1,
                    ..bar_location(part_number, index, Some(voice))
                };
                let event = events.next().ok_or(Some(location))?;
                let same_notes = event.notes.len() == written.tone_count()
                    && written.tones().into_iter().flatten().all(|(stop, pitch)| {
                        event
                            .notes
                            .iter()
                            .any(|note| matches_note(note, stop, pitch, location))
                    });
                let value = WrittenValue::try_from(written.value()).map_err(|_| Some(location))?;
                let duration = value.length().value();
                if !same_notes
                    || event.bar != index as u16
                    || event.onset != onset.into()
                    || event.length != duration.into()
                    || event.value != written.value()
                    || event.grace.is_some()
                    || matches!(written, Written::Chord(_))
                        && (!event.tremolo_bar_vibrato.is_clear()
                            || event
                                .notes
                                .iter()
                                .any(|note| !note.vibrato.is_clear() || note.bend.is_some()))
                {
                    return Err(Some(location));
                }
                marks.insert((onset, voice), location);
                onset = onset.checked_add(duration).ok_or(Some(location))?;
            }
        }
        for ((onset, voice), location) in marks {
            let expected = (
                index as u16,
                onset.into(),
                (voice_count == 2).then_some(voice),
                dynamic,
            );
            if directions.next() != Some(&expected) {
                misplaced_mark.get_or_insert(location);
            }
        }
    }
    if lanes.iter_mut().any(|lane| lane.next().is_some()) || directions.next().is_some() {
        return Err(at);
    }
    if let Some(location) = misplaced_mark {
        return Err(multipart.then_some(location));
    }
    Ok(())
}

fn matches_note(note: &NoteData, stop: Stop, written: Pitch, location: Location) -> bool {
    note.location == location
        && note.stop == Some(stop)
        && note.written == Some(written)
        && note.sound.is_none()
        && note.mark.is_none()
        && !note.tie_start
        && !note.tie_stop
}

fn source_tone(note: &Note) -> Result<(Stop, Pitch), Issue> {
    let string = note.physical_string(STANDARD_TUNING.len()).ok_or_else(|| {
        problem(
            "gpStop",
            "A paired GP note addresses an unavailable source string.",
        )
    })?;
    let stop = Stop {
        string,
        fret: note.fret,
    };
    let midi = midi_at_stop(stop).ok_or_else(|| {
        problem(
            "gpStop",
            "A paired GP note exceeds the checked 24-fret neck.",
        )
    })?;
    let concert = note.concert.ok_or_else(ineligible)?;
    let written = note.written.ok_or_else(ineligible)?;
    if concert.midi()? != midi
        || written.midi()? != midi + 12
        || (concert.step, concert.alter) != (written.step, written.alter)
        || note.midi.is_some_and(|actual| actual != midi)
    {
        return Err(problem(
            "gpPairPitch",
            "Paired GP pitch, spelling and stop must agree.",
        ));
    }
    Ok((stop, written.spelled()?.into()))
}

fn midi_at_stop(stop: Stop) -> Option<u8> {
    let open = STANDARD_TUNING.get(usize::from(stop.string.checked_sub(1)?))?;
    (stop.fret <= 24).then_some(*open)?.checked_add(stop.fret)
}

struct Span {
    start: i64,
    end: i64,
    tones: [Option<HeldTone>; 2],
    element: u32,
}

#[derive(Clone, Copy)]
struct HeldTone {
    string: u8,
    midi: u8,
}

impl HeldTone {
    fn conflicts(self, other: Self) -> bool {
        self.string == other.string || self.midi == other.midi
    }
}

impl Bar {
    /// Source qualification and host allocation use the same exact, half-open
    /// spans. Disjoint ordered lanes allow a single merge across both streams.
    /// One voice may be silent for the bar, but not both.
    fn validate(&self, location: Location, multipart: bool) -> Result<Rational, Location> {
        let (length, limit) = paired_bar_span(self.key, self.meter).map_err(|_| location)?;
        let [first, additional @ ..] = self.lanes.as_slice() else {
            return Err(location);
        };
        let first = spans(
            first,
            limit,
            Location {
                voice: 1,
                ..location
            },
            multipart,
        )?;
        let second_location = Location {
            voice: 2,
            ..location
        };
        let second = match additional {
            [] => Vec::new(),
            [second] => spans(second, limit, second_location, multipart)?,
            _ => return Err(location),
        };
        if first.is_empty() && second.is_empty() {
            return Err(location);
        }
        let mut left = first.iter().peekable();
        let mut right = second.iter().peekable();
        while let (Some(a), Some(b)) = (left.peek(), right.peek()) {
            if a.start < b.end
                && b.start < a.end
                && a.tones.into_iter().flatten().any(|left| {
                    b.tones
                        .into_iter()
                        .flatten()
                        .any(|right| left.conflicts(right))
                })
            {
                return Err(Location {
                    element: b.element,
                    ..second_location
                });
            }
            let (left_end, right_end) = (a.end, b.end);
            if left_end <= right_end {
                left.next();
            }
            if right_end <= left_end {
                right.next();
            }
        }
        Ok(length)
    }
}

/// Every event takes its written time once. The entire attack holds its strings
/// and sounding keys together for that half-open interval.
fn spans(
    lane: &[Written],
    limit: i64,
    lane_location: Location,
    multipart: bool,
) -> Result<Vec<Span>, Location> {
    if lane.len() > EDITABLE_EVENTS_PER_BAR {
        return Err(lane_location);
    }
    let mut start = 0i64;
    let mut spans = Vec::with_capacity(lane.len());
    for (index, written) in lane.iter().enumerate() {
        let location = Location {
            element: index as u32 + 1,
            ..lane_location
        };
        let value = WrittenValue::try_from(written.value()).map_err(|_| location)?;
        if !written.allowed_in(multipart) || value.tuplet().is_some() || value.dots() > 2 {
            return Err(location);
        }
        let end = start
            .checked_add(ticks(value.length().value()).ok_or(location)?)
            .ok_or(location)?;
        if end > limit {
            return Err(location);
        }
        if written.tone_count() > 0 {
            let mut held = [None; 2];
            for (slot, (stop, written)) in
                held.iter_mut().zip(written.tones().into_iter().flatten())
            {
                let midi = midi_at_stop(stop).ok_or(location)?;
                if written.spelled().ok_or(location)?.midi() != midi + 12 {
                    return Err(location);
                }
                *slot = Some(HeldTone {
                    string: stop.string,
                    midi,
                });
            }
            if let [Some(first), Some(second)] = held
                && first.conflicts(second)
            {
                return Err(location);
            }
            spans.push(Span {
                start,
                end,
                tones: held,
                element: location.element,
            });
        }
        start = end;
    }
    if start == limit {
        Ok(spans)
    } else {
        Err(lane_location)
    }
}

#[cfg(test)]
mod tests {
    use super::Budget;

    #[test]
    fn written_and_projection_budgets_are_checked_separately() {
        let mut rests = Budget::default();
        assert_eq!(rests.add(32_768, 0), Some(()));
        assert_eq!(rests.add(1, 0), None);

        let mut tones = Budget::default();
        assert_eq!(tones.add(32_768, 32_768), Some(()));
        // An expanded tone claim can exhaust the projection budget even
        // when there is room in the written-event budget.
        let mut expanded = Budget::default();
        assert_eq!(expanded.add(32_767, 32_769), Some(()));
        assert_eq!(expanded.add(1, 1), None);
        assert_eq!(Budget::default().add(1, usize::MAX), None);
    }
}
