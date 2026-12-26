//! What a finished batch changed, and carrying reviewed changes to a newer
//! snapshot.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::{Cell, Draft, build_measures, grace_time_key, time_key};
use crate::identity::IdentitySequence;
use crate::proposal::writes_of;
use crate::validation::note_facts;
use crate::{
    Clip, ClipId, CommandResult, Dependency, Event, EventId, GraceEvent, GraceEventId, LocalOffset,
    MeasureId, Media, Note, NoteId, Part, PartId, PerformancePosition, PlacementChange, Project,
    RegionSpan, Score, SongMetadata, Staff, StaffId, Tie, Timeline, Track, Voice, VoiceSlot,
};

/// The result of a batch whose commands all applied, ready for validation.
pub(crate) struct Finished {
    /// The new score, or `None` when the score did not change.
    pub(crate) score: Option<Option<Score>>,
    /// The identities still free after the batch.
    pub(crate) identities: IdentitySequence,
    /// What each command did, in command order.
    pub(crate) results: Vec<CommandResult>,
    /// The spans that changed, in the order that [`RegionSpan`] describes.
    pub(crate) region: Vec<RegionSpan>,
    /// Notes the batch created or changed, for playability reporting.
    pub(crate) touched: HashSet<NoteId>,
    /// Every voice and measure that commands touched, including empty ones,
    /// or none when the batch passed the budget of recorded cells and reads
    /// the whole document.
    pub(crate) touched_cells: Vec<Cell>,
    /// Notes the batch created, whose identities are provisional.
    pub(crate) created_notes: HashSet<NoteId>,
    /// The commands behind each note that the batch created or changed.
    pub(crate) contributors: HashMap<NoteId, Vec<usize>>,
    /// The new timeline, or `None` when the timeline did not change.
    pub(crate) timeline: Option<Timeline>,
    /// The new media, or `None` when the media did not change.
    pub(crate) media: Option<Media>,
    /// The new song credits, or `None` when they did not change.
    pub(crate) song_metadata: Option<SongMetadata>,
    /// What changed in the timing and the clips.
    pub(crate) placement: Vec<PlacementChange>,
    /// Facts other than voices and measures that commands read.
    pub(crate) reads: Vec<Dependency>,
    /// The facts that decide which bars and voices the copies of the batch
    /// reached, or none when the batch passed the budget of recorded cells
    /// and reads the whole document.
    pub(crate) reached: Vec<Dependency>,
    /// Every fact that this batch would write.
    pub(crate) writes: Vec<Dependency>,
}

