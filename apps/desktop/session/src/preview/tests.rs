use librecompose_project_core::{
    Action, Alteration, Anchor, BarlineEnd, BarlineStart, Clip, ClipId, Command, CommandService,
    Event, EventId, Fingering, Fret, GraceEvent, GraceEventId, GraceKind, InstrumentAssignment,
    KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition, Media, Note, NoteId, NoteValue,
    OperationId, Part, PartId, PercussionKit, PercussionSound, PercussionSoundId,
    PerformancePosition, Playability, ProjectId, Rational, RepeatMarker, Request, Score, Source,
    SourceFrame, SourceId, SourceRange, SpelledPitch, Staff, StaffId, Step, StringNumber,
    TempoChange, TempoMap, TempoMark, Tie, TimeSignature, Timeline, Track, TrackId, Voice,
    VoiceNumber, WrittenTempo, WrittenValue,
};

use super::*;

fn bar(number: u128) -> MeasureId {
    MeasureId::new(number).unwrap()
}

fn timeline(bars: u128) -> Timeline {
    let meter = TimeSignature::new(4, 4).unwrap();
    Timeline::new((1..=bars).map(|id| Measure::with_time_signature(bar(id), meter))).unwrap()
}

fn q(n: i64) -> PerformancePosition {
    PerformancePosition::new(Rational::new(n, 1).unwrap())
}

fn at(bar_number: u128, quarter: i64) -> MeasurePosition {
    MeasurePosition::new(
        bar(bar_number),
        LocalOffset::new(q(quarter).quarters()).unwrap(),
    )
}

fn value(note: NoteValue) -> WrittenValue {
    WrittenValue::new(note, 0).unwrap()
}

fn event(number: u128, bar_number: u128, quarter: i64, length: NoteValue, notes: &[Note]) -> Event {
    Event::chord(
        EventId::new(number).unwrap(),
        at(bar_number, quarter),
        value(length),
        notes.iter().cloned(),
    )
    .unwrap()
}

fn pitched(id: u128, step: Step) -> Note {
    Note::pitched(
        NoteId::new(id).unwrap(),
        SpelledPitch::new(step, Alteration::Natural, 4).unwrap(),
    )
}

fn voice(number: u8, events: impl IntoIterator<Item = Event>) -> Voice {
    Voice::new(VoiceNumber::new(number).unwrap(), events).unwrap()
}

fn part(number: u128, instrument: InstrumentAssignment, voices: &[Voice]) -> Part {
    let staff = Staff::new(StaffId::new(number).unwrap(), voices.iter().cloned()).unwrap();
    Part::new(PartId::new(number).unwrap(), instrument, [staff]).unwrap()
}

fn project(timeline: Timeline, parts: &[Part], ties: &[Tie]) -> Project {
    let score = Score::new(parts.iter().cloned())
        .unwrap()
        .with_ties(ties.iter().copied())
        .unwrap();
    Project::new(ProjectId::new(1).unwrap(), timeline, Some(score)).unwrap()
}

fn compile(project: &Project, rate: u32) -> Result<Preview, CallError> {
    prepare(
        project,
        SessionId::new(1).unwrap(),
        PreviewCall {
            session: "s1".into(),
            revision: project.revision().get().to_string(),
            rate,
        },
    )
}

fn intervals(preview: &Preview) -> Vec<(u8, u32, u32)> {
    preview
        .holds
        .iter()
        .map(|hold| (hold.key, hold.start, hold.end))
        .collect()
}

#[test]
fn guitar_xml_fret_edit_undo_and_redo_at_both_output_rates() {
    let fixture = include_bytes!("../../../../../tests/fixtures/import/guitar.musicxml");
    let project = crate::import::parse_xml_or_mxl("guitar.musicxml", fixture)
        .prepare()
        .project
        .unwrap();
    let note = project.describe_notes().next().unwrap();
    let mut service = CommandService::open(project, SessionId::new(1).unwrap());
    let actions = [
        Action::Edit {
            commands: vec![Command::ChangeFret {
                note: note.note,
                fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(2)),
                key: KeySignature::new(1).unwrap(),
            }],
            playability: Playability::Require,
        },
        Action::Undo,
        Action::Redo,
    ];
    let check = |service: &CommandService, key| {
        let snapshot = service.snapshot();
        let before = service.revision();
        for (rate, release, end) in [(48_000, 24_000, 96_000), (44_100, 22_050, 88_200)] {
            let preview = compile(snapshot, rate).unwrap();
            assert_eq!(intervals(&preview), [(key, 0, release)]);
            assert_eq!(preview.end_frame, end);
            assert_eq!(
                preview.bars,
                [Bar {
                    number: 1,
                    start: 0,
                    end
                }]
            );
            assert_eq!(
                serde_json::to_value(preview).unwrap(),
                serde_json::json!({
                    "rate": rate, "session": "s1", "revision": before.get().to_string(), "endFrame": end,
                    "holds": [{"key":key, "velocity": 80, "start":0, "end":release}],
                    "bars": [{"number":1,"start":0,"end":end}]
                })
            );
        }
        let after = service.snapshot().describe_notes().next().unwrap();
        assert_eq!(
            (after.note, after.event, service.revision()),
            (note.note, note.event, before)
        );
    };
    check(&service, 64);
    for (index, (action, key)) in actions.into_iter().zip([66, 64, 66]).enumerate() {
        service
            .submit(Request {
                project: service.snapshot().id(),
                session: service.session(),
                expected: service.revision(),
                operation: OperationId::new(index as u128 + 1).unwrap(),
                action,
            })
            .unwrap();
        check(&service, key);
    }
}

