//! Validates the bounded wire records through the existing project constructors.

use std::{
    collections::{BTreeMap, HashMap, btree_map::Entry},
    fmt,
};

use librecompose_project_core::{
    BarlineEnd, BarlineStart, BeatText, Capo, Clef, ClefChange, Dynamic, DynamicMark, Event,
    EventId, Fingering, Fret, FrettedArticulation, FrettedBend, FrettedInstrument, FrettedNote,
    GraceEvent, GraceEventId, GraceKind, InstrumentAssignment, KeyChange, KeySignature,
    LocalOffset, Measure, MeasureId, MeasurePosition, Note, NoteContent, NoteId, OrdinaryLength,
    Part, PartId, PercussionKit, PercussionSound, PercussionSoundId, PickStroke, Project,
    ProjectId, Rational, RepeatCount, RepeatMarker, Score, SpelledPitch, Staff, StaffId,
    StringNumber, TempoMap, TempoMark, Tie, TimeSignature, Timeline, Transposition, Tuning,
    TupletRatio, Voice, VoiceNumber, WrittenTempo, WrittenValue,
};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error, MapAccess, Visitor},
};

use crate::retune::ELECTRIC_HIGHEST_FRET;
use crate::{Base, Pitch, Stop, Value};

use super::{
    Association, Candidate, DETAIL_LIMIT, Issue, Location, NOTE_LIMIT, Source, SourceFormat,
    gp::{
        MAX_PROJECTION, annotations, bends, dynamics, pair, pick,
        ties::{GpTies, proof_error as tie_proof_issue},
        transitions, vibrato,
    },
    gpif_major,
};

pub(in crate::import) const PART_LIMIT: usize = 32;
pub(in crate::import) const STAFF_LIMIT: usize = 8;
pub(in crate::import) const VOICE_LIMIT: u8 = 16;
pub(in crate::import) const BAR_LIMIT: usize = 1024;
pub(in crate::import) const GP_TRACK_LIMIT: usize = 8;
pub(in crate::import) const IMPORTED_GUITAR_FRET_LIMIT: u8 = 24;
pub(in crate::import) const GP_TIE_OCCURRENCES: &str = "gpTieOccurrences";
pub(in crate::import) const EDITABLE_EVENTS_PER_BAR: usize = 128;
const EDITABLE_NOTES_PER_CHORD: usize = 16;

