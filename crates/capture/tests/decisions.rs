mod common;
#[path = "decisions/identity.rs"]
mod identity;
#[path = "decisions/limits.rs"]
mod limits;

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use librecompose_audio_handoff::{Capture, Report, Stop};
use librecompose_capture::{
    Choice, Disposition, Error, Finish, Hooks, Lineage, Offer, Point, Receipt, Record, Recorder,
    Registration, Scan, Status, Store,
};

use common::{Temp, registration, setup};

const DEADLINE: Duration = Duration::from_secs(5);

struct Fixture {
    temp: Temp,
    store: Store,
    reg: Registration,
}

impl Fixture {
    fn new() -> Self {
        let temp = Temp::new();
        let reg = registration();
        let store = Store::new(temp.path(), reg.lineage);
        capture(&store, &reg);
        Self { temp, store, reg }
    }

    fn reopen(&self) -> Store {
        Store::new(self.temp.path(), self.reg.lineage)
    }

    fn dir(&self, take: u128) -> std::path::PathBuf {
        self.temp.path().join(format!("take-{take}"))
    }

    fn pending(&self) -> Offer {
        pending(self.store.scan(self.reg.take).unwrap())
    }

    fn another_take(&self) -> Registration {
        let mut reg = self.reg.clone();
        reg.take += 100;
        reg.source += 100;
        capture(&self.store, &reg);
        reg
    }
}

fn capture(store: &Store, reg: &Registration) {
    let mut recorder = Recorder::prepare(setup()).unwrap();
    recorder.arm(store, reg.clone(), 256).unwrap();
    let dry = [[0.125; 256], [-0.375; 256]];
    let mut output = [0.0; 256];
    let inputs = [&dry[0][..], &dry[1], &dry[0], &dry[1], &dry[0], &dry[1]];
    let report = recorder
        .callback()
        .unwrap()
        .period(0, 256, &inputs, &mut [&mut output]);
    assert!(matches!(report, Report::Period(period) if period.capture == Capture::Admitted));
    assert_eq!(recorder.stop().unwrap(), Stop::Ending);
    recorder
        .callback()
        .unwrap()
        .period(256, 256, &inputs, &mut [&mut output]);
    let report = recorder.join().unwrap();
    assert!(report.error.is_none(), "{report:?}");
    assert_eq!(report.stats.confirmed_frames, 256);
}

fn pending(scan: Scan) -> Offer {
    match scan {
        Scan::Pending(offer) => offer,
        other => panic!("expected a pending offer, got {other:?}"),
    }
}

fn published_decisions(dir: &Path) -> Vec<String> {
    let mut result: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("d-"))
        .collect();
    result.sort_unstable();
    result
}

fn assert_one_recovered(dir: &Path) {
    assert_eq!(
        fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name.to_string_lossy().starts_with("recovered-"))
            .count(),
        1
    );
}

/// Pause immediately before the atomic decision link. The competitor gets an
/// actual custody result while the first operation owns the store.
struct HoldPublication {
    reached: Sender<()>,
    resume: Mutex<Receiver<()>>,
}

impl Hooks for HoldPublication {
    fn check(&self, point: Point) -> io::Result<()> {
        if point == Point::Publish(Record::Decision) {
            self.reached.send(()).map_err(io::Error::other)?;
            self.resume
                .lock()
                .unwrap()
                .recv_timeout(DEADLINE)
                .map_err(io::Error::other)?;
        }
        Ok(())
    }
}

fn race(first: Choice, second: Choice) -> Receipt {
    let fixture = Fixture::new();
    let a = fixture.pending();
    let b = pending(fixture.reopen().scan(fixture.reg.take).unwrap());
    assert_eq!(a, b);
    let (arrive, arrived) = mpsc::channel();
    let (resume, advance) = mpsc::channel();
    let winner = fixture.reopen().with_hooks(HoldPublication {
        reached: arrive,
        resume: Mutex::new(advance),
    });
    let loser = fixture.reopen();

    let receipt = std::thread::scope(|scope| {
        let first = scope.spawn(|| winner.decide(&a, 900, first));
        arrived.recv_timeout(DEADLINE).unwrap();
        assert!(matches!(loser.scan(b.registration.take), Err(Error::Busy)));
        assert!(matches!(loser.decide(&b, 901, second), Err(Error::Busy)));
        resume.send(()).unwrap();
        first.join().unwrap().unwrap()
    });
    assert!(matches!(
        loser.decide(&b, 901, second),
        Err(Error::Conflict)
    ));
    assert_eq!(
        loser.scan(fixture.reg.take).unwrap(),
        Scan::Resolved(receipt.clone())
    );
    assert_eq!(published_decisions(&fixture.dir(fixture.reg.take)), ["d-1"]);
    assert_one_recovered(&fixture.dir(fixture.reg.take));
    receipt
}

