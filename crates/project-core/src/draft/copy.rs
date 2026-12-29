//! Copying measures of music over others, with fresh identities.

use std::collections::{HashMap, HashSet};

use super::{Draft, Measures, grace_time_key, invalid_tie, issue, time_key};
use crate::score::{TieEnd, TieShape};
use crate::validation::fits_measure;
use crate::{
    Command, CommandResult, CopyScope, Dependency, Event, EventId, FrettedTransition, GraceEvent,
    GraceEventId, LocalOffset, Measure, MeasureId, MeasurePosition, Note, NoteId, Rejection, Score,
    StructureError, Tie, Timeline, Voice, VoiceSlot,
};

impl Draft<'_> {
    pub(super) fn copy_measures(
        &mut self,
        source: &[MeasureId],
        target_start: MeasureId,
        scope: &CopyScope,
    ) -> Result<(), Rejection> {
        if source.is_empty() {
            return Err(Rejection::EmptyCopySource);
        }
        for &m in source {
            self.require_measure(m)?;
        }
        let (target_start_idx, _) = self.require_measure(target_start)?;
        let grid = self.timeline.measures();
        if target_start_idx + source.len() > grid.len() {
            return Err(Rejection::CopyTargetOutOfRange);
        }
        let target_measures: Vec<Measure> =
            grid[target_start_idx..target_start_idx + source.len()].to_vec();
        let target_ids: Vec<MeasureId> = target_measures.iter().map(Measure::id).collect();
        let target_set: HashSet<MeasureId> = target_ids.iter().copied().collect();

        // Resolve scoped parts.
        let scoped_parts: Vec<usize> = match scope {
            CopyScope::AllParts => (0..self.parts.len()).collect(),
            CopyScope::Parts(ids) => {
                if ids.is_empty() {
                    return Err(Rejection::EmptyCopyScope);
                }
                let mut indices = Vec::with_capacity(ids.len());
                let mut seen = HashSet::new();
                for &pid in ids {
                    if self.created_parts.contains(&pid) {
                        return Err(Rejection::UnknownPart(pid));
                    }
                    let idx = self
                        .parts
                        .iter()
                        .position(|p| p.id() == pid)
                        .ok_or(Rejection::UnknownPart(pid))?;
                    if seen.insert(idx) {
                        indices.push(idx);
                    }
                }
                indices
            }
        };
        let slots: Vec<VoiceSlot> = scoped_parts
            .iter()
            .flat_map(|&index| self.parts[index].staves())
            .flat_map(|staff| {
                staff
                    .voices()
                    .iter()
                    .map(move |voice| VoiceSlot::new(staff.id(), voice.number()))
            })
            .collect();
        let cells = slots.len().saturating_mul(source.len());
        if cells > Command::MAX_COPY_CELLS {
            return Err(Rejection::CopyTooLarge {
                cells,
                limit: Command::MAX_COPY_CELLS,
            });
        }

        // Check every voice from the draft before cloning anything, so a
        // refusal costs no copies and overlapping source and target ranges
        // stay deterministic. Each voice counts the events it keeps and the
        // events each selected bar adds, found by binary search, and is
        // refused past its limits. Then every selected event must fit its
        // target bar.
        let event_measure = |event: &Event| event.position().measure();
        let grace_measure = |grace: &GraceEvent| grace.position().measure();
        for &slot in &slots {
            let events = self.voice_events_slice(slot);
            let graces = self.grace_events_slice(slot);
            let event_range = |m| measure_range(&self.measures, events, m, event_measure);
            let grace_range = |m| measure_range(&self.measures, graces, m, grace_measure);
            let mut event_count = events.len();
            let mut grace_count = graces.len();
            for &m in &target_ids {
                event_count -= event_range(m).len();
                grace_count -= grace_range(m).len();
            }
            for &m in source {
                event_count = event_count.saturating_add(event_range(m).len());
                if event_count > Voice::MAX_EVENTS {
                    return Err(Rejection::TooManyEvents(slot));
                }
                grace_count = grace_count.saturating_add(grace_range(m).len());
                if grace_count > Voice::MAX_GRACE_EVENTS {
                    return Err(Rejection::TooManyGraceEvents(slot));
                }
            }
            for (&src_m, dst_measure) in source.iter().zip(&target_measures) {
                let length = dst_measure.actual_length();
                let place = |offset| MeasurePosition::new(dst_measure.id(), offset);
                if let Some(ev) = events[event_range(src_m)]
                    .iter()
                    .find(|ev| !fits_measure(ev.end(), length))
                {
                    return Err(Rejection::MeasureOverflow {
                        position: place(ev.position().offset()),
                        end: ev.end(),
                        measure_length: length,
                    });
                }
                if let Some(gr) = graces[grace_range(src_m)]
                    .iter()
                    .find(|gr| gr.position().offset().value() > length.value())
                {
                    return Err(Rejection::GraceOutOfMeasure {
                        position: place(gr.position().offset()),
                        measure_length: length,
                    });
                }
            }
        }

        // Only now clone the selected events, at most a voice's limit of
        // them in each voice.
        struct PlannedVoice {
            slot: VoiceSlot,
            copied_events: Vec<(usize, Event)>, // (selection index, source event)
            copied_graces: Vec<(usize, GraceEvent)>,
        }
        let mut planned_voices: Vec<PlannedVoice> = Vec::with_capacity(slots.len());
        for &slot in &slots {
            let events = self.voice_events_slice(slot);
            let graces = self.grace_events_slice(slot);
            let mut copied_events = Vec::new();
            let mut copied_graces = Vec::new();
            for (idx, &src_m) in source.iter().enumerate() {
                let range = measure_range(&self.measures, events, src_m, event_measure);
                copied_events.extend(events[range].iter().map(|ev| (idx, ev.clone())));
                let range = measure_range(&self.measures, graces, src_m, grace_measure);
                copied_graces.extend(graces[range].iter().map(|gr| (idx, gr.clone())));
            }
            planned_voices.push(PlannedVoice {
                slot,
                copied_events,
                copied_graces,
            });
        }

        // Mint fresh identities and build copied events, grace events & note map.
        let mut identities = self.identities;
        let mut minted_events: Vec<EventId> = Vec::new();
        let mut minted_notes: Vec<NoteId> = Vec::new();
        let mut minted_graces: Vec<GraceEventId> = Vec::new();
        // (source note, selection index) -> new note
        let mut note_map: HashMap<(NoteId, usize), NoteId> = HashMap::new();
        // Each copied ordinary source note: its onset, its end and the
        // selection indices it was copied at.
        let mut copies: HashMap<NoteId, (LocalOffset, LocalOffset, Vec<usize>)> = HashMap::new();
        let mut voice_replacements: Vec<(VoiceSlot, Vec<Event>, Vec<GraceEvent>)> = Vec::new();

        for pv in &planned_voices {
            let mut new_events = Vec::with_capacity(pv.copied_events.len());
            for (idx, src_ev) in &pv.copied_events {
                let dst_m = target_ids[*idx];
                let new_ev_id: EventId = issue(&mut identities)?;
                let pos = MeasurePosition::new(dst_m, src_ev.position().offset());
                let new_ev = if src_ev.is_rest() {
                    Event::rest(new_ev_id, pos, src_ev.written_value()).map_err(Rejection::Value)?
                } else {
                    let mut notes = Vec::with_capacity(src_ev.notes().len());
                    for src_note in src_ev.notes() {
                        let new_note_id: NoteId = issue(&mut identities)?;
                        note_map.insert((src_note.id(), *idx), new_note_id);
                        copies
                            .entry(src_note.id())
                            .or_insert_with(|| {
                                (src_ev.position().offset(), src_ev.end(), Vec::new())
                            })
                            .2
                            .push(*idx);
                        minted_notes.push(new_note_id);
                        notes.push(Note::new(new_note_id, src_note.content()));
                    }
                    Event::chord(new_ev_id, pos, src_ev.written_value(), notes)
                        .map_err(Rejection::Value)?
                        .with_tremolo_bar_vibrato(src_ev.tremolo_bar_vibrato())
                };
                minted_events.push(new_ev_id);
                new_events.push(new_ev);
            }

            let mut new_graces = Vec::with_capacity(pv.copied_graces.len());
            for (idx, src_gr) in &pv.copied_graces {
                let dst_m = target_ids[*idx];
                let new_gr_id: GraceEventId = issue(&mut identities)?;
                let pos = MeasurePosition::new(dst_m, src_gr.position().offset());
                let mut notes = Vec::with_capacity(src_gr.notes().len());
                for src_note in src_gr.notes() {
                    let new_note_id: NoteId = issue(&mut identities)?;
                    minted_notes.push(new_note_id);
                    notes.push(Note::new(new_note_id, src_note.content()));
                }
                minted_graces.push(new_gr_id);
                new_graces.push(src_gr.relocated(new_gr_id, pos, notes));
            }
            voice_replacements.push((pv.slot, new_events, new_graces));
        }

        // Collect old notes in target cells that will be replaced so their ties are removed.
        let mut overwritten_notes = Vec::new();
        for (slot, _, _) in &voice_replacements {
            for ev in self.voice_events_slice(*slot) {
                if target_set.contains(&ev.position().measure()) {
                    for note in ev.notes() {
                        overwritten_notes.push(note.id());
                    }
                }
            }
        }
        let overwritten_set: HashSet<NoteId> = overwritten_notes.iter().copied().collect();
        let surviving_ties = self
            .ties
            .iter()
            .filter(|t| !overwritten_set.contains(&t.from()) && !overwritten_set.contains(&t.to()))
            .count();
        let remaining_ties = Score::MAX_TIES - surviving_ties;

        // Reconnect each tie whose two notes were copied, between their
        // copies, wherever the shared tie rule holds in the destination: in
        // one target bar, or across a bar line that the destination form
        // plays, also back across a repeat or into either ending. Each copy
        // of the first note looks up the bars its target bar leads to, so a
        // tie costs its copies times a bar's successors, not a scan of the
        // selection. A tie with a note outside the selection is not copied.
        let successors = form_successors(&self.timeline);
        let follows = |first: MeasureId, second: MeasureId| {
            successors
                .get(&first)
                .is_some_and(|next| next.contains(&second))
        };
        let target_index: HashMap<MeasureId, usize> = target_ids
            .iter()
            .enumerate()
            .map(|(index, &measure)| (measure, index))
            .collect();
        let target_end = |index: usize, onset: LocalOffset, end: LocalOffset| TieEnd {
            measure: target_ids[index],
            measure_length: target_measures[index].actual_length(),
            onset,
            end,
        };
        let mut reconnected_ties: Vec<Tie> = Vec::new();
        let mut reconnected_set: HashSet<Tie> = HashSet::new();
        for tie in &self.ties {
            let (Some(from_copy), Some(to_copy)) = (copies.get(&tie.from()), copies.get(&tie.to()))
            else {
                continue;
            };
            for &i in &from_copy.2 {
                let Some(&new_from) = note_map.get(&(tie.from(), i)) else {
                    continue;
                };
                // The second note's copies in this target bar and in the
                // bars played right after it, in selection order.
                let mut candidates: Vec<usize> = successors
                    .get(&target_ids[i])
                    .into_iter()
                    .flatten()
                    .filter_map(|measure| target_index.get(measure).copied())
                    .chain(std::iter::once(i))
                    .collect();
                candidates.sort_unstable();
                candidates.dedup();
                for j in candidates {
                    let Some(&new_to) = note_map.get(&(tie.to(), j)) else {
                        continue;
                    };
                    let shape = TieShape::of(
                        target_end(i, from_copy.0, from_copy.1),
                        target_end(j, to_copy.0, to_copy.1),
                        // Distinct candidates came from this bar's actual
                        // successors. Only the same-bar candidate, added for
                        // within-bar ties, needs an explicit self-repeat check.
                        |from, to| from != to || follows(from, to),
                    );
                    let copied = Tie::new(new_from, new_to);
                    if shape.is_some() {
                        append_copied_tie(
                            &mut reconnected_ties,
                            &mut reconnected_set,
                            remaining_ties,
                            copied,
                        )?;
                    }
                }
            }
        }

        // Reconnect only the two source occurrences selected together: in
        // one bar or in successive positions in the source list.
        let surviving_transitions = self
            .transitions
            .edges()
            .filter(|edge| {
                !overwritten_set.contains(&edge.from()) && !overwritten_set.contains(&edge.to())
            })
            .count();
        let mut reconnected_transitions = Vec::new();
        for edge in self.transitions.edges() {
            let (Some((_, _, from_copies)), Some((_, _, to_copies))) =
                (copies.get(&edge.from()), copies.get(&edge.to()))
            else {
                continue;
            };
            let across_bar = usize::from(source[from_copies[0]] != source[to_copies[0]]);
            for &index in from_copies {
                let Some(&to) = note_map.get(&(edge.to(), index + across_bar)) else {
                    continue;
                };
                if surviving_transitions + reconnected_transitions.len() >= Score::MAX_TRANSITIONS {
                    return Err(Rejection::InvalidStructure(Box::new(
                        StructureError::TooManyTransitions,
                    )));
                }
                let from = note_map[&(edge.from(), index)];
                reconnected_transitions.push(FrettedTransition::new(from, to, edge.kind()));
            }
        }

        // Commit the copy into draft state.
        let command_index = self.results.len();
        self.identities = identities;
        for &eid in &minted_events {
            self.created_events.insert(eid);
        }
        for &gid in &minted_graces {
            self.created_grace_events.insert(gid);
        }
        for &nid in &minted_notes {
            self.created_notes.insert(nid);
            self.contributors.insert(nid, vec![command_index]);
        }

        // Every scoped voice reads its source bars, also empty ones, and its
        // target bars: filling either later changes what the copy means. A
        // footprint past the budget reads the whole document instead.
        let distinct_measures = source
            .iter()
            .chain(&target_ids)
            .copied()
            .collect::<HashSet<_>>()
            .len();
        let records_cells = self.records_cells(slots.len().saturating_mul(distinct_measures));
        // Which bars and voices those are is decided where the copy runs: by
        // the grid, also when the copy fills no voice, by the staves and
        // voices of every part in its scope, also of a part that holds no
        // voice now, and for all parts by the parts that exist. A change of
        // any of these advances its fact. Past the budget the whole document
        // stands for them as well.
        self.reach(Dependency::Grid);
        for &part in &scoped_parts {
            self.reach(Dependency::Instrument(self.parts[part].id()));
        }
        if matches!(scope, CopyScope::AllParts) {
            self.reach(Dependency::ScoreStructure);
        }
        for (slot, new_events, new_graces) in voice_replacements {
            if records_cells {
                for &src_m in source {
                    self.mark(slot, src_m);
                }
                for &dst_m in &target_ids {
                    self.mark(slot, dst_m);
                }
            }
            let mut events: Vec<Event> = self
                .voice_events_slice(slot)
                .iter()
                .filter(|e| !target_set.contains(&e.position().measure()))
                .cloned()
                .collect();
            events.extend(new_events);
            events.sort_by_key(|e| time_key(&self.measures, e));
            self.voices.insert(slot, events);

            let mut graces: Vec<GraceEvent> = self
                .grace_events_slice(slot)
                .iter()
                .filter(|g| !target_set.contains(&g.position().measure()))
                .cloned()
                .collect();
            graces.extend(new_graces);
            graces.sort_by_key(|g| grace_time_key(&self.measures, g));
            self.grace_voices.insert(slot, graces);
        }
        self.remove_links_for(&overwritten_notes);
        // Copied ties join freshly issued notes, so none of them exists yet.
        for tie in reconnected_ties {
            self.push_tie(tie);
        }
        for edge in reconnected_transitions {
            self.transitions.set(edge);
        }
        self.index = None;
        self.results.push(CommandResult::MeasuresCopied {
            target_measures: target_ids,
            events: minted_events,
            notes: minted_notes,
        });
        Ok(())
    }
}

