use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use super::{
    Choice, Disposition, Error, Fixture, Recorder, Registration, Scan, Status, Stop, capture,
    pending, published_decisions, setup,
};

fn names(dir: &Path) -> BTreeSet<OsString> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect()
}

#[test]
fn a_byte_identical_neighbor_original_is_never_the_recovered_source() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    let peer = fixture.another_take();
    let other = pending(fixture.reopen().scan(peer.take).unwrap());
    let dir = fixture.dir(fixture.reg.take);
    let a_original = dir.join("s-0.wav");
    let b_original = fixture.dir(peer.take).join("s-0.wav");
    let recovered = fs::read(&offer.path).unwrap();
    assert_eq!(fs::read(&b_original).unwrap(), recovered);
    let separate = fixture.temp.path().join("held-recovered");
    let place_alias = || {
        fs::rename(&offer.path, &separate).unwrap();
        fs::hard_link(&b_original, &offer.path).unwrap();
    };

    place_alias();
    let before = names(&dir);
    let reopened = fixture.reopen();
    assert!(matches!(
        reopened.scan(fixture.reg.take),
        Err(Error::Invalid("unexplained recovered media links"))
    ));
    assert!(matches!(
        reopened.decide(&offer, 900, Choice::Attach),
        Err(Error::Invalid("unexplained recovered media links"))
    ));
    assert_eq!(names(&dir), before);
    let accepted_other = reopened.decide(&other, 901, Choice::Attach).unwrap();
    assert_eq!(accepted_other.disposition, Disposition::Attached);

    // Restore the separate WAV long enough to make a valid receipt, then
    // substitute the identical hard link again and try to replay it.
    fs::rename(&separate, &offer.path).unwrap();
    let accepted = reopened.decide(&offer, 900, Choice::Attach).unwrap();
    place_alias();
    let before = names(&dir);
    let decision = fs::read(dir.join("d-1")).unwrap();
    assert!(matches!(
        reopened.scan(fixture.reg.take),
        Err(Error::Invalid("unexplained recovered media links"))
    ));
    assert!(matches!(
        reopened.decide(&offer, 900, Choice::Attach),
        Err(Error::Invalid("unexplained recovered media links"))
    ));
    assert!(matches!(
        reopened.undo(&accepted, 902),
        Err(Error::Invalid("unexplained recovered media links"))
    ));
    assert_eq!(
        reopened.scan(peer.take).unwrap(),
        Scan::Resolved(accepted_other)
    );
    assert_eq!(fs::read(a_original).unwrap(), recovered);
    assert_eq!(fs::read(b_original).unwrap(), recovered);
    assert_eq!(fs::read(&offer.path).unwrap(), recovered);
    assert_eq!(fs::read(dir.join("d-1")).unwrap(), decision);
    assert_eq!(names(&dir), before);
}

#[test]
fn a_symlinked_stage_or_an_extra_link_cannot_prove_recovered_storage() {
    for mode in ["directory-symlink", "file-symlink", "extra-link"] {
        let fixture = Fixture::new();
        let offer = fixture.pending();
        let dir = fixture.dir(fixture.reg.take);
        let stage = dir.join(".staged-media-900-0");
        let outside = fixture.temp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let link = outside.join("recovered.wav");
        fs::hard_link(&offer.path, &link).unwrap();
        match mode {
            "directory-symlink" => symlink(outside, &stage).unwrap(),
            "file-symlink" => {
                fs::create_dir(&stage).unwrap();
                symlink(&link, stage.join("recovered.wav")).unwrap();
            }
            "extra-link" => {
                fs::create_dir(&stage).unwrap();
                fs::hard_link(&offer.path, stage.join("recovered.wav")).unwrap();
            }
            _ => unreachable!(),
        }
        let original = fs::read(dir.join("s-0.wav")).unwrap();
        let before = names(&dir);
        assert!(
            matches!(
                fixture.reopen().scan(fixture.reg.take),
                Err(Error::Invalid("unexplained recovered media links"))
            ),
            "{mode}"
        );
        assert!(
            matches!(
                fixture.reopen().decide(&offer, 900, Choice::Attach),
                Err(Error::Invalid("unexplained recovered media links"))
            ),
            "{mode}"
        );
        assert_eq!(fs::read(link).unwrap(), original);
        assert_eq!(fs::read(offer.path).unwrap(), original);
        assert_eq!(fs::read(dir.join("s-0.wav")).unwrap(), original);
        assert_eq!(names(&dir), before);
    }
}

