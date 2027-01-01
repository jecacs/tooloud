//! Bounded Guitar Pro input. The parser worker calls this adapter under its
//! resource limits, then the desktop rebuilds the same validated Rust score.

pub(super) mod annotations;
pub(super) mod bends;
pub(super) mod dynamics;
mod gp5;
mod gpx;
mod modern;
pub(super) mod pair;
pub(super) mod pick;
mod preflight;
mod projection;
pub(super) mod ties;
mod transition_source;
pub(super) mod transitions;
pub(super) mod vibrato;

use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};

use librecompose_project_core::{Alteration, SpelledPitch, Step};
use serde::{Deserialize, Serialize};
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

#[cfg(test)]
use super::parse_musicxml;
use super::{
    CANDIDATE_LIMIT, Candidate, Issue, Location, SOURCE_LIMIT, Source, SourceFormat,
    archive::Archive,
    build::{
        GP_TIE_OCCURRENCES, GP_TRACK_LIMIT, GpBlankSuffix, GpMark, GpMarks, GpQualification,
        GpWrittenOccurrence,
    },
    parse_musicxml_tree, xml,
};

const MAX_GPIF: usize = 16 * 1024 * 1024;
pub(super) const MAX_PROJECTION: usize = 65_536;
const SCORE_PATH: &str = "Content/score.gpif";
const BASE_CAPABILITIES: [&str; 6] = [
    "writtenPitch",
    "exactRhythm",
    "tuningAndFret",
    "writtenTempo",
    "ordinaryRepeats",
    "reviewBeforeReplace",
];

fn single_guitar_capabilities() -> impl Iterator<Item = &'static str> {
    BASE_CAPABILITIES[..3]
        .iter()
        .copied()
        .chain(["singleGuitarStaffVoice"])
        .chain(BASE_CAPABILITIES[3..].iter().copied())
        .chain(["writtenDynamics"])
}

#[derive(Default)]
struct Review {
    warnings: Vec<Issue>,
    losses: Vec<Issue>,
}

