//! GP7 bends checked against the authored GPIF, reader model and prepared score.

use librecompose_project_core::{FrettedBend, KeySignature, Rational};
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{Error, IgnoredAny, SeqAccess, Visitor},
};

use crate::{
    Base, Pitch, Stop, Value,
    protocol::{Bend, object},
};

use super::super::{
    Issue, Location, Report, Source, SourceFormat,
    build::{
        BAR_LIMIT, DynamicData, Fraction, GpQualification, IMPORTED_GUITAR_FRET_LIMIT, ScoreData,
    },
};
use super::{
    MAX_PROJECTION, Review,
    preflight::{Gpif, STANDARD_TUNING},
    problem, projection,
    transition_source::{self, disclosures_match},
    transitions::{location, object_vec, read_pitch, read_stop},
    vibrato::{Container, Declaration as Vibrato},
};

pub(super) mod source;

#[cfg(all(test, target_os = "linux"))]
mod tests;

pub(in crate::import) const CAPABILITY: &str = "gpWrittenBends";
pub(in crate::import) const NOTICE: &str = "gpBendPreview";
pub(in crate::import) const LOSS: &str = "gpBend";
const QUARTER: Value = Value {
    base: Base::Quarter,
    dots: 0,
    tuplet: None,
};

pub(in crate::import) fn proof_issue(at: Option<Location>) -> Issue {
    let mut issue = problem(
        "gpBendProof",
        "The GP bend differs from its checked written occurrence.",
    );
    issue.location = at;
    issue
}

fn supported_fret(fret: u8) -> bool {
    (1..=IMPORTED_GUITAR_FRET_LIMIT).contains(&fret)
}

pub(super) fn eligible(
    container: Container,
    source: &Source,
    tracks: &[Gpif],
    review: &Review,
) -> bool {
    let [track] = tracks else {
        return false;
    };
    if !transition_source::ordinary_track(container, source, track, review)
        || !track.exact_bend_declarations
        || review.losses.is_empty()
        || review.losses.iter().any(|issue| issue.code != LOSS)
    {
        return false;
    }
    let mut marked = false;
    for bar in &track.bars {
        if !transition_source::ordinary_quarter_bar(bar)
            || bar.tempos.iter().any(|tempo| tempo.bpm == 0)
        {
            return false;
        }
        for beat in &bar.beats {
            if !beat.plain_quarter
                || !beat.simple_rhythm
                || !matches!(beat.vibrato, Vibrato::Absent)
            {
                return false;
            }
            let mut seen = [false; STANDARD_TUNING.len()];
            for note in &beat.notes {
                let Some(string) = note.physical_string(seen.len()) else {
                    return false;
                };
                if note.tie.is_present()
                    || note.mark.is_some()
                    || !note.transition.is_some_and(|roles| roles.slots() == 0)
                    || !matches!(note.vibrato, Vibrato::Absent)
                    || note.written.is_none()
                    || note.concert.is_none()
                    || note.fret > IMPORTED_GUITAR_FRET_LIMIT
                    || std::mem::replace(&mut seen[usize::from(string - 1)], true)
                {
                    return false;
                }
                match note.bend {
                    source::Declaration::Absent => {}
                    source::Declaration::Curve(_) if supported_fret(note.fret) => marked = true,
                    _ => return false,
                }
            }
        }
    }
    marked
}

// Omission is the only representation of absence for a new optional object.
pub(in crate::import) fn present_object<'de, D, T>(input: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    object(input).map(Some)
}

pub(in crate::import) fn serialize_curve<S: Serializer>(
    curve: &Option<FrettedBend>,
    output: S,
) -> Result<S::Ok, S::Error> {
    curve.as_ref().map(FrettedBend::points).serialize(output)
}

pub(in crate::import) fn deserialize_curve<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<FrettedBend>, D::Error> {
    Bend::deserialize(input).map(|bend| Some(bend.0))
}

