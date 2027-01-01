//! An attack can carry a bar gesture alongside independent note techniques.

use super::let_ring::passage;
use super::vibrato::{assemble, guitar, reject_edit, tie_events};
use super::*;
use FrettedVibrato::{Slight, Wide};

fn bar_vibrato(event: u128, vibrato: Option<FrettedVibrato>) -> Command {
    Command::SetTremoloBarVibrato {
        event: event_id(event),
        vibrato,
    }
}

fn events(project: &Project) -> &[Event] {
    project
        .score()
        .unwrap()
        .voice(slot(NECK, 1))
        .unwrap()
        .events()
}

#[test]
fn bar_vibrato_changes_only_the_selected_attack() {
    let source = passage();
    let start = project(
        Timeline::new(plain_bars(2)).unwrap(),
        vec![guitar(
            vec![
                events(&source)[0].clone(),
                stopped(
                    3,
                    at(1, 3, 2),
                    NoteValue::Quarter,
                    &[(3, pitch(Step::B, 3), 2, 0)],
                ),
            ],
            vec![],
        )],
        vec![],
    );
    let start = commit(
        &start,
        vec![Command::SetVibrato {
            note: note_id(2),
            vibrato: Some(Slight),
        }],
    )
    .after;
    let rate = SampleRate::new(48_000).unwrap();
    let mut service = open(&start);

    for (operation, strength) in [(1, Some(Wide)), (3, Some(Slight)), (5, None)] {
        let receipt = accept(
            &mut service,
            operation,
            edit(vec![bar_vibrato(1, strength)]),
        );
        let Outcome::Edited {
            region,
            results,
            placement,
            ..
        } = receipt.outcome
        else {
            panic!("a different width changes the event");
        };
        assert_eq!(region, [span(slot(NECK, 1), 1, r(1, 2), r(3, 2))]);
        assert_eq!(
            results,
            [CommandResult::TremoloBarVibratoChanged { event: event_id(1) }]
        );
        assert!(placement.is_empty());
        let after = service.snapshot();
        assert_eq!(events(after)[0].tremolo_bar_vibrato(), strength);
        assert_eq!(events(after)[0].id(), event_id(1));
        assert_eq!(events(after)[0].notes(), events(&start)[0].notes());
        assert_eq!(events(after)[1], events(&start)[1]);
        for id in [1, 2, 3] {
            assert_eq!(
                after.describe_note(note_id(id)),
                start.describe_note(note_id(id))
            );
        }
        assert_eq!(
            after.playback(rate).unwrap().events(),
            start.playback(rate).unwrap().events()
        );
        let unchanged = accept(
            &mut service,
            operation + 1,
            edit(vec![bar_vibrato(1, strength)]),
        );
        assert_eq!(unchanged.outcome, Outcome::Unchanged);
        assert_eq!(unchanged.revision, receipt.revision);
    }

    assert_eq!(service.undo_stack().len(), 3);
    assert_eq!(service.snapshot(), &start);
    accept(&mut service, 7, Action::Undo);
    assert_eq!(
        events(service.snapshot())[0].tremolo_bar_vibrato(),
        Some(Slight)
    );
    accept(&mut service, 8, Action::Redo);
    assert_eq!(service.snapshot(), &start);
}

fn dead(note: u128) -> Command {
    Command::SetArticulation {
        note: note_id(note),
        articulation: FrettedArticulation::Dead,
        enabled: true,
    }
}

fn add_tie(from: u128, to: u128) -> Command {
    Command::AddTie {
        from: NoteRef::Existing(note_id(from)),
        to: NoteRef::Existing(note_id(to)),
    }
}

fn remove_tie(from: u128, to: u128) -> Command {
    Command::RemoveTie {
        from: note_id(from),
        to: note_id(to),
    }
}

fn barred_tie(note: u128) -> Rejection {
    Rejection::InvalidTie(Box::new(StructureError::TremoloBarVibratoTie(note_id(
        note,
    ))))
}

