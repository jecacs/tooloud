use std::fs::{self, DirBuilder};
use std::io::ErrorKind;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::disk::{
    DirectoryBudget, MAX_PAYLOAD, MEDIA_STAGE_FILE, MEDIA_STAGE_PREFIX, check_payload_size,
};
use crate::media::{
    self, Evidence, Inspection, RecoveredIntegrity, RecoverySelection, Status, Unverified,
};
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

const MAX_REPAIR_INDEX: u8 = 4;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MediaRef {
    registration: Registration,
    generation: u64,
    digest: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    repair: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection: Option<RecoverySelection>,
}

impl MediaRef {
    fn new(registration: &Registration, evidence: &Evidence, repair: Option<u8>) -> Self {
        Self {
            registration: registration.clone(),
            generation: evidence.generation,
            digest: evidence.digest,
            repair,
            selection: None,
        }
    }

    fn file_prefix(&self) -> String {
        format!("recovered-{}-{:08x}", self.generation, self.digest)
    }

    fn filename(&self) -> String {
        let mut base = self.file_prefix();
        if let Some(selection) = &self.selection
            && !selection.full_copy
        {
            let mut checksum = crc32fast::Hasher::new();
            for ordinal in &selection.omitted {
                checksum.update(&ordinal.to_le_bytes());
            }
            base.push_str(&format!("-gap-{:08x}", checksum.finalize()));
        }
        match self.repair {
            Some(index) => format!("{base}-{index}.wav"),
            None => format!("{base}.wav"),
        }
    }

    fn is_alternate(&self) -> bool {
        self.repair.is_some()
            || self
                .selection
                .as_ref()
                .is_some_and(|selection| !selection.full_copy)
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    original_losses: Vec<u16>,
}

impl ReceiptObservation {
    fn new(evidence: &Evidence) -> Self {
        Self {
            status: evidence.status,
            segments: evidence.segments,
            uncertain_bytes: evidence.uncertain_bytes,
            unverified: evidence.unverified.clone(),
            damaged_at: evidence.damaged_at,
            original_losses: evidence
                .original_losses
                .iter()
                .map(|loss| loss.sequence)
                .collect(),
        }
    }

