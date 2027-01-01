//! Common project primitives independent of the UI, renderer and audio engine.
//!
//! # Project model
//!
//! A [`Project`] is one validated, immutable snapshot. It owns a [`Timeline`],
//! the ordered grid of [`Measure`]s, and an optional [`Score`]. A project made
//! only of recordings keeps its grid without a score.
//!
//! The score is a tree. A [`Part`] has one [`InstrumentAssignment`] (`Fretted`,
//! `Pitched` or `Percussion`) and its source [`Staff`]s, which hold voices plus
//! staff-level [`ClefChange`]s, written [`KeyChange`]s and [`DynamicMark`]s. A
//! voice is identified across every measure by a [`VoiceSlot`]: the staff
//! identity and a [`VoiceNumber`]. A voice lists its positive-duration rhythmic
//! [`Event`]s in time order and stores zero-duration [`GraceEvent`]s separately.
//! Events and notes have separate identities: a chord is one event with several
//! notes, at most [`Event::MAX_NOTES`], and a rest is an event without notes.
//! Explicit [`Tie`]s live on the [`Score`] and resolve across the active
//! [`Timeline`] form, including branching ties across repeated sections.
//!
//! Each event sits at a [`MeasurePosition`]: a measure identity and a
//! [`LocalOffset`] in quarter notes from the start of that measure. A note
//! stores typed [`NoteContent`] (`Fretted`, `Pitched` or `Percussion`). Derived
//! written pitches, optional tablature stops and MIDI numbers are computed from
//! the note and its part's instrument, never stored separately.
//!
//! [`Project::new`] validates the whole candidate. A structural problem returns
//! a [`StructureError`] and builds nothing. Imported music that a player could
//! not play as stored stays valid: a stop that does not sound the note's pitch,
//! one past the highest fret, or two notes of one part sounding on the same
//! string at once, is kept, and [`Project::diagnostics`] reports it. A project
//! reports at most [`Project::MAX_STRING_CONFLICTS`] pairs of notes sharing a
//! string and refuses music with more, so validation stays bounded. Malformed
//! single values, such as a zero denominator or string 0, are rejected earlier
//! by their constructors with a [`ValueError`].
//!
//! Every collection is shared through an [`Arc`](std::sync::Arc), so cloning a
//! project is cheap and a new snapshot can reuse unchanged branches. A snapshot
//! can be read on several threads at once.
//!
//! # Views and proposed edits
//!
//! [`Project::describe_notes`] describes every ordinary note in one pass, in
//! score order (and [`Project::describe_grace_notes`] describes grace notes).
//! Each [`NoteDescription`] yields a [`NotationNote`], an optional [`TabNote`]
//! (`Some` for fretted instruments, `None` for non-fretted pitched and
//! percussion instruments), and exactly one [`PotentialAttack`] for playback.
//! Every view carries the same note and event identities and no editable state
//! of its own.
//!
//! [`Project::propose_fret_edit`] computes the [`NoteReplacement`] that a
//! tablature edit would produce, without changing the project. The part's
//! [`InstrumentAssignment`] owns the tuning, the highest fret, the capo and the
//! written transposition. Frets count from the capo. A [`KeySignature`] spells a
//! pitch chosen by fret. [`Project::propose_written_pitch`] answers a notation
//! edit with a [`WrittenPitchEdit`]: a replacement on the selected string, the
//! strings to choose from, or an unplayable pitch. It never picks another
//! string itself. [`Project::propose_written_pitch_on`] applies the choice.
//!
//! # Example
//!
//! The note `g1` of the shared musical example is a quarter note at the start
//! of a 4/4 measure, played on the open first string of a guitar in standard
//! tuning. It sounds E4, is written E5 and plays MIDI note 64. Moving it to fret
//! 2 in G major proposes F♯4, written F♯5, and leaves the project unchanged.
//!
//! ```
//! use librecompose_project_core::{
//!     Alteration, Capo, Event, EventId, Fingering, Fret, InstrumentAssignment, KeySignature,
//!     LocalOffset, Measure, MeasureId, MeasurePosition, Note, NoteId, NoteValue,
//!     OrdinaryLength, Part, PartId, Project, ProjectId, Rational, Score, SpelledPitch, Staff,
//!     StaffId, Step, StringNumber, Timeline, Voice, VoiceNumber, WrittenValue,
//! };
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let bar = MeasureId::new(0x1001)?;
//! let four_quarters = OrdinaryLength::new(Rational::new(4, 1)?)?;
//! let timeline = Timeline::new([Measure::new(bar, four_quarters)])?;
//!
//! let g1 = NoteId::new(0x5001)?;
//! let e4 = SpelledPitch::new(Step::E, Alteration::Natural, 4)?;
//! let open_first_string = Fingering::new(StringNumber::new(1)?, Fret::OPEN);
//! let event = Event::new(
//!     EventId::new(0x4001)?,
//!     MeasurePosition::new(bar, LocalOffset::ZERO),
//!     WrittenValue::new(NoteValue::Quarter, 0)?,
//!     Note::fretted(g1, e4, open_first_string),
//! )?;
//! let voice = Voice::new(VoiceNumber::new(1)?, [event])?;
//! let staff = Staff::new(StaffId::new(0x3001)?, [voice])?;
//! let guitar = InstrumentAssignment::standard_guitar(Capo::NONE)?;
//! let part = Part::new(PartId::new(0x2001)?, guitar, [staff])?;
//!
//! let project = Project::new(ProjectId::new(0x7001)?, timeline, Some(Score::new([part])?))?;
//!
//! let note = project.describe_note(g1).expect("g1 belongs to the project");
//! assert_eq!(note.written(), Some(SpelledPitch::new(Step::E, Alteration::Natural, 5)?));
//! assert_eq!(note.midi(), Some(64));
//! assert!(project.diagnostics().is_empty());
//!
//! let tab = note.tablature().expect("guitar produces tablature");
//! assert_eq!((tab.source.note, tab.fingering), (g1, open_first_string));
//!
//! let fret_two = Fingering::new(StringNumber::new(1)?, Fret::new(2));
//! let g_major = KeySignature::new(1)?;
//! let proposal = project.propose_fret_edit(g1, fret_two, g_major)?;
//! assert_eq!(proposal.note().id(), g1);
//! assert_eq!(proposal.preview().written(), Some(SpelledPitch::new(Step::F, Alteration::Sharp, 5)?));
//! assert_eq!(proposal.preview().midi(), Some(66));
//! assert_eq!(project.describe_note(g1).expect("unchanged").midi(), Some(64));
//! # Ok(())
//! # }
//! ```
//!
//! # Commands and history
//!
//! A [`CommandService`] holds one open session of a project and is the only
//! path that changes it. A [`Request`] names the project, the [`SessionId`],
//! the [`Revision`] the client last saw and an [`OperationId`], and asks for an
//! [`Action`]: a batch of [`Command`]s, Undo or Redo. The service computes each
//! command on its own snapshot with the same rules as the proposals above, and
//! publishes the whole batch as one transaction and one undo step, or nothing.
//! A [`Receipt`] reports the new revision, the transaction, the affected
//! region and what each command did. An identical retry returns the original
//! receipt, and a stale or conflicting request is refused with a
//! [`CommandError`].
//!
//! ```
//! use librecompose_project_core::{
//!     Action, Alteration, Capo, Command, CommandService, Event, EventId, Fingering, Fret,
//!     InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition,
//!     Note, NoteId, NoteValue, OperationId, OrdinaryLength, Part, PartId, Playability,
//!     Project, ProjectId, Rational, Request, Revision, Score, SessionId, SpelledPitch, Staff,
//!     StaffId, Step, StringNumber, Timeline, Voice, VoiceNumber, WrittenValue,
//! };
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let bar = MeasureId::new(0x1001)?;
//! # let four_quarters = OrdinaryLength::new(Rational::new(4, 1)?)?;
//! # let timeline = Timeline::new([Measure::new(bar, four_quarters)])?;
//! # let g1 = NoteId::new(0x5001)?;
//! # let e4 = SpelledPitch::new(Step::E, Alteration::Natural, 4)?;
//! # let open_first_string = Fingering::new(StringNumber::new(1)?, Fret::OPEN);
//! # let event = Event::new(
//! #     EventId::new(0x4001)?,
//! #     MeasurePosition::new(bar, LocalOffset::ZERO),
//! #     WrittenValue::new(NoteValue::Quarter, 0)?,
//! #     Note::fretted(g1, e4, open_first_string),
//! # )?;
//! # let voice = Voice::new(VoiceNumber::new(1)?, [event])?;
//! # let staff = Staff::new(StaffId::new(0x3001)?, [voice])?;
//! # let guitar = InstrumentAssignment::standard_guitar(Capo::NONE)?;
//! # let part = Part::new(PartId::new(0x2001)?, guitar, [staff])?;
//! # let project = Project::new(ProjectId::new(0x7001)?, timeline, Some(Score::new([part])?))?;
//! // `project` holds g1 as in the example above.
//! let mut service = CommandService::open(project.clone(), SessionId::new(1)?);
//! let fret_two = Request {
//!     project: project.id(),
//!     session: service.session(),
//!     expected: Revision::INITIAL,
//!     operation: OperationId::new(1)?,
//!     action: Action::Edit {
//!         commands: vec![Command::ChangeFret {
//!             note: g1,
//!             fingering: Fingering::new(StringNumber::new(1)?, Fret::new(2)),
//!             key: KeySignature::new(1)?,
//!         }],
//!         playability: Playability::Report,
//!     },
//! };
//! let receipt = service.submit(fret_two.clone())?;
//! assert_eq!(receipt.revision, Revision::new(1));
//! assert_eq!(service.snapshot().describe_note(g1).and_then(|note| note.midi()), Some(66));
//!
//! let undo = Request {
//!     expected: Revision::new(1),
//!     operation: OperationId::new(2)?,
//!     action: Action::Undo,
//!     ..fret_two.clone()
//! };
//! service.submit(undo)?;
//! assert_eq!(service.revision(), Revision::new(2));
//! assert_eq!(service.snapshot(), &project);
//!
//! // A retry after a lost reply returns the first receipt and changes nothing.
//! assert_eq!(service.submit(fret_two)?, receipt);
//! assert_eq!(service.redo_stack().count(), 1);
//! # Ok(())
//! # }
//! ```
//!
//! # Proposals
//!
//! A proposal previews a batch on an isolated candidate. [`Action::Propose`]
//! applies the commands with the same rules as an edit and publishes nothing.
//! [`CommandService::proposal`] shows the [`Proposal`]: its diff by note and
//! event, its diagnostics, the identities it reserved for new entities and the
//! facts it read. The service derives those facts itself and keeps a version
//! of each, so it knows when a proposal has gone stale, also after Undo. The
//! holder of the service, the trusted caller, records a
//! [`CommandService::review`] and approves with [`Action::Approve`] through the
//! same `submit`, which publishes the reviewed change once. An adapter for an
//! agent gets a [`Delegate`] that can only propose within a grant, or works in
//! steps on a [work version](#work-versions).
//!
//! ```
//! use librecompose_project_core::{
//!     Action, Alteration, Capo, Command, CommandError, CommandService, Event, EventId, Evidence,
//!     Fingering, Fret, InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId,
//!     MeasurePosition, Note, NoteId, NoteValue, OperationId, OrdinaryLength, Outcome, Part,
//!     PartId, Playability, Project, ProjectId, ProposalId, Rational, Request, Revision, Score,
//!     SessionId, SpelledPitch, Staff, StaffId, Step, StringNumber, Timeline, Voice, VoiceNumber,
//!     WrittenValue,
//! };
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let bar = MeasureId::new(0x1001)?;
//! # let four_quarters = OrdinaryLength::new(Rational::new(4, 1)?)?;
//! # let timeline = Timeline::new([Measure::new(bar, four_quarters)])?;
//! # let g1 = NoteId::new(0x5001)?;
//! # let e4 = SpelledPitch::new(Step::E, Alteration::Natural, 4)?;
//! # let open_first_string = Fingering::new(StringNumber::new(1)?, Fret::OPEN);
//! # let event = Event::new(
//! #     EventId::new(0x4001)?,
//! #     MeasurePosition::new(bar, LocalOffset::ZERO),
//! #     WrittenValue::new(NoteValue::Quarter, 0)?,
//! #     Note::fretted(g1, e4, open_first_string),
//! # )?;
//! # let voice = Voice::new(VoiceNumber::new(1)?, [event])?;
//! # let staff = Staff::new(StaffId::new(0x3001)?, [voice])?;
//! # let guitar = InstrumentAssignment::standard_guitar(Capo::NONE)?;
//! # let part = Part::new(PartId::new(0x2001)?, guitar, [staff])?;
//! # let project = Project::new(ProjectId::new(0x7001)?, timeline, Some(Score::new([part])?))?;
//! // `project` holds g1 as in the first example.
//! let session = SessionId::new(1)?;
//! let mut service = CommandService::open(project.clone(), session);
//! let request = |operation: u128, expected: Revision, action: Action| Request {
//!     project: project.id(),
//!     session,
//!     expected,
//!     operation: OperationId::new(operation).expect("not nil"),
//!     action,
//! };
//! let to_fret = |fret: u8| Action::Propose {
//!     commands: vec![Command::ChangeFret {
//!         note: g1,
//!         fingering: Fingering::new(StringNumber::new(1).expect("string 1"), Fret::new(fret)),
//!         key: KeySignature::new(1).expect("G major"),
//!     }],
//!     playability: Playability::Report,
//! };
//! let proposed = |outcome: Outcome| -> ProposalId {
//!     let Outcome::Proposed { proposal } = outcome else {
//!         panic!("expected a proposal");
//!     };
//!     proposal
//! };
//!
//! // Two previews from one base publish nothing.
//! let a = proposed(service.submit(request(1, Revision::INITIAL, to_fret(2)))?.outcome);
//! let b = proposed(service.submit(request(2, Revision::INITIAL, to_fret(3)))?.outcome);
//! assert_eq!(service.snapshot(), &project);
//! let preview = service.proposal(a).expect("the session keeps it");
//! assert_eq!(preview.notes()[0].after.as_ref().and_then(|note| note.midi()), Some(66));
//!
//! // The trusted caller reviews A and approves it once.
//! let review = service.review(a, Evidence::ScoreOnly)?;
//! service.submit(request(3, Revision::INITIAL, Action::Approve { proposal: a, review }))?;
//! assert_eq!(service.snapshot().describe_note(g1).and_then(|note| note.midi()), Some(66));
//!
//! // B read the note that A changed, so it is stale.
//! assert!(matches!(
//!     service.review(b, Evidence::ScoreOnly),
//!     Err(CommandError::StaleProposal { .. })
//! ));
//! # Ok(())
//! # }
//! ```
//!
//! # Work versions
//!
//! A [`WorkVersion`] is an isolated alternative that grows in stages. The
//! trusted caller issues a grant for it with [`CommandService::grant_work`],
//! whose [`WorkScope`] says separately what its holder may read and what it may
//! change. The [`WorkDelegate`] of the grant opens versions on the snapshot the
//! grant was issued on and stages one batch after another, with the same rules
//! as an edit. The project, its revision and its history stay as they are.
//!
//! The service splits every stage into [`Change`]s that can be chosen one by
//! one. A change that builds on an earlier one names it as a prerequisite.
//! [`CommandService::select`] repeats exactly the chosen changes on the current
//! project and keeps the result as a proposal, which is reviewed and approved
//! like any other. Work of the musician in between stays, and a selection whose
//! facts have changed since is refused.
//!
//! ```
//! use librecompose_project_core::{
//!     Action, Alteration, Capo, Command, CommandService, Event, EventId, Evidence, Fingering,
//!     Fret, InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition,
//!     Note, NoteId, NoteInput, NoteValue, OperationId, OrdinaryLength, Part, PartId, Playability,
//!     Project, ProjectId, Rational, Request, Score, SessionId, SpelledPitch, Staff, StaffId,
//!     Step, StringNumber, Target, Timeline, Voice, VoiceNumber, VoiceSlot, WorkRevision,
//!     WorkScope, WrittenValue,
//! };
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let bar = MeasureId::new(0x1001)?;
//! # let four_quarters = OrdinaryLength::new(Rational::new(4, 1)?)?;
//! # let timeline = Timeline::new([Measure::new(bar, four_quarters)])?;
//! # let g1 = NoteId::new(0x5001)?;
//! # let guitar = PartId::new(0x2001)?;
//! # let quarter = WrittenValue::new(NoteValue::Quarter, 0)?;
//! # let e4 = SpelledPitch::new(Step::E, Alteration::Natural, 4)?;
//! # let first_string = StringNumber::new(1)?;
//! # let start = MeasurePosition::new(bar, LocalOffset::ZERO);
//! # let open_note = Note::fretted(g1, e4, Fingering::new(first_string, Fret::OPEN));
//! # let event = Event::new(EventId::new(0x4001)?, start, quarter, open_note)?;
//! # let number = VoiceNumber::new(1)?;
//! # let staff = Staff::new(StaffId::new(0x3001)?, [Voice::new(number, [event])?])?;
//! # let part = Part::new(guitar, InstrumentAssignment::standard_guitar(Capo::NONE)?, [staff])?;
//! # let project = Project::new(ProjectId::new(0x7001)?, timeline, Some(Score::new([part])?))?;
//! # let key = KeySignature::new(1)?;
//! // `project` holds g1 as in the first example.
//! let mut service = CommandService::open(project.clone(), SessionId::new(1)?);
//! let bar_one = vec![Target::Measures { part: guitar, measures: vec![bar] }];
//! let grant = service.grant_work(&WorkScope { read: bar_one.clone(), edit: bar_one })?;
//!
//! // The agent raises g1 to fret 2 and adds a note on beat 2.
//! let mut agent = service.work_delegate(grant);
//! let version = agent.open(Playability::Report)?;
//! let beat_two = MeasurePosition::new(bar, LocalOffset::new(Rational::new(1, 1)?)?);
//! let stage = agent.stage(version, WorkRevision::INITIAL, &[
//!     Command::ChangeFret { note: g1, fingering: Fingering::new(first_string, Fret::new(2)), key },
//!     Command::InsertNote {
//!         voice: VoiceSlot::new(StaffId::new(0x3001)?, number),
//!         position: beat_two,
//!         value: quarter,
//!         input: NoteInput::Fret { fingering: Fingering::new(first_string, Fret::new(3)), key },
//!     },
//! ])?;
//! assert_eq!(service.snapshot(), &project);
//!
//! // The musician keeps the first of the two changes.
//! let changes = service.work(version).expect("the session keeps it").changes();
//! assert_eq!(changes.len(), 2);
//! let raised = changes[0].id();
//! let proposal = service.select(version, stage, &[raised])?;
//! let review = service.review(proposal, Evidence::ScoreOnly)?;
//! service.submit(Request {
//!     project: project.id(),
//!     session: service.session(),
//!     expected: service.revision(),
//!     operation: OperationId::new(1)?,
//!     action: Action::Approve { proposal, review },
//! })?;
//! let notes: Vec<_> = service.snapshot().describe_notes().map(|note| note.midi()).collect();
//! assert_eq!(notes, [Some(66)]);
//! assert_eq!(service.undo_stack().count(), 1);
//! # Ok(())
//! # }
//! ```
//!
//! # Guarantees enforced by types
//!
//! Some invalid states cannot be written at all. Each example below fails to
//! compile, next to a similar one that compiles.
//!
//! Each kind of identity is its own type, so a note identity cannot stand in
//! for an event identity:
//!
//! ```compile_fail,E0308
//! # use librecompose_project_core::{EventId, NoteId};
//! let event: EventId = NoteId::new(1).unwrap();
//! ```
//!
//! ```
//! # use librecompose_project_core::{EventId, NoteId};
//! let event: EventId = EventId::new(1).unwrap();
//! let note: NoteId = NoteId::new(1).unwrap();
//! ```
//!
//! A local offset has no frame conversion. An absolute [`BeatPosition`]
//! converts to a frame at one constant tempo, and a [`PerformancePosition`]
//! through a [`TempoMap`]:
//!
//! ```compile_fail,E0599
//! # use librecompose_project_core::LocalOffset;
//! let frame = LocalOffset::ZERO.to_frame(120, 48_000);
//! ```
//!
//! ```
//! # use librecompose_project_core::BeatPosition;
//! assert_eq!(BeatPosition::new(1, 1)?.to_frame(120, 48_000)?, 24_000);
//! # Ok::<(), librecompose_project_core::TimeError>(())
//! ```
//!
//! Positions in two different measures have no order of their own. Only the
//! timeline orders measures. Offsets within one measure do compare:
//!
//! ```compile_fail,E0369
//! # use librecompose_project_core::{LocalOffset, MeasureId, MeasurePosition};
//! let first = MeasurePosition::new(MeasureId::new(1).unwrap(), LocalOffset::ZERO);
//! let second = MeasurePosition::new(MeasureId::new(2).unwrap(), LocalOffset::ZERO);
//! let earlier = first < second;
//! ```
//!
//! ```
//! # use librecompose_project_core::{LocalOffset, MeasureId, MeasurePosition, Rational};
//! let bar = MeasureId::new(1).unwrap();
//! let beat_two = LocalOffset::new(Rational::new(1, 1).unwrap()).unwrap();
//! let downbeat = MeasurePosition::new(bar, LocalOffset::ZERO);
//! let second_beat = MeasurePosition::new(bar, beat_two);
//! assert!(downbeat.offset() < second_beat.offset());
//! ```
//!
//! Fields are private. A value is built only through its checking constructor,
//! so a fraction cannot be stored unreduced:
//!
//! ```compile_fail,E0451
//! # use librecompose_project_core::Rational;
//! let half = Rational { numerator: 2, denominator: std::num::NonZeroU64::new(4).unwrap() };
//! ```
//!
//! ```
//! # use librecompose_project_core::Rational;
//! let half = Rational::new(2, 4).unwrap();
//! assert_eq!((half.numerator(), half.denominator()), (1, 2));
//! ```
//!
//! A project has no setters and its fields are private, so a validated project
//! cannot be changed afterwards. A change produces a new candidate instead:
//!
//! ```compile_fail,E0616
//! # use librecompose_project_core::{Measure, MeasureId, OrdinaryLength, Project, ProjectId, Rational, Timeline};
//! # let bar = MeasureId::new(1).unwrap();
//! # let length = OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap();
//! # let timeline = Timeline::new([Measure::new(bar, length)]).unwrap();
//! let mut project = Project::new(ProjectId::new(1).unwrap(), timeline.clone(), None).unwrap();
//! project.timeline = timeline;
//! ```
//!
//! ```
//! # use librecompose_project_core::{Measure, MeasureId, OrdinaryLength, Project, ProjectId, Rational, Timeline};
//! # let bar = MeasureId::new(1).unwrap();
//! # let length = OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap();
//! # let timeline = Timeline::new([Measure::new(bar, length)]).unwrap();
//! let project = Project::new(ProjectId::new(1).unwrap(), timeline.clone(), None).unwrap();
//! let candidate = Project::new(project.id(), timeline, None).unwrap();
//! assert_eq!(project, candidate);
//! ```
//!
//! String and voice numbers start at 1. Their types cannot hold zero, and the
//! constructors return [`ValueError::ZeroStringNumber`] and
//! [`ValueError::ZeroVoiceNumber`]. A note cannot exist outside an event, nor an
//! event outside a voice, so those parent references cannot dangle. The one
//! reference that leaves the score, the measure of an event, is checked by
//! [`Project::new`].
//!
//! # Time and placement
//!
//! Written music and performed time stay apart. A [`MeasurePosition`] names a
//! place in the written score. The [`Timeline`]'s form plays the measures in
//! order, so each measure has one [`Occurrence`] per pass, laid end to end on
//! the linear performance axis of [`PerformancePosition`]s in quarter notes,
//! negative in pre-roll. The [`TempoMap`] integrates exact [`ElapsedTime`]
//! across its steps, and a position becomes an [`OutputFrame`] at a
//! [`SampleRate`] by rounding that exact time once, half up. A [`Source`] is
//! immutable audio that counts its own [`SourceFrame`]s at its own rate, apart
//! from output frames. A [`Clip`] places a [`SourceRange`] of it
//! with an [`Anchor`] at a performance position, which follows the tempo, or
//! at an elapsed time, which keeps its time. [`Project::playback`] lists every
//! note attack per occurrence and every clip, and the tempo, form and clips
//! change through the same commands, proposals and history as the notes.
//!
//! The shared example plays eight bars at 120 quarter notes per minute, then
//! at 96 from bar 5. A take anchored at 8 s and a loop anchored at quarter 16
//! both start at bar 5. A first tempo of 96 moves the loop but not the take:
//!
//! ```
//! use librecompose_project_core::{
//!     Anchor, Clip, ClipId, ElapsedTime, Measure, MeasureId, Media, Occurrence,
//!     OrdinaryLength, PerformancePosition, Project, ProjectId, Rational, SampleRate, Source,
//!     SourceFrame, SourceId, SourceRange, TempoChange, TempoMap, TempoMark, Timeline, Track, TrackId,
//! };
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let four = OrdinaryLength::new(Rational::new(4, 1)?)?;
//! let bars: Vec<Measure> = (1..=8)
//!     .map(|number| Ok(Measure::new(MeasureId::new(number)?, four)))
//!     .collect::<Result<_, librecompose_project_core::ValueError>>()?;
//! let quarters = |value| PerformancePosition::new(Rational::new(value, 1).expect("whole"));
//! let tempo = |per_minute| TempoMark::quarter(Rational::new(per_minute, 1).expect("whole"));
//! let map = TempoMap::new([
//!     TempoChange::new(PerformancePosition::ORIGIN, tempo(120)?),
//!     TempoChange::new(quarters(16), tempo(96)?),
//! ])?;
//! let timeline = Timeline::new(bars)?.with_tempo(map);
//! let rate = SampleRate::new(48_000)?;
//! let bar_five = timeline.start_of(Occurrence::new(MeasureId::new(5)?, 1)?).expect("played");
//! assert_eq!(timeline.tempo().frame(bar_five, rate)?.get(), 384_000);
//! assert_eq!(timeline.tempo().frame(timeline.end(), rate)?.get(), 864_000);
//!
//! let source = Source::new(SourceId::new(100)?, rate, 96_000)?;
//! let range = SourceRange::new(SourceFrame::new(0), SourceFrame::new(96_000))?;
//! let eight_seconds = ElapsedTime::from_seconds(Rational::new(8, 1)?);
//! let take = Clip::new(ClipId::new(101)?, source.id(), range, Anchor::Elapsed(eight_seconds));
//! let looped = Clip::new(ClipId::new(102)?, source.id(), range, Anchor::Beat(bar_five));
//! let media = Media::new([source], [Track::new(TrackId::new(103)?, [take, looped])?])?;
//! let starts = |project: &Project| -> Vec<i64> {
//!     let list = project.playback(rate).expect("within the budget");
//!     assert!(list.unplaced().is_empty());
//!     list.events().iter().map(|entry| entry.start().get()).collect()
//! };
//! let project = Project::with_media(ProjectId::new(1)?, timeline.clone(), None, media.clone())?;
//! assert_eq!(starts(&project), [384_000, 384_000]);
//!
//! // Bar 5 moves to 16 × 0.625 s = 10 s. The take stays at 8 s.
//! let slower = timeline.with_tempo(TempoMap::constant(tempo(96)?));
//! let project = Project::with_media(ProjectId::new(1)?, slower, None, media)?;
//! assert_eq!(starts(&project), [384_000, 480_000]);
//! # Ok(())
//! # }
//! ```
//!
//! [`BeatPosition::to_frame`] remains the first timing primitive: a
//! nonnegative absolute position at one constant integer tempo, rounded once.

