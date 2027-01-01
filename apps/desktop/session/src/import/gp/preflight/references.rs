//! Check the ordered source graph before expanding any beat or note occurrences.

use super::*;

struct Definitions<'a> {
    beats: BTreeMap<&'a str, &'a Node>,
    notes: BTreeMap<&'a str, &'a Node>,
    rhythms: BTreeMap<&'a str, &'a Node>,
    bars: BTreeMap<&'a str, &'a Node>,
    voices: BTreeMap<&'a str, &'a Node>,
}

pub(super) struct StaffBar<'a> {
    pub node: &'a Node,
    pub voice: Option<&'a Node>,
    pub second_voice: Option<&'a Node>,
}

pub(super) struct BeatSource<'a> {
    pub node: &'a Node,
    pub rhythm: (&'a str, &'a Node),
    pub notes: Vec<(&'a str, &'a Node)>,
    pub pick_stroke: Option<PickStroke>,
    explicit_dynamic: bool,
}

pub(super) struct Graph<'a> {
    pub beats: BTreeMap<&'a str, BeatSource<'a>>,
    pub measures: Vec<Vec<StaffBar<'a>>>,
    pub has_orphans: bool,
    pub blank_start: Option<Location>,
    pub paired: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pairing {
    Single,
    Eligible,
    Required,
}

impl<'a> Graph<'a> {
    pub fn read(
        root: &'a Node,
        master_bars: &'a [Node],
        track_count: usize,
        allow_blank_suffix: bool,
        allow_pair: bool,
        check_pick_stroke: bool,
        mixed_out: &mut bool,
    ) -> Result<Self, Issue> {
        let definitions = Definitions {
            bars: by_id(required(root, "Bars")?, "Bar")?,
            voices: by_id(required(root, "Voices")?, "Voice")?,
            beats: by_id(required(root, "Beats")?, "Beat")?,
            notes: by_id(required(root, "Notes")?, "Note")?,
            rhythms: by_id(required(root, "Rhythms")?, "Rhythm")?,
        };
        let multipart = track_count > 1;
        // Look only at the bounded opening row to select diagnostic and budget
        // policy. The main walk still checks every reference and its owner.
        let mixed = multipart
            && allow_pair
            && master_bars.first().is_some_and(|bar| {
                refs(bar, "Bars").is_ok_and(|ids| {
                    ids.take(track_count).any(|id| {
                        definitions.bars.get(id).is_some_and(|bar| {
                            refs(bar, "Voices").is_ok_and(|mut ids| {
                                ids.next().is_some_and(|id| id != "-1")
                                    && ids.next().is_some_and(|id| id != "-1")
                            })
                        })
                    })
                })
            });
        *mixed_out = mixed;
        let mut used = Reachability {
            mixed: mixed.then(MixedLimits::default),
            check_pick_stroke,
            ..Reachability::default()
        };
        let mut measures = Vec::with_capacity(master_bars.len());
        let mut blank_start = None;
        let initial = if allow_pair {
            Pairing::Eligible
        } else {
            Pairing::Single
        };
        let mut pairing = vec![initial; track_count];
        let mut paired = false;
        for (measure, master_bar) in master_bars.iter().enumerate() {
            if master_bar.name != "MasterBar" {
                return Err(problem(
                    "gpBars",
                    "The GP master bar list has an unexpected entry.",
                ));
            }
            let location = Location {
                measure: measure as u16 + 1,
                ..Location::default()
            };
            let bar_ids = refs(master_bar, "Bars").map_err(|issue| issue.at(location))?;
            let mut measure = Vec::with_capacity(track_count);
            for (index, id) in bar_ids.enumerate() {
                if index == track_count {
                    return Err(bar_count().at(location));
                }
                let location = Location {
                    part: index as u16 + 1,
                    staff: 1,
                    ..location
                };
                let bar = used.read_bar(
                    &definitions,
                    id,
                    location,
                    multipart,
                    allow_blank_suffix && !mixed && location.measure > 1,
                    pairing[index],
                )?;
                if location.measure == 1 {
                    pairing[index] = if bar.second_voice.is_some() {
                        paired = true;
                        Pairing::Required
                    } else {
                        Pairing::Single
                    };
                }
                measure.push(bar);
            }
            if measure.len() != track_count {
                let location = Location {
                    part: measure.len() as u16 + 1,
                    staff: 1,
                    ..location
                };
                return Err(bar_count().at(location));
            }
            if !mixed {
                let first_blank = measure.iter().position(|bar| bar.voice.is_none());
                match (blank_start, first_blank) {
                    (Some(first), None) => return Err(missing_first_voice().at(first)),
                    (_, Some(part)) => {
                        let first = Location {
                            part: part as u16 + 1,
                            staff: 1,
                            ..location
                        };
                        if part != 0 || measure.iter().any(|bar| bar.voice.is_some()) {
                            return Err(missing_first_voice().at(blank_start.unwrap_or(first)));
                        }
                        blank_start.get_or_insert(first);
                    }
                    (None, None) => {}
                }
            }
            measures.push(measure);
        }
        // Check authored references and ownership first. A missing slot can
        // itself orphan a definition, so its profile issue precedes orphans.
        if let Some(issue) = used.profile_issue {
            return Err(issue);
        }
        let has_orphans = used.bars.len() != definitions.bars.len()
            || used.voices.len() != definitions.voices.len()
            || used.beats.len() != definitions.beats.len()
            || used.notes.len() != definitions.notes.len()
            || used.rhythms.len() != definitions.rhythms.len();
        // Unreachable definitions and malformed references remain earlier
        // failures than the stricter budgets of the qualified profile.
        if !has_orphans
            && let Some(limits) = used.mixed
            && let Some(issue) = limits.exceeded
        {
            return Err(issue);
        }
        Ok(Self {
            beats: used.beats,
            measures,
            has_orphans,
            blank_start,
            paired,
        })
    }
}

