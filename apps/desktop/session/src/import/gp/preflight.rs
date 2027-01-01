//! The GPIF source facts that must survive alphaTab's projection unchanged.

use std::collections::{BTreeMap, BTreeSet};

use librecompose_project_core::{
    BeatText, KeySignature, NoteValue, PickStroke, Rational, TimeSignature, TupletRatio,
    WrittenValue,
};

use super::super::{
    Issue, Location, Source, SourceFormat,
    build::{
        DynamicData, EDITABLE_EVENTS_PER_BAR, GP_TRACK_LIMIT, GpElectricProfile, GpElectricSetup,
        GpMark, GpMarkedTone, GpQualification, editable_written_value, editor_measure_length,
    },
    gpif_major, modern_gp_major,
    xml::Node,
};
use super::modern::BarLayer;
use super::{
    MAX_PROJECTION, Pitch, Review, bends, modern, pair, problem, ties, transition_source, vibrato,
};
use crate::Stop;
use crate::retune::ELECTRIC_HIGHEST_FRET;

mod annotations;
mod events;
pub(super) mod references;
mod track;
pub(super) use track::STANDARD_TUNING;

pub(super) struct Gpif {
    pub tuning: Vec<u8>,
    pub capo: u8,
    pub program: u8,
    pub checked_electric: bool,
    pub ordinary_program: bool,
    // None marks ambiguous routing. The boolean records the checked disclosure.
    pub pick_midi_routing: Option<bool>,
    pub exact_vibrato_declarations: bool,
    pub exact_transition_declarations: bool,
    pub exact_bend_declarations: bool,
    pub exact_pick_declarations: bool,
    pub pick_eligible_fields: bool,
    // Positions of the two conditional beat losses in the original review.
    pub pick_loss_indices: Vec<usize>,
    pub padded_beaming_loss_indices: Vec<usize>,
    pub beat_text_loss_indices: Vec<usize>,
    annotation_fields: bool,
    text_declarations: usize,
    exact_beat_text_declarations: bool,
    // Report the static omission only when the mixed container qualifies.
    pub pick_static_sound: Option<Issue>,
    pub has_diagram_catalog: bool,
    pub has_competing_pick_techniques: bool,
    pub has_unchecked_minor_key: bool,
    pub pickup: bool,
    pub bars: Vec<Bar>,
    pub review: Review,
}

enum ExplicitDynamics {
    Uniform(Option<(DynamicData, u32)>),
    Changing,
}

impl Gpif {
    pub(super) fn qualification(
        &self,
        source: &Source,
        part: u16,
        permit_changes: bool,
        review: &mut Review,
    ) -> Option<(GpQualification, bool)> {
        if !modern::identified(source.format)
            || self.capo != 0
            || (!self.checked_electric && self.tuning != track::STANDARD_TUNING)
        {
            return None;
        }
        let electric_setup = if self.checked_electric {
            Some(GpElectricSetup {
                version: source.modern_gp_version()?.to_owned(),
                content_id: source.content_id.clone(),
                profile: GpElectricProfile::PitchedElectricFactoryOverdrive,
                program: self.program,
                tuning: self.tuning.clone(),
                fret_count: ELECTRIC_HIGHEST_FRET.get(),
                capo: self.capo,
                partial_capo_fret: 0,
                partial_capo_mask: "0".repeat(self.tuning.len()),
            })
        } else {
            None
        };
        let tempos = self
            .bars
            .iter()
            .enumerate()
            .flat_map(|(bar, source)| source.tempos.iter().map(move |tempo| (bar, tempo)));
        let opening_quarter_bpm = opening_tempo(tempos).map_err(|issue| review.losses.push(issue));
        let permit_changes = permit_changes
            && source.format == SourceFormat::Gp7
            && source.modern_gp_version().is_some()
            && opening_quarter_bpm.is_ok()
            && !self.checked_electric
            && !self.pickup;
        let dynamics = self
            .dynamics(part, permit_changes)
            .map_err(|issue| review.losses.push(issue));
        let (dynamics, changing) = match dynamics.ok()? {
            ExplicitDynamics::Uniform(dynamics) => (dynamics, false),
            ExplicitDynamics::Changing => (None, true),
        };
        Some((
            GpQualification {
                format: source.format,
                opening_quarter_bpm: opening_quarter_bpm.ok()?,
                dynamics,
                additional_dynamics: Vec::new(),
                final_trailing_gap: false,
                marks: None,
                ties: None,
                blank_suffix: None,
                electric_setup,
                paired_voices: None,
                changing_dynamics: None,
                written_vibrato: None,
                written_transitions: None,
                written_bends: None,
                written_pick_stroke: None,
                written_beat_text: None,
            },
            changing,
        ))
    }

    fn dynamics(&self, part: u16, permit_changes: bool) -> Result<ExplicitDynamics, Issue> {
        let beats = || {
            self.bars.iter().enumerate().flat_map(|(bar, source)| {
                [&source.beats, &source.second_voice]
                    .into_iter()
                    .enumerate()
                    .flat_map(move |(voice, lane)| {
                        lane.iter()
                            .enumerate()
                            .map(move |(beat, source)| (bar, voice, beat, source))
                    })
            })
        };
        let Some(dynamic) = beats().find_map(|(_, _, _, beat)| beat.dynamic) else {
            return Ok(ExplicitDynamics::Uniform(None));
        };
        let mut count = 0;
        let mut changing = false;
        for (bar, voice, beat, source) in beats() {
            let message = match source.dynamic {
                Some(current) if current == dynamic => {
                    count += 1;
                    continue;
                }
                Some(_) if changing || permit_changes && self.has_linear_grid() => {
                    changing = true;
                    continue;
                }
                None if source.notes.is_empty() => continue,
                None => "A sounding GP beat has no dynamic in a part with explicit dynamics.",
                Some(_) if source.notes.is_empty() => {
                    "A GP rest changes the dynamic. Editing requires uniform dynamics within each part."
                }
                Some(_) => {
                    "A GP beat changes the dynamic. Editing requires uniform dynamics within each part."
                }
            };
            return Err(problem("gpDynamic", message).at(Location {
                part,
                staff: 1,
                voice: voice as u8 + 1,
                measure: bar as u16 + 1,
                element: beat as u32 + 1,
            }));
        }
        Ok(if changing {
            ExplicitDynamics::Changing
        } else {
            ExplicitDynamics::Uniform(Some((dynamic, count)))
        })
    }

    fn has_linear_grid(&self) -> bool {
        self.bars.iter().all(|bar| {
            !bar.blank
                // The ordinary XML projection reports mode loss for minor bars.
                && !bar.minor
                && bar.second_voice.is_empty()
                && !bar.repeat_start
                && bar.repeat_count == 0
                && bar.beats.len() <= EDITABLE_EVENTS_PER_BAR
                && bar.beats.iter().all(|beat| {
                    beat.rhythm
                        .written_value()
                        .is_ok_and(|(value, _)| editable_written_value(value))
                })
                && complete_bar(&bar.beats, bar.meter, false).is_ok()
        })
    }