type ReadScore = (
    projection::Projection,
    Option<GpQualification>,
    Option<annotations::CheckedText>,
    xml::MinorModePolicy,
);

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
    let mut review = Review::default();
    let mut candidate = match load(&mut source, bytes, &mut review) {
        Ok((mut projection, mut qualification, checked_text, minor_mode)) => {
            let tree = xml::read_tree(projection.xml.as_bytes()).map_err(|issue| {
                if issue.code == "xmlStructureLimit" {
                    problem(
                        "gpProjectionLimit",
                        "The GP score is too large for the internal score representation.",
                    )
                } else {
                    issue
                }
            });
            let mut candidate = parse_musicxml_tree(source, tree, minor_mode);
            let paired = qualification
                .as_ref()
                .is_some_and(|proof| proof.paired_voices.is_some());
            restore_source_locations(&mut candidate, &mut projection, paired);
            if paired && candidate.report.editable {
                candidate.report.capabilities.push(pair::CAPABILITY.into());
            }
            if qualification
                .as_ref()
                .is_some_and(|proof| proof.changing_dynamics.is_some())
            {
                candidate
                    .report
                    .capabilities
                    .push(dynamics::CAPABILITY.into());
            }
            if qualification
                .as_ref()
                .is_some_and(|proof| proof.blank_suffix.is_some())
            {
                candidate.report.capabilities.push("gpBlankSuffix".into());
            }
            if qualification
                .as_ref()
                .is_some_and(|proof| proof.ties.is_some())
            {
                candidate
                    .report
                    .capabilities
                    .push(GP_TIE_OCCURRENCES.into());
            }
            let combined = qualification.as_ref().and_then(|proof| {
                proof
                    .written_transitions
                    .as_ref()
                    .zip(proof.written_vibrato.as_ref())
            });
            if let Some((transitions, vibrato)) = combined {
                if !restore_combined_techniques(&mut candidate, &mut review, transitions, vibrato) {
                    qualification = None;
                }
            } else {
                if let Some(proof) = qualification
                    .as_ref()
                    .and_then(|proof| proof.written_vibrato.as_ref())
                    && let Some(score) = &mut candidate.score
                {
                    match proof.restore(score) {
                        Ok(()) => candidate
                            .report
                            .capabilities
                            .push(vibrato::CAPABILITY.into()),
                        Err(issue) => candidate.issue(issue),
                    }
                }
                if let Some(proof) = qualification
                    .as_ref()
                    .and_then(|proof| proof.written_transitions.as_ref())
                    && let Some(score) = &mut candidate.score
                {
                    score.gp_transitions = proof.links().to_vec();
                    candidate
                        .report
                        .capabilities
                        .push(transitions::CAPABILITY.into());
                }
            }
            if let Some(qualification) = &mut qualification
                && let Some(proof) = &qualification.written_bends
            {
                let mut restored = false;
                if candidate.report.editable
                    && let Some(score) = &mut candidate.score
                {
                    match proof.restore(score) {
                        Ok(()) => {
                            restored = true;
                            candidate.report.capabilities.push(bends::CAPABILITY.into());
                            review.losses.retain(|issue| issue.code != bends::LOSS);
                        }
                        Err(issue) => candidate.issue(issue),
                    }
                }
                if !restored {
                    qualification.written_bends = None;
                }
            }
            if let Some(proof) = qualification
                .as_ref()
                .and_then(|proof| proof.written_pick_stroke.as_ref())
            {
                // Only expose the provisional score after all its occurrences match.
                let mut score = candidate.score.take().filter(|_| candidate.report.editable);
                match score
                    .as_mut()
                    .ok_or_else(|| pick::proof_issue(None))
                    .and_then(|score| proof.restore(score))
                {
                    Ok(()) => {
                        candidate.score = score;
                        candidate.report.capabilities.push(pick::CAPABILITY.into());
                    }
                    Err(issue) => {
                        candidate.issue(issue);
                        qualification = None;
                    }
                }
            }
            if let Some(checked) = checked_text {
                let mut score = candidate.score.take().filter(|_| candidate.report.editable);
                match score
                    .as_mut()
                    .ok_or_else(|| annotations::proof_issue(None))
                    .and_then(|score| checked.bind(score))
                {
                    Ok(proof) => {
                        candidate.score = score;
                        candidate
                            .report
                            .capabilities
                            .push(annotations::CAPABILITY.into());
                        if let Some(qualification) = &mut qualification {
                            qualification.written_beat_text = Some(proof);
                        }
                    }
                    Err(issue) => {
                        candidate.issue(issue);
                        qualification = None;
                    }
                }
            }
            candidate.gp_qualification = qualification;
            candidate
        }
        Err(issue) => {
            let mut candidate = Candidate::new(source);
            candidate.issue(issue);
            candidate
        }
    };
    for loss in review.losses {
        candidate.loss(loss.code, loss.message, loss.location);
    }
    for warning in review.warnings {
        candidate.warning(warning.code, warning.message, warning.location);
    }
    candidate
}

fn restore_combined_techniques(
    candidate: &mut Candidate,
    review: &mut Review,
    transitions: &transitions::Proof,
    vibrato: &vibrato::Proof,
) -> bool {
    // Keep ownership local until both techniques are restored. An error can
    // leave the provisional score partially marked, so discard that score.
    let Some(mut score) = candidate.score.take().filter(|_| candidate.report.editable) else {
        return false;
    };
    if let Err(issue) = transitions.restore_combined(vibrato, &mut score) {
        candidate.issue(issue);
        return false;
    }
    candidate.score = Some(score);
    candidate.report.capabilities.extend([
        vibrato::CAPABILITY.to_owned(),
        transitions::CAPABILITY.to_owned(),
    ]);
    review
        .losses
        .retain(|issue| !transition_source::is_technique(issue.code) && issue.code != "gpVibrato");
    true
}

