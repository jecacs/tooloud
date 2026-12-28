//! A source-bound proof for two written voices on one standard GP8 guitar.

use std::collections::BTreeMap;

use librecompose_project_core::{
    KeySignature, Rational, TempoMark, TimeSignature, Tuning, WrittenValue,
};
use serde::{Deserialize, Serialize};

use crate::{Pitch, Stop, Value};

use super::super::{
    Candidate, Issue, Location, Source, SourceFormat,
    build::{
        ClefData, DynamicData, EDITABLE_EVENTS_PER_BAR, Fraction, GpQualification, ScoreData,
        StaffData, editor_measure_length,
    },
};
use super::{
    MAX_PROJECTION,
    preflight::{Beat, Gpif, Note, STANDARD_TUNING, references},
    problem,
};

pub(in crate::import) const CAPABILITY: &str = "gpPairedVoices";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct Proof {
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
    lanes: [Vec<Tone>; 2],
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Tone {
    value: Value,
    stop: Stop,
    written: Pitch,
}

/// An otherwise unsupported additional lane keeps the stock GP refusal.
pub(super) fn ineligible() -> Issue {
    references::additional_voice().at(Location {
        part: 1,
        staff: 1,
        measure: 1,
        ..Location::default()
    })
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

impl Proof {
    pub(super) fn from_source(source: &Source, guitar: &Gpif) -> Result<Self, Issue> {
        let version = source
            .modern_gp_version()
            .ok_or_else(|| proof_issue(None))?;
        let bars = guitar
            .bars
            .iter()
            .map(|bar| {
                let lane = |beats: &[Beat]| {
                    beats
                        .iter()
                        .map(|beat| {
                            let [note] = beat.notes.as_slice() else {
                                return Err(proof_issue(None));
                            };
                            let (stop, written) = source_tone(note)?;
                            Ok(Tone {
                                value: beat.rhythm.written_value()?.0.into(),
                                stop,
                                written,
                            })
                        })
                        .collect::<Result<Vec<_>, Issue>>()
                };
                let checked = Bar {
                    meter: bar.meter,
                    key: bar.key,
                    lanes: [lane(&bar.beats)?, lane(&bar.second_voice)?],
                };
                checked.validate().ok_or_else(ineligible)?;
                Ok(checked)
            })
            .collect::<Result<Vec<_>, Issue>>()?;
        Ok(Self {
            version: version.to_owned(),
            content_id: source.content_id.clone(),
            program: guitar.program,
            bars,
        })
    }

    pub(in crate::import) fn check(
        &self,
        data: &ScoreData,
        candidate: &Candidate,
        qualification: &GpQualification,
    ) -> Result<(), Option<Location>> {
        let source = candidate.source();
        let [part] = data.parts.as_slice() else {
            return Err(None);
        };
        let [staff] = part.staves.as_slice() else {
            return Err(None);
        };
        let Some((dynamic, count)) = qualification.dynamics else {
            return Err(None);
        };
        if qualification.format != SourceFormat::Gp8
            || source.format != SourceFormat::Gp8
            || source.modern_gp_version() != Some(&self.version)
            || source.content_id != self.content_id
            || !matches!(self.program, 24..=25)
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
            || self.bars.len() != data.bars.len()
            || !staff.voices.keys().copied().eq([1, 2])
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
            || !staff.keys.iter().copied().eq(self
                .bars
                .iter()
                .enumerate()
                .map(|(index, bar)| (index as u16, bar.key)))
            || usize::try_from(count).ok().is_none_or(|count| {
                count > MAX_PROJECTION / 2
                    || count != staff.dynamics.len()
                    || count
                        != self
                            .bars
                            .iter()
                            .flat_map(|bar| &bar.lanes)
                            .map(Vec::len)
                            .sum::<usize>()
            })
        {
            return Err(None);
        }
        let mut expected_marks = BTreeMap::new();
        let mut lanes = [staff.voices[&1].iter(), staff.voices[&2].iter()];
        for (index, (bar, projected)) in self.bars.iter().zip(&data.bars).enumerate() {
            let length = bar.validate().ok_or(Some(Location {
                part: 1,
                staff: 1,
                measure: index as u16 + 1,
                ..Location::default()
            }))?;
            if bar.meter != [projected.beats, projected.beat_type]
                || projected.length != length.into()
            {
                return Err(None);
            }
            for (voice, (tones, events)) in bar.lanes.iter().zip(&mut lanes).enumerate() {
                let mut onset = Rational::ZERO;
                for (ordinal, tone) in tones.iter().enumerate() {
                    let location = Location {
                        part: 1,
                        staff: 1,
                        voice: voice as u8 + 1,
                        measure: index as u16 + 1,
                        element: ordinal as u32 + 1,
                    };
                    let event = events.next().ok_or(Some(location))?;
                    let [note] = event.notes.as_slice() else {
                        return Err(Some(location));
                    };
                    let value = WrittenValue::try_from(tone.value).map_err(|_| Some(location))?;
                    let duration = value.length().value();
                    if event.bar != index as u16
                        || event.onset != onset.into()
                        || event.length != duration.into()
                        || event.value != tone.value
                        || event.grace.is_some()
                        || note.location != location
                        || note.stop != Some(tone.stop)
                        || note.written != Some(tone.written)
                        || note.sound.is_some()
                        || note.mark.is_some()
                        || note.tie_start
                        || note.tie_stop
                    {
                        return Err(Some(location));
                    }
                    expected_marks.insert((event.bar, onset, location.voice), dynamic);
                    onset = onset.checked_add(duration).ok_or(Some(location))?;
                }
                if onset != length {
                    return Err(None);
                }
            }
        }
        if lanes.iter_mut().any(|lane| lane.next().is_some())
            || !scoped_marks_match(staff, expected_marks)
        {
            return Err(None);
        }
        Ok(())
    }
}

fn scoped_marks_match(
    staff: &StaffData,
    expected: BTreeMap<(u16, Rational, u8), DynamicData>,
) -> bool {
    expected.len() == staff.dynamics.len()
        && expected.into_iter().zip(&staff.dynamics).all(
            |(((bar, onset, voice), dynamic), actual)| {
                *actual == (bar, onset.into(), Some(voice), dynamic)
            },
        )
}

fn source_tone(note: &Note) -> Result<(Stop, Pitch), Issue> {
    let string = note
        .physical_string(STANDARD_TUNING.len())
        .ok_or_else(ineligible)?;
    let stop = Stop {
        string,
        fret: note.fret,
    };
    let midi = midi_at_stop(stop).ok_or_else(ineligible)?;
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
    string: u8,
    midi: u8,
}

impl Bar {
    /// Source qualification and host allocation use the same exact, half-open
    /// spans. Disjoint ordered lanes allow a single merge across both streams.
    fn validate(&self) -> Option<Rational> {
        KeySignature::new(self.key).ok()?;
        let length = TimeSignature::new(self.meter[0], self.meter[1])
            .ok()?
            .nominal_length()
            .value();
        if !editor_measure_length(length) {
            return None;
        }
        let limit = ticks(length)?;
        let [first, second] = &self.lanes;
        let first = spans(first, limit)?;
        let second = spans(second, limit)?;
        let mut left = first.iter().peekable();
        let mut right = second.iter().peekable();
        while let (Some(a), Some(b)) = (left.peek(), right.peek()) {
            if a.start < b.end && b.start < a.end && (a.string == b.string || a.midi == b.midi) {
                return None;
            }
            if a.end <= b.end {
                left.next();
            } else {
                right.next();
            }
        }
        Some(length)
    }
}

fn spans(tones: &[Tone], limit: i64) -> Option<Vec<Span>> {
    if tones.len() > EDITABLE_EVENTS_PER_BAR {
        return None;
    }
    let mut start = 0i64;
    let spans = tones
        .iter()
        .map(|tone| {
            let value = WrittenValue::try_from(tone.value).ok()?;
            if value.tuplet().is_some() || value.dots() > 2 {
                return None;
            }
            let end = start.checked_add(ticks(value.length().value())?)?;
            let midi = midi_at_stop(tone.stop)?;
            if end > limit || tone.written.spelled()?.midi() != midi + 12 {
                return None;
            }
            let span = Span {
                start,
                end,
                string: tone.stop.string,
                midi,
            };
            start = end;
            Some(span)
        })
        .collect::<Option<Vec<_>>>()?;
    (start == limit).then_some(spans)
}
