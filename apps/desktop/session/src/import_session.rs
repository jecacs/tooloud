//! An import selection belongs to its issuing score session. Parsing and
//! construction run separately before the candidate can become a document.

use std::collections::{HashMap, HashSet};
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_project_core::{OperationId, Revision};
use serde::{Deserialize, Serialize};

use crate::import::{Association, Prepared, Report};
use crate::import_jobs::{MAX_SOURCE_BYTES, Running, SourceUpload, Worker};
use crate::{
    Base, CallError, Host, Page, PageRequest, Value, documents::DocumentMode, operation, revision,
};

const CHUNK_BYTES: usize = 64 * 1024;
const DISPLAY_NAME_BYTES: usize = 240;
const IDLE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

/// Begins an upload against the page the musician is currently editing.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportStartCall {
    pub session: String,
    pub revision: String,
    pub generation: String,
    pub name: String,
    pub size: usize,
}

/// One base64 chunk at the next expected byte offset in the issued upload.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportChunkCall {
    pub token: String,
    pub offset: usize,
    pub data: String,
}

/// Finishes, polls or cancels an admitted import.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportTokenCall {
    pub token: String,
}

/// Retires a file choice even if its start has yet to reach the host.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportSelectionCall {
    pub session: String,
    pub revision: String,
    pub generation: String,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum ImportCancelCall {
    Token(ImportTokenCall),
    Selection(ImportSelectionCall),
}

/// Explicitly approves the current reviewed score, once for this operation.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportAcceptCall {
    pub token: String,
    pub operation: String,
}