impl Draft<'_> {
    /// Finishes the draft and computes canonical minimal diffs and write sets.
    pub(crate) fn finish(mut self) -> Finished {
        self.start_batch();
        let base_voice_map: HashMap<VoiceSlot, &Voice> = self
            .base_parts
            .iter()
            .flat_map(Part::staves)
            .flat_map(|staff| {
                staff
                    .voices()
                    .iter()
                    .map(move |voice| (VoiceSlot::new(staff.id(), voice.number()), voice))
            })
            .collect();
        let base_staff_map: HashMap<StaffId, &Staff> = self
            .base_parts
            .iter()
            .flat_map(Part::staves)
            .map(|staff| (staff.id(), staff))
            .collect();

        let mut changed_events: HashMap<VoiceSlot, Vec<Event>> = HashMap::new();
        let mut changed_graces: HashMap<VoiceSlot, Vec<GraceEvent>> = HashMap::new();
        let mut spans: HashMap<Cell, (LocalOffset, LocalOffset)> = HashMap::new();
        let mut touched: HashSet<NoteId> = HashSet::new();

        // Traverse current voices in deterministic score order when comparing
        // edited events and grace events.
        let mut remaining_voices = self.voices;
        let mut remaining_graces = self.grace_voices;
        for part in &self.parts {
            for staff in part.staves() {
                for voice in staff.voices() {
                    let slot = VoiceSlot::new(staff.id(), voice.number());
                    if let Some(events) = remaining_voices.remove(&slot) {
                        let original = base_voice_map.get(&slot).map_or(&[][..], |v| v.events());
                        if compare(original, &events, slot, &mut spans, &mut touched) {
                            changed_events.insert(slot, events);
                        }
                    }
                    if let Some(graces) = remaining_graces.remove(&slot) {
                        let original = base_voice_map
                            .get(&slot)
                            .map_or(&[][..], |v| v.grace_events());
                        if compare_graces(original, &graces, slot, &mut spans, &mut touched) {
                            changed_graces.insert(slot, graces);
                        }
                    }
                }
            }
        }

        // Track cells from deleted voices (via DeletePart / DeleteStaff) in
        // deterministic score order so region, writes and grants reflect every
        // removed note identically across runs.
        let mut current_slots: HashSet<VoiceSlot> = HashSet::new();
        let mut current_staves: HashMap<StaffId, &Staff> = HashMap::new();
        let mut current_parts: HashMap<PartId, &Part> = HashMap::new();
        for part in &self.parts {
            current_parts.insert(part.id(), part);
            for staff in part.staves() {
                current_staves.insert(staff.id(), staff);
                for voice in staff.voices() {
                    current_slots.insert(VoiceSlot::new(staff.id(), voice.number()));
                }
            }
        }
        let mut extra_cells: Vec<Cell> = Vec::new();
        let mut extra_seen: HashSet<Cell> = HashSet::new();
        for part in self.base_parts {
            for staff in part.staves() {
                for voice in staff.voices() {
                    let slot = VoiceSlot::new(staff.id(), voice.number());
                    if !current_slots.contains(&slot) {
                        for event in voice.events() {
                            widen(&mut spans, slot, event);
                            let cell = (slot, event.position().measure());
                            if !self.seen_cells.contains(&cell) && extra_seen.insert(cell) {
                                extra_cells.push(cell);
                            }
                        }
                        for grace in voice.grace_events() {
                            widen_grace(&mut spans, slot, grace);
                            let cell = (slot, grace.position().measure());
                            if !self.seen_cells.contains(&cell) && extra_seen.insert(cell) {
                                extra_cells.push(cell);
                            }
                        }
                    }
                }
            }
        }

        let mut region: Vec<RegionSpan> = self
            .touched_cells
            .iter()
            .chain(extra_cells.iter())
            .filter_map(|&cell| {
                let &(start, end) = spans.get(&cell)?;
                Some(RegionSpan {
                    voice: cell.0,
                    measure: cell.1,
                    start,
                    end,
                })
            })
            .collect();
        if region.len() < spans.len() {
            // Cells a command changed without recording them, as after the
            // budget of recorded cells, follow in score and grid order, so
            // the region and the writes never omit a change.
            let listed: HashSet<Cell> = region
                .iter()
                .map(|span| (span.voice, span.measure))
                .collect();
            // The first rank wins: current voices first, then deleted ones.
            let mut slot_rank: HashMap<VoiceSlot, usize> = HashMap::new();
            let all_slots = self
                .parts
                .iter()
                .chain(self.base_parts)
                .flat_map(Part::staves)
                .flat_map(|staff| {
                    staff
                        .voices()
                        .iter()
                        .map(move |voice| VoiceSlot::new(staff.id(), voice.number()))
                });
            for (rank, slot) in all_slots.enumerate() {
                slot_rank.entry(slot).or_insert(rank);
            }
            let base_measures = build_measures(self.base_timeline);
            let measure_rank = |measure: MeasureId| {
                self.measures
                    .get(&measure)
                    .map(|&(index, _)| (0, index))
                    .or_else(|| base_measures.get(&measure).map(|&(index, _)| (1, index)))
                    .unwrap_or((2, 0))
            };
            let mut rest: Vec<RegionSpan> = spans
                .iter()
                .filter(|(cell, _)| !listed.contains(cell))
                .map(|(&(voice, measure), &(start, end))| RegionSpan {
                    voice,
                    measure,
                    start,
                    end,
                })
                .collect();
            rest.sort_by_key(|span| {
                (
                    slot_rank.get(&span.voice).copied().unwrap_or(usize::MAX),
                    measure_rank(span.measure),
                )
            });
            region.extend(rest);
        }

        // Detect instrument, part-structure, staff-marking, tie, and
        // score-structure changes in deterministic score order.
        let mut changed_instruments: Vec<PartId> = Vec::new();
        let mut changed_part_structures: Vec<PartId> = Vec::new();
        for base_part in self.base_parts {
            let part_id = base_part.id();
            match current_parts.get(&part_id) {
                Some(part) => {
                    if part.instrument() != base_part.instrument() {
                        changed_instruments.push(part_id);
                        touched.extend(effectively_changed(
                            base_part,
                            part,
                            &changed_events,
                            &changed_graces,
                        ));
                    }
                    if part_skeleton_changed(base_part, part) {
                        changed_part_structures.push(part_id);
                    }
                }
                None => changed_instruments.push(part_id),
            }
        }
        // A part that the batch added has staves and voices of its own. Its
        // fact is written after that of the score, so that it never has the
        // same version again once Undo took the part away and Redo brought
        // an equal one back.
        let base_ids: HashSet<PartId> = self.base_parts.iter().map(Part::id).collect();
        let added_parts: Vec<PartId> = self
            .parts
            .iter()
            .map(Part::id)
            .filter(|part| !base_ids.contains(part))
            .collect();

        let mut changed_markings: Vec<StaffId> = Vec::new();
        for part in &self.parts {
            for staff in part.staves() {
                if let Some(base_staff) = base_staff_map.get(&staff.id()) {
                    if staff.clefs() != base_staff.clefs()
                        || staff.key_changes() != base_staff.key_changes()
                        || staff.dynamics() != base_staff.dynamics()
                    {
                        changed_markings.push(staff.id());
                    }
                } else if !staff.clefs().is_empty()
                    || !staff.key_changes().is_empty()
                    || !staff.dynamics().is_empty()
                {
                    changed_markings.push(staff.id());
                }
            }
        }
        for part in self.base_parts {
            for base_staff in part.staves() {
                let staff_id = base_staff.id();
                if !current_staves.contains_key(&staff_id)
                    && (!base_staff.clefs().is_empty()
                        || !base_staff.key_changes().is_empty()
                        || !base_staff.dynamics().is_empty())
                {
                    changed_markings.push(staff_id);
                }
            }
        }

        let structure_changed = self.has_score != self.base_score_present
            || skeleton_changed(self.base_parts, &self.parts);
        let base_tie_set: HashSet<Tie> = self.base_ties.iter().copied().collect();
        let after_tie_set: HashSet<Tie> = self.ties.iter().copied().collect();
        let ties_changed = base_tie_set != after_tie_set;
        let final_ties: &[Tie] = if ties_changed {
            &self.ties
        } else {
            self.base_ties
        };

        let score_changed = structure_changed
            || !changed_events.is_empty()
            || !changed_graces.is_empty()
            || !changed_instruments.is_empty()
            || !changed_markings.is_empty()
            || ties_changed;

        let rebuilt_score = score_changed.then(|| {
            self.has_score
                .then(|| rebuild_score(&self.parts, final_ties, changed_events, changed_graces))
        });

        // Compute tie write dependencies by comparing base ties vs new ties.
        let mut tie_writes: Vec<Dependency> = Vec::new();
        if ties_changed {
            let base_loc = note_locations(self.base_parts);
            let after_loc = match &rebuilt_score {
                Some(Some(score)) => note_locations(score.parts()),
                _ => HashMap::new(),
            };
            for &tie in self.base_ties {
                if !after_tie_set.contains(&tie)
                    && let (Some(&(voice, from_measure)), Some(&(_, to_measure))) =
                        (base_loc.get(&tie.from()), base_loc.get(&tie.to()))
                {
                    tie_writes.push(Dependency::Tie {
                        voice,
                        from_measure,
                        to_measure,
                    });
                }
            }
            for &tie in &self.ties {
                if !base_tie_set.contains(&tie)
                    && let (Some(&(voice, from_measure)), Some(&(_, to_measure))) =
                        (after_loc.get(&tie.from()), after_loc.get(&tie.to()))
                {
                    tie_writes.push(Dependency::Tie {
                        voice,
                        from_measure,
                        to_measure,
                    });
                }
            }
        }

        let placement = placement(
            self.base_timeline,
            &self.timeline,
            self.base_media,
            &self.media,
        );
        let grid_changed = self.timeline.measures() != self.base_timeline.measures()
            || self.timeline.repeat_markers() != self.base_timeline.repeat_markers()
            || self.timeline.written_tempos() != self.base_timeline.written_tempos();
        // Deleting a bar also deletes its label under the existing grid
        // change. Only direct assignments of surviving labels write this fact.
        let sections_changed = self.results.iter().any(|result| {
            let CommandResult::SectionSet { measure } = *result else {
                return false;
            };
            self.measures.contains_key(&measure)
                && self.timeline.section_label(measure) != self.base_timeline.section_label(measure)
        });
        let timeline = (self.timeline != *self.base_timeline).then_some(self.timeline);
        let media = (self.media != *self.base_media).then_some(self.media);

        let song_metadata =
            (self.song_metadata != *self.base_song_metadata).then_some(self.song_metadata);

        let facts = tie_writes
            .into_iter()
            .chain(changed_markings.into_iter().map(Dependency::StaffMarkings))
            .chain(changed_instruments.into_iter().map(Dependency::Instrument))
            .chain(grid_changed.then_some(Dependency::Grid))
            .chain(
                changed_part_structures
                    .into_iter()
                    .map(Dependency::PartStructure),
            )
            .chain(structure_changed.then_some(Dependency::ScoreStructure))
            .chain(added_parts.into_iter().map(Dependency::PartStructure))
            .chain(song_metadata.is_some().then_some(Dependency::SongMetadata))
            .chain(sections_changed.then_some(Dependency::SectionLabels));
        let writes = writes_of(&region, &placement, facts);

        // Past the budget the batch reads the whole document, which covers
        // every cell and every fact that decides what a copy reached.
        let (touched_cells, reached) = if self.cells_compact {
            (Vec::new(), Vec::new())
        } else {
            (self.touched_cells, self.reached)
        };
        Finished {
            score: rebuilt_score,
            identities: self.identities,
            results: self.results,
            region,
            touched,
            touched_cells,
            created_notes: self.earlier_notes,
            contributors: self.contributors,
            timeline,
            media,
            song_metadata,
            placement,
            reads: self.reads,
            reached,
            writes,
        }
    }
}

