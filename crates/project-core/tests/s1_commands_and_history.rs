//! Acceptance tests for S1 Increment 3: structural commands, accidentals,
//! grace/tie/marking edits, copy/delete semantics, dependencies, permissions,
//! proposals, rebase safety, history, and the complete S1 multi-instrument
//! arrangement.
//!
//! Expected musical values are independent literals.

use librecompose_project_core::{
    Action, Alteration, Anchor, BarlineEnd, BarlineStart, Capo, Clef, ClefChange, Clip, ClipId,
    Command, CommandError, CommandResult, CommandService, CopyScope, Dependency, Diagnostic,
    Dynamic, Ending, Event, EventId, Evidence, Fingering, Fret, FrettedInstrument, GraceKind,
    InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureFormPlacement, MeasureId,
    MeasureKind, MeasurePosition, Media, Note, NoteId, NoteInput, NoteRef, NoteValue, Occurrence,
    OccurrenceLink, OperationId, OrdinaryLength, Outcome, Part, PartId, PercussionKit,
    PercussionSound, PercussionSoundId, PerformancePosition, PlacementChange, Playability,
    PlaybackEvent, Project, ProjectId, ProposalId, Rational, Rejection, RepeatCount, RepeatMarker,
    Request, RetunePolicy, SampleRate, Score, SessionId, Source, SourceFrame, SourceId,
    SourceRange, SpelledPitch, Staff, StaffId, Step, StringNumber, Target, TempoMark, Tie,
    TimeSignature, Timeline, Track, TrackId, Tuning, ValueError, Voice, VoiceNumber, VoiceSlot,
    WrittenValue,
};

const PROJECT: u128 = 0x7103;
const SESSION: u128 = 0x6103;

fn project_id() -> ProjectId {
    ProjectId::new(PROJECT).unwrap()
}

fn session() -> SessionId {
    SessionId::new(SESSION).unwrap()
}

fn op(n: u128) -> OperationId {
    OperationId::new(n).unwrap()
}

fn measure_id(n: u128) -> MeasureId {
    MeasureId::new(0x1300 + n).unwrap()
}

fn part_id(n: u128) -> PartId {
    PartId::new(0x2300 + n).unwrap()
}

fn staff_id(n: u128) -> StaffId {
    StaffId::new(0x3300 + n).unwrap()
}

fn event_id(n: u128) -> EventId {
    EventId::new(0x4300 + n).unwrap()
}

fn note_id(n: u128) -> NoteId {
    NoteId::new(0x5300 + n).unwrap()
}

fn sound_id(n: u128) -> PercussionSoundId {
    PercussionSoundId::new(0x8300 + n).unwrap()
}

fn slot(staff: u128, voice: u8) -> VoiceSlot {
    VoiceSlot::new(staff_id(staff), VoiceNumber::new(voice).unwrap())
}

fn offset(n: i64, d: u64) -> LocalOffset {
    LocalOffset::new(Rational::new(n, d).unwrap()).unwrap()
}

fn at(measure: u128, n: i64, d: u64) -> MeasurePosition {
    MeasurePosition::new(measure_id(measure), offset(n, d))
}

fn quarters(n: i64, d: u64) -> OrdinaryLength {
    OrdinaryLength::new(Rational::new(n, d).unwrap()).unwrap()
}

fn int(n: i64) -> Rational {
    Rational::new(n, 1).unwrap()
}

fn pitch(step: Step, alt: Alteration, oct: i8) -> SpelledPitch {
    SpelledPitch::new(step, alt, oct).unwrap()
}

fn fingering(s: u8, f: u8) -> Fingering {
    Fingering::new(StringNumber::new(s).unwrap(), Fret::new(f))
}

fn quarter() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

fn half() -> WrittenValue {
    WrittenValue::new(NoteValue::Half, 0).unwrap()
}

fn sixteenth() -> WrittenValue {
    WrittenValue::new(NoteValue::Sixteenth, 0).unwrap()
}

fn whole() -> WrittenValue {
    WrittenValue::new(NoteValue::Whole, 0).unwrap()
}

fn occ(measure: u128, pass: u32) -> Occurrence {
    Occurrence::new(measure_id(measure), pass).unwrap()
}

fn req(service: &CommandService, operation: u128, action: Action) -> Request {
    Request {
        project: service.snapshot().id(),
        session: service.session(),
        expected: service.revision(),
        operation: op(operation),
        action,
    }
}

fn edit(commands: impl IntoIterator<Item = Command>) -> Action {
    Action::Edit {
        commands: commands.into_iter().collect(),
        playability: Playability::Report,
    }
}

fn propose(commands: impl IntoIterator<Item = Command>) -> Action {
    Action::Propose {
        commands: commands.into_iter().collect(),
        playability: Playability::Report,
    }
}

fn accept(service: &mut CommandService, operation: u128, action: Action) -> Outcome {
    service
        .submit(req(service, operation, action))
        .unwrap()
        .outcome
}

fn propose_now(
    service: &mut CommandService,
    operation: u128,
    commands: impl IntoIterator<Item = Command>,
) -> ProposalId {
    match accept(service, operation, propose(commands)) {
        Outcome::Proposed { proposal } => proposal,
        other => panic!("expected Proposed, got {other:?}"),
    }
}

fn approve_now(
    service: &mut CommandService,
    operation: u128,
    proposal: ProposalId,
) -> Result<Outcome, CommandError> {
    let review = service.review(proposal, Evidence::ScoreOnly)?;
    Ok(service
        .submit(req(
            service,
            operation,
            Action::Approve { proposal, review },
        ))?
        .outcome)
}

