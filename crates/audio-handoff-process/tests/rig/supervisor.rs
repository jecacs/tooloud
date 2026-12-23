//! The control side: it arms and renews takes, looks after the workers and
//! brings the whole studio to its end.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use librecompose_audio_handoff::{
    Control, Counters, Generation, Gone, Handoff, Polling, Region, Setup, Stop, TakeId,
};

use super::consumer::{Reader, TakeBook};
use super::device::{Book, Device};
use super::effect::Note;
use super::noise::Noise;
use super::signal::INPUTS;

/// Where workers live: on threads or in processes.
pub trait Placement {
    type Region: Region + Clone + Send + 'static;
    type Worker: Placed;

    /// The memory for the workers.
    fn region(&self) -> Self::Region;
    /// Starts a worker. It reports when it is ready.
    fn start(&mut self, generation: Generation) -> Self::Worker;
}

/// A worker that was started.
pub trait Placed {
    fn is_ready(&mut self) -> bool;
    /// Whether it is dead or has left.
    fn has_ended(&mut self) -> bool;
    /// Ends it, as far as that can be done from outside.
    fn end(&mut self);
    /// Waits for its end. Returns the proof of it, and what the worker wrote
    /// down.
    fn bury(self) -> (Gone, WorkerBook);
}

/// What a worker wrote down.
#[derive(Debug)]
pub struct WorkerBook {
    pub generation: Generation,
    /// Every period that it completed.
    pub notes: Vec<Note>,
    /// Whether it may have been ended after completing a period and before
    /// writing that down.
    pub may_lack_a_note: bool,
}

/// What the control side does beside keeping everything going.
#[derive(Clone, Copy, Debug)]
pub struct Direction {
    pub seed: u64,
    /// One take on every input goes on over the whole run. Otherwise takes
    /// start and stop at random, each on inputs of its own.
    pub one_take: bool,
    /// Once in so many looks it forgets the lease for a while. Zero stands for
    /// never.
    pub forgets: u64,
    /// Once in so many looks it replaces a worker that did nothing wrong.
    pub replaces: u64,
}

/// A take that control armed, and what control did with it.
#[derive(Clone, Debug)]
pub struct Armed {
    pub take: TakeId,
    pub inputs: Vec<usize>,
    /// Where the device was when the lease had been renewed for the last time.
    pub renewed_at: u64,
    /// What the stop did, if there was one.
    pub stopped: Option<Stop>,
}

/// Everything that is fixed before a run.
#[derive(Clone, Copy, Debug)]
pub struct Studio {
    pub setup: Setup,
    pub device: Device,
    pub reader: Reader,
    pub direction: Direction,
}

/// What everybody wrote down in a run.
pub struct Books {
    pub setup: Setup,
    pub device: Book,
    pub takes: Vec<TakeBook>,
    /// Every take that control armed.
    pub armed: Vec<Armed>,
    pub workers: Vec<WorkerBook>,
    pub counters: Counters,
    /// The workers that were replaced because they counted as hung.
    pub hung: u64,
}

impl Studio {
    /// Runs everything until the device has presented its periods.
    pub fn run<P: Placement>(&self, placement: P) -> Books {
        let prepared = self.setup.prepare(placement.region(), Polling::new());
        let Handoff {
            callback,
            control,
            consumer,
        } = prepared.expect("the setup is valid");
        let mut supervisor = Supervisor {
            control,
            placement,
            direction: self.direction,
            lease: self.setup.lease,
            noise: Noise::new(self.direction.seed),
            attached: None,
            coming: None,
            replaces: false,
            leaving: Vec::new(),
            workers: Vec::new(),
            armed: Vec::new(),
            forgets_until: 0,
            hung: 0,
        };
        supervisor.prepare();

        let over = Arc::new(AtomicBool::new(false));
        let reader = {
            let (reader, over) = (self.reader, Arc::clone(&over));
            thread::spawn(move || reader.run(consumer, &over))
        };
        let device = {
            let device = self.device;
            thread::spawn(move || device.run(callback))
        };
        while !device.is_finished() {
            supervisor.look_after_the_take();
            supervisor.look_after_the_workers();
            thread::sleep(Duration::from_micros(20));
        }

        let (callback, book) = device.join().expect("the device did its work");
        supervisor.control.close(callback);
        over.store(true, Ordering::SeqCst);
        let takes = reader.join().expect("the consumer did its work");
        supervisor.end_all();
        Books {
            setup: self.setup,
            device: book,
            takes,
            armed: supervisor.armed,
            workers: supervisor.workers,
            counters: supervisor.control.counters(),
            hung: supervisor.hung,
        }
    }
}

