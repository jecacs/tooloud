//! Clefs, written keys, dynamics, written tempos and repeat markers.

use std::sync::Arc;

use super::{Draft, invalid_marking};
use crate::{
    Clef, ClefChange, CommandResult, Dependency, Dynamic, DynamicMark, InstrumentAssignment,
    KeyChange, KeySignature, MeasureId, MeasurePosition, PartId, Rejection, RepeatMarker, Staff,
    StaffId, StructureError, TempoMark, Timeline, VoiceNumber, WrittenTempo,
};

impl Draft<'_> {
    pub(super) fn set_clef(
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

    pub(super) fn remove_clef(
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

    pub(super) fn set_written_key(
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

    pub(super) fn remove_written_key(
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

    pub(super) fn set_dynamic(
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

    pub(super) fn remove_dynamic(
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

    pub(super) fn set_written_tempo(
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

    pub(super) fn remove_written_tempo(
        &mut self,
        position: MeasurePosition,
    ) -> Result<(), Rejection> {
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

    pub(super) fn set_repeat_markers(&mut self, marker: &RepeatMarker) -> Result<(), Rejection> {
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

    fn read_staff_context(&mut self, part: PartId, staff: StaffId) {
        self.read(Dependency::StaffMarkings(staff));
        self.read(Dependency::Instrument(part));
        self.read(Dependency::Grid);
        self.read(Dependency::Form);
    }
}
