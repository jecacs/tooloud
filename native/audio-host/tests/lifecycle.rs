#[path = "lifecycle_support/plan.rs"]
mod plan;
#[path = "lifecycle_support/project.rs"]
mod project;

use std::sync::Arc;
use std::thread;

use librecompose_audio_handoff::{
    Callback, Mode, Output, PeriodReport, Polling, Report, Setup, SharedRegion, Silence,
};
use librecompose_audio_host::lifecycle::{
    Acknowledgment, ControlledHandoff, Document, Lifecycle, LifecycleError, RestoreError,
    SavedState, ScannerSnapshot, StartingWorker,
};
use librecompose_audio_host::{
    DeviceFrame, Event, EventKind, FrameMap, PrepareError, Prepared, ProcessorState, ProjectFrame,
    Recipient, SourceFrame, Trace,
};
use librecompose_project_core::{Action, SampleRate, TempoError, Unplaced};
use plan::{EPOCH, PASS_KEY, RATE, TARGETS, from_project};
use project::{
    CLIP_SOURCE, PROJECT, SESSION, TAKE_SOURCE, change_tempo, frames_at, quarter, request, service,
};

type Region = Arc<SharedRegion>;

const MAPPING: FrameMap = FrameMap {
    device: DeviceFrame(0),
    project: ProjectFrame(0),
};
const SCANNER: ScannerSnapshot = ScannerSnapshot { targets: TARGETS };
const STATE: ProcessorState = ProcessorState {
    gain: 3,
    align_branches: false,
};

fn open() -> ControlledHandoff<Region, Polling> {
    let setup = Setup {
        epoch: EPOCH,
        rate: RATE,
        inputs: 2,
        outputs: 2,
        queue_frames: 4096,
        slots: 2,
        slot_frames: 600,
        mode: Mode::OnePeriodLater,
        lease: 8192,
        hang_limit: 4800,
    };
    let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
    Lifecycle::open(
        setup,
        region,
        Polling::new(),
        Document {
            project: PROJECT,
            session: SESSION,
            revision: 0,
        },
    )
    .unwrap()
}

fn period<const N: usize>(
    callback: &mut Callback<Region, Polling>,
    first: u64,
    signal: [f32; 2],
) -> (PeriodReport, [[f32; N]; 2]) {
    let [first_in, second_in] = signal.map(|sample| [sample; N]);
    let mut out = [[-0.0; N]; 2];
    let [first_out, second_out] = &mut out;
    let report = callback.period(
        first,
        N,
        &[&first_in, &second_in],
        &mut [first_out, second_out],
    );
    let Report::Period(report) = report else {
        panic!("valid scripted device period was refused: {report:?}");
    };
    (report, out)
}

fn assert_silent<const N: usize>(report: PeriodReport, out: [[f32; N]; 2]) {
    assert!(matches!(report.output, Output::Silent(_)));
    assert!(out.iter().flatten().all(|sample| sample.to_bits() == 0));
}

enum ControlAction {
    Keep,
    Stop,
    Drop,
}

