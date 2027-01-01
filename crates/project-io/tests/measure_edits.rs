#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use librecompose_project_core::{
    Action, Alteration, Clef, Command, CommandError, CommandResult, CommandService, Dynamic, Event,
    Fingering, KeySignature, LocalOffset, Measure, MeasureFormPlacement, MeasureKind,
    MeasurePosition, MeasureRef, NoteContent, NoteRef, NoteValue, OrdinaryLength, Outcome,
    PercussionNote, PercussionSoundId, PitchedNote, Playability, Project, Rational, Rejection,
    Request, Score, SessionId, SpelledPitch, Step, Tie, TimeSignature, Timeline, VoiceSlot,
    WrittenValue,
};
use librecompose_project_io::{
    Assigned, Edit, Effect, Error, Intent, Request as Durable, SaveStart, Writer,
};

use fixture::{Fixture, TempProject, at, bar, g1, g1_event, op, quarter, save, voice};

fn score_only() -> Project {
    let project = Fixture::shared(120).project;
    Project::new(
        project.id(),
        project.timeline().clone(),
        project.score().cloned(),
    )
    .unwrap()
}

fn insert() -> Command {
    let meter = TimeSignature::COMMON_TIME;
    Command::InsertMeasure {
        before: Some(bar(3)),
        length: meter.nominal_length(),
        time_signature: Some(meter),
        kind: MeasureKind::Regular,
        form: MeasureFormPlacement::InForm,
    }
}

fn next(writer: &Writer, number: u128, action: Action) -> Request {
    Request {
        project: writer.scope().project,
        session: writer.session(),
        operation: op(number),
        expected: writer.current().unwrap().revision(),
        action,
    }
}

fn edit(commands: Vec<Command>) -> Action {
    Action::Edit {
        commands,
        playability: Playability::Report,
    }
}

fn editor_request(request: &Durable) -> Request {
    let Intent::Edit(edits) = &request.intent else {
        panic!("edit envelope")
    };
    Request {
        project: request.scope.project,
        session: request.session,
        operation: request.operation,
        expected: request.expected,
        action: edit(edits.iter().cloned().map(Command::from).collect()),
    }
}

fn place(
    voice: VoiceSlot,
    measure: MeasureRef,
    offset: LocalOffset,
    notes: Vec<NoteContent>,
) -> Edit {
    Edit::PlaceEvent {
        voice,
        measure,
        offset,
        value: quarter(),
        notes,
        tremolo_bar_vibrato: None,
        pick_stroke: None,
        beat_text: None,
    }
}

#[test]
fn adopted_ties_survive_save_history_retries_and_recovery() {
    let directory = TempProject::new().unwrap();
    let project = score_only();
    let chord = project.score().unwrap().voice(voice()).unwrap().events()[2]
        .notes()
        .iter()
        .map(|note| note.content())
        .collect::<Vec<_>>();
    let put = |number, quarter| {
        place(
            voice(),
            MeasureRef::Existing(bar(number)),
            at(number, quarter).offset(),
            chord.clone(),
        )
    };
    let placed = |command| NoteRef::Placed { command, tone: 1 };
    let connect = |from, to| Edit::AddTie { from, to };
    let session = SessionId::new(1).unwrap();
    let commands = vec![put(3, 3), put(4, 0), connect(placed(0), placed(1))];
    let mut scratch = CommandService::open(project.clone(), session);
    let first = scratch
        .submit(Request {
            project: project.id(),
            session,
            operation: op(1),
            expected: project.revision(),
            action: edit(commands.into_iter().map(Command::from).collect()),
        })
        .unwrap();
    let Outcome::Edited { results, .. } = first.outcome else {
        panic!("scratch edit")
    };
    let Some(CommandResult::TieAdded { from, to }) = results.last() else {
        panic!("scratch tie")
    };
    let first_tie = Tie::new(*from, *to);
    let saved = scratch.snapshot().clone();
    let mut writer = Writer::adopt(directory.path(), &mut Some(scratch)).unwrap();
    let v1 = save(&mut writer, 2);
    assert_eq!(writer.history(), (1, 0));
    assert_eq!(writer.version(v1).unwrap().project, saved);

    let extend = writer.request(
        op(3),
        Intent::Edit(vec![
            put(4, 1),
            connect(NoteRef::Existing(*to), placed(0)),
            put(5, 0),
            put(5, 1),
            connect(placed(2), placed(3)),
        ]),
    );
    let bytes = extend.to_bytes().unwrap();
    assert_eq!(Durable::from_bytes(&bytes).unwrap(), extend);
    let action = editor_request(&extend);
    let core = writer.submit_editor(action.clone()).unwrap().unwrap();
    let Outcome::Edited { results, .. } = core.outcome else {
        panic!("durable edit")
    };
    let [
        CommandResult::EventPlaced {
            notes: tail_notes, ..
        },
        CommandResult::TieAdded { from, to },
        CommandResult::EventPlaced {
            notes: left_notes, ..
        },
        CommandResult::EventPlaced {
            notes: right_notes, ..
        },
        CommandResult::TieAdded {
            from: left,
            to: right,
        },
    ] = results.as_slice()
    else {
        panic!("three copied chords and two ties")
    };
    assert_eq!((*from, *to), (first_tie.to(), tail_notes[1]));
    assert_eq!((*left, *right), (left_notes[1], right_notes[1]));
    let second_tie = Tie::new(*from, *to);
    let copied = Tie::new(*left, *right);
    let extended = writer.current().unwrap().clone();
    assert_eq!(
        extended.score().unwrap().ties(),
        [first_tie, second_tie, copied]
    );
    let accepted = writer.lookup(&extend).unwrap().unwrap();
    assert!(matches!(&accepted.effect, Effect::Edited(_, ids) if ids.len() == 9));

    writer
        .submit_editor(next(&writer, 4, Action::Undo))
        .unwrap();
    assert_eq!(writer.current(), Some(&saved));
    let generation = writer.generation();
    assert!(writer.submit_editor(action).unwrap().is_none());
    assert_eq!(writer.submit(&extend).unwrap(), accepted);
    let mut conflict = extend.clone();
    let Intent::Edit(edits) = &mut conflict.intent else {
        unreachable!()
    };
    edits[4] = connect(
        NoteRef::Placed {
            command: 2,
            tone: 0,
        },
        NoteRef::Placed {
            command: 3,
            tone: 0,
        },
    );
    assert!(matches!(
        writer.submit(&conflict),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (1, 1));
    writer
        .submit_editor(next(&writer, 5, Action::Redo))
        .unwrap();
    assert_eq!(writer.current(), Some(&extended));
    let v2 = save(&mut writer, 6);
    let saved_extended = writer.version(v2).unwrap().project;
    let remove = writer.request(
        op(7),
        Intent::Edit(vec![Edit::RemoveTie {
            from: second_tie.from(),
            to: second_tie.to(),
        }]),
    );
    assert_eq!(
        Durable::from_bytes(&remove.to_bytes().unwrap()).unwrap(),
        remove
    );
    let removal = writer.submit(&remove).unwrap();
    assert!(matches!(removal.effect, Effect::Edited(_, ref ids) if ids.is_empty()));
    let recovered = writer.current().unwrap().clone();
    assert_eq!(recovered.score().unwrap().ties(), [first_tie, copied]);
    assert_eq!(
        recovered.identity_watermark(),
        saved_extended.identity_watermark()
    );
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current_version(), Some(v2));
    assert_eq!(writer.current(), Some(&saved_extended));
    assert_eq!(
        writer.current().unwrap().revision(),
        saved_extended.revision()
    );
    assert_eq!(
        writer.version(v1).unwrap().project.score().unwrap().ties(),
        [first_tie]
    );
    assert_eq!(
        writer
            .lookup(&Durable::from_bytes(&bytes).unwrap())
            .unwrap(),
        Some(accepted)
    );
    assert_eq!(writer.lookup(&remove).unwrap(), Some(removal));
    assert_eq!(writer.history(), (0, 0));
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &recovered);
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.current(), Some(&recovered));
    assert_eq!(writer.current().unwrap().revision(), recovered.revision());
    assert_eq!(writer.history(), (0, 0));
}

