//! The spelling policy for pitches chosen by number, such as a new fret.
//!
//! A fret determines a semitone, not a spelling: open string 1 at fret 2
//! sounds MIDI 66, which can be written F♯ or G♭. Every edit that creates a
//! pitch from a number spells it here, so the rule has one implementation.

use crate::{Alteration, SpelledPitch, Step, ValueError};

/// A key signature, counted in fifths: sharps positive, flats negative.
///
/// G major and E minor have one sharp, `1`. F major has one flat, `-1`. The
/// key signature guides pitches chosen by number. The caller passes the
/// key in effect at the note. The policy spells sounding pitches, so this
/// is the concert key. For guitar, written an octave above its sound, the
/// concert key and the written key are the same.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct KeySignature {
    fifths: i8,
}

impl KeySignature {
    /// Creates a key signature from -7 (seven flats) to 7 (seven sharps).
    ///
    /// Returns [`ValueError::KeySignatureOutOfRange`] otherwise.
    pub fn new(fifths: i8) -> Result<Self, ValueError> {
        if (-7..=7).contains(&fifths) {
            Ok(Self { fifths })
        } else {
            Err(ValueError::KeySignatureOutOfRange(fifths))
        }
    }

    /// Returns the number of sharps, or minus the number of flats.
    pub fn fifths(self) -> i8 {
        self.fifths
    }

    /// Spells a MIDI note number deterministically.
    ///
    /// A pitch of the key's scale takes the key's spelling, so F♯ in G major
    /// and E♯ in C♯ major. A chromatic pitch can use the relative minor's
    /// raised seventh when it takes at most a single accidental. Other
    /// chromatic pitches keep the signature's ordinary sharp or flat
    /// preference. Returns `None` above MIDI 127.
    pub fn spell(self, midi: u8) -> Option<SpelledPitch> {
        let pitch_class = i32::from(midi).rem_euclid(12);
        let (step, alteration) = self
            .scale_spelling(pitch_class)
            .or_else(|| self.raised_seventh(pitch_class))
            .unwrap_or_else(|| self.chromatic_spelling(pitch_class));
        SpelledPitch::from_midi(step, alteration, midi)
    }

    /// Returns the step and alteration of the key's scale degree with this
    /// pitch class, if the scale has one.
    fn scale_spelling(self, pitch_class: i32) -> Option<(Step, Alteration)> {
        Step::ALL
            .into_iter()
            .map(|step| (step, self.alteration_of(step)))
            .find(|(step, alteration)| {
                (step.semitones() + alteration.semitones()).rem_euclid(12) == pitch_class
            })
    }

    fn raised_seventh(self, pitch_class: i32) -> Option<(Step, Alteration)> {
        let degree = (4 + 4 * i32::from(self.fifths)).rem_euclid(7);
        let step = Step::ALL[degree as usize];
        let alteration = match self.alteration_of(step) {
            Alteration::Flat => Alteration::Natural,
            Alteration::Natural => Alteration::Sharp,
            _ => return None,
        };
        ((step.semitones() + alteration.semitones()).rem_euclid(12) == pitch_class)
            .then_some((step, alteration))
    }

    /// Returns the alteration that the signature gives a step.
    pub fn alteration_of(self, step: Step) -> Alteration {
        const SHARPS: [Step; 7] = [
            Step::F,
            Step::C,
            Step::G,
            Step::D,
            Step::A,
            Step::E,
            Step::B,
        ];
        const FLATS: [Step; 7] = [
            Step::B,
            Step::E,
            Step::A,
            Step::D,
            Step::G,
            Step::C,
            Step::F,
        ];
        let count = usize::from(self.fifths.unsigned_abs());
        if self.fifths > 0 && SHARPS[..count].contains(&step) {
            Alteration::Sharp
        } else if self.fifths < 0 && FLATS[..count].contains(&step) {
            Alteration::Flat
        } else {
            Alteration::Natural
        }
    }

