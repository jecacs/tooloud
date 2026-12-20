//! The evolving candidate of one batch of commands.
//!
//! The commands of a batch apply in order to one draft of the score. A
//! command sees the result of the commands before it. The draft copies a voice
//! only when a command touches it, into an ordered map from time to event, and
//! leaves every other branch shared with the snapshot. Each command is checked
//! as it applies: its targets exist, its events fit their measures and do not
//! overlap their neighbours, and its notes follow the same rules as an edit
//! proposal. A failure therefore names the command and the entities involved.
//! The command service validates the whole candidate with [`Project::new`]
//! before it publishes anything.
//!
//! Targets are found through one index of events and notes. It is built from
//! the draft on the first lookup and kept up to date as commands insert and
//! delete, so a batch of many commands costs one pass over the score rather
//! than one search per command.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Bound;

use crate::edit::{Rewritten, checked, fretted, refretted, rewritten, rewritten_on, written_note};
use crate::identity::IdentitySequence;
use crate::validation::{fits_measure, follows};
use crate::{
    Command, CommandResult, Event, EventId, EventRef, InstrumentAssignment, LocalOffset, MeasureId,
    MeasurePosition, Note, NoteId, NoteInput, OrdinaryLength, Part, Project, RegionSpan, Rejection,
    Score, Staff, Voice, VoiceSlot, WrittenValue,
};

/// A voice by the indices of its part, staff and voice in the snapshot.
///
/// Commands never add or remove parts, staves or voices, so these indices stay
/// valid for the whole batch.
type VoiceKey = (usize, usize, usize);

/// An event by the grid index of its measure and its onset there. Events of
/// one voice never overlap, so no two of them share a key, and the keys sort
/// in time order.
type TimeKey = (usize, LocalOffset);

/// The candidate of one batch.
pub(crate) struct Draft<'a> {
    /// The parts of the snapshot, empty when it has no score.
    parts: &'a [Part],
    /// The grid index and length of each measure.
    measures: HashMap<MeasureId, (usize, OrdinaryLength)>,
    /// The voices that commands touched, each with its events in time order.
    voices: HashMap<VoiceKey, BTreeMap<TimeKey, Event>>,
    /// Where each event and note is, built on the first lookup.
    index: Option<Index>,
    /// The identities still free for new events and notes.
    identities: IdentitySequence,
    results: Vec<CommandResult>,
    region: Vec<RegionSpan>,
    /// The position in `region` of the span of each voice and measure.
    spans: HashMap<(VoiceSlot, MeasureId), usize>,
    /// The notes that commands created or changed.
    touched: HashSet<NoteId>,
}

/// Where the events and notes of the draft are.
struct Index {
    events: HashMap<EventId, (VoiceKey, TimeKey)>,
    notes: HashMap<NoteId, EventId>,
}

/// A draft whose commands all applied.
pub(crate) struct Finished {
    /// The changed score, or `None` when the music did not change.
    pub(crate) score: Option<Score>,
    /// The identities still free after the batch.
    pub(crate) identities: IdentitySequence,
    /// What each command did, in order.
    pub(crate) results: Vec<CommandResult>,
    /// The spans that the commands touched.
    pub(crate) region: Vec<RegionSpan>,
    /// The notes that the commands created or changed.
    pub(crate) touched: HashSet<NoteId>,
}

impl<'a> Draft<'a> {
    /// Starts an empty draft of a snapshot that issues new identities from
    /// `identities`.
    pub(crate) fn new(snapshot: &'a Project, identities: IdentitySequence) -> Self {
        let measures = snapshot
            .timeline()
            .measures()
            .iter()
            .enumerate()
            .map(|(index, measure)| (measure.id(), (index, measure.actual_length())))
            .collect();
        Self {
            parts: snapshot.score().map_or(&[], Score::parts),
            measures,
            voices: HashMap::new(),
            index: None,
            identities,
            results: Vec::new(),
            region: Vec::new(),
            spans: HashMap::new(),
            touched: HashSet::new(),
        }
    }

