//! An original two-tone passage for testing distinct fretted marks.

use super::let_ring::{guitar_with, passage, ring};
use super::*;

fn mute(note: u128, enabled: bool) -> Command {
    Command::SetPalmMute {
        note: note_id(note),
        enabled,
    }
}

fn marked_passage() -> Project {
    commit(&passage(), vec![ring(1, true), mute(2, true)]).after
}

#[test]
fn palm_mute_marks_the_second_tone_of_a_ringing_chord() {
    let start = commit(&passage(), vec![ring(1, true)]).after;
    let note = note_id(2);
    let before = start.describe_note(note).unwrap();
    assert!(!before.palm_mute());

    // The commit helper checks exact snapshot equality through Undo and Redo.
    let committed = commit(&start, vec![mute(2, true)]);
    assert_eq!(committed.results, [CommandResult::PalmMuteChanged { note }]);
    let after = committed.after.describe_note(note).unwrap();
    assert!(after.palm_mute());
    assert!(!after.let_ring());
    assert_eq!(after.event, event_id(1));
    assert_eq!(after.note, note);
    assert_eq!(after.position, at(1, 1, 2));
    assert_eq!(after.length, quarters(1));
    assert_eq!(after.sounding(), Some(pitch(Step::B, 3)));
    assert_eq!(after.fingering(), Some(fingering(2, 0)));
    assert_eq!(after.notation().source, after.tablature().unwrap().source);
    assert_eq!(after.attack(), before.attack());
    assert_eq!(
        committed.after.describe_note(note_id(1)),
        start.describe_note(note_id(1))
    );

    let mut service = open(&committed.after);
    assert_eq!(
        submit(&mut service, 1, edit(vec![ring(1, false), ring(2, true)])),
        Err(CommandError::Rejected {
            command: 1,
            reason: Rejection::Note(EditError::ConflictingFrettedMarks(note)),
        })
    );
    assert_eq!(service.snapshot(), &committed.after);
}

#[test]
fn palm_mute_and_let_ring_require_an_explicit_clear_on_the_same_tone() {
    let start = marked_passage();
    let mut service = open(&start);
    let revision = service.revision();
    assert_eq!(
        submit(&mut service, 1, edit(vec![mute(2, false), mute(1, true)])),
        Err(CommandError::Rejected {
            command: 1,
            reason: Rejection::Note(EditError::ConflictingFrettedMarks(note_id(1))),
        })
    );
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.revision(), revision);
    assert_eq!(service.undo_stack().len(), 0);

    let switched = commit(
        &start,
        vec![ring(1, false), mute(1, true), mute(2, false), ring(2, true)],
    );
    let first = switched.after.describe_note(note_id(1)).unwrap();
    let second = switched.after.describe_note(note_id(2)).unwrap();
    assert_eq!((first.let_ring(), first.palm_mute()), (false, true));
    assert_eq!((second.let_ring(), second.palm_mute()), (true, false));
    assert_eq!((first.event, second.event), (event_id(1), event_id(1)));
}

