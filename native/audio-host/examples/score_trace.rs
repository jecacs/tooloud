//! Generate the original synthetic passage and print the real A3 marker trace.

#[path = "../fixtures/score_passage.rs"]
mod score_passage;

use std::mem::size_of_val;
use std::sync::Arc;
use std::time::{Duration, Instant};

use librecompose_audio_handoff::{Polling, Report, SharedRegion};
use librecompose_audio_host::lifecycle::ScannerSnapshot;
use librecompose_audio_host::score::{MAX_MARKERS, ScoreLifecycle, ScorePlan};
use librecompose_audio_host::{EventKind, Trace};
use librecompose_project_core::SampleRate;

use score_passage::{SESSION, TARGETS, TRACE_CAPACITY, document, passage, settings, setup};

fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    if arguments.is_empty() {
        render(1, SampleRate::new(48_000).unwrap());
        render(8, SampleRate::new(48_000).unwrap());
    } else {
        assert!(arguments.len() <= 2, "usage: score_trace [passes] [rate]");
        let passes = arguments[0].parse().expect("positive pass count");
        assert!(
            (1..=128).contains(&passes),
            "fixture supports 1 to 128 passes"
        );
        let hz = arguments
            .get(1)
            .map_or(48_000, |value| value.parse().expect("sample rate"));
        render(passes, SampleRate::new(hz).unwrap());
    }
}

fn render(passes: usize, rate: SampleRate) {
    const PERIOD: usize = 1024;
    let project = passage(rate, 120, true, passes);
    let setup = setup(rate.hertz(), PERIOD);
    let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
    let mut handoff = ScoreLifecycle::open(
        setup,
        region,
        Polling::new(),
        document(&project),
        &project,
        SESSION,
    )
    .unwrap();
    let scanner = ScannerSnapshot::new(TARGETS);
    let start = Instant::now();
    let compiled = handoff
        .owner
        .request(&project, settings(rate, true))
        .unwrap()
        .compile()
        .unwrap();
    let compile_time = start.elapsed();
    let plan = compiled.score();
    let end = u64::try_from(plan.end_frame().get()).unwrap();
    println!(
        "rate={} passes={passes} plan_generation={} notes={} holds={} contexts={} clips={} \
         neutral_payload_bytes={} event_limit={MAX_MARKERS} trace_limit={TRACE_CAPACITY} compile_us={}",
        rate.hertz(),
        compiled.descriptor().plan,
        plan.notes().len(),
        plan.holds().len(),
        plan.contexts().len(),
        plan.clips().len(),
        payload_bytes(plan),
        compile_time.as_micros(),
    );

    let start = Instant::now();
    let (mut worker, acknowledgment) = handoff
        .owner
        .start(compiled, &scanner)
        .unwrap()
        .restore()
        .unwrap();
    let restore_time = start.elapsed();
    handoff
        .owner
        .acknowledge(&acknowledgment, &scanner)
        .unwrap();
    let silence = [0.0; PERIOD];
    let mut left = [0.0; PERIOD];
    let mut right = [0.0; PERIOD];
    let mut stops = 0;
    let mut held_time = Duration::ZERO;
    let mut held_calls = 0;
    for first in (0..=end + u64::try_from(PERIOD).unwrap()).step_by(PERIOD) {
        let Report::Period(report) = handoff.callback.period(
            first,
            PERIOD,
            &[silence.as_slice(); 2],
            &mut [&mut left, &mut right],
        ) else {
            panic!("synthetic period refused")
        };
        let start = Instant::now();
        let completed = worker.run().unwrap();
        held_time += start.elapsed();
        held_calls += 1;
        assert!(completed.returned);
        assert_eq!(completed.status, Ok(()));
        assert_eq!(completed.given.sequence, report.sequence);
        assert!(worker.trace().len() < TRACE_CAPACITY);
        let mut origin = None;
        for entry in worker.trace() {
            match *entry {
                Trace::Block { device, .. } => origin = Some(device.0),
                Trace::Reset { device, stopped } => {
                    origin = Some(device.0);
                    println!("frame={} reset stopped={stopped}", device.0);
                }
                Trace::Event {
                    recipient,
                    offset,
                    kind,
                } => {
                    let frame = origin.unwrap() + u64::try_from(offset).unwrap();
                    println!("frame={frame} {recipient:?} {kind:?}");
                    stops += usize::from(kind == EventKind::Stop);
                }
                Trace::Clip { .. } => {}
                Trace::Gap { .. } => panic!("unexpected gap"),
            }
        }
        worker.clear_trace();
    }
    let final_state = worker.readback();
    println!(
        "end={end} stops={stops} held_keys={} sustained_channels={} clips={:?} \
        held_calls={held_calls} restore_us={} held_dispatch_us={}",
        final_state.held_keys,
        final_state.sustained_channels,
        final_state.delivered_clip_frames,
        restore_time.as_micros(),
        held_time.as_micros(),
    );
    assert_eq!(
        (stops, final_state.held_keys, final_state.sustained_channels),
        (2, 0, 0)
    );
    handoff.owner.cancel();
    handoff.owner.retire(worker.return_to_owner()).unwrap();
}

// Size of populated neutral records, including nested array contents. This
// omits spare capacity, shared instrument payloads and temporary allocations.
fn payload_bytes(plan: &ScorePlan) -> usize {
    size_of_val(plan.notes())
        + size_of_val(plan.holds())
        + size_of_val(plan.contexts())
        + size_of_val(plan.instruments())
        + size_of_val(plan.clips())
        + size_of_val(plan.sustain())
        + size_of_val(plan.diagnostics())
        + plan
            .notes()
            .iter()
            .map(|note| size_of_val(note.segments.as_slice()))
            .sum::<usize>()
        + plan
            .holds()
            .iter()
            .map(|hold| size_of_val(hold.contributors.as_slice()))
            .sum::<usize>()
}
