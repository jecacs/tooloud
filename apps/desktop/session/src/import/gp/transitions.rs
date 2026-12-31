//! Adjacent GP7 transitions agreed by GPIF, the reader and the prepared score.

use std::collections::{HashMap, HashSet};

use librecompose_project_core::{
    FrettedTransition, KeySignature, NoteContent, NoteId, Rational, Score, TransitionKind,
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
    vibrato::{self, Container, Declaration as Vibrato},
};

pub(in crate::import) const CAPABILITY: &str = "gpWrittenTransitions";
pub(in crate::import) const NOTICE: &str = "gpTransitionPreview";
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

/// Find the next one-based position in a complete quarter-note 4/4 grid.
pub(super) fn next_quarter(measure: usize, beat: usize, bars: usize) -> Option<(usize, usize)> {
    if measure == 0 || measure > bars {
        return None;
    }
    match beat {
        1..=3 => Some((measure, beat + 1)),
        4 if measure < bars => Some((measure + 1, 1)),
        _ => None,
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
        Self::read_occurrences(source, guitar, scores, links, false)
    }

    pub(super) fn combined_from_reader(
        source: &Source,
        guitar: &Gpif,
        scores: &[projection::Score],
        links: Vec<Link>,
    ) -> Result<(Self, vibrato::Proof), Issue> {
        let transitions = Self::read_occurrences(source, guitar, scores, links, true)?;
        let vibrato = vibrato::Proof::from_combined_reader(source, guitar, scores)?;
        Ok((transitions, vibrato))
    }

    fn read_occurrences(
        source: &Source,
        guitar: &Gpif,
        scores: &[projection::Score],
        links: Vec<Link>,
        combined: bool,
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
            if origin.next.is_some() {
                return Err(proof_issue(Some(link.from.location())));
            }
            origin.kind = Some(link.kind.reader());
            origin.next = Some(link.to);
            if relations
                .entry(link.to)
                .or_default()
                .previous
                .replace(link.from)
                .is_some()
            {
                return Err(proof_issue(Some(link.to.location())));
            }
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
                    || !combined && read.vibrato.is_some()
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
                    let width_conflict = if combined {
                        relation != ReaderRelation::default()
                            && (!matches!(raw.vibrato, Vibrato::Absent) || note.vibrato != Some(0))
                    } else {
                        note.vibrato.is_some()
                    };
                    if note.tie.is_some()
                        || width_conflict
                        || !note.matches_mark(None)
                        || note.bend.is_some()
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

    pub(super) fn program(&self) -> u8 {
        self.program
    }

    pub(super) fn restore_combined(
        &self,
        vibrato: &vibrato::Proof,
        data: &mut ScoreData,
    ) -> Result<(), Issue> {
        vibrato.restore(data)?;
        self.check_occurrences(data, true)?;
        data.gp_transitions.clone_from(&self.links);
        Ok(())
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
                self.bars.len(),
                report
                    .diagnostics
                    .iter()
                    .map(|issue| (issue.code.as_str(), issue.location)),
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
            || qualification.changing_dynamics.is_some()
            || qualification.written_bends.is_some()
            || qualification.final_trailing_gap
            || self.links != data.gp_transitions
        {
            return Err(proof_issue(None));
        }
        self.check_occurrences(data, qualification.written_vibrato.is_some())
    }

    fn check_occurrences(&self, data: &ScoreData, combined: bool) -> Result<(), Issue> {
        if self.links.is_empty() || self.links.len() > Score::MAX_TRANSITIONS {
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
        let endpoints: HashSet<_> = if combined {
            self.links
                .iter()
                .flat_map(|link| [link.from, link.to])
                .collect()
        } else {
            HashSet::new()
        };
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
                            && (!combined || endpoints.contains(&Address::new(at, stop.string)))
                        || note.bend.is_some()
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
        // Every checked destination has exactly one possible preceding
        // position on its string. Unique origins also make the targets unique.
        for link in &self.links {
            self.check_link(*link)?;
        }
        Ok(())
    }

    fn check_link(&self, link: Link) -> Result<(), Issue> {
        let at = link.from.location();
        let mismatch = || proof_issue(Some(at));
        let [bar, beat] = [usize::from(at.measure), at.element as usize];
        let (next_bar, next_beat) =
            next_quarter(bar, beat, self.bars.len()).ok_or_else(mismatch)?;
        let string = link.from.string();
        let tone = |bar: usize, beat: usize| {
            self.bars[bar - 1].beats[beat - 1]
                .tones
                .iter()
                .find(|tone| tone.stop.string == string)
        };
        if link.from != Address::new(location(bar - 1, beat), string)
            || link.to != Address::new(location(next_bar - 1, next_beat), string)
            || !tone(bar, beat)
                .zip(tone(next_bar, next_beat))
                .is_some_and(|(from, to)| link.kind.permits(from.stop.fret, to.stop.fret))
        {
            return Err(mismatch());
        }
        Ok(())
    }

    pub(in crate::import) fn check_combined_endpoints(
        score: &Score,
        locations: &HashMap<NoteId, Location>,
    ) -> Result<(), Issue> {
        let marked: HashSet<_> = score
            .parts()
            .iter()
            .flat_map(|part| part.staves())
            .flat_map(|staff| staff.voices())
            .flat_map(|voice| voice.events())
            .flat_map(|event| event.notes())
            .filter(|note| matches!(note.content(), NoteContent::Fretted(fretted) if fretted.vibrato().is_some()))
            .map(|note| note.id())
            .collect();
        for id in score
            .transitions()
            .iter()
            .flat_map(|edge| [edge.from(), edge.to()])
        {
            if marked.contains(&id) {
                return Err(proof_issue(locations.get(&id).copied()));
            }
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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::import::gp::{
        Archive, SCORE_PATH, alpha_tab, canonical_zip, checked_gpif, preflight, vibrato_checks,
    };

    const CROSS_BAR: &[u8] =
        include_bytes!("../../../../../../tests/fixtures/import/transitions/cross-bar.gp");
    const COMBINED: &[u8] =
        include_bytes!("../../../../../../tests/fixtures/import/transitions/sibling-vibrato.gp");

    fn read(bytes: &[u8], evidence: &'static str) -> (Source, Gpif, Vec<projection::Score>) {
        let mut source = Source::new(SourceFormat::GpFamily, "evidence.gp", bytes);
        let archive = Archive::read_gp(bytes).unwrap();
        let gpif = archive.get(SCORE_PATH).unwrap();
        let tree = checked_gpif(&mut source, gpif).unwrap();
        let guitar = preflight::check(&tree, source.format).unwrap().remove(0);
        let canonical = canonical_zip(gpif).unwrap();
        let scores = alpha_tab("gpif", &canonical, Some(evidence)).unwrap();
        (source, guitar, scores)
    }

    fn crossing_link() -> Vec<Link> {
        vec![Link {
            from: Address::new(location(0, 4), 1),
            to: Address::new(location(1, 1), 1),
            kind: Kind::ShiftSlide,
        }]
    }

    #[test]
    fn quarter_successor_does_not_wrap_or_accept_nonexistent_positions() {
        assert_eq!(next_quarter(1, 3, 2), Some((1, 4)));
        assert_eq!(next_quarter(1, 4, 2), Some((2, 1)));
        assert_eq!(next_quarter(2, 4, 2), None);
        assert_eq!(next_quarter(3, 1, 2), None);
        assert_eq!(next_quarter(0, 1, 2), None);
        assert_eq!(next_quarter(1, 0, 2), None);
        assert_eq!(next_quarter(1, 5, 2), None);
        assert_eq!(next_quarter(usize::MAX, 4, usize::MAX), None);
    }

    #[test]
    fn combined_reader_proofs_agree_even_at_an_unmarked_rest() {
        let (source, guitar, mut scores) = read(COMBINED, "transitionsVibrato");
        let prove = |scores: &[projection::Score]| {
            Proof::combined_from_reader(&source, &guitar, scores, crossing_link())
        };
        assert!(prove(&scores).is_ok());
        assert!(guitar.bars[1].beats[1].dynamic.is_none());
        let rest = &mut scores[0].bars[1].beats[1];
        assert!(rest.notes.is_empty());
        let level = rest.dynamic.unwrap();
        let evidence = rest.vibrato.as_mut().unwrap();
        assert_eq!(evidence.level, level);
        assert_eq!(evidence.ticks, [960, 960, 960, 960]);
        evidence.level = if level == 0 { 1 } else { level - 1 };
        let error = prove(&scores).unwrap_err();
        assert_eq!(error.code, "gpVibratoReader");
        assert_eq!(error.location, Some(location(1, 2)));

        scores[0].bars[1].beats[1].vibrato.as_mut().unwrap().level = level;
        let implicit_target = &mut scores[0].bars[1].beats[0].notes[0];
        assert_eq!(implicit_target.vibrato, Some(0));
        implicit_target.vibrato = None;
        let error = prove(&scores).unwrap_err();
        assert_eq!(error.code, "gpTransitionReader");
        assert_eq!(error.location, Some(location(1, 1)));
    }

    #[test]
    fn standalone_reader_proofs_reject_the_other_modes_fields() {
        let (source, guitar, mut scores) = read(CROSS_BAR, "transitions");
        let prove = |scores: &[projection::Score]| {
            Proof::from_reader(&source, &guitar, scores, crossing_link())
        };
        assert!(prove(&scores).is_ok());
        scores[0].bars[1].beats[0].notes[0].vibrato = Some(0);
        let error = prove(&scores).unwrap_err();
        assert_eq!(error.code, "gpTransitionReader");
        assert_eq!(error.location, Some(location(1, 1)));

        let (source, guitar, mut scores) =
            read(&vibrato_checks::fixture(""), "vibratoChangingDynamics");
        let prove = |scores: &[projection::Score]| {
            vibrato::Proof::from_reader(Container::Zip, &source, &guitar, scores)
        };
        assert!(prove(&scores).is_ok());
        let notes = &mut scores[0].bars[0].beats[0].notes;
        let unmarked = notes
            .iter_mut()
            .find(|note| note.vibrato == Some(0))
            .unwrap();
        unmarked.vibrato = None;
        let error = prove(&scores).unwrap_err();
        assert_eq!(error.code, "gpVibratoReader");
        assert_eq!(error.location, Some(location(0, 1)));
        let unmarked = scores[0].bars[0].beats[0]
            .notes
            .iter_mut()
            .find(|note| note.vibrato.is_none())
            .unwrap();
        unmarked.vibrato = Some(0);
        unmarked.transition = Some(ReaderRelation::default());
        let error = prove(&scores).unwrap_err();
        assert_eq!(error.code, "gpVibratoReader");
        assert_eq!(error.location, Some(location(0, 1)));
    }
}
