#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;

use fixture::{Fixture, TempProject, at, bar, op, quarter, save, voice};
use librecompose_project_core::{
    Action, Alteration, Command, CommandError, Fingering, Fret, FrettedNote, FrettedTransition,
    FrettedVibrato, KeySignature, MeasureRef, NoteContent, NoteId, NoteInput, NoteRef, Playability,
    Project, Rejection, Request as EditorRequest, SpelledPitch, Step, StringNumber,
    TransitionKind::{self, HammerOn, LegatoSlide, PullOff, ShiftSlide},
};
use librecompose_project_io::{
    Assigned, Edit, Effect, Error, Intent, Request, TransitionChange, Writer,
};

fn fingering(string: u8, fret: u8) -> Fingering {
    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret))
}

fn tone(step: Step, octave: i8, string: u8, fret: u8) -> FrettedNote {
    FrettedNote::new(
        SpelledPitch::new(step, Alteration::Natural, octave).unwrap(),
        fingering(string, fret),
    )
}

fn place(number: u128, quarter_offset: i64, notes: Vec<NoteContent>) -> Edit {
    Edit::PlaceEvent {
        voice: voice(),
        measure: MeasureRef::Existing(bar(number)),
        offset: at(number, quarter_offset).offset(),
        value: quarter(),
        notes,
        tremolo_bar_vibrato: None,
        pick_stroke: None,
        beat_text: None,
    }
}

fn set(from: NoteId, to: NoteId, kind: Option<TransitionKind>) -> Edit {
    Edit::SetTransition {
        from: NoteRef::Existing(from),
        to: NoteRef::Existing(to),
        kind,
    }
}

fn transitions(project: &Project) -> &[FrettedTransition] {
    project.score().unwrap().transitions()
}

