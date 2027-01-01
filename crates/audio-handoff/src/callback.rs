//! The device's side: one call for each period.
//!
//! A call has to be safe on the thread of a device (R1, R2). What holds that
//! up, and where:
//!
//! - **It allocates and frees nothing.** Everything it writes to was allocated
//!   by the preparation, and no collection grows. No lint sees that. The tests
//!   of `librecompose-audio-handoff-process` count it.
//! - **It takes no lock and cannot panic.** The lints at the top of the crate
//!   forbid blocking types, indexing, unwrapping, unchecked arithmetic and
//!   panicking macros. They do not see a method that panics for some arguments
//!   unless `clippy.toml` names it. The one such method in use cuts chunks, and
//!   the length of a chunk is a non-zero type or at least 1.
//! - **Its work is bounded.** The loops run over the channels and frames of the
//!   period and over the slots, whose number is fixed. The one loop that waits
//!   ends at the deadline. No bound comes from the shared region.
//!
//! The clock and the wake-up lie behind [`Pace`], which asks the same of them.
//!
//! The lints read the source. The example `cannot_panic` of
//! `librecompose-audio-handoff-process` asks the optimizer about the compiled
//! code: it links only if nothing here can panic.

use std::sync::Arc;

use crate::capture::{Recorder, Tape};
use crate::desk::Desk;
use crate::exchange::{Deadline, Exchange};
use crate::{Generation, Layout, Pace, Region};

/// The endpoint of the device.
///
/// It is called for one period after the other and never frees anything.
/// Once the device has stopped, hand it back to the control side, which gives
/// it to [`Control::close`](crate::Control::close). Wherever it is dropped, the
/// take ends.
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub struct Callback<R, P> {
    region: R,
    pace: P,
    tape: Arc<Tape>,
    desk: Arc<Desk>,
    recorder: Recorder,
    exchange: Exchange,
    layout: Layout,
    /// The number of the next period.
    sequence: u64,
    /// The frame after the last period, once there was one.
    expected: Option<u64>,
}

/// The buffers of one period.
pub(crate) struct Block<'a, 'o> {
    pub(crate) sequence: u64,
    pub(crate) first: u64,
    pub(crate) frames: usize,
    pub(crate) deadline: Deadline,
    pub(crate) input: &'a [&'a [f32]],
    pub(crate) output: &'a mut [&'o mut [f32]],
}

/// What the callback did in one call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Report {
    /// The call was a period.
    Period(PeriodReport),
    /// The call had no frames. It changed nothing.
    Empty,
    /// The call was refused whole. It advances neither the device clock nor
    /// the exchange. A nonempty refusal can interrupt a rolling take.
    Refused(Fault),
}

/// What the callback did in one period.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeriodReport {
    /// The number of the period in its epoch, counted from 0.
    pub sequence: u64,
    /// Its first frame.
    pub first: u64,
    /// Its length.
    pub frames: usize,
    /// The frames that the device lost before it.
    pub lost: u64,
    /// What the take received.
    pub capture: Capture,
    /// What the output played.
    pub output: Output,
}

/// What a take received of a period.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Capture {
    /// The period belongs to no take.
    NoTake,
    /// All of it.
    Admitted,
    /// Nothing of it: the queue had no room for the whole period.
    Full,
}

/// What the output of a period was.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Output {
    /// The block that this generation made for the period with this number.
    Played {
        /// The generation, which was attached when the block was accepted.
        generation: Generation,
        /// The number of the period whose input the worker was given.
        sequence: u64,
    },
    /// The fallback.
    Silent(Silence),
}

/// Why the output was the fallback.
///
/// One period later, this is what became of the period before.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Silence {
    /// One period later: the first period has nothing to play yet.
    Priming,
    /// No generation was attached.
    NoWorker,
    /// The period has more frames than a slot.
    TooLong,
    /// Workers hold every slot.
    NoSlot,
    /// The period was offered, and no acceptable block was found in time.
    Missed,
    /// The block came in time and held a NaN or an infinity.
    NotFinite,
    /// One period later: the block has another length than the period that
    /// would play it.
    OtherLength,
}

/// What was wrong with a refused call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    /// A channel is missing or one too many, or a buffer does not have the
    /// length that the call states.
    Buffers,
    /// The position is behind the one that was expected, or past the last
    /// frame that can be numbered.
    Position,
}

