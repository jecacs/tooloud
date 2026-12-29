//! The local two-step score export command and its per-window decisions.

mod grid;
mod midi;
mod model;
mod musicxml;
mod storage;

#[cfg(test)]
mod host_tests;

use std::{collections::HashMap, fmt, path::PathBuf};

use librecompose_project_core::{OperationId, Revision};
use serde::{Deserialize, Deserializer, Serialize, de};
use sha2::{Digest, Sha256};

use crate::{CallError, Host, ProjectStatus, documents, operation, protocol, revision};
use model::{Format, Issue, Review};
use storage::{Binding, Destination, Error, FileName};

const MAX_OPERATIONS: usize = 256;

/// A checked object shape shared by the native and stdio transports.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub struct ScoreExportCall(#[serde(deserialize_with = "protocol::object")] WireCall);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireCall {
    session: String,
    revision: String,
    operation: String,
    format: Format,
    stem: String,
    #[serde(deserialize_with = "action")]
    action: Action,
}

#[derive(Debug)]
enum Action {
    Review,
    Cancel,
    Check,
    Write(Review),
}

fn action<'de, D: Deserializer<'de>>(input: D) -> Result<Action, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct WireAction {
        #[serde(rename = "do")]
        name: String,
        #[serde(default, deserialize_with = "present_review")]
        review: Option<Review>,
    }

    fn present_review<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Review>, D::Error> {
        model::deserialize_review(input).map(Some)
    }

    let wire: WireAction = protocol::object(input)?;
    match (wire.name.as_str(), wire.review) {
        ("review", None) => Ok(Action::Review),
        ("cancel", None) => Ok(Action::Cancel),
        ("check", None) => Ok(Action::Check),
        ("write", Some(review)) => Ok(Action::Write(review)),
        _ => Err(de::Error::custom("invalid score export action")),
    }
}

