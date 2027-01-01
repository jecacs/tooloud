//! The dry path: one take at a time, from the callback to the consumer.
//!
//! The queue holds whole frames, each with its number, so its capacity counts
//! frames whatever the lengths of the periods were, and a gap shows as a jump
//! of the numbers. What says where a take starts and ends has a place of its
//! own beside the queue, which a full queue cannot touch.
//!
//! None of this memory is in the region that a worker reaches.

#[cfg(test)]
mod walk;

use std::fmt;
use std::iter::Chain;
use std::num::NonZeroU64;
use std::slice::ChunksExact;
use std::sync::Arc;
#[cfg(not(test))]
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use crate::region::{Sample, Word, zeroed};
#[cfg(test)]
use crate::walk::steps::atomic::AtomicU64;
use crate::{Capture, Epoch, Setup};

/// Names a take. The control side chooses it, for example the identity under
/// which the take was registered before any input was admitted.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TakeId(pub u128);

/// Why a take ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum End {
    /// Control stopped it.
    Stopped = 1,
    /// Control did not renew the lease in time.
    LeaseRanOut = 2,
    /// The device stopped calling.
    DeviceStopped = 3,
}

/// Where a take stands.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Phase {
    /// There is no take, or its consumer released it.
    Idle = 0,
    /// It starts with the next period.
    Armed = 1,
    /// It receives frames.
    Rolling = 2,
    /// Control wants it to end. The callback ends it.
    Stopping = 3,
    /// It has ended, and the consumer may still be reading it.
    Ended = 4,
}

/// The phase of a take and its number. The number tells a take from the next
/// one with the same phase.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Status {
    pub(crate) serial: u64,
    pub(crate) phase: Phase,
}

const PHASE_BITS: u32 = 3;

impl Status {
    fn word(self) -> u64 {
        self.serial << PHASE_BITS | self.phase as u64
    }

    fn read(word: u64) -> Self {
        let phase = match word & ((1 << PHASE_BITS) - 1) {
            1 => Phase::Armed,
            2 => Phase::Rolling,
            3 => Phase::Stopping,
            4 => Phase::Ended,
            _ => Phase::Idle,
        };
        Self {
            serial: word >> PHASE_BITS,
            phase,
        }
    }

    pub(crate) fn with(self, phase: Phase) -> Self {
        Self { phase, ..self }
    }
}

/// The number of a frame in the queue. Like a sample it is published by a
/// word that is stored after it.
#[derive(Debug, Default)]
struct Number(AtomicU64);

/// The frames of the queue in the order in which they are used.
type Around<'a, T> = Chain<ChunksExact<'a, T>, ChunksExact<'a, T>>;

/// No positive period starts here, so this value can claim the take's end.
const LEASE_ENDED: u64 = u64::MAX;

// Terminal reason used only on the private dry path.
const INPUT_REFUSED: u64 = 4;

enum LeaseDecision {
    Keep,
    KeepAndExpire,
    End(End),
}

/// What control, the callback and the consumer know about the take.
#[derive(Debug)]
pub(crate) struct Tape {
    epoch: Epoch,
    rate: u32,
    /// The frames that the queue holds.
    capacity: NonZeroU64,
    /// The samples from one frame of the queue to the next, for all inputs.
    width: usize,
    numbers: Box<[Number]>,
    samples: Box<[Sample]>,
    /// Frames that the callback has ever written. Only the callback stores it.
    written: Word,
    /// Frames that the consumer has ever read. Only the consumer stores it.
    read: Word,

    status: Word,
    /// Written by control while there is no take.
    take: [Word; 2],
    selected: Word,
    inputs: Box<[Word]>,
    /// Written by the callback before the take rolls.
    first: Word,
    /// Written by the callback before the take has ended.
    end: Word,
    reason: Word,

    /// Where the lease starts, or LEASE_ENDED once either side claims the end.
    lease_from: Word,
    /// The frame that the device will present next.
    position: Word,
    /// Not zero once no period will come any more.
    closed: Word,
}

