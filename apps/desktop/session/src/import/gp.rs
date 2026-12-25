//! Bounded Guitar Pro input. The parser worker calls this adapter under its
//! resource limits, then the desktop rebuilds the same validated Rust score.

mod gp5;
mod gpx;
mod modern;
mod preflight;
mod projection;

use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use librecompose_project_core::{Alteration, SpelledPitch, Step};
use serde::Deserialize;
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

use super::{
    CANDIDATE_LIMIT, Candidate, Issue, Location, SOURCE_LIMIT, Source, SourceFormat,
    archive::Archive, build::GpQualification, parse_musicxml, xml,
};

const MAX_GPIF: usize = 16 * 1024 * 1024;
const MAX_PROJECTION: usize = 65_536;
const SCORE_PATH: &str = "Content/score.gpif";
#[derive(Default)]
struct Review {
    warnings: Vec<Issue>,
    losses: Vec<Issue>,
}

const RECOGNIZED: [&str; 4] = [
    "score.gpif",
    "BinaryStylesheet",
    "PartConfiguration",
    "LayoutConfiguration",
];

/// Parse only inside the supervised, resource-limited worker process.
pub fn parse_gp(name: &str, bytes: &[u8]) -> Candidate {
    let mut source = Source::new(
        SourceFormat::GpFamily,
        name,
        if bytes.len() <= SOURCE_LIMIT {
            bytes
        } else {
            &[]
        },
    );
    let parsed = load(&mut source, bytes);
    match parsed {
        Ok((projection, review, qualification)) => {
            let mut candidate = parse_musicxml(source, projection.xml.as_bytes());
            restore_source_locations(&mut candidate, &projection);
            candidate.gp_qualification = qualification;
            for loss in review.losses {
                candidate.loss(loss.code, loss.message, loss.location);
            }
            for warning in review.warnings {
                candidate.warning(warning.code, warning.message, warning.location);
            }
            candidate
        }
        Err(issue) => {
            let mut candidate = Candidate::new(source);
            candidate.issue(issue);
            candidate
        }
    }
}

fn restore_source_locations(candidate: &mut Candidate, projection: &projection::Projection) {
    for diagnostic in &mut candidate.report.diagnostics {
        if let Some(location) = &mut diagnostic.location {
            location.element = projection.source_beat(*location);
        }
    }
    let Some(score) = &mut candidate.score else {
        return;
    };
    for part in &mut score.parts {
        for staff in &mut part.staves {
            for event in staff.voices.values_mut().flatten() {
                for note in &mut event.notes {
                    note.location.element = projection.source_beat(note.location);
                    if note.location.element == 0 {
                        candidate.fatal(
                            "gpLocation",
                            "A GP note lost its source beat during validation.",
                            None,
                        );
                        return;
                    }
                }
            }
        }
    }
    candidate.report.capabilities = [
        "writtenPitch",
        "exactRhythm",
        "tuningAndFret",
        "singleGuitarStaffVoice",
        "writtenTempo",
        "ordinaryRepeats",
        "reviewBeforeReplace",
    ]
    .map(str::to_owned)
    .into();
    if candidate.report.source.format != SourceFormat::Gp5 {
        candidate.report.capabilities.push("writtenDynamics".into());
    }
}

