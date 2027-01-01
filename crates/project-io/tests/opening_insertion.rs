#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use librecompose_project_core::{
    CommandError, PerformancePosition, Project, Rational, Rejection, TempoChange, TempoMap,
    TempoMark, TimeSignature,
};
use librecompose_project_io::{Assigned, Edit, Effect, Error, Intent, Writer};

use fixture::{Fixture, TempProject, bar, op, save};

fn rejected_opening_preserves_the_writer(
    change: impl FnOnce(librecompose_project_core::Timeline) -> librecompose_project_core::Timeline,
) {
    let source = Fixture::shared(120).project;
    let project = Project::new(
        source.id(),
        change(source.timeline().clone().with_tempo(TempoMap::default())),
        source.score().cloned(),
    )
    .unwrap();
    let directory = TempProject::new().unwrap();
    let mut writer = Writer::create(directory.path(), project, &[]).unwrap();
    let saved = save(&mut writer, 1);
    let predecessor = writer.current().unwrap().clone();
    let generation = writer.generation();
    let meter = TimeSignature::COMMON_TIME;
    let request = writer.request(
        op(2),
        Intent::Edit(vec![Edit::InsertOpeningMeasure {
            before: bar(1),
            meter,
        }]),
    );
    let refused = writer.submit(&request);
    assert!(
        matches!(
            refused,
            Err(Error::Command(ref reason))
                if **reason == CommandError::Rejected { command: 0, reason: Rejection::InvalidOpeningInsertion }
        ),
        "the checked writer result was {refused:?}"
    );
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.current(), Some(&predecessor));
    assert_eq!(writer.current().unwrap().revision(), predecessor.revision());
    assert_eq!(
        writer.current().unwrap().identity_watermark(),
        predecessor.identity_watermark()
    );
    assert_eq!(writer.current_version(), Some(saved));
    assert_eq!(writer.history(), (0, 0));
    assert!(!writer.is_fenced());
    assert!(writer.lookup(&request).unwrap().is_none());

    let corrected = writer.request(
        request.operation,
        Intent::Edit(vec![Edit::InsertMeasure {
            before: Some(bar(1)),
            meter,
        }]),
    );
    let receipt = writer.submit(&corrected).unwrap();
    let Effect::Edited(_, assigned) = &receipt.effect else {
        panic!("{receipt:?}")
    };
    assert!(matches!(assigned.as_slice(), [Assigned::Measure(_)]));
    assert_eq!(writer.lookup(&corrected).unwrap(), Some(receipt));
    assert_eq!(writer.history(), (1, 0));
    assert_eq!(writer.version(saved).unwrap().project, predecessor);
}

#[test]
fn the_durable_typed_opening_placement_refuses_reordered_form() {
    rejected_opening_preserves_the_writer(|timeline| {
        let mut order: Vec<_> = timeline.form().collect();
        order.swap(0, 1);
        timeline.with_form(order).unwrap()
    });
}

#[test]
fn the_durable_typed_opening_placement_refuses_a_second_performed_tempo() {
    rejected_opening_preserves_the_writer(|timeline| {
        let tempo = TempoMap::new([
            TempoChange::new(PerformancePosition::ORIGIN, TempoMark::DEFAULT),
            TempoChange::new(
                PerformancePosition::new(Rational::new(4, 1).unwrap()),
                TempoMark::quarter(Rational::new(96, 1).unwrap()).unwrap(),
            ),
        ])
        .unwrap();
        timeline.with_tempo(tempo)
    });
}
