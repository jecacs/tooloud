//! The calls between the desktop window and the session.
//!
//! The same records in TypeScript are in `apps/desktop/src/session/protocol.ts`
//! and `packages/notation-adapter/src/contract.ts`. Identities travel as names
//! and exact times as text, because a JavaScript number holds neither.

use std::{fmt, marker::PhantomData};

use librecompose_project_core::{
    Alteration, BeatText, Dynamic, FrettedArticulation, FrettedBend, FrettedVibrato,
    HarmonicProjection, LocalOffset, NoteValue, PickStroke, Rational, SongMetadata, SpelledPitch,
    Step, TransitionKind, TupletRatio, ValueError, WrittenValue,
};
use serde::de::{
    DeserializeSeed, Error as _, IgnoredAny, IntoDeserializer, MapAccess, SeqAccess, Visitor,
    value::{MapAccessDeserializer, SeqAccessDeserializer},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A name that one open session issued. See `Names`.
pub type Name = String;

/// The scores that the session can open. All of them are original examples.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum ScoreChoice {
    Guitar,
    Bass4,
    ElectricGuitar6,
    ElectricGuitar7,
    ElectricGuitar8,
    ElectricGuitar9,
    GuitarDuo,
    LongGuitar,
    Piano,
    Percussion,
    Clarinet,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Base {
    Whole,
    Half,
    Quarter,
    Eighth,
    Sixteenth,
    ThirtySecond,
    SixtyFourth,
    HundredTwentyEighth,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Tuplet {
    pub actual: u16,
    pub normal: u16,
}

/// A written note value.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Value {
    pub base: Base,
    pub dots: u8,
    pub tuplet: Option<Tuplet>,
}

impl From<WrittenValue> for Value {
    fn from(value: WrittenValue) -> Self {
        Self {
            base: match value.base() {
                NoteValue::Whole => Base::Whole,
                NoteValue::Half => Base::Half,
                NoteValue::Quarter => Base::Quarter,
                NoteValue::Eighth => Base::Eighth,
                NoteValue::Sixteenth => Base::Sixteenth,
                NoteValue::ThirtySecond => Base::ThirtySecond,
                NoteValue::SixtyFourth => Base::SixtyFourth,
                NoteValue::HundredTwentyEighth => Base::HundredTwentyEighth,
            },
            dots: value.dots(),
            tuplet: value.tuplet().map(|ratio| Tuplet {
                actual: ratio.actual(),
                normal: ratio.normal(),
            }),
        }
    }
}

impl TryFrom<Value> for WrittenValue {
    type Error = ValueError;

    fn try_from(value: Value) -> Result<Self, ValueError> {
        let base = match value.base {
            Base::Whole => NoteValue::Whole,
            Base::Half => NoteValue::Half,
            Base::Quarter => NoteValue::Quarter,
            Base::Eighth => NoteValue::Eighth,
            Base::Sixteenth => NoteValue::Sixteenth,
            Base::ThirtySecond => NoteValue::ThirtySecond,
            Base::SixtyFourth => NoteValue::SixtyFourth,
            Base::HundredTwentyEighth => NoteValue::HundredTwentyEighth,
        };
        match value.tuplet {
            None => Self::new(base, value.dots),
            Some(Tuplet { actual, normal }) => {
                Self::with_tuplet(base, value.dots, TupletRatio::new(actual, normal)?)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum StepName {
    C,
    D,
    E,
    F,
    G,
    A,
    B,
}

/// A spelled pitch. The alteration counts semitones from -2 to 2.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Pitch {
    pub step: StepName,
    pub alteration: i8,
    pub octave: i8,
}

impl From<SpelledPitch> for Pitch {
    fn from(pitch: SpelledPitch) -> Self {
        Self {
            step: match pitch.step() {
                Step::C => StepName::C,
                Step::D => StepName::D,
                Step::E => StepName::E,
                Step::F => StepName::F,
                Step::G => StepName::G,
                Step::A => StepName::A,
                Step::B => StepName::B,
            },
            alteration: match pitch.alteration() {
                Alteration::DoubleFlat => -2,
                Alteration::Flat => -1,
                Alteration::Natural => 0,
                Alteration::Sharp => 1,
                Alteration::DoubleSharp => 2,
            },
            octave: pitch.octave(),
        }
    }
}

impl Pitch {
    /// Returns `None` for an alteration or a register that no score can hold.
    pub(crate) fn spelled(self) -> Option<SpelledPitch> {
        let step = match self.step {
            StepName::C => Step::C,
            StepName::D => Step::D,
            StepName::E => Step::E,
            StepName::F => Step::F,
            StepName::G => Step::G,
            StepName::A => Step::A,
            StepName::B => Step::B,
        };
        let alteration = match self.alteration {
            -2 => Alteration::DoubleFlat,
            -1 => Alteration::Flat,
            0 => Alteration::Natural,
            1 => Alteration::Sharp,
            2 => Alteration::DoubleSharp,
            _ => return None,
        };
        SpelledPitch::new(step, alteration, self.octave).ok()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Stop {
    pub string: u8,
    pub fret: u8,
}

/// Reads an exact time such as `7/2` or `3`.
pub(crate) fn exact(text: &str) -> Option<Rational> {
    let (numerator, denominator) = text.split_once('/').unwrap_or((text, "1"));
    Rational::new(numerator.parse().ok()?, denominator.parse().ok()?).ok()
}

// The calls.

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenCall {
    pub score: ScoreChoice,
    pub page: PageRequest,
    pub document_operation: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ReadCall {
    pub session: Name,
    pub page: PageRequest,
}

/// Reads up to 256 written measures starting at a one-based position.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverviewCall {
    pub session: Name,
    pub revision: String,
    pub first: usize,
    pub count: usize,
}

#[derive(Clone, Debug)]
pub struct SubmitCall {
    pub intent: Intent,
    pub page: PageRequest,
}

impl<'de> Deserialize<'de> for SubmitCall {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            intent: Object<Intent>,
            #[serde(deserialize_with = "submit_page")]
            page: PageRequest,
        }

        let Fields {
            intent: Object(intent),
            page,
        } = object(input)?;
        Ok(Self { intent, page })
    }
}

/// Write requests use named records. Keep ordinary page reads independent.
pub(crate) fn submit_page<'de, D: Deserializer<'de>>(input: D) -> Result<PageRequest, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct SubmitPage {
        first: usize,
        count: usize,
        step: Object<SubmitStep>,
        staff: Option<Name>,
        voice: u8,
        caret: Option<Object<SubmitCaret>>,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct SubmitStep {
        #[serde(deserialize_with = "name_of")]
        base: Base,
        dots: u8,
        tuplet: Option<Object<SubmitTuplet>>,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct SubmitTuplet {
        actual: u16,
        normal: u16,
    }

    #[derive(Deserialize)]
    #[serde(untagged, deny_unknown_fields)]
    enum SubmitCaret {
        At {
            measure: Name,
            onset: String,
        },
        InBar {
            number: usize,
            #[serde(deserialize_with = "name_of")]
            onset: Edge,
        },
    }

    let SubmitPage {
        first,
        count,
        step: Object(step),
        staff,
        voice,
        caret,
    } = object(input)?;
    Ok(PageRequest {
        first,
        count,
        step: Value {
            base: step.base,
            dots: step.dots,
            tuplet: step
                .tuplet
                .map(|Object(SubmitTuplet { actual, normal })| Tuplet { actual, normal }),
        },
        staff,
        voice,
        caret: caret.map(|Object(caret)| match caret {
            SubmitCaret::At { measure, onset } => CaretRequest::At { measure, onset },
            SubmitCaret::InBar { number, onset } => CaretRequest::InBar { number, onset },
        }),
    })
}

pub(crate) fn name_of<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<T, D::Error> {
    T::deserialize(String::deserialize(input)?.into_deserializer())
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct PageRequest {
    pub first: usize,
    pub count: usize,
    pub step: Value,
    pub staff: Option<Name>,
    pub voice: u8,
    pub caret: Option<CaretRequest>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(untagged)]
pub enum CaretRequest {
    At { measure: Name, onset: String },
    InBar { number: usize, onset: Edge },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Edge {
    First,
    Last,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub session: Name,
    pub expected: String,
    pub operation: String,
    #[serde(deserialize_with = "tagged_object")]
    pub action: Action,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum Action {
    Edit {
        #[serde(deserialize_with = "edit_objects")]
        edits: Vec<Edit>,
    },
    Bars(BarAction),
    Beats {
        passage: Box<crate::passage::Passage>,
    },
    AddGuitar {
        part: Name,
        #[serde(deserialize_with = "string_tag")]
        preset: GuitarPreset,
    },
    MovePart {
        part: Name,
        #[serde(deserialize_with = "string_tag")]
        direction: PartDirection,
    },
    DeletePart {
        part: Name,
        confirmed: bool,
    },
    AddVoice {
        staff: Name,
        voice: u8,
    },
    #[serde(deserialize_with = "without_action_fields")]
    Undo,
    #[serde(deserialize_with = "without_action_fields")]
    Redo,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum GuitarPreset {
    Guitar,
    Bass4,
    ElectricGuitar6,
    ElectricGuitar7,
    ElectricGuitar8,
    ElectricGuitar9,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum PartDirection {
    Up,
    Down,
}

fn without_action_fields<'de, D: Deserializer<'de>>(input: D) -> Result<(), D::Error> {
    // Internally tagged unit variants otherwise consume arbitrary extra fields.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Empty {}

    object::<_, Empty>(input).map(|_| ())
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BarAction {
    pub command: BarCommand,
    pub from: BarEndpoint,
    pub to: BarEndpoint,
    pub clipboard: Option<String>,
    #[serde(default)]
    pub replace: bool,
    #[serde(default, deserialize_with = "present_bar_insert")]
    pub insert: Option<BarInsert>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BarInsert {
    pub count: i64,
    #[serde(deserialize_with = "object")]
    pub meter: BarInsertMeter,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BarInsertMeter {
    pub beats: i64,
    pub unit: i64,
}

fn present_bar_insert<'de, D: Deserializer<'de>>(input: D) -> Result<Option<BarInsert>, D::Error> {
    object(input).map(Some)
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum BarCommand {
    Copy,
    Cut,
    Clear,
    Paste,
    PasteInsert,
    Duplicate,
    InsertBefore,
    InsertAfter,
    Delete,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BarEndpoint {
    pub measure: Name,
    /// One-based written position of the named measure at the expected revision.
    pub number: usize,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct Place {
    pub staff: Name,
    pub voice: u8,
    pub measure: Name,
    pub onset: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Edit {
    InsertFret {
        at: Place,
        value: Value,
        stop: Stop,
    },
    InsertWritten {
        at: Place,
        value: Value,
        pitch: Pitch,
        string: Option<u8>,
    },
    InsertRest {
        at: Place,
        value: Value,
    },
    AddFret {
        event: Name,
        stop: Stop,
    },
    AddWritten {
        event: Name,
        pitch: Pitch,
        string: Option<u8>,
    },
    ChangeFret {
        note: Name,
        stop: Stop,
    },
    ChangePitch {
        note: Name,
        pitch: Pitch,
        string: Option<u8>,
    },
    SetLetRing {
        note: Name,
        enabled: bool,
    },
    SetTie(TieEdit),
    SetTransition(TransitionEdit),
    SetPalmMute(PalmMuteEdit),
    SetArticulation(ArticulationEdit),
    SetVibrato(VibratoEdit),
    SetBend(BendEdit),
    SetTremoloBarVibrato(TremoloBarVibratoEdit),
    ChangeDuration {
        event: Name,
        value: Value,
    },
    DeleteNote {
        note: Name,
    },
    DeleteEvent {
        event: Name,
    },
    SetSongMetadata(SongMetadataFields),
    SetSection(SectionEdit),
    SetRepeatSection(SetRepeatSectionEdit),
    SetMeter(SetMeterEdit),
    SetWrittenKey(SetWrittenKeyEdit),
    SetClef(SetClefEdit),
    RemoveWrittenKey(RemoveBarMarkEdit),
    RemoveClef(RemoveBarMarkEdit),
    SetDynamic(SetDynamicEdit),
    RemoveDynamic(RemoveDynamicEdit),
    RetuneElectric(RetuneElectricEdit),
    SetCapo(SetCapoEdit),
}

impl Edit {
    pub(crate) fn is_local_technique(&self) -> bool {
        matches!(self, Self::SetArticulation(edit)
            if FrettedArticulation::from(edit.articulation).requires_playable_stop())
    }

    pub(crate) fn is_bar_context(&self) -> bool {
        matches!(
            self,
            Self::SetMeter(_)
                | Self::SetWrittenKey(_)
                | Self::SetClef(_)
                | Self::RemoveWrittenKey(_)
                | Self::RemoveClef(_)
        )
    }

    pub(crate) fn is_dynamic(&self) -> bool {
        matches!(self, Self::SetDynamic(_) | Self::RemoveDynamic(_))
    }

    pub(crate) fn is_setup(&self) -> bool {
        matches!(self, Self::RetuneElectric(_) | Self::SetCapo(_))
    }
}

pub(crate) const MAX_RETUNE_CHOICES: usize = 256;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RetuneElectricEdit {
    pub part: Name,
    #[serde(deserialize_with = "retune_objects::<_, _, 9>")]
    pub tuning: Vec<TuningPitch>,
    #[serde(deserialize_with = "string_tag")]
    pub preserve: RetunePreserve,
    #[serde(deserialize_with = "retune_objects::<_, _, MAX_RETUNE_CHOICES>")]
    pub choices: Vec<RetuneStringChoice>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SetCapoEdit {
    pub part: Name,
    pub capo: u8,
    #[serde(deserialize_with = "string_tag")]
    pub preserve: RetunePreserve,
    #[serde(deserialize_with = "retune_objects::<_, _, MAX_RETUNE_CHOICES>")]
    pub choices: Vec<RetuneStringChoice>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum RetunePreserve {
    Frets,
    Pitches,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TuningPitch {
    #[serde(deserialize_with = "string_tag")]
    pub step: StepName,
    pub alteration: i8,
    pub octave: i8,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RetuneStringChoice {
    pub note: Name,
    pub string: u8,
}

fn string_tag<'de, D: Deserializer<'de>, T: Deserialize<'de>>(input: D) -> Result<T, D::Error> {
    T::deserialize(String::deserialize(input)?.into_deserializer())
}

fn retune_objects<'de, D, T, const MAX: usize>(input: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Objects<T, const MAX: usize>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>, const MAX: usize> Visitor<'de> for Objects<T, MAX> {
        type Value = Vec<T>;

        fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(out, "an array of up to {MAX} objects")
        }

        fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Vec<T>, S::Error> {
            let mut values = Vec::new();
            while let Some(Object(value)) = seq.next_element()? {
                if values.len() == MAX {
                    return Err(serde::de::Error::invalid_length(MAX + 1, &self));
                }
                values.push(value);
            }
            Ok(values)
        }
    }

    input.deserialize_seq(Objects::<T, MAX>(PhantomData))
}

#[derive(Deserialize)]
#[serde(transparent, bound(deserialize = "T: Deserialize<'de>"))]
struct Object<T>(#[serde(deserialize_with = "object")] T);

pub(crate) fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<T, D::Error> {
    struct ObjectVisitor<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
        type Value = T;

        fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            out.write_str("an object")
        }

        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    input.deserialize_map(ObjectVisitor(PhantomData))
}

#[derive(Clone, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SectionEdit {
    #[serde(deserialize_with = "bar_endpoint")]
    pub at: BarEndpoint,
    #[serde(deserialize_with = "section_text")]
    pub label: String,
}

impl fmt::Debug for SectionEdit {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("SectionEdit")
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

fn bar_endpoint<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BarEndpoint, D::Error> {
    object(deserializer)
        .map_err(|_| serde::de::Error::custom("expected a bar endpoint with measure and number"))
}

fn section_text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    String::deserialize(deserializer).map_err(|_| serde::de::Error::custom("expected section text"))
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SetRepeatSectionEdit {
    pub staff: Name,
    #[serde(deserialize_with = "bar_endpoint")]
    pub at: BarEndpoint,
    #[serde(default, deserialize_with = "present_repeat_start")]
    pub replace: Option<i64>,
    pub section: RepeatChoice,
}

fn present_repeat_start<'de, D: Deserializer<'de>>(input: D) -> Result<Option<i64>, D::Error> {
    i64::deserialize(input).map(Some)
}

/// One complete section in one-based written bar numbers.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum RepeatSectionView {
    Counted {
        start: i64,
        end: i64,
        times: i64,
    },
    Alternate {
        start: i64,
        first: i64,
        second: i64,
        last: i64,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RepeatChoice {
    Set(RepeatSectionView),
    Off,
}

impl<'de> Deserialize<'de> for RepeatChoice {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct ChoiceVisitor;

        impl<'de> Visitor<'de> for ChoiceVisitor {
            type Value = RepeatChoice;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("a complete repeat section or \"off\"")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                RepeatSectionView::deserialize(MapAccessDeserializer::new(TaggedFields {
                    map,
                    tag_name: "kind",
                    tag: false,
                }))
                .map(RepeatChoice::Set)
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                if value == "off" {
                    Ok(RepeatChoice::Off)
                } else {
                    Err(E::invalid_value(serde::de::Unexpected::Str(value), &self))
                }
            }
        }

        input.deserialize_any(ChoiceVisitor)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SetMeterEdit {
    pub staff: Name,
    #[serde(deserialize_with = "bar_endpoint")]
    pub at: BarEndpoint,
    #[serde(deserialize_with = "object")]
    pub meter: BarInsertMeter,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SetWrittenKeyEdit {
    pub staff: Name,
    #[serde(deserialize_with = "bar_endpoint")]
    pub at: BarEndpoint,
    pub fifths: i64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SetClefEdit {
    pub staff: Name,
    #[serde(deserialize_with = "bar_endpoint")]
    pub at: BarEndpoint,
    #[serde(deserialize_with = "name_of")]
    pub clef: ClefName,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RemoveBarMarkEdit {
    pub staff: Name,
    #[serde(deserialize_with = "bar_endpoint")]
    pub at: BarEndpoint,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SetDynamicEdit {
    pub staff: Name,
    pub measure: Name,
    #[serde(deserialize_with = "dynamic_onset")]
    pub onset: LocalOffset,
    #[serde(deserialize_with = "dynamic_level")]
    pub level: Dynamic,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RemoveDynamicEdit {
    pub staff: Name,
    pub measure: Name,
    #[serde(deserialize_with = "dynamic_onset")]
    pub onset: LocalOffset,
}

fn dynamic_onset<'de, D: Deserializer<'de>>(deserializer: D) -> Result<LocalOffset, D::Error> {
    let text = String::deserialize(deserializer)?;
    exact(&text)
        .filter(|value| value.to_string() == text)
        .and_then(|value| LocalOffset::new(value).ok())
        .ok_or_else(|| serde::de::Error::custom("expected a canonical nonnegative exact onset"))
}

#[derive(Deserialize, Serialize)]
#[serde(remote = "Dynamic", rename_all = "lowercase")]
enum DynamicLevel {
    Ppp,
    Pp,
    P,
    Mp,
    Mf,
    F,
    Ff,
    Fff,
}

fn dynamic_level<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Dynamic, D::Error> {
    DynamicLevel::deserialize(String::deserialize(deserializer)?.into_deserializer())
}

/// The three authored credit fields. Empty strings represent absent credits.
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SongMetadataFields {
    pub title: String,
    pub artist: String,
    pub author: String,
}

impl fmt::Debug for SongMetadataFields {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("SongMetadataFields")
            .finish_non_exhaustive()
    }
}

impl From<&SongMetadata> for SongMetadataFields {
    fn from(metadata: &SongMetadata) -> Self {
        Self {
            title: metadata.title().to_owned(),
            artist: metadata.artist().to_owned(),
            author: metadata.author().to_owned(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TieEdit {
    pub from: Name,
    pub to: Name,
    pub enabled: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TransitionEdit {
    pub from: Name,
    pub to: Name,
    /// The required string `off` clears the connection.
    #[serde(deserialize_with = "transition_setting")]
    pub kind: Option<TransitionKind>,
}

/// One of the written connections the editor can set.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TransitionMark {
    ShiftSlide,
    LegatoSlide,
    HammerOn,
    PullOff,
}

impl From<TransitionKind> for TransitionMark {
    fn from(kind: TransitionKind) -> Self {
        match kind {
            TransitionKind::ShiftSlide => Self::ShiftSlide,
            TransitionKind::LegatoSlide => Self::LegatoSlide,
            TransitionKind::HammerOn => Self::HammerOn,
            TransitionKind::PullOff => Self::PullOff,
        }
    }
}

fn transition_setting<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<TransitionKind>, D::Error> {
    let tag = String::deserialize(input)?;
    if tag == "off" {
        return Ok(None);
    }
    TransitionMark::deserialize(tag.into_deserializer()).map(|mark| {
        Some(match mark {
            TransitionMark::ShiftSlide => TransitionKind::ShiftSlide,
            TransitionMark::LegatoSlide => TransitionKind::LegatoSlide,
            TransitionMark::HammerOn => TransitionKind::HammerOn,
            TransitionMark::PullOff => TransitionKind::PullOff,
        })
    })
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PalmMuteEdit {
    pub note: Name,
    pub enabled: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ArticulationEdit {
    pub note: Name,
    #[serde(deserialize_with = "articulation_tag")]
    pub articulation: Articulation,
    pub enabled: bool,
}

/// An authored articulation of an ordinary fretted tone.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Articulation {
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

impl From<FrettedArticulation> for Articulation {
    fn from(articulation: FrettedArticulation) -> Self {
        match articulation {
            FrettedArticulation::Dead => Self::Dead,
            FrettedArticulation::Staccato => Self::Staccato,
            FrettedArticulation::Accent => Self::Accent,
            FrettedArticulation::HeavyAccent => Self::HeavyAccent,
            FrettedArticulation::Tenuto => Self::Tenuto,
            FrettedArticulation::Ghost => Self::Ghost,
            FrettedArticulation::NaturalHarmonic => Self::NaturalHarmonic,
            FrettedArticulation::ArtificialHarmonic => Self::ArtificialHarmonic,
            FrettedArticulation::TremoloEighth => Self::TremoloEighth,
            FrettedArticulation::TremoloSixteenth => Self::TremoloSixteenth,
            FrettedArticulation::TremoloThirtySecond => Self::TremoloThirtySecond,
        }
    }
}

impl From<Articulation> for FrettedArticulation {
    fn from(articulation: Articulation) -> Self {
        match articulation {
            Articulation::Dead => Self::Dead,
            Articulation::Staccato => Self::Staccato,
            Articulation::Accent => Self::Accent,
            Articulation::HeavyAccent => Self::HeavyAccent,
            Articulation::Tenuto => Self::Tenuto,
            Articulation::Ghost => Self::Ghost,
            Articulation::NaturalHarmonic => Self::NaturalHarmonic,
            Articulation::ArtificialHarmonic => Self::ArtificialHarmonic,
            Articulation::TremoloEighth => Self::TremoloEighth,
            Articulation::TremoloSixteenth => Self::TremoloSixteenth,
            Articulation::TremoloThirtySecond => Self::TremoloThirtySecond,
        }
    }
}

fn articulation_tag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Articulation, D::Error> {
    Articulation::deserialize(String::deserialize(deserializer)?.into_deserializer())
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct VibratoEdit {
    pub note: Name,
    /// The required string `off` clears the mark.
    #[serde(deserialize_with = "vibrato_setting")]
    pub vibrato: Option<Vibrato>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BendEdit {
    pub note: Name,
    /// The required string `off` clears the curve.
    #[serde(deserialize_with = "bend_setting")]
    pub(crate) bend: Option<Bend>,
}

/// A checked array of time percentage and quarter-tone height pairs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Bend(pub(crate) FrettedBend);

impl From<FrettedBend> for Bend {
    fn from(bend: FrettedBend) -> Self {
        Self(bend)
    }
}

impl Serialize for Bend {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.points().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Bend {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Curve;

        impl<'de> Visitor<'de> for Curve {
            type Value = Bend;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a bend curve of two to four [time, height] pairs")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut points: A) -> Result<Bend, A::Error> {
                let mut curve = [[0; 2]; 4];
                let mut len = 0;
                for point in &mut curve {
                    let Some(pair) = points.next_element()? else {
                        break;
                    };
                    *point = pair;
                    len += 1;
                }
                if len == curve.len() && points.next_element::<IgnoredAny>()?.is_some() {
                    return Err(A::Error::invalid_length(len + 1, &self));
                }
                FrettedBend::new(&curve[..len])
                    .map(Bend)
                    .map_err(|_| A::Error::custom("invalid bend curve"))
            }
        }

        input.deserialize_seq(Curve)
    }
}

fn bend_setting<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Bend>, D::Error> {
    struct Setting;

    impl<'de> Visitor<'de> for Setting {
        type Value = Option<Bend>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a bend curve or the string off")
        }

        fn visit_str<E: serde::de::Error>(self, tag: &str) -> Result<Option<Bend>, E> {
            if tag == "off" {
                return Ok(None);
            }
            Err(E::invalid_value(serde::de::Unexpected::Str(tag), &self))
        }

        fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Option<Bend>, A::Error> {
            Bend::deserialize(SeqAccessDeserializer::new(seq)).map(Some)
        }
    }

    input.deserialize_any(Setting)
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TremoloBarVibratoEdit {
    pub event: Name,
    /// The required string `off` clears the mark.
    #[serde(deserialize_with = "vibrato_setting")]
    pub vibrato: Option<Vibrato>,
}

/// A written vibrato strength on a fretted tone or attack.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Vibrato {
    Slight,
    Wide,
}

impl From<FrettedVibrato> for Vibrato {
    fn from(vibrato: FrettedVibrato) -> Self {
        match vibrato {
            FrettedVibrato::Slight => Self::Slight,
            FrettedVibrato::Wide => Self::Wide,
        }
    }
}

impl From<Vibrato> for FrettedVibrato {
    fn from(vibrato: Vibrato) -> Self {
        match vibrato {
            Vibrato::Slight => Self::Slight,
            Vibrato::Wide => Self::Wide,
        }
    }
}

/// The written direction of a pick stroke on an ordinary fretted attack.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PickDirection {
    Up,
    Down,
}

impl From<PickStroke> for PickDirection {
    fn from(stroke: PickStroke) -> Self {
        match stroke {
            PickStroke::Up => Self::Up,
            PickStroke::Down => Self::Down,
        }
    }
}

fn vibrato_setting<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Vibrato>, D::Error> {
    let tag = String::deserialize(input)?;
    if tag == "off" {
        return Ok(None);
    }
    Vibrato::deserialize(tag.into_deserializer()).map(Some)
}

fn edit_objects<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Edit>, D::Error> {
    #[derive(Deserialize)]
    #[serde(transparent)]
    struct WireEdit(#[serde(deserialize_with = "tagged_object")] Edit);

    Ok(Vec::<WireEdit>::deserialize(deserializer)?
        .into_iter()
        .map(|wire| wire.0)
        .collect())
}

fn tagged_object<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct TaggedObject<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for TaggedObject<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("an object with a string do field")
        }

        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(MapAccessDeserializer::new(TaggedFields {
                map,
                tag_name: "do",
                tag: false,
            }))
        }
    }

    deserializer.deserialize_map(TaggedObject(PhantomData))
}

// Serde accepts ordinals for internally tagged enums. Read the wire tag as
// text while leaving field validation and duplicate detection to the enum.
struct TaggedFields<M> {
    map: M,
    tag_name: &'static str,
    tag: bool,
}

impl<'de, M: MapAccess<'de>> MapAccess<'de> for TaggedFields<M> {
    type Error = M::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, M::Error> {
        let Some(key) = self.map.next_key::<String>()? else {
            return Ok(None);
        };
        self.tag = key == self.tag_name;
        seed.deserialize(key.into_deserializer()).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, M::Error> {
        if self.tag {
            let tag = self.map.next_value::<String>()?;
            seed.deserialize(tag.into_deserializer())
        } else {
            self.map.next_value_seed(seed)
        }
    }
}

// The answers.

/// Written activity in the requested range, truncated at the end of the score.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub session: Name,
    pub revision: String,
    pub measure_count: usize,
    pub measures: Vec<OverviewMeasure>,
    pub parts: Vec<OverviewPart>,
}

#[derive(Debug, Serialize)]
pub struct OverviewMeasure {
    pub number: usize,
    pub measure: Name,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct OverviewPart {
    pub part: Name,
    /// One count record per returned measure, in the same order.
    pub bars: Vec<BarActivity>,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct BarActivity {
    pub pitches: usize,
    pub percussion: usize,
    pub rests: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub score: ScoreWindow,
    pub song_metadata: SongMetadataFields,
    /// Exact quarter notes per minute throughout the performance, or None if the rate varies.
    pub constant_quarter_tempo: Option<String>,
    /// The operation that advanced the revision, or None in a newly opened session.
    pub last_operation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<crate::ProjectStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tabbed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scratch_dirty: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clipboard: Option<ClipboardStatus>,
    pub staff: Name,
    pub voice: u8,
    pub stops: Vec<CaretStop>,
    pub caret: usize,
    pub can_undo: bool,
    pub can_redo: bool,
    #[serde(
        rename = "undoHistoryTruncated",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub undo_history_truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ClipboardStatus {
    pub token: String,
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CaretStop {
    pub measure: Name,
    pub number: usize,
    pub onset: String,
    pub beat: String,
    pub cell: usize,
    pub within: f64,
    pub event: Option<Name>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoreWindow {
    pub session: Name,
    pub revision: String,
    pub measure_count: usize,
    pub measures: Vec<MeasureHead>,
    pub parts: Vec<PartView>,
    /// Existing links remain visible when the form or topology precludes editing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tie_editing_unavailable: bool,
    /// Full written extents of the accepted repeat groups intersecting this page.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub repeat_sections: Vec<RepeatSectionView>,
    /// The project can edit whole repeat groups, independently of this page.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub repeat_editing: bool,
    /// The project's form, when nonlinear or marked, including across page boundaries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nonlinear_form: Option<NonlinearForm>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NonlinearForm {
    /// The complete repeat sections exactly describe the performed order.
    Repeat,
    /// The score has another performance order or unsupported signs.
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MeasureHead {
    pub measure: Name,
    pub number: usize,
    pub meter: Option<Meter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// Exact quarter-note length of the source bar for a projected cross-bar transition.
    #[serde(rename = "actualLength", skip_serializing_if = "Option::is_none")]
    pub actual_length: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Meter {
    pub beats: u8,
    pub unit: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PartView {
    pub part: Name,
    pub instrument: Instrument,
    pub staves: Vec<StaffView>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Instrument {
    Fretted {
        strings: Vec<OpenString>,
        capo: u8,
        highest_fret: u8,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        electric_guitar: bool,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        standard_bass: bool,
    },
    Pitched,
    Percussion,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OpenString {
    pub string: usize,
    pub open: Pitch,
    pub midi: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StaffView {
    pub staff: Name,
    pub bars: Vec<BarView>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ClefName {
    Treble,
    Bass,
    Alto,
    Tenor,
    TrebleOctaveDown,
    BassOctaveDown,
    Percussion,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MeterEdit {
    Full,
    EqualLength,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BarView {
    pub measure: Name,
    pub clef: ClefName,
    pub written_key: i8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meter_edit: Option<MeterEdit>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub key_edit: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub clef_edit: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub explicit_key: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub explicit_clef: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherited_key: Option<i8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherited_clef: Option<ClefName>,
    pub ladder: Vec<LadderStep>,
    pub voices: Vec<VoiceView>,
    /// Explicit marks in written order, including positions without an attack.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dynamics: Vec<DynamicMark>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DynamicMark {
    pub onset: String,
    /// None means the mark applies to the staff.
    pub voice: Option<u8>,
    #[serde(with = "DynamicLevel")]
    pub level: Dynamic,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct LadderStep {
    pub place: i32,
    pub pitch: Pitch,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceView {
    pub voice: u8,
    pub cells: Vec<Cell>,
    /// Number of projected cells before the page is sent.
    pub cell_count: usize,
    /// The core found empty time in this voice. Absent if the gap projection is incomplete.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_gap: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Cell {
    Notes {
        event: Name,
        onset: String,
        value: Value,
        notes: Vec<NoteView>,
        /// The written vibrato strength shared by this fretted attack.
        #[serde(rename = "tremoloBarVibrato", skip_serializing_if = "Option::is_none")]
        tremolo_bar_vibrato: Option<Vibrato>,
        /// The written pick stroke shared by this fretted event.
        #[serde(rename = "pickStroke", skip_serializing_if = "Option::is_none")]
        pick_stroke: Option<PickDirection>,
        /// The literal instruction shared by this fretted event.
        #[serde(
            rename = "beatText",
            skip_serializing_if = "Option::is_none",
            serialize_with = "serialize_beat_text"
        )]
        beat_text: Option<BeatText>,
    },
    Rest {
        event: Name,
        onset: String,
        value: Value,
    },
    /// Empty time. If an exact gap does not fit a written value, the value
    /// supplies room for drawing and the session still places the caret exactly.
    Space { onset: String, value: Value },
}

pub(crate) fn serialize_beat_text<S>(
    text: &Option<BeatText>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    text.as_ref().map(BeatText::as_str).serialize(serializer)
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NoteView {
    pub note: Name,
    pub written: Option<Pitch>,
    pub sounding: Option<Pitch>,
    pub midi: Option<u8>,
    pub stop: Option<Stop>,
    /// The authored Let ring mark on an ordinary fretted note.
    #[serde(rename = "letRing", skip_serializing_if = "std::ops::Not::not")]
    pub let_ring: bool,
    /// The authored Palm mute mark on an ordinary fretted note.
    #[serde(rename = "palmMute", skip_serializing_if = "std::ops::Not::not")]
    pub palm_mute: bool,
    /// A named articulation of this ordinary fretted note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub articulation: Option<Articulation>,
    /// Performed pitch and capo-relative touch of a validated harmonic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harmonic: Option<Harmonic>,
    /// The written vibrato strength of this ordinary fretted note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vibrato: Option<Vibrato>,
    /// The written bend curve of this ordinary fretted note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) bend: Option<Bend>,
    /// The source of an unambiguous incoming tie.
    #[serde(rename = "tieFrom", skip_serializing_if = "Option::is_none")]
    pub tie_from: Option<Name>,
    /// The destination of an unambiguous outgoing tie.
    #[serde(rename = "tieTo", skip_serializing_if = "Option::is_none")]
    pub tie_to: Option<Name>,
    /// Marks a tied note with neither directional link projected.
    #[serde(rename = "tieEndpoint", skip_serializing_if = "std::ops::Not::not")]
    pub tie_endpoint: bool,
    /// An available new destination selected from the current score.
    #[serde(rename = "tieCandidate", skip_serializing_if = "Option::is_none")]
    pub tie_candidate: Option<Name>,
    /// MusicXML cannot preserve this incoming tie's written pitch and stop.
    #[serde(
        rename = "tieMusicXmlIncomingLimited",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub tie_music_xml_incoming_limited: bool,
    /// MusicXML cannot preserve this outgoing tie or its offered destination.
    #[serde(
        rename = "tieMusicXmlOutgoingLimited",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub tie_music_xml_outgoing_limited: bool,
    /// Written source and kind of the incoming connection.
    #[serde(rename = "transitionFrom", skip_serializing_if = "Option::is_none")]
    pub transition_from: Option<TransitionLink>,
    /// Written destination and kind of the outgoing connection.
    #[serde(rename = "transitionTo", skip_serializing_if = "Option::is_none")]
    pub transition_to: Option<TransitionLink>,
    /// A valid destination in the same staff and voice.
    #[serde(
        rename = "transitionCandidate",
        skip_serializing_if = "Option::is_none"
    )]
    pub transition_candidate: Option<TransitionCandidate>,
    pub percussion: Option<String>,
    pub diagnostics: Vec<String>,
}

/// Read-only harmonic projection. The note's pitch and stop describe its base.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Harmonic {
    /// Performed MIDI key.
    pub key: u8,
    /// Fret at which to touch the string, relative to the capo.
    pub touch: u8,
}

impl From<HarmonicProjection> for Harmonic {
    fn from(harmonic: HarmonicProjection) -> Self {
        Self {
            key: harmonic.key(),
            touch: harmonic.touch().get(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TransitionLink {
    pub note: Name,
    pub kind: TransitionMark,
    /// The direction from source to destination when the partner is off-page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ascending: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TransitionCandidate {
    pub note: Name,
    pub ascending: bool,
    /// The destination is just beyond the last visible measure.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub clipped: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Submitted {
    pub reply: Reply,
    /// The current score. Undo and Redo follow the changed region when their
    /// receipt still describes the current revision.
    pub page: Page,
    /// The current window passage clipboard on beat submissions.
    #[serde(rename = "beatClipboard", skip_serializing_if = "Option::is_none")]
    pub beat_clipboard: Option<ClipboardStatus>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "camelCase")]
pub enum Reply {
    Done {
        operation: String,
        revision: String,
        change: Change,
    },
    Stale {
        current: String,
    },
    Refused {
        refusal: Refusal,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Change {
    Unchanged,
    Edited {
        transaction: Name,
        notes: Vec<Name>,
        events: Vec<Name>,
    },
    Undone {
        transaction: Name,
        notes: Vec<Name>,
        events: Vec<Name>,
    },
    Redone {
        transaction: Name,
        notes: Vec<Name>,
        events: Vec<Name>,
    },
}

/// Why the score did not accept an action. Nothing changed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Refusal {
    pub reason: &'static str,
    pub message: String,
    pub choices: Vec<Stop>,
    #[serde(rename = "retuneChoices", skip_serializing_if = "Vec::is_empty")]
    pub retune_choices: Vec<RetuneNoteChoice>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RetuneNoteChoice {
    pub note: Name,
    pub bar: usize,
    pub onset: String,
    pub string: u8,
    pub pitch: Pitch,
    pub stops: Vec<Stop>,
}

/// Why a call could not be served at all.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CallError {
    pub reason: &'static str,
    pub message: String,
}

impl CallError {
    pub(crate) fn new(reason: &'static str, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: message.into(),
        }
    }
}
