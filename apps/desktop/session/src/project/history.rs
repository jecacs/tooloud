//! Local read-only paging and comparison of explicit Saves.

use std::{collections::HashMap, fmt::Write as _};

use librecompose_project_core::{
    BeatText, MeasureId, MeasurePosition, NoteDescription, Project, SpelledPitch, VoiceSlot,
    WrittenValue,
};
use librecompose_project_io::{Error, VersionId, Writer, WrittenEvent};
use serde::Serialize;

use super::ProjectResult;
use crate::protocol::serialize_beat_text;
use crate::{
    Answer, Articulation, Bend, CallError, Harmonic, Host, PickDirection, Pitch, Stop,
    TransitionMark, Value, Vibrato, check_revision, documents::closed_session, revision,
};

const PAGE_SIZE: u16 = 20;
const SAMPLE_SIZE: usize = 32;
// Every measure, event, note and transition visited by the diff owns at least
// one separately encoded 34-byte identity token. The pair budget therefore
// also bounds these diff inputs to at most 61,680 combined rows.
const MAX_COMBINED_SNAPSHOT_BYTES: usize = 2 * 1024 * 1024;
const MAX_REPLY_BYTES: usize = 64 * 1024;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionList {
    session: String,
    revision: String,
    head: Option<String>,
    cursor: Option<String>,
    versions: Vec<String>,
    next_cursor: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionComparison {
    session: String,
    revision: String,
    head: String,
    before: String,
    after: String,
    unchanged: bool,
    notes: Changes<Change<NoteFacts>>,
    events: Changes<Change<EventFacts>>,
    #[serde(skip_serializing_if = "Changes::is_empty")]
    transitions: Changes<TransitionFacts>,
    score_changed: bool,
    timeline_changed: bool,
    media_changed: bool,
    song_metadata_changed: bool,
}

impl Host {
    fn review_writer(&self, name: &str, expected: &str) -> Result<&Writer, CallError> {
        let session = self.sessions.get(name).ok_or_else(closed_session)?;
        if expected.len() > 20 {
            return Err(bad_revision());
        }
        check_revision(
            revision(expected).map_err(|_| bad_revision())?,
            session.revision(),
        )?;
        let managed = session.editor.managed();
        if self.recovery.as_ref().is_some_and(|pending| {
            managed.map_or(pending.session == name, |managed| pending.id == managed.id)
        }) {
            return Err(recovery_pending());
        }
        let managed = managed
            .filter(|managed| !managed.is_uncertain())
            .ok_or_else(unavailable)?;
        Ok(&managed.writer)
    }

    pub(super) fn list_versions(
        &self,
        session: String,
        expected: String,
        cursor: Option<&str>,
        head: Option<&str>,
    ) -> Result<ProjectResult, CallError> {
        let writer = self.review_writer(&session, &expected)?;
        let continuation = match (head, cursor) {
            (None, None) => None,
            (Some(head), Some(cursor)) => {
                Some((version_id(Some(head))?, version_id(Some(cursor))?))
            }
            _ => return Err(bad_version()),
        };
        let page = writer
            .review_page(continuation, PAGE_SIZE)
            .map_err(read_error)?;
        let head = writer.current_version();
        let next_cursor = page.last().copied().filter(|last| Some(*last) != head);
        bounded(ProjectResult::Versions(VersionList {
            session,
            revision: expected,
            head: head.map(|id| hex(id.to_bytes())),
            cursor: cursor.map(str::to_owned),
            versions: page.into_iter().map(|id| hex(id.to_bytes())).collect(),
            next_cursor: next_cursor.map(|id| hex(id.to_bytes())),
        }))
    }

    pub(super) fn compare_versions(
        &self,
        session: String,
        revision: String,
        head: Option<&str>,
        before: Option<&str>,
        after: Option<&str>,
    ) -> Result<ProjectResult, CallError> {
        let writer = self.review_writer(&session, &revision)?;
        let head = version_id(head)?;
        let (before, after) = writer
            .review_pair(
                head,
                version_id(before)?,
                version_id(after)?,
                MAX_COMBINED_SNAPSHOT_BYTES,
            )
            .map_err(read_error)?;
        let diff = before.diff(&after).map_err(read_error)?;
        let before_bars = BarNumbers::new(&before.project);
        let after_bars = BarNumbers::new(&after.project);
        let notes = Changes::from_rows(
            diff.notes
                .into_iter()
                .map(|row| (row.before.is_some(), row.after.is_some(), row)),
            |row| Change {
                id: hex(row.id.to_bytes()),
                before: row
                    .before
                    .map(|note| NoteFacts::new(&note, row.before_override, &before_bars)),
                after: row
                    .after
                    .map(|note| NoteFacts::new(&note, row.after_override, &after_bars)),
            },
        );
        let events = Changes::from_rows(
            diff.events
                .into_iter()
                .map(|row| (row.before.is_some(), row.after.is_some(), row)),
            |row| Change {
                id: hex(row.id.to_bytes()),
                before: row
                    .before
                    .map(|event| EventFacts::new(&event, &before_bars)),
                after: row.after.map(|event| EventFacts::new(&event, &after_bars)),
            },
        );
        let transitions = Changes::from_rows(
            diff.transitions
                .into_iter()
                .map(|row| (row.before.is_some(), row.after.is_some(), row)),
            |row| TransitionFacts {
                from: hex(row.from.to_bytes()),
                to: hex(row.to.to_bytes()),
                before: row.before.map(TransitionMark::from),
                after: row.after.map(TransitionMark::from),
            },
        );
        let unchanged = notes.is_empty()
            && events.is_empty()
            && transitions.is_empty()
            && !diff.score_changed
            && !diff.timeline_changed
            && !diff.media_changed
            && !diff.song_metadata_changed;
        bounded(ProjectResult::VersionComparison(VersionComparison {
            session,
            revision,
            head: hex(head.to_bytes()),
            before: hex(before.id.to_bytes()),
            after: hex(after.id.to_bytes()),
            unchanged,
            notes,
            events,
            transitions,
            score_changed: diff.score_changed,
            timeline_changed: diff.timeline_changed,
            media_changed: diff.media_changed,
            song_metadata_changed: diff.song_metadata_changed,
        }))
    }
}

#[derive(Debug, Serialize)]
struct Changes<T> {
    added: usize,
    removed: usize,
    changed: usize,
    omitted: usize,
    sample: Vec<T>,
}

impl<T> Changes<T> {
    fn from_rows<R>(
        rows: impl IntoIterator<Item = (bool, bool, R)>,
        project: impl Fn(R) -> T,
    ) -> Self {
        let mut result = Self {
            added: 0,
            removed: 0,
            changed: 0,
            omitted: 0,
            sample: Vec::new(),
        };
        for (before, after, row) in rows {
            match (before, after) {
                (false, true) => result.added += 1,
                (true, false) => result.removed += 1,
                (true, true) => result.changed += 1,
                (false, false) => unreachable!("a changed fact is present on at least one side"),
            }
            if result.sample.len() < SAMPLE_SIZE {
                result.sample.push(project(row));
            } else {
                result.omitted += 1;
            }
        }
        result
    }

    fn is_empty(&self) -> bool {
        self.added == 0 && self.removed == 0 && self.changed == 0
    }
}

#[derive(Debug, Serialize)]
struct Change<T> {
    id: String,
    before: Option<T>,
    after: Option<T>,
}

#[derive(Debug, Serialize)]
struct TransitionFacts {
    from: String,
    to: String,
    before: Option<TransitionMark>,
    after: Option<TransitionMark>,
}

struct BarNumbers(HashMap<MeasureId, usize>);

impl BarNumbers {
    fn new(project: &Project) -> Self {
        Self(
            project
                .timeline()
                .measures()
                .iter()
                .enumerate()
                .map(|(index, measure)| (measure.id(), index + 1))
                .collect(),
        )
    }
}

#[derive(Debug, Serialize)]
struct Location {
    staff: String,
    measure: String,
    bar: usize,
    voice: u8,
    onset: String,
    value: Value,
}

impl Location {
    fn new(
        voice: VoiceSlot,
        position: MeasurePosition,
        value: WrittenValue,
        bars: &BarNumbers,
    ) -> Self {
        Self {
            staff: hex(voice.staff().to_bytes()),
            measure: hex(position.measure().to_bytes()),
            bar: bars.0[&position.measure()],
            voice: voice.voice().get(),
            onset: position.offset().to_string(),
            value: Value::from(value),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NoteFacts {
    #[serde(flatten)]
    location: Location,
    part: String,
    event: String,
    written: Option<Pitch>,
    written_override: Option<Pitch>,
    stop: Option<Stop>,
    midi: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bend: Option<Bend>,
    #[serde(skip_serializing_if = "Option::is_none")]
    articulation: Option<Articulation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    harmonic: Option<Harmonic>,
}

impl NoteFacts {
    fn new(
        note: &NoteDescription,
        written_override: Option<SpelledPitch>,
        bars: &BarNumbers,
    ) -> Self {
        Self {
            location: Location::new(note.voice, note.position, note.written_value, bars),
            part: hex(note.part.to_bytes()),
            event: hex(note.event.to_bytes()),
            written: note.written().map(Pitch::from),
            written_override: written_override.map(Pitch::from),
            stop: note.fingering().map(|fingering| Stop {
                string: fingering.string().get(),
                fret: fingering.fret().get(),
            }),
            midi: note.midi(),
            bend: note.bend().map(Bend::from),
            articulation: note
                .articulation()
                .filter(|kind| kind.requires_playable_stop())
                .map(Articulation::from),
            harmonic: note.harmonic().map(Harmonic::from),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EventFacts {
    #[serde(flatten)]
    location: Location,
    note_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    tremolo_bar_vibrato: Option<Vibrato>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pick_stroke: Option<PickDirection>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_beat_text"
    )]
    beat_text: Option<BeatText>,
}

impl EventFacts {
    fn new(event: &WrittenEvent, bars: &BarNumbers) -> Self {
        Self {
            location: Location::new(event.voice, event.at, event.value, bars),
            note_count: event.notes.len(),
            tremolo_bar_vibrato: event.tremolo_bar_vibrato.map(Vibrato::from),
            pick_stroke: event.pick_stroke.map(Into::into),
            beat_text: event.beat_text.clone(),
        }
    }
}

pub(super) fn hex(bytes: impl AsRef<[u8]>) -> String {
    let bytes = bytes.as_ref();
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(encoded, "{byte:02x}").expect("writing to a String");
    }
    encoded
}

pub(super) fn version_id(text: Option<&str>) -> Result<VersionId, CallError> {
    fn digit(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        }
    }

    let text = text
        .filter(|text| text.len() == 48)
        .ok_or_else(bad_version)?;
    let (pairs, _) = text.as_bytes().as_chunks::<2>();
    let mut bytes = [0; 24];
    for (out, &[high, low]) in bytes.iter_mut().zip(pairs) {
        let high = digit(high).ok_or_else(bad_version)?;
        let low = digit(low).ok_or_else(bad_version)?;
        *out = high << 4 | low;
    }
    VersionId::from_bytes(bytes).map_err(|_| bad_version())
}

fn bounded(result: ProjectResult) -> Result<ProjectResult, CallError> {
    let bytes = serde_json::to_vec(&Answer::Ok(&result)).map_err(|_| failed())?;
    if bytes.len() > MAX_REPLY_BYTES {
        return Err(too_large(
            "The comparison detail exceeds the 64 KiB local reply limit.",
        ));
    }
    Ok(result)
}

pub(super) fn read_error(error: Error) -> CallError {
    match error {
        Error::Scope | Error::UnknownVersion => CallError::new(
            "unknownSavedVersion",
            "The requested Save is unavailable in this project.",
        ),
        Error::StaleRequest => CallError::new(
            "staleSavedHead",
            "The latest Save changed. Refresh the list of Saves.",
        ),
        Error::Unsupported("saved review media") => CallError::new(
            "savedHistoryMediaUnsupported",
            "Saved score review is available for projects without original media or audio tracks.",
        ),
        Error::Limit("saved comparison payload bytes") => {
            too_large("These Saves exceed the 2 MiB combined stored snapshot limit for comparison.")
        }
        Error::NeedsRecovery => recovery_pending(),
        Error::Fenced | Error::Closed | Error::NoDocument | Error::Drift => unavailable(),
        _ => failed(),
    }
}

pub(super) fn bad_revision() -> CallError {
    CallError::new("badRevision", "The requested working revision is invalid.")
}

fn bad_version() -> CallError {
    CallError::new(
        "badSavedVersion",
        "The Save selection or continuation is invalid.",
    )
}

fn unavailable() -> CallError {
    CallError::new(
        "savedHistoryUnavailable",
        "Saved history requires an available managed project.",
    )
}

fn recovery_pending() -> CallError {
    CallError::new(
        "savedHistoryRecoveryPending",
        "Finish the project's pending recovery decision.",
    )
}

fn failed() -> CallError {
    CallError::new("savedHistoryReadFailed", "Saved history could not be read.")
}

fn too_large(message: &'static str) -> CallError {
    CallError::new("savedComparisonTooLarge", message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_comparison_reply_has_its_own_exact_byte_limit() {
        let response = |session: String| {
            ProjectResult::VersionComparison(VersionComparison {
                session,
                revision: "4".into(),
                head: "6".repeat(48),
                before: "6".repeat(48),
                after: "6".repeat(48),
                unchanged: true,
                notes: Changes::from_rows([], std::convert::identity),
                events: Changes::from_rows([], std::convert::identity),
                transitions: Changes::from_rows([], std::convert::identity),
                score_changed: false,
                timeline_changed: false,
                media_changed: false,
                song_metadata_changed: false,
            })
        };
        // Isolate response admission without requiring unbounded live session names.
        let overhead = serde_json::to_vec(&Answer::Ok(&response(String::new())))
            .unwrap()
            .len();
        let boundary = 65_536 - overhead;
        assert!(bounded(response("s".repeat(boundary))).is_ok());
        let error = bounded(response("s".repeat(boundary + 1))).unwrap_err();
        assert_eq!(error.reason, "savedComparisonTooLarge");
        assert!(error.message.contains("64 KiB local reply limit"));
    }
}
