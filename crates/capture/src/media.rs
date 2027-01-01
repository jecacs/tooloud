use std::ops::Range;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Error, Finish, Record, Registration, Result};

mod scan;
mod wav;
mod writer;

pub(crate) use scan::{
    Inspection, RecoveredIntegrity, Verified, inspect, inspect_with, recover, verify,
};
pub(crate) use wav::{HEADER_BYTES, max_frames as wav_max_frames};
pub(crate) use writer::Journal;

pub(crate) const MAX_RECORDS: u64 = 65_536;
pub(crate) const MAX_READ_FRAMES: usize = 4_096;

/// Progress acknowledged by the writer before a fault or normal completion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Complete device frames submitted to the media writer.
    pub attempted_frames: u64,
    /// Payload bytes written, including a possible partial frame.
    pub written_bytes: u64,
    /// Complete frames for which media and its directory entry were synced.
    pub sync_confirmed_frames: u64,
    /// Frames with a matching acknowledged journal record.
    pub confirmed_frames: u64,
    /// Previous full segments sealed before moving to the next segment.
    pub rollovers: u32,
}

/// How far the verified journal reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    /// No checked end or cancellation survived verification.
    Interrupted,
    /// Control established that the take never started.
    Cancelled,
    /// A2a supplied an end and segment finalization was acknowledged.
    Closed {
        /// Exclusive end in device frames.
        at: u64,
        /// End reason reported by A2a.
        reason: Finish,
    },
}

/// One continuous span of verified frames or an explicit capture gap.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Extent {
    /// Device frames, including a gap if present.
    pub device: Range<u64>,
    /// Original source frames, including its registered initial offset.
    pub source: Range<u64>,
    /// Project frames, including the signed correction exactly once.
    pub project: Range<i64>,
    /// Frames in the compact recovered WAV. A gap has no file frames.
    pub file: Option<Range<u64>>,
}

/// Original bytes outside the verified prefix for one segment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unverified {
    /// Segment number used in its original filename.
    pub segment: u32,
    /// Byte offsets in the original file, including its header offset.
    pub bytes: Range<u64>,
}

/// A journal Audio record whose original payload could not be verified.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginalLoss {
    pub sequence: u16,
    pub device: Range<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecoverySelection {
    pub(crate) omitted: Vec<u16>,
    pub(crate) full_copy: bool,
}

impl RecoverySelection {
    pub(crate) fn validate(&self) -> Result<()> {
        if self.full_copy == self.omitted.is_empty()
            && self.omitted.windows(2).all(|pair| pair[0] < pair[1])
        {
            Ok(())
        } else {
            Err(Error::Invalid("invalid recovered media selection"))
        }
    }
}

/// Journal and media observed and reconciled under exclusive custody.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    /// First actual device frame, once the origin record is verified.
    pub origin: Option<u64>,
    /// Observed terminal state of the verified journal.
    pub status: Status,
    /// Ordered, half-open extents. Explicit gaps remain in the map.
    pub extents: Vec<Extent>,
    /// Number of verified progress records.
    pub generation: u64,
    /// CRC of the last verified progress record, binding the prefix.
    pub digest: u32,
    /// Physical bytes outside the checked media prefix or structural ranges.
    /// A complete header is excluded. Checked ranges with damaged original
    /// audio have their own entries in `original_losses`.
    pub uncertain_bytes: u64,
    /// Number of segment files observed.
    pub segments: u32,
    /// Exact byte extents left in the original segments.
    pub unverified: Vec<Unverified>,
    /// Original audio losses, separate from ordinary device gaps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub original_losses: Vec<OriginalLoss>,
    /// Sequence where a published record or its media first failed validation.
    pub damaged_at: Option<u64>,
}

impl Evidence {
    /// Whether a checked end and all expected device frames were verified.
    pub fn is_complete(&self) -> bool {
        matches!(self.status, Status::Closed { .. })
            && !self.extents.is_empty()
            && self.extents.iter().all(|span| span.file.is_some())
            && self.uncertain_bytes == 0
            && self.damaged_at.is_none()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Progress {
    sequence: u64,
    take: u128,
    source: u128,
    registration: u32,
    previous: u32,
    event: Event,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Event {
    Origin(u64),
    Audio(Audio),
    Gap { first: u64, frames: u64 },
    Closed { at: u64, reason: Finish },
    Cancelled,
}

impl Event {
    fn record(&self) -> Record {
        match self {
            Self::Origin(_) => Record::Origin,
            Self::Audio(_) => Record::Range,
            Self::Gap { .. } => Record::Gap,
            Self::Closed { .. } => Record::Closed,
            Self::Cancelled => Record::Cancelled,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Audio {
    first: u64,
    frames: u32,
    segment: u32,
    offset: u32,
    bytes: u32,
    crc: u32,
}

fn checksum(value: &impl Serialize) -> Result<u32> {
    let encoded = serde_json::to_vec(value).map_err(|_| Error::Invalid("progress encoding"))?;
    Ok(crc32fast::hash(&encoded))
}

fn progress_path(dir: &Path, sequence: u64) -> PathBuf {
    dir.join(format!("p-{sequence}"))
}

fn segment_path(dir: &Path, index: u32) -> PathBuf {
    dir.join(format!("s-{index}.wav"))
}

fn end_frame(first: u64, frames: u64) -> Result<u64> {
    if frames == 0 {
        return Err(Error::Invalid("empty capture extent"));
    }
    first
        .checked_add(frames)
        .ok_or(Error::Invalid("device frame overflow"))
}

fn extent(
    reg: &Registration,
    origin: u64,
    device: Range<u64>,
    file: Option<Range<u64>>,
) -> Result<Extent> {
    let (source_start, project_start) = reg.position(origin, device.start)?;
    let (source_end, project_end) = reg.position(origin, device.end)?;
    Ok(Extent {
        device,
        source: source_start..source_end,
        project: project_start..project_end,
        file,
    })
}
