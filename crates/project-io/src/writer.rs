//! One serialized command service and session per durable writer.

use std::{collections::BTreeMap, path::Path};

use librecompose_project_core::{
    BeatText, CommandService, EventId, FrettedVibrato, MeasurePosition, NoteDescription, NoteId,
    OperationId, PickStroke, Project, Receipt as CoreReceipt, Request as CoreRequest, SessionId,
    SpelledPitch, TransitionKind, VoiceSlot, WrittenValue,
};

use crate::{
    Error,
    catalog::{Catalog, Original, SourceIdentity},
    check_electric_retune_candidate,
    codec::{Digest, Snapshot},
    database::{Database, Header, Loaded, Mutation},
    operation::{Effect, Envelope, Intent, Receipt, Recorded, Request, Scope, VersionId},
};

/// Fixed-size proof of a managed editor result that was durably accepted.
#[derive(Clone, Copy, Debug)]
pub struct EditorReplay {
    operation: OperationId,
    checksum: Digest,
}

/// A checked earlier Save. Its version ID, contents and digest never change.
pub struct SavedVersion {
    /// Immutable version identifier in the originating lineage.
    pub id: VersionId,
    /// Snapshot as captured by Save, including its original revision.
    pub project: Project,
    /// Digest of the exact snapshot payload.
    pub digest: Digest,
}

/// Observable differences between two versions, in stable identity order.
pub struct VersionDiff {
    /// Stable source notes added, removed or changed, including pitch spelling and stop.
    pub notes: Vec<NoteChange>,
    /// Inserted, removed and changed written events, including rests and chords.
    pub events: Vec<EventChange>,
    /// Written fretted transitions added, removed or changed, ordered by endpoint pair.
    pub transitions: Vec<TransitionChange>,
    /// Whether the measure grid, performance form or tempo differs.
    pub timeline_changed: bool,
    /// Whether the complete score content differs.
    pub score_changed: bool,
    /// Whether media sources or placement differs.
    pub media_changed: bool,
    /// Whether the authored title, artist or music credit differs.
    pub song_metadata_changed: bool,
}

/// A changed note, keyed by its stable source identity.
pub struct NoteChange {
    /// Stable source note.
    pub id: NoteId,
    /// Written and sounding facts, including the source event identity.
    pub before: Option<NoteDescription>,
    /// Written and sounding facts after the change.
    pub after: Option<NoteDescription>,
    /// Explicit written spelling before the change, when present.
    pub before_override: Option<SpelledPitch>,
    /// Explicit written spelling after the change, when present.
    pub after_override: Option<SpelledPitch>,
}

/// A changed rhythmic event, including its staff and voice.
pub struct EventChange {
    /// Stable source event.
    pub id: EventId,
    /// Original written event.
    pub before: Option<WrittenEvent>,
    /// Changed written event.
    pub after: Option<WrittenEvent>,
}

/// A change to the written technique of an ordered pair of fretted notes.
#[derive(Debug, Eq, PartialEq)]
pub struct TransitionChange {
    /// The stable source note.
    pub from: NoteId,
    /// The stable destination note.
    pub to: NoteId,
    /// The previous written technique, if the pair existed.
    pub before: Option<TransitionKind>,
    /// The resulting written technique, if the pair exists.
    pub after: Option<TransitionKind>,
}

/// Stored musical facts about a rhythmic event.
#[derive(Debug, Eq, PartialEq)]
pub struct WrittenEvent {
    /// Staff and voice of the event.
    pub voice: VoiceSlot,
    /// Onset within the measure.
    pub at: MeasurePosition,
    /// Written rhythm, including dot and tuplet spelling.
    pub value: WrittenValue,
    /// Notes in chord order. Empty denotes a rest.
    pub notes: Vec<NoteId>,
    /// Written tremolo-bar gesture shared by this fretted event, if present.
    pub tremolo_bar_vibrato: Option<FrettedVibrato>,
    /// Written pick direction shared by this fretted event, if present.
    pub pick_stroke: Option<PickStroke>,
    /// Written instruction shared by this fretted event, if present.
    pub beat_text: Option<BeatText>,
}

/// Exact recovery candidate observed under this writer generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryOffer {
    scope: Scope,
    generation: i64,
    digest: Digest,
}

impl RecoveryOffer {
    /// Digest of the confirmed unsaved snapshot.
    pub fn digest(&self) -> Digest {
        self.digest
    }
}

/// A process-local Save capture capability. The original request survives it.
#[derive(Debug)]
pub struct SaveTicket {
    scope: Scope,
    session: SessionId,
    number: u64,
}

/// Beginning a Save either captures work or resolves a durable historical retry.
pub enum SaveStart {
    /// A new Save captured a snapshot.
    Captured(SaveTicket),
    /// The original Save had already committed.
    AlreadySaved(Receipt),
}

/// Result of attempting to close after an explicit Save.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaveClose {
    /// The latest content is saved and all handles have been released.
    Closed,
    /// Newer working content remains dirty and the writer is still open.
    KeptOpen,
}

struct Pending {
    number: u64,
    request: Request,
    captured: Snapshot,
}

