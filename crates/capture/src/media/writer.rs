use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom};
use std::path::PathBuf;

use crate::disk::{close, sync_directory, write_all};
use crate::{CapacityKind, Error, Finish, Point, Registration, Result, Store};

use super::wav::{self, HEADER_BYTES};
use super::{
    Audio, Event, MAX_READ_FRAMES, Progress, Stats, checksum, end_frame, progress_path,
    segment_path,
};

pub(crate) struct Journal {
    store: Store,
    reg: Registration,
    dir: PathBuf,
    sequence: u64,
    record_limit: u64,
    wav_frame_limit: u64,
    digest: u32,
    origin: Option<u64>,
    next_device: Option<u64>,
    segment: Option<Segment>,
    stats: Stats,
}

struct Segment {
    file: File,
    index: u32,
    frames: u32,
}

impl Journal {
    pub(crate) fn new(store: Store, reg: Registration, dir: PathBuf) -> Self {
        let record_limit = store.record_limit();
        // Direct journal callers provide a validated registration, as does arm.
        let wav_frame_limit = store.wav_frame_limit(&reg);
        Self {
            dir,
            store,
            reg,
            sequence: 0,
            record_limit,
            wav_frame_limit,
            digest: 0,
            origin: None,
            next_device: None,
            segment: None,
            stats: Stats::default(),
        }
    }

    pub(crate) fn checked_end(&self) -> Option<u64> {
        self.next_device
    }

    pub(crate) fn checkpoint_room(
        &self,
        checkpoint: usize,
    ) -> Result<std::result::Result<usize, CapacityKind>> {
        if self.sequence >= self.record_limit - 1 {
            return Ok(Err(CapacityKind::Journal));
        }
        let room = self.timeline_room()?;
        if room == 0 {
            return Ok(Err(CapacityKind::Timeline));
        }
        let wav_room = self.wav_frame_limit - self.stats.confirmed_frames;
        if wav_room == 0 {
            return Ok(Err(CapacityKind::RecoveredWav));
        }
        let used = self.segment.as_ref().map_or(0, |segment| segment.frames);
        let segment_room = self.reg.segment_frames - (used % self.reg.segment_frames);
        Ok(Ok((checkpoint as u64)
            .min(room)
            .min(wav_room)
            .min(u64::from(segment_room)) as usize))
    }

    pub(crate) fn gap_limit(&self, frames: u64) -> Result<Option<CapacityKind>> {
        if self.sequence >= self.record_limit - 1 {
            return Ok(Some(CapacityKind::Journal));
        }
        Ok((frames > self.timeline_room()?).then_some(CapacityKind::Timeline))
    }

    fn timeline_room(&self) -> Result<u64> {
        let origin = self.origin.ok_or(Error::Invalid("capture before origin"))?;
        let end = self
            .next_device
            .ok_or(Error::Invalid("missing device progress"))?;
        self.reg.timeline_room(origin, end)
    }

    pub(crate) fn begin(&mut self, first: u64) -> Result<()> {
        self.reg.position(first, first)?;
        if self.sequence != 0 {
            return Err(Error::Invalid("repeated capture origin"));
        }
        self.publish(Event::Origin(first))?;
        self.origin = Some(first);
        self.next_device = Some(first);
        self.store.hooks.check(Point::Origin)?;
        Ok(())
    }

    pub(crate) fn frames(&mut self, first: u64, count: usize, samples: &[f32]) -> Result<()> {
        if count == 0
            || count > MAX_READ_FRAMES
            || count.checked_mul(self.reg.inputs.len()) != Some(samples.len())
        {
            return Err(Error::Invalid(
                "bounded complete interleaved frames required",
            ));
        }
        let count = u32::try_from(count).map_err(|_| Error::Invalid("capture count"))?;
        let end = self.validate_span(first, u64::from(count))?;
        // The narrow fixture exports one playable WAV for each take.
        let attempted = self
            .stats
            .attempted_frames
            .checked_add(u64::from(count))
            .ok_or(Error::Invalid("capture frame overflow"))?;
        if attempted > self.wav_frame_limit {
            return Err(Error::Invalid("WAV exceeds RIFF limit"));
        }

        let mut left = count;
        let mut samples = samples;
        while left > 0 {
            if self.sequence >= self.record_limit - 1 {
                return Err(Error::Invalid("progress record limit"));
            }
            self.open_segment()?;
            let segment = self
                .segment
                .as_mut()
                .ok_or(Error::Invalid("missing media segment"))?;
            let frames = left.min(self.reg.segment_frames - segment.frames);
            let samples_here = frames as usize * self.reg.inputs.len();
            let (here, rest) = samples.split_at(samples_here);
            let mut payload = Vec::with_capacity(samples_here * 4);
            for sample in here {
                payload.extend_from_slice(&sample.to_le_bytes());
            }
            let bytes = frames
                .checked_mul(self.reg.width())
                .ok_or(Error::Invalid("capture byte overflow"))?;
            let first = self
                .next_device
                .ok_or(Error::Invalid("media before origin"))?;
            let audio = Audio {
                first,
                frames,
                segment: segment.index,
                offset: segment.frames,
                bytes,
                crc: crc32fast::hash(&payload),
            };

            self.stats.attempted_frames += u64::from(frames);
            write_all(
                &mut segment.file,
                &payload,
                Some(self.store.hooks.as_ref()),
                &mut self.stats.written_bytes,
            )?;
            self.store.hooks.check(Point::MediaSync)?;
            segment.file.sync_all()?;
            // A new segment must have its directory entry synchronized
            // before a journal record is allowed to reference it.
            if segment.frames == 0 {
                sync_directory(&self.dir)?;
            }
            self.stats.sync_confirmed_frames += u64::from(frames);
            segment.frames += frames;

            self.publish(Event::Audio(audio))?;
            self.stats.confirmed_frames += u64::from(frames);
            self.next_device = Some(end_frame(first, u64::from(frames))?);
            left -= frames;
            samples = rest;
        }
        debug_assert_eq!(self.next_device, Some(end));
        Ok(())
    }

