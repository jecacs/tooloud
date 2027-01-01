//! The handoff with every side on a thread of its own: in whatever order the
//! scheduler chooses, and where this placement ends.

mod rig;

use std::process::abort;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use librecompose_audio_handoff::{
    Callback, Capture, Captured, End, Epoch, Generation, Handoff, Layout, Mode, Output, Pace,
    PeriodReport, Report, Setup, SharedRegion, Silence, TakeId, Worker,
};

use rig::consumer::Reader;
use rig::counting::Counting;
use rig::device::{Device, Lengths};
use rig::effect::Habits;
use rig::signal::{INPUTS, OUTPUTS};
use rig::supervisor::{Direction, Studio};
use rig::that_may_abort;
use rig::threads::Threads;

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Everything fails now and then. The device is twenty times faster than a
/// real one, so that a run has many periods and stays short.
fn studio(mode: Mode, seed: u64) -> (Studio, Habits) {
    let setup = Setup {
        epoch: Epoch(seed),
        rate: 960_000,
        inputs: INPUTS,
        outputs: OUTPUTS,
        queue_frames: 4_096,
        slots: 2,
        slot_frames: 256,
        mode,
        lease: 9_600,
        hang_limit: 1_920,
    };
    let studio = Studio {
        setup,
        device: Device {
            seed,
            rate: setup.rate,
            lengths: Lengths::UpTo(280),
            periods: 5_000,
            slips: 100,
            later: mode == Mode::OnePeriodLater,
            noisy: false,
        },
        reader: Reader {
            seed,
            pauses: 100,
            longest_pause: 10_000,
        },
        direction: Direction {
            seed,
            one_take: false,
            forgets: 50,
            replaces: 100,
            kills: 0,
            kills_at: &[],
            stops_after: 0,
        },
    };
    let habits = Habits {
        seed,
        lags: 30,
        longest_lag: 4_000,
        spoils: 60,
        ends: 100,
        ..Habits::default()
    };
    (studio, habits)
}

fn run_in_free_order(mode: Mode) {
    for seed in 1..=2 {
        let (studio, habits) = studio(mode, seed);
        let layout = studio.setup.layout().expect("it is valid");
        let books = studio.run(Threads::new(layout, habits));
        println!("{mode:?}, seed {seed}\n{}\n", books.check());
    }
}

#[test]
fn in_the_same_period_everything_adds_up_in_any_order() {
    run_in_free_order(Mode::SamePeriod { budget_percent: 50 });
}

#[test]
fn one_period_later_everything_adds_up_in_any_order() {
    run_in_free_order(Mode::OnePeriodLater);
}

type Memory = Arc<SharedRegion>;

/// The clock stands still until the worker says that it has the period. Then
/// the deadline comes.
struct UntilTaken {
    clock: u64,
    taken: Receiver<()>,
}

impl Pace for UntilTaken {
    fn ticks_per_second(&self) -> u64 {
        48_000
    }

    fn now(&mut self) -> u64 {
        self.clock
    }

    fn offered(&mut self) {}

    fn wait(&mut self, deadline: u64) {
        self.taken.recv().expect("a worker takes the period");
        self.clock = deadline;
    }
}

/// An exchange of two slots for periods of 64 frames.
fn small_setup() -> Setup {
    Setup {
        epoch: Epoch(1),
        rate: 48_000,
        inputs: 1,
        outputs: 1,
        queue_frames: 4_096,
        slots: 2,
        slot_frames: 64,
        mode: Mode::SamePeriod { budget_percent: 50 },
        lease: 48_000,
        hang_limit: 9_600,
    }
}

fn present(callback: &mut Callback<Memory, UntilTaken>, period: u64) -> PeriodReport {
    let mut output = [1.0; 64];
    let report = callback.period(64 * period, 64, &[&[0.25; 64]], &mut [&mut output]);
    match report {
        Report::Period(period) => period,
        other => panic!("the call was a period: {other:?}"),
    }
}

/// Waits for a period, says once that it has it, and does whatever the effect
/// does.
fn take_one(
    region: Memory,
    layout: Layout,
    generation: Generation,
    has_it: Sender<()>,
    effect: impl FnOnce(&mut Worker<Memory>) -> bool,
) -> bool {
    let worker = Worker::open(region, layout, generation);
    let mut worker = worker.expect("the region is prepared");
    while worker.take().is_none() {
        thread::yield_now();
    }
    has_it.send(()).expect("the device waits for it");
    drop(has_it);
    effect(&mut worker)
}

