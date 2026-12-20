//! The evolving candidate of one batch of commands.
//!
//! The commands of a batch apply in order to one draft of the score. A
//! command sees the result of the commands before it. The draft copies a voice
//! only when a command touches it, as its list of events in time order, and
//! leaves every other branch shared with the snapshot. Each command is checked
//! as it applies: its targets exist, its events fit their measures and do not
//! overlap their neighbours, and its notes follow the same rules as an edit
//! proposal. A failure therefore names the command and the entities involved.
//! The command service validates the whole candidate with [`Project::new`]
//! before it publishes anything.
//!
//! When the batch ends, each copied voice is compared with the snapshot once.
//! The comparison decides whether the music changed at all, which notes are
//! new or changed, and which spans of each voice and measure differ. A note
//! that a command named but left as it was therefore neither appears in the
//! region nor counts for the playability promise.
//!
//! A raw identity, a [`NoteId`] or [`EventRef::Existing`], names only an
//! entity of the snapshot the batch started from that still exists at that
//! step. The batch keeps track of the events and notes it created, so an
//! identity it issued, which a caller may have seen in an earlier rejection
//! or may reach by chance, never binds to one of them. A new event is named
//! with [`EventRef::Inserted`]. A new note cannot be edited by the batch that
//! created it.
//!
//! Targets are found through one index of events and notes. It is built from
//! the draft on the first lookup and kept up to date as commands insert and
//! delete, so a batch of many commands costs one pass over the score rather
//! than one search per command. Within a voice an event is found by binary
//! search on its measure and onset.

use std::collections::{HashMap, HashSet};

use crate::edit::{Rewritten, checked, fretted, refretted, rewritten, rewritten_on, written_note};
use crate::identity::{IdentitySequence, IdentityValue};
use crate::validation::{fits_measure, follows};
use crate::{
    Anchor, Clip, ClipId, Command, CommandResult, Dependency, Event, EventId, EventRef,
    InstrumentAssignment, LocalOffset, MeasureId, MeasurePosition, Media, Note, NoteId, NoteInput,
    Occurrence, OccurrenceLink, OrdinaryLength, Part, PerformancePosition, PlacementChange,
    Project, RegionSpan, Rejection, Score, SourceFrame, SourceId, SourceRange, Staff, TempoChange,
    TempoMap, TempoMark, Timeline, Track, TrackId, Voice, VoiceSlot, WrittenValue,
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

/// The grid index and length of each measure.
type Measures = HashMap<MeasureId, (usize, OrdinaryLength)>;

/// The candidate of one batch.
pub(crate) struct Draft<'a> {
    /// The parts of the snapshot, empty when it has no score.
    parts: &'a [Part],
    measures: Measures,
    /// The voices that commands touched, each with its events in time order.
    voices: HashMap<VoiceKey, Vec<Event>>,
    /// Where each event and note is, built on the first lookup.
    index: Option<Index>,
    /// The identities still free for new events and notes.
    identities: IdentitySequence,
    results: Vec<CommandResult>,
    /// The voices and measures that commands touched, in the order of the
    /// first touch.
    touched_cells: Vec<Cell>,
    seen_cells: HashSet<Cell>,
    /// The events and notes that this batch created. A raw identity never
    /// names them.
    created_events: HashSet<EventId>,
    created_notes: HashSet<NoteId>,
    /// For each note, the commands that created it or changed it or the
    /// length of its event at their step, in order. A step that left both as
    /// they were is not among them.
    contributors: HashMap<NoteId, Vec<usize>>,
    /// The timeline and media of the snapshot.
    base_timeline: &'a Timeline,
    base_media: &'a Media,
    /// The timeline after the commands so far, with its tempo map and form.
    timeline: Timeline,
    /// The media after the commands so far.
    media: Media,
    /// The clips that this batch created. A raw identity never names them.
    created_clips: HashSet<ClipId>,
    /// The facts other than voices and measures that commands read, in the
    /// order of the first read.
    reads: Vec<Dependency>,
    seen_reads: HashSet<Dependency>,
}

