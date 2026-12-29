//! The MusicXML projection of the checked written score.

use librecompose_project_core::{
    Clef, Event, Measure, MeasureId, Part, RepeatSectionKind, TimeSignature,
};

use crate::bar_context::{AtBar, StaffContext};
use crate::measures::complete_meter;

use super::grid::{ByteSink, ExactGrid, units};
use super::model::{Issue, Issues, Location, Source};

mod directions;
mod notes;
mod verify;

#[cfg(test)]
mod tests;

use directions::Tempos;
use notes::Ties;

const MAX_DIVISIONS: u32 = 16_383;
const DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";

pub(super) fn encode(source: &Source<'_>, issues: &mut Issues) -> Result<Vec<u8>, Issue> {
    let score = source.project.score().ok_or_else(invalid_xml)?;
    let measures = source.project.timeline().measures();
    let mut grid = ExactGrid::new(MAX_DIVISIONS);
    for measure in measures {
        grid.include(
            measure.actual_length().value(),
            source.bar_location(measure.id()),
        )?;
    }
    for (index, part) in score.parts().iter().enumerate() {
        let part_number = part_number(index);
        let [staff] = part.staves() else {
            return Err(invalid_xml());
        };
        for mark in staff.dynamics() {
            let at = mark.position();
            let voice = mark.voice_scope().map(|number| number.get());
            grid.include(
                at.offset().value(),
                location(source, part_number, at.measure(), voice),
            )?;
        }
        for voice in staff.voices() {
            let number = voice.number().get();
            for event in voice.events() {
                let at = event.position();
                let location = location(source, part_number, at.measure(), Some(number));
                grid.include(at.offset().value(), location)?;
                grid.include(event.length().value(), location)?;
            }
        }
    }
    let tempos = Tempos::new(source, issues, &mut grid)?;
    let divisions = grid.resolution(1);
    let ties = Ties::new(source, score, measures)?;
    let barlines = Barlines::new(source, measures.len());

    let mut xml = Xml::new();
    xml.push(DECLARATION)?;
    xml.push("\n<score-partwise version=\"4.0\">\n<part-list>\n")?;
    for index in 0..score.parts().len() {
        let number = part_number(index);
        let name = source.part_label(index);
        xml.push(format!(
            "<score-part id=\"P{number}\"><part-name>{name}</part-name></score-part>\n"
        ))?;
    }
    xml.push("</part-list>\n")?;

    let written = WrittenScore {
        source,
        measures,
        divisions,
        tempos,
        ties,
        barlines,
    };
    for (index, part) in score.parts().iter().enumerate() {
        written.part(&mut xml, part_number(index), part)?;
    }
    xml.push("</score-partwise>\n")?;
    verify::structure(xml.0.as_slice(), score.parts().len(), measures.len())?;
    Ok(xml.0.into_bytes())
}

struct WrittenScore<'a, 'p> {
    source: &'a Source<'p>,
    measures: &'a [Measure],
    divisions: u32,
    tempos: Tempos,
    ties: Ties,
    barlines: Barlines,
}

