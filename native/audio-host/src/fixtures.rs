//! Numerical fixtures shared by the acceptance test and the headless example.

use librecompose_audio_handoff::Epoch;

use crate::{
    Config, Context, Descriptor, DeviceFrame, Event, EventKind, Plan, ProjectFrame, Rational,
    Recipient, Target, Trace, VERSION,
};

/// 48 kHz at 120 QPM, with frame 1000 anchored at quarter 2.
pub fn first_plan() -> Plan {
    let markers = [
        (
            1000,
            EventKind::Attack {
                channel: 0,
                key: 60,
            },
        ),
        // Input order is intentional: preparation must move the release first.
        (
            1255,
            EventKind::Attack {
                channel: 0,
                key: 60,
            },
        ),
        (
            1255,
            EventKind::Release {
                channel: 0,
                key: 60,
            },
        ),
        (1256, EventKind::Marker(1)),
        (1599, EventKind::Marker(2)),
        (1600, EventKind::Marker(3)),
    ];
    let events = markers
        .into_iter()
        .flat_map(|(at, kind)| {
            [Recipient::First, Recipient::Second].map(|recipient| Event {
                at: ProjectFrame(at),
                recipient,
                kind,
            })
        })
        .collect();
    Plan {
        descriptor: Descriptor {
            version: VERSION,
            project: 1,
            session: 2,
            revision: 3,
            epoch: Epoch(1),
            rate: 48_000,
            plan: 4,
            graph_revision: 5,
            audio_revision: 6,
            targets: [Target { id: 8, bus: 0 }, Target { id: 9, bus: 0 }],
            latency: 0,
            sources: Vec::new(),
        },
        config: Config {
            capacity: 256,
            period_capacity: 600,
            event_capacity: 32,
            trace_capacity: 128,
        },
        start: ProjectFrame(1000),
        end: ProjectFrame(2200),
        contexts: vec![Context {
            at: ProjectFrame(1000),
            project: ProjectFrame(1000),
            quarter: Rational::new(2, 1).expect("fixture fraction"),
            tempo_qpm: 120,
            meter: (4, 4),
            jump: false,
        }],
        events,
        clips: Vec::new(),
    }
}

/// Verifies every subblock and routed marker from the first fixture offer.
/// Extra clip ranges are permitted so the same check can run after restart.
pub fn assert_first(trace: &[Trace]) {
    let mut observed = trace
        .iter()
        .filter(|entry| !matches!(entry, Trace::Clip { .. }));
    let attack = EventKind::Attack {
        channel: 0,
        key: 60,
    };
    let release = EventKind::Release {
        channel: 0,
        key: 60,
    };
    type ExpectedSlice<'a> = (u64, usize, i64, u64, &'a [(usize, EventKind)]);
    let expected: [ExpectedSlice<'_>; 3] = [
        (
            1000,
            256,
            2,
            1,
            &[(0, attack), (255, release), (255, attack)],
        ),
        (1256, 256, 754, 375, &[(0, EventKind::Marker(1))]),
        (1512, 88, 758, 375, &[(87, EventKind::Marker(2))]),
    ];
    for (device, frames, numerator, denominator, events) in expected {
        assert_eq!(
            observed.next(),
            Some(&Trace::Block {
                device: DeviceFrame(device),
                project: ProjectFrame(device as i64),
                frames,
                quarter: Rational::new(numerator, denominator).expect("fixture fraction"),
                tempo_qpm: 120,
                meter: (4, 4),
            }),
        );
        for &(offset, kind) in events {
            for recipient in [Recipient::First, Recipient::Second] {
                assert_eq!(
                    observed.next(),
                    Some(&Trace::Event {
                        recipient,
                        offset,
                        kind
                    })
                );
            }
        }
    }
    assert_eq!(observed.next(), None);
}