/// Builds the score of `current` with the reviewed proposal's disjoint cell
/// edits (ordinary and grace events), staff markings and tie changes applied,
/// leaving everything else as `current` has it.
pub(crate) fn transplant_score(
    current: &Project,
    reviewed: &Project,
    cells: &[Cell],
    written_markings: &[StaffId],
    written_ties: &[(VoiceSlot, MeasureId, MeasureId)],
) -> Option<Score> {
    let current_score = current.score()?;
    let reviewed_score = reviewed.score()?;
    let measures = build_measures(current.timeline());

    let mut wanted_cells: HashMap<VoiceSlot, HashSet<MeasureId>> = HashMap::new();
    for &(slot, measure) in cells {
        measures.get(&measure)?;
        wanted_cells.entry(slot).or_default().insert(measure);
    }
    let mut wanted_markings: HashSet<StaffId> = written_markings.iter().copied().collect();

    let mut changed_events: HashMap<VoiceSlot, Vec<Event>> = HashMap::new();
    let mut changed_graces: HashMap<VoiceSlot, Vec<GraceEvent>> = HashMap::new();
    let mut new_parts: Vec<Part> = Vec::with_capacity(current_score.parts().len());

    for part in current_score.parts() {
        let mut staves_modified = false;
        let mut new_staves = Vec::with_capacity(part.staves().len());
        for staff in part.staves() {
            let mut updated_staff = staff.clone();
            if wanted_markings.remove(&staff.id()) {
                let (_, rev_staff) = reviewed_score.staff_with_part(staff.id())?;
                updated_staff = updated_staff.with_markings(
                    Arc::from(rev_staff.clefs()),
                    Arc::from(rev_staff.key_changes()),
                    Arc::from(rev_staff.dynamics()),
                );
                staves_modified = true;
            }
            for voice in staff.voices() {
                let slot = VoiceSlot::new(staff.id(), voice.number());
                let Some(listed) = wanted_cells.remove(&slot) else {
                    continue;
                };
                let rev_voice = reviewed_score.voice(slot)?;
                let mut events: Vec<Event> = voice
                    .events()
                    .iter()
                    .filter(|event| !listed.contains(&event.position().measure()))
                    .cloned()
                    .collect();
                events.extend(
                    rev_voice
                        .events()
                        .iter()
                        .filter(|event| listed.contains(&event.position().measure()))
                        .cloned(),
                );
                if events.len() > Voice::MAX_EVENTS {
                    return None;
                }
                events.sort_by_key(|event| time_key(&measures, event));
                changed_events.insert(slot, events);

                let mut graces: Vec<GraceEvent> = voice
                    .grace_events()
                    .iter()
                    .filter(|grace| !listed.contains(&grace.position().measure()))
                    .cloned()
                    .collect();
                graces.extend(
                    rev_voice
                        .grace_events()
                        .iter()
                        .filter(|grace| listed.contains(&grace.position().measure()))
                        .cloned(),
                );
                if graces.len() > Voice::MAX_GRACE_EVENTS {
                    return None;
                }
                graces.sort_by_key(|grace| grace_time_key(&measures, grace));
                changed_graces.insert(slot, graces);
            }
            new_staves.push(updated_staff);
        }
        if staves_modified {
            new_parts.push(part.with_staves(new_staves));
        } else {
            new_parts.push(part.clone());
        }
    }
    if !wanted_cells.is_empty() || !wanted_markings.is_empty() {
        return None;
    }

    // Transplant ties cleanly for the written (voice, from_measure, to_measure) keys.
    let ties = if written_ties.is_empty() {
        current_score.ties().to_vec()
    } else {
        let tie_keys: HashSet<(VoiceSlot, MeasureId, MeasureId)> =
            written_ties.iter().copied().collect();
        let cur_locs = note_locations(current_score.parts());
        let rev_locs = note_locations(reviewed_score.parts());
        let mut merged: Vec<Tie> = current_score
            .ties()
            .iter()
            .copied()
            .filter(|tie| {
                let Some(&(voice, from_m)) = cur_locs.get(&tie.from()) else {
                    return true;
                };
                let Some(&(_, to_m)) = cur_locs.get(&tie.to()) else {
                    return true;
                };
                !tie_keys.contains(&(voice, from_m, to_m))
            })
            .collect();
        for &tie in reviewed_score.ties() {
            if let (Some(&(voice, from_m)), Some(&(_, to_m))) =
                (rev_locs.get(&tie.from()), rev_locs.get(&tie.to()))
                && tie_keys.contains(&(voice, from_m, to_m))
                && !merged.contains(&tie)
            {
                merged.push(tie);
            }
        }
        if merged.len() > Score::MAX_TIES {
            return None;
        }
        merged
    };

    Some(rebuild_score(
        &new_parts,
        &ties,
        changed_events,
        changed_graces,
    ))
}

