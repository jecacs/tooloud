//! Workers on threads of this process.

use std::panic::resume_unwind;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread::{self, JoinHandle};

use librecompose_audio_handoff::{Generation, Given, Gone, Layout, SharedRegion, Worker};

use super::effect::{Effect, Habits, Note};
use super::supervisor::{Placed, Placement, WorkerBook};

/// Starts each worker on a thread.
pub struct Threads {
    layout: Layout,
    region: Arc<SharedRegion>,
    habits: Habits,
}

impl Threads {
    pub fn new(layout: Layout, habits: Habits) -> Self {
        Self {
            layout,
            region: Arc::new(SharedRegion::new(layout)),
            habits,
        }
    }
}

impl Placement for Threads {
    type Region = Arc<SharedRegion>;
    type Worker = OnThread;

    fn region(&self) -> Self::Region {
        Arc::clone(&self.region)
    }

    fn start(&mut self, generation: Generation, position: u64) -> OnThread {
        let is_ready = Arc::new(AtomicBool::new(false));
        let leaves = Arc::new(AtomicBool::new(false));
        let (notes, kept) = channel();
        let thread = {
            let (region, layout) = (self.region(), self.layout);
            let mut habits = self.habits.from(position);
            let (is_ready, leaves) = (Arc::clone(&is_ready), Arc::clone(&leaves));
            thread::spawn(move || {
                let worker = Worker::open(region, layout, generation);
                let mut worker = worker.expect("the region is the prepared one");
                let mut effect = Effect::new(generation, layout.slot_frames(), habits.load);
                is_ready.store(true, Ordering::SeqCst);
                while !leaves.load(Ordering::SeqCst) {
                    let fate = |given: &Given| habits.fate(generation, given);
                    // The thread dies as it stands, without a word.
                    let end = |fate| resume_unwind(Box::new(fate));
                    match effect.step(&mut worker, fate, end) {
                        Some(note) => notes.send(note).expect("the notes are kept"),
                        None => thread::yield_now(),
                    }
                }
            })
        };
        OnThread {
            generation,
            is_ready,
            leaves,
            notes: kept,
            thread,
        }
    }
}

/// A worker on a thread.
pub struct OnThread {
    generation: Generation,
    is_ready: Arc<AtomicBool>,
    leaves: Arc<AtomicBool>,
    notes: Receiver<Note>,
    thread: JoinHandle<()>,
}

impl Placed for OnThread {
    fn is_ready(&mut self) -> bool {
        self.is_ready.load(Ordering::SeqCst)
    }

    fn has_ended(&mut self) -> bool {
        self.thread.is_finished()
    }

    /// A thread cannot be ended from outside. It can only be asked to leave
    /// between two periods.
    fn end(&mut self) {
        self.leaves.store(true, Ordering::SeqCst);
    }

    fn bury(self) -> (Gone, WorkerBook) {
        let (gone, _) = Gone::joined(self.generation, self.thread);
        let book = WorkerBook {
            generation: self.generation,
            notes: self.notes.try_iter().collect(),
            may_lack_a_note: false,
        };
        (gone, book)
    }
}
