//! Translate ordered one-staff guitar projections into one score for validation.

use std::{collections::BTreeMap, fmt::Write as _};

use librecompose_project_core::{
    BeatText, KeySignature, Rational, SpelledPitch, TimeSignature, Tuning, WrittenValue,
};
use serde::{Deserialize, Deserializer, de::Error};

use crate::Stop;

use super::super::{
    CANDIDATE_LIMIT, Issue, Location,
    build::{BAR_LIMIT, GpElectricSetup, GpMark},
};
use super::{
    GP_TRACK_LIMIT, MAX_PROJECTION, Pitch,
    preflight::{self, Bar as SourceBar, Gpif, Rhythm, Tempo},
    problem,
    ties::{Address, GpTies, ReaderTie, Tone},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Score {
    pub(super) tuning: Vec<u8>,
    pub(super) capo: u8,
    pub(super) program: u8,
    pub(super) bars: Vec<Bar>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Bar {
    pub(super) meter: [u8; 2],
    pub(super) pickup: bool,
    pub(super) key: i8,
    pub(super) minor: bool,
    pub(super) repeat_start: bool,
    pub(super) repeat_count: u8,
    pub(super) tempo: Vec<(u16, f64)>,
    #[serde(default)]
    pub(super) empty_placeholder: bool,
    pub(super) beats: Vec<Beat>,
    #[serde(default)]
    pub(super) second_voice: Option<Vec<Beat>>,
    #[serde(default, deserialize_with = "present")]
    pub(super) beaming_id: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub(super) beaming: Option<(u8, Vec<u8>)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Beat {
    pub(super) empty: bool,
    pub(super) base: u16,
    pub(super) dots: u8,
    pub(super) tuplet: Option<[u16; 2]>,
    pub(super) notes: Vec<Note>,
    #[serde(default)]
    pub(super) ticks: Option<[i64; 4]>,
    #[serde(default)]
    pub(super) dynamic: Option<u8>,
    #[serde(default)]
    pub(super) vibrato: Option<VibratoEvidence>,
    #[serde(default, deserialize_with = "present_pick")]
    pub(super) pick: Option<u8>,
    #[serde(default, rename = "beatText", deserialize_with = "present_beat_text")]
    pub(super) beat_text: Option<String>,
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(input).map(Some)
}

fn present_beat_text<'de, D: Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    let value = String::deserialize(input)?;
    if !value.is_empty() && BeatText::new(&value).is_err() {
        return Err(D::Error::custom("invalid GP beat text evidence"));
    }
    Ok(Some(value))
}

fn present_pick<'de, D: Deserializer<'de>>(input: D) -> Result<Option<u8>, D::Error> {
    let pick = u8::deserialize(input)?;
    if pick > 2 {
        return Err(D::Error::custom("unknown GP pick stroke evidence"));
    }
    Ok(Some(pick))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct VibratoEvidence {
    pub(super) width: u8,
    pub(super) level: u8,
    pub(super) ticks: [i64; 4],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Note {
    pub(super) string: u8,
    pub(super) fret: u8,
    pub(super) sounding: u8,
    pub(super) written: u8,
    pub(super) accidental: u8,
    pub(super) let_ring: bool,
    pub(super) palm_mute: bool,
    pub(super) dead: bool,
    pub(super) staccato: bool,
    pub(super) accentuated: u8,
    pub(super) tie: Option<ReaderTie>,
    pub(super) vibrato: Option<u8>,
    #[serde(default, deserialize_with = "super::transitions::optional_object")]
    pub(super) transition: Option<super::transitions::ReaderRelation>,
    #[serde(default, deserialize_with = "super::bends::present_object")]
    pub(super) bend: Option<super::bends::ReaderBend>,
}

impl Note {
    pub(super) fn matches_mark(&self, mark: Option<GpMark>) -> bool {
        self.let_ring == (mark == Some(GpMark::LetRing))
            && self.palm_mute == (mark == Some(GpMark::PalmMute))
            && self.dead == (mark == Some(GpMark::Dead))
            && self.staccato == (mark == Some(GpMark::Staccato))
            && self.accentuated
                == match mark {
                    Some(GpMark::Accent) => 1,
                    Some(GpMark::HeavyAccent) => 2,
                    Some(GpMark::Tenuto) => 3,
                    _ => 0,
                }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MarkProjection {
    Legacy,
    Compare,
    Preserve,
}

#[derive(Clone, Copy)]
pub(super) struct Options {
    pub marks: MarkProjection,
    pub spell_standard_tuning: bool,
    pub written_vibrato: bool,
    pub written_transitions: bool,
    pub written_bends: bool,
    pub written_pick_stroke: bool,
    pub padded_beaming: bool,
    pub written_beat_text: bool,
}

impl From<MarkProjection> for Options {
    fn from(marks: MarkProjection) -> Self {
        Self {
            marks,
            spell_standard_tuning: false,
            written_vibrato: false,
            written_transitions: false,
            written_bends: false,
            written_pick_stroke: false,
            padded_beaming: false,
            written_beat_text: false,
        }
    }
}

pub(super) struct Projection {
    pub xml: String,
    // Indexed by part, measure and generated XML measure child's ordinal.
    // Measures can include synthesized attributes and source-wide markings.
    children: Vec<Vec<Vec<Child>>>,
}

#[derive(Default)]
pub(super) struct Child {
    pub source_beat: u32,
    pub mark: Option<(GpMark, Stop, u8)>,
    pub tie: Option<Tone>,
    pub pair: Option<PairChild>,
}

pub(super) enum PairChild {
    Dynamic(Location),
    Rest(Location),
    Note { source: Location, consumed: bool },
}

impl Child {
    pub fn pair_location(&self) -> Option<Location> {
        Some(match self.pair.as_ref()? {
            PairChild::Dynamic(source)
            | PairChild::Rest(source)
            | PairChild::Note { source, .. } => *source,
        })
    }
}

impl Projection {
    pub fn source_child(&mut self, location: Location) -> Option<&mut Child> {
        self.children
            .get_mut(usize::from(location.part.checked_sub(1)?))?
            .get_mut(usize::from(location.measure.checked_sub(1)?))?
            .get_mut(location.element.checked_sub(1)? as usize)
    }

    pub fn unmatched_pair_note(&self) -> Option<Location> {
        self.children
            .iter()
            .flatten()
            .flatten()
            .find_map(|child| match child.pair {
                Some(PairChild::Note {
                    source,
                    consumed: false,
                }) => Some(source),
                _ => None,
            })
    }

    pub fn unmatched_tie(&self) -> Option<Location> {
        self.children
            .iter()
            .flatten()
            .flatten()
            .find_map(|child| child.tie.map(Tone::location))
    }

    pub fn has_unmatched_marks(&self) -> bool {
        self.children
            .iter()
            .flatten()
            .flatten()
            .any(|child| child.mark.is_some())
    }
}

pub(super) fn score_xml(
    scores: &[Score],
    source: Option<&[Gpif]>,
    options: impl Into<Options>,
    ties: Option<&GpTies>,
) -> Result<Projection, Issue> {
    let options = options.into();
    if scores.is_empty() || scores.len() > GP_TRACK_LIMIT {
        return Err(problem(
            "gpStructure",
            "A GP projection needs a bounded nonempty set of guitar tracks.",
        ));
    }
    if source.map_or(scores.len() != 1, |tracks| tracks.len() != scores.len()) {
        return Err(disagrees());
    }
    let paired = source.is_some_and(super::has_pair);
    if (options.written_beat_text || options.padded_beaming)
        && (paired
            || scores.len() != 1
            || source.is_none()
            || options.written_beat_text && options.padded_beaming)
    {
        return Err(disagrees());
    }
    let mut xml = String::from("<score-partwise version=\"4.0\"><part-list>");
    for part in 1..=scores.len() {
        let _ = write!(xml, "<score-part id=\"guitar-{part}\"><part-name>Guitar");
        if scores.len() > 1 {
            let _ = write!(xml, " {part}");
        }
        xml.push_str("</part-name></score-part>");
    }
    xml.push_str("</part-list>");
    let mut events = 0;
    let mut pickup_length = None;
    let mut ties = ties.map_or_else(BTreeMap::new, GpTies::by_address);
    let mut children = Vec::with_capacity(scores.len());
    for (index, score) in scores.iter().enumerate() {
        let part = index as u16 + 1;
        let location = Location {
            part,
            ..Location::default()
        };
        let track = source.map(|tracks| &tracks[index]);
        let supported_width = score.tuning.len() == 6
            || track.is_some_and(|track| track.checked_electric)
                && GpElectricSetup::supports_tuning(&score.tuning);
        if !supported_width || score.bars.is_empty() || score.bars.len() > BAR_LIMIT {
            return Err(problem(
                "gpStructure",
                "A GP track needs a supported string count and a bounded bar count.",
            )
            .at(location));
        }
        if track.is_some_and(|track| {
            track.tuning != score.tuning
                || track.capo != score.capo
                || track.program != score.program
                || track.bars.len() != score.bars.len()
        }) {
            return Err(disagrees().at(location));
        }
        let _ = write!(xml, "<part id=\"guitar-{part}\">");
        let mut measures = Vec::with_capacity(score.bars.len());
        let mut active_beaming = None;
        let mut active_beaming_id = None;
        for (index, bar) in score.bars.iter().enumerate() {
            let location = Location {
                staff: 1,
                voice: 1,
                measure: index as u16 + 1,
                ..location
            };
            if track.is_some_and(|track| bar.pickup != (index == 0 && track.pickup)) {
                return Err(disagrees().at(location));
            }
            events += bar
                .beats
                .iter()
                .chain(bar.second_voice.iter().flatten())
                .map(|beat| 1 + beat.notes.len())
                .sum::<usize>();
            if events > MAX_PROJECTION {
                return Err(problem(
                    "gpProjectionLimit",
                    "The GP projection exceeds its event limit.",
                )
                .at(location));
            }
            let source_bar = track.map(|track| &track.bars[index]);
            let source_second = source_bar
                .map(|raw| raw.second_voice.len())
                .filter(|&count| count != 0);
            if bar.second_voice.as_ref().map(Vec::len) != source_second {
                return Err(disagrees().at(Location {
                    voice: if paired && scores.len() > 1 { 2 } else { 1 },
                    ..location
                }));
            }
            if bar
                .beats
                .iter()
                .chain(bar.second_voice.iter().flatten())
                .any(|beat| {
                    options.written_beat_text != beat.beat_text.is_some()
                        // Check the placeholder before measure drops it from the written grid.
                        || options.padded_beaming
                            && (beat.pick.is_some()
                                || beat.vibrato.is_some()
                                || beat.dynamic.is_some()
                                || beat.ticks.is_some())
                })
                || options.written_beat_text && bar.empty_placeholder
            {
                return Err(disagrees().at(location));
            }
            if let Some(raw) = source_bar.filter(|_| paired || options.padded_beaming) {
                let beaming_issue = || {
                    problem(
                        if paired {
                            "gpPairReaderBeaming"
                        } else {
                            "gpReaderBeaming"
                        },
                        "The GP reader changed the checked beaming rule.",
                    )
                    .at(location)
                };
                if options.padded_beaming && raw.beaming.is_none() {
                    return Err(beaming_issue());
                }
                if let Some((base, groups)) = &raw.beaming {
                    active_beaming = raw.beaming.as_ref();
                    let group_id = groups
                        .iter()
                        .map(u8::to_string)
                        .collect::<Vec<_>>()
                        .join("_");
                    active_beaming_id = Some(format!(
                        "{}_{}__{base}_{group_id}",
                        raw.meter[0], raw.meter[1]
                    ));
                }
                if bar.beaming.as_ref() != active_beaming || bar.beaming_id != active_beaming_id {
                    return Err(beaming_issue());
                }
            } else if bar.beaming.is_some() || bar.beaming_id.is_some() {
                return Err(disagrees().at(location));
            }
            let source = source_bar.map(|bar| SourceMeasure { bar, paired });
            let (children, length) = measure(
                &mut xml, score, location, bar, source, options, &mut ties,
            )
            .map_err(|issue| {
                if issue.location.is_some() {
                    issue
                } else {
                    issue.at(location)
                }
            })?;
            if bar.pickup
                && pickup_length
                    .replace(length)
                    .is_some_and(|first| first != length)
            {
                return Err(problem(
                    "gpPickupGrid",
                    "GP guitars must share one exact pickup length.",
                )
                .at(location));
            }
            measures.push(children);
            if xml.len() > CANDIDATE_LIMIT {
                return Err(problem(
                    "gpProjectionLimit",
                    "The GP projection exceeded its 16 MiB envelope.",
                )
                .at(location));
            }
        }
        xml.push_str("</part>");
        children.push(measures);
    }
    xml.push_str("</score-partwise>");
    if xml.len() > CANDIDATE_LIMIT {
        return Err(problem(
            "gpProjectionLimit",
            "The GP projection exceeded its 16 MiB envelope.",
        ));
    }
    if let Some((_, tone)) = ties.first_key_value() {
        return Err(tie_disagrees(tone.location()));
    }
    Ok(Projection { xml, children })
}

struct SourceMeasure<'a> {
    bar: &'a SourceBar,
    paired: bool,
}

fn measure(
    xml: &mut String,
    score: &Score,
    location: Location,
    bar: &Bar,
    source: Option<SourceMeasure<'_>>,
    options: Options,
    ties: &mut BTreeMap<Address, Tone>,
) -> Result<(Vec<Child>, Rational), Issue> {
    let Options {
        marks,
        spell_standard_tuning,
        written_vibrato,
        written_transitions,
        written_bends,
        written_pick_stroke,
        padded_beaming,
        written_beat_text,
    } = options;
    let paired = source.as_ref().is_some_and(|source| source.paired);
    let source = source.map(|source| source.bar);
    let beats = if source.is_some_and(|source| source.blank) {
        if !bar.empty_placeholder
            || !matches!(bar.beats.as_slice(), [beat] if beat.empty
                && beat.rhythm() == (Rhythm { base: 4, dots: 0, tuplet: None })
                && beat.notes.is_empty())
        {
            return Err(problem(
                "gpReaderDisagrees",
                "The pinned GP reader did not return one plain placeholder for the blank source bar.",
            ));
        }
        // The placeholder was counted by both bounded projection passes.
        // Emit an attributes-only measure and keep its nominal grid position.
        &[]
    } else {
        &bar.beats[..]
    };
    if padded_beaming && bar.empty_placeholder != source.is_some_and(|source| source.blank) {
        return Err(disagrees());
    }
    if source.is_some_and(|source| {
        source.meter != bar.meter
            || source.key != bar.key
            || source.minor != bar.minor
            || source.beats.len() != beats.len()
            || (source.repeat_start, source.repeat_count) != (bar.repeat_start, bar.repeat_count)
    }) {
        return Err(disagrees());
    }
    let second = bar.second_voice.as_deref().unwrap_or_default();
    let raw_second = source.map_or(&[][..], |raw| &raw.second_voice);
    let has_second = !second.is_empty();
    let raw_first = source.map(|source| source.beats.as_slice());
    let lanes = [(beats, raw_first), (second, Some(raw_second))];
    let meter = TimeSignature::new(bar.meter[0], bar.meter[1])
        .map_err(|error| problem("gpMeter", error.to_string()))?;
    let key = KeySignature::new(bar.key).map_err(|error| problem("gpKey", error.to_string()))?;
    let lane_values = |beats: &[Beat], voice| {
        beats
            .iter()
            .enumerate()
            .map(|(index, beat)| {
                let at = Location {
                    voice,
                    element: index as u32 + 1,
                    ..location
                };
                if beat.empty {
                    return Err(problem(
                        "gpEmptyBeat",
                        "The GP reader left an implicit empty beat.",
                    )
                    .at(at));
                }
                beat.rhythm().written_value().map_err(|issue| issue.at(at))
            })
            .collect::<Result<Vec<_>, _>>()
    };
    let values = [lane_values(beats, 1)?, lane_values(second, 2)?];
    let total = values[0]
        .iter()
        .try_fold(Rational::ZERO, |total, (value, _)| {
            total
                .checked_add(value.length().value())
                .ok_or_else(duration_limit)
        })?;
    let nominal = meter.nominal_length().value();
    let length = if bar.pickup { total } else { nominal };
    if total > nominal {
        return Err(problem(
            "gpBarOverflow",
            format!("GP notes and rests end at quarter {total} in a bar of length {nominal}."),
        ));
    }
    let first_bar = location.measure == 1;
    let master_part = location.part == 1;
    // Every reader track must agree with the source master tempo. Only the
    // first emitted part writes the checked conductor marks.
    let mut tempos = tempos(bar, source, first_bar)?;
    if !master_part {
        tempos.clear();
    }
    let tempo_positions = tempos
        .iter()
        .map(|tempo| tempo.ratio.checked_mul(length).ok_or_else(duration_limit))
        .collect::<Result<Vec<_>, _>>()?;
    let divisions = values
        .iter()
        .flatten()
        .map(|(value, _)| value.length().value().denominator())
        .chain(
            tempo_positions
                .iter()
                .map(|position| position.denominator()),
        )
        .try_fold(1, common_denominator)?;
    // These values come from bounded integers and static names. Formatting to a
    // String is infallible and never interpolates source text as XML markup.
    let _ = write!(
        xml,
        "<measure number=\"{}\"{}><attributes><divisions>{divisions}</divisions><key><fifths>{}</fifths><mode>{}</mode></key><time><beats>{}</beats><beat-type>{}</beat-type></time>",
        location.measure,
        if bar.pickup { " implicit=\"yes\"" } else { "" },
        bar.key,
        if bar.minor { "minor" } else { "major" },
        bar.meter[0],
        bar.meter[1]
    );
    if first_bar {
        // For the checked standard setups, the open strings keep conventional
        // spellings independently of the written key and note spellings.
        let standard = (paired || spell_standard_tuning).then(Tuning::standard_guitar);
        let mut open_pitches = standard
            .as_ref()
            .map(|tuning| tuning.open_strings().iter().rev().copied());
        if open_pitches
            .as_ref()
            .is_some_and(|pitches| pitches.len() != score.tuning.len())
        {
            return Err(disagrees());
        }
        let _ = write!(
            xml,
            "<clef><sign>G</sign><line>2</line><clef-octave-change>-1</clef-octave-change></clef><staff-details><staff-lines>{}</staff-lines>",
            score.tuning.len()
        );
        for (index, midi) in score.tuning.iter().rev().enumerate() {
            let pitch = if let Some(pitches) = &mut open_pitches {
                pitch_value(
                    pitches
                        .next()
                        .filter(|pitch| pitch.midi() == *midi)
                        .ok_or_else(disagrees)?,
                )
            } else {
                infer_pitch(key, *midi, 0)?
            };
            let Pitch {
                step,
                alter,
                octave,
            } = pitch;
            let _ = write!(
                xml,
                "<staff-tuning line=\"{}\"><tuning-step>{step}</tuning-step><tuning-alter>{alter}</tuning-alter><tuning-octave>{octave}</tuning-octave></staff-tuning>",
                index + 1
            );
        }
        let _ = write!(
            xml,
            "<capo>{}</capo></staff-details><transpose><diatonic>0</diatonic><chromatic>0</chromatic><octave-change>-1</octave-change></transpose>",
            score.capo
        );
    }
    xml.push_str("</attributes>");
    let mut children = vec![Child::default()];
    if master_part && bar.repeat_start {
        children.push(Child::default());
        xml.push_str("<barline location=\"left\"><repeat direction=\"forward\"/></barline>");
    }
    for (tempo, position) in tempos.iter().zip(tempo_positions) {
        children.push(Child::default());
        let offset = units(position, divisions)?;
        let _ = write!(
            xml,
            "<direction><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>{}</per-minute></metronome></direction-type><offset>{offset}</offset></direction>",
            tempo.bpm
        );
    }
    if paired {
        let mut scoped = BTreeMap::new();
        for (index, ((lane, raw), values)) in lanes.iter().zip(&values).enumerate() {
            if index == 1 && !has_second {
                break;
            }
            let mut onset = Rational::ZERO;
            let voice = index as u8 + 1;
            let raw = raw.ok_or_else(disagrees)?;
            for (ordinal, ((beat, raw), (value, _))) in lane.iter().zip(raw).zip(values).enumerate()
            {
                let at = Location {
                    voice,
                    element: ordinal as u32 + 1,
                    ..location
                };
                let length = value.length().value();
                let start = super::pair::ticks(onset).ok_or_else(|| disagrees().at(at))?;
                let duration = super::pair::ticks(length).ok_or_else(|| disagrees().at(at))?;
                let dynamic = raw.dynamic.ok_or_else(|| disagrees().at(at))?;
                if beat.ticks != Some([start, duration, start, duration])
                    || beat.dynamic != Some(dynamic as u8)
                    || raw.rhythm != beat.rhythm()
                    || raw.notes.len() != beat.notes.len()
                {
                    return Err(disagrees().at(at));
                }
                if has_second {
                    scoped.insert((onset, voice), (at, dynamic));
                }
                onset = onset.checked_add(length).ok_or_else(duration_limit)?;
            }
            if onset != nominal {
                return Err(disagrees().at(Location { voice, ..location }));
            }
        }
        for ((onset, voice), (at, dynamic)) in scoped {
            children.push(Child {
                source_beat: at.element,
                pair: Some(PairChild::Dynamic(at)),
                ..Child::default()
            });
            let offset = units(onset, divisions)?;
            let dynamic = dynamic.gp_xml();
            let _ = write!(
                xml,
                "<direction><direction-type><dynamics><{dynamic}/></dynamics></direction-type><offset>{offset}</offset><voice>{voice}</voice></direction>"
            );
        }
    }

    for (voice_index, ((beats, raw), values)) in lanes.into_iter().zip(values).enumerate() {
        let voice = voice_index as u8 + 1;
        if voice == 2 && has_second {
            children.push(Child::default());
            let backup = units(length, divisions)?;
            let _ = write!(xml, "<backup><duration>{backup}</duration></backup>");
        }
        let mut onset = Rational::ZERO;
        for (beat_index, (beat, (value, name))) in beats.iter().zip(values).enumerate() {
            let beat_ordinal = beat_index as u32 + 1;
            let location = Location {
                element: beat_ordinal,
                voice,
                ..location
            };
            if written_pick_stroke != beat.pick.is_some()
                || written_vibrato != beat.vibrato.is_some()
                || beat
                    .notes
                    .iter()
                    .any(|note| written_vibrato != note.vibrato.is_some())
                || beat
                    .notes
                    .iter()
                    .any(|note| written_bends != note.bend.is_some())
            {
                return Err(disagrees().at(location));
            }
            let raw = raw.map(|lane| &lane[beat_index]);
            if !paired
                && raw.is_some_and(|raw| {
                    raw.rhythm != beat.rhythm() || raw.notes.len() != beat.notes.len()
                })
            {
                return Err(disagrees().at(location));
            }
            if (written_beat_text || padded_beaming)
                && (beat.dynamic.is_some()
                    || beat
                        .notes
                        .iter()
                        .any(|note| note.transition.is_some() || note.accidental > 6))
            {
                return Err(disagrees().at(location));
            }
            if written_beat_text {
                let expected = raw
                    .and_then(|beat| beat.beat_text.as_ref())
                    .map_or("", BeatText::as_str);
                let length = value.length().value();
                let start = super::pair::ticks(onset).ok_or_else(|| disagrees().at(location))?;
                let duration =
                    super::pair::ticks(length).ok_or_else(|| disagrees().at(location))?;
                if beat.beat_text.as_deref() != Some(expected)
                    || !expected.is_empty() && beat.notes.len() != 1
                    || beat.ticks != Some([start, duration, start, duration])
                {
                    return Err(disagrees().at(location));
                }
                onset = onset.checked_add(length).ok_or_else(duration_limit)?;
            }
            if !has_second && let Some(dynamic) = raw.and_then(|raw| raw.dynamic) {
                children.push(Child {
                    source_beat: beat_ordinal,
                    pair: paired.then_some(PairChild::Dynamic(location)),
                    ..Child::default()
                });
                let dynamic = dynamic.gp_xml();
                let _ = write!(
                    xml,
                    "<direction><direction-type><dynamics><{dynamic}/></dynamics></direction-type></direction>"
                );
            }
            let duration = units(value.length().value(), divisions)?;
            if beat.notes.is_empty() {
                children.push(Child {
                    source_beat: beat_ordinal,
                    pair: paired.then_some(PairChild::Rest(location)),
                    ..Child::default()
                });
                xml.push_str("<note><rest/>");
                value_xml(xml, value, name, duration, voice);
                xml.push_str("</note>");
            }
            // A chord can be reordered by the reader. Each physical string
            // selects exactly one independent source tone in this beat.
            let marked_chord = marks != MarkProjection::Legacy
                && (beat.notes.iter().any(|note| !note.matches_mark(None))
                    || raw.is_some_and(|beat| beat.notes.iter().any(|note| note.mark.is_some())));
            let tied_chord = beat.notes.iter().any(|note| note.tie.is_some())
                || raw.is_some_and(|beat| beat.notes.iter().any(|note| note.tie.is_present()));
            let paired_chord = paired && beat.notes.len() == 2;
            if paired_chord
                && beat
                    .notes
                    .iter()
                    .any(|note| note.accidental > 6 || note.transition.is_some())
            {
                return Err(disagrees().at(location));
            }
            let by_string = paired_chord
                || marked_chord
                || tied_chord
                || written_vibrato
                || written_transitions
                || written_bends
                || written_pick_stroke
                || padded_beaming
                || written_beat_text;
            let mut source_by_string = [None; GpElectricSetup::MAX_STRINGS];
            if by_string && let Some(raw) = raw {
                for tone in &raw.notes {
                    let slot = tone
                        .physical_string(score.tuning.len())
                        .and_then(|string| string.checked_sub(1))
                        .and_then(|index| source_by_string.get_mut(usize::from(index)))
                        .ok_or_else(|| {
                            problem(
                                "gpString",
                                "A GP chord tone addresses an unavailable source string.",
                            )
                            .at(location)
                        })?;
                    if slot.replace(tone).is_some() {
                        return Err(problem(
                            "gpStringConflict",
                            "A GP chord assigns two source tones to the same string.",
                        )
                        .at(location));
                    }
                }
            }
            for (note_index, note) in beat.notes.iter().enumerate() {
                let source_note = match (by_string, raw) {
                    (_, None) => None,
                    (false, Some(raw)) => Some(&raw.notes[note_index]),
                    (true, Some(_)) => Some(
                        note.string
                            .checked_sub(1)
                            .and_then(|index| source_by_string.get_mut(usize::from(index)))
                            .and_then(Option::take)
                            .ok_or_else(|| {
                                problem(
                                    "gpFingeringConflict",
                                    "A GP reader chord tone has no matching source string.",
                                )
                                .at(location)
                            })?,
                    ),
                };
                let pitch = written_note(score, key, note, source_note)
                    .map_err(|issue| issue.at(location))?;
                if paired && infer_pitch(key, note.written, note.accidental).ok() != Some(pitch) {
                    return Err(problem(
                        "gpPairSpelling",
                        "The GP reader changed the explicit spelling.",
                    )
                    .at(location));
                }
                let mark = source_note.and_then(|tone| tone.mark);
                if marks != MarkProjection::Legacy
                    && (source_note.is_none() || !note.matches_mark(mark))
                {
                    return Err(problem(
                        "gpReaderDisagrees",
                        "The pinned GP reader changed a mark on a source tone.",
                    )
                    .at(location));
                }
                let tie = ties.remove(&Address::new(location, note.string));
                match (tie, note.tie) {
                    (Some(raw), Some(reader)) if raw.matches_reader(reader) => {}
                    (None, None) => {}
                    _ => return Err(tie_disagrees(location)),
                }
                children.push(Child {
                    source_beat: beat_ordinal,
                    tie,
                    pair: paired.then_some(PairChild::Note {
                        source: location,
                        consumed: false,
                    }),
                    mark: mark
                        .filter(|_| marks == MarkProjection::Preserve)
                        .map(|kind| {
                            (
                                kind,
                                Stop {
                                    string: note.string,
                                    fret: note.fret,
                                },
                                note.written,
                            )
                        }),
                });
                let Pitch {
                    step,
                    alter,
                    octave,
                } = pitch;
                xml.push_str("<note>");
                if note_index != 0 {
                    xml.push_str("<chord/>");
                }
                let _ = write!(
                    xml,
                    "<pitch><step>{step}</step><alter>{alter}</alter><octave>{octave}</octave></pitch>"
                );
                value_xml(xml, value, name, duration, voice);
                let _ = write!(
                    xml,
                    "<notations><technical><string>{}</string><fret>{}</fret></technical></notations></note>",
                    note.string, note.fret
                );
            }
            if paired_chord && source_by_string.iter().any(Option::is_some) {
                return Err(disagrees().at(location));
            }
        }
    }
    if master_part && bar.repeat_count != 0 {
        children.push(Child::default());
        let _ = write!(
            xml,
            "<barline location=\"right\"><repeat direction=\"backward\" times=\"{}\"/></barline>",
            bar.repeat_count
        );
    }
    xml.push_str("</measure>");
    Ok((children, length))
}

pub(super) fn normalize_gp5_tempo(score: &mut Score, opening: Option<u16>) -> Result<(), Issue> {
    let Some((first, later)) = score.bars.split_first_mut() else {
        return Err(disagrees());
    };
    let expected = (opening.unwrap_or(120), 0.0);
    if later.iter().any(|bar| !bar.tempo.is_empty())
        || first.tempo.is_empty()
        || first.tempo.iter().any(|tempo| *tempo != expected)
    {
        return Err(disagrees());
    }
    first.tempo.clear();
    if let Some(bpm) = opening {
        first.tempo.push((bpm, 0.0));
    }
    Ok(())
}

fn tempos(bar: &Bar, source: Option<&SourceBar>, first: bool) -> Result<Vec<Tempo>, Issue> {
    if let Some(source) = source {
        // alphaTab inserts a default when GPIF omits tempo. Compare only the
        // authored source positions, then use their exact decimal rationals.
        let authored = |tempo: &Tempo| {
            let ratio = tempo.ratio.numerator() as f64 / tempo.ratio.denominator() as f64;
            (tempo.bpm, ratio)
        };
        let default = (first
            && source
                .tempos
                .first()
                .is_none_or(|tempo| tempo.ratio != Rational::ZERO))
        .then(|| (source.tempos.first().map_or(120, |tempo| tempo.bpm), 0.0));
        // The reader appends one synthetic opening mark at the first bar's
        // initial rate when that bar has no authored mark at onset zero.
        if !source
            .tempos
            .iter()
            .map(authored)
            .chain(default)
            .eq(bar.tempo.iter().copied())
        {
            return Err(disagrees());
        }
        return Ok(source
            .tempos
            .iter()
            .map(|mark| Tempo {
                ratio: mark.ratio,
                bpm: mark.bpm,
            })
            .collect());
    }
    let mut tempos: Vec<Tempo> = Vec::new();
    for &(bpm, ratio) in &bar.tempo {
        let ratio = preflight::decimal_ratio(&ratio.to_string())?;
        if !tempos
            .iter()
            .any(|tempo| (tempo.bpm, tempo.ratio) == (bpm, ratio))
        {
            tempos.push(Tempo { ratio, bpm });
        }
    }
    Ok(tempos)
}

pub(super) fn written_note(
    score: &Score,
    key: KeySignature,
    note: &Note,
    source: Option<&preflight::Note>,
) -> Result<Pitch, Issue> {
    let tuning = note
        .string
        .checked_sub(1)
        .and_then(|index| score.tuning.get(usize::from(index)))
        .ok_or_else(|| problem("gpString", "A GP note addresses an unavailable string."))?;
    let sounding = u16::from(*tuning) + u16::from(score.capo) + u16::from(note.fret);
    if sounding != u16::from(note.sounding) || sounding + 12 != u16::from(note.written) {
        return Err(problem(
            "gpFingeringConflict",
            "The GP reader pitch disagrees with source tuning, capo or fingering.",
        ));
    }
    let Some(source) = source else {
        return infer_pitch(key, note.written, note.accidental);
    };
    if source.physical_string(score.tuning.len()) != Some(note.string)
        || source.fret != note.fret
        || source.midi.is_some_and(|midi| midi != note.sounding)
    {
        return Err(problem(
            "gpFingeringConflict",
            "An encoded GP pitch or position disagrees with the source fingering.",
        ));
    }
    if source
        .concert
        .map(Pitch::midi)
        .transpose()?
        .is_some_and(|midi| midi != note.sounding)
        || source
            .written
            .map(Pitch::midi)
            .transpose()?
            .is_some_and(|midi| midi != note.written)
    {
        return Err(problem(
            "gpPitchConflict",
            "Encoded GP concert or written pitch contradicts the guitar stop.",
        ));
    }
    if let (Some(concert), Some(written)) = (source.concert, source.written)
        && (concert.step, concert.alter) != (written.step, written.alter)
    {
        return Err(problem(
            "gpSpellingConflict",
            "Written and concert GP spellings disagree under octave transposition.",
        ));
    }
    source
        .written
        .map_or_else(|| infer_pitch(key, note.written, note.accidental), Ok)
}

fn infer_pitch(key: KeySignature, midi: u8, force: u8) -> Result<Pitch, Issue> {
    let automatic = key
        .spell(midi)
        .ok_or_else(|| problem("gpPitch", "A GP pitch is outside the MIDI range."))?;
    let forced = match force {
        2 => Some(0),
        3 => Some(1),
        4 => Some(2),
        5 => Some(-1),
        6 => Some(-2),
        _ => None,
    };
    let automatic = pitch_value(automatic);
    if let Some(alter) = forced {
        let octave = automatic.octave;
        for octave in [octave, octave - 1, octave + 1] {
            for step in ['C', 'D', 'E', 'F', 'G', 'A', 'B'] {
                let pitch = Pitch {
                    step,
                    alter,
                    octave,
                };
                if pitch.midi().ok() == Some(midi) {
                    return Ok(pitch);
                }
            }
        }
        return Err(problem(
            "gpAccidental",
            "The GP pitch cannot use its requested accidental.",
        ));
    }
    Ok(automatic)
}

fn pitch_value(pitch: SpelledPitch) -> Pitch {
    use librecompose_project_core::{Alteration, Step};
    let step = match pitch.step() {
        Step::A => 'A',
        Step::B => 'B',
        Step::C => 'C',
        Step::D => 'D',
        Step::E => 'E',
        Step::F => 'F',
        Step::G => 'G',
    };
    let alter = match pitch.alteration() {
        Alteration::DoubleFlat => -2,
        Alteration::Flat => -1,
        Alteration::Natural => 0,
        Alteration::Sharp => 1,
        Alteration::DoubleSharp => 2,
    };
    Pitch {
        step,
        alter,
        octave: pitch.octave(),
    }
}

impl Beat {
    pub(super) fn rhythm(&self) -> Rhythm {
        Rhythm {
            base: self.base,
            dots: self.dots,
            tuplet: self.tuplet,
        }
    }
}

fn value_xml(xml: &mut String, value: WrittenValue, name: &str, duration: i64, voice: u8) {
    let _ = write!(
        xml,
        "<duration>{duration}</duration><voice>{voice}</voice><type>{name}</type>"
    );
    for _ in 0..value.dots() {
        xml.push_str("<dot/>");
    }
    if let Some(tuplet) = value.tuplet() {
        let _ = write!(
            xml,
            "<time-modification><actual-notes>{}</actual-notes><normal-notes>{}</normal-notes></time-modification>",
            tuplet.actual(),
            tuplet.normal()
        );
    }
}

fn common_denominator(left: u64, right: u64) -> Result<u64, Issue> {
    let mut a = left;
    let mut b = right;
    while b != 0 {
        (a, b) = (b, a % b);
    }
    (left / a)
        .checked_mul(right)
        .filter(|divisions| *divisions <= 1_000_000)
        .ok_or_else(duration_limit)
}

fn units(value: Rational, divisions: u64) -> Result<i64, Issue> {
    value
        .numerator()
        .checked_mul((divisions / value.denominator()) as i64)
        .ok_or_else(duration_limit)
}

fn tie_disagrees(location: Location) -> Issue {
    problem(
        "gpReaderDisagrees",
        "The pinned GP reader changed an ordinary tie endpoint or its reciprocal link.",
    )
    .at(location)
}

fn disagrees() -> Issue {
    problem(
        "gpReaderDisagrees",
        "The pinned GP reader changed source notation during normalization.",
    )
}

fn duration_limit() -> Issue {
    problem(
        "gpRhythmLimit",
        "GP rhythms and tempo positions exceed the exact timing budget.",
    )
}

#[cfg(test)]
mod tests {
    use crate::import::{SourceFormat, archive::Archive, xml};

    use super::*;

    const MIXED: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tests/fixtures/import/palm-mute/mixed.gp"
    ));

    fn reader_note(string: u8, sounding: u8, mark: Option<GpMark>) -> Note {
        Note {
            string,
            fret: 0,
            sounding,
            written: sounding + 12,
            accidental: 0,
            let_ring: mark == Some(GpMark::LetRing),
            palm_mute: mark == Some(GpMark::PalmMute),
            dead: false,
            staccato: false,
            accentuated: 0,
            tie: None,
            vibrato: None,
            transition: None,
            bend: None,
        }
    }

    fn quarter(notes: Vec<Note>) -> Beat {
        Beat {
            empty: false,
            base: 4,
            dots: 0,
            tuplet: None,
            ticks: None,
            dynamic: None,
            vibrato: None,
            pick: None,
            beat_text: None,
            notes,
        }
    }

    #[test]
    fn pick_stroke_reader_field_distinguishes_omission_from_explicit_none() {
        let decode = |field: &str| {
            serde_json::from_str::<Beat>(&format!(
                r#"{{"empty":false,"base":4,"dots":0,"tuplet":null,"notes":[]{field}}}"#
            ))
        };
        assert_eq!(decode("").unwrap().pick, None);
        for value in 0..=2 {
            assert_eq!(
                decode(&format!(r#","pick":{value}"#)).unwrap().pick,
                Some(value)
            );
        }
        for value in [
            "null",
            "-1",
            "3",
            "1.0",
            "true",
            r#""1""#,
            "[]",
            "{}",
            "0,\"pick\":1",
        ] {
            assert!(decode(&format!(r#","pick":{value}"#)).is_err(), "{value}");
        }
    }

    #[test]
    fn beat_text_reader_field_distinguishes_omission_from_explicit_empty() {
        let decode = |field: &str| {
            serde_json::from_str::<Beat>(&format!(
                r#"{{"empty":false,"base":4,"dots":0,"tuplet":null,"notes":[]{field}}}"#
            ))
        };
        assert_eq!(decode("").unwrap().beat_text, None);
        assert_eq!(
            decode(r#","beatText":"""#).unwrap().beat_text.as_deref(),
            Some("")
        );
        assert_eq!(
            decode(r#","beatText":"grad""#)
                .unwrap()
                .beat_text
                .as_deref(),
            Some("grad")
        );
        for field in [
            r#","beatText":null"#,
            r#","beatText":1"#,
            r#","beatText":{}"#,
            r#","beatText":"a","beatText":"""#,
            r#","beatText":"<b>""#,
            r#","beatText":" a""#,
            r#","beatText":"a\u202eb""#,
        ] {
            assert!(decode(field).is_err(), "{field}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn checked_transition_chords_follow_physical_strings_after_reader_reordering() {
        use crate::import::{Source, parse_musicxml};

        use super::super::{SCORE_PATH, alpha_tab, canonical_zip, restore_source_locations};

        const SIBLING: &[u8] =
            include_bytes!("../../../../../../tests/fixtures/import/transitions/sibling-shift.gp");
        const UNISON: &[u8] = include_bytes!(
            "../../../../../../tests/fixtures/import/transitions/sibling-vibrato.gp"
        );
        for (bytes, mode, beat, stops) in [
            (SIBLING, "transitions", 0, [(1, 0, 76), (6, 0, 52)]),
            (UNISON, "transitionsVibrato", 3, [(1, 0, 76), (2, 5, 76)]),
        ] {
            let zip = Archive::read_gp(bytes).unwrap();
            let gpif = zip.get(SCORE_PATH).unwrap();
            let tree = xml::read_tree(gpif).unwrap();
            let raw = preflight::check(&tree, SourceFormat::Gp7).unwrap();
            let mut reader = alpha_tab("gpif", &canonical_zip(gpif).unwrap(), Some(mode)).unwrap();
            let chord = &mut reader[0].bars[0].beats[beat].notes;
            assert_ne!(chord[0].string, 1);
            chord.reverse();
            assert_eq!(chord[0].string, 1);

            let location = Location {
                part: 1,
                staff: 1,
                voice: 1,
                measure: 1,
                element: beat as u32 + 1,
            };
            let options = Options {
                written_transitions: true,
                written_vibrato: mode == "transitionsVibrato",
                ..MarkProjection::Compare.into()
            };
            if !options.written_vibrato {
                let issue = score_xml(&reader, Some(&raw), MarkProjection::Compare, None)
                    .err()
                    .unwrap();
                assert_eq!(issue.code, "gpFingeringConflict");
                assert_eq!(issue.location, Some(location));
            }
            let mut rendered = score_xml(&reader, Some(&raw), options, None).ok().unwrap();
            let source = Source::new(SourceFormat::Gp7, "chord.gp", bytes);
            let mut candidate = parse_musicxml(source, rendered.xml.as_bytes());
            restore_source_locations(&mut candidate, &mut rendered, false);
            let score = candidate.score.unwrap();
            let chord = &score.parts[0].staves[0].voices[&1][beat].notes;
            assert_eq!(chord.len(), stops.len());
            for (string, fret, midi) in stops {
                let note = chord
                    .iter()
                    .find(|tone| tone.stop == Some(Stop { string, fret }))
                    .unwrap();
                assert_eq!(note.location, location);
                assert_eq!(note.written.unwrap().spelled().unwrap().midi(), midi);
            }
        }
    }

    #[test]
    fn reader_tie_edges_must_be_reciprocal_and_keep_the_exact_owners() {
        use serde_json::json;

        let zip = Archive::read_gp(MIXED).unwrap();
        let xml = std::str::from_utf8(zip.get("Content/score.gpif").unwrap())
            .unwrap()
            .replace("<LetRing />", r#"<Tie origin="true" destination="false"/>"#)
            .replace("<Notes>2</Notes>", "<Notes>3 2</Notes>")
            .replace("<Notes>3</Notes>", "<Notes>2</Notes>");
        let (body, end) = xml.rsplit_once("</Note></Notes>").unwrap();
        let tied = format!(r#"{body}<Tie origin="false" destination="true"/></Note></Notes>{end}"#);
        let source = crate::import::Source {
            version: Some("8.1.4".into()),
            ..crate::import::Source::new(SourceFormat::Gp8, "fixture.gp", tied.as_bytes())
        };
        let tree = xml::read_tree(tied.as_bytes()).unwrap();
        let raw = preflight::check(&tree, source.format).unwrap();
        let proof = GpTies::from_source(&source, &raw).unwrap().unwrap();
        let endpoint = |beat, string| json!({"part":1, "staff":1, "voice":1, "measure":1, "beat":beat, "string":string});
        let origin = |next| {
            serde_json::from_value(json!({
                "origin": true, "destination": false, "previous": null, "next": next
            }))
            .unwrap()
        };
        let destination = |previous| {
            serde_json::from_value(json!({
                "origin": false, "destination": true, "previous": previous, "next": null
            }))
            .unwrap()
        };
        let good_head = origin(endpoint(2, 1));
        let good_tail = destination(endpoint(1, 1));

        let mut read = [Score {
            tuning: vec![64, 59, 55, 50, 45, 40],
            capo: 0,
            program: 24,
            bars: vec![Bar {
                meter: [4, 4],
                pickup: false,
                key: 1,
                minor: false,
                repeat_start: false,
                repeat_count: 0,
                tempo: vec![(120, 0.0)],
                empty_placeholder: false,
                second_voice: None,
                beaming_id: None,
                beaming: None,
                beats: vec![
                    quarter(vec![
                        reader_note(1, 64, None),
                        reader_note(6, 40, Some(GpMark::PalmMute)),
                    ]),
                    quarter(vec![reader_note(2, 59, None), reader_note(1, 64, None)]),
                    quarter(vec![reader_note(2, 59, None)]),
                    quarter(vec![]),
                ],
            }],
        }];
        let render =
            |read: &[Score]| score_xml(read, Some(&raw), MarkProjection::Preserve, Some(&proof));
        for (head, tail) in [
            (None, Some(good_tail)),
            (Some(good_head), None),
            (Some(origin(endpoint(2, 2))), Some(good_tail)),
            (Some(origin(endpoint(3, 1))), Some(good_tail)),
            (Some(good_head), Some(destination(endpoint(1, 6)))),
            (Some(good_head), Some(origin(endpoint(1, 1)))),
        ] {
            read[0].bars[0].beats[0].notes[0].tie = head;
            read[0].bars[0].beats[1].notes[1].tie = tail;
            let issue = render(&read).err().unwrap();
            assert_eq!(issue.code, "gpReaderDisagrees");
            assert!(matches!(issue.location.unwrap().element, 1 | 2));
        }
        read[0].bars[0].beats[0].notes[0].tie = Some(good_head);
        read[0].bars[0].beats[1].notes[1].tie = Some(good_tail);
        assert!(render(&read).is_ok());

        read[0].bars[0].beats[1].notes[0].tie = Some(good_tail);
        assert_eq!(render(&read).err().unwrap().code, "gpReaderDisagrees");
        read[0].bars[0].beats[1].notes[0].tie = None;
        let untied = tied
            .replace(r#"<Tie origin="true" destination="false"/>"#, "")
            .replace(r#"<Tie origin="false" destination="true"/>"#, "");
        let untied =
            preflight::check(&xml::read_tree(untied.as_bytes()).unwrap(), source.format).unwrap();
        let issue = score_xml(&read, Some(&untied), MarkProjection::Preserve, None)
            .err()
            .unwrap();
        assert_eq!(issue.code, "gpReaderDisagrees");
        assert_eq!(issue.location.unwrap().element, 1);
    }

    #[test]
    fn exact_reader_mark_comparison_survives_reordered_chord_children() {
        let zip = Archive::read_gp(MIXED).unwrap();
        let tree = xml::read_tree(zip.get("Content/score.gpif").unwrap()).unwrap();
        let source = preflight::check(&tree, SourceFormat::Gp8).unwrap();
        let track = &source[0];
        assert_eq!(
            track.bars[0].beats[0].notes[0].physical_string(track.tuning.len()),
            Some(6)
        );
        // The reader projection here orders the high tone first. The raw
        // exercise references the low tone first.
        let mut read = [Score {
            tuning: vec![64, 59, 55, 50, 45, 40],
            capo: 0,
            program: 24,
            bars: vec![Bar {
                meter: [4, 4],
                pickup: false,
                key: 1,
                minor: false,
                repeat_start: false,
                repeat_count: 0,
                tempo: vec![(120, 0.0)],
                empty_placeholder: false,
                second_voice: None,
                beaming_id: None,
                beaming: None,
                beats: vec![
                    quarter(vec![
                        reader_note(1, 64, Some(GpMark::LetRing)),
                        reader_note(6, 40, Some(GpMark::PalmMute)),
                    ]),
                    quarter(vec![reader_note(2, 59, None)]),
                    quarter(vec![reader_note(1, 64, None)]),
                    quarter(vec![]),
                ],
            }],
        }];
        let location = |element| Location {
            part: 1,
            staff: 1,
            voice: 1,
            measure: 1,
            element,
        };
        let mut projected = score_xml(&read, Some(&source), MarkProjection::Preserve, None)
            .ok()
            .unwrap();
        let high = projected.source_child(location(2)).unwrap();
        assert_eq!(high.source_beat, 1);
        assert_eq!(
            high.mark,
            Some((GpMark::LetRing, Stop { string: 1, fret: 0 }, 76))
        );
        let low = projected.source_child(location(3)).unwrap();
        assert_eq!(low.source_beat, 1);
        assert_eq!(
            low.mark,
            Some((GpMark::PalmMute, Stop { string: 6, fret: 0 }, 52))
        );

        for (high, low) in [
            ((false, false), (false, true)),
            ((true, false), (false, false)),
            ((false, true), (true, false)),
            ((true, true), (false, true)),
            ((true, false), (true, true)),
        ] {
            let chord = &mut read[0].bars[0].beats[0].notes;
            (chord[0].let_ring, chord[0].palm_mute) = high;
            (chord[1].let_ring, chord[1].palm_mute) = low;
            let issue = score_xml(&read, Some(&source), MarkProjection::Preserve, None)
                .err()
                .unwrap();
            assert_eq!(issue.code, "gpReaderDisagrees");
            assert_eq!(issue.location, Some(location(1)));
        }
        let chord = &mut read[0].bars[0].beats[0].notes;
        (chord[0].let_ring, chord[0].palm_mute) = (true, false);
        (chord[1].let_ring, chord[1].palm_mute) = (false, true);
        read[0].bars[0].beats[2].notes[0].palm_mute = true;
        let issue = score_xml(&read, Some(&source), MarkProjection::Compare, None)
            .err()
            .unwrap();
        assert_eq!(issue.code, "gpReaderDisagrees");
        assert_eq!(issue.location, Some(location(3)));
    }

    #[test]
    fn projection_refuses_lost_dead_and_gained_marks_on_plain_tones() {
        let zip = Archive::read_gp(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tests/fixtures/import/articulation/mixed.gp"
        )))
        .unwrap();
        let gp8 = xml::read_tree(zip.get("Content/score.gpif").unwrap()).unwrap();
        let mut gp6 = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tests/fixtures/import/legacy/open-e.gpif"
        ))
        .to_owned();
        let low_properties_end = gp6.rfind("</Properties></Note>").unwrap();
        gp6.insert_str(
            low_properties_end,
            r#"<Property name="Muted"><Enable/></Property>"#,
        );
        let gp6 = xml::read_tree(gp6.as_bytes()).unwrap();
        for (format, tree) in [(SourceFormat::Gp8, gp8), (SourceFormat::Gp6, gp6)] {
            let source = preflight::check(&tree, format).unwrap();
            let mut high = reader_note(1, 64, None);
            let mut low = reader_note(6, 40, None);
            low.dead = true;
            let modern = format == SourceFormat::Gp8;
            high.accentuated = if modern { 2 } else { 0 };
            let mut beats = vec![quarter(vec![high, low])];
            if modern {
                beats.extend([
                    quarter(vec![reader_note(2, 59, None)]),
                    quarter(vec![reader_note(1, 64, None)]),
                    quarter(Vec::new()),
                ]);
            } else {
                beats.push(Beat {
                    base: 2,
                    dots: 1,
                    ..quarter(Vec::new())
                });
            }
            let mut scores = [Score {
                tuning: vec![64, 59, 55, 50, 45, 40],
                capo: 0,
                program: 24,
                bars: vec![Bar {
                    meter: [4, 4],
                    pickup: false,
                    key: i8::from(modern),
                    minor: false,
                    repeat_start: false,
                    repeat_count: 0,
                    tempo: vec![(if modern { 120 } else { 90 }, 0.0)],
                    empty_placeholder: false,
                    second_voice: None,
                    beaming_id: None,
                    beaming: None,
                    beats,
                }],
            }];
            assert!(score_xml(&scores, Some(&source), MarkProjection::Preserve, None).is_ok());
            let chord = &mut scores[0].bars[0].beats[0].notes;
            chord[1].dead = false;
            let lost = score_xml(&scores, Some(&source), MarkProjection::Preserve, None)
                .err()
                .unwrap();
            assert_eq!(lost.code, "gpReaderDisagrees");
            assert_eq!(lost.location.unwrap().element, 1);

            let beats = &mut scores[0].bars[0].beats;
            beats[0].notes[1].dead = true;
            let (beat, plain) = if modern {
                (1, &mut beats[1].notes[0])
            } else {
                (0, &mut beats[0].notes[0])
            };
            plain.staccato = true;
            let extra = score_xml(&scores, Some(&source), MarkProjection::Preserve, None)
                .err()
                .unwrap();
            assert_eq!(extra.code, "gpReaderDisagrees");
            assert_eq!(extra.location.unwrap().element, beat + 1);
        }
    }

    #[test]
    fn gp_reader_envelope_requires_all_mark_fields_on_every_tone() {
        let plain = serde_json::json!({
            "string": 6, "fret": 0, "sounding": 40, "written": 52, "accidental": 0,
            "letRing": false, "palmMute": false, "dead": false, "staccato": false,
            "accentuated": 0,
        });
        let mut dead = plain.clone();
        dead["dead"] = serde_json::json!(true);
        for complete in [plain, dead] {
            let parsed = serde_json::from_value::<Note>(complete.clone()).unwrap();
            assert!(parsed.matches_mark(parsed.dead.then_some(GpMark::Dead)));
            for field in ["letRing", "palmMute", "dead", "staccato", "accentuated"] {
                let mut missing = complete.clone();
                missing.as_object_mut().unwrap().remove(field);
                assert!(serde_json::from_value::<Note>(missing).is_err());
                let mut malformed = complete.clone();
                malformed[field] = serde_json::json!("false");
                assert!(serde_json::from_value::<Note>(malformed).is_err());
            }
        }
    }
    #[test]
    fn inferred_key_spelling_leaves_forced_and_explicit_guitar_spellings_authoritative() {
        let score = Score {
            tuning: vec![64, 59, 55, 50, 45, 40],
            capo: 0,
            program: 24,
            bars: vec![],
        };
        let key = KeySignature::new(-1).unwrap();
        let mut reader = reader_note(1, 73, None);
        reader.fret = 9;
        let sharp = Pitch {
            step: 'C',
            alter: 1,
            octave: 6,
        };
        let flat = Pitch {
            step: 'D',
            alter: -1,
            octave: 6,
        };
        assert_eq!(written_note(&score, key, &reader, None).unwrap(), sharp);
        reader.accidental = 5;
        assert_eq!(written_note(&score, key, &reader, None).unwrap(), flat);
        reader.accidental = 0;
        let source = preflight::Note {
            source_string: 5,
            fret: 9,
            midi: Some(73),
            concert: Some(Pitch { octave: 5, ..flat }),
            written: Some(flat),
            mark: None,
            tie: Default::default(),
            vibrato: Default::default(),
            transition: None,
            bend: super::super::bends::source::Declaration::Absent,
        };
        assert_eq!(
            written_note(&score, key, &reader, Some(&source)).unwrap(),
            flat
        );
    }
}
