//! Written vibrato belongs to a tone, even when its stop is used again.

use super::let_ring::passage;
use super::*;
use FrettedVibrato::{Slight, Wide};

fn vibrato(note: u128, vibrato: Option<FrettedVibrato>) -> Command {
    Command::SetVibrato {
        note: note_id(note),
        vibrato,
    }
}

#[test]
fn vibrato_replaces_and_clears_one_tone_without_changing_the_played_music() {
    let repeated = stopped(
        3,
        at(1, 3, 2),
        NoteValue::Quarter,
        &[(3, pitch(Step::E, 4), 1, 0)],
    );
    let source = passage();
    let chord = source
        .score()
        .unwrap()
        .voice(slot(NECK, 1))
        .unwrap()
        .events()[0]
        .clone();
    let start = project(
        Timeline::new(plain_bars(2)).unwrap(),
        vec![guitar(vec![chord, repeated], vec![])],
        vec![],
    );
    let muted = commit(
        &start,
        vec![Command::SetPalmMute {
            note: note_id(2),
            enabled: true,
        }],
    )
    .after;
    let rate = SampleRate::new(48_000).unwrap();
    let mut before = muted.describe_note(note_id(1)).unwrap();
    let mut service = open(&muted);

    for (operation, strength) in [(1, Some(Slight)), (3, Some(Wide)), (5, None)] {
        let receipt = accept(&mut service, operation, edit(vec![vibrato(1, strength)]));
        let Outcome::Edited {
            region,
            results,
            placement,
            ..
        } = receipt.outcome
        else {
            panic!("each different setting changes the score");
        };
        assert_eq!(region, [span(slot(NECK, 1), 1, r(1, 2), r(3, 2))]);
        assert_eq!(
            results,
            [CommandResult::VibratoChanged { note: note_id(1) }]
        );
        assert!(placement.is_empty());
        let after = service.snapshot().describe_note(note_id(1)).unwrap();
        assert_eq!(after.vibrato(), strength);
        assert_eq!(after.notation().source, after.tablature().unwrap().source);
        assert_eq!(after.note, before.note);
        assert_eq!(after.event, before.event);
        assert_eq!(after.position, before.position);
        assert_eq!(after.end, before.end);
        assert_eq!(after.written_value, before.written_value);
        assert_eq!(after.sounding(), before.sounding());
        assert_eq!(after.written(), before.written());
        assert_eq!(after.fingering(), before.fingering());
        assert_eq!(after.attack(), before.attack());
        assert_eq!(after.diagnostics, before.diagnostics);
        for id in [2, 3] {
            assert_eq!(
                service.snapshot().describe_note(note_id(id)),
                muted.describe_note(note_id(id))
            );
        }
        assert_eq!(
            service.snapshot().playback(rate).unwrap().events(),
            muted.playback(rate).unwrap().events(),
        );
        let unchanged = accept(
            &mut service,
            operation + 1,
            edit(vec![vibrato(1, strength)]),
        );
        assert_eq!(unchanged.outcome, Outcome::Unchanged);
        assert_eq!(unchanged.revision, receipt.revision);
        before = after;
    }
    assert_eq!(service.snapshot(), &muted);
    assert_eq!(service.undo_stack().len(), 3);
    accept(&mut service, 7, Action::Undo);
    assert_eq!(
        service
            .snapshot()
            .describe_note(note_id(1))
            .unwrap()
            .vibrato(),
        Some(Wide)
    );
    accept(&mut service, 8, Action::Redo);
    assert_eq!(service.snapshot(), &muted);
}

pub(super) fn guitar(events: Vec<Event>, graces: Vec<GraceEvent>) -> Part {
    Part::new(
        part_id(GUITAR),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff(
            NECK,
            vec![voice(1, events, graces)],
            Markings::default(),
        )],
    )
    .unwrap()
}

fn guitar_note(id: u128, content: FrettedNote) -> Note {
    Note::new(note_id(id), NoteContent::Fretted(content))
}

fn plain() -> FrettedNote {
    FrettedNote::new(pitch(Step::E, 4), fingering(1, 0))
}

pub(super) fn assemble(events: Vec<Event>, ties: Vec<Tie>) -> Result<Project, StructureError> {
    let score = Score::new([guitar(events, vec![])])
        .unwrap()
        .with_ties(ties)
        .unwrap();
    Project::new(
        passage().id(),
        Timeline::new(plain_bars(2)).unwrap(),
        Some(score),
    )
}

