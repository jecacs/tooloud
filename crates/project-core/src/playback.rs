//! The deterministic list of what a performance plays, in output frames.
//!
//! [`Project::playback`] expands the score through the form and places the
//! clips on the timeline. A note sounds once in every occurrence of its
//! measure, at the occurrence's start plus the note's onset. A clip plays once
//! wherever its anchor puts its source, also when the music around it repeats,
//! so a continuous take is never duplicated. Every position is converted to
//! elapsed time exactly and rounded to a frame once, so the list does not
//! depend on how a device later splits it into blocks.

use std::collections::HashMap;

use crate::{
    Anchor, ClipId, ElapsedTime, EventId, MeasureId, NoteId, Occurrence, OutputFrame,
    PerformancePosition, Project, SampleRate, SourceId, SourceRange, TempoError, TrackId,
};

/// One entry of a performance: a note attack or a clip.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PlaybackEvent {
    /// A note starts in one occurrence of its measure.
    Attack {
        /// The source note, the same in every occurrence.
        note: NoteId,
        /// Its rhythmic event.
        event: EventId,
        /// The occurrence it sounds in.
        occurrence: Occurrence,
        /// Where it starts on the linear performance axis.
        position: PerformancePosition,
        /// The output frame it starts at.
        frame: OutputFrame,
    },
    /// A clip plays a range of its source at the source's own rate.
    Clip {
        /// The track that holds the clip.
        track: TrackId,
        /// The clip.
        clip: ClipId,
        /// The source it plays, which no edit changes.
        source: SourceId,
        /// The source frames it plays.
        range: SourceRange,
        /// The output frame where its first frame sounds.
        start: OutputFrame,
        /// The output frame where it stops, exclusive.
        end: OutputFrame,
    },
}

impl PlaybackEvent {
    /// Returns the output frame where the entry starts.
    pub fn start(&self) -> OutputFrame {
        match self {
            Self::Attack { frame, .. } => *frame,
            Self::Clip { start, .. } => *start,
        }
    }
}

impl Project {
    /// Lists every note attack and clip of the performance at an output rate,
    /// ordered by the frame they start at.
    ///
    /// Entries that start on the same frame keep a fixed order: attacks in
    /// score order, then clips in track order. A clip's frames come from the
    /// exact elapsed time of its anchor plus its source offset at the source's
    /// rate, rounded once, so the pieces of a split clip meet on the same
    /// frame.
    ///
    /// # Errors
    ///
    /// Returns a [`TempoError`] when an exact conversion exceeds its precision
    /// bound, a position cannot be represented or a frame leaves the range of
    /// an [`OutputFrame`].
    pub fn playback(&self, rate: SampleRate) -> Result<Vec<PlaybackEvent>, TempoError> {
        let timeline = self.timeline();
        let tempo = timeline.tempo();
        let mut occurrences: HashMap<MeasureId, Vec<(Occurrence, PerformancePosition)>> =
            HashMap::new();
        for (occurrence, start) in timeline.occurrences() {
            occurrences
                .entry(occurrence.measure())
                .or_default()
                .push((occurrence, start));
        }
        let mut entries = Vec::new();
        for entry in self
            .score()
            .iter()
            .flat_map(|score| score.notes_in_context())
        {
            let position = entry.event.position();
            for &(occurrence, start) in occurrences
                .get(&position.measure())
                .map_or(&[][..], Vec::as_slice)
            {
                let at = start
                    .checked_add(position.offset().value())
                    .ok_or(TempoError::ArithmeticOverflow)?;
                entries.push(PlaybackEvent::Attack {
                    note: entry.note.id(),
                    event: entry.event.id(),
                    occurrence,
                    position: at,
                    frame: tempo.frame(at, rate)?,
                });
            }
        }
        let media = self.media();
        for track in media.tracks() {
            for clip in track.clips() {
                // Validation guarantees that the source exists.
                let Some(source) = media.source(clip.source()) else {
                    continue;
                };
                let origin = match clip.anchor() {
                    Anchor::Beat(position) => tempo.elapsed(*position)?,
                    Anchor::Elapsed(elapsed) => elapsed.clone(),
                };
                let frame_of = |source_frame: u64| {
                    let offset =
                        i64::try_from(source_frame).map_err(|_| TempoError::FrameOutOfRange)?;
                    origin
                        .checked_add(&ElapsedTime::from_frames(offset, source.rate()))?
                        .to_frame(rate)
                };
                let range = clip.range();
                entries.push(PlaybackEvent::Clip {
                    track: track.id(),
                    clip: clip.id(),
                    source: source.id(),
                    range,
                    start: frame_of(range.start())?,
                    end: frame_of(range.end())?,
                });
            }
        }
        entries.sort_by_key(PlaybackEvent::start);
        Ok(entries)
    }
}
