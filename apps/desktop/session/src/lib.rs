//! Independent score sessions for one desktop window.
//!
//! The [`Host`] owns the live sessions, and a session owns one
//! [`CommandService`] of the core. The window sends what the musician did and
//! receives names, exact times and a projection. The core decides everything
//! musical, issues every identity and keeps the one history.
//!
//! The crate knows no window system, so the same code serves the native
//! window, the browser preview and the tests.

mod bar_context;
mod documents;
pub mod import;
mod import_jobs;
mod import_runtime;
mod import_session;
mod measures;
mod names;
mod overview;
mod page;
mod passage;
mod passage_host;
mod preview;
mod project;
pub mod proposal;
mod protocol;
mod refusal;
mod repeats;
mod retune;
mod score_export;
mod scores;
mod structure;
mod ties;
mod transitions;

use std::collections::HashMap;

use librecompose_project_core::{
    Action as CoreAction, Command, CommandError, CommandResult, CommandService, Dynamic, EditError,
    Event, EventId, EventRef, Fingering, Fret, FrettedArticulation, KeySignature, LocalOffset,
    MeasureId, MeasurePosition, NoteId, NoteInput, OperationId, Outcome, Playability, Project,
    Receipt, RegionSpan, Rejection, Request, Revision, SectionLabel, SessionId, SongMetadata,
    StaffId, StringNumber, TransactionId, VoiceNumber, VoiceSlot, WrittenValue,
};
use serde::{Deserialize, Serialize};

use documents::{DocumentMode, ExampleOpen, Tab};
use import_session::Imports;
pub use import_session::{
    ImportAcceptCall, ImportAccepted, ImportCancelCall, ImportChunkCall, ImportSelectionCall,
    ImportStartCall, ImportStarted, ImportStatus, ImportTokenCall,
};
use measures::Clipboard;
use names::Names;
use page::{Source, Wish, unknown};
pub use passage::Passage;
use passage_host::PassageClipboard;
pub use preview::{Preview, PreviewCall};
use project::{
    CheckedClose, CloseBinding, Document, Library, PendingRecovery, ProjectOperation,
    RecoveryReceipt,
};
pub use project::{ProjectCall, ProjectResult, ProjectStatus};
pub use protocol::*;
use refusal::{refusal, refuse, rejection};
use score_export::Exports;
pub use score_export::{ScoreExportCall, ScoreExportResult};

const MAX_TRANSFER_COMMANDS: usize = 256;

/// Keeps the live score sessions and shared resources of one window.
#[derive(Debug, Default)]
pub struct Host {
    opened: u64,
    preview_namespace: Option<String>,
    mode: Option<DocumentMode>,
    sessions: HashMap<String, Session>,
    example_opens: HashMap<OperationId, ExampleOpen>,
    close_bindings: HashMap<OperationId, CloseBinding>,
    unkeyed_closes: HashMap<String, CheckedClose>,
    recovery_receipts: HashMap<String, RecoveryReceipt>,
    imports: Imports,
    score_exports: Exports,
    library: Option<Library>,
    recovery: Option<PendingRecovery>,
    /// Captured musical values remain available after their source tab closes.
    beat_clipboard: Option<PassageClipboard>,
}

/// One call as a line of JSON.
#[derive(Debug, Deserialize)]
#[serde(tag = "call", rename_all = "camelCase")]
enum Call {
    Open(OpenCall),
    Read(ReadCall),
    Overview(OverviewCall),
    Submit(SubmitCall),
    Preview(PreviewCall),
    ScoreExport(ScoreExportCall),
    Project(ProjectCall),
    ImportStart(ImportStartCall),
    ImportChunk(ImportChunkCall),
    ImportFinish(ImportTokenCall),
    ImportStatus(ImportTokenCall),
    ImportCancel(ImportCancelCall),
    ImportAccept(ImportAcceptCall),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum Answer<T> {
    Ok(T),
    Error(CallError),
}

impl Host {
    /// Gives a browser preview process its server-generated UUID namespace.
    pub fn preview(namespace: String) -> Result<Self, CallError> {
        if !valid_preview_namespace(&namespace) {
            return Err(CallError::new(
                "badPreviewNamespace",
                "The preview namespace must be a canonical UUID v4.",
            ));
        }
        Ok(Self {
            preview_namespace: Some(namespace),
            ..Self::default()
        })
    }

    /// Summarizes activity in a bounded window of the exact committed revision.
    pub fn overview(&mut self, call: OverviewCall) -> Result<Overview, CallError> {
        let session = self.live_revision(&call.session, &call.revision)?;
        overview::read(
            session.editor.snapshot(),
            &mut session.names,
            call.first,
            call.count,
        )
    }

    /// Hands one action to the core and shows the score as it is afterwards.
    pub fn submit(&mut self, call: SubmitCall) -> Result<Submitted, CallError> {
        self.imports.expire_idle();
        let session = self
            .sessions
            .get_mut(&call.intent.session)
            .ok_or_else(documents::closed_session)?;
        let operation = operation(&call.intent.operation)?;
        let expected = revision(&call.intent.expected)?;
        // A stored source can repair its missing lane for an exact retry or
        // a conflict. Either result is decided before any new edit is planned.
        let source = session
            .accepted
            .get(&operation)
            .map(|accepted| accepted.source)
            .or_else(|| {
                session
                    .copies
                    .get(&operation)
                    .map(|accepted| accepted.source)
            });
        let mut wish = Wish::read_submit(session.snapshot(), &session.names, &call.page, source)?;
        let beats = matches!(call.intent.action, Action::Beats { .. });
        let bar = match &call.intent.action {
            Action::Bars(action) => action.location(),
            _ => None,
        };
        let before = session.revision();
        let (reply, focus) = session.submit(
            call.intent,
            operation,
            expected,
            &wish,
            &mut self.beat_clipboard,
        )?;
        let repaired = wish.reclamp(session.snapshot());
        match focus {
            Some(Focus::Created(voice)) => wish.activate(voice),
            Some(Focus::Restored(transaction, region)) if !repaired => wish.follow_history(
                session.snapshot(),
                &region,
                session.editor.history_points(transaction),
            ),
            _ => {
                if let Some(number) = bar
                    && matches!(&reply, Reply::Done { revision, .. } if *revision == session.revision().get().to_string())
                {
                    wish.follow_bar(session.snapshot(), number);
                }
            }
        }
        session.update_scratch_dirty(before);
        let page = session.page(&wish);
        if session.revision() != before {
            self.invalidate_choices(&page.score.session);
        }
        let beat_clipboard = self
            .beat_clipboard
            .as_ref()
            .filter(|_| beats)
            .map(PassageClipboard::status);
        Ok(Submitted {
            reply,
            page,
            beat_clipboard,
        })
    }