#[track_caller]
pub(super) fn reject_edit(
    service: &mut CommandService,
    commands: Vec<Command>,
    command: usize,
    reason: Rejection,
) {
    let before = service.snapshot().clone();
    let revision = service.revision();
    let undo = service.undo_stack().collect::<Vec<_>>();
    let redo = service.redo_stack().collect::<Vec<_>>();
    assert_eq!(
        submit(service, 50, edit(commands)),
        Err(CommandError::Rejected { command, reason }),
    );
    assert_eq!(service.snapshot(), &before);
    assert_eq!(service.revision(), revision);
    assert!(service.undo_stack().eq(undo));
    assert!(service.redo_stack().eq(redo));
}

#[test]
fn vibrato_is_exclusive_with_all_other_marks_in_ordered_edits() {
    let start = passage();
    let note = note_id(1);
    let muted = |enabled| Command::SetPalmMute { note, enabled };
    let other_marks = [
        [muted(true), muted(false)],
        [
            super::let_ring::ring(1, true),
            super::let_ring::ring(1, false),
        ],
    ];
    let articulations = [
        FrettedArticulation::Dead,
        FrettedArticulation::Staccato,
        FrettedArticulation::Accent,
        FrettedArticulation::HeavyAccent,
        FrettedArticulation::Tenuto,
    ]
    .map(|articulation| {
        [true, false].map(|enabled| Command::SetArticulation {
            note,
            articulation,
            enabled,
        })
    });
    let conflict = || Rejection::Note(EditError::ConflictingFrettedMarks(note));
    let vibrating = commit(&start, vec![vibrato(1, Some(Slight))]).after;
    for [set, clear] in other_marks.into_iter().chain(articulations) {
        let marked = commit(&start, vec![set.clone()]).after;
        let mut service = open(&marked);
        assert_eq!(
            accept(&mut service, 1, edit(vec![vibrato(1, None)])).outcome,
            Outcome::Unchanged,
        );
        assert_eq!(service.snapshot(), &marked);
        reject_edit(
            &mut open(&marked),
            vec![vibrato(1, Some(Slight)), clear.clone()],
            0,
            conflict(),
        );
        reject_edit(
            &mut open(&vibrating),
            vec![set.clone(), vibrato(1, None)],
            0,
            conflict(),
        );
        reject_edit(
            &mut open(&start),
            vec![set.clone(), vibrato(1, Some(Slight))],
            1,
            conflict(),
        );
        assert_eq!(
            commit(&marked, vec![clear, vibrato(1, Some(Slight))]).after,
            vibrating,
        );
        assert_eq!(
            commit(&vibrating, vec![vibrato(1, None), set]).after,
            marked
        );
    }
}

#[test]
fn vibrato_validates_assembled_and_placed_content() {
    let marked = plain().with_vibrato(Some(Wide));
    assert_eq!(plain().vibrato(), None);
    assert_eq!(marked.vibrato(), Some(Wide));
    assert_eq!(marked.with_vibrato(None), plain());
    let place = |note| Command::PlaceEvent {
        voice: slot(NECK, 1),
        measure: MeasureRef::Existing(bar(2)),
        offset: local(0, 1),
        value: written(NoteValue::Quarter),
        notes: vec![NoteContent::Fretted(note)],
        tremolo_bar_vibrato: None,
        pick_stroke: None,
        beat_text: None,
    };
    let start = passage();
    let mut service = open(&start);
    for conflicting in [
        marked.with_let_ring(true),
        marked.with_palm_mute(true),
        marked.with_articulation(Some(FrettedArticulation::Accent)),
    ] {
        let event = Event::new(
            event_id(1),
            at(1, 0, 1),
            written(NoteValue::Quarter),
            guitar_note(1, conflicting),
        )
        .unwrap();
        assert_eq!(
            assemble(vec![event], vec![]),
            Err(StructureError::ConflictingFrettedMarks(note_id(1))),
        );
        assert!(matches!(
            submit(
                &mut service,
                1,
                edit(vec![vibrato(1, Some(Slight)), place(conflicting)])
            ),
            Err(CommandError::Rejected {
                command: 1,
                reason: Rejection::Note(EditError::ConflictingFrettedMarks(_)),
            }),
        ));
        assert_eq!(service.snapshot(), &start);
        assert_eq!(service.revision(), Revision::INITIAL);
        assert_eq!(service.undo_stack().len(), 0);
    }
    let accepted = accept(&mut service, 1, edit(vec![place(marked)]));
    let Outcome::Edited { results, .. } = accepted.outcome else {
        panic!("placing a vibrato tone must edit");
    };
    let [CommandResult::EventPlaced { notes, .. }] = results.as_slice() else {
        panic!("one new event must be placed");
    };
    assert_eq!(
        service
            .snapshot()
            .describe_note(notes[0])
            .unwrap()
            .vibrato(),
        Some(Wide)
    );
}