fn part_skeleton_changed(before: &Part, after: &Part) -> bool {
    if before.staves().len() != after.staves().len() {
        return true;
    }
    for (s1, s2) in before.staves().iter().zip(after.staves()) {
        if s1.id() != s2.id() || s1.voices().len() != s2.voices().len() {
            return true;
        }
        for (v1, v2) in s1.voices().iter().zip(s2.voices()) {
            if v1.number() != v2.number() {
                return true;
            }
        }
    }
    false
}

fn skeleton_changed(before: &[Part], after: &[Part]) -> bool {
    if before.len() != after.len() {
        return true;
    }
    for (p1, p2) in before.iter().zip(after) {
        if p1.id() != p2.id() || part_skeleton_changed(p1, p2) {
            return true;
        }
    }
    false
}

fn note_locations(parts: &[Part]) -> HashMap<NoteId, (VoiceSlot, MeasureId)> {
    let mut out = HashMap::new();
    for part in parts {
        for staff in part.staves() {
            for voice in staff.voices() {
                let slot = VoiceSlot::new(staff.id(), voice.number());
                for event in voice.events() {
                    for note in event.notes() {
                        out.insert(note.id(), (slot, event.position().measure()));
                    }
                }
            }
        }
    }
    out
}

/// Lists what changed in the timing and the clips from a snapshot's timeline
/// and media to a draft's.
fn placement(
    base_timeline: &Timeline,
    timeline: &Timeline,
    base_media: &Media,
    media: &Media,
) -> Vec<PlacementChange> {
    let mut changes = Vec::new();
    let (old, new) = (base_timeline.tempo().changes(), timeline.tempo().changes());
    if old != new {
        let first = old
            .iter()
            .zip(new)
            .find(|(before, after)| before != after)
            .map(|(before, after)| before.at().min(after.at()))
            .or_else(|| {
                old.get(new.len())
                    .or(new.get(old.len()))
                    .map(|change| change.at())
            })
            .unwrap_or(PerformancePosition::ORIGIN);
        changes.push(PlacementChange::Tempo { from: first });
    }
    if !base_timeline.occurrences().eq(timeline.occurrences())
        || base_timeline.end() != timeline.end()
    {
        changes.push(PlacementChange::Form);
    }
    if base_media != media {
        for track in media.tracks() {
            let before = base_media.track(track.id()).map_or(&[][..], Track::clips);
            let after = track.clips();
            if before == after {
                continue;
            }
            let earlier: HashMap<ClipId, &Clip> =
                before.iter().map(|clip| (clip.id(), clip)).collect();
            changes.extend(
                after
                    .iter()
                    .filter(|clip| earlier.get(&clip.id()) != Some(clip))
                    .map(|clip| PlacementChange::Clip {
                        track: track.id(),
                        clip: clip.id(),
                    }),
            );
        }
    }
    changes
}

