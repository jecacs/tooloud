mod common;
#[path = "lifecycle/fixture.rs"]
mod fixture;

use std::io;

use common::{Temp, registration, setup};
use fixture::{DEADLINE, Gate, admit, check_bits, empty, offer, period, wait_fault};
use librecompose_audio_handoff::{ArmError, Capture, Epoch, Stop};
use librecompose_capture::{Error, Finish, Hooks, Point, Record, Recorder, Status, Store};

#[test]
fn full_queue_keeps_numbered_ranges_and_preserves_the_gap_in_placement() {
    let temp = Temp::new();
    let reg = registration();
    let (gate, observed, release) = Gate::new(Point::BeforeRead, 3);
    let store = Store::new(temp.path(), reg.lineage).with_hooks(gate);
    let mut setup = setup();
    setup.queue_frames = 1024;
    let mut rec = Recorder::prepare(setup).unwrap();
    rec.arm(&store, reg.clone(), 256).unwrap();

    assert_eq!(observed.recv_timeout(DEADLINE).unwrap(), 1);
    for index in 0..4 {
        admit(&mut rec, index);
    }
    for index in 4..6 {
        assert_eq!(period(&mut rec, index).capture, Capture::Full);
    }
    assert_eq!(rec.counters().admitted_frames, 1024);
    release.send(()).unwrap(); // Began
    assert_eq!(observed.recv_timeout(DEADLINE).unwrap(), 2);
    release.send(()).unwrap(); // 256 frames
    assert_eq!(observed.recv_timeout(DEADLINE).unwrap(), 3);
    admit(&mut rec, 6);
    assert_eq!(rec.stop().unwrap(), Stop::Ending);
    assert_eq!(period(&mut rec, 7).capture, Capture::NoTake);
    release.send(()).unwrap();

    let report = rec.join().unwrap();
    assert!(report.error.is_none());
    assert!(!report.is_complete());
    assert_eq!(report.end, Some((1792, Finish::Stopped)));
    assert_eq!(report.stats.confirmed_frames, 1280);
    assert_eq!((report.gap_events, report.gap_frames), (1, 512));
    assert_eq!(report.gaps, vec![1024..1536]);
    assert_eq!(rec.counters().admitted_frames, 1280);
    assert_eq!(rec.counters().dropped_frames, 512);
    assert!(report.discarded.is_empty());

    let recovered = offer(&store, reg.take);
    let spans = &recovered.evidence.extents;
    assert_eq!(spans.len(), 3);
    assert_eq!(spans[0].device, 0..1024);
    assert_eq!(spans[1].device, 1024..1536);
    assert_eq!(spans[1].source, 1024..1536);
    assert_eq!(spans[1].project, 48928..49440);
    assert_eq!(spans[1].file, None);
    assert_eq!(spans[2].device, 1536..1792);
    assert_eq!(spans[2].project, 49440..49696);
    assert_eq!(spans[2].file, Some(1024..1280));
    check_bits(&recovered.path, [0..1024, 1536..1792]);
    println!("full queue peak=1024 admitted=1280 dropped=512 gaps=1 end=1792:Stopped");
}

#[test]
fn paused_write_consumes_one_period_before_the_queue_fills() {
    let temp = Temp::new();
    let reg = registration();
    let (gate, observed, release) = Gate::new(Point::MediaWrite, 1);
    let store = Store::new(temp.path(), reg.lineage).with_hooks(gate);
    let mut setup = setup();
    setup.queue_frames = 1024;
    let mut rec = Recorder::prepare(setup).unwrap();
    rec.arm(&store, reg.clone(), 256).unwrap();
    admit(&mut rec, 0);
    assert_eq!(observed.recv_timeout(DEADLINE).unwrap(), 1);
    assert!(matches!(store.scan(reg.take), Err(Error::Busy)));
    for index in 1..5 {
        admit(&mut rec, index);
    }
    assert_eq!(period(&mut rec, 5).capture, Capture::Full);
    assert_eq!(rec.stop().unwrap(), Stop::Ending);
    assert_eq!(period(&mut rec, 6).capture, Capture::NoTake);
    release.send(()).unwrap();

    let report = rec.join().unwrap();
    assert!(report.error.is_none());
    assert!(!report.is_complete());
    assert_eq!(report.end, Some((1536, Finish::Stopped)));
    assert_eq!(report.stats.confirmed_frames, 1280);
    assert_eq!((report.gap_events, report.gap_frames), (1, 256));
    assert_eq!(report.gaps, vec![1280..1536]);
    assert_eq!(rec.counters().admitted_frames, 1280);
    assert_eq!(rec.counters().dropped_frames, 256);
    let recovered = offer(&store, reg.take);
    assert_eq!(recovered.evidence.extents[0].device, 0..1280);
    assert_eq!(recovered.evidence.extents[1].device, 1280..1536);
    assert_eq!(recovered.evidence.extents[1].file, None);
    check_bits(&recovered.path, std::iter::once(0..1280));
    println!("stalled write peak=1024 admitted=1280 dropped=256 gaps=1 end=1536:Stopped");
}

