use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use librecompose_audio_handoff::{
    Epoch, Gone, Handoff, Mode, Output, Pace, PeriodReport, Polling, Report, Setup, SharedRegion,
    Silence, Worker,
};
use librecompose_audio_host::fixtures::{assert_first, first_plan};
use librecompose_audio_host::{
    Clip, Completed, Context, DeviceFrame, Event, EventKind, Executor, FrameMap, Plan,
    PrepareError, Prepared, ProcessError, ProcessorState, ProjectFrame, Rational, Recipient,
    Source, SourceFrame, Trace,
};

type Region = Arc<SharedRegion>;

fn prepare() -> (Handoff<Region, Polling>, Worker<Region>) {
    let setup = Setup {
        epoch: Epoch(1),
        rate: 48_000,
        inputs: 2,
        outputs: 2,
        queue_frames: 4096,
        slots: 2,
        slot_frames: 600,
        mode: Mode::OnePeriodLater,
        lease: 4096,
        hang_limit: 4096,
    };
    let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
    let mut handoff = setup.prepare(region, Polling::new()).unwrap();
    let enlistment = handoff.control.enlist().unwrap();
    let worker = handoff.control.open_worker(&enlistment).unwrap();
    handoff.control.attach(&enlistment).unwrap();
    (handoff, worker)
}

fn period(
    handoff: &mut Handoff<Region, Polling>,
    first: u64,
    frames: usize,
    input: [&[f32]; 2],
    output: [&mut [f32]; 2],
) -> PeriodReport {
    let mut output = output;
    let Report::Period(report) = handoff.callback.period(first, frames, &input, &mut output) else {
        panic!("device period refused");
    };
    report
}

const FRAME_MAP: FrameMap = FrameMap {
    device: DeviceFrame(1000),
    project: ProjectFrame(1000),
};

fn drive_first(frames: usize) -> Vec<Trace> {
    let (mut handoff, mut worker) = prepare();
    let prepared = Prepared::new(first_plan()).unwrap();
    let mut executor = Executor::new(prepared, FRAME_MAP, ProcessorState::default()).unwrap();
    let left_input: [f32; 600] = std::array::from_fn(|i| (1000 + i) as f32);
    let right_input: [f32; 600] = std::array::from_fn(|i| -((1000 + i) as f32));
    let input = [&left_input[..], &right_input[..]];
    let mut left = [-1.0; 600];
    let mut right = [-1.0; 600];
    let first = period(&mut handoff, 1000, 600, input, [&mut left, &mut right]);
    assert_eq!(first.output, Output::Silent(Silence::Priming));
    assert!(
        left.into_iter()
            .chain(right)
            .all(|sample| sample.to_bits() == 0)
    );
    let completed = executor.run(&mut worker).unwrap();
    assert!(completed.returned);
    assert_eq!(completed.status, Ok(()));
    assert_eq!(completed.given.sequence, first.sequence);
    assert_eq!(completed.given.first, 1000);
    assert_eq!(executor.dropped_trace(), 0);
    assert_eq!(executor.readback().delivered_events, [5, 5]);
    let trace = executor.trace().to_vec();
    executor.clear_trace();
    let successor_input = [913.0; 600];
    let second = period(
        &mut handoff,
        1600,
        frames,
        [&successor_input[..frames], &successor_input[..frames]],
        [&mut left[..frames], &mut right[..frames]],
    );
    if frames == 600 {
        assert_eq!(
            second.output,
            Output::Played {
                generation: worker.generation(),
                sequence: first.sequence
            }
        );
        assert_eq!(left, left_input);
        assert_eq!(right, right_input);
    } else {
        assert_eq!(second.output, Output::Silent(Silence::OtherLength));
        assert!(
            left[..frames]
                .iter()
                .chain(&right[..frames])
                .all(|sample| sample.to_bits() == 0)
        );
    }
    let completed = executor.run(&mut worker).unwrap();
    assert!(completed.returned);
    assert_eq!(completed.status, Ok(()));
    assert_eq!(completed.given.first, 1600);
    assert_eq!(
        executor
            .trace()
            .iter()
            .filter(|entry| matches!(
                entry,
                Trace::Event {
                    offset: 0,
                    kind: EventKind::Marker(3),
                    ..
                }
            ))
            .count(),
        2
    );
    trace
}

#[test]
fn splits_600_at_256() {
    let trace = drive_first(600);
    assert_first(&trace);
    for entry in &trace {
        println!("{entry:?}");
    }
}

#[test]
fn mismatched_successor_plays_positive_zero() {
    assert_first(&drive_first(599));
}