    pub(super) fn marked_tones(&self, part: u16) -> impl Iterator<Item = GpMarkedTone> + '_ {
        self.bars.iter().enumerate().flat_map(move |(bar, source)| {
            source
                .beats
                .iter()
                .enumerate()
                .flat_map(move |(beat, source)| {
                    source.notes.iter().filter_map(move |note| {
                        let string = note.physical_string(self.tuning.len())?;
                        let open = *self.tuning.get(usize::from(string.checked_sub(1)?))?;
                        Some(GpMarkedTone {
                            kind: note.mark?,
                            location: Location {
                                part,
                                staff: 1,
                                voice: 1,
                                measure: bar as u16 + 1,
                                element: beat as u32 + 1,
                            },
                            stop: Stop {
                                string,
                                fret: note.fret,
                            },
                            written_midi: u16::from(open)
                                + u16::from(self.capo)
                                + u16::from(note.fret)
                                + 12,
                        })
                    })
                })
        })
    }
}

pub(super) struct Bar {
    pub meter: [u8; 2],
    pub key: i8,
    pub minor: bool,
    pub repeat_start: bool,
    pub repeat_count: u8,
    pub blank: bool,
    pub beats: Vec<Beat>,
    pub second_voice: Vec<Beat>,
    pub beaming: Option<(u8, Vec<u8>)>,
    pub tempos: Vec<Tempo>,
}

