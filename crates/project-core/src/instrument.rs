//! Fretted instrument setup and the chosen stop of a fretted note.
//!
//! A fretted note stores its chosen string and fret separately from its
//! spelled sounding pitch. The tuning and capo of its instrument relate the
//! two. For an ordinary note the stopped pitch should equal the sounding
//! pitch. Harmonics, bends and dead notes will break that equality on purpose,
//! so the model never derives the sounding pitch from the stop alone.

use std::fmt;
use std::num::NonZeroU8;
use std::sync::Arc;

use crate::pitch::Transposition;
use crate::{Alteration, SpelledPitch, Step, ValueError};

/// A string of a fretted instrument.
///
/// Strings are numbered from 1, the highest full-length string. Zero is not a
/// string, and this type cannot hold it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct StringNumber(NonZeroU8);

impl StringNumber {
    /// Creates a string number, rejecting 0 with
    /// [`ValueError::ZeroStringNumber`].
    pub const fn new(number: u8) -> Result<Self, ValueError> {
        match NonZeroU8::new(number) {
            Some(number) => Ok(Self(number)),
            None => Err(ValueError::ZeroStringNumber),
        }
    }

    /// Returns the string number, starting at 1.
    pub fn get(self) -> u8 {
        self.0.get()
    }
}

/// A fret counted from the capo, or from the nut without a capo.
///
/// Fret 0 is the open string, or the capo position when a capo is on. The
/// part's [`InstrumentAssignment`] limits the highest fret.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Fret(u8);

impl Fret {
    /// The open string, or the capo position.
    pub const OPEN: Self = Self(0);

    /// Creates a fret number.
    pub const fn new(fret: u8) -> Self {
        Self(fret)
    }

    /// Returns the fret number.
    pub fn get(self) -> u8 {
        self.0
    }
}

/// A capo position, given as the fret it clamps. Fret 0 means no capo.
///
/// The capo raises every string by its fret number.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Capo(u8);

impl Capo {
    /// No capo.
    pub const NONE: Self = Self(0);

    /// Creates a capo clamped at the given fret.
    pub const fn at_fret(fret: u8) -> Self {
        Self(fret)
    }

    /// Returns the fret the capo clamps, or 0 without a capo.
    pub fn fret(self) -> u8 {
        self.0
    }
}

/// The chosen stop of a fretted note: which string, and which fret on it.
///
/// This is the string and fret position, not which finger of the hand plays
/// it. It is stored separately from the sounding pitch.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Fingering {
    string: StringNumber,
    fret: Fret,
}

impl Fingering {
    /// Combines a string and a fret.
    pub fn new(string: StringNumber, fret: Fret) -> Self {
        Self { string, fret }
    }

    /// Returns the chosen string.
    pub fn string(self) -> StringNumber {
        self.string
    }

    /// Returns the chosen fret.
    pub fn fret(self) -> Fret {
        self.fret
    }
}

/// How many strings a rejected tuning holds.
///
/// [`Tuning::new`] reads at most one string past the limit, so it may not see
/// the whole input. The count is [`StringCount::Exactly`] when the size hint
/// of the unread input fixes its length and the total fits in a `usize`, and
/// [`StringCount::AtLeast`], a lower bound, otherwise.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum StringCount {
    /// The input holds exactly this many strings.
    Exactly(usize),
    /// The input holds at least this many strings.
    AtLeast(usize),
}

impl fmt::Display for StringCount {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exactly(count) => write!(formatter, "exactly {count}"),
            Self::AtLeast(count) => write!(formatter, "at least {count}"),
        }
    }
}

/// The most strings that a [`StringNumber`] can address.
const MAX_STRINGS: usize = u8::MAX as usize;

/// Counts an input from the strings already read and the size hint of the
/// rest. The count is exact only when the rest declares its exact length.
fn string_count(read: usize, (lower, upper): (usize, Option<usize>)) -> StringCount {
    match read.checked_add(lower) {
        Some(total) if upper == Some(lower) => StringCount::Exactly(total),
        Some(total) => StringCount::AtLeast(total),
        None => StringCount::AtLeast(usize::MAX),
    }
}

