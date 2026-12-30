//! Instrument assignments: fretted string instruments, non-fretted pitched
//! instruments and unpitched percussion kits.
//!
//! Each instrument family carries only the domain facts that belong to it:
//! - A [`FrettedInstrument`] owns its open-string [`Tuning`], highest physical
//!   [`Fret`], [`Capo`] and written [`Transposition`].
//! - A [`PitchedInstrument`] (such as piano or B♭ clarinet) owns its written
//!   [`Transposition`] and carries no string, fret or capo context.
//! - A [`PercussionKit`] owns stable named [`PercussionSound`]s whose
//!   [`PercussionSoundId`] identities remain independent of MIDI mapping.

use std::collections::HashSet;
use std::fmt;
use std::num::NonZeroU8;
use std::sync::Arc;

use crate::media::bounded;
use crate::{
    Alteration, FrettedArticulation, PercussionSoundId, SpelledPitch, Step, Transposition,
    ValueError,
};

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
/// instrument's [`FrettedInstrument::highest_fret`] limits the highest physical
/// fret.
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

/// Derived performance facts for a playable fretted harmonic.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct HarmonicProjection {
    key: u8,
    touch: Fret,
}

impl HarmonicProjection {
    /// Returns the performed MIDI key. The stored base pitch remains the same.
    pub const fn key(self) -> u8 {
        self.key
    }

    /// Returns the touch fret relative to the capo.
    pub const fn touch(self) -> Fret {
        self.touch
    }
}

/// Why an articulation cannot be projected on a fretted stop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HarmonicError {
    /// The stop is out of range, refers to a missing string or does not sound the base key.
    InvalidStop,
    /// The natural node is unsupported, or the artificial touch does not fit the instrument.
    InvalidTouch,
    /// The performed harmonic key exceeds MIDI 127.
    PitchOutOfRange,
}

impl fmt::Display for HarmonicError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidStop => {
                "the articulation requires a playable stop matching the base pitch"
            }
            Self::InvalidTouch => "the harmonic requires a supported touch fret on the instrument",
            Self::PitchOutOfRange => "the performed harmonic pitch exceeds MIDI 127",
        })
    }
}