fn check_control_fence(action: ControlAction) {
    let ControlledHandoff {
        mut owner,
        mut callback,
        consumer: _consumer,
    } = open();
    let (mut worker, receipt) = prepare_current(&mut owner, SavedState::current(STATE))
        .unwrap()
        .restore()
        .unwrap();
    owner.acknowledge(&receipt).unwrap();
    let generation = worker.generation();

    let (priming, out) = period::<64>(&mut callback, 1000, [1.0, 2.0]);
    assert_eq!(priming.output, Output::Silent(Silence::Priming));
    assert_silent(priming, out);
    let initial = worker.run().unwrap();
    assert_eq!((initial.given.first, initial.given.frames), (1000, 64));
    assert_eq!((initial.status, initial.returned), (Ok(()), true));

    let owner = match action {
        ControlAction::Keep => Some(owner),
        ControlAction::Stop => {
            owner.stop();
            Some(owner)
        }
        ControlAction::Drop => {
            drop(owner);
            None
        }
    };
    let (next, next_out) = period::<64>(&mut callback, 1064, [1.0, 2.0]);
    let more = worker.run();
    let (last, last_out) = period::<64>(&mut callback, 1128, [1.0, 2.0]);

    if matches!(action, ControlAction::Keep) {
        assert_eq!(
            next.output,
            Output::Played {
                generation,
                sequence: 0
            }
        );
        assert_eq!(next_out, [[3.0; 64], [6.0; 64]]);
        let more = more.unwrap();
        assert_eq!(
            (more.given.sequence, more.status, more.returned),
            (1, Ok(()), true)
        );
        assert_eq!(
            last.output,
            Output::Played {
                generation,
                sequence: 1
            }
        );
        assert_eq!(last_out, [[3.0; 64], [6.0; 64]]);
    } else {
        assert_eq!(
            (
                next.output,
                more.map(|completed| completed.given.sequence),
                last.output
            ),
            (
                Output::Silent(Silence::Missed),
                None,
                Output::Silent(Silence::NoWorker)
            )
        );
        assert_silent(next, next_out);
        assert_silent(last, last_out);
    }

    if let Some(mut owner) = owner {
        owner.stop();
        owner.retire(worker.return_to_owner()).unwrap();
    }
}

#[test]
fn dropping_the_control_owner_fences_completed_output_and_fresh_offers() {
    check_control_fence(ControlAction::Drop);
}

#[test]
fn stopping_the_control_owner_fences_completed_output_and_fresh_offers() {
    check_control_fence(ControlAction::Stop);
}

#[test]
fn keeping_the_control_owner_plays_completed_output_and_posts_fresh_offers() {
    check_control_fence(ControlAction::Keep);
}

fn prepare_current(
    owner: &mut Lifecycle<Region>,
    saved: SavedState,
) -> Result<StartingWorker<Region>, LifecycleError> {
    let prepared = Prepared::new(from_project(service().snapshot()).unwrap()).unwrap();
    owner.prepare(prepared, MAPPING, &SCANNER, saved)
}

fn assert_outstanding(owner: &mut Lifecycle<Region>) {
    assert!(matches!(
        prepare_current(owner, SavedState::current(STATE)),
        Err(LifecycleError::OutstandingWorker)
    ));
}

fn play_with_replacement(
    handoff: &mut ControlledHandoff<Region, Polling>,
    generation: u32,
    stale: Option<&Acknowledgment>,
) {
    let (mut worker, receipt) = prepare_current(&mut handoff.owner, SavedState::current(STATE))
        .unwrap()
        .restore()
        .unwrap();
    assert_eq!(worker.generation().get(), generation);
    if let Some(stale) = stale {
        assert_eq!(
            handoff.owner.acknowledge(stale),
            Err(LifecycleError::StaleAcknowledgment)
        );
    }
    handoff.owner.acknowledge(&receipt).unwrap();
    let (priming, out) = period::<64>(&mut handoff.callback, 1000, [1.0, 2.0]);
    assert_eq!(priming.output, Output::Silent(Silence::Priming));
    assert_silent(priming, out);
    let first = worker.run().unwrap();
    assert_eq!((first.given.first, first.given.frames), (1000, 64));
    assert_eq!((first.status, first.returned), (Ok(()), true));
    let (played, out) = period::<64>(&mut handoff.callback, 1064, [1.0, 2.0]);
    assert_eq!(
        played.output,
        Output::Played {
            generation: worker.generation(),
            sequence: 0
        }
    );
    assert_eq!(out, [[3.0; 64], [6.0; 64]]);
    handoff.owner.stop();
    handoff.owner.retire(worker.return_to_owner()).unwrap();
}

#[test]
fn joined_starting_endpoint_drop_allows_replacement_after_stop() {
    let mut handoff = open();
    let starting = prepare_current(&mut handoff.owner, SavedState::current(STATE)).unwrap();
    thread::spawn(move || drop(starting)).join().unwrap();
    assert_outstanding(&mut handoff.owner);
    handoff.owner.stop();
    play_with_replacement(&mut handoff, 2, None);
}

