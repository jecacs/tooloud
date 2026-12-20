//! Acceptance tests for M0.5b: the timeline's form and tempo map, media
//! sources and clips, and the playback list.
//!
//! The tests use only the public API. Every frame is a literal worked out by
//! hand from exact seconds, so a faulty conversion cannot also produce the
//! value it is compared with.

use librecompose_project_core::{
    Alteration, Anchor, Capo, Clip, ClipId, ElapsedTime, Event, EventId, Fingering, Fret,
    InstrumentAssignment, LocalOffset, Measure, MeasureId, MeasurePosition, Media, Note, NoteId,
    NoteValue, Occurrence, OccurrenceLink, OrdinaryLength, OutputFrame, Part, PartId,
    PerformancePosition, PlaybackEvent, Project, ProjectId, Rational, SampleRate, Score, Source,
    SourceId, SourceRange, SpelledPitch, Staff, StaffId, Step, StringNumber, StructureError,
    TempoChange, TempoMap, TempoMark, Timeline, Track, TrackId, ValueError, Voice, VoiceNumber,
    WrittenValue,
};

const PROJECT: u128 = 0x7005;
const GUITAR: u128 = 0x2501;
const STAFF: u128 = 0x3501;
const G1_EVENT: u128 = 0x4501;
const G1: u128 = 0x5501;
const TRACK: u128 = 0x8501;
const TAKE_SOURCE: u128 = 0x8601;
const LOOP_SOURCE: u128 = 0x8602;
const TAKE: u128 = 0x8701;
const CLIP: u128 = 0x8702;
const PIECE: u128 = 0x8703;

fn rational(numerator: i64, denominator: u64) -> Rational {
    Rational::new(numerator, denominator).unwrap()
}

fn quarters(value: i64) -> PerformancePosition {
    PerformancePosition::new(rational(value, 1))
}

fn bar(number: u128) -> MeasureId {
    MeasureId::new(0x1500 + number).unwrap()
}

/// Bars 1 to `count` of 4/4.
fn bars(count: u128) -> Vec<Measure> {
    let four = OrdinaryLength::new(rational(4, 1)).unwrap();
    (1..=count)
        .map(|number| Measure::new(bar(number), four))
        .collect()
}

fn rate(hertz: u32) -> SampleRate {
    SampleRate::new(hertz).unwrap()
}

fn quarter_tempo(per_minute: i64) -> TempoMark {
    TempoMark::quarter(rational(per_minute, 1)).unwrap()
}

/// 120 quarter notes per minute, then 96 from bar 5 of 4/4.
fn shared_example_tempo() -> TempoMap {
    TempoMap::new([
        TempoChange::new(PerformancePosition::ORIGIN, quarter_tempo(120)),
        TempoChange::new(quarters(16), quarter_tempo(96)),
    ])
    .unwrap()
}

fn frame(timeline: &Timeline, at: PerformancePosition, hertz: u32) -> i64 {
    timeline.tempo().frame(at, rate(hertz)).unwrap().get()
}

fn start_of(timeline: &Timeline, number: u128, pass: u32) -> PerformancePosition {
    let occurrence = Occurrence::new(bar(number), pass).unwrap();
    timeline.start_of(occurrence).expect("the form plays it")
}

/// `g1`, E4 on the open first string, at the start of `measure`.
fn g1_part(measure: MeasureId) -> Part {
    let note = Note::new(
        NoteId::new(G1).unwrap(),
        SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap(),
        Fingering::new(StringNumber::new(1).unwrap(), Fret::OPEN),
    );
    let event = Event::new(
        EventId::new(G1_EVENT).unwrap(),
        MeasurePosition::new(measure, LocalOffset::ZERO),
        WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
        note,
    )
    .unwrap();
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), [event]);
    let staff = Staff::new(StaffId::new(STAFF).unwrap(), [voice]);
    Part::new(
        PartId::new(GUITAR).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff],
    )
}

