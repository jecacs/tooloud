//! Retuning a guitar, remapping a drum and changing an accidental, also where
//! an ornament is what changes.

use super::*;

/// Two bars of guitar and drums, each with ornaments, beside a piano.
#[derive(Clone)]
struct Trio {
    guitar: InstrumentAssignment,
    keys: Vec<KeyChange>,
    strings: Vec<Event>,
    slides: Vec<GraceEvent>,
    kit: InstrumentAssignment,
}

/// A grace note on one string. The event and the note share the number.
fn slide(
    id: u128,
    position: MeasurePosition,
    sounding: SpelledPitch,
    stop: Fingering,
) -> GraceEvent {
    ornament(id, position, Note::fretted(note_id(id), sounding, stop))
}

fn ornament(id: u128, position: MeasurePosition, note: Note) -> GraceEvent {
    let kind = GraceKind::Acciaccatura;
    let value = written(NoteValue::Eighth);
    GraceEvent::new(grace_id(id), position, 0, kind, value, note).unwrap()
}

fn e4() -> SpelledPitch {
    pitch(Step::E, 4)
}

fn standard() -> FrettedInstrument {
    FrettedInstrument::guitar(Tuning::standard_guitar(), Fret::new(22), Capo::NONE).unwrap()
}

/// A guitar whose first string is a half step too high, at F4.
fn high_first_string() -> FrettedInstrument {
    let open = [
        pitch(Step::F, 4),
        pitch(Step::B, 3),
        pitch(Step::G, 3),
        pitch(Step::D, 3),
        pitch(Step::A, 2),
        pitch(Step::E, 2),
    ];
    FrettedInstrument::guitar(Tuning::new(open).unwrap(), Fret::new(22), Capo::NONE).unwrap()
}

impl Trio {
    /// The sixth string plays in bar 1, with an ornament on it and one on
    /// the third string. Bar 2 is all on the first string.
    fn base() -> Self {
        let g3 = pitch(Step::G, 3);
        let e2 = pitch(Step::E, 2);
        Self {
            guitar: InstrumentAssignment::Fretted(standard()),
            keys: vec![],
            strings: vec![
                stopped(
                    41,
                    at(1, 0, 1),
                    NoteValue::Half,
                    &[(41, pitch(Step::G, 2), 6, 3)],
                ),
                stopped(
                    42,
                    at(1, 2, 1),
                    NoteValue::Half,
                    &[(42, e2, 6, 0), (142, pitch(Step::B, 3), 2, 0)],
                ),
                stopped(43, at(2, 0, 1), NoteValue::Whole, &[(43, e4(), 1, 0)]),
            ],
            slides: vec![
                slide(201, at(1, 0, 1), e2, fingering(6, 0)),
                slide(202, at(1, 2, 1), g3, fingering(3, 0)),
                slide(203, at(2, 0, 1), e4(), fingering(1, 0)),
            ],
            kit: drum_kit(),
        }
    }

    /// The drums hit snare and kick in bar 1 and ornament both in bar 2.
    fn project(self) -> Project {
        let default = Markings::default;
        let guitar = Part::new(
            part_id(GUITAR),
            self.guitar,
            [staff(
                NECK,
                vec![voice(1, self.strings, self.slides)],
                Markings {
                    keys: self.keys,
                    ..default()
                },
            )],
        )
        .unwrap();
        let hits = vec![
            hit(81, at(1, 0, 1), sound_id(SNARE)),
            hit(82, at(1, 1, 1), sound_id(KICK)),
        ];
        let flam = |id, position, sound| {
            ornament(id, position, Note::percussion(note_id(id), sound_id(sound)))
        };
        let flams = vec![flam(281, at(2, 0, 1), SNARE), flam(282, at(2, 1, 1), KICK)];
        let drums = Part::new(
            part_id(DRUMS),
            self.kit,
            [staff(KIT, vec![voice(1, hits, flams)], default())],
        )
        .unwrap();
        let c5 = tone(11, at(1, 0, 1), NoteValue::Whole, pitch(Step::C, 5));
        let piano = Part::new(
            part_id(PIANO),
            InstrumentAssignment::piano(),
            [staff(TREBLE, vec![voice(1, vec![c5], vec![])], default())],
        )
        .unwrap();
        let timeline = Timeline::new(plain_bars(2)).unwrap();
        project(timeline, vec![guitar, drums, piano], vec![])
    }
}

