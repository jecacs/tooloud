use super::vibrato::{guitar, reject_edit};
use super::*;

use TransitionKind::{HammerOn, LegatoSlide, PullOff, ShiftSlide};

fn tones(second_onset: i64, second_pitch: SpelledPitch) -> Vec<Event> {
    vec![
        stopped(
            1,
            at(1, 0, 1),
            NoteValue::Quarter,
            &[(1, pitch(Step::E, 4), 1, 0)],
        ),
        stopped(
            2,
            at(1, second_onset, 1),
            NoteValue::Quarter,
            &[(2, second_pitch, 1, 3)],
        ),
    ]
}

fn from_events(events: Vec<Event>) -> Project {
    project(
        Timeline::new(plain_bars(3)).unwrap(),
        vec![guitar(events, vec![])],
        vec![],
    )
}

fn ordinary() -> Project {
    from_events(tones(1, pitch(Step::G, 4)))
}

fn connection(from: u128, to: u128, kind: Option<TransitionKind>) -> Command {
    Command::SetTransition {
        from: NoteRef::Existing(note_id(from)),
        to: NoteRef::Existing(note_id(to)),
        kind,
    }
}

fn transitions(project: &Project) -> &[FrettedTransition] {
    project.score().unwrap().transitions()
}

#[test]
fn shift_legato_and_hammer_on_keep_the_original_two_attacks() {
    let source = ordinary();
    let mut service = open(&source);
    for (operation, kind) in [(1, ShiftSlide), (2, LegatoSlide), (3, HammerOn)] {
        accept(
            &mut service,
            operation,
            edit(vec![connection(1, 2, Some(kind))]),
        );
        assert_eq!(
            transitions(service.snapshot()),
            &[FrettedTransition::new(note_id(1), note_id(2), kind)]
        );
    }
    let playback = |project: &Project| project.playback(SampleRate::new(48_000).unwrap()).unwrap();
    assert_eq!(
        playback(&source).events(),
        playback(service.snapshot()).events()
    );
    accept(&mut service, 4, edit(vec![connection(1, 2, None)]));
    assert!(transitions(service.snapshot()).is_empty());
    accept(&mut service, 5, Action::Undo);
    assert_eq!(transitions(service.snapshot())[0].kind(), HammerOn);
    accept(&mut service, 6, Action::Redo);
    assert!(transitions(service.snapshot()).is_empty());
}

#[test]
fn rejects_a_gap_wrong_direction_and_a_diagnostic_only_stop_mismatch() {
    let gap = from_events(tones(2, pitch(Step::G, 4)));
    // An unmarked disagreement between fret and pitch remains a diagnostic.
    let bad_stop = from_events(tones(1, pitch(Step::D, 4)));
    assert!(!bad_stop.diagnostics().is_empty());
    for (project, kind) in [
        (ordinary(), PullOff),
        (gap, ShiftSlide),
        (bad_stop, ShiftSlide),
    ] {
        reject_edit(
            &mut open(&project),
            vec![connection(1, 2, Some(kind))],
            0,
            Rejection::TransitionTarget,
        );
    }
}

fn with_transition(source: &Project, kind: TransitionKind) -> Project {
    commit(source, vec![connection(1, 2, Some(kind))]).after
}

fn assert_invalid_edit(source: &Project, commands: Vec<Command>) {
    let mut service = open(source);
    let revision = service.revision();
    assert_eq!(
        submit(&mut service, 1, edit(commands)),
        Err(CommandError::Invalid(StructureError::InvalidTransition))
    );
    assert_eq!(service.snapshot(), source);
    assert_eq!(service.revision(), revision);
    assert_eq!(service.undo_stack().len(), 0);
}

#[test]
fn descending_slides_and_pull_off_form_a_chain_with_an_ascending_hammer_on() {
    let all = [(1, Step::G, 3), (2, Step::E, 0), (3, Step::G, 3)];
    let source = from_events(
        all.into_iter()
            .enumerate()
            .map(|(index, (id, step, fret))| {
                stopped(
                    id,
                    at(1, index as i64, 1),
                    NoteValue::Quarter,
                    &[(id, pitch(step, 4), 1, fret)],
                )
            })
            .collect(),
    );
    for kind in [ShiftSlide, LegatoSlide, PullOff] {
        let committed = commit(
            &source,
            vec![
                connection(2, 3, Some(HammerOn)),
                connection(1, 2, Some(kind)),
            ],
        );
        let score = committed.after.score().unwrap();
        assert_eq!(
            score.transitions(),
            &[
                FrettedTransition::new(note_id(1), note_id(2), kind),
                FrettedTransition::new(note_id(2), note_id(3), HammerOn),
            ]
        );
        assert_eq!(
            committed.region,
            vec![RegionSpan {
                voice: slot(NECK, 1),
                measure: bar(1),
                start: local(0, 1),
                end: local(3, 1)
            }]
        );
        let index =
            FrettedTransitionIndex::for_voice(score, committed.after.timeline(), slot(NECK, 1));
        assert_eq!(index.direction(note_id(1), note_id(2)), Some(false));
        assert_eq!(index.direction(note_id(2), note_id(3)), Some(true));
        assert_eq!(index.direction(note_id(1), note_id(3)), None);
        let cleared = commit(
            &committed.after,
            vec![Command::DeleteNote { note: note_id(2) }],
        )
        .after;
        assert!(transitions(&cleared).is_empty());
    }
}

#[test]
fn mark_conflicts_apply_to_both_ends_and_preserve_an_independent_sibling() {
    use FrettedVibrato::Slight;

    let plain = from_events(vec![
        stopped(
            1,
            at(1, 0, 1),
            NoteValue::Quarter,
            &[(1, pitch(Step::E, 4), 1, 0), (20, pitch(Step::B, 3), 2, 0)],
        ),
        tones(1, pitch(Step::G, 4)).remove(1),
    ]);
    let set = connection(1, 2, Some(ShiftSlide));
    let already_set = with_transition(&plain, ShiftSlide);
    for id in [1, 2] {
        let note = note_id(id);
        for mark in [
            Command::SetPalmMute {
                note,
                enabled: true,
            },
            Command::SetLetRing {
                note,
                enabled: true,
            },
            Command::SetArticulation {
                note,
                articulation: FrettedArticulation::Dead,
                enabled: true,
            },
            Command::SetVibrato {
                note,
                vibrato: Some(Slight),
            },
            Command::SetTremoloBarVibrato {
                event: event_id(id),
                vibrato: Some(Slight),
            },
        ] {
            reject_edit(
                &mut open(&plain),
                vec![mark.clone(), set.clone()],
                1,
                Rejection::TransitionTarget,
            );
            assert_invalid_edit(&plain, vec![set.clone(), mark.clone()]);
            assert_invalid_edit(&already_set, vec![mark]);
        }
    }
    let independent = commit(
        &already_set,
        vec![Command::SetVibrato {
            note: note_id(20),
            vibrato: Some(Slight),
        }],
    )
    .after;
    assert_eq!(transitions(&independent), transitions(&already_set));
    let deleted = commit(&independent, vec![Command::DeleteNote { note: note_id(1) }]).after;
    assert!(transitions(&deleted).is_empty());
    assert!(deleted.describe_note(note_id(20)).is_some());
}

