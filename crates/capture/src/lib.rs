//! Checked capture and reconciliation of synthetic dry takes.
//!
//! The caller supplies an existing, private directory on a local filesystem.
//! A [`Store`] models one project lineage. [`Recorder`] owns the synthetic
//! device endpoints and hands the consumer to a writer thread. Once the writer
//! relinquishes custody, [`Store::scan`] can offer even a closed take.
//! This is an experiment with generated data, without project Save or live I/O.

mod disk;
mod media;
mod recovery;
mod writer;

#[cfg(test)]
#[path = "../tests/common/temp.rs"]
mod temp;

pub use media::{Evidence, Extent, Stats, Status, Unverified};
pub use recovery::{Choice, Disposition, Offer, Receipt, Scan};
pub use writer::{DeviceCallback, Recorder, Report};

use librecompose_audio_handoff::{ArmError, End};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// In particular, an unknown outcome calls for a new scan under custody.
/// Never issue another write to find out whether the first write worked.
#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Invalid(&'static str),
    Conflict,
    Busy,
    Unknown(&'static str),
    Arm(ArmError),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(out),
            Self::Invalid(reason) => write!(out, "invalid capture: {reason}"),
            Self::Conflict => out.write_str("identity conflict or stale decision"),
            Self::Busy => out.write_str("capture store in use"),
            Self::Unknown(reason) => write!(out, "outcome uncertain: {reason}"),
            Self::Arm(error) => write!(out, "cannot arm take: {error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self::Invalid("record encoding")
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A new project also has a persistent identity before its first explicit Save.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Lineage {
    Saved(u128),
    Unsaved(u128),
}

/// The single supported sample representation. No conversion or resampling.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Format {
    Float32Le,
}

/// Immutable registration supplied before arming. Take and source IDs are distinct.
/// All coordinates use the same 48 kHz clock for this experiment.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    pub lineage: Lineage,
    pub take: u128,
    pub source: u128,
    pub epoch: u64,
    pub rate: u32,
    /// Zero-based device channels in interleaved file order.
    pub inputs: Vec<usize>,
    pub format: Format,
    /// Source frame at the first device frame reported by A2a.
    pub offset: u64,
    /// Project frame of source zero before the signed correction.
    pub placement: i64,
    pub correction: i64,
    /// Upper bound for an original WAV segment. Gaps consume no bytes.
    pub segment_frames: u32,
}

impl Registration {
    /// Validate before admission and again when loading from disk.
    pub fn validate(&self) -> Result<()> {
        if self.take == self.source {
            return Err(Error::Invalid("take and source share an ID"));
        }
        if self.rate != 48_000 {
            return Err(Error::Invalid("unsupported sample rate"));
        }
        if !(1..=16).contains(&self.inputs.len())
            || self
                .inputs
                .iter()
                .enumerate()
                .any(|(i, v)| self.inputs[..i].contains(v))
        {
            return Err(Error::Invalid("channel map"));
        }
        if !(1..=1_048_576).contains(&self.segment_frames) {
            return Err(Error::Invalid("segment size"));
        }
        // Even a single frame needs two representable half-open boundaries.
        self.position(0, 0)?;
        self.position(0, 1)?;
        Ok(())
    }

    /// Convert a device boundary to (original source frame, signed project frame).
    /// The duration includes gaps. A recovered file has its own packed offsets.
    ///
    /// ```
    /// use librecompose_capture::{Format, Lineage, Registration};
    ///
    /// let take = Registration {
    ///     lineage: Lineage::Unsaved(3), take: 11, source: 22,
    ///     epoch: 7, rate: 48_000, inputs: vec![1, 0],
    ///     format: Format::Float32Le, segment_frames: 512,
    ///     offset: 256, placement: 48_000, correction: -96,
    /// };
    /// take.validate()?;
    /// assert_eq!(take.position(1_024, 1_024)?, (256, 48_160));
    /// assert_eq!(take.position(1_024, 7_680)?, (6_912, 54_816));
    /// # Ok::<(), librecompose_capture::Error>(())
    /// ```
    pub fn position(&self, origin: u64, device: u64) -> Result<(u64, i64)> {
        let source = device
            .checked_sub(origin)
            .and_then(|delta| self.offset.checked_add(delta))
            .ok_or(Error::Invalid("source frame outside range"))?;
        let project = i128::from(self.placement) + i128::from(self.correction) + i128::from(source);
        Ok((
            source,
            i64::try_from(project).map_err(|_| Error::Invalid("project frame outside range"))?,
        ))
    }

