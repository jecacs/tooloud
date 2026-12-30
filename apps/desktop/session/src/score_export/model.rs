//! Checks the committed score before either export writer constructs output.

use std::collections::{BTreeMap, HashMap};

use librecompose_project_core::{
    Capo, DescribedContent, Diagnostic, FrettedArticulation, MeasureId, NoteDescription, NoteId,
    Project, RepeatSection, Score, SessionId, Staff, TransitionKind, VoiceSlot, WrittenTempo,
};

use crate::{bar_context::MeasureOrder, scores};

use super::{grid::MAX_BYTES, midi, musicxml};

mod scope;
mod wire;

use scope::{
    Budget, check_counts, check_repeat_profile, checked_order, checked_sections, checked_tempos,
    export_score,
};
pub(crate) use wire::{Folder, Format, Issue, Review, deserialize_review};

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;

const MAX_PARTS: usize = 8;
const MAX_BARS: usize = 4_096;

const MAX_VOICE: u32 = 4;
const MAX_ISSUES: usize = 64;

#[derive(Clone, Copy, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Location {
    pub(super) part: Option<u32>,
    pub(super) bar: Option<u32>,
    pub(super) voice: Option<u32>,
}

/// Each issue has one stable public code and the earliest affected written
/// location. Writers may visit later-written bars first in performed order.
#[derive(Default)]
pub(super) struct Issues(BTreeMap<&'static str, Issue>);

impl Issues {
    pub(super) fn add(
        &mut self,
        code: &'static str,
        message: &'static str,
        location: Location,
    ) -> Result<(), Issue> {
        self.add_count(code, message, location, 1)
    }

    pub(super) fn add_count(
        &mut self,
        code: &'static str,
        message: &'static str,
        location: Location,
        count: u32,
    ) -> Result<(), Issue> {
        if count == 0 {
            return Ok(());
        }
        if let Some(issue) = self.0.get_mut(code) {
            issue.count = issue.count.checked_add(count).ok_or_else(issue_limit)?;
            let previous = Location {
                part: issue.part,
                bar: issue.bar,
                voice: issue.voice,
            };
            if location < previous {
                (issue.part, issue.bar, issue.voice) =
                    (location.part, location.bar, location.voice);
            }
        } else {
            if self.0.len() >= MAX_ISSUES {
                return Err(issue_limit());
            }
            let mut issue = Issue::new(code, message, location);
            issue.count = count;
            self.0.insert(code, issue);
        }
        Ok(())
    }

    fn finish(self) -> Vec<Issue> {
        self.0.into_values().collect()
    }
}

fn issue_limit() -> Issue {
    Issue::new(
        "issueLimit",
        "There are too many findings to review this export.",
        Location::default(),
    )
}

pub(super) struct Prepared {
    pub(super) bytes: Vec<u8>,
    pub(super) parts: u32,
    pub(super) written_bars: u32,
    pub(super) performed_bars: u32,
    pub(super) issues: Vec<Issue>,
}

pub(super) fn prepare(
    project: &Project,
    session: SessionId,
    format: Format,
) -> Result<Prepared, Vec<Issue>> {
    let mut issues = Issues::default();
    let source = Source::checked(project, session, format, &mut issues)?;
    let bytes = match format {
        Format::Midi => midi::encode(&source, &mut issues),
        Format::MusicXml => musicxml::encode(&source, &mut issues),
    }
    .map_err(|issue| vec![issue])?;
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(vec![Issue::new(
            "outputSize",
            "The selected format did not produce a complete file within the 16 MiB limit.",
            Location::default(),
        )]);
    }
    Ok(Prepared {
        bytes,
        parts: number(source.sounding_parts.len()),
        written_bars: number(source.order.len()),
        performed_bars: number(project.timeline().form().len()),
        issues: issues.finish(),
    })
}

/// A borrowed, checked snapshot with indexes for the export writers. Every
/// index is bounded before allocation and used only to look up original facts.
pub(super) struct Source<'a> {
    pub(super) project: &'a Project,
    pub(super) session: SessionId,
    pub(super) order: MeasureOrder,
    pub(super) descriptions: HashMap<NoteId, NoteDescription>,
    pub(super) sections: Vec<RepeatSection>,
    pub(super) sounding_parts: Vec<bool>,
    pub(super) tempos: Vec<WrittenTempo>,
    part_numbers: HashMap<librecompose_project_core::PartId, u32>,
}

