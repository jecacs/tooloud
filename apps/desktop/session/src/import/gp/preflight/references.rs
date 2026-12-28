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
}

pub(super) struct Graph<'a> {
    pub beats: BTreeMap<&'a str, BeatSource<'a>>,
    pub measures: Vec<Vec<StaffBar<'a>>>,
    pub has_orphans: bool,
    pub blank_start: Option<Location>,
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
    ) -> Result<Self, Issue> {
        let definitions = Definitions {
            bars: by_id(required(root, "Bars")?, "Bar")?,
            voices: by_id(required(root, "Voices")?, "Voice")?,
            beats: by_id(required(root, "Beats")?, "Beat")?,
            notes: by_id(required(root, "Notes")?, "Note")?,
            rhythms: by_id(required(root, "Rhythms")?, "Rhythm")?,
        };
        let mut used = Reachability::default();
        let mut measures = Vec::with_capacity(master_bars.len());
        let mut blank_start = None;
        let mut pairing = if allow_pair {
            Pairing::Eligible
        } else {
            Pairing::Single
        };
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
                    track_count > 1,
                    allow_blank_suffix && location.measure > 1,
                    pairing,
                )?;
                pairing = if bar.second_voice.is_some() {
                    Pairing::Required
                } else {
                    Pairing::Single
                };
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
            measures.push(measure);
        }
        let has_orphans = used.bars.len() != definitions.bars.len()
            || used.voices.len() != definitions.voices.len()
            || used.beats.len() != definitions.beats.len()
            || used.notes.len() != definitions.notes.len()
            || used.rhythms.len() != definitions.rhythms.len();
        Ok(Self {
            beats: used.beats,
            measures,
            has_orphans,
            blank_start,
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
            let mut voices = refs(node, "Voices")?;
            let first = voices.next().filter(|id| *id != "-1");
            let Some(voice_id) = first else {
                if pairing == Pairing::Required {
                    return Err(super::super::pair::ineligible());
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
            let slot_shape = if second_id.is_some() {
                pairing != Pairing::Single && voices.eq(["-1", "-1"])
            } else {
                pairing != Pairing::Required && voices.all(|id| id == "-1")
            };
            if !slot_shape {
                return Err(if pairing == Pairing::Required {
                    super::super::pair::ineligible()
                } else {
                    additional_voice()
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

    fn read_voice(
        &mut self,
        definitions: &Definitions<'a>,
        voice_id: &'a str,
        ordinal: u8,
        location: Location,
        multipart: bool,
        paired: bool,
    ) -> Result<&'a Node, Issue> {
        if !self.voices.insert(voice_id) {
            if paired {
                return Err(problem(
                    "gpVoice",
                    "A paired GP staff bar reuses a voice definition.",
                )
                .at(Location {
                    voice: ordinal,
                    ..location
                }));
            }
            return Err(problem(
                "gpVoice",
                "A GP staff bar reuses the first voice of another staff bar.",
            ));
        }
        let voice = lookup(&definitions.voices, voice_id)?;
        let mut beats = refs(voice, "Beats")?.peekable();
        if (multipart || paired) && beats.peek().is_none() {
            if paired {
                return Err(super::super::pair::ineligible());
            }
            return Err(problem(
                "gpEmptyBeat",
                "A GP voice needs written notes or rests for each staff bar.",
            ));
        }
        for (index, id) in beats.enumerate() {
            let beat_location = Location {
                voice: ordinal,
                element: index as u32 + 1,
                ..location
            };
            self.read_beat(definitions, id)
                .map_err(|issue| issue.at(beat_location))?;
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
            },
        );
        Ok(())
    }

    fn count_occurrences(&mut self, count: usize) -> Result<(), Issue> {
        self.occurrences += count;
        if self.occurrences > MAX_PROJECTION {
            return Err(problem(
                "gpProjectionLimit",
                "The GP source expands to too many beats and notes.",
            ));
        }
        Ok(())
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