/// Returns the notes of a part whose instrument changed that keep their
/// stored content yet sound differently in the end: their facts on the final
/// instrument, such as a percussion mapping or a string's tuning, differ from
/// their facts on the base instrument.
///
/// The batch's net effect decides, not its steps: a sound mapped and
/// unmapped again changes nothing, and a note that leaves a sound and comes
/// back after its mapping went has changed. Notes whose stored content or
/// written duration changed are found by [`compare`] and [`compare_graces`].
/// Only the notes of this part are visited, once.
fn effectively_changed(
    base: &Part,
    part: &Part,
    events: &HashMap<VoiceSlot, Vec<Event>>,
    graces: &HashMap<VoiceSlot, Vec<GraceEvent>>,
) -> Vec<NoteId> {
    let base_notes: HashMap<NoteId, &Note> = base
        .staves()
        .iter()
        .flat_map(Staff::voices)
        .flat_map(|voice| {
            let ordinary = voice.events().iter().flat_map(|event| event.notes().iter());
            let grace = voice.grace_events().iter().flat_map(|g| g.notes().iter());
            ordinary.chain(grace)
        })
        .map(|note| (note.id(), note))
        .collect();
    let mut changed = Vec::new();
    for staff in part.staves() {
        for voice in staff.voices() {
            let slot = VoiceSlot::new(staff.id(), voice.number());
            let final_events = events.get(&slot).map_or(voice.events(), Vec::as_slice);
            let final_graces = graces
                .get(&slot)
                .map_or(voice.grace_events(), Vec::as_slice);
            let notes = final_events
                .iter()
                .flat_map(|event| event.notes().iter())
                .chain(final_graces.iter().flat_map(|g| g.notes().iter()));
            for note in notes {
                if let Some(&before) = base_notes.get(&note.id())
                    && before == note
                    && note_facts(base.id(), base.instrument(), before).ok()
                        != note_facts(part.id(), part.instrument(), note).ok()
                {
                    changed.push(note.id());
                }
            }
        }
    }
    changed
}

