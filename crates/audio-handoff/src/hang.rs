//! When a worker counts as hung (W7).

use crate::Generation;

/// The most frames that a generation can owe. They share a word with its
/// number.
pub(crate) const MOST_OWED: u64 = (1 << 40) - 1;

/// What a generation owes: the length of the periods that it left without a
/// result since its last one.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(crate) struct Debt {
    pub(crate) generation: Option<Generation>,
    pub(crate) frames: u64,
}

/// What one period says about the generation that was attached in it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Share {
    pub(crate) generation: Option<Generation>,
    /// The callback found a result of the generation, in time or late.
    pub(crate) answered: bool,
    /// When the callback returns, the offer of this period to the generation is
    /// without a result, or the generation holds a slot.
    pub(crate) waiting: bool,
    /// The length of the period, at most that of a slot.
    pub(crate) frames: u64,
}

/// The whole rule: what the attached generation owes after a period.
///
/// A result settles everything that was owed, and a new generation starts with
/// nothing. A period in which the generation was offered nothing and held
/// nothing adds nothing. A generation hangs once it owes the prepared limit.
pub(crate) fn owed_after(before: Debt, period: Share) -> Debt {
    let settled = period.answered || period.generation != before.generation;
    let owed = if settled { 0 } else { before.frames };
    let more = if period.waiting { period.frames } else { 0 };
    Debt {
        generation: period.generation,
        frames: owed.saturating_add(more).min(MOST_OWED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the generation with a number owes. Nobody has the number 0.
    fn debt(number: u32, frames: u64) -> Debt {
        Debt {
            generation: Generation::new(number),
            frames,
        }
    }

    /// A period of 256 frames while a generation was attached.
    fn period(number: u32, answered: bool, waiting: bool) -> Share {
        Share {
            generation: Generation::new(number),
            answered,
            waiting,
            frames: 256,
        }
    }

    #[test]
    fn a_result_settles_everything_and_waiting_adds_the_period() {
        // Whether a result was found, whether the worker still has something
        // to answer, and what it owes then if it owed 512 before.
        let cases = [
            (false, false, 512),
            (false, true, 768),
            (true, false, 0),
            (true, true, 256),
        ];
        for (answered, waiting, owed) in cases {
            let after = owed_after(debt(1, 512), period(1, answered, waiting));
            assert_eq!(after, debt(1, owed), "{answered}, {waiting}");
        }
    }

    #[test]
    fn nothing_is_owed_for_a_predecessor() {
        let before = debt(1, 9_999);
        assert_eq!(owed_after(before, period(2, false, true)), debt(2, 256));
        assert_eq!(owed_after(before, period(2, false, false)), debt(2, 0));
        assert_eq!(owed_after(before, period(0, false, false)), debt(0, 0));
        // It counts from the first period of a generation, not from the
        // first one that anybody missed.
        assert_eq!(owed_after(debt(0, 0), period(1, false, true)), debt(1, 256));
    }

    #[test]
    fn a_debt_grows_no_further_than_its_word() {
        for before in [MOST_OWED - 1, MOST_OWED] {
            let after = owed_after(debt(1, before), period(1, false, true));
            assert_eq!(after, debt(1, MOST_OWED));
        }
    }
}
