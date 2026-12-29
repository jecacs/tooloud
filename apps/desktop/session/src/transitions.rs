//! Projects and authorizes visible fretted transitions in the desktop score.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use librecompose_project_core::{
    Command, Event, FrettedTransition, FrettedTransitionIndex, Measure, MeasureId, Note, NoteId,
    NoteRef, Project, Score, TransitionKind, VoiceSlot,
};

use crate::names::TransitionDestination;
use crate::{Names, NoteView, Refusal, TransitionCandidate, TransitionLink, refuse};

fn index(project: &Project, score: &Score, measures: &[Measure]) -> FrettedTransitionIndex {
    let ids: Vec<_> = measures.iter().map(Measure::id).collect();
    FrettedTransitionIndex::for_window(score, project.timeline(), &ids)
}

pub(crate) fn project(
    project: &Project,
    window: Range<usize>,
    names: &mut Names,
    notes: &mut HashMap<NoteId, (MeasureId, NoteView)>,
) -> HashSet<MeasureId> {
    let mut cross_bar_sources = HashSet::new();
    let Some(score) = project.score() else {
        return cross_bar_sources;
    };
    let measures = project.timeline().measures();
    let with_neighbours = window.start.saturating_sub(1)..(window.end + 1).min(measures.len());
    let eligibility = index(project, score, &measures[with_neighbours]);
    // The existing note pass has issued every visible name across all lanes.
    for edge in score.transitions() {
        let from = notes.get(&edge.from()).map(|(measure, _)| *measure);
        let to = notes.get(&edge.to()).map(|(measure, _)| *measure);
        let ascending = match (from, to) {
            (None, None) => continue,
            (Some(_), Some(_)) => None,
            _ => {
                let Some(ascending) = eligibility.direction(edge.from(), edge.to()) else {
                    continue;
                };
                Some(ascending)
            }
        };
        let mut link = |partner| TransitionLink {
            note: names.notes.transition_reference(partner),
            kind: edge.kind().into(),
            ascending,
        };
        if let Some((measure, note)) = notes.get_mut(&edge.from()) {
            note.transition_to = Some(link(edge.to()));
            if Some(*measure) != to {
                cross_bar_sources.insert(*measure);
            }
        }
        if let Some((_, note)) = notes.get_mut(&edge.to()) {
            note.transition_from = Some(link(edge.from()));
        }
    }
    for (from, to, ascending) in eligibility.candidates() {
        let to_measure = notes.get(&to).map(|(measure, _)| *measure);
        if let Some((measure, note)) = notes.get_mut(&from) {
            if Some(*measure) != to_measure {
                cross_bar_sources.insert(*measure);
            }
            note.transition_candidate = Some(TransitionCandidate {
                note: names.notes.transition_reference(to),
                ascending,
                clipped: to_measure.is_none(),
            });
        }
    }
    cross_bar_sources
}

pub(crate) fn command(
    project: &Project,
    window: Range<usize>,
    active: VoiceSlot,
    from: NoteId,
    destination: TransitionDestination,
    kind: Option<TransitionKind>,
) -> Result<Command, Refusal> {
    let TransitionDestination {
        note: to,
        reference_only,
    } = destination;
    let score = project.score().ok_or_else(target)?;
    let voice = score.voice(active).ok_or_else(target)?;
    let locate = |id| {
        voice
            .events()
            .iter()
            .find(|event| event.notes().iter().any(|note| note.id() == id))
            .map(|event| event.position().measure())
            .ok_or_else(target)
    };
    let (from_bar, to_bar) = (locate(from)?, locate(to)?);
    let measures = project.timeline().measures();
    let visible = |id| measures[window.clone()].iter().any(|bar| bar.id() == id);
    let destination_visible = visible(to_bar);
    if !visible(from_bar) || (destination_visible && reference_only) {
        return Err(target());
    }
    if !destination_visible {
        // A looked-up name can outlive a view or an edit. A hidden target
        // must still be the eligible next-bar partner of this visible source.
        let trailing = window.end - 1;
        let next = measures.get(window.end).ok_or_else(target)?;
        if from_bar != measures[trailing].id()
            || to_bar != next.id()
            || index(project, score, &measures[trailing..=window.end])
                .direction(from, to)
                .is_none()
        {
            return Err(target());
        }
    }
    Ok(Command::SetTransition {
        from: NoteRef::Existing(from),
        to: NoteRef::Existing(to),
        kind,
    })
}

pub(crate) fn target() -> Refusal {
    refuse(
        "transitionTarget",
        "A transition needs consecutive fretted tones without bends on the same string in the active voice, with a matching direction. Clear any transition on a tone before bending it.",
    )
}

