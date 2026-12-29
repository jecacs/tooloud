//! Projects and authorizes visible fretted transitions in the desktop score.

use std::collections::{HashMap, HashSet};

use librecompose_project_core::{
    Command, Event, FrettedTransition, FrettedTransitionIndex, Measure, MeasureId, Note, NoteId,
    NoteRef, Project, TransitionKind, VoiceSlot,
};

use crate::{Names, NoteView, Refusal, TransitionCandidate, TransitionLink, refuse};

struct Transitions {
    incoming: HashMap<NoteId, (NoteId, TransitionKind)>,
    outgoing: HashMap<NoteId, (NoteId, TransitionKind)>,
    candidates: HashMap<NoteId, (NoteId, bool)>,
}

impl Transitions {
    fn new(
        project: &Project,
        window: &HashSet<MeasureId>,
        visible: impl Fn(NoteId) -> bool,
    ) -> Self {
        let mut result = Self {
            incoming: HashMap::new(),
            outgoing: HashMap::new(),
            candidates: HashMap::new(),
        };
        let Some(score) = project.score() else {
            return result;
        };
        for link in score.transitions() {
            if visible(link.from()) && visible(link.to()) {
                result
                    .incoming
                    .insert(link.to(), (link.from(), link.kind()));
                result
                    .outgoing
                    .insert(link.from(), (link.to(), link.kind()));
            }
        }
        let measures: Vec<_> = window.iter().copied().collect();
        let index = FrettedTransitionIndex::for_window(score, project.timeline(), &measures);
        result.candidates = index
            .candidates()
            .filter(|&(from, to, _)| visible(from) && visible(to))
            .map(|(from, to, ascending)| (from, (to, ascending)))
            .collect();
        result
    }
}

pub(crate) fn project(
    project: &Project,
    window: &HashSet<MeasureId>,
    names: &mut Names,
    notes: &mut HashMap<NoteId, NoteView>,
) {
    // The existing note pass has issued every visible name across all lanes.
    let transitions = Transitions::new(project, window, |id| notes.contains_key(&id));
    for (id, note) in notes {
        let mut link = |&(partner, kind): &(NoteId, TransitionKind)| TransitionLink {
            note: names.notes.name(partner),
            kind: kind.into(),
        };
        note.transition_from = transitions.incoming.get(id).map(&mut link);
        note.transition_to = transitions.outgoing.get(id).map(link);
        note.transition_candidate =
            transitions
                .candidates
                .get(id)
                .map(|&(partner, ascending)| TransitionCandidate {
                    note: names.notes.name(partner),
                    ascending,
                });
    }
}

pub(crate) fn command(
    project: &Project,
    window: &[Measure],
    active: VoiceSlot,
    from: NoteId,
    to: NoteId,
    kind: Option<TransitionKind>,
) -> Result<Command, Refusal> {
    let events = project
        .score()
        .and_then(|score| score.voice(active))
        .into_iter()
        .flat_map(|voice| voice.events())
        .filter(|event| {
            window
                .iter()
                .any(|bar| bar.id() == event.position().measure())
        });
    let mut visible_from = false;
    let mut visible_to = false;
    for note in events.flat_map(Event::notes) {
        visible_from |= note.id() == from;
        visible_to |= note.id() == to;
        if visible_from && visible_to {
            return Ok(Command::SetTransition {
                from: NoteRef::Existing(from),
                to: NoteRef::Existing(to),
                kind,
            });
        }
    }
    Err(target())
}

pub(crate) fn target() -> Refusal {
    refuse(
        "transitionTarget",
        "Choose adjacent fretted tones on the same string, in the active voice and bar, with a matching direction.",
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

    fn at_quota() -> Project {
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
                        if attack != 0 && note_value != 4 && links.len() < Score::MAX_TRANSITIONS {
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
        let project = at_quota();
        let first = &project.timeline().measures()[0];
        let visible: HashSet<_> = project
            .describe_notes()
            .filter(|note| note.position.measure() == first.id())
            .map(|note| note.note)
            .collect();
        let projected = Transitions::new(&project, &HashSet::from([first.id()]), |id| {
            visible.contains(&id)
        });
        // The first bar has 63 possible links on each of two strings. One
        // pair is unmarked and has no free slot while the score is at quota.
        let expected = 125;
        assert_eq!(
            projected.incoming.len(),
            expected,
            "retained incoming links"
        );
        assert_eq!(
            projected.outgoing.len(),
            expected,
            "retained outgoing links"
        );
        assert_eq!(projected.candidates.len(), expected, "retained candidates");
    }

    #[test]
    fn exact_pair_remains_editable_at_quota_without_authorizing_new_links() {
        let project = at_quota();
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
