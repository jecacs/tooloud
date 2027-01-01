//! Versioned interchange between the bounded import worker and desktop session.

use librecompose_project_core::{EventId, NoteId, Project};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub mod archive;
mod build;
pub mod gp;
#[cfg(all(test, target_os = "linux"))]
pub(crate) use gp::vibrato_checks::fixture as marked_gp_fixture;
pub mod xml;

pub const SOURCE_LIMIT: usize = 4 * 1024 * 1024;
pub const EXPANSION_LIMIT: usize = 32 * 1024 * 1024;
pub const CANDIDATE_LIMIT: usize = 16 * 1024 * 1024;
pub const DETAIL_LIMIT: usize = 100;
const DEPTH_LIMIT: usize = 64;
const ELEMENT_LIMIT: usize = 250_000;
const NOTE_LIMIT: usize = 65_536;
const SCHEMA: u8 = 5;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceFormat {
    MusicXml,
    Mxl,
    Gp5,
    Gp6,
    Gp7,
    Gp8,
    GpFamily,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub format: SourceFormat,
    pub display_name: String,
    pub version: Option<String>,
    pub content_id: String,
}

impl Source {
    /// Constructs the identity from the entire original container or document.
    pub fn new(format: SourceFormat, name: &str, bytes: &[u8]) -> Self {
        let basename = name.rsplit(['/', '\\']).next().unwrap_or_default();
        let display_name = basename
            .chars()
            .filter(|ch| !ch.is_control())
            .take(128)
            .collect();
        Self {
            format,
            display_name,
            version: None,
            content_id: format!("sha256:{:x}", Sha256::digest(bytes)),
        }
    }

    fn modern_gp_version(&self) -> Option<&str> {
        self.version.as_deref().filter(|version| {
            modern_gp_major(self.format).is_some_and(|major| gpif_major(version) == Some(major))
        })
    }
}

fn modern_gp_major(format: SourceFormat) -> Option<&'static str> {
    match format {
        SourceFormat::Gp7 => Some("7"),
        SourceFormat::Gp8 => Some("8"),
        _ => None,
    }
}

fn gpif_major(value: &str) -> Option<&str> {
    (value.len() <= 24
        && value.split('.').all(|segment| {
            !segment.is_empty() && segment.bytes().all(|byte| byte.is_ascii_digit())
        }))
    .then(|| value.split('.').next().unwrap_or_default())
}

/// One-based source ordinals. Zero means the source location has no such scope.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct Location {
    pub part: u16,
    pub staff: u8,
    pub voice: u8,
    pub measure: u16,
    pub element: u32,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Fatal,
    Loss,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    pub location: Option<Location>,
    /// Marks the first loss that revoked editing eligibility.
    #[serde(
        rename = "reviewOnlyCause",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub review_only_cause: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub source: Source,
    pub editable: bool,
    pub fatal: u32,
    pub losses: u32,
    pub omitted: u32,
    pub capabilities: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Report {
    fn has_worker_preview(&self, notice: &str) -> bool {
        self.capabilities.iter().any(|name| name == notice)
            || self.diagnostics.iter().any(|item| item.code == notice)
    }

    fn consistent(&self) -> bool {
        let detailed_fatal = self
            .diagnostics
            .iter()
            .filter(|item| item.severity == Severity::Fatal)
            .count() as u32;
        let detailed_losses = self.diagnostics.len() as u32 - detailed_fatal;
        let totals = self.fatal.checked_add(self.losses);
        let has_review_only_cause = self
            .diagnostics
            .first()
            .is_some_and(|item| item.review_only_cause);
        self.diagnostics.len() <= DETAIL_LIMIT
            && detailed_fatal <= self.fatal
            && (self.fatal == 0 || detailed_fatal > 0)
            && (!self.editable || self.fatal == 0)
            && (self.editable || self.fatal > 0 || has_review_only_cause)
            && detailed_losses <= self.losses
            && totals == self.omitted.checked_add(self.diagnostics.len() as u32)
            && totals.is_some_and(|count| count <= ELEMENT_LIMIT as u32 * 4)
            && (self.omitted == 0 || self.diagnostics.len() == DETAIL_LIMIT)
            && self.diagnostics.iter().enumerate().all(|(index, item)| {
                item.code.len() <= 256
                    && item.message.len() <= 1280
                    && (!item.review_only_cause
                        || (index == 0 && !self.editable && item.severity == Severity::Loss))
            })
            && self.capabilities.len() <= 32
            && self.capabilities.iter().all(|item| item.len() <= 64)
    }

    fn add(
        &mut self,
        severity: Severity,
        code: &str,
        message: impl Into<String>,
        location: Option<Location>,
        review_only_cause: bool,
    ) {
        match severity {
            Severity::Fatal => self.fatal += 1,
            Severity::Loss => self.losses += 1,
        }
        if self.diagnostics.len() == DETAIL_LIMIT {
            self.omitted += 1;
            let first_fatal = severity == Severity::Fatal && self.fatal == 1;
            if !review_only_cause && !first_fatal {
                return;
            }
            // A retained review-only cause is at the front. Either first
            // cause can displace an ordinary loss from the end.
            self.diagnostics.pop();
        }
        let diagnostic = Diagnostic {
            severity,
            code: code.chars().take(64).collect(),
            message: message.into().chars().take(320).collect(),
            location,
            review_only_cause,
        };
        if review_only_cause {
            self.diagnostics.insert(0, diagnostic);
        } else {
            self.diagnostics.push(diagnostic);
        }
    }
}