#[test]
fn competing_pending_offers_revalidate_under_one_custody() {
    assert_eq!(
        race(Choice::Attach, Choice::Attach).disposition,
        Disposition::Attached
    );
}

#[test]
fn attach_and_discard_cannot_both_commit() {
    assert_eq!(
        race(Choice::Attach, Choice::Discard).disposition,
        Disposition::Attached
    );
    assert_eq!(
        race(Choice::Discard, Choice::Attach).disposition,
        Disposition::Discarded
    );
}

#[test]
fn exact_attach_retry_after_undo_returns_old_receipt_without_reinsertion() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    let attached = fixture.store.decide(&offer, 900, Choice::Attach).unwrap();
    assert_eq!(attached.generation, 1);
    assert_eq!(attached.disposition, Disposition::Attached);
    let undone = fixture.reopen().undo(&attached, 901).unwrap();
    assert_eq!(undone.generation, 2);
    assert_eq!(undone.disposition, Disposition::Unplaced);

    let reopened = fixture.reopen();
    assert_eq!(
        reopened.decide(&offer, 900, Choice::Attach).unwrap(),
        attached
    );
    assert_eq!(reopened.undo(&attached, 901).unwrap(), undone);
    assert!(matches!(
        reopened.decide(&offer, 900, Choice::Unplace),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        reopened.decide(&offer, 901, Choice::Attach),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        reopened.undo(&attached, 902),
        Err(Error::Conflict)
    ));
    assert_eq!(
        reopened.scan(fixture.reg.take).unwrap(),
        Scan::Resolved(undone)
    );
    assert_eq!(
        published_decisions(&fixture.dir(fixture.reg.take)),
        ["d-1", "d-2"]
    );
}

