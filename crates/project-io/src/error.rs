use std::{fmt, io};

use librecompose_project_core::{CommandError, StructureError, TempoError, ValueError};

/// A diagnostic from validation, the writer or the local filesystem.
#[derive(Debug)]
pub enum Error {
    /// An invalid or inconsistent project record.
    Invalid(&'static str),
    /// A valid core feature outside this format's supported subset.
    Unsupported(&'static str),
    /// A file record or a collection exceeds the format limit.
    Limit(&'static str),
    /// An unknown on-disk format.
    Format,
    /// The project directory has only an incomplete initialization footprint.
    IncompleteProject,
    /// Another process or path alias holds the project writer lock.
    Busy,
    /// The directory, lock, database or confirmed generation changed.
    Drift,
    /// A commit or durability barrier failed. Reopen to reconcile.
    Uncertain(Box<Error>),
    /// The attached writer cannot confirm durable state it already relies on.
    UnconfirmedState(Box<Error>),
    /// The writer cannot accept actions until it is reopened.
    Fenced,
    /// The writer session has closed.
    Closed,
    /// The project is awaiting an explicit recovery decision.
    NeedsRecovery,
    /// Closing requires an explicit Save or Discard.
    Unsaved,
    /// Work was discarded before the first Save. Only inspection is available.
    NoDocument,
    /// The recovery offer or Save ticket is no longer current.
    StaleToken,
    /// Another Save ticket is outstanding.
    SaveInProgress,
    /// The request belongs to a different project or lineage.
    Scope,
    /// The same operation identity is bound to another request.
    OperationConflict,
    /// No receipt is known for an operation from an earlier session.
    UnknownOutcome,
    /// A new request named an outdated revision or snapshot.
    StaleRequest,
    /// A saved version does not exist in this lineage.
    UnknownVersion,
    /// A source original is unavailable.
    MissingOriginal(String),
    /// A source original's bytes do not match its stored digest.
    ChangedOriginal(String),
    /// A durable operation was rejected by the core.
    Command(Box<CommandError>),
    /// I/O failed.
    Io(io::Error),
    /// SQLite failed.
    Sql(rusqlite::Error),
    /// A stored record was malformed.
    Json(serde_json::Error),
    /// A decoded value was invalid.
    Value(ValueError),
    /// Decoded fields failed aggregate validation.
    Structure(StructureError),
    /// An invalid time or tempo.
    Tempo(TempoError),
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(reason) => write!(out, "invalid project record: {reason}"),
            Self::Unsupported(reason) => write!(out, "unsupported project content: {reason}"),
            Self::Limit(reason) => write!(out, "project format limit exceeded: {reason}"),
            Self::Format => out.write_str("unknown project format"),
            Self::IncompleteProject => out.write_str("project initialization is incomplete"),
            Self::Busy => out.write_str("another writer holds the project"),
            Self::Drift => out.write_str("project writer identity or generation changed"),
            Self::Uncertain(cause) => write!(out, "durable outcome is uncertain: {cause}"),
            Self::UnconfirmedState(cause) => write!(
                out,
                "attached project state could not be confirmed: {cause}"
            ),
            Self::Fenced => out.write_str("writer is fenced; reconcile by reopening"),
            Self::Closed => out.write_str("project writer closed"),
            Self::NeedsRecovery => out.write_str("project has pending recoverable work"),
            Self::Unsaved => out.write_str("closing requires an explicit Save or Discard"),
            Self::NoDocument => out.write_str("project was discarded before its first save"),
            Self::StaleToken => out.write_str("recovery offer or Save ticket is stale"),
            Self::SaveInProgress => out.write_str("another Save ticket is outstanding"),
            Self::Scope => out.write_str("another project or lineage"),
            Self::OperationConflict => out.write_str("operation is bound to a different request"),
            Self::UnknownOutcome => out.write_str("unknown outcome from an earlier session"),
            Self::StaleRequest => out.write_str("request names an outdated revision or snapshot"),
            Self::UnknownVersion => out.write_str("unknown saved version in this lineage"),
            Self::MissingOriginal(name) => write!(out, "missing original {name}"),
            Self::ChangedOriginal(name) => write!(out, "changed original {name}"),
            Self::Command(error) => fmt::Display::fmt(error, out),
            Self::Io(error) => fmt::Display::fmt(error, out),
            Self::Sql(error) => fmt::Display::fmt(error, out),
            Self::Json(error) => fmt::Display::fmt(error, out),
            Self::Value(error) => fmt::Display::fmt(error, out),
            Self::Structure(error) => fmt::Display::fmt(error, out),
            Self::Tempo(error) => fmt::Display::fmt(error, out),
        }
    }
}

impl std::error::Error for Error {}

macro_rules! convert {
    ($variant:ident, $ty:ty) => {
        impl From<$ty> for Error {
            fn from(error: $ty) -> Self {
                Self::$variant(error)
            }
        }
    };
}

convert!(Io, io::Error);
convert!(Sql, rusqlite::Error);
convert!(Json, serde_json::Error);
convert!(Value, ValueError);
convert!(Structure, StructureError);
convert!(Tempo, TempoError);

impl From<CommandError> for Error {
    fn from(error: CommandError) -> Self {
        Self::Command(Box::new(error))
    }
}