#[test]
fn restored_endpoint_drop_withdraws_an_unattached_acknowledgment() {
    let mut handoff = open();
    let (worker, receipt) = prepare_current(&mut handoff.owner, SavedState::current(STATE))
        .unwrap()
        .restore()
        .unwrap();
    thread::spawn(move || drop(worker)).join().unwrap();
    assert_eq!(
        handoff.owner.acknowledge(&receipt),
        Err(LifecycleError::StaleAcknowledgment)
    );
    assert_outstanding(&mut handoff.owner);
    handoff.owner.stop();
    play_with_replacement(&mut handoff, 2, Some(&receipt));
}

#[test]
fn active_endpoint_unwind_allows_replacement_only_after_stop() {
    let mut handoff = open();
    let (worker, receipt) = prepare_current(&mut handoff.owner, SavedState::current(STATE))
        .unwrap()
        .restore()
        .unwrap();
    handoff.owner.acknowledge(&receipt).unwrap();
    let exited = thread::spawn(move || {
        let _owned_endpoint = worker;
        panic!("controlled worker unwind outside held work");
    })
    .join();
    assert!(exited.is_err());
    assert_outstanding(&mut handoff.owner);
    handoff.owner.stop();
    play_with_replacement(&mut handoff, 2, Some(&receipt));
}

#[test]
fn stop_before_drop_keeps_a_live_endpoint_fenced_until_it_returns() {
    let mut handoff = open();
    let (worker, receipt) = prepare_current(&mut handoff.owner, SavedState::current(STATE))
        .unwrap()
        .restore()
        .unwrap();
    handoff.owner.acknowledge(&receipt).unwrap();
    handoff.owner.stop();
    thread::spawn(|| ()).join().unwrap();
    assert_outstanding(&mut handoff.owner);
    thread::spawn(move || drop(worker)).join().unwrap();
    play_with_replacement(&mut handoff, 2, Some(&receipt));
}

#[test]
fn abandoned_endpoints_reclaim_all_desk_entries_across_65_registrations() {
    let mut handoff = open();
    for generation in 1..=65 {
        let starting = prepare_current(&mut handoff.owner, SavedState::current(STATE))
            .unwrap_or_else(|error| panic!("registration {generation}: {error:?}"));
        drop(starting);
        handoff.owner.stop();
    }
    assert!(handoff.owner.acknowledged().is_none());
    assert_eq!(handoff.owner.position(), 0);
    play_with_replacement(&mut handoff, 66, None);
}

#[test]
fn discarding_an_explicit_return_leaves_the_proof_for_a_retiring_owner() {
    let mut handoff = open();
    let returned = prepare_current(&mut handoff.owner, SavedState::current(STATE))
        .unwrap()
        .return_to_owner();
    handoff.owner.stop();
    assert_outstanding(&mut handoff.owner);
    drop(returned);
    play_with_replacement(&mut handoff, 2, None);
}

#[test]
fn a_discarded_restore_failure_retires_its_unattached_worker_on_stop() {
    let mut handoff = open();
    let starting = prepare_current(
        &mut handoff.owner,
        SavedState {
            format: 0,
            processor: STATE,
        },
    )
    .unwrap();
    let Err(failure) = starting.restore() else {
        panic!("unknown controlled processor state format restored");
    };
    assert_eq!(failure.reason, RestoreError::UnknownFormat);
    drop(failure);
    handoff.owner.stop();
    play_with_replacement(&mut handoff, 2, None);
}

#[test]
fn active_retirement_rejection_returns_the_proof_for_one_explicit_retry() {
    let mut handoff = open();
    let (worker, receipt) = prepare_current(&mut handoff.owner, SavedState::current(STATE))
        .unwrap()
        .restore()
        .unwrap();
    handoff.owner.acknowledge(&receipt).unwrap();
    let returned = handoff.owner.retire(worker.return_to_owner()).unwrap_err();
    handoff.owner.stop();
    assert_outstanding(&mut handoff.owner);
    handoff.owner.retire(returned).unwrap();
    play_with_replacement(&mut handoff, 2, Some(&receipt));
}

