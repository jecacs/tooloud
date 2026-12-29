//! The original example scores.
//!
//! The music is entered through the same commands that the window sends, so
//! no example holds a pitch or a stop that the core did not derive itself.

use librecompose_project_core::{
    Action, Capo, Clef, ClefChange, Command, CommandService, EventRef, Fingering, Fret,
    FrettedInstrument, InstrumentAssignment, KeyChange, KeySignature, LocalOffset, Measure,
    MeasureId, MeasurePosition, NoteInput, NoteValue, OperationId, Part, PartId, PercussionKit,
    PercussionSound, PercussionSoundId, Playability, Project, ProjectId, Rational, Request, Score,
    SessionId, SpelledPitch, Staff, StaffId, Step, StringNumber, TimeSignature, Timeline,
    Transposition, Tuning, Voice, VoiceNumber, VoiceSlot, WrittenValue,
};
use librecompose_project_core::{Alteration, StructureError, ValueError};

use crate::protocol::{CallError, GuitarPreset, ScoreChoice};
use crate::retune::ELECTRIC_HIGHEST_FRET;

/// Identities start here, far above what a JavaScript number can hold.
const FIRST: u128 = 1 << 100;

/// Why an example could not be built. Only a mistake in this file does that.
pub(crate) struct Broken(String);

impl From<ValueError> for Broken {
    fn from(error: ValueError) -> Self {
        Self(error.to_string())
    }
}

impl From<StructureError> for Broken {
    fn from(error: StructureError) -> Self {
        Self(error.to_string())
    }
}

impl From<librecompose_project_core::CommandError> for Broken {
    fn from(error: librecompose_project_core::CommandError) -> Self {
        Self(error.to_string())
    }
}

pub(crate) type Built<T> = Result<T, Broken>;

pub(crate) fn project(choice: ScoreChoice) -> Result<Project, CallError> {
    match choice {
        ScoreChoice::Guitar => guitar(8, 1, false),
        ScoreChoice::Bass4 => bass(),
        ScoreChoice::ElectricGuitar6 => electric_guitar(6),
        ScoreChoice::ElectricGuitar7 => electric_guitar(7),
        ScoreChoice::ElectricGuitar8 => electric_guitar(8),
        ScoreChoice::ElectricGuitar9 => electric_guitar(9),
        ScoreChoice::GuitarDuo => guitar_duo(),
        ScoreChoice::LongGuitar => guitar(256, 1, true),
        ScoreChoice::Piano => piano(),
        ScoreChoice::Percussion => percussion(),
        ScoreChoice::Clarinet => clarinet(),
    }
    .map_err(|Broken(reason)| CallError::new("brokenExample", reason))
}

pub(crate) fn no_sharps_or_flats() -> KeySignature {
    KeySignature::new(0).expect("a key without sharps or flats exists")
}

fn electric_guitar(strings: usize) -> Built<Project> {
    let instrument = electric_guitar_instrument(strings)?;
    let key = KeySignature::new(1)?;
    blank(8, instrument, &[(Clef::TrebleOctaveDown, Some(key))])
}

fn bass() -> Built<Project> {
    blank(
        8,
        fretted_instrument(GuitarPreset::Bass4)?,
        &[(Clef::BassOctaveDown, Some(no_sharps_or_flats()))],
    )
}

/// The exact setup, whether opened as an example, added or loaded from storage.
pub(crate) fn is_standard_bass(instrument: &InstrumentAssignment) -> bool {
    instrument
        .fretted()
        .is_some_and(FrettedInstrument::is_standard_bass)
}

pub(crate) fn fretted_instrument(preset: GuitarPreset) -> Built<InstrumentAssignment> {
    let strings = match preset {
        GuitarPreset::Guitar => return Ok(InstrumentAssignment::standard_guitar(Capo::NONE)?),
        GuitarPreset::Bass4 => return Ok(InstrumentAssignment::standard_bass(Capo::NONE)?),
        GuitarPreset::ElectricGuitar6 => 6,
        GuitarPreset::ElectricGuitar7 => 7,
        GuitarPreset::ElectricGuitar8 => 8,
        GuitarPreset::ElectricGuitar9 => 9,
    };
    electric_guitar_instrument(strings)
}

