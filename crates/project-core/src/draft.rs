//! Staging and validating one atomic batch of commands.
//!
//! A [`Draft`] applies commands to a candidate copy without changing the
//! session snapshot. Voices are keyed by stable [`VoiceSlot`] so structural
//! edits (adding or deleting parts, staves, voices or measures) never shift
//! keys. Untouched parts, staves and voices stay shared with the snapshot.
//!
//! This module owns the evolving state, the one dispatch in [`Draft::apply`]
//! and what several families of commands share or what guards shared state:
//! lookups, the score index, the record of what the batch read and touched,
//! and issuing identities. Each family lives in its own private module with
//! the helpers that only it needs. A family uses this module and never
//! another family. `changes` finishes every batch.

mod changes;
mod copy;
mod instruments;
mod markings;
mod names;
mod notes;
mod placement;
mod structure;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(crate) use changes::{Finished, transplant_score};
pub(crate) use names::{Access, Named};
pub(crate) use notes::bound;

use crate::edit::{Rewritten, percussion_note, refretted, rewritten, rewritten_on};
use crate::identity::{IdentitySequence, IdentityValue};
use crate::transition::TransitionLinks;
use crate::{
    BeatText, ClefChange, ClipId, Command, CommandResult, Dependency, DynamicMark, Event, EventId,
    FrettedTransition, FrettedVibrato, GraceEvent, GraceEventId, KeyChange, LocalOffset, MeasureId,
    Media, NoteId, OrdinaryLength, Part, PartId, PickStroke, Project, Proposal, Rejection, Score,
    SongMetadata, Staff, StaffId, StructureError, Tie, Timeline, Voice, VoiceSlot,
};

/// An ordinary event by its measure's grid index and local onset.
type TimeKey = (usize, LocalOffset);

/// A grace event by its measure's grid index, local offset and sequence slot.
type GraceTimeKey = (usize, LocalOffset, u16);

/// The grid index and length of each measure.
type Measures = HashMap<MeasureId, (usize, OrdinaryLength)>;

struct PlacementMarks {
    tremolo_bar_vibrato: Option<FrettedVibrato>,
    pick_stroke: Option<PickStroke>,
    beat_text: Option<BeatText>,
}

/// Where a note lives in the draft's lazy index.
#[derive(Clone, Copy)]
enum NoteHome {
    Ordinary(EventId),
    Grace(GraceEventId),
}

/// The candidate of one batch. A copy goes on from the same state, which lets
/// a caller finish one to look at it and continue with the other.
#[derive(Clone)]
pub(crate) struct Draft<'a> {
    base_score_present: bool,
    base_parts: &'a [Part],
    base_ties: &'a [Tie],
    base_transitions: &'a [FrettedTransition],
    has_score: bool,
    parts: Vec<Part>,
    ties: Vec<Tie>,
    transitions: TransitionLinks,
    /// Built on the first attempt to set Dead. Counts include both directions,
    /// since a note can participate in more than one tie.
    tie_endpoints: Option<HashMap<NoteId, usize>>,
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
    /// The facts that decide which bars and voices a copy reaches: the grid,
    /// the instrument of each part in its scope and, for all parts, the
    /// parts of the score. Like the recorded cells they give way to the
    /// whole document once the batch has passed the budget. A score holds at
    /// most 256 parts.
    reached: Vec<Dependency>,
    created_parts: HashSet<PartId>,
    created_staves: HashSet<StaffId>,
    created_measures: HashSet<MeasureId>,
    created_events: HashSet<EventId>,
    created_grace_events: HashSet<GraceEventId>,
    created_notes: HashSet<NoteId>,
    created_clips: HashSet<ClipId>,
    /// The notes that earlier batches of a replay created.
    earlier_notes: HashSet<NoteId>,
    contributors: HashMap<NoteId, Vec<usize>>,
    base_timeline: &'a Timeline,
    base_media: &'a Media,
    base_song_metadata: &'a SongMetadata,
    song_metadata: SongMetadata,
    timeline: Timeline,
    media: Media,
    reads: Vec<Dependency>,
    seen_reads: HashSet<Dependency>,
}

/// One voice within one measure.
pub(crate) type Cell = (VoiceSlot, MeasureId);

/// Where the events, grace events and notes of the draft live.
#[derive(Clone)]
struct Index {
    events: HashMap<EventId, (VoiceSlot, TimeKey)>,
    graces: HashMap<GraceEventId, (VoiceSlot, GraceTimeKey)>,
    notes: HashMap<NoteId, NoteHome>,
}