#[test]
fn invalid_tie_references_and_targets_preserve_history_and_counters() {
    let directory = TempProject::new().unwrap();
    let project = score_only();
    let guitar = project.score().unwrap().voice(voice()).unwrap();
    let first = &guitar.events()[0].notes()[0];
    let later = guitar.events()[2].notes()[0].id();
    let mut writer = Writer::create(directory.path(), project.clone(), &[]).unwrap();
    let generation = writer.generation();
    let placed = writer.request(
        op(1),
        Intent::Edit(vec![
            place(
                voice(),
                MeasureRef::Existing(bar(3)),
                at(3, 0).offset(),
                vec![first.content()],
            ),
            Edit::AddTie {
                from: NoteRef::Existing(first.id()),
                to: NoteRef::Placed {
                    command: 0,
                    tone: 1,
                },
            },
        ]),
    );
    assert!(matches!(
        writer.submit_editor(editor_request(&placed)),
        Err(Error::Invalid("placed tone reference"))
    ));
    let separated = writer.request(
        op(1),
        Intent::Edit(vec![Edit::AddTie {
            from: NoteRef::Existing(first.id()),
            to: NoteRef::Existing(later),
        }]),
    );
    assert!(matches!(
        writer.submit(&separated),
        Err(Error::Command(error))
            if matches!(*error, CommandError::Rejected { reason: Rejection::InvalidTie(_), .. })
    ));
    assert_eq!(writer.current(), Some(&project));
    assert_eq!(writer.current().unwrap().revision(), project.revision());
    assert_eq!(
        writer.current().unwrap().identity_watermark(),
        project.identity_watermark()
    );
    assert_eq!(writer.history(), (0, 0));
    assert_eq!(writer.generation(), generation);
    assert!(writer.lookup(&placed).unwrap().is_none());
    assert!(writer.lookup(&separated).unwrap().is_none());
}

#[test]
fn writer_accepts_the_same_regular_insertion_as_core() {
    let directory = TempProject::new().unwrap();
    let project = score_only();
    let mut writer = Writer::create(directory.path(), project.clone(), &[]).unwrap();
    let request = next(&writer, 1, edit(vec![insert()]));
    let mut core = CommandService::open(project, writer.session());
    assert!(matches!(
        core.submit(request.clone()).unwrap().outcome,
        Outcome::Edited { results, .. }
            if matches!(results.as_slice(), [CommandResult::MeasureInserted { .. }])
    ));

    let receipt = writer.submit_editor(request).unwrap().unwrap();
    assert!(matches!(
        receipt.outcome,
        Outcome::Edited { results, .. }
            if matches!(results.as_slice(), [CommandResult::MeasureInserted { .. }])
    ));
}