pub(in crate::import) fn editable_written_value(value: WrittenValue) -> bool {
    value.dots() <= 2
        && value
            .tuplet()
            .is_none_or(|ratio| ratio == TupletRatio::TRIPLET)
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub(in crate::import) struct Fraction(i64, u64);

impl Fraction {
    pub(in crate::import) const ZERO: Self = Self(0, 1);

    pub(in crate::import) fn checked(self) -> Result<Rational, Issue> {
        core(Rational::new(self.0, self.1))
    }
}

impl From<Rational> for Fraction {
    fn from(value: Rational) -> Self {
        Self(value.numerator(), value.denominator())
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct ScoreData {
    pub bars: Vec<Bar>,
    pub parts: Vec<PartData>,
    pub tempos: Vec<TempoData>,
    #[serde(
        default,
        deserialize_with = "transitions::object_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub gp_transitions: Vec<transitions::Link>,
}

impl ScoreData {
    pub(super) fn has_beat_text(&self) -> bool {
        self.parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| staff.voices.values().flatten())
            .any(|event| event.beat_text.is_some())
    }

    pub(super) fn has_pick_stroke(&self) -> bool {
        self.parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| staff.voices.values().flatten())
            .any(|event| event.pick_stroke.is_some())
    }

    pub(super) fn has_written_vibrato(&self) -> bool {
        self.parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| staff.voices.values().flatten())
            .any(|event| {
                !event.tremolo_bar_vibrato.is_clear()
                    || event.notes.iter().any(|note| !note.vibrato.is_clear())
            })
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct Bar {
    pub number: String,
    pub beats: u8,
    pub beat_type: u8,
    pub length: Fraction,
    pub pickup: bool,
    pub repeat_start: bool,
    pub repeat_end: Option<u8>,
}

impl Bar {
    fn has_pickup_or_repeat(&self) -> bool {
        self.pickup || self.repeat_start || self.repeat_end.is_some()
    }
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct PartData {
    pub staves: Vec<StaffData>,
    pub tuning: Vec<Pitch>,
    pub needs_tuning: bool,
    pub capo: u8,
    pub transpose: Option<[i8; 2]>,
    pub sounds: Vec<Sound>,
}

#[derive(Debug, Deserialize, Serialize)]
pub(in crate::import) struct Sound {
    pub source: String,
    pub name: String,
    pub midi: Option<u8>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct StaffData {
    #[serde(deserialize_with = "unique_voices")]
    pub voices: BTreeMap<u8, Vec<EventData>>,
    pub clefs: Vec<(u16, Fraction, ClefData)>,
    pub keys: Vec<(u16, i8)>,
    pub dynamics: Vec<(u16, Fraction, Option<u8>, DynamicData)>,
}

fn unique_voices<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<BTreeMap<u8, Vec<EventData>>, D::Error> {
    struct Voices;

    impl<'de> Visitor<'de> for Voices {
        type Value = BTreeMap<u8, Vec<EventData>>;

        fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            out.write_str("a map of distinct voice numbers")
        }

        fn visit_map<M: MapAccess<'de>>(self, mut entries: M) -> Result<Self::Value, M::Error> {
            let mut voices = BTreeMap::new();
            while let Some(number) = entries.next_key()? {
                let Entry::Vacant(slot) = voices.entry(number) else {
                    return Err(M::Error::custom(
                        "a worker voice number occurs more than once",
                    ));
                };
                slot.insert(entries.next_value()?);
            }
            Ok(voices)
        }
    }

    input.deserialize_map(Voices)
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(in crate::import) enum ClefData {
    Treble,
    Bass,
    Alto,
    Tenor,
    TrebleOctaveDown,
    BassOctaveDown,
    Percussion,
}

impl From<ClefData> for Clef {
    fn from(value: ClefData) -> Self {
        match value {
            ClefData::Treble => Clef::Treble,
            ClefData::Bass => Clef::Bass,
            ClefData::Alto => Clef::Alto,
            ClefData::Tenor => Clef::Tenor,
            ClefData::TrebleOctaveDown => Clef::TrebleOctaveDown,
            ClefData::BassOctaveDown => Clef::BassOctaveDown,
            ClefData::Percussion => Clef::Percussion,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(in crate::import) enum DynamicData {
    Ppp,
    Pp,
    P,
    Mp,
    Mf,
    F,
    Ff,
    Fff,
}

impl DynamicData {
    pub(in crate::import) fn gp_xml(self) -> &'static str {
        match self {
            Self::Ppp => "ppp",
            Self::Pp => "pp",
            Self::P => "p",
            Self::Mp => "mp",
            Self::Mf => "mf",
            Self::F => "f",
            Self::Ff => "ff",
            Self::Fff => "fff",
        }
    }
}

impl From<DynamicData> for Dynamic {
    fn from(value: DynamicData) -> Self {
        match value {
            DynamicData::Ppp => Dynamic::Ppp,
            DynamicData::Pp => Dynamic::Pp,
            DynamicData::P => Dynamic::P,
            DynamicData::Mp => Dynamic::Mp,
            DynamicData::Mf => Dynamic::Mf,
            DynamicData::F => Dynamic::F,
            DynamicData::Ff => Dynamic::Ff,
            DynamicData::Fff => Dynamic::Fff,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct EventData {
    pub bar: u16,
    pub onset: Fraction,
    pub length: Fraction,
    pub value: Value,
    pub notes: Vec<NoteData>,
    pub grace: Option<GraceData>,
    #[serde(default, skip_serializing_if = "vibrato::Width::is_clear")]
    pub tremolo_bar_vibrato: vibrato::Width,
    #[serde(
        default,
        deserialize_with = "pick::read_mark",
        serialize_with = "pick::write_mark",
        skip_serializing_if = "Option::is_none"
    )]
    pub pick_stroke: Option<PickStroke>,
    #[serde(
        default,
        deserialize_with = "annotations::read_mark",
        serialize_with = "annotations::write_mark",
        skip_serializing_if = "Option::is_none"
    )]
    pub beat_text: Option<BeatText>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(in crate::import) struct GraceData {
    pub sequence: u16,
    pub slashed: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct NoteData {
    pub written: Option<Pitch>,
    pub stop: Option<Stop>,
    pub sound: Option<u16>,
    pub tie_start: bool,
    pub tie_stop: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<GpMark>,
    #[serde(default, skip_serializing_if = "vibrato::Width::is_clear")]
    pub vibrato: vibrato::Width,
    #[serde(
        default,
        deserialize_with = "bends::deserialize_curve",
        serialize_with = "bends::serialize_curve",
        skip_serializing_if = "Option::is_none"
    )]
    pub bend: Option<FrettedBend>,
    pub location: Location,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(in crate::import) struct TempoData {
    pub bar: u16,
    pub onset: Fraction,
    pub beat: Value,
    pub per_minute: Fraction,
}

/// Independent inventory of marked tones in the checked GP source.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct GpMarks {
    pub format: SourceFormat,
    pub version: Option<String>,
    pub tones: Vec<GpMarkedTone>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct GpMarkedTone {
    pub kind: GpMark,
    pub location: Location,
    pub stop: Stop,
    pub written_midi: u16,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::import) enum GpMark {
    LetRing,
    PalmMute,
    Dead,
    Staccato,
    Accent,
    HeavyAccent,
    Tenuto,
}

impl GpMark {
    pub const ALL: [Self; 7] = [
        Self::LetRing,
        Self::PalmMute,
        Self::Dead,
        Self::Staccato,
        Self::Accent,
        Self::HeavyAccent,
        Self::Tenuto,
    ];

    fn articulation(self) -> Option<FrettedArticulation> {
        match self {
            Self::LetRing | Self::PalmMute => None,
            Self::Dead => Some(FrettedArticulation::Dead),
            Self::Staccato => Some(FrettedArticulation::Staccato),
            Self::Accent => Some(FrettedArticulation::Accent),
            Self::HeavyAccent => Some(FrettedArticulation::HeavyAccent),
            Self::Tenuto => Some(FrettedArticulation::Tenuto),
        }
    }

    pub fn diagnostic(self) -> (&'static str, &'static str) {
        match self {
            Self::LetRing => ("gpLetRing", "let ring"),
            Self::PalmMute => ("gpPalmMute", "palm mute"),
            Self::Dead => ("gpDead", "dead note"),
            Self::Staccato => ("gpStaccato", "staccato"),
            Self::Accent => ("gpAccent", "accent"),
            Self::HeavyAccent => ("gpHeavyAccent", "heavy accent"),
            Self::Tenuto => ("gpTenuto", "tenuto"),
        }
    }

    fn preview_disclosure(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::LetRing => (
                "letRing",
                "gpLetRingPreview",
                "Let ring is retained on the marked notes. Preview can extend it only within the performed bar, up to a same-string attack or silence.",
            ),
            Self::PalmMute => (
                "palmMute",
                "gpPalmMutePreview",
                "Palm mute is retained on the marked notes. Preview shortens the sounded note to approximate damping with the same guitar sound.",
            ),
            Self::Dead => (
                "dead",
                "gpDeadPreview",
                "Dead notes retain their pitch and fret for editing. Preview uses a short muted stroke.",
            ),
            Self::Staccato => (
                "staccato",
                "gpStaccatoPreview",
                "Staccato is retained on the marked notes. Preview shortens the performed hold.",
            ),
            Self::Accent => (
                "accent",
                "gpAccentPreview",
                "Accent is retained on the marked notes. Preview emphasizes their attacks.",
            ),
            Self::HeavyAccent => (
                "heavyAccent",
                "gpHeavyAccentPreview",
                "Heavy accent is retained on the marked notes. Preview applies a stronger attack emphasis than an accent.",
            ),
            Self::Tenuto => (
                "tenuto",
                "gpTenutoPreview",
                "Tenuto is retained on the marked notes. Preview keeps the full hold and adds gentle attack emphasis.",
            ),
        }
    }
}

impl GpMarks {
    fn first_location(&self, kind: GpMark) -> Option<Location> {
        self.tones
            .iter()
            .find_map(|tone| (tone.kind == kind).then_some(tone.location))
    }

    fn check<'a>(
        &self,
        source: &super::Source,
        notes: impl Iterator<Item = (Option<GraceData>, &'a NoteData)> + Clone,
    ) -> Result<(), Issue> {
        let supported = match self.format {
            SourceFormat::Gp7 | SourceFormat::Gp8 => source.modern_gp_version().is_some(),
            SourceFormat::Gp6 => self.tones.iter().all(|tone| tone.kind == GpMark::Dead),
            _ => false,
        };
        if self.format != source.format
            || self.version != source.version
            || !supported
            || self.tones.is_empty()
            || self.tones.len() > MAX_PROJECTION
        {
            return Err(mark_proof_issue(None));
        }
        let occurrence = |location| {
            notes
                .clone()
                .any(|(_, note)| note.location == location)
                .then_some(location)
        };
        let mut expected = HashMap::with_capacity(self.tones.len());
        for tone in &self.tones {
            if expected
                .insert(
                    (tone.location, tone.stop.string),
                    (tone.stop.fret, tone.written_midi, tone.kind),
                )
                .is_some()
            {
                return Err(mark_proof_issue(occurrence(tone.location)));
            }
        }
        for (grace, note, mark) in notes
            .clone()
            .filter_map(|(grace, note)| Some((grace, note, note.mark?)))
        {
            let mismatch = || mark_proof_issue(Some(note.location));
            let stop = note.stop.ok_or_else(mismatch)?;
            let pitch = note.written.and_then(Pitch::spelled).ok_or_else(mismatch)?;
            if grace.is_some()
                || note.tie_start
                || note.tie_stop
                || note.sound.is_some()
                || expected.remove(&(note.location, stop.string))
                    != Some((stop.fret, u16::from(pitch.midi()), mark))
            {
                return Err(mismatch());
            }
        }
        if let Some(extra) = self
            .tones
            .iter()
            .find(|tone| expected.contains_key(&(tone.location, tone.stop.string)))
        {
            return Err(mark_proof_issue(occurrence(extra.location)));
        }
        Ok(())
    }
}

fn mark_proof_issue(location: Option<Location>) -> Issue {
    let issue = Issue::new(
        "gpMarkProof",
        "The worker's guitar note marks require matching source proof and a qualified Guitar Pro projection.",
    );
    match location {
        Some(location) => issue.at(location),
        None => issue,
    }
}

/// Independent inventory of the GPIF grid and its written prefix. Indices
/// and counts are measured before the reader supplies any placeholder beats.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct GpBlankSuffix {
    pub version: String,
    pub content_id: String,
    pub first_measure: u16,
    pub measure_count: u16,
    pub meters: Vec<[u8; 2]>,
    pub written_parts: Vec<Vec<Vec<GpWrittenOccurrence>>>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct GpWrittenOccurrence {
    pub length: Fraction,
    pub tones: usize,
}

impl GpBlankSuffix {
    fn check(&self, data: &ScoreData, source: &Source) -> Result<usize, Issue> {
        let start = usize::from(self.first_measure.saturating_sub(1));
        let count = usize::from(self.measure_count);
        if source.modern_gp_version() != Some(self.version.as_str())
            || source.content_id != self.content_id
            || start == 0
            || count == 0
            || start + count != data.bars.len()
            || self.meters.len() != data.bars.len()
            || self.written_parts.len() != data.parts.len()
            || data.parts.len() > GP_TRACK_LIMIT
            || data.bars.len() > BAR_LIMIT
        {
            return Err(blank_proof_issue(None));
        }
        for (index, (bar, &[beats, beat_type])) in data.bars.iter().zip(&self.meters).enumerate() {
            if bar.has_pickup_or_repeat()
                || [bar.beats, bar.beat_type] != [beats, beat_type]
                || bar.number != (index + 1).to_string()
                || !TimeSignature::new(beats, beat_type)
                    .is_ok_and(|meter| Fraction::from(meter.nominal_length().value()) == bar.length)
            {
                return Err(blank_proof_issue(Some(Location {
                    measure: index as u16 + 1,
                    ..Location::default()
                })));
            }
        }
        let mut occurrences = count * data.parts.len();
        for (index, (part, measures)) in data.parts.iter().zip(&self.written_parts).enumerate() {
            let at = Location {
                part: index as u16 + 1,
                staff: 1,
                voice: 1,
                ..Location::default()
            };
            let [staff] = part.staves.as_slice() else {
                return Err(blank_proof_issue(Some(at)));
            };
            let Some(events) = staff.voices.get(&1) else {
                return Err(blank_proof_issue(Some(at)));
            };
            if staff.voices.len() != 1 || measures.len() != start {
                return Err(blank_proof_issue(Some(at)));
            }
            let mut events = events.iter();
            let mut sounded = false;
            for (index, (measure, bar)) in measures.iter().zip(&data.bars).enumerate() {
                let at = Location {
                    measure: index as u16 + 1,
                    ..at
                };
                let invalid = || blank_proof_issue(Some(at));
                let mut end = Rational::ZERO;
                for beat in measure {
                    let event = events.next().ok_or_else(invalid)?;
                    if usize::from(event.bar) != index
                        || event.grace.is_some()
                        || event.onset != end.into()
                        || event.length != beat.length
                        || event.notes.len() != beat.tones
                    {
                        return Err(invalid());
                    }
                    sounded |= beat.tones > 0;
                    occurrences += 1 + event.notes.len();
                    if occurrences > MAX_PROJECTION {
                        return Err(invalid());
                    }
                    end = end
                        .checked_add(beat.length.checked()?)
                        .ok_or_else(invalid)?;
                }
                if bar.length != end.into() {
                    return Err(invalid());
                }
            }
            if events.next().is_some() || !sounded {
                return Err(blank_proof_issue(Some(Location {
                    measure: self.first_measure,
                    ..at
                })));
            }
        }
        Ok(start)
    }
}

fn blank_proof_issue(location: Option<Location>) -> Issue {
    let issue = Issue::new(
        "gpBlankProof",
        "Blank GP measures require matching source proof, complete written music before them and zero events in their span.",
    );
    match location {
        Some(location) => issue.at(location),
        None => issue,
    }
}

/// A checked GPIF declaration, matched to the reader's setup before import.
/// Factory sound parameters are deliberately absent from this evidence.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct GpElectricSetup {
    pub version: String,
    pub content_id: String,
    pub profile: GpElectricProfile,
    pub program: u8,
    /// Sounding MIDI, in physical string order starting with string 1.
    pub tuning: Vec<u8>,
    pub fret_count: u8,
    pub capo: u8,
    pub partial_capo_fret: u8,
    pub partial_capo_mask: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(in crate::import) enum GpElectricProfile {
    PitchedElectricFactoryOverdrive,
}

impl GpElectricSetup {
    pub const MAX_STRINGS: usize = 9;

    pub fn supports_tuning(tuning: &[u8]) -> bool {
        (6..=Self::MAX_STRINGS).contains(&tuning.len())
            // Leave room for the highest stop and the written octave.
            && tuning.iter().all(|&pitch| pitch <= 127 - 12 - ELECTRIC_HIGHEST_FRET.get())
    }

    pub fn zero_mask(mask: &str, strings: usize) -> bool {
        mask.len() == strings && mask.bytes().all(|bit| bit == b'0')
    }

    fn matches_source(&self, source: &Source) -> bool {
        let matches_profile = match self.profile {
            GpElectricProfile::PitchedElectricFactoryOverdrive => {
                source.format == SourceFormat::Gp8 && self.program == 29
            }
        };
        matches_profile
            && source.modern_gp_version() == Some(self.version.as_str())
            && source.content_id == self.content_id
            && Self::supports_tuning(&self.tuning)
            && self.fret_count == ELECTRIC_HIGHEST_FRET.get()
            && self.capo == 0
            && self.partial_capo_fret == 0
            && Self::zero_mask(&self.partial_capo_mask, self.tuning.len())
    }

    fn check_track(&self, part: &PartData, events: &[EventData]) -> Result<(), Option<Location>> {
        if !part.needs_tuning
            || !part
                .tuning
                .iter()
                .map(|pitch| pitch.spelled().map(SpelledPitch::midi))
                .eq(self.tuning.iter().copied().map(Some))
        {
            return Err(None);
        }
        for note in events.iter().flat_map(|event| &event.notes) {
            let written_at_stop = note.stop.and_then(|stop| {
                if stop.fret > self.fret_count {
                    return None;
                }
                let open = self.tuning.get(usize::from(stop.string.checked_sub(1)?))?;
                Some(open + stop.fret + 12)
            });
            if written_at_stop.is_none()
                || written_at_stop
                    != note
                        .written
                        .and_then(Pitch::spelled)
                        .map(SpelledPitch::midi)
            {
                return Err(Some(note.location));
            }
        }
        Ok(())
    }
}

fn electric_proof_issue(location: Option<Location>) -> Issue {
    let issue = Issue::new(
        "gpElectricProof",
        "An editable GP electric guitar needs matching source evidence for its setup, stops and ordinary score profile.",
    );
    match location {
        Some(location) => issue.at(location),
        None => issue,
    }
}

/// Positive source facts from GP preflight. The build rechecks that the
/// validated wire score supports their narrow performance representation.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct GpQualification {
    pub format: SourceFormat,
    pub opening_quarter_bpm: Option<u16>,
    pub dynamics: Option<(DynamicData, u32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_dynamics: Vec<Option<(DynamicData, u32)>>,
    pub final_trailing_gap: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<GpMarks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ties: Option<GpTies>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blank_suffix: Option<GpBlankSuffix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub electric_setup: Option<GpElectricSetup>,
    #[serde(
        default,
        deserialize_with = "pair::optional_proof",
        skip_serializing_if = "Option::is_none"
    )]
    pub paired_voices: Option<pair::Proof>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changing_dynamics: Option<dynamics::Proof>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written_vibrato: Option<vibrato::Proof>,
    #[serde(
        default,
        deserialize_with = "transitions::optional_object",
        skip_serializing_if = "Option::is_none"
    )]
    pub written_transitions: Option<transitions::Proof>,
    #[serde(
        default,
        deserialize_with = "bends::present_object",
        skip_serializing_if = "Option::is_none"
    )]
    pub written_bends: Option<bends::Proof>,
    #[serde(
        default,
        deserialize_with = "bends::present_object",
        skip_serializing_if = "Option::is_none"
    )]
    pub written_pick_stroke: Option<pick::Proof>,
    #[serde(
        default,
        deserialize_with = "bends::present_object",
        skip_serializing_if = "Option::is_none"
    )]
    pub written_beat_text: Option<annotations::Proof>,
}