    fn restore(
        &self,
        registration: &Registration,
        capture: &mut media::Verified,
        selection: Option<&RecoverySelection>,
    ) -> Result<()> {
        let invalid = || Error::Invalid("inconsistent receipt observation");
        if self.status != capture.status_at(self.damaged_at)
            || self
                .damaged_at
                .is_some_and(|at| at != capture.evidence.generation)
        {
            return Err(invalid());
        }
        if let Some(selection) = selection {
            return self.restore_selection(registration, capture, selection);
        }
        if !self.original_losses.is_empty() {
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
    fn restore_selection(
        &self,
        registration: &Registration,
        capture: &mut media::Verified,
        selection: &RecoverySelection,
    ) -> Result<()> {
        let invalid = || Error::Invalid("inconsistent receipt observation");
        if self.original_losses.is_empty()
            || !self
                .original_losses
                .windows(2)
                .all(|pair| pair[0] < pair[1])
            || (!selection.full_copy && self.original_losses != selection.omitted)
            || u64::from(self.segments) > media::MAX_RECORDS
            || self.unverified.len() > self.segments as usize
        {
            return Err(invalid());
        }
        let losses = capture.audio_losses(&self.original_losses)?;
        let mut previous = None;
        let mut bytes = 0_u64;
        for tail in &self.unverified {
            let frames = capture.structural_segment_frames(tail.segment);
            let start = if tail.bytes.end < media::HEADER_BYTES {
                0
            } else {
                media::HEADER_BYTES + frames * u64::from(registration.width())
            };
            if u64::from(tail.segment) >= media::MAX_RECORDS
                || previous.is_some_and(|before| before >= tail.segment)
                || tail.bytes.start != start
                || tail.bytes.end <= start
            {
                return Err(invalid());
            }
            bytes = bytes
                .checked_add(tail.bytes.end - start)
                .ok_or_else(invalid)?;
            previous = Some(tail.segment);
        }
        if bytes != self.uncertain_bytes {
            return Err(invalid());
        }
        let evidence = &mut capture.evidence;
        evidence.status = self.status;
        evidence.segments = self.segments;
        evidence.uncertain_bytes = self.uncertain_bytes;
        evidence.unverified.clone_from(&self.unverified);
        evidence.damaged_at = self.damaged_at;
        evidence.original_losses = losses;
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
    media: MediaRef,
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
        let (capture, _) = media::inspect_with(self, &registration, Inspection::Pending)?;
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
        self.commit(&verified, operation, choice, 1, None)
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
            &verified,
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
        let dir = self.directory(take)?;
        let initial = self.decision(&dir, 1)?;
        let undo = self.decision(&dir, 2)?;
        validate_decisions(initial.as_ref(), undo.as_ref())?;
        let accepted = initial.as_ref().map(|decision| &decision.media);
        if accepted.is_some_and(|media| media.registration != registration) {
            return Err(Error::Invalid("initial decision identity or generation"));
        }
        let repair = accepted.and_then(|media| media.repair);
        if repair.is_some_and(|index| !(1..=MAX_REPAIR_INDEX).contains(&index)) {
            return Err(Error::Invalid("invalid recovered media repair index"));
        }
        let selection = accepted.and_then(|media| media.selection.as_ref());
        if let Some(selection) = selection {
            selection.validate()?;
        }
        let mode = match (accepted, selection) {
            (_, Some(selection)) if selection.full_copy => Inspection::FullCopy,
            (_, Some(selection)) => Inspection::Frozen(&selection.omitted),
            (Some(_), None) => Inspection::Prefix,
            (None, None) => Inspection::Pending,
        };
        let (mut capture, budget) = if matches!(mode, Inspection::Prefix) {
            media::inspect(self, &registration)?
        } else {
            media::inspect_with(self, &registration, mode)?
        };
        let mut media = MediaRef::new(&registration, &capture.evidence, repair);
        media.selection = selection.cloned();
        if accepted.is_some_and(|accepted| *accepted != media) {
            return Err(Error::Invalid("initial decision identity or generation"));
        }
        if let Some(selection) = selection {
            if selection.full_copy {
                if !complete_generation(&capture.evidence) {
                    return Err(Error::Invalid("incomplete journal for full recovered copy"));
                }
            } else {
                capture.audio_losses(&selection.omitted)?;
            }
        }

        let (media, path) = if initial.is_some() {
            if !capture
                .evidence
                .extents
                .iter()
                .any(|extent| extent.file.is_some())
            {
                return Err(Error::Invalid("decision refers to absent verified data"));
            }
            let path = dir.join(media.filename());
            if !exists_as_file(&path)? {
                return Err(Error::Invalid("decision refers to missing recovered media"));
            }
            require_verified(media::verify(self, &registration, &capture, &path)?)?;
            (media, path)
        } else if let Some((selected, path, verified)) =
            self.full_copy(&dir, &registration, &capture)?
        {
            capture = verified;
            (selected, path)
        } else {
            if !capture
                .evidence
                .extents
                .iter()
                .any(|extent| extent.file.is_some())
            {
                return Ok(Observed::Empty(capture.evidence));
            }
            if !capture.evidence.original_losses.is_empty() {
                media.selection = Some(RecoverySelection {
                    omitted: capture
                        .evidence
                        .original_losses
                        .iter()
                        .map(|loss| loss.sequence)
                        .collect(),
                    full_copy: false,
                });
            }
            self.pending_media(media, &dir, &capture, budget, may_recover)?
        };
        if let Some(observation) = initial
            .as_ref()
            .and_then(|decision| decision.observation.as_ref())
        {
            observation.restore(&registration, &mut capture, media.selection.as_ref())?;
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
            media,
            initial,
            undo,
        })))
    }

