//! The previous result becomes available during the next device call.

#![allow(clippy::disallowed_macros, clippy::disallowed_types)]

use std::cell::RefCell;
use std::sync::Arc;

use librecompose_audio_handoff::{
    Capture, Captured, Consumer, Epoch, Mode, Output, Pace, PeriodReport, Region, Report, Sample,
    Setup, SharedRegion, Silence, TakeId, Word, Worker,
};

const DRY: [f32; 2] = [4.0, -0.0];

struct CompleteAfterCapture {
    memory: Arc<SharedRegion>,
    pending: RefCell<Option<(Consumer, Worker<Arc<SharedRegion>>)>>,
}

impl Region for &CompleteAfterCapture {
    fn words(&self) -> &[Word] {
        // Return the previous result at the first access after frame 2 is
        // visible to the dry consumer. The worker uses the underlying region.
        let mut pending = self.pending.borrow_mut();
        if let Some((consumer, worker)) = pending.as_mut()
            && let Some(captured) = consumer.read(DRY.len())
        {
            let Captured::Frames(frames) = captured else {
                panic!("the second period should be available as dry frames");
            };
            assert_eq!(frames.first, 2);
            assert_eq!(frames.samples.len(), DRY.len());
            for (recorded, presented) in frames.samples.iter().zip(DRY) {
                assert_eq!(recorded.to_bits(), presented.to_bits());
            }
            assert!(worker.complete());
            *pending = None;
        }
        self.memory.words()
    }

    fn samples(&self) -> &[Sample] {
        self.memory.samples()
    }
}

struct NoClock;

impl Pace for NoClock {
    fn ticks_per_second(&self) -> u64 {
        panic!("one period later needs no clock");
    }

    fn now(&mut self) -> u64 {
        panic!("one period later never reads the clock");
    }

    fn offered(&mut self) {}

    fn wait(&mut self, _: u64) {
        panic!("one period later never waits");
    }
}

#[test]
fn a_result_returned_during_the_next_callback_is_late() {
    let setup = Setup {
        epoch: Epoch(1),
        rate: 48_000,
        inputs: 1,
        outputs: 1,
        queue_frames: 4,
        slots: 2,
        slot_frames: 2,
        mode: Mode::OnePeriodLater,
        lease: 4,
        hang_limit: 4,
    };
    let layout = setup.layout().unwrap();
    let region = CompleteAfterCapture {
        memory: Arc::new(SharedRegion::new(layout)),
        pending: RefCell::default(),
    };
    let mut handoff = setup.prepare(&region, NoClock).unwrap();
    let enlistment = handoff.control.enlist().unwrap();
    let generation = enlistment.generation();
    let mut worker = Worker::open(Arc::clone(&region.memory), layout, generation).unwrap();
    handoff.control.attach(&enlistment).unwrap();
    handoff.control.arm(TakeId(1), &[0]).unwrap();

    let mut monitor = [f32::NAN; 2];
    let first = handoff
        .callback
        .period(0, 2, &[&[1.0, 2.0]], &mut [&mut monitor]);
    assert!(
        matches!(first, Report::Period(report) if report.output == Output::Silent(Silence::Priming))
    );
    assert_eq!(worker.take().unwrap().sequence, 0);
    worker.output(0, &[9.0, 8.0]);

    let mut consumer = handoff.consumer;
    assert!(matches!(consumer.read(2), Some(Captured::Began(_))));
    assert!(
        matches!(consumer.read(2), Some(Captured::Frames(frames)) if frames.first == 0 && frames.samples == [1.0, 2.0])
    );
    assert!(consumer.read(2).is_none());
    *region.pending.borrow_mut() = Some((consumer, worker));

    monitor.fill(f32::NAN);
    let second = handoff.callback.period(2, 2, &[&DRY], &mut [&mut monitor]);
    assert!(region.pending.borrow().is_none());
    assert_eq!(
        second,
        Report::Period(PeriodReport {
            sequence: 1,
            first: 2,
            frames: 2,
            lost: 0,
            capture: Capture::Admitted,
            output: Output::Silent(Silence::Missed),
        })
    );
    assert_eq!(monitor.map(f32::to_bits), [0, 0]);
    let counters = handoff.control.counters();
    assert_eq!((counters.late, counters.missed, counters.played), (1, 1, 0));
}
