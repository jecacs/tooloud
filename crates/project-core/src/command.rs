//! The typed intent that clients submit to the command service.
//!
//! A [`Request`] names the project, the session, the revision the client last
//! saw and an operation identity. It carries one [`Action`]: a batch of
//! [`Command`]s, Undo or Redo. Commands use the musician's terms and name
//! their targets by identity. They also carry the musical context that the
//! service needs, such as the key that spells a pitch entered by fret. The
//! service computes every change on its own snapshot, so a request never
//! carries a computed note and a preview cannot stand in for one.

use std::fmt;

use crate::{
    Anchor, ClipId, EditError, EventId, Fingering, KeySignature, LocalOffset, MeasureId,
    MeasurePosition, NoteId, Occurrence, OperationId, OrdinaryLength, PerformancePosition,
    ProjectId, ProposalId, ReviewId, Revision, SessionId, SourceFrame, SourceId, SourceRange,
    SpelledPitch, StringNumber, StructureError, TempoError, TempoMark, TrackId, TransactionId,
    ValueError, VoiceSlot, WrittenValue,
};

/// One request to the [`CommandService`](crate::CommandService).
///
/// The service compares a retried request with the one it accepted under the
/// same operation identity, field by field, so every field takes part in that
/// comparison.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    /// The project the client means to change.
    pub project: ProjectId,
    /// The open session the client is talking to.
    pub session: SessionId,
    /// The revision the client last saw. A new operation is rejected unless
    /// this is the current revision.
    pub expected: Revision,
    /// The identity of the requested operation. A retry after a lost reply
    /// sends the same identity with the same request.
    pub operation: OperationId,
    /// What to do.
    pub action: Action,
}

/// What a request asks the service to do.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Action {
    /// Applies the commands in order as one atomic batch: all of them or none.
    Edit {
        /// The commands. Each applies to the result of the ones before it.
        commands: Vec<Command>,
        /// Whether the notes the batch touches must be playable.
        playability: Playability,
    },
    /// Undoes the most recent transaction on the Undo stack.
    Undo,
    /// Redoes the most recently undone transaction.
    Redo,
    /// Undoes the named transaction, which must be the most recent one on the
    /// Undo stack. Where [`Action::Undo`] undoes whatever is newest, this
    /// refuses when later work sits above the named transaction, so it never
    /// undoes the musician's latest edit by mistake.
    UndoTransaction(TransactionId),
    /// Builds an isolated candidate from the commands, exactly as
    /// [`Action::Edit`] would apply them, without publishing anything. The
    /// receipt names the new [`Proposal`](crate::Proposal), which shows the
    /// change and the identities reserved for new entities.
    Propose {
        /// The commands. Each applies to the result of the ones before it.
        commands: Vec<Command>,
        /// Whether the notes the batch touches must be playable.
        playability: Playability,
    },
    /// Publishes a reviewed proposal as one transaction, at most once.
    ///
    /// Only the trusted caller of the service can approve. The proposal must
    /// still be open, the review must be its latest unrevoked review and
    /// nothing the proposal read may have changed since it was built.
    Approve {
        /// The proposal to publish.
        proposal: ProposalId,
        /// The review that the trusted caller recorded for it.
        review: ReviewId,
    },
    /// Withdraws an open proposal so that it can never be approved. The
    /// identities it reserved stay retired.
    Discard {
        /// The proposal to withdraw.
        proposal: ProposalId,
    },
}

/// What a batch promises about the notes it creates or changes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Playability {
    /// Commits valid music even when a touched note cannot be played as
    /// stored, and lists its diagnostics in the receipt.
    Report,
    /// Rejects the whole batch when a note it creates or changes has a
    /// playability diagnostic in the result. A note counts as changed when it
    /// differs from the snapshot or its event's written value changed. A note
    /// that a command names but leaves as it was does not count.
    Require,
}