#[test]
fn ties_at_an_external_end_conflict_in_both_edit_orders() {
    let source = from_events(vec![
        stopped(
            10,
            at(1, 0, 1),
            NoteValue::Quarter,
            &[(10, pitch(Step::E, 4), 1, 0)],
        ),
        stopped(
            1,
            at(1, 1, 1),
            NoteValue::Quarter,
            &[(1, pitch(Step::E, 4), 1, 0)],
        ),
        stopped(
            2,
            at(1, 2, 1),
            NoteValue::Quarter,
            &[(2, pitch(Step::G, 4), 1, 3)],
        ),
        stopped(
            11,
            at(1, 3, 1),
            NoteValue::Quarter,
            &[(11, pitch(Step::G, 4), 1, 3)],
        ),
    ]);
    let set = connection(1, 2, Some(ShiftSlide));
    for (from, to) in [(10, 1), (2, 11)] {
        let tie = Command::AddTie {
            from: NoteRef::Existing(note_id(from)),
            to: NoteRef::Existing(note_id(to)),
        };
        reject_edit(
            &mut open(&source),
            vec![tie.clone(), set.clone()],
            1,
            Rejection::TransitionTarget,
        );
        assert_invalid_edit(&source, vec![set.clone(), tie]);
    }
    // Existing tie error has precedence over checking a surviving transition.
    let marked = with_transition(&source, ShiftSlide);
    assert_eq!(
        submit(
            &mut open(&marked),
            1,
            edit(vec![Command::AddTie {
                from: NoteRef::Existing(note_id(1)),
                to: NoteRef::Existing(note_id(2)),
            }])
        ),
        Err(CommandError::Rejected {
            command: 0,
            reason: Rejection::InvalidTie(Box::new(StructureError::TiePitchMismatch {
                from: note_id(1),
                to: note_id(2)
            }))
        })
    );
}

fn grace_at(voice: u8, top: i64, bottom: u64) -> Command {
    Command::InsertGraceNote {
        voice: slot(NECK, voice),
        position: at(1, top, bottom),
        sequence: 0,
        kind: GraceKind::Acciaccatura,
        value: written(NoteValue::Eighth),
        input: NoteInput::Fret {
            fingering: fingering(2, 0),
            key: key(0),
        },
    }
}

#[test]
fn surviving_relations_are_rechecked_for_grace_duration_form_and_fret_edits() {
    let plain = ordinary();
    let marked = with_transition(&plain, HammerOn);
    let refret = |fret| Command::ChangeFret {
        note: note_id(2),
        fingering: fingering(1, fret),
        key: key(0),
    };
    for invalidating in [
        refret(0),
        Command::ChangeDuration {
            event: EventRef::Existing(event_id(1)),
            value: written(NoteValue::Eighth),
        },
        Command::ChangeForm {
            order: [1, 2, 1, 3].map(bar).to_vec(),
        },
        Command::SetRepeatMarkers {
            marker: RepeatMarker::new(bar(3), BarlineStart::RepeatStart, BarlineEnd::Normal, None),
        },
        grace_at(1, 1, 2),
        grace_at(1, 1, 1),
    ] {
        assert_invalid_edit(&marked, vec![refret(5), invalidating]);
    }
    let at_source = commit(&plain, vec![grace_at(1, 0, 1)]).after;
    with_transition(&at_source, ShiftSlide);
    let at_destination = commit(&plain, vec![grace_at(1, 1, 1)]).after;
    reject_edit(
        &mut open(&at_destination),
        vec![connection(1, 2, Some(ShiftSlide))],
        0,
        Rejection::TransitionTarget,
    );
    let agenda = commit(&marked, vec![refret(5)]).after;
    assert_eq!(transitions(&agenda), transitions(&marked));
    assert_eq!(
        agenda.describe_note(note_id(2)).unwrap().fingering(),
        Some(fingering(1, 5))
    );
    for removal in [
        Command::DeleteEvent {
            event: EventRef::Existing(event_id(1)),
        },
        Command::DeleteMeasure { measure: bar(1) },
    ] {
        assert!(transitions(&commit(&marked, vec![removal]).after).is_empty());
    }
}

fn copy_to(destination: u128, source: &[u128]) -> Command {
    Command::CopyMeasures {
        source: source.iter().copied().map(bar).collect(),
        target_start: bar(destination),
        scope: CopyScope::Parts(vec![part_id(GUITAR)]),
    }
}

#[test]
fn repeated_copies_rebind_both_ends_and_a_disjoint_rebase_preserves_live_links() {
    let marked = with_transition(&ordinary(), ShiftSlide);
    let copied = commit(&marked, vec![copy_to(2, &[1, 1])]);
    let CommandResult::MeasuresCopied { notes, .. } = &copied.results[0] else {
        panic!("copy result")
    };
    assert_eq!(
        transitions(&copied.after),
        &[
            FrettedTransition::new(note_id(1), note_id(2), ShiftSlide),
            FrettedTransition::new(notes[0], notes[1], ShiftSlide),
            FrettedTransition::new(notes[2], notes[3], ShiftSlide),
        ]
    );
    assert_eq!(notes.iter().copied().collect::<HashSet<_>>().len(), 4);
    let cleared = commit(&copied.after, vec![copy_to(2, &[1])]).after;
    assert_eq!(transitions(&cleared).len(), 3);

    let mut service = open(&copied.after);
    let first = proposed(&accept(&mut service, 1, propose(vec![copy_to(2, &[1])])));
    let same_cell = proposed(&accept(
        &mut service,
        2,
        propose(vec![Command::DeleteNote { note: notes[2] }]),
    ));
    let third_bar_change = Command::SetTransition {
        from: NoteRef::Existing(notes[2]),
        to: NoteRef::Existing(notes[3]),
        kind: Some(HammerOn),
    };
    accept(&mut service, 3, edit(vec![third_bar_change]));
    assert_eq!(service.changed(same_cell), Ok(vec![cell(slot(NECK, 1), 3)]));
    assert_eq!(service.changed(first), Ok(vec![]));
    approve(&mut service, 4, first).unwrap();
    let edges = transitions(service.snapshot());
    assert_eq!(edges.len(), 3);
    assert!(edges.contains(&FrettedTransition::new(notes[2], notes[3], HammerOn)));
    assert!(edges.iter().all(|edge| edge.from() != notes[0]));
}

#[test]
fn no_op_batches_keep_revision_and_review_and_local_authoring_needs_no_ai_grant() {
    let mut service = open(&ordinary());
    let set = connection(1, 2, Some(HammerOn));
    let clear = connection(1, 2, None);
    assert_eq!(
        submit(&mut service, 1, propose(vec![set.clone()])),
        Err(CommandError::Denied)
    );
    let revision = service.revision();
    let receipt = accept(&mut service, 2, edit(vec![set.clone(), clear]));
    assert_eq!(receipt.outcome, Outcome::Unchanged);
    assert_eq!(service.revision(), revision);
    let operation = accept(&mut service, 3, edit(vec![set.clone()]));
    let proposal = proposed(&accept(&mut service, 4, propose(vec![copy_to(2, &[1])])));
    assert_eq!(
        accept(&mut service, 5, edit(vec![set])).outcome,
        Outcome::Unchanged
    );
    assert_eq!(service.revision(), operation.revision);
    assert_eq!(service.changed(proposal), Ok(vec![]));

    let target = |measure| Target::Measures {
        part: part_id(GUITAR),
        measures: vec![bar(measure)],
    };
    for (measure, expected) in [(1, transitions(service.snapshot()).to_vec()), (2, vec![])] {
        let grant = service
            .grant_work(&WorkScope {
                read: vec![target(measure)],
                edit: vec![target(2)],
            })
            .unwrap();
        assert_eq!(
            service.work_delegate(grant).view(None).unwrap().transitions,
            expected
        );
    }
}

fn across_bar(source_onset: i64, target_bar: u128, target_onset: i64) -> Project {
    project(
        Timeline::new(plain_bars(3)).unwrap(),
        vec![guitar(
            boundary_tones(at(1, source_onset, 1), at(target_bar, target_onset, 1)),
            vec![],
        )],
        vec![],
    )
}

fn boundary_tones(from: MeasurePosition, to: MeasurePosition) -> Vec<Event> {
    vec![
        stopped(1, from, NoteValue::Quarter, &[(1, pitch(Step::E, 4), 1, 0)]),
        stopped(2, to, NoteValue::Quarter, &[(2, pitch(Step::G, 4), 1, 3)]),
    ]
}