#[test]
fn placed_score_survives_history_save_reopen_and_recovery() {
    let directory = TempProject::new().unwrap();
    let original = score_only();
    let guitar = &original.score().unwrap().parts()[0].staves()[0].voices()[0];
    let captured = guitar.events()[0].notes()[0].content();
    let piano = &original.score().unwrap().parts()[1].staves()[0];
    let piano_slot = VoiceSlot::new(piano.id(), piano.voices()[0].number());
    let upper = piano.voices()[0].events();
    let piano_notes = vec![upper[1].notes()[0].content(), upper[0].notes()[1].content()];
    let mut writer = Writer::create(directory.path(), original.clone(), &[]).unwrap();
    let session = writer.session();
    let v1 = save(&mut writer, 1);
    let source_change = writer.request(op(2), fixture::fret(2));
    writer
        .submit_editor(editor_request(&source_change))
        .unwrap();
    let before = writer.current().unwrap().clone();
    assert_eq!(before.describe_note(g1()).unwrap().midi(), Some(66));
    let insertion = Edit::try_from(&insert()).unwrap();
    let mut batch = vec![
        insertion.clone(),
        place(
            voice(),
            MeasureRef::Inserted(0),
            at(1, 0).offset(),
            vec![captured],
        ),
    ];
    for quarter in 1..4 {
        batch.push(place(
            voice(),
            MeasureRef::Inserted(0),
            at(1, quarter).offset(),
            vec![],
        ));
    }
    batch.extend([
        insertion,
        place(
            piano_slot,
            MeasureRef::Inserted(5),
            at(1, 0).offset(),
            piano_notes.clone(),
        ),
    ]);
    let durable = writer.request(op(3), Intent::Edit(batch));
    let bytes = durable.to_bytes().unwrap();
    assert_eq!(Durable::from_bytes(&bytes).unwrap(), durable);
    let request = editor_request(&durable);
    let core = writer.submit_editor(request.clone()).unwrap().unwrap();
    assert_eq!(core.revision.get(), before.revision().get() + 1);
    let Outcome::Edited {
        results,
        transaction,
        ..
    } = core.outcome
    else {
        panic!("one new transaction")
    };
    let [
        CommandResult::MeasureInserted { measure: a },
        CommandResult::EventPlaced {
            event: guitar_event,
            notes: guitar_notes,
        },
        CommandResult::EventPlaced {
            event: rest1,
            notes: rest1_notes,
        },
        CommandResult::EventPlaced {
            event: rest2,
            notes: rest2_notes,
        },
        CommandResult::EventPlaced {
            event: rest3,
            notes: rest3_notes,
        },
        CommandResult::MeasureInserted { measure: b },
        CommandResult::EventPlaced {
            event: piano_event,
            notes: assigned_piano,
        },
    ] = results.as_slice()
    else {
        panic!("ordered insertion and placement results: {results:?}")
    };
    let [copied] = guitar_notes.as_slice() else {
        panic!("one copied guitar note")
    };
    let [first, second] = assigned_piano.as_slice() else {
        panic!("two copied piano notes")
    };
    assert!(rest1_notes.is_empty() && rest2_notes.is_empty() && rest3_notes.is_empty());
    let persisted = writer.lookup(&durable).unwrap().unwrap();
    assert!(matches!(
        &persisted.effect,
        Effect::Edited(t, assigned)
            if t.id == transaction && t.session == session && assigned == &[
                Assigned::Measure(*a),
                Assigned::PlacedEvent(*guitar_event),
                Assigned::PlacedTone(*guitar_event, *copied),
                Assigned::PlacedEvent(*rest1),
                Assigned::PlacedEvent(*rest2),
                Assigned::PlacedEvent(*rest3),
                Assigned::Measure(*b),
                Assigned::PlacedEvent(*piano_event),
                Assigned::PlacedTone(*piano_event, *first),
                Assigned::PlacedTone(*piano_event, *second),
            ]
    ));
    let inserted = writer.current().unwrap().clone();
    let order: Vec<_> = inserted.timeline().form().collect();
    assert_eq!(
        order,
        [
            bar(1),
            bar(2),
            *a,
            *b,
            bar(3),
            bar(4),
            bar(5),
            bar(6),
            bar(7),
            bar(8)
        ]
    );
    let source = inserted.describe_note(g1()).unwrap();
    let copy = inserted.describe_note(*copied).unwrap();
    assert_eq!(source.event, g1_event());
    assert_ne!(copy.event, source.event);
    assert_ne!(copy.note, source.note);
    assert_eq!(copy.position, MeasurePosition::new(*a, at(1, 0).offset()));
    assert_eq!(
        copy.written(),
        Some(SpelledPitch::new(Step::E, Alteration::Natural, 5).unwrap())
    );
    assert_eq!(
        copy.sounding(),
        Some(SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap())
    );
    assert_eq!(copy.midi(), Some(64));
    assert_eq!(copy.fingering().map(Fingering::fret).unwrap().get(), 0);
    assert_eq!(copy.fingering().map(Fingering::string).unwrap().get(), 1);
    assert_eq!(source.midi(), Some(66));
    let staff = &inserted.score().unwrap().parts()[0].staves()[0];
    let rests: Vec<_> = staff.voices()[0]
        .events()
        .iter()
        .filter(|event| event.position().measure() == *a && event.is_rest())
        .map(Event::id)
        .collect();
    assert_eq!(rests, [*rest1, *rest2, *rest3]);
    let events = inserted.score().unwrap().parts()[1].staves()[0].voices()[0].events();
    let placed_piano = events
        .iter()
        .find(|event| event.id() == *piano_event)
        .unwrap();
    assert_eq!(
        placed_piano
            .notes()
            .iter()
            .map(|note| note.content())
            .collect::<Vec<_>>(),
        piano_notes
    );

    let generation = writer.generation();
    assert!(writer.submit_editor(request.clone()).unwrap().is_none());
    let mut changed = durable.clone();
    let Intent::Edit(edits) = &mut changed.intent else {
        unreachable!()
    };
    let Edit::PlaceEvent { offset, .. } = &mut edits[1] else {
        unreachable!()
    };
    *offset = at(1, 1).offset();
    assert!(matches!(
        writer.submit_editor(editor_request(&changed)),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.generation(), generation);
    writer
        .submit_editor(next(&writer, 4, Action::Undo))
        .unwrap();
    assert_eq!(writer.current(), Some(&before));
    assert_eq!(writer.history(), (1, 1));
    writer
        .submit_editor(next(&writer, 5, Action::Redo))
        .unwrap();
    assert_eq!(writer.current(), Some(&inserted));
    assert_eq!(writer.history(), (2, 0));
    let v2 = save(&mut writer, 6);
    assert_ne!(v1, v2);
    assert_eq!(writer.history(), (2, 0));
    let saved = writer.version(v2).unwrap().project;
    let deletion = writer.request(
        op(7),
        Intent::Edit(vec![Edit::DeleteMeasure { measure: *a }]),
    );
    let core = writer
        .submit_editor(editor_request(&deletion))
        .unwrap()
        .unwrap();
    assert!(matches!(core.outcome, Outcome::Edited { results, .. }
        if results == [CommandResult::MeasureDeleted { measure: *a }]));
    assert!(writer.current().unwrap().describe_note(*copied).is_none());
    assert_eq!(
        writer.current().unwrap().describe_note(g1()).unwrap().event,
        g1_event()
    );
    writer
        .submit_editor(next(&writer, 8, Action::Undo))
        .unwrap();
    assert_eq!(writer.current(), Some(&saved));
    writer
        .submit_editor(next(&writer, 9, Action::Redo))
        .unwrap();
    let removed = writer.current().unwrap().clone();
    let removed_receipt = writer.lookup(&deletion).unwrap().unwrap();
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert_ne!(writer.session(), session);
    assert_eq!(writer.history(), (0, 0));
    assert_eq!(writer.current_version(), Some(v2));
    assert_eq!(writer.current(), Some(&saved));
    assert_eq!(writer.current().unwrap().revision(), saved.revision());
    assert_eq!(
        writer.current().unwrap().identity_watermark(),
        inserted.identity_watermark()
    );
    assert_eq!(writer.version(v1).unwrap().project, original);
    let exact = Durable::from_bytes(&bytes).unwrap();
    assert_eq!(writer.lookup(&exact).unwrap(), Some(persisted));
    assert_eq!(writer.lookup(&deletion).unwrap(), Some(removed_receipt));
    let generation = writer.generation();
    assert!(writer.submit_editor(request).unwrap().is_none());
    assert!(matches!(
        writer.lookup(&changed),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.generation(), generation);
    let offer = writer.recovery_offer().unwrap();
    assert_eq!(writer.recovery_snapshot(&offer).unwrap(), &removed);
    writer.accept_recovery(&offer).unwrap();
    assert_eq!(writer.current(), Some(&removed));
    assert_eq!(writer.current().unwrap().revision(), removed.revision());
    assert_eq!(writer.history(), (0, 0));
}

#[test]
fn rejected_placement_batch_retires_the_first_event_and_keeps_music_and_history() {
    let directory = TempProject::new().unwrap();
    let project = score_only();
    let mut writer = Writer::create(directory.path(), project.clone(), &[]).unwrap();
    save(&mut writer, 1);
    let before = writer.current().unwrap().clone();
    let known_empty = place(
        voice(),
        MeasureRef::Existing(bar(3)),
        at(3, 0).offset(),
        vec![],
    );
    let occupied = place(
        voice(),
        MeasureRef::Existing(bar(1)),
        at(1, 0).offset(),
        vec![],
    );
    let durable = writer.request(op(2), Intent::Edit(vec![known_empty.clone(), occupied]));
    let generation = writer.generation();
    assert!(matches!(
        writer.submit_editor(editor_request(&durable)),
        Err(Error::Command(error))
            if matches!(*error, CommandError::Rejected { command: 1, reason: Rejection::Overlap { .. } })
    ));
    let after = writer.current().unwrap();
    let retired = after.identity_watermark();
    assert!(retired > before.identity_watermark());
    assert_eq!(after, &before);
    assert_eq!(after.revision(), before.revision());
    assert_eq!(writer.generation(), generation + 1);
    assert_eq!(writer.history(), (0, 0));
    assert!(writer.lookup(&durable).unwrap().is_none());
    drop(writer);

    let mut writer = Writer::open(directory.path()).unwrap();
    assert!(writer.recovery_offer().is_none());
    assert_eq!(writer.current().unwrap().identity_watermark(), retired);
    let corrected = writer.request(op(3), Intent::Edit(vec![known_empty]));
    let receipt = writer
        .submit_editor(editor_request(&corrected))
        .unwrap()
        .unwrap();
    assert!(matches!(receipt.outcome, Outcome::Edited { results, .. }
        if matches!(results.as_slice(), [CommandResult::EventPlaced { event, notes }]
            if event.to_bytes() > retired && notes.is_empty())));
}

#[test]
fn deletion_and_staff_context_are_one_durable_transaction() {
    let directory = TempProject::new().unwrap();
    let fixture = score_only();
    let guitar = fixture.score().unwrap().parts()[0].clone();
    let tone = guitar.staves()[0].voices()[0].events()[0].notes()[0].content();
    let project = Project::new(
        fixture.id(),
        fixture.timeline().clone(),
        Some(Score::new([guitar]).unwrap()),
    )
    .unwrap();
    let mut writer = Writer::create(directory.path(), project, &[]).unwrap();
    let slot = voice();
    let staff = slot.staff();
    let scoped_voice = Some(slot.voice());
    let seed_context = writer.request(
        op(1),
        Intent::Edit(vec![
            Edit::SetDynamic {
                staff,
                position: at(1, 0),
                voice: None,
                dynamic: Dynamic::P,
            },
            Edit::SetDynamic {
                staff,
                position: at(1, 0),
                voice: scoped_voice,
                dynamic: Dynamic::F,
            },
            Edit::SetDynamic {
                staff,
                position: at(2, 0),
                voice: None,
                dynamic: Dynamic::Pp,
            },
            place(
                slot,
                MeasureRef::Existing(bar(2)),
                at(2, 0).offset(),
                vec![tone],
            ),
        ]),
    );
    let seeded = writer
        .submit_editor(editor_request(&seed_context))
        .unwrap()
        .unwrap();
    let Outcome::Edited { results, .. } = seeded.outcome else {
        panic!("seeded markings")
    };
    let Some(CommandResult::EventPlaced { event, notes }) = results.last() else {
        panic!("surviving note")
    };
    let [note] = notes.as_slice() else {
        panic!("one surviving note")
    };
    let v1 = save(&mut writer, 2);
    let before = writer.current().unwrap().clone();
    let generation = writer.generation();
    let first = Edit::DeleteMeasure { measure: bar(1) };
    let invalid = writer.request(
        op(3),
        Intent::Edit(vec![
            first.clone(),
            Edit::SetClef {
                staff,
                position: at(1, 0),
                clef: Clef::Treble,
            },
        ]),
    );
    assert!(matches!(
        writer.submit_editor(editor_request(&invalid)),
        Err(Error::Command(error))
            if matches!(*error, CommandError::Rejected { command: 1, reason: Rejection::UnknownMeasure(id) } if id == bar(1))
    ));
    assert_eq!(writer.current(), Some(&before));
    assert_eq!(writer.history(), (1, 0));
    assert_eq!(writer.generation(), generation);

    let written_key = KeySignature::new(1).unwrap();
    let transfer = writer.request(
        op(3),
        Intent::Edit(vec![
            first,
            Edit::SetClef {
                staff,
                position: at(2, 0),
                clef: Clef::TrebleOctaveDown,
            },
            Edit::SetWrittenKey {
                staff,
                measure: bar(2),
                key: written_key,
            },
            Edit::SetDynamic {
                staff,
                position: at(2, 0),
                voice: scoped_voice,
                dynamic: Dynamic::F,
            },
        ]),
    );
    let bytes = transfer.to_bytes().unwrap();
    assert_eq!(Durable::from_bytes(&bytes).unwrap(), transfer);
    let editor = editor_request(&transfer);
    let core = writer.submit_editor(editor.clone()).unwrap().unwrap();
    let receipt = writer.lookup(&transfer).unwrap().unwrap();
    assert!(matches!(&receipt.effect, Effect::Edited(_, assigned) if assigned.is_empty()));
    assert_eq!(core.revision.get(), before.revision().get() + 1);
    let after = writer.current().unwrap().clone();
    assert_eq!(after.identity_watermark(), before.identity_watermark());
    assert_eq!(after.timeline().measures()[0].id(), bar(2));
    assert_eq!(after.clef_at(staff, at(2, 0)), Some(Clef::TrebleOctaveDown));
    assert_eq!(after.written_key_at(staff, bar(2)), Some(written_key));
    assert_eq!(after.dynamic_at(slot, at(2, 0)), Some(Dynamic::F));
    let dynamics = after.score().unwrap().parts()[0].staves()[0].dynamics();
    assert!(dynamics.iter().any(|mark| mark.position() == at(2, 0)
        && mark.voice_scope().is_none()
        && mark.dynamic() == Dynamic::Pp));
    let surviving = after.describe_note(*note).unwrap();
    assert_eq!(surviving.event, *event);
    assert_eq!(surviving.midi(), Some(64));
    assert_eq!(
        surviving.written(),
        before.describe_note(*note).unwrap().written()
    );
    let generation = writer.generation();
    assert!(writer.submit_editor(editor.clone()).unwrap().is_none());
    assert!(matches!(
        writer.submit_editor(editor_request(&invalid)),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (2, 0));
    writer
        .submit_editor(next(&writer, 4, Action::Undo))
        .unwrap();
    assert_eq!(writer.current(), Some(&before));
    writer
        .submit_editor(next(&writer, 5, Action::Redo))
        .unwrap();
    assert_eq!(writer.current(), Some(&after));
    let v2 = save(&mut writer, 6);
    let final_revision = writer.current().unwrap().revision();
    writer.close_clean().unwrap();

    let mut writer = Writer::open(directory.path()).unwrap();
    assert!(writer.recovery_offer().is_none());
    assert_eq!(writer.history(), (0, 0));
    assert_eq!(writer.current_version(), Some(v2));
    assert_eq!(writer.current(), Some(&after));
    assert_eq!(writer.current().unwrap().revision(), final_revision);
    assert_eq!(writer.version(v1).unwrap().project, before);
    assert_eq!(
        writer
            .lookup(&Durable::from_bytes(&bytes).unwrap())
            .unwrap(),
        Some(receipt)
    );
    assert!(writer.submit_editor(editor).unwrap().is_none());
}

#[test]
fn malformed_measure_edits_keep_the_existing_save_capture_and_music() {
    let directory = TempProject::new().unwrap();
    let mut writer = Writer::create(directory.path(), score_only(), &[]).unwrap();
    let before = writer.current().unwrap().clone();
    let save_request = writer.save_request(op(1)).unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&save_request).unwrap() else {
        panic!("save capture")
    };
    let generation = writer.generation();
    let rest = |index| {
        place(
            voice(),
            MeasureRef::Inserted(index),
            at(1, 0).offset(),
            vec![],
        )
        .into()
    };
    for batch in [
        vec![rest(0), insert()],
        vec![insert(), rest(usize::MAX)],
        vec![insert(), rest(0), rest(1)],
    ] {
        assert!(matches!(
            writer.submit_editor(next(&writer, 2, edit(batch))),
            Err(Error::Invalid("inserted measure reference"))
        ));
    }

    let meter = TimeSignature::COMMON_TIME;
    let regular = meter.nominal_length();
    let half = OrdinaryLength::new(Rational::new(2, 1).unwrap()).unwrap();
    for (length, time_signature, kind, form) in [
        (
            half,
            Some(meter),
            MeasureKind::Regular,
            MeasureFormPlacement::InForm,
        ),
        (
            half,
            Some(meter),
            MeasureKind::Pickup,
            MeasureFormPlacement::InForm,
        ),
        (
            regular,
            None,
            MeasureKind::Regular,
            MeasureFormPlacement::InForm,
        ),
        (
            regular,
            Some(meter),
            MeasureKind::Regular,
            MeasureFormPlacement::GridOnly,
        ),
    ] {
        let command = Command::InsertMeasure {
            before: None,
            length,
            time_signature,
            kind,
            form,
        };
        assert!(matches!(
            writer.submit_editor(next(&writer, 2, edit(vec![command]))),
            Err(Error::Unsupported("editor command"))
        ));
    }
    let percussion =
        NoteContent::Percussion(PercussionNote::new(PercussionSoundId::new(1).unwrap()));
    let unpitched = place(
        voice(),
        MeasureRef::Existing(bar(3)),
        at(3, 0).offset(),
        vec![percussion],
    );
    assert!(matches!(
        writer.submit_editor(next(&writer, 2, edit(vec![unpitched.into()]))),
        Err(Error::Unsupported("unpitched notes"))
    ));
    assert_eq!(writer.current(), Some(&before));
    assert_eq!(
        writer.current().unwrap().identity_watermark(),
        before.identity_watermark()
    );
    assert_eq!(writer.current().unwrap().revision(), before.revision());
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (0, 0));
    assert!(matches!(
        writer.finish_save(&ticket).unwrap().effect,
        Effect::Saved(_)
    ));
}

#[test]
fn the_only_measure_cannot_be_deleted_even_if_empty() {
    let directory = TempProject::new().unwrap();
    let id = bar(1);
    let empty =
        Timeline::new([Measure::with_time_signature(id, TimeSignature::COMMON_TIME)]).unwrap();
    let original = Project::new(score_only().id(), empty, None).unwrap();
    let mut writer = Writer::create(directory.path(), original.clone(), &[]).unwrap();
    save(&mut writer, 1);
    let generation = writer.generation();
    let delete = writer.request(
        op(2),
        Intent::Edit(vec![Edit::DeleteMeasure { measure: id }]),
    );
    assert!(matches!(
        writer.submit_editor(editor_request(&delete)),
        Err(Error::Command(error))
            if matches!(*error, CommandError::Rejected { command: 0, reason: Rejection::LastMeasure(measure) } if measure == id)
    ));
    assert!(writer.lookup(&delete).unwrap().is_none());
    assert_eq!(writer.current(), Some(&original));
    assert_eq!(writer.current().unwrap().revision(), original.revision());
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), (0, 0));
}

