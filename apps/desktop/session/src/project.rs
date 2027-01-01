//! Trusted local project library and a writer for each open managed project.

mod history;
mod restore;

use std::{
    collections::hash_map::Entry,
    fmt, fs, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use librecompose_project_core::{
    CommandService, InstrumentAssignment, OperationId, Project, Receipt, Request, Revision,
    SessionId,
};
use librecompose_project_io::{
    EditorReplay, Effect, Error, RecoveryOffer, Request as StorageRequest, SaveStart, VersionId,
    Writer,
};
use serde::{Deserialize, Serialize};

use crate::{
    CallError, Host, Names, Page, ScoreChoice, Session, Wish, check_revision,
    documents::DocumentMode, import_session::import_page, operation, revision, scores,
};

const MAX_SLOTS: usize = 1024;
// Display the byte bound enforced by project-io's snapshot codec.
pub(crate) const SNAPSHOT_LIMIT: &str = "8 MiB";
static NEXT_OFFER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub struct ProjectCall(ProjectCommand);

// Restore requires a closed record while existing project actions keep their decoder.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ProjectCommand {
    Restore(#[serde(deserialize_with = "crate::protocol::object")] restore::RestoreCall),
    Existing(ExistingProjectCall),
}

#[derive(Debug, Deserialize)]
struct ExistingProjectCall {
    session: String,
    revision: String,
    #[serde(flatten)]
    action: ProjectAction,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum ProjectAction {
    List,
    ListVersions {
        cursor: Option<String>,
        head: Option<String>,
    },
    CompareVersions {
        head: Option<String>,
        before: Option<String>,
        after: Option<String>,
    },
    Save {
        operation: String,
    },
    Open {
        id: String,
    },
    Recover {
        id: String,
        token: String,
    },
    Dismiss {
        id: String,
        token: String,
    },
    DiscardRecovery {
        id: String,
        token: String,
        operation: String,
    },
    CloseProject {
        operation: String,
        discard: bool,
        #[serde(default)]
        quit: bool,
    },
    LeaveUncertain {
        operation: Option<String>,
        #[serde(default)]
        quit: bool,
    },
}

impl ProjectCall {
    /// Whether this action asks the native shell to finish closing the window.
    pub fn requests_quit(&self) -> bool {
        matches!(
            self.0,
            ProjectCommand::Existing(ExistingProjectCall {
                action: ProjectAction::CloseProject { quit: true, .. }
                    | ProjectAction::LeaveUncertain { quit: true, .. },
                ..
            })
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProjectStatus {
    pub id: String,
    pub dirty: bool,
}

#[derive(Debug, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ProjectResult {
    List {
        ids: Vec<String>,
    },
    Versions(history::VersionList),
    VersionComparison(history::VersionComparison),
    Saved {
        project: ProjectStatus,
        version: String,
    },
    Opened {
        id: Option<String>,
        page: Box<Page>,
    },
    Existing {
        id: String,
        session: String,
    },
    Restored {
        session: String,
        id: String,
        source: String,
        head: String,
        reply: crate::Reply,
        page: Box<Page>,
    },
    Closed {
        session: String,
    },
    Recovery {
        id: String,
        token: String,
        has_saved: bool,
    },
    Cancelled,
}

#[derive(Debug)]
pub(crate) enum Document {
    Scratch(Box<Option<CommandService>>),
    Managed(Box<Managed>),
}

impl Document {
    pub(crate) fn snapshot(&self) -> &Project {
        match self {
            Self::Scratch(service) => service
                .as_ref()
                .as_ref()
                .expect("scratch service")
                .snapshot(),
            Self::Managed(project) => project.writer.current().expect("attached score"),
        }
    }

    pub(crate) fn history(&self) -> (usize, usize) {
        match self {
            Self::Scratch(service) => {
                let service = service.as_ref().as_ref().expect("scratch service");
                (service.undo_stack().len(), service.redo_stack().len())
            }
            Self::Managed(project) => project.writer.history(),
        }
    }

    pub(crate) fn undo_history_truncated(&self) -> bool {
        match self {
            Self::Scratch(service) => service
                .as_ref()
                .as_ref()
                .expect("scratch service")
                .undo_history_truncated(),
            Self::Managed(project) => project.writer.undo_history_truncated(),
        }
    }

    pub(crate) fn history_points(
        &self,
        transaction: librecompose_project_core::TransactionId,
    ) -> &[librecompose_project_core::HistoryPoint] {
        match self {
            Self::Scratch(service) => service
                .as_ref()
                .as_ref()
                .expect("scratch service")
                .history_points(transaction),
            Self::Managed(project) => project.writer.history_points(transaction),
        }
    }

    pub(crate) fn session(&self) -> SessionId {
        match self {
            Self::Scratch(service) => service
                .as_ref()
                .as_ref()
                .expect("scratch service")
                .session(),
            Self::Managed(project) => project.writer.session(),
        }
    }

    pub(crate) fn submit(&mut self, request: Request) -> Result<Option<Receipt>, Error> {
        self.submit_with_replay(request)
            .map(|fresh| fresh.map(|accepted| accepted.receipt))
    }

    pub(crate) fn submit_with_replay(
        &mut self,
        request: Request,
    ) -> Result<Option<EditAcceptance>, Error> {
        match self {
            Self::Scratch(service) => Ok(Some(EditAcceptance::scratch(
                service
                    .as_mut()
                    .as_mut()
                    .expect("scratch service")
                    .submit(request)?,
            ))),
            Self::Managed(project) => {
                project
                    .writer
                    .submit_editor_with_replay(request)
                    .map(|fresh| {
                        fresh.map(|(receipt, proof)| EditAcceptance {
                            receipt,
                            durable: Some(proof),
                        })
                    })
            }
        }
    }

    pub(crate) fn confirm_editor_replay(
        &mut self,
        accepted: &EditAcceptance,
    ) -> Result<(), CallError> {
        let Some(proof) = accepted.durable else {
            return Ok(());
        };
        let project = self.managed_mut().ok_or_else(uncertain)?;
        project.require_confirmed_receipt(project.writer.confirm_editor_replay(proof).is_ok())
    }

    pub(crate) fn clipboard_operation_used(
        &mut self,
        operation: OperationId,
    ) -> Result<bool, CallError> {
        let Some(project) = self.managed_mut() else {
            return Ok(false);
        };
        // A lookup is read-only. Either an exact Undo receipt or a conflict
        // means this identity already belongs to a durable operation.
        let probe = project
            .writer
            .request(operation, librecompose_project_io::Intent::Undo);
        match project.writer.lookup(&probe) {
            Ok(found) => Ok(found.is_some()),
            Err(Error::OperationConflict) => Ok(true),
            Err(error) => Err(project.write_error(error)),
        }
    }

    pub(crate) fn managed(&self) -> Option<&Managed> {
        match self {
            Self::Scratch(_) => None,
            Self::Managed(project) => Some(project),
        }
    }

    fn managed_mut(&mut self) -> Option<&mut Managed> {
        match self {
            Self::Scratch(_) => None,
            Self::Managed(project) => Some(project),
        }
    }

    pub(crate) fn ensure_available(&self) -> Result<(), CallError> {
        if self.managed().is_some_and(Managed::is_uncertain) {
            return Err(uncertain());
        }
        Ok(())
    }

    pub(crate) fn write_error(&mut self, error: Error) -> CallError {
        match self.managed_mut() {
            Some(project) => project.write_error(error),
            None => project_error(error),
        }
    }
}

#[derive(Debug)]
pub(crate) struct EditAcceptance {
    pub(crate) receipt: Receipt,
    durable: Option<EditorReplay>,
}

impl EditAcceptance {
    pub(crate) fn scratch(receipt: Receipt) -> Self {
        Self {
            receipt,
            durable: None,
        }
    }
}

pub(crate) struct Managed {
    id: String,
    writer: Writer,
    uncertain: bool,
}

impl fmt::Debug for Managed {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Managed")
            .field("id", &self.id)
            .field("uncertain", &self.is_uncertain())
            .finish_non_exhaustive()
    }
}

impl Managed {
    fn document(id: String, writer: Writer) -> Document {
        Document::Managed(Box::new(Self {
            id,
            writer,
            uncertain: false,
        }))
    }

    pub(crate) fn status(&self) -> ProjectStatus {
        ProjectStatus {
            id: self.id.clone(),
            dirty: self.writer.is_dirty(),
        }
    }

    fn is_uncertain(&self) -> bool {
        self.uncertain || self.writer.is_fenced()
    }

    fn require_confirmed_receipt(&mut self, confirmed: bool) -> Result<(), CallError> {
        if confirmed {
            return Ok(());
        }
        self.uncertain = true;
        Err(uncertain())
    }

    fn write_error(&mut self, error: Error) -> CallError {
        // Custody checks can fail at the filesystem lookup before they can
        // report Drift, including when the slot or its lock was moved away.
        self.uncertain |= matches!(
            error,
            Error::Drift
                | Error::Uncertain(_)
                | Error::UnconfirmedState(_)
                | Error::Fenced
                | Error::Io(_)
                | Error::Invalid("project file must be a regular, singly linked, owned file")
        );
        if self.is_uncertain() {
            uncertain()
        } else {
            project_error(error)
        }
    }
}

pub(crate) struct PendingRecovery {
    id: String,
    token: String,
    session: String,
    revision: Revision,
    writer: Writer,
    offer: RecoveryOffer,
}

impl PendingRecovery {
    fn result(&self) -> ProjectResult {
        ProjectResult::Recovery {
            id: self.id.clone(),
            token: self.token.clone(),
            has_saved: self.writer.current_version().is_some(),
        }
    }
}

impl fmt::Debug for PendingRecovery {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("PendingRecovery")
            .field("id", &self.id)
            .field("session", &self.session)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(crate) enum ProjectOperation {
    Save {
        revision: Revision,
        attempt: Option<Result<SaveAttempt, CallError>>,
    },
    Restore(Box<restore::AcceptedRestore>),
    Approval(crate::proposal::AcceptedApproval),
    Close(CheckedClose),
    DiscardRecovery,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CloseKind {
    Close { discard: bool },
    LeaveUncertain,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CheckedClose {
    revision: Revision,
    operation: Option<OperationId>,
    kind: CloseKind,
    quit: bool,
}

/// The close identity stays owned by the originating tab after retirement.
#[derive(Debug)]
pub(crate) struct CloseBinding {
    session: String,
    request: CheckedClose,
    outcome: Result<(), CallError>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RecoveryChoice {
    Recover,
    Dismiss,
    Discard(OperationId),
}

#[derive(Debug, Eq, PartialEq)]
struct RecoveryDecision {
    id: String,
    session: String,
    revision: Revision,
    choice: RecoveryChoice,
}

/// The target name or terminal error is sufficient for a recovery retry.
#[derive(Debug)]
pub(crate) struct RecoveryReceipt {
    decision: RecoveryDecision,
    result: Result<Option<String>, CallError>,
}

#[derive(Debug)]
pub(crate) struct SaveAttempt {
    request: StorageRequest,
    version: Option<VersionId>,
}

#[derive(Debug)]
pub(crate) struct Library {
    root: PathBuf,
    create: bool,
}

impl Host {
    /// Opt in to an existing private absolute directory in development.
    pub fn with_preview_library(mut self, root: PathBuf) -> Self {
        self.score_exports.retire_pending();
        self.library = Some(Library {
            root,
            create: false,
        });
        self
    }

    /// The native shell supplies its app data directory's projects location.
    pub fn with_native_library(mut self, root: PathBuf) -> Self {
        self.score_exports.retire_pending();
        self.library = Some(Library { root, create: true });
        self
    }

    /// Whether a native window close requires an explicit page decision.
    pub fn needs_close_decision(&self) -> bool {
        self.has_live_tabs()
            || self
                .legacy_session()
                .and_then(|session| session.editor.managed())
                .is_some_and(|project| !project.is_uncertain() && project.writer.is_dirty())
    }

    /// Performs a library action bound to the addressed score and revision.
    pub fn project(&mut self, call: ProjectCall) -> Result<ProjectResult, CallError> {
        let ExistingProjectCall {
            session: name,
            revision: expected,
            action,
        } = match call.0 {
            ProjectCommand::Restore(call) => return self.restore_version(call),
            ProjectCommand::Existing(call) => call,
        };
        let tabbed = self.document_mode() == DocumentMode::Tabs;
        // Exact terminal receipts remain available after the requester advances
        // or closes. Their handlers check the revision for every new action.
        let reads_history = matches!(
            action,
            ProjectAction::ListVersions { .. } | ProjectAction::CompareVersions { .. }
        );
        if !reads_history
            && (!tabbed
                || matches!(
                    action,
                    ProjectAction::List | ProjectAction::Save { .. } | ProjectAction::Open { .. }
                ))
        {
            self.live_revision(&name, &expected)?;
            self.imports.expire_idle();
        }
        match action {
            ProjectAction::ListVersions { cursor, head } => {
                self.list_versions(name, expected, cursor.as_deref(), head.as_deref())
            }
            ProjectAction::CompareVersions {
                head,
                before,
                after,
            } => self.compare_versions(
                name,
                expected,
                head.as_deref(),
                before.as_deref(),
                after.as_deref(),
            ),
            ProjectAction::List => {
                let ids = library(&self.library)?
                    .slots()?
                    .into_iter()
                    .map(|id| id.to_string())
                    .collect();
                Ok(ProjectResult::List { ids })
            }
            ProjectAction::Save { operation: text } => {
                let operation = operation(&text)?;
                let session = self.sessions.get_mut(&name).expect("validated session");
                // An existing Save owns its retries. Session::save still
                // checks that this request matches its original revision.
                if self.close_bindings.contains_key(&operation)
                    && !session.has_save_operation(operation)
                {
                    return Err(conflicting_operation());
                }
                let result = session.save(&self.library, operation);
                self.invalidate_changed_export_scope(&name);
                result
            }
            ProjectAction::Open { id } => self.open_slot(&name, id),
            ProjectAction::Recover { id, token } => {
                self.decide_recovery(name, &expected, id, token, RecoveryChoice::Recover)
            }
            ProjectAction::Dismiss { id, token } => {
                self.decide_recovery(name, &expected, id, token, RecoveryChoice::Dismiss)
            }
            ProjectAction::DiscardRecovery {
                id,
                token,
                operation: text,
            } => self.decide_recovery(
                name,
                &expected,
                id,
                token,
                RecoveryChoice::Discard(operation(&text)?),
            ),
            ProjectAction::CloseProject {
                operation: text,
                discard,
                quit,
            } => {
                let operation = operation(&text)?;
                if tabbed {
                    self.close_tab(
                        name,
                        CheckedClose {
                            revision: revision(&expected)?,
                            operation: Some(operation),
                            kind: CloseKind::Close { discard },
                            quit,
                        },
                    )
                } else {
                    self.close_legacy(&name, operation, discard)
                }
            }
            ProjectAction::LeaveUncertain {
                operation: text,
                quit,
            } => {
                if tabbed {
                    return self.close_tab(
                        name,
                        CheckedClose {
                            revision: revision(&expected)?,
                            operation: text.as_deref().map(operation).transpose()?,
                            kind: CloseKind::LeaveUncertain,
                            quit,
                        },
                    );
                }
                self.session(&name)?.require_uncertain()?;
                let (number, session, page) = self.blank_scratch()?;
                self.install_session(number, session);
                Ok(ProjectResult::Opened {
                    id: None,
                    page: Box::new(page),
                })
            }
        }
    }

    pub(crate) fn invalidate_choices(&mut self, name: &str) {
        self.score_exports.retire_for(name);
        self.imports.invalidate_session(name);
        if self.has_recovery_for(name) {
            self.recovery = None;
        }
    }

    pub(crate) fn has_recovery_for(&self, name: &str) -> bool {
        self.recovery
            .as_ref()
            .is_some_and(|pending| pending.session == name)
    }

    pub(crate) fn can_replace(&self) -> Result<(), CallError> {
        if let Some(session) = self.legacy_session() {
            session.editor.ensure_available()?;
            if self.needs_close_decision() {
                return Err(dirty());
            }
        }
        Ok(())
    }

    fn blank_scratch(&self) -> Result<(u64, Session, Page), CallError> {
        let (number, name) = self.next_session()?;
        let mut session = Session::open(
            scores::project(ScoreChoice::Guitar)?,
            number,
            name,
            DocumentMode::Legacy,
        )?;
        let wish = session.wish(&import_page())?;
        let page = session.page(&wish);
        Ok((number, session, page))
    }

    fn open_slot(&mut self, owner: &str, id: String) -> Result<ProjectResult, CallError> {
        self.can_replace()?;
        let tabbed = self.document_mode() == DocumentMode::Tabs;
        if let Some(session) = self.sessions.values().find(|session| {
            session
                .editor
                .managed()
                .is_some_and(|project| project.id == id)
        }) {
            if tabbed {
                return Ok(ProjectResult::Existing {
                    id,
                    session: session.names.session.clone(),
                });
            }
            return Err(CallError::new(
                "projectAlreadyOpen",
                "This project is already open. Close it before reopening.",
            ));
        }
        // Writer::open publishes a generation, so even a competing open
        // that would discover recoverable work must stop before storage.
        if tabbed && let Some(pending) = self.recovery.as_ref() {
            return if pending.id == id && pending.session == owner {
                Ok(pending.result())
            } else {
                Err(recovery_pending())
            };
        }
        let path = library(&self.library)?.slot(&id)?;
        let (number, name) = self.next_session()?;
        if !tabbed {
            self.recovery = None;
        }
        let writer = Writer::open(&path).map_err(project_error)?;
        if let Some(offer) = writer.recovery_offer() {
            let serial = NEXT_OFFER
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                    value.checked_add(1)
                })
                .map_err(|_| {
                    CallError::new("badRecovery", "No more recovery identities remain.")
                })?;
            let token = match &self.preview_namespace {
                Some(namespace) => format!("{namespace}-r{serial}"),
                None => format!("r{}-{serial}", std::process::id()),
            };
            let current = &self.sessions[owner];
            let pending = PendingRecovery {
                id,
                token,
                session: owner.to_owned(),
                revision: current.revision(),
                writer,
                offer,
            };
            let result = pending.result();
            self.score_exports.retire_for(owner);
            self.recovery = Some(pending);
            return Ok(result);
        }
        self.enter_saved(id, writer, number, name)
    }

    fn take_offer(
        &mut self,
        decision: &RecoveryDecision,
        token: &str,
    ) -> Result<PendingRecovery, CallError> {
        let matches = self.recovery.as_ref().is_some_and(|pending| {
            pending.id == decision.id
                && pending.token == token
                && pending.session == decision.session
                && pending.revision == decision.revision
        });
        if !matches {
            return Err(stale_recovery());
        }
        Ok(self.recovery.take().expect("matched offer"))
    }

    fn decide_recovery(
        &mut self,
        session: String,
        expected: &str,
        id: String,
        token: String,
        choice: RecoveryChoice,
    ) -> Result<ProjectResult, CallError> {
        let tabbed = self.document_mode() == DocumentMode::Tabs;
        let decision = RecoveryDecision {
            id,
            session,
            revision: revision(expected)?,
            choice,
        };
        if let Some(receipt) = self.recovery_receipts.get(&token) {
            if receipt.decision != decision {
                return Err(stale_recovery());
            }
            return match receipt.result.clone()? {
                Some(name) => {
                    // This exact receipt proves that recovery finished, even after its tab closed.
                    if !self.sessions.contains_key(&name) {
                        return Err(CallError::new(
                            "recoveryTargetClosed",
                            "The recovered score has already closed.",
                        ));
                    }
                    let page = self.document_page(&name, &import_page())?;
                    Ok(ProjectResult::Opened {
                        id: Some(decision.id),
                        page: Box::new(page),
                    })
                }
                None => Ok(ProjectResult::Cancelled),
            };
        }

        self.live_revision(&decision.session, expected)?;
        self.imports.expire_idle();
        if choice != RecoveryChoice::Dismiss {
            self.can_replace()?;
        }
        let next = (choice != RecoveryChoice::Dismiss)
            .then(|| self.next_session())
            .transpose()?;
        if let RecoveryChoice::Discard(operation) = choice {
            let current = &self.sessions[&decision.session];
            if self.close_bindings.contains_key(&operation)
                || current.accepted_edit_operation(operation)
                || current.project_operations.contains_key(&operation)
            {
                return Err(conflicting_operation());
            }
        }
        let pending = self.take_offer(&decision, &token)?;
        let result = match choice {
            RecoveryChoice::Recover => {
                let (number, name) = next.expect("recovery opens a document");
                self.recover(pending, number, name)
            }
            RecoveryChoice::Dismiss => Ok(ProjectResult::Cancelled),
            RecoveryChoice::Discard(operation) => {
                self.session(&decision.session)?
                    .project_operations
                    .insert(operation, ProjectOperation::DiscardRecovery);
                let (number, name) = next.expect("discard can open a saved document");
                self.discard_recovery(pending, operation, number, name)
            }
        };
        if tabbed {
            let outcome = match &result {
                Ok(ProjectResult::Opened { page, .. }) => Ok(Some(page.score.session.clone())),
                Ok(ProjectResult::Cancelled) => Ok(None),
                Err(error) => Err(error.clone()),
                _ => unreachable!("recovery decision result"),
            };
            self.recovery_receipts.insert(
                token,
                RecoveryReceipt {
                    decision,
                    result: outcome,
                },
            );
        }
        result
    }

    fn recover(
        &mut self,
        mut pending: PendingRecovery,
        number: u64,
        name: String,
    ) -> Result<ProjectResult, CallError> {
        let snapshot = pending
            .writer
            .recovery_snapshot(&pending.offer)
            .map_err(project_error)?;
        let wish = Wish::read(snapshot, &Names::new(name.clone()), &import_page())?;
        pending
            .writer
            .accept_recovery(&pending.offer)
            .map_err(project_error)?;
        Ok(self.enter_project(pending.id, pending.writer, number, name, &wish))
    }

    fn enter_project(
        &mut self,
        id: String,
        writer: Writer,
        number: u64,
        name: String,
        wish: &Wish,
    ) -> ProjectResult {
        let mut session = Session::new(
            Managed::document(id.clone(), writer),
            name,
            self.document_mode(),
        );
        let page = session.page(wish);
        self.install_session(number, session);
        ProjectResult::Opened {
            id: Some(id),
            page: Box::new(page),
        }
    }

    fn enter_saved(
        &mut self,
        id: String,
        writer: Writer,
        number: u64,
        name: String,
    ) -> Result<ProjectResult, CallError> {
        if writer.recovery_offer().is_some() {
            return Err(CallError::new(
                "projectNeedsRecovery",
                "New recoverable work appeared. Open the project again.",
            ));
        }
        let snapshot = writer
            .current()
            .ok_or_else(|| project_error(Error::NoDocument))?;
        let wish = Wish::read(snapshot, &Names::new(name.clone()), &import_page())?;
        Ok(self.enter_project(id, writer, number, name, &wish))
    }

    fn discard_recovery(
        &mut self,
        mut pending: PendingRecovery,
        operation: OperationId,
        number: u64,
        name: String,
    ) -> Result<ProjectResult, CallError> {
        let has_saved = pending.writer.current_version().is_some();
        let request = pending
            .writer
            .discard_request(operation)
            .map_err(project_error)?;
        pending
            .writer
            .discard_recovery(&pending.offer, &request)
            .map_err(project_error)?;
        let id = pending.id;
        drop(pending.writer);
        if !has_saved {
            return Ok(ProjectResult::Cancelled);
        }
        library(&self.library)
            .and_then(|library| library.slot(&id))
            .and_then(|path| Writer::open(path).map_err(project_error))
            .and_then(|writer| self.enter_saved(id, writer, number, name))
            .map_err(|error| {
                CallError::new("recoveryDiscardedOpenFailed", format!(
                    "Recoverable work was discarded, but the saved project could not open. {} Open it again.", error.message))
            })
    }

    fn close_legacy(
        &mut self,
        name: &str,
        operation: OperationId,
        discard: bool,
    ) -> Result<ProjectResult, CallError> {
        let (number, blank, page) = self.blank_scratch()?;
        let session = self.session(name)?;
        session.close_document(CheckedClose {
            revision: session.revision(),
            operation: Some(operation),
            kind: CloseKind::Close { discard },
            quit: false,
        })?;
        self.install_session(number, blank);
        Ok(ProjectResult::Opened {
            id: None,
            page: Box::new(page),
        })
    }

    fn close_tab(&mut self, name: String, close: CheckedClose) -> Result<ProjectResult, CallError> {
        if let Some(binding) = close.operation.and_then(|id| self.close_bindings.get(&id)) {
            if binding.session != name || binding.request != close {
                return Err(conflicting_operation());
            }
            return binding
                .outcome
                .clone()
                .map(|()| ProjectResult::Closed { session: name });
        }
        if self.unkeyed_closes.get(&name) == Some(&close) {
            return Ok(ProjectResult::Closed { session: name });
        }

        let only_remaining = self.sessions.len() == 1;
        let belongs_to_project_write = close.operation.is_some_and(|operation| {
            self.sessions.values().any(|session| {
                session.has_save_operation(operation)
                    || session.has_restore_operation(operation)
                    || session.has_approval_operation(operation)
            })
        });
        let session = self.session(&name)?;
        check_revision(close.revision, session.revision())?;
        if close.quit && close.operation.is_none() {
            return Err(CallError::new(
                "badOperation",
                "Closing the window requires a close operation.",
            ));
        }
        let outcome = if belongs_to_project_write {
            Err(conflicting_operation())
        } else if close.quit && !only_remaining {
            session.bind_close(close)?;
            Err(documents_open())
        } else {
            session.close_document(close)
        };
        // Save can clear the dirty flag without changing the revision.
        // Replaying a checked request must still return its original refusal.
        if let Some(operation) = close.operation {
            self.close_bindings.insert(
                operation,
                CloseBinding {
                    session: name.clone(),
                    request: close,
                    outcome: outcome.clone(),
                },
            );
        }
        outcome?;
        self.retire(&name);
        if close.operation.is_none() {
            self.unkeyed_closes.insert(name.clone(), close);
        }
        Ok(ProjectResult::Closed { session: name })
    }
}

impl Session {
    fn require_uncertain(&self) -> Result<(), CallError> {
        if !self.editor.managed().is_some_and(Managed::is_uncertain) {
            return Err(CallError::new(
                "projectAvailable",
                "Use Close for this project.",
            ));
        }
        Ok(())
    }

    fn close_document(&mut self, close: CheckedClose) -> Result<(), CallError> {
        if close.kind == CloseKind::LeaveUncertain {
            self.require_uncertain()?;
            return self.bind_close(close);
        }
        let CloseKind::Close { discard } = close.kind else {
            unreachable!("leave handled above");
        };
        self.editor.ensure_available()?;
        if close.operation.is_some_and(|operation| {
            self.accepted_edit_operation(operation)
                || self.has_restore_operation(operation)
                || self.has_approval_operation(operation)
        }) {
            return Err(conflicting_operation());
        }
        match self.editor.managed() {
            Some(managed) if !discard && managed.writer.is_dirty() => return Err(dirty()),
            None if self.tab.is_none() => {
                return Err(CallError::new(
                    "scratchProject",
                    "Save this scratch score to create a project.",
                ));
            }
            None if !discard && self.scratch_dirty() => {
                return Err(CallError::new(
                    "projectDirty",
                    "Save or discard this scratch score before closing it.",
                ));
            }
            _ => {}
        }
        self.bind_close(close)?;
        if let Some(managed) = self.editor.managed_mut() {
            let result = if discard {
                managed
                    .writer
                    .discard_request(close.operation.expect("checked discard operation"))
                    .and_then(|request| managed.writer.discard_and_close(&request))
                    .map(|_| ())
            } else {
                managed.writer.close_clean()
            };
            result.map_err(|error| managed.write_error(error))?;
        } else if let Document::Scratch(service) = &mut self.editor
            && let Some(service) = service.as_mut().as_mut()
        {
            self.refrets.retire(service);
        }
        Ok(())
    }

    fn bind_close(&mut self, close: CheckedClose) -> Result<(), CallError> {
        let Some(operation) = close.operation else {
            return Ok(());
        };
        if self.accepted_edit_operation(operation) {
            return Err(conflicting_operation());
        }
        match self.project_operations.entry(operation) {
            Entry::Occupied(entry)
                if matches!(entry.get(),
                    ProjectOperation::Close(previous) if *previous == close
                ) =>
            {
                Ok(())
            }
            Entry::Occupied(_) => Err(conflicting_operation()),
            Entry::Vacant(entry) => {
                entry.insert(ProjectOperation::Close(close));
                Ok(())
            }
        }
    }

    fn has_save_operation(&self, operation: OperationId) -> bool {
        matches!(
            self.project_operations.get(&operation),
            Some(ProjectOperation::Save { .. })
        )
    }

    fn has_approval_operation(&self, operation: OperationId) -> bool {
        matches!(
            self.project_operations.get(&operation),
            Some(ProjectOperation::Approval(_))
        )
    }

    fn save(
        &mut self,
        lib: &Option<Library>,
        operation: OperationId,
    ) -> Result<ProjectResult, CallError> {
        self.editor.ensure_available()?;
        let revision = self.revision();
        if self.accepted_edit_operation(operation) {
            return Err(conflicting_operation());
        }
        let attempt =
            match self
                .project_operations
                .entry(operation)
                .or_insert(ProjectOperation::Save {
                    revision,
                    attempt: None,
                }) {
                ProjectOperation::Save {
                    revision: at,
                    attempt,
                } if *at == revision => attempt,
                _ => return Err(conflicting_operation()),
            };
        if let Some(Err(error)) = attempt {
            return Err(error.clone());
        }
        if let Document::Scratch(service) = &mut self.editor {
            let library = library(lib)?;
            self.refrets
                .retire(service.as_mut().as_mut().expect("scratch service"));
            let managed = adopt(library, service).inspect_err(|error| {
                *attempt = Some(Err(error.clone()));
            })?;
            self.editor = managed;
            if let Some(tab) = self.tab.as_mut() {
                tab.adopted();
            }
        }
        let project = self.editor.managed_mut().expect("adopted project");
        if attempt.is_none() {
            let request = project
                .writer
                .save_request(operation)
                .map_err(|error| project.write_error(error))?;
            *attempt = Some(Ok(SaveAttempt {
                request,
                version: None,
            }));
        }
        let Some(Ok(attempt)) = attempt else {
            unreachable!("captured Save request")
        };
        let version = match attempt.version {
            Some(version) => {
                let confirmed = matches!(
                    project.writer.lookup(&attempt.request),
                    Ok(Some(receipt)) if receipt.effect == Effect::Saved(version)
                );
                project.require_confirmed_receipt(confirmed)?;
                version
            }

            None => {
                let receipt = project
                    .writer
                    .begin_save(&attempt.request)
                    .and_then(|start| match start {
                        SaveStart::Captured(ticket) => project.writer.finish_save(&ticket),
                        SaveStart::AlreadySaved(receipt) => Ok(receipt),
                    })
                    .map_err(|error| project.write_error(error))?;
                let Effect::Saved(version) = receipt.effect else {
                    unreachable!("Save receipt")
                };
                attempt.version = Some(version);
                version
            }
        };
        let version = history::hex(version.to_bytes());
        Ok(ProjectResult::Saved {
            project: project.status(),
            version,
        })
    }
}

fn adopt(library: &Library, service: &mut Option<CommandService>) -> Result<Document, CallError> {
    let source = service.as_ref().expect("scratch service").snapshot();
    if !source.media().sources().is_empty() || !source.media().tracks().is_empty() {
        return Err(project_error(Error::Unsupported(
            "editor projects with media",
        )));
    }
    if source.score().is_some_and(|score| {
        score
            .parts()
            .iter()
            .any(|part| matches!(part.instrument(), InstrumentAssignment::Percussion(_)))
    }) {
        return Err(project_error(Error::Unsupported("percussion kits")));
    }
    let creation_failed = |message| {
        CallError::new(
            "projectCreationFailed",
            format!(
                "The project could not be created. Your scratch score remains editable. Any files created were kept for inspection. {message}"
            ),
        )
    };
    let adoption_failed = |error: Error| {
        let detail = match error {
            Error::Limit("record bytes") => format!(
                "This score exceeds the {SNAPSHOT_LIMIT} local project snapshot limit. Reduce the score before saving again."
            ),
            _ => error.to_string(),
        };
        creation_failed(detail)
    };
    let prepared = Writer::prepare_adoption(service).map_err(adoption_failed)?;
    let (id, path) = library
        .allocate()
        .map_err(|error| creation_failed(error.message))?;
    let writer = prepared.finish(path).map_err(adoption_failed)?;
    Ok(Managed::document(id, writer))
}

fn library(value: &Option<Library>) -> Result<&Library, CallError> {
    value.as_ref().ok_or_else(|| {
        CallError::new(
            "projectLibraryUnavailable",
            "No local project library was configured. The scratch score remains available.",
        )
    })
}

impl Library {
    pub(crate) fn configured_root(&self) -> &Path {
        &self.root
    }

    fn root(&self) -> io::Result<&Path> {
        if !self.root.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Use an absolute project library directory.",
            ));
        }
        if self.create
            && self
                .root
                .symlink_metadata()
                .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
        {
            let parent = self.root.parent().ok_or(io::ErrorKind::InvalidInput)?;
            fs::create_dir_all(parent)?;
            match private_directory(&self.root) {
                Ok(()) => fs::File::open(parent)?.sync_all()?,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                Err(error) => return Err(error),
            }
        }
        check_private_directory(&self.root)?;
        Ok(&self.root)
    }

    fn slots(&self) -> Result<Vec<NonZeroU64>, CallError> {
        let mut ids = self.scan()?.ids;
        ids.sort_unstable_by(|a, b| b.cmp(a));
        Ok(ids)
    }

    fn scan(&self) -> Result<Scan, CallError> {
        let mut scan = Scan::default();
        let root = self.root().map_err(library_error)?;
        for entry in fs::read_dir(root).map_err(library_error)? {
            if scan.count == MAX_SLOTS {
                return Err(library_full());
            }
            scan.count += 1;
            let entry = entry.map_err(library_error)?;
            if let Some(id) = entry.file_name().to_str().and_then(parse_slot) {
                scan.high = scan.high.max(id.get());
                if entry.file_type().map_err(library_error)?.is_dir() {
                    scan.ids.push(id);
                }
            }
        }
        Ok(scan)
    }

    fn slot(&self, id: &str) -> Result<PathBuf, CallError> {
        parse_slot(id).ok_or_else(|| {
            CallError::new("badProjectId", "Choose a project from the local library.")
        })?;
        let root = self.root().map_err(library_error)?;
        let path = root.join(id);
        check_private_directory(&path).map_err(|error| {
            CallError::new(
                "projectUnavailable",
                format!("Project {id} could not open. {error}"),
            )
        })?;
        Ok(path)
    }

    fn allocate(&self) -> Result<(String, PathBuf), CallError> {
        let root = self.root().map_err(library_error)?;
        for _ in 0..MAX_SLOTS {
            let scan = self.scan()?;
            if scan.count == MAX_SLOTS {
                return Err(library_full());
            }
            let id = scan
                .high
                .checked_add(1)
                .ok_or_else(library_full)?
                .to_string();
            let path = root.join(&id);
            match private_directory(&path) {
                Ok(()) => {
                    fs::File::open(root)
                        .and_then(|directory| directory.sync_all())
                        .map_err(library_error)?;
                    return Ok((id, path));
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(library_error(error)),
            }
        }
        Err(library_full())
    }
}

#[derive(Default)]
struct Scan {
    ids: Vec<NonZeroU64>,
    count: usize,
    high: u64,
}

fn private_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

fn check_private_directory(path: &Path) -> io::Result<()> {
    let metadata = path.symlink_metadata()?;
    if !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Choose a private directory.",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "The project directory must be private (mode 0700).",
            ));
        }
    }
    Ok(())
}