#[test]
fn connects_exactly_adjacent_bars_and_preserves_both_attacks() {
    let plain = across_bar(3, 2, 0);
    let mut service = open(&plain);
    accept(
        &mut service,
        1,
        edit(vec![connection(1, 2, Some(HammerOn))]),
    );
    let marked = service.snapshot();
    assert_eq!(
        transitions(marked),
        &[FrettedTransition::new(note_id(1), note_id(2), HammerOn)]
    );
    let playback = |project: &Project| project.playback(SampleRate::new(48_000).unwrap()).unwrap();
    assert_eq!(playback(marked).events(), playback(&plain).events());
    let score = marked.score().unwrap();
    let timeline = marked.timeline();
    assert_eq!(
        FrettedTransitionIndex::for_window(score, timeline, &[bar(1), bar(2)])
            .candidates()
            .collect::<Vec<_>>(),
        vec![(note_id(1), note_id(2), true)]
    );
    assert_eq!(
        FrettedTransitionIndex::for_window(score, timeline, &[bar(1)])
            .candidates()
            .count(),
        0
    );
    let frames: Vec<_> = playback(marked)
        .events()
        .iter()
        .map(PlaybackEvent::start)
        .collect();
    assert_eq!(frames, [OutputFrame::new(72_000), OutputFrame::new(96_000)]);
    accept(&mut service, 2, Action::Undo);
    assert_eq!(service.snapshot(), &plain);
    accept(&mut service, 3, Action::Redo);
    assert_eq!(transitions(service.snapshot()).len(), 1);
}

#[test]
fn a_pickup_connects_to_a_different_meter_and_grace_at_either_boundary_blocks_it() {
    let four = TimeSignature::new(4, 4).unwrap();
    let six_eight = TimeSignature::new(6, 8).unwrap();
    let plain = project(
        Timeline::new([
            Measure::pickup(bar(1), quarters(1), four).unwrap(),
            Measure::with_time_signature(bar(2), six_eight),
        ])
        .unwrap(),
        vec![guitar(boundary_tones(at(1, 0, 1), at(2, 0, 1)), vec![])],
        vec![],
    );
    let marked = with_transition(&plain, HammerOn);
    for (measure, beat) in [(1, 1), (2, 0)] {
        let grace = Command::InsertGraceNote {
            voice: slot(NECK, 1),
            position: at(measure, beat, 1),
            sequence: 0,
            kind: GraceKind::Acciaccatura,
            value: written(NoteValue::Eighth),
            input: NoteInput::Fret {
                fingering: fingering(2, 0),
                key: key(0),
            },
        };
        assert_invalid_edit(&marked, vec![grace.clone()]);
        let blocked = commit(&plain, vec![grace]).after;
        reject_edit(
            &mut open(&blocked),
            vec![connection(1, 2, Some(HammerOn))],
            0,
            Rejection::TransitionTarget,
        );
        assert_eq!(
            FrettedTransitionIndex::new(blocked.score().unwrap(), blocked.timeline())
                .direction(note_id(1), note_id(2)),
            None
        );
    }
}

#[test]
fn inserting_a_gap_fails_until_the_link_is_explicitly_cleared() {
    let marked = with_transition(&across_bar(3, 2, 0), HammerOn);
    let insert = Command::InsertMeasure {
        before: Some(bar(2)),
        length: quarters(4),
        time_signature: None,
        kind: MeasureKind::Regular,
        form: MeasureFormPlacement::InForm,
    };
    assert_invalid_edit(&marked, vec![insert.clone()]);
    assert_invalid_edit(
        &marked,
        vec![Command::SetMeasureLength {
            measure: bar(1),
            length: quarters(5),
            time_signature: None,
            kind: MeasureKind::Regular,
        }],
    );
    let clear = connection(1, 2, None);
    for batch in [vec![clear.clone(), insert.clone()], vec![insert, clear]] {
        let inserted = commit(&marked, batch).after;
        assert_eq!(inserted.timeline().measures().len(), 4);
        assert!(transitions(&inserted).is_empty());
        assert!(inserted.describe_note(note_id(1)).is_some());
        assert!(inserted.describe_note(note_id(2)).is_some());
    }
    for delete in [
        Command::DeleteNote { note: note_id(1) },
        Command::DeleteNote { note: note_id(2) },
        Command::DeleteMeasure { measure: bar(1) },
        Command::DeleteMeasure { measure: bar(2) },
    ] {
        assert!(transitions(&commit(&marked, vec![delete]).after).is_empty());
    }
}

#[test]
fn copies_only_remap_consecutive_occurrences_and_recheck_destination_bars() {
    let fixture = |length_of_four| {
        let mut measures = plain_bars(8);
        measures[3] = Measure::new(bar(4), quarters(length_of_four));
        project(
            Timeline::new(measures).unwrap(),
            vec![guitar(boundary_tones(at(1, 3, 1), at(2, 0, 1)), vec![])],
            vec![],
        )
    };
    let marked = with_transition(&fixture(4), LegatoSlide);
    let repeated = commit(&marked, vec![copy_to(4, &[1, 2, 1, 2])]);
    let CommandResult::MeasuresCopied { notes, .. } = &repeated.results[0] else {
        panic!("copy result")
    };
    assert_eq!(notes.iter().copied().collect::<HashSet<_>>().len(), 4);
    assert_eq!(
        transitions(&repeated.after),
        &[
            FrettedTransition::new(note_id(1), note_id(2), LegatoSlide),
            FrettedTransition::new(notes[0], notes[1], LegatoSlide),
            FrettedTransition::new(notes[2], notes[3], LegatoSlide),
        ]
    );
    let overlapping = commit(&marked, vec![copy_to(2, &[1, 2])]);
    let CommandResult::MeasuresCopied { notes, .. } = &overlapping.results[0] else {
        panic!("copy result")
    };
    assert_eq!(
        transitions(&overlapping.after),
        &[FrettedTransition::new(notes[0], notes[1], LegatoSlide)]
    );
    for selection in [&[1][..], &[2, 1], &[1, 3, 2]] {
        let partial = commit(&marked, vec![copy_to(4, selection)]).after;
        assert_eq!(transitions(&partial), transitions(&marked));
    }
    assert_invalid_edit(
        &with_transition(&fixture(5), LegatoSlide),
        vec![copy_to(4, &[1, 2])],
    );
}

#[test]
fn does_not_connect_across_a_gap_a_voice_a_rest_or_a_different_string() {
    let source = tones(1, pitch(Step::G, 4));
    let next = |position, string, fret| {
        stopped(
            2,
            position,
            NoteValue::Quarter,
            &[(2, pitch(Step::G, 4), string, fret)],
        )
    };
    let other_voice = Part::new(
        part_id(GUITAR),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff(
            NECK,
            vec![
                voice(1, vec![source[0].clone()], vec![]),
                voice(2, vec![source[1].clone()], vec![]),
            ],
            Markings::default(),
        )],
    )
    .unwrap();
    let with_rest = from_events(vec![
        source[0].clone(),
        Event::rest(event_id(40), at(1, 1, 1), written(NoteValue::Quarter)).unwrap(),
        next(at(1, 2, 1), 1, 3),
    ]);
    let other_string = from_events(vec![source[0].clone(), next(at(1, 1, 1), 2, 8)]);
    let cross_voice = project(
        Timeline::new(plain_bars(3)).unwrap(),
        vec![other_voice],
        vec![],
    );
    for project in [
        across_bar(2, 2, 0),
        across_bar(3, 2, 1),
        across_bar(3, 3, 0),
        with_rest,
        other_string,
        cross_voice,
    ] {
        let index = FrettedTransitionIndex::new(project.score().unwrap(), project.timeline());
        assert_eq!(index.direction(note_id(1), note_id(2)), None);
        reject_edit(
            &mut open(&project),
            vec![connection(1, 2, Some(ShiftSlide))],
            0,
            Rejection::TransitionTarget,
        );
    }
}

#[test]
fn orphan_duplicate_and_reverse_relations_are_invalid_stored_structures() {
    let source = ordinary();
    let valid = FrettedTransition::new(note_id(1), note_id(2), ShiftSlide);
    let reversed = FrettedTransition::new(note_id(2), note_id(1), ShiftSlide);
    let orphan = FrettedTransition::new(note_id(1), note_id(50), ShiftSlide);
    let rival = FrettedTransition::new(note_id(1), note_id(2), HammerOn);
    let score = source.score().unwrap();
    for invalid in [
        vec![orphan],
        vec![reversed],
        vec![valid, valid],
        vec![valid, rival],
    ] {
        assert_eq!(
            Project::new(
                source.id(),
                source.timeline().clone(),
                Some(score.clone().with_transitions(invalid).unwrap())
            ),
            Err(StructureError::InvalidTransition)
        );
    }
    assert_eq!(
        score
            .clone()
            .with_transitions(vec![valid; Score::MAX_TRANSITIONS + 1]),
        Err(StructureError::TooManyTransitions)
    );
}

