//! Independent fretted articulations on the two tones of an original chord.

use super::let_ring::{guitar_with, passage, ring};
use super::*;
use FrettedArticulation::{Accent, Dead, HeavyAccent, Staccato, Tenuto};

fn mark(note: u128, articulation: FrettedArticulation, enabled: bool) -> Command {
    Command::SetArticulation {
        note: note_id(note),
        articulation,
        enabled,
    }
}

#[test]
fn articulation_marks_separate_tones_in_one_chord() {
    let start = passage();
    let mut service = open(&start);
    let receipt = accept(
        &mut service,
        1,
        edit(vec![
            mark(1, FrettedArticulation::Dead, true),
            mark(2, FrettedArticulation::Accent, true),
        ]),
    );
    for (number, articulation) in [
        (1, FrettedArticulation::Dead),
        (2, FrettedArticulation::Accent),
    ] {
        let note = note_id(number);
        let before = start.describe_note(note).unwrap();
        let after = service.snapshot().describe_note(note).unwrap();
        assert_eq!(after.articulation(), Some(articulation));
        assert_eq!(after.event, event_id(1));
        assert_eq!(after.note, note);
        assert_eq!(after.position, before.position);
        assert_eq!(after.written_value, before.written_value);
        assert_eq!(after.sounding(), before.sounding());
        assert_eq!(after.written(), before.written());
        assert_eq!(after.fingering(), before.fingering());
        assert_eq!(after.notation().source, after.tablature().unwrap().source);
    }
    let Outcome::Edited { results, .. } = receipt.outcome else {
        panic!("the two marks must change the project");
    };
    assert_eq!(
        results,
        [
            CommandResult::ArticulationChanged { note: note_id(1) },
            CommandResult::ArticulationChanged { note: note_id(2) },
        ]
    );
}

const KINDS: [FrettedArticulation; 5] = [Dead, Staccato, Accent, HeavyAccent, Tenuto];

fn mute(note: u128, enabled: bool) -> Command {
    Command::SetPalmMute {
        note: note_id(note),
        enabled,
    }
}

fn conflict(note: u128) -> Rejection {
    Rejection::Note(EditError::ConflictingFrettedMarks(note_id(note)))
}

#[track_caller]
fn reject_edit(
    service: &mut CommandService,
    commands: Vec<Command>,
    command: usize,
    reason: Rejection,
) {
    let before = service.snapshot().clone();
    let revision = service.revision();
    let (undo, redo) = (service.undo_stack().len(), service.redo_stack().len());
    assert_eq!(
        submit(service, 50, edit(commands)),
        Err(CommandError::Rejected { command, reason }),
    );
    assert_eq!(service.snapshot(), &before);
    assert_eq!(service.revision(), revision);
    assert_eq!(
        (service.undo_stack().len(), service.redo_stack().len()),
        (undo, redo)
    );
}

#[test]
fn articulation_is_exclusive_with_every_legacy_and_new_mark() {
    let start = passage();
    let note = note_id(1);
    for (index, kind) in KINDS.into_iter().enumerate() {
        let different = KINDS[(index + 1) % KINDS.len()];
        let mut service = open(&start);
        let original = accept(&mut service, 1, edit(vec![mark(1, kind, true)]));
        let marked = service.snapshot().clone();
        assert_eq!(
            marked.describe_note(note).unwrap().articulation(),
            Some(kind)
        );
        assert_eq!(
            marked.describe_note(note_id(2)),
            start.describe_note(note_id(2))
        );
        assert_eq!(
            accept(
                &mut service,
                2,
                edit(vec![
                    mark(1, kind, true),
                    mark(1, different, false),
                    ring(1, false),
                    mute(1, false)
                ]),
            )
            .outcome,
            Outcome::Unchanged,
        );
        assert_eq!(service.snapshot(), &marked);
        assert_eq!(service.revision(), original.revision);
        assert_eq!(service.undo_stack().len(), 1);

        for command in [mark(1, different, true), ring(1, true), mute(1, true)] {
            reject_edit(
                &mut service,
                vec![mark(2, kind, true), command],
                1,
                conflict(1),
            );
        }
        let switched = commit(
            &marked,
            vec![mark(1, kind, false), mark(1, different, true)],
        )
        .after;
        assert_eq!(
            switched.describe_note(note).unwrap().articulation(),
            Some(different)
        );
        assert_eq!(commit(&marked, vec![mark(1, kind, false)]).after, start);

        for (legacy_on, legacy_off, other_off) in [
            (ring(1, true), ring(1, false), mute(1, false)),
            (mute(1, true), mute(1, false), ring(1, false)),
        ] {
            let legacy = commit(&start, vec![legacy_on.clone()]).after;
            assert_eq!(
                commit(&marked, vec![mark(1, kind, false), legacy_on]).after,
                legacy
            );
            let mut service = open(&legacy);
            reject_edit(&mut service, vec![mark(1, kind, true)], 0, conflict(1));
            assert_eq!(
                accept(&mut service, 1, edit(vec![mark(1, kind, false), other_off])).outcome,
                Outcome::Unchanged,
            );
            assert_eq!(service.snapshot(), &legacy);
            assert_eq!(
                commit(&legacy, vec![legacy_off, mark(1, kind, true)]).after,
                marked
            );
        }
    }
}