impl WrittenScore<'_, '_> {
    fn part(&self, xml: &mut Xml, number: u32, part: &Part) -> Result<(), Issue> {
        let [staff] = part.staves() else {
            return Err(invalid_xml());
        };
        let context = StaffContext::new(&self.source.order, part.instrument(), staff, true);
        let mut dynamics = staff.dynamics();
        let mut tempos = if number == 1 {
            self.tempos.as_slice()
        } else {
            &[]
        };
        let mut voices: Vec<_> = staff
            .voices()
            .iter()
            .map(|voice| (voice.number().get(), voice.events()))
            .collect();
        voices.sort_unstable_by_key(|(voice, _)| *voice);

        xml.push(format!("<part id=\"P{number}\">\n"))?;
        let mut previous_meter = None;
        for (index, measure) in self.measures.iter().enumerate() {
            let bar = measure.id();
            let measure_number = index + 1;
            let location = location(self.source, number, bar, None);
            let length = units(measure.actual_length().value(), self.divisions, location)?;
            let meter = complete_meter(measure).ok_or_else(invalid_xml)?;
            let changed_meter = (previous_meter != Some(meter)).then_some(meter);

            xml.push(format!("<measure number=\"{measure_number}\">\n"))?;
            self.barlines.left(xml, index)?;
            attributes(
                xml,
                self.divisions,
                index == 0,
                context.at(bar, index),
                changed_meter,
            )?;
            previous_meter = Some(meter);
            for tempo in take_prefix(&mut tempos, |tempo| tempo.position().measure() == bar) {
                tempo.write(xml, self.divisions, location)?;
            }
            for mark in take_prefix(&mut dynamics, |mark| mark.position().measure() == bar) {
                directions::dynamic(xml, *mark, self.divisions, location)?;
            }
            for (voice_index, (voice, events)) in voices.iter_mut().enumerate() {
                let events = take_prefix(events, |event| event.position().measure() == bar);
                if voice_index != 0 {
                    xml.push(format!("<backup><duration>{length}</duration></backup>\n"))?;
                }
                self.voice(xml, length, *voice, events, location)?;
            }
            self.barlines.right(xml, index)?;
            xml.push("</measure>\n")?;
        }
        if !dynamics.is_empty()
            || !tempos.is_empty()
            || voices.iter().any(|(_, events)| !events.is_empty())
        {
            return Err(invalid_xml());
        }
        xml.push("</part>\n")
    }

    fn voice(
        &self,
        xml: &mut Xml,
        length: u64,
        voice: u8,
        events: &[Event],
        mut location: Location,
    ) -> Result<(), Issue> {
        location.voice = Some(u32::from(voice));
        let mut cursor = 0;
        for event in events {
            let at = units(event.position().offset().value(), self.divisions, location)?;
            let duration = units(event.length().value(), self.divisions, location)?;
            if at < cursor || duration == 0 {
                return Err(invalid_xml());
            }
            forward(xml, at - cursor, voice)?;
            notes::event(xml, self.source, &self.ties, event, duration, voice)?;
            cursor = at
                .checked_add(duration)
                .filter(|end| *end <= length)
                .ok_or_else(invalid_xml)?;
        }
        forward(xml, length - cursor, voice)
    }
}

/// Consume this measure's prefix from an ordered stream without rescanning
/// written events or marks on later measures.
fn take_prefix<'a, T>(remaining: &mut &'a [T], mut matches: impl FnMut(&T) -> bool) -> &'a [T] {
    let count = remaining.iter().take_while(|item| matches(item)).count();
    let (prefix, tail) = remaining.split_at(count);
    *remaining = tail;
    prefix
}

fn attributes(
    xml: &mut Xml,
    divisions: u32,
    opening: bool,
    context: AtBar,
    meter: Option<TimeSignature>,
) -> Result<(), Issue> {
    if !opening && !context.explicit_key && !context.explicit_clef && meter.is_none() {
        return Ok(());
    }

    xml.push("<attributes>")?;
    if opening {
        xml.push(format!("<divisions>{divisions}</divisions>"))?;
    }
    if opening || context.explicit_key {
        let fifths = context.key.map_or(0, |key| key.fifths());
        xml.push(format!("<key><fifths>{fifths}</fifths></key>"))?;
    }
    if let Some(meter) = meter {
        let (beats, unit) = (meter.numerator(), meter.denominator());
        xml.push(format!(
            "<time><beats>{beats}</beats><beat-type>{unit}</beat-type></time>"
        ))?;
    }
    if opening || context.explicit_clef {
        let (sign, line, octave) = match context.clef {
            Clef::Treble => ("G", 2, ""),
            Clef::Bass => ("F", 4, ""),
            Clef::Alto => ("C", 3, ""),
            Clef::Tenor => ("C", 4, ""),
            Clef::TrebleOctaveDown => ("G", 2, "<clef-octave-change>-1</clef-octave-change>"),
            Clef::BassOctaveDown => ("F", 4, "<clef-octave-change>-1</clef-octave-change>"),
            Clef::Percussion => return Err(invalid_xml()),
        };
        xml.push(format!(
            "<clef><sign>{sign}</sign><line>{line}</line>{octave}</clef>"
        ))?;
    }
    if opening {
        // The fretted profile checked by the model is written one octave above
        // sounding pitch. The notation clef remains an independent sign.
        xml.push(
            "<transpose><chromatic>0</chromatic><octave-change>-1</octave-change></transpose>",
        )?;
    }
    xml.push("</attributes>\n")
}