#[test]
fn negotiated_lifecycle_refuses_a_plan_smaller_than_its_slot() {
    let mut handoff = open();
    let mut plan = from_project(service().snapshot()).unwrap();
    plan.config.period_capacity = 256;
    assert!(matches!(
        handoff.owner.prepare(
            Prepared::new(plan).unwrap(),
            MAPPING,
            &SCANNER,
            SavedState::current(STATE)
        ),
        Err(LifecycleError::Device)
    ));
    assert!(handoff.owner.acknowledged().is_none());
    play_with_replacement(&mut handoff, 1, None);
}

#[test]
fn failed_restore_keeps_the_committed_edit_and_detaches_old_sound() {
    let mut service = service();
    let mut handoff = open();
    let base = Prepared::new(from_project(service.snapshot()).unwrap()).unwrap();
    let initial = base.descriptor().clone();
    let starting = handoff
        .owner
        .prepare(base, MAPPING, &SCANNER, SavedState::current(STATE))
        .unwrap();
    let (mut original, ready) = thread::spawn(move || starting.restore().unwrap())
        .join()
        .unwrap();
    assert_eq!(*ready.descriptor(), initial);
    assert_eq!(ready.prepared_on(), thread::current().id());
    assert_ne!(ready.prepared_on(), ready.restored_on());
    assert_eq!(original.readback().state, STATE);
    handoff.owner.acknowledge(&ready).unwrap();
    let prime = period::<64>(&mut handoff.callback, 0, [1.0, 2.0]);
    assert_eq!(prime.0.output, Output::Silent(Silence::Priming));
    let completed = original.run().unwrap();
    assert_eq!(
        (
            completed.given.sequence,
            completed.status,
            completed.returned
        ),
        (0, Ok(()), true)
    );
    let old_generation = original.generation();

    let edit = request(0, 1, change_tempo(quarter(16, 1), 96));
    let receipt = service.submit(edit.clone()).unwrap();
    let transaction = receipt.transaction().unwrap();
    handoff
        .owner
        .observe_revision(service.revision().get())
        .unwrap();
    assert!(handoff.owner.is_mismatched());
    let changed = Prepared::new(from_project(service.snapshot()).unwrap()).unwrap();
    assert!(matches!(
        handoff
            .owner
            .prepare(changed, MAPPING, &SCANNER, SavedState::current(STATE)),
        Err(LifecycleError::OutstandingWorker)
    ));
    let (report, out) = period::<64>(&mut handoff.callback, 64, [8.0, 9.0]);
    assert_silent(report, out);
    assert!(original.run().is_none());
    assert!(original.stop_now(DeviceFrame(handoff.owner.position())));
    handoff.owner.retire(original.return_to_owner()).unwrap();

    let changed = Prepared::new(from_project(service.snapshot()).unwrap()).unwrap();
    let stale_format = SavedState {
        format: 0,
        processor: STATE,
    };
    let attempted = handoff
        .owner
        .prepare(changed, MAPPING, &SCANNER, stale_format)
        .unwrap();
    let Err(failure) = attempted.restore() else {
        panic!("unknown controlled processor state format restored");
    };
    assert_eq!(failure.reason, RestoreError::UnknownFormat);
    handoff.owner.retire(failure.returned).unwrap();
    assert_eq!(handoff.owner.acknowledged(), Some(&initial));
    assert!(handoff.owner.is_mismatched());
    assert_eq!(
        handoff.owner.acknowledge(&ready),
        Err(LifecycleError::StaleAcknowledgment)
    );
    let (report, out) = period::<64>(&mut handoff.callback, 128, [8.0, 9.0]);
    assert_silent(report, out);
    assert_eq!(
        frames_at(service.snapshot(), RATE),
        [384_000, 504_000, 864_000]
    );
    assert_eq!(service.submit(edit.clone()).unwrap(), receipt);
    handoff
        .owner
        .observe_revision(service.revision().get())
        .unwrap();
    assert!(handoff.owner.is_mismatched());
    assert_eq!(service.revision().get(), 1);
    assert_eq!(service.undo_stack().collect::<Vec<_>>(), [transaction]);
    assert_eq!(service.redo_stack().len(), 0);

    let undo = service.submit(request(1, 2, Action::Undo)).unwrap();
    handoff.owner.observe_revision(undo.revision.get()).unwrap();
    assert_eq!(service.submit(edit).unwrap(), receipt);
    assert_eq!(
        (service.revision().get(), service.undo_stack().len()),
        (2, 0)
    );
    assert_eq!(service.redo_stack().collect::<Vec<_>>(), [transaction]);
    assert_eq!(handoff.owner.acknowledged(), Some(&initial));
    assert!(handoff.owner.is_mismatched());

    let redo = service.submit(request(2, 3, Action::Redo)).unwrap();
    handoff.owner.observe_revision(redo.revision.get()).unwrap();
    let restored = Prepared::new(from_project(service.snapshot()).unwrap()).unwrap();
    let current = restored.descriptor().clone();
    let mapping = FrameMap {
        device: DeviceFrame(handoff.owner.position()),
        project: ProjectFrame(0),
    };
    let (mut worker, ready) = handoff
        .owner
        .prepare(restored, mapping, &SCANNER, SavedState::current(STATE))
        .unwrap()
        .restore()
        .unwrap();
    handoff.owner.acknowledge(&ready).unwrap();
    assert_eq!(handoff.owner.acknowledged(), Some(&current));
    assert!(!handoff.owner.is_mismatched());
    assert_ne!(worker.generation(), old_generation);
    let (report, out) = period::<64>(&mut handoff.callback, 192, [1.0, 2.0]);
    assert_silent(report, out);
    let completed = worker.run().unwrap();
    assert_eq!(
        (
            completed.given.sequence,
            completed.status,
            completed.returned
        ),
        (3, Ok(()), true)
    );
    let (report, out) = period::<64>(&mut handoff.callback, 256, [7.0, 8.0]);
    assert_eq!(
        report.output,
        Output::Played {
            generation: worker.generation(),
            sequence: 3
        }
    );
    assert_eq!(out, [[3.0; 64], [6.0; 64]]);
    assert_eq!(worker.readback().state, STATE);
    assert_eq!(service.revision().get(), 3);
    assert_eq!(service.undo_stack().collect::<Vec<_>>(), [transaction]);
    assert_eq!(service.redo_stack().len(), 0);
    handoff.owner.stop();
    handoff.owner.retire(worker.return_to_owner()).unwrap();
}