#[derive(Clone)]
pub(super) struct Beat {
    pub rhythm: Rhythm,
    pub notes: Vec<Note>,
    pub dynamic: Option<DynamicData>,
    pub plain_quarter: bool,
    pub simple_rhythm: bool,
    pub(super) has_chord_label: bool,
    pub vibrato: vibrato::Declaration,
    pub pick_stroke: Option<PickStroke>,
    pub beat_text: Option<BeatText>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Rhythm {
    pub base: u16,
    pub dots: u8,
    pub tuplet: Option<[u16; 2]>,
}

impl Rhythm {
    pub(super) fn written_value(self) -> Result<(WrittenValue, &'static str), Issue> {
        let (base, name) = match self.base {
            1 => (NoteValue::Whole, "whole"),
            2 => (NoteValue::Half, "half"),
            4 => (NoteValue::Quarter, "quarter"),
            8 => (NoteValue::Eighth, "eighth"),
            16 => (NoteValue::Sixteenth, "16th"),
            32 => (NoteValue::ThirtySecond, "32nd"),
            64 => (NoteValue::SixtyFourth, "64th"),
            128 => (NoteValue::HundredTwentyEighth, "128th"),
            _ => {
                return Err(problem(
                    "gpValue",
                    "A GP beat has an unsupported written value.",
                ));
            }
        };
        let value = match self.tuplet {
            Some([actual, normal]) => TupletRatio::new(actual, normal)
                .and_then(|tuplet| WrittenValue::with_tuplet(base, self.dots, tuplet)),
            None => WrittenValue::new(base, self.dots),
        }
        .map_err(|error| problem("gpValue", error.to_string()))?;
        Ok((value, name))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Note {
    pub source_string: u8,
    pub fret: u8,
    pub midi: Option<u8>,
    pub concert: Option<Pitch>,
    pub written: Option<Pitch>,
    pub mark: Option<GpMark>,
    pub tie: ties::Role,
    pub vibrato: vibrato::Declaration,
    // A checked unmarked note has zero slots. None denotes malformed declarations.
    pub transition: Option<transition_source::Declaration>,
    pub bend: bends::source::Declaration,
}

impl Note {
    pub fn physical_string(self, string_count: usize) -> Option<u8> {
        u8::try_from(string_count.checked_sub(usize::from(self.source_string))?)
            .ok()
            .filter(|&string| string != 0)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Tempo {
    pub ratio: Rational,
    pub bpm: u16,
}

pub(super) fn version(root: &Node, source: &mut Source) -> Result<(), Issue> {
    if root.name != "GPIF" {
        return Err(problem(
            "gpPayload",
            "Content/score.gpif needs a GPIF root.",
        ));
    }
    let gpx = source.format == SourceFormat::Gp6;
    let version_node = optional(root, "GPVersion")?;
    let encoding_node = optional(root, "Encoding")?;
    let encoding = encoding_node
        .map(|node| optional(node, "EncodingDescription"))
        .transpose()?
        .flatten();
    if version_node.is_some_and(|node| !plain_field(node))
        || encoding_node.is_some_and(|node| !plain_container(node, &["EncodingDescription"]))
    {
        return Err(problem(
            "gpVersion",
            "The GPIF declarations must contain plain version and encoding fields.",
        ));
    }
    let version = version_node.map(Node::text);
    let encoding = encoding.map(Node::text);
    let declared_major = version.and_then(gpif_major);
    if version.is_some() && declared_major.is_none() {
        return Err(problem(
            "gpVersion",
            "This file declares an unsupported GPIF version.",
        ));
    }
    let encoded_major = match encoding {
        Some("GP6") => Some("6"),
        Some("GP7") => Some("7"),
        Some("GP8") => Some("8"),
        Some(_) => {
            return Err(problem(
                "gpVersion",
                "This file declares an unsupported GPIF encoding.",
            ));
        }
        None => None,
    };
    if declared_major.is_some() && encoded_major.is_some() && declared_major != encoded_major {
        return Err(problem(
            "gpVersionConflict",
            "GPIF version and encoding declarations disagree.",
        ));
    }
    let major = declared_major.or(encoded_major);
    if gpx && !matches!(major, Some("6") | None) || !gpx && !matches!(major, Some("7" | "8") | None)
    {
        return Err(problem(
            "gpVersionConflict",
            "The GPIF declarations disagree with the identified container.",
        ));
    }
    source.format = match major {
        _ if gpx => SourceFormat::Gp6,
        Some("7") => SourceFormat::Gp7,
        Some("8") => SourceFormat::Gp8,
        _ => SourceFormat::GpFamily,
    };
    source.version = version.map(str::to_owned);
    Ok(())
}

pub(super) fn check(root: &Node, format: SourceFormat) -> Result<Vec<Gpif>, Issue> {
    check_with_review(root, format, &mut Review::default())
}

pub(super) fn check_with_review(
    root: &Node,
    format: SourceFormat,
    outer: &mut Review,
) -> Result<Vec<Gpif>, Issue> {
    let identified = modern::identified(format);
    let version = optional(root, "GPVersion")?;
    let explicit_modern_version = modern_gp_major(format).is_some_and(|major| {
        version.is_some_and(|node| plain_field(node) && gpif_major(node.text()) == Some(major))
    });
    let allow_inactive_layout = format == SourceFormat::Gp8
        && explicit_modern_version
        && root
            .children
            .iter()
            .filter(|node| node.name == "Score")
            .take(2)
            .count()
            == 1;
    let mut losses = BTreeSet::new();
    let mut review = Review::default();
    extras_with(
        root,
        &[
            "GPVersion",
            "GPRevision",
            "Encoding",
            "MasterTrack",
            "Tracks",
            "MasterBars",
            "Bars",
            "Voices",
            "Beats",
            "Notes",
            "Rhythms",
        ],
        &mut losses,
        "The GPIF contains score metadata, presentation or assets outside the editable profile.",
        |field| {
            if identified && modern::root(field, allow_inactive_layout) {
                modern::omit(
                    &mut review,
                    "gpScoreLayout",
                    "The editor leaves page layout and score presentation metadata behind.",
                    Location::default(),
                );
                true
            } else {
                false
            }
        },
    );
    let master = required(root, "MasterTrack")?;
    extras_with(
        master,
        &["Tracks", "Automations", "Anacrusis"],
        &mut losses,
        "The GP master track contains controls outside the notation profile.",
        |field| {
            if identified && modern::master(field) {
                modern::omit(
                    &mut review,
                    "gpStaticSound",
                    "The editor leaves the original guitar preset and static mixer settings behind.",
                    Location::default(),
                );
                true
            } else {
                false
            }
        },
    );
    let source = ScoreSource {
        root,
        master,
        format,
        explicit_modern_version,
    };
    read_tracks(source, losses, review, outer)
}

#[derive(Clone, Copy)]
struct ScoreSource<'a> {
    root: &'a Node,
    master: &'a Node,
    format: SourceFormat,
    explicit_modern_version: bool,
}

fn read_tracks(
    source: ScoreSource<'_>,
    losses: BTreeSet<&'static str>,
    mut review: Review,
    outer: &mut Review,
) -> Result<Vec<Gpif>, Issue> {
    let ScoreSource {
        root,
        master,
        format,
        explicit_modern_version,
    } = source;
    let ids = refs(master, "Tracks")?;
    let count = ids.clone().take(GP_TRACK_LIMIT + 1).count();
    let track_nodes = required(root, "Tracks")?;
    if count == 0 || count > GP_TRACK_LIMIT || track_nodes.children.len() > GP_TRACK_LIMIT {
        return Err(problem(
            "gpTrack",
            "The bounded GP profile supports between one and eight guitar tracks.",
        ));
    }
    let multipart = count > 1;
    let modern_major = modern_gp_major(format);
    if multipart && modern_major.is_none() {
        return Err(problem(
            "gpTrack",
            "Only explicitly identified GP7 and GP8 files support multiple guitar tracks.",
        ));
    }
    if multipart && !explicit_modern_version {
        return Err(problem(
            "gpVersion",
            "Multiple guitar tracks require an explicit GPVersion matching the identified file format.",
        ));
    }

    let track_nodes = by_id(track_nodes, "Track")?;
    let mut tracks = Vec::with_capacity(count);
    let mut used = BTreeSet::new();
    for (index, id) in ids.enumerate() {
        let location = Location {
            part: index as u16 + 1,
            ..Location::default()
        };
        if !used.insert(id) {
            return Err(
                problem("gpIdentity", "A GP track is referenced more than once.").at(location),
            );
        }
        let track = lookup(&track_nodes, id).map_err(|issue| issue.at(location))?;
        tracks.push(
            track::read(track, location, format, explicit_modern_version, multipart)
                .map_err(|issue| located(issue, location))?,
        );
    }
    if used.len() != track_nodes.len() {
        return Err(problem(
            "gpTrack",
            "The GP master track must reference every declared track.",
        ));
    }

    let master_bars = required(root, "MasterBars")?;
    if master_bars.children.is_empty() || master_bars.children.len() > 1024 {
        return Err(problem(
            "gpBars",
            "The GP score needs between 1 and 1024 master bars.",
        ));
    }
    let mut mixed = false;
    let graph = references::Graph::read(
        root,
        &master_bars.children,
        count,
        explicit_modern_version,
        explicit_modern_version,
        format == SourceFormat::Gp7,
        &mut mixed,
    );
    let (unresolved_pick, unresolved_text) = match graph.and_then(|graph| {
        read_score(
            source,
            &master_bars.children,
            graph,
            &mut tracks,
            losses,
            &mut review,
        )
    }) {
        Ok(unresolved) => unresolved,
        Err(issue) => {
            if mixed {
                outer.warnings.append(&mut review.warnings);
                for track in &mut tracks {
                    outer.warnings.append(&mut track.guitar.review.warnings);
                }
            }
            return Err(issue);
        }
    };
    // Technique qualifications can restore a feature and remove its source
    // loss. Keep a permanent source loss for unowned pick or text declarations.
    let no_permanent_loss = tracks.iter().all(|track| track.losses.is_empty())
        && outer
            .losses
            .iter()
            .chain(&review.losses)
            .chain(tracks.iter().flat_map(|track| &track.guitar.review.losses))
            .all(|issue| {
                matches!(issue.code, "gpVibrato" | bends::LOSS)
                    || transition_source::is_technique(issue.code)
            });

    // A caller drains each review in master order. Keep shared notices once.
    let first = &mut tracks[0].guitar.review;
    review.losses.append(&mut first.losses);
    if unresolved_pick && no_permanent_loss {
        review.losses.push(problem(
            "gpPickStrokeDeclaration",
            "A GP pick stroke declaration is malformed, misplaced or has no written occurrence.",
        ));
    }
    if unresolved_text && !unresolved_pick && no_permanent_loss {
        review.losses.push(problem(
            "gpBeatTextDeclaration",
            "A GP beat text declaration is malformed, misplaced or has no written occurrence.",
        ));
    }
    review.warnings.append(&mut first.warnings);
    *first = review;
    Ok(tracks
        .into_iter()
        .map(|mut track| {
            track.describe_chord_omissions();
            for (message, location) in track.losses {
                if message == events::PICK_LOSS
                    || message == events::BEAT_FIELDS_LOSS && track.guitar.pick_eligible_fields
                {
                    track
                        .guitar
                        .pick_loss_indices
                        .push(track.guitar.review.losses.len());
                }
                if message == events::BEAT_FIELDS_LOSS
                    && track.guitar.exact_beat_text_declarations
                    && track.guitar.annotation_fields
                {
                    track
                        .guitar
                        .beat_text_loss_indices
                        .push(track.guitar.review.losses.len());
                }
                track
                    .guitar
                    .review
                    .losses
                    .push(problem("gpProfile", message).at(location));
            }
            track.guitar
        })
        .collect())
}

pub(in crate::import::gp) fn declarations_named(node: &Node, names: &[&str]) -> usize {
    usize::from(names.contains(&node.name.rsplit(':').next().unwrap_or_default()))
        + node
            .attributes_with_local_name("name")
            .filter(|value| names.contains(&value.trim()))
            .count()
        + names
            .iter()
            .map(|name| node.attributes_with_local_name(name).count())
            .sum::<usize>()
        + node
            .children
            .iter()
            .map(|child| declarations_named(child, names))
            .sum::<usize>()
}

fn read_score<'a>(
    source: ScoreSource<'a>,
    master_bars: &[Node],
    graph: references::Graph<'a>,
    tracks: &mut [track::Track<'a>],
    mut losses: BTreeSet<&'static str>,
    review: &mut Review,
) -> Result<(bool, bool), Issue> {
    let ScoreSource {
        root,
        master,
        format,
        explicit_modern_version,
    } = source;
    let count = tracks.len();
    let multipart = count > 1;
    let paired = graph.paired;
    let mixed = multipart && paired;
    if graph.has_orphans {
        let message =
            "The GPIF contains unreferenced score definitions outside the projected score.";
        if multipart || paired || graph.blank_start.is_some() {
            return Err(problem("gpReference", message));
        }
        losses.insert(message);
    }

    let identified = modern::identified(format);
    let tempos = tempos(
        master,
        master_bars.len(),
        &mut losses,
        review,
        identified,
        paired && !mixed,
    )?;
    let opening = || {
        opening_tempo(
            tempos
                .iter()
                .enumerate()
                .flat_map(|(bar, marks)| marks.iter().map(move |mark| (bar, mark))),
        )
    };
    if multipart {
        let bpm = opening()?;
        if mixed && !bpm.is_some_and(pair::valid_quarter_tempo) {
            return Err(problem(
                "gpTempo",
                "Paired GP guitars need an explicit, supported opening quarter-note tempo.",
            )
            .at(Location {
                measure: 1,
                ..Location::default()
            }));
        }
    }
    let mut event_reader =
        events::Reader::new(&graph.beats, format, explicit_modern_version, paired, mixed);
    let pickup = optional(master, "Anacrusis")?.is_some();
    if mixed {
        if pickup {
            return Err(problem(
                "gpPickup",
                "Paired GP guitars need full written bars throughout.",
            )
            .at(Location {
                measure: 1,
                ..Location::default()
            }));
        }
        if let Some(part) = tracks
            .iter()
            .position(|track| !track.guitar.ordinary_program)
        {
            return Err(problem(
                "gpVoice",
                "Paired GP guitars need an explicitly declared acoustic program 24 or 25.",
            )
            .at(Location {
                part: part as u16 + 1,
                staff: 1,
                ..Location::default()
            }));
        }
    } else if paired {
        let guitar = &tracks[0].guitar;
        let staff = Location {
            part: 1,
            staff: 1,
            ..Location::default()
        };
        if pickup {
            return Err(problem(
                "gpVoice",
                "Paired GP guitars need full written bars throughout.",
            )
            .at(Location {
                measure: 1,
                ..staff
            }));
        }
        if guitar.capo != 0 || guitar.tuning != track::STANDARD_TUNING {
            return Err(problem(
                "gpVoice",
                "Paired GP guitars need standard six-string tuning and no capo.",
            )
            .at(staff));
        }
        if guitar.checked_electric || !guitar.ordinary_program {
            return Err(problem(
                "gpVoice",
                "Paired GP guitars need an explicitly declared acoustic program 24 or 25.",
            )
            .at(staff));
        }
        if !opening()?.is_some_and(pair::valid_quarter_tempo) {
            return Err(problem(
                "gpTempo",
                "Paired GP guitars need an explicit, supported opening quarter-note tempo.",
            )
            .at(Location {
                measure: 1,
                ..staff
            }));
        }
    }
    if let Some(first) = graph.blank_start
        && pickup
    {
        return Err(references::missing_first_voice().at(first));
    }
    // An empty list does not say that a beat is silent. Its uses are refused
    // bar by bar, after both voices have reported their own source errors and
    // before the bar itself can be called silent.
    let empty_lists = graph
        .beats
        .iter()
        .filter(|(_, beat)| paired && beat.notes.is_empty() && beat.node.child("Notes").is_some())
        .map(|(&id, _)| id)
        .collect::<BTreeSet<_>>();
    let mut sounded = vec![false; count];
    for track in &mut *tracks {
        track.guitar.pickup = pickup;
        track.guitar.bars.reserve(master_bars.len());
    }
    let candidate = format == SourceFormat::Gp7 && explicit_modern_version && !multipart && !paired;
    let mut master_losses = BTreeMap::new();
    for (index, ((node, staff_bars), tempos)) in master_bars
        .iter()
        .zip(graph.measures)
        .zip(tempos)
        .enumerate()
    {
        let measure = Location {
            measure: index as u16 + 1,
            ..Location::default()
        };
        let beaming = if paired {
            paired_beaming(node, false).map_err(|issue| issue.at(measure))
        } else {
            Ok(None)
        };
        let mut bar_losses = BTreeSet::new();
        let master_bar = read_master_bar(
            node,
            measure,
            identified,
            paired,
            if mixed { &mut bar_losses } else { &mut losses },
            review,
        )
        .map_err(|issue| located(issue, measure))?;
        for message in bar_losses {
            master_losses.entry(message).or_insert(measure);
        }
        let beaming = if candidate {
            annotations::padded_rule(node, master_bar.meter)
        } else {
            beaming?.map(|rule| (rule.base, rule.groups))
        };
        if paired && (master_bar.minor || master_bar.repeat_start || master_bar.repeat_count != 0) {
            return Err(problem(
                "gpVoice",
                "Paired GP guitars need a regular major-key timeline without repeats.",
            )
            .at(measure));
        }
        if mixed {
            check_mixed_master(node, &master_bar, measure)?;
        }
        let blank = staff_bars[0].voice.is_none();
        if blank && !plain_master_fields(node)? {
            return Err(problem(
                "gpProfile",
                "A blank GP measure carries controls outside the ordinary master bar profile.",
            )
            .at(measure));
        }
        let mut bar_length = None;
        for (part, (track, staff_bar)) in tracks.iter_mut().zip(staff_bars).enumerate() {
            let location = Location {
                part: part as u16 + 1,
                staff: 1,
                ..measure
            };
            let beats = event_reader
                .read(&staff_bar, track, location, 1)
                .map_err(|issue| located(issue, location))?;
            let second_voice = if staff_bar.second_voice.is_some() {
                event_reader
                    .read(&staff_bar, track, location, 2)
                    .map_err(|issue| located(issue, location))?
            } else {
                Vec::new()
            };
            if paired {
                let lanes = [(1, beats.as_slice()), (2, second_voice.as_slice())];
                if !mixed {
                    for (voice, lane) in lanes {
                        check_single_pair_beats(lane, Location { voice, ..location })?;
                    }
                }
                if !empty_lists.is_empty() {
                    let voices = [staff_bar.voice, staff_bar.second_voice];
                    for (voice, node) in (1..).zip(voices.into_iter().flatten()) {
                        if let Some(index) =
                            refs(node, "Beats")?.position(|id| empty_lists.contains(id))
                        {
                            return Err(problem(
                                "gpVoice",
                                "A written rest must omit the Notes element. An empty note list is ambiguous.",
                            )
                            .at(Location {
                                voice,
                                element: index as u32 + 1,
                                ..location
                            }));
                        }
                    }
                }
                if mixed {
                    check_mixed_lane(
                        &beats,
                        master_bar.meter,
                        Location {
                            voice: 1,
                            ..location
                        },
                    )?;
                    if staff_bar.second_voice.is_some() {
                        check_mixed_lane(
                            &second_voice,
                            master_bar.meter,
                            Location {
                                voice: 2,
                                ..location
                            },
                        )?;
                    }
                }
                if beats
                    .iter()
                    .chain(&second_voice)
                    .all(|beat| beat.notes.is_empty())
                {
                    if !mixed {
                        for (voice, lane) in lanes {
                            if let Err(issue) = complete_bar(lane, master_bar.meter, false) {
                                return Err(issue.at(Location { voice, ..location }));
                            }
                        }
                    }
                    return Err(problem(
                        "gpVoice",
                        if format == SourceFormat::Gp7 {
                            "This paired GP7 bar needs a sounding note in at least one voice."
                        } else {
                            "This paired GP8 bar needs a sounding note in at least one voice."
                        },
                    )
                    .at(location));
                }
            }
            if blank && !sounded[part] {
                return Err(references::missing_first_voice().at(location));
            }
            if !blank && !mixed && (multipart || graph.blank_start.is_some()) {
                let length = complete_bar(&beats, master_bar.meter, pickup && index == 0)
                    .map_err(|issue| issue.at(location))?;
                if bar_length
                    .replace(length)
                    .is_some_and(|previous| previous != length)
                {
                    return Err(problem(
                        "gpPickup",
                        "All GP guitars need the same written pickup length.",
                    )
                    .at(location));
                }
            }
            sounded[part] |= beats.iter().any(|beat| !beat.notes.is_empty());
            track.guitar.has_unchecked_minor_key |= master_bar.unchecked_minor_key;
            track.guitar.bars.push(Bar {
                meter: master_bar.meter,
                key: master_bar.key,
                minor: master_bar.minor,
                repeat_start: master_bar.repeat_start,
                repeat_count: master_bar.repeat_count,
                blank,
                beats,
                second_voice,
                beaming: beaming.clone(),
                tempos: tempos.clone(),
            });
        }
    }

    if ties::declarations(root, explicit_modern_version) != event_reader.tied_definitions() {
        return Err(ties::source_error(
            "A GP tie declaration is misplaced or has no written occurrence.",
            Location::default(),
        ));
    }
    let transition_declarations = transition_source::declarations(root);
    let transitions_match = transition_declarations == event_reader.transition_slots();
    let pick_declarations = if format == SourceFormat::Gp7 {
        declarations_named(root, &["PickStroke"])
    } else {
        0
    };
    // The graph caches each reached definition once, before expanding uses.
    let pick_slots = graph
        .beats
        .values()
        .filter(|beat| beat.pick_stroke.is_some())
        .count();
    let picks_match = pick_declarations == pick_slots;
    let text_declarations = if format == SourceFormat::Gp7 {
        declarations_named(root, &["FreeText"])
    } else {
        0
    };
    let mut unresolved_text = text_declarations != 0;
    if let [track] = &mut *tracks {
        let text_slots = track
            .checked_beats
            .values()
            .filter(|beat| beat.beat_text.is_some())
            .count();
        unresolved_text &= text_slots != text_declarations;
        track.guitar.text_declarations = text_declarations;
        track.guitar.exact_beat_text_declarations = text_slots != 0 && !unresolved_text;
        track.guitar.exact_pick_declarations = pick_slots != 0 && picks_match;
        // Pick qualification can remove both of its generic beat losses.
        // An unowned FreeText elsewhere in the source must keep it in review.
        track.guitar.pick_eligible_fields &= text_declarations == 0;
        track.guitar.has_competing_pick_techniques = transition_declarations != 0;
        track.guitar.annotation_fields &= pick_declarations == 0;
        track.guitar.exact_transition_declarations =
            transition_declarations != 0 && transitions_match;
        if matches!(format, SourceFormat::Gp6 | SourceFormat::Gp7) {
            let vibrato_slots = event_reader.note_vibrato_definitions()
                + track
                    .checked_beats
                    .values()
                    .filter(|beat| beat.vibrato.width().is_some())
                    .count();
            let vibrato_declarations = vibrato::declarations(root);
            let vibrato_matches = vibrato_slots == vibrato_declarations;
            track.guitar.has_competing_pick_techniques |= vibrato_declarations != 0;
            track.guitar.exact_vibrato_declarations = vibrato_slots != 0 && vibrato_matches;
            if format == SourceFormat::Gp7 {
                // A missing feature still needs matching zero counts before
                // the other feature can be restored.
                track.guitar.exact_transition_declarations &= vibrato_matches;
                track.guitar.exact_vibrato_declarations &= transitions_match;
            }
        }
    }
    if transition_declarations != 0
        && !transitions_match
        && losses.is_empty()
        && review.losses.is_empty()
        && tracks
            .iter()
            .all(|track| track.losses.is_empty() && track.guitar.review.losses.is_empty())
    {
        review.losses.push(problem(
            "gpTransitionDeclaration",
            "A GP transition declaration is misplaced or has no written occurrence.",
        ));
    }
    let bend_declarations = bends::source::declarations(root);
    if bend_declarations != 0 {
        let exact = bend_declarations == event_reader.bend_declarations()
            && !bends::source::competing_declarations(root);
        if let [track] = tracks {
            track.guitar.exact_bend_declarations = exact;
            track.guitar.has_competing_pick_techniques = true;
        }
        let mut has_bend_loss = false;
        for (index, track) in tracks.iter_mut().enumerate() {
            let guitar = &mut track.guitar;
            if let Some(issue) = guitar
                .review
                .losses
                .iter_mut()
                .find(|issue| issue.code == bends::LOSS)
            {
                has_bend_loss = true;
                if let Some(location) =
                    bends::source::first_invalid_occurrence(&guitar.bars, index as u16 + 1)
                {
                    issue.location = Some(location);
                }
            }
        }
        if !has_bend_loss {
            review.losses.push(problem(
                bends::LOSS,
                "A GP bend declaration is misplaced or has no written occurrence.",
            ));
        }
    }
    for message in losses {
        if message == MASTER_FIELDS_LOSS && candidate && tracks[0].guitar.has_padded_grid() {
            tracks[0]
                .guitar
                .padded_beaming_loss_indices
                .push(review.losses.len());
        }
        review.losses.push(problem("gpProfile", message));
    }
    review.losses.extend(
        master_losses
            .into_iter()
            .map(|(message, location)| problem("gpProfile", message).at(location)),
    );
    Ok((pick_declarations != 0 && !picks_match, unresolved_text))
}

fn check_mixed_master(node: &Node, bar: &MasterBar, location: Location) -> Result<(), Issue> {
    if !plain_master_fields(node)? {
        return Err(problem(
            "gpProfile",
            "Paired GP guitars need plain master-bar meter and key fields.",
        )
        .at(location));
    }
    KeySignature::new(bar.key).map_err(|error| problem("gpKey", error.to_string()).at(location))?;
    let length = TimeSignature::new(bar.meter[0], bar.meter[1])
        .map_err(|error| problem("gpMeter", error.to_string()).at(location))?
        .nominal_length()
        .value();
    if !editor_measure_length(length) || pair::ticks(length).is_none() {
        return Err(problem(
            "gpMeter",
            "Paired GP guitars need a bar length within 32 quarter notes on the exact GP tick grid.",
        ).at(location));
    }
    Ok(())
}

fn plain_paired_beat(beat: &Beat) -> bool {
    beat.rhythm.tuplet.is_none()
        && beat.notes.len() <= 1
        && beat.notes.iter().all(plain_paired_tone)
}

fn plain_paired_tone(note: &Note) -> bool {
    note.mark.is_none()
        && !note.tie.is_present()
        && note.concert.is_some()
        && note.written.is_some()
}

pub(super) fn plain_paired_chord(beat: &Beat) -> bool {
    beat.notes.len() == 2
        && beat.plain_quarter
        && beat.simple_rhythm
        && beat.notes.iter().all(plain_paired_tone)
}

const PAIRED_DYNAMIC_REQUIRED: &str =
    "Paired GP guitars need a written dynamic on every note and rest.";

fn check_pair_note_mark(note: &Note, location: Location) -> Result<(), Issue> {
    if let Some(mark) = note.mark {
        let (code, name) = mark.diagnostic();
        return Err(
            problem(code, format!("Paired GP guitars cannot use {name} marks.")).at(location),
        );
    }
    if note.tie.is_present() {
        return Err(ties::source_error(
            "Paired GP guitars cannot use written ties.",
            location,
        ));
    }
    Ok(())
}

fn check_single_pair_beats(lane: &[Beat], location: Location) -> Result<(), Issue> {
    for (index, beat) in lane.iter().enumerate() {
        let location = Location {
            element: index as u32 + 1,
            ..location
        };
        if beat.notes.len() > 1 {
            return Err(problem(
                "gpVoice",
                "A single paired GP guitar needs one ordinary tone or a written rest per beat.",
            )
            .at(location));
        }
        if let [note] = beat.notes.as_slice() {
            check_pair_note_mark(note, location)?;
            if note.concert.is_none() || note.written.is_none() {
                return Err(problem(
                    "gpPitch",
                    "Paired GP guitars need explicit concert and written spelling.",
                )
                .at(location));
            }
        }
        if beat.rhythm.tuplet.is_some() {
            return Err(problem("gpRhythm", "Paired GP guitars cannot use tuplets.").at(location));
        }
        if beat.dynamic.is_none() {
            return Err(problem("gpDynamic", PAIRED_DYNAMIC_REQUIRED).at(location));
        }
    }
    Ok(())
}

fn check_mixed_lane(lane: &[Beat], meter: [u8; 2], location: Location) -> Result<(), Issue> {
    for (index, beat) in lane.iter().enumerate() {
        let beat_location = Location {
            element: index as u32 + 1,
            ..location
        };
        for note in beat.notes.iter().filter(|_| beat.notes.len() <= 2) {
            check_pair_note_mark(note, beat_location)?;
        }
        if !plain_paired_beat(beat) && !plain_paired_chord(beat) {
            return Err(problem(
                "gpVoice",
                "Paired GP guitars need a written rest, one unmarked tone or two ordinary tones on a quarter, with explicit spelling.",
            ).at(beat_location));
        }
        if beat.dynamic.is_none() {
            return Err(problem("gpDynamic", PAIRED_DYNAMIC_REQUIRED).at(beat_location));
        }
        let (value, _) = beat
            .rhythm
            .written_value()
            .map_err(|issue| issue.at(beat_location))?;
        if !editable_written_value(value) || pair::ticks(value.length().value()).is_none() {
            return Err(problem(
                "gpRhythm",
                "A paired GP written value must fit the exact GP tick grid.",
            )
            .at(beat_location));
        }
    }
    complete_bar(lane, meter, false)
        .map(|_| ())
        .map_err(|issue| issue.at(location))
}

struct BeamingRule {
    base: u8,
    groups: Vec<u8>,
    padded: bool,
}

fn paired_beaming(node: &Node, strict: bool) -> Result<Option<BeamingRule>, Issue> {
    let invalid = || {
        problem(
            "gpPairBeaming",
            "Paired GP beaming needs one explicit base, ordered positive groups and only trailing zero padding.",
        )
    };
    let Some(container) = optional(node, "XProperties").map_err(|_| invalid())? else {
        return Ok(None);
    };
    let [base, groups @ ..] = container.children.as_slice() else {
        return Err(invalid());
    };
    if container.has_attributes()
        || !container.text().is_empty()
        || strict && container.has_marked_text()
        || groups.is_empty()
        || groups.len() > 32
    {
        return Err(invalid());
    }
    let read = |property: &Node, id: u32| {
        let [value] = property.children.as_slice() else {
            return Err(invalid());
        };
        if property.name != "XProperty"
            || !property.has_only_attribute("id")
            || property.attribute("id") != Some(id.to_string().as_str())
            || property.has_normalized_attribute()
            || !property.text().is_empty()
            || value.name != "Int"
            || !plain_field(value)
            || value.has_marked_text()
            || strict
                && (property.has_marked_text() || value.verbatim_scalar() != Some(value.text()))
        {
            return Err(invalid());
        }
        let text = value.text();
        let number = text.parse::<u8>().map_err(|_| invalid())?;
        if number.to_string() != text {
            return Err(invalid());
        }
        Ok(number)
    };
    let base = read(base, 1124139010)?;
    if !matches!(base, 1 | 2 | 4 | 8 | 16 | 32 | 64 | 128) {
        return Err(invalid());
    }
    let mut prefix = Vec::new();
    let mut padding = false;
    for (index, item) in groups.iter().enumerate() {
        let size = read(item, 1124139264 + index as u32)?;
        if size == 0 {
            padding = true;
        } else if padding {
            return Err(invalid());
        } else {
            prefix.push(size);
        }
    }
    if prefix.is_empty() {
        return Err(invalid());
    }
    Ok(Some(BeamingRule {
        base,
        groups: prefix,
        padded: padding,
    }))
}

fn plain_master_fields(node: &Node) -> Result<bool, Issue> {
    let time = required(node, "Time")?;
    let key = required(node, "Key")?;
    Ok(!node.has_attributes()
        && node.text().is_empty()
        && plain_field(time)
        && plain_container(key, &["AccidentalCount", "Mode", "TransposeAs"]))
}

pub(super) fn complete_bar(
    beats: &[Beat],
    meter: [u8; 2],
    pickup: bool,
) -> Result<Rational, Issue> {
    let length = TimeSignature::new(meter[0], meter[1])
        .map_err(|error| problem("gpMeter", error.to_string()))?
        .nominal_length()
        .value();
    let total = beats.iter().try_fold(Rational::ZERO, |total, beat| {
        let (value, _) = beat.rhythm.written_value()?;
        total.checked_add(value.length().value()).ok_or_else(|| {
            problem(
                "gpRhythm",
                "The GP bar duration exceeds exact rational limits.",
            )
        })
    })?;
    if total > length {
        return Err(problem(
            "gpBarOverflow",
            "GP notes and rests extend beyond the end of their bar.",
        ));
    }
    if !pickup && total != length || total == Rational::ZERO {
        return Err(problem(
            "gpEmptyBeat",
            "GP notes and rests must account for the entire written bar.",
        ));
    }
    Ok(total)
}

fn located(issue: Issue, location: Location) -> Issue {
    if issue.location.is_some() {
        issue
    } else {
        issue.at(location)
    }
}

const MASTER_FIELDS_LOSS: &str =
    "GP bar markings or navigation beyond ordinary repeats are outside the editable profile.";

struct MasterBar {
    meter: [u8; 2],
    key: i8,
    minor: bool,
    unchecked_minor_key: bool,
    repeat_start: bool,
    repeat_count: u8,
}

fn read_master_bar(
    node: &Node,
    bar_location: Location,
    identified: bool,
    paired_beaming_checked: bool,
    losses: &mut BTreeSet<&'static str>,
    review: &mut Review,
) -> Result<MasterBar, Issue> {
    if node.name != "MasterBar" {
        return Err(problem(
            "gpBars",
            "The GP master bar list has an unexpected entry.",
        ));
    }
    extras_with(
        node,
        &["Key", "Time", "Bars", "Repeat"],
        losses,
        MASTER_FIELDS_LOSS,
        |field| {
            if paired_beaming_checked && field.name == "XProperties" {
                omit_bar_layout(review, bar_location);
                true
            } else {
                layout_metadata(field, identified, BarLayer::Master, review, bar_location)
            }
        },
    );
    let time = required(node, "Time")?
        .text()
        .split_once('/')
        .ok_or_else(|| problem("gpMeter", "A GP bar has an invalid time signature."))?;
    let meter = [time.0.parse::<u8>(), time.1.parse::<u8>()];
    let [Ok(numerator), Ok(denominator)] = meter else {
        return Err(problem(
            "gpMeter",
            "A GP bar has an invalid time signature.",
        ));
    };
    let key = required(node, "Key")?;
    let mode = required(key, "Mode")?;
    let minor = match mode.text() {
        "Major" | "major" => false,
        "Minor" | "minor" => true,
        _ => {
            return Err(problem(
                "gpKey",
                "A GP bar does not declare a supported key mode.",
            ));
        }
    };
    if identified {
        extras_with(
            key,
            &["AccidentalCount", "Mode"],
            losses,
            "GP key settings change accidentals outside the editable profile.",
            |field| {
                let display = field.name == "TransposeAs"
                    && plain_field(field)
                    && matches!(field.text(), "Sharps" | "Flats");
                if display {
                    modern::omit(
                        review,
                        "gpKeyDisplay",
                        "The editor leaves the source preference for drawing a transposed key signature behind.",
                        bar_location,
                    );
                }
                display
            },
        );
        let _ = optional(key, "TransposeAs")?;
    }
    let unchecked_minor_key = minor
        && (!plain_container(key, &["AccidentalCount", "Mode", "TransposeAs"])
            || mode.has_marked_text()
            || key
                .child("AccidentalCount")
                .is_some_and(Node::has_marked_text));
    let key = integer(key, "AccidentalCount")?;
    let (repeat_start, repeat_count) = repeat(node)?;
    Ok(MasterBar {
        meter: [numerator, denominator],
        key,
        minor,
        unchecked_minor_key,
        repeat_start,
        repeat_count,
    })
}

pub(super) fn plain_field(node: &Node) -> bool {
    node.children.is_empty() && !node.has_attributes()
}

fn repeat(bar: &Node) -> Result<(bool, u8), Issue> {
    let Some(node) = optional(bar, "Repeat")? else {
        return Ok((false, 0));
    };
    let flag = |name| match node.attribute(name) {
        Some("true") => Ok(true),
        Some("false") | None => Ok(false),
        _ => Err(problem(
            "gpRepeat",
            "The GP repeat needs an explicit start or end flag.",
        )),
    };
    let start = flag("start")?;
    let end = flag("end")?;
    if !start && !end || (!end && node.attribute("count").is_some()) {
        return Err(problem(
            "gpRepeat",
            "The GP repeat start, end and count disagree.",
        ));
    }
    let count = if end {
        node.attribute("count")
            .and_then(|count| count.parse::<u8>().ok())
            .filter(|count| *count >= 2)
            .ok_or_else(|| {
                problem(
                    "gpRepeat",
                    "A GP repeat end needs an explicit bounded repeat count.",
                )
            })?
    } else {
        0
    };
    Ok((start, count))
}

fn tempos(
    master: &Node,
    count: usize,
    losses: &mut BTreeSet<&'static str>,
    review: &mut Review,
    identified: bool,
    paired: bool,
) -> Result<Vec<Vec<Tempo>>, Issue> {
    let mut result: Vec<Vec<Tempo>> = (0..count).map(|_| Vec::new()).collect();
    let Some(automations) = optional(master, "Automations")? else {
        return Ok(result);
    };
    let plain_automations = !automations.has_attributes() && automations.text().is_empty();
    if identified && !plain_automations {
        losses.insert("GP master automation carries unsupported controls.");
    }
    let mut previous = None;
    let mut paired_exclusion = None;
    for node in &automations.children {
        if node.name != "Automation" || required(node, "Type")?.text() != "Tempo" {
            losses.insert("Non-tempo GP master automation is outside the notation profile.");
            continue;
        }
        let linear = optional(node, "Linear")?;
        if linear.is_some_and(|item| item.text() != "false") {
            losses.insert("A GP tempo ramp has no equivalent step-tempo envelope.");
        }
        let presentation = optional(node, "Text")?;
        let visibility = optional(node, "Visible")?;
        let plain_tempo = identified
            && plain_container(
                node,
                &[
                    "Type", "Linear", "Bar", "Position", "Value", "Text", "Visible",
                ],
            );
        if identified && !plain_tempo {
            losses.insert("A GP tempo automation carries unsupported controls.");
        }
        if !identified
            && (presentation.is_some_and(|item| !item.text().is_empty())
                || visibility.is_some_and(|item| item.text() != "true"))
            || identified && visibility.is_some_and(|item| !matches!(item.text(), "false" | "true"))
        {
            losses
                .insert("GP tempo text and visibility settings are outside the notation profile.");
        }
        let bar = integer::<usize>(node, "Bar")?;
        let Some(current) = result.get_mut(bar) else {
            return Err(problem(
                "gpTempo",
                "A GP tempo refers to a nonexistent bar.",
            ));
        };
        let location = Location {
            measure: bar as u16 + 1,
            ..Location::default()
        };
        if identified
            && (presentation.is_some_and(|field| !field.text().is_empty())
                || visibility.is_some_and(|field| field.text() == "false"))
        {
            modern::omit(
                review,
                "gpTempoLabel",
                "The editor leaves the original tempo label and any hidden-mark setting behind.",
                location,
            );
        }
        let position = decimal_ratio(required(node, "Position")?.text())
            .map_err(|issue| issue.at(location))?;
        let mut value = refs(node, "Value")?;
        let bpm = value
            .next()
            .and_then(|bpm| bpm.parse::<u16>().ok())
            .ok_or_else(|| problem("gpTempo", "GP tempo must have a whole quarter-note rate."))?;
        let unit = value.next();
        let extra = value.next().is_some();
        let quarter = unit == Some("2") && !extra;
        if !quarter {
            if paired
                && !extra
                && bpm > 0
                && matches!(unit, Some("1" | "3" | "4" | "5"))
                && plain_automations
                && plain_tempo
                && linear.is_none_or(|field| matches!(field.text(), "true" | "false"))
                && visibility.is_none_or(|field| matches!(field.text(), "true" | "false"))
            {
                paired_exclusion.get_or_insert(location);
            } else {
                return Err(problem(
                    "gpTempo",
                    "Only explicit quarter-note GP tempo units are supported.",
                ));
            }
        }
        let point = (bar, position);
        if previous == Some(point) {
            return Err(problem(
                "gpTempo",
                "Multiple source tempos share one GP bar position.",
            )
            .at(location));
        }
        if previous.is_some_and(|last| last > point) {
            return Err(problem(
                "gpTempoOrder",
                "Source tempos must be in chronological order.",
            )
            .at(location));
        }
        previous = Some(point);
        if quarter {
            current.push(Tempo {
                ratio: position,
                bpm,
            });
        }
    }
    if let Some(location) = paired_exclusion {
        return Err(problem(
            "gpTempo",
            "Paired GP guitars need one opening tempo in quarter notes.",
        )
        .at(location));
    }
    Ok(result)
}

fn opening_tempo<'a>(
    mut marks: impl Iterator<Item = (usize, &'a Tempo)>,
) -> Result<Option<u16>, Issue> {
    let Some((bar, first)) = marks.next() else {
        return Ok(None);
    };
    let (bar, message) = if let Some((bar, _)) = marks.next() {
        (
            bar,
            "The GP score has an additional tempo mark. Editing requires one constant opening tempo.",
        )
    } else if bar != 0 || first.ratio != Rational::ZERO {
        (
            bar,
            "The GP tempo mark must be at the start of the first bar for editing.",
        )
    } else {
        return Ok(Some(first.bpm));
    };
    Err(problem("gpTempo", message).at(Location {
        measure: bar as u16 + 1,
        ..Location::default()
    }))
}

pub(super) fn decimal_ratio(text: &str) -> Result<Rational, Issue> {
    let (integer, fraction) = text.split_once('.').unwrap_or((text, ""));
    if integer != "0" || fraction.len() > 8 || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(problem(
            "gpTempoPosition",
            "A GP tempo position must be within its bar and have at most eight decimal places.",
        ));
    }
    let numerator = if fraction.is_empty() {
        0
    } else {
        fraction
            .parse::<i64>()
            .map_err(|_| problem("gpTempoPosition", "Invalid GP tempo position."))?
    };
    Rational::new(numerator, 10u64.pow(fraction.len() as u32))
        .map_err(|error| problem("gpTempoPosition", error.to_string()))
}

fn extras(node: &Node, names: &[&str], losses: &mut BTreeSet<&'static str>, reason: &'static str) {
    extras_with(node, names, losses, reason, |_| false);
}

fn extras_with(
    node: &Node,
    names: &[&str],
    losses: &mut BTreeSet<&'static str>,
    reason: &'static str,
    mut recognized: impl FnMut(&Node) -> bool,
) {
    for child in &node.children {
        if !names.contains(&child.name.as_str()) && !recognized(child) {
            losses.insert(reason);
        }
    }
}

fn plain_container(node: &Node, names: &[&str]) -> bool {
    let mut seen = BTreeSet::new();
    !node.has_attributes()
        && node.text().is_empty()
        && node.children.iter().all(|field| {
            plain_field(field)
                && names.contains(&field.name.as_str())
                && seen.insert(field.name.as_str())
        })
}

fn plain_property(node: &Node, name: &str) -> bool {
    node.text().is_empty()
        && matches!(node.children.as_slice(), [field] if field.name == name && plain_field(field))
}

fn layout_metadata(
    node: &Node,
    identified: bool,
    layer: BarLayer,
    review: &mut Review,
    location: Location,
) -> bool {
    if !identified || !modern::bar_property(node, layer) {
        return false;
    }
    omit_bar_layout(review, location);
    true
}

fn omit_bar_layout(review: &mut Review, location: Location) {
    modern::omit(
        review,
        "gpBarLayout",
        "The editor leaves source scale, beaming and stem layout behind.",
        location,
    );
}

pub(super) fn by_id<'a>(
    parent: &'a Node,
    name: &str,
) -> Result<BTreeMap<&'a str, &'a Node>, Issue> {
    if parent.has_attributes() || !parent.text().is_empty() {
        return Err(problem(
            "gpStructure",
            "A GP definition list must contain only source records.",
        ));
    }
    let mut map = BTreeMap::new();
    for node in &parent.children {
        let id = node
            .attribute("id")
            .filter(|id| {
                id.bytes().all(|byte| byte.is_ascii_digit())
                    && id.parse::<u32>().is_ok()
                    && (id.len() == 1 || !id.starts_with('0'))
            })
            .ok_or_else(|| {
                problem(
                    "gpIdentity",
                    "A GP record is missing a bounded numeric source ID.",
                )
            })?;
        if node.name != name || map.insert(id, node).is_some() {
            return Err(problem(
                "gpIdentity",
                "Unexpected or duplicate GP record identity.",
            ));
        }
    }
    Ok(map)
}

fn lookup<'a>(ids: &BTreeMap<&str, &'a Node>, id: &str) -> Result<&'a Node, Issue> {
    ids.get(id).copied().ok_or_else(|| {
        problem(
            "gpReference",
            "A GP source reference has no corresponding record.",
        )
    })
}