fn source(id: u128, hertz: u32, frames: u64) -> Source {
    Source::new(SourceId::new(id).unwrap(), rate(hertz), frames).unwrap()
}

fn clip(id: u128, source: u128, start: u64, end: u64, anchor: Anchor) -> Clip {
    Clip::new(
        ClipId::new(id).unwrap(),
        SourceId::new(source).unwrap(),
        SourceRange::new(start, end).unwrap(),
        anchor,
    )
}

fn seconds(value: i64) -> Anchor {
    Anchor::Elapsed(ElapsedTime::from_seconds(rational(value, 1)))
}

fn track(clips: impl IntoIterator<Item = Clip>) -> Track {
    Track::new(TrackId::new(TRACK).unwrap(), clips)
}

fn project(timeline: Timeline, score: Option<Score>, media: Media) -> Project {
    Project::with_media(ProjectId::new(PROJECT).unwrap(), timeline, score, media).unwrap()
}

/// The clip entries of a playback list as (clip, source frames, output
/// frames).
fn clip_entries(entries: &[PlaybackEvent]) -> Vec<(ClipId, (u64, u64), (i64, i64))> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            PlaybackEvent::Clip {
                clip,
                range,
                start,
                end,
                ..
            } => Some((
                *clip,
                (range.start(), range.end()),
                (start.get(), end.get()),
            )),
            PlaybackEvent::Attack { .. } => None,
        })
        .collect()
}

/// The attacks of a playback list as (note, occurrence pass, frame).
fn attacks(entries: &[PlaybackEvent]) -> Vec<(NoteId, u32, i64)> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            PlaybackEvent::Attack {
                note,
                occurrence,
                frame,
                ..
            } => Some((*note, occurrence.pass(), frame.get())),
            PlaybackEvent::Clip { .. } => None,
        })
        .collect()
}

fn id(value: u128) -> ClipId {
    ClipId::new(value).unwrap()
}

mod timeline {
    use super::*;

    #[test]
    fn bars_of_the_shared_example_start_on_exact_frames_at_both_rates() {
        let timeline = Timeline::new(bars(8))
            .unwrap()
            .with_tempo(shared_example_tempo());

        // Bar 5 at 8 s, bar 6 at 8 + 4 × 0.625 = 10.5 s, the end at
        // 8 + 16 × 0.625 = 18 s.
        let bar_five = start_of(&timeline, 5, 1);
        let bar_six = start_of(&timeline, 6, 1);
        assert_eq!(
            (bar_five, bar_six, timeline.end()),
            (quarters(16), quarters(20), quarters(32))
        );
        assert_eq!(frame(&timeline, bar_five, 48_000), 384_000);
        assert_eq!(frame(&timeline, bar_six, 48_000), 504_000);
        assert_eq!(frame(&timeline, timeline.end(), 48_000), 864_000);
        assert_eq!(frame(&timeline, bar_five, 44_100), 352_800);
        assert_eq!(frame(&timeline, bar_six, 44_100), 463_050);
        assert_eq!(frame(&timeline, timeline.end(), 44_100), 793_800);
    }

    #[test]
    fn a_timeline_without_a_tempo_map_plays_a_quarter_at_120() {
        let timeline = Timeline::new(bars(2)).unwrap();

        assert_eq!(timeline.tempo(), &TempoMap::default());
        assert_eq!(timeline.tempo().changes()[0].mark(), TempoMark::DEFAULT);
        assert_eq!(TempoMark::DEFAULT, quarter_tempo(120));
        // Bar 2 starts at 4 quarters, 2 s.
        assert_eq!(frame(&timeline, start_of(&timeline, 2, 1), 48_000), 96_000);
    }