// Only these GPIF forms have an independently checked reader normalization.
fn shape(bend: FrettedBend) -> Option<u8> {
    let (destination, points) = bend.points().split_last()?;
    let (origin, interior) = points.split_first()?;
    let start = origin[1];
    let end = destination[1];
    let middle = interior.first().map(|point| point[1]);
    if middle == Some(0) || interior.windows(2).any(|pair| pair[0][1] != pair[1][1]) {
        return None;
    }
    match (start, end, middle) {
        (0, end, mid) if end > 0 && mid.is_none_or(|peak| peak <= end) => Some(2),
        (0, 0, Some(_)) => Some(4),
        (start, end, None) if start > 0 && start == end => Some(6),
        (start, 0, None) if start > 0 => Some(8),
        _ => None,
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReaderBend {
    kind: u8,
    #[serde(deserialize_with = "reader_points")]
    points: Vec<(f64, u8)>,
}

fn reader_points<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<(f64, u8)>, D::Error> {
    struct Points;

    impl<'de> Visitor<'de> for Points {
        type Value = Vec<(f64, u8)>;

        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("at most four GP reader bend point pairs")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut values: A) -> Result<Self::Value, A::Error> {
            let mut points = Vec::new();
            while points.len() < 4 {
                let Some(point) = values.next_element()? else {
                    return Ok(points);
                };
                points.push(point);
            }
            if values.next_element::<IgnoredAny>()?.is_some() {
                return Err(A::Error::invalid_length(5, &self));
            }
            Ok(points)
        }
    }

    input.deserialize_seq(Points)
}

impl ReaderBend {
    fn matches(&self, bend: Option<FrettedBend>) -> bool {
        let Some(bend) = bend else {
            return self.kind == 0 && self.points.is_empty();
        };
        let Some(kind) = shape(bend) else {
            return false;
        };
        if self.kind != kind {
            return false;
        }
        let points = bend.points();
        let first = points[0];
        let last = points[points.len() - 1];
        let matches_points =
            |expected: &[[u8; 2]]| {
                self.points.len() == expected.len()
                    && self.points.iter().zip(expected).all(
                        |(&(offset, value), &[time, height])| {
                            // The pinned reader multiplies authored percent by 0.6.
                            let exact = f64::from(time) * 3.0 / 5.0;
                            value == height
                                && (0.0..=60.0).contains(&offset)
                                && (offset - exact).abs() <= exact * f64::EPSILON
                        },
                    )
            };
        match (kind, points) {
            (4, [_, peak, _]) => {
                matches_points(&[first, *peak, *peak, last]) && self.points[1] == self.points[2]
            }
            (4, _) => matches_points(points),
            _ => matches_points(&[first, last]),
        }
    }
}

fn bend_accidental(written: Pitch, bend: FrettedBend) -> Option<u8> {
    let accidental = match written.alteration {
        0 => 2,
        1 => 3,
        -1 => 5,
        _ => return None,
    };
    Some(if bend.points()[0][1] >= 2 {
        0
    } else {
        accidental
    })
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct Proof {
    format: SourceFormat,
    version: String,
    content_id: String,
    container: Container,
    program: u8,
    #[serde(deserialize_with = "object_vec")]
    bars: Vec<Bar>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Bar {
    key: i8,
    #[serde(deserialize_with = "four_beats")]
    beats: [Occurrence; 4],
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Occurrence {
    #[serde(
        default,
        deserialize_with = "present_dynamic",
        skip_serializing_if = "Option::is_none"
    )]
    dynamic: Option<DynamicData>,
    #[serde(deserialize_with = "object_vec")]
    tones: Vec<Tone>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Tone {
    #[serde(deserialize_with = "read_location")]
    location: Location,
    #[serde(deserialize_with = "read_stop")]
    stop: Stop,
    #[serde(deserialize_with = "read_pitch")]
    written: Pitch,
    #[serde(deserialize_with = "object")]
    reader: ReaderBend,
    #[serde(
        default,
        deserialize_with = "deserialize_curve",
        serialize_with = "serialize_curve",
        skip_serializing_if = "Option::is_none"
    )]
    bend: Option<FrettedBend>,
}

fn four_beats<'de, D: Deserializer<'de>>(input: D) -> Result<[Occurrence; 4], D::Error> {
    object_vec(input)?
        .try_into()
        .map_err(|_| serde::de::Error::custom("expected four GP bends proof beats"))
}

fn present_dynamic<'de, D: Deserializer<'de>>(input: D) -> Result<Option<DynamicData>, D::Error> {
    DynamicData::deserialize(input).map(Some)
}

fn canonical_disclosures(program: u8, bar_count: usize, report: &Report) -> bool {
    disclosures_match(
        program,
        bar_count,
        report
            .diagnostics
            .iter()
            .map(|issue| (issue.code.as_str(), issue.location)),
    ) && report.diagnostics.iter().enumerate().all(|(index, issue)| {
        issue.code == "gpBarLayout"
            || report.diagnostics[..index]
                .iter()
                .all(|previous| previous.code != issue.code)
    })
}

fn read_location<'de, D: Deserializer<'de>>(input: D) -> Result<Location, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fields {
        part: u16,
        staff: u8,
        voice: u8,
        measure: u16,
        element: u32,
    }

    let Fields {
        part,
        staff,
        voice,
        measure,
        element,
    } = object(input)?;
    Ok(Location {
        part,
        staff,
        voice,
        measure,
        element,
    })
}

