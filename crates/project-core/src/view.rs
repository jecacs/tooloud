//! What the holder of a work grant sees of a snapshot.

use std::collections::HashSet;

use crate::project::describe;
use crate::scope::Grant;
use crate::score::NoteInContext;
use crate::{
    ClefChange, Dependency, DynamicMark, Event, FrettedTransition, GraceEvent,
    InstrumentAssignment, KeyChange, Measure, MeasureId, NoteDescription, NoteId, PartId, Project,
    RepeatMarker, StaffId, TempoMap, Tie, Track, VoiceNumber, VoiceSlot, WrittenTempo,
};

/// The facts of one snapshot that a grant lets its holder read.
///
/// It leaves out everything else, also that there is more. Each list follows
/// the order of the project. It is a copy: nothing in it leads back to the
/// snapshot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    /// Every voice of a covered measure, also while it is empty there.
    pub music: Vec<VoiceView>,
    /// The ordinary notes of `music` as notation, tablature and playback show
    /// them.
    pub notes: Vec<NoteDescription>,
    /// The ties between two notes of `music`.
    pub ties: Vec<Tie>,
    /// Written fretted techniques with both endpoints in `music`.
    pub transitions: Vec<FrettedTransition>,
    /// The covered instruments, by part.
    pub instruments: Vec<(PartId, InstrumentAssignment)>,
    /// The covered staff markings.
    pub markings: Vec<StaffView>,
    /// The parts with their staves and voices, when the grant covers
    /// [`Target::ScoreStructure`](crate::Target::ScoreStructure).
    pub parts: Option<Vec<PartView>>,
    /// The measure grid, when covered.
    pub grid: Option<GridView>,
    /// The order in which the measures play, when covered.
    pub form: Option<Vec<MeasureId>>,
    /// The tempo map, when covered.
    pub tempo: Option<TempoMap>,
    /// The covered audio tracks with their clips.
    pub tracks: Vec<Track>,
}

/// The events of one voice within one measure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VoiceView {
    /// The part that holds the voice.
    pub part: PartId,
    /// The voice.
    pub voice: VoiceSlot,
    /// The measure.
    pub measure: MeasureId,
    /// Its ordinary events, by onset.
    pub events: Vec<Event>,
    /// Its grace events, by offset and sequence.
    pub grace_events: Vec<GraceEvent>,
}

/// The markings of one staff.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StaffView {
    /// The staff.
    pub staff: StaffId,
    /// Its clef changes.
    pub clefs: Vec<ClefChange>,
    /// Its written key changes.
    pub key_changes: Vec<KeyChange>,
    /// Its dynamics.
    pub dynamics: Vec<DynamicMark>,
}

/// A part with its staves and voices.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PartView {
    /// The part.
    pub part: PartId,
    /// Its staves with the voices of each.
    pub staves: Vec<(StaffId, Vec<VoiceNumber>)>,
}

/// The measure grid with what is written on it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GridView {
    /// The measures in written order.
    pub measures: Vec<Measure>,
    /// The repeat markers.
    pub repeat_markers: Vec<RepeatMarker>,
    /// The written tempo marks.
    pub written_tempos: Vec<WrittenTempo>,
}

impl View {
    /// Copies what a grant shows of a snapshot.
    pub(crate) fn new(snapshot: &Project, grant: &Grant) -> Self {
        let layout = grant.layout(snapshot);
        let shows = |fact| grant.reads(&layout, fact);
        let timeline = snapshot.timeline();
        let mut view = Self {
            grid: shows(Dependency::Grid).then(|| GridView {
                measures: timeline.measures().to_vec(),
                repeat_markers: timeline.repeat_markers().to_vec(),
                written_tempos: timeline.written_tempos().to_vec(),
            }),
            form: shows(Dependency::Form).then(|| timeline.form().collect()),
            tempo: shows(Dependency::Tempo).then(|| timeline.tempo().clone()),
            tracks: snapshot
                .media()
                .tracks()
                .iter()
                .filter(|track| shows(Dependency::Track(track.id())))
                .cloned()
                .collect(),
            ..Self::default()
        };
        let Some(score) = snapshot.score() else {
            return view;
        };
        view.parts = shows(Dependency::ScoreStructure).then(|| {
            let parts = score.parts().iter();
            parts
                .map(|part| PartView {
                    part: part.id(),
                    staves: part
                        .staves()
                        .iter()
                        .map(|staff| {
                            let voices = staff.voices().iter();
                            (staff.id(), voices.map(|voice| voice.number()).collect())
                        })
                        .collect(),
                })
                .collect()
        });
        for part in score.parts() {
            if shows(Dependency::Instrument(part.id())) {
                view.instruments
                    .push((part.id(), part.instrument().clone()));
            }
            for staff in part.staves() {
                if shows(Dependency::StaffMarkings(staff.id())) {
                    view.markings.push(StaffView {
                        staff: staff.id(),
                        clefs: staff.clefs().to_vec(),
                        key_changes: staff.key_changes().to_vec(),
                        dynamics: staff.dynamics().to_vec(),
                    });
                }
                for voice in staff.voices() {
                    let slot = VoiceSlot::new(staff.id(), voice.number());
                    let mut events = voice.events();
                    let mut graces = voice.grace_events();
                    for measure in timeline.measures().iter().map(Measure::id) {
                        let events =
                            take_first(&mut events, |event| event.position().measure() == measure);
                        let grace_events =
                            take_first(&mut graces, |grace| grace.position().measure() == measure);
                        if !shows(Dependency::Cell {
                            voice: slot,
                            measure,
                        }) {
                            continue;
                        }
                        let notes = events
                            .iter()
                            .flat_map(|event| event.notes().iter().map(move |note| (event, note)));
                        view.notes.extend(notes.filter_map(|(event, note)| {
                            describe(&NoteInContext {
                                part,
                                staff,
                                voice,
                                event,
                                note,
                            })
                        }));
                        view.music.push(VoiceView {
                            part: part.id(),
                            voice: slot,
                            measure,
                            events: events.to_vec(),
                            grace_events: grace_events.to_vec(),
                        });
                    }
                }
            }
        }
        let shown: HashSet<NoteId> = view.notes.iter().map(|shown| shown.note).collect();
        view.ties = score
            .ties()
            .iter()
            .copied()
            .filter(|tie| shown.contains(&tie.from()) && shown.contains(&tie.to()))
            .collect();
        view.transitions = score
            .transitions()
            .iter()
            .copied()
            .filter(|edge| shown.contains(&edge.from()) && shown.contains(&edge.to()))
            .collect();
        view
    }
}

/// Splits the leading items for which `here` holds off a list in grid order.
fn take_first<'a, T>(items: &mut &'a [T], here: impl Fn(&T) -> bool) -> &'a [T] {
    let (first, later) = items.split_at(items.partition_point(here));
    *items = later;
    first
}