impl std::error::Error for HarmonicError {}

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

    /// Six-string guitar in standard tuning: E4, B3, G3, D3, A2, E2
    /// (sounding MIDI 64, 59, 55, 50, 45, 40).
    pub fn standard_guitar() -> Self {
        Self {
            open_strings: Arc::new(STANDARD_GUITAR),
        }
    }

    /// Four-string bass in standard tuning: G2, D2, A1, E1
    /// (sounding MIDI 43, 38, 33, 28).
    pub fn standard_bass() -> Self {
        Self {
            open_strings: Arc::new(STANDARD_BASS),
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

/// The highest fret of [`FrettedInstrument::standard_guitar`].
const STANDARD_GUITAR_HIGHEST_FRET: Fret = Fret::new(22);

/// The highest fret of [`FrettedInstrument::standard_bass`].
const STANDARD_BASS_HIGHEST_FRET: Fret = Fret::new(20);

/// The supported maximum for an explicitly electric guitar.
pub(crate) const MAX_ELECTRIC_GUITAR_STRINGS: usize = 9;

/// A fretted string instrument: its tuning, fretboard range, capo and written
/// transposition, with an explicit identity for electric guitars.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FrettedInstrument {
    tuning: Tuning,
    highest_fret: Fret,
    capo: Capo,
    transposition: Transposition,
    electric_guitar: bool,
}

impl FrettedInstrument {
    /// Creates a fretted instrument with explicit tuning, highest physical
    /// fret, capo and written transposition.
    ///
    /// Returns [`ValueError::CapoBeyondFretboard`] when the capo clamps a
    /// higher fret than `highest_fret`.
    pub fn new(
        tuning: Tuning,
        highest_fret: Fret,
        capo: Capo,
        transposition: Transposition,
    ) -> Result<Self, ValueError> {
        if capo.fret() > highest_fret.get() {
            return Err(ValueError::CapoBeyondFretboard { capo, highest_fret });
        }
        Ok(Self {
            tuning,
            highest_fret,
            capo,
            transposition,
            electric_guitar: false,
        })
    }

    /// Creates an electric guitar with explicit tuning, highest physical
    /// fret, capo and written transposition.
    ///
    /// Returns [`ValueError::TooManyElectricGuitarStrings`] for a tuning
    /// with more than nine strings. The usual capo validation also applies.
    pub fn electric_guitar(
        tuning: Tuning,
        highest_fret: Fret,
        capo: Capo,
        transposition: Transposition,
    ) -> Result<Self, ValueError> {
        let count = tuning.open_strings().len();
        if count > MAX_ELECTRIC_GUITAR_STRINGS {
            return Err(ValueError::TooManyElectricGuitarStrings(count));
        }
        let mut instrument = Self::new(tuning, highest_fret, capo, transposition)?;
        instrument.electric_guitar = true;
        Ok(instrument)
    }

    /// Reports whether this instrument was assigned as an electric guitar.
    pub fn is_electric_guitar(&self) -> bool {
        self.electric_guitar
    }

    /// A guitar-family instrument written an octave above its sounding pitch.
    pub fn guitar(tuning: Tuning, highest_fret: Fret, capo: Capo) -> Result<Self, ValueError> {
        Self::new(tuning, highest_fret, capo, Transposition::OCTAVE_DOWN)
    }

    /// A six-string, 22-fret guitar in standard tuning, written an octave
    /// above its sounding pitch.
    pub fn standard_guitar(capo: Capo) -> Result<Self, ValueError> {
        Self::guitar(
            Tuning::standard_guitar(),
            STANDARD_GUITAR_HIGHEST_FRET,
            capo,
        )
    }

    /// A bass guitar written an octave above its sounding pitch.
    pub fn bass(tuning: Tuning, highest_fret: Fret, capo: Capo) -> Result<Self, ValueError> {
        Self::new(tuning, highest_fret, capo, Transposition::OCTAVE_DOWN)
    }

    /// A four-string, 20-fret bass in standard tuning (G2, D2, A1, E1),
    /// written an octave above its sounding pitch.
    pub fn standard_bass(capo: Capo) -> Result<Self, ValueError> {
        Self::bass(Tuning::standard_bass(), STANDARD_BASS_HIGHEST_FRET, capo)
    }

    /// Reports whether this is the exact uncapped standard four-string bass.
    pub fn is_standard_bass(&self) -> bool {
        !self.electric_guitar
            && self.capo == Capo::NONE
            && self.highest_fret == STANDARD_BASS_HIGHEST_FRET
            && self.transposition == Transposition::OCTAVE_DOWN
            && self.tuning.open_strings() == STANDARD_BASS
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

    /// Returns the written-to-sounding transposition.
    pub fn transposition(&self) -> Transposition {
        self.transposition
    }

    /// Reports whether the capo plus the relative fret stays within the
    /// fretboard. The sum is widened, so it cannot overflow.
    pub(crate) fn fits_fretboard(&self, fret: Fret) -> bool {
        u16::from(self.capo.fret()) + u16::from(fret.get()) <= u16::from(self.highest_fret.get())
    }

    /// Derives the written pitch of a sounding pitch.
    pub(crate) fn written_pitch(&self, sounding: SpelledPitch) -> Option<SpelledPitch> {
        self.transposition.written_from_sounding(sounding)
    }

    /// Derives the sounding pitch of a written pitch, keeping its spelling.
    pub(crate) fn sounding_pitch(&self, written: SpelledPitch) -> Option<SpelledPitch> {
        self.transposition.sounding_from_written(written)
    }

    /// Returns the MIDI-style number that every spelling of the written pitch
    /// shares.
    pub(crate) fn written_pitch_number(&self, sounding: SpelledPitch) -> i32 {
        self.transposition.written_number(sounding)
    }

    /// Returns the MIDI-style number of the pitch that a string and fret stop:
    /// the open string raised by the capo and the fret.
    ///
    /// Returns `None` when the instrument does not have the string.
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
    pub fn fingerings_for(&self, midi: u8) -> Vec<Fingering> {
        (1..=u8::MAX)
            .take(self.tuning.open_strings().len())
            .filter_map(|number| {
                let string = StringNumber::new(number).ok()?;
                let fret = self.fret_for(string, midi)?;
                Some(Fingering::new(string, fret))
            })
            .collect()
    }

    /// Derives the performed harmonic key and relative touch from a base stop.
    ///
    /// Natural harmonics use their supported nodes relative to the capo.
    /// Artificial harmonics use an octave touch above a positive stopped fret.
    /// Ghost and tremolo picking also require a consistent playable stop, but
    /// return no harmonic projection. Earlier marks return `Ok(None)`.
    ///
    /// # Errors
    ///
    /// Returns [`HarmonicError::InvalidStop`] for an unplayable or inconsistent
    /// stop, [`HarmonicError::InvalidTouch`] when the technique cannot be played
    /// at the requested fret, or [`HarmonicError::PitchOutOfRange`] when the
    /// performed pitch cannot be represented as a MIDI key.
    pub fn harmonic_projection(
        &self,
        articulation: FrettedArticulation,
        base_midi: u8,
        fingering: Fingering,
    ) -> Result<Option<HarmonicProjection>, HarmonicError> {
        if !articulation.requires_playable_stop() {
            return Ok(None);
        }
        let fret = fingering.fret();
        let base = u16::from(base_midi);
        if base > 127
            || !self.fits_fretboard(fret)
            || self.stopped_pitch_number(fingering) != Some(base)
        {
            return Err(HarmonicError::InvalidStop);
        }
        let (key, touch) = match articulation {
            FrettedArticulation::NaturalHarmonic => {
                let partial = match fret.get() {
                    5 | 24 => 24,
                    7 | 19 => 19,
                    12 => 12,
                    _ => return Err(HarmonicError::InvalidTouch),
                };
                // The verified base is the capoed open key plus the relative fret.
                (base - u16::from(fret.get()) + partial, fret)
            }
            FrettedArticulation::ArtificialHarmonic if fret != Fret::OPEN => {
                let touch = u16::from(fret.get()) + 12;
                let touch =
                    Fret::new(u8::try_from(touch).map_err(|_| HarmonicError::InvalidTouch)?);
                if !self.fits_fretboard(touch) {
                    return Err(HarmonicError::InvalidTouch);
                }
                (base + 12, touch)
            }
            FrettedArticulation::ArtificialHarmonic => return Err(HarmonicError::InvalidTouch),
            _ => return Ok(None),
        };
        if key > 127 {
            return Err(HarmonicError::PitchOutOfRange);
        }
        Ok(Some(HarmonicProjection {
            key: key as u8,
            touch,
        }))
    }
}

/// A non-fretted pitched instrument such as piano or B♭ clarinet.
///
/// It owns its written transposition and carries no string, fret or capo state.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PitchedInstrument {
    transposition: Transposition,
}

impl PitchedInstrument {
    /// Creates a pitched instrument with the given written-to-sounding
    /// transposition.
    pub const fn new(transposition: Transposition) -> Self {
        Self { transposition }
    }

    /// A concert-pitch instrument sounding as written.
    pub const fn concert() -> Self {
        Self::new(Transposition::CONCERT)
    }

    /// Piano, sounding at concert pitch.
    pub const fn piano() -> Self {
        Self::concert()
    }

    /// B♭ clarinet: written C4 sounds B♭3 (MIDI 58).
    pub const fn b_flat_clarinet() -> Self {
        Self::new(Transposition::B_FLAT)
    }

    /// Returns the written-to-sounding transposition.
    pub const fn transposition(self) -> Transposition {
        self.transposition
    }

    /// Derives the written pitch of a sounding pitch.
    pub(crate) fn written_pitch(self, sounding: SpelledPitch) -> Option<SpelledPitch> {
        self.transposition.written_from_sounding(sounding)
    }

    /// Derives the sounding pitch of a written pitch, keeping its spelling.
    pub(crate) fn sounding_pitch(self, written: SpelledPitch) -> Option<SpelledPitch> {
        self.transposition.sounding_from_written(written)
    }

    /// Returns the MIDI-style number of the written pitch.
    pub(crate) fn written_pitch_number(self, sounding: SpelledPitch) -> i32 {
        self.transposition.written_number(sounding)
    }
}

/// One named unpitched percussion sound in a [`PercussionKit`].
///
/// The [`PercussionSoundId`] is the stable identity that notes reference.
/// Changing [`midi`](Self::midi) remaps playback without altering the sound
/// identity or any note that references it.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct PercussionSound {
    id: PercussionSoundId,
    name: Arc<str>,
    midi: Option<u8>,
}