/// One musical edit within a batch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    /// Inserts a new event with one note into a voice. The service issues the
    /// event and note identities.
    InsertNote {
        /// The voice that receives the event.
        voice: VoiceSlot,
        /// The measure and local onset of the new event.
        position: MeasurePosition,
        /// The written value, which gives the length.
        value: WrittenValue,
        /// The pitch and stop of the note.
        input: NoteInput,
    },
    /// Inserts a rest: an event that occupies its time without a note.
    InsertRest {
        /// The voice that receives the rest.
        voice: VoiceSlot,
        /// The measure and local onset of the rest.
        position: MeasurePosition,
        /// The written value, which gives the length.
        value: WrittenValue,
    },
    /// Adds a note to an event, so that the event becomes or extends a chord.
    /// The new note shares the event's onset and length.
    AddChordTone {
        /// The event that receives the note. It must not be a rest.
        event: EventRef,
        /// The pitch and stop of the new note.
        input: NoteInput,
    },
    /// Moves a note to another stop, as a tablature edit does. When the stop
    /// sounds another pitch, `key` spells it.
    ChangeFret {
        /// The note to move.
        note: NoteId,
        /// The new string and fret, counted from the capo.
        fingering: Fingering,
        /// The concert key that spells a new pitch.
        key: KeySignature,
    },
    /// Changes the written pitch of a note, as a notation edit does.
    ChangeWrittenPitch {
        /// The note to change.
        note: NoteId,
        /// The requested written pitch, whose spelling is kept.
        written: SpelledPitch,
        /// The string to play it on. `None` keeps the note's string, which
        /// must be able to play the pitch.
        string: Option<StringNumber>,
    },
    /// Gives an event another written value and so another length. The onset
    /// stays. Shortening leaves the rest of the old span empty.
    ChangeDuration {
        /// The event to change.
        event: EventRef,
        /// The new written value.
        value: WrittenValue,
    },
    /// Deletes an event and all of its notes, leaving its time empty.
    DeleteEvent {
        /// The event to delete.
        event: EventRef,
    },
    /// Sets the tempo from a position on, adding a change there or replacing
    /// the change already there. Everything after it plays at another time,
    /// while the written music stays as it is.
    SetTempo {
        /// Where the tempo starts, on the linear performance axis.
        at: PerformancePosition,
        /// The tempo as written.
        mark: TempoMark,
    },
    /// Removes the tempo change at a position, so the tempo before it goes
    /// on. The change at the origin cannot be removed.
    RemoveTempo {
        /// The position of the change.
        at: PerformancePosition,
    },
    /// Plays the measures in another order, for example without a repeat.
    /// A clip whose link names an occurrence that the new order removes or
    /// moves must be unlinked first, so no recording moves silently.
    ChangeForm {
        /// The measures in the order the performance plays them.
        order: Vec<MeasureId>,
    },
    /// Places a range of a source on an audio track. The service issues the
    /// clip's identity.
    AddClip {
        /// The track that receives the clip.
        track: TrackId,
        /// The source to play.
        source: SourceId,
        /// The frames of the source to play.
        range: SourceRange,
        /// Where the source's first frame sits.
        anchor: Anchor,
        /// The written occurrence the clip belongs to, linked where the form
        /// places it now.
        link: Option<Occurrence>,
    },
    /// Splits a clip at a source frame into two pieces that keep its anchor
    /// and link, so they go on sounding as one. The first piece keeps the
    /// clip's identity and the service issues the second's.
    SplitClip {
        /// The clip to split.
        clip: ClipId,
        /// The source frame where the second piece starts, strictly inside
        /// the clip's range.
        at: SourceFrame,
    },
    /// Removes a clip's link to a written occurrence. The clip stays where
    /// its anchor puts it.
    UnlinkClip {
        /// The clip.
        clip: ClipId,
    },
}

/// How a new note is entered.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum NoteInput {
    /// Through tablature: a stop, whose pitch the concert `key` spells.
    Fret {
        /// The string and fret, counted from the capo.
        fingering: Fingering,
        /// The concert key that spells the pitch.
        key: KeySignature,
    },
    /// Through notation: a written pitch, played on a chosen string.
    Written {
        /// The written pitch, whose spelling is kept.
        pitch: SpelledPitch,
        /// The string that plays it.
        string: StringNumber,
    },
}

/// The event that a command targets.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum EventRef {
    /// An event of the project, named by its identity.
    Existing(EventId),
    /// The event that an earlier command of the same batch inserted, named by
    /// the index of that command. This is the only way to name a new event
    /// within its batch: its identity is issued while the batch applies, and
    /// a raw identity never reaches it before the batch commits.
    Inserted(usize),
}

