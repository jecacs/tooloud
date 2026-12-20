//! Recorded and synthetic media placed on the timeline.
//!
//! A [`Source`] is immutable audio: an identity, a sample rate and a number of
//! frames. No edit changes a source. A [`SourceFrame`] counts the frames of
//! one source at its own rate, apart from the output frames of a performance,
//! and only [`Source::offset`] turns it into time. A [`Clip`] plays a
//! [`SourceRange`] of one source. Its [`Anchor`] says where the source's first frame sits: at a
//! position on the linear performance axis, so the clip follows tempo changes,
//! or at an elapsed time, so it keeps its time. Either way the source plays at
//! its own rate and is never stretched. Because the anchor places the source's
//! first frame rather than the clip's, the pieces of a split clip share one
//! anchor and continue each other exactly, whatever the tempo or the output
//! rate.
//!
//! A clip may also name the written [`Occurrence`] it belongs to, for example
//! the second pass of a repeated measure. The [`OccurrenceLink`] records where
//! the form placed that occurrence when the link was made, and the project is
//! valid only while the form still places it there. The link never moves the
//! clip: a form that removes or moves the occurrence needs the link resolved
//! first.

use std::sync::Arc;

use crate::{
    ClipId, ElapsedTime, Occurrence, PerformancePosition, SampleRate, SourceId, Timeline, TrackId,
    ValueError,
};

/// A frame of a source, counted from its first frame at the source's own
/// rate.
///
/// Source frames are a domain of their own: an
/// [`OutputFrame`](crate::OutputFrame) counts frames of the performance at
/// the output rate, whereas a source frame never changes with the tempo, the
/// output rate or the clip's anchor. [`Source::offset`] converts it into
/// time with the rate of its source.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SourceFrame(u64);

impl SourceFrame {
    /// Creates a source frame from its index.
    pub const fn new(frame: u64) -> Self {
        Self(frame)
    }

    /// Returns the frame index.
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Immutable audio: its identity, sample rate and length in frames.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Source {
    id: SourceId,
    rate: SampleRate,
    frames: u64,
}

impl Source {
    /// The most frames a source may hold, as many as an
    /// [`OutputFrame`](crate::OutputFrame) can count. At 192 kHz this is over
    /// a million years.
    pub const MAX_FRAMES: u64 = i64::MAX.unsigned_abs();

    /// Describes a source of `frames` frames at `rate`.
    ///
    /// Returns [`ValueError::EmptySource`] for no frames and
    /// [`ValueError::SourceTooLong`] past [`MAX_FRAMES`](Self::MAX_FRAMES).
    pub fn new(id: SourceId, rate: SampleRate, frames: u64) -> Result<Self, ValueError> {
        if frames == 0 {
            return Err(ValueError::EmptySource);
        }
        if frames > Self::MAX_FRAMES {
            return Err(ValueError::SourceTooLong(frames));
        }
        Ok(Self { id, rate, frames })
    }

    /// Returns the identity of the source.
    pub fn id(&self) -> SourceId {
        self.id
    }

    /// Returns the rate the source was recorded or generated at.
    pub fn rate(&self) -> SampleRate {
        self.rate
    }

    /// Returns the number of frames.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Returns how long after the source's first frame `frame` sounds,
    /// exactly, at the source's own rate.
    ///
    /// A clip's anchor places the first frame, so frame `f` of its source
    /// sounds at the anchor's elapsed time plus this offset, whatever the
    /// output rate.
    pub fn offset(&self, frame: SourceFrame) -> ElapsedTime {
        ElapsedTime::of_frames(frame.0.into(), self.rate)
    }
}

/// A half-open, nonempty range of source frames, from `start` up to but not
/// including `end`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SourceRange {
    start: SourceFrame,
    end: SourceFrame,
}

impl SourceRange {
    /// Creates the range `start..end`.
    ///
    /// Returns [`ValueError::EmptySourceRange`] unless `start` is below
    /// `end`. Whether the range fits its source is checked with the project.
    pub fn new(start: SourceFrame, end: SourceFrame) -> Result<Self, ValueError> {
        if start >= end {
            return Err(ValueError::EmptySourceRange { start, end });
        }
        Ok(Self { start, end })
    }

    /// Returns the first frame.
    pub fn start(&self) -> SourceFrame {
        self.start
    }

    /// Returns the exclusive end frame.
    pub fn end(&self) -> SourceFrame {
        self.end
    }

    /// Returns the number of frames.
    pub fn frames(&self) -> u64 {
        self.end.0 - self.start.0
    }

    /// Whether the range lies within a source of `frames` frames.
    pub(crate) fn fits(self, frames: u64) -> bool {
        self.end.0 <= frames
    }
}

/// Where the first frame of a clip's source sits on the timeline.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum Anchor {
    /// At a position on the linear performance axis. The source moves when
    /// the tempo before that position changes.
    Beat(PerformancePosition),
    /// At an elapsed time from the origin. The source keeps its time when
    /// the tempo changes.
    Elapsed(ElapsedTime),
}

/// The written occurrence a clip belongs to, with the position where the form
/// placed it when the link was made.
///
/// The link is valid only while the form still starts the occurrence there,
/// so a link cannot silently refer to another place in the music after the
/// form changes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct OccurrenceLink {
    occurrence: Occurrence,
    start: PerformancePosition,
}

