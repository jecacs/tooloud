mod fixture;
mod protocol;

use std::fs;
use std::io;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::time::Instant;

use librecompose_audio_handoff::{
    Capture, Counters, Enlistment, Epoch, Generation, Mode, Output, PeriodReport, Report as Period,
    Setup, Silence, Stop,
};

use super::{Recorder, control};
use crate::{
    Error, Evidence, Extent, Finish, Format, Lineage, Offer, Registration, Scan, Stats, Status,
    Store,
};

use fixture::{Fixture, RangeEvent, ReapFailure, Reaper, Role, helper_path};
use protocol::{COMPLETED, FRAMES, HELD, HELD_EXIT};

fn setup(queue_frames: usize) -> Setup {
    Setup {
        epoch: Epoch(7),
        rate: 48_000,
        inputs: 2,
        outputs: 2,
        queue_frames,
        slots: 2,
        slot_frames: FRAMES,
        mode: Mode::OnePeriodLater,
        lease: 48_000,
        hang_limit: 96_000,
    }
}

fn registration() -> Registration {
    Registration {
        lineage: Lineage::Unsaved(3),
        take: 11,
        source: 22,
        epoch: 7,
        rate: 48_000,
        inputs: vec![1, 0],
        format: Format::Float32Le,
        offset: 256,
        placement: 48_000,
        correction: -96,
        segment_frames: 512,
    }
}

#[derive(Clone, Copy)]
enum Wet {
    Silent(Silence),
    Played {
        generation: Generation,
        sequence: u64,
        first: u64,
        gain: f32,
    },
}

fn period(recorder: &mut Recorder, sequence: u64, first: u64, capture: Capture, wet: Wet) {
    let input: [[f32; FRAMES]; 2] = std::array::from_fn(|channel| {
        std::array::from_fn(|offset| (8 * (first + offset as u64) + channel as u64 + 1) as f32)
    });
    let mut output = [[99.0; FRAMES]; 2];
    let actual = recorder.callback().unwrap().period(
        first,
        FRAMES,
        &input.each_ref().map(|channel| channel.as_slice()),
        &mut output.each_mut().map(|channel| channel.as_mut_slice()),
    );
    let expected = match wet {
        Wet::Silent(reason) => Output::Silent(reason),
        Wet::Played {
            generation,
            sequence,
            ..
        } => Output::Played {
            generation,
            sequence,
        },
    };
    assert_eq!(
        actual,
        Period::Period(PeriodReport {
            sequence,
            first,
            frames: 256,
            lost: 0,
            capture,
            output: expected,
        })
    );
    for (channel, samples) in output.iter().enumerate() {
        for (index, sample) in samples.iter().enumerate() {
            let expected = match wet {
                Wet::Silent(_) => 0.0_f32,
                Wet::Played { first, gain, .. } => {
                    let frame = first + index as u64;
                    (8 * frame + [1, 2][channel]) as f32 * gain
                }
            };
            assert_eq!(
                sample.to_bits(),
                expected.to_bits(),
                "wet period {sequence}, channel {channel}, offset {index}"
            );
        }
    }
}

#[test]
#[ignore = "requires the separately built dsp_worker example"]
fn checked_take_across_worker_exit() {
    let helper = helper_path();
    check_schedule(&helper, 1_024, Capture::Admitted);
    check_schedule(&helper, 512, Capture::Full);
}

fn prime_first_worker(
    fixture: &mut Fixture,
    helper: &Path,
    reg: &Registration,
) -> (Enlistment, Instant) {
    let failed = fixture.start_worker(helper, Role::First).unwrap();
    assert_eq!(failed.generation().get(), 1);
    period(
        &mut fixture.recorder,
        0,
        1_024,
        Capture::Admitted,
        Wet::Silent(Silence::Priming),
    );
    fixture.expect_status([COMPLETED, 1, 0, 1_024, 256]);
    let deadline = fixture.hold_writer();
    assert!(matches!(
        Store::new(fixture.path(), reg.lineage).scan(reg.take),
        Err(Error::Busy)
    ));
    (failed, deadline)
}

