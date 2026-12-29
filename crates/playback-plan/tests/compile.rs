use librecompose_playback_plan::{
    Bound, Diagnostic, Error, MAX_INPUT_ENTRIES, PartRoute, Route, ScorePlan, Slot, Sustain,
};
use librecompose_project_core::{
    Alteration, BarlineEnd, BarlineStart, Dynamic, DynamicMark, Event, EventId, GraceEvent,
    GraceEventId, GraceKind, InstrumentAssignment, LocalOffset, Measure, MeasureId,
    MeasurePosition, Note, NoteId, NoteValue, Part, PartId, PercussionKit, PercussionSound,
    PercussionSoundId, PerformancePosition, Project, ProjectId, Rational, RepeatCount,
    RepeatMarker, SampleRate, Score, SessionId, SourceId, SpelledPitch, Staff, StaffId, Step,
    TempoMap, TempoMark, Tie, TimeSignature, Timeline, Voice, VoiceNumber, WrittenTempo,
    WrittenValue,
};

mod articulation;
mod let_ring;
mod palm_mute;

fn id(n: u128) -> NoteId {
    NoteId::new(n).unwrap()
}

fn bar(n: u128) -> MeasureId {
    MeasureId::new(n).unwrap()
}

fn q(n: i64, d: u64) -> PerformancePosition {
    PerformancePosition::new(Rational::new(n, d).unwrap())
}

fn at(bar: MeasureId, n: i64) -> MeasurePosition {
    MeasurePosition::new(bar, LocalOffset::new(q(n, 1).quarters()).unwrap())
}

fn bars(n: u128) -> Timeline {
    let meter = TimeSignature::new(4, 4).unwrap();
    Timeline::new((1..=n).map(|n| Measure::with_time_signature(bar(n), meter))).unwrap()
}

fn note(n: u128) -> Note {
    Note::pitched(
        id(n),
        SpelledPitch::new(Step::C, Alteration::Natural, 4).unwrap(),
    )
}

fn value(base: NoteValue) -> WrittenValue {
    WrittenValue::new(base, 0).unwrap()
}

fn event(n: u128, measure: u128, start: i64, length: NoteValue, note: Note) -> Event {
    Event::new(
        EventId::new(n).unwrap(),
        at(bar(measure), start),
        value(length),
        note,
    )
    .unwrap()
}

fn part(n: u128, instrument: InstrumentAssignment, staves: &[Staff]) -> Part {
    Part::new(PartId::new(n).unwrap(), instrument, staves.iter().cloned()).unwrap()
}

fn staff(n: u128, events: impl IntoIterator<Item = Event>) -> Staff {
    Staff::new(
        StaffId::new(n).unwrap(),
        [Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap()],
    )
    .unwrap()
}

fn project(timeline: Timeline, parts: &[Part], ties: &[Tie]) -> Project {
    let score = Score::new(parts.iter().cloned())
        .unwrap()
        .with_ties(ties.iter().copied())
        .unwrap();
    Project::new(ProjectId::new(1).unwrap(), timeline, Some(score)).unwrap()
}

fn route(n: u128, slot: Slot, channel: u8) -> PartRoute {
    PartRoute {
        part: PartId::new(n).unwrap(),
        route: Route { slot, channel },
    }
}

fn compile(project: &Project, rate: u32, parts: &[PartRoute]) -> Result<ScorePlan, Error> {
    ScorePlan::compile(
        project,
        SessionId::new(1).unwrap(),
        SampleRate::new(rate).unwrap(),
        parts,
        &[],
        &[],
    )
}