/// One voice within one measure.
pub(crate) type Cell = (VoiceSlot, MeasureId);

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
    /// The spans whose music changed, in the order the batch first touched
    /// them.
    pub(crate) region: Vec<RegionSpan>,
    /// The notes that are new or differ from the snapshot. A note of an event
    /// whose written value changed counts as changed.
    pub(crate) touched: HashSet<NoteId>,
    /// Every voice and measure that a command touched, in the order of the
    /// first touch, including those whose music ended up unchanged. A
    /// proposal reads them.
    pub(crate) touched_cells: Vec<Cell>,
    /// The notes that the batch created.
    pub(crate) created_notes: HashSet<NoteId>,
    /// For each note, the commands that created it or changed it or the
    /// length of its event at their step, in order. A step that left both as
    /// they were is not among them.
    pub(crate) contributors: HashMap<NoteId, Vec<usize>>,
    /// The changed timeline, or `None` when its tempo map and form did not
    /// change.
    pub(crate) timeline: Option<Timeline>,
    /// The changed media, or `None` when no clip changed.
    pub(crate) media: Option<Media>,
    /// What changed in the timing and the clips, tempo first, then the form,
    /// then the clips in track order.
    pub(crate) placement: Vec<PlacementChange>,
    /// The facts other than voices and measures that the commands read.
    pub(crate) reads: Vec<Dependency>,
}