#[derive(Debug, Serialize)]
pub struct ImportStarted {
    pub token: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ImportStatus {
    Uploading,
    Parsing,
    Review { report: Report },
    Failed { message: String },
}

/// The original installation receipt with a page from the current revision of
/// that same session. After it closes the receipt remains with no page.
#[derive(Debug, Serialize)]
pub struct ImportAccepted {
    pub receipt: ImportReceipt,
    pub page: Option<Page>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ImportReceipt {
    pub token: String,
    pub operation: String,
    pub session: String,
}

#[derive(Debug)]
pub(crate) struct ImportedSource {
    report: Report,
    associations: Vec<Association>,
}

#[derive(Debug)]
struct Active {
    token: String,
    session: String,
    revision: Revision,
    generation: u64,
    touched: Instant,
    state: State,
}

#[derive(Debug)]
enum State {
    Uploading(Upload),
    Parsing(Running),
    Review(Box<Prepared>),
    Failed(CallError),
}

#[derive(Debug)]
struct Upload {
    source: SourceUpload,
    size: usize,
}

impl Upload {
    fn add(&mut self, offset: usize, data: &str) -> Result<(), CallError> {
        let chunk_error = || {
            CallError::new(
                "badImportChunk",
                "Send the next nonempty chunk of at most 64 KiB within the declared file size.",
            )
        };
        let received = self.source.bytes.len();
        if offset != received || data.is_empty() || data.len() > CHUNK_BYTES.div_ceil(3) * 4 {
            return Err(chunk_error());
        }
        let bytes = STANDARD.decode(data).map_err(|_| chunk_error())?;
        if bytes.is_empty() || bytes.len() > CHUNK_BYTES || bytes.len() > self.size - received {
            return Err(chunk_error());
        }
        self.source.bytes.extend(bytes);
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct Imports {
    active: Option<Active>,
    receipts: HashMap<OperationId, ImportReceipt>,
    accepted_tokens: HashSet<String>,
    worker: Worker,
}

impl Default for Imports {
    fn default() -> Self {
        Self {
            active: None,
            receipts: HashMap::new(),
            accepted_tokens: HashSet::new(),
            worker: Worker::new(),
        }
    }
}

impl Imports {
    pub(crate) fn invalidate(&mut self) {
        self.active = None;
    }

    pub(crate) fn invalidate_session(&mut self, session: &str) {
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.session == session)
        {
            self.invalidate();
        }
    }

    pub(crate) fn expire_idle(&mut self) {
        self.expire(Instant::now());
    }

    fn expire(&mut self, now: Instant) {
        if self
            .active
            .as_ref()
            .is_some_and(|active| now.saturating_duration_since(active.touched) >= IDLE_TIMEOUT)
        {
            self.invalidate();
        }
    }

    fn active(&mut self, token: &str, now: Instant) -> Result<&mut Active, CallError> {
        self.expire(now);
        self.active
            .as_mut()
            .filter(|active| active.token == token)
            .ok_or_else(stale_import)
    }

    fn receipt(
        &self,
        operation: OperationId,
        token: &str,
    ) -> Result<Option<ImportReceipt>, CallError> {
        let receipt = self.receipts.get(&operation);
        if receipt.is_some_and(|receipt| receipt.token == token) {
            return Ok(receipt.cloned());
        }
        if receipt.is_some() || self.accepted_tokens.contains(token) {
            return Err(CallError::new(
                "importConflict",
                "This import decision has already been used with a different token or operation.",
            ));
        }
        Ok(None)
    }

    fn remember(&mut self, operation: OperationId, receipt: ImportReceipt) {
        self.accepted_tokens.insert(receipt.token.clone());
        self.receipts.insert(operation, receipt);
    }
}

impl Host {
    /// Admits a new upload and invalidates the previous review or parser job.
    pub fn import_start(&mut self, call: ImportStartCall) -> Result<ImportStarted, CallError> {
        let tabbed = self.document_mode() == DocumentMode::Tabs;
        let (session, expected, generation) =
            self.import_scope(&call.session, &call.revision, &call.generation)?;
        if generation <= session.import_generation {
            return Err(stale_import());
        }
        self.imports.expire_idle();
        if tabbed
            && self
                .imports
                .active
                .as_ref()
                .is_some_and(|active| active.session != call.session)
        {
            return Err(CallError::new(
                "importPending",
                "Finish the import on its original score before choosing another file.",
            ));
        }
        // A newer choice supersedes older choices of this score even if the file is refused.
        self.session(&call.session)?.import_generation = generation;
        self.imports.invalidate();
        if !(1..=MAX_SOURCE_BYTES).contains(&call.size) {
            return Err(CallError::new(
                "importSize",
                format!("Choose a score between 1 byte and {MAX_SOURCE_BYTES} bytes."),
            ));
        }
        let name = display_name(&call.name)?;
        let serial = NEXT_TOKEN
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .map_err(|_| CallError::new("badImport", "No more import identities remain."))?;
        let token = match &self.preview_namespace {
            Some(namespace) => format!("{namespace}-i{serial}"),
            None => format!("i{}-{serial}", std::process::id()),
        };
        self.imports.active = Some(Active {
            token: token.clone(),
            session: call.session,
            revision: expected,
            generation,
            touched: Instant::now(),
            state: State::Uploading(Upload {
                size: call.size,
                source: SourceUpload {
                    name,
                    bytes: Vec::new(),
                },
            }),
        });
        Ok(ImportStarted { token })
    }

    fn import_scope(
        &mut self,
        session: &str,
        expected: &str,
        generation: &str,
    ) -> Result<(&mut crate::Session, Revision, u64), CallError> {
        let expected = revision(expected)?;
        let generation = generation
            .parse::<NonZeroU64>()
            .ok()
            .filter(|value| value.to_string() == generation)
            .ok_or_else(|| {
                CallError::new(
                    "badImportGeneration",
                    "The file selection needs a new generation.",
                )
            })?;
        let session = self.session(session)?;
        if session.revision() != expected {
            return Err(stale_import());
        }
        Ok((session, expected, generation.get()))
    }

    /// Adds one checked chunk to the in-memory upload. A bad chunk ends it.
    pub fn import_chunk(&mut self, call: ImportChunkCall) -> Result<(), CallError> {
        let now = Instant::now();
        let active = self.imports.active(&call.token, now)?;
        let State::Uploading(upload) = &mut active.state else {
            return Err(wrong_stage("This score is no longer receiving data."));
        };
        match upload.add(call.offset, &call.data) {
            Ok(()) => {
                active.touched = now;
                Ok(())
            }
            Err(error) => {
                active.state = State::Failed(error.clone());
                Err(error)
            }
        }
    }