fn restore_source_locations(
    candidate: &mut Candidate,
    projection: &mut projection::Projection,
    paired: bool,
) {
    for diagnostic in &mut candidate.report.diagnostics {
        if let Some(location) = &mut diagnostic.location {
            if let Some(child) = projection.source_child(*location) {
                if let Some(source) = child.pair_location() {
                    *location = source;
                } else {
                    location.element = child.source_beat;
                }
            } else {
                location.element = 0;
            }
        }
    }
    let Some(score) = &mut candidate.score else {
        return;
    };
    for part in &mut score.parts {
        for staff in &mut part.staves {
            for event in staff.voices.values_mut().flatten() {
                for note in &mut event.notes {
                    // The generated XML child identifies a tone before chord
                    // members receive the same source beat ordinal.
                    let location = note.location;
                    let child = projection.source_child(location);
                    let Some(child) = child.filter(|child| child.source_beat != 0) else {
                        candidate.fatal(
                            "gpLocation",
                            "A GP note lost its source beat during validation.",
                            Some(location),
                        );
                        return;
                    };
                    note.location.element = child.source_beat;
                    if paired {
                        let Some(projection::PairChild::Note { source, consumed }) =
                            &mut child.pair
                        else {
                            let at = child.pair_location().unwrap_or(note.location);
                            candidate.issue(pair::proof_issue(Some(at)));
                            return;
                        };
                        if *consumed || note.location != *source {
                            candidate.issue(pair::proof_issue(Some(*source)));
                            return;
                        }
                        *consumed = true;
                    }
                    if let Some(tone) = child.tie.take() {
                        if event.grace.is_some()
                            || note.tie_start
                            || note.tie_stop
                            || note.sound.is_some()
                            || child.mark.is_some()
                            || note.location != tone.location()
                            || !tone.matches_note(
                                note.stop,
                                note.written.and_then(crate::Pitch::spelled),
                            )
                        {
                            candidate.issue(ties::proof_error(Some(tone.location())));
                            return;
                        }
                        note.tie_start = tone.role().origin;
                        note.tie_stop = tone.role().destination;
                    }
                    if let Some((kind, stop, written_midi)) = child.mark.take() {
                        if event.grace.is_some()
                            || note.tie_start
                            || note.tie_stop
                            || note.stop != Some(stop)
                            || note
                                .written
                                .and_then(crate::Pitch::spelled)
                                .map(SpelledPitch::midi)
                                != Some(written_midi)
                            || note.sound.is_some()
                        {
                            let location = note.location;
                            candidate.fatal(
                                "gpMarkProof",
                                "A marked GP tone lost its ordinary fretted position during validation.",
                                Some(location),
                            );
                            return;
                        }
                        note.mark = Some(kind);
                    }
                }
            }
        }
    }
    if let Some(location) = projection.unmatched_pair_note() {
        candidate.issue(pair::proof_issue(Some(location)));
        return;
    }
    if let Some(location) = projection.unmatched_tie() {
        candidate.issue(ties::proof_error(Some(location)));
        return;
    }
    if projection.has_unmatched_marks() {
        candidate.fatal(
            "gpMarkProof",
            "A marked GP tone was lost during validation.",
            None,
        );
        return;
    }
    candidate.report.capabilities = BASE_CAPABILITIES.map(str::to_owned).into();
    if !paired {
        let shape = if score.parts.len() == 1 {
            "singleGuitarStaffVoice"
        } else {
            "orderedGuitarParts"
        };
        candidate.report.capabilities.insert(3, shape.to_owned());
    }
    if candidate.report.source.format != SourceFormat::Gp5 {
        candidate.report.capabilities.push("writtenDynamics".into());
    }
}