/// Three-part base fixture (piano 2 staves, guitar 1 staff, B-flat clarinet 1 staff)
/// over 4 four-quarter bars.
fn trio_project() -> Project {
    let four_four = TimeSignature::new(4, 4).unwrap();
    let bars: Vec<Measure> = (1..=4)
        .map(|n| Measure::with_time_signature(measure_id(n), four_four))
        .collect();
    let g1 = Note::fretted(
        note_id(1),
        pitch(Step::E, Alteration::Natural, 4),
        fingering(1, 0),
    );
    let guitar_e1 = Event::new(event_id(1), at(1, 0, 1), quarter(), g1).unwrap();
    let guitar = Part::new(
        part_id(1),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [Staff::new(
            staff_id(1),
            [Voice::new(VoiceNumber::new(1).unwrap(), [guitar_e1]).unwrap()],
        )
        .unwrap()],
    )
    .unwrap();

    let piano_rh = Staff::new(
        staff_id(2),
        [Voice::new(
            VoiceNumber::new(1).unwrap(),
            [Event::chord(
                event_id(2),
                at(1, 0, 1),
                quarter(),
                [
                    Note::pitched(note_id(2), pitch(Step::C, Alteration::Natural, 5)),
                    Note::pitched(note_id(3), pitch(Step::E, Alteration::Natural, 5)),
                ],
            )
            .unwrap()],
        )
        .unwrap()],
    )
    .unwrap();
    let piano_lh = Staff::new(
        staff_id(3),
        [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
    )
    .unwrap();
    let piano = Part::new(
        part_id(2),
        InstrumentAssignment::piano(),
        [piano_rh, piano_lh],
    )
    .unwrap();

    let clarinet_note = Event::new(
        event_id(3),
        at(1, 0, 1),
        quarter(),
        Note::pitched(note_id(4), pitch(Step::G, Alteration::Natural, 4)),
    )
    .unwrap();
    let clarinet = Part::new(
        part_id(3),
        InstrumentAssignment::b_flat_clarinet(),
        [Staff::new(
            staff_id(4),
            [Voice::new(VoiceNumber::new(1).unwrap(), [clarinet_note]).unwrap()],
        )
        .unwrap()],
    )
    .unwrap();

    Project::new(
        project_id(),
        Timeline::new(bars).unwrap(),
        Some(Score::new([guitar, piano, clarinet]).unwrap()),
    )
    .unwrap()
}

mod note_grace_tie_and_marking_commands {
    use super::*;

    #[test]
    fn change_accidental_works_across_piano_clarinet_and_guitar_with_choose_string() {
        let start = trio_project();
        let mut service = CommandService::open(start.clone(), session());

        // Piano C5 -> C#5 (MIDI 73).
        // B-flat clarinet written A4 (sounding G4, MIDI 67) -> written Ab4 (sounding Gb4, MIDI 66).
        // Guitar g1 (written E5, string 1 fret 0) -> written Eb5 cannot play on string 1 -> ChooseString!
        let err = service
            .submit(req(
                &service,
                1,
                edit([Command::ChangeAccidental {
                    note: note_id(1),
                    alteration: Alteration::Flat,
                    string: None,
                }]),
            ))
            .unwrap_err();
        assert!(matches!(
            err,
            CommandError::Rejected {
                command: 0,
                reason: Rejection::ChooseString(ref choices),
            } if choices.contains(&fingering(2, 4))
        ));
        assert_eq!(service.snapshot(), &start);

        // Apply piano sharp, clarinet flat, and guitar Eb5 on explicit string 2 (fret 4, sounding Eb4, MIDI 63).
        let outcome = accept(
            &mut service,
            2,
            edit([
                Command::ChangeAccidental {
                    note: note_id(2),
                    alteration: Alteration::Sharp,
                    string: None,
                },
                Command::ChangeAccidental {
                    note: note_id(4),
                    alteration: Alteration::Flat,
                    string: None,
                },
                Command::ChangeAccidental {
                    note: note_id(1),
                    alteration: Alteration::Flat,
                    string: Some(StringNumber::new(2).unwrap()),
                },
            ]),
        );
        assert!(matches!(outcome, Outcome::Edited { .. }));

        let p = service.snapshot().describe_note(note_id(2)).unwrap();
        assert_eq!(p.sounding(), Some(pitch(Step::C, Alteration::Sharp, 5)));
        assert_eq!(p.midi(), Some(73));

        let cl = service.snapshot().describe_note(note_id(4)).unwrap();
        assert_eq!(cl.written(), Some(pitch(Step::A, Alteration::Flat, 4)));
        assert_eq!(cl.sounding(), Some(pitch(Step::G, Alteration::Flat, 4)));
        assert_eq!(cl.midi(), Some(66));

        let g = service.snapshot().describe_note(note_id(1)).unwrap();
        assert_eq!(g.written(), Some(pitch(Step::E, Alteration::Flat, 5)));
        assert_eq!(g.sounding(), Some(pitch(Step::E, Alteration::Flat, 4)));
        assert_eq!(g.fingering(), Some(fingering(2, 4)));
        assert_eq!(g.midi(), Some(63));

        // Undo restores exact starting state.
        accept(&mut service, 3, Action::Undo);
        assert_eq!(service.snapshot(), &start);
    }

    #[test]
    fn delete_note_splits_chord_deletes_sole_note_and_cleans_ties() {
        let mut service = CommandService::open(trio_project(), session());

        // Insert a second E5 on beat 2 of piano RH and tie chord tone E5 (note 3) into it in one batch!
        let outcome = accept(
            &mut service,
            1,
            edit([
                Command::InsertNote {
                    voice: slot(2, 1),
                    position: at(1, 1, 1),
                    value: quarter(),
                    input: NoteInput::Pitched {
                        written: pitch(Step::E, Alteration::Natural, 5),
                    },
                },
                Command::AddTie {
                    from: NoteRef::Existing(note_id(3)),
                    to: NoteRef::Inserted(0),
                },
            ]),
        );
        let Outcome::Edited { results, .. } = outcome else {
            panic!("expected Edited");
        };
        let CommandResult::NoteInserted { note: tied_e5, .. } = results[0] else {
            panic!("expected NoteInserted");
        };
        assert_eq!(
            service.snapshot().score().unwrap().ties(),
            [Tie::new(note_id(3), tied_e5)]
        );

        // Delete chord tone note_id(3): event_id(2) survives with note_id(2) alone, and the tie is removed cleanly!
        accept(
            &mut service,
            2,
            edit([Command::DeleteNote { note: note_id(3) }]),
        );
        assert!(service.snapshot().score().unwrap().ties().is_empty());
        assert!(service.snapshot().describe_note(note_id(3)).is_none());
        let kept_c5 = service.snapshot().describe_note(note_id(2)).unwrap();
        assert_eq!(kept_c5.event, event_id(2));

        // Delete sole remaining note note_id(2): event_id(2) is deleted too.
        accept(
            &mut service,
            3,
            edit([Command::DeleteNote { note: note_id(2) }]),
        );
        assert!(service.snapshot().describe_note(note_id(2)).is_none());
        assert_eq!(
            service
                .snapshot()
                .score()
                .unwrap()
                .voice(slot(2, 1))
                .unwrap()
                .events()
                .len(),
            1
        );

        // Undo brings back C5 alone, second Undo brings back chord + tie cleanly.
        accept(&mut service, 4, Action::Undo);
        assert!(service.snapshot().describe_note(note_id(2)).is_some());
        accept(&mut service, 5, Action::Undo);
        assert_eq!(
            service.snapshot().score().unwrap().ties(),
            [Tie::new(note_id(3), tied_e5)]
        );
    }

    #[test]
    fn grace_events_and_staff_and_timeline_markings_round_trip_with_undo_redo() {
        let start = trio_project();
        let mut service = CommandService::open(start.clone(), session());

        let outcome = accept(
            &mut service,
            1,
            edit([
                Command::InsertGraceNote {
                    voice: slot(2, 1),
                    position: at(1, 0, 1),
                    sequence: 0,
                    kind: GraceKind::Acciaccatura,
                    value: sixteenth(),
                    input: NoteInput::Pitched {
                        written: pitch(Step::B, Alteration::Natural, 4),
                    },
                },
                Command::SetClef {
                    staff: staff_id(2),
                    position: at(1, 0, 1),
                    clef: Clef::Treble,
                },
                Command::SetClef {
                    staff: staff_id(3),
                    position: at(1, 0, 1),
                    clef: Clef::Bass,
                },
                Command::SetWrittenKey {
                    staff: staff_id(4),
                    measure: measure_id(1),
                    key: KeySignature::new(3).unwrap(), // A major written -> G major concert
                },
                Command::SetDynamic {
                    staff: staff_id(2),
                    position: at(1, 0, 1),
                    voice: None,
                    dynamic: Dynamic::Mf,
                },
                Command::SetWrittenTempo {
                    position: at(1, 0, 1),
                    mark: TempoMark::quarter(int(112)).unwrap(),
                },
                Command::SetRepeatMarkers {
                    marker: RepeatMarker::new(
                        measure_id(1),
                        BarlineStart::RepeatStart,
                        BarlineEnd::RepeatEnd {
                            times: RepeatCount::TWICE,
                        },
                        Some(Ending::new([1]).unwrap()),
                    ),
                },
            ]),
        );
        let Outcome::Edited { results, .. } = outcome else {
            panic!("expected Edited");
        };
        let CommandResult::GraceNoteInserted { grace, note } = results[0] else {
            panic!("expected GraceNoteInserted");
        };

        let snap = service.snapshot();
        assert_eq!(
            snap.describe_grace_note(note).unwrap().written(),
            Some(pitch(Step::B, Alteration::Natural, 4))
        );
        assert_eq!(snap.clef_at(staff_id(2), at(1, 0, 1)), Some(Clef::Treble));
        assert_eq!(snap.clef_at(staff_id(3), at(1, 0, 1)), Some(Clef::Bass));
        assert_eq!(
            snap.concert_key_at(staff_id(4), measure_id(1)),
            Some(KeySignature::new(1).unwrap())
        );
        assert_eq!(snap.dynamic_at(slot(2, 1), at(1, 0, 1)), Some(Dynamic::Mf));
        assert_eq!(snap.timeline().written_tempos().len(), 1);
        assert_eq!(snap.timeline().repeat_markers().len(), 1);

        // Remove the grace event and its surrounding markings. The dynamic's
        // removal is checked separately in editing_core::markings.
        accept(
            &mut service,
            2,
            edit([
                Command::DeleteGraceEvent { grace },
                Command::RemoveClef {
                    staff: staff_id(3),
                    position: at(1, 0, 1),
                },
                Command::RemoveWrittenKey {
                    staff: staff_id(4),
                    measure: measure_id(1),
                },
                Command::RemoveDynamic {
                    staff: staff_id(2),
                    position: at(1, 0, 1),
                    voice: None,
                },
                Command::RemoveWrittenTempo {
                    position: at(1, 0, 1),
                },
                Command::SetRepeatMarkers {
                    marker: RepeatMarker::new(
                        measure_id(1),
                        BarlineStart::Normal,
                        BarlineEnd::Normal,
                        None,
                    ),
                },
            ]),
        );
        assert!(service.snapshot().describe_grace_note(note).is_none());
        assert_eq!(service.snapshot().clef_at(staff_id(3), at(1, 0, 1)), None);
        assert_eq!(
            service
                .snapshot()
                .written_key_at(staff_id(4), measure_id(1)),
            None
        );
        assert!(service.snapshot().timeline().written_tempos().is_empty());
        assert!(service.snapshot().timeline().repeat_markers().is_empty());

        // Undo & Redo preserve identities.
        accept(&mut service, 3, Action::Undo);
        assert_eq!(
            service
                .snapshot()
                .describe_grace_note(note)
                .unwrap()
                .grace_event,
            grace
        );
        accept(&mut service, 4, Action::Undo);
        assert_eq!(service.snapshot(), &start);
        accept(&mut service, 5, Action::Redo);
        assert_eq!(
            service
                .snapshot()
                .describe_grace_note(note)
                .unwrap()
                .grace_event,
            grace
        );
    }
}

mod structural_copy_and_delete {
    use super::*;

    #[test]
    fn add_and_delete_parts_staves_voices_including_on_audio_only_project() {
        // Start with an audio-only project (score == None) and add a 4-string bass part!
        let timeline = Timeline::new([Measure::new(measure_id(1), quarters(4, 1))]).unwrap();
        let audio_only = Project::new(project_id(), timeline, None).unwrap();
        let mut service = CommandService::open(audio_only.clone(), session());

        let outcome = accept(
            &mut service,
            1,
            edit([Command::AddPart {
                instrument: InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
                staves: 1,
                voices_per_staff: 1,
            }]),
        );
        let Outcome::Edited { results, .. } = outcome else {
            panic!("expected Edited");
        };
        let CommandResult::PartAdded { part, staves } = &results[0] else {
            panic!("expected PartAdded");
        };
        let (bass_part, bass_staff) = (*part, staves[0]);
        assert_eq!(service.snapshot().score().unwrap().parts().len(), 1);

        // Check the added staff; editing_core::structure checks the added voice.
        let outcome = accept(
            &mut service,
            2,
            edit([
                Command::AddStaff {
                    part: bass_part,
                    voices: 1,
                },
                Command::AddVoice {
                    staff: bass_staff,
                    voice: VoiceNumber::new(2).unwrap(),
                },
            ]),
        );
        let Outcome::Edited { results, .. } = outcome else {
            panic!("expected Edited");
        };
        let CommandResult::StaffAdded {
            staff: extra_staff, ..
        } = results[0]
        else {
            panic!("expected StaffAdded");
        };
        assert_eq!(
            service
                .snapshot()
                .score()
                .unwrap()
                .part(bass_part)
                .unwrap()
                .staves()
                .len(),
            2
        );

        // Delete the extra staff, then delete the whole part.
        accept(
            &mut service,
            3,
            edit([Command::DeleteStaff { staff: extra_staff }]),
        );
        assert_eq!(
            service
                .snapshot()
                .score()
                .unwrap()
                .part(bass_part)
                .unwrap()
                .staves()
                .len(),
            1
        );
        accept(
            &mut service,
            4,
            edit([Command::DeletePart { part: bass_part }]),
        );
        assert!(service.snapshot().score().unwrap().parts().is_empty());

        // Undo restores part and staves with original identities.
        accept(&mut service, 5, Action::Undo);
        assert!(
            service
                .snapshot()
                .score()
                .unwrap()
                .part(bass_part)
                .is_some()
        );
    }

    #[test]
    fn insert_resize_and_delete_measures_guard_clip_links_and_clean_dangling_state() {
        let rate = SampleRate::new(48_000).unwrap();
        let source = Source::new(SourceId::new(1).unwrap(), rate, 48_000).unwrap();
        let bars = [
            Measure::with_time_signature(measure_id(1), TimeSignature::new(4, 4).unwrap()),
            Measure::with_time_signature(measure_id(2), TimeSignature::new(4, 4).unwrap()),
            Measure::with_time_signature(measure_id(3), TimeSignature::new(4, 4).unwrap()),
        ];
        let timeline = Timeline::new(bars).unwrap();
        // Clip linked to occurrence (bar 2, pass 1) at quarter 4.
        let clip = Clip::new(
            ClipId::new(1).unwrap(),
            source.id(),
            SourceRange::new(SourceFrame::new(0), SourceFrame::new(48_000)).unwrap(),
            Anchor::Beat(PerformancePosition::new(int(4))),
        )
        .with_link(OccurrenceLink::new(
            occ(2, 1),
            PerformancePosition::new(int(4)),
        ));
        let media = Media::new(
            [source],
            [Track::new(TrackId::new(1).unwrap(), [clip]).unwrap()],
        )
        .unwrap();
        let score = Score::new([Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [Staff::new(
                staff_id(1),
                [Voice::new(
                    VoiceNumber::new(1).unwrap(),
                    [
                        Event::new(
                            event_id(1),
                            at(1, 3, 1),
                            quarter(),
                            Note::pitched(note_id(1), pitch(Step::C, Alteration::Natural, 4)),
                        )
                        .unwrap(),
                        Event::new(
                            event_id(2),
                            at(2, 0, 1),
                            quarter(),
                            Note::pitched(note_id(2), pitch(Step::C, Alteration::Natural, 4)),
                        )
                        .unwrap(),
                    ],
                )
                .unwrap()],
            )
            .unwrap()
            .with_clefs([librecompose_project_core::ClefChange::new(
                at(1, 0, 1),
                Clef::Treble,
            )])
            .unwrap()],
        )
        .unwrap()])
        .unwrap()
        .with_ties([Tie::new(note_id(1), note_id(2))])
        .unwrap();
        let start = Project::with_media(project_id(), timeline, Some(score), media).unwrap();
        let mut service = CommandService::open(start.clone(), session());

        // Inserting a measure InForm before bar 2 would shift bar 2 from quarter 4 -> rejected by clip link!
        let err = service
            .submit(req(
                &service,
                1,
                edit([Command::InsertMeasure {
                    before: Some(measure_id(2)),
                    length: quarters(4, 1),
                    time_signature: Some(TimeSignature::new(4, 4).unwrap()),
                    kind: MeasureKind::Regular,
                    form: MeasureFormPlacement::InForm,
                }]),
            ))
            .unwrap_err();
        assert_eq!(
            err,
            CommandError::Rejected {
                command: 0,
                reason: Rejection::LinkedOccurrence {
                    clip: ClipId::new(1).unwrap(),
                    occurrence: occ(2, 1),
                },
            }
        );
        assert_eq!(service.snapshot(), &start);

        // Resizing bar 1 to 3/4 rejects the note at beat 4 before moving the linked occurrence.
        let err = service
            .submit(req(
                &service,
                2,
                edit([Command::SetMeasureLength {
                    measure: measure_id(1),
                    length: quarters(3, 1),
                    time_signature: Some(TimeSignature::new(3, 4).unwrap()),
                    kind: MeasureKind::Regular,
                }]),
            ))
            .unwrap_err();
        assert!(matches!(
            err,
            CommandError::Rejected {
                command: 0,
                reason: Rejection::MeasureOverflow { .. },
            }
        ));

        // Deleting bar 1 would shift bar 2 -> rejected by clip link!
        let err = service
            .submit(req(
                &service,
                3,
                edit([Command::DeleteMeasure {
                    measure: measure_id(1),
                }]),
            ))
            .unwrap_err();
        assert_eq!(
            err,
            CommandError::Rejected {
                command: 0,
                reason: Rejection::LinkedOccurrence {
                    clip: ClipId::new(1).unwrap(),
                    occurrence: occ(2, 1),
                },
            }
        );

        // Unlink clip + delete bar 1 in one atomic batch: succeeds, cleans bar 1's events, clef, and cross-bar tie!
        // Media source and clip range stay untouched!
        accept(
            &mut service,
            4,
            edit([
                Command::UnlinkClip {
                    clip: ClipId::new(1).unwrap(),
                },
                Command::DeleteMeasure {
                    measure: measure_id(1),
                },
            ]),
        );
        let after = service.snapshot();
        assert_eq!(after.timeline().measures().len(), 2);
        assert!(after.score().unwrap().ties().is_empty());
        assert!(after.describe_note(note_id(1)).is_none());
        assert!(after.describe_note(note_id(2)).is_some());
        assert!(
            after.score().unwrap().parts()[0].staves()[0]
                .clefs()
                .is_empty()
        );
        assert_eq!(
            after.media().tracks()[0].clips()[0].range(),
            SourceRange::new(SourceFrame::new(0), SourceFrame::new(48_000)).unwrap()
        );

        // InForm insertion before a repeated measure has no unique position in the form.
        accept(
            &mut service,
            5,
            edit([Command::ChangeForm {
                order: vec![measure_id(2), measure_id(3), measure_id(2)],
            }]),
        );
        let amb = service
            .submit(req(
                &service,
                6,
                edit([Command::InsertMeasure {
                    before: Some(measure_id(2)),
                    length: quarters(4, 1),
                    time_signature: Some(TimeSignature::new(4, 4).unwrap()),
                    kind: MeasureKind::Regular,
                    form: MeasureFormPlacement::InForm,
                }]),
            ))
            .unwrap_err();
        assert_eq!(
            amb,
            CommandError::Rejected {
                command: 0,
                reason: Rejection::AmbiguousFormPlacement(measure_id(2)),
            }
        );
    }

    #[test]
    fn copy_measures_mints_fresh_ids_reconnects_internal_ties_drops_boundary_ties_and_rejects_overflow()
     {
        // 5 bars: bars 1–4 are 4/4, bar 5 is 2/4 (too short for a beat-4 event!).
        let four_four = TimeSignature::new(4, 4).unwrap();
        let two_four = TimeSignature::new(2, 4).unwrap();
        let bars = [
            Measure::with_time_signature(measure_id(1), four_four),
            Measure::with_time_signature(measure_id(2), four_four),
            Measure::with_time_signature(measure_id(3), four_four),
            Measure::with_time_signature(measure_id(4), four_four),
            Measure::with_time_signature(measure_id(5), two_four),
        ];
        // Bar 1: n1 at [0,1) tied intra-bar to n2 at [1,2); n3 at [3,4) tied cross-bar to n4 in Bar 2 [0,1).
        // Bar 2: n4 at [0,1); n5 at [3,4) tied cross-bar to n6 in Bar 3 [0,1) (boundary-crossing when copying [1,2]!).
        let events = [
            Event::new(
                event_id(1),
                at(1, 0, 1),
                quarter(),
                Note::pitched(note_id(1), pitch(Step::C, Alteration::Natural, 5)),
            )
            .unwrap(),
            Event::new(
                event_id(2),
                at(1, 1, 1),
                quarter(),
                Note::pitched(note_id(2), pitch(Step::C, Alteration::Natural, 5)),
            )
            .unwrap(),
            Event::new(
                event_id(3),
                at(1, 3, 1),
                quarter(),
                Note::pitched(note_id(3), pitch(Step::G, Alteration::Natural, 4)),
            )
            .unwrap(),
            Event::new(
                event_id(4),
                at(2, 0, 1),
                quarter(),
                Note::pitched(note_id(4), pitch(Step::G, Alteration::Natural, 4)),
            )
            .unwrap(),
            Event::new(
                event_id(5),
                at(2, 3, 1),
                quarter(),
                Note::pitched(note_id(5), pitch(Step::D, Alteration::Natural, 5)),
            )
            .unwrap(),
            Event::new(
                event_id(6),
                at(3, 0, 1),
                quarter(),
                Note::pitched(note_id(6), pitch(Step::D, Alteration::Natural, 5)),
            )
            .unwrap(),
        ];
        let score = Score::new([Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [Staff::new(
                staff_id(1),
                [Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap()],
            )
            .unwrap()],
        )
        .unwrap()])
        .unwrap()
        .with_ties([
            Tie::new(note_id(1), note_id(2)),
            Tie::new(note_id(3), note_id(4)),
            Tie::new(note_id(5), note_id(6)),
        ])
        .unwrap();
        let start = Project::new(project_id(), Timeline::new(bars).unwrap(), Some(score)).unwrap();
        let mut service = CommandService::open(start.clone(), session());

        // Copying bar 1 into 2/4 bar 5 overflows at beat 4 -> atomic rollback!
        let err = service
            .submit(req(
                &service,
                1,
                edit([Command::CopyMeasures {
                    source: vec![measure_id(1)],
                    target_start: measure_id(5),
                    scope: CopyScope::AllParts,
                }]),
            ))
            .unwrap_err();
        assert!(matches!(
            err,
            CommandError::Rejected {
                command: 0,
                reason: Rejection::MeasureOverflow { .. },
            }
        ));
        assert_eq!(service.snapshot(), &start);

        // Copy bars [1, 2] into bars [3, 4]:
        // Copied note placement and content are checked in editing_core::copies.
        // - Mints 5 fresh events and 5 fresh notes (distinct from 1..=6).
        // - Reconnects the 2 internal ties (intra-bar in bar 3 and cross-bar bar 3 -> bar 4).
        // - Drops the boundary-crossing tie from copied n5 (bar 4 beat 4 -> nothing).
        let outcome = accept(
            &mut service,
            2,
            edit([Command::CopyMeasures {
                source: vec![measure_id(1), measure_id(2)],
                target_start: measure_id(3),
                scope: CopyScope::AllParts,
            }]),
        );
        let Outcome::Edited { results, .. } = outcome else {
            panic!("expected Edited");
        };
        let CommandResult::MeasuresCopied {
            target_measures,
            events: new_events,
            notes: new_notes,
        } = &results[0]
        else {
            panic!("expected MeasuresCopied");
        };
        assert_eq!(target_measures, &[measure_id(3), measure_id(4)]);
        assert_eq!(new_events.len(), 5);
        assert_eq!(new_notes.len(), 5);
        for old in 1..=6 {
            assert!(!new_notes.contains(&note_id(old)));
        }

        // Ties in resulting score: original internal ties (1->2, 3->4) + 2 copied internal ties = 4 ties!
        let ties = service.snapshot().score().unwrap().ties();
        assert_eq!(ties.len(), 4);
        assert!(ties.contains(&Tie::new(note_id(1), note_id(2))));
        assert!(ties.contains(&Tie::new(note_id(3), note_id(4))));
        assert!(ties.contains(&Tie::new(new_notes[0], new_notes[1])));
        assert!(ties.contains(&Tie::new(new_notes[2], new_notes[3])));

        // Undo restores exact starting state (including n6 and tie 5->6).
        accept(&mut service, 3, Action::Undo);
        assert_eq!(service.snapshot(), &start);
    }
}

