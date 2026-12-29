//! Authorizes whole repeat groups and projects their written extents.

use std::ops::Range;

use librecompose_project_core::{
    Command, CommandError, Measure, Project, Rejection, RepeatCount, RepeatSection,
    RepeatSectionKind, StructureError, Timeline,
};

use crate::{
    Action, Edit, Names, NonlinearForm, Refusal, RepeatChoice, RepeatSectionView,
    SetRepeatSectionEdit,
    bar_context::{MeasureOrder, measure_order},
    measures,
    page::Wish,
    refusal, refuse,
};

/// Desktop repeat profile shared by form editing and preview. Callers verify
/// the canonical form separately.
pub(crate) fn eligible(project: &Project) -> bool {
    project.has_repeat_editing_profile() && measures::repeat_score(project).is_ok()
}

pub(crate) struct Projection {
    pub(crate) sections: Vec<RepeatSectionView>,
    pub(crate) editing: bool,
    pub(crate) nonlinear_form: Option<NonlinearForm>,
}

pub(crate) fn project(project: &Project, order: &MeasureOrder, window: Range<usize>) -> Projection {
    let timeline = project.timeline();
    let Some(sections) = timeline.repeat_sections() else {
        return Projection {
            sections: Vec::new(),
            editing: false,
            nonlinear_form: Some(NonlinearForm::Other),
        };
    };
    let nonlinear_form = (!sections.is_empty()).then_some(NonlinearForm::Repeat);
    let editing =
        timeline.form().len() <= Timeline::MAX_STORED_REPEAT_OCCURRENCES && eligible(project);
    let number = |id| i64::try_from(order[&id] + 1).expect("bounded measure grid");
    let visible = sections
        .into_iter()
        .filter(|section| {
            order[&section.start] < window.end && order[&section.end()] >= window.start
        })
        .map(|section| {
            let start = number(section.start);
            match section.kind {
                RepeatSectionKind::Counted { end, times } => RepeatSectionView::Counted {
                    start,
                    end: number(end),
                    times: i64::from(times.get()),
                },
                RepeatSectionKind::Alternate {
                    first,
                    second,
                    last,
                } => RepeatSectionView::Alternate {
                    start,
                    first: number(first),
                    second: number(second),
                    last: number(last),
                },
            }
        })
        .collect();
    Projection {
        sections: visible,
        editing,
        nonlinear_form,
    }
}

pub(crate) fn is_request(action: &Action) -> bool {
    matches!(action, Action::Edit { edits }
        if edits.iter().any(|edit| matches!(edit, Edit::SetRepeatSection(_))))
}

pub(crate) fn command(
    project: &Project,
    names: &Names,
    wish: &Wish,
    edit: &SetRepeatSectionEdit,
) -> Result<Command, Refusal> {
    let timeline = project.timeline();
    let grid = timeline.measures();
    let replace = edit
        .replace
        .map(|number| bar(grid, number).map(Measure::id))
        .transpose()?;
    let section = match edit.section {
        RepeatChoice::Set(section) => Some(resolve(grid, section)?),
        RepeatChoice::Off => None,
    };
    let anchor = measures::endpoint(grid, names, &edit.at)?;
    if names.staves.find(&edit.staff) != Some(wish.staff()) || !wish.authors_bar(grid, anchor) {
        return Err(target());
    }
    if !eligible(project) {
        return Err(unsupported());
    }
    let groups = timeline
        .repeat_sections()
        .ok_or_else(|| form_refusal(&StructureError::NoncanonicalRepeatForm))?;
    let order = measure_order(grid);
    let covers =
        |section: &RepeatSection| (order[&section.start]..=order[&section.end()]).contains(&anchor);
    if section.is_some_and(|group| !covers(&group)) || (replace.is_none() && section.is_none()) {
        return Err(target());
    }
    if let Some(replace) = replace {
        let current = groups
            .iter()
            .find(|group| group.start == replace && covers(group))
            .ok_or_else(target)?;
        if Some(*current) == section {
            return Err(refuse(
                "repeatUnchanged",
                "This repeat section already has those settings.",
            ));
        }
    }
    timeline
        .with_repeat_section_limit(replace, section, Timeline::MAX_STORED_REPEAT_OCCURRENCES)
        .map_err(|error| form_refusal(&error))?;
    Ok(Command::SetRepeatSection { replace, section })
}

