//! Whole-candidate validation of a project.
//!
//! Validation runs once, when a project is built. It walks the score in a fixed
//! order, so the same candidate always yields the same first error and the same
//! diagnostics. A structural problem rejects the candidate. A playability or
//! mapping finding becomes a diagnostic of the accepted project.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::exact::Fraction;
use crate::identity::IdentityValue;
use crate::score::{TieEnd, TieShape, TieTone, is_fretted_event};
use crate::{
    DescribedContent, Diagnostic, Event, EventId, Fingering, FrettedArticulation,
    FrettedInstrument, FrettedNote, GraceEvent, GraceEventId, HarmonicError, HarmonicProjection,
    InstrumentAssignment, LocalOffset, Measure, MeasureId, MeasureKind, Media, Note, NoteContent,
    NoteId, OrdinaryLength, Part, PartId, PitchedInstrument, Project, Rational, Score,
    SpelledPitch, Staff, StaffId, StringNumber, StructureError, Tie, Timeline, Track, Voice,
    VoiceNumber, VoiceSlot,
};

/// What validation finds in a valid candidate.
pub(crate) struct Findings {
    /// Playability and mapping findings in a fixed order.
    pub(crate) diagnostics: Vec<Diagnostic>,
    /// The largest identity value of any entity in the project.
    pub(crate) largest_identity: u128,
}

/// Validates a score against its timeline and returns what it finds.
pub(crate) fn validate(
    timeline: &Timeline,
    score: Option<&Score>,
    media: &Media,
) -> Result<Findings, StructureError> {
    let mut validator = Validator::new(timeline);
    validator.timeline_diagnostics(timeline);
    if let Some(score) = score {
        if score.parts().len() > Score::MAX_PARTS {
            return Err(StructureError::TooManyParts);
        }
        if score.ties().len() > Score::MAX_TIES {
            return Err(StructureError::TooManyTies);
        }
        validator.expect_ties(score.ties());
        for part in score.parts() {
            validator.part(part)?;
        }
        validator.ties(timeline, score.ties())?;
    }
    validator.media(timeline, media)?;
    if let Some(score) = score {
        crate::transition::validate(score, timeline)?;
    }
    Ok(Findings {
        diagnostics: validator.diagnostics,
        largest_identity: validator.largest_identity,
    })
}

/// Returns whether an event that ends at `end` fits a measure.
///
/// The end is exclusive, so an event may end exactly at the bar line.
pub(crate) fn fits_measure(end: LocalOffset, measure_length: OrdinaryLength) -> bool {
    end.value() <= measure_length.value()
}

/// Returns whether an event at `onset` may follow an event of the same voice
/// and measure that ends at `previous_end`.
///
/// Events of one voice never overlap. They may touch, because an end is
/// exclusive.
pub(crate) fn follows(previous_end: LocalOffset, onset: LocalOffset) -> bool {
    onset >= previous_end
}

/// What the instrument of a part derives for one of its notes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct NoteFacts {
    pub(crate) content: DescribedContent,
    /// Playability or mapping findings in a fixed order: fretboard range first,
    /// then pitch-fingering conflict, or unmapped percussion sound. Empty for
    /// most notes, so it rarely allocates.
    pub(crate) diagnostics: Vec<Diagnostic>,
}

/// Derives the content and playability/mapping diagnostics of a note on an
/// instrument.
///
/// Validation and note descriptions both call this function, so they apply
/// the same rules.
pub(crate) fn note_facts(
    part: PartId,
    instrument: &InstrumentAssignment,
    note: &Note,
) -> Result<NoteFacts, StructureError> {
    match (instrument, note.content()) {
        (InstrumentAssignment::Fretted(fretted), NoteContent::Fretted(entry)) => {
            fretted_note_facts(fretted, note.id(), entry)
        }
        (InstrumentAssignment::Pitched(pitched), NoteContent::Pitched(entry)) => {
            pitched_note_facts(
                *pitched,
                note.id(),
                entry.sounding(),
                entry.written_override(),
            )
        }
        (InstrumentAssignment::Percussion(kit), NoteContent::Percussion(entry)) => {
            let sound = kit
                .sound(entry.sound())
                .ok_or(StructureError::UnknownPercussionSound {
                    note: note.id(),
                    sound: entry.sound(),
                })?;
            let mut diagnostics = Vec::new();
            if sound.midi().is_none() {
                diagnostics.push(Diagnostic::UnmappedPercussionSound {
                    note: note.id(),
                    sound: sound.id(),
                });
            }
            Ok(NoteFacts {
                content: DescribedContent::Percussion {
                    sound: sound.id(),
                    name: Arc::from(sound.name()),
                    midi: sound.midi(),
                },
                diagnostics,
            })
        }
        _ => Err(StructureError::NoteInstrumentMismatch {
            note: note.id(),
            part,
        }),
    }
}

