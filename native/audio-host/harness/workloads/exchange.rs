use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use librecompose_audio_handoff::{
    Callback, Epoch, Handoff, Mode, Pace, PeriodReport, Report, Setup, SharedRegion, Worker,
};

pub const RATE: u32 = 48_000;
pub const EPOCH: Epoch = Epoch(21);
pub const SLOT: usize = 600;
pub const CAPACITY: usize = 256;
pub const INPUT: [f32; 2] = [0.25, -0.5];

pub type Memory = Arc<SharedRegion>;
pub type LocalWorker = Worker<Memory>;

pub fn handoff<P: Pace>(pace: P) -> Handoff<Memory, P> {
    let setup = Setup {
        epoch: EPOCH,
        rate: RATE,
        inputs: 2,
        outputs: 2,
        queue_frames: 2 * SLOT,
        slots: 2,
        slot_frames: SLOT,
        mode: Mode::SamePeriod { budget_percent: 50 },
        lease: 480_000,
        hang_limit: 4 * SLOT as u64,
    };
    let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
    setup.prepare(region, pace).unwrap()
}

pub fn period<P: Pace>(
    callback: &mut Callback<Memory, P>,
    first: u64,
    frames: usize,
    output: &mut [[f32; SLOT]; 2],
) -> PeriodReport {
    let input = INPUT.map(|sample| [sample; SLOT]);
    let [left, right] = output;
    let Report::Period(report) = callback.period(
        first,
        frames,
        &[&input[0][..frames], &input[1][..frames]],
        &mut [&mut left[..frames], &mut right[..frames]],
    ) else {
        panic!("valid fixture period was refused");
    };
    report
}

const TICKS_PER_FRAME: u64 = 1_000;
const WATCHDOG: Duration = Duration::from_secs(5);

/// A prearranged order for deterministic logic and allocation checks. Neither
/// the waits here nor the synthetic clock are used in the monotonic trial.
#[derive(Default)]
pub struct Steps {
    offered: AtomicUsize,
    observed: AtomicUsize,
}

impl Steps {
    pub fn wait_for_offer(&self, next: usize) {
        until(&self.offered, next);
    }

    pub fn observed(&self, step: usize) {
        self.observed.store(step, Ordering::Release);
    }

    pub fn wait_for_observation(&self, step: usize) {
        until(&self.observed, step);
    }

    pub fn last_offer(&self) -> usize {
        self.offered.load(Ordering::Acquire)
    }
}

fn until(counter: &AtomicUsize, step: usize) {
    let deadline = Instant::now() + WATCHDOG;
    while counter.load(Ordering::Acquire) < step {
        assert!(
            Instant::now() < deadline,
            "scripted worker step {step} timed out"
        );
        std::thread::yield_now();
    }
}

pub struct ScriptedClock {
    pub steps: Arc<Steps>,
    ticks: u64,
}

impl ScriptedClock {
    pub fn new(steps: Arc<Steps>) -> Self {
        Self { steps, ticks: 0 }
    }
}

impl Pace for ScriptedClock {
    fn ticks_per_second(&self) -> u64 {
        u64::from(RATE) * TICKS_PER_FRAME
    }

    fn now(&mut self) -> u64 {
        self.ticks += 1;
        self.ticks
    }

    fn offered(&mut self) {
        self.steps.offered.fetch_add(1, Ordering::Release);
    }

    fn wait(&mut self, _deadline: u64) {
        self.steps.wait_for_observation(self.steps.last_offer());
    }
}
