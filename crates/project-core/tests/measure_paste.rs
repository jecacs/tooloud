//! Captured notation through the trusted command service and session history.

use librecompose_project_core::*;

fn bar(number: u128) -> MeasureId {
    MeasureId::new(number).unwrap()
}

fn voice() -> VoiceSlot {
    VoiceSlot::new(StaffId::new(3).unwrap(), VoiceNumber::new(1).unwrap())
}

fn offset(numerator: i64, denominator: u64) -> LocalOffset {
    LocalOffset::new(Rational::new(numerator, denominator).unwrap()).unwrap()
}

fn pitch(step: Step, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, Alteration::Natural, octave).unwrap()
}

fn fingering(string: u8, fret: u8) -> Fingering {
    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret))
}

fn quarter() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

fn four_four() -> TimeSignature {
    TimeSignature::new(4, 4).unwrap()
}

fn guitar() -> InstrumentAssignment {
    InstrumentAssignment::standard_guitar(Capo::NONE).unwrap()
}

fn e_open() -> NoteContent {
    NoteContent::Fretted(
        FrettedNote::new(pitch(Step::E, 4), fingering(1, 0))
            .with_written_override(pitch(Step::E, 5)),
    )
}

fn project(instrument: InstrumentAssignment, events: impl IntoIterator<Item = Event>) -> Project {
    let measures = [1, 2].map(|id| Measure::with_time_signature(bar(id), four_four()));
    project_with_grid(instrument, events, measures)
}

fn project_with_grid(
    instrument: InstrumentAssignment,
    events: impl IntoIterator<Item = Event>,
    measures: impl IntoIterator<Item = Measure>,
) -> Project {
    let source_voice = Voice::new(voice().voice(), events).unwrap();
    let staff = Staff::new(voice().staff(), [source_voice]).unwrap();
    let part = Part::new(PartId::new(4).unwrap(), instrument, [staff]).unwrap();
    Project::new(
        ProjectId::new(1).unwrap(),
        Timeline::new(measures).unwrap(),
        Some(Score::new([part]).unwrap()),
    )
    .unwrap()
}

fn service(project: Project) -> CommandService {
    CommandService::open(project, SessionId::new(1).unwrap())
}