#[test]
fn a_mixed_marked_chord_needs_one_sounding_tone_after_each_command() {
    let source = commit(&passage(), vec![dead(2), bar_vibrato(1, Some(Wide))]).after;
    let clear = bar_vibrato(1, None);
    let delete = |note| Command::DeleteNote {
        note: note_id(note),
    };
    for invalidating in [dead(1), delete(1)] {
        reject_edit(
            &mut open(&source),
            vec![invalidating.clone(), clear.clone()],
            0,
            Rejection::TremoloBarVibratoTarget,
        );
        let cleared = commit(&source, vec![clear.clone(), invalidating]).after;
        assert_eq!(events(&cleared)[0].tremolo_bar_vibrato(), None);
        let mut service = open(&cleared);
        assert_eq!(
            accept(&mut service, 1, edit(vec![clear.clone()])).outcome,
            Outcome::Unchanged
        );
        reject_edit(
            &mut service,
            vec![bar_vibrato(1, Some(Slight))],
            0,
            Rejection::TremoloBarVibratoTarget,
        );
    }

    let kept = commit(&source, vec![delete(2)]).after;
    assert_eq!(events(&kept)[0].id(), event_id(1));
    assert_eq!(events(&kept)[0].notes(), &events(&source)[0].notes()[..1]);
    assert_eq!(events(&kept)[0].tremolo_bar_vibrato(), Some(Wide));
    let removed = commit(&kept, vec![delete(1)]).after;
    assert!(events(&removed).is_empty());
    reject_edit(
        &mut open(&kept),
        vec![delete(1), clear],
        1,
        Rejection::UnknownEvent(event_id(1)),
    );
}

#[test]
fn a_tied_sibling_blocks_the_whole_attack_in_both_edit_orders() {
    let plain = assemble(tie_events(None), vec![]).unwrap();
    let tied = assemble(tie_events(None), vec![tie(3, 4)]).unwrap();
    for (event, endpoint) in [(1, 3), (2, 4)] {
        let set = bar_vibrato(event, Some(Wide));
        let clear = bar_vibrato(event, None);
        let add = add_tie(3, 4);
        let marked = commit(&plain, vec![set.clone()]).after;
        let mut raw = tie_events(None);
        let index = (event - 1) as usize;
        raw[index] = raw[index].clone().with_tremolo_bar_vibrato(Some(Wide));
        assert_eq!(
            assemble(raw, vec![tie(3, 4)]),
            Err(StructureError::TremoloBarVibratoTie(note_id(endpoint)))
        );
        for commands in [[set.clone(), add.clone()], [add.clone(), set.clone()]] {
            reject_edit(
                &mut open(&plain),
                commands.to_vec(),
                1,
                barred_tie(endpoint),
            );
        }
        reject_edit(
            &mut open(&marked),
            vec![add.clone()],
            0,
            barred_tie(endpoint),
        );
        reject_edit(&mut open(&tied), vec![set.clone()], 0, barred_tie(endpoint));
        assert_eq!(
            accept(&mut open(&tied), 1, edit(vec![clear.clone()])).outcome,
            Outcome::Unchanged
        );
        assert_eq!(commit(&marked, vec![clear, add]).after, tied);
        assert_eq!(commit(&tied, vec![remove_tie(3, 4), set]).after, marked);
    }
}

#[test]
fn note_level_tie_errors_take_precedence_on_either_end() {
    let plain = assemble(tie_events(None), vec![]).unwrap();
    for (event, opposite) in [(1, 2), (2, 1)] {
        for (command, error) in [
            (dead(opposite), StructureError::DeadTie(note_id(opposite))),
            (
                Command::SetVibrato {
                    note: note_id(opposite),
                    vibrato: Some(Slight),
                },
                StructureError::VibratoTie(note_id(opposite)),
            ),
        ] {
            let marked = commit(&plain, vec![bar_vibrato(event, Some(Wide)), command]).after;
            assert_eq!(
                assemble(events(&marked).to_vec(), vec![tie(1, 2)]),
                Err(error)
            );
            reject_edit(
                &mut open(&marked),
                vec![add_tie(1, 2)],
                0,
                Rejection::InvalidTie(Box::new(error)),
            );
        }
    }
}