fn retune(part: u128, instrument: FrettedInstrument, policy: RetunePolicy) -> Command {
    Command::RetunePart {
        part: part_id(part),
        instrument,
        policy,
    }
}

fn keep_frets() -> RetunePolicy {
    RetunePolicy::PreserveFrets {
        fallback_key: key(0),
    }
}

/// Keeps the pitches, with a string chosen for some of the notes.
fn keep_pitches(choices: &[(u128, u8)]) -> RetunePolicy {
    let choices = choices.iter().map(|&(note, string)| RetuneChoice {
        note: note_id(note),
        string: StringNumber::new(string).unwrap(),
    });
    RetunePolicy::PreservePitches {
        choices: choices.collect(),
    }
}

fn remap(part: u128, sound: u128, midi: Option<u8>) -> Command {
    Command::RemapPercussion {
        part: part_id(part),
        sound: sound_id(sound),
        midi,
    }
}

fn resize_event(event: u128, value: NoteValue) -> Command {
    Command::ChangeDuration {
        event: EventRef::Existing(event_id(event)),
        value: written(value),
    }
}

/// A marking on the piano, which has no part in what the other two play.
fn unrelated() -> Command {
    Command::SetDynamic {
        staff: staff_id(TREBLE),
        position: at(1, 0, 1),
        voice: None,
        dynamic: Dynamic::F,
    }
}

/// Submits a batch that must leave every note playable. Its refusal
/// changes nothing.
#[track_caller]
fn required(start: &Project, commands: Vec<Command>) -> CommandError {
    let mut service = open(start);
    let revision = service.revision();
    let playability = Playability::Require;
    let action = Action::Edit {
        commands,
        playability,
    };
    let refusal = submit(&mut service, 1, action).unwrap_err();
    assert_eq!(service.snapshot(), start);
    assert_eq!(service.revision(), revision);
    assert_eq!(service.undo_stack().len(), 0);
    refusal
}

#[test]
fn kept_frets_sound_lower_on_the_lowered_string() {
    let start = Trio::base();
    let command = retune(GUITAR, drop_d(), keep_frets());
    let committed = commit(&start.clone().project(), vec![command]);
    // The sixth string sounds a whole step lower: G2 becomes F2 and E2
    // becomes D2, also in the ornament. The other strings stay.
    let (d2, f2) = (pitch(Step::D, 2), pitch(Step::F, 2));
    let mut expected = Trio {
        guitar: InstrumentAssignment::Fretted(drop_d()),
        ..start
    };
    expected.strings[0] = stopped(41, at(1, 0, 1), NoteValue::Half, &[(41, f2, 6, 3)]);
    expected.strings[1] = stopped(
        42,
        at(1, 2, 1),
        NoteValue::Half,
        &[(42, d2, 6, 0), (142, pitch(Step::B, 3), 2, 0)],
    );
    expected.slides[0] = slide(201, at(1, 0, 1), d2, fingering(6, 0));
    assert_eq!(committed.after, expected.project());
    let part = part_id(GUITAR);
    assert_eq!(committed.results, [CommandResult::PartRetuned { part }]);
    assert_eq!(committed.diagnostics, []);
    assert_eq!(committed.region, [span(slot(NECK, 1), 1, r(0, 1), r(4, 1))]);
    assert_eq!(committed.placement, []);
}

#[test]
fn a_retune_lists_its_bars_before_those_of_later_commands() {
    // The sixth string has notes in bar 1 and only an ornament in bar 2.
    let e2 = pitch(Step::E, 2);
    let start = Trio {
        slides: vec![slide(204, at(2, 2, 1), e2, fingering(6, 0))],
        ..Trio::base()
    };
    let committed = commit(
        &start.project(),
        vec![
            retune(GUITAR, drop_d(), keep_frets()),
            resize_event(11, NoteValue::Half),
        ],
    );
    assert_eq!(
        committed.region,
        [
            span(slot(NECK, 1), 1, r(0, 1), r(4, 1)),
            span(slot(NECK, 1), 2, r(2, 1), r(2, 1)),
            span(slot(TREBLE, 1), 1, r(0, 1), r(4, 1)),
        ]
    );
}

