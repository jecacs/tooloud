//! Dry device input remains observable independently of the worker deadline.

use std::sync::Arc;

use librecompose_audio_handoff::{
    Callback, Capture, Captured, Consumer, End, Epoch, Gone, Handoff, Mode, Output, PeriodReport,
    Polling, Report, Setup, SharedRegion, Silence, Stop, TakeId,
};

const PERIOD: usize = 64;
const TAKE: TakeId = TakeId(312);

fn handoff(queue_frames: usize) -> Handoff<Arc<SharedRegion>, Polling> {
    let setup = Setup {
        epoch: Epoch(9),
        rate: 48_000,
        inputs: 2,
        outputs: 2,
        queue_frames,
        slots: 2,
        slot_frames: 600,
        mode: Mode::OnePeriodLater,
        lease: 2048,
        hang_limit: 1200,
    };
    let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
    let mut handoff = setup.prepare(region, Polling::new()).unwrap();
    handoff.control.arm(TAKE, &[0, 1]).unwrap();
    handoff
}

fn offer(callback: &mut Callback<Arc<SharedRegion>, Polling>, first: u64) -> PeriodReport {
    fn numbered(first: u64, channel: u64) -> [f32; PERIOD] {
        std::array::from_fn(|offset| ((first + offset as u64) * 2 + channel + 1) as f32)
    }
    let mut left = [f32::NAN; PERIOD];
    let mut right = [f32::NAN; PERIOD];
    let report = callback.period(
        first,
        PERIOD,
        &[&numbered(first, 0), &numbered(first, 1)],
        &mut [&mut left, &mut right],
    );
    let Report::Period(report) = report else {
        panic!("expected a device period, got {report:?}");
    };
    assert_eq!(
        (report.first, report.frames, report.lost),
        (first, PERIOD, 0)
    );
    assert!(matches!(report.output, Output::Silent(_)), "{report:?}");
    assert!(
        left.into_iter()
            .chain(right)
            .all(|sample| sample.to_bits() == 0)
    );
    report
}

fn read_begin(consumer: &mut Consumer) {
    let Some(Captured::Began(start)) = consumer.read(256) else {
        panic!("expected take start");
    };
    assert_eq!(
        (start.take, start.epoch, start.rate),
        (TAKE, Epoch(9), 48_000)
    );
    assert_eq!((start.inputs, start.first), (&[0, 1][..], 0));
    assert!(!consumer.release());
}

fn read_numbered(consumer: &mut Consumer, frames: usize) {
    let Some(Captured::Frames(captured)) = consumer.read(256) else {
        panic!("expected contiguous dry frames");
    };
    assert_eq!((captured.first, captured.count()), (0, frames));
    for (index, &sample) in captured.samples.iter().enumerate() {
        assert_eq!(
            sample.to_bits(),
            ((index + 1) as f32).to_bits(),
            "sample {index}"
        );
    }
}

fn read_end(consumer: &mut Consumer) {
    assert_eq!(
        consumer.read(256),
        Some(Captured::Ended {
            at: 192,
            reason: End::Stopped
        })
    );
    assert!(consumer.release());
    assert!(!consumer.release());
    assert_eq!(consumer.read(256), None);
}

#[test]
fn full_128_frame_queue_reports_the_remaining_64_and_releases_once() {
    let mut handoff = handoff(128);
    for (first, capture) in [
        (0, Capture::Admitted),
        (64, Capture::Admitted),
        (128, Capture::Full),
    ] {
        assert_eq!(offer(&mut handoff.callback, first).capture, capture);
    }
    assert_eq!(handoff.control.stop(), Ok(Stop::Ending));
    assert_eq!(offer(&mut handoff.callback, 192).capture, Capture::NoTake);

    read_begin(&mut handoff.consumer);
    read_numbered(&mut handoff.consumer, 128);
    assert_eq!(
        handoff.consumer.read(256),
        Some(Captured::Gap {
            first: 128,
            frames: 64
        })
    );
    read_end(&mut handoff.consumer);
    let counters = handoff.control.counters();
    assert_eq!(
        (counters.admitted_frames, counters.dropped_frames),
        (128, 64)
    );
}

#[test]
fn stalled_worker_cannot_change_numbered_dry_frames_or_play_a_late_result() {
    let mut handoff = handoff(256);
    let registration = handoff.control.enlist().unwrap();
    let mut worker = handoff.control.open_worker(&registration).unwrap();
    handoff.control.attach(&registration).unwrap();

    let first = offer(&mut handoff.callback, 0);
    assert_eq!(
        (first.capture, first.output),
        (Capture::Admitted, Output::Silent(Silence::Priming))
    );
    let held = worker.take().unwrap();
    assert_eq!((held.sequence, held.first, held.frames), (0, 0, 64));
    worker.output(0, &[123.0; PERIOD]);
    worker.output(1, &[-123.0; PERIOD]);

    assert_eq!(
        offer(&mut handoff.callback, 64).output,
        Output::Silent(Silence::Missed),
    );
    // While held, a worker cannot take another offer. Give the now-late result
    // back and leave the newer offer unprocessed.
    assert!(worker.take().is_none());
    assert!(worker.complete());
    let third = offer(&mut handoff.callback, 128);
    assert_eq!(
        (third.capture, third.output),
        (Capture::Admitted, Output::Silent(Silence::Missed))
    );
    assert_eq!(handoff.control.stop(), Ok(Stop::Ending));
    assert_eq!(offer(&mut handoff.callback, 192).capture, Capture::NoTake);

    let counters = handoff.control.counters();
    assert_eq!((counters.late, counters.missed, counters.played), (1, 3, 0));
    assert_eq!(
        (counters.admitted_frames, counters.dropped_frames),
        (192, 0)
    );
    read_begin(&mut handoff.consumer);
    read_numbered(&mut handoff.consumer, 192);
    read_end(&mut handoff.consumer);
    handoff.control.detach();
    assert!(handoff.control.reclaim(Gone::returned(worker).unwrap()));
}