mod proposals_permissions_and_staleness {
    use super::*;

    #[test]
    fn retune_key_change_grid_edit_and_tie_make_dependent_proposals_stale_even_after_undo() {
        let mut service = CommandService::open(trio_project(), session());

        // Propose three disjoint edits on base revision 0:
        // - guitar fret edit on bar 1
        // - clarinet written pitch edit on bar 1
        // - piano note insertion on bar 2
        let guitar_p = propose_now(
            &mut service,
            1,
            [Command::ChangeFret {
                note: note_id(1),
                fingering: fingering(1, 2),
                key: KeySignature::new(1).unwrap(),
            }],
        );
        let clarinet_p = propose_now(
            &mut service,
            2,
            [Command::ChangeWrittenPitch {
                note: note_id(4),
                written: pitch(Step::B, Alteration::Natural, 4),
                string: None,
            }],
        );
        let piano_p = propose_now(
            &mut service,
            3,
            [Command::InsertNote {
                voice: slot(2, 1),
                position: at(2, 0, 1),
                value: quarter(),
                input: NoteInput::Pitched {
                    written: pitch(Step::G, Alteration::Natural, 5),
                },
            }],
        );

        // Retune guitar to Drop D, then Undo it!
        let drop_d = FrettedInstrument::guitar(
            Tuning::new([
                pitch(Step::E, Alteration::Natural, 4),
                pitch(Step::B, Alteration::Natural, 3),
                pitch(Step::G, Alteration::Natural, 3),
                pitch(Step::D, Alteration::Natural, 3),
                pitch(Step::A, Alteration::Natural, 2),
                pitch(Step::D, Alteration::Natural, 2),
            ])
            .unwrap(),
            Fret::new(22),
            Capo::NONE,
        )
        .unwrap();
        accept(
            &mut service,
            4,
            edit([Command::RetunePart {
                part: part_id(1),
                instrument: drop_d,
                policy: RetunePolicy::PreserveFrets {
                    fallback_key: KeySignature::new(0).unwrap(),
                },
            }]),
        );
        accept(&mut service, 5, Action::Undo);

        // Guitar proposal MUST be stale even after Undo; clarinet & piano stay fresh!
        assert_eq!(
            service.changed(guitar_p).unwrap(),
            vec![Dependency::Instrument(part_id(1))]
        );
        assert!(service.changed(clarinet_p).unwrap().is_empty());
        assert!(service.changed(piano_p).unwrap().is_empty());

        // Set written key on clarinet staff, then Undo it!
        accept(
            &mut service,
            6,
            edit([Command::SetWrittenKey {
                staff: staff_id(4),
                measure: measure_id(1),
                key: KeySignature::new(3).unwrap(),
            }]),
        );
        accept(&mut service, 7, Action::Undo);

        // Clarinet proposal MUST be stale even after Undo; piano proposal STILL stays fresh and approves!
        assert_eq!(
            service.changed(clarinet_p).unwrap(),
            vec![Dependency::StaffMarkings(staff_id(4))]
        );
        assert!(service.changed(piano_p).unwrap().is_empty());
        approve_now(&mut service, 8, piano_p).unwrap();

        // Propose another piano edit, then insert a measure (GridOnly) and Undo it -> stale!
        let piano_p2 = propose_now(
            &mut service,
            9,
            [Command::InsertNote {
                voice: slot(2, 1),
                position: at(3, 0, 1),
                value: quarter(),
                input: NoteInput::Pitched {
                    written: pitch(Step::A, Alteration::Natural, 5),
                },
            }],
        );
        accept(
            &mut service,
            10,
            edit([Command::InsertMeasure {
                before: None,
                length: quarters(4, 1),
                time_signature: Some(TimeSignature::new(4, 4).unwrap()),
                kind: MeasureKind::Regular,
                form: MeasureFormPlacement::GridOnly,
            }]),
        );
        accept(&mut service, 11, Action::Undo);
        assert!(
            service
                .changed(piano_p2)
                .unwrap()
                .contains(&Dependency::Grid)
        );
    }