    pub(crate) fn gap(&mut self, first: u64, frames: u64) -> Result<()> {
        let end = self.validate_span(first, frames)?;
        if self.sequence >= self.record_limit - 1 {
            return Err(Error::Invalid("progress record limit"));
        }
        self.publish(Event::Gap { first, frames })?;
        self.next_device = Some(end);
        Ok(())
    }

    pub(crate) fn finish(&mut self, at: u64, reason: Finish) -> Result<()> {
        if self.next_device != Some(at) {
            return Err(Error::Invalid("end disagrees with device progress"));
        }
        self.seal()?;
        self.publish(Event::Closed { at, reason })
    }

    pub(crate) fn cancel(&mut self) -> Result<()> {
        if self.sequence != 0 {
            return Err(Error::Invalid("cannot cancel a started take"));
        }
        self.publish(Event::Cancelled)
    }

    pub(crate) fn abort(&mut self) -> Result<()> {
        if let Some(segment) = self.segment.take() {
            close_segment(&self.store, segment.file)?;
        }
        Ok(())
    }

    pub(crate) fn stats(&self) -> Stats {
        self.stats
    }

    fn validate_span(&self, first: u64, frames: u64) -> Result<u64> {
        if Some(first) != self.next_device {
            return Err(Error::Invalid("capture extent out of order"));
        }
        let end = end_frame(first, frames)?;
        let origin = self.origin.ok_or(Error::Invalid("capture before origin"))?;
        self.reg.position(origin, end)?;
        Ok(end)
    }

    fn publish(&mut self, event: Event) -> Result<()> {
        if self.sequence >= self.record_limit {
            return Err(Error::Invalid("progress record limit"));
        }
        let kind = event.record();
        let value = Progress {
            sequence: self.sequence,
            take: self.reg.take,
            source: self.reg.source,
            registration: checksum(&self.reg)?,
            previous: self.digest,
            event,
        };
        let digest = checksum(&value)?;
        self.store
            .publish(&progress_path(&self.dir, self.sequence), kind, &value)?;
        self.digest = digest;
        self.sequence += 1;
        Ok(())
    }

    fn open_segment(&mut self) -> Result<()> {
        if let Some(segment) = &self.segment {
            if segment.frames < self.reg.segment_frames {
                return Ok(());
            }
            self.store.hooks.check(Point::BeforeRollover)?;
            self.seal()?;
            self.stats.rollovers += 1;
            self.store.hooks.check(Point::Rollover)?;
        }

        self.store.hooks.check(Point::MediaCreate)?;
        let index = self.stats.rollovers;
        let header = wav::header(&self.reg, 0)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(segment_path(&self.dir, index))?;
        if let Err(error) = write_all(&mut file, &header, None, &mut 0) {
            return Err(close_segment(&self.store, file).err().unwrap_or(error));
        }
        self.segment = Some(Segment {
            file,
            index,
            frames: 0,
        });
        Ok(())
    }

    pub(crate) fn seal(&mut self) -> Result<()> {
        let Some(mut segment) = self.segment.take() else {
            return Ok(());
        };
        let finalization = (|| {
            let header = wav::header(&self.reg, u64::from(segment.frames))?;
            let expected = HEADER_BYTES + u64::from(segment.frames) * u64::from(self.reg.width());
            if segment.file.metadata()?.len() != expected {
                return Err(Error::Invalid("segment length changed before close"));
            }
            segment.file.seek(SeekFrom::Start(0))?;
            write_all(&mut segment.file, &header, None, &mut 0)?;
            self.store.hooks.check(Point::MediaSync)?;
            segment.file.sync_all()?;
            Ok(())
        })();
        finalization.and(close_segment(&self.store, segment.file))
    }
}

fn close_segment(store: &Store, file: File) -> Result<()> {
    // Fault injection simulates a failed acknowledgement. The real file
    // descriptor is consumed exactly once, including on an injected error.
    let injected = store.hooks.check(Point::MediaClose).map_err(Error::from);
    injected.and(close(file))
}