impl Proof {
    pub(super) fn from_reader(
        source: &Source,
        guitar: &Gpif,
        scores: &[projection::Score],
    ) -> Result<Self, Issue> {
        let [score] = scores else {
            return Err(proof_issue(None));
        };
        let version = source
            .modern_gp_version()
            .ok_or_else(|| proof_issue(None))?;
        if score.program != guitar.program
            || score.capo != guitar.capo
            || score.tuning != guitar.tuning
            || score.bars.len() != guitar.bars.len()
        {
            return Err(proof_issue(None));
        }
        let mut bars = Vec::with_capacity(score.bars.len());
        for (index, (written, modeled)) in guitar.bars.iter().zip(&score.bars).enumerate() {
            if modeled.beats.len() != 4
                || modeled.second_voice.is_some()
                || modeled.empty_placeholder
                || modeled.meter != written.meter
                || modeled.key != written.key
                || modeled.minor
                || modeled.pickup
                || modeled.repeat_start
                || modeled.repeat_count != 0
                || modeled.beaming.is_some()
                || modeled.beaming_id.is_some()
            {
                return Err(proof_issue(Some(location(index, 0))));
            }
            let key = KeySignature::new(written.key)
                .map_err(|_| proof_issue(Some(location(index, 0))))?;
            let mut beats = Vec::with_capacity(4);
            for (beat, (raw, read)) in written.beats.iter().zip(&modeled.beats).enumerate() {
                let at = location(index, beat + 1);
                let mismatch = || proof_issue(Some(at));
                let onset = beat as i64 * 960;
                if read.empty
                    || read.vibrato.is_some()
                    || read.ticks != Some([onset, 960, onset, 960])
                    || read.rhythm() != raw.rhythm
                    || read.notes.len() != raw.notes.len()
                    || !read.dynamic.is_some_and(|level| {
                        level <= DynamicData::Fff as u8
                            && raw.dynamic.is_none_or(|expected| expected as u8 == level)
                    })
                {
                    return Err(mismatch());
                }
                let mut tones: [Option<Tone>; STANDARD_TUNING.len()] = Default::default();
                for note in &read.notes {
                    let slot = note
                        .string
                        .checked_sub(1)
                        .map(usize::from)
                        .ok_or_else(mismatch)?;
                    let raw = raw
                        .notes
                        .iter()
                        .find(|raw| raw.physical_string(tones.len()) == Some(note.string))
                        .ok_or_else(mismatch)?;
                    let bend = match raw.bend {
                        source::Declaration::Curve(bend) => Some(bend),
                        source::Declaration::Absent => None,
                        source::Declaration::Invalid => return Err(mismatch()),
                    };
                    let reader = note.bend.as_ref().ok_or_else(mismatch)?;
                    let written = projection::written_note(score, key, note, Some(raw))
                        .and_then(super::Pitch::spelled)
                        .map_err(|issue| issue.at(at))?
                        .into();
                    if note.tie.is_some()
                        || note.vibrato.is_some()
                        || note.transition.is_some()
                        || !note.matches_mark(None)
                        || !reader.matches(bend)
                        || bend.is_some_and(|curve| {
                            bend_accidental(written, curve) != Some(note.accidental)
                        })
                    {
                        return Err(mismatch());
                    }
                    let tone = Tone {
                        location: at,
                        stop: Stop {
                            string: note.string,
                            fret: note.fret,
                        },
                        written,
                        reader: reader.clone(),
                        bend,
                    };
                    if tones
                        .get_mut(slot)
                        .ok_or_else(mismatch)?
                        .replace(tone)
                        .is_some()
                    {
                        return Err(mismatch());
                    }
                }
                beats.push(Occurrence {
                    dynamic: raw.dynamic,
                    tones: tones.into_iter().flatten().collect(),
                });
            }
            bars.push(Bar {
                key: written.key,
                beats: beats
                    .try_into()
                    .map_err(|_| proof_issue(Some(location(index, 0))))?,
            });
        }
        Ok(Self {
            format: source.format,
            version: version.to_owned(),
            content_id: source.content_id.clone(),
            container: Container::Zip,
            program: guitar.program,
            bars,
        })
    }