fn miss_first_worker(
    fixture: &mut Fixture,
    helper: &Path,
    reg: &Registration,
) -> (Enlistment, Instant) {
    let (failed, deadline) = prime_first_worker(fixture, helper, reg);
    let first = failed.generation();
    period(
        &mut fixture.recorder,
        1,
        1_280,
        Capture::Admitted,
        Wet::Played {
            generation: first,
            sequence: 0,
            first: 1_024,
            gain: -0.5,
        },
    );
    fixture.expect_status([HELD, 1, 1, 1_280, 256]);
    assert_eq!(control(&fixture.recorder.control).detach(), Some(first));
    assert_eq!(fixture.recorder.counters().reclaimed, 0);
    period(
        &mut fixture.recorder,
        2,
        1_536,
        Capture::Admitted,
        Wet::Silent(Silence::Missed),
    );
    assert_eq!(fixture.recorder.counters().reclaimed, 0);
    (failed, deadline)
}

fn reap_first_worker(fixture: &mut Fixture, helper: &Path, reg: &Registration) -> Instant {
    let (failed, deadline) = miss_first_worker(fixture, helper, reg);
    fixture.expect_exit(HELD_EXIT);
    assert_eq!(fixture.recorder.counters().reclaimed, 0);
    assert!(control(&fixture.recorder.control).attach(&failed).is_err());
    deadline
}

fn check_schedule(helper: &Path, queue_frames: usize, fourth: Capture) {
    use Capture::{Admitted, NoTake};
    use Silence::NoWorker;
    use Wet::{Played, Silent};

    let reg = registration();
    let mut fixture = Fixture::new(setup(queue_frames), &reg);
    reap_first_worker(&mut fixture, helper, &reg);

    let successor = fixture.start_worker(helper, Role::Successor).unwrap();
    let generation = successor.generation();
    assert_eq!(generation.get(), 2);
    period(&mut fixture.recorder, 3, 1_792, fourth, Silent(NoWorker));
    assert_eq!(fixture.recorder.counters().reclaimed, 1);
    fixture.expect_status([COMPLETED, 2, 3, 1_792, 256]);
    fixture.release_writer();
    fixture.expect_range(RangeEvent::Second);

    period(
        &mut fixture.recorder,
        4,
        2_048,
        Admitted,
        Played {
            generation,
            sequence: 3,
            first: 1_792,
            gain: -0.25,
        },
    );
    fixture.expect_status([COMPLETED, 2, 4, 2_048, 256]);
    assert_eq!(fixture.recorder.stop().unwrap(), Stop::Ending);
    period(
        &mut fixture.recorder,
        5,
        2_304,
        NoTake,
        Played {
            generation,
            sequence: 4,
            first: 2_048,
            gain: -0.25,
        },
    );
    fixture.expect_status([COMPLETED, 2, 5, 2_304, 256]);
    fixture.expect_exit(0);
    assert!(
        control(&fixture.recorder.control)
            .attach(&successor)
            .is_err()
    );
    assert_eq!(control(&fixture.recorder.control).detach(), None);
    let report = fixture.finish_writer();

    let (admitted, dropped, segments, payload, gap, (head, tail), extents) = match fourth {
        Admitted => (
            1_280,
            0,
            3,
            10_240,
            None,
            (1_024..2_304, None),
            vec![Extent {
                device: 1_024..2_304,
                source: 256..1_536,
                project: 48_160..49_440,
                file: Some(0..1_280),
            }],
        ),
        Capture::Full => (
            1_024,
            256,
            2,
            8_192,
            Some(1_792..2_048),
            (1_024..1_792, Some(2_048..2_304)),
            vec![
                Extent {
                    device: 1_024..1_792,
                    source: 256..1_024,
                    project: 48_160..48_928,
                    file: Some(0..768),
                },
                Extent {
                    device: 1_792..2_048,
                    source: 1_024..1_280,
                    project: 48_928..49_184,
                    file: None,
                },
                Extent {
                    device: 2_048..2_304,
                    source: 1_280..1_536,
                    project: 49_184..49_440,
                    file: Some(768..1_024),
                },
            ],
        ),
        NoTake => unreachable!("the fourth period belongs to the take"),
    };
    let complete = fourth == Admitted;
    assert_eq!(
        fixture.recorder.counters(),
        Counters {
            periods: 6,
            admitted_frames: admitted,
            dropped_frames: dropped,
            fallback_frames: 768,
            offered: 5,
            played: 3,
            priming: 1,
            missed: 1,
            no_worker: 1,
            reclaimed: 1,
            ..Counters::default()
        }
    );
    assert_eq!(report.origin, Some(1_024));
    assert_eq!(report.end, Some((2_304, Finish::Stopped)));
    assert_eq!(report.gap_events, u64::from(!complete));
    assert_eq!(report.gaps, gap.as_slice());
    assert_eq!(report.gap_frames, dropped);
    assert!(report.discarded.is_empty());
    assert!(
        report.error.is_none() && report.cleanup_error.is_none(),
        "{report:?}"
    );
    assert_eq!(report.is_complete(), complete);
    assert_eq!(
        report.stats,
        Stats {
            attempted_frames: admitted,
            written_bytes: payload,
            sync_confirmed_frames: admitted,
            confirmed_frames: admitted,
            rollovers: segments - 1,
        }
    );
    let offer = pending(fixture.path(), &reg);
    assert_eq!(offer.registration, reg);
    let evidence = &offer.evidence;
    assert_eq!(evidence.origin, Some(1_024));
    assert_eq!(
        evidence.status,
        Status::Closed {
            at: 2_304,
            reason: Finish::Stopped
        }
    );
    assert_eq!(evidence.extents, extents);
    assert_eq!(evidence.segments, segments);
    assert_verified_media(evidence);
    assert_eq!(evidence.is_complete(), complete);
    assert_wav(
        &offer.path,
        admitted as usize,
        payload as usize,
        head.chain(tail.into_iter().flatten()),
    );
    assert_eq!(pending(fixture.path(), &reg), offer);
    fixture.remove();
    println!(
        "queue={queue_frames} dry={admitted} dropped={dropped} complete={complete} wet_fallback=768 reclaimed=1; fixture removed"
    );
}