#[test]
fn written_markings_and_grace_do_not_change_linear_timing() {
    use NoteValue::Quarter;
    let staff_id = StaffId::new(1).unwrap();
    let voice_number = VoiceNumber::new(1).unwrap();
    let grace = GraceEvent::new(
        GraceEventId::new(1).unwrap(),
        at(bar(1), 0),
        0,
        GraceKind::Acciaccatura,
        value(NoteValue::Eighth),
        note(4),
    )
    .unwrap();
    let voice = Voice::new(
        voice_number,
        [
            event(1, 1, 0, Quarter, note(1)),
            event(2, 1, 1, Quarter, note(2)),
            event(3, 1, 2, Quarter, note(3)),
        ],
    )
    .unwrap()
    .with_grace_events([grace])
    .unwrap();
    let staff = Staff::new(staff_id, [voice])
        .unwrap()
        .with_dynamics([
            DynamicMark::voice(at(bar(1), 0), voice_number, Dynamic::F),
            DynamicMark::staff(at(bar(1), 1), Dynamic::Mp),
            DynamicMark::staff(at(bar(1), 2), Dynamic::Ppp),
            DynamicMark::voice(at(bar(1), 2), voice_number, Dynamic::Fff),
        ])
        .unwrap();
    let timeline = bars(2)
        .with_written_tempos([WrittenTempo::new(
            at(bar(1), 0),
            TempoMark::quarter(q(333, 1).quarters()).unwrap(),
        )])
        .unwrap()
        .with_repeat_markers([
            RepeatMarker::new(bar(1), BarlineStart::RepeatStart, BarlineEnd::Normal, None),
            RepeatMarker::new(
                bar(2),
                BarlineStart::Normal,
                BarlineEnd::RepeatEnd {
                    times: RepeatCount::TWICE,
                },
                None,
            ),
        ])
        .unwrap();
    let project = project(
        timeline,
        &[part(1, InstrumentAssignment::piano(), &[staff])],
        &[],
    );
    let plan = compile(&project, 48_000, &[route(1, Slot::First, 0)]).unwrap();
    let actual = plan
        .notes()
        .iter()
        .map(|note| (note.first_frame.get(), note.end_frame.get(), note.velocity))
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        [(0, 24_000, 96), (24_000, 48_000, 64), (48_000, 72_000, 127)]
    );
    for (note, expected) in plan
        .notes()
        .iter()
        .zip([Dynamic::F, Dynamic::Mp, Dynamic::Fff])
    {
        let description = project.describe_note(note.segments[0].id.note).unwrap();
        assert_eq!(
            project.dynamic_at(note.voice, description.position),
            Some(expected)
        );
    }
    assert_eq!(plan.end(), q(8, 1));
    assert_eq!(plan.end_frame().get(), 192_000);
    assert_eq!(
        plan.diagnostics(),
        [
            Diagnostic::WrittenTemposIgnored(1),
            Diagnostic::RepeatMarksIgnored(2),
            Diagnostic::GraceRealizationUnsupported(1),
        ]
    );
}

#[test]
fn percussion_and_transposed_clarinet_use_the_project_attack() {
    let drum = PercussionSoundId::new(1).unwrap();
    let kick = Note::percussion(id(1), drum);
    let b_flat = SpelledPitch::new(Step::B, Alteration::Flat, 3).unwrap();
    let clarinet = part(
        2,
        InstrumentAssignment::b_flat_clarinet(),
        &[staff(
            2,
            [event(
                2,
                1,
                0,
                NoteValue::Quarter,
                Note::pitched(id(2), b_flat),
            )],
        )],
    );
    let build = |midi| {
        let kit = PercussionKit::new([PercussionSound::new(drum, "Kick", midi).unwrap()]).unwrap();
        let percussion = part(
            1,
            InstrumentAssignment::percussion_kit(kit),
            &[staff(1, [event(1, 1, 0, NoteValue::Quarter, kick.clone())])],
        );
        project(bars(1), &[percussion, clarinet.clone()], &[])
    };
    let routes = [route(1, Slot::First, 9), route(2, Slot::Second, 0)];
    let mapped = build(Some(36));
    let plan = compile(&mapped, 48_000, &routes).unwrap();
    assert_eq!(
        mapped.describe_note(id(2)).unwrap().written(),
        Some(SpelledPitch::new(Step::C, Alteration::Natural, 4).unwrap())
    );
    assert_eq!(
        plan.instruments()[1].assignment,
        InstrumentAssignment::b_flat_clarinet()
    );
    assert_eq!(
        plan.notes()
            .iter()
            .map(|note| (note.key, note.percussion, note.velocity))
            .collect::<Vec<_>>(),
        [(36, Some(drum), 80), (58, None, 80)]
    );
    assert!(matches!(compile(&build(None), 48_000, &routes),
        Err(Error::UnmappedPercussion(performed)) if performed.note == id(1)));
}

