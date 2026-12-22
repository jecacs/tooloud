//! What an instrument cannot play or notation cannot show is refused,
//! whichever command asks for it.

use super::*;

fn flat_twice(step: Step, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, Alteration::DoubleFlat, octave).unwrap()
}

fn respell(note: u128, written: SpelledPitch) -> Command {
    Command::ChangeWrittenPitch {
        note: note_id(note),
        written,
        string: None,
    }
}

fn alter(note: u128, alteration: Alteration) -> Command {
    Command::ChangeAccidental {
        note: note_id(note),
        alteration,
        string: None,
    }
}

#[test]
fn notes_chord_tones_and_ornaments_follow_their_instrument() {
    let start = ensemble();
    let fret = |string, fret| NoteInput::Fret {
        fingering: fingering(string, fret),
        key: key(0),
    };
    let pitched = |written| NoteInput::Pitched { written };
    let drum = |sound| NoteInput::Percussion {
        sound: sound_id(sound),
    };
    let c4 = pitch(Step::C, 4);
    let string = |number| StringNumber::new(number).unwrap();
    for (staff, event, input, error) in [
        (TREBLE, 11, fret(1, 0), EditError::WrongInstrumentKind),
        (TREBLE, 11, drum(SNARE), EditError::WrongInstrumentKind),
        (NECK, 41, pitched(c4), EditError::WrongInstrumentKind),
        (KIT, 81, pitched(c4), EditError::WrongInstrumentKind),
        // The kit has a kick and a snare.
        (
            KIT,
            81,
            drum(3),
            EditError::UnknownPercussionSound(sound_id(3)),
        ),
        (
            NECK,
            41,
            fret(7, 0),
            EditError::StringNotOnInstrument {
                string: string(7),
                string_count: 6,
            },
        ),
        (
            NECK,
            41,
            fret(1, 23),
            EditError::FretOutOfRange {
                fingering: fingering(1, 23),
                capo: Capo::NONE,
                highest_fret: Fret::new(22),
            },
        ),
        // Written C double flat would sound B triple flat.
        (
            REED,
            61,
            pitched(flat_twice(Step::C, 4)),
            EditError::UnrepresentableSoundingPitch,
        ),
    ] {
        let (voice, position) = (slot(staff, 1), at(4, 0, 1));
        let value = written(NoteValue::Eighth);
        for command in [
            Command::InsertNote {
                voice,
                position,
                value,
                input,
            },
            Command::AddChordTone {
                event: EventRef::Existing(event_id(event)),
                input,
            },
            Command::InsertGraceNote {
                voice,
                position,
                sequence: 0,
                kind: GraceKind::Appoggiatura,
                value,
                input,
            },
        ] {
            refused(&start, vec![command], 0, Rejection::Note(error));
        }
    }
}

#[test]
fn an_ornament_goes_into_a_voice_and_a_bar_of_the_song() {
    let start = ensemble();
    let ornament = |voice, position| Command::InsertGraceNote {
        voice,
        position,
        sequence: 0,
        kind: GraceKind::Acciaccatura,
        value: written(NoteValue::Eighth),
        input: NoteInput::Pitched {
            written: pitch(Step::B, 4),
        },
    };
    refused(
        &start,
        vec![ornament(slot(TREBLE, 1), at(9, 0, 1))],
        0,
        Rejection::UnknownMeasure(bar(9)),
    );
    refused(
        &start,
        vec![ornament(slot(TREBLE, 2), at(4, 0, 1))],
        0,
        Rejection::UnknownVoice(slot(TREBLE, 2)),
    );
}

#[test]
fn a_written_pitch_needs_a_sound_and_a_place_on_the_page() {
    let start = ensemble();
    let no_sound = || Rejection::Note(EditError::UnrepresentableSoundingPitch);
    // The clarinet sounds a whole step below the page. C and F lie a half
    // step above their neighbours, so their double flats would sound as
    // triple flats.
    refused(
        &start,
        vec![respell(61, flat_twice(Step::C, 4))],
        0,
        no_sound(),
    );
    let written_f = respell(61, pitch(Step::F, 4));
    refused(
        &start,
        vec![written_f.clone(), alter(61, Alteration::DoubleFlat)],
        1,
        no_sound(),
    );
    // One flat still has a name: written F flat sounds E double flat.
    let committed = commit(&start, vec![written_f, alter(61, Alteration::Flat)]);
    let clarinet = committed.after.describe_note(note_id(61)).unwrap();
    assert_eq!(clarinet.sounding(), Some(flat_twice(Step::E, 4)));

    // The lowest C cannot be lowered.
    let lowest = respell(11, pitch(Step::C, -1));
    refused(
        &start,
        vec![lowest, alter(11, Alteration::Flat)],
        1,
        Rejection::Value(ValueError::PitchOutOfRange {
            step: Step::C,
            alteration: Alteration::Flat,
            octave: -1,
        }),
    );
}

#[test]
fn an_event_needs_an_end_that_a_fraction_can_hold() {
    // The end of a quarter note here would be 2^63 over 2^63 - 1, and
    // numerators end at 2^63 - 1.
    let sliver = at(4, 1, i64::MAX.unsigned_abs());
    let overflow = || Rejection::Value(ValueError::ArithmeticOverflow);
    let (voice, value) = (slot(TREBLE, 1), written(NoteValue::Quarter));
    let input = NoteInput::Pitched {
        written: pitch(Step::C, 5),
    };
    let note = Command::InsertNote {
        voice,
        position: sliver,
        value,
        input,
    };
    let rest = Command::InsertRest {
        voice,
        position: sliver,
        value,
    };
    for command in [note, rest] {
        refused(&ensemble(), vec![command], 0, overflow());
    }

    // Two quarters after 1 over 2^61 end at 2^62 + 1 over 2^61. Four end
    // at 2^63 + 1 over it.
    let long_bar = |value| {
        let late = tone(11, at(1, 1, 1 << 61), value, pitch(Step::C, 5));
        let right = staff(TREBLE, vec![voice_of(vec![late])], Markings::default());
        let piano = Part::new(part_id(PIANO), InstrumentAssignment::piano(), [right]);
        let timeline = Timeline::new([Measure::new(bar(1), quarters(8))]).unwrap();
        project(timeline, vec![piano.unwrap()], vec![])
    };
    let hold = |value| Command::ChangeDuration {
        event: EventRef::Existing(event_id(11)),
        value: written(value),
    };
    let start = long_bar(NoteValue::Quarter);
    refused(&start, vec![hold(NoteValue::Whole)], 0, overflow());
    let committed = commit(&start, vec![hold(NoteValue::Half)]);
    assert_eq!(committed.after, long_bar(NoteValue::Half));
}

fn voice_of(events: Vec<Event>) -> Voice {
    voice(1, events, vec![])
}