fn pending(root: &Path, reg: &Registration) -> Offer {
    let scan = Store::new(root, reg.lineage).scan(reg.take).unwrap();
    let Scan::Pending(offer) = scan else {
        panic!("expected a pending offer, got {scan:?}");
    };
    offer
}

fn chunk<'a>(chunks: &mut &'a [u8], tag: &[u8; 4]) -> &'a [u8] {
    let (header, bytes) = chunks.split_at(8);
    assert_eq!(&header[..4], tag);
    let size = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
    let (data, rest) = bytes.split_at(size);
    *chunks = rest;
    data
}

fn assert_wav(path: &Path, frames: usize, payload: usize, mut device: impl Iterator<Item = u64>) {
    let bytes = fs::read(path).unwrap();
    let mut file = bytes.as_slice();
    let riff = chunk(&mut file, b"RIFF");
    assert!(file.is_empty(), "bytes outside declared RIFF size");
    assert_eq!(riff.len(), 48 + payload);
    assert_eq!(&riff[..4], b"WAVE");
    let mut chunks = &riff[4..];
    assert_eq!(
        chunk(&mut chunks, b"fmt "),
        &[3, 0, 2, 0, 128, 187, 0, 0, 0, 220, 5, 0, 8, 0, 32, 0]
    );
    assert_eq!(chunk(&mut chunks, b"fact"), &(frames as u32).to_le_bytes());
    let data = chunk(&mut chunks, b"data");
    assert_eq!(data.len(), payload);
    assert!(chunks.is_empty(), "unexpected WAV chunks");
    let (pairs, remainder) = data.as_chunks::<8>();
    assert!(remainder.is_empty());
    assert_eq!(pairs.len(), frames);
    for pair in pairs {
        let frame = device.next().expect("unexpected packed WAV frame");
        let expected = [(8 * frame + 2) as f32, (8 * frame + 1) as f32];
        for (sample, expected) in pair.as_chunks::<4>().0.iter().zip(expected) {
            assert_eq!(sample, &expected.to_le_bytes(), "dry device frame {frame}");
        }
    }
    assert_eq!(device.next(), None, "missing packed WAV frames");
}

