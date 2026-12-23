//! What R1 says about memory, in every outcome: neither the callback nor a
//! worker that holds a period allocates or frees anything.
//!
//! One thread plays every side here, so the order is fixed. Workers and control
//! act while the callback waits, or after it has returned if it never waits.

mod rig;

use std::cell::{RefCell, RefMut};
use std::collections::HashSet;
use std::fmt::Debug;
use std::hint::black_box;
use std::rc::Rc;
use std::sync::Arc;

use librecompose_audio_handoff::{
    Callback, Capture, Captured, Consumer, Control, End, Epoch, Fault, Gone, Handoff, Mode, Output,
    Pace, PeriodReport, Report, Setup, SetupError, SharedRegion, Silence, TakeId, Worker,
};

use rig::counting::{Counting, allocations};

#[global_allocator]
static ALLOCATOR: Counting = Counting;

type Memory = Arc<SharedRegion>;

const SAME_PERIOD: Mode = Mode::SamePeriod { budget_percent: 50 };

/// The frames of a slot, and of most periods.
const FRAMES: usize = 64;

/// A device of six inputs and two outputs, and a queue for ten periods.
fn setup(mode: Mode) -> Setup {
    Setup {
        epoch: Epoch(1),
        rate: 48_000,
        inputs: 6,
        outputs: 2,
        queue_frames: 10 * FRAMES,
        slots: 2,
        slot_frames: FRAMES,
        mode,
        lease: 3_000,
        hang_limit: 9_600,
    }
}

/// Lets somebody act, and fails if that allocated or freed anything.
fn without_allocating<A>(what: impl Debug, act: impl FnOnce() -> A) -> A {
    let before = allocations();
    let result = act();
    assert_eq!(allocations() - before, 0, "{what:?}");
    result
}

#[test]
fn the_allocator_counts_every_way_to_use_memory() {
    let before = allocations();
    let mut numbers = black_box(vec![0_u8; 10]);
    numbers.reserve_exact(1_000);
    drop(black_box(numbers));
    drop(black_box(Box::new(7)));
    // Zeroed, grown, freed, allocated, freed.
    assert_eq!(allocations() - before, 5);
}

/// Everybody who can act while the callback waits.
struct Cast {
    clock: u64,
    /// What they do next.
    act: Option<Act>,
    control: Control<Memory>,
    /// The workers that are not known to be gone, the attached one last.
    workers: Vec<Worker<Memory>>,
    block: [f32; FRAMES],
}

/// A function and no closure, because dropping a boxed closure frees memory.
type Act = fn(&mut Cast);

impl Cast {
    fn take(&mut self) {
        let worker = self.workers.last_mut().expect("a worker is there");
        assert!(worker.take().is_some(), "a period is offered");
    }

    /// Gives back a block with these samples, the last one apart.
    fn complete(&mut self, last: f32) {
        let worker = self.workers.last_mut().expect("a worker is there");
        for output in 0..2 {
            worker.input(output, &mut self.block);
            self.block[FRAMES - 1] = last;
            worker.output(output, &self.block);
        }
        assert!(worker.complete());
    }

    fn work(&mut self) {
        self.take();
        self.complete(0.5);
    }
}

/// The clock stands still while anybody has something to do. Then the deadline
/// comes.
#[derive(Clone)]
struct Cue(Rc<RefCell<Option<Cast>>>);

impl Cue {
    fn cast(&self) -> RefMut<'_, Cast> {
        RefMut::map(self.0.borrow_mut(), |cast| {
            cast.as_mut().expect("everybody is here")
        })
    }
}

impl Pace for Cue {
    fn ticks_per_second(&self) -> u64 {
        48_000
    }

    fn now(&mut self) -> u64 {
        self.cast().clock
    }

    fn offered(&mut self) {}

    fn wait(&mut self, deadline: u64) {
        let mut cast = self.cast();
        match cast.act.take() {
            Some(act) => act(&mut cast),
            None => cast.clock = deadline,
        }
    }
}

struct Studio {
    setup: Setup,
    region: Memory,
    callback: Callback<Memory, Cue>,
    cue: Cue,
    consumer: Consumer,
    takes: u128,
    /// The frame that the device presents next.
    next: u64,
    periods: Vec<PeriodReport>,
    ends: Vec<End>,
}

impl Studio {
    fn new(mode: Mode) -> Self {
        let setup = setup(mode);
        let layout = setup.layout().expect("it is valid");
        let region = Arc::new(SharedRegion::new(layout));
        let cue = Cue(Rc::default());
        let prepared = setup.prepare(Arc::clone(&region), cue.clone());
        let Handoff {
            callback,
            control,
            consumer,
        } = prepared.expect("it is valid");
        *cue.0.borrow_mut() = Some(Cast {
            clock: 0,
            act: None,
            control,
            workers: Vec::new(),
            block: [0.0; FRAMES],
        });
        Self {
            setup,
            region,
            callback,
            cue,
            consumer,
            takes: 0,
            next: 0,
            periods: Vec::new(),
            ends: Vec::new(),
        }
    }