/// The index range of the items of one measure in a list sorted by measure
/// grid index, found by binary search.
fn measure_range<T>(
    measures: &Measures,
    items: &[T],
    measure: MeasureId,
    measure_of: impl Fn(&T) -> MeasureId,
) -> std::ops::Range<usize> {
    let Some(&(index, _)) = measures.get(&measure) else {
        return 0..0;
    };
    // The same key the voices are sorted by: see `time_key`.
    let grid = |item: &T| measures.get(&measure_of(item)).map(|&(at, _)| at);
    let start = items.partition_point(|item| grid(item) < Some(index));
    let end = start + items[start..].partition_point(|item| grid(item) == Some(index));
    start..end
}

/// The measures the form plays right after each measure, from the form's
/// adjacent pairs that tie validation also uses. The lists come in no fixed
/// order; callers order what they derive from them.
fn form_successors(timeline: &Timeline) -> HashMap<MeasureId, Vec<MeasureId>> {
    let mut successors: HashMap<MeasureId, Vec<MeasureId>> = HashMap::new();
    for (first, second) in timeline.adjacent_form_pairs().into_keys() {
        successors.entry(first).or_default().push(second);
    }
    successors
}

/// Adds a distinct copied tie only while the slots left by retained ties
/// permit it. A repeated candidate consumes no slot. Check before growing
/// either collection so a many-ending form cannot expand past the limit.
fn append_copied_tie(
    copied: &mut Vec<Tie>,
    seen: &mut HashSet<Tie>,
    remaining: usize,
    tie: Tie,
) -> Result<(), Rejection> {
    if seen.contains(&tie) {
        return Ok(());
    }
    if copied.len() >= remaining {
        return Err(invalid_tie(StructureError::TooManyTies));
    }
    seen.insert(tie);
    copied.push(tie);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_ties_refuse_the_first_unique_candidate_past_remaining_capacity() {
        let tie = |from, to| Tie::new(NoteId::new(from).unwrap(), NoteId::new(to).unwrap());
        let mut copied = Vec::new();
        let mut seen = HashSet::new();
        append_copied_tie(&mut copied, &mut seen, 2, tie(1, 2)).unwrap();
        append_copied_tie(&mut copied, &mut seen, 2, tie(1, 2)).unwrap();
        append_copied_tie(&mut copied, &mut seen, 2, tie(1, 3)).unwrap();
        assert_eq!(copied, [tie(1, 2), tie(1, 3)]);
        assert_eq!(seen.len(), 2);
        assert_eq!(
            append_copied_tie(&mut copied, &mut seen, 2, tie(1, 4)),
            Err(invalid_tie(StructureError::TooManyTies))
        );
        assert_eq!(copied, [tie(1, 2), tie(1, 3)]);
        assert_eq!(seen.len(), 2);
        assert!(!seen.contains(&tie(1, 4)));
        // A duplicate remains harmless even when all remaining slots are used.
        append_copied_tie(&mut copied, &mut seen, 2, tie(1, 2)).unwrap();
        assert_eq!(copied.len(), 2);
    }
}
