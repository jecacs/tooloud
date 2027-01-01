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

struct SmallJournal;

impl Hooks for SmallJournal {
    fn checkpoint_frames(&self) -> usize {
        256
    }

    fn record_limit(&self) -> u64 {
        4
    }
}

#[test]
fn the_same_exact_checkpoint_capacity_accepts_each_ordinary_end() {
    for reason in [Finish::Stopped, Finish::LeaseRanOut, Finish::DeviceStopped] {
        let temp = Temp::new();
        let reg = registration();
        let store = Store::new(temp.path(), reg.lineage).with_hooks(SmallJournal);
        let mut cfg = setup();
        if reason == Finish::LeaseRanOut {
            cfg.lease = 512;
        }
        let mut rec = Recorder::prepare(cfg).unwrap();
        rec.arm(&store, reg.clone(), 4096).unwrap();
        assert_eq!(period(&mut rec, 0).capture, Capture::Admitted);
        assert_eq!(period(&mut rec, 1).capture, Capture::Admitted);
        match reason {
            Finish::Stopped => {
                assert_eq!(rec.stop().unwrap(), Stop::Ending);
                assert_eq!(period(&mut rec, 2).capture, Capture::NoTake);
            }
            Finish::DeviceStopped => rec.close(),
            Finish::LeaseRanOut => {}
        }
        let report = rec.join().unwrap();
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.end, Some((512, reason)));
        assert_eq!(report.stats.confirmed_frames, 512);
        let Scan::Pending(offer) = store.scan(reg.take).unwrap() else {
            panic!("expected the closed take");
        };
        assert_eq!(offer.evidence.generation, 4);
        assert_eq!(offer.evidence.status, Status::Closed { at: 512, reason });
    }
}

