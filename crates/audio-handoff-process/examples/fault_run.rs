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
    let every_replacement_played = print_the_deaths(&books);
    let [killed, hung, ended] = tally.deaths;
    let is_whole = take.delivered == presented && take.gaps.is_empty();
    let is_as_expected = is_whole && (killed, hung, ended) == (2, 1, 0) && every_replacement_played;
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

/// Reports when the device received its first played period from a newer
/// generation, and whether every immediate replacement played.
fn print_the_deaths(books: &Books) -> bool {
    let mut immediate_replacements = 0;
    for recovery in books.process_recoveries() {
        let worker = recovery.death.generation.get();
        let what = match recovery.death.cause {
            Cause::Killed => "kill requested",
            Cause::Hung => "kill requested by the hang rule",
            Cause::Ended => "exit observed",
        };
        let Some((replacement, _)) = recovery.first_played else {
            println!("  worker {worker}, {what}. No replacement played.");
            continue;
        };
        let replacement = replacement.get();
        immediate_replacements += usize::from(replacement == worker + 1);
        if let Some(elapsed) = recovery.elapsed_since_observed_end() {
            println!(
                "  worker {worker}, {what}. {:.1} ms from observing its line close to the \
                 first callback returning a played period from worker {replacement}",
                elapsed.as_secs_f64() * 1_000.0
            );
        } else {
            println!(
                "  worker {worker}, {what}. Worker {replacement} already played before \
                 its predecessor's line was observed closed"
            );
        }
    }
    let faults = books.deaths.len();
    println!("  {immediate_replacements} of {faults} immediate replacements played.");
    immediate_replacements == faults
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use librecompose_audio_handoff::Generation;

    use crate::rig::check::{Recovery, first_replacement};
    use crate::rig::supervisor::{Cause, Death, ProcessEnd};

    #[test]
    fn playback_from_the_faulted_worker_does_not_show_recovery() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let worker = Generation::new(1).unwrap();
        let successor = Generation::new(2).unwrap();
        let death = Death {
            generation: worker,
            at: at(1),
            cause: Cause::Killed,
        };
        let played = [(worker, at(2)), (successor, at(4)), (successor, at(6))];
        assert_eq!(first_replacement(&played[..1], death), None);
        assert_eq!(first_replacement(&played, death), Some((successor, at(4))));

        let recovery = Recovery {
            death,
            end: ProcessEnd {
                observed_at: at(3),
                checked_held_slots: 0,
            },
            first_played: first_replacement(&played, death),
        };
        assert_eq!(
            recovery.elapsed_since_observed_end(),
            Some(Duration::from_millis(1))
        );
    }

    #[test]
    fn playback_can_resume_before_the_end_is_observed() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let death = Death {
            generation: Generation::new(1).unwrap(),
            at: at(1),
            cause: Cause::Hung,
        };
        let worker = Generation::new(3).unwrap();
        let played = [(worker, at(4)), (worker, at(8))];
        let recovery = Recovery {
            death,
            end: ProcessEnd {
                observed_at: at(6),
                checked_held_slots: 1,
            },
            first_played: first_replacement(&played, death),
        };
        assert_eq!(recovery.first_played, Some((worker, at(4))));
        assert_eq!(recovery.elapsed_since_observed_end(), None);
    }
}