#[test]
fn chord_overlap_and_realized_tie_share_only_the_intended_holds() {
    use NoteValue::{Quarter, Whole};
    let piano = part(
        1,
        InstrumentAssignment::piano(),
        &[
            voice(
                1,
                [
                    event(1, 1, 0, Whole, &[pitched(1, Step::E), pitched(2, Step::G)]),
                    event(2, 2, 0, Quarter, &[pitched(3, Step::E)]),
                ],
            ),
            voice(2, [event(3, 1, 1, Quarter, &[pitched(4, Step::E)])]),
        ],
    );
    let second_piano = part(
        2,
        InstrumentAssignment::piano(),
        &[voice(1, [event(4, 1, 1, Quarter, &[pitched(5, Step::E)])])],
    );
    let tie = Tie::new(NoteId::new(1).unwrap(), NoteId::new(3).unwrap());
    let score = project(timeline(2), &[piano, second_piano], &[tie]);
    assert_eq!(
        intervals(&compile(&score, 48_000).unwrap()),
        [(64, 0, 120_000), (67, 0, 96_000), (64, 24_000, 48_000)]
    );
}

#[test]
fn explicit_form_and_tempo_place_occurrences_including_rests() {
    let tempo = |bpm| TempoMark::quarter(q(bpm).quarters()).unwrap();
    let map = TempoMap::new([
        TempoChange::new(q(0), tempo(120)),
        TempoChange::new(q(1), tempo(60)),
        TempoChange::new(q(4), tempo(120)),
    ])
    .unwrap();
    let timeline = timeline(3)
        .with_form([bar(2), bar(3), bar(2)])
        .unwrap()
        .with_tempo(map);
    let piano = part(
        1,
        InstrumentAssignment::piano(),
        &[voice(
            1,
            [
                event(1, 1, 0, NoteValue::Half, &[pitched(1, Step::G)]),
                event(2, 2, 0, NoteValue::Half, &[pitched(2, Step::E)]),
            ],
        )],
    );
    let unperformed = part(
        2,
        InstrumentAssignment::piano(),
        &[voice(
            1,
            [event(3, 1, 0, NoteValue::Quarter, &[pitched(3, Step::E)])],
        )],
    );
    let preview = compile(&project(timeline, &[piano, unperformed], &[]), 48_000).unwrap();
    assert_eq!(
        intervals(&preview),
        [(64, 0, 72_000), (64, 264_000, 312_000)]
    );
    assert_eq!(
        preview.bars,
        [
            Bar {
                number: 2,
                start: 0,
                end: 168_000
            },
            Bar {
                number: 3,
                start: 168_000,
                end: 264_000
            },
            Bar {
                number: 2,
                start: 264_000,
                end: 360_000
            },
        ]
    );
}

#[test]
fn refuses_silent_scores_and_out_of_range_output_rates() {
    let empty = project(timeline(1), &[], &[]);
    assert_eq!(compile(&empty, 48_000).unwrap_err().reason, "previewEmpty");
    for rate in [0, 31_999, 192_001] {
        assert_eq!(compile(&empty, rate).unwrap_err().reason, "previewRate");
    }
}

#[test]
fn refuses_ignored_authored_marks_and_grace_notes() {
    let event = event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)]);
    let piano = part(
        1,
        InstrumentAssignment::piano(),
        &[voice(1, [event.clone()])],
    );
    let with_repeat = timeline(1)
        .with_repeat_markers([RepeatMarker::new(
            bar(1),
            BarlineStart::RepeatStart,
            BarlineEnd::Normal,
            None,
        )])
        .unwrap();
    let with_tempo = timeline(1)
        .with_written_tempos([WrittenTempo::new(at(1, 0), TempoMark::DEFAULT)])
        .unwrap();
    for (timeline, reason) in [
        (with_repeat, "previewRepeats"),
        (with_tempo, "previewTempos"),
    ] {
        assert_eq!(
            compile(
                &project(timeline, std::slice::from_ref(&piano), &[]),
                48_000
            )
            .unwrap_err()
            .reason,
            reason
        );
    }
    let grace = GraceEvent::new(
        GraceEventId::new(1).unwrap(),
        at(1, 0),
        0,
        GraceKind::Acciaccatura,
        value(NoteValue::Eighth),
        pitched(2, Step::F),
    )
    .unwrap();
    let voice = voice(1, [event]).with_grace_events([grace]).unwrap();
    let piano = part(1, InstrumentAssignment::piano(), &[voice]);
    assert_eq!(
        compile(&project(timeline(1), &[piano], &[]), 48_000)
            .unwrap_err()
            .reason,
        "previewGrace"
    );
}

