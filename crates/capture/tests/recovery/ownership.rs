use std::env;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use librecompose_audio_handoff::Stop;
use librecompose_capture::{Hooks, Point};

use super::{
    Capture, Choice, Error, Finish, PERIOD, Recorder, Scan, Status, Store, Temp, check_markers,
    present, process, registration, setup,
};

#[test]
fn relative_store_is_bound_before_arm_and_failed_resolution_stays_failed() {
    let fixture = Temp::new();
    process::ChildFixture::spawn(fixture.path(), "root-owner", "bound-store-root").complete(0);
}

struct LeaveRegistration;

impl Hooks for LeaveRegistration {
    fn check(&self, point: Point) -> io::Result<()> {
        if point == Point::Registered {
            return Err(io::Error::other("stop after confirming registration"));
        }
        Ok(())
    }
}

pub(super) fn verify_bound_root(path: &Path) {
    let path = path.canonicalize().unwrap();
    let reg = registration();
    let root_a = path.join("a/store");
    let root_b = path.join("b/store");
    fs::create_dir_all(&root_a).unwrap();
    fs::create_dir_all(&root_b).unwrap();
    let store_b = Store::new(&root_b, reg.lineage);
    let interrupted = store_b.clone().with_hooks(LeaveRegistration);
    let mut recorder = Recorder::prepare(setup()).unwrap();
    assert!(matches!(
        recorder.arm(&interrupted, reg.clone(), PERIOD),
        Err(Error::Unknown(
            "registration confirmed without an acknowledgment"
        ))
    ));
    let b_registration = root_b.join("take-11/registration");
    let b_reservation = root_b.join("take-11/source-reservation");
    let registration_bytes = fs::read(&b_registration).unwrap();
    let reservation_bytes = fs::read(&b_reservation).unwrap();
    let b_scan = store_b.scan(reg.take).unwrap();
    assert!(matches!(&b_scan, Scan::NoVerifiedData(e) if e.status == Status::Interrupted));

    env::set_current_dir(path.join("a")).unwrap();
    let bound = Store::new("store", reg.lineage);
    let missing = Store::new("missing", reg.lineage);
    env::set_current_dir(path.join("b")).unwrap();
    fs::create_dir("missing").unwrap();
    assert!(matches!(
        recorder.arm(&missing, reg.clone(), PERIOD),
        Err(Error::Io(error)) if error.kind() == io::ErrorKind::NotFound
    ));
    assert!(matches!(
        missing.clone().scan(reg.take),
        Err(Error::Io(error)) if error.kind() == io::ErrorKind::NotFound
    ));
    assert!(!Path::new("missing/.capture.lock").exists());
    recorder.arm(&bound.clone(), reg.clone(), PERIOD).unwrap();
    let reopen = Store::new(&root_a, reg.lineage);
    assert!(matches!(reopen.scan(reg.take), Err(Error::Busy)));
    assert_eq!(present(&mut recorder, 0, PERIOD), Capture::Admitted);
    assert_eq!(recorder.stop().unwrap(), Stop::Ending);
    recorder.close();
    assert!(recorder.join().unwrap().is_complete());

    let Scan::Pending(offer) = reopen.scan(reg.take).unwrap() else {
        panic!("bound root must contain the captured data")
    };
    assert_eq!(offer.path.parent().unwrap(), root_a.join("take-11"));
    check_markers(&fs::read(&offer.path).unwrap(), 0, PERIOD);
    let attached = bound.decide(&offer, 71, Choice::Attach).unwrap();
    assert_eq!(reopen.scan(reg.take).unwrap(), Scan::Resolved(attached));
    assert_eq!(store_b.scan(reg.take).unwrap(), b_scan);
    assert_eq!(fs::read(b_registration).unwrap(), registration_bytes);
    assert_eq!(fs::read(b_reservation).unwrap(), reservation_bytes);
    let mut names: Vec<_> = fs::read_dir(root_b.join("take-11"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["registration", "source-reservation"]);
}

#[test]
fn closing_one_preparation_releases_only_its_own_take() {
    let fixture = Temp::new();
    process::ChildFixture::spawn(
        fixture.path(),
        "endpoint-owner",
        "distinct-device-endpoints",
    )
    .complete(0);
}

struct SignalOrigin(Sender<()>);

impl Hooks for SignalOrigin {
    fn check(&self, point: Point) -> io::Result<()> {
        if point == Point::Origin {
            self.0.send(()).map_err(io::Error::other)?;
        }
        Ok(())
    }
}

pub(super) fn verify_distinct_endpoints(path: &Path) {
    let reg = registration();
    for began in [false, true] {
        let root_a = path.join(format!("a-{began}"));
        let root_b = path.join(format!("b-{began}"));
        fs::create_dir(&root_a).unwrap();
        fs::create_dir(&root_b).unwrap();
        let store_a = Store::new(&root_a, reg.lineage);
        let store_b = Store::new(&root_b, reg.lineage);
        let (origin, observed) = mpsc::channel();
        let hooked = store_a.clone().with_hooks(SignalOrigin(origin));
        let mut a = Recorder::prepare(setup()).unwrap();
        let mut b = Recorder::prepare(setup()).unwrap();
        a.arm(&hooked, reg.clone(), PERIOD).unwrap();
        assert_eq!(present(&mut b, 0, PERIOD), Capture::NoTake);
        assert!(matches!(store_a.scan(reg.take), Err(Error::Busy)));
        if began {
            assert_eq!(present(&mut a, 0, PERIOD), Capture::Admitted);
            observed.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        a.close();
        a.close();
        assert!(matches!(
            a.callback(),
            Err(Error::Invalid("device is closed"))
        ));
        let report = a.join().unwrap();
        if began {
            assert!(report.is_complete(), "{report:?}");
            assert_eq!(report.origin, Some(0));
            assert_eq!(report.end, Some((256, Finish::DeviceStopped)));
            let Scan::Pending(offer) = store_a.scan(reg.take).unwrap() else {
                panic!("started take must drain its own end")
            };
            check_markers(&fs::read(offer.path).unwrap(), 0, PERIOD);
        } else {
            assert!(report.error.is_none(), "{report:?}");
            assert_eq!(report.origin, None);
            assert_eq!(report.end, None);
            assert!(matches!(
                store_a.scan(reg.take).unwrap(),
                Scan::NoVerifiedData(evidence) if evidence.status == Status::Cancelled
            ));
        }
        assert_eq!(present(&mut b, PERIOD, PERIOD), Capture::NoTake);
        let other = librecompose_capture::Registration {
            take: 111,
            source: 122,
            ..reg.clone()
        };
        b.arm(&store_b, other.clone(), PERIOD).unwrap();
        assert_eq!(present(&mut b, 2 * PERIOD, PERIOD), Capture::Admitted);
        assert_eq!(b.stop().unwrap(), Stop::Ending);
        b.close();
        assert!(b.join().unwrap().is_complete());
        let Scan::Pending(offer) = store_b.scan(other.take).unwrap() else {
            panic!("independent recorder must complete its own take")
        };
        assert_eq!(offer.registration, other);
        check_markers(&fs::read(offer.path).unwrap(), 2 * PERIOD, 3 * PERIOD);
    }
}
