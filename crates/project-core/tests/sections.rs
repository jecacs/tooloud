use librecompose_project_core::*;

fn bar(number: u128) -> MeasureId {
    MeasureId::new(number).unwrap()
}

fn label(text: &str) -> SectionLabel {
    SectionLabel::new(text).unwrap()
}

fn meter() -> TimeSignature {
    TimeSignature::new(4, 4).unwrap()
}

fn staff() -> StaffId {
    StaffId::new(10).unwrap()
}

fn voice() -> VoiceNumber {
    VoiceNumber::new(1).unwrap()
}

fn part() -> PartId {
    PartId::new(11).unwrap()
}

fn project(labels: impl IntoIterator<Item = (MeasureId, SectionLabel)>) -> Project {
    let timeline = Timeline::new((1..=3).map(|id| Measure::with_time_signature(bar(id), meter())))
        .unwrap()
        .with_section_labels(labels)
        .unwrap();
    let position = MeasurePosition::new(bar(1), LocalOffset::ZERO);
    let note = Note::pitched(
        NoteId::new(8).unwrap(),
        SpelledPitch::new(Step::C, Alteration::Natural, 4).unwrap(),
    );
    let quarter = WrittenValue::new(NoteValue::Quarter, 0).unwrap();
    let event = Event::new(EventId::new(9).unwrap(), position, quarter, note).unwrap();
    let staff = Staff::new(staff(), [Voice::new(voice(), [event]).unwrap()]).unwrap();
    let part = Part::new(part(), InstrumentAssignment::piano(), [staff]).unwrap();
    Project::new(
        ProjectId::new(12).unwrap(),
        timeline,
        Some(Score::new([part]).unwrap()),
    )
    .unwrap()
}

fn open(project: Project) -> CommandService {
    CommandService::open(project, SessionId::new(1).unwrap())
}

fn request(service: &CommandService, id: u128, action: Action) -> Request {
    Request {
        project: service.snapshot().id(),
        session: service.session(),
        expected: service.revision(),
        operation: OperationId::new(id).unwrap(),
        action,
    }
}

fn submit(service: &mut CommandService, id: u128, action: Action) -> Receipt {
    service.submit(request(service, id, action)).unwrap()
}

fn edit(command: Command) -> Action {
    Action::Edit {
        commands: vec![command],
        playability: Playability::Report,
    }
}

fn set(measure: MeasureId, text: Option<&str>) -> Command {
    Command::SetSection {
        measure,
        label: text.map(label),
    }
}

#[test]
fn section_labels_are_validated_without_rewriting_them() {
    let text = "🎸".repeat(32);
    assert_eq!(label(&text).as_str(), text);
    let mixed = "Verse & 山 e\u{301}";
    assert_eq!(label(mixed).as_str(), mixed);
    for invalid in [
        "",
        " Verse",
        "Verse\u{a0}",
        "A\tB",
        "A\u{85}B",
        "A\u{2028}B",
        "A\u{2029}B",
        "A\u{202a}B",
        "A\u{202e}B",
        "A\u{2066}B",
        "A\u{2069}B",
        &"🎸".repeat(33),
    ] {
        let error = SectionLabel::new(invalid).unwrap_err();
        assert_eq!(error, ValueError::InvalidSectionLabel);
    }
    assert!(!format!("{:?}", label(mixed)).contains(mixed));

    let initial = project([]);
    let timeline = initial.timeline();
    assert_eq!(
        timeline
            .clone()
            .with_section_labels([(bar(4), label("Verse"))]),
        Err(StructureError::UnknownSectionMeasure(bar(4)))
    );
    assert_eq!(
        timeline
            .clone()
            .with_section_labels([(bar(2), label("Verse")), (bar(2), label("Solo"))]),
        Err(StructureError::DuplicateSectionLabel(bar(2)))
    );
    assert_eq!(
        timeline.clone().with_section_labels(std::iter::repeat_n(
            (bar(2), label("Verse")),
            Timeline::MAX_OCCURRENCES + 1
        )),
        Err(StructureError::TooManySectionLabels)
    );
}