impl GpQualification {
    fn check(&self, data: &ScoreData, candidate: &Candidate) -> Result<(), Option<Location>> {
        let [first, additional @ ..] = data.parts.as_slice() else {
            return Err(None);
        };
        let multipart = !additional.is_empty();
        let source = candidate.source();
        if !candidate.report.editable
            || source.format != self.format
            || additional.len() != self.additional_dynamics.len()
            || self
                .electric_setup
                .as_ref()
                .is_some_and(|setup| multipart || !setup.matches_source(source))
            || (multipart
                && (data.parts.len() > GP_TRACK_LIMIT
                    || !matches!(self.format, SourceFormat::Gp7 | SourceFormat::Gp8)
                    || source.version.is_none()))
        {
            return Err(None);
        }
        let source_matches = match self.format {
            SourceFormat::Gp5 => {
                matches!(source.version.as_deref(), Some("5.00" | "5.10"))
                    && self.dynamics.is_none()
            }
            SourceFormat::Gp6 | SourceFormat::Gp7 | SourceFormat::Gp8 => {
                let major = match self.format {
                    SourceFormat::Gp6 => "6",
                    SourceFormat::Gp7 => "7",
                    _ => "8",
                };
                !self.final_trailing_gap
                    && source
                        .version
                        .as_deref()
                        .is_none_or(|version| gpif_major(version) == Some(major))
            }
            _ => false,
        };
        if !source_matches
            || data.bars.is_empty()
            || data.bars.len() > BAR_LIMIT
            || data.bars.iter().any(Bar::has_pickup_or_repeat)
        {
            return Err(None);
        }
        let tempo_matches = match (self.opening_quarter_bpm, data.tempos.as_slice()) {
            (None, []) => true,
            (Some(bpm), [mark]) => {
                mark.bar == 0
                    && mark.onset == Fraction::ZERO
                    && mark.beat
                        == (Value {
                            base: Base::Quarter,
                            dots: 0,
                            tuplet: None,
                        })
                    && mark.per_minute == Fraction(i64::from(bpm), 1)
            }
            _ => false,
        };
        if !tempo_matches {
            return Err(None);
        }
        let paired_voices = self.paired_voices.as_ref();
        if let Some(proof) = paired_voices.filter(|_| multipart) {
            proof.check_keys(data)?;
        } else if (multipart || self.blank_suffix.is_some() || self.ties.is_some())
            && !Self::shared_keys_match(first, additional, data.bars.len())
        {
            return Err(None);
        }
        if let Some(proof) = paired_voices {
            return proof.check(data, candidate, self);
        }
        let allow_ties = self.ties.is_some();
        Self::check_track(
            first,
            self.dynamics,
            (multipart
                || self.marks.is_some()
                || self.ties.is_some()
                || self.blank_suffix.is_some()
                || self.electric_setup.is_some()
                || self.changing_dynamics.is_some()
                || self.written_vibrato.is_some()
                || self.written_bends.is_some()
                || self.written_pick_stroke.is_some()
                || self.written_beat_text.is_some())
            .then_some(1),
            self.electric_setup.as_ref(),
            allow_ties,
            self.changing_dynamics.is_some(),
        )?;
        for (index, (part, dynamics)) in
            additional.iter().zip(&self.additional_dynamics).enumerate()
        {
            Self::check_track(
                part,
                *dynamics,
                Some(index as u16 + 2),
                None,
                allow_ties,
                false,
            )?;
        }
        Ok(())
    }