#[test]
fn a_branch_in_another_pass_blocks_the_attack_until_its_last_tie_is_removed() {
    let e4 = pitch(Step::E, 4);
    let timeline = Timeline::new(plain_bars(3))
        .unwrap()
        .with_form([1, 2, 1, 3].map(bar))
        .unwrap();
    let source = project(
        timeline,
        vec![guitar(
            vec![
                stopped(11, at(1, 0, 1), NoteValue::Whole, &[(11, e4, 1, 0)]),
                stopped(21, at(2, 0, 1), NoteValue::Quarter, &[(21, e4, 1, 0)]),
                stopped(31, at(3, 0, 1), NoteValue::Quarter, &[(31, e4, 1, 0)]),
            ],
            vec![],
        )],
        vec![tie(11, 21), tie(11, 31)],
    );
    let remove_branch = remove_tie(11, 21);
    let remove_last = remove_tie(11, 31);
    let set = bar_vibrato(11, Some(Wide));
    reject_edit(
        &mut open(&source),
        vec![remove_branch.clone(), set.clone(), remove_last.clone()],
        1,
        barred_tie(11),
    );
    let marked = commit(&source, vec![remove_branch, remove_last, set]).after;
    let playback = marked.playback(SampleRate::new(48_000).unwrap()).unwrap();
    assert_eq!(
        playback
            .events()
            .iter()
            .filter(
                |event| matches!(event, PlaybackEvent::Attack { note, .. } if *note == note_id(11))
            )
            .count(),
        2
    );
    assert_eq!(events(&marked)[0].tremolo_bar_vibrato(), Some(Wide));
    assert!(marked.score().unwrap().ties().is_empty());
}

#[test]
fn ordinary_rest_other_instruments_and_grace_are_ineligible() {
    let start = ensemble();
    let score = start.score().unwrap();
    let source = events(&passage())[0].clone();
    let rest = Event::rest(event_id(20), at(2, 0, 1), written(NoteValue::Quarter)).unwrap();
    let ornament = GraceEvent::new(
        grace_id(20),
        at(1, 1, 2),
        0,
        GraceKind::Acciaccatura,
        written(NoteValue::Eighth),
        Note::fretted(note_id(100), pitch(Step::E, 4), fingering(1, 0)),
    )
    .unwrap();
    let ordinary = project(
        Timeline::new(plain_bars(3)).unwrap(),
        vec![
            guitar(vec![source, rest.clone()], vec![ornament]),
            score.part(part_id(PIANO)).unwrap().clone(),
            score.part(part_id(DRUMS)).unwrap().clone(),
        ],
        vec![],
    );
    let disguised_grace = EventId::from_bytes(grace_id(20).to_bytes()).unwrap();
    for width in [Some(Slight), None] {
        let mut service = open(&ordinary);
        reject_edit(
            &mut service,
            vec![Command::SetTremoloBarVibrato {
                event: disguised_grace,
                vibrato: width,
            }],
            0,
            Rejection::UnknownEvent(disguised_grace),
        );
        for event in [20, 11, 81] {
            reject_edit(
                &mut service,
                vec![bar_vibrato(event, width)],
                0,
                Rejection::TremoloBarVibratoTarget,
            );
        }
    }

    let all_dead = commit(&passage(), vec![dead(1), dead(2)]).after;
    let raw = [
        rest,
        tone(20, at(1, 0, 1), NoteValue::Quarter, pitch(Step::C, 4)),
        hit(20, at(1, 0, 1), sound_id(KICK)),
        events(&all_dead)[0].clone(),
    ];
    for event in raw {
        let id = event.id();
        assert_eq!(
            assemble(vec![event.with_tremolo_bar_vibrato(Some(Slight))], vec![]),
            Err(StructureError::InvalidTremoloBarVibrato(id))
        );
    }
}