fn parse_slot(text: &str) -> Option<NonZeroU64> {
    text.parse::<NonZeroU64>()
        .ok()
        .filter(|id| id.to_string() == text)
}

fn library_full() -> CallError {
    CallError::new(
        "projectLibraryLimit",
        format!("The local library is limited to {MAX_SLOTS} entries."),
    )
}

fn library_error(error: io::Error) -> CallError {
    CallError::new(
        "projectLibraryUnavailable",
        format!("The local project library is unavailable. {error}"),
    )
}

fn project_error(error: Error) -> CallError {
    match error {
        Error::Busy => CallError::new(
            "projectBusy",
            "Another window or process holds this project. Close it there and try again.",
        ),
        Error::Unsaved => dirty(),
        Error::OperationConflict => conflicting_operation(),
        Error::IncompleteProject => CallError::new(
            "projectStorageFailed",
            "This project slot does not yet contain a readable Save or recovery record. Its files have been kept. If another window is saving this project, try again after it finishes.",
        ),
        Error::Unsupported(_) => CallError::new(
            "projectUnsupported",
            format!("This score cannot be saved as a local project. {error}"),
        ),
        Error::NoDocument => CallError::new(
            "projectUnavailable",
            "This project has no saved or recoverable work.",
        ),
        _ => CallError::new(
            "projectStorageFailed",
            format!("The project action could not be confirmed. {error}"),
        ),
    }
}

fn documents_open() -> CallError {
    CallError::new(
        "documentsOpen",
        "Close the other documents before closing this window.",
    )
}

fn stale_recovery() -> CallError {
    CallError::new(
        "staleRecovery",
        "The recovery offer has changed. Open the project again.",
    )
}

fn recovery_pending() -> CallError {
    CallError::new(
        "recoveryPending",
        "Finish the open recovery decision before starting another.",
    )
}

fn conflicting_operation() -> CallError {
    CallError::new(
        "operationConflict",
        "This operation number is already bound to another action.",
    )
}

fn dirty() -> CallError {
    CallError::new(
        "projectDirty",
        "Save or Close the current project before opening another score.",
    )
}

fn uncertain() -> CallError {
    CallError::new(
        "projectUncertain",
        "Storage can no longer confirm this project's state. Leave for recovery, then reopen the project to check the work on disk.",
    )
}
