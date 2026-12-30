//! Scope admission and fixed cost limits before either file writer runs.

use librecompose_project_core::{
    BarlineEnd, BarlineStart, Event, LocalOffset, MeasurePosition, NoteContent, Occurrence, Part,
    PerformancePosition, Project, Rational, RepeatSection, Score, Timeline, WrittenTempo,
};

use crate::{
    bar_context::{MeasureOrder, measure_order},
    measures, repeats,
};

use super::{Format, Issue, Location, MAX_BARS, MAX_PARTS, bar_location, number, ownership_issue};

pub(super) const MAX_ITEMS: usize = 65_536;

pub(super) fn export_score(project: &Project) -> Result<&Score, Issue> {
    let location = Location::default();
    if !project.media().tracks().is_empty() || !project.media().sources().is_empty() {
        return Err(Issue::new(
            "mediaUnsupported",
            "Export supports fretted scores without audio tracks or media sources.",
            location,
        ));
    }
    let score = project.score().ok_or_else(|| {
        Issue::new(
            "emptyScore",
            "Open a fretted score before exporting.",
            location,
        )
    })?;
    if !(1..=MAX_PARTS).contains(&score.parts().len()) {
        return Err(Issue::new(
            "partLimit",
            "Export requires one through eight fretted parts.",
            location,
        ));
    }
    for (index, part) in score.parts().iter().enumerate() {
        if !measures::supports_fretted_part(part) {
            return Err(Issue::new(
                "instrumentUnsupported",
                "This part requires a supported guitar or bass setup, one staff and voice slots 1 through 4 including voice 1.",
                Location {
                    part: Some(number(index + 1)),
                    ..location
                },
            ));
        }
    }
    Ok(score)
}

pub(super) fn checked_order(timeline: &Timeline) -> Result<MeasureOrder, Issue> {
    let measures = timeline.measures();
    if !(1..=MAX_BARS).contains(&measures.len()) {
        return Err(Issue::new(
            "writtenBarLimit",
            "The written score must contain 1 through 4,096 bars.",
            Location::default(),
        ));
    }
    if !(1..=MAX_BARS).contains(&timeline.form().len()) {
        return Err(Issue::new(
            "performedBarLimit",
            "The performed score must contain 1 through 4,096 bar visits.",
            Location::default(),
        ));
    }
    for (index, bar) in measures.iter().enumerate() {
        if measures::complete_meter(bar).is_none() {
            return Err(Issue::new(
                "irregularBar",
                "Export requires complete metered bars.",
                Location {
                    bar: Some(number(index + 1)),
                    ..Location::default()
                },
            ));
        }
    }
    Ok(measure_order(measures))
}

pub(super) fn checked_sections(
    timeline: &Timeline,
    order: &MeasureOrder,
) -> Result<Vec<RepeatSection>, Issue> {
    timeline.repeat_sections().ok_or_else(|| {
        let location = timeline
            .repeat_markers()
            .first()
            .map_or_else(Location::default, |mark| {
                bar_location(order, mark.measure())
            });
        Issue::new(
            "repeatUnsupported",
            "This playback order or repeat structure cannot be exported.",
            location,
        )
    })
}

pub(super) fn check_repeat_profile(
    project: &Project,
    sections: &[RepeatSection],
    order: &MeasureOrder,
) -> Result<(), Issue> {
    if let Some(first) = sections.first()
        && !repeats::eligible(project)
    {
        return Err(Issue::new(
            "repeatUnsupported",
            "To export this repeat structure, use the same quarter-note tempo throughout the score.",
            bar_location(order, first.start),
        ));
    }
    Ok(())
}

