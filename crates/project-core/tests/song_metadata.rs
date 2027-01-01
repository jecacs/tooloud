use librecompose_project_core::{
    Action, Alteration, Anchor, Clip, ClipId, Command, CommandError, CommandResult, CommandService,
    Dependency, Event, EventId, Evidence, InstrumentAssignment, LocalOffset, Measure, MeasureId,
    MeasurePosition, Media, Note, NoteId, NoteValue, OperationId, OrdinaryLength, Outcome, Part,
    PartId, PerformancePosition, Playability, Project, ProjectId, Rational, Receipt, Rejection,
    Request, Revision, SampleRate, Score, SessionId, SongMetadata, Source, SourceFrame, SourceId,
    SourceRange, SpelledPitch, Staff, StaffId, Step, Target, Timeline, Track, TrackId, ValueError,
    Voice, VoiceNumber, VoiceSlot, WorkError, WorkRevision, WorkScope, WrittenValue,
};

fn project() -> Project {
    let length = OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap();
    let measure = MeasureId::new(20).unwrap();
    let timeline = Timeline::new([Measure::new(measure, length)]).unwrap();
    let event = Event::new(
        EventId::new(30).unwrap(),
        MeasurePosition::new(measure, LocalOffset::ZERO),
        WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
        Note::pitched(
            NoteId::new(40).unwrap(),
            SpelledPitch::new(Step::C, Alteration::Natural, 4).unwrap(),
        ),
    )
    .unwrap();
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), [event]).unwrap();
    let staff = Staff::new(StaffId::new(50).unwrap(), [voice]).unwrap();
    let part = Part::new(
        PartId::new(60).unwrap(),
        InstrumentAssignment::piano(),
        [staff],
    )
    .unwrap();
    let source = SourceId::new(70).unwrap();
    let clip = Clip::new(
        ClipId::new(80).unwrap(),
        source,
        SourceRange::new(SourceFrame::new(0), SourceFrame::new(48_000)).unwrap(),
        Anchor::Beat(PerformancePosition::ORIGIN),
    );
    let media = Media::new(
        [Source::new(source, SampleRate::new(48_000).unwrap(), 48_000).unwrap()],
        [Track::new(TrackId::new(75).unwrap(), [clip]).unwrap()],
    )
    .unwrap();
    Project::with_media(
        ProjectId::new(10).unwrap(),
        timeline,
        Some(Score::new([part]).unwrap()),
        media,
    )
    .unwrap()
}

fn edit(commands: impl IntoIterator<Item = Command>) -> Action {
    Action::Edit {
        commands: commands.into_iter().collect(),
        playability: Playability::Report,
    }
}

fn request(service: &CommandService, operation: u128, action: Action) -> Request {
    Request {
        project: service.snapshot().id(),
        session: service.session(),
        expected: service.revision(),
        operation: OperationId::new(operation).unwrap(),
        action,
    }
}

fn submit(service: &mut CommandService, operation: u128, action: Action) -> Receipt {
    service.submit(request(service, operation, action)).unwrap()
}

fn credits(title: &str, artist: &str, author: &str) -> Command {
    Command::SetSongMetadata {
        metadata: SongMetadata::new(title, artist, author).unwrap(),
    }
}

fn rest() -> Command {
    Command::InsertRest {
        voice: VoiceSlot::new(StaffId::new(50).unwrap(), VoiceNumber::new(1).unwrap()),
        position: MeasurePosition::new(
            MeasureId::new(20).unwrap(),
            LocalOffset::new(Rational::new(1, 1).unwrap()).unwrap(),
        ),
        value: WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
    }
}

fn fields(project: &Project) -> (&str, &str, &str) {
    let metadata = project.song_metadata();
    (metadata.title(), metadata.artist(), metadata.author())
}

