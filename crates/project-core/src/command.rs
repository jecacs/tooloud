//! The typed intent that clients submit to the command service.
//!
//! A [`Request`] names the project, the session, the revision the client last
//! saw and an operation identity. It carries one [`Action`]: a batch of
//! [`Command`]s, Undo or Redo. Commands use the musician's terms and name
//! their targets by identity. They also carry the musical context that the
//! service needs, such as the key that spells a pitch entered by fret. The
//! service computes each change on its own snapshot. A trusted placement may
//! carry captured note contents, with identities issued by the service.

use std::fmt;

use crate::{
    Alteration, Anchor, BeatText, Clef, ClipId, Dynamic, EditError, EventId, Fingering,
    FrettedArticulation, FrettedBend, FrettedInstrument, FrettedVibrato, GraceEventId, GraceKind,
    InstrumentAssignment, KeySignature, LocalOffset, MeasureId, MeasureKind, MeasurePosition,
    NoteContent, NoteId, Occurrence, OperationId, OrdinaryLength, PartId, PercussionSoundId,
    PerformancePosition, PickStroke, ProjectId, ProposalId, RepeatMarker, RepeatSection, ReviewId,
    Revision, SectionLabel, SessionId, SongMetadata, SourceFrame, SourceId, SourceRange,
    SpelledPitch, StaffId, StringNumber, StructureError, TempoError, TempoMark, TimeSignature,
    TrackId, TransactionId, TransitionKind, ValueError, VoiceNumber, VoiceSlot, WrittenValue,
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
    /// Builds an isolated candidate from commands available to proposals
    /// using the same validation as [`Action::Edit`]. The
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

/// One project edit within a batch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    /// Replaces all three authored song credits in a trusted local edit.
    SetSongMetadata {
        /// The complete set of credits, including empty fields.
        metadata: SongMetadata,
    },
    /// Sets or clears a rehearsal label in a trusted local edit.
    SetSection {
        /// The existing written measure.
        measure: MeasureId,
        /// The complete label, or absence to clear it.
        label: Option<SectionLabel>,
    },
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
    /// Places a captured ordinary chord or explicit rest with fresh identities.
    /// Only accepted in a trusted, local [`Action::Edit`].
    PlaceEvent {
        /// The voice that receives the event.
        voice: VoiceSlot,
        /// The destination bar.
        measure: MeasureRef,
        /// The local onset in that bar.
        offset: LocalOffset,
        /// The written value, which gives the length.
        value: WrittenValue,
        /// The exact ordered chord contents. An empty list places a rest.
        notes: Vec<NoteContent>,
        /// The written gesture shared by a captured fretted attack.
        tremolo_bar_vibrato: Option<FrettedVibrato>,
        /// The written pick direction shared by a captured fretted event.
        pick_stroke: Option<PickStroke>,
        /// The plain-text instruction on a captured fretted event.
        beat_text: Option<BeatText>,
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
    /// Sets or clears Let ring on one ordinary fretted note. The event's
    /// written duration stays the same. Only accepted in a trusted, local
    /// [`Action::Edit`].
    SetLetRing {
        /// The existing note to mark or clear.
        note: NoteId,
        /// Whether the note will carry the marking.
        enabled: bool,
    },
    /// Sets or clears Palm mute on one ordinary fretted note. The event's
    /// written duration stays the same. Clear any other mark first. Only
    /// accepted in a trusted, local [`Action::Edit`].
    SetPalmMute {
        /// The existing note to mark or clear.
        note: NoteId,
        /// Whether the note will carry the marking.
        enabled: bool,
    },
    /// Sets or clears one articulation on an ordinary fretted note. Clear
    /// any existing mark before enabling a different one. The underlying
    /// pitch, stop and rhythm are retained. Ghost, harmonics and tremolo
    /// picking require a playable stop without a tie, transition or shared
    /// tremolo-bar gesture. Only accepted in a trusted, local [`Action::Edit`].
    SetArticulation {
        /// The existing note to mark or clear.
        note: NoteId,
        /// The articulation to set or clear.
        articulation: FrettedArticulation,
        /// Whether the named articulation should be present.
        enabled: bool,
    },
    /// Sets, replaces or clears written vibrato on an ordinary fretted note.
    /// Clear a different mark or remove ties first. Only accepted in a trusted,
    /// local [`Action::Edit`].
    SetVibrato {
        /// The existing note to mark or clear.
        note: NoteId,
        /// The written strength, or `None` to remove it.
        vibrato: Option<FrettedVibrato>,
    },
    /// Sets, replaces or clears a bend on one stopped fretted tone. Clear
    /// competing marks or links first. Only accepted in a trusted, local
    /// [`Action::Edit`].
    SetBend {
        /// The existing note to mark or clear.
        note: NoteId,
        /// The written curve, or `None` to remove it.
        bend: Option<FrettedBend>,
    },
    /// Sets, replaces or clears written tremolo-bar vibrato on an ordinary
    /// fretted attack. Only accepted in a trusted, local [`Action::Edit`].
    SetTremoloBarVibrato {
        /// The existing event to mark or clear.
        event: EventId,
        /// The written strength, or `None` to remove it.
        vibrato: Option<FrettedVibrato>,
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
    /// Changes the percussion sound identity of an unpitched percussion note,
    /// keeping its note identity.
    ChangePercussionSound {
        /// The percussion note to update.
        note: NoteId,
        /// The target sound identity in the part's percussion kit.
        sound: PercussionSoundId,
    },
    /// Retunes a fretted part (tuning, highest fret, capo or transposition)
    /// under an explicit policy choosing between preserving frets and
    /// preserving sounding pitches.
    RetunePart {
        /// The fretted part to retune.
        part: PartId,
        /// The new fretted instrument specification.
        instrument: FrettedInstrument,
        /// Whether existing notes keep their frets or their sounding pitches.
        policy: RetunePolicy,
    },
    /// Remaps the MIDI note of one named sound in a percussion part's kit.
    /// Every note referencing `sound` keeps its stable [`PercussionSoundId`].
    RemapPercussion {
        /// The percussion part.
        part: PartId,
        /// The sound identity to remap.
        sound: PercussionSoundId,
        /// The new MIDI note (`0..=127`), or `None` to leave it unmapped.
        midi: Option<u8>,
    },
    /// Changes the accidental of a pitched or fretted note while preserving
    /// its written step name and octave.
    ChangeAccidental {
        /// The note to alter.
        note: NoteId,
        /// The new written accidental.
        alteration: Alteration,
        /// Optional string choice on a fretted instrument when the current
        /// string cannot play the altered pitch.
        string: Option<StringNumber>,
    },
    /// Deletes a single note from a chord or grace chord, or deletes its
    /// containing event when it is the sole note. Removes the note’s ties
    /// and transitions.
    DeleteNote {
        /// The note to delete.
        note: NoteId,
    },
    /// Inserts a zero-duration grace event with one note at `(position, sequence)`.
    InsertGraceNote {
        /// The voice receiving the grace event.
        voice: VoiceSlot,
        /// The measure and local offset the grace event attaches to.
        position: MeasurePosition,
        /// Sequence order among grace events at the same position.
        sequence: u16,
        /// Acciaccatura or appoggiatura.
        kind: GraceKind,
        /// The notated value displayed for the grace event.
        value: WrittenValue,
        /// Pitch/stop or percussion sound of the grace note.
        input: NoteInput,
    },
    /// Deletes a grace event and all of its notes.
    DeleteGraceEvent {
        /// The grace event to delete.
        grace: GraceEventId,
    },
    /// Adds an explicit rhythmic tie between two compatible ordinary notes.
    AddTie {
        /// Source note.
        from: NoteRef,
        /// Destination note.
        to: NoteRef,
    },
    /// Removes an existing tie between two notes.
    RemoveTie {
        /// Source note.
        from: NoteId,
        /// Destination note.
        to: NoteId,
    },
    /// Sets or clears a written fretted relation in a trusted local edit.
    SetTransition {
        /// Source note.
        from: NoteRef,
        /// Destination note.
        to: NoteRef,
        /// A kind replaces the exact pair. None clears it.
        kind: Option<TransitionKind>,
    },
    /// Sets or replaces a clef on a staff at `position`.
    SetClef {
        /// The target staff.
        staff: StaffId,
        /// Where the clef takes effect.
        position: MeasurePosition,
        /// The clef.
        clef: Clef,
    },
    /// Removes an existing clef change on a staff at `position`.
    RemoveClef {
        /// The target staff.
        staff: StaffId,
        /// The position of the clef change to remove.
        position: MeasurePosition,
    },
    /// Sets or replaces the written key signature of a pitched/fretted staff at `measure`.
    SetWrittenKey {
        /// The target staff.
        staff: StaffId,
        /// The measure where the key signature takes effect.
        measure: MeasureId,
        /// The written key signature shown on this staff.
        key: KeySignature,
    },
    /// Removes an existing written key change on a staff at `measure`.
    RemoveWrittenKey {
        /// The target staff.
        staff: StaffId,
        /// The measure of the key change to remove.
        measure: MeasureId,
    },
    /// Sets or replaces a dynamic marking on a staff (staff-wide or voice-scoped).
    SetDynamic {
        /// The target staff.
        staff: StaffId,
        /// Where the dynamic applies.
        position: MeasurePosition,
        /// Optional voice scope (`None` for staff-wide).
        voice: Option<VoiceNumber>,
        /// The dynamic level.
        dynamic: Dynamic,
    },
    /// Removes an existing dynamic marking on a staff at `(position, voice)`.
    RemoveDynamic {
        /// The target staff.
        staff: StaffId,
        /// Position of the dynamic.
        position: MeasurePosition,
        /// Optional voice scope (`None` for staff-wide).
        voice: Option<VoiceNumber>,
    },
    /// Sets or replaces an authored bar-relative tempo mark on the timeline.
    SetWrittenTempo {
        /// Written position of the tempo mark.
        position: MeasurePosition,
        /// The tempo mark.
        mark: TempoMark,
    },
    /// Removes an authored bar-relative tempo mark at `position`.
    RemoveWrittenTempo {
        /// Written position of the tempo mark to remove.
        position: MeasurePosition,
    },
    /// Sets, replaces or clears (when plain) ordinary repeat markers on a measure.
    SetRepeatMarkers {
        /// The repeat marker to apply to its measure.
        marker: RepeatMarker,
    },
    /// Changes a complete repeat section and its performed order together.
    /// Available to trusted local edits only.
    SetRepeatSection {
        /// Start of the old section, absent when creating a section.
        replace: Option<MeasureId>,
        /// Complete new section, absent when clearing the named section.
        section: Option<RepeatSection>,
    },
    /// Adds a new part with freshly minted part and staff identities.
    /// Creates a score when called on an audio-only project.
    AddPart {
        /// Instrument assignment for the new part.
        instrument: InstrumentAssignment,
        /// Number of source staves (`1..=Part::MAX_STAVES`).
        staves: u8,
        /// Number of initial empty voices per staff (`1..=Staff::MAX_VOICES`).
        voices_per_staff: u8,
    },
    /// Deletes a part and cleans up all ties and transitions referencing its notes.
    DeletePart {
        /// The part to delete.
        part: PartId,
    },
    /// Moves an existing part in score order, preserving its identity and music.
    /// A part already at the requested position, including its own anchor, stays in place.
    MovePart {
        /// The part to move.
        part: PartId,
        /// The anchor part, or `None` to move to the end of the score.
        before: Option<PartId>,
    },
    /// Adds a new source staff with initial empty voices to an existing part.
    AddStaff {
        /// The owning part.
        part: PartId,
        /// Number of initial empty voices (`1..=Staff::MAX_VOICES`).
        voices: u8,
    },
    /// Deletes a source staff and cleans up all ties and transitions referencing its notes.
    DeleteStaff {
        /// The staff to delete.
        staff: StaffId,
    },
    /// Adds an empty voice to an existing staff.
    AddVoice {
        /// The owning staff.
        staff: StaffId,
        /// The new voice number (must not already exist on `staff`).
        voice: VoiceNumber,
    },
    /// Inserts a new measure into the written grid (and optionally into the
    /// performance form).
    InsertMeasure {
        /// Insert before this measure, or append at the end of the grid when `None`.
        before: Option<MeasureId>,
        /// Actual length of the new measure.
        length: OrdinaryLength,
        /// Optional time signature.
        time_signature: Option<TimeSignature>,
        /// Regular or pickup kind.
        kind: MeasureKind,
        /// Whether to splice the measure into the current form or add to the grid only.
        form: MeasureFormPlacement,
    },
    /// Changes a measure's actual length, time signature or regular/pickup kind.
    SetMeasureLength {
        /// The measure to update.
        measure: MeasureId,
        /// New actual length.
        length: OrdinaryLength,
        /// Optional time signature.
        time_signature: Option<TimeSignature>,
        /// Regular or pickup kind.
        kind: MeasureKind,
    },
    /// Deletes a measure from the grid and form, removing all events, grace
    /// events, ties, transitions, staff markings, repeat markers, written
    /// tempos and the section label attached to it. Refuses if it is the last measure,
    /// empties the form, or breaks any clip's [`OccurrenceLink`](crate::OccurrenceLink).
    DeleteMeasure {
        /// The measure to delete.
        measure: MeasureId,
    },
    /// Copies written music (events, grace events, internal ties and written
    /// transitions) from `source` measures into consecutive measures starting
    /// at `target_start`, minting fresh identities for every copied entity
    /// and dropping boundary-crossing ties.
    ///
    /// The copy fills the voices that the parts in its scope hold when it
    /// runs. A proposal or a change of a work version that holds it therefore
    /// reads the grid, the instrument of each of those parts, which a new or
    /// deleted staff or voice advances, and for [`CopyScope::AllParts`] the
    /// parts of the score. It is stale once they change.
    CopyMeasures {
        /// Ordered source measures to copy.
        source: Vec<MeasureId>,
        /// First destination measure in the grid.
        target_start: MeasureId,
        /// Whether to copy all parts or a specific subset.
        scope: CopyScope,
    },
}

/// How [`Command::InsertMeasure`] updates the performance form.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MeasureFormPlacement {
    /// Splice the new measure into the form right before `before` (or at the
    /// end when `before` is `None`). Refuses with
    /// [`Rejection::AmbiguousFormPlacement`] when `before` does not appear
    /// exactly once in the form.
    InForm,
    /// Insert a complete metered bar before the existing complete metered first
    /// bar and copy its opening staff markings. The score must play in written
    /// order with a single performed tempo and no written tempo marks.
    /// Available to trusted local edits only.
    InFormWithOpeningContext,
    /// Add the measure to the written grid only, leaving the current form and
    /// all clip links untouched.
    GridOnly,
}

/// Which parts [`Command::CopyMeasures`] copies.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CopyScope {
    /// Copy every part that the score holds when the command runs.
    AllParts,
    /// Copy only the listed parts.
    Parts(Vec<PartId>),
}