#[test]
fn cancellation_and_fresh_generation_reuse_cannot_attach_a_stale_receipt() {
    let service = service();
    let plan = from_project(service.snapshot()).unwrap();
    let mut first = open();
    let mut fresh = open();
    let (original, from_other_region) = first
        .owner
        .prepare(
            Prepared::new(plan.clone()).unwrap(),
            MAPPING,
            &SCANNER,
            SavedState::current(STATE),
        )
        .unwrap()
        .restore()
        .unwrap();
    let (mut successor, own) = fresh
        .owner
        .prepare(
            Prepared::new(plan.clone()).unwrap(),
            MAPPING,
            &SCANNER,
            SavedState::current(STATE),
        )
        .unwrap()
        .restore()
        .unwrap();

    assert_eq!(original.generation().get(), 1);
    assert_eq!(successor.generation(), original.generation());
    assert_eq!(from_other_region.descriptor(), own.descriptor());
    assert_eq!(
        fresh.owner.acknowledge(&from_other_region),
        Err(LifecycleError::StaleAcknowledgment)
    );
    assert!(fresh.owner.acknowledged().is_none());
    let (report, out) = period::<64>(&mut fresh.callback, 0, [1.0; 2]);
    assert_silent(report, out);
    assert!(successor.run().is_none());

    first.owner.stop();
    assert_eq!(
        first.owner.acknowledge(&from_other_region),
        Err(LifecycleError::StaleAcknowledgment)
    );
    let original = original.return_to_owner();
    let proof = fresh
        .owner
        .retire(original)
        .expect_err("foreign proof must remain usable by its owner");
    first.owner.retire(proof).unwrap();

    fresh.owner.acknowledge(&own).unwrap();
    assert_eq!(
        fresh.owner.acknowledge(&own),
        Err(LifecycleError::StaleAcknowledgment)
    );
    let (report, out) = period::<64>(&mut fresh.callback, 64, [1.0; 2]);
    assert_silent(report, out);
    assert_eq!(successor.run().unwrap().given.sequence, 1);
    fresh.owner.stop();
    fresh.owner.retire(successor.return_to_owner()).unwrap();

    let starting = first
        .owner
        .prepare(
            Prepared::new(plan).unwrap(),
            MAPPING,
            &SCANNER,
            SavedState::current(STATE),
        )
        .unwrap();
    first.owner.stop();
    first.owner.retire(starting.return_to_owner()).unwrap();
    assert!(first.owner.acknowledged().is_none());
    let (report, out) = period::<64>(&mut first.callback, 0, [1.0; 2]);
    assert_silent(report, out);
}

