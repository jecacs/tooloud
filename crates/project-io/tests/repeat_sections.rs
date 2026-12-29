#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{Fixture, TempProject, bar, op, save};
use librecompose_project_core::{
    Action, Command, Measure, MeasureId, Outcome, Playability, Project, RepeatCount, RepeatSection,
    RepeatSectionKind, Request as CoreRequest, SectionLabel, TimeSignature, Timeline,
};
use librecompose_project_io::{Edit, Effect, Error, Intent, Request, Writer};

fn basis(bars: u128) -> Project {
    let source = Fixture::shared(120).project;
    let timeline = Timeline::new(
        (1..=bars).map(|id| Measure::with_time_signature(bar(id), TimeSignature::COMMON_TIME)),
    )
    .unwrap()
    .with_section_labels([(bar(4), SectionLabel::new("Bridge").unwrap())])
    .unwrap();
    Project::new(source.id(), timeline, source.score().cloned()).unwrap()
}

fn counted(start: u128, end: u128, times: u8) -> RepeatSection {
    RepeatSection {
        start: bar(start),
        kind: RepeatSectionKind::Counted {
            end: bar(end),
            times: RepeatCount::new(times).unwrap(),
        },
    }
}

fn alternate() -> RepeatSection {
    RepeatSection {
        start: bar(1),
        kind: RepeatSectionKind::Alternate {
            first: bar(2),
            second: bar(3),
            last: bar(3),
        },
    }
}

fn request(
    writer: &Writer,
    id: u128,
    replace: Option<MeasureId>,
    section: Option<RepeatSection>,
) -> Request {
    writer.request(
        op(id),
        Intent::Edit(vec![Edit::SetRepeatSection { replace, section }]),
    )
}

fn assert_form(project: &Project, order: &[u128], sections: &[RepeatSection]) {
    assert_eq!(
        project.timeline().form().collect::<Vec<_>>(),
        order.iter().copied().map(bar).collect::<Vec<_>>()
    );
    assert_eq!(
        project.timeline().repeat_sections().as_deref(),
        Some(sections)
    );
}

#[test]
fn managed_repeat_history_replays_restores_and_retains_written_identities() {
    let directory = TempProject::new().unwrap();
    let original = basis(4);
    let mut writer = Writer::create(directory.path(), original.clone(), &[]).unwrap();
    let before = save(&mut writer, 1);
    let alternate = alternate();
    let stale = request(&writer, 2, None, Some(counted(4, 4, 2)));
    let create = request(&writer, 3, None, Some(alternate));
    let conflict = request(&writer, 3, None, Some(counted(1, 2, 3)));
    let core = writer
        .submit_editor(CoreRequest {
            project: create.scope.project,
            session: create.session,
            operation: create.operation,
            expected: create.expected,
            action: Action::Edit {
                commands: vec![Command::SetRepeatSection {
                    replace: None,
                    section: Some(alternate),
                }],
                playability: Playability::Report,
            },
        })
        .unwrap()
        .unwrap();
    assert!(matches!(core.outcome, Outcome::Edited { .. }));
    let accepted = writer.lookup(&create).unwrap().unwrap();
    assert!(matches!(&accepted.effect, Effect::Edited(_, ids) if ids.is_empty()));
    assert_eq!(accepted.revision.get(), create.expected.get() + 1);
    let marked = writer.current().unwrap().clone();
    assert_form(&marked, &[1, 2, 1, 3, 4], &[alternate]);
    assert_eq!(marked.score(), original.score());
    assert_eq!(marked.identity_watermark(), original.identity_watermark());
    assert_eq!(
        marked.timeline().section_label(bar(4)),
        original.timeline().section_label(bar(4))
    );
    assert_eq!(writer.history(), (1, 0));
    let generation = writer.generation();
    assert_eq!(writer.submit(&create).unwrap(), accepted);
    assert!(matches!(writer.submit(&stale), Err(Error::StaleRequest)));
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.current(), Some(&marked));

    writer.submit(&writer.request(op(4), Intent::Undo)).unwrap();
    assert_form(writer.current().unwrap(), &[1, 2, 3, 4], &[]);
    assert_eq!(writer.submit(&create).unwrap(), accepted);
    assert_eq!(writer.history(), (0, 1));
    writer.submit(&writer.request(op(5), Intent::Redo)).unwrap();
    assert_form(writer.current().unwrap(), &[1, 2, 1, 3, 4], &[alternate]);
    let first = save(&mut writer, 6);
    let diff = writer.diff(before, first).unwrap();
    assert!(diff.timeline_changed);
    assert!(!diff.score_changed && !diff.media_changed && !diff.song_metadata_changed);
    assert!(diff.notes.is_empty() && diff.events.is_empty() && diff.transitions.is_empty());

    let adjacent = counted(4, 4, 2);
    writer
        .submit(&request(&writer, 7, None, Some(adjacent)))
        .unwrap();
    assert_form(
        writer.current().unwrap(),
        &[1, 2, 1, 3, 4, 4],
        &[alternate, adjacent],
    );
    let replacement = counted(1, 3, 3);
    writer
        .submit(&request(&writer, 8, Some(bar(1)), Some(replacement)))
        .unwrap();
    assert_form(
        writer.current().unwrap(),
        &[1, 2, 3, 1, 2, 3, 1, 2, 3, 4, 4],
        &[replacement, adjacent],
    );
    writer
        .submit(&request(&writer, 9, Some(bar(1)), None))
        .unwrap();
    assert_form(writer.current().unwrap(), &[1, 2, 3, 4, 4], &[adjacent]);
    let clear = request(&writer, 10, Some(bar(4)), None);
    writer.submit(&clear).unwrap();
    assert_form(writer.current().unwrap(), &[1, 2, 3, 4], &[]);
    let linear = save(&mut writer, 11);
    writer.close_clean().unwrap();

    let mut reopened = Writer::open(directory.path()).unwrap();
    assert_ne!(reopened.session(), create.session);
    assert!(reopened.recovery_offer().is_none());
    assert_eq!(reopened.current_version(), Some(linear));
    assert_form(reopened.current().unwrap(), &[1, 2, 3, 4], &[]);
    assert_eq!(reopened.lookup(&create).unwrap(), Some(accepted.clone()));
    assert_eq!(reopened.submit(&create).unwrap(), accepted);
    let restore = reopened.request(op(12), Intent::Restore(first));
    assert!(
        matches!(reopened.submit(&restore).unwrap().effect, Effect::Edited(_, ids) if ids.is_empty())
    );
    assert_form(reopened.current().unwrap(), &[1, 2, 1, 3, 4], &[alternate]);
    assert_eq!(reopened.current().unwrap().score(), original.score());
    assert_eq!(
        reopened.current().unwrap().identity_watermark(),
        original.identity_watermark()
    );
    reopened
        .submit(&reopened.request(op(13), Intent::Undo))
        .unwrap();
    assert_form(reopened.current().unwrap(), &[1, 2, 3, 4], &[]);
    reopened.close_clean().unwrap();
}

