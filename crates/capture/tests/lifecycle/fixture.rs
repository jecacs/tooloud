use std::io;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use librecompose_audio_handoff::{Capture, PeriodReport, Report};
use librecompose_capture::{Hooks, Offer, Point, Recorder, Scan, Status, Store};

pub const DEADLINE: Duration = Duration::from_secs(3);

pub fn period(recorder: &mut Recorder, index: u64) -> PeriodReport {
    let first = index * 256;
    let input: [[f32; 256]; 6] = std::array::from_fn(|channel| {
        std::array::from_fn(|offset| (8 * (first + offset as u64) + channel as u64 + 1) as f32)
    });
    let mut output = [0.0; 256];
    let Report::Period(report) = recorder.callback().unwrap().period(
        first,
        256,
        &input.each_ref().map(|x| &x[..]),
        &mut [&mut output],
    ) else {
        panic!("invalid synthetic period at {first}");
    };
    report
}

pub fn admit(recorder: &mut Recorder, index: u64) {
    assert_eq!(period(recorder, index).capture, Capture::Admitted);
}

pub fn offer(store: &Store, take: u128) -> Offer {
    let scan = store.scan(take).unwrap();
    let Scan::Pending(offer) = scan else {
        panic!("expected pending offer, got {scan:?}");
    };
    offer
}

pub fn empty(store: &Store, take: u128, status: Status) {
    let scan = store.scan(take).unwrap();
    let Scan::NoVerifiedData(evidence) = scan else {
        panic!("expected no verified data, got {scan:?}");
    };
    assert_eq!(evidence.status, status);
    assert!(evidence.extents.is_empty());
}

pub fn check_bits(path: &Path, ranges: impl IntoIterator<Item = std::ops::Range<u64>>) {
    let file = std::fs::read(path).unwrap();
    assert_eq!(&file[..4], b"RIFF");
    assert_eq!(&file[8..12], b"WAVE");
    let mut cursor = 12;
    let data = loop {
        let header = &file[cursor..cursor + 8];
        let length = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        if &header[..4] == b"data" {
            break &file[cursor + 8..cursor + 8 + length];
        }
        cursor += 8 + length + length % 2;
    };
    let expected: Vec<_> = ranges
        .into_iter()
        .flatten()
        .flat_map(|frame| [8 * frame + 2, 8 * frame + 1])
        .flat_map(|value| (value as f32).to_le_bytes())
        .collect();
    assert_eq!(data, expected);
}

pub fn wait_fault(recorder: &Recorder) {
    let limit = Instant::now() + DEADLINE;
    while !recorder.has_fault() {
        assert!(
            Instant::now() < limit,
            "writer never signaled control to stop"
        );
        std::thread::sleep(Duration::from_micros(100));
    }
}

pub struct Gate {
    point: Point,
    limit: usize,
    checkpoint_frames: usize,
    checks: AtomicUsize,
    wait: Mutex<Receiver<()>>,
    entered: Sender<usize>,
}

impl Gate {
    pub fn new(point: Point, limit: usize) -> (Self, Receiver<usize>, Sender<()>) {
        let (entered, observed) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        (
            Self {
                point,
                limit,
                checkpoint_frames: 4096,
                checks: AtomicUsize::new(0),
                wait: Mutex::new(wait),
                entered,
            },
            observed,
            release,
        )
    }
}

impl Gate {
    pub fn with_checkpoint_frames(mut self, frames: usize) -> Self {
        self.checkpoint_frames = frames;
        self
    }
}

impl Hooks for Gate {
    fn checkpoint_frames(&self) -> usize {
        self.checkpoint_frames
    }

    fn check(&self, point: Point) -> io::Result<()> {
        if point == self.point {
            let at = self.checks.fetch_add(1, Ordering::Relaxed) + 1;
            if at <= self.limit {
                self.entered.send(at).map_err(io::Error::other)?;
                self.wait
                    .lock()
                    .unwrap()
                    .recv_timeout(DEADLINE)
                    .map_err(io::Error::other)?;
            }
        }
        Ok(())
    }
}