#[test]
fn palm_mute_survives_refret_pitch_accidental_restring_and_both_retunes() {
    let start = marked_passage();
    let mut service = open(&start);
    let note = note_id(2);
    let c_sharp_4 = SpelledPitch::new(Step::C, Alteration::Sharp, 4).unwrap();
    let steps = [
        (
            Command::ChangeFret {
                note,
                fingering: fingering(2, 3),
                key: key(0),
            },
            pitch(Step::D, 4),
            fingering(2, 3),
        ),
        (
            Command::ChangeWrittenPitch {
                note,
                written: pitch(Step::C, 5),
                string: None,
            },
            pitch(Step::C, 4),
            fingering(2, 1),
        ),
        (
            Command::ChangeAccidental {
                note,
                alteration: Alteration::Sharp,
                string: None,
            },
            c_sharp_4,
            fingering(2, 2),
        ),
        (
            Command::ChangeFret {
                note,
                fingering: fingering(3, 6),
                key: key(0),
            },
            c_sharp_4,
            fingering(3, 6),
        ),
        (
            Command::RetunePart {
                part: part_id(GUITAR),
                instrument: FrettedInstrument::standard_guitar(Capo::at_fret(1)).unwrap(),
                policy: RetunePolicy::PreserveFrets {
                    fallback_key: key(0),
                },
            },
            pitch(Step::D, 4),
            fingering(3, 6),
        ),
        (
            Command::RetunePart {
                part: part_id(GUITAR),
                instrument: FrettedInstrument::standard_guitar(Capo::NONE).unwrap(),
                policy: RetunePolicy::PreservePitches { choices: vec![] },
            },
            pitch(Step::D, 4),
            fingering(3, 7),
        ),
    ];
    for (index, (command, sounding, stop)) in steps.into_iter().enumerate() {
        let before = service.snapshot().clone();
        let operation = 1 + 3 * index as u128;
        accept(&mut service, operation, edit(vec![command]));
        let changed = service.snapshot().clone();
        let muted = changed.describe_note(note).unwrap();
        let ringing = changed.describe_note(note_id(1)).unwrap();
        assert_eq!((muted.let_ring(), muted.palm_mute()), (false, true));
        assert_eq!((ringing.let_ring(), ringing.palm_mute()), (true, false));
        assert_eq!(muted.event, event_id(1));
        assert_eq!(muted.end, local(3, 2));
        assert_eq!(muted.sounding(), Some(sounding));
        assert_eq!(muted.fingering(), Some(stop));
        accept(&mut service, operation + 1, Action::Undo);
        assert_eq!(service.snapshot(), &before);
        accept(&mut service, operation + 2, Action::Redo);
        assert_eq!(service.snapshot(), &changed);
    }

    let reshaped = commit(
        service.snapshot(),
        vec![
            Command::ChangeDuration {
                event: EventRef::Existing(event_id(1)),
                value: written(NoteValue::Eighth),
            },
            Command::AddChordTone {
                event: EventRef::Existing(event_id(1)),
                input: NoteInput::Fret {
                    fingering: fingering(4, 0),
                    key: key(0),
                },
            },
        ],
    );
    let muted = reshaped.after.describe_note(note).unwrap();
    assert!(muted.palm_mute());
    assert_eq!(muted.end, local(1, 1));
    let [_, CommandResult::ChordToneAdded { note: plain, .. }] = reshaped.results.as_slice() else {
        panic!("expected a new chord tone");
    };
    let plain = reshaped.after.describe_note(*plain).unwrap();
    assert_eq!(plain.sounding(), Some(pitch(Step::D, 3)));
    assert_eq!((plain.let_ring(), plain.palm_mute()), (false, false));
}

#[test]
fn palm_mute_copies_keep_independent_notes_and_survive_delete_undo() {
    let start = marked_passage();
    let slot = slot(NECK, 1);
    let source = &start.score().unwrap().voice(slot).unwrap().events()[0];
    let contents: Vec<_> = source.notes().iter().map(Note::content).collect();
    let copied = commit(
        &start,
        vec![
            Command::CopyMeasures {
                source: vec![bar(1)],
                target_start: bar(2),
                scope: CopyScope::AllParts,
            },
            Command::PlaceEvent {
                voice: slot,
                measure: MeasureRef::Existing(bar(2)),
                offset: local(2, 1),
                value: written(NoteValue::Quarter),
                notes: contents.clone(),
                tremolo_bar_vibrato: None,
                pick_stroke: None,
                beat_text: None,
            },
        ],
    )
    .after;
    let events = copied.score().unwrap().voice(slot).unwrap().events();
    assert_eq!(events[0], *source);
    assert_eq!(
        events.iter().map(Event::id).collect::<HashSet<_>>().len(),
        3
    );
    assert_eq!(
        events
            .iter()
            .flat_map(|event| event.notes().iter().map(Note::id))
            .collect::<HashSet<_>>()
            .len(),
        6,
    );
    for (event, position) in events.iter().zip([at(1, 1, 2), at(2, 1, 2), at(2, 2, 1)]) {
        assert_eq!(event.position(), position);
        assert_eq!(
            event.notes().iter().map(Note::content).collect::<Vec<_>>(),
            contents
        );
        assert!(
            copied
                .describe_note(event.notes()[0].id())
                .unwrap()
                .let_ring()
        );
        assert!(
            copied
                .describe_note(event.notes()[1].id())
                .unwrap()
                .palm_mute()
        );
    }

    let copied_note = events[1].notes()[1].id();
    let modified = commit(
        &copied,
        vec![Command::SetPalmMute {
            note: copied_note,
            enabled: false,
        }],
    )
    .after;
    assert!(!modified.describe_note(copied_note).unwrap().palm_mute());
    let original = modified.describe_note(note_id(2)).unwrap();
    assert!(original.palm_mute());
    assert_eq!(original.event, event_id(1));

    let deleted = commit(&modified, vec![Command::DeleteNote { note: note_id(2) }]).after;
    assert!(deleted.describe_note(note_id(2)).is_none());
    assert!(deleted.describe_note(note_id(1)).unwrap().let_ring());
    assert_eq!(
        deleted
            .describe_notes()
            .filter(NoteDescription::palm_mute)
            .count(),
        1
    );
}

