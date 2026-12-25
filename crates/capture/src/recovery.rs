use std::fs::{self, DirBuilder};
use std::io::ErrorKind;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::disk::{DirectoryBudget, MEDIA_STAGE_FILE, MEDIA_STAGE_PREFIX};
use crate::media::{self, Evidence, Status, Unverified};
use crate::{Error, Point, Record, Registration, Result, Store};

/// The result of reconciling one take under exclusive custody.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scan {
    /// There are no verified media frames. The evidence includes the observed
    /// status and any original bytes outside the verified prefix.
    NoVerifiedData(Evidence),
    /// Verified media exists and is waiting for an explicit placement decision.
    Pending(Offer),
    /// The latest decision and its receipt survived reopening.
    Resolved(Receipt),
}

/// A pending take with its original registration, verified extents and recovered file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// The identity and placement recorded before capture.
    pub registration: Registration,
    /// The journal generation and extent map used to reconstruct the file.
    pub evidence: Evidence,
    /// Canonical path of the separately published WAV in this fixture store.
    pub path: PathBuf,
}

/// The user's requested decision for the recovered source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
    /// Attach the source at the verified project position.
    Attach,
    /// Keep the source without attaching it.
    Unplace,
    /// Suppress future offers while preserving the original files.
    Discard,
    /// Undo one previously committed attachment.
    Undo,
}

/// The durable placement state after a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    /// The test store committed the source attachment.
    Attached,
    /// The source remains available without a clip.
    Unplaced,
    /// The take is retained and will no longer be offered.
    Discarded,
}

/// The result of a committed decision. Retrying the same operation returns its
/// old receipt even if a later Undo changed the current disposition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    /// The original accepted offer, including its observation at acceptance.
    /// See [Store::evidence] for current observations.
    pub offer: Offer,
    /// The caller's operation identity within this fixture lineage.
    pub operation: u128,
    /// The requested action.
    pub choice: Choice,
    /// The source placement when this operation committed.
    pub disposition: Disposition,
    /// The sequence number of this decision within the take.
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MediaRef {
    registration: Registration,
    generation: u64,
    digest: u32,
}

impl MediaRef {
    fn new(registration: &Registration, evidence: &Evidence) -> Self {
        Self {
            registration: registration.clone(),
            generation: evidence.generation,
            digest: evidence.digest,
        }
    }

    fn filename(&self) -> String {
        format!("recovered-{}-{:08x}.wav", self.generation, self.digest)
    }
}

/// One record commits both the disposition and its receipt. A sequence has one
/// initial decision and may have one Undo that refers to that exact attachment.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    media: MediaRef,
    generation: u64,
    operation: u128,
    choice: Choice,
    parent: Option<u128>,
    #[serde(skip_serializing_if = "Option::is_none")]
    observation: Option<ReceiptObservation>,
}

/// Freeze the forensic observations delivered in the initial receipt. Each
/// reconciliation still derives and verifies the media and extent map from
/// the journal prefix identified by MediaRef.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReceiptObservation {
    status: Status,
    segments: u32,
    uncertain_bytes: u64,
    unverified: Vec<Unverified>,
    damaged_at: Option<u64>,
}

impl ReceiptObservation {
    fn new(evidence: &Evidence) -> Self {
        Self {
            status: evidence.status,
            segments: evidence.segments,
            uncertain_bytes: evidence.uncertain_bytes,
            unverified: evidence.unverified.clone(),
            damaged_at: evidence.damaged_at,
        }
    }