fn load(source: &mut Source, bytes: &[u8], review: &mut Review) -> Result<ReadScore, Issue> {
    if bytes.len() > SOURCE_LIMIT {
        return Err(problem(
            "sourceLimit",
            "Score files may contain at most 4 MiB.",
        ));
    }
    if let Some(version) = binary_version(bytes) {
        source.format = SourceFormat::Gp5;
        source.version = Some(version.to_owned());
        let [mut score] = alpha_tab("gp5", bytes, None)?
            .try_into()
            .map_err(|_| problem("gpEnvelope", "Expected one GP5 guitar projection."))?;
        let profile = gp5::review(bytes, &score)?;
        *review = profile.review;
        let qualification = if profile.qualified && review.losses.is_empty() {
            projection::normalize_gp5_tempo(&mut score, profile.opening_quarter_bpm)?;
            Some(GpQualification {
                format: SourceFormat::Gp5,
                opening_quarter_bpm: profile.opening_quarter_bpm,
                dynamics: None,
                final_trailing_gap: profile.allow_trailing_gap,
                additional_dynamics: Vec::new(),
                marks: None,
                ties: None,
                blank_suffix: None,
                electric_setup: None,
                paired_voices: None,
                changing_dynamics: None,
                written_vibrato: None,
                written_transitions: None,
                written_bends: None,
                written_pick_stroke: None,
                written_beat_text: None,
            })
        } else {
            None
        };
        let minor_mode = if qualification.is_some() {
            xml::MinorModePolicy::DiscloseFirst
        } else {
            xml::MinorModePolicy::RequireReview
        };
        return Ok((
            projection::score_xml(&[score], None, projection::MarkProjection::Legacy, None)?,
            qualification,
            None,
            minor_mode,
        ));
    }
    let container = vibrato::Container::identify(bytes);
    if let Some(container @ (vibrato::Container::Bcfs | vibrato::Container::Bcfz)) = container {
        source.format = SourceFormat::Gp6;
        let (gpif, canonical, archive_review) = gpx::unpack(bytes)?;
        *review = archive_review;
        return load_gpif(source, &gpif, review, &canonical, container);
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
            review,
            "gpArchiveLayout",
            "The editor leaves the source layout, style and inactive view preferences behind.",
            Location::default(),
        );
    }
    let mut inspected = preflight::check_with_review(&raw, source.format, review)?;
    if identified && let Some(data) = archive.get("Content/PartConfiguration") {
        match modern::slash_parts(data, inspected.len()) {
            Some(parts) => {
                for part in parts {
                    modern::omit(
                        &mut inspected[usize::from(part) - 1].review,
                        "gpSlashDisplay",
                        "The editor keeps sounded notes and omits the source slash display setting.",
                        Location {
                            part,
                            ..Location::default()
                        },
                    );
                }
            }
            None => modern::omit(
                review,
                "gpPartConfiguration",
                "The editor could not interpret the source part view configuration. Its display settings, including any slash notation, are omitted.",
                Location::default(),
            ),
        }
    }
    let canonical = canonical_zip(gpif)?;
    drop(raw);
    drop(archive);
    finish_gpif(
        source,
        inspected,
        review,
        "gpif",
        &canonical,
        vibrato::Container::Zip,
    )
}