#[test]
#[ignore = "requires the separately built dsp_worker example"]
fn interrupt_while_writer_is_held() {
    let helper = helper_path();
    let reg = registration();
    let mut fixture = Fixture::new(setup(1_024), &reg);
    let worker = fixture.start_worker(&helper, Role::Interrupt).unwrap();
    assert_eq!(worker.generation().get(), 1);
    period(
        &mut fixture.recorder,
        0,
        1_024,
        Capture::Admitted,
        Wet::Silent(Silence::Priming),
    );
    fixture.expect_status([COMPLETED, 1, 0, 1_024, 256]);
    fixture.hold_writer();
    assert!(matches!(
        Store::new(fixture.path(), reg.lineage).scan(reg.take),
        Err(Error::Busy)
    ));

    // Interrupt the schedule while the writer is held and the real helper
    // is waiting for its last offer. Release the barrier before retiring it.
    fixture.release_writer();
    period(
        &mut fixture.recorder,
        1,
        1_280,
        Capture::Admitted,
        Wet::Played {
            generation: worker.generation(),
            sequence: 0,
            first: 1_024,
            gain: -0.5,
        },
    );
    fixture.expect_status([COMPLETED, 1, 1, 1_280, 256]);
    fixture.expect_exit(0);
    assert_eq!(fixture.recorder.counters().reclaimed, 0);
    let report = fixture.finish_writer();
    assert_eq!(report.origin, Some(1_024));
    assert_eq!(report.end, Some((1_536, Finish::DeviceStopped)));
    assert_eq!(report.stats.confirmed_frames, 512);
    assert!(report.is_complete(), "{report:?}");
    fixture.remove();
    println!(
        "interrupt: writer barrier released, child exited 0 and was reaped, writer joined, fixture removed"
    );
}

#[test]
#[ignore = "requires the separately built dsp_worker example"]
fn expired_hold_prevents_successor() {
    let helper = helper_path();
    let reg = registration();
    let mut fixture = Fixture::new(setup(1_024), &reg);
    let deadline = reap_first_worker(&mut fixture, &helper, &reg);

    // At the deadline the same admission call must refuse a successor and
    // abort the published range acknowledgment, regardless of scheduler timing.
    let refused = fixture
        .start_worker_with(&helper, Role::Successor, || deadline, Reaper::reserve)
        .unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::TimedOut);
    assert_eq!(fixture.start_attempts, 1);
    assert_eq!(control(&fixture.recorder.control).detach(), None);
    let report = fixture.finish_writer();
    assert!(matches!(
        report.error,
        Some(Error::Unknown("published record acknowledgment"))
    ));
    assert!(report.cleanup_error.is_none(), "{report:?}");
    assert_eq!(report.origin, Some(1_024));
    assert_eq!(report.end.map(|(at, _)| at), Some(1_792));
    assert_eq!(
        report.stats,
        Stats {
            attempted_frames: 256,
            written_bytes: 2_048,
            sync_confirmed_frames: 256,
            ..Stats::default()
        }
    );
    assert_no_gaps(&report);
    assert_eq!(
        report.discarded.as_slice(),
        std::slice::from_ref(&(1_024..1_792))
    );
    let path = fixture.path().to_owned();
    drop(fixture);

    // Inspect the retained original under exclusive custody without recovering
    // media or retrying the disputed write.
    let evidence = Store::new(&path, reg.lineage).evidence(reg.take).unwrap();
    assert_eq!(evidence.status, Status::Interrupted);
    assert_eq!(evidence.origin, Some(1_024));
    assert_eq!(evidence.generation, 2);
    assert_eq!(evidence.segments, 1);
    assert_eq!(
        evidence.extents,
        [Extent {
            device: 1_024..1_280,
            source: 256..512,
            project: 48_160..48_416,
            file: Some(0..256),
        }]
    );
    assert_verified_media(&evidence);
    println!(
        "expired hold: first child reaped, zero successor launch attempts, published range retained and checked under custody"
    );
    remove_negative_fixture(&path);
}

#[test]
#[ignore = "requires the separately built dsp_worker example"]
fn reaper_refusal_keeps_custody() {
    let helper = helper_path();
    let reg = registration();
    let mut fixture = Fixture::new(setup(1_024), &reg);
    let refused = fixture
        .start_worker_with(&helper, Role::First, Instant::now, || {
            Err(io::Error::other("injected reaper reservation failure"))
        })
        .unwrap_err();
    assert_eq!(refused.to_string(), "injected reaper reservation failure");
    assert_eq!(fixture.start_attempts, 0);
    assert_eq!(control(&fixture.recorder.control).detach(), None);

    let report = fixture.finish_writer();
    assert!(
        report.error.is_none() && report.cleanup_error.is_none(),
        "{report:?}"
    );
    assert_eq!(report.origin, None);
    assert_eq!(report.end, None);
    assert_eq!(report.stats, Stats::default());
    assert_no_gaps(&report);
    assert!(report.discarded.is_empty());
    let path = fixture.path().to_owned();
    drop(fixture);
    let evidence = Store::new(&path, reg.lineage).evidence(reg.take).unwrap();
    assert_eq!(evidence.status, Status::Cancelled);
    assert_eq!(evidence.origin, None);
    assert_eq!(evidence.generation, 1);
    assert_eq!(evidence.segments, 0);
    assert!(evidence.extents.is_empty());
    assert_verified_media(&evidence);
    println!(
        "reaper refusal: zero worker launch attempts, cancelled fixture retained and checked under custody"
    );
    remove_negative_fixture(&path);
}