#[test]
fn a_lowered_note_is_spelled_by_the_key_of_its_bar() {
    // Both bars play the third fret of the sixth string, with an ornament
    // on the same fret. Bar 2 changes to C sharp major.
    let song = |instrument, first: SpelledPitch, second: SpelledPitch| Trio {
        guitar: InstrumentAssignment::Fretted(instrument),
        keys: vec![KeyChange::new(bar(2), key(7))],
        strings: vec![
            stopped(41, at(1, 0, 1), NoteValue::Whole, &[(41, first, 6, 3)]),
            stopped(43, at(2, 0, 1), NoteValue::Whole, &[(43, second, 6, 3)]),
        ],
        slides: vec![
            slide(201, at(1, 0, 1), first, fingering(6, 3)),
            slide(203, at(2, 0, 1), second, fingering(6, 3)),
        ],
        kit: drum_kit(),
    };
    let g2 = pitch(Step::G, 2);
    let committed = commit(
        &song(standard(), g2, g2).project(),
        vec![retune(GUITAR, drop_d(), keep_frets())],
    );
    // The lowered pitch is F in C major and E sharp in C sharp major.
    let f2 = pitch(Step::F, 2);
    let e_sharp_2 = SpelledPitch::new(Step::E, Alteration::Sharp, 2).unwrap();
    assert_eq!(committed.after, song(drop_d(), f2, e_sharp_2).project());
}

#[test]
fn kept_pitches_move_up_the_lowered_string() {
    let start = Trio::base();
    let command = retune(GUITAR, drop_d(), keep_pitches(&[]));
    let committed = commit(&start.clone().project(), vec![command]);
    // Two frets make up for the whole step.
    let (e2, g2) = (pitch(Step::E, 2), pitch(Step::G, 2));
    let mut expected = Trio {
        guitar: InstrumentAssignment::Fretted(drop_d()),
        ..start
    };
    expected.strings[0] = stopped(41, at(1, 0, 1), NoteValue::Half, &[(41, g2, 6, 5)]);
    expected.strings[1] = stopped(
        42,
        at(1, 2, 1),
        NoteValue::Half,
        &[(42, e2, 6, 2), (142, pitch(Step::B, 3), 2, 0)],
    );
    expected.slides[0] = slide(201, at(1, 0, 1), e2, fingering(6, 2));
    assert_eq!(committed.after, expected.project());
    assert_eq!(committed.region, [span(slot(NECK, 1), 1, r(0, 1), r(4, 1))]);
}

#[test]
fn a_note_or_ornament_that_leaves_its_string_needs_a_choice() {
    let start = Trio::base();
    let base = start.clone().project();
    let attempt =
        |choices: &[(u128, u8)]| vec![retune(GUITAR, high_first_string(), keep_pitches(choices))];
    // E4 lies below the raised first string. The sixth string would need
    // fret 24, past the last one.
    let undecided = |note| {
        Rejection::RetuneChoices(vec![RetuneAmbiguity {
            note: note_id(note),
            sounding: e4(),
            choices: vec![
                fingering(2, 5),
                fingering(3, 9),
                fingering(4, 14),
                fingering(5, 19),
            ],
        }])
    };
    refused(&base, attempt(&[(43, 2)]), 0, undecided(203));
    refused(&base, attempt(&[(203, 3)]), 0, undecided(43));
    // The first string is no choice, for the note or for the ornament.
    for choices in [[(43, 1), (203, 3)], [(43, 2), (203, 1)]] {
        refused(
            &base,
            attempt(&choices),
            0,
            Rejection::Note(EditError::StringCannotPlay {
                string: StringNumber::new(1).unwrap(),
            }),
        );
    }

    // An earlier command of the batch may change the note. It is still a
    // note of the score, so a choice can name it.
    let mut batch = attempt(&[(203, 3)]);
    batch.insert(0, resize_event(43, NoteValue::Half));
    refused(&base, batch, 1, undecided(43));

    let committed = commit(&base, attempt(&[(43, 2), (203, 3)]));
    let mut expected = Trio {
        guitar: InstrumentAssignment::Fretted(high_first_string()),
        ..start
    };
    expected.strings[2] = stopped(43, at(2, 0, 1), NoteValue::Whole, &[(43, e4(), 2, 5)]);
    expected.slides[2] = slide(203, at(2, 0, 1), e4(), fingering(3, 9));
    assert_eq!(committed.after, expected.project());
    assert_eq!(committed.region, [span(slot(NECK, 1), 2, r(0, 1), r(4, 1))]);
}

