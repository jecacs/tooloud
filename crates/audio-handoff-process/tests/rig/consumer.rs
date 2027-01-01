//! A consumer that checks every sample, and that stops reading now and then.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use librecompose_audio_handoff::{Captured, Consumer, End, Epoch, TakeId};

use super::noise::Noise;
use super::signal::dry;

/// How the consumer reads. By default it never pauses.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reader {
    pub seed: u64,
    /// Once in so many readings it stops for a while. Zero stands for never.
    pub pauses: u64,
    /// At most for so many microseconds.
    pub longest_pause: u64,
}

/// What the consumer wrote down about a take.
#[derive(Clone, Debug)]
pub struct TakeBook {
    pub take: TakeId,
    pub epoch: Epoch,
    pub rate: u32,
    pub inputs: Vec<usize>,
    /// Its first frame.
    pub first: u64,
    /// The frames that arrived.
    pub delivered: u64,
    /// The frames that are missing, in one range for each piece.
    pub gaps: Vec<Range<u64>>,
    /// The frame after the last one that arrived or is missing.
    pub next: u64,
    /// Where it ended, and why.
    pub ended: Option<(u64, End)>,
    pub interrupted_at: Option<u64>,
}

impl Reader {
    /// Reads until the device has stopped and nothing is left.
    pub fn run(&self, mut consumer: Consumer, over: &AtomicBool) -> Vec<TakeBook> {
        let mut noise = Noise::new(self.seed);
        let mut takes: Vec<TakeBook> = Vec::new();
        loop {
            // Asked before the look, so that nothing can slip in between.
            let is_over = over.load(Ordering::SeqCst);
            if !is_over && noise.once_in(self.pauses) {
                std::thread::sleep(Duration::from_micros(noise.below(self.longest_pause)));
            }
            let at_most = 1 + noise.below(2_000) as usize;
            let mut has_ended = false;
            match consumer.read(at_most) {
                None if is_over => return takes,
                None => std::thread::sleep(Duration::from_micros(50)),
                Some(Captured::Began(start)) => {
                    assert!(
                        takes.last().is_none_or(
                            |take| take.ended.is_some() || take.interrupted_at.is_some()
                        )
                    );
                    takes.push(TakeBook {
                        take: start.take,
                        epoch: start.epoch,
                        rate: start.rate,
                        inputs: start.inputs.to_vec(),
                        first: start.first,
                        delivered: 0,
                        gaps: Vec::new(),
                        next: start.first,
                        ended: None,
                        interrupted_at: None,
                    });
                }
                Some(captured) => {
                    let take = takes.last_mut().expect("a take began before");
                    has_ended = take.note(captured, at_most);
                }
            }
            if has_ended {
                assert!(consumer.release());
            }
        }
    }
}

impl TakeBook {
    /// Notes what came next, and returns whether that was the end.
    fn note(&mut self, captured: Captured<'_>, at_most: usize) -> bool {
        assert_eq!(self.ended, None);
        assert_eq!(self.interrupted_at, None);
        match captured {
            Captured::Began(start) => panic!("{start:?} while {self:?} goes on"),
            Captured::Frames(frames) => {
                assert_eq!(frames.first, self.next, "every frame comes once");
                assert!((1..=at_most).contains(&frames.count()));
                let width = self.inputs.len();
                assert_eq!(frames.samples.len(), frames.count() * width);
                for (frame, samples) in (frames.first..).zip(frames.samples.chunks(width)) {
                    for (input, sample) in self.inputs.iter().zip(samples) {
                        let expected = dry(*input, frame).to_bits();
                        assert_eq!(sample.to_bits(), expected, "input {input}, frame {frame}");
                    }
                }
                self.delivered += frames.count() as u64;
                self.next += frames.count() as u64;
            }
            Captured::Gap { first, frames } => {
                assert_eq!(first, self.next);
                assert!(frames > 0);
                self.next += frames;
                self.gaps.push(first..self.next);
            }
            Captured::Interrupted { at } => {
                assert_eq!(at, self.next, "every accepted frame arrived or is missing");
                self.interrupted_at = Some(at);
                return true;
            }
            Captured::Ended { at, reason } => {
                assert_eq!(at, self.next, "every frame arrived or is missing");
                self.ended = Some((at, reason));
                return true;
            }
        }
        false
    }
}
