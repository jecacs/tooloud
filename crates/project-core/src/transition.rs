//! Written relations between two independently sounding fretted tones.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::num::NonZeroU128;

use crate::identity::IdentityValue;

use crate::{
    Event, Fingering, FrettedInstrument, GraceEvent, LocalOffset, MeasureId, Note, NoteContent,
    NoteId, OrdinaryLength, Score, StructureError, Timeline, TransitionVisits, VoiceSlot,
};

/// The written technique connecting two ordinary fretted tones.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TransitionKind {
    /// Slide between different frets with a new attack on the destination.
    ShiftSlide,
    /// Slide between different frets in legato notation.
    LegatoSlide,
    /// Ascending hammer-on.
    HammerOn,
    /// Descending pull-off.
    PullOff,
}

impl TransitionKind {
    pub(crate) const fn permits(self, ascending: bool) -> bool {
        match self {
            Self::ShiftSlide | Self::LegatoSlide => true,
            Self::HammerOn => ascending,
            Self::PullOff => !ascending,
        }
    }
}

/// A written technique on an ordered pair of note identities.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FrettedTransition {
    from: NoteId,
    to: NoteId,
    kind: TransitionKind,
}

impl FrettedTransition {
    /// Constructs a written relation. A project validates its two endpoints.
    pub const fn new(from: NoteId, to: NoteId, kind: TransitionKind) -> Self {
        Self { from, to, kind }
    }

    /// The note that begins the technique.
    pub const fn from(self) -> NoteId {
        self.from
    }

    /// The note that ends the technique.
    pub const fn to(self) -> NoteId {
        self.to
    }

    /// How these two notes are connected in the score.
    pub const fn kind(self) -> TransitionKind {
        self.kind
    }
}

/// Indexed eligibility for candidate pairs on a validated score. Building the
/// index visits the chosen lane(s) once. A pair lookup does not scan the score.
pub struct FrettedTransitionIndex {
    tones: HashMap<NoteId, TransitionTone>,
    links: TransitionLinks,
    transition_count: usize,
    visits: Option<TransitionVisits>,
}

impl FrettedTransitionIndex {
    /// Indexes every voice on a validated score and its timeline.
    pub fn new(score: &Score, timeline: &Timeline) -> Self {
        Self::build(score, timeline, None, None)
    }

    /// Indexes only the requested voice of a validated score and its timeline.
    pub fn for_voice(score: &Score, timeline: &Timeline, voice: VoiceSlot) -> Self {
        Self::build(score, timeline, Some(voice), None)
    }

    /// Indexes only the requested written measures in all score voices. The
    /// score and timeline must be validated together. The global transition
    /// count still controls admission even when the window omits relations.
    /// Include the adjacent measures to look up pairs crossing either edge
    /// of a displayed window.
    pub fn for_window(score: &Score, timeline: &Timeline, measures: &[MeasureId]) -> Self {
        let mut tones = HashMap::new();
        let visits = timeline.transition_visits();
        if !measures.is_empty()
            && let Some(visits) = &visits
        {
            let rank = |id| visits.rank(id);
            let mut measures: Vec<_> = measures.iter().copied().filter_map(rank).collect();
            measures.sort_unstable();
            measures.dedup();
            for part in score.parts() {
                let Some(instrument) = part.instrument().fretted() else {
                    continue;
                };
                for staff in part.staves() {
                    for voice in staff.voices() {
                        let slot = VoiceSlot::new(staff.id(), voice.number());
                        let events = voice.events();
                        for &measure in &measures {
                            let start = events.partition_point(|event| {
                                rank(event.position().measure()) < Some(measure)
                            });
                            for event in events[start..].iter().take_while(|event| {
                                rank(event.position().measure()) == Some(measure)
                            }) {
                                index_event(
                                    &mut tones,
                                    slot,
                                    event,
                                    instrument,
                                    voice.grace_events(),
                                    (timeline, visits),
                                    None,
                                );
                            }
                        }
                    }
                }
            }
        }
        Self::for_tones(score, tones, visits)
    }