fn fretted_note_facts(
    instrument: &FrettedInstrument,
    id: NoteId,
    note: FrettedNote,
) -> Result<NoteFacts, StructureError> {
    let marks = u8::from(note.let_ring())
        + u8::from(note.palm_mute())
        + u8::from(note.articulation().is_some())
        + u8::from(note.vibrato().is_some())
        + u8::from(note.bend().is_some());
    if marks > 1 {
        return Err(StructureError::ConflictingFrettedMarks(id));
    }
    let sounding = note.sounding();
    let fingering = note.fingering();
    let stopped = instrument.stopped_pitch_number(fingering).ok_or(
        StructureError::StringNotOnInstrument {
            note: id,
            string: fingering.string(),
            string_count: instrument.tuning().open_strings().len(),
        },
    )?;
    let fits_fretboard = instrument.fits_fretboard(fingering.fret());
    let matches_stop = stopped == u16::from(sounding.midi());
    if let Some(bend) = note.bend() {
        if fingering.fret().get() == 0 || !fits_fretboard || !matches_stop {
            return Err(StructureError::InvalidBendTarget(id));
        }
        if !bend.fits_midi(sounding.midi()) {
            return Err(StructureError::BendPitchOutOfRange(id));
        }
    }
    let harmonic = checked_harmonic(
        instrument,
        id,
        note.articulation(),
        sounding.midi(),
        fingering,
    )?;
    let written = derive_written_pitch(
        id,
        sounding,
        note.written_override(),
        instrument.written_pitch(sounding),
        instrument.written_pitch_number(sounding),
    )?;
    // Imported music without bends may exceed the fretboard or name a stop
    // that does not sound the stored pitch. Preserve it with diagnostics.
    let mut diagnostics = Vec::new();
    if !fits_fretboard {
        diagnostics.push(Diagnostic::FretOutOfRange { note: id });
    }
    if !matches_stop {
        diagnostics.push(Diagnostic::FingeringConflict { note: id });
    }
    Ok(NoteFacts {
        content: DescribedContent::Fretted {
            sounding,
            written,
            midi: sounding.midi(),
            fingering,
            capo: instrument.capo(),
            let_ring: note.let_ring(),
            palm_mute: note.palm_mute(),
            articulation: note.articulation(),
            harmonic,
            vibrato: note.vibrato(),
            bend: note.bend(),
        },
        diagnostics,
    })
}

pub(crate) fn checked_harmonic(
    instrument: &FrettedInstrument,
    note: NoteId,
    articulation: Option<FrettedArticulation>,
    base_midi: u8,
    fingering: Fingering,
) -> Result<Option<HarmonicProjection>, StructureError> {
    let Some(articulation) = articulation else {
        return Ok(None);
    };
    instrument
        .harmonic_projection(articulation, base_midi, fingering)
        .map_err(|error| match error {
            HarmonicError::InvalidStop | HarmonicError::InvalidTouch => {
                StructureError::InvalidArticulationTarget(note)
            }
            HarmonicError::PitchOutOfRange => StructureError::HarmonicPitchOutOfRange(note),
        })
}

fn pitched_note_facts(
    instrument: PitchedInstrument,
    id: NoteId,
    sounding: SpelledPitch,
    written_override: Option<SpelledPitch>,
) -> Result<NoteFacts, StructureError> {
    let written = derive_written_pitch(
        id,
        sounding,
        written_override,
        instrument.written_pitch(sounding),
        instrument.written_pitch_number(sounding),
    )?;
    Ok(NoteFacts {
        content: DescribedContent::Pitched {
            sounding,
            written,
            midi: sounding.midi(),
        },
        diagnostics: Vec::new(),
    })
}

/// Derives the written pitch, or checks the override that respells it.
///
/// This is the written pitch that notation shows. Edits compare a request
/// with it to tell a confirmation from a respelling.
pub(crate) fn written_pitch(
    part: PartId,
    instrument: &InstrumentAssignment,
    note: &Note,
) -> Result<SpelledPitch, StructureError> {
    match (instrument, note.content()) {
        (InstrumentAssignment::Fretted(fretted), NoteContent::Fretted(entry)) => {
            derive_written_pitch(
                note.id(),
                entry.sounding(),
                entry.written_override(),
                fretted.written_pitch(entry.sounding()),
                fretted.written_pitch_number(entry.sounding()),
            )
        }
        (InstrumentAssignment::Pitched(pitched), NoteContent::Pitched(entry)) => {
            derive_written_pitch(
                note.id(),
                entry.sounding(),
                entry.written_override(),
                pitched.written_pitch(entry.sounding()),
                pitched.written_pitch_number(entry.sounding()),
            )
        }
        _ => Err(StructureError::NoteInstrumentMismatch {
            note: note.id(),
            part,
        }),
    }
}