    fn shared_keys_match(first: &PartData, additional: &[PartData], bars: usize) -> bool {
        let [staff] = first.staves.as_slice() else {
            return false;
        };
        // GP projection emits a key signature at every master measure.
        staff.keys.len() == bars
            && staff
                .keys
                .iter()
                .enumerate()
                .all(|(index, &(bar, fifths))| {
                    usize::from(bar) == index && KeySignature::new(fifths).is_ok()
                })
            && additional
                .iter()
                .all(|part| matches!(part.staves.as_slice(), [other] if other.keys == staff.keys))
    }

    fn check_track(
        part: &PartData,
        dynamics: Option<(DynamicData, u32)>,
        part_ordinal: Option<u16>,
        electric: Option<&GpElectricSetup>,
        allow_ties: bool,
        changing_dynamics: bool,
    ) -> Result<(), Option<Location>> {
        let [staff] = part.staves.as_slice() else {
            return Err(None);
        };
        let Some(events) = staff.voices.get(&1) else {
            return Err(None);
        };
        if staff.voices.len() != 1
            || part.capo != 0
            || !part.sounds.is_empty()
            || part.transpose != Some([-7, -12])
            || electric.is_none()
                && !part.tuning.iter().copied().eq(Tuning::standard_guitar()
                    .open_strings()
                    .iter()
                    .copied()
                    .map(Pitch::from))
            || staff.clefs.as_slice() != [(0, Fraction::ZERO, ClefData::TrebleOctaveDown)]
            || events.iter().any(|event| {
                event.grace.is_some()
                    || event.notes.iter().any(|note| {
                        note.stop.is_none()
                            || note.written.is_none()
                            || note.sound.is_some()
                            || (!allow_ties && (note.tie_start || note.tie_stop))
                    })
            })
        {
            return Err(None);
        }
        if let Some(part) = part_ordinal {
            Self::check_locations(events, part)?;
        }
        if let Some(setup) = electric {
            setup.check_track(part, events)?;
        }
        if !changing_dynamics && !Self::dynamics_match(dynamics, staff, events) {
            return Err(None);
        }
        Ok(())
    }

    fn check_locations(events: &[EventData], part: u16) -> Result<(), Option<Location>> {
        // GP projection emits beats in written order, including written rests.
        // A shared note or beat definition still has a fresh source occurrence.
        let mut previous = None;
        let mut beat = 0;
        for event in events {
            let Ok(onset) = event.onset.checked() else {
                return Err(None);
            };
            let position = (event.bar, onset);
            if previous.is_some_and(|last| position <= last) {
                return Err(None);
            }
            if previous.is_none_or(|(bar, _)| event.bar != bar) {
                beat = 0;
            }
            beat += 1;
            previous = Some(position);
            let Some(measure) = event.bar.checked_add(1) else {
                return Err(None);
            };
            let expected = Location {
                part,
                staff: 1,
                voice: 1,
                measure,
                element: beat,
            };
            if event.notes.iter().any(|note| note.location != expected) {
                return Err(Some(expected));
            }
        }
        Ok(())
    }

    fn dynamics_match(
        dynamics: Option<(DynamicData, u32)>,
        staff: &StaffData,
        events: &[EventData],
    ) -> bool {
        let Some((dynamic, count)) = dynamics else {
            return staff.dynamics.is_empty();
        };
        let mut positions = HashMap::new();
        if count == 0
            || staff.dynamics.len() != count as usize
            || staff.dynamics.iter().any(|&(bar, onset, voice, mark)| {
                voice.is_some()
                    || mark != dynamic
                    || positions.insert((bar, onset), false).is_some()
            })
        {
            return false;
        }
        for event in events {
            if let Some(position) = positions.get_mut(&(event.bar, event.onset)) {
                *position = true;
            } else if !event.notes.is_empty() {
                return false;
            }
        }
        positions.values().all(|position| *position)
    }

    fn proven_tail(&self, data: &ScoreData) -> Result<Option<MeasureId>, Issue> {
        if !self.final_trailing_gap {
            return Ok(None);
        }
        let bar = data.bars.len() as u16 - 1;
        let mut end = Rational::ZERO;
        for event in data.parts[0].staves[0].voices[&1]
            .iter()
            .filter(|event| event.bar == bar)
        {
            if event.onset.checked()? != end {
                return Ok(None);
            }
            end = end.checked_add(event.length.checked()?).ok_or_else(|| {
                Issue::new(
                    "coreValidation",
                    "The GP tail exceeds the exact timing budget.",
                )
            })?;
        }
        if end > Rational::ZERO && end < data.bars[usize::from(bar)].length.checked()? {
            Ok(Some(measure_id(bar + 1)?))
        } else {
            Ok(None)
        }
    }
}

#[derive(Default)]
struct DeferredGpDisplay {
    tempo: Option<Location>,
    dynamics: Vec<Location>,
}

fn part_display(candidate: &mut Candidate) {
    candidate.loss(
        "partDisplay",
        "Editing more than one part requires a qualified Guitar Pro 7 or 8 score.",
        None,
    );
}

fn tempo_display(candidate: &mut Candidate, location: Location) {
    candidate.loss(
        "tempoDisplay",
        "Written tempo is preserved. The editor cannot show it.",
        Some(location),
    );
}

fn dynamic_display(candidate: &mut Candidate, location: Location) {
    candidate.loss(
        "dynamicDisplay",
        "The editor cannot draw this preserved dynamic marking.",
        Some(location),
    );
}

fn incomplete_rhythm(candidate: &mut Candidate, location: Option<Location>) {
    candidate.loss(
        "incompleteRhythm",
        "The source contains incomplete written rhythm. Gaps and rests remain distinct.",
        location,
    );
}

fn written_measures(events: &[EventData], count: usize) -> Vec<bool> {
    let mut present = vec![false; count];
    for event in events.iter().filter(|event| event.grace.is_none()) {
        if let Some(slot) = present.get_mut(usize::from(event.bar)) {
            *slot = true;
        }
    }
    present
}

fn core<T>(result: Result<T, impl std::fmt::Display>) -> Result<T, Issue> {
    result.map_err(|error| Issue::new("coreValidation", error.to_string()))
}

fn measure_number(bar: u16, count: usize) -> Result<u16, Issue> {
    if usize::from(bar) < count
        && let Some(number) = bar.checked_add(1)
    {
        return Ok(number);
    }
    Err(Issue::new(
        "invalidMeasure",
        "An import event or marking points outside the measures supplied by the worker.",
    ))
}

fn measure_id(number: u16) -> Result<MeasureId, Issue> {
    core(MeasureId::new(u128::from(number)))
}

fn position(number: u16, onset: Fraction) -> Result<MeasurePosition, Issue> {
    Ok(MeasurePosition::new(
        measure_id(number)?,
        core(LocalOffset::new(onset.checked()?))?,
    ))
}

pub(in crate::import) fn editor_measure_length(length: Rational) -> bool {
    length <= Rational::new(32, 1).expect("valid rational")
}