#[test]
fn budget_refusal_precedes_publication_and_the_maximum_batch_recovers() {
    let directory = TempProject::new().unwrap();
    let project = score_only();
    let piano = &project.score().unwrap().parts()[1].staves()[0];
    let slot = VoiceSlot::new(piano.id(), piano.voices()[0].number());
    let chord: Vec<_> = (3..)
        .flat_map(|octave| {
            [
                Step::C,
                Step::D,
                Step::E,
                Step::F,
                Step::G,
                Step::A,
                Step::B,
            ]
            .map(|step| (step, octave))
        })
        .take(16)
        .map(|(step, octave)| {
            NoteContent::Pitched(PitchedNote::new(
                SpelledPitch::new(step, Alteration::Natural, octave).unwrap(),
            ))
        })
        .collect();
    let mut writer = Writer::create(directory.path(), project.clone(), &[]).unwrap();
    save(&mut writer, 1);
    let generation = writer.generation();
    // Sixty chords issue 1,020 IDs. Four more events reach the exact 1,024 limit.
    let maximum: Vec<Edit> = (0..64)
        .map(|event| Edit::PlaceEvent {
            voice: slot,
            measure: MeasureRef::Existing(bar(3 + event / 16)),
            offset: LocalOffset::new(Rational::new((event % 16).try_into().unwrap(), 4).unwrap())
                .unwrap(),
            value: WrittenValue::new(NoteValue::Sixteenth, 0).unwrap(),
            notes: if event < 60 { chord.clone() } else { vec![] },
            tremolo_bar_vibrato: None,
            pick_stroke: None,
            beat_text: None,
        })
        .collect();
    let mut over = maximum.clone();
    over.push(place(
        slot,
        MeasureRef::Existing(bar(7)),
        at(7, 0).offset(),
        vec![],
    ));
    let oversized_ids = writer.request(op(2), Intent::Edit(over));
    assert!(matches!(
        oversized_ids.to_bytes(),
        Err(Error::Limit("edit assigned identities"))
    ));
    assert!(matches!(
        writer.submit_editor(editor_request(&oversized_ids)),
        Err(Error::Limit("edit assigned identities"))
    ));
    let mut over = chord;
    over.push(over[0]);
    let oversized_chord = writer.request(
        op(2),
        Intent::Edit(vec![place(
            slot,
            MeasureRef::Existing(bar(7)),
            at(7, 0).offset(),
            over,
        )]),
    );
    assert!(matches!(
        oversized_chord.to_bytes(),
        Err(Error::Limit("placed chord tones"))
    ));
    assert!(matches!(
        writer.submit_editor(editor_request(&oversized_chord)),
        Err(Error::Limit("placed chord tones"))
    ));
    let request = writer.request(op(2), Intent::Edit(maximum));
    let bytes = request.to_bytes().unwrap();
    let mut oversized_wire = bytes.clone();
    oversized_wire.resize(128 * 1024 + 1, b' ');
    assert!(matches!(
        Durable::from_bytes(&oversized_wire),
        Err(Error::Limit("operation envelope bytes"))
    ));
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.current(), Some(&project));
    assert_eq!(
        writer.current().unwrap().identity_watermark(),
        project.identity_watermark()
    );
    assert_eq!(writer.current().unwrap().revision(), project.revision());
    assert_eq!(writer.history(), (0, 0));
    assert!(writer.lookup(&request).unwrap().is_none());

    let editor = editor_request(&request);
    assert!(writer.submit_editor(editor.clone()).unwrap().is_some());
    let accepted = writer.lookup(&request).unwrap().unwrap();
    assert!(matches!(&accepted.effect, Effect::Edited(_, ids) if ids.len() == 1_024));
    drop(writer);
    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(
        writer
            .lookup(&Durable::from_bytes(&bytes).unwrap())
            .unwrap(),
        Some(accepted)
    );
    assert!(writer.submit_editor(editor).unwrap().is_none());
    assert!(writer.recovery_offer().is_some());
    assert_eq!(writer.history(), (0, 0));
}