    /// Returns the identities still free after the commands applied so far.
    /// Identities of commands that applied are retired, even when a later
    /// command fails, because the failure may name them.
    pub(crate) fn identities(&self) -> IdentitySequence {
        self.identities
    }

    /// Applies one command to the draft.
    ///
    /// On failure the draft may hold part of the command's work. The caller
    /// discards the whole draft, so nothing of the batch survives.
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
                |instrument, current| {
                    refretted(instrument, current, fingering, key).map_err(Rejection::Note)
                },
            ),
            Command::ChangeWrittenPitch {
                note,
                written,
                string,
            } => self.change_note(
                note,
                CommandResult::WrittenPitchChanged { note },
                |instrument, current| match string {
                    Some(string) => {
                        rewritten_on(instrument, current, written, string).map_err(Rejection::Note)
                    }
                    None => match rewritten(instrument, current, written)
                        .map_err(Rejection::Note)?
                    {
                        Rewritten::Note(note) => Ok(note),
                        Rewritten::ChooseString(choices) => Err(Rejection::ChooseString(choices)),
                        Rewritten::Unplayable => Err(Rejection::NoPlayableString),
                    },
                },
            ),
            Command::ChangeDuration { event, value } => self.change_duration(event, value),
            Command::DeleteEvent { event } => self.delete(event),
        }
    }

    /// Finishes the draft. Voices whose events ended up as they were stay
    /// shared with the snapshot.
    pub(crate) fn finish(self) -> Finished {
        let mut changed: HashMap<VoiceKey, Vec<Event>> = HashMap::new();
        for (key, events) in self.voices {
            let original = voice_at(self.parts, key).events();
            if !events.values().eq(original.iter()) {
                changed.insert(key, events.into_values().collect());
            }
        }
        let score = (!changed.is_empty()).then(|| rebuild(self.parts, changed));
        Finished {
            score,
            identities: self.identities,
            results: self.results,
            region: self.region,
            touched: self.touched,
        }
    }

    /// Inserts a note or, without input, a rest as a new event.
    fn insert(
        &mut self,
        slot: VoiceSlot,
        position: MeasurePosition,
        value: WrittenValue,
        input: Option<NoteInput>,
    ) -> Result<(), Rejection> {
        let voice = self.voice_key(slot)?;
        let measure = position.measure();
        let &(measure_index, measure_length) = self
            .measures
            .get(&measure)
            .ok_or(Rejection::UnknownMeasure(measure))?;
        let mut identities = self.identities;
        let id = issue(&mut identities)?;
        let (event, note) = match input {
            None => (Event::rest(id, position, value), None),
            Some(input) => {
                let note = self.new_note(voice, issue(&mut identities)?, input)?;
                let note_id = note.id();
                (Event::new(id, position, value, note), Some(note_id))
            }
        };
        let event = event.map_err(Rejection::Value)?;
        if !fits_measure(event.end(), measure_length) {
            return Err(Rejection::MeasureOverflow {
                position,
                end: event.end(),
                measure_length,
            });
        }
        let time = (measure_index, position.offset());
        if let Some(other) = self.overlap(voice, time, event.end(), Bound::Included(time)) {
            return Err(Rejection::Overlap { voice: slot, other });
        }
        self.identities = identities;
        self.mark(voice, measure, position.offset(), event.end());
        self.register(voice, time, &event);
        self.voice_mut(voice).insert(time, event);
        self.results.push(match note {
            Some(note) => {
                self.touched.insert(note);
                CommandResult::NoteInserted { event: id, note }
            }
            None => CommandResult::RestInserted { event: id },
        });
        Ok(())
    }

    /// Adds a note to an event that is not a rest.
    fn add_tone(&mut self, target: EventRef, input: NoteInput) -> Result<(), Rejection> {
        let (voice, time, id) = self.locate(target)?;
        let mut identities = self.identities;
        let note = self.new_note(voice, issue(&mut identities)?, input)?;
        let note_id = note.id();
        let event = self.event(voice, time, id)?;
        if event.is_rest() {
            return Err(Rejection::RestHasNoNotes(id));
        }
        let event = event.with_added_note(note);
        self.identities = identities;
        self.mark(
            voice,
            event.position().measure(),
            event.position().offset(),
            event.end(),
        );
        if let Some(index) = &mut self.index {
            index.notes.insert(note_id, id);
        }
        self.voice_mut(voice).insert(time, event);
        self.touched.insert(note_id);
        self.results.push(CommandResult::ChordToneAdded {
            event: id,
            note: note_id,
        });
        Ok(())
    }

    /// Replaces a note with the result of an edit to it.
    fn change_note(
        &mut self,
        id: NoteId,
        result: CommandResult,
        edit: impl FnOnce(&InstrumentAssignment, &Note) -> Result<Note, Rejection>,
    ) -> Result<(), Rejection> {
        let index = self.index();
        let event_id = *index.notes.get(&id).ok_or(Rejection::UnknownNote(id))?;
        let &(voice, time) = index
            .events
            .get(&event_id)
            .ok_or(Rejection::UnknownNote(id))?;
        let instrument = voice_part(self.parts, voice).instrument();
        let event = self.event(voice, time, event_id)?;
        let current = event
            .notes()
            .iter()
            .find(|note| note.id() == id)
            .ok_or(Rejection::UnknownNote(id))?;
        let note = checked(instrument, edit(instrument, current)?).map_err(Rejection::Note)?;
        let event = event.with_replaced_note(note);
        self.mark(
            voice,
            event.position().measure(),
            event.position().offset(),
            event.end(),
        );
        self.voice_mut(voice).insert(time, event);
        self.touched.insert(id);
        self.results.push(result);
        Ok(())
    }

    /// Gives an event another written value. A longer event must still fit
    /// its measure and end before the next event of its voice.
    fn change_duration(&mut self, target: EventRef, value: WrittenValue) -> Result<(), Rejection> {
        let (voice, time, id) = self.locate(target)?;
        let event = self.event(voice, time, id)?;
        let previous_end = event.end();
        let event = event.with_written_value(value).map_err(Rejection::Value)?;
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
        if let Some(other) = self.overlap(voice, time, event.end(), Bound::Excluded(time)) {
            return Err(Rejection::Overlap {
                voice: slot_of(self.parts, voice),
                other,
            });
        }
        self.mark(
            voice,
            position.measure(),
            position.offset(),
            previous_end.max(event.end()),
        );
        self.touched.extend(event.notes().iter().map(Note::id));
        self.voice_mut(voice).insert(time, event);
        self.results
            .push(CommandResult::DurationChanged { event: id });
        Ok(())
    }

    /// Deletes an event and its notes, leaving its time empty.
    fn delete(&mut self, target: EventRef) -> Result<(), Rejection> {
        let (voice, time, id) = self.locate(target)?;
        let event = self
            .voice_mut(voice)
            .remove(&time)
            .ok_or(Rejection::UnknownEvent(id))?;
        let notes: Vec<NoteId> = event.notes().iter().map(Note::id).collect();
        if let Some(index) = &mut self.index {
            index.events.remove(&id);
            for note in &notes {
                index.notes.remove(note);
            }
        }
        for note in &notes {
            self.touched.remove(note);
        }
        self.mark(
            voice,
            event.position().measure(),
            event.position().offset(),
            event.end(),
        );
        self.results
            .push(CommandResult::EventDeleted { event: id, notes });
        Ok(())
    }

    /// Derives a new note on the instrument of a voice.
    fn new_note(&self, voice: VoiceKey, id: NoteId, input: NoteInput) -> Result<Note, Rejection> {
        let instrument = voice_part(self.parts, voice).instrument();
        let note = match input {
            NoteInput::Fret { fingering, key } => fretted(instrument, id, fingering, key),
            NoteInput::Written { pitch, string } => written_note(instrument, id, pitch, string),
        };
        note.and_then(|note| checked(instrument, note))
            .map_err(Rejection::Note)
    }

    /// Finds the voice in a slot.
    fn voice_key(&self, slot: VoiceSlot) -> Result<VoiceKey, Rejection> {
        for (part_index, part) in self.parts.iter().enumerate() {
            for (staff_index, staff) in part.staves().iter().enumerate() {
                if staff.id() != slot.staff() {
                    continue;
                }
                if let Some(voice_index) = staff
                    .voices()
                    .iter()
                    .position(|voice| voice.number() == slot.voice())
                {
                    return Ok((part_index, staff_index, voice_index));
                }
            }
        }
        Err(Rejection::UnknownVoice(slot))
    }

    /// Finds an event by identity or by the command that inserted it.
    fn locate(&mut self, target: EventRef) -> Result<(VoiceKey, TimeKey, EventId), Rejection> {
        let id = match target {
            EventRef::Existing(id) => id,
            EventRef::Inserted(command) => match self.results.get(command) {
                Some(
                    CommandResult::NoteInserted { event, .. }
                    | CommandResult::RestInserted { event },
                ) => *event,
                _ => return Err(Rejection::NotInserted(command)),
            },
        };
        let &(voice, time) = self
            .index()
            .events
            .get(&id)
            .ok_or(Rejection::UnknownEvent(id))?;
        Ok((voice, time, id))
    }

    /// Returns the event at a time of a voice.
    fn event(&mut self, voice: VoiceKey, time: TimeKey, id: EventId) -> Result<&Event, Rejection> {
        self.voice_mut(voice)
            .get(&time)
            .ok_or(Rejection::UnknownEvent(id))
    }

    /// Returns the event that an event from `time` to `end` would overlap in
    /// its voice. Only events of the same measure can overlap, because every
    /// event fits its own measure. `from` says whether an event at `time`
    /// itself counts.
    fn overlap(
        &mut self,
        voice: VoiceKey,
        time: TimeKey,
        end: LocalOffset,
        from: Bound<TimeKey>,
    ) -> Option<EventId> {
        let events = self.voice_mut(voice);
        let before = events
            .range(..time)
            .next_back()
            .filter(|((measure, _), event)| *measure == time.0 && !follows(event.end(), time.1));
        let after = events
            .range((from, Bound::Unbounded))
            .next()
            .filter(|((measure, onset), _)| *measure == time.0 && !follows(end, *onset));
        before.or(after).map(|(_, event)| event.id())
    }

    /// Returns the events of a voice, copying it into the draft on first use.
    fn voice_mut(&mut self, key: VoiceKey) -> &mut BTreeMap<TimeKey, Event> {
        let parts = self.parts;
        let measures = &self.measures;
        self.voices.entry(key).or_insert_with(|| {
            voice_at(parts, key)
                .events()
                .iter()
                .filter_map(|event| Some((time_key(measures, event)?, event.clone())))
                .collect()
        })
    }

    /// Returns the index of events and notes, building it on first use.
    fn index(&mut self) -> &Index {
        let parts = self.parts;
        let measures = &self.measures;
        let voices = &self.voices;
        self.index
            .get_or_insert_with(|| Index::build(parts, measures, voices))
    }

    /// Records a new event in the index, if it exists yet. A later build
    /// finds the event in the draft.
    fn register(&mut self, voice: VoiceKey, time: TimeKey, event: &Event) {
        if let Some(index) = &mut self.index {
            index.events.insert(event.id(), (voice, time));
            for note in event.notes() {
                index.notes.insert(note.id(), event.id());
            }
        }
    }

    /// Adds a range of a voice in a measure to the region of the batch.
    fn mark(&mut self, voice: VoiceKey, measure: MeasureId, start: LocalOffset, end: LocalOffset) {
        let slot = slot_of(self.parts, voice);
        match self.spans.get(&(slot, measure)) {
            Some(&position) => {
                let span = &mut self.region[position];
                span.start = span.start.min(start);
                span.end = span.end.max(end);
            }
            None => {
                self.spans.insert((slot, measure), self.region.len());
                self.region.push(RegionSpan {
                    voice: slot,
                    measure,
                    start,
                    end,
                });
            }
        }
    }
}

