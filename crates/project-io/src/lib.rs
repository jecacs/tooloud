//! Local snapshots, durable operation receipts and saved versions for Too Loud.
//!
//! The writer is a trusted host API. It owns the only command service for the
//! directory. Each durable reply follows a checked SQLite commit.
#![forbid(unsafe_code)]

mod codec;
mod error;

pub use error::Error;

mod catalog;
mod database;
mod directory;
mod operation;
mod retune;
mod writer;

pub use catalog::{Original, SourceIdentity};
pub use codec::Digest;
pub use operation::{
    Assigned, Edit, Effect, Intent, LineageId, Receipt, Request, Scope, Transaction, VersionId,
};
pub use retune::check_electric_retune_candidate;
pub use writer::{
    EditorReplay, EventChange, NoteChange, PreparedAdoption, RecoveryOffer, SaveClose, SaveStart,
    SaveTicket, SavedVersion, TransitionChange, VersionDiff, Writer, WrittenEvent,
};

#[cfg(test)]
extern crate self as librecompose_project_io;

#[cfg(test)]
#[path = "../fixtures/saved_score.rs"]
#[allow(dead_code)]
mod fixture;
