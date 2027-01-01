//! A bend belongs to one stopped tone and retains its exact written curve.

use super::vibrato::{assemble, guitar, reject_edit};
use super::*;

const RISE: [[u8; 2]; 3] = [[0, 0], [50, 4], [100, 4]];
const LATE_RISE: [[u8; 2]; 3] = [[0, 0], [80, 4], [100, 4]];

fn set_bend(note: u128, bend: Option<FrettedBend>) -> Command {
    Command::SetBend {
        note: note_id(note),
        bend,
    }
}

fn unisons() -> Project {
    let chord = stopped(
        1,
        at(1, 0, 1),
        NoteValue::Quarter,
        &[(1, pitch(Step::G, 4), 1, 3), (2, pitch(Step::G, 4), 2, 8)],
    );
    project(
        Timeline::new(plain_bars(2)).unwrap(),
        vec![guitar(vec![chord], vec![])],
        vec![],
    )
}

#[test]
fn bend_of_one_unison_preserves_both_stops_and_written_attacks() {
    let start = unisons();
    let rate = SampleRate::new(48_000).unwrap();
    let curve = FrettedBend::new(&RISE).unwrap();
    let mut service = open(&start);
    let receipt = accept(&mut service, 1, edit(vec![set_bend(1, Some(curve))]));
    let Outcome::Edited {
        region, results, ..
    } = receipt.outcome
    else {
        panic!("applying a bend must change the document");
    };
    assert_eq!(region, [span(slot(NECK, 1), 1, r(0, 1), r(1, 1))]);
    assert_eq!(results, [CommandResult::BendChanged { note: note_id(1) }]);
    let changed = service.snapshot();
    let first = changed.describe_note(note_id(1)).unwrap();
    let second = changed.describe_note(note_id(2)).unwrap();
    assert_eq!(first.bend().unwrap().points(), RISE);
    assert_eq!(first.fingering(), Some(fingering(1, 3)));
    assert_eq!(second.fingering(), Some(fingering(2, 8)));
    assert_eq!(first.midi(), Some(67));
    assert_eq!(second.midi(), Some(67));
    assert_eq!(first.written(), Some(pitch(Step::G, 5)));
    assert_eq!(first.position, at(1, 0, 1));
    assert_eq!(first.end, local(1, 1));
    assert_eq!(second.bend(), None);
    assert_eq!(
        first.attack(),
        start.describe_note(note_id(1)).unwrap().attack()
    );
    assert_eq!(second, start.describe_note(note_id(2)).unwrap());
    assert_eq!(
        changed.playback(rate).unwrap().events(),
        start.playback(rate).unwrap().events()
    );
}

#[test]
fn bend_rejects_an_open_string_without_clearing_it() {
    let start = unisons();
    let open_string = Command::ChangeFret {
        note: note_id(1),
        fingering: fingering(1, 0),
        key: key(0),
    };
    let curve = FrettedBend::new(&RISE).unwrap();
    reject_edit(
        &mut open(&start),
        vec![open_string, set_bend(1, Some(curve))],
        1,
        Rejection::Note(EditError::InvalidBendTarget(note_id(1))),
    );
}

#[test]
fn curved_rises_releases_and_prebends_retain_each_authored_point() {
    let pre_bend = [[0, 4], [100, 4]];
    let release = [[0, 4], [100, 0]];
    let bend_and_release = [[0, 0], [5, 12], [80, 0], [100, 1]];
    for points in [
        RISE.as_slice(),
        LATE_RISE.as_slice(),
        &pre_bend,
        &release,
        &bend_and_release,
    ] {
        let curve = FrettedBend::new(points).unwrap();
        assert_eq!(curve.points(), points);
        assert_eq!(curve, FrettedBend::new(curve.points()).unwrap());
    }
    assert_ne!(FrettedBend::new(&RISE), FrettedBend::new(&LATE_RISE));
    for invalid in [
        [].as_slice(),
        &[[0, 4]],
        &[[0, 0], [10, 4], [20, 4], [30, 4], [100, 4]],
        &[[1, 0], [100, 4]],
        &[[0, 0], [101, 4]],
        &[[0, 0], [100, 4], [100, 0]],
        &[[0, 0], [20, 4], [10, 4], [100, 4]],
        &[[0, 4], [101, 0], [100, 0]],
        &[[0, 0], [100, 13]],
        &[[0, 0], [50, 0], [100, 0]],
    ] {
        assert_eq!(
            FrettedBend::new(invalid),
            Err(ValueError::InvalidFrettedBend)
        );
    }
}