    /// Lists eligible source and destination pairs with their ascending flag
    /// in an unspecified order. It uses only tones retained by this index.
    pub fn candidates(&self) -> impl Iterator<Item = (NoteId, NoteId, bool)> + '_ {
        let positions: HashMap<_, _> = self
            .tones
            .iter()
            .map(|(&id, tone)| ((tone.slot, tone.onset, tone.fingering.string()), id))
            .collect();
        self.tones.iter().filter_map(move |(&from, tone)| {
            let &to = positions.get(&(tone.slot, tone.destination, tone.fingering.string()))?;
            self.direction(from, to)
                .map(|ascending| (from, to, ascending))
        })
    }

    /// Returns whether an eligible pair ascends. A valid descending pair
    /// returns `Some(false)`. An existing exact pair can change kind even at
    /// capacity. Neither endpoint can be redirected from its current partner.
    pub fn direction(&self, from: NoteId, to: NoteId) -> Option<bool> {
        if self.transition_count >= Score::MAX_TRANSITIONS && self.links.get(from, to).is_none() {
            return None;
        }
        if !self.links.accepts(from, to) {
            return None;
        }
        self.tones
            .get(&from)?
            .direction_to(*self.tones.get(&to)?, self.visits.as_ref()?)
    }

    fn build(
        score: &Score,
        timeline: &Timeline,
        only_voice: Option<VoiceSlot>,
        only_notes: Option<&HashSet<NoteId>>,
    ) -> Self {
        let mut tones = HashMap::new();
        let visits = timeline.transition_visits();
        if let Some(visits) = &visits {
            for part in score.parts() {
                let Some(instrument) = part.instrument().fretted() else {
                    continue;
                };
                for staff in part.staves() {
                    for voice in staff.voices() {
                        let slot = VoiceSlot::new(staff.id(), voice.number());
                        if only_voice.is_some_and(|wanted| wanted != slot) {
                            continue;
                        }
                        for event in voice.events() {
                            index_event(
                                &mut tones,
                                slot,
                                event,
                                instrument,
                                voice.grace_events(),
                                (timeline, visits),
                                only_notes,
                            );
                        }
                    }
                }
            }
        }
        Self::for_tones(score, tones, visits)
    }

    fn for_tones(
        score: &Score,
        mut tones: HashMap<NoteId, TransitionTone>,
        visits: Option<TransitionVisits>,
    ) -> Self {
        let mut links = TransitionLinks::default();
        if !tones.is_empty() {
            for tie in score.ties() {
                tones.remove(&tie.from());
                tones.remove(&tie.to());
            }
            for &edge in score.transitions() {
                if tones.contains_key(&edge.from()) || tones.contains_key(&edge.to()) {
                    links.set(edge);
                }
            }
        }
        Self {
            tones,
            links,
            transition_count: score.transitions().len(),
            visits,
        }
    }
}

fn index_event(
    tones: &mut HashMap<NoteId, TransitionTone>,
    slot: VoiceSlot,
    event: &Event,
    instrument: &FrettedInstrument,
    graces: &[GraceEvent],
    (timeline, visits): (&Timeline, &TransitionVisits),
    only_notes: Option<&HashSet<NoteId>>,
) {
    let mut notes = event
        .notes()
        .iter()
        .filter(|note| only_notes.is_none_or(|wanted| wanted.contains(&note.id())))
        .peekable();
    if notes.peek().is_some()
        && let Some(rank) = visits.rank(event.position().measure())
    {
        let length = timeline.measures()[rank].actual_length();
        let timing = TransitionTiming::new(event, rank, length, graces, |id| visits.rank(id));
        for note in notes {
            if let Some(tone) = TransitionTone::new(slot, event, note, instrument, timing) {
                tones.insert(note.id(), tone);
            }
        }
    }
}

/// Checks persisted transitions after the ordinary score, ties and media have
/// been validated. An unmarked score takes no extra notes or grace pass.
pub(crate) fn validate(score: &Score, timeline: &Timeline) -> Result<(), StructureError> {
    let edges = score.transitions();
    if edges.is_empty() {
        return Ok(());
    }
    if edges.len() > Score::MAX_TRANSITIONS {
        return Err(StructureError::TooManyTransitions);
    }
    let endpoints = edges
        .iter()
        .flat_map(|edge| [edge.from(), edge.to()])
        .collect();
    let index = FrettedTransitionIndex::build(score, timeline, None, Some(&endpoints));
    if index.links.len() != edges.len() || index.links.incoming.len() != edges.len() {
        return Err(StructureError::InvalidTransition);
    }
    for &edge in edges {
        if !index
            .direction(edge.from(), edge.to())
            .is_some_and(|up| edge.kind().permits(up))
        {
            return Err(StructureError::InvalidTransition);
        }
    }
    Ok(())
}

/// One outgoing and one incoming edge per note, in stable source order.
#[derive(Clone, Default)]
pub(crate) struct TransitionLinks {
    outgoing: BTreeMap<NonZeroU128, FrettedTransition>,
    incoming: HashMap<NoteId, NoteId>,
}

impl TransitionLinks {
    pub(crate) fn from_edges(edges: &[FrettedTransition]) -> Self {
        let mut links = Self::default();
        for &edge in edges {
            links.set(edge);
        }
        links
    }

    pub(crate) fn get(&self, from: NoteId, to: NoteId) -> Option<FrettedTransition> {
        self.outgoing
            .get(&from.value())
            .copied()
            .filter(|edge| edge.to() == to)
    }