#[test]
fn controls_reject_a_constant_playhead_and_a_repeated_boundary() {
    let correct = drive_first(600);
    let mut constant_playhead = correct.clone();
    for entry in &mut constant_playhead {
        if let Trace::Block { project, .. } = entry {
            *project = ProjectFrame(1000);
        }
    }
    assert!(std::panic::catch_unwind(|| assert_first(&constant_playhead)).is_err());

    let mut repeated_boundary = correct;
    let cut = repeated_boundary
        .iter()
        .position(|entry| {
            matches!(
                entry,
                Trace::Block {
                    device: DeviceFrame(1256),
                    ..
                }
            )
        })
        .unwrap();
    repeated_boundary.insert(cut, repeated_boundary[cut + 1]);
    assert!(std::panic::catch_unwind(|| assert_first(&repeated_boundary)).is_err());
}

struct Processing {
    worker: Worker<Region>,
    executor: Executor,
    completed: Option<Completed>,
}

#[derive(Default)]
struct Scripted {
    rate: u32,
    ticks: u64,
    processing: Rc<RefCell<Option<Processing>>>,
}

impl Pace for Scripted {
    fn ticks_per_second(&self) -> u64 {
        u64::from(self.rate) * 1_000
    }

    fn offered(&mut self) {}

    fn now(&mut self) -> u64 {
        self.ticks
    }

    fn wait(&mut self, deadline: u64) {
        let mut processing = self.processing.borrow_mut();
        let processing = processing.as_mut().expect("installed worker");
        if let Some(completed) = processing.executor.run(&mut processing.worker) {
            processing.completed = Some(completed);
        }
        // One 1/1000-frame step supplies a completion before the deadline.
        self.ticks = (self.ticks + 1).min(deadline);
    }
}

struct Rig {
    handoff: Handoff<Region, Scripted>,
    processing: Rc<RefCell<Option<Processing>>>,
}

impl Rig {
    fn new(plan: Plan, map: FrameMap) -> Self {
        let setup = Setup {
            epoch: plan.descriptor.epoch,
            rate: plan.descriptor.rate,
            inputs: 2,
            outputs: 2,
            queue_frames: 4096,
            slots: 2,
            slot_frames: 600,
            mode: Mode::SamePeriod { budget_percent: 50 },
            lease: 4096,
            hang_limit: 4096,
        };
        let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
        let clock = Scripted {
            rate: setup.rate,
            ..Scripted::default()
        };
        let processing = Rc::clone(&clock.processing);
        let handoff = setup.prepare(region, clock).unwrap();
        let mut rig = Self {
            handoff,
            processing,
        };
        rig.install(plan, map);
        rig
    }

    fn install(&mut self, plan: Plan, map: FrameMap) {
        let prepared = Prepared::new(plan).unwrap();
        let executor = Executor::new(prepared, map, ProcessorState::default()).unwrap();
        let enlistment = self.handoff.control.enlist().unwrap();
        let worker = self.handoff.control.open_worker(&enlistment).unwrap();
        self.handoff.control.attach(&enlistment).unwrap();
        *self.processing.borrow_mut() = Some(Processing {
            worker,
            executor,
            completed: None,
        });
    }

    fn retire(&mut self) -> librecompose_audio_handoff::Generation {
        self.handoff.control.detach();
        let processing = self.processing.borrow_mut().take().unwrap();
        let generation = processing.worker.generation();
        assert!(
            self.handoff
                .control
                .reclaim(Gone::returned(processing.worker).unwrap())
        );
        generation
    }

    fn call(&mut self, first: u64, input: &[f32]) -> (Completed, [Vec<f32>; 2]) {
        let frames = input.len();
        let mut left = vec![-1.0; frames];
        let mut right = vec![-1.0; frames];
        let Report::Period(report) = self.handoff.callback.period(
            first,
            frames,
            &[input, input],
            &mut [&mut left, &mut right],
        ) else {
            panic!("device period refused");
        };
        let mut processing = self.processing.borrow_mut();
        let processing = processing.as_mut().unwrap();
        let completed = processing.completed.take().unwrap();
        assert!(completed.returned);
        assert_eq!(completed.given.sequence, report.sequence);
        assert_eq!(completed.given.first, first);
        assert_eq!(
            report.output,
            Output::Played {
                generation: processing.worker.generation(),
                sequence: report.sequence
            }
        );
        (completed, [left, right])
    }

    fn inspect(&mut self, observe: impl FnOnce(&mut Executor)) {
        observe(&mut self.processing.borrow_mut().as_mut().unwrap().executor);
    }
}

fn fraction(num: i64, den: u64) -> Rational {
    Rational::new(num, den).unwrap()
}

