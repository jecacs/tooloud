//! Chooses editable ties from the written score and describes existing links.

use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
};

use librecompose_project_core::{
    Command, Event, Fingering, FrettedArticulation, LocalOffset, Measure, MeasureId, Note,
    NoteContent, NoteDescription, NoteId, NoteRef, Occurrence, Project, Score, SpelledPitch,
    Timeline, VoiceSlot,
};

use crate::{Refusal, refuse};

pub(crate) struct Ties<'a> {
    timeline: &'a Timeline,
    score: Option<&'a Score>,
    window: HashMap<MeasureId, (&'a Measure, Option<MeasureId>)>,
    outgoing: HashMap<NoteId, Option<NoteId>>,
    incoming: HashMap<NoteId, Option<NoteId>>,
    editable: bool,
}

impl<'a> Ties<'a> {
    pub(crate) fn new(project: &'a Project, first: usize, count: usize) -> Self {
        let timeline = project.timeline();
        let measures = timeline.measures();
        let score = project.score();
        let mut outgoing = HashMap::new();
        let mut incoming = HashMap::new();
        for tie in score.into_iter().flat_map(Score::ties) {
            unique(&mut outgoing, tie.from(), tie.to());
            unique(&mut incoming, tie.to(), tie.from());
        }
        let editable = linear(timeline)
            && outgoing
                .values()
                .chain(incoming.values())
                .all(Option::is_some);
        let window = measures[first..first + count]
            .iter()
            .enumerate()
            .map(|(index, measure)| {
                let next = measures.get(first + index + 1).map(Measure::id);
                (measure.id(), (measure, next))
            })
            .collect();
        Self {
            timeline,
            score,
            window,
            outgoing,
            incoming,
            editable,
        }
    }

    pub(crate) fn editable(&self) -> bool {
        self.editable
    }

    pub(crate) fn to(&self, note: NoteId) -> Option<NoteId> {
        Self::unambiguous(note, &self.outgoing, &self.incoming)
    }

    pub(crate) fn from(&self, note: NoteId) -> Option<NoteId> {
        Self::unambiguous(note, &self.incoming, &self.outgoing)
    }

    pub(crate) fn is_endpoint(&self, note: NoteId) -> bool {
        self.incoming.contains_key(&note) || self.outgoing.contains_key(&note)
    }

    fn unambiguous(
        note: NoteId,
        side: &HashMap<NoteId, Option<NoteId>>,
        other: &HashMap<NoteId, Option<NoteId>>,
    ) -> Option<NoteId> {
        let partner = (*side.get(&note)?)?;
        (other.get(&partner) == Some(&Some(note))).then_some(partner)
    }

    pub(crate) fn candidates(&self) -> HashMap<NoteId, NoteId> {
        if !self.can_add() {
            return HashMap::new();
        }
        let mut candidates: HashMap<_, _> = self
            .score
            .into_iter()
            .flat_map(Score::parts)
            .flat_map(|part| part.staves())
            .flat_map(|staff| staff.voices())
            .flat_map(|voice| voice.events().windows(2))
            .filter_map(|pair| self.matches(&pair[0], &pair[1]))
            .flatten()
            .filter(|(from, to)| !blocks_tie_candidate(from) && !blocks_tie_candidate(to))
            .map(|(from, to)| (from.id(), to.id()))
            .collect();
        let mut endpoints = self.transition_endpoints().peekable();
        if !candidates.is_empty() && endpoints.peek().is_some() {
            // A tie may offer a destination in the next bar outside the
            // page. Consider both ends of each already chosen candidate.
            let possible: HashSet<_> = candidates
                .iter()
                .flat_map(|(&from, &to)| [from, to])
                .collect();
            let occupied: HashSet<_> = endpoints.filter(|id| possible.contains(id)).collect();
            candidates.retain(|from, to| !occupied.contains(from) && !occupied.contains(to));
        }
        candidates
    }

