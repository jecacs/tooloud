#![forbid(unsafe_code)]

#[path = "../harness/workloads/mod.rs"]
mod workloads;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use librecompose_audio_handoff::{Gone, Output, Polling, Silence};
use librecompose_audio_host::Executor;

use workloads::exchange::{RATE, SLOT, handoff, period};
use workloads::fixture::{PATTERNS, Passage, Pattern, WARMUP};
use workloads::script::{Probe, fault_and_replacement, workload_patterns};

const UNCOUNTED: Probe = Probe {
    calibrate: || {},
    run: Executor::run,
};

#[test]
fn two_recipient_order_and_stop_bursts_on_actual_worker() {
    workload_patterns(UNCOUNTED);
}

#[test]
fn first_period_after_fault_and_graph_replacement() {
    fault_and_replacement(UNCOUNTED);
}

#[derive(Default)]
struct Observations {
    callback: Vec<u128>,
    worker: Vec<u128>,
    misses: usize,
    no_slot: usize,
}

impl Observations {
    fn record(&mut self, elapsed: Duration, outcome: Output) {
        self.callback.push(elapsed.as_nanos());
        self.misses += usize::from(outcome == Output::Silent(Silence::Missed));
        self.no_slot += usize::from(outcome == Output::Silent(Silence::NoSlot));
    }

    fn print(mut self, workload: &str, frames: usize) {
        println!(
            "{workload} / {frames} frames: callback {}; worker {}; missed={} no-slot={}",
            distribution(&mut self.callback),
            distribution(&mut self.worker),
            self.misses,
            self.no_slot
        );
    }
}

fn distribution(samples: &mut [u128]) -> String {
    let count = samples.len();
    if count == 0 {
        return "n=0".to_owned();
    }
    samples.sort_unstable();
    let quantile = |percent: usize| samples[(count * percent).div_ceil(100) - 1];
    format!(
        "n={count} p50={} p95={} p99={} max={} ns",
        quantile(50),
        quantile(95),
        quantile(99),
        samples[count - 1]
    )
}

struct StopPolling(Arc<AtomicBool>);

impl Drop for StopPolling {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

#[test]
fn uninstrumented_monotonic_thread_trial() {
    for pattern in &PATTERNS {
        monotonic_trial(pattern);
    }
}

fn monotonic_trial(pattern: &Pattern) {
    let passage = Passage::pattern(pattern, false);
    let mut executor = passage.executor(0, 1, 1);
    let mut exchange = handoff(Polling::new());
    let registration = exchange.control.enlist().unwrap();
    let generation = registration.generation();
    let mut worker = exchange.control.open_worker(&registration).unwrap();

    let exit = Arc::new(AtomicBool::new(false));
    let stop = StopPolling(Arc::clone(&exit));
    let ready = Arc::new(AtomicBool::new(false));
    let worker_ready = Arc::clone(&ready);
    let mut completed = Vec::with_capacity(passage.steps.len());
    let worker_thread = thread::spawn(move || {
        worker_ready.store(true, Ordering::Release);
        while !exit.load(Ordering::Acquire) {
            let before = Instant::now();
            if let Some(result) = executor.run(&mut worker) {
                let elapsed = before.elapsed().as_nanos();
                assert!(result.returned);
                assert_eq!(result.status, Ok(()));
                assert!(completed.len() < completed.capacity());
                completed.push((result.given.sequence, result.given.frames, elapsed));
                executor.clear_trace();
            } else {
                thread::yield_now();
            }
        }
        completed
    });
    let watchdog = Instant::now() + Duration::from_secs(5);
    while !ready.load(Ordering::Acquire) {
        assert!(
            Instant::now() < watchdog,
            "timing worker did not report ready"
        );
        thread::yield_now();
    }
    exchange.control.attach(&registration).unwrap();

    let mut warm = Observations::default();
    let mut measured = BTreeMap::<usize, Observations>::new();
    let mut output = [[f32::NAN; SLOT]; 2];
    let start = Instant::now();
    for (index, step) in passage.steps.into_iter().enumerate() {
        let target = start + Duration::from_nanos(step.first(0) * 1_000_000_000 / u64::from(RATE));
        if let Some(wait) = target.checked_duration_since(Instant::now()) {
            thread::sleep(wait);
        }
        let before = Instant::now();
        let report = period(
            &mut exchange.callback,
            step.first(0),
            step.frames,
            &mut output,
        );
        let elapsed = before.elapsed();
        assert_eq!(report.sequence, index as u64);
        match report.output {
            Output::Played {
                generation: actual,
                sequence,
            } => {
                assert_eq!((actual, sequence), (generation, index as u64));
            }
            Output::Silent(Silence::Missed | Silence::NoSlot) => {}
            other => panic!("unexpected timing trial result: {other:?}"),
        }
        step.check_output(1, &output, matches!(report.output, Output::Silent(_)));
        if index < WARMUP {
            warm.record(elapsed, report.output);
        } else {
            measured
                .entry(step.frames)
                .or_default()
                .record(elapsed, report.output);
        }
    }

    drop(stop);
    let (gone, result) = Gone::joined(registration, worker_thread);
    assert!(exchange.control.reclaim(gone));
    exchange.control.close(exchange.callback);
    let completed = result.unwrap();
    println!(
        "{}: worker returned {} slots including warmups and late completions",
        pattern.name,
        completed.len()
    );
    for (sequence, frames, elapsed) in completed {
        let observations = if sequence < WARMUP as u64 {
            &mut warm
        } else {
            measured.get_mut(&frames).unwrap()
        };
        observations.worker.push(elapsed);
    }
    warm.print(&format!("{} warmup", pattern.name), 256);
    for (frames, observations) in measured {
        observations.print(pattern.name, frames);
    }
}
