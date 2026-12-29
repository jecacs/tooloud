//! Linear tempo, performance order and clips.

use super::{Draft, issue};
use crate::{
    Anchor, Clip, ClipId, CommandResult, Dependency, MeasureId, Occurrence, OccurrenceLink,
    PerformancePosition, Rejection, RepeatSection, RepeatSectionKind, SourceFrame, SourceId,
    SourceRange, StructureError, TempoChange, TempoMap, TempoMark, Track, TrackId,
};

impl Draft<'_> {
    /// Sets the linear tempo from a position on, replacing a change there.
    pub(super) fn set_tempo(
        &mut self,
        at: PerformancePosition,
        mark: TempoMark,
    ) -> Result<(), Rejection> {
        self.read_placement();
        let mut changes = self.timeline.tempo().changes().to_vec();
        let change = TempoChange::new(at, mark);
        match changes.binary_search_by(|existing| existing.at().cmp(&at)) {
            Ok(index) => changes[index] = change,
            Err(index) => changes.insert(index, change),
        }
        self.retime(changes)?;
        self.results.push(CommandResult::TempoSet { at });
        Ok(())
    }

    /// Removes a tempo change, except the one at the origin.
    pub(super) fn remove_tempo(&mut self, at: PerformancePosition) -> Result<(), Rejection> {
        if at == PerformancePosition::ORIGIN {
            return Err(Rejection::OriginTempo);
        }
        self.read_placement();
        let mut changes = self.timeline.tempo().changes().to_vec();
        let index = changes
            .binary_search_by(|existing| existing.at().cmp(&at))
            .map_err(|_| Rejection::NoTempoChange(at))?;
        changes.remove(index);
        self.retime(changes)?;
        self.results.push(CommandResult::TempoRemoved { at });
        Ok(())
    }

    /// Plays the measures in another order. Every linked clip must keep the
    /// occurrence and start it links to.
    pub(super) fn change_form(&mut self, order: &[MeasureId]) -> Result<(), Rejection> {
        for &m in order {
            if self.created_measures.contains(&m) {
                return Err(Rejection::Form(StructureError::UnknownFormMeasure(m)));
            }
        }
        self.read(Dependency::Document);
        let timeline = self
            .timeline
            .clone()
            .with_form(order.iter().copied())
            .map_err(Rejection::Form)?;
        self.check_clip_links(&timeline)?;
        self.timeline = timeline;
        self.results.push(CommandResult::FormChanged);
        Ok(())
    }

    /// Updates both written signs and performed order in the same draft.
    pub(super) fn set_repeat_section(
        &mut self,
        replace: Option<MeasureId>,
        section: Option<RepeatSection>,
    ) -> Result<(), Rejection> {
        if let Some(replace) = replace {
            self.require_measure(replace)?;
        }
        if let Some(section) = section {
            self.require_measure(section.start)?;
            self.require_measure(section.end())?;
            if let RepeatSectionKind::Alternate { first, second, .. } = section.kind {
                self.require_measure(first)?;
                self.require_measure(second)?;
            }
        }
        self.read(Dependency::Document);
        self.read(Dependency::Grid);
        self.read(Dependency::Form);
        let timeline = self
            .timeline
            .with_repeat_section(replace, section)
            .map_err(Rejection::Form)?;
        self.check_clip_links(&timeline)?;
        self.timeline = timeline;
        self.results.push(CommandResult::RepeatSectionChanged);
        Ok(())
    }

    /// Places a range of a source on an audio track.
    pub(super) fn add_clip(
        &mut self,
        track: TrackId,
        source_id: SourceId,
        range: SourceRange,
        anchor: &Anchor,
        link: Option<Occurrence>,
    ) -> Result<(), Rejection> {
        let mut clips = self
            .media
            .track(track)
            .ok_or(Rejection::UnknownTrack(track))?
            .clips()
            .to_vec();
        if clips.len() >= Track::MAX_CLIPS {
            return Err(Rejection::TooManyClips(track));
        }
        let source = self
            .media
            .source(source_id)
            .ok_or(Rejection::UnknownSource(source_id))?;
        if !range.fits(source.frames()) {
            return Err(Rejection::RangeBeyondSource {
                source: source_id,
                end: range.end(),
                frames: source.frames(),
            });
        }
        let link = match link {
            Some(occurrence) => {
                if self.created_measures.contains(&occurrence.measure()) {
                    return Err(Rejection::MissingOccurrence(occurrence));
                }
                let start = self
                    .timeline
                    .start_of(occurrence)
                    .ok_or(Rejection::MissingOccurrence(occurrence))?;
                Some(OccurrenceLink::new(occurrence, start))
            }
            None => None,
        };
        self.read(Dependency::Track(track));
        self.read_placement();
        let mut identities = self.identities;
        let id = issue(&mut identities)?;
        let mut clip = Clip::new(id, source_id, range, anchor.clone());
        if let Some(link) = link {
            clip = clip.with_link(link);
        }
        clips.push(clip);
        self.identities = identities;
        self.created_clips.insert(id);
        self.media = self.media.with_track(track, clips);
        self.results
            .push(CommandResult::ClipAdded { track, clip: id });
        Ok(())
    }

    /// Splits a clip at a source frame strictly inside its range.
    pub(super) fn split_clip(&mut self, clip_id: ClipId, at: SourceFrame) -> Result<(), Rejection> {
        let (track, index, clip) = self.find_clip(clip_id)?;
        let mut clips = self
            .media
            .track(track)
            .ok_or(Rejection::UnknownTrack(track))?
            .clips()
            .to_vec();
        if clips.len() >= Track::MAX_CLIPS {
            return Err(Rejection::TooManyClips(track));
        }
        if at <= clip.range().start() || at >= clip.range().end() {
            return Err(Rejection::SplitOutsideClip { clip: clip_id, at });
        }
        self.read(Dependency::Track(track));
        self.read_placement();
        let mut identities = self.identities;
        let piece = issue(&mut identities)?;
        let (first, second) = clip
            .split(at, piece)
            .ok_or(Rejection::SplitOutsideClip { clip: clip_id, at })?;
        clips[index] = first;
        clips.insert(index + 1, second);
        self.identities = identities;
        self.created_clips.insert(piece);
        self.media = self.media.with_track(track, clips);
        self.results.push(CommandResult::ClipSplit {
            clip: clip_id,
            piece,
        });
        Ok(())
    }

    /// Removes a clip's link to an occurrence.
    pub(super) fn unlink_clip(&mut self, clip_id: ClipId) -> Result<(), Rejection> {
        let (track, index, clip) = self.find_clip(clip_id)?;
        self.read(Dependency::Track(track));
        let mut clips = self
            .media
            .track(track)
            .ok_or(Rejection::UnknownTrack(track))?
            .clips()
            .to_vec();
        clips[index] = clip.unlinked();
        self.media = self.media.with_track(track, clips);
        self.results
            .push(CommandResult::ClipUnlinked { clip: clip_id });
        Ok(())
    }

    fn retime(&mut self, changes: Vec<TempoChange>) -> Result<(), Rejection> {
        let tempo = TempoMap::new(changes).map_err(Rejection::Tempo)?;
        self.timeline = self.timeline.clone().with_tempo(tempo);
        Ok(())
    }

    fn read_placement(&mut self) {
        self.read(Dependency::Tempo);
        self.read(Dependency::Form);
    }

    fn find_clip(&self, clip_id: ClipId) -> Result<(TrackId, usize, Clip), Rejection> {
        if self.created_clips.contains(&clip_id) {
            return Err(Rejection::UnknownClip(clip_id));
        }
        for track in self.media.tracks() {
            if let Some(index) = track.clips().iter().position(|clip| clip.id() == clip_id) {
                return Ok((track.id(), index, track.clips()[index].clone()));
            }
        }
        Err(Rejection::UnknownClip(clip_id))
    }
}
