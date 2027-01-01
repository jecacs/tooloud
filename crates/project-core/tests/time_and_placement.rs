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
    PerformancePosition, PlaybackEvent, Project, ProjectId, Rational, Revision, SampleRate, Score,
    Source, SourceFrame, SourceId, SourceRange, SpelledPitch, Staff, StaffId, Step, StringNumber,
    StructureError, TempoChange, TempoError, TempoMap, TempoMark, Timeline, Track, TrackId,
    Unplaced, ValueError, Voice, VoiceNumber, WrittenValue,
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
    let note = Note::fretted(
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
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), [event]).unwrap();
    let staff = Staff::new(StaffId::new(STAFF).unwrap(), [voice]).unwrap();
    Part::new(
        PartId::new(GUITAR).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff],
    )
    .unwrap()
}

fn source(id: u128, hertz: u32, frames: u64) -> Source {
    Source::new(SourceId::new(id).unwrap(), rate(hertz), frames).unwrap()
}

fn clip(id: u128, source: u128, start: u64, end: u64, anchor: Anchor) -> Clip {
    Clip::new(
        ClipId::new(id).unwrap(),
        SourceId::new(source).unwrap(),
        frames(start, end),
        anchor,
    )
}

/// The source frames `start..end`.
fn frames(start: u64, end: u64) -> SourceRange {
    SourceRange::new(SourceFrame::new(start), SourceFrame::new(end)).unwrap()
}

fn seconds(value: i64) -> Anchor {
    Anchor::Elapsed(ElapsedTime::from_seconds(rational(value, 1)))
}

fn track(clips: impl IntoIterator<Item = Clip>) -> Track {
    Track::new(TrackId::new(TRACK).unwrap(), clips).unwrap()
}

fn project(timeline: Timeline, score: Option<Score>, media: Media) -> Project {
    Project::with_media(ProjectId::new(PROJECT).unwrap(), timeline, score, media).unwrap()
}

/// A clip with its source frames and output frames, as start and end.
type ClipFrames = (ClipId, (u64, u64), (i64, i64));

/// The clip entries of a playback list as (clip, source frames, output
/// frames).
fn clip_entries(entries: &[PlaybackEvent]) -> Vec<ClipFrames> {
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
                (range.start().get(), range.end().get()),
                (start.get(), end.get()),
            )),
            PlaybackEvent::Attack { .. } => None,
        })
        .collect()
}