fn bar_count() -> Issue {
    problem(
        "gpStructure",
        "A GP master bar needs exactly one staff bar for each declared track.",
    )
}

pub(super) fn missing_first_voice() -> Issue {
    problem(
        "gpVoice",
        "A GP staff bar has no first voice. Voice 1 needs explicit notes or rests.",
    )
}

#[derive(Default)]
struct Reachability<'a> {
    bars: BTreeSet<&'a str>,
    voices: BTreeSet<&'a str>,
    beats: BTreeMap<&'a str, BeatSource<'a>>,
    notes: BTreeSet<&'a str>,
    rhythms: BTreeSet<&'a str>,
    occurrences: usize,
    mixed: Option<MixedLimits>,
    profile_issue: Option<Issue>,
    check_pick_stroke: bool,
}

#[derive(Default)]
struct MixedLimits {
    written: usize,
    dynamics: [usize; GP_TRACK_LIMIT],
    exceeded: Option<Issue>,
}

impl MixedLimits {
    fn count(&mut self, beat: &BeatSource<'_>, location: Location) {
        if self.exceeded.is_none() {
            self.exceeded = self.check(beat, location).err();
        }
    }

    fn check(&mut self, beat: &BeatSource<'_>, location: Location) -> Result<(), Issue> {
        if location.element as usize > EDITABLE_EVENTS_PER_BAR {
            return Err(problem(
                "gpProjectionLimit",
                "A paired GP voice has too many written events in one bar.",
            )
            .at(location));
        }
        self.written = self
            .written
            .checked_add(1)
            .filter(|&written| written <= pair::WRITTEN_EVENT_LIMIT)
            .ok_or_else(|| {
                problem(
                    "gpProjectionLimit",
                    "The paired GP score expands to too many written events, including rests.",
                )
            })?;
        let dynamics = &mut self.dynamics[usize::from(location.part) - 1];
        // Each mark already consumes one of the checked written events.
        *dynamics += usize::from(beat.explicit_dynamic);
        if *dynamics > librecompose_project_core::Staff::MAX_DYNAMICS {
            return Err(problem(
                "gpProjectionLimit",
                "A paired GP staff has too many explicit dynamic marks.",
            )
            .at(location));
        }
        Ok(())
    }
}

