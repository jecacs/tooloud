//! Evidence for written vibrato on an ordinary GP7 or GP6 occurrence.

use librecompose_project_core::{FrettedVibrato, KeySignature, Rational};
use serde::{Deserialize, Serialize};

use crate::{Base, Pitch, Stop, Value};

use super::super::{
    Issue, Location, Report, Source, SourceFormat,
    build::{
        BAR_LIMIT, DynamicData, Fraction, GpMark, GpQualification, IMPORTED_GUITAR_FRET_LIMIT,
        ScoreData,
    },
    gpif_major,
    xml::Node,
};
use super::{
    MAX_PROJECTION, Review,
    preflight::{Gpif, STANDARD_TUNING},
    problem, projection,
};

pub(in crate::import) const CAPABILITY: &str = "gpWrittenVibrato";
const QUARTER: Value = Value {
    base: Base::Quarter,
    dots: 0,
    tuplet: None,
};
const QUARTER_TICKS: i64 = 960;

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

// Compare physical declarations once, before the reader can normalize
// duplicate, misplaced, or malformed declarations to an ordinary value.
pub(super) fn declarations(node: &Node) -> usize {
    fn named(name: &str) -> bool {
        matches!(name, "Vibrato" | "VibratoWTremBar")
    }
    usize::from(named(node.name.rsplit(':').next().unwrap_or_default()))
        + usize::from(node.attribute("name").is_some_and(named))
        + ["Vibrato", "VibratoWTremBar"]
            .into_iter()
            .filter(|name| node.attribute(name).is_some() || node.has_qualified_attribute(name))
            .count()
        + node.children.iter().map(declarations).sum::<usize>()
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
            bar.meter == [4, 4]
                && !bar.blank
                && !bar.minor
                && !bar.repeat_start
                && bar.repeat_count == 0
                && bar.second_voice.is_empty()
                && bar.beats.len() == 4
                && bar.beats.iter().all(|beat| {
                    let mut strings = [false; 6];
                    beat.plain_quarter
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
    key: i8,
    beats: [Occurrence; 4],
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Occurrence {
    vibrato: Width,
    dynamic: Option<DynamicData>,
    tones: Vec<Tone>,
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
                        "gpVibratoReader",
                        "The pinned GP reader changed an occurrence required for written vibrato.",
                    )
                    .at(at)
                };
                let vibrato = raw.vibrato.width().unwrap_or_default();
                let evidence = read.vibrato.as_ref().ok_or_else(disagree)?;
                let onset = beat as i64 * QUARTER_TICKS;
                occurrences += 1 + read.notes.len();
                if occurrences > MAX_PROJECTION
                    || read.empty
                    || read.ticks.is_some()
                    || raw.rhythm != read.rhythm()
                    || raw.notes.len() != read.notes.len()
                    || evidence.ticks != [onset, QUARTER_TICKS, onset, QUARTER_TICKS]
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
                }
                beats.push(Occurrence {
                    vibrato,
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
        let events = staff.voices.get_mut(&1).ok_or_else(|| proof_issue(None))?;
        if events.len() != self.bars.len() * 4 {
            return Err(proof_issue(None));
        }
        let (bars_of_events, _) = events.as_chunks_mut::<4>();
        let mut dynamics = staff.dynamics.iter();
        let mut marked = false;
        let mut occurrences = 0;
        for (index, ((bar, proof), events)) in data
            .bars
            .iter()
            .zip(&self.bars)
            .zip(bars_of_events)
            .enumerate()
        {
            let at = location(index, 0);
            let four = Rational::new(4, 1).expect("four quarters is representable");
            if (bar.beats, bar.beat_type) != (4, 4)
                || bar.length != four.into()
                || bar.pickup
                || bar.repeat_start
                || bar.repeat_end.is_some()
                || staff.keys[index] != (index as u16, proof.key)
                || KeySignature::new(proof.key).is_err()
            {
                return Err(proof_issue(Some(at)));
            }
            for (offset, (expected, event)) in proof.beats.iter().zip(events).enumerate() {
                let at = location(index, offset + 1);
                let mismatch = || proof_issue(Some(at));
                let onset: Fraction = Rational::new(offset as i64, 1)
                    .map_err(|_| mismatch())?
                    .into();
                let length: Fraction = Rational::new(1, 1).map_err(|_| mismatch())?.into();
                occurrences += 1 + event.notes.len();
                if occurrences > MAX_PROJECTION
                    || event.bar != index as u16
                    || event.onset != onset
                    || event.length != length
                    || event.value != QUARTER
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
                    && dynamics.next() != Some(&(index as u16, onset, None, level))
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
            }
        }
        if !marked || dynamics.next().is_some() {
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
