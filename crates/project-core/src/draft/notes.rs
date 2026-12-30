//! Notes, rests, grace notes and ties.

use super::{
    Draft, GraceTimeKey, Measures, NoteHome, PlacementMarks, TimeKey, grace_time_key, invalid_tie,
    issue, time_key,
};
use crate::edit::{
    Rewritten, checked, fretted, percussion_note, pitched_note, rewritten, rewritten_on,
    written_note,
};
use crate::identity::IdentitySequence;
use crate::score::{
    TieEnd, TiePitch, TieShape, TieTone, is_fretted_event, supports_tremolo_bar_vibrato,
};
use crate::transition::{TransitionTiming, TransitionTone};
use crate::validation::{fits_measure, follows, written_pitch};
use crate::{
    Alteration, Command, CommandResult, Dependency, EditError, Event, EventId, EventRef,
    FrettedArticulation, FrettedBend, FrettedNote, FrettedTransition, FrettedVibrato, GraceEvent,
    GraceEventId, GraceKind, InstrumentAssignment, LocalOffset, MeasurePosition, MeasureRef, Note,
    NoteContent, NoteId, NoteInput, NoteRef, Part, PartId, Rejection, Score, SpelledPitch, StaffId,
    StringNumber, StructureError, Tie, TransitionKind, ValueError, Voice, VoiceSlot, WrittenValue,
};

