//! Records a take in real time through an effect that is killed, hangs, stalls
//! and is killed again, and prints what the musician would have heard.
//!
//! ```sh
//! cargo run --release -p librecompose-audio-handoff-process --example fault_run
//! ```
//!
//! It takes 44 seconds, 11 for each length of a period. The device is a thread
//! that waits for the time of its next period. The callback polls for the
//! result, and the worker polls for the next offer. The figures say something
//! about one machine under its usual scheduling, and nothing about a real
//! device.

#[path = "../tests/rig/mod.rs"]
mod rig;

use std::process::ExitCode;
use std::time::Duration;

use librecompose_audio_handoff::{Epoch, Mode, Output, PeriodReport, Setup, Silence};

use rig::consumer::Reader;
use rig::device::{Device, Lengths};
use rig::effect::{Fate, Habits};
use rig::processes::{Processes, work_if_asked};
use rig::signal::{INPUTS, OUTPUTS};
use rig::supervisor::{Books, Cause, Direction, Studio};

const RATE: u32 = 48_000;
/// The frames of a second.
const SECOND: u64 = RATE as u64;

fn main() -> ExitCode {
    work_if_asked();
    println!(
        "{RATE} Hz, {INPUTS} inputs, result in the same period, budget 50 %, worker in a \
         process, region in {}",
        std::env::temp_dir().display()
    );
    println!(
        "The worker is killed after 2 s, hangs after 4 s, stalls for 50 ms after 7 s and is \
         killed after 9 s."
    );
    let as_expected = [64, 128, 256, 1_024].map(record);
    if as_expected.contains(&false) {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Records for 11 seconds, and returns whether the take and the replacements
/// are as they should be.
fn record(frames: usize) -> bool {
    let setup = Setup {
        epoch: Epoch(frames as u64),
        rate: RATE,
        inputs: INPUTS,
        outputs: OUTPUTS,
        queue_frames: 96_000,
        slots: 2,
        slot_frames: frames,
        mode: Mode::SamePeriod { budget_percent: 50 },
        lease: SECOND,
        hang_limit: 9_600,
    };
    let studio = Studio {
        setup,
        device: Device {
            seed: 1,
            rate: RATE,
            lengths: Lengths::Always(frames),
            periods: (11 * SECOND).div_ceil(frames as u64) as usize,
            slips: 0,
            later: false,
            noisy: false,
        },
        reader: Reader::default(),
        direction: Direction {
            one_take: true,
            kills_at: &[2 * SECOND, 9 * SECOND],
            ..Direction::default()
        },
    };
    let habits = Habits {
        faults: vec![(4 * SECOND, Fate::Hangs), (7 * SECOND, Fate::Lags(50_000))],
        ..Habits::default()
    };
    let program = std::env::current_exe().expect("this program has a path");
    let layout = setup.layout().expect("it is valid");
    let books = studio.run(Processes::new(program, layout, habits));
    // Whatever plays belongs to its offer, and everything adds up.
    let tally = books.check();

    println!("\nPeriods of {frames} frames\n{tally}");
    let presented: u64 = books
        .device
        .periods
        .iter()
        .map(|period| period.frames as u64)
        .sum();
    let [take] = &books.takes[..] else {
        panic!("there is one take: {:?}", books.takes);
    };
    println!(
        "The take has {} of {presented} frames and {} gaps.",
        take.delivered,
        take.gaps.len()
    );
    print_the_silence(&books);
    print_the_deaths(&books);
    let [killed, hung, ended] = tally.deaths;
    let is_whole = take.delivered == presented && take.gaps.is_empty();
    let is_as_expected = is_whole && (killed, hung, ended) == (2, 1, 0);
    println!("As expected: {}", if is_as_expected { "yes" } else { "no" });
    is_as_expected
}

fn milliseconds(frames: u64) -> f64 {
    frames as f64 * 1_000.0 / f64::from(RATE)
}

/// Every stretch in which the output was silent. It follows from the reports.
fn print_the_silence(books: &Books) {
    let silence = |period: &PeriodReport| match period.output {
        Output::Silent(silence) => Some(silence),
        Output::Played { .. } => None,
    };
    for stretch in books
        .device
        .periods
        .chunk_by(|one, next| silence(one).is_some() == silence(next).is_some())
    {
        let count = |expected: Silence| {
            let of = |period: &&PeriodReport| silence(period) == Some(expected);
            stretch.iter().filter(of).count()
        };
        if silence(&stretch[0]).is_some() {
            let first = stretch[0].first;
            let frames: u64 = stretch.iter().map(|period| period.frames as u64).sum();
            println!(
                "  silent for {:.1} ms from {:.3} s: {} missed, {} without a worker, \
                 {} without a slot",
                milliseconds(frames),
                milliseconds(first) / 1_000.0,
                count(Silence::Missed),
                count(Silence::NoWorker),
                count(Silence::NoSlot)
            );
        }
    }
}

/// How long it took from the death of each worker to the start of the callback
/// that played again.
fn print_the_deaths(books: &Books) {
    let device = &books.device;
    for death in &books.deaths {
        let started = device
            .started
            .iter()
            .map(|started| Duration::from_nanos(*started));
        let mut later = device
            .periods
            .iter()
            .zip(started)
            .filter(|(_, started)| device.start + *started > death.at);
        let next = later.find(|(period, _)| matches!(period.output, Output::Played { .. }));
        let what = match death.cause {
            Cause::Killed => "was killed",
            Cause::Hung => "hung and was killed by the rule",
            Cause::Ended => "ended by itself",
        };
        match next {
            Some((_, started)) => println!(
                "  worker {} {what}, and {:.1} ms later a period played",
                death.generation.get(),
                (device.start + started - death.at).as_secs_f64() * 1_000.0
            ),
            None => println!(
                "  worker {} {what}, and nothing played after it",
                death.generation.get()
            ),
        }
    }
}
