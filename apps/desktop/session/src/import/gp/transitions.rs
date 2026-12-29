//! Same-bar GP7 transitions agreed by GPIF, the reader and the prepared score.

use std::collections::HashMap;

use librecompose_project_core::{
    FrettedTransition, KeySignature, NoteId, Rational, Score, TransitionKind,
};
use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    Base, Pitch, Stop, Value,
    protocol::{StepName, object},
};

use super::super::{
    Issue, Location, Report, Source, SourceFormat,
    build::{
        BAR_LIMIT, DynamicData, Fraction, GpQualification, IMPORTED_GUITAR_FRET_LIMIT, ScoreData,
    },
};
use super::{
    MAX_PROJECTION,
    preflight::{Gpif, STANDARD_TUNING},
    problem, projection,
    ties::Address,
    transition_source::disclosures_match,
    vibrato::Container,
};

pub(in crate::import) const CAPABILITY: &str = "gpWrittenTransitions";
const QUARTER: Value = Value {
    base: Base::Quarter,
    dots: 0,
    tuplet: None,
};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Kind {
    ShiftSlide,
    LegatoSlide,
    HammerOn,
    PullOff,
}

impl Kind {
    pub(super) fn permits(self, from: u8, to: u8) -> bool {
        match self {
            Self::ShiftSlide | Self::LegatoSlide => from != to,
            Self::HammerOn => from < to,
            Self::PullOff => from > to,
        }
    }

    fn reader(self) -> ReaderKind {
        match self {
            Self::ShiftSlide => ReaderKind::ShiftSlide,
            Self::LegatoSlide => ReaderKind::LegatoSlide,
            Self::HammerOn | Self::PullOff => ReaderKind::Hopo,
        }
    }
}