#[test]
fn all_song_credits_share_one_undo_without_changing_music_or_identities() {
    let original = project();
    let mut service = CommandService::open(original.clone(), SessionId::new(1).unwrap());
    assert_eq!(fields(service.snapshot()), ("", "", ""));

    let metadata = SongMetadata::new("Étude <8>", "泉 & Vale", "Nia d'Or").unwrap();
    let set = request(&service, 1, edit([Command::SetSongMetadata { metadata }]));
    let receipt = service.submit(set).unwrap();
    let Outcome::Edited {
        results,
        region,
        placement,
        ..
    } = receipt.outcome
    else {
        panic!("setting credits must edit the project");
    };
    assert_eq!(results, [CommandResult::SongMetadataSet]);
    assert!(region.is_empty());
    assert!(placement.is_empty());
    assert_eq!(service.undo_stack().len(), 1);
    assert_ne!(service.snapshot(), &original);

    let expect = |service: &CommandService, revision, credits| {
        assert_eq!(service.revision(), Revision::new(revision));
        let current = service.snapshot();
        assert_eq!(fields(current), credits);
        assert_eq!(current.id(), original.id());
        assert_eq!(current.timeline(), original.timeline());
        assert_eq!(current.score(), original.score());
        assert_eq!(current.media(), original.media());
        assert_eq!(current.identity_watermark(), 80_u128.to_be_bytes());
    };
    expect(&service, 1, ("Étude <8>", "泉 & Vale", "Nia d'Or"));

    service.submit(request(&service, 2, Action::Undo)).unwrap();
    expect(&service, 2, ("", "", ""));
    assert_eq!(service.snapshot(), &original);

    service.submit(request(&service, 3, Action::Redo)).unwrap();
    expect(&service, 3, ("Étude <8>", "泉 & Vale", "Nia d'Or"));
}

#[test]
fn credit_values_preserve_unicode_scalars_and_reject_invalid_fields() {
    assert!(SongMetadata::default().is_empty());
    assert_eq!(SongMetadata::new("", "", ""), Ok(SongMetadata::default()));
    let title = "Cafe\u{301} 東京 <1> & Miles' 🪕";
    let credits = SongMetadata::new(title, "", "Лиа").unwrap();
    assert!(!credits.is_empty());
    assert_eq!(
        (credits.title(), credits.artist(), credits.author()),
        (title, "", "Лиа")
    );
    assert!(!format!("{credits:?}").contains(title));

    let at_limit = "🪕".repeat(160);
    let above_limit = "🪕".repeat(161);
    assert_eq!(
        SongMetadata::new(&at_limit, "", "").unwrap().title(),
        at_limit
    );
    assert_eq!(
        SongMetadata::new("", &above_limit, ""),
        Err(ValueError::InvalidSongMetadata)
    );
    for malformed in ["  Noon", "Noon\u{2003}", " ", "\u{a0}"] {
        assert_eq!(
            SongMetadata::new("", malformed, ""),
            Err(ValueError::InvalidSongMetadata)
        );
    }
    for forbidden in [
        '\0', '\t', '\n', '\r', '\u{7f}', '\u{85}', '\u{2028}', '\u{2029}',
    ]
    .into_iter()
    .chain('\u{202a}'..='\u{202e}')
    .chain('\u{2066}'..='\u{2069}')
    {
        let malformed = format!("Day{forbidden}Night");
        for (title, artist, author) in [
            (malformed.as_str(), "", ""),
            ("", malformed.as_str(), ""),
            ("", "", malformed.as_str()),
        ] {
            assert_eq!(
                SongMetadata::new(title, artist, author),
                Err(ValueError::InvalidSongMetadata)
            );
        }
    }
}

#[test]
fn retry_conflict_staleness_no_op_and_clear_have_distinct_history_effects() {
    let mut service = CommandService::open(project(), SessionId::new(1).unwrap());
    let original = request(
        &service,
        1,
        edit([credits("Blue Tarn", "West Kiln", "Ira Tern")]),
    );
    let receipt = service.submit(original.clone()).unwrap();
    submit(&mut service, 2, Action::Undo);
    let after_undo = service.snapshot().clone();
    assert_eq!(service.submit(original.clone()), Ok(receipt));
    assert_eq!(
        service.submit(Request {
            action: edit([credits("Low Tarn", "", "")]),
            ..original.clone()
        }),
        Err(CommandError::OperationConflict(original.operation))
    );
    assert_eq!(
        service.submit(Request {
            operation: OperationId::new(3).unwrap(),
            ..original
        }),
        Err(CommandError::StaleRevision {
            expected: Revision::INITIAL,
            current: Revision::new(2)
        })
    );
    let no_op = submit(
        &mut service,
        3,
        edit([credits("Discarded draft", "", ""), credits("", "", "")]),
    );
    assert_eq!(no_op.outcome, Outcome::Unchanged);
    assert_eq!(no_op.revision, Revision::new(2));
    assert_eq!(service.snapshot(), &after_undo);
    assert_eq!(service.redo_stack().len(), 1);
    assert_eq!(service.undo_stack().len(), 0);

    submit(&mut service, 4, Action::Redo);
    assert_eq!(
        fields(service.snapshot()),
        ("Blue Tarn", "West Kiln", "Ira Tern")
    );
    let clear = submit(&mut service, 5, edit([credits("", "", "")]));
    assert_eq!(clear.revision, Revision::new(4));
    assert!(clear.transaction().is_some());
    assert!(service.snapshot().song_metadata().is_empty());
    submit(&mut service, 6, Action::Undo);
    assert_eq!(
        fields(service.snapshot()),
        ("Blue Tarn", "West Kiln", "Ira Tern")
    );
}