    fn attach(&mut self) {
        let layout = self.setup.layout().expect("it is valid");
        let mut cast = self.cue.cast();
        let generation = cast.control.enlist().expect("a generation is left");
        let worker = Worker::open(Arc::clone(&self.region), layout, generation);
        cast.workers.push(worker.expect("the region is prepared"));
        cast.control.attach(generation).expect("it is new");
    }

    fn arm(&mut self, inputs: &[usize]) {
        self.takes += 1;
        let armed = self.cue.cast().control.arm(TakeId(self.takes), inputs);
        armed.expect("no take is in the way");
    }

    /// The device presents a period, and somebody acts in it or after it.
    fn period(&mut self, frames: usize, act: Act) {
        let input = [[0.25; 2 * FRAMES]; 6];
        let input = input.each_ref().map(|channel| &channel[..frames]);
        let mut output = [[f32::NAN; 2 * FRAMES]; 2];
        let [left, right] = output.each_mut().map(|channel| &mut channel[..frames]);
        self.cue.cast().act = Some(act);
        let what = (self.setup.mode, self.periods.len());
        let report = without_allocating(what, || {
            let first = self.next;
            self.callback
                .period(first, frames, &input, &mut [left, right])
        });
        let mut cast = self.cue.cast();
        if let Some(act) = cast.act.take() {
            without_allocating(what, || act(&mut cast));
        }
        let Report::Period(period) = report else {
            panic!("the call was a period: {report:?}");
        };
        self.periods.push(period);
        self.next += frames as u64;
    }

    /// A call that is no period.
    fn call(&mut self, first: u64, frames: usize, channels: usize) -> Report {
        let input = [[0.25; FRAMES]; 6];
        let input = input.each_ref().map(|channel| &channel[..frames]);
        let mut output = [[f32::NAN; FRAMES]; 2];
        let [left, right] = output.each_mut().map(|channel| &mut channel[..frames]);
        without_allocating("no period", || {
            self.callback
                .period(first, frames, &input[..channels], &mut [left, right])
        })
    }

    /// Reads what there is, and releases a take that has ended.
    fn read(&mut self) {
        while let Some(captured) = self.consumer.read(usize::MAX) {
            if let Captured::Ended { reason, .. } = captured {
                self.ends.push(reason);
                assert!(self.consumer.release());
            }
        }
    }
}

/// Runs through everything that the callback can meet. Where the result plays
/// one period later, most periods report what became of the one before.
fn meet_everything(mode: Mode) {
    let mut studio = Studio::new(mode);
    let idle: Act = |_| {};

    // Nobody is attached, and no take is armed.
    studio.period(FRAMES, idle);
    studio.attach();
    studio.arm(&[4, 1]);
    studio.period(FRAMES, Cast::work);
    // The result is there when the deadline comes.
    studio.period(FRAMES, |cast| {
        cast.work();
        cast.clock += 1_000;
    });
    // Nobody takes the period.
    studio.period(FRAMES, idle);
    // The worker has it at the deadline and returns it in the next period.
    studio.period(FRAMES, Cast::take);
    studio.period(FRAMES, |cast| cast.complete(0.5));
    // It returns it before the next period.
    studio.period(FRAMES, Cast::take);
    studio.cue.cast().complete(0.5);
    studio.period(FRAMES, Cast::work);
    studio.period(FRAMES, |cast| {
        cast.take();
        cast.complete(f32::NAN);
    });
    studio.period(FRAMES, Cast::work);
    studio.period(FRAMES / 2, Cast::work);
    studio.period(FRAMES, Cast::work);
    studio.period(FRAMES + 1, idle);
    studio.period(FRAMES, Cast::work);
    // The worker is detached before its block is accepted.
    studio.period(FRAMES, |cast| {
        cast.work();
        cast.control.detach();
    });
    studio.period(FRAMES, idle);

    // Two workers that never return have every slot, until there is proof.
    for _ in 0..2 {
        studio.attach();
        studio.period(FRAMES, Cast::take);
    }
    studio.attach();
    studio.period(FRAMES, idle);
    studio.period(FRAMES, idle);
    {
        let mut cast = studio.cue.cast();
        for worker in std::mem::take(&mut cast.workers) {
            assert!(cast.control.reclaim(Gone::returned(worker)));
        }
    }
    studio.attach();
    studio.period(FRAMES, Cast::work);

    // Nobody has read anything yet. The take goes on when there is room.
    studio.read();
    studio.period(FRAMES, Cast::work);
    // The device loses frames, and its adapter makes three mistakes.
    studio.next += 100;
    studio.period(FRAMES, Cast::work);
    let next = studio.next;
    assert_eq!(studio.call(next, 0, 6), Report::Empty);
    let refused = [(next, 5, Fault::Buffers), (0, 6, Fault::Position)];
    for (first, channels, fault) in refused {
        let report = studio.call(first, FRAMES, channels);
        assert_eq!(report, Report::Refused(fault));
    }
    // Nobody renews the lease, and nobody reads. The end needs no room.
    while studio.periods.last().map(|period| period.capture) != Some(Capture::NoTake) {
        studio.period(FRAMES, Cast::work);
    }
    studio.read();
    // The next take is stopped, and the last one ends with the device.
    studio.arm(&[0]);
    studio.period(FRAMES, Cast::work);
    let stopped = studio.cue.cast().control.stop();
    stopped.expect("the take is going on");
    studio.period(FRAMES, Cast::work);
    studio.read();
    studio.arm(&[0, 1, 2, 3, 4, 5]);
    studio.period(FRAMES, Cast::work);

    check_that_everything_was_met(studio);
}

