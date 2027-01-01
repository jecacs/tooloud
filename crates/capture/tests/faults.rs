mod common;
#[path = "lifecycle/fixture.rs"]
mod fixture;

use std::fs::File;
use std::io::{self, ErrorKind, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{Temp, registration, setup};
use fixture::{DEADLINE, Gate, admit, check_bits, empty, offer, period, wait_fault};
use librecompose_audio_handoff::{Capture, Stop};
use librecompose_capture::{Error, Finish, Hooks, Point, Recorder, Status, Store};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    Short,
    Zero,
    Interrupted,
    Partial,
    DiskFull,
    Sync,
    Close,
}

struct Fault {
    failure: Failure,
    gate: Gate,
    write_from: usize,
    writes: Arc<AtomicUsize>,
    syncs: AtomicUsize,
    closes: Arc<AtomicUsize>,
}

impl Hooks for Fault {
    fn checkpoint_frames(&self) -> usize {
        self.gate.checkpoint_frames()
    }

    fn check(&self, point: Point) -> io::Result<()> {
        self.gate.check(point)?;
        if point == Point::MediaSync
            && self.syncs.fetch_add(1, Ordering::Relaxed) == 1
            && self.failure == Failure::Sync
        {
            return Err(io::Error::other("injected media sync failure"));
        }
        if point == Point::MediaClose {
            self.closes.fetch_add(1, Ordering::Relaxed);
            if self.failure == Failure::Close {
                return Err(io::Error::other("injected checked close failure"));
            }
        }
        Ok(())
    }

    fn write(&self, file: &mut File, data: &[u8]) -> io::Result<usize> {
        let n = self.writes.fetch_add(1, Ordering::Relaxed);
        if n < self.write_from {
            return file.write(data);
        }
        match self.failure {
            Failure::Short if n == self.write_from => file.write(&data[..7]),
            Failure::Zero => Ok(0),
            Failure::Interrupted => Err(ErrorKind::Interrupted.into()),
            Failure::Partial if n == self.write_from => file.write(&data[..5]),
            Failure::Partial | Failure::DiskFull => {
                Err(io::Error::from_raw_os_error(nix::libc::ENOSPC))
            }
            Failure::Short | Failure::Sync | Failure::Close => file.write(data),
        }
    }
}

fn exercise(failure: Failure, confirmed: u64, written: u64, calls: usize, uncertain: u64) {
    let temp = Temp::new();
    let mut reg = registration();
    let ordinary = Store::new(temp.path(), reg.lineage);
    let writes = Arc::new(AtomicUsize::new(0));
    let closes = Arc::new(AtomicUsize::new(0));
    let (gate, arrived, release) = Gate::new(Point::MediaWrite, 2);
    let store = ordinary.clone().with_hooks(Fault {
        failure,
        gate: gate.with_checkpoint_frames(256),
        write_from: 1,
        writes: Arc::clone(&writes),
        syncs: AtomicUsize::new(0),
        closes: Arc::clone(&closes),
    });
    let mut rec = Recorder::prepare(setup()).unwrap();
    rec.arm(&store, reg.clone(), 256).unwrap();
    admit(&mut rec, 0);
    assert_eq!(arrived.recv_timeout(DEADLINE).unwrap(), 1);
    release.send(()).unwrap();
    admit(&mut rec, 1);
    assert_eq!(arrived.recv_timeout(DEADLINE).unwrap(), 2);

    let media_failure = !matches!(failure, Failure::Short | Failure::Close);
    let last = if media_failure {
        // Already queued when the fault requests Stop. This additional period
        // must drain as explicit loss, without another attempt at media I/O.
        admit(&mut rec, 2);
        release.send(()).unwrap();
        wait_fault(&rec);
        3
    } else {
        release.send(()).unwrap();
        assert_eq!(rec.stop().unwrap(), Stop::Ending);
        2
    };
    assert_eq!(period(&mut rec, last).capture, Capture::NoTake);
    let report = rec.join().unwrap();
    assert_eq!(report.end, Some((last * 256, Finish::Stopped)));
    assert_eq!(report.stats.attempted_frames, 512);
    assert_eq!(report.stats.confirmed_frames, confirmed);
    assert_eq!(report.stats.sync_confirmed_frames, confirmed);
    assert_eq!(report.stats.written_bytes, written);
    assert_eq!(writes.load(Ordering::Relaxed), calls);
    assert_eq!(closes.load(Ordering::Relaxed), 1);
    assert!(report.cleanup_error.is_none());

    if failure == Failure::Short {
        assert!(report.error.is_none());
        assert!(report.is_complete());
    } else {
        let Some(Error::Io(error)) = &report.error else {
            panic!("{report:?}")
        };
        match failure {
            Failure::Zero => assert_eq!(error.kind(), ErrorKind::WriteZero),
            Failure::Interrupted => assert_eq!(error.kind(), ErrorKind::Interrupted),
            Failure::Partial | Failure::DiskFull => {
                assert_eq!(error.raw_os_error(), Some(nix::libc::ENOSPC))
            }
            Failure::Sync | Failure::Close => assert_eq!(error.kind(), ErrorKind::Other),
            Failure::Short => unreachable!(),
        }
        assert!(!report.is_complete());
    }
    if media_failure {
        assert_eq!(report.discarded, vec![256..768]);
    } else {
        assert!(report.discarded.is_empty());
    }
    let recovered = offer(&ordinary, reg.take);
    let expected_status = if failure == Failure::Short {
        Status::Closed {
            at: 512,
            reason: Finish::Stopped,
        }
    } else {
        Status::Interrupted
    };
    assert_eq!(recovered.evidence.status, expected_status);
    assert_eq!(recovered.evidence.extents.len(), 1);
    assert_eq!(recovered.evidence.extents[0].device, 0..confirmed);
    assert_eq!(recovered.evidence.uncertain_bytes, uncertain);
    check_bits(&recovered.path, std::iter::once(0..confirmed));

    // Reuse the same consumer for a distinct, healthy and releasable take.
    reg.take += 100;
    reg.source += 100;
    rec.arm(&ordinary, reg.clone(), 256).unwrap();
    admit(&mut rec, last + 1);
    rec.close();
    let later = rec.join().unwrap();
    assert!(later.is_complete());
    assert_eq!(later.end, Some(((last + 2) * 256, Finish::DeviceStopped)));
    assert_eq!(later.stats.confirmed_frames, 256);
    println!(
        "{failure:?}: {calls} payload calls, {written} bytes written, {confirmed} confirmed frames, {uncertain} uncertain bytes, {report:?}"
    );
}