impl Tape {
    pub(crate) fn new(setup: &Setup) -> Self {
        Self {
            epoch: setup.epoch,
            rate: setup.rate,
            capacity: NonZeroU64::new(setup.queue_frames as u64).unwrap_or(NonZeroU64::MIN),
            width: setup.inputs,
            numbers: zeroed(setup.queue_frames),
            samples: zeroed(setup.queue_frames.saturating_mul(setup.inputs)),
            written: Word::default(),
            read: Word::default(),
            status: Word::default(),
            take: [Word::default(), Word::default()],
            selected: Word::default(),
            inputs: zeroed(setup.inputs),
            first: Word::default(),
            end: Word::default(),
            reason: Word::default(),
            lease_from: Word::default(),
            position: Word::default(),
            closed: Word::default(),
        }
    }

    pub(crate) fn status(&self) -> Status {
        Status::read(self.status.load())
    }

    /// Moves the take from one phase to another, unless another side was
    /// faster.
    pub(crate) fn advance(&self, from: Status, to: Phase) -> bool {
        self.status
            .replace(from.word(), from.with(to).word())
            .is_ok()
    }

    /// Control arms a take. The caller has seen that there is none.
    pub(crate) fn arm(&self, after: Status, take: TakeId, inputs: &[usize]) -> Status {
        let [high, low] = &self.take;
        high.store((take.0 >> 64) as u64);
        low.store(take.0 as u64);
        for (word, input) in self.inputs.iter().zip(inputs) {
            word.store(*input as u64);
        }
        self.selected.store(inputs.len() as u64);
        let armed = Status {
            serial: after.serial.wrapping_add(1),
            phase: Phase::Armed,
        };
        self.status.store(armed.word());
        armed
    }

    /// The selected inputs of the take, in the order control gave them.
    fn selection(&self) -> impl Iterator<Item = usize> {
        let count = usize::try_from(self.selected.load()).unwrap_or(usize::MAX);
        let inputs = self.inputs.iter().take(count);
        inputs.map(|input| usize::try_from(input.load()).unwrap_or(usize::MAX))
    }

    pub(crate) fn position(&self) -> u64 {
        self.position.load()
    }

    pub(crate) fn present(&self, next: u64) {
        self.position.store(next);
    }

    /// Renews a rolling take unless its end has already been claimed.
    pub(crate) fn renew(&self) -> bool {
        let from = self.lease_from.load();
        if from == LEASE_ENDED {
            return false;
        }
        // The first renewal is at the take's start, which may be ahead of the
        // published position. At the final position there are no more frames.
        let next = self.position();
        let next = if next == LEASE_ENDED {
            from
        } else {
            from.max(next)
        };
        self.lease_from.replace(from, next).is_ok()
    }

    /// Claims the end before acknowledging a stop of a rolling take.
    pub(crate) fn stop(&self, rolling: Status) -> bool {
        let from = self.lease_from.load();
        if from == LEASE_ENDED || self.lease_from.replace(from, LEASE_ENDED).is_err() {
            return false;
        }
        // A repeated stop can also be acknowledged until the callback has
        // finished publishing the end. The callback may have done so already.
        self.advance(rolling, Phase::Stopping);
        true
    }

    /// Decides whether a period fits its lease, or closes the lease on device
    /// shutdown. A renewal can win until the callback claims the end.
    /// A claim already in the word belongs to control: the one callback stops
    /// consulting the lease once it claims the end itself.
    fn check_lease(&self, lease: u64, end: Option<u64>) -> LeaseDecision {
        let mut from = self.lease_from.load();
        // The position cannot advance while this callback is making its
        // decision. At most one in-flight renewal uses an earlier position,
        // and only the first at the current position can change the origin.
        for _ in 0..3 {
            if from == LEASE_ENDED {
                return LeaseDecision::End(End::Stopped);
            }
            let elapsed = end.map(|end| end.saturating_sub(from));
            let decision = match elapsed {
                Some(elapsed) if elapsed < lease => return LeaseDecision::Keep,
                Some(elapsed) if elapsed == lease => LeaseDecision::KeepAndExpire,
                Some(_) => LeaseDecision::End(End::LeaseRanOut),
                None => LeaseDecision::End(End::DeviceStopped),
            };
            match self.lease_from.replace(from, LEASE_ENDED) {
                Ok(()) => return decision,
                Err(current) => from = current,
            }
        }
        // Only a stop can cause a third replacement to fail.
        LeaseDecision::End(End::Stopped)
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load() != 0
    }