#[test]
fn large_repeat_saves_at_4096_and_rejects_the_4097th_without_a_receipt() {
    let at_cap = TempProject::new().unwrap();
    let mut writer = Writer::create(at_cap.path(), basis(32), &[]).unwrap();
    let section = counted(1, 16, 255);
    let edit = request(&writer, 1, None, Some(section));
    let wire = edit.to_bytes().unwrap();
    assert!(wire.len() < 512);
    assert_eq!(Request::from_bytes(&wire).unwrap(), edit);
    let receipt = writer.submit(&edit).unwrap();
    assert!(matches!(receipt.effect, Effect::Edited(_, ref ids) if ids.is_empty()));
    let form = writer.current().unwrap().timeline().form();
    assert!(form.eq((1..=16).cycle().take(4080).chain(17..=32).map(bar)));
    let saved = save(&mut writer, 2);
    writer.close_clean().unwrap();
    let writer = Writer::open(at_cap.path()).unwrap();
    assert_eq!(writer.current_version(), Some(saved));
    assert_eq!(writer.current().unwrap().timeline().form().len(), 4096);
    assert_eq!(writer.lookup(&edit).unwrap(), Some(receipt));

    let overflow = TempProject::new().unwrap();
    let original = basis(33);
    let mut writer = Writer::create(overflow.path(), original.clone(), &[]).unwrap();
    let saved = save(&mut writer, 1);
    let digest = writer.version(saved).unwrap().digest;
    let generation = writer.generation();
    let oversized = request(&writer, 2, None, Some(section));
    assert!(matches!(
        writer.submit(&oversized),
        Err(Error::Limit("repeat form"))
    ));
    assert!(!writer.is_fenced());
    assert_eq!(writer.lookup(&oversized).unwrap(), None);
    assert_eq!(writer.history(), (0, 0));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.current().unwrap().revision(), original.revision());
    assert_eq!(writer.current(), Some(&original));
    assert_eq!(writer.version(saved).unwrap().digest, digest);
    assert!(!writer.is_dirty());
    writer
        .submit(&request(&writer, 2, None, Some(counted(1, 16, 254))))
        .unwrap();
}

#[test]
fn repeat_admission_refuses_outside_tempo_points_without_retiming_or_writing() {
    use librecompose_project_core::{
        CommandError, PerformancePosition, Rational, Rejection, StructureError, TempoChange,
        TempoMap, TempoMark,
    };

    let original = basis(4);
    let map = TempoMap::new([
        TempoChange::new(PerformancePosition::ORIGIN, TempoMark::DEFAULT),
        TempoChange::new(
            PerformancePosition::new(Rational::new(17, 1).unwrap()),
            TempoMark::DEFAULT,
        ),
    ])
    .unwrap();
    let make = |timeline| Project::new(original.id(), timeline, original.score().cloned()).unwrap();

    let directory = TempProject::new().unwrap();
    let linear = make(original.timeline().clone().with_tempo(map.clone()));
    let mut writer = Writer::create(directory.path(), linear.clone(), &[]).unwrap();
    let saved = save(&mut writer, 1);
    let generation = writer.generation();
    let create = request(&writer, 2, None, Some(alternate()));
    assert!(matches!(
        writer.submit(&create),
        Err(Error::Unsupported("repeat project profile"))
    ));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.lookup(&create).unwrap(), None);
    assert_eq!(writer.current(), Some(&linear));
    assert_eq!(writer.current_version(), Some(saved));
    writer.close_clean().unwrap();

    let directory = TempProject::new().unwrap();
    let marked = make(
        original
            .timeline()
            .with_repeat_sections(&[alternate()])
            .unwrap()
            .with_tempo(map),
    );
    let mut writer = Writer::create(directory.path(), marked.clone(), &[]).unwrap();
    let saved = save(&mut writer, 1);
    let generation = writer.generation();
    let clear = request(&writer, 2, Some(bar(1)), None);
    assert!(
        matches!(writer.submit(&clear), Err(Error::Command(error)) if matches!(
            *error, CommandError::Rejected { reason: Rejection::Form(StructureError::RepeatTempoOutsideForm), .. }
        ))
    );
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.lookup(&clear).unwrap(), None);
    assert_eq!(writer.current(), Some(&marked));
    assert_eq!(writer.current_version(), Some(saved));
    assert!(!writer.is_dirty());
}