#[test]
fn section_assignment_is_atomic_idempotent_and_independent_of_performance() {
    let original = project([]);
    let mut service = open(original.clone());
    let initial_label = set(bar(2), Some("Verse"));
    let first = request(&service, 1, edit(initial_label.clone()));
    let accepted = service.submit(first.clone()).unwrap();
    assert_eq!(accepted.revision, Revision::new(1));
    let Outcome::Edited {
        region,
        placement,
        results,
        ..
    } = &accepted.outcome
    else {
        panic!("one new section edit");
    };
    assert!(region.is_empty() && placement.is_empty());
    assert_eq!(*results, [CommandResult::SectionSet { measure: bar(2) }]);
    let marked = service.snapshot().clone();
    assert_eq!(
        marked.timeline().section_label(bar(2)),
        Some(&label("Verse"))
    );
    assert_eq!(marked.score(), original.score());
    assert_eq!(marked.identity_watermark(), original.identity_watermark());
    assert_eq!(marked.timeline().tempo(), original.timeline().tempo());
    assert!(
        marked
            .timeline()
            .occurrences()
            .eq(original.timeline().occurrences())
    );
    let rate = SampleRate::new(48_000).unwrap();
    assert_eq!(
        marked.playback(rate).unwrap(),
        original.playback(rate).unwrap()
    );

    let clear = edit(set(bar(2), None));
    let stale = Request {
        operation: OperationId::new(6).unwrap(),
        action: clear.clone(),
        ..first.clone()
    };
    assert!(matches!(
        service.submit(stale),
        Err(CommandError::StaleRevision { .. })
    ));
    assert_eq!(service.submit(first.clone()).unwrap(), accepted);
    let conflict = Request {
        action: clear.clone(),
        ..first.clone()
    };
    assert_eq!(
        service.submit(conflict),
        Err(CommandError::OperationConflict(first.operation))
    );
    let noop = submit(&mut service, 2, edit(initial_label));
    assert_eq!(noop.outcome, Outcome::Unchanged);
    assert_eq!(noop.revision, accepted.revision);
    let invalid = request(&service, 3, edit(set(bar(44), Some("Unused label"))));
    let error = service.submit(invalid).unwrap_err();
    assert_eq!(
        error,
        CommandError::Rejected {
            command: 0,
            reason: Rejection::UnknownMeasure(bar(44))
        }
    );
    assert!(!format!("{error:?}").contains("Unused label"));
    assert_eq!(service.snapshot(), &marked);

    submit(&mut service, 4, clear);
    assert_eq!(service.snapshot(), &original);
    submit(&mut service, 5, Action::Undo);
    assert_eq!(service.snapshot(), &marked);
    assert_eq!(service.submit(first).unwrap(), accepted);
    submit(&mut service, 7, Action::Redo);
    assert_eq!(service.snapshot(), &original);
}

#[test]
fn section_labels_follow_measure_identity_through_grid_edits_and_undo() {
    let mut service = open(project([
        (bar(2), label("Verse")),
        (bar(3), label("Verse")),
    ]));
    submit(
        &mut service,
        1,
        edit(Command::InsertMeasure {
            before: Some(bar(2)),
            length: meter().nominal_length(),
            time_signature: Some(meter()),
            kind: MeasureKind::Regular,
            form: MeasureFormPlacement::InForm,
        }),
    );
    let timeline = service.snapshot().timeline();
    assert_eq!(timeline.measures()[2].id(), bar(2));
    assert_eq!(timeline.section_label(timeline.measures()[1].id()), None);
    let new_meter = TimeSignature::new(3, 4).unwrap();
    submit(
        &mut service,
        2,
        edit(Command::SetMeasureLength {
            measure: bar(2),
            length: new_meter.nominal_length(),
            time_signature: Some(new_meter),
            kind: MeasureKind::Regular,
        }),
    );
    assert_eq!(
        service.snapshot().timeline().section_label(bar(2)),
        Some(&label("Verse"))
    );
    submit(
        &mut service,
        3,
        edit(Command::DeleteMeasure { measure: bar(2) }),
    );
    assert_eq!(service.snapshot().timeline().section_label(bar(2)), None);
    assert_eq!(
        service.snapshot().timeline().section_label(bar(3)),
        Some(&label("Verse"))
    );
    submit(&mut service, 4, Action::Undo);
    assert_eq!(
        service.snapshot().timeline().section_label(bar(2)),
        Some(&label("Verse"))
    );
    assert_eq!(
        service.snapshot().timeline().measures()[2].time_signature(),
        Some(new_meter)
    );
}