fn derive_written_pitch(
    note: NoteId,
    _sounding: SpelledPitch,
    written_override: Option<SpelledPitch>,
    derived: Option<SpelledPitch>,
    written_number: i32,
) -> Result<SpelledPitch, StructureError> {
    match written_override {
        None => derived.ok_or(StructureError::UnrepresentableWrittenPitch { note }),
        // An override may change the spelling, never the pitch itself.
        Some(written) if i32::from(written.midi()) == written_number => Ok(written),
        Some(written) => Err(StructureError::WrittenOverrideMismatch { note, written }),
    }
}

/// Information about an ordinary note needed to validate score ties.
struct TieNoteInfo {
    voice: VoiceSlot,
    measure_id: MeasureId,
    measure_length: OrdinaryLength,
    onset: LocalOffset,
    end: LocalOffset,
    tone: TieTone,
}

impl TieNoteInfo {
    /// Where the note sits for the shared tie rule.
    fn end(&self) -> TieEnd {
        TieEnd {
            measure: self.measure_id,
            measure_length: self.measure_length,
            onset: self.onset,
            end: self.end,
        }
    }
}

/// The state of one validation pass: identities seen and diagnostics found.
struct Validator<'a> {
    /// Each measure with its index in the grid. Built once per pass, so a
    /// lookup does not scan the timeline for every event.
    measures: HashMap<MeasureId, (usize, &'a Measure)>,
    parts: HashSet<PartId>,
    staves: HashSet<StaffId>,
    events: HashSet<EventId>,
    grace_events: HashSet<GraceEventId>,
    notes: HashSet<NoteId>,
    /// The notes that a tie names, with what the tie is checked against once
    /// the walk finds the note among the ordinary ones. Most notes have no
    /// tie, so nothing is kept for them.
    tied: HashMap<NoteId, Option<TieNoteInfo>>,
    diagnostics: Vec<Diagnostic>,
    largest_identity: u128,
    /// The strings that the fretted notes of the current part use.
    strings: Vec<StringUse>,
    /// The string conflicts found so far in the whole project.
    string_conflicts: usize,
}

/// When one note sounds on one string of its fretted instrument.
struct StringUse {
    measure: usize,
    string: StringNumber,
    onset: LocalOffset,
    end: LocalOffset,
    note: NoteId,
}

impl<'a> Validator<'a> {
    /// Checks the sources and clips: unique identities, a clip plays a source
    /// the project holds and stays within its frames, and a link names an
    /// occurrence the form still starts where the link says.
    fn media(&mut self, timeline: &Timeline, media: &Media) -> Result<(), StructureError> {
        let mut sources = HashMap::with_capacity(media.sources().len());
        for source in media.sources() {
            if sources.insert(source.id(), source.frames()).is_some() {
                return Err(StructureError::DuplicateSource(source.id()));
            }
            self.saw(source.id());
        }
        let mut tracks = HashSet::new();
        let mut clips = HashSet::new();
        for track in media.tracks() {
            if !tracks.insert(track.id()) {
                return Err(StructureError::DuplicateTrack(track.id()));
            }
            self.saw(track.id());
            if track.clips().len() > Track::MAX_CLIPS {
                return Err(StructureError::TooManyClips(track.id()));
            }
            for clip in track.clips() {
                if !clips.insert(clip.id()) {
                    return Err(StructureError::DuplicateClip(clip.id()));
                }
                self.saw(clip.id());
                let &frames = sources
                    .get(&clip.source())
                    .ok_or(StructureError::MissingSource {
                        clip: clip.id(),
                        source: clip.source(),
                    })?;
                if !clip.range().fits(frames) {
                    return Err(StructureError::RangeBeyondSource {
                        clip: clip.id(),
                        end: clip.range().end(),
                        frames,
                    });
                }
                if let Some(link) = clip.link()
                    && !link.holds(timeline)
                {
                    return Err(StructureError::StaleOccurrenceLink {
                        clip: clip.id(),
                        occurrence: link.occurrence(),
                    });
                }
            }
        }
        Ok(())
    }