fn electric_guitar_instrument(strings: usize) -> Built<InstrumentAssignment> {
    let standard = Tuning::standard_guitar();
    let low_strings = [
        pitch(Step::B, 0, 1)?,
        pitch(Step::F, 1, 1)?,
        pitch(Step::C, 1, 1)?,
    ];
    let tuning = Tuning::new(
        standard
            .open_strings()
            .iter()
            .copied()
            .chain(low_strings)
            .take(strings),
    )?;
    let instrument = FrettedInstrument::electric_guitar(
        tuning,
        ELECTRIC_HIGHEST_FRET,
        Capo::NONE,
        Transposition::OCTAVE_DOWN,
    )?;
    Ok(InstrumentAssignment::Fretted(instrument))
}

/// A standard six-string guitar in 4/4, with 22 frets and no capo. The key has
/// so many sharps, or flats below zero. Empty, or with a riff that repeats every four bars.
pub(crate) fn guitar(bars: usize, sharps: i8, riff: bool) -> Built<Project> {
    let instrument = InstrumentAssignment::standard_guitar(Capo::NONE)?;
    let key = KeySignature::new(sharps)?;
    let blank = blank(bars, instrument, &[(Clef::TrebleOctaveDown, Some(key))])?;
    if !riff {
        return Ok(blank);
    }
    let staff = staff_id(0)?;
    let mut commands = Vec::new();
    for bar in 0..bars {
        // String, fret, onset in eighths and value. A second stop at the same
        // onset joins the chord.
        let notes: &[(u8, u8, i64, NoteValue)] = match bar % 4 {
            0 => &[
                (6, 3, 0, NoteValue::Eighth),
                (5, 2, 1, NoteValue::Eighth),
                (4, 0, 2, NoteValue::Eighth),
                (3, 0, 3, NoteValue::Eighth),
                (2, 0, 4, NoteValue::Quarter),
                (1, 3, 4, NoteValue::Quarter),
            ],
            1 => &[
                (5, 3, 0, NoteValue::Quarter),
                (4, 2, 2, NoteValue::Eighth),
                (3, 0, 3, NoteValue::Eighth),
                (2, 1, 4, NoteValue::Half),
                (1, 0, 4, NoteValue::Half),
            ],
            2 => &[
                (6, 0, 0, NoteValue::Eighth),
                (5, 2, 1, NoteValue::Eighth),
                (4, 2, 2, NoteValue::Quarter),
                (2, 3, 4, NoteValue::Eighth),
                (2, 0, 5, NoteValue::Eighth),
                (3, 2, 6, NoteValue::Quarter),
            ],
            _ => &[
                (4, 0, 0, NoteValue::Quarter),
                (3, 2, 2, NoteValue::Quarter),
                (2, 3, 4, NoteValue::Quarter),
                (1, 2, 4, NoteValue::Quarter),
            ],
        };
        let mut last = None;
        for &(string, fret, eighth, value) in notes {
            let input = NoteInput::Fret {
                fingering: Fingering::new(StringNumber::new(string)?, Fret::new(fret)),
                key,
            };
            enter(&mut commands, &mut last, (staff, bar, eighth), value, input)?;
        }
        if bar % 4 == 0 {
            commands.push(Command::InsertRest {
                voice: VoiceSlot::new(staff, VoiceNumber::new(1)?),
                position: position(bar, 6)?,
                value: WrittenValue::new(NoteValue::Quarter, 0)?,
            });
        }
    }
    play(blank, commands)
}