/// The playback list at `hertz`, which must place every entry.
fn listed(project: &Project, hertz: u32) -> Vec<PlaybackEvent> {
    let playback = project.playback(rate(hertz)).unwrap();
    assert!(playback.unplaced().is_empty(), "{:?}", playback.unplaced());
    playback.events().to_vec()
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
    fn another_form_keeps_the_tempo_map() {
        let timeline = Timeline::new(bars(8))
            .unwrap()
            .with_tempo(shared_example_tempo());
        let repeated = timeline
            .clone()
            .with_form([1, 2, 1, 2, 3, 4, 5, 6, 7, 8].map(bar))
            .unwrap();
        assert_eq!(repeated.tempo(), timeline.tempo());
        assert_eq!(
            repeated.start_of(Occurrence::new(bar(2), 2).unwrap()),
            Some(quarters(12))
        );
    }

    #[test]
    fn a_grid_holds_no_more_measures_than_a_form_may_play() {
        let four = OrdinaryLength::new(rational(4, 1)).unwrap();
        let grid = |count: u128| (1..=count).map(move |number| Measure::new(bar(number), four));
        let most = u128::try_from(Timeline::MAX_OCCURRENCES).unwrap();
        assert_eq!(
            Timeline::new(grid(most)).map(|timeline| timeline.occurrences().len()),
            Ok(Timeline::MAX_OCCURRENCES)
        );
        assert_eq!(
            Timeline::new(grid(most + 1)),
            Err(StructureError::FormTooLong)
        );
        // Measures of unknown number are read up to one past the limit.
        let reads = std::cell::Cell::new(0);
        let endless = (1_u128..)
            .map(|number| {
                reads.set(reads.get() + 1);
                Measure::new(bar(number), four)
            })
            .filter(|_| true);
        assert_eq!(Timeline::new(endless), Err(StructureError::FormTooLong));
        assert_eq!(reads.get(), Timeline::MAX_OCCURRENCES + 1);
        // A grid whose size hint already promises too many is not read.
        let declared = std::cell::Cell::new(0);
        let promised = (1..=most + 1).map(|number| {
            declared.set(declared.get() + 1);
            Measure::new(bar(number), four)
        });
        assert_eq!(Timeline::new(promised), Err(StructureError::FormTooLong));
        assert_eq!(declared.get(), 0);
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
    fn a_source_frame_converts_to_time_at_the_source_rate() {
        let take = source(TAKE_SOURCE, 44_100, 88_200);
        assert_eq!(take.offset(SourceFrame::new(0)), ElapsedTime::zero());
        assert_eq!(
            take.offset(SourceFrame::new(22_050)),
            ElapsedTime::from_seconds(rational(1, 2))
        );
        // Frame 1,000 of a 44.1 kHz take that starts at 8 seconds sounds at
        // 8 + 1,000/44,100 seconds, frame 385,088.435… at 48 kHz.
        let start = ElapsedTime::from_seconds(rational(8, 1));
        assert_eq!(
            start
                .checked_add(&take.offset(SourceFrame::new(1_000)))
                .and_then(|time| time.to_frame(rate(48_000))),
            Ok(OutputFrame::new(385_088))
        );
        assert!(SourceFrame::new(1) < SourceFrame::new(2));
    }

    #[test]
    fn a_source_holds_at_most_max_frames() {
        let take = |frames| Source::new(SourceId::new(TAKE_SOURCE).unwrap(), rate(48_000), frames);
        assert_eq!(
            take(Source::MAX_FRAMES).map(|source| source.frames()),
            Ok(Source::MAX_FRAMES)
        );
        assert_eq!(
            take(Source::MAX_FRAMES + 1),
            Err(ValueError::SourceTooLong(Source::MAX_FRAMES + 1))
        );
    }

    #[test]
    fn projects_with_other_media_differ() {
        let timeline = Timeline::new(bars(2)).unwrap();
        let media = |clips: Vec<Clip>| {
            Media::new([source(TAKE_SOURCE, 48_000, 96_000)], [track(clips)]).unwrap()
        };
        let empty = project(timeline.clone(), None, media(vec![]));
        let placed = project(
            timeline,
            None,
            media(vec![clip(TAKE, TAKE_SOURCE, 0, 10, seconds(0))]),
        );
        assert_ne!(empty, placed);
    }

    /// Counts the elements an input hands out.
    fn counted<'a, T: Clone + 'a>(
        item: T,
        reads: &'a std::cell::Cell<usize>,
    ) -> impl Iterator<Item = T> + 'a {
        std::iter::repeat(item).inspect(move |_| reads.set(reads.get() + 1))
    }

    #[test]
    fn a_track_holds_at_most_max_clips_and_reads_no_further() {
        let id = TrackId::new(TRACK).unwrap();
        let one = clip(TAKE, TAKE_SOURCE, 0, 10, seconds(0));
        let reads = std::cell::Cell::new(0);
        // A stated length past the limit is refused unread.
        let stated = (0..usize::MAX).map(|_| {
            reads.set(reads.get() + 1);
            one.clone()
        });
        assert_eq!(
            Track::new(id, stated).map(|_| ()),
            Err(StructureError::TooManyClips(id))
        );
        assert_eq!(reads.get(), 0);
        // So is a stated length of one past the limit.
        let one_past = (0..=Track::MAX_CLIPS).map(|_| {
            reads.set(reads.get() + 1);
            one.clone()
        });
        assert_eq!(
            Track::new(id, one_past).map(|_| ()),
            Err(StructureError::TooManyClips(id))
        );
        assert_eq!(reads.get(), 0);
        // A generous upper bound is not a stated length: four clips pass.
        let sparse = (0..4 * Track::MAX_CLIPS)
            .filter(|index| index % Track::MAX_CLIPS == 0)
            .map(|_| one.clone());
        assert_eq!(
            Track::new(id, sparse).map(|track| track.clips().len()),
            Ok(4)
        );
        // An unknown length is read one past the limit.
        let unknown = counted(one.clone(), &reads).filter(|_| true);
        assert_eq!(
            Track::new(id, unknown).map(|_| ()),
            Err(StructureError::TooManyClips(id))
        );
        assert_eq!(reads.get(), Track::MAX_CLIPS + 1);
        let at = |count| Track::new(id, std::iter::repeat_n(one.clone(), count));
        assert_eq!(
            at(Track::MAX_CLIPS).map(|track| track.clips().len()),
            Ok(Track::MAX_CLIPS)
        );
        assert_eq!(
            at(Track::MAX_CLIPS + 1).map(|_| ()),
            Err(StructureError::TooManyClips(id))
        );
    }

    #[test]
    fn media_hold_at_most_max_sources_and_tracks_and_read_no_further() {
        let take = source(TAKE_SOURCE, 48_000, 96_000);
        let empty = Track::new(TrackId::new(TRACK).unwrap(), []).unwrap();
        let reads = std::cell::Cell::new(0);
        assert_eq!(
            Media::new(std::iter::repeat_n(take, usize::MAX), []).map(|_| ()),
            Err(StructureError::TooManySources)
        );
        assert_eq!(
            Media::new([], std::iter::repeat_n(empty.clone(), usize::MAX)).map(|_| ()),
            Err(StructureError::TooManyTracks)
        );
        assert_eq!(
            Media::new(counted(take, &reads).filter(|_| true), []).map(|_| ()),
            Err(StructureError::TooManySources)
        );
        assert_eq!(reads.get(), Media::MAX_SOURCES + 1);
        reads.set(0);
        assert_eq!(
            Media::new([], counted(empty.clone(), &reads).filter(|_| true)).map(|_| ()),
            Err(StructureError::TooManyTracks)
        );
        assert_eq!(reads.get(), Media::MAX_TRACKS + 1);
        let sources = |count| Media::new(std::iter::repeat_n(take, count), []);
        assert_eq!(
            sources(Media::MAX_SOURCES).map(|media| media.sources().len()),
            Ok(Media::MAX_SOURCES)
        );
        assert_eq!(
            sources(Media::MAX_SOURCES + 1).map(|_| ()),
            Err(StructureError::TooManySources)
        );
        let tracks = |count| Media::new([], std::iter::repeat_n(empty.clone(), count));
        assert_eq!(
            tracks(Media::MAX_TRACKS).map(|media| media.tracks().len()),
            Ok(Media::MAX_TRACKS)
        );
        assert_eq!(
            tracks(Media::MAX_TRACKS + 1).map(|_| ()),
            Err(StructureError::TooManyTracks)
        );
    }

    #[test]
    fn a_full_track_refuses_another_clip_or_a_split() {
        let full: Vec<Clip> = (0..u128::try_from(Track::MAX_CLIPS).unwrap())
            .map(|index| clip(0x10_0000 + index, TAKE_SOURCE, 0, 10, seconds(0)))
            .collect();
        let first = full[0].id();
        let start = project(
            Timeline::new(bars(2)).unwrap(),
            None,
            Media::new([source(TAKE_SOURCE, 48_000, 96_000)], [track(full)]).unwrap(),
        );
        let mut service = librecompose_project_core::CommandService::open(start.clone(), session());
        let full_track = Err(librecompose_project_core::CommandError::Rejected {
            command: 0,
            reason: librecompose_project_core::Rejection::TooManyClips(track_id()),
        });
        let add = || add_clip(TAKE_SOURCE, 10, seconds(1), None);
        let split = || librecompose_project_core::Command::SplitClip {
            clip: first,
            at: SourceFrame::new(5),
        };
        for (operation, command) in [(1, add()), (2, split())] {
            let edit_result = service.submit(request(
                Revision::INITIAL,
                operation,
                edit([command.clone()]),
            ));
            assert_eq!(edit_result.map(|_| ()), full_track.clone());
            let proposal = service.submit(request(
                Revision::INITIAL,
                operation + 10,
                librecompose_project_core::Action::Propose {
                    commands: vec![command],
                    playability: librecompose_project_core::Playability::Report,
                },
            ));
            assert_eq!(proposal.map(|_| ()), full_track.clone());
        }
        assert_eq!(service.snapshot(), &start);
        assert_eq!(service.revision(), Revision::INITIAL);
        assert_eq!(service.undo_stack().len(), 0);
    }

    #[test]
    fn sources_ranges_and_clips_are_checked_with_the_project() {
        let media =
            |sources: Vec<Source>, clips: Vec<Clip>| Media::new(sources, [track(clips)]).unwrap();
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
            SourceRange::new(SourceFrame::new(5), SourceFrame::new(5)),
            Err(ValueError::EmptySourceRange {
                start: SourceFrame::new(5),
                end: SourceFrame::new(5)
            })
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
                end: SourceFrame::new(96_001),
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
            Media::new([source(LOOP_SOURCE, 48_000, 48_000)], [track([pass_two])]).unwrap()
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
            )
            .unwrap()],
        )
        .unwrap();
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
        )
        .unwrap();
        let music = project(
            timeline,
            Some(Score::new([g1_part(bar(2))]).unwrap()),
            media,
        );

        let entries = listed(&music, 48_000);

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
        )
        .unwrap();
        let at = |tempo: TempoMap, hertz| {
            let timeline = Timeline::new(bars(2)).unwrap().with_tempo(tempo);
            clip_entries(&listed(&project(timeline, None, media.clone()), hertz))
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
    fn entries_on_one_frame_keep_score_order_then_track_order() {
        // 48 clips, every other one at the origin with g1, the rest at 1 s.
        let clips: Vec<Clip> = (0..48)
            .map(|index| {
                let second = i64::try_from(index % 2).unwrap();
                clip(0x9100 + index, TAKE_SOURCE, 0, 10, seconds(second))
            })
            .collect();
        let order: Vec<ClipId> = clips.iter().map(Clip::id).collect();
        let music = project(
            Timeline::new(bars(2)).unwrap(),
            Some(Score::new([g1_part(bar(1))]).unwrap()),
            Media::new([source(TAKE_SOURCE, 48_000, 96_000)], [track(clips)]).unwrap(),
        );

        let entries = listed(&music, 48_000);

        assert!(matches!(entries[0], PlaybackEvent::Attack { .. }));
        let starting_at = |frame: i64| -> Vec<ClipId> {
            entries
                .iter()
                .filter(|entry| entry.start() == OutputFrame::new(frame))
                .filter_map(|entry| match entry {
                    PlaybackEvent::Clip { clip, .. } => Some(*clip),
                    PlaybackEvent::Attack { .. } => None,
                })
                .collect()
        };
        assert_eq!(
            starting_at(0),
            order.iter().copied().step_by(2).collect::<Vec<_>>()
        );
        assert_eq!(
            starting_at(48_000),
            order.iter().copied().skip(1).step_by(2).collect::<Vec<_>>()
        );
    }

    #[test]
    fn coincident_clips_keep_each_track_and_source_in_written_track_order() {
        let first = TrackId::new(0x8512).unwrap();
        let second = TrackId::new(0x8511).unwrap();
        let music = project(
            Timeline::new(bars(1)).unwrap(),
            Some(Score::new([g1_part(bar(1))]).unwrap()),
            Media::new(
                [
                    source(TAKE_SOURCE, 48_000, 10_000),
                    source(LOOP_SOURCE, 24_000, 10_000),
                ],
                [
                    Track::new(first, [clip(0x9012, TAKE_SOURCE, 0, 100, seconds(0))]).unwrap(),
                    Track::new(second, [clip(0x9011, LOOP_SOURCE, 0, 200, seconds(0))]).unwrap(),
                ],
            )
            .unwrap(),
        );
        let entries = listed(&music, 48_000);
        assert!(
            matches!(entries[0], PlaybackEvent::Attack { note, frame, .. }
            if note == NoteId::new(G1).unwrap() && frame == OutputFrame::new(0))
        );
        assert_eq!(
            &entries[1..],
            [
                PlaybackEvent::Clip {
                    track: first,
                    clip: id(0x9012),
                    source: SourceId::new(TAKE_SOURCE).unwrap(),
                    range: frames(0, 100),
                    start: OutputFrame::new(0),
                    end: OutputFrame::new(100),
                },
                PlaybackEvent::Clip {
                    track: second,
                    clip: id(0x9011),
                    source: SourceId::new(LOOP_SOURCE).unwrap(),
                    range: frames(0, 200),
                    start: OutputFrame::new(0),
                    end: OutputFrame::new(400),
                },
            ]
        );
    }

    #[test]
    fn a_clip_end_is_rounded_from_its_exact_time() {
        // A 96 kHz source anchored half a 48 kHz frame after the origin. Its
        // first frame sounds at frame 0.5, rounded up to 1, and its end, three
        // source frames or 1.5 output frames later, at exactly frame 2.
        let half_frame = Anchor::Elapsed(ElapsedTime::from_seconds(rational(1, 96_000)));
        let audio = project(
            Timeline::new(bars(1)).unwrap(),
            None,
            Media::new(
                [source(TAKE_SOURCE, 96_000, 3)],
                [track([clip(TAKE, TAKE_SOURCE, 0, 3, half_frame)])],
            )
            .unwrap(),
        );
        assert_eq!(
            clip_entries(&listed(&audio, 48_000)),
            [(id(TAKE), (0, 3), (1, 2))]
        );
    }

    #[test]
    fn an_entry_beyond_every_frame_is_listed_apart() {
        let far = Anchor::Elapsed(ElapsedTime::from_seconds(rational(i64::MAX, 1)));
        let music = project(
            Timeline::new(bars(2)).unwrap(),
            Some(Score::new([g1_part(bar(1))]).unwrap()),
            Media::new(
                [source(TAKE_SOURCE, 48_000, 96_000)],
                [track([
                    clip(TAKE, TAKE_SOURCE, 0, 10, seconds(1)),
                    clip(CLIP, TAKE_SOURCE, 0, 10, far),
                ])],
            )
            .unwrap(),
        );
        let playback = music.playback(rate(48_000)).unwrap();
        assert_eq!(
            attacks(playback.events()),
            [(NoteId::new(G1).unwrap(), 1, 0)]
        );
        assert_eq!(
            clip_entries(playback.events()),
            [(id(TAKE), (0, 10), (48_000, 48_010))]
        );
        assert_eq!(
            playback.unplaced(),
            [Unplaced::Clip {
                track: track_id(),
                clip: id(CLIP),
                error: TempoError::FrameOutOfRange,
            }]
        );

        // From quarter 2 on, a quarter lasts 60 · (2^64 − 1) s, so bar 2 lies
        // beyond every frame while bar 1 plays.
        let crawl = TempoMap::new([
            TempoChange::new(PerformancePosition::ORIGIN, quarter_tempo(120)),
            TempoChange::new(
                quarters(2),
                TempoMark::quarter(rational(1, u64::MAX)).unwrap(),
            ),
        ])
        .unwrap();
        let score = Score::new([g1_part(bar(2))]).unwrap();
        let slow = project(
            Timeline::new(bars(2)).unwrap().with_tempo(crawl),
            Some(score),
            Media::new([], []).unwrap(),
        );
        let playback = slow.playback(rate(48_000)).unwrap();
        assert!(playback.events().is_empty());
        assert_eq!(
            playback.unplaced(),
            [Unplaced::Attack {
                note: NoteId::new(G1).unwrap(),
                occurrence: Occurrence::new(bar(2), 1).unwrap(),
                error: TempoError::FrameOutOfRange,
            }]
        );
    }

    /// Bar 1 holds `events` equal events on the first `strings` open strings,
    /// filling 4/4, and plays `passes` times. Bar 2 holds `g1` and never
    /// plays.
    fn dense(events: u32, strings: usize, passes: usize, media: Media) -> Project {
        let opens = [
            (Step::E, 4),
            (Step::B, 3),
            (Step::G, 3),
            (Step::D, 3),
            (Step::A, 2),
            (Step::E, 2),
        ];
        let value = match events {
            32 => NoteValue::ThirtySecond,
            128 => NoteValue::HundredTwentyEighth,
            other => panic!("no value fills 4/4 with {other} events"),
        };
        let filled = (0..events).map(|index| {
            let notes = opens
                .iter()
                .take(strings)
                .enumerate()
                .map(|(string, &(step, octave))| {
                    Note::fretted(
                        NoteId::new(0x1_0000 + u128::from(index) * 8 + string as u128).unwrap(),
                        SpelledPitch::new(step, Alteration::Natural, octave).unwrap(),
                        Fingering::new(
                            StringNumber::new(u8::try_from(string + 1).unwrap()).unwrap(),
                            Fret::OPEN,
                        ),
                    )
                });
            let onset =
                LocalOffset::new(rational(i64::from(index) * 4, u64::from(events))).unwrap();
            Event::chord(
                EventId::new(0x2_0000 + u128::from(index)).unwrap(),
                MeasurePosition::new(bar(1), onset),
                WrittenValue::new(value, 0).unwrap(),
                notes,
            )
            .unwrap()
        });
        let unplayed = Event::new(
            EventId::new(G1_EVENT).unwrap(),
            MeasurePosition::new(bar(2), LocalOffset::ZERO),
            WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
            Note::fretted(
                NoteId::new(G1).unwrap(),
                SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap(),
                Fingering::new(StringNumber::new(1).unwrap(), Fret::OPEN),
            ),
        )
        .unwrap();
        let voice = Voice::new(VoiceNumber::new(1).unwrap(), filled.chain([unplayed])).unwrap();
        let part = Part::new(
            PartId::new(GUITAR).unwrap(),
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            [Staff::new(StaffId::new(STAFF).unwrap(), [voice]).unwrap()],
        )
        .unwrap();
        let timeline = Timeline::new(bars(2))
            .unwrap()
            .with_form(std::iter::repeat_n(bar(1), passes))
            .unwrap();
        project(timeline, Some(Score::new([part]).unwrap()), media)
    }

    #[test]
    fn a_playback_list_larger_than_its_budget_is_refused_before_expansion() {
        let budget = librecompose_project_core::Playback::MAX_ENTRIES;
        let no_media = || Media::new([], []).unwrap();
        // 32 notes in 65,536 passes, and a note in a bar that never plays:
        // exactly the budget.
        let at_budget = dense(32, 1, Timeline::MAX_OCCURRENCES, no_media());
        assert_eq!(at_budget.playback_entries(), Some(budget));
        // With one pass less, 32 clips fill the budget again, one of them
        // anchored beyond every frame: unplaced entries count too. A 33rd
        // clip passes it.
        let far = Anchor::Elapsed(ElapsedTime::from_seconds(rational(i64::MAX, 1)));
        let with_clips = |count: u128| {
            let clips = (0..count).map(|index| {
                let anchor = if index == 0 { far.clone() } else { seconds(1) };
                clip(0x9200 + index, TAKE_SOURCE, 0, 10, anchor)
            });
            dense(
                32,
                1,
                Timeline::MAX_OCCURRENCES - 1,
                Media::new([source(TAKE_SOURCE, 48_000, 96_000)], [track(clips)]).unwrap(),
            )
        };
        assert_eq!(with_clips(32).playback_entries(), Some(budget));
        let over = with_clips(33);
        assert_eq!(over.playback_entries(), Some(budget + 1));
        assert_eq!(
            over.playback(rate(48_000)).map(|_| ()),
            Err(librecompose_project_core::PlaybackError::TooManyEntries {
                entries: Some(budget + 1)
            })
        );

        // 128 chords of six open strings in 65,536 passes would list
        // 50,331,648 attacks. The list is refused, and the score stays
        // editable.
        let chords = dense(128, 6, Timeline::MAX_OCCURRENCES, no_media());
        assert!(chords.diagnostics().is_empty());
        assert_eq!(chords.playback_entries(), Some(50_331_648));
        assert_eq!(
            chords.playback(rate(48_000)).map(|_| ()),
            Err(librecompose_project_core::PlaybackError::TooManyEntries {
                entries: Some(50_331_648)
            })
        );
        let mut service = librecompose_project_core::CommandService::open(chords, session());
        let retuned = librecompose_project_core::Command::ChangeFret {
            note: NoteId::new(G1).unwrap(),
            fingering: Fingering::new(StringNumber::new(2).unwrap(), Fret::new(5)),
            key: librecompose_project_core::KeySignature::new(1).unwrap(),
        };
        assert!(
            service
                .submit(request(Revision::INITIAL, 1, edit([retuned])))
                .is_ok()
        );

        // Within the budget the list is complete: 768 attacks per pass.
        let small = dense(128, 6, 2, no_media());
        assert_eq!(small.playback_entries(), Some(1_536));
        assert_eq!(listed(&small, 48_000).len(), 1_536);
    }

    #[test]
    fn an_audio_only_project_plays_its_clips_in_pre_roll_too() {
        // Two seconds before the origin, a count-in recording starts.
        let early = Anchor::Elapsed(ElapsedTime::from_seconds(rational(-2, 1)));
        let media = Media::new(
            [source(TAKE_SOURCE, 48_000, 192_000)],
            [track([clip(TAKE, TAKE_SOURCE, 0, 192_000, early)])],
        )
        .unwrap();
        let audio = project(Timeline::new(bars(2)).unwrap(), None, media);

        let entries = listed(&audio, 48_000);

        assert_eq!(
            clip_entries(&entries),
            [(id(TAKE), (0, 192_000), (-96_000, 96_000))]
        );
        assert_eq!(entries[0].start(), OutputFrame::new(-96_000));
    }
}