impl PercussionSound {
    /// Maximum UTF-8 byte length of a percussion sound name.
    pub const MAX_NAME_LEN: usize = 128;

    /// Creates a named percussion sound with an optional MIDI note mapping
    /// (`0..=127`).
    ///
    /// Rejects empty or whitespace-only names with
    /// [`ValueError::EmptyPercussionName`], names over
    /// [`MAX_NAME_LEN`](Self::MAX_NAME_LEN) bytes with
    /// [`ValueError::PercussionNameTooLong`], and MIDI values over 127 with
    /// [`ValueError::MidiOutOfRange`].
    pub fn new(
        id: PercussionSoundId,
        name: impl Into<String>,
        midi: Option<u8>,
    ) -> Result<Self, ValueError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(ValueError::EmptyPercussionName);
        }
        if name.len() > Self::MAX_NAME_LEN {
            return Err(ValueError::PercussionNameTooLong);
        }
        if let Some(midi) = midi
            && midi > 127
        {
            return Err(ValueError::MidiOutOfRange(midi));
        }
        Ok(Self {
            id,
            name: Arc::from(name),
            midi,
        })
    }

    /// Returns the same sound with a different MIDI mapping, keeping its
    /// stable identity and name.
    pub fn with_midi(self, midi: Option<u8>) -> Result<Self, ValueError> {
        if let Some(midi) = midi
            && midi > 127
        {
            return Err(ValueError::MidiOutOfRange(midi));
        }
        Ok(Self { midi, ..self })
    }

    /// Returns the stable sound identity.
    pub fn id(&self) -> PercussionSoundId {
        self.id
    }

    /// Returns the sound's display name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the MIDI note mapping (`0..=127`), or `None` when unmapped.
    pub fn midi(&self) -> Option<u8> {
        self.midi
    }
}

