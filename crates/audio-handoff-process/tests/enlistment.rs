use std::process::Command;
use std::sync::Arc;

use librecompose_audio_handoff::{Epoch, Gone, Mode, Polling, Setup};
use librecompose_audio_handoff_process::{RegionFile, WorkerProcess};

#[test]
fn a_reaped_process_cannot_reclaim_a_worker_of_another_preparation() {
    let setup = Setup {
        epoch: Epoch(1),
        rate: 48_000,
        inputs: 1,
        outputs: 1,
        queue_frames: 8,
        slots: 2,
        slot_frames: 1,
        mode: Mode::OnePeriodLater,
        lease: 8,
        hang_limit: 4,
    };
    let layout = setup.layout().unwrap();
    let original_file = RegionFile::create(layout).unwrap();
    let original_region = Arc::new(original_file.map().unwrap());
    let mut original = setup.prepare(original_region, Polling::new()).unwrap();
    let current_file = RegionFile::create(layout).unwrap();
    let current_region = Arc::new(current_file.map().unwrap());
    let mut current = setup.prepare(current_region, Polling::new()).unwrap();
    let previous = original.control.enlist().unwrap();
    let first = current.control.enlist().unwrap();
    assert_eq!(previous.generation(), first.generation());

    let mut worker = current.control.open_worker(&first).unwrap();
    current.control.attach(&first).unwrap();
    current.callback.period(0, 1, &[&[0.25]], &mut [&mut [0.0]]);
    assert_eq!(worker.take().unwrap().first, 0);

    let child = WorkerProcess::start(Command::new("true"), &original_file, &previous).unwrap();
    let (gone, status) = child.reap().unwrap();
    assert!(status.success());
    assert!(!current.control.reclaim(gone));
    assert_eq!(current.control.owed(), Some((first.generation(), 1)));
    assert!(worker.complete());
    assert!(current.control.reclaim(Gone::returned(worker).unwrap()));
}