#[test]
fn changes_with_equal_end_heights_and_explicit_clear_have_exact_history() {
    let start = unisons();
    let mut service = open(&start);
    let first = FrettedBend::new(&RISE).unwrap();
    let second = FrettedBend::new(&LATE_RISE).unwrap();
    let original = Request {
        project: start.id(),
        session: service.session(),
        operation: OperationId::new(1).unwrap(),
        expected: Revision::INITIAL,
        action: edit(vec![set_bend(1, Some(first))]),
    };
    let receipt = service.submit(original.clone()).unwrap();
    let before_change = service.snapshot().clone();
    accept(&mut service, 2, edit(vec![set_bend(1, Some(second))]));
    let after_change = service.snapshot().clone();
    assert_ne!(before_change, after_change);
    assert_eq!(
        accept(&mut service, 3, edit(vec![set_bend(1, Some(second))])).outcome,
        Outcome::Unchanged
    );
    assert_eq!(service.undo_stack().len(), 2);
    accept(&mut service, 4, Action::Undo);
    assert_eq!(service.snapshot(), &before_change);
    accept(&mut service, 5, Action::Undo);
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.submit(original.clone()), Ok(receipt));
    assert_eq!(
        service.submit(Request {
            action: edit(vec![set_bend(1, Some(second))]),
            ..original
        }),
        Err(CommandError::OperationConflict(
            OperationId::new(1).unwrap()
        ))
    );
    assert_eq!(service.snapshot(), &start);
    accept(&mut service, 6, Action::Redo);
    accept(&mut service, 7, Action::Redo);
    assert_eq!(service.snapshot(), &after_change);
    let session = service.session();
    let revision = service.revision();
    service
        .restore_trusted(
            before_change.clone(),
            session,
            revision,
            OperationId::new(8).unwrap(),
        )
        .unwrap();
    assert_eq!(service.snapshot(), &before_change);
    accept(&mut service, 9, Action::Undo);
    assert_eq!(service.snapshot(), &after_change);
    accept(&mut service, 10, edit(vec![set_bend(1, None)]));
    assert_eq!(service.snapshot(), &start);
}

#[test]
fn bent_tones_use_their_own_stop_even_when_another_voice_overlaps() {
    let start = unisons();
    let part = start.score().unwrap().part(part_id(GUITAR)).unwrap();
    let first_voice = part.staves()[0].voices()[0].clone();
    let other_voice = voice(
        2,
        vec![stopped(
            2,
            at(1, 0, 1),
            NoteValue::Quarter,
            &[(3, pitch(Step::A, 4), 1, 5)],
        )],
        vec![],
    );
    let part = Part::new(
        part.id(),
        part.instrument().clone(),
        [staff(
            NECK,
            vec![first_voice, other_voice],
            Markings::default(),
        )],
    )
    .unwrap();
    let start = project(start.timeline().clone(), vec![part], vec![]);
    assert!(!start.diagnostics().is_empty());
    let after = commit(
        &start,
        vec![set_bend(1, Some(FrettedBend::new(&RISE).unwrap()))],
    )
    .after;
    assert_eq!(after.diagnostics(), start.diagnostics());
    assert_eq!(
        after.describe_note(note_id(3)),
        start.describe_note(note_id(3))
    );
}

#[test]
fn conflicts_with_the_same_tone_and_shared_bar_motion_in_both_edit_orders() {
    let start = unisons();
    let note = note_id(1);
    let set = set_bend(1, Some(FrettedBend::new(&RISE).unwrap()));
    let marked = commit(&start, vec![set.clone()]).after;
    let mut conflicts = vec![
        Command::SetLetRing {
            note,
            enabled: true,
        },
        Command::SetPalmMute {
            note,
            enabled: true,
        },
        Command::SetVibrato {
            note,
            vibrato: Some(FrettedVibrato::Wide),
        },
    ];
    for articulation in [
        FrettedArticulation::Dead,
        FrettedArticulation::Staccato,
        FrettedArticulation::Accent,
        FrettedArticulation::HeavyAccent,
        FrettedArticulation::Tenuto,
    ] {
        conflicts.push(Command::SetArticulation {
            note,
            articulation,
            enabled: true,
        });
    }
    for extra in conflicts {
        let extra_marked = commit(&start, vec![extra.clone()]).after;
        let reason = Rejection::Note(EditError::ConflictingFrettedMarks(note));
        reject_edit(
            &mut open(&extra_marked),
            vec![set.clone()],
            0,
            reason.clone(),
        );
        reject_edit(&mut open(&marked), vec![extra], 0, reason);
    }
    let bar = Command::SetTremoloBarVibrato {
        event: event_id(1),
        vibrato: Some(FrettedVibrato::Slight),
    };
    let bar_marked = commit(&start, vec![bar.clone()]).after;
    reject_edit(
        &mut open(&bar_marked),
        vec![set.clone()],
        0,
        Rejection::TremoloBarVibratoTarget,
    );
    reject_edit(
        &mut open(&marked),
        vec![bar],
        0,
        Rejection::TremoloBarVibratoTarget,
    );
    let mixed = commit(
        &marked,
        vec![Command::SetVibrato {
            note: note_id(2),
            vibrato: Some(FrettedVibrato::Wide),
        }],
    )
    .after;
    assert_eq!(
        mixed.describe_note(note).unwrap().bend().unwrap().points(),
        RISE
    );
    assert_eq!(
        mixed.describe_note(note_id(2)).unwrap().vibrato(),
        Some(FrettedVibrato::Wide)
    );
}