/// What one command of a committed batch did, in the order of the commands.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommandResult {
    /// A note was inserted as a new event.
    NoteInserted {
        /// The new event.
        event: EventId,
        /// The new note.
        note: NoteId,
    },
    /// A rest was inserted.
    RestInserted {
        /// The new rest.
        event: EventId,
    },
    /// A note was added to an event.
    ChordToneAdded {
        /// The event that holds the chord.
        event: EventId,
        /// The new note.
        note: NoteId,
    },
    /// A note was moved to a stop.
    FretChanged {
        /// The note.
        note: NoteId,
    },
    /// A note was given a written pitch.
    WrittenPitchChanged {
        /// The note.
        note: NoteId,
    },
    /// An event was given a written value.
    DurationChanged {
        /// The event.
        event: EventId,
    },
    /// An event was deleted together with its notes.
    EventDeleted {
        /// The deleted event.
        event: EventId,
        /// Its deleted notes, in stored order. A rest had none.
        notes: Vec<NoteId>,
    },
    /// A tempo was set from a position on.
    TempoSet {
        /// Where it starts.
        at: PerformancePosition,
    },
    /// The tempo change at a position was removed.
    TempoRemoved {
        /// Where it was.
        at: PerformancePosition,
    },
    /// The measures play in another order.
    FormChanged,
    /// A clip was placed on a track.
    ClipAdded {
        /// The track.
        track: TrackId,
        /// The new clip.
        clip: ClipId,
    },
    /// A clip was split in two.
    ClipSplit {
        /// The first piece, which keeps the clip's identity.
        clip: ClipId,
        /// The second piece.
        piece: ClipId,
    },
    /// A clip's link to an occurrence was removed.
    ClipUnlinked {
        /// The clip.
        clip: ClipId,
    },
}

/// A span of one voice within one measure that a transaction changed.
///
/// A receipt lists one span for each voice and measure whose music changed,
/// covering every event added, deleted or changed there, in the order the
/// batch first touched them. A command that leaves its target as it was adds
/// no span.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RegionSpan {
    /// The voice slot.
    pub voice: VoiceSlot,
    /// The measure.
    pub measure: MeasureId,
    /// The first changed local offset.
    pub start: LocalOffset,
    /// The exclusive end of the changed range.
    pub end: LocalOffset,
}

/// A change of when or how the music plays, beyond the written notes.
///
/// A receipt lists these next to its [`RegionSpan`]s, so a client knows which
/// timing and which clips to show again.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PlacementChange {
    /// The tempo changed from this performance position on, so everything
    /// after it plays at another time.
    Tempo {
        /// The earliest position whose tempo changed.
        from: PerformancePosition,
    },
    /// The order in which the measures play changed.
    Form,
    /// A clip of a track was added, split or unlinked.
    Clip {
        /// The track.
        track: TrackId,
        /// The clip.
        clip: ClipId,
    },
}

/// Why one command of a batch could not apply. The batch changes nothing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Rejection {
    /// The score has no voice in this slot.
    UnknownVoice(VoiceSlot),
    /// The timeline has no measure with this identity.
    UnknownMeasure(MeasureId),
    /// No event has this identity, for example because an earlier command
    /// of the batch deleted it.
    UnknownEvent(EventId),
    /// No note has this identity, for example because an earlier command of
    /// the batch deleted its event.
    UnknownNote(NoteId),
    /// [`EventRef::Inserted`] names a command that comes later or inserted
    /// no event.
    NotInserted(usize),
    /// A rest cannot hold a chord tone. Delete the rest and insert a note.
    RestHasNoNotes(EventId),
    /// The event would end after the end of its measure.
    MeasureOverflow {
        /// The measure and onset of the event.
        position: MeasurePosition,
        /// The exclusive end it would have.
        end: LocalOffset,
        /// The actual length of the measure.
        measure_length: OrdinaryLength,
    },
    /// The event would overlap another event of the same voice. Notes that
    /// sound together in one voice belong in one chord.
    Overlap {
        /// The voice.
        voice: VoiceSlot,
        /// The event it would overlap.
        other: EventId,
    },
    /// A value of the event cannot be represented, such as its end.
    Value(ValueError),
    /// The requested note cannot exist on the instrument.
    Note(EditError),
    /// The note's string cannot play the written pitch. These stops can,
    /// string 1 first. Name one string in the command.
    ChooseString(Vec<Fingering>),
    /// No string of the instrument can play the written pitch.
    NoPlayableString,
    /// Every identity value has been issued, so no new event or note can be
    /// created in this project.
    IdentitiesExhausted,
    /// The tempo map that the command would leave is invalid, for example
    /// beyond the exact precision a map supports.
    Tempo(TempoError),
    /// No tempo change lies at this position.
    NoTempoChange(PerformancePosition),
    /// The tempo change at the origin cannot be removed. Set another tempo
    /// there instead.
    OriginTempo,
    /// The order of measures is invalid.
    Form(StructureError),
    /// The new order would remove or move an occurrence that a clip links
    /// to. Unlink the clip first.
    LinkedOccurrence {
        /// The clip.
        clip: ClipId,
        /// The occurrence it links to.
        occurrence: Occurrence,
    },
    /// The form does not play this occurrence.
    MissingOccurrence(Occurrence),
    /// The project has no audio track with this identity.
    UnknownTrack(TrackId),
    /// The project has no source with this identity.
    UnknownSource(SourceId),
    /// No clip has this identity, for example because the batch created it.
    UnknownClip(ClipId),
    /// The track already holds [`Track::MAX_CLIPS`](crate::Track::MAX_CLIPS)
    /// clips, so it cannot take another or split one.
    TooManyClips(TrackId),
    /// The range ends after the last frame of its source.
    RangeBeyondSource {
        /// The source.
        source: SourceId,
        /// The exclusive end of the range.
        end: SourceFrame,
        /// The number of frames the source holds.
        frames: u64,
    },
    /// A split must fall strictly inside the clip's range.
    SplitOutsideClip {
        /// The clip.
        clip: ClipId,
        /// The requested source frame.
        at: SourceFrame,
    },
}