const SESSION: u128 = 0x6501;

fn session() -> librecompose_project_core::SessionId {
    librecompose_project_core::SessionId::new(SESSION).unwrap()
}

fn request(
    expected: librecompose_project_core::Revision,
    operation: u128,
    action: librecompose_project_core::Action,
) -> librecompose_project_core::Request {
    librecompose_project_core::Request {
        project: ProjectId::new(PROJECT).unwrap(),
        session: session(),
        expected,
        operation: librecompose_project_core::OperationId::new(operation).unwrap(),
        action,
    }
}

fn accept(
    service: &mut librecompose_project_core::CommandService,
    operation: u128,
    action: librecompose_project_core::Action,
) -> librecompose_project_core::Receipt {
    let current = service.revision();
    service
        .submit(request(current, operation, action))
        .unwrap_or_else(|error| panic!("operation {operation} must be accepted: {error:?}"))
}

fn edit(
    commands: impl IntoIterator<Item = librecompose_project_core::Command>,
) -> librecompose_project_core::Action {
    librecompose_project_core::Action::Edit {
        commands: commands.into_iter().collect(),
        playability: librecompose_project_core::Playability::Report,
    }
}

fn set_tempo(at: PerformancePosition, per_minute: i64) -> librecompose_project_core::Command {
    librecompose_project_core::Command::SetTempo {
        at,
        mark: quarter_tempo(per_minute),
    }
}

fn track_id() -> TrackId {
    TrackId::new(TRACK).unwrap()
}

/// The eight bars of the shared example at 120, then 96 from bar 5, with
/// `g1` in bar 1, an empty audio track, a 48 kHz take of 10 s and a 44.1 kHz
/// loop of 2 s.
fn shared_example() -> Project {
    let timeline = Timeline::new(bars(8))
        .unwrap()
        .with_tempo(shared_example_tempo());
    let media = Media::new(
        [
            source(TAKE_SOURCE, 48_000, 480_000),
            source(LOOP_SOURCE, 44_100, 88_200),
        ],
        [track([])],
    )
    .unwrap();
    project(
        timeline,
        Some(Score::new([g1_part(bar(1))]).unwrap()),
        media,
    )
}

fn add_clip(
    source_id: u128,
    end: u64,
    anchor: Anchor,
    link: Option<Occurrence>,
) -> librecompose_project_core::Command {
    librecompose_project_core::Command::AddClip {
        track: track_id(),
        source: SourceId::new(source_id).unwrap(),
        range: frames(0, end),
        anchor,
        link,
    }
}

/// The take anchored at 8 s and the loop anchored at quarter 16.
fn take_and_loop() -> [librecompose_project_core::Command; 2] {
    [
        add_clip(TAKE_SOURCE, 96_000, seconds(8), None),
        add_clip(LOOP_SOURCE, 88_200, Anchor::Beat(quarters(16)), None),
    ]
}

/// The clips a receipt added, in order.
fn added(receipt: &librecompose_project_core::Receipt) -> Vec<ClipId> {
    match &receipt.outcome {
        librecompose_project_core::Outcome::Edited { results, .. } => results
            .iter()
            .filter_map(|result| match result {
                librecompose_project_core::CommandResult::ClipAdded { clip, .. } => Some(*clip),
                _ => None,
            })
            .collect(),
        other => panic!("expected an edit, got {other:?}"),
    }
}

fn placement_of(
    receipt: &librecompose_project_core::Receipt,
) -> Vec<librecompose_project_core::PlacementChange> {
    match &receipt.outcome {
        librecompose_project_core::Outcome::Edited { placement, .. }
        | librecompose_project_core::Outcome::Undone { placement, .. }
        | librecompose_project_core::Outcome::Redone { placement, .. } => placement.clone(),
        other => panic!("expected a committed change, got {other:?}"),
    }
}

fn clips_at(project: &Project, hertz: u32) -> Vec<ClipFrames> {
    clip_entries(&listed(project, hertz))
}

mod commands {
    use super::*;
    use librecompose_project_core::{
        Action, CommandError, CommandService, PlacementChange, Rejection, Revision, TempoError,
    };