    #[test]
    fn structural_proposals_require_unchanged_base_and_disjoint_tie_and_marking_proposals_rebase() {
        let mut service = CommandService::open(trio_project(), session());

        // Add a second E4 on guitar beat 2 so we can propose AddTie.
        let Outcome::Edited { results, .. } = accept(
            &mut service,
            1,
            edit([Command::InsertNote {
                voice: slot(1, 1),
                position: at(1, 1, 1),
                value: quarter(),
                input: NoteInput::Fret {
                    fingering: fingering(1, 0),
                    key: KeySignature::new(1).unwrap(),
                },
            }]),
        ) else {
            panic!("expected Edited");
        };
        let CommandResult::NoteInserted { note: g2, .. } = results[0] else {
            panic!("expected NoteInserted");
        };

        // Propose:
        // 1. Structural AddPart (reads Document -> cannot rebase across any commit)
        // 2. Guitar AddTie(g1, g2)
        // 3. Piano SetDynamic(mf)
        let struct_p = propose_now(
            &mut service,
            2,
            [Command::AddPart {
                instrument: InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
                staves: 1,
                voices_per_staff: 1,
            }],
        );
        let tie_p = propose_now(
            &mut service,
            3,
            [Command::AddTie {
                from: NoteRef::Existing(note_id(1)),
                to: NoteRef::Existing(g2),
            }],
        );
        let dyn_p = propose_now(
            &mut service,
            4,
            [Command::SetDynamic {
                staff: staff_id(2),
                position: at(1, 0, 1),
                voice: None,
                dynamic: Dynamic::Mf,
            }],
        );
        let note_edit_on_g1 = propose_now(
            &mut service,
            5,
            [Command::ChangeFret {
                note: note_id(1),
                fingering: fingering(1, 2),
                key: KeySignature::new(1).unwrap(),
            }],
        );

        // Approve piano dynamic first.
        approve_now(&mut service, 6, dyn_p).unwrap();

        // Structural AddPart MUST be stale (Dependency::Document), never silently dropped!
        assert_eq!(
            service.review(struct_p, Evidence::ScoreOnly),
            Err(CommandError::StaleProposal {
                proposal: struct_p,
                changed: vec![Dependency::Document],
            })
        );

        // Guitar tie proposal is disjoint from piano dynamic -> rebases cleanly, preserving BOTH!
        approve_now(&mut service, 7, tie_p).unwrap();
        assert_eq!(
            service.snapshot().dynamic_at(slot(2, 1), at(1, 0, 1)),
            Some(Dynamic::Mf)
        );
        assert_eq!(
            service.snapshot().score().unwrap().ties(),
            [Tie::new(note_id(1), g2)]
        );

        // Note edit on g1 MUST now be stale because AddTie touched g1's cell!
        assert!(matches!(
            service.review(note_edit_on_g1, Evidence::ScoreOnly),
            Err(CommandError::StaleProposal { .. })
        ));
    }

    #[test]
    fn delegate_grants_enforce_strict_s1_boundaries_with_zero_silent_inheritance() {
        let mut service = CommandService::open(trio_project(), session());
        // Insert E4 at bar 1 beat 4 and bar 2 beat 1 on guitar so we can test cross-bar tie scope.
        let Outcome::Edited { results, .. } = accept(
            &mut service,
            1,
            edit([
                Command::InsertNote {
                    voice: slot(1, 1),
                    position: at(1, 3, 1),
                    value: quarter(),
                    input: NoteInput::Fret {
                        fingering: fingering(1, 0),
                        key: KeySignature::new(1).unwrap(),
                    },
                },
                Command::InsertNote {
                    voice: slot(1, 1),
                    position: at(2, 0, 1),
                    value: quarter(),
                    input: NoteInput::Fret {
                        fingering: fingering(1, 0),
                        key: KeySignature::new(1).unwrap(),
                    },
                },
            ]),
        ) else {
            panic!("expected Edited");
        };
        let CommandResult::NoteInserted { note: b1_end, .. } = results[0] else {
            panic!("expected NoteInserted");
        };
        let CommandResult::NoteInserted { note: b2_start, .. } = results[1] else {
            panic!("expected NoteInserted");
        };

        // Grant covering ONLY guitar bar 1.
        let bar1_grant = service
            .grant(vec![Target::Measures {
                part: part_id(1),
                measures: vec![measure_id(1)],
            }])
            .unwrap();
        let snap_rev = service.revision();
        let pid = service.snapshot().id();
        let sid = service.session();
        let dreq = |operation: u128, commands: Vec<Command>| Request {
            project: pid,
            session: sid,
            expected: snap_rev,
            operation: op(operation),
            action: propose(commands),
        };

        // 1. Cross-bar tie bar 1 -> bar 2 is OUT OF SCOPE (bar 2 not granted).
        let err = service
            .delegate(bar1_grant)
            .submit(dreq(
                1,
                vec![Command::AddTie {
                    from: NoteRef::Existing(b1_end),
                    to: NoteRef::Existing(b2_start),
                }],
            ))
            .unwrap_err();
        assert!(matches!(err, CommandError::OutOfScope { .. }));

        // 2. Staff markings on guitar staff are OUT OF SCOPE (never inherited from Measures!).
        let err = service
            .delegate(bar1_grant)
            .submit(dreq(
                2,
                vec![Command::SetWrittenKey {
                    staff: staff_id(1),
                    measure: measure_id(1),
                    key: KeySignature::new(1).unwrap(),
                }],
            ))
            .unwrap_err();
        assert_eq!(
            err,
            CommandError::OutOfScope {
                grant: bar1_grant,
                dependency: Dependency::StaffMarkings(staff_id(1)),
            }
        );

        let retune = Command::RetunePart {
            part: part_id(1),
            instrument: FrettedInstrument::standard_guitar(Capo::at_fret(2)).unwrap(),
            policy: RetunePolicy::PreserveFrets {
                fallback_key: KeySignature::new(0).unwrap(),
            },
        };
        let measures = service
            .snapshot()
            .timeline()
            .measures()
            .iter()
            .map(Measure::id)
            .collect();
        let music_and_markings = vec![
            Target::Measures {
                part: part_id(1),
                measures,
            },
            Target::StaffMarkings(staff_id(1)),
        ];
        let missing_instrument = service.grant(music_and_markings.clone()).unwrap();
        assert_eq!(
            service
                .delegate(missing_instrument)
                .submit(dreq(3, vec![retune.clone()])),
            Err(CommandError::OutOfScope {
                grant: missing_instrument,
                dependency: Dependency::Instrument(part_id(1)),
            })
        );
        let enough = service
            .grant(
                music_and_markings
                    .into_iter()
                    .chain([Target::Instrument(part_id(1))])
                    .collect(),
            )
            .unwrap();
        let receipt = service
            .delegate(enough)
            .submit(dreq(3, vec![retune]))
            .unwrap();
        let Outcome::Proposed { proposal } = receipt.outcome else {
            panic!("expected retune proposal");
        };
        let candidate = service.proposal(proposal).unwrap().candidate().unwrap();
        let retuned = candidate.describe_note(b1_end).unwrap();
        assert_eq!(retuned.fingering(), Some(fingering(1, 0)));
        assert_eq!(retuned.midi(), Some(66));
        assert_eq!(
            service.snapshot().describe_note(b1_end).unwrap().midi(),
            Some(64)
        );

        // 4. Grid edit is OUT OF SCOPE.
        let err = service
            .delegate(bar1_grant)
            .submit(dreq(
                4,
                vec![Command::InsertMeasure {
                    before: None,
                    length: quarters(4, 1),
                    time_signature: None,
                    kind: MeasureKind::Regular,
                    form: MeasureFormPlacement::GridOnly,
                }],
            ))
            .unwrap_err();
        assert_eq!(
            err,
            CommandError::OutOfScope {
                grant: bar1_grant,
                dependency: Dependency::Grid,
            }
        );

        // 5. ScoreStructure edit is OUT OF SCOPE.
        let err = service
            .delegate(bar1_grant)
            .submit(dreq(
                5,
                vec![Command::AddPart {
                    instrument: InstrumentAssignment::piano(),
                    staves: 1,
                    voices_per_staff: 1,
                }],
            ))
            .unwrap_err();
        assert_eq!(
            err,
            CommandError::OutOfScope {
                grant: bar1_grant,
                dependency: Dependency::ScoreStructure,
            }
        );

        // Grant explicitly covering BOTH bar 1 and bar 2 authorizes the cross-bar tie.
        let both_bars = service
            .grant(vec![Target::Measures {
                part: part_id(1),
                measures: vec![measure_id(1), measure_id(2)],
            }])
            .unwrap();
        let receipt = service
            .delegate(both_bars)
            .submit(dreq(
                6,
                vec![Command::AddTie {
                    from: NoteRef::Existing(b1_end),
                    to: NoteRef::Existing(b2_start),
                }],
            ))
            .unwrap();
        let Outcome::Proposed { proposal } = receipt.outcome else {
            panic!("expected Proposed");
        };
        // Revoking the grant blocks review and approval!
        service.revoke_grant(both_bars).unwrap();
        assert_eq!(
            service.review(proposal, Evidence::ScoreOnly),
            Err(CommandError::GrantRevoked(both_bars))
        );
    }
}

mod s1_end_to_end_arrangement {
    use super::*;

