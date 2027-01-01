//! Parts, staves, voices and measures.

use super::{Draft, build_measures, invalid_marking, issue};
use crate::validation::fits_measure;
use crate::{
    ClefChange, CommandResult, Dependency, DynamicMark, InstrumentAssignment, KeyChange,
    LocalOffset, Measure, MeasureFormPlacement, MeasureId, MeasureKind, MeasurePosition,
    OrdinaryLength, Part, PartId, Rejection, RepeatMarker, Score, Staff, StaffId, StructureError,
    TimeSignature, Timeline, ValueError, Voice, VoiceNumber, VoiceSlot, WrittenTempo,
};

impl Draft<'_> {
    pub(super) fn add_part(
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

    pub(super) fn delete_part(&mut self, part_id: PartId) -> Result<(), Rejection> {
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
        self.remove_links_for(&deleted_notes);
        self.index = None;
        self.results
            .push(CommandResult::PartDeleted { part: part_id });
        Ok(())
    }

    pub(super) fn move_part(
        &mut self,
        part: PartId,
        before: Option<PartId>,
    ) -> Result<(), Rejection> {
        let position = |id| {
            self.parts
                .iter()
                .position(|held| held.id() == id && !self.created_parts.contains(&id))
                .ok_or(Rejection::UnknownPart(id))
        };
        let current = position(part)?;
        let destination = match before.map(position).transpose()? {
            Some(anchor) if current < anchor => anchor - 1,
            Some(anchor) => anchor,
            None => self.parts.len() - 1,
        };
        self.read(Dependency::Document);
        self.read(Dependency::ScoreStructure);
        if current < destination {
            self.parts[current..=destination].rotate_left(1);
            self.index = None;
        } else if current > destination {
            self.parts[destination..=current].rotate_right(1);
            self.index = None;
        }
        self.results.push(CommandResult::PartMoved { part, before });
        Ok(())
    }

    pub(super) fn add_staff(&mut self, part_id: PartId, voices_count: u8) -> Result<(), Rejection> {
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

    pub(super) fn delete_staff(&mut self, staff_id: StaffId) -> Result<(), Rejection> {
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
        self.remove_links_for(&deleted_notes);
        self.index = None;
        self.results.push(CommandResult::StaffDeleted {
            part: part_id,
            staff: staff_id,
        });
        Ok(())
    }

    pub(super) fn add_voice(
        &mut self,
        staff_id: StaffId,
        voice_number: VoiceNumber,
    ) -> Result<(), Rejection> {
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

    pub(super) fn insert_measure(
        &mut self,
        before: Option<MeasureId>,
        length: OrdinaryLength,
        time_signature: Option<TimeSignature>,
        kind: MeasureKind,
        form_placement: MeasureFormPlacement,
    ) -> Result<(), Rejection> {
        let inherit = form_placement == MeasureFormPlacement::InFormWithOpeningContext;
        if inherit {
            let opening = &self.timeline.measures()[0];
            if before != Some(opening.id())
                || opening.is_pickup()
                || opening
                    .time_signature()
                    .is_none_or(|meter| meter.nominal_length() != opening.actual_length())
                || kind != MeasureKind::Regular
                || time_signature.is_none_or(|meter| meter.nominal_length() != length)
                || !self.timeline.is_linear()
                || self.timeline.tempo().changes().len() != 1
                || !self.timeline.written_tempos().is_empty()
            {
                return Err(Rejection::InvalidOpeningInsertion);
            }
        }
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
            MeasureFormPlacement::InFormWithOpeningContext => order.insert(0, new_id),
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
        if let Some(opening) = before.filter(|_| inherit) {
            self.copy_opening_markings(opening, new_id)?;
        }

        self.identities = identities;
        self.created_measures.insert(new_id);
        self.timeline = candidate;
        self.measures = build_measures(&self.timeline);
        self.index = None;
        self.results
            .push(CommandResult::MeasureInserted { measure: new_id });
        Ok(())
    }

    fn copy_opening_markings(
        &mut self,
        source: MeasureId,
        target: MeasureId,
    ) -> Result<(), Rejection> {
        let start = MeasurePosition::new(source, LocalOffset::ZERO);
        let target = MeasurePosition::new(target, LocalOffset::ZERO);
        for part in 0..self.parts.len() {
            for index in 0..self.parts[part].staves().len() {
                let staff = &self.parts[part].staves()[index];
                let clef = staff
                    .clefs()
                    .first()
                    .filter(|mark| mark.position() == start);
                let key = staff
                    .key_changes()
                    .first()
                    .filter(|mark| mark.measure() == source);
                let dynamics = staff.dynamics();
                let opening = dynamics.iter().take_while(|mark| mark.position() == start);
                let dynamic_count = opening.clone().count();
                if clef.is_none() && key.is_none() && dynamic_count == 0 {
                    continue;
                }

                let id = staff.id();
                if staff.clefs().len() + usize::from(clef.is_some()) > Staff::MAX_CLEFS {
                    return Err(invalid_marking(StructureError::TooManyClefs(id)));
                }
                if staff.key_changes().len() + usize::from(key.is_some()) > Staff::MAX_KEY_CHANGES {
                    return Err(invalid_marking(StructureError::TooManyKeyChanges(id)));
                }
                if dynamics.len() + dynamic_count > Staff::MAX_DYNAMICS {
                    return Err(invalid_marking(StructureError::TooManyDynamics(id)));
                }

                let clefs = clef
                    .into_iter()
                    .map(|mark| ClefChange::new(target, mark.clef()))
                    .chain(staff.clefs().iter().copied())
                    .collect();
                let keys = key
                    .into_iter()
                    .map(|mark| KeyChange::new(target.measure(), mark.written()))
                    .chain(staff.key_changes().iter().copied())
                    .collect();
                let dynamics = opening
                    .map(|mark| DynamicMark::new(target, mark.voice_scope(), mark.dynamic()))
                    .chain(dynamics.iter().copied())
                    .collect();
                self.replace_staff_markings(part, index, clefs, keys, dynamics);
            }
        }
        Ok(())
    }

    pub(super) fn set_measure_length(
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

    pub(super) fn delete_measure(&mut self, measure_id: MeasureId) -> Result<(), Rejection> {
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
        self.remove_links_for(&deleted_notes);
        self.timeline = candidate;
        self.measures = build_measures(&self.timeline);
        self.index = None;
        self.results.push(CommandResult::MeasureDeleted {
            measure: measure_id,
        });
        Ok(())
    }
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

fn invalid_structure(error: StructureError) -> Rejection {
    Rejection::InvalidStructure(Box::new(error))
}
