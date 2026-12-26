//! Count allocations with the calibrated A3 rig and a compiled project.

#[path = "rig/counting.rs"]
mod counting;
#[path = "../../../native/audio-host/fixtures/score_passage.rs"]
mod score_passage;

use std::hint::black_box;
use std::sync::Arc;

use librecompose_audio_handoff::{Callback, Output, Polling, Report, SharedRegion};
use librecompose_audio_host::lifecycle::ScannerSnapshot;
use librecompose_audio_host::score::ScoreLifecycle;
use librecompose_audio_host::{DeviceFrame, EventKind, ProjectFrame, Recipient, Trace};
use librecompose_project_core::{
    Action, Command, CommandService, OperationId, PerformancePosition, Playability, Request,
    SampleRate,
};

use counting::{Counting, allocations};
use score_passage::{PROJECT, SESSION, TARGETS, document, passage, settings, setup, tempo};

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn compiled_score_and_replacement_use_no_allocator_while_holding_periods() {
    // Same allocation, reallocation and free calibration as a3_allocations.
    let start = allocations();
    let mut bytes = black_box(vec![0_u8; 10]);
    bytes.reserve_exact(1_000);
    drop(black_box(bytes));
    drop(black_box(Box::new(7)));
    assert_eq!(allocations() - start, 5);

    let rate = SampleRate::new(48_000).unwrap();
    let mut service = CommandService::open(passage(rate, 120, true, 1), SESSION);
    let project = service.snapshot();
    let setup = setup(rate.hertz(), 1024);
    let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
    let mut handoff = ScoreLifecycle::open(
        setup,
        region,
        Polling::new(),
        document(project),
        project,
        SESSION,
    )
    .unwrap();
    let scanner = ScannerSnapshot::new(TARGETS);
    let inputs = [&[0.0; 1024][..]; 2];
    let mut left = [0.0; 1024];
    let mut right = [0.0; 1024];
    let mut offer = |callback: &mut Callback<Arc<SharedRegion>, Polling>, position| {
        let before = allocations();
        let report = callback.period(position, 1024, &inputs, &mut [&mut left, &mut right]);
        assert_eq!(allocations() - before, 0);
        let Report::Period(report) = report else {
            panic!("synthetic period refused")
        };
        report
    };
    let mut detached = [0; 2];
    let mut preparation = [0; 2];
    let mut held = [0; 2];
    let mut idle = [0; 2];
    let mut position = 0;
    for pass in 0..2 {
        if pass != 0 {
            service
                .submit(Request {
                    project: PROJECT,
                    session: SESSION,
                    expected: service.revision(),
                    operation: OperationId::new(1).unwrap(),
                    action: Action::Edit {
                        commands: vec![Command::SetTempo {
                            at: PerformancePosition::ORIGIN,
                            mark: tempo(96),
                        }],
                        playability: Playability::Report,
                    },
                })
                .unwrap();
        }
        let options = settings(rate, true);
        let before = allocations();
        let compilation = handoff
            .owner
            .request(service.snapshot(), options)
            .unwrap()
            .compile()
            .unwrap();
        let length = u64::try_from(compilation.score().end_frame().get()).unwrap();
        let starting = handoff.owner.start(compilation, &scanner).unwrap();
        preparation[pass] = allocations() - before;
        assert!(matches!(
            offer(&mut handoff.callback, position).output,
            Output::Silent(_)
        ));
        position += 1024;
        detached[pass] += 1;

        let before_restore = allocations();
        let (mut worker, acknowledgment) = starting.restore().unwrap();
        preparation[pass] += allocations() - before_restore;
        assert!(matches!(
            offer(&mut handoff.callback, position).output,
            Output::Silent(_)
        ));
        position += 1024;
        detached[pass] += 1;
        let cutoff = position + length;

        let before_idle = allocations();
        assert_eq!(worker.run(), None);
        assert_eq!(allocations() - before_idle, 0);
        idle[pass] += 1;
        handoff
            .owner
            .acknowledge(&acknowledgment, &scanner)
            .unwrap();
        while position <= cutoff + 1024 {
            let report = offer(&mut handoff.callback, position);
            let before_held = allocations();
            let completed = worker.run().unwrap();
            let operations = allocations() - before_held;
            assert_eq!(operations, 0, "allocator operations for {completed:?}");
            assert!(completed.returned);
            assert_eq!(completed.status, Ok(()));
            assert_eq!(completed.given.sequence, report.sequence);
            if held[pass] == 0 {
                assert!(matches!(worker.trace().first(), Some(Trace::Block {
                    device: DeviceFrame(first), project: ProjectFrame(0), ..
                }) if *first == position));
                assert!(worker.trace().contains(&Trace::Event {
                    recipient: Recipient::First,
                    offset: 0,
                    kind: EventKind::Attack {
                        channel: 0,
                        key: 64
                    },
                }));
            }
            held[pass] += 1;
            worker.clear_trace();
            position += 1024;
        }
        assert_eq!(worker.readback().held_keys, 0);
        assert_eq!(worker.readback().sustained_channels, 0);
        handoff.owner.cancel();
        handoff.owner.retire(worker.return_to_owner()).unwrap();
    }
    assert_eq!(detached, [2, 2]);
    assert_eq!(held, [845, 939]);
    assert!(preparation.iter().all(|count| *count > 0));
    println!("allocator operations during initial and replacement preparation: {preparation:?}");
    println!(
        "detached callback calls: {detached:?}; idle worker polls: {idle:?}; held calls including both delayed first takes: {held:?}"
    );
    println!(
        "zero allocation, reallocation or free operations in those callback and held-worker calls"
    );
}