    /// The frames of the queue from the one with this count on, once around.
    fn frames_from<'a, T>(&self, all: &'a [T], width: usize, count: u64) -> Around<'a, T> {
        let start = usize::try_from(count % self.capacity).unwrap_or_default();
        let start = start.saturating_mul(width).min(all.len());
        let (before, from) = all.split_at_checked(start).unwrap_or((all, &[]));
        let width = width.max(1);
        from.chunks_exact(width).chain(before.chunks_exact(width))
    }
}

/// The callback's end of the dry path.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Recorder {
    /// The take that receives frames.
    rolling: Option<Rolling>,
    /// Its inputs. The memory is there for all of them.
    inputs: Box<[usize]>,
    lease: u64,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Rolling {
    status: Status,
    /// How many of the inputs were selected.
    selected: usize,
    /// The end of the last period that was presented to the take.
    end: u64,
    refused_tail: bool,
}

impl Recorder {
    pub(crate) fn new(setup: &Setup) -> Self {
        Self {
            rolling: None,
            inputs: vec![0; setup.inputs].into_boxed_slice(),
            lease: setup.lease,
        }
    }

    /// Presents a period, which ends at `end`, to the take.
    pub(crate) fn period(
        &mut self,
        tape: &Tape,
        first: u64,
        end: u64,
        input: &[&[f32]],
    ) -> Capture {
        let status = tape.status();
        if status.phase == Phase::Armed {
            self.start(tape, status, first);
        }
        let Some(rolling) = &mut self.rolling else {
            return Capture::NoTake;
        };
        let expires = match tape.check_lease(self.lease, Some(end)) {
            LeaseDecision::Keep => false,
            LeaseDecision::KeepAndExpire => true,
            LeaseDecision::End(reason) => {
                self.finish(tape, reason);
                return Capture::NoTake;
            }
        };
        rolling.end = end;
        rolling.refused_tail = false;
        let selected = rolling.selected;
        let capture = if self.write(tape, first, selected, input) {
            Capture::Admitted
        } else {
            Capture::Full
        };
        if expires {
            self.finish(tape, End::LeaseRanOut);
        }
        capture
    }

    /// Records a refused nonempty call without inferring any device time.
    pub(crate) fn refused(&mut self, tape: &Tape) {
        let Some(rolling) = self.rolling.as_mut() else {
            return;
        };
        // While this recorder is rolling, the sentinel can only be a Stop
        // claimed by control. That Stop excludes the current input.
        if tape.lease_from.load() == LEASE_ENDED {
            self.finish(tape, End::Stopped);
        } else {
            rolling.refused_tail = true;
        }
    }

    /// Starts an armed take with the period at `first`, unless control has
    /// just cancelled it.
    fn start(&mut self, tape: &Tape, armed: Status, first: u64) {
        let mut selected: usize = 0;
        for (input, chosen) in self.inputs.iter_mut().zip(tape.selection()) {
            *input = chosen;
            selected = selected.saturating_add(1);
        }
        tape.first.store(first);
        tape.lease_from.store(first);
        if tape.advance(armed, Phase::Rolling) {
            self.rolling = Some(Rolling {
                status: armed,
                selected,
                end: first,
                refused_tail: false,
            });
        }
    }

    /// Ends the take after the last period that was presented to it.
    fn finish(&mut self, tape: &Tape, reason: End) {
        if let Some(rolling) = self.rolling.take() {
            tape.end.store(rolling.end);
            let reason = if rolling.refused_tail {
                INPUT_REFUSED
            } else {
                reason as u64
            };
            tape.reason.store(reason);
            // Publishes the last period and the reason selected by the lease.
            tape.status.store(rolling.status.with(Phase::Ended).word());
        }
    }

