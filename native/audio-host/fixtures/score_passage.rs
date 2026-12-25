//! Original, silent score and media fixtures for the A1 score adapter.

use librecompose_audio_handoff::{Epoch, Mode, Setup};
use librecompose_audio_host::lifecycle::{Document, SavedState};
use librecompose_audio_host::score::{PartRoute, Route, Settings, Slot, SourceBinding};
use librecompose_audio_host::{Config, ProcessorState, Target};
use librecompose_project_core::{
    Alteration, Anchor, Capo, Clef, ClefChange, Clip, ClipId, ElapsedTime, Event, EventId,
    Fingering, Fret, InstrumentAssignment, LocalOffset, Measure, MeasureId, MeasurePosition, Media,
    Note, NoteId, NoteValue, Part, PartId, PerformancePosition, Project, ProjectId, Rational,
    SampleRate, Score, SessionId, Source, SourceFrame, SourceId, SourceRange, SpelledPitch, Staff,
    StaffId, Step, StringNumber, TempoChange, TempoMap, TempoMark, Tie, TimeSignature, Timeline,
    Track, TrackId, Voice, VoiceNumber, WrittenValue,
};

pub const PROJECT_RAW: u128 = 0xa101;
pub const SESSION_RAW: u128 = 0xa102;
pub const TAKE_RAW: u128 = 0xa103;
pub const CLIP_RAW: u128 = 0xa104;
pub const PROJECT: ProjectId = match ProjectId::new(PROJECT_RAW) {
    Ok(id) => id,
    Err(_) => panic!("fixture identity"),
};
pub const SESSION: SessionId = match SessionId::new(SESSION_RAW) {
    Ok(id) => id,
    Err(_) => panic!("fixture identity"),
};
pub const GUITAR: PartId = match PartId::new(0xa110) {
    Ok(id) => id,
    Err(_) => panic!("fixture identity"),
};
pub const PIANO: PartId = match PartId::new(0xa111) {
    Ok(id) => id,
    Err(_) => panic!("fixture identity"),
};
pub const EPOCH: Epoch = Epoch(11);
pub const TARGETS: [Target; 2] = [Target { id: 21, bus: 0 }, Target { id: 22, bus: 0 }];
pub const TRACE_CAPACITY: usize = 4096;

pub fn document(project: &Project) -> Document {
    Document {
        project: PROJECT_RAW,
        session: SESSION_RAW,
        revision: project.revision().get(),
    }
}

pub fn setup(rate: u32, period: usize) -> Setup {
    Setup {
        epoch: EPOCH,
        rate,
        inputs: 2,
        outputs: 2,
        queue_frames: 4096,
        slots: 2,
        slot_frames: period,
        mode: Mode::OnePeriodLater,
        lease: 4096,
        hang_limit: 4096,
    }
}

pub fn settings(rate: SampleRate, clips: bool) -> Settings {
    Settings {
        epoch: EPOCH,
        rate,
        graph_revision: 1,
        audio_revision: 1,
        targets: TARGETS,
        latency: 0,
        saved: SavedState::current(ProcessorState::default()),
        limits: Config {
            capacity: 256,
            period_capacity: 1024,
            event_capacity: 2048,
            trace_capacity: TRACE_CAPACITY,
        },
        parts: vec![
            PartRoute {
                part: GUITAR,
                route: Route {
                    slot: Slot::First,
                    channel: 0,
                },
            },
            PartRoute {
                part: PIANO,
                route: Route {
                    slot: Slot::Second,
                    channel: 0,
                },
            },
        ],
        sources: if clips {
            [(TAKE_RAW, Slot::First), (CLIP_RAW, Slot::Second)]
                .into_iter()
                .map(|(raw, slot)| SourceBinding {
                    raw,
                    slot,
                    source: SourceId::new(raw).unwrap(),
                })
                .collect()
        } else {
            vec![]
        },
        sustain: vec![],
    }
}

pub fn q(numerator: i64, denominator: u64) -> PerformancePosition {
    PerformancePosition::new(Rational::new(numerator, denominator).unwrap())
}

pub fn bar(n: u128) -> MeasureId {
    MeasureId::new(n).unwrap()
}

pub fn at(n: u128, offset: i64) -> MeasurePosition {
    MeasurePosition::new(bar(n), LocalOffset::new(q(offset, 1).quarters()).unwrap())
}

pub fn value(base: NoteValue) -> WrittenValue {
    WrittenValue::new(base, 0).unwrap()
}