/// An unpitched percussion kit: a bounded set of named [`PercussionSound`]s.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PercussionKit {
    sounds: Arc<[PercussionSound]>,
}

impl PercussionKit {
    /// Maximum number of distinct sounds in one percussion kit.
    pub const MAX_SOUNDS: usize = 256;

    /// Creates a percussion kit from its sounds.
    ///
    /// Rejects an input whose size hint already exceeds
    /// [`MAX_SOUNDS`](Self::MAX_SOUNDS) without reading it, reads other input
    /// at most one element past the limit, rejects an empty kit with
    /// [`ValueError::EmptyPercussionKit`] and rejects duplicate identities
    /// with [`ValueError::DuplicatePercussionSound`].
    pub fn new(sounds: impl IntoIterator<Item = PercussionSound>) -> Result<Self, ValueError> {
        let sounds =
            bounded(sounds, Self::MAX_SOUNDS).ok_or(ValueError::TooManyPercussionSounds)?;
        if sounds.is_empty() {
            return Err(ValueError::EmptyPercussionKit);
        }
        let mut seen = HashSet::with_capacity(sounds.len());
        for sound in sounds.iter() {
            if !seen.insert(sound.id) {
                return Err(ValueError::DuplicatePercussionSound(sound.id));
            }
        }
        Ok(Self { sounds })
    }