    /// Copies the selected inputs of a whole period, or nothing of it.
    fn write(&self, tape: &Tape, first: u64, selected: usize, input: &[&[f32]]) -> bool {
        let written = tape.written.load();
        let held = written.saturating_sub(tape.read.load());
        let frames = input.first().map_or(0, |channel| channel.len()) as u64;
        if held.saturating_add(frames) > tape.capacity.get() {
            return false;
        }
        let numbers = tape.frames_from(&tape.numbers, 1, written);
        for (place, number) in numbers.flatten().zip(first..first.saturating_add(frames)) {
            place.0.store(number, Ordering::Relaxed);
        }
        for (index, chosen) in self.inputs.iter().take(selected).enumerate() {
            let places = tape.frames_from(&tape.samples, tape.width, written);
            let channel = input.get(*chosen).copied().unwrap_or_default();
            for (place, sample) in places.zip(channel) {
                if let Some(place) = place.get(index) {
                    place.store(sample.to_bits());
                }
            }
        }
        // Publishes everything above.
        tape.written.store(written.saturating_add(frames));
        true
    }

    /// The device has stopped: ends the take, or cancels it before its start.
    pub(crate) fn close(&mut self, tape: &Tape) {
        tape.closed.store(1);
        let status = tape.status();
        if status.phase == Phase::Armed {
            // Control may be cancelling it too. Either way it is gone.
            tape.advance(status, Phase::Idle);
        } else if self.rolling.is_some()
            && let LeaseDecision::End(reason) = tape.check_lease(self.lease, None)
        {
            self.finish(tape, reason);
        }
    }
}

/// The consumer's endpoint. It stands where the writer of the takes will be.
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub struct Consumer {
    tape: Arc<Tape>,
    /// Holds the frames of one reading.
    samples: Box<[f32]>,
    inputs: Vec<usize>,
    progress: Progress,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Progress {
    /// Waits for a take to start.
    Waiting,
    /// Has learned the start, and this is the frame it expects next.
    Rolling(u64),
    /// Has learned the end.
    Ended,
}

/// The most frames that one reading returns.
const MOST_READ: usize = 4_096;

/// What the consumer learns next about the take.
#[derive(Debug, PartialEq)]
pub enum Captured<'a> {
    /// A take started. This comes before its first frame.
    Began(TakeStart<'a>),
    /// Frames that follow each other without a gap.
    Frames(Frames<'a>),
    /// Frames that were presented to the take, or lost by the device during
    /// it, and that the consumer will never see.
    Gap {
        /// The first missing frame.
        first: u64,
        /// How many frames are missing.
        frames: u64,
    },
    /// The take has ended, and everything before it was read. Release the take
    /// once nothing more is to be done with it.
    Ended {
        /// The first frame that does not belong to the take any more.
        at: u64,
        /// Why it ended.
        reason: End,
    },
    /// The take ended with a refused input tail. Release it after reading.
    Interrupted {
        /// The last accepted exclusive boundary. The missing input has no known extent.
        at: u64,
    },
}

/// The start of a take.
#[derive(Debug, PartialEq)]
pub struct TakeStart<'a> {
    /// The identity that control gave it.
    pub take: TakeId,
    /// The device epoch that numbers its frames.
    pub epoch: Epoch,
    /// The frames of that epoch in a second.
    pub rate: u32,
    /// The selected inputs, counted from 0, in the order of the samples of a
    /// frame.
    pub inputs: &'a [usize],
    /// Its first frame.
    pub first: u64,
}

/// Frames of a take in one piece.
#[derive(Debug, PartialEq)]
pub struct Frames<'a> {
    /// The number of the first frame.
    pub first: u64,
    /// The samples of the selected inputs, frame after frame.
    pub samples: &'a [f32],
    inputs: usize,
}

impl Frames<'_> {
    /// How many frames there are.
    pub fn count(&self) -> usize {
        self.samples.len().checked_div(self.inputs).unwrap_or(0)
    }
}

impl Consumer {
    pub(crate) fn new(tape: Arc<Tape>) -> Self {
        let frames = tape.numbers.len().min(MOST_READ);
        Self {
            samples: vec![0.0; frames.saturating_mul(tape.width)].into_boxed_slice(),
            inputs: Vec::with_capacity(tape.width),
            progress: Progress::Waiting,
            tape,
        }
    }

