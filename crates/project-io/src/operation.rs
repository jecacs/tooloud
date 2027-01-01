//! Typed local requests and stable durable results.

use std::{
    collections::{HashMap, HashSet},
    fmt,
};

use crate::{
    Error,
    codec::{
        ArticulationRecord, BeatTextRecord, BendRecord, ClefRecord, Digest, Fraction,
        FrettedRecord, Hex, Level, List, NoteContentRecord, PickStrokeRecord, Pitch, Position,
        RepeatSectionRecord, Rhythm, SectionLabelRecord, SongMetadataRecord, Stop,
        TransitionKindRecord, VibratoRecord, digest, encode, read_present,
    },
    retune::part_notes,
};
use librecompose_project_core::*;
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, MapAccess, SeqAccess, Visitor},
};

pub(crate) const MAX_OPERATION_BYTES: usize = 128 * 1024;
const MAX_BATCH: usize = 256;
const MAX_GUITAR_PARTS: usize = 8;
const MAX_RETUNE_CHOICES: usize = 256;
const MAX_ELECTRIC_STRINGS: usize = 9;
const ELECTRIC_RETUNE_FRETS: u8 = 24;
const MAX_OPEN_MIDI: u8 = 127 - ELECTRIC_RETUNE_FRETS - 12;
const MAX_PLACED_TONES: usize = 16;
const MAX_ASSIGNED: usize = 1_024;
// Each assignment contributes at most 100 JSON bytes including its separator
// (two fixed-width IDs and the variant); the remaining fields fit in 128 bytes.
const _: () = assert!(128 + MAX_ASSIGNED * 100 <= MAX_OPERATION_BYTES);

/// Persistent directory lineage, separate from the musical project identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LineageId(pub(crate) [u8; 16]);

/// Names one project in a persistent lineage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scope {
    /// The musical project.
    pub project: ProjectId,
    /// The local persistent lineage.
    pub lineage: LineageId,
}

/// Immutable version identity, qualified by its lineage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VersionId {
    pub(crate) lineage: LineageId,
    pub(crate) generation: i64,
}

/// One permitted command in a durable edit batch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Edit {
    /// Replaces the title, artist and music credit, including an explicit clear.
    SetSongMetadata { metadata: SongMetadata },
    /// Sets or clears the rehearsal label of an existing written measure.
    SetSection {
        measure: MeasureId,
        label: Option<SectionLabel>,
    },
    /// Moves a note to the chosen stop and spells it in the concert key.
    ChangeFret {
        note: NoteId,
        fingering: Fingering,
        key: KeySignature,
    },
    /// Sets or clears Let ring on an ordinary fretted note.
    SetLetRing { note: NoteId, enabled: bool },
    /// Sets or clears Palm mute on an ordinary fretted tone.
    SetPalmMute { note: NoteId, enabled: bool },
    /// Sets or clears the named articulation on an ordinary fretted tone.
    SetArticulation {
        note: NoteId,
        articulation: FrettedArticulation,
        enabled: bool,
    },
    /// Sets, replaces or clears written vibrato on an ordinary fretted tone.
    SetVibrato {
        note: NoteId,
        vibrato: Option<FrettedVibrato>,
    },
    /// Sets, replaces or clears the checked bend curve on a stopped fretted tone.
    SetBend {
        note: NoteId,
        bend: Option<FrettedBend>,
    },
    /// Sets, replaces or clears written tremolo-bar vibrato on an ordinary fretted attack.
    SetTremoloBarVibrato {
        event: EventId,
        vibrato: Option<FrettedVibrato>,
    },
    /// Inserts one pitched or fretted note.
    InsertNote {
        voice: VoiceSlot,
        at: MeasurePosition,
        value: WrittenValue,
        input: NoteInput,
    },
    /// Inserts one written rest.
    InsertRest {
        voice: VoiceSlot,
        at: MeasurePosition,
        value: WrittenValue,
    },
    /// Adds a new tone to an existing event.
    AddChordTone { event: EventId, input: NoteInput },
    /// Changes a note's written spelling, optionally selecting a string.
    ChangeWrittenPitch {
        note: NoteId,
        written: SpelledPitch,
        string: Option<StringNumber>,
    },
    /// Changes the written value of an existing event.
    ChangeDuration { event: EventId, value: WrittenValue },
    /// Deletes a note by its stable identity.
    DeleteNote { note: NoteId },
    /// Deletes an existing event.
    DeleteEvent { event: EventId },
    /// Inserts one regular measure of exactly the meter's length into the form.
    InsertMeasure {
        before: Option<MeasureId>,
        meter: TimeSignature,
    },
    /// Inserts a regular first measure, inheriting the existing opening markings.
    InsertOpeningMeasure {
        before: MeasureId,
        meter: TimeSignature,
    },
    /// Sets an existing regular measure to the nominal length of 2/4, 3/4,
    /// 4/4, 6/8, 9/8 or 12/8.
    SetMeter {
        measure: MeasureId,
        meter: TimeSignature,
    },
    /// Creates, replaces or clears one complete repeat section in a local edit.
    SetRepeatSection {
        /// Original start of the group to replace or clear.
        replace: Option<MeasureId>,
        /// New whole section, or `None` to clear the named group.
        section: Option<RepeatSection>,
    },
    /// Deletes an existing measure.
    DeleteMeasure { measure: MeasureId },
    /// Appends a supported guitar with one staff and initial voice 1.
    AddPart { instrument: FrettedInstrument },
    /// Removes an existing part, including its music, while keeping at least one part.
    DeletePart { part: PartId },
    /// Moves a part before an existing anchor or to the end of the score.
    MovePart {
        part: PartId,
        before: Option<PartId>,
    },
    /// Creates an empty voice numbered 2 through 4 on an existing staff.
    AddVoice { staff: StaffId, voice: VoiceNumber },
    /// Places a rest or chord of literal notes in an existing or earlier inserted measure.
    PlaceEvent {
        voice: VoiceSlot,
        measure: MeasureRef,
        offset: LocalOffset,
        value: WrittenValue,
        notes: Vec<NoteContent>,
        tremolo_bar_vibrato: Option<FrettedVibrato>,
        pick_stroke: Option<PickStroke>,
        beat_text: Option<BeatText>,
    },
    /// Connects compatible ordinary notes, including tones created earlier in this batch.
    AddTie { from: NoteRef, to: NoteRef },
    /// Removes an existing connection between notes of the project before this batch.
    RemoveTie { from: NoteId, to: NoteId },
    /// Sets or clears a written transition between compatible fretted notes.
    SetTransition {
        /// The first tone, which may have been created earlier in the batch.
        from: NoteRef,
        /// The following tone, which may have been created earlier in the batch.
        to: NoteRef,
        /// The written technique, or `None` to clear the pair.
        kind: Option<TransitionKind>,
    },
    /// Sets the clef at a position in an existing measure.
    SetClef {
        staff: StaffId,
        position: MeasurePosition,
        clef: Clef,
    },
    /// Removes the exact clef change at a staff position.
    RemoveClef {
        staff: StaffId,
        position: MeasurePosition,
    },
    /// Sets a staff's written key signature in an existing measure.
    SetWrittenKey {
        staff: StaffId,
        measure: MeasureId,
        key: KeySignature,
    },
    /// Removes the exact written key change at a staff and measure.
    RemoveWrittenKey { staff: StaffId, measure: MeasureId },
    /// Sets a staff-wide or voice-scoped dynamic in an existing measure.
    SetDynamic {
        staff: StaffId,
        position: MeasurePosition,
        voice: Option<VoiceNumber>,
        dynamic: Dynamic,
    },
    /// Removes the dynamic at the given position and staff or voice scope.
    RemoveDynamic {
        staff: StaffId,
        position: MeasurePosition,
        voice: Option<VoiceNumber>,
    },
}

impl From<Edit> for Command {
    fn from(edit: Edit) -> Self {
        match edit {
            Edit::SetSongMetadata { metadata } => Self::SetSongMetadata { metadata },
            Edit::SetSection { measure, label } => Self::SetSection { measure, label },
            Edit::ChangeFret {
                note,
                fingering,
                key,
            } => Self::ChangeFret {
                note,
                fingering,
                key,
            },
            Edit::SetLetRing { note, enabled } => Self::SetLetRing { note, enabled },
            Edit::SetPalmMute { note, enabled } => Self::SetPalmMute { note, enabled },
            Edit::SetArticulation {
                note,
                articulation,
                enabled,
            } => Self::SetArticulation {
                note,
                articulation,
                enabled,
            },
            Edit::SetVibrato { note, vibrato } => Self::SetVibrato { note, vibrato },
            Edit::SetBend { note, bend } => Self::SetBend { note, bend },
            Edit::SetTremoloBarVibrato { event, vibrato } => {
                Self::SetTremoloBarVibrato { event, vibrato }
            }
            Edit::InsertNote {
                voice,
                at,
                value,
                input,
            } => Self::InsertNote {
                voice,
                position: at,
                value,
                input,
            },
            Edit::InsertRest { voice, at, value } => Self::InsertRest {
                voice,
                position: at,
                value,
            },
            Edit::AddChordTone { event, input } => Self::AddChordTone {
                event: EventRef::Existing(event),
                input,
            },
            Edit::ChangeWrittenPitch {
                note,
                written,
                string,
            } => Self::ChangeWrittenPitch {
                note,
                written,
                string,
            },
            Edit::ChangeDuration { event, value } => Self::ChangeDuration {
                event: EventRef::Existing(event),
                value,
            },
            Edit::DeleteNote { note } => Self::DeleteNote { note },
            Edit::DeleteEvent { event } => Self::DeleteEvent {
                event: EventRef::Existing(event),
            },
            Edit::InsertMeasure { before, meter } => Self::InsertMeasure {
                before,
                length: meter.nominal_length(),
                time_signature: Some(meter),
                kind: MeasureKind::Regular,
                form: MeasureFormPlacement::InForm,
            },
            Edit::InsertOpeningMeasure { before, meter } => Self::InsertMeasure {
                before: Some(before),
                length: meter.nominal_length(),
                time_signature: Some(meter),
                kind: MeasureKind::Regular,
                form: MeasureFormPlacement::InFormWithOpeningContext,
            },
            Edit::SetMeter { measure, meter } => Self::SetMeasureLength {
                measure,
                length: meter.nominal_length(),
                time_signature: Some(meter),
                kind: MeasureKind::Regular,
            },
            Edit::SetRepeatSection { replace, section } => {
                Self::SetRepeatSection { replace, section }
            }
            Edit::DeleteMeasure { measure } => Self::DeleteMeasure { measure },
            Edit::AddPart { instrument } => Self::AddPart {
                instrument: InstrumentAssignment::Fretted(instrument),
                staves: 1,
                voices_per_staff: 1,
            },
            Edit::DeletePart { part } => Self::DeletePart { part },
            Edit::MovePart { part, before } => Self::MovePart { part, before },
            Edit::AddVoice { staff, voice } => Self::AddVoice { staff, voice },
            Edit::PlaceEvent {
                voice,
                measure,
                offset,
                value,
                notes,
                tremolo_bar_vibrato,
                pick_stroke,
                beat_text,
            } => Self::PlaceEvent {
                voice,
                measure,
                offset,
                value,
                notes,
                tremolo_bar_vibrato,
                pick_stroke,
                beat_text,
            },
            Edit::AddTie { from, to } => Self::AddTie { from, to },
            Edit::RemoveTie { from, to } => Self::RemoveTie { from, to },
            Edit::SetTransition { from, to, kind } => Self::SetTransition { from, to, kind },
            Edit::SetClef {
                staff,
                position,
                clef,
            } => Self::SetClef {
                staff,
                position,
                clef,
            },
            Edit::RemoveClef { staff, position } => Self::RemoveClef { staff, position },
            Edit::SetWrittenKey {
                staff,
                measure,
                key,
            } => Self::SetWrittenKey {
                staff,
                measure,
                key,
            },
            Edit::RemoveWrittenKey { staff, measure } => Self::RemoveWrittenKey { staff, measure },
            Edit::SetDynamic {
                staff,
                position,
                voice,
                dynamic,
            } => Self::SetDynamic {
                staff,
                position,
                voice,
                dynamic,
            },
            Edit::RemoveDynamic {
                staff,
                position,
                voice,
            } => Self::RemoveDynamic {
                staff,
                position,
                voice,
            },
        }
    }
}

impl TryFrom<&Command> for Edit {
    type Error = Error;

    fn try_from(command: &Command) -> Result<Self, Error> {
        Ok(match *command {
            Command::SetSongMetadata { ref metadata } => Self::SetSongMetadata {
                metadata: metadata.clone(),
            },
            Command::SetSection { measure, ref label } => Self::SetSection {
                measure,
                label: label.clone(),
            },
            Command::ChangeFret {
                note,
                fingering,
                key,
            } => Self::ChangeFret {
                note,
                fingering,
                key,
            },
            Command::SetLetRing { note, enabled } => Self::SetLetRing { note, enabled },
            Command::SetPalmMute { note, enabled } => Self::SetPalmMute { note, enabled },
            Command::SetArticulation {
                note,
                articulation,
                enabled,
            } => Self::SetArticulation {
                note,
                articulation,
                enabled,
            },
            Command::SetVibrato { note, vibrato } => Self::SetVibrato { note, vibrato },
            Command::SetBend { note, bend } => Self::SetBend { note, bend },
            Command::SetTremoloBarVibrato { event, vibrato } => {
                Self::SetTremoloBarVibrato { event, vibrato }
            }
            Command::InsertNote {
                voice,
                position: at,
                value,
                input,
            } => Self::InsertNote {
                voice,
                at,
                value,
                input,
            },
            Command::InsertRest {
                voice,
                position: at,
                value,
            } => Self::InsertRest { voice, at, value },
            Command::AddChordTone {
                event: EventRef::Existing(event),
                input,
            } => Self::AddChordTone { event, input },
            Command::ChangeWrittenPitch {
                note,
                written,
                string,
            } => Self::ChangeWrittenPitch {
                note,
                written,
                string,
            },
            Command::ChangeDuration {
                event: EventRef::Existing(event),
                value,
            } => Self::ChangeDuration { event, value },
            Command::DeleteNote { note } => Self::DeleteNote { note },
            Command::DeleteEvent {
                event: EventRef::Existing(event),
            } => Self::DeleteEvent { event },
            Command::InsertMeasure {
                before,
                length,
                time_signature: Some(meter),
                kind: MeasureKind::Regular,
                form: MeasureFormPlacement::InForm,
            } if length == meter.nominal_length() => Self::InsertMeasure { before, meter },
            Command::InsertMeasure {
                before: Some(before),
                length,
                time_signature: Some(meter),
                kind: MeasureKind::Regular,
                form: MeasureFormPlacement::InFormWithOpeningContext,
            } if length == meter.nominal_length() => Self::InsertOpeningMeasure { before, meter },
            Command::SetMeasureLength {
                measure,
                length,
                time_signature: Some(meter),
                kind: MeasureKind::Regular,
            } if length == meter.nominal_length() && supported_meter_change(meter) => {
                Self::SetMeter { measure, meter }
            }
            Command::SetRepeatSection { replace, section } => {
                Self::SetRepeatSection { replace, section }
            }
            Command::DeleteMeasure { measure } => Self::DeleteMeasure { measure },
            Command::AddPart {
                instrument: InstrumentAssignment::Fretted(ref instrument),
                staves: 1,
                voices_per_staff: 1,
            } => Self::AddPart {
                instrument: instrument.clone(),
            },
            Command::DeletePart { part } => Self::DeletePart { part },
            Command::MovePart { part, before } => Self::MovePart { part, before },
            Command::AddVoice { staff, voice } => Self::AddVoice { staff, voice },
            Command::PlaceEvent {
                voice,
                measure,
                offset,
                value,
                ref notes,
                tremolo_bar_vibrato,
                pick_stroke,
                ref beat_text,
            } => {
                if notes.len() > MAX_PLACED_TONES {
                    return Err(Error::Limit("placed chord tones"));
                }
                Self::PlaceEvent {
                    voice,
                    measure,
                    offset,
                    value,
                    notes: notes.clone(),
                    tremolo_bar_vibrato,
                    pick_stroke,
                    beat_text: beat_text.clone(),
                }
            }
            Command::AddTie { from, to } => Self::AddTie { from, to },
            Command::RemoveTie { from, to } => Self::RemoveTie { from, to },
            Command::SetTransition { from, to, kind } => Self::SetTransition { from, to, kind },
            Command::SetClef {
                staff,
                position,
                clef,
            } => Self::SetClef {
                staff,
                position,
                clef,
            },
            Command::RemoveClef { staff, position } => Self::RemoveClef { staff, position },
            Command::SetWrittenKey {
                staff,
                measure,
                key,
            } => Self::SetWrittenKey {
                staff,
                measure,
                key,
            },
            Command::RemoveWrittenKey { staff, measure } => {
                Self::RemoveWrittenKey { staff, measure }
            }
            Command::SetDynamic {
                staff,
                position,
                voice,
                dynamic,
            } => Self::SetDynamic {
                staff,
                position,
                voice,
                dynamic,
            },
            Command::RemoveDynamic {
                staff,
                position,
                voice,
            } => Self::RemoveDynamic {
                staff,
                position,
                voice,
            },
            _ => return Err(Error::Unsupported("editor command")),
        })
    }
}

/// Endpoints sharing one persistent operation identity namespace.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Intent {
    /// Executes commands in order and commits the whole batch as one edit.
    Edit(Vec<Edit>),
    /// Retunes one supported electric guitar as a standalone strict edit.
    RetuneElectric {
        /// The existing electric guitar part being retuned.
        part: PartId,
        /// The complete electric guitar specification after the retune.
        instrument: FrettedInstrument,
        /// How existing notes adapt, including any explicit string choices.
        policy: RetunePolicy,
    },
    /// Changes a supported guitar's setup as a standalone strict edit.
    /// Electric 24-fret targets at capo zero use [`Self::RetuneElectric`].
    RetuneSetup {
        /// The existing guitar part whose setup is changing.
        part: PartId,
        /// The complete guitar specification after the edit.
        instrument: FrettedInstrument,
        /// How existing notes adapt, including any explicit string choices.
        policy: RetunePolicy,
    },
    /// Undoes the most recent edit of this session.
    Undo,
    /// Redoes the next edit of this session.
    Redo,
    /// Restores an immutable same-lineage version through the command service.
    Restore(VersionId),
    /// Saves the captured snapshot at the expected revision and digest.
    Save(Digest),
    /// Records explicit discard of the captured work.
    Discard(Digest),
}

/// Original authenticated local request. Keep it across a lost reply.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    /// Project and lineage to address.
    pub scope: Scope,
    /// Session that originally issued the request.
    pub session: SessionId,
    /// Caller-chosen operation identity, shared by every endpoint.
    pub operation: OperationId,
    /// The original basis revision.
    pub expected: Revision,
    /// Complete original intent.
    pub intent: Intent,
}