impl<'a> Reachability<'a> {
    fn read_bar(
        &mut self,
        definitions: &Definitions<'a>,
        id: &'a str,
        location: Location,
        multipart: bool,
        allow_blank: bool,
        pairing: Pairing,
    ) -> Result<StaffBar<'a>, Issue> {
        let result = (|| {
            if !self.bars.insert(id) {
                return Err(problem(
                    "gpBarReuse",
                    "A GP staff bar is referenced more than once.",
                ));
            }
            let node = lookup(&definitions.bars, id)?;
            if self.mixed.is_some() {
                return self.read_mixed_bar(definitions, node, location, pairing);
            }
            let mut voices = refs(node, "Voices")?;
            let first = voices.next().filter(|id| *id != "-1");
            let Some(voice_id) = first else {
                if pairing == Pairing::Required {
                    return Err(missing_first_voice().at(Location {
                        voice: 1,
                        ..location
                    }));
                }
                if allow_blank && plain_blank_bar(node)? {
                    // The pinned reader emits one placeholder beat for this bar.
                    self.count_occurrences(1)?;
                    return Ok(StaffBar {
                        node,
                        voice: None,
                        second_voice: None,
                    });
                }
                return Err(missing_first_voice());
            };
            let second_id = voices.next().filter(|id| *id != "-1");
            let remaining_slots = voices.clone();
            let slot_shape = if second_id.is_some() {
                pairing != Pairing::Single && voices.eq(["-1", "-1"])
            } else {
                pairing != Pairing::Required && voices.all(|id| id == "-1")
            };
            if !slot_shape {
                let extra_slot = remaining_slots.into_iter().position(|id| id != "-1");
                return Err(match (pairing, second_id, extra_slot) {
                    (Pairing::Required, _, Some(slot))
                    | (Pairing::Eligible, Some(_), Some(slot)) => problem(
                        "gpVoice",
                        "Paired GP guitars use voice slots 1 and 2. The staff bar has an additional voice.",
                    )
                    .at(Location {
                        voice: u8::try_from(slot + 3).unwrap_or_default(),
                        ..location
                    }),
                    (Pairing::Required, None, None) => problem(
                        "gpVoice",
                        "The second voice of a paired GP guitar needs written notes or rests in every bar.",
                    )
                    .at(Location { voice: 2, ..location }),
                    (Pairing::Required | Pairing::Eligible, Some(_), None) => problem(
                        "gpVoice",
                        "A paired GP staff bar needs two occupied slots followed by two empty slots.",
                    ),
                    _ => additional_voice(),
                });
            }
            let paired = second_id.is_some();
            let voice = self.read_voice(definitions, voice_id, 1, location, multipart, paired)?;
            let second_voice = second_id
                .map(|id| self.read_voice(definitions, id, 2, location, multipart, paired))
                .transpose()?;
            Ok(StaffBar {
                node,
                voice: Some(voice),
                second_voice,
            })
        })();
        result.map_err(|issue| located(issue, location))
    }

    fn read_mixed_bar(
        &mut self,
        definitions: &Definitions<'a>,
        node: &'a Node,
        location: Location,
        pairing: Pairing,
    ) -> Result<StaffBar<'a>, Issue> {
        let mut slots = refs(node, "Voices")?;
        let first = slots.next().filter(|id| *id != "-1");
        let second = slots.next().filter(|id| *id != "-1");
        let paired = second.is_some();
        let at_slot = |voice| Location { voice, ..location };
        let occupied = |at| {
            problem(
                "gpVoice",
                "A GP guitar needs the same occupied Voice 1 or Voices 1 and 2 slots in every bar.",
            )
            .at(at)
        };
        let extras = slots.clone().enumerate().filter(|&(_, id)| id != "-1");
        let extra_slot = |index| at_slot(u8::try_from(index + 3).unwrap_or(0));
        if self.profile_issue.is_none() {
            self.profile_issue = if first.is_none() {
                Some(missing_first_voice().at(at_slot(1)))
            } else if (pairing == Pairing::Required && !paired)
                || (pairing == Pairing::Single && paired)
            {
                Some(occupied(at_slot(2)))
            } else if let Some((index, _)) = extras.clone().next() {
                Some(occupied(extra_slot(index)))
            } else if paired && !slots.eq(["-1", "-1"]) {
                Some(problem(
                    "gpVoice",
                    "A paired GP staff bar needs exactly four slots, ending in two inactive slots.",
                ).at(location))
            } else {
                None
            };
        }

        let voice = first
            .map(|id| self.read_voice(definitions, id, 1, location, true, paired))
            .transpose()?;
        let second_voice = second
            .map(|id| self.read_voice(definitions, id, 2, location, true, paired))
            .transpose()?;
        // Check the IDs of unsupported slots. Their contents are not lanes of
        // the profile and never enter the occurrence lists or reader input.
        for (index, id) in extras {
            lookup(&definitions.voices, id).map_err(|issue| issue.at(extra_slot(index)))?;
        }
        Ok(StaffBar {
            node,
            voice,
            second_voice,
        })
    }

    fn read_voice(
        &mut self,
        definitions: &Definitions<'a>,
        voice_id: &'a str,
        ordinal: u8,
        location: Location,
        multipart: bool,
        paired: bool,
    ) -> Result<&'a Node, Issue> {
        let voice_location = Location {
            voice: ordinal,
            ..location
        };
        if !self.voices.insert(voice_id) {
            if paired || self.mixed.is_some() {
                return Err(problem(
                    "gpVoice",
                    "A paired GP staff bar reuses a voice definition.",
                )
                .at(voice_location));
            }
            return Err(problem(
                "gpVoice",
                "A GP staff bar reuses the first voice of another staff bar.",
            ));
        }
        let locate = |issue| {
            if self.mixed.is_some() {
                located(issue, voice_location)
            } else {
                issue
            }
        };
        let voice = lookup(&definitions.voices, voice_id).map_err(locate)?;
        let mut beats = refs(voice, "Beats").map_err(locate)?.peekable();
        if (multipart || paired) && beats.peek().is_none() {
            if self.mixed.is_some() {
                self.profile_issue.get_or_insert_with(|| {
                    problem(
                        "gpEmptyBeat",
                        "A GP voice needs written notes or rests for each staff bar.",
                    )
                    .at(voice_location)
                });
                return Ok(voice);
            }
            if paired {
                return Err(problem(
                    "gpVoice",
                    "A paired GP voice needs written notes or rests in every bar.",
                )
                .at(voice_location));
            }
            return Err(locate(problem(
                "gpEmptyBeat",
                "A GP voice needs written notes or rests for each staff bar.",
            )));
        }
        for (index, id) in beats.enumerate() {
            let beat_location = Location {
                voice: ordinal,
                element: index as u32 + 1,
                ..location
            };
            self.read_beat(definitions, id)
                .map_err(|issue| issue.at(beat_location))?;
            if let Some(mixed) = &mut self.mixed {
                mixed.count(&self.beats[id], beat_location);
            }
        }
        Ok(voice)
    }

    fn read_beat(&mut self, definitions: &Definitions<'a>, id: &'a str) -> Result<(), Issue> {
        if let Some(notes) = self.beats.get(id).map(|beat| beat.notes.len()) {
            return self.count_occurrences(1 + notes);
        }
        self.count_occurrences(1)?;
        #[cfg(test)]
        tests::record_read(tests::DefinitionRead::BeatReferences);
        let beat = lookup(&definitions.beats, id)?;
        let reference = required(beat, "Rhythm")?;
        let rhythm = reference
            .attribute("ref")
            .filter(|_| {
                reference.has_only_attribute("ref")
                    && reference.text().is_empty()
                    && reference.children.is_empty()
            })
            .ok_or_else(|| problem("gpRhythm", "A GP beat is missing a plain rhythm reference."))?;
        let rhythm_node = lookup(&definitions.rhythms, rhythm)?;
        self.rhythms.insert(rhythm);
        let mut notes = Vec::new();
        if let Some(references) = optional(beat, "Notes")? {
            let mut chord = BTreeSet::new();
            for id in reference_list(references)? {
                self.count_occurrences(1)?;
                if !chord.insert(id) {
                    return Err(problem(
                        "gpNoteReuse",
                        "A GP note is referenced twice in one beat.",
                    ));
                }
                notes.push((id, lookup(&definitions.notes, id)?));
                self.notes.insert(id);
            }
        }
        self.beats.insert(
            id,
            BeatSource {
                node: beat,
                rhythm: (rhythm, rhythm_node),
                notes,
                pick_stroke: if self.check_pick_stroke {
                    pick_stroke(beat)
                } else {
                    None
                },
                explicit_dynamic: self.mixed.is_some() && beat.child("Dynamic").is_some(),
            },
        );
        Ok(())
    }

    fn count_occurrences(&mut self, count: usize) -> Result<(), Issue> {
        self.occurrences = self
            .occurrences
            .checked_add(count)
            .filter(|&total| total <= MAX_PROJECTION)
            .ok_or_else(|| {
                problem(
                    "gpProjectionLimit",
                    "The GP source expands to too many beats and notes.",
                )
            })?;
        Ok(())
    }
}