#[test]
fn mixed_batch_applies_in_order_and_rejection_publishes_nothing() {
    let original = project();
    let mut service = CommandService::open(original.clone(), SessionId::new(1).unwrap());
    let missing = NoteId::new(900).unwrap();
    let reject = request(
        &service,
        1,
        edit([
            credits("Uncommitted", "", ""),
            Command::DeleteNote { note: missing },
            rest(),
        ]),
    );
    assert_eq!(
        service.submit(reject),
        Err(CommandError::Rejected {
            command: 1,
            reason: Rejection::UnknownNote(missing)
        })
    );
    assert_eq!(service.snapshot(), &original);
    assert_eq!(service.revision(), Revision::INITIAL);
    assert_eq!(
        service.snapshot().identity_watermark(),
        80_u128.to_be_bytes()
    );
    assert_eq!(service.undo_stack().len(), 0);

    let accepted = submit(
        &mut service,
        1,
        edit([
            credits("Morning Sheet", "", ""),
            rest(),
            credits("Evening Sheet", "Ink Lake", ""),
        ]),
    );
    let Outcome::Edited { results, .. } = accepted.outcome else {
        panic!("one mixed edit must publish");
    };
    assert_eq!(
        results,
        [
            CommandResult::SongMetadataSet,
            CommandResult::RestInserted {
                event: EventId::new(81).unwrap()
            },
            CommandResult::SongMetadataSet
        ]
    );
    assert_eq!(accepted.revision, Revision::new(1));
    assert_eq!(
        fields(service.snapshot()),
        ("Evening Sheet", "Ink Lake", "")
    );
    assert_eq!(
        service.snapshot().identity_watermark(),
        81_u128.to_be_bytes()
    );

    let saved = service.snapshot();
    let reconstructed = Project::with_media(
        saved.id(),
        saved.timeline().clone(),
        saved.score().cloned(),
        saved.media().clone(),
    )
    .unwrap()
    .with_song_metadata(saved.song_metadata().clone())
    .resume(saved.revision(), saved.identity_watermark())
    .unwrap();
    let reopened = CommandService::open(reconstructed, SessionId::new(2).unwrap());
    assert_eq!(reopened.snapshot(), saved);
    assert_eq!(reopened.revision(), Revision::new(1));
    assert_eq!(
        reopened.snapshot().identity_watermark(),
        81_u128.to_be_bytes()
    );
    assert_eq!(
        fields(reopened.snapshot()),
        ("Evening Sheet", "Ink Lake", "")
    );
    assert_eq!(reopened.undo_stack().len(), 0);

    submit(&mut service, 2, Action::Undo);
    assert_eq!(service.snapshot(), &original);
    assert_eq!(
        service.snapshot().identity_watermark(),
        81_u128.to_be_bytes()
    );
}

#[test]
fn an_independent_musical_proposal_rebases_over_later_song_credits() {
    let mut service = CommandService::open(project(), SessionId::new(1).unwrap());
    let Outcome::Proposed { proposal } = submit(
        &mut service,
        1,
        Action::Propose {
            commands: vec![rest()],
            playability: Playability::Report,
        },
    )
    .outcome
    else {
        panic!("a musical proposal must be accepted");
    };
    let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
    submit(
        &mut service,
        2,
        edit([credits("Still Harbor", "", "Nia Tern")]),
    );
    let split = Command::SplitClip {
        clip: ClipId::new(80).unwrap(),
        at: SourceFrame::new(24_000),
    };
    submit(&mut service, 3, edit([split]));
    assert_eq!(fields(service.snapshot()), ("Still Harbor", "", "Nia Tern"));
    let media = service.snapshot().media().clone();

    assert_eq!(service.changed(proposal), Ok(vec![]));
    let applied = submit(&mut service, 4, Action::Approve { proposal, review });
    assert!(applied.transaction().is_some());
    assert_eq!(fields(service.snapshot()), ("Still Harbor", "", "Nia Tern"));
    assert_eq!(service.snapshot().media(), &media);
    let voice = VoiceSlot::new(StaffId::new(50).unwrap(), VoiceNumber::new(1).unwrap());
    assert_eq!(
        service
            .snapshot()
            .score()
            .unwrap()
            .voice(voice)
            .unwrap()
            .events()
            .len(),
        2
    );

    submit(&mut service, 5, Action::Undo);
    assert_eq!(fields(service.snapshot()), ("Still Harbor", "", "Nia Tern"));
}