#[test]
fn indeterminate_peer_decision_names_block_new_ids_and_leave_exact_replay_available() {
    let fixture = Fixture::new();
    let a = fixture.pending();
    let b = fixture.another_take();
    let c = Registration {
        take: 211,
        source: 222,
        ..fixture.reg.clone()
    };
    capture(&fixture.store, &c);
    let reopen = fixture.reopen();
    let b_offer = pending(reopen.scan(b.take).unwrap());
    let c_offer = pending(reopen.scan(c.take).unwrap());
    let first = reopen.decide(&a, 900, Choice::Attach).unwrap();
    let third = reopen.decide(&c_offer, 910, Choice::Attach).unwrap();

    let a_dir = fixture.dir(fixture.reg.take);
    let b_dir = fixture.dir(b.take);
    let c_dir = fixture.dir(c.take);
    let before_b = names(&b_dir);
    let before_c = names(&c_dir);
    fs::rename(a_dir.join("d-1"), a_dir.join("d-3")).unwrap();
    let invalid = "unsupported decision generation";
    for operation in [900, 902] {
        assert!(matches!(
            reopen.decide(&b_offer, operation, Choice::Attach),
            Err(Error::Invalid(reason)) if reason == invalid
        ));
    }
    assert!(matches!(
        reopen.undo(&third, 911),
        Err(Error::Invalid(reason)) if reason == invalid
    ));
    assert_eq!(names(&b_dir), before_b);
    assert_eq!(names(&c_dir), before_c);
    assert_eq!(reopen.decide(&c_offer, 910, Choice::Attach).unwrap(), third);
    let scanned = reopen.scan_all().unwrap();
    assert!(matches!(
        &scanned[..],
        [(11, Err(Error::Invalid(reason))), (111, Ok(Scan::Pending(b))), (211, Ok(Scan::Resolved(c)))]
            if *reason == invalid && *b == b_offer && *c == third
    ));

    fs::rename(a_dir.join("d-3"), a_dir.join("d-1")).unwrap();
    assert_eq!(reopen.decide(&a, 900, Choice::Attach).unwrap(), first);
    assert!(matches!(
        reopen.decide(&b_offer, 900, Choice::Attach),
        Err(Error::Conflict)
    ));
    let segment = a_dir.join("s-0.wav");
    let held = a_dir.join(".held-original");
    let original = fs::read(&segment).unwrap();
    fs::rename(&segment, &held).unwrap();
    fs::create_dir(&segment).unwrap();
    assert!(matches!(
        reopen.scan(fixture.reg.take),
        Err(Error::Invalid("invalid media segment path"))
    ));
    let second = reopen.decide(&b_offer, 902, Choice::Attach).unwrap();
    assert_eq!(second.operation, 902);
    assert_eq!(published_decisions(&b_dir), ["d-1"]);
    assert_eq!(
        reopen.undo(&third, 911).unwrap().disposition,
        Disposition::Unplaced
    );
    fs::remove_dir(&segment).unwrap();
    fs::rename(held, &segment).unwrap();
    assert_eq!(fs::read(segment).unwrap(), original);
    assert_eq!(
        reopen.scan(fixture.reg.take).unwrap(),
        Scan::Resolved(first)
    );
}