    /// Bytes in a complete validated interleaved frame.
    pub(crate) fn width(&self) -> u32 {
        self.inputs.len() as u32 * 4
    }
}

/// Persisted reason for the exclusive end observed on the consumer.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Finish {
    Stopped,
    LeaseRanOut,
    DeviceStopped,
}

impl From<End> for Finish {
    fn from(reason: End) -> Self {
        match reason {
            End::Stopped => Self::Stopped,
            End::LeaseRanOut => Self::LeaseRanOut,
            End::DeviceStopped => Self::DeviceStopped,
        }
    }
}

/// A handle to a disposable store of up to 32 takes. Each operation acquires
/// custody anew. The small cap bounds a scan returning all extent maps at once.
#[derive(Clone)]
pub struct Store {
    root: std::result::Result<PathBuf, Arc<io::Error>>,
    lineage: Lineage,
    hooks: Arc<dyn Hooks>,
}

impl Store {
    /// Bind an existing directory, resolving relative and symlink spellings
    /// now. If resolution fails, later operations return that error.
    /// The caller keeps the private directory stable for the handle's lifetime.
    pub fn new(root: impl AsRef<Path>, lineage: Lineage) -> Self {
        let root = root.as_ref().canonicalize().and_then(|path| {
            if path.metadata()?.is_dir() {
                Ok(path)
            } else {
                Err(io::Error::from(io::ErrorKind::NotADirectory))
            }
        });
        Self {
            root: root.map_err(Arc::new),
            lineage,
            hooks: Arc::new(OrdinaryIo),
        }
    }

    /// Replace the fixture's observation and fault injection points.
    pub fn with_hooks(mut self, hooks: impl Hooks + 'static) -> Self {
        self.hooks = Arc::new(hooks);
        self
    }

    fn root(&self) -> Result<&Path> {
        self.root
            .as_deref()
            .map_err(|error| io::Error::new(error.kind(), Arc::clone(error)).into())
    }
}

/// Kind of record in a publication schedule.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Record {
    Registration,
    Origin,
    Range,
    Gap,
    Closed,
    Cancelled,
    Decision,
}

/// Deterministic observation points on control, writer and recovery threads.
/// No hook executes inside the device callback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Point {
    BeforeRead,
    Registered,
    Origin,
    MediaCreate,
    MediaWrite,
    MediaSync,
    MediaClose,
    BeforeRollover,
    Rollover,
    /// Recovered WAV linked, before staging cleanup and reconciliation.
    RecoveredLinked,
    /// About to open a recovered WAV for verification.
    VerifyRecovered,
    Recovered,
    Reconcile,
    /// All staging bytes written, before sync.
    Stage(Record),
    /// Synced staging file, before publication.
    Publish(Record),
    /// Visible record, before directory sync.
    Directory(Record),
    /// Synced publication, before acknowledgement.
    Committed(Record),
}

/// Fault seam for machine tests. Implementations must respect the contract
/// of [`Write::write`] and release any barrier under a finite deadline.
pub trait Hooks: Send + Sync {
    fn check(&self, _point: Point) -> io::Result<()> {
        Ok(())
    }
    /// Only original sample payloads pass through this call.
    fn write(&self, file: &mut File, data: &[u8]) -> io::Result<usize> {
        file.write(data)
    }
}

struct OrdinaryIo;
impl Hooks for OrdinaryIo {}