mod bend;
mod command;
mod draft;
mod edit;
mod error;
mod exact;
mod identity;
mod instrument;
mod media;
mod musical_time;
mod pitch;
mod playback;
mod project;
mod projection;
mod proposal;
mod rational;
mod scope;
mod score;
mod service;
mod spelling;
mod tempo;
mod timeline;
mod transition;
mod validation;
mod view;
mod work;

pub use bend::FrettedBend;
pub use command::{
    Action, Command, CommandResult, CopyScope, EventRef, MeasureFormPlacement, MeasureRef,
    NoteInput, NoteRef, PlacementChange, Playability, RegionSpan, Rejection, Request,
    RetuneAmbiguity, RetuneChoice, RetunePolicy,
};
pub use edit::{EditError, NoteReplacement, WrittenPitchEdit};
pub use error::{StructureError, ValueError};
pub use identity::{
    ChangeId, ClipId, EventId, GraceEventId, GrantId, MeasureId, NoteId, OperationId, PartId,
    PercussionSoundId, ProjectId, ProposalId, ReviewId, SessionId, SourceId, StaffId, TrackId,
    TransactionId, WorkVersionId,
};
pub use instrument::{
    Capo, Fingering, Fret, FrettedInstrument, HarmonicError, HarmonicProjection,
    InstrumentAssignment, PercussionKit, PercussionSound, PitchedInstrument, StringCount,
    StringNumber, Tuning,
};
pub use media::{Anchor, Clip, Media, OccurrenceLink, Source, SourceFrame, SourceRange, Track};
pub use musical_time::{
    LocalOffset, MeasureGap, MeasureKind, MeasurePosition, NoteValue, OrdinaryLength,
    TimeSignature, TupletRatio, WrittenValue,
};
pub use pitch::{Alteration, SpelledPitch, Step, Transposition};
pub use playback::{Playback, PlaybackError, PlaybackEvent, Unplaced};
pub use project::{
    DescribedContent, Diagnostic, GraceNoteDescription, NoteDescription, Project, Revision,
    SongMetadata, TieContinuation,
};
pub use projection::{
    AttackSound, GraceNoteSource, NotationNote, NotationPitch, NoteSource, PotentialAttack, TabNote,
};
pub use proposal::{
    Delegate, Dependency, Effect, EventChange, Evidence, GraceEventChange, NoteChange, Proposal,
};
pub use rational::Rational;
pub use scope::{Target, WorkScope};
pub use score::{
    BeatText, Clef, ClefChange, Dynamic, DynamicMark, Event, FrettedArticulation, FrettedNote,
    FrettedVibrato, GraceEvent, GraceKind, KeyChange, Note, NoteContent, Part, PercussionNote,
    PickStroke, PitchedNote, Score, Staff, Tie, Voice, VoiceNumber, VoiceSlot,
};
pub use service::{
    CommandError, CommandService, HistoryPoint, Outcome, Receipt, UnplayableGraceNote,
    UnplayableNote, WorkDelegate,
};
pub use spelling::KeySignature;
pub use tempo::{
    ElapsedTime, FrameProjection, FrameProjectionError, OutputFrame, PerformancePosition,
    RecurringFrames, RecurringPoint, SampleRate, TempoChange, TempoError, TempoMap, TempoMark,
};
pub use timeline::{
    BarlineEnd, BarlineStart, Ending, Measure, Occurrence, RepeatCount, RepeatMarker,
    RepeatSection, RepeatSectionKind, SectionLabel, Timeline, TransitionVisits, WrittenTempo,
};
pub use transition::{FrettedTransition, FrettedTransitionIndex, TransitionKind};
pub use view::{GridView, PartView, StaffView, View, VoiceView};
pub use work::{Change, Selection, WorkError, WorkRevision, WorkVersion};

