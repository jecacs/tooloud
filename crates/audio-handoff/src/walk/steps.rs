//! Takes a call apart into its steps.
//!
//! A step is one access to a word or a sample that two sides share, one look at
//! the clock or one wait. For the unit tests the atomic cells under [`Word`]
//! and [`Sample`] are the ones in [`atomic`]. They behave like the cells of the
//! standard library until a [`Side`] takes a call apart.
//!
//! To stop a call between two of its steps, it is run again from its start. The
//! steps that it has taken get the answers that they got before, and the next
//! step ends the run. What a side does next depends on nothing but its own
//! memory and these answers, so every run is worked out only once.
//!
//! [`Word`]: crate::Word
//! [`Sample`]: crate::Sample

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;
use std::sync::atomic::Ordering;

use crate::Pace;

/// The atomic cells of the unit tests.
pub(crate) mod atomic {
    use std::sync::atomic::{self, Ordering};

    use super::{Kind, ask};

    macro_rules! cell {
        ($name:ident, $value:ty) => {
            #[derive(Debug, Default)]
            #[repr(transparent)]
            pub(crate) struct $name(atomic::$name);

            impl $name {
                fn address(&self) -> usize {
                    std::ptr::from_ref(self).addr()
                }

                pub(crate) fn load(&self, order: Ordering) -> $value {
                    match ask(self.address(), order, Kind::Load) {
                        Some(found) => found as $value,
                        None => self.0.load(order),
                    }
                }

                pub(crate) fn store(&self, value: $value, order: Ordering) {
                    let kind = Kind::Store(u64::from(value));
                    if ask(self.address(), order, kind).is_none() {
                        self.0.store(value, order);
                    }
                }
            }
        };
    }

    cell!(AtomicU32, u32);
    cell!(AtomicU64, u64);

    impl AtomicU64 {
        pub(crate) fn compare_exchange(
            &self,
            from: u64,
            to: u64,
            order: Ordering,
            otherwise: Ordering,
        ) -> Result<u64, u64> {
            assert_eq!(order, otherwise);
            match ask(self.address(), order, Kind::Replace(from, to)) {
                Some(found) if found == from => Ok(found),
                Some(found) => Err(found),
                None => self.0.compare_exchange(from, to, order, otherwise),
            }
        }
    }
}

/// What an access does. Its answer is what stood in the cell before.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Kind {
    Load,
    Store(u64),
    /// Writes the second value if the first one stands there.
    Replace(u64, u64),
}

impl Kind {
    /// Does this to a cell, and returns what stood there before.
    pub(crate) fn access(self, cell: &mut u64) -> u64 {
        let found = *cell;
        match self {
            Self::Store(value) => *cell = value,
            Self::Replace(from, to) if from == found => *cell = to,
            Self::Load | Self::Replace(..) => {}
        }
        found
    }
}

/// A cell that two sides share.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Place {
    /// The wet path: the three words of a slot, its input and each of its
    /// outputs.
    Owner(usize),
    First(usize),
    Frames(usize),
    Input(usize),
    Output(usize, usize),
    /// The attached generation.
    Current,
    /// The place of a generation among the living.
    Living(usize),

    /// The dry path: the phase of the take and its number.
    Status,
    /// The two halves of its identity.
    Take(usize),
    /// How many inputs were selected, and each of them.
    Selected,
    Chosen(usize),
    /// Its first frame, the frame after its last one and why it ended.
    Start,
    End,
    Reason,
    Renewed,
    Position,
    Closed,
    /// The counts of the queue, and the frames in it.
    Written,
    Read,
    Number(usize),
    Sample(usize),

    /// A cell that has no part in this walk. It reads zero, and neither reading
    /// nor writing it is a step.
    Aside,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Step {
    Access(Place, Kind),
    /// The callback reads the clock.
    Clock,
    /// The callback waits for something new.
    Wait,
    /// The supervisor decides what to do. The answer is the decision.
    Choose,
}

/// The places of the cells by their addresses.
pub(crate) type Places = Rc<HashMap<usize, Place>>;

/// A call that is being taken apart.
struct Run {
    places: Places,
    answers: Vec<u64>,
    /// How many answers the call has asked for.
    asked: usize,
    /// The first step without an answer.
    open: Option<Step>,
    /// The last cell that was read, and what the call was told.
    watched: Option<(Place, u64)>,
}

thread_local! {
    static RUN: RefCell<Option<Run>> = const { RefCell::new(None) };
}

/// Ends a run at its first step without an answer.
struct Unanswered;

/// The answer to an access, or nothing if no call is being taken apart.
fn ask(address: usize, order: Ordering, kind: Kind) -> Option<u64> {
    let place = RUN.with_borrow(|run| {
        let place = run.as_ref()?.places.get(&address);
        Some(*place.expect("the walk knows every cell that two sides share"))
    })?;
    // A word hands something over. A sample is handed over by a word.
    let expected = match place {
        Place::Input(_) | Place::Output(..) | Place::Number(_) | Place::Sample(_) => {
            Ordering::Relaxed
        }
        _ => Ordering::SeqCst,
    };
    assert_eq!(order, expected, "{place:?}");
    if place == Place::Aside {
        return Some(0);
    }
    Some(answer(Step::Access(place, kind)))
}