    /// Queues a complete upload for parsing. The supervisor retires the prior
    /// child before it starts a queued parser, including after cancellation.
    pub fn import_finish(&mut self, call: ImportTokenCall) -> Result<(), CallError> {
        let now = Instant::now();
        let active = self.imports.active(&call.token, now)?;
        match &active.state {
            State::Parsing(_) | State::Review(_) => return Ok(()),
            State::Failed(error) => return Err(error.clone()),
            State::Uploading(_) => (),
        }
        let error = wrong_stage("The supplied file did not match the declared size.");
        let State::Uploading(upload) =
            std::mem::replace(&mut active.state, State::Failed(error.clone()))
        else {
            return Err(error);
        };
        if upload.size != upload.source.bytes.len() {
            return Err(error);
        }
        let running = self.imports.worker.enqueue(upload.source);
        let active = self.imports.active(&call.token, now)?;
        active.touched = now;
        match running {
            Ok(running) => {
                active.state = State::Parsing(running);
                Ok(())
            }
            Err(error) => {
                active.state = State::Failed(error.clone());
                Err(error)
            }
        }
    }

    /// Polls only the job owned by this review. A queued result for a dropped
    /// job cannot become the candidate of its replacement.
    pub fn import_status(&mut self, call: ImportTokenCall) -> Result<ImportStatus, CallError> {
        let now = Instant::now();
        let active = self.imports.active(&call.token, now)?;
        if let State::Parsing(running) = &active.state
            && let Some(result) = running.poll()
        {
            active.state = match result {
                Ok(prepared) => State::Review(Box::new(prepared)),
                Err(error) => State::Failed(error),
            };
            active.touched = now;
        }
        Ok(match &active.state {
            State::Uploading(_) => ImportStatus::Uploading,
            State::Parsing(_) => ImportStatus::Parsing,
            State::Review(prepared) => ImportStatus::Review {
                report: prepared.report.clone(),
            },
            State::Failed(error) => ImportStatus::Failed {
                message: error.message.clone(),
            },
        })
    }

    /// Ends the specified import without altering the music. A selection fence
    /// can also prevent a delayed start from being admitted.
    pub fn import_cancel(&mut self, call: ImportCancelCall) -> Result<(), CallError> {
        let call = match call {
            ImportCancelCall::Token(call) => call,
            ImportCancelCall::Selection(call) => {
                let (session, _, generation) =
                    self.import_scope(&call.session, &call.revision, &call.generation)?;
                session.import_generation = session.import_generation.max(generation);
                if self.imports.active.as_ref().is_some_and(|active| {
                    active.session == call.session && active.generation <= generation
                }) {
                    self.imports.invalidate();
                }
                return Ok(());
            }
        };
        if self.imports.accepted_tokens.contains(&call.token) {
            return Err(CallError::new(
                "importAccepted",
                "This score is already open.",
            ));
        }
        self.imports.active(&call.token, Instant::now())?;
        self.imports.invalidate();
        Ok(())
    }