struct Supervisor<P: Placement> {
    control: Control<P::Region>,
    placement: P,
    direction: Direction,
    lease: u64,
    noise: Noise,
    attached: Option<(Generation, P::Worker)>,
    /// A worker that has not reported yet.
    coming: Option<(Generation, P::Worker)>,
    /// Whether the attached worker gets a successor although nothing is wrong.
    replaces: bool,
    /// Workers that are not attached any more. Some may still hold a slot.
    leaving: Vec<P::Worker>,
    workers: Vec<WorkerBook>,
    armed: Vec<Armed>,
    /// The frame until which nobody renews the lease.
    forgets_until: u64,
    hung: u64,
}

impl<P: Placement> Supervisor<P> {
    /// Before the first period a worker is attached and a take is armed.
    fn prepare(&mut self) {
        while self.attached.is_none() {
            self.look_after_the_workers();
        }
        self.arm((0..INPUTS).collect());
    }

    fn arm(&mut self, inputs: Vec<usize>) {
        let take = TakeId(1 + self.armed.len() as u128);
        // The take before may be going on, or nobody has released it yet.
        if self.control.arm(take, &inputs).is_ok() {
            self.armed.push(Armed {
                take,
                inputs,
                renewed_at: self.control.position(),
                stopped: None,
            });
        }
    }

    fn look_after_the_take(&mut self) {
        let position = self.control.position();
        if self.noise.once_in(self.direction.forgets) {
            self.forgets_until = position + 2 * self.lease;
        }
        // There may be no take at this moment.
        if position >= self.forgets_until
            && self.control.renew().is_ok()
            && let Some(armed) = self.armed.last_mut()
        {
            armed.renewed_at = self.control.position();
        }
        if self.direction.one_take {
            return;
        }
        if self.noise.once_in(20) {
            let mut inputs: Vec<usize> = (0..INPUTS).collect();
            for last in (1..INPUTS).rev() {
                inputs.swap(last, self.noise.below(last as u64 + 1) as usize);
            }
            inputs.truncate(1 + self.noise.below(INPUTS as u64) as usize);
            self.arm(inputs);
        }
        if self.noise.once_in(200)
            && let Ok(stop) = self.control.stop()
            && let Some(armed) = self.armed.last_mut()
        {
            armed.stopped = Some(stop);
        }
    }

    fn look_after_the_workers(&mut self) {
        if let Some((generation, worker)) = &mut self.attached {
            let is_hung = self.control.hung() == Some(*generation);
            if is_hung || worker.has_ended() {
                self.hung += u64::from(is_hung);
                self.control.detach();
                self.let_go();
            } else if self.noise.once_in(self.direction.replaces) {
                // The old one goes on until its successor is ready.
                self.replaces = true;
            }
        }
        self.bury_the_dead();
        if self.coming.is_none()
            && (self.attached.is_none() || self.replaces)
            && let Ok(generation) = self.control.enlist()
        {
            self.coming = Some((generation, self.placement.start(generation)));
        }
        if let Some((generation, mut worker)) = self.coming.take() {
            if worker.is_ready() {
                self.let_go();
                let attached = self.control.attach(generation);
                attached.expect("this generation is new");
                self.attached = Some((generation, worker));
                self.replaces = false;
            } else {
                // Nothing was offered to it, so nothing can have gone wrong.
                assert!(!worker.has_ended(), "{generation:?} never got ready");
                self.coming = Some((generation, worker));
            }
        }
    }

    /// The attached worker is not needed any more.
    fn let_go(&mut self) {
        if let Some((_, mut worker)) = self.attached.take() {
            worker.end();
            self.leaving.push(worker);
        }
    }

    /// Takes the slots back from those that are proven to be gone.
    fn bury_the_dead(&mut self) {
        let mut index = 0;
        while index < self.leaving.len() {
            if self.leaving[index].has_ended() {
                let worker = self.leaving.swap_remove(index);
                self.bury(worker);
            } else {
                index += 1;
            }
        }
    }

    fn bury(&mut self, worker: P::Worker) {
        let (gone, book) = worker.bury();
        assert!(self.control.reclaim(gone));
        self.workers.push(book);
    }

    /// The run is over. Every worker leaves, however long it still takes.
    fn end_all(&mut self) {
        self.let_go();
        self.leaving
            .extend(self.coming.take().map(|(_, worker)| worker));
        for mut worker in std::mem::take(&mut self.leaving) {
            worker.end();
            self.bury(worker);
        }
    }
}