pub fn tempo(qpm: i64) -> TempoMark {
    TempoMark::quarter(q(qpm, 1).quarters()).unwrap()
}

pub fn bars(n: u128) -> Timeline {
    let meter = TimeSignature::new(4, 4).unwrap();
    Timeline::new((1..=n).map(|id| Measure::with_time_signature(bar(id), meter))).unwrap()
}

pub fn event(id: u128, position: MeasurePosition, length: NoteValue, notes: &[Note]) -> Event {
    Event::chord(
        EventId::new(id).unwrap(),
        position,
        value(length),
        notes.iter().cloned(),
    )
    .unwrap()
}

pub fn staff(id: u128, clef: Clef, events: impl IntoIterator<Item = Event>) -> Staff {
    Staff::new(
        StaffId::new(id).unwrap(),
        [Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap()],
    )
    .unwrap()
    .with_clefs([ClefChange::new(at(1, 0), clef)])
    .unwrap()
}

pub fn pitch(step: Step, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, Alteration::Natural, octave).unwrap()
}

fn guitar_note(id: u128, step: Step, octave: i8, string: u8) -> Note {
    Note::fretted(
        NoteId::new(id).unwrap(),
        pitch(step, octave),
        Fingering::new(StringNumber::new(string).unwrap(), Fret::OPEN),
    )
}

pub fn passage(rate: SampleRate, initial_qpm: i64, clips: bool, repetitions: usize) -> Project {
    use Clef::{Bass, Treble, TrebleOctaveDown};
    use NoteValue::Quarter;
    use Step::{B, C, E};

    let timeline = bars(8)
        .with_form((0..repetitions).flat_map(|_| (1..=8).map(bar)))
        .unwrap()
        .with_tempo(
            TempoMap::new([
                TempoChange::new(q(0, 1), tempo(initial_qpm)),
                TempoChange::new(q(16, 1), tempo(96)),
            ])
            .unwrap(),
        );
    let g = |id| guitar_note(id, E, 4, 1);
    let guitar = Part::new(
        GUITAR,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff(
            1,
            TrebleOctaveDown,
            [
                event(1, at(1, 0), Quarter, &[g(1)]),
                event(2, at(1, 2), Quarter, &[g(2), guitar_note(3, B, 3, 2)]),
                // Two halves present one sustained attack across the full bar.
                event(3, at(5, 0), NoteValue::Half, &[g(4)]),
                event(4, at(5, 2), NoteValue::Half, &[g(5)]),
                event(5, at(6, 0), Quarter, &[g(6)]),
                event(6, at(8, 3), Quarter, &[g(7)]),
            ],
        )],
    )
    .unwrap();
    let p = |id, step, octave| Note::pitched(NoteId::new(id).unwrap(), pitch(step, octave));
    let piano = Part::new(
        PIANO,
        InstrumentAssignment::piano(),
        [
            staff(
                2,
                Treble,
                [event(7, at(2, 0), Quarter, &[p(8, C, 4), p(9, E, 4)])],
            ),
            staff(3, Bass, [event(8, at(2, 0), Quarter, &[p(10, C, 3)])]),
        ],
    )
    .unwrap();
    let score = Score::new([guitar, piano])
        .unwrap()
        .with_ties([Tie::new(NoteId::new(4).unwrap(), NoteId::new(5).unwrap())])
        .unwrap();
    let media = if clips {
        let take = Source::new(SourceId::new(TAKE_RAW).unwrap(), rate, 1024).unwrap();
        let clip = Source::new(SourceId::new(CLIP_RAW).unwrap(), rate, 512).unwrap();
        let range =
            |start, end| SourceRange::new(SourceFrame::new(start), SourceFrame::new(end)).unwrap();
        let track = Track::new(
            TrackId::new(1).unwrap(),
            [
                Clip::new(
                    ClipId::new(1).unwrap(),
                    take.id(),
                    range(0, 1024),
                    Anchor::Elapsed(ElapsedTime::from_seconds(q(8, 1).quarters())),
                ),
                Clip::new(
                    ClipId::new(2).unwrap(),
                    clip.id(),
                    range(0, 512),
                    Anchor::Beat(q(16, 1)),
                ),
            ],
        )
        .unwrap();
        Media::new([take, clip], [track]).unwrap()
    } else {
        Media::default()
    };
    Project::with_media(PROJECT, timeline, Some(score), media).unwrap()
}
