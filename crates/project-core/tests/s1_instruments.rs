//! S1 Increment 1: multi-instrument score data, linked projections, spelled
//! pitches, transposition, named percussion sounds, bounded score builders and
//! explicit retuning (R13).
//!
//! Every expected musical value is a literal worked out independently of
//! production projection code.

use librecompose_project_core::{
    Action, Alteration, Capo, Command, CommandError, CommandResult, CommandService,
    DescribedContent, Diagnostic, EditError, Event, EventId, Fingering, Fret, FrettedInstrument,
    GraceEvent, GraceEventId, GraceKind, InstrumentAssignment, KeyChange, KeySignature,
    LocalOffset, Measure, MeasureId, MeasurePosition, NotationPitch, Note, NoteId, NoteInput,
    NoteValue, OperationId, OrdinaryLength, Outcome, Part, PartId, PercussionKit, PercussionSound,
    PercussionSoundId, Playability, Project, ProjectId, Rational, Rejection, Request,
    RetuneAmbiguity, RetuneChoice, RetunePolicy, Revision, Score, SessionId, SpelledPitch, Staff,
    StaffId, Step, StringNumber, StructureError, Timeline, Transposition, Tuning, ValueError,
    Voice, VoiceNumber, VoiceSlot, WrittenPitchEdit, WrittenValue,
};

const PROJECT: u128 = 0x7101;
const SESSION: u128 = 0x6701;

fn bar(n: u128) -> MeasureId {
    MeasureId::new(0x1700 + n).unwrap()
}

fn part_id(n: u128) -> PartId {
    PartId::new(0x2700 + n).unwrap()
}

fn staff_id(n: u128) -> StaffId {
    StaffId::new(0x3700 + n).unwrap()
}

fn event_id(n: u128) -> EventId {
    EventId::new(0x4700 + n).unwrap()
}

fn note_id(n: u128) -> NoteId {
    NoteId::new(0x5700 + n).unwrap()
}

fn sound_id(n: u128) -> PercussionSoundId {
    PercussionSoundId::new(0x9700 + n).unwrap()
}

fn slot(staff: u128, voice: u8) -> VoiceSlot {
    VoiceSlot::new(staff_id(staff), VoiceNumber::new(voice).unwrap())
}

fn r(num: i64, den: u64) -> Rational {
    Rational::new(num, den).unwrap()
}

fn four_quarters() -> OrdinaryLength {
    OrdinaryLength::new(r(4, 1)).unwrap()
}

fn quarter() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

fn at(measure: u128, num: i64, den: u64) -> MeasurePosition {
    MeasurePosition::new(bar(measure), LocalOffset::new(r(num, den)).unwrap())
}

fn pitch(step: Step, alteration: Alteration, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, alteration, octave).unwrap()
}

fn fingering(string: u8, fret: u8) -> Fingering {
    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret))
}

fn eight_bar_timeline() -> Timeline {
    Timeline::new((1..=8).map(|n| Measure::new(bar(n), four_quarters()))).unwrap()
}

fn request(service: &CommandService, operation: u128, action: Action) -> Request {
    Request {
        project: service.snapshot().id(),
        session: service.session(),
        expected: service.revision(),
        operation: OperationId::new(operation).unwrap(),
        action,
    }
}

fn standard_drum_kit() -> PercussionKit {
    PercussionKit::new([
        PercussionSound::new(sound_id(1), "kick", Some(36)).unwrap(),
        PercussionSound::new(sound_id(2), "snare", Some(38)).unwrap(),
        PercussionSound::new(sound_id(3), "closed-hat", Some(42)).unwrap(),
    ])
    .unwrap()
}

mod piano_and_multi_staff {
    use super::*;

    #[test]
    fn piano_two_staves_share_one_instrument_with_independent_voices_and_no_tab() {
        // Bar 2: C4 (60) and E4 (64) simultaneously on upper staff above C3 (48) on lower staff.
        // Upper staff also has an independent voice 2 holding G4 (67) at beat 2.
        let c4 = Note::pitched(note_id(1), pitch(Step::C, Alteration::Natural, 4));
        let e4 = Note::pitched(note_id(2), pitch(Step::E, Alteration::Natural, 4));
        let g4 = Note::pitched(note_id(3), pitch(Step::G, Alteration::Natural, 4));
        let c3 = Note::pitched(note_id(4), pitch(Step::C, Alteration::Natural, 3));

        let upper_v1 = Voice::new(
            VoiceNumber::new(1).unwrap(),
            [Event::chord(event_id(1), at(2, 0, 1), quarter(), [c4, e4]).unwrap()],
        )
        .unwrap();
        let upper_v2 = Voice::new(
            VoiceNumber::new(2).unwrap(),
            [Event::new(event_id(2), at(2, 1, 1), quarter(), g4).unwrap()],
        )
        .unwrap();
        let lower_v1 = Voice::new(
            VoiceNumber::new(1).unwrap(),
            [Event::new(event_id(3), at(2, 0, 1), quarter(), c3).unwrap()],
        )
        .unwrap();

        let piano = Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [
                Staff::new(staff_id(1), [upper_v1, upper_v2]).unwrap(),
                Staff::new(staff_id(2), [lower_v1]).unwrap(),
            ],
        )
        .unwrap();
        let project = Project::new(
            ProjectId::new(PROJECT).unwrap(),
            eight_bar_timeline(),
            Some(Score::new([piano]).unwrap()),
        )
        .unwrap();

        assert!(project.diagnostics().is_empty());
        assert_eq!(project.score().unwrap().parts().len(), 1);
        assert_eq!(project.score().unwrap().parts()[0].staves().len(), 2);