    fn full_copy(
        &self,
        dir: &Path,
        registration: &Registration,
        observed: &media::Verified,
    ) -> Result<Option<(MediaRef, PathBuf, media::Verified)>> {
        if observed.evidence.original_losses.is_empty() || !complete_generation(&observed.evidence)
        {
            return Ok(None);
        }
        let (mut full, _) = media::inspect_with(self, registration, Inspection::FullCopy)?;
        if !complete_generation(&full.evidence)
            || (full.evidence.generation, full.evidence.digest)
                != (observed.evidence.generation, observed.evidence.digest)
        {
            return Err(Error::Unknown(
                "recovery journal changed during verification",
            ));
        }
        full.evidence
            .original_losses
            .clone_from(&observed.evidence.original_losses);
        let mut media = MediaRef::new(registration, &full.evidence, None);
        media.selection = Some(RecoverySelection {
            omitted: Vec::new(),
            full_copy: true,
        });
        for repair in std::iter::once(None).chain((1..=MAX_REPAIR_INDEX).map(Some)) {
            media.repair = repair;
            let path = dir.join(media.filename());
            if exists_as_file(&path)?
                && matches!(
                    media::verify(self, registration, &full, &path)?,
                    RecoveredIntegrity::Verified
                )
            {
                check_salvage_receipts(&media, &full.evidence, self.decision_payload_limit())?;
                return Ok(Some((media, path, full)));
            }
        }
        Ok(None)
    }

    fn decision_payload_limit(&self) -> usize {
        #[cfg(test)]
        let limit = self.hooks.decision_payload_limit().min(MAX_PAYLOAD);
        #[cfg(not(test))]
        let limit = MAX_PAYLOAD;
        limit
    }