fn place(notes: Vec<NoteContent>, tremolo_bar_vibrato: Option<FrettedVibrato>) -> Command {
    Command::PlaceEvent {
        voice: slot(NECK, 1),
        measure: MeasureRef::Existing(bar(2)),
        offset: local(0, 1),
        value: written(NoteValue::Quarter),
        notes,
        tremolo_bar_vibrato,
        pick_stroke: None,
        beat_text: None,
    }
}

#[test]
fn marked_placement_uses_one_result_and_checks_its_provisional_notes() {
    let start = assemble(tie_events(None), vec![]).unwrap();
    let fretted = FrettedNote::new(pitch(Step::E, 4), fingering(1, 0));
    let sounding = NoteContent::Fretted(fretted.with_vibrato(Some(Slight)));
    let dead = NoteContent::Fretted(
        FrettedNote::new(pitch(Step::B, 3), fingering(2, 0))
            .with_articulation(Some(FrettedArticulation::Dead)),
    );
    let pitched = Note::pitched(note_id(50), pitch(Step::C, 4)).content();
    let incompatible =
        NoteContent::Fretted(fretted.with_vibrato(Some(Slight)).with_palm_mute(true));
    for contents in [
        vec![],
        vec![pitched],
        vec![sounding, pitched],
        vec![dead],
        vec![incompatible],
    ] {
        let mut service = open(&start);
        reject_edit(
            &mut service,
            vec![place(contents, Some(Wide))],
            0,
            Rejection::TremoloBarVibratoTarget,
        );
        assert_eq!(
            service.snapshot().identity_watermark(),
            start.identity_watermark()
        );
    }

    let invalid_stop = NoteContent::Fretted(FrettedNote::new(pitch(Step::E, 4), fingering(7, 0)));
    reject_edit(
        &mut open(&start),
        vec![place(vec![invalid_stop], Some(Wide))],
        0,
        Rejection::Note(EditError::StringNotOnInstrument {
            string: StringNumber::new(7).unwrap(),
            string_count: 6,
        }),
    );

    let contents = vec![dead, sounding];
    let committed = commit(&start, vec![place(contents.clone(), Some(Wide))]);
    let [CommandResult::EventPlaced { event, notes }] = committed.results.as_slice() else {
        panic!("one placement result");
    };
    let placed = &events(&committed.after)[2];
    assert_eq!(placed.id(), *event);
    assert_eq!(placed.position(), at(2, 0, 1));
    assert_eq!(placed.tremolo_bar_vibrato(), Some(Wide));
    assert!(
        placed
            .notes()
            .iter()
            .map(Note::id)
            .eq(notes.iter().copied())
    );
    assert!(
        placed
            .notes()
            .iter()
            .map(Note::content)
            .eq(contents.iter().copied())
    );
    assert_eq!(events(&committed.after)[..2], events(&start)[..2]);

    // The same placement would issue the observed ID on a fresh service.
    reject_edit(
        &mut open(&start),
        vec![
            place(contents, None),
            Command::SetTremoloBarVibrato {
                event: *event,
                vibrato: Some(Wide),
            },
        ],
        1,
        Rejection::UnknownEvent(*event),
    );
    let start = project(
        Timeline::new(plain_bars(2)).unwrap(),
        vec![guitar(
            vec![stopped(
                1,
                at(1, 3, 1),
                NoteValue::Quarter,
                &[(1, pitch(Step::E, 4), 1, 0)],
            )],
            vec![],
        )],
        vec![],
    );
    let placed = place(vec![NoteContent::Fretted(fretted)], Some(Wide));
    let tied_placement = Command::AddTie {
        from: NoteRef::Existing(note_id(1)),
        to: NoteRef::Placed {
            command: 0,
            tone: 0,
        },
    };
    let mut service = open(&start);
    assert!(matches!(
        submit(&mut service, 1, edit(vec![placed, tied_placement])),
        Err(CommandError::Rejected { command: 1, reason: Rejection::InvalidTie(error) })
            if matches!(*error, StructureError::TremoloBarVibratoTie(_))
    ));
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.revision(), Revision::INITIAL);
    assert_eq!(service.undo_stack().len(), 0);
}

