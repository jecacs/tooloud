use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{Duration, Instant};

use super::{
    Capture, Choice, Disposition, Error, Fail, Fixture, Offer, Point, Record, Recorder, Report,
    Scan, Stop, Store, Temp, pending, published_decisions, registration, setup,
};

fn names(dir: &Path) -> BTreeSet<OsString> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect()
}

fn hold_stages(dir: &Path, generation: u64, count: u32) {
    for index in 0..count {
        File::create_new(dir.join(format!(".staged-d-{generation}-{index}"))).unwrap();
    }
}

fn decisions_survive_lost_sync(store: &Store, dir: &Path, offer: &Offer) {
    let take = offer.registration.take;
    let fault = store
        .clone()
        .with_hooks(Fail(Point::Directory(Record::Decision)));
    let before = names(dir);
    assert!(matches!(
        fault.decide(offer, 71, Choice::Attach),
        Err(Error::Unknown("published record directory sync"))
    ));
    let Scan::Resolved(attached) = store.scan(take).unwrap() else {
        panic!("visible attachment must reconcile under fresh custody")
    };
    assert_eq!(attached.offer, *offer);
    assert_eq!((attached.operation, attached.generation), (71, 1));
    assert_eq!(attached.disposition, Disposition::Attached);
    assert_eq!(store.decide(offer, 71, Choice::Attach).unwrap(), attached);

    assert!(matches!(
        fault.undo(&attached, 72),
        Err(Error::Unknown("published record directory sync"))
    ));
    let Scan::Resolved(undone) = store.scan(take).unwrap() else {
        panic!("visible Undo must reconcile under fresh custody")
    };
    assert_eq!(undone.offer, *offer);
    assert_eq!((undone.operation, undone.generation), (72, 2));
    assert_eq!(undone.disposition, Disposition::Unplaced);

    let decision_bytes = |generation| fs::read(dir.join(format!("d-{generation}"))).unwrap();
    let records = [decision_bytes(1), decision_bytes(2)];
    let expected_names = before
        .into_iter()
        .chain(["d-1", ".staged-d-1-1023", "d-2", ".staged-d-2-1023"].map(OsString::from))
        .collect();
    assert_eq!(names(dir), expected_names);
    for generation in 1..=2 {
        let decision = fs::metadata(dir.join(format!("d-{generation}"))).unwrap();
        let stage = fs::metadata(dir.join(format!(".staged-d-{generation}-1023"))).unwrap();
        assert_eq!(decision.nlink(), 2);
        assert_eq!((decision.dev(), decision.ino()), (stage.dev(), stage.ino()));
    }

    assert_eq!(store.decide(offer, 71, Choice::Attach).unwrap(), attached);
    assert_eq!(store.undo(&attached, 72).unwrap(), undone);
    assert_eq!(store.scan(take).unwrap(), Scan::Resolved(undone));
    assert_eq!(published_decisions(dir), ["d-1", "d-2"]);
    assert_eq!(names(dir), expected_names);
    assert_eq!([decision_bytes(1), decision_bytes(2)], records);
}

#[test]
fn each_last_decision_stage_survives_unknown_sync_and_exact_replay() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    let dir = fixture.dir(fixture.reg.take);
    let original = fs::read(dir.join("s-0.wav")).unwrap();
    hold_stages(&dir, 1, 1023);
    hold_stages(&dir, 2, 1023);
    decisions_survive_lost_sync(&fixture.reopen(), &dir, &offer);
    assert_eq!(fs::read(dir.join("s-0.wav")).unwrap(), original);
}

#[test]
fn exhausted_decision_stages_refuse_before_writing_and_keep_old_receipts() {
    let fixture = Fixture::new();
    let offer = fixture.pending();
    let dir = fixture.dir(fixture.reg.take);
    let original = fs::read(dir.join("s-0.wav")).unwrap();
    hold_stages(&dir, 1, 1024);
    let before = names(&dir);
    assert!(matches!(
        fixture.reopen().decide(&offer, 71, Choice::Attach),
        Err(Error::Invalid("too many abandoned record staging files"))
    ));
    assert_eq!(
        fixture.reopen().scan(fixture.reg.take).unwrap(),
        Scan::Pending(offer)
    );
    assert_eq!(names(&dir), before);
    assert_eq!(fs::read(dir.join("s-0.wav")).unwrap(), original);

    let fixture = Fixture::new();
    let offer = fixture.pending();
    let dir = fixture.dir(fixture.reg.take);
    let original = fs::read(dir.join("s-0.wav")).unwrap();
    let attached = fixture.store.decide(&offer, 71, Choice::Attach).unwrap();
    let receipt_bytes = fs::read(dir.join("d-1")).unwrap();
    hold_stages(&dir, 2, 1024);
    let before = names(&dir);
    assert!(matches!(
        fixture.reopen().undo(&attached, 72),
        Err(Error::Invalid("too many abandoned record staging files"))
    ));
    assert_eq!(
        fixture.reopen().decide(&offer, 71, Choice::Attach).unwrap(),
        attached
    );
    assert_eq!(
        fixture.reopen().scan(fixture.reg.take).unwrap(),
        Scan::Resolved(attached)
    );
    assert_eq!(published_decisions(&dir), ["d-1"]);
    assert_eq!(fs::read(dir.join("d-1")).unwrap(), receipt_bytes);
    assert_eq!(names(&dir), before);
    assert_eq!(fs::read(dir.join("s-0.wav")).unwrap(), original);
}