#[test]
fn articulation_is_preserved_in_fretted_edits_and_whole_bar_copy() {
    let start = passage();
    let voice = slot(NECK, 1);
    let note = note_id(2);
    let e_flat = SpelledPitch::new(Step::E, Alteration::Flat, 5).unwrap();
    for kind in KINDS {
        let mut service = open(&start);
        accept(&mut service, 1, edit(vec![mark(2, kind, true)]));
        let steps = [
            (
                Command::ChangeFret {
                    note,
                    fingering: fingering(2, 3),
                    key: key(0),
                },
                pitch(Step::D, 5),
                fingering(2, 3),
            ),
            (
                Command::ChangeWrittenPitch {
                    note,
                    written: e_flat,
                    string: Some(fingering(3, 0).string()),
                },
                e_flat,
                fingering(3, 8),
            ),
            (
                Command::RetunePart {
                    part: part_id(GUITAR),
                    instrument: FrettedInstrument::standard_guitar(Capo::at_fret(1)).unwrap(),
                    policy: RetunePolicy::PreserveFrets {
                        fallback_key: key(0),
                    },
                },
                pitch(Step::E, 5),
                fingering(3, 8),
            ),
            (
                Command::RetunePart {
                    part: part_id(GUITAR),
                    instrument: FrettedInstrument::standard_guitar(Capo::NONE).unwrap(),
                    policy: RetunePolicy::PreservePitches { choices: vec![] },
                },
                pitch(Step::E, 5),
                fingering(3, 9),
            ),
        ];
        for (index, (command, written, stop)) in steps.into_iter().enumerate() {
            accept(&mut service, index as u128 + 2, edit(vec![command]));
            let changed = service.snapshot().describe_note(note).unwrap();
            assert_eq!(changed.articulation(), Some(kind));
            assert_eq!(changed.written(), Some(written));
            assert_eq!(changed.fingering(), Some(stop));
            assert_eq!(changed.event, event_id(1));
            assert_eq!(changed.length, quarters(1));
            assert_eq!(
                service
                    .snapshot()
                    .describe_note(note_id(1))
                    .unwrap()
                    .articulation(),
                None
            );
        }
        let copied = commit(
            service.snapshot(),
            vec![Command::CopyMeasures {
                source: vec![bar(1)],
                target_start: bar(2),
                scope: CopyScope::AllParts,
            }],
        )
        .after;
        let events = copied.score().unwrap().voice(voice).unwrap().events();
        let copy = &events[1];
        let copy_id = copy.notes()[1].id();
        assert_ne!(copy.id(), events[0].id());
        assert_ne!(copy_id, note);
        assert_eq!(copy.position(), at(2, 1, 2));
        assert_eq!(copy.notes()[1].content(), events[0].notes()[1].content());
        let cleared = commit(
            &copied,
            vec![Command::SetArticulation {
                note: copy_id,
                articulation: kind,
                enabled: false,
            }],
        )
        .after;
        assert_eq!(cleared.describe_note(copy_id).unwrap().articulation(), None);
        assert_eq!(
            cleared.describe_note(note).unwrap().articulation(),
            Some(kind)
        );
        assert_eq!(
            cleared
                .describe_note(copy.notes()[0].id())
                .unwrap()
                .articulation(),
            None
        );
        let added = commit(
            &cleared,
            vec![Command::AddChordTone {
                event: EventRef::Existing(event_id(1)),
                input: NoteInput::Fret {
                    fingering: fingering(4, 0),
                    key: key(0),
                },
            }],
        );
        let [CommandResult::ChordToneAdded { note: plain, .. }] = added.results.as_slice() else {
            panic!("expected a new chord tone");
        };
        assert_eq!(
            added.after.describe_note(*plain).unwrap().articulation(),
            None
        );
    }
}