use std::fmt;
use std::num::NonZeroU32;

/// A non-negative exact position in quarter-note units.
///
/// Fractions are reduced so equivalent positions have the same identity. This
/// initial representation limits the reduced numerator and denominator to u32.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BeatPosition {
    numerator: u32,
    denominator: NonZeroU32,
}

impl BeatPosition {
    /// Constructs a position, rejecting a zero denominator.
    pub fn new(numerator: u32, denominator: u32) -> Result<Self, TimeError> {
        let denominator = NonZeroU32::new(denominator).ok_or(TimeError::ZeroDenominator)?;
        let divisor = gcd(numerator, denominator.get());
        Ok(Self {
            numerator: numerator / divisor,
            // Both the original denominator and its divisor are positive.
            denominator: NonZeroU32::new(denominator.get() / divisor)
                .ok_or(TimeError::ZeroDenominator)?,
        })
    }

    /// Returns the reduced numerator in quarter-note units.
    pub fn numerator(self) -> u32 {
        self.numerator
    }

    /// Returns the reduced, nonzero denominator in quarter-note units.
    pub fn denominator(self) -> u32 {
        self.denominator.get()
    }

    /// Converts this absolute position to a frame at one constant tempo.
    ///
    /// `quarter_notes_per_minute` and `sample_rate` must both be nonzero. The
    /// calculation uses exact u128 intermediates and rounds once to the nearest
    /// frame, with an exact half rounded upward. Every product and rounding
    /// addition fits u128 for the u32 inputs. A result beyond u64 is rejected.
    ///
    /// Convert each event's absolute position independently. Adding repeatedly
    /// rounded durations can shift later events away from their intended frame.
    /// This method does not integrate a tempo map.
    pub fn to_frame(
        self,
        quarter_notes_per_minute: u32,
        sample_rate: u32,
    ) -> Result<u64, TimeError> {
        if quarter_notes_per_minute == 0 {
            return Err(TimeError::ZeroTempo);
        }
        if sample_rate == 0 {
            return Err(TimeError::ZeroSampleRate);
        }

        let numerator = u128::from(self.numerator) * u128::from(sample_rate) * 60;
        let denominator = u128::from(self.denominator.get()) * u128::from(quarter_notes_per_minute);
        let rounded = (numerator + denominator / 2) / denominator;
        u64::try_from(rounded).map_err(|_| TimeError::FrameOutOfRange)
    }
}