    #[test]
    fn build_and_edit_complete_five_instrument_s1_arrangement_with_pickup_triplets_ties_and_clip() {
        // Shared S1 arrangement:
        // - 1-quarter pickup + 8 four-quarter bars (concert G major), with written tempo marks
        //   of 120 at the pickup and 96 at bar 5; the linear playback map stays at 120
        // - Real 2-staff Piano (replaces M0 substitute)
        // - Standard Guitar starting with `g1` (E4, written E5, MIDI 64, string 1 fret 0)
        // - Playable 4-string Bass (E1–A1–D2–G2)
        // - B-flat Clarinet (written A major -> concert G major; written A4 -> sounding G4)
        // - Named Drum Kit (Kick=36, Snare=38, Closed Hi-Hat=42)
        // - Beat-anchored audio clip at bar 5
        let four_four = TimeSignature::new(4, 4).unwrap();
        let pickup = Measure::pickup(measure_id(10), quarters(1, 1), four_four).unwrap();
        let mut bars = vec![pickup];
        for n in 1..=8 {
            bars.push(Measure::with_time_signature(measure_id(n), four_four));
        }
        let rate = SampleRate::new(48_000).unwrap();
        let source = Source::new(SourceId::new(1).unwrap(), rate, 48_000).unwrap();
        let clip = Clip::new(
            ClipId::new(1).unwrap(),
            source.id(),
            SourceRange::new(SourceFrame::new(0), SourceFrame::new(48_000)).unwrap(),
            Anchor::Beat(PerformancePosition::new(int(17))), // pickup(1) + 4 bars(16) = 17
        );
        let media = Media::new(
            [source],
            [Track::new(TrackId::new(1).unwrap(), [clip]).unwrap()],
        )
        .unwrap();
        let timeline = Timeline::new(bars).unwrap();
        let empty = Project::with_media(project_id(), timeline, None, media).unwrap();
        let mut service = CommandService::open(empty, session());

        let kit = PercussionKit::new([
            PercussionSound::new(sound_id(1), "Kick", Some(36)).unwrap(),
            PercussionSound::new(sound_id(2), "Snare", Some(38)).unwrap(),
            PercussionSound::new(sound_id(3), "Closed Hi-Hat", Some(42)).unwrap(),
        ])
        .unwrap();

        // Add all five parts transactionally!
        let Outcome::Edited { results, .. } = accept(
            &mut service,
            1,
            edit([
                Command::AddPart {
                    instrument: InstrumentAssignment::piano(),
                    staves: 2,
                    voices_per_staff: 1,
                },
                Command::AddPart {
                    instrument: InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
                    staves: 1,
                    voices_per_staff: 1,
                },
                Command::AddPart {
                    instrument: InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
                    staves: 1,
                    voices_per_staff: 1,
                },
                Command::AddPart {
                    instrument: InstrumentAssignment::b_flat_clarinet(),
                    staves: 1,
                    voices_per_staff: 1,
                },
                Command::AddPart {
                    instrument: InstrumentAssignment::percussion_kit(kit),
                    staves: 1,
                    voices_per_staff: 1,
                },
            ]),
        ) else {
            panic!("expected Edited");
        };
        let extract = |r: &CommandResult| match r {
            CommandResult::PartAdded { part, staves } => (*part, staves.clone()),
            other => panic!("expected PartAdded, got {other:?}"),
        };
        let (_piano_p, piano_staves) = extract(&results[0]);
        let (_guitar_p, guitar_staves) = extract(&results[1]);
        let (_bass_p, bass_staves) = extract(&results[2]);
        let (_cl_p, cl_staves) = extract(&results[3]);
        let (drums_p, drums_staves) = extract(&results[4]);
        let v1 = VoiceNumber::new(1).unwrap();
        let (rh, lh) = (
            VoiceSlot::new(piano_staves[0], v1),
            VoiceSlot::new(piano_staves[1], v1),
        );
        let guitar_v = VoiceSlot::new(guitar_staves[0], v1);
        let bass_v = VoiceSlot::new(bass_staves[0], v1);
        let cl_v = VoiceSlot::new(cl_staves[0], v1);
        let drums_v = VoiceSlot::new(drums_staves[0], v1);

        // Author clefs, keys, tempos, pickup note, g1, bass line, clarinet melody with tie,
        // drum groove, piano two-staff chord, and triplet!
        let triplet_eighth = WrittenValue::with_tuplet(
            NoteValue::Eighth,
            0,
            librecompose_project_core::TupletRatio::TRIPLET,
        )
        .unwrap();
        let Outcome::Edited {
            results: authored, ..
        } = accept(
            &mut service,
            2,
            Action::Edit {
                commands: vec![
                    Command::SetClef {
                        staff: piano_staves[0],
                        position: at(10, 0, 1),
                        clef: Clef::Treble,
                    },
                    Command::SetClef {
                        staff: piano_staves[1],
                        position: at(10, 0, 1),
                        clef: Clef::Bass,
                    },
                    Command::SetClef {
                        staff: guitar_staves[0],
                        position: at(10, 0, 1),
                        clef: Clef::TrebleOctaveDown,
                    },
                    Command::SetClef {
                        staff: bass_staves[0],
                        position: at(10, 0, 1),
                        clef: Clef::BassOctaveDown,
                    },
                    Command::SetClef {
                        staff: cl_staves[0],
                        position: at(10, 0, 1),
                        clef: Clef::Treble,
                    },
                    Command::SetClef {
                        staff: drums_staves[0],
                        position: at(10, 0, 1),
                        clef: Clef::Percussion,
                    },
                    Command::SetWrittenKey {
                        staff: piano_staves[0],
                        measure: measure_id(10),
                        key: KeySignature::new(1).unwrap(),
                    },
                    Command::SetWrittenKey {
                        staff: cl_staves[0],
                        measure: measure_id(10),
                        key: KeySignature::new(3).unwrap(),
                    },
                    Command::SetWrittenTempo {
                        position: at(10, 0, 1),
                        mark: TempoMark::quarter(int(120)).unwrap(),
                    },
                    Command::SetWrittenTempo {
                        position: at(5, 0, 1),
                        mark: TempoMark::quarter(int(96)).unwrap(),
                    },
                    // Pickup note in clarinet (written E4 -> sounding D4) tied into bar 1 beat 1!
                    Command::InsertNote {
                        voice: cl_v,
                        position: at(10, 0, 1),
                        value: quarter(),
                        input: NoteInput::Pitched {
                            written: pitch(Step::E, Alteration::Natural, 4),
                        },
                    },
                    Command::InsertNote {
                        voice: cl_v,
                        position: at(1, 0, 1),
                        value: half(),
                        input: NoteInput::Pitched {
                            written: pitch(Step::E, Alteration::Natural, 4),
                        },
                    },
                    Command::AddTie {
                        from: NoteRef::Inserted(10),
                        to: NoteRef::Inserted(11),
                    },
                    // Guitar g1 on bar 1 beat 1 (E4 open first string) + triplet run on beat 2.
                    Command::InsertNote {
                        voice: guitar_v,
                        position: at(1, 0, 1),
                        value: quarter(),
                        input: NoteInput::Fret {
                            fingering: fingering(1, 0),
                            key: KeySignature::new(1).unwrap(),
                        },
                    },
                    Command::InsertNote {
                        voice: guitar_v,
                        position: at(1, 1, 1),
                        value: triplet_eighth,
                        input: NoteInput::Fret {
                            fingering: fingering(1, 2),
                            key: KeySignature::new(1).unwrap(),
                        },
                    },
                    Command::InsertNote {
                        voice: guitar_v,
                        position: at(1, 4, 3),
                        value: triplet_eighth,
                        input: NoteInput::Fret {
                            fingering: fingering(1, 3),
                            key: KeySignature::new(1).unwrap(),
                        },
                    },
                    Command::InsertNote {
                        voice: guitar_v,
                        position: at(1, 5, 3),
                        value: triplet_eighth,
                        input: NoteInput::Fret {
                            fingering: fingering(1, 5),
                            key: KeySignature::new(1).unwrap(),
                        },
                    },
                    // Playable 4-string bass: open E1 on string 4 fret 0 (written E2, MIDI 28).
                    Command::InsertNote {
                        voice: bass_v,
                        position: at(1, 0, 1),
                        value: whole(),
                        input: NoteInput::Fret {
                            fingering: fingering(4, 0),
                            key: KeySignature::new(1).unwrap(),
                        },
                    },
                    // Piano RH + LH whole notes (G4 + G2).
                    Command::InsertNote {
                        voice: rh,
                        position: at(1, 0, 1),
                        value: whole(),
                        input: NoteInput::Pitched {
                            written: pitch(Step::G, Alteration::Natural, 4),
                        },
                    },
                    Command::InsertNote {
                        voice: lh,
                        position: at(1, 0, 1),
                        value: whole(),
                        input: NoteInput::Pitched {
                            written: pitch(Step::G, Alteration::Natural, 2),
                        },
                    },
                    // Drums: kick on beat 1, snare on beat 2.
                    Command::InsertNote {
                        voice: drums_v,
                        position: at(1, 0, 1),
                        value: quarter(),
                        input: NoteInput::Percussion { sound: sound_id(1) },
                    },
                    Command::InsertNote {
                        voice: drums_v,
                        position: at(1, 1, 1),
                        value: quarter(),
                        input: NoteInput::Percussion { sound: sound_id(2) },
                    },
                ],
                playability: Playability::Require,
            },
        )
        else {
            panic!("expected Edited");
        };

        let snap = service.snapshot();
        // Verify projections: ONLY guitar & bass have tablature; piano, clarinet, drums return None.
        let described: Vec<_> = snap.describe_notes().collect();
        assert_eq!(described.len(), 11);
        let tab_count = described.iter().filter(|d| d.tablature().is_some()).count();
        assert_eq!(tab_count, 5); // 4 guitar notes + 1 bass note

        // Clarinet concert key = G major (+1), written key = A major (+3).
        assert_eq!(
            snap.concert_key_at(cl_staves[0], measure_id(1)),
            Some(KeySignature::new(1).unwrap())
        );
        // Playback: 11 notes - 1 tied continuation (clarinet bar 1 beat 1) + 1 clip = 11 playback entries!
        assert_eq!(snap.playback_entries(), Some(11));
        let playback = snap.playback(rate).unwrap();
        assert_eq!(playback.events().len(), 11);
        assert!(playback.unplaced().is_empty());
        let CommandResult::NoteInserted { note: cl_tied, .. } = authored[11] else {
            panic!("expected clarinet tied note");
        };
        assert!(!playback.events().iter().any(|ev| matches!(
            ev,
            PlaybackEvent::Attack { note, .. } if *note == cl_tied
        )));

        // Written marks and the linear map are separate. With the pickup, bar 5
        // starts at quarter 17 and bar 6 at quarter 21. Playback follows the
        // linear map, still a steady 120: bar 6 at 10.5 s, frame 504,000. The
        // written marks, compiled onto the form, change to 96 at quarter 17:
        // 8.5 s, then 4 quarters of 0.625 s, so bar 6 at 11 s, frame 528,000.
        let start_of = |bar: u128| {
            snap.timeline()
                .start_of(Occurrence::new(measure_id(bar), 1).unwrap())
                .unwrap()
        };
        assert_eq!(start_of(5), PerformancePosition::new(int(17)));
        assert_eq!(start_of(6), PerformancePosition::new(int(21)));
        let linear = snap.timeline().tempo();
        let written = snap.timeline().compile_written_tempos().unwrap();
        let frame = |map: &librecompose_project_core::TempoMap, bar: u128| {
            map.frame(start_of(bar), rate).unwrap().get()
        };
        assert_eq!(frame(linear, 5), 408_000);
        assert_eq!(frame(&written, 5), 408_000);
        assert_eq!(frame(linear, 6), 504_000);
        assert_eq!(frame(&written, 6), 528_000);

        // Remap kick MIDI from 36 -> 35 through a proposal, keeping sound_id(1)!
        let remap_p = propose_now(
            &mut service,
            3,
            [Command::RemapPercussion {
                part: drums_p,
                sound: sound_id(1),
                midi: Some(35),
            }],
        );
        approve_now(&mut service, 4, remap_p).unwrap();
        let CommandResult::NoteInserted {
            note: kick_note, ..
        } = authored[20]
        else {
            panic!("expected kick note");
        };
        let kick_desc = service.snapshot().describe_note(kick_note).unwrap();
        assert_eq!(kick_desc.percussion(), Some((sound_id(1), "Kick")));
        assert_eq!(kick_desc.midi(), Some(35));

        // Undo and Redo the final percussion remap.
        let latest = service.snapshot().clone();
        accept(&mut service, 5, Action::Undo);
        assert_eq!(
            service.snapshot().describe_note(kick_note).unwrap().midi(),
            Some(36)
        );
        accept(&mut service, 6, Action::Redo);
        assert_eq!(service.snapshot(), &latest);
    }