    /// Atomically checks the document binding, opens the candidate and records
    /// its receipt. A retry resolves against the current session, never an old page.
    pub fn import_accept(&mut self, call: ImportAcceptCall) -> Result<ImportAccepted, CallError> {
        let operation = operation(&call.operation)?;
        if let Some(receipt) = self.imports.receipt(operation, &call.token)? {
            let page = self
                .sessions
                .get_mut(&receipt.session)
                .map(|session| {
                    let wish = session.wish(&import_page())?;
                    Ok(session.page(&wish))
                })
                .transpose()?;
            return Ok(ImportAccepted { receipt, page });
        }
        let active = self.imports.active(&call.token, Instant::now())?;
        if !self
            .sessions
            .get(&active.session)
            .is_some_and(|session| active.revision == session.revision())
        {
            self.imports.invalidate();
            return Err(stale_import());
        }
        let State::Review(prepared) = &active.state else {
            return Err(wrong_stage(
                "Wait until the score has been reviewed before opening it.",
            ));
        };
        let Some(project) = prepared
            .project
            .as_ref()
            .filter(|_| prepared.report.editable && prepared.report.fatal == 0)
        else {
            return Err(CallError::new(
                "importNotEditable",
                "This score cannot be opened in the editor.",
            ));
        };
        let project = project.clone();
        let source = ImportedSource {
            report: prepared.report.clone(),
            associations: prepared.associations.clone(),
        };
        let page = self.open_scratch(project, &import_page(), self.document_mode())?;
        self.imports.invalidate();
        let receipt = ImportReceipt {
            token: call.token,
            operation: call.operation,
            session: page.score.session.clone(),
        };
        self.sessions
            .get_mut(&receipt.session)
            .expect("installed import")
            .imported = Some(source);
        self.imports.remember(operation, receipt.clone());
        Ok(ImportAccepted {
            receipt,
            page: Some(page),
        })
    }

    /// Provenance from the legacy caller’s current imported score.
    pub fn imported_source(&self) -> Option<(&Report, &[Association])> {
        self.legacy_session()?
            .imported
            .as_ref()
            .map(|source| (&source.report, source.associations.as_slice()))
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn replace_import_worker(&mut self, worker: Worker) {
        self.imports.worker = worker;
    }
}

fn display_name(name: &str) -> Result<String, CallError> {
    if name.is_empty()
        || name.len() > DISPLAY_NAME_BYTES
        || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
    {
        return Err(CallError::new(
            "badImportName",
            "Use a short score file name without a path.",
        ));
    }
    Ok(name.to_owned())
}

pub(crate) fn import_page() -> PageRequest {
    PageRequest {
        first: 1,
        count: 16,
        step: Value {
            base: Base::Quarter,
            dots: 0,
            tuplet: None,
        },
        staff: None,
        voice: 1,
        caret: None,
    }
}

fn stale_import() -> CallError {
    CallError::new(
        "staleImport",
        "This import has expired or was replaced. Choose the score again.",
    )
}

fn wrong_stage(message: &'static str) -> CallError {
    CallError::new("badImportStage", message)
}

#[cfg(all(test, unix))]
mod snapshot_limits;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OpenCall, ReadCall, ScoreChoice};
    use serde_json::{Value as Json, json};

    const FIRST: &str = "0000000000000000000000000000000a";
    const SECOND: &str = "0000000000000000000000000000000b";

    fn open(host: &mut Host) -> Page {
        host.open(OpenCall {
            document_operation: None,
            score: ScoreChoice::Guitar,
            page: import_page(),
        })
        .unwrap()
    }

    fn begin(host: &mut Host, page: &Page, size: usize) -> ImportStarted {
        let next = host.session(&page.score.session).unwrap().import_generation + 1;
        host.import_start(start(page, &next.to_string(), "guitar.musicxml", size))
            .unwrap()
    }

    fn start(page: &Page, generation: &str, name: &str, size: usize) -> ImportStartCall {
        ImportStartCall {
            session: page.score.session.clone(),
            revision: page.score.revision.clone(),
            generation: generation.into(),
            name: name.into(),
            size,
        }
    }

    fn fence(page: &Page, generation: &str) -> ImportCancelCall {
        ImportCancelCall::Selection(ImportSelectionCall {
            session: page.score.session.clone(),
            revision: page.score.revision.clone(),
            generation: generation.into(),
        })
    }

    fn cancel(started: &ImportStarted) -> ImportCancelCall {
        ImportCancelCall::Token(token(started))
    }

    fn token(started: &ImportStarted) -> ImportTokenCall {
        ImportTokenCall {
            token: started.token.clone(),
        }
    }

    fn decision(started: &ImportStarted, operation: &str) -> ImportAcceptCall {
        ImportAcceptCall {
            token: started.token.clone(),
            operation: operation.into(),
        }
    }