fn marker(at: i64, kind: EventKind) -> [Event; 2] {
    [Recipient::First, Recipient::Second].map(|recipient| Event {
        at: ProjectFrame(at),
        recipient,
        kind,
    })
}

fn positive_zero(samples: &[f32]) {
    assert!(samples.iter().all(|sample| sample.to_bits() == 0));
}

#[test]
fn semantic_cuts_change_context_and_silence_the_render_tail() {
    let mut plan = first_plan();
    plan.start = ProjectFrame(4000);
    plan.end = ProjectFrame(4520);
    plan.contexts = vec![
        Context {
            at: ProjectFrame(4000),
            project: ProjectFrame(-100),
            quarter: fraction(2, 1),
            tempo_qpm: 120,
            meter: (4, 4),
            jump: false,
        },
        Context {
            at: ProjectFrame(4300),
            project: ProjectFrame(200),
            quarter: fraction(161, 80),
            tempo_qpm: 96,
            meter: (4, 4),
            jump: false,
        },
        Context {
            at: ProjectFrame(4380),
            project: ProjectFrame(280),
            quarter: fraction(12091, 6000),
            tempo_qpm: 96,
            meter: (7, 8),
            jump: false,
        },
        Context {
            at: ProjectFrame(4440),
            project: ProjectFrame(-320),
            quarter: fraction(1, 2),
            tempo_qpm: 96,
            meter: (7, 8),
            jump: true,
        },
    ];
    plan.events = [4000, 4256, 4300, 4380, 4440, 4519]
        .into_iter()
        .enumerate()
        .flat_map(|(id, at)| marker(at, EventKind::Marker(id as u32)))
        .collect();
    let mut at_end = plan.clone();
    at_end.events.extend(marker(4520, EventKind::Marker(6)));
    assert_eq!(Prepared::new(at_end).unwrap_err(), PrepareError::Event);

    let mut rig = Rig::new(
        plan,
        FrameMap {
            device: DeviceFrame(1000),
            project: ProjectFrame(4000),
        },
    );
    let input: [f32; 600] = std::array::from_fn(|i| (1000 + i) as f32);
    let (completed, output) = rig.call(1000, &input);
    assert_eq!(completed.status, Ok(()));
    for channel in output {
        assert_eq!(channel[..520], input[..520]);
        positive_zero(&channel[520..]);
    }
    rig.inspect(|executor| {
        let trace = executor.trace();
        let blocks: Vec<_> = trace
            .iter()
            .filter_map(|entry| match entry {
                Trace::Block {
                    device,
                    project,
                    frames,
                    quarter,
                    tempo_qpm,
                    meter,
                } => Some((device.0, project.0, *frames, *quarter, *tempo_qpm, *meter)),
                _ => None,
            })
            .collect();
        assert_eq!(
            blocks,
            [
                (1000, -100, 256, fraction(2, 1), 120, (4, 4)),
                (1256, 156, 44, fraction(754, 375), 120, (4, 4)),
                (1300, 200, 80, fraction(161, 80), 96, (4, 4)),
                (1380, 280, 60, fraction(12091, 6000), 96, (7, 8)),
                (1440, -320, 80, fraction(1, 2), 96, (7, 8)),
            ]
        );
        let markers: Vec<_> = trace
            .iter()
            .filter_map(|entry| match entry {
                Trace::Event {
                    recipient,
                    offset,
                    kind: EventKind::Marker(id),
                } => Some((*id, *offset, *recipient)),
                _ => None,
            })
            .collect();
        assert_eq!(
            markers,
            [
                (0, 0, Recipient::First),
                (0, 0, Recipient::Second),
                (1, 0, Recipient::First),
                (1, 0, Recipient::Second),
                (2, 0, Recipient::First),
                (2, 0, Recipient::Second),
                (3, 0, Recipient::First),
                (3, 0, Recipient::Second),
                (4, 0, Recipient::First),
                (4, 0, Recipient::Second),
                (5, 79, Recipient::First),
                (5, 79, Recipient::Second),
            ]
        );
        assert!(trace.contains(&Trace::Reset {
            device: DeviceFrame(1440),
            stopped: false
        }));
        assert!(trace.contains(&Trace::Reset {
            device: DeviceFrame(1520),
            stopped: true
        }));
    });
    let (_, output) = rig.call(1600, &[3.0; 64]);
    for channel in output {
        positive_zero(&channel);
    }
}

