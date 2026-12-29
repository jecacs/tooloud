//! Uses local POSIX link and directory sync semantics. Identity checks close
//! the usual pathname-rebinding windows around publication. POSIX does not
//! atomically couple pathname checks and directory operations. A process with
//! the same account privileges can still race them. A crash or uncertain
//! operation can leave a hidden stage, the final file, or both.

use std::{
    ffi::OsStr,
    fmt,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::fs::MetadataExt,
    path::{Component, Path},
};

use nix::{
    errno::Errno,
    fcntl::{AtFlags, OFlag, open, openat},
    libc::{dev_t, ino_t, nlink_t},
    sys::stat::{FileStat, Mode, SFlag, fchmod, fstat, fstatat, mkdirat},
    unistd::{UnlinkatFlags, fsync, geteuid, linkat, unlinkat},
};
use sha2::{Digest, Sha256};

use super::{Destination, Error, FileName};

#[cfg(target_os = "linux")]
use std::{num::NonZeroU64, os::fd::AsRawFd};

#[cfg(target_os = "linux")]
type ProjectMount = NonZeroU64;
#[cfg(target_os = "macos")]
type ProjectMount = ();

const HOME_FOLDER: &str = "Too Loud Exports";
const NO_FOLLOW: AtFlags = AtFlags::AT_SYMLINK_NOFOLLOW;
const DIRECTORY_FLAGS: OFlag = OFlag::O_DIRECTORY
    .union(OFlag::O_RDONLY)
    .union(OFlag::O_NOFOLLOW)
    .union(OFlag::O_CLOEXEC);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Identity(dev_t, ino_t);

impl Identity {
    fn of(stat: &FileStat) -> Self {
        Self(stat.st_dev, stat.st_ino)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DirectoryIdentities {
    parent: Identity,
    directory: Option<Identity>,
    project_mount: Option<ProjectMount>,
}

/// Keeps the reviewed inodes alive for the lifetime of the pending approval.
/// Retiring the review drops both handles, and no receipt retains this value.
pub(crate) struct Binding {
    identities: DirectoryIdentities,
    parent: File,
    directory: Option<File>,
}

impl PartialEq for Binding {
    fn eq(&self, other: &Self) -> bool {
        self.identities == other.identities
    }
}

impl Eq for Binding {}

impl fmt::Debug for Binding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.identities.fmt(formatter)
    }
}

struct Output<'a> {
    name: &'a FileName,
    operation: &'a str,
    bytes: &'a [u8],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Point {
    DirectoryOpened,
    ParentSync,
    StageSync,
    StageReadback,
    BeforeLink,
    AfterLink,
    DirectorySync,
    FinalCheck,
}

impl Destination {
    pub(in crate::score_export) fn review(
        &self,
        projects: Option<&Path>,
    ) -> Result<Binding, Error> {
        let binding = self.inspect(projects).map_err(|_| Error::Unavailable)?;
        if binding.directory.is_none() {
            allow_native_folder_creation()?;
        }
        Ok(binding)
    }

    pub(in crate::score_export) fn publish(
        &self,
        binding: &Binding,
        projects: Option<&Path>,
        name: &FileName,
        operation: &str,
        bytes: &[u8],
    ) -> Result<(), Error> {
        self.publish_with(
            binding,
            projects,
            Output {
                name,
                operation,
                bytes,
            },
            |_| Ok(()),
            File::write_all,
        )
    }

