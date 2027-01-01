//! An original two-tone passage for testing one marked note.

use super::*;

pub(super) fn guitar_with(ornaments: Vec<GraceEvent>) -> Part {
    let chord = stopped(
        1,
        at(1, 1, 2),
        NoteValue::Quarter,
        &[(1, pitch(Step::E, 4), 1, 0), (2, pitch(Step::B, 3), 2, 0)],
    );
    let voice = voice(1, vec![chord], ornaments);
    Part::new(
        part_id(GUITAR),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff(NECK, vec![voice], Markings::default())],
    )
    .unwrap()
}

pub(super) fn passage() -> Project {
    project(
        Timeline::new(plain_bars(2)).unwrap(),
        vec![guitar_with(vec![])],
        vec![],
    )
}

#[test]
fn let_ring_changes_only_the_chosen_note_of_a_chord() {
    let start = passage();
    let note = note_id(1);
    let mate = note_id(2);
    let before = start.describe_note(note).unwrap();
    assert!(!before.let_ring());
    let committed = commit(
        &start,
        vec![Command::SetLetRing {
            note,
            enabled: true,
        }],
    );
    assert_eq!(committed.results, [CommandResult::LetRingChanged { note }]);

    let after = committed.after.describe_note(note).unwrap();
    assert!(after.let_ring());
    assert_eq!(after.note, note);
    assert_eq!(after.event, event_id(1));
    assert_eq!(after.part, part_id(GUITAR));
    assert_eq!(after.voice, slot(NECK, 1));
    assert_eq!(after.position, at(1, 1, 2));
    assert_eq!(after.length, quarters(1));
    assert_eq!(after.end, local(3, 2));
    assert_eq!(after.written_value, written(NoteValue::Quarter));
    assert_eq!(after.sounding(), Some(pitch(Step::E, 4)));
    assert_eq!(after.written(), Some(pitch(Step::E, 5)));
    assert_eq!(after.fingering(), Some(fingering(1, 0)));
    assert_eq!(after.diagnostics, before.diagnostics);
    assert_eq!(
        committed.after.describe_note(mate),
        start.describe_note(mate)
    );
    assert_eq!(after.notation().source, after.tablature().unwrap().source);
    assert_eq!(after.attack(), before.attack());
    assert_eq!(committed.region, [span(slot(NECK, 1), 1, r(1, 2), r(3, 2))]);
    assert!(committed.placement.is_empty());
}

pub(super) fn ring(note: u128, enabled: bool) -> Command {
    Command::SetLetRing {
        note: note_id(note),
        enabled,
    }
}

#[test]
fn identical_assignments_and_replayed_receipts_leave_history_intact() {
    let start = passage();
    let mut service = open(&start);
    let request = Request {
        project: start.id(),
        session: service.session(),
        operation: OperationId::new(1).unwrap(),
        expected: service.revision(),
        action: edit(vec![ring(1, true)]),
    };
    let original = service.submit(request.clone()).unwrap();
    let marked = service.snapshot().clone();
    assert!(marked.describe_note(note_id(1)).unwrap().let_ring());
    assert_eq!(service.undo_stack().len(), 1);
    assert_eq!(
        accept(&mut service, 2, edit(vec![ring(1, true)])).outcome,
        Outcome::Unchanged
    );
    assert_eq!(service.revision(), original.revision);
    assert_eq!(service.undo_stack().len(), 1);

    let stale = Request {
        operation: OperationId::new(3).unwrap(),
        action: edit(vec![ring(1, false)]),
        ..request.clone()
    };
    assert_eq!(
        service.submit(stale),
        Err(CommandError::StaleRevision {
            expected: request.expected,
            current: original.revision,
        })
    );
    assert_eq!(service.snapshot(), &marked);

    accept(&mut service, 4, Action::Undo);
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.undo_stack().len(), 0);
    assert_eq!(service.redo_stack().len(), 1);
    let undone_revision = service.revision();
    assert_eq!(service.submit(request.clone()), Ok(original));
    assert_eq!(
        accept(&mut service, 5, edit(vec![ring(1, false)])).outcome,
        Outcome::Unchanged
    );
    assert_eq!(
        service.submit(Request {
            action: edit(vec![ring(1, false)]),
            ..request.clone()
        }),
        Err(CommandError::OperationConflict(request.operation)),
    );
    assert_eq!(service.revision(), undone_revision);
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.undo_stack().len(), 0);
    assert_eq!(service.redo_stack().len(), 1);

    accept(&mut service, 6, Action::Redo);
    assert_eq!(service.snapshot(), &marked);
    assert_eq!(service.undo_stack().len(), 1);
    assert_eq!(service.redo_stack().len(), 0);
    let cleared = commit(&marked, vec![ring(1, false)]);
    assert_eq!(cleared.after, start);
}