impl Index {
    /// Indexes every event and note of the draft in one pass: the touched
    /// voices from the draft and the others from the snapshot.
    fn build(
        parts: &[Part],
        measures: &HashMap<MeasureId, (usize, OrdinaryLength)>,
        voices: &HashMap<VoiceKey, BTreeMap<TimeKey, Event>>,
    ) -> Self {
        let mut index = Self {
            events: HashMap::new(),
            notes: HashMap::new(),
        };
        for (part_index, part) in parts.iter().enumerate() {
            for (staff_index, staff) in part.staves().iter().enumerate() {
                for (voice_index, voice) in staff.voices().iter().enumerate() {
                    let key = (part_index, staff_index, voice_index);
                    let events: Box<dyn Iterator<Item = &Event>> = match voices.get(&key) {
                        Some(draft) => Box::new(draft.values()),
                        None => Box::new(voice.events().iter()),
                    };
                    for event in events {
                        let Some(time) = time_key(measures, event) else {
                            continue;
                        };
                        index.events.insert(event.id(), (key, time));
                        for note in event.notes() {
                            #[cfg(test)]
                            crate::score::visits::record();
                            index.notes.insert(note.id(), event.id());
                        }
                    }
                }
            }
        }
        index
    }
}

/// Issues the identity of a new event or note.
fn issue<I: crate::identity::IdentityValue>(
    identities: &mut IdentitySequence,
) -> Result<I, Rejection> {
    identities.issue().ok_or(Rejection::IdentitiesExhausted)
}

