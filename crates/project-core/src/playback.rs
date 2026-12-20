//! The deterministic list of what a performance plays, in output frames.
//!
//! [`Project::playback`] expands the score through the form and places the
//! clips on the timeline. A note sounds once in every occurrence of its
//! measure, at the occurrence's start plus the note's onset. A clip plays once
//! wherever its anchor puts its source, also when the music around it repeats,
//! so a continuous take is never duplicated. Every position is converted to
//! elapsed time exactly and rounded to a frame once, so the list does not
//! depend on how a device later splits it into blocks. An entry whose frame
//! cannot be represented, such as a clip anchored beyond the range of `i64`
//! frames, is listed apart as [`Unplaced`] and leaves the others in place.

use crate::{
    Anchor, Clip, ClipId, EventId, NoteId, Occurrence, OutputFrame, PerformancePosition, Project,
    SampleRate, Source, SourceFrame, SourceId, SourceRange, TempoError, TempoMap, TrackId,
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

/// An entry that a playback list cannot place, with the reason.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Unplaced {
    /// A note attack in one occurrence of its measure.
    Attack {
        /// The note.
        note: NoteId,
        /// The occurrence it would sound in.
        occurrence: Occurrence,
        /// Why its frame cannot be represented.
        error: TempoError,
    },
    /// A clip.
    Clip {
        /// The track that holds the clip.
        track: TrackId,
        /// The clip.
        clip: ClipId,
        /// Why its frames cannot be represented.
        error: TempoError,
    },
}

/// What a performance plays at one output rate, and what it cannot place.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Playback {
    events: Vec<PlaybackEvent>,
    unplaced: Vec<Unplaced>,
}

impl Playback {
    /// Returns the entries ordered by the frame they start at. Entries that
    /// start on the same frame keep a fixed order: attacks in score order,
    /// then clips in track order.
    pub fn events(&self) -> &[PlaybackEvent] {
        &self.events
    }

    /// Returns the entries whose frames cannot be represented, attacks in
    /// score order and then clips in track order. It is empty unless a tempo
    /// or an anchor puts music beyond the range of `i64` frames or the
    /// precision bound of exact time.
    pub fn unplaced(&self) -> &[Unplaced] {
        &self.unplaced
    }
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
    /// exact elapsed time of its anchor plus [`Source::offset`] of its first
    /// and end frames, each rounded once, so the pieces of a split clip meet
    /// on the same frame. An entry whose exact time exceeds its precision
    /// bound, or whose frame leaves the range of an [`OutputFrame`], is listed
    /// in [`Playback::unplaced`] instead, with its [`TempoError`].
    pub fn playback(&self, rate: SampleRate) -> Playback {
        let timeline = self.timeline();
        let tempo = timeline.tempo();
        let mut events = Vec::new();
        let mut unplaced = Vec::new();
        for entry in self
            .score()
            .iter()
            .flat_map(|score| score.notes_in_context())
        {
            let position = entry.event.position();
            for (occurrence, start) in timeline.occurrences_of(position.measure()) {
                let placed = start
                    .checked_add(position.offset().value())
                    .ok_or(TempoError::ArithmeticOverflow)
                    .and_then(|at| Ok((at, tempo.frame(at, rate)?)));
                match placed {
                    Ok((at, frame)) => events.push(PlaybackEvent::Attack {
                        note: entry.note.id(),
                        event: entry.event.id(),
                        occurrence,
                        position: at,
                        frame,
                    }),
                    Err(error) => unplaced.push(Unplaced::Attack {
                        note: entry.note.id(),
                        occurrence,
                        error,
                    }),
                }
            }
        }
        let media = self.media();
        for track in media.tracks() {
            for clip in track.clips() {
                // Validation guarantees that the source exists.
                let Some(source) = media.source(clip.source()) else {
                    continue;
                };
                match clip_frames(tempo, source, clip, rate) {
                    Ok((start, end)) => events.push(PlaybackEvent::Clip {
                        track: track.id(),
                        clip: clip.id(),
                        source: source.id(),
                        range: clip.range(),
                        start,
                        end,
                    }),
                    Err(error) => unplaced.push(Unplaced::Clip {
                        track: track.id(),
                        clip: clip.id(),
                        error,
                    }),
                }
            }
        }
        // A stable sort keeps the order of entries that start together.
        events.sort_by_key(PlaybackEvent::start);
        Playback { events, unplaced }
    }
}

/// Returns the output frames where a clip starts and stops: the exact time of
/// its anchor plus the offsets of its first and end source frames, each
/// rounded once.
fn clip_frames(
    tempo: &TempoMap,
    source: &Source,
    clip: &Clip,
    rate: SampleRate,
) -> Result<(OutputFrame, OutputFrame), TempoError> {
    let origin = match clip.anchor() {
        Anchor::Beat(position) => tempo.elapsed(*position)?,
        Anchor::Elapsed(elapsed) => elapsed.clone(),
    };
    let frame_of = |frame: SourceFrame| origin.checked_add(&source.offset(frame))?.to_frame(rate);
    let range = clip.range();
    Ok((frame_of(range.start())?, frame_of(range.end())?))
}