impl<'a> Draft<'a> {
    /// Starts a draft on a validated snapshot.
    pub(crate) fn new(snapshot: &'a Project) -> Self {
        let measures = build_measures(snapshot.timeline());
        let base_score_present = snapshot.score().is_some();
        let base_parts = snapshot.score().map_or(&[][..], Score::parts);
        let base_ties = snapshot.score().map_or(&[][..], Score::ties);
        let base_transitions = snapshot.score().map_or(&[][..], Score::transitions);
        Self {
            base_score_present,
            base_parts,
            base_ties,
            base_transitions,
            has_score: base_score_present,
            parts: base_parts.to_vec(),
            ties: base_ties.to_vec(),
            transitions: TransitionLinks::from_edges(base_transitions),
            tie_endpoints: None,
            measures,
            voices: HashMap::new(),
            grace_voices: HashMap::new(),
            index: None,
            identities: snapshot.identity_sequence(),
            results: Vec::new(),
            touched_cells: Vec::new(),
            seen_cells: HashSet::new(),
            cells_compact: false,
            reached: Vec::new(),
            created_parts: HashSet::new(),
            created_staves: HashSet::new(),
            created_measures: HashSet::new(),
            created_events: HashSet::new(),
            created_grace_events: HashSet::new(),
            created_notes: HashSet::new(),
            created_clips: HashSet::new(),
            earlier_notes: HashSet::new(),
            contributors: HashMap::new(),
            base_timeline: snapshot.timeline(),
            base_media: snapshot.media(),
            base_song_metadata: snapshot.song_metadata(),
            song_metadata: snapshot.song_metadata().clone(),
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

    /// Repeats commands that name every entity by its identity, as the
    /// changes of a work version do. Each command is a batch of its own, so
    /// it can name what the ones before it created. New entities take their
    /// identities from `identities` on.
    ///
    /// Returns what the commands did, or the index of the one that failed.
    pub(crate) fn replay(
        &mut self,
        commands: &[Command],
        identities: IdentitySequence,
    ) -> Result<&[CommandResult], (usize, Rejection)> {
        let first = self.results.len();
        self.identities = identities;
        for (index, command) in commands.iter().enumerate() {
            self.start_batch();
            self.apply(command).map_err(|reason| (index, reason))?;
        }
        Ok(&self.results[first..])
    }

    /// Starts another batch, whose commands can name by identity what the draft
    /// has created so far.
    fn start_batch(&mut self) {
        self.created_parts.clear();
        self.created_staves.clear();
        self.created_measures.clear();
        self.created_events.clear();
        self.created_grace_events.clear();
        self.created_clips.clear();
        self.earlier_notes.extend(self.created_notes.drain());
    }

    /// Applies one command to the draft.
    pub(crate) fn apply(&mut self, command: &Command) -> Result<(), Rejection> {
        match *command {
            Command::SetSongMetadata { ref metadata } => {
                self.song_metadata = metadata.clone();
                self.results.push(CommandResult::SongMetadataSet);
                Ok(())
            }
            Command::SetSection { measure, ref label } => {
                self.require_measure(measure)?;
                self.timeline.set_section(measure, label.as_ref());
                self.results.push(CommandResult::SectionSet { measure });
                Ok(())
            }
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
            Command::PlaceEvent {
                voice,
                measure,
                offset,
                value,
                ref notes,
                tremolo_bar_vibrato,
                pick_stroke,
                ref beat_text,
            } => self.place_event(
                voice,
                measure,
                offset,
                value,
                notes,
                PlacementMarks {
                    tremolo_bar_vibrato,
                    pick_stroke,
                    beat_text: beat_text.clone(),
                },
            ),
            Command::AddChordTone { event, input } => self.add_tone(event, input),
            Command::ChangeFret {
                note,
                fingering,
                key,
            } => self.change_note(
                note,
                CommandResult::FretChanged { note },
                |_, part, instrument, current| {
                    refretted(part, instrument, current, fingering, key).map_err(Rejection::Note)
                },
            ),
            Command::SetLetRing { note, enabled } => self.set_let_ring(note, enabled),
            Command::SetPalmMute { note, enabled } => self.set_palm_mute(note, enabled),
            Command::SetArticulation {
                note,
                articulation,
                enabled,
            } => self.set_articulation(note, articulation, enabled),
            Command::SetVibrato { note, vibrato } => self.set_vibrato(note, vibrato),
            Command::SetBend { note, bend } => self.set_bend(note, bend),
            Command::SetTremoloBarVibrato { event, vibrato } => {
                self.set_tremolo_bar_vibrato(event, vibrato)
            }
            Command::ChangeWrittenPitch {
                note,
                written,
                string,
            } => self.change_note(
                note,
                CommandResult::WrittenPitchChanged { note },
                |_, part, instrument, current| match string {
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
                |_, _, instrument, current| {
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
            Command::SetTransition { from, to, kind } => self.set_transition(from, to, kind),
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
            Command::SetRepeatSection { replace, section } => {
                self.set_repeat_section(replace, section)
            }
            Command::AddPart {
                ref instrument,
                staves,
                voices_per_staff,
            } => self.add_part(instrument.clone(), staves, voices_per_staff),
            Command::DeletePart { part } => self.delete_part(part),
            Command::MovePart { part, before } => self.move_part(part, before),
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

    fn read(&mut self, fact: Dependency) {
        if self.seen_reads.insert(fact) {
            self.reads.push(fact);
        }
    }

    /// Records a fact that decides which bars and voices a copy reaches.
    fn reach(&mut self, fact: Dependency) {
        if !self.reached.contains(&fact) {
            self.reached.push(fact);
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

    fn remove_links_for(&mut self, deleted_notes: &[NoteId]) {
        if !self.transitions.is_empty() {
            for &note in deleted_notes {
                self.transitions.forget_note(note);
            }
        }
        if deleted_notes.is_empty() || self.ties.is_empty() {
            return;
        }
        let dead: HashSet<NoteId> = deleted_notes.iter().copied().collect();
        let endpoints = &mut self.tie_endpoints;
        self.ties.retain(|&tie| {
            let keep = !dead.contains(&tie.from()) && !dead.contains(&tie.to());
            if !keep {
                forget_tie(endpoints, tie);
            }
            keep
        });
    }

    fn has_tie(&mut self, note: NoteId) -> bool {
        self.tie_endpoints
            .get_or_insert_with(|| {
                let mut endpoints = HashMap::new();
                for &tie in &self.ties {
                    remember_tie(&mut endpoints, tie);
                }
                endpoints
            })
            .contains_key(&note)
    }

    fn push_tie(&mut self, tie: Tie) {
        if let Some(endpoints) = &mut self.tie_endpoints {
            remember_tie(endpoints, tie);
        }
        self.ties.push(tie);
    }

    fn remove_tie_at(&mut self, position: usize) {
        let tie = self.ties.remove(position);
        forget_tie(&mut self.tie_endpoints, tie);
    }

    fn index(&mut self) -> &Index {
        let parts = &self.parts;
        let measures = &self.measures;
        let voices = &self.voices;
        let grace_voices = &self.grace_voices;
        self.index
            .get_or_insert_with(|| Index::build(parts, measures, voices, grace_voices))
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

fn build_measures(timeline: &Timeline) -> Measures {
    timeline
        .measures()
        .iter()
        .enumerate()
        .map(|(index, measure)| (measure.id(), (index, measure.actual_length())))
        .collect()
}

fn issue<I: IdentityValue>(identities: &mut IdentitySequence) -> Result<I, Rejection> {
    identities.issue().ok_or(Rejection::IdentitiesExhausted)
}

fn remember_tie(endpoints: &mut HashMap<NoteId, usize>, tie: Tie) {
    for note in [tie.from(), tie.to()] {
        *endpoints.entry(note).or_default() += 1;
    }
}

fn forget_tie(endpoints: &mut Option<HashMap<NoteId, usize>>, tie: Tie) {
    if let Some(endpoints) = endpoints {
        for note in [tie.from(), tie.to()] {
            if let std::collections::hash_map::Entry::Occupied(mut count) = endpoints.entry(note) {
                *count.get_mut() -= 1;
                if *count.get() == 0 {
                    count.remove();
                }
            }
        }
    }
}

fn invalid_tie(error: StructureError) -> Rejection {
    Rejection::InvalidTie(Box::new(error))
}

fn invalid_marking(error: StructureError) -> Rejection {
    Rejection::InvalidMarking(Box::new(error))
}

fn time_key(measures: &Measures, event: &Event) -> Option<TimeKey> {
    let &(index, _) = measures.get(&event.position().measure())?;
    Some((index, event.position().offset()))
}

fn grace_time_key(measures: &Measures, grace: &GraceEvent) -> Option<GraceTimeKey> {
    let &(index, _) = measures.get(&grace.position().measure())?;
    Some((index, grace.position().offset(), grace.sequence()))
}

#[cfg(test)]
mod budget_tests {
    use super::*;
    use crate::{Measure, VoiceNumber};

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
    fn a_fact_that_copies_reach_is_recorded_once() {
        // However many copies a batch holds, the list stays as short as the
        // score has parts.
        let project = empty_project();
        let mut draft = Draft::new(&project);
        let part = Dependency::Instrument(PartId::new(1).unwrap());
        for fact in [Dependency::Grid, part, Dependency::Grid, part] {
            draft.reach(fact);
        }
        assert_eq!(draft.reached, [Dependency::Grid, part]);
    }
}