#[test]
fn vibrato_refuses_nonordinary_and_other_instrument_targets_atomically() {
    let grace = |note| {
        GraceEvent::new(
            grace_id(2),
            at(1, 1, 2),
            0,
            GraceKind::Acciaccatura,
            written(NoteValue::Eighth),
            guitar_note(102, note),
        )
        .unwrap()
    };
    let base = passage();
    let score = Score::new([super::let_ring::guitar_with(vec![grace(
        plain().with_vibrato(Some(Slight)),
    )])])
    .unwrap();
    assert_eq!(
        Project::new(base.id(), base.timeline().clone(), Some(score)),
        Err(StructureError::VibratoOnGrace(note_id(102))),
    );

    let ensemble = ensemble();
    let score = ensemble.score().unwrap();
    let start = project(
        base.timeline().clone(),
        vec![
            super::let_ring::guitar_with(vec![grace(plain())]),
            score.part(part_id(PIANO)).unwrap().clone(),
            score.part(part_id(DRUMS)).unwrap().clone(),
        ],
        vec![],
    );
    let mut service = open(&start);
    accept(&mut service, 1, edit(vec![vibrato(1, Some(Slight))]));
    accept(&mut service, 2, edit(vec![vibrato(1, Some(Wide))]));
    accept(&mut service, 3, Action::Undo);
    for (note, reason) in [
        (102, Rejection::VibratoOnGrace(note_id(102))),
        (11, Rejection::Note(EditError::WrongInstrumentKind)),
        (81, Rejection::Note(EditError::WrongInstrumentKind)),
        (99, Rejection::UnknownNote(note_id(99))),
    ] {
        for setting in [Some(Wide), None] {
            reject_edit(
                &mut service,
                vec![vibrato(2, Some(Wide)), vibrato(note, setting)],
                1,
                reason.clone(),
            );
        }
    }
}

pub(super) fn tie_events(marked: Option<u128>) -> Vec<Event> {
    (1..=2)
        .map(|event| {
            let at = at(1, event as i64 - 1, 1);
            let top = plain().with_vibrato((marked == Some(event)).then_some(Wide));
            let lower = FrettedNote::new(pitch(Step::B, 3), fingering(2, 0));
            Event::chord(
                event_id(event),
                at,
                written(NoteValue::Quarter),
                [guitar_note(event, top), guitar_note(event + 2, lower)],
            )
            .unwrap()
        })
        .collect()
}

#[test]
fn vibrato_conflicts_with_either_tie_endpoint_in_each_edit_order() {
    let edge = tie(1, 2);
    let sibling_edge = tie(3, 4);
    let untied = assemble(tie_events(None), vec![sibling_edge]).unwrap();
    let tied = assemble(tie_events(None), vec![sibling_edge, edge]).unwrap();
    let add = Command::AddTie {
        from: NoteRef::Existing(edge.from()),
        to: NoteRef::Existing(edge.to()),
    };
    let remove = Command::RemoveTie {
        from: edge.from(),
        to: edge.to(),
    };
    for note in [1, 2] {
        let error = StructureError::VibratoTie(note_id(note));
        assert_eq!(
            assemble(tie_events(Some(note)), vec![sibling_edge, edge]),
            Err(error)
        );
        let marked = assemble(tie_events(Some(note)), vec![sibling_edge]).unwrap();
        let reason = Rejection::InvalidTie(Box::new(error));
        let set = vibrato(note, Some(Wide));
        let clear = vibrato(note, None);

        reject_edit(
            &mut open(&tied),
            vec![set.clone(), remove.clone()],
            0,
            reason.clone(),
        );
        reject_edit(
            &mut open(&marked),
            vec![add.clone(), clear.clone()],
            0,
            reason.clone(),
        );
        reject_edit(
            &mut open(&untied),
            vec![set.clone(), add.clone()],
            1,
            reason.clone(),
        );
        reject_edit(
            &mut open(&untied),
            vec![add.clone(), set.clone()],
            1,
            reason,
        );

        assert_eq!(commit(&tied, vec![remove.clone(), set]).after, marked);
        assert_eq!(commit(&marked, vec![clear, add.clone()]).after, tied);
        let rate = SampleRate::new(48_000).unwrap();
        assert_eq!(
            marked.playback(rate).unwrap(),
            untied.playback(rate).unwrap()
        );
    }
}

