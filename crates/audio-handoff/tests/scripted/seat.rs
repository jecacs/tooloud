//! Where the endpoint of a side lives: with the test, or on a thread of its
//! own. Either way it acts when the script says so, and one act ends before the
//! next one begins.

use std::panic::resume_unwind;
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};

/// Who has the endpoints of a run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Placement {
    /// The test has all of them.
    OneThread,
    /// Each one has a thread: the device, every worker, the consumer and
    /// control.
    Threads,
}

/// An endpoint in its place.
pub enum Seat<T> {
    Here(T),
    Thread {
        acts: Sender<Act<T>>,
        /// Returns the endpoint once nobody can ask it for an act any more.
        thread: JoinHandle<T>,
    },
}

type Act<T> = Box<dyn FnOnce(&mut T) + Send>;

impl<T: Send + 'static> Seat<T> {
    pub fn new(placement: Placement, name: &str, mut endpoint: T) -> Self {
        if placement == Placement::OneThread {
            return Self::Here(endpoint);
        }
        let (acts, asked) = channel::<Act<T>>();
        let thread = thread::Builder::new().name(name.to_owned());
        let thread = thread.spawn(move || {
            for act in asked {
                act(&mut endpoint);
            }
            endpoint
        });
        Self::Thread {
            acts,
            thread: thread.expect("a thread can be started"),
        }
    }

    /// Lets the endpoint act in its place, and waits until it has.
    pub fn act<A: Send + 'static>(&mut self, act: impl FnOnce(&mut T) -> A + Send + 'static) -> A {
        match self {
            Self::Here(endpoint) => act(endpoint),
            Self::Thread { acts, .. } => {
                let (answer, answered) = channel();
                let act = move |endpoint: &mut T| {
                    let done = act(endpoint);
                    answer.send(done).expect("the script waits for the answer");
                };
                acts.send(Box::new(act)).expect("the thread is alive");
                answered.recv().expect("the act came to its end")
            }
        }
    }

    /// Lets the thread die in the middle of what it is doing. An endpoint that
    /// has none just never acts again.
    pub fn die(&self) {
        if let Self::Thread { acts, .. } = self {
            let act = |_: &mut T| resume_unwind(Box::new("the effect failed"));
            acts.send(Box::new(act)).expect("the thread is alive");
        }
    }

    /// Takes the endpoint out of its place.
    pub fn leave(self) -> T {
        match self {
            Self::Here(endpoint) => endpoint,
            Self::Thread { acts, thread } => {
                drop(acts);
                thread.join().expect("no act failed")
            }
        }
    }

    /// The endpoint itself, which the test must have.
    pub fn here(&mut self) -> &mut T {
        match self {
            Self::Here(endpoint) => endpoint,
            Self::Thread { .. } => panic!("the endpoint is on another thread"),
        }
    }
}
