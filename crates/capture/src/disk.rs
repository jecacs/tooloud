//! Custody and checked publication for the local A5a fixture store.
//!
//! The caller supplies a private root on a local filesystem. Every cooperating
//! writer and scanner locks the same inode and holds it through reconciliation.

mod inventory;

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use nix::libc::{O_DIRECTORY, O_NOFOLLOW, O_NONBLOCK};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{Error, Hooks, Lineage, Point, Record, Registration, Result, Store};

pub(crate) use inventory::{DirectoryBudget, MEDIA_STAGE_FILE, MEDIA_STAGE_PREFIX, is_media_stage};
use inventory::{MAX_STAGE_ATTEMPTS, is_decision_name, is_stage_for};

const LOCK: &str = ".capture.lock";
const REGISTRATION: &str = "registration";
const SOURCE_RESERVATION: &str = "source-reservation";
const MAGIC: [u8; 4] = *b"A5AR";
const VERSION: u32 = 1;
const HEADER: usize = 16;
pub(crate) const MAX_PAYLOAD: usize = 1 << 20;
// scan_all returns every extent map at once. Keep the aggregate bounded even
// if each take has 65,536 alternating gap and media records.
const MAX_TAKES: usize = 32;
const MAX_INTERRUPTS: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceReservation {
    take: u128,
    lineage: Lineage,
    source: u128,
}

impl From<&Registration> for SourceReservation {
    fn from(registration: &Registration) -> Self {
        Self {
            take: registration.take,
            lineage: registration.lineage,
            source: registration.source,
        }
    }
}

enum ReservationRecord {
    Missing,
    Damaged,
    Verified(SourceReservation),
}

/// One lock inode stays in place across operations and process exits.
#[must_use]
pub(crate) struct Custody {
    lock: File,
}

impl Drop for Custody {
    fn drop(&mut self) {
        // A concurrent spawn may still hold a duplicate until exec. Relinquish
        // explicitly at the end of custody instead of waiting for the last
        // copy to close. On failure the OS still releases on final close.
        let _ = self.lock.unlock();
    }
}

