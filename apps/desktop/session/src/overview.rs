use std::collections::HashMap;

use librecompose_project_core::{Part, Project};

use crate::{
    names::Names,
    protocol::{BarActivity, CallError, Overview, OverviewMeasure, OverviewPart},
};

const MAX_MEASURES: usize = 256;
const MAX_CELLS: usize = 4096;
const MAX_VOICES: usize = 4096;
const MAX_EVENTS: usize = 262_144;

pub(crate) fn read(
    project: &Project,
    names: &mut Names,
    first: usize,
    count: usize,
) -> Result<Overview, CallError> {
    let timeline = project.timeline();
    let measures = timeline.measures();
    if !(1..=measures.len()).contains(&first) || !(1..=MAX_MEASURES).contains(&count) {
        return Err(CallError::new(
            "overviewRange",
            "Choose a written bar and request between 1 and 256 bars.",
        ));
    }
    let start = first - 1;
    let count = count.min(measures.len() - start);
    let window = &measures[start..start + count];
    let parts = project
        .score()
        .ok_or_else(|| CallError::new("noScore", "This project has no score."))?
        .parts();
    if parts.len() > MAX_CELLS / count {
        return Err(limit());
    }
    check_scan_limits(parts)?;

    // The core exposes each voice's event slice in written order. Its
    // measure IDs have no order of their own, so map only this window.
    let offsets: HashMap<_, _> = window
        .iter()
        .enumerate()
        .map(|(index, measure)| (measure.id(), index))
        .collect();
    let parts = parts
        .iter()
        .map(|part| {
            let mut bars = vec![BarActivity::default(); count];
            let percussion = part.instrument().kit().is_some();
            for voice in part.staves().iter().flat_map(|staff| staff.voices()) {
                for event in voice.events() {
                    let Some(&offset) = offsets.get(&event.position().measure()) else {
                        continue;
                    };
                    let bar = &mut bars[offset];
                    // Core validation matches every note to its instrument's
                    // family. Counting the chord's tones needs no note visits.
                    // A Dead stroke retains its written pitch in the track map.
                    match event.notes().len() {
                        0 => bar.rests += 1,
                        tones if percussion => bar.percussion += tones,
                        tones => bar.pitches += tones,
                    }
                }
            }
            OverviewPart {
                part: names.parts.name(part.id()),
                bars,
            }
        })
        .collect();
    Ok(Overview {
        session: names.session.clone(),
        revision: project.revision().get().to_string(),
        measure_count: measures.len(),
        // Caret fallback positions are maintained only by page projection.
        measures: window
            .iter()
            .enumerate()
            .map(|(offset, measure)| OverviewMeasure {
                number: first + offset,
                measure: names.measures.name(measure.id()),
                section: timeline
                    .section_label(measure.id())
                    .map(|label| label.as_str().to_owned()),
            })
            .collect(),
        parts,
    })
}

fn check_scan_limits(parts: &[Part]) -> Result<(), CallError> {
    // Every ordinary event in each voice can be visited even for a short
    // range. Use slice lengths to bound that scan before allocating rows.
    let mut voices = 0;
    let mut events = 0;
    for staff in parts.iter().flat_map(Part::staves) {
        voices += staff.voices().len();
        if voices > MAX_VOICES {
            return Err(limit());
        }
        for voice in staff.voices() {
            events += voice.events().len();
            if events > MAX_EVENTS {
                return Err(limit());
            }
        }
    }
    Ok(())
}

fn limit() -> CallError {
    CallError::new(
        "overviewLimit",
        "The requested overview exceeds its work limit.",
    )
}

#[cfg(test)]
mod tests {
    use librecompose_project_core::{
        Alteration, Event, EventId, InstrumentAssignment, LocalOffset, Measure, MeasureId,
        MeasurePosition, Note, NoteId, NoteValue, PartId, ProjectId, Score, SpelledPitch, Staff,
        StaffId, Step, TimeSignature, Timeline, Voice, VoiceNumber, WrittenValue,
    };
    use serde_json::json;

    use super::*;

    fn measure(number: u128) -> Measure {
        Measure::with_time_signature(
            MeasureId::new(number).unwrap(),
            TimeSignature::new(4, 4).unwrap(),
        )
    }

    fn voice(number: u8, events: impl IntoIterator<Item = Event>) -> Voice {
        Voice::new(VoiceNumber::new(number).unwrap(), events).unwrap()
    }

    fn staff(number: u128, voices: impl IntoIterator<Item = Voice>) -> Staff {
        Staff::new(StaffId::new(number).unwrap(), voices).unwrap()
    }