    #[cfg(target_os = "linux")]
    pub(in crate::import) fn matches_container(&self, bytes: &[u8]) -> bool {
        self.container == Container::Zip && Container::identify(bytes) == Some(self.container)
    }

    pub(super) fn restore(&self, data: &mut ScoreData) -> Result<(), Issue> {
        // Validate every occurrence before placing its authored curve in the DTO.
        self.check_score(data, true)?;
        let staff = &mut data.parts[0].staves[0];
        for (expected, event) in self
            .bars
            .iter()
            .flat_map(|bar| &bar.beats)
            .zip(staff.voices.get_mut(&1).expect("checked voice"))
        {
            for note in &mut event.notes {
                let tone = expected
                    .tones
                    .iter()
                    .find(|tone| Some(tone.stop) == note.stop)
                    .expect("checked stop");
                note.bend = tone.bend;
            }
        }
        Ok(())
    }

    pub(in crate::import) fn check(
        &self,
        data: &ScoreData,
        report: &Report,
        qualification: &GpQualification,
    ) -> Result<Location, Issue> {
        let source = &report.source;
        if !report.editable
            || report.omitted != 0
            || !super::single_guitar_capabilities()
                .chain([CAPABILITY])
                .eq(report.capabilities.iter().map(String::as_str))
            || !canonical_disclosures(self.program, self.bars.len(), report)
            || self.format != SourceFormat::Gp7
            || source.format != self.format
            || self.container != Container::Zip
            || source.modern_gp_version() != Some(self.version.as_str())
            || source.content_id != self.content_id
            || !matches!(self.program, 24 | 25)
            || qualification.format != self.format
            || qualification.opening_quarter_bpm == Some(0)
            || !qualification.additional_dynamics.is_empty()
            || qualification.paired_voices.is_some()
            || qualification.blank_suffix.is_some()
            || qualification.electric_setup.is_some()
            || qualification.ties.is_some()
            || qualification.marks.is_some()
            || qualification.written_vibrato.is_some()
            || qualification.changing_dynamics.is_some()
            || qualification.written_transitions.is_some()
            || qualification.final_trailing_gap
        {
            return Err(proof_issue(None));
        }
        self.check_score(data, false)
    }

