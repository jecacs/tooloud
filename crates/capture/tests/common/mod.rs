//! Generated-only fixture shared by process tests and the example.
use librecompose_audio_handoff::{Epoch, Mode, Setup};
use librecompose_capture::{Format, Lineage, Registration};

mod temp;
pub use temp::Temp;

pub fn setup() -> Setup {
    Setup {
        epoch: Epoch(7),
        rate: 48_000,
        inputs: 6,
        outputs: 1,
        queue_frames: 16_384,
        slots: 2,
        slot_frames: 256,
        mode: Mode::OnePeriodLater,
        lease: 1 << 32,
        hang_limit: 96_000,
    }
}

pub fn registration() -> Registration {
    Registration {
        lineage: Lineage::Unsaved(3),
        take: 11,
        source: 22,
        epoch: 7,
        rate: 48_000,
        inputs: vec![1, 0],
        format: Format::Float32Le,
        offset: 0,
        placement: 48_000,
        correction: -96,
        segment_frames: 512,
    }
}