        let desc_c4 = project.describe_note(note_id(1)).unwrap();
        let desc_e4 = project.describe_note(note_id(2)).unwrap();
        let desc_g4 = project.describe_note(note_id(3)).unwrap();
        let desc_c3 = project.describe_note(note_id(4)).unwrap();

        assert_eq!(desc_c4.midi(), Some(60));
        assert_eq!(desc_e4.midi(), Some(64));
        assert_eq!(desc_g4.midi(), Some(67));
        assert_eq!(desc_c3.midi(), Some(48));

        // Concert pitch: written == sounding, and NO tablature or fingering is invented.
        assert_eq!(
            desc_c4.written(),
            Some(pitch(Step::C, Alteration::Natural, 4))
        );
        assert_eq!(
            desc_e4.written(),
            Some(pitch(Step::E, Alteration::Natural, 4))
        );
        assert_eq!(
            desc_c3.written(),
            Some(pitch(Step::C, Alteration::Natural, 3))
        );
        assert_eq!(desc_c4.fingering(), None);
        assert_eq!(desc_c4.capo(), None);
        assert_eq!(desc_c4.tablature(), None);
        assert_eq!(desc_c3.tablature(), None);
        assert_eq!(
            desc_c4.notation().pitch,
            NotationPitch::Pitched(pitch(Step::C, Alteration::Natural, 4))
        );
        assert_eq!(desc_c4.attack().midi(), Some(60));

        // Editing upper staff leaves lower staff untouched and Arc-shared.
        let mut service = CommandService::open(project.clone(), SessionId::new(SESSION).unwrap());
        let lower_before = service.snapshot().score().unwrap().parts()[0].staves()[1].voices()[0]
            .events()
            .as_ptr();
        service
            .submit(request(
                &service,
                1,
                Action::Edit {
                    commands: vec![Command::ChangeWrittenPitch {
                        note: note_id(2),
                        written: pitch(Step::E, Alteration::Flat, 4),
                        string: None,
                    }],
                    playability: Playability::Require,
                },
            ))
            .unwrap();
        let after = service.snapshot();
        assert_eq!(after.describe_note(note_id(2)).unwrap().midi(), Some(63));
        assert_eq!(after.describe_note(note_id(1)).unwrap().midi(), Some(60));
        assert_eq!(after.describe_note(note_id(4)).unwrap().midi(), Some(48));
        assert_eq!(
            after.score().unwrap().parts()[0].staves()[1].voices()[0]
                .events()
                .as_ptr(),
            lower_before
        );
    }

    #[test]
    fn piano_rejects_guitar_fret_edits_and_string_arguments() {
        let c4 = Note::pitched(note_id(1), pitch(Step::C, Alteration::Natural, 4));
        let voice = Voice::new(
            VoiceNumber::new(1).unwrap(),
            [Event::new(event_id(1), at(2, 0, 1), quarter(), c4).unwrap()],
        )
        .unwrap();
        let piano = Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [Staff::new(staff_id(1), [voice]).unwrap()],
        )
        .unwrap();
        let project = Project::new(
            ProjectId::new(PROJECT).unwrap(),
            eight_bar_timeline(),
            Some(Score::new([piano]).unwrap()),
        )
        .unwrap();

        assert_eq!(
            project.propose_fret_edit(note_id(1), fingering(1, 0), KeySignature::new(0).unwrap()),
            Err(EditError::WrongInstrumentKind)
        );
        assert_eq!(
            project.propose_written_pitch_on(
                note_id(1),
                pitch(Step::D, Alteration::Natural, 4),
                StringNumber::new(1).unwrap(),
            ),
            Err(EditError::WrongInstrumentKind)
        );
        // Proposing a written pitch without a string succeeds directly.
        let edit = project
            .propose_written_pitch(note_id(1), pitch(Step::D, Alteration::Natural, 4))
            .unwrap();
        let WrittenPitchEdit::Replacement(replacement) = edit else {
            panic!("piano pitch edit must return direct replacement, got {edit:?}");
        };
        assert_eq!(replacement.preview().midi(), Some(62));
        assert_eq!(replacement.preview().tablature(), None);
    }
}

mod guitar_and_bass {
    use super::*;