/// The answer to a step of the call that is being taken apart.
pub(crate) fn answer(step: Step) -> u64 {
    let answer = RUN.with_borrow_mut(|run| {
        let run = run.as_mut().expect("a call is being taken apart");
        let answer = run.answers.get(run.asked).copied();
        run.asked += 1;
        match (answer, step) {
            (None, _) => run.open = Some(step),
            (Some(told), Step::Access(place, Kind::Load)) => run.watched = Some((place, told)),
            _ => {}
        }
        answer
    });
    answer.unwrap_or_else(|| resume_unwind(Box::new(Unanswered)))
}

/// The clock of the walk. It reads zero, and [`BUDGET`] once the deadline of
/// the period has passed.
#[derive(Clone)]
pub(crate) struct Clock;

pub(crate) const BUDGET: u64 = 50;

impl Pace for Clock {
    fn ticks_per_second(&self) -> u64 {
        2 * BUDGET
    }

    fn now(&mut self) -> u64 {
        answer(Step::Clock)
    }

    fn offered(&mut self) {}

    fn wait(&mut self, deadline: u64) {
        assert_eq!(deadline, BUDGET);
        answer(Step::Wait);
    }
}

/// One side: its code, its own memory between two calls, and every point at
/// which a call was stopped so far.
pub(crate) struct Side<S, K, O> {
    code: Box<dyn Fn(&mut S) -> O>,
    /// What tells one memory from another.
    key: fn(&S) -> K,
    places: Places,
    starts: Vec<S>,
    known: HashMap<K, u32>,
    points: Vec<Point<O>>,
}

/// A call before one of its steps.
pub(crate) struct Point<O> {
    start: usize,
    answers: Vec<u64>,
    pub(crate) step: Step,
    pub(crate) watched: Option<(Place, u64)>,
    /// The answers that the step got so far, each with the point after it. If
    /// it was the last step, what came of the call is there too.
    next: Vec<(u64, u32, Option<O>)>,
}

impl<O> Point<O> {
    /// Whether the call has not taken a step yet.
    pub(crate) fn is_first(&self) -> bool {
        self.answers.is_empty()
    }

    /// The answer to the first step of the call, if it has taken one.
    pub(crate) fn first_answer(&self) -> Option<u64> {
        self.answers.first().copied()
    }
}

impl<S: Clone, K: Eq + Hash, O: Copy> Side<S, K, O> {
    /// A side that makes one call after the other. It stands at point 0.
    pub(crate) fn new(
        places: &Places,
        start: S,
        key: fn(&S) -> K,
        code: impl Fn(&mut S) -> O + 'static,
    ) -> Self {
        let mut side = Self {
            code: Box::new(code),
            key,
            places: Rc::clone(places),
            starts: Vec::new(),
            known: HashMap::new(),
            points: Vec::new(),
        };
        assert_eq!(side.enter(start), 0);
        side
    }

    pub(crate) fn at(&self, point: u32) -> &Point<O> {
        &self.points[point as usize]
    }

    /// Where the side stands after its step got an answer. If this was the last
    /// step of a call, that is the first point of the next one, and what came
    /// of the call is there too.
    pub(crate) fn answer(&mut self, point: u32, answer: u64) -> (u32, Option<O>) {
        let before = &self.points[point as usize];
        for (known, next, outcome) in &before.next {
            if *known == answer {
                return (*next, *outcome);
            }
        }
        let mut answers = before.answers.clone();
        answers.push(answer);
        let (next, outcome) = match self.run(before.start, answers) {
            Ok((memory, outcome)) => (self.enter(memory), Some(outcome)),
            Err(point) => (point, None),
        };
        self.points[point as usize]
            .next
            .push((answer, next, outcome));
        (next, outcome)
    }

    /// The first point of a call that starts with this memory.
    fn enter(&mut self, memory: S) -> u32 {
        let key = (self.key)(&memory);
        if let Some(point) = self.known.get(&key) {
            return *point;
        }
        self.starts.push(memory);
        let Err(point) = self.run(self.starts.len() - 1, Vec::new()) else {
            panic!("every call takes a step");
        };
        self.known.insert(key, point);
        point
    }

    /// Runs a call. Returns what came of it, or the point of its first step
    /// without an answer.
    fn run(&mut self, start: usize, answers: Vec<u64>) -> Result<(S, O), u32> {
        let mut memory = self.starts[start].clone();
        RUN.set(Some(Run {
            places: Rc::clone(&self.places),
            answers,
            asked: 0,
            open: None,
            watched: None,
        }));
        let result = catch_unwind(AssertUnwindSafe(|| (self.code)(&mut memory)));
        let run = RUN.take().expect("it was set above");
        match result {
            Ok(outcome) => {
                assert_eq!(run.asked, run.answers.len());
                Ok((memory, outcome))
            }
            Err(payload) if payload.is::<Unanswered>() => {
                self.points.push(Point {
                    start,
                    answers: run.answers,
                    step: run.open.expect("a step was not answered"),
                    watched: run.watched,
                    next: Vec::new(),
                });
                Err(u32::try_from(self.points.len() - 1).expect("they are few"))
            }
            Err(payload) => resume_unwind(payload),
        }
    }
}