fn assemble(timeline: Timeline, score: Score) -> Result<Project, StructureError> {
    Project::new(ProjectId::new(0x7_0001).unwrap(), timeline, Some(score))
}

fn guitar(events: Vec<Event>) -> Part {
    Part::new(
        part_id(GUITAR),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff(
            NECK,
            vec![voice(1, events, vec![])],
            Markings::default(),
        )],
    )
    .unwrap()
}

fn grace(content: FrettedNote) -> GraceEvent {
    GraceEvent::new(
        grace_id(2),
        at(1, 1, 2),
        0,
        GraceKind::Acciaccatura,
        written(NoteValue::Eighth),
        Note::new(note_id(102), NoteContent::Fretted(content)),
    )
    .unwrap()
}

#[test]
fn articulation_validates_assembled_and_placed_notes() {
    let plain = FrettedNote::new(pitch(Step::E, 4), fingering(1, 0));
    assert_eq!(plain.articulation(), None);
    for kind in KINDS {
        let marked = plain.with_articulation(Some(kind));
        assert_eq!(marked.articulation(), Some(kind));
        assert_eq!(marked.with_articulation(None), plain);
        let start = passage();
        let voice = slot(NECK, 1);
        let place = |note| Command::PlaceEvent {
            voice,
            measure: MeasureRef::Existing(bar(2)),
            offset: local(0, 1),
            value: written(NoteValue::Quarter),
            notes: vec![NoteContent::Fretted(note)],
            tremolo_bar_vibrato: None,
            pick_stroke: None,
            beat_text: None,
        };
        for conflicting in [marked.with_let_ring(true), marked.with_palm_mute(true)] {
            let event = Event::new(
                event_id(1),
                at(1, 0, 1),
                written(NoteValue::Quarter),
                Note::new(note_id(1), NoteContent::Fretted(conflicting)),
            )
            .unwrap();
            assert_eq!(
                assemble(
                    start.timeline().clone(),
                    Score::new([guitar(vec![event])]).unwrap()
                ),
                Err(StructureError::ConflictingFrettedMarks(note_id(1))),
            );
            let mut service = open(&start);
            assert!(matches!(
                submit(
                    &mut service,
                    1,
                    edit(vec![mark(2, kind, true), place(conflicting)])
                ),
                Err(CommandError::Rejected {
                    command: 1,
                    reason: Rejection::Note(EditError::ConflictingFrettedMarks(_))
                }),
            ));
            assert_eq!(service.snapshot(), &start);
            assert_eq!(service.revision(), Revision::INITIAL);
            assert_eq!(service.undo_stack().len(), 0);
            let accepted = accept(&mut service, 1, edit(vec![place(marked)]));
            let Outcome::Edited { results, .. } = accepted.outcome else {
                panic!("expected an ordinary event with the supplied articulation");
            };
            let [CommandResult::EventPlaced { notes, .. }] = results.as_slice() else {
                panic!("expected the placing result");
            };
            assert_eq!(
                service
                    .snapshot()
                    .describe_note(notes[0])
                    .unwrap()
                    .articulation(),
                Some(kind)
            );
        }
        assert_eq!(
            assemble(
                start.timeline().clone(),
                Score::new([guitar_with(vec![grace(marked)])]).unwrap()
            ),
            Err(StructureError::ArticulationOnGrace(note_id(102))),
        );
    }
}

#[test]
fn articulation_refuses_grace_and_other_instruments_atomically() {
    let ensemble = ensemble();
    let score = ensemble.score().unwrap();
    let piano = score.part(part_id(PIANO)).unwrap().clone();
    let drums = score.part(part_id(DRUMS)).unwrap().clone();
    let ornament = grace(FrettedNote::new(pitch(Step::E, 4), fingering(1, 0)));
    let start = project(
        Timeline::new(plain_bars(2)).unwrap(),
        vec![guitar_with(vec![ornament]), piano, drums],
        vec![],
    );
    let mut service = open(&start);
    accept(&mut service, 1, edit(vec![mark(1, Accent, true)]));
    accept(&mut service, 2, edit(vec![mark(2, Dead, true)]));
    accept(&mut service, 3, Action::Undo);
    for (note, reason) in [
        (102, Rejection::ArticulationOnGrace(note_id(102))),
        (11, Rejection::Note(EditError::WrongInstrumentKind)),
        (81, Rejection::Note(EditError::WrongInstrumentKind)),
        (99, Rejection::UnknownNote(note_id(99))),
    ] {
        for kind in KINDS {
            for enabled in [true, false] {
                reject_edit(
                    &mut service,
                    vec![mark(2, kind, true), mark(note, kind, enabled)],
                    1,
                    reason.clone(),
                );
            }
        }
    }
    assert_eq!(
        service
            .snapshot()
            .describe_note(note_id(11))
            .unwrap()
            .articulation(),
        None
    );
    assert_eq!(
        service
            .snapshot()
            .describe_note(note_id(81))
            .unwrap()
            .articulation(),
        None
    );
    accept(&mut service, 50, edit(vec![mark(2, Dead, true)]));
}