    pub(crate) fn accepts(&self, from: NoteId, to: NoteId) -> bool {
        self.outgoing
            .get(&from.value())
            .is_none_or(|edge| edge.to() == to)
            && self
                .incoming
                .get(&to)
                .is_none_or(|&existing| existing == from)
    }

    pub(crate) fn contains_note(&self, note: NoteId) -> bool {
        self.outgoing.contains_key(&note.value()) || self.incoming.contains_key(&note)
    }

    pub(crate) fn len(&self) -> usize {
        self.outgoing.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.outgoing.is_empty()
    }

    pub(crate) fn edges(&self) -> impl ExactSizeIterator<Item = FrettedTransition> + '_ {
        self.outgoing.values().copied()
    }

    pub(crate) fn set(&mut self, edge: FrettedTransition) {
        self.outgoing.insert(edge.from().value(), edge);
        self.incoming.insert(edge.to(), edge.from());
    }

    pub(crate) fn remove(&mut self, edge: FrettedTransition) {
        self.outgoing.remove(&edge.from().value());
        self.incoming.remove(&edge.to());
    }

    pub(crate) fn forget_note(&mut self, note: NoteId) {
        if let Some(&edge) = self.outgoing.get(&note.value()) {
            self.remove(edge);
        }
        if let Some(from) = self.incoming.get(&note)
            && let Some(&edge) = self.outgoing.get(&from.value())
        {
            self.remove(edge);
        }
    }
}

/// The facts of an ordinary note used by every transition eligibility check.
#[derive(Clone, Copy)]
pub(crate) struct TransitionTone {
    slot: VoiceSlot,
    onset: WrittenPosition,
    destination: WrittenPosition,
    fingering: Fingering,
    pitch: u8,
    blocked: bool,
}

/// One position in written order, independent of performed time.
type WrittenPosition = (usize, LocalOffset);

/// The attack and the only written position it can connect to.
#[derive(Clone, Copy)]
pub(crate) struct TransitionTiming {
    onset: WrittenPosition,
    destination: WrittenPosition,
    blocked: bool,
}

impl TransitionTiming {
    pub(crate) fn new(
        event: &Event,
        measure: usize,
        actual_length: OrdinaryLength,
        graces: &[GraceEvent],
        rank: impl Fn(MeasureId) -> Option<usize>,
    ) -> Self {
        let onset = (measure, event.position().offset());
        let end = event.end();
        let destination = if end.value() == actual_length.value() {
            (measure + 1, LocalOffset::ZERO)
        } else {
            (measure, end)
        };
        let position = |grace: &GraceEvent| {
            let position = grace.position();
            rank(position.measure()).map(|rank| (rank, position.offset()))
        };
        let next_grace = graces.partition_point(|grace| position(grace) <= Some(onset));
        // Keep the grace's written bar, so both a grace at the bar's end and
        // a grace at the next zero are at or before a cross-bar destination.
        let blocked = graces
            .get(next_grace)
            .and_then(position)
            .is_some_and(|grace| grace <= destination);
        Self {
            onset,
            destination,
            blocked,
        }
    }
}

impl TransitionTone {
    pub(crate) fn new(
        slot: VoiceSlot,
        event: &Event,
        note: &Note,
        instrument: &FrettedInstrument,
        timing: TransitionTiming,
    ) -> Option<Self> {
        let NoteContent::Fretted(tone) = note.content() else {
            return None;
        };
        let fingering = tone.fingering();
        let pitch = tone.sounding().midi();
        if tone.palm_mute()
            || tone.let_ring()
            || tone.articulation().is_some()
            || tone.vibrato().is_some()
            || tone.bend().is_some()
            || event.tremolo_bar_vibrato().is_some()
            || !instrument.fits_fretboard(fingering.fret())
            || instrument.stopped_pitch_number(fingering) != Some(u16::from(pitch))
            || event.notes().iter().any(|other| {
                other.id() != note.id()
                    && other
                        .fingering()
                        .is_some_and(|stop| stop.string() == fingering.string())
            })
        {
            return None;
        }
        Some(Self {
            slot,
            onset: timing.onset,
            destination: timing.destination,
            fingering,
            pitch,
            blocked: timing.blocked,
        })
    }