    #[test]
    fn a_repeated_section_plays_each_written_bar_in_two_occurrences() {
        let order = [1, 2, 3, 4, 1, 2, 3, 4].map(bar);

        let timeline = Timeline::new(bars(4)).unwrap().with_form(order).unwrap();

        assert_eq!(timeline.form().collect::<Vec<_>>(), order);
        assert_eq!(start_of(&timeline, 2, 1), quarters(4));
        assert_eq!(start_of(&timeline, 2, 2), quarters(20));
        assert_eq!(frame(&timeline, quarters(4), 48_000), 96_000);
        assert_eq!(frame(&timeline, quarters(20), 48_000), 480_000);
        assert_eq!(timeline.end(), quarters(32));
        assert_eq!(timeline.start_of(Occurrence::new(bar(2), 3).unwrap()), None);
        let beat_three = LocalOffset::new(rational(2, 1)).unwrap();
        assert_eq!(
            timeline.position(Occurrence::new(bar(2), 2).unwrap(), beat_three),
            Some(quarters(22))
        );
    }

    #[test]
    fn a_form_is_checked_against_the_grid_and_bounded() {
        let timeline = || Timeline::new(bars(2)).unwrap();

        assert_eq!(
            timeline().with_form([]).map(|_| ()),
            Err(StructureError::EmptyForm)
        );
        assert_eq!(
            timeline().with_form([bar(1), bar(9)]).map(|_| ()),
            Err(StructureError::UnknownFormMeasure(bar(9)))
        );
        let too_many = std::iter::repeat_n(bar(1), Timeline::MAX_OCCURRENCES + 1);
        assert_eq!(
            timeline().with_form(too_many).map(|_| ()),
            Err(StructureError::FormTooLong)
        );
        let at_the_limit = std::iter::repeat_n(bar(1), Timeline::MAX_OCCURRENCES);
        assert_eq!(
            timeline()
                .with_form(at_the_limit)
                .map(|timeline| timeline.end()),
            Ok(quarters(4 * 65_536))
        );
        // An order that declares too many entries is refused unread, and one
        // of unknown length is read only one entry past the limit.
        let read = std::cell::Cell::new(0_usize);
        let counted = || {
            read.set(read.get() + 1);
            bar(1)
        };
        let declared = std::iter::repeat_with(counted);
        assert_eq!(
            timeline().with_form(declared).map(|_| ()),
            Err(StructureError::FormTooLong)
        );
        assert_eq!(read.get(), 0);
        let unknown = std::iter::from_fn(|| Some(counted()));
        assert_eq!(
            timeline().with_form(unknown).map(|_| ()),
            Err(StructureError::FormTooLong)
        );
        assert_eq!(read.get(), Timeline::MAX_OCCURRENCES + 1);
        assert_eq!(Occurrence::new(bar(1), 0), Err(ValueError::ZeroPass));
    }

    #[test]
    fn a_new_tempo_or_form_changes_the_music() {
        let start = Timeline::new(bars(4)).unwrap();
        let slower = start
            .clone()
            .with_tempo(TempoMap::constant(quarter_tempo(96)));
        let repeated = start.clone().with_form([1, 2, 1, 2].map(bar)).unwrap();

        assert_ne!(start, slower);
        assert_ne!(start, repeated);
        assert_eq!(
            start,
            start.clone().with_form([1, 2, 3, 4].map(bar)).unwrap()
        );
    }
}

mod media {
    use super::*;