fn phrase(second_step: Step, second_fret: u8) -> Vec<Event> {
    vec![
        stopped(
            1,
            at(1, 0, 1),
            NoteValue::Quarter,
            &[(1, pitch(Step::G, 4), 1, 3), (3, pitch(Step::G, 4), 2, 8)],
        ),
        stopped(
            2,
            at(1, 1, 1),
            NoteValue::Quarter,
            &[
                (2, pitch(second_step, 4), 1, second_fret),
                (4, pitch(Step::G, 4), 2, 8),
            ],
        ),
    ]
}

#[test]
fn both_tie_and_transition_endpoints_block_bend_without_losing_sibling_tie() {
    let sibling = tie(3, 4);
    let tied_phrase = phrase(Step::G, 3);
    let untied = assemble(tied_phrase.clone(), vec![sibling]).unwrap();
    let tied = assemble(tied_phrase, vec![tie(1, 2), sibling]).unwrap();
    let add_tie = Command::AddTie {
        from: NoteRef::Existing(note_id(1)),
        to: NoteRef::Existing(note_id(2)),
    };
    let transition = Command::SetTransition {
        from: NoteRef::Existing(note_id(1)),
        to: NoteRef::Existing(note_id(2)),
        kind: Some(TransitionKind::HammerOn),
    };
    let without_link = assemble(phrase(Step::A, 5), vec![sibling]).unwrap();
    let linked = commit(&without_link, vec![transition.clone()]).after;
    let notes = linked
        .score()
        .unwrap()
        .voice(slot(NECK, 1))
        .unwrap()
        .events();
    assert_eq!(notes[1].position(), at(1, 1, 1));
    assert_eq!(
        linked.score().unwrap().transitions(),
        &[FrettedTransition::new(
            note_id(1),
            note_id(2),
            TransitionKind::HammerOn
        )]
    );

    for note in [1, 2] {
        let set = set_bend(note, Some(FrettedBend::new(&RISE).unwrap()));
        let reason = Rejection::InvalidTie(Box::new(StructureError::BendTie(note_id(note))));
        reject_edit(&mut open(&tied), vec![set.clone()], 0, reason.clone());
        let bent = commit(&untied, vec![set.clone()]).after;
        reject_edit(&mut open(&bent), vec![add_tie.clone()], 0, reason);
        assert_eq!(bent.score().unwrap().ties(), &[sibling]);

        reject_edit(
            &mut open(&linked),
            vec![set.clone()],
            0,
            Rejection::TransitionTarget,
        );
        let bent = commit(&without_link, vec![set]).after;
        reject_edit(
            &mut open(&bent),
            vec![transition.clone()],
            0,
            Rejection::TransitionTarget,
        );
        assert_eq!(bent.score().unwrap().ties(), &[sibling]);
        let score = bent.score().unwrap();
        let index = FrettedTransitionIndex::new(score, bent.timeline());
        assert_eq!(index.direction(note_id(1), note_id(2)), None);
        let invalid = score
            .clone()
            .with_transitions(linked.score().unwrap().transitions().iter().copied())
            .unwrap();
        assert_eq!(
            Project::new(bent.id(), bent.timeline().clone(), Some(invalid)),
            Err(StructureError::InvalidTransition)
        );
    }
}

