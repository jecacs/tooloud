//! Provisional snapshot format. Domain values enter only through constructors.

use std::{fmt, io, sync::Arc};

use librecompose_project_core::*;
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, IgnoredAny, SeqAccess, Visitor},
};
use sha2::{Digest as _, Sha256};

use crate::Error;

#[cfg(test)]
mod fretted_technique_tests;
#[cfg(test)]
mod repeat_tests;

pub(crate) const MAX_SNAPSHOT: usize = 8 * 1024 * 1024;
const FORMAT: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Hex<const N: usize>(pub [u8; N]);

impl<const N: usize> Serialize for Hex<N> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut encoded = String::with_capacity(N * 2);
        for byte in self.0 {
            use fmt::Write;
            write!(encoded, "{byte:02x}").expect("writing to a String succeeds");
        }
        serializer.serialize_str(&encoded)
    }
}

impl<'de, const N: usize> Deserialize<'de> for Hex<N> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let encoded = <&str>::deserialize(deserializer)?;
        let bytes = encoded.as_bytes();
        if bytes.len() != N * 2 || !bytes.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(de::Error::custom(
                "expected fixed-width lowercase hexadecimal",
            ));
        }
        let mut result = [0; N];
        for (byte, pair) in result.iter_mut().zip(bytes.as_chunks::<2>().0) {
            let digit = |b| if b <= b'9' { b - b'0' } else { b - b'a' + 10 };
            *byte = (digit(pair[0]) << 4) | digit(pair[1]);
        }
        Ok(Self(result))
    }
}

#[derive(Serialize)]
#[serde(transparent)]
pub(crate) struct List<T, const N: usize>(pub Vec<T>);

impl<T, const N: usize> List<T, N> {
    fn empty() -> Self {
        Self(Vec::new())
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn map_from<U>(
        input: &[U],
        convert: impl FnMut(&U) -> Result<T, Error>,
    ) -> Result<Self, Error> {
        if input.len() > N {
            return Err(Error::Limit("snapshot collection"));
        }
        input
            .iter()
            .map(convert)
            .collect::<Result<_, _>>()
            .map(Self)
    }

    fn unpack<U>(self, convert: impl FnMut(T) -> Result<U, Error>) -> Result<Vec<U>, Error> {
        self.0.into_iter().map(convert).collect()
    }
}

impl<'de, T: Deserialize<'de>, const N: usize> Deserialize<'de> for List<T, N> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Bounded<T, const N: usize>(std::marker::PhantomData<T>);

        impl<'de, T: Deserialize<'de>, const N: usize> Visitor<'de> for Bounded<T, N> {
            type Value = List<T, N>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(formatter, "an array of at most {N} items")
            }

            fn visit_seq<S: SeqAccess<'de>>(
                self,
                mut sequence: S,
            ) -> Result<Self::Value, S::Error> {
                if sequence.size_hint().is_some_and(|size| size > N) {
                    return Err(de::Error::custom("snapshot collection is too long"));
                }
                let mut values = Vec::new();
                while values.len() < N {
                    let Some(value) = sequence.next_element()? else {
                        return Ok(List(values));
                    };
                    values.push(value);
                }
                if sequence.next_element::<IgnoredAny>()?.is_some() {
                    return Err(de::Error::custom("snapshot collection is too long"));
                }
                Ok(List(values))
            }
        }

        deserializer.deserialize_seq(Bounded::<T, N>(std::marker::PhantomData))
    }
}

/// SHA-256 digest of the canonical bytes of a record or media original.
pub type Digest = [u8; 32];

pub(crate) fn digest(bytes: &[u8]) -> Digest {
    Sha256::digest(bytes).into()
}

struct BoundedBytes<const N: usize>(Vec<u8>);

impl<const N: usize> io::Write for BoundedBytes<N> {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        if input.len() > N - self.0.len() {
            return Err(io::Error::other("project record byte limit"));
        }
        self.0.extend_from_slice(input);
        Ok(input.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) fn encode<const N: usize>(record: &impl Serialize) -> Result<Vec<u8>, Error> {
    let mut buffer = BoundedBytes::<N>(Vec::new());
    serde_json::to_writer(&mut buffer, record).map_err(|error| {
        if error.is_io() {
            Error::Limit("record bytes")
        } else {
            Error::Json(error)
        }
    })?;
    Ok(buffer.0)
}

#[derive(Clone)]
pub(crate) struct Snapshot {
    pub project: Project,
    pub payload: Arc<[u8]>,
    pub digest: Digest,
}

impl Snapshot {
    pub fn new(project: Project) -> Result<Self, Error> {
        let record = Document::from_project(&project)?;
        let payload = encode::<MAX_SNAPSHOT>(&record)?;
        let digest = digest(&payload);
        Ok(Self {
            project,
            payload: payload.into(),
            digest,
        })
    }

    pub fn load(payload: Vec<u8>, expected: Digest) -> Result<Self, Error> {
        if payload.len() > MAX_SNAPSHOT {
            return Err(Error::Limit("snapshot bytes"));
        }
        if digest(&payload) != expected {
            return Err(Error::Invalid("snapshot checksum"));
        }
        let project = serde_json::from_slice::<Document>(&payload)?.into_project()?;
        // Checked constructors can canonicalize input. Reject drift from the
        // persisted representation (including silently replaced exact values).
        let canonical = Self::new(project)?;
        if canonical.payload.as_ref() != payload {
            return Err(Error::Invalid("noncanonical snapshot"));
        }
        Ok(canonical)
    }
}

type Id = Hex<16>;

/// Decodes a present field without accepting null as absence.
pub(crate) fn read_present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

type RepeatSectionsRecord = List<RepeatSectionRecord, { Timeline::MAX_STORED_REPEAT_OCCURRENCES }>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    id: Id,
    revision: Hex<8>,
    watermark: Id,
    measures: List<MeasureRecord, { Timeline::MAX_OCCURRENCES }>,
    form: List<Id, { Timeline::MAX_OCCURRENCES }>,
    tempos: List<TempoRecord, { TempoMap::MAX_CHANGES }>,
    score: Option<ScoreRecord>,
    sources: List<SourceRecord, { Media::MAX_SOURCES }>,
    tracks: List<TrackRecord, { Media::MAX_TRACKS }>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "SongMetadataRecord::present"
    )]
    song_metadata: Option<SongMetadataRecord>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_present"
    )]
    repeat_sections: Option<RepeatSectionsRecord>,
}

impl Document {
    fn from_project(project: &Project) -> Result<Self, Error> {
        let timeline = project.timeline();
        let unsupported = || Error::Unsupported("authored repeat markers or written tempos");
        if !timeline.written_tempos().is_empty() {
            return Err(unsupported());
        }
        let repeat_sections = if timeline.repeat_markers().is_empty() {
            None
        } else {
            if timeline.form().len() > Timeline::MAX_STORED_REPEAT_OCCURRENCES {
                return Err(Error::Limit("repeat form"));
            }
            let sections = timeline.repeat_sections().ok_or_else(unsupported)?;
            if !project.has_repeat_editing_profile() {
                return Err(Error::Unsupported("marked repeat project profile"));
            }
            Some(List(
                sections
                    .into_iter()
                    .map(RepeatSectionRecord::from)
                    .collect(),
            ))
        };
        Ok(Self {
            version: FORMAT,
            id: Hex(project.id().to_bytes()),
            revision: Hex(project.revision().get().to_be_bytes()),
            watermark: Hex(project.identity_watermark()),
            measures: List::map_from(timeline.measures(), |m| {
                Ok(MeasureRecord {
                    id: Hex(m.id().to_bytes()),
                    length: m.actual_length().value().into(),
                    meter: m
                        .time_signature()
                        .map(|meter| (meter.numerator(), meter.denominator())),
                    pickup: m.is_pickup(),
                    section: timeline
                        .section_label(m.id())
                        .cloned()
                        .map(SectionLabelRecord),
                })
            })?,
            form: List(timeline.form().map(|m| Hex(m.to_bytes())).collect()),
            tempos: List::map_from(timeline.tempo().changes(), |tempo| {
                Ok(TempoRecord {
                    at: tempo.at().quarters().into(),
                    beat: tempo.mark().beat().into(),
                    per_minute: tempo.mark().per_minute().into(),
                })
            })?,
            score: project.score().map(ScoreRecord::from_score).transpose()?,
            sources: List::map_from(project.media().sources(), |source| {
                Ok(SourceRecord {
                    id: Hex(source.id().to_bytes()),
                    hertz: source.rate().hertz(),
                    frames: source.frames(),
                })
            })?,
            tracks: List::map_from(project.media().tracks(), TrackRecord::from_track)?,
            song_metadata: (!project.song_metadata().is_empty())
                .then(|| SongMetadataRecord::from(project.song_metadata())),
            repeat_sections,
        })
    }

    fn into_project(self) -> Result<Project, Error> {
        if self.version != FORMAT {
            return Err(Error::Format);
        }
        if self.repeat_sections.is_some()
            && (self.measures.0.len() > Timeline::MAX_STORED_REPEAT_OCCURRENCES
                || self.form.0.len() > Timeline::MAX_STORED_REPEAT_OCCURRENCES)
        {
            return Err(Error::Limit("repeat form"));
        }
        let mut sections = Vec::new();
        let measures = self.measures.unpack(|mut record| {
            let section = record.section.take();
            let measure = record.into_measure()?;
            if let Some(SectionLabelRecord(label)) = section {
                sections.push((measure.id(), label));
            }
            Ok(measure)
        })?;
        let timeline = Timeline::new(measures)?
            .with_section_labels(sections)?
            .with_tempo(TempoMap::new(
                self.tempos.unpack(TempoRecord::into_change)?,
            )?);
        let timeline = match self.repeat_sections {
            Some(sections) => {
                if sections.is_empty() {
                    return Err(Error::Invalid("empty repeat sections"));
                }
                let sections = sections.unpack(RepeatSectionRecord::into_section)?;
                let marked = timeline
                    .with_repeat_sections_limit(&sections, Timeline::MAX_STORED_REPEAT_OCCURRENCES)
                    .map_err(|error| match error {
                        StructureError::FormTooLong => Error::Limit("repeat form"),
                        _ => Error::from(error),
                    })?;
                if !marked
                    .form()
                    .map(|id| id.to_bytes())
                    .eq(self.form.0.into_iter().map(|id| id.0))
                {
                    return Err(Error::Invalid("repeat sections disagree with form"));
                }
                marked
            }
            None => timeline.with_form(self.form.unpack(|id| Ok(MeasureId::from_bytes(id.0)?))?)?,
        };
        let score = self.score.map(ScoreRecord::into_score).transpose()?;
        let media = Media::new(
            self.sources.unpack(|s| {
                Ok(Source::new(
                    SourceId::from_bytes(s.id.0)?,
                    SampleRate::new(s.hertz)?,
                    s.frames,
                )?)
            })?,
            self.tracks.unpack(TrackRecord::into_track)?,
        )?;
        let metadata = self
            .song_metadata
            .map(SongMetadataRecord::into_metadata)
            .transpose()?
            .unwrap_or_default();
        let project =
            Project::with_media(ProjectId::from_bytes(self.id.0)?, timeline, score, media)?
                .with_song_metadata(metadata);
        Ok(project.resume(
            Revision::new(u64::from_be_bytes(self.revision.0)),
            self.watermark.0,
        )?)
    }
}