/// Returns an event's offset inside the half-open block starting at `block_start`.
///
/// A zero-length block contains no events. An event at the exclusive end belongs
/// to the next block. Comparing a checked difference avoids calculating an end
/// frame that could overflow near u64::MAX. If a conceptual block extends beyond
/// that limit, representable event frames still have their ordinary offsets.
pub fn block_offset(frame: u64, block_start: u64, block_frames: u32) -> Option<u32> {
    let offset = frame.checked_sub(block_start)?;
    if offset < u64::from(block_frames) {
        u32::try_from(offset).ok()
    } else {
        None
    }
}

/// Invalid timing input or a frame outside the representable range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeError {
    ZeroDenominator,
    ZeroTempo,
    ZeroSampleRate,
    FrameOutOfRange,
}

impl fmt::Display for TimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::ZeroDenominator => "beat position denominator must be nonzero",
            Self::ZeroTempo => "quarter notes per minute must be nonzero",
            Self::ZeroSampleRate => "sample rate must be nonzero",
            Self::FrameOutOfRange => "absolute frame exceeds u64 range",
        })
    }
}

impl std::error::Error for TimeError {}

fn gcd(mut left: u32, mut right: u32) -> u32 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

#[cfg(test)]
mod tests {
    use super::{BeatPosition, TimeError, block_offset};