#[test]
fn native_placements_and_insertions_can_name_only_the_results_of_earlier_commands() {
    let source = ordinary();
    let insert = Command::InsertNote {
        voice: slot(NECK, 1),
        position: at(2, 0, 1),
        value: written(NoteValue::Quarter),
        input: NoteInput::Fret {
            fingering: fingering(1, 0),
            key: key(0),
        },
    };
    let place = Command::PlaceEvent {
        voice: slot(NECK, 1),
        measure: MeasureRef::Existing(bar(2)),
        offset: local(1, 1),
        value: written(NoteValue::Quarter),
        notes: vec![NoteContent::Fretted(FrettedNote::new(
            pitch(Step::G, 4),
            fingering(1, 3),
        ))],
        tremolo_bar_vibrato: None,
        pick_stroke: None,
        beat_text: None,
    };
    let link = |from, to| Command::SetTransition {
        from,
        to,
        kind: Some(HammerOn),
    };
    let made = commit(
        &source,
        vec![
            insert.clone(),
            place.clone(),
            link(
                NoteRef::Inserted(0),
                NoteRef::Placed {
                    command: 1,
                    tone: 0,
                },
            ),
        ],
    );
    let [edge] = transitions(&made.after) else {
        panic!("one new relation")
    };
    let guessed = link(
        NoteRef::Existing(edge.from()),
        NoteRef::Placed {
            command: 1,
            tone: 0,
        },
    );
    reject_edit(
        &mut open(&source),
        vec![insert.clone(), place.clone(), guessed],
        2,
        Rejection::UnknownNote(edge.from()),
    );
    reject_edit(
        &mut open(&source),
        vec![
            insert,
            place,
            link(
                NoteRef::Inserted(0),
                NoteRef::Placed {
                    command: 1,
                    tone: 1,
                },
            ),
        ],
        2,
        Rejection::NotPlacedNote {
            command: 1,
            tone: 1,
        },
    );
}

#[test]
fn replacement_clear_no_ops_and_rebases_respect_the_exact_quota() {
    // Two strings, four attacks per bar, three edges per voice. A separate
    // bar holds one relation whose copy can use exactly one free slot.
    let count = Score::MAX_TRANSITIONS.div_ceil(6) as u128;
    let copy_source = count + 1;
    let copy_target = count + 2;
    let copy_note = 1_000_000;
    let mut edges = Vec::new();
    let mut voices = Vec::new();
    let mut next = 1u128;
    for (number, low, high, octave) in [(1, Step::E, Step::G, 4), (2, Step::B, Step::D, 3)] {
        let mut events = Vec::new();
        for measure in 1..=count {
            let start = next;
            for (beat, fret) in [0, 3, 0, 3].into_iter().enumerate() {
                let (step, octave) = if fret == 0 { (low, octave) } else { (high, 4) };
                events.push(stopped(
                    next,
                    at(measure, beat as i64, 1),
                    NoteValue::Quarter,
                    &[(next, pitch(step, octave), number, fret)],
                ));
                next += 1;
            }
            edges.extend(
                (start..start + 3).map(|from| {
                    FrettedTransition::new(note_id(from), note_id(from + 1), ShiftSlide)
                }),
            );
        }
        if number == 1 {
            events.extend([
                stopped(
                    copy_note,
                    at(copy_source, 0, 1),
                    NoteValue::Quarter,
                    &[(copy_note, pitch(Step::E, 4), 1, 0)],
                ),
                stopped(
                    copy_note + 1,
                    at(copy_source, 1, 1),
                    NoteValue::Quarter,
                    &[(copy_note + 1, pitch(Step::G, 4), 1, 3)],
                ),
            ]);
        }
        voices.push(voice(number, events, vec![]));
    }
    let missing = edges[Score::MAX_TRANSITIONS - 1];
    edges.truncate(Score::MAX_TRANSITIONS - 1);
    edges.push(FrettedTransition::new(
        note_id(copy_note),
        note_id(copy_note + 1),
        ShiftSlide,
    ));
    let part = Part::new(
        part_id(GUITAR),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff(NECK, voices, Markings::default())],
    )
    .unwrap();
    let score = Score::new([part]).unwrap().with_transitions(edges).unwrap();
    let timeline = Timeline::new(plain_bars(copy_target)).unwrap();
    let index = FrettedTransitionIndex::for_window(&score, &timeline, &[bar(1)]);
    assert_eq!(index.direction(note_id(1), note_id(2)), Some(true));
    let index = FrettedTransitionIndex::for_window(&score, &timeline, &[bar(count)]);
    assert_eq!(index.direction(missing.from(), missing.to()), None);
    let source = Project::new(ordinary().id(), timeline, Some(score)).unwrap();
    let mut service = open(&source);
    let copy = copy_to(copy_target, &[copy_source]);
    let target = |measure| Target::Measures {
        part: part_id(GUITAR),
        measures: vec![bar(measure)],
    };
    let grant = service
        .grant_work(&WorkScope {
            read: vec![target(copy_source), target(copy_target)],
            edit: vec![target(copy_target)],
        })
        .unwrap();
    let mut delegate = service.work_delegate(grant);
    let work = delegate.open(Playability::Report).unwrap();
    assert_eq!(
        delegate.stage(work, WorkRevision::INITIAL, std::slice::from_ref(&copy)),
        Err(WorkError::Withheld)
    );
    assert_eq!(
        submit(&mut service, 60, edit(vec![copy.clone()])),
        Err(CommandError::Rejected {
            command: 0,
            reason: Rejection::InvalidStructure(Box::new(StructureError::TooManyTransitions))
        })
    );
    let missing_edit = |kind| Command::SetTransition {
        from: NoteRef::Existing(missing.from()),
        to: NoteRef::Existing(missing.to()),
        kind,
    };
    reject_edit(
        &mut service,
        vec![missing_edit(Some(ShiftSlide))],
        0,
        Rejection::TransitionTarget,
    );
    assert_eq!(
        accept(&mut service, 1, edit(vec![missing_edit(None)])).outcome,
        Outcome::Unchanged
    );
    assert_eq!(
        accept(
            &mut service,
            2,
            edit(vec![connection(1, 2, Some(ShiftSlide))])
        )
        .outcome,
        Outcome::Unchanged
    );
    accept(
        &mut service,
        3,
        edit(vec![connection(1, 2, Some(HammerOn))]),
    );
    assert_eq!(
        transitions(service.snapshot()).len(),
        Score::MAX_TRANSITIONS
    );
    assert_eq!(transitions(service.snapshot())[0].kind(), HammerOn);
    accept(&mut service, 4, edit(vec![connection(1, 2, None)]));
    assert_eq!(
        transitions(service.snapshot()).len(),
        Score::MAX_TRANSITIONS - 1
    );
    let reviewed = proposed(&accept(&mut service, 5, propose(vec![copy])));
    accept(&mut service, 6, edit(vec![missing_edit(Some(LegatoSlide))]));
    assert_eq!(service.changed(reviewed), Ok(vec![]));
    let live = service.snapshot().clone();
    assert_eq!(
        approve(&mut service, 7, reviewed),
        Err(CommandError::Invalid(StructureError::TooManyTransitions))
    );
    assert_eq!(service.snapshot(), &live);
    assert!(service.proposal(reviewed).is_some());
    assert_eq!(
        transitions(service.snapshot()).len(),
        Score::MAX_TRANSITIONS
    );
    assert!(
        transitions(service.snapshot()).contains(&FrettedTransition::new(
            missing.from(),
            missing.to(),
            LegatoSlide
        ))
    );
}