#[test]
fn committed_receipts_survive_changes_to_unverified_bytes() {
    let fixture = Fixture::new();
    let dir = fixture.dir(fixture.reg.take);
    let segment = dir.join("s-0.wav");
    let mut original = fs::read(&segment).unwrap();
    let verified_end = original.len() as u64;
    original.extend([0xab, 0xcd, 0xef]);
    fs::write(&segment, &original).unwrap();
    let offer = fixture.pending();
    assert_eq!(offer.evidence.uncertain_bytes, 3);
    assert_eq!(
        offer.evidence.unverified[0].bytes,
        verified_end..verified_end + 3
    );
    let recovered = fs::read(&offer.path).unwrap();
    let attached = fixture.store.decide(&offer, 900, Choice::Attach).unwrap();
    let committed = fs::read(dir.join("d-1")).unwrap();

    original.extend([0x12, 0x34]);
    fs::write(&segment, &original).unwrap();
    fs::write(dir.join("s-1.wav"), b"partial header").unwrap();
    fs::write(dir.join("p-3"), b"torn").unwrap();
    let reopened = fixture.reopen();
    let latest = reopened.evidence(fixture.reg.take).unwrap();
    assert_eq!(latest.generation, offer.evidence.generation);
    assert_eq!(latest.digest, offer.evidence.digest);
    assert_eq!(latest.extents, offer.evidence.extents);
    assert_eq!(latest.status, Status::Interrupted);
    assert_eq!(latest.damaged_at, Some(3));
    assert_eq!(latest.segments, 2);
    assert_eq!(latest.uncertain_bytes, 19);
    assert_eq!(latest.unverified[0].bytes, verified_end..verified_end + 5);
    assert_eq!(latest.unverified[1].bytes, 0..14);
    assert_eq!(published_decisions(&dir), ["d-1"]);
    assert_one_recovered(&dir);
    let originals: Vec<_> = [
        "registration",
        "p-0",
        "p-1",
        "p-2",
        "p-3",
        "s-0.wav",
        "s-1.wav",
    ]
    .into_iter()
    .map(|name| (name, fs::read(dir.join(name)).unwrap()))
    .collect();

    let mut changed_offer = offer.clone();
    changed_offer.evidence = latest;
    assert!(matches!(
        reopened.decide(&changed_offer, 900, Choice::Attach),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        reopened.decide(&offer, 900, Choice::Discard),
        Err(Error::Conflict)
    ));
    let retry = reopened.decide(&offer, 900, Choice::Attach);
    let scanned = reopened.scan(fixture.reg.take);
    let undo = reopened.undo(&attached, 901);
    assert!(
        matches!(&retry, Ok(receipt) if *receipt == attached)
            && matches!(&scanned, Ok(Scan::Resolved(receipt)) if *receipt == attached)
            && matches!(&undo, Ok(receipt) if receipt.disposition == Disposition::Unplaced),
        "retry={retry:?}, scan={scanned:?}, undo={undo:?}",
    );
    let undone = undo.unwrap();
    assert_eq!(undone.offer, offer);
    assert_eq!(
        fixture.reopen().scan(fixture.reg.take).unwrap(),
        Scan::Resolved(undone.clone())
    );
    assert_eq!(
        fixture
            .reopen()
            .decide(&offer, 900, Choice::Attach)
            .unwrap(),
        attached
    );
    assert_eq!(fixture.reopen().undo(&attached, 901).unwrap(), undone);
    for (name, bytes) in originals {
        assert_eq!(fs::read(dir.join(name)).unwrap(), bytes);
    }
    assert_eq!(fs::read(dir.join("d-1")).unwrap(), committed);
    assert_eq!(fs::read(&offer.path).unwrap(), recovered);
    assert_eq!(published_decisions(&dir), ["d-1", "d-2"]);
    assert_one_recovered(&dir);

    // The historical receipt never vouches for a now-damaged verified prefix.
    original[(verified_end - 1) as usize] ^= 1;
    fs::write(&segment, &original).unwrap();
    assert!(matches!(
        reopened.scan(fixture.reg.take),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        reopened.decide(&offer, 900, Choice::Attach),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        reopened.undo(&attached, 901),
        Err(Error::Invalid(_))
    ));
    assert_eq!(fs::read(segment).unwrap(), original);
    assert_eq!(fs::read(&offer.path).unwrap(), recovered);
    assert_eq!(published_decisions(&dir), ["d-1", "d-2"]);
}

#[test]
fn a_pending_offer_revalidates_current_unverified_bytes_without_republishing_media() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    let dir = fixture.dir(fixture.reg.take);
    let segment = dir.join("s-0.wav");
    let mut original = fs::read(&segment).unwrap();
    original.push(0x7f);
    fs::write(segment, original).unwrap();
    let reopened = fixture.reopen();
    assert!(matches!(
        reopened.decide(&offer, 900, Choice::Attach),
        Err(Error::Conflict)
    ));
    assert!(published_decisions(&dir).is_empty());
    let refreshed = pending(reopened.scan(fixture.reg.take).unwrap());
    assert_eq!(refreshed.evidence.generation, offer.evidence.generation);
    assert_eq!(refreshed.evidence.uncertain_bytes, 1);
    assert_eq!(refreshed.path, offer.path);
    assert_one_recovered(&dir);
    assert_eq!(
        reopened
            .decide(&refreshed, 900, Choice::Attach)
            .unwrap()
            .offer,
        refreshed
    );
}

fn replace_observation(fixture: &Fixture, edit: impl FnOnce(&mut serde_json::Value)) {
    let path = fixture.dir(fixture.reg.take).join("d-1");
    let record = fs::read(&path).unwrap();
    let mut data: serde_json::Value = serde_json::from_slice(&record[16..]).unwrap();
    edit(&mut data["observation"]);
    let payload = serde_json::to_vec(&data).unwrap();
    let mut staged = record[..8].to_vec();
    staged.extend((payload.len() as u32).to_le_bytes());
    staged.extend(crc32fast::hash(&payload).to_le_bytes());
    staged.extend(payload);
    fs::write(path, &staged).unwrap();
}