#[test]
fn a_hung_thread_is_not_waited_for_and_keeps_its_slot_for_good() {
    let setup = small_setup();
    let layout = setup.layout().expect("it is valid");
    let region = Arc::new(SharedRegion::new(layout));
    let (has_it, taken) = channel();
    let pace = UntilTaken { clock: 0, taken };
    let prepared = setup.prepare(Arc::clone(&region), pace);
    let Handoff {
        mut callback,
        mut control,
        mut consumer,
    } = prepared.expect("it is valid");
    let (play, plays) = channel::<u64>();
    let (reports, reported) = channel();
    let device = thread::spawn(move || {
        for period in plays {
            let report = present(&mut callback, period);
            reports.send(report).expect("the test wants to know it");
        }
        callback
    });
    let sound = |period| {
        play.send(period).expect("the device runs");
        let report = reported.recv().expect("the device runs");
        assert_eq!(report.capture, Capture::Admitted);
        report.output
    };
    control.arm(TakeId(1), &[0]).expect("no take is there");

    // Two threads take a period and hang in the effect.
    let mut hung = Vec::new();
    let mut release = Vec::new();
    for period in 0..2 {
        let enlistment = control.enlist().expect("a generation is left");
        assert!(enlistment.claim_start(), "one thread per registration");
        let generation = enlistment.generation();
        let (let_go, hangs) = channel::<()>();
        let (region, has_it) = (Arc::clone(&region), has_it.clone());
        hung.push(thread::spawn(move || {
            take_one(region, layout, generation, has_it, |worker| {
                // Until nobody holds the other end any more.
                assert!(hangs.recv().is_err());
                worker.complete()
            })
        }));
        release.push(let_go);
        control.attach(&enlistment).expect("it is new");
        assert_eq!(sound(period), Output::Silent(Silence::Missed));
        assert_eq!(control.detach(), Some(generation));
    }

    // Nobody else will say so. A device that waited now would fail.
    drop(has_it);

    // A thread cannot be killed, so there is never a proof. No later worker
    // gets anything to do, however long it goes on.
    let third = control.enlist().expect("a generation is left");
    let mut worker = control.open_worker(&third).expect("it is prepared");
    control.attach(&third).expect("it is new");
    for period in 2..50 {
        assert_eq!(sound(period), Output::Silent(Silence::NoSlot));
        assert_eq!(worker.take(), None);
    }

    // The device stops, its endpoint comes back, and the take is whole. All
    // this while both threads hang.
    drop(play);
    let callback = device.join().expect("the device did its work");
    control.close(callback);
    let mut frames = 0;
    let mut ended = None;
    while let Some(captured) = consumer.read(usize::MAX) {
        match captured {
            Captured::Began(_) => {}
            Captured::Frames(piece) => frames += piece.count(),
            Captured::Gap { .. } => panic!("the take has a gap: {captured:?}"),
            Captured::Interrupted { at } => panic!("unexpected refusal at {at}"),
            Captured::Ended { at, reason } => ended = Some((at, reason)),
        }
    }
    assert_eq!(frames, 50 * 64);
    assert_eq!(ended, Some((50 * 64, End::DeviceStopped)));
    assert!(hung.iter().all(|thread| !thread.is_finished()));

    // They still have the memory, so nothing happens when they go on.
    drop(release);
    for thread in hung {
        assert!(thread.join().expect("it goes on"));
    }
}

/// Tells a process of this test that it is the one to crash.
const CRASHES: &str = "TOO_LOUD_HANDOFF_CRASHES";

/// Records three periods. In the third one the effect aborts.
fn record_until_the_effect_aborts() {
    let setup = small_setup();
    let layout = setup.layout().expect("it is valid");
    let region = Arc::new(SharedRegion::new(layout));
    let (has_it, taken) = channel();
    let pace = UntilTaken { clock: 0, taken };
    let prepared = setup.prepare(Arc::clone(&region), pace);
    let mut handoff = prepared.expect("it is valid");
    handoff.control.arm(TakeId(1), &[0]).expect("no take");
    for period in 0..2 {
        println!("{:?}", present(&mut handoff.callback, period).capture);
    }
    let enlistment = handoff.control.enlist().expect("one is left");
    assert!(enlistment.claim_start(), "one thread per registration");
    let generation = enlistment.generation();
    handoff.control.attach(&enlistment).expect("it is new");
    let effect = thread::spawn(move || {
        take_one(region, layout, generation, has_it, |_| abort());
    });
    println!("the effect crashes");
    present(&mut handoff.callback, 2);
    effect.join().expect("nobody comes back from there");
    println!("{:?}", handoff.consumer.read(usize::MAX));
}

#[test]
fn a_crash_of_the_effect_on_a_thread_takes_the_take_with_it() {
    if std::env::var_os(CRASHES).is_some() {
        record_until_the_effect_aborts();
        return;
    }
    let mut studio = that_may_abort(std::env::current_exe().expect("this test has a path"));
    let test = "a_crash_of_the_effect_on_a_thread_takes_the_take_with_it";
    studio.args(["--exact", test, "--nocapture"]);
    let ended = studio.env(CRASHES, "yes").output();
    let ended = ended.expect("a process can be started");
    let printed = String::from_utf8_lossy(&ended.stdout);
    assert!(!ended.status.success(), "{printed}");
    let last = "Admitted\nAdmitted\nthe effect crashes\n";
    assert!(printed.ends_with(last), "{printed}");
}