fn compare(
    original: &[Event],
    events: &[Event],
    slot: VoiceSlot,
    spans: &mut HashMap<Cell, (LocalOffset, LocalOffset)>,
    touched: &mut HashSet<NoteId>,
) -> bool {
    let prefix = original
        .iter()
        .zip(events)
        .take_while(|(old, new)| old == new)
        .count();
    let suffix = original[prefix..]
        .iter()
        .rev()
        .zip(events[prefix..].iter().rev())
        .take_while(|(old, new)| old == new)
        .count();
    let original = &original[prefix..original.len() - suffix];
    let events = &events[prefix..events.len() - suffix];
    if original.is_empty() && events.is_empty() {
        return false;
    }
    let mut before: HashMap<EventId, &Event> =
        original.iter().map(|event| (event.id(), event)).collect();
    for event in events {
        match before.remove(&event.id()) {
            Some(old) if old == event => {}
            Some(old) => {
                widen(spans, slot, old);
                widen(spans, slot, event);
                let notes = event.notes().iter();
                if old.written_value() == event.written_value() {
                    let differ = notes.filter(|note| !old.notes().contains(note));
                    touched.extend(differ.map(Note::id));
                } else {
                    touched.extend(notes.map(Note::id));
                }
            }
            None => {
                widen(spans, slot, event);
                touched.extend(event.notes().iter().map(Note::id));
            }
        }
    }
    for deleted in before.into_values() {
        widen(spans, slot, deleted);
    }
    true
}