struct Fail(Point);

impl Hooks for Fail {
    fn check(&self, point: Point) -> io::Result<()> {
        if point == self.0 {
            return Err(io::Error::other("injected fixture failure"));
        }
        Ok(())
    }
}

#[test]
fn registration_stage_failure_or_uncertain_ack_cannot_admit_input() {
    for fault in [
        Point::Stage(Record::Registration),
        Point::Directory(Record::Registration),
        Point::Registered,
    ] {
        let temp = Temp::new();
        let reg = registration();
        let ordinary = Store::new(temp.path(), reg.lineage);
        let store = ordinary.clone().with_hooks(Fail(fault));
        let mut rec = Recorder::prepare(setup()).unwrap();
        let armed = rec.arm(&store, reg.clone(), 256);
        if matches!(fault, Point::Stage(_)) {
            assert!(matches!(armed, Err(Error::Io(_))), "{fault:?}");
        } else {
            assert!(matches!(armed, Err(Error::Unknown(_))), "{fault:?}");
            empty(&ordinary, reg.take, Status::Interrupted);
        }
        assert_eq!(period(&mut rec, 0).capture, Capture::NoTake);
        assert!(matches!(rec.arm(&ordinary, reg, 256), Err(Error::Conflict)));
        assert_eq!(period(&mut rec, 1).capture, Capture::NoTake);
    }
}

#[test]
fn control_refusal_is_a_terminal_never_started_registration() {
    let temp = Temp::new();
    let mut reg = registration();
    let store = Store::new(temp.path(), reg.lineage);
    let mut rec = Recorder::prepare(setup()).unwrap();
    reg.inputs = vec![6];
    assert!(matches!(
        rec.arm(&store, reg.clone(), 256),
        Err(Error::Arm(ArmError::UnknownInput(6)))
    ));
    assert_eq!(period(&mut rec, 0).capture, Capture::NoTake);
    empty(&store, reg.take, Status::Cancelled);

    reg.take += 100;
    reg.source += 100;
    reg.inputs = vec![1, 0];
    rec.arm(&store, reg, 256).unwrap();
    admit(&mut rec, 1);
    assert_eq!(rec.stop().unwrap(), Stop::Ending);
    assert_eq!(period(&mut rec, 2).capture, Capture::NoTake);
    assert!(rec.join().unwrap().is_complete());
}

#[test]
fn acknowledged_cancel_reports_no_start_and_blocks_duplicate_admission() {
    let temp = Temp::new();
    let mut reg = registration();
    let store = Store::new(temp.path(), reg.lineage);
    let mut rec = Recorder::prepare(setup()).unwrap();
    rec.arm(&store, reg.clone(), 256).unwrap();
    assert!(matches!(
        rec.arm(&store, reg.clone(), 256),
        Err(Error::Busy)
    ));
    assert_eq!(rec.stop().unwrap(), Stop::Cancelled);
    assert_eq!(period(&mut rec, 0).capture, Capture::NoTake);
    let report = rec.join().unwrap();
    assert!(report.error.is_none());
    assert_eq!((report.origin, report.end), (None, None));
    assert_eq!(report.stats.confirmed_frames, 0);
    empty(&store, reg.take, Status::Cancelled);
    reg.placement += 1;
    assert!(matches!(rec.arm(&store, reg, 256), Err(Error::Conflict)));
    assert_eq!(period(&mut rec, 1).capture, Capture::NoTake);
}