#[test]
fn assembled_and_placed_bends_require_a_playable_stop_on_an_ordinary_tone() {
    let start = unisons();
    let bend = FrettedBend::new(&RISE).unwrap();
    let tone = FrettedNote::new(pitch(Step::G, 4), fingering(1, 3));
    let marked = tone.with_bend(Some(bend));
    let id = note_id(1);
    for (sounding, stop) in [
        (pitch(Step::E, 4), fingering(1, 0)),
        (pitch(Step::G, 4), fingering(1, 5)),
        (
            SpelledPitch::new(Step::E, Alteration::Flat, 6).unwrap(),
            fingering(1, 23),
        ),
    ] {
        let bad = FrettedNote::new(sounding, stop).with_bend(Some(bend));
        let event = Event::new(
            event_id(1),
            at(1, 0, 1),
            written(NoteValue::Quarter),
            Note::new(id, NoteContent::Fretted(bad)),
        )
        .unwrap();
        assert_eq!(
            assemble(vec![event], vec![]),
            Err(StructureError::InvalidBendTarget(id))
        );
        assert!(matches!(
            submit(&mut open(&start), 1, edit(vec![place(bad)])),
            Err(CommandError::Rejected {
                command: 0,
                reason: Rejection::PlacedBendTarget
            })
        ));
    }

    let tremolo = Some(FrettedVibrato::Slight);
    let conflict = Event::new(
        event_id(1),
        at(1, 0, 1),
        written(NoteValue::Quarter),
        Note::new(id, NoteContent::Fretted(marked)),
    )
    .unwrap()
    .with_tremolo_bar_vibrato(tremolo);
    assert_eq!(
        assemble(vec![conflict], vec![]),
        Err(StructureError::InvalidTremoloBarVibrato(event_id(1)))
    );
    let placement = Command::PlaceEvent {
        voice: slot(NECK, 1),
        measure: MeasureRef::Existing(bar(2)),
        offset: local(2, 1),
        value: written(NoteValue::Eighth),
        notes: vec![NoteContent::Fretted(marked)],
        tremolo_bar_vibrato: tremolo,
        pick_stroke: None,
        beat_text: None,
    };
    reject_edit(
        &mut open(&start),
        vec![placement],
        0,
        Rejection::TremoloBarVibratoTarget,
    );

    let grace = |note| {
        GraceEvent::new(
            grace_id(1),
            at(1, 2, 1),
            0,
            GraceKind::Acciaccatura,
            written(NoteValue::Eighth),
            Note::new(note_id(5), NoteContent::Fretted(note)),
        )
        .unwrap()
    };
    let score = Score::new([guitar(vec![], vec![grace(marked)])]).unwrap();
    assert_eq!(
        Project::new(start.id(), start.timeline().clone(), Some(score)),
        Err(StructureError::BendOnGrace(note_id(5)))
    );
    let grace_score = project(
        start.timeline().clone(),
        vec![guitar(vec![], vec![grace(tone)])],
        vec![],
    );
    let ensemble = ensemble();
    for (project, note, reason) in [
        (&grace_score, 5, Rejection::BendOnGrace(note_id(5))),
        (
            &ensemble,
            11,
            Rejection::Note(EditError::WrongInstrumentKind),
        ),
        (
            &ensemble,
            81,
            Rejection::Note(EditError::WrongInstrumentKind),
        ),
    ] {
        reject_edit(
            &mut open(project),
            vec![set_bend(note, Some(bend))],
            0,
            reason,
        );
    }
    let placed = commit(&start, vec![place(marked)]);
    let [CommandResult::EventPlaced { notes, .. }] = placed.results.as_slice() else {
        panic!("one new bent tone must be placed");
    };
    let new = placed.after.describe_note(notes[0]).unwrap();
    assert_eq!(new.position, at(2, 2, 1));
    assert_eq!(new.bend().unwrap().points(), RISE);
}

fn place(tone: FrettedNote) -> Command {
    Command::PlaceEvent {
        voice: slot(NECK, 1),
        measure: MeasureRef::Existing(bar(2)),
        offset: local(2, 1),
        value: written(NoteValue::Eighth),
        notes: vec![NoteContent::Fretted(tone)],
        tremolo_bar_vibrato: None,
        pick_stroke: None,
        beat_text: None,
    }
}

fn high_guitar(open: SpelledPitch) -> FrettedInstrument {
    FrettedInstrument::new(
        Tuning::new([open]).unwrap(),
        Fret::new(22),
        Capo::NONE,
        Transposition::CONCERT,
    )
    .unwrap()
}