fn copy_to_bar_two() -> Command {
    Command::CopyMeasures {
        source: vec![bar(1)],
        target_start: bar(2),
        scope: CopyScope::Parts(vec![part_id(GUITAR)]),
    }
}

#[test]
fn the_gesture_survives_note_duration_retune_and_copy_reconstruction() {
    let source = commit(&passage(), vec![bar_vibrato(1, Some(Wide))]).after;
    let note = note_id(1);
    let voice = slot(NECK, 1);
    let edits = [
        Command::ChangeFret {
            note,
            fingering: fingering(1, 3),
            key: key(0),
        },
        Command::ChangeWrittenPitch {
            note,
            written: pitch(Step::F, 5),
            string: None,
        },
        Command::ChangeAccidental {
            note,
            alteration: Alteration::Sharp,
            string: None,
        },
        Command::ChangeDuration {
            event: EventRef::Existing(event_id(1)),
            value: written(NoteValue::Eighth),
        },
        Command::AddChordTone {
            event: EventRef::Existing(event_id(1)),
            input: NoteInput::Fret {
                fingering: fingering(3, 0),
                key: key(0),
            },
        },
        Command::RetunePart {
            part: part_id(GUITAR),
            instrument: FrettedInstrument::standard_guitar(Capo::at_fret(1)).unwrap(),
            policy: RetunePolicy::PreserveFrets {
                fallback_key: key(0),
            },
        },
        Command::RetunePart {
            part: part_id(GUITAR),
            instrument: FrettedInstrument::standard_guitar(Capo::NONE).unwrap(),
            policy: RetunePolicy::PreservePitches { choices: vec![] },
        },
    ];
    let mut before_copy = source;
    for command in edits {
        let changed = commit(&before_copy, vec![command]).after;
        assert_ne!(events(&changed)[0], events(&before_copy)[0]);
        assert_eq!(events(&changed)[0].id(), event_id(1));
        assert_eq!(events(&changed)[0].tremolo_bar_vibrato(), Some(Wide));
        before_copy = changed;
    }

    let copied = commit(
        &before_copy,
        vec![
            bar_vibrato(1, Some(Slight)),
            copy_to_bar_two(),
            bar_vibrato(1, None),
        ],
    );
    let [source, copy] = events(&copied.after) else {
        panic!("one new copied attack");
    };
    assert_eq!(source.id(), event_id(1));
    assert_ne!(source.id(), copy.id());
    assert_eq!(source.tremolo_bar_vibrato(), None);
    assert_eq!(copy.tremolo_bar_vibrato(), Some(Slight));
    assert_eq!(copy.position(), at(2, 1, 2));
    assert_eq!(copy.written_value(), written(NoteValue::Eighth));
    for (from, to) in source.notes().iter().zip(copy.notes()) {
        assert_ne!(from.id(), to.id());
        assert_eq!(from.content(), to.content());
    }
    assert_eq!(
        copied.region,
        [
            span(voice, 1, r(1, 2), r(1, 1)),
            span(voice, 2, r(1, 2), r(1, 1)),
        ]
    );

    let with_inserted_bar = commit(
        &copied.after,
        vec![insert_bar(Some(bar(1)), MeasureFormPlacement::GridOnly)],
    )
    .after;
    assert_eq!(events(&with_inserted_bar), events(&copied.after));
}