#[test]
fn reader_fault_can_request_and_record_pre_start_cancellation() {
    let temp = Temp::new();
    let reg = registration();
    let ordinary = Store::new(temp.path(), reg.lineage);
    let store = ordinary.clone().with_hooks(Fail(Point::BeforeRead));
    let mut rec = Recorder::prepare(setup()).unwrap();
    rec.arm(&store, reg.clone(), 256).unwrap();
    wait_fault(&rec);
    assert_eq!(period(&mut rec, 0).capture, Capture::NoTake);
    let report = rec.join().unwrap();
    assert!(matches!(report.error, Some(Error::Io(_))));
    assert!(report.cleanup_error.is_none());
    assert_eq!((report.origin, report.end), (None, None));
    empty(&ordinary, reg.take, Status::Cancelled);
}

#[test]
fn closed_device_has_an_explicit_terminal_status_with_or_without_a_start() {
    for started in [false, true] {
        let temp = Temp::new();
        let mut reg = registration();
        let store = Store::new(temp.path(), reg.lineage);
        let mut rec = Recorder::prepare(setup()).unwrap();
        rec.arm(&store, reg.clone(), 256).unwrap();
        if started {
            admit(&mut rec, 0);
        }
        rec.close();
        let report = rec.join().unwrap();
        assert!(report.error.is_none());
        if started {
            assert_eq!(report.origin, Some(0));
            assert_eq!(report.end, Some((256, Finish::DeviceStopped)));
            assert_eq!(report.stats.confirmed_frames, 256);
        } else {
            assert_eq!((report.origin, report.end), (None, None));
            empty(&store, reg.take, Status::Cancelled);
        }
        reg.take += 100;
        reg.source += 100;
        assert!(matches!(
            rec.arm(&store, reg.clone(), 256),
            Err(Error::Arm(ArmError::DeviceStopped))
        ));
        empty(&store, reg.take, Status::Cancelled);

        reg.take += 100;
        reg.source += 100;
        reg.epoch = 8;
        let mut setup = setup();
        setup.epoch = Epoch(8);
        let mut fresh = Recorder::prepare(setup).unwrap();
        fresh.arm(&store, reg, 256).unwrap();
        admit(&mut fresh, 0);
        fresh.close();
        assert!(fresh.join().unwrap().is_complete());
    }
}

#[test]
fn lease_ends_at_the_exclusive_bound_and_releases_the_next_take() {
    let temp = Temp::new();
    let mut reg = registration();
    let store = Store::new(temp.path(), reg.lineage);
    let mut setup = setup();
    setup.lease = 512;
    let mut rec = Recorder::prepare(setup).unwrap();
    rec.arm(&store, reg.clone(), 256).unwrap();
    admit(&mut rec, 0);
    admit(&mut rec, 1);
    assert_eq!(period(&mut rec, 2).capture, Capture::NoTake);
    let report = rec.join().unwrap();
    assert_eq!(report.end, Some((512, Finish::LeaseRanOut)));
    assert_eq!(report.stats.confirmed_frames, 512);
    assert!(report.is_complete());
    check_bits(&offer(&store, reg.take).path, std::iter::once(0..512));

    reg.take += 100;
    reg.source += 100;
    rec.arm(&store, reg, 256).unwrap();
    admit(&mut rec, 3);
    rec.close();
    assert!(rec.join().unwrap().is_complete());
}

#[test]
fn period_crossing_the_first_lease_bound_produces_a_started_take_with_no_media() {
    let temp = Temp::new();
    let reg = registration();
    let store = Store::new(temp.path(), reg.lineage);
    let mut setup = setup();
    setup.lease = 255;
    let mut rec = Recorder::prepare(setup).unwrap();
    rec.arm(&store, reg.clone(), 256).unwrap();
    assert_eq!(period(&mut rec, 0).capture, Capture::NoTake);
    let report = rec.join().unwrap();
    assert!(report.error.is_none());
    assert_eq!(report.origin, Some(0));
    assert_eq!(report.end, Some((0, Finish::LeaseRanOut)));
    assert_eq!(report.stats.confirmed_frames, 0);
    assert!(!report.is_complete());
    empty(
        &store,
        reg.take,
        Status::Closed {
            at: 0,
            reason: Finish::LeaseRanOut,
        },
    );
}