#[test]
fn fret_pitch_accidental_and_restring_edits_keep_the_flag() {
    let mut service = open(&passage());
    accept(&mut service, 1, edit(vec![ring(1, true)]));
    let note = note_id(1);
    let f_sharp_5 = SpelledPitch::new(Step::F, Alteration::Sharp, 5).unwrap();
    let f_sharp_4 = SpelledPitch::new(Step::F, Alteration::Sharp, 4).unwrap();
    let steps = [
        (
            Command::ChangeFret {
                note,
                fingering: fingering(1, 3),
                key: key(0),
            },
            pitch(Step::G, 4),
            fingering(1, 3),
        ),
        (
            Command::ChangeWrittenPitch {
                note,
                written: pitch(Step::F, 5),
                string: None,
            },
            pitch(Step::F, 4),
            fingering(1, 1),
        ),
        (
            Command::ChangeAccidental {
                note,
                alteration: Alteration::Sharp,
                string: None,
            },
            f_sharp_4,
            fingering(1, 2),
        ),
        (
            Command::ChangeWrittenPitch {
                note,
                written: f_sharp_5,
                string: Some(StringNumber::new(3).unwrap()),
            },
            f_sharp_4,
            fingering(3, 11),
        ),
        (
            Command::ChangeFret {
                note,
                fingering: fingering(1, 2),
                key: key(1),
            },
            f_sharp_4,
            fingering(1, 2),
        ),
        (
            Command::RetunePart {
                part: part_id(GUITAR),
                instrument: FrettedInstrument::standard_guitar(Capo::at_fret(1)).unwrap(),
                policy: RetunePolicy::PreserveFrets {
                    fallback_key: key(0),
                },
            },
            pitch(Step::G, 4),
            fingering(1, 2),
        ),
    ];
    for (index, (command, sounding, stop)) in steps.into_iter().enumerate() {
        let before = service.snapshot().clone();
        let operation = 2 + 3 * index as u128;
        accept(&mut service, operation, edit(vec![command]));
        let changed = service.snapshot().clone();
        let description = changed.describe_note(note).unwrap();
        assert!(description.let_ring());
        assert_eq!(description.event, event_id(1));
        assert_eq!(description.end, local(3, 2));
        assert_eq!(description.sounding(), Some(sounding));
        assert_eq!(description.fingering(), Some(stop));
        assert!(!changed.describe_note(note_id(2)).unwrap().let_ring());
        accept(&mut service, operation + 1, Action::Undo);
        assert_eq!(service.snapshot(), &before);
        accept(&mut service, operation + 2, Action::Redo);
        assert_eq!(service.snapshot(), &changed);
    }
}

#[test]
fn copying_carries_let_ring_under_fresh_identities_and_delete_undo_restores_it() {
    let marked = commit(&passage(), vec![ring(1, true)]).after;
    let slot = slot(NECK, 1);
    let source = &marked.score().unwrap().voice(slot).unwrap().events()[0];
    let contents: Vec<_> = source.notes().iter().map(Note::content).collect();
    let copied = commit(
        &marked,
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
    assert_eq!(events.len(), 3);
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
        assert_eq!(event.length(), quarters(1));
        assert!(
            event
                .notes()
                .iter()
                .map(Note::content)
                .eq(contents.iter().copied())
        );
        assert!(
            copied
                .describe_note(event.notes()[0].id())
                .unwrap()
                .let_ring()
        );
        assert!(
            !copied
                .describe_note(event.notes()[1].id())
                .unwrap()
                .let_ring()
        );
    }

    let mut service = open(&copied);
    let deletion = accept(
        &mut service,
        1,
        edit(vec![Command::DeleteNote { note: note_id(1) }]),
    );
    let deleted = service.snapshot().clone();
    assert!(deleted.describe_note(note_id(1)).is_none());
    assert!(!deleted.describe_note(note_id(2)).unwrap().let_ring());
    assert_eq!(
        deleted
            .describe_notes()
            .filter(NoteDescription::let_ring)
            .count(),
        2,
    );

    let undo = accept(&mut service, 2, Action::Undo);
    assert!(undo.revision > deletion.revision);
    let restored = service.snapshot();
    assert_eq!(restored, &copied);
    let note = restored.describe_note(note_id(1)).unwrap();
    assert_eq!(note.note, note_id(1));
    assert_eq!(note.event, event_id(1));
    assert!(note.let_ring());
    let mate = restored.describe_note(note_id(2)).unwrap();
    assert_eq!(mate.event, note.event);
    assert!(!mate.let_ring());
    let restored_events = restored.score().unwrap().voice(slot).unwrap().events();
    assert_eq!(&restored_events[1..], &events[1..]);

    let redo = accept(&mut service, 3, Action::Redo);
    assert!(redo.revision > undo.revision);
    assert_eq!(service.snapshot(), &deleted);
}