    fn beat(numerator: u32, denominator: u32) -> BeatPosition {
        BeatPosition::new(numerator, denominator).expect("valid test position")
    }

    #[test]
    fn equivalent_positions_and_zero_have_canonical_fractions() {
        assert_eq!(beat(2, 6), beat(1, 3));
        assert_eq!(beat(0, u32::MAX), beat(0, 1));
        assert_eq!(beat(2, 6).numerator(), 1);
        assert_eq!(beat(2, 6).denominator(), 3);
        assert_eq!(beat(0, 1).to_frame(120, 48_000), Ok(0));
    }

    #[test]
    fn invalid_inputs_fail_explicitly() {
        assert_eq!(BeatPosition::new(1, 0), Err(TimeError::ZeroDenominator));
        assert_eq!(beat(1, 1).to_frame(0, 48_000), Err(TimeError::ZeroTempo));
        assert_eq!(beat(1, 1).to_frame(120, 0), Err(TimeError::ZeroSampleRate));
        assert_eq!(beat(0, 1).to_frame(0, 0), Err(TimeError::ZeroTempo));
    }

    #[test]
    fn quarter_note_lands_inside_256_frame_block_at_offset_192() {
        let frame = beat(1, 1).to_frame(120, 48_000).unwrap();
        assert_eq!(frame, 24_000);
        assert_eq!(block_offset(frame, 23_808, 256), Some(192));
    }