fn load_gpif(
    source: &mut Source,
    gpif: &[u8],
    review: &mut Review,
    canonical: &[u8],
    container: vibrato::Container,
) -> Result<ReadScore, Issue> {
    let raw = checked_gpif(source, gpif)?;
    let inspected = preflight::check(&raw, source.format)?;
    drop(raw);
    finish_gpif(source, inspected, review, "gpx", canonical, container)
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
    mut inspected: Vec<preflight::Gpif>,
    review: &mut Review,
    mode: &'static str,
    canonical: &[u8],
    container: vibrato::Container,
) -> Result<ReadScore, Issue> {
    if has_pair(&inspected) {
        if let [track] = inspected.as_mut_slice() {
            review.losses.extend(
                track
                    .review
                    .losses
                    .extract_if(.., |issue| issue.code == bends::LOSS),
            );
        }
        let (rendered, qualification) = finish_pair(source, inspected, review, canonical)?;
        return Ok((
            rendered,
            qualification,
            None,
            xml::MinorModePolicy::RequireReview,
        ));
    }
    if let Some((annotation, mut qualification)) =
        annotations::qualification(container, source, &inspected, review)
    {
        let scores = alpha_tab(mode, canonical, Some(annotation.evidence()))?;
        let rendered =
            projection::score_xml(&scores, Some(&inspected), annotation.options(), None)?;
        let track = &inspected[0];
        let checked_text = match annotation {
            annotations::Mode::PaddedBeaming => {
                if let Some(first) = track.bars.iter().position(|bar| bar.blank) {
                    qualification.blank_suffix = Some(blank_suffix(source, &inspected, first)?);
                }
                if !track
                    .review
                    .warnings
                    .iter()
                    .any(|issue| issue.code == "gpBarLayout")
                {
                    modern::omit(
                        review,
                        "gpBarLayout",
                        "The editor leaves source scale, beaming and stem layout behind.",
                        Location {
                            measure: 1,
                            ..Location::default()
                        },
                    );
                }
                None
            }
            annotations::Mode::BeatText => Some(annotations::CheckedText::from_reader(
                source, track, &scores,
            )?),
        };
        // Only this profile's exact source losses were accounted for.
        review.warnings.append(&mut inspected[0].review.warnings);
        return Ok((
            rendered,
            Some(qualification),
            checked_text,
            xml::MinorModePolicy::RequireReview,
        ));
    }
    if let Some(mut qualification) = pick::qualification(container, source, &inspected, review) {
        let scores = alpha_tab(mode, canonical, Some(pick::EVIDENCE))?;
        let proof =
            pick::Proof::from_reader(container, source, &inspected[0], &scores, &qualification)?;
        let rendered = projection::score_xml(
            &scores,
            Some(&inspected),
            projection::Options {
                spell_standard_tuning: true,
                written_pick_stroke: true,
                ..projection::MarkProjection::Compare.into()
            },
            None,
        )?;
        // Admission accounted for each old blocking issue in this track.
        let track = &mut inspected[0];
        if let Some(issue) = track.pick_static_sound.take()
            && track.review.warnings.iter().all(|other| {
                other.code != issue.code
                    || other.location.map(|at| at.part) != issue.location.map(|at| at.part)
            })
        {
            track.review.warnings.push(issue);
        }
        review.warnings.append(&mut track.review.warnings);
        qualification.written_pick_stroke = Some(proof);
        return Ok((
            rendered,
            Some(qualification),
            None,
            xml::MinorModePolicy::RequireReview,
        ));
    }
    for track in &mut inspected {
        review.losses.append(&mut track.review.losses);
        review.warnings.append(&mut track.review.warnings);
    }
    let ties = ties::GpTies::from_source(source, &inspected)?;
    // Select any additional reader evidence now, but keep the ordinary reader's
    // failures ahead of speculative qualification diagnostics.
    let mut qualification_review = Review::default();
    let eligible_vibrato =
        ties.is_none() && vibrato::eligible(container, source, &inspected, review);
    let permit_changes =
        inspected.len() == 1 && ties.is_none() && (review.losses.is_empty() || eligible_vibrato);
    let (mut qualification, changing) = qualify_tracks(
        source,
        &inspected,
        permit_changes,
        &mut qualification_review,
    )
    .unzip();
    let changing = changing == Some(true);
    let written_vibrato =
        eligible_vibrato && qualification.is_some() && qualification_review.losses.is_empty();
    let written_bends = !changing
        && ties.is_none()
        && qualification.is_some()
        && qualification_review.losses.is_empty()
        && bends::eligible(container, source, &inspected, review);
    let transitions =
        if ties.is_none() && qualification.is_some() && qualification_review.losses.is_empty() {
            transition_source::links(container, source, &inspected, review)
        } else {
            None
        };
    let written_transitions = transitions.is_some();
    let combined_vibrato = transitions
        .as_ref()
        .is_some_and(|proof| proof.combined_vibrato);
    let evidence = if written_bends {
        Some("bends")
    } else if combined_vibrato {
        Some("transitionsVibrato")
    } else {
        match (written_vibrato, changing, written_transitions) {
            (true, true, _) => Some("vibratoChangingDynamics"),
            (true, false, _) => Some("vibrato"),
            (false, true, _) => Some("changingDynamics"),
            (false, false, true) => Some("transitions"),
            (false, false, false) => None,
        }
    };
    let scores = alpha_tab(mode, canonical, evidence)?;
    review.losses.append(&mut qualification_review.losses);
    qualification = qualification.filter(|_| {
        review.losses.is_empty() || written_vibrato || written_bends || written_transitions
    });
    let mut marks = projection::MarkProjection::Compare;
    let explicit_modern = source.modern_gp_version().is_some();
    let gpx = source.format == SourceFormat::Gp6;
    if explicit_modern || gpx {
        // The resolver keeps this structure for review. Its display losses
        // supply the reason the score cannot be opened for editing.
        let structural_review = inspected.first().is_some_and(|track| {
            track.pickup
                || track
                    .bars
                    .iter()
                    .any(|bar| bar.repeat_start || bar.repeat_count != 0)
        });
        let tones = || {
            inspected
                .iter()
                .enumerate()
                .flat_map(|(part, track)| track.marked_tones(part as u16 + 1))
                .filter(|tone| !gpx || tone.kind == GpMark::Dead)
        };
        if structural_review && (explicit_modern || tones().next().is_some()) {
            qualification = None;
        }
        if let Some(proof) = &mut qualification {
            let tones: Vec<_> = tones().collect();
            if !tones.is_empty() {
                proof.marks = Some(GpMarks {
                    format: source.format,
                    version: source.version.clone(),
                    tones,
                });
                marks = projection::MarkProjection::Preserve;
            }
        } else {
            for kind in GpMark::ALL {
                if let Some(first) = tones().find(|tone| tone.kind == kind) {
                    let (code, name) = kind.diagnostic();
                    if structural_review {
                        review.warnings.push(
                            problem(code, format!("The review projection omits the source's {name} marks in scores with pickups or repeats."))
                                .at(first.location),
                        );
                    } else {
                        let message = if kind == GpMark::Dead {
                            "Dead notes require a qualified Guitar Pro 6 filesystem or an explicitly identified Guitar Pro 7 or 8 score.".into()
                        } else {
                            format!("The {name} mark requires a qualified Guitar Pro 7 or 8 score.")
                        };
                        review
                            .losses
                            .push(problem(code, message).at(first.location));
                    }
                }
            }
        }
    }
    if let Some(first) = inspected[0].bars.iter().position(|bar| bar.blank) {
        let (Some(proof), Some(_)) = (&mut qualification, source.modern_gp_version()) else {
            if !review.losses.is_empty() {
                // Refuse the blank-bearing file and retain any independent reason.
                return Err(review.losses.remove(0));
            }
            return Err(problem(
                "gpVoice",
                "The source's blank bars require an ordinary qualified GP7 or GP8 score.",
            )
            .at(Location {
                part: 1,
                staff: 1,
                measure: first as u16 + 1,
                ..Location::default()
            }));
        };
        proof.blank_suffix = Some(blank_suffix(source, &inspected, first)?);
    }
    if let Some(ties) = &ties
        && qualification.is_none()
    {
        if !review.losses.is_empty() {
            return Err(review.losses.remove(0));
        }
        return Err(ties::source_error(
            "GP ties require a qualified ordinary guitar profile.",
            ties.first_location(),
        ));
    }
    let rendered = projection::score_xml(
        &scores,
        Some(&inspected),
        projection::Options {
            spell_standard_tuning: (changing || written_bends) && qualification.is_some(),
            written_vibrato: written_vibrato || combined_vibrato,
            written_bends,
            written_transitions,
            ..marks.into()
        },
        ties.as_ref(),
    )?;
    if let Some(proof) = &mut qualification {
        proof.ties = ties;
        if written_vibrato {
            proof.written_vibrato = Some(vibrato::Proof::from_reader(
                container,
                source,
                &inspected[0],
                &scores,
            )?);
        }
        if let Some(transitions) = transitions {
            if transitions.combined_vibrato {
                let (transition_proof, vibrato_proof) = transitions::Proof::combined_from_reader(
                    source,
                    &inspected[0],
                    &scores,
                    transitions.links,
                )?;
                proof.written_transitions = Some(transition_proof);
                proof.written_vibrato = Some(vibrato_proof);
            } else {
                proof.written_transitions = Some(transitions::Proof::from_reader(
                    source,
                    &inspected[0],
                    &scores,
                    transitions.links,
                )?);
                review
                    .losses
                    .retain(|issue| !transition_source::is_technique(issue.code));
            }
        }
        if written_bends {
            proof.written_bends = Some(bends::Proof::from_reader(source, &inspected[0], &scores)?);
        }
        if changing {
            proof.changing_dynamics = Some(dynamics::Proof::from_reader(
                source,
                &inspected[0],
                &scores[0],
            )?);
        }
    }
    if written_vibrato {
        review.losses.retain(|issue| issue.code != "gpVibrato");
    }
    let minor_mode = if evidence.is_none()
        && review.losses.is_empty()
        && inspected.iter().all(|track| !track.has_unchecked_minor_key)
        && qualification.as_ref().is_some_and(|proof| {
            proof.marks.is_none()
                && proof.ties.is_none()
                && proof.blank_suffix.is_none()
                && proof.electric_setup.is_none()
        }) {
        xml::MinorModePolicy::DiscloseFirst
    } else {
        xml::MinorModePolicy::RequireReview
    };
    Ok((rendered, qualification, None, minor_mode))
}

