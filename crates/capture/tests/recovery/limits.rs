use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use librecompose_capture::{Hooks, Point};

use super::{
    Capture, Choice, Error, PERIOD, Recorder, Scan, Temp, check_markers, open_store, originals,
    pending, present, process, registration, setup, take_path,
};

const CUT: &str = "recovered WAV linked, stage still present";

struct AtRecoveredLink;

impl Hooks for AtRecoveredLink {
    fn check(&self, point: Point) -> std::io::Result<()> {
        if point == Point::RecoveredLinked {
            process::interrupt(CUT);
        }
        Ok(())
    }
}

pub(super) fn exit_after_link(path: &Path) {
    let store = open_store(path).with_hooks(AtRecoveredLink);
    let result = store.scan(registration().take);
    panic!("expected process exit after linking: {result:?}");
}

fn names(dir: &Path) -> BTreeSet<OsString> {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect()
}

#[test]
fn an_alternate_recovered_wav_survives_exit_while_its_stage_is_linked() {
    let fixture = Temp::new();
    let path = fixture.path();
    fs::create_dir(path.join("store")).unwrap();
    let store = open_store(path);
    let reg = registration();
    let take = reg.take;
    let mut recorder = Recorder::prepare(setup()).unwrap();
    recorder.arm(&store, reg, PERIOD).unwrap();
    assert_eq!(present(&mut recorder, 0, PERIOD), Capture::Admitted);
    recorder.stop().unwrap();
    recorder.close();
    assert!(recorder.join().unwrap().is_complete());
    drop(recorder);

    let canonical = pending(&store);
    let audio = fs::read(&canonical.path).unwrap();
    let mut damaged = audio.clone();
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(&canonical.path, &damaged).unwrap();
    let dir = take_path(path);
    let before = names(&dir);
    let originals_before = originals(path);

    let mut child = process::ChildFixture::spawn(path, "repair-link", "recovered-linked");
    child.reached(CUT);
    assert!(matches!(store.scan(take), Err(Error::Busy)));
    let both = names(&dir);
    let added: Vec<_> = both
        .difference(&before)
        .map(|name| dir.join(name))
        .collect();
    let [stage, repaired] = added.as_slice() else {
        panic!("one new stage and one new WAV: {added:?}");
    };
    let linked = fs::metadata(repaired).unwrap();
    let staged = fs::metadata(stage.join("recovered.wav")).unwrap();
    assert_eq!(linked.nlink(), 2);
    assert_eq!((linked.dev(), linked.ino()), (staged.dev(), staged.ino()));
    child.resume_at_cut();

    let recovered = pending(&open_store(path));
    assert_eq!(&recovered.path, repaired);
    assert_eq!(pending(&open_store(path)), recovered);
    assert_eq!(recovered.evidence, canonical.evidence);
    assert_eq!(fs::read(repaired).unwrap(), audio);
    check_markers(&audio, 0, PERIOD);
    assert_eq!(fs::read(canonical.path).unwrap(), damaged);
    assert_eq!(originals(path), originals_before);
    assert_eq!(names(&dir), both);
}

#[test]
#[ignore = "uses the full recovery directory budget; run separately on a guarded fixture volume"]
fn recovered_media_needs_two_names_and_reopens_at_the_limit_after_exit() {
    const LIMIT: usize = 131_080;
    let fixture = Temp::new();
    let path = fixture.path();
    fs::create_dir(path.join("store")).unwrap();
    let store = open_store(path);
    let reg = registration();
    let take = reg.take;
    let mut recorder = Recorder::prepare(setup()).unwrap();
    recorder.arm(&store, reg, PERIOD).unwrap();
    assert_eq!(present(&mut recorder, 0, PERIOD), Capture::Admitted);
    recorder.stop().unwrap();
    recorder.close();
    assert!(recorder.join().unwrap().is_complete());
    drop(recorder);

    let dir = take_path(path);
    let original = originals(path);
    let used = names(&dir).len();
    assert_eq!(used, 6);
    for index in used..LIMIT - 2 {
        File::create_new(dir.join(format!(".fixture-padding-{index}"))).unwrap();
    }
    let spare = dir.join(".fixture-padding-spare");
    File::create_new(&spare).unwrap();
    let crowded = names(&dir);
    assert_eq!(crowded.len(), LIMIT - 1);
    assert!(matches!(
        store.scan(take),
        Err(Error::Invalid("no room to publish recovered media"))
    ));
    assert_eq!(names(&dir), crowded);
    assert_eq!(originals(path), original);
    fs::remove_file(&spare).unwrap();

    let before = names(&dir);
    let mut child = process::ChildFixture::spawn(path, "recovery-link", "recovered-linked");
    child.reached(CUT);
    assert!(matches!(store.scan(take), Err(Error::Busy)));
    let cut = names(&dir);
    let added: Vec<_> = cut.difference(&before).map(|name| dir.join(name)).collect();
    assert_eq!(cut.len(), LIMIT);
    let [stage, wav] = added.as_slice() else {
        panic!("one staged directory and one recovered WAV must coexist: {added:?}");
    };
    assert!(
        stage
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with(".staged-media-")
    );
    assert!(stage.is_dir());
    assert!(
        wav.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("recovered-")
    );
    let wav_bytes = fs::read(wav).unwrap();
    check_markers(&wav_bytes, 0, PERIOD);
    let published = fs::metadata(wav).unwrap();
    let staged = fs::metadata(stage.join("recovered.wav")).unwrap();
    assert_eq!(published.nlink(), 2);
    assert_eq!(
        (staged.dev(), staged.ino()),
        (published.dev(), published.ino())
    );
    child.resume_at_cut();
    let reopened = open_store(path);
    let offer = pending(&reopened);
    assert_eq!(offer.path, fs::canonicalize(wav).unwrap());
    assert_eq!(pending(&open_store(path)), offer);
    assert_eq!(names(&dir), cut);

    File::create_new(&spare).unwrap();
    let over_budget = names(&dir);
    assert_eq!(over_budget.len(), LIMIT + 1);
    assert!(matches!(
        reopened.scan(take),
        Err(Error::Invalid("capture directory entry limit"))
    ));
    assert!(matches!(
        reopened.decide(&offer, 81, Choice::Attach),
        Err(Error::Invalid("capture directory entry limit"))
    ));
    assert_eq!(names(&dir), over_budget);
    fs::remove_file(spare).unwrap();

    let receipt = reopened.decide(&offer, 81, Choice::Attach).unwrap();
    assert_eq!(
        open_store(path).scan(take).unwrap(),
        Scan::Resolved(receipt)
    );
    assert_eq!(fs::read(wav).unwrap(), wav_bytes);
    assert_eq!(originals(path), original);
    assert_eq!(
        names(&dir),
        cut.into_iter().chain([OsString::from("d-1")]).collect()
    );
    println!("recovered {PERIOD} frames after exit with {LIMIT} ordinary names");
}