    fn transition_endpoints(&self) -> impl Iterator<Item = NoteId> + '_ {
        self.score
            .into_iter()
            .flat_map(Score::transitions)
            .flat_map(|edge| [edge.from(), edge.to()])
    }

    pub(crate) fn command(
        &self,
        voice: VoiceSlot,
        from: NoteId,
        to: NoteId,
        enabled: bool,
    ) -> Result<Command, Refusal> {
        if !self.editable {
            return Err(refuse(
                "tieEditingUnavailable",
                "Edit ties in written performance order without repeats or branching ties.",
            ));
        }
        let removes_existing = !enabled && self.to(from) == Some(to);
        let events = self
            .score
            .and_then(|score| score.voice(voice))
            .map(|voice| voice.events());
        let Some((events, index)) = events.and_then(|events| {
            let index = events.iter().position(|event| {
                self.window.contains_key(&event.position().measure())
                    && event.notes().iter().any(|note| {
                        // A validated tie stays in one voice. Its visible destination
                        // can authorize removal of this exact edge across a page boundary.
                        note.id() == from || (removes_existing && note.id() == to)
                    })
            })?;
            Some((events, index))
        }) else {
            return Err(refuse(
                "tieSourceUnavailable",
                "Select the source note on the active staff and voice.",
            ));
        };
        if removes_existing {
            return Ok(Command::RemoveTie { from, to });
        }
        if enabled
            && self.can_add()
            && let Some(next) = events.get(index + 1)
            && let Some(mut links) = self.matches(&events[index], next)
            && links.any(|(source, target)| (source.id(), target.id()) == (from, to))
            && !self.transition_endpoints().any(|id| id == from || id == to)
        {
            return Ok(Command::AddTie {
                from: NoteRef::Existing(from),
                to: NoteRef::Existing(to),
            });
        }
        Err(if enabled {
            refuse(
                "tieUnavailable",
                "Choose a note followed immediately by one matching, untied destination in the same voice.",
            )
        } else {
            refuse(
                "tieUnavailable",
                "Select the source of the tie you want to remove.",
            )
        })
    }

    fn can_add(&self) -> bool {
        self.editable
            && self
                .score
                .is_some_and(|score| score.ties().len() < Score::MAX_TIES)
    }

    fn matches<'b>(
        &'b self,
        first: &'b Event,
        second: &'b Event,
    ) -> Option<impl Iterator<Item = (&'b Note, &'b Note)> + 'b> {
        if !self.contiguous(first, second) || first.is_rest() || second.is_rest() {
            return None;
        }
        let mut pitches = HashMap::new();
        let mut strings = HashMap::new();
        for note in second.notes() {
            if let Some(midi) = pitched_midi(note) {
                unique(&mut pitches, midi, note);
                if let Some(stop) = note.fingering() {
                    unique(&mut strings, (midi, stop.string()), note);
                }
            }
        }
        Some(first.notes().iter().filter_map(move |note| {
            let from = note.id();
            if self.outgoing.contains_key(&from) {
                return None;
            }
            let midi = pitched_midi(note)?;
            let to = note
                .fingering()
                .and_then(|stop| strings.get(&(midi, stop.string())))
                .or_else(|| pitches.get(&midi))
                .copied()
                .flatten()?;
            // Choose the matching tone before checking occupancy. A populated
            // same-string destination must never redirect a tie to a unison.
            (!self.incoming.contains_key(&to.id())).then_some((note, to))
        }))
    }

    fn contiguous(&self, first: &Event, second: &Event) -> bool {
        let source = first.position().measure();
        let target = second.position();
        let Some(&(measure, next)) = self.window.get(&source) else {
            return false;
        };
        if source == target.measure() {
            return first.end() == target.offset();
        }
        next == Some(target.measure())
            && first.end().value() == measure.actual_length().value()
            && target.offset() == LocalOffset::ZERO
            && self
                .timeline
                .position(Occurrence::new(source, 1).expect("first pass"), first.end())
                == self
                    .timeline
                    .start_of(Occurrence::new(target.measure(), 1).expect("first pass"))
    }
}

pub(crate) fn linear(timeline: &Timeline) -> bool {
    timeline.is_linear()
}

/// The written pitch and stop MusicXML can preserve together on a tie.
pub(crate) fn musicxml_tone(note: &NoteDescription) -> Option<(SpelledPitch, Fingering)> {
    Some((note.written()?, note.fingering()?))
}

fn pitched_midi(note: &Note) -> Option<u8> {
    match note.content() {
        NoteContent::Fretted(fretted)
            if fretted.articulation() == Some(FrettedArticulation::Dead) =>
        {
            None
        }
        _ => note.sounding().map(|pitch| pitch.midi()),
    }
}

fn blocks_tie_candidate(note: &Note) -> bool {
    matches!(note.content(), NoteContent::Fretted(fretted)
        if fretted.bend().is_some()
            || fretted.articulation().is_some_and(FrettedArticulation::requires_playable_stop))
}

fn unique<K: Eq + Hash, V>(map: &mut HashMap<K, Option<V>>, key: K, value: V) {
    map.entry(key)
        .and_modify(|unique| *unique = None)
        .or_insert(Some(value));
}

