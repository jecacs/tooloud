use librecompose_audio_host::{
    Config, Context, Descriptor, DeviceFrame, Event, EventKind, Executor, FrameMap, Plan, Prepared,
    ProcessorState, ProjectFrame, Rational, Recipient, Target, Trace, VERSION,
};

use super::exchange::{CAPACITY, EPOCH, INPUT, RATE, SLOT};

const RECIPIENTS: [Recipient; 2] = [Recipient::First, Recipient::Second];
const ATTACK: EventKind = EventKind::Attack {
    channel: 0,
    key: 60,
};
const RELEASE: EventKind = EventKind::Release {
    channel: 0,
    key: 60,
};
const SECOND_ATTACK: EventKind = EventKind::Attack {
    channel: 0,
    key: 64,
};
const SECOND_RELEASE: EventKind = EventKind::Release {
    channel: 0,
    key: 64,
};
const PEDAL_ON: EventKind = EventKind::Sustain {
    channel: 0,
    on: true,
};
const PEDAL_OFF: EventKind = EventKind::Sustain {
    channel: 0,
    on: false,
};

pub const WARMUP: usize = 20;

pub struct Pattern {
    pub name: &'static str,
    sizes: &'static [usize],
    repeats: usize,
    burst: bool,
}

pub const PATTERNS: [Pattern; 4] = [
    Pattern {
        name: "steady",
        sizes: &[256],
        repeats: 200,
        burst: false,
    },
    Pattern {
        name: "variable",
        sizes: &[256, 127, 1, 128],
        repeats: 50,
        burst: false,
    },
    Pattern {
        name: "burst-256",
        sizes: &[256],
        repeats: 50,
        burst: true,
    },
    Pattern {
        name: "burst-600",
        sizes: &[600],
        repeats: 20,
        burst: true,
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Marker(u32),
    Burst,
    Failure,
    Seed,
    Stop,
    AfterStop,
}

#[derive(Clone, Copy)]
pub struct Step {
    pub position: usize,
    pub frames: usize,
    pub part: Part,
}

impl Step {
    pub fn first(self, origin: u64) -> u64 {
        origin + self.position as u64
    }

    pub fn check_output(self, gain: i16, output: &[[f32; SLOT]; 2], missed: bool) {
        let silent = missed || matches!(self.part, Part::Stop | Part::AfterStop | Part::Failure);
        for (&input, channel) in INPUT.iter().zip(output) {
            let expected = if silent { 0.0 } else { input * f32::from(gain) };
            assert!(
                channel[..self.frames]
                    .iter()
                    .all(|sample| sample.to_bits() == expected.to_bits())
            );
        }
    }

    pub fn check_trace(self, origin: u64, executor: &Executor) {
        if self.part == Part::Failure {
            return;
        }
        let first = self.first(origin);
        let mut blocks = Vec::new();
        let mut events = Vec::new();
        let mut resets = 0;
        let mut block_start = 0;
        for trace in executor.trace() {
            match *trace {
                Trace::Block {
                    device,
                    project,
                    frames,
                    quarter,
                    tempo_qpm,
                    meter,
                } => {
                    let passed = device.0.checked_sub(first).unwrap();
                    assert_eq!(project.0, self.position as i64 + passed as i64);
                    assert_eq!(quarter, Rational::new(project.0, 24_000).unwrap());
                    assert_eq!((tempo_qpm, meter), (120, (4, 4)));
                    blocks.push((passed, frames));
                    block_start = passed;
                }
                Trace::Event {
                    recipient,
                    offset,
                    kind,
                } => {
                    events.push((recipient, block_start, offset, kind));
                }
                Trace::Reset { device, stopped } => {
                    assert_eq!((device, stopped), (DeviceFrame(first), true));
                    resets += 1;
                    block_start = 0;
                }
                other => panic!("unexpected workload trace: {other:?}"),
            }
        }
        match self.part {
            Part::Stop | Part::AfterStop => assert!(blocks.is_empty()),
            _ if self.frames == 600 => assert_eq!(blocks, [(0, 256), (256, 256), (512, 88)]),
            _ => assert_eq!(blocks, [(0, self.frames)]),
        }
        assert_eq!(resets, usize::from(self.part == Part::Stop));
        assert_eq!(executor.dropped_trace(), 0);

        // Literal outcomes of the two supported burst sizes.
        let expected = match self.part {
            Part::Marker(id) => vec![(0, 0, EventKind::Marker(id))],
            Part::Burst if self.frames == 256 => vec![
                (0, 0, ATTACK),
                (0, 64, RELEASE),
                (0, 128, SECOND_ATTACK),
                (0, 192, SECOND_RELEASE),
            ],
            Part::Burst if self.frames == 600 => vec![
                (0, 0, ATTACK),
                (0, 150, RELEASE),
                (256, 44, SECOND_ATTACK),
                (256, 194, SECOND_RELEASE),
            ],
            Part::Burst => panic!("unsupported fixture burst length"),
            Part::Seed => vec![(0, 1, ATTACK), (0, 2, SECOND_ATTACK), (0, 3, PEDAL_ON)],
            Part::Stop => vec![
                (0, 0, RELEASE),
                (0, 0, SECOND_RELEASE),
                (0, 0, PEDAL_OFF),
                (0, 0, EventKind::Stop),
            ],
            Part::AfterStop => Vec::new(),
            Part::Failure => unreachable!(),
        };
        let delivered: Vec<_> = if self.part == Part::Stop {
            RECIPIENTS
                .into_iter()
                .flat_map(|recipient| {
                    expected
                        .iter()
                        .map(move |&(block, offset, kind)| (recipient, block, offset, kind))
                })
                .collect()
        } else {
            expected
                .iter()
                .flat_map(|&(block, offset, kind)| {
                    RECIPIENTS.map(|recipient| (recipient, block, offset, kind))
                })
                .collect()
        };
        assert_eq!(events, delivered, "frame {}", self.position);
        let readback = executor.readback();
        let voices = if self.part == Part::Seed {
            (4, 2)
        } else {
            (0, 0)
        };
        assert_eq!((readback.held_keys, readback.sustained_channels), voices);
    }
}

pub struct Passage {
    pub steps: Vec<Step>,
    events: Vec<Event>,
    end: usize,
}

impl Passage {
    pub fn pattern(pattern: &Pattern, tail: bool) -> Self {
        let mut passage = Self::new();
        for id in 0..WARMUP {
            passage.push(CAPACITY, Part::Marker(id as u32));
        }
        for (index, frames) in pattern
            .sizes
            .iter()
            .copied()
            .cycle()
            .take(pattern.sizes.len() * pattern.repeats)
            .enumerate()
        {
            let part = if pattern.burst {
                Part::Burst
            } else {
                Part::Marker((index + WARMUP) as u32)
            };
            passage.push(frames, part);
        }
        if tail {
            passage.tail();
        }
        passage
    }

    pub fn replacement() -> [Self; 2] {
        let mut prior = Self::new();
        prior.push(600, Part::Marker(0));
        prior.push(600, Part::Failure);
        prior.push(600, Part::Marker(1));
        prior.tail();
        let mut next = Self::new();
        next.push(600, Part::Burst);
        next.tail();
        [prior, next]
    }

    pub fn executor(&self, origin: u64, graph: u64, gain: i16) -> Executor {
        let plan = Plan {
            descriptor: Descriptor {
                version: VERSION,
                project: 10,
                session: 11,
                revision: 12,
                epoch: EPOCH,
                rate: RATE,
                plan: graph,
                graph_revision: graph,
                audio_revision: graph,
                targets: [Target { id: 1, bus: 0 }, Target { id: 2, bus: 0 }],
                latency: 0,
                sources: Vec::new(),
            },
            config: Config {
                capacity: CAPACITY,
                period_capacity: SLOT,
                event_capacity: 32,
                trace_capacity: 128,
            },
            start: ProjectFrame(0),
            end: ProjectFrame((self.end + SLOT) as i64),
            contexts: vec![Context {
                at: ProjectFrame(0),
                project: ProjectFrame(0),
                quarter: Rational::ZERO,
                tempo_qpm: 120,
                meter: (4, 4),
                jump: false,
            }],
            events: self.events.clone(),
            clips: Vec::new(),
        };
        let prepared = Prepared::new(plan).unwrap();
        let mapping = FrameMap {
            device: DeviceFrame(origin),
            project: ProjectFrame(0),
        };
        Executor::new(
            prepared,
            mapping,
            ProcessorState {
                gain,
                align_branches: false,
            },
        )
        .unwrap()
    }

    fn new() -> Self {
        Self {
            steps: Vec::new(),
            events: Vec::new(),
            end: 0,
        }
    }

    fn tail(&mut self) {
        self.push(64, Part::Seed);
        self.push(256, Part::Stop);
        self.push(127, Part::AfterStop);
    }

    fn push(&mut self, frames: usize, part: Part) {
        self.steps.push(Step {
            position: self.end,
            frames,
            part,
        });
        match part {
            Part::Marker(id) => self.send(0, EventKind::Marker(id)),
            Part::Burst => {
                self.send(0, ATTACK);
                self.send(frames / 4, RELEASE);
                self.send(frames / 2, SECOND_ATTACK);
                self.send(3 * frames / 4, SECOND_RELEASE);
            }
            Part::Seed => {
                self.send(1, ATTACK);
                self.send(2, SECOND_ATTACK);
                self.send(3, PEDAL_ON);
            }
            Part::Failure | Part::Stop | Part::AfterStop => {}
        }
        self.end += frames;
    }

    fn send(&mut self, offset: usize, kind: EventKind) {
        for recipient in RECIPIENTS {
            self.events.push(Event {
                at: ProjectFrame((self.end + offset) as i64),
                recipient,
                kind,
            });
        }
    }
}