#[test]
#[ignore = "uses the full 65,536-record journal; run separately on a guarded fixture volume"]
fn full_journal_and_full_directory_replay_both_decisions() {
    const FRAMES: u64 = 65_534;
    const ORDINARY_LIMIT: usize = 131_080;
    let temp = Temp::new();
    let mut reg = registration();
    reg.segment_frames = 1;
    let reopen = || Store::new(temp.path(), reg.lineage);
    let mut cfg = setup();
    cfg.queue_frames = 65_536;
    let mut recorder = Recorder::prepare(cfg).unwrap();
    recorder.arm(&reopen(), reg.clone(), 4096).unwrap();
    let mut first = 0;
    while first < FRAMES {
        let count = (FRAMES - first).min(256) as usize;
        let dry = [[0.125; 256], [-0.375; 256]];
        let input = std::array::from_fn::<_, 6, _>(|channel| &dry[channel % 2][..count]);
        let mut output = [0.0; 256];
        let result =
            recorder
                .callback()
                .unwrap()
                .period(first, count, &input, &mut [&mut output[..count]]);
        assert!(matches!(result, Report::Period(period) if period.capture == Capture::Admitted));
        first += count as u64;
    }
    assert_eq!(recorder.stop().unwrap(), Stop::Ending);
    recorder.close();
    let deadline = Instant::now() + Duration::from_secs(60);
    let report = loop {
        match recorder.join() {
            Err(Error::Busy) if Instant::now() < deadline => continue,
            result => break result.unwrap(),
        }
    };
    assert!(report.is_complete(), "{report:?}");
    assert_eq!(report.stats.confirmed_frames, FRAMES);
    drop(recorder);

    let dir = temp.path().join("take-11");
    let original = |segment| fs::read(dir.join(format!("s-{segment}.wav"))).unwrap();
    let originals: Vec<_> = (0..FRAMES).map(original).collect();
    let offer = pending(reopen().scan(reg.take).unwrap());
    assert_eq!(offer.evidence.generation, 65_536);
    assert_eq!(offer.evidence.segments as u64, FRAMES);
    assert_eq!(offer.evidence.extents[0].file, Some(0..FRAMES));
    let recovered = fs::read(&offer.path).unwrap();
    let bits = [(-0.375f32).to_le_bytes(), 0.125f32.to_le_bytes()].concat();
    assert_eq!(recovered.len(), 56 + 8 * FRAMES as usize);
    let (frames, partial) = recovered[56..].as_chunks::<8>();
    assert!(partial.is_empty());
    assert!(frames.iter().all(|frame| frame.as_slice() == bits));

    let witness = dir.join("source-reservation");
    let reservation = fs::read(&witness).unwrap();
    let used = names(&dir).len();
    assert_eq!(used, 131_073);
    for index in used..ORDINARY_LIMIT {
        File::create_new(dir.join(format!(".fixture-padding-{index}"))).unwrap();
    }
    hold_stages(&dir, 1, 1023);
    hold_stages(&dir, 2, 1023);
    decisions_survive_lost_sync(&reopen(), &dir, &offer);
    assert_eq!(names(&dir).len(), ORDINARY_LIMIT + 2 * 1025);
    assert_eq!(fs::read(&offer.path).unwrap(), recovered);
    assert_eq!(fs::read(witness).unwrap(), reservation);
    for (segment, bytes) in (0..FRAMES).zip(originals) {
        assert_eq!(original(segment), bytes, "segment {segment}");
    }
    println!("{FRAMES} frames, 65,536 records, 133,130 names, two recovered decisions");
}