#[cfg(test)]
mod tests {
    use librecompose_project_core::{Rational, Tie};
    use serde_json::{Value as Json, json};

    use super::*;
    use crate::{Host, PageRequest};

    fn question(first: usize, count: usize) -> Json {
        json!({"first":first,"count":count,"voice":1,"step":{"base":"quarter","dots":0}})
    }

    fn call(host: &mut Host, request: Json) -> Json {
        serde_json::from_str(&host.answer(&request.to_string())).unwrap()
    }

    fn submit(page: &Json, request: Json, operation: u128, edits: Vec<Json>) -> Json {
        json!({"call":"submit","page":request,"intent":{
            "session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":format!("{operation:032x}"),"action":{"do":"edit","edits":edits}
        }})
    }

    fn guitar(with_sibling: bool) -> Project {
        let mut host = Host::default();
        let request = question(1, 3);
        let opened = call(
            &mut host,
            json!({"call":"open","score":"guitar","page":request}),
        );
        let page = &opened["ok"];
        let notes = [(0, "3"), (1, "0"), (1, "1"), (2, "0")].map(|(bar, onset)| {
            json!({"do":"insertFret","at":{
                "staff":page["staff"],"voice":1,"measure":page["score"]["measures"][bar]["measure"],"onset":onset
            },"value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":0}})
        });
        let result = call(&mut host, submit(page, request.clone(), 1, notes.to_vec()));
        assert_eq!(result["ok"]["reply"]["result"], "done", "{result}");
        if with_sibling {
            let page = &result["ok"]["page"];
            let event = &cell(page, 0, 3)["event"];
            let chord = call(
                &mut host,
                submit(
                    page,
                    request,
                    2,
                    vec![json!({"do":"addFret","event":event,"stop":{"string":2,"fret":1}})],
                ),
            );
            assert_eq!(chord["ok"]["reply"]["result"], "done", "{chord}");
        }
        host.legacy_session().unwrap().snapshot().clone()
    }

    fn project_page(host: &mut Host, project: Project, first: usize, count: usize) -> Json {
        let request: PageRequest = serde_json::from_value(question(first, count)).unwrap();
        serde_json::to_value(host.open_project(project, &request).unwrap()).unwrap()
    }

    fn cell(page: &Json, bar: usize, index: usize) -> &Json {
        &page["score"]["parts"][0]["staves"][0]["bars"][bar]["voices"][0]["cells"][index]
    }

    fn tone(page: &Json, bar: usize, index: usize, string: u8) -> &Json {
        cell(page, bar, index)["notes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tone| tone["stop"]["string"] == string)
            .unwrap()
    }

    fn note(page: &Json, bar: usize, index: usize) -> &Json {
        tone(page, bar, index, 1)
    }

    #[test]
    fn page_edge_can_name_the_next_note_without_issuing_other_hidden_names() {
        let mut host = Host::default();
        let page = project_page(&mut host, guitar(false), 1, 1);
        let source = note(&page, 0, 3);
        assert_eq!(source["note"], "s1n1");
        assert_eq!(source["tieCandidate"], "s1n2");
        assert!(source.get("tieEndpoint").is_none());
        assert_eq!(page["score"]["measures"].as_array().unwrap().len(), 1);
        let tie = |to: &Json| json!({"do":"setTie","from":source["note"],"to":to,"enabled":true});
        let attempted = call(
            &mut host,
            submit(&page, question(1, 1), 1, vec![tie(&json!("s1n3"))]),
        );
        assert_eq!(attempted["error"]["reason"], "unknownName");
        let request = submit(&page, question(1, 1), 2, vec![tie(&source["tieCandidate"])]);
        let result = call(&mut host, request);
        assert_eq!(result["ok"]["reply"]["result"], "done", "{result}");
        let after = &result["ok"]["page"];
        assert_eq!(after["caret"], page["caret"]);
        assert_eq!(note(after, 0, 3)["tieTo"], source["tieCandidate"]);
        assert!(note(after, 0, 3).get("tieEndpoint").is_none());
        let next = call(
            &mut host,
            json!({"call":"read","session":"s1","page":question(2, 1)}),
        );
        assert_eq!(note(&next["ok"], 0, 0)["tieFrom"], source["note"]);
        assert!(note(&next["ok"], 0, 0).get("tieEndpoint").is_none());
        assert_eq!(
            note(&next["ok"], 0, 0)["tieCandidate"],
            note(&next["ok"], 0, 1)["note"]
        );
    }

    #[test]
    fn nonlinear_form_projects_only_unambiguous_existing_edges_and_blocks_edits() {
        let project = guitar(true);
        let original = |bar: usize, beat| {
            let measure = project.timeline().measures()[bar].id();
            let onset = Rational::new(beat, 1).unwrap();
            project
                .describe_notes()
                .find(|note| {
                    note.position.measure() == measure
                        && note.position.offset().value() == onset
                        && note.fingering().unwrap().string().get() == 1
                })
                .unwrap()
                .note
        };
        let (source, middle, tail, alternate) = (
            original(0, 3),
            original(1, 0),
            original(1, 1),
            original(2, 0),
        );
        let mut form = project.timeline().form().collect::<Vec<_>>();
        form.insert(2, form[0]);
        let timeline = project.timeline().clone().with_form(form).unwrap();
        for branch in [false, true] {
            let mut ties = vec![Tie::new(source, middle), Tie::new(middle, tail)];
            if branch {
                ties.push(Tie::new(source, alternate));
            }
            let score = project.score().unwrap().clone().with_ties(ties).unwrap();
            let repeated = Project::new(project.id(), timeline.clone(), Some(score)).unwrap();
            let mut host = Host::default();
            let page = project_page(&mut host, repeated, 1, 3);
            assert_eq!(page["score"]["tieEditingUnavailable"], true);
            let first = note(&page, 0, 3);
            let middle = note(&page, 1, 0);
            let tail = note(&page, 1, 1);
            let alternate = note(&page, 2, 0);
            let sibling = tone(&page, 0, 3, 2);
            assert_eq!(sibling["stop"], json!({"string":2,"fret":1}));
            if branch {
                for hidden in [first, alternate] {
                    assert!(hidden.get("tieFrom").is_none());
                    assert!(hidden.get("tieTo").is_none());
                    assert!(hidden.get("tieCandidate").is_none());
                }
                assert!(middle.get("tieFrom").is_none());
            } else {
                assert_eq!(first["tieTo"], middle["note"]);
                assert_eq!(middle["tieFrom"], first["note"]);
            }
            assert_eq!(middle["tieTo"], tail["note"]);
            assert_eq!(tail["tieFrom"], middle["note"]);
            assert!(middle.get("tieCandidate").is_none());
            let removed = call(
                &mut host,
                submit(
                    &page,
                    question(1, 3),
                    1,
                    vec![
                        json!({"do":"setTie","from":middle["note"],"to":tail["note"],"enabled":false}),
                    ],
                ),
            );
            assert_eq!(
                removed["ok"]["reply"]["refusal"]["reason"],
                "tieEditingUnavailable"
            );
            assert_eq!(removed["ok"]["page"], page);

            if branch {
                for (operation, endpoint, strength) in
                    [(2, first, "slight"), (3, alternate, "wide")]
                {
                    let result = call(
                        &mut host,
                        submit(
                            &page,
                            question(1, 3),
                            operation,
                            vec![
                                json!({"do":"setVibrato","note":endpoint["note"],"vibrato":strength}),
                            ],
                        ),
                    );
                    assert_eq!(result["ok"]["reply"]["result"], "refused", "{result}");
                    assert_eq!(result["ok"]["reply"]["refusal"]["reason"], "vibratoTie");
                    assert_eq!(result["ok"]["page"], page);
                }
                let live = call(
                    &mut host,
                    json!({"call":"read","session":page["score"]["session"],"page":question(1,3)}),
                );
                assert_eq!(live["ok"], page);
                let result = call(
                    &mut host,
                    submit(
                        &page,
                        question(1, 3),
                        4,
                        vec![json!({"do":"setVibrato","note":sibling["note"],"vibrato":"wide"})],
                    ),
                );
                assert_eq!(result["ok"]["reply"]["result"], "done", "{result}");
                let marked = &result["ok"]["page"];
                assert_eq!(marked["caret"], page["caret"]);
                assert_eq!(tone(marked, 0, 3, 2)["vibrato"], "wide");
                assert_eq!(note(marked, 0, 3), first);
                assert_eq!(note(marked, 2, 0), alternate);

                assert_eq!(first["tieEndpoint"], true, "hidden outgoing endpoint");
                assert_eq!(alternate["tieEndpoint"], true, "hidden incoming endpoint");
            } else {
                assert!(first.get("tieEndpoint").is_none());
                assert!(alternate.get("tieEndpoint").is_none());
            }
            assert!(sibling.get("tieEndpoint").is_none());
            assert!(middle.get("tieEndpoint").is_none());
            assert!(tail.get("tieEndpoint").is_none());
        }
    }
}