#[test]
fn refuses_percussion_and_audio_clips_without_a_partial_preview() {
    let drum = PercussionSoundId::new(1).unwrap();
    let kit = PercussionKit::new([PercussionSound::new(drum, "Kick", Some(36)).unwrap()]).unwrap();
    let drums = part(
        1,
        InstrumentAssignment::percussion_kit(kit),
        &[voice(
            1,
            [event(
                1,
                1,
                0,
                NoteValue::Quarter,
                &[Note::percussion(NoteId::new(1).unwrap(), drum)],
            )],
        )],
    );
    let percussion = project(timeline(1), &[drums], &[]);
    assert_eq!(
        compile(&percussion, 48_000).unwrap_err().reason,
        "previewPercussion"
    );

    let id = SourceId::new(1).unwrap();
    let source = Source::new(id, SampleRate::new(48_000).unwrap(), 480).unwrap();
    let range = SourceRange::new(SourceFrame::new(0), SourceFrame::new(480)).unwrap();
    let clip = Clip::new(ClipId::new(1).unwrap(), id, range, Anchor::Beat(q(0)));
    let track = Track::new(TrackId::new(1).unwrap(), [clip]).unwrap();
    let media = Media::new([source], [track]).unwrap();
    let project =
        Project::with_media(ProjectId::new(1).unwrap(), timeline(1), None, media).unwrap();
    assert_eq!(
        compile(&project, 48_000).unwrap_err().reason,
        "previewClips"
    );
}

#[test]
fn enforces_parts_bar_duration_and_voice_bounds() {
    let over_parts = (1..=33)
        .map(|n| {
            part(
                n,
                InstrumentAssignment::piano(),
                &[voice(
                    1,
                    [event(n, 1, 0, NoteValue::Quarter, &[pitched(n, Step::E)])],
                )],
            )
        })
        .collect::<Vec<_>>();
    let project_with_many_parts = project(timeline(1), &over_parts, &[]);
    assert!(
        compile(&project_with_many_parts, 48_000)
            .unwrap_err()
            .message
            .contains("32 sounding parts")
    );
    let project_with_many_bars = project(timeline(4_097), &[], &[]);
    assert!(
        compile(&project_with_many_bars, 48_000)
            .unwrap_err()
            .message
            .contains("4,096 performed bars")
    );
    let project_with_long_duration = project(timeline(301), &[], &[]);
    assert!(
        compile(&project_with_long_duration, 48_000)
            .unwrap_err()
            .message
            .contains("10 minutes")
    );

    let holds = |count| {
        (0..count)
            .map(|_| Hold {
                key: 64,
                velocity: 80,
                start: 0,
                end: 100,
            })
            .collect::<Vec<_>>()
    };
    let mut adjacent = holds(64);
    adjacent.push(Hold {
        key: 64,
        velocity: 80,
        start: 100,
        end: 200,
    });
    check_polyphony(&adjacent).unwrap();
    assert!(
        check_polyphony(&holds(65))
            .unwrap_err()
            .message
            .contains("64 simultaneous voices")
    );
}

#[test]
fn refuses_a_bar_or_note_that_rounds_to_zero_output_frames() {
    let fast = TempoMark::quarter(q(100_000_000).quarters()).unwrap();
    let map = TempoMap::new([
        TempoChange::new(q(0), fast),
        TempoChange::new(q(4), TempoMark::DEFAULT),
    ])
    .unwrap();
    let later_note = part(
        1,
        InstrumentAssignment::piano(),
        &[voice(
            1,
            [event(1, 2, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
        )],
    );
    let collapsed_bar = project(timeline(2).with_tempo(map), &[later_note], &[]);
    assert_eq!(
        compile(&collapsed_bar, 48_000).unwrap_err().reason,
        "previewTiming"
    );

    let fast = TempoMark::quarter(q(9_000_000).quarters()).unwrap();
    let early_note = part(
        1,
        InstrumentAssignment::piano(),
        &[voice(
            1,
            [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
        )],
    );
    let collapsed_note = project(
        timeline(1).with_tempo(TempoMap::constant(fast)),
        &[early_note],
        &[],
    );
    assert_eq!(
        compile(&collapsed_note, 48_000).unwrap_err().reason,
        "previewTiming"
    );
}
