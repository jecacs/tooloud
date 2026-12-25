//! Record generated counters, leave the take unattached, then reconcile twice.
//! The process-exit variant with supervision lives in tests/recovery.rs.
#[path = "../tests/common/mod.rs"]
mod common;

use common::{Temp, registration, setup};
use librecompose_audio_handoff::{Capture, Report, Stop};
use librecompose_capture::{Choice, Disposition, Recorder, Result, Scan, Store};
use std::fs;

fn record(store: &Store) -> Result<()> {
    let mut device = Recorder::prepare(setup())?;
    for period in 0..=30 {
        match period {
            4 => device.arm(store, registration(), 512)?,
            30 => assert_eq!(device.stop()?, Stop::Ending),
            _ => {}
        }
        let first = period * 256;
        let inputs: [[f32; 256]; 6] = std::array::from_fn(|input| {
            std::array::from_fn(|i| (8 * (first + i as u64) + input as u64 + 1) as f32)
        });
        let result = device.callback()?.period(
            first,
            256,
            &inputs.each_ref().map(|samples| samples.as_slice()),
            &mut [&mut [0.0; 256]],
        );
        let Report::Period(report) = result else {
            panic!("unexpected callback result {result:?}")
        };
        let expected = if (4..30).contains(&period) {
            Capture::Admitted
        } else {
            Capture::NoTake
        };
        assert_eq!(report.capture, expected);
    }
    let report = device.join()?;
    if let Some(error) = report.error {
        return Err(error);
    }
    println!(
        "confirmed {} frames, end {:?}",
        report.stats.confirmed_frames, report.end
    );
    Ok(())
}

fn main() -> Result<()> {
    let temp = Temp::new();
    let reg = registration();
    let open = || Store::new(temp.path(), reg.lineage);
    record(&open())?;

    let dir = temp.path().join(format!("take-{}", reg.take));
    let originals = fs::read_dir(&dir)?
        .map(|entry| {
            let path = entry?.path();
            let bytes = fs::read(&path)?;
            std::io::Result::Ok((path, bytes))
        })
        .collect::<std::io::Result<Vec<_>>>()?;
    let Scan::Pending(offer) = open().scan(reg.take)? else {
        panic!("expected a closed, unattached take")
    };
    println!(
        "take {} inputs {:?}, {} segments, {} unverified bytes",
        reg.take,
        offer.registration.inputs,
        offer.evidence.segments,
        offer.evidence.uncertain_bytes
    );
    for extent in &offer.evidence.extents {
        println!(
            "device {:?}, source {:?}, project {:?}, file {:?}",
            extent.device, extent.source, extent.project, extent.file
        );
    }
    let bytes = fs::read(&offer.path)?;
    assert_eq!(bytes.len(), 56 + 6656 * 8);
    let (frames, partial) = bytes[56..].as_chunks::<8>();
    assert!(partial.is_empty());
    for (device, pair) in (1024..7680).zip(frames) {
        assert_eq!(pair[..4], ((8 * device + 2) as f32).to_le_bytes());
        assert_eq!(pair[4..], ((8 * device + 1) as f32).to_le_bytes());
    }
    let receipt = open().decide(&offer, 71, Choice::Attach)?;
    assert_eq!(receipt.disposition, Disposition::Attached);
    assert_eq!(open().scan(reg.take)?, Scan::Resolved(receipt.clone()));
    for (path, original) in originals {
        assert_eq!(fs::read(path)?, original);
    }
    println!(
        "operation {}: {:?}, same receipt on rescan, no new offer, originals unchanged",
        receipt.operation, receipt.disposition
    );
    Ok(())
}
