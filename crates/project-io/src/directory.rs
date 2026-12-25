//! Project directory custody on a private local Unix filesystem.

use std::{
    fs::{self, File, Metadata, OpenOptions, TryLockError},
    io,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

use crate::Error;

const LOCK: &str = ".project.lock";
pub(crate) const DATABASE: &str = "project.sqlite3";
const SIDECARS: &[&str] = &[
    "project.sqlite3-wal",
    "project.sqlite3-shm",
    "project.sqlite3-journal",
];

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct Inode {
    device: u64,
    inode: u64,
}

impl From<&Metadata> for Inode {
    fn from(file: &Metadata) -> Self {
        Self {
            device: file.dev(),
            inode: file.ino(),
        }
    }
}

pub(crate) struct Directory {
    path: PathBuf,
    directory: File,
    lock: File,
    uid: u32,
}

impl Directory {
    pub fn acquire(path: &Path, create: bool) -> Result<Self, Error> {
        let path = path.canonicalize()?;
        let directory = File::open(&path)?;
        let metadata = directory.metadata()?;
        if !metadata.is_dir() || metadata.mode() & 0o077 != 0 {
            return Err(Error::Invalid("project directory must be private"));
        }
        let uid = metadata.uid();
        let lock_path = path.join(LOCK);
        let lock = if create {
            if fs::read_dir(&path)?.next().is_some() {
                return Err(Error::Invalid("initialization requires an empty directory"));
            }
            OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&lock_path)?
        } else {
            regular(&lock_path, uid)?;
            OpenOptions::new().read(true).write(true).open(&lock_path)?
        };
        match lock.try_lock() {
            Ok(()) => (),
            Err(TryLockError::WouldBlock) => return Err(Error::Busy),
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
        let owned = Self {
            path,
            directory,
            lock,
            uid,
        };
        owned.check_custody()?;
        if create {
            for entry in fs::read_dir(&owned.path)? {
                if entry?.file_name() != LOCK {
                    return Err(Error::Drift);
                }
            }
        }
        Ok(owned)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    fn check_custody(&self) -> Result<(), Error> {
        let directory_at_path = fs::symlink_metadata(&self.path)?;
        if !directory_at_path.is_dir()
            || directory_at_path.mode() & 0o077 != 0
            || Inode::from(&directory_at_path) != Inode::from(&self.directory.metadata()?)
            || self.regular(LOCK)? != Inode::from(&self.lock.metadata()?)
        {
            return Err(Error::Drift);
        }
        Ok(())
    }

    pub fn check_database(&self, pinned: Option<Inode>) -> Result<Inode, Error> {
        self.check_custody()?;
        let database = self.regular(DATABASE)?;
        if pinned.is_some_and(|expected| expected != database) {
            return Err(Error::Drift);
        }
        for name in SIDECARS {
            match self.regular(name) {
                Ok(_) => (),
                Err(Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => (),
                Err(error) => return Err(error),
            }
        }
        Ok(database)
    }

    pub fn regular(&self, name: &str) -> Result<Inode, Error> {
        regular(&self.path(name), self.uid)
    }

    pub fn sync(&self) -> Result<(), Error> {
        Ok(self.directory.sync_all()?)
    }
}

fn regular(path: &Path, uid: u32) -> Result<Inode, Error> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.nlink() != 1 || metadata.uid() != uid {
        return Err(Error::Invalid(
            "project file must be a regular, singly linked, owned file",
        ));
    }
    Ok(Inode::from(&metadata))
}

impl Drop for Directory {
    fn drop(&mut self) {
        // Release ownership even if a concurrent fork briefly inherited the
        // close-on-exec descriptor while the owner was closing.
        let _ = self.lock.unlock();
    }
}