#[test]
fn strict_overlap_is_transitive_and_adjacent_or_separate_routes_keep_attacks() {
    use NoteValue::{Half, Quarter};
    let meter = TimeSignature::new(6, 4).unwrap();
    let timeline = Timeline::new([Measure::with_time_signature(bar(1), meter)]).unwrap();
    let leads = [
        staff(
            1,
            [
                event(1, 1, 0, Half, note(1)),
                event(2, 1, 5, Quarter, note(2)),
            ],
        )
        .with_dynamics([DynamicMark::staff(at(bar(1), 0), Dynamic::P)])
        .unwrap(),
        staff(
            2,
            [
                event(3, 1, 0, Half, note(3)),
                event(4, 1, 4, Quarter, note(4)),
            ],
        ),
        staff(3, [event(5, 1, 1, Half, note(5))]),
        staff(5, [event(7, 1, 2, Half, note(7))]),
    ];
    let other = part(
        2,
        InstrumentAssignment::piano(),
        &[staff(4, [event(6, 1, 0, Quarter, note(6))])],
    );
    let project = project(
        timeline,
        &[part(1, InstrumentAssignment::piano(), &leads), other],
        &[],
    );
    let plan = compile(
        &project,
        48_000,
        &[route(1, Slot::First, 0), route(2, Slot::First, 1)],
    )
    .unwrap();
    assert_eq!(plan.notes().len(), 7);
    let details = |holds: &[librecompose_playback_plan::Hold]| {
        holds
            .iter()
            .map(|hold| {
                let ids = hold
                    .contributors
                    .iter()
                    .map(|&index| plan.notes()[index].segments[0].id.note)
                    .collect::<Vec<_>>();
                (hold.start, hold.end, hold.route.channel, hold.velocity, ids)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(plan.holds_with_independent_attacks(|_| false), plan.holds());
    let independent = plan
        .holds_with_independent_attacks(|index| plan.notes()[index].segments[0].id.note == id(5));
    assert_eq!(
        details(&independent),
        [
            (q(0, 1), q(2, 1), 0, 48, vec![id(1), id(3)]),
            (q(0, 1), q(1, 1), 1, 80, vec![id(6)]),
            (q(1, 1), q(3, 1), 0, 80, vec![id(5)]),
            (q(2, 1), q(4, 1), 0, 80, vec![id(7)]),
            (q(4, 1), q(5, 1), 0, 80, vec![id(4)]),
            (q(5, 1), q(6, 1), 0, 48, vec![id(2)]),
        ]
    );
    // [0,2) and [2,4) overlap [1,3), but share only an endpoint with each other.
    assert_eq!(
        details(plan.holds()),
        [
            (q(0, 1), q(4, 1), 0, 48, vec![id(1), id(3), id(5), id(7)]),
            (q(0, 1), q(1, 1), 1, 80, vec![id(6)]),
            (q(4, 1), q(5, 1), 0, 80, vec![id(4)]),
            (q(5, 1), q(6, 1), 0, 48, vec![id(2)]),
        ]
    );
    assert_eq!(
        plan.diagnostics()
            .iter()
            .filter_map(|entry| {
                if let Diagnostic::SuppressedAttack { attack, held_by } = entry {
                    Some((attack.note, held_by.note))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>(),
        [(id(3), id(1)), (id(5), id(1)), (id(7), id(1))]
    );
}

#[test]
fn tied_occurrences_are_counted_before_materializing_attacks_or_continuations() {
    let chord = |id, offset, first| {
        Event::chord(
            EventId::new(id).unwrap(),
            at(bar(1), offset),
            value(NoteValue::Half),
            (first..first + 128).map(note),
        )
        .unwrap()
    };
    let piano = part(
        1,
        InstrumentAssignment::piano(),
        &[staff(1, [chord(1, 0, 1), chord(2, 2, 129)])],
    );
    let ties = (1..=128)
        .map(|n| Tie::new(id(n), id(n + 128)))
        .collect::<Vec<_>>();
    let timeline = bars(1).with_form(std::iter::repeat_n(bar(1), 300)).unwrap();
    let project = project(timeline, &[piano], &ties);
    let attacks = usize::try_from(project.playback_entries().unwrap()).unwrap();
    assert_eq!(attacks, 38_400);
    assert!(attacks < MAX_INPUT_ENTRIES && attacks * 2 > MAX_INPUT_ENTRIES);
    assert_eq!(
        compile(&project, 48_000, &[route(1, Slot::First, 0)]),
        Err(Error::Bound(Bound::NoteOccurrencesAndClips))
    );
}

#[test]
fn invalid_routes_zero_frame_notes_and_ambiguous_sustain_refuse_preparation() {
    let project = project(
        bars(1).with_tempo(TempoMap::constant(
            TempoMark::quarter(q(120, 1).quarters()).unwrap(),
        )),
        &[part(
            1,
            InstrumentAssignment::piano(),
            &[staff(1, [event(1, 1, 0, NoteValue::Eighth, note(1))])],
        )],
        &[],
    );
    let binding = route(1, Slot::First, 0);
    assert_eq!(
        compile(&project, 48_000, &[]),
        Err(Error::MissingPart(binding.part))
    );
    assert_eq!(
        compile(&project, 48_000, &[binding, binding]),
        Err(Error::DuplicatePart(binding.part))
    );
    let invalid = route(1, Slot::First, 16);
    assert_eq!(
        compile(&project, 48_000, &[invalid]),
        Err(Error::InvalidPartRoute(invalid))
    );
    let extra = route(2, Slot::Second, 0);
    assert_eq!(
        compile(&project, 48_000, &[binding, extra]),
        Err(Error::UnusedPart(extra.part))
    );
    assert!(
        matches!(compile(&project, 1, &[binding]), Err(Error::NoteRange(id)) if id.note == NoteId::new(1).unwrap())
    );

    let sustain = |at, on| Sustain {
        at,
        on,
        route: binding.route,
    };
    let compile_sustain = |changes: &[Sustain]| {
        ScorePlan::compile(
            &project,
            SessionId::new(1).unwrap(),
            SampleRate::new(48_000).unwrap(),
            &[binding],
            &[],
            changes,
        )
    };
    let on = sustain(q(0, 1), true);
    for off in [sustain(q(0, 1), false), sustain(q(1, 100_000), false)] {
        assert_eq!(compile_sustain(&[on, off]), Err(Error::SustainOrder(off)));
    }
    let at_end = sustain(q(4, 1), false);
    assert_eq!(compile_sustain(&[at_end]), Err(Error::SustainRange(at_end)));
    let off_route = Sustain {
        route: extra.route,
        ..on
    };
    assert_eq!(
        compile_sustain(&[off_route]),
        Err(Error::InvalidSustainRoute(extra.route))
    );

    let unused = SourceId::new(1).unwrap();
    assert_eq!(
        ScorePlan::compile(
            &project,
            SessionId::new(1).unwrap(),
            SampleRate::new(48_000).unwrap(),
            &[binding],
            &[librecompose_playback_plan::SourceRoute {
                source: unused,
                slot: Slot::First
            }],
            &[]
        ),
        Err(Error::UnusedSource(unused))
    );
}

#[test]
fn clip_preflight_bounds_the_core_source_lookup_work() {
    use librecompose_playback_plan::{MAX_MEDIA_LOOKUPS, SourceRoute};
    use librecompose_project_core::{
        Anchor, Clip, ClipId, Media, Source, SourceFrame, SourceRange, Track, TrackId,
    };
    let rate = SampleRate::new(48_000).unwrap();
    let source = SourceId::new(2049).unwrap();
    let range = SourceRange::new(SourceFrame::new(0), SourceFrame::new(64)).unwrap();
    let clips = (1..=2048).map(|id| {
        Clip::new(
            ClipId::new(id).unwrap(),
            source,
            range,
            Anchor::Beat(q(0, 1)),
        )
    });
    let track = Track::new(TrackId::new(1).unwrap(), clips).unwrap();
    let media = Media::new(
        (1..=2049).map(|raw| Source::new(SourceId::new(raw).unwrap(), rate, 64).unwrap()),
        [track],
    )
    .unwrap();
    let project = Project::with_media(ProjectId::new(1).unwrap(), bars(1), None, media).unwrap();
    let count = project.media().tracks()[0].clips().len();
    assert!(count < MAX_INPUT_ENTRIES);
    assert!(count * project.media().sources().len() > MAX_MEDIA_LOOKUPS);
    assert_eq!(
        ScorePlan::compile(
            &project,
            SessionId::new(1).unwrap(),
            rate,
            &[],
            &[SourceRoute {
                source,
                slot: Slot::First
            }],
            &[]
        ),
        Err(Error::Bound(Bound::MediaLookups))
    );
}