#[test]
fn an_event_mark_is_local_replayable_and_invalidates_only_overlapping_reviews() {
    let start = passage();
    let mut service = open(&start);
    let set = bar_vibrato(1, Some(Wide));
    let request = Request {
        project: start.id(),
        session: service.session(),
        operation: OperationId::new(1).unwrap(),
        expected: Revision::INITIAL,
        action: edit(vec![set.clone()]),
    };
    let cell_target = Target::Measures {
        part: part_id(GUITAR),
        measures: vec![bar(1)],
    };
    let grant = service.grant(vec![cell_target.clone()]).unwrap();
    assert_eq!(
        service.delegate(grant).submit(request.clone()),
        Err(CommandError::Denied)
    );
    assert_eq!(
        submit(&mut service, 2, propose(vec![set.clone()])),
        Err(CommandError::Denied)
    );
    let grant = service
        .grant_work(&WorkScope {
            read: vec![cell_target.clone()],
            edit: vec![cell_target],
        })
        .unwrap();
    let mut delegate = service.work_delegate(grant);
    let work = delegate.open(Playability::Report).unwrap();
    assert_eq!(
        delegate.stage(work, WorkRevision::INITIAL, &[set]),
        Err(WorkError::UnsupportedCommand { command: 0 })
    );

    let draft = |service: &mut CommandService| {
        let proposal = proposed(&accept(
            service,
            3,
            propose(vec![Command::ChangeFret {
                note: note_id(2),
                fingering: fingering(2, 3),
                key: key(0),
            }]),
        ));
        let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
        (proposal, review)
    };
    let (proposal, review) = draft(&mut service);
    let disjoint = proposed(&accept(
        &mut service,
        4,
        propose(vec![Command::InsertRest {
            voice: slot(NECK, 1),
            position: at(2, 0, 1),
            value: written(NoteValue::Quarter),
        }]),
    ));
    let disjoint_review = service.review(disjoint, Evidence::ScoreOnly).unwrap();
    // Reviewing a proposal does not advance the score revision.
    let receipt = service.submit(request.clone()).unwrap();
    let marked = service.snapshot().clone();
    assert_eq!(service.submit(request.clone()), Ok(receipt.clone()));
    assert_eq!(
        service.submit(Request {
            action: edit(vec![bar_vibrato(1, Some(Slight))]),
            ..request
        }),
        Err(CommandError::OperationConflict(
            OperationId::new(1).unwrap()
        ))
    );
    accept(
        &mut service,
        5,
        Action::Approve {
            proposal: disjoint,
            review: disjoint_review,
        },
    );
    assert_eq!(events(service.snapshot())[0], events(&marked)[0]);
    accept(&mut service, 6, Action::Undo);
    accept(&mut service, 7, Action::Undo);
    assert_eq!(service.snapshot(), &start);
    assert_eq!(
        submit(&mut service, 8, Action::Approve { proposal, review }),
        Err(CommandError::StaleProposal {
            proposal,
            changed: vec![cell(slot(NECK, 1), 1)]
        })
    );
}