/// The exclusive writer for a private local project directory.
///
/// After uncertainty the writer keeps its last confirmed snapshot available
/// and fences durable replies and mutations until it is dropped and reopened.
pub struct Writer {
    database: Option<Database>,
    header: Header,
    catalog: Catalog,
    work: Option<Snapshot>,
    saved: Option<Snapshot>,
    service: Option<CommandService>,
    recovery: bool,
    fenced: bool,
    save_serial: u64,
    pending: Option<Pending>,
}

/// A checked snapshot and exclusive borrow of its live editor.
///
/// The caller may allocate a destination while holding this preparation.
/// Dropping it leaves the live editor with the caller.
pub struct PreparedAdoption<'a> {
    editor: &'a mut Option<CommandService>,
    work: Snapshot,
    session: SessionId,
}

impl PreparedAdoption<'_> {
    /// Initializes an existing empty private directory with the checked snapshot.
    ///
    /// Success transfers the editor and its session history to the writer as
    /// unsaved work. Failure leaves the editor with the caller. Preserve any
    /// initialization artifacts and reconcile uncertainty before trying again.
    pub fn finish(self, path: impl AsRef<Path>) -> Result<Writer, Error> {
        let (database, loaded) =
            Database::create(path.as_ref(), self.work, &[], Some(self.session))?;
        Ok(Writer::from_loaded(
            database,
            loaded,
            false,
            self.editor.take(),
        ))
    }
}

impl Writer {
    /// Initializes a fresh empty private directory with confirmed unsaved work.
    pub fn create(
        path: impl AsRef<Path>,
        project: Project,
        originals: &[Original<'_>],
    ) -> Result<Self, Error> {
        let (database, loaded) =
            Database::create(path.as_ref(), Snapshot::new(project)?, originals, None)?;
        let service = Self::open_service(&loaded);
        Ok(Self::from_loaded(database, loaded, false, service))
    }

    /// Moves a trusted local media-free editor into a new private directory.
    ///
    /// The caller provides an existing empty directory and retains the editor
    /// on failure. Initialization publishes unsaved work. An explicit Save
    /// creates the first saved version. Preserve any initialization artifacts
    /// on failure and reconcile an uncertain outcome before trying again.
    ///
    /// The caller retains the session's pre-adoption retry records and handles
    /// those retries itself. It must not resend those edits through storage or
    /// reuse their operation identities for Save or Discard.
    pub fn adopt(
        path: impl AsRef<Path>,
        editor: &mut Option<CommandService>,
    ) -> Result<Self, Error> {
        Self::prepare_adoption(editor)?.finish(path)
    }

    /// Checks a live media-free score against the snapshot format without disk access.
    ///
    /// The preparation borrows the editor exclusively to bind the checked
    /// snapshot and session to the handoff. The caller retains pre-adoption
    /// retry records as described by [Self::adopt].
    pub fn prepare_adoption(
        editor: &mut Option<CommandService>,
    ) -> Result<PreparedAdoption<'_>, Error> {
        let live = editor.as_ref().ok_or(Error::NoDocument)?;
        let project = live.snapshot();
        if project.score().is_none() {
            return Err(Error::Unsupported("editor project without a score"));
        }
        if !project.media().sources().is_empty() || !project.media().tracks().is_empty() {
            return Err(Error::Unsupported("editor projects with media"));
        }
        let session = live.session();
        let work = Snapshot::new(project.clone())?;
        Ok(PreparedAdoption {
            editor,
            work,
            session,
        })
    }