/// The note that a command (such as [`Command::AddTie`]) targets.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum NoteRef {
    /// A note already in the project snapshot before this batch.
    Existing(NoteId),
    /// A note created by an earlier [`Command::InsertNote`] or
    /// [`Command::AddChordTone`] command in the same batch, by command index.
    Inserted(usize),
    /// An ordinary tone created by an earlier [`Command::PlaceEvent`] in the same batch.
    Placed {
        /// Zero-based index of the placement command.
        command: usize,
        /// Zero-based index in [`CommandResult::EventPlaced`]'s notes.
        tone: usize,
    },
}

/// An explicit string choice for one note during a pitch-preserving retune.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RetuneChoice {
    /// The note to place on `string`.
    pub note: NoteId,
    /// The chosen string on the new instrument.
    pub string: StringNumber,
}

/// One note whose current string cannot preserve its pitch and articulation
/// after a retune, together with each eligible stop on the new neck.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RetuneAmbiguity {
    /// The note needing a string choice.
    pub note: NoteId,
    /// Its preserved spelled sounding pitch.
    pub sounding: SpelledPitch,
    /// Playable stops on the new instrument, string 1 first. Never empty.
    pub choices: Vec<Fingering>,
}

/// How existing notes of a fretted part adapt when the instrument is retuned.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RetunePolicy {
    /// Preserve every note's string and relative fret and recompute changed
    /// sounding pitches using the active key or `fallback_key`.
    PreserveFrets {
        /// Concert key used to spell changed pitches when no staff key applies.
        fallback_key: KeySignature,
    },
    /// Preserve every note's spelled sounding pitch and any harmonic key on
    /// the new instrument. If the current string is ineligible and alternatives
    /// exist, [`Rejection::RetuneChoices`] asks for an explicit string.
    PreservePitches {
        /// Explicit string selections for notes needing a string change.
        choices: Vec<RetuneChoice>,
    },
}

