//! Admission and transfer of the two narrow GP7 annotation profiles.

use librecompose_project_core::{BeatText, KeySignature, Project, Rational, WrittenValue};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use sha2::{Digest, Sha256};

use crate::{Base, Pitch, Stop, Value};

use super::super::{
    Issue, Location, Report, Source, SourceFormat,
    build::{BAR_LIMIT, Fraction, GpQualification, IMPORTED_GUITAR_FRET_LIMIT, ScoreData},
};
use super::{
    MAX_PROJECTION, Review, pair, pick,
    preflight::Gpif,
    problem, projection, single_guitar_capabilities,
    transitions::{object_vec, read_pitch, read_stop},
    vibrato::Container,
};

pub(in crate::import) const CAPABILITY: &str = "gpBeatText";
pub(super) const MAX_MARKED_OCCURRENCES: usize = 128;

pub(super) enum Mode {
    PaddedBeaming,
    BeatText,
}

impl Mode {
    pub(super) fn evidence(&self) -> &'static str {
        match self {
            Self::PaddedBeaming => "paddedBeaming",
            Self::BeatText => "beatText",
        }
    }

    pub(super) fn options(&self) -> projection::Options {
        projection::Options {
            spell_standard_tuning: true,
            padded_beaming: matches!(self, Self::PaddedBeaming),
            written_beat_text: matches!(self, Self::BeatText),
            ..projection::MarkProjection::Compare.into()
        }
    }
}

pub(super) fn qualification(
    container: Container,
    source: &Source,
    tracks: &[Gpif],
    review: &Review,
) -> Option<(Mode, GpQualification)> {
    let [track] = tracks else { return None };
    if container != Container::Zip
        || source.format != SourceFormat::Gp7
        || source.modern_gp_version().is_none()
        || !review.losses.is_empty()
        || !review
            .warnings
            .iter()
            .chain(&track.review.warnings)
            .all(|issue| allowed_disclosure(issue.code))
    {
        return None;
    }
    let (mode, accounted) = match (track.padded_beaming_eligible(), track.beat_text_eligible()) {
        (true, false) => (Mode::PaddedBeaming, &track.padded_beaming_loss_indices),
        (false, true) => (Mode::BeatText, &track.beat_text_loss_indices),
        _ => return None,
    };
    // The source parser identifies each deferred loss at its declaration. Using
    // indices leaves unrelated losses untouched even when they share the code.
    if accounted.is_empty() || !accounted.iter().copied().eq(0..track.review.losses.len()) {
        return None;
    }
    let mut attempt = Review::default();
    let (proof, false) = track.qualification(source, 1, false, &mut attempt)? else {
        return None;
    };
    (attempt.losses.is_empty()
        && proof
            .opening_quarter_bpm
            .is_none_or(pair::valid_quarter_tempo))
    .then_some((mode, proof))
}

fn allowed_disclosure(code: &str) -> bool {
    matches!(
        code,
        "gpArchiveLayout"
            | "gpScoreLayout"
            | "gpTrackLayout"
            | "gpStaffLayout"
            | "gpBarLayout"
            | "gpTrackLabel"
            | "gpKeyDisplay"
            | "gpTuningDisplay"
            | "gpTempoLabel"
            | "gpSoundLabel"
            | "gpStaticSound"
            | "gpMidiProgram"
            | "gpMidiRouting"
            | "gpInferredSpelling"
    )
}