impl<'a> Source<'a> {
    pub(super) fn checked(
        project: &'a Project,
        session: SessionId,
        format: Format,
        issues: &mut Issues,
    ) -> Result<Self, Vec<Issue>> {
        let mut blockers = Issues::default();
        let source = Self::inspect(project, session, format, issues, &mut blockers)
            .map_err(|issue| vec![issue])?;
        let blockers = blockers.finish();
        if blockers.is_empty() {
            Ok(source)
        } else {
            Err(blockers)
        }
    }

    fn inspect(
        project: &'a Project,
        session: SessionId,
        format: Format,
        issues: &mut Issues,
        blockers: &mut Issues,
    ) -> Result<Self, Issue> {
        let score = export_score(project)?;
        let timeline = project.timeline();
        let order = checked_order(timeline)?;
        let sections = checked_sections(timeline, &order)?;
        let visits: Vec<_> = timeline.occurrences().collect();
        let tempos = checked_tempos(timeline, &visits, &order, !sections.is_empty())?;
        let mut budget = Budget::default();
        check_counts(score, timeline, &order, &visits, format, &mut budget)?;
        check_repeat_profile(project, &sections, &order)?;

        let mut source = Self {
            project,
            session,
            order,
            descriptions: HashMap::with_capacity(budget.written_notes),
            sections,
            sounding_parts: vec![false; score.parts().len()],
            tempos,
            part_numbers: score
                .parts()
                .iter()
                .enumerate()
                .map(|(index, part)| (part.id(), number(index + 1)))
                .collect(),
        };
        source.inspect_notes(score, format, issues, blockers)?;
        source.inspect_links(score, &mut budget, blockers)?;
        source.inspect_diagnostics(blockers)?;
        source.collect_omissions(score, format, issues)?;
        if !source.sounding_parts.iter().any(|&sounding| sounding) && blockers.0.is_empty() {
            blockers.add(
                "emptyScore",
                "Add a sounding tone before exporting this score.",
                Location::default(),
            )?;
        }
        Ok(source)
    }

    pub(super) fn bar_location(&self, measure: MeasureId) -> Location {
        bar_location(&self.order, measure)
    }

    pub(super) fn note_location(&self, note: NoteId) -> Location {
        self.descriptions
            .get(&note)
            .map_or_else(Location::default, |description| Location {
                part: self.part_numbers.get(&description.part).copied(),
                voice: Some(u32::from(description.voice.voice().get())),
                ..self.bar_location(description.position.measure())
            })
    }

    pub(super) fn part_label(&self, part_index: usize) -> String {
        let part = &self.project.score().expect("checked score").parts()[part_index];
        let family = if scores::is_standard_bass(part.instrument()) {
            "Bass"
        } else {
            "Guitar"
        };
        format!("{family} {}", part_index + 1)
    }

    fn inspect_notes(
        &mut self,
        score: &Score,
        format: Format,
        issues: &mut Issues,
        blockers: &mut Issues,
    ) -> Result<(), Issue> {
        let mut descriptions = self.project.describe_notes();
        for (index, part) in score.parts().iter().enumerate() {
            let staff = &part.staves()[0];
            for voice in staff.voices() {
                let slot = VoiceSlot::new(staff.id(), voice.number());
                for event in voice.events() {
                    let location = Location {
                        part: Some(number(index + 1)),
                        voice: Some(u32::from(voice.number().get())),
                        ..self.bar_location(event.position().measure())
                    };
                    if event.tremolo_bar_vibrato().is_some() {
                        blockers.add(
                            "tremoloBarVibrato",
                            "This export cannot reproduce tremolo-bar vibrato.",
                            location,
                        )?;
                    }
                    if event.pick_stroke().is_some() {
                        blockers.add(
                            "pickStroke",
                            "This export cannot reproduce pick stroke directions. Export a version without pick strokes.",
                            location,
                        )?;
                    }
                    if event.beat_text().is_some() {
                        blockers.add(
                            "beatText",
                            "This export cannot reproduce beat text. Export a version without beat text.",
                            location,
                        )?;
                    }
                    for note in event.notes() {
                        let description = descriptions
                            .next()
                            .filter(|entry| {
                                entry.note == note.id()
                                    && entry.event == event.id()
                                    && entry.part == part.id()
                                    && entry.voice == slot
                                    && entry.position == event.position()
                                    && entry.written_value == event.written_value()
                                    && entry.length == event.length()
                                    && entry.end == event.end()
                            })
                            .ok_or_else(|| ownership_issue(location))?;
                        inspect_tone(&description, format, location, issues, blockers)?;
                        self.sounding_parts[index] |=
                            description.articulation() != Some(FrettedArticulation::Dead);
                        if self.descriptions.insert(note.id(), description).is_some() {
                            return Err(ownership_issue(location));
                        }
                    }
                }
            }
        }
        if descriptions.next().is_some() {
            return Err(ownership_issue(Location::default()));
        }
        Ok(())
    }