fn timeline(
    data: &ScoreData,
    candidate: &mut Candidate,
    defer: Option<&mut DeferredGpDisplay>,
) -> Result<Timeline, Issue> {
    if data.bars.is_empty() || data.bars.len() > BAR_LIMIT {
        return Err(Issue::new(
            "measureLimit",
            "A score must have between 1 and 1024 measures.",
        ));
    }
    let mut measures = Vec::with_capacity(data.bars.len());
    let mut repeat_marks = Vec::new();
    for (index, bar) in data.bars.iter().enumerate() {
        let number = index as u16 + 1;
        let measure = measure_id(number)?;
        let meter = core(TimeSignature::new(bar.beats, bar.beat_type))?;
        let length = core(OrdinaryLength::new(bar.length.checked()?))?;
        if !editor_measure_length(length.value()) {
            candidate.loss(
                "meterDisplay",
                "The measure is too long for the bounded editor projection.",
                Some(Location {
                    measure: number,
                    ..Location::default()
                }),
            );
        }
        let item = if bar.pickup {
            candidate.loss(
                "pickupDisplay",
                "The short pickup is preserved. The editor cannot show its pickup marking.",
                Some(Location {
                    measure: number,
                    ..Location::default()
                }),
            );
            core(Measure::pickup(measure, length, meter))?
        } else if length == meter.nominal_length() {
            Measure::with_time_signature(measure, meter)
        } else {
            return Err(Issue::new(
                "measureLength",
                "A regular measure must have its declared length.",
            ));
        };
        measures.push(item);
        if bar.repeat_start || bar.repeat_end.is_some() {
            let start = if bar.repeat_start {
                BarlineStart::RepeatStart
            } else {
                BarlineStart::Normal
            };
            let end = match bar.repeat_end {
                Some(times) => BarlineEnd::RepeatEnd {
                    times: core(RepeatCount::new(times))?,
                },
                None => BarlineEnd::Normal,
            };
            repeat_marks.push(RepeatMarker::new(measure, start, end, None));
            candidate.loss(
                "repeatDisplay",
                "The editor does not draw this repeat marker.",
                Some(Location {
                    measure: number,
                    ..Location::default()
                }),
            );
        }
    }
    let mut timeline = core(Timeline::new(measures))?;
    if !repeat_marks.is_empty() {
        timeline = core(timeline.with_repeat_markers(repeat_marks))?;
    }
    let mut tempos = Vec::new();
    for tempo in &data.tempos {
        let measure = measure_number(tempo.bar, data.bars.len())?;
        let mark = core(TempoMark::new(
            core(WrittenValue::try_from(tempo.beat))?,
            tempo.per_minute.checked()?,
        ))?;
        tempos.push(WrittenTempo::new(position(measure, tempo.onset)?, mark));
        let location = Location {
            measure,
            ..Location::default()
        };
        if defer.is_none() {
            tempo_display(candidate, location);
        }
    }
    if let Some(display) = defer
        && !tempos.is_empty()
    {
        display.tempo = Some(Location {
            measure: 1,
            ..Location::default()
        });
    }
    core(timeline.with_written_tempos(tempos))
}