    #[test]
    fn a_new_first_tempo_moves_the_beat_anchored_clip_but_not_the_take() {
        let mut service = CommandService::open(shared_example(), session());
        let placed = accept(&mut service, 1, edit(take_and_loop()));
        let [take, beat] = added(&placed)[..] else {
            panic!("two clips must be added");
        };
        assert_eq!(
            clips_at(service.snapshot(), 48_000),
            [
                (take, (0, 96_000), (384_000, 480_000)),
                (beat, (0, 88_200), (384_000, 480_000))
            ]
        );

        let slower = accept(
            &mut service,
            2,
            edit([set_tempo(PerformancePosition::ORIGIN, 96)]),
        );

        // Bar 5 now starts at 16 × 0.625 = 10 s. The take keeps 8 s and both
        // sources keep their length: 2 s each.
        assert_eq!(
            placement_of(&slower),
            [PlacementChange::Tempo {
                from: PerformancePosition::ORIGIN
            }]
        );
        assert_eq!(
            clips_at(service.snapshot(), 48_000),
            [
                (take, (0, 96_000), (384_000, 480_000)),
                (beat, (0, 88_200), (480_000, 576_000))
            ]
        );
        assert_eq!(
            service.snapshot().timeline().tempo().changes(),
            [
                TempoChange::new(PerformancePosition::ORIGIN, quarter_tempo(96)),
                TempoChange::new(quarters(16), quarter_tempo(96)),
            ]
        );

        // Undo and Redo restore the timing with the same clips.
        let undone = accept(&mut service, 3, Action::Undo);
        assert_eq!(placement_of(&undone), placement_of(&slower));
        assert_eq!(
            clips_at(service.snapshot(), 48_000),
            [
                (take, (0, 96_000), (384_000, 480_000)),
                (beat, (0, 88_200), (384_000, 480_000))
            ]
        );
        accept(&mut service, 4, Action::Redo);
        assert_eq!(
            clips_at(service.snapshot(), 48_000)[1],
            (beat, (0, 88_200), (480_000, 576_000))
        );
        assert_eq!(service.revision(), Revision::new(4));
    }

    #[test]
    fn a_tempo_change_can_be_added_replaced_and_removed() {
        let mut service = CommandService::open(shared_example(), session());

        let added = accept(&mut service, 1, edit([set_tempo(quarters(24), 60)]));
        assert_eq!(
            placement_of(&added),
            [PlacementChange::Tempo { from: quarters(24) }]
        );
        let removed = accept(
            &mut service,
            2,
            edit([librecompose_project_core::Command::RemoveTempo { at: quarters(16) }]),
        );
        assert_eq!(
            placement_of(&removed),
            [PlacementChange::Tempo { from: quarters(16) }]
        );
        assert_eq!(
            service.snapshot().timeline().tempo().changes(),
            [
                TempoChange::new(PerformancePosition::ORIGIN, quarter_tempo(120)),
                TempoChange::new(quarters(24), quarter_tempo(60)),
            ]
        );
        // The same tempo again changes nothing.
        let unchanged = accept(&mut service, 3, edit([set_tempo(quarters(24), 60)]));
        assert_eq!(
            unchanged.outcome,
            librecompose_project_core::Outcome::Unchanged
        );

        let held = service.snapshot().clone();
        let refused = |service: &mut CommandService, command| {
            let current = service.revision();
            service.submit(request(current, 9, edit([command])))
        };
        assert_eq!(
            refused(
                &mut service,
                librecompose_project_core::Command::RemoveTempo {
                    at: PerformancePosition::ORIGIN
                }
            ),
            Err(CommandError::Rejected {
                command: 0,
                reason: Rejection::OriginTempo
            })
        );
        assert_eq!(
            refused(
                &mut service,
                librecompose_project_core::Command::RemoveTempo { at: quarters(16) }
            ),
            Err(CommandError::Rejected {
                command: 0,
                reason: Rejection::NoTempoChange(quarters(16)),
            })
        );
        assert_eq!(
            refused(&mut service, set_tempo(quarters(-4), 90)),
            Err(CommandError::Rejected {
                command: 0,
                reason: Rejection::Tempo(TempoError::MissingOrigin),
            })
        );
        assert_eq!(service.snapshot(), &held);
    }

    #[test]
    fn a_tempo_change_reports_the_earliest_position_it_moves() {
        // A change before the one at bar 5 moves the music from its own
        // position on.
        let mut service = CommandService::open(shared_example(), session());
        let inserted = accept(&mut service, 1, edit([set_tempo(quarters(8), 100)]));
        assert_eq!(
            placement_of(&inserted),
            [PlacementChange::Tempo { from: quarters(8) }]
        );
        // Removing the last change moves the music from where it was.
        let mut service = CommandService::open(shared_example(), session());
        let removed = accept(
            &mut service,
            1,
            edit([librecompose_project_core::Command::RemoveTempo { at: quarters(16) }]),
        );
        assert_eq!(
            placement_of(&removed),
            [PlacementChange::Tempo { from: quarters(16) }]
        );
    }

    #[test]
    fn a_batch_can_split_a_clip_and_add_another() {
        let mut service = CommandService::open(shared_example(), session());
        let [take, _] = added(&accept(&mut service, 1, edit(take_and_loop())))[..] else {
            panic!("two clips must be added");
        };
        let receipt = accept(
            &mut service,
            2,
            edit([
                librecompose_project_core::Command::SplitClip {
                    clip: take,
                    at: SourceFrame::new(48_000),
                },
                add_clip(LOOP_SOURCE, 88_200, seconds(20), None),
            ]),
        );
        let librecompose_project_core::Outcome::Edited { results, .. } = &receipt.outcome else {
            panic!("the batch must commit");
        };
        let [
            librecompose_project_core::CommandResult::ClipSplit { piece, .. },
            librecompose_project_core::CommandResult::ClipAdded { clip: new, .. },
        ] = results[..]
        else {
            panic!("a split and an addition, got {results:?}");
        };
        assert_ne!(piece, new);
        assert_eq!(service.snapshot().media().tracks()[0].clips().len(), 4);
    }

    #[test]
    fn a_link_made_in_a_batch_uses_the_form_the_batch_made() {
        let mut service = CommandService::open(shared_example(), session());
        let second_pass = Occurrence::new(bar(2), 2).unwrap();
        accept(
            &mut service,
            1,
            edit([
                librecompose_project_core::Command::ChangeForm {
                    order: [1, 2, 1, 2, 3, 4, 5, 6, 7, 8].map(bar).to_vec(),
                },
                add_clip(
                    LOOP_SOURCE,
                    88_200,
                    Anchor::Beat(quarters(12)),
                    Some(second_pass),
                ),
            ]),
        );
        assert_eq!(
            service.snapshot().media().tracks()[0].clips()[0].link(),
            Some(OccurrenceLink::new(second_pass, quarters(12)))
        );
    }

    #[test]
    fn a_tempo_change_in_an_audio_only_project_publishes_once_and_undoes() {
        let media = Media::new(
            [source(TAKE_SOURCE, 48_000, 96_000)],
            [track([clip(
                TAKE,
                TAKE_SOURCE,
                0,
                96_000,
                Anchor::Beat(quarters(4)),
            )])],
        )
        .unwrap();
        let start = project(Timeline::new(bars(2)).unwrap(), None, media);
        let mut service = CommandService::open(start.clone(), session());

        let slower = accept(
            &mut service,
            1,
            edit([set_tempo(PerformancePosition::ORIGIN, 60)]),
        );

        assert_eq!(slower.revision, Revision::new(1));
        assert_eq!(service.undo_stack().len(), 1);
        assert!(service.snapshot().score().is_none());
        // The clip's beat 4 moves from 2 s to 4 s.
        assert_eq!(
            clips_at(service.snapshot(), 48_000),
            [(id(TAKE), (0, 96_000), (192_000, 288_000))]
        );
        accept(&mut service, 2, Action::Undo);
        assert_eq!(service.snapshot(), &start);
        assert!(service.snapshot().score().is_none());
        assert_eq!(
            clips_at(service.snapshot(), 48_000),
            [(id(TAKE), (0, 96_000), (96_000, 192_000))]
        );
    }

    #[test]
    fn a_split_clip_plays_on_without_a_gap_also_after_a_tempo_edit() {
        let mut service = CommandService::open(shared_example(), session());
        let placed = accept(
            &mut service,
            1,
            edit([add_clip(
                LOOP_SOURCE,
                88_200,
                Anchor::Beat(quarters(16)),
                None,
            )]),
        );
        let [whole] = added(&placed)[..] else {
            panic!("one clip must be added");
        };

        let split = accept(
            &mut service,
            2,
            edit([librecompose_project_core::Command::SplitClip {
                clip: whole,
                at: SourceFrame::new(44_100),
            }]),
        );

        let librecompose_project_core::Outcome::Edited { results, .. } = &split.outcome else {
            panic!("the split must commit");
        };
        let [librecompose_project_core::CommandResult::ClipSplit { clip, piece }] = results[..]
        else {
            panic!("one split expected, got {results:?}");
        };
        assert_eq!(clip, whole);
        assert_eq!(
            clips_at(service.snapshot(), 48_000),
            [
                (whole, (0, 44_100), (384_000, 432_000)),
                (piece, (44_100, 88_200), (432_000, 480_000))
            ]
        );
        accept(
            &mut service,
            3,
            edit([set_tempo(PerformancePosition::ORIGIN, 96)]),
        );
        assert_eq!(
            clips_at(service.snapshot(), 48_000),
            [
                (whole, (0, 44_100), (480_000, 528_000)),
                (piece, (44_100, 88_200), (528_000, 576_000))
            ]
        );
        // At the source's own rate the pieces keep its frames.
        assert_eq!(
            clips_at(service.snapshot(), 44_100),
            [
                (whole, (0, 44_100), (441_000, 485_100)),
                (piece, (44_100, 88_200), (485_100, 529_200))
            ]
        );
        let outside = service.submit(request(
            service.revision(),
            4,
            edit([librecompose_project_core::Command::SplitClip {
                clip: whole,
                at: SourceFrame::new(44_100),
            }]),
        ));
        assert_eq!(
            outside,
            Err(CommandError::Rejected {
                command: 0,
                reason: Rejection::SplitOutsideClip {
                    clip: whole,
                    at: SourceFrame::new(44_100)
                },
            })
        );
    }