    #[test]
    fn guitar_g1_and_playable_bass_preserve_tuning_frets_and_linked_views() {
        let g1 = Note::fretted(
            note_id(1),
            pitch(Step::E, Alteration::Natural, 4),
            fingering(1, 0),
        );
        let guitar = Part::new(
            part_id(1),
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            [Staff::new(
                staff_id(1),
                [Voice::new(
                    VoiceNumber::new(1).unwrap(),
                    [Event::new(event_id(1), at(1, 0, 1), quarter(), g1).unwrap()],
                )
                .unwrap()],
            )
            .unwrap()],
        )
        .unwrap();

        // Standard 4-string bass: strings 1..4 = G2(43), D2(38), A1(33), E1(28).
        // G1 (MIDI 31) on string 4 fret 3, E1 (MIDI 28) on string 4 fret 0,
        // C2 (MIDI 36) on string 3 fret 3, D2 (MIDI 38) on string 2 fret 0.
        let bass_inst = InstrumentAssignment::standard_bass(Capo::NONE).unwrap();
        let open_midis: Vec<u8> = bass_inst
            .fretted()
            .unwrap()
            .tuning()
            .open_strings()
            .iter()
            .map(|p| p.midi())
            .collect();
        assert_eq!(open_midis, [43, 38, 33, 28]);

        let bass_g1 = Note::fretted(
            note_id(2),
            pitch(Step::G, Alteration::Natural, 1),
            fingering(4, 3),
        );
        let bass_e1 = Note::fretted(
            note_id(3),
            pitch(Step::E, Alteration::Natural, 1),
            fingering(4, 0),
        );
        let bass_c2 = Note::fretted(
            note_id(4),
            pitch(Step::C, Alteration::Natural, 2),
            fingering(3, 3),
        );
        let bass_d2 = Note::fretted(
            note_id(5),
            pitch(Step::D, Alteration::Natural, 2),
            fingering(2, 0),
        );
        let bass = Part::new(
            part_id(2),
            bass_inst,
            [Staff::new(
                staff_id(2),
                [Voice::new(
                    VoiceNumber::new(1).unwrap(),
                    [
                        Event::new(event_id(2), at(1, 0, 1), quarter(), bass_g1).unwrap(),
                        Event::new(event_id(3), at(2, 0, 1), quarter(), bass_e1).unwrap(),
                        Event::new(event_id(4), at(3, 0, 1), quarter(), bass_c2).unwrap(),
                        Event::new(event_id(5), at(4, 0, 1), quarter(), bass_d2).unwrap(),
                    ],
                )
                .unwrap()],
            )
            .unwrap()],
        )
        .unwrap();

        let project = Project::new(
            ProjectId::new(PROJECT).unwrap(),
            eight_bar_timeline(),
            Some(Score::new([guitar, bass]).unwrap()),
        )
        .unwrap();

        assert!(project.diagnostics().is_empty());

        let g1_desc = project.describe_note(note_id(1)).unwrap();
        assert_eq!(
            g1_desc.sounding(),
            Some(pitch(Step::E, Alteration::Natural, 4))
        );
        assert_eq!(
            g1_desc.written(),
            Some(pitch(Step::E, Alteration::Natural, 5))
        );
        assert_eq!(g1_desc.midi(), Some(64));
        assert_eq!(g1_desc.tablature().unwrap().fingering, fingering(1, 0));

        // Bass sounds an octave below written, matching guitar's OCTAVE_DOWN convention.
        let b_g1 = project.describe_note(note_id(2)).unwrap();
        assert_eq!(b_g1.midi(), Some(31));
        assert_eq!(b_g1.written(), Some(pitch(Step::G, Alteration::Natural, 2)));
        assert_eq!(b_g1.tablature().unwrap().fingering, fingering(4, 3));
        assert_eq!(
            b_g1.notation().source.note,
            b_g1.tablature().unwrap().source.note
        );

        assert_eq!(project.describe_note(note_id(3)).unwrap().midi(), Some(28));
        assert_eq!(project.describe_note(note_id(4)).unwrap().midi(), Some(36));
        assert_eq!(project.describe_note(note_id(5)).unwrap().midi(), Some(38));

        // Guitar fret 2 in G major -> F#4, MIDI 66, written F#5.
        let mut service = CommandService::open(project, SessionId::new(SESSION).unwrap());
        service
            .submit(request(
                &service,
                1,
                Action::Edit {
                    commands: vec![Command::ChangeFret {
                        note: note_id(1),
                        fingering: fingering(1, 2),
                        key: KeySignature::new(1).unwrap(),
                    }],
                    playability: Playability::Require,
                },
            ))
            .unwrap();
        let moved = service.snapshot().describe_note(note_id(1)).unwrap();
        assert_eq!(moved.sounding(), Some(pitch(Step::F, Alteration::Sharp, 4)));
        assert_eq!(moved.written(), Some(pitch(Step::F, Alteration::Sharp, 5)));
        assert_eq!(moved.midi(), Some(66));
        assert_eq!(moved.tablature().unwrap().fingering, fingering(1, 2));
    }
}

mod clarinet_spelling_and_drums {
    use super::*;

    #[test]
    fn b_flat_clarinet_written_c4_sounds_b_flat_3_midi_58_once_and_preserves_spelling() {
        let mut service = CommandService::open(
            Project::new(
                ProjectId::new(PROJECT).unwrap(),
                eight_bar_timeline(),
                Some(
                    Score::new([Part::new(
                        part_id(1),
                        InstrumentAssignment::b_flat_clarinet(),
                        [Staff::new(
                            staff_id(1),
                            [Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap()],
                        )
                        .unwrap()],
                    )
                    .unwrap()])
                    .unwrap(),
                ),
            )
            .unwrap(),
            SessionId::new(SESSION).unwrap(),
        );

        // Enter written C4, written D#4, and written Eb4 on B-flat clarinet.
        // Written C4 -> sounding Bb3 (MIDI 58).
        // Written D#4 -> sounding C#4 (MIDI 61).
        // Written Eb4 -> sounding Db4 (MIDI 61) -- distinct spelling at equal MIDI!
        let receipt = service
            .submit(request(
                &service,
                1,
                Action::Edit {
                    commands: vec![
                        Command::InsertNote {
                            voice: slot(1, 1),
                            position: at(1, 0, 1),
                            value: quarter(),
                            input: NoteInput::Pitched {
                                written: pitch(Step::C, Alteration::Natural, 4),
                            },
                        },
                        Command::InsertNote {
                            voice: slot(1, 1),
                            position: at(1, 1, 1),
                            value: quarter(),
                            input: NoteInput::Pitched {
                                written: pitch(Step::D, Alteration::Sharp, 4),
                            },
                        },
                        Command::InsertNote {
                            voice: slot(1, 1),
                            position: at(1, 2, 1),
                            value: quarter(),
                            input: NoteInput::Pitched {
                                written: pitch(Step::E, Alteration::Flat, 4),
                            },
                        },
                    ],
                    playability: Playability::Require,
                },
            ))
            .unwrap();
        let Outcome::Edited { results, .. } = receipt.outcome else {
            panic!("expected edit");
        };
        let [
            CommandResult::NoteInserted { note: n_c4, .. },
            CommandResult::NoteInserted { note: n_dsharp, .. },
            CommandResult::NoteInserted { note: n_eflat, .. },
        ] = results.as_slice()
        else {
            panic!("unexpected results: {results:?}");
        };

        let snap = service.snapshot();
        let d1 = snap.describe_note(*n_c4).unwrap();
        assert_eq!(d1.written(), Some(pitch(Step::C, Alteration::Natural, 4)));
        assert_eq!(d1.sounding(), Some(pitch(Step::B, Alteration::Flat, 3)));
        assert_eq!(d1.midi(), Some(58));
        assert_eq!(d1.tablature(), None);

        let d2 = snap.describe_note(*n_dsharp).unwrap();
        let d3 = snap.describe_note(*n_eflat).unwrap();
        assert_eq!(d2.sounding(), Some(pitch(Step::C, Alteration::Sharp, 4)));
        assert_eq!(d3.sounding(), Some(pitch(Step::D, Alteration::Flat, 4)));
        assert_eq!(d2.written(), Some(pitch(Step::D, Alteration::Sharp, 4)));
        assert_eq!(d3.written(), Some(pitch(Step::E, Alteration::Flat, 4)));
        assert_eq!(d2.midi(), Some(61));
        assert_eq!(d3.midi(), Some(61));
        assert_ne!(d2.sounding(), d3.sounding());

        // Transposition key conversion: concert G major (+1) -> written A major (+3).
        assert_eq!(
            Transposition::B_FLAT.written_key(KeySignature::new(1).unwrap()),
            Some(KeySignature::new(3).unwrap())
        );
        assert_eq!(
            Transposition::B_FLAT.concert_key(KeySignature::new(3).unwrap()),
            Some(KeySignature::new(1).unwrap())
        );
    }

