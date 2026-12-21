//! Staging and validating one atomic batch of commands.
//!
//! A [`Draft`] applies commands to a candidate copy without changing the
//! session snapshot. Voices are keyed by stable [`VoiceSlot`] so structural
//! edits (adding or deleting parts, staves, voices or measures) never shift
//! keys. Untouched parts, staves and voices stay shared with the snapshot.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::edit::{
    RetunedPitchNote, Rewritten, checked, fretted, percussion_note, pitched_note, refretted,
    retune_note_preserve_frets, retune_note_preserve_pitches, rewritten, rewritten_on,
    written_note,
};
use crate::identity::{IdentitySequence, IdentityValue};
use crate::proposal::writes_of;
use crate::score::{TieEnd, TieShape};
use crate::validation::{fits_measure, follows, note_facts, written_pitch};
use crate::{
    Alteration, Anchor, Clef, ClefChange, Clip, ClipId, Command, CommandResult, CopyScope,
    Dependency, Dynamic, DynamicMark, EditError, Event, EventId, EventRef, FrettedInstrument,
    GraceEvent, GraceEventId, GraceKind, InstrumentAssignment, KeyChange, KeySignature,
    LocalOffset, Measure, MeasureFormPlacement, MeasureId, MeasureKind, MeasurePosition, Media,
    Note, NoteId, NoteInput, NoteRef, Occurrence, OccurrenceLink, OrdinaryLength, Part, PartId,
    PercussionSoundId, PerformancePosition, PlacementChange, Project, Proposal, RegionSpan,
    Rejection, RepeatMarker, RetuneAmbiguity, RetunePolicy, Score, SourceFrame, SourceId,
    SourceRange, SpelledPitch, Staff, StaffId, StringNumber, StructureError, TempoChange, TempoMap,
    TempoMark, Tie, TimeSignature, Timeline, Track, TrackId, ValueError, Voice, VoiceNumber,
    VoiceSlot, WrittenTempo, WrittenValue,
};

/// An ordinary event by its measure's grid index and local onset.
type TimeKey = (usize, LocalOffset);

/// A grace event by its measure's grid index, local offset and sequence slot.
type GraceTimeKey = (usize, LocalOffset, u16);

/// The grid index and length of each measure.
type Measures = HashMap<MeasureId, (usize, OrdinaryLength)>;

/// Where a note lives in the draft's lazy index.
#[derive(Clone, Copy)]
enum NoteHome {
    Ordinary(EventId),
    Grace(GraceEventId),
}

/// The candidate of one batch.
pub(crate) struct Draft<'a> {
    base_score_present: bool,
    base_parts: &'a [Part],
    base_ties: &'a [Tie],
    has_score: bool,
    parts: Vec<Part>,
    ties: Vec<Tie>,
    measures: Measures,
    /// Edited ordinary event lists by stable `VoiceSlot`.
    voices: HashMap<VoiceSlot, Vec<Event>>,
    /// Edited grace event lists by stable `VoiceSlot`.
    grace_voices: HashMap<VoiceSlot, Vec<GraceEvent>>,
    /// Lazy index of events, grace events and notes, invalidated on structural
    /// changes.
    index: Option<Index>,
    identities: IdentitySequence,
    results: Vec<CommandResult>,
    touched_cells: Vec<Cell>,
    seen_cells: HashSet<Cell>,
    /// Whether the batch passed the budget of recorded cells and reads the
    /// whole document instead.
    cells_compact: bool,
    created_parts: HashSet<PartId>,
    created_staves: HashSet<StaffId>,
    created_measures: HashSet<MeasureId>,
    created_events: HashSet<EventId>,
    created_grace_events: HashSet<GraceEventId>,
    created_notes: HashSet<NoteId>,
    created_clips: HashSet<ClipId>,
    contributors: HashMap<NoteId, Vec<usize>>,
    base_timeline: &'a Timeline,
    base_media: &'a Media,
    timeline: Timeline,
    media: Media,
    reads: Vec<Dependency>,
    seen_reads: HashSet<Dependency>,
}

/// One voice within one measure.
pub(crate) type Cell = (VoiceSlot, MeasureId);

/// Where the events, grace events and notes of the draft live.
struct Index {
    events: HashMap<EventId, (VoiceSlot, TimeKey)>,
    graces: HashMap<GraceEventId, (VoiceSlot, GraceTimeKey)>,
    notes: HashMap<NoteId, NoteHome>,
}

/// The result of a batch whose commands all applied, ready for validation.
pub(crate) struct Finished {
    /// The new score, or `None` when the score did not change.
    pub(crate) score: Option<Option<Score>>,
    /// The identities still free after the batch.
    pub(crate) identities: IdentitySequence,
    /// What each command did, in command order.
    pub(crate) results: Vec<CommandResult>,
    /// The spans that changed, in the order commands first touched them,
    /// then those changed after the budget of recorded cells, in score order
    /// and grid order.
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
    /// What changed in the timing and the clips.
    pub(crate) placement: Vec<PlacementChange>,
    /// Facts other than voices and measures that commands read.
    pub(crate) reads: Vec<Dependency>,
    /// Every fact that this batch would write.
    pub(crate) writes: Vec<Dependency>,
}

impl<'a> Draft<'a> {
    /// Starts a draft on a validated snapshot.
    pub(crate) fn new(snapshot: &'a Project) -> Self {
        let measures = build_measures(snapshot.timeline());
        let base_score_present = snapshot.score().is_some();
        let base_parts = snapshot.score().map_or(&[][..], Score::parts);
        let base_ties = snapshot.score().map_or(&[][..], Score::ties);
        Self {
            base_score_present,
            base_parts,
            base_ties,
            has_score: base_score_present,
            parts: base_parts.to_vec(),
            ties: base_ties.to_vec(),
            measures,
            voices: HashMap::new(),
            grace_voices: HashMap::new(),
            index: None,
            identities: snapshot.identity_sequence(),
            results: Vec::new(),
            touched_cells: Vec::new(),
            seen_cells: HashSet::new(),
            cells_compact: false,
            created_parts: HashSet::new(),
            created_staves: HashSet::new(),
            created_measures: HashSet::new(),
            created_events: HashSet::new(),
            created_grace_events: HashSet::new(),
            created_notes: HashSet::new(),
            created_clips: HashSet::new(),
            contributors: HashMap::new(),
            base_timeline: snapshot.timeline(),
            base_media: snapshot.media(),
            timeline: snapshot.timeline().clone(),
            media: snapshot.media().clone(),
            reads: Vec::new(),
            seen_reads: HashSet::new(),
        }
    }

    /// Returns the identities still free after the commands applied so far.
    pub(crate) fn identities(&self) -> IdentitySequence {
        self.identities
    }

    /// Applies one command to the draft.
    pub(crate) fn apply(&mut self, command: &Command) -> Result<(), Rejection> {
        match *command {
            Command::InsertNote {
                voice,
                position,
                value,
                input,
            } => self.insert(voice, position, value, Some(input)),
            Command::InsertRest {
                voice,
                position,
                value,
            } => self.insert(voice, position, value, None),
            Command::AddChordTone { event, input } => self.add_tone(event, input),
            Command::ChangeFret {
                note,
                fingering,
                key,
            } => self.change_note(
                note,
                CommandResult::FretChanged { note },
                |part, instrument, current| {
                    refretted(part, instrument, current, fingering, key).map_err(Rejection::Note)
                },
            ),
            Command::ChangeWrittenPitch {
                note,
                written,
                string,
            } => self.change_note(
                note,
                CommandResult::WrittenPitchChanged { note },
                |part, instrument, current| match string {
                    Some(string) => rewritten_on(part, instrument, current, written, string)
                        .map_err(Rejection::Note),
                    None => match rewritten(part, instrument, current, written)
                        .map_err(Rejection::Note)?
                    {
                        Rewritten::Note(note) => Ok(note),
                        Rewritten::ChooseString(choices) => Err(Rejection::ChooseString(choices)),
                        Rewritten::Unplayable => Err(Rejection::NoPlayableString),
                    },
                },
            ),
            Command::ChangeAccidental {
                note,
                alteration,
                string,
            } => self.change_accidental(note, alteration, string),
            Command::ChangePercussionSound { note, sound } => self.change_note(
                note,
                CommandResult::PercussionSoundChanged { note },
                |_part, instrument, current| {
                    percussion_note(instrument, current.id(), sound).map_err(Rejection::Note)
                },
            ),
            Command::ChangeDuration { event, value } => self.change_duration(event, value),
            Command::DeleteEvent { event } => self.delete_event(event),
            Command::DeleteNote { note } => self.delete_note(note),
            Command::InsertGraceNote {
                voice,
                position,
                sequence,
                kind,
                value,
                input,
            } => self.insert_grace_note(voice, position, sequence, kind, value, input),
            Command::DeleteGraceEvent { grace } => self.delete_grace_event(grace),
            Command::AddTie { from, to } => self.add_tie(from, to),
            Command::RemoveTie { from, to } => self.remove_tie(from, to),
            Command::SetClef {
                staff,
                position,
                clef,
            } => self.set_clef(staff, position, clef),
            Command::RemoveClef { staff, position } => self.remove_clef(staff, position),
            Command::SetWrittenKey {
                staff,
                measure,
                key,
            } => self.set_written_key(staff, measure, key),
            Command::RemoveWrittenKey { staff, measure } => self.remove_written_key(staff, measure),
            Command::SetDynamic {
                staff,
                position,
                voice,
                dynamic,
            } => self.set_dynamic(staff, position, voice, dynamic),
            Command::RemoveDynamic {
                staff,
                position,
                voice,
            } => self.remove_dynamic(staff, position, voice),
            Command::SetWrittenTempo { position, mark } => self.set_written_tempo(position, mark),
            Command::RemoveWrittenTempo { position } => self.remove_written_tempo(position),
            Command::SetRepeatMarkers { ref marker } => self.set_repeat_markers(marker),
            Command::AddPart {
                ref instrument,
                staves,
                voices_per_staff,
            } => self.add_part(instrument.clone(), staves, voices_per_staff),
            Command::DeletePart { part } => self.delete_part(part),
            Command::AddStaff { part, voices } => self.add_staff(part, voices),
            Command::DeleteStaff { staff } => self.delete_staff(staff),
            Command::AddVoice { staff, voice } => self.add_voice(staff, voice),
            Command::InsertMeasure {
                before,
                length,
                time_signature,
                kind,
                form,
            } => self.insert_measure(before, length, time_signature, kind, form),
            Command::SetMeasureLength {
                measure,
                length,
                time_signature,
                kind,
            } => self.set_measure_length(measure, length, time_signature, kind),
            Command::DeleteMeasure { measure } => self.delete_measure(measure),
            Command::CopyMeasures {
                ref source,
                target_start,
                ref scope,
            } => self.copy_measures(source, target_start, scope),
            Command::SetTempo { at, mark } => self.set_tempo(at, mark),
            Command::RemoveTempo { at } => self.remove_tempo(at),
            Command::ChangeForm { ref order } => self.change_form(order),
            Command::AddClip {
                track,
                source,
                range,
                ref anchor,
                link,
            } => self.add_clip(track, source, range, anchor, link),
            Command::SplitClip { clip, at } => self.split_clip(clip, at),
            Command::UnlinkClip { clip } => self.unlink_clip(clip),
            Command::RetunePart {
                part,
                ref instrument,
                ref policy,
            } => self.retune_part(part, instrument, policy),
            Command::RemapPercussion { part, sound, midi } => {
                self.remap_percussion(part, sound, midi)
            }
        }
    }

