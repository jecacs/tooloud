//! The handoff with every worker in a process of its own.

mod rig;

use std::path::PathBuf;

use librecompose_audio_handoff::{Epoch, Mode, Setup};

use rig::consumer::Reader;
use rig::counting::Counting;
use rig::device::{Device, Lengths};
use rig::effect::Habits;
use rig::processes::Processes;
use rig::signal::{INPUTS, OUTPUTS};
use rig::supervisor::{Direction, Studio};

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The worker that these tests start.
fn program() -> PathBuf {
    env!("CARGO_BIN_EXE_synthetic-worker").into()
}

const MODES: [Mode; 2] = [
    Mode::SamePeriod { budget_percent: 50 },
    Mode::OnePeriodLater,
];

/// Everything fails now and then, and control kills workers out of nowhere. The
/// device is twenty times faster than a real one.
fn studio(mode: Mode, seed: u64) -> Studio {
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
    Studio {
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
            kills: 40,
            kills_at: &[],
            stops_after: 0,
        },
    }
}

fn run_in_free_order(mode: Mode) {
    for seed in 1..=2 {
        let studio = studio(mode, seed);
        let layout = studio.setup.layout().expect("it is valid");
        let habits = Habits {
            seed,
            lags: 30,
            longest_lag: 4_000,
            spoils: 60,
            ends: 200,
            hangs: 200,
            ..Habits::default()
        };
        let books = studio.run(Processes::new(program(), layout, habits));
        println!("{mode:?}, seed {seed}\n{}\n", books.check());
    }
}

#[test]
fn in_the_same_period_everything_adds_up_in_any_order() {
    run_in_free_order(MODES[0]);
}

#[test]
fn one_period_later_everything_adds_up_in_any_order() {
    run_in_free_order(MODES[1]);
}

/// Control goes on replacing workers that do nothing but write anything
/// anywhere in the region. What the output plays may be garbage. Everything
/// else is as it would be without them.
fn run_with_noise(mode: Mode) {
    let mut studio = studio(mode, 3);
    studio.device.noisy = true;
    let layout = studio.setup.layout().expect("it is valid");
    let books = studio.run(Processes::that_scribble(program(), layout, 3));
    println!("{mode:?}, noise\n{}\n", books.check_the_device_side());
}

#[test]
fn in_the_same_period_a_hostile_worker_garbles_only_the_output() {
    run_with_noise(MODES[0]);
}

#[test]
fn one_period_later_a_hostile_worker_garbles_only_the_output() {
    run_with_noise(MODES[1]);
}