fn load(
    source: &mut Source,
    bytes: &[u8],
) -> Result<(projection::Projection, Review, Option<GpQualification>), Issue> {
    if bytes.len() > SOURCE_LIMIT {
        return Err(problem(
            "sourceLimit",
            "Score files may contain at most 4 MiB.",
        ));
    }
    if let Some(version) = binary_version(bytes) {
        source.format = SourceFormat::Gp5;
        source.version = Some(version.to_owned());
        let mut score = alpha_tab("gp5", bytes)?;
        let profile = gp5::review(bytes, &score)?;
        let qualification = if profile.qualified && profile.review.losses.is_empty() {
            projection::normalize_gp5_tempo(&mut score, profile.opening_quarter_bpm)?;
            Some(GpQualification {
                format: SourceFormat::Gp5,
                opening_quarter_bpm: profile.opening_quarter_bpm,
                dynamics: None,
                final_trailing_gap: profile.allow_trailing_gap,
            })
        } else {
            None
        };
        return Ok((
            projection::score_xml(&score, None)?,
            profile.review,
            qualification,
        ));
    }
    if bytes.starts_with(b"BCFS") || bytes.starts_with(b"BCFZ") {
        source.format = SourceFormat::Gp6;
        let (gpif, container, review) = gpx::unpack(bytes)?;
        return load_gpif(source, &gpif, review, &container);
    }
    if !bytes.starts_with(b"PK\x03\x04") {
        return Err(problem(
            "gpFormat",
            "Expected a Guitar Pro 5.00/5.10 header, a GP6 filesystem, or a GP-family ZIP.",
        ));
    }
    let archive = Archive::read_gp(bytes)?;
    if archive.get("META-INF/container.xml").is_some() {
        return Err(problem(
            "gpPayloadConflict",
            "The archive also declares a MusicXML container.",
        ));
    }
    if archive.get("VERSION") != Some(b"7.0") {
        return Err(problem(
            "gpContainer",
            "A GP-family ZIP needs its VERSION member with container version 7.0.",
        ));
    }
    for (name, _) in archive.entries() {
        let basename = name.rsplit('/').next().unwrap_or_default();
        if RECOGNIZED
            .iter()
            .any(|entry| basename.eq_ignore_ascii_case(entry))
            && !RECOGNIZED
                .iter()
                .any(|entry| name.strip_prefix("Content/") == Some(*entry))
        {
            return Err(problem(
                "gpPayloadConflict",
                "The archive contains a conflicting GP payload or configuration member.",
            ));
        }
    }
    let gpif = archive
        .get(SCORE_PATH)
        .ok_or_else(|| problem("gpPayload", "The GP-family ZIP needs Content/score.gpif."))?;
    let mut review = Review::default();
    let raw = checked_gpif(source, gpif)?;
    let identified = modern::identified(source.format);
    let mut auxiliary = false;
    for (name, content) in archive.entries() {
        if matches!(name, SCORE_PATH | "VERSION") {
            continue;
        }
        if identified && modern::auxiliary(name, content) {
            auxiliary = true;
        } else {
            review.losses.push(problem("gpProfile", "The archive carries auxiliary layout, style or asset files outside the editable GP profile."));
            break;
        }
    }
    if auxiliary {
        modern::omit(
            &mut review,
            "gpArchiveLayout",
            "The editor leaves the source layout, style and inactive view preferences behind.",
            Location::default(),
        );
    }
    let inspected = preflight::check(&raw, source.format)?;
    let canonical = canonical_zip(gpif)?;
    drop(raw);
    drop(archive);
    finish_gpif(source, inspected, review, "gpif", &canonical)
}

fn load_gpif(
    source: &mut Source,
    gpif: &[u8],
    review: Review,
    canonical: &[u8],
) -> Result<(projection::Projection, Review, Option<GpQualification>), Issue> {
    let raw = checked_gpif(source, gpif)?;
    let inspected = preflight::check(&raw, source.format)?;
    drop(raw);
    finish_gpif(source, inspected, review, "gpx", canonical)
}

fn checked_gpif(source: &mut Source, gpif: &[u8]) -> Result<xml::Node, Issue> {
    if gpif.len() > MAX_GPIF {
        return Err(problem(
            "gpifLimit",
            "The canonical GPIF payload may contain at most 16 MiB.",
        ));
    }
    let raw = xml::read_tree(gpif)?;
    if raw.has_default_namespace() {
        return Err(problem(
            "unsupportedXmlNamespace",
            "The GPIF payload must use unqualified element names without a default namespace.",
        ));
    }
    preflight::version(&raw, source)?;
    Ok(raw)
}

fn finish_gpif(
    source: &Source,
    inspected: preflight::Gpif,
    mut review: Review,
    mode: &'static str,
    canonical: &[u8],
) -> Result<(projection::Projection, Review, Option<GpQualification>), Issue> {
    let score = alpha_tab(mode, canonical)?;
    let rendered = projection::score_xml(&score, Some(&inspected))?;
    let qualification = if review.losses.is_empty() && inspected.review.losses.is_empty() {
        inspected.qualification(source.format)
    } else {
        None
    };
    review.losses.extend(inspected.review.losses);
    review.warnings.extend(inspected.review.warnings);
    Ok((rendered, review, qualification))
}