#[test]
fn grants_hide_labels_and_delete_with_the_same_authorization_on_any_bar() {
    fn scope(full: bool) -> WorkScope {
        let mut targets = vec![Target::Grid, Target::Form, Target::StaffMarkings(staff())];
        if full {
            targets.push(Target::Measures {
                part: part(),
                measures: vec![bar(1), bar(2), bar(3)],
            });
        }
        WorkScope {
            read: targets.clone(),
            edit: targets,
        }
    }

    let mut views = Vec::new();
    for marked in [false, true] {
        let labels = marked.then(|| (bar(2), label("Unpublished rehearsal")));
        let mut service = open(project(
            labels.into_iter().chain([(bar(3), label("Outro"))]),
        ));
        let denied = service.grant_work(&scope(false)).unwrap();
        let mut delegate = service.work_delegate(denied);
        let work = delegate.open(Playability::Report).unwrap();
        let delete = Command::DeleteMeasure { measure: bar(2) };
        assert_eq!(
            delegate.stage(work, WorkRevision::INITIAL, std::slice::from_ref(&delete)),
            Err(WorkError::OutOfScope { command: 0 })
        );
        let granted = service.grant_work(&scope(true)).unwrap();
        let mut delegate = service.work_delegate(granted);
        let work = delegate.open(Playability::Report).unwrap();
        views.push(delegate.view(Some(work)).unwrap());
        let direct = set(bar(2), Some("Intro"));
        assert_eq!(
            delegate.stage(work, WorkRevision::INITIAL, std::slice::from_ref(&direct)),
            Err(WorkError::UnsupportedCommand { command: 0 })
        );
        let revision = delegate
            .stage(work, WorkRevision::INITIAL, &[delete])
            .unwrap();
        let change = service.work(work).unwrap().changes()[0].id();
        let proposal = service.select(work, revision, &[change]).unwrap();
        assert!(
            !service
                .proposal(proposal)
                .unwrap()
                .writes()
                .contains(&Dependency::SectionLabels)
        );
        let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
        submit(&mut service, 1, Action::Approve { proposal, review });
        assert!(service.snapshot().timeline().measure(bar(2)).is_none());
        assert_eq!(service.snapshot().timeline().section_label(bar(2)), None);
        assert_eq!(
            service.snapshot().timeline().section_label(bar(3)),
            Some(&label("Outro"))
        );

        let propose = request(
            &service,
            2,
            Action::Propose {
                commands: vec![set(bar(3), None)],
                playability: Playability::Report,
            },
        );
        assert_eq!(service.submit(propose.clone()), Err(CommandError::Denied));
        let grant = service
            .grant(
                scope(true)
                    .edit
                    .into_iter()
                    .map(|target| match target {
                        Target::Measures { part, .. } => Target::Measures {
                            part,
                            measures: vec![bar(1), bar(3)],
                        },
                        others => others,
                    })
                    .collect(),
            )
            .unwrap();
        assert_eq!(
            service.delegate(grant).submit(propose),
            Err(CommandError::Denied)
        );
    }
    assert_eq!(views[0], views[1]);
}

#[test]
fn unrelated_staged_work_preserves_a_section_changed_after_staging() {
    let mut service = open(project([(bar(2), label("Verse"))]));
    let target = Target::Measures {
        part: part(),
        measures: vec![bar(1)],
    };
    let grant = service
        .grant_work(&WorkScope {
            read: vec![target.clone()],
            edit: vec![target],
        })
        .unwrap();
    let mut delegate = service.work_delegate(grant);
    let work = delegate.open(Playability::Report).unwrap();
    let rest = Command::InsertRest {
        voice: VoiceSlot::new(staff(), voice()),
        position: MeasurePosition::new(
            bar(1),
            LocalOffset::new(Rational::new(1, 1).unwrap()).unwrap(),
        ),
        value: WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
    };
    let revision = delegate
        .stage(work, WorkRevision::INITIAL, &[rest])
        .unwrap();
    let change = service.work(work).unwrap().changes()[0].id();
    submit(&mut service, 1, edit(set(bar(2), Some("Chorus"))));
    let proposal = service.select(work, revision, &[change]).unwrap();
    let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
    let approved = submit(&mut service, 2, Action::Approve { proposal, review });
    assert!(approved.transaction().is_some());
    assert_eq!(
        service.snapshot().timeline().section_label(bar(2)),
        Some(&label("Chorus"))
    );
}