#[test]
fn a_string_choice_names_a_note_of_the_part_once() {
    let base = Trio::base().project();
    let attempt = |choices: &[(u128, u8)]| vec![retune(GUITAR, drop_d(), keep_pitches(choices))];
    for (choices, note) in [([(43, 2), (43, 3)], 43), ([(203, 2), (203, 2)], 203)] {
        refused(
            &base,
            attempt(&choices),
            0,
            Rejection::DuplicateRetuneChoice(note_id(note)),
        );
    }
    // A piano note, a drum hit and a note that is nowhere.
    for note in [11, 81, 999] {
        refused(
            &base,
            attempt(&[(43, 2), (note, 2)]),
            0,
            Rejection::RetuneChoiceNotInPart {
                part: part_id(GUITAR),
                note: note_id(note),
            },
        );
    }
}

#[test]
fn a_retune_waits_for_the_notes_that_its_own_batch_adds() {
    let base = Trio::base().project();
    let input = NoteInput::Fret {
        fingering: fingering(1, 0),
        key: key(0),
    };
    // Both sound E4 on the first string.
    let added_ornament = || Command::InsertGraceNote {
        voice: slot(NECK, 1),
        position: at(1, 3, 1),
        sequence: 0,
        kind: GraceKind::Acciaccatura,
        value: written(NoteValue::Eighth),
        input,
    };
    let added_tone = || Command::AddChordTone {
        event: EventRef::Existing(event_id(42)),
        input,
    };
    // With the first string raised they need another string, but no choice
    // can name them yet.
    let raise = || {
        retune(
            GUITAR,
            high_first_string(),
            keep_pitches(&[(43, 2), (203, 3)]),
        )
    };
    // Both the note and the ornament of bar 2 come along in one copy.
    let copied = || Command::CopyMeasures {
        source: vec![bar(2)],
        target_start: bar(1),
        scope: CopyScope::Parts(vec![part_id(GUITAR)]),
    };
    let shortened = || resize_event(42, NoteValue::Quarter);
    for (batch, created_by) in [
        (vec![added_ornament(), raise()], vec![0]),
        (vec![added_tone(), raise()], vec![0]),
        (
            vec![added_ornament(), unrelated(), added_tone(), raise()],
            vec![0, 2],
        ),
        // The second command changes the new tone but did not create it.
        (vec![added_tone(), shortened(), raise()], vec![0]),
        (vec![unrelated(), copied(), raise()], vec![1]),
    ] {
        let last = batch.len() - 1;
        let reason = Rejection::RetuneNeedsSeparateBatch { created_by };
        refused(&base, batch, last, reason);
    }

    // A choice for the identity that the batch is about to give them does
    // not name a note of the part.
    let ornament = commit(&base, vec![added_ornament()]);
    let (_, new_ornament) = inserted_grace(&ornament.results[0]);
    let tone = commit(&base, vec![added_tone()]);
    let CommandResult::ChordToneAdded { note: new_tone, .. } = tone.results[0] else {
        panic!("expected a chord tone, got {:?}", tone.results[0]);
    };
    for (add, note) in [(added_ornament(), new_ornament), (added_tone(), new_tone)] {
        let string = StringNumber::new(2).unwrap();
        let choices = vec![RetuneChoice { note, string }];
        let policy = RetunePolicy::PreservePitches { choices };
        let part = part_id(GUITAR);
        refused(
            &base,
            vec![add, retune(GUITAR, drop_d(), policy)],
            1,
            Rejection::RetuneChoiceNotInPart { part, note },
        );
    }
}

