mod common;
#[path = "recovery/limits.rs"]
mod limits;
#[path = "recovery/matrix.rs"]
mod matrix;
#[path = "recovery/ownership.rs"]
mod ownership;
#[path = "recovery/process.rs"]
mod process;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::{Temp, registration, setup};
use librecompose_audio_handoff::{Capture, Report};
use librecompose_capture::{
    Choice, Disposition, Error, Finish, Offer, Recorder, Scan, Status, Store,
};

const ATTACH: u128 = 31;
const CLOSE_CUT: &str = "checked close before attachment";
const PERIOD: usize = 256;

#[test]
fn closed_take_is_offered_once() {
    if let Some((action, directory)) = process::settings() {
        match action.as_str() {
            "attach" => {
                let store = open_store(&directory);
                let offer = pending(&store);
                check_closed(&offer);
                // The old criterion excludes a closed take despite the absence
                // of a project disposition.
                let open_only = usize::from(offer.evidence.status == Status::Interrupted);
                assert_eq!(open_only, 0);
                println!("open_only_candidates={open_only}");
                let receipt = store.decide(&offer, ATTACH, Choice::Attach).unwrap();
                assert_eq!(receipt.offer, offer);
                assert_eq!(receipt.operation, ATTACH);
                assert_eq!(receipt.disposition, Disposition::Attached);
                println!(
                    "receipt generation={} operation={ATTACH}",
                    receipt.generation
                );
            }
            "recovered-linked" => limits::exit_after_link(&directory),
            "bound-store-root" => ownership::verify_bound_root(&directory),
            "distinct-device-endpoints" => ownership::verify_distinct_endpoints(&directory),
            _ => matrix::run_child(&action, &directory),
        }
        return;
    }

    let fixture = Temp::new();
    let directory = fixture.path();
    fs::create_dir(directory.join("store")).unwrap();
    let mut child = process::ChildFixture::spawn(directory, "writer", "close");
    child.reached(CLOSE_CUT);
    let store = open_store(directory);
    assert!(matches!(store.scan(registration().take), Err(Error::Busy)));
    child.resume_at_cut();

    let original = originals(directory);
    let take = take_path(directory);
    assert!(!take.join("d-1").exists());
    let names = original.keys().filter(|name| name.starts_with("s-"));
    assert_eq!(names.count(), 13);
    for segment in 0..13 {
        let bytes = &original[&format!("s-{segment}.wav")];
        let first = 1024 + segment * 512;
        check_markers(bytes, first, first + 512);
    }
    let output = process::ChildFixture::spawn(directory, "opener", "attach").complete(0);
    assert!(output.contains("open_only_candidates=0"), "{output}");
    assert!(
        output.contains("receipt generation=1 operation=31"),
        "{output}"
    );

    let Scan::Resolved(receipt) = store.scan(registration().take).unwrap() else {
        panic!("rescan must return the receipt without a duplicate offer");
    };
    check_closed(&receipt.offer);
    assert_eq!(receipt.disposition, Disposition::Attached);
    assert_eq!(receipt.choice, Choice::Attach);
    assert_eq!(receipt.operation, ATTACH);
    assert_eq!(receipt.generation, 1);
    let retry = store
        .decide(&receipt.offer, ATTACH, Choice::Attach)
        .unwrap();
    assert_eq!(retry, receipt);
    assert_eq!(originals(directory), original);
    assert_eq!(
        fs::read_dir(take)
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| entry
                .file_name()
                .to_string_lossy()
                .starts_with("recovered-"))
            .count(),
        1
    );
    println!(
        "open_only_candidates=0 offers=1 receipts=1 peak_queue=6656 dropped=0 rollover=12 gaps=0 \
         device=1024..7680 source=0..6656 project=47904..54560 stop=Stopped"
    );
}