/// Returns the time key of an event of a validated snapshot, whose measure is
/// always on the grid.
fn time_key(
    measures: &HashMap<MeasureId, (usize, OrdinaryLength)>,
    event: &Event,
) -> Option<TimeKey> {
    let &(index, _) = measures.get(&event.position().measure())?;
    Some((index, event.position().offset()))
}

/// Returns the part that holds a voice. Keys come from the same parts, so the
/// indices are in range.
fn voice_part(parts: &[Part], key: VoiceKey) -> &Part {
    &parts[key.0]
}

/// Returns a voice of the snapshot by its key.
fn voice_at(parts: &[Part], key: VoiceKey) -> &Voice {
    &voice_part(parts, key).staves()[key.1].voices()[key.2]
}

/// Returns the stable slot of a voice.
fn slot_of(parts: &[Part], key: VoiceKey) -> VoiceSlot {
    let staff = &voice_part(parts, key).staves()[key.1];
    VoiceSlot::new(staff.id(), staff.voices()[key.2].number())
}

/// Builds a score from the snapshot's parts with the changed voices replaced.
/// Every untouched part, staff and voice is shared with the snapshot.
fn rebuild(parts: &[Part], mut changed: HashMap<VoiceKey, Vec<Event>>) -> Score {
    let touched_parts: HashSet<usize> = changed.keys().map(|key| key.0).collect();
    let touched_staves: HashSet<(usize, usize)> =
        changed.keys().map(|key| (key.0, key.1)).collect();
    let mut rebuilt = Vec::with_capacity(parts.len());
    for (part_index, part) in parts.iter().enumerate() {
        if !touched_parts.contains(&part_index) {
            rebuilt.push(part.clone());
            continue;
        }
        let mut staves = Vec::with_capacity(part.staves().len());
        for (staff_index, staff) in part.staves().iter().enumerate() {
            if !touched_staves.contains(&(part_index, staff_index)) {
                staves.push(staff.clone());
                continue;
            }
            let mut voices = Vec::with_capacity(staff.voices().len());
            for (voice_index, voice) in staff.voices().iter().enumerate() {
                voices.push(
                    match changed.remove(&(part_index, staff_index, voice_index)) {
                        Some(events) => Voice::new(voice.number(), events),
                        None => voice.clone(),
                    },
                );
            }
            staves.push(Staff::new(staff.id(), voices));
        }
        rebuilt.push(Part::new(part.id(), part.instrument().clone(), staves));
    }
    Score::new(rebuilt)
}
