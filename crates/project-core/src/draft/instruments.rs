//! Retuning a fretted part and remapping a percussion kit.

use std::collections::{HashMap, HashSet};

use super::Draft;
use crate::edit::{
    RetunedPitchNote, checked, retune_note_preserve_frets, retune_note_preserve_pitches,
};
use crate::validation::note_facts;
use crate::{
    CommandResult, Dependency, Event, FrettedInstrument, GraceEvent, InstrumentAssignment,
    KeySignature, MeasureId, Note, NoteId, PartId, PercussionSoundId, Rejection, RetuneAmbiguity,
    RetunePolicy, StaffId, StringNumber, VoiceSlot,
};

impl Draft<'_> {
    /// Retunes a fretted part under an explicit fret-preserving or
    /// pitch-preserving policy.
    pub(super) fn retune_part(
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
                    .map_err(Rejection::Value)?
                    .with_tremolo_bar_vibrato(event.tremolo_bar_vibrato());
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
    pub(super) fn remap_percussion(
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
}