#[test]
fn an_ambiguous_string_does_not_disqualify_an_independent_pair() {
    for crowded in [1, 2] {
        let chord = |id, beat, stops: &[(u128, SpelledPitch, u8, u8)]| {
            let mut stops = stops.to_vec();
            if id == crowded {
                stops.push((50, pitch(Step::F, 4), 1, 1));
            }
            stopped(id, at(1, beat, 1), NoteValue::Quarter, &stops)
        };
        let source = from_events(vec![
            chord(
                1,
                0,
                &[(1, pitch(Step::E, 4), 1, 0), (3, pitch(Step::B, 3), 2, 0)],
            ),
            chord(
                2,
                1,
                &[(2, pitch(Step::G, 4), 1, 3), (4, pitch(Step::D, 4), 2, 3)],
            ),
        ]);
        assert!(!source.diagnostics().is_empty());
        let index = FrettedTransitionIndex::new(source.score().unwrap(), source.timeline());
        assert_eq!(index.direction(note_id(1), note_id(2)), None);
        assert_eq!(index.direction(note_id(3), note_id(4)), Some(true));
        reject_edit(
            &mut open(&source),
            vec![connection(1, 2, Some(ShiftSlide))],
            0,
            Rejection::TransitionTarget,
        );
        assert_eq!(
            transitions(&commit(&source, vec![connection(3, 4, Some(ShiftSlide))]).after).len(),
            1
        );
    }
}

#[test]
fn retuning_can_preserve_a_pair_or_fail_atomically_when_it_requires_two_strings() {
    let source = with_transition(&ordinary(), HammerOn);
    let retune = |open, policy| {
        let instrument = FrettedInstrument::guitar(
            Tuning::new([
                open,
                pitch(Step::B, 3),
                pitch(Step::G, 3),
                pitch(Step::D, 3),
                pitch(Step::A, 2),
                pitch(Step::E, 2),
            ])
            .unwrap(),
            Fret::new(22),
            Capo::NONE,
        )
        .unwrap();
        Command::RetunePart {
            part: part_id(GUITAR),
            instrument,
            policy,
        }
    };
    let adjusted = commit(
        &source,
        vec![retune(
            pitch(Step::D, 4),
            RetunePolicy::PreserveFrets {
                fallback_key: key(0),
            },
        )],
    )
    .after;
    assert_eq!(transitions(&adjusted), transitions(&source));
    assert_eq!(adjusted.describe_note(note_id(1)).unwrap().midi(), Some(62));
    assert_eq!(adjusted.describe_note(note_id(2)).unwrap().midi(), Some(65));
    assert_invalid_edit(
        &source,
        vec![retune(
            pitch(Step::F, 4),
            RetunePolicy::PreservePitches {
                choices: vec![RetuneChoice {
                    note: note_id(1),
                    string: StringNumber::new(2).unwrap(),
                }],
            },
        )],
    );
}

#[test]
fn scoped_copy_moves_the_internal_relation_only_when_the_source_cell_is_readable() {
    let source = with_transition(&ordinary(), HammerOn);
    let mut service = open(&source);
    let read = |measure| Target::Measures {
        part: part_id(GUITAR),
        measures: vec![bar(measure)],
    };
    let copy = copy_to(2, &[1]);
    let hidden = service
        .grant_work(&WorkScope {
            read: vec![read(2)],
            edit: vec![read(2)],
        })
        .unwrap();
    let mut delegate = service.work_delegate(hidden);
    let work = delegate.open(Playability::Report).unwrap();
    assert_eq!(
        delegate.stage(work, WorkRevision::INITIAL, std::slice::from_ref(&copy)),
        Err(WorkError::OutOfScope { command: 0 })
    );
    let visible = service
        .grant_work(&WorkScope {
            read: vec![read(1), read(2)],
            edit: vec![read(2)],
        })
        .unwrap();
    let mut delegate = service.work_delegate(visible);
    let work = delegate.open(Playability::Report).unwrap();
    let revision = delegate
        .stage(work, WorkRevision::INITIAL, &[copy])
        .unwrap();
    let staged = delegate.view(Some(work)).unwrap();
    assert_eq!(staged.transitions.len(), 2);
    assert_eq!(staged.transitions[0], transitions(&source)[0]);
    assert_eq!(staged.transitions[1].kind(), HammerOn);
    assert_ne!(staged.transitions[1].from(), staged.transitions[0].from());
    let change = service.work(work).unwrap().changes()[0].id();
    let proposal = service
        .work_delegate(visible)
        .select(work, revision, &[change])
        .unwrap();
    approve(&mut service, 1, proposal).unwrap();
    assert_eq!(transitions(service.snapshot()), staged.transitions);
}

fn scoped_transition_work(service: &mut CommandService) -> (GrantId, WorkVersionId) {
    let target = Target::Measures {
        part: part_id(GUITAR),
        measures: vec![bar(1)],
    };
    let grant = service
        .grant_work(&WorkScope {
            read: vec![target.clone()],
            edit: vec![target],
        })
        .unwrap();
    let work = service
        .work_delegate(grant)
        .open(Playability::Report)
        .unwrap();
    (grant, work)
}

fn stage_refret(note: u128, fret: u8) -> Command {
    Command::ChangeFret {
        note: note_id(note),
        fingering: fingering(1, fret),
        key: key(0),
    }
}

fn target_bars(measures: &[u128]) -> Target {
    Target::Measures {
        part: part_id(GUITAR),
        measures: measures.iter().copied().map(bar).collect(),
    }
}

#[test]
fn scoped_boundary_edits_need_both_reads_and_both_writes_only_for_changed_edges() {
    let marked = with_transition(&across_bar(3, 2, 0), HammerOn);
    for (reads, edits) in [(&[2][..], &[2][..]), (&[1, 2], &[2]), (&[1, 2], &[1, 2])] {
        let both_readable = reads.len() == 2;
        let mut service = open(&marked);
        let grant = service
            .grant_work(&WorkScope {
                read: vec![target_bars(reads)],
                edit: vec![target_bars(edits)],
            })
            .unwrap();
        let mut delegate = service.work_delegate(grant);
        assert_eq!(
            delegate.view(None).unwrap().transitions.len(),
            usize::from(both_readable)
        );
        let work = delegate.open(Playability::Report).unwrap();
        let refret = delegate.stage(work, WorkRevision::INITIAL, &[stage_refret(2, 4)]);
        if both_readable {
            let revision = refret.unwrap();
            let change = &service.work(work).unwrap().changes()[0];
            assert_eq!(change.effect().writes, [cell(slot(NECK, 1), 2)]);
            assert!(change.effect().reads.contains(&cell(slot(NECK, 1), 1)));
            let id = change.id();
            let proposal = service
                .work_delegate(grant)
                .select(work, revision, &[id])
                .unwrap();
            approve(&mut service, 1, proposal).unwrap();
            assert_eq!(transitions(service.snapshot()), transitions(&marked));
        } else {
            assert_eq!(refret, Err(WorkError::Withheld));
        }

        let mut delegate = service.work_delegate(grant);
        let work = delegate.open(Playability::Report).unwrap();
        let delete = delegate.stage(
            work,
            WorkRevision::INITIAL,
            &[Command::DeleteNote { note: note_id(2) }],
        );
        if edits.len() == 2 {
            delete.unwrap();
            assert!(delegate.view(Some(work)).unwrap().transitions.is_empty());
        } else if both_readable {
            assert_eq!(
                delete,
                Err(WorkError::from(CommandError::OutOfScope {
                    grant,
                    dependency: cell(slot(NECK, 1), 1),
                }))
            );
        } else {
            assert_eq!(delete, Err(WorkError::Withheld));
        }
    }
}

#[test]
fn narrowing_a_grant_rechecks_the_read_only_boundary_partner() {
    let marked = with_transition(&across_bar(3, 2, 0), HammerOn);
    let mut service = open(&marked);
    let grant = service
        .grant_work(&WorkScope {
            read: vec![target_bars(&[1, 2])],
            edit: vec![target_bars(&[2])],
        })
        .unwrap();
    let mut delegate = service.work_delegate(grant);
    let work = delegate.open(Playability::Report).unwrap();
    let revision = delegate
        .stage(work, WorkRevision::INITIAL, &[stage_refret(2, 4)])
        .unwrap();
    let id = service.work(work).unwrap().changes()[0].id();
    service
        .narrow_grant(
            grant,
            &WorkScope {
                read: vec![target_bars(&[2])],
                edit: vec![target_bars(&[2])],
            },
        )
        .unwrap();
    assert_eq!(
        service.work_delegate(grant).select(work, revision, &[id]),
        Err(WorkError::Withheld)
    );
}