/// How a new note is entered.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum NoteInput {
    /// Through tablature: a stop on a fretted instrument, whose pitch the
    /// concert `key` spells.
    Fret {
        /// The string and fret, counted from the capo.
        fingering: Fingering,
        /// The concert key that spells the pitch.
        key: KeySignature,
    },
    /// Through notation on a fretted instrument: a written pitch played on a
    /// chosen string.
    Written {
        /// The written pitch, whose spelling is kept.
        pitch: SpelledPitch,
        /// The string that plays it.
        string: StringNumber,
    },
    /// Through notation on a non-fretted pitched instrument (such as piano or
    /// B♭ clarinet): a written pitch, with no string or fret.
    Pitched {
        /// The written pitch, whose spelling is kept and transposed once to
        /// sounding pitch.
        written: SpelledPitch,
    },
    /// On an unpitched percussion kit: a stable percussion sound identity.
    Percussion {
        /// The named sound identity in the part's percussion kit.
        sound: PercussionSoundId,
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

/// The measure that a placement targets.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MeasureRef {
    /// A measure that existed before this batch and is still present.
    Existing(MeasureId),
    /// The measure created by an earlier [`Command::InsertMeasure`] in this batch,
    /// named by its zero-based command index.
    Inserted(usize),
}

impl Command {
    /// The most voice bars one [`Command::CopyMeasures`] may visit: the voices
    /// it copies times the source bars it selects, each source bar counted
    /// once per selection.
    ///
    /// A copy plans every visited voice bar before it changes anything, so
    /// this bounds the work of planning a copy whose result is empty or
    /// refused. 4,194,304 covers 128 voices across 32,768 bars, and a larger
    /// copy is refused with [`Rejection::CopyTooLarge`] rather than slowly
    /// planned.
    pub const MAX_COPY_CELLS: usize = 4_194_304;
}

