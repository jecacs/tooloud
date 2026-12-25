//! Compare each sample against the literal offline graph reference fixture.

use std::sync::Arc;

use librecompose_audio_handoff::{
    Callback, Epoch, Generation, Gone, Handoff, Mode, Output, Polling, Report, Setup, SharedRegion,
    Silence, Worker,
};
use librecompose_audio_host::lifecycle::{Document, Lifecycle, SavedState, ScannerSnapshot};
use librecompose_audio_host::{
    Config, Context, Descriptor, DeviceFrame, Executor, FrameMap, Plan, Prepared, ProcessorState,
    ProjectFrame, Target,
};
use librecompose_project_core::Rational;

const PERIOD: usize = 1024;
const LENGTH: usize = 4096;
const IMPULSES: [usize; 8] = [0, 63, 64, 65, 255, 256, 257, 1003];

fn setup() -> Setup {
    Setup {
        epoch: Epoch(1),
        rate: 48_000,
        inputs: 2,
        outputs: 2,
        queue_frames: 4096,
        slots: 2,
        slot_frames: PERIOD,
        mode: Mode::OnePeriodLater,
        lease: 8192,
        hang_limit: 4096,
    }
}

fn handoff() -> Handoff<Arc<SharedRegion>, Polling> {
    let setup = setup();
    let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
    setup.prepare(region, Polling::new()).unwrap()
}

fn plan(capacity: usize, latency: usize, graph_revision: u64) -> Prepared {
    Prepared::new(Plan {
        descriptor: Descriptor {
            version: 1,
            project: 45,
            session: 98,
            revision: 1,
            epoch: Epoch(1),
            rate: 48_000,
            plan: graph_revision,
            graph_revision,
            audio_revision: graph_revision,
            targets: [Target { id: 2, bus: 0 }, Target { id: 3, bus: 0 }],
            latency,
            sources: Vec::new(),
        },
        config: Config {
            capacity,
            period_capacity: PERIOD,
            event_capacity: 64,
            trace_capacity: 1024,
        },
        start: ProjectFrame(0),
        end: ProjectFrame(LENGTH as i64),
        contexts: vec![Context {
            at: ProjectFrame(0),
            project: ProjectFrame(0),
            quarter: Rational::new(0, 1).unwrap(),
            tempo_qpm: 120,
            meter: (4, 4),
            jump: false,
        }],
        events: Vec::new(),
        clips: Vec::new(),
    })
    .unwrap()
}

fn state() -> ProcessorState {
    ProcessorState {
        gain: 1,
        align_branches: true,
    }
}

fn mapping(first: u64) -> FrameMap {
    FrameMap {
        device: DeviceFrame(first),
        project: ProjectFrame(0),
    }
}

fn attach(handoff: &mut Handoff<Arc<SharedRegion>, Polling>) -> Worker<Arc<SharedRegion>> {
    let registration = handoff.control.enlist().unwrap();
    let worker = handoff.control.open_worker(&registration).unwrap();
    handoff.control.attach(&registration).unwrap();
    worker
}

fn offer(
    callback: &mut Callback<Arc<SharedRegion>, Polling>,
    first: u64,
    left: &[f32],
    right: &[f32],
) -> (Output, [f32; PERIOD], [f32; PERIOD]) {
    let mut left_out = [f32::NAN; PERIOD];
    let mut right_out = [f32::NAN; PERIOD];
    let Report::Period(report) = callback.period(
        first,
        PERIOD,
        &[left, right],
        &mut [&mut left_out, &mut right_out],
    ) else {
        panic!("expected a device period");
    };
    assert_eq!(
        (report.first, report.frames, report.lost),
        (first, PERIOD, 0)
    );
    (report.output, left_out, right_out)
}

fn played(generation: Generation, sequence: u64) -> Output {
    Output::Played {
        generation,
        sequence,
    }
}

fn positive_zero(samples: &[f32]) {
    assert!(samples.iter().all(|sample| sample.to_bits() == 0));
}