#[test]
fn slice_failure_returns_whole_period_silence_and_the_next_offer_works() {
    let mut rig = Rig::new(first_plan(), FRAME_MAP);
    rig.inspect(|executor| executor.fail_on_slice(1));
    let (completed, failed) = rig.call(1000, &[3.0; 600]);
    assert_eq!(completed.status, Err(ProcessError::Processor { slice: 1 }));
    for channel in failed {
        positive_zero(&channel);
    }
    rig.inspect(|executor| {
        let readback = executor.readback();
        assert_eq!(readback.processed_slices, 1);
        assert_eq!(readback.held_keys, 0);
        assert!(executor.trace().contains(&Trace::Reset {
            device: DeviceFrame(1256),
            stopped: false
        }));
    });
    let (completed, successor) = rig.call(1600, &[4.0; 64]);
    assert_eq!(completed.status, Ok(()));
    assert_eq!(successor, [vec![4.0; 64], vec![4.0; 64]]);
}

fn active_plan() -> Plan {
    let mut plan = first_plan();
    plan.events = [
        (
            1000,
            EventKind::Attack {
                channel: 2,
                key: 59,
            },
        ),
        (
            1001,
            EventKind::Attack {
                channel: 2,
                key: 60,
            },
        ),
        (
            1002,
            EventKind::Sustain {
                channel: 2,
                on: true,
            },
        ),
    ]
    .into_iter()
    .flat_map(|(at, kind)| marker(at, kind))
    .collect();
    plan
}

fn assert_releases(trace: &[Trace], device: u64, stopped: bool) {
    let reset = Trace::Reset {
        device: DeviceFrame(device),
        stopped,
    };
    let mut resets = trace
        .iter()
        .enumerate()
        .filter(|(_, entry)| **entry == reset);
    let (start, _) = resets.next().unwrap();
    assert_eq!(resets.next(), None);
    let mut observed = trace[start + 1..].iter();
    for recipient in [Recipient::First, Recipient::Second] {
        let releases = [
            EventKind::Release {
                channel: 2,
                key: 59,
            },
            EventKind::Release {
                channel: 2,
                key: 60,
            },
            EventKind::Sustain {
                channel: 2,
                on: false,
            },
        ];
        for kind in releases
            .into_iter()
            .chain(stopped.then_some(EventKind::Stop))
        {
            assert_eq!(
                observed.next(),
                Some(&Trace::Event {
                    recipient,
                    offset: 0,
                    kind
                })
            );
        }
    }
}

fn assert_terminal_at(executor: &Executor, at: u64) {
    let trace = executor.trace();
    assert_eq!(
        trace
            .iter()
            .filter(|entry| matches!(entry, Trace::Reset { .. }))
            .copied()
            .collect::<Vec<_>>(),
        [Trace::Reset {
            device: DeviceFrame(at),
            stopped: true,
        }]
    );
    assert_releases(trace, at, true);
    let state = executor.readback();
    assert_eq!((state.held_keys, state.sustained_channels), (0, 0));
    assert_eq!(state.delivered_events, [7, 7]);
    assert_eq!(
        trace
            .iter()
            .filter(|entry| matches!(
                entry,
                Trace::Event {
                    kind: EventKind::Stop,
                    ..
                }
            ))
            .count(),
        2
    );
}

enum Cutoff {
    Explicit,
    Natural,
    Fault,
}

fn check_cutoff_at_period_end(cutoff: Cutoff) {
    for gap in [0, 64] {
        let mut plan = active_plan();
        plan.descriptor.latency = 16;
        plan.config.capacity = 64;
        if matches!(cutoff, Cutoff::Natural) {
            plan.end = ProjectFrame(1256);
        } else {
            plan.events.extend(marker(1256, EventKind::Marker(71)));
        }
        let mut rig = Rig::new(plan, FRAME_MAP);
        if !matches!(cutoff, Cutoff::Natural) {
            rig.inspect(|executor| assert!(executor.request_stop(DeviceFrame(1256))));
        }
        let (initial, _) = rig.call(1000, &[0.25; 128]);
        assert_eq!(initial.status, Ok(()));
        rig.inspect(|executor| {
            let state = executor.readback();
            assert_eq!((state.held_keys, state.sustained_channels), (4, 2));
            if matches!(cutoff, Cutoff::Fault) {
                executor.fail_on_slice(1);
            }
        });
        let tail = std::array::from_fn::<_, 128, _>(|i| (1128 + i) as f32);
        let (last, out) = rig.call(1128, &tail);
        if matches!(cutoff, Cutoff::Fault) {
            assert_eq!(last.status, Err(ProcessError::Processor { slice: 1 }));
            for channel in out {
                positive_zero(&channel);
            }
        } else {
            assert_eq!(last.status, Ok(()));
            for channel in out {
                assert_eq!(channel[..16], [0.25; 16]);
                assert_eq!(channel[16..], tail[..112]);
                assert_eq!(channel[127], 1239.0);
            }
        }
        // Inspect the completion before any successor or retirement.
        let mut trace_len = 0;
        rig.inspect(|executor| {
            assert_terminal_at(executor, 1256);
            trace_len = executor.trace().len();
        });
        let (next, out) = rig.call(1256 + gap, &[0.5; 64]);
        assert_eq!(next.status, Ok(()));
        assert_eq!(next.given.passed_by, gap);
        for channel in out {
            positive_zero(&channel);
        }
        rig.inspect(|executor| {
            assert_terminal_at(executor, 1256);
            let extra = (gap != 0).then_some(Trace::Gap {
                from: DeviceFrame(1256),
                to: DeviceFrame(1256 + gap),
            });
            assert_eq!(&executor.trace()[trace_len..], extra.as_slice());
        });
        rig.retire();
    }
}

