//! Walks through every order in which the steps of several sides can fall.
//!
//! The sides run the code that ships, which [`steps`] takes apart. The memory
//! between them is a part of the state. Beside it the state keeps what really
//! happened, whatever the memory says. A [`World`] tells what can happen next
//! and checks its rules against that truth. There are two: the wet path in
//! `exchange::walk` and the dry path in `capture::walk`.
//!
//! A walk knows orders of whole steps. It says nothing about a processor that
//! lets another core see two steps in a different order.

use std::collections::HashSet;
use std::fmt::Debug;
use std::hash::{BuildHasherDefault, Hasher};

pub(crate) mod steps;

/// A broken rule and how it shows.
pub(crate) type Broken = String;

/// Some sides that take steps, and the rules that hold in every order.
pub(crate) trait World {
    /// Everything at one moment.
    type State: Copy;
    type Move: Copy + Debug;

    /// Everything that can happen next.
    fn moves(&self, state: &Self::State) -> Moves<Self::Move>;

    /// The state after one of the moves, or the rule that the move breaks.
    fn after(&mut self, state: &Self::State, next: Self::Move) -> Result<Self::State, Broken>;

    /// Checks what has to hold in a state that was not met before.
    fn check(&mut self, _state: &Self::State) -> Result<(), Broken> {
        Ok(())
    }

    /// A number that stands for a state, made by [`mix`] from all of it.
    fn fingerprint(state: &Self::State) -> u128;
}

/// Walks through every state that can be reached, and panics at the first one
/// that breaks a rule. Returns how many states there are and how many moves
/// lead from one to another.
pub(crate) fn walk<W: World>(world: &mut W, start: W::State) -> (usize, u64) {
    let mut known: HashSet<u128, BuildHasherDefault<AsItIs>> = HashSet::default();
    known.insert(W::fingerprint(&start));
    let mut steps = 0;
    // The way to the present state, each with the moves that are left there.
    let mut way = vec![(start, world.moves(&start), None)];
    while let Some((state, moves, _)) = way.last_mut() {
        let Some(next) = moves.pop() else {
            way.pop();
            continue;
        };
        steps += 1;
        let arrived = world.after(state, next).and_then(|state| {
            let is_new = known.insert(W::fingerprint(&state));
            if is_new {
                world.check(&state)?;
            }
            Ok(is_new.then_some(state))
        });
        match arrived {
            Ok(Some(state)) => way.push((state, world.moves(&state), Some(next))),
            Ok(None) => {}
            Err(broken) => {
                let before = way.iter().filter_map(|(_, _, step)| *step);
                let way: Vec<W::Move> = before.chain([next]).collect();
                panic!("{broken}\nafter {way:?}");
            }
        }
    }
    (known.len(), steps)
}

/// Mixes the words of a state into one number. Two states with the same number
/// would hide one of them from the walk. Among a hundred million states the
/// chance of that is about one in 10²².
pub(crate) fn mix(words: impl IntoIterator<Item = u64>) -> u128 {
    let mut mixed: u128 = 0x6C62_272E_07BB_0142_62B8_2175_6295_C58D;
    for word in words {
        mixed ^= u128::from(word);
        mixed = mixed.wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835);
        mixed ^= mixed >> 71;
    }
    mixed
}

/// Two halves of a word.
pub(crate) fn pair(high: u32, low: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low)
}

/// Takes a fingerprint as it is, because it is mixed already.
#[derive(Default)]
struct AsItIs(u64);

impl Hasher for AsItIs {
    fn write(&mut self, _bytes: &[u8]) {
        unreachable!("a fingerprint is one number");
    }

    fn write_u128(&mut self, fingerprint: u128) {
        self.0 = fingerprint as u64;
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// What can happen next, without memory of its own to allocate.
#[derive(Clone, Copy)]
pub(crate) struct Moves<M> {
    moves: [Option<M>; 8],
    count: usize,
}

impl<M: Copy> Moves<M> {
    pub(crate) fn none() -> Self {
        Self {
            moves: [None; 8],
            count: 0,
        }
    }

    pub(crate) fn push(&mut self, next: M) {
        self.moves[self.count] = Some(next);
        self.count += 1;
    }

    fn pop(&mut self) -> Option<M> {
        self.count = self.count.checked_sub(1)?;
        self.moves[self.count]
    }
}
