//! What control and the callback know about workers. No worker can reach it.

use crate::Generation;
use crate::counters::Tally;
use crate::hang::Debt;
use crate::region::{Word, zeroed};
use crate::slot::GENERATION_BITS;

/// How many workers may be alive, or not yet proven to be gone, at once.
pub(crate) const WORKERS: u32 = 64;

/// Bits of a debt in its word. The generation stands above them.
const DEBT_BITS: u32 = u64::BITS - GENERATION_BITS;
const DEBT_MASK: u64 = (1 << DEBT_BITS) - 1;

/// The words between control and the callback.
#[derive(Debug)]
pub(crate) struct Desk {
    /// The attached generation, or zero.
    current: Word,
    /// The generations whose workers may still touch the region. Each has the
    /// place of its number, so the callback finds it with one look. Once it
    /// has left this place it never comes back.
    living: Box<[Word]>,
    /// What a generation owes, beside its number.
    debt: Word,
    pub(crate) tally: Tally,
}

impl Desk {
    pub(crate) fn new() -> Self {
        Self {
            current: Word::default(),
            living: zeroed(WORKERS as usize),
            debt: Word::default(),
            tally: Tally::default(),
        }
    }

    /// The generation that is attached at this moment.
    pub(crate) fn current(&self) -> Option<Generation> {
        generation(self.current.load())
    }

    /// Control attaches a generation in place of the one before, or none.
    pub(crate) fn attach(&self, generation: Option<Generation>) {
        self.current.store(generation.map_or(0, word));
    }

    /// Whether the worker of a generation is proven to be gone. Once this is
    /// so, it stays so.
    pub(crate) fn is_gone(&self, generation: Generation) -> bool {
        let place = self.place(generation);
        place.is_none_or(|place| place.load() != word(generation))
    }

    /// Control lets a new worker in, if the place of its number is free.
    pub(crate) fn admit(&self, generation: Generation) -> bool {
        let place = self.place(generation).filter(|place| place.load() == 0);
        place.is_some_and(|place| {
            place.store(word(generation));
            true
        })
    }

    /// Control has proof that the worker of a generation is gone.
    pub(crate) fn dismiss(&self, generation: Generation) {
        if let Some(place) = self.place(generation) {
            place.store(0);
        }
    }

    fn place(&self, generation: Generation) -> Option<&Word> {
        self.living.get((generation.get() % WORKERS) as usize)
    }

    /// The word of the attached generation, the one of the debt and the places
    /// of two generations.
    #[cfg(test)]
    pub(crate) fn cells(&self, numbers: [usize; 2]) -> [&Word; 4] {
        let [first, second] = numbers.map(|number| &self.living[number]);
        [&self.current, &self.debt, first, second]
    }

    /// The callback has accounted for a period.
    pub(crate) fn publish(&self, debt: Debt) {
        let generation = debt.generation.map_or(0, word);
        self.debt.store(generation << DEBT_BITS | debt.frames);
    }

    /// The attached generation and what it owes.
    pub(crate) fn owed(&self) -> Option<(Generation, u64)> {
        let current = self.current()?;
        let debt = self.debt.load();
        if generation(debt >> DEBT_BITS) == Some(current) {
            return Some((current, debt & DEBT_MASK));
        }
        // The last period was accounted to its predecessor.
        Some((current, 0))
    }
}

fn word(generation: Generation) -> u64 {
    u64::from(generation.get())
}

fn generation(word: u64) -> Option<Generation> {
    Generation::new(u32::try_from(word).ok()?)
}