    #[test]
    fn drum_sound_retains_identity_when_midi_mapping_changes_and_reports_unmapped() {
        let kick = sound_id(1);
        let snare = sound_id(2);
        let drum_note = Note::percussion(note_id(1), kick);
        let rest = Event::rest(event_id(2), at(1, 1, 1), quarter()).unwrap();
        let drums = Part::new(
            part_id(1),
            InstrumentAssignment::percussion(standard_drum_kit()),
            [Staff::new(
                staff_id(1),
                [Voice::new(
                    VoiceNumber::new(1).unwrap(),
                    [
                        Event::new(event_id(1), at(1, 0, 1), quarter(), drum_note).unwrap(),
                        rest,
                    ],
                )
                .unwrap()],
            )
            .unwrap()],
        )
        .unwrap();
        let project = Project::new(
            ProjectId::new(PROJECT).unwrap(),
            eight_bar_timeline(),
            Some(Score::new([drums]).unwrap()),
        )
        .unwrap();

        // Rest produces no note or attack; drum hit has no pitch or tab.
        assert_eq!(project.describe_notes().count(), 1);
        let d = project.describe_note(note_id(1)).unwrap();
        assert_eq!(d.sounding(), None);
        assert_eq!(d.written(), None);
        assert_eq!(d.fingering(), None);
        assert_eq!(d.tablature(), None);
        assert_eq!(d.percussion(), Some((kick, "kick")));
        assert_eq!(d.midi(), Some(36));
        assert_eq!(d.attack().midi(), Some(36));
        assert_eq!(
            d.content,
            DescribedContent::Percussion {
                sound: kick,
                name: "kick".into(),
                midi: Some(36),
            }
        );

        // Remap kick MIDI from 36 to 35: NoteId and PercussionSoundId are unchanged!
        let mut service = CommandService::open(project, SessionId::new(SESSION).unwrap());
        service
            .submit(request(
                &service,
                1,
                Action::Edit {
                    commands: vec![Command::RemapPercussion {
                        part: part_id(1),
                        sound: kick,
                        midi: Some(35),
                    }],
                    playability: Playability::Require,
                },
            ))
            .unwrap();
        let remapped = service.snapshot().describe_note(note_id(1)).unwrap();
        assert_eq!(remapped.note, note_id(1));
        assert_eq!(remapped.percussion(), Some((kick, "kick")));
        assert_eq!(remapped.midi(), Some(35));

        // Unmap kick MIDI -> preserved with UnmappedPercussionSound under Report, rejected under Require.
        let unmap = Command::RemapPercussion {
            part: part_id(1),
            sound: kick,
            midi: None,
        };
        assert!(matches!(
            service.submit(request(
                &service,
                2,
                Action::Edit {
                    commands: vec![unmap.clone()],
                    playability: Playability::Require,
                },
            )),
            Err(CommandError::Unplayable { .. })
        ));
        assert_eq!(
            service.snapshot().describe_note(note_id(1)).unwrap().midi(),
            Some(35)
        );

        service
            .submit(request(
                &service,
                3,
                Action::Edit {
                    commands: vec![unmap],
                    playability: Playability::Report,
                },
            ))
            .unwrap();
        let unmapped = service.snapshot().describe_note(note_id(1)).unwrap();
        assert_eq!(unmapped.percussion(), Some((kick, "kick")));
        assert_eq!(unmapped.midi(), None);
        assert_eq!(
            service.snapshot().diagnostics(),
            [Diagnostic::UnmappedPercussionSound {
                note: note_id(1),
                sound: kick,
            }]
        );

        // ChangePercussionSound switches the note to snare while keeping NoteId.
        service
            .submit(request(
                &service,
                4,
                Action::Edit {
                    commands: vec![Command::ChangePercussionSound {
                        note: note_id(1),
                        sound: snare,
                    }],
                    playability: Playability::Require,
                },
            ))
            .unwrap();
        let now_snare = service.snapshot().describe_note(note_id(1)).unwrap();
        assert_eq!(now_snare.percussion(), Some((snare, "snare")));
        assert_eq!(now_snare.midi(), Some(38));
    }