    fn new(timeline: &'a Timeline) -> Self {
        let measures = timeline
            .measures()
            .iter()
            .enumerate()
            .map(|(index, measure)| (measure.id(), (index, measure)))
            .collect();
        let largest_identity = timeline
            .measures()
            .iter()
            .map(|measure| measure.id().value().get())
            .max()
            .unwrap_or(0);
        Self {
            measures,
            parts: HashSet::new(),
            staves: HashSet::new(),
            events: HashSet::new(),
            grace_events: HashSet::new(),
            notes: HashSet::new(),
            tied: HashMap::new(),
            diagnostics: Vec::new(),
            largest_identity,
            strings: Vec::new(),
            string_conflicts: 0,
        }
    }

    /// Emits diagnostics for metered regular measures whose `actual_length`
    /// disagrees with their nominal time signature.
    fn timeline_diagnostics(&mut self, timeline: &Timeline) {
        for measure in timeline.measures() {
            if let Some(ts) = measure.time_signature()
                && measure.kind() == MeasureKind::Regular
                && measure.actual_length() != ts.nominal_length()
            {
                self.diagnostics.push(Diagnostic::IncompleteMeasure {
                    measure: measure.id(),
                    actual: measure.actual_length(),
                    nominal: ts.nominal_length(),
                });
            }
        }
    }

    /// Records an identity value, so new identities are issued after it.
    fn saw(&mut self, identity: impl IdentityValue) {
        self.largest_identity = self.largest_identity.max(identity.value().get());
    }

    fn part(&mut self, part: &Part) -> Result<(), StructureError> {
        if !self.parts.insert(part.id()) {
            return Err(StructureError::DuplicatePart(part.id()));
        }
        self.saw(part.id());
        if part.staves().len() > Part::MAX_STAVES {
            return Err(StructureError::TooManyStaves(part.id()));
        }
        if let Some(kit) = part.instrument().kit() {
            for sound in kit.sounds() {
                self.saw(sound.id());
            }
        }
        for staff in part.staves() {
            self.staff(part.id(), part.instrument(), staff)?;
        }
        let strings = std::mem::take(&mut self.strings);
        let conflicts = string_conflicts(strings, part.id(), &mut self.string_conflicts)?;
        self.diagnostics.extend(conflicts);
        Ok(())
    }

    fn staff(
        &mut self,
        part: PartId,
        instrument: &InstrumentAssignment,
        staff: &Staff,
    ) -> Result<(), StructureError> {
        if !self.staves.insert(staff.id()) {
            return Err(StructureError::DuplicateStaff(staff.id()));
        }
        self.saw(staff.id());
        if staff.voices().len() > Staff::MAX_VOICES {
            return Err(StructureError::TooManyVoices(staff.id()));
        }
        if staff.clefs().len() > Staff::MAX_CLEFS {
            return Err(StructureError::TooManyClefs(staff.id()));
        }
        if staff.key_changes().len() > Staff::MAX_KEY_CHANGES {
            return Err(StructureError::TooManyKeyChanges(staff.id()));
        }
        if staff.dynamics().len() > Staff::MAX_DYNAMICS {
            return Err(StructureError::TooManyDynamics(staff.id()));
        }
        let mut numbers = HashSet::new();
        for voice in staff.voices() {
            let slot = VoiceSlot::new(staff.id(), voice.number());
            if !numbers.insert(voice.number()) {
                return Err(StructureError::DuplicateVoice(slot));
            }
            self.voice(part, instrument, slot, voice)?;
        }
        self.staff_markings(part, instrument, staff, &numbers)?;
        Ok(())
    }

