//! Measures the handoff in real time and prints three tables: what the callback
//! costs by itself, what the round trip to a worker costs, and where periods
//! begin to be missed.
//!
//! ```sh
//! cargo run --release -p librecompose-audio-handoff-process --example measure -- 6 3
//! ```
//!
//! The first number is the seconds behind each line of the first two tables.
//! Periods of 1,024 frames get four times as long, because there are fewer of
//! them. The second number is the seconds behind each figure of the third
//! table. With 6 and 3 it takes four and a half minutes. Leave the machine alone
//! while it runs.
//!
//! The device is a thread that runs at 48,000 Hz with six inputs and two
//! outputs. It sleeps until shortly before a period is due and yields until it
//! is. All inputs are recorded all the time. Nobody wakes anybody: the callback
//! and the worker poll, and they yield between two looks. All threads and
//! processes run under the usual scheduling. The region of a process is a
//! mapped file in the directory for temporary files.

#[path = "../tests/rig/mod.rs"]
mod rig;

use librecompose_audio_handoff::{Epoch, Mode, Output, PeriodReport, Setup};

use rig::consumer::Reader;
use rig::device::{Device, Lengths};
use rig::effect::Habits;
use rig::processes::{Processes, work_if_asked};
use rig::signal::{INPUTS, OUTPUTS};
use rig::supervisor::{Books, Direction, Studio};
use rig::threads::Threads;

const RATE: u32 = 48_000;
const LENGTHS: [usize; 4] = [64, 128, 256, 1_024];

fn main() {
    work_if_asked();
    let mut arguments = std::env::args().skip(1);
    let mut seconds = |or| match arguments.next() {
        Some(text) => text.parse().expect("a number of seconds"),
        None => or,
    };
    let (long, short) = (seconds(6), seconds(3));
    println!("Regions in files in {}\n", std::env::temp_dir().display());
    print_the_callback(long);
    print_the_round_trip(long);
    print_the_misses(short);
}

/// Where the worker of a run lives.
#[derive(Clone, Copy)]
enum Place {
    Thread,
    Process,
}

/// What stands behind one line or one figure of a table.
#[derive(Clone, Copy)]
struct Run {
    place: Place,
    mode: Mode,
    frames: usize,
    /// The frames that a slot is prepared for.
    slot_frames: usize,
    /// How long the effect works on a period beside its plan, in percent of the
    /// period.
    load: u64,
    seconds: u64,
}

impl Run {
    /// Runs in real time, and checks every sample and every count.
    fn go(&self) -> Books {
        let second = u64::from(RATE);
        let setup = Setup {
            epoch: Epoch(1),
            rate: RATE,
            inputs: INPUTS,
            outputs: OUTPUTS,
            queue_frames: 96_000,
            slots: 2,
            slot_frames: self.slot_frames,
            mode: self.mode,
            lease: 10 * second,
            hang_limit: 10 * second,
        };
        let studio = Studio {
            setup,
            device: Device {
                seed: 1,
                rate: RATE,
                lengths: Lengths::Always(self.frames),
                periods: (self.seconds * second / self.frames as u64) as usize,
                slips: 0,
                later: self.mode == Mode::OnePeriodLater,
                noisy: false,
            },
            reader: Reader::default(),
            direction: Direction {
                one_take: true,
                ..Direction::default()
            },
        };
        let period = self.frames as u64 * 1_000_000_000 / second;
        let habits = Habits {
            load: period * self.load / 100,
            ..Habits::default()
        };
        let layout = setup.layout().expect("it is valid");
        let books = match self.place {
            Place::Thread => studio.run(Threads::new(layout, habits)),
            Place::Process => {
                let program = std::env::current_exe().expect("this program has a path");
                studio.run(Processes::new(program, layout, habits))
            }
        };
        let tally = books.check();
        assert_eq!((tally.workers, tally.gaps), (1, 0));
        books
    }
}