    /// Finishes the draft and computes canonical minimal diffs and write sets.
    pub(crate) fn finish(self) -> Finished {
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
        let timeline = (self.timeline != *self.base_timeline).then_some(self.timeline);
        let media = (self.media != *self.base_media).then_some(self.media);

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
            .chain(structure_changed.then_some(Dependency::ScoreStructure));
        let writes = writes_of(&region, &placement, facts);

        Finished {
            score: rebuilt_score,
            identities: self.identities,
            results: self.results,
            region,
            touched,
            // Past the budget the batch reads the whole document, which
            // covers every cell.
            touched_cells: if self.cells_compact {
                Vec::new()
            } else {
                self.touched_cells
            },
            created_notes: self.created_notes,
            contributors: self.contributors,
            timeline,
            media,
            placement,
            reads: self.reads,
            writes,
        }
    }

    // -------------------------------------------------------------------------
    // Note, event, grace, tie, and marking commands
    // -------------------------------------------------------------------------

    /// Inserts an event with one note, or a rest when `input` is `None`.
    fn insert(
        &mut self,
        slot: VoiceSlot,
        position: MeasurePosition,
        value: WrittenValue,
        input: Option<NoteInput>,
    ) -> Result<(), Rejection> {
        self.require_voice(slot)?;
        let measure = position.measure();
        let (measure_index, measure_length) = self.require_measure(measure)?;
        if self.voice_events_slice(slot).len() >= Voice::MAX_EVENTS {
            return Err(Rejection::TooManyEvents(slot));
        }
        let mut identities = self.identities;
        let id = issue(&mut identities)?;
        let (event, note) = match input {
            Some(input) => {
                let note = self.new_note(slot, issue(&mut identities)?, input)?;
                let note_id = note.id();
                let event = Event::new(id, position, value, note).map_err(Rejection::Value)?;
                (event, Some(note_id))
            }
            None => (
                Event::rest(id, position, value).map_err(Rejection::Value)?,
                None,
            ),
        };
        if !fits_measure(event.end(), measure_length) {
            return Err(Rejection::MeasureOverflow {
                position,
                end: event.end(),
                measure_length,
            });
        }
        let time = (measure_index, position.offset());
        let at = free_place(&self.measures, self.voice_events_slice(slot), time, &event)
            .map_err(|other| Rejection::Overlap { voice: slot, other })?;
        self.identities = identities;
        self.mark(slot, measure);
        self.created_events.insert(id);
        if let Some(note) = note {
            self.created_notes.insert(note);
            self.contributors.insert(note, vec![self.results.len()]);
        }
        self.register_event(slot, time, &event);
        self.voice_events_mut(slot).insert(at, event);
        self.results.push(match note {
            Some(note) => CommandResult::NoteInserted { event: id, note },
            None => CommandResult::RestInserted { event: id },
        });
        Ok(())
    }

    /// Adds a note to an ordinary event that is not a rest.
    fn add_tone(&mut self, target: EventRef, input: NoteInput) -> Result<(), Rejection> {
        let (slot, time, id) = self.locate_event(target)?;
        let (_, event) = self.event(slot, time, id)?;
        if event.is_rest() {
            return Err(Rejection::RestHasNoNotes(id));
        }
        let mut identities = self.identities;
        let note = self.new_note(slot, issue(&mut identities)?, input)?;
        let note_id = note.id();
        let (at, event) = self.event(slot, time, id)?;
        let event = event.with_added_note(note).map_err(Rejection::Value)?;
        let measure = event.position().measure();
        self.identities = identities;
        self.created_notes.insert(note_id);
        self.contributors.insert(note_id, vec![self.results.len()]);
        self.mark(slot, measure);
        if let Some(index) = &mut self.index {
            index.notes.insert(note_id, NoteHome::Ordinary(id));
        }
        self.voice_events_mut(slot)[at] = event;
        self.results.push(CommandResult::ChordToneAdded {
            event: id,
            note: note_id,
        });
        Ok(())
    }

    /// Changes the accidental of a pitched or fretted note while keeping its
    /// written step and octave.
    fn change_accidental(
        &mut self,
        note: NoteId,
        alteration: Alteration,
        string: Option<StringNumber>,
    ) -> Result<(), Rejection> {
        self.change_note(
            note,
            CommandResult::AccidentalChanged { note },
            |part, instrument, current| {
                let current_written = written_pitch(part, instrument, current)
                    .map_err(|_| Rejection::Note(EditError::WrongInstrumentKind))?;
                let target =
                    SpelledPitch::new(current_written.step(), alteration, current_written.octave())
                        .map_err(Rejection::Value)?;
                match string {
                    Some(string) => rewritten_on(part, instrument, current, target, string)
                        .map_err(Rejection::Note),
                    None => match rewritten(part, instrument, current, target)
                        .map_err(Rejection::Note)?
                    {
                        Rewritten::Note(updated) => Ok(updated),
                        Rewritten::ChooseString(choices) => Err(Rejection::ChooseString(choices)),
                        Rewritten::Unplayable => Err(Rejection::NoPlayableString),
                    },
                }
            },
        )
    }

    /// Replaces a note of an ordinary or a grace event with the result of an
    /// edit to it.
    ///
    /// Both homes share the instrument rules of the edit. A grace note keeps
    /// its grace event's identity, place, sequence, kind and written value,
    /// so it keeps its zero metrical extent. A note this batch created is
    /// named only through its creating command, never by its raw identity.
    fn change_note(
        &mut self,
        id: NoteId,
        result: CommandResult,
        edit: impl FnOnce(PartId, &InstrumentAssignment, &Note) -> Result<Note, Rejection>,
    ) -> Result<(), Rejection> {
        if self.created_notes.contains(&id) {
            return Err(Rejection::UnknownNote(id));
        }
        let home = *self
            .index()
            .notes
            .get(&id)
            .ok_or(Rejection::UnknownNote(id))?;
        let (slot, current) = match home {
            NoteHome::Ordinary(event_id) => {
                let &(slot, time) = self
                    .index()
                    .events
                    .get(&event_id)
                    .ok_or(Rejection::UnknownNote(id))?;
                let (_, event) = self.event(slot, time, event_id)?;
                (
                    slot,
                    event.notes().iter().find(|note| note.id() == id).cloned(),
                )
            }
            NoteHome::Grace(grace_id) => {
                let &(slot, time) = self
                    .index()
                    .graces
                    .get(&grace_id)
                    .ok_or(Rejection::UnknownNote(id))?;
                let (_, grace) = self.grace(slot, time, grace_id)?;
                (
                    slot,
                    grace.notes().iter().find(|note| note.id() == id).cloned(),
                )
            }
        };
        let current = current.ok_or(Rejection::UnknownNote(id))?;
        let part = self
            .part_of_staff(slot.staff())
            .ok_or(Rejection::UnknownNote(id))?;
        let part_id = part.id();
        let instrument = part.instrument().clone();
        let note = checked(part_id, &instrument, edit(part_id, &instrument, &current)?)
            .map_err(Rejection::Note)?;
        let changed = note != current;
        let measure = match home {
            NoteHome::Ordinary(event_id) => {
                let &(_, time) = self
                    .index()
                    .events
                    .get(&event_id)
                    .ok_or(Rejection::UnknownNote(id))?;
                let (at, event) = self.event(slot, time, event_id)?;
                let event = event.with_replaced_note(note);
                let measure = event.position().measure();
                self.voice_events_mut(slot)[at] = event;
                measure
            }
            NoteHome::Grace(grace_id) => {
                let &(_, time) = self
                    .index()
                    .graces
                    .get(&grace_id)
                    .ok_or(Rejection::UnknownNote(id))?;
                let (at, grace) = self.grace(slot, time, grace_id)?;
                let grace = grace.with_replaced_note(note);
                let measure = grace.position().measure();
                self.grace_events_mut(slot)[at] = grace;
                measure
            }
        };
        self.mark(slot, measure);
        if changed {
            let command = self.results.len();
            self.contributors.entry(id).or_default().push(command);
        }
        self.results.push(result);
        Ok(())
    }

    /// Gives an event another written value.
    fn change_duration(&mut self, target: EventRef, value: WrittenValue) -> Result<(), Rejection> {
        let (slot, time, id) = self.locate_event(target)?;
        let (at, current) = self.event(slot, time, id)?;
        let changed = current.written_value() != value;
        let event = current
            .with_written_value(value)
            .map_err(Rejection::Value)?;
        let position = event.position();
        let &(_, measure_length) = self
            .measures
            .get(&position.measure())
            .ok_or(Rejection::UnknownEvent(id))?;
        if !fits_measure(event.end(), measure_length) {
            return Err(Rejection::MeasureOverflow {
                position,
                end: event.end(),
                measure_length,
            });
        }
        let events = self.voice_events_slice(slot);
        if let Some(next) = events.get(at + 1).filter(|next| overlaps(&event, next)) {
            return Err(Rejection::Overlap {
                voice: slot,
                other: next.id(),
            });
        }
        self.mark(slot, position.measure());
        if changed {
            let command = self.results.len();
            for note in event.notes() {
                self.contributors
                    .entry(note.id())
                    .or_default()
                    .push(command);
            }
        }
        self.voice_events_mut(slot)[at] = event;
        self.results
            .push(CommandResult::DurationChanged { event: id });
        Ok(())
    }

    /// Deletes an ordinary event, its notes, and any ties attached to them.
    fn delete_event(&mut self, target: EventRef) -> Result<(), Rejection> {
        let (slot, time, id) = self.locate_event(target)?;
        let (at, _) = self.event(slot, time, id)?;
        let event = self.voice_events_mut(slot).remove(at);
        let notes: Vec<NoteId> = event.notes().iter().map(Note::id).collect();
        self.remove_ties_for(&notes);
        if let Some(index) = &mut self.index {
            index.events.remove(&id);
            for note in &notes {
                index.notes.remove(note);
            }
        }
        self.mark(slot, event.position().measure());
        self.results
            .push(CommandResult::EventDeleted { event: id, notes });
        Ok(())
    }

