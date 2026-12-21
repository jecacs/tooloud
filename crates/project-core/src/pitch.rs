//! Spelled pitch and written transposition.
//!
//! A note stores its spelled sounding pitch. Its MIDI number and its written
//! pitch are derived from that spelling, so a note never keeps a second,
//! independently editable pitch.

use crate::{KeySignature, ValueError};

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
    /// Every step, from C to B.
    pub(crate) const ALL: [Self; 7] = [
        Self::C,
        Self::D,
        Self::E,
        Self::F,
        Self::G,
        Self::A,
        Self::B,
    ];

    /// Returns the position of the step in its octave, from C = 0 to B = 6.
    const fn index(self) -> i32 {
        match self {
            Self::C => 0,
            Self::D => 1,
            Self::E => 2,
            Self::F => 3,
            Self::G => 4,
            Self::A => 5,
            Self::B => 6,
        }
    }

    /// Returns the step at a position from 0 to 6.
    const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::C),
            1 => Some(Self::D),
            2 => Some(Self::E),
            3 => Some(Self::F),
            4 => Some(Self::G),
            5 => Some(Self::A),
            6 => Some(Self::B),
            _ => None,
        }
    }

    /// Returns the semitones of the natural step above C in the same octave.
    pub(crate) const fn semitones(self) -> i32 {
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
    pub(crate) const fn semitones(self) -> i32 {
        match self {
            Self::DoubleFlat => -2,
            Self::Flat => -1,
            Self::Natural => 0,
            Self::Sharp => 1,
            Self::DoubleSharp => 2,
        }
    }

    /// Returns the alteration for -2 to 2 semitones.
    const fn from_semitones(semitones: i32) -> Option<Self> {
        match semitones {
            -2 => Some(Self::DoubleFlat),
            -1 => Some(Self::Flat),
            0 => Some(Self::Natural),
            1 => Some(Self::Sharp),
            2 => Some(Self::DoubleSharp),
            _ => None,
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

    /// Spells a MIDI note number with a given step and alteration.
    ///
    /// The octave follows from the number, so B♯3 and C4 both name MIDI 60.
    /// Returns `None` when the step and alteration do not name the pitch class
    /// of `midi`, or when the result would leave MIDI 0 to 127.
    pub(crate) fn from_midi(step: Step, alteration: Alteration, midi: u8) -> Option<Self> {
        let above_c_minus_one = i32::from(midi) - step.semitones() - alteration.semitones();
        if above_c_minus_one.rem_euclid(12) != 0 {
            return None;
        }
        let octave = i8::try_from(above_c_minus_one.div_euclid(12) - 1).ok()?;
        Self::new(step, alteration, octave).ok()
    }

    /// Moves the pitch by diatonic steps and semitones.
    ///
    /// The diatonic movement chooses the new step and octave, and the
    /// chromatic movement the alteration needed to reach the target semitone.
    /// Returns `None` when that alteration exceeds a double sharp or flat, or
    /// the result lies outside MIDI 0 to 127.
    fn shifted(self, diatonic: i32, chromatic: i32) -> Option<Self> {
        let steps = i32::from(self.octave) * 7 + self.step.index() + diatonic;
        let octave = steps.div_euclid(7);
        let step = Step::from_index(steps.rem_euclid(7))?;
        let natural = (octave + 1) * 12 + step.semitones();
        let target = i32::from(self.midi) + chromatic;
        let alteration = Alteration::from_semitones(target - natural)?;
        Self::new(step, alteration, i8::try_from(octave).ok()?).ok()
    }
}

/// The interval from written to sounding pitch, in diatonic steps and semitones.
///
/// As in MusicXML, the interval is added to the written pitch to give the
/// sounding pitch. Guitar music is written an octave above its sound, so its
/// interval is seven steps and twelve semitones down. Counting steps as well
/// as semitones keeps the spelling: a B-flat instrument writes sounding A♯3 as
/// B♯3, never as C4. A semitone count alone would lose that distinction.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Transposition {
    diatonic: i8,
    chromatic: i8,
}

impl Transposition {
    /// Sounds as written (piano, violin, flute, concert pitch).
    pub const CONCERT: Self = Self::new(0, 0);
    /// Sounds an octave below the written pitch, as guitar and bass guitar do.
    pub const OCTAVE_DOWN: Self = Self::new(-7, -12);
    /// Sounds an octave above the written pitch, as piccolo does.
    pub const OCTAVE_UP: Self = Self::new(7, 12);
    /// Sounds a major second below the written pitch, as B♭ clarinet and B♭ trumpet do.
    pub const B_FLAT: Self = Self::new(-1, -2);
    /// Sounds a perfect fifth below the written pitch, as horn in F does.
    pub const F_HORN: Self = Self::new(-4, -7);
    /// Sounds a major sixth below the written pitch, as E♭ alto saxophone does.
    pub const E_FLAT_ALTO: Self = Self::new(-5, -9);

    /// Creates an interval of `diatonic` steps and `chromatic` semitones from
    /// written to sounding pitch.
    pub const fn new(diatonic: i8, chromatic: i8) -> Self {
        Self {
            diatonic,
            chromatic,
        }
    }

    /// Returns the diatonic steps from written to sounding pitch.
    pub const fn diatonic(self) -> i8 {
        self.diatonic
    }

    /// Returns the chromatic semitones from written to sounding pitch.
    pub const fn chromatic(self) -> i8 {
        self.chromatic
    }

    /// Returns the change in circle-of-fifths key signature from written to
    /// sounding pitch (`7 * chromatic - 12 * diatonic`).
    ///
    /// For concert pitch and octave transpositions this is 0. For B♭
    /// instruments `(-1, -2)` it is `-2` (a written key of C sounds B♭, two
    /// flats).
    pub const fn fifths_written_to_sounding(self) -> i32 {
        7 * (self.chromatic as i32) - 12 * (self.diatonic as i32)
    }

    /// Converts a concert key signature to the corresponding written key
    /// signature for this instrument, or `None` if it falls outside `-7..=7`
    /// fifths.
    pub fn written_key(self, concert: KeySignature) -> Option<KeySignature> {
        let fifths = i32::from(concert.fifths()) - self.fifths_written_to_sounding();
        i8::try_from(fifths)
            .ok()
            .and_then(|f| KeySignature::new(f).ok())
    }

    /// Converts a written key signature of this instrument to the
    /// corresponding concert key signature, or `None` if it falls outside
    /// `-7..=7` fifths.
    pub fn concert_key(self, written: KeySignature) -> Option<KeySignature> {
        let fifths = i32::from(written.fifths()) + self.fifths_written_to_sounding();
        i8::try_from(fifths)
            .ok()
            .and_then(|f| KeySignature::new(f).ok())
    }

    /// Derives the written pitch of a sounding pitch.
    ///
    /// Returns `None` when the written pitch would need more than a double
    /// sharp or flat, or would lie outside MIDI 0 to 127.
    pub fn written_from_sounding(self, sounding: SpelledPitch) -> Option<SpelledPitch> {
        sounding.shifted(-i32::from(self.diatonic), -i32::from(self.chromatic))
    }

    /// Derives the sounding pitch of a written pitch, keeping its spelling.
    ///
    /// This inverts [`Self::written_from_sounding`] step for step. Returns
    /// `None` when the sounding pitch would need more than a double sharp or
    /// flat, or would lie outside MIDI 0 to 127.
    pub fn sounding_from_written(self, written: SpelledPitch) -> Option<SpelledPitch> {
        written.shifted(i32::from(self.diatonic), i32::from(self.chromatic))
    }

    /// Returns the MIDI-style number of the written pitch, which may lie
    /// outside 0 to 127. Every spelling of the written pitch has this number.
    pub(crate) fn written_number(self, sounding: SpelledPitch) -> i32 {
        i32::from(sounding.midi()) - i32::from(self.chromatic)
    }
}

#[cfg(test)]
mod tests {
    use super::{Alteration, SpelledPitch, Step, Transposition};
    use Alteration::{DoubleSharp, Flat, Natural, Sharp};

    /// B-flat instruments sound a major second below the written pitch.
    const B_FLAT: Transposition = Transposition::new(-1, -2);
    /// Horn in F sounds a perfect fifth below the written pitch.
    const HORN_IN_F: Transposition = Transposition::new(-4, -7);

    fn p(step: Step, alteration: Alteration, octave: i8) -> SpelledPitch {
        SpelledPitch::new(step, alteration, octave).expect("valid test pitch")
    }

    #[test]
    fn guitar_is_written_an_octave_above_its_sounding_pitch() {
        let cases = [
            (p(Step::E, Natural, 4), p(Step::E, Natural, 5)),
            (p(Step::F, Sharp, 4), p(Step::F, Sharp, 5)),
            (p(Step::B, Flat, 2), p(Step::B, Flat, 3)),
            (p(Step::C, Sharp, 4), p(Step::C, Sharp, 5)),
            (p(Step::D, Flat, 4), p(Step::D, Flat, 5)),
        ];
        for (sounding, written) in cases {
            assert_eq!(
                Transposition::OCTAVE_DOWN.written_from_sounding(sounding),
                Some(written)
            );
        }
    }

    #[test]
    fn diatonic_transposition_keeps_the_spelling() {
        let cases = [
            (B_FLAT, p(Step::C, Natural, 4), p(Step::D, Natural, 4)),
            (B_FLAT, p(Step::B, Flat, 3), p(Step::C, Natural, 4)),
            (B_FLAT, p(Step::A, Sharp, 3), p(Step::B, Sharp, 3)),
            (B_FLAT, p(Step::E, Flat, 4), p(Step::F, Natural, 4)),
            (HORN_IN_F, p(Step::C, Natural, 4), p(Step::G, Natural, 4)),
            (HORN_IN_F, p(Step::B, Flat, 3), p(Step::F, Natural, 4)),
        ];
        for (transposition, sounding, written) in cases {
            assert_eq!(
                transposition.written_from_sounding(sounding),
                Some(written),
                "{transposition:?} {sounding:?}"
            );
        }
    }

    #[test]
    fn unrepresentable_written_pitches_are_reported() {
        // E double sharp written a major second higher needs F triple sharp.
        assert_eq!(
            B_FLAT.written_from_sounding(p(Step::E, DoubleSharp, 4)),
            None
        );
        // G9 is MIDI 127, so G10 lies beyond the MIDI range.
        assert_eq!(
            Transposition::OCTAVE_DOWN.written_from_sounding(p(Step::G, Natural, 9)),
            None
        );
    }

    #[test]
    fn written_pitches_transpose_back_to_their_sounding_spelling() {
        let cases = [
            (
                Transposition::OCTAVE_DOWN,
                p(Step::E, Natural, 5),
                p(Step::E, Natural, 4),
            ),
            (
                Transposition::OCTAVE_DOWN,
                p(Step::F, Sharp, 5),
                p(Step::F, Sharp, 4),
            ),
            (
                Transposition::OCTAVE_DOWN,
                p(Step::G, Flat, 5),
                p(Step::G, Flat, 4),
            ),
            (B_FLAT, p(Step::D, Natural, 4), p(Step::C, Natural, 4)),
            (B_FLAT, p(Step::B, Sharp, 3), p(Step::A, Sharp, 3)),
            (HORN_IN_F, p(Step::G, Natural, 4), p(Step::C, Natural, 4)),
        ];
        for (transposition, written, sounding) in cases {
            assert_eq!(
                transposition.sounding_from_written(written),
                Some(sounding),
                "{transposition:?} {written:?}"
            );
        }
        // Written C-1 is MIDI 0. Guitar would sound an octave below it.
        assert_eq!(
            Transposition::OCTAVE_DOWN.sounding_from_written(p(Step::C, Natural, -1)),
            None
        );
    }
}
