//! The wet path of the callback: one offer in each period, and what may play.
//!
//! What the callback knows about its slots it keeps here, in memory that no
//! worker can reach. From the region it reads the word of a slot, only to
//! compare it with the value it expects, and the samples of a block.

#[cfg(test)]
mod walk;

use crate::callback::Block;
use crate::desk::Desk;
use crate::hang::{Debt, Share, owed_after};
use crate::setup::Budget;
use crate::slot::{Slot, Ticket, Withdrawal};
use crate::{Generation, Layout, Output, Pace, Region, Silence};

/// When the result of an offer has to be there.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Timing {
    /// So long after the start of the callback that made the offer.
    SamePeriod(Budget),
    /// At the start of the callback of the next period.
    OnePeriodLater,
}

/// What the callback observed at entry to enforce the deadline.
pub(crate) enum Deadline {
    SamePeriod(u64),
    OnePeriodLater { previous_ready: bool },
}

/// The callback's end of the exchange.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Exchange {
    layout: Layout,
    timing: Timing,
    /// The offer in each slot that is not the callback's own.
    out: Box<[Option<Offer>]>,
    /// One period later: the offer of the period before, or why it made none.
    before: Result<Offer, Silence>,
    debt: Debt,
}

/// An offer, as the callback remembers it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Offer {
    slot: usize,
    ticket: Ticket,
    frames: usize,
}

/// One period of the exchange.
struct Round<'a, R> {
    region: &'a R,
    desk: &'a Desk,
    /// The generation that the period is offered to.
    attached: Option<Generation>,
    /// Whether a result of this generation was found, in time or late.
    answered: bool,
    /// The offer of this period, until its result is found.
    open: Option<Offer>,
}

impl<R> Round<'_, R> {
    /// A result was found, in time or late.
    fn found(&mut self, offer: Offer) {
        self.answered |= self.attached == Some(offer.ticket.generation);
        self.open = self.open.filter(|open| *open != offer);
    }
}

impl Exchange {
    pub(crate) fn new(layout: Layout, timing: Timing) -> Self {
        Self {
            layout,
            timing,
            out: vec![None; layout.slots()].into_boxed_slice(),
            before: Err(Silence::Priming),
            debt: Debt::default(),
        }
    }

    /// Marks the deadline at callback entry. In pipelined mode this looks at
    /// the previous offer's ownership word once, without taking the result.
    pub(crate) fn deadline<R: Region, P: Pace>(
        &self,
        region: &R,
        pace: &mut P,
        frames: usize,
    ) -> Deadline {
        match self.timing {
            Timing::SamePeriod(budget) => {
                Deadline::SamePeriod(pace.now().saturating_add(budget.of(frames)))
            }
            Timing::OnePeriodLater => Deadline::OnePeriodLater {
                previous_ready: self
                    .before
                    .is_ok_and(|offer| self.is_returned(region, offer)),
            },
        }
    }

    /// The wet path of one period. The output holds a block if it was played,
    /// and anything otherwise.
    pub(crate) fn period<R: Region, P: Pace>(
        &mut self,
        region: &R,
        desk: &Desk,
        pace: &mut P,
        block: &mut Block<'_, '_>,
    ) -> Output {
        let mut round = Round {
            region,
            desk,
            attached: desk.current(),
            answered: false,
            open: None,
        };
        let output = match block.deadline {
            Deadline::SamePeriod(deadline) => self.same_period(&mut round, pace, deadline, block),
            Deadline::OnePeriodLater { previous_ready } => {
                self.one_period_later(&mut round, pace, previous_ready, block)
            }
        };

        let mut held = self.out.iter().flatten();
        let holds = held.any(|offer| round.attached == Some(offer.ticket.generation));
        let share = Share {
            generation: round.attached,
            answered: round.answered,
            waiting: round.open.is_some() || holds,
            frames: block.frames.min(self.layout.slot_frames()) as u64,
        };
        self.debt = owed_after(self.debt, share);
        desk.publish(self.debt);
        output
    }

    fn same_period<R: Region, P: Pace>(
        &mut self,
        round: &mut Round<'_, R>,
        pace: &mut P,
        deadline: u64,
        block: &mut Block<'_, '_>,
    ) -> Output {
        self.collect(round);
        let offer = match self.offer(round, block) {
            Ok(offer) => offer,
            Err(silence) => return Output::Silent(silence),
        };
        pace.offered();
        let output = loop {
            let returned = self.is_returned(round.region, offer);
            // The clock is read after the look. If the deadline has not come
            // by then, it had not come when the result was found.
            if pace.now() >= deadline {
                break self.miss(round, offer);
            }
            if returned {
                break self.accept(round, offer, block);
            }
            pace.wait(deadline);
        };
        // A worker that was late may have come back while the callback waited.
        self.collect(round);
        output
    }

    fn one_period_later<R: Region, P: Pace>(
        &mut self,
        round: &mut Round<'_, R>,
        pace: &mut P,
        previous_ready: bool,
        block: &mut Block<'_, '_>,
    ) -> Output {
        let output = match self.before {
            Ok(offer) if previous_ready => self.accept(round, offer, block),
            Ok(offer) => self.miss(round, offer),
            Err(silence) => Output::Silent(silence),
        };
        self.collect(round);
        self.before = self.offer(round, block);
        if self.before.is_ok() {
            pace.offered();
        }
        output
    }