#[test]
fn a_note_on_a_string_that_is_gone_moves_or_stops_the_retune() {
    let open = [
        e4(),
        pitch(Step::B, 3),
        pitch(Step::G, 3),
        pitch(Step::D, 3),
        pitch(Step::A, 2),
    ];
    let tuning = Tuning::new(open).unwrap();
    let five_strings =
        || FrettedInstrument::guitar(tuning.clone(), Fret::new(22), Capo::NONE).unwrap();
    // One pitch on the sixth string, in a note of bar 1 or in an ornament
    // of bar 2.
    let song = |instrument, note: Option<(SpelledPitch, u8, u8)>, slide_stop| Trio {
        guitar: InstrumentAssignment::Fretted(instrument),
        keys: vec![],
        strings: note
            .map(|(sounding, string, fret)| {
                let stop = [(41, sounding, string, fret)];
                stopped(41, at(1, 0, 1), NoteValue::Whole, &stop)
            })
            .into_iter()
            .collect(),
        slides: Option::<(SpelledPitch, u8, u8)>::map(slide_stop, |(sounding, string, fret)| {
            slide(203, at(2, 0, 1), sounding, fingering(string, fret))
        })
        .into_iter()
        .collect(),
        kit: drum_kit(),
    };
    let gone = || {
        Rejection::Note(EditError::StringNotOnInstrument {
            string: StringNumber::new(6).unwrap(),
            string_count: 5,
        })
    };
    // A2 lies on the fifth fret of the sixth string and is the open fifth
    // string. E2 lies below the fifth string.
    let (a2, e2) = (pitch(Step::A, 2), pitch(Step::E, 2));
    for (number, low, lowest, moved) in [
        (
            41,
            song(standard(), Some((a2, 6, 5)), None),
            song(standard(), Some((e2, 6, 0)), None),
            song(five_strings(), Some((a2, 5, 0)), None),
        ),
        (
            203,
            song(standard(), None, Some((a2, 6, 5))),
            song(standard(), None, Some((e2, 6, 0))),
            song(five_strings(), None, Some((a2, 5, 0))),
        ),
    ] {
        let (low, lowest) = (low.project(), lowest.project());
        let keep_fret = || vec![retune(GUITAR, five_strings(), keep_frets())];
        refused(&low, keep_fret(), 0, gone());
        refused(&lowest, keep_fret(), 0, gone());
        let keep_pitch =
            |choices: &[_]| vec![retune(GUITAR, five_strings(), keep_pitches(choices))];
        refused(&lowest, keep_pitch(&[]), 0, gone());
        refused(
            &low,
            keep_pitch(&[]),
            0,
            Rejection::RetuneChoices(vec![RetuneAmbiguity {
                note: note_id(number),
                sounding: a2,
                choices: vec![fingering(5, 0)],
            }]),
        );
        let committed = commit(&low, keep_pitch(&[(number, 5)]));
        assert_eq!(committed.after, moved.project());
    }
}

#[test]
fn a_retune_past_the_top_of_notation_is_refused() {
    // The guitar is written an octave above its sound. An open string at
    // E9 would be written above G9, the highest note.
    let open = [pitch(Step::E, 9), pitch(Step::B, 3)];
    let tuning = Tuning::new(open).unwrap();
    let shrill = FrettedInstrument::guitar(tuning, Fret::new(22), Capo::NONE).unwrap();
    let song = Trio {
        strings: vec![stopped(
            43,
            at(2, 0, 1),
            NoteValue::Whole,
            &[(43, e4(), 1, 0)],
        )],
        slides: vec![],
        ..Trio::base()
    };
    refused(
        &song.project(),
        vec![retune(GUITAR, shrill, keep_frets())],
        0,
        Rejection::Note(EditError::UnrepresentableWrittenPitch),
    );
}

#[test]
fn a_written_key_has_to_fit_the_new_transposition_by_the_end_of_the_batch() {
    let song = |instrument, fifths| Trio {
        guitar: InstrumentAssignment::Fretted(instrument),
        keys: vec![KeyChange::new(bar(1), key(fifths))],
        ..Trio::base()
    };
    // Written a major second above its sound, a guitar part in six flats
    // would have to sound in eight, which no key signature has.
    let start = song(standard(), -6).project();
    let transposed = || {
        let tuning = Tuning::standard_guitar();
        let transposition = Transposition::B_FLAT;
        FrettedInstrument::new(tuning, Fret::new(22), Capo::NONE, transposition).unwrap()
    };
    let retuned = retune(GUITAR, transposed(), keep_frets());
    for action in [edit(vec![retuned.clone()]), propose(vec![retuned.clone()])] {
        let mut service = open(&start);
        let refusal = submit(&mut service, 1, action);
        let reason = StructureError::UnrepresentableConcertKey {
            part: part_id(GUITAR),
            staff: staff_id(NECK),
            measure: bar(1),
            written: key(-6),
        };
        assert_eq!(refusal, Err(CommandError::Invalid(reason)));
        assert_eq!(service.snapshot(), &start);
        assert_eq!(service.undo_stack().len(), 0);
    }

    // Five flats sound in seven, so the same batch can put it right.
    let five_flats = Command::SetWrittenKey {
        staff: staff_id(NECK),
        measure: bar(1),
        key: key(-5),
    };
    let committed = commit(&start, vec![retuned, five_flats]);
    assert_eq!(committed.after, song(transposed(), -5).project());
}