#[test]
fn palm_mute_rejects_direct_conflicts_and_marked_grace_content() {
    let fretted = FrettedNote::new(pitch(Step::B, 3), fingering(2, 0)).with_palm_mute(true);
    let incompatible = NoteContent::Fretted(fretted.with_let_ring(true));
    let start = passage();
    let slot = slot(NECK, 1);
    let tone = Note::new(note_id(101), incompatible);
    let event = Event::new(event_id(1), at(1, 0, 1), written(NoteValue::Quarter), tone).unwrap();
    let part = Part::new(
        part_id(GUITAR),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff(
            NECK,
            vec![voice(1, vec![event], vec![])],
            Markings::default(),
        )],
    )
    .unwrap();
    let invalid = |part| {
        Project::new(
            start.id(),
            start.timeline().clone(),
            Some(Score::new([part]).unwrap()),
        )
    };
    assert_eq!(
        invalid(part),
        Err(StructureError::ConflictingFrettedMarks(note_id(101)))
    );

    let grace = GraceEvent::chord(
        grace_id(1),
        at(1, 1, 2),
        0,
        GraceKind::Acciaccatura,
        written(NoteValue::Eighth),
        [
            Note::fretted(note_id(102), pitch(Step::E, 4), fingering(1, 0)),
            Note::new(note_id(101), NoteContent::Fretted(fretted)),
        ],
    )
    .unwrap();
    assert_eq!(
        invalid(guitar_with(vec![grace])),
        Err(StructureError::PalmMuteOnGrace(note_id(101))),
    );

    let mut service = open(&start);
    let place = |note| Command::PlaceEvent {
        voice: slot,
        measure: MeasureRef::Existing(bar(2)),
        offset: local(0, 1),
        value: written(NoteValue::Quarter),
        notes: vec![note],
        tremolo_bar_vibrato: None,
        pick_stroke: None,
        beat_text: None,
    };
    assert!(matches!(
        submit(
            &mut service,
            1,
            edit(vec![ring(1, true), place(incompatible)])
        ),
        Err(CommandError::Rejected {
            command: 1,
            reason: Rejection::Note(EditError::ConflictingFrettedMarks(_)),
        })
    ));
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.revision(), Revision::INITIAL);
    assert_eq!(service.undo_stack().len(), 0);
    accept(
        &mut service,
        1,
        edit(vec![ring(1, true), place(NoteContent::Fretted(fretted))]),
    );
    assert!(
        service
            .snapshot()
            .describe_note(note_id(1))
            .unwrap()
            .let_ring()
    );
    assert_eq!(
        service
            .snapshot()
            .describe_notes()
            .filter(NoteDescription::palm_mute)
            .count(),
        1,
    );
}

#[test]
fn palm_mute_rejects_setting_or_clearing_ineligible_notes_atomically() {
    let grace = GraceEvent::new(
        grace_id(2),
        at(1, 1, 2),
        0,
        GraceKind::Acciaccatura,
        written(NoteValue::Eighth),
        Note::fretted(note_id(102), pitch(Step::B, 3), fingering(2, 0)),
    )
    .unwrap();
    let other = ensemble();
    let score = other.score().unwrap();
    let piano = score.part(part_id(PIANO)).unwrap().clone();
    let drums = score.part(part_id(DRUMS)).unwrap().clone();
    let start = project(
        Timeline::new(plain_bars(2)).unwrap(),
        vec![guitar_with(vec![grace]), piano, drums],
        vec![],
    );
    assert!(!start.describe_note(note_id(11)).unwrap().palm_mute());
    assert!(!start.describe_note(note_id(81)).unwrap().palm_mute());
    let mut service = open(&start);
    accept(&mut service, 1, edit(vec![ring(1, true)]));
    accept(&mut service, 2, edit(vec![mute(2, true)]));
    accept(&mut service, 3, Action::Undo);
    let before = service.snapshot().clone();
    let revision = service.revision();

    for (target, reason) in [
        (102, Rejection::PalmMuteOnGrace(note_id(102))),
        (11, Rejection::Note(EditError::WrongInstrumentKind)),
        (81, Rejection::Note(EditError::WrongInstrumentKind)),
        (99, Rejection::UnknownNote(note_id(99))),
    ] {
        for enabled in [true, false] {
            assert_eq!(
                submit(
                    &mut service,
                    4,
                    edit(vec![mute(2, true), mute(target, enabled)])
                ),
                Err(CommandError::Rejected {
                    command: 1,
                    reason: reason.clone()
                }),
            );
            assert_eq!(service.snapshot(), &before);
            assert_eq!(service.revision(), revision);
            assert_eq!(service.undo_stack().len(), 1);
            assert_eq!(service.redo_stack().len(), 1);
        }
    }
    accept(&mut service, 4, edit(vec![mute(2, true)]));
    assert!(
        service
            .snapshot()
            .describe_note(note_id(2))
            .unwrap()
            .palm_mute()
    );
}