impl Request {
    /// Encodes the complete provisional local envelope for a caller to retain
    /// across restarts. The bytes do not convey authority to call the writer.
    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        Envelope::encode(self)
    }

    /// Validates and reads a retained envelope from this format.
    pub fn from_bytes(encoded: &[u8]) -> Result<Self, Error> {
        Envelope::decode(encoded)
    }

    pub(crate) fn for_editor(
        scope: Scope,
        request: &librecompose_project_core::Request,
    ) -> Result<Self, Error> {
        if request.project != scope.project {
            return Err(Error::Scope);
        }
        let intent = match &request.action {
            Action::Edit {
                commands,
                playability: Playability::Report,
            } => {
                if commands.len() > MAX_BATCH {
                    return Err(Error::Limit("edit batch"));
                }
                Intent::Edit(
                    commands
                        .iter()
                        .map(Edit::try_from)
                        .collect::<Result<_, _>>()?,
                )
            }
            Action::Edit {
                commands,
                playability: Playability::Require,
            } => {
                let [
                    Command::RetunePart {
                        part,
                        instrument,
                        policy,
                    },
                ] = commands.as_slice()
                else {
                    return Err(Error::Unsupported("editor intent"));
                };
                if matches!(policy, RetunePolicy::PreservePitches { choices }
                    if choices.len() > MAX_RETUNE_CHOICES)
                {
                    return Err(Error::Limit("electric retune choices"));
                }
                let part = *part;
                let instrument = instrument.clone();
                let policy = policy.clone();
                if legacy_retune_target(&instrument) {
                    Intent::RetuneElectric {
                        part,
                        instrument,
                        policy,
                    }
                } else {
                    Intent::RetuneSetup {
                        part,
                        instrument,
                        policy,
                    }
                }
            }
            Action::Undo => Intent::Undo,
            Action::Redo => Intent::Redo,
            _ => return Err(Error::Unsupported("editor intent")),
        };
        Ok(Self {
            scope,
            session: request.session,
            operation: request.operation,
            expected: request.expected,
            intent,
        })
    }

    pub(crate) fn to_core(&self) -> Result<librecompose_project_core::Request, Error> {
        let action = match &self.intent {
            Intent::Edit(edits) => Action::Edit {
                commands: edits.iter().cloned().map(Into::into).collect(),
                playability: Playability::Report,
            },
            Intent::RetuneElectric {
                part,
                instrument,
                policy,
            }
            | Intent::RetuneSetup {
                part,
                instrument,
                policy,
            } => Action::Edit {
                commands: vec![Command::RetunePart {
                    part: *part,
                    instrument: instrument.clone(),
                    policy: policy.clone(),
                }],
                playability: Playability::Require,
            },
            Intent::Undo => Action::Undo,
            Intent::Redo => Action::Redo,
            _ => return Err(Error::Invalid("use the Save or Discard endpoint")),
        };
        Ok(librecompose_project_core::Request {
            project: self.scope.project,
            session: self.session,
            operation: self.operation,
            expected: self.expected,
            action,
        })
    }

    pub(crate) fn validate_source(&self, project: &Project) -> Result<(), Error> {
        let (part, instrument, policy, legacy) = match &self.intent {
            Intent::Edit(edits) => {
                return match (edits.as_slice(), project.score()) {
                    ([Edit::AddPart { .. }], Some(score))
                        if score.parts().len() >= MAX_GUITAR_PARTS =>
                    {
                        Err(Error::Limit("guitar parts"))
                    }
                    ([Edit::DeletePart { part }], Some(score))
                        if score.parts().len() == 1 && score.part(*part).is_some() =>
                    {
                        Err(Error::Invalid("cannot delete the last part"))
                    }
                    ([Edit::SetRepeatSection { .. }], _)
                        if !project.has_repeat_editing_profile() =>
                    {
                        Err(Error::Unsupported("repeat project profile"))
                    }
                    _ => Ok(()),
                };
            }
            Intent::RetuneElectric {
                part,
                instrument,
                policy,
            } => (*part, instrument, policy, true),
            Intent::RetuneSetup {
                part,
                instrument,
                policy,
            } => (*part, instrument, policy, false),
            _ => return Ok(()),
        };
        let part = project
            .score()
            .and_then(|score| score.part(part))
            .ok_or(Error::Invalid(if legacy {
                "electric retune part"
            } else {
                "guitar setup part"
            }))?;
        let source = part
            .instrument()
            .fretted()
            .filter(|source| supports_setup_change(source, instrument))
            .ok_or(Error::Invalid(if legacy {
                "electric retune source"
            } else {
                "guitar setup source"
            }))?;
        if let RetunePolicy::PreservePitches { choices } = policy
            && !choices.is_empty()
        {
            validate_retune_choices(part, source, instrument, choices)?;
        }
        Ok(())
    }
}

/// A command transaction identifier, qualified by its issuing session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Transaction {
    /// The issuing session.
    pub session: SessionId,
    /// The transaction in that session.
    pub id: TransactionId,
}

/// An entity allocated by a successful batch command, in command order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Assigned {
    /// The new part, issued before its only staff.
    Part(PartId),
    /// The new staff, issued immediately after its part.
    Staff(StaffId),
    /// A note and its event were inserted.
    Note(EventId, NoteId),
    /// A written rest was inserted.
    Rest(EventId),
    /// A note was added to an existing event.
    ChordTone(EventId, NoteId),
    /// A regular measure was inserted.
    Measure(MeasureId),
    /// A rest or chord was placed.
    PlacedEvent(EventId),
    /// A placed chord tone, after the corresponding event.
    PlacedTone(EventId, NoteId),
}

/// The stable outcome of an accepted operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Effect {
    /// The command had no effect and introduced no transaction.
    Unchanged,
    /// The batch or restore published a transaction.
    Edited(Transaction, Vec<Assigned>),
    /// A session transaction was undone.
    Undone(Transaction, Transaction),
    /// A session transaction was redone.
    Redone(Transaction, Transaction),
    /// An explicit Save retained this immutable version.
    Saved(VersionId),
    /// An explicit discard suppressed this revision's pending work.
    Discarded,
}

/// Original result, unchanged on an exact retry even after Undo or reopen.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Receipt {
    /// Original project and lineage.
    pub scope: Scope,
    /// Original session.
    pub session: SessionId,
    /// Original operation.
    pub operation: OperationId,
    /// Resulting revision, or the captured revision for Save.
    pub revision: Revision,
    /// The generation that committed this receipt.
    pub generation: u64,
    /// What was durably accepted.
    pub effect: Effect,
}

impl Receipt {
    pub(crate) fn from_core(
        request: &Request,
        generation: i64,
        core: &librecompose_project_core::Receipt,
    ) -> Result<Self, Error> {
        let transaction = |id| Transaction {
            session: request.session,
            id,
        };
        let effect = match &core.outcome {
            Outcome::Unchanged => Effect::Unchanged,
            Outcome::Edited {
                transaction: id,
                results,
                ..
            } => {
                let mut assigned = Vec::new();
                for result in results {
                    match *result {
                        CommandResult::PartAdded { part, ref staves } => {
                            let [staff] = staves.as_slice() else {
                                return Err(Error::Invalid("edit receipt assignments"));
                            };
                            assigned.extend([Assigned::Part(part), Assigned::Staff(*staff)]);
                        }
                        CommandResult::NoteInserted { event, note } => {
                            assigned.push(Assigned::Note(event, note));
                        }
                        CommandResult::RestInserted { event } => {
                            assigned.push(Assigned::Rest(event));
                        }
                        CommandResult::ChordToneAdded { event, note } => {
                            assigned.push(Assigned::ChordTone(event, note));
                        }
                        CommandResult::MeasureInserted { measure } => {
                            assigned.push(Assigned::Measure(measure));
                        }
                        CommandResult::EventPlaced { event, ref notes } => {
                            assigned.push(Assigned::PlacedEvent(event));
                            assigned.extend(
                                notes.iter().map(|note| Assigned::PlacedTone(event, *note)),
                            );
                        }
                        _ => (),
                    }
                }
                validate_assignments(&request.intent, &assigned)?;
                Effect::Edited(transaction(*id), assigned)
            }
            Outcome::Undone {
                transaction: id,
                undone,
                ..
            } => Effect::Undone(transaction(*id), transaction(*undone)),
            Outcome::Redone {
                transaction: id,
                redone,
                ..
            } => Effect::Redone(transaction(*id), transaction(*redone)),
            _ => return Err(Error::Invalid("unexpected command outcome")),
        };
        Ok(Self::at(request, generation, core.revision, effect))
    }

    pub(crate) fn at(
        request: &Request,
        generation: i64,
        revision: Revision,
        effect: Effect,
    ) -> Self {
        Self {
            scope: request.scope,
            session: request.session,
            operation: request.operation,
            revision,
            generation: generation.unsigned_abs(),
            effect,
        }
    }
}

