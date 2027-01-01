//! Count the A3 executor on the thread that takes and returns real A2a slots.

#[path = "rig/counting.rs"]
mod counting;
#[path = "../../../native/audio-host/harness/workloads/mod.rs"]
mod workloads;

use std::hint::black_box;

use librecompose_audio_host::{Completed, Executor};

use counting::{Counting, allocations};
use workloads::exchange::LocalWorker;
use workloads::script::{Probe, fault_and_replacement, workload_patterns};

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const COUNTED: Probe = Probe {
    calibrate,
    run: counted,
};

fn calibrate() {
    let start = allocations();
    let mut bytes = black_box(vec![0_u8; 10]);
    bytes.reserve_exact(1_000);
    drop(black_box(bytes));
    drop(black_box(Box::new(7)));
    // Zeroed, grown, freed, allocated, freed. This runs on each actual
    // worker thread before its first measurement.
    assert_eq!(allocations() - start, 5);
}

fn counted(executor: &mut Executor, worker: &mut LocalWorker) -> Option<Completed> {
    let start = allocations();
    let completed = executor.run(worker);
    let operations = allocations() - start;
    assert_eq!(operations, 0, "allocator operations for {completed:?}");
    completed
}

#[test]
fn actual_held_work_allocates_nothing_on_two_recipient_workloads() {
    workload_patterns(COUNTED);
    println!("562 measured take-to-complete calls, zero allocation/reallocation/free operations");
}

#[test]
fn cold_failure_recovery_and_graph_replacement_allocate_nothing() {
    fault_and_replacement(COUNTED);
    println!(
        "10 measured take-to-complete calls including cold, failure, recovery and replacement, zero allocation/reallocation/free operations"
    );
}

#[test]
fn gap_navigation_oversize_and_graph_delay_allocate_nothing_during_held_work() {
    use std::sync::Arc;

    use librecompose_audio_handoff::{
        Epoch, Mode, Output, Polling, Report, Setup, SharedRegion, Silence,
    };
    use librecompose_audio_host::fixtures::first_plan;
    use librecompose_audio_host::{
        Context, DeviceFrame, FrameMap, Prepared, ProcessError, ProcessorState, ProjectFrame, Trace,
    };

    let setup = Setup {
        epoch: Epoch(1),
        rate: 48_000,
        inputs: 2,
        outputs: 2,
        queue_frames: 64,
        slot_frames: 64,
        slots: 2,
        lease: 512,
        hang_limit: 512,
        mode: Mode::OnePeriodLater,
    };
    let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
    let mut handoff = setup.prepare(region, Polling::new()).unwrap();
    let enlisted = handoff.control.enlist().unwrap();
    let mut worker = handoff.control.open_worker(&enlisted).unwrap();
    handoff.control.attach(&enlisted).unwrap();

    let mut plan = first_plan();
    plan.config.capacity = 16;
    plan.config.period_capacity = 32;
    plan.descriptor.latency = 5;
    plan.contexts.push(Context {
        at: ProjectFrame(1040),
        project: ProjectFrame(-128),
        jump: true,
        ..plan.contexts[0]
    });
    let mut executor = Executor::new(
        Prepared::new(plan).unwrap(),
        FrameMap {
            device: DeviceFrame(1000),
            project: ProjectFrame(1000),
        },
        ProcessorState::default(),
    )
    .unwrap();
    calibrate();

    let schedule = [
        (1000, 16, 0),
        (1024, 16, 8),
        (1040, 16, 0),
        (1056, 16, 0),
        (1072, 48, 0),
        (1120, 48, 0),
    ];
    let input = [[0.25; 64], [-0.5; 64]];
    for (sequence, (first, frames, lost)) in schedule.into_iter().enumerate() {
        let mut output = [[f32::NAN; 64]; 2];
        let [left, right] = &mut output;
        let Report::Period(report) = handoff.callback.period(
            first,
            frames,
            &[&input[0][..frames], &input[1][..frames]],
            &mut [&mut left[..frames], &mut right[..frames]],
        ) else {
            panic!("expected an actual offered period");
        };
        assert_eq!(report.lost, lost);
        match sequence {
            0 => assert_eq!(report.output, Output::Silent(Silence::Priming)),
            4 => assert_eq!(report.output, Output::Silent(Silence::OtherLength)),
            _ => {
                assert_eq!(
                    report.output,
                    Output::Played {
                        generation: enlisted.generation(),
                        sequence: sequence as u64 - 1
                    }
                );
                for (channel, &amplitude) in output.iter().zip(&[0.25_f32, -0.5]) {
                    let priming = if sequence == 5 { frames } else { 5 };
                    assert!(
                        channel[..priming]
                            .iter()
                            .all(|sample| sample.to_bits() == 0)
                    );
                    assert!(
                        channel[priming..frames]
                            .iter()
                            .all(|sample| sample.to_bits() == amplitude.to_bits())
                    );
                }
            }
        }
        let completed = counted(&mut executor, &mut worker).unwrap();
        assert_eq!(
            (
                completed.given.sequence,
                completed.given.first,
                completed.given.frames,
                completed.given.passed_by
            ),
            (sequence as u64, first, frames, lost)
        );
        assert!(completed.returned);
        assert_eq!(
            completed.status,
            if frames == 16 {
                Ok(())
            } else {
                Err(ProcessError::PeriodSize)
            }
        );
    }
    assert!(executor.trace().contains(&Trace::Gap {
        from: DeviceFrame(1016),
        to: DeviceFrame(1024)
    }));
    assert!(executor.trace().contains(&Trace::Reset {
        device: DeviceFrame(1024),
        stopped: false
    }));
    assert!(executor.trace().contains(&Trace::Reset {
        device: DeviceFrame(1040),
        stopped: false
    }));
    assert!(executor.trace().iter().any(|trace| matches!(
        trace,
        Trace::Block {
            device: DeviceFrame(1040),
            project: ProjectFrame(-128),
            ..
        }
    )));
}