fn blank_suffix(
    source: &Source,
    tracks: &[preflight::Gpif],
    first: usize,
) -> Result<GpBlankSuffix, Issue> {
    let version = source.modern_gp_version().ok_or_else(|| {
        problem(
            "gpVoice",
            "The source's blank bars require an ordinary qualified GP7 or GP8 score.",
        )
    })?;
    let written_parts = tracks
        .iter()
        .map(|track| {
            track.bars[..first]
                .iter()
                .map(|bar| {
                    bar.beats
                        .iter()
                        .map(|beat| {
                            let (value, _) = beat.rhythm.written_value()?;
                            Ok(GpWrittenOccurrence {
                                length: value.length().value().into(),
                                tones: beat.notes.len(),
                            })
                        })
                        .collect::<Result<Vec<_>, Issue>>()
                })
                .collect::<Result<Vec<_>, Issue>>()
        })
        .collect::<Result<Vec<_>, Issue>>()?;
    let bars = &tracks[0].bars;
    Ok(GpBlankSuffix {
        version: version.to_owned(),
        content_id: source.content_id.clone(),
        first_measure: first as u16 + 1,
        measure_count: (bars.len() - first) as u16,
        meters: bars.iter().map(|bar| bar.meter).collect(),
        written_parts,
    })
}