impl OccurrenceLink {
    /// Links to an occurrence that starts at `start`. The project checks the
    /// start against its form.
    pub fn new(occurrence: Occurrence, start: PerformancePosition) -> Self {
        Self { occurrence, start }
    }

    /// Returns the occurrence.
    pub fn occurrence(&self) -> Occurrence {
        self.occurrence
    }

    /// Returns where the form placed the occurrence when the link was made.
    pub fn start(&self) -> PerformancePosition {
        self.start
    }

    /// Whether the form of `timeline` still starts the occurrence where the
    /// link says.
    pub(crate) fn holds(&self, timeline: &Timeline) -> bool {
        timeline.start_of(self.occurrence) == Some(self.start)
    }
}

/// A range of one source placed on the timeline.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Clip {
    id: ClipId,
    source: SourceId,
    range: SourceRange,
    anchor: Anchor,
    link: Option<OccurrenceLink>,
}

impl Clip {
    /// Places `range` of `source`, with the source's first frame at `anchor`.
    pub fn new(id: ClipId, source: SourceId, range: SourceRange, anchor: Anchor) -> Self {
        Self {
            id,
            source,
            range,
            anchor,
            link: None,
        }
    }

    /// Returns the same clip linked to a written occurrence.
    pub fn with_link(self, link: OccurrenceLink) -> Self {
        Self {
            link: Some(link),
            ..self
        }
    }

    /// Returns the same clip without a link to an occurrence. Its anchor and
    /// sound stay as they were.
    pub(crate) fn unlinked(&self) -> Self {
        Self {
            link: None,
            ..self.clone()
        }
    }

    /// Returns the identity of the clip.
    pub fn id(&self) -> ClipId {
        self.id
    }

    /// Returns the source the clip plays.
    pub fn source(&self) -> SourceId {
        self.source
    }

    /// Returns the frames of the source that the clip plays.
    pub fn range(&self) -> SourceRange {
        self.range
    }

    /// Returns where the source's first frame sits.
    pub fn anchor(&self) -> &Anchor {
        &self.anchor
    }

    /// Returns the written occurrence the clip belongs to, if any.
    pub fn link(&self) -> Option<OccurrenceLink> {
        self.link
    }

    /// Returns the two pieces of the clip split at source frame `at`: the
    /// clip itself up to `at`, and a piece with identity `piece` from `at`.
    /// Both keep the anchor and the link, so they continue each other.
    /// Returns `None` unless `at` lies strictly inside the range.
    pub(crate) fn split(&self, at: SourceFrame, piece: ClipId) -> Option<(Self, Self)> {
        let first = SourceRange::new(self.range.start, at).ok()?;
        let second = SourceRange::new(at, self.range.end).ok()?;
        Some((
            Self {
                range: first,
                ..self.clone()
            },
            Self {
                id: piece,
                range: second,
                ..self.clone()
            },
        ))
    }
}

/// An audio track: a lane of clips.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Track {
    id: TrackId,
    clips: Arc<[Clip]>,
}

impl Track {
    /// Creates a track with its clips in lane order.
    pub fn new(id: TrackId, clips: impl IntoIterator<Item = Clip>) -> Self {
        Self {
            id,
            clips: clips.into_iter().collect(),
        }
    }

    /// Returns the identity of the track.
    pub fn id(&self) -> TrackId {
        self.id
    }

    /// Returns the clips in lane order.
    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }
}

/// The sources and audio tracks of a project.
///
/// Cloning shares both lists. A project without media has none of either.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Media {
    sources: Arc<[Source]>,
    tracks: Arc<[Track]>,
}

impl Media {
    /// Collects sources and tracks. The project validates them together with
    /// its timeline.
    pub fn new(
        sources: impl IntoIterator<Item = Source>,
        tracks: impl IntoIterator<Item = Track>,
    ) -> Self {
        Self {
            sources: sources.into_iter().collect(),
            tracks: tracks.into_iter().collect(),
        }
    }

    /// Returns the sources.
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    /// Returns the audio tracks.
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Finds a source by identity.
    pub fn source(&self, id: SourceId) -> Option<&Source> {
        self.sources.iter().find(|source| source.id == id)
    }

    /// Finds a track by identity.
    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.iter().find(|track| track.id == id)
    }

    /// Finds a clip by identity, with the track that holds it.
    pub fn clip(&self, id: ClipId) -> Option<(&Track, &Clip)> {
        self.tracks.iter().find_map(|track| {
            track
                .clips
                .iter()
                .find(|clip| clip.id == id)
                .map(|clip| (track, clip))
        })
    }

    /// Returns the same sources with one track's clips replaced.
    pub(crate) fn with_track(&self, id: TrackId, clips: Vec<Clip>) -> Self {
        let tracks = self
            .tracks
            .iter()
            .map(|track| {
                if track.id == id {
                    Track {
                        id,
                        clips: clips.clone().into(),
                    }
                } else {
                    track.clone()
                }
            })
            .collect();
        Self {
            sources: Arc::clone(&self.sources),
            tracks,
        }
    }
}
