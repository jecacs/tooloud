//! Links only if the callback, and a worker between taking a period and
//! completing it, have no way to panic.
//!
//! ```sh
//! CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
//!     cargo run --release -p librecompose-audio-handoff-process \
//!     --features panic-proof --example cannot_panic
//! ```
//!
//! A guard stands around each of the two. A panic would drop it, and then it
//! calls a function that nobody has written. The optimizer leaves that call out
//! if it can prove that nothing panics, and the program links. Otherwise the
//! linker reports `something_here_can_panic`.
//!
//! The optimizer has to see all the code at once, hence the two settings. The
//! feature keeps this program out of every other build.
//!
//! The clock here calls nobody. With [`Polling`] in its place the program does
//! not link. The standard library panics if the system cannot tell the time,
//! and the optimizer cannot rule out a panic where it subtracts one time from
//! another.
//!
//! [`Polling`]: librecompose_audio_handoff::Polling

use std::hint::black_box;
use std::sync::Arc;

use librecompose_audio_handoff::{
    Callback, Epoch, Given, Handoff, Mode, Output, Pace, Report, Setup, SharedRegion, Worker,
};

type Region = Arc<SharedRegion>;

unsafe extern "C" {
    /// Nobody has written it.
    safe fn something_here_can_panic();
}

/// Is only dropped by a panic.
struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        something_here_can_panic();
    }
}

/// Goes on by a little with each look.
struct Clock(u64);

impl Pace for Clock {
    fn ticks_per_second(&self) -> u64 {
        1_000_000_000
    }

    fn now(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(black_box(1_000));
        self.0
    }

    fn offered(&mut self) {}

    fn wait(&mut self, _deadline: u64) {}
}

/// What runs on the thread of the device.
#[inline(never)]
fn period(
    callback: &mut Callback<Region, Clock>,
    first: u64,
    frames: usize,
    input: &[&[f32]],
    output: &mut [&mut [f32]],
) -> Report {
    let guard = Guard;
    let report = callback.period(first, frames, input, output);
    std::mem::forget(guard);
    report
}

/// What a worker does with a period, apart from its effect.
#[inline(never)]
fn work(worker: &mut Worker<Region>, channels: usize, scratch: &mut [f32]) -> Option<Given> {
    let guard = Guard;
    let given = worker.take();
    for channel in 0..channels {
        worker.input(channel, scratch);
        worker.output(channel, scratch);
    }
    worker.complete();
    std::mem::forget(guard);
    given
}

fn main() {
    let same = played(Mode::SamePeriod { budget_percent: 50 });
    let later = played(Mode::OnePeriodLater);
    // The worker works between two callbacks here, which is too late for the
    // same period.
    assert_eq!((same, later), (0, 7));
    println!("Neither the callback nor a worker's period can panic.");
}

/// Runs both sides one after the other, so that there is something to compile.
/// The optimizer must not know any of the values.
fn played(mode: Mode) -> usize {
    let setup = black_box(Setup {
        epoch: Epoch(1),
        rate: 48_000,
        inputs: 2,
        outputs: 2,
        queue_frames: 1_024,
        slots: 2,
        slot_frames: 64,
        mode,
        lease: 1_024,
        hang_limit: 1_024,
    });
    let layout = setup.layout().expect("the setup is valid");
    let region = Arc::new(SharedRegion::new(layout));
    let Handoff {
        mut callback,
        mut control,
        ..
    } = setup
        .prepare(Arc::clone(&region), Clock(0))
        .expect("the setup is valid");
    let enlistment = control.enlist().expect("it is the first");
    let mut worker = control
        .open_worker(&enlistment)
        .expect("it is the same region");
    control.attach(&enlistment).expect("it is new");

    let input = [vec![0.25; 64], vec![0.5; 64]];
    let mut output = [vec![0.0; 64], vec![0.0; 64]];
    let mut scratch = vec![0.0; 64];
    let mut periods = 0;
    for number in 0..8 {
        let input = input.each_ref().map(Vec::as_slice);
        let mut output = output.each_mut().map(Vec::as_mut_slice);
        let report = period(
            black_box(&mut callback),
            black_box(number * 64),
            black_box(64),
            black_box(&input),
            black_box(&mut output),
        );
        work(
            black_box(&mut worker),
            black_box(2),
            black_box(&mut scratch),
        );
        if let Report::Period(report) = report {
            periods += usize::from(matches!(report.output, Output::Played { .. }));
        }
    }
    control.close(callback);
    periods
}