    fn part(number: u128, staves: impl IntoIterator<Item = Staff>) -> Part {
        Part::new(
            PartId::new(number).unwrap(),
            InstrumentAssignment::piano(),
            staves,
        )
        .unwrap()
    }

    fn project(timeline: Timeline, parts: impl IntoIterator<Item = Part>) -> Project {
        Project::new(
            ProjectId::new(1).unwrap(),
            timeline,
            Some(Score::new(parts).unwrap()),
        )
        .unwrap()
    }

    fn rest(id: u128, bar: MeasureId) -> Event {
        let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
        let position = MeasurePosition::new(bar, LocalOffset::ZERO);
        Event::rest(EventId::new(id).unwrap(), position, quarter).unwrap()
    }

    #[test]
    fn sums_secondary_voices_and_source_staves_in_written_order() {
        let first = measure(20);
        let second = measure(10);
        let (start, end) = (first.id(), second.id());
        let timeline = Timeline::new([first, second])
            .unwrap()
            .with_form([start, end, start])
            .unwrap();
        let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
        let position = MeasurePosition::new(start, LocalOffset::ZERO);
        let c4 = SpelledPitch::new(Step::C, Alteration::Natural, 4).unwrap();
        let e4 = SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap();
        let note = |id, pitch| Note::pitched(NoteId::new(id).unwrap(), pitch);
        let chord = Event::chord(
            EventId::new(1).unwrap(),
            position,
            quarter,
            [note(1, c4), note(2, e4)],
        )
        .unwrap();
        let pitch = Event::new(EventId::new(2).unwrap(), position, quarter, note(3, c4)).unwrap();
        let piano = part(
            1,
            [
                staff(1, [voice(1, [chord]), voice(2, [rest(3, start)])]),
                staff(2, [voice(1, [pitch])]),
            ],
        );
        let other = part(2, [staff(3, [voice(1, [rest(4, end)])])]);
        let project = project(timeline, [piano, other]);
        let mut names = Names::new("s1".into());
        let summary = read(&project, &mut names, 1, 2).unwrap();
        assert_eq!(
            serde_json::to_value(summary.parts).unwrap(),
            json!([
                {"part":"s1p1","bars":[{"pitches":3,"percussion":0,"rests":1},{"pitches":0,"percussion":0,"rests":0}]},
                {"part":"s1p2","bars":[{"pitches":0,"percussion":0,"rests":0},{"pitches":0,"percussion":0,"rests":1}]}
            ])
        );
        assert_eq!(
            names.measures.find(&summary.measures[0].measure),
            Some(start)
        );
        assert_eq!(names.measures.find(&summary.measures[1].measure), Some(end));
        assert!(names.measure_positions.is_empty());
    }

    #[test]
    fn cells_are_limited_after_truncation_and_before_issuing_names() {
        let timeline = Timeline::new((1..=129).map(measure)).unwrap();
        let parts = (1..=32).map(|id| part(id, [staff(id, [voice(1, [])])]));
        let project = project(timeline, parts);
        let mut names = Names::new("s1".into());
        assert_eq!(
            read(&project, &mut names, 1, 256).unwrap_err().reason,
            "overviewLimit"
        );
        assert_eq!(names.measures.find("s1m1"), None);
        assert_eq!(names.parts.find("s1p1"), None);
        let exact = read(&project, &mut names, 2, 256).unwrap();
        assert_eq!(exact.measures.len(), 128);
        assert_eq!(exact.measures[0].number, 2);
        assert_eq!(exact.measures[127].number, 129);
        assert_eq!(exact.parts.len(), 32);
        assert!(exact.parts.iter().all(|part| part.bars.len() == 128));
    }

    #[test]
    fn scan_limits_bound_voices_and_visited_events() {
        let voices = part(
            1,
            (1..=17).map(|id| staff(id, (1..=255).map(|number| voice(number, [])))),
        );
        assert_eq!(
            check_scan_limits(&[voices]).unwrap_err().reason,
            "overviewLimit"
        );

        // The preflight uses only slice lengths. Reuse an event payload
        // across the input voices to exercise the exact length boundary.
        let event = rest(1, MeasureId::new(1).unwrap());
        let full = voice(1, std::iter::repeat_n(event.clone(), 65_536));
        let at_limit = part(1, (1..=4).map(|id| staff(id, [full.clone()])));
        let extra = part(2, [staff(5, [voice(1, [event])])]);
        assert!(check_scan_limits(std::slice::from_ref(&at_limit)).is_ok());
        assert_eq!(
            check_scan_limits(&[at_limit, extra]).unwrap_err().reason,
            "overviewLimit"
        );
    }
}