/// Compact whole-section boundaries shared by snapshots and operations.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum RepeatSectionRecord {
    Counted {
        start: Id,
        end: Id,
        times: u8,
    },
    Alternate {
        start: Id,
        first: Id,
        second: Id,
        last: Id,
    },
}

impl From<RepeatSection> for RepeatSectionRecord {
    fn from(section: RepeatSection) -> Self {
        let start = Hex(section.start.to_bytes());
        match section.kind {
            RepeatSectionKind::Counted { end, times } => Self::Counted {
                start,
                end: Hex(end.to_bytes()),
                times: times.get(),
            },
            RepeatSectionKind::Alternate {
                first,
                second,
                last,
            } => Self::Alternate {
                start,
                first: Hex(first.to_bytes()),
                second: Hex(second.to_bytes()),
                last: Hex(last.to_bytes()),
            },
        }
    }
}

impl RepeatSectionRecord {
    pub(crate) fn into_section(self) -> Result<RepeatSection, Error> {
        let (start, kind) = match self {
            Self::Counted { start, end, times } => (
                start,
                RepeatSectionKind::Counted {
                    end: MeasureId::from_bytes(end.0)?,
                    times: RepeatCount::new(times)?,
                },
            ),
            Self::Alternate {
                start,
                first,
                second,
                last,
            } => (
                start,
                RepeatSectionKind::Alternate {
                    first: MeasureId::from_bytes(first.0)?,
                    second: MeasureId::from_bytes(second.0)?,
                    last: MeasureId::from_bytes(last.0)?,
                },
            ),
        };
        Ok(RepeatSection {
            start: MeasureId::from_bytes(start.0)?,
            kind,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SongMetadataRecord {
    title: String,
    artist: String,
    author: String,
}

impl From<&SongMetadata> for SongMetadataRecord {
    fn from(metadata: &SongMetadata) -> Self {
        Self {
            title: metadata.title().into(),
            artist: metadata.artist().into(),
            author: metadata.author().into(),
        }
    }
}

impl SongMetadataRecord {
    fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Self>, D::Error> {
        Self::read(deserializer).map(Some)
    }

    pub(crate) fn read<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Serde's original error can contain an unexpected key or string.
        Self::deserialize(deserializer)
            .map_err(|_| de::Error::custom("invalid song metadata object"))
    }

    pub(crate) fn into_metadata(self) -> Result<SongMetadata, Error> {
        Ok(SongMetadata::new(&self.title, &self.artist, &self.author)?)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MeasureRecord {
    id: Id,
    length: Fraction,
    meter: Option<(u8, u8)>,
    pickup: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "SectionLabelRecord::present"
    )]
    section: Option<SectionLabelRecord>,
}

pub(crate) struct SectionLabelRecord(pub(crate) SectionLabel);

impl SectionLabelRecord {
    fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Self>, D::Error> {
        Self::deserialize(deserializer).map(Some)
    }
}

impl Serialize for SectionLabelRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.as_str())
    }
}

impl<'de> Deserialize<'de> for SectionLabelRecord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let invalid = |_| de::Error::custom("invalid section label");
        let text = String::deserialize(deserializer).map_err(invalid)?;
        SectionLabel::new(&text)
            .map(Self)
            .map_err(|_| de::Error::custom("invalid section label"))
    }
}

pub(crate) struct BeatTextRecord(pub(crate) BeatText);

impl Serialize for BeatTextRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.as_str())
    }
}

impl<'de> Deserialize<'de> for BeatTextRecord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)
            .map_err(|_| de::Error::custom("invalid beat text"))?;
        BeatText::new(&text)
            .map(Self)
            .map_err(|_| de::Error::custom("invalid beat text"))
    }
}