    /// Deletes a single note from an ordinary or grace chord, removing the
    /// event too when it was the sole note, and cleans up any attached ties.
    fn delete_note(&mut self, id: NoteId) -> Result<(), Rejection> {
        if self.created_notes.contains(&id) {
            return Err(Rejection::UnknownNote(id));
        }
        let home = *self
            .index()
            .notes
            .get(&id)
            .ok_or(Rejection::UnknownNote(id))?;
        match home {
            NoteHome::Ordinary(event_id) => {
                let &(slot, time) = self
                    .index()
                    .events
                    .get(&event_id)
                    .ok_or(Rejection::UnknownNote(id))?;
                let (at, event) = self.event(slot, time, event_id)?;
                let measure = event.position().measure();
                let updated = event.without_note(id);
                let event_deleted = updated.is_none();
                match updated {
                    Some(kept) => {
                        self.voice_events_mut(slot)[at] = kept;
                    }
                    None => {
                        self.voice_events_mut(slot).remove(at);
                        if let Some(index) = &mut self.index {
                            index.events.remove(&event_id);
                        }
                    }
                }
                if let Some(index) = &mut self.index {
                    index.notes.remove(&id);
                }
                self.remove_ties_for(&[id]);
                self.mark(slot, measure);
                self.results.push(CommandResult::NoteDeleted {
                    note: id,
                    event_deleted,
                });
                Ok(())
            }
            NoteHome::Grace(grace_id) => {
                let &(slot, time) = self
                    .index()
                    .graces
                    .get(&grace_id)
                    .ok_or(Rejection::UnknownNote(id))?;
                let (at, grace) = self.grace(slot, time, grace_id)?;
                let measure = grace.position().measure();
                let updated = grace.without_note(id);
                let event_deleted = updated.is_none();
                match updated {
                    Some(kept) => {
                        self.grace_events_mut(slot)[at] = kept;
                    }
                    None => {
                        self.grace_events_mut(slot).remove(at);
                        if let Some(index) = &mut self.index {
                            index.graces.remove(&grace_id);
                        }
                    }
                }
                if let Some(index) = &mut self.index {
                    index.notes.remove(&id);
                }
                self.mark(slot, measure);
                self.results.push(CommandResult::NoteDeleted {
                    note: id,
                    event_deleted,
                });
                Ok(())
            }
        }
    }

    /// Inserts a zero-duration grace event with one note at `(position, sequence)`.
    fn insert_grace_note(
        &mut self,
        slot: VoiceSlot,
        position: MeasurePosition,
        sequence: u16,
        kind: GraceKind,
        value: WrittenValue,
        input: NoteInput,
    ) -> Result<(), Rejection> {
        self.require_voice(slot)?;
        let measure = position.measure();
        let (measure_index, measure_length) = self.require_measure(measure)?;
        if position.offset().value() > measure_length.value() {
            return Err(Rejection::GraceOutOfMeasure {
                position,
                measure_length,
            });
        }
        if self.grace_events_slice(slot).len() >= Voice::MAX_GRACE_EVENTS {
            return Err(Rejection::TooManyGraceEvents(slot));
        }
        let key = (measure_index, position.offset(), sequence);
        let at = match search_grace(&self.measures, self.grace_events_slice(slot), key) {
            Ok(_) => {
                return Err(Rejection::DuplicateGracePosition {
                    voice: slot,
                    position,
                    sequence,
                });
            }
            Err(at) => at,
        };
        let mut identities = self.identities;
        let grace_id: GraceEventId = issue(&mut identities)?;
        let note = self.new_note(slot, issue(&mut identities)?, input)?;
        let note_id = note.id();
        let grace = GraceEvent::new(grace_id, position, sequence, kind, value, note)
            .map_err(Rejection::Value)?;
        self.identities = identities;
        self.mark(slot, measure);
        self.created_grace_events.insert(grace_id);
        self.created_notes.insert(note_id);
        self.contributors.insert(note_id, vec![self.results.len()]);
        if let Some(index) = &mut self.index {
            index.graces.insert(grace_id, (slot, key));
            index.notes.insert(note_id, NoteHome::Grace(grace_id));
        }
        self.grace_events_mut(slot).insert(at, grace);
        self.results.push(CommandResult::GraceNoteInserted {
            grace: grace_id,
            note: note_id,
        });
        Ok(())
    }

    /// Deletes a grace event and its notes.
    fn delete_grace_event(&mut self, id: GraceEventId) -> Result<(), Rejection> {
        if self.created_grace_events.contains(&id) {
            return Err(Rejection::UnknownGraceEvent(id));
        }
        let &(slot, time) = self
            .index()
            .graces
            .get(&id)
            .ok_or(Rejection::UnknownGraceEvent(id))?;
        let (at, _) = self.grace(slot, time, id)?;
        let grace = self.grace_events_mut(slot).remove(at);
        let notes: Vec<NoteId> = grace.notes().iter().map(Note::id).collect();
        if let Some(index) = &mut self.index {
            index.graces.remove(&id);
            for note in &notes {
                index.notes.remove(note);
            }
        }
        self.mark(slot, grace.position().measure());
        self.results
            .push(CommandResult::GraceEventDeleted { grace: id, notes });
        Ok(())
    }

    /// Adds a tie between two compatible ordinary notes.
    fn add_tie(&mut self, from_ref: NoteRef, to_ref: NoteRef) -> Result<(), Rejection> {
        let from = self.resolve_note_ref(from_ref)?;
        let to = self.resolve_note_ref(to_ref)?;
        if from == to {
            return Err(invalid_tie(StructureError::SelfTie(from)));
        }
        let (from_slot, from_end, from_midi) = self
            .ordinary_note_info(from)
            .ok_or(invalid_tie(StructureError::UnknownTieNote(from)))?;
        let (to_slot, to_end, to_midi) = self
            .ordinary_note_info(to)
            .ok_or(invalid_tie(StructureError::UnknownTieNote(to)))?;
        let (from_m, to_m) = (from_end.measure, to_end.measure);
        if from_slot != to_slot {
            return Err(invalid_tie(StructureError::CrossVoiceTie { from, to }));
        }
        let (Some(fm), Some(tm)) = (from_midi, to_midi) else {
            return Err(invalid_tie(StructureError::PercussionTie { from, to }));
        };
        if fm != tm {
            return Err(invalid_tie(StructureError::TiePitchMismatch { from, to }));
        }
        let tie = Tie::new(from, to);
        if self.ties.contains(&tie) {
            return Err(invalid_tie(StructureError::DuplicateTie { from, to }));
        }
        if self.ties.len() >= Score::MAX_TIES {
            return Err(invalid_tie(StructureError::TooManyTies));
        }

        let adjacent_pairs = self.timeline.adjacent_form_pairs();
        let shape = TieShape::of(from_end, to_end, |first, second| {
            adjacent_pairs.contains_key(&(first, second))
        })
        .ok_or(invalid_tie(StructureError::InvalidTieAdjacency {
            from,
            to,
        }))?;
        let is_intra = shape == TieShape::Within;
        let is_cross = shape == TieShape::Across;

        // Check non-ambiguity against existing ties.
        let existing_ties = self.ties.clone();
        for existing in existing_ties {
            let Some((_, existing_from, _)) = self.ordinary_note_info(existing.from()) else {
                continue;
            };
            let Some((_, existing_to, _)) = self.ordinary_note_info(existing.to()) else {
                continue;
            };
            let (ef_m, et_m) = (existing_from.measure, existing_to.measure);
            // An existing tie is valid, so only its shape is asked.
            let existing_intra =
                TieShape::of(existing_from, existing_to, |_, _| true) == Some(TieShape::Within);
            if is_intra && existing_intra && (existing.from() == from || existing.to() == to) {
                return Err(invalid_tie(StructureError::AmbiguousTie { from, to }));
            }
            if is_cross
                && !existing_intra
                && ((existing.from() == from && et_m == to_m)
                    || (ef_m == from_m && existing.to() == to))
            {
                return Err(invalid_tie(StructureError::AmbiguousTie { from, to }));
            }
        }

        self.mark(from_slot, from_m);
        self.mark(to_slot, to_m);
        self.read(Dependency::Tie {
            voice: from_slot,
            from_measure: from_m,
            to_measure: to_m,
        });
        self.ties.push(tie);
        self.results.push(CommandResult::TieAdded { from, to });
        Ok(())
    }

    /// Removes an existing tie.
    fn remove_tie(&mut self, from: NoteId, to: NoteId) -> Result<(), Rejection> {
        if self.created_notes.contains(&from) || self.created_notes.contains(&to) {
            return Err(Rejection::UnknownTie { from, to });
        }
        let target = Tie::new(from, to);
        let pos = self
            .ties
            .iter()
            .position(|&t| t == target)
            .ok_or(Rejection::UnknownTie { from, to })?;
        if let (Some((slot, from_end, _)), Some((_, to_end, _))) =
            (self.ordinary_note_info(from), self.ordinary_note_info(to))
        {
            self.mark(slot, from_end.measure);
            self.mark(slot, to_end.measure);
            self.read(Dependency::Tie {
                voice: slot,
                from_measure: from_end.measure,
                to_measure: to_end.measure,
            });
        }
        self.ties.remove(pos);
        self.results.push(CommandResult::TieRemoved { from, to });
        Ok(())
    }

    fn set_clef(
        &mut self,
        staff_id: StaffId,
        position: MeasurePosition,
        clef: Clef,
    ) -> Result<(), Rejection> {
        let (part_index, staff_index) = self.locate_staff(staff_id)?;
        let part_id = self.parts[part_index].id();
        let is_percussion = matches!(
            self.parts[part_index].instrument(),
            InstrumentAssignment::Percussion(_)
        );
        if clef.is_percussion() != is_percussion {
            return Err(invalid_marking(StructureError::ClefOnWrongInstrument {
                part: part_id,
                staff: staff_id,
                clef,
            }));
        }
        let (m_index, m_len) = self.require_measure(position.measure())?;
        if position.offset().value() >= m_len.value() {
            return Err(invalid_marking(StructureError::MarkingOutOfMeasure {
                position,
                measure_length: m_len,
            }));
        }
        self.read_staff_context(part_id, staff_id);

        let staff = &self.parts[part_index].staves()[staff_index];
        let mut clefs = staff.clefs().to_vec();
        let target_key = (m_index, position.offset());
        let change = ClefChange::new(position, clef);
        match clefs.binary_search_by_key(&target_key, |c| {
            (
                self.measures
                    .get(&c.position().measure())
                    .map_or(usize::MAX, |&(i, _)| i),
                c.position().offset(),
            )
        }) {
            Ok(idx) => clefs[idx] = change,
            Err(idx) => {
                if clefs.len() >= Staff::MAX_CLEFS {
                    return Err(invalid_marking(StructureError::TooManyClefs(staff_id)));
                }
                clefs.insert(idx, change);
            }
        }
        self.replace_staff_markings(
            part_index,
            staff_index,
            clefs.into(),
            Arc::from(self.parts[part_index].staves()[staff_index].key_changes()),
            Arc::from(self.parts[part_index].staves()[staff_index].dynamics()),
        );
        self.results.push(CommandResult::ClefSet {
            staff: staff_id,
            position,
        });
        Ok(())
    }

