use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, Metadata, OpenOptions, symlink_metadata};
use std::io::{ErrorKind, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use crate::disk::{
    DirectoryBudget, MEDIA_STAGE_FILE, checked_file, close, is_media_stage, read_exact, write_all,
};
use crate::{Error, Point, Registration, Result, Store};

use super::wav::{self, HEADER_BYTES};
use super::{
    Audio, Event, Evidence, Extent, MAX_READ_FRAMES, MAX_RECORDS, OriginalLoss, Progress, Status,
    Unverified, checksum, end_frame, extent, progress_path, segment_path,
};

pub(crate) fn recover(
    store: &Store,
    reg: &Registration,
    capture: &Verified,
    path: &Path,
) -> Result<()> {
    let dir = store.directory(reg.take)?;
    let header = wav::header(reg, capture.file_frames)?;
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = (|| {
        let mut bytes = 0;
        write_all(&mut file, &header, None, &mut bytes)?;
        for &audio in &capture.chunks {
            let expected = capture.original_segments.get(&audio.segment).copied();
            let OriginalAudio::Verified(payload) = read_known_audio(&dir, reg, audio, expected)?
            else {
                return Err(Error::Invalid(
                    "selected original payload is no longer available",
                ));
            };
            write_all(&mut file, &payload, None, &mut bytes)?;
        }
        file.sync_all()?;
        capture.recheck_originals(&dir)
    })();
    result.and(close(file))
}

/// The contents of a structurally admissible derived file.
pub(crate) enum RecoveredIntegrity {
    Verified,
    Damaged(&'static str),
}

pub(crate) fn verify(
    store: &Store,
    reg: &Registration,
    capture: &Verified,
    path: &Path,
) -> Result<RecoveredIntegrity> {
    let expected = wav::header(reg, capture.file_frames)?;
    store.hooks.check(Point::VerifyRecovered)?;
    capture.recheck_originals(&store.directory(reg.take)?)?;
    let mut file = checked_file(OpenOptions::new().read(true), path)?;
    let metadata = file.metadata()?;
    if capture
        .original_inodes
        .contains(&(metadata.dev(), metadata.ino()))
    {
        return Err(Error::Invalid("recovered media aliases an original"));
    }
    if metadata.nlink() != 1
        && (metadata.nlink() != 2 || !has_recovery_stage(&store.directory(reg.take)?, &metadata)?)
    {
        return Err(Error::Invalid("unexplained recovered media links"));
    }
    let integrity = (|| {
        let len = HEADER_BYTES + capture.file_frames * u64::from(reg.width());
        let mut header = [0; HEADER_BYTES as usize];
        if metadata.len() != len {
            return Ok(RecoveredIntegrity::Damaged(
                "recovered WAV header or size changed",
            ));
        }
        read_exact(&mut file, &mut header)?;
        if header != expected {
            return Ok(RecoveredIntegrity::Damaged(
                "recovered WAV header or size changed",
            ));
        }
        for &audio in &capture.chunks {
            match read_payload(&mut file, audio) {
                Ok(_) => {}
                Err(Error::Invalid(reason)) => return Ok(RecoveredIntegrity::Damaged(reason)),
                Err(error) => return Err(error),
            }
        }
        Ok(RecoveredIntegrity::Verified)
    })();
    let closed = close(file);
    let integrity = integrity?;
    closed?;
    if matches!(integrity, RecoveredIntegrity::Verified) {
        store.reconcile(path)?;
    }
    Ok(integrity)
}

fn has_recovery_stage(dir: &Path, recovered: &Metadata) -> Result<bool> {
    let mut matched = false;
    DirectoryBudget::read(dir, |entry| {
        if !matched
            && entry.file_name().to_str().is_some_and(is_media_stage)
            && entry.file_type()?.is_dir()
        {
            match symlink_metadata(entry.path().join(MEDIA_STAGE_FILE)) {
                Ok(stage) => {
                    matched = stage.is_file()
                        && stage.dev() == recovered.dev()
                        && stage.ino() == recovered.ino();
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    })?;
    Ok(matched)
}

#[derive(Clone, Copy)]
pub(crate) enum Inspection<'a> {
    Prefix,
    Pending,
    Frozen(&'a [u16]),
    FullCopy,
}

enum InspectionError {
    Journal(Error),
    Media(Error),
}

impl From<Error> for InspectionError {
    fn from(error: Error) -> Self {
        Self::Journal(error)
    }
}

/// Verified plan for one operation. Use only under the custody held during
/// inspection so the inspected generation and its dependencies stay stable.
pub(crate) struct Verified {
    pub(crate) evidence: Evidence,
    // Preserve the actual end even if damage beyond this prefix makes the
    // current scan incomplete. A historical receipt must match that end.
    journal_status: Status,
    chunks: Vec<Audio>,
    last_audio: Option<Audio>,
    audio_records: Vec<(u16, Audio)>,
    structural_frames: u64,
    file_frames: u64,
    next_device: Option<u64>,
    confirmed: BTreeMap<u32, u32>,
    original_inodes: BTreeSet<(u64, u64)>,
    original_segments: BTreeMap<u32, (u64, u64, u64)>,
    strict_originals: bool,
}

impl Verified {
    pub(crate) fn status_at(&self, damaged_at: Option<u64>) -> Status {
        if damaged_at.is_some() {
            Status::Interrupted
        } else {
            self.journal_status
        }
    }

    fn new() -> Self {
        Self {
            journal_status: Status::Interrupted,
            evidence: Evidence {
                origin: None,
                status: Status::Interrupted,
                extents: Vec::new(),
                generation: 0,
                digest: 0,
                uncertain_bytes: 0,
                segments: 0,
                unverified: Vec::new(),
                original_losses: Vec::new(),
                damaged_at: None,
            },
            chunks: Vec::new(),
            last_audio: None,
            audio_records: Vec::new(),
            structural_frames: 0,
            file_frames: 0,
            next_device: None,
            confirmed: BTreeMap::new(),
            original_inodes: BTreeSet::new(),
            original_segments: BTreeMap::new(),
            strict_originals: false,
        }
    }

    fn recheck_originals(&self, dir: &Path) -> Result<()> {
        if self.strict_originals {
            for (&segment, &identity) in &self.original_segments {
                let current = symlink_metadata(segment_path(dir, segment))?;
                if !current.is_file()
                    || current.nlink() != 1
                    || (current.dev(), current.ino(), current.nlink()) != identity
                {
                    return Err(Error::Invalid("original media identity or links changed"));
                }
            }
        }
        Ok(())
    }

    fn validate_extent(
        &self,
        reg: &Registration,
        first: u64,
        frames: u64,
        in_file: bool,
    ) -> Result<Extent> {
        if self.next_device != Some(first) {
            return Err(Error::Invalid("unordered recovery extent"));
        }
        let origin = self
            .evidence
            .origin
            .ok_or(Error::Invalid("extent before origin"))?;
        let file = if in_file {
            Some(self.file_frames..end_frame(self.file_frames, frames)?)
        } else {
            None
        };
        extent(reg, origin, first..end_frame(first, frames)?, file)
    }

    fn check_audio(&self, reg: &Registration, audio: Audio) -> Result<u32> {
        let position = (audio.segment, audio.offset);
        let expected = match self.last_audio {
            None => (0, 0),
            Some(last) => {
                let next_offset = last.offset + last.frames;
                if next_offset == reg.segment_frames {
                    (last.segment + 1, 0)
                } else {
                    (last.segment, next_offset)
                }
            }
        };
        let end = audio
            .offset
            .checked_add(audio.frames)
            .ok_or(Error::Invalid("segment frame offset overflow"))?;
        if position != expected
            || audio.frames == 0
            || audio.frames as usize > MAX_READ_FRAMES
            || end > reg.segment_frames
            || audio.frames.checked_mul(reg.width()) != Some(audio.bytes)
        {
            return Err(Error::Invalid("invalid segment range layout"));
        }
        Ok(end)
    }

    pub(crate) fn audio_losses(&self, sequences: &[u16]) -> Result<Vec<OriginalLoss>> {
        sequences
            .iter()
            .map(|&sequence| {
                let index = self
                    .audio_records
                    .binary_search_by_key(&sequence, |(ordinal, _)| *ordinal)
                    .map_err(|_| {
                        Error::Invalid("recovery selection references non-audio progress")
                    })?;
                let (_, audio) = self.audio_records[index];
                Ok(OriginalLoss {
                    sequence,
                    device: audio.first..end_frame(audio.first, u64::from(audio.frames))?,
                })
            })
            .collect()
    }

    pub(crate) fn structural_segment_frames(&self, segment: u32) -> u64 {
        u64::from(self.confirmed.get(&segment).copied().unwrap_or_default())
    }

    fn apply_event(
        &mut self,
        store: &Store,
        reg: &Registration,
        dir: &Path,
        record_path: &Path,
        record: Progress,
        mode: Inspection<'_>,
    ) -> std::result::Result<(), InspectionError> {
        let event = record.event;
        match event {
            Event::Origin(first) if self.evidence.generation == 0 => {
                reg.position(first, first)?;
                store.reconcile(record_path)?;
                self.evidence.origin = Some(first);
                self.next_device = Some(first);
            }
            Event::Audio(audio) => {
                let segment_frames = self.check_audio(reg, audio)?;
                self.validate_extent(reg, audio.first, u64::from(audio.frames), false)?;
                let structural_frames = end_frame(self.structural_frames, u64::from(audio.frames))?;
                wav::header(reg, structural_frames)?;
                let sequence = u16::try_from(record.sequence)
                    .map_err(|_| Error::Invalid("audio record sequence outside journal"))?;
                let original = segment_path(dir, audio.segment);
                let included = match mode {
                    Inspection::Prefix => {
                        read_audio(dir, reg, audio)?;
                        store.reconcile(&original)?;
                        true
                    }
                    Inspection::Pending | Inspection::Frozen(_) => {
                        if matches!(mode, Inspection::Frozen(omitted) if omitted.binary_search(&sequence).is_ok())
                        {
                            false
                        } else {
                            let expected = self.original_segments.get(&audio.segment).copied();
                            match read_known_audio(dir, reg, audio, expected)
                                .map_err(InspectionError::Media)?
                            {
                                OriginalAudio::Verified(_) => {
                                    store.reconcile(&original).map_err(InspectionError::Media)?;
                                    true
                                }
                                OriginalAudio::Missing if matches!(mode, Inspection::Pending) => {
                                    false
                                }
                                OriginalAudio::Missing => {
                                    return Err(InspectionError::Media(Error::Invalid(
                                        "selected original audio is unavailable",
                                    )));
                                }
                            }
                        }
                    }
                    Inspection::FullCopy => true,
                };
                let span =
                    self.validate_extent(reg, audio.first, u64::from(audio.frames), included)?;
                if let Some(file) = &span.file {
                    wav::header(reg, file.end)?;
                    self.file_frames = file.end;
                    self.chunks.push(audio);
                } else {
                    self.evidence.original_losses.push(OriginalLoss {
                        sequence,
                        device: span.device.clone(),
                    });
                }
                store.reconcile(record_path)?;
                self.note_extent(span);
                self.confirmed.insert(audio.segment, segment_frames);
                self.last_audio = Some(audio);
                self.structural_frames = structural_frames;
                if !matches!(mode, Inspection::Prefix) {
                    self.audio_records.push((sequence, audio));
                }
            }
            Event::Gap { first, frames } => {
                let span = self.validate_extent(reg, first, frames, false)?;
                store.reconcile(record_path)?;
                self.note_extent(span);
            }
            Event::Closed { at, reason } if self.next_device == Some(at) => {
                store.reconcile(record_path)?;
                self.journal_status = Status::Closed { at, reason };
            }
            Event::Cancelled if self.evidence.generation == 0 => {
                store.reconcile(record_path)?;
                self.journal_status = Status::Cancelled;
            }
            _ => return Err(Error::Invalid("invalid capture state transition").into()),
        }
        Ok(())
    }

    fn note_extent(&mut self, extent: Extent) {
        self.next_device = Some(extent.device.end);
        if let Some(last) = self.evidence.extents.last_mut()
            && last.device.end == extent.device.start
            && last.file.as_ref().map(|file| file.end)
                == extent.file.as_ref().map(|file| file.start)
        {
            last.device.end = extent.device.end;
            last.source.end = extent.source.end;
            last.project.end = extent.project.end;
            if let (Some(last), Some(extent)) = (&mut last.file, extent.file) {
                last.end = extent.end;
            }
        } else {
            self.evidence.extents.push(extent);
        }
    }

    fn note_tail(&mut self, reg: &Registration, segments: BTreeMap<u32, u64>) -> Result<()> {
        self.evidence.segments =
            u32::try_from(segments.len()).map_err(|_| Error::Invalid("segment count overflow"))?;
        for (segment, len) in segments {
            let frames = self.confirmed.get(&segment).copied().unwrap_or_default();
            let start = if len < HEADER_BYTES {
                0
            } else {
                HEADER_BYTES + u64::from(frames) * u64::from(reg.width())
            };
            if start < len {
                self.evidence.uncertain_bytes = self
                    .evidence
                    .uncertain_bytes
                    .checked_add(len - start)
                    .ok_or(Error::Invalid("uncertain media byte count overflow"))?;
                self.evidence.unverified.push(Unverified {
                    segment,
                    bytes: start..len,
                });
            }
        }
        Ok(())
    }
}

struct Inventory {
    last_record: Option<u64>,
    segments: BTreeMap<u32, u64>,
    inodes: BTreeSet<(u64, u64)>,
    segment_inodes: BTreeMap<u32, (u64, u64, u64)>,
}

impl Inventory {
    fn read(dir: &Path, strict_originals: bool) -> Result<(Self, DirectoryBudget)> {
        let mut result = Self {
            last_record: None,
            segments: BTreeMap::new(),
            inodes: BTreeSet::new(),
            segment_inodes: BTreeMap::new(),
        };
        let budget = DirectoryBudget::read(dir, |entry| {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                return Ok(());
            };
            if let Some(name) = name.strip_prefix("p-") {
                let sequence = decimal(name)?;
                if sequence >= MAX_RECORDS || !entry.file_type()?.is_file() {
                    return Err(Error::Invalid("invalid progress record path"));
                }
                result.last_record = result.last_record.max(Some(sequence));
            } else if let Some(name) = name.strip_prefix("s-").and_then(|n| n.strip_suffix(".wav"))
            {
                let segment = decimal(name)?;
                if segment >= MAX_RECORDS || !entry.file_type()?.is_file() {
                    return Err(Error::Invalid("invalid media segment path"));
                }
                let metadata = entry.metadata()?;
                if strict_originals && metadata.nlink() != 1 {
                    return Err(Error::Invalid("unexplained original media links"));
                }
                if !result.inodes.insert((metadata.dev(), metadata.ino())) {
                    return Err(Error::Invalid("original media segments share an inode"));
                }
                result.segments.insert(segment as u32, metadata.len());
                result.segment_inodes.insert(
                    segment as u32,
                    (metadata.dev(), metadata.ino(), metadata.nlink()),
                );
            }
            Ok(())
        })?;
        Ok((result, budget))
    }
}

fn decimal(name: &str) -> Result<u64> {
    let value = name
        .parse::<u64>()
        .map_err(|_| Error::Invalid("invalid capture filename"))?;
    if value.to_string() != name {
        return Err(Error::Invalid("noncanonical capture filename"));
    }
    Ok(value)
}

pub(crate) fn inspect(store: &Store, reg: &Registration) -> Result<(Verified, DirectoryBudget)> {
    inspect_with(store, reg, Inspection::Prefix)
}

pub(crate) fn inspect_with(
    store: &Store,
    reg: &Registration,
    mode: Inspection<'_>,
) -> Result<(Verified, DirectoryBudget)> {
    let dir = store.directory(reg.take)?;
    let strict_originals = !matches!(mode, Inspection::Prefix);
    let (inventory, budget) = Inventory::read(&dir, strict_originals)?;
    let mut verified = Verified::new();
    verified.strict_originals = strict_originals;
    verified.original_segments = inventory.segment_inodes;
    let registration = checksum(reg)?;
    if let Some(last) = inventory.last_record {
        for sequence in 0..=last {
            // Inventory already checked every progress name and type. Once
            // a terminal record is verified no later payload can belong to
            // this chain, even if it is an intact record from another take.
            if verified.journal_status != Status::Interrupted {
                verified.evidence.damaged_at = Some(sequence);
                break;
            }
            let path = progress_path(&dir, sequence);
            let accepted = (|| {
                let record = store.read_record::<Progress>(&path)?;
                if record.take != reg.take
                    || record.source != reg.source
                    || record.registration != registration
                {
                    return Err(Error::Conflict.into());
                }
                if record.sequence != sequence || record.previous != verified.evidence.digest {
                    return Err(Error::Invalid("discontinuous progress journal").into());
                }
                let digest = checksum(&record)?;
                verified.apply_event(store, reg, &dir, &path, record, mode)?;
                verified.evidence.digest = digest;
                verified.evidence.generation += 1;
                Ok(())
            })();
            match accepted {
                Ok(()) => {}
                Err(InspectionError::Journal(error)) if damaged(&error) => {
                    verified.evidence.damaged_at = Some(sequence);
                    break;
                }
                Err(InspectionError::Journal(error) | InspectionError::Media(error)) => {
                    return Err(error);
                }
            }
        }
    }
    verified.evidence.status = verified.status_at(verified.evidence.damaged_at);
    verified.note_tail(reg, inventory.segments)?;
    verified.original_inodes = inventory.inodes;
    Ok((verified, budget))
}

fn damaged(error: &Error) -> bool {
    match error {
        Error::Invalid(_) => true,
        Error::Io(error) => matches!(error.kind(), ErrorKind::NotFound | ErrorKind::UnexpectedEof),
        _ => false,
    }
}

enum OriginalAudio {
    Verified(Vec<u8>),
    Missing,
}

fn read_known_audio(
    dir: &Path,
    reg: &Registration,
    audio: Audio,
    expected: Option<(u64, u64, u64)>,
) -> Result<OriginalAudio> {
    let path = segment_path(dir, audio.segment);
    let mut file = match checked_file(OpenOptions::new().read(true), &path) {
        Ok(file) => file,
        Err(Error::Io(error)) if error.kind() == ErrorKind::NotFound && expected.is_none() => {
            return Ok(OriginalAudio::Missing);
        }
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    if metadata.nlink() != 1 || expected != Some((metadata.dev(), metadata.ino(), metadata.nlink()))
    {
        return Err(Error::Invalid("original media identity or links changed"));
    }
    let mut header = [0; HEADER_BYTES as usize];
    let payload = (|| {
        read_exact(&mut file, &mut header)?;
        wav::validate_layout(reg, &header)?;
        let offset = HEADER_BYTES + u64::from(audio.offset) * u64::from(reg.width());
        file.seek(SeekFrom::Start(offset))?;
        read_payload(&mut file, audio)
    })();
    match payload {
        Ok(bytes) => Ok(OriginalAudio::Verified(bytes)),
        Err(Error::Invalid(
            "truncated file" | "unexpected segment WAV layout" | "media payload checksum mismatch",
        )) => Ok(OriginalAudio::Missing),
        Err(error) => Err(error),
    }
}

fn read_audio(dir: &Path, reg: &Registration, audio: Audio) -> Result<Vec<u8>> {
    let mut file = checked_file(
        OpenOptions::new().read(true),
        &segment_path(dir, audio.segment),
    )?;
    let mut header = [0; HEADER_BYTES as usize];
    read_exact(&mut file, &mut header)?;
    wav::validate_layout(reg, &header)?;
    let offset = HEADER_BYTES + u64::from(audio.offset) * u64::from(reg.width());
    file.seek(SeekFrom::Start(offset))?;
    read_payload(&mut file, audio)
}

fn read_payload(file: &mut File, audio: Audio) -> Result<Vec<u8>> {
    // All callers derive this size from a checked progress record.
    let mut data = vec![0; audio.bytes as usize];
    read_exact(file, &mut data)?;
    if crc32fast::hash(&data) != audio.crc {
        return Err(Error::Invalid("media payload checksum mismatch"));
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::temp::Temp;
    use crate::{Finish, Format, Lineage};

    use super::*;
    use crate::media::Journal;

    fn fixture() -> (Temp, Store, Registration) {
        let temp = Temp::new();
        let reg = Registration {
            lineage: Lineage::Unsaved(777),
            take: 11,
            source: 12,
            epoch: 7,
            rate: 48_000,
            inputs: vec![1, 0],
            format: Format::Float32Le,
            offset: 256,
            placement: 48_000,
            correction: -96,
            segment_frames: 8_192,
        };
        let store = Store::new(temp.path(), reg.lineage);
        (temp, store, reg)
    }

    fn two_frames(store: &Store, reg: &Registration) {
        let mut writer = Journal::new(
            store.clone(),
            reg.clone(),
            store.directory(reg.take).unwrap(),
        );
        writer.begin(1024).unwrap();
        writer.frames(1024, 1, &[-0.375, 0.125]).unwrap();
        writer.frames(1025, 1, &[0.0, -0.0]).unwrap();
        writer.finish(1026, Finish::Stopped).unwrap();
    }

    fn replace_record(store: &Store, path: &Path, record: &Progress) {
        fs::remove_file(path).unwrap();
        store.publish(path, record.event.record(), record).unwrap();
    }

    #[test]
    fn corrupted_payload_excludes_last_range_and_close() {
        let (_temp, store, reg) = fixture();
        let _custody = store.register(&reg).unwrap();
        two_frames(&store, &reg);
        let dir = store.directory(reg.take).unwrap();
        let segment = dir.join("s-0.wav");
        let mut corrupted = fs::read(&segment).unwrap();
        corrupted[71] ^= 0x80;
        fs::write(&segment, &corrupted).unwrap();

        let (capture, _) = inspect(&store, &reg).unwrap();
        let evidence = &capture.evidence;
        assert_eq!(evidence.generation, 2);
        assert_eq!(evidence.damaged_at, Some(2));
        assert_eq!(evidence.status, Status::Interrupted);
        assert!(!evidence.is_complete());
        assert_eq!(evidence.extents.len(), 1);
        assert_eq!(evidence.extents[0].device, 1024..1025);
        assert_eq!(evidence.extents[0].source, 256..257);
        assert_eq!(evidence.extents[0].project, 48160..48161);
        assert_eq!(evidence.extents[0].file, Some(0..1));
        assert_eq!(
            evidence.unverified,
            [Unverified {
                segment: 0,
                bytes: 64..72
            }]
        );

        let path = dir.join("reconstructed.wav");
        recover(&store, &reg, &capture, &path).unwrap();
        verify(&store, &reg, &capture, &path).unwrap();
        let media = fs::read(path).unwrap();
        assert_eq!(media.len(), 64);
        assert_eq!(&media[56..], &[0, 0, 192, 190, 0, 0, 0, 62]);
        assert_eq!(fs::read(segment).unwrap(), corrupted);
    }

    #[test]
    fn torn_or_wrong_format_first_header_never_confirms_data() {
        for torn in [true, false] {
            let (_temp, store, reg) = fixture();
            let _custody = store.register(&reg).unwrap();
            two_frames(&store, &reg);
            let segment = store.directory(reg.take).unwrap().join("s-0.wav");
            let mut corrupted = fs::read(&segment).unwrap();
            let expected_uncertain = if torn {
                corrupted.truncate(53);
                53
            } else {
                corrupted[20] = 1; // PCM integer instead of IEEE float.
                16
            };
            fs::write(&segment, &corrupted).unwrap();

            let (capture, _) = inspect(&store, &reg).unwrap();
            let evidence = capture.evidence;
            assert_eq!(evidence.generation, 1);
            assert_eq!(evidence.damaged_at, Some(1));
            assert_eq!(evidence.status, Status::Interrupted);
            assert!(evidence.extents.is_empty());
            assert_eq!(evidence.uncertain_bytes, expected_uncertain);
            assert_eq!(fs::read(segment).unwrap(), corrupted);
        }
    }

    #[test]
    fn well_checksummed_records_must_continue_the_chain_and_extent() {
        for wrong_chain in [true, false] {
            let (_temp, store, reg) = fixture();
            let _custody = store.register(&reg).unwrap();
            two_frames(&store, &reg);
            let path = store.directory(reg.take).unwrap().join("p-2");
            let mut record: Progress = store.read_record(&path).unwrap();
            if wrong_chain {
                record.previous ^= 1;
            } else if let Event::Audio(audio) = &mut record.event {
                audio.first = 1024; // Overlaps the first frame.
            } else {
                panic!("expected second frame record")
            }
            replace_record(&store, &path, &record);

            let (capture, _) = inspect(&store, &reg).unwrap();
            let evidence = capture.evidence;
            assert_eq!(evidence.damaged_at, Some(2));
            assert_eq!(evidence.generation, 2);
            assert_eq!(evidence.extents[0].device, 1024..1025);
            assert_eq!(evidence.uncertain_bytes, 8);
        }
    }

    #[test]
    fn mismatched_identity_and_oversized_count_fail_before_using_payload() {
        let (_temp, store, reg) = fixture();
        let _custody = store.register(&reg).unwrap();
        two_frames(&store, &reg);
        let path = store.directory(reg.take).unwrap().join("p-1");
        let mut record: Progress = store.read_record(&path).unwrap();
        record.source = 999;
        replace_record(&store, &path, &record);
        assert!(matches!(inspect(&store, &reg), Err(Error::Conflict)));

        record.source = reg.source;
        if let Event::Audio(audio) = &mut record.event {
            audio.frames = 4_097;
            audio.bytes = 32_776;
        } else {
            panic!("expected audio record")
        }
        replace_record(&store, &path, &record);
        let (capture, _) = inspect(&store, &reg).unwrap();
        let evidence = capture.evidence;
        assert_eq!(evidence.damaged_at, Some(1));
        assert_eq!(evidence.uncertain_bytes, 16);
        assert!(evidence.extents.is_empty());
    }

    #[test]
    fn sparse_tail_above_4_gib_is_never_promoted_to_audio() {
        let (_temp, store, reg) = fixture();
        let _custody = store.register(&reg).unwrap();
        two_frames(&store, &reg);
        let dir = store.directory(reg.take).unwrap();
        let path = dir.join("s-0.wav");
        let raw_len = 4_294_967_368;
        let sparse = OpenOptions::new().write(true).open(&path).unwrap();
        sparse.set_len(raw_len).unwrap();
        close(sparse).unwrap();

        let (capture, _) = inspect(&store, &reg).unwrap();
        assert_eq!(capture.evidence.uncertain_bytes, 4_294_967_296);
        assert_eq!(
            capture.evidence.unverified,
            [Unverified {
                segment: 0,
                bytes: 72..raw_len
            }]
        );
        assert_eq!(capture.evidence.extents[0].file, Some(0..2));
        assert!(!capture.evidence.is_complete());
        let recovered = dir.join("reconstructed.wav");
        recover(&store, &reg, &capture, &recovered).unwrap();
        verify(&store, &reg, &capture, &recovered).unwrap();
        assert_eq!(fs::metadata(recovered).unwrap().len(), 72);
        assert_eq!(fs::metadata(path).unwrap().len(), raw_len);
    }
}
