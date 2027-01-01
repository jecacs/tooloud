use std::fs::{self, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use librecompose_audio_handoff::{Capture, Report, Stop};
use librecompose_capture::{
    Choice, Disposition, Error, Finish, Hooks, Offer, Point, Record, Recorder, Scan, Status,
    Unverified,
};

use super::{
    ATTACH, CLOSE_CUT, PERIOD, Temp, check_closed, check_markers, check_wav, open_store, originals,
    pending, present, process, registration, setup, take_path,
};

#[test]
fn process_exit_leaves_the_unflushed_aggregate_outside_verified_progress() {
    let fixture = cut_fixture("pending-aggregate");
    let store = open_store(fixture.path());
    let Scan::NoVerifiedData(evidence) = store.scan(registration().take).unwrap() else {
        panic!("buffered frames have no durable checkpoint");
    };
    assert_eq!(evidence.origin, Some(0));
    assert_eq!(evidence.generation, 1);
    assert_eq!(evidence.status, Status::Interrupted);
    assert!(evidence.extents.is_empty());
    assert!(
        originals(fixture.path())
            .keys()
            .all(|name| !name.starts_with("s-"))
    );
}

#[test]
fn exit_after_registration_has_an_explicit_empty_outcome() {
    let fixture = cut_fixture("registered");
    let path = fixture.path();
    let original = originals(path);
    assert_eq!(
        original.keys().map(String::as_str).collect::<Vec<_>>(),
        ["registration"]
    );
    let Scan::NoVerifiedData(evidence) = open_store(path).scan(registration().take).unwrap() else {
        panic!("registration cut must give an explicit empty outcome");
    };
    assert_eq!(evidence.status, Status::Interrupted);
    assert_eq!(evidence.origin, None);
    assert!(evidence.extents.is_empty());
    assert_eq!(originals(path), original);
}

#[test]
fn process_exit_on_both_sides_of_rollover_preserves_the_full_segment() {
    for case in ["before-rollover", "after-rollover"] {
        let fixture = cut_fixture(case);
        let path = fixture.path();
        let original = originals(path);
        assert_eq!(original["s-0.wav"].len(), 56 + 8 * 512);
        // Rollover's first boundary precedes sealing the header. Its second
        // boundary follows the checked seal, before a new segment exists.
        let declared = if case == "before-rollover" { 0u32 } else { 512 };
        assert_eq!(&original["s-0.wav"][44..48], &declared.to_le_bytes());
        assert!(!take_path(path).join("s-1.wav").exists());

        let offer = read_prefix(path, 512, 0);
        assert_eq!(offer.evidence.generation, 3); // Origin and two ranges.
        assert_eq!(offer.evidence.segments, 1);
        assert_eq!(offer.evidence.damaged_at, None);
        assert_eq!(originals(path), original);
        println!("{case}: peak_queue=6656 confirmed=512 lost_queued=6144 (128 ms) gaps=0");
    }
}

#[test]
fn rollover_checkpoint_cannot_promote_an_unpublished_next_segment() {
    for (case, frames, generation, uncertain) in [
        ("stage-rollover-range", 512, 3, 2048),
        ("publish-rollover-range", 768, 4, 0),
    ] {
        let fixture = cut_fixture(case);
        let path = fixture.path();
        let original = originals(path);
        check_markers(&original["s-0.wav"], 1024, 1536);
        assert_eq!(original["s-1.wav"].len(), 56 + 8 * 256);
        assert_eq!(&original["s-1.wav"][44..48], &0u32.to_le_bytes());
        assert_eq!(
            original.contains_key("p-3"),
            case == "publish-rollover-range"
        );
        let offer = read_prefix(path, frames, uncertain);
        assert_eq!(offer.evidence.generation, generation);
        assert_eq!(offer.evidence.segments, 2);
        if uncertain != 0 {
            assert_eq!(
                offer.evidence.unverified,
                [Unverified {
                    segment: 1,
                    bytes: 56..2104
                }]
            );
        }
        assert_eq!(originals(path), original);
    }
}

#[test]
fn an_unpublished_first_range_has_no_verified_data() {
    let fixture = cut_fixture("stage-first-range");
    let path = fixture.path();
    let original = originals(path);
    assert_eq!(original["s-0.wav"].len(), 56 + 2048);
    assert!(original.keys().any(|name| name.starts_with(".staged-p-1-")));
    assert!(!original.contains_key("p-1"));
    let Scan::NoVerifiedData(evidence) = open_store(path).scan(registration().take).unwrap() else {
        panic!("staged first range must give an explicit empty outcome");
    };
    assert_eq!(evidence.status, Status::Interrupted);
    assert_eq!(evidence.origin, Some(1024));
    assert_eq!(evidence.generation, 1);
    assert!(evidence.extents.is_empty());
    assert_eq!(evidence.uncertain_bytes, 2048);
    assert_eq!(
        evidence.unverified,
        [Unverified {
            segment: 0,
            bytes: 56..2104
        }]
    );
    assert_eq!(originals(path), original);
}

#[test]
fn process_exit_on_both_sides_of_progress_publication() {
    for (case, expected, generation, uncertain) in
        [("stage-range", 256, 2, 2048), ("publish-range", 512, 3, 0)]
    {
        let fixture = cut_fixture(case);
        let path = fixture.path();
        let original = originals(path);
        assert!(original.keys().any(|name| name.starts_with(".staged-p-2-")));
        assert_eq!(original.contains_key("p-2"), case == "publish-range");
        assert_eq!(original["s-0.wav"].len(), 56 + 4096);
        let offer = read_prefix(path, expected, uncertain);
        assert_eq!(offer.evidence.generation, generation);
        assert_eq!(offer.evidence.damaged_at, None);
        if uncertain != 0 {
            assert_eq!(
                offer.evidence.unverified,
                [Unverified {
                    segment: 0,
                    bytes: 2104..4152
                }]
            );
        }
        let reopened_offer = pending(&open_store(path));
        assert_eq!(reopened_offer, offer);
        assert_eq!(originals(path), original);
        println!(
            "{case}: peak_queue=6656 last_acknowledged=256 frames_since_ack=6400 (133.333 ms) \
             recovered={expected} uncertain_bytes={uncertain} gaps=0"
        );
    }
}

#[test]
fn failed_progress_sync_keeps_acknowledged_and_surviving_generations_separate() {
    for (case, expected, generation, uncertain) in [
        ("stage-sync-error", 256, 2, 2048),
        ("directory-sync-error", 512, 3, 0),
    ] {
        let fixture = fixture();
        let path = fixture.path();
        process::ChildFixture::spawn(path, "writer", case).complete(0);
        let original = originals(path);
        let stage = &original[".staged-p-2-0"];
        assert_eq!(&stage[0..8], b"A5AR\x01\0\0\0");
        assert_eq!(
            u32::from_le_bytes(stage[8..12].try_into().unwrap()) as usize,
            stage.len() - 16
        );
        assert_eq!(
            crc32fast::hash(&stage[16..]),
            u32::from_le_bytes(stage[12..16].try_into().unwrap())
        );
        assert_eq!(original.contains_key("p-2"), case == "directory-sync-error");

        if case == "directory-sync-error" {
            let store = open_store(path).with_hooks(BlockSync(AtomicUsize::new(0)));
            assert!(matches!(
                store.scan(registration().take),
                Err(Error::Unknown(_))
            ));
            assert!(
                !fs::read_dir(take_path(path))
                    .unwrap()
                    .map(|entry| entry.unwrap())
                    .any(|entry| entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("recovered-"))
            );
        }
        let offer = read_prefix(path, expected, uncertain);
        assert_eq!(offer.evidence.generation, generation);
        assert_eq!(originals(path), original);
        println!(
            "{case}: failed_calls=1 attempted=512 media_synced=512 acknowledged=256 recovered={expected}"
        );
    }
}

struct BlockSync(AtomicUsize);

impl Hooks for BlockSync {
    fn check(&self, point: Point) -> io::Result<()> {
        // Registration, origin and the first range validate successfully. Fail
        // while re-establishing the second range's dependency synchronization.
        if point == Point::Reconcile && self.0.fetch_add(1, Ordering::Relaxed) == 4 {
            return Err(io::Error::other("second range reconciliation sync"));
        }
        Ok(())
    }
}

#[test]
fn torn_last_published_record_does_not_confirm_its_payload() {
    let fixture = cut_fixture("torn-range");
    let path = fixture.path();
    let original = originals(path);
    assert_eq!(original["p-2"].len(), 17);
    let offer = read_prefix(path, 256, 2048);
    assert_eq!(offer.evidence.generation, 2);
    assert_eq!(offer.evidence.damaged_at, Some(2));
    assert_eq!(
        offer.evidence.unverified,
        [Unverified {
            segment: 0,
            bytes: 2104..4152
        }]
    );
    assert_eq!(originals(path), original);
}

#[test]
fn stale_nonzero_header_does_not_limit_a_verified_prefix_or_confirm_an_unverified_tail() {
    for (case, confirmed, generation, uncertain_bytes) in [
        ("stale-confirmed", 48000, 13, 0),
        ("stale-tail", 16384, 5, 252928),
    ] {
        let fixture = cut_fixture(case);
        let path = fixture.path();
        let original = originals(path);
        let bytes = &original["s-0.wav"];
        assert_eq!(bytes.len(), 384056); // 48,000 physical full frames.
        let stale_end = 56 + 16384 * 8;
        check_markers(&bytes[..stale_end], 0, 16384);
        assert_eq!(
            &bytes[stale_end..stale_end + 8],
            &[131074.0f32.to_le_bytes(), 131073.0f32.to_le_bytes()].concat()
        );

        let offer = pending(&open_store(path));
        assert_eq!(offer.evidence.status, Status::Interrupted);
        assert_eq!(offer.evidence.origin, Some(0));
        assert_eq!(offer.evidence.generation, generation);
        assert_eq!(offer.evidence.segments, 1);
        assert_eq!(offer.evidence.uncertain_bytes, uncertain_bytes);
        assert_eq!(offer.evidence.damaged_at, None);
        assert_eq!(offer.evidence.extents.len(), 1);
        let extent = &offer.evidence.extents[0];
        assert_eq!(extent.device, 0..confirmed);
        assert_eq!(extent.source, 0..confirmed);
        assert_eq!(extent.project, 47904..47904 + confirmed as i64);
        assert_eq!(extent.file, Some(0..confirmed));
        check_markers(&fs::read(&offer.path).unwrap(), 0, confirmed as usize);
        if uncertain_bytes == 0 {
            assert!(offer.evidence.unverified.is_empty());
        } else {
            assert_eq!(
                offer.evidence.unverified,
                [Unverified {
                    segment: 0,
                    bytes: 131128..384056
                }]
            );
        }
        assert_eq!(originals(path), original);
        println!(
            "{case}: peak_queue=48000 raw_frames=48000 wav_declared=16384 recovered={confirmed} \
             uncertain_bytes={uncertain_bytes} frames_after_checkpoint={} duration_ms={:.3}",
            48000 - confirmed,
            (48000 - confirmed) as f64 / 48.0
        );
    }
}

#[test]
fn signed_fraction_and_zero_samples_survive_bit_for_bit() {
    let fixture = fixture();
    let path = fixture.path();
    process::ChildFixture::spawn(path, "writer", "fractions").complete(0);
    let original = originals(path);
    let offer = pending(&open_store(path));
    assert_eq!(
        offer.evidence.status,
        Status::Closed {
            at: 512,
            reason: Finish::Stopped
        }
    );
    assert_eq!(offer.evidence.uncertain_bytes, 0);
    assert_eq!(offer.evidence.extents.len(), 1);
    assert_eq!(offer.evidence.extents[0].device, 0..512);
    assert_eq!(offer.evidence.extents[0].project, 47904..48416);
    let bytes = fs::read(&offer.path).unwrap();
    let payload = check_wav(&bytes, 512);
    for (number, frame) in payload.iter().enumerate() {
        let bits = if number % 2 == 0 {
            [0xbec0_0000u32, 0x3e00_0000] // -0.375 and +0.125.
        } else {
            [0x8000_0000u32, 0] // -0.0 and +0.0.
        };
        assert_eq!(
            frame.as_slice(),
            [bits[0].to_le_bytes(), bits[1].to_le_bytes()].concat()
        );
    }
    assert_eq!(originals(path), original);
}

#[test]
fn nonzero_source_offset_and_corrected_placement_survive_reopen() {
    let fixture = cut_fixture("offset");
    let path = fixture.path();
    let original = originals(path);
    let offer = pending(&open_store(path));
    assert_eq!(offer.registration.offset, 256);
    assert_eq!(
        offer.evidence.status,
        Status::Closed {
            at: 7680,
            reason: Finish::Stopped
        }
    );
    assert_eq!(offer.evidence.origin, Some(1024));
    assert_eq!(offer.evidence.extents.len(), 1);
    let extent = &offer.evidence.extents[0];
    assert_eq!(extent.device, 1024..7680);
    assert_eq!(extent.source, 256..6912);
    assert_eq!(extent.project, 48160..54816);
    assert_eq!(extent.file, Some(0..6656));
    check_markers(&fs::read(&offer.path).unwrap(), 1024, 7680);
    assert_eq!(originals(path), original);
}

#[test]
fn process_exit_during_link_or_after_commit_preserves_one_attachment() {
    for (case, expected_offers) in [("before-link", 1), ("after-link", 0)] {
        let fixture = fixture();
        let path = fixture.path();
        process::ChildFixture::spawn(path, "writer", "close").exit_at_cut(CLOSE_CUT);
        let original = originals(path);
        process::ChildFixture::spawn(path, "decider", case).exit_at_cut(case);
        assert_eq!(take_path(path).join("d-1").is_file(), case == "after-link");
        assert_eq!(
            take_path(path).join(".staged-d-1-0").is_file(),
            case == "before-link"
        );

        let store = open_store(path);
        let mut offers = 0;
        let receipts: Vec<_> = (0..2)
            .map(|_| match store.scan(registration().take).unwrap() {
                Scan::Pending(offer) => {
                    offers += 1;
                    store.decide(&offer, ATTACH, Choice::Attach).unwrap()
                }
                Scan::Resolved(receipt) => receipt,
                other => panic!("missing recoverable decision: {other:?}"),
            })
            .collect();
        assert_eq!(offers, expected_offers);
        assert_eq!(receipts[0], receipts[1]);
        let receipt = &receipts[0];
        check_closed(&receipt.offer);
        assert_eq!(receipt.operation, ATTACH);
        assert_eq!(receipt.generation, 1);
        assert_eq!(receipt.disposition, Disposition::Attached);
        assert!(take_path(path).join("d-1").is_file());
        assert!(!take_path(path).join("d-2").exists());

        let undo = store.undo(receipt, 32).unwrap();
        assert_eq!(undo.disposition, Disposition::Unplaced);
        let store = open_store(path);
        let retried = store
            .decide(&receipt.offer, ATTACH, Choice::Attach)
            .unwrap();
        assert_eq!(&retried, receipt);
        assert_eq!(
            store.scan(registration().take).unwrap(),
            Scan::Resolved(undo)
        );
        assert_eq!(originals(path), original);
        println!("{case}: offers={offers} receipts=1 before Undo; current=Unplaced");
    }
}

fn fixture() -> Temp {
    let fixture = Temp::new();
    fs::create_dir(fixture.path().join("store")).unwrap();
    fixture
}

fn cut_fixture(case: &str) -> Temp {
    let fixture = fixture();
    process::ChildFixture::spawn(fixture.path(), "writer", case).exit_at_cut(case);
    fixture
}

fn read_prefix(path: &Path, frames: u64, uncertain_bytes: u64) -> Offer {
    let offer = pending(&open_store(path));
    assert_eq!(offer.evidence.origin, Some(1024));
    assert_eq!(offer.evidence.status, Status::Interrupted);
    assert_eq!(offer.evidence.uncertain_bytes, uncertain_bytes);
    assert_eq!(offer.evidence.extents.len(), 1);
    let extent = &offer.evidence.extents[0];
    assert_eq!(extent.device, 1024..1024 + frames);
    assert_eq!(extent.source, 0..frames);
    assert_eq!(extent.project, 47904..47904 + frames as i64);
    assert_eq!(extent.file, Some(0..frames));
    check_markers(
        &fs::read(&offer.path).unwrap(),
        1024,
        1024 + frames as usize,
    );
    offer
}

pub(super) fn run_child(case: &str, path: &Path) {
    let target = match case {
        "registered" => Some((Point::Committed(Record::Registration), 1)),
        "pending-aggregate" => Some((Point::BeforeRead, 3)),
        "before-rollover" => Some((Point::BeforeRollover, 1)),
        "after-rollover" => Some((Point::Rollover, 1)),
        "stage-first-range" => Some((Point::Stage(Record::Range), 1)),
        "stage-range" | "stage-sync-error" => Some((Point::Stage(Record::Range), 2)),
        "stage-rollover-range" => Some((Point::Stage(Record::Range), 3)),
        "publish-rollover-range" => Some((Point::Directory(Record::Range), 3)),
        "publish-range" | "torn-range" | "directory-sync-error" => {
            Some((Point::Directory(Record::Range), 2))
        }
        "stale-confirmed" => Some((Point::Committed(Record::Range), 12)),
        "stale-tail" => Some((Point::Stage(Record::Range), 5)),
        "close" | "offset" => Some((Point::Committed(Record::Closed), 1)),
        "fractions" => None,
        "before-link" | "after-link" => {
            let point = if case == "before-link" {
                Point::Publish(Record::Decision)
            } else {
                Point::Committed(Record::Decision)
            };
            let store = open_store(path).with_hooks(Cut {
                case: case.to_owned(),
                take: take_path(path),
                target: Some((point, 1)),
                visited: AtomicUsize::new(0),
                read: Arc::default(),
            });
            let offer = pending(&store);
            check_closed(&offer);
            let result = store.decide(&offer, ATTACH, Choice::Attach);
            panic!("decision returned before interruption: {result:?}");
        }
        _ => panic!("unknown recovery child action {case}"),
    };

    let mut device = setup();
    let mut reg = registration();
    let (first, frames, read) = match case {
        "stale-confirmed" | "stale-tail" => {
            device.queue_frames = 65536;
            reg.segment_frames = 65536;
            (0, 48000, 4096)
        }
        "pending-aggregate" => {
            reg.segment_frames = 8192;
            (0, 512, 4096)
        }
        "offset" => {
            reg.offset = 256;
            (1024, 6656, 256)
        }
        "stage-sync-error" | "directory-sync-error" => (1024, 768, 256),
        "fractions" => (0, 512, 256),
        _ => (1024, 6656, 256),
    };

    let gate = Arc::default();
    let store = open_store(path).with_hooks(Cut {
        case: case.to_owned(),
        take: take_path(path),
        target,
        visited: AtomicUsize::new(0),
        read: Arc::clone(&gate),
    });
    let mut recorder = Recorder::prepare(device).unwrap();
    for at in (0..first).step_by(PERIOD) {
        assert_eq!(present(&mut recorder, at, PERIOD), Capture::NoTake);
    }
    recorder.arm(&store, reg, read).unwrap();
    for at in (first..first + frames).step_by(PERIOD) {
        let size = PERIOD.min(first + frames - at);
        let capture = if case == "fractions" {
            present_fractions(&mut recorder, at)
        } else {
            present(&mut recorder, at, size)
        };
        assert_eq!(capture, Capture::Admitted);
    }
    if case != "pending-aggregate" {
        assert_eq!(recorder.stop().unwrap(), Stop::Ending);
        assert_eq!(
            present(&mut recorder, first + frames, PERIOD),
            Capture::NoTake
        );
    }
    let counters = recorder.counters();
    assert_eq!(counters.admitted_frames, frames as u64);
    assert_eq!(counters.dropped_frames, 0);
    let (released, wake) = &*gate;
    *released.lock().unwrap() = true;
    wake.notify_one();
    let result = recorder.join();
    if matches!(case, "stage-sync-error" | "directory-sync-error") {
        let report = result.unwrap();
        if case == "stage-sync-error" {
            assert!(matches!(report.error, Some(Error::Io(error)) if error.to_string() == case));
        } else {
            assert!(matches!(
                report.error,
                Some(Error::Unknown("published record directory sync"))
            ));
        }
        assert!(report.cleanup_error.is_none());
        assert_eq!(report.stats.attempted_frames, 512);
        assert_eq!(report.stats.written_bytes, 4096);
        assert_eq!(report.stats.sync_confirmed_frames, 512);
        assert_eq!(report.stats.confirmed_frames, 256);
        assert_eq!(report.discarded, vec![1280..1792]);
        assert_eq!(report.end, Some((1792, Finish::Stopped)));
        return;
    }
    assert!(
        target.is_none(),
        "writer returned before interruption: {result:?}"
    );
    let report = result.unwrap();
    assert!(report.error.is_none(), "{report:?}");
    assert_eq!(report.stats.confirmed_frames, frames as u64);
    assert_eq!(report.end, Some((512, Finish::Stopped)));
}

fn present_fractions(recorder: &mut Recorder, first: usize) -> Capture {
    let inputs: [[f32; PERIOD]; 6] = std::array::from_fn(|channel| {
        std::array::from_fn(|frame| match (channel, (first + frame) % 2) {
            (0, 0) => 0.125,
            (1, 0) => -0.375,
            (1, _) => -0.0,
            _ => 0.0,
        })
    });
    let mut monitor = [0.0; PERIOD];
    let Report::Period(period) = recorder.callback().unwrap().period(
        first as u64,
        PERIOD,
        &inputs.each_ref().map(<[_; PERIOD]>::as_slice),
        &mut [&mut monitor],
    ) else {
        panic!("generated fractional input refused");
    };
    period.capture
}

struct Cut {
    case: String,
    take: PathBuf,
    target: Option<(Point, usize)>,
    visited: AtomicUsize,
    read: Arc<(Mutex<bool>, Condvar)>,
}

impl Hooks for Cut {
    fn checkpoint_frames(&self) -> usize {
        match self.case.as_str() {
            "stale-confirmed" | "stale-tail" | "pending-aggregate" => 4096,
            _ => PERIOD,
        }
    }

    fn check(&self, point: Point) -> io::Result<()> {
        if point == Point::BeforeRead {
            let (released, wake) = &*self.read;
            let (released, _) = wake
                .wait_timeout_while(
                    released.lock().unwrap(),
                    Duration::from_secs(20),
                    |released| !*released,
                )
                .unwrap();
            assert!(*released, "capture producer failed to release reader");
        }
        if let Some((target, visit)) = self.target
            && point == target
            && self.visited.fetch_add(1, Ordering::Relaxed) + 1 == visit
        {
            match self.case.as_str() {
                "torn-range" => OpenOptions::new()
                    .write(true)
                    .open(self.take.join("p-2"))?
                    .set_len(17)?,
                "stale-confirmed" => self.stale_header(false)?,
                "stale-tail" => self.stale_header(true)?,
                _ => {}
            }
            if matches!(
                self.case.as_str(),
                "stage-sync-error" | "directory-sync-error"
            ) {
                return Err(io::Error::other(self.case.clone()));
            }
            process::interrupt(if self.case == "close" {
                CLOSE_CUT
            } else {
                &self.case
            });
        }
        Ok(())
    }
}

impl Cut {
    fn stale_header(&self, add_tail: bool) -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .open(self.take.join("s-0.wav"))?;
        let physical_end = file.seek(SeekFrom::End(0))?;
        if add_tail {
            // Simulate an interrupted write leaving a physical suffix beyond
            // both the complete staged checkpoint and the committed prefix.
            // These deliberately injected bytes receive no journal record.
            assert_eq!(physical_end, 56 + 20480 * 8);
            for device in 20480..48000 {
                for input in [2, 1] {
                    file.write_all(&((8 * device + input) as f32).to_le_bytes())?;
                }
            }
        } else {
            assert_eq!(physical_end, 56 + 48000 * 8);
        }
        for (offset, value) in [(4, 48u32 + 16384 * 8), (44, 16384), (52, 16384 * 8)] {
            file.seek(SeekFrom::Start(offset))?;
            file.write_all(&value.to_le_bytes())?;
        }
        Ok(())
    }
}