    /// Plans MIDI preview from the exact committed revision.
    pub fn preview_score(&mut self, call: PreviewCall) -> Result<Preview, CallError> {
        let session = self.live_revision(&call.session, &call.revision)?;
        let snapshot = session.snapshot().clone();
        preview::prepare(
            &snapshot,
            session.editor.session(),
            &mut session.names.parts,
            call,
        )
    }

    /// Serves one call as a line of JSON and returns one line of JSON.
    pub fn answer(&mut self, line: &str) -> String {
        match serde_json::from_str(line) {
            Ok(Call::Open(call)) => json(self.open(call)),
            Ok(Call::Read(call)) => json(self.read(call)),
            Ok(Call::Overview(call)) => json(self.overview(call)),
            Ok(Call::Submit(call)) => json(self.submit(call)),
            Ok(Call::Preview(call)) => json(self.preview_score(call)),
            Ok(Call::ScoreExport(call)) if score_export::is_export_call(line) => {
                json(self.score_export(call))
            }
            Ok(Call::ScoreExport(_)) => json::<()>(Err(score_export::bad_export_call())),
            Ok(Call::Project(call)) => json(self.project(call)),
            Ok(Call::ImportStart(call)) => json(self.import_start(call)),
            Ok(Call::ImportChunk(call)) => json(self.import_chunk(call)),
            Ok(Call::ImportFinish(call)) => json(self.import_finish(call)),
            Ok(Call::ImportStatus(call)) => json(self.import_status(call)),
            Ok(Call::ImportCancel(call)) => json(self.import_cancel(call)),
            Ok(Call::ImportAccept(call)) => json(self.import_accept(call)),
            Err(_) if score_export::is_export_call(line) => {
                json::<()>(Err(score_export::bad_export_call()))
            }
            Err(error) => json::<()>(Err(CallError::new("badCall", error.to_string()))),
        }
    }

