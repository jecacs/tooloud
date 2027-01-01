use std::fs::{DirEntry, read_dir};
use std::path::Path;

use crate::media::MAX_RECORDS;
use crate::{Error, Result};

pub(super) const MAX_STAGE_ATTEMPTS: u32 = 1_024;
pub(crate) const MEDIA_STAGE_PREFIX: &str = ".staged-media-";
pub(crate) const MEDIA_STAGE_FILE: &str = "recovered.wav";
// Keep the existing allowance for progress and segment slots plus eight
// ordinary entries. Registration, recovery, stages and other names all share
// this allowance. The journal starts in an empty take directory and stops at
// the first failed checkpoint, so it cannot accumulate abandoned stages.
const MAX_ORDINARY_ENTRIES: usize = 2 * MAX_RECORDS as usize + 8;
const MAX_DIRECTORY_ENTRIES: usize = MAX_ORDINARY_ENTRIES + 2 * (1 + MAX_STAGE_ATTEMPTS as usize);

/// Bound the walk without making a decision consume media or progress space.
/// Each generation has one possible committed name and MAX_STAGE_ATTEMPTS
/// canonical stages, so even a visible record with its stage still linked fits.
/// Each entry counts toward the total bound.
pub(crate) struct DirectoryBudget {
    ordinary: usize,
}

impl DirectoryBudget {
    pub(crate) fn read(dir: &Path, mut visit: impl FnMut(&DirEntry) -> Result<()>) -> Result<Self> {
        let mut budget = Self { ordinary: 0 };
        for (index, entry) in read_dir(dir)?.enumerate() {
            let entry = entry?;
            if index == MAX_DIRECTORY_ENTRIES {
                return Err(Error::Invalid("capture directory entry limit"));
            }
            let name = entry.file_name();
            let decision = is_decision_name(&name);
            if name.as_encoded_bytes().starts_with(b"d-") && !decision {
                return Err(Error::Invalid("unsupported decision generation"));
            }
            if !decision && !name.to_str().is_some_and(is_decision_stage) {
                if budget.ordinary == MAX_ORDINARY_ENTRIES {
                    return Err(Error::Invalid("capture directory entry limit"));
                }
                budget.ordinary += 1;
            }
            visit(&entry)?;
        }
        Ok(budget)
    }

    pub(crate) fn require_recovery_headroom(&self) -> Result<()> {
        // The private staging directory and the published WAV may coexist
        // if the process exits immediately after linking.
        if self.ordinary > MAX_ORDINARY_ENTRIES - 2 {
            return Err(Error::Invalid("no room to publish recovered media"));
        }
        Ok(())
    }
}

pub(super) fn is_decision_name(name: &std::ffi::OsStr) -> bool {
    name == "d-1" || name == "d-2"
}

fn is_decision_stage(name: &str) -> bool {
    name.strip_prefix(".staged-d-1-")
        .or_else(|| name.strip_prefix(".staged-d-2-"))
        .and_then(decimal)
        .is_some_and(|index| index < u64::from(MAX_STAGE_ATTEMPTS))
}

pub(crate) fn is_media_stage(name: &str) -> bool {
    name.strip_prefix(MEDIA_STAGE_PREFIX)
        .and_then(|stage| stage.split_once('-'))
        .is_some_and(|(pid, sequence)| {
            decimal(pid).is_some_and(|pid| pid != 0 && u32::try_from(pid).is_ok())
                && decimal(sequence).is_some()
        })
}

pub(super) fn is_stage_for(name: &str, record: &str) -> bool {
    name.strip_prefix(".staged-")
        .and_then(|name| name.strip_prefix(record))
        .and_then(|suffix| suffix.strip_prefix('-'))
        .and_then(decimal)
        .is_some_and(|index| index < u64::from(MAX_STAGE_ATTEMPTS))
}

fn decimal(value: &str) -> Option<u64> {
    if value.is_empty()
        || (value.len() > 1 && value.starts_with('0'))
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    value.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_needs_space_for_two_coexisting_ordinary_names() {
        assert!(
            DirectoryBudget {
                ordinary: MAX_ORDINARY_ENTRIES - 2,
            }
            .require_recovery_headroom()
            .is_ok()
        );
        for ordinary in [MAX_ORDINARY_ENTRIES - 1, MAX_ORDINARY_ENTRIES] {
            assert!(matches!(
                DirectoryBudget { ordinary }.require_recovery_headroom(),
                Err(Error::Invalid("no room to publish recovered media"))
            ));
        }
    }

    #[test]
    fn only_canonical_decision_stages_use_the_reserved_slots() {
        for name in [".staged-d-1-0", ".staged-d-2-1023"] {
            assert!(is_decision_stage(name), "{name}");
        }
        for name in [
            ".staged-d-1-1024",
            ".staged-d-2-00",
            ".staged-d-2-+0",
            ".staged-d-3-0",
            ".staged-p-0-0",
        ] {
            assert!(!is_decision_stage(name), "{name}");
        }
    }
}