    #[test]
    fn c6_guards_partial_rollback_retry_targeted_undo_audition_and_copy_duplication() {
        let start = trio_project();

        // 1. C6 raw-ID guard: probe the IDs that AddPart & InsertMeasure would issue
        //    on a control service, then verify a batch cannot reference them by raw ID.
        let mut control = CommandService::open(start.clone(), session());
        let Outcome::Edited {
            results: probe_res, ..
        } = accept(
            &mut control,
            1,
            edit([
                Command::AddPart {
                    instrument: InstrumentAssignment::piano(),
                    staves: 1,
                    voices_per_staff: 1,
                },
                Command::InsertMeasure {
                    before: None,
                    length: quarters(4, 1),
                    time_signature: None,
                    kind: MeasureKind::Regular,
                    form: MeasureFormPlacement::GridOnly,
                },
            ]),
        )
        else {
            panic!("expected Edited");
        };
        let CommandResult::PartAdded {
            part: guessed_part,
            staves: guessed_staves,
        } = &probe_res[0]
        else {
            panic!("expected PartAdded");
        };
        let CommandResult::MeasureInserted {
            measure: guessed_measure,
        } = probe_res[1]
        else {
            panic!("expected MeasureInserted");
        };

        let mut service = CommandService::open(start.clone(), session());
        // Guessing newly created PartId in same batch fails C6.
        let err = service
            .submit(req(
                &service,
                1,
                edit([
                    Command::AddPart {
                        instrument: InstrumentAssignment::piano(),
                        staves: 1,
                        voices_per_staff: 1,
                    },
                    Command::DeletePart {
                        part: *guessed_part,
                    },
                ]),
            ))
            .unwrap_err();
        assert_eq!(
            err,
            CommandError::Rejected {
                command: 1,
                reason: Rejection::UnknownPart(*guessed_part),
            }
        );
        assert_eq!(service.snapshot(), &start);

        // Guessing newly created StaffId or MeasureId in same batch fails C6.
        let mut s2 = CommandService::open(start.clone(), session());
        let err = s2
            .submit(req(
                &s2,
                1,
                edit([
                    Command::AddPart {
                        instrument: InstrumentAssignment::piano(),
                        staves: 1,
                        voices_per_staff: 1,
                    },
                    Command::InsertMeasure {
                        before: None,
                        length: quarters(4, 1),
                        time_signature: None,
                        kind: MeasureKind::Regular,
                        form: MeasureFormPlacement::GridOnly,
                    },
                    Command::SetClef {
                        staff: guessed_staves[0],
                        position: MeasurePosition::new(measure_id(1), LocalOffset::ZERO),
                        clef: Clef::Treble,
                    },
                ]),
            ))
            .unwrap_err();
        assert_eq!(
            err,
            CommandError::Rejected {
                command: 2,
                reason: Rejection::UnknownStaff(guessed_staves[0]),
            }
        );

        let mut s3 = CommandService::open(start.clone(), session());
        let err = s3
            .submit(req(
                &s3,
                1,
                edit([
                    Command::AddPart {
                        instrument: InstrumentAssignment::piano(),
                        staves: 1,
                        voices_per_staff: 1,
                    },
                    Command::InsertMeasure {
                        before: None,
                        length: quarters(4, 1),
                        time_signature: None,
                        kind: MeasureKind::Regular,
                        form: MeasureFormPlacement::GridOnly,
                    },
                    Command::InsertRest {
                        voice: slot(1, 1),
                        position: MeasurePosition::new(guessed_measure, LocalOffset::ZERO),
                        value: quarter(),
                    },
                ]),
            ))
            .unwrap_err();
        assert_eq!(
            err,
            CommandError::Rejected {
                command: 2,
                reason: Rejection::UnknownMeasure(guessed_measure),
            }
        );

        // 2. CopyMeasures duplicating [M1, M1] with an intra-bar tie into [M2, M3]
        //    must reconnect ONLY intra-bar ties (never create an invalid cross-bar tie!).
        let mut copy_svc = CommandService::open(start.clone(), session());
        accept(
            &mut copy_svc,
            1,
            edit([
                Command::InsertNote {
                    voice: slot(1, 1),
                    position: at(1, 1, 1),
                    value: quarter(),
                    input: NoteInput::Fret {
                        fingering: fingering(1, 0),
                        key: KeySignature::new(1).unwrap(),
                    },
                },
                Command::AddTie {
                    from: NoteRef::Existing(note_id(1)),
                    to: NoteRef::Inserted(0),
                },
            ]),
        );
        accept(
            &mut copy_svc,
            2,
            edit([Command::CopyMeasures {
                source: vec![measure_id(1), measure_id(1)],
                target_start: measure_id(2),
                scope: CopyScope::Parts(vec![part_id(1)]),
            }]),
        );
        // 1 original intra-bar tie + 2 copied intra-bar ties = 3 ties total.
        assert_eq!(copy_svc.snapshot().score().unwrap().ties().len(), 3);

        // 3. RetunePart adapts fretted grace notes as well as ordinary notes.
        let mut grace_svc = CommandService::open(start.clone(), session());
        let Outcome::Edited { results: gr, .. } = accept(
            &mut grace_svc,
            1,
            edit([Command::InsertGraceNote {
                voice: slot(1, 1),
                position: at(1, 0, 1),
                sequence: 0,
                kind: GraceKind::Acciaccatura,
                value: sixteenth(),
                input: NoteInput::Fret {
                    fingering: fingering(6, 0), // E2 on open string 6
                    key: KeySignature::new(0).unwrap(),
                },
            }]),
        ) else {
            panic!("expected Edited");
        };
        let CommandResult::GraceNoteInserted { note: g_note, .. } = gr[0] else {
            panic!("expected GraceNoteInserted");
        };
        let drop_d = FrettedInstrument::guitar(
            Tuning::new([
                pitch(Step::E, Alteration::Natural, 4),
                pitch(Step::B, Alteration::Natural, 3),
                pitch(Step::G, Alteration::Natural, 3),
                pitch(Step::D, Alteration::Natural, 3),
                pitch(Step::A, Alteration::Natural, 2),
                pitch(Step::D, Alteration::Natural, 2),
            ])
            .unwrap(),
            Fret::new(22),
            Capo::NONE,
        )
        .unwrap();
        accept(
            &mut grace_svc,
            2,
            Action::Edit {
                commands: vec![Command::RetunePart {
                    part: part_id(1),
                    instrument: drop_d,
                    policy: RetunePolicy::PreserveFrets {
                        fallback_key: KeySignature::new(0).unwrap(),
                    },
                }],
                playability: Playability::Require,
            },
        );
        // Grace note on string 6 fret 0 updated cleanly from E2 (40) -> D2 (38)
        // with zero playability diagnostics!
        let grace_desc = grace_svc.snapshot().describe_grace_note(g_note).unwrap();
        assert_eq!(grace_desc.midi(), Some(38));
        assert!(grace_desc.diagnostics.is_empty());
        assert!(
            !grace_svc
                .snapshot()
                .diagnostics()
                .iter()
                .any(|d| d.notes().next().is_some())
        );

        // 4. Proposal parity, exact reserved IDs, retry idempotency, AuditionStale, and UndoTransaction.
        let mut svc = CommandService::open(start, session());
        let p = propose_now(
            &mut svc,
            1,
            [Command::InsertNote {
                voice: slot(2, 1),
                position: at(2, 0, 1),
                value: quarter(),
                input: NoteInput::Pitched {
                    written: pitch(Step::F, Alteration::Natural, 5),
                },
            }],
        );
        let reserved = svc.proposal(p).unwrap().results().to_vec();
        let aud = svc.review(p, Evidence::Audition).unwrap();
        svc.record_sound_change();
        assert_eq!(
            svc.submit(req(
                &svc,
                2,
                Action::Approve {
                    proposal: p,
                    review: aud,
                },
            )),
            Err(CommandError::AuditionStale(aud))
        );
        let score_rev = svc.review(p, Evidence::ScoreOnly).unwrap();
        let approve_req = req(
            &svc,
            3,
            Action::Approve {
                proposal: p,
                review: score_rev,
            },
        );
        let first_receipt = svc.submit(approve_req.clone()).unwrap();
        let retry_receipt = svc.submit(approve_req).unwrap();
        assert_eq!(first_receipt, retry_receipt);
        let Outcome::Edited {
            transaction: tx1,
            results: committed,
            ..
        } = first_receipt.outcome
        else {
            panic!("expected Edited");
        };
        assert_eq!(committed, reserved);

        // Later edit sits on top of tx1 -> UndoTransaction(tx1) refused!
        accept(
            &mut svc,
            4,
            edit([Command::SetDynamic {
                staff: staff_id(2),
                position: at(1, 0, 1),
                voice: None,
                dynamic: Dynamic::F,
            }]),
        );
        assert!(matches!(
            svc.submit(req(&svc, 5, Action::UndoTransaction(tx1))),
            Err(CommandError::NotHistoryHead {
                requested,
                ..
            }) if requested == tx1
        ));
    }
}

mod review_regression_probes {
    use super::*;

    #[test]
    fn add_part_stales_proposals_for_the_new_part_once_it_went_and_came_back() {
        // By hand, the trio gets a bass.
        let mut svc = CommandService::open(trio_project(), session());
        let added = accept(
            &mut svc,
            1,
            edit([Command::AddPart {
                instrument: InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
                staves: 1,
                voices_per_staff: 1,
            }]),
        );
        let Outcome::Edited { results, .. } = added else {
            panic!("expected Edited");
        };
        let CommandResult::PartAdded { part, ref staves } = results[0] else {
            panic!("expected PartAdded");
        };
        // A note for the bass is proposed while the part is there.
        let proposal = propose_now(
            &mut svc,
            2,
            [Command::InsertNote {
                voice: VoiceSlot::new(staves[0], VoiceNumber::new(1).unwrap()),
                position: at(1, 0, 1),
                value: quarter(),
                input: NoteInput::Fret {
                    fingering: fingering(3, 3),
                    key: KeySignature::new(0).unwrap(),
                },
            }],
        );
        assert_eq!(svc.changed(proposal), Ok(Vec::new()));

        // Undo takes the part away. Redo brings back an equal part, and the
        // version of its facts does not return with it: the proposal was made
        // for a part that has gone since.
        let stale = Ok(vec![Dependency::Instrument(part)]);
        accept(&mut svc, 3, Action::Undo);
        assert_eq!(svc.changed(proposal), stale);
        accept(&mut svc, 4, Action::Redo);
        assert_eq!(svc.changed(proposal), stale);
        assert_eq!(
            approve_now(&mut svc, 5, proposal),
            Err(CommandError::StaleProposal {
                proposal,
                changed: vec![Dependency::Instrument(part)],
            })
        );
    }