    #[test]
    fn event_frames_do_not_depend_on_block_size() {
        let event_frames = [0, 1, 63, 64, 65, 24_000, 32_000];
        for block_frames in [1, 64, 127, 256, 1_024] {
            for frame in event_frames {
                let start = frame / u64::from(block_frames) * u64::from(block_frames);
                let offset = block_offset(frame, start, block_frames).unwrap();
                assert_eq!(start + u64::from(offset), frame);
            }
        }
    }

    #[test]
    fn absolute_triplet_positions_avoid_accumulated_rounding() {
        // At 44.1 kHz and 120 QPM, each triplet eighth is exactly 7,350 frames.
        let frames: Vec<_> = (0..=3)
            .map(|index| beat(index, 3).to_frame(120, 44_100).unwrap())
            .collect();
        assert_eq!(frames, [0, 7_350, 14_700, 22_050]);

        // At 1 Hz and 60 QPM a third rounds to zero. Independent absolute
        // conversion still places the third event at frame one.
        let frames: Vec<_> = (0..=3)
            .map(|index| beat(index, 3).to_frame(60, 1).unwrap())
            .collect();
        assert_eq!(frames, [0, 0, 1, 1]);

        // A practical nonintegral triplet duration must return to the exact
        // whole-beat boundary even after 1,000 triplet groups.
        let rounded_third = beat(1, 3).to_frame(137, 44_100).unwrap();
        let absolute = beat(3_000, 3).to_frame(137, 44_100).unwrap();
        assert_eq!(absolute, 19_313_869);
        assert_ne!(absolute, rounded_third * 3_000);
    }

