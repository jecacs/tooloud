use std::io;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use librecompose_audio_handoff::{
    Capture, Epoch, Gone, Mode, Output, PeriodReport, Report as Period, Silence,
};

use super::*;
use crate::temp::Temp;
use crate::{Format, Hooks, Lineage, Scan, Status};

fn setup() -> Setup {
    Setup {
        epoch: Epoch(7),
        rate: 48_000,
        inputs: 6,
        outputs: 1,
        queue_frames: 16_384,
        slots: 2,
        slot_frames: 256,
        mode: Mode::OnePeriodLater,
        lease: 1 << 32,
        hang_limit: 96_000,
    }
}

fn registration() -> Registration {
    Registration {
        lineage: Lineage::Unsaved(3),
        take: 11,
        source: 22,
        epoch: 7,
        rate: 48_000,
        inputs: vec![1, 0],
        format: Format::Float32Le,
        offset: 0,
        placement: 48_000,
        correction: -96,
        segment_frames: 512,
    }
}

fn period(recorder: &mut Recorder, index: u64) -> PeriodReport {
    let first = index * 256;
    let input: [[f32; 256]; 6] = std::array::from_fn(|channel| {
        std::array::from_fn(|offset| (8 * (first + offset as u64) + channel as u64 + 1) as f32)
    });
    let mut output = [0.0; 256];
    let Period::Period(report) = recorder.callback().unwrap().period(
        first,
        256,
        &input.each_ref().map(|x| &x[..]),
        &mut [&mut output],
    ) else {
        panic!("invalid synthetic period at {first}");
    };
    report
}

struct PauseReader(Mutex<Option<(Sender<()>, Receiver<()>)>>);

impl Hooks for PauseReader {
    fn check(&self, point: Point) -> io::Result<()> {
        if point == Point::BeforeRead
            && let Some((arrived, resume)) = self.0.lock().unwrap().take()
        {
            arrived.send(()).map_err(io::Error::other)?;
            resume
                .recv_timeout(Duration::from_secs(3))
                .map_err(io::Error::other)?;
        }
        Ok(())
    }
}

#[test]
fn ample_queue_keeps_every_dry_bit_while_the_attached_dsp_worker_stalls() {
    let temp = Temp::new();
    let reg = registration();
    let (arrived, observed) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let store = Store::new(temp.path(), reg.lineage)
        .with_hooks(PauseReader(Mutex::new(Some((arrived, resume)))));
    let mut recorder = Recorder::prepare(setup()).unwrap();
    let mut setup_control = control(&recorder.control);
    let worker_id = setup_control.enlist().unwrap();
    let mut worker = setup_control.open_worker(&worker_id).unwrap();
    setup_control.attach(&worker_id).unwrap();
    drop(setup_control);

    recorder.arm(&store, reg.clone(), 256).unwrap();
    observed.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!(period(&mut recorder, 0).capture, Capture::Admitted);
    let held = worker.take().unwrap();
    assert_eq!((held.first, held.frames), (0, 256));
    for index in 1..7 {
        let report = period(&mut recorder, index);
        assert_eq!(report.capture, Capture::Admitted);
        assert_eq!(report.output, Output::Silent(Silence::Missed));
    }
    assert_eq!(recorder.stop().unwrap(), Stop::Ending);
    assert_eq!(period(&mut recorder, 7).capture, Capture::NoTake);
    release.send(()).unwrap();

    let report = recorder.join().unwrap();
    assert!(report.is_complete());
    assert_eq!(report.end, Some((1792, Finish::Stopped)));
    assert_eq!(report.stats.confirmed_frames, 1792);
    assert_eq!(recorder.counters().dropped_frames, 0);
    assert_eq!(recorder.counters().admitted_frames, 1792);
    assert!(control(&recorder.control).reclaim(Gone::returned(worker).unwrap()));

    let Scan::Pending(recovered) = store.scan(reg.take).unwrap() else {
        panic!("stalled DSP lost the dry source");
    };
    assert_eq!(recovered.evidence.extents.len(), 1);
    assert_eq!(recovered.evidence.extents[0].device, 0..1792);
    let bytes = std::fs::read(&recovered.path).unwrap();
    let expected: Vec<_> = (0..1792)
        .flat_map(|frame| [8 * frame + 2, 8 * frame + 1])
        .flat_map(|value| (value as f32).to_le_bytes())
        .collect();
    assert_eq!(&bytes[bytes.len() - expected.len()..], expected);
    println!("stalled DSP peak=1792 admitted=1792 dropped=0 end=1792:Stopped");
}