    #[test]
    fn note_and_instrument_kind_mismatches_are_rejected_structurally() {
        let wrong_piano_note = Note::fretted(
            note_id(1),
            pitch(Step::C, Alteration::Natural, 4),
            fingering(1, 0),
        );
        let piano = Part::new(
            part_id(1),
            InstrumentAssignment::piano(),
            [Staff::new(
                staff_id(1),
                [Voice::new(
                    VoiceNumber::new(1).unwrap(),
                    [Event::new(event_id(1), at(1, 0, 1), quarter(), wrong_piano_note).unwrap()],
                )
                .unwrap()],
            )
            .unwrap()],
        )
        .unwrap();
        assert_eq!(
            Project::new(
                ProjectId::new(PROJECT).unwrap(),
                eight_bar_timeline(),
                Some(Score::new([piano]).unwrap()),
            ),
            Err(StructureError::NoteInstrumentMismatch {
                note: note_id(1),
                part: part_id(1),
            })
        );

        let unknown_drum = Note::percussion(note_id(2), sound_id(99));
        let drums = Part::new(
            part_id(2),
            InstrumentAssignment::percussion(standard_drum_kit()),
            [Staff::new(
                staff_id(2),
                [Voice::new(
                    VoiceNumber::new(1).unwrap(),
                    [Event::new(event_id(2), at(1, 0, 1), quarter(), unknown_drum).unwrap()],
                )
                .unwrap()],
            )
            .unwrap()],
        )
        .unwrap();
        assert_eq!(
            Project::new(
                ProjectId::new(PROJECT).unwrap(),
                eight_bar_timeline(),
                Some(Score::new([drums]).unwrap()),
            ),
            Err(StructureError::UnknownPercussionSound {
                note: note_id(2),
                sound: sound_id(99),
            })
        );

        // PercussionNote cannot accept a written pitch override.
        assert_eq!(
            Note::percussion(note_id(3), sound_id(1)).with_written_override(pitch(
                Step::C,
                Alteration::Natural,
                4
            )),
            Err(ValueError::PercussionHasNoPitch)
        );
    }
}

mod retuning_r13 {
    use super::*;

    fn drop_d_guitar(capo: Capo) -> FrettedInstrument {
        let tuning = Tuning::new([
            pitch(Step::E, Alteration::Natural, 4),
            pitch(Step::B, Alteration::Natural, 3),
            pitch(Step::G, Alteration::Natural, 3),
            pitch(Step::D, Alteration::Natural, 3),
            pitch(Step::A, Alteration::Natural, 2),
            pitch(Step::D, Alteration::Natural, 2),
        ])
        .unwrap();
        FrettedInstrument::guitar(tuning, Fret::new(22), capo).unwrap()
    }

    fn guitar_project(notes: Vec<Event>) -> Project {
        let part = Part::new(
            part_id(1),
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            [Staff::new(
                staff_id(1),
                [Voice::new(VoiceNumber::new(1).unwrap(), notes).unwrap()],
            )
            .unwrap()],
        )
        .unwrap();
        Project::new(
            ProjectId::new(PROJECT).unwrap(),
            eight_bar_timeline(),
            Some(Score::new([part]).unwrap()),
        )
        .unwrap()
    }

    #[test]
    fn retune_preserve_frets_vs_preserve_pitches_are_explicit_and_distinct() {
        // String 6 open (E2, MIDI 40) and string 1 open (E4, MIDI 64).
        let low_e = Note::fretted(
            note_id(1),
            pitch(Step::E, Alteration::Natural, 2),
            fingering(6, 0),
        );
        let high_e = Note::fretted(
            note_id(2),
            pitch(Step::E, Alteration::Natural, 4),
            fingering(1, 0),
        );
        let start = guitar_project(vec![
            Event::new(event_id(1), at(1, 0, 1), quarter(), low_e).unwrap(),
            Event::new(event_id(2), at(1, 1, 1), quarter(), high_e).unwrap(),
        ]);

        // Policy 1: PreserveFrets -> string 6 fret 0 now sounds D2 (MIDI 38), high E stays E4.
        let mut keep_frets = CommandService::open(start.clone(), SessionId::new(SESSION).unwrap());
        keep_frets
            .submit(request(
                &keep_frets,
                1,
                Action::Edit {
                    commands: vec![Command::RetunePart {
                        part: part_id(1),
                        instrument: drop_d_guitar(Capo::NONE),
                        policy: RetunePolicy::PreserveFrets {
                            fallback_key: KeySignature::new(1).unwrap(),
                        },
                    }],
                    playability: Playability::Require,
                },
            ))
            .unwrap();
        let d_low = keep_frets.snapshot().describe_note(note_id(1)).unwrap();
        let d_high = keep_frets.snapshot().describe_note(note_id(2)).unwrap();
        assert_eq!(d_low.fingering(), Some(fingering(6, 0)));
        assert_eq!(
            d_low.sounding(),
            Some(pitch(Step::D, Alteration::Natural, 2))
        );
        assert_eq!(d_low.midi(), Some(38));
        assert_eq!(d_high.fingering(), Some(fingering(1, 0)));
        assert_eq!(d_high.midi(), Some(64));

        // Policy 2: PreservePitches -> E2 stays E2 (MIDI 40), refingered to string 6 fret 2!
        let mut keep_pitches = CommandService::open(start, SessionId::new(SESSION).unwrap());
        keep_pitches
            .submit(request(
                &keep_pitches,
                1,
                Action::Edit {
                    commands: vec![Command::RetunePart {
                        part: part_id(1),
                        instrument: drop_d_guitar(Capo::NONE),
                        policy: RetunePolicy::PreservePitches { choices: vec![] },
                    }],
                    playability: Playability::Require,
                },
            ))
            .unwrap();
        let p_low = keep_pitches.snapshot().describe_note(note_id(1)).unwrap();
        assert_eq!(
            p_low.sounding(),
            Some(pitch(Step::E, Alteration::Natural, 2))
        );
        assert_eq!(p_low.midi(), Some(40));
        assert_eq!(p_low.fingering(), Some(fingering(6, 2)));
    }