    pub(crate) fn direction_to(self, other: Self, visits: &TransitionVisits) -> Option<bool> {
        if self.slot != other.slot
            || self.destination != other.onset
            || self.fingering.string() != other.fingering.string()
            || self.blocked
            || !visits.permits_ranks(self.onset.0, other.onset.0)
        {
            return None;
        }
        let frets = self
            .fingering
            .fret()
            .get()
            .cmp(&other.fingering.fret().get());
        match (frets, self.pitch.cmp(&other.pitch)) {
            (Ordering::Less, Ordering::Less) => Some(true),
            (Ordering::Greater, Ordering::Greater) => Some(false),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Alteration, Capo, EventId, Fret, InstrumentAssignment, Measure, MeasurePosition, NoteValue,
        OrdinaryLength, Part, PartId, Project, ProjectId, Rational, SpelledPitch, Staff, StaffId,
        Step, StringNumber, Tie, Voice, VoiceNumber, WrittenValue,
    };

    #[test]
    fn small_window_keeps_only_visible_facts_and_checks_ties_from_outside() {
        let bars = 2048;
        let measure = |n| MeasureId::new(n).unwrap();
        let id = |n| NoteId::new(n).unwrap();
        let timeline = Timeline::new((1..=bars).map(|n| {
            Measure::new(
                measure(n),
                OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap(),
            )
        }))
        .unwrap();
        let tone = |n, step, octave, string, fret| {
            Note::fretted(
                id(n),
                SpelledPitch::new(step, Alteration::Natural, octave).unwrap(),
                Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret)),
            )
        };
        let mut events = Vec::new();
        let mut ties = Vec::new();
        let mut links = Vec::new();
        for n in 1..=bars {
            let at = |beat| {
                MeasurePosition::new(
                    measure(n),
                    LocalOffset::new(Rational::new(beat, 1).unwrap()).unwrap(),
                )
            };
            let chord = |beat, notes| {
                Event::chord(
                    EventId::new(n * 4 + beat as u128).unwrap(),
                    at(beat),
                    WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
                    notes,
                )
                .unwrap()
            };
            let base = n * 5;
            events.extend([
                chord(
                    0,
                    vec![
                        tone(base, Step::E, 4, 1, 0),
                        tone(base + 1, Step::B, 3, 2, 0),
                    ],
                ),
                chord(
                    1,
                    vec![
                        tone(base + 2, Step::G, 4, 1, 3),
                        tone(base + 3, Step::C, 4, 2, 1),
                    ],
                ),
                chord(3, vec![tone(base + 4, Step::B, 3, 2, 0)]),
            ]);
            links.push(FrettedTransition::new(
                id(base),
                id(base + 2),
                TransitionKind::ShiftSlide,
            ));
            if n > 1 {
                ties.push(Tie::new(id(base - 1), id(base + 1)));
            }
        }
        let staff = StaffId::new(1).unwrap();
        let voice = VoiceNumber::new(1).unwrap();
        let second_voice = VoiceNumber::new(2).unwrap();
        let visible = bars - 1;
        let other_tone = bars * 5 + 6;
        let second_events = [1, visible].into_iter().flat_map(|bar| {
            let from = other_tone + bar * 2;
            [(0, Step::G, 0), (1, Step::A, 2)]
                .into_iter()
                .map(move |(beat, step, fret)| {
                    let number = from + beat as u128;
                    Event::new(
                        EventId::new(number).unwrap(),
                        MeasurePosition::new(
                            measure(bar),
                            LocalOffset::new(Rational::new(beat, 1).unwrap()).unwrap(),
                        ),
                        WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
                        tone(number, step, 3, 3, fret),
                    )
                    .unwrap()
                })
        });
        links.push(FrettedTransition::new(
            id(other_tone + visible * 2),
            id(other_tone + visible * 2 + 1),
            TransitionKind::HammerOn,
        ));
        let part = Part::new(
            PartId::new(1).unwrap(),
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            [Staff::new(
                staff,
                [
                    Voice::new(voice, events).unwrap(),
                    Voice::new(second_voice, second_events).unwrap(),
                ],
            )
            .unwrap()],
        )
        .unwrap();
        let score = Score::new([part])
            .unwrap()
            .with_ties(ties)
            .unwrap()
            .with_transitions(links)
            .unwrap();
        let project = Project::new(ProjectId::new(1).unwrap(), timeline, Some(score)).unwrap();
        let score = project.score().unwrap();
        let base = visible * 5;
        let window =
            FrettedTransitionIndex::for_window(score, project.timeline(), &[measure(visible)]);
        assert_eq!(window.tones.len(), 5);
        assert_eq!(window.links.len(), 2);
        assert_eq!(window.links.incoming.len(), 2);
        assert_eq!(window.transition_count, bars as usize + 1);
        assert_eq!(window.direction(id(base + 1), id(base + 3)), None);
        assert_eq!(window.direction(id(5), id(7)), None);
        let second = other_tone + visible * 2;
        assert_eq!(
            window.candidates().collect::<HashSet<_>>(),
            HashSet::from([
                (id(base), id(base + 2), true),
                (id(second), id(second + 1), true),
            ])
        );
    }
}
