use librecompose_project_core::{
    Action, Alteration, Anchor, BarlineEnd, BarlineStart, Capo, Clip, ClipId, Command,
    CommandService, Event, EventId, Fingering, Fret, FrettedTransition, GraceEvent, GraceEventId,
    GraceKind, InstrumentAssignment, KeySignature, LocalOffset, Measure, MeasureId,
    MeasurePosition, Media, Note, NoteId, NoteValue, OperationId, OrdinaryLength, Part, PartId,
    PercussionKit, PercussionSound, PercussionSoundId, PerformancePosition, Playability, ProjectId,
    Rational, RepeatMarker, Request, Score, Source, SourceFrame, SourceId, SourceRange,
    SpelledPitch, Staff, StaffId, Step, StringNumber, TempoChange, TempoMap, TempoMark, Tie,
    TimeSignature, Timeline, Track, TrackId, TransitionKind, TupletRatio, Voice, VoiceNumber,
    WrittenTempo, WrittenValue,
};

use super::holds::origin;
use super::*;
use crate::Host;
use crate::names::Names;
use crate::protocol::{Page, PageRequest, ScoreChoice};
use serde_json::{Value, json};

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
    fraction_at(bar_number, quarter, 1)
}

fn fraction_at(bar_number: u128, numerator: i64, denominator: u64) -> MeasurePosition {
    let offset = LocalOffset::new(Rational::new(numerator, denominator).unwrap()).unwrap();
    MeasurePosition::new(bar(bar_number), offset)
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

fn fretted(id: u128, step: Step, string: u8, fret: u8) -> Note {
    Note::fretted(
        NoteId::new(id).unwrap(),
        SpelledPitch::new(step, Alteration::Natural, 4).unwrap(),
        Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret)),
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
    let mut names = Names::new("s1".into());
    prepare(
        project,
        SessionId::new(1).unwrap(),
        &mut names.parts,
        PreviewCall {
            session: names.session,
            revision: project.revision().get().to_string(),
            rate,
            practice: None,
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

fn open(project: Project, count: usize) -> (Host, Page) {
    let mut host = Host::default();
    let page = host
        .open_project(
            project,
            &PageRequest {
                first: 1,
                count,
                step: value(NoteValue::Quarter).into(),
                staff: None,
                voice: 1,
                caret: None,
            },
        )
        .unwrap();
    (host, page)
}

fn wire_preview(host: &mut Host, page: &Page, rate: u32) -> String {
    host.answer(&json!({
        "call": "preview", "session": page.score.session, "revision": page.score.revision, "rate": rate
    }).to_string())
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
                    "holds": [{"part":"s1p1", "key":key, "velocity":80, "start":0, "end":release}],
                    "bars": [{"number":1,"start":0,"end":end}],
                    "context": [{"meter":{"beats":4,"unit":4},"cuts":[[0,"120"]]}],
                    "cursor": [[["0",0,0.0],["1",release,0.25],["2",2*release,0.5],
                        ["3",3*release,0.75],["4",end,1.0]]]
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
fn preview_serializes_a_dead_unison_beside_the_ringing_tone_and_preserves_accents() {
    use librecompose_project_core::{FrettedArticulation, FrettedNote, NoteContent};

    let pitch = SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap();
    let tone = |id, string, fret, articulation| {
        let fingering = Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret));
        Note::new(
            NoteId::new(id).unwrap(),
            NoteContent::Fretted(
                FrettedNote::new(pitch, fingering).with_articulation(articulation),
            ),
        )
    };
    let guitar = |mark| {
        part(
            1,
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            &[voice(
                1,
                [
                    event(
                        1,
                        1,
                        0,
                        NoteValue::Quarter,
                        &[tone(1, 1, 0, None), tone(2, 2, 5, mark)],
                    ),
                    event(
                        2,
                        1,
                        1,
                        NoteValue::Quarter,
                        &[tone(3, 1, 0, Some(FrettedArticulation::Accent))],
                    ),
                    event(
                        3,
                        1,
                        2,
                        NoteValue::Quarter,
                        &[tone(4, 1, 0, Some(FrettedArticulation::HeavyAccent))],
                    ),
                ],
            )],
        )
    };

    for (rate, beat, stroke) in [(44_100, 22_050, 2_646), (48_000, 24_000, 2_880)] {
        for mark in [None, Some(FrettedArticulation::Dead)] {
            let (mut host, page) = open(project(timeline(1), &[guitar(mark)], &[]), 1);
            let response: Value =
                serde_json::from_str(&wire_preview(&mut host, &page, rate)).unwrap();
            let reply = &response["ok"];
            let part = &page.score.parts[0].part;
            let mut expected =
                vec![json!({"part":part,"key":64,"velocity":80,"start":0,"end":beat})];
            if mark.is_some() {
                expected.push(
                    json!({"part":part,"key":64,"velocity":80,"start":0,"end":stroke,"dead":true}),
                );
            }
            expected.extend([
                json!({"part":part,"key":64,"velocity":96,"start":beat,"end":2 * beat}),
                json!({"part":part,"key":64,"velocity":112,"start":2 * beat,"end":3 * beat}),
            ]);
            assert_eq!(reply["holds"], json!(expected));
            assert_eq!(reply["cursor"][0][1], json!(["1", beat, 0.25]));
        }
    }
}

fn slow_stroke(pitched_count: usize, onset_divisor: u32, beat: u32) -> Project {
    use librecompose_project_core::{FrettedArticulation, FrettedNote, NoteContent};

    let pitch = SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap();
    let open_e = Fingering::new(StringNumber::new(1).unwrap(), Fret::OPEN);
    let dead = Note::new(
        NoteId::new(1).unwrap(),
        NoteContent::Fretted(
            FrettedNote::new(pitch, open_e).with_articulation(Some(FrettedArticulation::Dead)),
        ),
    );
    let guitar = part(
        1,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        &[voice(
            1,
            [event(1, 1, beat.into(), NoteValue::Quarter, &[dead])],
        )],
    );
    let pitches = (1..=7).flat_map(|octave| {
        use Alteration::{Natural, Sharp};
        use Step::{A, B, C, D, E, F, G};

        [
            (C, Natural),
            (C, Sharp),
            (D, Natural),
            (D, Sharp),
            (E, Natural),
            (F, Natural),
            (F, Sharp),
            (G, Natural),
            (A, Natural),
            (B, Natural),
        ]
        .map(move |(step, alteration)| SpelledPitch::new(step, alteration, octave).unwrap())
    });
    let chord = Event::chord(
        EventId::new(2).unwrap(),
        fraction_at(1, i64::from(beat * onset_divisor + 1), onset_divisor.into()),
        value(NoteValue::Quarter),
        pitches
            .take(pitched_count)
            .enumerate()
            .map(|(index, pitch)| Note::pitched(NoteId::new(index as u128 + 2).unwrap(), pitch)),
    )
    .unwrap();
    let piano = part(2, InstrumentAssignment::piano(), &[voice(1, [chord])]);
    let tempo = TempoMap::constant(TempoMark::quarter(q(60).quarters()).unwrap());
    project(timeline(1).with_tempo(tempo), &[guitar, piano], &[])
}

#[test]
fn preview_serializes_the_actual_slow_dead_release_and_keeps_pitched_timing() {
    for (rate, stroke_end, before, after) in
        [(44_100, 2_646, 1_838, 3_675), (48_000, 2_880, 2_000, 4_000)]
    {
        for (onset_divisor, onset) in [(24, before), (12, after)] {
            let score = slow_stroke(1, onset_divisor, 1);
            let preview = compile(&score, rate).unwrap();
            let wire = serde_json::to_value(preview).unwrap();
            assert_eq!(wire["endFrame"], 4 * rate);
            assert_eq!(wire["bars"], json!([{"number":1,"start":0,"end":4 * rate}]));
            assert_eq!(
                wire["holds"],
                json!([
                    {"part":"s1p1","key":64,"velocity":80,"start":rate,"end":rate + stroke_end,"dead":true},
                    {"part":"s1p2","key":24,"velocity":80,"start":rate + onset,"end":2 * rate + onset},
                ])
            );
        }
    }
}

#[test]
fn refuses_holds_with_missing_or_conflicting_origins() {
    let project = slow_stroke(1, 24, 1);
    let bindings = [1, 2].map(|id| PartRoute {
        part: PartId::new(id).unwrap(),
        route: Route {
            slot: Slot::First,
            channel: u8::try_from(id - 1).unwrap(),
        },
    });
    let plan = ScorePlan::compile(
        &project,
        SessionId::new(1).unwrap(),
        SampleRate::new(48_000).unwrap(),
        &bindings,
        &[],
        &[],
    )
    .unwrap();
    let parts = HashMap::from([
        (bindings[0].route, (bindings[0].part, "s1p1".to_owned())),
        (bindings[1].route, (bindings[1].part, "s1p2".to_owned())),
    ]);
    let [first, second] = plan.holds() else {
        panic!("expected two holds");
    };
    assert_eq!(origin(first, plan.notes(), &parts).unwrap(), "s1p1");
    assert_eq!(origin(second, plan.notes(), &parts).unwrap(), "s1p2");

    let mut hold = first.clone();
    hold.route.channel = 2;
    assert_eq!(
        origin(&hold, plan.notes(), &parts).unwrap_err().reason,
        "previewRoute"
    );
    for contributors in [
        vec![],
        vec![usize::MAX],
        vec![first.contributors[0], second.contributors[0]],
    ] {
        let mut hold = first.clone();
        hold.contributors = contributors;
        assert_eq!(
            origin(&hold, plan.notes(), &parts).unwrap_err().reason,
            "previewRoute"
        );
    }
}

#[test]
fn preview_checks_voice_limit_against_the_audible_dead_interval() {
    for rate in [44_100, 48_000] {
        assert_eq!(
            compile(&slow_stroke(63, 24, 0), rate).unwrap().holds.len(),
            64
        );
        let overlap = compile(&slow_stroke(64, 24, 0), rate).unwrap_err();
        assert_eq!(overlap.reason, "previewLimit");
        assert!(overlap.message.contains("64 simultaneous voices"));
        assert_eq!(
            compile(&slow_stroke(64, 12, 0), rate).unwrap().holds.len(),
            65
        );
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
    let silent = part(
        2,
        InstrumentAssignment::piano(),
        &[voice(
            1,
            [
                event(3, 1, 0, NoteValue::Quarter, &[pitched(3, Step::E)]),
                Event::rest(EventId::new(4).unwrap(), at(2, 0), value(NoteValue::Whole)).unwrap(),
            ],
        )],
    );
    let (mut host, page) = open(project(timeline, &[piano, silent], &[]), 3);
    for (rate, first_q2, repeated_q2) in [(48_000, 72_000, 312_000), (44_100, 66_150, 286_650)] {
        let response: Value = serde_json::from_str(&wire_preview(&mut host, &page, rate)).unwrap();
        let reply = &response["ok"];
        let beat = rate / 2;
        let part = &page.score.parts[0].part;
        assert_eq!(
            reply["holds"],
            json!([
                {"part":part,"key":64,"velocity":80,"start":0,"end":first_q2},
                {"part":part,"key":64,"velocity":80,"start":11*beat,"end":repeated_q2},
            ])
        );
        assert_eq!(
            reply["bars"],
            json!([
                {"number":2,"start":0,"end":7*beat},
                {"number":3,"start":7*beat,"end":11*beat},
                {"number":2,"start":11*beat,"end":15*beat},
            ])
        );
        assert_eq!(
            reply["cursor"],
            json!([
                [
                    ["0", 0, 0.0],
                    ["1", beat, 0.25],
                    ["2", first_q2, 0.5],
                    ["3", 5 * beat, 0.75],
                    ["4", 7 * beat, 1.0]
                ],
                [
                    ["0", 7 * beat, 0.0],
                    ["1", 8 * beat, 0.25],
                    ["2", 9 * beat, 0.5],
                    ["3", 10 * beat, 0.75],
                    ["4", 11 * beat, 1.0]
                ],
                [
                    ["0", 11 * beat, 0.0],
                    ["2", repeated_q2, 0.5],
                    ["3", 14 * beat, 0.75],
                    ["4", 15 * beat, 1.0]
                ],
            ])
        );
    }
}

#[test]
fn preview_context_uses_performed_occurrences_and_exact_tempo_cuts() {
    let tempo = |bpm| TempoMark::quarter(q(bpm).quarters()).unwrap();
    let map = TempoMap::new([
        TempoChange::new(q(0), tempo(120)),
        TempoChange::new(q(2), tempo(60)),
        TempoChange::new(q(4), tempo(90)),
    ])
    .unwrap();
    let timeline = Timeline::new([
        Measure::with_time_signature(bar(1), TimeSignature::new(4, 4).unwrap()),
        Measure::with_time_signature(bar(2), TimeSignature::new(3, 4).unwrap()),
    ])
    .unwrap()
    .with_form([bar(1), bar(2), bar(1)])
    .unwrap()
    .with_tempo(map);
    let piano = part(
        1,
        InstrumentAssignment::piano(),
        &[voice(
            1,
            [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
        )],
    );
    let (mut host, page) = open(project(timeline, &[piano], &[]), 2);
    for rate in [44_100, 48_000] {
        let response: Value = serde_json::from_str(&wire_preview(&mut host, &page, rate)).unwrap();
        let reply = &response["ok"];
        // Two half-second quarters, two one-second quarters, then seven 2/3-second quarters.
        let end = 23 * rate / 3;
        assert_eq!(reply["endFrame"], end);
        assert_eq!(
            reply["bars"],
            json!([
                {"number":1,"start":0,"end":3*rate},
                {"number":2,"start":3*rate,"end":5*rate},
                {"number":1,"start":5*rate,"end":end},
            ])
        );
        assert_eq!(
            reply["context"],
            json!([
                {"meter":{"beats":4,"unit":4},"cuts":[[0,"120"],[rate,"60"]]},
                {"meter":{"beats":3,"unit":4},"cuts":[[3*rate,"90"]]},
                {"meter":{"beats":4,"unit":4},"cuts":[[5*rate,"90"]]},
            ])
        );
        let part = &page.score.parts[0].part;
        assert_eq!(
            reply["holds"],
            json!([
                {"part":part,"key":64,"velocity":80,"start":0,"end":rate/2},
                {"part":part,"key":64,"velocity":80,"start":5*rate,"end":17*rate/3},
            ])
        );
        assert_eq!(reply["cursor"].as_array().unwrap().len(), 3);
    }
}

#[test]
fn preview_context_preserves_unmetered_and_fractional_quarter_rate() {
    let mark = TempoMark::new(value(NoteValue::Eighth), q(241).quarters()).unwrap();
    let timeline = Timeline::new([Measure::new(
        bar(1),
        OrdinaryLength::new(q(1).quarters()).unwrap(),
    )])
    .unwrap()
    .with_tempo(TempoMap::constant(mark));
    let piano = part(
        1,
        InstrumentAssignment::piano(),
        &[voice(
            1,
            [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
        )],
    );
    let (mut host, page) = open(project(timeline, &[piano], &[]), 1);
    for rate in [44_100, 48_000] {
        let response: Value = serde_json::from_str(&wire_preview(&mut host, &page, rate)).unwrap();
        let reply = &response["ok"];
        // 241 eighths per minute gives 120/241 seconds per quarter. Round once.
        assert_eq!(reply["endFrame"], (120 * rate + 120) / 241);
        assert_eq!(
            reply["context"],
            json!([{"meter":null,"cuts":[[0,"241/2"]]}])
        );
    }
}

#[test]
fn preview_context_at_the_performed_bar_and_tempo_change_limits() {
    let mark = |bpm| TempoMark::quarter(q(bpm).quarters()).unwrap();
    let changes = std::iter::once(TempoChange::new(q(0), mark(1_200))).chain((0..4095).map(|i| {
        let at = PerformancePosition::new(Rational::new(2 * i + 1, 2).unwrap());
        TempoChange::new(at, mark(if i % 2 == 0 { 600 } else { 1_200 }))
    }));
    let timeline = Timeline::new([Measure::with_time_signature(
        bar(1),
        TimeSignature::new(1, 4).unwrap(),
    )])
    .unwrap()
    .with_form(std::iter::repeat_n(bar(1), 4096))
    .unwrap()
    .with_tempo(TempoMap::new(changes).unwrap());
    let piano = part(
        1,
        InstrumentAssignment::piano(),
        &[voice(
            1,
            [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
        )],
    );
    let (mut host, page) = open(project(timeline, &[piano], &[]), 1);
    for rate in [44_100, 48_000] {
        let response: Value = serde_json::from_str(&wire_preview(&mut host, &page, rate)).unwrap();
        let reply = &response["ok"];
        let map = reply["context"].as_array().unwrap();
        assert_eq!(map.len(), 4096);
        for (index, occurrence) in map.iter().enumerate() {
            let i = u32::try_from(index).unwrap();
            // Alternating half-quarter segments combine to 3/40 seconds per full bar.
            let first = (3 * rate * i + 20) / 40;
            assert_eq!(reply["bars"][index]["start"], first);
            assert_eq!(occurrence["meter"], json!({"beats":1,"unit":4}));
            if i == 4095 {
                assert_eq!(occurrence["cuts"], json!([[first, "600"]]));
            } else {
                let even = i % 2 == 0;
                let second = (rate * (3 * i + if even { 1 } else { 2 }) + 20) / 40;
                let (before, after) = if even {
                    ("1200", "600")
                } else {
                    ("600", "1200")
                };
                assert_eq!(
                    occurrence["cuts"],
                    json!([[first, before], [second, after]])
                );
            }
        }
        assert_eq!(reply["holds"].as_array().unwrap().len(), 4096);
    }
}

#[test]
fn preview_cursor_includes_pickup_cells_from_ties_rests_and_short_spaces() {
    let meter = TimeSignature::new(4, 4).unwrap();
    let length = OrdinaryLength::new(Rational::new(3, 2).unwrap()).unwrap();
    let cut = PerformancePosition::new(Rational::new(1, 4).unwrap());
    let slow = TempoMark::quarter(q(60).quarters()).unwrap();
    let map = TempoMap::new([
        TempoChange::new(q(0), TempoMark::DEFAULT),
        TempoChange::new(cut, slow),
    ])
    .unwrap();
    let timeline = Timeline::new([
        Measure::pickup(bar(1), length, meter).unwrap(),
        Measure::with_time_signature(bar(2), meter),
    ])
    .unwrap()
    .with_tempo(map);
    let continuation = Event::new(
        EventId::new(2).unwrap(),
        fraction_at(1, 1, 2),
        WrittenValue::with_tuplet(NoteValue::Eighth, 0, TupletRatio::TRIPLET).unwrap(),
        pitched(2, Step::E),
    )
    .unwrap();
    let rest = Event::rest(
        EventId::new(3).unwrap(),
        fraction_at(1, 5, 6),
        value(NoteValue::ThirtySecond),
    )
    .unwrap();
    let notes = part(
        1,
        InstrumentAssignment::piano(),
        &[voice(
            1,
            [
                event(1, 1, 0, NoteValue::Eighth, &[pitched(1, Step::E)]),
                continuation,
                rest,
            ],
        )],
    );
    let dotted = WrittenValue::new(NoteValue::Eighth, 1).unwrap();
    let pickup_rest =
        WrittenValue::with_tuplet(NoteValue::Half, 0, TupletRatio::new(4, 3).unwrap()).unwrap();
    let silent = part(
        2,
        InstrumentAssignment::piano(),
        &[
            voice(
                1,
                [Event::rest(EventId::new(6).unwrap(), at(1, 0), pickup_rest).unwrap()],
            ),
            voice(
                2,
                [
                    Event::rest(EventId::new(4).unwrap(), at(1, 0), dotted).unwrap(),
                    Event::rest(EventId::new(5).unwrap(), fraction_at(1, 3, 4), dotted).unwrap(),
                ],
            ),
        ],
    );
    let tie = Tie::new(NoteId::new(1).unwrap(), NoteId::new(2).unwrap());
    let (mut host, page) = open(project(timeline, &[notes, silent], &[tie]), 2);
    let projection = serde_json::to_value(&page).unwrap();
    let parts = projection["score"]["parts"].as_array().unwrap();
    let cells = |part: usize, voice: usize| {
        parts[part]["staves"][0]["bars"][0]["voices"][voice]["cells"]
            .as_array()
            .unwrap()
    };
    assert_eq!(
        cells(0, 0)
            .iter()
            .map(|cell| cell["onset"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["0", "1/2", "5/6", "23/24", "95/96", "1"]
    );
    assert_eq!(cells(1, 1)[1]["onset"], "3/4");
    for (rate, frames) in [
        (
            48_000,
            [
                0, 6_000, 18_000, 30_000, 34_000, 40_000, 41_500, 42_000, 66_000,
            ],
        ),
        (
            44_100,
            [
                0, 5_513, 16_538, 27_563, 31_238, 36_750, 38_128, 38_588, 60_638,
            ],
        ),
    ] {
        let response: Value = serde_json::from_str(&wire_preview(&mut host, &page, rate)).unwrap();
        let reply = &response["ok"];
        let offsets = [
            "0", "1/4", "1/2", "3/4", "5/6", "23/24", "95/96", "1", "3/2",
        ];
        let fractions = [
            0.0,
            1.0 / 6.0,
            1.0 / 3.0,
            0.5,
            5.0 / 9.0,
            23.0 / 36.0,
            95.0 / 144.0,
            2.0 / 3.0,
            1.0,
        ];
        let anchors: Vec<_> = offsets
            .into_iter()
            .zip(frames)
            .zip(fractions)
            .map(|((offset, frame), fraction)| (offset, frame, fraction))
            .collect();
        assert_eq!(reply["cursor"][0], json!(anchors));
        let end_pickup = frames[8];
        let end = end_pickup + 4 * rate;
        assert_eq!(reply["endFrame"], end);
        assert_eq!(
            reply["holds"],
            json!([{"part":page.score.parts[0].part,"key":64,"velocity":80,"start":0,"end":frames[4]}])
        );
        assert_eq!(
            reply["bars"],
            json!([
                {"number":1,"start":0,"end":end_pickup}, {"number":2,"start":end_pickup,"end":end}
            ])
        );
        assert_eq!(
            reply["cursor"][1],
            json!([
                ["0", end_pickup, 0.0],
                ["1", end_pickup + rate, 0.25],
                ["2", end_pickup + 2 * rate, 0.5],
                ["3", end_pickup + 3 * rate, 0.75],
                ["4", end, 1.0]
            ])
        );
    }
}

#[test]
fn preview_omits_both_maps_when_an_interior_cut_rounds_to_the_bar_start() {
    let cut = PerformancePosition::new(Rational::new(1, 1_000_000).unwrap());
    let slow = TempoMark::quarter(q(60).quarters()).unwrap();
    let map = TempoMap::new([
        TempoChange::new(q(0), TempoMark::DEFAULT),
        TempoChange::new(cut, slow),
    ])
    .unwrap();
    let piano = part(
        1,
        InstrumentAssignment::piano(),
        &[voice(
            1,
            [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
        )],
    );
    let (mut host, page) = open(project(timeline(1).with_tempo(map), &[piano], &[]), 1);
    for rate in [48_000, 44_100] {
        let response: Value = serde_json::from_str(&wire_preview(&mut host, &page, rate)).unwrap();
        let reply = &response["ok"];
        assert_eq!(
            reply["holds"],
            json!([{"part":page.score.parts[0].part,"key":64,"velocity":80,"start":0,"end":rate}])
        );
        assert_eq!(reply["bars"], json!([{"number":1,"start":0,"end":4*rate}]));
        assert!(reply.get("cursor").is_none());
        assert!(reply.get("context").is_none());
    }
}

#[test]
fn preview_omits_both_maps_when_a_cut_rounds_to_the_exclusive_end() {
    let cut = PerformancePosition::new(Rational::new(3_999_999, 1_000_000).unwrap());
    let slow = TempoMark::quarter(q(60).quarters()).unwrap();
    let map = TempoMap::new([
        TempoChange::new(q(0), TempoMark::DEFAULT),
        TempoChange::new(cut, slow),
    ])
    .unwrap();
    let piano = part(
        1,
        InstrumentAssignment::piano(),
        &[voice(
            1,
            [event(1, 1, 0, NoteValue::Quarter, &[pitched(1, Step::E)])],
        )],
    );
    let (mut host, page) = open(project(timeline(2).with_tempo(map), &[piano], &[]), 2);
    for rate in [44_100, 48_000] {
        let response: Value = serde_json::from_str(&wire_preview(&mut host, &page, rate)).unwrap();
        let reply = &response["ok"];
        assert_eq!(
            reply["holds"],
            json!([{"part":page.score.parts[0].part,"key":64,"velocity":80,"start":0,"end":rate/2}])
        );
        assert_eq!(
            reply["bars"],
            json!([{"number":1,"start":0,"end":2*rate},{"number":2,"start":2*rate,"end":6*rate}])
        );
        assert!(reply.get("cursor").is_none());
        assert!(reply.get("context").is_none());
    }
}

#[test]
fn preview_cursor_follows_written_numbers_in_the_existing_256_bar_example() {
    let score = crate::scores::project(ScoreChoice::LongGuitar).unwrap();
    let (mut host, page) = open(score, 16);
    for rate in [48_000u32, 44_100] {
        let line = wire_preview(&mut host, &page, rate);
        let response: Value = serde_json::from_str(&line).unwrap();
        let reply = &response["ok"];
        let bars = reply["bars"].as_array().unwrap();
        let cursor = reply["cursor"].as_array().unwrap();
        assert_eq!((bars.len(), cursor.len()), (256, 256));
        for (index, (bar, anchors)) in bars.iter().zip(cursor).enumerate() {
            let start = u32::try_from(index).unwrap() * 2 * rate;
            let end = start + 2 * rate;
            assert_eq!(bar, &json!({"number":index+1,"start":start,"end":end}));
            assert_eq!(anchors[0], json!(["0", start, 0.0]));
            assert_eq!(
                anchors.as_array().unwrap().last().unwrap(),
                &json!(["4", end, 1.0])
            );
        }
        assert_eq!(cursor[0][1], json!(["1/2", rate / 4, 0.125]));
        assert_eq!(cursor[1][1], json!(["1", 2 * rate + rate / 2, 0.25]));
        let pairs = cursor
            .iter()
            .map(|anchors| anchors.as_array().unwrap().len())
            .sum::<usize>();
        assert_eq!(pairs, 1_536);
        eprintln!(
            "256-bar example at {rate} Hz: {pairs} anchors, {} cursor bytes, {} reply bytes",
            serde_json::to_string(cursor).unwrap().len(),
            line.len()
        );
    }
}

#[test]
fn preview_cursor_caps_expanded_anchors_even_when_only_one_note_is_written() {
    let piano = part(
        1,
        InstrumentAssignment::piano(),
        &[voice(
            1,
            (0..127).map(|i| {
                let position = fraction_at(1, i, 32);
                let id = EventId::new(u128::try_from(i + 1).unwrap()).unwrap();
                match i {
                    0 => Event::new(
                        id,
                        position,
                        value(NoteValue::HundredTwentyEighth),
                        pitched(1, Step::E),
                    )
                    .unwrap(),
                    126 => Event::rest(id, position, value(NoteValue::SixtyFourth)).unwrap(),
                    _ => Event::rest(id, position, value(NoteValue::HundredTwentyEighth)).unwrap(),
                }
            }),
        )],
    );
    for passes in [256, 257] {
        let repeated = timeline(1)
            .with_form(std::iter::repeat_n(bar(1), passes))
            .unwrap();
        let score = project(repeated, std::slice::from_ref(&piano), &[]);
        for rate in [48_000u32, 44_100] {
            let preview = compile(&score, rate).unwrap();
            assert_eq!(preview.holds.len(), passes);
            assert_eq!(preview.bars.len(), passes);
            let last = u32::try_from(passes - 1).unwrap() * 2 * rate;
            assert_eq!(
                preview.bars.last().unwrap(),
                &Bar {
                    number: 1,
                    start: last,
                    end: last + 2 * rate
                }
            );
            assert_eq!(intervals(&preview)[0], (64, 0, (rate + 32) / 64));
            let line = serde_json::to_string(&preview).unwrap();
            let reply: Value = serde_json::from_str(&line).unwrap();
            let contexts = reply["context"].as_array().unwrap();
            assert_eq!(contexts.len(), passes);
            for (index, entry) in contexts.iter().enumerate() {
                let start = u32::try_from(index).unwrap() * 2 * rate;
                assert_eq!(
                    entry,
                    &json!({"meter":{"beats":4,"unit":4},"cuts":[[start,"120"]]})
                );
            }
            if passes == 256 {
                let cursor = preview.cursor.unwrap();
                assert!(cursor.iter().all(|anchors| anchors.len() == 128));
                assert_eq!(
                    cursor[0][1],
                    ("1/32".to_string(), (rate + 32) / 64, 1.0 / 128.0)
                );
                assert_eq!(cursor[255][127], ("4".to_string(), 512 * rate, 1.0));
                eprintln!(
                    "repeated dense bar at {rate} Hz: 32768 anchors, {} cursor bytes, {} preview bytes",
                    serde_json::to_string(&cursor).unwrap().len(),
                    line.len()
                );
            } else {
                assert!(reply.get("cursor").is_none());
            }
        }
    }
}

#[test]
fn preview_cursor_caps_work_for_overlapping_silent_voice_spaces() {
    let guitar = InstrumentAssignment::standard_guitar(Capo::NONE).unwrap();
    let pitch = SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap();
    let fingering = Fingering::new(StringNumber::new(1).unwrap(), Fret::new(0));
    for tracks in [8, 192] {
        let parts = (1..=tracks)
            .map(|id| {
                let note = Note::fretted(NoteId::new(id).unwrap(), pitch, fingering);
                let events = (id <= 8).then(|| event(id, 1, 0, NoteValue::Quarter, &[note]));
                part(id, guitar.clone(), &[voice(1, events)])
            })
            .collect::<Vec<_>>();
        let score = project(timeline(256), &parts, &[]);
        for rate in [48_000, 44_100] {
            let preview = compile(&score, rate).unwrap();
            assert_eq!(intervals(&preview), vec![(64, 0, rate / 2); 8]);
            assert_eq!(preview.bars.len(), 256);
            let line = serde_json::to_string(&preview).unwrap();
            if tracks == 8 {
                let cursor = preview.cursor.unwrap();
                assert!(cursor.iter().all(|anchors| anchors.len() == 5));
                eprintln!(
                    "eight guitars at {rate} Hz: 1280 anchors, {} cursor bytes, {} preview bytes",
                    serde_json::to_string(&cursor).unwrap().len(),
                    line.len()
                );
            } else {
                assert!(
                    serde_json::from_str::<Value>(&line)
                        .unwrap()
                        .get("cursor")
                        .is_none()
                );
            }
        }
    }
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
fn the_repeat_diagnostic_exception_requires_exact_order_and_the_desktop_profile() {
    use librecompose_project_core::{RepeatCount, RepeatSection, RepeatSectionKind};

    let written = timeline(1);
    let marked = written
        .with_repeat_sections(&[RepeatSection {
            start: bar(1),
            kind: RepeatSectionKind::Counted {
                end: bar(1),
                times: RepeatCount::new(2).unwrap(),
            },
        }])
        .unwrap();
    let guitar = part(
        1,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        &[voice(
            1,
            [event(
                1,
                1,
                0,
                NoteValue::Quarter,
                &[fretted(1, Step::E, 1, 0)],
            )],
        )],
    );
    let audition = |timeline| {
        compile(
            &project(timeline, std::slice::from_ref(&guitar), &[]),
            48_000,
        )
    };

    let tempo_at = |later| {
        TempoMap::new([
            TempoChange::new(q(0), TempoMark::DEFAULT),
            TempoChange::new(q(4), TempoMark::quarter(q(later).quarters()).unwrap()),
        ])
        .unwrap()
    };
    let equal_rate = audition(marked.clone().with_tempo(tempo_at(120))).unwrap();
    assert_eq!(
        intervals(&equal_rate),
        [(64, 0, 24_000), (64, 96_000, 120_000)]
    );
    assert_eq!(equal_rate.end_frame, 192_000);
    let legacy = audition(written.with_form([bar(1), bar(1)]).unwrap()).unwrap();
    assert_eq!(intervals(&legacy), intervals(&equal_rate));

    let mismatch = marked.clone().with_form([bar(1)]).unwrap();
    assert_eq!(mismatch.repeat_markers(), marked.repeat_markers());
    for unsupported in [mismatch, marked.with_tempo(tempo_at(90))] {
        assert_eq!(audition(unsupported).unwrap_err().reason, "previewRepeats");
    }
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

fn guitar_tone(string: u8, fret: u8) -> librecompose_project_core::FrettedNote {
    let pitch = SpelledPitch::new(Step::E, Alteration::Natural, 4).unwrap();
    let fingering = Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret));
    // All stops used by these fixtures are E4 on standard tuning.
    librecompose_project_core::FrettedNote::new(pitch, fingering)
}

fn unison_parts(
    count: usize,
    mark: Option<librecompose_project_core::FrettedVibrato>,
) -> Vec<Part> {
    use librecompose_project_core::NoteContent;

    (0..count.div_ceil(5))
        .map(|index| {
            let number = index as u128 + 1;
            let stops = [0, 5, 9, 14, 19];
            let notes = stops[..(count - 5 * index).min(5)]
                .iter()
                .enumerate()
                .map(|(i, &fret)| {
                    let id = (5 * index + i) as u128 + 1;
                    Note::new(
                        NoteId::new(id).unwrap(),
                        NoteContent::Fretted(guitar_tone(i as u8 + 1, fret)),
                    )
                })
                .collect::<Vec<_>>();
            part(
                number,
                InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
                &[voice(
                    1,
                    [
                        event(number, 1, 0, NoteValue::Whole, &notes)
                            .with_tremolo_bar_vibrato(mark),
                    ],
                )],
            )
        })
        .collect()
}

#[test]
fn the_same_unisons_fit_plain_and_exceed_the_marked_voice_limit() {
    use librecompose_project_core::FrettedVibrato;

    let plain = project(timeline(1), &unison_parts(65, None), &[]);
    assert_eq!(compile(&plain, 48_000).unwrap().holds.len(), 13);

    let at_limit = project(
        timeline(1),
        &unison_parts(64, Some(FrettedVibrato::Slight)),
        &[],
    );
    let over_limit = project(
        timeline(1),
        &unison_parts(65, Some(FrettedVibrato::Slight)),
        &[],
    );
    assert!(
        compile(&over_limit, 48_000)
            .unwrap_err()
            .message
            .contains("64 simultaneous voices")
    );
    assert_eq!(compile(&at_limit, 48_000).unwrap().holds.len(), 64);
}

#[test]
fn linked_unisons_keep_both_endpoints_plain_grouping_and_the_voice_limit() {
    let first = fretted(99, Step::E, 1, 0);
    let second = fretted(90, Step::G, 1, 3);
    let third = fretted(81, Step::E, 1, 0);
    let edges = [
        FrettedTransition::new(first.id(), second.id(), TransitionKind::ShiftSlide),
        FrettedTransition::new(second.id(), third.id(), TransitionKind::PullOff),
    ];
    let guitar = part(
        1,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        &[
            voice(
                1,
                [
                    event(
                        1,
                        1,
                        0,
                        NoteValue::Quarter,
                        &[first, fretted(10, Step::E, 2, 5)],
                    ),
                    event(
                        2,
                        1,
                        1,
                        NoteValue::Quarter,
                        &[second, fretted(11, Step::G, 2, 8)],
                    ),
                    event(3, 1, 2, NoteValue::Quarter, &[third]),
                ],
            ),
            voice(
                2,
                [event(
                    4,
                    1,
                    0,
                    NoteValue::Whole,
                    &[fretted(12, Step::E, 3, 9), fretted(13, Step::G, 4, 17)],
                )],
            ),
        ],
    );
    let build = |parts, links: &[FrettedTransition]| {
        let score = Score::new(parts)
            .unwrap()
            .with_transitions(links.iter().copied())
            .unwrap();
        Project::new(ProjectId::new(1).unwrap(), timeline(1), Some(score)).unwrap()
    };
    let linked = build(vec![guitar.clone()], &edges);
    // Canonical endpoint order visits the second edge first.
    assert_eq!(linked.score().unwrap().transitions(), [edges[1], edges[0]]);
    let preview = compile(&linked, 48_000).unwrap();
    let mut heard = intervals(&preview);
    heard.sort_unstable();
    assert_eq!(
        heard,
        [
            (64, 0, 24_000),
            (64, 0, 96_000),
            (64, 48_000, 72_000),
            (67, 0, 96_000),
            (67, 24_000, 48_000),
        ]
    );
    let index = |start, end| {
        preview
            .holds
            .iter()
            .position(|hold| hold.start == start && hold.end == end)
            .unwrap()
    };
    let indices = [
        index(0, 24_000),
        index(24_000, 48_000),
        index(48_000, 72_000),
    ];
    assert!(indices[1] > indices[0] + 1);
    for (pair, kind) in indices.windows(2).zip([
        crate::protocol::TransitionMark::ShiftSlide,
        crate::protocol::TransitionMark::PullOff,
    ]) {
        assert_eq!(
            preview.holds[pair[0]].transition,
            Some(transitions::Transition { kind, to: pair[1] })
        );
    }
    assert_eq!(peak(preview.holds.iter()).unwrap(), 3);

    let dense = |count| {
        let pitches = [
            Step::C,
            Step::D,
            Step::E,
            Step::F,
            Step::G,
            Step::A,
            Step::B,
        ]
        .into_iter()
        .cycle()
        .take(count)
        .enumerate()
        .map(|(i, step)| {
            Note::pitched(
                NoteId::new(i as u128 + 100).unwrap(),
                SpelledPitch::new(step, Alteration::Natural, (i / 7) as i8).unwrap(),
            )
        })
        .collect::<Vec<_>>();
        part(
            2,
            InstrumentAssignment::piano(),
            &[voice(1, [event(5, 1, 0, NoteValue::Whole, &pitches)])],
        )
    };
    let at_limit = build(vec![guitar.clone(), dense(61)], &edges);
    assert_eq!(
        peak(compile(&at_limit, 48_000).unwrap().holds.iter()).unwrap(),
        64
    );
    let plain = build(vec![guitar.clone(), dense(62)], &[]);
    assert_eq!(
        peak(compile(&plain, 48_000).unwrap().holds.iter()).unwrap(),
        64
    );
    let over = build(vec![guitar, dense(62)], &edges);
    let refusal = compile(&over, 48_000).unwrap_err();
    assert_eq!(refusal.reason, "previewLimit");
    assert!(refusal.message.contains("64 simultaneous voices"));
}

#[test]
fn shared_width_preserves_each_release_in_both_occurrences_of_the_same_event() {
    use librecompose_project_core::{FrettedArticulation, FrettedVibrato, NoteContent};

    let notes = [
        guitar_tone(1, 0).with_vibrato(Some(FrettedVibrato::Slight)),
        guitar_tone(2, 5).with_articulation(Some(FrettedArticulation::Dead)),
        guitar_tone(3, 9).with_articulation(Some(FrettedArticulation::Staccato)),
        guitar_tone(4, 14).with_let_ring(true),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, note)| {
        Note::new(
            NoteId::new(i as u128 + 1).unwrap(),
            NoteContent::Fretted(note),
        )
    })
    .collect::<Vec<_>>();
    let next = Note::new(
        NoteId::new(5).unwrap(),
        NoteContent::Fretted(
            guitar_tone(1, 0).with_articulation(Some(FrettedArticulation::HeavyAccent)),
        ),
    );
    let guitar = part(
        1,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        &[voice(
            1,
            [
                event(1, 1, 0, NoteValue::Quarter, &notes)
                    .with_tremolo_bar_vibrato(Some(FrettedVibrato::Wide)),
                event(2, 1, 1, NoteValue::Quarter, &[next]),
            ],
        )],
    );
    let repeated = timeline(2).with_form([bar(1), bar(2), bar(1)]).unwrap();
    let exercise = project(repeated, &[guitar], &[]);
    let (mut host, page) = open(exercise.clone(), 2);
    let response: Value = serde_json::from_str(&wire_preview(&mut host, &page, 48_000)).unwrap();
    let owner = &page.score.parts[0].part;
    let expected: Vec<_> = [0, 192_000]
        .into_iter()
        .flat_map(|start| {
            [
                json!({"part":owner,"key":64,"velocity":80,"start":start,"end":start + 24_000,
                    "vibrato":"slight","tremoloBarVibrato":"wide"}),
                json!({"part":owner,"key":64,"velocity":80,"start":start,"end":start + 2_880,
                    "dead":true}),
                json!({"part":owner,"key":64,"velocity":80,"start":start,"end":start + 12_000,
                    "tremoloBarVibrato":"wide"}),
                json!({"part":owner,"key":64,"velocity":80,"start":start,"end":start + 48_000,
                    "tremoloBarVibrato":"wide"}),
                json!({"part":owner,"key":64,"velocity":112,"start":start + 24_000,"end":start + 48_000}),
            ]
        })
        .collect();
    assert_eq!(response["ok"]["holds"], json!(expected));

    let id = SourceId::new(1).unwrap();
    let source = Source::new(id, SampleRate::new(48_000).unwrap(), 480).unwrap();
    let range = SourceRange::new(SourceFrame::new(0), SourceFrame::new(480)).unwrap();
    let clip = Clip::new(ClipId::new(1).unwrap(), id, range, Anchor::Beat(q(0)));
    let track = Track::new(TrackId::new(1).unwrap(), [clip]).unwrap();
    let media = Media::new([source], [track]).unwrap();
    let with_clip = Project::with_media(
        exercise.id(),
        exercise.timeline().clone(),
        exercise.score().cloned(),
        media,
    )
    .unwrap();
    assert_eq!(
        compile(&with_clip, 48_000).unwrap_err().reason,
        "previewClips"
    );
}

#[test]
fn marked_repeated_unisons_count_towards_the_hold_limit() {
    use librecompose_project_core::FrettedVibrato;

    let fast = TempoMark::quarter(q(2_000).quarters()).unwrap();
    let tempo = TempoMap::new([TempoChange::new(q(0), fast)]).unwrap();
    let repeated = timeline(1)
        .with_form(std::iter::repeat_n(bar(1), MAX_BARS))
        .unwrap()
        .with_tempo(tempo);
    let at_limit = project(
        repeated.clone(),
        &unison_parts(4, Some(FrettedVibrato::Wide)),
        &[],
    );
    let over_limit = project(
        repeated.clone(),
        &unison_parts(5, Some(FrettedVibrato::Wide)),
        &[],
    );
    let plain = project(repeated, &unison_parts(5, None), &[]);
    assert_eq!(compile(&plain, 48_000).unwrap().holds.len(), 4096);
    assert_eq!(compile(&at_limit, 48_000).unwrap().holds.len(), 16_384);
    let refused = compile(&over_limit, 48_000).unwrap_err();
    assert_eq!(refused.reason, "previewLimit");
    assert!(refused.message.contains("16,384 note holds"));
}

#[test]
fn marked_hold_fits_its_compact_framed_allowance() {
    let both = Hold {
        part: "a".repeat(79),
        key: 127,
        velocity: 127,
        start: 100_000_000,
        end: 100_000_001,
        dead: false,
        harmonic: false,
        vibrato: Some(Vibrato::Slight),
        tremolo_bar_vibrato: Some(Vibrato::Slight),
        bend: None,
        transition: None,
    };
    let encoded = serde_json::to_string(&both).unwrap();
    assert_eq!(encoded.len() + 1, 198); // list separator
    assert_eq!(
        encoded,
        format!(
            r#"{{"part":"{}","key":127,"velocity":127,"start":100000000,"end":100000001,"vibrato":"slight","tremoloBarVibrato":"slight"}}"#,
            both.part,
        )
    );
    let bend = Hold {
        key: 121,
        vibrato: None,
        tremolo_bar_vibrato: None,
        bend: Some(Bend::from(
            librecompose_project_core::FrettedBend::new(&[[0, 12], [98, 12], [99, 12], [100, 12]])
                .unwrap(),
        )),
        part: both.part.clone(),
        ..both
    };
    assert_eq!(serde_json::to_string(&bend).unwrap().len() + 1, 191);
    let harmonic = Hold {
        harmonic: true,
        end: 100_000_002,
        vibrato: None,
        tremolo_bar_vibrato: None,
        part: both.part.clone(),
        transition: None,
        ..both
    };
    assert_eq!(serde_json::to_string(&harmonic).unwrap().len() + 1, 166);
    let slide = Hold {
        vibrato: None,
        tremolo_bar_vibrato: None,
        transition: Some(transitions::Transition {
            kind: crate::protocol::TransitionMark::LegatoSlide,
            to: MAX_HOLDS - 1,
        }),
        ..both
    };
    assert_eq!(serde_json::to_string(&slide).unwrap().len() + 1, 197);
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
                part: "s1p1".into(),
                key: 64,
                velocity: 80,
                start: 0,
                end: 100,
                dead: false,
                harmonic: false,
                vibrato: None,
                tremolo_bar_vibrato: None,
                bend: None,
                transition: None,
            })
            .collect::<Vec<_>>()
    };
    let mut adjacent = holds(64);
    adjacent.push(Hold {
        part: "s1p1".into(),
        key: 64,
        velocity: 80,
        start: 100,
        end: 200,
        dead: false,
        harmonic: false,
        vibrato: None,
        tremolo_bar_vibrato: None,
        bend: None,
        transition: None,
    });
    peak(adjacent.iter()).unwrap();
    assert!(
        peak(holds(65).iter())
            .unwrap_err()
            .message
            .contains("64 simultaneous voices")
    );
}

#[test]
fn silent_first_part_does_not_consume_a_sounding_route() {
    let silent = part(1, InstrumentAssignment::piano(), &[voice(1, [])]);
    let parts: Vec<_> = std::iter::once(silent)
        .chain((2..=33).map(|id| {
            part(
                id,
                InstrumentAssignment::piano(),
                &[voice(
                    1,
                    [event(id, 1, 0, NoteValue::Quarter, &[pitched(id, Step::E)])],
                )],
            )
        }))
        .collect();
    let (mut host, page) = open(project(timeline(1), &parts, &[]), 1);
    assert_eq!(page.score.parts.len(), 33);
    let answer: Value = serde_json::from_str(&wire_preview(&mut host, &page, 48_000)).unwrap();
    let holds = answer["ok"]["holds"]
        .as_array()
        .unwrap_or_else(|| panic!("{answer}"));
    let declared: std::collections::BTreeSet<_> = page.score.parts[1..]
        .iter()
        .map(|part| part.part.as_str())
        .collect();
    let sounding = holds
        .iter()
        .map(|hold| hold["part"].as_str().unwrap())
        .collect();
    assert_eq!(holds.len(), 32);
    assert_eq!(declared, sounding);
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

#[test]
fn practice_step_wire_fixture() {
    let timeline = Timeline::new([
        Measure::with_time_signature(bar(1), TimeSignature::new(3, 4).unwrap()),
        Measure::with_time_signature(bar(2), TimeSignature::new(4, 4).unwrap()),
    ])
    .unwrap()
    .with_tempo(
        TempoMap::new([(0, 137), (3, 113), (4, 131), (5, 120)].map(|(at, tempo)| {
            TempoChange::new(q(at), TempoMark::quarter(q(tempo).quarters()).unwrap())
        }))
        .unwrap(),
    );
    let piano = part(
        1,
        InstrumentAssignment::piano(),
        &[voice(
            1,
            [Step::C, Step::E, Step::G, Step::D]
                .into_iter()
                .enumerate()
                .map(|(index, pitch)| {
                    let id = (index + 1) as u128;
                    event(
                        id,
                        2,
                        index as i64,
                        NoteValue::Quarter,
                        &[pitched(id, pitch)],
                    )
                }),
        )],
    );
    let (mut host, page) = open(project(timeline, &[piano], &[]), 2);
    let read = json!({
        "call":"read","session":page.score.session,
        "page":{"first":1,"count":2,"voice":1,"step":{"base":"quarter","dots":0}}
    });
    let before = host.answer(&read.to_string());
    let mut fixtures = Vec::new();
    let mut click_fixtures = Vec::new();
    for (rate, percent, axis, starts, inner_cuts) in [
        (
            44_100u32,
            100u8,
            [57_942, 81_358, 101_556, 123_606, 145_656],
            [0, 87_714, 175_428, 263_143, 8_771_440],
            [286_559, 306_757],
        ),
        (
            44_100,
            70,
            [82_774, 116_225, 145_080, 176_580, 208_080],
            [0, 125_306, 250_612, 375_919, 12_530_629],
            [409_370, 438_225],
        ),
        (
            48_000,
            100,
            [63_066, 88_552, 110_537, 134_537, 158_537],
            [0, 95_471, 190_943, 286_414, 9_547_146],
            [311_901, 333_886],
        ),
        (
            48_000,
            70,
            [90_094, 126_503, 157_910, 192_196, 226_482],
            [0, 136_388, 272_775, 409_163, 13_638_780],
            [445_573, 476_980],
        ),
    ] {
        let request = json!({
            "call":"preview", "session":page.score.session, "revision":page.score.revision, "rate":rate,
            "practice":{"percent":percent,"startBar":2,"throughBar":2}
        });
        let response: Value = serde_json::from_str(&host.answer(&request.to_string())).unwrap();
        assert!(response.get("ok").is_some(), "{response}");
        let plan = &response["ok"];
        assert_eq!(plan["practice"]["mode"], "fractional");
        assert_eq!(plan["practice"]["first"], 1);
        assert_eq!(plan["practice"]["last"], 1);
        assert_eq!(plan["practice"]["peak"], 1);
        assert_eq!(
            plan["bars"][1],
            json!({"number":2,"start":axis[0],"end":axis[4]})
        );
        assert_eq!(
            plan["context"][1]["cuts"],
            json!([[axis[0], "113"], [axis[1], "131"], [axis[2], "120"]])
        );
        assert_eq!(
            plan["cursor"][1],
            json!([
                ["0", axis[0], 0.0],
                ["1", axis[1], 0.25],
                ["2", axis[2], 0.5],
                ["3", axis[3], 0.75],
                ["4", axis[4], 1.0]
            ])
        );
        let phase = &plan["practice"]["phase"];
        let whole = phase["whole"].as_u64().unwrap();
        let increment = phase["increment"].as_u64().unwrap();
        let denominator = phase["denominator"].as_u64().unwrap();
        let project_edge = |pass: u64, frame: u64, token: &Value| {
            frame - axis[0]
                + pass * whole
                + (pass * increment + token.as_u64().unwrap()) / denominator
        };
        for (pass, expected) in [0, 1, 2, 3, 100].into_iter().zip(starts) {
            assert_eq!(project_edge(pass, axis[0], &phase["bars"][0]), expected);
        }
        for (index, expected) in (1..=2).zip(inner_cuts) {
            assert_eq!(plan["holds"][index]["start"], axis[index]);
            assert_eq!(
                project_edge(3, axis[index], &phase["context"][0][index]),
                expected
            );
            assert_eq!(
                project_edge(3, axis[index], &phase["holds"][index][0]),
                expected
            );
            assert_eq!(
                project_edge(3, axis[index], &phase["cursor"][0][index]),
                expected
            );
        }
        for click in ["countIn", "metronome", "both"] {
            let mut request = request.clone();
            request["practice"]["click"] = json!(click);
            let response: Value = serde_json::from_str(&host.answer(&request.to_string())).unwrap();
            assert!(response.get("ok").is_some(), "{response}");
            let clicked = &response["ok"];
            let practice = &clicked["practice"];
            assert_eq!(practice["click"], click);
            assert_eq!(practice["first"], 1);
            assert_eq!(practice["last"], 1);
            assert_eq!(practice["peak"], 1);
            assert_eq!(practice["beats"], json!([&axis[..4]]));
            for field in ["rate", "endFrame", "bars", "holds", "context", "cursor"] {
                assert_eq!(clicked[field], plan[field], "{field}");
            }
            if click == "countIn" {
                assert_eq!(practice["phase"], *phase);
            } else {
                let click_phase = &practice["phase"];
                let beats = &click_phase["beats"][0].as_array().unwrap();
                assert_eq!(beats.len(), 4);
                assert_eq!(beats[0], phase["bars"][0]);
                let mut without_beats = click_phase.clone();
                without_beats.as_object_mut().unwrap().remove("beats");
                assert_eq!(without_beats, *phase);

                // Independently integrate the authored QPM segments with a
                // common denominator and round exactly once at each edge.
                let percent = u64::from(percent);
                let units = percent * 137 * 113 * 131 * 120;
                let quarter = |qpm| u64::from(rate) * 6_000 * (units / (percent * qpm));
                let round = |value| (value + units / 2) / units;
                let prefix = 3 * quarter(137);
                let offsets = [
                    0,
                    quarter(113),
                    quarter(113) + quarter(131),
                    quarter(113) + quarter(131) + quarter(120),
                    quarter(113) + quarter(131) + 2 * quarter(120),
                ];
                for pass in 0..=100 {
                    let before_pass = prefix + pass * offsets[4];
                    for (i, token) in beats.iter().chain([&phase["bars"][1]]).enumerate() {
                        assert_eq!(
                            project_edge(pass, axis[i], token),
                            round(before_pass + offsets[i]) - round(prefix),
                            "{rate} Hz, {percent}%, pass {pass}, edge {i}"
                        );
                    }
                }
            }
            if percent == 70 {
                click_fixtures.push(json!({"request":request,"response":response}));
            }
        }
        let fixture = json!({"request":request,"response":response});
        if percent == 70 {
            click_fixtures.push(fixture.clone());
        }
        fixtures.push(fixture);
    }
    assert_eq!(host.answer(&read.to_string()), before);
    if let Some(path) = std::env::var_os("TOO_LOUD_PRACTICE_STEP_DTO") {
        std::fs::write(path, serde_json::to_vec(&fixtures).unwrap()).unwrap();
    }
    if let Some(path) = std::env::var_os("TOO_LOUD_PRACTICE_CLICK_STEP_DTO") {
        std::fs::write(path, serde_json::to_vec(&click_fixtures).unwrap()).unwrap();
    }
}

#[test]
fn repeated_bent_unisons_fit_the_envelope_at_the_hold_limit() {
    use librecompose_project_core::{FrettedBend, NoteContent};

    let curve = [[0, 12], [98, 12], [99, 10], [100, 10]];
    let bend = FrettedBend::new(&curve).unwrap();
    let notes = [3, 8, 12, 17, 22]
        .into_iter()
        .enumerate()
        .map(|(index, fret)| {
            let plain = fretted(index as u128 + 1, Step::G, index as u8 + 1, fret);
            let NoteContent::Fretted(content) = plain.content() else {
                unreachable!()
            };
            Note::new(
                plain.id(),
                NoteContent::Fretted(content.with_bend(Some(bend))),
            )
        })
        .collect::<Vec<_>>();
    let guitar = |count| {
        part(
            1,
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            &[voice(
                1,
                [event(1, 1, 0, NoteValue::Whole, &notes[..count])],
            )],
        )
    };
    let tempo = TempoMap::new([TempoChange::new(
        q(0),
        TempoMark::quarter(q(2_000).quarters()).unwrap(),
    )])
    .unwrap();
    let repeated = timeline(1)
        .with_form(std::iter::repeat_n(bar(1), MAX_BARS))
        .unwrap()
        .with_tempo(tempo);
    let at_limit = project(repeated.clone(), &[guitar(4)], &[]);
    let over_limit = project(repeated, &[guitar(5)], &[]);
    let (mut host, page) = open(at_limit, 1);
    let response = wire_preview(&mut host, &page, 48_000);
    assert!(response.len() < 8 * 1024 * 1024);
    eprintln!("{MAX_HOLDS} bent holds: {} reply bytes", response.len());
    let decoded: Value = serde_json::from_str(&response).unwrap();
    let holds = decoded["ok"]["holds"].as_array().unwrap();
    assert_eq!(holds.len(), MAX_HOLDS);
    let part = &page.score.parts[0].part;
    for (pass, group) in holds.as_chunks::<4>().0.iter().enumerate() {
        let start = pass * 5_760;
        for hold in group {
            assert_eq!(
                hold,
                &json!({"part":part,"key":67,"velocity":80,"start":start,"end":start + 5_760,"bend":curve})
            );
        }
    }
    assert!(
        compile(&over_limit, 48_000)
            .unwrap_err()
            .message
            .contains("16,384 note holds")
    );
}

mod practice;

mod techniques;

#[test]
fn the_retrigger_during_a_ring_counts_against_the_preview_voice_limit() {
    use librecompose_project_core::NoteContent;

    let build = |marked, count| {
        let open = fretted(1, Step::E, 1, 0);
        let NoteContent::Fretted(note) = open.content() else {
            panic!("ordinary string")
        };
        let open = Note::new(open.id(), NoteContent::Fretted(note.with_let_ring(marked)));
        let guitar = part(
            1,
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            &[voice(
                1,
                [
                    event(1, 1, 0, NoteValue::Quarter, &[open]),
                    event(2, 1, 1, NoteValue::Quarter, &[fretted(2, Step::E, 2, 5)]),
                    event(3, 1, 2, NoteValue::Quarter, &[fretted(3, Step::G, 1, 3)]),
                ],
            )],
        );
        let pitches = [
            Step::C,
            Step::D,
            Step::E,
            Step::F,
            Step::G,
            Step::A,
            Step::B,
        ]
        .into_iter()
        .cycle()
        .take(count)
        .enumerate()
        .map(|(i, step)| {
            Note::pitched(
                NoteId::new(i as u128 + 100).unwrap(),
                SpelledPitch::new(step, Alteration::Natural, (i / 7) as i8).unwrap(),
            )
        })
        .collect::<Vec<_>>();
        let piano = part(
            2,
            InstrumentAssignment::piano(),
            &[voice(1, [event(4, 1, 0, NoteValue::Whole, &pitches)])],
        );
        let score = Score::new([guitar, piano]).unwrap();
        Project::new(ProjectId::new(1).unwrap(), timeline(1), Some(score)).unwrap()
    };
    let at_limit = compile(&build(true, 62), 48_000).unwrap();
    assert_eq!(peak(at_limit.holds.iter()).unwrap(), 64);
    assert_eq!(
        intervals(&at_limit)
            .into_iter()
            .filter(|&(key, _, _)| key == 64)
            .collect::<Vec<_>>(),
        [(64, 0, 48_000), (64, 0, 96_000), (64, 24_000, 48_000)]
    );
    assert_eq!(
        peak(compile(&build(false, 63), 48_000).unwrap().holds.iter()).unwrap(),
        64
    );
    let refused = compile(&build(true, 63), 48_000).unwrap_err();
    assert_eq!(refused.reason, "previewLimit");
    assert!(refused.message.contains("64 simultaneous voices"));
}