    fn staff_markings(
        &self,
        part: PartId,
        instrument: &InstrumentAssignment,
        staff: &Staff,
        voices: &HashSet<VoiceNumber>,
    ) -> Result<(), StructureError> {
        let is_percussion = matches!(instrument, InstrumentAssignment::Percussion(_));

        // Clefs: ordered, unique per position, compatible with pitched vs percussion.
        let mut prev_clef: Option<(usize, LocalOffset)> = None;
        for change in staff.clefs() {
            if change.clef().is_percussion() != is_percussion {
                return Err(StructureError::ClefOnWrongInstrument {
                    part,
                    staff: staff.id(),
                    clef: change.clef(),
                });
            }
            let &(index, measure) = self.measures.get(&change.position().measure()).ok_or(
                StructureError::UnknownMarkingMeasure(change.position().measure()),
            )?;
            if change.position().offset().value() >= measure.actual_length().value() {
                return Err(StructureError::MarkingOutOfMeasure {
                    position: change.position(),
                    measure_length: measure.actual_length(),
                });
            }
            let key = (index, change.position().offset());
            if let Some(prev) = prev_clef {
                match key.cmp(&prev) {
                    Ordering::Equal => {
                        return Err(StructureError::DuplicateClefChange {
                            staff: staff.id(),
                            position: change.position(),
                        });
                    }
                    Ordering::Less => {
                        return Err(StructureError::ClefOutOfOrder {
                            staff: staff.id(),
                            position: change.position(),
                        });
                    }
                    Ordering::Greater => {}
                }
            }
            prev_clef = Some(key);
        }

        // Key changes: disallowed on percussion, ordered, unique per measure,
        // representable concert key.
        let mut prev_key: Option<usize> = None;
        for change in staff.key_changes() {
            let Some(transposition) = instrument.transposition() else {
                return Err(StructureError::KeySignatureOnPercussion {
                    part,
                    staff: staff.id(),
                });
            };
            let &(index, _) = self
                .measures
                .get(&change.measure())
                .ok_or(StructureError::UnknownMarkingMeasure(change.measure()))?;
            if transposition.concert_key(change.written()).is_none() {
                return Err(StructureError::UnrepresentableConcertKey {
                    part,
                    staff: staff.id(),
                    measure: change.measure(),
                    written: change.written(),
                });
            }
            if let Some(prev) = prev_key {
                match index.cmp(&prev) {
                    Ordering::Equal => {
                        return Err(StructureError::DuplicateKeyChange {
                            staff: staff.id(),
                            measure: change.measure(),
                        });
                    }
                    Ordering::Less => {
                        return Err(StructureError::KeyChangeOutOfOrder {
                            staff: staff.id(),
                            measure: change.measure(),
                        });
                    }
                    Ordering::Greater => {}
                }
            }
            prev_key = Some(index);
        }

        // Dynamics: ordered by (measure, offset, voice), unique per (position, voice),
        // valid voice scope and measure bounds.
        let mut prev_dyn: Option<(usize, LocalOffset, u8)> = None;
        for mark in staff.dynamics() {
            if let Some(v) = mark.voice_scope()
                && !voices.contains(&v)
            {
                return Err(StructureError::UnknownDynamicVoice {
                    staff: staff.id(),
                    voice: v,
                });
            }
            let &(index, measure) = self.measures.get(&mark.position().measure()).ok_or(
                StructureError::UnknownMarkingMeasure(mark.position().measure()),
            )?;
            if mark.position().offset().value() >= measure.actual_length().value() {
                return Err(StructureError::MarkingOutOfMeasure {
                    position: mark.position(),
                    measure_length: measure.actual_length(),
                });
            }
            let scope_key = mark.voice_scope().map_or(0, VoiceNumber::get);
            let key = (index, mark.position().offset(), scope_key);
            if let Some(prev) = prev_dyn {
                match key.cmp(&prev) {
                    Ordering::Equal => {
                        return Err(StructureError::DuplicateDynamic {
                            staff: staff.id(),
                            position: mark.position(),
                            voice: mark.voice_scope(),
                        });
                    }
                    Ordering::Less => {
                        return Err(StructureError::DynamicOutOfOrder {
                            staff: staff.id(),
                            position: mark.position(),
                        });
                    }
                    Ordering::Greater => {}
                }
            }
            prev_dyn = Some(key);
        }
        Ok(())
    }