    /// Returns all sounds in the kit in stored order.
    pub fn sounds(&self) -> &[PercussionSound] {
        &self.sounds
    }

    /// Finds a sound by its stable identity.
    pub fn sound(&self, id: PercussionSoundId) -> Option<&PercussionSound> {
        self.sounds.iter().find(|sound| sound.id == id)
    }

    /// Returns a new kit with `id`'s MIDI mapping updated to `midi`, keeping
    /// its identity, name and all other sounds intact.
    pub fn with_remapped_midi(
        &self,
        id: PercussionSoundId,
        midi: Option<u8>,
    ) -> Result<Self, ValueError> {
        if let Some(midi) = midi
            && midi > 127
        {
            return Err(ValueError::MidiOutOfRange(midi));
        }
        let mut found = false;
        let sounds: Arc<[PercussionSound]> = self
            .sounds
            .iter()
            .map(|sound| {
                if sound.id == id {
                    found = true;
                    PercussionSound {
                        id: sound.id,
                        name: Arc::clone(&sound.name),
                        midi,
                    }
                } else {
                    sound.clone()
                }
            })
            .collect();
        if !found {
            return Err(ValueError::UnknownPercussionSound(id));
        }
        Ok(Self { sounds })
    }
}

/// What a part plays: a fretted instrument, a non-fretted pitched instrument
/// or an unpitched percussion kit.
///
/// One initial assignment covers the whole part. Each variant carries only the
/// domain rules of its instrument family, so piano, clarinet and drums require
/// no invented string, fret or capo context.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InstrumentAssignment {
    /// A fretted string instrument such as guitar or electric bass.
    Fretted(FrettedInstrument),
    /// A non-fretted pitched instrument such as piano or B♭ clarinet.
    Pitched(PitchedInstrument),
    /// An unpitched percussion kit with stable named sounds.
    Percussion(PercussionKit),
}

impl InstrumentAssignment {
    /// A fretted instrument with explicit tuning, highest fret, capo and
    /// transposition.
    pub fn fretted_instrument(
        tuning: Tuning,
        highest_fret: Fret,
        capo: Capo,
        transposition: Transposition,
    ) -> Result<Self, ValueError> {
        FrettedInstrument::new(tuning, highest_fret, capo, transposition).map(Self::Fretted)
    }

    /// A guitar-family instrument written an octave above its sounding pitch.
    pub fn guitar(tuning: Tuning, highest_fret: Fret, capo: Capo) -> Result<Self, ValueError> {
        FrettedInstrument::guitar(tuning, highest_fret, capo).map(Self::Fretted)
    }

    /// A six-string, 22-fret guitar in standard tuning, written an octave
    /// above its sounding pitch.
    pub fn standard_guitar(capo: Capo) -> Result<Self, ValueError> {
        FrettedInstrument::standard_guitar(capo).map(Self::Fretted)
    }

    /// A bass guitar written an octave above its sounding pitch.
    pub fn bass(tuning: Tuning, highest_fret: Fret, capo: Capo) -> Result<Self, ValueError> {
        FrettedInstrument::bass(tuning, highest_fret, capo).map(Self::Fretted)
    }

    /// A four-string, 20-fret bass in standard tuning (G2, D2, A1, E1),
    /// written an octave above its sounding pitch.
    pub fn standard_bass(capo: Capo) -> Result<Self, ValueError> {
        FrettedInstrument::standard_bass(capo).map(Self::Fretted)
    }

    /// A non-fretted pitched instrument with the given transposition.
    pub const fn pitched_instrument(transposition: Transposition) -> Self {
        Self::Pitched(PitchedInstrument::new(transposition))
    }