    #[test]
    fn clip_commands_name_existing_tracks_sources_and_clips_only() {
        let mut service = CommandService::open(shared_example(), session());
        let held = service.snapshot().clone();
        let refusal = |reason| Err(CommandError::Rejected { command: 0, reason });
        let try_edit = |service: &mut CommandService, operation, commands: Vec<_>| {
            service.submit(request(Revision::INITIAL, operation, edit(commands)))
        };

        assert_eq!(
            try_edit(
                &mut service,
                1,
                vec![add_clip(TAKE_SOURCE, 480_001, seconds(0), None)]
            ),
            refusal(Rejection::RangeBeyondSource {
                source: SourceId::new(TAKE_SOURCE).unwrap(),
                end: SourceFrame::new(480_001),
                frames: 480_000,
            })
        );
        assert_eq!(
            try_edit(
                &mut service,
                2,
                vec![add_clip(0x86FF, 10, seconds(0), None)]
            ),
            refusal(Rejection::UnknownSource(SourceId::new(0x86FF).unwrap()))
        );
        let pass_three = Occurrence::new(bar(2), 3).unwrap();
        assert_eq!(
            try_edit(
                &mut service,
                3,
                vec![add_clip(TAKE_SOURCE, 10, seconds(0), Some(pass_three))]
            ),
            refusal(Rejection::MissingOccurrence(pass_three))
        );
        // A clip created by the batch cannot be named by a raw identity in it.
        // A control service on the same snapshot shows the identity it gets.
        let new_clip = || add_clip(TAKE_SOURCE, 10, seconds(0), None);
        let mut control = CommandService::open(held.clone(), session());
        let predicted = added(&accept(&mut control, 1, edit([new_clip()])))[0];
        let split = librecompose_project_core::Command::SplitClip {
            clip: predicted,
            at: SourceFrame::new(5),
        };
        assert_eq!(
            try_edit(&mut service, 4, vec![new_clip(), split]),
            Err(CommandError::Rejected {
                command: 1,
                reason: Rejection::UnknownClip(predicted),
            })
        );
        assert_eq!(service.snapshot(), &held);
    }
}

/// Four bars of 4/4 played twice at 120, with `g1` in written bar 2, an
/// empty audio track, a 48 kHz take of 16 s and a loop of 2 s.
fn repeated_section() -> Project {
    let timeline = Timeline::new(bars(4))
        .unwrap()
        .with_form([1, 2, 3, 4, 1, 2, 3, 4].map(bar))
        .unwrap();
    let media = Media::new(
        [
            source(TAKE_SOURCE, 48_000, 768_000),
            source(LOOP_SOURCE, 48_000, 96_000),
        ],
        [track([])],
    )
    .unwrap();
    project(
        timeline,
        Some(Score::new([g1_part(bar(2))]).unwrap()),
        media,
    )
}

fn g1_to_fret(fret: u8) -> librecompose_project_core::Command {
    librecompose_project_core::Command::ChangeFret {
        note: NoteId::new(G1).unwrap(),
        fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(fret)),
        key: librecompose_project_core::KeySignature::new(1).unwrap(),
    }
}

fn propose_now(
    service: &mut librecompose_project_core::CommandService,
    operation: u128,
    commands: impl IntoIterator<Item = librecompose_project_core::Command>,
) -> librecompose_project_core::ProposalId {
    let action = librecompose_project_core::Action::Propose {
        commands: commands.into_iter().collect(),
        playability: librecompose_project_core::Playability::Report,
    };
    match accept(service, operation, action).outcome {
        librecompose_project_core::Outcome::Proposed { proposal } => proposal,
        other => panic!("expected a proposal, got {other:?}"),
    }
}

fn approve_now(
    service: &mut librecompose_project_core::CommandService,
    operation: u128,
    proposal: librecompose_project_core::ProposalId,
) -> Result<librecompose_project_core::Receipt, librecompose_project_core::CommandError> {
    let review = service.review(proposal, librecompose_project_core::Evidence::ScoreOnly)?;
    let current = service.revision();
    service.submit(request(
        current,
        operation,
        librecompose_project_core::Action::Approve { proposal, review },
    ))
}

mod repeats {
    use super::*;
    use librecompose_project_core::{
        Command, CommandError, CommandService, Dependency, PlacementChange, Rejection, Revision,
        VoiceSlot,
    };

    fn pass(number: u128, pass: u32) -> Occurrence {
        Occurrence::new(bar(number), pass).unwrap()
    }

    /// The voice that holds `g1`.
    fn guitar_voice() -> VoiceSlot {
        VoiceSlot::new(
            librecompose_project_core::StaffId::new(STAFF).unwrap(),
            VoiceNumber::new(1).unwrap(),
        )
    }