#[test]
fn scoped_boundary_copy_needs_source_reads_and_cannot_overwrite_a_hidden_link() {
    let mut notes = boundary_tones(at(1, 3, 1), at(2, 0, 1));
    notes.push(stopped(
        3,
        at(3, 0, 1),
        NoteValue::Quarter,
        &[(3, pitch(Step::E, 4), 1, 0)],
    ));
    let plain = project(
        Timeline::new(plain_bars(6)).unwrap(),
        vec![guitar(notes, vec![])],
        vec![],
    );
    let marked = with_transition(&plain, HammerOn);
    let mut service = open(&marked);
    let grant = service
        .grant_work(&WorkScope {
            read: vec![target_bars(&[1, 2])],
            edit: vec![target_bars(&[4, 5])],
        })
        .unwrap();
    let mut delegate = service.work_delegate(grant);
    let work = delegate.open(Playability::Report).unwrap();
    let revision = delegate
        .stage(work, WorkRevision::INITIAL, &[copy_to(4, &[1, 2])])
        .unwrap();
    assert_eq!(
        delegate.view(Some(work)).unwrap().transitions,
        transitions(&marked)
    );
    let change = &service.work(work).unwrap().changes()[0];
    let destination = [cell(slot(NECK, 1), 4), cell(slot(NECK, 1), 5)];
    assert_eq!(change.effect().writes, destination);
    assert!(
        destination
            .iter()
            .all(|cell| change.effect().reads.contains(cell))
    );
    let CommandResult::MeasuresCopied { notes, .. } = &change.results()[0] else {
        panic!("copy result")
    };
    let copied = FrettedTransition::new(notes[0], notes[1], HammerOn);
    let id = change.id();
    let proposal = service
        .work_delegate(grant)
        .select(work, revision, &[id])
        .unwrap();
    accept(&mut service, 1, edit(vec![stage_refret(3, 1)]));
    approve(&mut service, 2, proposal).unwrap();
    let links = [transitions(&marked)[0], copied];
    assert_eq!(transitions(service.snapshot()), &links);
    assert_eq!(
        service
            .snapshot()
            .describe_note(note_id(3))
            .unwrap()
            .fingering(),
        Some(fingering(1, 1))
    );

    for read in [&[5, 6][..], &[4, 5, 6]] {
        let grant = service
            .grant_work(&WorkScope {
                read: vec![target_bars(read)],
                edit: vec![target_bars(&[4, 5])],
            })
            .unwrap();
        let mut delegate = service.work_delegate(grant);
        let work = delegate.open(Playability::Report).unwrap();
        let overwrite = delegate.stage(work, WorkRevision::INITIAL, &[copy_to(5, &[6])]);
        if read.len() == 2 {
            assert_eq!(overwrite, Err(WorkError::Withheld));
        } else {
            let revision = overwrite.unwrap();
            let change = &service.work(work).unwrap().changes()[0];
            assert!(
                destination
                    .iter()
                    .all(|cell| change.effect().writes.contains(cell))
            );
            let id = change.id();
            let proposal = service
                .work_delegate(grant)
                .select(work, revision, &[id])
                .unwrap();
            approve(&mut service, 3, proposal).unwrap();
            assert_eq!(transitions(service.snapshot()), transitions(&marked));
            accept(&mut service, 4, Action::Undo);
            assert_eq!(transitions(service.snapshot()), &links);
        }
    }
}

#[test]
fn transition_partners_count_toward_the_expanded_read_budget() {
    let notes = (1..=259).map(|id| {
        let (beat, step, fret) = if matches!(id, 1 | 258) {
            (3, Step::E, 0)
        } else {
            (0, Step::G, 3)
        };
        stopped(
            id,
            at(id, beat, 1),
            NoteValue::Quarter,
            &[(id, pitch(step, 4), 1, fret)],
        )
    });
    let mut voices = vec![voice(1, notes.collect(), vec![])];
    voices.extend((2..=255).map(|number| voice(number, vec![], vec![])));
    let part = Part::new(
        part_id(GUITAR),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff(NECK, voices, Markings::default())],
    )
    .unwrap();
    let plain = project(Timeline::new(plain_bars(259)).unwrap(), vec![part], vec![]);
    let one_link = with_transition(&plain, HammerOn);
    let two_links = commit(&one_link, vec![connection(258, 259, Some(HammerOn))]).after;
    let commands = || {
        (2..=258)
            .map(|id| stage_refret(id, if id == 258 { 1 } else { 4 }))
            .collect()
    };
    let (reads, writes) = facts(&one_link, commands());
    // The edits reach 257 bars in a 255-voice part. The read-only partner
    // adds just its cell, not the other 254 voices in its measure.
    let cells = reads
        .iter()
        .filter(|fact| matches!(fact, Dependency::Cell { .. }));
    assert_eq!(cells.count(), 65_536);
    assert!(reads.contains(&cell(slot(NECK, 1), 1)));
    assert!(!reads.contains(&Dependency::Document));
    assert!(!writes.contains(&cell(slot(NECK, 1), 1)));

    let (reads, compact_writes) = facts(&two_links, commands());
    assert_eq!(reads, HashSet::from([Dependency::Document]));
    assert_eq!(compact_writes, writes);
}

#[test]
fn opposite_boundary_edits_keep_work_and_proposals_stale_after_undo() {
    let marked = with_transition(&across_bar(3, 2, 0), HammerOn);
    let cases = [
        (Command::DeleteNote { note: note_id(2) }, 1, 1, 1, true),
        (copy_to(2, &[3]), 1, 1, 1, true),
        (stage_refret(1, 1), 2, 2, 4, false),
    ];
    for (command, partner_bar, partner_note, fret, changes_edge) in cases {
        let mut service = open(&marked);
        let grant = service
            .grant_work(&WorkScope {
                read: vec![target_bars(&[1, 2, 3])],
                edit: vec![target_bars(&[1, 2, 3])],
            })
            .unwrap();
        let mut delegate = service.work_delegate(grant);
        let work = delegate.open(Playability::Report).unwrap();
        let revision = delegate
            .stage(work, WorkRevision::INITIAL, std::slice::from_ref(&command))
            .unwrap();
        let change = &service.work(work).unwrap().changes()[0];
        let partner = cell(slot(NECK, 1), partner_bar);
        assert!(change.effect().reads.contains(&partner));
        assert_eq!(change.effect().writes.contains(&partner), changes_edge);
        let id = change.id();
        let proposal = service
            .work_delegate(grant)
            .select(work, revision, &[id])
            .unwrap();

        accept(
            &mut service,
            1,
            edit(vec![stage_refret(partner_note, fret)]),
        );
        for operation in [2, 4] {
            assert_eq!(service.changed(proposal), Ok(vec![partner]));
            assert_eq!(
                service.work_delegate(grant).select(work, revision, &[id]),
                Err(WorkError::BaseChanged {
                    work,
                    changed: vec![partner]
                })
            );
            assert_eq!(
                approve(&mut service, operation, proposal),
                Err(CommandError::StaleProposal {
                    proposal,
                    changed: vec![partner]
                })
            );
            if operation == 2 {
                accept(&mut service, 3, Action::Undo);
                assert_eq!(service.snapshot(), &marked);
            }
        }
    }
}