#[test]
fn vibrato_survives_fretted_edits_copying_and_sibling_deletion() {
    let source = commit(
        &passage(),
        vec![vibrato(1, Some(Slight)), vibrato(2, Some(Wide))],
    )
    .after;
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
        before_copy = commit(&before_copy, vec![command]).after;
        assert_eq!(
            before_copy.describe_note(note).unwrap().vibrato(),
            Some(Slight)
        );
        assert_eq!(
            before_copy.describe_note(note_id(2)).unwrap().vibrato(),
            Some(Wide)
        );
    }

    let source_notes = before_copy.score().unwrap().voice(voice).unwrap().events()[0]
        .notes()
        .iter()
        .map(Note::content)
        .collect::<Vec<_>>();
    let copied = commit(
        &before_copy,
        vec![
            Command::CopyMeasures {
                source: vec![bar(1)],
                target_start: bar(2),
                scope: CopyScope::AllParts,
            },
            Command::PlaceEvent {
                voice,
                measure: MeasureRef::Existing(bar(2)),
                offset: local(2, 1),
                value: written(NoteValue::Eighth),
                notes: source_notes.clone(),
                tremolo_bar_vibrato: None,
                pick_stroke: None,
                beat_text: None,
            },
        ],
    )
    .after;
    let events = copied.score().unwrap().voice(voice).unwrap().events();
    assert_eq!(events.len(), 3);
    let ids = events
        .iter()
        .flat_map(|event| event.notes().iter().map(Note::id));
    assert_eq!(ids.collect::<HashSet<_>>().len(), 6);
    for (event, position) in events.iter().zip([at(1, 1, 2), at(2, 1, 2), at(2, 2, 1)]) {
        assert_eq!(event.position(), position);
        assert!(
            event
                .notes()
                .iter()
                .map(Note::content)
                .eq(source_notes.iter().copied())
        );
    }
    let removed = events[1].notes()[0].id();
    let sibling = events[1].notes()[1].id();
    let deleted = commit(&copied, vec![Command::DeleteNote { note: removed }]).after;
    assert!(deleted.describe_note(removed).is_none());
    assert_eq!(
        deleted.describe_note(sibling),
        copied.describe_note(sibling)
    );
    assert_eq!(deleted.describe_note(note), copied.describe_note(note));
}

#[test]
fn vibrato_respects_local_authority_review_and_receipt_replay() {
    let start = passage();
    let mut service = open(&start);
    let request = Request {
        project: start.id(),
        session: service.session(),
        operation: OperationId::new(1).unwrap(),
        expected: Revision::INITIAL,
        action: edit(vec![vibrato(1, Some(Wide))]),
    };
    let grant_target = Target::Measures {
        part: part_id(GUITAR),
        measures: vec![bar(1)],
    };
    let grant = service.grant(vec![grant_target.clone()]).unwrap();
    assert_eq!(
        service.delegate(grant).submit(request.clone()),
        Err(CommandError::Denied)
    );
    assert_eq!(
        submit(&mut service, 2, propose(vec![vibrato(1, Some(Wide))])),
        Err(CommandError::Denied)
    );
    let grant = service
        .grant_work(&WorkScope {
            read: vec![grant_target.clone()],
            edit: vec![grant_target],
        })
        .unwrap();
    let mut delegate = service.work_delegate(grant);
    let work = delegate.open(Playability::Report).unwrap();
    assert_eq!(
        delegate.stage(work, WorkRevision::INITIAL, &[vibrato(1, Some(Wide))]),
        Err(WorkError::UnsupportedCommand { command: 0 }),
    );
    let proposal = proposed(&accept(
        &mut service,
        2,
        propose(vec![Command::ChangeFret {
            note: note_id(2),
            fingering: fingering(2, 3),
            key: key(0),
        }]),
    ));
    let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
    let original = service.submit(request.clone()).unwrap();
    assert_eq!(
        submit(&mut service, 3, Action::Approve { proposal, review }),
        Err(CommandError::StaleProposal {
            proposal,
            changed: vec![cell(slot(NECK, 1), 1)]
        }),
    );

    let marked = service.snapshot().clone();
    let undone = accept(&mut service, 4, Action::Undo);
    assert_eq!(service.submit(request.clone()), Ok(original));
    assert_eq!(
        service.submit(Request {
            action: edit(vec![vibrato(1, Some(Slight))]),
            ..request
        }),
        Err(CommandError::OperationConflict(
            OperationId::new(1).unwrap()
        )),
    );
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.revision(), undone.revision);
    assert_eq!(service.undo_stack().len(), 0);
    assert_eq!(service.redo_stack().len(), 1);
    accept(&mut service, 5, Action::Redo);
    assert_eq!(service.snapshot(), &marked);
}