pub(super) fn checked_tempos(
    timeline: &Timeline,
    visits: &[(Occurrence, PerformancePosition)],
    order: &MeasureOrder,
    repeats: bool,
) -> Result<Vec<WrittenTempo>, Issue> {
    if let Some(mark) = timeline.written_tempos().first() {
        return Err(Issue::new(
            "writtenTempoUnsupported",
            "Separate written tempo marks cannot be combined with the checked playback tempo.",
            bar_location(order, mark.position().measure()),
        ));
    }
    let changes = timeline.tempo().changes();
    if changes
        .last()
        .is_some_and(|point| point.at() >= timeline.end())
    {
        return Err(Issue::new(
            "tempoPosition",
            "A tempo point lies outside the exportable score timing.",
            Location::default(),
        ));
    }
    // A checked marked repeat uses one common opening rate. Otherwise map
    // every original tempo point to its exact position in the written score.
    let points = if repeats { &changes[..1] } else { changes };
    let mut tempos = Vec::with_capacity(points.len());
    for point in points {
        let (occurrence, start) = visit_at(visits, point.at()).ok_or_else(|| {
            Issue::new(
                "tempoPosition",
                "A tempo point lies outside the exportable score timing.",
                Location::default(),
            )
        })?;
        let start = start.quarters();
        let backward = start
            .numerator()
            .checked_neg()
            .and_then(|numerator| Rational::new(numerator, start.denominator()).ok());
        let at = backward
            .and_then(|offset| point.at().quarters().checked_add(offset))
            .and_then(|offset| LocalOffset::new(offset).ok())
            .ok_or_else(|| {
                Issue::new(
                    "tempoPosition",
                    "A tempo point has no exact position within its bar.",
                    bar_location(order, occurrence.measure()),
                )
            })?;
        tempos.push(WrittenTempo::new(
            MeasurePosition::new(occurrence.measure(), at),
            point.mark(),
        ));
    }
    Ok(tempos)
}

#[derive(Default)]
pub(super) struct Budget {
    pub(super) written_events: usize,
    pub(super) written_notes: usize,
    pub(super) performed_events: usize,
    pub(super) performed_notes: usize,
    pub(super) marks: usize,
}

impl Budget {
    pub(super) fn event(
        &mut self,
        notes: usize,
        visits: usize,
        location: Location,
    ) -> Result<(), Issue> {
        Self::charge(
            &mut self.written_events,
            1,
            1,
            "writtenEventLimit",
            "Export supports up to 65,536 written events, including rests.",
            location,
        )?;
        Self::charge(
            &mut self.written_notes,
            notes,
            1,
            "writtenNoteLimit",
            "Export supports up to 65,536 written notes.",
            location,
        )?;
        Self::charge(
            &mut self.performed_events,
            1,
            visits,
            "performedEventLimit",
            "Export supports up to 65,536 performed events, including repeated rests.",
            location,
        )?;
        Self::charge(
            &mut self.performed_notes,
            notes,
            visits,
            "performedNoteLimit",
            "Export supports up to 65,536 performed notes, including repeats.",
            location,
        )
    }

    pub(super) fn marks(&mut self, count: usize, location: Location) -> Result<(), Issue> {
        Self::charge(
            &mut self.marks,
            count,
            1,
            "markLimit",
            "Export supports up to 65,536 written marks.",
            location,
        )
    }

    pub(super) fn charge(
        used: &mut usize,
        items: usize,
        visits: usize,
        code: &'static str,
        message: &'static str,
        location: Location,
    ) -> Result<(), Issue> {
        *used = items
            .checked_mul(visits)
            .and_then(|quantity| used.checked_add(quantity))
            .filter(|sum| *sum <= MAX_ITEMS)
            .ok_or_else(|| Issue::new(code, message, location))?;
        Ok(())
    }
}

pub(super) fn check_counts(
    score: &Score,
    timeline: &Timeline,
    order: &MeasureOrder,
    visits: &[(Occurrence, PerformancePosition)],
    format: Format,
    budget: &mut Budget,
) -> Result<(), Issue> {
    let mut visit_counts = vec![0usize; order.len()];
    for (visit, _) in visits {
        let bar = visit.measure();
        let index = *order
            .get(&bar)
            .ok_or_else(|| ownership_issue(bar_location(order, bar)))?;
        visit_counts[index] = visit_counts[index].checked_add(1).ok_or_else(|| {
            Issue::new(
                "performedBarLimit",
                "There are too many visits to this bar to export.",
                bar_location(order, bar),
            )
        })?;
    }
    for (index, part) in score.parts().iter().enumerate() {
        check_part_counts(part, index, timeline, order, &visit_counts, format, budget)?;
    }
    for measure in timeline.measures() {
        if timeline.section_label(measure.id()).is_some() {
            budget.marks(1, bar_location(order, measure.id()))?;
        }
    }
    for marker in timeline.repeat_markers() {
        let components = usize::from(marker.start() != BarlineStart::Normal)
            + usize::from(marker.end() != BarlineEnd::Normal)
            + usize::from(marker.ending().is_some());
        budget.marks(components, bar_location(order, marker.measure()))?;
    }
    for point in timeline.tempo().changes() {
        let bar = visit_at(visits, point.at()).map_or_else(Location::default, |(visit, _)| {
            bar_location(order, visit.measure())
        });
        budget.marks(1, bar)?;
    }
    Ok(())
}

