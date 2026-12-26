//! Literal controls for the core snapshot before its contents enter dispatch.

#[path = "lifecycle_support/project.rs"]
mod project;

use librecompose_project_core::{
    Action, ClipId, CommandError, CommandService, EventId, NoteId, Outcome, PlaybackEvent, Project,
    ProjectId, Revision, SampleRate, SessionId, SourceId,
};
use project::{
    CLIP, CLIP_SOURCE, EVENT, NOTE, TAKE, TAKE_SOURCE, bar, change_tempo, frames_at, quarter,
    repeated_project, request, service,
};

#[test]
fn repeated_score_and_continuous_take_have_one_linear_order() {
    let project = repeated_project();
    let playback = project.playback(SampleRate::new(48_000).unwrap()).unwrap();
    assert!(playback.unplaced().is_empty());
    let [take, first_attack, second_attack, clip] = playback.events() else {
        panic!("expected four entries in linear playback order");
    };
    for (entry, expected_pass, expected_frame) in
        [(first_attack, 1, 96_000), (second_attack, 2, 480_000)]
    {
        let PlaybackEvent::Attack {
            note,
            event,
            occurrence,
            frame,
            position,
        } = entry
        else {
            panic!("expected the score attack before any clip at that frame");
        };
        assert_eq!(
            (*note, *event),
            (NoteId::new(NOTE).unwrap(), EventId::new(EVENT).unwrap())
        );
        assert_eq!(occurrence.measure(), bar(2));
        assert_eq!(occurrence.pass(), expected_pass);
        assert_eq!(frame.get(), expected_frame);
        assert_eq!(
            *position,
            quarter(if expected_pass == 1 { 4 } else { 20 }, 1)
        );
    }
    for (entry, id, expected_source, source_end, output_start, output_end) in [
        (take, TAKE, TAKE_SOURCE, 768_000, 0, 768_000),
        (clip, CLIP, CLIP_SOURCE, 96_000, 480_000, 576_000),
    ] {
        let PlaybackEvent::Clip {
            clip,
            source,
            range,
            start,
            end,
            ..
        } = entry
        else {
            panic!("expected the placed clip");
        };
        assert_eq!(
            (*clip, *source),
            (
                ClipId::new(id).unwrap(),
                SourceId::new(expected_source).unwrap()
            )
        );
        assert_eq!((range.start().get(), range.end().get()), (0, source_end));
        assert_eq!((start.get(), end.get()), (output_start, output_end));
        // The source rate is resolved from the immutable media metadata.
        let metadata = project.media().source(*source).unwrap();
        assert_eq!(
            (metadata.rate().hertz(), metadata.frames()),
            (48_000, source_end)
        );
    }
}

#[test]
fn absolute_tempo_positions_round_once_at_the_negotiated_rate() {
    let tempo_service = || {
        let project = Project::new(
            ProjectId::new(project::PROJECT).unwrap(),
            project::bars(8),
            None,
        )
        .unwrap();
        CommandService::open(project, SessionId::new(project::SESSION).unwrap())
    };
    let mut service = tempo_service();
    let change = request(0, 1, change_tempo(quarter(16, 1), 96));
    service.submit(change).unwrap();
    assert_eq!(
        frames_at(service.snapshot(), 48_000),
        [384_000, 504_000, 864_000]
    );
    assert_eq!(
        frames_at(service.snapshot(), 44_100),
        [352_800, 463_050, 793_800]
    );

    let mut fractional = tempo_service();
    fractional
        .submit(request(0, 2, change_tempo(quarter(0, 1), 176)))
        .unwrap();
    assert_eq!(
        fractional
            .snapshot()
            .timeline()
            .tempo()
            .frame(quarter(11, 2), SampleRate::new(44_100).unwrap())
            .unwrap()
            .get(),
        82_688
    );
}

#[test]
fn tempo_edit_retries_leave_the_same_receipt_and_single_history_step() {
    let mut service = service();
    let edit = request(0, 1, change_tempo(quarter(16, 1), 96));
    let receipt = service.submit(edit.clone()).unwrap();
    let transaction = receipt.transaction().unwrap();
    assert!(matches!(receipt.outcome, Outcome::Edited { .. }));
    assert_eq!(receipt.revision.get(), 1);
    assert_eq!(service.submit(edit.clone()).unwrap(), receipt);
    assert_eq!(
        service.submit(request(0, 1, change_tempo(quarter(16, 1), 98))),
        Err(CommandError::OperationConflict(edit.operation))
    );
    assert_eq!(
        service.submit(request(0, 2, change_tempo(quarter(16, 1), 98))),
        Err(CommandError::StaleRevision {
            expected: Revision::INITIAL,
            current: Revision::new(1),
        })
    );
    assert_eq!(service.revision().get(), 1);
    assert_eq!(service.undo_stack().collect::<Vec<_>>(), [transaction]);
    assert_eq!(service.redo_stack().len(), 0);
    assert_eq!(
        frames_at(service.snapshot(), 48_000),
        [384_000, 504_000, 864_000]
    );

    let undo = service.submit(request(1, 3, Action::Undo)).unwrap();
    assert!(matches!(undo.outcome, Outcome::Undone { undone, .. } if undone == transaction));
    assert_eq!(undo.revision.get(), 2);
    assert_eq!(service.submit(edit).unwrap(), receipt);
    assert_eq!(service.revision().get(), 2);
    assert_eq!(service.undo_stack().len(), 0);
    assert_eq!(service.redo_stack().collect::<Vec<_>>(), [transaction]);
    assert_eq!(
        frames_at(service.snapshot(), 48_000),
        [384_000, 480_000, 768_000]
    );

    let redo = service.submit(request(2, 4, Action::Redo)).unwrap();
    assert!(matches!(redo.outcome, Outcome::Redone { redone, .. } if redone == transaction));
    assert_eq!(redo.revision.get(), 3);
    assert_eq!(service.revision().get(), 3);
    assert_eq!(service.undo_stack().collect::<Vec<_>>(), [transaction]);
    assert_eq!(service.redo_stack().len(), 0);
    assert_eq!(
        frames_at(service.snapshot(), 48_000),
        [384_000, 504_000, 864_000]
    );
}