    #[test]
    fn retune_preserve_pitches_returns_actionable_choices_and_applies_explicit_selection() {
        // g1 = E4 on string 1 fret 0. Adding Capo 2 makes string 1 unable to play E4
        // (open string 1 now sounds F#4). Other strings can play E4:
        // string 2 (B3+2=C#4) fret 3, string 3 (G3+2=A3) fret 7,
        // string 4 (D3+2=E3) fret 12, string 5 (A2+2=B2) fret 17.
        let g1 = Note::fretted(
            note_id(1),
            pitch(Step::E, Alteration::Natural, 4),
            fingering(1, 0),
        );
        let start = guitar_project(vec![
            Event::new(event_id(1), at(1, 0, 1), quarter(), g1).unwrap(),
        ]);
        let mut service = CommandService::open(start.clone(), SessionId::new(SESSION).unwrap());
        let capo_two = FrettedInstrument::standard_guitar(Capo::at_fret(2)).unwrap();

        let rejected = service.submit(request(
            &service,
            1,
            Action::Edit {
                commands: vec![Command::RetunePart {
                    part: part_id(1),
                    instrument: capo_two.clone(),
                    policy: RetunePolicy::PreservePitches { choices: vec![] },
                }],
                playability: Playability::Require,
            },
        ));
        assert_eq!(
            rejected,
            Err(CommandError::Rejected {
                command: 0,
                reason: Rejection::RetuneChoices(vec![RetuneAmbiguity {
                    note: note_id(1),
                    sounding: pitch(Step::E, Alteration::Natural, 4),
                    choices: vec![
                        fingering(2, 3),
                        fingering(3, 7),
                        fingering(4, 12),
                        fingering(5, 17),
                    ],
                }]),
            })
        );
        assert_eq!(service.snapshot(), &start);

        // Provide the explicit string choice (string 2 -> fret 3 under capo 2).
        service
            .submit(request(
                &service,
                2,
                Action::Edit {
                    commands: vec![Command::RetunePart {
                        part: part_id(1),
                        instrument: capo_two,
                        policy: RetunePolicy::PreservePitches {
                            choices: vec![RetuneChoice {
                                note: note_id(1),
                                string: StringNumber::new(2).unwrap(),
                            }],
                        },
                    }],
                    playability: Playability::Require,
                },
            ))
            .unwrap();
        let moved = service.snapshot().describe_note(note_id(1)).unwrap();
        assert_eq!(
            moved.sounding(),
            Some(pitch(Step::E, Alteration::Natural, 4))
        );
        assert_eq!(moved.fingering(), Some(fingering(2, 3)));
        assert_eq!(moved.capo(), Some(Capo::at_fret(2)));
    }

