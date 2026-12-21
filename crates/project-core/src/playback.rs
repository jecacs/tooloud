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

use std::collections::{HashMap, HashSet};

use crate::project::count_suppressed_ties;
use crate::{
    Anchor, Clip, ClipId, EventId, LocalOffset, MeasureId, NoteId, Occurrence, OutputFrame,
    PerformancePosition, Project, SampleRate, Score, Source, SourceFrame, SourceId, SourceRange,
    TempoError, TempoMap, Timeline, TrackId,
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

/// Why a playback list was not built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaybackError {
    /// The list would hold more entries than
    /// [`Playback::MAX_ENTRIES`]: the count given, or `None` when it does
    /// not fit a `u64`.
    TooManyEntries {
        /// The entries the whole list would hold.
        entries: Option<u64>,
    },
}

impl std::fmt::Display for PlaybackError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooManyEntries { entries } => write!(
                formatter,
                "a playback list holds at most {} entries, this one would hold {}",
                Playback::MAX_ENTRIES,
                entries.map_or_else(|| "more than 2^64".to_owned(), |count| count.to_string())
            ),
        }
    }
}

impl std::error::Error for PlaybackError {}

impl Playback {
    /// The most entries a playback list may hold, placed or not: 2^21, three
    /// hours at 190 attacks per second. At 96 bytes each they take about
    /// 200 MB, and about 300 MB at the peak while the list is sorted. At one
    /// tempo their exact conversion takes about 5 s; among the costliest
    /// tempo map of the M0.5 evidence, about 0.1 ms per conversion, a full
    /// list would take minutes. A note counts once per occurrence of
    /// its measure and a clip once, so repeats multiply the notes: a bar of
    /// 768 attacks played the 65,536 times a form allows would need
    /// 50,331,648 entries. Longer performances need a windowed list, which
    /// belongs to the transport.
    pub const MAX_ENTRIES: u64 = 1 << 21;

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
    ///
    /// # Errors
    ///
    /// Returns [`PlaybackError::TooManyEntries`] when the list would hold more
    /// than [`Playback::MAX_ENTRIES`] entries, before building any of it. The
    /// project itself stays valid and editable.
    pub fn playback(&self, rate: SampleRate) -> Result<Playback, PlaybackError> {
        let entries = self.playback_entries();
        if !fits(entries) {
            return Err(PlaybackError::TooManyEntries { entries });
        }
        let timeline = self.timeline();
        let tempo = timeline.tempo();
        let mut events = Vec::new();
        let mut unplaced = Vec::new();
        if let Some(score) = self.score() {
            let (intra_dests, cross_sources) = classify_ties(score);
            let buckets = if cross_sources.is_empty() {
                HashMap::new()
            } else {
                bucket_occurrences_by_predecessor(timeline)
            };
            let mut scratch: Vec<(Occurrence, PerformancePosition)> = Vec::new();
            let mut emit_attack = |note: NoteId,
                                   event: EventId,
                                   offset: LocalOffset,
                                   occurrence: Occurrence,
                                   start: PerformancePosition| {
                let placed = start
                    .checked_add(offset.value())
                    .ok_or(TempoError::ArithmeticOverflow)
                    .and_then(|at| Ok((at, tempo.frame(at, rate)?)));
                match placed {
                    Ok((at, frame)) => events.push(PlaybackEvent::Attack {
                        note,
                        event,
                        occurrence,
                        position: at,
                        frame,
                    }),
                    Err(error) => unplaced.push(Unplaced::Attack {
                        note,
                        occurrence,
                        error,
                    }),
                }
            };
            for entry in score.notes_in_context() {
                let note_id = entry.note.id();
                if intra_dests.contains(&note_id) {
                    continue;
                }
                let position = entry.event.position();
                if let Some(suppressed_prevs) = cross_sources.get(&note_id) {
                    let Some(measure_buckets) = buckets.get(&position.measure()) else {
                        continue;
                    };
                    scratch.clear();
                    let mut matched_buckets = 0usize;
                    for (prev, occurrences) in measure_buckets {
                        if prev.is_some_and(|p| suppressed_prevs.contains(&p)) {
                            continue;
                        }
                        matched_buckets += 1;
                        scratch.extend_from_slice(occurrences);
                    }
                    if matched_buckets > 1 {
                        scratch.sort_unstable_by_key(|&(occ, _)| occ.pass());
                    }
                    for &(occurrence, start) in &scratch {
                        emit_attack(
                            note_id,
                            entry.event.id(),
                            position.offset(),
                            occurrence,
                            start,
                        );
                    }
                } else {
                    for (occurrence, start) in timeline.occurrences_of(position.measure()) {
                        emit_attack(
                            note_id,
                            entry.event.id(),
                            position.offset(),
                            occurrence,
                            start,
                        );
                    }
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
        Ok(Playback { events, unplaced })
    }

    /// Returns how many entries the playback list holds, placed or not: each
    /// non-tied note attack once per occurrence of its measure (omitting tie
    /// continuations resolved on the current form), none for a measure the form
    /// never plays, and each clip once. Returns `None` when the count does
    /// not fit a `u64`. Counting runs in linear time without expanding notes.
    pub fn playback_entries(&self) -> Option<u64> {
        let timeline = self.timeline();
        let mut entries: u64 = 0;
        if let Some(score) = self.score() {
            for entry in score.notes_in_context() {
                let passes = timeline
                    .occurrences_of(entry.event.position().measure())
                    .len();
                entries = entries.checked_add(u64::try_from(passes).ok()?)?;
            }
            let suppressed = count_suppressed_ties(timeline, score)?;
            entries = entries.saturating_sub(suppressed);
        }
        for track in self.media().tracks() {
            entries = entries.checked_add(u64::try_from(track.clips().len()).ok()?)?;
        }
        Some(entries)
    }
}

/// Classifies ties into intra-measure destinations (suppressed on every pass)
/// and cross-measure incoming predecessor sets (suppressed only when preceded
/// by one of those measures in the form). Runs in O(notes + ties).
fn classify_ties(score: &Score) -> (HashSet<NoteId>, HashMap<NoteId, HashSet<MeasureId>>) {
    if score.ties().is_empty() {
        return (HashSet::new(), HashMap::new());
    }
    let mut note_spans: HashMap<NoteId, (MeasureId, LocalOffset, LocalOffset)> = HashMap::new();
    for entry in score.notes_in_context() {
        note_spans.insert(
            entry.note.id(),
            (
                entry.event.position().measure(),
                entry.event.position().offset(),
                entry.event.end(),
            ),
        );
    }
    let mut intra_dests = HashSet::new();
    let mut cross_sources: HashMap<NoteId, HashSet<MeasureId>> = HashMap::new();
    for &tie in score.ties() {
        let Some(&(from_m, _, from_end)) = note_spans.get(&tie.from()) else {
            continue;
        };
        let Some(&(to_m, to_onset, _)) = note_spans.get(&tie.to()) else {
            continue;
        };
        if from_m == to_m && from_end == to_onset {
            intra_dests.insert(tie.to());
        } else {
            cross_sources.entry(tie.to()).or_default().insert(from_m);
        }
    }
    (intra_dests, cross_sources)
}

/// Groups every occurrence in `timeline`'s form by `(measure, preceding_measure)`
/// in O(form.len()), keeping pass order within each bucket.
type OccurrenceBuckets =
    HashMap<MeasureId, Vec<(Option<MeasureId>, Vec<(Occurrence, PerformancePosition)>)>>;

fn bucket_occurrences_by_predecessor(timeline: &Timeline) -> OccurrenceBuckets {
    let order = timeline.form_order();
    let mut buckets: OccurrenceBuckets = HashMap::new();
    let mut slot_index: HashMap<(MeasureId, Option<MeasureId>), usize> = HashMap::new();
    for (idx, &(occurrence, start)) in order.iter().enumerate() {
        let prev = idx.checked_sub(1).map(|i| order[i].0.measure());
        let measure = occurrence.measure();
        let entry = buckets.entry(measure).or_default();
        let bucket_idx = *slot_index.entry((measure, prev)).or_insert_with(|| {
            let pos = entry.len();
            entry.push((prev, Vec::new()));
            pos
        });
        entry[bucket_idx].1.push((occurrence, start));
    }
    buckets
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

/// Whether a list of `entries` entries, `None` past `u64`, fits
/// [`Playback::MAX_ENTRIES`].
fn fits(entries: Option<u64>) -> bool {
    entries.is_some_and(|entries| entries <= Playback::MAX_ENTRIES)
}

#[cfg(test)]
mod tests {
    use super::{Playback, fits};

    #[test]
    fn the_budget_admits_its_own_size_and_nothing_more() {
        assert!(fits(Some(0)));
        assert!(fits(Some(Playback::MAX_ENTRIES)));
        assert!(!fits(Some(Playback::MAX_ENTRIES + 1)));
        assert!(!fits(None));
    }
}