    #[test]
    fn sources_ranges_and_clips_are_checked_with_the_project() {
        let media = |sources: Vec<Source>, clips: Vec<Clip>| Media::new(sources, [track(clips)]);
        let check = |media: Media| {
            Project::with_media(
                ProjectId::new(PROJECT).unwrap(),
                Timeline::new(bars(2)).unwrap(),
                None,
                media,
            )
            .map(|_| ())
        };
        let take = || source(TAKE_SOURCE, 48_000, 96_000);

        assert_eq!(
            Source::new(SourceId::new(1).unwrap(), rate(48_000), 0),
            Err(ValueError::EmptySource)
        );
        assert_eq!(
            SourceRange::new(5, 5),
            Err(ValueError::EmptySourceRange { start: 5, end: 5 })
        );
        assert_eq!(
            check(media(vec![take(), take()], vec![])),
            Err(StructureError::DuplicateSource(
                SourceId::new(TAKE_SOURCE).unwrap()
            ))
        );
        assert_eq!(
            check(media(
                vec![take()],
                vec![clip(TAKE, LOOP_SOURCE, 0, 10, seconds(0))]
            )),
            Err(StructureError::MissingSource {
                clip: id(TAKE),
                source: SourceId::new(LOOP_SOURCE).unwrap(),
            })
        );
        assert_eq!(
            check(media(
                vec![take()],
                vec![clip(TAKE, TAKE_SOURCE, 0, 96_001, seconds(0))]
            )),
            Err(StructureError::RangeBeyondSource {
                clip: id(TAKE),
                end: 96_001,
                frames: 96_000,
            })
        );
        assert_eq!(
            check(media(
                vec![take()],
                vec![
                    clip(TAKE, TAKE_SOURCE, 0, 10, seconds(0)),
                    clip(TAKE, TAKE_SOURCE, 10, 20, seconds(0)),
                ]
            )),
            Err(StructureError::DuplicateClip(id(TAKE)))
        );
        assert_eq!(
            check(media(
                vec![take()],
                vec![clip(TAKE, TAKE_SOURCE, 0, 96_000, seconds(0))]
            )),
            Ok(())
        );
    }

    #[test]
    fn a_link_must_name_an_occurrence_where_the_form_places_it() {
        let timeline = Timeline::new(bars(4))
            .unwrap()
            .with_form([1, 2, 3, 4, 1, 2, 3, 4].map(bar))
            .unwrap();
        let second_pass = Occurrence::new(bar(2), 2).unwrap();
        let linked = |start| {
            let pass_two = clip(CLIP, LOOP_SOURCE, 0, 48_000, Anchor::Beat(quarters(20)))
                .with_link(OccurrenceLink::new(second_pass, start));
            Media::new([source(LOOP_SOURCE, 48_000, 48_000)], [track([pass_two])])
        };
        let check = |timeline: Timeline, media| {
            Project::with_media(ProjectId::new(PROJECT).unwrap(), timeline, None, media).map(|_| ())
        };

        assert_eq!(check(timeline.clone(), linked(quarters(20))), Ok(()));
        assert_eq!(
            check(timeline, linked(quarters(4))),
            Err(StructureError::StaleOccurrenceLink {
                clip: id(CLIP),
                occurrence: second_pass
            })
        );
        // Without the repeat the second pass no longer exists.
        assert_eq!(
            check(Timeline::new(bars(4)).unwrap(), linked(quarters(20))),
            Err(StructureError::StaleOccurrenceLink {
                clip: id(CLIP),
                occurrence: second_pass
            })
        );
    }

    #[test]
    fn a_project_of_recordings_keeps_its_media_without_a_score() {
        let media = Media::new(
            [source(0xFFFF_0000, 48_000, 10)],
            [Track::new(
                TrackId::new(0xFFFF_0001).unwrap(),
                [clip(0xFFFF_0002, 0xFFFF_0000, 0, 10, seconds(0))],
            )],
        );
        let project = project(Timeline::new(bars(1)).unwrap(), None, media.clone());

        assert_eq!(project.media(), &media);
        assert!(project.score().is_none());
    }
}

mod playback {
    use super::*;