    fn publish_with(
        &self,
        binding: &Binding,
        projects: Option<&Path>,
        output: Output<'_>,
        mut checkpoint: impl FnMut(Point) -> io::Result<()>,
        write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
    ) -> Result<(), Error> {
        let mut target = self.require_binding(binding.identities, projects)?;
        checkpoint(Point::DirectoryOpened).map_err(|_| Error::Failed)?;
        self.require_binding(binding.identities, projects)?;
        if target.directory.is_none() {
            allow_native_folder_creation()?;
            mkdirat(&target.parent, HOME_FOLDER, Mode::S_IRWXU).map_err(|error| match error {
                Errno::EEXIST => Error::Stale,
                other => before_effect(other),
            })?;
            let directory = private_child(&target.parent, OsStr::new(HOME_FOLDER))
                .map_err(before_effect)?
                .ok_or(Error::Stale)?;
            target.identities.directory =
                Some(Identity::of(&fstat(&directory).map_err(before_effect)?));
            target.directory = Some(directory);
        }
        let directory = target.directory.ok_or(Error::Unavailable)?;
        if matches!(self, Self::Home(_)) {
            checkpoint(Point::ParentSync).map_err(|_| Error::Failed)?;
            fsync(&target.parent).map_err(|error| match error {
                Errno::EINVAL => Error::Unavailable,
                other => before_effect(other),
            })?;
        }
        self.require_binding(target.identities, projects)?;
        let final_name = output.name.as_str();
        match fstatat(&directory, final_name, NO_FOLLOW) {
            Ok(_) => return Err(Error::Collision),
            Err(Errno::ENOENT) => (),
            Err(error) => return Err(before_effect(error)),
        }
        let mut stage = Stage::create(&directory, output.operation)?;
        let linked = (|| {
            let verified = stage.verify(output.bytes, &mut checkpoint, write)?;
            checkpoint(Point::BeforeLink).map_err(|_| Error::Failed)?;
            self.require_binding(target.identities, projects)?;
            stage.check_entry()?;
            if stage.change_stamp()? != verified {
                return Err(Error::Failed);
            }
            stage.link(final_name)
        })();
        if let Err(error) = linked {
            // A foreign stage or unprovable entry belongs to neither cleanup
            // nor retry. The final name is never removed, even on uncertainty.
            if stage.remove().is_ok() {
                let _ = directory.sync_all();
            }
            return Err(error);
        }

        let confirmed_directory = || {
            self.require_binding(target.identities, projects)
                .ok()
                .and_then(|current| current.directory)
                .ok_or(Error::Unknown)
        };
        let after_link = (|| {
            checkpoint(Point::AfterLink).map_err(|_| Error::Unknown)?;
            stage.check_final(&confirmed_directory()?, final_name, 2)
        })();
        // Clean the owned stage even if verification subsequently fails.
        let removed = stage.remove();
        if after_link.is_err() && removed.is_ok() {
            let _ = directory.sync_all();
        }
        after_link?;
        removed.map_err(|_| Error::Unknown)?;
        checkpoint(Point::DirectorySync).map_err(|_| Error::Unknown)?;
        directory.sync_all().map_err(|_| Error::Unknown)?;
        checkpoint(Point::FinalCheck).map_err(|_| Error::Unknown)?;
        let current = confirmed_directory()?;
        let mut final_file = stage.open_final(&current, final_name)?;
        let before_read = ChangeStamp::of(&final_file).map_err(|_| Error::Unknown)?;
        exact_readback(&mut final_file, output.bytes).map_err(|_| Error::Unknown)?;
        stage.check_final(&confirmed_directory()?, final_name, 1)?;
        if ChangeStamp::of(&final_file).map_err(|_| Error::Unknown)? != before_read {
            return Err(Error::Unknown);
        }
        Ok(())
    }

    fn require_binding(
        &self,
        expected: DirectoryIdentities,
        projects: Option<&Path>,
    ) -> Result<Binding, Error> {
        let current = self.inspect(projects)?;
        if current.identities != expected {
            return Err(Error::Stale);
        }
        Ok(current)
    }

    fn inspect(&self, projects: Option<&Path>) -> Result<Binding, Error> {
        let (mut binding, project_directory) = (|| {
            let (path, leaf) = match self {
                Self::Home(home) if home.file_name().is_some() => {
                    (home.as_path(), OsStr::new(HOME_FOLDER))
                }
                Self::Preview(path) => (
                    path.parent().ok_or(Errno::EINVAL)?,
                    path.file_name().ok_or(Errno::EINVAL)?,
                ),
                Self::Home(_) => return Err(Errno::EINVAL),
            };
            let (parent, mut identities) = open_path(path)?;
            let parent_stat = fstat(&parent)?;
            let home = matches!(self, Self::Home(_));
            if home && (!owned(&parent_stat) || parent_stat.st_mode & 0o022 != 0) {
                return Err(Errno::EPERM);
            }
            let directory = private_child(&parent, leaf)?;
            if !home && directory.is_none() {
                return Err(Errno::ENOENT);
            }
            let directory_id = directory
                .as_ref()
                .map(fstat)
                .transpose()?
                .as_ref()
                .map(Identity::of);
            identities.extend(directory_id);
            let project_directory = projects
                .map(|projects| ensure_disjoint(&path.join(leaf), &identities, projects))
                .transpose()?;
            Ok((
                Binding {
                    identities: DirectoryIdentities {
                        parent: Identity::of(&parent_stat),
                        directory: directory_id,
                        project_mount: None,
                    },
                    parent,
                    directory,
                },
                project_directory,
            ))
        })()
        .map_err(|_: Errno| Error::Stale)?;
        if let Some(project_directory) = project_directory {
            let output = binding.directory.as_ref().unwrap_or(&binding.parent);
            binding.identities.project_mount =
                Some(check_project_mount(output, &project_directory)?);
        }
        Ok(binding)
    }
}