/// Two separately editable guitars share a simple open-string exercise.
fn guitar_duo() -> Built<Project> {
    let instrument = InstrumentAssignment::standard_guitar(Capo::NONE)?;
    let key = KeySignature::new(1)?;
    let staves = [(Clef::TrebleOctaveDown, Some(key))];
    let blank = blank_score(
        20,
        [
            blank_part(0, 0, instrument.clone(), &staves)?,
            blank_part(1, 1, instrument, &staves)?,
        ],
    )?;
    let (first, second) = (staff_id(0)?, staff_id(1)?);
    let open_e = NoteInput::Fret {
        fingering: Fingering::new(StringNumber::new(1)?, Fret::new(0)),
        key,
    };
    let mut commands = Vec::new();
    let mut last = None;
    for (staff, eighth) in [(first, 0), (second, 0), (second, 2)] {
        enter(
            &mut commands,
            &mut last,
            (staff, 0, eighth),
            NoteValue::Quarter,
            open_e,
        )?;
    }
    play(blank, commands)
}

/// Two staves of one piano in D major.
fn piano() -> Built<Project> {
    let key = KeySignature::new(2)?;
    let blank = blank(
        4,
        InstrumentAssignment::piano(),
        &[(Clef::Treble, Some(key)), (Clef::Bass, Some(key))],
    )?;
    let (right, left) = (staff_id(0)?, staff_id(1)?);
    let quarter = NoteValue::Quarter;
    let half = NoteValue::Half;
    let notes = [
        (right, 0, 0, quarter, pitch(Step::D, 0, 5)?),
        (right, 0, 2, quarter, pitch(Step::F, 1, 5)?),
        (right, 0, 4, half, pitch(Step::A, 0, 5)?),
        (right, 1, 0, half, pitch(Step::E, 0, 5)?),
        (right, 1, 0, half, pitch(Step::C, 1, 5)?),
        (right, 1, 4, quarter, pitch(Step::B, 0, 4)?),
        (left, 0, 0, half, pitch(Step::D, 0, 3)?),
        (left, 0, 4, half, pitch(Step::A, 0, 2)?),
        (left, 1, 0, NoteValue::Whole, pitch(Step::A, 0, 2)?),
    ];
    let mut commands = Vec::new();
    let mut last = None;
    for (staff, bar, eighth, value, written) in notes {
        let input = NoteInput::Pitched { written };
        enter(&mut commands, &mut last, (staff, bar, eighth), value, input)?;
    }
    play(blank, commands)
}

/// A clarinet in B♭ that reads C major and sounds B♭ major.
fn clarinet() -> Built<Project> {
    let blank = blank(
        4,
        InstrumentAssignment::b_flat_clarinet(),
        &[(Clef::Treble, Some(no_sharps_or_flats()))],
    )?;
    let staff = staff_id(0)?;
    let quarter = NoteValue::Quarter;
    let notes = [
        (0, 0, quarter, pitch(Step::C, 0, 4)?),
        (0, 2, quarter, pitch(Step::E, 0, 4)?),
        (0, 4, NoteValue::Half, pitch(Step::G, 0, 4)?),
        (1, 0, quarter, pitch(Step::F, 1, 4)?),
        (1, 2, quarter, pitch(Step::B, 0, 4)?),
    ];
    let mut commands = Vec::new();
    let mut last = None;
    for (bar, eighth, value, written) in notes {
        let input = NoteInput::Pitched { written };
        enter(&mut commands, &mut last, (staff, bar, eighth), value, input)?;
    }
    play(blank, commands)
}

/// Kick, snare and hi-hat.
fn percussion() -> Built<Project> {
    let sounds = [("Kick", 36), ("Snare", 38), ("Hi-hat", 42)];
    let kit = PercussionKit::new(
        sounds
            .iter()
            .zip(1..)
            .map(|((name, midi), number)| {
                PercussionSound::new(PercussionSoundId::new(FIRST + number)?, *name, Some(*midi))
            })
            .collect::<Result<Vec<_>, _>>()?,
    )?;
    let blank = blank(
        4,
        InstrumentAssignment::percussion_kit(kit),
        &[(Clef::Percussion, None)],
    )?;
    let staff = staff_id(0)?;
    let mut commands = Vec::new();
    let mut last = None;
    for eighth in 0..8 {
        let mut hits = vec![3];
        match eighth {
            0 | 4 | 5 => hits.push(1),
            2 | 6 => hits.push(2),
            _ => {}
        }
        for sound in hits {
            let input = NoteInput::Percussion {
                sound: PercussionSoundId::new(FIRST + sound)?,
            };
            let at = (staff, 0, eighth);
            enter(&mut commands, &mut last, at, NoteValue::Eighth, input)?;
        }
    }
    play(blank, commands)
}