#[test]
fn explicit_stop_at_the_exclusive_end_finishes_with_the_offer() {
    check_cutoff_at_period_end(Cutoff::Explicit);
}

#[test]
fn natural_end_at_the_exclusive_end_finishes_with_the_offer() {
    check_cutoff_at_period_end(Cutoff::Natural);
}

#[test]
fn failed_last_slice_keeps_the_terminal_boundary_and_returns_one_silent_period() {
    check_cutoff_at_period_end(Cutoff::Fault);
}

#[test]
fn size_refusal_at_the_exclusive_end_finishes_with_the_offer() {
    let mut plan = active_plan();
    plan.descriptor.latency = 16;
    plan.config.period_capacity = 128;
    plan.config.capacity = 128;
    let mut rig = Rig::new(plan, FRAME_MAP);
    rig.inspect(|executor| assert!(executor.request_stop(DeviceFrame(1256))));
    assert_eq!(rig.call(1000, &[0.25; 64]).0.status, Ok(()));
    let (last, out) = rig.call(1064, &[0.25; 192]);
    assert_eq!(last.status, Err(ProcessError::PeriodSize));
    for channel in out {
        positive_zero(&channel);
    }
    rig.inspect(|executor| assert_terminal_at(executor, 1256));
    let (next, out) = rig.call(1256, &[0.5; 64]);
    assert_eq!(next.status, Ok(()));
    for channel in out {
        positive_zero(&channel);
    }
    rig.inspect(|executor| assert_terminal_at(executor, 1256));
}

#[test]
fn a_stop_requested_after_completion_takes_effect_before_the_next_sample() {
    let mut rig = Rig::new(active_plan(), FRAME_MAP);
    let (previous, out) = rig.call(1000, &[0.25; 128]);
    assert_eq!(previous.status, Ok(()));
    assert_eq!(out, [vec![0.25; 128], vec![0.25; 128]]);
    rig.inspect(|executor| {
        assert_eq!(executor.readback().held_keys, 4);
        assert!(executor.request_stop(DeviceFrame(1128)));
        assert_eq!(executor.readback().held_keys, 4);
    });
    let (_, out) = rig.call(1128, &[0.5; 64]);
    for channel in out {
        positive_zero(&channel);
    }
    rig.inspect(|executor| assert_terminal_at(executor, 1128));
}

#[test]
fn the_gap_is_recorded_once_including_when_the_next_offer_is_too_large() {
    for (frames, status) in [(256, Ok(())), (600, Err(ProcessError::PeriodSize))] {
        let mut plan = active_plan();
        plan.descriptor.latency = 16;
        plan.config.period_capacity = 256;
        let mut rig = Rig::new(plan, FRAME_MAP);
        assert_eq!(rig.call(1000, &[0.25; 64]).0.status, Ok(()));
        rig.inspect(Executor::clear_trace);

        let (next, out) = rig.call(1128, &vec![0.0; frames]);
        assert_eq!((next.given.passed_by, next.status), (64, status));
        for channel in out {
            positive_zero(&channel);
        }
        let (recovery, out) = rig.call(1128 + frames as u64, &[0.5; 64]);
        assert_eq!((recovery.given.passed_by, recovery.status), (0, Ok(())));
        for channel in out {
            positive_zero(&channel[..16]);
            assert_eq!(channel[16..], [0.5; 48]);
        }

        rig.inspect(|executor| {
            let trace = executor.trace();
            assert_eq!(
                trace.first(),
                Some(&Trace::Gap {
                    from: DeviceFrame(1064),
                    to: DeviceFrame(1128),
                })
            );
            assert_eq!(
                trace
                    .iter()
                    .filter(|entry| matches!(entry, Trace::Gap { .. } | Trace::Reset { .. }))
                    .count(),
                2
            );
            assert_releases(trace, 1128, false);
            let state = executor.readback();
            assert_eq!((state.held_keys, state.sustained_channels), (0, 0));
            assert_eq!(state.delivered_events, [6, 6]);
        });
    }
}