fn instrument(part: &PartData, electric: bool) -> Result<InstrumentAssignment, Issue> {
    let transpose = part
        .transpose
        .map_or(Transposition::CONCERT, |[diatonic, chromatic]| {
            Transposition::new(diatonic, chromatic)
        });
    if !part.tuning.is_empty() {
        if !part.sounds.is_empty() {
            return Err(Issue::new(
                "mixedInstrument",
                "One imported part cannot be both fretted and unpitched.",
            ));
        }
        if part.transpose.is_none() {
            return Err(Issue::new(
                "missingTransposition",
                "A fretted part must name its written transposition.",
            ));
        }
        let open = part
            .tuning
            .iter()
            .map(|pitch| {
                pitch
                    .spelled()
                    .ok_or_else(|| Issue::new("invalidTuning", "A tuning pitch is out of range."))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let tuning = core(Tuning::new(open))?;
        let capo = Capo::at_fret(part.capo);
        if electric {
            return core(FrettedInstrument::electric_guitar(
                tuning,
                ELECTRIC_HIGHEST_FRET,
                capo,
                transpose,
            ))
            .map(InstrumentAssignment::Fretted);
        }
        return core(InstrumentAssignment::fretted_instrument(
            tuning,
            Fret::new(IMPORTED_GUITAR_FRET_LIMIT),
            capo,
            transpose,
        ));
    }
    if part.needs_tuning || part.capo != 0 {
        return Err(Issue::new(
            "missingTuning",
            "A fretted part needs explicit tuning for every string.",
        ));
    }
    if part.sounds.is_empty() {
        return Ok(InstrumentAssignment::pitched_instrument(transpose));
    }
    let mut sounds = Vec::with_capacity(part.sounds.len());
    for (index, sound) in part.sounds.iter().enumerate() {
        sounds.push(core(PercussionSound::new(
            sound_id(index)?,
            &sound.name,
            sound.midi,
        ))?);
    }
    Ok(InstrumentAssignment::percussion_kit(core(
        PercussionKit::new(sounds),
    )?))
}

fn sound_id(index: usize) -> Result<PercussionSoundId, Issue> {
    core(PercussionSoundId::new(index as u128 + 1))
}

fn make_note(
    data: &NoteData,
    id: NoteId,
    assignment: &InstrumentAssignment,
) -> Result<Note, Issue> {
    let bad = |message| Issue::new("invalidNote", message).at(data.location);
    if let Some(sound) = data.sound {
        if data.stop.is_some() || data.written.is_some() || assignment.kit().is_none() {
            return Err(bad(
                "An unpitched note must refer to a named sound in a percussion part.",
            ));
        }
        return Ok(Note::percussion(id, sound_id(usize::from(sound))?));
    }
    let written = data
        .written
        .and_then(Pitch::spelled)
        .ok_or_else(|| bad("A note needs a supported written pitch."))?;
    let sounding = assignment
        .transposition()
        .and_then(|transpose| transpose.sounding_from_written(written))
        .ok_or_else(|| bad("The transposed pitch cannot be represented."))?;
    let note = match (data.stop, assignment.fretted()) {
        (Some(stop), Some(_)) => {
            let fingering =
                Fingering::new(core(StringNumber::new(stop.string))?, Fret::new(stop.fret));
            Note::new(
                id,
                NoteContent::Fretted(
                    FrettedNote::new(sounding, fingering)
                        .with_let_ring(data.mark == Some(GpMark::LetRing))
                        .with_palm_mute(data.mark == Some(GpMark::PalmMute))
                        .with_articulation(data.mark.and_then(GpMark::articulation))
                        .with_vibrato(data.vibrato.fretted())
                        .with_bend(data.bend),
                ),
            )
        }
        (None, None) => Note::pitched(id, sounding),
        _ => {
            return Err(bad(
                "Every fretted note needs a source string and fret with explicit tuning.",
            ));
        }
    };
    core(note.with_written_override(written))
}

#[derive(Default)]
struct Allocation {
    next_id: u128,
    ties: Vec<Tie>,
    tie_locations: Vec<(Location, bool)>,
    associations: Vec<Association>,
    transition_notes: Option<HashMap<(Location, u8), NoteId>>,
    events: usize,
}

impl Allocation {
    fn id(&mut self) -> u128 {
        self.next_id += 1;
        (1 << 100) + self.next_id
    }
}

fn voices(
    data: &mut StaffData,
    assignment: &InstrumentAssignment,
    measures: usize,
    alloc: &mut Allocation,
    candidate: &mut Candidate,
) -> Result<Vec<Voice>, Issue> {
    let mut result = Vec::new();
    for (number, mut events) in std::mem::take(&mut data.voices) {
        if number == 0 || number > VOICE_LIMIT {
            return Err(Issue::new(
                "voiceLimit",
                "The supported voice numbers are 1 through 16.",
            ));
        }
        let mut ordered = Vec::with_capacity(events.len());
        for event in events.drain(..) {
            let measure = measure_number(event.bar, measures)?;
            ordered.push((
                (
                    measure,
                    event.onset.checked()?,
                    event.grace.map(|grace| grace.sequence),
                ),
                event,
            ));
        }
        ordered.sort_by_key(|(key, _)| *key);
        let mut normal = Vec::new();
        let mut grace_events = Vec::new();
        let mut open_ties: HashMap<(SpelledPitch, Option<Fingering>), NoteId> = HashMap::new();
        let mut current_bar = None;
        let mut events_in_bar = 0;
        for ((measure, _, _), event) in ordered {
            alloc.events += 1;
            if alloc.events > NOTE_LIMIT
                || alloc.associations.len() + event.notes.len() > NOTE_LIMIT
            {
                return Err(Issue::new(
                    "noteLimit",
                    "The source exceeds 65,536 notes or events.",
                ));
            }
            if current_bar != Some(event.bar) {
                current_bar = Some(event.bar);
                events_in_bar = 0;
            }
            events_in_bar += 1;
            if events_in_bar == EDITABLE_EVENTS_PER_BAR + 1
                || event.notes.len() > EDITABLE_NOTES_PER_CHORD
            {
                candidate.loss(
                    "displayDensity",
                    "This measure has too many events or simultaneous notes for the editor.",
                    Some(Location {
                        measure,
                        voice: number,
                        ..Location::default()
                    }),
                );
            }
            let value = core(WrittenValue::try_from(event.value))?;
            if !editable_written_value(value) {
                candidate.loss(
                    "rhythmEdit",
                    "The written value is preserved for review. The editor cannot edit and display this rhythm faithfully.",
                    Some(Location { measure, voice: number, ..Location::default() }),
                );
            }
            let at = position(measure, event.onset)?;
            let event_id = if event.grace.is_none() {
                Some(core(EventId::new(alloc.id()))?)
            } else {
                None
            };
            let mut notes = Vec::new();
            for source in event.notes {
                let id = core(NoteId::new(alloc.id()))?;
                if let Some(notes) = &mut alloc.transition_notes {
                    let stop = source
                        .stop
                        .ok_or_else(|| transitions::proof_issue(Some(source.location)))?;
                    if notes.insert((source.location, stop.string), id).is_some() {
                        return Err(transitions::proof_issue(Some(source.location)));
                    }
                }
                alloc.associations.push(Association {
                    note: id,
                    event: event_id,
                    location: source.location,
                });
                let note = make_note(&source, id, assignment)?;
                if source.tie_start || source.tie_stop {
                    let tie_error = |message| Issue::new("invalidTie", message).at(source.location);
                    if event.grace.is_some() {
                        return Err(tie_error(
                            "Ties on grace notes are outside the import profile.",
                        ));
                    }
                    let key = (
                        note.sounding().ok_or_else(|| {
                            tie_error("Ties on unpitched sounds are outside the import profile.")
                        })?,
                        note.fingering(),
                    );
                    if source.tie_stop {
                        let from = open_ties
                            .remove(&key)
                            .ok_or_else(|| tie_error("A tie stop has no matching predecessor."))?;
                        alloc.ties.push(Tie::new(from, id));
                        alloc.tie_locations.push((source.location, key.1.is_some()));
                    }
                    if source.tie_start && open_ties.insert(key, id).is_some() {
                        return Err(tie_error(
                            "Overlapping ties on the same note are outside the import profile.",
                        ));
                    }
                }
                notes.push(note);
            }
            if let Some(grace) = event.grace {
                if event.length.checked()? != Rational::ZERO {
                    return Err(Issue::new(
                        "graceDuration",
                        "A grace event cannot advance the written cursor.",
                    ));
                }
                let kind = if grace.slashed {
                    GraceKind::Acciaccatura
                } else {
                    GraceKind::Appoggiatura
                };
                grace_events.push(core(GraceEvent::chord(
                    core(GraceEventId::new(alloc.id()))?,
                    at,
                    grace.sequence,
                    kind,
                    value,
                    notes,
                ))?);
                candidate.loss(
                    "graceDisplay",
                    "The editor cannot draw this preserved grace note.",
                    Some(Location {
                        measure,
                        voice: number,
                        ..Location::default()
                    }),
                );
            } else if let Some(event_id) = event_id {
                if event.length.checked()? != value.length().value() {
                    return Err(Issue::new(
                        "rhythmMismatch",
                        "Written value and effective duration disagree.",
                    ));
                }
                normal.push(if notes.is_empty() {
                    core(Event::rest(event_id, at, value))?
                } else {
                    core(Event::chord(event_id, at, value, notes))?
                        .with_tremolo_bar_vibrato(event.tremolo_bar_vibrato.fretted())
                        .with_pick_stroke(event.pick_stroke)
                        .with_beat_text(event.beat_text)
                });
            }
        }
        if !open_ties.is_empty() {
            return Err(Issue::new(
                "invalidTie",
                "A tie start has no matching continuation.",
            ));
        }
        result.push(core(
            core(Voice::new(core(VoiceNumber::new(number))?, normal))?
                .with_grace_events(grace_events),
        )?);
    }
    Ok(result)
}

fn staff(
    mut data: StaffData,
    assignment: &InstrumentAssignment,
    measures: usize,
    alloc: &mut Allocation,
    candidate: &mut Candidate,
    mut defer: Option<&mut DeferredGpDisplay>,
    scope: Location,
) -> Result<Staff, Issue> {
    let id = core(StaffId::new(alloc.id()))?;
    let voices = voices(&mut data, assignment, measures, alloc, candidate)?;
    let clefs = data
        .clefs
        .into_iter()
        .map(|(bar, onset, clef)| {
            let measure = measure_number(bar, measures)?;
            if onset != Fraction::ZERO {
                candidate.loss(
                    "clefDisplay",
                    "The editor cannot draw a mid-measure clef change.",
                    Some(Location {
                        measure,
                        ..Location::default()
                    }),
                );
            }
            Ok(ClefChange::new(position(measure, onset)?, clef.into()))
        })
        .collect::<Result<Vec<_>, Issue>>()?;
    let keys = data
        .keys
        .into_iter()
        .map(|(bar, fifths)| {
            Ok(KeyChange::new(
                measure_id(measure_number(bar, measures)?)?,
                core(KeySignature::new(fifths))?,
            ))
        })
        .collect::<Result<Vec<_>, Issue>>()?;
    let dynamics = data
        .dynamics
        .into_iter()
        .map(|(bar, onset, voice, dynamic)| {
            let measure = measure_number(bar, measures)?;
            let location = Location {
                measure,
                voice: voice.unwrap_or(0),
                ..scope
            };
            if let Some(display) = &mut defer {
                display.dynamics.push(location);
            } else {
                dynamic_display(candidate, location);
            }
            let voice = core(voice.map(VoiceNumber::new).transpose())?;
            Ok(DynamicMark::new(
                position(measure, onset)?,
                voice,
                dynamic.into(),
            ))
        })
        .collect::<Result<Vec<_>, Issue>>()?;
    let staff = core(Staff::new(id, voices))?;
    let staff = core(staff.with_clefs(clefs))?;
    let staff = core(staff.with_key_changes(keys))?;
    core(staff.with_dynamics(dynamics))
}

pub(in crate::import) fn project(
    mut data: ScoreData,
    candidate: &mut Candidate,
) -> Result<(Project, Vec<Association>), Issue> {
    if data.parts.is_empty() || data.parts.len() > PART_LIMIT {
        return Err(Issue::new(
            "partLimit",
            "A score must have between 1 and 32 parts.",
        ));
    }
    let qualification = candidate.gp_qualification.take();
    let beat_text_proof = qualification
        .as_ref()
        .and_then(|proof| proof.written_beat_text.as_ref());
    if let Some((proof, qualification)) = beat_text_proof.zip(qualification.as_ref()) {
        // Validate marks before construction can discard fields on rests or graces.
        proof.check(&mut data, &candidate.report, qualification)?;
    }
    let pick_proof = qualification
        .as_ref()
        .and_then(|proof| proof.written_pick_stroke.as_ref());
    if let Some((proof, qualification)) = pick_proof.zip(qualification.as_ref()) {
        // This checks rests and grace events before construction can discard their fields.
        proof.check(&mut data, &candidate.report, qualification)?;
    }
    let bend_location = qualification
        .as_ref()
        .and_then(|qualification| {
            qualification
                .written_bends
                .as_ref()
                .map(|proof| (proof, qualification))
        })
        .map(|(proof, qualification)| proof.check(&data, &candidate.report, qualification))
        .transpose()?;
    let transition_proof = qualification
        .as_ref()
        .and_then(|proof| proof.written_transitions.as_ref());
    let transition_claims = candidate
        .report
        .capabilities
        .iter()
        .filter(|name| *name == transitions::CAPABILITY)
        .count();
    if transition_claims != usize::from(transition_proof.is_some())
        || data.gp_transitions.is_empty() == transition_proof.is_some()
        || candidate.report.has_worker_preview(transitions::NOTICE)
        || transition_proof.is_some() && candidate.report.has_worker_preview(vibrato::NOTICE)
    {
        return Err(transitions::proof_issue(None));
    }
    if let Some((proof, qualification)) = transition_proof.zip(qualification.as_ref()) {
        proof.check(&data, &candidate.report, qualification)?;
    }
    let gp_source = !matches!(
        candidate.source().format,
        SourceFormat::MusicXml | SourceFormat::Mxl
    );
    let vibrato_proof = qualification
        .as_ref()
        .and_then(|proof| proof.written_vibrato.as_ref());
    let vibrato_claims = candidate
        .report
        .capabilities
        .iter()
        .filter(|name| *name == vibrato::CAPABILITY)
        .count();
    if vibrato_claims != usize::from(vibrato_proof.is_some())
        || candidate.report.has_worker_preview(vibrato::NOTICE)
    {
        return Err(vibrato::proof_issue(None));
    }
    if let Some((proof, qualification)) = vibrato_proof.zip(qualification.as_ref()) {
        proof.check(&mut data, &candidate.report, qualification)?;
    } else if data.has_written_vibrato() {
        return Err(vibrato::proof_issue(None));
    }
    let changing_proof = qualification
        .as_ref()
        .and_then(|proof| proof.changing_dynamics.as_ref());
    let changing_claims = candidate
        .report
        .capabilities
        .iter()
        .filter(|name| *name == dynamics::CAPABILITY)
        .count();
    if changing_claims != usize::from(changing_proof.is_some()) {
        return Err(dynamics::proof_issue(None));
    }
    if let Some((proof, qualification)) = changing_proof.zip(qualification.as_ref()) {
        proof
            .check(&data, candidate.source(), qualification)
            .map_err(dynamics::proof_issue)?;
    }
    let paired_proof = qualification
        .as_ref()
        .and_then(|proof| proof.paired_voices.as_ref());
    let claims_pair = candidate
        .report
        .capabilities
        .iter()
        .any(|name| name == pair::CAPABILITY);
    let numbered_gp = gp_source
        && data
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .any(|staff| staff.voices.keys().any(|voice| *voice != 1));
    if claims_pair != paired_proof.is_some() || numbered_gp != claims_pair {
        return Err(pair::proof_issue(None));
    }
    let blank_proof = qualification
        .as_ref()
        .and_then(|proof| proof.blank_suffix.as_ref());
    let claims_blanks = candidate
        .report
        .capabilities
        .iter()
        .any(|name| name == "gpBlankSuffix");
    if claims_blanks != blank_proof.is_some() {
        return Err(blank_proof_issue(None));
    }
    let blank_start = blank_proof
        .map(|proof| proof.check(&data, candidate.source()))
        .transpose()?;
    let explicit_modern = candidate.source().modern_gp_version().is_some();
    let tied_proof = qualification.as_ref().and_then(|proof| proof.ties.as_ref());
    let marked_proof = qualification
        .as_ref()
        .and_then(|proof| proof.marks.as_ref());
    let notes = || {
        data.parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| staff.voices.values().flatten())
            .flat_map(|event| event.notes.iter().map(|note| (event.grace, note)))
    };
    // Check derived coordinates before using note locations in proof errors.
    let qualification = match qualification.as_ref() {
        Some(proof) => match proof.check(&data, candidate) {
            Ok(()) => Some(proof),
            Err(location) if pick_proof.is_some() => {
                return Err(pick::proof_issue(location));
            }
            Err(location) if beat_text_proof.is_some() => {
                return Err(annotations::proof_issue(location));
            }
            Err(location) if bend_location.is_some() => {
                return Err(bends::proof_issue(location));
            }
            Err(location) if transition_proof.is_some() => {
                return Err(transitions::proof_issue(location));
            }
            Err(location) if vibrato_proof.is_some() => {
                return Err(vibrato::proof_issue(location));
            }
            Err(location) if changing_proof.is_some() => {
                return Err(dynamics::proof_issue(location));
            }
            Err(location) if paired_proof.is_some() => return Err(pair::proof_issue(location)),
            Err(location) if blank_start.is_some() => return Err(blank_proof_issue(location)),
            Err(location) if marked_proof.is_some() => return Err(mark_proof_issue(location)),
            Err(location) if proof.electric_setup.is_some() => {
                return Err(electric_proof_issue(location));
            }
            Err(location) if tied_proof.is_some() => return Err(tie_proof_issue(location)),
            Err(_) => None,
        },
        None => None,
    };
    if let Some(proof) = marked_proof {
        proof.check(candidate.source(), notes())?;
    } else if notes().any(|(_, note)| note.mark.is_some()) {
        return Err(mark_proof_issue(None));
    }
    let claims_ties = candidate
        .report
        .capabilities
        .iter()
        .any(|name| name == GP_TIE_OCCURRENCES);
    if claims_ties != tied_proof.is_some() {
        return Err(tie_proof_issue(None));
    }
    if let Some(proof) = tied_proof {
        proof.check(&data, candidate.source(), blank_start)?;
    } else if gp_source && notes().any(|(_, note)| note.tie_start || note.tie_stop) {
        return Err(tie_proof_issue(None));
    }
    let multipart = data.parts.len() > 1;
    let needs_part_display = multipart && qualification.is_none();
    // Give the located pickup or repeat refusal priority over the part fallback.
    let defer_part_display = needs_part_display
        && candidate.source().modern_gp_version().is_some()
        && data.bars.iter().any(Bar::has_pickup_or_repeat);
    if needs_part_display && !defer_part_display {
        part_display(candidate);
    }
    let tail_measure = qualification
        .as_ref()
        .map(|proof| proof.proven_tail(&data))
        .transpose()?
        .flatten();
    let qualified =
        qualification.is_some_and(|proof| !proof.final_trailing_gap || tail_measure.is_some());
    let electric = qualification.is_some_and(|proof| proof.electric_setup.is_some());
    let mut deferred = DeferredGpDisplay::default();
    let timeline = timeline(&data, candidate, qualified.then_some(&mut deferred))?;
    if defer_part_display {
        part_display(candidate);
    }
    let mut parts = Vec::new();
    let mut alloc = Allocation {
        transition_notes: transition_proof.map(|_| HashMap::new()),
        ..Allocation::default()
    };
    for (part_index, part) in data.parts.into_iter().enumerate() {
        if part.staves.is_empty() || part.staves.len() > STAFF_LIMIT {
            return Err(Issue::new(
                "staffLimit",
                "A part must have between 1 and 8 staves.",
            ));
        }
        let instrument = instrument(&part, electric)?;
        let standard_setup = instrument.fretted().is_some_and(|fretted| {
            fretted.capo().fret() == 0 && fretted.tuning() == &Tuning::standard_guitar()
        });
        let editable_guitar = instrument.fretted().is_some_and(|fretted| {
            if !electric && !standard_setup {
                candidate.loss(
                    "tuningDisplay",
                    "The capo and alternate tuning are preserved. The editor does not draw them.",
                    None,
                );
            }
            (electric || fretted.tuning().open_strings().len() == 6)
                && fretted.transposition() == Transposition::OCTAVE_DOWN
        });
        let single_staff = part.staves.len() == 1;
        let numbered_xml = !gp_source && !multipart && standard_setup;
        let paired_gp = qualified && paired_proof.is_some();
        let editable_voices = single_staff && {
            let voices = &part.staves[0].voices;
            voices.contains_key(&1)
                && (voices.len() == 1
                    || paired_gp && voices.keys().copied().eq([1, 2])
                    || numbered_xml
                        && voices.iter().all(|(&voice, events)| {
                            voice == 1
                                || (2..=4).contains(&voice)
                                    && events.iter().any(|event| event.grace.is_none())
                        }))
        };
        if !editable_guitar || !editable_voices {
            if claims_pair {
                return Err(pair::proof_issue(None));
            }
            let message = if gp_source {
                "Editing requires a supported octave-transposing guitar setup on one staff in voice 1."
            } else {
                "Editing requires a supported octave-transposing guitar setup on one staff, with voice 1 and written events in any additional voices 2 through 4."
            };
            candidate.loss("editorProfile", message, None);
        }
        if editable_guitar && single_staff {
            let voices = &part.staves[0].voices;
            let first_voice = voices.get(&1).map_or(&[][..], Vec::as_slice);
            let occupied = written_measures(first_voice, data.bars.len());
            for (index, _) in occupied.iter().enumerate().filter(|&(index, occupied)| {
                !occupied && blank_start.is_none_or(|start| index < start)
            }) {
                let location = Location {
                    measure: index as u16 + 1,
                    ..Location::default()
                };
                if explicit_modern && candidate.report.editable {
                    return Err(blank_proof_issue(Some(location)));
                }
                candidate.loss(
                    "emptyMeasure",
                    "Every editable measure needs explicit notes or written rests.",
                    Some(location),
                );
            }
            if (numbered_xml || paired_gp) && editable_voices {
                for (&voice, events) in voices.range(2..) {
                    for (index, present) in written_measures(events, data.bars.len())
                        .into_iter()
                        .enumerate()
                    {
                        // Core fill diagnostics cover partial lanes with events.
                        // An omitted lane leaves no event to diagnose in this bar.
                        if !present {
                            incomplete_rhythm(
                                candidate,
                                Some(Location {
                                    voice,
                                    measure: index as u16 + 1,
                                    ..Location::default()
                                }),
                            );
                        }
                    }
                }
            }
        }
        let mut staves = Vec::new();
        for (staff_index, staff_data) in part.staves.into_iter().enumerate() {
            let scope = if multipart {
                Location {
                    part: part_index as u16 + 1,
                    staff: staff_index as u8 + 1,
                    ..Location::default()
                }
            } else {
                Location::default()
            };
            staves.push(staff(
                staff_data,
                &instrument,
                data.bars.len(),
                &mut alloc,
                candidate,
                qualified.then_some(&mut deferred),
                scope,
            )?);
        }
        parts.push(core(Part::new(
            core(PartId::new(alloc.id()))?,
            instrument,
            staves,
        ))?);
    }
    let project_id = core(ProjectId::new(alloc.id()))?;
    let score = core(core(Score::new(parts))?.with_ties(alloc.ties))?;
    let score = if let Some((proof, notes)) = transition_proof.zip(alloc.transition_notes.as_ref())
    {
        core(score.with_transitions(proof.bind(notes)?))?
    } else {
        score
    };
    let locations: HashMap<_, _> = alloc
        .associations
        .iter()
        .map(|association| (association.note, association.location))
        .collect();
    if transition_proof.is_some() && vibrato_proof.is_some() {
        transitions::Proof::check_combined_endpoints(&score, &locations)?;
    }
    let mut project = core(Project::new(project_id, timeline, Some(score)))?;
    let measure_numbers: HashMap<_, _> = project
        .timeline()
        .measures()
        .iter()
        .enumerate()
        .map(|(index, measure)| (measure.id(), index as u16 + 1))
        .collect();
    let mut tail = None;
    for diagnostic in project.diagnostics() {
        use librecompose_project_core::Diagnostic::*;
        let (code, message, note) = match *diagnostic {
            FingeringConflict { note } => (
                "fingeringConflict",
                "The source pitch contradicts its string, fret, tuning or capo. Both are preserved for review.",
                Some(note),
            ),
            FretOutOfRange { note } => (
                "fretRange",
                "The source stop is outside the editor's fretboard.",
                Some(note),
            ),
            StringConflict { note, .. } => (
                "stringConflict",
                "The source assigns overlapping notes to one string.",
                Some(note),
            ),
            UnmappedPercussionSound { note, .. } => (
                "unmappedPercussion",
                "This named sound has no MIDI mapping.",
                Some(note),
            ),
            IncompleteVoice { measure, .. } if Some(measure) == tail_measure => {
                tail = Some(Location {
                    part: 1,
                    staff: 1,
                    voice: 1,
                    measure: data.bars.len() as u16,
                    element: 0,
                });
                continue;
            }
            IncompleteMeasure { measure, .. } | IncompleteVoice { measure, .. } => {
                let location = measure_numbers.get(&measure).map(|&number| Location {
                    measure: number,
                    ..Location::default()
                });
                incomplete_rhythm(candidate, location);
                continue;
            }
        };
        let location = note.and_then(|id| locations.get(&id).copied());
        candidate.loss(code, message, location);
    }
    if qualified && candidate.report.editable {
        if let (Some(location), [written]) = (deferred.tempo, project.timeline().written_tempos()) {
            let timeline = core(project.timeline().clone().with_written_tempos(Vec::new()))?
                .with_tempo(TempoMap::constant(written.mark()));
            project = core(Project::new(project_id, timeline, project.score().cloned()))?;
            candidate
                .report
                .capabilities
                .retain(|name| name != "writtenTempo");
            candidate
                .report
                .capabilities
                .push("openingPlaybackTempo".into());
            candidate.warning(
                "gpTempoAppearance",
                "The opening quarter-note rate is kept for playback. The printed metronome marking, visibility and any tempo label are omitted.",
                Some(location),
            );
        }
        deferred.dynamics.dedup_by_key(|location| location.part);
        for location in deferred.dynamics {
            candidate.warning(
                "gpDynamicsAppearance",
                if changing_proof.is_some() {
                    "Written dynamics are kept for playback. Attacks show their marks on the score, and marks on written rests are available in the Written dynamics list."
                } else {
                    "The uniform written dynamics are kept for playback and shown at note or chord attacks. Their original placement and appearance may differ."
                },
                Some(location),
            );
        }
        if let Some(location) = tail {
            candidate.warning(
                "gpTrailingGap",
                "The last measure ends with unfilled time. The editor keeps that gap distinct from a written rest.",
                Some(location),
            );
        }
    } else {
        if let Some(location) = deferred.tempo {
            tempo_display(candidate, location);
        }
        for location in deferred.dynamics {
            dynamic_display(candidate, location);
        }
        if tail.is_some() {
            incomplete_rhythm(candidate, tail);
        }
    }
    if let Some(proof) = blank_proof {
        let measures = if proof.measure_count == 1 {
            "measure"
        } else {
            "measures"
        };
        candidate.warning(
            "gpBlankSuffix",
            format!(
                "The score ends with {} blank {measures} on every guitar part, starting at measure {}.",
                proof.measure_count, proof.first_measure
            ),
            Some(Location {
                measure: proof.first_measure,
                ..Location::default()
            }),
        );
    }
    let supported_ties = candidate.report.editable
        && !data.bars.iter().any(Bar::has_pickup_or_repeat)
        && alloc.tie_locations.iter().all(|&(_, fretted)| fretted);
    if !supported_ties {
        for (location, _) in alloc.tie_locations {
            candidate.loss(
                "tieDisplay",
                "The tie is preserved for review. Editing requires a complete linear fretted score.",
                Some(location),
            );
        }
    }
    if transition_proof.is_some() && candidate.report.editable {
        candidate.warning(
            transitions::NOTICE,
            "Slides glide into the next note. Only Shift slide picks it again. Hammer-ons and Pull-offs change pitch without another pick.",
            None,
        );
    }
    if vibrato_proof.is_some() && candidate.report.editable {
        candidate.warning(
            vibrato::NOTICE,
            "Written vibrato is preserved on its notes and attacks. It modulates preview pitch on sounding tones.",
            None,
        );
    }
    if let Some(location) = bend_location.filter(|_| candidate.report.editable) {
        if candidate.report.diagnostics.len() >= DETAIL_LIMIT {
            return Err(bends::proof_issue(Some(location)));
        }
        candidate.warning(
            bends::NOTICE,
            "The original bend shape is preserved on its fretted note and changes pitch in MIDI preview.",
            Some(location),
        );
    }
    if let Some(proof) = marked_proof.filter(|_| candidate.report.editable) {
        for kind in GpMark::ALL {
            if let Some(location) = proof.first_location(kind) {
                let (capability, code, message) = kind.preview_disclosure();
                candidate.report.capabilities.push(capability.into());
                candidate.warning(code, message, Some(location));
            }
        }
    }
    if pick_proof.is_some() && !candidate.report.editable {
        return Err(pick::proof_issue(None));
    }
    if let Some(proof) = beat_text_proof {
        if !candidate.report.editable {
            return Err(annotations::proof_issue(None));
        }
        proof.check_project(&project)?;
    }
    Ok((project, alloc.associations))
}