#[test]
fn a_checksummed_receipt_with_inconsistent_observation_is_refused() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    fixture.store.decide(&offer, 900, Choice::Attach).unwrap();
    replace_observation(&fixture, |observation| {
        observation["uncertain_bytes"] = serde_json::json!(1);
    });
    assert_decision_refused(&fixture, &offer, "inconsistent receipt observation");
}

#[test]
fn damage_after_the_verified_prefix_cannot_authorize_an_invented_end() {
    for closed in [false, true] {
        let fixture = Fixture::new();
        let dir = fixture.dir(fixture.reg.take);
        if !closed {
            fs::write(dir.join("p-2"), b"torn close").unwrap();
        }
        let offer = fixture.pending();
        fixture.store.decide(&offer, 900, Choice::Attach).unwrap();
        if closed {
            fs::write(dir.join("p-3"), b"damage after a real stop").unwrap();
        }
        // Neither the interrupted prefix nor the real Stopped record says
        // that the device ended this take, even at the correct frame.
        replace_observation(&fixture, |observation| {
            observation["damaged_at"] = serde_json::Value::Null;
            observation["status"] =
                serde_json::json!({"Closed":{"at":256,"reason":"DeviceStopped"}});
        });
        assert_decision_refused(&fixture, &offer, "inconsistent receipt observation");
    }
}

#[test]
fn competing_undo_cannot_replace_the_first_undo() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    let attached = fixture.store.decide(&offer, 900, Choice::Attach).unwrap();
    let (arrive, arrived) = mpsc::channel();
    let (resume, advance) = mpsc::channel();
    let winner = fixture.reopen().with_hooks(HoldPublication {
        reached: arrive,
        resume: Mutex::new(advance),
    });
    let loser = fixture.reopen();
    let undone = std::thread::scope(|scope| {
        let first = scope.spawn(|| winner.undo(&attached, 901));
        arrived.recv_timeout(DEADLINE).unwrap();
        assert!(matches!(loser.undo(&attached, 902), Err(Error::Busy)));
        resume.send(()).unwrap();
        first.join().unwrap().unwrap()
    });
    assert!(matches!(loser.undo(&attached, 902), Err(Error::Conflict)));
    assert_eq!(
        loser.scan(fixture.reg.take).unwrap(),
        Scan::Resolved(undone)
    );
    assert_eq!(
        published_decisions(&fixture.dir(fixture.reg.take)),
        ["d-1", "d-2"]
    );
}

#[test]
fn explicit_unplace_and_discard_are_durable() {
    for (choice, expected) in [
        (Choice::Unplace, Disposition::Unplaced),
        (Choice::Discard, Disposition::Discarded),
    ] {
        let fixture = Fixture::new();
        let offer = fixture.pending();
        let receipt = fixture.store.decide(&offer, 900, choice).unwrap();
        assert_eq!(receipt.choice, choice);
        assert_eq!(receipt.disposition, expected);
        let reopened = fixture.reopen();
        assert_eq!(
            reopened.scan(fixture.reg.take).unwrap(),
            Scan::Resolved(receipt.clone())
        );
        assert!(matches!(reopened.undo(&receipt, 901), Err(Error::Conflict)));
        assert!(matches!(
            reopened.decide(&offer, 901, Choice::Attach),
            Err(Error::Conflict)
        ));
        assert_one_recovered(&fixture.dir(fixture.reg.take));
    }
}