#[derive(Debug)]
pub struct Issue {
    pub code: &'static str,
    pub message: String,
    pub location: Option<Location>,
}

impl Issue {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            location: None,
        }
    }

    fn at(mut self, location: Location) -> Self {
        self.location = Some(location);
        self
    }
}

/// Compact worker-to-session representation. Only `prepare` can produce a project.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    schema: u8,
    report: Report,
    score: Option<build::ScoreData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gp_qualification: Option<build::GpQualification>,
}

impl Candidate {
    fn new(source: Source) -> Self {
        Self {
            schema: SCHEMA,
            report: Report {
                source,
                editable: true,
                fatal: 0,
                losses: 0,
                omitted: 0,
                capabilities: Vec::new(),
                diagnostics: Vec::new(),
            },
            score: None,
            gp_qualification: None,
        }
    }

    pub fn failure(source: Source, code: &str, message: impl Into<String>) -> Self {
        let mut candidate = Self::new(source);
        candidate.fatal(code, message, None);
        candidate
    }

    pub fn loss(&mut self, code: &str, message: impl Into<String>, location: Option<Location>) {
        let review_only_cause = std::mem::replace(&mut self.report.editable, false);
        self.report
            .add(Severity::Loss, code, message, location, review_only_cause);
    }

    fn warning(&mut self, code: &str, message: impl Into<String>, location: Option<Location>) {
        self.report
            .add(Severity::Loss, code, message, location, false);
    }

    fn fatal(&mut self, code: &str, message: impl Into<String>, location: Option<Location>) {
        self.report.editable = false;
        self.report
            .add(Severity::Fatal, code, message, location, false);
    }

    fn issue(&mut self, issue: Issue) {
        self.fatal(issue.code, issue.message, issue.location);
    }

