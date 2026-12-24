//! Review and replacement live with the current document. Parsing and construction
//! of the candidate run separately, so a failed import never owns the session.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_project_core::{OperationId, Revision};
use serde::{Deserialize, Serialize};

use crate::import::{Association, Prepared, Report};
use crate::import_jobs::{MAX_SOURCE_BYTES, Running, SourceUpload, Worker};
use crate::{Base, CallError, Host, Page, PageRequest, Value, operation, revision};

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

/// Finishes, polls or cancels one import.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportTokenCall {
    pub token: String,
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
/// that same session. A later open supersedes the page but keeps the receipt.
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
        let expected = revision(&call.revision)?;
        if self.session(&call.session)?.service.revision() != expected {
            return Err(stale_import());
        }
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
        let token = format!("i{}-{serial}", std::process::id());
        self.imports.active = Some(Active {
            token: token.clone(),
            session: call.session,
            revision: expected,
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

    /// Ends the specified upload, parser or review without altering the music.
    pub fn import_cancel(&mut self, call: ImportTokenCall) -> Result<(), CallError> {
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
                .session
                .as_mut()
                .filter(|session| session.names.session == receipt.session)
                .map(|session| {
                    let wish = session.wish(&import_page())?;
                    Ok(session.page(&wish))
                })
                .transpose()?;
            return Ok(ImportAccepted { receipt, page });
        }
        let active = self.imports.active(&call.token, Instant::now())?;
        if !self.session.as_ref().is_some_and(|session| {
            active.session == session.names.session && active.revision == session.service.revision()
        }) {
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
        let page = self.open_project(project, &import_page())?;
        let receipt = ImportReceipt {
            token: call.token,
            operation: call.operation,
            session: page.score.session.clone(),
        };
        if let Some(session) = self.session.as_mut() {
            session.imported = Some(source);
        }
        self.imports.remember(operation, receipt.clone());
        Ok(ImportAccepted {
            receipt,
            page: Some(page),
        })
    }

    /// Provenance from the accepted source, with Rust IDs that survive edits.
    pub fn imported_source(&self) -> Option<(&Report, &[Association])> {
        self.session
            .as_ref()?
            .imported
            .as_ref()
            .map(|source| (&source.report, source.associations.as_slice()))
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

fn import_page() -> PageRequest {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OpenCall, ReadCall, ScoreChoice};
    use serde_json::{Value as Json, json};

    const FIRST: &str = "0000000000000000000000000000000a";
    const SECOND: &str = "0000000000000000000000000000000b";

    fn open(host: &mut Host) -> Page {
        host.open(OpenCall {
            score: ScoreChoice::Guitar,
            page: import_page(),
        })
        .unwrap()
    }

    fn begin(host: &mut Host, page: &Page, size: usize) -> ImportStarted {
        host.import_start(ImportStartCall {
            session: page.score.session.clone(),
            revision: page.score.revision.clone(),
            name: "guitar.musicxml".into(),
            size,
        })
        .unwrap()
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
            other.import_cancel(token(&b)).unwrap_err().reason,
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
        host.import_cancel(token(&first)).unwrap();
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
            host.import_cancel(token(&c)).unwrap_err().reason,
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
}