/// Adds a note, as a chord tone when the note before it has the same place.
fn enter(
    commands: &mut Vec<Command>,
    last: &mut Option<((StaffId, usize, i64), usize)>,
    at: (StaffId, usize, i64),
    value: NoteValue,
    input: NoteInput,
) -> Built<()> {
    let command = match *last {
        Some((place, index)) if place == at => Command::AddChordTone {
            event: EventRef::Inserted(index),
            input,
        },
        _ => {
            *last = Some((at, commands.len()));
            let (staff, bar, eighth) = at;
            Command::InsertNote {
                voice: VoiceSlot::new(staff, VoiceNumber::new(1)?),
                position: position(bar, eighth)?,
                value: WrittenValue::new(value, 0)?,
                input,
            }
        }
    };
    commands.push(command);
    Ok(())
}

/// Applies the commands and returns the music without their history.
fn play(blank: Project, commands: Vec<Command>) -> Built<Project> {
    let mut service = CommandService::open(blank, SessionId::new(1)?);
    let request = Request {
        project: service.snapshot().id(),
        session: service.session(),
        expected: service.revision(),
        operation: OperationId::new(1)?,
        action: Action::Edit {
            commands,
            playability: Playability::Require,
        },
    };
    service.submit(request)?;
    Ok(service.close())
}

/// One part with empty 4/4 bars. Each staff has a clef and maybe a key.
fn blank(
    bars: usize,
    instrument: InstrumentAssignment,
    staves: &[(Clef, Option<KeySignature>)],
) -> Built<Project> {
    blank_score(bars, [blank_part(0, 0, instrument, staves)?])
}

fn blank_part(
    index: u128,
    first_staff: usize,
    instrument: InstrumentAssignment,
    staves: &[(Clef, Option<KeySignature>)],
) -> Built<Part> {
    let staves = staves
        .iter()
        .enumerate()
        .map(|(index, (clef, key))| {
            let voice = Voice::new(VoiceNumber::new(1)?, [])?;
            let staff = Staff::new(staff_id(first_staff + index)?, [voice])?
                .with_clefs([ClefChange::new(position(0, 0)?, *clef)])?;
            Ok(match key {
                Some(key) => staff.with_key_changes([KeyChange::new(measure_id(0)?, *key)])?,
                None => staff,
            })
        })
        .collect::<Built<Vec<_>>>()?;
    Ok(Part::new(PartId::new(FIRST + index)?, instrument, staves)?)
}

fn blank_score(bars: usize, parts: impl IntoIterator<Item = Part>) -> Built<Project> {
    let meter = TimeSignature::new(4, 4)?;
    let measures = (0..bars)
        .map(|bar| Ok(Measure::with_time_signature(measure_id(bar)?, meter)))
        .collect::<Built<Vec<_>>>()?;
    Ok(Project::new(
        ProjectId::new(FIRST)?,
        Timeline::new(measures)?,
        Some(Score::new(parts)?),
    )?)
}

fn measure_id(bar: usize) -> Built<MeasureId> {
    Ok(MeasureId::new(FIRST + bar as u128)?)
}

fn staff_id(index: usize) -> Built<StaffId> {
    Ok(StaffId::new(FIRST + index as u128)?)
}

fn position(bar: usize, eighth: i64) -> Built<MeasurePosition> {
    let onset = LocalOffset::new(Rational::new(eighth, 2)?)?;
    Ok(MeasurePosition::new(measure_id(bar)?, onset))
}

fn pitch(step: Step, alteration: i8, octave: i8) -> Built<SpelledPitch> {
    let alteration = if alteration == 1 {
        Alteration::Sharp
    } else {
        Alteration::Natural
    };
    Ok(SpelledPitch::new(step, alteration, octave)?)
}