#[test]
fn returned_pending_worker_cannot_be_acknowledged_even_before_reclamation() {
    let service = service();
    let plan = from_project(service.snapshot()).unwrap();
    let mut handoff = open();
    let (worker, receipt) = handoff
        .owner
        .prepare(
            Prepared::new(plan).unwrap(),
            MAPPING,
            &SCANNER,
            SavedState::current(STATE),
        )
        .unwrap()
        .restore()
        .unwrap();
    let returned = thread::spawn(move || worker.return_to_owner())
        .join()
        .unwrap();
    assert_eq!(
        handoff.owner.acknowledge(&receipt),
        Err(LifecycleError::StaleAcknowledgment)
    );
    assert!(handoff.owner.acknowledged().is_none());
    handoff.owner.retire(returned).unwrap();
}

#[test]
fn plan_exceeding_release_reserve_by_one_preserves_acknowledgment_and_history() {
    let service = service();
    let mut handoff = open();
    let mut plan = from_project(service.snapshot()).unwrap();
    let prior = plan.descriptor.clone();
    let (worker, ready) = handoff
        .owner
        .prepare(
            Prepared::new(plan.clone()).unwrap(),
            MAPPING,
            &SCANNER,
            SavedState::current(STATE),
        )
        .unwrap()
        .restore()
        .unwrap();
    handoff.owner.acknowledge(&ready).unwrap();
    handoff.owner.stop();
    handoff.owner.retire(worker.return_to_owner()).unwrap();

    // Three events in a 256-frame window, one distinct held key and two
    // reserved stop markers require six entries. Five has to be rejected.
    plan.events = [
        EventKind::Attack {
            channel: 0,
            key: PASS_KEY,
        },
        EventKind::Marker(1),
        EventKind::Marker(2),
    ]
    .map(|kind| Event {
        at: ProjectFrame(0),
        recipient: Recipient::First,
        kind,
    })
    .into();
    plan.config.event_capacity = 5;
    assert!(matches!(
        Prepared::new(plan.clone()),
        Err(PrepareError::Capacity)
    ));
    assert_eq!(handoff.owner.acknowledged(), Some(&prior));
    assert_eq!(service.revision().get(), 0);
    assert_eq!(service.undo_stack().len(), 0);
    assert_eq!(service.redo_stack().len(), 0);

    plan.config.event_capacity = 6;
    let prepared = Prepared::new(plan).unwrap();
    let wrong_scan = ScannerSnapshot::new([TARGETS[1], TARGETS[0]]);
    assert!(matches!(
        handoff
            .owner
            .prepare(prepared, MAPPING, &wrong_scan, SavedState::current(STATE)),
        Err(LifecycleError::Targets)
    ));
    assert_eq!(handoff.owner.acknowledged(), Some(&prior));
}