    fn review(host: &mut Host, started: &ImportStarted) {
        let prepared = crate::import::parse_xml_or_mxl(
            "guitar.musicxml",
            include_bytes!("../../../../tests/fixtures/import/guitar.musicxml"),
        )
        .prepare();
        assert!(
            prepared.report.editable,
            "{:?}",
            prepared.report.diagnostics
        );
        host.imports
            .active(&started.token, Instant::now())
            .unwrap()
            .state = State::Review(Box::new(prepared));
    }

    fn current(host: &mut Host, page: &Page) -> Page {
        host.read(ReadCall {
            session: page.score.session.clone(),
            page: import_page(),
        })
        .unwrap()
    }

    fn submit(host: &mut Host, page: &Page, number: u128, action: Json) -> Page {
        let call = crate::SubmitCall {
            intent: serde_json::from_value(json!({
                "session":page.score.session, "expected":page.score.revision,
                "operation":format!("{number:032x}"), "action":action,
            }))
            .unwrap(),
            page: import_page(),
        };
        let submitted = host.submit(call).unwrap();
        assert!(
            matches!(submitted.reply, crate::Reply::Done { .. }),
            "{:?}",
            submitted.reply
        );
        submitted.page
    }

    fn put_open_e(host: &mut Host, page: &Page, number: u128) -> Page {
        submit(
            host,
            page,
            number,
            json!({
                "do":"edit", "edits":[{
                    "do":"insertFret", "at":{"staff":page.staff,"voice":1,"measure":page.score.measures[0].measure,"onset":"0"},
                    "value":{"base":"quarter","dots":0,"tuplet":null},"stop":{"string":1,"fret":0}
                }]
            }),
        )
    }

    #[test]
    fn matching_chunks_are_bounded_and_errors_end_only_their_own_upload() {
        let mut host = Host::default();
        let page = open(&mut host);
        let old = begin(&mut host, &page, 1);
        let live = begin(&mut host, &page, CHUNK_BYTES + 1);
        let chunk = |started: &ImportStarted, offset, length| ImportChunkCall {
            token: started.token.clone(),
            offset,
            data: STANDARD.encode(vec![0; length]),
        };
        assert_eq!(
            host.import_chunk(chunk(&old, 0, 1)).unwrap_err().reason,
            "staleImport"
        );
        host.import_chunk(chunk(&live, 0, CHUNK_BYTES)).unwrap();
        assert_eq!(
            host.import_chunk(chunk(&live, CHUNK_BYTES - 1, 1))
                .unwrap_err()
                .reason,
            "badImportChunk"
        );
        assert!(matches!(
            host.import_status(token(&live)).unwrap(),
            ImportStatus::Failed { .. }
        ));
        let oversized = begin(&mut host, &page, CHUNK_BYTES + 1);
        assert_eq!(
            host.import_chunk(chunk(&oversized, 0, CHUNK_BYTES + 1))
                .unwrap_err()
                .reason,
            "badImportChunk"
        );
        let short = begin(&mut host, &page, 2);
        host.import_chunk(chunk(&short, 0, 1)).unwrap();
        assert_eq!(
            host.import_finish(token(&short)).unwrap_err().reason,
            "badImportStage"
        );
        let excess = begin(&mut host, &page, 1);
        assert_eq!(
            host.import_chunk(chunk(&excess, 0, 2)).unwrap_err().reason,
            "badImportChunk"
        );
        assert_eq!(current(&mut host, &page), page);
    }

