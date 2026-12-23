//! Lets thousands of workers die at random moments and compares everybody's
//! books at the end.
//!
//! ```sh
//! cargo run --release -p librecompose-audio-handoff-process --example long_run -- 1300 1
//! ```
//!
//! The first number gives the minimum number of faults among attached workers
//! in each of the eight runs, and the second is the seed. The runs, four lengths
//! of a period in both modes, go on side by side and faster than a real device:
//! a period lasts 150 microseconds. Workers are killed out of nowhere, and at
//! seeded periods they exit halfway through a block, hang, lag or return a NaN.
//! After the quota, the supervisor stops injecting faults and waits for
//! replacement playback within the run's period limit.

#[path = "../tests/rig/mod.rs"]
mod rig;

use std::thread;

use librecompose_audio_handoff::{Epoch, Mode, Setup};

use rig::check::Tally;
use rig::consumer::Reader;
use rig::counting::Counting;
use rig::device::{Device, Lengths};
use rig::effect::Habits;
use rig::processes::{Processes, work_if_asked};
use rig::signal::{INPUTS, OUTPUTS};
use rig::supervisor::{Direction, Studio};

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The periods that last a second.
const PERIODS_PER_SECOND: usize = 6_667;

const MODES: [Mode; 2] = [
    Mode::SamePeriod { budget_percent: 50 },
    Mode::OnePeriodLater,
];

struct Evidence {
    tally: Tally,
    faults: usize,
    played_before_end_observed: usize,
    checked_held_slots: usize,
}

fn main() {
    work_if_asked();
    let mut arguments = std::env::args().skip(1);
    let mut number = |or: u64| {
        arguments
            .next()
            .map_or(or, |text| text.parse().expect("a number"))
    };
    let (deaths, seed) = (number(1_300) as usize, number(1));

    let mut total = 0;
    thread::scope(|scope| {
        let mut runs = Vec::new();
        for mode in MODES {
            for frames in [64, 128, 256, 1_024] {
                let run = move || run(mode, frames, deaths, seed);
                runs.push((mode, frames, scope.spawn(run)));
            }
        }
        for (mode, frames, run) in runs {
            let evidence = run.join().expect("the books agree");
            let Evidence {
                tally,
                faults,
                played_before_end_observed,
                checked_held_slots,
            } = evidence;
            println!("{mode:?}, periods of {frames} frames\n{tally}");
            println!(
                "  All {faults} faults followed by playback from a newer generation \
                 ({played_before_end_observed} before the worker's line was observed closed)"
            );
            println!(
                "  {checked_held_slots} held slots checked from observed line closure until \
                 immediately before reap, excluding shutdown\n"
            );
            total += faults;
        }
    });
    println!(
        "{total} attached workers died after faults. Every take is whole, and all books agree."
    );
}

fn run(mode: Mode, frames: usize, deaths: usize, seed: u64) -> Evidence {
    let rate = (frames * PERIODS_PER_SECOND) as u32;
    let setup = Setup {
        epoch: Epoch(seed),
        rate,
        inputs: INPUTS,
        outputs: OUTPUTS,
        queue_frames: 1 << 20,
        slots: 2,
        slot_frames: frames,
        mode,
        lease: 2 * u64::from(rate),
        hang_limit: 20 * frames as u64,
    };
    let studio = Studio {
        setup,
        device: Device {
            seed,
            rate,
            lengths: Lengths::Always(frames),
            // More than it takes, however slow the machine is.
            periods: 1_000 * deaths,
            slips: 0,
            later: mode == Mode::OnePeriodLater,
            noisy: false,
        },
        reader: Reader::default(),
        direction: Direction {
            seed,
            one_take: true,
            replaces: 100,
            kills: 40,
            stops_after: deaths,
            ..Direction::default()
        },
    };
    let habits = Habits {
        seed,
        lags: 3,
        longest_lag: 200,
        spoils: 100,
        ends: 200,
        hangs: 300,
        ..Habits::default()
    };
    let layout = setup.layout().expect("it is valid");
    let program = std::env::current_exe().expect("this program has a path");
    let books = studio.run(Processes::new(program, layout, habits));
    let tally = books.check();

    let presented: u64 = books
        .device
        .periods
        .iter()
        .map(|period| period.frames as u64)
        .sum();
    let [take] = &books.takes[..] else {
        panic!("there is one take: {:?}", books.takes);
    };
    assert_eq!((take.delivered, take.gaps.len()), (presented, 0));
    let faults: usize = tally.deaths.iter().sum();
    assert!(
        faults >= deaths,
        "{mode:?}, {frames} frames: only {faults} deaths"
    );

    let recoveries = books.process_recoveries();
    for recovery in &recoveries {
        assert!(
            recovery.first_played.is_some(),
            "{mode:?}, {frames} frames: no later generation played after worker {} faulted",
            recovery.death.generation.get()
        );
    }
    let played_after_end_observed = recoveries
        .iter()
        .filter(|recovery| recovery.elapsed_since_observed_end().is_some())
        .count();
    assert!(
        played_after_end_observed > 0,
        "{mode:?}, {frames} frames: no replacement played after its predecessor's end was observed"
    );

    let checked_held_slots: usize = books.workers[..books.reaped_before_shutdown]
        .iter()
        .map(|worker| {
            worker
                .process_end
                .expect("the process was reaped")
                .checked_held_slots
        })
        .sum();
    assert!(
        checked_held_slots > 0,
        "{mode:?}, {frames} frames: no held slots checked before reap during the run"
    );
    Evidence {
        tally,
        faults,
        played_before_end_observed: faults - played_after_end_observed,
        checked_held_slots,
    }
}