fn forward(xml: &mut Xml, duration: u64, voice: u8) -> Result<(), Issue> {
    if duration > 0 {
        xml.push(format!(
            "<forward><duration>{duration}</duration><voice>{voice}</voice></forward>\n"
        ))?;
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
enum Barline {
    #[default]
    None,
    Forward,
    Counted(u8),
    FirstStart,
    FirstStop,
    SecondStart,
    SecondDiscontinue,
}

impl Barline {
    fn write(self, xml: &mut Xml, side: &str) -> Result<(), Issue> {
        let body = match self {
            Self::None => return Ok(()),
            Self::Forward => "<repeat direction=\"forward\"/>",
            Self::Counted(times) => {
                return xml.push(format!(
                    "<barline location=\"{side}\"><repeat direction=\"backward\" times=\"{times}\"/></barline>\n"
                ));
            }
            Self::FirstStart => "<ending number=\"1\" type=\"start\"/>",
            Self::FirstStop => {
                "<ending number=\"1\" type=\"stop\"/><repeat direction=\"backward\"/>"
            }
            Self::SecondStart => "<ending number=\"2\" type=\"start\"/>",
            Self::SecondDiscontinue => "<ending number=\"2\" type=\"discontinue\"/>",
        };
        xml.push(format!("<barline location=\"{side}\">{body}</barline>\n"))
    }
}

struct Barlines {
    left: Vec<Barline>,
    right: Vec<Barline>,
}

impl Barlines {
    fn new(source: &Source<'_>, bars: usize) -> Self {
        let mut left = vec![Barline::None; bars];
        let mut right = vec![Barline::None; bars];
        for section in &source.sections {
            left[source.order[&section.start]] = Barline::Forward;
            match section.kind {
                RepeatSectionKind::Counted { end, times } => {
                    right[source.order[&end]] = Barline::Counted(times.get());
                }
                RepeatSectionKind::Alternate {
                    first,
                    second,
                    last,
                } => {
                    let first = source.order[&first];
                    let second = source.order[&second];
                    left[first] = Barline::FirstStart;
                    right[second - 1] = Barline::FirstStop;
                    left[second] = Barline::SecondStart;
                    right[source.order[&last]] = Barline::SecondDiscontinue;
                }
            }
        }
        Self { left, right }
    }

    fn left(&self, xml: &mut Xml, index: usize) -> Result<(), Issue> {
        self.left[index].write(xml, "left")
    }

    fn right(&self, xml: &mut Xml, index: usize) -> Result<(), Issue> {
        self.right[index].write(xml, "right")
    }
}

struct Xml(ByteSink);

impl Xml {
    fn new() -> Self {
        Self(ByteSink::new())
    }

    // Only fixed markup and bounded numeric fields or generated part names
    // are emitted. Limit the complete document as the pieces are appended.
    fn push(&mut self, markup: impl AsRef<str>) -> Result<(), Issue> {
        self.0.extend(markup.as_ref().as_bytes())
    }
}

fn location(source: &Source<'_>, part: u32, bar: MeasureId, voice: Option<u8>) -> Location {
    Location {
        part: Some(part),
        voice: voice.map(u32::from),
        ..source.bar_location(bar)
    }
}

fn part_number(index: usize) -> u32 {
    u32::try_from(index + 1).expect("checked score part count")
}

fn invalid_xml() -> Issue {
    Issue::new(
        "invalidMusicXml",
        "The written score could not be represented as a valid MusicXML file.",
        Location::default(),
    )
}