impl<R: Region, P: Pace> Callback<R, P> {
    pub(crate) fn new(
        region: R,
        pace: P,
        tape: Arc<Tape>,
        desk: Arc<Desk>,
        recorder: Recorder,
        exchange: Exchange,
        layout: Layout,
    ) -> Self {
        Self {
            region,
            pace,
            tape,
            desk,
            recorder,
            exchange,
            layout,
            sequence: 0,
            expected: None,
        }
    }

    /// Handles one call of the device: `frames` frames that start at device
    /// frame `first`, with one buffer of that length for each channel.
    ///
    /// The callback marks the deadline at entry, then gives the input to
    /// capture before it handles the exchange. It writes the whole output in
    /// every call.
    pub fn period(
        &mut self,
        first: u64,
        frames: usize,
        input: &[&[f32]],
        output: &mut [&mut [f32]],
    ) -> Report {
        let deadline = self.exchange.deadline(&self.region, &mut self.pace, frames);
        let report = match self.examine(first, frames, input, output) {
            Err(fault) => {
                self.desk.tally.refused.add(1);
                if frames != 0 {
                    self.recorder.refused(&self.tape);
                }
                Report::Refused(fault)
            }
            Ok(_) if frames == 0 => {
                self.desk.tally.empty.add(1);
                Report::Empty
            }
            Ok(end) => {
                let lost = first.saturating_sub(self.expected.unwrap_or(first));
                let capture = self.recorder.period(&self.tape, first, end, input);
                self.tape.present(end);
                self.expected = Some(end);
                let sequence = self.sequence;
                self.sequence = sequence.wrapping_add(1);
                let mut block = Block {
                    sequence,
                    first,
                    frames,
                    deadline,
                    input,
                    output,
                };
                let sound =
                    self.exchange
                        .period(&self.region, &self.desk, &mut self.pace, &mut block);
                let report = PeriodReport {
                    sequence,
                    first,
                    frames,
                    lost,
                    capture,
                    output: sound,
                };
                self.count(&report);
                Report::Period(report)
            }
        };
        match report {
            Report::Period(PeriodReport {
                output: Output::Played { .. },
                ..
            }) => {}
            _ => fall_back(output),
        }
        report
    }

    /// What the dry path remembers from one call to the next.
    #[cfg(test)]
    pub(crate) fn between_two_calls(&self) -> &Recorder {
        &self.recorder
    }

    /// Checks a call, and returns the frame after its last one.
    fn examine(
        &self,
        first: u64,
        frames: usize,
        input: &[&[f32]],
        output: &[&mut [f32]],
    ) -> Result<u64, Fault> {
        let channels = input.len() == self.layout.inputs() && output.len() == self.layout.outputs();
        let lengths = input.iter().all(|channel| channel.len() == frames)
            && output.iter().all(|channel| channel.len() == frames);
        if !channels || !lengths {
            return Err(Fault::Buffers);
        }
        if frames > 0 && self.expected.is_some_and(|expected| first < expected) {
            return Err(Fault::Position);
        }
        first.checked_add(frames as u64).ok_or(Fault::Position)
    }

    fn count(&self, report: &PeriodReport) {
        let tally = &self.desk.tally;
        let frames = report.frames as u64;
        tally.periods.add(1);
        tally.lost_frames.add(report.lost);
        match report.capture {
            Capture::NoTake => {}
            Capture::Admitted => tally.admitted_frames.add(frames),
            Capture::Full => tally.dropped_frames.add(frames),
        }
        let outcome = match report.output {
            Output::Played { .. } => return tally.played.add(1),
            Output::Silent(silence) => match silence {
                Silence::Priming => &tally.priming,
                Silence::NoWorker => &tally.no_worker,
                Silence::TooLong => &tally.too_long,
                Silence::NoSlot => &tally.no_slot,
                Silence::Missed => &tally.missed,
                Silence::NotFinite => &tally.not_finite,
                Silence::OtherLength => &tally.other_length,
            },
        };
        outcome.add(1);
        tally.fallback_frames.add(frames);
    }
}

/// What the output plays when there is no block to play: silence.
///
/// This is the one place that decides it. Whether the musician should hear the
/// dry input instead is open (D-01). An automatic switch to the dry signal can
/// surprise the performer, so nothing here does it.
fn fall_back(output: &mut [&mut [f32]]) {
    for channel in output {
        channel.fill(0.0);
    }
}

impl<R, P> Drop for Callback<R, P> {
    /// The device has stopped: the end of the take still reaches the consumer.
    fn drop(&mut self) {
        self.recorder.close(&self.tape);
    }
}