    fn pending_media(
        &self,
        mut media: MediaRef,
        dir: &Path,
        capture: &media::Verified,
        budget: DirectoryBudget,
        may_recover: bool,
    ) -> Result<(MediaRef, PathBuf)> {
        let mut free = None;
        let mut damage = None;
        // The canonical name remains first. Reuse an existing verified
        // alternative before filling a hole left by an outside change.
        for repair in std::iter::once(None).chain((1..=MAX_REPAIR_INDEX).map(Some)) {
            media.repair = repair;
            let path = dir.join(media.filename());
            if !exists_as_file(&path)? {
                free.get_or_insert(repair);
                continue;
            }
            match media::verify(self, &media.registration, capture, &path)? {
                RecoveredIntegrity::Verified => {
                    check_salvage_receipts(
                        &media,
                        &capture.evidence,
                        self.decision_payload_limit(),
                    )?;
                    return Ok((media, path));
                }
                RecoveredIntegrity::Damaged(reason) => {
                    damage.get_or_insert(reason);
                }
            }
        }
        if !may_recover {
            return Err(damage.map_or(Error::Conflict, Error::Invalid));
        }

        media.repair = free.ok_or(Error::Invalid("recovered media repair limit"))?;
        if media.is_alternate() {
            require_repair_slot(dir, &media)?;
        }
        check_salvage_receipts(&media, &capture.evidence, self.decision_payload_limit())?;
        let path = dir.join(media.filename());
        budget.require_recovery_headroom()?;
        self.reconstruct(dir, &media.registration, capture, &path)?;
        // A visible new publication with failed verification I/O needs a
        // fresh scan. A confirmed content failure is still an integrity error.
        let integrity = media::verify(self, &media.registration, capture, &path).map_err(
            |error| match error {
                Error::Io(_) => Error::Unknown("published recovered media verification"),
                error => error,
            },
        )?;
        require_verified(integrity)?;
        self.hooks
            .check(Point::Recovered)
            .map_err(|_| Error::Unknown("recovered media acknowledgment"))?;
        Ok((media, path))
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
        verified: &Reconciled,
        operation: u128,
        choice: Choice,
        generation: u64,
        parent: Option<u128>,
    ) -> Result<Receipt> {
        let offer = &verified.offer;
        self.require_unused_operation(offer.registration.take, operation)?;
        let dir = self.directory(offer.registration.take)?;
        let decision = Decision {
            media: verified.media.clone(),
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

fn complete_generation(evidence: &Evidence) -> bool {
    matches!(evidence.status, Status::Closed { .. }) && evidence.damaged_at.is_none()
}

fn require_repair_slot(dir: &Path, media: &MediaRef) -> Result<()> {
    let prefix = format!("{}-", media.file_prefix());
    let mut existing = 0;
    DirectoryBudget::read(dir, |entry| {
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(&prefix) && name.ends_with(".wav"))
        {
            existing += 1;
        }
        Ok(())
    })?;
    if existing >= usize::from(MAX_REPAIR_INDEX) {
        Err(Error::Invalid("recovered media repair limit"))
    } else {
        Ok(())
    }
}

fn check_salvage_receipts(media: &MediaRef, evidence: &Evidence, limit: usize) -> Result<()> {
    if media.selection.is_none() {
        return Ok(());
    }
    let check = |decision: &Decision| {
        check_payload_size(decision, limit)
            .map_err(|_| Error::Invalid("recovery decision payload limit"))
    };
    for choice in [Choice::Attach, Choice::Unplace, Choice::Discard] {
        check(&Decision {
            media: media.clone(),
            generation: 1,
            operation: u128::MAX,
            choice,
            parent: None,
            observation: Some(ReceiptObservation::new(evidence)),
        })?;
    }
    check(&Decision {
        media: media.clone(),
        generation: 2,
        operation: u128::MAX,
        choice: Choice::Undo,
        parent: Some(u128::MAX - 1),
        observation: None,
    })
}

fn require_verified(integrity: RecoveredIntegrity) -> Result<()> {
    match integrity {
        RecoveredIntegrity::Verified => Ok(()),
        RecoveredIntegrity::Damaged(reason) => Err(Error::Invalid(reason)),
    }
}

fn validate_decisions(initial: Option<&Decision>, undo: Option<&Decision>) -> Result<()> {
    if let Some(first) = initial
        && (first.generation != 1
            || first.parent.is_some()
            || first.observation.is_none()
            || first.choice == Choice::Undo)
    {
        return Err(Error::Invalid("initial decision identity or generation"));
    }
    if let Some(undo) = undo {
        let first = initial.ok_or(Error::Invalid("undo has no attachment"))?;
        if undo.media != first.media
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Finish, Format, Lineage, media::Journal, temp::Temp};

    #[test]
    fn oversized_salvage_observation_refuses_before_creating_a_wav_or_decision() {
        let temp = Temp::new();
        let reg = Registration {
            lineage: Lineage::Unsaved(3),
            take: 11,
            source: 22,
            epoch: 7,
            rate: 48_000,
            inputs: vec![0],
            format: Format::Float32Le,
            offset: 0,
            placement: 0,
            correction: 0,
            segment_frames: 512,
        };
        let store = Store::new(temp.path(), reg.lineage);
        let dir = store.directory(reg.take).unwrap();
        let custody = store.register(&reg).unwrap();
        let mut journal = Journal::new(store.clone(), reg.clone(), dir.clone());
        journal.begin(0).unwrap();
        journal.frames(0, 256, &[0.125; 256]).unwrap();
        journal.finish(256, Finish::Stopped).unwrap();
        drop(custody);
        let _custody = store.lock().unwrap();
        let (mut capture, budget) = media::inspect(&store, &reg).unwrap();
        capture.evidence.unverified = (1..=30_000)
            .map(|segment| Unverified {
                segment,
                bytes: 56..(1_000_000_000 + u64::from(segment)),
            })
            .collect();
        capture.evidence.uncertain_bytes = capture
            .evidence
            .unverified
            .iter()
            .map(|tail| tail.bytes.end - tail.bytes.start)
            .sum();
        let mut reference = MediaRef::new(&reg, &capture.evidence, None);
        reference.selection = Some(RecoverySelection {
            omitted: vec![1],
            full_copy: false,
        });

        let names = || -> std::collections::BTreeSet<_> {
            fs::read_dir(&dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect()
        };
        let original = names();
        assert!(matches!(
            store.pending_media(reference, &dir, &capture, budget, true),
            Err(Error::Invalid("recovery decision payload limit"))
        ));
        assert_eq!(names(), original);
    }

    struct DecisionBudget(usize);

    impl crate::Hooks for DecisionBudget {
        fn decision_payload_limit(&self) -> usize {
            self.0
        }
    }

    fn salvage_fixture() -> (Temp, Store, Registration) {
        let temp = Temp::new();
        let reg = Registration {
            lineage: Lineage::Unsaved(3),
            take: 11,
            source: 22,
            epoch: 7,
            rate: 48_000,
            inputs: vec![0],
            format: Format::Float32Le,
            offset: 0,
            placement: 0,
            correction: 0,
            segment_frames: 2,
        };
        let store = Store::new(temp.path(), reg.lineage);
        let custody = store.register(&reg).unwrap();
        let dir = store.directory(reg.take).unwrap();
        let mut journal = Journal::new(store.clone(), reg.clone(), dir.clone());
        journal.begin(0).unwrap();
        journal.frames(0, 2, &[0.125, -0.5]).unwrap();
        journal.frames(2, 2, &[0.25, 0.5]).unwrap();
        journal.gap(4, 1).unwrap();
        journal.frames(5, 2, &[0.75, -0.25]).unwrap();
        journal.finish(7, Finish::Stopped).unwrap();
        let original = dir.join("s-1.wav");
        let mut damaged = fs::read(&original).unwrap();
        damaged[56] ^= 1;
        fs::write(original, damaged).unwrap();
        drop(custody);
        (temp, store, reg)
    }

    fn pending_offer(store: &Store, take: u128) -> Offer {
        let Scan::Pending(offer) = store.scan(take).unwrap() else {
            panic!("expected an offer for the surviving Audio records");
        };
        offer
    }

    #[test]
    fn actual_salvage_receipts_fit_exact_budget_and_refuse_one_byte_less() {
        let mut worst = 0;
        for choice in [Choice::Attach, Choice::Unplace, Choice::Discard] {
            let (_temp, store, reg) = salvage_fixture();
            let offer = pending_offer(&store, reg.take);
            let attached = store.decide(&offer, u128::MAX, choice).unwrap();
            let dir = store.directory(reg.take).unwrap();
            worst = worst.max(fs::read(dir.join("d-1")).unwrap().len() - 16);
            if choice == Choice::Attach {
                store.undo(&attached, u128::MAX - 1).unwrap();
                worst = worst.max(fs::read(dir.join("d-2")).unwrap().len() - 16);
            }
        }

        println!("Maximum persisted initial/Undo payload: {worst} bytes");

        let (temp, store, reg) = salvage_fixture();
        let dir = store.directory(reg.take).unwrap();
        let inventory = || -> std::collections::BTreeMap<_, _> {
            fs::read_dir(&dir)
                .unwrap()
                .map(|entry| {
                    let entry = entry.unwrap();
                    (entry.file_name(), fs::read(entry.path()).unwrap())
                })
                .collect()
        };
        let before = inventory();
        let short = Store::new(temp.path(), reg.lineage).with_hooks(DecisionBudget(worst - 1));
        assert!(matches!(
            short.scan(reg.take),
            Err(Error::Invalid("recovery decision payload limit"))
        ));
        assert_eq!(inventory(), before);

        let exact = Store::new(temp.path(), reg.lineage).with_hooks(DecisionBudget(worst));
        let offer = pending_offer(&exact, reg.take);
        assert_eq!(
            offer
                .evidence
                .extents
                .iter()
                .map(|span| (span.device.clone(), span.file.clone()))
                .collect::<Vec<_>>(),
            [(0..2, Some(0..2)), (2..5, None), (5..7, Some(2..4))]
        );
        assert_eq!(offer.evidence.original_losses[0].device, 2..4);
        let samples = [0.125_f32, -0.5, 0.75, -0.25];
        let expected: Vec<_> = samples.into_iter().flat_map(f32::to_le_bytes).collect();
        assert_eq!(fs::read(&offer.path).unwrap()[56..], expected);
        let attached = exact.decide(&offer, u128::MAX, Choice::Attach).unwrap();
        let undone = exact.undo(&attached, u128::MAX - 1).unwrap();
        let reopened = Store::new(temp.path(), reg.lineage).with_hooks(DecisionBudget(worst));
        assert_eq!(
            reopened.decide(&offer, u128::MAX, Choice::Attach).unwrap(),
            attached
        );
        assert_eq!(reopened.undo(&attached, u128::MAX - 1).unwrap(), undone);
        assert_eq!(reopened.scan(reg.take).unwrap(), Scan::Resolved(undone));
    }
}