    /// Inserts G4 as a quarter at the start of a bar of `g1`'s voice.
    fn insert_in(number: u128) -> Command {
        Command::InsertNote {
            voice: guitar_voice(),
            position: MeasurePosition::new(bar(number), LocalOffset::ZERO),
            value: WrittenValue::new(NoteValue::Quarter, 0).unwrap(),
            input: librecompose_project_core::NoteInput::Fret {
                fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(3)),
                key: librecompose_project_core::KeySignature::new(1).unwrap(),
            },
        }
    }

    fn propose_as(
        service: &mut CommandService,
        grant: librecompose_project_core::GrantId,
        operation: u128,
        commands: Vec<Command>,
    ) -> Result<librecompose_project_core::Receipt, CommandError> {
        let current = service.revision();
        service.delegate(grant).submit(request(
            current,
            operation,
            librecompose_project_core::Action::Propose {
                commands,
                playability: librecompose_project_core::Playability::Report,
            },
        ))
    }

    #[test]
    fn a_pass_two_clip_plays_once_and_its_link_must_be_resolved_before_the_repeat_goes() {
        let mut service = CommandService::open(repeated_section(), session());
        let placed = accept(
            &mut service,
            1,
            edit([
                add_clip(TAKE_SOURCE, 768_000, seconds(0), None),
                add_clip(
                    LOOP_SOURCE,
                    96_000,
                    Anchor::Beat(quarters(20)),
                    Some(pass(2, 2)),
                ),
            ]),
        );
        let [take, pass_two] = added(&placed)[..] else {
            panic!("two clips must be added");
        };
        let (_, linked) = service.snapshot().media().clip(pass_two).unwrap();
        assert_eq!(
            linked.link(),
            Some(OccurrenceLink::new(pass(2, 2), quarters(20)))
        );
        let entries = listed(service.snapshot(), 48_000);
        let g1 = NoteId::new(G1).unwrap();
        assert_eq!(attacks(&entries), [(g1, 1, 96_000), (g1, 2, 480_000)]);
        assert_eq!(
            clip_entries(&entries),
            [
                (take, (0, 768_000), (0, 768_000)),
                (pass_two, (0, 96_000), (480_000, 576_000))
            ]
        );

        // Without the repeat, bar 2 has no second pass.
        let once = Command::ChangeForm {
            order: [1, 2, 3, 4].map(bar).to_vec(),
        };
        let held = service.snapshot().clone();
        assert_eq!(
            service.submit(request(Revision::new(1), 2, edit([once.clone()]))),
            Err(CommandError::Rejected {
                command: 0,
                reason: Rejection::LinkedOccurrence {
                    clip: pass_two,
                    occurrence: pass(2, 2),
                },
            })
        );
        assert_eq!(service.snapshot(), &held);

        // Unlinking first resolves it. The clip stays where its anchor is.
        let resolved = accept(
            &mut service,
            3,
            edit([Command::UnlinkClip { clip: pass_two }, once]),
        );
        assert_eq!(
            placement_of(&resolved),
            [
                PlacementChange::Form,
                PlacementChange::Clip {
                    track: track_id(),
                    clip: pass_two
                }
            ]
        );
        let entries = listed(service.snapshot(), 48_000);
        assert_eq!(attacks(&entries), [(g1, 1, 96_000)]);
        assert_eq!(
            clip_entries(&entries)[1],
            (pass_two, (0, 96_000), (480_000, 576_000))
        );
        assert_eq!(
            service.snapshot().media().clip(pass_two).unwrap().1.link(),
            None
        );
    }

    #[test]
    fn a_change_to_a_repeated_bar_shows_both_passes_and_needs_a_grant_for_both() {
        let mut service = CommandService::open(repeated_section(), session());
        let proposal = propose_now(&mut service, 1, [g1_to_fret(2)]);
        assert_eq!(
            service.proposal(proposal).unwrap().occurrences(),
            [pass(2, 1), pass(2, 2)]
        );
        let guitar = PartId::new(GUITAR).unwrap();
        let one_pass = service
            .grant(vec![librecompose_project_core::Target::Occurrences {
                part: guitar,
                occurrences: vec![pass(2, 2)],
            }])
            .unwrap();
        let both_passes = service
            .grant(vec![librecompose_project_core::Target::Occurrences {
                part: guitar,
                occurrences: vec![pass(2, 1), pass(2, 2)],
            }])
            .unwrap();
        let ask = request(
            Revision::INITIAL,
            2,
            librecompose_project_core::Action::Propose {
                commands: vec![g1_to_fret(3)],
                playability: librecompose_project_core::Playability::Report,
            },
        );

        // The note is written once and sounds in both passes.
        assert_eq!(
            service.delegate(one_pass).submit(ask.clone()),
            Err(CommandError::OutOfScope {
                grant: one_pass,
                dependency: Dependency::Cell {
                    voice: VoiceSlot::new(
                        librecompose_project_core::StaffId::new(STAFF).unwrap(),
                        VoiceNumber::new(1).unwrap(),
                    ),
                    measure: bar(2),
                },
            })
        );
        assert!(service.delegate(both_passes).submit(ask).is_ok());
    }

    #[test]
    fn split_pieces_keep_the_link_and_each_must_be_unlinked() {
        let mut service = CommandService::open(repeated_section(), session());
        let placed = accept(
            &mut service,
            1,
            edit([add_clip(
                LOOP_SOURCE,
                96_000,
                Anchor::Beat(quarters(20)),
                Some(pass(2, 2)),
            )]),
        );
        let [whole] = added(&placed)[..] else {
            panic!("one clip must be added");
        };
        let split = accept(
            &mut service,
            2,
            edit([Command::SplitClip {
                clip: whole,
                at: SourceFrame::new(48_000),
            }]),
        );
        let librecompose_project_core::Outcome::Edited { results, .. } = &split.outcome else {
            panic!("the split must commit");
        };
        let [librecompose_project_core::CommandResult::ClipSplit { piece, .. }] = results[..]
        else {
            panic!("one split, got {results:?}");
        };
        let link = OccurrenceLink::new(pass(2, 2), quarters(20));
        assert_eq!(
            service.snapshot().media().tracks()[0]
                .clips()
                .iter()
                .map(Clip::link)
                .collect::<Vec<_>>(),
            [Some(link), Some(link)]
        );
        let once = || Command::ChangeForm {
            order: [1, 2, 3, 4].map(bar).to_vec(),
        };
        let refused = |service: &mut CommandService, operation, clip| {
            let current = service.revision();
            assert_eq!(
                service.submit(request(current, operation, edit([once()]))),
                Err(CommandError::Rejected {
                    command: 0,
                    reason: Rejection::LinkedOccurrence {
                        clip,
                        occurrence: pass(2, 2),
                    },
                })
            );
        };
        refused(&mut service, 3, whole);
        accept(&mut service, 4, edit([Command::UnlinkClip { clip: whole }]));
        refused(&mut service, 5, piece);
        accept(
            &mut service,
            6,
            edit([Command::UnlinkClip { clip: piece }, once()]),
        );
    }

    #[test]
    fn grants_cover_only_the_form_tracks_parts_and_played_occurrences_they_name() {
        // Bars 1 and 2 played twice; bars 3 and 4 are written but never
        // played. A second, empty track.
        let other_track = TrackId::new(0x8502).unwrap();
        let start = project(
            Timeline::new(bars(4))
                .unwrap()
                .with_form([1, 2, 1, 2].map(bar))
                .unwrap(),
            Some(Score::new([g1_part(bar(2))]).unwrap()),
            Media::new(
                [source(TAKE_SOURCE, 48_000, 96_000)],
                [track([]), Track::new(other_track, []).unwrap()],
            )
            .unwrap(),
        );
        let mut service = CommandService::open(start, session());
        let guitar = PartId::new(GUITAR).unwrap();
        let voice = guitar_voice();
        let ask = |operation, commands: Vec<Command>| {
            request(
                Revision::INITIAL,
                operation,
                librecompose_project_core::Action::Propose {
                    commands,
                    playability: librecompose_project_core::Playability::Report,
                },
            )
        };
        let cell = |number| Dependency::Cell {
            voice,
            measure: bar(number),
        };
        let mut grant = |targets| service.grant(targets).unwrap();
        let tempo = grant(vec![librecompose_project_core::Target::Tempo]);
        let first_track = grant(vec![librecompose_project_core::Target::Track(track_id())]);
        let elsewhere = grant(vec![librecompose_project_core::Target::Occurrences {
            part: PartId::new(0x2999).unwrap(),
            occurrences: vec![pass(2, 1), pass(2, 2)],
        }]);
        let one_pass = grant(vec![librecompose_project_core::Target::Occurrences {
            part: guitar,
            occurrences: vec![pass(2, 2)],
        }]);
        let nothing = grant(vec![librecompose_project_core::Target::Occurrences {
            part: guitar,
            occurrences: vec![],
        }]);
        let both = grant(vec![librecompose_project_core::Target::Occurrences {
            part: guitar,
            occurrences: vec![pass(2, 1), pass(2, 2)],
        }]);
        let out_of = |grant, dependency| Err(CommandError::OutOfScope { grant, dependency });

        let form = Command::ChangeForm {
            order: [1, 2, 3, 4].map(bar).to_vec(),
        };
        assert_eq!(
            service.delegate(tempo).submit(ask(1, vec![form])),
            out_of(tempo, Dependency::Form)
        );
        let on_other_track = Command::AddClip {
            track: other_track,
            source: SourceId::new(TAKE_SOURCE).unwrap(),
            range: frames(0, 10),
            anchor: seconds(0),
            link: None,
        };
        assert_eq!(
            service
                .delegate(first_track)
                .submit(ask(2, vec![on_other_track])),
            out_of(first_track, Dependency::Track(other_track))
        );
        assert_eq!(
            service
                .delegate(elsewhere)
                .submit(ask(3, vec![g1_to_fret(2)])),
            out_of(elsewhere, cell(2))
        );
        // A measure the form never plays has no occurrence to grant.
        assert_eq!(
            service
                .delegate(one_pass)
                .submit(ask(4, vec![insert_in(4)])),
            out_of(one_pass, cell(4))
        );
        assert_eq!(
            service.delegate(nothing).submit(ask(5, vec![insert_in(3)])),
            out_of(nothing, cell(3))
        );
        assert!(
            service
                .delegate(both)
                .submit(ask(6, vec![g1_to_fret(2)]))
                .is_ok()
        );
    }

    #[test]
    fn a_batch_that_repeats_a_bar_and_changes_it_shows_and_needs_every_pass() {
        let start = project(
            Timeline::new(bars(4)).unwrap(),
            Some(Score::new([g1_part(bar(2))]).unwrap()),
            Media::new([], [track([])]).unwrap(),
        );
        let mut service = CommandService::open(start, session());
        let repeat = || Command::ChangeForm {
            order: [1, 2, 3, 4, 1, 2, 3, 4].map(bar).to_vec(),
        };
        let proposal = propose_now(&mut service, 1, [repeat(), g1_to_fret(2)]);
        assert_eq!(
            service.proposal(proposal).unwrap().occurrences(),
            [pass(2, 1), pass(2, 2)]
        );
        let first_pass = service
            .grant(vec![
                librecompose_project_core::Target::Form,
                librecompose_project_core::Target::Occurrences {
                    part: PartId::new(GUITAR).unwrap(),
                    occurrences: vec![pass(2, 1)],
                },
            ])
            .unwrap();
        let ask = request(
            Revision::INITIAL,
            2,
            librecompose_project_core::Action::Propose {
                commands: vec![repeat(), g1_to_fret(3)],
                playability: librecompose_project_core::Playability::Report,
            },
        );
        assert_eq!(
            service.delegate(first_pass).submit(ask),
            Err(CommandError::OutOfScope {
                grant: first_pass,
                dependency: Dependency::Cell {
                    voice: VoiceSlot::new(
                        librecompose_project_core::StaffId::new(STAFF).unwrap(),
                        VoiceNumber::new(1).unwrap(),
                    ),
                    measure: bar(2),
                },
            })
        );
    }

    #[test]
    fn a_batch_that_drops_a_pass_and_changes_the_bar_shows_and_needs_both_passes() {
        let mut service = CommandService::open(repeated_section(), session());
        let once = || Command::ChangeForm {
            order: [1, 2, 3, 4].map(bar).to_vec(),
        };
        let proposal = propose_now(&mut service, 1, [once(), g1_to_fret(2)]);
        // The candidate plays bar 2 once; the second pass is only in the base.
        assert_eq!(
            service.proposal(proposal).unwrap().occurrences(),
            [pass(2, 1), pass(2, 2)]
        );
        let first_pass = service
            .grant(vec![
                librecompose_project_core::Target::Form,
                librecompose_project_core::Target::Occurrences {
                    part: PartId::new(GUITAR).unwrap(),
                    occurrences: vec![pass(2, 1)],
                },
            ])
            .unwrap();
        assert_eq!(
            propose_as(&mut service, first_pass, 2, vec![once(), g1_to_fret(3)]),
            Err(CommandError::OutOfScope {
                grant: first_pass,
                dependency: Dependency::Cell {
                    voice: guitar_voice(),
                    measure: bar(2),
                },
            })
        );
    }

    #[test]
    fn a_review_lists_the_occurrences_of_several_bars_in_performance_order() {
        let mut service = CommandService::open(repeated_section(), session());
        let proposal = propose_now(&mut service, 1, [insert_in(3), g1_to_fret(2)]);
        assert_eq!(
            service.proposal(proposal).unwrap().occurrences(),
            [pass(2, 1), pass(3, 1), pass(2, 2), pass(3, 2)]
        );
    }

    #[test]
    fn a_proposal_under_an_occurrence_grant_is_approved_by_the_trusted_caller() {
        let mut service = CommandService::open(repeated_section(), session());
        let both = service
            .grant(vec![librecompose_project_core::Target::Occurrences {
                part: PartId::new(GUITAR).unwrap(),
                occurrences: vec![pass(2, 1), pass(2, 2)],
            }])
            .unwrap();
        let receipt = propose_as(&mut service, both, 1, vec![g1_to_fret(2)]).unwrap();
        let librecompose_project_core::Outcome::Proposed { proposal } = receipt.outcome else {
            panic!("the delegate must propose, got {:?}", receipt.outcome);
        };

        approve_now(&mut service, 2, proposal).unwrap();

        let g1 = service
            .snapshot()
            .describe_note(NoteId::new(G1).unwrap())
            .unwrap();
        assert_eq!(g1.midi(), Some(66));
    }

    /// Four bars of 4/4 played `passes` times, with `g1` in bar 2.
    fn played(passes: usize) -> Project {
        let order: Vec<MeasureId> = (0..passes).flat_map(|_| [1, 2, 3, 4].map(bar)).collect();
        project(
            Timeline::new(bars(4)).unwrap().with_form(order).unwrap(),
            Some(Score::new([g1_part(bar(2))]).unwrap()),
            Media::new([], [track([])]).unwrap(),
        )
    }

    fn passes_of_bar_2(passes: &[u32]) -> librecompose_project_core::Target {
        librecompose_project_core::Target::Occurrences {
            part: PartId::new(GUITAR).unwrap(),
            occurrences: passes.iter().map(|&number| pass(2, number)).collect(),
        }
    }

    /// Proposes `commands` under a new grant of `targets`; a refusal must
    /// leave the snapshot, revision and both stacks as they were.
    fn propose_under(
        start: &Project,
        targets: Vec<librecompose_project_core::Target>,
        commands: Vec<Command>,
    ) -> Result<librecompose_project_core::Receipt, CommandError> {
        let mut service = CommandService::open(start.clone(), session());
        let grant = service.grant(targets).unwrap();
        let result = propose_as(&mut service, grant, 1, commands);
        if result.is_err() {
            assert_eq!(service.snapshot(), start);
            assert_eq!(service.revision(), Revision::INITIAL);
            assert_eq!(service.undo_stack().len(), 0);
            assert_eq!(service.redo_stack().len(), 0);
        }
        result
    }

    fn refused(result: Result<librecompose_project_core::Receipt, CommandError>) -> bool {
        matches!(
            result,
            Err(CommandError::OutOfScope {
                dependency: Dependency::Cell { .. },
                ..
            })
        )
    }

    #[test]
    fn targets_of_one_grant_combine_their_occurrences_of_a_part() {
        let start = played(4);
        let fret = || vec![g1_to_fret(2)];
        // All 14 ordered splits of the four passes into two nonempty targets.
        for mask in 1_u32..15 {
            let left: Vec<u32> = (1..=4).filter(|n| mask & (1 << (n - 1)) != 0).collect();
            let right: Vec<u32> = (1..=4).filter(|n| mask & (1 << (n - 1)) == 0).collect();
            let receipt = propose_under(
                &start,
                vec![passes_of_bar_2(&left), passes_of_bar_2(&right)],
                fret(),
            );
            assert!(receipt.is_ok(), "{left:?} + {right:?}: {receipt:?}");
        }
        // Order, overlaps and repeats within the grant do not matter.
        for targets in [
            vec![passes_of_bar_2(&[4, 3, 2, 1])],
            vec![passes_of_bar_2(&[1, 2, 3]), passes_of_bar_2(&[2, 3, 4])],
            vec![passes_of_bar_2(&[4, 4]), passes_of_bar_2(&[1, 2, 3, 1])],
        ] {
            assert!(propose_under(&start, targets, fret()).is_ok());
        }
        // Every pass must be covered, by the guitar's own targets.
        let other_part = librecompose_project_core::Target::Occurrences {
            part: PartId::new(0x2999).unwrap(),
            occurrences: vec![pass(2, 4)],
        };
        for targets in [
            vec![passes_of_bar_2(&[1, 2]), passes_of_bar_2(&[3])],
            vec![passes_of_bar_2(&[1, 2, 3]), passes_of_bar_2(&[3, 3])],
            vec![passes_of_bar_2(&[1, 2, 3]), other_part],
            vec![passes_of_bar_2(&[]), passes_of_bar_2(&[])],
        ] {
            assert!(refused(propose_under(&start, targets, fret())));
        }
        // A copy of pass 2 cannot stand in for pass 1.
        assert!(refused(propose_under(
            &played(2),
            vec![passes_of_bar_2(&[2]), passes_of_bar_2(&[2])],
            fret()
        )));
        // An unplayed bar is never covered by occurrences.
        let union = vec![passes_of_bar_2(&[1, 2]), passes_of_bar_2(&[3, 4])];
        assert!(refused(propose_under(
            &start,
            union.clone(),
            vec![insert_in(3)]
        )));
        let unplayed = project(
            Timeline::new(bars(4))
                .unwrap()
                .with_form([1, 2, 1, 2].map(bar))
                .unwrap(),
            Some(Score::new([g1_part(bar(2))]).unwrap()),
            Media::new([], [track([])]).unwrap(),
        );
        assert!(refused(propose_under(
            &unplayed,
            vec![passes_of_bar_2(&[1]), passes_of_bar_2(&[2])],
            vec![insert_in(4)]
        )));
    }

    #[test]
    fn separate_grants_never_combine() {
        let mut service = CommandService::open(played(2), session());
        let first = service.grant(vec![passes_of_bar_2(&[1])]).unwrap();
        let second = service.grant(vec![passes_of_bar_2(&[2])]).unwrap();
        for (operation, grant) in [(1, first), (2, second)] {
            assert!(refused(propose_as(
                &mut service,
                grant,
                operation,
                vec![g1_to_fret(2)]
            )));
        }
    }

    #[test]
    fn a_split_grant_adds_or_removes_passes_like_one_target() {
        let form = |passes: usize| Command::ChangeForm {
            order: (0..passes).flat_map(|_| [1, 2, 3, 4].map(bar)).collect(),
        };
        // Adding a third pass needs it in the grant.
        let two = played(2);
        let adding = || vec![form(3), g1_to_fret(2)];
        let form_target = librecompose_project_core::Target::Form;
        assert!(refused(propose_under(
            &two,
            vec![
                form_target.clone(),
                passes_of_bar_2(&[1]),
                passes_of_bar_2(&[2])
            ],
            adding()
        )));
        assert!(
            propose_under(
                &two,
                vec![
                    form_target.clone(),
                    passes_of_bar_2(&[1]),
                    passes_of_bar_2(&[2, 3])
                ],
                adding()
            )
            .is_ok()
        );
        // Removing the fourth pass still needs it.
        let four = played(4);
        let removing = || vec![form(3), g1_to_fret(2)];
        assert!(refused(propose_under(
            &four,
            vec![
                form_target.clone(),
                passes_of_bar_2(&[1, 2]),
                passes_of_bar_2(&[3])
            ],
            removing()
        )));
        assert!(
            propose_under(
                &four,
                vec![
                    form_target,
                    passes_of_bar_2(&[1, 2]),
                    passes_of_bar_2(&[3, 4])
                ],
                removing()
            )
            .is_ok()
        );
    }

    #[test]
    fn one_target_and_its_split_authorize_the_same_proposal_and_one_approval() {
        let start = played(2);
        let mut outcomes = Vec::new();
        for targets in [
            vec![passes_of_bar_2(&[1, 2])],
            vec![passes_of_bar_2(&[1]), passes_of_bar_2(&[2])],
        ] {
            let mut service = CommandService::open(start.clone(), session());
            let grant = service.grant(targets).unwrap();
            let receipt = propose_as(&mut service, grant, 1, vec![g1_to_fret(2)]).unwrap();
            let librecompose_project_core::Outcome::Proposed { proposal } = receipt.outcome else {
                panic!("a proposal, got {:?}", receipt.outcome);
            };
            let shown = service.proposal(proposal).unwrap().clone();
            let review = service
                .review(proposal, librecompose_project_core::Evidence::ScoreOnly)
                .unwrap();
            let approve = request(
                Revision::INITIAL,
                2,
                librecompose_project_core::Action::Approve { proposal, review },
            );
            let approved = service.submit(approve.clone()).unwrap();
            assert_eq!(service.submit(approve), Ok(approved.clone()));
            assert_eq!(service.undo_stack().len(), 1);
            outcomes.push((
                shown.occurrences().to_vec(),
                shown.reads().to_vec(),
                shown.writes().to_vec(),
                approved.revision,
                service.snapshot().clone(),
            ));
        }
        assert_eq!(outcomes[0], outcomes[1]);
        assert_eq!(outcomes[0].0, [pass(2, 1), pass(2, 2)]);
    }

    #[test]
    fn a_form_proposal_depends_on_the_whole_document() {
        let mut service = CommandService::open(repeated_section(), session());
        let once = Command::ChangeForm {
            order: [1, 2, 3, 4].map(bar).to_vec(),
        };
        let proposal = propose_now(&mut service, 1, [once]);
        assert!(
            service
                .proposal(proposal)
                .unwrap()
                .reads()
                .contains(&Dependency::Document)
        );
        // An unrelated clip on the track.
        accept(
            &mut service,
            2,
            edit([add_clip(TAKE_SOURCE, 10, seconds(30), None)]),
        );

        assert_eq!(service.changed(proposal), Ok(vec![Dependency::Document]));
    }
}

