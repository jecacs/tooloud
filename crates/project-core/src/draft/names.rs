//! What a command names, read off before it runs.

use super::{Cell, Draft, NoteHome};
use crate::{
    Command, CopyScope, Dependency, EventId, EventRef, GraceEventId, MeasureFormPlacement,
    MeasureId, NoteId, NoteRef, Part, PartId, VoiceSlot,
};

impl Draft<'_> {
    /// Whether everything the command names exists in the draft and is
    /// allowed: `edits` answers for what the command changes, `reads` for
    /// music and media that it takes from elsewhere or that its refusal could
    /// describe. `added` answers for what the holder's own version added to
    /// the granted snapshot. That hides nothing, so a command may remove or
    /// describe it without a target, which could not name it anyway.
    ///
    /// A reference to an earlier command of a batch names nothing of its own.
    /// [`Draft::apply`] records everything the command then really touches.
    pub(crate) fn names_only(
        &mut self,
        command: &Command,
        edits: impl Fn(Dependency) -> bool,
        reads: impl Fn(Dependency) -> bool,
        added: impl Fn(Dependency) -> bool,
    ) -> bool {
        let removes = |fact| edits(fact) || added(fact);
        let describes = |fact| reads(fact) || added(fact);
        let edits_cell = |cell: Option<Cell>| cell.is_some_and(|cell| edits(music(cell)));
        match *command {
            // These operations require a trusted local edit.
            Command::PlaceEvent { .. }
            | Command::SetLetRing { .. }
            | Command::SetPalmMute { .. } => false,
            Command::InsertNote {
                voice, position, ..
            }
            | Command::InsertRest {
                voice, position, ..
            }
            | Command::InsertGraceNote {
                voice, position, ..
            } => edits(music((voice, position.measure()))),
            Command::AddChordTone { event, .. }
            | Command::ChangeDuration { event, .. }
            | Command::DeleteEvent { event } => match event {
                EventRef::Existing(event) => edits_cell(self.cell_of_event(event)),
                EventRef::Inserted(_) => true,
            },
            Command::ChangeFret { note, .. }
            | Command::ChangeWrittenPitch { note, .. }
            | Command::ChangePercussionSound { note, .. }
            | Command::ChangeAccidental { note, .. }
            | Command::DeleteNote { note } => edits_cell(self.cell_of_note(note)),
            Command::DeleteGraceEvent { grace } => edits_cell(self.cell_of_grace(grace)),
            Command::AddTie { from, to } => [from, to].into_iter().all(|end| match end {
                NoteRef::Existing(note) => edits_cell(self.cell_of_note(note)),
                NoteRef::Inserted(_) => true,
            }),
            Command::RemoveTie { from, to } => [from, to]
                .into_iter()
                .all(|note| edits_cell(self.cell_of_note(note))),
            Command::SetClef { staff, .. }
            | Command::RemoveClef { staff, .. }
            | Command::SetWrittenKey { staff, .. }
            | Command::RemoveWrittenKey { staff, .. }
            | Command::SetDynamic { staff, .. }
            | Command::RemoveDynamic { staff, .. } => edits(Dependency::StaffMarkings(staff)),
            Command::SetTempo { .. } | Command::RemoveTempo { .. } => edits(Dependency::Tempo),
            Command::ChangeForm { .. } => edits(Dependency::Form),
            Command::SetWrittenTempo { .. }
            | Command::RemoveWrittenTempo { .. }
            | Command::SetRepeatMarkers { .. } => edits(Dependency::Grid),
            // A measure that joins the form moves every pass after it.
            Command::InsertMeasure { form, .. } => {
                edits(Dependency::Grid)
                    && (form == MeasureFormPlacement::GridOnly || edits(Dependency::Form))
            }
            // A measure, a part or a staff goes with all the music and
            // markings it can hold. Whether it holds any must not decide the
            // answer, which would tell of them. What does not exist is not
            // something the version added: it gets the answer of what is
            // hidden.
            Command::DeleteMeasure { measure } => {
                let mut staves = self.parts.iter().flat_map(|part| part.staves());
                self.measures.contains_key(&measure)
                    && edits(Dependency::Grid)
                    && edits(Dependency::Form)
                    && staves.all(|staff| removes(Dependency::StaffMarkings(staff.id())))
                    && self
                        .voices()
                        .all(|(_, voice)| removes(music((voice, measure))))
            }
            Command::DeletePart { part } => {
                let Some(held) = self.parts.iter().find(|held| held.id() == part) else {
                    return false;
                };
                let mut staves = held.staves().iter();
                edits(Dependency::ScoreStructure)
                    && removes(Dependency::Instrument(part))
                    && staves.all(|staff| removes(Dependency::StaffMarkings(staff.id())))
                    && self.every_measure(|owner, _| owner == part, &removes)
            }
            Command::DeleteStaff { staff } => {
                let mut staves = self.parts.iter().flat_map(|part| part.staves());
                staves.any(|held| held.id() == staff)
                    && edits(Dependency::ScoreStructure)
                    && removes(Dependency::StaffMarkings(staff))
                    && self.every_measure(|_, voice| voice.staff() == staff, &removes)
            }
            // A refused length describes what lies past the new end.
            Command::SetMeasureLength { measure, .. } => {
                let mut staves = self.parts.iter().flat_map(|part| part.staves());
                self.measures.contains_key(&measure)
                    && edits(Dependency::Grid)
                    && staves.all(|staff| describes(Dependency::StaffMarkings(staff.id())))
                    && self
                        .voices()
                        .all(|(_, voice)| describes(music((voice, measure))))
            }
            Command::AddPart { .. } | Command::AddStaff { .. } | Command::AddVoice { .. } => {
                edits(Dependency::ScoreStructure)
            }
            // A source is known through a track that plays it. A link shows
            // where its pass starts, which the form and the grid decide.
            Command::AddClip {
                track,
                source,
                link,
                ..
            } => {
                edits(Dependency::Track(track))
                    && (link.is_none() || reads(Dependency::Form) && reads(Dependency::Grid))
                    && self.media.tracks().iter().any(|holder| {
                        holder.clips().iter().any(|clip| clip.source() == source)
                            && reads(Dependency::Track(holder.id()))
                    })
            }
            Command::SplitClip { clip, .. } | Command::UnlinkClip { clip } => self
                .media
                .clip(clip)
                .is_some_and(|(track, _)| edits(Dependency::Track(track.id()))),
            // A sound that loses its MIDI number leaves its hits unplayable,
            // and a refusal for that lists them wherever they are.
            Command::RemapPercussion { part, midi, .. } => {
                edits(Dependency::Instrument(part))
                    && (midi.is_some() || self.every_measure(|owner, _| owner == part, &describes))
            }
            // A refused retuning can list notes of the whole part.
            Command::RetunePart { part, .. } => {
                edits(Dependency::Instrument(part))
                    && self.every_measure(|owner, _| owner == part, &describes)
            }
            Command::CopyMeasures {
                ref source,
                target_start,
                ref scope,
            } => {
                let grid = self.timeline.measures();
                let (all, named): (bool, &[PartId]) = match scope {
                    CopyScope::AllParts => (true, &[]),
                    CopyScope::Parts(parts) => (false, parts),
                };
                let known = |part: &PartId| self.parts.iter().any(|held| held.id() == *part);
                if !named.iter().all(known) {
                    return false;
                }
                let mut voices: Vec<VoiceSlot> = Vec::new();
                let scoped = |part: &&Part| all || named.contains(&part.id());
                for part in self.parts.iter().filter(scoped) {
                    // One voice stands for its part, as targets name parts.
                    let mut staves = part.staves().iter();
                    let voice = staves.find_map(|staff| {
                        let voice = staff.voices().first()?;
                        Some(VoiceSlot::new(staff.id(), voice.number()))
                    });
                    match voice {
                        Some(voice) => voices.push(voice),
                        // A part that is named without a voice is known by
                        // its instrument alone, which the copy reads. Hidden,
                        // it gets the answer of a part that does not exist.
                        None if all || describes(Dependency::Instrument(part.id())) => {}
                        None => return false,
                    }
                }
                // A copy of nothing, of no part or past the last measure
                // names nothing, and its refusal would tell of the grid.
                let targets = grid
                    .iter()
                    .skip_while(|measure| measure.id() != target_start);
                let targets: Vec<MeasureId> = targets
                    .take(source.len())
                    .map(|measure| measure.id())
                    .collect();
                let every = |allowed: &dyn Fn(Dependency) -> bool, measures: &[MeasureId]| {
                    let mut cells = measures
                        .iter()
                        .flat_map(|&measure| voices.iter().map(move |&voice| (voice, measure)));
                    cells.all(|cell| allowed(music(cell)))
                };
                !source.is_empty()
                    && !voices.is_empty()
                    && targets.len() == source.len()
                    && every(&edits, &targets)
                    && every(&reads, source)
            }
        }
    }

    fn cell_of_event(&mut self, event: EventId) -> Option<Cell> {
        let &(slot, (measure, _)) = self.index().events.get(&event)?;
        Some((slot, self.measure_at(measure)?))
    }

    fn cell_of_grace(&mut self, grace: GraceEventId) -> Option<Cell> {
        let &(slot, (measure, ..)) = self.index().graces.get(&grace)?;
        Some((slot, self.measure_at(measure)?))
    }

    fn cell_of_note(&mut self, note: NoteId) -> Option<Cell> {
        match *self.index().notes.get(&note)? {
            NoteHome::Ordinary(event) => self.cell_of_event(event),
            NoteHome::Grace(grace) => self.cell_of_grace(grace),
        }
    }

    fn measure_at(&self, index: usize) -> Option<MeasureId> {
        self.timeline
            .measures()
            .get(index)
            .map(|measure| measure.id())
    }

    /// Returns every voice of the score with the part it belongs to.
    fn voices(&self) -> impl Iterator<Item = (PartId, VoiceSlot)> + '_ {
        self.parts.iter().flat_map(|part| {
            part.staves().iter().flat_map(move |staff| {
                let voices = staff.voices().iter();
                voices.map(move |voice| (part.id(), VoiceSlot::new(staff.id(), voice.number())))
            })
        })
    }

    /// Whether `allowed` holds for every measure of the chosen voices.
    fn every_measure(
        &self,
        chosen: impl Fn(PartId, VoiceSlot) -> bool,
        allowed: &impl Fn(Dependency) -> bool,
    ) -> bool {
        let grid = self.timeline.measures();
        let mut voices = self.voices().filter(|&(part, voice)| chosen(part, voice));
        voices.all(|(_, voice)| {
            let mut cells = grid.iter().map(|measure| (voice, measure.id()));
            cells.all(|cell| allowed(music(cell)))
        })
    }
}

/// The fact that a cell is.
fn music((voice, measure): Cell) -> Dependency {
    Dependency::Cell { voice, measure }
}