#[test]
fn only_strings_are_retuned_and_only_drums_are_remapped() {
    let base = Trio::base().project();
    for part in [PIANO, DRUMS] {
        for policy in [keep_frets(), keep_pitches(&[])] {
            let command = retune(part, drop_d(), policy);
            let reason = Rejection::NotFrettedPart(part_id(part));
            refused(&base, vec![command], 0, reason);
        }
    }
    for part in [PIANO, GUITAR] {
        let reason = Rejection::NotPercussionPart(part_id(part));
        refused(&base, vec![remap(part, SNARE, Some(40))], 0, reason);
    }
    for command in [
        retune(CLARINET, drop_d(), keep_frets()),
        remap(CLARINET, SNARE, Some(40)),
    ] {
        let reason = Rejection::UnknownPart(part_id(CLARINET));
        refused(&base, vec![command], 0, reason);
    }
    // The kit has a kick and a snare, and MIDI ends at 127.
    let reason = Rejection::Value(ValueError::UnknownPercussionSound(sound_id(3)));
    refused(&base, vec![remap(DRUMS, 3, Some(40))], 0, reason);
    let reason = Rejection::Value(ValueError::MidiOutOfRange(128));
    refused(&base, vec![remap(DRUMS, SNARE, Some(128))], 0, reason);
}

#[test]
fn a_pitch_lost_in_a_retune_is_reported_or_refused() {
    // On the lowered sixth string D2 is an open string. No string of the
    // standard guitar reaches it.
    let d2 = pitch(Step::D, 2);
    let song = |instrument| Trio {
        guitar: InstrumentAssignment::Fretted(instrument),
        keys: vec![],
        strings: vec![stopped(
            41,
            at(1, 0, 1),
            NoteValue::Whole,
            &[(41, d2, 6, 0)],
        )],
        slides: vec![
            slide(201, at(1, 0, 1), e4(), fingering(1, 0)),
            slide(203, at(2, 0, 1), d2, fingering(6, 0)),
        ],
        kit: drum_kit(),
    };
    let start = song(drop_d()).project();
    let batch = || vec![unrelated(), retune(GUITAR, standard(), keep_pitches(&[]))];
    let conflict = |note| Diagnostic::FingeringConflict {
        note: note_id(note),
    };

    // Reported, both notes keep their pitch and their stop.
    let committed = commit(&start, batch());
    let guitar = |project: &Project| project.score().unwrap().parts()[0].clone();
    assert_eq!(
        guitar(&committed.after),
        guitar(&song(standard()).project())
    );
    assert_eq!(committed.diagnostics, [conflict(41), conflict(203)]);
    assert_eq!(committed.region, []);

    // Refused, the retune is named as what made each of them unplayable.
    assert_eq!(
        required(&start, batch()),
        CommandError::Unplayable {
            diagnostics: vec![conflict(41), conflict(203)],
            notes: vec![UnplayableNote {
                source: NoteSource {
                    note: note_id(41),
                    event: event_id(41),
                    part: part_id(GUITAR),
                    voice: slot(NECK, 1),
                    position: at(1, 0, 1),
                    written_value: written(NoteValue::Whole),
                    length: quarters(4),
                    end: local(4, 1),
                },
                created: false,
                commands: vec![1],
            }],
            grace_notes: vec![UnplayableGraceNote {
                source: GraceNoteSource {
                    note: note_id(203),
                    grace_event: grace_id(203),
                    part: part_id(GUITAR),
                    voice: slot(NECK, 1),
                    position: at(2, 0, 1),
                    sequence: 0,
                    kind: GraceKind::Acciaccatura,
                    written_value: written(NoteValue::Eighth),
                },
                created: false,
                commands: vec![1],
            }],
        }
    );
}

/// The kit with the snare on another MIDI key, or on none.
fn kit_with_snare(midi: Option<u8>) -> InstrumentAssignment {
    let sound = |number, name, midi| PercussionSound::new(sound_id(number), name, midi);
    let sounds = [
        sound(KICK, "kick", Some(36)).unwrap(),
        sound(SNARE, "snare", midi).unwrap(),
    ];
    InstrumentAssignment::percussion(PercussionKit::new(sounds).unwrap())
}