#[test]
fn unplaced_core_clip_refuses_the_whole_projection_before_dispatch() {
    use librecompose_project_core::{
        Anchor, Clip, ClipId, ElapsedTime, Media, Project, ProjectId, Rational, Source,
        SourceFrame, SourceId, SourceRange, Track, TrackId,
    };

    let source = SourceId::new(TAKE_SOURCE).unwrap();
    let clip = Clip::new(
        ClipId::new(project::TAKE).unwrap(),
        source,
        SourceRange::new(SourceFrame::new(0), SourceFrame::new(8)).unwrap(),
        Anchor::Elapsed(ElapsedTime::from_seconds(
            Rational::new(i64::MAX, 1).unwrap(),
        )),
    );
    let media = Media::new(
        [Source::new(source, SampleRate::new(48_000).unwrap(), 8).unwrap()],
        [Track::new(TrackId::new(0xa322).unwrap(), [clip]).unwrap()],
    )
    .unwrap();
    let project = Project::with_media(
        ProjectId::new(PROJECT).unwrap(),
        project::bars(1),
        None,
        media,
    )
    .unwrap();
    let playback = project.playback(SampleRate::new(RATE).unwrap()).unwrap();
    assert!(matches!(
        playback.unplaced(),
        [Unplaced::Clip {
            error: TempoError::FrameOutOfRange,
            ..
        }]
    ));
    assert!(matches!(from_project(&project), Err(PrepareError::Range)));
}

#[test]
fn real_project_ranges_and_silent_score_markers_reach_the_worker() {
    let service = service();
    let mut handoff = open();
    let plan = from_project(service.snapshot()).unwrap();
    let (mut worker, acknowledgment) = handoff
        .owner
        .prepare(
            Prepared::new(plan).unwrap(),
            MAPPING,
            &SCANNER,
            SavedState::current(STATE),
        )
        .unwrap()
        .restore()
        .unwrap();
    handoff.owner.acknowledge(&acknowledgment).unwrap();
    for first in (0..768_000).step_by(600) {
        let (report, out) = period::<600>(&mut handoff.callback, first, [0.0; 2]);
        assert!(out.iter().flatten().all(|sample| sample.to_bits() == 0));
        if first > 0 {
            assert_eq!(
                report.output,
                Output::Played {
                    generation: worker.generation(),
                    sequence: first / 600 - 1,
                }
            );
        }
        let completed = worker.run().unwrap();
        assert_eq!(
            (completed.given.first, completed.status, completed.returned),
            (first, Ok(()), true)
        );
    }
    let final_offer = period::<600>(&mut handoff.callback, 768_000, [0.0; 2]);
    assert_eq!(
        final_offer.0.output,
        Output::Played {
            generation: worker.generation(),
            sequence: 1279
        }
    );
    assert_eq!(worker.run().unwrap().status, Ok(()));

    let mut block = 0;
    let mut points = Vec::new();
    let mut next_source = [0; 2];
    for entry in worker.trace() {
        match *entry {
            Trace::Block {
                project: ProjectFrame(first),
                ..
            } => block = first,
            Trace::Event {
                recipient: Recipient::Second,
                offset,
                kind:
                    EventKind::Attack {
                        channel: 0,
                        key: PASS_KEY,
                    },
            } => points.push((block + offset as i64, "attack")),
            Trace::Event {
                recipient: Recipient::Second,
                offset,
                kind:
                    EventKind::Release {
                        channel: 0,
                        key: PASS_KEY,
                    },
            } => points.push((block + offset as i64, "release")),
            Trace::Clip {
                source,
                recipient,
                offset,
                source_start: SourceFrame(start),
                frames,
            } => {
                let (index, initial, end, route) = match source {
                    TAKE_SOURCE => (0, 0, 768_000, Recipient::First),
                    CLIP_SOURCE => (1, 480_000, 96_000, Recipient::Second),
                    _ => panic!("unexpected source in worker trace"),
                };
                assert_eq!(recipient, route);
                assert_eq!(start, next_source[index]);
                next_source[index] += frames as u64;
                assert!(next_source[index] <= end);
                assert_eq!(block + offset as i64, initial + start as i64);
                if source == CLIP_SOURCE && start == 0 {
                    points.push((block + offset as i64, "clip"));
                }
            }
            _ => {}
        }
    }
    assert_eq!(next_source, [768_000, 96_000]);
    assert_eq!(
        points,
        [
            (96_000, "attack"),
            (120_000, "release"),
            (480_000, "attack"),
            (480_000, "clip"),
            (504_000, "release"),
        ]
    );
    assert_eq!(worker.readback().held_keys, 0);
    assert_eq!(service.revision().get(), 0);
    assert_eq!(service.undo_stack().len(), 0);
    handoff.owner.stop();
    handoff.owner.retire(worker.return_to_owner()).unwrap();
}