#[test]
fn an_operation_id_cannot_be_reused_for_another_take_in_the_lineage() {
    let fixture = Fixture::new();
    let other = fixture.another_take();
    let offer = fixture.pending();
    let another_offer = pending(fixture.reopen().scan(other.take).unwrap());
    let receipt = fixture.store.decide(&offer, 900, Choice::Attach).unwrap();
    let reopened = fixture.reopen();
    assert!(matches!(
        reopened.decide(&another_offer, 900, Choice::Attach),
        Err(Error::Conflict)
    ));
    let undone = reopened.undo(&receipt, 901).unwrap();
    assert!(matches!(
        reopened.decide(&another_offer, 901, Choice::Discard),
        Err(Error::Conflict)
    ));
    assert_eq!(
        reopened.scan(other.take).unwrap(),
        Scan::Pending(another_offer.clone())
    );
    assert_eq!(
        reopened.scan(fixture.reg.take).unwrap(),
        Scan::Resolved(undone)
    );
    assert_eq!(
        reopened
            .decide(&another_offer, 902, Choice::Attach)
            .unwrap()
            .disposition,
        Disposition::Attached
    );
}

struct Fail(Point);

impl Hooks for Fail {
    fn check(&self, point: Point) -> io::Result<()> {
        if point == self.0 {
            Err(io::Error::other("injected fixture interruption"))
        } else {
            Ok(())
        }
    }
}

#[test]
fn a_complete_staged_receipt_with_failed_sync_binds_nothing() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    let fault = fixture
        .reopen()
        .with_hooks(Fail(Point::Stage(Record::Decision)));
    assert!(matches!(
        fault.decide(&offer, 900, Choice::Attach),
        Err(Error::Io(_))
    ));
    let dir = fixture.dir(fixture.reg.take);
    let stage = fs::read(dir.join(".staged-d-1-0")).unwrap();
    assert_eq!(&stage[..4], b"A5AR");
    assert_eq!(
        stage.len(),
        16 + u32::from_le_bytes(stage[8..12].try_into().unwrap()) as usize
    );
    assert_eq!(
        crc32fast::hash(&stage[16..]),
        u32::from_le_bytes(stage[12..16].try_into().unwrap())
    );
    assert!(published_decisions(&dir).is_empty());

    let reopened = fixture.reopen();
    assert_eq!(
        reopened.scan(fixture.reg.take).unwrap(),
        Scan::Pending(offer.clone())
    );
    let receipt = reopened.decide(&offer, 900, Choice::Discard).unwrap();
    assert_eq!(receipt.disposition, Disposition::Discarded);
    assert_eq!(published_decisions(&dir), ["d-1"]);
    assert_eq!(fs::read(dir.join(".staged-d-1-0")).unwrap(), stage);
}

#[test]
fn a_visible_decision_with_failed_directory_sync_reconciles_before_acknowledgment() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    let fault = fixture
        .reopen()
        .with_hooks(Fail(Point::Directory(Record::Decision)));
    assert!(matches!(
        fault.decide(&offer, 900, Choice::Attach),
        Err(Error::Unknown(_))
    ));
    let dir = fixture.dir(fixture.reg.take);
    let published = fs::read(dir.join("d-1")).unwrap();

    let cannot_sync = fixture.reopen().with_hooks(Fail(Point::Reconcile));
    assert!(matches!(
        cannot_sync.scan(fixture.reg.take),
        Err(Error::Unknown(_))
    ));
    assert!(matches!(
        cannot_sync.decide(&offer, 900, Choice::Attach),
        Err(Error::Unknown(_))
    ));
    let reopened = fixture.reopen();
    let receipt = reopened.decide(&offer, 900, Choice::Attach).unwrap();
    assert_eq!(receipt.disposition, Disposition::Attached);
    assert_eq!(
        reopened.scan(fixture.reg.take).unwrap(),
        Scan::Resolved(receipt)
    );
    assert_eq!(published_decisions(&dir), ["d-1"]);
    assert_eq!(fs::read(dir.join("d-1")).unwrap(), published);
}

#[test]
fn a_lost_recovered_media_acknowledgment_reuses_the_existing_file() {
    let fixture = Fixture::new();
    let fault = fixture.reopen().with_hooks(Fail(Point::Recovered));
    assert!(matches!(
        fault.scan(fixture.reg.take),
        Err(Error::Unknown(_))
    ));
    let dir = fixture.dir(fixture.reg.take);
    assert_one_recovered(&dir);
    assert!(published_decisions(&dir).is_empty());

    let reopened = fixture.reopen();
    let first = pending(reopened.scan(fixture.reg.take).unwrap());
    let second = pending(reopened.scan(fixture.reg.take).unwrap());
    assert_eq!(first, second);
    assert_one_recovered(&dir);
    assert_eq!(
        reopened
            .decide(&second, 900, Choice::Attach)
            .unwrap()
            .disposition,
        Disposition::Attached
    );
}