#[test]
fn a_remapped_drum_moves_its_hits_and_ornaments_to_another_key() {
    let start = Trio::base();
    let base = start.clone().project();
    let committed = commit(&base, vec![remap(DRUMS, SNARE, Some(40))]);
    let expected = Trio {
        kit: kit_with_snare(Some(40)),
        ..start
    };
    let after = &committed.after;
    assert_eq!(after, &expected.project());
    let hit = |note| after.describe_note(note_id(note)).unwrap().midi();
    let flam = |note| after.describe_grace_note(note_id(note)).unwrap().midi();
    assert_eq!([hit(81), flam(281)], [Some(40), Some(40)]);
    assert_eq!([hit(82), flam(282)], [Some(36), Some(36)]);
    assert_eq!(
        committed.results,
        [CommandResult::PercussionRemapped {
            part: part_id(DRUMS),
            sound: sound_id(SNARE),
        }]
    );
    // The written music is the same. Only the instrument changed.
    assert_eq!(committed.region, []);
    assert_eq!(committed.placement, []);
    let (reads, writes) = facts(&base, vec![remap(DRUMS, SNARE, Some(40))]);
    let instrument = Dependency::Instrument(part_id(DRUMS));
    assert!(reads.contains(&Dependency::Document));
    assert_eq!(writes, HashSet::from([instrument]));
}

#[test]
fn a_drum_without_a_key_is_reported_or_refused_for_hits_and_ornaments() {
    let start = Trio::base();
    let base = start.clone().project();
    let batch = || vec![unrelated(), remap(DRUMS, SNARE, None)];
    let unmapped = |note| Diagnostic::UnmappedPercussionSound {
        note: note_id(note),
        sound: sound_id(SNARE),
    };
    let committed = commit(&base, batch());
    let drums = &committed.after.score().unwrap().parts()[1];
    assert_eq!(drums.instrument(), &kit_with_snare(None));
    assert_eq!(committed.diagnostics, [unmapped(81), unmapped(281)]);
    assert_eq!(committed.region, []);

    assert_eq!(
        required(&base, batch()),
        CommandError::Unplayable {
            diagnostics: vec![unmapped(81), unmapped(281)],
            notes: vec![UnplayableNote {
                source: NoteSource {
                    note: note_id(81),
                    event: event_id(81),
                    part: part_id(DRUMS),
                    voice: slot(KIT, 1),
                    position: at(1, 0, 1),
                    written_value: written(NoteValue::Quarter),
                    length: quarters(1),
                    end: local(1, 1),
                },
                created: false,
                commands: vec![1],
            }],
            grace_notes: vec![UnplayableGraceNote {
                source: GraceNoteSource {
                    note: note_id(281),
                    grace_event: grace_id(281),
                    part: part_id(DRUMS),
                    voice: slot(KIT, 1),
                    position: at(2, 0, 1),
                    sequence: 0,
                    kind: GraceKind::Acciaccatura,
                    written_value: written(NoteValue::Eighth),
                },
                created: false,
                commands: vec![1],
            }],
        }
    );
}

#[test]
fn each_silent_drum_names_the_remap_that_took_its_key() {
    let batch = vec![
        remap(DRUMS, SNARE, None),
        remap(DRUMS, KICK, None),
        // By now the snare has no key to lose.
        remap(DRUMS, SNARE, None),
    ];
    let CommandError::Unplayable {
        notes, grace_notes, ..
    } = required(&Trio::base().project(), batch)
    else {
        panic!("the drums must be missed");
    };
    let hits = notes.into_iter().map(|hit| (hit.source.note, hit.commands));
    let flams = grace_notes
        .into_iter()
        .map(|flam| (flam.source.note, flam.commands));
    assert_eq!(
        hits.chain(flams).collect::<HashSet<_>>(),
        HashSet::from([
            (note_id(81), vec![0]),
            (note_id(82), vec![1]),
            (note_id(281), vec![0]),
            (note_id(282), vec![1]),
        ])
    );
}

#[test]
fn an_ornament_confirmed_on_its_stop_changes_nothing() {
    let start = Trio::base().project();
    let mut service = open(&start);
    let revision = service.revision();
    let same_stop = Command::ChangeFret {
        note: note_id(203),
        fingering: fingering(1, 0),
        key: key(0),
    };
    let receipt = accept(&mut service, 1, edit(vec![same_stop]));
    assert_eq!(receipt.outcome, Outcome::Unchanged);
    assert_eq!(service.snapshot(), &start);
    assert_eq!(service.revision(), revision);
    assert_eq!(service.undo_stack().len(), 0);
}

