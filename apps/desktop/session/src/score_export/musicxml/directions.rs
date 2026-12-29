//! Written tempo and dynamics, relative to the measure's initial cursor.

use librecompose_project_core::{
    Dynamic, DynamicMark, MeasurePosition, NoteValue, Rational, WrittenTempo,
};

use super::super::grid::{ExactGrid, units};
use super::super::model::{Issue, Issues, Location, Source};
use super::Xml;

pub(super) struct Tempos(Vec<Tempo>);

impl Tempos {
    pub(super) fn new(
        source: &Source<'_>,
        issues: &mut Issues,
        grid: &mut ExactGrid,
    ) -> Result<Self, Issue> {
        let mut tempos = Vec::with_capacity(source.tempos.len());
        for &written in &source.tempos {
            let position = written.position();
            let location = Location {
                part: Some(1),
                ..source.bar_location(position.measure())
            };
            grid.include(position.offset().value(), location)?;
            let mark = written.mark();
            let quarters = mark.quarters_per_minute();
            let value = decimal(quarters).ok_or_else(|| {
                Issue::new(
                    "musicXmlTempoPrecision",
                    "MusicXML export requires a positive quarter-note tempo with at most six decimal places.",
                    location,
                )
            })?;
            let beat = mark.beat();
            if beat.base() != NoteValue::Quarter || beat.dots() != 0 || beat.tuplet().is_some() {
                issues.add(
                    "musicXmlTempoBeatNormalized",
                    "A written tempo beat unit is shown as an equivalent quarter-note tempo in MusicXML.",
                    location,
                )?;
            }
            tempos.push(Tempo { written, value });
        }
        Ok(Self(tempos))
    }

    pub(super) fn as_slice(&self) -> &[Tempo] {
        &self.0
    }
}

pub(super) struct Tempo {
    written: WrittenTempo,
    value: String,
}

impl Tempo {
    pub(super) fn position(&self) -> MeasurePosition {
        self.written.position()
    }

    pub(super) fn write(
        &self,
        xml: &mut Xml,
        divisions: u32,
        location: Location,
    ) -> Result<(), Issue> {
        let offset = units(self.position().offset().value(), divisions, location)?;
        let value = &self.value;
        xml.push(format!(
            "<direction><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>{value}</per-minute></metronome></direction-type>"
        ))?;
        if offset != 0 {
            xml.push(format!("<offset sound=\"yes\">{offset}</offset>"))?;
        }
        xml.push(format!("<sound tempo=\"{value}\"/></direction>\n"))
    }
}

/// The rational is reduced by the core. Exactly the divisors of one million
/// can be written with at most six decimal places.
pub(super) fn decimal(quarters: Rational) -> Option<String> {
    const SCALE: u64 = 1_000_000;
    let numerator = u128::try_from(quarters.numerator()).ok()?;
    let denominator = quarters.denominator();
    if numerator == 0 || !SCALE.is_multiple_of(denominator) {
        return None;
    }
    let scaled = numerator.checked_mul(u128::from(SCALE / denominator))?;
    let integer = scaled / u128::from(SCALE);
    let fraction = scaled % u128::from(SCALE);
    if fraction == 0 {
        return Some(integer.to_string());
    }
    Some(
        format!("{integer}.{fraction:06}")
            .trim_end_matches('0')
            .to_owned(),
    )
}

pub(super) fn dynamic(
    xml: &mut Xml,
    mark: DynamicMark,
    divisions: u32,
    mut location: Location,
) -> Result<(), Issue> {
    let voice = mark.voice_scope().map(|number| number.get());
    location.voice = voice.map(u32::from);
    let offset = units(mark.position().offset().value(), divisions, location)?;
    let dynamic = match mark.dynamic() {
        Dynamic::Ppp => "ppp",
        Dynamic::Pp => "pp",
        Dynamic::P => "p",
        Dynamic::Mp => "mp",
        Dynamic::Mf => "mf",
        Dynamic::F => "f",
        Dynamic::Ff => "ff",
        Dynamic::Fff => "fff",
    };
    xml.push(format!(
        "<direction><direction-type><dynamics><{dynamic}/></dynamics></direction-type>"
    ))?;
    if offset != 0 {
        xml.push(format!("<offset>{offset}</offset>"))?;
    }
    if let Some(voice) = voice {
        xml.push(format!("<voice>{voice}</voice>"))?;
    }
    xml.push("</direction>\n")
}