#[test]
fn cross_bar_transition_history_compares_reopens_and_recovers_exact_pairs() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();

    // Place the tones out of score order so comparison has independent identity ordering.
    let vibrato = FrettedVibrato::Slight;
    let placement = writer.request(
        op(1),
        Intent::Edit(vec![
            place(4, 1, vec![NoteContent::Fretted(tone(Step::F, 4, 1, 1))]),
            place(4, 0, vec![NoteContent::Fretted(tone(Step::G, 4, 1, 3))]),
            place(
                3,
                3,
                vec![
                    NoteContent::Fretted(tone(Step::E, 4, 1, 0)),
                    NoteContent::Fretted(tone(Step::B, 3, 2, 0).with_vibrato(Some(vibrato))),
                ],
            ),
        ]),
    );
    let Effect::Edited(_, ids) = writer.submit(&placement).unwrap().effect else {
        panic!("placed fretted tones");
    };
    let tones: Vec<_> = ids
        .iter()
        .filter_map(|id| match *id {
            Assigned::PlacedTone(_, note) => Some(note),
            _ => None,
        })
        .collect();
    let &[third, second, first, sibling] = tones.as_slice() else {
        panic!("three endpoints and one sibling");
    };
    let plain = save(&mut writer, 2);
    let before = writer.current().unwrap().clone();
    let generation = writer.generation();
    let history = writer.history();
    let invalid = writer.request(op(3), Intent::Edit(vec![set(first, second, Some(PullOff))]));
    let Err(Error::Command(problem)) = writer.submit(&invalid) else {
        panic!("a pull-off cannot rise");
    };
    assert_eq!(
        *problem,
        CommandError::Rejected {
            command: 0,
            reason: Rejection::TransitionTarget
        }
    );
    assert_eq!(writer.lookup(&invalid).unwrap(), None);
    assert_eq!(writer.generation(), generation);
    assert_eq!(writer.history(), history);
    assert_eq!(writer.current(), Some(&before));

    let marked = writer.request(
        op(3),
        Intent::Edit(vec![
            set(first, second, Some(ShiftSlide)),
            set(second, third, Some(PullOff)),
        ]),
    );
    writer
        .submit_editor(EditorRequest {
            project: marked.scope.project,
            session: marked.session,
            operation: marked.operation,
            expected: marked.expected,
            action: Action::Edit {
                commands: vec![
                    Command::SetTransition {
                        from: NoteRef::Existing(first),
                        to: NoteRef::Existing(second),
                        kind: Some(ShiftSlide),
                    },
                    Command::SetTransition {
                        from: NoteRef::Existing(second),
                        to: NoteRef::Existing(third),
                        kind: Some(PullOff),
                    },
                ],
                playability: Playability::Report,
            },
        })
        .unwrap()
        .unwrap();
    let original_receipt = writer.lookup(&marked).unwrap().unwrap();
    assert!(matches!(&original_receipt.effect, Effect::Edited(_, ids) if ids.is_empty()));
    let v1 = save(&mut writer, 4);
    let shift = FrettedTransition::new(first, second, ShiftSlide);
    let pull = FrettedTransition::new(second, third, PullOff);
    let first_save = writer.version(v1).unwrap().project;
    assert_eq!(transitions(&first_save).len(), 2);
    assert!(transitions(&first_save).contains(&shift));
    assert!(transitions(&first_save).contains(&pull));

    let replace = writer.request(
        op(5),
        Intent::Edit(vec![set(first, second, Some(LegatoSlide))]),
    );
    let replace_receipt = writer.submit(&replace).unwrap();
    let v2 = save(&mut writer, 6);
    let legato = FrettedTransition::new(first, second, LegatoSlide);
    let second_save = writer.version(v2).unwrap().project;
    assert!(transitions(&second_save).contains(&legato));
    assert!(transitions(&second_save).contains(&pull));
    let change = |from, to, before, after| TransitionChange {
        from,
        to,
        before,
        after,
    };
    assert_eq!(
        writer.diff(plain, v1).unwrap().transitions,
        [
            change(second, third, None, Some(PullOff)),
            change(first, second, None, Some(ShiftSlide)),
        ]
    );
    assert_eq!(
        writer.diff(v1, plain).unwrap().transitions,
        [
            change(second, third, Some(PullOff), None),
            change(first, second, Some(ShiftSlide), None),
        ]
    );
    for (before, after, before_kind, after_kind) in [
        (v1, v2, ShiftSlide, LegatoSlide),
        (v2, v1, LegatoSlide, ShiftSlide),
    ] {
        let diff = writer.diff(before, after).unwrap();
        assert_eq!(
            diff.transitions,
            [change(first, second, Some(before_kind), Some(after_kind))]
        );
        assert!(diff.notes.is_empty() && diff.events.is_empty());
        assert!(diff.score_changed);
        assert!(!diff.timeline_changed && !diff.media_changed && !diff.song_metadata_changed);
    }
    assert!(writer.diff(v2, v2).unwrap().transitions.is_empty());

    let clear = writer.request(op(7), Intent::Edit(vec![set(first, second, None)]));
    let clear_receipt = writer.submit(&clear).unwrap();
    assert_eq!(transitions(writer.current().unwrap()), [pull]);
    writer.submit(&writer.request(op(8), Intent::Undo)).unwrap();
    assert_eq!(writer.current().unwrap().score(), second_save.score());
    assert_eq!(writer.submit(&clear).unwrap(), clear_receipt);
    let no_change = writer.request(
        op(9),
        Intent::Edit(vec![set(first, second, Some(LegatoSlide))]),
    );
    let history = writer.history();
    assert_eq!(writer.submit(&no_change).unwrap().effect, Effect::Unchanged);
    assert_eq!(writer.history(), history);
    writer
        .submit(&writer.request(op(10), Intent::Redo))
        .unwrap();
    let interrupted = writer.current().unwrap().clone();
    assert_eq!(transitions(&interrupted), [pull]);
    drop(writer);

    let mut reopened = Writer::open(directory.path()).unwrap();
    assert_eq!(reopened.current_version(), Some(v2));
    assert_eq!(reopened.current(), Some(&second_save));
    assert_eq!(reopened.history(), (0, 0));
    for (request, receipt) in [
        (marked, original_receipt),
        (replace.clone(), replace_receipt),
        (clear, clear_receipt),
    ] {
        let retained = Request::from_bytes(&request.to_bytes().unwrap()).unwrap();
        assert_eq!(reopened.submit(&retained).unwrap(), receipt);
    }
    for mismatched in [
        set(first, second, Some(HammerOn)),
        set(second, third, Some(LegatoSlide)),
    ] {
        assert!(matches!(
            reopened.submit(&Request {
                intent: Intent::Edit(vec![mismatched]),
                ..replace.clone()
            }),
            Err(Error::OperationConflict)
        ));
    }
    let offer = reopened.recovery_offer().unwrap();
    assert_eq!(reopened.recovery_snapshot(&offer).unwrap(), &interrupted);
    reopened.accept_recovery(&offer).unwrap();
    assert_eq!(reopened.current(), Some(&interrupted));
    assert_eq!(reopened.history(), (0, 0));

    let restore = reopened.request(op(11), Intent::Restore(v1));
    let receipt = reopened.submit(&restore).unwrap();
    assert_eq!(reopened.current().unwrap().score(), first_save.score());
    reopened
        .submit(&reopened.request(op(12), Intent::Undo))
        .unwrap();
    assert_eq!(reopened.current().unwrap().score(), interrupted.score());
    assert_eq!(reopened.submit(&restore).unwrap(), receipt);
    reopened
        .submit(&reopened.request(op(13), Intent::Redo))
        .unwrap();
    assert_eq!(reopened.current().unwrap().score(), first_save.score());
    assert_eq!(reopened.versions(None, 8).unwrap(), [plain, v1, v2]);
    assert_eq!(
        reopened
            .current()
            .unwrap()
            .describe_note(sibling)
            .unwrap()
            .vibrato(),
        Some(vibrato)
    );
}