impl MeasureRecord {
    fn into_measure(self) -> Result<Measure, Error> {
        let id = MeasureId::from_bytes(self.id.0)?;
        let length = OrdinaryLength::new(self.length.into_rational()?)?;
        match (self.meter, self.pickup) {
            (Some((top, bottom)), pickup) => Ok(Measure::with_meter(
                id,
                length,
                TimeSignature::new(top, bottom)?,
                if pickup {
                    MeasureKind::Pickup
                } else {
                    MeasureKind::Regular
                },
            )?),
            (None, false) => Ok(Measure::new(id, length)),
            (None, true) => Err(Error::Invalid("pickup without meter")),
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Fraction(i64, u64);

impl From<Rational> for Fraction {
    fn from(value: Rational) -> Self {
        Self(value.numerator(), value.denominator())
    }
}

impl Fraction {
    pub(crate) fn into_rational(self) -> Result<Rational, Error> {
        Ok(Rational::new(self.0, self.1)?)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TempoRecord {
    at: Fraction,
    beat: Rhythm,
    per_minute: Fraction,
}

impl TempoRecord {
    fn into_change(self) -> Result<TempoChange, Error> {
        Ok(TempoChange::new(
            PerformancePosition::new(self.at.into_rational()?),
            TempoMark::new(self.beat.into_written()?, self.per_minute.into_rational()?)?,
        ))
    }
}

macro_rules! wire_enum {
    ($visibility:vis $wire:ident, $domain:ident, $($variant:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        $visibility enum $wire { $($variant),+ }

        impl From<$domain> for $wire {
            fn from(value: $domain) -> Self {
                match value { $($domain::$variant => Self::$variant),+ }
            }
        }

        impl From<$wire> for $domain {
            fn from(value: $wire) -> Self {
                match value { $($wire::$variant => Self::$variant),+ }
            }
        }
    };
}

wire_enum!(
    Base,
    NoteValue,
    Whole,
    Half,
    Quarter,
    Eighth,
    Sixteenth,
    ThirtySecond,
    SixtyFourth,
    HundredTwentyEighth
);
wire_enum!(Letter, Step, C, D, E, F, G, A, B);
wire_enum!(
    Accidental,
    Alteration,
    DoubleFlat,
    Flat,
    Natural,
    Sharp,
    DoubleSharp
);
wire_enum!(
    pub(crate) ClefRecord,
    Clef,
    Treble,
    Bass,
    Alto,
    Tenor,
    TrebleOctaveDown,
    BassOctaveDown,
    Percussion
);
wire_enum!(pub(crate) Level, Dynamic, Ppp, Pp, P, Mp, Mf, F, Ff, Fff);

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Rhythm(Base, u8, Option<(u16, u16)>);

impl From<WrittenValue> for Rhythm {
    fn from(value: WrittenValue) -> Self {
        Self(
            value.base().into(),
            value.dots(),
            value.tuplet().map(|t| (t.actual(), t.normal())),
        )
    }
}

impl Rhythm {
    pub(crate) fn into_written(self) -> Result<WrittenValue, Error> {
        match self.2 {
            Some((actual, normal)) => Ok(WrittenValue::with_tuplet(
                self.0.into(),
                self.1,
                TupletRatio::new(actual, normal)?,
            )?),
            None => Ok(WrittenValue::new(self.0.into(), self.1)?),
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Position(Id, Fraction);

impl From<MeasurePosition> for Position {
    fn from(value: MeasurePosition) -> Self {
        Self(
            Hex(value.measure().to_bytes()),
            value.offset().value().into(),
        )
    }
}

impl Position {
    pub(crate) fn into_position(self) -> Result<MeasurePosition, Error> {
        Ok(MeasurePosition::new(
            MeasureId::from_bytes(self.0.0)?,
            LocalOffset::new(self.1.into_rational()?)?,
        ))
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Pitch(Letter, Accidental, i8);

impl From<SpelledPitch> for Pitch {
    fn from(pitch: SpelledPitch) -> Self {
        Self(
            pitch.step().into(),
            pitch.alteration().into(),
            pitch.octave(),
        )
    }
}

impl Pitch {
    pub(crate) fn into_pitch(self) -> Result<SpelledPitch, Error> {
        Ok(SpelledPitch::new(self.0.into(), self.1.into(), self.2)?)
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Stop(u8, u8);

impl From<Fingering> for Stop {
    fn from(stop: Fingering) -> Self {
        Self(stop.string().get(), stop.fret().get())
    }
}

impl Stop {
    pub(crate) fn into_stop(self) -> Result<Fingering, Error> {
        Ok(Fingering::new(
            StringNumber::new(self.0)?,
            Fret::new(self.1),
        ))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScoreRecord {
    parts: List<PartRecord, { Score::MAX_PARTS }>,
    #[serde(default = "List::empty", skip_serializing_if = "List::is_empty")]
    ties: List<(Id, Id), { Score::MAX_TIES }>,
    #[serde(default = "List::empty", skip_serializing_if = "List::is_empty")]
    transitions: List<(Id, Id, TransitionKindRecord), { Score::MAX_TRANSITIONS }>,
}

/// Durable transition names shared by snapshots and edits. Only edits can clear a mark.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TransitionKindRecord {
    ShiftSlide,
    LegatoSlide,
    HammerOn,
    PullOff,
    Off,
}

impl From<Option<TransitionKind>> for TransitionKindRecord {
    fn from(kind: Option<TransitionKind>) -> Self {
        match kind {
            Some(TransitionKind::ShiftSlide) => Self::ShiftSlide,
            Some(TransitionKind::LegatoSlide) => Self::LegatoSlide,
            Some(TransitionKind::HammerOn) => Self::HammerOn,
            Some(TransitionKind::PullOff) => Self::PullOff,
            None => Self::Off,
        }
    }
}

impl From<TransitionKindRecord> for Option<TransitionKind> {
    fn from(kind: TransitionKindRecord) -> Self {
        match kind {
            TransitionKindRecord::ShiftSlide => Some(TransitionKind::ShiftSlide),
            TransitionKindRecord::LegatoSlide => Some(TransitionKind::LegatoSlide),
            TransitionKindRecord::HammerOn => Some(TransitionKind::HammerOn),
            TransitionKindRecord::PullOff => Some(TransitionKind::PullOff),
            TransitionKindRecord::Off => None,
        }
    }
}

impl ScoreRecord {
    fn from_score(score: &Score) -> Result<Self, Error> {
        Ok(Self {
            parts: List::map_from(score.parts(), PartRecord::from_part)?,
            ties: List::map_from(score.ties(), |tie| {
                Ok((Hex(tie.from().to_bytes()), Hex(tie.to().to_bytes())))
            })?,
            transitions: List::map_from(score.transitions(), |transition| {
                Ok((
                    Hex(transition.from().to_bytes()),
                    Hex(transition.to().to_bytes()),
                    Some(transition.kind()).into(),
                ))
            })?,
        })
    }

    fn into_score(self) -> Result<Score, Error> {
        let score = Score::new(self.parts.unpack(PartRecord::into_part)?)?;
        let ties = self.ties.unpack(|(from, to)| {
            Ok(Tie::new(
                NoteId::from_bytes(from.0)?,
                NoteId::from_bytes(to.0)?,
            ))
        })?;
        let score = score.with_ties(ties)?;
        let transitions = self.transitions.unpack(|(from, to, kind)| {
            let kind = Option::<TransitionKind>::from(kind)
                .ok_or(Error::Invalid("off score transition"))?;
            Ok(FrettedTransition::new(
                NoteId::from_bytes(from.0)?,
                NoteId::from_bytes(to.0)?,
                kind,
            ))
        })?;
        Ok(score.with_transitions(transitions)?)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PartRecord {
    id: Id,
    instrument: Instrument,
    staves: List<StaffRecord, { Part::MAX_STAVES }>,
}

impl PartRecord {
    fn from_part(part: &Part) -> Result<Self, Error> {
        let instrument = match part.instrument() {
            InstrumentAssignment::Fretted(frets) => {
                let record = FrettedRecord::from_fretted(frets)?;
                if frets.is_electric_guitar() {
                    Instrument::ElectricGuitar(record)
                } else {
                    Instrument::Fretted(record)
                }
            }
            InstrumentAssignment::Pitched(pitched) => {
                Instrument::Pitched(transpose(pitched.transposition()))
            }
            InstrumentAssignment::Percussion(_) => {
                return Err(Error::Unsupported("percussion kits"));
            }
        };
        Ok(Self {
            id: Hex(part.id().to_bytes()),
            instrument,
            staves: List::map_from(part.staves(), StaffRecord::from_staff)?,
        })
    }

    fn into_part(self) -> Result<Part, Error> {
        let electric_guitar = matches!(self.instrument, Instrument::ElectricGuitar(_));
        let instrument = match self.instrument {
            Instrument::Fretted(frets) | Instrument::ElectricGuitar(frets) => {
                InstrumentAssignment::Fretted(frets.into_fretted(electric_guitar)?)
            }
            Instrument::Pitched((diatonic, chromatic)) => {
                InstrumentAssignment::pitched_instrument(Transposition::new(diatonic, chromatic))
            }
        };
        Ok(Part::new(
            PartId::from_bytes(self.id.0)?,
            instrument,
            self.staves.unpack(StaffRecord::into_staff)?,
        )?)
    }
}

fn transpose(value: Transposition) -> (i8, i8) {
    (value.diatonic(), value.chromatic())
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Instrument {
    Fretted(FrettedRecord),
    ElectricGuitar(FrettedRecord),
    Pitched((i8, i8)),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FrettedRecord<const N: usize = 255> {
    tuning: List<Pitch, N>,
    highest: u8,
    capo: u8,
    transpose: (i8, i8),
}

impl<const N: usize> FrettedRecord<N> {
    pub(crate) fn from_fretted(frets: &FrettedInstrument) -> Result<Self, Error> {
        Ok(Self {
            tuning: List::map_from(frets.tuning().open_strings(), |pitch| Ok((*pitch).into()))?,
            highest: frets.highest_fret().get(),
            capo: frets.capo().fret(),
            transpose: transpose(frets.transposition()),
        })
    }

    pub(crate) fn into_fretted(self, electric_guitar: bool) -> Result<FrettedInstrument, Error> {
        let construct = if electric_guitar {
            FrettedInstrument::electric_guitar
        } else {
            FrettedInstrument::new
        };
        Ok(construct(
            Tuning::new(self.tuning.unpack(Pitch::into_pitch)?)?,
            Fret::new(self.highest),
            Capo::at_fret(self.capo),
            Transposition::new(self.transpose.0, self.transpose.1),
        )?)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StaffRecord {
    id: Id,
    voices: List<VoiceRecord, { Staff::MAX_VOICES }>,
    clefs: List<(Position, ClefRecord), { Staff::MAX_CLEFS }>,
    keys: List<(Id, i8), { Staff::MAX_KEY_CHANGES }>,
    dynamics: List<(Position, Option<u8>, Level), { Staff::MAX_DYNAMICS }>,
}

impl StaffRecord {
    fn from_staff(staff: &Staff) -> Result<Self, Error> {
        Ok(Self {
            id: Hex(staff.id().to_bytes()),
            voices: List::map_from(staff.voices(), VoiceRecord::from_voice)?,
            clefs: List::map_from(staff.clefs(), |c| {
                Ok((c.position().into(), c.clef().into()))
            })?,
            keys: List::map_from(staff.key_changes(), |k| {
                Ok((Hex(k.measure().to_bytes()), k.written().fifths()))
            })?,
            dynamics: List::map_from(staff.dynamics(), |d| {
                Ok((
                    d.position().into(),
                    d.voice_scope().map(VoiceNumber::get),
                    d.dynamic().into(),
                ))
            })?,
        })
    }

    fn into_staff(self) -> Result<Staff, Error> {
        Ok(Staff::new(
            StaffId::from_bytes(self.id.0)?,
            self.voices.unpack(VoiceRecord::into_voice)?,
        )?
        .with_clefs(
            self.clefs
                .unpack(|(at, clef)| Ok(ClefChange::new(at.into_position()?, clef.into())))?,
        )?
        .with_key_changes(self.keys.unpack(|(id, fifths)| {
            Ok(KeyChange::new(
                MeasureId::from_bytes(id.0)?,
                KeySignature::new(fifths)?,
            ))
        })?)?
        .with_dynamics(self.dynamics.unpack(|(at, voice, level)| {
            Ok(DynamicMark::new(
                at.into_position()?,
                voice.map(VoiceNumber::new).transpose()?,
                level.into(),
            ))
        })?)?)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VoiceRecord {
    number: u8,
    events: List<EventRecord, { Voice::MAX_EVENTS }>,
}

impl VoiceRecord {
    fn from_voice(voice: &Voice) -> Result<Self, Error> {
        if !voice.grace_events().is_empty() {
            return Err(Error::Unsupported("grace events"));
        }
        Ok(Self {
            number: voice.number().get(),
            events: List::map_from(voice.events(), EventRecord::from_event)?,
        })
    }

    fn into_voice(self) -> Result<Voice, Error> {
        Ok(Voice::new(
            VoiceNumber::new(self.number)?,
            self.events.unpack(EventRecord::into_event)?,
        )?)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EventRecord {
    id: Id,
    at: Position,
    rhythm: Rhythm,
    notes: List<NoteRecord, { Event::MAX_NOTES }>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "VibratoRecord::present"
    )]
    tremolo_bar_vibrato: Option<VibratoRecord>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_present"
    )]
    pick_stroke: Option<PickStrokeRecord>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_present"
    )]
    beat_text: Option<BeatTextRecord>,
}

impl EventRecord {
    fn from_event(event: &Event) -> Result<Self, Error> {
        Ok(Self {
            id: Hex(event.id().to_bytes()),
            at: event.position().into(),
            rhythm: event.written_value().into(),
            notes: List::map_from(event.notes(), NoteRecord::from_note)?,
            tremolo_bar_vibrato: event.tremolo_bar_vibrato().map(VibratoRecord),
            pick_stroke: event.pick_stroke().map(PickStrokeRecord),
            beat_text: event.beat_text().cloned().map(BeatTextRecord),
        })
    }

    fn into_event(self) -> Result<Event, Error> {
        let id = EventId::from_bytes(self.id.0)?;
        let at = self.at.into_position()?;
        let rhythm = self.rhythm.into_written()?;
        let event = if self.notes.0.is_empty() {
            Event::rest(id, at, rhythm)?
        } else {
            Event::chord(id, at, rhythm, self.notes.unpack(NoteRecord::into_note)?)?
        };
        Ok(event
            .with_tremolo_bar_vibrato(self.tremolo_bar_vibrato.map(|width| width.0))
            .with_pick_stroke(self.pick_stroke.map(|stroke| stroke.0))
            .with_beat_text(self.beat_text.map(|text| text.0)))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteRecord {
    id: Id,
    sounding: Pitch,
    stop: Option<Stop>,
    written: Option<Pitch>,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "present_true"
    )]
    let_ring: bool,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "present_true"
    )]
    palm_mute: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "ArticulationRecord::present"
    )]
    articulation: Option<ArticulationRecord>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "VibratoRecord::present"
    )]
    vibrato: Option<VibratoRecord>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "BendRecord::present"
    )]
    bend: Option<BendRecord>,
}

impl NoteRecord {
    fn from_note(note: &Note) -> Result<Self, Error> {
        let NoteContentRecord(sounding, stop, written, mark) = note.content().try_into()?;
        Ok(Self {
            id: Hex(note.id().to_bytes()),
            sounding,
            stop,
            written,
            let_ring: mark == Some(NoteMark::LetRing),
            palm_mute: mark == Some(NoteMark::PalmMute),
            articulation: match mark {
                Some(NoteMark::Articulation(kind)) => Some(kind),
                _ => None,
            },
            vibrato: match mark {
                Some(NoteMark::Vibrato(kind)) => Some(VibratoRecord(kind)),
                _ => None,
            },
            bend: match mark {
                Some(NoteMark::Bend(curve)) => Some(BendRecord(curve)),
                _ => None,
            },
        })
    }

    fn into_note(self) -> Result<Note, Error> {
        let id = NoteId::from_bytes(self.id.0)?;
        let mark = NoteMark::from_flags(
            self.let_ring,
            self.palm_mute,
            self.articulation,
            self.vibrato.map(|kind| kind.0),
            self.bend.map(|curve| curve.0),
        )?;
        let content =
            NoteContentRecord(self.sounding, self.stop, self.written, mark).into_content()?;
        Ok(Note::new(id, content))
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct NoteContentRecord(
    Pitch,
    Option<Stop>,
    Option<Pitch>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "NoteMark::present"
    )]
    Option<NoteMark>,
);

fn present_true<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    if bool::deserialize(deserializer)? {
        Ok(true)
    } else {
        Err(de::Error::custom("omit the note mark when false"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct ArticulationRecord(#[serde(with = "ArticulationKind")] pub FrettedArticulation);

#[derive(Serialize, Deserialize)]
#[serde(remote = "FrettedArticulation", rename_all = "snake_case")]
enum ArticulationKind {
    Dead,
    Staccato,
    Accent,
    HeavyAccent,
    Tenuto,
    Ghost,
    NaturalHarmonic,
    ArtificialHarmonic,
    TremoloEighth,
    TremoloSixteenth,
    TremoloThirtySecond,
}

impl ArticulationRecord {
    fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Self>, D::Error> {
        Self::deserialize(deserializer).map(Some)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct VibratoRecord(#[serde(with = "VibratoKind")] pub FrettedVibrato);

#[derive(Serialize, Deserialize)]
#[serde(remote = "FrettedVibrato", rename_all = "snake_case")]
enum VibratoKind {
    Slight,
    Wide,
}

impl VibratoRecord {
    pub(crate) fn present<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Self>, D::Error> {
        Self::deserialize(deserializer).map(Some)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct PickStrokeRecord(#[serde(with = "PickStrokeKind")] pub PickStroke);

#[derive(Serialize, Deserialize)]
#[serde(remote = "PickStroke", rename_all = "snake_case")]
enum PickStrokeKind {
    Up,
    Down,
}

pub(crate) struct BendRecord(pub FrettedBend);

impl Serialize for BendRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.points().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for BendRecord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let List(points) = List::<[u8; 2], 4>::deserialize(deserializer)?;
        FrettedBend::new(&points)
            .map(Self)
            .map_err(de::Error::custom)
    }
}

impl BendRecord {
    fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Self>, D::Error> {
        Self::deserialize(deserializer).map(Some)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NoteMark {
    LetRing,
    PalmMute,
    Articulation(ArticulationRecord),
    Vibrato(FrettedVibrato),
    Bend(FrettedBend),
}

impl NoteMark {
    fn from_flags(
        let_ring: bool,
        palm_mute: bool,
        articulation: Option<ArticulationRecord>,
        vibrato: Option<FrettedVibrato>,
        bend: Option<FrettedBend>,
    ) -> Result<Option<Self>, Error> {
        Ok(match (let_ring, palm_mute, articulation, vibrato, bend) {
            (false, false, kind, None, None) => kind.map(Self::Articulation),
            (false, false, None, Some(kind), None) => Some(Self::Vibrato(kind)),
            (false, false, None, None, Some(curve)) => Some(Self::Bend(curve)),
            (true, false, None, None, None) => Some(Self::LetRing),
            (false, true, None, None, None) => Some(Self::PalmMute),
            _ => return Err(Error::Invalid("conflicting note marks")),
        })
    }

    fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Self>, D::Error> {
        struct MarkVisitor;

        impl<'de> Visitor<'de> for MarkVisitor {
            type Value = Option<NoteMark>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter
                    .write_str("true for Let ring, a known fretted mark string or a bend curve")
            }

            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
                if value {
                    Ok(Some(NoteMark::LetRing))
                } else {
                    Err(E::invalid_value(de::Unexpected::Bool(value), &self))
                }
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                let mark = match value {
                    "palm_mute" => NoteMark::PalmMute,
                    "vibrato_slight" => NoteMark::Vibrato(FrettedVibrato::Slight),
                    "vibrato_wide" => NoteMark::Vibrato(FrettedVibrato::Wide),
                    _ => NoteMark::Articulation(ArticulationRecord::deserialize(
                        de::value::StrDeserializer::new(value),
                    )?),
                };
                Ok(Some(mark))
            }

            fn visit_seq<S: SeqAccess<'de>>(self, sequence: S) -> Result<Self::Value, S::Error> {
                let BendRecord(curve) =
                    BendRecord::deserialize(de::value::SeqAccessDeserializer::new(sequence))?;
                Ok(Some(NoteMark::Bend(curve)))
            }
        }

        deserializer.deserialize_any(MarkVisitor)
    }
}

impl Serialize for NoteMark {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::LetRing => serializer.serialize_bool(true),
            Self::PalmMute => serializer.serialize_str("palm_mute"),
            Self::Articulation(kind) => kind.serialize(serializer),
            Self::Vibrato(FrettedVibrato::Slight) => serializer.serialize_str("vibrato_slight"),
            Self::Vibrato(FrettedVibrato::Wide) => serializer.serialize_str("vibrato_wide"),
            Self::Bend(curve) => BendRecord(*curve).serialize(serializer),
        }
    }
}

impl TryFrom<NoteContent> for NoteContentRecord {
    type Error = Error;

    fn try_from(content: NoteContent) -> Result<Self, Error> {
        let (sounding, stop, written, mark) = match content {
            NoteContent::Fretted(note) => (
                note.sounding(),
                Some(note.fingering().into()),
                note.written_override(),
                NoteMark::from_flags(
                    note.let_ring(),
                    note.palm_mute(),
                    note.articulation().map(ArticulationRecord),
                    note.vibrato(),
                    note.bend(),
                )?,
            ),
            NoteContent::Pitched(note) => (note.sounding(), None, note.written_override(), None),
            NoteContent::Percussion(_) => return Err(Error::Unsupported("unpitched notes")),
        };
        Ok(Self(sounding.into(), stop, written.map(Into::into), mark))
    }
}

impl NoteContentRecord {
    pub(crate) fn into_content(self) -> Result<NoteContent, Error> {
        let sounding = self.0.into_pitch()?;
        let written = self.2.map(Pitch::into_pitch).transpose()?;
        Ok(match self.1 {
            Some(stop) => {
                let note = FrettedNote::new(sounding, stop.into_stop()?);
                let note = match self.3 {
                    None => note,
                    Some(NoteMark::LetRing) => note.with_let_ring(true),
                    Some(NoteMark::PalmMute) => note.with_palm_mute(true),
                    Some(NoteMark::Articulation(kind)) => note.with_articulation(Some(kind.0)),
                    Some(NoteMark::Vibrato(kind)) => note.with_vibrato(Some(kind)),
                    Some(NoteMark::Bend(curve)) => note.with_bend(Some(curve)),
                };
                NoteContent::Fretted(
                    written.map_or(note, |pitch| note.with_written_override(pitch)),
                )
            }
            None => {
                match self.3 {
                    None => (),
                    Some(NoteMark::LetRing) => {
                        return Err(Error::Invalid("Let ring without a fret stop"));
                    }
                    Some(NoteMark::PalmMute) => {
                        return Err(Error::Invalid("Palm mute without a fret stop"));
                    }
                    Some(NoteMark::Articulation(_)) => {
                        return Err(Error::Invalid("articulation without a fret stop"));
                    }
                    Some(NoteMark::Vibrato(_)) => {
                        return Err(Error::Invalid("vibrato without a fret stop"));
                    }
                    Some(NoteMark::Bend(_)) => {
                        return Err(Error::Invalid("bend without a fret stop"));
                    }
                }
                let note = PitchedNote::new(sounding);
                NoteContent::Pitched(
                    written.map_or(note, |pitch| note.with_written_override(pitch)),
                )
            }
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceRecord {
    id: Id,
    hertz: u32,
    frames: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrackRecord {
    id: Id,
    clips: List<ClipRecord, { Track::MAX_CLIPS }>,
}

impl TrackRecord {
    fn from_track(track: &Track) -> Result<Self, Error> {
        Ok(Self {
            id: Hex(track.id().to_bytes()),
            clips: List::map_from(track.clips(), ClipRecord::from_clip)?,
        })
    }

    fn into_track(self) -> Result<Track, Error> {
        Ok(Track::new(
            TrackId::from_bytes(self.id.0)?,
            self.clips.unpack(ClipRecord::into_clip)?,
        )?)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClipRecord {
    id: Id,
    source: Id,
    range: (u64, u64),
    anchor: AnchorRecord,
    link: Option<(Id, u32, Fraction)>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AnchorRecord {
    Beat(Fraction),
    Elapsed(Fraction),
}

impl ClipRecord {
    fn from_clip(clip: &Clip) -> Result<Self, Error> {
        let range = clip.range();
        Ok(Self {
            id: Hex(clip.id().to_bytes()),
            source: Hex(clip.source().to_bytes()),
            range: (range.start().get(), range.end().get()),
            anchor: match clip.anchor() {
                Anchor::Beat(position) => AnchorRecord::Beat(position.quarters().into()),
                Anchor::Elapsed(time) => AnchorRecord::Elapsed(
                    time.exact_seconds()
                        .ok_or(Error::Unsupported(
                            "elapsed anchor exceeds exact rational range",
                        ))?
                        .into(),
                ),
            },
            link: clip.link().map(|link| {
                let occurrence = link.occurrence();
                (
                    Hex(occurrence.measure().to_bytes()),
                    occurrence.pass(),
                    link.start().quarters().into(),
                )
            }),
        })
    }

    fn into_clip(self) -> Result<Clip, Error> {
        let clip = Clip::new(
            ClipId::from_bytes(self.id.0)?,
            SourceId::from_bytes(self.source.0)?,
            SourceRange::new(
                SourceFrame::new(self.range.0),
                SourceFrame::new(self.range.1),
            )?,
            match self.anchor {
                AnchorRecord::Beat(at) => {
                    Anchor::Beat(PerformancePosition::new(at.into_rational()?))
                }
                AnchorRecord::Elapsed(at) => {
                    Anchor::Elapsed(ElapsedTime::from_seconds(at.into_rational()?))
                }
            },
        );
        match self.link {
            Some((id, pass, start)) => Ok(clip.with_link(OccurrenceLink::new(
                Occurrence::new(MeasureId::from_bytes(id.0)?, pass)?,
                PerformancePosition::new(start.into_rational()?),
            ))),
            None => Ok(clip),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    #[test]
    fn snapshot_beat_text_has_one_canonical_event_field() {
        let legacy = Snapshot::new(fixture::Fixture::shared(120).project).unwrap();
        let wire = std::str::from_utf8(&legacy.payload).unwrap();
        let plain = r#""stop":[1,0],"written":null}]}"#;
        assert!(wire.contains(plain) && !wire.contains("beat_text"));
        let load =
            |content: &str| Snapshot::load(content.as_bytes().to_vec(), digest(content.as_bytes()));
        let add_fields = |fields: &str| {
            let prefix = plain.strip_suffix('}').unwrap();
            wire.replacen(plain, &format!("{prefix},{fields}}}"), 1)
        };
        assert_eq!(load(wire).unwrap().payload, legacy.payload);
        for (fields, width, pick) in [
            (r#""beat_text":"Léger & \"clair\"""#, None, None),
            (
                r#""tremolo_bar_vibrato":"wide","pick_stroke":"down","beat_text":"Léger & \"clair\"""#,
                Some(FrettedVibrato::Wide),
                Some(PickStroke::Down),
            ),
        ] {
            let raw = add_fields(fields);
            let restored = load(&raw).unwrap();
            assert_eq!(restored.payload.as_ref(), raw.as_bytes());
            let event =
                &restored.project.score().unwrap().parts()[0].staves()[0].voices()[0].events()[0];
            assert_eq!(event.id(), fixture::g1_event());
            assert_eq!(event.beat_text().unwrap().as_str(), "Léger & \"clair\"");
            assert_eq!(event.tremolo_bar_vibrato(), width);
            assert_eq!(event.pick_stroke(), pick);
        }

        for fields in [
            r#""beat_text":null"#,
            r#""beat_text":true"#,
            r#""beat_text":["Lightly"]"#,
            r#""beat_text":{}"#,
            r#""beat_text":"""#,
            r#""beat_text":" Lightly""#,
            r#""beat_text":"Lightly\u00a0""#,
            r#""beat_text":"Lightly\n""#,
            r#""beat_text":"Light\u202ely""#,
            r#""beat_text":"Lightly<""#,
            r#""beatText":"Lightly""#,
            r#""beat_text":"Lightly","beat_text":"Gently""#,
            r#""beat_text":"Lightly","beat_t\u0065xt":"Gently""#,
        ] {
            assert!(
                matches!(load(&add_fields(fields)), Err(Error::Json(_))),
                "{fields}"
            );
        }
        let too_long = add_fields(&format!(r#""beat_text":"{}""#, "🎸".repeat(33)));
        assert!(matches!(load(&too_long), Err(Error::Json(_))));
        let at_limit = add_fields(&format!(r#""beat_text":"{}""#, "🎸".repeat(32)));
        assert_eq!(
            load(&at_limit).unwrap().payload.as_ref(),
            at_limit.as_bytes()
        );
        let error = load(&add_fields(r#""beat_text":"private <label>""#))
            .err()
            .unwrap();
        assert!(error.to_string().contains("invalid beat text"));
        assert!(!format!("{error:?}").contains("private <label>"));
        for fields in [
            r#""beat_text":"\u004cightly""#,
            r#""beat_t\u0065xt":"Lightly""#,
            r#""beat_text":"Lightly","pick_stroke":"up""#,
        ] {
            assert!(
                matches!(
                    load(&add_fields(fields)),
                    Err(Error::Invalid("noncanonical snapshot"))
                ),
                "{fields}"
            );
        }

        let misplaced = wire.replacen(
            plain,
            r#""stop":[1,0],"written":null,"beat_text":"Lightly"}]}"#,
            1,
        );
        assert!(matches!(load(&misplaced), Err(Error::Json(_))));
        for notes in [r#""notes":[]}"#, r#""stop":null,"written":null}]}"#] {
            assert!(wire.contains(notes));
            let prefix = notes.strip_suffix('}').unwrap();
            let marked = wire.replacen(notes, &format!(r#"{prefix},"beat_text":"Lightly"}}"#), 1);
            assert!(matches!(
                load(&marked),
                Err(Error::Structure(StructureError::InvalidBeatText(_)))
            ));
        }
    }

    #[test]
    fn snapshot_beat_text_comparison_changes_only_the_written_event() {
        use crate::{LineageId, SavedVersion, VersionId};

        let legacy = Snapshot::new(fixture::Fixture::shared(120).project).unwrap();
        let wire = std::str::from_utf8(&legacy.payload).unwrap();
        let plain = r#""stop":[1,0],"written":null}]}"#;
        assert!(wire.contains(plain));
        let version = |text, generation| {
            let prefix = plain.strip_suffix('}').unwrap();
            let raw = wire
                .replacen(plain, &format!(r#"{prefix},"beat_text":"{text}"}}"#), 1)
                .into_bytes();
            let digest = digest(&raw);
            SavedVersion {
                id: VersionId {
                    lineage: LineageId([1; 16]),
                    generation,
                },
                project: Snapshot::load(raw, digest).unwrap().project,
                digest,
            }
        };

        let diff = version("Léger", 1)
            .diff(&version("Le\u{301}ger", 2))
            .unwrap();
        assert!(diff.score_changed);
        assert!(diff.notes.is_empty() && diff.transitions.is_empty());
        assert!(!diff.timeline_changed && !diff.media_changed && !diff.song_metadata_changed);
        let [change] = diff.events.as_slice() else {
            panic!("one changed event");
        };
        assert_eq!(change.id, fixture::g1_event());
        for (facts, text) in [
            (change.before.as_ref().unwrap(), "Léger"),
            (change.after.as_ref().unwrap(), "Le\u{301}ger"),
        ] {
            assert_eq!(facts.beat_text.as_ref().unwrap().as_str(), text);
            assert_eq!(facts.notes, [fixture::g1()]);
            assert_eq!(facts.at, fixture::at(1, 0));
        }
    }

    #[test]
    fn snapshot_pick_stroke_has_one_canonical_event_field() {
        let legacy = Snapshot::new(fixture::Fixture::shared(120).project).unwrap();
        let wire = std::str::from_utf8(&legacy.payload).unwrap();
        let plain = r#""stop":[1,0],"written":null}]}"#;
        assert!(wire.contains(plain) && !wire.contains("pick_stroke"));
        let load =
            |content: &str| Snapshot::load(content.as_bytes().to_vec(), digest(content.as_bytes()));
        let add_fields = |fields: &str| {
            let prefix = plain.strip_suffix('}').unwrap();
            wire.replacen(plain, &format!("{prefix},{fields}}}"), 1)
        };
        assert_eq!(load(wire).unwrap().payload, legacy.payload);
        for (fields, direction, width) in [
            (r#""pick_stroke":"up""#, PickStroke::Up, None),
            (
                r#""tremolo_bar_vibrato":"wide","pick_stroke":"down""#,
                PickStroke::Down,
                Some(FrettedVibrato::Wide),
            ),
        ] {
            let raw = add_fields(fields);
            let restored = load(&raw).unwrap();
            assert_eq!(restored.payload.as_ref(), raw.as_bytes());
            let event =
                &restored.project.score().unwrap().parts()[0].staves()[0].voices()[0].events()[0];
            assert_eq!(event.id(), fixture::g1_event());
            assert_eq!(event.pick_stroke(), Some(direction));
            assert_eq!(event.tremolo_bar_vibrato(), width);
        }
        for fields in [
            r#""pick_stroke":null"#,
            r#""pick_stroke":true"#,
            r#""pick_stroke":1"#,
            r#""pick_stroke":["up"]"#,
            r#""pick_stroke":"Up""#,
            r#""pick_stroke":"off""#,
            r#""pickStroke":"up""#,
            r#""pick_stroke":"up","pick_stroke":"down""#,
            r#""pick_stroke":"up","pick_str\u006fke":"up""#,
            r#""pick_stroke":"up","tremolo_bar_vibrato":null"#,
        ] {
            assert!(
                matches!(load(&add_fields(fields)), Err(Error::Json(_))),
                "{fields}"
            );
        }
        for fields in [
            r#""pick_stroke":"\u0075p""#,
            r#""pick_stroke":{"up":null}"#,
            r#""pick_stroke":"up","tremolo_bar_vibrato":"wide""#,
        ] {
            assert!(
                matches!(
                    load(&add_fields(fields)),
                    Err(Error::Invalid("noncanonical snapshot"))
                ),
                "{fields}"
            );
        }

        let misplaced = wire.replacen(
            plain,
            r#""stop":[1,0],"written":null,"pick_stroke":"up"}]}"#,
            1,
        );
        assert!(matches!(load(&misplaced), Err(Error::Json(_))));
        for notes in [r#""notes":[]}"#, r#""stop":null,"written":null}]}"#] {
            assert!(wire.contains(notes));
            let marked = wire.replacen(
                notes,
                &format!(
                    r#"{prefix},"pick_stroke":"up"}}"#,
                    prefix = notes.strip_suffix('}').unwrap()
                ),
                1,
            );
            assert!(matches!(
                load(&marked),
                Err(Error::Structure(StructureError::InvalidPickStroke(_)))
            ));
        }
    }

    #[test]
    fn snapshot_pick_stroke_direction_changes_only_the_written_event() {
        use crate::{LineageId, SavedVersion, VersionId};

        let legacy = Snapshot::new(fixture::Fixture::shared(120).project).unwrap();
        let wire = std::str::from_utf8(&legacy.payload).unwrap();
        let plain = r#""stop":[1,0],"written":null}]}"#;
        assert!(wire.contains(plain));
        let version = |direction: &str, generation| {
            let raw = wire
                .replacen(
                    plain,
                    &format!(r#""stop":[1,0],"written":null}}],"pick_stroke":"{direction}"}}"#),
                    1,
                )
                .into_bytes();
            let digest = digest(&raw);
            let snapshot = Snapshot::load(raw, digest).unwrap();
            SavedVersion {
                id: VersionId {
                    lineage: LineageId([1; 16]),
                    generation,
                },
                project: snapshot.project,
                digest,
            }
        };
        let diff = version("up", 1).diff(&version("down", 2)).unwrap();
        assert!(diff.score_changed);
        assert!(diff.notes.is_empty());
        assert!(diff.transitions.is_empty());
        assert!(!diff.timeline_changed && !diff.media_changed && !diff.song_metadata_changed);
        let [change] = diff.events.as_slice() else {
            panic!("exactly one event changed");
        };
        assert_eq!(change.id, fixture::g1_event());
        for (facts, stroke) in [
            (change.before.as_ref().unwrap(), PickStroke::Up),
            (change.after.as_ref().unwrap(), PickStroke::Down),
        ] {
            assert_eq!(facts.pick_stroke, Some(stroke));
            assert_eq!(facts.at, fixture::at(1, 0));
            assert_eq!(facts.notes, [fixture::g1()]);
        }
    }

    #[test]
    fn snapshot_electric_guitar_identity_and_limits_are_strict() {
        let legacy = Snapshot::new(fixture::Fixture::shared(120).project).unwrap();
        assert_eq!(
            serde_json::to_value(Hex(legacy.digest)).unwrap(),
            "0456586cc6e38676c919a8988ca822bb7f09f7b629814212ffeea651ebd4235d"
        );
        let wire = std::str::from_utf8(&legacy.payload).unwrap();
        let load = |wire: &str| Snapshot::load(wire.as_bytes().to_vec(), digest(wire.as_bytes()));
        assert_eq!(load(wire).unwrap().payload, legacy.payload);
        let end = r#"["e","natural",2]],"highest":22"#;
        assert!(wire.contains(end));
        let nine = wire.replacen(
            end,
            r#"["e","natural",2],["b","natural",1],["f","sharp",1],["c","sharp",1]],"highest":22"#,
            1,
        );
        let ten = nine.replacen(
            r#"["c","sharp",1]],"highest":22"#,
            r#"["c","sharp",1],["a","natural",0]],"highest":22"#,
            1,
        );
        let electric = |wire: &str| {
            wire.replacen(
                r#""fretted":{"tuning":"#,
                r#""electric_guitar":{"tuning":"#,
                1,
            )
        };
        let frets = |snapshot: Snapshot| {
            snapshot.project.score().unwrap().parts()[0]
                .instrument()
                .fretted()
                .unwrap()
                .clone()
        };
        let electric_nine = frets(load(&electric(&nine)).unwrap());
        let generic_nine = frets(load(&nine).unwrap());
        let generic_ten = frets(load(&ten).unwrap());
        assert!(electric_nine.is_electric_guitar());
        assert_eq!(electric_nine.tuning(), generic_nine.tuning());
        assert_eq!(electric_nine.tuning().open_strings().len(), 9);
        assert!(!generic_nine.is_electric_guitar());
        assert!(!generic_ten.is_electric_guitar());
        assert_eq!(generic_ten.tuning().open_strings().len(), 10);
        assert!(matches!(
            load(&electric(&ten)),
            Err(Error::Value(ValueError::TooManyElectricGuitarStrings(10)))
        ));
    }

    #[test]
    fn snapshot_preserves_ordered_tie_endpoints() {
        let project = fixture::Fixture::shared(120).project;
        let voice = fixture::voice();
        let content = project.score().unwrap().parts()[0].staves()[0].voices()[0].events()[0]
            .notes()[0]
            .content();
        let session = SessionId::new(1).unwrap();
        let mut service = CommandService::open(project, session);
        let place = (0..3)
            .map(|quarter| Command::PlaceEvent {
                voice,
                measure: MeasureRef::Existing(fixture::bar(3)),
                offset: fixture::at(3, quarter).offset(),
                value: fixture::quarter(),
                notes: vec![content],
                tremolo_bar_vibrato: None,
                pick_stroke: None,
                beat_text: None,
            })
            .collect();
        let request = |project: &Project, operation, commands| Request {
            project: project.id(),
            session,
            operation: fixture::op(operation),
            expected: project.revision(),
            action: Action::Edit {
                commands,
                playability: Playability::Report,
            },
        };
        let Outcome::Edited { results, .. } = service
            .submit(request(service.snapshot(), 1, place))
            .unwrap()
            .outcome
        else {
            panic!("three notes placed")
        };
        let notes: Vec<_> = results
            .iter()
            .map(|result| match result {
                CommandResult::EventPlaced { notes, .. } => notes[0],
                _ => panic!("placed event"),
            })
            .collect();
        let load = |snapshot: &Snapshot| Snapshot::load(snapshot.payload.to_vec(), snapshot.digest);
        let untied = Snapshot::new(service.snapshot().clone()).unwrap();
        assert_eq!(load(&untied).unwrap().project, untied.project);
        let ties = [Tie::new(notes[1], notes[2]), Tie::new(notes[0], notes[1])];
        let commands = ties
            .map(|tie| Command::AddTie {
                from: NoteRef::Existing(tie.from()),
                to: NoteRef::Existing(tie.to()),
            })
            .into();
        service
            .submit(request(service.snapshot(), 2, commands))
            .unwrap();
        let tied = Snapshot::new(service.snapshot().clone()).unwrap();
        assert_eq!(load(&tied).unwrap().project.score().unwrap().ties(), ties);
        assert_eq!(load(&tied).unwrap().payload, tied.payload);

        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct LegacyScore {
            parts: List<PartRecord, { Score::MAX_PARTS }>,
        }
        let score = |snapshot: &Snapshot| {
            let value: serde_json::Value = serde_json::from_slice(&snapshot.payload).unwrap();
            value["score"].to_string()
        };
        let legacy = serde_json::from_str::<LegacyScore>(&score(&untied)).unwrap();
        assert_eq!(legacy.parts.0.len(), 2);
        assert!(serde_json::from_str::<LegacyScore>(&score(&tied)).is_err());

        let wire = std::str::from_utf8(&tied.payload).unwrap();
        let pair = |from: NoteId, to: NoteId| {
            serde_json::to_string(&(Hex(from.to_bytes()), Hex(to.to_bytes()))).unwrap()
        };
        let first = pair(notes[1], notes[2]);
        let second = pair(notes[0], notes[1]);
        let canonical = format!(r#""ties":[{first},{second}]"#);
        assert!(wire.contains(&canonical));
        let corrupt = |replacement: &str| {
            let payload = wire.replacen(&canonical, replacement, 1).into_bytes();
            let checksum = digest(&payload);
            Snapshot::load(payload, checksum)
        };
        assert!(matches!(
            corrupt(r#""ties":[]"#),
            Err(Error::Invalid("noncanonical snapshot"))
        ));
        let exact_pair = |pair| format!(r#""ties":[{pair}]"#);
        let dangling = NoteId::new(1).unwrap();
        assert!(matches!(
            corrupt(&exact_pair(pair(notes[0], dangling))),
            Err(Error::Structure(StructureError::UnknownTieNote(id))) if id == dangling
        ));
        assert!(matches!(
            corrupt(&exact_pair(pair(notes[0], notes[2]))),
            Err(Error::Structure(StructureError::InvalidTieAdjacency { .. }))
        ));
        assert!(matches!(
            corrupt(&format!(r#""ties":[{first},{first}]"#)),
            Err(Error::Structure(StructureError::DuplicateTie { .. }))
        ));
        let full = format!("{first},").repeat(Score::MAX_TIES);
        let over_limit = format!(r#""ties":[{full}{first}]"#);
        assert!(matches!(corrupt(&over_limit), Err(Error::Json(_))));
        for malformed in [
            r#""ties":null"#.to_owned(),
            r#""ties":[["0","1"]]"#.to_owned(),
            format!(r#"{canonical},"ties":[]"#),
        ] {
            assert!(
                matches!(corrupt(&malformed), Err(Error::Json(_))),
                "{malformed}"
            );
        }
    }

    #[test]
    fn snapshot_transitions_are_optional_bounded_and_validated() {
        let project = fixture::Fixture::shared(120).project;
        let session = SessionId::new(1).unwrap();
        let mut service = CommandService::open(project, session);
        let commands = [(0, Step::E, 0), (1, Step::G, 3), (2, Step::F, 1)]
            .into_iter()
            .map(|(quarter, step, fret)| Command::PlaceEvent {
                voice: fixture::voice(),
                measure: MeasureRef::Existing(fixture::bar(3)),
                offset: fixture::at(3, quarter).offset(),
                value: fixture::quarter(),
                notes: vec![NoteContent::Fretted(FrettedNote::new(
                    SpelledPitch::new(step, Alteration::Natural, 4).unwrap(),
                    Fingering::new(StringNumber::new(1).unwrap(), Fret::new(fret)),
                ))],
                tremolo_bar_vibrato: None,
                pick_stroke: None,
                beat_text: None,
            })
            .collect();
        let Outcome::Edited { results, .. } = service
            .submit(Request {
                project: service.snapshot().id(),
                session,
                operation: fixture::op(1),
                expected: service.snapshot().revision(),
                action: Action::Edit {
                    commands,
                    playability: Playability::Report,
                },
            })
            .unwrap()
            .outcome
        else {
            panic!("three notes placed")
        };
        let notes: Vec<_> = results
            .iter()
            .map(|result| match result {
                CommandResult::EventPlaced { notes, .. } => {
                    format!("{:032x}", u128::from_be_bytes(notes[0].to_bytes()))
                }
                _ => panic!("placed event"),
            })
            .collect();
        let plain = Snapshot::new(service.snapshot().clone()).unwrap();
        let wire = std::str::from_utf8(&plain.payload).unwrap();
        assert!(!wire.contains(r#""transitions":"#));
        assert_eq!(
            Snapshot::load(plain.payload.to_vec(), plain.digest)
                .unwrap()
                .payload,
            plain.payload
        );
        let load = |wire: &str, field: &str| {
            let payload = wire
                .replacen(r#"},"sources":"#, &format!(r#",{field}}},"sources":"#), 1)
                .into_bytes();
            assert_ne!(payload, wire.as_bytes());
            let checksum = digest(&payload);
            Snapshot::load(payload, checksum)
        };
        let triple = |from: usize, to: usize, kind: &str| {
            format!(r#"["{}","{}","{kind}"]"#, notes[from], notes[to])
        };
        let field = |triples| format!(r#""transitions":[{triples}]"#);
        for (from, to, kind) in [
            (0, 1, "shift_slide"),
            (0, 1, "legato_slide"),
            (0, 1, "hammer_on"),
            (1, 2, "pull_off"),
        ] {
            load(wire, &field(triple(from, to, kind))).unwrap();
        }

        let shift = triple(0, 1, "shift_slide");
        for malformed in [
            r#""transitions":null"#.to_owned(),
            field(triple(0, 1, "unknown")),
            field(format!(r#"["{}","{}"]"#, notes[0], notes[1])),
            field(r#"[null,"01","shift_slide"]"#.to_owned()),
            format!(r#"{},"transitions":[]"#, field(shift.clone())),
            field(format!("{shift},").repeat(Score::MAX_TIES) + &shift),
        ] {
            assert!(matches!(load(wire, &malformed), Err(Error::Json(_))));
        }
        assert!(matches!(
            load(wire, r#""transitions":[]"#),
            Err(Error::Invalid("noncanonical snapshot"))
        ));
        let orphan = shift.replace(&notes[1], "00000000000000000000000000000001");
        for invalid in [
            orphan,
            triple(0, 2, "shift_slide"),
            triple(0, 1, "pull_off"),
            format!("{shift},{}", triple(0, 1, "legato_slide")),
        ] {
            assert!(
                matches!(
                    load(wire, &field(invalid.clone())),
                    Err(Error::Structure(_))
                ),
                "{invalid}"
            );
        }
        assert!(load(wire, &field(triple(0, 1, "off"))).is_err());

        let endpoint = format!(
            r#"{{"id":"{}","sounding":["e","natural",4],"stop":[1,0],"written":null}}"#,
            notes[0]
        );
        assert!(wire.contains(&endpoint));
        let palm_muted = wire.replacen(
            &endpoint,
            &format!(r#"{},"palm_mute":true}}"#, &endpoint[..endpoint.len() - 1]),
            1,
        );
        assert!(matches!(
            load(&palm_muted, &field(shift)),
            Err(Error::Structure(_))
        ));
    }

    #[test]
    fn snapshot_let_ring_flag_is_optional_and_strict() {
        let legacy = Snapshot::new(fixture::Fixture::shared(120).project).unwrap();
        // Full format-1 payload digests captured before Palm mute support.
        let fingerprint = |snapshot: &Snapshot| serde_json::to_value(Hex(snapshot.digest)).unwrap();
        assert_eq!(
            fingerprint(&legacy),
            "0456586cc6e38676c919a8988ca822bb7f09f7b629814212ffeea651ebd4235d"
        );
        let wire = std::str::from_utf8(&legacy.payload).unwrap();
        let note = r#"{"id":"00800000000000000000000000000384","sounding":["e","natural",4],"stop":[1,0],"written":null}"#;
        assert!(wire.contains(note));
        let load = |wire: &str| Snapshot::load(wire.as_bytes().to_vec(), digest(wire.as_bytes()));
        let restored = load(wire).unwrap();
        assert_eq!(restored.payload, legacy.payload);
        assert!(
            !restored
                .project
                .describe_note(fixture::g1())
                .unwrap()
                .let_ring()
        );

        let with_fields = |fields: &str| {
            wire.replacen(note, &format!("{},{fields}}}", &note[..note.len() - 1]), 1)
        };
        let marked_wire = with_fields(r#""let_ring":true"#);
        let restored = load(&marked_wire).unwrap();
        assert_eq!(
            fingerprint(&restored),
            "c160c48af466b9ac53db34c6ba7ac9be4f5f6463ce2c517423501903361c73cc"
        );
        assert_eq!(restored.payload.as_ref(), marked_wire.as_bytes());
        assert!(
            restored
                .project
                .describe_note(fixture::g1())
                .unwrap()
                .let_ring()
        );

        for fields in [
            r#""let_ring":false"#,
            r#""let_ring":null"#,
            r#""let_ring":"true""#,
            r#""let_ring":true,"let_ring":true"#,
            r#""let_ring":true,"unknown":true"#,
        ] {
            assert!(
                matches!(load(&with_fields(fields)), Err(Error::Json(_))),
                "{fields}"
            );
        }
        for stop in [r#""stop":null,"#, ""] {
            let without_stop = marked_wire.replacen(r#""stop":[1,0],"#, stop, 1);
            assert!(matches!(
                load(&without_stop),
                Err(Error::Invalid("Let ring without a fret stop"))
            ));
        }
    }

    #[test]
    fn snapshot_palm_mute_flag_is_optional_and_strict() {
        // The format-1 note object shape understood by a Let ring reader.
        #[derive(Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        struct LegacyNote {
            id: Id,
            sounding: Pitch,
            stop: Option<Stop>,
            written: Option<Pitch>,
            #[serde(
                default,
                skip_serializing_if = "std::ops::Not::not",
                deserialize_with = "present_true"
            )]
            let_ring: bool,
        }

        let legacy = Snapshot::new(fixture::Fixture::shared(120).project).unwrap();
        let wire = std::str::from_utf8(&legacy.payload).unwrap();
        let plain = r#"{"id":"00800000000000000000000000000384","sounding":["e","natural",4],"stop":[1,0],"written":null}"#;
        assert!(wire.contains(plain));
        let note = |fields: &str| format!("{},{fields}}}", &plain[..plain.len() - 1]);
        let mark = note(r#""palm_mute":true"#);
        for accepted in [plain, &note(r#""let_ring":true"#)] {
            let old = serde_json::from_str::<LegacyNote>(accepted).unwrap();
            assert_eq!(serde_json::to_string(&old).unwrap(), accepted);
        }
        assert!(serde_json::from_str::<LegacyNote>(&mark).is_err());

        let load = |replacement: &str| {
            let changed = wire.replacen(plain, replacement, 1);
            Snapshot::load(changed.as_bytes().to_vec(), digest(changed.as_bytes()))
        };
        let restored = load(&mark).unwrap();
        // Full format-1 payload fingerprint from the Palm mute writer.
        assert_eq!(
            serde_json::to_value(Hex(restored.digest)).unwrap(),
            "4df367fef843e0a5c144fdbb474002a5ec8d4cb454dda6fa5909bc19c0c75f07"
        );
        assert_eq!(
            restored.payload.as_ref(),
            wire.replacen(plain, &mark, 1).as_bytes()
        );
        let tone = restored.project.describe_note(fixture::g1()).unwrap();
        assert!(tone.palm_mute());
        assert!(!tone.let_ring());
        for fields in [
            r#""palm_mute":false"#,
            r#""palm_mute":null"#,
            r#""palm_mute":"true""#,
            r#""palm_mute":1"#,
            r#""palm_mute":true,"palm_mute":true"#,
            r#""palm_mute":true,"unknown":true"#,
        ] {
            assert!(
                matches!(load(&note(fields)), Err(Error::Json(_))),
                "{fields}"
            );
        }
        assert!(matches!(
            load(&note(r#""let_ring":true,"palm_mute":true"#)),
            Err(Error::Invalid("conflicting note marks"))
        ));
        for stop in [r#""stop":null,"#, ""] {
            let without_stop = mark.replacen(r#""stop":[1,0],"#, stop, 1);
            assert!(matches!(
                load(&without_stop),
                Err(Error::Invalid("Palm mute without a fret stop"))
            ));
        }
        let mut oversized = restored.payload.to_vec();
        oversized.resize(8 * 1024 * 1024 + 1, b' ');
        assert!(matches!(
            Snapshot::load(oversized, [0; 32]),
            Err(Error::Limit("snapshot bytes"))
        ));
    }

    #[test]
    fn snapshot_articulation_has_one_canonical_string() {
        use FrettedArticulation::{Accent, Dead, HeavyAccent, Staccato, Tenuto};

        let legacy = Snapshot::new(fixture::Fixture::shared(120).project).unwrap();
        let wire = std::str::from_utf8(&legacy.payload).unwrap();
        let plain = r#"{"id":"00800000000000000000000000000384","sounding":["e","natural",4],"stop":[1,0],"written":null}"#;
        assert!(wire.contains(plain));
        let marked = |fields: &str| format!("{},{fields}}}", &plain[..plain.len() - 1]);
        let load = |replacement: &str| {
            let changed = wire.replacen(plain, replacement, 1);
            Snapshot::load(changed.as_bytes().to_vec(), digest(changed.as_bytes()))
        };
        for (kind, name) in [
            (Dead, "dead"),
            (Staccato, "staccato"),
            (Accent, "accent"),
            (HeavyAccent, "heavy_accent"),
            (Tenuto, "tenuto"),
        ] {
            let mark = marked(&format!(r#""articulation":"{name}""#));
            let restored = load(&mark).unwrap();
            assert_eq!(
                restored.payload.as_ref(),
                wire.replacen(plain, &mark, 1).as_bytes()
            );
            let tone = restored.project.describe_note(fixture::g1()).unwrap();
            assert_eq!(tone.articulation(), Some(kind));
            assert!(!tone.let_ring());
            assert!(!tone.palm_mute());
        }
        for fields in [
            r#""articulation":null"#,
            r#""articulation":true"#,
            r#""articulation":0"#,
            r#""articulation":[]"#,
            r#""articulation":"dead,accent""#,
            r#""articulation":"palm_mute""#,
            r#""articulation":"heavyAccent""#,
            r#""articulation":"dead","articulation":"accent""#,
            r#""articulation":"dead","unknown":true"#,
        ] {
            assert!(
                matches!(load(&marked(fields)), Err(Error::Json(_))),
                "{fields}"
            );
        }
        for fields in [
            r#""let_ring":true,"articulation":"dead""#,
            r#""palm_mute":true,"articulation":"dead""#,
            r#""let_ring":true,"palm_mute":true,"articulation":"dead""#,
        ] {
            assert!(matches!(
                load(&marked(fields)),
                Err(Error::Invalid("conflicting note marks"))
            ));
        }
        for stop in [r#""stop":null,"#, ""] {
            let no_stop = marked(r#""articulation":"dead""#).replacen(r#""stop":[1,0],"#, stop, 1);
            assert!(matches!(
                load(&no_stop),
                Err(Error::Invalid("articulation without a fret stop"))
            ));
        }
        assert!(matches!(
            load(&marked(r#""articulation":"heavy\u005faccent""#)),
            Err(Error::Invalid("noncanonical snapshot"))
        ));
    }

    #[test]
    fn snapshot_vibrato_is_optional_and_strict() {
        let legacy = Snapshot::new(fixture::Fixture::shared(120).project).unwrap();
        let wire = std::str::from_utf8(&legacy.payload).unwrap();
        let plain = r#"{"id":"00800000000000000000000000000384","sounding":["e","natural",4],"stop":[1,0],"written":null}"#;
        assert!(wire.contains(plain));
        let marked = |fields: &str| format!("{},{fields}}}", &plain[..plain.len() - 1]);
        let load = |replacement: &str| {
            let changed = wire.replacen(plain, replacement, 1);
            Snapshot::load(changed.as_bytes().to_vec(), digest(changed.as_bytes()))
        };
        assert_eq!(load(plain).unwrap().payload, legacy.payload);
        for (strength, expected) in [
            ("slight", FrettedVibrato::Slight),
            ("wide", FrettedVibrato::Wide),
        ] {
            let mark = marked(&format!(r#""vibrato":"{strength}""#));
            let restored = load(&mark).unwrap();
            assert_eq!(
                restored.payload.as_ref(),
                wire.replacen(plain, &mark, 1).as_bytes()
            );
            assert_eq!(
                restored
                    .project
                    .describe_note(fixture::g1())
                    .unwrap()
                    .vibrato(),
                Some(expected)
            );
        }
        for fields in [
            r#""vibrato":null"#,
            r#""vibrato":true"#,
            r#""vibrato":0"#,
            r#""vibrato":[]"#,
            r#""vibrato":{"slight":true}"#,
            r#""vibrato":"off""#,
            r#""vibrato":"vibrato_wide""#,
            r#""vibrato":"Wide""#,
            r#""vibrato":"slight","vibrato":"wide""#,
            r#""vibrato":"slight","unknown":true"#,
        ] {
            assert!(
                matches!(load(&marked(fields)), Err(Error::Json(_))),
                "{fields}"
            );
        }
        for fields in [
            r#""let_ring":true,"vibrato":"slight""#,
            r#""palm_mute":true,"vibrato":"slight""#,
            r#""articulation":"dead","vibrato":"wide""#,
        ] {
            assert!(matches!(
                load(&marked(fields)),
                Err(Error::Invalid("conflicting note marks"))
            ));
        }
        let mark = marked(r#""vibrato":"slight""#);
        for stop in [r#""stop":null,"#, ""] {
            let no_stop = mark.replacen(r#""stop":[1,0],"#, stop, 1);
            assert!(matches!(
                load(&no_stop),
                Err(Error::Invalid("vibrato without a fret stop"))
            ));
        }
        assert!(matches!(
            load(&marked(r#""vibrato":"wid\u0065""#)),
            Err(Error::Invalid("noncanonical snapshot"))
        ));
    }

    #[test]
    fn snapshot_keeps_a_canonical_bend_on_one_stopped_note() {
        let legacy = Snapshot::new(fixture::Fixture::shared(120).project).unwrap();
        let wire = std::str::from_utf8(&legacy.payload).unwrap();
        let open = r#"{"id":"00800000000000000000000000000384","sounding":["e","natural",4],"stop":[1,0],"written":null}"#;
        let stopped = r#"{"id":"00800000000000000000000000000384","sounding":["g","natural",4],"stop":[1,3],"written":null}"#;
        let bend = r#"{"id":"00800000000000000000000000000384","sounding":["g","natural",4],"stop":[1,3],"written":null,"bend":[[0,0],[45,4],[100,4]]}"#;
        assert!(wire.contains(open));
        let load = |note: &str| {
            let changed = wire.replacen(open, note, 1).into_bytes();
            let checksum = digest(&changed);
            Snapshot::load(changed, checksum)
        };
        assert_eq!(load(open).unwrap().payload, legacy.payload);
        let marked = load(bend).expect("a canonical curve on the stopped G");
        assert_eq!(
            marked.payload.as_ref(),
            wire.replacen(open, bend, 1).as_bytes()
        );
        let tone = marked.project.describe_note(fixture::g1()).unwrap();
        assert_eq!(tone.midi(), Some(67));
        assert_eq!(tone.bend().unwrap().points(), &[[0, 0], [45, 4], [100, 4]]);
        let field = r#""bend":[[0,0],[45,4],[100,4]]"#;
        for malformed in [
            r#""bend":null"#,
            r#""bend":"off""#,
            r#""bend":[] "#,
            r#""bend":[[0,0],[100,0]]"#,
            r#""bend":[[0,0],[60,4],[60,2],[100,4]]"#,
            r#""bend":[[0,0],[10,4],[25,2],[75,2],[100,4]]"#,
            r#""bend":[[0,0,1],[100,4]]"#,
            r#""bend":[[0,0],[100,13]]"#,
            r#""bend":[[0,0],[100,4.0]]"#,
            r#""bend":[[0,0],[100,-1]]"#,
            r#""bend":[[0,0],[100,4]],"bend":[[0,4],[100,4]]"#,
            r#""bend":[[0,0],[100,4]],"unknown":true"#,
        ] {
            assert!(
                matches!(load(&bend.replace(field, malformed)), Err(Error::Json(_))),
                "{malformed}"
            );
        }
        for flag in [
            r#""let_ring":true"#,
            r#""palm_mute":true"#,
            r#""articulation":"dead""#,
            r#""vibrato":"slight""#,
        ] {
            assert!(matches!(
                load(&bend.replace(field, &format!("{flag},{field}"))),
                Err(Error::Invalid("conflicting note marks"))
            ));
        }
        for missing_stop in [r#""stop":null,"#, ""] {
            assert!(matches!(
                load(&bend.replace(r#""stop":[1,3],"#, missing_stop)),
                Err(Error::Invalid("bend without a fret stop"))
            ));
        }
        let open_bend = open.replace(r#""written":null"#, &format!(r#""written":null,{field}"#));
        assert!(matches!(load(&open_bend), Err(Error::Structure(_))));
        assert!(matches!(
            load(&bend.replace(field, r#""bend": [[0,0],[45,4],[100,4]]"#)),
            Err(Error::Invalid("noncanonical snapshot"))
        ));
        let mut oversized = marked.payload.to_vec();
        oversized.resize(MAX_SNAPSHOT + 1, b' ');
        assert!(matches!(
            Snapshot::load(oversized, [0; 32]),
            Err(Error::Limit("snapshot bytes"))
        ));

        // The same stopped note is accepted when the bend field is absent.
        assert_eq!(
            load(stopped)
                .unwrap()
                .project
                .describe_note(fixture::g1())
                .unwrap()
                .bend(),
            None
        );
    }

    #[test]
    fn snapshot_tremolo_bar_vibrato_is_strict_and_separate_from_note_vibrato() {
        let legacy = Snapshot::new(fixture::Fixture::shared(120).project).unwrap();
        let wire = std::str::from_utf8(&legacy.payload).unwrap();
        let plain = r#""stop":[1,0],"written":null}]}"#;
        assert!(wire.contains(plain));
        let load =
            |content: &str| Snapshot::load(content.as_bytes().to_vec(), digest(content.as_bytes()));
        for (strength, expected) in [
            ("slight", FrettedVibrato::Slight),
            ("wide", FrettedVibrato::Wide),
        ] {
            let marked = format!(
                r#""stop":[1,0],"written":null,"vibrato":"slight"}}],"tremolo_bar_vibrato":"{strength}"}}"#
            );
            let content = wire.replacen(plain, &marked, 1);
            let restored = load(&content).unwrap();
            assert_eq!(restored.payload.as_ref(), content.as_bytes());
            let event =
                &restored.project.score().unwrap().parts()[0].staves()[0].voices()[0].events()[0];
            assert_eq!(event.id(), fixture::g1_event());
            assert_eq!(event.tremolo_bar_vibrato(), Some(expected));
            assert_eq!(
                restored
                    .project
                    .describe_note(fixture::g1())
                    .unwrap()
                    .vibrato(),
                Some(FrettedVibrato::Slight)
            );
        }
        for fields in [
            r#""tremolo_bar_vibrato":null"#,
            r#""tremolo_bar_vibrato":false"#,
            r#""tremolo_bar_vibrato":0"#,
            r#""tremolo_bar_vibrato":["slight"]"#,
            r#""tremolo_bar_vibrato":{"slight":true}"#,
            r#""tremolo_bar_vibrato":"off""#,
            r#""tremolo_bar_vibrato":"unknown""#,
            r#""tremolo_bar_vibrato":"slight","tremolo_bar_vibrato":"wide""#,
        ] {
            let changed = format!("{},{fields}}}", &plain[..plain.len() - 1]);
            assert!(
                matches!(
                    load(&wire.replacen(plain, &changed, 1)),
                    Err(Error::Json(_))
                ),
                "{fields}"
            );
        }
        let escaped = r#""stop":[1,0],"written":null}],"tremolo_bar_vibrato":"wid\u0065"}"#;
        assert!(matches!(
            load(&wire.replacen(plain, escaped, 1)),
            Err(Error::Invalid("noncanonical snapshot"))
        ));
        let rest = wire.replacen(
            r#""notes":[]}"#,
            r#""notes":[],"tremolo_bar_vibrato":"wide"}"#,
            1,
        );
        assert_ne!(rest, wire);
        assert!(matches!(
            load(&rest),
            Err(Error::Structure(StructureError::InvalidTremoloBarVibrato(
                _
            )))
        ));
        let dead =
            r#""stop":[1,0],"written":null,"articulation":"dead"}],"tremolo_bar_vibrato":"wide"}"#;
        assert!(matches!(
            load(&wire.replacen(plain, dead, 1)),
            Err(Error::Structure(StructureError::InvalidTremoloBarVibrato(
                _
            )))
        ));
    }
}
