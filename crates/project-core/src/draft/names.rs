//! What a command names, read off before it runs.

use super::{Cell, Draft, NoteHome};
use crate::{
    Command, CopyScope, Dependency, EventId, EventRef, GraceEventId, MeasureFormPlacement,
    MeasureId, NoteId, NoteRef, Part, PartId, TrackId, VoiceSlot,
};

/// What a command needs permission to do with its named target.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Access {
    Edit,
    Read,
    Remove,
    Describe,
}

/// What one command explicitly names. Keep a rectangle of voice bars as its
/// two axes, even when it reaches too many cells to record individually.
#[derive(Clone, Debug)]
pub(crate) enum Named {
    Fact(Access, Dependency),
    Cells {
        access: Access,
        voices: Vec<VoiceSlot>,
        measures: Vec<MeasureId>,
    },
    Source(Vec<TrackId>),
}

impl Draft<'_> {
    /// Whether delegated work supports the command before resolving any target.
    pub(crate) fn supports_work(command: &Command) -> bool {
        match command {
            Command::InsertMeasure {
                form: MeasureFormPlacement::InFormWithOpeningContext,
                ..
            }
            | Command::SetSongMetadata { .. }
            | Command::SetSection { .. }
            | Command::PlaceEvent { .. }
            | Command::SetLetRing { .. }
            | Command::SetPalmMute { .. }
            | Command::SetArticulation { .. }
            | Command::SetVibrato { .. }
            | Command::SetBend { .. }
            | Command::SetTremoloBarVibrato { .. }
            | Command::SetTransition { .. }
            | Command::SetRepeatSection { .. } => false,
            Command::InsertNote { .. }
            | Command::InsertRest { .. }
            | Command::AddChordTone { .. }
            | Command::ChangeFret { .. }
            | Command::ChangeWrittenPitch { .. }
            | Command::ChangeDuration { .. }
            | Command::DeleteEvent { .. }
            | Command::SetTempo { .. }
            | Command::RemoveTempo { .. }
            | Command::ChangeForm { .. }
            | Command::AddClip { .. }
            | Command::SplitClip { .. }
            | Command::UnlinkClip { .. }
            | Command::ChangePercussionSound { .. }
            | Command::RetunePart { .. }
            | Command::RemapPercussion { .. }
            | Command::ChangeAccidental { .. }
            | Command::DeleteNote { .. }
            | Command::InsertGraceNote { .. }
            | Command::DeleteGraceEvent { .. }
            | Command::AddTie { .. }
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
            | Command::CopyMeasures { .. } => true,
        }
    }

    /// Checks the targets a command names before it runs, in order. References
    /// to earlier commands of the batch name nothing of their own.
    pub(crate) fn names_only(
        &mut self,
        command: &Command,
        mut allows: impl FnMut(Named) -> bool,
    ) -> bool {
        let mut name = |access, fact| allows(Named::Fact(access, fact));
        let mut edits_cell =
            |cell: Option<Cell>| cell.is_some_and(|cell| name(Access::Edit, music(cell)));
        match *command {
            Command::InsertNote {
                voice, position, ..
            }
            | Command::InsertRest {
                voice, position, ..
            }
            | Command::InsertGraceNote {
                voice, position, ..
            } => name(Access::Edit, music((voice, position.measure()))),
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
                // PlaceEvent and references to its results require a local edit.
                NoteRef::Placed { .. } => false,
            }),
            Command::RemoveTie { from, to } => [from, to]
                .into_iter()
                .all(|note| edits_cell(self.cell_of_note(note))),
            Command::SetClef { staff, .. }
            | Command::RemoveClef { staff, .. }
            | Command::SetWrittenKey { staff, .. }
            | Command::RemoveWrittenKey { staff, .. }
            | Command::SetDynamic { staff, .. }
            | Command::RemoveDynamic { staff, .. } => {
                name(Access::Edit, Dependency::StaffMarkings(staff))
            }
            Command::SetTempo { .. } | Command::RemoveTempo { .. } => {
                name(Access::Edit, Dependency::Tempo)
            }
            Command::ChangeForm { .. } => name(Access::Edit, Dependency::Form),
            Command::SetWrittenTempo { .. }
            | Command::RemoveWrittenTempo { .. }
            | Command::SetRepeatMarkers { .. } => name(Access::Edit, Dependency::Grid),
            // A measure that joins the form moves every pass after it.
            Command::InsertMeasure {
                form: MeasureFormPlacement::InFormWithOpeningContext,
                ..
            } => false,
            Command::InsertMeasure { form, .. } => {
                name(Access::Edit, Dependency::Grid)
                    && (form == MeasureFormPlacement::GridOnly
                        || name(Access::Edit, Dependency::Form))
            }
            // A measure, a part or a staff goes with all the music and
            // markings it can hold. Whether it holds any must not decide the
            // answer, which would tell of them. What does not exist is not
            // something the version added: it gets the answer of what is
            // hidden.
            Command::DeleteMeasure { measure } => {
                let mut staves = self.parts.iter().flat_map(|part| part.staves());
                self.measures.contains_key(&measure)
                    && name(Access::Edit, Dependency::Grid)
                    && name(Access::Edit, Dependency::Form)
                    && staves
                        .all(|staff| name(Access::Remove, Dependency::StaffMarkings(staff.id())))
                    && allows(Named::Cells {
                        access: Access::Remove,
                        voices: self.voices().map(|(_, voice)| voice).collect(),
                        measures: vec![measure],
                    })
            }
            Command::DeletePart { part } => {
                let Some(held) = self.parts.iter().find(|held| held.id() == part) else {
                    return false;
                };
                let mut staves = held.staves().iter();
                name(Access::Edit, Dependency::ScoreStructure)
                    && name(Access::Remove, Dependency::Instrument(part))
                    && staves
                        .all(|staff| name(Access::Remove, Dependency::StaffMarkings(staff.id())))
                    && allows(self.named_cells(Access::Remove, |owner, _| owner == part))
            }
            Command::DeleteStaff { staff } => {
                let mut staves = self.parts.iter().flat_map(|part| part.staves());
                staves.any(|held| held.id() == staff)
                    && name(Access::Edit, Dependency::ScoreStructure)
                    && name(Access::Remove, Dependency::StaffMarkings(staff))
                    && allows(self.named_cells(Access::Remove, |_, voice| voice.staff() == staff))
            }
            // A refused length describes what lies past the new end.
            Command::SetMeasureLength { measure, .. } => {
                let mut staves = self.parts.iter().flat_map(|part| part.staves());
                self.measures.contains_key(&measure)
                    && name(Access::Edit, Dependency::Grid)
                    && staves
                        .all(|staff| name(Access::Describe, Dependency::StaffMarkings(staff.id())))
                    && allows(Named::Cells {
                        access: Access::Describe,
                        voices: self.voices().map(|(_, voice)| voice).collect(),
                        measures: vec![measure],
                    })
            }
            Command::AddPart { .. } | Command::AddStaff { .. } | Command::AddVoice { .. } => {
                name(Access::Edit, Dependency::ScoreStructure)
            }
            Command::MovePart { .. } => {
                name(Access::Read, Dependency::ScoreStructure)
                    && name(Access::Edit, Dependency::ScoreStructure)
            }
            // A source is known through a track that plays it. A link shows
            // where its pass starts, which the form and the grid decide.
            Command::AddClip {
                track,
                source,
                link,
                ..
            } => {
                name(Access::Edit, Dependency::Track(track))
                    && (link.is_none()
                        || name(Access::Read, Dependency::Form)
                            && name(Access::Read, Dependency::Grid))
                    && allows(Named::Source(
                        self.media
                            .tracks()
                            .iter()
                            .filter(|holder| {
                                holder.clips().iter().any(|clip| clip.source() == source)
                            })
                            .map(|holder| holder.id())
                            .collect(),
                    ))
            }
            Command::SplitClip { clip, .. } | Command::UnlinkClip { clip } => self
                .media
                .clip(clip)
                .is_some_and(|(track, _)| name(Access::Edit, Dependency::Track(track.id()))),
            // A sound that loses its MIDI number leaves its hits unplayable,
            // and a refusal for that lists them wherever they are.
            Command::RemapPercussion { part, midi, .. } => {
                name(Access::Edit, Dependency::Instrument(part))
                    && (midi.is_some()
                        || allows(self.named_cells(Access::Describe, |owner, _| owner == part)))
            }
            // A refused retuning can list notes of the whole part.
            Command::RetunePart { part, .. } => {
                name(Access::Edit, Dependency::Instrument(part))
                    && allows(self.named_cells(Access::Describe, |owner, _| owner == part))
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
                        None if all
                            || name(Access::Describe, Dependency::Instrument(part.id())) => {}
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
                !source.is_empty()
                    && !voices.is_empty()
                    && targets.len() == source.len()
                    && allows(Named::Cells {
                        access: Access::Edit,
                        voices: voices.clone(),
                        measures: targets,
                    })
                    && allows(Named::Cells {
                        access: Access::Read,
                        voices,
                        measures: source.clone(),
                    })
            }
            // Trusted-local kinds never name readable work targets.
            _ => false,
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

    /// Names all of the chosen voices over the whole grid.
    fn named_cells(&self, access: Access, chosen: impl Fn(PartId, VoiceSlot) -> bool) -> Named {
        let voices = self
            .voices()
            .filter_map(|(part, voice)| chosen(part, voice).then_some(voice))
            .collect();
        let measures = self
            .timeline
            .measures()
            .iter()
            .map(|measure| measure.id())
            .collect();
        Named::Cells {
            access,
            voices,
            measures,
        }
    }
}

/// The fact that a cell is.
fn music((voice, measure): Cell) -> Dependency {
    Dependency::Cell { voice, measure }
}