fn has_pair(tracks: &[preflight::Gpif]) -> bool {
    tracks
        .iter()
        .flat_map(|track| &track.bars)
        .any(|bar| !bar.second_voice.is_empty())
}

fn finish_pair(
    source: &Source,
    mut tracks: Vec<preflight::Gpif>,
    review: &mut Review,
    canonical: &[u8],
) -> Result<(projection::Projection, Option<GpQualification>), Issue> {
    let mixed = tracks.len() > 1;
    if mixed {
        for track in &mut tracks {
            review.losses.append(&mut track.review.losses);
            review.warnings.append(&mut track.review.warnings);
        }
        if !review.losses.is_empty() {
            return Err(review.losses.remove(0));
        }
    } else if !review.losses.is_empty() {
        return Err(review.losses.remove(0));
    } else if !tracks[0].review.losses.is_empty() {
        return Err(tracks[0].review.losses.remove(0));
    }
    let mut attempt = Review::default();
    let qualification = qualify_tracks(source, &tracks, false, &mut attempt);
    if !attempt.losses.is_empty() {
        let first = attempt.losses.remove(0);
        if mixed {
            review.losses.append(&mut attempt.losses);
        }
        return Err(first);
    }
    let (mut qualification, false) = qualification.ok_or_else(pair::ineligible)? else {
        return Err(pair::ineligible());
    };
    qualification.paired_voices = Some(pair::Proof::from_tracks(source, &tracks)?);
    let scores = alpha_tab("gpif", canonical, Some("paired"))?;
    let projection = projection::score_xml(
        &scores,
        Some(&tracks),
        projection::MarkProjection::Compare,
        None,
    )?;
    if let [track] = tracks.as_mut_slice() {
        review.warnings.append(&mut track.review.warnings);
    }
    Ok((projection, Some(qualification)))
}