type Id = Hex<16>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Envelope {
    project: Id,
    lineage: Id,
    session: Id,
    operation: Id,
    expected: u64,
    endpoint: Endpoint,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Endpoint {
    Edit(List<EditRecord, MAX_BATCH>),
    RetuneElectric(ElectricRetuneRecord),
    RetuneSetup(RetuneSetupRecord),
    Undo,
    Redo,
    Restore(VersionWire),
    Save(Hex<32>),
    Discard(Hex<32>),
}

#[derive(Serialize, Deserialize)]
struct VersionWire(Id, i64);

impl From<VersionId> for VersionWire {
    fn from(version: VersionId) -> Self {
        Self(Hex(version.lineage.0), version.generation)
    }
}

impl VersionWire {
    fn into_version(self) -> Result<VersionId, Error> {
        if self.1 <= 0 || self.0.0 == [0; 16] {
            return Err(Error::Invalid("saved version identity"));
        }
        Ok(VersionId {
            lineage: LineageId(self.0.0),
            generation: self.1,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ElectricRetuneRecord {
    part: Id,
    instrument: FrettedRecord<MAX_ELECTRIC_STRINGS>,
    policy: RetunePolicyRecord,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum RetunePolicyRecord {
    PreserveFrets(i8),
    PreservePitches(List<(Id, u8), MAX_RETUNE_CHOICES>),
}

impl ElectricRetuneRecord {
    fn new(
        part: PartId,
        instrument: &FrettedInstrument,
        policy: &RetunePolicy,
    ) -> Result<Self, Error> {
        if !legacy_retune_target(instrument) {
            return Err(Error::Invalid("electric retune target"));
        }
        validate_electric_opens(instrument)?;
        Ok(Self {
            part: Hex(part.to_bytes()),
            instrument: FrettedRecord::from_fretted(instrument)?,
            policy: RetunePolicyRecord::from_policy(policy, instrument)?,
        })
    }

    fn into_intent(self) -> Result<Intent, Error> {
        let policy = self.policy.into_policy()?;
        Ok(Intent::RetuneElectric {
            part: PartId::from_bytes(self.part.0)?,
            instrument: self.instrument.into_fretted(true)?,
            policy,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RetuneSetupRecord {
    part: Id,
    instrument: GuitarRecord,
    policy: RetunePolicyRecord,
}

impl RetuneSetupRecord {
    fn new(
        part: PartId,
        instrument: &FrettedInstrument,
        policy: &RetunePolicy,
    ) -> Result<Self, Error> {
        if !guitar_setup_profile(instrument) || legacy_retune_target(instrument) {
            return Err(Error::Invalid("guitar setup target"));
        }
        if instrument.is_electric_guitar() {
            validate_electric_opens(instrument)?;
        }
        Ok(Self {
            part: Hex(part.to_bytes()),
            instrument: GuitarRecord::from_instrument(instrument)?,
            policy: RetunePolicyRecord::from_policy(policy, instrument)?,
        })
    }

    fn into_intent(self) -> Result<Intent, Error> {
        Ok(Intent::RetuneSetup {
            part: PartId::from_bytes(self.part.0)?,
            instrument: self.instrument.into_instrument()?,
            policy: self.policy.into_policy()?,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum GuitarRecord {
    Fretted(FrettedRecord<MAX_ELECTRIC_STRINGS>),
    ElectricGuitar(FrettedRecord<MAX_ELECTRIC_STRINGS>),
}

impl GuitarRecord {
    fn from_instrument(instrument: &FrettedInstrument) -> Result<Self, Error> {
        let record = FrettedRecord::from_fretted(instrument)?;
        Ok(if instrument.is_electric_guitar() {
            Self::ElectricGuitar(record)
        } else {
            Self::Fretted(record)
        })
    }

    fn into_instrument(self) -> Result<FrettedInstrument, Error> {
        match self {
            Self::Fretted(record) => record.into_fretted(false),
            Self::ElectricGuitar(record) => record.into_fretted(true),
        }
    }
}

impl RetunePolicyRecord {
    fn from_policy(policy: &RetunePolicy, instrument: &FrettedInstrument) -> Result<Self, Error> {
        match policy {
            RetunePolicy::PreserveFrets { fallback_key } if fallback_key.fifths() == 0 => {
                Ok(Self::PreserveFrets(0))
            }
            RetunePolicy::PreserveFrets { .. } => {
                Err(Error::Invalid("electric retune fallback key"))
            }
            RetunePolicy::PreservePitches { choices } => {
                if choices.len() > MAX_RETUNE_CHOICES {
                    return Err(Error::Limit("electric retune choices"));
                }
                let mut notes = HashSet::with_capacity(choices.len());
                let count = instrument.tuning().open_strings().len();
                let choices = choices
                    .iter()
                    .map(|choice| {
                        if !notes.insert(choice.note) || usize::from(choice.string.get()) > count {
                            return Err(Error::Invalid("electric retune choice"));
                        }
                        Ok((Hex(choice.note.to_bytes()), choice.string.get()))
                    })
                    .collect::<Result<_, _>>()?;
                Ok(Self::PreservePitches(List(choices)))
            }
        }
    }

    fn into_policy(self) -> Result<RetunePolicy, Error> {
        Ok(match self {
            Self::PreserveFrets(fifths) => RetunePolicy::PreserveFrets {
                fallback_key: KeySignature::new(fifths)?,
            },
            Self::PreservePitches(choices) => RetunePolicy::PreservePitches {
                choices: choices
                    .0
                    .into_iter()
                    .map(|(note, string)| {
                        Ok(RetuneChoice {
                            note: NoteId::from_bytes(note.0)?,
                            string: StringNumber::new(string)?,
                        })
                    })
                    .collect::<Result<_, Error>>()?,
            },
        })
    }
}

fn legacy_retune_target(instrument: &FrettedInstrument) -> bool {
    instrument.is_electric_guitar()
        && guitar_setup_profile(instrument)
        && instrument.capo() == Capo::NONE
        && instrument.highest_fret().get() == ELECTRIC_RETUNE_FRETS
}

fn guitar_setup_profile(instrument: &FrettedInstrument) -> bool {
    instrument.transposition() == Transposition::OCTAVE_DOWN
        && matches!(instrument.highest_fret().get(), 22 | ELECTRIC_RETUNE_FRETS)
        && if instrument.is_electric_guitar() {
            (6..=MAX_ELECTRIC_STRINGS).contains(&instrument.tuning().open_strings().len())
        } else {
            *instrument.tuning() == Tuning::standard_guitar()
        }
}

fn validate_new_guitar(instrument: &FrettedInstrument) -> Result<(), Error> {
    if !(instrument.is_standard_bass()
        || legacy_retune_target(instrument)
        || (!instrument.is_electric_guitar()
            && guitar_setup_profile(instrument)
            && instrument.capo() == Capo::NONE
            && instrument.highest_fret().get() == 22))
    {
        return Err(Error::Invalid("new guitar instrument"));
    }
    if instrument.is_electric_guitar() {
        validate_electric_opens(instrument)?;
    }
    Ok(())
}

fn validate_electric_opens(instrument: &FrettedInstrument) -> Result<(), Error> {
    if instrument.tuning().open_strings().iter().any(|pitch| {
        pitch.midi() > MAX_OPEN_MIDI
            || matches!(
                pitch.alteration(),
                Alteration::DoubleFlat | Alteration::DoubleSharp
            )
    }) {
        return Err(Error::Invalid("electric retune open pitch"));
    }
    Ok(())
}

fn supports_setup_change(source: &FrettedInstrument, target: &FrettedInstrument) -> bool {
    if !guitar_setup_profile(source)
        || source.is_electric_guitar() != target.is_electric_guitar()
        || source.tuning().open_strings().len() != target.tuning().open_strings().len()
    {
        return false;
    }
    let same_tuning = source.tuning() == target.tuning();
    let same_neck = source.highest_fret() == target.highest_fret();
    if source.capo() != target.capo() {
        return same_tuning && same_neck;
    }
    // An unchanged clamp permits the existing electric tuning upgrade.
    // The legacy zero-capo operation also permits the neck upgrade alone.
    (same_tuning && same_neck)
        || (target.is_electric_guitar()
            && target.highest_fret().get() == ELECTRIC_RETUNE_FRETS
            && (!same_tuning || target.capo() == Capo::NONE))
}

fn validate_retune_choices(
    part: &Part,
    source: &FrettedInstrument,
    target: &FrettedInstrument,
    choices: &[RetuneChoice],
) -> Result<(), Error> {
    let invalid = || Error::Invalid("electric retune choice");
    let mut pending: HashMap<_, _> = choices
        .iter()
        .map(|choice| (choice.note, choice.string))
        .collect();
    for note in part_notes(part) {
        let Some(string) = pending.remove(&note.id()) else {
            continue;
        };
        let midi = note.sounding().ok_or_else(invalid)?.midi();
        let original = note.fingering().ok_or_else(invalid)?;
        let old_open = source
            .tuning()
            .open_strings()
            .get(usize::from(original.string().get() - 1))
            .ok_or_else(invalid)?;
        // Compare pitch and stop as the core does even when the legacy stop
        // is beyond the old neck. A valid new stop can repair that finding.
        let old_pitch = u16::from(old_open.midi())
            + u16::from(source.capo().fret())
            + u16::from(original.fret().get());
        let mut stops = target.fingerings_for(midi);
        if let NoteContent::Fretted(tone) = note.content()
            && let Some(mark) = tone
                .articulation()
                .filter(|mark| mark.requires_playable_stop())
        {
            // A playable base pitch is insufficient when the retained technique
            // needs a particular stop or must also preserve the harmonic key.
            let key = source
                .harmonic_projection(mark, midi, original)
                .map_err(|_| invalid())?
                .map(|harmonic| harmonic.key());
            stops.retain(|&stop| {
                target
                    .harmonic_projection(mark, midi, stop)
                    .is_ok_and(|projection| projection.map(|harmonic| harmonic.key()) == key)
            });
        }
        if old_pitch != u16::from(midi)
            || stops.iter().any(|stop| stop.string() == original.string())
            || !stops.iter().any(|stop| stop.string() == string)
        {
            return Err(invalid());
        }
        if pending.is_empty() {
            return Ok(());
        }
    }
    Err(invalid())
}

type Slot = (Id, u8);

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum EditRecord {
    SetSongMetadata(#[serde(deserialize_with = "SongMetadataRecord::read")] SongMetadataRecord),
    SetSection(Id, SectionLabelRecord),
    ClearSection(Id),
    ChangeFret(Id, Stop, i8),
    SetLetRing(Id, bool),
    SetPalmMute(Id, bool),
    SetArticulation(Id, ArticulationRecord, bool),
    SetVibrato(Id, VibratoEditRecord),
    SetBend(Id, BendEditRecord),
    SetTremoloBarVibrato(Id, VibratoEditRecord),
    InsertNote(Slot, Position, Rhythm, Input),
    InsertRest(Slot, Position, Rhythm),
    AddChordTone(Id, Input),
    ChangeWrittenPitch(Id, Pitch, Option<u8>),
    ChangeDuration(Id, Rhythm),
    DeleteNote(Id),
    DeleteEvent(Id),
    InsertMeasure(Option<Id>, (u8, u8)),
    InsertOpeningMeasure(Id, (u8, u8)),
    SetMeter(Id, (u8, u8)),
    SetRepeatSection {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "read_present"
        )]
        replace: Option<Id>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "read_present"
        )]
        section: Option<RepeatSectionRecord>,
    },
    DeleteMeasure(Id),
    AddPart(GuitarRecord),
    DeletePart(Id),
    MovePart(Id, PartDestination),
    AddVoice(Slot),
    PlaceEvent(
        Slot,
        MeasureReference,
        Fraction,
        Rhythm,
        List<NoteContentRecord, MAX_PLACED_TONES>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "read_present"
        )]
        Option<PlacementMarks>,
    ),
    AddTie(NoteReference, NoteReference),
    RemoveTie(Id, Id),
    SetTransition(NoteReference, NoteReference, TransitionKindRecord),
    SetClef(Id, Position, ClefRecord),
    RemoveClef(Id, Position),
    SetWrittenKey(Id, Id, i8),
    RemoveWrittenKey(Id, Id),
    SetDynamic(Id, Position, Option<u8>, Level),
    RemoveDynamic(Id, Position, Option<u8>),
}

#[derive(Serialize)]
#[serde(untagged)]
enum PlacementMarks {
    Vibrato(VibratoRecord),
    Object(PlacementMarkFields),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlacementMarkFields {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_present"
    )]
    pick_stroke: Option<PickStrokeRecord>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "VibratoRecord::present"
    )]
    tremolo_bar_vibrato: Option<VibratoRecord>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_present"
    )]
    beat_text: Option<BeatTextRecord>,
}

impl<'de> Deserialize<'de> for PlacementMarks {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PlacementMarksVisitor;

        impl<'de> Visitor<'de> for PlacementMarksVisitor {
            type Value = PlacementMarks;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a tremolo-bar width or a placement marks object")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                VibratoRecord::deserialize(de::value::StrDeserializer::new(value))
                    .map(PlacementMarks::Vibrato)
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                let marks =
                    PlacementMarkFields::deserialize(de::value::MapAccessDeserializer::new(map))?;
                if marks.pick_stroke.is_none() && marks.beat_text.is_none() {
                    return Err(de::Error::custom(
                        "placement marks require pick stroke or beat text",
                    ));
                }
                Ok(PlacementMarks::Object(marks))
            }
        }

        deserializer.deserialize_any(PlacementMarksVisitor)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum VibratoEditRecord {
    Slight,
    Wide,
    Off,
}

impl From<Option<FrettedVibrato>> for VibratoEditRecord {
    fn from(vibrato: Option<FrettedVibrato>) -> Self {
        match vibrato {
            Some(FrettedVibrato::Slight) => Self::Slight,
            Some(FrettedVibrato::Wide) => Self::Wide,
            None => Self::Off,
        }
    }
}

impl From<VibratoEditRecord> for Option<FrettedVibrato> {
    fn from(vibrato: VibratoEditRecord) -> Self {
        match vibrato {
            VibratoEditRecord::Slight => Some(FrettedVibrato::Slight),
            VibratoEditRecord::Wide => Some(FrettedVibrato::Wide),
            VibratoEditRecord::Off => None,
        }
    }
}

struct BendEditRecord(Option<FrettedBend>);

impl Serialize for BendEditRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Some(curve) => BendRecord(curve).serialize(serializer),
            None => serializer.serialize_str("off"),
        }
    }
}

impl<'de> Deserialize<'de> for BendEditRecord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BendEditVisitor;

        impl<'de> Visitor<'de> for BendEditVisitor {
            type Value = BendEditRecord;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a bend curve or \"off\"")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                if value == "off" {
                    Ok(BendEditRecord(None))
                } else {
                    Err(E::invalid_value(de::Unexpected::Str(value), &self))
                }
            }

            fn visit_seq<S: SeqAccess<'de>>(self, sequence: S) -> Result<Self::Value, S::Error> {
                let BendRecord(curve) =
                    BendRecord::deserialize(de::value::SeqAccessDeserializer::new(sequence))?;
                Ok(BendEditRecord(Some(curve)))
            }
        }

        deserializer.deserialize_any(BendEditVisitor)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum PartDestination {
    Before(Id),
    Append,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum MeasureReference {
    Existing(Id),
    Inserted(usize),
}

impl From<MeasureRef> for MeasureReference {
    fn from(reference: MeasureRef) -> Self {
        match reference {
            MeasureRef::Existing(id) => Self::Existing(Hex(id.to_bytes())),
            MeasureRef::Inserted(index) => Self::Inserted(index),
        }
    }
}

impl MeasureReference {
    fn into_reference(self) -> Result<MeasureRef, Error> {
        Ok(match self {
            Self::Existing(id) => MeasureRef::Existing(MeasureId::from_bytes(id.0)?),
            Self::Inserted(index) => MeasureRef::Inserted(index),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum NoteReference {
    Existing(Id),
    Inserted(usize),
    Placed(usize, usize),
}

impl From<NoteRef> for NoteReference {
    fn from(reference: NoteRef) -> Self {
        match reference {
            NoteRef::Existing(id) => Self::Existing(Hex(id.to_bytes())),
            NoteRef::Inserted(command) => Self::Inserted(command),
            NoteRef::Placed { command, tone } => Self::Placed(command, tone),
        }
    }
}

impl NoteReference {
    fn into_reference(self) -> Result<NoteRef, Error> {
        Ok(match self {
            Self::Existing(id) => NoteRef::Existing(NoteId::from_bytes(id.0)?),
            Self::Inserted(command) => NoteRef::Inserted(command),
            Self::Placed(command, tone) => NoteRef::Placed { command, tone },
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    Fret(Stop, i8),
    Written(Pitch, u8),
    Pitched(Pitch),
}

impl Input {
    fn from_note(input: NoteInput) -> Result<Self, Error> {
        Ok(match input {
            NoteInput::Fret { fingering, key } => Self::Fret(fingering.into(), key.fifths()),
            NoteInput::Written { pitch, string } => Self::Written(pitch.into(), string.get()),
            NoteInput::Pitched { written } => Self::Pitched(written.into()),
            NoteInput::Percussion { .. } => {
                return Err(Error::Unsupported("percussion note input"));
            }
        })
    }

    fn into_note(self) -> Result<NoteInput, Error> {
        Ok(match self {
            Self::Fret(stop, key) => NoteInput::Fret {
                fingering: stop.into_stop()?,
                key: KeySignature::new(key)?,
            },
            Self::Written(pitch, string) => NoteInput::Written {
                pitch: pitch.into_pitch()?,
                string: StringNumber::new(string)?,
            },
            Self::Pitched(pitch) => NoteInput::Pitched {
                written: pitch.into_pitch()?,
            },
        })
    }
}

impl EditRecord {
    fn from_edit(edit: Edit) -> Result<Self, Error> {
        let slot = |voice: VoiceSlot| (Hex(voice.staff().to_bytes()), voice.voice().get());
        Ok(match edit {
            Edit::SetSongMetadata { metadata } => Self::SetSongMetadata((&metadata).into()),
            Edit::SetSection { measure, label } => match label {
                Some(label) => Self::SetSection(Hex(measure.to_bytes()), SectionLabelRecord(label)),
                None => Self::ClearSection(Hex(measure.to_bytes())),
            },
            Edit::ChangeFret {
                note,
                fingering,
                key,
            } => Self::ChangeFret(Hex(note.to_bytes()), fingering.into(), key.fifths()),
            Edit::SetLetRing { note, enabled } => Self::SetLetRing(Hex(note.to_bytes()), enabled),
            Edit::SetPalmMute { note, enabled } => Self::SetPalmMute(Hex(note.to_bytes()), enabled),
            Edit::SetArticulation {
                note,
                articulation,
                enabled,
            } => Self::SetArticulation(
                Hex(note.to_bytes()),
                ArticulationRecord(articulation),
                enabled,
            ),
            Edit::SetVibrato { note, vibrato } => {
                Self::SetVibrato(Hex(note.to_bytes()), vibrato.into())
            }
            Edit::SetBend { note, bend } => {
                Self::SetBend(Hex(note.to_bytes()), BendEditRecord(bend))
            }
            Edit::SetTremoloBarVibrato { event, vibrato } => {
                Self::SetTremoloBarVibrato(Hex(event.to_bytes()), vibrato.into())
            }
            Edit::InsertRest { voice, at, value } => {
                Self::InsertRest(slot(voice), at.into(), value.into())
            }
            Edit::InsertNote {
                voice,
                at,
                value,
                input,
            } => Self::InsertNote(
                slot(voice),
                at.into(),
                value.into(),
                Input::from_note(input)?,
            ),
            Edit::AddChordTone { event, input } => {
                Self::AddChordTone(Hex(event.to_bytes()), Input::from_note(input)?)
            }
            Edit::ChangeWrittenPitch {
                note,
                written,
                string,
            } => Self::ChangeWrittenPitch(
                Hex(note.to_bytes()),
                written.into(),
                string.map(StringNumber::get),
            ),
            Edit::ChangeDuration { event, value } => {
                Self::ChangeDuration(Hex(event.to_bytes()), value.into())
            }
            Edit::DeleteNote { note } => Self::DeleteNote(Hex(note.to_bytes())),
            Edit::DeleteEvent { event } => Self::DeleteEvent(Hex(event.to_bytes())),
            Edit::InsertMeasure { before, meter } => Self::InsertMeasure(
                before.map(|id| Hex(id.to_bytes())),
                (meter.numerator(), meter.denominator()),
            ),
            Edit::InsertOpeningMeasure { before, meter } => Self::InsertOpeningMeasure(
                Hex(before.to_bytes()),
                (meter.numerator(), meter.denominator()),
            ),
            Edit::SetMeter { measure, meter } => Self::SetMeter(
                Hex(measure.to_bytes()),
                (meter.numerator(), meter.denominator()),
            ),
            Edit::SetRepeatSection { replace, section } => Self::SetRepeatSection {
                replace: replace.map(|id| Hex(id.to_bytes())),
                section: section.map(RepeatSectionRecord::from),
            },
            Edit::DeleteMeasure { measure } => Self::DeleteMeasure(Hex(measure.to_bytes())),
            Edit::AddPart { instrument } => {
                Self::AddPart(GuitarRecord::from_instrument(&instrument)?)
            }
            Edit::DeletePart { part } => Self::DeletePart(Hex(part.to_bytes())),
            Edit::MovePart { part, before } => Self::MovePart(
                Hex(part.to_bytes()),
                match before {
                    Some(anchor) => PartDestination::Before(Hex(anchor.to_bytes())),
                    None => PartDestination::Append,
                },
            ),
            Edit::AddVoice { staff, voice } => Self::AddVoice(slot(VoiceSlot::new(staff, voice))),
            Edit::PlaceEvent {
                voice,
                measure,
                offset,
                value,
                notes,
                tremolo_bar_vibrato,
                pick_stroke,
                beat_text,
            } => Self::PlaceEvent(
                slot(voice),
                measure.into(),
                offset.value().into(),
                value.into(),
                List(
                    notes
                        .into_iter()
                        .map(NoteContentRecord::try_from)
                        .collect::<Result<_, _>>()?,
                ),
                if pick_stroke.is_some() || beat_text.is_some() {
                    Some(PlacementMarks::Object(PlacementMarkFields {
                        pick_stroke: pick_stroke.map(PickStrokeRecord),
                        tremolo_bar_vibrato: tremolo_bar_vibrato.map(VibratoRecord),
                        beat_text: beat_text.map(BeatTextRecord),
                    }))
                } else {
                    tremolo_bar_vibrato.map(|width| PlacementMarks::Vibrato(VibratoRecord(width)))
                },
            ),
            Edit::AddTie { from, to } => Self::AddTie(from.into(), to.into()),
            Edit::RemoveTie { from, to } => {
                Self::RemoveTie(Hex(from.to_bytes()), Hex(to.to_bytes()))
            }
            Edit::SetTransition { from, to, kind } => {
                Self::SetTransition(from.into(), to.into(), kind.into())
            }
            Edit::SetClef {
                staff,
                position,
                clef,
            } => Self::SetClef(Hex(staff.to_bytes()), position.into(), clef.into()),
            Edit::RemoveClef { staff, position } => {
                Self::RemoveClef(Hex(staff.to_bytes()), position.into())
            }
            Edit::SetWrittenKey {
                staff,
                measure,
                key,
            } => Self::SetWrittenKey(Hex(staff.to_bytes()), Hex(measure.to_bytes()), key.fifths()),
            Edit::RemoveWrittenKey { staff, measure } => {
                Self::RemoveWrittenKey(Hex(staff.to_bytes()), Hex(measure.to_bytes()))
            }
            Edit::SetDynamic {
                staff,
                position,
                voice,
                dynamic,
            } => Self::SetDynamic(
                Hex(staff.to_bytes()),
                position.into(),
                voice.map(VoiceNumber::get),
                dynamic.into(),
            ),
            Edit::RemoveDynamic {
                staff,
                position,
                voice,
            } => Self::RemoveDynamic(
                Hex(staff.to_bytes()),
                position.into(),
                voice.map(VoiceNumber::get),
            ),
        })
    }

    fn into_edit(self) -> Result<Edit, Error> {
        fn slot((staff, voice): Slot) -> Result<VoiceSlot, Error> {
            Ok(VoiceSlot::new(
                StaffId::from_bytes(staff.0)?,
                VoiceNumber::new(voice)?,
            ))
        }
        Ok(match self {
            Self::SetSongMetadata(metadata) => Edit::SetSongMetadata {
                metadata: metadata.into_metadata()?,
            },
            Self::SetSection(measure, SectionLabelRecord(label)) => Edit::SetSection {
                measure: MeasureId::from_bytes(measure.0)?,
                label: Some(label),
            },
            Self::ClearSection(measure) => Edit::SetSection {
                measure: MeasureId::from_bytes(measure.0)?,
                label: None,
            },
            Self::ChangeFret(note, stop, key) => Edit::ChangeFret {
                note: NoteId::from_bytes(note.0)?,
                fingering: stop.into_stop()?,
                key: KeySignature::new(key)?,
            },
            Self::SetLetRing(note, enabled) => Edit::SetLetRing {
                note: NoteId::from_bytes(note.0)?,
                enabled,
            },
            Self::SetPalmMute(note, enabled) => Edit::SetPalmMute {
                note: NoteId::from_bytes(note.0)?,
                enabled,
            },
            Self::SetArticulation(note, articulation, enabled) => Edit::SetArticulation {
                note: NoteId::from_bytes(note.0)?,
                articulation: articulation.0,
                enabled,
            },
            Self::SetVibrato(note, vibrato) => Edit::SetVibrato {
                note: NoteId::from_bytes(note.0)?,
                vibrato: vibrato.into(),
            },
            Self::SetBend(note, bend) => Edit::SetBend {
                note: NoteId::from_bytes(note.0)?,
                bend: bend.0,
            },
            Self::SetTremoloBarVibrato(event, vibrato) => Edit::SetTremoloBarVibrato {
                event: EventId::from_bytes(event.0)?,
                vibrato: vibrato.into(),
            },
            Self::InsertNote(voice, at, value, input) => Edit::InsertNote {
                voice: slot(voice)?,
                at: at.into_position()?,
                value: value.into_written()?,
                input: input.into_note()?,
            },
            Self::InsertRest(voice, at, value) => Edit::InsertRest {
                voice: slot(voice)?,
                at: at.into_position()?,
                value: value.into_written()?,
            },
            Self::AddChordTone(event, input) => Edit::AddChordTone {
                event: EventId::from_bytes(event.0)?,
                input: input.into_note()?,
            },
            Self::ChangeWrittenPitch(note, pitch, string) => Edit::ChangeWrittenPitch {
                note: NoteId::from_bytes(note.0)?,
                written: pitch.into_pitch()?,
                string: string.map(StringNumber::new).transpose()?,
            },
            Self::ChangeDuration(event, value) => Edit::ChangeDuration {
                event: EventId::from_bytes(event.0)?,
                value: value.into_written()?,
            },
            Self::DeleteNote(note) => Edit::DeleteNote {
                note: NoteId::from_bytes(note.0)?,
            },
            Self::DeleteEvent(event) => Edit::DeleteEvent {
                event: EventId::from_bytes(event.0)?,
            },
            Self::InsertMeasure(before, (top, bottom)) => Edit::InsertMeasure {
                before: before.map(|id| MeasureId::from_bytes(id.0)).transpose()?,
                meter: TimeSignature::new(top, bottom)?,
            },
            Self::InsertOpeningMeasure(before, (top, bottom)) => Edit::InsertOpeningMeasure {
                before: MeasureId::from_bytes(before.0)?,
                meter: TimeSignature::new(top, bottom)?,
            },
            Self::SetMeter(measure, (top, bottom)) => Edit::SetMeter {
                measure: MeasureId::from_bytes(measure.0)?,
                meter: TimeSignature::new(top, bottom)?,
            },
            Self::SetRepeatSection { replace, section } => Edit::SetRepeatSection {
                replace: replace.map(|id| MeasureId::from_bytes(id.0)).transpose()?,
                section: section.map(RepeatSectionRecord::into_section).transpose()?,
            },
            Self::DeleteMeasure(measure) => Edit::DeleteMeasure {
                measure: MeasureId::from_bytes(measure.0)?,
            },
            Self::AddPart(instrument) => Edit::AddPart {
                instrument: instrument.into_instrument()?,
            },
            Self::DeletePart(part) => Edit::DeletePart {
                part: PartId::from_bytes(part.0)?,
            },
            Self::MovePart(part, destination) => Edit::MovePart {
                part: PartId::from_bytes(part.0)?,
                before: match destination {
                    PartDestination::Before(anchor) => Some(PartId::from_bytes(anchor.0)?),
                    PartDestination::Append => None,
                },
            },
            Self::AddVoice(voice) => {
                let slot = slot(voice)?;
                Edit::AddVoice {
                    staff: slot.staff(),
                    voice: slot.voice(),
                }
            }
            Self::PlaceEvent(voice, measure, offset, value, notes, marks) => {
                let voice = slot(voice)?;
                let measure = measure.into_reference()?;
                let offset = LocalOffset::new(offset.into_rational()?)?;
                let value = value.into_written()?;
                let notes: Vec<_> = notes
                    .0
                    .into_iter()
                    .map(NoteContentRecord::into_content)
                    .collect::<Result<_, _>>()?;
                let (pick_stroke, vibrato, beat_text) = match marks {
                    None => (None, None, None),
                    Some(PlacementMarks::Vibrato(width)) => (None, Some(width.0), None),
                    Some(PlacementMarks::Object(marks)) => (
                        marks.pick_stroke.map(|stroke| stroke.0),
                        marks.tremolo_bar_vibrato.map(|width| width.0),
                        marks.beat_text.map(|text| text.0),
                    ),
                };
                // The envelope can check local duration and the shared gesture.
                // The core validates the actual setup and conflicts with other events.
                for articulation in notes.iter().filter_map(|content| match content {
                    NoteContent::Fretted(note) => note.articulation(),
                    _ => None,
                }) {
                    if vibrato.is_some() && articulation.requires_playable_stop() {
                        return Err(Error::Invalid("placed tremolo-bar articulation"));
                    }
                    if articulation
                        .tremolo_interval()
                        .is_some_and(|interval| value.length().value() <= interval)
                    {
                        return Err(Error::Invalid("placed tremolo picking duration"));
                    }
                }
                // A retained marked placement must describe an eligible attack.
                // Live submission lets the core return the typed refusal.
                if vibrato.is_some() {
                    let mut sounding = false;
                    for content in &notes {
                        let NoteContent::Fretted(note) = content else {
                            return Err(Error::Invalid("placed tremolo-bar vibrato"));
                        };
                        sounding |= note.articulation() != Some(FrettedArticulation::Dead);
                    }
                    if !sounding {
                        return Err(Error::Invalid("placed tremolo-bar vibrato"));
                    }
                }
                if (pick_stroke.is_some() || beat_text.is_some())
                    && (notes.is_empty()
                        || notes
                            .iter()
                            .any(|content| !matches!(content, NoteContent::Fretted(_))))
                {
                    return Err(Error::Invalid(if pick_stroke.is_some() {
                        "placed pick stroke"
                    } else {
                        "placed beat text"
                    }));
                }
                Edit::PlaceEvent {
                    voice,
                    measure,
                    offset,
                    value,
                    notes,
                    tremolo_bar_vibrato: vibrato,
                    pick_stroke,
                    beat_text,
                }
            }
            Self::AddTie(from, to) => Edit::AddTie {
                from: from.into_reference()?,
                to: to.into_reference()?,
            },
            Self::RemoveTie(from, to) => Edit::RemoveTie {
                from: NoteId::from_bytes(from.0)?,
                to: NoteId::from_bytes(to.0)?,
            },
            Self::SetTransition(from, to, kind) => Edit::SetTransition {
                from: from.into_reference()?,
                to: to.into_reference()?,
                kind: kind.into(),
            },
            Self::SetClef(staff, position, clef) => Edit::SetClef {
                staff: StaffId::from_bytes(staff.0)?,
                position: position.into_position()?,
                clef: clef.into(),
            },
            Self::RemoveClef(staff, position) => Edit::RemoveClef {
                staff: StaffId::from_bytes(staff.0)?,
                position: position.into_position()?,
            },
            Self::SetWrittenKey(staff, measure, key) => Edit::SetWrittenKey {
                staff: StaffId::from_bytes(staff.0)?,
                measure: MeasureId::from_bytes(measure.0)?,
                key: KeySignature::new(key)?,
            },
            Self::RemoveWrittenKey(staff, measure) => Edit::RemoveWrittenKey {
                staff: StaffId::from_bytes(staff.0)?,
                measure: MeasureId::from_bytes(measure.0)?,
            },
            Self::SetDynamic(staff, position, voice, dynamic) => Edit::SetDynamic {
                staff: StaffId::from_bytes(staff.0)?,
                position: position.into_position()?,
                voice: voice.map(VoiceNumber::new).transpose()?,
                dynamic: dynamic.into(),
            },
            Self::RemoveDynamic(staff, position, voice) => Edit::RemoveDynamic {
                staff: StaffId::from_bytes(staff.0)?,
                position: position.into_position()?,
                voice: voice.map(VoiceNumber::new).transpose()?,
            },
        })
    }
}

fn supported_meter_change(meter: TimeSignature) -> bool {
    matches!(
        (meter.numerator(), meter.denominator()),
        (2..=4, 4) | (6 | 9 | 12, 8)
    )
}

fn validate_edits(edits: &[Edit]) -> Result<(), Error> {
    if edits.len() > MAX_BATCH {
        return Err(Error::Limit("edit batch"));
    }
    let mut identities = 0;
    for (index, edit) in edits.iter().enumerate() {
        let issued = match edit {
            Edit::AddPart { instrument } => {
                validate_single_structure_edit(edits)?;
                validate_new_guitar(instrument)?;
                2
            }
            Edit::AddVoice { voice, .. } => {
                validate_single_structure_edit(edits)?;
                if !(2..=4).contains(&voice.get()) {
                    return Err(Error::Invalid("new guitar voice number"));
                }
                0
            }
            Edit::DeletePart { .. } | Edit::MovePart { .. } => {
                validate_single_structure_edit(edits)?;
                0
            }
            Edit::SetMeter { meter, .. } if !supported_meter_change(*meter) => {
                return Err(Error::Invalid("meter change signature"));
            }
            Edit::SetRepeatSection { replace, section } => {
                if edits.len() != 1 {
                    return Err(Error::Invalid("repeat section edit must stand alone"));
                }
                if replace.is_none() && section.is_none() {
                    return Err(Error::Invalid("empty repeat section edit"));
                }
                0
            }
            Edit::InsertNote { .. } => 2,
            Edit::InsertRest { .. }
            | Edit::AddChordTone { .. }
            | Edit::InsertMeasure { .. }
            | Edit::InsertOpeningMeasure { .. } => 1,
            Edit::PlaceEvent { measure, notes, .. } => {
                if notes.len() > MAX_PLACED_TONES {
                    return Err(Error::Limit("placed chord tones"));
                }
                if let MeasureRef::Inserted(source) = *measure
                    && !matches!(
                        edits[..index].get(source),
                        Some(Edit::InsertMeasure { .. } | Edit::InsertOpeningMeasure { .. })
                    )
                {
                    return Err(Error::Invalid("inserted measure reference"));
                }
                1 + notes.len()
            }
            Edit::AddTie { from, to } | Edit::SetTransition { from, to, .. } => {
                validate_note_reference(*from, &edits[..index])?;
                validate_note_reference(*to, &edits[..index])?;
                0
            }
            _ => 0,
        };
        identities += issued;
        if identities > MAX_ASSIGNED {
            return Err(Error::Limit("edit assigned identities"));
        }
    }
    Ok(())
}

fn validate_single_structure_edit(edits: &[Edit]) -> Result<(), Error> {
    if edits.len() != 1 {
        return Err(Error::Invalid("guitar structure edit must stand alone"));
    }
    Ok(())
}

fn validate_note_reference(reference: NoteRef, preceding: &[Edit]) -> Result<(), Error> {
    match reference {
        NoteRef::Existing(_) => Ok(()),
        NoteRef::Inserted(command) => {
            if matches!(
                preceding.get(command),
                Some(Edit::InsertNote { .. } | Edit::AddChordTone { .. })
            ) {
                Ok(())
            } else {
                Err(Error::Invalid("inserted note reference"))
            }
        }
        NoteRef::Placed { command, tone } => {
            if matches!(preceding.get(command), Some(Edit::PlaceEvent { notes, .. }) if tone < notes.len())
            {
                Ok(())
            } else {
                Err(Error::Invalid("placed tone reference"))
            }
        }
    }
}

fn validate_assignments(intent: &Intent, assigned: &[Assigned]) -> Result<(), Error> {
    let mismatch = || Error::Invalid("edit receipt assignments");
    let edits = match intent {
        Intent::Edit(edits) => edits.as_slice(),
        Intent::RetuneElectric { .. } | Intent::RetuneSetup { .. } | Intent::Restore(_) => &[],
        _ => return Err(mismatch()),
    };
    let mut assigned = assigned.iter().copied();
    let mut previous = [0; 16];
    let mut issued = |id| {
        if id <= previous {
            return Err(mismatch());
        }
        previous = id;
        Ok(())
    };
    for edit in edits {
        match edit {
            Edit::AddPart { .. } => {
                let (Some(Assigned::Part(part)), Some(Assigned::Staff(staff))) =
                    (assigned.next(), assigned.next())
                else {
                    return Err(mismatch());
                };
                if u128::from_be_bytes(part.to_bytes()).checked_add(1)
                    != Some(u128::from_be_bytes(staff.to_bytes()))
                {
                    return Err(mismatch());
                }
                issued(part.to_bytes())?;
                issued(staff.to_bytes())?;
            }
            Edit::InsertNote { .. } => {
                let Some(Assigned::Note(event, note)) = assigned.next() else {
                    return Err(mismatch());
                };
                issued(event.to_bytes())?;
                issued(note.to_bytes())?;
            }
            Edit::InsertRest { .. } => {
                let Some(Assigned::Rest(event)) = assigned.next() else {
                    return Err(mismatch());
                };
                issued(event.to_bytes())?;
            }
            Edit::AddChordTone { event: target, .. } => {
                let Some(Assigned::ChordTone(event, note)) = assigned.next() else {
                    return Err(mismatch());
                };
                if event != *target {
                    return Err(mismatch());
                }
                issued(note.to_bytes())?;
            }
            Edit::InsertMeasure { .. } | Edit::InsertOpeningMeasure { .. } => {
                let Some(Assigned::Measure(measure)) = assigned.next() else {
                    return Err(mismatch());
                };
                issued(measure.to_bytes())?;
            }
            Edit::PlaceEvent { notes, .. } => {
                let Some(Assigned::PlacedEvent(event)) = assigned.next() else {
                    return Err(mismatch());
                };
                issued(event.to_bytes())?;
                for _ in notes {
                    let Some(Assigned::PlacedTone(owner, note)) = assigned.next() else {
                        return Err(mismatch());
                    };
                    if owner != event {
                        return Err(mismatch());
                    }
                    issued(note.to_bytes())?;
                }
            }
            _ => (),
        }
    }
    if assigned.next().is_some() {
        return Err(mismatch());
    }
    Ok(())
}

impl Envelope {
    pub fn encode(request: &Request) -> Result<Vec<u8>, Error> {
        let endpoint = match &request.intent {
            Intent::Edit(edits) => {
                validate_edits(edits)?;
                Endpoint::Edit(List(
                    edits
                        .iter()
                        .cloned()
                        .map(EditRecord::from_edit)
                        .collect::<Result<_, _>>()?,
                ))
            }
            Intent::RetuneElectric {
                part,
                instrument,
                policy,
            } => Endpoint::RetuneElectric(ElectricRetuneRecord::new(*part, instrument, policy)?),
            Intent::RetuneSetup {
                part,
                instrument,
                policy,
            } => Endpoint::RetuneSetup(RetuneSetupRecord::new(*part, instrument, policy)?),
            Intent::Undo => Endpoint::Undo,
            Intent::Redo => Endpoint::Redo,
            Intent::Restore(version) => Endpoint::Restore((*version).into()),
            Intent::Save(digest) => Endpoint::Save(Hex(*digest)),
            Intent::Discard(digest) => Endpoint::Discard(Hex(*digest)),
        };
        encode::<MAX_OPERATION_BYTES>(&Self {
            project: Hex(request.scope.project.to_bytes()),
            lineage: Hex(request.scope.lineage.0),
            session: Hex(request.session.to_bytes()),
            operation: Hex(request.operation.to_bytes()),
            expected: request.expected.get(),
            endpoint,
        })
    }

    fn decode(encoded: &[u8]) -> Result<Request, Error> {
        if encoded.len() > MAX_OPERATION_BYTES {
            return Err(Error::Limit("operation envelope bytes"));
        }
        let envelope: Self = serde_json::from_slice(encoded)?;
        if envelope.lineage.0 == [0; 16] {
            return Err(Error::Invalid("operation lineage"));
        }
        let request = Request {
            scope: Scope {
                project: ProjectId::from_bytes(envelope.project.0)?,
                lineage: LineageId(envelope.lineage.0),
            },
            session: SessionId::from_bytes(envelope.session.0)?,
            operation: OperationId::from_bytes(envelope.operation.0)?,
            expected: Revision::new(envelope.expected),
            intent: match envelope.endpoint {
                Endpoint::Edit(edits) => Intent::Edit(
                    edits
                        .0
                        .into_iter()
                        .map(EditRecord::into_edit)
                        .collect::<Result<_, _>>()?,
                ),
                Endpoint::RetuneElectric(retune) => retune.into_intent()?,
                Endpoint::RetuneSetup(retune) => retune.into_intent()?,
                Endpoint::Undo => Intent::Undo,
                Endpoint::Redo => Intent::Redo,
                Endpoint::Restore(version) => Intent::Restore(version.into_version()?),
                Endpoint::Save(digest) => Intent::Save(digest.0),
                Endpoint::Discard(digest) => Intent::Discard(digest.0),
            },
        };
        if Self::encode(&request)? != encoded {
            return Err(Error::Invalid("noncanonical operation envelope"));
        }
        Ok(request)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResultRecord {
    revision: u64,
    generation: i64,
    effect: EffectRecord,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum EffectRecord {
    Unchanged,
    Edited(Id, List<AssignedRecord, MAX_ASSIGNED>),
    Undone(Id, Id),
    Redone(Id, Id),
    Saved(VersionWire),
    Discarded,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum AssignedRecord {
    Part(Id),
    Staff(Id),
    Note(Id, Id),
    Rest(Id),
    ChordTone(Id, Id),
    Measure(Id),
    PlacedEvent(Id),
    PlacedTone(Id, Id),
}

impl From<Assigned> for AssignedRecord {
    fn from(assigned: Assigned) -> Self {
        match assigned {
            Assigned::Part(part) => Self::Part(Hex(part.to_bytes())),
            Assigned::Staff(staff) => Self::Staff(Hex(staff.to_bytes())),
            Assigned::Note(event, note) => Self::Note(Hex(event.to_bytes()), Hex(note.to_bytes())),
            Assigned::Rest(event) => Self::Rest(Hex(event.to_bytes())),
            Assigned::ChordTone(event, note) => {
                Self::ChordTone(Hex(event.to_bytes()), Hex(note.to_bytes()))
            }
            Assigned::Measure(measure) => Self::Measure(Hex(measure.to_bytes())),
            Assigned::PlacedEvent(event) => Self::PlacedEvent(Hex(event.to_bytes())),
            Assigned::PlacedTone(event, note) => {
                Self::PlacedTone(Hex(event.to_bytes()), Hex(note.to_bytes()))
            }
        }
    }
}

impl AssignedRecord {
    fn into_assigned(self) -> Result<Assigned, Error> {
        Ok(match self {
            Self::Part(part) => Assigned::Part(PartId::from_bytes(part.0)?),
            Self::Staff(staff) => Assigned::Staff(StaffId::from_bytes(staff.0)?),
            Self::Note(event, note) => {
                Assigned::Note(EventId::from_bytes(event.0)?, NoteId::from_bytes(note.0)?)
            }
            Self::Rest(event) => Assigned::Rest(EventId::from_bytes(event.0)?),
            Self::ChordTone(event, note) => {
                Assigned::ChordTone(EventId::from_bytes(event.0)?, NoteId::from_bytes(note.0)?)
            }
            Self::Measure(measure) => Assigned::Measure(MeasureId::from_bytes(measure.0)?),
            Self::PlacedEvent(event) => Assigned::PlacedEvent(EventId::from_bytes(event.0)?),
            Self::PlacedTone(event, note) => {
                Assigned::PlacedTone(EventId::from_bytes(event.0)?, NoteId::from_bytes(note.0)?)
            }
        })
    }
}

pub(crate) struct Recorded {
    pub envelope: Vec<u8>,
    pub result: Vec<u8>,
    pub checksum: Digest,
}

impl Recorded {
    pub fn new(envelope: Vec<u8>, receipt: &Receipt) -> Result<Self, Error> {
        let id = |t: &Transaction| Hex(t.id.to_bytes());
        let effect = match &receipt.effect {
            Effect::Unchanged => EffectRecord::Unchanged,
            Effect::Edited(t, assigned) => {
                if assigned.len() > MAX_ASSIGNED {
                    return Err(Error::Limit("edit receipt assignments"));
                }
                EffectRecord::Edited(
                    id(t),
                    List(assigned.iter().copied().map(Into::into).collect()),
                )
            }
            Effect::Undone(t, original) => EffectRecord::Undone(id(t), id(original)),
            Effect::Redone(t, original) => EffectRecord::Redone(id(t), id(original)),
            Effect::Saved(version) => EffectRecord::Saved((*version).into()),
            Effect::Discarded => EffectRecord::Discarded,
        };
        let result = encode::<MAX_OPERATION_BYTES>(&ResultRecord {
            revision: receipt.revision.get(),
            generation: i64::try_from(receipt.generation)
                .map_err(|_| Error::Limit("database generation"))?,
            effect,
        })?;
        let checksum = record_digest(&envelope, &result);
        Ok(Self {
            envelope,
            result,
            checksum,
        })
    }

    pub fn validate(&self) -> Result<(Request, Receipt), Error> {
        if self.envelope.len() > MAX_OPERATION_BYTES || self.result.len() > MAX_OPERATION_BYTES {
            return Err(Error::Limit("receipt bytes"));
        }
        if record_digest(&self.envelope, &self.result) != self.checksum {
            return Err(Error::Invalid("receipt checksum"));
        }
        let request = Envelope::decode(&self.envelope)?;
        let result: ResultRecord = serde_json::from_slice(&self.result)?;
        let revision = Revision::new(result.revision);
        let as_transaction = |id: Id| {
            Ok::<_, Error>(Transaction {
                session: request.session,
                id: TransactionId::from_bytes(id.0)?,
            })
        };
        let effect = match (&request.intent, result.effect) {
            (Intent::Edit(edits), EffectRecord::Edited(..)) if matches!(edits.as_slice(), [Edit::MovePart { part, before: Some(anchor) }] if part == anchor) =>
            {
                return Err(Error::Invalid("edited self-anchored part move"));
            }
            // A batch cannot recreate a deleted measure or directly delete an
            // identity it just issued. Removing a placed event with its
            // containing measure still changes the grid.
            (Intent::Edit(edits), EffectRecord::Unchanged)
                if edits.iter().any(|edit| {
                    matches!(
                        edit,
                        Edit::InsertMeasure { .. }
                            | Edit::InsertOpeningMeasure { .. }
                            | Edit::DeleteMeasure { .. }
                            | Edit::PlaceEvent { .. }
                            | Edit::AddPart { .. }
                            | Edit::DeletePart { .. }
                            | Edit::AddVoice { .. }
                    )
                }) =>
            {
                return Err(Error::Invalid("unchanged structural edit receipt"));
            }
            (
                Intent::RetuneElectric {
                    policy: RetunePolicy::PreservePitches { choices },
                    ..
                },
                EffectRecord::Unchanged,
            ) if !choices.is_empty() => {
                return Err(Error::Invalid("unchanged electric retune with choices"));
            }
            (
                Intent::RetuneSetup {
                    policy: RetunePolicy::PreservePitches { choices },
                    ..
                },
                EffectRecord::Unchanged,
            ) if !choices.is_empty() => {
                return Err(Error::Invalid("unchanged guitar setup with choices"));
            }
            (
                Intent::Edit(_)
                | Intent::RetuneElectric { .. }
                | Intent::RetuneSetup { .. }
                | Intent::Restore(_),
                EffectRecord::Unchanged,
            ) => Effect::Unchanged,
            (
                Intent::Edit(_)
                | Intent::RetuneElectric { .. }
                | Intent::RetuneSetup { .. }
                | Intent::Restore(_),
                EffectRecord::Edited(id, assigned),
            ) => {
                let assigned: Vec<_> = assigned
                    .0
                    .into_iter()
                    .map(AssignedRecord::into_assigned)
                    .collect::<Result<_, _>>()?;
                validate_assignments(&request.intent, &assigned)?;
                Effect::Edited(as_transaction(id)?, assigned)
            }
            (Intent::Undo, EffectRecord::Undone(id, original)) => {
                Effect::Undone(as_transaction(id)?, as_transaction(original)?)
            }
            (Intent::Redo, EffectRecord::Redone(id, original)) => {
                Effect::Redone(as_transaction(id)?, as_transaction(original)?)
            }
            (Intent::Save(_), EffectRecord::Saved(version)) => {
                let version = version.into_version()?;
                if version.lineage != request.scope.lineage
                    || version.generation != result.generation
                {
                    return Err(Error::Invalid("Save receipt version"));
                }
                Effect::Saved(version)
            }
            (Intent::Discard(_), EffectRecord::Discarded) => Effect::Discarded,
            _ => return Err(Error::Invalid("receipt endpoint mismatch")),
        };
        let changed = matches!(
            effect,
            Effect::Edited(..) | Effect::Undone(..) | Effect::Redone(..)
        );
        if result.generation <= 0
            || request.expected.get().checked_add(u64::from(changed)) != Some(revision.get())
        {
            return Err(Error::Invalid("receipt revision or generation"));
        }
        let receipt = Receipt::at(&request, result.generation, revision, effect);
        if Self::new(self.envelope.clone(), &receipt)?.result != self.result {
            return Err(Error::Invalid("noncanonical receipt"));
        }
        Ok((request, receipt))
    }
}

fn record_digest(envelope: &[u8], result: &[u8]) -> Digest {
    // Length prefix separates the two bounded byte strings.
    let mut bytes = Vec::with_capacity(8 + envelope.len() + result.len());
    bytes.extend_from_slice(&(envelope.len() as u64).to_be_bytes());
    bytes.extend_from_slice(envelope);
    bytes.extend_from_slice(result);
    digest(&bytes)
}

impl VersionId {
    /// Returns the opaque lineage and version bytes for local persistence.
    pub fn to_bytes(self) -> [u8; 24] {
        let mut bytes = [0; 24];
        bytes[..16].copy_from_slice(&self.lineage.0);
        bytes[16..].copy_from_slice(&self.generation.to_be_bytes());
        bytes
    }

    /// Reads a version identity. Resolving it requires its originating writer.
    pub fn from_bytes(bytes: [u8; 24]) -> Result<Self, Error> {
        let (lineage, generation) = bytes.split_at(16);
        let lineage =
            <[u8; 16]>::try_from(lineage).map_err(|_| Error::Invalid("version identity"))?;
        let generation =
            <[u8; 8]>::try_from(generation).map_err(|_| Error::Invalid("version identity"))?;
        VersionWire(Hex(lineage), i64::from_be_bytes(generation)).into_version()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Writer, fixture};

    fn request(edits: Vec<Edit>) -> Request {
        Request {
            scope: Scope {
                project: ProjectId::new(1).unwrap(),
                lineage: LineageId([2; 16]),
            },
            session: SessionId::new(3).unwrap(),
            operation: OperationId::new(4).unwrap(),
            expected: Revision::INITIAL,
            intent: Intent::Edit(edits),
        }
    }

    #[test]
    fn repeat_edit_records_only_named_boundaries_and_stands_alone() {
        let start = fixture::bar(1);
        let end = fixture::bar(16);
        let counted = RepeatSection {
            start,
            kind: RepeatSectionKind::Counted {
                end,
                times: RepeatCount::new(255).unwrap(),
            },
        };
        let create = Edit::SetRepeatSection {
            replace: None,
            section: Some(counted),
        };
        let replace = Edit::SetRepeatSection {
            replace: Some(start),
            section: Some(RepeatSection {
                start,
                kind: RepeatSectionKind::Alternate {
                    first: fixture::bar(2),
                    second: fixture::bar(3),
                    last: fixture::bar(4),
                },
            }),
        };
        let clear = Edit::SetRepeatSection {
            replace: Some(start),
            section: None,
        };
        for edit in [&create, &replace, &clear] {
            assert_eq!(Edit::try_from(&Command::from(edit.clone())).unwrap(), *edit);
            let request = request(vec![edit.clone()]);
            let bytes = request.to_bytes().unwrap();
            assert!(bytes.len() < 512);
            assert_eq!(Request::from_bytes(&bytes).unwrap(), request);
        }

        let wire = String::from_utf8(request(vec![create.clone()]).to_bytes().unwrap()).unwrap();
        let (prefix, edits) = wire.split_once(r#""edit":"#).unwrap();
        let start = fixture::hex(&start.to_bytes());
        let end = fixture::hex(&end.to_bytes());
        assert_eq!(
            edits,
            format!(
                r#"[{{"set_repeat_section":{{"section":{{"kind":"counted","start":"{start}","end":"{end}","times":255}}}}}}]}}}}"#
            )
        );
        let load =
            |edits: &str| Request::from_bytes(format!(r#"{prefix}"edit":{edits}}}}}"#).as_bytes());
        let edit = edits
            .strip_suffix("]}}")
            .unwrap()
            .strip_prefix('[')
            .unwrap();
        for bad in [
            edit.replace(r#""section":"#, r#""replace":null,"section":"#),
            edit.replace(r#""section":"#, r#""extra":true,"section":"#),
            edit.replace(r#""section":"#, r#""section":null,"section":"#),
            r#"{"set_repeat_section":{"section":null}}"#.into(),
            r#"{"set_repeat_section":[null,null]}"#.into(),
        ] {
            assert!(
                matches!(load(&format!("[{bad}]")), Err(Error::Json(_))),
                "{bad}"
            );
        }
        assert!(matches!(
            load(&format!("[{edit},{edit}]")),
            Err(Error::Invalid("repeat section edit must stand alone"))
        ));
        assert!(matches!(
            request(vec![create, clear]).to_bytes(),
            Err(Error::Invalid("repeat section edit must stand alone"))
        ));
        assert!(matches!(
            load(r#"[{"set_repeat_section":{}}]"#),
            Err(Error::Invalid("empty repeat section edit"))
        ));
        assert!(matches!(
            load(&format!(
                "[{}]",
                edit.replace(r#""times":255"#, r#""times":1"#)
            )),
            Err(Error::Value(ValueError::InvalidRepeatCount(1)))
        ));
    }

    #[test]
    fn bass_add_receipt_requires_one_new_part_and_its_consecutive_staff() {
        let add = request(vec![Edit::AddPart {
            instrument: FrettedInstrument::standard_bass(Capo::NONE).unwrap(),
        }]);
        let bytes = add.to_bytes().unwrap();
        let transaction = Transaction {
            session: add.session,
            id: TransactionId::new(1).unwrap(),
        };
        let part = Assigned::Part(PartId::new(9).unwrap());
        let staff = Assigned::Staff(StaffId::new(10).unwrap());
        let receipt = |effect| Receipt::at(&add, 2, Revision::new(1), effect);
        let correct = receipt(Effect::Edited(transaction, vec![part, staff]));
        assert_eq!(
            Recorded::new(bytes.clone(), &correct)
                .unwrap()
                .validate()
                .unwrap(),
            (add.clone(), correct)
        );
        for assigned in [
            vec![staff, part],
            vec![part],
            vec![part, Assigned::Staff(StaffId::new(11).unwrap())],
        ] {
            let incorrect = receipt(Effect::Edited(transaction, assigned));
            assert!(matches!(
                Recorded::new(bytes.clone(), &incorrect).unwrap().validate(),
                Err(Error::Invalid("edit receipt assignments"))
            ));
        }
    }

    #[test]
    fn guitar_structure_receipts_require_the_exact_shape_and_consecutive_assignments() {
        let instrument = FrettedInstrument::standard_guitar(Capo::NONE).unwrap();
        let add = request(vec![Edit::AddPart { instrument }]);
        let wire = String::from_utf8(add.to_bytes().unwrap()).unwrap();
        let transaction = Transaction {
            session: add.session,
            id: TransactionId::new(1).unwrap(),
        };
        let part = |value| Assigned::Part(PartId::new(value).unwrap());
        let staff = |value| Assigned::Staff(StaffId::new(value).unwrap());
        let correct = [part(9), staff(10)];
        let edited = Receipt::at(
            &add,
            2,
            Revision::new(1),
            Effect::Edited(transaction, correct.to_vec()),
        );
        assert_eq!(
            Recorded::new(wire.as_bytes().to_vec(), &edited)
                .unwrap()
                .validate()
                .unwrap(),
            (add.clone(), edited.clone())
        );

        for assignments in [
            vec![],
            vec![part(9)],
            vec![staff(9), part(10)],
            vec![part(9), staff(9)],
            vec![part(10), staff(9)],
            vec![part(9), staff(11)],
            vec![part(u128::MAX), staff(1)],
            vec![part(9), staff(10), staff(11)],
        ] {
            let forged = Receipt::at(
                &add,
                2,
                Revision::new(1),
                Effect::Edited(transaction, assignments),
            );
            assert!(matches!(
                Recorded::new(wire.as_bytes().to_vec(), &forged)
                    .unwrap()
                    .validate(),
                Err(Error::Invalid("edit receipt assignments"))
            ));
        }
        let mut record = Recorded::new(wire.as_bytes().to_vec(), &edited).unwrap();
        let result = String::from_utf8(record.result).unwrap();
        record.result = result
            .replace(
                r#""part":"00000000000000000000000000000009""#,
                r#""part":"00000000000000000000000000000000""#,
            )
            .into_bytes();
        assert_ne!(record.result, result.as_bytes());
        record.checksum = record_digest(&record.envelope, &record.result);
        assert!(matches!(
            record.validate(),
            Err(Error::Value(ValueError::NilIdentity))
        ));

        for (old, bad) in [
            (r#""highest":22"#, r#""highest":24"#),
            (r#""highest":22"#, r#""highest":22,"voices":1"#),
            (r#""highest":22"#, r#""highest":22,"highest":22"#),
            (r#""capo":0"#, r#""capo":1"#),
            (r#""transpose":[-7,-12]"#, r#""transpose":[0,0]"#),
            (r#""e","natural",4"#, r#""e","flat",4"#),
            (r#""add_part":{"fretted""#, r#""add_part":{"piano""#),
        ] {
            let forged = wire.replacen(old, bad, 1);
            assert_ne!(forged, wire);
            let error = Recorded::new(forged.into_bytes(), &edited)
                .unwrap()
                .validate()
                .unwrap_err();
            assert!(!matches!(error, Error::Invalid("receipt checksum")));
        }

        let existing = PartId::new(5).unwrap();
        let deleted = request(vec![Edit::DeletePart { part: existing }]);
        let voice = request(vec![Edit::AddVoice {
            staff: StaffId::new(6).unwrap(),
            voice: VoiceNumber::new(4).unwrap(),
        }]);
        for intent in [&add, &deleted, &voice] {
            let unchanged = Receipt::at(intent, 2, Revision::INITIAL, Effect::Unchanged);
            assert!(matches!(
                Recorded::new(intent.to_bytes().unwrap(), &unchanged)
                    .unwrap()
                    .validate(),
                Err(Error::Invalid("unchanged structural edit receipt"))
            ));
        }
        let bad_revision = Receipt::at(
            &add,
            2,
            Revision::new(2),
            Effect::Edited(transaction, correct.to_vec()),
        );
        assert!(matches!(
            Recorded::new(add.to_bytes().unwrap(), &bad_revision)
                .unwrap()
                .validate(),
            Err(Error::Invalid("receipt revision or generation"))
        ));

        let self_anchor = request(vec![Edit::MovePart {
            part: existing,
            before: Some(existing),
        }]);
        let moved = Receipt::at(
            &self_anchor,
            2,
            Revision::new(1),
            Effect::Edited(transaction, vec![]),
        );
        assert!(matches!(
            Recorded::new(self_anchor.to_bytes().unwrap(), &moved)
                .unwrap()
                .validate(),
            Err(Error::Invalid("edited self-anchored part move"))
        ));
        let append = request(vec![Edit::MovePart {
            part: existing,
            before: None,
        }]);
        let appended = Receipt::at(&append, 2, Revision::INITIAL, Effect::Unchanged);
        let wire = String::from_utf8(append.to_bytes().unwrap()).unwrap();
        assert_eq!(
            Recorded::new(wire.as_bytes().to_vec(), &appended)
                .unwrap()
                .validate()
                .unwrap(),
            (append, appended.clone())
        );
        for bad in [
            "",
            ",null",
            ",[\"append\"]",
            ",\"append\",null",
            ",{\"before\":null}",
        ] {
            let forged = wire.replacen(",\"append\"", bad, 1);
            assert_ne!(forged, wire);
            let error = Recorded::new(forged.into_bytes(), &appended)
                .unwrap()
                .validate()
                .unwrap_err();
            assert!(!matches!(error, Error::Invalid("receipt checksum")));
        }
    }

    #[test]
    fn a_setup_target_has_one_envelope_and_setup_receipts_are_strict() {
        let electric = |capo| {
            FrettedInstrument::electric_guitar(
                Tuning::standard_guitar(),
                Fret::new(24),
                Capo::at_fret(capo),
                Transposition::OCTAVE_DOWN,
            )
            .unwrap()
        };
        let mut request = request(vec![]);
        let part = PartId::new(5).unwrap();
        let policy = RetunePolicy::PreservePitches {
            choices: vec![RetuneChoice {
                note: NoteId::new(7).unwrap(),
                string: StringNumber::new(2).unwrap(),
            }],
        };
        request.intent = Intent::RetuneSetup {
            part,
            instrument: electric(2),
            policy: policy.clone(),
        };
        let setup = String::from_utf8(request.to_bytes().unwrap()).unwrap();
        let transaction = Transaction {
            session: request.session,
            id: TransactionId::new(1).unwrap(),
        };
        let edited = Receipt::at(
            &request,
            2,
            Revision::new(1),
            Effect::Edited(transaction, vec![]),
        );
        let record = |wire: &str, receipt: &Receipt| {
            Recorded::new(wire.as_bytes().to_vec(), receipt).unwrap()
        };
        assert_eq!(
            record(&setup, &edited).validate().unwrap(),
            (request.clone(), edited.clone())
        );
        let unchanged = Receipt::at(&request, 2, Revision::INITIAL, Effect::Unchanged);
        assert!(matches!(
            record(&setup, &unchanged).validate(),
            Err(Error::Invalid("unchanged guitar setup with choices"))
        ));

        let legacy_target_in_setup = setup.replacen(r#""capo":2"#, r#""capo":0"#, 1);
        assert!(matches!(
            record(&legacy_target_in_setup, &edited).validate(),
            Err(Error::Invalid("guitar setup target"))
        ));
        request.intent = Intent::RetuneElectric {
            part,
            instrument: electric(0),
            policy,
        };
        let legacy = String::from_utf8(request.to_bytes().unwrap()).unwrap();
        assert_eq!(
            record(&legacy, &edited).validate().unwrap(),
            (request, edited.clone())
        );
        let capo_in_legacy = legacy.replacen(r#""capo":0"#, r#""capo":2"#, 1);
        assert!(matches!(
            record(&capo_in_legacy, &edited).validate(),
            Err(Error::Invalid("electric retune target"))
        ));

        for (old, bad) in [
            (r#""capo":2"#, r#""capo":2,"extra":false"#),
            (r#""capo":2"#, r#""capo":2,"capo":2"#),
            (r#""capo":2"#, r#""capo":25"#),
            (r#""highest":24"#, r#""highest":25"#),
            (
                r#""instrument":{"electric_guitar""#,
                r#""instrument":{"piano""#,
            ),
            (
                r#""policy":{"preserve_pitches""#,
                r#""policy":{"preserve_frets":0,"preserve_pitches""#,
            ),
            (r#"",2]]"#, r#"",2,3]]"#),
            (
                r#""endpoint":{"retune_setup""#,
                r#""endpoint":{"edit":[],"retune_setup""#,
            ),
        ] {
            let forged = setup.replacen(old, bad, 1);
            assert_ne!(forged, setup);
            let error = record(&forged, &edited).validate().unwrap_err();
            assert!(!matches!(error, Error::Invalid("receipt checksum")));
        }
    }

    #[test]
    fn a_post_allocation_guitar_refusal_durably_retires_both_ids() {
        use crate::codec::{MAX_SNAPSHOT, Snapshot};

        let measure = MeasureId::new(1).unwrap();
        let staff = StaffId::new(2).unwrap();
        let voice = VoiceNumber::new(1).unwrap();
        let guitar = FrettedInstrument::standard_guitar(Capo::NONE).unwrap();
        let length = OrdinaryLength::new(Rational::new(70_000, 1).unwrap()).unwrap();
        let timeline = Timeline::new([Measure::new(measure, length)]).unwrap();
        let make = |count: i64| {
            let events = (0..count).map(|quarter| {
                let offset = LocalOffset::new(Rational::new(quarter, 1).unwrap()).unwrap();
                Event::rest(
                    EventId::new(u128::try_from(quarter).unwrap() + 100).unwrap(),
                    MeasurePosition::new(measure, offset),
                    fixture::quarter(),
                )
                .unwrap()
            });
            let part = Part::new(
                PartId::new(3).unwrap(),
                InstrumentAssignment::Fretted(guitar.clone()),
                [Staff::new(staff, [Voice::new(voice, events).unwrap()]).unwrap()],
            )
            .unwrap();
            Project::new(
                ProjectId::new(1).unwrap(),
                timeline.clone(),
                Some(Score::new([part]).unwrap()),
            )
            .unwrap()
        };
        // Fixed-width serial IDs and equal-width offsets make these size steps constant.
        let first = Snapshot::new(make(10_000)).unwrap().payload.len();
        let second = Snapshot::new(make(10_001)).unwrap().payload.len();
        let fits = 10_000 + i64::try_from((MAX_SNAPSHOT - first) / (second - first)).unwrap();
        let path = fixture::TempProject::new().unwrap();
        let initial = make(fits - 1);
        let initial_mark = u128::from_be_bytes(initial.identity_watermark());
        let mut writer = Writer::create(path.path(), initial.clone(), &[]).unwrap();
        fixture::save(&mut writer, 1);
        let new_voice = writer.request(
            fixture::op(2),
            Intent::Edit(vec![Edit::AddVoice {
                staff,
                voice: VoiceNumber::new(4).unwrap(),
            }]),
        );
        writer.submit(&new_voice).unwrap();
        writer
            .submit(&writer.request(fixture::op(3), Intent::Undo))
            .unwrap();
        let add = Intent::Edit(vec![Edit::AddPart { instrument: guitar }]);
        let over = writer.request(fixture::op(4), add.clone());
        let revision = writer.current().unwrap().revision();
        let generation = writer.generation();
        assert!(matches!(
            writer.submit(&over),
            Err(Error::Limit("record bytes"))
        ));
        assert!(writer.lookup(&over).unwrap().is_none());
        assert_eq!(writer.current(), Some(&initial));
        assert_eq!(writer.current().unwrap().revision(), revision);
        assert_eq!(writer.generation(), generation + 1);
        assert_eq!(writer.history(), (0, 1));
        let retired = (initial_mark + 2).to_be_bytes();
        assert_eq!(writer.current().unwrap().identity_watermark(), retired);
        writer.close_clean().unwrap();

        let mut writer = Writer::open(path.path()).unwrap();
        assert!(writer.lookup(&over).unwrap().is_none());
        assert_eq!(writer.current().unwrap().identity_watermark(), retired);
        assert_eq!(writer.history(), (0, 0));
        let edits = (100..105)
            .map(|id| Edit::DeleteEvent {
                event: EventId::new(id).unwrap(),
            })
            .collect();
        writer
            .submit(&writer.request(fixture::op(5), Intent::Edit(edits)))
            .unwrap();
        let accepted = writer.submit(&writer.request(fixture::op(6), add)).unwrap();
        let Effect::Edited(_, ids) = accepted.effect else {
            panic!("the smaller score has room for a new guitar");
        };
        assert_eq!(
            ids,
            [
                Assigned::Part(PartId::new(initial_mark + 3).unwrap()),
                Assigned::Staff(StaffId::new(initial_mark + 4).unwrap())
            ]
        );
    }

    #[test]
    fn electric_retune_receipts_reject_malformed_records_after_checksum_validation() {
        let mut request = request(vec![]);
        let part = PartId::new(5).unwrap();
        let instrument = FrettedInstrument::electric_guitar(
            Tuning::standard_guitar(),
            Fret::new(24),
            Capo::NONE,
            Transposition::OCTAVE_DOWN,
        )
        .unwrap();
        request.intent = Intent::RetuneElectric {
            part,
            instrument: instrument.clone(),
            policy: RetunePolicy::PreserveFrets {
                fallback_key: KeySignature::new(0).unwrap(),
            },
        };
        let transaction = Transaction {
            session: request.session,
            id: TransactionId::new(1).unwrap(),
        };
        let edited = Receipt::at(
            &request,
            2,
            Revision::new(1),
            Effect::Edited(transaction, vec![]),
        );
        let wire = String::from_utf8(request.to_bytes().unwrap()).unwrap();
        let record = |wire: &str, receipt: &Receipt| {
            Recorded::new(wire.as_bytes().to_vec(), receipt).unwrap()
        };
        assert_eq!(
            record(&wire, &edited).validate().unwrap(),
            (request.clone(), edited.clone())
        );
        let note = "00000000000000000000000000000009";
        let choice = format!(r#"["{note}",2]"#);
        let too_many = std::iter::repeat_n(choice.as_str(), MAX_RETUNE_CHOICES + 1)
            .collect::<Vec<_>>()
            .join(",");
        let preserve = r#""policy":{"preserve_frets":0}"#;
        for (old, bad) in [
            (r#""highest":24"#, r#""highest":22"#),
            (r#""highest":24"#, r#""highest":25"#),
            (r#""capo":0"#, r#""capo":1"#),
            (r#""capo":0"#, r#""capo":0,"capo":0"#),
            (r#""capo":0"#, r#""capo":0,"strings":6"#),
            (r#""transpose":[-7,-12]"#, r#""transpose":[0,0]"#),
            (r#"["e","natural",4],"#, ""),
            (r#"["e","natural",4]"#, r#"["a","natural",6]"#),
            (r#"["e","natural",4]"#, r#"["c","flat",-1]"#),
            (r#"["e","natural",4]"#, r#"["e","double_sharp",4]"#),
            (preserve, r#""policy":{"preserve_frets":1}"#),
            (
                preserve,
                r#""policy":{"preserve_frets":0,"preserve_pitches":[]}"#,
            ),
            (
                preserve,
                r#""policy":{"preserve_pitches":[["00000000000000000000000000000000",1]]}"#,
            ),
            (
                preserve,
                r#""policy":{"preserve_pitches":[["00000000000000000000000000000009",0]]}"#,
            ),
            (
                preserve,
                r#""policy":{"preserve_pitches":[["00000000000000000000000000000009",7]]}"#,
            ),
            (
                preserve,
                r#""policy":{"preserve_pitches":[["00000000000000000000000000000009",2,3]]}"#,
            ),
            (
                preserve,
                &format!(r#""policy":{{"preserve_pitches":[{choice},{choice}]}}"#),
            ),
            (
                preserve,
                &format!(r#""policy":{{"preserve_pitches":[{too_many}]}}"#),
            ),
            (
                r#""endpoint":{"retune_electric""#,
                r#""endpoint":{"edit":[],"retune_electric""#,
            ),
        ] {
            assert!(wire.contains(old));
            let bad_wire = wire.replacen(old, bad, 1);
            let error = record(&bad_wire, &edited).validate().unwrap_err();
            assert!(
                !matches!(error, Error::Invalid("receipt checksum")),
                "{error}"
            );
        }

        for effect in [
            Effect::Undone(transaction, transaction),
            Effect::Edited(transaction, vec![Assigned::Rest(EventId::new(10).unwrap())]),
        ] {
            let bad = Receipt::at(&request, 2, Revision::new(1), effect);
            assert!(record(&wire, &bad).validate().is_err());
        }

        let choices = (1..=MAX_RETUNE_CHOICES as u128)
            .rev()
            .map(|id| RetuneChoice {
                note: NoteId::new(id).unwrap(),
                string: StringNumber::new(2).unwrap(),
            })
            .collect();
        request.intent = Intent::RetuneElectric {
            part,
            instrument,
            policy: RetunePolicy::PreservePitches { choices },
        };
        let bytes = request.to_bytes().unwrap();
        assert!(bytes.len() < MAX_OPERATION_BYTES);
        let record = Recorded::new(bytes.clone(), &edited).unwrap();
        assert_eq!(record.validate().unwrap(), (request.clone(), edited));
        let unchanged = Receipt::at(&request, 2, Revision::INITIAL, Effect::Unchanged);
        assert!(matches!(
            Recorded::new(bytes, &unchanged).unwrap().validate(),
            Err(Error::Invalid("unchanged electric retune with choices"))
        ));
    }

    #[test]
    fn legacy_generic_fret_edit_keeps_its_canonical_bytes_and_report_action() {
        let request = request(vec![Edit::ChangeFret {
            note: NoteId::new(6).unwrap(),
            fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(22)),
            key: KeySignature::new(0).unwrap(),
        }]);
        let golden = concat!(
            r#"{"project":"00000000000000000000000000000001","lineage":"02020202020202020202020202020202","#,
            r#""session":"00000000000000000000000000000003","operation":"00000000000000000000000000000004","#,
            r#""expected":0,"endpoint":{"edit":[{"change_fret":["00000000000000000000000000000006",[1,22],0]}]}}"#,
        );
        assert_eq!(Request::from_bytes(golden.as_bytes()).unwrap(), request);
        assert_eq!(request.to_bytes().unwrap(), golden.as_bytes());
        assert!(matches!(
            request.to_core().unwrap().action,
            Action::Edit {
                playability: Playability::Report,
                ..
            }
        ));
    }

    fn placed(measure: MeasureRef) -> Edit {
        let sounding = SpelledPitch::new(Step::F, Alteration::Sharp, 4).unwrap();
        let written = SpelledPitch::new(Step::G, Alteration::Flat, 5).unwrap();
        let stop = Fingering::new(StringNumber::new(1).unwrap(), Fret::new(2));
        let tone =
            NoteContent::Fretted(FrettedNote::new(sounding, stop).with_written_override(written));
        Edit::PlaceEvent {
            voice: VoiceSlot::new(StaffId::new(6).unwrap(), VoiceNumber::new(1).unwrap()),
            measure,
            offset: LocalOffset::new(Rational::new(1, 2).unwrap()).unwrap(),
            value: WrittenValue::with_tuplet(NoteValue::Eighth, 1, TupletRatio::TRIPLET).unwrap(),
            notes: vec![tone],
            tremolo_bar_vibrato: None,
            pick_stroke: None,
            beat_text: None,
        }
    }

    #[test]
    fn tie_receipts_reject_malformed_references_even_with_a_valid_checksum() {
        let placement = placed(MeasureRef::Existing(MeasureId::new(8).unwrap()));
        let insert = Edit::InsertNote {
            voice: fixture::voice(),
            at: fixture::at(1, 0),
            value: fixture::quarter(),
            input: NoteInput::Fret {
                fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(0)),
                key: KeySignature::new(0).unwrap(),
            },
        };
        let tie = Edit::AddTie {
            from: NoteRef::Placed {
                command: 0,
                tone: 0,
            },
            to: NoteRef::Inserted(1),
        };
        let request = request(vec![placement, insert, tie]);
        let bytes = request.to_bytes().unwrap();
        let wire = std::str::from_utf8(&bytes).unwrap();
        assert!(wire.contains(r#"{"add_tie":[{"placed":[0,0]},{"inserted":1}]}"#));
        let event = EventId::new(10).unwrap();
        let assigned = vec![
            Assigned::PlacedEvent(event),
            Assigned::PlacedTone(event, NoteId::new(11).unwrap()),
            Assigned::Note(EventId::new(12).unwrap(), NoteId::new(13).unwrap()),
        ];
        let effect = Effect::Edited(
            Transaction {
                session: request.session,
                id: TransactionId::new(1).unwrap(),
            },
            assigned,
        );
        let receipt = Receipt::at(&request, 1, Revision::new(1), effect);
        assert_eq!(
            Recorded::new(bytes.clone(), &receipt)
                .unwrap()
                .validate()
                .unwrap(),
            (request, receipt.clone()),
        );
        let validate = |old, new| {
            assert!(wire.contains(old));
            let altered = wire.replacen(old, new, 1).into_bytes();
            Recorded::new(altered, &receipt).unwrap().validate()
        };
        for placed in [
            r#"{"placed":[2,0]}"#,
            r#"{"placed":[3,0]}"#,
            r#"{"placed":[1,0]}"#,
            r#"{"placed":[0,1]}"#,
        ] {
            assert!(matches!(
                validate(r#"{"placed":[0,0]}"#, placed),
                Err(Error::Invalid("placed tone reference"))
            ));
        }
        for inserted in [r#"{"inserted":0}"#, r#"{"inserted":2}"#] {
            assert!(matches!(
                validate(r#"{"inserted":1}"#, inserted),
                Err(Error::Invalid("inserted note reference"))
            ));
        }
        for bad in [
            r#"{"placed":[0,-1]}"#,
            r#"{"placed":[0,0,0]}"#,
            r#"{"placed":null}"#,
        ] {
            assert!(matches!(
                validate(r#"{"placed":[0,0]}"#, bad),
                Err(Error::Json(_))
            ));
        }
        assert!(matches!(
            validate(
                r#"{"placed":[0,0]}"#,
                r#"{"existing":"00000000000000000000000000000000"}"#
            ),
            Err(Error::Value(_)),
        ));
        assert!(matches!(
            validate(r#"[[["f","sharp",4],[1,2],["g","flat",5]]]"#, "[]"),
            Err(Error::Invalid("placed tone reference"))
        ));
    }

    #[test]
    fn transition_envelopes_require_a_known_kind_and_prior_note_references() {
        let placement = placed(MeasureRef::Existing(MeasureId::new(8).unwrap()));
        let insert = Edit::InsertNote {
            voice: fixture::voice(),
            at: fixture::at(1, 0),
            value: fixture::quarter(),
            input: NoteInput::Fret {
                fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(0)),
                key: KeySignature::new(0).unwrap(),
            },
        };
        let tie = Edit::AddTie {
            from: NoteRef::Placed {
                command: 0,
                tone: 0,
            },
            to: NoteRef::Inserted(1),
        };
        let old = r#"{"add_tie":[{"placed":[0,0]},{"inserted":1}]}"#;
        let bytes = request(vec![placement, insert, tie]).to_bytes().unwrap();
        let wire = std::str::from_utf8(&bytes).unwrap();
        assert!(wire.contains(old));
        let decode = |payload: &str| {
            let bytes = wire.replacen(old, payload, 1).into_bytes();
            Request::from_bytes(&bytes).map(|request| (request, bytes))
        };
        for kind in [
            "shift_slide",
            "legato_slide",
            "hammer_on",
            "pull_off",
            "off",
        ] {
            let (request, bytes) = decode(&format!(
                r#"{{"set_transition":[{{"placed":[0,0]}},{{"inserted":1}},"{kind}"]}}"#
            ))
            .unwrap();
            assert_eq!(request.to_bytes().unwrap(), bytes);
        }
        for malformed in [
            r#"{"set_transition":[{"placed":[0,0]},{"inserted":1}]}"#,
            r#"{"set_transition":[{"placed":[0,0]},{"inserted":1},null]}"#,
            r#"{"set_transition":[{"placed":[0,0]},{"inserted":1},"unknown"]}"#,
            r#"{"set_transition":[{"placed":[0,0]},{"inserted":1},"off","off"]}"#,
            r#"{"set_transition":[{"placed":[0,0]},{"inserted":1},"off"],"set_transition":[]}"#,
        ] {
            assert!(matches!(decode(malformed), Err(Error::Json(_))));
        }
        assert!(matches!(
            decode(r#"{"set_transition":[{"placed":[0,1]},{"inserted":1},"shift_slide"]}"#),
            Err(Error::Invalid("placed tone reference"))
        ));
        assert!(matches!(
            decode(r#"{"set_transition":[{"placed":[0,0]},{"inserted":2},"off"]}"#),
            Err(Error::Invalid("inserted note reference"))
        ));
    }

    #[test]
    fn structural_edits_cannot_have_unchanged_receipts() {
        let measure = MeasureId::new(8).unwrap();
        let insert = Edit::InsertMeasure {
            before: None,
            meter: TimeSignature::COMMON_TIME,
        };
        let delete = Edit::DeleteMeasure { measure };
        let place = placed(MeasureRef::Existing(measure));
        let mut rest = place.clone();
        let Edit::PlaceEvent { notes, .. } = &mut rest else {
            unreachable!()
        };
        notes.clear();
        let no_op = Edit::SetWrittenKey {
            staff: StaffId::new(6).unwrap(),
            measure,
            key: KeySignature::new(0).unwrap(),
        };
        let accepts_unchanged = |edits| {
            let request = request(edits);
            let receipt = Receipt::at(&request, 2, request.expected, Effect::Unchanged);
            Recorded::new(request.to_bytes().unwrap(), &receipt)
                .unwrap()
                .validate()
                .is_ok()
        };
        assert!(accepts_unchanged(vec![]));
        assert!(accepts_unchanged(vec![no_op.clone()]));
        let single = [insert.clone(), delete.clone(), place.clone(), rest]
            .map(|edit| accepts_unchanged(vec![edit]));
        assert_eq!(single, [false; 4]);
        let mixed = [
            vec![no_op, insert.clone()],
            vec![insert, placed(MeasureRef::Inserted(0))],
            vec![place, delete],
        ];
        assert_eq!(mixed.map(accepts_unchanged), [false; 3]);
    }

    #[test]
    fn durable_receipts_keep_genuine_no_ops_and_structural_results() {
        let directory = fixture::TempProject::new().unwrap();
        let fixture = fixture::Fixture::shared(120);
        let mut writer = Writer::create(
            directory.path(),
            fixture.project.clone(),
            &fixture.originals(),
        )
        .unwrap();
        let version = fixture::save(&mut writer, 1);
        let mark = Edit::SetClef {
            staff: fixture::voice().staff(),
            position: fixture::at(1, 0),
            clef: Clef::TrebleOctaveDown,
        };
        let unchanged = [
            Intent::Edit(vec![]),
            Intent::Edit(vec![Edit::ChangeDuration {
                event: fixture::g1_event(),
                value: fixture::quarter(),
            }]),
            Intent::Edit(vec![mark.clone()]),
            Intent::Restore(version),
        ];
        for (intent, operation) in unchanged.into_iter().zip(2..) {
            let request = writer.request(fixture::op(operation), intent);
            let receipt = writer.submit(&request).unwrap();
            assert_eq!(receipt.effect, Effect::Unchanged);
            assert_eq!(receipt.revision, request.expected);
            assert_eq!(writer.lookup(&request).unwrap(), Some(receipt));
        }
        assert_eq!(writer.history(), (0, 0));

        let request = writer.request(
            fixture::op(6),
            Intent::Edit(vec![
                mark,
                Edit::InsertMeasure {
                    before: None,
                    meter: TimeSignature::COMMON_TIME,
                },
            ]),
        );
        let receipt = writer.submit(&request).unwrap();
        assert_eq!(receipt.revision.get(), request.expected.get() + 1);
        let appended = writer
            .current()
            .unwrap()
            .timeline()
            .measures()
            .last()
            .unwrap()
            .id();
        assert!(matches!(
            &receipt.effect,
            Effect::Edited(_, ids) if ids == &[Assigned::Measure(appended)]
        ));
        assert_eq!(writer.lookup(&request).unwrap(), Some(receipt));
        assert_eq!(writer.history(), (1, 0));
    }

    #[test]
    fn canonical_envelope_checks_refs_values_and_exact_spelling() {
        let request = request(vec![
            Edit::InsertMeasure {
                before: None,
                meter: TimeSignature::COMMON_TIME,
            },
            placed(MeasureRef::Inserted(0)),
            placed(MeasureRef::Existing(MeasureId::new(5).unwrap())),
        ]);
        let bytes = request.to_bytes().unwrap();
        assert_eq!(Request::from_bytes(&bytes).unwrap(), request);
        let wire = String::from_utf8(bytes).unwrap();
        assert!(wire.contains(r#"[[["f","sharp",4],[1,2],["g","flat",5]]]"#));
        for (original, malformed) in [
            (r#""inserted":0"#, r#""inserted":1"#),
            (r#""inserted":0"#, r#""unknown":0"#),
            ("[1,2]", "[2,4]"),
            ("[4,4]", "[0,4]"),
            (r#"[null,[4,4]]"#, r#"[null,[4,4],[2,1]]"#),
            (
                r#""00000000000000000000000000000005""#,
                r#""00000000000000000000000000000000""#,
            ),
        ] {
            let bad = wire.replacen(original, malformed, 1);
            assert_ne!(bad, wire);
            assert!(Request::from_bytes(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn meter_changes_keep_the_complete_checked_signature_in_the_envelope() {
        let measure = MeasureId::new(8).unwrap();
        for (beats, unit) in [(2, 4), (3, 4), (4, 4), (6, 8), (9, 8), (12, 8)] {
            let meter = TimeSignature::new(beats, unit).unwrap();
            let edit = Edit::SetMeter { measure, meter };
            let command = Command::SetMeasureLength {
                measure,
                length: meter.nominal_length(),
                time_signature: Some(meter),
                kind: MeasureKind::Regular,
            };
            assert_eq!(Edit::try_from(&command).unwrap(), edit);
            assert_eq!(Command::from(edit.clone()), command);
            let request = request(vec![edit]);
            let bytes = request.to_bytes().unwrap();
            assert_eq!(Request::from_bytes(&bytes).unwrap(), request);
            assert!(String::from_utf8(bytes).unwrap().contains(&format!(
                r#""set_meter":["00000000000000000000000000000008",[{beats},{unit}]]"#
            )));
        }

        let request = request(vec![Edit::SetMeter {
            measure,
            meter: TimeSignature::new(3, 4).unwrap(),
        }]);
        let wire = String::from_utf8(request.to_bytes().unwrap()).unwrap();
        for (exact, malformed) in [
            ("[3,4]", "[0,4]"),
            ("[3,4]", "[3,0]"),
            ("[3,4]", "[3,3]"),
            ("[3,4]", "[4,8]"),
            ("[3,4]", "[256,4]"),
            ("[3,4]", "[3,-4]"),
            ("[3,4]", "[3,4.0]"),
            ("[3,4]", "[3]"),
            ("[3,4]", "[3,4,0]"),
            ("[3,4]", "null"),
            ("[3,4]]", "[3,4],[3,1]]"),
            (
                "00000000000000000000000000000008",
                "00000000000000000000000000000000",
            ),
            (r#""set_meter""#, r#""setMeter""#),
        ] {
            let bytes = wire.replacen(exact, malformed, 1);
            assert_ne!(bytes, wire);
            assert!(Request::from_bytes(bytes.as_bytes()).is_err(), "{bytes}");
        }
        let mut invalid = request;
        invalid.intent = Intent::Edit(vec![Edit::SetMeter {
            measure,
            meter: TimeSignature::new(4, 8).unwrap(),
        }]);
        assert!(matches!(
            invalid.to_bytes(),
            Err(Error::Invalid("meter change signature"))
        ));
    }

    #[test]
    fn staff_mark_removal_records_are_exact_and_keep_legacy_encodings() {
        let envelope = String::from_utf8(request(vec![]).to_bytes().unwrap()).unwrap();
        let with_edits = |edits| envelope.replace(r#""edit":[]"#, &format!(r#""edit":[{edits}]"#));
        let legacy = with_edits(concat!(
            r#"{"set_clef":["00000000000000000000000000000006",["00000000000000000000000000000008",[0,1]],"bass_octave_down"]},"#,
            r#"{"set_written_key":["00000000000000000000000000000006","00000000000000000000000000000008",-2]},"#,
            r#"{"insert_measure":[null,[7,8]]}"#,
        ));
        let staff = StaffId::new(6).unwrap();
        let measure = MeasureId::new(8).unwrap();
        let position = MeasurePosition::new(measure, LocalOffset::new(Rational::ZERO).unwrap());
        let prior = Request::from_bytes(legacy.as_bytes()).unwrap();
        assert_eq!(
            prior.intent,
            Intent::Edit(vec![
                Edit::SetClef {
                    staff,
                    position,
                    clef: Clef::BassOctaveDown
                },
                Edit::SetWrittenKey {
                    staff,
                    measure,
                    key: KeySignature::new(-2).unwrap()
                },
                Edit::InsertMeasure {
                    before: None,
                    meter: TimeSignature::new(7, 8).unwrap()
                },
            ])
        );
        assert_eq!(prior.to_bytes().unwrap(), legacy.as_bytes());

        let wire = with_edits(concat!(
            r#"{"remove_clef":["00000000000000000000000000000006",["00000000000000000000000000000008",[0,1]]]},"#,
            r#"{"remove_written_key":["00000000000000000000000000000006","00000000000000000000000000000008"]}"#,
        ));
        let removals = Request::from_bytes(wire.as_bytes()).unwrap();
        assert_eq!(
            removals.intent,
            Intent::Edit(vec![
                Edit::RemoveClef { staff, position },
                Edit::RemoveWrittenKey { staff, measure },
            ])
        );
        assert_eq!(removals.to_bytes().unwrap(), wire.as_bytes());
        for (exact, malformed) in [
            ("[0,1]", "[-1,1]"),
            ("[0,1]", "[0,0]"),
            ("[0,1]", "[0,2]"),
            ("[0,1]", "null"),
            ("[0,1]]]", "[0,1]],null]"),
            (
                r#""00000000000000000000000000000008"]}"#,
                r#""00000000000000000000000000000008",0]}"#,
            ),
            (
                "00000000000000000000000000000006",
                "00000000000000000000000000000000",
            ),
            (r#""remove_written_key""#, r#""removeWrittenKey""#),
        ] {
            let bytes = wire.replacen(exact, malformed, 1);
            assert_ne!(bytes, wire);
            assert!(Request::from_bytes(bytes.as_bytes()).is_err(), "{bytes}");
        }
    }

    #[test]
    fn palm_mute_compatibility_keeps_earlier_operations_and_receipts() {
        let note = NoteId::new(9).unwrap();
        let measure = MeasureRef::Existing(MeasureId::new(5).unwrap());
        let plain = placed(measure);
        let mut ringing = plain.clone();
        let Edit::PlaceEvent { notes, .. } = &mut ringing else {
            unreachable!()
        };
        let NoteContent::Fretted(tone) = notes[0] else {
            unreachable!()
        };
        notes[0] = NoteContent::Fretted(tone.with_let_ring(true));
        let event = EventId::new(8).unwrap();
        let placed_ids = vec![
            Assigned::PlacedEvent(event),
            Assigned::PlacedTone(event, note),
        ];
        let edits = [
            (plain, placed_ids.clone()),
            (ringing, placed_ids),
            (Edit::DeleteNote { note }, vec![]),
            (
                Edit::SetLetRing {
                    note,
                    enabled: true,
                },
                vec![],
            ),
        ];
        // Full envelope and result digests captured before Palm mute support.
        let placed_result = "82653e053cafaac786c73394f3f5a78ea203a45f948ba160a4fb2f2209afb826";
        let edited_result = "998e5827c5d33acd4f4c64e13126768057198600089c06fded9bd6c110398160";
        let prior = [
            (
                "398b1fad12c2d711c1f08725b65c1761947fcf2ba8ca6e41cde1d3e3d54701a1",
                placed_result,
            ),
            (
                "cdafb773655c62b1f6551758ef17f24f0cb72961563d521d498e4e9c300ea8a6",
                placed_result,
            ),
            (
                "ec6c196c1e779e9183b85191d977f3852d615c87082ab19ea41df58654ddd93c",
                edited_result,
            ),
            (
                "c4f1b078c77244ebff28566d6f808a7fe7b9ca7fecf4281179e2d21a8e1d964e",
                edited_result,
            ),
        ];
        let fingerprint = |bytes: &[u8]| serde_json::to_value(Hex(digest(bytes))).unwrap();
        for ((edit, assigned), (envelope_hash, result_hash)) in edits.into_iter().zip(prior) {
            let request = request(vec![edit]);
            let transaction = Transaction {
                session: request.session,
                id: TransactionId::new(1).unwrap(),
            };
            let effect = Effect::Edited(transaction, assigned);
            let receipt = Receipt::at(&request, 2, Revision::new(1), effect);
            let record = Recorded::new(request.to_bytes().unwrap(), &receipt).unwrap();
            assert_eq!(record.validate().unwrap(), (request, receipt));
            assert_eq!(fingerprint(&record.envelope), envelope_hash);
            assert_eq!(fingerprint(&record.result), result_hash);
        }
    }

    #[test]
    fn placed_let_ring_flag_has_one_canonical_encoding() {
        let Edit::PlaceEvent {
            voice,
            measure,
            offset,
            value,
            mut notes,
            ..
        } = placed(MeasureRef::Existing(MeasureId::new(5).unwrap()))
        else {
            unreachable!()
        };
        let unmarked = r#"[["f","sharp",4],[1,2],["g","flat",5]]"#;
        let marked = r#"[["f","sharp",4],[1,2],["g","flat",5],true]"#;
        let legacy = request(vec![Edit::PlaceEvent {
            voice,
            measure,
            offset,
            value,
            notes: notes.clone(),
            tremolo_bar_vibrato: None,
            pick_stroke: None,
            beat_text: None,
        }]);
        let legacy_wire = String::from_utf8(legacy.to_bytes().unwrap()).unwrap();
        assert!(legacy_wire.contains(unmarked));
        assert_eq!(Request::from_bytes(legacy_wire.as_bytes()).unwrap(), legacy);

        let NoteContent::Fretted(tone) = notes[0] else {
            unreachable!()
        };
        notes[0] = NoteContent::Fretted(tone.with_let_ring(true));
        let request = request(vec![Edit::PlaceEvent {
            voice,
            measure,
            offset,
            value,
            notes,
            tremolo_bar_vibrato: None,
            pick_stroke: None,
            beat_text: None,
        }]);
        let bytes = request.to_bytes().unwrap();
        let wire = String::from_utf8(bytes).unwrap();
        assert_eq!(wire, legacy_wire.replacen(unmarked, marked, 1));
        assert_eq!(Request::from_bytes(wire.as_bytes()).unwrap(), request);
        for malformed in [
            r#"[["f","sharp",4],[1,2],["g","flat",5],false]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],null]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],1]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],true,true]"#,
            r#"[["f","sharp",4],null,["g","flat",5],true]"#,
            r#"[["f","sharp",4],["g","flat",5],true]"#,
        ] {
            let bad = wire.replacen(marked, malformed, 1);
            assert!(Request::from_bytes(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn placed_palm_mute_has_one_canonical_encoding() {
        #[derive(Serialize, Deserialize)]
        struct LegacyTone(
            Pitch,
            Option<Stop>,
            Option<Pitch>,
            #[serde(default, skip_serializing_if = "std::ops::Not::not")] bool,
        );

        let mut edit = placed(MeasureRef::Existing(MeasureId::new(5).unwrap()));
        let plain_wire =
            String::from_utf8(request(vec![edit.clone()]).to_bytes().unwrap()).unwrap();
        let Edit::PlaceEvent { notes, .. } = &mut edit else {
            unreachable!()
        };
        let NoteContent::Fretted(tone) = notes[0] else {
            unreachable!()
        };
        notes[0] = NoteContent::Fretted(tone.with_palm_mute(true));
        let muted = request(vec![edit]);
        let wire = String::from_utf8(muted.to_bytes().unwrap()).unwrap();
        assert_eq!(
            serde_json::to_value(Hex(digest(wire.as_bytes()))).unwrap(),
            "6629034a279d5af2b1046935ff049d8b4845d3250217d802466f48fc45e47556"
        );
        let plain = r#"[["f","sharp",4],[1,2],["g","flat",5]]"#;
        let ringing = r#"[["f","sharp",4],[1,2],["g","flat",5],true]"#;
        let mark = r#"[["f","sharp",4],[1,2],["g","flat",5],"palm_mute"]"#;
        assert!(plain_wire.contains(plain));
        assert_eq!(wire, plain_wire.replacen(plain, mark, 1));
        assert_eq!(Request::from_bytes(wire.as_bytes()).unwrap(), muted);
        for accepted in [plain, ringing] {
            let legacy = serde_json::from_str::<LegacyTone>(accepted).unwrap();
            assert_eq!(serde_json::to_string(&legacy).unwrap(), accepted);
        }
        assert!(serde_json::from_str::<LegacyTone>(mark).is_err());
        for malformed in [
            r#"[["f","sharp",4],[1,2],["g","flat",5],false]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],null]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"palmMute"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"palm\u005fmute"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],true,"palm_mute"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"palm_mute","palm_mute"]"#,
            r#"[["f","sharp",4],null,["g","flat",5],"palm_mute"]"#,
            r#"[["f","sharp",4],["g","flat",5],"palm_mute"]"#,
        ] {
            let bad = wire.replacen(mark, malformed, 1);
            assert!(Request::from_bytes(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn placed_articulation_has_one_canonical_fourth_field() {
        let mut edit = placed(MeasureRef::Existing(MeasureId::new(5).unwrap()));
        let plain = request(vec![edit.clone()]).to_bytes().unwrap();
        let plain_wire = std::str::from_utf8(&plain).unwrap();
        let Edit::PlaceEvent { notes, .. } = &mut edit else {
            unreachable!()
        };
        let NoteContent::Fretted(tone) = notes[0] else {
            unreachable!()
        };
        notes[0] =
            NoteContent::Fretted(tone.with_articulation(Some(FrettedArticulation::HeavyAccent)));
        let placement = request(vec![edit]);
        let bytes = placement.to_bytes().unwrap();
        let wire = std::str::from_utf8(&bytes).unwrap();
        let unmarked = r#"[["f","sharp",4],[1,2],["g","flat",5]]"#;
        let marked = r#"[["f","sharp",4],[1,2],["g","flat",5],"heavy_accent"]"#;
        assert!(plain_wire.contains(unmarked));
        assert_eq!(wire, plain_wire.replacen(unmarked, marked, 1));
        assert_eq!(Request::from_bytes(&bytes).unwrap(), placement);
        for malformed in [
            r#"[["f","sharp",4],[1,2],["g","flat",5],null]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],false]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"heavyAccent"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"heavy\u005faccent"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],["heavy_accent","palm_mute"]]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],true,"heavy_accent"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"palm_mute","heavy_accent"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"dead","heavy_accent"]"#,
            r#"[["f","sharp",4],null,["g","flat",5],"heavy_accent"]"#,
            r#"[["f","sharp",4],["g","flat",5],"heavy_accent"]"#,
        ] {
            let bad = wire.replacen(marked, malformed, 1);
            assert!(Request::from_bytes(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn placed_vibrato_has_one_canonical_fourth_field() {
        let legacy = request(vec![placed(MeasureRef::Existing(
            MeasureId::new(5).unwrap(),
        ))]);
        let legacy_wire = String::from_utf8(legacy.to_bytes().unwrap()).unwrap();
        let plain = r#"[["f","sharp",4],[1,2],["g","flat",5]]"#;
        assert!(legacy_wire.contains(plain));
        assert_eq!(Request::from_bytes(legacy_wire.as_bytes()).unwrap(), legacy);
        for (strength, expected) in [
            ("vibrato_slight", FrettedVibrato::Slight),
            ("vibrato_wide", FrettedVibrato::Wide),
        ] {
            let marked = format!(r#"{},"{strength}"]"#, &plain[..plain.len() - 1]);
            let wire = legacy_wire.replacen(plain, &marked, 1);
            let decoded = Request::from_bytes(wire.as_bytes()).unwrap();
            assert_eq!(decoded.to_bytes().unwrap(), wire.as_bytes());
            let Intent::Edit(edits) = decoded.intent else {
                panic!("a placed event edit");
            };
            let [Edit::PlaceEvent { notes, .. }] = edits.as_slice() else {
                panic!("one placed event");
            };
            let [NoteContent::Fretted(tone)] = notes.as_slice() else {
                panic!("one fretted tone");
            };
            assert_eq!(tone.vibrato(), Some(expected));
        }
        for malformed in [
            r#"[["f","sharp",4],[1,2],["g","flat",5],null]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"slight"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"vibrato_off"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"vibrato\u005fslight"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],["vibrato_slight","palm_mute"]]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],true,"vibrato_slight"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"palm_mute","vibrato_slight"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"dead","vibrato_slight"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"vibrato_slight",null]"#,
            r#"[["f","sharp",4],null,["g","flat",5],"vibrato_slight"]"#,
            r#"[["f","sharp",4],["g","flat",5],"vibrato_slight"]"#,
        ] {
            let bad = legacy_wire.replacen(plain, malformed, 1);
            assert!(Request::from_bytes(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn set_vibrato_requires_exact_arguments_and_an_edit_receipt() {
        let envelope = |edit: &str| {
            format!(
                concat!(
                    r#"{{"project":"00000000000000000000000000000001","lineage":"02020202020202020202020202020202","#,
                    r#""session":"00000000000000000000000000000003","operation":"00000000000000000000000000000004","#,
                    r#""expected":0,"endpoint":{{"edit":[{{"set_vibrato":{}}}]}}}}"#,
                ),
                edit
            )
        };
        for (strength, expected) in [
            ("slight", Some(FrettedVibrato::Slight)),
            ("wide", Some(FrettedVibrato::Wide)),
            ("off", None),
        ] {
            let wire = envelope(&format!(
                r#"["00000000000000000000000000000009","{strength}"]"#
            ));
            let operation = Request::from_bytes(wire.as_bytes()).unwrap();
            assert_eq!(
                operation,
                request(vec![Edit::SetVibrato {
                    note: NoteId::new(9).unwrap(),
                    vibrato: expected,
                }])
            );
            let bytes = operation.to_bytes().unwrap();
            assert_eq!(bytes, wire.as_bytes());
            let transaction = Transaction {
                session: operation.session,
                id: TransactionId::new(1).unwrap(),
            };
            let receipt = Receipt::at(
                &operation,
                2,
                Revision::new(1),
                Effect::Edited(transaction, vec![]),
            );
            assert_eq!(
                Recorded::new(bytes.clone(), &receipt)
                    .unwrap()
                    .validate()
                    .unwrap(),
                (operation.clone(), receipt)
            );
            for effect in [
                Effect::Undone(transaction, transaction),
                Effect::Edited(transaction, vec![Assigned::Rest(EventId::new(10).unwrap())]),
            ] {
                let bad = Receipt::at(&operation, 2, Revision::new(1), effect);
                assert!(
                    Recorded::new(bytes.clone(), &bad)
                        .unwrap()
                        .validate()
                        .is_err()
                );
            }
        }
        for malformed in [
            r#"["00000000000000000000000000000009"]"#,
            r#"["00000000000000000000000000000009",null]"#,
            r#"["00000000000000000000000000000009",false]"#,
            r#"["00000000000000000000000000000009",["off"]]"#,
            r#"["00000000000000000000000000000009","slight","off"]"#,
            r#"["00000000000000000000000000000009","vibrato_slight"]"#,
            r#"["00000000000000000000000000000009","off\u0000"]"#,
            r#"["00000000000000000000000000000009","wid\u0065"]"#,
            r#"["00000000000000000000000000000000","slight"]"#,
            r#"{"note":"00000000000000000000000000000009","vibrato":"off"}"#,
        ] {
            assert!(
                Request::from_bytes(envelope(malformed).as_bytes()).is_err(),
                "{malformed}"
            );
        }
    }

    #[test]
    fn set_bend_requires_a_checked_curve_or_explicit_off() {
        let wire = |edit: &str| {
            format!(
                concat!(
                    r#"{{"project":"00000000000000000000000000000001","lineage":"02020202020202020202020202020202","#,
                    r#""session":"00000000000000000000000000000003","operation":"00000000000000000000000000000004","#,
                    r#""expected":0,"endpoint":{{"edit":[{}]}}}}"#,
                ),
                edit
            )
        };
        let note = NoteId::new(9).unwrap();
        let tag =
            |value: &str| format!(r#"{{"set_bend":["00000000000000000000000000000009",{value}]}}"#);
        for (value, bend) in [
            (r#""off""#, None),
            (
                "[[0,4],[100,4]]",
                Some(FrettedBend::new(&[[0, 4], [100, 4]]).unwrap()),
            ),
            (
                "[[0,0],[24,3],[89,12],[100,0]]",
                Some(FrettedBend::new(&[[0, 0], [24, 3], [89, 12], [100, 0]]).unwrap()),
            ),
        ] {
            let original = wire(&tag(value));
            let decoded = Request::from_bytes(original.as_bytes()).unwrap();
            assert_eq!(decoded, request(vec![Edit::SetBend { note, bend }]));
            assert_eq!(decoded.to_bytes().unwrap(), original.as_bytes());
        }

        for invalid in [
            "null",
            "true",
            r#""bend""#,
            r#""o\u0066f""#,
            r#"{"points":[[0,0],[100,4]]}"#,
            "[]",
            "[[0,4]]",
            "[[1,0],[100,4]]",
            "[[0,4],[99,4]]",
            "[[0,0],[100,0]]",
            "[[0,4],[75,2],[50,3],[100,4]]",
            "[[0,0],[100,256]]",
            "[[0,0],[100,4.0]]",
            "[[0,0],[25,3],[50,3],[75,4],[100,4]]",
            "[[0,0],[100,4,0]]",
        ] {
            assert!(
                Request::from_bytes(wire(&tag(invalid)).as_bytes()).is_err(),
                "{invalid}"
            );
        }
        for invalid in [
            r#"{"set_bended":["00000000000000000000000000000009","off"]}"#,
            r#"{"set_bend":["00000000000000000000000000000009"]}"#,
            r#"{"set_bend":["00000000000000000000000000000009","off","off"]}"#,
            r#"{"set_bend":["00000000000000000000000000000000","off"]}"#,
            r#"{"set_bend":["00000000000000000000000000000009","off"],"set_bend":["00000000000000000000000000000009","off"]}"#,
            r#"{"set_bend":{"note":"00000000000000000000000000000009","bend":"off"}}"#,
        ] {
            assert!(
                Request::from_bytes(wire(invalid).as_bytes()).is_err(),
                "{invalid}"
            );
        }

        let edit = Edit::SetBend {
            note,
            bend: Some(FrettedBend::new(&[[0, 4], [100, 0]]).unwrap()),
        };
        let batch = request(vec![edit.clone(); MAX_BATCH]);
        let mut bytes = batch.to_bytes().unwrap();
        assert_eq!(Request::from_bytes(&bytes).unwrap(), batch);
        assert!(matches!(
            request(vec![edit; MAX_BATCH + 1]).to_bytes(),
            Err(Error::Limit("edit batch"))
        ));
        bytes.resize(MAX_OPERATION_BYTES + 1, b' ');
        assert!(matches!(
            Request::from_bytes(&bytes),
            Err(Error::Limit("operation envelope bytes"))
        ));
    }

    #[test]
    fn a_placed_bend_occupies_the_existing_note_mark_slot() {
        let legacy = request(vec![placed(MeasureRef::Existing(
            MeasureId::new(5).unwrap(),
        ))]);
        let wire = String::from_utf8(legacy.to_bytes().unwrap()).unwrap();
        let plain = r#"[["f","sharp",4],[1,2],["g","flat",5]]"#;
        assert!(wire.contains(plain));
        assert_eq!(Request::from_bytes(wire.as_bytes()).unwrap(), legacy);

        let marked = r#"[["f","sharp",4],[1,2],["g","flat",5],[[0,0],[50,4],[100,4]]]"#;
        let encoded = wire.replacen(plain, marked, 1);
        let decoded = Request::from_bytes(encoded.as_bytes()).unwrap();
        assert_eq!(decoded.to_bytes().unwrap(), encoded.as_bytes());
        let Intent::Edit(edits) = decoded.intent else {
            panic!("edit batch")
        };
        let [Edit::PlaceEvent { notes, .. }] = edits.as_slice() else {
            panic!("one placed event")
        };
        let [NoteContent::Fretted(note)] = notes.as_slice() else {
            panic!("one fretted tone")
        };
        assert_eq!(note.bend().unwrap().points(), &[[0, 0], [50, 4], [100, 4]]);

        for invalid in [
            r#"[["f","sharp",4],[1,2],["g","flat",5],null]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"bend"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"off"]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],[[0,0],[100,13]]]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],[[0,0],[100,4]],true]"#,
            r#"[["f","sharp",4],[1,2],["g","flat",5],"vibrato_slight",[[0,0],[100,4]]]"#,
            r#"[["f","sharp",4],null,["g","flat",5],[[0,0],[100,4]]]"#,
        ] {
            assert!(
                Request::from_bytes(wire.replacen(plain, invalid, 1).as_bytes()).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn placed_pick_stroke_uses_a_strict_sixth_object() {
        let legacy = request(vec![placed(MeasureRef::Existing(
            MeasureId::new(5).unwrap(),
        ))]);
        let wire = String::from_utf8(legacy.to_bytes().unwrap()).unwrap();
        let plain = r#"[["00000000000000000000000000000006",1],{"existing":"00000000000000000000000000000005"},[1,2],["eighth",1,[3,2]],[[["f","sharp",4],[1,2],["g","flat",5]]]]"#;
        assert!(wire.contains(plain));
        let placement = |marks: &str| format!("{},{marks}]", plain.strip_suffix(']').unwrap());
        let with_marks = |marks: &str| wire.replacen(plain, &placement(marks), 1);
        for (marks, stroke, width) in [
            (r#"{"pick_stroke":"up"}"#, PickStroke::Up, None),
            (
                r#"{"pick_stroke":"down","tremolo_bar_vibrato":"slight"}"#,
                PickStroke::Down,
                Some(FrettedVibrato::Slight),
            ),
        ] {
            let raw = with_marks(marks);
            let mut expected = legacy.clone();
            let Intent::Edit(edits) = &mut expected.intent else {
                panic!("edit batch");
            };
            let [
                Edit::PlaceEvent {
                    pick_stroke,
                    tremolo_bar_vibrato,
                    ..
                },
            ] = edits.as_mut_slice()
            else {
                panic!("one placed event");
            };
            *pick_stroke = Some(stroke);
            *tremolo_bar_vibrato = width;
            assert_eq!(Request::from_bytes(raw.as_bytes()).unwrap(), expected);
            assert_eq!(expected.to_bytes().unwrap(), raw.as_bytes());
        }

        for invalid in [
            r#"{}"#,
            r#"{"tremolo_bar_vibrato":"wide"}"#,
            r#"{"pick_stroke":null}"#,
            r#"{"pick_stroke":1}"#,
            r#"{"pick_stroke":"UP"}"#,
            r#"{"pick_stroke":"off"}"#,
            r#"{"pick_stroke":["up"]}"#,
            r#"{"pickStroke":"up"}"#,
            r#"{"pick_stroke":"up","pick_stroke":"up"}"#,
            r#"{"pick_stroke":"up","pick_str\u006fke":"down"}"#,
            r#"{"pick_stroke":"up","unknown":true}"#,
            r#"{"pick_stroke":"up","tremolo_bar_vibrato":null}"#,
            r#"{"pick_stroke":"up","tremolo_bar_vibrato":"off"}"#,
            r#"{"pick_stroke":"up","tremolo_bar_vibrato":"slight","tremolo_bar_vibrato":"wide"}"#,
            r#"["up","wide"]"#,
            r#"[{"pick_stroke":"up"}]"#,
            r#""up""#,
            r#"{"pick_stroke":"up"},"slight""#,
            r#""slight",{"pick_stroke":"up"}"#,
        ] {
            let raw = with_marks(invalid);
            assert!(
                matches!(Request::from_bytes(raw.as_bytes()), Err(Error::Json(_))),
                "{invalid}"
            );
        }
        for noncanonical in [
            r#"{"pick_stroke":"\u0075p"}"#,
            r#"{"pick_stroke":{"up":null}}"#,
            r#"{"tremolo_bar_vibrato":"wide","pick_stroke":"up"}"#,
        ] {
            assert!(matches!(
                Request::from_bytes(with_marks(noncanonical).as_bytes()),
                Err(Error::Invalid("noncanonical operation envelope"))
            ));
        }
        let notes = r#"[[["f","sharp",4],[1,2],["g","flat",5]]]"#;
        for invalid in ["[]", r#"[[["f","sharp",4],null,null]]"#] {
            let raw = with_marks(r#"{"pick_stroke":"up"}"#).replacen(notes, invalid, 1);
            assert!(matches!(
                Request::from_bytes(raw.as_bytes()),
                Err(Error::Invalid("placed pick stroke"))
            ));
        }
    }

    #[test]
    fn placed_beat_text_uses_a_strict_sixth_object() {
        let legacy = request(vec![placed(MeasureRef::Existing(
            MeasureId::new(5).unwrap(),
        ))]);
        let wire = String::from_utf8(legacy.to_bytes().unwrap()).unwrap();
        let plain = r#"[["00000000000000000000000000000006",1],{"existing":"00000000000000000000000000000005"},[1,2],["eighth",1,[3,2]],[[["f","sharp",4],[1,2],["g","flat",5]]]]"#;
        assert!(wire.contains(plain));
        let with_marks = |marks: &str| {
            let prefix = plain.strip_suffix(']').unwrap();
            wire.replacen(plain, &format!("{prefix},{marks}]"), 1)
        };
        for (marks, pick, width) in [
            (r#"{"beat_text":"Léger & \"clair\""}"#, None, None),
            (
                r#"{"tremolo_bar_vibrato":"wide","beat_text":"Léger & \"clair\""}"#,
                None,
                Some(FrettedVibrato::Wide),
            ),
            (
                r#"{"pick_stroke":"up","tremolo_bar_vibrato":"wide","beat_text":"Léger & \"clair\""}"#,
                Some(PickStroke::Up),
                Some(FrettedVibrato::Wide),
            ),
        ] {
            let raw = with_marks(marks);
            let decoded = Request::from_bytes(raw.as_bytes()).unwrap();
            assert_eq!(decoded.to_bytes().unwrap(), raw.as_bytes());
            let Intent::Edit(edits) = decoded.intent else {
                panic!("edit batch");
            };
            let [
                Edit::PlaceEvent {
                    pick_stroke,
                    tremolo_bar_vibrato,
                    beat_text,
                    ..
                },
            ] = edits.as_slice()
            else {
                panic!("one placed event");
            };
            assert_eq!((*pick_stroke, *tremolo_bar_vibrato), (pick, width));
            assert_eq!(beat_text.as_ref().unwrap().as_str(), "Léger & \"clair\"");
        }

        for invalid in [
            r#"null"#,
            r#""Lightly""#,
            r#"[null,null,"Lightly"]"#,
            r#"{"beat_text":null}"#,
            r#"{"beat_text":32}"#,
            r#"{"beat_text":["Lightly"]}"#,
            r#"{"beat_text":{"value":"Lightly"}}"#,
            r#"{"beat_text":""}"#,
            r#"{"beat_text":" Lightly"}"#,
            r#"{"beat_text":"Light\u2066ly"}"#,
            r#"{"beat_text":"Lightly>"}"#,
            r#"{"beatText":"Lightly"}"#,
            r#"{"beat_text":"Lightly","beat_text":"Gently"}"#,
            r#"{"beat_text":"Lightly","beat_t\u0065xt":"Gently"}"#,
            r#"{"beat_text":"Lightly","pick_stroke":null}"#,
            r#"{"beat_text":"Lightly","tremolo_bar_vibrato":null}"#,
            r#"{"beat_text":"Lightly","unknown":true}"#,
        ] {
            assert!(
                matches!(
                    Request::from_bytes(with_marks(invalid).as_bytes()),
                    Err(Error::Json(_))
                ),
                "{invalid}"
            );
        }
        let too_long = with_marks(&format!(r#"{{"beat_text":"{}"}}"#, "🎸".repeat(33)));
        assert!(matches!(
            Request::from_bytes(too_long.as_bytes()),
            Err(Error::Json(_))
        ));
        for noncanonical in [
            r#"{"beat_text":"\u004cightly"}"#,
            r#"{"beat_t\u0065xt":"Lightly"}"#,
            r#"{"pick_stroke":"up","beat_text":"Lightly","tremolo_bar_vibrato":"wide"}"#,
        ] {
            assert!(matches!(
                Request::from_bytes(with_marks(noncanonical).as_bytes()),
                Err(Error::Invalid("noncanonical operation envelope"))
            ));
        }
        let notes = r#"[[["f","sharp",4],[1,2],["g","flat",5]]]"#;
        for invalid in [
            "[]",
            r#"[[["f","sharp",4],null,null]]"#,
            r#"[[["f","sharp",4],[1,2],["g","flat",5]],[["e","natural",4],null,null]]"#,
        ] {
            let raw = with_marks(r#"{"beat_text":"Lightly"}"#).replacen(notes, invalid, 1);
            assert!(matches!(
                Request::from_bytes(raw.as_bytes()),
                Err(Error::Invalid("placed beat text"))
            ));
        }
    }

    #[test]
    fn placed_tremolo_bar_vibrato_is_a_strict_optional_sixth_item() {
        let legacy = request(vec![placed(MeasureRef::Existing(
            MeasureId::new(5).unwrap(),
        ))]);
        let wire = String::from_utf8(legacy.to_bytes().unwrap()).unwrap();
        let plain = r#"[["00000000000000000000000000000006",1],{"existing":"00000000000000000000000000000005"},[1,2],["eighth",1,[3,2]],[[["f","sharp",4],[1,2],["g","flat",5]]]]"#;
        assert!(wire.contains(plain));
        assert_eq!(Request::from_bytes(wire.as_bytes()).unwrap(), legacy);
        for (width, expected) in [
            ("slight", FrettedVibrato::Slight),
            ("wide", FrettedVibrato::Wide),
        ] {
            let intent = |vibrato: &str| format!(r#"{},"{vibrato}"]"#, &plain[..plain.len() - 1]);
            let with_vibrato = intent(width);
            let marked = wire.replacen(plain, &with_vibrato, 1);
            let decoded = Request::from_bytes(marked.as_bytes()).unwrap();
            assert_eq!(decoded.to_bytes().unwrap(), marked.as_bytes());
            let Intent::Edit(edits) = decoded.intent else {
                panic!("a placed event edit");
            };
            let [
                Edit::PlaceEvent {
                    tremolo_bar_vibrato,
                    ..
                },
            ] = edits.as_slice()
            else {
                panic!("one placed event");
            };
            assert_eq!(*tremolo_bar_vibrato, Some(expected));
        }
        for malformed in [
            "null",
            "false",
            "0",
            "[]",
            r#""off""#,
            r#""vibrato_wide""#,
            r#""wid\u0065""#,
            r#""slight","wide""#,
        ] {
            let bad = format!("{},{malformed}]", &plain[..plain.len() - 1]);
            assert!(
                Request::from_bytes(wire.replacen(plain, &bad, 1).as_bytes()).is_err(),
                "{bad}"
            );
        }
        let notes = r#"[[["f","sharp",4],[1,2],["g","flat",5]]]"#;
        for invalid in [
            "[]",
            r#"[[["f","sharp",4],null,null]]"#,
            r#"[[["f","sharp",4],[1,2],["g","flat",5],"dead"]]"#,
        ] {
            let marked =
                format!(r#"{},"wide"]"#, &plain[..plain.len() - 1]).replacen(notes, invalid, 1);
            let bad = wire.replacen(plain, &marked, 1);
            assert!(Request::from_bytes(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn set_tremolo_bar_vibrato_requires_an_event_and_explicit_width_or_off() {
        let event = EventId::new(9).unwrap();
        for (width, vibrato) in [
            ("slight", Some(FrettedVibrato::Slight)),
            ("wide", Some(FrettedVibrato::Wide)),
            ("off", None),
        ] {
            let operation = request(vec![Edit::SetTremoloBarVibrato { event, vibrato }]);
            let bytes = operation.to_bytes().unwrap();
            let wire = std::str::from_utf8(&bytes).unwrap();
            let args = format!(r#"["00000000000000000000000000000009","{width}"]"#);
            assert!(wire.contains(&format!(r#"{{"set_tremolo_bar_vibrato":{args}}}"#)));
            assert_eq!(Request::from_bytes(&bytes).unwrap(), operation);
            for malformed in [
                r#"["00000000000000000000000000000009"]"#,
                r#"["00000000000000000000000000000009",null]"#,
                r#"["00000000000000000000000000000009",false]"#,
                r#"["00000000000000000000000000000009","unknown"]"#,
                r#"["00000000000000000000000000000009","wide","off"]"#,
                r#"["00000000000000000000000000000000","slight"]"#,
                r#"{"event":"00000000000000000000000000000009","vibrato":"off"}"#,
            ] {
                let bad = wire.replacen(&args, malformed, 1);
                assert!(Request::from_bytes(bad.as_bytes()).is_err(), "{bad}");
            }
        }
    }

    #[test]
    fn set_articulation_requires_exact_arguments_and_an_edit_receipt() {
        let note = NoteId::new(9).unwrap();
        for enabled in [true, false] {
            let request = request(vec![Edit::SetArticulation {
                note,
                articulation: FrettedArticulation::HeavyAccent,
                enabled,
            }]);
            let bytes = request.to_bytes().unwrap();
            let wire = std::str::from_utf8(&bytes).unwrap();
            let args = format!(r#"["00000000000000000000000000000009","heavy_accent",{enabled}]"#);
            assert!(wire.contains(&format!(r#""set_articulation":{args}"#)));
            assert_eq!(Request::from_bytes(&bytes).unwrap(), request);
            for malformed in [
                r#"["00000000000000000000000000000009","heavy_accent"]"#,
                r#"["00000000000000000000000000000009",null,true]"#,
                r#"["00000000000000000000000000000009","palm_mute",true]"#,
                r#"["00000000000000000000000000000009","heavy\u005faccent",true]"#,
                r#"["00000000000000000000000000000009","heavy_accent",null]"#,
                r#"["00000000000000000000000000000009","heavy_accent","true"]"#,
                r#"["00000000000000000000000000000009","heavy_accent",true,false]"#,
                r#"["00000000000000000000000000000000","heavy_accent",true]"#,
            ] {
                let bad = wire.replacen(&args, malformed, 1);
                assert!(Request::from_bytes(bad.as_bytes()).is_err(), "{bad}");
            }
            let transaction = Transaction {
                session: request.session,
                id: TransactionId::new(1).unwrap(),
            };
            let receipt = Receipt::at(
                &request,
                2,
                Revision::new(1),
                Effect::Edited(transaction, vec![]),
            );
            assert_eq!(
                Recorded::new(bytes.clone(), &receipt)
                    .unwrap()
                    .validate()
                    .unwrap(),
                (request.clone(), receipt)
            );
            for effect in [
                Effect::Undone(transaction, transaction),
                Effect::Edited(transaction, vec![Assigned::Rest(EventId::new(10).unwrap())]),
            ] {
                let bad = Receipt::at(&request, 2, Revision::new(1), effect);
                assert!(
                    Recorded::new(bytes.clone(), &bad)
                        .unwrap()
                        .validate()
                        .is_err()
                );
            }
        }
    }

    #[test]
    fn set_let_ring_requires_exact_arguments_and_an_edit_receipt() {
        let note = NoteId::new(9).unwrap();
        for enabled in [true, false] {
            let request = request(vec![Edit::SetLetRing { note, enabled }]);
            let bytes = request.to_bytes().unwrap();
            let wire = String::from_utf8(bytes.clone()).unwrap();
            let args = format!(r#"["00000000000000000000000000000009",{enabled}]"#);
            assert!(wire.contains(&format!(r#""set_let_ring":{args}"#)));
            assert_eq!(Request::from_bytes(&bytes).unwrap(), request);
            for malformed in [
                r#"["00000000000000000000000000000009"]"#,
                r#"["00000000000000000000000000000009",null]"#,
                r#"["00000000000000000000000000000009",true,false]"#,
                r#"["00000000000000000000000000000000",true]"#,
            ] {
                let bad = wire.replacen(&args, malformed, 1);
                assert!(Request::from_bytes(bad.as_bytes()).is_err(), "{bad}");
            }
            let transaction = Transaction {
                session: request.session,
                id: TransactionId::new(1).unwrap(),
            };
            for effect in [
                Effect::Undone(transaction, transaction),
                Effect::Edited(transaction, vec![Assigned::Rest(EventId::new(10).unwrap())]),
            ] {
                let receipt = Receipt::at(&request, 2, Revision::new(1), effect);
                assert!(
                    Recorded::new(bytes.clone(), &receipt)
                        .unwrap()
                        .validate()
                        .is_err()
                );
            }
        }
    }

    #[test]
    fn set_palm_mute_requires_exact_arguments_and_an_edit_receipt() {
        // The pre-Palm-mute technique operation had a single known tag.
        #[derive(Serialize, Deserialize)]
        #[serde(rename_all = "snake_case", deny_unknown_fields)]
        enum LegacyEdit {
            SetLetRing(Id, bool),
        }

        let note = NoteId::new(9).unwrap();
        for enabled in [true, false] {
            let request = request(vec![Edit::SetPalmMute { note, enabled }]);
            let bytes = request.to_bytes().unwrap();
            let wire = std::str::from_utf8(&bytes).unwrap();
            let args = format!(r#"["00000000000000000000000000000009",{enabled}]"#);
            let command = format!(r#"{{"set_palm_mute":{args}}}"#);
            assert!(wire.contains(&command));
            assert_eq!(Request::from_bytes(&bytes).unwrap(), request);
            let earlier = command.replace("set_palm_mute", "set_let_ring");
            let legacy = serde_json::from_str::<LegacyEdit>(&earlier).unwrap();
            assert_eq!(serde_json::to_string(&legacy).unwrap(), earlier);
            assert!(serde_json::from_str::<LegacyEdit>(&command).is_err());
            for malformed in [
                r#"["00000000000000000000000000000009"]"#,
                r#"["00000000000000000000000000000009",null]"#,
                r#"["00000000000000000000000000000009","true"]"#,
                r#"["00000000000000000000000000000009",true,false]"#,
                r#"["00000000000000000000000000000000",true]"#,
            ] {
                let bad = wire.replacen(&args, malformed, 1);
                assert!(Request::from_bytes(bad.as_bytes()).is_err(), "{bad}");
            }
            let transaction = Transaction {
                session: request.session,
                id: TransactionId::new(1).unwrap(),
            };
            let receipt = Receipt::at(
                &request,
                2,
                Revision::new(1),
                Effect::Edited(transaction, vec![]),
            );
            let mut record = Recorded::new(bytes.clone(), &receipt).unwrap();
            let fingerprint = |bytes: &[u8]| serde_json::to_value(Hex(digest(bytes))).unwrap();
            let envelope_hash = if enabled {
                "bdbcdb949a5d93b3ab1c40f560af1ce5bf74e9df51506027477ebee75c67db82"
            } else {
                "e3cf3bf747cb3a2da7b264a021cc224ff4d22da0ccf4b06dba48c6ca26b282b9"
            };
            assert_eq!(fingerprint(&record.envelope), envelope_hash);
            assert_eq!(
                fingerprint(&record.result),
                "998e5827c5d33acd4f4c64e13126768057198600089c06fded9bd6c110398160"
            );
            assert_eq!(record.validate().unwrap(), (request.clone(), receipt));
            for effect in [
                Effect::Undone(transaction, transaction),
                Effect::Edited(transaction, vec![Assigned::Rest(EventId::new(10).unwrap())]),
            ] {
                let bad = Receipt::at(&request, 2, Revision::new(1), effect);
                assert!(
                    Recorded::new(bytes.clone(), &bad)
                        .unwrap()
                        .validate()
                        .is_err()
                );
            }
            record.result.resize(128 * 1024 + 1, b' ');
            assert!(matches!(
                record.validate(),
                Err(Error::Limit("receipt bytes"))
            ));
            let mut oversized = bytes;
            oversized.resize(128 * 1024 + 1, b' ');
            assert!(matches!(
                Request::from_bytes(&oversized),
                Err(Error::Limit("operation envelope bytes"))
            ));
        }
    }

    #[test]
    fn receipt_checks_requested_assignments_and_owner_in_order() {
        let request = request(vec![
            Edit::InsertMeasure {
                before: None,
                meter: TimeSignature::COMMON_TIME,
            },
            placed(MeasureRef::Inserted(0)),
        ]);
        let measure = MeasureId::new(11).unwrap();
        let event = EventId::new(12).unwrap();
        let note = NoteId::new(13).unwrap();
        let assignments = [
            Assigned::Measure(measure),
            Assigned::PlacedEvent(event),
            Assigned::PlacedTone(event, note),
        ];
        let tx = Transaction {
            session: request.session,
            id: TransactionId::new(1).unwrap(),
        };
        let make =
            |assigned| Receipt::at(&request, 1, Revision::new(1), Effect::Edited(tx, assigned));
        let envelope = request.to_bytes().unwrap();
        let receipt = make(assignments.to_vec());
        let record = Recorded::new(envelope.clone(), &receipt).unwrap();
        assert_eq!(record.validate().unwrap(), (request.clone(), receipt));
        for malformed in [
            vec![assignments[0], assignments[1]],
            vec![assignments[1], assignments[0], assignments[2]],
            vec![
                assignments[0],
                assignments[1],
                Assigned::ChordTone(event, note),
            ],
            vec![
                assignments[0],
                assignments[1],
                Assigned::PlacedTone(EventId::new(13).unwrap(), note),
            ],
            vec![
                assignments[0],
                assignments[1],
                Assigned::PlacedTone(event, NoteId::new(11).unwrap()),
            ],
            vec![
                assignments[0],
                assignments[1],
                assignments[2],
                assignments[2],
            ],
        ] {
            let record = Recorded::new(envelope.clone(), &make(malformed)).unwrap();
            assert!(matches!(
                record.validate(),
                Err(Error::Invalid("edit receipt assignments"))
            ));
        }
    }

    #[test]
    fn largest_assignment_variant_fits_the_result_budget() {
        let request = request(vec![]);
        let transaction = Transaction {
            session: request.session,
            id: TransactionId::new(u128::MAX).unwrap(),
        };
        let event = EventId::new(u128::MAX).unwrap();
        let note = NoteId::new(u128::MAX).unwrap();
        let envelope = request.to_bytes().unwrap();
        // A list made entirely of the longest assignment overestimates any
        // valid receipt, which also includes shorter event or measure records.
        let largest = Assigned::PlacedTone(event, note);
        let worst = |size| {
            Receipt::at(
                &request,
                i64::MAX,
                Revision::new(u64::MAX),
                Effect::Edited(transaction, vec![largest; size]),
            )
        };
        let record = Recorded::new(envelope.clone(), &worst(MAX_ASSIGNED)).unwrap();
        assert!(record.result.len() <= 128 + MAX_ASSIGNED * 100);
        assert!(record.result.len() <= MAX_OPERATION_BYTES);
        assert!(matches!(
            Recorded::new(envelope, &worst(MAX_ASSIGNED + 1)),
            Err(Error::Limit("edit receipt assignments"))
        ));
    }
}

#[cfg(test)]
mod compatibility;