#[test]
fn articulation_retry_and_stale_revision_keep_history() {
    let start = passage();
    let mut service = open(&start);
    let request = Request {
        project: start.id(),
        session: service.session(),
        operation: OperationId::new(1).unwrap(),
        expected: Revision::INITIAL,
        action: edit(vec![mark(1, Dead, true)]),
    };
    let original = service.submit(request.clone()).unwrap();
    let marked = service.snapshot().clone();
    let undone = accept(&mut service, 2, Action::Undo);
    assert_eq!(service.submit(request.clone()), Ok(original));
    assert_eq!(
        service.submit(Request {
            action: edit(vec![mark(1, Accent, true)]),
            ..request.clone()
        }),
        Err(CommandError::OperationConflict(request.operation)),
    );
    assert_eq!(
        service.submit(Request {
            operation: OperationId::new(3).unwrap(),
            ..request
        }),
        Err(CommandError::StaleRevision {
            expected: Revision::INITIAL,
            current: undone.revision
        }),
    );
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.revision(), undone.revision);
    assert_eq!(service.undo_stack().len(), 0);
    assert_eq!(service.redo_stack().len(), 1);
    accept(&mut service, 3, Action::Redo);
    assert_eq!(service.snapshot(), &marked);
    assert_eq!(commit(&marked, vec![mark(1, Dead, false)]).after, start);
}

#[test]
fn articulation_requires_local_edit_and_invalidates_review_in_its_cell() {
    let start = passage();
    let mut service = open(&start);
    let fret = Command::ChangeFret {
        note: note_id(1),
        fingering: fingering(1, 3),
        key: key(0),
    };
    let commands = vec![fret.clone(), mark(2, Staccato, true)];
    let request = Request {
        project: start.id(),
        session: service.session(),
        operation: OperationId::new(1).unwrap(),
        expected: service.revision(),
        action: propose(commands.clone()),
    };
    assert_eq!(service.submit(request.clone()), Err(CommandError::Denied));
    let targets = vec![Target::Measures {
        part: part_id(GUITAR),
        measures: vec![bar(1), bar(2)],
    }];
    let grant = service.grant(targets.clone()).unwrap();
    let mut delegate = service.delegate(grant);
    assert_eq!(delegate.submit(request.clone()), Err(CommandError::Denied));
    assert_eq!(
        delegate.submit(Request {
            action: edit(commands.clone()),
            ..request.clone()
        }),
        Err(CommandError::Denied),
    );
    let proposal = proposed(
        &delegate
            .submit(Request {
                action: propose(vec![fret]),
                ..request
            })
            .unwrap(),
    );
    let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
    let grant = service
        .grant_work(&WorkScope {
            read: targets.clone(),
            edit: targets,
        })
        .unwrap();
    let mut delegate = service.work_delegate(grant);
    let work = delegate.open(Playability::Report).unwrap();
    assert_eq!(
        delegate.stage(work, WorkRevision::INITIAL, &commands),
        Err(WorkError::UnsupportedCommand { command: 1 })
    );
    let unchanged = service.work(work).unwrap();
    assert_eq!(unchanged.revision(), WorkRevision::INITIAL);
    assert_eq!(unchanged.candidate(), &start);
    assert!(unchanged.changes().is_empty());
    assert_eq!(
        service
            .work_delegate(grant)
            .stage(work, WorkRevision::INITIAL, &commands[..1]),
        Ok(WorkRevision::new(1)),
    );
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.undo_stack().len(), 0);

    accept(&mut service, 1, edit(vec![mark(2, Staccato, true)]));
    let changed = service.snapshot().clone();
    assert_eq!(
        submit(&mut service, 2, Action::Approve { proposal, review }),
        Err(CommandError::StaleProposal {
            proposal,
            changed: vec![cell(slot(NECK, 1), 1)]
        }),
    );
    assert_eq!(service.snapshot(), &changed);
    assert_eq!(service.undo_stack().len(), 1);
}