    fn remove_clef(
        &mut self,
        staff_id: StaffId,
        position: MeasurePosition,
    ) -> Result<(), Rejection> {
        let (part_index, staff_index) = self.locate_staff(staff_id)?;
        let part_id = self.parts[part_index].id();
        self.read_staff_context(part_id, staff_id);
        let staff = &self.parts[part_index].staves()[staff_index];
        let mut clefs = staff.clefs().to_vec();
        let pos = clefs
            .iter()
            .position(|c| c.position() == position)
            .ok_or(Rejection::MissingMarking)?;
        clefs.remove(pos);
        self.replace_staff_markings(
            part_index,
            staff_index,
            clefs.into(),
            Arc::from(self.parts[part_index].staves()[staff_index].key_changes()),
            Arc::from(self.parts[part_index].staves()[staff_index].dynamics()),
        );
        self.results.push(CommandResult::ClefRemoved {
            staff: staff_id,
            position,
        });
        Ok(())
    }

    fn set_written_key(
        &mut self,
        staff_id: StaffId,
        measure: MeasureId,
        key: KeySignature,
    ) -> Result<(), Rejection> {
        let (part_index, staff_index) = self.locate_staff(staff_id)?;
        let part_id = self.parts[part_index].id();
        let Some(transposition) = self.parts[part_index].instrument().transposition() else {
            return Err(invalid_marking(StructureError::KeySignatureOnPercussion {
                part: part_id,
                staff: staff_id,
            }));
        };
        let (m_index, _) = self.require_measure(measure)?;
        if transposition.concert_key(key).is_none() {
            return Err(invalid_marking(StructureError::UnrepresentableConcertKey {
                part: part_id,
                staff: staff_id,
                measure,
                written: key,
            }));
        }
        self.read_staff_context(part_id, staff_id);

        let staff = &self.parts[part_index].staves()[staff_index];
        let mut keys = staff.key_changes().to_vec();
        let change = KeyChange::new(measure, key);
        match keys.binary_search_by_key(&m_index, |k| {
            self.measures
                .get(&k.measure())
                .map_or(usize::MAX, |&(i, _)| i)
        }) {
            Ok(idx) => keys[idx] = change,
            Err(idx) => {
                if keys.len() >= Staff::MAX_KEY_CHANGES {
                    return Err(invalid_marking(StructureError::TooManyKeyChanges(staff_id)));
                }
                keys.insert(idx, change);
            }
        }
        self.replace_staff_markings(
            part_index,
            staff_index,
            Arc::from(self.parts[part_index].staves()[staff_index].clefs()),
            keys.into(),
            Arc::from(self.parts[part_index].staves()[staff_index].dynamics()),
        );
        self.results.push(CommandResult::WrittenKeySet {
            staff: staff_id,
            measure,
        });
        Ok(())
    }

    fn remove_written_key(
        &mut self,
        staff_id: StaffId,
        measure: MeasureId,
    ) -> Result<(), Rejection> {
        let (part_index, staff_index) = self.locate_staff(staff_id)?;
        let part_id = self.parts[part_index].id();
        self.read_staff_context(part_id, staff_id);
        let staff = &self.parts[part_index].staves()[staff_index];
        let mut keys = staff.key_changes().to_vec();
        let pos = keys
            .iter()
            .position(|k| k.measure() == measure)
            .ok_or(Rejection::MissingMarking)?;
        keys.remove(pos);
        self.replace_staff_markings(
            part_index,
            staff_index,
            Arc::from(self.parts[part_index].staves()[staff_index].clefs()),
            keys.into(),
            Arc::from(self.parts[part_index].staves()[staff_index].dynamics()),
        );
        self.results.push(CommandResult::WrittenKeyRemoved {
            staff: staff_id,
            measure,
        });
        Ok(())
    }

    fn set_dynamic(
        &mut self,
        staff_id: StaffId,
        position: MeasurePosition,
        voice: Option<VoiceNumber>,
        dynamic: Dynamic,
    ) -> Result<(), Rejection> {
        let (part_index, staff_index) = self.locate_staff(staff_id)?;
        let part_id = self.parts[part_index].id();
        if let Some(v) = voice
            && self.parts[part_index].staves()[staff_index]
                .voice(v)
                .is_none()
        {
            return Err(invalid_marking(StructureError::UnknownDynamicVoice {
                staff: staff_id,
                voice: v,
            }));
        }
        let (m_index, m_len) = self.require_measure(position.measure())?;
        if position.offset().value() >= m_len.value() {
            return Err(invalid_marking(StructureError::MarkingOutOfMeasure {
                position,
                measure_length: m_len,
            }));
        }
        self.read_staff_context(part_id, staff_id);

        let staff = &self.parts[part_index].staves()[staff_index];
        let mut dynamics = staff.dynamics().to_vec();
        let target_key = (
            m_index,
            position.offset(),
            voice.map_or(0, VoiceNumber::get),
        );
        let mark = DynamicMark::new(position, voice, dynamic);
        match dynamics.binary_search_by_key(&target_key, |d| {
            (
                self.measures
                    .get(&d.position().measure())
                    .map_or(usize::MAX, |&(i, _)| i),
                d.position().offset(),
                d.voice_scope().map_or(0, VoiceNumber::get),
            )
        }) {
            Ok(idx) => dynamics[idx] = mark,
            Err(idx) => {
                if dynamics.len() >= Staff::MAX_DYNAMICS {
                    return Err(invalid_marking(StructureError::TooManyDynamics(staff_id)));
                }
                dynamics.insert(idx, mark);
            }
        }
        self.replace_staff_markings(
            part_index,
            staff_index,
            Arc::from(self.parts[part_index].staves()[staff_index].clefs()),
            Arc::from(self.parts[part_index].staves()[staff_index].key_changes()),
            dynamics.into(),
        );
        self.results.push(CommandResult::DynamicSet {
            staff: staff_id,
            position,
            voice,
        });
        Ok(())
    }

    fn remove_dynamic(
        &mut self,
        staff_id: StaffId,
        position: MeasurePosition,
        voice: Option<VoiceNumber>,
    ) -> Result<(), Rejection> {
        let (part_index, staff_index) = self.locate_staff(staff_id)?;
        let part_id = self.parts[part_index].id();
        self.read_staff_context(part_id, staff_id);
        let staff = &self.parts[part_index].staves()[staff_index];
        let mut dynamics = staff.dynamics().to_vec();
        let pos = dynamics
            .iter()
            .position(|d| d.position() == position && d.voice_scope() == voice)
            .ok_or(Rejection::MissingMarking)?;
        dynamics.remove(pos);
        self.replace_staff_markings(
            part_index,
            staff_index,
            Arc::from(self.parts[part_index].staves()[staff_index].clefs()),
            Arc::from(self.parts[part_index].staves()[staff_index].key_changes()),
            dynamics.into(),
        );
        self.results.push(CommandResult::DynamicRemoved {
            staff: staff_id,
            position,
            voice,
        });
        Ok(())
    }

    fn set_written_tempo(
        &mut self,
        position: MeasurePosition,
        mark: TempoMark,
    ) -> Result<(), Rejection> {
        let (_, m_len) = self.require_measure(position.measure())?;
        if position.offset().value() >= m_len.value() {
            return Err(invalid_marking(StructureError::MarkingOutOfMeasure {
                position,
                measure_length: m_len,
            }));
        }
        self.read(Dependency::Document);
        self.read(Dependency::Grid);
        let mut list: Vec<WrittenTempo> = self
            .timeline
            .written_tempos()
            .iter()
            .copied()
            .filter(|wt| wt.position() != position)
            .collect();
        if list.len() >= Timeline::MAX_WRITTEN_TEMPOS {
            return Err(invalid_marking(StructureError::TooManyWrittenTempos));
        }
        list.push(WrittenTempo::new(position, mark));
        self.timeline = self
            .timeline
            .clone()
            .with_written_tempos(list)
            .map_err(invalid_marking)?;
        self.results
            .push(CommandResult::WrittenTempoSet { position });
        Ok(())
    }

    fn remove_written_tempo(&mut self, position: MeasurePosition) -> Result<(), Rejection> {
        self.read(Dependency::Document);
        self.read(Dependency::Grid);
        let mut list = self.timeline.written_tempos().to_vec();
        let pos = list
            .iter()
            .position(|wt| wt.position() == position)
            .ok_or(Rejection::MissingMarking)?;
        list.remove(pos);
        self.timeline = self
            .timeline
            .clone()
            .with_written_tempos(list)
            .map_err(invalid_marking)?;
        self.results
            .push(CommandResult::WrittenTempoRemoved { position });
        Ok(())
    }