    fn restore(&self, registration: &Registration, capture: &mut media::Verified) -> Result<()> {
        let invalid = || Error::Invalid("inconsistent receipt observation");
        if self.status != capture.status_at(self.damaged_at)
            || self
                .damaged_at
                .is_some_and(|at| at != capture.evidence.generation)
        {
            return Err(invalid());
        }
        let evidence = &mut capture.evidence;
        let verified_frames = evidence
            .extents
            .iter()
            .rev()
            .find_map(|span| span.file.as_ref().map(|frames| frames.end))
            .ok_or_else(invalid)?;
        let segment_frames = u64::from(registration.segment_frames);
        let mut observed = verified_frames.div_ceil(segment_frames);
        let mut previous = None;
        let mut bytes = 0u64;
        for tail in &self.unverified {
            if u64::from(tail.segment) >= media::MAX_RECORDS
                || previous.is_some_and(|before| before >= tail.segment)
            {
                return Err(invalid());
            }
            let first = u64::from(tail.segment) * segment_frames;
            let frames = verified_frames.saturating_sub(first).min(segment_frames);
            if frames == 0 {
                observed += 1;
            }
            let start = if frames == 0 && tail.bytes.end < media::HEADER_BYTES {
                0
            } else {
                media::HEADER_BYTES + frames * u64::from(registration.width())
            };
            if tail.bytes.start != start {
                return Err(invalid());
            }
            let count = tail
                .bytes
                .end
                .checked_sub(tail.bytes.start)
                .filter(|count| *count > 0)
                .ok_or_else(invalid)?;
            bytes = bytes.checked_add(count).ok_or_else(invalid)?;
            previous = Some(tail.segment);
        }
        if bytes != self.uncertain_bytes
            || observed > u64::from(self.segments)
            || u64::from(self.segments) > media::MAX_RECORDS
        {
            return Err(invalid());
        }
        evidence.status = self.status;
        evidence.segments = self.segments;
        evidence.uncertain_bytes = self.uncertain_bytes;
        evidence.unverified.clone_from(&self.unverified);
        evidence.damaged_at = self.damaged_at;
        Ok(())
    }
}

impl Decision {
    fn receipt(&self, offer: &Offer) -> Receipt {
        Receipt {
            offer: offer.clone(),
            operation: self.operation,
            choice: self.choice,
            disposition: match self.choice {
                Choice::Attach => Disposition::Attached,
                Choice::Unplace | Choice::Undo => Disposition::Unplaced,
                Choice::Discard => Disposition::Discarded,
            },
            generation: self.generation,
        }
    }
}

struct Reconciled {
    offer: Offer,
    initial: Option<Decision>,
    undo: Option<Decision>,
}

enum Observed {
    Empty(Evidence),
    Verified(Box<Reconciled>),
}

impl Reconciled {
    fn receipt_for(&self, operation: u128) -> Option<&Decision> {
        self.initial
            .iter()
            .chain(&self.undo)
            .find(|decision| decision.operation == operation)
    }

    fn into_scan(self) -> Scan {
        match self.undo.or(self.initial) {
            Some(decision) => Scan::Resolved(decision.receipt(&self.offer)),
            None => Scan::Pending(self.offer),
        }
    }
}

impl Store {
    /// Scan one registration, reconstructing its verified frames if needed.
    ///
    /// # Errors
    ///
    /// Returns busy while the writer or another scan holds custody. Malformed
    /// records, unavailable dependencies and uncertain synchronization remain
    /// visible and leave the originals intact. An I/O failure during the
    /// first verification of a newly linked WAV leaves an unknown outcome.
    /// A fresh scan can reconcile the surviving file.
    pub fn scan(&self, take: u128) -> Result<Scan> {
        let _custody = self.lock()?;
        self.scan_locked(take)
    }

    /// Inspect the current journal and original media under exclusive custody.
    /// This reports newly observed damage even after a decision has committed
    /// its own observation. It does not publish media or change a disposition.
    ///
    /// # Errors
    ///
    /// A busy store, invalid registration or unconfirmed synchronization
    /// prevents inspection.
    pub fn evidence(&self, take: u128) -> Result<Evidence> {
        let _custody = self.lock()?;
        let registration = self.registration(take)?;
        let (capture, _) = media::inspect(self, &registration)?;
        Ok(capture.evidence)
    }

    /// Scan every registration. An invalid take does not hide an independent
    /// healthy take.
    ///
    /// # Errors
    ///
    /// A busy or unreadable store fails the call. Per-take failures are returned
    /// with their take IDs.
    pub fn scan_all(&self) -> Result<Vec<(u128, Result<Scan>)>> {
        let _custody = self.lock()?;
        Ok(self
            .takes()?
            .into_iter()
            .map(|take| (take, self.scan_locked(take)))
            .collect())
    }

    fn scan_locked(&self, take: u128) -> Result<Scan> {
        Ok(match self.reconcile_take(take, true)? {
            Observed::Verified(take) => take.into_scan(),
            Observed::Empty(evidence) => Scan::NoVerifiedData(evidence),
        })
    }