    #[test]
    fn add_voice_add_staff_and_delete_staff_stale_part_proposals_even_after_undo() {
        // Two-part project: Guitar (part 1, staff 1, voice 1) and Piano (part 2, staff 2, voice 1).
        let timeline = Timeline::new([Measure::new(measure_id(1), quarters(4, 1))]).unwrap();
        let guitar = Part::new(
            part_id(1),
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            [Staff::new(
                staff_id(1),
                [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
            )
            .unwrap()],
        )
        .unwrap();
        let piano = Part::new(
            part_id(2),
            InstrumentAssignment::piano(),
            [Staff::new(
                staff_id(2),
                [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
            )
            .unwrap()],
        )
        .unwrap();
        let base = Project::new(
            project_id(),
            timeline,
            Some(Score::new([guitar, piano]).unwrap()),
        )
        .unwrap();

        // Variant 4a: AddVoice + conflicting note on string 1 stales open Guitar InsertNote
        // proposal (preventing approval of an unreviewed StringConflict) while keeping a
        // disjoint Piano proposal fresh.
        let mut svc = CommandService::open(base.clone(), session());
        let p_guitar = propose_now(
            &mut svc,
            1,
            [Command::InsertNote {
                voice: slot(1, 1),
                position: at(1, 0, 1),
                value: quarter(),
                input: NoteInput::Fret {
                    fingering: fingering(1, 0),
                    key: KeySignature::new(0).unwrap(),
                },
            }],
        );
        let p_piano = propose_now(
            &mut svc,
            2,
            [Command::InsertNote {
                voice: slot(2, 1),
                position: at(1, 0, 1),
                value: quarter(),
                input: NoteInput::Pitched {
                    written: pitch(Step::C, Alteration::Natural, 4),
                },
            }],
        );

        accept(
            &mut svc,
            3,
            edit([
                Command::AddVoice {
                    staff: staff_id(1),
                    voice: VoiceNumber::new(2).unwrap(),
                },
                Command::InsertNote {
                    voice: slot(1, 2),
                    position: at(1, 0, 1),
                    value: quarter(),
                    input: NoteInput::Fret {
                        fingering: fingering(1, 1),
                        key: KeySignature::new(0).unwrap(),
                    },
                },
            ]),
        );

        assert_eq!(
            svc.changed(p_guitar),
            Ok(vec![Dependency::Instrument(part_id(1))])
        );
        assert_eq!(
            svc.review(p_guitar, Evidence::ScoreOnly),
            Err(CommandError::StaleProposal {
                proposal: p_guitar,
                changed: vec![Dependency::Instrument(part_id(1))],
            })
        );
        // Undo does NOT revive p_guitar.
        accept(&mut svc, 4, Action::Undo);
        assert_eq!(
            svc.changed(p_guitar),
            Ok(vec![Dependency::Instrument(part_id(1))])
        );

        // Disjoint Piano proposal stays fresh and approves cleanly!
        assert_eq!(svc.changed(p_piano), Ok(vec![]));
        let rev_piano = svc.review(p_piano, Evidence::ScoreOnly).unwrap();
        accept(
            &mut svc,
            5,
            Action::Approve {
                proposal: p_piano,
                review: rev_piano,
            },
        );

        // Variant 4b: DeleteStaff on an empty, unmarked staff stales BOTH open InsertNote
        // and open SetClef proposals, and keeps them stale after Undo.
        let mut svc2 = CommandService::open(base.clone(), session());
        let p_note = propose_now(
            &mut svc2,
            1,
            [Command::InsertNote {
                voice: slot(1, 1),
                position: at(1, 0, 1),
                value: quarter(),
                input: NoteInput::Fret {
                    fingering: fingering(1, 0),
                    key: KeySignature::new(0).unwrap(),
                },
            }],
        );
        let p_clef = propose_now(
            &mut svc2,
            2,
            [Command::SetClef {
                staff: staff_id(1),
                position: at(1, 0, 1),
                clef: Clef::Treble,
            }],
        );
        accept(
            &mut svc2,
            3,
            edit([Command::DeleteStaff { staff: staff_id(1) }]),
        );
        for p in [p_note, p_clef] {
            assert_eq!(
                svc2.changed(p),
                Ok(vec![Dependency::Instrument(part_id(1))])
            );
            assert_eq!(
                svc2.review(p, Evidence::ScoreOnly),
                Err(CommandError::StaleProposal {
                    proposal: p,
                    changed: vec![Dependency::Instrument(part_id(1))],
                })
            );
        }
        accept(&mut svc2, 4, Action::Undo);
        for p in [p_note, p_clef] {
            assert_eq!(
                svc2.changed(p),
                Ok(vec![Dependency::Instrument(part_id(1))])
            );
        }

        // AddStaff on part 1 also stales open proposals on part 1 while keeping part 2 fresh.
        let mut svc3 = CommandService::open(base, session());
        let p_g = propose_now(
            &mut svc3,
            1,
            [Command::SetClef {
                staff: staff_id(1),
                position: at(1, 0, 1),
                clef: Clef::Treble,
            }],
        );
        let p_p = propose_now(
            &mut svc3,
            2,
            [Command::SetClef {
                staff: staff_id(2),
                position: at(1, 0, 1),
                clef: Clef::Bass,
            }],
        );
        accept(
            &mut svc3,
            3,
            edit([Command::AddStaff {
                part: part_id(1),
                voices: 1,
            }]),
        );
        assert_eq!(
            svc3.changed(p_g),
            Ok(vec![Dependency::Instrument(part_id(1))])
        );
        assert_eq!(svc3.changed(p_p), Ok(vec![]));
    }

    #[test]
    fn set_measure_length_emits_form_change_stales_placement_proposals_and_requires_form_grant() {
        let rate = SampleRate::new(48_000).unwrap();
        let src = Source::new(SourceId::new(1).unwrap(), rate, 96_000).unwrap();
        let media = Media::new([src], [Track::new(TrackId::new(1).unwrap(), []).unwrap()]).unwrap();
        // M1, M2 played in form; M3 exists only on the grid (unplayed).
        let timeline = Timeline::new([
            Measure::new(measure_id(1), quarters(4, 1)),
            Measure::new(measure_id(2), quarters(4, 1)),
            Measure::new(measure_id(3), quarters(4, 1)),
        ])
        .unwrap()
        .with_form([measure_id(1), measure_id(2)])
        .unwrap();
        let project = Project::with_media(project_id(), timeline, None, media).unwrap();
        let mut svc = CommandService::open(project, session());

        let p_clip = propose_now(
            &mut svc,
            1,
            [Command::AddClip {
                track: TrackId::new(1).unwrap(),
                source: SourceId::new(1).unwrap(),
                range: SourceRange::new(SourceFrame::new(0), SourceFrame::new(48_000)).unwrap(),
                anchor: Anchor::Beat(PerformancePosition::new(Rational::new(4, 1).unwrap())),
                link: Some(Occurrence::new(measure_id(2), 1).unwrap()),
            }],
        );
        let p_tempo = propose_now(
            &mut svc,
            2,
            [Command::SetTempo {
                at: PerformancePosition::new(Rational::new(4, 1).unwrap()),
                mark: TempoMark::quarter(Rational::new(96, 1).unwrap()).unwrap(),
            }],
        );

        // Delegate with ONLY Target::Grid cannot resize played M1 (moves Form occurrences),
        // but CAN resize unplayed M3!
        let grid_only = svc.grant(vec![Target::Grid]).unwrap();
        let rev = svc.revision();
        let err = svc
            .delegate(grid_only)
            .submit(Request {
                project: project_id(),
                session: session(),
                expected: rev,
                operation: op(3),
                action: Action::Propose {
                    commands: vec![Command::SetMeasureLength {
                        measure: measure_id(1),
                        length: quarters(2, 1),
                        time_signature: None,
                        kind: MeasureKind::Regular,
                    }],
                    playability: Playability::Report,
                },
            })
            .unwrap_err();
        assert_eq!(
            err,
            CommandError::OutOfScope {
                grant: grid_only,
                dependency: Dependency::Form,
            }
        );
        svc.delegate(grid_only)
            .submit(Request {
                project: project_id(),
                session: session(),
                expected: rev,
                operation: op(4),
                action: Action::Propose {
                    commands: vec![Command::SetMeasureLength {
                        measure: measure_id(3),
                        length: quarters(2, 1),
                        time_signature: None,
                        kind: MeasureKind::Regular,
                    }],
                    playability: Playability::Report,
                },
            })
            .unwrap();

        // Resizing played M1 emits PlacementChange::Form and stales both p_clip and p_tempo.
        let outcome = accept(
            &mut svc,
            5,
            edit([Command::SetMeasureLength {
                measure: measure_id(1),
                length: quarters(2, 1),
                time_signature: None,
                kind: MeasureKind::Regular,
            }]),
        );
        let Outcome::Edited { placement, .. } = outcome else {
            panic!("expected Edited");
        };
        assert_eq!(placement, vec![PlacementChange::Form]);
        assert_eq!(svc.changed(p_clip), Ok(vec![Dependency::Form]));
        assert_eq!(svc.changed(p_tempo), Ok(vec![Dependency::Form]));
        // Both stay stale after Undo.
        accept(&mut svc, 6, Action::Undo);
        assert_eq!(svc.changed(p_clip), Ok(vec![Dependency::Form]));
        assert_eq!(svc.changed(p_tempo), Ok(vec![Dependency::Form]));
    }

    #[test]
    fn add_clip_cannot_address_newly_inserted_measure_by_guessed_raw_id() {
        let rate = SampleRate::new(48_000).unwrap();
        let src = Source::new(SourceId::new(100).unwrap(), rate, 96_000).unwrap();
        let media =
            Media::new([src], [Track::new(TrackId::new(101).unwrap(), []).unwrap()]).unwrap();
        let timeline =
            Timeline::new([Measure::new(MeasureId::new(1).unwrap(), quarters(4, 1))]).unwrap();
        let project =
            Project::with_media(ProjectId::new(50).unwrap(), timeline, None, media).unwrap();
        let mut svc = CommandService::open(project.clone(), session());

        let insert = Command::InsertMeasure {
            before: None,
            length: quarters(4, 1),
            time_signature: None,
            kind: MeasureKind::Regular,
            form: MeasureFormPlacement::InForm,
        };
        let mut control = CommandService::open(project.clone(), session());
        let Outcome::Edited { results, .. } = accept(&mut control, 1, edit([insert.clone()]))
        else {
            panic!("expected the control to insert the measure");
        };
        let CommandResult::MeasureInserted { measure } = results[0] else {
            panic!("expected an issued measure identity");
        };
        let guessed = Occurrence::new(measure, 1).unwrap();
        let clip = Command::AddClip {
            track: TrackId::new(101).unwrap(),
            source: SourceId::new(100).unwrap(),
            range: SourceRange::new(SourceFrame::new(0), SourceFrame::new(48_000)).unwrap(),
            anchor: Anchor::Beat(PerformancePosition::ORIGIN),
            link: Some(guessed),
        };
        let Outcome::Edited { results, .. } = accept(&mut control, 2, edit([clip.clone()])) else {
            panic!("the same link is legal once the measure was published");
        };
        assert!(matches!(results[0], CommandResult::ClipAdded { .. }));
        let err = svc.submit(req(&svc, 1, edit([insert, clip]))).unwrap_err();
        assert_eq!(
            err,
            CommandError::Rejected {
                command: 1,
                reason: Rejection::MissingOccurrence(guessed),
            }
        );
        assert_eq!(svc.revision(), librecompose_project_core::Revision::INITIAL);
        assert_eq!(svc.undo_stack().count(), 0);
        assert_eq!(svc.redo_stack().count(), 0);
        assert_eq!(svc.snapshot(), &project);
    }

    #[test]
    fn copy_measures_drops_cross_bar_tie_when_target_first_measure_is_longer() {
        // M1 (2/4) half note n1 at [0,2) tied across barline to M2 (4/4) quarter n2 at [0,1).
        // Copying [M1, M2] into [M3 (4/4), M4 (4/4)] fits cleanly and must drop the tie
        // because new_n1 ends at beat 2 of 4-beat M3 (not at the barline).
        let timeline = Timeline::new([
            Measure::new(measure_id(1), quarters(2, 1)),
            Measure::new(measure_id(2), quarters(4, 1)),
            Measure::new(measure_id(3), quarters(4, 1)),
            Measure::new(measure_id(4), quarters(4, 1)),
        ])
        .unwrap();
        let n1 = Note::pitched(note_id(1), pitch(Step::C, Alteration::Natural, 4));
        let n2 = Note::pitched(note_id(2), pitch(Step::C, Alteration::Natural, 4));
        let e1 = Event::new(event_id(1), at(1, 0, 1), half(), n1).unwrap();
        let e2 = Event::new(event_id(2), at(2, 0, 1), quarter(), n2).unwrap();
        let piano = Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [Staff::new(
                staff_id(1),
                [Voice::new(VoiceNumber::new(1).unwrap(), [e1, e2]).unwrap()],
            )
            .unwrap()],
        )
        .unwrap();
        let score = Score::new([piano])
            .unwrap()
            .with_ties([Tie::new(note_id(1), note_id(2))])
            .unwrap();
        let project = Project::new(project_id(), timeline, Some(score)).unwrap();

        let mut svc = CommandService::open(project, session());
        let outcome = accept(
            &mut svc,
            1,
            edit([Command::CopyMeasures {
                source: vec![measure_id(1), measure_id(2)],
                target_start: measure_id(3),
                scope: CopyScope::AllParts,
            }]),
        );
        let Outcome::Edited { results, .. } = outcome else {
            panic!("expected Edited");
        };
        let [CommandResult::MeasuresCopied { notes, .. }] = results.as_slice() else {
            panic!("expected MeasuresCopied");
        };
        assert_eq!(notes.len(), 2);
        // Only the original M1->M2 tie remains; the copied M3->M4 tie was dropped cleanly.
        assert_eq!(
            svc.snapshot().score().unwrap().ties(),
            [Tie::new(note_id(1), note_id(2))]
        );
    }

    #[test]
    fn delete_part_region_and_writes_are_deterministic_in_score_order() {
        let timeline = Timeline::new([Measure::new(measure_id(1), quarters(4, 1))]).unwrap();
        let s1 = Staff::new(
            staff_id(1),
            [Voice::new(
                VoiceNumber::new(1).unwrap(),
                [Event::new(
                    event_id(1),
                    at(1, 0, 1),
                    quarter(),
                    Note::pitched(note_id(1), pitch(Step::C, Alteration::Natural, 5)),
                )
                .unwrap()],
            )
            .unwrap()],
        )
        .unwrap()
        .with_clefs([ClefChange::new(at(1, 0, 1), Clef::Treble)])
        .unwrap();
        let s2 = Staff::new(
            staff_id(2),
            [Voice::new(
                VoiceNumber::new(1).unwrap(),
                [Event::new(
                    event_id(2),
                    at(1, 0, 1),
                    quarter(),
                    Note::pitched(note_id(2), pitch(Step::C, Alteration::Natural, 3)),
                )
                .unwrap()],
            )
            .unwrap()],
        )
        .unwrap()
        .with_clefs([ClefChange::new(at(1, 0, 1), Clef::Bass)])
        .unwrap();
        let piano = Part::new(part_id(1), InstrumentAssignment::piano(), [s1, s2]).unwrap();
        let project =
            Project::new(project_id(), timeline, Some(Score::new([piano]).unwrap())).unwrap();

        for _ in 0..20 {
            let mut svc = CommandService::open(project.clone(), session());
            let p = propose_now(&mut svc, 1, [Command::DeletePart { part: part_id(1) }]);
            let built = svc.proposal(p).unwrap();
            let region_staves: Vec<StaffId> = built
                .region()
                .iter()
                .map(|span| span.voice.staff())
                .collect();
            assert_eq!(region_staves, vec![staff_id(1), staff_id(2)]);
            assert_eq!(
                built.writes(),
                [
                    Dependency::Cell {
                        voice: slot(1, 1),
                        measure: measure_id(1),
                    },
                    Dependency::Cell {
                        voice: slot(2, 1),
                        measure: measure_id(1),
                    },
                    Dependency::StaffMarkings(staff_id(1)),
                    Dependency::StaffMarkings(staff_id(2)),
                    Dependency::Instrument(part_id(1)),
                    Dependency::ScoreStructure,
                ]
            );
        }
    }

    #[test]
    fn unplayable_error_locates_grace_notes_on_insert_and_retune() {
        // 1. InsertGraceNote with an unmapped percussion sound under Playability::Require.
        let unmapped = PercussionSoundId::new(50).unwrap();
        let kit =
            PercussionKit::new([PercussionSound::new(unmapped, "Cowbell", None).unwrap()]).unwrap();
        let drums = Part::new(
            part_id(1),
            InstrumentAssignment::percussion_kit(kit),
            [Staff::new(
                staff_id(1),
                [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
            )
            .unwrap()],
        )
        .unwrap();
        let timeline = Timeline::new([Measure::new(measure_id(1), quarters(4, 1))]).unwrap();
        let drum_project = Project::new(
            project_id(),
            timeline.clone(),
            Some(Score::new([drums]).unwrap()),
        )
        .unwrap();
        let mut svc = CommandService::open(drum_project.clone(), session());
        let err = svc
            .submit(req(
                &svc,
                1,
                Action::Edit {
                    commands: vec![Command::InsertGraceNote {
                        voice: slot(1, 1),
                        position: at(1, 0, 1),
                        sequence: 0,
                        kind: GraceKind::Acciaccatura,
                        value: WrittenValue::new(NoteValue::Eighth, 0).unwrap(),
                        input: NoteInput::Percussion { sound: unmapped },
                    }],
                    playability: Playability::Require,
                },
            ))
            .unwrap_err();
        let CommandError::Unplayable {
            diagnostics,
            notes,
            grace_notes,
        } = err
        else {
            panic!("expected Unplayable, got {err:?}");
        };
        assert!(notes.is_empty());
        assert_eq!(grace_notes.len(), 1);
        assert!(grace_notes[0].created);
        assert_eq!(grace_notes[0].commands, [0]);
        assert_eq!(grace_notes[0].source.voice, slot(1, 1));
        assert_eq!(grace_notes[0].source.position, at(1, 0, 1));
        assert_eq!(
            diagnostics,
            [Diagnostic::UnmappedPercussionSound {
                note: grace_notes[0].source.note,
                sound: unmapped,
            }]
        );
        assert_eq!(svc.snapshot(), &drum_project);

        // 2. RetunePart pushing an existing fretted grace note past highest_fret under Require.
        let guitar = Part::new(
            part_id(2),
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            [Staff::new(
                staff_id(2),
                [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
            )
            .unwrap()],
        )
        .unwrap();
        let g_proj =
            Project::new(project_id(), timeline, Some(Score::new([guitar]).unwrap())).unwrap();
        let mut gsvc = CommandService::open(g_proj, session());
        let inserted = accept(
            &mut gsvc,
            1,
            edit([Command::InsertGraceNote {
                voice: slot(2, 1),
                position: at(1, 0, 1),
                sequence: 0,
                kind: GraceKind::Appoggiatura,
                value: WrittenValue::new(NoteValue::Eighth, 0).unwrap(),
                input: NoteInput::Fret {
                    fingering: fingering(1, 21),
                    key: KeySignature::new(0).unwrap(),
                },
            }]),
        );
        let Outcome::Edited { results, .. } = inserted else {
            panic!("expected Edited");
        };
        let [
            CommandResult::GraceNoteInserted {
                grace: g_ev,
                note: g_note,
            },
        ] = results.as_slice()
        else {
            panic!("expected GraceNoteInserted");
        };

        let capo_three = FrettedInstrument::standard_guitar(Capo::at_fret(3)).unwrap();
        let err = gsvc
            .submit(req(
                &gsvc,
                2,
                Action::Edit {
                    commands: vec![Command::RetunePart {
                        part: part_id(2),
                        instrument: capo_three,
                        policy: RetunePolicy::PreserveFrets {
                            fallback_key: KeySignature::new(0).unwrap(),
                        },
                    }],
                    playability: Playability::Require,
                },
            ))
            .unwrap_err();
        let CommandError::Unplayable {
            diagnostics,
            notes,
            grace_notes,
        } = err
        else {
            panic!("expected Unplayable, got {err:?}");
        };
        assert!(notes.is_empty());
        assert_eq!(diagnostics, [Diagnostic::FretOutOfRange { note: *g_note }]);
        assert_eq!(grace_notes.len(), 1);
        assert!(!grace_notes[0].created);
        assert_eq!(grace_notes[0].commands, [0]);
        assert_eq!(grace_notes[0].source.note, *g_note);
        assert_eq!(grace_notes[0].source.grace_event, *g_ev);
    }

    #[test]
    fn unmetered_pickup_commands_report_pickup_requires_time_signature() {
        let timeline = Timeline::new([Measure::new(measure_id(1), quarters(4, 1))]).unwrap();
        let project = Project::new(project_id(), timeline, None).unwrap();
        let mut svc = CommandService::open(project.clone(), session());

        assert_eq!(
            svc.submit(req(
                &svc,
                1,
                edit([Command::InsertMeasure {
                    before: None,
                    length: quarters(1, 1),
                    time_signature: None,
                    kind: MeasureKind::Pickup,
                    form: MeasureFormPlacement::InForm,
                }]),
            )),
            Err(CommandError::Rejected {
                command: 0,
                reason: Rejection::Value(ValueError::PickupRequiresTimeSignature),
            })
        );
        assert_eq!(
            svc.submit(req(
                &svc,
                2,
                edit([Command::SetMeasureLength {
                    measure: measure_id(1),
                    length: quarters(1, 1),
                    time_signature: None,
                    kind: MeasureKind::Pickup,
                }]),
            )),
            Err(CommandError::Rejected {
                command: 0,
                reason: Rejection::Value(ValueError::PickupRequiresTimeSignature),
            })
        );
        assert_eq!(svc.snapshot(), &project);
    }

    #[test]
    fn removing_and_readding_a_tie_is_unchanged_for_both_edit_and_proposal() {
        // Two ties [T1, T2]: removing T1 and re-adding T1 leaves the tie set identical,
        // so both manual Action::Edit and Action::Propose+Approve report Outcome::Unchanged
        // without advancing the revision.
        let timeline = Timeline::new([Measure::new(measure_id(1), quarters(4, 1))]).unwrap();
        let events = [
            Event::new(
                event_id(1),
                at(1, 0, 1),
                quarter(),
                Note::pitched(note_id(1), pitch(Step::C, Alteration::Natural, 4)),
            )
            .unwrap(),
            Event::new(
                event_id(2),
                at(1, 1, 1),
                quarter(),
                Note::pitched(note_id(2), pitch(Step::C, Alteration::Natural, 4)),
            )
            .unwrap(),
            Event::new(
                event_id(3),
                at(1, 2, 1),
                quarter(),
                Note::pitched(note_id(3), pitch(Step::C, Alteration::Natural, 4)),
            )
            .unwrap(),
        ];
        let piano = Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [Staff::new(
                staff_id(1),
                [Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap()],
            )
            .unwrap()],
        )
        .unwrap();
        let score = Score::new([piano])
            .unwrap()
            .with_ties([
                Tie::new(note_id(1), note_id(2)),
                Tie::new(note_id(2), note_id(3)),
            ])
            .unwrap();
        let project = Project::new(project_id(), timeline, Some(score)).unwrap();

        let commands = [
            Command::RemoveTie {
                from: note_id(1),
                to: note_id(2),
            },
            Command::AddTie {
                from: NoteRef::Existing(note_id(1)),
                to: NoteRef::Existing(note_id(2)),
            },
        ];

        let mut manual = CommandService::open(project.clone(), session());
        assert_eq!(
            accept(&mut manual, 1, edit(commands.clone())),
            Outcome::Unchanged
        );
        assert_eq!(manual.snapshot(), &project);

        let mut via_proposal = CommandService::open(project.clone(), session());
        let p = propose_now(&mut via_proposal, 1, commands);
        assert_eq!(approve_now(&mut via_proposal, 2, p), Ok(Outcome::Unchanged));
        assert_eq!(via_proposal.snapshot(), &project);
    }
}