#[test]
fn scoped_copy_preserves_the_attack_and_requires_every_read_pass() {
    let source = passage();
    let marked = project(
        Timeline::new(plain_bars(2))
            .unwrap()
            .with_form([1, 1, 2].map(bar))
            .unwrap(),
        vec![guitar(
            vec![
                events(&source)[0]
                    .clone()
                    .with_tremolo_bar_vibrato(Some(Wide)),
            ],
            vec![],
        )],
        vec![],
    );
    let mut service = open(&marked);
    let copy = copy_to_bar_two();
    let passes = |numbers: &[u32]| Target::Occurrences {
        part: part_id(GUITAR),
        occurrences: numbers
            .iter()
            .map(|&pass| Occurrence::new(bar(1), pass).unwrap())
            .collect(),
    };
    let target = Target::Measures {
        part: part_id(GUITAR),
        measures: vec![bar(2)],
    };
    for read in [vec![], vec![passes(&[1])]] {
        let grant = service
            .grant_work(&WorkScope {
                read,
                edit: vec![target.clone()],
            })
            .unwrap();
        let mut delegate = service.work_delegate(grant);
        let work = delegate.open(Playability::Report).unwrap();
        assert_eq!(
            delegate.stage(work, WorkRevision::INITIAL, std::slice::from_ref(&copy)),
            Err(WorkError::OutOfScope { command: 0 })
        );
    }
    let grant = service
        .grant_work(&WorkScope {
            read: vec![passes(&[1, 2]), target.clone()],
            edit: vec![target],
        })
        .unwrap();
    let mut delegate = service.work_delegate(grant);
    let work = delegate.open(Playability::Report).unwrap();
    let staged = delegate
        .stage(work, WorkRevision::INITIAL, &[copy])
        .unwrap();
    let change = service.work(work).unwrap().changes()[0].id();
    let proposal = service
        .work_delegate(grant)
        .select(work, staged, &[change])
        .unwrap();
    approve(&mut service, 1, proposal).unwrap();
    let [original, copied] = events(service.snapshot()) else {
        panic!("the shared attack and its copy");
    };
    assert_eq!(original.tremolo_bar_vibrato(), Some(Wide));
    assert_eq!(copied.tremolo_bar_vibrato(), Some(Wide));
    assert_ne!(original.id(), copied.id());
    accept(&mut service, 2, Action::Undo);
    assert_eq!(service.snapshot(), &marked);
}

#[test]
fn a_batch_that_leaves_the_gesture_as_it_was_keeps_a_pending_review_current() {
    for (before, intermediate) in [(None, Some(Wide)), (Some(Slight), Some(Slight))] {
        let mut service = open(&passage());
        accept(&mut service, 1, edit(vec![bar_vibrato(1, before)]));
        let proposal = proposed(&accept(
            &mut service,
            2,
            propose(vec![Command::ChangeFret {
                note: note_id(1),
                fingering: fingering(1, 2),
                key: key(0),
            }]),
        ));
        let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
        let undo = service.undo_stack().len();
        let revision = service.revision();
        let receipt = accept(
            &mut service,
            3,
            edit(vec![bar_vibrato(1, intermediate), bar_vibrato(1, before)]),
        );
        assert_eq!(receipt.outcome, Outcome::Unchanged);
        assert_eq!(receipt.revision, revision);
        assert_eq!(service.undo_stack().len(), undo);
        accept(&mut service, 4, Action::Approve { proposal, review });
        assert_eq!(events(service.snapshot())[0].tremolo_bar_vibrato(), before);
        assert_eq!(
            service
                .snapshot()
                .describe_note(note_id(1))
                .unwrap()
                .fingering(),
            Some(fingering(1, 2))
        );
    }
}

#[test]
fn a_refusal_to_delete_the_last_sounding_tone_respects_the_read_grant() {
    let marked = commit(&passage(), vec![dead(2), bar_vibrato(1, Some(Wide))]).after;
    let mut service = open(&marked);
    let target = Target::Measures {
        part: part_id(GUITAR),
        measures: vec![bar(1)],
    };
    let deletion = Command::DeleteNote { note: note_id(1) };
    for (read, refusal) in [
        (vec![], WorkError::Withheld),
        (
            vec![target.clone()],
            WorkError::from(CommandError::Rejected {
                command: 0,
                reason: Rejection::TremoloBarVibratoTarget,
            }),
        ),
    ] {
        let grant = service
            .grant_work(&WorkScope {
                read,
                edit: vec![target.clone()],
            })
            .unwrap();
        let mut delegate = service.work_delegate(grant);
        let work = delegate.open(Playability::Report).unwrap();
        assert_eq!(
            delegate.stage(work, WorkRevision::INITIAL, std::slice::from_ref(&deletion)),
            Err(refusal)
        );
    }
    assert_eq!(service.snapshot(), &marked);
}