fn refs<'a>(node: &'a Node, name: &str) -> Result<std::str::SplitWhitespace<'a>, Issue> {
    reference_list(required(node, name)?)
}

fn reference_list(field: &Node) -> Result<std::str::SplitWhitespace<'_>, Issue> {
    if !plain_field(field) {
        return Err(problem(
            "gpReference",
            "GP references need a plain list of source IDs.",
        ));
    }
    Ok(field.text().split_whitespace())
}

fn integer<T: std::str::FromStr>(node: &Node, name: &str) -> Result<T, Issue> {
    required(node, name)?.text().parse().map_err(|_| {
        problem(
            "gpNumber",
            format!("A GPIF {name} field has an invalid number."),
        )
    })
}

fn property<'a>(node: &'a Node, name: &str) -> Result<Option<&'a Node>, Issue> {
    unique(
        node.children
            .iter()
            .filter(|item| item.name == "Property" && item.attribute("name") == Some(name)),
    )
}

pub(super) fn optional<'a>(node: &'a Node, name: &str) -> Result<Option<&'a Node>, Issue> {
    unique(node.children.iter().filter(|item| item.name == name))
}

fn required<'a>(node: &'a Node, name: &str) -> Result<&'a Node, Issue> {
    optional(node, name)?.ok_or_else(|| {
        problem(
            "gpStructure",
            format!("The GPIF is missing a required {name} field."),
        )
    })
}

fn unique<'a>(mut items: impl Iterator<Item = &'a Node>) -> Result<Option<&'a Node>, Issue> {
    let first = items.next();
    if items.next().is_some() {
        return Err(problem(
            "gpStructure",
            "A GPIF record repeats a unique field.",
        ));
    }
    Ok(first)
}

#[cfg(test)]
mod tests;