    #[test]
    fn rounding_is_nearest_with_half_up() {
        // At 1 Hz and 60 QPM, quarter-note units are seconds.
        assert_eq!(beat(49, 100).to_frame(60, 1), Ok(0));
        assert_eq!(beat(1, 2).to_frame(60, 1), Ok(1));
        assert_eq!(beat(3, 2).to_frame(60, 1), Ok(2));
        assert_eq!(beat(1, 3).to_frame(60, 1), Ok(0));
        assert_eq!(beat(2, 3).to_frame(60, 1), Ok(1));
        assert_eq!(beat(1, 1).to_frame(120, 44_100), Ok(22_050));
    }

    #[test]
    fn bar_five_absolute_frame_changes_with_constant_tempo() {
        // Four complete 4/4 bars precede bar 5.
        let bar_five = beat(16, 1);
        assert_eq!(bar_five.to_frame(120, 48_000), Ok(384_000));
        assert_eq!(bar_five.to_frame(96, 48_000), Ok(480_000));
    }

    #[test]
    fn extreme_inputs_use_wide_intermediates_and_reject_large_results() {
        assert_eq!(
            beat(u32::MAX, 1).to_frame(u32::MAX, u32::MAX),
            Ok(u64::from(u32::MAX) * 60)
        );
        assert_eq!(
            beat(u32::MAX, 1).to_frame(1, u32::MAX),
            Err(TimeError::FrameOutOfRange)
        );
        assert_eq!(beat(1, u32::MAX).to_frame(u32::MAX, 1), Ok(0));
        assert_eq!(beat(u32::MAX, u32::MAX).to_frame(1, 1), Ok(60));
    }

    #[test]
    fn blocks_are_half_open_including_at_maximum_frame() {
        assert_eq!(block_offset(999, 1_000, 256), None);
        assert_eq!(block_offset(1_000, 1_000, 0), None);
        assert_eq!(block_offset(1_000, 1_000, 256), Some(0));
        assert_eq!(block_offset(1_255, 1_000, 256), Some(255));
        assert_eq!(block_offset(1_256, 1_000, 256), None);
        assert_eq!(block_offset(u64::MAX, u64::MAX, 1), Some(0));
        assert_eq!(block_offset(u64::MAX, u64::MAX - 10, 16), Some(10));
        assert_eq!(block_offset(u64::MAX, 0, u32::MAX), None);
        assert_eq!(block_offset(0, u64::MAX, u32::MAX), None);
    }
}