fn resolve(grid: &[Measure], section: RepeatSectionView) -> Result<RepeatSection, Refusal> {
    use RepeatSectionView::{Alternate, Counted};

    let (start, kind) = match section {
        Counted { start, end, times } if start <= end => {
            let times = u8::try_from(times)
                .ok()
                .and_then(|times| RepeatCount::new(times).ok())
                .ok_or_else(range)?;
            (
                bar(grid, start)?,
                RepeatSectionKind::Counted {
                    end: bar(grid, end)?.id(),
                    times,
                },
            )
        }
        Alternate {
            start,
            first,
            second,
            last,
        } if start < first && first < second && second <= last => (
            bar(grid, start)?,
            RepeatSectionKind::Alternate {
                first: bar(grid, first)?.id(),
                second: bar(grid, second)?.id(),
                last: bar(grid, last)?.id(),
            },
        ),
        _ => return Err(range()),
    };
    Ok(RepeatSection {
        start: start.id(),
        kind,
    })
}

fn bar(grid: &[Measure], number: i64) -> Result<&Measure, Refusal> {
    let index = usize::try_from(number)
        .ok()
        .and_then(|number| number.checked_sub(1))
        .ok_or_else(range)?;
    grid.get(index).ok_or_else(range)
}

fn range() -> Refusal {
    refuse(
        "repeatRange",
        "Choose an ordered span of current written bars and 2–255 total plays. Alternate endings need a body and two separate ending spans.",
    )
}

fn target() -> Refusal {
    refuse(
        "repeatTarget",
        "Choose a repeat section that covers the named bar and staff under the caret. To replace or clear a section, identify the existing section at the caret.",
    )
}

fn unsupported() -> Refusal {
    refuse(
        "repeatUnsupported",
        "Repeat editing needs a supported score with complete metered bars, constant quarter-note tempo, and no written tempo marks, audio tracks, grace notes or percussion.",
    )
}

pub(crate) fn storage_limit() -> Refusal {
    refuse(
        "repeatLimit",
        format!(
            "This repeat would exceed the {} local project snapshot limit.",
            crate::project::SNAPSHOT_LIMIT
        ),
    )
}

fn form_refusal(error: &StructureError) -> Refusal {
    match error {
        StructureError::FormTooLong => refuse(
            "repeatLimit",
            format!(
                "Choose a shorter repeat or fewer plays. The form supports up to {} performed bars.",
                Timeline::MAX_STORED_REPEAT_OCCURRENCES
            ),
        ),
        StructureError::RepeatSectionOverlap => refuse(
            "repeatOverlap",
            "Choose a span that does not overlap another repeat section.",
        ),
        StructureError::UnknownRepeatSection(_) => target(),
        StructureError::InvalidRepeatSection | StructureError::UnknownRepeatMeasure(_) => range(),
        StructureError::NoncanonicalRepeatForm => refuse(
            "repeatUnsupported",
            "This score contains a performance order or repeat marks outside the supported repeat shapes.",
        ),
        StructureError::RepeatTempoOutsideForm => refuse(
            "repeatUnsupported",
            "This edit would leave a tempo point outside the performed score.",
        ),
        _ => unsupported(),
    }
}

pub(crate) fn core_refusal(error: &CommandError) -> Refusal {
    match error {
        CommandError::Rejected {
            reason: Rejection::Form(error),
            ..
        } => form_refusal(error),
        _ => refusal(error),
    }
}

#[cfg(test)]
mod tests {
    use librecompose_project_core::{
        Alteration, BarlineEnd, BarlineStart, Fingering, Fret, GraceEvent, GraceEventId, GraceKind,
        LocalOffset, MeasurePosition, Media, Note, NoteId, NoteValue, OrdinaryLength, Part,
        PerformancePosition, Rational, RepeatMarker, SampleRate, Score, Source, SourceId,
        SpelledPitch, Staff, Step, StringNumber, TempoChange, TempoMap, TempoMark, WrittenTempo,
        WrittenValue,
    };
    use serde_json::{Value as Json, json};

    use super::*;
    use crate::{Host, PageRequest, scores};