mod proposals {
    use super::*;
    use librecompose_project_core::{
        Action, Command, CommandError, CommandService, Dependency, PlacementChange, Rejection,
        Revision, Target,
    };

    #[test]
    fn a_mixed_batch_with_an_invalid_clip_changes_nothing() {
        let mut service = CommandService::open(shared_example(), session());
        accept(&mut service, 1, edit(take_and_loop()));
        let held = service.snapshot().clone();
        let (undo, redo) = (service.undo_stack().len(), service.redo_stack().len());

        let mixed = service.submit(request(
            Revision::new(1),
            2,
            edit([
                g1_to_fret(2),
                set_tempo(PerformancePosition::ORIGIN, 96),
                add_clip(LOOP_SOURCE, 88_201, Anchor::Beat(quarters(20)), None),
            ]),
        ));

        assert_eq!(
            mixed,
            Err(CommandError::Rejected {
                command: 2,
                reason: Rejection::RangeBeyondSource {
                    source: SourceId::new(LOOP_SOURCE).unwrap(),
                    end: SourceFrame::new(88_201),
                    frames: 88_200,
                },
            })
        );
        assert_eq!(service.snapshot(), &held);
        assert_eq!(
            service.snapshot().timeline().tempo(),
            held.timeline().tempo()
        );
        assert_eq!(service.revision(), Revision::new(1));
        assert_eq!(
            (service.undo_stack().len(), service.redo_stack().len()),
            (undo, redo)
        );
    }

    #[test]
    fn competing_tempo_proposals_stay_stale_after_undo() {
        let mut service = CommandService::open(shared_example(), session());
        let slower = propose_now(
            &mut service,
            1,
            [set_tempo(PerformancePosition::ORIGIN, 96)],
        );
        let faster = propose_now(
            &mut service,
            2,
            [set_tempo(PerformancePosition::ORIGIN, 132)],
        );
        let fret = propose_now(&mut service, 3, [g1_to_fret(2)]);
        assert_eq!(
            service.proposal(slower).unwrap().reads(),
            [Dependency::Tempo, Dependency::Form]
        );
        assert_eq!(
            service.proposal(slower).unwrap().placement(),
            [PlacementChange::Tempo {
                from: PerformancePosition::ORIGIN
            }]
        );

        approve_now(&mut service, 4, slower).unwrap();
        accept(&mut service, 5, Action::Undo);

        assert_eq!(service.changed(faster), Ok(vec![Dependency::Tempo]));
        // A fret edit reads no tempo, so it is still fresh.
        assert_eq!(service.changed(fret), Ok(vec![]));
        assert!(approve_now(&mut service, 6, fret).is_ok());
    }

    #[test]
    fn a_tempo_approval_keeps_a_disjoint_score_edit() {
        let mut service = CommandService::open(shared_example(), session());
        let slower = propose_now(
            &mut service,
            1,
            [set_tempo(PerformancePosition::ORIGIN, 96)],
        );
        accept(&mut service, 2, edit([g1_to_fret(2)]));

        let approved = approve_now(&mut service, 3, slower).unwrap();

        assert_eq!(approved.revision, Revision::new(2));
        let g1 = service
            .snapshot()
            .describe_note(NoteId::new(G1).unwrap())
            .unwrap();
        assert_eq!(g1.midi(), Some(66));
        assert_eq!(
            service.snapshot().timeline().tempo().changes()[0].mark(),
            quarter_tempo(96)
        );
        // The rendered timing follows: bar 5 at 10 s.
        assert_eq!(
            frame(service.snapshot().timeline(), quarters(16), 48_000),
            480_000
        );
    }