/// Checks the raw route tag and classifies shape errors without echoing input.
pub(crate) fn is_export_call(line: &str) -> bool {
    #[derive(Deserialize)]
    #[serde(transparent)]
    struct Route(#[serde(deserialize_with = "protocol::object")] Tag);

    #[derive(Deserialize)]
    struct Tag {
        call: String,
    }

    serde_json::from_str::<Route>(line).is_ok_and(|route| route.0.call == "scoreExport")
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
struct Identity {
    session: String,
    revision: String,
    operation: String,
    format: Format,
    stem: String,
}

struct CheckedCall {
    identity: Identity,
    operation: OperationId,
    revision: Revision,
    file_name: FileName,
    action: Action,
}

impl ScoreExportCall {
    fn checked(self) -> Result<CheckedCall, CallError> {
        let WireCall {
            session,
            revision: at,
            operation: key,
            format,
            stem,
            action,
        } = self.0;
        if !valid_session(&session) || at.len() > 20 || key.len() != 32 {
            return Err(bad_export_call());
        }
        let revision = revision(&at).map_err(|_| bad_export_call())?;
        let operation = operation(&key).map_err(|_| bad_export_call())?;
        let file_name = FileName::new(&stem, format).ok_or_else(|| {
            CallError::new(
                "badCall",
                "Use a file name of up to 80 bytes with letters or numbers at both ends. Spaces, hyphens and underscores can go between them.",
            )
        })?;
        Ok(CheckedCall {
            identity: Identity {
                session,
                revision: at,
                operation: key,
                format,
                stem,
            },
            operation,
            revision,
            file_name,
            action,
        })
    }
}

fn valid_session(session: &str) -> bool {
    // Both the legacy Host and hosts provisioned by a window issue these names.
    if session.len() > 58 {
        return false;
    }
    let number = match session.strip_prefix('s') {
        Some(number) => number,
        None => match session.rsplit_once("-s") {
            Some((namespace, number)) if crate::valid_preview_namespace(namespace) => number,
            _ => return false,
        },
    };
    number
        .parse::<u64>()
        .is_ok_and(|n| n != 0 && n.to_string() == number)
}

pub(crate) fn bad_export_call() -> CallError {
    CallError::new("badCall", "The score export request is invalid.")
}

fn conflicting_export() -> CallError {
    CallError::new(
        "operationConflict",
        "This export operation belongs to a different request or review.",
    )
}

/// The request identity and the current decision, without a path or file data.
#[derive(Debug, Serialize)]
pub struct ScoreExportResult {
    #[serde(flatten)]
    identity: Identity,
    #[serde(flatten)]
    outcome: Outcome,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Outcome {
    Ready {
        review: Review,
    },
    Written {
        review: Review,
    },
    Cancelled,
    Stale {
        message: &'static str,
    },
    Unavailable {
        message: &'static str,
    },
    Blocked {
        message: &'static str,
        issues: Vec<Issue>,
    },
    Failed {
        message: &'static str,
    },
    Unknown {
        message: &'static str,
    },
}

impl Outcome {
    fn stale() -> Self {
        Self::Stale {
            message: "The score or export folder changed. Start a new export review.",
        }
    }

    fn unavailable() -> Self {
        Self::Unavailable {
            message: "The local export folder is unavailable.",
        }
    }

    fn storage(error: Error) -> Self {
        match error {
            Error::Stale => Self::stale(),
            Error::Unavailable => Self::unavailable(),
            Error::NeedsPrivateFolder => Self::Unavailable {
                message: "Create a private Too Loud Exports folder (permissions 0700) in your home, then start a new export review.",
            },
            Error::Collision => Self::Failed {
                message: "That file name is already in use. Start a new review with a different name.",
            },
            Error::Failed => Self::Failed {
                message: "The file could not be placed in the export folder. Start a new review to try again.",
            },
            Error::Unknown => Self::Unknown {
                message: "The file may have been placed. Check the export folder before starting a new review.",
            },
        }
    }
}

#[derive(Default)]
pub(crate) struct Exports {
    destination: Option<Destination>,
    operations: HashMap<OperationId, Decision>,
    pending: Option<Pending>,
}

impl fmt::Debug for Exports {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Exports")
            .field("configured", &self.destination.is_some())
            .field("operations", &self.operations.len())
            .field("pending", &self.pending.is_some())
            .finish()
    }
}

struct Decision {
    identity: Identity,
    // A compact witness lets later writes verify their echo after bytes and
    // expired review details have been released. Admission compares the full review.
    review_seal: Option<[u8; 32]>,
    terminal: Option<Outcome>,
}

struct Pending {
    operation: OperationId,
    scope: Scope,
    destination: Binding,
    review: Review,
    bytes: Box<[u8]>,
}

#[derive(PartialEq)]
struct Scope {
    revision: Revision,
    project: Option<ProjectStatus>,
}

impl Exports {
    pub(crate) fn retire_pending(&mut self) {
        if let Some(pending) = self.pending.take() {
            self.finish(pending.operation, Outcome::stale());
        }
    }

    pub(crate) fn retire_for(&mut self, session: &str) {
        if self.pending_for(session).is_some() {
            self.retire_pending();
        }
    }

    fn pending_for(&self, session: &str) -> Option<&Pending> {
        self.pending
            .as_ref()
            .filter(|pending| self.operations[&pending.operation].identity.session == session)
    }

    fn finish(&mut self, operation: OperationId, outcome: Outcome) {
        self.operations
            .get_mut(&operation)
            .expect("bound export operation")
            .terminal = Some(outcome);
    }
}

impl Host {
    /// Configure an export folder under the native shell's resolved home.
    pub fn with_native_exports(mut self, home: PathBuf) -> Self {
        self.score_exports.retire_pending();
        self.score_exports.destination = Some(Destination::Home(home));
        self
    }

    /// Opt in directly from a namespaced stdio process to a private directory.
    pub fn with_preview_exports(mut self, root: PathBuf) -> Self {
        if self.preview_namespace.is_some() {
            self.score_exports.retire_pending();
            self.score_exports.destination = Some(Destination::Preview(root));
        }
        self
    }

    /// Review, approve, cancel or check a single local export by its identity.
    pub fn score_export(&mut self, call: ScoreExportCall) -> Result<ScoreExportResult, CallError> {
        let call = call.checked()?;
        let outcome = if let Some(prior) = self.score_exports.operations.get(&call.operation) {
            if prior.identity != call.identity {
                return Err(conflicting_export());
            }
            match &prior.terminal {
                Some(outcome) => {
                    if let (Action::Write(review), Some(seal)) = (&call.action, prior.review_seal)
                        && review_seal(review) != seal
                    {
                        return Err(conflicting_export());
                    }
                    outcome.clone()
                }
                None => self.pending_export(&call)?,
            }
        } else {
            self.new_export(&call)?
        };
        Ok(ScoreExportResult {
            identity: call.identity,
            outcome,
        })
    }

    /// Save can change document custody or dirty state without a new revision.
    pub(crate) fn invalidate_changed_export_scope(&mut self, name: &str) {
        if let Some(pending) = self.score_exports.pending_for(name)
            && self.export_scope(name).as_ref().ok() != Some(&pending.scope)
        {
            self.score_exports.retire_pending();
        }
    }

    fn export_scope(&self, name: &str) -> Result<Scope, CallError> {
        let session = self
            .sessions
            .get(name)
            .ok_or_else(documents::closed_session)?;
        if self.has_recovery_for(name) {
            return Err(CallError::new(
                "recoveryPending",
                "Finish the recovery decision before exporting the score.",
            ));
        }
        session.editor.ensure_available()?;
        Ok(Scope {
            revision: session.revision(),
            project: session.editor.managed().map(|project| project.status()),
        })
    }

    fn new_export(&mut self, call: &CheckedCall) -> Result<Outcome, CallError> {
        // Looking up a prior outcome cannot create a binding, even on a new Host.
        if matches!(call.action, Action::Check | Action::Write(_)) {
            return Ok(Outcome::Unknown {
                message: "This session cannot confirm the prior export. Check the export folder before starting a new review.",
            });
        }
        let scope = match self.export_scope(&call.identity.session) {
            Ok(scope) if scope.revision == call.revision => scope,
            Ok(_) => return Ok(Outcome::stale()),
            Err(error) if matches!(error.reason, "closedSession" | "recoveryPending") => {
                return Err(error);
            }
            Err(_) => {
                return Ok(Outcome::Unavailable {
                    message: "The score is unavailable. Resolve the project state before exporting.",
                });
            }
        };
        let Some(destination) = self.score_exports.destination.as_ref() else {
            return Ok(Outcome::unavailable());
        };
        let library = self
            .library
            .as_ref()
            .map(|library| library.configured_root());
        let binding = match destination.review(library) {
            Ok(binding) => binding,
            Err(error) => return Ok(Outcome::storage(error)),
        };
        if self.score_exports.operations.len() == MAX_OPERATIONS {
            return Ok(Outcome::Failed {
                message: "This window has reached its export operation limit. Open a new window to start another export review.",
            });
        }

        let mut decision = Decision {
            identity: call.identity.clone(),
            review_seal: None,
            terminal: None,
        };
        let outcome = if matches!(call.action, Action::Cancel) {
            // A cancellation can arrive before its review. Fence only this operation.
            Outcome::Cancelled
        } else {
            let folder = destination.folder();
            self.score_exports.retire_pending();
            let session = &self.sessions[&call.identity.session];
            match model::prepare(
                session.snapshot(),
                session.editor.session(),
                call.identity.format,
            ) {
                Err(issues) => Outcome::Blocked {
                    message: "This score cannot be exported in the selected format.",
                    issues,
                },
                Ok(prepared) => {
                    let mut nonce = [0; 16];
                    let bytes = u32::try_from(prepared.bytes.len())
                        .ok()
                        .filter(|size| *size > 0 && *size as usize <= grid::MAX_BYTES);
                    if let Some(bytes) = bytes
                        && getrandom::fill(&mut nonce).is_ok()
                    {
                        let review = Review {
                            ticket: format!("{:032x}", u128::from_be_bytes(nonce)),
                            folder,
                            file_name: call.file_name.as_str().to_owned(),
                            bytes,
                            sha256: format!("{:x}", Sha256::digest(&prepared.bytes)),
                            parts: prepared.parts,
                            written_bars: prepared.written_bars,
                            performed_bars: prepared.performed_bars,
                            issues: prepared.issues,
                        };
                        decision.review_seal = Some(review_seal(&review));
                        self.score_exports.pending = Some(Pending {
                            operation: call.operation,
                            scope,
                            destination: binding,
                            review: review.clone(),
                            bytes: prepared.bytes.into_boxed_slice(),
                        });
                        Outcome::Ready { review }
                    } else {
                        Outcome::Failed {
                            message: "The export review could not be prepared. Start a new review to try again.",
                        }
                    }
                }
            }
        };
        if !matches!(outcome, Outcome::Ready { .. }) {
            decision.terminal = Some(outcome.clone());
        }
        self.score_exports
            .operations
            .insert(call.operation, decision);
        Ok(outcome)
    }

    fn pending_export(&mut self, call: &CheckedCall) -> Result<Outcome, CallError> {
        let pending = self
            .score_exports
            .pending
            .as_ref()
            .expect("pending export decision");
        debug_assert_eq!(pending.operation, call.operation);
        if let Action::Write(review) = &call.action
            && *review != pending.review
        {
            return Err(conflicting_export());
        }
        if matches!(call.action, Action::Cancel) {
            return Ok(self.end_export(Outcome::Cancelled));
        }
        if self.export_scope(&call.identity.session).as_ref().ok() != Some(&pending.scope) {
            return Ok(self.end_export(Outcome::stale()));
        }
        let Some(destination) = self.score_exports.destination.as_ref() else {
            return Ok(self.end_export(Outcome::stale()));
        };
        let library = self
            .library
            .as_ref()
            .map(|library| library.configured_root());
        if !matches!(call.action, Action::Write(_)) {
            return Ok(match destination.review(library) {
                Ok(binding) if binding == pending.destination => Outcome::Ready {
                    review: pending.review.clone(),
                },
                _ => self.end_export(Outcome::stale()),
            });
        }

        // This command already owns the dispatcher's Host lock. Admission is
        // the last cancellable point, and the outcome is recorded before it returns.
        let pending = self
            .score_exports
            .pending
            .take()
            .expect("admitted export review");
        let attempt = format!("{}{}", call.identity.operation, pending.review.ticket);
        let outcome = match destination.publish(
            &pending.destination,
            library,
            &call.file_name,
            &attempt,
            &pending.bytes,
        ) {
            Ok(()) => Outcome::Written {
                review: pending.review,
            },
            Err(error) => Outcome::storage(error),
        };
        self.score_exports.finish(call.operation, outcome.clone());
        Ok(outcome)
    }

    fn end_export(&mut self, outcome: Outcome) -> Outcome {
        let pending = self
            .score_exports
            .pending
            .take()
            .expect("pending export decision");
        self.score_exports
            .finish(pending.operation, outcome.clone());
        outcome
    }
}

fn review_seal(review: &Review) -> [u8; 32] {
    Sha256::digest(serde_json::to_vec(review).expect("serializable export review")).into()
}