    /// Accept a currently pending offer. An exact accepted retry returns the
    /// original receipt, including after Undo.
    ///
    /// # Errors
    ///
    /// A stale offer or changed retry conflicts. Undo requires its exact
    /// attachment receipt and goes through [Self::undo]. Failed acknowledgment
    /// of visible publication leaves the outcome unknown until reconciliation.
    pub fn decide(&self, offer: &Offer, operation: u128, choice: Choice) -> Result<Receipt> {
        let _custody = self.lock()?;
        let Observed::Verified(verified) = self.reconcile_take(offer.registration.take, false)?
        else {
            return Err(Error::Conflict);
        };
        if verified.offer != *offer {
            return Err(Error::Conflict);
        }
        if let Some(decision) = verified.receipt_for(operation) {
            return if decision.choice == choice && decision.parent.is_none() {
                Ok(decision.receipt(offer))
            } else {
                Err(Error::Conflict)
            };
        }
        if verified.initial.is_some() || choice == Choice::Undo {
            return Err(Error::Conflict);
        }
        self.commit(offer, operation, choice, 1, None)
    }

    /// Undo a specific committed attachment. The resulting unplaced disposition
    /// persists with the source and both receipts.
    ///
    /// # Errors
    ///
    /// An altered receipt, changed retry or competing decision conflicts.
    pub fn undo(&self, attached: &Receipt, operation: u128) -> Result<Receipt> {
        let _custody = self.lock()?;
        let Observed::Verified(verified) =
            self.reconcile_take(attached.offer.registration.take, false)?
        else {
            return Err(Error::Conflict);
        };
        let initial = verified.initial.as_ref().ok_or(Error::Conflict)?;
        if initial.choice != Choice::Attach || initial.receipt(&verified.offer) != *attached {
            return Err(Error::Conflict);
        }
        if let Some(decision) = verified.receipt_for(operation) {
            return if decision.choice == Choice::Undo && decision.parent == Some(attached.operation)
            {
                Ok(decision.receipt(&verified.offer))
            } else {
                Err(Error::Conflict)
            };
        }
        if verified.undo.is_some() {
            return Err(Error::Conflict);
        }
        self.commit(
            &verified.offer,
            operation,
            Choice::Undo,
            2,
            Some(attached.operation),
        )
    }

    fn decision_path(dir: &Path, generation: u64) -> PathBuf {
        dir.join(format!("d-{generation}"))
    }

    fn decision(&self, dir: &Path, generation: u64) -> Result<Option<Decision>> {
        let path = Self::decision_path(dir, generation);
        if exists_as_file(&path)? {
            Ok(Some(self.read_record(&path)?))
        } else {
            Ok(None)
        }
    }

    fn reconcile_take(&self, take: u128, may_recover: bool) -> Result<Observed> {
        let registration = self.registration(take)?;
        let (mut capture, budget) = media::inspect(self, &registration)?;
        let dir = self.directory(take)?;
        let media = MediaRef::new(&registration, &capture.evidence);
        let initial = self.decision(&dir, 1)?;
        let undo = self.decision(&dir, 2)?;
        validate_decisions(&media, initial.as_ref(), undo.as_ref())?;
        if !capture
            .evidence
            .extents
            .iter()
            .any(|extent| extent.file.is_some())
        {
            return if initial.is_none() {
                Ok(Observed::Empty(capture.evidence))
            } else {
                Err(Error::Invalid("decision refers to absent verified data"))
            };
        }

        let path = dir.join(media.filename());
        let newly_recovered = !exists_as_file(&path)?;
        if newly_recovered {
            if !may_recover {
                return Err(Error::Conflict);
            }
            if initial.is_some() {
                return Err(Error::Invalid("decision refers to missing recovered media"));
            }
            budget.require_recovery_headroom()?;
            self.reconstruct(&dir, &registration, &capture, &path)?;
        }
        // After our link, an I/O failure leaves a visible publication whose
        // verification is unconfirmed. Keep explicit integrity failures.
        media::verify(self, &registration, &capture, &path).map_err(|error| match error {
            Error::Io(_) if newly_recovered => {
                Error::Unknown("published recovered media verification")
            }
            error => error,
        })?;
        if newly_recovered {
            self.hooks
                .check(Point::Recovered)
                .map_err(|_| Error::Unknown("recovered media acknowledgment"))?;
        }
        if let Some(observation) = initial
            .as_ref()
            .and_then(|decision| decision.observation.as_ref())
        {
            observation.restore(&registration, &mut capture)?;
        }
        for decision in initial.iter().chain(&undo) {
            self.reconcile(&Self::decision_path(&dir, decision.generation))?;
        }
        Ok(Observed::Verified(Box::new(Reconciled {
            offer: Offer {
                registration,
                evidence: capture.evidence,
                path,
            },
            initial,
            undo,
        })))
    }