#[test]
fn a_gap_landing_on_navigation_releases_once_without_replaying() {
    let mut plan = active_plan();
    plan.descriptor.latency = 128;
    plan.contexts.push(Context {
        at: ProjectFrame(1128),
        project: ProjectFrame(-200),
        quarter: fraction(1, 1),
        tempo_qpm: 120,
        meter: (3, 4),
        jump: true,
    });
    plan.events.extend(marker(1080, EventKind::Marker(10)));
    plan.events.extend(marker(
        1128,
        EventKind::Attack {
            channel: 2,
            key: 61,
        },
    ));

    for trace_capacity in [128, 0] {
        plan.config.trace_capacity = trace_capacity;
        let mut rig = Rig::new(plan.clone(), FRAME_MAP);
        let mut input = [0.0; 64];
        input[63] = 0.25;
        let (_, before_gap) = rig.call(1000, &input);
        for channel in before_gap {
            positive_zero(&channel);
        }
        rig.inspect(|executor| {
            assert_eq!(executor.readback().held_keys, 4);
            assert_eq!(executor.readback().sustained_channels, 2);
            executor.clear_trace();
        });
        let (completed, after_gap) = rig.call(1128, &[0.0; 128]);
        assert_eq!(completed.given.passed_by, 64);
        for channel in after_gap {
            positive_zero(&channel);
        }
        rig.inspect(|executor| {
            assert_eq!(executor.readback().held_keys, 2);
            assert_eq!(executor.readback().sustained_channels, 0);
            assert_eq!(executor.readback().delivered_events, [7, 7]);
            if trace_capacity == 0 {
                assert!(executor.trace().is_empty());
                assert_eq!(executor.dropped_trace(), 11);
                return;
            }
            let trace = executor.trace();
            assert_eq!(
                trace.first(),
                Some(&Trace::Gap {
                    from: DeviceFrame(1064),
                    to: DeviceFrame(1128)
                })
            );
            assert_releases(trace, 1128, false);
            assert!(!trace.iter().any(|entry| matches!(
                entry,
                Trace::Event {
                    kind: EventKind::Marker(10),
                    ..
                }
            )));
            assert!(trace.iter().any(|entry| matches!(
                entry,
                Trace::Block {
                    device: DeviceFrame(1128),
                    project: ProjectFrame(-200),
                    ..
                }
            )));
        });
    }
}

#[test]
fn stop_at_the_second_slice_releases_every_key_and_sustain_once() {
    let mut plan = active_plan();
    plan.descriptor.latency = 16;
    plan.events.extend(marker(
        1256,
        EventKind::Attack {
            channel: 2,
            key: 71,
        },
    ));
    // A sliding 256-frame window can see six scheduled events. Reserve six
    // distinct note-offs, two sustain resets and two stop markers as well.
    plan.config.event_capacity = 16;
    let mut rig = Rig::new(plan.clone(), FRAME_MAP);
    rig.inspect(|executor| assert!(executor.request_stop(DeviceFrame(1256))));
    let input: [f32; 600] = std::array::from_fn(|i| (1000 + i) as f32);
    let (_, completed) = rig.call(1000, &input);
    for channel in completed {
        positive_zero(&channel[..16]);
        assert_eq!(channel[16..256], input[..240]);
        assert_eq!(channel[255], 1239.0);
        positive_zero(&channel[256..]);
    }
    rig.inspect(|executor| {
        let trace = executor.trace();
        assert_releases(trace, 1256, true);
        assert!(!trace.iter().any(|entry| matches!(
            entry,
            Trace::Event {
                kind: EventKind::Attack { key: 71, .. },
                ..
            }
        )));
        assert_eq!(executor.readback().held_keys, 0);
        assert_eq!(executor.readback().sustained_channels, 0);
        executor.clear_trace();
    });
    let (_, next) = rig.call(1600, &[4.0; 64]);
    for channel in next {
        positive_zero(&channel);
    }
    rig.inspect(|executor| assert!(executor.trace().is_empty()));
    let retired = rig.retire();
    rig.install(plan, FRAME_MAP);
    let (_, restarted) = rig.call(1664, &[0.0; 64]);
    for channel in restarted {
        positive_zero(&channel);
    }
    assert_ne!(
        rig.processing
            .borrow()
            .as_ref()
            .unwrap()
            .worker
            .generation(),
        retired
    );
    rig.inspect(|executor| {
        assert!(
            executor
                .trace()
                .iter()
                .all(|entry| matches!(entry, Trace::Block { .. }))
        );
        assert_eq!(executor.readback().held_keys, 0);
        assert_eq!(executor.readback().sustained_channels, 0);
    });
}