    #[test]
    fn expiry_and_replacement_use_the_current_window_only() {
        let mut host = Host::default();
        let mut other = Host::default();
        let page = open(&mut host);
        let other_page = open(&mut other);
        let a = begin(&mut host, &page, 1);
        review(&mut host, &a);
        let at = host.imports.active.as_ref().unwrap().touched;
        host.imports
            .expire(at + IDLE_TIMEOUT - Duration::from_nanos(1));
        assert!(host.imports.active.is_some());
        host.imports.expire(at + IDLE_TIMEOUT);
        assert_eq!(
            host.import_accept(decision(&a, FIRST)).unwrap_err().reason,
            "staleImport"
        );
        let b = begin(&mut host, &page, 1);
        let foreign = begin(&mut other, &other_page, 1);
        assert_eq!(
            other.import_cancel(cancel(&b)).unwrap_err().reason,
            "staleImport"
        );
        assert!(matches!(
            other.import_status(token(&foreign)).unwrap(),
            ImportStatus::Uploading
        ));
        let at = host.imports.active.as_ref().unwrap().touched;
        host.imports.expire(at + IDLE_TIMEOUT);
        assert_eq!(
            host.import_finish(token(&b)).unwrap_err().reason,
            "staleImport"
        );
        assert_eq!(current(&mut host, &page), page);
    }