#[test]
fn a_remap_to_the_same_key_changes_nothing() {
    for (snare, playability) in [
        (Some(38), Playability::Report),
        // The snare was silent before, so this batch is not to blame.
        (None, Playability::Require),
    ] {
        let start = Trio {
            kit: kit_with_snare(snare),
            ..Trio::base()
        };
        let mut service = open(&start.clone().project());
        let revision = service.revision();
        let action = Action::Edit {
            commands: vec![remap(DRUMS, SNARE, snare)],
            playability,
        };
        let receipt = accept(&mut service, 1, action);
        assert_eq!(receipt.outcome, Outcome::Unchanged);
        assert_eq!(service.snapshot(), &start.project());
        assert_eq!(service.revision(), revision);
        assert_eq!(service.undo_stack().len(), 0);
    }
}

#[test]
fn two_tones_of_a_grace_chord_on_one_string_are_reported_or_refused() {
    // G3 and B3 slide in together. The third string plays both, but only
    // one at a time.
    let (g3, b3) = (pitch(Step::G, 3), pitch(Step::B, 3));
    let song = |b3_stop| {
        let tones = [
            Note::fretted(note_id(201), g3, fingering(3, 0)),
            Note::fretted(note_id(202), b3, b3_stop),
        ];
        let kind = GraceKind::Acciaccatura;
        let value = written(NoteValue::Eighth);
        let chord = GraceEvent::chord(grace_id(201), at(1, 2, 1), 0, kind, value, tones);
        Trio {
            slides: vec![chord.unwrap()],
            ..Trio::base()
        }
    };
    let start = song(fingering(2, 0)).project();
    let to_third_string = Command::ChangeFret {
        note: note_id(202),
        fingering: fingering(3, 4),
        key: key(0),
    };
    let batch = || vec![unrelated(), to_third_string.clone()];
    let conflict = Diagnostic::StringConflict {
        note: note_id(202),
        other: note_id(201),
    };

    let committed = commit(&start, batch());
    let guitar = |project: &Project| project.score().unwrap().parts()[0].clone();
    assert_eq!(
        guitar(&committed.after),
        guitar(&song(fingering(3, 4)).project())
    );
    assert_eq!(committed.diagnostics, [conflict]);
    assert_eq!(committed.region, [span(slot(NECK, 1), 1, r(2, 1), r(2, 1))]);

    // The refusal names the change as the cause for the B3 only.
    let tone_of_chord = |note, commands| UnplayableGraceNote {
        source: GraceNoteSource {
            note: note_id(note),
            grace_event: grace_id(201),
            part: part_id(GUITAR),
            voice: slot(NECK, 1),
            position: at(1, 2, 1),
            sequence: 0,
            kind: GraceKind::Acciaccatura,
            written_value: written(NoteValue::Eighth),
        },
        created: false,
        commands,
    };
    let refusal = CommandError::Unplayable {
        diagnostics: vec![conflict],
        notes: vec![],
        grace_notes: vec![tone_of_chord(202, vec![1]), tone_of_chord(201, vec![])],
    };
    assert_eq!(required(&start, batch()), refusal);
    // Lowering the sixth string as well has no part in it.
    let mut with_retune = batch();
    with_retune.push(retune(GUITAR, drop_d(), keep_frets()));
    assert_eq!(required(&start, with_retune), refusal);
}

#[test]
fn an_accidental_needs_a_pitch_and_a_string_that_plays_it() {
    let base = Trio::base().project();
    let flat = |note| Command::ChangeAccidental {
        note: note_id(note),
        alteration: Alteration::Flat,
        string: None,
    };
    // A snare and its ornament have no pitch to lower.
    for note in [81, 281] {
        let reason = Rejection::Note(EditError::WrongInstrumentKind);
        refused(&base, vec![flat(note)], 0, reason);
    }
    // E2 is the lowest note of the guitar.
    for note in [42, 201] {
        refused(&base, vec![flat(note)], 0, Rejection::NoPlayableString);
    }
    // E flat 4 lies below the first string and on four others. The sixth
    // would need fret 23.
    for note in [43, 203] {
        refused(
            &base,
            vec![flat(note)],
            0,
            Rejection::ChooseString(vec![
                fingering(2, 4),
                fingering(3, 8),
                fingering(4, 13),
                fingering(5, 18),
            ]),
        );
    }
}