#[cfg(target_os = "linux")]
fn allow_native_folder_creation() -> Result<(), Error> {
    verify_umask(fs::read_to_string("/proc/self/status"))
}

#[cfg(target_os = "linux")]
fn verify_umask(status: io::Result<String>) -> Result<(), Error> {
    // mkdir applies the inherited mask. Reading it avoids changing the mask
    // process-wide or repairing the permissions of a potentially replaced name.
    let status = status.map_err(|_| Error::NeedsPrivateFolder)?;
    let mut entries = status
        .lines()
        .filter_map(|line| line.strip_prefix("Umask:"));
    let value = entries
        .next()
        .ok_or(Error::NeedsPrivateFolder)?
        .trim_ascii();
    if entries.next().is_some() || value.len() != 4 || !value.starts_with('0') {
        return Err(Error::NeedsPrivateFolder);
    }
    let mask = u32::from_str_radix(value, 8).map_err(|_| Error::NeedsPrivateFolder)?;
    if mask & Mode::S_IRWXU.bits() != 0 {
        return Err(Error::NeedsPrivateFolder);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn allow_native_folder_creation() -> Result<(), Error> {
    Err(Error::NeedsPrivateFolder)
}

fn path_components(path: &Path) -> nix::Result<Vec<&OsStr>> {
    let mut components = path.components();
    if components.next() != Some(Component::RootDir) {
        return Err(Errno::EINVAL);
    }
    components
        .map(|component| match component {
            Component::Normal(name) => Ok(name),
            _ => Err(Errno::EINVAL),
        })
        .collect()
}

fn open_path(path: &Path) -> nix::Result<(File, Vec<Identity>)> {
    let names = path_components(path)?;
    let mut directory = File::from(open("/", DIRECTORY_FLAGS, Mode::empty())?);
    let mut identities = vec![Identity::of(&fstat(&directory)?)];
    for component in names {
        directory = File::from(openat(
            &directory,
            component,
            DIRECTORY_FLAGS,
            Mode::empty(),
        )?);
        identities.push(Identity::of(&fstat(&directory)?));
    }
    Ok((directory, identities))
}

fn private_child(parent: &File, leaf: &OsStr) -> nix::Result<Option<File>> {
    let named = match fstatat(parent, leaf, NO_FOLLOW) {
        Ok(stat) => stat,
        Err(Errno::ENOENT) => return Ok(None),
        Err(error) => return Err(error),
    };
    if !owned(&named) || !matches_mode(&named, SFlag::S_IFDIR, Mode::S_IRWXU) {
        return Err(Errno::EPERM);
    }
    let directory = File::from(openat(parent, leaf, DIRECTORY_FLAGS, Mode::empty())?);
    let actual = fstat(&directory)?;
    if Identity::of(&actual) != Identity::of(&named)
        || !owned(&actual)
        || !matches_mode(&actual, SFlag::S_IFDIR, Mode::S_IRWXU)
    {
        return Err(Errno::ESTALE);
    }
    Ok(Some(directory))
}

fn ensure_disjoint(output: &Path, identities: &[Identity], projects: &Path) -> nix::Result<File> {
    path_components(projects)?;
    let mut existing = projects;
    // Canonicalize only the configured project path, to account for aliases.
    // Walk back over missing suffixes without asking the library to create them.
    let existing = loop {
        match fs::symlink_metadata(existing) {
            Ok(_) => break existing,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                existing = existing.parent().ok_or(Errno::EINVAL)?;
            }
            Err(_) => return Err(Errno::EINVAL),
        }
    };
    let resolved = existing.canonicalize().map_err(|_| Errno::EINVAL)?;
    let (project_directory, project_identities) = open_path(&resolved)?;
    let project_path = if existing == projects {
        resolved
    } else {
        resolved.join(projects.strip_prefix(existing).map_err(|_| Errno::EINVAL)?)
    };
    let output_names = path_components(output)?;
    let project_names = path_components(&project_path)?;
    for (out_depth, out_id) in identities.iter().enumerate() {
        for (project_depth, project_id) in project_identities.iter().enumerate() {
            if out_id != project_id {
                continue;
            }
            // Consider the suffixes relative to any common physical ancestor,
            // even if it is mounted at two different paths. Be conservative
            // about missing names on case-insensitive filesystems.
            let out_tail = &output_names[out_depth..];
            let project_tail = &project_names[project_depth..];
            if out_tail
                .iter()
                .zip(project_tail)
                .enumerate()
                .all(|(offset, (out, project))| {
                    match (
                        identities.get(out_depth + offset + 1),
                        project_identities.get(project_depth + offset + 1),
                    ) {
                        (Some(out), Some(project)) => out == project,
                        _ => out
                            .as_encoded_bytes()
                            .eq_ignore_ascii_case(project.as_encoded_bytes()),
                    }
                })
            {
                return Err(Errno::EINVAL);
            }
        }
    }
    Ok(project_directory)
}

#[cfg(target_os = "linux")]
fn check_project_mount(output: &File, projects: &File) -> Result<ProjectMount, Error> {
    // A strict descendant bind mount can hide an ancestor from the inode
    // walk. This profile requires a shared verified mount as well as that walk.
    let output_mount = mount_id(output)?;
    if output_mount != mount_id(projects)? {
        return Err(Error::Unavailable);
    }
    Ok(output_mount)
}

#[cfg(target_os = "linux")]
fn mount_id(directory: &File) -> Result<ProjectMount, Error> {
    const MAX_FDINFO_BYTES: u64 = 4096;
    let mut info = String::new();
    let count = File::open(format!("/proc/self/fdinfo/{}", directory.as_raw_fd()))
        .and_then(|file| file.take(MAX_FDINFO_BYTES + 1).read_to_string(&mut info))
        .map_err(|_| Error::Unavailable)?;
    if count > MAX_FDINFO_BYTES as usize {
        return Err(Error::Unavailable);
    }
    parse_mount_id(&info)
}

#[cfg(target_os = "linux")]
fn parse_mount_id(info: &str) -> Result<ProjectMount, Error> {
    let mut entries = info.lines().filter_map(|line| line.strip_prefix("mnt_id:"));
    let value = entries.next().ok_or(Error::Unavailable)?.trim_ascii();
    if entries.next().is_some() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Error::Unavailable);
    }
    value.parse().map_err(|_| Error::Unavailable)
}

