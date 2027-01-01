//! Prints the take through a failing effect, period by period, in both modes.
//! The device, the workers, the consumer and control have a thread each, and a
//! script forces the order in which they act.
//!
//! ```sh
//! cargo run -p librecompose-audio-handoff --example walkthrough
//! ```

// What the library must not use, an example may.
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types
)]

#[path = "../tests/scripted/script.rs"]
mod script;
#[path = "../tests/scripted/seat.rs"]
mod seat;
#[allow(dead_code)]
#[path = "../tests/scripted/stage.rs"]
mod stage;

use librecompose_audio_handoff::{Capture, Mode, Output, Silence};

use script::Run;
use seat::Placement;
use stage::{Heard, SAME_PERIOD};

fn main() {
    let same = script::run(Placement::Threads, SAME_PERIOD, true);
    print("The result plays in the same period", &same);
    let later = script::run(Placement::Threads, Mode::OnePeriodLater, true);
    print("The result plays one period later", &later);
}

fn print(title: &str, run: &Run) {
    println!("{title}\n");
    println!("period  first  take  output                 first samples");
    for call in &run.calls {
        let period = call.period();
        let take = match period.capture {
            Capture::NoTake => "",
            Capture::Admitted => "yes",
            Capture::Full => "lost",
        };
        let output = match period.output {
            Output::Played { generation, .. } => format!("generation {}", generation.get()),
            Output::Silent(silence) => format!("silent: {}", reason(silence)),
        };
        let (left, right) = call.at(0);
        println!(
            "{:>6} {:>6}  {take:<4}  {output:<20} {left:>8} {right:>8}",
            period.sequence, period.first
        );
    }

    println!();
    for stretch in run.silent_stretches() {
        let last = stretch.end - 1;
        println!(
            "The output was silent in frames {} to {last}.",
            stretch.start
        );
    }
    let counters = run.counters;
    println!(
        "{} periods: {} played, {} silent frames, {} late, {} withdrawn.",
        counters.periods,
        counters.played,
        counters.fallback_frames,
        counters.late,
        counters.withdrawn
    );
    for (number, (given, completed)) in (1..).zip(&run.workers) {
        println!(
            "Generation {number} was given {} periods and completed {}.",
            given.len(),
            completed.len()
        );
        for given in given.iter().filter(|given| given.passed_by > 0) {
            println!(
                "  Before frame {} it was not given {} frames.",
                given.first, given.passed_by
            );
        }
    }
    for heard in &run.heard {
        match heard {
            Heard::Began { inputs, first, .. } => {
                let inputs: Vec<usize> = inputs.iter().map(|input| input + 1).collect();
                println!("The take on inputs {inputs:?} began at frame {first}.");
            }
            Heard::Frames { first, bits } => {
                let frames = bits.len() / 2;
                let sample = |index: usize| f32::from_bits(bits[index]);
                println!(
                    "  {frames} frames from {first}, first {} and {}, last {} and {}",
                    sample(0),
                    sample(1),
                    sample(bits.len() - 2),
                    sample(bits.len() - 1)
                );
            }
            Heard::Gap { first, frames } => println!("  a gap of {frames} frames from {first}"),
            Heard::Ended { at, reason } => println!("It ended at frame {at}: {reason:?}."),
            Heard::Interrupted { at } => {
                println!("Input was refused at the boundary before frame {at}.")
            }
        }
    }
    println!();
}

fn reason(silence: Silence) -> &'static str {
    match silence {
        Silence::Priming => "priming",
        Silence::NoWorker => "no worker",
        Silence::TooLong => "too long",
        Silence::NoSlot => "no slot",
        Silence::Missed => "missed",
        Silence::NotFinite => "not finite",
        Silence::OtherLength => "other length",
    }
}