fn pick_stroke(beat: &Node) -> Option<PickStroke> {
    let properties = optional(beat, "Properties").ok()??;
    if properties.has_attributes() || properties.has_marked_text() || !properties.text().is_empty()
    {
        return None;
    }
    let mut declarations = properties
        .children
        .iter()
        .filter(|field| field.attribute("name") == Some("PickStroke"));
    let property = declarations.next()?;
    if declarations.next().is_some()
        || property.name != "Property"
        || !property.has_only_attribute("name")
        || property.has_normalized_attribute()
        || property.has_marked_text()
        || !plain_property(property, "Direction")
    {
        return None;
    }
    let direction = &property.children[0];
    if direction.has_marked_text() {
        return None;
    }
    match direction.text() {
        "Up" => Some(PickStroke::Up),
        "Down" => Some(PickStroke::Down),
        _ => None,
    }
}

pub(in crate::import::gp) fn additional_voice() -> Issue {
    problem(
        "gpVoice",
        "A GP staff bar has an additional voice. Editing requires one voice per staff bar.",
    )
}

fn plain_blank_bar(node: &Node) -> Result<bool, Issue> {
    Ok(node.has_only_attribute("id")
        && node.text().is_empty()
        && node.children.len() == 2
        && optional(node, "Clef")?.is_some_and(|clef| plain_field(clef) && clef.text() == "G2")
        && refs(node, "Voices")?.eq(["-1"; 4]))
}
