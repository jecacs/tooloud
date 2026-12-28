//! Source-bound evidence for changing explicit levels on one ordinary GP7 voice.

use librecompose_project_core::{Rational, TimeSignature, WrittenValue};
use serde::{Deserialize, Serialize};

use super::super::{
    Issue, Location, Source, SourceFormat,
    build::{
        BAR_LIMIT, DynamicData, EDITABLE_EVENTS_PER_BAR, Fraction, GpQualification, ScoreData,
        editable_written_value,
    },
};
use super::{MAX_PROJECTION, preflight::Gpif, problem, projection};

pub(in crate::import) const CAPABILITY: &str = "gpChangingDynamics";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct Proof {
    version: String,
    content_id: String,
    marks: Vec<Occurrence>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Occurrence {
    bar: u16,
    beat: u32,
    onset: Fraction,
    sounds: bool,
    level: DynamicData,
}

fn location(bar: u16, beat: u32) -> Location {
    Location {
        part: 1,
        staff: 1,
        voice: 1,
        measure: bar + 1,
        element: beat,
    }
}

pub(in crate::import) fn proof_issue(location: Option<Location>) -> Issue {
    let mut issue = problem(
        "gpDynamicProof",
        "The GP dynamics differ from the checked source beat occurrences.",
    );
    issue.location = location;
    issue
}

impl Proof {
    pub(super) fn from_reader(
        source: &Source,
        guitar: &Gpif,
        score: &projection::Score,
    ) -> Result<Self, Issue> {
        let version = source
            .modern_gp_version()
            .filter(|_| source.format == SourceFormat::Gp7)
            .ok_or_else(|| proof_issue(None))?;
        let mut marks = Vec::new();
        if guitar.bars.len() != score.bars.len() {
            return Err(proof_issue(None));
        }
        for (bar, (raw, read)) in guitar.bars.iter().zip(&score.bars).enumerate() {
            let bar = bar as u16;
            if raw.beats.len() != read.beats.len() {
                return Err(proof_issue(Some(location(bar, 0))));
            }
            let mut onset = Rational::ZERO;
            for (index, (written, modeled)) in raw.beats.iter().zip(&read.beats).enumerate() {
                let beat = index as u32 + 1;
                let disagrees = || {
                    problem(
                        "gpDynamicReader",
                        "The pinned GP reader changed an explicit level or its beat occurrence.",
                    )
                    .at(location(bar, beat))
                };
                let sounds = !written.notes.is_empty();
                // The adapter attests only correctly owned occurrences; the
                // raw value remains the only evidence of an authored mark.
                // An unmarked rest may still carry a reader default.
                let model_level = modeled
                    .dynamic
                    .filter(|level| *level <= DynamicData::Fff as u8);
                if model_level.is_none()
                    || modeled.ticks.is_some()
                    || modeled.empty
                    || written.rhythm != modeled.rhythm()
                    || written.notes.len() != modeled.notes.len()
                {
                    return Err(disagrees());
                }
                if let Some(level) = written.dynamic {
                    if model_level != Some(level as u8) {
                        return Err(disagrees());
                    }
                    marks.push(Occurrence {
                        bar,
                        beat,
                        onset: onset.into(),
                        sounds,
                        level,
                    });
                } else if sounds {
                    return Err(disagrees());
                }
                let length = modeled.rhythm().written_value()?.0.length().value();
                onset = onset.checked_add(length).ok_or_else(disagrees)?;
            }
        }
        Ok(Self {
            version: version.to_owned(),
            content_id: source.content_id.clone(),
            marks,
        })
    }

    pub(in crate::import) fn check(
        &self,
        data: &ScoreData,
        source: &Source,
        qualification: &GpQualification,
    ) -> Result<(), Option<Location>> {
        let [part] = data.parts.as_slice() else {
            return Err(None);
        };
        let [staff] = part.staves.as_slice() else {
            return Err(None);
        };
        let Some(events) = staff.voices.get(&1) else {
            return Err(None);
        };
        if source.format != SourceFormat::Gp7
            || source.modern_gp_version() != Some(&self.version)
            || source.content_id != self.content_id
            || qualification.dynamics.is_some()
            || !qualification.additional_dynamics.is_empty()
            || qualification.paired_voices.is_some()
            || qualification.blank_suffix.is_some()
            || qualification.electric_setup.is_some()
            || qualification.ties.is_some()
            || qualification.final_trailing_gap
            || data.bars.is_empty()
            || data.bars.len() > BAR_LIMIT
            || staff.voices.len() != 1
            || events.len() > MAX_PROJECTION
            || self.marks.len() > MAX_PROJECTION
            || self.marks.len() != staff.dynamics.len()
            || !self
                .marks
                .windows(2)
                .any(|pair| pair[0].level != pair[1].level)
        {
            return Err(None);
        }
        let mut explicit = self.marks.iter().zip(&staff.dynamics).peekable();
        let mut events = events.iter().peekable();
        for (index, measure) in data.bars.iter().enumerate() {
            let bar = u16::try_from(index).map_err(|_| None)?;
            let nominal = TimeSignature::new(measure.beats, measure.beat_type)
                .map_err(|_| Some(location(bar, 0)))?
                .nominal_length()
                .value();
            if measure.length != nominal.into() {
                return Err(Some(location(bar, 0)));
            }
            let mut onset = Rational::ZERO;
            let mut beat = 0;
            while let Some(event) = events.next_if(|event| event.bar == bar) {
                beat += 1;
                let at = Some(location(bar, beat));
                let value = WrittenValue::try_from(event.value).map_err(|_| at)?;
                if beat as usize > EDITABLE_EVENTS_PER_BAR
                    || !editable_written_value(value)
                    || event.onset != onset.into()
                    || event.length != value.length().value().into()
                {
                    return Err(at);
                }
                let sounds = !event.notes.is_empty();
                if let Some((mark, rendered)) =
                    explicit.next_if(|(mark, _)| (mark.bar, mark.beat) == (bar, beat))
                {
                    if mark.sounds != sounds
                        || mark.onset != event.onset
                        || *rendered != (bar, event.onset, None, mark.level)
                    {
                        return Err(at);
                    }
                } else if sounds {
                    return Err(at);
                }
                onset = onset.checked_add(value.length().value()).ok_or(at)?;
            }
            if onset != nominal {
                return Err(Some(location(bar, 0)));
            }
        }
        if events.next().is_some() || explicit.next().is_some() {
            return Err(None);
        }
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::io::{Cursor, Read};

    use super::*;
    use crate::import::gp::{SCORE_PATH, alpha_tab, checked_gpif, preflight};

    #[test]
    fn changed_or_missing_model_evidence_refuses_the_exact_occurrence() {
        let gp7 =
            include_bytes!("../../../../../../tests/fixtures/import/dynamics/explicit-levels.gp");
        let mut archive = zip::ZipArchive::new(Cursor::new(gp7)).unwrap();
        let mut gpif = Vec::new();
        archive
            .by_name(SCORE_PATH)
            .unwrap()
            .read_to_end(&mut gpif)
            .unwrap();
        let mut source = Source::new(SourceFormat::GpFamily, "explicit-levels.gp", gp7);
        let raw = checked_gpif(&mut source, &gpif).unwrap();
        let guitar = preflight::check(&raw, source.format).unwrap().remove(0);
        let mut score = alpha_tab("gpif", gp7, Some("changingDynamics"))
            .unwrap()
            .remove(0);
        assert!(Proof::from_reader(&source, &guitar, &score).is_ok());

        let checks = [(1, Some(5), 2), (1, None, 2), (3, None, 4)];
        for (index, replacement, beat) in checks {
            let previous = std::mem::replace(&mut score.bars[0].beats[index].dynamic, replacement);
            assert_ne!(replacement, previous);
            let error = Proof::from_reader(&source, &guitar, &score).unwrap_err();
            assert_eq!(error.code, "gpDynamicReader");
            assert_eq!(error.location, Some(location(0, beat)));
            score.bars[0].beats[index].dynamic = previous;
        }
    }
}