    /// Reads what comes next. A block of samples holds up to `at_most` frames
    /// and never more than 4,096. A zero limit still allows start, gap and end
    /// notices, and leaves queued samples for a later read.
    ///
    /// The frames of a period can be read as soon as the callback has copied
    /// them, before it turns to the effect.
    pub fn read(&mut self, at_most: usize) -> Option<Captured<'_>> {
        let status = self.tape.status();
        let next = match self.progress {
            Progress::Ended => return None,
            Progress::Rolling(next) => next,
            Progress::Waiting => {
                return match status.phase {
                    Phase::Idle | Phase::Armed => None,
                    Phase::Rolling | Phase::Stopping | Phase::Ended => Some(self.begin()),
                };
            }
        };
        let read = self.tape.read.load();
        let held = self.tape.written.load().saturating_sub(read);
        let numbers = self.tape.frames_from(&self.tape.numbers, 1, read);
        let held = usize::try_from(held).unwrap_or(usize::MAX);
        let mut numbers = numbers.flatten().take(held);
        let number = |place: &Number| place.0.load(Ordering::Relaxed);
        let Some(first) = numbers.next().map(number) else {
            return self.after_the_last_frame(status, next);
        };
        if first > next {
            self.progress = Progress::Rolling(first);
            return Some(Captured::Gap {
                first: next,
                frames: first.saturating_sub(next),
            });
        }
        if at_most == 0 {
            return None;
        }

        let selected = self.inputs.len();
        let room = self.samples.len().checked_div(selected).unwrap_or(0);
        let expected = first.saturating_add(1)..;
        let following = numbers
            .zip(expected)
            .take_while(|(place, next)| number(place) == *next);
        let count = following
            .take(at_most.min(MOST_READ).min(room).saturating_sub(1))
            .count()
            .saturating_add(1);
        let places = self
            .tape
            .frames_from(&self.tape.samples, self.tape.width, read);
        let frames = self.samples.chunks_exact_mut(selected.max(1)).take(count);
        for (frame, place) in frames.zip(places) {
            for (sample, place) in frame.iter_mut().zip(place) {
                *sample = f32::from_bits(place.load());
            }
        }
        // From here on the callback may write over these frames.
        self.tape.read.store(read.saturating_add(count as u64));
        self.progress = Progress::Rolling(first.saturating_add(count as u64));
        let samples = self.samples.get(..count.saturating_mul(selected));
        Some(Captured::Frames(Frames {
            first,
            samples: samples.unwrap_or_default(),
            inputs: selected,
        }))
    }

    fn begin(&mut self) -> Captured<'_> {
        let first = self.tape.first.load();
        let [high, low] = &self.tape.take;
        let take = TakeId(u128::from(high.load()) << 64 | u128::from(low.load()));
        self.inputs.clear();
        self.inputs.extend(self.tape.selection());
        self.progress = Progress::Rolling(first);
        Captured::Began(TakeStart {
            take,
            epoch: self.tape.epoch,
            rate: self.tape.rate,
            inputs: &self.inputs,
            first,
        })
    }

    /// The queue is empty. `status` was read before it was found empty, so if
    /// the take had ended by then, nothing more will come.
    fn after_the_last_frame(&mut self, status: Status, next: u64) -> Option<Captured<'_>> {
        if status.phase != Phase::Ended {
            return None;
        }
        let at = self.tape.end.load();
        if next < at {
            self.progress = Progress::Rolling(at);
            return Some(Captured::Gap {
                first: next,
                frames: at.saturating_sub(next),
            });
        }
        self.progress = Progress::Ended;
        let reason = match self.tape.reason.load() {
            1 => End::Stopped,
            2 => End::LeaseRanOut,
            INPUT_REFUSED => return Some(Captured::Interrupted { at }),
            _ => End::DeviceStopped,
        };
        Some(Captured::Ended { at, reason })
    }

    /// Lets go of a take whose end was read, so that the next one can be
    /// armed. Returns whether there was one.
    pub fn release(&mut self) -> bool {
        if !matches!(self.progress, Progress::Ended) {
            return false;
        }
        self.progress = Progress::Waiting;
        self.tape.advance(self.tape.status(), Phase::Idle)
    }
}

impl fmt::Display for End {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Stopped => "control stopped it",
            Self::LeaseRanOut => "control did not renew it",
            Self::DeviceStopped => "the device stopped",
        })
    }
}