fn tie_score(dead: Option<u128>, edges: &[Tie]) -> Score {
    let events = (1..=4)
        .map(|id| {
            let note = FrettedNote::new(pitch(Step::E, 4), fingering(1, 0));
            let content = note.with_articulation((dead == Some(id)).then_some(Dead));
            Event::new(
                event_id(id),
                at(1, id as i64 - 1, 1),
                written(NoteValue::Quarter),
                Note::new(note_id(id), NoteContent::Fretted(content)),
            )
            .unwrap()
        })
        .collect();
    Score::new([guitar(events)])
        .unwrap()
        .with_ties(edges.iter().copied())
        .unwrap()
}

#[test]
fn articulation_dead_rejects_both_tie_endpoints_in_command_order() {
    let timeline = Timeline::new(plain_bars(1)).unwrap();
    let tie = Tie::new(note_id(1), note_id(2));
    let tied = assemble(timeline.clone(), tie_score(None, &[tie])).unwrap();
    let untied = assemble(timeline.clone(), tie_score(None, &[])).unwrap();
    let add = Command::AddTie {
        from: NoteRef::Existing(tie.from()),
        to: NoteRef::Existing(tie.to()),
    };
    let remove = Command::RemoveTie {
        from: tie.from(),
        to: tie.to(),
    };
    for number in [1, 2] {
        let error = StructureError::DeadTie(note_id(number));
        assert_eq!(
            assemble(timeline.clone(), tie_score(Some(number), &[tie])),
            Err(error)
        );
        let dead = assemble(timeline.clone(), tie_score(Some(number), &[])).unwrap();
        let reason = Rejection::InvalidTie(Box::new(error));
        reject_edit(
            &mut open(&tied),
            vec![mark(number, Dead, true), remove.clone()],
            0,
            reason.clone(),
        );
        reject_edit(
            &mut open(&dead),
            vec![add.clone(), mark(number, Dead, false)],
            0,
            reason.clone(),
        );
        reject_edit(
            &mut open(&untied),
            vec![mark(number, Dead, true), add.clone()],
            1,
            reason.clone(),
        );
        reject_edit(
            &mut open(&untied),
            vec![add.clone(), mark(number, Dead, true)],
            1,
            reason,
        );
        assert_eq!(
            commit(&tied, vec![remove.clone(), mark(number, Dead, true)]).after,
            dead
        );
        assert_eq!(
            commit(&dead, vec![mark(number, Dead, false), add.clone()]).after,
            tied
        );
    }
    for kind in [Staccato, Accent, HeavyAccent, Tenuto] {
        let marked = commit(&tied, vec![mark(1, kind, true), mark(2, kind, true)]).after;
        assert_eq!(marked.score().unwrap().ties(), &[tie]);
        let rate = SampleRate::new(48_000).unwrap();
        assert_eq!(
            marked.playback(rate).unwrap().events(),
            tied.playback(rate).unwrap().events()
        );
    }
}

#[test]
fn articulation_dead_checks_current_tie_membership_after_edits() {
    let left = Tie::new(note_id(1), note_id(2));
    let right = Tie::new(note_id(2), note_id(3));
    let timeline = Timeline::new(plain_bars(1)).unwrap();
    let start = assemble(timeline.clone(), tie_score(None, &[left, right])).unwrap();
    let left_only = assemble(timeline, tie_score(None, &[left])).unwrap();
    let add_right = Command::AddTie {
        from: NoteRef::Existing(right.from()),
        to: NoteRef::Existing(right.to()),
    };
    let remove_left = Command::RemoveTie {
        from: left.from(),
        to: left.to(),
    };
    let prime = mark(4, Dead, true);
    let change = mark(2, Dead, true);
    reject_edit(
        &mut open(&start),
        vec![prime.clone(), remove_left.clone(), change.clone()],
        2,
        Rejection::InvalidTie(Box::new(StructureError::DeadTie(note_id(2)))),
    );
    reject_edit(
        &mut open(&left_only),
        vec![
            prime.clone(),
            add_right,
            remove_left.clone(),
            change.clone(),
        ],
        3,
        Rejection::InvalidTie(Box::new(StructureError::DeadTie(note_id(2)))),
    );
    let changed = commit(
        &start,
        vec![
            prime,
            remove_left,
            Command::DeleteNote { note: note_id(3) },
            change,
        ],
    )
    .after;
    assert!(changed.score().unwrap().ties().is_empty());
    assert_eq!(
        changed.describe_note(note_id(2)).unwrap().articulation(),
        Some(Dead)
    );
}