fn check_that_everything_was_met(mut studio: Studio) {
    let counters = studio.cue.cast().control.counters();
    let mut expected = HashSet::from([
        Silence::NoWorker,
        Silence::TooLong,
        Silence::NoSlot,
        Silence::Missed,
        Silence::NotFinite,
    ]);
    if studio.setup.mode == Mode::OnePeriodLater {
        expected.extend([Silence::Priming, Silence::OtherLength]);
    }
    let silences = studio
        .periods
        .iter()
        .filter_map(|period| match period.output {
            Output::Silent(silence) => Some(silence),
            Output::Played { .. } => None,
        });
    assert_eq!(silences.collect::<HashSet<_>>(), expected);
    for capture in [Capture::NoTake, Capture::Admitted, Capture::Full] {
        let mut periods = studio.periods.iter();
        assert!(periods.any(|period| period.capture == capture));
    }
    for count in [
        counters.played,
        counters.late,
        counters.stale,
        counters.withdrawn,
    ] {
        assert!(count > 0, "{counters:?}");
    }
    assert_eq!(counters.reclaimed, 2);
    assert_eq!(counters.lost_frames, 100);
    assert_eq!((counters.empty, counters.refused), (1, 2));

    // The endpoint goes back to control, which frees it.
    studio.cue.cast().control.close(studio.callback);
    let mut ended = None;
    while let Some(captured) = studio.consumer.read(usize::MAX) {
        if let Captured::Ended { reason, .. } = captured {
            ended = Some(reason);
        }
    }
    studio.ends.extend(ended);
    let ends = [End::LeaseRanOut, End::Stopped, End::DeviceStopped];
    assert_eq!(studio.ends, ends);
}

#[test]
fn in_the_same_period_no_outcome_allocates() {
    meet_everything(SAME_PERIOD);
}

#[test]
fn one_period_later_no_outcome_allocates() {
    meet_everything(Mode::OnePeriodLater);
}

#[test]
fn a_refused_preparation_allocates_nothing() {
    let valid = setup(SAME_PERIOD);
    let budget = |budget_percent| Mode::SamePeriod { budget_percent };
    #[rustfmt::skip]
    let refused = [
        (SetupError::Rate, Setup { rate: 0, ..valid }),
        (SetupError::Channels, Setup { inputs: 0, ..valid }),
        (SetupError::Channels, Setup { outputs: 0, ..valid }),
        (SetupError::Queue, Setup { queue_frames: 0, ..valid }),
        (SetupError::Slot, Setup { slot_frames: 0, ..valid }),
        (SetupError::Slots, Setup { slots: 1, ..valid }),
        (SetupError::Slots, Setup { slots: 65, ..valid }),
        (SetupError::Budget, Setup { mode: budget(0), ..valid }),
        (SetupError::Budget, Setup { mode: budget(100), ..valid }),
        (SetupError::Lease, Setup { lease: 0, ..valid }),
        (SetupError::HangLimit, Setup { hang_limit: 64, ..valid }),
        (SetupError::TooLarge, Setup { inputs: usize::MAX, ..valid }),
        (SetupError::TooLarge, Setup { queue_frames: 1 << 40, ..valid }),
        (SetupError::TooLarge, Setup { slot_frames: usize::MAX, ..valid }),
        (SetupError::Region, Setup { slots: 3, ..valid }),
    ];
    let layout = valid.layout().expect("it is valid");
    let region = Arc::new(SharedRegion::new(layout));
    for (error, setup) in refused {
        let region = Arc::clone(&region);
        let cue = Cue(Rc::default());
        let prepared = without_allocating(error, || setup.prepare(region, cue.clone()));
        assert_eq!(prepared.err(), Some(error));
    }
}