#[test]
fn first_recovered_wav_verification_failure_reopens_the_published_file() {
    struct Fault(Arc<Mutex<Vec<Point>>>);

    impl Hooks for Fault {
        fn check(&self, point: Point) -> io::Result<()> {
            if matches!(
                point,
                Point::RecoveredLinked | Point::VerifyRecovered | Point::Recovered
            ) {
                self.0.lock().unwrap().push(point);
            }
            if point == Point::VerifyRecovered {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            Ok(())
        }
    }

    let fixture = Fixture::new();
    let take = fixture.reg.take;
    let dir = fixture.dir(take);
    let paths = || {
        fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let before = paths();
    let originals: Vec<_> = before.iter().map(|path| fs::read(path).unwrap()).collect();
    let events = Arc::new(Mutex::new(Vec::new()));
    let block_read = || fixture.reopen().with_hooks(Fault(Arc::clone(&events)));

    let first = block_read().scan(take);
    assert!(
        matches!(
            first,
            Err(Error::Unknown("published recovered media verification"))
        ),
        "{first:?}"
    );
    assert_eq!(
        events.lock().unwrap().as_slice(),
        [Point::RecoveredLinked, Point::VerifyRecovered]
    );
    let after = paths();
    let mut added = after.difference(&before);
    let wav = added.next().unwrap();
    assert!(added.next().is_none());
    assert!(
        wav.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("recovered-")
    );
    let bytes = fs::read(wav).unwrap();
    assert_eq!(bytes, fs::read(dir.join("s-0.wav")).unwrap());
    let identity = || {
        let info = fs::metadata(wav).unwrap();
        (info.dev(), info.ino(), info.nlink())
    };
    let published = identity();
    assert_eq!(published.2, 1);

    assert!(matches!(
        block_read().scan(take),
        Err(Error::Io(error)) if error.kind() == io::ErrorKind::PermissionDenied
    ));
    assert_eq!(
        events.lock().unwrap().as_slice(),
        [
            Point::RecoveredLinked,
            Point::VerifyRecovered,
            Point::VerifyRecovered
        ]
    );
    let recovered = pending(fixture.reopen().scan(take).unwrap());
    assert_eq!(recovered.path, fs::canonicalize(wav).unwrap());
    assert_eq!(
        fixture.reopen().scan(take).unwrap(),
        Scan::Pending(recovered)
    );
    assert_eq!(identity(), published);
    assert_eq!(paths(), after);
    assert_eq!(fs::read(wav).unwrap(), bytes);
    assert!(published_decisions(&dir).is_empty());
    for (path, expected) in before.into_iter().zip(originals) {
        assert_eq!(fs::read(path).unwrap(), expected);
    }
}

#[test]
fn a_modified_offer_or_missing_recovered_media_cannot_be_attached() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    let mut changed = offer.clone();
    changed.evidence.generation += 1;
    assert!(matches!(
        fixture.store.decide(&changed, 900, Choice::Attach),
        Err(Error::Conflict)
    ));
    let mut changed = offer.clone();
    changed.path = fixture.temp.path().join("unrelated.wav");
    assert!(matches!(
        fixture.store.decide(&changed, 900, Choice::Attach),
        Err(Error::Conflict)
    ));
    assert!(!changed.path.exists());

    fs::remove_file(&offer.path).unwrap();
    assert!(matches!(
        fixture.store.decide(&offer, 900, Choice::Attach),
        Err(Error::Conflict)
    ));
    assert!(!offer.path.exists());
    assert!(published_decisions(&fixture.dir(fixture.reg.take)).is_empty());
}

#[test]
fn a_real_offer_is_stale_after_the_committed_journal_changes() {
    let fixture = Fixture::new();
    let first = fixture.pending();
    assert_eq!(first.evidence.generation, 3);
    assert_eq!(
        first.evidence.status,
        Status::Closed {
            at: 256,
            reason: Finish::Stopped,
        }
    );
    let dir = fixture.dir(fixture.reg.take);
    let journal = dir.join("p-2");
    let mut torn = fs::read(&journal).unwrap();
    torn.pop().unwrap();
    fs::write(&journal, &torn).unwrap();

    let reopened = fixture.reopen();
    let current = pending(reopened.scan(fixture.reg.take).unwrap());
    assert_eq!(current.evidence.generation, 2);
    assert_eq!(current.evidence.status, Status::Interrupted);
    assert_eq!(current.evidence.damaged_at, Some(2));
    assert_eq!(current.evidence.extents, first.evidence.extents);
    assert_ne!(current.path, first.path);
    assert_eq!(
        fs::read(&current.path).unwrap(),
        fs::read(&first.path).unwrap()
    );
    assert!(matches!(
        reopened.decide(&first, 900, Choice::Attach),
        Err(Error::Conflict)
    ));
    assert!(published_decisions(&dir).is_empty());
    let receipt = reopened.decide(&current, 900, Choice::Attach).unwrap();
    assert_eq!(receipt.offer, current);
    assert_eq!(
        fixture.reopen().scan(fixture.reg.take).unwrap(),
        Scan::Resolved(receipt)
    );
    assert_eq!(fs::read(journal).unwrap(), torn);
}

fn assert_decision_refused(fixture: &Fixture, offer: &Offer, reason: &'static str) {
    let dir = fixture.dir(fixture.reg.take);
    let files = published_decisions(&dir);
    let originals: Vec<_> = files
        .iter()
        .map(|name| fs::read(dir.join(name)).unwrap())
        .collect();
    let reopened = fixture.reopen();
    assert!(matches!(
        reopened.scan(fixture.reg.take),
        Err(Error::Invalid(problem)) if problem == reason
    ));
    for operation in [900, 902] {
        assert!(matches!(
            reopened.decide(offer, operation, Choice::Attach),
            Err(Error::Invalid(problem)) if problem == reason
        ));
    }
    assert_eq!(published_decisions(&dir), files);
    for (name, bytes) in files.iter().zip(originals) {
        assert_eq!(fs::read(dir.join(name)).unwrap(), bytes);
    }
    assert_one_recovered(&dir);
}

#[test]
fn a_damaged_initial_decision_cannot_reoffer_an_attached_take() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    fixture.store.decide(&offer, 900, Choice::Attach).unwrap();
    let path = fixture.dir(fixture.reg.take).join("d-1");
    let mut damaged = fs::read(&path).unwrap();
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(path, &damaged).unwrap();
    assert_decision_refused(&fixture, &offer, "record checksum mismatch");
}