#[test]
fn palm_mute_noop_and_accepted_retry_after_undo_preserve_redo() {
    let start = passage();
    let mut service = open(&start);
    let request = Request {
        project: start.id(),
        session: service.session(),
        operation: OperationId::new(1).unwrap(),
        expected: service.revision(),
        action: edit(vec![mute(2, true)]),
    };
    let original = service.submit(request.clone()).unwrap();
    let marked = service.snapshot().clone();
    assert!(marked.describe_note(note_id(2)).unwrap().palm_mute());
    assert_eq!(
        accept(&mut service, 2, edit(vec![mute(2, true)])).outcome,
        Outcome::Unchanged
    );
    assert_eq!(service.revision(), original.revision);
    assert_eq!(service.undo_stack().len(), 1);

    let undone = accept(&mut service, 3, Action::Undo);
    assert_eq!(service.submit(request.clone()), Ok(original));
    assert_eq!(
        accept(&mut service, 4, edit(vec![mute(2, false)])).outcome,
        Outcome::Unchanged
    );
    assert_eq!(
        service.submit(Request {
            action: edit(vec![mute(2, false)]),
            ..request.clone()
        }),
        Err(CommandError::OperationConflict(request.operation)),
    );
    assert_eq!(service.revision(), undone.revision);
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.undo_stack().len(), 0);
    assert_eq!(service.redo_stack().len(), 1);
    accept(&mut service, 5, Action::Redo);
    assert_eq!(service.snapshot(), &marked);
    assert_eq!(commit(&marked, vec![mute(2, false)]).after, start);
}

#[test]
fn palm_mute_is_local_only_and_invalidates_review_in_its_cell() {
    let start = passage();
    let mut service = open(&start);
    let commands = vec![
        Command::ChangeFret {
            note: note_id(1),
            fingering: fingering(1, 3),
            key: key(0),
        },
        mute(2, true),
    ];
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
                action: propose(commands[..1].to_vec()),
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
        Err(WorkError::UnsupportedCommand { command: 1 }),
    );
    let unchanged = service.work(work).unwrap();
    assert_eq!(unchanged.revision(), WorkRevision::INITIAL);
    assert_eq!(unchanged.candidate(), &start);
    assert!(unchanged.changes().is_empty());
    let mut delegate = service.work_delegate(grant);
    assert_eq!(
        delegate.stage(work, WorkRevision::INITIAL, &commands[..1]),
        Ok(WorkRevision::new(1)),
    );
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.undo_stack().len(), 0);

    accept(&mut service, 1, edit(vec![mute(2, true)]));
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

#[test]
fn palm_mute_keeps_tie_edges_and_attack_suppression() {
    let events = [
        stopped(
            1,
            at(1, 0, 1),
            NoteValue::Quarter,
            &[(1, pitch(Step::E, 4), 1, 0)],
        ),
        stopped(
            2,
            at(1, 1, 1),
            NoteValue::Quarter,
            &[(2, pitch(Step::E, 4), 1, 0)],
        ),
    ];
    let guitar = Part::new(
        part_id(GUITAR),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff(
            NECK,
            vec![voice(1, events.to_vec(), vec![])],
            Markings::default(),
        )],
    )
    .unwrap();
    let tie = Tie::new(note_id(1), note_id(2));
    let start = project(
        Timeline::new(plain_bars(1)).unwrap(),
        vec![guitar],
        vec![tie],
    );
    let marked = commit(&start, vec![mute(1, true), mute(2, true)]).after;
    assert_eq!(marked.score().unwrap().ties(), &[tie]);
    assert!(marked.describe_note(note_id(1)).unwrap().palm_mute());
    assert!(marked.describe_note(note_id(2)).unwrap().palm_mute());
    assert_eq!(marked.playback_entries(), Some(1));
    let rate = SampleRate::new(48_000).unwrap();
    let playback = marked.playback(rate).unwrap();
    assert_eq!(playback.events(), start.playback(rate).unwrap().events());
    assert!(matches!(
        playback.events(),
        [PlaybackEvent::Attack { note, event, .. }] if *note == note_id(1) && *event == event_id(1)
    ));
}
