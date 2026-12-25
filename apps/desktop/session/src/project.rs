//! Trusted local project library and the writer owned by the active session.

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
    Effect, Error, RecoveryOffer, Request as StorageRequest, SaveStart, VersionId, Writer,
};
use serde::{Deserialize, Serialize};

use crate::{
    CallError, Host, Names, Page, ScoreChoice, Session, Wish, import_session::import_page,
    operation, scores,
};

const MAX_SLOTS: usize = 1024;
// Display the byte bound enforced by project-io's snapshot codec.
pub(crate) const SNAPSHOT_LIMIT: &str = "8 MiB";
static NEXT_OFFER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Deserialize)]
pub struct ProjectCall {
    session: String,
    revision: String,
    #[serde(flatten)]
    action: ProjectAction,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum ProjectAction {
    List,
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
    },
    LeaveUncertain,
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
    Saved {
        project: ProjectStatus,
        version: String,
    },
    Opened {
        id: Option<String>,
        page: Box<Page>,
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
        match self {
            Self::Scratch(service) => Ok(Some(
                service
                    .as_mut()
                    .as_mut()
                    .expect("scratch service")
                    .submit(request)?,
            )),
            Self::Managed(project) => project.writer.submit_editor(request),
        }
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

    fn write_error(&mut self, error: Error) -> CallError {
        // Custody checks can fail at the filesystem lookup before they can
        // report Drift, including when the slot or its lock was moved away.
        self.uncertain |= matches!(
            error,
            Error::Drift
                | Error::Uncertain(_)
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
    Close {
        revision: Revision,
        discard: bool,
    },
    DiscardRecovery,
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
        self.library = Some(Library {
            root,
            create: false,
        });
        self
    }

    /// The native shell supplies its app data directory's projects location.
    pub fn with_native_library(mut self, root: PathBuf) -> Self {
        self.library = Some(Library { root, create: true });
        self
    }

    /// Whether a native window close requires an explicit page decision.
    pub fn needs_close_decision(&self) -> bool {
        self.session
            .as_ref()
            .and_then(|session| session.editor.managed())
            .is_some_and(|project| !project.is_uncertain() && project.writer.is_dirty())
    }

    /// Performs a library action bound to the exact active page.
    pub fn project(&mut self, call: ProjectCall) -> Result<ProjectResult, CallError> {
        self.live_revision(&call.session, &call.revision)?;
        self.imports.expire_idle();
        match call.action {
            ProjectAction::List => {
                let ids = library(&self.library)?
                    .slots()?
                    .into_iter()
                    .map(|id| id.to_string())
                    .collect();
                Ok(ProjectResult::List { ids })
            }
            ProjectAction::Save { operation: text } => self
                .session
                .as_mut()
                .expect("validated session")
                .save(&self.library, operation(&text)?),
            ProjectAction::Open { id } => self.open_slot(id),
            ProjectAction::Recover { id, token } => {
                self.can_replace()?;
                let (number, name) = self.next_session()?;
                let mut pending = self.take_offer(&id, &token)?;
                let snapshot = pending
                    .writer
                    .recovery_snapshot(&pending.offer)
                    .map_err(project_error)?;
                let wish = Wish::read(snapshot, &Names::new(name.clone()), &import_page())?;
                pending
                    .writer
                    .accept_recovery(&pending.offer)
                    .map_err(project_error)?;
                Ok(self.enter_project(id, pending.writer, number, name, &wish))
            }
            ProjectAction::Dismiss { id, token } => {
                self.take_offer(&id, &token)?;
                Ok(ProjectResult::Cancelled)
            }
            ProjectAction::DiscardRecovery {
                id,
                token,
                operation: text,
            } => self.discard_recovery(id, token, operation(&text)?),
            ProjectAction::CloseProject {
                operation: text,
                discard,
            } => self.close_project(operation(&text)?, discard),
            ProjectAction::LeaveUncertain => {
                let uncertain = self
                    .session
                    .as_ref()
                    .and_then(|session| session.editor.managed())
                    .is_some_and(Managed::is_uncertain);
                if !uncertain {
                    return Err(CallError::new(
                        "projectAvailable",
                        "Use Close for this project.",
                    ));
                }
                let (number, session, page) = self.blank_scratch()?;
                self.activate(number, session);
                Ok(ProjectResult::Opened {
                    id: None,
                    page: Box::new(page),
                })
            }
        }
    }

    pub(crate) fn can_replace(&self) -> Result<(), CallError> {
        if let Some(session) = &self.session {
            session.editor.ensure_available()?;
            if self.needs_close_decision() {
                return Err(dirty());
            }
        }
        Ok(())
    }

    fn blank_scratch(&self) -> Result<(u64, Session, Page), CallError> {
        let (number, name) = self.next_session()?;
        let mut session = Session::open(scores::project(ScoreChoice::Guitar)?, number, name)?;
        let wish = session.wish(&import_page())?;
        let page = session.page(&wish);
        Ok((number, session, page))
    }

    fn open_slot(&mut self, id: String) -> Result<ProjectResult, CallError> {
        self.can_replace()?;
        if self
            .session
            .as_ref()
            .and_then(|session| session.editor.managed())
            .is_some_and(|project| project.id == id)
        {
            return Err(CallError::new(
                "projectAlreadyOpen",
                "This project is already open. Close it before reopening.",
            ));
        }
        let path = library(&self.library)?.slot(&id)?;
        let (number, name) = self.next_session()?;
        self.recovery = None;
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
            let current = self.session.as_ref().expect("validated session");
            let has_saved = writer.current_version().is_some();
            self.recovery = Some(PendingRecovery {
                id: id.clone(),
                token: token.clone(),
                session: current.names.session.clone(),
                revision: current.revision(),
                writer,
                offer,
            });
            return Ok(ProjectResult::Recovery {
                id,
                token,
                has_saved,
            });
        }
        self.enter_saved(id, writer, number, name)
    }

    fn take_offer(&mut self, id: &str, token: &str) -> Result<PendingRecovery, CallError> {
        let current = self.session.as_ref().expect("validated session");
        let matches = self.recovery.as_ref().is_some_and(|pending| {
            pending.id == id
                && pending.token == token
                && pending.session == current.names.session
                && pending.revision == current.revision()
        });
        if !matches {
            return Err(CallError::new(
                "staleRecovery",
                "The recovery offer has changed. Open the project again.",
            ));
        }
        Ok(self.recovery.take().expect("matched offer"))
    }

    fn enter_project(
        &mut self,
        id: String,
        writer: Writer,
        number: u64,
        name: String,
        wish: &Wish,
    ) -> ProjectResult {
        let mut session = Session::new(Managed::document(id.clone(), writer), name);
        let page = session.page(wish);
        self.activate(number, session);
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
        id: String,
        token: String,
        operation: OperationId,
    ) -> Result<ProjectResult, CallError> {
        self.can_replace()?;
        let (number, name) = self.next_session()?;
        let current = self.session.as_ref().expect("validated session");
        if current.accepted_edit_operation(operation)
            || current.project_operations.contains_key(&operation)
        {
            return Err(conflicting_operation());
        }
        let mut pending = self.take_offer(&id, &token)?;
        let current = self.session.as_mut().expect("validated session");
        current
            .project_operations
            .insert(operation, ProjectOperation::DiscardRecovery);
        let has_saved = pending.writer.current_version().is_some();
        let request = pending
            .writer
            .discard_request(operation)
            .map_err(project_error)?;
        pending
            .writer
            .discard_recovery(&pending.offer, &request)
            .map_err(project_error)?;
        drop(pending);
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

    fn close_project(
        &mut self,
        operation: OperationId,
        discard: bool,
    ) -> Result<ProjectResult, CallError> {
        let (number, blank, page) = self.blank_scratch()?;
        let session = self.session.as_mut().expect("validated session");
        session.editor.ensure_available()?;
        let revision = session.revision();
        if session.accepted_edit_operation(operation) {
            return Err(conflicting_operation());
        }
        let managed = session.editor.managed_mut().ok_or_else(|| {
            CallError::new(
                "scratchProject",
                "Save this scratch score to create a project.",
            )
        })?;
        if !discard && managed.writer.is_dirty() {
            return Err(dirty());
        }
        match session.project_operations.entry(operation) {
            Entry::Occupied(entry)
                if matches!(entry.get(),
                    ProjectOperation::Close { revision: at, discard: was } if *at == revision && *was == discard
                ) => {}
            Entry::Occupied(_) => return Err(conflicting_operation()),
            Entry::Vacant(entry) => {
                entry.insert(ProjectOperation::Close { revision, discard });
            }
        }
        let result = if discard {
            managed
                .writer
                .discard_request(operation)
                .and_then(|request| managed.writer.discard_and_close(&request))
                .map(|_| ())
        } else {
            managed.writer.close_clean()
        };
        result.map_err(|error| managed.write_error(error))?;
        self.activate(number, blank);
        Ok(ProjectResult::Opened {
            id: None,
            page: Box::new(page),
        })
    }
}

impl Session {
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
            let managed = adopt(library(lib)?, service).inspect_err(|error| {
                *attempt = Some(Err(error.clone()));
            })?;
            self.editor = managed;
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
            Some(version) => version,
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
        let version = version
            .to_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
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
    let (id, path) = library
        .allocate()
        .map_err(|error| creation_failed(error.message))?;
    let writer = Writer::adopt(path, service).map_err(|error| {
        let detail = match error {
            Error::Limit("record bytes") => format!(
                "This score exceeds the {SNAPSHOT_LIMIT} local project snapshot limit. Reduce the score before saving again."
            ),
            _ => error.to_string(),
        };
        creation_failed(detail)
    })?;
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