impl From<Kind> for TransitionKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::ShiftSlide => Self::ShiftSlide,
            Kind::LegatoSlide => Self::LegatoSlide,
            Kind::HammerOn => Self::HammerOn,
            Kind::PullOff => Self::PullOff,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct Link {
    #[serde(deserialize_with = "object")]
    pub(super) from: Address,
    #[serde(deserialize_with = "object")]
    pub(super) to: Address,
    pub(super) kind: Kind,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum ReaderKind {
    ShiftSlide,
    LegatoSlide,
    Hopo,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct ReaderRelation {
    kind: Option<ReaderKind>,
    #[serde(default, deserialize_with = "optional_object")]
    previous: Option<Address>,
    #[serde(default, deserialize_with = "optional_object")]
    next: Option<Address>,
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
    #[serde(deserialize_with = "object_vec")]
    links: Vec<Link>,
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
    dynamic: Option<DynamicData>,
    #[serde(deserialize_with = "object_vec")]
    tones: Vec<Tone>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Tone {
    #[serde(deserialize_with = "read_stop")]
    stop: Stop,
    #[serde(deserialize_with = "read_pitch")]
    written: Pitch,
}

// Keep map-only decoding local to transition evidence. The older protocol
// records used elsewhere keep their existing decoding behavior.
#[derive(Deserialize)]
#[serde(transparent, bound(deserialize = "T: Deserialize<'de>"))]
struct Object<T>(#[serde(deserialize_with = "object")] T);

pub(in crate::import) fn optional_object<'de, D, T>(input: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<Object<T>>::deserialize(input).map(|value| value.map(|Object(value)| value))
}

pub(in crate::import) fn object_vec<'de, D, T>(input: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Vec::<Object<T>>::deserialize(input)
        .map(|values| values.into_iter().map(|Object(value)| value).collect())
}

fn four_beats<'de, D: Deserializer<'de>>(input: D) -> Result<[Occurrence; 4], D::Error> {
    <[Object<Occurrence>; 4]>::deserialize(input).map(|beats| beats.map(|Object(beat)| beat))
}

pub(super) fn read_stop<'de, D: Deserializer<'de>>(input: D) -> Result<Stop, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fields {
        string: u8,
        fret: u8,
    }

    let Fields { string, fret } = object(input)?;
    Ok(Stop { string, fret })
}

pub(super) fn read_pitch<'de, D: Deserializer<'de>>(input: D) -> Result<Pitch, D::Error> {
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

pub(super) fn location(bar: usize, beat: usize) -> Location {
    Location {
        part: 1,
        staff: 1,
        voice: u8::from(beat != 0),
        measure: bar as u16 + 1,
        element: beat as u32,
    }
}

pub(in crate::import) fn proof_issue(at: Option<Location>) -> Issue {
    let mut issue = problem(
        "gpTransitionProof",
        "The GP transition differs from the checked source occurrences.",
    );
    issue.location = at;
    issue
}

impl Proof {
    pub(super) fn from_reader(
        source: &Source,
        guitar: &Gpif,
        scores: &[projection::Score],
        links: Vec<Link>,
    ) -> Result<Self, Issue> {
        let [score] = scores else {
            return Err(proof_issue(None));
        };
        let Some(version) = source.modern_gp_version() else {
            return Err(proof_issue(None));
        };
        if score.program != guitar.program
            || score.capo != guitar.capo
            || score.tuning != guitar.tuning
            || score.bars.len() != guitar.bars.len()
            || score.bars.len() > BAR_LIMIT
        {
            return Err(proof_issue(None));
        }
        let mut relations = HashMap::<_, ReaderRelation>::new();
        for &link in &links {
            let origin = relations.entry(link.from).or_default();
            origin.kind = Some(link.kind.reader());
            origin.next = Some(link.to);
            relations.entry(link.to).or_default().previous = Some(link.from);
        }
        let mut bars = Vec::with_capacity(score.bars.len());
        let mut count = 0;
        for (index, (written, modeled)) in guitar.bars.iter().zip(&score.bars).enumerate() {
            if modeled.beats.len() != written.beats.len()
                || modeled.second_voice.is_some()
                || modeled.empty_placeholder
                || modeled.meter != written.meter
                || modeled.key != written.key
                || modeled.minor
                || modeled.pickup
                || modeled.repeat_start
                || modeled.repeat_count != 0
            {
                return Err(proof_issue(Some(location(index, 0))));
            }
            let key = KeySignature::new(written.key)
                .map_err(|_| proof_issue(Some(location(index, 0))))?;
            let mut beats = Vec::with_capacity(4);
            for (beat, (raw, read)) in written.beats.iter().zip(&modeled.beats).enumerate() {
                let at = location(index, beat + 1);
                let disagree = || {
                    problem(
                    "gpTransitionReader",
                    "The pinned GP reader changed an ordinary transition occurrence or its reciprocal link.",
                ).at(at)
                };
                let onset = beat as i64 * 960;
                count += 1 + read.notes.len();
                if count > MAX_PROJECTION
                    || read.empty
                    || read.vibrato.is_some()
                    || read.ticks != Some([onset, 960, onset, 960])
                    || read.rhythm() != raw.rhythm
                    || read.notes.len() != raw.notes.len()
                    || !read.dynamic.is_some_and(|level| {
                        level <= DynamicData::Fff as u8
                            && raw.dynamic.is_none_or(|expected| expected as u8 == level)
                    })
                {
                    return Err(disagree());
                }
                let mut tones: [Option<Tone>; STANDARD_TUNING.len()] = Default::default();
                for note in &read.notes {
                    let slot = note
                        .string
                        .checked_sub(1)
                        .map(usize::from)
                        .ok_or_else(disagree)?;
                    let raw = raw
                        .notes
                        .iter()
                        .find(|raw| raw.physical_string(tones.len()) == Some(note.string))
                        .ok_or_else(disagree)?;
                    let relation = relations
                        .remove(&Address::new(at, note.string))
                        .unwrap_or_default();
                    if note.tie.is_some()
                        || note.vibrato.is_some()
                        || !note.matches_mark(None)
                        || note.transition != Some(relation)
                    {
                        return Err(disagree());
                    }
                    let written = projection::written_note(score, key, note, Some(raw))
                        .and_then(super::Pitch::spelled)
                        .map_err(|issue| issue.at(at))?
                        .into();
                    let tone = Tone {
                        stop: Stop {
                            string: note.string,
                            fret: note.fret,
                        },
                        written,
                    };
                    if tones
                        .get_mut(slot)
                        .ok_or_else(disagree)?
                        .replace(tone)
                        .is_some()
                    {
                        return Err(disagree());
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
        if !relations.is_empty() {
            return Err(proof_issue(None));
        }
        Ok(Self {
            format: source.format,
            version: version.to_owned(),
            content_id: source.content_id.clone(),
            container: Container::Zip,
            program: guitar.program,
            bars,
            links,
        })
    }

    pub(in crate::import) fn links(&self) -> &[Link] {
        &self.links
    }

    #[cfg(target_os = "linux")]
    pub(in crate::import) fn matches_container(&self, bytes: &[u8]) -> bool {
        self.container == Container::Zip && Container::identify(bytes) == Some(self.container)
    }

    pub(in crate::import) fn check(
        &self,
        data: &ScoreData,
        report: &Report,
        qualification: &GpQualification,
    ) -> Result<(), Issue> {
        let source = &report.source;
        if !report.editable
            || report.omitted != 0
            || !disclosures_match(
                self.program,
                report.diagnostics.iter().map(|issue| issue.code.as_str()),
            )
            || self.format != SourceFormat::Gp7
            || source.format != self.format
            || self.container != Container::Zip
            || source.modern_gp_version() != Some(self.version.as_str())
            || source.content_id != self.content_id
            || !matches!(self.program, 24 | 25)
            || qualification.paired_voices.is_some()
            || qualification.blank_suffix.is_some()
            || qualification.electric_setup.is_some()
            || qualification.ties.is_some()
            || qualification.marks.is_some()
            || qualification.written_vibrato.is_some()
            || qualification.changing_dynamics.is_some()
            || qualification.final_trailing_gap
            || self.links.is_empty()
            || self.links.len() > Score::MAX_TRANSITIONS
            || self.links != data.gp_transitions
        {
            return Err(proof_issue(None));
        }
        let [part] = data.parts.as_slice() else {
            return Err(proof_issue(None));
        };
        let [staff] = part.staves.as_slice() else {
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
        let events = staff.voices.get(&1).ok_or_else(|| proof_issue(None))?;
        if events.len() != self.bars.len() * 4 {
            return Err(proof_issue(None));
        }
        let (bars_of_events, _) = events.as_chunks::<4>();
        let mut dynamics = staff.dynamics.iter();
        let mut count = 0;
        for (index, ((bar, proof), events)) in data
            .bars
            .iter()
            .zip(&self.bars)
            .zip(bars_of_events)
            .enumerate()
        {
            let quarters = |n| {
                Fraction::from(
                    Rational::new(n, 1).expect("a bounded number of quarters is representable"),
                )
            };
            if (bar.beats, bar.beat_type) != (4, 4)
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
                        .map(|pitch| pitch.midi())
                        .ok_or_else(mismatch)?;
                    if std::mem::replace(&mut seen[slot], true)
                        || note.location != at
                        || note.tie_start
                        || note.tie_stop
                        || note.sound.is_some()
                        || note.mark.is_some()
                        || !note.vibrato.is_clear()
                        || stop.fret > IMPORTED_GUITAR_FRET_LIMIT
                        || u16::from(midi) != u16::from(open) + u16::from(stop.fret) + 12
                        || !expected
                            .tones
                            .iter()
                            .any(|tone| tone.stop == stop && tone.written == written)
                    {
                        return Err(mismatch());
                    }
                }
            }
        }
        if dynamics.next().is_some()
            || self
                .links
                .windows(2)
                .any(|pair| pair[0].from >= pair[1].from)
        {
            return Err(proof_issue(None));
        }
        for link in &self.links {
            self.check_link(*link)?;
        }
        Ok(())
    }

    fn check_link(&self, link: Link) -> Result<(), Issue> {
        let at = link.from.location();
        let mismatch = || proof_issue(Some(at));
        let [bar, beat] = [usize::from(at.measure), at.element as usize];
        let source = self
            .bars
            .get(bar.checked_sub(1).ok_or_else(mismatch)?)
            .ok_or_else(mismatch)?;
        let string = link.from.string();
        let tone = |beat: usize| {
            source
                .beats
                .get(beat.checked_sub(1)?)
                .and_then(|event| event.tones.iter().find(|tone| tone.stop.string == string))
        };
        if link.from != Address::new(location(bar - 1, beat), string)
            || link.to != Address::new(location(bar - 1, beat + 1), string)
            || !tone(beat)
                .zip(tone(beat + 1))
                .is_some_and(|(from, to)| link.kind.permits(from.stop.fret, to.stop.fret))
        {
            return Err(mismatch());
        }
        Ok(())
    }

    pub(in crate::import) fn bind(
        &self,
        notes: &HashMap<(Location, u8), NoteId>,
    ) -> Result<Vec<FrettedTransition>, Issue> {
        self.links
            .iter()
            .map(|link| {
                let at = |address: Address| {
                    notes
                        .get(&(address.location(), address.string()))
                        .copied()
                        .ok_or_else(|| proof_issue(Some(address.location())))
                };
                Ok(FrettedTransition::new(
                    at(link.from)?,
                    at(link.to)?,
                    link.kind.into(),
                ))
            })
            .collect()
    }
}