impl<'a> Draft<'a> {
    /// Starts an empty draft of a snapshot. New identities continue the
    /// snapshot's identity record.
    pub(crate) fn new(snapshot: &'a Project) -> Self {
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
            identities: snapshot.identity_sequence(),
            results: Vec::new(),
            touched_cells: Vec::new(),
            seen_cells: HashSet::new(),
            created_events: HashSet::new(),
            created_notes: HashSet::new(),
            contributors: HashMap::new(),
            base_timeline: snapshot.timeline(),
            base_media: snapshot.media(),
            timeline: snapshot.timeline().clone(),
            media: snapshot.media().clone(),
            created_clips: HashSet::new(),
            reads: Vec::new(),
            seen_reads: HashSet::new(),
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
        }
    }

    /// Finishes the draft. Voices whose events ended up as they were stay
    /// shared with the snapshot.
    pub(crate) fn finish(self) -> Finished {
        let mut changed: HashMap<VoiceKey, Vec<Event>> = HashMap::new();
        let mut spans: HashMap<Cell, (LocalOffset, LocalOffset)> = HashMap::new();
        let mut touched = HashSet::new();
        for (key, events) in self.voices {
            let original = voice_at(self.parts, key).events();
            let slot = slot_of(self.parts, key);
            if compare(original, &events, slot, &mut spans, &mut touched) {
                changed.insert(key, events);
            }
        }
        let region = self
            .touched_cells
            .iter()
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
        let score = (!changed.is_empty()).then(|| rebuild(self.parts, changed));
        let placement = placement(
            self.base_timeline,
            &self.timeline,
            self.base_media,
            &self.media,
        );
        let timeline = (self.timeline != *self.base_timeline).then_some(self.timeline);
        let media = (self.media != *self.base_media).then_some(self.media);
        Finished {
            score,
            identities: self.identities,
            results: self.results,
            region,
            touched,
            touched_cells: self.touched_cells,
            created_notes: self.created_notes,
            contributors: self.contributors,
            timeline,
            media,
            placement,
            reads: self.reads,
        }
    }

    /// Sets the tempo from a position on, replacing a change there.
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

    /// Removes the tempo change at a position other than the origin.
    fn remove_tempo(&mut self, at: PerformancePosition) -> Result<(), Rejection> {
        self.read_placement();
        if at == PerformancePosition::ORIGIN {
            return Err(Rejection::OriginTempo);
        }
        let mut changes = self.timeline.tempo().changes().to_vec();
        let index = changes
            .binary_search_by(|existing| existing.at().cmp(&at))
            .map_err(|_| Rejection::NoTempoChange(at))?;
        changes.remove(index);
        self.retime(changes)?;
        self.results.push(CommandResult::TempoRemoved { at });
        Ok(())
    }

    /// Gives the draft's timeline a map of these changes.
    fn retime(&mut self, changes: Vec<TempoChange>) -> Result<(), Rejection> {
        let tempo = TempoMap::new(changes).map_err(Rejection::Tempo)?;
        self.timeline = self.timeline.clone().with_tempo(tempo);
        Ok(())
    }

    /// Plays the measures in another order, unless a link would lose its
    /// occurrence.
    fn change_form(&mut self, order: &[MeasureId]) -> Result<(), Rejection> {
        // A new order moves every later occurrence, so the batch depends on
        // the whole document.
        self.read(Dependency::Document);
        let timeline = self
            .timeline
            .clone()
            .with_form(order.iter().copied())
            .map_err(Rejection::Form)?;
        for clip in self.media.tracks().iter().flat_map(|track| track.clips()) {
            if let Some(link) = clip.link()
                && !link.holds(&timeline)
            {
                return Err(Rejection::LinkedOccurrence {
                    clip: clip.id(),
                    occurrence: link.occurrence(),
                });
            }
        }
        self.timeline = timeline;
        self.results.push(CommandResult::FormChanged);
        Ok(())
    }

    /// Places a range of a source on a track as a new clip.
    fn add_clip(
        &mut self,
        track: TrackId,
        source: SourceId,
        range: SourceRange,
        anchor: &Anchor,
        link: Option<Occurrence>,
    ) -> Result<(), Rejection> {
        self.read(Dependency::Track(track));
        self.read_placement();
        let mut clips = self
            .media
            .track(track)
            .ok_or(Rejection::UnknownTrack(track))?
            .clips()
            .to_vec();
        if clips.len() >= Track::MAX_CLIPS {
            return Err(Rejection::TooManyClips(track));
        }
        let frames = self
            .media
            .source(source)
            .ok_or(Rejection::UnknownSource(source))?
            .frames();
        if !range.fits(frames) {
            return Err(Rejection::RangeBeyondSource {
                source,
                end: range.end(),
                frames,
            });
        }
        let link = match link {
            None => None,
            Some(occurrence) => {
                let start = self
                    .timeline
                    .start_of(occurrence)
                    .ok_or(Rejection::MissingOccurrence(occurrence))?;
                Some(OccurrenceLink::new(occurrence, start))
            }
        };
        let mut identities = self.identities;
        let id = issue(&mut identities)?;
        let clip = Clip::new(id, source, range, anchor.clone());
        clips.push(match link {
            Some(link) => clip.with_link(link),
            None => clip,
        });
        self.media = self.media.with_track(track, clips);
        self.identities = identities;
        self.created_clips.insert(id);
        self.results
            .push(CommandResult::ClipAdded { track, clip: id });
        Ok(())
    }

    /// Splits a clip in two pieces that keep its anchor and link.
    fn split_clip(&mut self, clip: ClipId, at: SourceFrame) -> Result<(), Rejection> {
        let (track, mut clips, index) = self.clip_on_track(clip)?;
        // The split point was chosen against the music it sounds with.
        self.read_placement();
        if clips.len() >= Track::MAX_CLIPS {
            return Err(Rejection::TooManyClips(track));
        }
        let mut identities = self.identities;
        let piece = issue(&mut identities)?;
        let (first, second) = clips
            .get(index)
            .and_then(|whole| whole.split(at, piece))
            .ok_or(Rejection::SplitOutsideClip { clip, at })?;
        clips.splice(index..=index, [first, second]);
        self.media = self.media.with_track(track, clips);
        self.identities = identities;
        self.created_clips.insert(piece);
        self.results.push(CommandResult::ClipSplit { clip, piece });
        Ok(())
    }

    /// Removes a clip's link to an occurrence.
    fn unlink_clip(&mut self, clip: ClipId) -> Result<(), Rejection> {
        let (track, mut clips, index) = self.clip_on_track(clip)?;
        if let Some(whole) = clips.get_mut(index) {
            *whole = whole.unlinked();
        }
        self.media = self.media.with_track(track, clips);
        self.results.push(CommandResult::ClipUnlinked { clip });
        Ok(())
    }

    /// Finds a clip of the snapshot that still exists, with a copy of its
    /// track's clips and its index there.
    fn clip_on_track(&mut self, clip: ClipId) -> Result<(TrackId, Vec<Clip>, usize), Rejection> {
        if self.created_clips.contains(&clip) {
            return Err(Rejection::UnknownClip(clip));
        }
        let (track, index) = self
            .media
            .tracks()
            .iter()
            .find_map(|track| {
                track
                    .clips()
                    .iter()
                    .position(|candidate| candidate.id() == clip)
                    .map(|index| (track, index))
            })
            .ok_or(Rejection::UnknownClip(clip))?;
        let (id, clips) = (track.id(), track.clips().to_vec());
        self.read(Dependency::Track(id));
        Ok((id, clips, index))
    }

    /// Records that a command read a fact other than a voice and measure.
    fn read(&mut self, fact: Dependency) {
        if self.seen_reads.insert(fact) {
            self.reads.push(fact);
        }
    }

    /// Records that a command placed something against the music: a tempo
    /// change or a clip. The tempo map and the form decide which written bars
    /// it meets, so its review depends on both.
    fn read_placement(&mut self) {
        self.read(Dependency::Tempo);
        self.read(Dependency::Form);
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
        let events = voice_events(&mut self.voices, self.parts, voice);
        let at = free_place(&self.measures, events, time, &event)
            .map_err(|other| Rejection::Overlap { voice: slot, other })?;
        self.identities = identities;
        self.mark(voice, measure);
        self.created_events.insert(id);
        if let Some(note) = note {
            self.created_notes.insert(note);
            self.contributors.insert(note, vec![self.results.len()]);
        }
        self.register(voice, time, &event);
        voice_events(&mut self.voices, self.parts, voice).insert(at, event);
        self.results.push(match note {
            Some(note) => CommandResult::NoteInserted { event: id, note },
            None => CommandResult::RestInserted { event: id },
        });
        Ok(())
    }

    /// Adds a note to an event that is not a rest.
    fn add_tone(&mut self, target: EventRef, input: NoteInput) -> Result<(), Rejection> {
        let (voice, time, id) = self.locate(target)?;
        let (_, event) = self.event(voice, time, id)?;
        if event.is_rest() {
            return Err(Rejection::RestHasNoNotes(id));
        }
        let mut identities = self.identities;
        let note = self.new_note(voice, issue(&mut identities)?, input)?;
        let note_id = note.id();
        let (at, event) = self.event(voice, time, id)?;
        let event = event.with_added_note(note).map_err(Rejection::Value)?;
        self.identities = identities;
        self.created_notes.insert(note_id);
        self.contributors.insert(note_id, vec![self.results.len()]);
        self.mark(voice, event.position().measure());
        if let Some(index) = &mut self.index {
            index.notes.insert(note_id, id);
        }
        voice_events(&mut self.voices, self.parts, voice)[at] = event;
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
        if self.created_notes.contains(&id) {
            return Err(Rejection::UnknownNote(id));
        }
        let index = self.index();
        let event_id = *index.notes.get(&id).ok_or(Rejection::UnknownNote(id))?;
        let &(voice, time) = index
            .events
            .get(&event_id)
            .ok_or(Rejection::UnknownNote(id))?;
        let instrument = voice_part(self.parts, voice).instrument();
        let (at, event) = self.event(voice, time, event_id)?;
        let current = event
            .notes()
            .iter()
            .find(|note| note.id() == id)
            .ok_or(Rejection::UnknownNote(id))?;
        let note = checked(instrument, edit(instrument, current)?).map_err(Rejection::Note)?;
        // A step that leaves the note exactly as it was explains nothing
        // about it. A respelling with the same MIDI number is a change.
        let changed = note != *current;
        let event = event.with_replaced_note(note);
        self.mark(voice, event.position().measure());
        voice_events(&mut self.voices, self.parts, voice)[at] = event;
        if changed {
            let command = self.results.len();
            self.contributors.entry(id).or_default().push(command);
        }
        self.results.push(result);
        Ok(())
    }

    /// Gives an event another written value. A longer event must still fit
    /// its measure and end before the next event of its voice.
    fn change_duration(&mut self, target: EventRef, value: WrittenValue) -> Result<(), Rejection> {
        let (voice, time, id) = self.locate(target)?;
        let (at, current) = self.event(voice, time, id)?;
        // The same written value keeps every note as it was at this step.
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
        let events = voice_events(&mut self.voices, self.parts, voice);
        if let Some(next) = events.get(at + 1).filter(|next| overlaps(&event, next)) {
            return Err(Rejection::Overlap {
                voice: slot_of(self.parts, voice),
                other: next.id(),
            });
        }
        self.mark(voice, position.measure());
        if changed {
            let command = self.results.len();
            for note in event.notes() {
                self.contributors
                    .entry(note.id())
                    .or_default()
                    .push(command);
            }
        }
        voice_events(&mut self.voices, self.parts, voice)[at] = event;
        self.results
            .push(CommandResult::DurationChanged { event: id });
        Ok(())
    }

    /// Deletes an event and its notes, leaving its time empty.
    fn delete(&mut self, target: EventRef) -> Result<(), Rejection> {
        let (voice, time, id) = self.locate(target)?;
        let (at, _) = self.event(voice, time, id)?;
        let event = voice_events(&mut self.voices, self.parts, voice).remove(at);
        let notes: Vec<NoteId> = event.notes().iter().map(Note::id).collect();
        if let Some(index) = &mut self.index {
            index.events.remove(&id);
            for note in &notes {
                index.notes.remove(note);
            }
        }
        self.mark(voice, event.position().measure());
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
        let &(voice, time) = self
            .index()
            .events
            .get(&id)
            .ok_or(Rejection::UnknownEvent(id))?;
        Ok((voice, time, id))
    }

    /// Returns the position and the event at a time of a voice.
    fn event(
        &mut self,
        voice: VoiceKey,
        time: TimeKey,
        id: EventId,
    ) -> Result<(usize, &Event), Rejection> {
        let events = voice_events(&mut self.voices, self.parts, voice);
        let at = search(&self.measures, events, time).map_err(|_| Rejection::UnknownEvent(id))?;
        // No command moves an event, so the index's time still finds it.
        debug_assert_eq!(events[at].id(), id, "the index lost track of an event");
        Ok((at, &events[at]))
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

    /// Notes that a command touched a voice in a measure. The comparison in
    /// [`Draft::finish`] decides which of these spans changed.
    fn mark(&mut self, voice: VoiceKey, measure: MeasureId) {
        let cell = (slot_of(self.parts, voice), measure);
        if self.seen_cells.insert(cell) {
            self.touched_cells.push(cell);
        }
    }
}