fn print_the_callback(seconds: u64) {
    println!(
        "The callback by itself, in microseconds. It copies six inputs to a take and plays \
         silence,\nor it also plays the block that a process made of the period before and offers \
         its own.\n"
    );
    print_the_head();
    for frames in LENGTHS {
        let mut run = Run {
            place: Place::Process,
            mode: Mode::OnePeriodLater,
            frames,
            // Every period is too long for a slot, so there is no exchange.
            slot_frames: 32,
            load: 0,
            seconds: longer(seconds, frames),
        };
        let books = run.go();
        print_a_line(
            "take and silence",
            frames,
            &books,
            &books.device.spent,
            |_| true,
        );
        run.slot_frames = frames;
        let books = run.go();
        print_a_line(
            "take and exchange",
            frames,
            &books,
            &books.device.spent,
            plays,
        );
    }
    println!();
}

fn print_the_round_trip(seconds: u64) {
    println!(
        "The round trip, in microseconds: from the offer until the callback finds the result in \
         the\nsame period. The effect only multiplies two channels by its plan. The budget is \
         90 %.\n"
    );
    print_the_head();
    for (place, name) in [
        (Place::Thread, "through a thread"),
        (Place::Process, "through a process"),
    ] {
        for frames in LENGTHS {
            let run = Run {
                place,
                mode: Mode::SamePeriod { budget_percent: 90 },
                frames,
                slot_frames: frames,
                load: 0,
                seconds: longer(seconds, frames),
            };
            let books = run.go();
            print_a_line(name, frames, &books, &books.device.trips, plays);
        }
    }
    println!();
}

/// Long periods get more time, so that there are enough of them.
fn longer(seconds: u64, frames: usize) -> u64 {
    if frames > 256 { 4 * seconds } else { seconds }
}

fn plays(period: &PeriodReport) -> bool {
    matches!(period.output, Output::Played { .. })
}

fn print_the_head() {
    println!(
        "{:<18} {:>6} {:>7} {:>8} {:>8} {:>8} {:>8} {:>8} {:>7}",
        "", "frames", "periods", "median", "90 %", "99 %", "99.9 %", "longest", "missed"
    );
}

/// Prints the times of the periods that count. A percentile needs ten periods
/// above it.
fn print_a_line(
    name: &str,
    frames: usize,
    books: &Books,
    times: &[u64],
    counts: impl Fn(&PeriodReport) -> bool,
) {
    let times = books.device.periods.iter().zip(times);
    let mut times: Vec<u64> = times
        .filter_map(|(period, time)| counts(period).then_some(*time))
        .collect();
    times.sort_unstable();
    let microseconds = |time: u64| format!("{:.2}", time as f64 / 1_000.0);
    let percentile = |permille: usize| {
        let rank = (times.len() * permille).div_ceil(1_000);
        if times.len() - rank < 10 {
            return "-".to_owned();
        }
        microseconds(times[rank - 1])
    };
    println!(
        "{name:<18} {frames:>6} {:>7} {:>8} {:>8} {:>8} {:>8} {:>8} {:>7}",
        times.len(),
        percentile(500),
        percentile(900),
        percentile(990),
        percentile(999),
        times
            .last()
            .map_or("-".to_owned(), |time| microseconds(*time)),
        books.counters.missed
    );
}

fn print_the_misses(seconds: u64) {
    println!(
        "Missed periods, with the worker in a process. The load is the time that the effect \
         works on\neach period, in percent of the period.\n"
    );
    println!(
        "{:>6} {:>7} {:>6} {:>12} {:>12} {:>12} {:>12}",
        "frames", "periods", "load", "budget 50 %", "budget 70 %", "budget 85 %", "one later"
    );
    for frames in [64, 256] {
        for load in [0, 25, 50, 75] {
            let budgets = [50, 70, 85].map(|budget_percent| Mode::SamePeriod { budget_percent });
            let mut periods = 0;
            let mut missed = Vec::new();
            for mode in budgets.into_iter().chain([Mode::OnePeriodLater]) {
                let run = Run {
                    place: Place::Process,
                    mode,
                    frames,
                    slot_frames: frames,
                    load,
                    seconds,
                };
                let counters = run.go().counters;
                periods = counters.periods;
                missed.push(counters.missed);
            }
            let [a, b, c, d] = missed[..] else {
                unreachable!("there are four modes");
            };
            println!("{frames:>6} {periods:>7} {load:>4} % {a:>12} {b:>12} {c:>12} {d:>12}");
        }
    }
}
