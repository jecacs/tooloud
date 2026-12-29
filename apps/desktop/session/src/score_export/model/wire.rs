//! Receipt fields and strict decoding at the approval boundary.

use std::{collections::HashSet, fmt};

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, SeqAccess, Visitor},
};

use crate::protocol::object;

use super::{MAX_BARS, MAX_BYTES, MAX_ISSUES, MAX_PARTS, MAX_VOICE};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Format {
    Midi,
    MusicXml,
}

impl<'de> Deserialize<'de> for Format {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        match String::deserialize(input)?.as_str() {
            "midi" => Ok(Self::Midi),
            "musicXml" => Ok(Self::MusicXml),
            _ => Err(de::Error::custom("invalid score export format")),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Folder {
    HomeExports,
    PreviewExports,
}

impl<'de> Deserialize<'de> for Folder {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        match String::deserialize(input)?.as_str() {
            "homeExports" => Ok(Self::HomeExports),
            "previewExports" => Ok(Self::PreviewExports),
            _ => Err(de::Error::custom("invalid score export folder")),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Issue {
    pub(crate) code: String,
    pub(crate) count: u32,
    pub(crate) message: String,
    #[serde(
        default,
        deserialize_with = "present_location",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) part: Option<u32>,
    #[serde(
        default,
        deserialize_with = "present_location",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) bar: Option<u32>,
    #[serde(
        default,
        deserialize_with = "present_location",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) voice: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Review {
    pub(crate) ticket: String,
    pub(crate) folder: Folder,
    pub(crate) file_name: String,
    pub(crate) bytes: u32,
    pub(crate) sha256: String,
    pub(crate) parts: u32,
    pub(crate) written_bars: u32,
    pub(crate) performed_bars: u32,
    #[serde(deserialize_with = "issue_list")]
    pub(crate) issues: Vec<Issue>,
}

pub(crate) fn deserialize_review<'de, D: Deserializer<'de>>(input: D) -> Result<Review, D::Error> {
    let review: Review = object(input)?;
    if !is_hex(&review.ticket, 32)
        || !is_hex(&review.sha256, 64)
        || !(1..=89).contains(&review.file_name.len())
        || !bounded(review.bytes, MAX_BYTES)
        || !bounded(review.parts, MAX_PARTS)
        || !bounded(review.written_bars, MAX_BARS)
        || !bounded(review.performed_bars, MAX_BARS)
    {
        return Err(de::Error::custom("invalid score export review"));
    }
    let mut codes = HashSet::new();
    for issue in &review.issues {
        if issue.count == 0
            || !valid_code(&issue.code)
            || !(1..=256).contains(&issue.message.len())
            || issue.message.chars().any(char::is_control)
            || issue
                .part
                .is_some_and(|part| !(1..=review.parts).contains(&part))
            || issue
                .bar
                .is_some_and(|bar| !(1..=review.written_bars).contains(&bar))
            || issue
                .voice
                .is_some_and(|voice| issue.part.is_none() || !(1..=MAX_VOICE).contains(&voice))
            || !codes.insert(&issue.code)
        {
            return Err(de::Error::custom("invalid score export issue"));
        }
    }
    Ok(review)
}

fn bounded(value: u32, max: usize) -> bool {
    usize::try_from(value).is_ok_and(|value| (1..=max).contains(&value))
}

fn is_hex(value: &str, digits: usize) -> bool {
    value.len() == digits
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn valid_code(code: &str) -> bool {
    let mut bytes = code.bytes();
    code.len() <= 64
        && bytes.next().is_some_and(|byte| byte.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_alphanumeric())
}

fn present_location<'de, D: Deserializer<'de>>(input: D) -> Result<Option<u32>, D::Error> {
    u32::deserialize(input).map(Some)
}

fn issue_list<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<Issue>, D::Error> {
    struct IssueList;

    #[derive(Deserialize)]
    #[serde(transparent)]
    struct IssueObject(#[serde(deserialize_with = "object")] Issue);

    impl<'de> Visitor<'de> for IssueList {
        type Value = Vec<Issue>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(
                formatter,
                "an array of up to {MAX_ISSUES} export issue objects"
            )
        }

        fn visit_seq<S: SeqAccess<'de>>(self, mut entries: S) -> Result<Vec<Issue>, S::Error> {
            let mut issues = Vec::new();
            while let Some(IssueObject(issue)) = entries.next_element()? {
                if issues.len() == MAX_ISSUES {
                    return Err(de::Error::invalid_length(MAX_ISSUES + 1, &self));
                }
                issues.push(issue);
            }
            Ok(issues)
        }
    }

    input.deserialize_seq(IssueList)
}