    fn reads_of(
        service: &mut CommandService,
        operation: u128,
        command: Command,
    ) -> Vec<Dependency> {
        let proposal = propose_now(service, operation, [command]);
        service.proposal(proposal).unwrap().reads().to_vec()
    }

    #[test]
    fn tempo_and_clip_commands_read_the_tempo_map_the_form_and_their_track() {
        let mut service = CommandService::open(shared_example(), session());
        let [take, _] = added(&accept(&mut service, 1, edit(take_and_loop())))[..] else {
            panic!("two clips must be added");
        };
        let placement = [Dependency::Tempo, Dependency::Form];
        let on_track = [
            Dependency::Track(track_id()),
            Dependency::Tempo,
            Dependency::Form,
        ];

        assert_eq!(
            reads_of(&mut service, 2, set_tempo(quarters(16), 100)),
            placement
        );
        assert_eq!(
            reads_of(&mut service, 3, Command::RemoveTempo { at: quarters(16) }),
            placement
        );
        assert_eq!(
            reads_of(
                &mut service,
                4,
                add_clip(TAKE_SOURCE, 10, seconds(30), None)
            ),
            on_track
        );
        assert_eq!(
            reads_of(
                &mut service,
                5,
                add_clip(
                    TAKE_SOURCE,
                    10,
                    Anchor::Beat(quarters(4)),
                    Some(Occurrence::new(bar(2), 1).unwrap())
                )
            ),
            on_track
        );
        assert_eq!(
            reads_of(
                &mut service,
                6,
                Command::SplitClip {
                    clip: take,
                    at: SourceFrame::new(48_000),
                }
            ),
            on_track
        );
        assert_eq!(
            reads_of(&mut service, 7, Command::UnlinkClip { clip: take }),
            [Dependency::Track(track_id())]
        );
    }

    #[test]
    fn a_tempo_or_clip_proposal_is_stale_once_the_music_moves_under_it() {
        // Bar 5 at 100 and a take at 8 s, reviewed while bar 5 starts at
        // quarter 16 and 8 s. Then bars 1 and 2 are repeated by hand, so
        // quarter 16 starts bar 3.
        let mut service = CommandService::open(shared_example(), session());
        let faster = propose_now(&mut service, 1, [set_tempo(quarters(16), 100)]);
        let take = propose_now(
            &mut service,
            2,
            [add_clip(TAKE_SOURCE, 96_000, seconds(8), None)],
        );
        accept(
            &mut service,
            3,
            edit([Command::ChangeForm {
                order: [1, 2, 1, 2, 3, 4, 5, 6, 7, 8].map(bar).to_vec(),
            }]),
        );
        assert_eq!(service.changed(faster), Ok(vec![Dependency::Form]));
        assert_eq!(service.changed(take), Ok(vec![Dependency::Form]));
        assert_eq!(
            approve_now(&mut service, 4, faster),
            Err(CommandError::StaleProposal {
                proposal: faster,
                changed: vec![Dependency::Form],
            })
        );

        // A first tempo of 96 moves bar 5 to 10 s, away from the take.
        let mut service = CommandService::open(shared_example(), session());
        let take = propose_now(
            &mut service,
            1,
            [add_clip(TAKE_SOURCE, 96_000, seconds(8), None)],
        );
        accept(
            &mut service,
            2,
            edit([set_tempo(PerformancePosition::ORIGIN, 96)]),
        );
        assert_eq!(
            approve_now(&mut service, 3, take),
            Err(CommandError::StaleProposal {
                proposal: take,
                changed: vec![Dependency::Tempo],
            })
        );
    }

    #[test]
    fn an_approval_keeps_disjoint_timing_and_clips_and_applies_its_own_track() {
        // A fret proposal, then a manual tempo and a manual take.
        let mut service = CommandService::open(shared_example(), session());
        let fret = propose_now(&mut service, 1, [g1_to_fret(2)]);
        accept(
            &mut service,
            2,
            edit([set_tempo(PerformancePosition::ORIGIN, 96)]),
        );
        let take = added(&accept(
            &mut service,
            3,
            edit([add_clip(TAKE_SOURCE, 96_000, seconds(8), None)]),
        ));
        approve_now(&mut service, 4, fret).unwrap();
        let published = service.snapshot();
        let g1 = NoteId::new(G1).unwrap();
        assert_eq!(published.describe_note(g1).unwrap().midi(), Some(66));
        assert_eq!(
            published.timeline().tempo().changes()[0].mark(),
            quarter_tempo(96)
        );
        let clips = |project: &Project| -> Vec<ClipId> {
            project.media().tracks()[0]
                .clips()
                .iter()
                .map(Clip::id)
                .collect()
        };
        assert_eq!(clips(published), take);

        // A clip proposal, then a manual fret edit: the approval adds the
        // reviewed clip and keeps the edit.
        let mut service = CommandService::open(shared_example(), session());
        let placing = propose_now(
            &mut service,
            1,
            [add_clip(TAKE_SOURCE, 96_000, seconds(8), None)],
        );
        let reserved: Vec<ClipId> = service
            .proposal(placing)
            .unwrap()
            .results()
            .iter()
            .filter_map(|result| match result {
                librecompose_project_core::CommandResult::ClipAdded { clip, .. } => Some(*clip),
                _ => None,
            })
            .collect();
        accept(&mut service, 2, edit([g1_to_fret(2)]));
        approve_now(&mut service, 3, placing).unwrap();
        assert_eq!(clips(service.snapshot()), reserved);
        assert_eq!(
            service.snapshot().describe_note(g1).unwrap().midi(),
            Some(66)
        );
    }

    #[test]
    fn delegates_need_grants_for_the_tempo_and_for_a_track() {
        let mut service = CommandService::open(shared_example(), session());
        let tempo = service.grant(vec![Target::Tempo]).unwrap();
        let audio = service.grant(vec![Target::Track(track_id())]).unwrap();
        let ask = |operation, command: Command| {
            request(
                Revision::INITIAL,
                operation,
                Action::Propose {
                    commands: vec![command],
                    playability: librecompose_project_core::Playability::Report,
                },
            )
        };

        assert!(
            service
                .delegate(tempo)
                .submit(ask(1, set_tempo(PerformancePosition::ORIGIN, 96)))
                .is_ok()
        );
        assert_eq!(
            service
                .delegate(audio)
                .submit(ask(2, set_tempo(PerformancePosition::ORIGIN, 96))),
            Err(CommandError::OutOfScope {
                grant: audio,
                dependency: Dependency::Tempo
            })
        );
        assert!(
            service
                .delegate(audio)
                .submit(ask(3, add_clip(TAKE_SOURCE, 10, seconds(0), None)))
                .is_ok()
        );
        assert_eq!(
            service
                .delegate(tempo)
                .submit(ask(4, add_clip(TAKE_SOURCE, 10, seconds(0), None))),
            Err(CommandError::OutOfScope {
                grant: tempo,
                dependency: Dependency::Track(track_id()),
            })
        );
    }
}

mod identities {
    use super::*;
    use librecompose_project_core::{Action, CommandService, Revision};

    #[test]
    fn a_new_clip_skips_every_identity_of_the_media() {
        // The media's identities are larger than any of the score, so a
        // record that ignored them would issue one of them again.
        let media = Media::new(
            [source(0x9000_0001, 48_000, 96_000)],
            [Track::new(
                TrackId::new(0x9000_0002).unwrap(),
                [clip(0x9000_0003, 0x9000_0001, 0, 48_000, seconds(0))],
            )
            .unwrap()],
        )
        .unwrap();
        let start = project(
            Timeline::new(bars(2)).unwrap(),
            Some(Score::new([g1_part(bar(1))]).unwrap()),
            media,
        );
        let mut service = CommandService::open(start, session());
        let add = librecompose_project_core::Command::AddClip {
            track: TrackId::new(0x9000_0002).unwrap(),
            source: SourceId::new(0x9000_0001).unwrap(),
            range: frames(48_000, 96_000),
            anchor: seconds(1),
            link: None,
        };

        let receipt = accept(&mut service, 1, edit([add]));

        let [new] = added(&receipt)[..] else {
            panic!("one clip must be added");
        };
        assert!(
            ![0x9000_0001, 0x9000_0002, 0x9000_0003]
                .map(id)
                .contains(&new)
        );
        assert_eq!(receipt.revision, Revision::new(1));
    }

    #[test]
    fn a_new_clip_skips_a_source_or_a_track_with_the_highest_identity() {
        for (source_id, track) in [(0x9000_0002, 0x9000_0001), (0x9000_0001, 0x9000_0002)] {
            let track = TrackId::new(track).unwrap();
            let media = Media::new(
                [source(source_id, 48_000, 96_000)],
                [Track::new(track, []).unwrap()],
            )
            .unwrap();
            let start = project(
                Timeline::new(bars(2)).unwrap(),
                Some(Score::new([g1_part(bar(1))]).unwrap()),
                media,
            );
            let mut service = CommandService::open(start, session());
            let add = librecompose_project_core::Command::AddClip {
                track,
                source: SourceId::new(source_id).unwrap(),
                range: frames(0, 48_000),
                anchor: seconds(0),
                link: None,
            };
            let receipt = accept(&mut service, 1, edit([add]));
            assert_eq!(added(&receipt), [id(0x9000_0003)]);
        }
    }

    #[test]
    fn undo_and_redo_of_a_new_clip_keep_its_identity() {
        let mut service = CommandService::open(shared_example(), session());
        let start = service.snapshot().clone();
        let placed = accept(&mut service, 1, edit(take_and_loop()));
        let clips = added(&placed);
        let placed_media = service.snapshot().media().clone();

        accept(&mut service, 2, Action::Undo);
        assert_eq!(service.snapshot(), &start);
        let redone = accept(&mut service, 3, Action::Redo);

        assert_eq!(service.snapshot().media(), &placed_media);
        assert_eq!(
            placement_of(&redone),
            clips
                .iter()
                .map(|&clip| librecompose_project_core::PlacementChange::Clip {
                    track: track_id(),
                    clip
                })
                .collect::<Vec<_>>()
        );
    }
}