/// What one command of a committed batch did, in the order of the commands.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommandResult {
    /// The batch assigned the song credits.
    SongMetadataSet,
    /// The batch assigned or cleared a rehearsal label.
    SectionSet {
        /// The written measure holding the label.
        measure: MeasureId,
    },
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
    /// A captured ordinary chord or explicit rest was placed.
    EventPlaced {
        /// The new event.
        event: EventId,
        /// The new note identities in input order. Empty for a rest.
        notes: Vec<NoteId>,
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
    /// Let ring was assigned on the note.
    LetRingChanged {
        /// The note.
        note: NoteId,
    },
    /// Palm mute was assigned on the note.
    PalmMuteChanged {
        /// The note.
        note: NoteId,
    },
    /// The note's articulation was set or cleared.
    ArticulationChanged {
        /// The note.
        note: NoteId,
    },
    /// The note's written vibrato was set, replaced or cleared.
    VibratoChanged {
        /// The note.
        note: NoteId,
    },
    /// The note's bend was set, replaced or cleared.
    BendChanged {
        /// The note.
        note: NoteId,
    },
    /// The attack's written tremolo-bar vibrato was set, replaced or cleared.
    TremoloBarVibratoChanged {
        /// The event.
        event: EventId,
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
    /// Checked a repeat section edit, including an exact replacement no-op.
    RepeatSectionChanged,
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
    /// A percussion note was switched to another sound identity in its kit.
    PercussionSoundChanged {
        /// The note.
        note: NoteId,
    },
    /// A fretted part's instrument assignment was retuned.
    PartRetuned {
        /// The part.
        part: PartId,
    },
    /// A percussion kit sound's MIDI mapping was updated.
    PercussionRemapped {
        /// The part.
        part: PartId,
        /// The remapped sound identity.
        sound: PercussionSoundId,
    },
    /// A note's accidental was changed.
    AccidentalChanged {
        /// The note.
        note: NoteId,
    },
    /// One note was deleted from a chord or grace event (removing the event
    /// when it was the sole note).
    NoteDeleted {
        /// The deleted note.
        note: NoteId,
        /// Whether its containing event was also deleted.
        event_deleted: bool,
    },
    /// A grace event with one note was inserted.
    GraceNoteInserted {
        /// The new grace event.
        grace: GraceEventId,
        /// The new grace note.
        note: NoteId,
    },
    /// A grace event and its notes were deleted.
    GraceEventDeleted {
        /// The deleted grace event.
        grace: GraceEventId,
        /// Its deleted notes.
        notes: Vec<NoteId>,
    },
    /// A tie was added.
    TieAdded {
        /// Source note.
        from: NoteId,
        /// Destination note.
        to: NoteId,
    },
    /// A tie was removed.
    TieRemoved {
        /// Source note.
        from: NoteId,
        /// Destination note.
        to: NoteId,
    },
    /// The requested kind is now set or cleared for this pair.
    TransitionSet {
        /// Source note.
        from: NoteId,
        /// Destination note.
        to: NoteId,
        /// The resulting kind, if present.
        kind: Option<TransitionKind>,
    },
    /// A clef change was set or replaced on a staff.
    ClefSet {
        /// The staff.
        staff: StaffId,
        /// The position.
        position: MeasurePosition,
    },
    /// A clef change was removed from a staff.
    ClefRemoved {
        /// The staff.
        staff: StaffId,
        /// The position.
        position: MeasurePosition,
    },
    /// A written key signature was set or replaced on a staff.
    WrittenKeySet {
        /// The staff.
        staff: StaffId,
        /// The measure.
        measure: MeasureId,
    },
    /// A written key change was removed from a staff.
    WrittenKeyRemoved {
        /// The staff.
        staff: StaffId,
        /// The measure.
        measure: MeasureId,
    },
    /// A dynamic marking was set or replaced on a staff.
    DynamicSet {
        /// The staff.
        staff: StaffId,
        /// The position.
        position: MeasurePosition,
        /// Optional voice scope.
        voice: Option<VoiceNumber>,
    },
    /// A dynamic marking was removed from a staff.
    DynamicRemoved {
        /// The staff.
        staff: StaffId,
        /// The position.
        position: MeasurePosition,
        /// Optional voice scope.
        voice: Option<VoiceNumber>,
    },
    /// An authored bar-relative tempo mark was set or replaced.
    WrittenTempoSet {
        /// The written position.
        position: MeasurePosition,
    },
    /// An authored bar-relative tempo mark was removed.
    WrittenTempoRemoved {
        /// The written position.
        position: MeasurePosition,
    },
    /// Ordinary repeat markers on a measure were updated or cleared.
    RepeatMarkersSet {
        /// The measure.
        measure: MeasureId,
    },
    /// A new part was added to the score.
    PartAdded {
        /// The new part identity.
        part: PartId,
        /// Its new source staff identities.
        staves: Vec<StaffId>,
    },
    /// A part was deleted from the score.
    PartDeleted {
        /// The deleted part identity.
        part: PartId,
    },
    /// A part order command was processed, including an unchanged position.
    PartMoved {
        /// The part named by the command.
        part: PartId,
        /// The requested anchor, or `None` for the end of the score.
        before: Option<PartId>,
    },
    /// A new source staff was added to a part.
    StaffAdded {
        /// The owning part.
        part: PartId,
        /// The new staff identity.
        staff: StaffId,
    },
    /// A source staff was deleted from a part.
    StaffDeleted {
        /// The owning part.
        part: PartId,
        /// The deleted staff identity.
        staff: StaffId,
    },
    /// A new empty voice was added to a staff.
    VoiceAdded {
        /// The new voice slot.
        voice: VoiceSlot,
    },
    /// A new measure was inserted into the timeline.
    MeasureInserted {
        /// The new measure identity.
        measure: MeasureId,
    },
    /// A measure's length or meter was updated.
    MeasureLengthChanged {
        /// The updated measure.
        measure: MeasureId,
    },
    /// A measure was deleted from the timeline.
    MeasureDeleted {
        /// The deleted measure.
        measure: MeasureId,
    },
    /// Measures were copied with fresh entity identities.
    MeasuresCopied {
        /// The destination measures that received copied content.
        target_measures: Vec<MeasureId>,
        /// Fresh ordinary event identities minted by the copy, voice by voice.
        events: Vec<EventId>,
        /// Fresh note identities minted by the copy, voice by voice: the
        /// ordinary notes of a voice, then its grace notes.
        notes: Vec<NoteId>,
    },
}

/// A span of one voice within one measure that a transaction changed.
///
/// A receipt lists one span for each voice and measure whose music changed,
/// covering every event added, deleted or changed there, in the order the
/// batch first touched them. The measures of a part or staff that the batch
/// deleted are not recorded when the command runs. They follow the recorded
/// ones: part by part, staff by staff and voice by voice as the score held
/// them. Within one voice the measures with ordinary events come first, in
/// grid order, and then the measures that held grace notes alone. A batch
/// that touched more than
/// [`Proposal::MAX_CELL_READS`](crate::Proposal::MAX_CELL_READS) cells stops
/// recording them; its other changed cells come last, in score order, then
/// grid order. A command that leaves its target as it was adds no span.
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
    /// [`MeasureRef::Inserted`] names a later or missing command, or one
    /// that did not insert a measure.
    NotInsertedMeasure(usize),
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
    /// A newly placed bend needs a playable stopped pitch.
    PlacedBendTarget,
    /// A newly placed bend would raise the pitch above MIDI 127.
    PlacedBendPitchOutOfRange,
    /// A newly placed tone would carry both a bend and another mark.
    PlacedBendConflictingMarks,
    /// A newly placed articulation needs a playable stop or harmonic touch.
    PlacedArticulationTarget,
    /// A newly placed harmonic would sound above MIDI 127.
    PlacedHarmonicPitchOutOfRange,
    /// A newly placed note is too short for two picked attacks.
    PlacedTremoloPickingTooShort,
    /// A newly placed Ghost, harmonic or picked tone would carry another mark.
    PlacedArticulationConflictingMarks,
    /// Let ring can only be assigned to an ordinary note.
    LetRingOnGrace(NoteId),
    /// Palm mute can only be assigned to an ordinary note.
    PalmMuteOnGrace(NoteId),
    /// The named articulation applies only to ordinary fretted notes.
    ArticulationOnGrace(NoteId),
    /// Written vibrato applies only to ordinary fretted notes.
    VibratoOnGrace(NoteId),
    /// A bend applies only to ordinary fretted notes.
    BendOnGrace(NoteId),
    /// This edit cannot assign or retain a tremolo-bar gesture on the target.
    TremoloBarVibratoTarget,
    /// The placed pick direction needs an ordinary fretted event on a fretted instrument.
    PickStrokeTarget,
    /// The placed beat text needs an ordinary fretted event on a fretted instrument.
    BeatTextTarget,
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
    /// The score has no part with this identity.
    UnknownPart(PartId),
    /// A retune targeted a part whose instrument is not fretted.
    NotFrettedPart(PartId),
    /// A percussion remap targeted a part whose instrument is not a percussion kit.
    NotPercussionPart(PartId),
    /// A pitch-preserving retune listed two string choices for the same note.
    DuplicateRetuneChoice(NoteId),
    /// A retune choice named a note that does not belong to the retuned part.
    RetuneChoiceNotInPart {
        /// The part being retuned.
        part: PartId,
        /// The note named by the choice.
        note: NoteId,
    },
    /// A pitch-preserving retune could not keep the current string for these
    /// notes, and other strings can play them. Supply explicit choices.
    RetuneChoices(Vec<RetuneAmbiguity>),
    /// A pitch-preserving retune is ambiguous for notes that this batch
    /// created. Their identities are provisional, so no choice can name them:
    /// commit the commands listed, which created them, and retune in a
    /// separate batch that names the committed notes.
    RetuneNeedsSeparateBatch {
        /// The commands of this batch, by index, that created the notes.
        created_by: Vec<usize>,
    },
    /// The voice already holds [`Voice::MAX_EVENTS`](crate::Voice::MAX_EVENTS)
    /// ordinary events.
    TooManyEvents(VoiceSlot),
    /// The voice already holds
    /// [`Voice::MAX_GRACE_EVENTS`](crate::Voice::MAX_GRACE_EVENTS) grace events.
    TooManyGraceEvents(VoiceSlot),
    /// No grace event has this identity.
    UnknownGraceEvent(GraceEventId),
    /// A grace event's local offset lies past the end of its measure.
    GraceOutOfMeasure {
        /// The position.
        position: MeasurePosition,
        /// The actual length of the measure.
        measure_length: OrdinaryLength,
    },
    /// Two grace events in one voice share `(position, sequence)`.
    DuplicateGracePosition {
        /// The voice.
        voice: VoiceSlot,
        /// The position.
        position: MeasurePosition,
        /// The sequence slot.
        sequence: u16,
    },
    /// [`NoteRef::Inserted`] names a command that did not insert an ordinary
    /// note before this command.
    NotInsertedNote(usize),
    /// [`NoteRef::Placed`] names a tone that no earlier placement produced.
    NotPlacedNote {
        /// Index of the referenced command.
        command: usize,
        /// Index of the requested tone.
        tone: usize,
    },
    /// No tie exists between `from` and `to`.
    UnknownTie {
        /// Source note.
        from: NoteId,
        /// Destination note.
        to: NoteId,
    },
    /// A tie command would violate structural tie validity.
    InvalidTie(Box<StructureError>),
    /// The pair cannot carry the requested written fretted transition.
    TransitionTarget,
    /// The score has no staff with this identity.
    UnknownStaff(StaffId),
    /// A staff already contains a voice with this number.
    DuplicateVoice(VoiceSlot),
    /// No marking exists at the requested position or measure to remove.
    MissingMarking,
    /// A marking command would violate structural marking rules.
    InvalidMarking(Box<StructureError>),
    /// Structural count argument was invalid (e.g. zero staves or voices, or
    /// exceeding a collection limit).
    InvalidStructure(Box<StructureError>),
    /// Deleting the last measure of a timeline is refused.
    LastMeasure(MeasureId),
    /// [`MeasureFormPlacement::InForm`] was requested before a measure that
    /// appears zero or more than once in the current form.
    AmbiguousFormPlacement(MeasureId),
    /// Opening insertion requires complete metered bars, written performance order
    /// and one performed tempo without written tempo marks.
    InvalidOpeningInsertion,
    /// [`Command::CopyMeasures`] was given an empty source measure list.
    EmptyCopySource,
    /// [`Command::CopyMeasures`] would visit more voice bars than
    /// [`Command::MAX_COPY_CELLS`]: the scoped voices times the selected
    /// source bars.
    CopyTooLarge {
        /// The voice bars the copy would visit.
        cells: usize,
        /// The most a copy may visit.
        limit: usize,
    },
    /// [`Command::CopyMeasures`] target range would run past the end of the grid.
    CopyTargetOutOfRange,
    /// [`CopyScope::Parts`] named an empty part list.
    EmptyCopyScope,
    /// [`Command::AddPart`] requested zero staves.
    ZeroStaves,
    /// [`Command::AddPart`] requested more than
    /// [`Part::MAX_STAVES`](crate::Part::MAX_STAVES) staves.
    TooManyNewStaves,
}