#[test]
fn an_orphan_undo_cannot_reoffer_an_unplaced_take() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    let attached = fixture.store.decide(&offer, 900, Choice::Attach).unwrap();
    fixture.store.undo(&attached, 901).unwrap();
    let dir = fixture.dir(fixture.reg.take);
    fs::remove_file(dir.join("d-1")).unwrap();
    assert_decision_refused(&fixture, &offer, "undo has no attachment");
}

#[test]
fn an_unsupported_decision_generation_cannot_reoffer_an_attached_take() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    fixture.store.decide(&offer, 900, Choice::Attach).unwrap();
    let dir = fixture.dir(fixture.reg.take);
    fs::rename(dir.join("d-1"), dir.join("d-3")).unwrap();
    assert_decision_refused(&fixture, &offer, "unsupported decision generation");
}

#[test]
fn recovered_media_integrity_is_rechecked_before_returning_a_receipt() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    fixture.store.decide(&offer, 900, Choice::Attach).unwrap();
    let original = fs::read(&offer.path).unwrap();
    let mut changed = original.clone();
    *changed.last_mut().unwrap() ^= 1;
    fs::write(&offer.path, &changed).unwrap();
    let reopened = fixture.reopen();
    assert!(reopened.scan(fixture.reg.take).is_err());
    assert!(reopened.decide(&offer, 900, Choice::Attach).is_err());
    assert_eq!(published_decisions(&fixture.dir(fixture.reg.take)), ["d-1"]);
    assert_eq!(fs::read(offer.path).unwrap(), changed);
}