    /// Reopens an existing project and verifies the state under a durable barrier.
    ///
    /// Interrupted unsaved work remains available via a separate recovery offer.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        let (database, loaded) = Database::open(path.as_ref())?;
        let recovery = loaded.work.as_ref().map(|work| &work.project)
            != loaded.saved.as_ref().map(|saved| &saved.project);
        let service = if recovery {
            None
        } else {
            Self::open_service(&loaded)
        };
        Ok(Self::from_loaded(database, loaded, recovery, service))
    }

    fn open_service(loaded: &Loaded) -> Option<CommandService> {
        loaded
            .work
            .as_ref()
            .map(|work| CommandService::open(work.project.clone(), loaded.header.session))
    }

    fn from_loaded(
        database: Database,
        loaded: Loaded,
        recovery: bool,
        service: Option<CommandService>,
    ) -> Self {
        let Loaded {
            header,
            work,
            saved,
            catalog,
        } = loaded;
        Self {
            database: Some(database),
            header,
            catalog,
            work,
            saved,
            service,
            recovery,
            fenced: false,
            save_serial: 0,
            pending: None,
        }
    }

    /// Project and lineage to address in commands.
    pub fn scope(&self) -> Scope {
        self.header.scope
    }

    /// Writer's current local session identity.
    pub fn session(&self) -> SessionId {
        self.header.session
    }

    /// Last confirmed generation.
    pub fn generation(&self) -> u64 {
        self.header.generation.unsigned_abs()
    }

    /// Whether this writer requires a fresh open to reconcile durable state.
    pub fn is_fenced(&self) -> bool {
        self.fenced
    }

    /// Current confirmed editable content. Pending recovery leaves the saved
    /// snapshot visible here and the work separately inspectable.
    pub fn current(&self) -> Option<&Project> {
        let visible = if self.recovery {
            &self.saved
        } else {
            &self.work
        };
        visible.as_ref().map(|snapshot| &snapshot.project)
    }

    /// Immutable ID of the latest explicit Save, if any.
    pub fn current_version(&self) -> Option<VersionId> {
        self.header.saved.map(|generation| VersionId {
            lineage: self.scope().lineage,
            generation,
        })
    }

    /// Whether work differs from the last saved project content.
    pub fn is_dirty(&self) -> bool {
        self.work.as_ref().map(|w| &w.project) != self.saved.as_ref().map(|s| &s.project)
    }

    /// Session Undo and Redo depths.
    pub fn history(&self) -> (usize, usize) {
        self.service.as_ref().map_or((0, 0), |service| {
            (service.undo_stack().len(), service.redo_stack().len())
        })
    }

    /// Whether this live session discarded earlier Undo steps.
    pub fn undo_history_truncated(&self) -> bool {
        self.service
            .as_ref()
            .is_some_and(CommandService::undo_history_truncated)
    }

    /// The retained navigation points after an acknowledged live history action.
    pub fn history_points(
        &self,
        transaction: librecompose_project_core::TransactionId,
    ) -> &[librecompose_project_core::HistoryPoint] {
        self.service
            .as_ref()
            .map_or(&[], |service| service.history_points(transaction))
    }

    /// Ordered original media identities for the project.
    pub fn sources(&self) -> Result<Vec<SourceIdentity>, Error> {
        self.catalog.identities()
    }

    /// Effective writer journal mode and SQLite's synchronous integer.
    pub fn journal_settings(&self) -> Result<(String, i32), Error> {
        self.database()?.journal_settings()
    }

    /// Binds an edit or history operation to the current session and revision.
    pub fn request(&self, operation: OperationId, intent: Intent) -> Request {
        Request {
            scope: self.scope(),
            session: self.session(),
            operation,
            expected: self.header.revision,
            intent,
        }
    }

    /// Captures the envelope for a Save. The ticket captures the actual snapshot.
    pub fn save_request(&self, operation: OperationId) -> Result<Request, Error> {
        self.ready()?;
        let work = self.work.as_ref().ok_or(Error::NoDocument)?;
        Ok(self.request(operation, Intent::Save(work.digest)))
    }

    /// Binds a Discard request to confirmed work, including pending recovery.
    pub fn discard_request(&self, operation: OperationId) -> Result<Request, Error> {
        self.database()?;
        let work = self.work.as_ref().ok_or(Error::NoDocument)?;
        Ok(self.request(operation, Intent::Discard(work.digest)))
    }

    /// Looks up an exact request without executing it or asking for current work.
    ///
    /// Returns `None` if no operation has been accepted under this identity.
    pub fn lookup(&self, request: &Request) -> Result<Option<Receipt>, Error> {
        if request.scope != self.scope() {
            return Err(Error::Scope);
        }
        let database = self.database()?;
        match self.checked_receipt(database, request.operation)? {
            Some((_, accepted, receipt)) if accepted == *request => {
                if let Effect::Saved(version) = receipt.effect {
                    database
                        .version(&self.header, version.generation)
                        .map_err(|error| Error::UnconfirmedState(Box::new(error)))?;
                }
                Ok(Some(receipt))
            }
            Some(_) => Err(Error::OperationConflict),
            None => Ok(None),
        }
    }

    fn checked_receipt(
        &self,
        database: &Database,
        operation: OperationId,
    ) -> Result<Option<(Digest, Request, Receipt)>, Error> {
        database.check(&self.header)?;
        database
            .receipt(&self.header, operation)
            .map_err(|error| Error::UnconfirmedState(Box::new(error)))
    }

    /// Confirms the same validated stored record that issued an editor result.
    ///
    /// The caller checks its exact live intent first. Confirmation reads only
    /// the attached head and addressed receipt and publishes nothing.
    pub fn confirm_editor_replay(&self, proof: EditorReplay) -> Result<(), Error> {
        let database = self.database()?;
        match self.checked_receipt(database, proof.operation)? {
            Some((checksum, _, _)) if checksum == proof.checksum => Ok(()),
            _ => Err(Error::UnconfirmedState(Box::new(Error::Invalid(
                "editor receipt differs from the accepted result",
            )))),
        }
    }

    /// Executes and commits a typed edit, Undo, Redo or restore.
    ///
    /// An exact prior acceptance returns the durable historical result.
    pub fn submit(&mut self, request: &Request) -> Result<Receipt, Error> {
        self.submit_operation(request, None)
            .map(|(receipt, _)| receipt)
    }

    /// Commits a supported desktop edit, Undo or Redo using the active service.
    ///
    /// A new durable acceptance returns the original core receipt. An exact
    /// recorded retry returns `None` without executing the request again.
    /// The caller keeps live receipts for retries, including edits from before
    /// adoption. Use [`Self::lookup`] for a retained durable envelope.
    pub fn submit_editor(&mut self, request: CoreRequest) -> Result<Option<CoreReceipt>, Error> {
        self.submit_editor_with_replay(request)
            .map(|fresh| fresh.map(|(receipt, _)| receipt))
    }

    /// Commits an editor operation and returns its live result and replay proof.
    ///
    /// An exact durable retry returns `None` without executing the operation.
    pub fn submit_editor_with_replay(
        &mut self,
        request: CoreRequest,
    ) -> Result<Option<(CoreReceipt, EditorReplay)>, Error> {
        let durable = Request::for_editor(self.scope(), &request)?;
        self.submit_operation(&durable, Some(request))
            .map(|(_, core)| core)
    }

    fn submit_operation(
        &mut self,
        request: &Request,
        editor: Option<CoreRequest>,
    ) -> Result<(Receipt, Option<(CoreReceipt, EditorReplay)>), Error> {
        if let Some(receipt) = self.lookup(request)? {
            return Ok((receipt, None));
        }
        self.fresh(request)?;
        self.ready()?;
        let encoded = Envelope::encode(request)?;
        request.validate_source(self.current().ok_or(Error::NoDocument)?)?;
        let mut next = self.header.next()?;
        let restore = match request.intent {
            Intent::Restore(version) => Some(self.version(version)?.project),
            _ => None,
        };
        let service = self.service.as_mut().ok_or(Error::NoDocument)?;
        let mut prepared = None;
        let check = |candidate: &Project| {
            if let Intent::RetuneElectric { part, .. } | Intent::RetuneSetup { part, .. } =
                request.intent
            {
                check_electric_retune_candidate(candidate, part)?;
            }
            prepared = Some(Snapshot::new(candidate.clone())?);
            Ok::<_, Error>(())
        };
        let result = match restore {
            Some(candidate) => service
                .restore_trusted(
                    candidate,
                    request.session,
                    request.expected,
                    request.operation,
                )
                .map(Ok),
            None => service.submit_checked(editor.map_or_else(|| request.to_core(), Ok)?, check),
        }
        .map_err(Error::from)
        .and_then(|admitted| admitted);
        let updated = service.snapshot();
        let result = match result {
            Err(error) if updated.identity_watermark() == self.header.watermark => {
                return Err(error);
            }
            result => result,
        };
        let work = match prepared.map_or_else(|| Snapshot::new(updated.clone()), Ok) {
            Ok(work) => work,
            Err(error) => {
                self.fence();
                return Err(error);
            }
        };
        next.set_work(Some(&work));
        match result {
            Ok(core) => {
                let receipt =
                    self.provisional(Receipt::from_core(request, next.generation, &core))?;
                next.last_operation = Some(request.operation);
                let record = self.provisional(Recorded::new(encoded, &receipt))?;
                self.commit(next, Some(work), Some((&receipt, &record)), None)?;
                let proof = EditorReplay {
                    operation: request.operation,
                    checksum: record.checksum,
                };
                Ok((receipt, Some((core, proof))))
            }
            Err(error) => {
                // Issued identities are retired even though this binds no receipt.
                self.commit(next, Some(work), None, None)?;
                Err(error)
            }
        }
    }

    /// Captures the current immutable state for a later explicit Save.
    pub fn begin_save(&mut self, request: &Request) -> Result<SaveStart, Error> {
        let known = self.lookup(request)?;
        let Intent::Save(digest) = request.intent else {
            return Err(Error::Invalid("expected a Save request"));
        };
        if let Some(receipt) = known {
            return Ok(SaveStart::AlreadySaved(receipt));
        }
        self.fresh(request)?;
        self.ready()?;
        let work = self.work.as_ref().ok_or(Error::NoDocument)?;
        if work.digest != digest {
            return Err(Error::StaleRequest);
        }
        if self.pending.is_some() {
            return Err(Error::SaveInProgress);
        }
        self.save_serial = self
            .save_serial
            .checked_add(1)
            .ok_or(Error::Limit("Save tickets"))?;
        self.pending = Some(Pending {
            number: self.save_serial,
            request: request.clone(),
            captured: work.clone(),
        });
        Ok(SaveStart::Captured(SaveTicket {
            scope: self.scope(),
            session: self.session(),
            number: self.save_serial,
        }))
    }

    /// Cancels an outstanding capture without changing any music or history.
    pub fn cancel_save(&mut self, ticket: &SaveTicket) -> Result<(), Error> {
        self.check_ticket(ticket)?;
        self.pending = None;
        Ok(())
    }

    /// Completes a captured Save. An intervening edit remains unsaved.
    pub fn finish_save(&mut self, ticket: &SaveTicket) -> Result<Receipt, Error> {
        self.check_ticket(ticket)?;
        let pending = self.pending.take().ok_or(Error::StaleToken)?;
        if let Some(receipt) = self.lookup(&pending.request)? {
            return Ok(receipt);
        }
        self.catalog.verify(&self.database()?.directory)?;
        let mut next = self.header.next()?;
        next.saved = Some(next.generation);
        next.last_operation = Some(pending.request.operation);
        let receipt = Receipt::at(
            &pending.request,
            next.generation,
            pending.request.expected,
            Effect::Saved(VersionId {
                lineage: self.scope().lineage,
                generation: next.generation,
            }),
        );
        let record = Recorded::new(Envelope::encode(&pending.request)?, &receipt)?;
        self.commit(
            next,
            self.work.clone(),
            Some((&receipt, &record)),
            Some(pending.captured),
        )?;
        Ok(receipt)
    }

    /// Completes the Save and closes only if the resulting saved content is current.
    pub fn finish_save_and_close(
        &mut self,
        ticket: &SaveTicket,
    ) -> Result<(Receipt, SaveClose), Error> {
        let receipt = self.finish_save(ticket)?;
        let closed = if self.is_dirty() {
            SaveClose::KeptOpen
        } else {
            self.close();
            SaveClose::Closed
        };
        Ok((receipt, closed))
    }

    /// Closes a session whose work matches the latest Save.
    pub fn close_clean(&mut self) -> Result<(), Error> {
        let database = self.database()?;
        if self.is_dirty() {
            return Err(Error::Unsaved);
        }
        database.check(&self.header)?;
        self.close();
        Ok(())
    }

    /// Cancels a close decision without touching the session.
    pub fn cancel_close(&self) -> Result<(), Error> {
        self.database().map(|_| ())
    }

    /// Durably discards unsaved work before closing.
    pub fn discard_and_close(&mut self, request: &Request) -> Result<Receipt, Error> {
        self.discard(request, None)
    }

    /// Current unsaved-work offer, if opening found one.
    pub fn recovery_offer(&self) -> Option<RecoveryOffer> {
        if self.recovery {
            self.header.work_digest.map(|digest| RecoveryOffer {
                scope: self.scope(),
                generation: self.header.generation,
                digest,
            })
        } else {
            None
        }
    }

    /// Inspects the recoverable project without accepting or discarding it.
    pub fn recovery_snapshot(&self, offer: &RecoveryOffer) -> Result<&Project, Error> {
        self.check_offer(offer)?;
        Ok(&self.work.as_ref().ok_or(Error::NoDocument)?.project)
    }

    /// Accepts the work into a fresh empty-history session.
    ///
    /// The work stays unsaved and can be offered again after another interruption.
    pub fn accept_recovery(&mut self, offer: &RecoveryOffer) -> Result<(), Error> {
        self.check_offer(offer)?;
        let mut next = self.header.next()?;
        next.session = self.database()?.fresh_session(self.header.session)?;
        self.commit(next, self.work.clone(), None, None)?;
        self.recovery = false;
        self.service = self
            .work
            .as_ref()
            .map(|work| CommandService::open(work.project.clone(), self.header.session));
        Ok(())
    }

    /// Explicitly discards the exact offered work and closes the writer.
    pub fn discard_recovery(
        &mut self,
        offer: &RecoveryOffer,
        request: &Request,
    ) -> Result<Receipt, Error> {
        self.discard(request, Some(offer))
    }

    fn discard(
        &mut self,
        request: &Request,
        offer: Option<&RecoveryOffer>,
    ) -> Result<Receipt, Error> {
        let known = self.lookup(request)?;
        let Intent::Discard(digest) = request.intent else {
            return Err(Error::Invalid("expected a Discard request"));
        };
        if let Some(receipt) = known {
            return Ok(receipt);
        }
        self.fresh(request)?;
        match offer {
            Some(offer) => self.check_offer(offer)?,
            None => self.ready()?,
        }
        if Some(digest) != self.header.work_digest {
            return Err(Error::StaleRequest);
        }
        let work = self
            .saved
            .as_ref()
            .map(|saved| {
                let project = saved
                    .project
                    .clone()
                    .resume(self.header.revision, self.header.watermark)?;
                Snapshot::new(project)
            })
            .transpose()?;
        let mut next = self.header.next()?;
        next.set_work(work.as_ref());
        next.last_operation = Some(request.operation);
        let receipt = Receipt::at(
            request,
            next.generation,
            request.expected,
            Effect::Discarded,
        );
        let record = Recorded::new(Envelope::encode(request)?, &receipt)?;
        self.commit(next, work, Some((&receipt, &record)), None)?;
        self.close();
        Ok(receipt)
    }

    /// Lists saved IDs in generation order. Each page contains at most 256 IDs.
    pub fn versions(&self, after: Option<VersionId>, limit: u16) -> Result<Vec<VersionId>, Error> {
        let after = after
            .map(|id| self.check_version(id))
            .transpose()?
            .unwrap_or(0);
        let database = self.database()?;
        database.check(&self.header)?;
        database.versions(&self.header, after, limit)
    }

    /// Reads an ascending page of confirmed Saves for the local score review.
    ///
    /// A continuation requires an existing exclusive cursor and the head from
    /// the first page. Snapshot payloads, receipts and originals are not loaded.
    pub fn review_page(
        &self,
        continuation: Option<(VersionId, VersionId)>,
        limit: u16,
    ) -> Result<Vec<VersionId>, Error> {
        let database = self.review_database()?;
        let after = if let Some((head, cursor)) = continuation {
            self.check_review_head(database, head)?;
            let generation = self.check_version(cursor)?;
            database.saved_length(&self.header, generation)?;
            generation
        } else {
            0
        };
        let page = database.versions(&self.header, after, limit)?;
        database.check_saved_page(after, limit, &page)?;
        for version in &page {
            database.saved_length(&self.header, version.generation)?;
        }
        Ok(page)
    }

    /// Loads an ordered pair for the local score review under a combined byte budget.
    ///
    /// Admission checks both saved rows and their lengths before loading either
    /// payload. Only score snapshots without registered originals or media
    /// tracks are supported. Each admitted snapshot receives normal Save
    /// validation, and selecting the same Save twice loads it only once.
    pub fn review_pair(
        &self,
        head: VersionId,
        before: VersionId,
        after: VersionId,
        max_combined_bytes: usize,
    ) -> Result<(SavedVersion, SavedVersion), Error> {
        let database = self.review_database()?;
        self.check_review_head(database, head)?;
        let before_length = database.saved_length(&self.header, self.check_version(before)?)?;
        let after_length = if before == after {
            before_length
        } else {
            database.saved_length(&self.header, self.check_version(after)?)?
        };
        if before_length.saturating_add(after_length) > max_combined_bytes {
            return Err(Error::Limit("saved comparison payload bytes"));
        }
        let before = self.review_version(database, before)?;
        let after = if before.id == after {
            SavedVersion {
                id: before.id,
                project: before.project.clone(),
                digest: before.digest,
            }
        } else {
            self.review_version(database, after)?
        };
        Ok((before, after))
    }

    /// Loads the Restore source after checking the current saved head.
    ///
    /// The selected snapshot has the normal Save size limit. The current head
    /// must still belong to the attached writer and have a matching Save row.
    pub fn restore_source(
        &self,
        head: VersionId,
        source: VersionId,
    ) -> Result<SavedVersion, Error> {
        let database = self.review_database()?;
        self.check_review_head(database, head)?;
        if self
            .saved
            .as_ref()
            .is_some_and(|saved| !saved.project.media().tracks().is_empty())
        {
            return Err(Error::Unsupported("saved review media"));
        }
        database.saved_length(&self.header, self.check_version(source)?)?;
        self.review_version(database, source)
    }

    fn review_database(&self) -> Result<&Database, Error> {
        self.ready()?;
        let database = self.database()?;
        database.check(&self.header)?;
        if !self.sources()?.is_empty() {
            return Err(Error::Unsupported("saved review media"));
        }
        database.check_saved_head(&self.header)?;
        if let Some(head) = self.header.saved {
            database.saved_length(&self.header, head)?;
        }
        Ok(database)
    }

    fn check_review_head(&self, database: &Database, head: VersionId) -> Result<(), Error> {
        if Some(head) == self.current_version() {
            return Ok(());
        }
        database.saved_length(&self.header, self.check_version(head)?)?;
        Err(Error::StaleRequest)
    }

    fn review_version(
        &self,
        database: &Database,
        version: VersionId,
    ) -> Result<SavedVersion, Error> {
        let stored = self.checked_version(database, version)?;
        if !stored.project.media().tracks().is_empty() {
            return Err(Error::Unsupported("saved review media"));
        }
        Ok(stored)
    }

    /// Loads one validated same-lineage version without altering the current state.
    pub fn version(&self, version: VersionId) -> Result<SavedVersion, Error> {
        self.check_version(version)?;
        let database = self.database()?;
        database.check(&self.header)?;
        let saved = self.checked_version(database, version)?;
        self.catalog.verify(&database.directory)?;
        Ok(saved)
    }

    fn checked_version(
        &self,
        database: &Database,
        version: VersionId,
    ) -> Result<SavedVersion, Error> {
        let snapshot = database.version(&self.header, version.generation)?;
        self.catalog.check_project(&snapshot.project)?;
        Ok(SavedVersion {
            id: version,
            project: snapshot.project,
            digest: snapshot.digest,
        })
    }

    /// Compares saved project facts without altering working content or session history.
    pub fn diff(&self, before: VersionId, after: VersionId) -> Result<VersionDiff, Error> {
        self.version(before)?.diff(&self.version(after)?)
    }

    fn check_version(&self, version: VersionId) -> Result<i64, Error> {
        if version.lineage != self.scope().lineage {
            return Err(Error::Scope);
        }
        Ok(version.generation)
    }

    fn ready(&self) -> Result<(), Error> {
        self.database()?;
        if self.recovery {
            return Err(Error::NeedsRecovery);
        }
        if self.service.is_none() {
            return Err(Error::NoDocument);
        }
        Ok(())
    }

    fn check_offer(&self, offer: &RecoveryOffer) -> Result<(), Error> {
        self.database()?;
        if self.recovery_offer().as_ref() != Some(offer) {
            return Err(Error::StaleToken);
        }
        Ok(())
    }

    fn check_ticket(&self, ticket: &SaveTicket) -> Result<(), Error> {
        self.ready()?;
        if ticket.scope != self.scope()
            || ticket.session != self.session()
            || self.pending.as_ref().map(|held| held.number) != Some(ticket.number)
        {
            return Err(Error::StaleToken);
        }
        Ok(())
    }

    fn fresh(&self, request: &Request) -> Result<(), Error> {
        if request.session != self.session() {
            return Err(Error::UnknownOutcome);
        }
        if self.pending.as_ref().is_some_and(|pending| {
            pending.request.operation == request.operation && pending.request != *request
        }) {
            return Err(Error::OperationConflict);
        }
        if request.expected != self.header.revision {
            return Err(Error::StaleRequest);
        }
        Ok(())
    }

    fn database(&self) -> Result<&Database, Error> {
        if self.fenced {
            return Err(Error::Fenced);
        }
        self.database.as_ref().ok_or(Error::Closed)
    }

    fn provisional<T>(&mut self, outcome: Result<T, Error>) -> Result<T, Error> {
        outcome.inspect_err(|_| self.fence())
    }

    fn commit(
        &mut self,
        next: Header,
        work: Option<Snapshot>,
        recorded: Option<(&Receipt, &Recorded)>,
        saved: Option<Snapshot>,
    ) -> Result<(), Error> {
        let database = self.database.as_mut().ok_or(Error::Closed)?;
        let committed = database.publish(
            &self.header,
            Mutation {
                header: &next,
                work: work.as_ref(),
                recorded,
                saved: saved.as_ref(),
            },
        );
        self.provisional(committed)?;
        self.header = next;
        self.work = work;
        if saved.is_some() {
            self.saved = saved;
        }
        Ok(())
    }

    fn fence(&mut self) {
        self.fenced = true;
        self.service = None;
        self.pending = None;
    }

    fn close(&mut self) {
        self.pending = None;
        self.service = None;
        self.database = None;
        self.recovery = false;
    }
}