#[test]
#[ignore = "requires the separately built dsp_worker example"]
fn watchdog_failure_still_reaps() {
    let helper = helper_path();
    for still_running in [false, true] {
        let reg = registration();
        let mut fixture = Fixture::new(setup(1_024), &reg);
        let worker = if still_running {
            // After completion 0 the live child waits for offer 1. This test
            // never sends it, so a signal from our owned handle ends the wait.
            prime_first_worker(&mut fixture, &helper, &reg).0
        } else {
            let (worker, _) = miss_first_worker(&mut fixture, &helper, &reg);
            fixture.expect_worker_eof();
            worker
        };
        let Err(ReapFailure::Watchdog { error, kill, reap }) =
            fixture.reap_worker_with(|_| Err(io::Error::from_raw_os_error(nix::libc::EMFILE)))
        else {
            panic!("watchdog setup failure must fail the exit gate");
        };
        assert_eq!(error.raw_os_error(), Some(nix::libc::EMFILE));
        kill.expect("cancel the owned worker if still running");
        let status = reap.expect("reap and reclaim with the original handle");
        if still_running {
            assert_eq!(status.signal(), Some(nix::libc::SIGKILL));
        } else {
            assert_eq!(status.code(), Some(HELD_EXIT.into()));
        }
        fixture.assert_no_worker();
        assert!(control(&fixture.recorder.control).attach(&worker).is_err());
        assert_eq!(control(&fixture.recorder.control).detach(), None);
        assert_eq!(
            fixture
                .start_worker(&helper, Role::Successor)
                .unwrap_err()
                .to_string(),
            "successor requires a reaped first child and active writer"
        );
        assert_eq!(fixture.start_attempts, 1);
        fixture.release_writer();
        let report = fixture.finish_writer();

        let (frames, device_end, source_end, project_end, records, segments) = if still_running {
            (256, 1_280, 512, 48_416, 3, 1)
        } else {
            (768, 1_792, 1_024, 48_928, 5, 2)
        };
        assert!(report.is_complete(), "{report:?}");
        assert_eq!(report.origin, Some(1_024));
        assert_eq!(report.end, Some((device_end, Finish::DeviceStopped)));
        assert_eq!(
            report.stats,
            Stats {
                attempted_frames: frames,
                written_bytes: frames * 8,
                sync_confirmed_frames: frames,
                confirmed_frames: frames,
                rollovers: segments - 1,
            }
        );
        assert_no_gaps(&report);
        let path = fixture.path().to_owned();
        drop(fixture);
        let evidence = Store::new(&path, reg.lineage).evidence(reg.take).unwrap();
        assert_eq!(
            evidence.status,
            Status::Closed {
                at: device_end,
                reason: Finish::DeviceStopped
            }
        );
        assert_eq!(evidence.origin, Some(1_024));
        assert_eq!(evidence.generation, records);
        assert_eq!(evidence.segments, segments);
        assert_eq!(
            evidence.extents,
            [Extent {
                device: 1_024..device_end,
                source: 256..source_end,
                project: 48_160..project_end,
                file: Some(0..frames),
            }]
        );
        assert_verified_media(&evidence);
        println!(
            "watchdog EMFILE: still_running={still_running}, reaped {status}, zero successor launch attempts, verified retained frames={frames}"
        );
        remove_negative_fixture(&path);
    }
}

fn assert_no_gaps(report: &super::Report) {
    assert_eq!(report.gap_events, 0);
    assert_eq!(report.gap_frames, 0);
    assert!(report.gaps.is_empty());
}

fn assert_verified_media(evidence: &Evidence) {
    assert_eq!(evidence.damaged_at, None);
    assert_eq!(evidence.uncertain_bytes, 0);
    assert!(evidence.unverified.is_empty());
}

fn remove_negative_fixture(path: &Path) {
    fs::remove_dir_all(path).unwrap();
    assert!(
        matches!(path.symlink_metadata(), Err(error) if error.kind() == io::ErrorKind::NotFound)
    );
}