    #[test]
    fn retune_preserves_diagnostics_under_report_and_rolls_back_under_require() {
        // Note on string 1 fret 21 (C#6, MIDI 85). Clamping capo 2 with PreserveFrets
        // leaves physical fret 23 > highest_fret 22 -> FretOutOfRange diagnostic.
        let high = Note::fretted(
            note_id(1),
            pitch(Step::C, Alteration::Sharp, 6),
            fingering(1, 21),
        );
        let start = guitar_project(vec![
            Event::new(event_id(1), at(1, 0, 1), quarter(), high).unwrap(),
        ]);
        let mut service = CommandService::open(start.clone(), SessionId::new(SESSION).unwrap());
        let capo_two = FrettedInstrument::standard_guitar(Capo::at_fret(2)).unwrap();
        let cmd = Command::RetunePart {
            part: part_id(1),
            instrument: capo_two,
            policy: RetunePolicy::PreserveFrets {
                fallback_key: KeySignature::new(0).unwrap(),
            },
        };

        // Require rolls back atomically with the located note and command 0.
        let err = service
            .submit(request(
                &service,
                1,
                Action::Edit {
                    commands: vec![cmd.clone()],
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
        assert!(grace_notes.is_empty());
        assert_eq!(
            diagnostics,
            [Diagnostic::FretOutOfRange { note: note_id(1) }]
        );
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].source.note, note_id(1));
        assert_eq!(notes[0].commands, [0]);
        assert_eq!(service.snapshot(), &start);
        assert_eq!(service.revision(), Revision::INITIAL);

        // Report keeps the representable note with its FretOutOfRange diagnostic.
        service
            .submit(request(
                &service,
                2,
                Action::Edit {
                    commands: vec![cmd],
                    playability: Playability::Report,
                },
            ))
            .unwrap();
        assert_eq!(
            service.snapshot().diagnostics(),
            [Diagnostic::FretOutOfRange { note: note_id(1) }]
        );
        assert_eq!(
            service.snapshot().describe_note(note_id(1)).unwrap().midi(),
            Some(87)
        );
    }

    #[test]
    fn bounded_score_constructors_refuse_excess_without_draining() {
        // Declared excess rejected unread.
        let mut declared_reads = 0usize;
        let declared_kit = std::iter::repeat_with(|| {
            declared_reads += 1;
            PercussionSound::new(sound_id(declared_reads as u128), "hit", Some(36)).unwrap()
        });
        assert_eq!(
            PercussionKit::new(declared_kit),
            Err(ValueError::TooManyPercussionSounds)
        );
        assert_eq!(declared_reads, 0);

        // Unknown-length excess reads at most MAX_SOUNDS + 1 elements.
        let mut reads = 0usize;
        let unknown = std::iter::repeat_with(|| {
            reads += 1;
            PercussionSound::new(sound_id(reads as u128), "hit", Some(36)).unwrap()
        })
        .filter(|_| true);
        assert_eq!(
            PercussionKit::new(unknown),
            Err(ValueError::TooManyPercussionSounds)
        );
        assert_eq!(reads, PercussionKit::MAX_SOUNDS + 1);

        // Declared excess rejected unread for Score::new, Part::new, Staff::new, Voice::new.
        let declared =
            std::iter::repeat(Part::new(part_id(1), InstrumentAssignment::piano(), []).unwrap());
        assert_eq!(Score::new(declared), Err(StructureError::TooManyParts));

        let declared_staves = std::iter::repeat(Staff::new(staff_id(1), []).unwrap());
        assert_eq!(
            Part::new(part_id(1), InstrumentAssignment::piano(), declared_staves),
            Err(StructureError::TooManyStaves(part_id(1)))
        );

        let declared_voices =
            std::iter::repeat(Voice::new(VoiceNumber::new(1).unwrap(), []).unwrap());
        assert_eq!(
            Staff::new(staff_id(1), declared_voices),
            Err(StructureError::TooManyVoices(staff_id(1)))
        );

        let declared_events =
            std::iter::repeat(Event::rest(event_id(1), at(1, 0, 1), quarter()).unwrap());
        assert_eq!(
            Voice::new(VoiceNumber::new(1).unwrap(), declared_events),
            Err(StructureError::TooManyEvents(VoiceNumber::new(1).unwrap()))
        );
    }

    #[test]
    fn retune_preserves_existing_fingering_conflict_on_untouched_string() {
        // Note on string 1 with an imported FingeringConflict (F4 at fret 0 on E4 string).
        let conflicting = Note::fretted(
            note_id(1),
            pitch(Step::F, Alteration::Natural, 4),
            fingering(1, 0),
        );
        let start = guitar_project(vec![
            Event::new(event_id(1), at(1, 0, 1), quarter(), conflicting).unwrap(),
        ]);
        assert_eq!(
            start.diagnostics(),
            [Diagnostic::FingeringConflict { note: note_id(1) }]
        );

        // Retune string 6 to Drop D under both policies: string 1 is untouched, so the
        // conflicting note keeps its stored sounding pitch, fingering, and diagnostic.
        for policy in [
            RetunePolicy::PreserveFrets {
                fallback_key: KeySignature::new(0).unwrap(),
            },
            RetunePolicy::PreservePitches { choices: vec![] },
        ] {
            let mut service = CommandService::open(start.clone(), SessionId::new(SESSION).unwrap());
            service
                .submit(request(
                    &service,
                    1,
                    Action::Edit {
                        commands: vec![Command::RetunePart {
                            part: part_id(1),
                            instrument: drop_d_guitar(Capo::NONE),
                            policy,
                        }],
                        playability: Playability::Require,
                    },
                ))
                .unwrap();
            assert_eq!(
                service.snapshot().diagnostics(),
                [Diagnostic::FingeringConflict { note: note_id(1) }]
            );
            let kept = service.snapshot().describe_note(note_id(1)).unwrap();
            assert_eq!(
                kept.sounding(),
                Some(pitch(Step::F, Alteration::Natural, 4))
            );
            assert_eq!(kept.fingering(), Some(fingering(1, 0)));
        }
    }

    #[test]
    fn retune_preserve_pitches_rejects_unplayable_string_conflict_and_out_of_range() {
        // Chord of E4 (string 1 fret 0) and C4 (string 2 fret 1).
        // Retuning with capo 2 and choosing string 2 for E4 moves E4 onto string 2 fret 3,
        // where C4 is no longer playable on string 2 (open string 2 with capo 2 is C#4!).
        // First test: low E2 (string 6 fret 0) is unreachable on any string under capo 2.
        // Require rolls back atomically with FingeringConflict; Report preserves it with diagnostic.
        let low_e = Note::fretted(
            note_id(1),
            pitch(Step::E, Alteration::Natural, 2),
            fingering(6, 0),
        );
        let start_low = guitar_project(vec![
            Event::new(event_id(1), at(1, 0, 1), quarter(), low_e).unwrap(),
        ]);
        let mut service_low =
            CommandService::open(start_low.clone(), SessionId::new(SESSION).unwrap());
        let capo_two = FrettedInstrument::standard_guitar(Capo::at_fret(2)).unwrap();
        let retune_low = Command::RetunePart {
            part: part_id(1),
            instrument: capo_two.clone(),
            policy: RetunePolicy::PreservePitches { choices: vec![] },
        };
        let err = service_low
            .submit(request(
                &service_low,
                1,
                Action::Edit {
                    commands: vec![retune_low.clone()],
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
            panic!("expected Unplayable FingeringConflict, got {err:?}");
        };
        assert!(grace_notes.is_empty());
        assert_eq!(
            diagnostics,
            [Diagnostic::FingeringConflict { note: note_id(1) }]
        );
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].source.note, note_id(1));
        assert_eq!(notes[0].commands, [0]);
        assert_eq!(service_low.snapshot(), &start_low);

        service_low
            .submit(request(
                &service_low,
                2,
                Action::Edit {
                    commands: vec![retune_low],
                    playability: Playability::Report,
                },
            ))
            .unwrap();
        assert_eq!(
            service_low.snapshot().diagnostics(),
            [Diagnostic::FingeringConflict { note: note_id(1) }]
        );
        assert_eq!(
            service_low
                .snapshot()
                .describe_note(note_id(1))
                .unwrap()
                .sounding(),
            Some(pitch(Step::E, Alteration::Natural, 2))
        );

        // Second test: moving E4 onto string 2 where D4 already sits creates StringConflict,
        // rolled back under Playability::Require and kept under Playability::Report.
        let e4 = Note::fretted(
            note_id(1),
            pitch(Step::E, Alteration::Natural, 4),
            fingering(1, 0),
        );
        let d4 = Note::fretted(
            note_id(2),
            pitch(Step::D, Alteration::Natural, 4),
            fingering(2, 3),
        );
        let chord = Event::chord(event_id(1), at(1, 0, 1), quarter(), [e4, d4]).unwrap();
        let start_chord = guitar_project(vec![chord]);
        let mut service =
            CommandService::open(start_chord.clone(), SessionId::new(SESSION).unwrap());
        let cmd = Command::RetunePart {
            part: part_id(1),
            instrument: capo_two,
            policy: RetunePolicy::PreservePitches {
                choices: vec![RetuneChoice {
                    note: note_id(1),
                    string: StringNumber::new(2).unwrap(),
                }],
            },
        };
        let err = service
            .submit(request(
                &service,
                1,
                Action::Edit {
                    commands: vec![cmd.clone()],
                    playability: Playability::Require,
                },
            ))
            .unwrap_err();
        let CommandError::Unplayable { diagnostics, .. } = err else {
            panic!("expected Unplayable StringConflict, got {err:?}");
        };
        assert_eq!(
            diagnostics,
            [Diagnostic::StringConflict {
                note: note_id(2),
                other: note_id(1),
            }]
        );
        assert_eq!(service.snapshot(), &start_chord);

        service
            .submit(request(
                &service,
                2,
                Action::Edit {
                    commands: vec![cmd],
                    playability: Playability::Report,
                },
            ))
            .unwrap();
        assert_eq!(
            service.snapshot().diagnostics(),
            [Diagnostic::StringConflict {
                note: note_id(2),
                other: note_id(1),
            }]
        );
    }

    #[test]
    fn retune_preserve_frets_honors_active_staff_key_before_fallback_key() {
        // Bar 1: no key change yet -> falls back to fallback_key (C major -> A#2 / A#3).
        // Bar 2: F major (-1 flat) -> spells MIDI 46 as Bb2 / written Bb3 for both ordinary and grace notes!
        // Bar 3: G major (+1 sharp) -> spells MIDI 46 as A#2 / written A#3!
        let m1 = Measure::new(
            bar(1),
            OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap(),
        );
        let m2 = Measure::new(
            bar(2),
            OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap(),
        );
        let m3 = Measure::new(
            bar(3),
            OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap(),
        );

        let open_a = |id: u128| {
            Note::fretted(
                note_id(id),
                pitch(Step::A, Alteration::Natural, 2),
                fingering(5, 0),
            )
        };
        let events = vec![
            Event::new(event_id(1), at(1, 0, 1), quarter(), open_a(1)).unwrap(),
            Event::new(event_id(2), at(2, 0, 1), quarter(), open_a(2)).unwrap(),
            Event::new(event_id(3), at(3, 0, 1), quarter(), open_a(3)).unwrap(),
        ];
        let grace = GraceEvent::new(
            GraceEventId::new(0x4750).unwrap(),
            at(2, 0, 1),
            0,
            GraceKind::Acciaccatura,
            WrittenValue::new(NoteValue::Eighth, 0).unwrap(),
            open_a(4),
        )
        .unwrap();
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), events)
            .unwrap()
            .with_grace_events([grace])
            .unwrap();
        let staff = Staff::new(staff_id(1), [voice])
            .unwrap()
            .with_key_changes([
                KeyChange::new(bar(2), KeySignature::new(-1).unwrap()),
                KeyChange::new(bar(3), KeySignature::new(1).unwrap()),
            ])
            .unwrap();
        let part = Part::new(
            part_id(1),
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            [staff],
        )
        .unwrap();
        let project = Project::new(
            ProjectId::new(PROJECT).unwrap(),
            Timeline::new([m1, m2, m3]).unwrap(),
            Some(Score::new([part]).unwrap()),
        )
        .unwrap();

