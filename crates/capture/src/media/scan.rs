use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions, read_dir};
use std::io::{ErrorKind, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use crate::disk::{checked_file, close, read_exact, write_all};
use crate::{Error, Registration, Result, Store};

use super::wav::{self, HEADER_BYTES};
use super::{
    Audio, Event, Evidence, Extent, MAX_READ_FRAMES, MAX_RECORDS, Progress, Status, Unverified,
    checksum, end_frame, extent, progress_path, segment_path,
};

pub(crate) fn recover(
    store: &Store,
    reg: &Registration,
    capture: &Verified,
    path: &Path,
) -> Result<()> {
    let dir = store.directory(reg.take);
    let header = wav::header(reg, capture.file_frames)?;
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = (|| {
        let mut bytes = 0;
        write_all(&mut file, &header, None, &mut bytes)?;
        for &audio in &capture.chunks {
            let payload = read_audio(&dir, reg, audio)?;
            write_all(&mut file, &payload, None, &mut bytes)?;
        }
        file.sync_all()?;
        Ok(())
    })();
    result.and(close(file))
}

pub(crate) fn verify(
    store: &Store,
    reg: &Registration,
    capture: &Verified,
    path: &Path,
) -> Result<()> {
    let expected = wav::header(reg, capture.file_frames)?;
    let mut file = checked_file(OpenOptions::new().read(true), path)?;
    let metadata = file.metadata()?;
    if capture
        .original_inodes
        .contains(&(metadata.dev(), metadata.ino()))
    {
        return Err(Error::Invalid("recovered media aliases an original"));
    }
    let len = HEADER_BYTES + capture.file_frames * u64::from(reg.width());
    let mut header = [0; HEADER_BYTES as usize];
    read_exact(&mut file, &mut header)?;
    if header != expected || metadata.len() != len {
        return Err(Error::Invalid("recovered WAV header or size changed"));
    }
    for &audio in &capture.chunks {
        read_payload(&mut file, audio)?;
    }
    close(file)?;
    store.reconcile(path)
}

/// Verified plan for one operation. Use only under the custody held during
/// inspection so the inspected generation and its dependencies stay stable.
pub(crate) struct Verified {
    pub(crate) evidence: Evidence,
    // Preserve the actual end even if damage beyond this prefix makes the
    // current scan incomplete. A historical receipt must match that end.
    journal_status: Status,
    chunks: Vec<Audio>,
    file_frames: u64,
    next_device: Option<u64>,
    confirmed: BTreeMap<u32, u32>,
    original_inodes: BTreeSet<(u64, u64)>,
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
                damaged_at: None,
            },
            chunks: Vec::new(),
            file_frames: 0,
            next_device: None,
            confirmed: BTreeMap::new(),
            original_inodes: BTreeSet::new(),
        }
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
        let expected = match self.chunks.last() {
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

    fn apply_event(
        &mut self,
        store: &Store,
        reg: &Registration,
        dir: &Path,
        record_path: &Path,
        event: Event,
    ) -> Result<()> {
        if self.journal_status != Status::Interrupted {
            return Err(Error::Invalid("progress after terminal record"));
        }
        match event {
            Event::Origin(first) if self.evidence.generation == 0 => {
                reg.position(first, first)?;
                store.reconcile(record_path)?;
                self.evidence.origin = Some(first);
                self.next_device = Some(first);
            }
            Event::Audio(audio) => {
                let segment_frames = self.check_audio(reg, audio)?;
                let span = self.validate_extent(reg, audio.first, u64::from(audio.frames), true)?;
                let file_frames = span
                    .file
                    .as_ref()
                    .ok_or(Error::Invalid("missing recovered file range"))?
                    .end;
                wav::header(reg, file_frames)?;
                read_audio(dir, reg, audio)?;
                store.reconcile(&segment_path(dir, audio.segment))?;
                store.reconcile(record_path)?;
                self.note_extent(span);
                self.file_frames = file_frames;
                self.confirmed.insert(audio.segment, segment_frames);
                self.chunks.push(audio);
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
            _ => return Err(Error::Invalid("invalid capture state transition")),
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
}

impl Inventory {
    fn read(dir: &Path) -> Result<Self> {
        let mut result = Self {
            last_record: None,
            segments: BTreeMap::new(),
            inodes: BTreeSet::new(),
        };
        // Include room for an unacknowledged segment and staging records,
        // and cap the search even if the directory contains unrelated files.
        for (index, entry) in read_dir(dir)?.enumerate() {
            if index >= 2 * MAX_RECORDS as usize + 8 {
                return Err(Error::Invalid("capture directory entry limit"));
            }
            let entry = entry?;
            let name = entry.file_name();
            if name.as_encoded_bytes().starts_with(b"d-") && name != "d-1" && name != "d-2" {
                return Err(Error::Invalid("unsupported decision generation"));
            }
            let Some(name) = name.to_str() else { continue };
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
                if !result.inodes.insert((metadata.dev(), metadata.ino())) {
                    return Err(Error::Invalid("original media segments share an inode"));
                }
                result.segments.insert(segment as u32, metadata.len());
            }
        }
        Ok(result)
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

pub(crate) fn inspect(store: &Store, reg: &Registration) -> Result<Verified> {
    let dir = store.directory(reg.take);
    let inventory = Inventory::read(&dir)?;
    let mut verified = Verified::new();
    let registration = checksum(reg)?;
    if let Some(last) = inventory.last_record {
        for sequence in 0..=last {
            let path = progress_path(&dir, sequence);
            let accepted = (|| {
                let record = store.read_record::<Progress>(&path)?;
                if record.take != reg.take
                    || record.source != reg.source
                    || record.registration != registration
                {
                    return Err(Error::Conflict);
                }
                if record.sequence != sequence || record.previous != verified.evidence.digest {
                    return Err(Error::Invalid("discontinuous progress journal"));
                }
                let digest = checksum(&record)?;
                verified.apply_event(store, reg, &dir, &path, record.event)?;
                verified.evidence.digest = digest;
                verified.evidence.generation += 1;
                Ok(())
            })();
            match accepted {
                Ok(()) => {}
                Err(error) if damaged(&error) => {
                    verified.evidence.damaged_at = Some(sequence);
                    break;
                }
                Err(error) => return Err(error),
            }
        }
    }
    verified.evidence.status = verified.status_at(verified.evidence.damaged_at);
    verified.note_tail(reg, inventory.segments)?;
    verified.original_inodes = inventory.inodes;
    Ok(verified)
}

fn damaged(error: &Error) -> bool {
    match error {
        Error::Invalid(_) => true,
        Error::Io(error) => matches!(error.kind(), ErrorKind::NotFound | ErrorKind::UnexpectedEof),
        _ => false,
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
        let mut writer = Journal::new(store.clone(), reg.clone());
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
        let dir = store.directory(reg.take);
        let segment = dir.join("s-0.wav");
        let mut corrupted = fs::read(&segment).unwrap();
        corrupted[71] ^= 0x80;
        fs::write(&segment, &corrupted).unwrap();

        let capture = inspect(&store, &reg).unwrap();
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
            let segment = store.directory(reg.take).join("s-0.wav");
            let mut corrupted = fs::read(&segment).unwrap();
            let expected_uncertain = if torn {
                corrupted.truncate(53);
                53
            } else {
                corrupted[20] = 1; // PCM integer instead of IEEE float.
                16
            };
            fs::write(&segment, &corrupted).unwrap();

            let evidence = inspect(&store, &reg).unwrap().evidence;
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
            let path = store.directory(reg.take).join("p-2");
            let mut record: Progress = store.read_record(&path).unwrap();
            if wrong_chain {
                record.previous ^= 1;
            } else if let Event::Audio(audio) = &mut record.event {
                audio.first = 1024; // Overlaps the first frame.
            } else {
                panic!("expected second frame record")
            }
            replace_record(&store, &path, &record);

            let evidence = inspect(&store, &reg).unwrap().evidence;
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
        let path = store.directory(reg.take).join("p-1");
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
        let evidence = inspect(&store, &reg).unwrap().evidence;
        assert_eq!(evidence.damaged_at, Some(1));
        assert_eq!(evidence.uncertain_bytes, 16);
        assert!(evidence.extents.is_empty());
    }

    #[test]
    fn sparse_tail_above_4_gib_is_never_promoted_to_audio() {
        let (_temp, store, reg) = fixture();
        let _custody = store.register(&reg).unwrap();
        two_frames(&store, &reg);
        let dir = store.directory(reg.take);
        let path = dir.join("s-0.wav");
        let raw_len = 4_294_967_368;
        let sparse = OpenOptions::new().write(true).open(&path).unwrap();
        sparse.set_len(raw_len).unwrap();
        close(sparse).unwrap();

        let capture = inspect(&store, &reg).unwrap();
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