    fn set_repeat_markers(&mut self, marker: &RepeatMarker) -> Result<(), Rejection> {
        let measure = marker.measure();
        self.require_measure(measure)?;
        self.read(Dependency::Document);
        self.read(Dependency::Grid);
        let mut list: Vec<RepeatMarker> = self
            .timeline
            .repeat_markers()
            .iter()
            .filter(|m| m.measure() != measure)
            .cloned()
            .collect();
        if !marker.is_plain() {
            list.push(marker.clone());
        }
        self.timeline = self
            .timeline
            .clone()
            .with_repeat_markers(list)
            .map_err(invalid_marking)?;
        self.results
            .push(CommandResult::RepeatMarkersSet { measure });
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Structural score, measure and copy commands
    // -------------------------------------------------------------------------

    fn add_part(
        &mut self,
        instrument: InstrumentAssignment,
        staves_count: u8,
        voices_per_staff: u8,
    ) -> Result<(), Rejection> {
        if staves_count == 0 {
            return Err(Rejection::ZeroStaves);
        }
        if usize::from(staves_count) > Part::MAX_STAVES {
            return Err(Rejection::TooManyNewStaves);
        }
        if voices_per_staff == 0 {
            return Err(Rejection::Value(ValueError::ZeroVoiceNumber));
        }
        if self.parts.len() >= Score::MAX_PARTS {
            return Err(invalid_structure(StructureError::TooManyParts));
        }
        self.read(Dependency::Document);
        self.read(Dependency::ScoreStructure);

        let mut identities = self.identities;
        let part_id: PartId = issue(&mut identities)?;
        let mut staves = Vec::with_capacity(usize::from(staves_count));
        let mut staff_ids = Vec::with_capacity(usize::from(staves_count));
        for _ in 0..staves_count {
            let sid: StaffId = issue(&mut identities)?;
            let mut voices = Vec::with_capacity(usize::from(voices_per_staff));
            for v in 1..=voices_per_staff {
                let vn = VoiceNumber::new(v).map_err(Rejection::Value)?;
                voices.push(Voice::new(vn, []).map_err(invalid_structure)?);
            }
            staves.push(Staff::new(sid, voices).map_err(invalid_structure)?);
            staff_ids.push(sid);
        }
        let part = Part::new(part_id, instrument, staves).map_err(invalid_structure)?;

        self.identities = identities;
        self.has_score = true;
        self.created_parts.insert(part_id);
        for &sid in &staff_ids {
            self.created_staves.insert(sid);
        }
        self.parts.push(part);
        self.index = None;
        self.results.push(CommandResult::PartAdded {
            part: part_id,
            staves: staff_ids,
        });
        Ok(())
    }

    fn delete_part(&mut self, part_id: PartId) -> Result<(), Rejection> {
        if self.created_parts.contains(&part_id) {
            return Err(Rejection::UnknownPart(part_id));
        }
        let part_index = self
            .parts
            .iter()
            .position(|p| p.id() == part_id)
            .ok_or(Rejection::UnknownPart(part_id))?;
        self.read(Dependency::Document);
        self.read(Dependency::ScoreStructure);
        self.read(Dependency::Instrument(part_id));

        let removed_part = self.parts.remove(part_index);
        let mut deleted_notes = Vec::new();
        for staff in removed_part.staves() {
            for voice in staff.voices() {
                let slot = VoiceSlot::new(staff.id(), voice.number());
                let events = self
                    .voices
                    .remove(&slot)
                    .unwrap_or_else(|| voice.events().to_vec());
                for event in &events {
                    for note in event.notes() {
                        deleted_notes.push(note.id());
                    }
                }
                self.grace_voices.remove(&slot);
            }
        }
        self.remove_ties_for(&deleted_notes);
        self.index = None;
        self.results
            .push(CommandResult::PartDeleted { part: part_id });
        Ok(())
    }

    fn add_staff(&mut self, part_id: PartId, voices_count: u8) -> Result<(), Rejection> {
        if self.created_parts.contains(&part_id) {
            return Err(Rejection::UnknownPart(part_id));
        }
        if voices_count == 0 {
            return Err(Rejection::Value(ValueError::ZeroVoiceNumber));
        }
        let part_index = self
            .parts
            .iter()
            .position(|p| p.id() == part_id)
            .ok_or(Rejection::UnknownPart(part_id))?;
        if self.parts[part_index].staves().len() >= Part::MAX_STAVES {
            return Err(invalid_structure(StructureError::TooManyStaves(part_id)));
        }
        self.read(Dependency::Document);
        self.read(Dependency::ScoreStructure);
        self.read(Dependency::Instrument(part_id));

        let mut identities = self.identities;
        let staff_id: StaffId = issue(&mut identities)?;
        let mut voices = Vec::with_capacity(usize::from(voices_count));
        for v in 1..=voices_count {
            let vn = VoiceNumber::new(v).map_err(Rejection::Value)?;
            voices.push(Voice::new(vn, []).map_err(invalid_structure)?);
        }
        let staff = Staff::new(staff_id, voices).map_err(invalid_structure)?;

        self.identities = identities;
        self.created_staves.insert(staff_id);
        let mut staves = self.parts[part_index].staves().to_vec();
        staves.push(staff);
        self.parts[part_index] = self.parts[part_index].with_staves(staves);
        self.index = None;
        self.results.push(CommandResult::StaffAdded {
            part: part_id,
            staff: staff_id,
        });
        Ok(())
    }

    fn delete_staff(&mut self, staff_id: StaffId) -> Result<(), Rejection> {
        if self.created_staves.contains(&staff_id) {
            return Err(Rejection::UnknownStaff(staff_id));
        }
        let (part_index, staff_index) = self.locate_staff(staff_id)?;
        let part_id = self.parts[part_index].id();
        self.read(Dependency::Document);
        self.read(Dependency::ScoreStructure);
        self.read(Dependency::Instrument(part_id));
        self.read(Dependency::StaffMarkings(staff_id));

        let mut staves = self.parts[part_index].staves().to_vec();
        let removed_staff = staves.remove(staff_index);
        self.parts[part_index] = self.parts[part_index].with_staves(staves);

        let mut deleted_notes = Vec::new();
        for voice in removed_staff.voices() {
            let slot = VoiceSlot::new(staff_id, voice.number());
            let events = self
                .voices
                .remove(&slot)
                .unwrap_or_else(|| voice.events().to_vec());
            for event in &events {
                for note in event.notes() {
                    deleted_notes.push(note.id());
                }
            }
            self.grace_voices.remove(&slot);
        }
        self.remove_ties_for(&deleted_notes);
        self.index = None;
        self.results.push(CommandResult::StaffDeleted {
            part: part_id,
            staff: staff_id,
        });
        Ok(())
    }

    fn add_voice(&mut self, staff_id: StaffId, voice_number: VoiceNumber) -> Result<(), Rejection> {
        if self.created_staves.contains(&staff_id) {
            return Err(Rejection::UnknownStaff(staff_id));
        }
        let (part_index, staff_index) = self.locate_staff(staff_id)?;
        let slot = VoiceSlot::new(staff_id, voice_number);
        {
            let staff = &self.parts[part_index].staves()[staff_index];
            if staff.voice(voice_number).is_some() {
                return Err(Rejection::DuplicateVoice(slot));
            }
            if staff.voices().len() >= Staff::MAX_VOICES {
                return Err(invalid_structure(StructureError::TooManyVoices(staff_id)));
            }
        }
        self.read(Dependency::Document);
        self.read(Dependency::ScoreStructure);
        self.read(Dependency::StaffMarkings(staff_id));

        let staff = &self.parts[part_index].staves()[staff_index];
        let mut voices = staff.voices().to_vec();
        voices.push(Voice::new(voice_number, []).map_err(invalid_structure)?);
        let updated_staff = staff.with_voices(voices);
        let mut staves = self.parts[part_index].staves().to_vec();
        staves[staff_index] = updated_staff;
        self.parts[part_index] = self.parts[part_index].with_staves(staves);
        self.index = None;
        self.results.push(CommandResult::VoiceAdded { voice: slot });
        Ok(())
    }

    fn insert_measure(
        &mut self,
        before: Option<MeasureId>,
        length: OrdinaryLength,
        time_signature: Option<TimeSignature>,
        kind: MeasureKind,
        form_placement: MeasureFormPlacement,
    ) -> Result<(), Rejection> {
        if let Some(target) = before
            && (self.created_measures.contains(&target) || !self.measures.contains_key(&target))
        {
            return Err(Rejection::UnknownMeasure(target));
        }
        if self.timeline.measures().len() >= Timeline::MAX_OCCURRENCES {
            return Err(Rejection::Form(StructureError::FormTooLong));
        }
        self.read(Dependency::Document);
        self.read(Dependency::Grid);
        self.read(Dependency::Form);

        let mut identities = self.identities;
        let new_id: MeasureId = issue(&mut identities)?;
        let new_measure = make_measure(new_id, length, time_signature, kind)?;

        let mut measures = self.timeline.measures().to_vec();
        let grid_pos = match before {
            Some(target) => measures
                .iter()
                .position(|m| m.id() == target)
                .ok_or(Rejection::UnknownMeasure(target))?,
            None => measures.len(),
        };
        measures.insert(grid_pos, new_measure);

        let mut order: Vec<MeasureId> = self.timeline.form().collect();
        match form_placement {
            MeasureFormPlacement::GridOnly => {}
            MeasureFormPlacement::InForm => match before {
                None => order.push(new_id),
                Some(target) => {
                    let mut matches = order.iter().enumerate().filter(|&(_, &m)| m == target);
                    let first = matches.next().map(|(i, _)| i);
                    let second = matches.next();
                    match (first, second) {
                        (Some(pos), None) => order.insert(pos, new_id),
                        _ => return Err(Rejection::AmbiguousFormPlacement(target)),
                    }
                }
            },
        }

        let candidate = self
            .timeline
            .with_measures_and_form(
                measures,
                order,
                self.timeline.repeat_markers().to_vec(),
                self.timeline.written_tempos().to_vec(),
            )
            .map_err(Rejection::Form)?;
        self.check_clip_links(&candidate)?;

        self.identities = identities;
        self.created_measures.insert(new_id);
        self.timeline = candidate;
        self.measures = build_measures(&self.timeline);
        self.index = None;
        self.results
            .push(CommandResult::MeasureInserted { measure: new_id });
        Ok(())
    }

    fn set_measure_length(
        &mut self,
        measure_id: MeasureId,
        length: OrdinaryLength,
        time_signature: Option<TimeSignature>,
        kind: MeasureKind,
    ) -> Result<(), Rejection> {
        if self.created_measures.contains(&measure_id) || !self.measures.contains_key(&measure_id) {
            return Err(Rejection::UnknownMeasure(measure_id));
        }
        let updated = make_measure(measure_id, length, time_signature, kind)?;
        self.read(Dependency::Document);
        self.read(Dependency::Grid);
        self.read(Dependency::Form);

        // Verify no event, grace event, staff marking or written tempo overflows.
        for part in &self.parts {
            for staff in part.staves() {
                for change in staff.clefs() {
                    if change.position().measure() == measure_id
                        && change.position().offset().value() >= length.value()
                    {
                        return Err(invalid_marking(StructureError::MarkingOutOfMeasure {
                            position: change.position(),
                            measure_length: length,
                        }));
                    }
                }
                for mark in staff.dynamics() {
                    if mark.position().measure() == measure_id
                        && mark.position().offset().value() >= length.value()
                    {
                        return Err(invalid_marking(StructureError::MarkingOutOfMeasure {
                            position: mark.position(),
                            measure_length: length,
                        }));
                    }
                }
                for voice in staff.voices() {
                    let slot = VoiceSlot::new(staff.id(), voice.number());
                    for event in self.voice_events_slice(slot) {
                        if event.position().measure() == measure_id
                            && !fits_measure(event.end(), length)
                        {
                            return Err(Rejection::MeasureOverflow {
                                position: event.position(),
                                end: event.end(),
                                measure_length: length,
                            });
                        }
                    }
                    for grace in self.grace_events_slice(slot) {
                        if grace.position().measure() == measure_id
                            && grace.position().offset().value() > length.value()
                        {
                            return Err(Rejection::GraceOutOfMeasure {
                                position: grace.position(),
                                measure_length: length,
                            });
                        }
                    }
                }
            }
        }
        for wt in self.timeline.written_tempos() {
            if wt.position().measure() == measure_id
                && wt.position().offset().value() >= length.value()
            {
                return Err(invalid_marking(StructureError::MarkingOutOfMeasure {
                    position: wt.position(),
                    measure_length: length,
                }));
            }
        }

        let mut measures = self.timeline.measures().to_vec();
        let idx = measures
            .iter()
            .position(|m| m.id() == measure_id)
            .ok_or(Rejection::UnknownMeasure(measure_id))?;
        measures[idx] = updated;
        let order: Vec<MeasureId> = self.timeline.form().collect();
        let candidate = self
            .timeline
            .with_measures_and_form(
                measures,
                order,
                self.timeline.repeat_markers().to_vec(),
                self.timeline.written_tempos().to_vec(),
            )
            .map_err(Rejection::Form)?;
        self.check_clip_links(&candidate)?;

        self.timeline = candidate;
        self.measures = build_measures(&self.timeline);
        self.results.push(CommandResult::MeasureLengthChanged {
            measure: measure_id,
        });
        Ok(())
    }

    fn delete_measure(&mut self, measure_id: MeasureId) -> Result<(), Rejection> {
        if self.created_measures.contains(&measure_id) || !self.measures.contains_key(&measure_id) {
            return Err(Rejection::UnknownMeasure(measure_id));
        }
        if self.timeline.measures().len() <= 1 {
            return Err(Rejection::LastMeasure(measure_id));
        }
        self.read(Dependency::Document);
        self.read(Dependency::Grid);
        self.read(Dependency::Form);

        let measures: Vec<Measure> = self
            .timeline
            .measures()
            .iter()
            .copied()
            .filter(|m| m.id() != measure_id)
            .collect();
        let order: Vec<MeasureId> = self.timeline.form().filter(|&m| m != measure_id).collect();
        let repeat_markers: Vec<RepeatMarker> = self
            .timeline
            .repeat_markers()
            .iter()
            .filter(|m| m.measure() != measure_id)
            .cloned()
            .collect();
        let written_tempos: Vec<WrittenTempo> = self
            .timeline
            .written_tempos()
            .iter()
            .copied()
            .filter(|wt| wt.position().measure() != measure_id)
            .collect();
        let candidate = self
            .timeline
            .with_measures_and_form(measures, order, repeat_markers, written_tempos)
            .map_err(Rejection::Form)?;
        self.check_clip_links(&candidate)?;

        // Remove all events, grace events, ties and staff markings in `measure_id`.
        let mut deleted_notes = Vec::new();
        let mut slots_to_mark = Vec::new();
        for part_index in 0..self.parts.len() {
            let staff_count = self.parts[part_index].staves().len();
            for staff_index in 0..staff_count {
                let staff = &self.parts[part_index].staves()[staff_index];
                let staff_id = staff.id();
                let clefs: Vec<ClefChange> = staff
                    .clefs()
                    .iter()
                    .copied()
                    .filter(|c| c.position().measure() != measure_id)
                    .collect();
                let keys: Vec<KeyChange> = staff
                    .key_changes()
                    .iter()
                    .copied()
                    .filter(|k| k.measure() != measure_id)
                    .collect();
                let dynamics: Vec<DynamicMark> = staff
                    .dynamics()
                    .iter()
                    .copied()
                    .filter(|d| d.position().measure() != measure_id)
                    .collect();
                if clefs.len() != staff.clefs().len()
                    || keys.len() != staff.key_changes().len()
                    || dynamics.len() != staff.dynamics().len()
                {
                    self.replace_staff_markings(
                        part_index,
                        staff_index,
                        clefs.into(),
                        keys.into(),
                        dynamics.into(),
                    );
                }
                let voice_numbers: Vec<VoiceNumber> = self.parts[part_index].staves()[staff_index]
                    .voices()
                    .iter()
                    .map(Voice::number)
                    .collect();
                for vn in voice_numbers {
                    let slot = VoiceSlot::new(staff_id, vn);
                    let mut touched_here = false;
                    if self
                        .voice_events_slice(slot)
                        .iter()
                        .any(|e| e.position().measure() == measure_id)
                    {
                        let events = self.voice_events_mut(slot);
                        events.retain(|e| {
                            if e.position().measure() == measure_id {
                                for note in e.notes() {
                                    deleted_notes.push(note.id());
                                }
                                false
                            } else {
                                true
                            }
                        });
                        touched_here = true;
                    }
                    if self
                        .grace_events_slice(slot)
                        .iter()
                        .any(|g| g.position().measure() == measure_id)
                    {
                        let graces = self.grace_events_mut(slot);
                        graces.retain(|g| g.position().measure() != measure_id);
                        touched_here = true;
                    }
                    if touched_here {
                        slots_to_mark.push(slot);
                    }
                }
            }
        }
        for slot in slots_to_mark {
            self.mark(slot, measure_id);
        }
        self.remove_ties_for(&deleted_notes);
        self.timeline = candidate;
        self.measures = build_measures(&self.timeline);
        self.index = None;
        self.results.push(CommandResult::MeasureDeleted {
            measure: measure_id,
        });
        Ok(())
    }

    fn copy_measures(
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
        self.remove_ties_for(&overwritten_notes);
        // Copied ties join freshly issued notes, so none of them exists yet.
        self.ties.extend(reconnected_ties);
        self.index = None;
        self.results.push(CommandResult::MeasuresCopied {
            target_measures: target_ids,
            events: minted_events,
            notes: minted_notes,
        });
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Instrument, timing, form, and clip commands
    // -------------------------------------------------------------------------

    /// Retunes a fretted part under an explicit fret-preserving or
    /// pitch-preserving policy.
    fn retune_part(
        &mut self,
        part_id: PartId,
        new_fretted: &FrettedInstrument,
        policy: &RetunePolicy,
    ) -> Result<(), Rejection> {
        if self.created_parts.contains(&part_id) {
            return Err(Rejection::UnknownPart(part_id));
        }
        let part_index = self
            .parts
            .iter()
            .position(|part| part.id() == part_id)
            .ok_or(Rejection::UnknownPart(part_id))?;
        let old_assignment = self.parts[part_index].instrument().clone();
        let InstrumentAssignment::Fretted(old_fretted) = &old_assignment else {
            return Err(Rejection::NotFrettedPart(part_id));
        };

        self.read(Dependency::Document);
        self.read(Dependency::Instrument(part_id));

        let mut explicit_choices: HashMap<NoteId, StringNumber> = HashMap::new();
        if let RetunePolicy::PreservePitches { choices } = policy {
            let mut part_notes = HashSet::new();
            for staff in self.parts[part_index].staves() {
                for voice in staff.voices() {
                    let slot = VoiceSlot::new(staff.id(), voice.number());
                    for event in self.voice_events_slice(slot) {
                        for note in event.notes() {
                            if !self.created_notes.contains(&note.id()) {
                                part_notes.insert(note.id());
                            }
                        }
                    }
                    for grace in self.grace_events_slice(slot) {
                        for note in grace.notes() {
                            if !self.created_notes.contains(&note.id()) {
                                part_notes.insert(note.id());
                            }
                        }
                    }
                }
            }
            for choice in choices {
                if explicit_choices
                    .insert(choice.note, choice.string)
                    .is_some()
                {
                    return Err(Rejection::DuplicateRetuneChoice(choice.note));
                }
                if !part_notes.contains(&choice.note) {
                    return Err(Rejection::RetuneChoiceNotInPart {
                        part: part_id,
                        note: choice.note,
                    });
                }
            }
        }

        let new_assignment = InstrumentAssignment::Fretted(new_fretted.clone());
        let mut updated_voices: Vec<(VoiceSlot, Vec<Event>, Vec<MeasureId>)> = Vec::new();
        let mut updated_graces: Vec<(VoiceSlot, Vec<GraceEvent>, Vec<MeasureId>)> = Vec::new();
        let mut ambiguities: Vec<RetuneAmbiguity> = Vec::new();
        let mut newly_affected_notes: Vec<NoteId> = Vec::new();

        let slots: Vec<VoiceSlot> = self.parts[part_index]
            .staves()
            .iter()
            .flat_map(|s| {
                s.voices()
                    .iter()
                    .map(move |v| VoiceSlot::new(s.id(), v.number()))
            })
            .collect();

        let staff_key_schedules: HashMap<StaffId, Vec<(usize, KeySignature)>> = self.parts
            [part_index]
            .staves()
            .iter()
            .map(|staff| {
                let keys = staff
                    .key_changes()
                    .iter()
                    .filter_map(|kc| {
                        self.measures
                            .get(&kc.measure())
                            .map(|&(idx, _)| (idx, kc.written()))
                    })
                    .collect();
                (staff.id(), keys)
            })
            .collect();

        let effective_concert_key =
            |staff_id: StaffId, measure: MeasureId, fallback: KeySignature| -> KeySignature {
                let Some(&(target_idx, _)) = self.measures.get(&measure) else {
                    return fallback;
                };
                let Some(keys) = staff_key_schedules.get(&staff_id) else {
                    return fallback;
                };
                let mut active = None;
                for &(idx, written) in keys {
                    if idx <= target_idx {
                        active = Some(written);
                    } else {
                        break;
                    }
                }
                active
                    .and_then(|written| new_fretted.transposition().concert_key(written))
                    .unwrap_or(fallback)
            };

        let mut adapt_note = |staff_id: StaffId,
                              measure: MeasureId,
                              note: &Note,
                              event_changed: &mut bool|
         -> Result<Note, Rejection> {
            let adapted = match policy {
                RetunePolicy::PreserveFrets { fallback_key } => {
                    let concert_key = effective_concert_key(staff_id, measure, *fallback_key);
                    retune_note_preserve_frets(old_fretted, new_fretted, note, concert_key)
                        .map_err(Rejection::Note)?
                }
                RetunePolicy::PreservePitches { .. } => {
                    let chosen = explicit_choices.get(&note.id()).copied();
                    match retune_note_preserve_pitches(old_fretted, new_fretted, note, chosen)
                        .map_err(Rejection::Note)?
                    {
                        RetunedPitchNote::Note(updated) => updated,
                        RetunedPitchNote::Ambiguous {
                            note: ambiguous_note,
                            sounding,
                            choices,
                        } => {
                            ambiguities.push(RetuneAmbiguity {
                                note: ambiguous_note,
                                sounding,
                                choices,
                            });
                            note.clone()
                        }
                    }
                }
            };
            if ambiguities.is_empty() {
                let adapted =
                    checked(part_id, &new_assignment, adapted).map_err(Rejection::Note)?;
                let old_facts = note_facts(part_id, &old_assignment, note).ok();
                let new_facts = note_facts(part_id, &new_assignment, &adapted).ok();
                if adapted != *note {
                    *event_changed = true;
                    newly_affected_notes.push(adapted.id());
                } else if old_facts != new_facts {
                    newly_affected_notes.push(adapted.id());
                }
                Ok(adapted)
            } else {
                Ok(adapted)
            }
        };

        for slot in slots {
            let events_slice = self.voice_events_slice(slot).to_vec();
            let mut new_events = Vec::with_capacity(events_slice.len());
            let mut voice_changed = false;
            let mut changed_measures = Vec::new();

            for event in &events_slice {
                let mut new_notes = Vec::with_capacity(event.notes().len());
                let mut event_changed = false;
                for note in event.notes() {
                    new_notes.push(adapt_note(
                        slot.staff(),
                        event.position().measure(),
                        note,
                        &mut event_changed,
                    )?);
                }
                if event_changed {
                    voice_changed = true;
                    changed_measures.push(event.position().measure());
                    let replaced = Event::chord(
                        event.id(),
                        event.position(),
                        event.written_value(),
                        new_notes,
                    )
                    .map_err(Rejection::Value)?;
                    new_events.push(replaced);
                } else {
                    new_events.push(event.clone());
                }
            }
            if voice_changed {
                updated_voices.push((slot, new_events, changed_measures));
            }

            let graces_slice = self.grace_events_slice(slot).to_vec();
            let mut new_graces = Vec::with_capacity(graces_slice.len());
            let mut graces_changed = false;
            let mut grace_measures = Vec::new();

            for grace in &graces_slice {
                let mut new_notes = Vec::with_capacity(grace.notes().len());
                let mut grace_changed = false;
                for note in grace.notes() {
                    new_notes.push(adapt_note(
                        slot.staff(),
                        grace.position().measure(),
                        note,
                        &mut grace_changed,
                    )?);
                }
                if grace_changed {
                    graces_changed = true;
                    grace_measures.push(grace.position().measure());
                    let replaced = GraceEvent::chord(
                        grace.id(),
                        grace.position(),
                        grace.sequence(),
                        grace.kind(),
                        grace.written_value(),
                        new_notes,
                    )
                    .map_err(Rejection::Value)?;
                    new_graces.push(replaced);
                } else {
                    new_graces.push(grace.clone());
                }
            }
            if graces_changed {
                updated_graces.push((slot, new_graces, grace_measures));
            }
        }

        if !ambiguities.is_empty() {
            // A note this batch created has a provisional identity that no
            // choice can name (C6), so the batch has to be split instead.
            let mut created_by: Vec<usize> = ambiguities
                .iter()
                .filter(|ambiguity| self.created_notes.contains(&ambiguity.note))
                .filter_map(|ambiguity| self.contributors.get(&ambiguity.note)?.first().copied())
                .collect();
            if !created_by.is_empty() {
                created_by.sort_unstable();
                created_by.dedup();
                return Err(Rejection::RetuneNeedsSeparateBatch { created_by });
            }
            return Err(Rejection::RetuneChoices(ambiguities));
        }

        let command_index = self.results.len();
        self.parts[part_index] = self.parts[part_index].with_instrument(new_assignment);
        for (slot, new_events, measures) in updated_voices {
            for measure in measures {
                self.mark(slot, measure);
            }
            self.voices.insert(slot, new_events);
        }
        for (slot, new_graces, measures) in updated_graces {
            for measure in measures {
                self.mark(slot, measure);
            }
            self.grace_voices.insert(slot, new_graces);
        }
        for note in newly_affected_notes {
            self.contributors
                .entry(note)
                .or_default()
                .push(command_index);
        }
        self.results
            .push(CommandResult::PartRetuned { part: part_id });
        Ok(())
    }

    /// Remaps the MIDI note of one sound in a percussion kit.
    fn remap_percussion(
        &mut self,
        part_id: PartId,
        sound: PercussionSoundId,
        midi: Option<u8>,
    ) -> Result<(), Rejection> {
        if self.created_parts.contains(&part_id) {
            return Err(Rejection::UnknownPart(part_id));
        }
        let part_index = self
            .parts
            .iter()
            .position(|part| part.id() == part_id)
            .ok_or(Rejection::UnknownPart(part_id))?;
        let old_kit = match self.parts[part_index].instrument() {
            InstrumentAssignment::Percussion(kit) => kit.clone(),
            _ => return Err(Rejection::NotPercussionPart(part_id)),
        };
        self.read(Dependency::Document);
        self.read(Dependency::Instrument(part_id));

        let old_midi = old_kit.sound(sound).and_then(|s| s.midi());
        let new_kit = old_kit
            .with_remapped_midi(sound, midi)
            .map_err(Rejection::Value)?;

        let command_index = self.results.len();
        if old_midi != midi {
            let slots: Vec<VoiceSlot> = self.parts[part_index]
                .staves()
                .iter()
                .flat_map(|s| {
                    s.voices()
                        .iter()
                        .map(move |v| VoiceSlot::new(s.id(), v.number()))
                })
                .collect();
            for slot in slots {
                for event in self.voice_events_slice(slot).to_vec() {
                    for note in event.notes() {
                        if note.percussion_sound() == Some(sound) {
                            self.contributors
                                .entry(note.id())
                                .or_default()
                                .push(command_index);
                        }
                    }
                }
                for grace in self.grace_events_slice(slot).to_vec() {
                    for note in grace.notes() {
                        if note.percussion_sound() == Some(sound) {
                            self.contributors
                                .entry(note.id())
                                .or_default()
                                .push(command_index);
                        }
                    }
                }
            }
        }
        self.parts[part_index] =
            self.parts[part_index].with_instrument(InstrumentAssignment::Percussion(new_kit));
        self.results.push(CommandResult::PercussionRemapped {
            part: part_id,
            sound,
        });
        Ok(())
    }

    /// Sets the linear tempo from a position on, replacing a change there.
    fn set_tempo(&mut self, at: PerformancePosition, mark: TempoMark) -> Result<(), Rejection> {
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
    fn remove_tempo(&mut self, at: PerformancePosition) -> Result<(), Rejection> {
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

    fn retime(&mut self, changes: Vec<TempoChange>) -> Result<(), Rejection> {
        let tempo = TempoMap::new(changes).map_err(Rejection::Tempo)?;
        self.timeline = self.timeline.clone().with_tempo(tempo);
        Ok(())
    }

    /// Plays the measures in another order. Every linked clip must keep the
    /// occurrence and start it links to.
    fn change_form(&mut self, order: &[MeasureId]) -> Result<(), Rejection> {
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

    /// Places a range of a source on an audio track.
    fn add_clip(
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
    fn split_clip(&mut self, clip_id: ClipId, at: SourceFrame) -> Result<(), Rejection> {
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
    fn unlink_clip(&mut self, clip_id: ClipId) -> Result<(), Rejection> {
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

    // -------------------------------------------------------------------------
    // Internal helpers
    // -------------------------------------------------------------------------

    fn check_clip_links(&self, candidate: &Timeline) -> Result<(), Rejection> {
        for track in self.media.tracks() {
            for clip in track.clips() {
                if let Some(link) = clip.link()
                    && !link.holds(candidate)
                {
                    return Err(Rejection::LinkedOccurrence {
                        clip: clip.id(),
                        occurrence: link.occurrence(),
                    });
                }
            }
        }
        Ok(())
    }

    fn read_placement(&mut self) {
        self.read(Dependency::Tempo);
        self.read(Dependency::Form);
    }

    fn read_staff_context(&mut self, part: PartId, staff: StaffId) {
        self.read(Dependency::StaffMarkings(staff));
        self.read(Dependency::Instrument(part));
        self.read(Dependency::Grid);
        self.read(Dependency::Form);
    }

    fn read(&mut self, fact: Dependency) {
        if self.seen_reads.insert(fact) {
            self.reads.push(fact);
        }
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

    fn new_note(&self, slot: VoiceSlot, id: NoteId, input: NoteInput) -> Result<Note, Rejection> {
        let part = self
            .part_of_staff(slot.staff())
            .ok_or(Rejection::UnknownVoice(slot))?;
        let instrument = part.instrument();
        let note = match input {
            NoteInput::Fret { fingering, key } => fretted(instrument, id, fingering, key),
            NoteInput::Written { pitch, string } => written_note(instrument, id, pitch, string),
            NoteInput::Pitched { written } => pitched_note(instrument, id, written),
            NoteInput::Percussion { sound } => percussion_note(instrument, id, sound),
        };
        note.and_then(|note| checked(part.id(), instrument, note))
            .map_err(Rejection::Note)
    }

    fn require_voice(&self, slot: VoiceSlot) -> Result<(), Rejection> {
        if self.created_staves.contains(&slot.staff()) {
            return Err(Rejection::UnknownVoice(slot));
        }
        if self.voice_ref(slot).is_some() {
            Ok(())
        } else {
            Err(Rejection::UnknownVoice(slot))
        }
    }

    fn require_measure(&self, measure: MeasureId) -> Result<(usize, OrdinaryLength), Rejection> {
        if self.created_measures.contains(&measure) {
            return Err(Rejection::UnknownMeasure(measure));
        }
        self.measures
            .get(&measure)
            .copied()
            .ok_or(Rejection::UnknownMeasure(measure))
    }

    fn part_of_staff(&self, staff_id: StaffId) -> Option<&Part> {
        self.parts
            .iter()
            .find(|p| p.staves().iter().any(|s| s.id() == staff_id))
    }

    fn locate_staff(&self, staff_id: StaffId) -> Result<(usize, usize), Rejection> {
        if self.created_staves.contains(&staff_id) {
            return Err(Rejection::UnknownStaff(staff_id));
        }
        for (pi, part) in self.parts.iter().enumerate() {
            if let Some(si) = part.staves().iter().position(|s| s.id() == staff_id) {
                return Ok((pi, si));
            }
        }
        Err(Rejection::UnknownStaff(staff_id))
    }

    fn replace_staff_markings(
        &mut self,
        part_index: usize,
        staff_index: usize,
        clefs: Arc<[ClefChange]>,
        key_changes: Arc<[KeyChange]>,
        dynamics: Arc<[DynamicMark]>,
    ) {
        let mut staves = self.parts[part_index].staves().to_vec();
        staves[staff_index] = staves[staff_index].with_markings(clefs, key_changes, dynamics);
        self.parts[part_index] = self.parts[part_index].with_staves(staves);
    }

    fn voice_ref(&self, slot: VoiceSlot) -> Option<&Voice> {
        self.parts
            .iter()
            .flat_map(Part::staves)
            .find(|s| s.id() == slot.staff())
            .and_then(|s| s.voice(slot.voice()))
    }

    fn voice_events_slice(&self, slot: VoiceSlot) -> &[Event] {
        self.voices.get(&slot).map_or_else(
            || self.voice_ref(slot).map_or(&[][..], Voice::events),
            Vec::as_slice,
        )
    }

    fn voice_events_mut(&mut self, slot: VoiceSlot) -> &mut Vec<Event> {
        if !self.voices.contains_key(&slot) {
            let initial = self
                .voice_ref(slot)
                .map_or_else(Vec::new, |v| v.events().to_vec());
            self.voices.insert(slot, initial);
        }
        self.voices.get_mut(&slot).expect("inserted above")
    }

    fn grace_events_slice(&self, slot: VoiceSlot) -> &[GraceEvent] {
        self.grace_voices.get(&slot).map_or_else(
            || self.voice_ref(slot).map_or(&[][..], Voice::grace_events),
            Vec::as_slice,
        )
    }

    fn grace_events_mut(&mut self, slot: VoiceSlot) -> &mut Vec<GraceEvent> {
        if !self.grace_voices.contains_key(&slot) {
            let initial = self
                .voice_ref(slot)
                .map_or_else(Vec::new, |v| v.grace_events().to_vec());
            self.grace_voices.insert(slot, initial);
        }
        self.grace_voices.get_mut(&slot).expect("inserted above")
    }

    fn locate_event(
        &mut self,
        target: EventRef,
    ) -> Result<(VoiceSlot, TimeKey, EventId), Rejection> {
        let id = match target {
            EventRef::Existing(id) if self.created_events.contains(&id) => {
                return Err(Rejection::UnknownEvent(id));
            }
            EventRef::Existing(id) => id,
            EventRef::Inserted(command) => match self.results.get(command) {
                Some(
                    CommandResult::NoteInserted { event, .. }
                    | CommandResult::RestInserted { event },
                ) => *event,
                _ => return Err(Rejection::NotInserted(command)),
            },
        };
        let &(slot, time) = self
            .index()
            .events
            .get(&id)
            .ok_or(Rejection::UnknownEvent(id))?;
        Ok((slot, time, id))
    }

    fn resolve_note_ref(&self, target: NoteRef) -> Result<NoteId, Rejection> {
        match target {
            NoteRef::Existing(id) if self.created_notes.contains(&id) => {
                Err(Rejection::UnknownNote(id))
            }
            NoteRef::Existing(id) => Ok(id),
            NoteRef::Inserted(command) => match self.results.get(command) {
                Some(
                    CommandResult::NoteInserted { note, .. }
                    | CommandResult::ChordToneAdded { note, .. },
                ) => Ok(*note),
                _ => Err(Rejection::NotInsertedNote(command)),
            },
        }
    }

    /// Returns the voice of an ordinary note, where it sits for the tie
    /// rule, and its sounding MIDI number, or `None` for a grace note or an
    /// unknown one.
    fn ordinary_note_info(&mut self, note_id: NoteId) -> Option<(VoiceSlot, TieEnd, Option<u8>)> {
        let home = *self.index().notes.get(&note_id)?;
        let NoteHome::Ordinary(event_id) = home else {
            return None;
        };
        let &(slot, time) = self.index().events.get(&event_id)?;
        let (_, event) = self.event(slot, time, event_id).ok()?;
        let note = event.notes().iter().find(|n| n.id() == note_id)?;
        let measure = event.position().measure();
        let &(_, measure_length) = self.measures.get(&measure)?;
        Some((
            slot,
            TieEnd {
                measure,
                measure_length,
                onset: event.position().offset(),
                end: event.end(),
            },
            note.sounding().map(SpelledPitch::midi),
        ))
    }

    fn remove_ties_for(&mut self, deleted_notes: &[NoteId]) {
        if deleted_notes.is_empty() || self.ties.is_empty() {
            return;
        }
        let dead: HashSet<NoteId> = deleted_notes.iter().copied().collect();
        self.ties
            .retain(|tie| !dead.contains(&tie.from()) && !dead.contains(&tie.to()));
    }

    fn event(
        &self,
        slot: VoiceSlot,
        time: TimeKey,
        id: EventId,
    ) -> Result<(usize, &Event), Rejection> {
        let events = self.voice_events_slice(slot);
        let at = search(&self.measures, events, time).map_err(|_| Rejection::UnknownEvent(id))?;
        debug_assert_eq!(events[at].id(), id, "the index lost track of an event");
        Ok((at, &events[at]))
    }

    fn grace(
        &self,
        slot: VoiceSlot,
        time: GraceTimeKey,
        id: GraceEventId,
    ) -> Result<(usize, &GraceEvent), Rejection> {
        let graces = self.grace_events_slice(slot);
        let at = search_grace(&self.measures, graces, time)
            .map_err(|_| Rejection::UnknownGraceEvent(id))?;
        debug_assert_eq!(graces[at].id(), id, "the index lost track of a grace event");
        Ok((at, &graces[at]))
    }

    fn index(&mut self) -> &Index {
        let parts = &self.parts;
        let measures = &self.measures;
        let voices = &self.voices;
        let grace_voices = &self.grace_voices;
        self.index
            .get_or_insert_with(|| Index::build(parts, measures, voices, grace_voices))
    }

    fn register_event(&mut self, slot: VoiceSlot, time: TimeKey, event: &Event) {
        if let Some(index) = &mut self.index {
            index.events.insert(event.id(), (slot, time));
            for note in event.notes() {
                index
                    .notes
                    .insert(note.id(), NoteHome::Ordinary(event.id()));
            }
        }
    }

    /// Records that a command touched one voice in one measure. Past
    /// [`Proposal::MAX_CELL_READS`] cells the batch reads the whole document
    /// instead and records no more cells. What changed is found from the
    /// music itself, so the region and the writes stay complete.
    fn mark(&mut self, slot: VoiceSlot, measure: MeasureId) {
        if self.cells_compact {
            return;
        }
        let cell = (slot, measure);
        if self.seen_cells.contains(&cell) {
            return;
        }
        if self.seen_cells.len() >= Proposal::MAX_CELL_READS {
            self.compact_cells();
            return;
        }
        self.seen_cells.insert(cell);
        self.touched_cells.push(cell);
    }

    /// Whether `count` more cells fit the budget of recorded cells. If not,
    /// the batch reads the whole document from now on.
    fn records_cells(&mut self, count: usize) -> bool {
        if self.cells_compact {
            return false;
        }
        if self.seen_cells.len().saturating_add(count) > Proposal::MAX_CELL_READS {
            self.compact_cells();
            return false;
        }
        true
    }

    /// Stops recording cells and depends on the whole document instead.
    fn compact_cells(&mut self) {
        self.cells_compact = true;
        self.read(Dependency::Document);
    }
}

impl Index {
    /// Indexes every event, grace event and note of the draft in one pass.
    fn build(
        parts: &[Part],
        measures: &Measures,
        voices: &HashMap<VoiceSlot, Vec<Event>>,
        grace_voices: &HashMap<VoiceSlot, Vec<GraceEvent>>,
    ) -> Self {
        let count: usize = parts
            .iter()
            .flat_map(Part::staves)
            .flat_map(Staff::voices)
            .map(|voice| voice.events().len())
            .sum();
        let mut index = Self {
            events: HashMap::with_capacity(count),
            graces: HashMap::new(),
            notes: HashMap::with_capacity(count),
        };
        for part in parts {
            for staff in part.staves() {
                for voice in staff.voices() {
                    let slot = VoiceSlot::new(staff.id(), voice.number());
                    let events = voices.get(&slot).map_or(voice.events(), Vec::as_slice);
                    for event in events {
                        let Some(time) = time_key(measures, event) else {
                            continue;
                        };
                        index.events.insert(event.id(), (slot, time));
                        for note in event.notes() {
                            #[cfg(test)]
                            crate::score::visits::record();
                            index
                                .notes
                                .insert(note.id(), NoteHome::Ordinary(event.id()));
                        }
                    }
                    let graces = grace_voices
                        .get(&slot)
                        .map_or(voice.grace_events(), Vec::as_slice);
                    for grace in graces {
                        let Some(time) = grace_time_key(measures, grace) else {
                            continue;
                        };
                        index.graces.insert(grace.id(), (slot, time));
                        for note in grace.notes() {
                            index.notes.insert(note.id(), NoteHome::Grace(grace.id()));
                        }
                    }
                }
            }
        }
        index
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

fn build_measures(timeline: &Timeline) -> Measures {
    timeline
        .measures()
        .iter()
        .enumerate()
        .map(|(index, measure)| (measure.id(), (index, measure.actual_length())))
        .collect()
}

fn make_measure(
    id: MeasureId,
    length: OrdinaryLength,
    time_signature: Option<TimeSignature>,
    kind: MeasureKind,
) -> Result<Measure, Rejection> {
    match time_signature {
        Some(ts) => Measure::with_meter(id, length, ts, kind).map_err(Rejection::Value),
        None => match kind {
            MeasureKind::Regular => Ok(Measure::new(id, length)),
            MeasureKind::Pickup => Err(Rejection::Value(ValueError::PickupRequiresTimeSignature)),
        },
    }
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

fn search(measures: &Measures, events: &[Event], time: TimeKey) -> Result<usize, usize> {
    events.binary_search_by(|event| time_key(measures, event).cmp(&Some(time)))
}

fn search_grace(
    measures: &Measures,
    graces: &[GraceEvent],
    time: GraceTimeKey,
) -> Result<usize, usize> {
    graces.binary_search_by(|grace| grace_time_key(measures, grace).cmp(&Some(time)))
}

fn free_place(
    measures: &Measures,
    events: &[Event],
    time: TimeKey,
    event: &Event,
) -> Result<usize, EventId> {
    match search(measures, events, time) {
        Ok(taken) => Err(events[taken].id()),
        Err(at) => {
            let before = at.checked_sub(1).map(|previous| &events[previous]);
            match (before, events.get(at)) {
                (Some(before), _) if overlaps(before, event) => Err(before.id()),
                (_, Some(after)) if overlaps(event, after) => Err(after.id()),
                _ => Ok(at),
            }
        }
    }
}

fn overlaps(earlier: &Event, later: &Event) -> bool {
    earlier.position().measure() == later.position().measure()
        && !follows(earlier.end(), later.position().offset())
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

fn issue<I: IdentityValue>(identities: &mut IdentitySequence) -> Result<I, Rejection> {
    identities.issue().ok_or(Rejection::IdentitiesExhausted)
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

fn invalid_tie(error: StructureError) -> Rejection {
    Rejection::InvalidTie(Box::new(error))
}

fn invalid_marking(error: StructureError) -> Rejection {
    Rejection::InvalidMarking(Box::new(error))
}

fn invalid_structure(error: StructureError) -> Rejection {
    Rejection::InvalidStructure(Box::new(error))
}

fn time_key(measures: &Measures, event: &Event) -> Option<TimeKey> {
    let &(index, _) = measures.get(&event.position().measure())?;
    Some((index, event.position().offset()))
}

fn grace_time_key(measures: &Measures, grace: &GraceEvent) -> Option<GraceTimeKey> {
    let &(index, _) = measures.get(&grace.position().measure())?;
    Some((index, grace.position().offset(), grace.sequence()))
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

#[cfg(test)]
mod budget_tests {
    use super::*;

    fn empty_project() -> Project {
        let measure = Measure::new(
            MeasureId::new(1).unwrap(),
            OrdinaryLength::new(crate::Rational::new(4, 1).unwrap()).unwrap(),
        );
        Project::new(
            crate::ProjectId::new(1).unwrap(),
            Timeline::new([measure]).unwrap(),
            None,
        )
        .unwrap()
    }

    fn slot() -> VoiceSlot {
        VoiceSlot::new(StaffId::new(1).unwrap(), VoiceNumber::new(1).unwrap())
    }

    #[test]
    fn cell_preflight_compacts_before_recording_an_oversized_footprint() {
        let project = empty_project();
        let mut draft = Draft::new(&project);
        draft.mark(slot(), MeasureId::new(1).unwrap());
        assert!(draft.records_cells(Proposal::MAX_CELL_READS - 1));
        assert!(!draft.cells_compact);
        assert!(!draft.records_cells(Proposal::MAX_CELL_READS));
        assert!(draft.cells_compact);
        assert_eq!(draft.reads, [Dependency::Document]);
        let recorded = draft.touched_cells.len();
        draft.mark(slot(), MeasureId::new(2).unwrap());
        assert_eq!(draft.touched_cells.len(), recorded);
        assert_eq!(draft.seen_cells.len(), recorded);
        assert!(!draft.records_cells(0));
    }

    #[test]
    fn individual_cell_recording_stops_at_its_capacity() {
        let project = empty_project();
        let mut draft = Draft::new(&project);
        // Exercise the private recorder directly, without allocating a score
        // whose cross product happens to hit the same bookkeeping limit.
        for id in 1..=Proposal::MAX_CELL_READS {
            draft.mark(slot(), MeasureId::new(id as u128).unwrap());
        }
        assert_eq!(draft.touched_cells.len(), Proposal::MAX_CELL_READS);
        assert!(!draft.cells_compact);
        let excess = MeasureId::new(Proposal::MAX_CELL_READS as u128 + 1).unwrap();
        draft.mark(slot(), excess);
        assert!(draft.cells_compact);
        assert_eq!(draft.reads, [Dependency::Document]);
        assert_eq!(draft.touched_cells.len(), Proposal::MAX_CELL_READS);
        assert_eq!(draft.seen_cells.len(), Proposal::MAX_CELL_READS);
        assert!(!draft.seen_cells.contains(&(slot(), excess)));
    }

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
