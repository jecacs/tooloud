//! Fretted instrument setup and the chosen stop of a fretted note.
//!
//! A fretted note stores its chosen string and fret separately from its
//! spelled sounding pitch. The tuning and capo of its instrument relate the
//! two. For an ordinary note the stopped pitch should equal the sounding
//! pitch. Harmonics, bends and dead notes will break that equality on purpose,
//! so the model never derives the sounding pitch from the stop alone.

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
/// instrument definition will limit the highest fret.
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

/// The sounding pitches of the open strings, starting with string 1.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tuning {
    open_strings: Arc<[SpelledPitch]>,
}

impl Tuning {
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
}

/// What a part plays: tuning, capo and written transposition.
///
/// M0.1 has one initial assignment that covers the whole part. When the
/// instrument, tuning or capo change inside a part, lookups will take the
/// position of the note.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstrumentAssignment {
    tuning: Tuning,
    capo: Capo,
    transposition: Transposition,
}

impl InstrumentAssignment {
    /// A six-string guitar in standard tuning, written an octave above its
    /// sounding pitch.
    pub fn standard_guitar(capo: Capo) -> Self {
        Self {
            tuning: Tuning::standard_guitar(),
            capo,
            transposition: Transposition::OCTAVE_DOWN,
        }
    }

    /// Returns the open-string tuning.
    pub fn tuning(&self) -> &Tuning {
        &self.tuning
    }

    /// Returns the capo position.
    pub fn capo(&self) -> Capo {
        self.capo
    }

    /// Derives the written pitch of a sounding pitch.
    ///
    /// Returns `None` when the transposed pitch cannot be spelled within a
    /// double sharp or flat, or lies outside MIDI 0 to 127.
    pub(crate) fn written_pitch(&self, sounding: SpelledPitch) -> Option<SpelledPitch> {
        self.transposition.written_from_sounding(sounding)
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