#[test]
fn post_close_payload_cannot_change_receipts_but_invalid_progress_paths_still_refuse() {
    for intact in [false, true] {
        let fixture = Fixture::new();
        let offer = fixture.pending();
        let peer = fixture.another_take();
        let reopened = fixture.reopen();
        let initial = reopened.decide(&offer, 900, Choice::Attach).unwrap();
        let dir = fixture.dir(fixture.reg.take);
        let original = fs::read(dir.join("s-0.wav")).unwrap();
        let suffix = dir.join("p-3");
        let other_record = fixture.dir(peer.take).join("p-0");
        let tail = if intact {
            fs::read(&other_record).unwrap()
        } else {
            b"torn".to_vec()
        };
        fs::write(&suffix, &tail).unwrap();
        let current = reopened.evidence(fixture.reg.take).unwrap();
        assert_eq!(current.generation, offer.evidence.generation);
        assert_eq!(current.digest, offer.evidence.digest);
        assert_eq!(current.status, Status::Interrupted);
        assert_eq!(current.damaged_at, Some(3));
        assert_eq!(current.extents, offer.evidence.extents);
        assert_eq!(
            reopened.scan(fixture.reg.take).unwrap(),
            Scan::Resolved(initial.clone())
        );
        assert_eq!(
            reopened.decide(&offer, 900, Choice::Attach).unwrap(),
            initial
        );
        let undo = reopened.undo(&initial, 901).unwrap();
        assert_eq!(undo.offer, offer);
        assert_eq!(undo.disposition, Disposition::Unplaced);
        assert_eq!(reopened.evidence(fixture.reg.take).unwrap(), current);
        assert_eq!(
            reopened.decide(&offer, 900, Choice::Attach).unwrap(),
            initial
        );
        assert_eq!(reopened.undo(&initial, 901).unwrap(), undo);
        assert_eq!(
            reopened.scan(fixture.reg.take).unwrap(),
            Scan::Resolved(undo)
        );
        assert_eq!(fs::read(dir.join("s-0.wav")).unwrap(), original);
        assert_eq!(fs::read(&suffix).unwrap(), tail);

        fs::copy(&other_record, dir.join("p-65536")).unwrap();
        assert!(matches!(
            reopened.evidence(fixture.reg.take),
            Err(Error::Invalid("invalid progress record path"))
        ));
        fs::remove_file(dir.join("p-65536")).unwrap();
        fs::remove_file(&suffix).unwrap();
        symlink(other_record, suffix).unwrap();
        assert!(matches!(
            reopened.scan(fixture.reg.take),
            Err(Error::Invalid("invalid progress record path"))
        ));
    }
}

#[test]
fn post_cancellation_progress_is_damage_without_an_invented_start() {
    let fixture = Fixture::new();
    let other = Registration {
        take: 111,
        source: 122,
        ..fixture.reg.clone()
    };
    let mut recorder = Recorder::prepare(setup()).unwrap();
    recorder.arm(&fixture.store, other.clone(), 256).unwrap();
    assert_eq!(recorder.stop().unwrap(), Stop::Cancelled);
    assert!(recorder.join().unwrap().error.is_none());
    let Scan::NoVerifiedData(cancelled) = fixture.reopen().scan(other.take).unwrap() else {
        panic!("cancelled take cannot offer media")
    };
    assert_eq!(cancelled.status, Status::Cancelled);
    let prefix = fixture.dir(other.take).join("p-0");
    let bytes = fs::read(&prefix).unwrap();
    fs::copy(
        fixture.dir(fixture.reg.take).join("p-0"),
        fixture.dir(other.take).join("p-1"),
    )
    .unwrap();
    let Scan::NoVerifiedData(damaged) = fixture.reopen().scan(other.take).unwrap() else {
        panic!("stray progress cannot supply a start")
    };
    assert_eq!(damaged.damaged_at, Some(1));
    assert_eq!(damaged.status, Status::Interrupted);
    assert_eq!(damaged.generation, cancelled.generation);
    assert_eq!(damaged.digest, cancelled.digest);
    assert_eq!(damaged.origin, None);
    assert!(damaged.extents.is_empty());
    assert_eq!(fs::read(prefix).unwrap(), bytes);
}