impl fmt::Display for Rejection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownVoice(voice) => write!(formatter, "the score has no voice {voice:?}"),
            Self::UnknownMeasure(measure) => {
                write!(formatter, "the timeline has no measure {measure:?}")
            }
            Self::NotInsertedMeasure(index) => write!(
                formatter,
                "command {index} of the batch did not insert a measure before this command"
            ),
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
            Self::LetRingOnGrace(note) => {
                write!(formatter, "grace note {note:?} cannot carry Let ring")
            }
            Self::PalmMuteOnGrace(note) => {
                write!(formatter, "grace note {note:?} cannot carry Palm mute")
            }
            Self::ArticulationOnGrace(note) => {
                write!(
                    formatter,
                    "grace note {note:?} cannot carry a fretted articulation"
                )
            }
            Self::VibratoOnGrace(note) => {
                write!(formatter, "grace note {note:?} cannot carry vibrato")
            }
            Self::BendOnGrace(note) => {
                write!(formatter, "grace note {note:?} cannot carry a bend")
            }
            Self::PlacedBendTarget => {
                formatter.write_str("a placed bend needs a playable stopped pitch")
            }
            Self::PlacedBendPitchOutOfRange => {
                formatter.write_str("a placed bend would exceed MIDI 127")
            }
            Self::PlacedBendConflictingMarks => {
                formatter.write_str("a placed tone with a bend cannot carry another mark")
            }
            Self::PlacedArticulationTarget => formatter
                .write_str("the placed articulation needs a playable stop and, for a harmonic, a valid touch fret"),
            Self::PlacedHarmonicPitchOutOfRange => {
                formatter.write_str("the placed harmonic would exceed MIDI 127")
            }
            Self::PlacedTremoloPickingTooShort => formatter
                .write_str("the placed tremolo picking needs a duration longer than the picking interval"),
            Self::PlacedArticulationConflictingMarks => formatter
                .write_str("a placed Ghost, harmonic or picked tone cannot carry another mark"),
            Self::TremoloBarVibratoTarget => formatter
                .write_str("tremolo-bar vibrato requires an ordinary sounding fretted attack"),
            Self::PickStrokeTarget => formatter
                .write_str("a pick direction requires fretted notes on a fretted instrument"),
            Self::BeatTextTarget => formatter
                .write_str("beat text requires fretted notes on a fretted instrument"),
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
            Self::UnknownPart(part) => write!(formatter, "the score has no part {part:?}"),
            Self::NotFrettedPart(part) => {
                write!(formatter, "part {part:?} is not a fretted instrument")
            }
            Self::NotPercussionPart(part) => {
                write!(formatter, "part {part:?} is not a percussion kit")
            }
            Self::DuplicateRetuneChoice(note) => write!(
                formatter,
                "retune choices named note {note:?} more than once"
            ),
            Self::RetuneChoiceNotInPart { part, note } => write!(
                formatter,
                "retune choice named note {note:?}, which does not belong to part {part:?}"
            ),
            Self::RetuneChoices(ambiguities) => write!(
                formatter,
                "pitch-preserving retune needs explicit string choices for {} notes",
                ambiguities.len()
            ),
            Self::RetuneNeedsSeparateBatch { created_by } => write!(
                formatter,
                "the retune is ambiguous for notes that commands {created_by:?} of this batch \
                 created; commit them first and retune in a separate batch"
            ),
            Self::TooManyEvents(voice) => write!(
                formatter,
                "voice {voice:?} already holds the most events a voice may hold"
            ),
            Self::TooManyGraceEvents(voice) => write!(
                formatter,
                "voice {voice:?} already holds the most grace events a voice may hold"
            ),
            Self::UnknownGraceEvent(grace) => {
                write!(formatter, "the score has no grace event {grace:?}")
            }
            Self::GraceOutOfMeasure {
                position,
                measure_length,
            } => write!(
                formatter,
                "a grace event at {} lies past measure length {measure_length}",
                position.offset()
            ),
            Self::DuplicateGracePosition {
                voice,
                position,
                sequence,
            } => write!(
                formatter,
                "voice {voice:?} already has a grace event at {position:?} sequence {sequence}"
            ),
            Self::NotInsertedNote(index) => write!(
                formatter,
                "command {index} of the batch did not insert an ordinary note before this command"
            ),
            Self::NotPlacedNote { command, tone } => write!(
                formatter,
                "command {command} of the batch did not place tone {tone} before this command"
            ),
            Self::UnknownTie { from, to } => {
                write!(formatter, "no tie exists from {from:?} to {to:?}")
            }
            Self::TransitionTarget => {
                formatter.write_str("invalid written fretted transition target")
            }
            Self::InvalidTie(error) => write!(formatter, "invalid tie: {error}"),
            Self::UnknownStaff(staff) => write!(formatter, "the score has no staff {staff:?}"),
            Self::DuplicateVoice(voice) => {
                write!(formatter, "voice slot {voice:?} already exists")
            }
            Self::MissingMarking => {
                formatter.write_str("no matching marking exists at the requested position")
            }
            Self::InvalidMarking(error) => write!(formatter, "invalid marking: {error}"),
            Self::InvalidStructure(error) => write!(formatter, "invalid structural edit: {error}"),
            Self::LastMeasure(measure) => write!(
                formatter,
                "measure {measure:?} is the only measure in the timeline and cannot be deleted"
            ),
            Self::AmbiguousFormPlacement(measure) => write!(
                formatter,
                "measure {measure:?} does not appear exactly once in the form; use GridOnly and ChangeForm"
            ),
            Self::InvalidOpeningInsertion => formatter.write_str(
                "opening context requires complete metered bars, written performance order and one performed tempo without written tempo marks",
            ),
            Self::EmptyCopySource => {
                formatter.write_str("copying measures requires at least one source measure")
            }
            Self::CopyTooLarge { cells, limit } => write!(
                formatter,
                "copying measures would visit {cells} voice bars, more than {limit}"
            ),
            Self::CopyTargetOutOfRange => {
                formatter.write_str("copy target range extends past the end of the timeline grid")
            }
            Self::EmptyCopyScope => formatter.write_str("copy scope must name at least one part"),
            Self::ZeroStaves => formatter.write_str("a new part needs at least one staff"),
            Self::TooManyNewStaves => write!(
                formatter,
                "a new part holds at most {} staves",
                crate::Part::MAX_STAVES
            ),
        }
    }
}

impl std::error::Error for Rejection {}
