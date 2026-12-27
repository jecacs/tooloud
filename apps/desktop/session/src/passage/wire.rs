use std::fmt;
use std::marker::PhantomData;

use serde::de::{
    DeserializeSeed, IntoDeserializer, MapAccess, Visitor, value::MapAccessDeserializer,
};
use serde::{Deserialize, Deserializer};

/// One command on written events in a single voice.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(
    remote = "Self",
    tag = "command",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum Passage {
    Copy {
        #[serde(deserialize_with = "object")]
        range: Range,
        #[serde(deserialize_with = "required_previous")]
        previous: Option<String>,
    },
    Cut {
        #[serde(deserialize_with = "object")]
        range: Range,
        #[serde(deserialize_with = "required_previous")]
        previous: Option<String>,
    },
    Clear {
        #[serde(deserialize_with = "object")]
        range: Range,
    },
    Paste {
        #[serde(deserialize_with = "object")]
        at: Caret,
        #[serde(default, deserialize_with = "present_range")]
        range: Option<Range>,
        clipboard: String,
        replace: bool,
    },
    Technique {
        #[serde(deserialize_with = "object")]
        range: Range,
        #[serde(deserialize_with = "technique_name")]
        technique: Technique,
        enabled: bool,
    },
}

impl Passage {
    pub(crate) fn transfer(&self) -> Option<Option<&str>> {
        match self {
            Self::Copy { previous, .. } | Self::Cut { previous, .. } => Some(previous.as_deref()),
            _ => None,
        }
    }

    pub(crate) fn paste_token(&self) -> Option<&str> {
        match self {
            Self::Paste { clipboard, .. } => Some(clipboard),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for Passage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct CommandVisitor;

        impl<'de> Visitor<'de> for CommandVisitor {
            type Value = Passage;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a passage command object")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                Passage::deserialize(MapAccessDeserializer::new(CommandFields {
                    map,
                    command: false,
                }))
            }
        }

        deserializer.deserialize_map(CommandVisitor)
    }
}

// Serde's tagged-enum visitor accepts an ordinal as well as a variant name.
// The passage wire uses string command names only.
struct CommandFields<M> {
    map: M,
    command: bool,
}

impl<'de, M: MapAccess<'de>> MapAccess<'de> for CommandFields<M> {
    type Error = M::Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, M::Error> {
        let Some(key) = self.map.next_key::<String>()? else {
            return Ok(None);
        };
        self.command = key == "command";
        seed.deserialize(key.into_deserializer()).map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, M::Error> {
        if self.command {
            let name = self.map.next_value::<String>()?;
            seed.deserialize(name.into_deserializer())
        } else {
            self.map.next_value_seed(seed)
        }
    }
}

/// A range of complete written events in one staff and voice.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Range {
    pub(super) part: String,
    pub(super) staff: String,
    pub(super) voice: u8,
    #[serde(deserialize_with = "object")]
    pub(super) from: Endpoint,
    #[serde(deserialize_with = "object")]
    pub(super) to: Endpoint,
}

/// A named written event at an exact position.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    #[serde(deserialize_with = "object")]
    pub(super) bar: Bar,
    pub(super) onset: String,
    pub(super) event: String,
}

/// A destination onset, which may be empty.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Caret {
    pub(super) part: String,
    pub(super) staff: String,
    pub(super) voice: u8,
    #[serde(deserialize_with = "object")]
    pub(super) bar: Bar,
    pub(super) onset: String,
}

/// A named bar paired with its one-based written position.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Bar {
    pub(super) measure: String,
    pub(super) number: usize,
}

/// A fretted mark that can apply to all eligible tones in a passage.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Technique {
    SetLetRing,
    SetPalmMute,
    Dead,
    Staccato,
    Accent,
    HeavyAccent,
    Tenuto,
}

fn technique_name<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Technique, D::Error> {
    Technique::deserialize(String::deserialize(deserializer)?.into_deserializer())
}

fn required_previous<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::deserialize(deserializer)
}

fn present_range<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Range>, D::Error> {
    object(deserializer).map(Some)
}

// Struct visitors generated by Serde can also accept positional sequences.
// Each nested record on this wire must be an object with named fields.
fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<T, D::Error> {
    struct ObjectVisitor<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a passage record object")
        }

        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    deserializer.deserialize_map(ObjectVisitor(PhantomData))
}