    fn check_score(&self, data: &ScoreData, restoring: bool) -> Result<Location, Issue> {
        let [part] = data.parts.as_slice() else {
            return Err(proof_issue(None));
        };
        let [staff] = part.staves.as_slice() else {
            return Err(proof_issue(None));
        };
        if !data.gp_transitions.is_empty()
            || !part.needs_tuning
            || staff.voices.len() != 1
            || self.bars.is_empty()
            || self.bars.len() > BAR_LIMIT
            || self.bars.len() != data.bars.len()
            || self.bars.len() != staff.keys.len()
        {
            return Err(proof_issue(None));
        }
        let events = staff.voices.get(&1).ok_or_else(|| proof_issue(None))?;
        if events.len() != self.bars.len() * 4 {
            return Err(proof_issue(None));
        }
        let (bars_of_events, _) = events.as_chunks::<4>();
        let quarters = |n| {
            Fraction::from(
                Rational::new(n, 1).expect("a bounded number of quarters is representable"),
            )
        };
        let mut dynamics = staff.dynamics.iter();
        let mut first_bend = None;
        let mut count = 0;
        for (index, ((bar, proof), events)) in data
            .bars
            .iter()
            .zip(&self.bars)
            .zip(bars_of_events)
            .enumerate()
        {
            if (bar.beats, bar.beat_type) != (4, 4)
                || bar.number != (index + 1).to_string()
                || bar.length != quarters(4)
                || bar.pickup
                || bar.repeat_start
                || bar.repeat_end.is_some()
                || staff.keys[index] != (index as u16, proof.key)
                || KeySignature::new(proof.key).is_err()
            {
                return Err(proof_issue(Some(location(index, 0))));
            }
            for (offset, (expected, event)) in proof.beats.iter().zip(events).enumerate() {
                let at = location(index, offset + 1);
                let mismatch = || proof_issue(Some(at));
                let onset = quarters(offset as i64);
                count += 1 + event.notes.len();
                if count > MAX_PROJECTION
                    || event.bar != index as u16
                    || event.onset != onset
                    || event.length != quarters(1)
                    || event.value != QUARTER
                    || event.grace.is_some()
                    || !event.tremolo_bar_vibrato.is_clear()
                    || event.notes.len() != expected.tones.len()
                    || event.notes.len() > STANDARD_TUNING.len()
                    || expected
                        .tones
                        .windows(2)
                        .any(|pair| pair[0].stop.string >= pair[1].stop.string)
                {
                    return Err(mismatch());
                }
                if let Some(level) = expected.dynamic
                    && dynamics.next() != Some(&(index as u16, onset, None, level))
                {
                    return Err(mismatch());
                }
                let mut seen = [false; STANDARD_TUNING.len()];
                for note in &event.notes {
                    let stop = note.stop.ok_or_else(mismatch)?;
                    let slot = stop
                        .string
                        .checked_sub(1)
                        .map(usize::from)
                        .ok_or_else(mismatch)?;
                    let open = STANDARD_TUNING.get(slot).copied().ok_or_else(mismatch)?;
                    let written = note.written.ok_or_else(mismatch)?;
                    let midi = written
                        .spelled()
                        .map(|pitch| u16::from(pitch.midi()))
                        .ok_or_else(mismatch)?;
                    let tone = expected
                        .tones
                        .iter()
                        .find(|tone| tone.stop == stop)
                        .ok_or_else(mismatch)?;
                    if std::mem::replace(&mut seen[slot], true)
                        || note.location != at
                        || tone.location != at
                        || note.tie_start
                        || note.tie_stop
                        || note.sound.is_some()
                        || note.mark.is_some()
                        || !note.vibrato.is_clear()
                        || stop.fret > IMPORTED_GUITAR_FRET_LIMIT
                        || midi != u16::from(open) + u16::from(stop.fret) + 12
                        || written != tone.written
                        || note.bend != if restoring { None } else { tone.bend }
                        || !tone.reader.matches(tone.bend)
                    {
                        return Err(mismatch());
                    }
                    if let Some(bend) = tone.bend {
                        if !supported_fret(stop.fret)
                            || bend_accidental(written, bend).is_none()
                            || bend
                                .points()
                                .iter()
                                .any(|[_, height]| (midi - 12) * 2 + u16::from(*height) > 254)
                        {
                            return Err(mismatch());
                        }
                        first_bend.get_or_insert(at);
                    }
                }
            }
        }
        if dynamics.next().is_some() {
            return Err(proof_issue(None));
        }
        first_bend.ok_or_else(|| proof_issue(None))
    }
}
