//! Typed local requests and stable durable results.

use crate::{
    Error,
    codec::{Digest, Hex, List, Pitch, Position, Rhythm, Stop, digest, encode},
};
use librecompose_project_core::*;
use serde::{Deserialize, Serialize};

pub(crate) const MAX_OPERATION_BYTES: usize = 128 * 1024;
const MAX_BATCH: usize = 256;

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
    /// Moves a note to the chosen stop and spells it in the concert key.
    ChangeFret {
        note: NoteId,
        fingering: Fingering,
        key: KeySignature,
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
}

impl From<Edit> for Command {
    fn from(edit: Edit) -> Self {
        match edit {
            Edit::ChangeFret {
                note,
                fingering,
                key,
            } => Self::ChangeFret {
                note,
                fingering,
                key,
            },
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
        }
    }
}

impl TryFrom<&Command> for Edit {
    type Error = Error;

    fn try_from(command: &Command) -> Result<Self, Error> {
        Ok(match *command {
            Command::ChangeFret {
                note,
                fingering,
                key,
            } => Self::ChangeFret {
                note,
                fingering,
                key,
            },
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
            _ => return Err(Error::Unsupported("editor command")),
        })
    }
}

/// Endpoints sharing one persistent operation identity namespace.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Intent {
    /// Executes commands in order and commits the whole batch as one edit.
    Edit(Vec<Edit>),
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
    /// A note and its event were inserted.
    Note(EventId, NoteId),
    /// A written rest was inserted.
    Rest(EventId),
    /// A note was added to an existing event.
    ChordTone(EventId, NoteId),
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
                let assigned = results
                    .iter()
                    .filter_map(|result| match *result {
                        CommandResult::NoteInserted { event, note } => {
                            Some(Assigned::Note(event, note))
                        }
                        CommandResult::RestInserted { event } => Some(Assigned::Rest(event)),
                        CommandResult::ChordToneAdded { event, note } => {
                            Some(Assigned::ChordTone(event, note))
                        }
                        _ => None,
                    })
                    .collect();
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

type Slot = (Id, u8);

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum EditRecord {
    ChangeFret(Id, Stop, i8),
    InsertNote(Slot, Position, Rhythm, Input),
    InsertRest(Slot, Position, Rhythm),
    AddChordTone(Id, Input),
    ChangeWrittenPitch(Id, Pitch, Option<u8>),
    ChangeDuration(Id, Rhythm),
    DeleteNote(Id),
    DeleteEvent(Id),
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
            Edit::ChangeFret {
                note,
                fingering,
                key,
            } => Self::ChangeFret(Hex(note.to_bytes()), fingering.into(), key.fifths()),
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
            Self::ChangeFret(note, stop, key) => Edit::ChangeFret {
                note: NoteId::from_bytes(note.0)?,
                fingering: stop.into_stop()?,
                key: KeySignature::new(key)?,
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
        })
    }
}

impl Envelope {
    pub fn encode(request: &Request) -> Result<Vec<u8>, Error> {
        let endpoint = match &request.intent {
            Intent::Edit(edits) => {
                if edits.len() > MAX_BATCH {
                    return Err(Error::Limit("edit batch"));
                }
                Endpoint::Edit(List(
                    edits
                        .iter()
                        .cloned()
                        .map(EditRecord::from_edit)
                        .collect::<Result<_, _>>()?,
                ))
            }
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
    Edited(Id, List<AssignedRecord, MAX_BATCH>),
    Undone(Id, Id),
    Redone(Id, Id),
    Saved(VersionWire),
    Discarded,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum AssignedRecord {
    Note(Id, Id),
    Rest(Id),
    ChordTone(Id, Id),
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
            Effect::Edited(t, assigned) => EffectRecord::Edited(
                id(t),
                List(
                    assigned
                        .iter()
                        .map(|assigned| match assigned {
                            Assigned::Note(event, note) => {
                                AssignedRecord::Note(Hex(event.to_bytes()), Hex(note.to_bytes()))
                            }
                            Assigned::Rest(event) => AssignedRecord::Rest(Hex(event.to_bytes())),
                            Assigned::ChordTone(event, note) => AssignedRecord::ChordTone(
                                Hex(event.to_bytes()),
                                Hex(note.to_bytes()),
                            ),
                        })
                        .collect(),
                ),
            ),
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
            (Intent::Edit(_) | Intent::Restore(_), EffectRecord::Unchanged) => Effect::Unchanged,
            (Intent::Edit(_) | Intent::Restore(_), EffectRecord::Edited(id, assigned)) => {
                let assigned = assigned
                    .0
                    .into_iter()
                    .map(|id| {
                        Ok::<_, Error>(match id {
                            AssignedRecord::Note(event, note) => Assigned::Note(
                                EventId::from_bytes(event.0)?,
                                NoteId::from_bytes(note.0)?,
                            ),
                            AssignedRecord::Rest(event) => {
                                Assigned::Rest(EventId::from_bytes(event.0)?)
                            }
                            AssignedRecord::ChordTone(event, note) => Assigned::ChordTone(
                                EventId::from_bytes(event.0)?,
                                NoteId::from_bytes(note.0)?,
                            ),
                        })
                    })
                    .collect::<Result<_, _>>()?;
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