impl fmt::Display for Rejection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownVoice(voice) => write!(formatter, "the score has no voice {voice:?}"),
            Self::UnknownMeasure(measure) => {
                write!(formatter, "the timeline has no measure {measure:?}")
            }
            Self::UnknownEvent(event) => write!(formatter, "the score has no event {event:?}"),
            Self::UnknownNote(note) => write!(formatter, "the score has no note {note:?}"),
            Self::NotInserted(index) => write!(
                formatter,
                "command {index} of the batch did not insert an event before this command"
            ),
            Self::RestHasNoNotes(event) => {
                write!(
                    formatter,
                    "event {event:?} is a rest and cannot hold a chord tone"
                )
            }
            Self::MeasureOverflow {
                position,
                end,
                measure_length,
            } => write!(
                formatter,
                "an event at {} would end at {end} quarter notes into measure {:?}, which holds {measure_length} quarter notes",
                position.offset(),
                position.measure()
            ),
            Self::Overlap { voice, other } => write!(
                formatter,
                "the event would overlap event {other:?} in voice {voice:?}"
            ),
            Self::Value(error) => error.fmt(formatter),
            Self::Note(error) => error.fmt(formatter),
            Self::ChooseString(choices) => write!(
                formatter,
                "the note's string cannot play the written pitch; choose one of {} strings",
                choices.len()
            ),
            Self::NoPlayableString => {
                formatter.write_str("no string of the instrument can play the written pitch")
            }
            Self::IdentitiesExhausted => {
                formatter.write_str("the project has issued every identity value")
            }
            Self::Tempo(error) => write!(formatter, "the tempo map would be invalid: {error}"),
            Self::NoTempoChange(at) => write!(formatter, "no tempo change lies at quarter {at}"),
            Self::OriginTempo => {
                formatter.write_str("the tempo at the origin can be replaced but not removed")
            }
            Self::Form(error) => write!(formatter, "the order of measures is invalid: {error}"),
            Self::LinkedOccurrence { clip, occurrence } => write!(
                formatter,
                "clip {clip:?} links to {occurrence:?}, which the new order removes or moves"
            ),
            Self::MissingOccurrence(occurrence) => {
                write!(formatter, "the form does not play {occurrence:?}")
            }
            Self::UnknownTrack(track) => write!(formatter, "the project has no track {track:?}"),
            Self::UnknownSource(source) => {
                write!(formatter, "the project has no source {source:?}")
            }
            Self::UnknownClip(clip) => write!(formatter, "the project has no clip {clip:?}"),
            Self::TooManyClips(track) => write!(
                formatter,
                "track {track:?} already holds the most clips a track may hold"
            ),
            Self::RangeBeyondSource {
                source,
                end,
                frames,
            } => write!(
                formatter,
                "a range up to frame {} exceeds the {frames} frames of source {source:?}",
                end.get()
            ),
            Self::SplitOutsideClip { clip, at } => {
                write!(
                    formatter,
                    "frame {} does not lie inside clip {clip:?}",
                    at.get()
                )
            }
        }
    }
}

impl std::error::Error for Rejection {}