fn high_passage() -> Project {
    let event = stopped(
        1,
        at(1, 0, 1),
        NoteValue::Quarter,
        &[(1, pitch(Step::F, 9), 1, 1)],
    );
    let part = Part::new(
        part_id(GUITAR),
        InstrumentAssignment::Fretted(high_guitar(pitch(Step::E, 9))),
        [staff(
            NECK,
            vec![voice(1, vec![event], vec![])],
            Markings::default(),
        )],
    )
    .unwrap();
    project(Timeline::new(plain_bars(2)).unwrap(), vec![part], vec![])
}

#[test]
fn rejected_placed_bends_do_not_expose_provisional_notes() {
    let start = high_passage();
    let bend = FrettedBend::new(&RISE).unwrap();
    let tone = FrettedNote::new(pitch(Step::F, 9), fingering(1, 1)).with_bend(Some(bend));
    let overshoot = FrettedBend::new(&[[0, 0], [30, 5], [100, 4]]).unwrap();
    for (invalid, reason) in [
        (
            FrettedNote::new(pitch(Step::E, 9), fingering(1, 0)).with_bend(Some(bend)),
            Rejection::PlacedBendTarget,
        ),
        (
            tone.with_bend(Some(overshoot)),
            Rejection::PlacedBendPitchOutOfRange,
        ),
        (
            tone.with_palm_mute(true),
            Rejection::PlacedBendConflictingMarks,
        ),
    ] {
        let mut service = open(&start);
        assert_eq!(
            submit(&mut service, 1, edit(vec![place(invalid)])),
            Err(CommandError::Rejected { command: 0, reason })
        );
        assert_eq!(service.snapshot(), &start);
        assert_eq!(
            service.snapshot().identity_watermark(),
            start.identity_watermark()
        );
        assert_eq!(service.revision(), Revision::INITIAL);
        assert_eq!(service.undo_stack().len(), 0);
        let placed = accept(&mut service, 1, edit(vec![place(tone)]));
        let Outcome::Edited { results, .. } = placed.outcome else {
            panic!("correcting the same operation must place the tone");
        };
        let [CommandResult::EventPlaced { notes, .. }] = results.as_slice() else {
            panic!("one new bent tone must be placed");
        };
        let [note] = notes.as_slice() else {
            panic!("only the new tone must be reported");
        };
        let new = service.snapshot().describe_note(*note).unwrap();
        assert_eq!(new.midi(), Some(125));
        assert_eq!(new.position, at(2, 2, 1));
        assert_eq!(new.bend().unwrap().points(), RISE);
    }
}

#[test]
fn stop_changes_and_retuning_preserve_the_curve_or_fail_at_the_midi_limit() {
    let start = high_passage();
    let bend = FrettedBend::new(&RISE).unwrap();
    let bent = commit(&start, vec![set_bend(1, Some(bend))]).after;
    let note = note_id(1);
    assert_eq!(bent.describe_note(note).unwrap().midi(), Some(125));
    let overflow = FrettedBend::new(&[[0, 0], [30, 5], [100, 4]]).unwrap();
    let reason = Rejection::Note(EditError::BendPitchOutOfRange(note));
    for bad in [
        set_bend(1, Some(overflow)),
        Command::ChangeFret {
            note,
            fingering: fingering(1, 2),
            key: key(0),
        },
        Command::ChangeWrittenPitch {
            note,
            written: SpelledPitch::new(Step::F, Alteration::Sharp, 9).unwrap(),
            string: None,
        },
        Command::RetunePart {
            part: part_id(GUITAR),
            instrument: high_guitar(pitch(Step::F, 9)),
            policy: RetunePolicy::PreserveFrets {
                fallback_key: key(0),
            },
        },
    ] {
        reject_edit(&mut open(&bent), vec![bad], 0, reason.clone());
    }
    assert!(matches!(
        bent.propose_fret_edit(note, fingering(1, 2), key(0)),
        Err(EditError::BendPitchOutOfRange(id)) if id == note
    ));
    let lowered = commit(
        &bent,
        vec![Command::RetunePart {
            part: part_id(GUITAR),
            instrument: high_guitar(SpelledPitch::new(Step::D, Alteration::Sharp, 9).unwrap()),
            policy: RetunePolicy::PreserveFrets {
                fallback_key: key(0),
            },
        }],
    )
    .after;
    let lowered_note = lowered.describe_note(note).unwrap();
    assert_eq!(lowered_note.midi(), Some(124));
    assert_eq!(lowered_note.fingering(), Some(fingering(1, 1)));
    assert_eq!(lowered_note.bend().unwrap().points(), RISE);
}

