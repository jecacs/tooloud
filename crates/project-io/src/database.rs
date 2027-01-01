//! SQLite WAL is the single publication boundary for state, versions and receipts.

use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt, path::Path, time::Duration};

use librecompose_project_core::{OperationId, ProjectId, Revision, SessionId};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior, params};

use crate::{
    Error,
    catalog::{Catalog, MAX_CATALOG, Original},
    codec::{Digest, MAX_SNAPSHOT, Snapshot, digest},
    directory::{DATABASE, Directory, Inode},
    operation::{
        Effect, Intent, LineageId, MAX_OPERATION_BYTES, Receipt, Recorded, Request, Scope,
        VersionId,
    },
};

const APPLICATION: i32 = 0x544C5031;
const FORMAT: i32 = 1;
const SCHEMA: &str = "
    CREATE TABLE sessions(
        id BLOB PRIMARY KEY CHECK(length(id) = 16),
        generation INTEGER NOT NULL UNIQUE CHECK(generation > 0)
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE operations(
        id BLOB PRIMARY KEY CHECK(length(id) = 16),
        generation INTEGER NOT NULL UNIQUE CHECK(generation > 0),
        envelope BLOB NOT NULL,
        result BLOB NOT NULL,
        digest BLOB NOT NULL CHECK(length(digest) = 32),
        saved_version INTEGER UNIQUE CHECK(saved_version = generation)
            REFERENCES versions(generation) DEFERRABLE INITIALLY DEFERRED
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE versions(
        generation INTEGER PRIMARY KEY CHECK(generation > 0),
        operation BLOB NOT NULL UNIQUE REFERENCES operations(id),
        payload BLOB NOT NULL,
        digest BLOB NOT NULL CHECK(length(digest) = 32)
    ) STRICT;
    CREATE TABLE project(
        singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
        id BLOB NOT NULL CHECK(length(id) = 16),
        lineage BLOB NOT NULL CHECK(length(lineage) = 16),
        generation INTEGER NOT NULL CHECK(generation > 0),
        session BLOB NOT NULL REFERENCES sessions(id),
        revision BLOB NOT NULL CHECK(length(revision) = 8),
        watermark BLOB NOT NULL CHECK(length(watermark) = 16),
        saved INTEGER REFERENCES versions(generation),
        work BLOB,
        work_digest BLOB CHECK(length(work_digest) = 32),
        catalog BLOB NOT NULL,
        catalog_digest BLOB NOT NULL CHECK(length(catalog_digest) = 32),
        last_operation BLOB REFERENCES operations(id),
        seal BLOB NOT NULL CHECK(length(seal) = 32),
        CHECK((work IS NULL) = (work_digest IS NULL))
    ) STRICT;
";

pub(crate) struct Database {
    // Drop SQLite and its sidecar handles before releasing the stable lock.
    connection: Connection,
    pub directory: Directory,
    inode: Inode,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Header {
    pub scope: Scope,
    pub generation: i64,
    pub session: SessionId,
    pub revision: Revision,
    pub watermark: [u8; 16],
    pub saved: Option<i64>,
    pub work_digest: Option<Digest>,
    pub catalog_digest: Digest,
    pub last_operation: Option<OperationId>,
}

impl Header {
    pub fn next(&self) -> Result<Self, Error> {
        Ok(Self {
            generation: self
                .generation
                .checked_add(1)
                .ok_or(Error::Limit("database generation"))?,
            ..self.clone()
        })
    }

    pub fn set_work(&mut self, work: Option<&Snapshot>) {
        self.work_digest = work.map(|work| work.digest);
        if let Some(work) = work {
            self.revision = work.project.revision();
            self.watermark = work.project.identity_watermark();
        }
    }

    fn seal(&self) -> Digest {
        let mut bytes = Vec::with_capacity(169);
        bytes.extend_from_slice(&self.scope.project.to_bytes());
        bytes.extend_from_slice(&self.scope.lineage.0);
        bytes.extend_from_slice(&self.generation.to_be_bytes());
        bytes.extend_from_slice(&self.session.to_bytes());
        bytes.extend_from_slice(&self.revision.get().to_be_bytes());
        bytes.extend_from_slice(&self.watermark);
        bytes.extend_from_slice(&self.saved.unwrap_or_default().to_be_bytes());
        bytes.push(u8::from(self.work_digest.is_some()));
        bytes.extend_from_slice(&self.work_digest.unwrap_or_default());
        bytes.extend_from_slice(&self.catalog_digest);
        bytes.extend_from_slice(
            &self
                .last_operation
                .map(OperationId::to_bytes)
                .unwrap_or_default(),
        );
        digest(&bytes)
    }

    fn validate(&self) -> Result<(), Error> {
        if self.scope.lineage.0 == [0; 16]
            || self.generation <= 0
            || self
                .saved
                .is_some_and(|saved| saved <= 0 || saved > self.generation)
            || (self.saved.is_some() && self.work_digest.is_none())
        {
            return Err(Error::Invalid("project metadata"));
        }
        Ok(())
    }
}

pub(crate) struct Loaded {
    pub header: Header,
    pub work: Option<Snapshot>,
    pub saved: Option<Snapshot>,
    pub catalog: Catalog,
}

pub(crate) struct Mutation<'a> {
    pub header: &'a Header,
    pub work: Option<&'a Snapshot>,
    pub recorded: Option<(&'a Receipt, &'a Recorded)>,
    pub saved: Option<&'a Snapshot>,
}

impl Database {
    pub fn create(
        path: &Path,
        work: Snapshot,
        originals: &[Original<'_>],
        adopted_session: Option<SessionId>,
    ) -> Result<(Self, Loaded), Error> {
        let catalog = Catalog::build(&work.project, originals)?;
        let payload = catalog.encode()?;
        let directory = Directory::acquire(path, true)?;
        catalog.write_originals(&directory, originals)?;
        catalog.verify(&directory)?;
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(directory.path(DATABASE))?;
        let expected = Inode::from(&file.metadata()?);
        drop(file);
        let mut database = Self::connect(directory, expected)?;
        database.activate(true)?;
        let tx = database
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(SCHEMA)?;
        tx.pragma_update(None, "application_id", APPLICATION)?;
        tx.pragma_update(None, "user_version", FORMAT)?;
        let lineage: [u8; 16] = random(&tx)?;
        let session = match adopted_session {
            Some(session) => session,
            None => SessionId::from_bytes(random(&tx)?)?,
        };
        tx.execute(
            "INSERT INTO sessions VALUES (?1, 1)",
            params![session.to_bytes()],
        )?;
        let header = Header {
            scope: Scope {
                project: work.project.id(),
                lineage: LineageId(lineage),
            },
            session,
            generation: 1,
            revision: work.project.revision(),
            watermark: work.project.identity_watermark(),
            saved: None,
            work_digest: Some(work.digest),
            catalog_digest: digest(&payload),
            last_operation: None,
        };
        header.validate()?;
        tx.execute(
            "INSERT INTO project VALUES (1, ?1, ?2, 1, ?3, ?4, ?5, NULL, ?6, ?7, ?8, ?9, NULL, ?10)",
            params![
                header.scope.project.to_bytes(),
                lineage,
                session.to_bytes(),
                header.revision.get().to_be_bytes(),
                header.watermark,
                work.payload.as_ref(),
                work.digest,
                payload,
                header.catalog_digest,
                header.seal(),
            ],
        )?;
        tx.commit().map_err(uncertain)?;
        #[cfg(test)]
        fault::hit(fault::Point::BeforeDirectorySync).map_err(uncertain)?;
        database.finish_sync()?;
        Ok((
            database,
            Loaded {
                header,
                work: Some(work),
                saved: None,
                catalog,
            },
        ))
    }

    pub fn open(path: &Path) -> Result<(Self, Loaded), Error> {
        let directory = Directory::acquire(path, false)?;
        let inode = directory.check_database(None)?;
        let mut database = Self::connect(directory, inode)?;
        let mut loaded = database.load().map_err(|error| {
            if matches!(&error, Error::Sql(rusqlite::Error::SqliteFailure(code, _))
                if matches!(code.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked))
            {
                uncertain(error)
            } else {
                error
            }
        })?;
        database.activate(false).map_err(uncertain)?;
        // A FULL-synchronous writer commit makes the exact observed generation
        // durable before this process can return any old receipt.
        let mut next = loaded.header.next()?;
        next.session = database.fresh_session(loaded.header.session)?;
        database.publish(
            &loaded.header,
            Mutation {
                header: &next,
                work: loaded.work.as_ref(),
                recorded: None,
                saved: None,
            },
        )?;
        loaded.header = next;
        Ok((database, loaded))
    }

    fn connect(directory: Directory, inode: Inode) -> Result<Self, Error> {
        directory.check_database(Some(inode))?;
        let connection = Connection::open_with_flags(
            directory.path(DATABASE),
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NOFOLLOW
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(Duration::ZERO)?;
        connection.pragma_update(None, "trusted_schema", false)?;
        Ok(Self {
            connection,
            directory,
            inode,
        })
    }

    fn activate(&self, create: bool) -> Result<(), Error> {
        self.directory.check_database(Some(self.inode))?;
        if create {
            self.connection.pragma_update(None, "journal_mode", "WAL")?;
        }
        let mode: String = self
            .connection
            .pragma_query_value(None, "journal_mode", |row| row.get(0))?;
        if mode != "wal" {
            return Err(Error::Format);
        }
        self.connection.pragma_update(None, "synchronous", "FULL")?;
        self.connection.pragma_update(None, "foreign_keys", true)?;
        let sync: i32 = self
            .connection
            .pragma_query_value(None, "synchronous", |row| row.get(0))?;
        let foreign_keys: bool =
            self.connection
                .pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
        if sync != 2 || !foreign_keys {
            return Err(Error::Invalid("required SQLite writer settings"));
        }
        self.directory.check_database(Some(self.inode))?;
        Ok(())
    }

    fn load(&self) -> Result<Loaded, Error> {
        let application: i32 =
            self.connection
                .pragma_query_value(None, "application_id", |row| row.get(0))?;
        let format: i32 = self
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        if application != APPLICATION || format != FORMAT {
            return Err(Error::Format);
        }
        let header = read_header(&self.connection)?;
        let latest_operation = self
            .connection
            .query_row(
                "SELECT id FROM operations ORDER BY generation DESC LIMIT 1",
                [],
                |row| row.get::<_, [u8; 16]>(0),
            )
            .optional()?
            .map(OperationId::from_bytes)
            .transpose()?;
        let latest_save: Option<i64> =
            self.connection
                .query_row("SELECT max(generation) FROM versions", [], |row| row.get(0))?;
        let latest_save_receipt: Option<i64> =
            self.connection
                .query_row("SELECT max(saved_version) FROM operations", [], |row| {
                    row.get(0)
                })?;
        if latest_operation != header.last_operation
            || latest_save != header.saved
            || latest_save_receipt != latest_save
        {
            return Err(Error::Invalid("latest operation or version pointer"));
        }
        if self
            .connection
            .query_row("PRAGMA foreign_key_check", [], |_| Ok(()))
            .optional()?
            .is_some()
        {
            return Err(Error::Invalid("dangling project record reference"));
        }
        let (work, catalog): (Option<Vec<u8>>, Option<Vec<u8>>) = self.connection.query_row(
            "SELECT CASE WHEN length(work) <= ?1 THEN work END,
                    CASE WHEN length(catalog) <= ?2 THEN catalog END FROM project WHERE singleton=1",
            params![MAX_SNAPSHOT as u32, MAX_CATALOG as u32],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let work = match (work, header.work_digest) {
            (Some(payload), Some(digest)) => Some(Snapshot::load(payload, digest)?),
            (None, None) => None,
            _ => return Err(Error::Limit("working snapshot bytes")),
        };
        let catalog = Catalog::load(
            &catalog.ok_or(Error::Limit("catalog bytes"))?,
            header.catalog_digest,
        )?;
        catalog.verify(&self.directory)?;
        if let Some(work) = &work {
            validate_snapshot(&header, work, true)?;
            catalog.check_project(&work.project)?;
        }
        let saved = header.saved.map(|g| self.version(&header, g)).transpose()?;
        if let Some(saved) = &saved {
            catalog.check_project(&saved.project)?;
        }
        if let Some(id) = header.last_operation {
            let (_, _, receipt) = self
                .receipt(&header, id)?
                .ok_or(Error::Invalid("missing latest operation receipt"))?;
            if work.is_none()
                && (receipt.effect != Effect::Discarded || receipt.revision != header.revision)
            {
                return Err(Error::Invalid("missing work without confirmed Discard"));
            }
            if receipt.effect == Effect::Discarded
                && receipt.revision == header.revision
                && work.as_ref().map(|w| &w.project) != saved.as_ref().map(|s| &s.project)
            {
                return Err(Error::Invalid("discarded work differs from saved content"));
            }
        } else if work.is_none() {
            return Err(Error::Invalid("missing work without confirmed Discard"));
        }
        Ok(Loaded {
            header,
            work,
            saved,
            catalog,
        })
    }

    pub fn publish(&mut self, current: &Header, mutation: Mutation<'_>) -> Result<(), Error> {
        self.write(current, mutation).map_err(uncertain)
    }

    fn write(&mut self, current: &Header, mutation: Mutation<'_>) -> Result<(), Error> {
        let Mutation {
            header,
            work,
            recorded,
            saved,
        } = mutation;
        self.directory.check_database(Some(self.inode))?;
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        confirm_head(&tx, current)?;
        if header.session != current.session {
            tx.execute(
                "INSERT INTO sessions VALUES (?1, ?2)",
                params![header.session.to_bytes(), header.generation],
            )?;
        }
        if let Some((receipt, recorded)) = recorded {
            tx.execute(
                "INSERT INTO operations VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    receipt.operation.to_bytes(),
                    header.generation,
                    recorded.envelope,
                    recorded.result,
                    recorded.checksum,
                    saved.map(|_| header.generation)
                ],
            )?;
        }
        if let Some(saved) = saved {
            let (receipt, _) = recorded.ok_or(Error::Invalid("unbound saved version"))?;
            tx.execute(
                "INSERT INTO versions VALUES (?1, ?2, ?3, ?4)",
                params![
                    header.generation,
                    receipt.operation.to_bytes(),
                    saved.payload.as_ref(),
                    saved.digest
                ],
            )?;
        }
        if current.work_digest != header.work_digest {
            tx.execute(
                "UPDATE project SET work=?1, work_digest=?2 WHERE singleton=1",
                params![work.map(|s| s.payload.as_ref()), header.work_digest],
            )?;
        }
        tx.execute(
            "UPDATE project SET generation=?1, session=?2, revision=?3, watermark=?4,
                saved=?5, last_operation=?6, seal=?7 WHERE singleton=1",
            params![
                header.generation,
                header.session.to_bytes(),
                header.revision.get().to_be_bytes(),
                header.watermark,
                header.saved,
                header.last_operation.map(OperationId::to_bytes),
                header.seal(),
            ],
        )?;
        #[cfg(test)]
        fault::hit(fault::Point::BeforeCommit)?;
        tx.commit()?;
        #[cfg(test)]
        fault::hit(fault::Point::BeforeDirectorySync)?;
        self.finish_sync()?;
        #[cfg(test)]
        fault::hit(fault::Point::AfterDurableCommit)?;
        Ok(())
    }

    fn finish_sync(&self) -> Result<(), Error> {
        self.directory
            .check_database(Some(self.inode))
            .map_err(uncertain)?;
        self.directory.sync().map_err(uncertain)
    }

    pub fn check(&self, confirmed: &Header) -> Result<(), Error> {
        self.directory.check_database(Some(self.inode))?;
        confirm_head(&self.connection, confirmed).map_err(|error| match error {
            Error::Drift => error,
            error => Error::UnconfirmedState(Box::new(error)),
        })
    }

    pub fn receipt(
        &self,
        header: &Header,
        operation: OperationId,
    ) -> Result<Option<(Digest, Request, Receipt)>, Error> {
        let record = self
            .connection
            .query_row(
                "SELECT generation, CASE WHEN length(envelope) <= ?2 THEN envelope END,
                    CASE WHEN length(result) <= ?2 THEN result END, digest, saved_version
             FROM operations WHERE id=?1",
                params![operation.to_bytes(), MAX_OPERATION_BYTES as u32],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, Option<Vec<u8>>>(1)?,
                        row.get::<_, Option<Vec<u8>>>(2)?,
                        row.get(3)?,
                        row.get::<_, Option<i64>>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((generation, envelope, result, checksum, saved_version)) = record else {
            return Ok(None);
        };
        let recorded = Recorded {
            envelope: envelope.ok_or(Error::Limit("receipt envelope bytes"))?,
            result: result.ok_or(Error::Limit("receipt result bytes"))?,
            checksum,
        };
        let (request, receipt) = recorded.validate()?;
        if request.scope != header.scope
            || receipt.operation != operation
            || generation <= 0
            || receipt.generation != generation.unsigned_abs()
            || generation > header.generation
            || receipt.revision > header.revision
        {
            return Err(Error::Invalid("receipt scope or ordering"));
        }
        let saved_in_effect = match receipt.effect {
            Effect::Saved(version) => Some(version.generation),
            _ => None,
        };
        if saved_version != saved_in_effect {
            return Err(Error::Invalid("receipt version reference"));
        }
        let session_start = session_start(&self.connection, request.session)?;
        if session_start > generation {
            return Err(Error::Invalid("receipt predates its issuing session"));
        }
        Ok(Some((recorded.checksum, request, receipt)))
    }

    pub fn version(&self, header: &Header, generation: i64) -> Result<Snapshot, Error> {
        if generation <= 0 || generation > header.generation {
            return Err(Error::UnknownVersion);
        }
        let record = self
            .connection
            .query_row(
                "SELECT operation, CASE WHEN length(payload) <= ?2 THEN payload END, digest
             FROM versions WHERE generation=?1",
                params![generation, MAX_SNAPSHOT as u32],
                |row| Ok((row.get(0)?, row.get::<_, Option<Vec<u8>>>(1)?, row.get(2)?)),
            )
            .optional()?;
        let (operation, payload, expected) = record.ok_or(Error::UnknownVersion)?;
        let version = VersionId {
            lineage: header.scope.lineage,
            generation,
        };
        let (_, request, receipt) = self
            .receipt(header, OperationId::from_bytes(operation)?)?
            .ok_or(Error::Invalid("saved version lacks a receipt"))?;
        if receipt.effect != Effect::Saved(version) || request.intent != Intent::Save(expected) {
            return Err(Error::Invalid("saved version differs from its receipt"));
        }
        let snapshot = Snapshot::load(
            payload.ok_or(Error::Limit("saved snapshot bytes"))?,
            expected,
        )?;
        validate_snapshot(header, &snapshot, false)?;
        if receipt.revision != snapshot.project.revision() {
            return Err(Error::Invalid(
                "saved version revision differs from its receipt",
            ));
        }
        Ok(snapshot)
    }

    /// Checks the advertised head against both saved registries without loading a snapshot.
    pub fn check_saved_head(&self, header: &Header) -> Result<(), Error> {
        let heads = self.connection.query_row(
            "SELECT (SELECT MAX(generation) FROM versions),
                    (SELECT MAX(saved_version) FROM operations)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if heads != (header.saved, header.saved) {
            return Err(Error::Invalid("saved version head"));
        }
        Ok(())
    }

    /// Checks the row and its Save binding without reading the snapshot or receipt blobs.
    pub fn saved_length(&self, header: &Header, generation: i64) -> Result<usize, Error> {
        if generation <= 0 || !header.saved.is_some_and(|head| generation <= head) {
            return Err(Error::UnknownVersion);
        }
        let row: Option<(i64, Option<i64>, Option<i64>)> = self
            .connection
            .query_row(
                "SELECT length(v.payload), o.generation, o.saved_version
             FROM versions v LEFT JOIN operations o ON o.id=v.operation WHERE v.generation=?1",
                [generation],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let (length, operation, saved) = row.ok_or(Error::UnknownVersion)?;
        if (operation, saved) != (Some(generation), Some(generation)) {
            return Err(Error::Invalid("saved version lacks a matching operation"));
        }
        let length =
            usize::try_from(length).map_err(|_| Error::Invalid("saved snapshot length"))?;
        if !(1..=MAX_SNAPSHOT).contains(&length) {
            return Err(Error::Limit("saved snapshot bytes"));
        }
        Ok(length)
    }

    pub fn check_saved_page(
        &self,
        after: i64,
        limit: u16,
        page: &[VersionId],
    ) -> Result<(), Error> {
        // The operation registry also records each Save. This catches a missing
        // earlier row without assuming adjacent generations are consecutive.
        let mut statement = self.connection.prepare(
            "SELECT saved_version FROM operations WHERE saved_version > ?1
             ORDER BY saved_version LIMIT ?2",
        )?;
        let rows = statement.query_map(params![after, limit], |row| row.get::<_, i64>(0))?;
        let saved = rows.collect::<Result<Vec<_>, _>>()?;
        if !saved
            .into_iter()
            .eq(page.iter().map(|version| version.generation))
        {
            return Err(Error::Invalid(
                "saved version page differs from operation registry",
            ));
        }
        Ok(())
    }

    pub fn versions(
        &self,
        header: &Header,
        after: i64,
        limit: u16,
    ) -> Result<Vec<VersionId>, Error> {
        if limit > 256 {
            return Err(Error::Limit("version list page"));
        }
        let mut statement = self.connection.prepare(
            "SELECT generation FROM versions WHERE generation > ?1 AND generation <= ?2 ORDER BY generation LIMIT ?3",
        )?;
        let rows = statement.query_map(params![after, header.generation, limit], |row| {
            Ok(VersionId {
                lineage: header.scope.lineage,
                generation: row.get(0)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    #[cfg(test)]
    pub fn checkpoint(&self) -> Result<(i64, i64, i64), Error> {
        Ok(self
            .connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?)
    }

    pub fn fresh_session(&self, active: SessionId) -> Result<SessionId, Error> {
        checked_rotation(active, random(&self.connection)?)
    }

    pub fn journal_settings(&self) -> Result<(String, i32), Error> {
        Ok((
            self.connection
                .pragma_query_value(None, "journal_mode", |row| row.get(0))?,
            self.connection
                .pragma_query_value(None, "synchronous", |row| row.get(0))?,
        ))
    }
}

fn confirm_head(connection: &Connection, expected: &Header) -> Result<(), Error> {
    if read_header(connection)? != *expected {
        return Err(Error::Drift);
    }
    if let Some(operation) = expected.last_operation {
        let exists = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM operations WHERE id=?1)",
            [operation.to_bytes()],
            |row| row.get::<_, bool>(0),
        )?;
        if !exists {
            return Err(Error::Invalid("missing latest operation receipt"));
        }
    }
    Ok(())
}

fn read_header(connection: &Connection) -> Result<Header, Error> {
    let (header, seal) = raw_header(connection)?;
    header.validate()?;
    if header.seal() != seal {
        return Err(Error::Invalid("project head checksum"));
    }
    if session_start(connection, header.session)? > header.generation {
        return Err(Error::Invalid(
            "active session predates the project generation",
        ));
    }
    Ok(header)
}

fn raw_header(connection: &Connection) -> Result<(Header, Digest), Error> {
    let parse = |row: &Row<'_>| -> Result<(Header, Digest), Error> {
        let session = SessionId::from_bytes(row.get(3)?)?;
        let last_operation = row
            .get::<_, Option<[u8; 16]>>(9)?
            .map(OperationId::from_bytes)
            .transpose()?;
        Ok((
            Header {
                scope: Scope {
                    project: ProjectId::from_bytes(row.get(0)?)?,
                    lineage: LineageId(row.get(1)?),
                },
                generation: row.get(2)?,
                session,
                revision: Revision::new(u64::from_be_bytes(row.get(4)?)),
                watermark: row.get(5)?,
                saved: row.get(6)?,
                work_digest: row.get(7)?,
                catalog_digest: row.get(8)?,
                last_operation,
            },
            row.get(10)?,
        ))
    };
    connection.query_row_and_then(
        "SELECT id, lineage, generation, session, revision, watermark, saved, work_digest,
            catalog_digest, last_operation, seal FROM project WHERE singleton=1",
        [],
        parse,
    )
}

// Tests can create structurally damaged but checksum-consistent records.
#[cfg(test)]
pub(crate) fn reseal_head(connection: &Connection) {
    let (header, _) = raw_header(connection).unwrap();
    connection
        .execute("UPDATE project SET seal=?1", [header.seal()])
        .unwrap();
}

fn session_start(connection: &Connection, session: SessionId) -> Result<i64, Error> {
    let generation: i64 = connection.query_row(
        "SELECT generation FROM sessions WHERE id=?1",
        [session.to_bytes()],
        |row| row.get(0),
    )?;
    if generation <= 0 {
        return Err(Error::Invalid("session generation"));
    }
    Ok(generation)
}

fn validate_snapshot(header: &Header, snapshot: &Snapshot, work: bool) -> Result<(), Error> {
    let project = &snapshot.project;
    let metadata_in_range = if work {
        project.revision() == header.revision && project.identity_watermark() == header.watermark
    } else {
        project.revision() <= header.revision && project.identity_watermark() <= header.watermark
    };
    if project.id() != header.scope.project || !metadata_in_range {
        return Err(Error::Invalid("snapshot scope or historical metadata"));
    }
    Ok(())
}

fn random(connection: &Connection) -> Result<[u8; 16], Error> {
    Ok(connection.query_row("SELECT randomblob(16)", [], |row| row.get(0))?)
}

fn checked_rotation(active: SessionId, proposed: [u8; 16]) -> Result<SessionId, Error> {
    let next = SessionId::from_bytes(proposed)?;
    if next == active {
        return Err(Error::Invalid("session identifier collision"));
    }
    Ok(next)
}

#[cfg(test)]
#[test]
fn session_rotation_refuses_the_active_identity() {
    let active = SessionId::new(1).unwrap();
    assert!(matches!(
        checked_rotation(active, active.to_bytes()),
        Err(Error::Invalid("session identifier collision"))
    ));
    let distinct = SessionId::new(2).unwrap();
    assert_eq!(
        checked_rotation(active, distinct.to_bytes()).unwrap(),
        distinct
    );
}

fn uncertain(cause: impl Into<Error>) -> Error {
    let cause = cause.into();
    match cause {
        Error::Uncertain(_) => cause,
        _ => Error::Uncertain(Box::new(cause)),
    }
}

#[cfg(test)]
pub(crate) mod fault {
    use crate::Error;
    use std::{cell::Cell, io, process};

    #[derive(Clone, Copy, PartialEq)]
    pub enum Point {
        BeforeCommit,
        BeforeDirectorySync,
        AfterDurableCommit,
    }

    #[derive(Clone, Copy)]
    pub enum Action {
        Fail,
        Exit(i32),
    }

    thread_local! {
        static NEXT: Cell<Option<(Point, Action)>> = const { Cell::new(None) };
    }

    pub fn at(point: Point, action: Action) {
        NEXT.set(Some((point, action)));
    }

    pub fn hit(point: Point) -> Result<(), Error> {
        let Some((selected, action)) = NEXT.get() else {
            return Ok(());
        };
        if point != selected {
            return Ok(());
        }
        NEXT.set(None);
        match action {
            Action::Fail => Err(io::Error::other("injected local storage failure").into()),
            Action::Exit(code) => process::exit(code),
        }
    }
}