/// The sounding pitches of the open strings, starting with string 1.
///
/// String numbers are positions in this list, so an alternative tuning such
/// as drop D changes the pitch of string 6 but never renumbers a string.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tuning {
    open_strings: Arc<[SpelledPitch]>,
}

impl Tuning {
    /// Creates a tuning from the open-string pitches, string 1 first.
    ///
    /// Returns [`ValueError::EmptyTuning`] without strings and
    /// [`ValueError::TooManyStrings`] for more strings than a
    /// [`StringNumber`] can address.
    ///
    /// The input is checked before anything is allocated for it. An input
    /// whose size hint already promises more than 255 strings, such as an
    /// endless [`std::iter::repeat`], is rejected without being read. Any
    /// other input is read up to the first string past the limit and never
    /// further, so an endless input that hides its length costs at most 256
    /// reads. [`StringCount`] says whether the reported count is exact. A
    /// size hint that breaks the iterator contract can cause a spurious
    /// rejection or a wrong count, but never more than 255 accepted strings
    /// or a read past the 256th.
    pub fn new(open_strings: impl IntoIterator<Item = SpelledPitch>) -> Result<Self, ValueError> {
        let mut open_strings = open_strings.into_iter();
        let declared = open_strings.size_hint();
        if declared.0 > MAX_STRINGS {
            return Err(ValueError::TooManyStrings(string_count(0, declared)));
        }
        // Taking one string past the limit tells a full tuning from an
        // excessive one without draining the rest of the input.
        let read: Vec<SpelledPitch> = open_strings.by_ref().take(MAX_STRINGS + 1).collect();
        if read.len() > MAX_STRINGS {
            let count = string_count(read.len(), open_strings.size_hint());
            return Err(ValueError::TooManyStrings(count));
        }
        if read.is_empty() {
            return Err(ValueError::EmptyTuning);
        }
        Ok(Self {
            open_strings: read.into(),
        })
    }

    /// Six-string guitar in standard tuning: E4, B3, G3, D3, A2, E2.
    pub fn standard_guitar() -> Self {
        Self {
            open_strings: Arc::new(STANDARD_GUITAR),
        }
    }

    /// Returns the open-string pitches, string 1 first.
    pub fn open_strings(&self) -> &[SpelledPitch] {
        &self.open_strings
    }

    /// Returns the open pitch of a string, or `None` when the instrument does
    /// not have that string.
    pub(crate) fn open_string(&self, string: StringNumber) -> Option<SpelledPitch> {
        // String numbers start at 1, so the index cannot underflow.
        let index = usize::from(string.get()) - 1;
        self.open_strings.get(index).copied()
    }
}

/// What a part plays: tuning, frets, capo and written transposition.
///
/// The assignment owns every rule that relates a string and fret to a pitch:
/// the open-string tuning, the capo and the highest fret. Frets are counted
/// from the capo, so the physical fret is the capo plus the relative fret. It
/// may not exceed the highest physical fret, counted from the nut.
///
/// One initial assignment covers the whole part. When the instrument, tuning
/// or capo change inside a part, lookups will take the position of the note.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstrumentAssignment {
    tuning: Tuning,
    highest_fret: Fret,
    capo: Capo,
    transposition: Transposition,
}

/// The highest fret of [`InstrumentAssignment::standard_guitar`].
const STANDARD_GUITAR_HIGHEST_FRET: Fret = Fret::new(22);

impl InstrumentAssignment {
    /// A guitar-family instrument written an octave above its sounding pitch.
    ///
    /// `highest_fret` is the highest physical fret, counted from the nut.
    /// Returns [`ValueError::CapoBeyondFretboard`] when the capo clamps a
    /// higher fret.
    pub fn guitar(tuning: Tuning, highest_fret: Fret, capo: Capo) -> Result<Self, ValueError> {
        if capo.fret() > highest_fret.get() {
            return Err(ValueError::CapoBeyondFretboard { capo, highest_fret });
        }
        Ok(Self {
            tuning,
            highest_fret,
            capo,
            transposition: Transposition::OCTAVE_DOWN,
        })
    }