    #[test]
    fn a_repeated_note_attacks_once_per_pass_and_a_take_plays_once() {
        let timeline = Timeline::new(bars(4))
            .unwrap()
            .with_form([1, 2, 3, 4, 1, 2, 3, 4].map(bar))
            .unwrap();
        // 16 s of take from the origin cover both passes. The loop plays only
        // on pass two of bar 2.
        let second_pass = Occurrence::new(bar(2), 2).unwrap();
        let pass_two = clip(CLIP, LOOP_SOURCE, 0, 96_000, Anchor::Beat(quarters(20)))
            .with_link(OccurrenceLink::new(second_pass, quarters(20)));
        let take = clip(TAKE, TAKE_SOURCE, 0, 768_000, seconds(0));
        let media = Media::new(
            [
                source(TAKE_SOURCE, 48_000, 768_000),
                source(LOOP_SOURCE, 48_000, 96_000),
            ],
            [track([take, pass_two])],
        );
        let music = project(timeline, Some(Score::new([g1_part(bar(2))])), media);

        let entries = music.playback(rate(48_000)).unwrap();

        let g1 = NoteId::new(G1).unwrap();
        assert_eq!(attacks(&entries), [(g1, 1, 96_000), (g1, 2, 480_000)]);
        assert_eq!(
            clip_entries(&entries),
            [
                (id(TAKE), (0, 768_000), (0, 768_000)),
                (id(CLIP), (0, 96_000), (480_000, 576_000))
            ]
        );
        let order: Vec<i64> = entries.iter().map(|entry| entry.start().get()).collect();
        assert_eq!(order, [0, 96_000, 480_000, 480_000]);
        assert!(matches!(entries[2], PlaybackEvent::Attack { .. }));
    }

    #[test]
    fn split_pieces_meet_on_one_frame_across_rates_and_tempo_changes() {
        // A 44.1 kHz loop placed from quarter 1, split at source frame 33,333.
        let first = clip(CLIP, LOOP_SOURCE, 0, 33_333, Anchor::Beat(quarters(1)));
        let second = clip(
            PIECE,
            LOOP_SOURCE,
            33_333,
            88_200,
            Anchor::Beat(quarters(1)),
        );
        let media = Media::new(
            [source(LOOP_SOURCE, 44_100, 88_200)],
            [track([first, second])],
        );
        let at = |tempo: TempoMap, hertz| {
            let timeline = Timeline::new(bars(2)).unwrap().with_tempo(tempo);
            clip_entries(
                &project(timeline, None, media.clone())
                    .playback(rate(hertz))
                    .unwrap(),
            )
        };

        // At 120 the origin is 0.5 s: 24,000 frames at 48 kHz. 33,333 source
        // frames last 36,280.8163... output frames, so the split sounds at
        // 60,280.8163..., rounded once to 60,281. 88,200 frames end at 2.5 s.
        assert_eq!(
            at(TempoMap::default(), 48_000),
            [
                (id(CLIP), (0, 33_333), (24_000, 60_281)),
                (id(PIECE), (33_333, 88_200), (60_281, 120_000))
            ]
        );
        // At 96 the origin is 0.625 s, 30,000 frames. Both pieces move
        // together without stretching.
        assert_eq!(
            at(TempoMap::constant(quarter_tempo(96)), 48_000),
            [
                (id(CLIP), (0, 33_333), (30_000, 66_281)),
                (id(PIECE), (33_333, 88_200), (66_281, 126_000))
            ]
        );
        // At the source's own rate the frames are the source frames shifted
        // by 0.5 s.
        assert_eq!(
            at(TempoMap::default(), 44_100),
            [
                (id(CLIP), (0, 33_333), (22_050, 55_383)),
                (id(PIECE), (33_333, 88_200), (55_383, 110_250))
            ]
        );
    }

    #[test]
    fn an_audio_only_project_plays_its_clips_in_pre_roll_too() {
        // Two seconds before the origin, a count-in recording starts.
        let early = Anchor::Elapsed(ElapsedTime::from_seconds(rational(-2, 1)));
        let media = Media::new(
            [source(TAKE_SOURCE, 48_000, 192_000)],
            [track([clip(TAKE, TAKE_SOURCE, 0, 192_000, early)])],
        );
        let audio = project(Timeline::new(bars(2)).unwrap(), None, media);

        let entries = audio.playback(rate(48_000)).unwrap();

        assert_eq!(
            clip_entries(&entries),
            [(id(TAKE), (0, 192_000), (-96_000, 96_000))]
        );
        assert_eq!(entries[0].start(), OutputFrame::new(-96_000));
    }
}