fn present(recorder: &mut Recorder, first: usize, frames: usize) -> Capture {
    let input: [Vec<f32>; 6] = std::array::from_fn(|channel| {
        (first..first + frames)
            .map(|device| (8 * device + channel + 1) as f32)
            .collect()
    });
    let views = input.each_ref().map(Vec::as_slice);
    let mut output = vec![0.0; frames];
    let Report::Period(report) =
        recorder
            .callback()
            .unwrap()
            .period(first as u64, frames, &views, &mut [&mut output])
    else {
        panic!("generated callback failed at device frame {first}");
    };
    report.capture
}

fn pending(store: &Store) -> Offer {
    match store.scan(registration().take).unwrap() {
        Scan::Pending(offer) => offer,
        other => panic!("required one pending offer: {other:?}"),
    }
}

fn check_closed(offer: &Offer) {
    assert_eq!(offer.registration, registration());
    assert_eq!(
        offer.evidence.status,
        Status::Closed {
            at: 7680,
            reason: Finish::Stopped
        }
    );
    assert_eq!(offer.evidence.origin, Some(1024));
    assert_eq!(offer.evidence.segments, 13);
    assert_eq!(offer.evidence.uncertain_bytes, 0);
    assert_eq!(offer.evidence.extents.len(), 1);
    let extent = &offer.evidence.extents[0];
    assert_eq!(extent.device, 1024..7680);
    assert_eq!(extent.source, 0..6656);
    assert_eq!(extent.project, 47904..54560);
    assert_eq!(extent.file, Some(0..6656));
    let contents = fs::read(&offer.path).unwrap();
    check_markers(&contents, 1024, 7680);
    assert_eq!(
        &contents[56..64],
        &[8194.0f32.to_le_bytes(), 8193.0f32.to_le_bytes()].concat()
    );
    assert_eq!(
        &contents[contents.len() - 8..],
        &[61434.0f32.to_le_bytes(), 61433.0f32.to_le_bytes()].concat()
    );
}

fn check_markers(bytes: &[u8], first: usize, end: usize) {
    let payload = check_wav(bytes, end - first);
    for (device, frame) in (first..end).zip(payload) {
        // Literal ordered channels independent of the capture selection.
        assert_eq!(
            frame[..4],
            ((8 * device + 2) as f32).to_le_bytes(),
            "input 1 at {device}"
        );
        assert_eq!(
            frame[4..],
            ((8 * device + 1) as f32).to_le_bytes(),
            "input 0 at {device}"
        );
    }
}

fn check_wav(bytes: &[u8], frames: usize) -> &[[u8; 8]] {
    assert_eq!(bytes.len(), 56 + 8 * frames);
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[4..8], &(48 + 8 * frames as u32).to_le_bytes());
    assert_eq!(&bytes[8..16], b"WAVEfmt ");
    assert_eq!(&bytes[16..20], &16u32.to_le_bytes());
    assert_eq!(&bytes[20..24], &[3, 0, 2, 0]); // IEEE float, two channels.
    assert_eq!(&bytes[24..28], &48000u32.to_le_bytes());
    assert_eq!(&bytes[28..32], &384000u32.to_le_bytes());
    assert_eq!(&bytes[32..36], &[8, 0, 32, 0]);
    assert_eq!(&bytes[36..44], b"fact\x04\x00\x00\x00");
    assert_eq!(&bytes[44..48], &(frames as u32).to_le_bytes());
    assert_eq!(&bytes[48..52], b"data");
    assert_eq!(&bytes[52..56], &(8 * frames as u32).to_le_bytes());
    let (payload, partial) = bytes[56..].as_chunks();
    assert!(partial.is_empty());
    payload
}

fn open_store(directory: &Path) -> Store {
    Store::new(directory.join("store"), registration().lineage)
}

fn take_path(directory: &Path) -> std::path::PathBuf {
    directory.join("store").join("take-11")
}

fn originals(directory: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(take_path(directory))
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter_map(|entry| {
            let name = entry.file_name().into_string().unwrap();
            (name == "registration"
                || name == "source-reservation"
                || name.starts_with(".staged-source-reservation")
                || name.starts_with("s-")
                || name.starts_with("p-")
                || name.starts_with(".staged-p-")
                || name.starts_with(".staged-registration"))
            .then(|| (name, fs::read(entry.path()).unwrap()))
        })
        .collect()
}
