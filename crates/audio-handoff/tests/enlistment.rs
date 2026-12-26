#![allow(clippy::disallowed_macros, clippy::disallowed_methods)]

use std::sync::Arc;
use std::thread;

use librecompose_audio_handoff::{
    AttachError, Enlistment, Epoch, Gone, Handoff, Mode, OpenWorkerError, Output, Polling, Report,
    Setup, SharedRegion, Silence, Worker,
};

type Memory = Arc<SharedRegion>;

const SETUP: Setup = Setup {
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

fn before_first_period() -> (Handoff<Memory, Polling>, Memory) {
    let layout = SETUP.layout().unwrap();
    let region = Arc::new(SharedRegion::new(layout));
    (
        SETUP.prepare(Arc::clone(&region), Polling::new()).unwrap(),
        region,
    )
}

fn present(handoff: &mut Handoff<Memory, Polling>, first: u64) -> Output {
    let report = handoff
        .callback
        .period(first, 1, &[&[0.25]], &mut [&mut [0.0]]);
    let Report::Period(period) = report else {
        panic!("the call was a period: {report:?}");
    };
    period.output
}

fn check_foreign_proof(finish: impl FnOnce(Enlistment, Worker<Memory>) -> Gone) {
    let (mut original, _) = before_first_period();
    let (mut current, _) = before_first_period();
    let previous = original.control.enlist().unwrap();
    let first = current.control.enlist().unwrap();
    assert_eq!(previous.generation(), first.generation());
    let worker = original.control.open_worker(&previous).unwrap();
    original.control.attach(&previous).unwrap();
    let mut holding = current.control.open_worker(&first).unwrap();
    current.control.attach(&first).unwrap();
    present(&mut current, 0);
    assert_eq!(holding.take().unwrap().first, 0);

    let gone = finish(previous, worker);
    assert!(!current.control.reclaim(gone));
    assert_eq!(current.control.owed(), Some((first.generation(), 1)));

    // The second slot is held by another worker. A third worker can receive
    // an offer only once a genuine local proof releases a slot.
    let second = current.control.enlist().unwrap();
    let mut another = current.control.open_worker(&second).unwrap();
    current.control.attach(&second).unwrap();
    present(&mut current, 1);
    assert_eq!(another.take().unwrap().first, 1);

    let third = current.control.enlist().unwrap();
    let mut replacement = current.control.open_worker(&third).unwrap();
    current.control.attach(&third).unwrap();
    assert_eq!(present(&mut current, 2), Output::Silent(Silence::Missed));
    assert!(replacement.take().is_none());
    assert_eq!(present(&mut current, 3), Output::Silent(Silence::NoSlot));
    assert!(replacement.take().is_none());

    assert!(current.control.reclaim(Gone::returned(holding).unwrap()));
    present(&mut current, 4);
    assert_eq!(replacement.take().unwrap().first, 4);
}

#[test]
fn a_returned_worker_cannot_reclaim_a_slot_of_another_preparation() {
    check_foreign_proof(|_, worker| Gone::returned(worker).unwrap());
}

#[test]
fn a_joined_worker_cannot_reclaim_a_slot_of_another_preparation() {
    check_foreign_proof(|enlistment, worker| {
        let thread = thread::spawn(move || drop(worker));
        let (gone, result) = Gone::joined(enlistment, thread);
        result.unwrap();
        gone
    });
}

#[test]
fn attachment_and_local_open_require_the_original_registration() {
    let foreign = {
        let (mut original, _) = before_first_period();
        original.control.enlist().unwrap()
    };
    let (mut current, _) = before_first_period();
    let local = current.control.enlist().unwrap();
    assert_eq!(foreign.generation(), local.generation());

    assert_eq!(current.control.attach(&foreign), Err(AttachError));
    assert_eq!(
        current.control.open_worker(&foreign).unwrap_err(),
        OpenWorkerError::Unavailable
    );
    let worker = current.control.open_worker(&local).unwrap();
    assert_eq!(
        current.control.open_worker(&local.clone()).unwrap_err(),
        OpenWorkerError::Unavailable
    );
    current.control.attach(&local).unwrap();
    assert!(current.control.reclaim(Gone::returned(worker).unwrap()));
}

#[test]
fn a_worker_opened_by_number_cannot_supply_a_local_return_proof() {
    let (mut handoff, region) = before_first_period();
    let enlistment = handoff.control.enlist().unwrap();
    let worker = Worker::open(region, SETUP.layout().unwrap(), enlistment.generation()).unwrap();
    assert!(Gone::returned(worker).is_none());
}