#[test]
fn short_write_confirms_full_interleaved_frames_after_the_retry() {
    exercise(Failure::Short, 512, 4096, 3, 0);
}

#[test]
fn zero_progress_is_a_fault_and_does_not_spin() {
    exercise(Failure::Zero, 256, 2048, 2, 0);
}

#[test]
fn interrupted_writes_exhaust_the_retry_bound() {
    exercise(Failure::Interrupted, 256, 2048, 10, 0);
}

#[test]
fn partial_multichannel_frame_remains_physically_present_but_unverified() {
    exercise(Failure::Partial, 256, 2053, 3, 5);
}

#[test]
fn disk_full_is_reported_without_consuming_the_host_filesystem() {
    exercise(Failure::DiskFull, 256, 2048, 2, 0);
}

#[test]
fn failed_media_sync_does_not_confirm_complete_but_unsynced_frames() {
    exercise(Failure::Sync, 256, 4096, 2, 2048);
}

#[test]
fn a_failed_final_close_leaves_confirmed_ranges_without_a_closed_marker() {
    exercise(Failure::Close, 512, 4096, 2, 0);
}

#[test]
fn failing_the_first_media_write_returns_an_explicit_empty_recovery() {
    let temp = Temp::new();
    let reg = registration();
    let ordinary = Store::new(temp.path(), reg.lineage);
    let (gate, _, _) = Gate::new(Point::MediaWrite, 0);
    let store = ordinary.clone().with_hooks(Fault {
        failure: Failure::Zero,
        gate: gate.with_checkpoint_frames(256),
        write_from: 0,
        writes: Arc::new(AtomicUsize::new(0)),
        syncs: AtomicUsize::new(0),
        closes: Arc::new(AtomicUsize::new(0)),
    });
    let mut rec = Recorder::prepare(setup()).unwrap();
    rec.arm(&store, reg.clone(), 256).unwrap();
    admit(&mut rec, 0);
    wait_fault(&rec);
    assert_eq!(period(&mut rec, 1).capture, Capture::NoTake);
    let report = rec.join().unwrap();
    assert_eq!(report.end, Some((256, Finish::Stopped)));
    assert_eq!(report.stats.confirmed_frames, 0);
    assert_eq!(report.discarded, vec![0..256]);
    empty(&ordinary, reg.take, Status::Interrupted);
}

#[test]
fn failure_flushing_the_next_segment_keeps_the_previous_checkpoint() {
    let temp = Temp::new();
    let mut reg = registration();
    let ordinary = Store::new(temp.path(), reg.lineage);
    let writes = Arc::new(AtomicUsize::new(0));
    let (gate, arrived, release) = Gate::new(Point::BeforeRead, 1);
    let store = ordinary.clone().with_hooks(Fault {
        failure: Failure::DiskFull,
        gate: gate.with_checkpoint_frames(512),
        write_from: 1,
        writes: Arc::clone(&writes),
        syncs: AtomicUsize::new(0),
        closes: Arc::new(AtomicUsize::new(0)),
    });
    let mut rec = Recorder::prepare(setup()).unwrap();
    rec.arm(&store, reg.clone(), 4096).unwrap();
    assert_eq!(arrived.recv_timeout(DEADLINE).unwrap(), 1);
    for index in 0..3 {
        admit(&mut rec, index);
    }
    assert_eq!(rec.stop().unwrap(), Stop::Ending);
    release.send(()).unwrap();
    assert_eq!(period(&mut rec, 3).capture, Capture::NoTake);

    let report = rec.join().unwrap();
    assert_eq!(report.end, Some((768, Finish::Stopped)));
    assert_eq!(report.stats.rollovers, 1);
    assert_eq!(report.stats.attempted_frames, 768);
    assert_eq!(report.stats.written_bytes, 4096);
    assert_eq!(report.stats.confirmed_frames, 512);
    assert_eq!(report.discarded, vec![512..768]);
    assert_eq!(writes.load(Ordering::Relaxed), 2);
    assert!(
        matches!(report.error, Some(Error::Io(error)) if error.raw_os_error() == Some(nix::libc::ENOSPC))
    );
    assert!(report.cleanup_error.is_none());

    let recovered = offer(&ordinary, reg.take);
    assert_eq!(recovered.evidence.status, Status::Interrupted);
    assert_eq!(recovered.evidence.extents.len(), 1);
    assert_eq!(recovered.evidence.extents[0].device, 0..512);
    check_bits(&recovered.path, std::iter::once(0..512));

    reg.take += 100;
    reg.source += 100;
    rec.arm(&ordinary, reg, 256).unwrap();
    admit(&mut rec, 4);
    rec.close();
    assert!(rec.join().unwrap().is_complete());
}