impl Index {
    /// Indexes every event and note of the draft in one pass: the touched
    /// voices from the draft and the others from the snapshot.
    fn build(parts: &[Part], measures: &Measures, voices: &HashMap<VoiceKey, Vec<Event>>) -> Self {
        // Sizing the maps for the snapshot's events avoids rehashing them as
        // they grow. A chord adds notes beyond that, which the map absorbs.
        let events: usize = parts
            .iter()
            .flat_map(Part::staves)
            .flat_map(Staff::voices)
            .map(|voice| voice.events().len())
            .sum();
        let mut index = Self {
            events: HashMap::with_capacity(events),
            notes: HashMap::with_capacity(events),
        };
        for (part_index, part) in parts.iter().enumerate() {
            for (staff_index, staff) in part.staves().iter().enumerate() {
                for (voice_index, voice) in staff.voices().iter().enumerate() {
                    let key = (part_index, staff_index, voice_index);
                    let events = voices.get(&key).map_or(voice.events(), Vec::as_slice);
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

/// Lists what changed in the timing and the clips from a snapshot's timeline
/// and media to a draft's: the earliest tempo change, a new form and every
/// clip added, changed or removed, by track.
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
    if !base_timeline.form().eq(timeline.form()) {
        changes.push(PlacementChange::Form);
    }
    if base_media != media {
        // No command removes a clip, so a changed track lists each clip that
        // is new or differs, found by identity.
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

/// Builds the score of `current` with the music of `reviewed` in the given
/// cells, so that a reviewed proposal changes nothing else.
///
/// Every event of a listed voice that lies in a listed measure is replaced by
/// the reviewed candidate's events there, and the voice is sorted again by
/// measure and onset. Every other voice, staff and part stays shared with
/// `current`. Returns `None` when a listed voice or measure no longer exists,
/// which the dependencies of a fresh proposal rule out.
pub(crate) fn transplant(current: &Project, reviewed: &Project, cells: &[Cell]) -> Option<Score> {
    let parts = current.score()?.parts();
    let reviewed = reviewed.score()?;
    let measures: Measures = current
        .timeline()
        .measures()
        .iter()
        .enumerate()
        .map(|(index, measure)| (measure.id(), (index, measure.actual_length())))
        .collect();
    let mut wanted: HashMap<VoiceSlot, HashSet<MeasureId>> = HashMap::new();
    for &(slot, measure) in cells {
        measures.get(&measure)?;
        wanted.entry(slot).or_default().insert(measure);
    }
    let mut changed = HashMap::new();
    for (part_index, part) in parts.iter().enumerate() {
        for (staff_index, staff) in part.staves().iter().enumerate() {
            for (voice_index, voice) in staff.voices().iter().enumerate() {
                let slot = VoiceSlot::new(staff.id(), voice.number());
                let Some(listed) = wanted.remove(&slot) else {
                    continue;
                };
                let inside = |event: &&Event| listed.contains(&event.position().measure());
                let mut events: Vec<Event> = voice
                    .events()
                    .iter()
                    .filter(|event| !inside(event))
                    .cloned()
                    .collect();
                events.extend(
                    reviewed
                        .voice(slot)?
                        .events()
                        .iter()
                        .filter(inside)
                        .cloned(),
                );
                events.sort_by_key(|event| time_key(&measures, event));
                changed.insert((part_index, staff_index, voice_index), events);
            }
        }
    }
    // A listed voice that the current score lacks cannot take the change.
    if !wanted.is_empty() {
        return None;
    }
    Some(rebuild(parts, changed))
}

/// Returns the events of a voice, copying them into the draft on first use.
fn voice_events<'v>(
    voices: &'v mut HashMap<VoiceKey, Vec<Event>>,
    parts: &[Part],
    key: VoiceKey,
) -> &'v mut Vec<Event> {
    voices
        .entry(key)
        .or_insert_with(|| voice_at(parts, key).events().to_vec())
}

/// Finds a time in a voice: `Ok` with the position of the event there, or
/// `Err` with the position a new event at that time would take.
fn search(measures: &Measures, events: &[Event], time: TimeKey) -> Result<usize, usize> {
    events.binary_search_by(|event| time_key(measures, event).cmp(&Some(time)))
}

/// Returns where a new event goes in its voice, or the event it would
/// overlap there.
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

/// Returns whether an earlier event of a voice overlaps a later one. Only
/// events of the same measure can, because each fits its own measure.
fn overlaps(earlier: &Event, later: &Event) -> bool {
    earlier.position().measure() == later.position().measure()
        && !follows(earlier.end(), later.position().offset())
}

/// Records what changed from a voice of the snapshot to its draft: the span of
/// every added, deleted or changed event, by voice and measure, and every note
/// that is new or differs. A new written value changes every note of its
/// event, because each note now lasts another length. Returns whether anything
/// changed.
///
/// Most batches change a few events of a long voice. The equal events at both
/// ends are skipped by direct comparison, which is cheap because an untouched
/// event shares its notes with the snapshot. Only the events in between are
/// matched by identity.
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

/// Widens the changed span of a voice and measure to cover an event.
fn widen(spans: &mut HashMap<Cell, (LocalOffset, LocalOffset)>, slot: VoiceSlot, event: &Event) {
    let (onset, end) = (event.position().offset(), event.end());
    let span = spans
        .entry((slot, event.position().measure()))
        .or_insert((onset, end));
    span.0 = span.0.min(onset);
    span.1 = span.1.max(end);
}

/// Issues the identity of a new event or note.
fn issue<I: IdentityValue>(identities: &mut IdentitySequence) -> Result<I, Rejection> {
    identities.issue().ok_or(Rejection::IdentitiesExhausted)
}

/// Returns the time key of an event of a validated snapshot, whose measure is
/// always on the grid.
fn time_key(measures: &Measures, event: &Event) -> Option<TimeKey> {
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