    fn voice(
        &mut self,
        part: PartId,
        instrument: &InstrumentAssignment,
        slot: VoiceSlot,
        voice: &Voice,
    ) -> Result<(), StructureError> {
        if voice.events().len() > Voice::MAX_EVENTS {
            return Err(StructureError::TooManyEvents(voice.number()));
        }
        if voice.grace_events().len() > Voice::MAX_GRACE_EVENTS {
            return Err(StructureError::TooManyGraceEvents(voice.number()));
        }
        let mut previous: Option<(usize, &Event)> = None;
        let mut current_measure: Option<VoiceMeasureFill> = None;
        for event in voice.events() {
            let (index, measure) = self.event(part, instrument, slot, event)?;
            if let Some((previous_index, previous_event)) = previous {
                // A later measure always follows the previous event, because
                // every event fits within its own measure.
                let follows = match index.cmp(&previous_index) {
                    Ordering::Greater => true,
                    Ordering::Equal => follows(previous_event.end(), event.position().offset()),
                    Ordering::Less => false,
                };
                if !follows {
                    return Err(StructureError::EventOutOfSequence {
                        voice: slot,
                        previous: previous_event.id(),
                        event: event.id(),
                    });
                }
            }
            match &mut current_measure {
                Some(state) if state.measure == measure.id() => {
                    if event.position().offset() > state.last_end {
                        state.has_gap = true;
                    }
                    state.last_end = event.end();
                    state.filled.add(event.length().value());
                }
                slot_state => {
                    if let Some(prev) = slot_state.take() {
                        prev.finish(slot, &mut self.diagnostics);
                    }
                    *slot_state = Some(VoiceMeasureFill::start(measure, event));
                }
            }
            previous = Some((index, event));
        }
        if let Some(last) = current_measure {
            last.finish(slot, &mut self.diagnostics);
        }

        // Validate grace events separately from ordinary duration/overlap rules.
        let mut prev_grace: Option<((usize, LocalOffset, u16), GraceEventId)> = None;
        for grace in voice.grace_events() {
            let index = self.grace_event(part, instrument, grace)?;
            let key = (index, grace.position().offset(), grace.sequence());
            if let Some((prev_key, prev_id)) = prev_grace {
                match key.cmp(&prev_key) {
                    Ordering::Equal => {
                        return Err(StructureError::DuplicateGracePosition {
                            voice: slot,
                            position: grace.position(),
                            sequence: grace.sequence(),
                        });
                    }
                    Ordering::Less => {
                        return Err(StructureError::GraceOutOfSequence {
                            voice: slot,
                            previous: prev_id,
                            grace: grace.id(),
                        });
                    }
                    Ordering::Greater => {}
                }
            }
            prev_grace = Some((key, grace.id()));
        }
        Ok(())
    }

    /// Checks one ordinary event and its notes. Returns the grid index and
    /// measure reference.
    fn event(
        &mut self,
        part: PartId,
        instrument: &InstrumentAssignment,
        slot: VoiceSlot,
        event: &Event,
    ) -> Result<(usize, &'a Measure), StructureError> {
        if !self.events.insert(event.id()) {
            return Err(StructureError::DuplicateEvent(event.id()));
        }
        self.saw(event.id());
        let measure_id = event.position().measure();
        let &(index, measure) =
            self.measures
                .get(&measure_id)
                .ok_or(StructureError::MissingMeasure {
                    event: event.id(),
                    measure: measure_id,
                })?;
        if !fits_measure(event.end(), measure.actual_length()) {
            return Err(StructureError::MeasureOverflow {
                event: event.id(),
                position: event.position(),
                end: event.end(),
                measure_length: measure.actual_length(),
            });
        }
        if !event.has_valid_tremolo_bar_vibrato()
            || (event.tremolo_bar_vibrato().is_some() && instrument.fretted().is_none())
        {
            return Err(StructureError::InvalidTremoloBarVibrato(event.id()));
        }
        if (event.pick_stroke().is_some() || event.beat_text().is_some())
            && !is_fretted_event(instrument, event.notes().iter().map(Note::content))
        {
            return Err(if event.pick_stroke().is_some() {
                StructureError::InvalidPickStroke(event.id())
            } else {
                StructureError::InvalidBeatText(event.id())
            });
        }
        for note in event.notes() {
            if !self.notes.insert(note.id()) {
                return Err(StructureError::DuplicateNote(note.id()));
            }
            self.saw(note.id());
            let facts = note_facts(part, instrument, note)?;
            if !note.has_enough_time_for_tremolo_picking(event.length()) {
                return Err(StructureError::TremoloPickingTooShort(note.id()));
            }
            self.diagnostics.extend(facts.diagnostics);
            if let Some(tied) = self.tied.get_mut(&note.id()) {
                *tied = Some(TieNoteInfo {
                    voice: slot,
                    measure_id,
                    measure_length: measure.actual_length(),
                    onset: event.position().offset(),
                    end: event.end(),
                    tone: event.tie_tone(note),
                });
            }
            if let Some(fingering) = note.fingering() {
                self.strings.push(StringUse {
                    measure: index,
                    string: fingering.string(),
                    onset: event.position().offset(),
                    end: event.end(),
                    note: note.id(),
                });
            }
        }
        Ok((index, measure))
    }

