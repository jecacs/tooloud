//! Original media remains in separate, immutable files.

use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
};

use librecompose_project_core::{Project, SourceId};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{
    Error,
    codec::{Digest, Hex, List, digest, encode},
    directory::{Directory, Inode},
};

const MAX_ORIGINALS: usize = 256;
const MAX_CHANNELS: usize = 64;
const MAX_ORIGINAL_BYTES: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_CATALOG: usize = 128 * 1024;

/// Original media supplied by a trusted local caller at project creation.
///
/// The source's score identity, relative base name, ordered channels and
/// bytes are bound once. The bytes are copied into a new immutable file.
pub struct Original<'a> {
    /// Source described by the core project.
    pub source: SourceId,
    /// Single relative file name beginning with `media-`.
    pub name: &'a str,
    /// Unique channel identities in file order.
    pub channels: &'a [u32],
    /// Original bytes, interpreted by callers outside this checkpoint.
    pub bytes: &'a [u8],
}

/// Identity of the media bytes associated with a version or working state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceIdentity {
    /// Source described by the core project.
    pub source: SourceId,
    /// Single relative file name.
    pub name: String,
    /// SHA-256 digest of the complete original file.
    pub digest: Digest,
    /// Unique channel identities in file order.
    pub channels: Vec<u32>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    source: Hex<16>,
    name: String,
    digest: Hex<32>,
    bytes: u64,
    channels: List<u32, MAX_CHANNELS>,
}

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Catalog(List<Entry, MAX_ORIGINALS>);

impl Catalog {
    pub fn build(project: &Project, originals: &[Original<'_>]) -> Result<Self, Error> {
        if originals.len() > MAX_ORIGINALS {
            return Err(Error::Limit("media catalog"));
        }
        let mut entries = Vec::with_capacity(originals.len());
        for original in originals {
            let bytes =
                u64::try_from(original.bytes.len()).map_err(|_| Error::Limit("original bytes"))?;
            if !(1..=MAX_ORIGINAL_BYTES).contains(&bytes) || original.channels.len() > MAX_CHANNELS
            {
                return Err(Error::Limit("original bytes or channels"));
            }
            entries.push(Entry {
                source: Hex(original.source.to_bytes()),
                name: original.name.to_owned(),
                digest: Hex(digest(original.bytes)),
                bytes,
                channels: List(original.channels.to_vec()),
            });
        }
        let catalog = Self(List(entries));
        catalog.check_project(project)?;
        Ok(catalog)
    }

    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        encode::<MAX_CATALOG>(self)
    }

    pub fn load(payload: &[u8], expected: Digest) -> Result<Self, Error> {
        if payload.len() > MAX_CATALOG {
            return Err(Error::Limit("catalog bytes"));
        }
        if digest(payload) != expected {
            return Err(Error::Invalid("catalog checksum"));
        }
        let catalog: Self = serde_json::from_slice(payload)?;
        catalog.check_entries()?;
        if catalog.encode()? != payload {
            return Err(Error::Invalid("noncanonical catalog"));
        }
        Ok(catalog)
    }

    fn check_entries(&self) -> Result<HashSet<SourceId>, Error> {
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        for entry in &self.0.0 {
            if !valid_name(&entry.name) {
                return Err(Error::Invalid("unsafe original relative name"));
            }
            let channels: HashSet<_> = entry.channels.0.iter().collect();
            if !names.insert(&entry.name)
                || !ids.insert(SourceId::from_bytes(entry.source.0)?)
                || channels.is_empty()
                || channels.len() != entry.channels.0.len()
                || !(1..=MAX_ORIGINAL_BYTES).contains(&entry.bytes)
            {
                return Err(Error::Invalid("invalid or duplicate catalog entries"));
            }
        }
        Ok(ids)
    }

    pub fn check_project(&self, project: &Project) -> Result<(), Error> {
        let ids = self.check_entries()?;
        let sources = project.media().sources();
        if sources.len() != ids.len() || sources.iter().any(|source| !ids.contains(&source.id())) {
            return Err(Error::Invalid(
                "catalog identities differ from project sources",
            ));
        }
        Ok(())
    }

    pub fn write_originals(
        &self,
        directory: &Directory,
        originals: &[Original<'_>],
    ) -> Result<(), Error> {
        for original in originals {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(directory.path(original.name))?;
            file.write_all(original.bytes)?;
            file.sync_all()?;
        }
        directory.sync()
    }

    pub fn verify(&self, directory: &Directory) -> Result<(), Error> {
        for entry in &self.0.0 {
            let expected = match directory.regular(&entry.name) {
                Ok(identity) => identity,
                Err(Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(Error::MissingOriginal(entry.name.clone()));
                }
                Err(error) => return Err(error),
            };
            let file = File::open(directory.path(&entry.name))?;
            let metadata = file.metadata()?;
            if Inode::from(&metadata) != expected {
                return Err(Error::Drift);
            }
            if metadata.len() != entry.bytes {
                return Err(Error::ChangedOriginal(entry.name.clone()));
            }
            let mut hasher = Sha256::new();
            let bytes = io::copy(&mut file.take(entry.bytes + 1), &mut hasher)?;
            if bytes != entry.bytes || hasher.finalize()[..] != entry.digest.0 {
                return Err(Error::ChangedOriginal(entry.name.clone()));
            }
            if directory.regular(&entry.name)? != expected {
                return Err(Error::Drift);
            }
        }
        Ok(())
    }

    pub fn identities(&self) -> Result<Vec<SourceIdentity>, Error> {
        self.0
            .0
            .iter()
            .map(|entry| {
                Ok(SourceIdentity {
                    source: SourceId::from_bytes(entry.source.0)?,
                    name: entry.name.clone(),
                    digest: entry.digest.0,
                    channels: entry.channels.0.clone(),
                })
            })
            .collect()
    }
}

fn valid_name(name: &str) -> bool {
    name.starts_with("media-")
        && name.len() > 6
        && name.len() <= 80
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}
