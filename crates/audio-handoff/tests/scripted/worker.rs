//! The worker's endpoint: one period at a time, and silence for whatever it
//! leaves out.

use std::sync::Arc;

use librecompose_audio_handoff::{Callback, Given, Handoff, Mode, Polling, SharedRegion, Worker};

use crate::stage::{dry, fixture};

/// A callback that plays one period later, and a worker that a test leads by
/// the hand.
struct Pair {
    callback: Callback<Arc<SharedRegion>, Polling>,
    worker: Worker<Arc<SharedRegion>>,
    next: u64,
}

impl Pair {
    fn new() -> Self {
        let setup = fixture(Mode::OnePeriodLater);
        let layout = setup.layout().expect("it is valid");
        let region = Arc::new(SharedRegion::new(layout));
        let prepared = setup.prepare(Arc::clone(&region), Polling::new());
        let Handoff {
            callback,
            mut control,
            ..
        } = prepared.expect("it is valid");
        let generation = control.enlist().expect("a generation is left");
        let worker = Worker::open(region, layout, generation).expect("it was prepared");
        control.attach(generation).expect("it is new");
        Self {
            callback,
            worker,
            next: 0,
        }
    }

    /// Presents a period of the dry signal and returns what plays.
    fn play(&mut self, frames: usize) -> [Vec<f32>; 2] {
        let channel = |input| {
            (self.next..)
                .take(frames)
                .map(move |frame| dry(input, frame))
        };
        let input: Vec<Vec<f32>> = (1..=6).map(|input| channel(input).collect()).collect();
        let input: Vec<&[f32]> = input.iter().map(Vec::as_slice).collect();
        let [mut left, mut right] = [vec![f32::NAN; frames], vec![f32::NAN; frames]];
        self.callback
            .period(self.next, frames, &input, &mut [&mut left, &mut right]);
        self.next += frames as u64;
        [left, right]
    }
}

#[test]
fn a_worker_has_one_period_at_a_time() {
    let mut pair = Pair::new();
    assert_eq!(pair.worker.take(), None);
    assert!(!pair.worker.complete(), "there is nothing to complete");
    pair.play(256);
    let given = Given {
        sequence: 0,
        first: 0,
        frames: 256,
        passed_by: 0,
    };
    assert_eq!(pair.worker.take(), Some(given));
    // The next period waits in the other slot until the first is complete.
    pair.play(200);
    assert_eq!(pair.worker.take(), None);
    assert!(pair.worker.complete());
    assert!(!pair.worker.complete(), "a period is completed once");
    let given = Given {
        sequence: 1,
        first: 256,
        frames: 200,
        passed_by: 0,
    };
    assert_eq!(pair.worker.take(), Some(given));
}

#[test]
fn an_output_that_was_not_written_is_silent() {
    let mut pair = Pair::new();
    pair.play(256);
    pair.worker.take().expect("period 0 is offered");
    pair.worker.output(0, &[1.0; 256]);
    pair.worker.output(1, &[2.0; 256]);
    pair.worker.complete();
    assert_eq!(pair.play(256), [vec![1.0; 256], vec![2.0; 256]]);
    // Period 1 is in the same slot, where the block of period 0 still stands.
    pair.worker.take().expect("period 1 is offered");
    pair.worker.output(0, &[3.0; 256]);
    pair.worker.complete();
    assert_eq!(pair.play(256), [vec![3.0; 256], vec![0.0; 256]]);
    pair.worker.take().expect("period 2 is offered");
    pair.worker.complete();
    assert_eq!(pair.play(256), [vec![0.0; 256], vec![0.0; 256]]);
}

#[test]
fn an_output_of_another_length_is_cut_or_ends_in_silence() {
    let mut pair = Pair::new();
    pair.play(4);
    pair.worker.take().expect("period 0 is offered");
    pair.worker.output(0, &[1.0, 2.0]);
    pair.worker.output(1, &[5.0; 256]);
    // The device has two outputs.
    pair.worker.output(2, &[9.0; 256]);
    pair.worker.complete();
    let played = pair.play(4);
    assert_eq!(played, [vec![1.0, 2.0, 0.0, 0.0], vec![5.0; 4]]);
}

#[test]
fn an_input_that_is_not_there_is_silent() {
    let mut pair = Pair::new();
    let mut buffer = [7.0; 6];
    pair.worker.input(0, &mut buffer);
    assert_eq!(buffer, [0.0; 6], "no period was taken");

    pair.play(256);
    pair.worker.take().expect("period 0 is offered");
    pair.worker.complete();
    pair.play(4);
    pair.worker.take().expect("period 1 is offered");
    // Behind its four frames the slot still has those of period 0.
    let mut buffer = [7.0; 6];
    pair.worker.input(1, &mut buffer);
    assert_eq!(buffer, [2_050.0, 2_058.0, 2_066.0, 2_074.0, 0.0, 0.0]);
    let mut buffer = [7.0; 2];
    pair.worker.input(5, &mut buffer);
    assert_eq!(buffer, [2_054.0, 2_062.0]);
    pair.worker.input(6, &mut buffer);
    assert_eq!(buffer, [0.0; 2], "the device has six inputs");
}