#[test]
fn opening_insertion_round_trips_marks_and_its_latest_durable_receipt() {
    let directory = TempProject::new().unwrap();
    let fixture = score_only();
    let opening_profile = Project::new(
        fixture.id(),
        fixture
            .timeline()
            .clone()
            .with_tempo(librecompose_project_core::TempoMap::default()),
        fixture.score().cloned(),
    )
    .unwrap();
    let mut writer = Writer::create(directory.path(), opening_profile, &[]).unwrap();
    let left = writer.current().unwrap().score().unwrap().parts()[1].staves()[1].id();
    let position = at(1, 0);
    let staff_and_voice = |voice, dynamic| Command::SetDynamic {
        staff: left,
        position,
        voice,
        dynamic,
    };
    let solo = librecompose_project_core::VoiceNumber::new(1).unwrap();
    let key = KeySignature::new(-2).unwrap();
    let set = next(
        &writer,
        1,
        edit(vec![
            Command::SetClef {
                staff: left,
                position,
                clef: Clef::Bass,
            },
            Command::SetWrittenKey {
                staff: left,
                measure: bar(1),
                key,
            },
            staff_and_voice(None, Dynamic::P),
            staff_and_voice(Some(solo), Dynamic::F),
            Command::SetDynamic {
                staff: left,
                position: at(1, 1),
                voice: Some(solo),
                dynamic: Dynamic::Mf,
            },
        ]),
    );
    writer.submit_editor(set).unwrap().unwrap();
    let v1 = save(&mut writer, 2);
    let before = writer.current().unwrap().clone();
    let meter = TimeSignature::COMMON_TIME;
    let ordinary = writer.request(
        op(3),
        Intent::Edit(vec![Edit::InsertMeasure {
            before: Some(bar(1)),
            meter,
        }]),
    );
    let durable = writer.request(
        op(3),
        Intent::Edit(vec![
            Edit::InsertOpeningMeasure {
                before: bar(1),
                meter,
            },
            place(
                VoiceSlot::new(left, solo),
                MeasureRef::Inserted(0),
                LocalOffset::ZERO,
                vec![],
            ),
        ]),
    );
    let bytes = durable.to_bytes().unwrap();
    let wire = std::str::from_utf8(&bytes).unwrap();
    assert!(
        wire.contains(r#"{"insert_opening_measure":["00800000000000000000000000000001",[4,4]]}"#),
        "{wire}"
    );
    assert!(
        std::str::from_utf8(&ordinary.to_bytes().unwrap())
            .unwrap()
            .contains(r#"{"insert_measure":["00800000000000000000000000000001",[4,4]]}"#)
    );
    assert_eq!(Durable::from_bytes(&bytes).unwrap(), durable);
    let request = editor_request(&durable);
    let inserted = writer.submit_editor(request.clone()).unwrap().unwrap();
    let receipt = writer.lookup(&durable).unwrap().unwrap();
    let Effect::Edited(_, assigned) = &receipt.effect else {
        panic!("{receipt:?}")
    };
    let [Assigned::Measure(new), Assigned::PlacedEvent(_)] = assigned.as_slice() else {
        panic!("{assigned:?}")
    };
    let new = *new;
    let check = |project: &Project| {
        assert_eq!(project.timeline().measures()[0].id(), new);
        assert_eq!(project.timeline().measures()[1].id(), bar(1));
        assert_eq!(project.written_key_at(left, new), Some(key));
        let target = MeasurePosition::new(new, LocalOffset::ZERO);
        assert_eq!(project.clef_at(left, target), Some(Clef::Bass));
        let lane = &project.score().unwrap().parts()[1].staves()[1];
        assert_eq!(
            lane.dynamics()
                .iter()
                .filter(|mark| mark.position().measure() == new)
                .map(|mark| (mark.position().offset(), mark.voice_scope(), mark.dynamic()))
                .collect::<Vec<_>>(),
            [
                (LocalOffset::ZERO, None, Dynamic::P),
                (LocalOffset::ZERO, Some(solo), Dynamic::F)
            ]
        );
        assert_eq!(
            project.dynamic_at(VoiceSlot::new(left, solo), at(1, 1)),
            Some(Dynamic::Mf)
        );
        assert_eq!(project.describe_note(g1()).unwrap().event, g1_event());
    };
    check(writer.current().unwrap());
    assert_eq!(writer.submit_editor(request.clone()).unwrap(), None);
    assert!(matches!(
        writer.submit_editor(editor_request(&ordinary)),
        Err(Error::OperationConflict)
    ));
    assert_eq!(writer.current().unwrap().revision(), inserted.revision);

    // Reopen while this exact operation is still the latest work receipt.
    drop(writer);
    let mut writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.lookup(&durable).unwrap(), Some(receipt));
    assert!(writer.submit_editor(request).unwrap().is_none());
    let offer = writer.recovery_offer().unwrap();
    check(writer.recovery_snapshot(&offer).unwrap());
    writer.accept_recovery(&offer).unwrap();
    check(writer.current().unwrap());
    let v2 = save(&mut writer, 5);
    assert_ne!(v1, v2);
    assert_eq!(writer.version(v1).unwrap().project, before);
    drop(writer);
    let writer = Writer::open(directory.path()).unwrap();
    check(writer.current().unwrap());
}

#[test]
fn undo_truncation_survives_adoption_save_and_restore_until_a_fresh_open() {
    let directory = TempProject::new().unwrap();
    let mut editor = Some(CommandService::open(
        score_only(),
        SessionId::new(47).unwrap(),
    ));
    let service = editor.as_mut().unwrap();
    for step in 1..=65 {
        let Intent::Edit(edits) = fixture::fret(2 + ((step - 1) % 2) as u8) else {
            unreachable!()
        };
        service
            .submit(Request {
                project: service.snapshot().id(),
                session: service.session(),
                operation: op(step),
                expected: service.revision(),
                action: edit(edits.into_iter().map(Command::from).collect()),
            })
            .unwrap();
    }
    assert!(service.undo_history_truncated());
    let mut writer = Writer::adopt(directory.path(), &mut editor).unwrap();
    assert!(editor.is_none());
    assert!(writer.undo_history_truncated());
    assert_eq!(writer.history(), (64, 0));
    let original = writer.current().unwrap().clone();
    let first = save(&mut writer, 66);
    assert_eq!(writer.history(), (64, 0));
    assert!(writer.undo_history_truncated());
    let edited = writer.request(op(67), fixture::fret(4));
    writer.submit(&edited).unwrap();
    let changed = writer.current().unwrap().clone();
    let second = save(&mut writer, 68);
    assert_ne!(first, second);
    let restore = writer.request(op(69), Intent::Restore(first));
    writer.submit(&restore).unwrap();
    assert_eq!(writer.current(), Some(&original));
    assert!(writer.undo_history_truncated());
    writer
        .submit_editor(next(&writer, 70, Action::Undo))
        .unwrap();
    assert_eq!(writer.current(), Some(&changed));
    assert_eq!(writer.history(), (63, 1));
    drop(writer);
    let writer = Writer::open(directory.path()).unwrap();
    assert_eq!(writer.current(), Some(&changed));
    assert_eq!(writer.history(), (0, 0));
    assert!(!writer.undo_history_truncated());
    assert_eq!(writer.version(first).unwrap().project, original);
    assert_eq!(writer.version(second).unwrap().project, changed);
    assert!(writer.lookup(&edited).unwrap().is_some());
}