pub(in crate::import) fn proof_issue(location: Option<Location>) -> Issue {
    let mut issue = problem(
        "gpBeatTextProof",
        "The GP beat text differs from its checked written occurrence.",
    );
    issue.location = location;
    issue
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct Proof {
    container: Container,
    version: String,
    content_id: String,
    // Bind all of the checked projection, including the unmarked attacks and
    // rests. Only marked occurrences need an independent text record.
    score_digest: [u8; 32],
    #[serde(deserialize_with = "object_vec")]
    marks: Vec<Mark>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Mark {
    index: u32,
    bar: u16,
    onset: Fraction,
    #[serde(deserialize_with = "pick::read_base")]
    base: Base,
    #[serde(deserialize_with = "read_stop")]
    stop: Stop,
    #[serde(deserialize_with = "read_pitch")]
    written: Pitch,
    #[serde(deserialize_with = "read_text", serialize_with = "write_text")]
    text: BeatText,
}

fn read_text<'de, D: Deserializer<'de>>(input: D) -> Result<BeatText, D::Error> {
    BeatText::new(&String::deserialize(input)?)
        .map_err(|_| D::Error::custom("invalid GP beat text"))
}

fn write_text<S: Serializer>(text: &BeatText, output: S) -> Result<S::Ok, S::Error> {
    output.serialize_str(text.as_str())
}

pub(in crate::import) fn read_mark<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<BeatText>, D::Error> {
    read_text(input).map(Some)
}

pub(in crate::import) fn write_mark<S: Serializer>(
    text: &Option<BeatText>,
    output: S,
) -> Result<S::Ok, S::Error> {
    text.as_ref().map(BeatText::as_str).serialize(output)
}

fn digest_score(data: &ScoreData) -> Result<[u8; 32], Issue> {
    // The score uses ordered records and maps. Stream its canonical bytes
    // without allocating a second copy of the complete worker response.
    let mut digest = Sha256::new();
    serde_json::to_writer(&mut digest, data).map_err(|_| proof_issue(None))?;
    Ok(digest.finalize().into())
}

pub(super) struct CheckedText {
    version: String,
    content_id: String,
    marks: Vec<Mark>,
}

impl CheckedText {
    // score_xml has compared every source and reader beat, including text
    // absence and exact coordinates. Capture the marked owners with their
    // checked spelling before parsing the generated score.
    pub(super) fn from_reader(
        source: &Source,
        guitar: &Gpif,
        scores: &[projection::Score],
    ) -> Result<Self, Issue> {
        let [score] = scores else {
            return Err(proof_issue(None));
        };
        let mut marks = Vec::new();
        let mut index = 0;
        for (bar, (raw, read)) in guitar.bars.iter().zip(&score.bars).enumerate() {
            let key = KeySignature::new(raw.key).map_err(|_| proof_issue(None))?;
            let mut onset = Rational::ZERO;
            for (written, modeled) in raw.beats.iter().zip(&read.beats) {
                let (value, _) = written.rhythm.written_value()?;
                if let Some(text) = &written.beat_text {
                    let ([note], [read_note]) =
                        (written.notes.as_slice(), modeled.notes.as_slice())
                    else {
                        return Err(proof_issue(None));
                    };
                    if marks.len() == MAX_MARKED_OCCURRENCES {
                        return Err(proof_issue(None));
                    }
                    let at = projection::written_note(score, key, read_note, Some(note))?;
                    marks.push(Mark {
                        index,
                        bar: bar as u16,
                        onset: onset.into(),
                        base: Value::from(value).base,
                        stop: Stop {
                            string: read_note.string,
                            fret: read_note.fret,
                        },
                        written: at.spelled().map_err(|_| proof_issue(None))?.into(),
                        text: text.clone(),
                    });
                }
                onset = onset
                    .checked_add(value.length().value())
                    .ok_or_else(|| proof_issue(None))?;
                index += 1;
            }
        }
        Ok(Self {
            version: source
                .modern_gp_version()
                .ok_or_else(|| proof_issue(None))?
                .to_owned(),
            content_id: source.content_id.clone(),
            marks,
        })
    }

    pub(super) fn bind(self, data: &mut ScoreData) -> Result<Proof, Issue> {
        match_score(data, &self.marks, true)?;
        Ok(Proof {
            container: Container::Zip,
            version: self.version,
            content_id: self.content_id,
            score_digest: digest_score(data)?,
            marks: self.marks,
        })
    }
}

impl Proof {
    #[cfg(target_os = "linux")]
    pub(in crate::import) fn matches_container(&self, bytes: &[u8]) -> bool {
        self.container == Container::Zip && Container::identify(bytes) == Some(Container::Zip)
    }

    pub(in crate::import) fn check(
        &self,
        data: &mut ScoreData,
        report: &Report,
        qualification: &GpQualification,
    ) -> Result<(), Issue> {
        let source = &report.source;
        if self.container != Container::Zip
            || source.format != SourceFormat::Gp7
            || source.modern_gp_version() != Some(self.version.as_str())
            || source.content_id != self.content_id
            || !qualification
                .opening_quarter_bpm
                .is_none_or(pair::valid_quarter_tempo)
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
            || qualification.written_pick_stroke.is_some()
            || !report
                .capabilities
                .iter()
                .map(String::as_str)
                .eq(single_guitar_capabilities().chain([CAPABILITY]))
            || !report
                .diagnostics
                .iter()
                .all(|issue| allowed_disclosure(&issue.code))
        {
            return Err(proof_issue(None));
        }
        match_score(data, &self.marks, false)?;
        if digest_score(data)? != self.score_digest {
            return Err(proof_issue(None));
        }
        Ok(())
    }

    pub(in crate::import) fn check_project(&self, project: &Project) -> Result<(), Issue> {
        let [part] = project.score().ok_or_else(|| proof_issue(None))?.parts() else {
            return Err(proof_issue(None));
        };
        let [staff] = part.staves() else {
            return Err(proof_issue(None));
        };
        let [voice] = staff.voices() else {
            return Err(proof_issue(None));
        };
        let measures = project.timeline().measures();
        let mut marks = self.marks.iter();
        for (index, event) in voice.events().iter().enumerate() {
            let Some(text) = event.beat_text() else {
                continue;
            };
            let mark = marks.next().ok_or_else(|| proof_issue(None))?;
            let [note] = event.notes() else {
                return Err(proof_issue(None));
            };
            let position = event.position();
            if mark.index as usize != index
                || measures
                    .get(usize::from(mark.bar))
                    .map(|measure| measure.id())
                    != Some(position.measure())
                || mark.onset != position.offset().value().into()
                || mark.base != Value::from(event.written_value()).base
                || note.fingering().map(|stop| Stop {
                    string: stop.string().get(),
                    fret: stop.fret().get(),
                }) != Some(mark.stop)
                || note.written_override().map(Pitch::from) != Some(mark.written)
                || &mark.text != text
            {
                return Err(proof_issue(None));
            }
        }
        if marks.next().is_some() {
            return Err(proof_issue(None));
        }
        Ok(())
    }
}

fn match_score(data: &mut ScoreData, marks: &[Mark], bind: bool) -> Result<(), Issue> {
    let [part] = data.parts.as_mut_slice() else {
        return Err(proof_issue(None));
    };
    let [staff] = part.staves.as_mut_slice() else {
        return Err(proof_issue(None));
    };
    if !(1..=MAX_MARKED_OCCURRENCES).contains(&marks.len())
        || !(1..=BAR_LIMIT).contains(&data.bars.len())
        || !data.gp_transitions.is_empty()
        || !part.needs_tuning
        || staff.voices.len() != 1
    {
        return Err(proof_issue(None));
    }
    let mut events = staff
        .voices
        .get_mut(&1)
        .ok_or_else(|| proof_issue(None))?
        .iter_mut()
        .peekable();
    let mut marks = marks.iter().peekable();
    let meter = data.bars[0].beats;
    let nominal = Rational::new(i64::from(meter), 1).map_err(|_| proof_issue(None))?;
    let mut index = 0;
    let mut nodes = 0;
    for (bar_index, bar) in data.bars.iter().enumerate() {
        let at = Location {
            part: 1,
            staff: 1,
            voice: 1,
            measure: bar_index as u16 + 1,
            element: 0,
        };
        if !matches!(meter, 2 | 4)
            || [bar.beats, bar.beat_type] != [meter, 4]
            || bar.length != nominal.into()
            || bar.pickup
            || bar.repeat_start
            || bar.repeat_end.is_some()
        {
            return Err(proof_issue(Some(at)));
        }
        let mut onset = Rational::ZERO;
        let mut beat = 0;
        while let Some(event) = events.next_if(|event| usize::from(event.bar) == bar_index) {
            beat += 1;
            let at = Location {
                element: beat,
                ..at
            };
            let mismatch = || proof_issue(Some(at));
            let value = WrittenValue::try_from(event.value).map_err(|_| mismatch())?;
            let duration = value.length().value();
            nodes += 1 + event.notes.len();
            if nodes > MAX_PROJECTION
                || event.onset != onset.into()
                || event.length != duration.into()
                || event.value.dots != 0
                || event.value.tuplet.is_some()
                || !pick::supported_base(event.value.base)
                || event.grace.is_some()
                || event.pick_stroke.is_some()
                || !event.tremolo_bar_vibrato.is_clear()
                || event.notes.iter().any(|note| {
                    note.location != at
                        || note.sound.is_some()
                        || note.tie_start
                        || note.tie_stop
                        || note.mark.is_some()
                        || !note.vibrato.is_clear()
                        || note.bend.is_some()
                        || note
                            .stop
                            .is_none_or(|stop| stop.fret > IMPORTED_GUITAR_FRET_LIMIT)
                })
            {
                return Err(mismatch());
            }
            let mark = marks.next_if(|mark| mark.index == index);
            if let Some(mark) = mark {
                let [note] = event.notes.as_slice() else {
                    return Err(mismatch());
                };
                if mark.bar != event.bar
                    || mark.onset != event.onset
                    || mark.base != event.value.base
                    || note.stop != Some(mark.stop)
                    || note.written != Some(mark.written)
                {
                    return Err(mismatch());
                }
            }
            let text = mark.map(|mark| &mark.text);
            if event.beat_text.as_ref() != if bind { None } else { text } {
                return Err(mismatch());
            }
            if bind {
                event.beat_text = text.cloned();
            }
            onset = onset.checked_add(duration).ok_or_else(mismatch)?;
            index += 1;
        }
        if onset != nominal {
            return Err(proof_issue(Some(at)));
        }
    }
    if events.next().is_some() || marks.next().is_some() {
        return Err(proof_issue(None));
    }
    Ok(())
}