impl Store {
    pub(crate) fn lock(&self) -> Result<Custody> {
        let lock = checked_file(
            OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600),
            &self.root()?.join(LOCK),
        )?;
        match lock.try_lock() {
            Ok(()) => Ok(Custody { lock }),
            Err(TryLockError::WouldBlock) => Err(Error::Busy),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    pub(crate) fn directory(&self, take: u128) -> Result<PathBuf> {
        Ok(self.root()?.join(format!("take-{take}")))
    }

    pub(crate) fn register(&self, reg: &Registration) -> Result<Custody> {
        reg.validate()?;
        if reg.lineage != self.lineage {
            return Err(Error::Invalid("registration belongs to another lineage"));
        }

        let custody = self.lock()?;
        let takes = self.takes()?;
        if takes.len() == MAX_TAKES {
            return Err(Error::Invalid("take registration limit reached"));
        }
        for take in takes {
            if take == reg.take {
                return Err(Error::Conflict);
            }
            if self.reserved_source(take)? == Some(reg.source) {
                return Err(Error::Conflict);
            }
        }
        let dir = self.directory(reg.take)?;
        match fs::create_dir(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => return Err(Error::Conflict),
            Err(error) => return Err(error.into()),
        }
        // Confirm the parent entry for this take before allowing the
        // registration record to be published in it.
        sync_directory(self.root()?)?;
        self.publish(&dir.join(REGISTRATION), Record::Registration, reg)?;
        self.publish(
            &dir.join(SOURCE_RESERVATION),
            Record::SourceReservation,
            &SourceReservation::from(reg),
        )?;
        Ok(custody)
    }

    /// Establishes a peer's reservation for admission only. The canonical
    /// registration is still required by every recovery and decision.
    fn reserved_source(&self, take: u128) -> Result<Option<u128>> {
        let unavailable = |reason| Error::SourceIdentityUnavailable { take, reason };
        let at_take = |error| match error {
            Error::Invalid(reason) => unavailable(reason),
            error => error,
        };
        let dir = self.directory(take)?;
        if !fs::symlink_metadata(&dir)?.is_dir() {
            return Err(unavailable("invalid take directory"));
        }
        let registration = self
            .reservation_record(&dir.join(REGISTRATION), |registration: Registration| {
                registration.validate()?;
                Ok(SourceReservation::from(&registration))
            })
            .map_err(at_take)?;
        let witness_path = dir.join(SOURCE_RESERVATION);
        let witness = if witness_present(&dir, &witness_path).map_err(at_take)? {
            self.reservation_record(&witness_path, Ok)
                .map_err(at_take)?
        } else {
            ReservationRecord::Missing
        };
        for record in [&registration, &witness] {
            if let ReservationRecord::Verified(identity) = record
                && (identity.take != take
                    || identity.lineage != self.lineage
                    || identity.source == take)
            {
                return Err(unavailable("published take or lineage identity disagrees"));
            }
        }
        match (registration, witness) {
            (ReservationRecord::Verified(a), ReservationRecord::Verified(b)) if a != b => {
                Err(unavailable("registration and reservation disagree"))
            }
            (ReservationRecord::Verified(identity), _) => Ok(Some(identity.source)),
            (_, ReservationRecord::Verified(identity)) => {
                self.reconcile(&witness_path)?;
                Ok(Some(identity.source))
            }
            (ReservationRecord::Missing, ReservationRecord::Missing)
                if only_uncommitted_registration_stages(&dir)? =>
            {
                Ok(None)
            }
            _ => Err(unavailable("no verified source reservation")),
        }
    }

    fn reservation_record<T: DeserializeOwned>(
        &self,
        path: &Path,
        convert: impl FnOnce(T) -> Result<SourceReservation>,
    ) -> Result<ReservationRecord> {
        match self.read_record(path) {
            Ok(value) => convert(value).map(ReservationRecord::Verified),
            Err(Error::Io(error)) if error.kind() == ErrorKind::NotFound => {
                Ok(ReservationRecord::Missing)
            }
            Err(Error::Invalid(
                "record checksum mismatch" | "invalid record length" | "truncated file",
            )) => Ok(ReservationRecord::Damaged),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn registration(&self, take: u128) -> Result<Registration> {
        let (path, reg) = self.read_registration(take)?;
        self.reconcile(&path)?;
        sync_directory(self.root()?).map_err(|_| Error::Unknown("take directory sync"))?;
        Ok(reg)
    }

    fn read_registration(&self, take: u128) -> Result<(PathBuf, Registration)> {
        let dir = self.directory(take)?;
        if !fs::symlink_metadata(&dir)?.is_dir() {
            return Err(Error::Invalid("invalid take directory"));
        }
        let path = dir.join(REGISTRATION);
        let reg: Registration = self.read_record(&path)?;
        reg.validate()?;
        if reg.take != take || reg.lineage != self.lineage {
            return Err(Error::Invalid("registration identity or lineage mismatch"));
        }
        Ok((path, reg))
    }

    pub(crate) fn takes(&self) -> Result<Vec<u128>> {
        let mut takes = Vec::new();
        let mut unrelated = 0;
        for entry in fs::read_dir(self.root()?)? {
            let name = entry?.file_name();
            if let Some(number) = name.to_str().and_then(|name| name.strip_prefix("take-"))
                && let Ok(take) = number.parse::<u128>()
                && number == take.to_string()
            {
                if takes.len() == MAX_TAKES {
                    return Err(Error::Invalid("too many take registrations"));
                }
                takes.push(take);
            } else {
                unrelated += 1;
                if unrelated > 1024 {
                    return Err(Error::Invalid("store directory entry limit"));
                }
            }
        }
        takes.sort_unstable();
        Ok(takes)
    }

    /// Checksum and complete a staging file before exposing its immutable
    /// committed name. An error after the link leaves an unknown outcome.
    pub(crate) fn publish(&self, path: &Path, kind: Record, value: &impl Serialize) -> Result<()> {
        let payload = encoded_payload(value)?;
        let size =
            u32::try_from(payload.0.len()).map_err(|_| Error::Invalid("record length overflow"))?;
        let mut header = [0; HEADER];
        header[..4].copy_from_slice(&MAGIC);
        header[4..8].copy_from_slice(&VERSION.to_le_bytes());
        header[8..12].copy_from_slice(&size.to_le_bytes());
        header[12..].copy_from_slice(&crc32fast::hash(&payload.0).to_le_bytes());

        let dir = parent_directory(path)?;
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(Error::Invalid("invalid record name"))?;
        if kind == Record::Decision {
            if !is_decision_name(name.as_ref()) {
                return Err(Error::Invalid("unsupported decision generation"));
            }
            // The canonical stage and destination both fit their reserved
            // slots, even if an interrupted publication leaves both names.
            DirectoryBudget::read(dir, |_| Ok(()))?;
        }
        let (stage, mut file) = create_stage(dir, name)?;
        let written = (|| {
            let mut written = 0;
            write_all(&mut file, &header, None, &mut written)?;
            write_all(&mut file, &payload.0, None, &mut written)?;
            self.hooks.check(Point::Stage(kind))?;
            file.sync_all()?;
            Ok(())
        })();
        let closed = close(file);
        written.and(closed)?;

        self.hooks.check(Point::Publish(kind))?;
        match fs::hard_link(&stage, path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => return Err(Error::Conflict),
            // Publish by a local hard link. A syscall failure leaves no
            // new name, and no existing committed name can be overwritten.
            Err(error) => return Err(error.into()),
        }
        self.hooks
            .check(Point::Directory(kind))
            .map_err(|_| Error::Unknown("published record directory sync"))?;
        fs::remove_file(stage).map_err(|_| Error::Unknown("published record staging cleanup"))?;
        sync_directory(dir).map_err(|_| Error::Unknown("published record directory sync"))?;
        self.hooks
            .check(Point::Committed(kind))
            .map_err(|_| Error::Unknown("published record acknowledgment"))?;
        Ok(())
    }

    /// Verify the envelope and deserialize the bounded payload. Journal and
    /// receipt callers must validate dependencies before confirming it again.
    pub(crate) fn read_record<T: DeserializeOwned>(&self, path: &Path) -> Result<T> {
        let mut file = checked_file(OpenOptions::new().read(true), path)?;
        let mut header = [0; HEADER];
        read_exact(&mut file, &mut header)?;
        let ([magic, version, length, checksum], []) = header.as_chunks::<4>() else {
            return Err(Error::Invalid("invalid record header layout"));
        };
        let length = u32::from_le_bytes(*length) as usize;
        if *magic != MAGIC || u32::from_le_bytes(*version) != VERSION {
            return Err(Error::Invalid("unsupported record envelope"));
        }
        if length > MAX_PAYLOAD || file.metadata()?.len() != (HEADER + length) as u64 {
            return Err(Error::Invalid("invalid record length"));
        }

        let mut payload = vec![0; length];
        read_exact(&mut file, &mut payload)?;
        if crc32fast::hash(&payload) != u32::from_le_bytes(*checksum) {
            return Err(Error::Invalid("record checksum mismatch"));
        }
        serde_json::from_slice(&payload).map_err(|_| Error::Invalid("invalid record payload"))
    }

    /// Re-establish synchronization of a surviving record or its media
    /// under custody after its contents and dependencies have been verified.
    pub(crate) fn reconcile(&self, path: &Path) -> Result<()> {
        self.hooks
            .check(Point::Reconcile)
            .map_err(|_| Error::Unknown("reconciliation sync"))?;
        let file = checked_file(OpenOptions::new().read(true), path)
            .map_err(|_| Error::Unknown("reconciliation file unavailable"))?;
        let synced = file.sync_all();
        let closed = close(file);
        synced.map_err(|_| Error::Unknown("reconciliation file sync"))?;
        closed.map_err(|_| Error::Unknown("reconciliation file close"))?;
        sync_directory(parent_directory(path)?)
            .map_err(|_| Error::Unknown("reconciliation directory sync"))
    }
}

fn witness_present(dir: &Path, path: &Path) -> Result<bool> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => return Err(Error::Invalid("source reservation is not a regular file")),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    if metadata.nlink() == 1 {
        return Ok(true);
    }
    let mut matched = false;
    if metadata.nlink() == 2 {
        DirectoryBudget::read(dir, |entry| {
            if entry
                .file_name()
                .to_str()
                .is_some_and(|name| is_stage_for(name, SOURCE_RESERVATION))
                && entry.file_type()?.is_file()
            {
                let staged = entry.metadata()?;
                matched |= (staged.dev(), staged.ino()) == (metadata.dev(), metadata.ino());
            }
            Ok(())
        })?;
    }
    if matched {
        Ok(true)
    } else {
        Err(Error::Invalid("unexplained source reservation links"))
    }
}

fn only_uncommitted_registration_stages(dir: &Path) -> Result<bool> {
    let mut only_stages = true;
    DirectoryBudget::read(dir, |entry| {
        only_stages &= entry
            .file_name()
            .to_str()
            .is_some_and(|name| is_stage_for(name, REGISTRATION))
            && entry.file_type()?.is_file()
            && entry.metadata()?.nlink() == 1;
        Ok(())
    })?;
    Ok(only_stages)
}

fn parent_directory(path: &Path) -> Result<&Path> {
    path.parent()
        .ok_or(Error::Invalid("record has no parent directory"))
}

pub(crate) fn checked_file(options: &mut OpenOptions, path: &Path) -> Result<File> {
    // Refuse a symlink, and do not block opening a malformed FIFO.
    let file = options.custom_flags(O_NOFOLLOW | O_NONBLOCK).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(Error::Invalid("expected a regular file"));
    }
    Ok(file)
}

pub(crate) fn sync_directory(path: &Path) -> Result<()> {
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(O_DIRECTORY)
        .open(path)?;
    let synced = dir.sync_all();
    let closed = close(dir);
    synced?;
    closed
}

fn create_stage(dir: &Path, name: &str) -> Result<(PathBuf, File)> {
    for index in 0..MAX_STAGE_ATTEMPTS {
        let stage = dir.join(format!(".staged-{name}-{index}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&stage)
        {
            Ok(file) => return Ok((stage, file)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(Error::Invalid("too many abandoned record staging files"))
}

/// Use the same hard byte limit for pending validation and actual records.
pub(crate) fn check_payload_size(value: &impl Serialize, limit: usize) -> Result<()> {
    let encoded = encoded_payload(value)?;
    if encoded.0.len() > limit {
        return Err(Error::Invalid("record payload exceeds decision limit"));
    }
    Ok(())
}

fn encoded_payload(value: &impl Serialize) -> Result<Payload> {
    let mut payload = Payload(Vec::new());
    serde_json::to_writer(&mut payload, value)?;
    Ok(payload)
}

struct Payload(Vec<u8>);

impl Write for Payload {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.0.len().saturating_add(data.len()) > MAX_PAYLOAD {
            return Err(io::Error::other("record exceeds the fixture size limit"));
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) fn read_exact(file: &mut File, mut data: &mut [u8]) -> Result<()> {
    let mut interrupts = 0;
    while !data.is_empty() {
        match file.read(data) {
            Ok(0) => return Err(Error::Invalid("truncated file")),
            Ok(read) => data = &mut data[read..],
            Err(error) if error.kind() == ErrorKind::Interrupted && interrupts < MAX_INTERRUPTS => {
                interrupts += 1;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

pub(crate) fn write_all(
    file: &mut File,
    mut data: &[u8],
    hooks: Option<&dyn Hooks>,
    written: &mut u64,
) -> Result<()> {
    let mut interrupts = 0;
    while !data.is_empty() {
        let result = if let Some(hooks) = hooks {
            hooks
                .check(Point::MediaWrite)
                .and_then(|()| hooks.write(file, data))
        } else {
            file.write(data)
        };
        match result {
            Ok(0) => return Err(io::Error::from(ErrorKind::WriteZero).into()),
            Ok(count) if count <= data.len() => {
                *written = written
                    .checked_add(count as u64)
                    .ok_or(Error::Invalid("written byte count overflow"))?;
                data = &data[count..];
            }
            Ok(_) => return Err(Error::Invalid("write returned an impossible byte count")),
            Err(error) if error.kind() == ErrorKind::Interrupted && interrupts < MAX_INTERRUPTS => {
                interrupts += 1;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

pub(crate) fn close(file: File) -> Result<()> {
    // nix transfers ownership to a single close syscall. An error is
    // reported without attempting close again on a consumed descriptor.
    nix::unistd::close(file).map_err(|error| io::Error::from_raw_os_error(error as i32).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp::Temp;
    use crate::{Format, Lineage};

    impl Temp {
        fn store(&self) -> Store {
            Store::new(self.path(), Lineage::Unsaved(u128::MAX - 1))
        }
    }

    fn registration() -> Registration {
        Registration {
            lineage: Lineage::Unsaved(u128::MAX - 1),
            take: u128::MAX,
            source: 43,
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

    struct FailsAt(Point);

    impl Hooks for FailsAt {
        fn check(&self, point: Point) -> io::Result<()> {
            if point == self.0 {
                Err(io::Error::other("controlled failure"))
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn a_witness_left_after_unknown_acknowledgment_reserves_only_its_source() {
        let temp = Temp::new();
        let store = temp.store();
        let registration = registration();
        let uncertain = store
            .clone()
            .with_hooks(FailsAt(Point::Directory(Record::SourceReservation)));
        assert!(matches!(
            uncertain.register(&registration),
            Err(Error::Unknown(_))
        ));
        let dir = store.directory(registration.take).unwrap();
        let witness = dir.join(SOURCE_RESERVATION);
        let stage = dir.join(".staged-source-reservation-0");
        assert_eq!(fs::metadata(&witness).unwrap().nlink(), 2);
        assert_eq!(
            fs::metadata(&witness).unwrap().ino(),
            fs::metadata(stage).unwrap().ino()
        );
        let registration_path = dir.join(REGISTRATION);
        let mut damaged = fs::read(&registration_path).unwrap();
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(&registration_path, &damaged).unwrap();

        let mut next = Registration {
            take: 100,
            ..registration.clone()
        };
        assert!(matches!(store.register(&next), Err(Error::Conflict)));
        next.source += 1;
        let failed_reconcile = store.clone().with_hooks(FailsAt(Point::Reconcile));
        assert!(matches!(
            failed_reconcile.register(&next),
            Err(Error::Unknown(_))
        ));
        assert!(!store.directory(next.take).unwrap().exists());
        drop(store.register(&next).unwrap());
        assert_eq!(fs::read(registration_path).unwrap(), damaged);
        assert!(store.scan(registration.take).is_err());
        assert!(matches!(
            store.scan(next.take).unwrap(),
            crate::Scan::NoVerifiedData(_)
        ));
    }

    #[test]
    fn a_legacy_registration_works_but_ambiguous_source_data_remains_blocked() {
        let temp = Temp::new();
        let store = temp.store();
        let registration = registration();
        let take = registration.take;
        let dir = store.directory(take).unwrap();
        fs::create_dir(&dir).unwrap();
        let registration_path = dir.join(REGISTRATION);
        // Produce the old shape with the existing envelope and no witness.
        store
            .publish(&registration_path, Record::Registration, &registration)
            .unwrap();
        let mut next = Registration {
            take: 100,
            ..registration
        };
        assert!(matches!(store.register(&next), Err(Error::Conflict)));
        next.source += 1;

        let mut damaged = fs::read(&registration_path).unwrap();
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(&registration_path, &damaged).unwrap();
        assert!(matches!(store.register(&next),
            Err(Error::SourceIdentityUnavailable { take: blocked, .. }) if blocked == take));
        assert!(!store.directory(next.take).unwrap().exists());
        assert_eq!(fs::read(&registration_path).unwrap(), damaged);

        fs::remove_file(registration_path).unwrap();
        fs::write(dir.join("p-0"), b"an unresolved original record").unwrap();
        assert!(matches!(store.register(&next),
            Err(Error::SourceIdentityUnavailable { take: blocked, .. }) if blocked == take));
        assert!(!store.directory(next.take).unwrap().exists());
    }

    #[test]
    fn preflight_uses_the_same_exact_encoded_byte_ceiling_as_publication() {
        let fits = "x".repeat(MAX_PAYLOAD - 2);
        let too_large = "x".repeat(MAX_PAYLOAD - 1);
        assert_eq!(encoded_payload(&fits).unwrap().0.len(), MAX_PAYLOAD);
        check_payload_size(&fits, MAX_PAYLOAD).unwrap();
        assert!(check_payload_size(&too_large, MAX_PAYLOAD).is_err());
        let temp = Temp::new();
        let store = temp.store();
        assert!(
            store
                .publish(&temp.path().join("too-large"), Record::Range, &too_large)
                .is_err()
        );
        assert!(!temp.path().join("too-large").exists());
    }

    #[test]
    fn damaged_witness_is_only_tolerated_with_a_healthy_canonical_record() {
        let temp = Temp::new();
        let store = temp.store();
        let registration = registration();
        let take = registration.take;
        drop(store.register(&registration).unwrap());
        let dir = store.directory(take).unwrap();
        let witness = dir.join(SOURCE_RESERVATION);
        let mut damaged = fs::read(&witness).unwrap();
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(&witness, &damaged).unwrap();
        let mut next = Registration {
            take: 100,
            source: 900,
            ..registration
        };
        drop(store.register(&next).unwrap());
        next.take += 1;
        next.source += 1;

        fs::remove_file(dir.join(REGISTRATION)).unwrap();
        assert!(matches!(store.register(&next),
            Err(Error::SourceIdentityUnavailable { take: blocked, .. }) if blocked == take));
        assert_eq!(fs::read(witness).unwrap(), damaged);
        assert!(!store.directory(next.take).unwrap().exists());
    }

    #[test]
    fn checked_source_disagreement_and_unexplained_hard_links_refuse_admission() {
        let temp = Temp::new();
        let store = temp.store();
        let registration = registration();
        let take = registration.take;
        drop(store.register(&registration).unwrap());
        let dir = store.directory(take).unwrap();
        let witness = dir.join(SOURCE_RESERVATION);
        let unrelated = dir.join("another-name");
        let next = Registration {
            take: 100,
            source: 900,
            ..registration.clone()
        };
        fs::hard_link(&witness, &unrelated).unwrap();
        assert!(matches!(store.register(&next),
            Err(Error::SourceIdentityUnavailable { take: blocked, .. }) if blocked == take));
        fs::remove_file(unrelated).unwrap();

        fs::remove_file(&witness).unwrap();
        let reservation = SourceReservation {
            source: 744,
            ..SourceReservation::from(&registration)
        };
        store
            .publish(&witness, Record::SourceReservation, &reservation)
            .unwrap();
        assert!(matches!(store.register(&next),
            Err(Error::SourceIdentityUnavailable { take: blocked, .. }) if blocked == take));
        assert!(!store.directory(next.take).unwrap().exists());
    }

    #[test]
    fn release_is_not_delayed_by_an_inherited_open_file_description() {
        let temp = Temp::new();
        let store = temp.store();
        let custody = store.lock().unwrap();
        // Like a concurrent process spawn between fork and exec, the extra
        // descriptor shares the lock with the original open file description.
        let inherited = custody.lock.try_clone().unwrap();
        assert!(matches!(store.lock(), Err(Error::Busy)));
        drop(custody);
        let next = store.lock().unwrap();
        drop(inherited);
        assert!(matches!(store.lock(), Err(Error::Busy)));
        drop(next);
    }

    #[test]
    fn store_refuses_an_excess_take_without_stranding_existing_registrations() {
        let temp = Temp::new();
        let store = temp.store();
        for index in 0..MAX_TAKES as u128 {
            let registration = Registration {
                take: index,
                source: index + 100,
                ..registration()
            };
            drop(store.register(&registration).unwrap());
        }
        assert!(matches!(
            store.register(&registration()),
            Err(Error::Invalid(_))
        ));
        let scanned = store.scan_all().unwrap();
        assert_eq!(scanned.len(), MAX_TAKES);
        assert!(
            scanned
                .iter()
                .all(|(_, result)| matches!(result, Ok(crate::Scan::NoVerifiedData(_))))
        );
    }

    #[test]
    fn registration_confirms_identity_and_custody_excludes_an_alias() {
        let temp = Temp::new();
        let store = temp.store();
        let registration = registration();
        let custody = store.register(&registration).unwrap();
        let alias = Store::new(temp.path().join("."), registration.lineage);
        assert!(matches!(alias.lock(), Err(Error::Busy)));
        drop(custody);

        let custody = alias.lock().unwrap();
        assert_eq!(alias.takes().unwrap(), [u128::MAX]);
        assert_eq!(alias.registration(u128::MAX).unwrap(), registration);
        drop(custody);

        assert!(matches!(
            store.register(&registration),
            Err(Error::Conflict)
        ));
        let duplicate_source = Registration {
            take: 99,
            ..registration.clone()
        };
        assert!(matches!(
            store.register(&duplicate_source),
            Err(Error::Conflict)
        ));
        assert!(!store.directory(99).unwrap().exists());
        assert_eq!(store.takes().unwrap(), [u128::MAX]);
    }

    #[test]
    fn failed_staging_sync_keeps_complete_record_out_of_committed_names() {
        let temp = Temp::new();
        let store = temp
            .store()
            .with_hooks(FailsAt(Point::Stage(Record::Registration)));
        let registration = registration();
        assert!(matches!(store.register(&registration), Err(Error::Io(_))));

        let store = temp.store();
        let custody = store.lock().unwrap();
        let stage = store
            .directory(registration.take)
            .unwrap()
            .join(".staged-registration-0");
        assert_eq!(
            store.read_record::<Registration>(&stage).unwrap(),
            registration
        );
        assert!(matches!(
            store.registration(registration.take),
            Err(Error::Io(error)) if error.kind() == ErrorKind::NotFound
        ));
        drop(custody);
        assert!(matches!(
            store.register(&registration),
            Err(Error::Conflict)
        ));
    }

    #[test]
    fn visible_registration_after_unknown_sync_requires_reconciliation() {
        let temp = Temp::new();
        let store = temp
            .store()
            .with_hooks(FailsAt(Point::Directory(Record::Registration)));
        let registration = registration();
        assert!(matches!(
            store.register(&registration),
            Err(Error::Unknown(_))
        ));

        let store = temp.store().with_hooks(FailsAt(Point::Reconcile));
        let custody = store.lock().unwrap();
        assert!(matches!(
            store.registration(registration.take),
            Err(Error::Unknown(_))
        ));
        drop(custody);

        let store = temp.store();
        let custody = store.lock().unwrap();
        let path = store
            .directory(registration.take)
            .unwrap()
            .join(REGISTRATION);
        let original = fs::read(&path).unwrap();
        assert_eq!(store.registration(registration.take).unwrap(), registration);
        assert_eq!(fs::read(path).unwrap(), original);
        drop(custody);
        assert!(matches!(
            store.register(&registration),
            Err(Error::Conflict)
        ));
    }

    #[test]
    fn published_name_cannot_be_overwritten_and_corrupt_envelopes_fail() {
        let temp = Temp::new();
        let store = temp.store();
        let custody = store.lock().unwrap();
        let record = temp.path().join("d-1");
        store.publish(&record, Record::Decision, &123).unwrap();
        let original = fs::read(&record).unwrap();
        assert!(matches!(
            store.publish(&record, Record::Decision, &321),
            Err(Error::Conflict)
        ));
        assert_eq!(fs::read(&record).unwrap(), original);

        let malformed = temp.path().join("malformed");
        fs::write(&malformed, &original[..8]).unwrap();
        assert!(matches!(
            store.read_record::<u32>(&malformed),
            Err(Error::Invalid(_))
        ));

        let mut corrupt = original.clone();
        corrupt[HEADER] = b'9';
        fs::write(&malformed, &corrupt).unwrap();
        assert!(matches!(
            store.read_record::<u32>(&malformed),
            Err(Error::Invalid("record checksum mismatch"))
        ));

        let mut oversized = original;
        oversized[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        fs::write(&malformed, oversized).unwrap();
        assert!(matches!(
            store.read_record::<u32>(&malformed),
            Err(Error::Invalid("invalid record length"))
        ));
        drop(custody);
    }
}