        let mut service = CommandService::open(project, SessionId::new(SESSION).unwrap());
        let capo_one = FrettedInstrument::standard_guitar(Capo::at_fret(1)).unwrap();
        service
            .submit(request(
                &service,
                1,
                Action::Edit {
                    commands: vec![Command::RetunePart {
                        part: part_id(1),
                        instrument: capo_one,
                        policy: RetunePolicy::PreserveFrets {
                            fallback_key: KeySignature::new(0).unwrap(),
                        },
                    }],
                    playability: Playability::Require,
                },
            ))
            .unwrap();

        let snap = service.snapshot();
        // Bar 1 uses fallback C major -> A#2 (written A#3).
        assert_eq!(
            snap.describe_note(note_id(1)).unwrap().sounding(),
            Some(pitch(Step::A, Alteration::Sharp, 2))
        );
        // Bar 2 uses active F major -> Bb2 (written Bb3) for both ordinary and grace notes.
        let n2 = snap.describe_note(note_id(2)).unwrap();
        assert_eq!(n2.sounding(), Some(pitch(Step::B, Alteration::Flat, 2)));
        assert_eq!(n2.written(), Some(pitch(Step::B, Alteration::Flat, 3)));
        let g4 = snap.describe_grace_note(note_id(4)).unwrap();
        assert_eq!(g4.sounding(), Some(pitch(Step::B, Alteration::Flat, 2)));
        assert_eq!(g4.written(), Some(pitch(Step::B, Alteration::Flat, 3)));
        // Bar 3 uses active G major -> A#2.
        assert_eq!(
            snap.describe_note(note_id(3)).unwrap().sounding(),
            Some(pitch(Step::A, Alteration::Sharp, 2))
        );
    }
}