    /// Piano, sounding at concert pitch.
    pub const fn piano() -> Self {
        Self::Pitched(PitchedInstrument::piano())
    }

    /// B♭ clarinet: written C4 sounds B♭3 (MIDI 58).
    pub const fn b_flat_clarinet() -> Self {
        Self::Pitched(PitchedInstrument::b_flat_clarinet())
    }

    /// An unpitched percussion kit.
    pub fn percussion_kit(kit: PercussionKit) -> Self {
        Self::Percussion(kit)
    }

    /// Alias for [`Self::percussion_kit`].
    pub fn percussion(kit: PercussionKit) -> Self {
        Self::Percussion(kit)
    }

    /// Returns the fretted specification when this assignment is fretted.
    pub fn fretted(&self) -> Option<&FrettedInstrument> {
        match self {
            Self::Fretted(instrument) => Some(instrument),
            Self::Pitched(_) | Self::Percussion(_) => None,
        }
    }

    /// Returns the pitched specification when this assignment is non-fretted pitched.
    pub fn pitched(&self) -> Option<&PitchedInstrument> {
        match self {
            Self::Pitched(instrument) => Some(instrument),
            Self::Fretted(_) | Self::Percussion(_) => None,
        }
    }

    /// Returns the percussion kit when this assignment is unpitched percussion.
    pub fn kit(&self) -> Option<&PercussionKit> {
        match self {
            Self::Percussion(kit) => Some(kit),
            Self::Fretted(_) | Self::Pitched(_) => None,
        }
    }

    /// Returns the written-to-sounding transposition for pitched and fretted
    /// instruments, or `None` for unpitched percussion.
    pub fn transposition(&self) -> Option<Transposition> {
        match self {
            Self::Fretted(instrument) => Some(instrument.transposition()),
            Self::Pitched(instrument) => Some(instrument.transposition()),
            Self::Percussion(_) => None,
        }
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

const STANDARD_BASS: [SpelledPitch; 4] = [
    natural(Step::G, 2),
    natural(Step::D, 2),
    natural(Step::A, 1),
    natural(Step::E, 1),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_bass_requires_the_exact_physical_setup() {
        let literal = [
            natural(Step::G, 2),
            natural(Step::D, 2),
            natural(Step::A, 1),
            natural(Step::E, 1),
        ];
        let bass = FrettedInstrument::new(
            Tuning::new(literal).unwrap(),
            Fret::new(20),
            Capo::NONE,
            Transposition::new(-7, -12),
        )
        .unwrap();
        assert!(bass.is_standard_bass());
        assert_eq!(bass, FrettedInstrument::standard_bass(Capo::NONE).unwrap());

        let mut respelled = literal;
        respelled[0] = SpelledPitch::new(Step::F, Alteration::DoubleSharp, 2).unwrap();
        assert_eq!(respelled[0].midi(), literal[0].midi());
        let mut reordered = literal;
        reordered.swap(0, 1);
        for tuning in [
            Tuning::new(respelled).unwrap(),
            Tuning::new(reordered).unwrap(),
            Tuning::new(literal[..3].iter().copied()).unwrap(),
        ] {
            let other = FrettedInstrument {
                tuning,
                ..bass.clone()
            };
            assert!(!other.is_standard_bass());
        }
        for other in [
            FrettedInstrument {
                electric_guitar: true,
                ..bass.clone()
            },
            FrettedInstrument {
                capo: Capo::at_fret(1),
                ..bass.clone()
            },
            FrettedInstrument {
                highest_fret: Fret::new(21),
                ..bass.clone()
            },
            FrettedInstrument {
                transposition: Transposition::new(-6, -12),
                ..bass.clone()
            },
            FrettedInstrument {
                transposition: Transposition::new(-7, -11),
                ..bass
            },
        ] {
            assert!(!other.is_standard_bass());
        }
    }
}