#[test]
fn actual_input_past_capacity_ends_at_the_checked_prefix_and_allows_another_take() {
    let temp = Temp::new();
    let mut reg = registration();
    let store = Store::new(temp.path(), reg.lineage).with_hooks(SmallJournal);
    let mut recorder = Recorder::prepare(setup()).unwrap();
    recorder.arm(&store, reg.clone(), 4096).unwrap();
    for index in 0..3 {
        assert_eq!(period(&mut recorder, index).capture, Capture::Admitted);
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while recorder.renew().is_ok() {
        assert!(
            std::time::Instant::now() < deadline,
            "writer never requested Stop"
        );
        thread::yield_now();
    }
    assert_eq!(period(&mut recorder, 3).capture, Capture::NoTake);
    let report = recorder.join().unwrap();
    assert!(!report.is_complete());
    assert_eq!(
        report.limit,
        Some(CaptureLimit {
            at: 512,
            kind: CapacityKind::Journal
        })
    );
    assert_eq!(report.stats.confirmed_frames, 512);
    assert_eq!(report.discarded.len(), 1);
    assert_eq!(report.discarded[0], 512..768);
    assert!(report.error.is_none());
    assert!(report.cleanup_error.is_none());

    let Scan::Pending(offer) = store.scan(reg.take).unwrap() else {
        panic!("expected a verified prefix");
    };
    assert_eq!(offer.evidence.generation, 3);
    assert_eq!(offer.evidence.status, Status::Interrupted);
    let bytes = std::fs::read(&offer.path).unwrap();
    let expected: Vec<_> = (0..512)
        .flat_map(|frame| [8 * frame + 2, 8 * frame + 1])
        .flat_map(|value| (value as f32).to_le_bytes())
        .collect();
    assert_eq!(bytes[56..], expected);
    let receipt = store.decide(&offer, 29, crate::Choice::Attach).unwrap();
    assert_eq!(store.scan(reg.take).unwrap(), Scan::Resolved(receipt));

    reg.take += 100;
    reg.source += 100;
    recorder.arm(&store, reg, 4096).unwrap();
    assert_eq!(period(&mut recorder, 4).capture, Capture::Admitted);
    recorder.close();
    assert!(recorder.join().unwrap().is_complete());
}

#[test]
fn capacity_accounts_for_nonaligned_segments_packed_bytes_and_coordinates() {
    let mut reg = registration();
    reg.segment_frames = 5000;
    assert_eq!(reg.contiguous_capacity(0).unwrap(), 163_835_000);
    reg.segment_frames = 32768;
    assert_eq!(reg.contiguous_capacity(0).unwrap(), 268_427_264);
    reg.inputs = (0..6).collect();
    assert_eq!(reg.contiguous_capacity(0).unwrap(), 178_956_968);
    reg.inputs = (0..16).collect();
    assert_eq!(reg.contiguous_capacity(0).unwrap(), 67_108_863);
    assert_eq!(reg.contiguous_capacity(u64::MAX - 300).unwrap(), 300);
    reg.placement = i64::MAX - 3;
    reg.correction = 0;
    assert_eq!(reg.contiguous_capacity(0).unwrap(), 3);
}

struct HoldFirstAggregate {
    reads: std::sync::atomic::AtomicUsize,
    reader: Sender<usize>,
    read_release: Mutex<Receiver<()>>,
    syncing: Sender<()>,
    sync_release: Mutex<Receiver<()>>,
}

impl Hooks for HoldFirstAggregate {
    fn check(&self, point: Point) -> io::Result<()> {
        let wait = Duration::from_secs(5);
        if point == Point::BeforeRead {
            let read = self.reads.fetch_add(1, Ordering::Relaxed) + 1;
            if read <= 3 {
                self.reader.send(read).map_err(io::Error::other)?;
                self.read_release
                    .lock()
                    .unwrap()
                    .recv_timeout(wait)
                    .map_err(io::Error::other)?;
            }
        }
        if point == Point::MediaSync {
            self.syncing.send(()).map_err(io::Error::other)?;
            self.sync_release
                .lock()
                .unwrap()
                .recv_timeout(wait)
                .map_err(io::Error::other)?;
            return Err(io::Error::other(
                "first aggregate sync failed after the held read",
            ));
        }
        Ok(())
    }
}

#[test]
fn a_held_checkpoint_dequeues_only_its_remaining_room_and_accounts_for_failed_sync() {
    fn call(rec: &mut Recorder, first: u64, frames: usize) -> Capture {
        let dry = vec![0.125; frames];
        let mut wet = vec![0.0; frames];
        let Period::Period(report) =
            rec.callback()
                .unwrap()
                .period(first, frames, &[dry.as_slice(); 6], &mut [&mut wet])
        else {
            panic!("valid synthetic input refused");
        };
        report.capture
    }

    let temp = Temp::new();
    let mut reg = registration();
    reg.segment_frames = 8192;
    let (reader, reached_read) = mpsc::channel();
    let (read_release, wait_read) = mpsc::channel();
    let (syncing, reached_sync) = mpsc::channel();
    let (sync_release, wait_sync) = mpsc::channel();
    let store = Store::new(temp.path(), reg.lineage).with_hooks(HoldFirstAggregate {
        reads: std::sync::atomic::AtomicUsize::new(0),
        reader,
        read_release: Mutex::new(wait_read),
        syncing,
        sync_release: Mutex::new(wait_sync),
    });
    let mut cfg = setup();
    cfg.queue_frames = 4096;
    let mut rec = Recorder::prepare(cfg).unwrap();
    rec.arm(&store, reg.clone(), 4096).unwrap();
    let wait = Duration::from_secs(5);
    assert_eq!(reached_read.recv_timeout(wait).unwrap(), 1);
    assert_eq!(call(&mut rec, 0, 3900), Capture::Admitted);
    read_release.send(()).unwrap(); // Origin
    assert_eq!(reached_read.recv_timeout(wait).unwrap(), 2);
    read_release.send(()).unwrap(); // The first 3,900 frames are buffered.
    assert_eq!(reached_read.recv_timeout(wait).unwrap(), 3);
    assert_eq!(call(&mut rec, 3900, 4096), Capture::Admitted);
    read_release.send(()).unwrap();
    reached_sync.recv_timeout(wait).unwrap();
    // Exactly 196 frames can leave a full queue while the first aggregate
    // remains unconfirmed. A full-size second read would admit this period.
    assert_eq!(call(&mut rec, 7996, 197), Capture::Full);
    sync_release.send(()).unwrap();
    let cutoff = std::time::Instant::now() + wait;
    while !rec.has_fault() {
        assert!(
            std::time::Instant::now() < cutoff,
            "the checked failure did not reach Stop"
        );
        thread::yield_now();
    }
    assert_eq!(call(&mut rec, 8193, 1), Capture::NoTake);

    let report = rec.join().unwrap();
    assert!(matches!(report.error, Some(Error::Io(_))));
    assert_eq!(report.stats.attempted_frames, 4096);
    assert_eq!(report.stats.confirmed_frames, 0);
    assert_eq!(report.discarded.len(), 1);
    assert_eq!(report.discarded[0], 0..7996);
    assert_eq!(report.gaps.len(), 1);
    assert_eq!(report.gaps[0], 7996..8193);
    let Scan::NoVerifiedData(evidence) = store.scan(reg.take).unwrap() else {
        panic!("a failed first sync cannot supply verified frames");
    };
    assert_eq!(evidence.status, Status::Interrupted);
    assert_eq!(evidence.uncertain_bytes, 4096 * 8);
}

#[test]
fn a_gap_crossing_the_timeline_cap_keeps_its_observation_without_committing_the_gap() {
    let temp = Temp::new();
    let mut reg = registration();
    reg.placement = i64::MAX - 300;
    reg.correction = 0;
    let store = Store::new(temp.path(), reg.lineage);
    let mut rec = Recorder::prepare(setup()).unwrap();
    rec.arm(&store, reg.clone(), 4096).unwrap();
    assert_eq!(period(&mut rec, 0).capture, Capture::Admitted);
    assert_eq!(period(&mut rec, 2).capture, Capture::Admitted);
    rec.close();
    let report = rec.join().unwrap();
    assert_eq!(
        report.limit,
        Some(CaptureLimit {
            at: 256,
            kind: CapacityKind::Timeline
        })
    );
    assert_eq!(report.stats.confirmed_frames, 256);
    assert_eq!(report.gaps.len(), 1);
    assert_eq!(report.gaps[0], 256..512);
    assert_eq!(report.discarded.len(), 1);
    assert_eq!(report.discarded[0], 512..768);
    let Scan::Pending(offer) = store.scan(reg.take).unwrap() else {
        panic!("expected checked prefix before the gap");
    };
    assert_eq!(offer.evidence.generation, 2);
    assert_eq!(offer.evidence.extents[0].device, 0..256);
    assert_eq!(offer.evidence.status, Status::Interrupted);
}

#[test]
fn preflight_accounts_for_the_stores_effective_checkpoint() {
    struct SmallCheckpoint;
    impl Hooks for SmallCheckpoint {
        fn checkpoint_frames(&self) -> usize {
            256
        }
    }

    let temp = Temp::new();
    let mut reg = registration();
    reg.segment_frames = 600;
    let store = Store::new(temp.path(), reg.lineage).with_hooks(SmallCheckpoint);
    // Each complete segment takes two 256-frame records and an 88-frame record.
    use crate::CapacityPreflight;
    assert_eq!(
        store.contiguous_capacity(&reg, 0).unwrap(),
        CapacityPreflight {
            frames: 13_106_912,
            checkpoint_frames: 256,
            kind: CapacityKind::Journal
        }
    );
    assert_eq!(reg.contiguous_capacity(0).unwrap(), 39_320_400);

    let mut rec = Recorder::prepare(setup()).unwrap();
    rec.arm(&store, reg.clone(), 4096).unwrap();
    for index in 0..4 {
        assert_eq!(period(&mut rec, index).capture, Capture::Admitted);
    }
    rec.close();
    assert!(rec.join().unwrap().is_complete());
    let dir = store.directory(reg.take).unwrap();
    let ranges: Vec<_> = (1..=5)
        .map(|sequence| {
            let bytes = std::fs::read(dir.join(format!("p-{sequence}"))).unwrap();
            let event: serde_json::Value = serde_json::from_slice(&bytes[16..]).unwrap();
            let audio = &event["event"]["Audio"];
            [
                audio["first"].as_u64().unwrap(),
                audio["frames"].as_u64().unwrap(),
            ]
        })
        .collect();
    assert_eq!(
        ranges,
        [[0, 256], [256, 256], [512, 88], [600, 256], [856, 168]]
    );
}

#[test]
fn preflight_identifies_packed_wav_and_actual_timeline_headroom() {
    use crate::CapacityPreflight;
    let temp = Temp::new();
    let mut reg = registration();
    reg.segment_frames = 32768;
    reg.inputs = (0..6).collect();
    let store = Store::new(temp.path(), reg.lineage);
    assert_eq!(
        store.contiguous_capacity(&reg, 0).unwrap(),
        CapacityPreflight {
            frames: 178_956_968,
            checkpoint_frames: 4096,
            kind: CapacityKind::RecoveredWav
        }
    );
    assert_eq!(
        store.contiguous_capacity(&reg, u64::MAX - 300).unwrap(),
        CapacityPreflight {
            frames: 300,
            checkpoint_frames: 4096,
            kind: CapacityKind::Timeline
        }
    );
    reg.placement = i64::MAX - 3;
    reg.correction = 0;
    assert_eq!(
        store.contiguous_capacity(&reg, 0).unwrap(),
        CapacityPreflight {
            frames: 3,
            checkpoint_frames: 4096,
            kind: CapacityKind::Timeline
        }
    );
}

struct ShortWav {
    fail_seal: bool,
}

impl Hooks for ShortWav {
    fn wav_frame_limit(&self) -> u64 {
        256
    }

    fn check(&self, point: Point) -> io::Result<()> {
        if self.fail_seal && point == Point::MediaClose {
            return Err(io::Error::other("injected seal close failure"));
        }
        Ok(())
    }
}

#[test]
fn a_wav_only_limit_can_commit_a_gap_and_reports_seal_failure_separately() {
    for fail_seal in [false, true] {
        let temp = Temp::new();
        let reg = registration();
        let store = Store::new(temp.path(), reg.lineage).with_hooks(ShortWav { fail_seal });

        assert_eq!(
            store.contiguous_capacity(&reg, 0).unwrap(),
            crate::CapacityPreflight {
                frames: 256,
                checkpoint_frames: 4096,
                kind: CapacityKind::RecoveredWav
            }
        );
        let mut rec = Recorder::prepare(setup()).unwrap();
        rec.arm(&store, reg.clone(), 4096).unwrap();
        assert_eq!(period(&mut rec, 0).capture, Capture::Admitted);
        assert_eq!(period(&mut rec, 2).capture, Capture::Admitted);
        rec.close();
        let report = rec.join().unwrap();
        assert_eq!(
            report.limit,
            Some(CaptureLimit {
                at: 512,
                kind: CapacityKind::RecoveredWav
            })
        );
        assert_eq!(report.end, None);
        assert_eq!(report.stats.confirmed_frames, 256);
        assert_eq!(report.gaps.len(), 1);
        assert_eq!(report.gaps[0], 256..512);
        assert_eq!(report.discarded.len(), 1);
        assert_eq!(report.discarded[0], 512..768);
        assert!(report.error.is_none());
        if fail_seal {
            assert!(
                matches!(report.cleanup_error, Some(Error::Io(error)) if error.to_string() == "injected seal close failure")
            );
        } else {
            assert!(report.cleanup_error.is_none());
        }

        let dir = store.directory(reg.take).unwrap();
        assert!(
            dir.join("p-2").is_file(),
            "the admitted gap has its checkpoint"
        );
        assert!(
            !dir.join("p-3").exists(),
            "no Closed record claimed the terminal slot"
        );
        let Scan::Pending(offer) = store.scan(reg.take).unwrap() else {
            panic!("the checked prefix must survive custody release");
        };
        assert_eq!(offer.evidence.status, Status::Interrupted);
        assert_eq!(offer.evidence.generation, 3);
        assert_eq!(offer.evidence.extents[0].device, 0..256);
        assert_eq!(offer.evidence.extents[0].file, Some(0..256));
        assert_eq!(offer.evidence.extents[1].device, 256..512);
        assert_eq!(offer.evidence.extents[1].file, None);
    }
}

#[test]
fn preflight_and_arm_reject_the_same_invalid_checkpoint_setting() {
    struct InvalidCheckpoint;
    impl Hooks for InvalidCheckpoint {
        fn checkpoint_frames(&self) -> usize {
            4097
        }
    }

    let temp = Temp::new();
    let reg = registration();
    let store = Store::new(temp.path(), reg.lineage).with_hooks(InvalidCheckpoint);
    assert!(matches!(
        store.contiguous_capacity(&reg, 0),
        Err(Error::Invalid("checkpoint size is outside 1..=4096"))
    ));
    let mut recorder = Recorder::prepare(setup()).unwrap();
    assert!(matches!(
        recorder.arm(&store, reg.clone(), 4096),
        Err(Error::Invalid("checkpoint size is outside 1..=4096"))
    ));
    assert!(!store.directory(reg.take).unwrap().exists());
}