impl SavedVersion {
    /// Compares the project facts of two already validated snapshots in stable identity order.
    pub fn diff(&self, after: &Self) -> Result<VersionDiff, Error> {
        let before = &self.project;
        let after = &after.project;
        let mut facts =
            BTreeMap::<[u8; 16], (Option<NoteDescription>, Option<NoteDescription>)>::new();
        for note in before.describe_notes() {
            let id = note.note.to_bytes();
            facts.entry(id).or_default().0 = Some(note);
        }
        for note in after.describe_notes() {
            let id = note.note.to_bytes();
            facts.entry(id).or_default().1 = Some(note);
        }
        let mut events = BTreeMap::new();
        let before_overrides = written_events(before, |id, event| {
            events.entry(id).or_insert((None, None)).0 = Some(event)
        });
        let after_overrides = written_events(after, |id, event| {
            events.entry(id).or_insert((None, None)).1 = Some(event)
        });
        let notes = facts
            .into_iter()
            .filter_map(|(id, (before, after))| {
                let before_override = before_overrides.get(&id).copied();
                let after_override = after_overrides.get(&id).copied();
                if before == after && before_override == after_override {
                    return None;
                }
                Some(NoteId::from_bytes(id).map(|id| NoteChange {
                    id,
                    before,
                    after,
                    before_override,
                    after_override,
                }))
            })
            .collect::<Result<_, _>>()?;
        let events = events
            .into_iter()
            .filter(|(_, (before, after))| before != after)
            .map(|(id, (before, after))| {
                EventId::from_bytes(id).map(|id| EventChange { id, before, after })
            })
            .collect::<Result<_, _>>()?;
        Ok(VersionDiff {
            notes,
            events,
            transitions: transition_changes(before, after),
            timeline_changed: before.timeline() != after.timeline(),
            score_changed: before.score() != after.score(),
            media_changed: before.media() != after.media(),
            song_metadata_changed: before.song_metadata() != after.song_metadata(),
        })
    }
}