fn binary_version(bytes: &[u8]) -> Option<&'static str> {
    const PREFIX: &[u8] = b"FICHIER GUITAR PRO v";
    let count = PREFIX.len() + 4;
    let header = bytes.get(..31)?;
    if usize::from(header[0]) != count || header.get(1..=PREFIX.len())? != PREFIX {
        return None;
    }
    match header.get(1 + PREFIX.len()..=count)? {
        b"5.00" => Some("5.00"),
        b"5.10" => Some("5.10"),
        _ => None,
    }
}

fn canonical_zip(gpif: &[u8]) -> Result<Vec<u8>, Issue> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let unavailable = |_| {
        problem(
            "gpPayload",
            "The checked GPIF could not be prepared for its reader.",
        )
    };
    zip.start_file(
        SCORE_PATH,
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
    )
    .map_err(unavailable)?;
    zip.write_all(gpif).map_err(|_| {
        problem(
            "gpPayload",
            "Could not prepare the checked GPIF for its reader.",
        )
    })?;
    Ok(zip.finish().map_err(unavailable)?.into_inner())
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum ReaderReply {
    Projected { score: projection::Score },
    Tied { tied: Location },
    Rejected { error: String },
}

fn alpha_tab(mode: &'static str, bytes: &[u8]) -> Result<projection::Score, Issue> {
    let adapter = Path::new(env!("CARGO_MANIFEST_DIR")).join("../import/read-gp.mjs");
    let mut child = Command::new("/usr/bin/node")
        .args(["--jitless", "--max-old-space-size=128"])
        .arg(adapter)
        .arg(mode)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| {
            problem(
                "gpUnavailable",
                "The pinned GP reader requires the local desktop adapter and /usr/bin/node.",
            )
        })?;
    let response = (|| {
        let mut input = child
            .stdin
            .take()
            .ok_or_else(|| problem("gpUnavailable", "No GP reader input pipe."))?;
        input.write_all(bytes).map_err(|_| {
            problem(
                "gpWorker",
                "The GP reader exited before reading this score.",
            )
        })?;
        drop(input);
        let mut response = Vec::new();
        child
            .stdout
            .take()
            .ok_or_else(|| problem("gpUnavailable", "No GP reader output pipe."))?
            .take(CANDIDATE_LIMIT as u64 + 1)
            .read_to_end(&mut response)
            .map_err(|_| problem("gpWorker", "The GP reader response could not be read."))?;
        if response.len() > CANDIDATE_LIMIT {
            return Err(problem(
                "gpEnvelopeLimit",
                "The GP reader response exceeded 16 MiB.",
            ));
        }
        Ok(response)
    })();
    if response.is_err() {
        let _ = child.kill();
    }
    let status = child
        .wait()
        .map_err(|_| problem("gpWorker", "Could not reap the GP reader."))?;
    let response = response?;
    if !status.success() {
        return Err(problem(
            "gpWorker",
            "The pinned GP worker is unavailable or reached its process limits.",
        ));
    }
    match serde_json::from_slice::<ReaderReply>(&response) {
        Ok(ReaderReply::Projected { score }) => Ok(score),
        Ok(ReaderReply::Tied { tied }) if mode == "gp5" => Err(problem(
            "gpTie", "This GP5 score contains a tie. The limited guitar importer cannot preserve its attack.",
        ).at(tied)),
        Ok(ReaderReply::Rejected { error }) if error.chars().count() <= 180 => {
            Err(problem("gpReaderRefused", error))
        }
        _ => Err(problem(
            "gpEnvelope",
            "The GP reader returned an invalid response.",
        )),
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Pitch {
    step: char,
    alter: i8,
    octave: i8,
}

impl Pitch {
    fn midi(self) -> Result<u8, Issue> {
        let step = match self.step {
            'C' => Step::C,
            'D' => Step::D,
            'E' => Step::E,
            'F' => Step::F,
            'G' => Step::G,
            'A' => Step::A,
            _ => Step::B,
        };
        let alteration = match self.alter {
            -2 => Alteration::DoubleFlat,
            -1 => Alteration::Flat,
            0 => Alteration::Natural,
            1 => Alteration::Sharp,
            2 => Alteration::DoubleSharp,
            _ => {
                return Err(problem(
                    "gpPitch",
                    "The GP pitch uses an unsupported accidental.",
                ));
            }
        };
        SpelledPitch::new(step, alteration, self.octave)
            .map(SpelledPitch::midi)
            .map_err(|error| problem("gpPitch", error.to_string()))
    }
}

fn problem(code: &'static str, message: impl Into<String>) -> Issue {
    Issue::new(code, message)
}
