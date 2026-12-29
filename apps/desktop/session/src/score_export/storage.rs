//! Local placement for a single approved score export. The configured root is
//! private to the Host. The wire receives only a validated filename and label.

use std::path::PathBuf;

use super::model::{Folder, Format};

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod posix;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) use posix::Binding;

pub(crate) enum Destination {
    Home(PathBuf),
    Preview(PathBuf),
}

impl Destination {
    pub(super) fn folder(&self) -> Folder {
        match self {
            Self::Home(_) => Folder::HomeExports,
            Self::Preview(_) => Folder::PreviewExports,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct FileName(String);

impl FileName {
    pub(super) fn new(stem: &str, format: Format) -> Option<Self> {
        if stem.len() > 80
            || !stem.starts_with(char::is_alphanumeric)
            || !stem.ends_with(char::is_alphanumeric)
            || !stem
                .chars()
                .all(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_'))
        {
            return None;
        }
        let extension = match format {
            Format::Midi => "mid",
            Format::MusicXml => "musicxml",
        };
        Some(Self(format!("{stem}.{extension}")))
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Error {
    Unavailable,
    NeedsPrivateFolder,
    Stale,
    Collision,
    Failed,
    Unknown,
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Binding {}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
impl Destination {
    pub(super) fn review(&self, _: Option<&std::path::Path>) -> Result<Binding, Error> {
        Err(Error::Unavailable)
    }

    pub(super) fn publish(
        &self,
        _: &Binding,
        _: Option<&std::path::Path>,
        _: &FileName,
        _: &str,
        _: &[u8],
    ) -> Result<(), Error> {
        Err(Error::Unavailable)
    }
}