    pub fn source(&self) -> &Source {
        &self.report.source
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn matches_gp_proof_container(&self, bytes: &[u8]) -> bool {
        self.gp_qualification.as_ref().is_none_or(|qualification| {
            qualification
                .written_vibrato
                .as_ref()
                .is_none_or(|proof| proof.matches_container(bytes))
                && qualification
                    .written_transitions
                    .as_ref()
                    .is_none_or(|proof| proof.matches_container(bytes))
                && qualification
                    .written_bends
                    .as_ref()
                    .is_none_or(|proof| proof.matches_container(bytes))
                && qualification
                    .paired_voices
                    .as_ref()
                    .is_none_or(|proof| proof.matches_container(bytes))
                && qualification
                    .written_pick_stroke
                    .as_ref()
                    .is_none_or(|proof| proof.matches_container(bytes))
                && qualification
                    .written_beat_text
                    .as_ref()
                    .is_none_or(|proof| proof.matches_container(bytes))
        })
    }

    fn pick_envelope_is_consistent(&self) -> bool {
        let proof = self
            .gp_qualification
            .as_ref()
            .is_some_and(|proof| proof.written_pick_stroke.is_some());
        let claims = self
            .report
            .capabilities
            .iter()
            .filter(|name| *name == gp::pick::CAPABILITY)
            .count();
        let has_pick = self
            .score
            .as_ref()
            .is_some_and(build::ScoreData::has_pick_stroke);
        claims == usize::from(proof) && proof == has_pick && (!proof || self.report.editable)
    }

    fn beat_text_envelope(&self) -> (bool, bool) {
        let proof = self
            .gp_qualification
            .as_ref()
            .is_some_and(|proof| proof.written_beat_text.is_some());
        let claims = self
            .report
            .capabilities
            .iter()
            .filter(|name| *name == gp::annotations::CAPABILITY)
            .count();
        let text = self
            .score
            .as_ref()
            .is_some_and(build::ScoreData::has_beat_text);
        (
            proof || text || claims != 0,
            claims == usize::from(proof) && proof == text && (!proof || self.report.editable),
        )
    }

    fn bend_envelope_is_consistent(&self) -> bool {
        use gp::bends::{CAPABILITY, LOSS, NOTICE};
        let claims = self
            .report
            .capabilities
            .iter()
            .filter(|name| *name == CAPABILITY)
            .count();
        let proof = self
            .gp_qualification
            .as_ref()
            .is_some_and(|qualification| qualification.written_bends.is_some());
        let mut notes = self
            .score
            .iter()
            .flat_map(|score| &score.parts)
            .flat_map(|part| &part.staves)
            .flat_map(|staff| staff.voices.values().flatten())
            .flat_map(|event| &event.notes);
        claims == usize::from(proof)
            && !self.report.capabilities.iter().any(|name| name == NOTICE)
            && !self.report.diagnostics.iter().any(|diagnostic| {
                diagnostic.code == NOTICE || self.report.editable && diagnostic.code == LOSS
            })
            && if proof {
                self.report.editable && self.score.is_some()
            } else {
                !notes.any(|note| note.bend.is_some())
            }
    }

    fn has_combined_gp_techniques(&self) -> bool {
        use gp::{transitions, vibrato};
        let qualification = self.gp_qualification.as_ref();
        let claimed = |capability| {
            self.report
                .capabilities
                .iter()
                .any(|name| name == capability)
        };
        let transition = claimed(transitions::CAPABILITY)
            || qualification.is_some_and(|proof| proof.written_transitions.is_some())
            || self
                .score
                .as_ref()
                .is_some_and(|score| !score.gp_transitions.is_empty())
            || self.report.has_worker_preview(transitions::NOTICE);
        transition
            && (claimed(vibrato::CAPABILITY)
                || qualification.is_some_and(|proof| proof.written_vibrato.is_some())
                || self
                    .score
                    .as_ref()
                    .is_some_and(build::ScoreData::has_written_vibrato)
                || self.report.has_worker_preview(vibrato::NOTICE))
    }

    fn refuse_worker_preview(self, default: Issue) -> Self {
        let prior = self.report.diagnostics.into_iter().find(|item| {
            item.severity == Severity::Fatal
                && !matches!(
                    item.code.as_str(),
                    gp::transitions::NOTICE | gp::vibrato::NOTICE
                )
        });
        let mut refusal = Self::new(self.report.source);
        if let Some(item) = prior {
            refusal.fatal(&item.code, item.message, item.location);
        } else {
            refusal.issue(default);
        }
        refusal
    }

    pub fn prepare(mut self) -> Prepared {
        use gp::{bends, transitions, vibrato};
        let combined = self.has_combined_gp_techniques();
        let (has_beat_text, text_consistent) = self.beat_text_envelope();
        let worker_preview = if self.report.has_worker_preview(transitions::NOTICE) {
            Some(transitions::proof_issue(None))
        } else if self.report.has_worker_preview(vibrato::NOTICE) {
            Some(if combined {
                transitions::proof_issue(None)
            } else {
                vibrato::proof_issue(None)
            })
        } else {
            None
        };
        if self.schema != SCHEMA || !self.report.consistent() {
            self = Self::failure(
                self.report.source,
                "invalidCandidate",
                "The worker returned an invalid score envelope.",
            );
        } else if !text_consistent {
            let issue = gp::annotations::proof_issue(None);
            self = Self::failure(self.report.source, issue.code, issue.message);
        } else if !self.pick_envelope_is_consistent() {
            let issue = gp::pick::proof_issue(None);
            self = Self::failure(self.report.source, issue.code, issue.message);
        } else if !self.bend_envelope_is_consistent() {
            let issue = gp::bends::proof_issue(None);
            self = Self::failure(self.report.source, issue.code, issue.message);
        }
        let mut project = None;
        let mut associations = Vec::new();
        if self.report.fatal == 0 {
            match self.score.take() {
                Some(score) => match build::project(score, &mut self) {
                    Ok((validated, locations)) => {
                        project = Some(validated);
                        associations = locations;
                    }
                    Err(issue) => self.issue(issue),
                },
                None => self.fatal("missingScore", "The worker returned no score.", None),
            }
        }
        self.report.editable &= self.report.fatal == 0 && project.is_some();
        if let Some(issue) = worker_preview {
            self = self.refuse_worker_preview(issue);
            project = None;
            associations.clear();
        }
        if !self.report.editable {
            self.report.capabilities.retain(|name| {
                name != gp::pick::CAPABILITY
                    && name != gp::annotations::CAPABILITY
                    && name != bends::CAPABILITY
                    && !(combined
                        && matches!(name.as_str(), transitions::CAPABILITY | vibrato::CAPABILITY))
            });
            if combined || has_beat_text {
                project = None;
                associations.clear();
            }
        }
        Prepared {
            project,
            report: self.report,
            associations,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Association {
    pub note: NoteId,
    pub event: Option<EventId>,
    pub location: Location,
}

#[derive(Debug)]
pub struct Prepared {
    pub project: Option<Project>,
    pub report: Report,
    pub associations: Vec<Association>,
}

/// Classifies by content, including a checked MXL rootfile for ZIP input.
pub fn parse_xml_or_mxl(name: &str, bytes: &[u8]) -> Candidate {
    let compressed = bytes.starts_with(b"PK");
    let format = if compressed {
        SourceFormat::Mxl
    } else {
        SourceFormat::MusicXml
    };
    if bytes.len() > SOURCE_LIMIT {
        return Candidate::failure(
            Source::new(format, name, &[]),
            "sourceLimit",
            "Score files may contain at most 4 MiB.",
        );
    }
    let source = Source::new(format, name, bytes);
    if compressed {
        match archive::Archive::read(bytes).and_then(|archive| {
            if archive.get("Content/score.gpif").is_some()
                && archive.get("META-INF/container.xml").is_some()
            {
                return Err(Issue::new(
                    "conflictingFormats",
                    "The archive claims both MXL and Guitar Pro score formats.",
                ));
            }
            let rootfile = archive.musicxml_rootfile()?;
            Ok(parse_musicxml(source.clone(), rootfile))
        }) {
            Ok(candidate) => candidate,
            Err(issue) => {
                let mut candidate = Candidate::new(source);
                candidate.issue(issue);
                candidate
            }
        }
    } else {
        parse_musicxml(source, bytes)
    }
}

/// Reads score-partwise 4.0.
pub fn parse_musicxml(source: Source, bytes: &[u8]) -> Candidate {
    let minor_mode = match source.format {
        SourceFormat::MusicXml | SourceFormat::Mxl => xml::MinorModePolicy::DiscloseEach,
        _ => xml::MinorModePolicy::RequireReview,
    };
    parse_musicxml_tree(source, xml::read_tree(bytes), minor_mode)
}

fn parse_musicxml_tree(
    source: Source,
    tree: Result<xml::Node, Issue>,
    minor_mode: xml::MinorModePolicy,
) -> Candidate {
    let mut candidate = Candidate::new(source);
    match tree.and_then(|root| xml::score(&root, &mut candidate, minor_mode)) {
        Ok(data) => candidate.score = Some(data),
        Err(issue) => candidate.issue(issue),
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_premature_preview_cannot_leave_an_inconsistent_bounded_report() {
        let source = Source::new(SourceFormat::Gp7, "preview.gp", &[]);
        let mut candidate = Candidate::new(source);
        candidate.report.capabilities.extend([
            gp::transitions::CAPABILITY.into(),
            gp::vibrato::CAPABILITY.into(),
        ]);
        for _ in 1..DETAIL_LIMIT {
            candidate.warning("gpKeyDisplay", "Test disclosure.", None);
        }
        candidate.warning(gp::transitions::NOTICE, "Premature preview.", None);
        candidate.warning("gpSoundLabel", "Omitted disclosure.", None);
        assert_eq!(candidate.report.omitted, 1);
        assert!(candidate.report.consistent());

        let prepared = candidate.prepare();
        assert!(prepared.report.consistent());
        assert!(!prepared.report.editable);
        assert!(prepared.report.capabilities.is_empty());
        assert_eq!(prepared.report.diagnostics.len(), 1);
        assert_eq!(prepared.report.diagnostics[0].code, "missingScore");
        assert!(prepared.project.is_none());
        assert!(prepared.associations.is_empty());
    }
}