    /// Checks one grace event and its notes. Grace notes do not occupy
    /// metrical time or generate string conflicts with ordinary notes or with
    /// other grace events, which sound one after another. The tones of one
    /// grace chord sound together, so two of them on one string conflict, as
    /// in an ordinary chord.
    fn grace_event(
        &mut self,
        part: PartId,
        instrument: &InstrumentAssignment,
        grace: &GraceEvent,
    ) -> Result<usize, StructureError> {
        if !self.grace_events.insert(grace.id()) {
            return Err(StructureError::DuplicateGraceEvent(grace.id()));
        }
        self.saw(grace.id());
        let measure_id = grace.position().measure();
        let &(index, measure) =
            self.measures
                .get(&measure_id)
                .ok_or(StructureError::MissingGraceMeasure {
                    grace: grace.id(),
                    measure: measure_id,
                })?;
        if grace.position().offset().value() > measure.actual_length().value() {
            return Err(StructureError::GraceOutOfMeasure {
                grace: grace.id(),
                position: grace.position(),
                measure_length: measure.actual_length(),
            });
        }
        for note in grace.notes() {
            if !self.notes.insert(note.id()) {
                return Err(StructureError::DuplicateNote(note.id()));
            }
            self.saw(note.id());
            if let NoteContent::Fretted(fretted) = note.content() {
                if fretted.let_ring() {
                    return Err(StructureError::LetRingOnGrace(note.id()));
                }
                if fretted.palm_mute() {
                    return Err(StructureError::PalmMuteOnGrace(note.id()));
                }
                if fretted.articulation().is_some() {
                    return Err(StructureError::ArticulationOnGrace(note.id()));
                }
                if fretted.vibrato().is_some() {
                    return Err(StructureError::VibratoOnGrace(note.id()));
                }
                if fretted.bend().is_some() {
                    return Err(StructureError::BendOnGrace(note.id()));
                }
            }
            let facts = note_facts(part, instrument, note)?;
            self.diagnostics.extend(facts.diagnostics);
        }
        self.grace_chord_conflicts(part, grace)?;
        Ok(index)
    }

    /// Reports the tones of one grace chord that share a string, each later
    /// tone against every earlier one, within the project's budget of string
    /// conflicts.
    fn grace_chord_conflicts(
        &mut self,
        part: PartId,
        grace: &GraceEvent,
    ) -> Result<(), StructureError> {
        let tones: Vec<(NoteId, StringNumber)> = grace
            .notes()
            .iter()
            .filter_map(|note| Some((note.id(), note.fingering()?.string())))
            .collect();
        for (index, &(note, string)) in tones.iter().enumerate() {
            let earlier = tones[..index]
                .iter()
                .filter(|&&(_, other)| other == string)
                .map(|&(other, _)| other);
            for other in earlier {
                self.string_conflicts += 1;
                if self.string_conflicts > Project::MAX_STRING_CONFLICTS {
                    return Err(StructureError::TooManyStringConflicts {
                        part,
                        limit: Project::MAX_STRING_CONFLICTS,
                    });
                }
                self.diagnostics
                    .push(Diagnostic::StringConflict { note, other });
            }
        }
        Ok(())
    }

    /// Lists the notes that ties name, for the walk to fill in.
    fn expect_ties(&mut self, ties: &[Tie]) {
        self.tied.reserve(ties.len());
        for tie in ties {
            self.tied.insert(tie.from(), None);
            self.tied.insert(tie.to(), None);
        }
    }

    /// Validates every tie against the ordinary notes and the timeline form.
    fn ties(&self, timeline: &Timeline, ties: &[Tie]) -> Result<(), StructureError> {
        if ties.is_empty() {
            return Ok(());
        }
        let ordinary = |note: NoteId| {
            let found = self.tied.get(&note).and_then(Option::as_ref);
            found.ok_or(StructureError::UnknownTieNote(note))
        };
        let adjacent_pairs = timeline.adjacent_form_pairs();
        let mut seen_exact: HashSet<(NoteId, NoteId)> = HashSet::with_capacity(ties.len());
        let mut out_intra: HashSet<NoteId> = HashSet::new();
        let mut in_intra: HashSet<NoteId> = HashSet::new();
        let mut out_cross: HashSet<(NoteId, MeasureId)> = HashSet::new();
        let mut in_cross: HashSet<(MeasureId, NoteId)> = HashSet::new();

        for &tie in ties {
            let (from, to) = (tie.from(), tie.to());
            if from == to {
                return Err(StructureError::SelfTie(from));
            }
            let from_info = ordinary(from)?;
            let to_info = ordinary(to)?;
            if from_info.voice != to_info.voice {
                return Err(StructureError::CrossVoiceTie { from, to });
            }
            tie.check_tones(from_info.tone, to_info.tone)?;
            if !seen_exact.insert((from, to)) {
                return Err(StructureError::DuplicateTie { from, to });
            }

            match TieShape::of(from_info.end(), to_info.end(), |first, second| {
                adjacent_pairs.contains_key(&(first, second))
            }) {
                Some(TieShape::Within) => {
                    if !out_intra.insert(from) || !in_intra.insert(to) {
                        return Err(StructureError::AmbiguousTie { from, to });
                    }
                }
                Some(TieShape::Across) => {
                    if !out_cross.insert((from, to_info.measure_id))
                        || !in_cross.insert((from_info.measure_id, to))
                    {
                        return Err(StructureError::AmbiguousTie { from, to });
                    }
                }
                None => return Err(StructureError::InvalidTieAdjacency { from, to }),
            }
        }
        Ok(())
    }
}