pub(crate) fn check_boundary<'a>(
    events: impl IntoIterator<Item = &'a Event>,
    transitions: &[FrettedTransition],
) -> Result<(), Refusal> {
    if !transitions.is_empty() {
        let selected: HashSet<_> = events
            .into_iter()
            .flat_map(Event::notes)
            .map(Note::id)
            .collect();
        if transitions
            .iter()
            .any(|link| selected.contains(&link.from()) != selected.contains(&link.to()))
        {
            return Err(refuse(
                "beatTransitionBoundary",
                "A written transition crosses this passage boundary. Include both ends.",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use librecompose_project_core::{
        Alteration, Capo, EventId, Fingering, Fret, FrettedNote, InstrumentAssignment, LocalOffset,
        MeasurePosition, NoteContent, NoteValue, Part, PartId, ProjectId, Rational, Score,
        SpelledPitch, Staff, StaffId, Step, StringNumber, TimeSignature, Timeline, TransitionKind,
        Voice, VoiceNumber, WrittenValue,
    };
    use serde_json::{Value as Json, json};

    fn at_quota(cross_bar: bool) -> Project {
        const ATTACKS: usize = 64;
        let count = (Score::MAX_TRANSITIONS + 1).div_ceil(2 * (ATTACKS - 1));
        let meter = TimeSignature::new(4, 4).unwrap();
        let value = WrittenValue::new(NoteValue::SixtyFourth, 0).unwrap();
        let measures: Vec<_> = (1..=count)
            .map(|number| {
                Measure::with_time_signature(MeasureId::new(number as u128).unwrap(), meter)
            })
            .collect();
        let mut events = Vec::new();
        let mut links = Vec::new();
        for bar in &measures {
            for attack in 0..ATTACKS {
                let serial = events.len() as u128;
                let [low, high] = if attack % 2 == 0 {
                    [(Step::E, 4), (Step::B, 3)]
                } else {
                    [(Step::G, 4), (Step::D, 4)]
                };
                let notes = [low, high]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (step, octave))| {
                        let note_value = serial * 2 + index as u128 + 1;
                        let id = NoteId::new(note_value).unwrap();
                        // Leave the first pair on string 2 unmarked at quota.
                        if attack != 0
                            && note_value != 4
                            && links.len() < Score::MAX_TRANSITIONS - usize::from(cross_bar)
                        {
                            links.push(FrettedTransition::new(
                                NoteId::new(note_value - 2).unwrap(),
                                id,
                                TransitionKind::ShiftSlide,
                            ));
                        }
                        let sounding =
                            SpelledPitch::new(step, Alteration::Natural, octave).unwrap();
                        let stop = Fingering::new(
                            StringNumber::new(index as u8 + 1).unwrap(),
                            Fret::new((attack % 2 * 3) as u8),
                        );
                        Note::new(id, NoteContent::Fretted(FrettedNote::new(sounding, stop)))
                    });
                let onset = LocalOffset::new(Rational::new(attack as i64, 16).unwrap()).unwrap();
                events.push(
                    Event::chord(
                        EventId::new(serial + 1).unwrap(),
                        MeasurePosition::new(bar.id(), onset),
                        value,
                        notes,
                    )
                    .unwrap(),
                );
            }
        }
        if cross_bar {
            links.push(FrettedTransition::new(
                NoteId::new((2 * ATTACKS - 1) as u128).unwrap(),
                NoteId::new((2 * ATTACKS + 1) as u128).unwrap(),
                TransitionKind::ShiftSlide,
            ));
        }
        assert_eq!(links.len(), Score::MAX_TRANSITIONS);
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
        let staff = Staff::new(StaffId::new(1).unwrap(), [voice]).unwrap();
        let guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
        let part = Part::new(PartId::new(1).unwrap(), guitar, [staff]).unwrap();
        let score = Score::new([part]).unwrap().with_transitions(links).unwrap();
        Project::new(
            ProjectId::new(1).unwrap(),
            Timeline::new(measures).unwrap(),
            Some(score),
        )
        .unwrap()
    }

    #[test]
    fn one_bar_projection_retains_only_the_visible_links_and_candidates() {
        let project = at_quota(false);
        let mut host = crate::Host::default();
        let window = json!({"first":1,"count":1,"voice":1,"step":{"base":"quarter","dots":0}});
        let page = host
            .open_project(project, &serde_json::from_value(window).unwrap())
            .unwrap();
        let page = serde_json::to_value(page).unwrap();
        let cells = page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"]
            .as_array()
            .unwrap();
        let tones: Vec<_> = cells
            .iter()
            .flat_map(|cell| cell["notes"].as_array().unwrap())
            .collect();
        // The first bar has 63 possible links on each of two strings. One
        // pair is unmarked and has no free slot while the score is at quota.
        for field in ["transitionFrom", "transitionTo", "transitionCandidate"] {
            assert_eq!(
                tones
                    .iter()
                    .filter(|note| note.get(field).is_some())
                    .count(),
                125,
                "{field}"
            );
        }
        assert!(page["score"]["measures"][0].get("actualLength").is_none());
    }

    #[test]
    fn the_first_page_issues_a_hidden_existing_partner_that_can_be_replaced_at_quota() {
        let mut host = crate::Host::default();
        let window = json!({"first":1,"count":1,"voice":1,"step":{"base":"quarter","dots":0}});
        let page = host
            .open_project(
                at_quota(true),
                &serde_json::from_value(window.clone()).unwrap(),
            )
            .unwrap();
        let page = serde_json::to_value(page).unwrap();
        let cells = &page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"];
        let head = &cells[63]["notes"][0];
        let partner = &head["transitionTo"]["note"];
        assert_eq!(
            head["transitionTo"],
            json!({"note":partner,"kind":"shiftSlide","ascending":false})
        );
        assert_eq!(
            head["transitionCandidate"],
            json!({"note":partner,"ascending":false,"clipped":true})
        );
        assert!(cells.as_array().unwrap().iter().all(|cell| {
            cell["notes"]
                .as_array()
                .unwrap()
                .iter()
                .all(|note| note["note"] != *partner)
        }));
        let send = json!({"call":"submit","page":window,"intent":{
            "session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":format!("{:032x}",1),"action":{"do":"edit","edits":[
                {"do":"setTransition","from":head["note"],"to":partner,"kind":"pullOff"}
            ]}
        }});
        let reply = serde_json::from_str::<Json>(&host.answer(&send.to_string())).unwrap();
        assert_eq!(reply["ok"]["reply"]["result"], "done", "{reply}");
        let notes = &reply["ok"]["page"]["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]
            ["cells"][63]["notes"];
        assert_eq!(
            notes[0]["transitionTo"],
            json!({"note":partner,"kind":"pullOff","ascending":false})
        );
        assert!(notes[1].get("transitionCandidate").is_none());

        let mut widened = send;
        widened["page"]["count"] = json!(2);
        widened["intent"]["expected"] = reply["ok"]["page"]["score"]["revision"].clone();
        widened["intent"]["operation"] = json!(format!("{:032x}", 2));
        widened["intent"]["action"]["edits"][0]["kind"] = json!("off");
        let denied = serde_json::from_str::<Json>(&host.answer(&widened.to_string())).unwrap();
        assert_eq!(
            denied["ok"]["reply"]["refusal"]["reason"],
            "transitionTarget"
        );
        assert_eq!(
            denied["ok"]["page"]["score"]["revision"],
            widened["intent"]["expected"]
        );
        let visible = &denied["ok"]["page"]["score"]["parts"][0]["staves"][0]["bars"][1]["voices"]
            [0]["cells"][0]["notes"][0];
        assert_eq!(visible["note"], *partner);
        let cleared = serde_json::from_str::<Json>(&host.answer(&widened.to_string())).unwrap();
        assert_eq!(cleared["ok"]["reply"]["result"], "done");
    }

    #[test]
    fn exact_pair_remains_editable_at_quota_without_authorizing_new_links() {
        let project = at_quota(false);
        let mut host = crate::Host::default();
        let window = json!({"first":1,"count":1,"voice":1,"step":{"base":"quarter","dots":0}});
        let request = serde_json::from_value(window.clone()).unwrap();
        let page = host.open_project(project, &request).unwrap();
        let page = serde_json::to_value(page).unwrap();
        let cells = &page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"];
        let linked = &cells[0]["notes"][0];
        let unmarked = &cells[0]["notes"][1];
        let target = &cells[1]["notes"];
        assert_eq!(
            linked["transitionCandidate"],
            json!({"note":target[0]["note"],"ascending":true})
        );
        assert!(unmarked.get("transitionCandidate").is_none());

        let send =
            |host: &mut crate::Host, page: &Json, op, tone: &Json, to: &Json, kind| -> Json {
                let call = json!({"call":"submit","page":window,"intent":{
                    "session":page["score"]["session"],"expected":page["score"]["revision"],
                    "operation":format!("{op:032x}"),"action":{"do":"edit","edits":[
                        {"do":"setTransition","from":tone["note"],"to":to["note"],"kind":kind}
                    ]}
                }});
                serde_json::from_str::<Json>(&host.answer(&call.to_string())).unwrap()["ok"].clone()
            };
        let blocked = send(&mut host, &page, 1, unmarked, &target[1], "shiftSlide");
        assert_eq!(blocked["reply"]["refusal"]["reason"], "transitionTarget");
        for (op, from, to, kind) in [
            (1, unmarked, &target[1], "off"),
            (2, linked, &target[0], "shiftSlide"),
        ] {
            let noop = send(&mut host, &page, op, from, to, kind);
            assert_eq!(noop["reply"]["change"]["kind"], "unchanged");
            assert_eq!(noop["page"], page);
        }
        let replaced = send(&mut host, &page, 3, linked, &target[0], "hammerOn");
        assert_eq!(replaced["reply"]["change"]["kind"], "edited");
        let cleared = send(&mut host, &replaced["page"], 4, linked, &target[0], "off");
        assert_eq!(cleared["reply"]["change"]["kind"], "edited");
        let next = send(
            &mut host,
            &cleared["page"],
            5,
            unmarked,
            &target[1],
            "legatoSlide",
        );
        assert_eq!(next["reply"]["change"]["kind"], "edited");
        let cells =
            &next["page"]["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"];
        let notes = &cells[0]["notes"];
        assert!(notes[0].get("transitionTo").is_none());
        assert_eq!(
            notes[1]["transitionTo"],
            json!({"note":target[1]["note"],"kind":"legatoSlide"})
        );
    }
}