    fn live_revision(&mut self, name: &str, expected: &str) -> Result<&mut Session, CallError> {
        let session = self.session(name)?;
        check_revision(revision(expected)?, session.revision())?;
        Ok(session)
    }
}

fn valid_preview_namespace(namespace: &str) -> bool {
    namespace.len() == 36
        && namespace
            .bytes()
            .enumerate()
            .all(|(index, byte)| match index {
                8 | 13 | 18 | 23 => byte == b'-',
                14 => byte == b'4',
                19 => matches!(byte, b'8' | b'9' | b'a' | b'b'),
                _ => matches!(byte, b'0'..=b'9' | b'a'..=b'f'),
            })
}

fn check_revision(expected: Revision, actual: Revision) -> Result<(), CallError> {
    if expected != actual {
        return Err(CallError::new(
            "staleRevision",
            "The score changed. Repeat the action from the current revision.",
        ));
    }
    Ok(())
}

fn json<T: Serialize>(result: Result<T, CallError>) -> String {
    let answer = match result {
        Ok(value) => Answer::Ok(value),
        Err(error) => Answer::Error(error),
    };
    serde_json::to_string(&answer).unwrap_or_else(|error| {
        format!(r#"{{"error":{{"reason":"badAnswer","message":"{error}"}}}}"#)
    })
}

#[derive(Debug)]
struct Session {
    editor: Document,
    names: Names,
    last_operation: Option<String>,
    /// Live receipts survive adoption, so retries never reapply scratch edits.
    accepted: HashMap<OperationId, Accepted<project::EditAcceptance>>,
    clipboard: Option<Clipboard>,
    copies: HashMap<OperationId, Accepted<Reply>>,
    project_operations: HashMap<OperationId, ProjectOperation>,
    refrets: proposal::Refrets,
    imported: Option<import_session::ImportedSource>,
    /// The latest file selection admitted or fenced in this session.
    import_generation: u64,
    tab: Option<Tab>,
}

#[derive(Debug)]
struct Accepted<T> {
    intent: Intent,
    result: T,
    source: Source,
}

enum Focus {
    Created(VoiceSlot),
    Restored(TransactionId, Vec<RegionSpan>),
}

/// Why an action did not become a request to the core.
enum Refused {
    Call(CallError),
    Action(Refusal),
}

enum SubmissionPlan {
    Copy(ClipboardUpdate),
    Change(CoreAction, Option<ClipboardUpdate>),
}

enum ClipboardUpdate {
    Bars(Clipboard),
    Beats(PassageClipboard),
}

impl ClipboardUpdate {
    fn publish(self, bars: &mut Option<Clipboard>, beats: &mut Option<PassageClipboard>) {
        match self {
            Self::Bars(capture) => *bars = Some(capture),
            Self::Beats(capture) => *beats = Some(capture),
        }
    }
}

impl From<CallError> for Refused {
    fn from(error: CallError) -> Self {
        Self::Call(error)
    }
}

impl Session {
    fn open(
        project: Project,
        number: u64,
        name: String,
        mode: DocumentMode,
    ) -> Result<Self, CallError> {
        let session = SessionId::new(number.into())
            .map_err(|error| CallError::new("badSession", error.to_string()))?;
        Ok(Self::new(
            Document::Scratch(Box::new(Some(CommandService::open(project, session)))),
            name,
            mode,
        ))
    }

    fn new(editor: Document, name: String, mode: DocumentMode) -> Self {
        let tab = (mode == DocumentMode::Tabs).then(|| Tab::new(&editor));
        Self {
            editor,
            names: Names::new(name),
            last_operation: None,
            accepted: HashMap::new(),
            clipboard: None,
            copies: HashMap::new(),
            project_operations: HashMap::new(),
            refrets: proposal::Refrets::default(),
            imported: None,
            import_generation: 0,
            tab,
        }
    }

    fn snapshot(&self) -> &Project {
        self.editor.snapshot()
    }

    fn revision(&self) -> Revision {
        self.snapshot().revision()
    }

    fn wish(&self, request: &PageRequest) -> Result<Wish, CallError> {
        Wish::read(self.snapshot(), &self.names, request)
    }

    fn page(&mut self, wish: &Wish) -> Page {
        let (undo, redo) = self.editor.history();
        let mut page = page::page(
            self.editor.snapshot(),
            &mut self.names,
            wish,
            self.last_operation.clone(),
            undo > 0,
            redo > 0,
        );
        page.undo_history_truncated = self.editor.undo_history_truncated();
        page.project = self.editor.managed().map(project::Managed::status);
        page.tabbed = self.tab.as_ref().map(|_| true);
        page.scratch_dirty = self.tab.as_ref().map(Tab::scratch_dirty);
        page.clipboard = self.clipboard.as_ref().map(Clipboard::status);
        page
    }

    fn accepted_edit_operation(&self, operation: OperationId) -> bool {
        self.accepted.contains_key(&operation) || self.copies.contains_key(&operation)
    }

    /// Submits one action. After Undo and Redo it also returns where the music
    /// changed, because that may be far from the caret.
    fn submit(
        &mut self,
        intent: Intent,
        operation: OperationId,
        expected: Revision,
        wish: &Wish,
        beat_clipboard: &mut Option<PassageClipboard>,
    ) -> Result<(Reply, Option<Focus>), CallError> {
        self.editor.ensure_available()?;
        let current = self.revision();
        if let Some(accepted) = self.copies.get(&operation) {
            let reply = if accepted.intent == intent {
                accepted.result.clone()
            } else {
                conflicting_edit(operation)
            };
            return Ok((reply, None));
        }
        let receipt = match self.accepted.get(&operation) {
            Some(accepted) if accepted.intent == intent => {
                self.editor.confirm_editor_replay(&accepted.result)?;
                accepted.result.receipt.clone()
            }
            Some(_) => return Ok((conflicting_edit(operation), None)),
            None if self.project_operations.contains_key(&operation) => {
                return Ok((conflicting_edit(operation), None));
            }
            // An old revision's names may no longer fit the score.
            None if expected != current => {
                return Ok((
                    Reply::Stale {
                        current: current.get().to_string(),
                    },
                    None,
                ));
            }
            // Only a new intent checks the current window clipboard.
            None => match self.plan(&intent, wish, beat_clipboard.as_ref()) {
                Ok(SubmissionPlan::Copy(clipboard)) => {
                    if self.editor.clipboard_operation_used(operation)? {
                        return Ok((conflicting_edit(operation), None));
                    }
                    let reply = Reply::Done {
                        operation: intent.operation.clone(),
                        revision: current.get().to_string(),
                        change: Change::Unchanged,
                    };
                    clipboard.publish(&mut self.clipboard, beat_clipboard);
                    self.copies.insert(
                        operation,
                        Accepted {
                            intent,
                            result: reply.clone(),
                            source: wish.source(),
                        },
                    );
                    return Ok((reply, None));
                }
                Ok(SubmissionPlan::Change(action, clipboard)) => {
                    let request = Request {
                        project: self.snapshot().id(),
                        session: self.editor.session(),
                        expected,
                        operation,
                        action,
                    };
                    let retuning = retune::is_request(&intent.action);
                    let sets_bend = matches!(&intent.action, Action::Edit { edits }
                        if edits.iter().any(|edit| matches!(edit, Edit::SetBend(_))));
                    let sets_local_technique = matches!(&intent.action, Action::Edit { edits }
                        if edits.iter().any(Edit::is_local_technique));
                    let sets_bar_context = bar_context::is_request(&intent.action);
                    let sets_repeat = repeats::is_request(&intent.action);
                    let result = if retuning {
                        retune::submit(&mut self.editor, request.clone())
                    } else {
                        self.editor.submit_with_replay(request.clone())
                    };
                    let accepted = match result {
                        Ok(Some(accepted)) => accepted,
                        Ok(None) => {
                            return Err(CallError::new(
                                "operationResultUnavailable",
                                "This edit has already been saved. Its previous editor reply is unavailable.",
                            ));
                        }
                        Err(librecompose_project_io::Error::Command(error)) => {
                            let reply = match *error {
                                CommandError::StaleRevision { current, .. } => Reply::Stale {
                                    current: current.get().to_string(),
                                },
                                _ if retuning => Reply::Refused {
                                    refusal: retune::refusal(&error),
                                },
                                _ if sets_bar_context => Reply::Refused {
                                    refusal: bar_context::core_refusal(&error),
                                },
                                _ if sets_repeat => Reply::Refused {
                                    refusal: repeats::core_refusal(&error),
                                },
                                _ => {
                                    let choices =
                                        self.free_strings(&intent.action, &request.action, &error);
                                    Reply::Refused {
                                        refusal: choices.unwrap_or_else(|| refusal(&error)),
                                    }
                                }
                            };
                            return Ok((reply, None));
                        }
                        Err(librecompose_project_io::Error::Invalid(
                            "unplayable electric retune",
                        )) if retuning => {
                            return Ok((
                                Reply::Refused {
                                    refusal: retune::unplayable(),
                                },
                                None,
                            ));
                        }
                        Err(librecompose_project_io::Error::Limit("record bytes"))
                            if matches!(intent.action, Action::Undo | Action::Redo) =>
                        {
                            // A history envelope is fixed-size. A live writer
                            // refused the snapshot before publishing it.
                            self.editor.ensure_available()?;
                            let action = if matches!(intent.action, Action::Undo) {
                                "Undo"
                            } else {
                                "Redo"
                            };
                            let refusal = refuse(
                                "projectHistoryLimit",
                                format!(
                                    "The score restored by {action} exceeds the {} local project snapshot limit. You can save the current score or keep editing it.",
                                    project::SNAPSHOT_LIMIT
                                ),
                            );
                            return Ok((Reply::Refused { refusal }, None));
                        }
                        Err(librecompose_project_io::Error::Limit("record bytes"))
                            if matches!(&request.action, CoreAction::Edit { commands, .. }
                                if matches!(commands.as_slice(), [Command::SetSongMetadata { .. }])) =>
                        {
                            // A validated credit edit fits its operation envelope.
                            // The writer refused the snapshot before publication.
                            self.editor.ensure_available()?;
                            let refusal = refuse(
                                "songMetadataStorageLimit",
                                format!(
                                    "These credits would exceed the {} local project snapshot limit. Shorten the credits or cancel the edit.",
                                    project::SNAPSHOT_LIMIT
                                ),
                            );
                            return Ok((Reply::Refused { refusal }, None));
                        }
                        Err(librecompose_project_io::Error::Limit("record bytes"))
                            if matches!(&request.action, CoreAction::Edit { commands, .. }
                                if matches!(commands.as_slice(), [Command::SetSection { .. }])) =>
                        {
                            self.editor.ensure_available()?;
                            let refusal = refuse(
                                "sectionStorageLimit",
                                "This label would exceed the local project snapshot limit.",
                            );
                            return Ok((Reply::Refused { refusal }, None));
                        }
                        Err(librecompose_project_io::Error::Limit(_))
                            if matches!(&intent.action, Action::Edit { edits }
                                if edits.iter().any(Edit::is_dynamic)) =>
                        {
                            self.editor.ensure_available()?;
                            let refusal = refuse(
                                "dynamicStorageLimit",
                                "This edit exceeds a local project limit. Remove some score content first.",
                            );
                            return Ok((Reply::Refused { refusal }, None));
                        }
                        Err(librecompose_project_io::Error::Limit(_)) if sets_bend => {
                            self.editor.ensure_available()?;
                            let refusal = refuse(
                                "bendStorageLimit",
                                "This edit exceeds a local project limit. Remove some score content first.",
                            );
                            return Ok((Reply::Refused { refusal }, None));
                        }
                        Err(librecompose_project_io::Error::Limit(_)) if sets_local_technique => {
                            self.editor.ensure_available()?;
                            let refusal = refuse(
                                "articulationStorageLimit",
                                "This edit exceeds a local project limit. Remove some score content first.",
                            );
                            return Ok((Reply::Refused { refusal }, None));
                        }
                        Err(librecompose_project_io::Error::Limit(_)) if sets_bar_context => {
                            self.editor.ensure_available()?;
                            let refusal = refuse(
                                "barContextStorageLimit",
                                "This edit exceeds a local project limit. Remove some score content first.",
                            );
                            return Ok((Reply::Refused { refusal }, None));
                        }
                        Err(librecompose_project_io::Error::Limit("record bytes"))
                            if sets_repeat =>
                        {
                            // The writer validates the snapshot before publishing it.
                            self.editor.ensure_available()?;
                            return Ok((
                                Reply::Refused {
                                    refusal: repeats::storage_limit(),
                                },
                                None,
                            ));
                        }
                        Err(librecompose_project_io::Error::Limit(_)) if retuning => {
                            self.editor.ensure_available()?;
                            return Ok((
                                Reply::Refused {
                                    refusal: refuse(
                                        "retuneStorageLimit",
                                        "This tuning change exceeds a local project limit.",
                                    ),
                                },
                                None,
                            ));
                        }
                        Err(librecompose_project_io::Error::Limit(_))
                            if matches!(intent.action, Action::Bars(_)) =>
                        {
                            self.editor.ensure_available()?;
                            let refusal = refuse(
                                "barStorageLimit",
                                "This edit exceeds a local project limit. Select fewer bars or remove some score content first.",
                            );
                            return Ok((Reply::Refused { refusal }, None));
                        }
                        Err(librecompose_project_io::Error::Limit(_))
                            if matches!(intent.action, Action::Beats { .. }) =>
                        {
                            self.editor.ensure_available()?;
                            let refusal = refuse(
                                "beatStorageLimit",
                                "This edit exceeds a local project limit. Select fewer beats or remove some score content first.",
                            );
                            return Ok((Reply::Refused { refusal }, None));
                        }
                        Err(librecompose_project_io::Error::Limit(_))
                            if structure::is_request(&intent.action) =>
                        {
                            self.editor.ensure_available()?;
                            let refusal = refuse(
                                "guitarStructureStorageLimit",
                                "This track or voice change exceeds a local project limit.",
                            );
                            return Ok((Reply::Refused { refusal }, None));
                        }
                        Err(librecompose_project_io::Error::OperationConflict)
                            if retuning
                                || sets_bend
                                || sets_local_technique
                                || sets_bar_context
                                || sets_repeat
                                || structure::is_request(&intent.action)
                                || matches!(
                                    intent.action,
                                    Action::Bars(_) | Action::Beats { .. }
                                ) =>
                        {
                            return Ok((conflicting_edit(operation), None));
                        }
                        Err(librecompose_project_io::Error::Limit("record bytes")) => {
                            self.editor.ensure_available()?;
                            let refusal = refuse(
                                "scoreStorageLimit",
                                format!(
                                    "This edit would exceed the {} local project snapshot limit. Remove some score content first.",
                                    project::SNAPSHOT_LIMIT
                                ),
                            );
                            return Ok((Reply::Refused { refusal }, None));
                        }
                        Err(error) => return Err(self.editor.write_error(error)),
                    };
                    if self.revision() != current {
                        self.last_operation = Some(intent.operation.clone());
                        if let Some(clipboard) = clipboard {
                            clipboard.publish(&mut self.clipboard, beat_clipboard);
                        }
                    }
                    let receipt = accepted.receipt.clone();
                    self.accepted.insert(
                        operation,
                        Accepted {
                            intent: intent.clone(),
                            result: accepted,
                            source: wish.source(),
                        },
                    );
                    receipt
                }
                Err(Refused::Call(error)) => return Err(error),
                Err(Refused::Action(refusal)) => return Ok((Reply::Refused { refusal }, None)),
            },
        };
        let reply = Reply::Done {
            operation: intent.operation,
            revision: receipt.revision.get().to_string(),
            change: self.change(&receipt),
        };
        Ok((reply, self.submission_focus(receipt)))
    }

    fn submission_focus(&self, receipt: Receipt) -> Option<Focus> {
        let project = self.snapshot();
        if receipt.revision != project.revision() {
            return None;
        }
        let score = project.score()?;
        match receipt.outcome {
            Outcome::Edited { results, .. } => {
                let voice = match results.as_slice() {
                    [CommandResult::PartAdded { part, .. }] => {
                        let staff = score.part(*part)?.staves().first()?;
                        page::first_voice(staff)
                    }
                    [CommandResult::VoiceAdded { voice }] => *voice,
                    _ => return None,
                };
                score.voice(voice).map(|_| Focus::Created(voice))
            }
            Outcome::Undone { region, undone, .. } => Some(Focus::Restored(undone, region)),
            Outcome::Redone { region, redone, .. } => Some(Focus::Restored(redone, region)),
            _ => None,
        }
    }

    /// Offers the strings that can play a pitch, except those that another
    /// note of the chord uses. The core knows the strings for a note that
    /// exists. A new note gets them here, when its action names none or one
    /// that cannot play it.
    fn free_strings(
        &self,
        action: &Action,
        request: &CoreAction,
        error: &CommandError,
    ) -> Option<Refusal> {
        let CommandError::Rejected { command, reason } = error else {
            return None;
        };
        let (Action::Edit { edits }, CoreAction::Edit { commands, .. }) = (action, request) else {
            return None;
        };
        let edit = edits.get(*command)?;
        let before = &commands[..*command];
        let (mut stops, others) = match (reason, edit) {
            (Rejection::ChooseString(stops), Edit::ChangePitch { note, .. }) => {
                let note = self.names.notes.find(note)?;
                let (_, event) = self
                    .events()
                    .find(|(_, event)| event.notes().iter().any(|own| own.id() == note))?;
                let others = occupied_strings(event, before)
                    .into_iter()
                    .filter(|(own, _)| *own != Some(note))
                    .collect();
                (stops.clone(), others)
            }
            (
                Rejection::Note(
                    EditError::StringCannotPlay { .. } | EditError::WrongInstrumentKind,
                ),
                Edit::InsertWritten { at, pitch, .. },
            ) => (
                self.stops(self.names.staves.find(&at.staff)?, *pitch)?,
                Vec::new(),
            ),
            (
                Rejection::Note(
                    EditError::StringCannotPlay { .. } | EditError::WrongInstrumentKind,
                ),
                Edit::AddWritten { event, pitch, .. },
            ) => {
                let (staff, event) = self.find(self.names.events.find(event)?)?;
                (self.stops(staff, *pitch)?, occupied_strings(event, before))
            }
            _ => return None,
        };
        stops.retain(|stop| others.iter().all(|(_, string)| *string != stop.string()));
        Some(rejection(&if stops.is_empty() {
            Rejection::NoPlayableString
        } else {
            Rejection::ChooseString(stops)
        }))
    }

    /// Lists every place where the fretted instrument of a staff plays a pitch.
    fn stops(&self, staff: StaffId, pitch: Pitch) -> Option<Vec<Fingering>> {
        let mut parts = self.snapshot().score()?.parts().iter();
        let part = parts.find(|part| part.staves().iter().any(|own| own.id() == staff))?;
        let instrument = part.instrument().fretted()?;
        let sounding = instrument
            .transposition()
            .sounding_from_written(pitch.spelled()?)?;
        Some(instrument.fingerings_for(sounding.midi()))
    }

    fn plan(
        &mut self,
        intent: &Intent,
        wish: &Wish,
        beat_clipboard: Option<&PassageClipboard>,
    ) -> Result<SubmissionPlan, Refused> {
        let action = match &intent.action {
            Action::Undo => CoreAction::Undo,
            Action::Redo => CoreAction::Redo,
            Action::Bars(action) => {
                return measures::plan(
                    self.snapshot(),
                    &self.names,
                    action,
                    &intent.operation,
                    self.clipboard.as_ref(),
                )
                .map(|plan| match plan {
                    measures::Plan::Copy(capture) => {
                        SubmissionPlan::Copy(ClipboardUpdate::Bars(capture))
                    }
                    measures::Plan::Change(action, capture) => {
                        SubmissionPlan::Change(action, capture.map(ClipboardUpdate::Bars))
                    }
                })
                .map_err(Refused::Action);
            }
            Action::Beats { passage } => {
                return passage_host::plan(
                    self.snapshot(),
                    &self.names,
                    wish.active(),
                    intent,
                    passage,
                    beat_clipboard,
                )
                .map_err(Refused::Action);
            }
            Action::AddGuitar { .. }
            | Action::MovePart { .. }
            | Action::DeletePart { .. }
            | Action::AddVoice { .. } => {
                structure::plan(self.snapshot(), &self.names, wish.staff(), &intent.action)
                    .map_err(Refused::Action)?
            }
            Action::Edit { edits } => {
                if let [edit] = edits.as_slice()
                    && edit.is_setup()
                {
                    return retune::plan(
                        self.editor.snapshot(),
                        &mut self.names,
                        wish.staff(),
                        edit,
                    )
                    .map(|action| SubmissionPlan::Change(action, None))
                    .map_err(Refused::Action);
                }
                if edits.iter().any(Edit::is_setup) {
                    return Err(Refused::Action(refuse(
                        "mixedRetuneEdits",
                        "Apply a tuning or capo change in a separate edit.",
                    )));
                }
                if edits.len() > 1
                    && edits
                        .iter()
                        .any(|edit| matches!(edit, Edit::SetTransition(_)))
                {
                    return Err(Refused::Action(refuse(
                        "mixedTransitionEdits",
                        "Set or clear a written transition in a separate edit.",
                    )));
                }
                if edits.len() > 1 && edits.iter().any(|edit| matches!(edit, Edit::SetTie(_))) {
                    return Err(Refused::Action(refuse(
                        "mixedTieEdits",
                        "Toggle a tie in a separate edit.",
                    )));
                }
                if edits.len() > 1 && edits.iter().any(Edit::is_dynamic) {
                    return Err(Refused::Action(refuse(
                        "mixedDynamicEdits",
                        "Apply a dynamic marking in a separate edit.",
                    )));
                }
                if edits.len() > 1
                    && edits
                        .iter()
                        .any(|edit| matches!(edit, Edit::SetSongMetadata(_)))
                {
                    return Err(Refused::Action(refuse(
                        "mixedSongMetadataEdits",
                        "Apply the song credits in a separate edit.",
                    )));
                }
                if edits.len() > 1 && edits.iter().any(|edit| matches!(edit, Edit::SetSection(_))) {
                    return Err(Refused::Action(refuse(
                        "mixedSectionEdits",
                        "Apply a section label in a separate edit.",
                    )));
                }
                if edits.len() > 1 && edits.iter().any(Edit::is_bar_context) {
                    return Err(Refused::Action(refuse(
                        "mixedBarContextEdits",
                        "Apply a time signature, written key or clef in a separate edit.",
                    )));
                }
                if edits.len() > 1 && repeats::is_request(&intent.action) {
                    return Err(Refused::Action(refuse(
                        "mixedRepeatEdits",
                        "Apply a complete repeat section in a separate edit.",
                    )));
                }
                let mut commands = Vec::with_capacity(edits.len());
                for edit in edits {
                    commands.push(self.command(edit, &commands, wish)?);
                }
                CoreAction::Edit {
                    commands,
                    playability: Playability::Report,
                }
            }
        };
        Ok(SubmissionPlan::Change(action, None))
    }

    fn command(&self, edit: &Edit, before: &[Command], wish: &Wish) -> Result<Command, Refused> {
        Ok(match edit {
            Edit::RetuneElectric(_) | Edit::SetCapo(_) => unreachable!("setup is a separate edit"),
            Edit::InsertFret { at, value, stop } => {
                let (voice, position) = self.place(at)?;
                Command::InsertNote {
                    voice,
                    position,
                    value: written_value(*value)?,
                    input: NoteInput::Fret {
                        fingering: fingering(*stop)?,
                        key: self.key(Some((voice.staff(), position.measure()))),
                    },
                }
            }
            Edit::InsertWritten {
                at,
                value,
                pitch,
                string,
            } => {
                let (voice, position) = self.place(at)?;
                Command::InsertNote {
                    voice,
                    position,
                    value: written_value(*value)?,
                    input: written_input(*pitch, *string)?,
                }
            }
            Edit::InsertRest { at, value } => {
                let (voice, position) = self.place(at)?;
                Command::InsertRest {
                    voice,
                    position,
                    value: written_value(*value)?,
                }
            }
            Edit::AddFret { event, stop } => {
                let event = self.event(event)?;
                Command::AddChordTone {
                    event: EventRef::Existing(event),
                    input: NoteInput::Fret {
                        fingering: fingering(*stop)?,
                        key: self.key(
                            self.find(event)
                                .map(|(staff, event)| (staff, event.position().measure())),
                        ),
                    },
                }
            }
            Edit::AddWritten {
                event,
                pitch,
                string,
            } => {
                let event = self.event(event)?;
                // A string already used in the chord is treated as a request
                // for a choice, just like a missing string.
                let string = string.filter(|requested| {
                    self.find(event).is_none_or(|(_, event)| {
                        occupied_strings(event, before)
                            .into_iter()
                            .all(|(_, string)| string.get() != *requested)
                    })
                });
                Command::AddChordTone {
                    event: EventRef::Existing(event),
                    input: written_input(*pitch, string)?,
                }
            }
            Edit::ChangeFret { note, stop } => self.change_fret(self.note(note)?, *stop)?,
            Edit::ChangePitch {
                note,
                pitch,
                string,
            } => Command::ChangeWrittenPitch {
                note: self.note(note)?,
                written: spelled(*pitch)?,
                string: string.map(string_number).transpose()?,
            },
            Edit::SetLetRing { note, enabled } => Command::SetLetRing {
                note: self.note(note)?,
                enabled: *enabled,
            },
            Edit::SetTie(TieEdit { from, to, enabled }) => wish
                .tie_command(self.snapshot(), self.note(from)?, self.note(to)?, *enabled)
                .map_err(Refused::Action)?,
            Edit::SetTransition(TransitionEdit { from, to, kind }) => {
                let from = self.note(from)?;
                let destination = self
                    .names
                    .notes
                    .transition_destination(to)
                    .ok_or_else(|| unknown(to))?;
                wish.transition_command(self.snapshot(), from, destination, *kind)
                    .map_err(Refused::Action)?
            }
            Edit::SetPalmMute(PalmMuteEdit { note, enabled }) => Command::SetPalmMute {
                note: self.note(note)?,
                enabled: *enabled,
            },
            Edit::SetArticulation(ArticulationEdit {
                note,
                articulation,
                enabled,
            }) => {
                let note = self.note(note)?;
                let articulation = FrettedArticulation::from(*articulation);
                let project = self.snapshot();
                if articulation.requires_playable_stop()
                    && let Some(target) = project.describe_note(note)
                    && !wish.shows_note(project, target.voice, target.position.measure())
                {
                    return Err(Refused::Action(refuse(
                        "articulationSourceUnavailable",
                        "Select the note in the visible page and active voice.",
                    )));
                }
                Command::SetArticulation {
                    note,
                    articulation,
                    enabled: *enabled,
                }
            }
            Edit::SetVibrato(VibratoEdit { note, vibrato }) => Command::SetVibrato {
                note: self.note(note)?,
                vibrato: vibrato.map(Into::into),
            },
            Edit::SetBend(BendEdit { note, bend }) => Command::SetBend {
                note: self.note(note)?,
                bend: bend.map(|bend| bend.0),
            },
            Edit::SetTremoloBarVibrato(TremoloBarVibratoEdit { event, vibrato }) => {
                Command::SetTremoloBarVibrato {
                    event: self.event(event)?,
                    vibrato: vibrato.map(Into::into),
                }
            }
            Edit::ChangeDuration { event, value } => Command::ChangeDuration {
                event: EventRef::Existing(self.event(event)?),
                value: written_value(*value)?,
            },
            Edit::DeleteNote { note } => Command::DeleteNote {
                note: self.note(note)?,
            },
            Edit::DeleteEvent { event } => Command::DeleteEvent {
                event: EventRef::Existing(self.event(event)?),
            },
            Edit::SetSongMetadata(SongMetadataFields {
                title,
                artist,
                author,
            }) => Command::SetSongMetadata {
                metadata: SongMetadata::new(title, artist, author).map_err(|_| {
                    Refused::Action(refuse(
                        "badSongMetadata",
                        "Each song credit must fit on one line of up to 160 characters, without leading or trailing whitespace, control characters or text-direction controls.",
                    ))
                })?,
            },
            Edit::SetSection(SectionEdit { at, label }) => {
                let grid = self.snapshot().timeline().measures();
                let index = measures::endpoint(grid, &self.names, at).map_err(Refused::Action)?;
                let label = if label.is_empty() {
                    None
                } else {
                    Some(SectionLabel::new(label).map_err(|_| {
                        Refused::Action(refuse(
                            "badSectionLabel",
                            format!(
                                "A section label must fit on one line of up to {} characters, without leading or trailing whitespace, control characters or text-direction controls.",
                                SectionLabel::MAX_SCALARS
                            ),
                        ))
                    })?)
                };
                Command::SetSection { measure: grid[index].id(), label }
            }
            Edit::SetRepeatSection(edit) => {
                repeats::command(self.snapshot(), &self.names, wish, edit)
                    .map_err(Refused::Action)?
            }
            Edit::SetDynamic(SetDynamicEdit { staff, measure, onset, level }) => {
                self.dynamic_command(staff, measure, *onset, Some(*level))?
            }
            Edit::RemoveDynamic(RemoveDynamicEdit { staff, measure, onset }) => {
                self.dynamic_command(staff, measure, *onset, None)?
            }
            Edit::SetMeter(_)
            | Edit::SetWrittenKey(_)
            | Edit::SetClef(_)
            | Edit::RemoveWrittenKey(_)
            | Edit::RemoveClef(_) => bar_context::command(
                self.snapshot(), &self.names, wish, edit,
            ).map_err(Refused::Action)?,
        })
    }

    fn dynamic_command(
        &self,
        staff_name: &str,
        measure_name: &str,
        onset: LocalOffset,
        level: Option<Dynamic>,
    ) -> Result<Command, Refused> {
        let staff = self
            .names
            .staves
            .find(staff_name)
            .ok_or_else(|| unknown(staff_name))?;
        let measure = self
            .names
            .measures
            .find(measure_name)
            .ok_or_else(|| unknown(measure_name))?;
        let project = self.snapshot();
        let source = project
            .score()
            .into_iter()
            .flat_map(|score| score.parts())
            .flat_map(|part| part.staves())
            .find(|source| source.id() == staff)
            .ok_or_else(|| Refused::Action(rejection(&Rejection::UnknownStaff(staff))))?;
        if project.timeline().measure(measure).is_none() {
            return Err(Refused::Action(rejection(&Rejection::UnknownMeasure(
                measure,
            ))));
        }
        let [voice] = source.voices() else {
            return Err(Refused::Action(refuse(
                "dynamicSingleVoice",
                "Dynamics can be edited only on a staff with one voice.",
            )));
        };
        let position = MeasurePosition::new(measure, onset);
        if source
            .dynamics()
            .iter()
            .any(|mark| mark.position() == position && mark.voice_scope().is_some())
        {
            return Err(Refused::Action(refuse(
                "dynamicVoiceOverride",
                "There is a voice-specific dynamic at this position.",
            )));
        }
        if let Some(dynamic) = level {
            if !voice
                .events()
                .iter()
                .any(|event| event.position() == position && !event.is_rest())
            {
                return Err(Refused::Action(refuse(
                    "dynamicRequiresAttack",
                    "Choose the start of a note or chord to set a dynamic.",
                )));
            }
            Ok(Command::SetDynamic {
                staff,
                position,
                voice: None,
                dynamic,
            })
        } else {
            Ok(Command::RemoveDynamic {
                staff,
                position,
                voice: None,
            })
        }
    }

    fn place(&self, place: &Place) -> Result<(VoiceSlot, MeasurePosition), CallError> {
        let staff = self.names.staves.find(&place.staff);
        let staff = staff.ok_or_else(|| unknown(&place.staff))?;
        let measure = self.names.measures.find(&place.measure);
        let measure = measure.ok_or_else(|| unknown(&place.measure))?;
        let voice = VoiceNumber::new(place.voice)
            .map_err(|error| CallError::new("badVoice", error.to_string()))?;
        let onset = exact(&place.onset)
            .and_then(|onset| LocalOffset::new(onset).ok())
            .ok_or_else(|| CallError::new("badOnset", format!("{:?} is no onset.", place.onset)))?;
        Ok((
            VoiceSlot::new(staff, voice),
            MeasurePosition::new(measure, onset),
        ))
    }

    fn note(&self, name: &str) -> Result<NoteId, CallError> {
        self.names.notes.find(name).ok_or_else(|| unknown(name))
    }

    fn event(&self, name: &str) -> Result<EventId, CallError> {
        self.names.events.find(name).ok_or_else(|| unknown(name))
    }

    /// Finds an event that is still in the score, and its staff.
    fn find(&self, event: EventId) -> Option<(StaffId, &Event)> {
        self.events().find(|(_, own)| own.id() == event)
    }

    /// Goes through every event of the score with its staff.
    fn events(&self) -> impl Iterator<Item = (StaffId, &Event)> {
        let parts = self
            .snapshot()
            .score()
            .map_or(&[][..], |score| score.parts());
        parts
            .iter()
            .flat_map(|part| part.staves())
            .flat_map(|staff| staff.voices().iter().map(move |voice| (staff.id(), voice)))
            .flat_map(|(staff, voice)| voice.events().iter().map(move |event| (staff, event)))
    }

    fn change_fret(&self, note: NoteId, stop: Stop) -> Result<Command, Refused> {
        let description = self.snapshot().describe_note(note);
        Ok(Command::ChangeFret {
            note,
            fingering: fingering(stop)?,
            key: self.key(description.map(|note| (note.voice.staff(), note.position.measure()))),
        })
    }

    /// Returns the concert key that spells a pitch entered as a fret. Where
    /// the place is gone, the core refuses the command anyway.
    fn key(&self, place: Option<(StaffId, MeasureId)>) -> KeySignature {
        place
            .and_then(|(staff, measure)| self.snapshot().concert_key_at(staff, measure))
            .unwrap_or_else(scores::no_sharps_or_flats)
    }

    fn change(&mut self, receipt: &Receipt) -> Change {
        let mut notes = Vec::new();
        let mut events = Vec::new();
        if let Outcome::Edited { results, .. } = &receipt.outcome {
            for result in results {
                match result {
                    CommandResult::NoteInserted { event, note } => {
                        events.push(self.names.events.name(*event));
                        notes.push(self.names.notes.name(*note));
                    }
                    CommandResult::RestInserted { event } => {
                        events.push(self.names.events.name(*event));
                    }
                    CommandResult::ChordToneAdded { note, .. } => {
                        notes.push(self.names.notes.name(*note));
                    }
                    CommandResult::EventPlaced {
                        event,
                        notes: placed,
                    } => {
                        events.push(self.names.events.name(*event));
                        notes.extend(placed.iter().map(|note| self.names.notes.name(*note)));
                    }
                    _ => {}
                }
            }
        }
        let Some(transaction) = receipt.transaction() else {
            return Change::Unchanged;
        };
        let transaction = self.names.transactions.name(transaction);
        match receipt.outcome {
            Outcome::Undone { .. } => Change::Undone {
                transaction,
                notes,
                events,
            },
            Outcome::Redone { .. } => Change::Redone {
                transaction,
                notes,
                events,
            },
            _ => Change::Edited {
                transaction,
                notes,
                events,
            },
        }
    }
}

fn conflicting_edit(operation: OperationId) -> Reply {
    Reply::Refused {
        refusal: refusal(&CommandError::OperationConflict(operation)),
    }
}

/// Tracks which strings earlier commands would use in this chord. Only the
/// core applies and validates the batch. New tones have no name a later
/// command could target.
fn occupied_strings(event: &Event, before: &[Command]) -> Vec<(Option<NoteId>, StringNumber)> {
    let mut strings: Vec<_> = event
        .notes()
        .iter()
        .filter_map(|note| Some((Some(note.id()), note.fingering()?.string())))
        .collect();
    for command in before {
        let (note, changed) = match *command {
            Command::AddChordTone {
                event: EventRef::Existing(id),
                input,
            } if id == event.id() => {
                let string = match input {
                    NoteInput::Fret { fingering, .. } => fingering.string(),
                    NoteInput::Written { string, .. } => string,
                    _ => continue,
                };
                strings.push((None, string));
                continue;
            }
            Command::DeleteEvent {
                event: EventRef::Existing(id),
            } if id == event.id() => {
                strings.clear();
                break;
            }
            Command::DeleteNote { note } => {
                strings.retain(|(id, _)| *id != Some(note));
                continue;
            }
            Command::ChangeFret {
                note, fingering, ..
            } => (note, fingering.string()),
            Command::ChangeWrittenPitch {
                note,
                string: Some(string),
                ..
            } => (note, string),
            _ => continue,
        };
        if let Some((_, string)) = strings.iter_mut().find(|(id, _)| *id == Some(note)) {
            *string = changed;
        }
    }
    strings
}

/// Reads an operation number: exactly 32 lower-case hexadecimal digits.
fn operation(text: &str) -> Result<OperationId, CallError> {
    u128::from_str_radix(text, 16)
        .ok()
        .filter(|number| format!("{number:032x}") == text)
        .and_then(|number| OperationId::new(number).ok())
        .ok_or_else(|| {
            CallError::new(
                "badOperation",
                format!("{text:?} is no operation number of 32 hexadecimal digits."),
            )
        })
}

fn revision(text: &str) -> Result<Revision, CallError> {
    text.parse::<u64>()
        .ok()
        .filter(|number| number.to_string() == text)
        .map(Revision::new)
        .ok_or_else(|| CallError::new("badRevision", format!("{text:?} is no revision.")))
}

fn written_value(value: Value) -> Result<WrittenValue, Refused> {
    WrittenValue::try_from(value)
        .map_err(|_| Refused::Action(refuse("badValue", "No score can hold this note value.")))
}

fn string_number(string: u8) -> Result<StringNumber, Refused> {
    StringNumber::new(string).map_err(|_| {
        Refused::Action(refuse(
            "stringNotOnInstrument",
            "There is no string above string 1.",
        ))
    })
}

fn fingering(stop: Stop) -> Result<Fingering, Refused> {
    Ok(Fingering::new(
        string_number(stop.string)?,
        Fret::new(stop.fret),
    ))
}

fn spelled(pitch: Pitch) -> Result<librecompose_project_core::SpelledPitch, Refused> {
    pitch.spelled().ok_or_else(|| {
        Refused::Action(refuse(
            "pitchOutOfRange",
            if pitch.alteration.unsigned_abs() > 2 {
                "A note has at most two sharps or two flats."
            } else {
                "This pitch lies outside of what a score can hold."
            },
        ))
    })
}

fn written_input(pitch: Pitch, string: Option<u8>) -> Result<NoteInput, Refused> {
    let pitch = spelled(pitch)?;
    Ok(match string {
        Some(string) => NoteInput::Written {
            pitch,
            string: string_number(string)?,
        },
        None => NoteInput::Pitched { written: pitch },
    })
}

#[cfg(test)]
mod tests {
    use librecompose_project_core::{Alteration, Step};

    use super::*;

    /// Two views show the note, but it sounds once. Its identities, place and
    /// length stay the same all the way.
    #[test]
    fn the_note_of_the_first_walkthrough_stays_one_attack() {
        let quarter = Value {
            base: Base::Quarter,
            dots: 0,
            tuplet: None,
        };
        let page = PageRequest {
            first: 1,
            count: 8,
            step: quarter,
            staff: None,
            voice: 1,
            caret: None,
        };
        let score = ScoreChoice::Guitar;
        let mut host = Host::default();
        let opened = host.open(OpenCall {
            document_operation: None,
            score,
            page: page.clone(),
        });
        let mut shown = opened.unwrap();

        let at = Place {
            staff: shown.staff.clone(),
            voice: 1,
            measure: shown.stops[0].measure.clone(),
            onset: "0".into(),
        };
        let f_sharp = Pitch {
            step: StepName::F,
            alteration: 1,
            octave: 5,
        };
        let stop = |string, fret| Stop { string, fret };
        let note = || "s1n1".to_owned();
        let edits = [
            Edit::InsertFret {
                at,
                value: quarter,
                stop: stop(1, 0),
            },
            Edit::ChangeFret {
                note: note(),
                stop: stop(1, 2),
            },
            Edit::ChangePitch {
                note: note(),
                pitch: f_sharp,
                string: Some(2),
            },
        ];
        let edits = edits.map(|edit| Action::Edit { edits: vec![edit] });
        let actions = edits.into_iter().chain([Action::Undo, Action::Redo]);
        let mut source = None;
        for (number, (action, midi)) in (1..).zip(actions.zip([64, 66, 66, 66, 66])) {
            let intent = Intent {
                session: shown.score.session,
                expected: shown.score.revision,
                operation: format!("{number:032x}"),
                action,
            };
            let page = page.clone();
            shown = host.submit(SubmitCall { intent, page }).unwrap().page;

            assert_eq!(shown.score.revision, number.to_string());
            let project = host.legacy_session().unwrap().snapshot();
            let attacks: Vec<_> = project.describe_notes().map(|note| note.attack()).collect();
            let [attack] = attacks[..] else {
                panic!("{attacks:?}");
            };
            assert_eq!(attack.midi(), Some(midi));
            assert_eq!(*source.get_or_insert(attack.source), attack.source);
        }
    }

    /// No built-in guitar has flats, so this one is made here: E♭ major.
    #[test]
    fn a_fret_is_spelled_in_the_key_of_its_bar() {
        let quarter = Value {
            base: Base::Quarter,
            dots: 0,
            tuplet: None,
        };
        let page = PageRequest {
            first: 1,
            count: 8,
            step: quarter,
            staff: None,
            voice: 1,
            caret: None,
        };
        let Ok(project) = scores::guitar(1, -3, false) else {
            panic!("the score cannot be built");
        };
        let mut host = Host::default();
        let mut shown = host.open_project(project, &page).unwrap();
        let at = Place {
            staff: shown.staff.clone(),
            voice: 1,
            measure: shown.stops[0].measure.clone(),
            onset: "0".into(),
        };
        let stop = |string, fret| Stop { string, fret };
        let edits = [
            Edit::InsertFret {
                at,
                value: quarter,
                stop: stop(1, 0),
            },
            Edit::AddFret {
                event: "s1e1".into(),
                stop: stop(2, 4),
            },
            Edit::ChangeFret {
                note: "s1n1".into(),
                stop: stop(1, 4),
            },
        ];
        for (number, edit) in (1..).zip(edits) {
            let intent = Intent {
                session: shown.score.session,
                expected: shown.score.revision,
                operation: format!("{number:032x}"),
                action: Action::Edit { edits: vec![edit] },
            };
            let page = page.clone();
            shown = host.submit(SubmitCall { intent, page }).unwrap().page;
        }
        let project = host.legacy_session().unwrap().snapshot();
        let written: Vec<_> = project
            .describe_notes()
            .filter_map(|note| note.written())
            .map(|pitch| (pitch.step(), pitch.alteration()))
            .collect();
        let flat = Alteration::Flat;
        assert_eq!(written, [(Step::A, flat), (Step::E, flat)]);
    }
}