    /// Spells a pitch class outside the key's scale.
    fn chromatic_spelling(self, pitch_class: i32) -> (Step, Alteration) {
        use Alteration::{Flat, Natural, Sharp};
        let sharp = self.fifths >= 0;
        match pitch_class {
            0 => (Step::C, Natural),
            1 if sharp => (Step::C, Sharp),
            1 => (Step::D, Flat),
            2 => (Step::D, Natural),
            3 if sharp => (Step::D, Sharp),
            3 => (Step::E, Flat),
            4 => (Step::E, Natural),
            5 => (Step::F, Natural),
            6 if sharp => (Step::F, Sharp),
            6 => (Step::G, Flat),
            7 => (Step::G, Natural),
            8 if sharp => (Step::G, Sharp),
            8 => (Step::A, Flat),
            9 => (Step::A, Natural),
            10 if sharp => (Step::A, Sharp),
            10 => (Step::B, Flat),
            _ => (Step::B, Natural),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::KeySignature;
    use crate::{Alteration, SpelledPitch, Step, ValueError};
    use Alteration::{Flat, Natural, Sharp};

    fn p(step: Step, alteration: Alteration, octave: i8) -> SpelledPitch {
        SpelledPitch::new(step, alteration, octave).expect("valid test pitch")
    }

    fn key(fifths: i8) -> KeySignature {
        KeySignature::new(fifths).expect("valid test key")
    }

    /// Spells MIDI 60 to 71, the octave from middle C.
    fn middle_octave(key: KeySignature) -> Vec<SpelledPitch> {
        (60..=71)
            .map(|midi| key.spell(midi).expect("in range"))
            .collect()
    }

    #[test]
    fn g_major_spells_its_scale_and_raises_other_black_keys() {
        assert_eq!(
            middle_octave(key(1)),
            [
                p(Step::C, Natural, 4),
                p(Step::C, Sharp, 4),
                p(Step::D, Natural, 4),
                p(Step::D, Sharp, 4),
                p(Step::E, Natural, 4),
                p(Step::F, Natural, 4),
                p(Step::F, Sharp, 4),
                p(Step::G, Natural, 4),
                p(Step::G, Sharp, 4),
                p(Step::A, Natural, 4),
                p(Step::A, Sharp, 4),
                p(Step::B, Natural, 4),
            ]
        );
    }

    #[test]
    fn one_flat_keeps_scale_and_spells_the_raised_seventh_of_d_minor() {
        assert_eq!(
            middle_octave(key(-1)),
            [
                p(Step::C, Natural, 4),
                p(Step::C, Sharp, 4),
                p(Step::D, Natural, 4),
                p(Step::E, Flat, 4),
                p(Step::E, Natural, 4),
                p(Step::F, Natural, 4),
                p(Step::G, Flat, 4),
                p(Step::G, Natural, 4),
                p(Step::A, Flat, 4),
                p(Step::A, Natural, 4),
                p(Step::B, Flat, 4),
                p(Step::B, Natural, 4),
            ]
        );
    }

    #[test]
    fn two_flats_spell_the_raised_seventh_of_g_minor() {
        let spelled = middle_octave(key(-2));
        assert_eq!(spelled[6], p(Step::F, Sharp, 4));
        assert_eq!(spelled[7], p(Step::G, Natural, 4));
        assert_eq!(spelled[10], p(Step::B, Flat, 4));
    }

    #[test]
    fn c_major_uses_sharps_for_black_keys() {
        let spelled = middle_octave(key(0));

        assert_eq!(spelled[1], p(Step::C, Sharp, 4));
        assert_eq!(spelled[6], p(Step::F, Sharp, 4));
        assert_eq!(spelled[10], p(Step::A, Sharp, 4));
        assert_eq!(spelled[11], p(Step::B, Natural, 4));
    }

    #[test]
    fn extreme_keys_spell_scale_degrees_across_the_octave_boundary() {
        // C sharp major has B sharp and E sharp. B sharp 3 sounds as MIDI 60.
        let c_sharp_major = middle_octave(key(7));
        assert_eq!(c_sharp_major[0], p(Step::B, Sharp, 3));
        assert_eq!(c_sharp_major[4], p(Step::E, Natural, 4));
        assert_eq!(c_sharp_major[5], p(Step::E, Sharp, 4));
        assert_eq!(c_sharp_major[11], p(Step::B, Natural, 4));
        // C flat major has C flat and F flat. C flat 5 sounds as MIDI 71.
        let c_flat_major = middle_octave(key(-7));
        assert_eq!(c_flat_major[0], p(Step::C, Natural, 4));
        assert_eq!(c_flat_major[4], p(Step::F, Flat, 4));
        assert_eq!(c_flat_major[5], p(Step::F, Natural, 4));
        assert_eq!(c_flat_major[11], p(Step::C, Flat, 5));
    }

    #[test]
    fn every_key_keeps_every_midi_number() {
        for fifths in -7..=7 {
            let key = key(fifths);
            for midi in 0..=127 {
                let spelled = key.spell(midi).expect("every MIDI number has a spelling");
                assert_eq!(spelled.midi(), midi, "key {fifths}, MIDI {midi}");
            }
            assert_eq!(key.spell(128), None);
        }
        assert_eq!(key(7).spell(0), Some(p(Step::B, Sharp, -2)));
        assert_eq!(key(-7).spell(127), Some(p(Step::G, Natural, 9)));
    }

    #[test]
    fn each_further_key_adds_the_next_sharp_or_flat_in_fifths_order() {
        // The k-th sharp key adds the k-th sharp: F, C, G, D, A, E, B.
        let sharps = [
            p(Step::F, Sharp, 4),
            p(Step::C, Sharp, 4),
            p(Step::G, Sharp, 4),
            p(Step::D, Sharp, 4),
            p(Step::A, Sharp, 4),
            p(Step::E, Sharp, 4),
            p(Step::B, Sharp, 3),
        ];
        // The k-th flat key adds the k-th flat: B, E, A, D, G, C, F.
        let flats = [
            p(Step::B, Flat, 4),
            p(Step::E, Flat, 4),
            p(Step::A, Flat, 4),
            p(Step::D, Flat, 4),
            p(Step::G, Flat, 4),
            p(Step::C, Flat, 5),
            p(Step::F, Flat, 4),
        ];
        for (count, (sharp, flat)) in (1_i8..).zip(sharps.into_iter().zip(flats)) {
            assert_eq!(
                key(count).spell(sharp.midi()),
                Some(sharp),
                "{count} sharps"
            );
            assert_eq!(key(-count).spell(flat.midi()), Some(flat), "{count} flats");
        }
        // A key adds no accidental too early: B major has no E♯, D♭ major no
        // C♭, F♯ major no B♯ and G♭ major no F♭.
        assert_eq!(key(5).spell(65), Some(p(Step::F, Natural, 4)));
        assert_eq!(key(-5).spell(71), Some(p(Step::B, Natural, 4)));
        assert_eq!(key(6).spell(60), Some(p(Step::C, Natural, 4)));
        assert_eq!(key(-6).spell(64), Some(p(Step::E, Natural, 4)));
    }

    #[test]
    fn key_signatures_hold_at_most_seven_sharps_or_flats() {
        assert_eq!(
            KeySignature::new(8),
            Err(ValueError::KeySignatureOutOfRange(8))
        );
        assert_eq!(
            KeySignature::new(-8),
            Err(ValueError::KeySignatureOutOfRange(-8))
        );
        assert_eq!(key(-7).fifths(), -7);
        assert_eq!(key(7).fifths(), 7);
    }
}
