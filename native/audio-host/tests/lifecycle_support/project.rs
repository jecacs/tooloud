use librecompose_project_core::{
    Action, Alteration, Anchor, Capo, Clip, ClipId, Command, CommandService, ElapsedTime, Event,
    EventId, Fingering, Fret, InstrumentAssignment, LocalOffset, Measure, MeasureId,
    MeasurePosition, Media, Note, NoteId, NoteValue, Occurrence, OccurrenceLink, OperationId,
    OrdinaryLength, Part, PartId, PerformancePosition, Playability, Project, ProjectId, Rational,
    Request, Revision, SampleRate, Score, SessionId, Source, SourceFrame, SourceId, SourceRange,
    SpelledPitch, Staff, StaffId, Step, StringNumber, TempoMark, Timeline, Track, TrackId, Voice,
    VoiceNumber, WrittenValue,
};

pub const PROJECT: u128 = 0xa301;
pub const SESSION: u128 = 0xa302;
pub const NOTE: u128 = 0xa303;
pub const EVENT: u128 = 0xa304;
pub const TAKE: u128 = 0xa305;
pub const CLIP: u128 = 0xa306;
pub const TAKE_SOURCE: u128 = 0xa307;
pub const CLIP_SOURCE: u128 = 0xa308;

pub fn quarter(numerator: i64, denominator: u64) -> PerformancePosition {
    PerformancePosition::new(Rational::new(numerator, denominator).unwrap())
}

pub fn bar(number: u128) -> MeasureId {
    MeasureId::new(0xa310 + number).unwrap()
}

pub fn bars(count: u128) -> Timeline {
    let length = OrdinaryLength::new(Rational::new(4, 1).unwrap()).unwrap();
    Timeline::new((1..=count).map(|number| Measure::new(bar(number), length))).unwrap()
}

/// One marker note and two silent source ranges on a form that repeats.
pub fn repeated_project() -> Project {
    let timeline = bars(4)
        .with_form([1, 2, 3, 4, 1, 2, 3, 4].map(bar))
        .unwrap();
    let note = Note::fretted(
        NoteId::new(NOTE).unwrap(),
        SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap(),
        Fingering::new(StringNumber::new(1).unwrap(), Fret::OPEN),
    );
    let event = Event::new(
        EventId::new(EVENT).unwrap(),
        MeasurePosition::new(bar(2), LocalOffset::ZERO),
        WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
        note,
    )
    .unwrap();
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), [event]).unwrap();
    let staff = Staff::new(StaffId::new(0xa320).unwrap(), [voice]).unwrap();
    let part = Part::new(
        PartId::new(0xa321).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff],
    )
    .unwrap();
    let range = |frames| SourceRange::new(SourceFrame::new(0), SourceFrame::new(frames)).unwrap();
    let take = Clip::new(
        ClipId::new(TAKE).unwrap(),
        SourceId::new(TAKE_SOURCE).unwrap(),
        range(768_000),
        Anchor::Elapsed(ElapsedTime::from_seconds(Rational::new(0, 1).unwrap())),
    );
    let position = quarter(20, 1);
    let clip = Clip::new(
        ClipId::new(CLIP).unwrap(),
        SourceId::new(CLIP_SOURCE).unwrap(),
        range(96_000),
        Anchor::Beat(position),
    )
    .with_link(OccurrenceLink::new(
        Occurrence::new(bar(2), 2).unwrap(),
        position,
    ));
    let rate = SampleRate::new(48_000).unwrap();
    let media = Media::new(
        [
            Source::new(SourceId::new(TAKE_SOURCE).unwrap(), rate, 768_000).unwrap(),
            Source::new(SourceId::new(CLIP_SOURCE).unwrap(), rate, 96_000).unwrap(),
        ],
        [Track::new(TrackId::new(0xa322).unwrap(), [take, clip]).unwrap()],
    )
    .unwrap();
    Project::with_media(
        ProjectId::new(PROJECT).unwrap(),
        timeline,
        Some(Score::new([part]).unwrap()),
        media,
    )
    .unwrap()
}

pub fn service() -> CommandService {
    CommandService::open(repeated_project(), SessionId::new(SESSION).unwrap())
}

pub fn request(expected: u64, operation: u128, action: Action) -> Request {
    Request {
        project: ProjectId::new(PROJECT).unwrap(),
        session: SessionId::new(SESSION).unwrap(),
        expected: Revision::new(expected),
        operation: OperationId::new(operation).unwrap(),
        action,
    }
}

pub fn change_tempo(at: PerformancePosition, qpm: i64) -> Action {
    Action::Edit {
        commands: vec![Command::SetTempo {
            at,
            mark: TempoMark::quarter(Rational::new(qpm, 1).unwrap()).unwrap(),
        }],
        playability: Playability::Report,
    }
}

pub fn frames_at(project: &Project, rate: u32) -> [i64; 3] {
    [16, 20, 32].map(|beat| {
        project
            .timeline()
            .tempo()
            .frame(quarter(beat, 1), SampleRate::new(rate).unwrap())
            .unwrap()
            .get()
    })
}