#[test]
fn concurrent_cancel_and_first_period_resolve_to_the_event_that_won() {
    for attempt in 0..32 {
        let temp = Temp::new();
        let reg = registration();
        let store = Store::new(temp.path(), reg.lineage);
        let mut recorder = Recorder::prepare(setup()).unwrap();
        recorder.arm(&store, reg.clone(), 256).unwrap();
        let control_owner = Arc::clone(&recorder.control);
        let signal = Arc::clone(&recorder.active.as_ref().unwrap().signal);
        let (begin, rendezvous) = mpsc::channel();

        // First prove both ordered outcomes. Subsequent runs release the
        // actual control call from a bounded rendezvous with the device.
        let (stopped, first) = thread::scope(|scope| {
            let task = scope.spawn(move || {
                rendezvous.recv_timeout(Duration::from_secs(3)).unwrap();
                stop(&control_owner, &signal).unwrap()
            });
            match attempt {
                0 => {
                    begin.send(()).unwrap();
                    (task.join().unwrap(), period(&mut recorder, 0))
                }
                1 => {
                    let first = period(&mut recorder, 0);
                    begin.send(()).unwrap();
                    (task.join().unwrap(), first)
                }
                _ => {
                    begin.send(()).unwrap();
                    let first = period(&mut recorder, 0);
                    (task.join().unwrap(), first)
                }
            }
        });
        let capture = first.capture;
        assert_eq!(period(&mut recorder, 1).capture, Capture::NoTake);
        let report = recorder.join().unwrap();
        assert!(report.error.is_none());
        assert_eq!(report.gap_frames, 0);
        match stopped {
            Stop::Cancelled => {
                assert_eq!(capture, Capture::NoTake);
                assert_eq!(report.end, None);
                let Scan::NoVerifiedData(evidence) = store.scan(reg.take).unwrap() else {
                    panic!("cancelled take had media");
                };
                assert_eq!(evidence.status, Status::Cancelled);
            }
            Stop::Ending => {
                let frames = match capture {
                    Capture::Admitted => 256,
                    Capture::NoTake => 0,
                    Capture::Full => {
                        panic!("a 256-frame period exceeded an empty 16384-frame queue")
                    }
                };
                assert_eq!(report.origin, Some(0));
                assert_eq!(report.end, Some((frames, Finish::Stopped)));
                assert_eq!(report.stats.confirmed_frames, frames);
            }
        }
        if attempt == 0 {
            assert_eq!(stopped, Stop::Cancelled);
        } else if attempt == 1 {
            assert_eq!(stopped, Stop::Ending);
            assert_eq!(capture, Capture::Admitted);
        }
    }
}

#[test]
fn dropping_a_rolling_recorder_closes_its_device_and_joins_the_writer() {
    let temp = Temp::new();
    let reg = registration();
    let store = Store::new(temp.path(), reg.lineage);
    let mut recorder = Recorder::prepare(setup()).unwrap();
    recorder.arm(&store, reg.clone(), 256).unwrap();
    assert_eq!(period(&mut recorder, 0).capture, Capture::Admitted);
    drop(recorder);
    let Scan::Pending(recovered) = store.scan(reg.take).unwrap() else {
        panic!("writer did not drain before its owner returned");
    };
    assert_eq!(
        recovered.evidence.status,
        Status::Closed {
            at: 256,
            reason: Finish::DeviceStopped
        }
    );
    assert_eq!(recovered.evidence.extents[0].device, 0..256);
}