#[test]
fn disjoint_bar_edits_rebase_a_boundary_removal_and_independent_chain_ends() {
    let mut notes = boundary_tones(at(1, 3, 1), at(2, 0, 1));
    notes[1] = stopped(
        2,
        at(2, 0, 1),
        NoteValue::Whole,
        &[(2, pitch(Step::G, 4), 1, 3)],
    );
    notes.push(stopped(
        3,
        at(3, 0, 1),
        NoteValue::Quarter,
        &[(3, pitch(Step::E, 4), 1, 0)],
    ));
    let marked = commit(
        &from_events(notes),
        vec![
            connection(1, 2, Some(HammerOn)),
            connection(2, 3, Some(PullOff)),
        ],
    )
    .after;
    let mut service = open(&marked);
    let left = proposed(&accept(&mut service, 1, propose(vec![stage_refret(1, 1)])));
    accept(&mut service, 2, edit(vec![stage_refret(3, 1)]));
    assert_eq!(service.changed(left), Ok(vec![]));
    approve(&mut service, 3, left).unwrap();
    assert_eq!(transitions(service.snapshot()), transitions(&marked));
    for id in [1, 3] {
        assert_eq!(
            service
                .snapshot()
                .describe_note(note_id(id))
                .unwrap()
                .fingering(),
            Some(fingering(1, 1))
        );
    }

    let mut service = open(&marked);
    let remove = proposed(&accept(
        &mut service,
        1,
        propose(vec![Command::DeleteNote { note: note_id(1) }]),
    ));
    accept(&mut service, 2, edit(vec![stage_refret(3, 2)]));
    assert_eq!(service.changed(remove), Ok(vec![]));
    approve(&mut service, 3, remove).unwrap();
    assert_eq!(
        transitions(service.snapshot()),
        &[FrettedTransition::new(note_id(2), note_id(3), PullOff)]
    );
    assert_eq!(
        service
            .snapshot()
            .describe_note(note_id(3))
            .unwrap()
            .fingering(),
        Some(fingering(1, 2))
    );
    accept(&mut service, 4, Action::Undo);
    assert_eq!(transitions(service.snapshot()), transitions(&marked));
    assert!(service.snapshot().describe_note(note_id(1)).is_some());

    let (grant, work) = {
        let grant = service
            .grant_work(&WorkScope {
                read: vec![target_bars(&[1, 2, 3])],
                edit: vec![target_bars(&[1, 3])],
            })
            .unwrap();
        let work = service
            .work_delegate(grant)
            .open(Playability::Report)
            .unwrap();
        (grant, work)
    };
    let mut delegate = service.work_delegate(grant);
    let first = delegate
        .stage(work, WorkRevision::INITIAL, &[stage_refret(1, 1)])
        .unwrap();
    let second = delegate.stage(work, first, &[stage_refret(3, 1)]).unwrap();
    let right = &service.work(work).unwrap().changes()[1];
    assert!(right.requires().is_empty());
    let id = right.id();
    let proposal = service
        .work_delegate(grant)
        .select(work, second, &[id])
        .unwrap();
    approve(&mut service, 5, proposal).unwrap();
    assert_eq!(transitions(service.snapshot()), transitions(&marked));
}

#[test]
fn transition_footprint_keeps_both_endpoints_as_prerequisites_after_removal() {
    let mut notes = tones(1, pitch(Step::G, 4));
    notes.push(stopped(
        3,
        at(1, 2, 1),
        NoteValue::Quarter,
        &[(3, pitch(Step::B, 4), 1, 7)],
    ));
    let source = with_transition(&from_events(notes), ShiftSlide);
    for (removed, surviving, new_fret) in [(1, 2, 0), (2, 1, 3)] {
        for follow in [
            stage_refret(surviving, new_fret),
            Command::DeleteNote {
                note: note_id(surviving),
            },
        ] {
            let mut service = open(&source);
            let (grant, work) = scoped_transition_work(&mut service);
            let mut delegate = service.work_delegate(grant);
            let remove = Command::DeleteNote {
                note: note_id(removed),
            };
            let first_rev = delegate
                .stage(work, WorkRevision::INITIAL, &[remove])
                .unwrap();
            let next_rev = delegate.stage(work, first_rev, &[follow]).unwrap();
            let final_rev = delegate
                .stage(work, next_rev, &[stage_refret(3, 8)])
                .unwrap();
            let work_version = service.work(work).unwrap();
            let ids: Vec<_> = work_version
                .changes()
                .iter()
                .map(|change| change.id())
                .collect();
            let [first, second, unrelated] = ids[..] else {
                panic!("three effective changes")
            };
            let mut delegate = service.work_delegate(grant);
            assert_eq!(
                delegate.select(work, final_rev, &[second]),
                Err(WorkError::MissingPrerequisites {
                    change: second,
                    missing: vec![first]
                })
            );
            delegate.select(work, final_rev, &[unrelated]).unwrap();
            let accepted = delegate.select(work, final_rev, &[first, second]).unwrap();
            approve(&mut service, 1, accepted).unwrap();
            assert!(transitions(service.snapshot()).is_empty());
            assert!(service.snapshot().describe_note(note_id(removed)).is_none());
            assert_eq!(
                service
                    .snapshot()
                    .describe_note(note_id(3))
                    .unwrap()
                    .fingering(),
                Some(fingering(1, 7))
            );
        }
    }
}

#[test]
fn transition_footprint_orders_separate_refrets_that_keep_the_same_relation() {
    let source = from_events(vec![
        stopped(
            1,
            at(1, 0, 1),
            NoteValue::Quarter,
            &[(
                1,
                SpelledPitch::new(Step::F, Alteration::Sharp, 4).unwrap(),
                1,
                2,
            )],
        ),
        stopped(
            2,
            at(1, 1, 1),
            NoteValue::Quarter,
            &[(
                2,
                SpelledPitch::new(Step::G, Alteration::Sharp, 4).unwrap(),
                1,
                4,
            )],
        ),
    ]);
    let marked = with_transition(&source, HammerOn);
    let mut service = open(&marked);
    let (grant, work) = scoped_transition_work(&mut service);
    let mut delegate = service.work_delegate(grant);
    let first_rev = delegate
        .stage(work, WorkRevision::INITIAL, &[stage_refret(1, 0)])
        .unwrap();
    let second_rev = delegate
        .stage(work, first_rev, &[stage_refret(2, 1)])
        .unwrap();
    let candidate = delegate.view(Some(work)).unwrap();
    assert_eq!(candidate.transitions, transitions(&marked));
    let work_version = service.work(work).unwrap();
    let first = work_version.changes()[0].id();
    let second = work_version.changes()[1].id();
    let mut delegate = service.work_delegate(grant);
    assert_eq!(
        delegate.select(work, second_rev, &[second]),
        Err(WorkError::MissingPrerequisites {
            change: second,
            missing: vec![first]
        })
    );
    let both = delegate.select(work, second_rev, &[first, second]).unwrap();
    approve(&mut service, 1, both).unwrap();
    assert_eq!(transitions(service.snapshot()), transitions(&marked));
    assert_eq!(
        service.snapshot().describe_note(note_id(1)).unwrap().midi(),
        Some(64)
    );
    assert_eq!(
        service.snapshot().describe_note(note_id(2)).unwrap().midi(),
        Some(65)
    );
}

#[test]
fn transition_footprint_leaves_refrets_with_an_unmodified_shared_partner_independent() {
    let source = from_events(vec![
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
            &[(2, pitch(Step::G, 4), 1, 3)],
        ),
        stopped(
            3,
            at(1, 2, 1),
            NoteValue::Quarter,
            &[(3, pitch(Step::A, 4), 1, 5)],
        ),
    ]);
    let marked = commit(
        &source,
        vec![
            connection(1, 2, Some(HammerOn)),
            connection(2, 3, Some(HammerOn)),
        ],
    )
    .after;
    let mut service = open(&marked);
    let (grant, work) = scoped_transition_work(&mut service);
    let mut delegate = service.work_delegate(grant);
    let first = delegate
        .stage(work, WorkRevision::INITIAL, &[stage_refret(1, 1)])
        .unwrap();
    let second = delegate.stage(work, first, &[stage_refret(3, 6)]).unwrap();
    let right = service.work(work).unwrap().changes()[1].id();
    let proposal = service
        .work_delegate(grant)
        .select(work, second, &[right])
        .unwrap();
    approve(&mut service, 1, proposal).unwrap();
    assert_eq!(transitions(service.snapshot()), transitions(&marked));
    assert_eq!(
        service.snapshot().describe_note(note_id(1)).unwrap().midi(),
        Some(64)
    );
    assert_eq!(
        service.snapshot().describe_note(note_id(3)).unwrap().midi(),
        Some(70)
    );
}