    /// A six-string, 22-fret guitar in standard tuning, written an octave
    /// above its sounding pitch.
    ///
    /// Returns [`ValueError::CapoBeyondFretboard`] for a capo above fret 22.
    pub fn standard_guitar(capo: Capo) -> Result<Self, ValueError> {
        Self::guitar(
            Tuning::standard_guitar(),
            STANDARD_GUITAR_HIGHEST_FRET,
            capo,
        )
    }

    /// Returns the open-string tuning.
    pub fn tuning(&self) -> &Tuning {
        &self.tuning
    }

    /// Returns the capo position.
    pub fn capo(&self) -> Capo {
        self.capo
    }

    /// Returns the highest physical fret, counted from the nut.
    pub fn highest_fret(&self) -> Fret {
        self.highest_fret
    }

    /// Reports whether the capo plus the relative fret stays within the
    /// fretboard. The sum is widened, so it cannot overflow.
    pub(crate) fn fits_fretboard(&self, fret: Fret) -> bool {
        u16::from(self.capo.fret()) + u16::from(fret.get()) <= u16::from(self.highest_fret.get())
    }

    /// Derives the written pitch of a sounding pitch.
    ///
    /// Returns `None` when the transposed pitch cannot be spelled within a
    /// double sharp or flat, or lies outside MIDI 0 to 127.
    pub(crate) fn written_pitch(&self, sounding: SpelledPitch) -> Option<SpelledPitch> {
        self.transposition.written_from_sounding(sounding)
    }

    /// Derives the sounding pitch of a written pitch, keeping its spelling.
    ///
    /// Returns `None` when the sounding pitch cannot be spelled within a
    /// double sharp or flat, or lies outside MIDI 0 to 127.
    pub(crate) fn sounding_pitch(&self, written: SpelledPitch) -> Option<SpelledPitch> {
        self.transposition.sounding_from_written(written)
    }

    /// Returns the MIDI-style number that every spelling of the written pitch
    /// shares. It may lie outside 0 to 127.
    pub(crate) fn written_pitch_number(&self, sounding: SpelledPitch) -> i32 {
        self.transposition.written_number(sounding)
    }

    /// Returns the MIDI-style number of the pitch that a string and fret stop:
    /// the open string raised by the capo and the fret.
    ///
    /// The number may exceed 127 for a high fret. Returns `None` when the
    /// instrument does not have the string.
    pub(crate) fn stopped_pitch_number(&self, fingering: Fingering) -> Option<u16> {
        let open = self.tuning.open_string(fingering.string())?;
        Some(
            u16::from(open.midi())
                + u16::from(self.capo.fret())
                + u16::from(fingering.fret().get()),
        )
    }

    /// Returns the relative fret at which a string stops a MIDI note, or
    /// `None` when the string is missing, lies above the note, or would need
    /// a fret past the fretboard.
    pub(crate) fn fret_for(&self, string: StringNumber, midi: u8) -> Option<Fret> {
        let open = self.tuning.open_string(string)?;
        let above_capo = i16::from(midi) - i16::from(open.midi()) - i16::from(self.capo.fret());
        let fret = Fret::new(u8::try_from(above_capo).ok()?);
        self.fits_fretboard(fret).then_some(fret)
    }

    /// Returns every string and fret that stops a MIDI note within the
    /// fretboard, string 1 first.
    pub(crate) fn fingerings_for(&self, midi: u8) -> Vec<Fingering> {
        (1..=u8::MAX)
            .take(self.tuning.open_strings().len())
            .filter_map(|number| {
                let string = StringNumber::new(number).ok()?;
                let fret = self.fret_for(string, midi)?;
                Some(Fingering::new(string, fret))
            })
            .collect()
    }
}

const STANDARD_GUITAR: [SpelledPitch; 6] = [
    natural(Step::E, 4),
    natural(Step::B, 3),
    natural(Step::G, 3),
    natural(Step::D, 3),
    natural(Step::A, 2),
    natural(Step::E, 2),
];

/// Builds a natural pitch for a constant.
///
/// Only constants call this function, so it runs during compilation. An
/// out-of-range constant would stop the build rather than panic at run time.
const fn natural(step: Step, octave: i8) -> SpelledPitch {
    match SpelledPitch::new(step, Alteration::Natural, octave) {
        Ok(pitch) => pitch,
        Err(_) => panic!("constant pitch lies outside MIDI 0 to 127"),
    }
}
