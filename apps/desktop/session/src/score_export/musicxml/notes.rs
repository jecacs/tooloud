//! Notes and rests, with ties checked against written and performed adjacency.

use std::collections::{HashMap, HashSet};

use librecompose_project_core::{
    Alteration, DescribedContent, Event, Fingering, FrettedArticulation, LocalOffset, Measure,
    NoteDescription, NoteId, NoteValue, Score, SpelledPitch, Step, WrittenValue,
};

use super::super::model::{Issue, Source};
use super::{Xml, invalid_xml};

#[derive(Clone, Copy, Default)]
struct TieMarks {
    stop: bool,
    start: bool,
}

impl TieMarks {
    fn write(self, xml: &mut Xml, element: &str) -> Result<(), Issue> {
        if self.stop {
            xml.push(format!("<{element} type=\"stop\"/>"))?;
        }
        if self.start {
            xml.push(format!("<{element} type=\"start\"/>"))?;
        }
        Ok(())
    }
}

pub(super) struct Ties(HashMap<NoteId, TieMarks>);

impl Ties {
    pub(super) fn new(
        source: &Source<'_>,
        score: &Score,
        measures: &[Measure],
    ) -> Result<Self, Issue> {
        let mut marks = HashMap::<_, TieMarks>::new();
        if score.ties().is_empty() {
            return Ok(Self(marks));
        }
        let visits = source
            .project
            .timeline()
            .transition_visits()
            .ok_or_else(invalid_xml)?;
        for tie in score.ties() {
            let from_id = tie.from();
            let to_id = tie.to();
            let from = description(source, from_id)?;
            let to = description(source, to_id)?;
            let left = from.position.measure();
            let right = to.position.measure();
            let contiguous = if left == right {
                from.end == to.position.offset()
            } else {
                let from_bar = &measures[source.order[&left]];
                from.end.value() == from_bar.actual_length().value()
                    && to.position.offset() == LocalOffset::ZERO
            };
            if !contiguous
                || from.voice != to.voice
                || !visits.permits(left, right)
                || tone(from)? != tone(to)?
            {
                return Err(tie_issue(source, from_id));
            }

            let start = marks.entry(from_id).or_default();
            if start.start {
                return Err(tie_issue(source, from_id));
            }
            start.start = true;
            let end = marks.entry(to_id).or_default();
            if end.stop {
                return Err(tie_issue(source, to_id));
            }
            end.stop = true;
        }
        Ok(Self(marks))
    }
}

fn tie_issue(source: &Source<'_>, note: NoteId) -> Issue {
    Issue::new(
        "musicXmlTieUnsupported",
        "MusicXML export requires a single contiguous tie with matching spelling and fingering on every visit.",
        source.note_location(note),
    )
}

fn description<'a>(source: &'a Source<'_>, note: NoteId) -> Result<&'a NoteDescription, Issue> {
    source.descriptions.get(&note).ok_or_else(invalid_xml)
}

fn tone(description: &NoteDescription) -> Result<(SpelledPitch, Fingering), Issue> {
    match description.content {
        DescribedContent::Fretted {
            written, fingering, ..
        } => Ok((written, fingering)),
        _ => Err(invalid_xml()),
    }
}

pub(super) fn event(
    xml: &mut Xml,
    source: &Source<'_>,
    ties: &Ties,
    event: &Event,
    duration: u64,
    voice: u8,
) -> Result<(), Issue> {
    let value = event.written_value();
    if event.is_rest() {
        xml.push(format!("<note><rest/><duration>{duration}</duration>"))?;
        note_value(xml, voice, value)?;
        return xml.push("</note>\n");
    }

    // Sound ties have no chord-member identifier. Reject a tied unison in
    // this voice, while retaining ordinary unisons on different stops.
    let mut duplicates = HashSet::new();
    if event.notes().len() > 1
        && event
            .notes()
            .iter()
            .any(|note| ties.0.contains_key(&note.id()))
    {
        let mut pitches = HashSet::new();
        for note in event.notes() {
            let pitch = tone(description(source, note.id())?)?.0.midi();
            if !pitches.insert(pitch) {
                duplicates.insert(pitch);
            }
        }
    }

    for (index, note) in event.notes().iter().enumerate() {
        let described = description(source, note.id())?;
        let (pitch, stop) = tone(described)?;
        let marks = ties.0.get(&note.id());
        if marks.is_some() && duplicates.contains(&pitch.midi()) {
            return Err(Issue::new(
                "musicXmlTieUnison",
                "MusicXML export cannot identify the intended tie in a same-voice chord unison.",
                source.note_location(note.id()),
            ));
        }
        if !(0..=9).contains(&pitch.octave()) {
            return Err(Issue::new(
                "musicXmlPitchOctave",
                "MusicXML export requires written pitches in octaves zero through nine.",
                source.note_location(note.id()),
            ));
        }

        xml.push("<note>")?;
        if index != 0 {
            xml.push("<chord/>")?;
        }
        let step = pitch_step(pitch.step());
        let alter = pitch_alter(pitch.alteration());
        let octave = pitch.octave();
        xml.push(format!(
            "<pitch><step>{step}</step><alter>{alter}</alter><octave>{octave}</octave></pitch><duration>{duration}</duration>"
        ))?;
        if let Some(marks) = marks {
            marks.write(xml, "tie")?;
        }
        note_value(xml, voice, value)?;
        if matches!(
            described.content,
            DescribedContent::Fretted {
                articulation: Some(FrettedArticulation::Ghost),
                ..
            }
        ) {
            xml.push("<notehead parentheses=\"yes\">normal</notehead>")?;
        }
        xml.push("<notations>")?;
        if let Some(marks) = marks {
            marks.write(xml, "tied")?;
        }
        let string = stop.string().get();
        let fret = stop.fret().get();
        xml.push(format!(
            "<technical><string>{string}</string><fret>{fret}</fret></technical></notations></note>\n"
        ))?;
    }
    Ok(())
}

fn note_value(xml: &mut Xml, voice: u8, value: WrittenValue) -> Result<(), Issue> {
    let base = match value.base() {
        NoteValue::Whole => "whole",
        NoteValue::Half => "half",
        NoteValue::Quarter => "quarter",
        NoteValue::Eighth => "eighth",
        NoteValue::Sixteenth => "16th",
        NoteValue::ThirtySecond => "32nd",
        NoteValue::SixtyFourth => "64th",
        NoteValue::HundredTwentyEighth => "128th",
    };
    xml.push(format!("<voice>{voice}</voice><type>{base}</type>"))?;
    for _ in 0..value.dots() {
        xml.push("<dot/>")?;
    }
    if let Some(tuplet) = value.tuplet() {
        let (actual, normal) = (tuplet.actual(), tuplet.normal());
        xml.push(format!(
            "<time-modification><actual-notes>{actual}</actual-notes><normal-notes>{normal}</normal-notes></time-modification>"
        ))?;
    }
    Ok(())
}

fn pitch_step(step: Step) -> char {
    match step {
        Step::A => 'A',
        Step::B => 'B',
        Step::C => 'C',
        Step::D => 'D',
        Step::E => 'E',
        Step::F => 'F',
        Step::G => 'G',
    }
}

fn pitch_alter(alteration: Alteration) -> i8 {
    match alteration {
        Alteration::DoubleFlat => -2,
        Alteration::Flat => -1,
        Alteration::Natural => 0,
        Alteration::Sharp => 1,
        Alteration::DoubleSharp => 2,
    }
}