#[test]
fn reserve_covers_every_release_and_reset_at_the_event_capacity_limit() {
    let mut plan = active_plan();
    // Six simultaneous prepared events, four note-offs, two sustain resets,
    // two stop records. Fifteen is the first excess demand here.
    plan.config.event_capacity = 14;
    assert!(Prepared::new(plan.clone()).is_ok());
    plan.events.push(Event {
        at: ProjectFrame(1040),
        recipient: Recipient::First,
        kind: EventKind::Marker(7),
    });
    assert_eq!(Prepared::new(plan).unwrap_err(), PrepareError::Capacity);
}

#[test]
fn a_rounded_tempo_boundary_anchors_the_new_exact_context_without_reset() {
    let mut plan = first_plan();
    plan.descriptor.rate = 44_100;
    plan.start = ProjectFrame(0);
    plan.end = ProjectFrame(82_900);
    plan.events = Vec::from(marker(82_624, EventKind::Attack { channel: 0, key: 1 }));
    plan.contexts = vec![
        Context {
            at: ProjectFrame(0),
            project: ProjectFrame(0),
            quarter: Rational::ZERO,
            tempo_qpm: 176,
            meter: (4, 4),
            jump: false,
        },
        Context {
            at: ProjectFrame(82_688),
            project: ProjectFrame(82_688),
            quarter: fraction(11, 2),
            tempo_qpm: 96,
            meter: (4, 4),
            jump: false,
        },
    ];

    let mut discontinuity = plan.clone();
    discontinuity.contexts[1].project = ProjectFrame(82_687);
    assert_eq!(
        Prepared::new(discontinuity).unwrap_err(),
        PrepareError::Context,
    );
    let mut full_frame = plan.clone();
    // Exactly one old-tempo frame behind the continued position at 82688.
    full_frame.contexts[1].quarter = fraction(82_687 * 176, 44_100 * 60);
    assert_eq!(
        Prepared::new(full_frame).unwrap_err(),
        PrepareError::Context
    );

    let mut rig = Rig::new(
        plan,
        FrameMap {
            device: DeviceFrame(0),
            project: ProjectFrame(0),
        },
    );
    let (completed, output) = rig.call(82_624, &[0.25; 128]);
    assert_eq!(completed.status, Ok(()));
    assert_eq!(output, [vec![0.25; 128], vec![0.25; 128]]);
    rig.inspect(|executor| {
        assert_eq!(
            executor.trace(),
            [
                Trace::Block {
                    device: DeviceFrame(82_624),
                    project: ProjectFrame(82_624),
                    frames: 64,
                    quarter: fraction(908_864, 165_375),
                    tempo_qpm: 176,
                    meter: (4, 4),
                },
                Trace::Event {
                    recipient: Recipient::First,
                    offset: 0,
                    kind: EventKind::Attack { channel: 0, key: 1 },
                },
                Trace::Event {
                    recipient: Recipient::Second,
                    offset: 0,
                    kind: EventKind::Attack { channel: 0, key: 1 },
                },
                Trace::Block {
                    device: DeviceFrame(82_688),
                    project: ProjectFrame(82_688),
                    frames: 64,
                    quarter: fraction(11, 2),
                    tempo_qpm: 96,
                    meter: (4, 4),
                },
            ]
        );
        assert_eq!(executor.readback().held_keys, 2);
    });
}