    fn inspect_links(
        &self,
        score: &Score,
        budget: &mut Budget,
        blockers: &mut Issues,
    ) -> Result<(), Issue> {
        for tie in score.ties() {
            let location = self.note_location(tie.from());
            budget.marks(1, location)?;
            if location.part.is_none() || !self.descriptions.contains_key(&tie.to()) {
                return Err(ownership_issue(location));
            }
        }
        for link in score.transitions() {
            let location = self.note_location(link.from());
            budget.marks(1, location)?;
            if location.part.is_none() || !self.descriptions.contains_key(&link.to()) {
                return Err(ownership_issue(location));
            }
            let (code, message) = match link.kind() {
                TransitionKind::ShiftSlide => {
                    ("shiftSlide", "This export cannot reproduce Shift slides.")
                }
                TransitionKind::LegatoSlide => {
                    ("legatoSlide", "This export cannot reproduce Legato slides.")
                }
                TransitionKind::HammerOn => {
                    ("hammerOn", "This export cannot reproduce Hammer-ons.")
                }
                TransitionKind::PullOff => ("pullOff", "This export cannot reproduce Pull-offs."),
            };
            blockers.add(code, message, location)?;
        }
        Ok(())
    }

    fn inspect_diagnostics(&self, blockers: &mut Issues) -> Result<(), Issue> {
        // Individual stop conflicts are already checked in the descriptions.
        // Overlapping stops share one string, so only project validation sees
        // both ends. Incomplete voices represent legitimate silence.
        for diagnostic in self.project.diagnostics() {
            if let Diagnostic::StringConflict { note, .. } = *diagnostic {
                blockers.add(
                    "stringConflict",
                    "Overlapping notes share a string. Correct the conflicting stops.",
                    self.note_location(note),
                )?;
            }
        }
        Ok(())
    }

    fn collect_omissions(
        &self,
        score: &Score,
        format: Format,
        issues: &mut Issues,
    ) -> Result<(), Issue> {
        let credits = self.project.song_metadata();
        let credit_count = [credits.title(), credits.artist(), credits.author()]
            .into_iter()
            .filter(|field| !field.is_empty())
            .count();
        issues.add_count(
            "metadataOmitted",
            "The file omits the committed title, artist and author fields that contain text.",
            Location::default(),
            number(credit_count),
        )?;
        let timeline = self.project.timeline();
        for measure in timeline.measures() {
            if timeline.section_label(measure.id()).is_some() {
                issues.add(
                    "sectionLabelsOmitted",
                    "The file omits written rehearsal section labels.",
                    self.bar_location(measure.id()),
                )?;
            }
        }
        for (index, part) in score.parts().iter().enumerate() {
            let part_number = number(index + 1);
            match format {
                Format::Midi => {
                    self.collect_midi_marks(&part.staves()[0], part_number, issues)?;
                }
                Format::MusicXml => {
                    if part
                        .instrument()
                        .fretted()
                        .is_some_and(|setup| setup.capo() != Capo::NONE)
                    {
                        issues.add(
                            "capoOmitted",
                            "The file omits the capo setting. Reproducing these stops requires the original setup.",
                            Location {
                                part: Some(part_number),
                                ..Location::default()
                            },
                        )?;
                    }
                }
            }
        }
        Ok(())
    }

    fn collect_midi_marks(
        &self,
        staff: &Staff,
        part: u32,
        issues: &mut Issues,
    ) -> Result<(), Issue> {
        let location_at = |measure| Location {
            part: Some(part),
            ..self.bar_location(measure)
        };
        // Each stored list is validated in written order. Its first entry
        // also retains the scope of the earliest dynamic within a bar.
        if let Some(key) = staff.key_changes().first() {
            issues.add_count(
                "midiKeyOmitted",
                "MIDI omits written key signatures.",
                location_at(key.measure()),
                number(staff.key_changes().len()),
            )?;
        }
        if let Some(clef) = staff.clefs().first() {
            issues.add_count(
                "midiClefOmitted",
                "MIDI omits written clefs.",
                location_at(clef.position().measure()),
                number(staff.clefs().len()),
            )?;
        }
        if let Some(dynamic) = staff.dynamics().first() {
            issues.add_count(
                "midiDynamicOmitted",
                "MIDI omits written dynamic signs. Dynamics can affect the velocity of a new attack.",
                Location {
                    voice: dynamic.voice_scope().map(|voice| u32::from(voice.get())),
                    ..location_at(dynamic.position().measure())
                },
                number(staff.dynamics().len()),
            )?;
        }
        Ok(())
    }
}