impl Draft<'_> {
    /// Inserts an event with one note, or a rest when `input` is `None`.
    pub(super) fn insert(
        &mut self,
        slot: VoiceSlot,
        position: MeasurePosition,
        value: WrittenValue,
        input: Option<NoteInput>,
    ) -> Result<(), Rejection> {
        let measure = MeasureRef::Existing(position.measure());
        self.insert_event(
            slot,
            measure,
            position.offset(),
            |draft, identities, id, pos| {
                let (event, result) = match input {
                    Some(input) => {
                        let note = draft.new_note(slot, issue(identities)?, input)?;
                        let result = CommandResult::NoteInserted {
                            event: id,
                            note: note.id(),
                        };
                        (Event::new(id, pos, value, note), result)
                    }
                    None => (
                        Event::rest(id, pos, value),
                        CommandResult::RestInserted { event: id },
                    ),
                };
                Ok((event.map_err(Rejection::Value)?, result))
            },
        )
    }

    pub(super) fn place_event(
        &mut self,
        slot: VoiceSlot,
        measure: MeasureRef,
        offset: LocalOffset,
        value: WrittenValue,
        contents: &[NoteContent],
        marks: PlacementMarks,
    ) -> Result<(), Rejection> {
        if contents.len() > Event::MAX_NOTES {
            return Err(Rejection::Value(ValueError::TooManyNotes));
        }
        let PlacementMarks {
            tremolo_bar_vibrato,
            pick_stroke,
            beat_text,
        } = marks;
        let fretted_target_error = pick_stroke
            .map(|_| Rejection::PickStrokeTarget)
            .or_else(|| beat_text.as_ref().map(|_| Rejection::BeatTextTarget));
        self.insert_event(slot, measure, offset, |draft, identities, id, position| {
            if tremolo_bar_vibrato.is_some()
                && !supports_tremolo_bar_vibrato(contents.iter().copied())
            {
                return Err(Rejection::TremoloBarVibratoTarget);
            }
            let event = if contents.is_empty() {
                if let Some(error) = fretted_target_error {
                    return Err(error);
                }
                Event::rest(id, position, value)
            } else {
                let part = draft
                    .part_of_staff(slot.staff())
                    .ok_or(Rejection::UnknownVoice(slot))?;
                if tremolo_bar_vibrato.is_some() && part.instrument().fretted().is_none() {
                    return Err(Rejection::TremoloBarVibratoTarget);
                }
                if let Some(error) = fretted_target_error
                    && !is_fretted_event(part.instrument(), contents.iter().copied())
                {
                    return Err(error);
                }
                let notes = contents.iter().map(|&content| {
                    let note = Note::new(issue(identities)?, content);
                    checked(part.id(), part.instrument(), note).map_err(|error| match error {
                        // Failed technique placements must not expose an ID
                        // discarded by insert_event.
                        EditError::InvalidBendTarget(_) => Rejection::PlacedBendTarget,
                        EditError::BendPitchOutOfRange(_) => Rejection::PlacedBendPitchOutOfRange,
                        EditError::InvalidArticulationTarget(_) => Rejection::PlacedArticulationTarget,
                        EditError::HarmonicPitchOutOfRange(_) => Rejection::PlacedHarmonicPitchOutOfRange,
                        EditError::ConflictingFrettedMarks(_) if tremolo_bar_vibrato.is_some() => {
                            Rejection::TremoloBarVibratoTarget
                        }
                        EditError::ConflictingFrettedMarks(_)
                            if matches!(content, NoteContent::Fretted(tone) if tone.articulation().is_some_and(FrettedArticulation::requires_playable_stop)) =>
                        {
                            Rejection::PlacedArticulationConflictingMarks
                        }
                        EditError::ConflictingFrettedMarks(_)
                            if matches!(content, NoteContent::Fretted(tone) if tone.bend().is_some()) =>
                        {
                            Rejection::PlacedBendConflictingMarks
                        }
                        other => Rejection::Note(other),
                    })
                });
                let notes = notes.collect::<Result<Vec<_>, _>>()?;
                Event::chord(id, position, value, notes)
            }
            .map_err(Rejection::Value)?
            .with_tremolo_bar_vibrato(tremolo_bar_vibrato)
            .with_pick_stroke(pick_stroke)
            .with_beat_text(beat_text);
            if event.short_tremolo_picking_note().is_some() {
                return Err(Rejection::PlacedTremoloPickingTooShort);
            }
            let notes = event.notes().iter().map(Note::id).collect();
            Ok((event, CommandResult::EventPlaced { event: id, notes }))
        })
    }

    /// Validates and publishes one ordinary event to the draft with both
    /// its event and note indexes and change contributors.
    fn insert_event(
        &mut self,
        slot: VoiceSlot,
        target: MeasureRef,
        offset: LocalOffset,
        build: impl FnOnce(
            &Self,
            &mut IdentitySequence,
            EventId,
            MeasurePosition,
        ) -> Result<(Event, CommandResult), Rejection>,
    ) -> Result<(), Rejection> {
        self.require_voice(slot)?;
        let (measure, (measure_index, measure_length)) = match target {
            MeasureRef::Existing(id) => (id, self.require_measure(id)?),
            MeasureRef::Inserted(command) => {
                let Some(&CommandResult::MeasureInserted { measure }) = self.results.get(command)
                else {
                    return Err(Rejection::NotInsertedMeasure(command));
                };
                let time = self
                    .measures
                    .get(&measure)
                    .copied()
                    .ok_or(Rejection::UnknownMeasure(measure))?;
                (measure, time)
            }
        };
        if self.voice_events_slice(slot).len() >= Voice::MAX_EVENTS {
            return Err(Rejection::TooManyEvents(slot));
        }
        let mut identities = self.identities;
        let id = issue(&mut identities)?;
        let position = MeasurePosition::new(measure, offset);
        let (event, result) = build(self, &mut identities, id, position)?;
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
        for note in event.notes().iter().map(Note::id) {
            self.created_notes.insert(note);
            self.contributors.insert(note, vec![self.results.len()]);
        }
        self.register_event(slot, time, &event);
        self.voice_events_mut(slot).insert(at, event);
        self.results.push(result);
        Ok(())
    }

    /// Adds a note to an ordinary event that is not a rest.
    pub(super) fn add_tone(&mut self, target: EventRef, input: NoteInput) -> Result<(), Rejection> {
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
    pub(super) fn change_accidental(
        &mut self,
        note: NoteId,
        alteration: Alteration,
        string: Option<StringNumber>,
    ) -> Result<(), Rejection> {
        self.change_note(
            note,
            CommandResult::AccidentalChanged { note },
            |_, part, instrument, current| {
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

    /// Assigns Let ring to a note in an ordinary event.
    pub(super) fn set_let_ring(&mut self, note: NoteId, enabled: bool) -> Result<(), Rejection> {
        self.change_fretted_mark(
            note,
            CommandResult::LetRingChanged { note },
            Rejection::LetRingOnGrace(note),
            |fretted| Ok(fretted.with_let_ring(enabled)),
        )
    }

    /// Assigns Palm mute to a note in an ordinary event.
    pub(super) fn set_palm_mute(&mut self, note: NoteId, enabled: bool) -> Result<(), Rejection> {
        self.change_fretted_mark(
            note,
            CommandResult::PalmMuteChanged { note },
            Rejection::PalmMuteOnGrace(note),
            |fretted| Ok(fretted.with_palm_mute(enabled)),
        )
    }

    /// Enables or clears the named articulation without replacing another mark.
    pub(super) fn set_articulation(
        &mut self,
        note: NoteId,
        articulation: FrettedArticulation,
        enabled: bool,
    ) -> Result<(), Rejection> {
        self.change_fretted_mark(
            note,
            CommandResult::ArticulationChanged { note },
            Rejection::ArticulationOnGrace(note),
            |fretted| {
                let next = match (enabled, fretted.articulation()) {
                    (true, Some(current)) if current != articulation => {
                        return Err(Rejection::Note(EditError::ConflictingFrettedMarks(note)));
                    }
                    (true, _) => Some(articulation),
                    (false, Some(current)) if current == articulation => None,
                    (false, current) => current,
                };
                Ok(fretted.with_articulation(next))
            },
        )
    }

    /// Assigns written vibrato to one note in an ordinary event.
    pub(super) fn set_vibrato(
        &mut self,
        note: NoteId,
        vibrato: Option<FrettedVibrato>,
    ) -> Result<(), Rejection> {
        self.change_fretted_mark(
            note,
            CommandResult::VibratoChanged { note },
            Rejection::VibratoOnGrace(note),
            |fretted| Ok(fretted.with_vibrato(vibrato)),
        )
    }

    /// Assigns a written bend to one stopped tone in an ordinary event.
    pub(super) fn set_bend(
        &mut self,
        note: NoteId,
        bend: Option<FrettedBend>,
    ) -> Result<(), Rejection> {
        self.change_fretted_mark(
            note,
            CommandResult::BendChanged { note },
            Rejection::BendOnGrace(note),
            |fretted| Ok(fretted.with_bend(bend)),
        )
    }

    /// Assigns a shared written gesture to one existing ordinary attack.
    pub(super) fn set_tremolo_bar_vibrato(
        &mut self,
        event: EventId,
        vibrato: Option<FrettedVibrato>,
    ) -> Result<(), Rejection> {
        let (slot, time, id) = self.locate_event(EventRef::Existing(event))?;
        let (at, current) = self.event(slot, time, id)?;
        let eligible = match vibrato {
            Some(_) => current.supports_tremolo_bar_vibrato(),
            None => current.is_fretted_chord(),
        };
        if !eligible {
            return Err(Rejection::TremoloBarVibratoTarget);
        }

        if current.tremolo_bar_vibrato() != vibrato {
            let updated = current.clone().with_tremolo_bar_vibrato(vibrato);
            if vibrato.is_some()
                && let Some(tied) = updated
                    .notes()
                    .iter()
                    .map(Note::id)
                    .find(|&note| self.has_tie(note))
            {
                return Err(invalid_tie(StructureError::TremoloBarVibratoTie(tied)));
            }
            self.mark(slot, updated.position().measure());
            self.voice_events_mut(slot)[at] = updated;
        }
        self.results
            .push(CommandResult::TremoloBarVibratoChanged { event: id });
        Ok(())
    }

    fn change_fretted_mark(
        &mut self,
        note: NoteId,
        result: CommandResult,
        on_grace: Rejection,
        change: impl FnOnce(FrettedNote) -> Result<FrettedNote, Rejection>,
    ) -> Result<(), Rejection> {
        self.change_note(note, result, |home, _, _, current| {
            if matches!(home, NoteHome::Grace(_)) {
                return Err(on_grace);
            }
            let NoteContent::Fretted(fretted) = current.content() else {
                return Err(Rejection::Note(EditError::WrongInstrumentKind));
            };
            Ok(Note::new(note, NoteContent::Fretted(change(fretted)?)))
        })
    }

    /// Replaces a note of an ordinary or a grace event with the result of an
    /// edit to it.
    ///
    /// Both homes share the instrument rules of the edit. A grace note keeps
    /// its grace event's identity, place, sequence, kind and written value,
    /// so it keeps its zero metrical extent. A note this batch created is
    /// named only through its creating command, never by its raw identity.
    pub(super) fn change_note(
        &mut self,
        id: NoteId,
        result: CommandResult,
        edit: impl FnOnce(NoteHome, PartId, &InstrumentAssignment, &Note) -> Result<Note, Rejection>,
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
        let note = checked(
            part_id,
            &instrument,
            edit(home, part_id, &instrument, &current)?,
        )
        .map_err(Rejection::Note)?;
        let changed = note != current;
        if changed {
            let tie_pitch = note.tie_pitch();
            let conflict = match tie_pitch {
                TiePitch::Dead => Some(StructureError::DeadTie(id)),
                TiePitch::Vibrato => Some(StructureError::VibratoTie(id)),
                TiePitch::Bend => Some(StructureError::BendTie(id)),
                TiePitch::Articulation => Some(StructureError::ArticulationTie(id)),
                TiePitch::Pitched(_) | TiePitch::Percussion => None,
            };
            if let Some(error) = conflict
                && self.has_tie(id)
            {
                return Err(invalid_tie(error));
            }
            if matches!(tie_pitch, TiePitch::Bend | TiePitch::Articulation)
                && self.transitions.contains_note(id)
            {
                return Err(Rejection::TransitionTarget);
            }
        }
        let measure = match home {
            NoteHome::Ordinary(event_id) => {
                let &(_, time) = self
                    .index()
                    .events
                    .get(&event_id)
                    .ok_or(Rejection::UnknownNote(id))?;
                let (at, event) = self.event(slot, time, event_id)?;
                let event = event.with_replaced_note(note);
                check_tremolo_bar_vibrato(&event)?;
                if event.short_tremolo_picking_note().is_some() {
                    return Err(Rejection::Note(EditError::TremoloPickingTooShort(id)));
                }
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
    pub(super) fn change_duration(
        &mut self,
        target: EventRef,
        value: WrittenValue,
    ) -> Result<(), Rejection> {
        let (slot, time, id) = self.locate_event(target)?;
        let (at, current) = self.event(slot, time, id)?;
        let changed = current.written_value() != value;
        let event = current
            .with_written_value(value)
            .map_err(Rejection::Value)?;
        if let Some(note) = event.short_tremolo_picking_note() {
            return Err(if self.created_notes.contains(&note) {
                Rejection::PlacedTremoloPickingTooShort
            } else {
                Rejection::Note(EditError::TremoloPickingTooShort(note))
            });
        }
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
    pub(super) fn delete_event(&mut self, target: EventRef) -> Result<(), Rejection> {
        let (slot, time, id) = self.locate_event(target)?;
        let (at, _) = self.event(slot, time, id)?;
        let event = self.voice_events_mut(slot).remove(at);
        let notes: Vec<NoteId> = event.notes().iter().map(Note::id).collect();
        self.remove_links_for(&notes);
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
    pub(super) fn delete_note(&mut self, id: NoteId) -> Result<(), Rejection> {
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
                        check_tremolo_bar_vibrato(&kept)?;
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
                self.remove_links_for(&[id]);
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
    pub(super) fn insert_grace_note(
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
    pub(super) fn delete_grace_event(&mut self, id: GraceEventId) -> Result<(), Rejection> {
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
    pub(super) fn add_tie(&mut self, from_ref: NoteRef, to_ref: NoteRef) -> Result<(), Rejection> {
        let from = self.resolve_note_ref(from_ref)?;
        let to = self.resolve_note_ref(to_ref)?;
        if from == to {
            return Err(invalid_tie(StructureError::SelfTie(from)));
        }
        let (from_slot, from_end, from_tone) = self
            .ordinary_note_info(from)
            .ok_or(invalid_tie(StructureError::UnknownTieNote(from)))?;
        let (to_slot, to_end, to_tone) = self
            .ordinary_note_info(to)
            .ok_or(invalid_tie(StructureError::UnknownTieNote(to)))?;
        let (from_m, to_m) = (from_end.measure, to_end.measure);
        if from_slot != to_slot {
            return Err(invalid_tie(StructureError::CrossVoiceTie { from, to }));
        }
        let tie = Tie::new(from, to);
        tie.check_tones(from_tone, to_tone).map_err(invalid_tie)?;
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
        self.push_tie(tie);
        self.results.push(CommandResult::TieAdded { from, to });
        Ok(())
    }

    /// Sets the kind of one exact relation, or clears that pair.
    pub(super) fn set_transition(
        &mut self,
        from: NoteRef,
        to: NoteRef,
        kind: Option<TransitionKind>,
    ) -> Result<(), Rejection> {
        let from = self.resolve_note_ref(from)?;
        let to = self.resolve_note_ref(to)?;
        let existing = self.transitions.get(from, to);
        if let (Some(edge), None) = (existing, kind) {
            // Clearing the exact edge also lets an ordered batch explicitly
            // remove a relation that an earlier edit made ineligible.
            self.transitions.remove(edge);
        } else {
            let visits = self
                .timeline
                .transition_visits()
                .ok_or(Rejection::TransitionTarget)?;
            let from_tone = self
                .transition_tone(from)
                .ok_or(Rejection::TransitionTarget)?;
            let to_tone = self
                .transition_tone(to)
                .ok_or(Rejection::TransitionTarget)?;
            let ascending = from_tone
                .direction_to(to_tone, &visits)
                .ok_or(Rejection::TransitionTarget)?;
            if !self.transitions.accepts(from, to)
                || kind.is_some_and(|kind| !kind.permits(ascending))
                || (kind.is_some()
                    && existing.is_none()
                    && self.transitions.len() >= Score::MAX_TRANSITIONS)
            {
                return Err(Rejection::TransitionTarget);
            }
            if let Some(kind) = kind {
                self.transitions.set(FrettedTransition::new(from, to, kind));
            }
        }
        // The finished diff adds both endpoints if the stored relation changes.
        if let Some((voice, (_, time))) = self.transition_event(from) {
            let measure = self.timeline.measures()[time.0].id();
            self.mark(voice, measure);
        }
        self.results
            .push(CommandResult::TransitionSet { from, to, kind });
        Ok(())
    }

    fn transition_tone(&mut self, id: NoteId) -> Option<TransitionTone> {
        if self.has_tie(id) {
            return None;
        }
        let (slot, (event_id, time)) = self.transition_event(id)?;
        let (_, event) = self.event(slot, time, event_id).ok()?;
        let note = event.notes().iter().find(|note| note.id() == id)?;
        let instrument = self.part_of_staff(slot.staff())?.instrument().fretted()?;
        let timing = TransitionTiming::new(
            event,
            time.0,
            self.timeline.measures()[time.0].actual_length(),
            self.grace_events_slice(slot),
            |id| self.measures.get(&id).map(|&(rank, _)| rank),
        );
        TransitionTone::new(slot, event, note, instrument, timing)
    }

    fn transition_event(&mut self, note: NoteId) -> Option<(VoiceSlot, (EventId, TimeKey))> {
        let NoteHome::Ordinary(id) = *self.index().notes.get(&note)? else {
            return None;
        };
        let &(slot, time) = self.index().events.get(&id)?;
        Some((slot, (id, time)))
    }

    /// Removes an existing tie.
    pub(super) fn remove_tie(&mut self, from: NoteId, to: NoteId) -> Result<(), Rejection> {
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
        self.remove_tie_at(pos);
        self.results.push(CommandResult::TieRemoved { from, to });
        Ok(())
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

    fn part_of_staff(&self, staff_id: StaffId) -> Option<&Part> {
        self.parts
            .iter()
            .find(|p| p.staves().iter().any(|s| s.id() == staff_id))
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

    fn locate_event(
        &mut self,
        target: EventRef,
    ) -> Result<(VoiceSlot, TimeKey, EventId), Rejection> {
        let id = match target {
            EventRef::Existing(id) if self.created_events.contains(&id) => {
                return Err(Rejection::UnknownEvent(id));
            }
            EventRef::Existing(id) => id,
            EventRef::Inserted(command) => {
                inserted_event(&self.results, command).ok_or(Rejection::NotInserted(command))?
            }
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
            NoteRef::Inserted(command) => {
                inserted_note(&self.results, command).ok_or(Rejection::NotInsertedNote(command))
            }
            NoteRef::Placed { command, tone } => placed_note(&self.results, command, tone)
                .ok_or(Rejection::NotPlacedNote { command, tone }),
        }
    }

    /// Returns the voice of an ordinary note, where it sits for the tie
    /// rule, and its tie compatibility, or `None` for a grace note or an
    /// unknown one.
    fn ordinary_note_info(&mut self, note_id: NoteId) -> Option<(VoiceSlot, TieEnd, TieTone)> {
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
            event.tie_tone(note),
        ))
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
}

/// A note edit must leave a sounding tone on an attack carrying the gesture.
fn check_tremolo_bar_vibrato(event: &Event) -> Result<(), Rejection> {
    if event.has_valid_tremolo_bar_vibrato() {
        Ok(())
    } else {
        Err(Rejection::TremoloBarVibratoTarget)
    }
}

/// Returns the event that a command of a batch inserted.
fn inserted_event(results: &[CommandResult], command: usize) -> Option<EventId> {
    match results.get(command)? {
        CommandResult::NoteInserted { event, .. }
        | CommandResult::RestInserted { event }
        | CommandResult::EventPlaced { event, .. } => Some(*event),
        _ => None,
    }
}

/// Returns the ordinary note that a command of a batch inserted.
fn inserted_note(results: &[CommandResult], command: usize) -> Option<NoteId> {
    match results.get(command)? {
        CommandResult::NoteInserted { note, .. } | CommandResult::ChordToneAdded { note, .. } => {
            Some(*note)
        }
        _ => None,
    }
}

fn placed_note(results: &[CommandResult], command: usize, tone: usize) -> Option<NoteId> {
    let CommandResult::EventPlaced { notes, .. } = results.get(command)? else {
        return None;
    };
    notes.get(tone).copied()
}

/// Returns a command of a batch that names by identity what it named by the
/// index of an earlier command. `results` lists what those commands did.
///
/// Every command is listed, so a new one that names something by an index
/// does not compile until its case is decided.
pub(crate) fn bound(command: &Command, results: &[CommandResult]) -> Command {
    let event = |target| match target {
        EventRef::Inserted(index) => {
            inserted_event(results, index).map_or(target, EventRef::Existing)
        }
        EventRef::Existing(_) => target,
    };
    let note = |target| match target {
        NoteRef::Inserted(index) => inserted_note(results, index).map_or(target, NoteRef::Existing),
        NoteRef::Placed { command, tone } => {
            placed_note(results, command, tone).map_or(target, NoteRef::Existing)
        }
        NoteRef::Existing(_) => target,
    };
    match *command {
        Command::AddChordTone {
            event: target,
            input,
        } => Command::AddChordTone {
            event: event(target),
            input,
        },
        Command::ChangeDuration {
            event: target,
            value,
        } => Command::ChangeDuration {
            event: event(target),
            value,
        },
        Command::DeleteEvent { event: target } => Command::DeleteEvent {
            event: event(target),
        },
        Command::AddTie { from, to } => Command::AddTie {
            from: note(from),
            to: note(to),
        },
        // Work stages reject these local edits before binding their commands.
        Command::SetSongMetadata { .. }
        | Command::SetSection { .. }
        | Command::SetRepeatSection { .. }
        | Command::PlaceEvent { .. }
        | Command::SetLetRing { .. }
        | Command::SetPalmMute { .. }
        | Command::SetArticulation { .. }
        | Command::SetVibrato { .. }
        | Command::SetBend { .. }
        | Command::SetTremoloBarVibrato { .. }
        | Command::SetTransition { .. } => command.clone(),
        // These name what they act on by its identity alone.
        Command::InsertNote { .. }
        | Command::InsertRest { .. }
        | Command::InsertGraceNote { .. }
        | Command::ChangeFret { .. }
        | Command::ChangeWrittenPitch { .. }
        | Command::ChangePercussionSound { .. }
        | Command::ChangeAccidental { .. }
        | Command::DeleteNote { .. }
        | Command::DeleteGraceEvent { .. }
        | Command::RemoveTie { .. }
        | Command::SetClef { .. }
        | Command::RemoveClef { .. }
        | Command::SetWrittenKey { .. }
        | Command::RemoveWrittenKey { .. }
        | Command::SetDynamic { .. }
        | Command::RemoveDynamic { .. }
        | Command::SetWrittenTempo { .. }
        | Command::RemoveWrittenTempo { .. }
        | Command::SetRepeatMarkers { .. }
        | Command::AddPart { .. }
        | Command::DeletePart { .. }
        | Command::MovePart { .. }
        | Command::AddStaff { .. }
        | Command::DeleteStaff { .. }
        | Command::AddVoice { .. }
        | Command::InsertMeasure { .. }
        | Command::SetMeasureLength { .. }
        | Command::DeleteMeasure { .. }
        | Command::CopyMeasures { .. }
        | Command::SetTempo { .. }
        | Command::RemoveTempo { .. }
        | Command::ChangeForm { .. }
        | Command::AddClip { .. }
        | Command::SplitClip { .. }
        | Command::UnlinkClip { .. }
        | Command::RetunePart { .. }
        | Command::RemapPercussion { .. } => command.clone(),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_uses_the_named_placed_tone() {
        let [first, second, existing] = [1, 2, 3].map(|id| NoteId::new(id).unwrap());
        let results = [CommandResult::EventPlaced {
            event: EventId::new(4).unwrap(),
            notes: vec![first, second],
        }];
        let tie = |from| Command::AddTie {
            from,
            to: NoteRef::Existing(existing),
        };
        assert_eq!(
            bound(
                &tie(NoteRef::Placed {
                    command: 0,
                    tone: 1
                }),
                &results
            ),
            tie(NoteRef::Existing(second)),
        );
        for from in [
            NoteRef::Inserted(0),
            NoteRef::Placed {
                command: 0,
                tone: 2,
            },
        ] {
            assert_eq!(bound(&tie(from), &results), tie(from));
        }
    }
}