    fn reconstruct(
        &self,
        dir: &Path,
        registration: &Registration,
        capture: &media::Verified,
        path: &Path,
    ) -> Result<()> {
        let stage = MediaStage::create(dir)?;
        media::recover(self, registration, capture, &stage.path)?;
        match fs::hard_link(&stage.path, path) {
            Ok(()) => self
                .hooks
                .check(Point::RecoveredLinked)
                .map_err(|_| Error::Unknown("recovered media publication")),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Err(Error::Conflict),
            Err(error) => Err(error.into()),
        }
    }

    fn commit(
        &self,
        offer: &Offer,
        operation: u128,
        choice: Choice,
        generation: u64,
        parent: Option<u128>,
    ) -> Result<Receipt> {
        self.require_unused_operation(offer.registration.take, operation)?;
        let dir = self.directory(offer.registration.take)?;
        let decision = Decision {
            media: MediaRef::new(&offer.registration, &offer.evidence),
            generation,
            operation,
            choice,
            parent,
            observation: parent
                .is_none()
                .then(|| ReceiptObservation::new(&offer.evidence)),
        };
        self.publish(
            &Self::decision_path(&dir, generation),
            Record::Decision,
            &decision,
        )?;
        Ok(decision.receipt(offer))
    }

    fn require_unused_operation(&self, take: u128, operation: u128) -> Result<()> {
        // The store lock also serializes decisions across takes. Consult the
        // published receipt records, including Undo. Stages bind no ID.
        for other in self.takes()?.into_iter().filter(|other| *other != take) {
            let dir = self.directory(other)?;
            if !fs::symlink_metadata(&dir)?.is_dir() {
                continue;
            }
            DirectoryBudget::read(&dir, |_| Ok(()))?;
            for generation in 1..=2 {
                if let Some(decision) = self.decision(&dir, generation)?
                    && decision.media.registration.lineage == self.lineage
                    && decision.operation == operation
                {
                    return Err(Error::Conflict);
                }
            }
        }
        Ok(())
    }
}

fn validate_decisions(
    media: &MediaRef,
    initial: Option<&Decision>,
    undo: Option<&Decision>,
) -> Result<()> {
    if let Some(first) = initial
        && (first.media != *media
            || first.generation != 1
            || first.parent.is_some()
            || first.observation.is_none()
            || first.choice == Choice::Undo)
    {
        return Err(Error::Invalid("initial decision identity or generation"));
    }
    if let Some(undo) = undo {
        let first = initial.ok_or(Error::Invalid("undo has no attachment"))?;
        if undo.media != *media
            || undo.generation != 2
            || undo.parent != Some(first.operation)
            || undo.operation == first.operation
            || first.choice != Choice::Attach
            || undo.choice != Choice::Undo
            || undo.observation.is_some()
        {
            return Err(Error::Invalid("undo decision identity or generation"));
        }
    }
    Ok(())
}

fn exists_as_file(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_file() => Ok(true),
        Ok(_) => Err(Error::Invalid("expected a regular fixture file")),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// A new private directory reserves a stage without overwriting abandoned work.
/// A process exit may leave it behind. Scans only read the published name.
struct MediaStage {
    dir: PathBuf,
    path: PathBuf,
}

impl MediaStage {
    fn create(parent: &Path) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        for _ in 0..1024 {
            let seq = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = parent.join(format!("{MEDIA_STAGE_PREFIX}{}-{seq}", std::process::id()));
            match DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => {
                    let path = dir.join(MEDIA_STAGE_FILE);
                    return Ok(Self { dir, path });
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        Err(Error::Invalid("recovery staging limit"))
    }
}

impl Drop for MediaStage {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_dir(&self.dir);
    }
}
