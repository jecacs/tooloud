use librecompose_project_core::*;

fn bar(value: u128) -> MeasureId {
    MeasureId::new(value).unwrap()
}

fn grid(ids: impl IntoIterator<Item = u128>) -> Timeline {
    Timeline::new(
        ids.into_iter()
            .map(|id| Measure::with_time_signature(bar(id), TimeSignature::COMMON_TIME)),
    )
    .unwrap()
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

fn alternate(start: u128, first: u128, second: u128, last: u128) -> RepeatSection {
    RepeatSection {
        start: bar(start),
        kind: RepeatSectionKind::Alternate {
            first: bar(first),
            second: bar(second),
            last: bar(last),
        },
    }
}

fn raw_marker(id: u128, start: bool, times: Option<RepeatCount>, passes: &[u8]) -> RepeatMarker {
    RepeatMarker::new(
        bar(id),
        if start {
            BarlineStart::RepeatStart
        } else {
            BarlineStart::Normal
        },
        times.map_or(BarlineEnd::Normal, |times| BarlineEnd::RepeatEnd { times }),
        (!passes.is_empty()).then(|| Ending::new(passes.iter().copied()).unwrap()),
    )
}

#[test]
fn signs_and_order_round_trip_with_adjacent_sections_and_nonsorted_ids() {
    let source = grid([8, 3, 5, 6, 9, 10, 4, 2, 1, 7, 11, 12, 13]);
    let sections = [
        alternate(8, 5, 9, 10),
        counted(4, 4, 3),
        counted(2, 1, 2),
        alternate(7, 11, 12, 13),
    ];
    let order = [
        8, 3, 5, 6, 8, 3, 9, 10, 4, 4, 4, 2, 1, 2, 1, 7, 11, 7, 12, 13,
    ]
    .map(bar);
    let twice = Some(RepeatCount::TWICE);
    let marks = [
        raw_marker(8, true, None, &[]),
        raw_marker(5, false, None, &[1]),
        raw_marker(6, false, twice, &[1]),
        raw_marker(9, false, None, &[2]),
        raw_marker(10, false, None, &[2]),
        raw_marker(4, true, Some(RepeatCount::new(3).unwrap()), &[]),
        raw_marker(2, true, None, &[]),
        raw_marker(1, false, twice, &[]),
        raw_marker(7, true, None, &[]),
        raw_marker(11, false, twice, &[1]),
        raw_marker(12, false, None, &[2]),
        raw_marker(13, false, None, &[2]),
    ];
    let input = source
        .clone()
        .with_form(order)
        .unwrap()
        .with_repeat_markers(marks.clone())
        .unwrap();
    assert_eq!(
        input.repeat_sections().as_deref(),
        Some(sections.as_slice())
    );
    let authored = source.with_repeat_sections(&sections).unwrap();
    assert_eq!(authored, input);
    assert_eq!(authored.form().collect::<Vec<_>>(), order);
    assert_eq!(authored.repeat_markers(), marks);
    let visits = authored.transition_visits().unwrap();
    for (from, to) in [(8, 3), (9, 10), (2, 1), (12, 13), (4, 4)] {
        assert!(visits.permits(bar(from), bar(to)), "{from} → {to}");
    }
    for (from, to) in [(3, 5), (3, 9), (8, 5), (10, 4), (1, 7), (7, 11), (99, 99)] {
        assert!(!visits.permits(bar(from), bar(to)), "{from} → {to}");
    }
}

#[test]
fn alternate_expansion_retains_exact_clock_with_mixed_meter_and_labels() {
    let slow = TempoMark::quarter(Rational::new(120, 1).unwrap()).unwrap();
    let tempos = TempoMap::new([
        TempoChange::new(PerformancePosition::ORIGIN, slow),
        TempoChange::new(PerformancePosition::new(Rational::new(4, 1).unwrap()), slow),
    ])
    .unwrap();
    let label = SectionLabel::new("Bridge").unwrap();
    let source = Timeline::new([(4, 4), (3, 4), (6, 8), (4, 4)].into_iter().zip(1..).map(
        |((beats, unit), number)| {
            Measure::with_time_signature(bar(number), TimeSignature::new(beats, unit).unwrap())
        },
    ))
    .unwrap()
    .with_tempo(tempos.clone())
    .with_section_labels([(bar(3), label.clone())])
    .unwrap();
    let marked = source
        .with_repeat_sections(&[alternate(1, 2, 3, 3)])
        .unwrap();
    assert_eq!(marked.tempo(), &tempos);
    assert_eq!(marked.section_label(bar(3)), Some(&label));
    let at = |beat| PerformancePosition::new(Rational::new(beat, 1).unwrap());
    let rate = SampleRate::new(48_000).unwrap();
    let played: Vec<_> = marked
        .occurrences()
        .map(|(occurrence, start)| {
            (
                occurrence.measure(),
                occurrence.pass(),
                marked.tempo().frame(start, rate).unwrap().get(),
            )
        })
        .collect();
    assert_eq!(
        played,
        vec![
            (bar(1), 1, 0),
            (bar(2), 1, 96_000),
            (bar(1), 2, 168_000),
            (bar(3), 1, 264_000),
            (bar(4), 1, 336_000)
        ]
    );
    assert_eq!(marked.end(), at(18));
    assert_eq!(
        marked.with_repeat_section(Some(bar(1)), None).unwrap(),
        source
    );

    let late = TempoMap::new([
        TempoChange::new(PerformancePosition::ORIGIN, slow),
        TempoChange::new(at(17), slow),
    ])
    .unwrap();
    let late = marked.with_tempo(late);
    assert!(
        Project::new(ProjectId::new(1).unwrap(), late.clone(), None)
            .unwrap()
            .has_repeat_editing_profile()
    );
    assert_eq!(
        late.with_repeat_section(Some(bar(1)), None),
        Err(StructureError::RepeatTempoOutsideForm)
    );
}

#[test]
fn counted_repeat_validates_single_bar_counts_and_the_exact_expansion_bounds() {
    for times in [2, 3, 255] {
        let source = grid([19]);
        let repeat = counted(19, 19, times);
        let timeline = source.with_repeat_section(None, Some(repeat)).unwrap();
        assert_eq!(timeline.repeat_sections(), Some(vec![repeat]));
        assert_eq!(
            timeline.repeat_markers(),
            &[raw_marker(
                19,
                true,
                Some(RepeatCount::new(times).unwrap()),
                &[]
            )]
        );
        assert_eq!(timeline.occurrences().len(), usize::from(times));
        assert_eq!(
            timeline.occurrences().last().unwrap().0.pass(),
            u32::from(times)
        );
    }
    for invalid in [0, 1] {
        assert_eq!(
            RepeatCount::new(invalid),
            Err(ValueError::InvalidRepeatCount(invalid))
        );
    }

    let repeat = counted(1, 257, 255);
    let exact = grid(1..=258).with_repeat_sections(&[repeat]).unwrap();
    assert_eq!(exact.form().len(), 65_536);
    assert_eq!(exact.form().last(), Some(bar(258)));
    assert_eq!(exact.occurrences_of(bar(257)).len(), 255);
    let reopened = grid(1..=258)
        .with_form(exact.form())
        .unwrap()
        .with_repeat_markers(exact.repeat_markers().iter().cloned())
        .unwrap();
    assert_eq!(reopened.repeat_sections(), Some(vec![repeat]));
    assert_eq!(
        grid(1..=259).with_repeat_sections(&[repeat]),
        Err(StructureError::FormTooLong)
    );

    let cap = Timeline::MAX_STORED_REPEAT_OCCURRENCES;
    let counted = counted(1, 16, 255);
    let source = grid(1..=32);
    assert_eq!(
        source
            .with_repeat_sections_limit(&[counted], cap)
            .unwrap()
            .form()
            .len(),
        4_096
    );
    assert_eq!(
        grid(1..=33).with_repeat_sections_limit(&[counted], cap),
        Err(StructureError::FormTooLong)
    );
    assert_eq!(
        grid(1..=33).with_repeat_section_limit(None, Some(counted), cap),
        Err(StructureError::FormTooLong)
    );
}

#[test]
fn checked_edit_refuses_invalid_ranges_wrong_replace_and_overlap_before_limit() {
    let source = grid([5, 4, 3, 2, 1]);
    let first = counted(5, 4, 2);
    let next = counted(3, 2, 2);
    assert_eq!(source.repeat_sections(), Some(vec![]));
    assert_eq!(
        source.with_repeat_section(None, None),
        Err(StructureError::InvalidRepeatSection)
    );
    assert_eq!(
        source.with_repeat_sections(&[next, first]),
        Err(StructureError::InvalidRepeatSection)
    );
    assert_eq!(
        source.with_repeat_sections(&[first, first]),
        Err(StructureError::RepeatSectionOverlap)
    );
    for section in [
        counted(4, 5, 2),
        alternate(4, 4, 3, 2),
        alternate(5, 3, 3, 2),
        alternate(5, 4, 2, 3),
    ] {
        assert_eq!(
            source.with_repeat_sections(&[section]),
            Err(StructureError::InvalidRepeatSection)
        );
    }
    assert_eq!(
        source.with_repeat_section(None, Some(alternate(5, 4, 99, 1))),
        Err(StructureError::UnknownRepeatMeasure(bar(99)))
    );
    let marked = source.with_repeat_sections(&[next]).unwrap();
    assert_eq!(
        marked.with_repeat_section(Some(bar(2)), None),
        Err(StructureError::UnknownRepeatSection(bar(2)))
    );
    assert_eq!(
        marked.with_repeat_section_limit(None, Some(counted(5, 2, 255)), 6),
        Err(StructureError::RepeatSectionOverlap)
    );
    let both = marked.with_repeat_section(None, Some(first)).unwrap();
    assert_eq!(
        both.with_repeat_section(Some(bar(3)), Some(counted(4, 2, 2))),
        Err(StructureError::RepeatSectionOverlap)
    );
    let changed = both
        .with_repeat_section(Some(bar(5)), Some(counted(5, 4, 3)))
        .unwrap();
    assert_eq!(
        changed.repeat_sections(),
        Some(vec![counted(5, 4, 3), next])
    );
    assert_eq!(
        changed.with_repeat_section(Some(bar(5)), None).unwrap(),
        marked
    );
}

#[test]
fn legacy_order_and_malformed_signs_stay_representable_without_editing_authority() {
    let source = grid(1..=7);
    let written = [1, 2, 3, 4, 5, 6, 7].map(bar);
    let performed = [1, 2, 3, 1, 4, 5, 6, 7].map(bar);
    let first = raw_marker(1, true, None, &[]);
    let one = raw_marker(2, false, None, &[1]);
    let end = raw_marker(3, false, Some(RepeatCount::TWICE), &[1]);
    let two = raw_marker(4, false, None, &[2]);
    let last = raw_marker(5, false, None, &[2]);
    let raw = source.clone().with_form(performed).unwrap();
    let marked = raw
        .clone()
        .with_repeat_markers([
            first.clone(),
            one.clone(),
            end.clone(),
            two.clone(),
            last.clone(),
        ])
        .unwrap();
    assert_eq!(marked.repeat_sections(), Some(vec![alternate(1, 2, 4, 5)]));
    assert_eq!(
        marked.clone().with_form(written).unwrap().repeat_sections(),
        None
    );
    assert_eq!(
        marked
            .with_repeat_markers([first.clone()])
            .unwrap()
            .repeat_sections(),
        None
    );
    for marks in [
        vec![one.clone(), end.clone(), two.clone(), last.clone()],
        vec![first.clone(), end.clone(), two.clone(), last.clone()],
        vec![first.clone(), one.clone(), end.clone(), last.clone()],
        vec![
            first.clone(),
            one.clone(),
            end.clone(),
            raw_marker(4, false, None, &[1, 2]),
            last.clone(),
        ],
        vec![
            first.clone(),
            raw_marker(2, true, None, &[1]),
            end.clone(),
            two.clone(),
            last.clone(),
        ],
        vec![
            first.clone(),
            one.clone(),
            raw_marker(3, false, Some(RepeatCount::new(3).unwrap()), &[1]),
            two.clone(),
            last.clone(),
        ],
        vec![
            first.clone(),
            one,
            end,
            two,
            raw_marker(5, false, Some(RepeatCount::TWICE), &[2]),
        ],
    ] {
        let timeline = raw.clone().with_repeat_markers(marks).unwrap();
        assert_eq!(timeline.repeat_sections(), None);
        assert!(timeline.transition_visits().is_none());
        assert_eq!(timeline.form().collect::<Vec<_>>(), performed);
    }
    assert_eq!(raw.repeat_sections(), None);
    assert_eq!(
        raw.with_repeat_section(None, Some(counted(6, 7, 2))),
        Err(StructureError::NoncanonicalRepeatForm)
    );
    assert_eq!(
        source.with_repeat_markers([first.clone(), first]),
        Err(StructureError::DuplicateRepeatMarker(bar(1)))
    );
}

#[test]
fn repeat_command_keeps_one_history_step_and_is_trusted_local_only() {
    let source = Project::new(ProjectId::new(1).unwrap(), grid(1..=4), None).unwrap();
    let mut service = CommandService::open(source.clone(), SessionId::new(1).unwrap());
    let repeat = alternate(1, 2, 3, 3);
    let set = |replace, section| Command::SetRepeatSection { replace, section };
    let edit = |command| Action::Edit {
        commands: vec![command],
        playability: Playability::Report,
    };
    let request = |service: &CommandService, id, action| Request {
        project: source.id(),
        session: service.session(),
        expected: service.revision(),
        operation: OperationId::new(id).unwrap(),
        action,
    };
    let create = request(&service, 1, edit(set(None, Some(repeat))));
    let accepted = service.submit(create.clone()).unwrap();
    assert!(
        matches!(&accepted.outcome, Outcome::Edited { region, placement, results, .. }
        if region.is_empty() && placement == &[PlacementChange::Form] && results == &[CommandResult::RepeatSectionChanged])
    );
    let marked = service.snapshot().clone();
    assert_eq!(service.undo_stack().len(), 1);
    assert_eq!(
        marked.timeline().form().collect::<Vec<_>>(),
        [1, 2, 1, 3, 4].map(bar)
    );
    assert_eq!(marked.identity_watermark(), source.identity_watermark());
    assert_eq!(service.submit(create.clone()).unwrap(), accepted);
    assert_eq!(
        service
            .submit(request(&service, 2, edit(set(Some(bar(1)), Some(repeat)))))
            .unwrap()
            .outcome,
        Outcome::Unchanged
    );
    assert_eq!(service.revision(), accepted.revision);
    assert_eq!(service.undo_stack().len(), 1);
    assert!(matches!(
        service.submit(Request {
            operation: OperationId::new(3).unwrap(),
            ..create.clone()
        }),
        Err(CommandError::StaleRevision { .. })
    ));
    let conflict = Request {
        action: edit(set(Some(bar(1)), None)),
        ..create.clone()
    };
    assert_eq!(
        service.submit(conflict),
        Err(CommandError::OperationConflict(create.operation))
    );
    let proposal = Action::Propose {
        commands: vec![set(Some(bar(1)), None)],
        playability: Playability::Report,
    };
    assert_eq!(
        service.submit(request(&service, 4, proposal)),
        Err(CommandError::Denied)
    );
    assert_eq!(service.snapshot(), &marked);
    service.submit(request(&service, 5, Action::Undo)).unwrap();
    assert_eq!(service.snapshot(), &source);
    assert_eq!(service.submit(create).unwrap(), accepted);
    assert_eq!(service.snapshot(), &source);
    service.submit(request(&service, 6, Action::Redo)).unwrap();
    assert_eq!(service.snapshot(), &marked);
    service
        .submit(request(&service, 7, edit(set(Some(bar(1)), None))))
        .unwrap();
    assert_eq!(service.snapshot(), &source);
}

#[test]
fn shared_admission_requires_regular_meter_and_a_constant_performed_rate() {
    let source = grid(1..=4);
    let at = |beat| PerformancePosition::new(Rational::new(beat, 1).unwrap());
    let late = |position, mark| {
        TempoMap::new([
            TempoChange::new(PerformancePosition::ORIGIN, TempoMark::DEFAULT),
            TempoChange::new(at(position), mark),
        ])
        .unwrap()
    };
    let equivalent = TempoMark::new(
        WrittenValue::new(NoteValue::Quarter, 1).unwrap(),
        Rational::new(80, 1).unwrap(),
    )
    .unwrap();
    let valid = source.clone().with_tempo(late(7, equivalent));
    let project = |timeline| Project::new(ProjectId::new(1).unwrap(), timeline, None).unwrap();
    assert!(project(valid).has_repeat_editing_profile());
    let variable = TempoMark::quarter(Rational::new(90, 1).unwrap()).unwrap();
    let two_quarters = OrdinaryLength::new(Rational::new(2, 1).unwrap()).unwrap();
    let meter = TimeSignature::COMMON_TIME;
    for unsupported in [
        source.clone().with_tempo(late(7, variable)),
        source.clone().with_tempo(late(16, equivalent)),
        source
            .with_written_tempos([WrittenTempo::new(
                MeasurePosition::new(bar(1), LocalOffset::ZERO),
                TempoMark::DEFAULT,
            )])
            .unwrap(),
        Timeline::new([Measure::new(bar(1), two_quarters)]).unwrap(),
        Timeline::new([Measure::pickup(bar(1), two_quarters, meter).unwrap()]).unwrap(),
        Timeline::new([
            Measure::with_meter(bar(1), two_quarters, meter, MeasureKind::Regular).unwrap(),
        ])
        .unwrap(),
    ] {
        assert!(!project(unsupported).has_repeat_editing_profile());
    }
}

#[test]
fn grid_and_form_grants_do_not_authorize_the_repeat_section_command() {
    let project = Project::new(ProjectId::new(1).unwrap(), grid(1..=4), None).unwrap();
    let mut service = CommandService::open(project.clone(), SessionId::new(1).unwrap());
    let command = Command::SetRepeatSection {
        replace: None,
        section: Some(counted(1, 2, 2)),
    };
    let grant = service.grant(vec![Target::Grid, Target::Form]).unwrap();
    let request = Request {
        project: project.id(),
        session: service.session(),
        expected: service.revision(),
        operation: OperationId::new(1).unwrap(),
        action: Action::Propose {
            commands: vec![command.clone()],
            playability: Playability::Report,
        },
    };
    assert_eq!(
        service.delegate(grant).submit(request),
        Err(CommandError::Denied)
    );

    let scope = WorkScope {
        read: vec![Target::Grid, Target::Form],
        edit: vec![Target::Grid, Target::Form],
    };
    let grant = service.grant_work(&scope).unwrap();
    let mut delegate = service.work_delegate(grant);
    let work = delegate.open(Playability::Report).unwrap();
    assert_eq!(
        delegate.stage(work, WorkRevision::INITIAL, &[command]),
        Err(WorkError::UnsupportedCommand { command: 0 })
    );
    assert_eq!(
        service.work(work).unwrap().revision(),
        WorkRevision::INITIAL
    );
    assert_eq!(service.snapshot(), &project);
}