/// Finds the notes of one fretted instrument that sound on the same string at
/// once.
///
/// Every event fits its own measure, so only notes of one measure can
/// overlap. Sorting by measure, string and onset brings the notes of each
/// string together in time order. A note then conflicts with every earlier
/// note on its string that still sounds. The sort is stable, so notes that
/// start together keep score order and the findings are deterministic.
///
/// The project's count of pairs, `found`, is checked against
/// [`Project::MAX_STRING_CONFLICTS`] before each note adds its pairs. Every
/// note scanned while it still sounds adds one pair, so the work after the
/// sort stays within the number of notes plus the limit, and a part past the
/// limit fails with [`StructureError::TooManyStringConflicts`] instead of an
/// incomplete list.
fn string_conflicts(
    mut strings: Vec<StringUse>,
    part: PartId,
    found: &mut usize,
) -> Result<Vec<Diagnostic>, StructureError> {
    strings.sort_by_key(|used| (used.measure, used.string.get(), used.onset));
    let mut conflicts = Vec::new();
    let mut sounding: Vec<&StringUse> = Vec::new();
    for current in &strings {
        sounding.retain(|earlier| {
            earlier.measure == current.measure
                && earlier.string == current.string
                && !follows(earlier.end, current.onset)
        });
        *found += sounding.len();
        if *found > Project::MAX_STRING_CONFLICTS {
            return Err(StructureError::TooManyStringConflicts {
                part,
                limit: Project::MAX_STRING_CONFLICTS,
            });
        }
        conflicts.extend(sounding.iter().map(|earlier| Diagnostic::StringConflict {
            note: current.note,
            other: earlier.note,
        }));
        sounding.push(current);
    }
    Ok(conflicts)
}

/// Accumulates the exact occupied duration of one voice within one measure.
///
/// Uses a fast 64-bit [`Rational`] accumulator and falls back to exact
/// multi-precision [`Fraction`] only if an intermediate sum exceeds `Rational`.
enum FilledSum {
    Rational(Rational),
    Exact(Option<Fraction>),
}

impl FilledSum {
    fn new(first: Rational) -> Self {
        Self::Rational(first)
    }

    fn add(&mut self, length: Rational) {
        match self {
            Self::Rational(sum) => {
                if let Some(next) = sum.checked_add(length) {
                    *sum = next;
                } else {
                    let exact =
                        Fraction::from_rational(*sum).checked_add(&Fraction::from_rational(length));
                    *self = Self::Exact(exact);
                }
            }
            Self::Exact(exact) => {
                if let Some(acc) = exact.take() {
                    *exact = acc.checked_add(&Fraction::from_rational(length));
                }
            }
        }
    }

    fn into_rational(self) -> Option<Rational> {
        match self {
            Self::Rational(sum) => Some(sum),
            Self::Exact(exact) => exact.and_then(|fraction| fraction.to_rational()),
        }
    }
}

/// Per-measure fill state for one voice during validation.
struct VoiceMeasureFill {
    measure: MeasureId,
    expected: OrdinaryLength,
    metered: bool,
    has_gap: bool,
    last_end: LocalOffset,
    filled: FilledSum,
}

impl VoiceMeasureFill {
    fn start(measure: &Measure, first: &Event) -> Self {
        Self {
            measure: measure.id(),
            expected: measure.actual_length(),
            metered: measure.time_signature().is_some(),
            has_gap: first.position().offset() != LocalOffset::ZERO,
            last_end: first.end(),
            filled: FilledSum::new(first.length().value()),
        }
    }

    fn finish(self, voice: VoiceSlot, diagnostics: &mut Vec<Diagnostic>) {
        if self.metered && (self.has_gap || self.last_end.value() < self.expected.value()) {
            diagnostics.push(Diagnostic::IncompleteVoice {
                voice,
                measure: self.measure,
                filled: self.filled.into_rational(),
                expected: self.expected,
            });
        }
    }
}