    #[cfg(unix)]
    #[test]
    fn saved_history_reads_do_not_expire_a_pending_import() {
        use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

        struct TestLibrary(PathBuf);
        impl Drop for TestLibrary {
            fn drop(&mut self) {
                fs::remove_dir_all(&self.0).unwrap();
            }
        }

        let path =
            std::env::temp_dir().join(format!("tooloud-history-import-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        let library = TestLibrary(path);
        let mut host = Host::default().with_preview_library(library.0.clone());
        let page = open(&mut host);
        let project_call = |host: &mut Host, mut action: Json| -> Json {
            action["call"] = json!("project");
            action["session"] = json!(page.score.session);
            action["revision"] = json!(page.score.revision);
            serde_json::from_str(&host.answer(&action.to_string())).unwrap()
        };
        let saved = project_call(&mut host, json!({"action":"save","operation":FIRST}));
        assert_eq!(saved["ok"]["kind"], "saved");
        let importing = begin(&mut host, &page, 1);
        let before_expiry = Instant::now() - IDLE_TIMEOUT;
        host.imports.active.as_mut().unwrap().touched = before_expiry;
        let import_survived = |host: &Host| {
            let active = host.imports.active.as_ref().unwrap();
            assert_eq!(active.token, importing.token);
            assert_eq!(active.touched, before_expiry);
            assert!(matches!(active.state, State::Uploading(_)));
        };

        let listed = project_call(&mut host, json!({"action":"listVersions"}));
        let id = &saved["ok"]["version"];
        assert_eq!(listed["ok"]["head"], *id);
        import_survived(&host);
        let compared = project_call(
            &mut host,
            json!({
                "action":"compareVersions","head":id,"before":id,"after":id
            }),
        );
        assert_eq!(compared["ok"]["unchanged"], true);
        import_survived(&host);
        let refused = project_call(&mut host, json!({"action":"compareVersions","head":id}));
        assert_eq!(refused["error"]["reason"], "badSavedVersion");
        import_survived(&host);

        assert_eq!(
            project_call(&mut host, json!({"action":"list"}))["ok"]["kind"],
            "list"
        );
        assert!(host.imports.active.is_none());
    }

    #[test]
    fn decline_and_stale_review_keep_history_including_redo() {
        let mut host = Host::default();
        let page = open(&mut host);
        let edited = put_open_e(&mut host, &page, 1);
        let undone = submit(&mut host, &edited, 2, json!({"do":"undo"}));
        assert!(undone.can_redo && !undone.can_undo);
        let first = begin(&mut host, &undone, 1);
        review(&mut host, &first);
        assert_eq!(current(&mut host, &undone), undone);
        host.import_cancel(cancel(&first)).unwrap();
        assert_eq!(
            host.import_accept(decision(&first, FIRST))
                .unwrap_err()
                .reason,
            "staleImport"
        );
        assert_eq!(current(&mut host, &undone), undone);
        let second = begin(&mut host, &undone, 1);
        review(&mut host, &second);
        let redone = submit(&mut host, &undone, 3, json!({"do":"redo"}));
        let back = submit(&mut host, &redone, 4, json!({"do":"undo"}));
        assert!(back.can_redo && !back.can_undo);
        assert_eq!(
            host.import_accept(decision(&second, SECOND))
                .unwrap_err()
                .reason,
            "staleImport"
        );
        assert_eq!(current(&mut host, &back), back);
    }

    #[test]
    fn accept_returns_original_receipt_and_a_current_page_or_no_page() {
        let mut host = Host::default();
        let old = open(&mut host);
        let a = begin(&mut host, &old, 1);
        review(&mut host, &a);
        let b = begin(&mut host, &old, 2);
        assert!(host.import_finish(token(&b)).is_err());
        assert_eq!(
            host.import_accept(decision(&a, FIRST)).unwrap_err().reason,
            "staleImport"
        );
        assert_eq!(current(&mut host, &old), old);

        let c = begin(&mut host, &old, 1);
        review(&mut host, &c);
        let opened = host
            .import_accept(decision(&c, FIRST))
            .unwrap()
            .page
            .unwrap();
        assert_ne!(opened.score.session, old.score.session);
        assert!(!opened.can_redo && !opened.can_undo);
        assert_eq!(host.imported_source().unwrap().1.len(), 1);
        assert_eq!(
            host.import_cancel(cancel(&c)).unwrap_err().reason,
            "importAccepted"
        );
        assert_eq!(
            host.import_accept(decision(&c, SECOND)).unwrap_err().reason,
            "importConflict"
        );

        let edited = submit(
            &mut host,
            &opened,
            5,
            json!({
                "do":"edit", "edits":[{"do":"changeFret",
                "note":serde_json::to_value(&opened).unwrap()["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"][0]["note"],
                "stop":{"string":1,"fret":2}}]
            }),
        );
        let retry = host.import_accept(decision(&c, FIRST)).unwrap();
        assert_eq!(retry.receipt.session, opened.score.session);
        assert_eq!(retry.page.unwrap(), edited);
        let fresh = open(&mut host);
        let superseded = host.import_accept(decision(&c, FIRST)).unwrap();
        assert_eq!(superseded.receipt.session, opened.score.session);
        assert!(superseded.page.is_none());
        assert_eq!(current(&mut host, &fresh), fresh);
    }

    #[test]
    fn operation_binding_survives_more_than_sixteen_replacements() {
        let mut host = Host::default();
        let old = open(&mut host);
        let first = begin(&mut host, &old, 1);
        review(&mut host, &first);
        let installed = host.import_accept(decision(&first, FIRST)).unwrap();
        let mut page = installed.page.unwrap();
        for number in 32..49 {
            let next = begin(&mut host, &page, 1);
            review(&mut host, &next);
            page = host
                .import_accept(decision(&next, &format!("{number:032x}")))
                .unwrap()
                .page
                .unwrap();
        }
        let active = begin(&mut host, &page, 1);
        review(&mut host, &active);
        assert_eq!(
            host.import_accept(decision(&active, FIRST))
                .unwrap_err()
                .reason,
            "importConflict"
        );
        let retry = host.import_accept(decision(&first, FIRST)).unwrap();
        assert_eq!(retry.receipt.session, installed.receipt.session);
        assert!(retry.page.is_none());
        assert_eq!(current(&mut host, &page), page);
    }

    #[test]
    fn cancellation_can_overtake_start_without_cancelling_a_newer_file() {
        let mut host = Host::default();
        let page = open(&mut host);
        let a = start(&page, "1", "a.musicxml", 1);
        let wire = json!({
            "call": "importCancel", "session": page.score.session,
            "revision": page.score.revision, "generation": "1"
        });
        assert_eq!(host.answer(&wire.to_string()), r#"{"ok":null}"#);
        assert_eq!(host.import_start(a).unwrap_err().reason, "staleImport");

        let b = host
            .import_start(start(&page, "2", "b.musicxml", 1))
            .unwrap();
        review(&mut host, &b);
        host.import_cancel(fence(&page, "1")).unwrap();
        assert_eq!(
            host.import_start(start(&page, "2", "duplicate.musicxml", 1))
                .unwrap_err()
                .reason,
            "staleImport"
        );
        assert!(matches!(
            host.import_status(token(&b)).unwrap(),
            ImportStatus::Review { .. }
        ));
        assert_eq!(current(&mut host, &page), page);
        host.import_cancel(fence(&page, "2")).unwrap();
        host.import_cancel(fence(&page, "2")).unwrap();
        assert_eq!(
            host.import_accept(decision(&b, FIRST)).unwrap_err().reason,
            "staleImport"
        );
        assert_eq!(current(&mut host, &page), page);
    }

    #[test]
    fn refused_newer_files_retire_older_choices_before_validation() {
        let mut host = Host::default();
        let page = open(&mut host);
        let a = host
            .import_start(start(&page, "1", "a.musicxml", 1))
            .unwrap();
        review(&mut host, &a);
        assert_eq!(
            host.import_start(start(&page, "3", "b.musicxml", 0))
                .unwrap_err()
                .reason,
            "importSize"
        );
        assert_eq!(
            host.import_accept(decision(&a, FIRST)).unwrap_err().reason,
            "staleImport"
        );
        assert_eq!(
            host.import_start(start(&page, "2", "late.musicxml", 1))
                .unwrap_err()
                .reason,
            "staleImport"
        );
        assert_eq!(
            host.import_start(start(&page, "5", "path/b.musicxml", 1))
                .unwrap_err()
                .reason,
            "badImportName"
        );
        assert_eq!(
            host.import_start(start(&page, "4", "also-late.musicxml", 1))
                .unwrap_err()
                .reason,
            "staleImport"
        );
        let c = host
            .import_start(start(&page, "6", "c.musicxml", 1))
            .unwrap();
        review(&mut host, &c);
        assert_eq!(current(&mut host, &page), page);
        let opened = host
            .import_accept(decision(&c, FIRST))
            .unwrap()
            .page
            .unwrap();
        assert_ne!(opened.score.session, page.score.session);
        assert_eq!(
            host.import_start(start(&page, "7", "old-session.musicxml", 1))
                .unwrap_err()
                .reason,
            "closedSession"
        );
        assert!(
            host.import_start(start(&opened, "1", "new-session.musicxml", 1))
                .is_ok()
        );
    }

    #[test]
    fn generation_checks_leave_current_work_and_survive_an_edit() {
        let mut host = Host::default();
        let page = open(&mut host);
        let generation = "9007199254740993";
        let active = host
            .import_start(start(&page, generation, "guitar.musicxml", 1))
            .unwrap();
        for invalid in ["0", "01", "+1", "1.0", "18446744073709551616"] {
            assert_eq!(
                host.import_start(start(&page, invalid, "invalid.musicxml", 1))
                    .unwrap_err()
                    .reason,
                "badImportGeneration"
            );
            assert_eq!(
                host.import_cancel(fence(&page, invalid))
                    .unwrap_err()
                    .reason,
                "badImportGeneration"
            );
        }
        let mut stale = start(&page, "18446744073709551615", "stale.musicxml", 1);
        stale.revision = "1".into();
        assert_eq!(host.import_start(stale).unwrap_err().reason, "staleImport");
        assert!(matches!(
            host.import_status(token(&active)).unwrap(),
            ImportStatus::Uploading
        ));
        let edited = put_open_e(&mut host, &page, 1);
        assert_eq!(
            host.import_start(start(&edited, generation, "duplicate.musicxml", 1))
                .unwrap_err()
                .reason,
            "staleImport"
        );
        let later = host
            .import_start(start(&edited, "9007199254740994", "new.musicxml", 1))
            .unwrap();
        assert_eq!(
            host.import_cancel(fence(&page, "9007199254740995"))
                .unwrap_err()
                .reason,
            "staleImport"
        );
        assert!(matches!(
            host.import_status(token(&later)).unwrap(),
            ImportStatus::Uploading
        ));
        assert_eq!(current(&mut host, &edited), edited);
    }
}