    fn assert_unsupported(host: &mut Host, project: Project, nonlinear: Option<NonlinearForm>) {
        let request_json =
            json!({"first":1,"count":1,"voice":1,"step":{"base":"quarter","dots":0}});
        let request: PageRequest = serde_json::from_value(request_json.clone()).unwrap();
        let page = host.open_project(project, &request).unwrap();
        assert!(!page.score.repeat_editing);
        assert!(page.score.repeat_sections.is_empty());
        assert_eq!(page.score.nonlinear_form, nonlinear);
        let at = &page.score.measures[0];
        let mut view = request_json;
        view["staff"] = json!(page.staff);
        view["caret"] = json!({"measure":at.measure,"onset":"0"});
        let edit = json!({"call":"submit","page":view,"intent":{
            "session":page.score.session,"expected":page.score.revision,
            "operation":"00000000000000000000000000000001","action":{"do":"edit","edits":[{
                "do":"setRepeatSection","staff":page.staff,
                "at":{"measure":at.measure,"number":1},
                "section":{"kind":"counted","start":1,"end":2,"times":2}
            }]}
        }});
        let answer: Json = serde_json::from_str(&host.answer(&edit.to_string())).unwrap();
        assert_eq!(
            answer["ok"]["reply"]["refusal"]["reason"], "repeatUnsupported",
            "{answer}"
        );
        assert_eq!(answer["ok"]["page"], serde_json::to_value(page).unwrap());
    }

    #[test]
    fn unsupported_profiles_are_refused_in_the_full_score() {
        let blank = scores::project(crate::ScoreChoice::Guitar).unwrap();
        let timeline = blank.timeline();
        let opening = timeline.tempo().changes()[0];
        let time = PerformancePosition::new(Rational::new(4, 1).unwrap());
        let mark = TempoMark::quarter(Rational::new(90, 1).unwrap()).unwrap();
        let changing = timeline
            .clone()
            .with_tempo(TempoMap::new([opening, TempoChange::new(time, mark)]).unwrap());
        let written = timeline
            .clone()
            .with_written_tempos([WrittenTempo::new(
                MeasurePosition::new(timeline.measures()[6].id(), LocalOffset::ZERO),
                mark,
            )])
            .unwrap();
        let irregular = Timeline::new(timeline.measures().iter().enumerate().map(
            |(index, measure)| {
                if index == 6 {
                    Measure::new(
                        measure.id(),
                        OrdinaryLength::new(Rational::new(1, 1).unwrap()).unwrap(),
                    )
                } else {
                    *measure
                }
            },
        ))
        .unwrap();
        let mut form: Vec<_> = timeline.form().collect();
        form.swap(5, 6);
        let arbitrary = timeline.clone().with_form(form).unwrap();
        let unmatched = timeline
            .clone()
            .with_repeat_markers([RepeatMarker::new(
                timeline.measures()[0].id(),
                BarlineStart::RepeatStart,
                BarlineEnd::Normal,
                None,
            )])
            .unwrap();
        for (timeline, nonlinear) in [
            (changing, None),
            (written, None),
            (irregular, None),
            (arbitrary, Some(NonlinearForm::Other)),
            (unmatched, Some(NonlinearForm::Other)),
        ] {
            let project = Project::new(blank.id(), timeline, blank.score().cloned()).unwrap();
            assert_unsupported(&mut Host::default(), project, nonlinear);
        }
        let source = Source::new(
            SourceId::new(900).unwrap(),
            SampleRate::new(48000).unwrap(),
            96000,
        )
        .unwrap();
        let media = Media::new([source], []).unwrap();
        let with_media =
            Project::with_media(blank.id(), timeline.clone(), blank.score().cloned(), media)
                .unwrap();
        assert_unsupported(&mut Host::default(), with_media, None);

        let guitar = &blank.score().unwrap().parts()[0];
        let staff = &guitar.staves()[0];
        let grace = GraceEvent::new(
            GraceEventId::new(901).unwrap(),
            MeasurePosition::new(timeline.measures()[6].id(), LocalOffset::ZERO),
            0,
            GraceKind::Acciaccatura,
            WrittenValue::new(NoteValue::Eighth, 0).unwrap(),
            Note::fretted(
                NoteId::new(902).unwrap(),
                SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap(),
                Fingering::new(StringNumber::new(1).unwrap(), Fret::new(0)),
            ),
        )
        .unwrap();
        let voice = staff.voices()[0]
            .clone()
            .with_grace_events([grace])
            .unwrap();
        let staff = Staff::new(staff.id(), [voice]).unwrap();
        let part = Part::new(guitar.id(), guitar.instrument().clone(), [staff]).unwrap();
        let score = Score::new([part]).unwrap();
        let with_grace = Project::new(blank.id(), timeline.clone(), Some(score)).unwrap();
        assert_unsupported(&mut Host::default(), with_grace, None);

        let percussion = scores::project(crate::ScoreChoice::Percussion).unwrap();
        assert_unsupported(&mut Host::default(), percussion, None);
    }
}
