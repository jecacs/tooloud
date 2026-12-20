//! Spelled pitch.
//!
//! A note stores its spelled sounding pitch. Its MIDI number and its written
//! pitch are derived from that spelling, so a note never keeps a second,
//! independently editable pitch.

use crate::ValueError;

/// A diatonic step name.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Step {
    /// C, the first step of the octave.
    C,
    /// D.
    D,
    /// E.
    E,
    /// F.
    F,
    /// G.
    G,
    /// A.
    A,
    /// B, the last step of the octave.
    B,
}

impl Step {
    /// Returns the semitones of the natural step above C in the same octave.
    const fn semitones(self) -> i32 {
        match self {
            Self::C => 0,
            Self::D => 2,
            Self::E => 4,
            Self::F => 5,
            Self::G => 7,
            Self::A => 9,
            Self::B => 11,
        }
    }
}

/// A chromatic alteration of a step, from double flat to double sharp.
///
/// The alteration is part of the pitch, whether or not the score displays an
/// accidental for it. F♯ in G major has a sharp alteration without a printed
/// accidental.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Alteration {
    /// Two semitones down.
    DoubleFlat,
    /// One semitone down.
    Flat,
    /// No alteration.
    Natural,
    /// One semitone up.
    Sharp,
    /// Two semitones up.
    DoubleSharp,
}

impl Alteration {
    /// Returns the alteration in semitones.
    const fn semitones(self) -> i32 {
        match self {
            Self::DoubleFlat => -2,
            Self::Flat => -1,
            Self::Natural => 0,
            Self::Sharp => 1,
            Self::DoubleSharp => 2,
        }
    }
}

/// A pitch with its spelling: step, alteration and octave.
///
/// Octaves follow scientific pitch notation, in which middle C is C4 and MIDI
/// note 60. The spelling is part of the value, so C♯4 and D♭4 are different
/// pitches with the same MIDI number. A pitch must map to MIDI 0 to 127, that
/// is C-1 to G9. Even near those ends, a spelling such as C♭-1 that leaves the
/// range is rejected.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SpelledPitch {
    step: Step,
    alteration: Alteration,
    octave: i8,
    // Computed once from the spelling during construction. It is never set
    // independently, so the spelling stays the only source of the pitch.
    midi: u8,
}

impl SpelledPitch {
    /// Creates a spelled pitch.
    ///
    /// Returns [`ValueError::PitchOutOfRange`] when the pitch lies outside
    /// MIDI 0 to 127.
    pub const fn new(step: Step, alteration: Alteration, octave: i8) -> Result<Self, ValueError> {
        // Widening i8 to i32 is lossless, so no octave can overflow here.
        let number = (octave as i32 + 1) * 12 + step.semitones() + alteration.semitones();
        if number < 0 || number > 127 {
            return Err(ValueError::PitchOutOfRange {
                step,
                alteration,
                octave,
            });
        }
        Ok(Self {
            step,
            alteration,
            octave,
            // The range check above makes this conversion lossless.
            midi: number as u8,
        })
    }

    /// Returns the step name.
    pub fn step(self) -> Step {
        self.step
    }

    /// Returns the alteration.
    pub fn alteration(self) -> Alteration {
        self.alteration
    }

    /// Returns the octave in scientific pitch notation.
    pub fn octave(self) -> i8 {
        self.octave
    }

    /// Returns the MIDI note number, from 0 to 127.
    pub fn midi(self) -> u8 {
        self.midi
    }
}
