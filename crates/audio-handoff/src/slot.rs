//! One slot of the exchange: who has it, and what lies in it.
//!
//! The whole ownership is one word, and every way it may change is here. The
//! callback offers a period in a slot that is its own. A worker takes the
//! offer and gives the slot back with a result. The callback withdraws an
//! offer that nobody took. Taking and withdrawing replace the same value, so
//! exactly one of them succeeds.

use std::num::{NonZeroU32, NonZeroUsize};

use crate::region::{Layout, SLOT_WORDS, Sample, Word};

/// Bits of the number of a period in the word of a slot.
///
/// A number comes back after 2³⁸ periods: 11 years of periods of 64 frames at
/// 48 kHz. Even then nothing is mistaken, because a slot is not offered again
/// before its earlier offer has come back.
const SEQUENCE_BITS: u32 = 38;
const SEQUENCE_MASK: u64 = (1 << SEQUENCE_BITS) - 1;
/// Bits of a generation in the word of a slot.
pub(crate) const GENERATION_BITS: u32 = 24;
const GENERATION_MASK: u64 = (1 << GENERATION_BITS) - 1;
const STATE_SHIFT: u32 = SEQUENCE_BITS + GENERATION_BITS;

/// Numbers the workers of a device epoch. A number is given once.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Generation(NonZeroU32);

impl Generation {
    /// The generation with a number, if it is one a control side can give.
    /// This is how a worker in another process learns its own.
    pub fn new(number: u32) -> Option<Self> {
        let number = NonZeroU32::new(number)?;
        (u64::from(number.get()) <= GENERATION_MASK).then_some(Self(number))
    }

    /// Returns the number, counted from 1.
    pub fn get(self) -> u32 {
        self.0.get()
    }
}

/// The name of one offer: which worker it is for, and which period it is.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Ticket {
    pub(crate) generation: Generation,
    pub(crate) sequence: u64,
}

/// What a word says about a slot. Zero, and everything else, says that no
/// worker has a claim to it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum State {
    /// The worker of the generation may take it.
    Offered = 1,
    /// The worker has it.
    Taken = 2,
    /// The worker gave it back with a result.
    Returned = 3,
}

impl Ticket {
    /// The word that says this about the offer.
    pub(crate) fn word(self, state: State) -> u64 {
        let generation = u64::from(self.generation.get()) << SEQUENCE_BITS;
        (state as u64) << STATE_SHIFT | generation | (self.sequence & SEQUENCE_MASK)
    }

    /// Reads the offer out of a word, if there is one a worker may take.
    fn offered(word: u64) -> Option<Self> {
        let number = (word >> SEQUENCE_BITS) & GENERATION_MASK;
        let ticket = Self {
            generation: Generation::new(u32::try_from(number).ok()?)?,
            sequence: word & SEQUENCE_MASK,
        };
        (ticket.word(State::Offered) == word).then_some(ticket)
    }
}

/// What became of an offer at its deadline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Withdrawal {
    /// Nobody had taken it. The slot is the callback's again.
    Untaken,
    /// The worker gave it back, but too late. The slot is the callback's again.
    Returned,
    /// The worker has it, or left a word that nobody can read. Only its return
    /// or its proven end frees the slot.
    Kept,
}

/// A slot in the region.
#[derive(Clone, Copy)]
pub(crate) struct Slot<'a> {
    owner: &'a Word,
    first: &'a Word,
    frames: &'a Word,
    samples: &'a [Sample],
    slot_frames: NonZeroUsize,
    inputs: usize,
}

impl<'a> Slot<'a> {
    pub(crate) fn new(
        [owner, first, frames, ..]: &'a [Word; SLOT_WORDS],
        samples: &'a [Sample],
        layout: &Layout,
    ) -> Self {
        Self {
            owner,
            first,
            frames,
            samples,
            slot_frames: layout.slot_frames,
            inputs: layout.inputs(),
        }
    }

    /// The samples of one input.
    pub(crate) fn input(&self, channel: usize) -> &'a [Sample] {
        let mut inputs = self.channels().take(self.inputs);
        inputs.nth(channel).unwrap_or_default()
    }

    /// The samples of one output.
    pub(crate) fn output(&self, channel: usize) -> &'a [Sample] {
        let mut outputs = self.channels().skip(self.inputs);
        outputs.nth(channel).unwrap_or_default()
    }

    fn channels(&self) -> std::slice::ChunksExact<'a, Sample> {
        self.samples.chunks_exact(self.slot_frames.get())
    }

    /// Offers the period that was written into this slot. The callback owns
    /// the slot, so there is nobody to agree with.
    pub(crate) fn offer(&self, ticket: Ticket, first: u64, frames: usize) {
        self.first.store(first);
        self.frames.store(frames as u64);
        self.owner.store(ticket.word(State::Offered));
    }

    /// Takes the period in this slot, if it is offered to this generation.
    ///
    /// The offer of a predecessor stays where it is: the callback withdraws it
    /// at its deadline.
    pub(crate) fn take(&self, generation: Generation) -> Option<Ticket> {
        let seen = self.owner.load();
        let ticket = Ticket::offered(seen).filter(|ticket| ticket.generation == generation)?;
        self.owner.replace(seen, ticket.word(State::Taken)).ok()?;
        Some(ticket)
    }

    /// The first frame and the length of the period that was taken, at most as
    /// long as the slot.
    pub(crate) fn period(&self) -> (u64, usize) {
        let frames = usize::try_from(self.frames.load()).unwrap_or(usize::MAX);
        (self.first.load(), frames.min(self.slot_frames.get()))
    }

    /// Gives a taken period back with the result in the outputs.
    pub(crate) fn give_back(&self, ticket: Ticket) -> bool {
        let taken = ticket.word(State::Taken);
        let returned = ticket.word(State::Returned);
        self.owner.replace(taken, returned).is_ok()
    }

    /// Whether the worker gave back exactly this offer.
    pub(crate) fn is_returned(&self, ticket: Ticket) -> bool {
        self.owner.load() == ticket.word(State::Returned)
    }

    /// Withdraws an offer, unless a worker was faster.
    pub(crate) fn withdraw(&self, ticket: Ticket) -> Withdrawal {
        match self.owner.replace(ticket.word(State::Offered), 0) {
            Ok(()) => Withdrawal::Untaken,
            Err(found) if found == ticket.word(State::Returned) => Withdrawal::Returned,
            Err(_) => Withdrawal::Kept,
        }
    }
}