#[test]
fn a_whole_document_proposal_becomes_stale_even_after_undoing_credits() {
    let original = project();
    let mut service = CommandService::open(original.clone(), SessionId::new(1).unwrap());
    let measure = MeasureId::new(20).unwrap();
    let Outcome::Proposed { proposal } = submit(
        &mut service,
        1,
        Action::Propose {
            commands: vec![Command::ChangeForm {
                order: vec![measure, measure],
            }],
            playability: Playability::Report,
        },
    )
    .outcome
    else {
        panic!("a form proposal must be accepted");
    };
    assert!(
        service
            .proposal(proposal)
            .unwrap()
            .reads()
            .contains(&Dependency::Document)
    );
    let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
    submit(
        &mut service,
        2,
        edit([credits("Still Harbor", "", "Nia Tern")]),
    );
    assert_eq!(service.changed(proposal), Ok(vec![Dependency::Document]));

    submit(&mut service, 3, Action::Undo);
    assert_eq!(service.snapshot(), &original);
    let approve = request(&service, 4, Action::Approve { proposal, review });
    assert_eq!(
        service.submit(approve),
        Err(CommandError::StaleProposal {
            proposal,
            changed: vec![Dependency::Document]
        })
    );
}

#[test]
fn song_credits_are_refused_in_proposals_and_work_staging() {
    let mut service = CommandService::open(project(), SessionId::new(1).unwrap());
    let local = credits("Held Draft", "", "");
    let propose = request(
        &service,
        1,
        Action::Propose {
            commands: vec![local.clone()],
            playability: Playability::Report,
        },
    );
    assert_eq!(service.submit(propose.clone()), Err(CommandError::Denied));

    let target = Target::Measures {
        part: PartId::new(60).unwrap(),
        measures: vec![MeasureId::new(20).unwrap()],
    };
    let grant = service.grant(vec![target.clone()]).unwrap();
    assert_eq!(
        service.delegate(grant).submit(propose),
        Err(CommandError::Denied)
    );
    let grant = service
        .grant_work(&WorkScope {
            read: vec![target.clone()],
            edit: vec![target],
        })
        .unwrap();
    let mut delegate = service.work_delegate(grant);
    let work = delegate.open(Playability::Report).unwrap();
    assert_eq!(
        delegate.stage(work, WorkRevision::INITIAL, &[rest(), local]),
        Err(WorkError::UnsupportedCommand { command: 1 })
    );
    assert!(service.work(work).unwrap().changes().is_empty());
    assert_eq!(
        service.select(work, WorkRevision::INITIAL, &[]),
        Err(WorkError::NothingSelected)
    );
    assert!(service.snapshot().song_metadata().is_empty());
    assert_eq!(service.revision(), Revision::INITIAL);
}

#[test]
fn choosing_work_staged_before_a_credit_edit_keeps_the_current_credits() {
    let mut service = CommandService::open(project(), SessionId::new(1).unwrap());
    let target = Target::Measures {
        part: PartId::new(60).unwrap(),
        measures: vec![MeasureId::new(20).unwrap()],
    };
    let grant = service
        .grant_work(&WorkScope {
            read: vec![target.clone()],
            edit: vec![target],
        })
        .unwrap();
    let mut delegate = service.work_delegate(grant);
    let work = delegate.open(Playability::Report).unwrap();
    let revision = delegate
        .stage(work, WorkRevision::INITIAL, &[rest()])
        .unwrap();
    let change = service.work(work).unwrap().changes()[0].id();

    submit(
        &mut service,
        1,
        edit([credits("Last Lantern", "Pine Line", "")]),
    );
    let proposal = service.select(work, revision, &[change]).unwrap();
    let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
    let accepted = submit(&mut service, 2, Action::Approve { proposal, review });
    assert_eq!(accepted.revision, Revision::new(2));
    assert!(accepted.transaction().is_some());
    assert_eq!(
        fields(service.snapshot()),
        ("Last Lantern", "Pine Line", "")
    );
}