fn compare_graces(
    original: &[GraceEvent],
    graces: &[GraceEvent],
    slot: VoiceSlot,
    spans: &mut HashMap<Cell, (LocalOffset, LocalOffset)>,
    touched: &mut HashSet<NoteId>,
) -> bool {
    if original == graces {
        return false;
    }
    let mut before: HashMap<GraceEventId, &GraceEvent> =
        original.iter().map(|g| (g.id(), g)).collect();
    for grace in graces {
        match before.remove(&grace.id()) {
            Some(old) if old == grace => {}
            Some(old) => {
                widen_grace(spans, slot, old);
                widen_grace(spans, slot, grace);
                let differ = grace
                    .notes()
                    .iter()
                    .filter(|note| !old.notes().contains(note));
                touched.extend(differ.map(Note::id));
            }
            None => {
                widen_grace(spans, slot, grace);
                touched.extend(grace.notes().iter().map(Note::id));
            }
        }
    }
    for deleted in before.into_values() {
        widen_grace(spans, slot, deleted);
    }
    true
}

fn widen(spans: &mut HashMap<Cell, (LocalOffset, LocalOffset)>, slot: VoiceSlot, event: &Event) {
    let (onset, end) = (event.position().offset(), event.end());
    let span = spans
        .entry((slot, event.position().measure()))
        .or_insert((onset, end));
    span.0 = span.0.min(onset);
    span.1 = span.1.max(end);
}

fn widen_grace(
    spans: &mut HashMap<Cell, (LocalOffset, LocalOffset)>,
    slot: VoiceSlot,
    grace: &GraceEvent,
) {
    let onset = grace.position().offset();
    let span = spans
        .entry((slot, grace.position().measure()))
        .or_insert((onset, onset));
    span.0 = span.0.min(onset);
    span.1 = span.1.max(onset);
}

/// Builds a score from the draft's parts with changed voice events and grace
/// events replaced, preserving untouched branches, markings and ties.
fn rebuild_score(
    parts: &[Part],
    ties: &[Tie],
    mut changed_events: HashMap<VoiceSlot, Vec<Event>>,
    mut changed_graces: HashMap<VoiceSlot, Vec<GraceEvent>>,
) -> Score {
    let touched_staves: HashSet<StaffId> = changed_events
        .keys()
        .chain(changed_graces.keys())
        .map(|slot| slot.staff())
        .collect();
    let mut rebuilt = Vec::with_capacity(parts.len());
    for part in parts {
        if !part
            .staves()
            .iter()
            .any(|staff| touched_staves.contains(&staff.id()))
        {
            rebuilt.push(part.clone());
            continue;
        }
        let mut staves = Vec::with_capacity(part.staves().len());
        for staff in part.staves() {
            if !touched_staves.contains(&staff.id()) {
                staves.push(staff.clone());
                continue;
            }
            let mut voices = Vec::with_capacity(staff.voices().len());
            for voice in staff.voices() {
                let slot = VoiceSlot::new(staff.id(), voice.number());
                let events = changed_events.remove(&slot);
                let graces = changed_graces.remove(&slot);
                if events.is_some() || graces.is_some() {
                    voices.push(voice.with_events_and_graces(events, graces));
                } else {
                    voices.push(voice.clone());
                }
            }
            staves.push(staff.with_voices(voices));
        }
        rebuilt.push(part.with_staves(staves));
    }
    Score::new(rebuilt)
        .expect("draft score respects Score::MAX_PARTS")
        .with_ties(ties.iter().copied())
        .expect("draft ties respect Score::MAX_TIES")
}