fn grace_tone(enabled: bool) -> Note {
    let content = FrettedNote::new(pitch(Step::B, 3), fingering(2, 0)).with_let_ring(enabled);
    Note::new(note_id(101), NoteContent::Fretted(content))
}

#[test]
fn direct_grace_construction_cannot_bypass_project_validation() {
    let position = at(1, 1, 2);
    let value = written(NoteValue::Eighth);
    let kind = GraceKind::Acciaccatura;
    let graces = [
        GraceEvent::new(grace_id(1), position, 0, kind, value, grace_tone(true)).unwrap(),
        GraceEvent::chord(
            grace_id(1),
            position,
            0,
            kind,
            value,
            [
                Note::fretted(note_id(102), pitch(Step::E, 4), fingering(1, 0)),
                grace_tone(true),
            ],
        )
        .unwrap(),
    ];
    for grace in graces {
        let score = Score::new([guitar_with(vec![grace])]).unwrap();
        let result = Project::new(
            passage().id(),
            Timeline::new(plain_bars(2)).unwrap(),
            Some(score),
        );
        assert_eq!(result, Err(StructureError::LetRingOnGrace(note_id(101))));
    }
}

#[test]
fn invalid_targets_refuse_the_whole_batch() {
    let grace = GraceEvent::new(
        grace_id(1),
        at(1, 1, 2),
        0,
        GraceKind::Appoggiatura,
        written(NoteValue::Eighth),
        grace_tone(false),
    )
    .unwrap();
    let piano = Part::new(
        part_id(PIANO),
        InstrumentAssignment::piano(),
        [staff(
            TREBLE,
            vec![voice(
                1,
                vec![tone(11, at(1, 0, 1), NoteValue::Quarter, pitch(Step::C, 4))],
                vec![],
            )],
            Markings::default(),
        )],
    )
    .unwrap();
    let start = project(
        Timeline::new(plain_bars(2)).unwrap(),
        vec![guitar_with(vec![grace]), piano],
        vec![],
    );
    assert!(!start.describe_note(note_id(11)).unwrap().let_ring());
    let mut service = open(&start);
    accept(&mut service, 1, edit(vec![ring(2, true)]));
    accept(&mut service, 2, edit(vec![ring(2, false)]));
    accept(&mut service, 3, Action::Undo);
    let before = service.snapshot().clone();
    let before_revision = service.revision();

    let invalid = [
        (ring(101, true), Rejection::LetRingOnGrace(note_id(101))),
        (ring(101, false), Rejection::LetRingOnGrace(note_id(101))),
        (
            ring(11, true),
            Rejection::Note(EditError::WrongInstrumentKind),
        ),
        (ring(99, true), Rejection::UnknownNote(note_id(99))),
    ];
    for (command, reason) in invalid {
        assert_eq!(
            submit(&mut service, 4, edit(vec![ring(1, true), command])),
            Err(CommandError::Rejected { command: 1, reason }),
        );
        assert_eq!(service.snapshot(), &before);
        assert_eq!(service.revision(), before_revision);
        assert_eq!(service.undo_stack().len(), 1);
        assert_eq!(service.redo_stack().len(), 1);
    }
    accept(&mut service, 4, edit(vec![ring(1, true)]));
    assert!(
        service
            .snapshot()
            .describe_note(note_id(1))
            .unwrap()
            .let_ring()
    );
}