    /// Looks at every slot that a worker kept beyond its deadline. The slot is
    /// free again if the worker gave it back, or if it is proven to be gone.
    fn collect<R: Region>(&mut self, round: &mut Round<'_, R>) {
        for slot in 0..self.out.len() {
            let Some(offer) = self.out.get(slot).copied().flatten() else {
                continue;
            };
            if self.is_returned(round.region, offer) {
                self.discard(round, offer);
            } else if round.desk.is_gone(offer.ticket.generation) {
                self.free(offer);
                round.desk.tally.reclaimed.add(1);
            }
        }
    }

    /// Offers the period to the attached generation, or says why not.
    fn offer<R: Region>(
        &mut self,
        round: &mut Round<'_, R>,
        block: &Block<'_, '_>,
    ) -> Result<Offer, Silence> {
        let generation = round.attached.ok_or(Silence::NoWorker)?;
        if block.frames > self.layout.slot_frames() {
            return Err(Silence::TooLong);
        }
        let free = self.out.iter().position(Option::is_none);
        let offer = Offer {
            slot: free.ok_or(Silence::NoSlot)?,
            ticket: Ticket {
                generation,
                sequence: block.sequence,
            },
            frames: block.frames,
        };
        let slot = self.slot(round.region, offer).ok_or(Silence::NoSlot)?;
        for (channel, input) in block.input.iter().enumerate() {
            for (place, sample) in slot.input(channel).iter().zip(*input) {
                place.store(sample.to_bits());
            }
        }
        slot.offer(offer.ticket, block.first, block.frames);
        if let Some(out) = self.out.get_mut(offer.slot) {
            *out = Some(offer);
        }
        round.open = Some(offer);
        round.desk.tally.offered.add(1);
        Ok(offer)
    }

    fn is_returned<R: Region>(&self, region: &R, offer: Offer) -> bool {
        let slot = self.slot(region, offer);
        slot.is_some_and(|slot| slot.is_returned(offer.ticket))
    }

    /// Decides whether a result that was found in time plays.
    fn accept<R: Region>(
        &mut self,
        round: &mut Round<'_, R>,
        offer: Offer,
        block: &mut Block<'_, '_>,
    ) -> Output {
        let generation = offer.ticket.generation;
        let sequence = offer.ticket.sequence;
        let fits = offer.frames == block.frames;
        let slot = self.slot(round.region, offer).filter(|_| fits);
        let finite = slot.is_some_and(|slot| copy_finite(slot, block.output));
        // Eligibility uses the generation observed here. Returned slot
        // ownership protects the copied samples until the slot is offered again.
        if round.desk.current() != Some(generation) {
            self.discard(round, offer);
            return Output::Silent(Silence::Missed);
        }
        self.free(offer);
        round.found(offer);
        if !fits {
            return Output::Silent(Silence::OtherLength);
        }
        if !finite {
            return Output::Silent(Silence::NotFinite);
        }
        Output::Played {
            generation,
            sequence,
        }
    }

    /// The deadline of an offer came before a result was found.
    fn miss<R: Region>(&mut self, round: &mut Round<'_, R>, offer: Offer) -> Output {
        match self
            .slot(round.region, offer)
            .map(|slot| slot.withdraw(offer.ticket))
        {
            Some(Withdrawal::Untaken) => {
                self.free(offer);
                round.desk.tally.withdrawn.add(1);
            }
            Some(Withdrawal::Returned) => self.discard(round, offer),
            // The slot stays out. A deadline is no proof that the worker has
            // let go of it.
            Some(Withdrawal::Kept) | None => {}
        }
        Output::Silent(Silence::Missed)
    }

    /// Throws a result away. It never plays, and its slot is free again.
    fn discard<R: Region>(&mut self, round: &mut Round<'_, R>, offer: Offer) {
        self.free(offer);
        round.found(offer);
        if round.desk.current() == Some(offer.ticket.generation) {
            round.desk.tally.late.add(1);
        } else {
            round.desk.tally.stale.add(1);
        }
    }

    /// The slot of an offer is the callback's again.
    fn free(&mut self, offer: Offer) {
        if let Some(out) = self.out.get_mut(offer.slot) {
            *out = None;
        }
    }

    fn slot<'a, R: Region>(&self, region: &'a R, offer: Offer) -> Option<Slot<'a>> {
        self.layout.slot(region, offer.slot)
    }
}

/// Copies a block to the output and returns whether every sample is finite.
/// Each sample is read once, so what was examined is what plays.
fn copy_finite(slot: Slot<'_>, output: &mut [&mut [f32]]) -> bool {
    let mut finite = true;
    for (channel, output) in output.iter_mut().enumerate() {
        for (sample, place) in output.iter_mut().zip(slot.output(channel)) {
            *sample = f32::from_bits(place.load());
            finite &= sample.is_finite();
        }
    }
    finite
}