#[test]
fn a_recovered_name_that_aliases_an_original_is_refused() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    let dir = fixture.dir(fixture.reg.take);
    let original = dir.join("s-0.wav");
    let bytes = fs::read(&offer.path).unwrap();
    // A one-segment closed take uses the same header and payload. Byte
    // validation alone would accept the alias under the recovered name.
    assert_eq!(fs::read(&original).unwrap(), bytes);
    fs::remove_file(&offer.path).unwrap();
    fs::hard_link(&original, &offer.path).unwrap();

    let reopen = fixture.reopen();
    assert!(matches!(
        reopen.scan(fixture.reg.take),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        reopen.decide(&offer, 900, Choice::Attach),
        Err(Error::Invalid(_))
    ));
    assert!(published_decisions(&dir).is_empty());
    assert_eq!(fs::read(original).unwrap(), bytes);
    assert_eq!(fs::read(offer.path).unwrap(), bytes);
}

#[test]
fn mismatched_registration_stays_untouched_while_the_next_take_recovers() {
    let fixture = Fixture::new();
    let healthy = fixture.another_take();
    let bad_dir = fixture.dir(fixture.reg.take);
    let bad_registration = bad_dir.join("registration");
    let wrong = fs::read(fixture.dir(healthy.take).join("registration")).unwrap();
    fs::write(&bad_registration, &wrong).unwrap();
    let before: std::collections::BTreeMap<_, _> = fs::read_dir(&bad_dir)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (entry.file_name(), fs::read(entry.path()).unwrap())
        })
        .collect();

    let reopened = fixture.reopen();
    let mut scanned = reopened.scan_all().unwrap().into_iter();
    let (mismatched, failed) = scanned.next().unwrap();
    assert_eq!(mismatched, fixture.reg.take);
    assert!(matches!(failed, Err(Error::Invalid(_))));
    let (take, good) = scanned.next().unwrap();
    assert_eq!(take, healthy.take);
    assert!(scanned.next().is_none());
    let offer = pending(good.unwrap());
    assert_eq!(offer.registration, healthy);
    assert_eq!(offer.evidence.extents[0].device, 0..256);
    assert_eq!(offer.evidence.extents[0].project, 47_904..48_160);
    assert_eq!(offer.evidence.extents[0].file, Some(0..256));
    reopened.decide(&offer, 900, Choice::Attach).unwrap();
    let after: std::collections::BTreeMap<_, _> = fs::read_dir(&bad_dir)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (entry.file_name(), fs::read(entry.path()).unwrap())
        })
        .collect();
    assert_eq!(before, after);
}

#[test]
fn another_lineage_cannot_reconcile_an_attachment() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    fixture.store.decide(&offer, 900, Choice::Attach).unwrap();
    let wrong = Store::new(fixture.temp.path(), Lineage::Saved(3));
    assert!(matches!(
        wrong.scan(fixture.reg.take),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        wrong.decide(&offer, 900, Choice::Attach),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn a_store_alias_preserves_offer_and_receipt_identity() {
    let fixture = Fixture::new();
    let alias = Temp::new();
    let link = alias.path().join("same-store");
    std::os::unix::fs::symlink(fixture.temp.path(), &link).unwrap();
    let other = Store::new(&link, fixture.reg.lineage);
    let offer = fixture.pending();
    assert_eq!(
        other.scan(fixture.reg.take).unwrap(),
        Scan::Pending(offer.clone())
    );

    let receipt = other.decide(&offer, 900, Choice::Attach).unwrap();
    assert_eq!(
        fixture.reopen().scan(fixture.reg.take).unwrap(),
        Scan::Resolved(receipt.clone())
    );
    assert_eq!(
        fixture
            .reopen()
            .decide(&offer, 900, Choice::Attach)
            .unwrap(),
        receipt
    );
    let undone = fixture.reopen().undo(&receipt, 901).unwrap();
    assert_eq!(other.undo(&receipt, 901).unwrap(), undone);
    assert_eq!(
        other.scan(fixture.reg.take).unwrap(),
        Scan::Resolved(undone)
    );
    assert_one_recovered(&fixture.dir(fixture.reg.take));
}