#[test]
fn local_let_ring_creates_no_proposal_or_work_version_authority() {
    let start = passage();
    let mut service = open(&start);
    let commands = vec![
        Command::ChangeFret {
            note: note_id(1),
            fingering: fingering(1, 3),
            key: key(0),
        },
        ring(1, true),
    ];
    assert_eq!(
        submit(&mut service, 1, propose(commands.clone())),
        Err(CommandError::Denied)
    );
    let targets = vec![Target::Measures {
        part: part_id(GUITAR),
        measures: vec![bar(1), bar(2)],
    }];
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
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.undo_stack().len(), 0);

    let mut delegate = service.work_delegate(grant);
    assert_eq!(
        delegate.stage(work, WorkRevision::INITIAL, &commands[..1]),
        Ok(WorkRevision::new(1))
    );
    assert_eq!(service.snapshot(), &start);
    let proposal = proposed(&accept(&mut service, 1, propose(commands[..1].to_vec())));
    accept(&mut service, 2, edit(vec![ring(1, true)]));
    // The existing proposal cannot overwrite a newer edit in the same bar.
    assert_eq!(
        approve(&mut service, 3, proposal),
        Err(CommandError::StaleProposal {
            proposal,
            changed: vec![cell(slot(NECK, 1), 1)]
        }),
    );
}

#[test]
fn marking_preserves_an_override_and_a_pitch_preserving_retune_can_drop_it() {
    let start = passage();
    let mut service = open(&start);
    let f_flat_5 = SpelledPitch::new(Step::F, Alteration::Flat, 5).unwrap();
    let fretted =
        FrettedNote::new(pitch(Step::E, 4), fingering(1, 0)).with_written_override(f_flat_5);
    let receipt = accept(
        &mut service,
        1,
        edit(vec![Command::PlaceEvent {
            voice: slot(NECK, 1),
            measure: MeasureRef::Existing(bar(2)),
            offset: local(0, 1),
            value: written(NoteValue::Quarter),
            notes: vec![NoteContent::Fretted(fretted)],
            tremolo_bar_vibrato: None,
            pick_stroke: None,
            beat_text: None,
        }]),
    );
    let Outcome::Edited { results, .. } = receipt.outcome else {
        panic!("placement must edit");
    };
    let [CommandResult::EventPlaced { notes, .. }] = results.as_slice() else {
        panic!("a new event");
    };
    let note = notes[0];
    accept(
        &mut service,
        2,
        edit(vec![Command::SetLetRing {
            note,
            enabled: true,
        }]),
    );
    let marked = service.snapshot().clone();
    let description = marked.describe_note(note).unwrap();
    assert!(description.let_ring());
    assert_eq!(description.written(), Some(f_flat_5));
    let retuned = commit(
        &marked,
        vec![Command::RetunePart {
            part: part_id(GUITAR),
            instrument: FrettedInstrument::new(
                Tuning::standard_guitar(),
                Fret::new(22),
                Capo::NONE,
                Transposition::CONCERT,
            )
            .unwrap(),
            policy: RetunePolicy::PreservePitches { choices: vec![] },
        }],
    );
    let description = retuned.after.describe_note(note).unwrap();
    assert!(description.let_ring());
    assert_eq!(description.written(), Some(pitch(Step::E, 4)));
    assert_eq!(description.sounding(), Some(pitch(Step::E, 4)));
    assert_eq!(description.fingering(), Some(fingering(1, 0)));
}

#[test]
fn an_adjacent_fret_edit_already_preserves_the_chords_written_time_and_other_tone() {
    let start = passage();
    let committed = commit(
        &start,
        vec![Command::ChangeFret {
            note: note_id(1),
            fingering: fingering(1, 3),
            key: key(0),
        }],
    );
    let moved = committed.after.describe_note(note_id(1)).unwrap();
    assert_eq!(moved.event, event_id(1));
    assert_eq!(moved.position, at(1, 1, 2));
    assert_eq!(moved.end, local(3, 2));
    assert_eq!(moved.sounding(), Some(pitch(Step::G, 4)));
    assert_eq!(
        committed.after.describe_note(note_id(2)),
        start.describe_note(note_id(2)),
    );
}