#[test]
fn marked_counted_form_preserves_a_transition_on_every_visit() {
    let source = from_events(vec![
        stopped(
            1,
            at(1, 3, 1),
            NoteValue::Quarter,
            &[(1, pitch(Step::E, 4), 1, 0)],
        ),
        stopped(
            2,
            at(2, 0, 1),
            NoteValue::Quarter,
            &[(2, pitch(Step::G, 4), 1, 3)],
        ),
    ]);
    let linked = with_transition(&source, HammerOn);
    let timeline = linked
        .timeline()
        .clone()
        .with_form([bar(1), bar(2), bar(1), bar(2), bar(3)])
        .unwrap()
        .with_repeat_markers([
            RepeatMarker::new(bar(1), BarlineStart::RepeatStart, BarlineEnd::Normal, None),
            RepeatMarker::new(
                bar(2),
                BarlineStart::Normal,
                BarlineEnd::RepeatEnd {
                    times: RepeatCount::TWICE,
                },
                None,
            ),
        ])
        .unwrap();
    let rebuilt = Project::new(linked.id(), timeline, linked.score().cloned()).unwrap();
    assert_eq!(transitions(&rebuilt), transitions(&linked));
}

#[test]
fn safe_crossed_links_can_be_authored_before_or_after_repeating_inserted_bars() {
    let source = from_events(vec![]);
    let inserted = commit(
        &source,
        vec![insert_bar(Some(bar(2)), MeasureFormPlacement::InForm)],
    )
    .after;
    let between = inserted.timeline().measures()[1].id();
    assert!(between.to_bytes() > bar(2).to_bytes());
    let source = project(
        inserted.timeline().clone(),
        vec![guitar(
            vec![
                stopped(
                    1,
                    at(1, 3, 1),
                    NoteValue::Quarter,
                    &[(1, pitch(Step::E, 4), 1, 0)],
                ),
                stopped(
                    2,
                    MeasurePosition::new(between, LocalOffset::ZERO),
                    NoteValue::Quarter,
                    &[(2, pitch(Step::G, 4), 1, 3)],
                ),
                stopped(
                    3,
                    MeasurePosition::new(between, local(3, 1)),
                    NoteValue::Quarter,
                    &[(3, pitch(Step::G, 4), 1, 3)],
                ),
                stopped(
                    4,
                    at(2, 0, 1),
                    NoteValue::Quarter,
                    &[(4, pitch(Step::E, 4), 1, 0)],
                ),
            ],
            vec![],
        )],
        vec![],
    );
    let repeat = Command::SetRepeatSection {
        replace: None,
        section: Some(RepeatSection {
            start: bar(1),
            kind: RepeatSectionKind::Counted {
                end: bar(2),
                times: RepeatCount::TWICE,
            },
        }),
    };
    let links = edit(vec![
        connection(1, 2, Some(HammerOn)),
        connection(3, 4, Some(PullOff)),
    ]);
    let mut before = open(&source);
    let mut after = open(&source);
    accept(&mut before, 1, links.clone());
    accept(&mut before, 2, edit(vec![repeat.clone()]));
    accept(&mut after, 1, edit(vec![repeat]));
    let marked = after.snapshot().clone();
    let index = |measures: &[MeasureId]| {
        FrettedTransitionIndex::for_window(marked.score().unwrap(), marked.timeline(), measures)
    };
    assert_eq!(
        index(&[between, bar(1)]).direction(note_id(1), note_id(2)),
        Some(true)
    );
    assert_eq!(
        index(&[bar(2), between]).direction(note_id(3), note_id(4)),
        Some(false)
    );
    assert_eq!(index(&[between]).direction(note_id(1), note_id(2)), None);
    assert_eq!(index(&[between]).direction(note_id(3), note_id(4)), None);
    accept(&mut after, 2, links);
    assert_eq!(before.snapshot(), after.snapshot());
    assert_eq!(transitions(after.snapshot()).len(), 2);
    accept(&mut after, 3, Action::Undo);
    assert_eq!(after.snapshot(), &marked);
}

#[test]
fn first_ending_and_first_entry_seams_refuse_transitions_without_a_partial_change() {
    let source = from_events(vec![
        stopped(
            1,
            at(1, 3, 1),
            NoteValue::Quarter,
            &[(1, pitch(Step::E, 4), 1, 0)],
        ),
        stopped(
            2,
            at(2, 0, 1),
            NoteValue::Quarter,
            &[(2, pitch(Step::G, 4), 1, 3)],
        ),
    ]);
    let linked = with_transition(&source, HammerOn);
    let sections = [
        RepeatSection {
            start: bar(1),
            kind: RepeatSectionKind::Alternate {
                first: bar(2),
                second: bar(3),
                last: bar(3),
            },
        },
        RepeatSection {
            start: bar(2),
            kind: RepeatSectionKind::Counted {
                end: bar(3),
                times: RepeatCount::TWICE,
            },
        },
    ];
    for section in sections {
        let repeat = Command::SetRepeatSection {
            replace: None,
            section: Some(section),
        };
        assert_invalid_edit(&linked, vec![repeat.clone()]);
        let marked = commit(&source, vec![repeat]).after;
        let index = FrettedTransitionIndex::for_voice(
            marked.score().unwrap(),
            marked.timeline(),
            slot(NECK, 1),
        );
        assert_eq!(index.direction(note_id(1), note_id(2)), None);
        reject_edit(
            &mut open(&marked),
            vec![connection(1, 2, Some(HammerOn))],
            0,
            Rejection::TransitionTarget,
        );
    }
}

#[test]
fn ties_traverse_available_joins_and_prevent_conversion_when_every_join_is_lost() {
    let tones = [
        stopped(
            11,
            at(1, 3, 1),
            NoteValue::Quarter,
            &[(11, pitch(Step::E, 4), 1, 0)],
        ),
        stopped(
            21,
            at(2, 0, 1),
            NoteValue::Quarter,
            &[(21, pitch(Step::E, 4), 1, 0)],
        ),
        stopped(
            22,
            at(2, 3, 1),
            NoteValue::Quarter,
            &[(22, pitch(Step::E, 4), 1, 0)],
        ),
        stopped(
            31,
            at(3, 0, 1),
            NoteValue::Quarter,
            &[(31, pitch(Step::E, 4), 1, 0)],
        ),
    ];
    let source = project(
        Timeline::new(plain_bars(3)).unwrap(),
        vec![guitar(tones.to_vec(), vec![])],
        vec![Tie::new(note_id(11), note_id(21))],
    );
    let counted = Command::SetRepeatSection {
        replace: None,
        section: Some(RepeatSection {
            start: bar(2),
            kind: RepeatSectionKind::Counted {
                end: bar(3),
                times: RepeatCount::TWICE,
            },
        }),
    };
    let marked = commit(&source, vec![counted]).after;
    assert_eq!(marked.score(), source.score());
    let playback = marked.playback(SampleRate::new(48_000).unwrap()).unwrap();
    let tied_target_attacks: Vec<_> = playback
        .events()
        .iter()
        .filter_map(|item| match item {
            PlaybackEvent::Attack {
                note,
                occurrence,
                frame,
                ..
            } if *note == note_id(21) => Some((occurrence.pass(), frame.get())),
            _ => None,
        })
        .collect();
    assert_eq!(tied_target_attacks, [(2, 288_000)]);

    let source = project(
        Timeline::new(plain_bars(3)).unwrap(),
        vec![guitar(tones.to_vec(), vec![])],
        vec![Tie::new(note_id(22), note_id(31))],
    );
    let alternate = Command::SetRepeatSection {
        replace: None,
        section: Some(RepeatSection {
            start: bar(1),
            kind: RepeatSectionKind::Alternate {
                first: bar(2),
                second: bar(3),
                last: bar(3),
            },
        }),
    };
    let mut service = open(&source);
    assert_eq!(
        submit(&mut service, 1, edit(vec![alternate])),
        Err(CommandError::Invalid(StructureError::InvalidTieAdjacency {
            from: note_id(22),
            to: note_id(31)
        }))
    );
    assert_eq!(service.snapshot(), &source);
    assert_eq!(service.undo_stack().len(), 0);
}