#[cfg(target_os = "macos")]
fn check_project_mount(_: &File, _: &File) -> Result<ProjectMount, Error> {
    Ok(())
}

fn owned(stat: &FileStat) -> bool {
    stat.st_uid == geteuid().as_raw()
}

fn matches_mode(stat: &FileStat, kind: SFlag, permissions: Mode) -> bool {
    SFlag::from_bits_truncate(stat.st_mode) == kind
        && Mode::from_bits_truncate(stat.st_mode) == permissions
}

fn before_effect(error: Errno) -> Error {
    match error {
        Errno::EOPNOTSUPP | Errno::ENOSYS | Errno::EXDEV => Error::Unavailable,
        _ => Error::Failed,
    }
}

struct Stage<'a> {
    directory: &'a File,
    name: String,
    file: File,
    identity: Identity,
}

#[derive(PartialEq, Eq)]
struct ChangeStamp {
    length: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl ChangeStamp {
    fn of(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self {
            length: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

impl<'a> Stage<'a> {
    const MODE: Mode = Mode::S_IRUSR.union(Mode::S_IWUSR);

    fn create(directory: &'a File, operation: &str) -> Result<Self, Error> {
        let name = format!(".too-loud-export-{:x}.stage", Sha256::digest(operation));
        let flags =
            OFlag::O_RDWR | OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
        let file =
            File::from(openat(directory, name.as_str(), flags, Self::MODE).map_err(before_effect)?);
        let identity = Identity::of(&fstat(&file).map_err(before_effect)?);
        Ok(Self {
            directory,
            name,
            file,
            identity,
        })
    }

    fn verify(
        &mut self,
        bytes: &[u8],
        checkpoint: &mut impl FnMut(Point) -> io::Result<()>,
        write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
    ) -> Result<ChangeStamp, Error> {
        // Establish exact owner-only permissions even under a restrictive umask.
        fchmod(&self.file, Self::MODE).map_err(before_effect)?;
        self.check_entry()?;
        write(&mut self.file, bytes).map_err(|_| Error::Failed)?;
        self.file.flush().map_err(|_| Error::Failed)?;
        checkpoint(Point::StageSync).map_err(|_| Error::Failed)?;
        let written = self.change_stamp()?;
        self.file.sync_all().map_err(|_| Error::Failed)?;
        checkpoint(Point::StageReadback).map_err(|_| Error::Failed)?;
        exact_readback(&mut self.file, bytes).map_err(|_| Error::Failed)?;
        Ok(written)
    }

    fn change_stamp(&self) -> Result<ChangeStamp, Error> {
        ChangeStamp::of(&self.file).map_err(|_| Error::Failed)
    }

    fn check_entry(&self) -> Result<(), Error> {
        let stat = fstatat(self.directory, self.name.as_str(), NO_FOLLOW).map_err(before_effect)?;
        if !self.matches(&stat) || stat.st_nlink != 1 {
            return Err(Error::Failed);
        }
        Ok(())
    }

    fn matches(&self, stat: &FileStat) -> bool {
        self.identity == Identity::of(stat)
            && owned(stat)
            && matches_mode(stat, SFlag::S_IFREG, Self::MODE)
    }

    fn link(&self, final_name: &str) -> Result<(), Error> {
        match linkat(
            self.directory,
            self.name.as_str(),
            self.directory,
            final_name,
            AtFlags::empty(),
        ) {
            Ok(()) => Ok(()),
            Err(Errno::EEXIST) => match fstatat(self.directory, final_name, NO_FOLLOW) {
                Ok(stat) if self.identity != Identity::of(&stat) => Err(Error::Collision),
                Err(Errno::ENOENT) => Err(Error::Collision),
                _ => Err(Error::Unknown),
            },
            Err(error @ (Errno::EOPNOTSUPP | Errno::ENOSYS | Errno::EXDEV)) => {
                Err(before_effect(error))
            }
            Err(
                Errno::EACCES
                | Errno::EPERM
                | Errno::EROFS
                | Errno::ENOSPC
                | Errno::EDQUOT
                | Errno::EMLINK
                | Errno::EINVAL
                | Errno::ENAMETOOLONG
                | Errno::ENOENT,
            ) => Err(Error::Failed),
            Err(_) => Err(Error::Unknown),
        }
    }

    fn remove(&self) -> Result<(), Error> {
        let stat = fstatat(self.directory, self.name.as_str(), NO_FOLLOW).map_err(before_effect)?;
        if !owned(&stat)
            || self.identity != Identity::of(&stat)
            || SFlag::from_bits_truncate(stat.st_mode) != SFlag::S_IFREG
        {
            return Err(Error::Failed);
        }
        unlinkat(
            self.directory,
            self.name.as_str(),
            UnlinkatFlags::NoRemoveDir,
        )
        .map_err(before_effect)
    }

    fn open_final(&self, directory: &File, name: &str) -> Result<File, Error> {
        self.check_final(directory, name, 1)?;
        let flags = OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC | OFlag::O_NONBLOCK;
        let file =
            File::from(openat(directory, name, flags, Mode::empty()).map_err(|_| Error::Unknown)?);
        let stat = fstat(&file).map_err(|_| Error::Unknown)?;
        if !self.matches(&stat) || stat.st_nlink != 1 {
            return Err(Error::Unknown);
        }
        Ok(file)
    }

    fn check_final(&self, directory: &File, name: &str, links: nlink_t) -> Result<(), Error> {
        let stat = fstatat(directory, name, NO_FOLLOW).map_err(|_| Error::Unknown)?;
        if !self.matches(&stat) || stat.st_nlink != links {
            return Err(Error::Unknown);
        }
        Ok(())
    }
}

fn exact_readback(file: &mut File, bytes: &[u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    let mut buffer = [0; 8192];
    for chunk in bytes.chunks(buffer.len()) {
        let actual = &mut buffer[..chunk.len()];
        file.read_exact(actual)?;
        if actual != chunk {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    if file.read(&mut buffer[..1])? != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