#[test]
fn exact_delayed_sums_across_20_offline_graph_passes() {
    let mut impulse = [0.0; LENGTH];
    for frame in IMPULSES {
        impulse[frame] = 0.25;
    }
    let silence = [0.0; PERIOD];
    for capacity in [64, 127, 256, 1024] {
        for (pass, latency) in [0, 37, 512, 777, 0].into_iter().enumerate() {
            let mut handoff = handoff();
            let mut worker = attach(&mut handoff);
            let mut executor = Executor::new(
                plan(capacity, latency, pass as u64 + 1),
                mapping(0),
                state(),
            )
            .unwrap();
            assert_eq!(executor.latency(), latency);
            for period in 0..=LENGTH / PERIOD {
                let offset = period * PERIOD;
                let input = impulse.get(offset..offset + PERIOD).unwrap_or(&silence);
                let (output, left, right) =
                    offer(&mut handoff.callback, offset as u64, input, input);
                if period == 0 {
                    assert_eq!(output, Output::Silent(Silence::Priming));
                    positive_zero(&left);
                    positive_zero(&right);
                } else {
                    assert_eq!(output, played(worker.generation(), period as u64 - 1));
                    for (index, sample) in left.into_iter().enumerate() {
                        let frame = offset - PERIOD + index;
                        let expected: f32 =
                            if IMPULSES.iter().any(|marker| marker + latency == frame) {
                                0.5
                            } else {
                                0.0
                            };
                        assert_eq!(
                            sample.to_bits(),
                            expected.to_bits(),
                            "capacity {capacity}, pass {pass}, frame {frame}"
                        );
                    }
                    positive_zero(&right);
                }
                if offset < LENGTH {
                    let done = executor.run(&mut worker).unwrap();
                    assert_eq!(done.given.first, offset as u64);
                    assert!(done.returned);
                    assert_eq!(done.status, Ok(()));
                }
            }
            handoff.control.detach();
            assert!(handoff.control.reclaim(Gone::returned(worker).unwrap()));
        }
    }
}

#[test]
fn stopped_graph_with_dirty_delay_is_replaced_by_a_zero_latency_graph() {
    let setup = setup();
    let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
    let mut lifecycle = Lifecycle::open(
        setup,
        region,
        Polling::new(),
        Document {
            project: 45,
            session: 98,
            revision: 1,
        },
    )
    .unwrap();
    let prepared = plan(256, 777, 1);
    let scanner = ScannerSnapshot {
        targets: prepared.descriptor().targets,
    };
    let saved = SavedState::current(state());
    let (mut delayed, acknowledgment) = lifecycle
        .owner
        .prepare(prepared, mapping(0), &scanner, saved)
        .unwrap()
        .restore()
        .unwrap();
    lifecycle.owner.acknowledge(&acknowledgment).unwrap();
    assert_eq!(delayed.latency(), 777);
    let old_generation = delayed.generation();

    let mut input = [0.0; PERIOD];
    input[PERIOD - 1] = 0.25;
    let (output, _, _) = offer(&mut lifecycle.callback, 0, &input, &input);
    assert_eq!(output, Output::Silent(Silence::Priming));
    let done = delayed.run().unwrap();
    assert!(done.returned);
    assert_eq!(done.status, Ok(()));
    lifecycle.owner.stop();
    let position = lifecycle.owner.position();
    assert_eq!(position, 1024);
    assert!(delayed.stop_now(DeviceFrame(position)));
    lifecycle.owner.retire(delayed.return_to_owner()).unwrap();

    let (mut replacement, acknowledgment) = lifecycle
        .owner
        .prepare(plan(256, 0, 2), mapping(1024), &scanner, saved)
        .unwrap()
        .restore()
        .unwrap();
    lifecycle.owner.acknowledge(&acknowledgment).unwrap();
    assert_eq!(replacement.latency(), 0);
    let new_generation = replacement.generation();
    assert_eq!((old_generation.get(), new_generation.get()), (1, 2));

    // Distinct impulses make ignoring or doubling either branch visible.
    let mut left = [0.0; PERIOD];
    let mut right = [0.0; PERIOD];
    left[7] = 0.25;
    right[9] = 0.125;
    let (output, left_out, right_out) = offer(&mut lifecycle.callback, 1024, &left, &right);
    assert_eq!(output, Output::Silent(Silence::Missed));
    positive_zero(&left_out);
    positive_zero(&right_out);
    let done = replacement.run().unwrap();
    assert_eq!((done.given.first, done.given.sequence), (1024, 1));
    assert!(done.returned);
    assert_eq!(done.status, Ok(()));

    let silence = [0.0; PERIOD];
    let (output, left_out, right_out) = offer(&mut lifecycle.callback, 2048, &silence, &silence);
    assert_eq!(output, played(new_generation, 1));
    for (index, sample) in left_out.into_iter().enumerate() {
        let expected: f32 = match index {
            7 => 0.25,
            9 => 0.125,
            _ => 0.0,
        };
        assert_eq!(
            sample.to_bits(),
            expected.to_bits(),
            "replacement frame {index}"
        );
    }
    positive_zero(&right_out);
    lifecycle.owner.stop();
    lifecycle
        .owner
        .retire(replacement.return_to_owner())
        .unwrap();
}