fn visit_at(
    visits: &[(Occurrence, PerformancePosition)],
    time: PerformancePosition,
) -> Option<(Occurrence, PerformancePosition)> {
    visits[..visits.partition_point(|(_, at)| *at <= time)]
        .last()
        .copied()
}

fn check_part_counts(
    part: &Part,
    index: usize,
    timeline: &Timeline,
    order: &MeasureOrder,
    visit_counts: &[usize],
    format: Format,
    budget: &mut Budget,
) -> Result<(), Issue> {
    let staff = &part.staves()[0];
    let location_at = |bar| Location {
        part: Some(number(index + 1)),
        ..bar_location(order, bar)
    };
    for clef in staff.clefs() {
        let location = location_at(clef.position().measure());
        budget.marks(1, location)?;
        if clef.clef().is_percussion()
            || (format == Format::MusicXml && clef.position().offset() != LocalOffset::ZERO)
        {
            return Err(Issue::new(
                "clefUnsupported",
                "This clef or its position cannot be represented in the selected format.",
                location,
            ));
        }
    }
    for key in staff.key_changes() {
        budget.marks(1, location_at(key.measure()))?;
    }
    for dynamic in staff.dynamics() {
        budget.marks(
            1,
            Location {
                voice: dynamic.voice_scope().map(|voice| u32::from(voice.get())),
                ..location_at(dynamic.position().measure())
            },
        )?;
    }
    for voice in staff.voices() {
        let location_at = |bar| Location {
            voice: Some(u32::from(voice.number().get())),
            ..location_at(bar)
        };
        if let Some(grace) = voice.grace_events().first() {
            return Err(Issue::new(
                "graceUnsupported",
                "This export cannot reproduce grace notes.",
                location_at(grace.position().measure()),
            ));
        }
        let mut previous = None;
        for event in voice.events() {
            let measure = event.position().measure();
            let location = location_at(measure);
            let bar = *order
                .get(&measure)
                .ok_or_else(|| ownership_issue(location))?;
            let start = event.position().offset();
            if event.length().value().numerator() <= 0
                || start.value().checked_add(event.length().value()) != Some(event.end().value())
                || event.end().value() > timeline.measures()[bar].actual_length().value()
                || previous.is_some_and(|(earlier_bar, end)| (bar, start) < (earlier_bar, end))
            {
                return Err(Issue::new(
                    "eventTiming",
                    "An event has overlapping or unresolvable written timing.",
                    location,
                ));
            }
            previous = Some((bar, event.end()));
            budget.event(event.notes().len(), visit_counts[bar], location)?;
            check_event_marks(event, location, budget)?;
        }
    }
    Ok(())
}

fn check_event_marks(event: &Event, location: Location, budget: &mut Budget) -> Result<(), Issue> {
    let marks = usize::from(event.tremolo_bar_vibrato().is_some())
        + usize::from(event.pick_stroke().is_some())
        + usize::from(event.beat_text().is_some());
    budget.marks(marks, location)?;
    for note in event.notes() {
        let NoteContent::Fretted(fretted) = note.content() else {
            return Err(ownership_issue(location));
        };
        let marks = usize::from(fretted.articulation().is_some())
            + usize::from(fretted.bend().is_some())
            + usize::from(fretted.vibrato().is_some())
            + usize::from(fretted.palm_mute())
            + usize::from(fretted.let_ring());
        budget.marks(marks, location)?;
    }
    Ok(())
}