fn transition_changes(before: &Project, after: &Project) -> Vec<TransitionChange> {
    let mut pairs = BTreeMap::new();
    for (side, project) in [before, after].into_iter().enumerate() {
        for transition in project
            .score()
            .into_iter()
            .flat_map(|score| score.transitions())
        {
            let from = transition.from();
            let to = transition.to();
            let (_, kinds) = pairs
                .entry((from.to_bytes(), to.to_bytes()))
                .or_insert(((from, to), [None; 2]));
            kinds[side] = Some(transition.kind());
        }
    }
    pairs
        .into_values()
        .filter_map(|((from, to), [before, after])| {
            (before != after).then_some(TransitionChange {
                from,
                to,
                before,
                after,
            })
        })
        .collect()
}

fn written_events(
    project: &Project,
    mut visit: impl FnMut([u8; 16], WrittenEvent),
) -> BTreeMap<[u8; 16], SpelledPitch> {
    let mut overrides = BTreeMap::new();
    for part in project.score().into_iter().flat_map(|score| score.parts()) {
        for staff in part.staves() {
            for voice in staff.voices() {
                let slot = VoiceSlot::new(staff.id(), voice.number());
                for event in voice.events() {
                    let notes = event
                        .notes()
                        .iter()
                        .map(|note| {
                            if let Some(spelling) = note.written_override() {
                                overrides.insert(note.id().to_bytes(), spelling);
                            }
                            note.id()
                        })
                        .collect();
                    visit(
                        event.id().to_bytes(),
                        WrittenEvent {
                            voice: slot,
                            at: event.position(),
                            value: event.written_value(),
                            notes,
                            tremolo_bar_vibrato: event.tremolo_bar_vibrato(),
                            pick_stroke: event.pick_stroke(),
                            beat_text: event.beat_text().cloned(),
                        },
                    );
                }
            }
        }
    }
    overrides
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod review_tests {
    use librecompose_project_core::{Media, Track, TrackId};
    use rusqlite::Connection;

    use super::*;
    use crate::{directory::DATABASE, fixture};

    fn media_free_project() -> Project {
        let project = fixture::Fixture::shared(120).project;
        Project::new(
            project.id(),
            project.timeline().clone(),
            project.score().cloned(),
        )
        .unwrap()
    }

    #[test]
    fn review_detects_missing_saved_rows_and_invented_generations() {
        let directory = fixture::TempProject::new().unwrap();
        let mut writer = Writer::create(directory.path(), media_free_project(), &[]).unwrap();
        let first = fixture::save(&mut writer, 1);
        writer
            .submit(&writer.request(fixture::op(2), fixture::fret(2)))
            .unwrap();
        let latest = fixture::save(&mut writer, 3);
        let db = Connection::open(directory.path().join(DATABASE)).unwrap();
        db.execute_batch("PRAGMA foreign_keys=OFF").unwrap();

        // The middle generation performed an edit. Giving it a version row
        // does not turn its edit receipt into a Save binding.
        db.execute(
            "INSERT INTO versions SELECT ?1, ?2, payload, digest FROM versions WHERE generation=?3",
            rusqlite::params![
                first.generation + 1,
                fixture::op(2).to_bytes(),
                first.generation
            ],
        )
        .unwrap();
        let invented = VersionId {
            generation: first.generation + 1,
            ..first
        };
        assert!(matches!(
            writer.review_page(None, 20),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            writer.review_page(Some((latest, invented)), 20),
            Err(Error::Invalid(_))
        ));
        db.execute(
            "DELETE FROM versions WHERE generation=?1",
            [invented.generation],
        )
        .unwrap();

        db.execute(
            "DELETE FROM versions WHERE generation=?1",
            [first.generation],
        )
        .unwrap();
        assert!(matches!(
            writer.review_page(None, 20),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            writer.review_pair(latest, first, latest, 1024 * 1024),
            Err(Error::UnknownVersion)
        ));

        db.execute(
            "DELETE FROM versions WHERE generation=?1",
            [latest.generation],
        )
        .unwrap();
        assert!(matches!(
            writer.review_page(None, 20),
            Err(Error::Invalid("saved version head"))
        ));
        assert!(matches!(
            writer.review_pair(latest, latest, latest, 1024 * 1024),
            Err(Error::Invalid("saved version head"))
        ));
    }

    #[test]
    fn review_detects_rows_above_the_head_and_refuses_before_decoding_oversize_payloads() {
        let directory = fixture::TempProject::new().unwrap();
        let mut writer = Writer::create(directory.path(), media_free_project(), &[]).unwrap();
        let older = fixture::save(&mut writer, 1);
        let head = fixture::save(&mut writer, 2);
        writer
            .submit(&writer.request(fixture::op(3), fixture::fret(2)))
            .unwrap();
        let db = Connection::open(directory.path().join(DATABASE)).unwrap();
        db.execute(
            "INSERT INTO versions SELECT ?1, ?2, payload, digest FROM versions WHERE generation=?3",
            rusqlite::params![
                head.generation + 1,
                fixture::op(3).to_bytes(),
                head.generation
            ],
        )
        .unwrap();
        assert!(matches!(
            writer.review_page(None, 20),
            Err(Error::Invalid("saved version head"))
        ));
        db.execute(
            "DELETE FROM versions WHERE generation=?1",
            [head.generation + 1],
        )
        .unwrap();

        let generation = writer.generation();
        let history = writer.history();
        let current = writer.current().unwrap().clone();
        db.execute(
            "UPDATE versions SET payload=zeroblob(length(payload)) WHERE generation=?1",
            [older.generation],
        )
        .unwrap();
        assert_eq!(writer.review_page(None, 20).unwrap(), [older, head]);
        assert!(matches!(
            writer.review_pair(head, older, head, 1),
            Err(Error::Limit("saved comparison payload bytes"))
        ));
        assert!(matches!(
            writer.review_pair(head, older, head, 1024 * 1024),
            Err(Error::Invalid(_))
        ));
        assert!(writer.review_pair(head, head, head, 1024 * 1024).is_ok());
        assert_eq!(writer.generation(), generation);
        assert_eq!(writer.current_version(), Some(head));
        assert_eq!(writer.current(), Some(&current));
        assert_eq!(writer.history(), history);
        assert!(!writer.is_fenced());
    }

    #[test]
    fn review_checks_historical_tracks_when_the_current_snapshot_has_none() {
        let directory = fixture::TempProject::new().unwrap();
        let current = media_free_project();
        let track = Track::new(TrackId::new(1).unwrap(), []).unwrap();
        let older = Project::with_media(
            current.id(),
            current.timeline().clone(),
            current.score().cloned(),
            Media::new([], [track]).unwrap(),
        )
        .unwrap();
        let mut writer = Writer::create(directory.path(), older, &[]).unwrap();
        let previous = fixture::save(&mut writer, 1);

        // These are two legitimate version snapshots. Simulate placing the
        // media-free work since desk commands do not remove audio tracks yet.
        let work = Snapshot::new(current.clone()).unwrap();
        let mut next = writer.header.next().unwrap();
        next.set_work(Some(&work));
        writer.commit(next, Some(work), None, None).unwrap();
        writer.service = Some(CommandService::open(current, writer.session()));
        let latest = fixture::save(&mut writer, 2);
        writer.close_clean().unwrap();

        let writer = Writer::open(directory.path()).unwrap();
        assert!(writer.current().unwrap().media().tracks().is_empty());
        assert_eq!(writer.review_page(None, 20).unwrap(), [previous, latest]);
        assert!(writer.diff(previous, latest).unwrap().media_changed);
        assert!(matches!(
            writer.review_pair(latest, previous, latest, 1024 * 1024),
            Err(Error::Unsupported("saved review media"))
        ));
        assert!(
            writer
                .review_pair(latest, latest, latest, 1024 * 1024)
                .is_ok()
        );
    }
}