fn edit(commands: impl IntoIterator<Item = Command>, playability: Playability) -> Action {
    Action::Edit {
        commands: commands.into_iter().collect(),
        playability,
    }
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

fn submit(service: &mut CommandService, id: u128, action: Action) -> Result<Receipt, CommandError> {
    service.submit(request(service, id, action))
}

fn insert(before: Option<MeasureId>) -> Command {
    Command::InsertMeasure {
        before,
        length: OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap(),
        time_signature: Some(four_four()),
        kind: MeasureKind::Regular,
        form: MeasureFormPlacement::InForm,
    }
}

fn place(
    measure: MeasureRef,
    offset: LocalOffset,
    value: WrittenValue,
    notes: Vec<NoteContent>,
) -> Command {
    Command::PlaceEvent {
        voice: voice(),
        measure,
        offset,
        value,
        notes,
        tremolo_bar_vibrato: None,
        pick_stroke: None,
        beat_text: None,
    }
}

fn rest(measure: MeasureRef, at: i64) -> Command {
    place(measure, offset(at, 1), quarter(), vec![])
}

fn results(receipt: &Receipt) -> &[CommandResult] {
    let Outcome::Edited { results, .. } = &receipt.outcome else {
        panic!("expected an edit, got {receipt:?}");
    };
    results
}

fn events(project: &Project) -> &[Event] {
    project.score().unwrap().voice(voice()).unwrap().events()
}

#[test]
fn placed_references_tie_specific_chord_tones_across_bars() {
    let b_open = NoteContent::Fretted(FrettedNote::new(pitch(Step::B, 3), fingering(2, 0)));
    let first = place(
        MeasureRef::Existing(bar(1)),
        offset(3, 1),
        quarter(),
        vec![e_open(), b_open],
    );
    let second = place(
        MeasureRef::Existing(bar(2)),
        LocalOffset::ZERO,
        quarter(),
        vec![b_open, e_open()],
    );
    let connect = Command::AddTie {
        from: NoteRef::Placed {
            command: 0,
            tone: 1,
        },
        to: NoteRef::Placed {
            command: 1,
            tone: 0,
        },
    };
    let mut service = service(project(guitar(), []));
    let request = request(
        &service,
        1,
        edit([first, second, connect], Playability::Report),
    );
    let receipt = service.submit(request.clone()).unwrap();
    let [
        CommandResult::EventPlaced { notes: source, .. },
        CommandResult::EventPlaced {
            notes: destination, ..
        },
        tie,
    ] = results(&receipt)
    else {
        panic!("two chords and one tie")
    };
    let (from, to) = (source[1], destination[0]);
    assert_eq!(*tie, CommandResult::TieAdded { from, to });
    assert_eq!(
        service.snapshot().score().unwrap().ties(),
        [Tie::new(from, to)]
    );
    for note in [from, to] {
        let tone = service.snapshot().describe_note(note).unwrap();
        assert_eq!(tone.midi(), Some(59));
    }

    submit(&mut service, 2, Action::Undo).unwrap();
    assert!(service.snapshot().score().unwrap().ties().is_empty());
    assert_eq!(service.submit(request).unwrap(), receipt);
    assert!(events(service.snapshot()).is_empty());
    submit(&mut service, 3, Action::Redo).unwrap();
    assert_eq!(
        service.snapshot().score().unwrap().ties(),
        [Tie::new(from, to)]
    );
}

#[test]
fn placed_references_require_an_earlier_placement_and_a_real_tone() {
    let measure = MeasureRef::Existing(bar(1));
    let initial = project(guitar(), []);
    let note = place(measure, LocalOffset::ZERO, quarter(), vec![e_open()]);
    let inserted = Command::InsertNote {
        voice: voice(),
        position: MeasurePosition::new(bar(1), LocalOffset::ZERO),
        value: quarter(),
        input: NoteInput::Fret {
            fingering: fingering(1, 0),
            key: KeySignature::new(0).unwrap(),
        },
    };
    let target = NoteRef::Existing(NoteId::new(7).unwrap());
    for (prior, command, tone) in [
        (vec![inserted], 0, 0),
        (vec![rest(measure, 0)], 0, 0),
        (vec![note.clone()], 0, 1),
        (vec![note.clone()], 1, 0),
        (vec![], 1, 0),
        (vec![], usize::MAX, usize::MAX),
    ] {
        let index = prior.len();
        let mut batch = prior;
        batch.push(Command::AddTie {
            from: NoteRef::Placed { command, tone },
            to: target,
        });
        if index == 0 {
            batch.push(note.clone());
        }
        let mut service = service(initial.clone());
        assert_eq!(
            submit(&mut service, 1, edit(batch, Playability::Report)),
            Err(rejected(index, Rejection::NotPlacedNote { command, tone })),
        );
        assert!(events(service.snapshot()).is_empty());
        assert_eq!(service.revision(), Revision::INITIAL);
        assert_eq!(service.undo_stack().len(), 0);
    }

    let mut service = service(initial);
    let formerly_invalid = Command::AddTie {
        from: NoteRef::Inserted(0),
        to: target,
    };
    assert_eq!(
        submit(
            &mut service,
            1,
            edit([note, formerly_invalid], Playability::Report)
        ),
        Err(rejected(1, Rejection::NotInsertedNote(0))),
    );
}

#[test]
fn append_a_chord_and_a_rest_in_one_history_step() {
    let original = Event::new(
        EventId::new(5).unwrap(),
        MeasurePosition::new(bar(1), LocalOffset::ZERO),
        quarter(),
        Note::new(NoteId::new(6).unwrap(), e_open()),
    )
    .unwrap();
    let mut service = service(project(guitar(), [original.clone()]));
    let chord = [
        e_open(),
        NoteContent::Fretted(FrettedNote::new(pitch(Step::B, 3), fingering(2, 0))),
    ];
    let dotted_eighth = WrittenValue::new(NoteValue::Eighth, 1).unwrap();
    let target = MeasureRef::Inserted(0);
    let request = request(
        &service,
        1,
        edit(
            [
                insert(None),
                place(target, offset(1, 2), dotted_eighth, chord.to_vec()),
                rest(target, 2),
            ],
            Playability::Require,
        ),
    );
    let receipt = service.submit(request.clone()).unwrap();
    assert_eq!(service.submit(request.clone()), Ok(receipt.clone()));
    let [
        CommandResult::MeasureInserted { measure },
        CommandResult::EventPlaced { event, notes },
        CommandResult::EventPlaced {
            event: rest_id,
            notes: rest_notes,
        },
    ] = results(&receipt)
    else {
        panic!("unexpected results: {:?}", results(&receipt));
    };
    let grid = service.snapshot().timeline().measures();
    assert_eq!(
        grid.iter().map(Measure::id).collect::<Vec<_>>(),
        [bar(1), bar(2), *measure]
    );
    let [retained, pasted, rest] = events(service.snapshot()) else {
        panic!("expected the untouched source and two pasted events");
    };
    assert_eq!(retained, &original);
    assert_eq!(pasted.id(), *event);
    assert_ne!(*event, original.id());
    assert_eq!(
        pasted.position(),
        MeasurePosition::new(*measure, offset(1, 2))
    );
    assert_eq!(pasted.written_value(), dotted_eighth);
    assert_eq!(pasted.end(), offset(5, 4));
    assert_eq!(
        pasted.notes().iter().map(Note::content).collect::<Vec<_>>(),
        chord
    );
    assert_eq!(
        pasted.notes()[0].written_override(),
        Some(pitch(Step::E, 5))
    );
    assert_eq!(
        pasted.notes().iter().map(Note::id).collect::<Vec<_>>(),
        *notes
    );
    assert_ne!(notes[0], notes[1]);
    assert!(!notes.contains(&original.notes()[0].id()));
    assert_eq!(rest.id(), *rest_id);
    assert_ne!(*event, *rest_id);
    assert_eq!(
        rest.position(),
        MeasurePosition::new(*measure, offset(2, 1))
    );
    assert_eq!(rest.written_value(), quarter());
    assert!(rest.is_rest());
    assert!(rest_notes.is_empty());
    let Outcome::Edited { region, .. } = &receipt.outcome else {
        unreachable!()
    };
    assert_eq!(
        region,
        &[RegionSpan {
            voice: voice(),
            measure: *measure,
            start: offset(1, 2),
            end: offset(3, 1),
        }]
    );
    let placed_events = events(service.snapshot()).to_vec();
    assert_eq!(
        service.undo_stack().collect::<Vec<_>>(),
        [receipt.transaction().unwrap()]
    );
    submit(&mut service, 2, Action::Undo).unwrap();
    assert_eq!(events(service.snapshot()), std::slice::from_ref(&original));
    assert_eq!(service.snapshot().timeline().measures().len(), 2);
    assert_eq!(service.undo_stack().len(), 0);

    let undone_revision = service.revision();
    assert_eq!(service.submit(request), Ok(receipt.clone()));
    assert_eq!(service.revision(), undone_revision);
    assert_eq!(
        service.redo_stack().collect::<Vec<_>>(),
        [receipt.transaction().unwrap()]
    );
    submit(&mut service, 3, Action::Redo).unwrap();
    assert_eq!(events(service.snapshot()), placed_events);

    submit(
        &mut service,
        4,
        edit([fret_edit(notes[0], 2)], Playability::Require),
    )
    .unwrap();
    let [retained, edited, _] = events(service.snapshot()) else {
        unreachable!()
    };
    assert_eq!(retained, &original);
    assert_eq!(edited.id(), *event);
    assert_eq!(edited.notes()[0].id(), notes[0]);
    assert_eq!(edited.notes()[0].sounding().unwrap().midi(), 66);
    assert_eq!(edited.notes()[1].content(), chord[1]);
    submit(&mut service, 5, Action::Undo).unwrap();
    assert_eq!(events(service.snapshot()), placed_events);
    submit(&mut service, 6, Action::Redo).unwrap();
    assert_eq!(
        events(service.snapshot())[1].notes()[0]
            .sounding()
            .unwrap()
            .midi(),
        66
    );
}

#[test]
fn a_bad_last_event_rolls_back_the_new_bar_and_earlier_event() {
    let mut service = service(project(guitar(), []));
    let target = MeasureRef::Inserted(0);
    let commands = [insert(None), rest(target, 0), rest(target, 4)];
    let Err(CommandError::Rejected {
        command: 2,
        reason: Rejection::MeasureOverflow { position, .. },
    }) = submit(&mut service, 1, edit(commands, Playability::Report))
    else {
        panic!("expected the last event to overflow the new bar");
    };
    assert_eq!(service.revision(), Revision::INITIAL);
    assert_eq!(service.snapshot().timeline().measures().len(), 2);
    assert!(events(service.snapshot()).is_empty());
    assert_eq!(service.undo_stack().len(), 0);
    assert_eq!(service.redo_stack().len(), 0);

    let corrected = submit(
        &mut service,
        1,
        edit([insert(None), rest(target, 0)], Playability::Report),
    )
    .unwrap();
    let CommandResult::MeasureInserted { measure } = results(&corrected)[0] else {
        unreachable!()
    };
    assert_ne!(
        measure,
        position.measure(),
        "the exposed provisional ID stays retired"
    );
}

fn fret_edit(note: NoteId, fret: u8) -> Command {
    Command::ChangeFret {
        note,
        fingering: fingering(1, fret),
        key: KeySignature::new(0).unwrap(),
    }
}

fn rejected(command: usize, reason: Rejection) -> CommandError {
    CommandError::Rejected { command, reason }
}

#[test]
fn same_successor_insertions_keep_grid_order_and_use_the_full_command_index() {
    let mut service = service(project(guitar(), []));
    let before = Some(bar(2));
    let receipt = submit(
        &mut service,
        1,
        edit(
            [
                insert(before),
                rest(MeasureRef::Existing(bar(2)), 3),
                insert(before),
                rest(MeasureRef::Inserted(2), 1),
                rest(MeasureRef::Inserted(0), 2),
                insert(None),
                rest(MeasureRef::Inserted(5), 3),
            ],
            Playability::Report,
        ),
    )
    .unwrap();
    let id = |index: usize| {
        let CommandResult::MeasureInserted { measure } = results(&receipt)[index] else {
            panic!("expected a measure insertion at {index}");
        };
        measure
    };
    let expected_grid = [bar(1), id(0), id(2), bar(2), id(5)];
    let timeline = service.snapshot().timeline();
    assert_eq!(
        timeline
            .measures()
            .iter()
            .map(Measure::id)
            .collect::<Vec<_>>(),
        expected_grid
    );
    assert_eq!(
        timeline
            .occurrences()
            .map(|(pass, _)| pass.measure())
            .collect::<Vec<_>>(),
        expected_grid,
    );
    let positions = events(service.snapshot())
        .iter()
        .map(Event::position)
        .collect::<Vec<_>>();
    assert_eq!(
        positions,
        [
            MeasurePosition::new(id(0), offset(2, 1)),
            MeasurePosition::new(id(2), offset(1, 1)),
            MeasurePosition::new(bar(2), offset(3, 1)),
            MeasurePosition::new(id(5), offset(3, 1)),
        ],
    );
}

#[test]
fn copied_pitches_keep_exact_spelling_and_the_destination_instrument_models() {
    use Alteration::Flat;
    let flat = |step, octave| SpelledPitch::new(step, Flat, octave).unwrap();
    let piano = NoteContent::Pitched(
        PitchedNote::new(pitch(Step::B, 4)).with_written_override(flat(Step::C, 5)),
    );
    let bass = NoteContent::Fretted(
        FrettedNote::new(pitch(Step::G, 2), fingering(1, 0))
            .with_written_override(pitch(Step::G, 3)),
    );
    let guitar_note = NoteContent::Fretted(
        FrettedNote::new(pitch(Step::E, 4), fingering(1, 0))
            .with_written_override(flat(Step::F, 5)),
    );
    for (instrument, content, midi, written) in [
        (InstrumentAssignment::piano(), piano, 71, flat(Step::C, 5)),
        (
            InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
            bass,
            43,
            pitch(Step::G, 3),
        ),
        (guitar(), guitar_note, 64, flat(Step::F, 5)),
    ] {
        let mut service = service(project(instrument, []));
        let triplet =
            WrittenValue::with_tuplet(NoteValue::Eighth, 0, TupletRatio::TRIPLET).unwrap();
        let placement = place(
            MeasureRef::Existing(bar(2)),
            offset(2, 3),
            triplet,
            vec![content],
        );
        submit(&mut service, 1, edit([placement], Playability::Require)).unwrap();
        let event = &events(service.snapshot())[0];
        let note = &event.notes()[0];
        assert_eq!(note.content(), content);
        assert_eq!(note.written_override(), Some(written));
        assert_eq!(note.sounding().unwrap().midi(), midi);
        assert_eq!(event.written_value(), triplet);
        assert_eq!(event.end(), offset(1, 1));
    }
}

#[test]
fn only_an_earlier_measure_insertion_can_be_referenced_by_index() {
    let mut service = service(project(guitar(), []));
    let request = |commands: Vec<_>| edit(commands, Playability::Report);
    for command in [0, 1, usize::MAX] {
        let action = request(vec![rest(MeasureRef::Inserted(command), 0), insert(None)]);
        assert_eq!(
            submit(&mut service, 1, action),
            Err(rejected(0, Rejection::NotInsertedMeasure(command))),
        );
    }
    let action = request(vec![
        rest(MeasureRef::Existing(bar(1)), 0),
        rest(MeasureRef::Inserted(0), 1),
    ]);
    assert_eq!(
        submit(&mut service, 1, action),
        Err(rejected(1, Rejection::NotInsertedMeasure(0)))
    );
    assert_eq!(service.revision(), Revision::INITIAL);
    assert!(events(service.snapshot()).is_empty());
    assert_eq!(service.undo_stack().len(), 0);
}

#[test]
fn existing_reference_refuses_new_and_removed_bars() {
    let start = project(guitar(), []);
    let mut probe = service(start.clone());
    let receipt = submit(&mut probe, 1, edit([insert(None)], Playability::Report)).unwrap();
    let CommandResult::MeasureInserted { measure } = results(&receipt)[0] else {
        unreachable!()
    };
    let guess = MeasureRef::Existing(measure);

    let ordinary_rest = Command::InsertRest {
        voice: voice(),
        position: MeasurePosition::new(measure, LocalOffset::ZERO),
        value: quarter(),
    };
    for command in [ordinary_rest, rest(guess, 0)] {
        let mut service = service(start.clone());
        let action = edit([insert(None), command], Playability::Report);
        assert_eq!(
            submit(&mut service, 1, action),
            Err(rejected(1, Rejection::UnknownMeasure(measure)))
        );
        assert!(service.snapshot().timeline().measure(measure).is_none());
    }

    let mut service = service(start);
    let receipt = submit(&mut service, 1, edit([insert(None)], Playability::Report)).unwrap();
    assert_eq!(
        results(&receipt),
        [CommandResult::MeasureInserted { measure }]
    );
    let delete = Command::DeleteMeasure { measure };
    let action = edit([delete.clone(), rest(guess, 0)], Playability::Report);
    assert_eq!(
        submit(&mut service, 2, action),
        Err(rejected(1, Rejection::UnknownMeasure(measure)))
    );
    assert!(service.snapshot().timeline().measure(measure).is_some());
    submit(&mut service, 2, edit([delete], Playability::Report)).unwrap();
    assert_eq!(
        submit(&mut service, 3, edit([rest(guess, 0)], Playability::Report)),
        Err(rejected(0, Rejection::UnknownMeasure(measure))),
    );
}

#[test]
fn the_placement_version_advances_the_changed_cell_and_checks_stale_edits() {
    let mut service = service(project(guitar(), []));
    let ordinary = Command::InsertRest {
        voice: voice(),
        position: MeasurePosition::new(bar(2), offset(2, 1)),
        value: quarter(),
    };
    let proposed = submit(
        &mut service,
        1,
        Action::Propose {
            commands: vec![ordinary],
            playability: Playability::Report,
        },
    )
    .unwrap();
    let Outcome::Proposed { proposal } = proposed.outcome else {
        unreachable!()
    };
    let distant = edit([rest(MeasureRef::Existing(bar(1)), 0)], Playability::Report);
    let stale = request(&service, 3, distant.clone());
    submit(&mut service, 2, distant).unwrap();
    assert_eq!(service.changed(proposal), Ok(vec![]));
    assert_eq!(
        service.submit(stale),
        Err(CommandError::StaleRevision {
            expected: Revision::INITIAL,
            current: service.revision(),
        })
    );
    let same_cell = edit([rest(MeasureRef::Existing(bar(2)), 0)], Playability::Report);
    submit(&mut service, 3, same_cell).unwrap();
    assert_eq!(
        service.changed(proposal),
        Ok(vec![Dependency::Cell {
            voice: voice(),
            measure: bar(2)
        }])
    );
}

#[test]
fn copy_measures_reads_live_source_after_the_contents_were_captured() {
    let source_note = Note::new(NoteId::new(6).unwrap(), e_open());
    let original = Event::new(
        EventId::new(5).unwrap(),
        MeasurePosition::new(bar(1), LocalOffset::ZERO),
        quarter(),
        source_note.clone(),
    )
    .unwrap();
    let mut service = service(project(guitar(), [original]));
    let captured = events(service.snapshot())[0].notes()[0].content();
    let copy = Command::CopyMeasures {
        source: vec![bar(1)],
        target_start: bar(2),
        scope: CopyScope::AllParts,
    };
    let receipt = submit(
        &mut service,
        1,
        edit(
            [
                fret_edit(source_note.id(), 2),
                copy,
                insert(None),
                place(
                    MeasureRef::Inserted(2),
                    LocalOffset::ZERO,
                    quarter(),
                    vec![captured],
                ),
            ],
            Playability::Report,
        ),
    )
    .unwrap();
    assert!(matches!(
        results(&receipt)[1],
        CommandResult::MeasuresCopied { .. }
    ));
    let [source, live_copy, captured_copy] = events(service.snapshot()) else {
        unreachable!()
    };
    let midi = |event: &Event| event.notes()[0].sounding().unwrap().midi();
    assert_eq!(
        [midi(source), midi(live_copy), midi(captured_copy)],
        [66, 66, 64]
    );
    assert_eq!(source.notes()[0].id(), source_note.id());
    assert_ne!(live_copy.notes()[0].id(), source_note.id());
    assert_ne!(captured_copy.notes()[0].id(), live_copy.notes()[0].id());
}

#[test]
fn structural_note_errors_are_refused_under_both_playability_policies() {
    let absent_string = NoteContent::Fretted(FrettedNote::new(pitch(Step::E, 4), fingering(7, 0)));
    let wrong_override = NoteContent::Fretted(
        FrettedNote::new(pitch(Step::E, 4), fingering(1, 0))
            .with_written_override(pitch(Step::F, 5)),
    );
    let wrong_kind = NoteContent::Pitched(PitchedNote::new(pitch(Step::E, 4)));
    for (note, error) in [
        (
            absent_string,
            EditError::StringNotOnInstrument {
                string: StringNumber::new(7).unwrap(),
                string_count: 6,
            },
        ),
        (wrong_override, EditError::UnrepresentableWrittenPitch),
        (wrong_kind, EditError::WrongInstrumentKind),
    ] {
        for policy in [Playability::Report, Playability::Require] {
            let mut service = service(project(guitar(), []));
            let target = MeasureRef::Inserted(0);
            let malformed = place(target, LocalOffset::ZERO, quarter(), vec![e_open(), note]);
            let commands = [insert(None), malformed];
            assert_eq!(
                submit(&mut service, 1, edit(commands, policy)),
                Err(rejected(1, Rejection::Note(error))),
            );
            assert_eq!(service.snapshot().timeline().measures().len(), 2);
            assert!(events(service.snapshot()).is_empty());
            assert_eq!(service.undo_stack().len(), 0);
        }
    }
}

#[test]
fn report_keeps_unplayable_contents_and_require_retires_the_rejected_identities() {
    // At fret 24 the stored E6 pitch agrees with the stop, but this guitar
    // has 22 available frets. The B3 pitch stored for string 1 at fret 0
    // disagrees with that stop even though fret 0 is available.
    let contents = vec![
        NoteContent::Fretted(FrettedNote::new(pitch(Step::E, 6), fingering(1, 24))),
        NoteContent::Fretted(FrettedNote::new(pitch(Step::B, 3), fingering(1, 0))),
    ];
    let commands = [
        insert(None),
        place(
            MeasureRef::Inserted(0),
            LocalOffset::ZERO,
            quarter(),
            contents.clone(),
        ),
        Command::ChangeDuration {
            event: EventRef::Inserted(1),
            value: WrittenValue::new(NoteValue::Half, 0).unwrap(),
        },
    ];
    let mut service = service(project(guitar(), []));
    let Err(CommandError::Unplayable {
        diagnostics,
        notes,
        grace_notes,
    }) = submit(
        &mut service,
        1,
        edit(commands.clone(), Playability::Require),
    )
    else {
        panic!("Require should refuse the full batch");
    };
    assert!(grace_notes.is_empty());
    assert_eq!(notes.len(), 2);
    let first = &notes[0].source;
    let second = &notes[1].source;
    assert_eq!(first.event, second.event);
    assert_eq!(first.position, second.position);
    assert_eq!(first.position.offset(), LocalOffset::ZERO);
    let findings = |first, second| {
        [
            Diagnostic::FretOutOfRange { note: first },
            Diagnostic::FingeringConflict { note: second },
            Diagnostic::StringConflict {
                note: second,
                other: first,
            },
        ]
    };
    assert_eq!(diagnostics, findings(first.note, second.note));
    assert!(
        notes
            .iter()
            .all(|note| note.created && note.commands == [1, 2])
    );
    assert_eq!(service.revision(), Revision::INITIAL);
    assert_eq!(service.snapshot().timeline().measures().len(), 2);
    assert!(events(service.snapshot()).is_empty());
    assert_eq!(service.undo_stack().len(), 0);

    let receipt = submit(&mut service, 1, edit(commands, Playability::Report)).unwrap();
    let Outcome::Edited {
        results,
        diagnostics,
        ..
    } = receipt.outcome
    else {
        unreachable!()
    };
    let [
        CommandResult::MeasureInserted { measure },
        CommandResult::EventPlaced { event, notes },
        CommandResult::DurationChanged { event: changed },
    ] = results.as_slice()
    else {
        unreachable!()
    };
    assert_ne!(*measure, first.position.measure());
    assert_ne!(*event, first.event);
    assert_eq!(*event, *changed);
    assert!(!notes.contains(&first.note));
    assert!(!notes.contains(&second.note));
    assert_eq!(diagnostics, findings(notes[0], notes[1]));
    assert_eq!(
        events(service.snapshot())[0]
            .notes()
            .iter()
            .map(Note::content)
            .collect::<Vec<_>>(),
        contents,
    );
}

#[test]
fn invalid_overlap_voice_offsets_and_note_counts_make_no_edit() {
    let original = Event::rest(
        EventId::new(5).unwrap(),
        MeasurePosition::new(bar(1), offset(2, 1)),
        quarter(),
    )
    .unwrap();
    let target = MeasureRef::Existing(bar(1));
    let mut service = service(project(InstrumentAssignment::piano(), [original.clone()]));
    let note = NoteContent::Pitched(PitchedNote::new(pitch(Step::C, 4)));
    let missing = VoiceSlot::new(voice().staff(), VoiceNumber::new(2).unwrap());
    for (command, reason) in [
        (
            rest(target, 2),
            Rejection::Overlap {
                voice: voice(),
                other: original.id(),
            },
        ),
        (
            place(target, offset(3, 2), quarter(), vec![note]),
            Rejection::Overlap {
                voice: voice(),
                other: original.id(),
            },
        ),
        (
            place(target, offset(5, 2), quarter(), vec![note]),
            Rejection::Overlap {
                voice: voice(),
                other: original.id(),
            },
        ),
        (
            Command::PlaceEvent {
                voice: missing,
                measure: target,
                offset: LocalOffset::ZERO,
                value: quarter(),
                notes: vec![],
                tremolo_bar_vibrato: None,
                pick_stroke: None,
                beat_text: None,
            },
            Rejection::UnknownVoice(missing),
        ),
        (
            rest(target, i64::MAX),
            Rejection::Value(ValueError::ArithmeticOverflow),
        ),
        (
            place(
                target,
                LocalOffset::ZERO,
                quarter(),
                vec![note; Event::MAX_NOTES + 1],
            ),
            Rejection::Value(ValueError::TooManyNotes),
        ),
    ] {
        assert_eq!(
            submit(&mut service, 1, edit([command], Playability::Report)),
            Err(rejected(0, reason)),
        );
        assert_eq!(service.revision(), Revision::INITIAL);
        assert_eq!(service.undo_stack().len(), 0);
        assert_eq!(events(service.snapshot()), std::slice::from_ref(&original));
    }
    let at_limit = place(
        target,
        offset(1, 1),
        quarter(),
        vec![note; Event::MAX_NOTES],
    );
    submit(&mut service, 1, edit([at_limit], Playability::Require)).unwrap();
    assert_eq!(
        events(service.snapshot())[0].notes().len(),
        Event::MAX_NOTES
    );
    assert_eq!(
        events(service.snapshot())[0].end(),
        original.position().offset()
    );
}

#[test]
fn placements_cannot_exceed_the_destination_voice_capacity() {
    let count = Voice::MAX_EVENTS;
    let original = (0..count).map(|index| {
        Event::rest(
            EventId::new(10 + index as u128).unwrap(),
            MeasurePosition::new(bar(1), offset(index as i64, 1)),
            quarter(),
        )
        .unwrap()
    });
    let large_measure = Measure::new(
        bar(1),
        OrdinaryLength::new(Rational::new(count as i64 + 1, 1).unwrap()).unwrap(),
    );
    let crowded = project_with_grid(InstrumentAssignment::piano(), original, [large_measure]);
    let mut service = service(crowded);
    let placement = rest(MeasureRef::Existing(bar(1)), count as i64);
    assert_eq!(
        submit(&mut service, 1, edit([placement], Playability::Report)),
        Err(rejected(0, Rejection::TooManyEvents(voice()))),
    );
    assert_eq!(events(service.snapshot()).len(), count);
    assert_eq!(service.revision(), Revision::INITIAL);
    assert_eq!(service.undo_stack().len(), 0);
}

#[test]
fn captured_contents_are_closed_to_trusted_and_delegated_proposals_and_work_stages() {
    let mut service = service(project(guitar(), []));
    let ordinary = Command::InsertRest {
        voice: voice(),
        position: MeasurePosition::new(bar(1), LocalOffset::ZERO),
        value: quarter(),
    };
    let placement = place(
        MeasureRef::Existing(bar(1)),
        offset(1, 1),
        quarter(),
        vec![e_open()],
    );
    let commands = vec![ordinary.clone(), placement];
    let proposal = request(
        &service,
        1,
        Action::Propose {
            commands: commands.clone(),
            playability: Playability::Report,
        },
    );
    assert_eq!(service.submit(proposal.clone()), Err(CommandError::Denied));

    let target = Target::Measures {
        part: PartId::new(4).unwrap(),
        measures: vec![bar(1), bar(2)],
    };
    let granted = service
        .grant(vec![target.clone(), Target::Grid, Target::Form])
        .unwrap();
    let trusted_edit = request(&service, 1, edit(commands.clone(), Playability::Report));
    let mut delegate = service.delegate(granted);
    assert_eq!(delegate.submit(proposal), Err(CommandError::Denied));
    assert_eq!(
        delegate.submit(trusted_edit.clone()),
        Err(CommandError::Denied)
    );

    let granted = service
        .grant_work(&WorkScope {
            read: vec![target.clone(), Target::Grid, Target::Form],
            edit: vec![target, Target::Grid, Target::Form],
        })
        .unwrap();
    let mut work = service.work_delegate(granted);
    let version = work.open(Playability::Report).unwrap();
    assert_eq!(
        work.stage(version, WorkRevision::INITIAL, &commands),
        Err(WorkError::UnsupportedCommand { command: 1 }),
    );
    let version = service.work(version).unwrap();
    assert_eq!(version.revision(), WorkRevision::INITIAL);
    assert!(version.changes().is_empty());
    assert!(events(version.candidate()).is_empty());
    assert!(events(service.snapshot()).is_empty());
    assert_eq!(service.revision(), Revision::INITIAL);

    let version = version.id();
    let mut work = service.work_delegate(granted);
    work.stage(version, WorkRevision::INITIAL, &[ordinary])
        .unwrap();
    assert_eq!(events(service.work(version).unwrap().candidate()).len(), 1);
    service.submit(trusted_edit).unwrap();
    assert_eq!(events(service.snapshot()).len(), 2);
}

#[test]
fn placed_tie_endpoints_do_not_enter_proposals_or_delegated_work() {
    let existing = NoteId::new(6).unwrap();
    let initial = Event::new(
        EventId::new(5).unwrap(),
        MeasurePosition::new(bar(1), LocalOffset::ZERO),
        quarter(),
        Note::new(existing, e_open()),
    )
    .unwrap();
    let mut service = service(project(guitar(), [initial]));
    let target = Target::Measures {
        part: PartId::new(4).unwrap(),
        measures: vec![bar(1), bar(2)],
    };
    let delegated = service.grant(vec![target.clone()]).unwrap();
    let granted = service
        .grant_work(&WorkScope {
            read: vec![target.clone()],
            edit: vec![target],
        })
        .unwrap();
    let mut work = service.work_delegate(granted);
    let version = work.open(Playability::Report).unwrap();

    let at = offset(1, 1);
    let place = place(MeasureRef::Existing(bar(1)), at, quarter(), vec![e_open()]);
    let inserted = Command::InsertNote {
        voice: voice(),
        position: MeasurePosition::new(bar(1), at),
        value: quarter(),
        input: NoteInput::Fret {
            fingering: fingering(1, 0),
            key: KeySignature::new(0).unwrap(),
        },
    };
    let connect = |to| Command::AddTie {
        from: NoteRef::Existing(existing),
        to,
    };
    let batch = vec![
        place,
        connect(NoteRef::Placed {
            command: 0,
            tone: 0,
        }),
    ];
    let malformed = vec![
        inserted.clone(),
        connect(NoteRef::Placed {
            command: 0,
            tone: 0,
        }),
    ];
    let watermark = service.snapshot().identity_watermark();
    for (commands, refusal) in [
        (batch, WorkError::UnsupportedCommand { command: 0 }),
        (malformed, WorkError::OutOfScope { command: 1 }),
    ] {
        let proposal = request(
            &service,
            1,
            Action::Propose {
                commands: commands.clone(),
                playability: Playability::Report,
            },
        );
        assert_eq!(service.submit(proposal.clone()), Err(CommandError::Denied));
        assert_eq!(
            service.delegate(delegated).submit(proposal),
            Err(CommandError::Denied)
        );
        assert_eq!(
            service
                .work_delegate(granted)
                .stage(version, WorkRevision::INITIAL, &commands),
            Err(refusal),
        );
    }
    assert_eq!(service.snapshot().identity_watermark(), watermark);
    assert!(service.work(version).unwrap().changes().is_empty());

    let commands = vec![inserted, connect(NoteRef::Inserted(0))];
    service
        .work_delegate(granted)
        .stage(version, WorkRevision::INITIAL, &commands)
        .unwrap();
    let staged = service.work(version).unwrap().candidate();
    let next = events(staged)[1].notes()[0].id();
    assert_eq!(staged.score().unwrap().ties(), [Tie::new(existing, next)]);
    let proposal = request(
        &service,
        1,
        Action::Propose {
            commands,
            playability: Playability::Report,
        },
    );
    assert!(matches!(
        service.delegate(delegated).submit(proposal),
        Ok(Receipt {
            outcome: Outcome::Proposed { .. },
            ..
        })
    ));
}