fn bar_location(order: &MeasureOrder, bar: MeasureId) -> Location {
    Location {
        bar: order.get(&bar).map(|&index| number(index + 1)),
        ..Location::default()
    }
}

fn number(value: usize) -> u32 {
    u32::try_from(value).expect("checked export scope")
}

fn ownership_issue(location: Location) -> Issue {
    Issue::new(
        "noteOwnership",
        "A note or event does not have a unique location in this score.",
        location,
    )
}

impl Issue {
    pub(super) fn new(code: &'static str, message: &'static str, location: Location) -> Self {
        Self {
            code: code.to_owned(),
            count: 1,
            message: message.to_owned(),
            part: location.part,
            bar: location.bar,
            voice: location.voice,
        }
    }
}

fn inspect_tone(
    description: &NoteDescription,
    format: Format,
    location: Location,
    issues: &mut Issues,
    blockers: &mut Issues,
) -> Result<(), Issue> {
    let DescribedContent::Fretted {
        articulation,
        bend,
        vibrato,
        palm_mute,
        let_ring,
        ..
    } = description.content
    else {
        return Err(ownership_issue(location));
    };
    if !description.diagnostics.is_empty() {
        blockers.add(
            "invalidStop",
            "A stop does not match the pitch or falls outside the instrument's fretboard.",
            location,
        )?;
    }
    if articulation == Some(FrettedArticulation::Dead) {
        blockers.add(
            "deadStroke",
            "This export cannot reproduce dead strokes.",
            location,
        )?;
    }
    if bend.is_some() {
        blockers.add("bend", "This export cannot reproduce bends.", location)?;
    }
    if vibrato.is_some() {
        blockers.add(
            "noteVibrato",
            "This export cannot reproduce note vibrato.",
            location,
        )?;
    }

    match articulation {
        Some(FrettedArticulation::Staccato) => issues.add(
            "staccato",
            match format {
                Format::Midi => {
                    "MIDI omits written staccato signs. Staccato can shorten untied notes."
                }
                Format::MusicXml => "MusicXML export omits the written staccato signs.",
            },
            location,
        )?,
        Some(
            FrettedArticulation::Accent
            | FrettedArticulation::HeavyAccent
            | FrettedArticulation::Tenuto,
        ) => issues.add(
            "emphasis",
            match format {
                Format::Midi => {
                    "MIDI omits written emphasis signs. Emphasis can affect the velocity of a new attack."
                }
                Format::MusicXml => {
                    "MusicXML export omits the written accent, heavy accent and tenuto signs."
                }
            },
            location,
        )?,
        Some(FrettedArticulation::Ghost) => match format {
            Format::Midi => issues.add(
                "ghostNotationOmitted",
                "MIDI omits written ghost note signs. A separate ghost attack uses a lower velocity.",
                location,
            )?,
            Format::MusicXml => issues.add(
                "ghostPlaybackOmitted",
                "MusicXML marks ghost notes with parentheses. The file omits their quieter playback.",
                location,
            )?,
        },
        Some(FrettedArticulation::NaturalHarmonic) => blockers.add(
            "naturalHarmonic",
            "This export cannot reproduce natural harmonics.",
            location,
        )?,
        Some(FrettedArticulation::ArtificialHarmonic) => blockers.add(
            "artificialHarmonic",
            "This export cannot reproduce artificial harmonics.",
            location,
        )?,
        Some(
            FrettedArticulation::TremoloEighth
            | FrettedArticulation::TremoloSixteenth
            | FrettedArticulation::TremoloThirtySecond,
        ) => blockers.add(
            "tremoloPicking",
            "This export cannot reproduce tremolo picking.",
            location,
        )?,
        Some(FrettedArticulation::Dead) | None => {}
    }
    if palm_mute {
        issues.add(
            "palmMute",
            match format {
                Format::Midi => {
                    "MIDI omits written Palm mute signs and uses the performed note lengths."
                }
                Format::MusicXml => "MusicXML export omits the written Palm mute signs.",
            },
            location,
        )?;
    }
    if let_ring {
        issues.add(
            "letRing",
            match format {
                Format::Midi => {
                    "MIDI omits written Let ring signs and uses the performed note lengths."
                }
                Format::MusicXml => "MusicXML export omits the written Let ring signs.",
            },
            location,
        )?;
    }
    Ok(())
}