#[test]
fn placement_and_inserted_note_link_share_one_durable_batch() {
    let directory = TempProject::new().unwrap();
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(
        directory.path(),
        fixture.project.clone(),
        &fixture.originals(),
    )
    .unwrap();
    let request = writer.request(
        op(1),
        Intent::Edit(vec![
            place(3, 0, vec![NoteContent::Fretted(tone(Step::E, 4, 1, 0))]),
            Edit::InsertNote {
                voice: voice(),
                at: at(3, 1),
                value: quarter(),
                input: NoteInput::Fret {
                    fingering: fingering(1, 3),
                    key: KeySignature::new(0).unwrap(),
                },
            },
            Edit::SetTransition {
                from: NoteRef::Placed {
                    command: 0,
                    tone: 0,
                },
                to: NoteRef::Inserted(1),
                kind: Some(HammerOn),
            },
        ]),
    );
    let request = Request::from_bytes(&request.to_bytes().unwrap()).unwrap();
    let receipt = writer.submit(&request).unwrap();
    let Effect::Edited(_, ids) = &receipt.effect else {
        panic!("placed and inserted notes");
    };
    let [
        Assigned::PlacedEvent(event),
        Assigned::PlacedTone(owner, from),
        Assigned::Note(_, to),
    ] = ids.as_slice()
    else {
        panic!("only the existing placement and insertion allocate identities");
    };
    assert_eq!(event, owner);
    let transition = FrettedTransition::new(*from, *to, HammerOn);
    assert_eq!(transitions(writer.current().unwrap()), [transition]);
    let version = save(&mut writer, 2);
    writer.close_clean().unwrap();
    let mut reopened = Writer::open(directory.path()).unwrap();
    assert_eq!(reopened.current_version(), Some(version));
    assert_eq!(transitions(reopened.current().unwrap()), [transition]);
    assert_eq!(reopened.submit(&request).unwrap(), receipt);
}