fn qualify_tracks(
    source: &Source,
    tracks: &[preflight::Gpif],
    permit_changes: bool,
    review: &mut Review,
) -> Option<(GpQualification, bool)> {
    let proofs: Vec<_> = tracks
        .iter()
        .enumerate()
        .map(|(index, track)| track.qualification(source, index as u16 + 1, permit_changes, review))
        .collect();
    let mut proofs = proofs.into_iter();
    let (mut proof, changing) = proofs.next()??;
    for next in proofs {
        let (next, _) = next?;
        if next.opening_quarter_bpm != proof.opening_quarter_bpm || next.final_trailing_gap {
            return None;
        }
        proof.additional_dynamics.push(next.dynamics);
    }
    Some((proof, changing))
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
    Projected {
        score: projection::Score,
    },
    Tracks {
        tracks: Vec<projection::Score>,
    },
    Tied {
        tied: Location,
    },
    Rejected {
        error: String,
        location: Option<Location>,
    },
}

fn alpha_tab(
    mode: &'static str,
    bytes: &[u8],
    evidence: Option<&'static str>,
) -> Result<Vec<projection::Score>, Issue> {
    let unavailable = |_| {
        problem(
            "gpUnavailable",
            "The pinned GP reader requires its adapter, alphaTab core module and /usr/bin/node.",
        )
    };
    let reader = crate::import_runtime::reader().map_err(unavailable)?;
    let mut command = Command::new("/usr/bin/node");
    command
        .args(["--jitless", "--max-old-space-size=128"])
        .arg(reader.script);
    if reader.staged {
        command.arg("--staged");
    }
    let mut child = command
        .arg(mode)
        .args(evidence)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(unavailable)?;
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
    let scores = match serde_json::from_slice::<ReaderReply>(&response) {
        Ok(ReaderReply::Projected { score }) => Ok(vec![score]),
        Ok(ReaderReply::Tracks { tracks }) if mode == "gpif" && (2..=GP_TRACK_LIMIT).contains(&tracks.len()) => Ok(tracks),
        Ok(ReaderReply::Tied { tied }) if mode == "gp5" => Err(problem(
            "gpTie", "This GP5 score contains a tie. The limited guitar importer cannot preserve its attack.",
        ).at(tied)),
        Ok(ReaderReply::Tied { tied }) => Err(problem(
            "gpTie", "The pinned GP reader returned an unsupported or nonreciprocal tie.",
        ).at(tied)),
        Ok(ReaderReply::Rejected { error, location }) if error.chars().count() <= 180 => {
            let mut issue = problem("gpReaderRefused", error);
            issue.location = location;
            Err(issue)
        }
        _ => Err(problem(
            "gpEnvelope",
            "The GP reader returned an invalid response.",
        )),
    }?;
    if evidence != Some(pick::EVIDENCE)
        && scores.iter().flat_map(|score| &score.bars).any(|bar| {
            bar.beats
                .iter()
                .chain(bar.second_voice.iter().flatten())
                .any(|beat| beat.pick.is_some())
        })
    {
        return Err(problem(
            "gpEnvelope",
            "The GP reader returned unexpected pick stroke evidence.",
        ));
    }
    Ok(scores)
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Pitch {
    step: char,
    alter: i8,
    octave: i8,
}

impl Pitch {
    fn midi(self) -> Result<u8, Issue> {
        self.spelled().map(SpelledPitch::midi)
    }

    fn spelled(self) -> Result<SpelledPitch, Issue> {
        let step = match self.step {
            'C' => Step::C,
            'D' => Step::D,
            'E' => Step::E,
            'F' => Step::F,
            'G' => Step::G,
            'A' => Step::A,
            'B' => Step::B,
            _ => return Err(problem("gpPitch", "The GP pitch uses an unsupported step.")),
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
            .map_err(|error| problem("gpPitch", error.to_string()))
    }
}

fn problem(code: &'static str, message: impl Into<String>) -> Issue {
    Issue::new(code, message)
}

#[cfg(test)]
mod pairing_checks;

#[cfg(all(test, target_os = "linux"))]
pub(crate) mod vibrato_checks;

#[cfg(all(test, target_os = "linux"))]
mod pick_checks;

#[cfg(test)]
mod annotation_checks;