#[test]
fn clip_ranges_and_markers_are_merged_by_local_offset_across_recipients() {
    let mut plan = first_plan();
    plan.descriptor.sources.push(Source {
        id: 11,
        rate: 48_000,
        frames: 800,
    });
    plan.clips = vec![
        Clip {
            source: 11,
            target: Recipient::First,
            at: ProjectFrame(1224),
            source_start: SourceFrame(100),
            frames: 100,
        },
        Clip {
            source: 11,
            target: Recipient::Second,
            at: ProjectFrame(1225),
            source_start: SourceFrame(300),
            frames: 79,
        },
        Clip {
            source: 11,
            target: Recipient::Second,
            at: ProjectFrame(1304),
            source_start: SourceFrame(600),
            frames: 20,
        },
    ];
    plan.events.extend(marker(1224, EventKind::Marker(77)));
    plan.events.extend(marker(1304, EventKind::Marker(78)));
    let mut rig = Rig::new(plan, FRAME_MAP);
    let (completed, _) = rig.call(1000, &[0.0; 600]);
    assert_eq!(completed.status, Ok(()));
    rig.inspect(|executor| {
        let deliveries = executor
            .trace()
            .iter()
            .filter(|entry| !matches!(entry, Trace::Block { .. }));
        let deliveries: Vec<_> = deliveries.copied().collect();
        let event = |recipient, offset, kind| Trace::Event {
            recipient,
            offset,
            kind,
        };
        let clip = |recipient, offset, source_start, frames| Trace::Clip {
            source: 11,
            recipient,
            offset,
            source_start: SourceFrame(source_start),
            frames,
        };
        use Recipient::{First, Second};
        let attack = EventKind::Attack {
            channel: 0,
            key: 60,
        };
        let release = EventKind::Release {
            channel: 0,
            key: 60,
        };
        assert_eq!(
            deliveries,
            [
                event(First, 0, attack),
                event(Second, 0, attack),
                event(First, 224, EventKind::Marker(77)),
                event(Second, 224, EventKind::Marker(77)),
                clip(First, 224, 100, 32),
                clip(Second, 225, 300, 31),
                event(First, 255, release),
                event(Second, 255, release),
                event(First, 255, attack),
                event(Second, 255, attack),
                event(First, 0, EventKind::Marker(1)),
                event(Second, 0, EventKind::Marker(1)),
                clip(First, 0, 132, 68),
                clip(Second, 0, 331, 48),
                event(First, 48, EventKind::Marker(78)),
                event(Second, 48, EventKind::Marker(78)),
                clip(Second, 48, 600, 20),
                event(First, 87, EventKind::Marker(2)),
                event(Second, 87, EventKind::Marker(2)),
            ]
        );
        assert_eq!(executor.readback().delivered_clip_frames, [100, 99]);
    });
}

#[test]
fn a_period_size_error_cannot_clear_a_terminal_stop() {
    let mut plan = active_plan();
    plan.config.period_capacity = 256;
    plan.events.extend(marker(
        1904,
        EventKind::Attack {
            channel: 2,
            key: 71,
        },
    ));
    let mut rig = Rig::new(plan, FRAME_MAP);
    rig.inspect(|executor| assert!(executor.request_stop(DeviceFrame(1100))));
    let (completed, stopped) = rig.call(1000, &[0.25; 256]);
    assert_eq!(completed.status, Ok(()));
    for channel in stopped {
        assert_eq!(channel[..100], [0.25; 100]);
        positive_zero(&channel[100..]);
    }
    rig.inspect(|executor| assert_releases(executor.trace(), 1100, true));

    let (completed, bad) = rig.call(1256, &[0.25; 600]);
    assert_eq!(completed.status, Err(ProcessError::PeriodSize));
    for channel in bad {
        positive_zero(&channel);
    }
    let (completed, after_error) = rig.call(1856, &[0.25; 256]);
    assert_eq!(completed.status, Ok(()));
    for channel in after_error {
        positive_zero(&channel);
    }
    rig.inspect(|executor| {
        assert_releases(executor.trace(), 1100, true);
        assert_eq!(executor.readback().delivered_events, [7, 7]);
    });
}

#[test]
fn a_failed_offer_that_crosses_stop_latches_it_once() {
    for (frames, error) in [
        (600, ProcessError::PeriodSize),
        (256, ProcessError::Processor { slice: 0 }),
    ] {
        let mut plan = active_plan();
        plan.config.period_capacity = 256;
        let mut rig = Rig::new(plan, FRAME_MAP);
        let (completed, _) = rig.call(1000, &[0.25; 128]);
        assert_eq!(completed.status, Ok(()));
        rig.inspect(|executor| {
            assert!(executor.request_stop(DeviceFrame(1320)));
            if matches!(error, ProcessError::Processor { .. }) {
                executor.fail_on_slice(0);
            }
        });

        let (completed, bad) = rig.call(1128, &vec![0.25; frames]);
        assert_eq!(completed.status, Err(error));
        for channel in bad {
            positive_zero(&channel);
        }
        let (completed, stopped) = rig.call(1128 + frames as u64, &[0.25; 256]);
        assert_eq!(completed.status, Ok(()));
        for channel in stopped {
            positive_zero(&channel);
        }
        rig.inspect(|executor| {
            assert_releases(executor.trace(), 1320, true);
            assert_eq!(executor.readback().delivered_events, [7, 7]);
        });
    }
}