#[test]
fn copied_passages_keep_the_bend_on_the_corresponding_tone_only() {
    let start = unisons();
    let marked = commit(
        &start,
        vec![set_bend(1, Some(FrettedBend::new(&RISE).unwrap()))],
    )
    .after;
    let note = note_id(1);
    let updated = commit(
        &marked,
        vec![
            Command::ChangeFret {
                note,
                fingering: fingering(1, 5),
                key: key(0),
            },
            Command::CopyMeasures {
                source: vec![bar(1)],
                target_start: bar(2),
                scope: CopyScope::AllParts,
            },
        ],
    )
    .after;
    let notes = updated.describe_notes().collect::<Vec<_>>();
    assert_eq!(notes.len(), 4);
    for (index, note) in notes.iter().enumerate() {
        let is_bent = index % 2 == 0;
        assert_eq!(note.position, at(if index < 2 { 1 } else { 2 }, 0, 1));
        assert_eq!(
            note.fingering(),
            Some(if is_bent {
                fingering(1, 5)
            } else {
                fingering(2, 8)
            })
        );
        assert_eq!(note.midi(), Some(if is_bent { 69 } else { 67 }));
        assert_eq!(
            note.bend().as_ref().map(FrettedBend::points),
            is_bent.then_some(RISE.as_slice())
        );
    }
    assert_eq!(notes[0].note, note);
    assert_eq!(
        notes
            .iter()
            .map(|note| note.note)
            .collect::<HashSet<_>>()
            .len(),
        4
    );
}

#[test]
fn only_the_local_editor_can_set_bends_and_unrelated_approvals_preserve_them() {
    let start = unisons();
    let mut service = open(&start);
    let bend = FrettedBend::new(&RISE).unwrap();
    let command = set_bend(1, Some(bend));
    let narrow = Target::Measures {
        part: part_id(GUITAR),
        measures: vec![bar(1)],
    };
    let grant = service.grant(vec![narrow.clone()]).unwrap();
    let request = Request {
        project: start.id(),
        session: service.session(),
        operation: OperationId::new(1).unwrap(),
        expected: Revision::INITIAL,
        action: edit(vec![command.clone()]),
    };
    assert_eq!(
        service.delegate(grant).submit(request.clone()),
        Err(CommandError::Denied)
    );
    assert_eq!(
        submit(&mut service, 1, propose(vec![command.clone()])),
        Err(CommandError::Denied)
    );
    let work_grant = service
        .grant_work(&WorkScope {
            read: vec![narrow.clone()],
            edit: vec![narrow],
        })
        .unwrap();
    let mut delegate = service.work_delegate(work_grant);
    let work = delegate.open(Playability::Report).unwrap();
    assert_eq!(
        delegate.stage(work, WorkRevision::INITIAL, &[command]),
        Err(WorkError::UnsupportedCommand { command: 0 })
    );
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.revision(), Revision::INITIAL);
    let open_stop = Command::ChangeFret {
        note: note_id(1),
        fingering: fingering(1, 0),
        key: key(0),
    };
    let stale = proposed(&accept(&mut service, 2, propose(vec![open_stop.clone()])));
    let stale_review = service.review(stale, Evidence::ScoreOnly).unwrap();
    let disjoint = proposed(&accept(
        &mut service,
        3,
        propose(vec![Command::InsertRest {
            voice: slot(NECK, 1),
            position: at(2, 2, 1),
            value: written(NoteValue::Eighth),
        }]),
    ));
    let disjoint_review = service.review(disjoint, Evidence::ScoreOnly).unwrap();
    service.submit(request).unwrap();
    let before = service.snapshot().clone();
    assert_eq!(
        submit(
            &mut service,
            4,
            Action::Approve {
                proposal: stale,
                review: stale_review
            }
        ),
        Err(CommandError::StaleProposal {
            proposal: stale,
            changed: vec![cell(slot(NECK, 1), 1)]
        })
    );
    assert_eq!(
        submit(&mut service, 5, propose(vec![open_stop])),
        Err(CommandError::Rejected {
            command: 0,
            reason: Rejection::Note(EditError::InvalidBendTarget(note_id(1)))
        })
    );
    assert_eq!(service.snapshot(), &before);
    assert_eq!(service.undo_stack().len(), 1);
    accept(
        &mut service,
        6,
        Action::Approve {
            proposal: disjoint,
            review: disjoint_review,
        },
    );
    assert_eq!(
        service.snapshot().describe_note(note_id(1)),
        before.describe_note(note_id(1))
    );
}
