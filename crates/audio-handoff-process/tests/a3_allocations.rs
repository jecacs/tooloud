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
