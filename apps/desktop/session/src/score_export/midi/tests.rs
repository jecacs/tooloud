use librecompose_project_core::{
    Alteration, Capo, Dynamic, DynamicMark, Event as WrittenEvent, EventId, Fingering, Fret,
    FrettedArticulation, FrettedNote, InstrumentAssignment, LocalOffset, Measure, MeasureId,
    MeasurePosition, Note, NoteContent, NoteId, NoteValue, Part, PartId, Project, ProjectId,
    RepeatCount, RepeatSection, RepeatSectionKind, Score, SessionId, SpelledPitch, Staff, StaffId,
    Step, StringNumber, TempoChange, TempoMap, TempoMark, Tie, Timeline, TupletRatio, Voice,
    VoiceNumber, WrittenValue,
};

use super::super::model::{Format, Prepared, prepare};
use super::*;

fn quarters(numerator: i64) -> Rational {
    Rational::new(numerator, 1).unwrap()
}

fn written_quarter() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

fn bar(id: u128) -> MeasureId {
    MeasureId::new(id).unwrap()
}

fn timeline(meters: &[(u8, u8)]) -> Timeline {
    Timeline::new(meters.iter().enumerate().map(|(index, &(n, d))| {
        Measure::with_time_signature(bar(index as u128 + 1), TimeSignature::new(n, d).unwrap())
    }))
    .unwrap()
}

fn at(measure: u128, offset: Rational) -> MeasurePosition {
    MeasurePosition::new(bar(measure), LocalOffset::new(offset).unwrap())
}

fn tone(string: u8, fret: u8, step: Step, octave: i8) -> FrettedNote {
    FrettedNote::new(
        SpelledPitch::new(step, Alteration::Natural, octave).unwrap(),
        Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret)),
    )
}

fn note(id: u128, content: FrettedNote) -> Note {
    Note::new(NoteId::new(id).unwrap(), NoteContent::Fretted(content))
}

fn quarter(id: u128, measure: u128, start: i64, content: FrettedNote) -> WrittenEvent {
    WrittenEvent::new(
        EventId::new(id).unwrap(),
        at(measure, quarters(start)),
        written_quarter(),
        note(id, content),
    )
    .unwrap()
}

fn staff(part: u128, events: impl IntoIterator<Item = WrittenEvent>) -> Staff {
    let voice = Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap();
    Staff::new(StaffId::new(part).unwrap(), [voice]).unwrap()
}

fn guitar(part: u128, staff: Staff, capo: Capo) -> Part {
    Part::new(
        PartId::new(part).unwrap(),
        InstrumentAssignment::standard_guitar(capo).unwrap(),
        [staff],
    )
    .unwrap()
}

fn project(timeline: Timeline, parts: Vec<Part>, ties: &[Tie]) -> Project {
    let score = Score::new(parts)
        .unwrap()
        .with_ties(ties.iter().copied())
        .unwrap();
    Project::new(ProjectId::new(1).unwrap(), timeline, Some(score)).unwrap()
}

fn render(project: &Project) -> Result<Prepared, Vec<Issue>> {
    prepare(project, SessionId::new(1).unwrap(), Format::Midi)
}

fn issue_value(issues: &[Issue], code: &str) -> serde_json::Value {
    issues
        .iter()
        .map(|issue| serde_json::to_value(issue).unwrap())
        .find(|issue| issue["code"] == code)
        .unwrap_or_else(|| panic!("missing issue {code}"))
}

type TimedBytes<'a> = (u64, &'a [u8]);

/// Reads the finite events used by these literal test examples.
fn tracks(mut bytes: &[u8]) -> (u16, Vec<Vec<TimedBytes<'_>>>) {
    assert_eq!(&bytes[..10], b"MThd\0\0\0\x06\0\x01");
    let count = u16::from_be_bytes(bytes[10..12].try_into().unwrap());
    let division = u16::from_be_bytes(bytes[12..14].try_into().unwrap());
    bytes = &bytes[14..];
    let mut tracks = Vec::new();
    for _ in 0..count {
        assert_eq!(&bytes[..4], b"MTrk");
        let length = u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
        let mut events = Vec::new();
        let mut time = 0;
        let mut offset = 8;
        while offset < 8 + length {
            let mut delta = 0;
            loop {
                let byte = bytes[offset];
                offset += 1;
                delta = delta * 128 + u64::from(byte & 127);
                if byte < 128 {
                    break;
                }
            }
            time += delta;
            let start = offset;
            offset += match bytes[start] {
                0xff => 3 + usize::from(bytes[start + 2]),
                0x80..=0x9f => 3,
                status => panic!("unexpected status {status:x}"),
            };
            events.push((time, &bytes[start..offset]));
        }
        assert_eq!(offset, 8 + length);
        tracks.push(events);
        bytes = &bytes[offset..];
    }
    assert!(bytes.is_empty());
    (division, tracks)
}

#[test]
fn separate_part_channels_survive_unisons_and_an_empty_middle_track() {
    let duplicate = WrittenEvent::chord(
        EventId::new(2).unwrap(),
        at(1, quarters(1)),
        written_quarter(),
        [
            note(2, tone(1, 0, Step::E, 4)),
            note(3, tone(2, 5, Step::E, 4)),
        ],
    )
    .unwrap();
    let first = guitar(
        1,
        staff(1, [quarter(1, 1, 0, tone(6, 0, Step::E, 2)), duplicate]),
        Capo::NONE,
    );
    let silent = guitar(2, staff(2, []), Capo::NONE);
    let bass = Part::new(
        PartId::new(3).unwrap(),
        InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
        [staff(3, [quarter(4, 1, 0, tone(4, 12, Step::E, 2))])],
    )
    .unwrap();
    let score = project(timeline(&[(4, 4); 8]), vec![first, silent, bass], &[]);
    let prepared = render(&score).unwrap();
    let (division, tracks) = tracks(&prepared.bytes);
    assert_eq!(division, 480);
    assert_eq!(prepared.parts, 3);
    assert_eq!(tracks.len(), 4);
    for track in &tracks {
        assert_eq!(track.last(), Some(&(15_360, &[0xff, 0x2f, 0][..])));
    }
    assert_eq!(tracks[1][0], (0, &b"\xff\x03\x08Guitar 1"[..]));
    assert_eq!(tracks[2][0], (0, &b"\xff\x03\x08Guitar 2"[..]));
    assert_eq!(tracks[3][0], (0, &b"\xff\x03\x06Bass 3"[..]));
    assert_eq!(
        &tracks[1][1..5],
        [
            (0, &[0x90, 40, 80][..]),
            (480, &[0x80, 40, 0][..]),
            (480, &[0x90, 64, 80][..]),
            (960, &[0x80, 64, 0][..]),
        ]
    );
    assert_eq!(tracks[1].len(), 6);
    assert_eq!(tracks[2].len(), 2);
    assert_eq!(
        &tracks[3][1..3],
        [(0, &[0x92, 40, 80][..]), (480, &[0x82, 40, 0][..])]
    );
    assert_eq!(tracks[3].len(), 4);
    let issue = issue_value(&prepared.issues, "midiSuppressedAttack");
    assert_eq!(issue["count"], 1);
    assert_eq!(issue["part"], 1);
    assert_eq!(issue["bar"], 1);
    assert_eq!(issue["voice"], 1);
}

#[test]
fn ties_follow_each_repeat_and_meter_changes_follow_performed_visits() {
    let timeline = timeline(&[(4, 4), (3, 4), (6, 8), (9, 8), (12, 8)])
        .with_repeat_sections(&[RepeatSection {
            start: bar(1),
            kind: RepeatSectionKind::Counted {
                end: bar(2),
                times: RepeatCount::TWICE,
            },
        }])
        .unwrap();
    let e = tone(1, 0, Step::E, 4);
    let part = guitar(
        1,
        staff(
            1,
            [
                quarter(1, 1, 3, e),
                quarter(2, 2, 0, e),
                quarter(3, 2, 1, e),
            ],
        ),
        Capo::NONE,
    );
    let ties = [Tie::new(NoteId::new(1).unwrap(), NoteId::new(2).unwrap())];
    let prepared = render(&project(timeline, vec![part], &ties)).unwrap();
    assert_eq!((prepared.written_bars, prepared.performed_bars), (5, 7));
    let (division, tracks) = tracks(&prepared.bytes);
    assert_eq!(division, 480);
    assert_eq!(
        tracks[0],
        [
            (0, &[0xff, 0x51, 3, 0x07, 0xa1, 0x20][..]),
            (0, &[0xff, 0x58, 4, 4, 2, 24, 8][..]),
            (1920, &[0xff, 0x58, 4, 3, 2, 24, 8][..]),
            (3360, &[0xff, 0x58, 4, 4, 2, 24, 8][..]),
            (5280, &[0xff, 0x58, 4, 3, 2, 24, 8][..]),
            (6720, &[0xff, 0x58, 4, 6, 3, 36, 8][..]),
            (8160, &[0xff, 0x58, 4, 9, 3, 36, 8][..]),
            (10320, &[0xff, 0x58, 4, 12, 3, 36, 8][..]),
            (13200, &[0xff, 0x2f, 0][..]),
        ]
    );
    assert_eq!(
        &tracks[1][1..],
        [
            (1440, &[0x90, 64, 80][..]),
            (2400, &[0x80, 64, 0][..]),
            (2400, &[0x90, 64, 80][..]),
            (2880, &[0x80, 64, 0][..]),
            (4800, &[0x90, 64, 80][..]),
            (5760, &[0x80, 64, 0][..]),
            (5760, &[0x90, 64, 80][..]),
            (6240, &[0x80, 64, 0][..]),
            (13200, &[0xff, 0x2f, 0][..]),
        ]
    );
}

#[test]
fn alternate_ending_tie_joins_only_the_visit_with_its_written_successor() {
    let timeline = timeline(&[(4, 4); 4])
        .with_repeat_sections(&[RepeatSection {
            start: bar(1),
            kind: RepeatSectionKind::Alternate {
                first: bar(2),
                second: bar(3),
                last: bar(3),
            },
        }])
        .unwrap();
    let e = tone(1, 0, Step::E, 4);
    let b = tone(2, 0, Step::B, 3);
    let part = guitar(
        1,
        staff(
            1,
            [
                quarter(1, 1, 3, e),
                quarter(2, 2, 0, e),
                quarter(3, 3, 0, b),
            ],
        ),
        Capo::NONE,
    );
    let ties = [Tie::new(NoteId::new(1).unwrap(), NoteId::new(2).unwrap())];
    let prepared = render(&project(timeline, vec![part], &ties)).unwrap();
    assert_eq!((prepared.written_bars, prepared.performed_bars), (4, 5));
    let (_, tracks) = tracks(&prepared.bytes);
    assert_eq!(
        &tracks[1][1..],
        [
            (1440, &[0x90, 64, 80][..]),
            (2400, &[0x80, 64, 0][..]),
            (5280, &[0x90, 64, 80][..]),
            (5760, &[0x80, 64, 0][..]),
            (5760, &[0x90, 59, 80][..]),
            (6240, &[0x80, 59, 0][..]),
            (9600, &[0xff, 0x2f, 0][..]),
        ]
    );
}

#[test]
fn interior_tempo_uses_exact_position_and_rounds_only_microseconds() {
    let mark = |qpm| TempoMark::quarter(quarters(qpm)).unwrap();
    let same_speed = TempoMark::new(
        WrittenValue::new(NoteValue::Quarter, 1).unwrap(),
        quarters(80),
    )
    .unwrap();
    let timeline = timeline(&[(3, 4), (6, 8), (6, 8)]).with_tempo(
        TempoMap::new([
            TempoChange::new(PerformancePosition::ORIGIN, mark(120)),
            TempoChange::new(
                PerformancePosition::new(Rational::new(1, 4).unwrap()),
                same_speed,
            ),
            TempoChange::new(
                PerformancePosition::new(Rational::new(1, 3).unwrap()),
                mark(137),
            ),
            TempoChange::new(
                PerformancePosition::new(Rational::new(3, 2).unwrap()),
                mark(120),
            ),
            TempoChange::new(PerformancePosition::new(quarters(3)), mark(137)),
        ])
        .unwrap(),
    );
    let f_sharp = FrettedNote::new(
        SpelledPitch::new(Step::F, Alteration::Sharp, 4).unwrap(),
        Fingering::new(StringNumber::new(1).unwrap(), Fret::new(0)),
    );
    let part = guitar(1, staff(1, [quarter(1, 1, 0, f_sharp)]), Capo::at_fret(2));
    let prepared = render(&project(timeline, vec![part], &[])).unwrap();
    let (_, tracks) = tracks(&prepared.bytes);
    assert_eq!(
        tracks[0],
        [
            (0, &[0xff, 0x51, 3, 0x07, 0xa1, 0x20][..]),
            (0, &[0xff, 0x58, 4, 3, 2, 24, 8][..]),
            (160, &[0xff, 0x51, 3, 0x06, 0xae, 0xc4][..]),
            (720, &[0xff, 0x51, 3, 0x07, 0xa1, 0x20][..]),
            (1440, &[0xff, 0x51, 3, 0x06, 0xae, 0xc4][..]),
            (1440, &[0xff, 0x58, 4, 6, 3, 36, 8][..]),
            (4320, &[0xff, 0x2f, 0][..]),
        ]
    );
    assert_eq!(tracks[1][1], (0, &[0x90, 66, 80][..]));
    let issue = issue_value(&prepared.issues, "midiTempoRounded");
    assert_eq!(issue["count"], 2);
    assert_eq!(issue["bar"], 1);
    assert!(issue.get("part").is_none());
}

#[test]
fn gates_and_velocity_come_from_the_performed_plan() {
    let e = tone(1, 0, Step::E, 4);
    let b = tone(2, 0, Step::B, 3);
    let staff = staff(
        1,
        [
            quarter(1, 1, 0, e.with_let_ring(true)),
            quarter(2, 1, 1, b.with_palm_mute(true)),
            quarter(
                3,
                1,
                2,
                e.with_articulation(Some(FrettedArticulation::Staccato)),
            ),
            quarter(
                4,
                1,
                3,
                e.with_articulation(Some(FrettedArticulation::Accent)),
            ),
        ],
    )
    .with_dynamics([DynamicMark::staff(at(1, Rational::ZERO), Dynamic::F)])
    .unwrap();
    let prepared = render(&project(
        timeline(&[(4, 4)]),
        vec![guitar(1, staff, Capo::NONE)],
        &[],
    ))
    .unwrap();
    let (_, tracks) = tracks(&prepared.bytes);
    assert_eq!(
        &tracks[1][1..],
        [
            (0, &[0x90, 64, 96][..]),
            (480, &[0x90, 59, 96][..]),
            (720, &[0x80, 59, 0][..]),
            (960, &[0x80, 64, 0][..]),
            (960, &[0x90, 64, 96][..]),
            (1200, &[0x80, 64, 0][..]),
            (1440, &[0x90, 64, 112][..]),
            (1920, &[0x80, 64, 0][..]),
            (1920, &[0xff, 0x2f, 0][..]),
        ]
    );
}

#[test]
fn ghost_attacks_keep_their_gates_and_only_the_written_marks_count_across_repeats() {
    let e = tone(1, 0, Step::E, 4);
    let b = tone(2, 0, Step::B, 3);
    let ghost = |tone: FrettedNote| tone.with_articulation(Some(FrettedArticulation::Ghost));
    let chord = |id, e, b| {
        WrittenEvent::chord(
            EventId::new(id).unwrap(),
            at(id, Rational::ZERO),
            written_quarter(),
            [note(id * 2 - 1, e), note(id * 2, b)],
        )
        .unwrap()
    };
    let staff = staff(1, [chord(1, e, ghost(b)), chord(2, ghost(e), b)])
        .with_dynamics([DynamicMark::staff(at(2, Rational::ZERO), Dynamic::Fff)])
        .unwrap();
    let timeline = timeline(&[(4, 4); 2])
        .with_repeat_sections(&[RepeatSection {
            start: bar(1),
            kind: RepeatSectionKind::Counted {
                end: bar(1),
                times: RepeatCount::TWICE,
            },
        }])
        .unwrap();
    let prepared = render(&project(timeline, vec![guitar(1, staff, Capo::NONE)], &[])).unwrap();
    let (division, tracks) = tracks(&prepared.bytes);
    assert_eq!(division, 480);
    assert_eq!((prepared.written_bars, prepared.performed_bars), (2, 3));
    let mut notes = tracks[1][1..13].to_vec();
    notes.sort_unstable();
    assert_eq!(
        notes,
        [
            (0, &[0x90, 59, 40][..]),
            (0, &[0x90, 64, 80][..]),
            (480, &[0x80, 59, 0][..]),
            (480, &[0x80, 64, 0][..]),
            (1920, &[0x90, 59, 40][..]),
            (1920, &[0x90, 64, 80][..]),
            (2400, &[0x80, 59, 0][..]),
            (2400, &[0x80, 64, 0][..]),
            (3840, &[0x90, 59, 127][..]),
            (3840, &[0x90, 64, 64][..]),
            (4320, &[0x80, 59, 0][..]),
            (4320, &[0x80, 64, 0][..]),
        ]
    );
    assert_eq!(tracks[1][13..], [(5760, &[0xff, 0x2f, 0][..])]);
    let omitted = issue_value(&prepared.issues, "ghostNotationOmitted");
    assert_eq!(
        omitted,
        serde_json::json!({
            "code":"ghostNotationOmitted","count":2,"part":1,"bar":1,"voice":1,
            "message":"MIDI omits written ghost note signs. A separate ghost attack uses a lower velocity."
        })
    );
}

#[test]
fn ghost_unisons_keep_the_first_contributors_velocity_and_the_latest_release() {
    for (first_is_ghost, first_velocity) in [(true, 40), (false, 80)] {
        let marking = |is_ghost: bool, fretted: FrettedNote| {
            fretted.with_articulation(is_ghost.then_some(FrettedArticulation::Ghost))
        };
        let first = quarter(1, 1, 0, marking(first_is_ghost, tone(1, 0, Step::E, 4)));
        let later = WrittenEvent::new(
            EventId::new(2).unwrap(),
            at(1, Rational::new(1, 2).unwrap()),
            written_quarter(),
            note(2, marking(!first_is_ghost, tone(2, 5, Step::E, 4))),
        )
        .unwrap();
        let staff = Staff::new(
            StaffId::new(1).unwrap(),
            [
                Voice::new(VoiceNumber::new(1).unwrap(), [first]).unwrap(),
                Voice::new(VoiceNumber::new(2).unwrap(), [later]).unwrap(),
            ],
        )
        .unwrap();
        let prepared = render(&project(
            timeline(&[(4, 4)]),
            vec![guitar(1, staff, Capo::NONE)],
            &[],
        ))
        .unwrap();
        let (division, tracks) = tracks(&prepared.bytes);
        assert_eq!(division, 480);
        assert_eq!(
            &tracks[1][1..],
            [
                (0, &[0x90, 64, first_velocity][..]),
                (720, &[0x80, 64, 0][..]),
                (1920, &[0xff, 0x2f, 0][..]),
            ]
        );
        let omitted = issue_value(&prepared.issues, "ghostNotationOmitted");
        assert_eq!(omitted["count"], 1);
        assert_eq!(omitted["voice"], if first_is_ghost { 1 } else { 2 });
        let suppressed = issue_value(&prepared.issues, "midiSuppressedAttack");
        assert_eq!(suppressed["count"], 1);
        assert_eq!(suppressed["part"], 1);
        assert_eq!(suppressed["bar"], 1);
        assert_eq!(suppressed["voice"], 2);
    }
}

#[test]
fn division_prefers_the_default_only_when_the_exact_grid_fits() {
    let score = |denominator| {
        let event = WrittenEvent::new(
            EventId::new(1).unwrap(),
            at(1, Rational::new(1, denominator).unwrap()),
            written_quarter(),
            note(1, tone(1, 0, Step::E, 4)),
        )
        .unwrap();
        project(
            timeline(&[(4, 4)]),
            vec![guitar(1, staff(1, [event]), Capo::NONE)],
            &[],
        )
    };
    for (denominator, expected_division, expected_start) in
        [(7, 3360, 480), (101, 101, 1), (32_767, 32_767, 1)]
    {
        let prepared = render(&score(denominator)).unwrap();
        let (division, tracks) = tracks(&prepared.bytes);
        assert_eq!(division, expected_division);
        assert_eq!(tracks[1][1], (expected_start, &[0x90, 64, 80][..]));
        assert_eq!(
            tracks[1][2],
            (expected_start + u64::from(division), &[0x80, 64, 0][..])
        );
    }
    let Err(issues) = render(&score(32_768)) else {
        panic!("an exact division over 32,767 must be refused");
    };
    assert_eq!(issue_value(&issues, "exactTiming")["bar"], 1);
}

#[test]
fn tuplets_and_double_dots_keep_their_releases_before_the_maximum_silent_tail() {
    let events = [
        WrittenEvent::new(
            EventId::new(1).unwrap(),
            at(1, Rational::ZERO),
            WrittenValue::with_tuplet(NoteValue::Eighth, 0, TupletRatio::TRIPLET).unwrap(),
            note(1, tone(1, 0, Step::E, 4)),
        )
        .unwrap(),
        WrittenEvent::new(
            EventId::new(2).unwrap(),
            at(1, Rational::new(1, 3).unwrap()),
            WrittenValue::new(NoteValue::Sixteenth, 2).unwrap(),
            note(2, tone(1, 0, Step::E, 4)),
        )
        .unwrap(),
        WrittenEvent::rest(
            EventId::new(3).unwrap(),
            at(2, quarters(2)),
            written_quarter(),
        )
        .unwrap(),
    ];
    let prepared = render(&project(
        timeline(&[(4, 4); 4096]),
        vec![guitar(1, staff(1, events), Capo::NONE)],
        &[],
    ))
    .unwrap();
    let (division, tracks) = tracks(&prepared.bytes);
    assert_eq!(division, 480);
    assert_eq!(prepared.performed_bars, 4_096);
    assert_eq!(
        &tracks[1][1..],
        [
            (0, &[0x90, 64, 80][..]),
            (160, &[0x80, 64, 0][..]),
            (160, &[0x90, 64, 80][..]),
            (370, &[0x80, 64, 0][..]),
            (7_864_320, &[0xff, 0x2f, 0][..]),
        ]
    );
    assert_eq!(tracks[0].last(), Some(&(7_864_320, &[0xff, 0x2f, 0][..])));
}

#[test]
fn planning_rejects_a_note_whose_frames_collapse() {
    let timeline = timeline(&[(4, 4)]).with_tempo(TempoMap::constant(
        TempoMark::quarter(quarters(250_000)).unwrap(),
    ));
    let event = WrittenEvent::new(
        EventId::new(1).unwrap(),
        at(1, Rational::ZERO),
        WrittenValue::new(NoteValue::SixtyFourth, 0).unwrap(),
        note(
            1,
            tone(1, 0, Step::E, 4).with_articulation(Some(FrettedArticulation::Staccato)),
        ),
    )
    .unwrap();
    let Err(issues) = render(&project(
        timeline,
        vec![guitar(1, staff(1, [event]), Capo::NONE)],
        &[],
    )) else {
        panic!("a note with no frame duration must be refused");
    };
    assert_eq!(issue_value(&issues, "midiNoteSpan")["bar"], 1);
}

#[test]
fn tempo_rounding_half_up_and_envelope_limits() {
    for (numerator, denominator, expected) in [
        (120, 1, Some((500_000, false))),
        (137, 1, Some((437_956, true))),
        (120_000_000, 1_000_001, Some((500_001, true))),
        (60_000_000, 16_777_215, Some((16_777_215, false))),
        (60_000_000, 16_777_216, None),
        (120_000_000, 1, Some((1, true))),
        (120_000_001, 1, None),
    ] {
        assert_eq!(
            micros_per_quarter(Rational::new(numerator, denominator).unwrap()),
            expected
        );
    }
}

#[test]
fn vlq_chunk_and_total_size_limits_are_checked() {
    for (delta, bytes) in [
        (0, &b"\x00"[..]),
        (127, &b"\x7f"[..]),
        (128, &b"\x81\x00"[..]),
        (16_383, &b"\xff\x7f"[..]),
        (16_384, &b"\x81\x80\x00"[..]),
        (0x0fff_ffff, &b"\xff\xff\xff\x7f"[..]),
    ] {
        assert_eq!(Vlq::new(delta).unwrap().bytes(), bytes);
        assert_eq!(read_delta(bytes), Some((delta, &[][..])));
    }
    assert!(Vlq::new(0x1000_0000).is_none());
    assert!(read_delta(&[0x80, 0x01]).is_none());
    assert!(read_delta(&[0x81, 0x80, 0x80, 0x80, 0]).is_none());
    let end = |at| Event {
        at: PerformancePosition::new(quarters(at)),
        message: Message::End,
        location: Location::default(),
    };
    let track = [vec![end(0x0fff_ffff)]];
    let output = encode_tracks(ByteSink::with_limit(29), &track, 1).unwrap();
    assert_eq!(&output[14..], b"MTrk\0\0\0\x07\xff\xff\xff\x7f\xff\x2f\0");
    assert!(encode_tracks(ByteSink::with_limit(28), &track, 1).is_err());
    assert!(encode_tracks(ByteSink::new(), &[vec![end(0x1000_0000)]], 1).is_err());
    assert!(verify_track(&output[14..28], &track[0], 1).is_none());
    let mut malformed = output;
    malformed[22] = 0x80;
    assert!(verify_track(&malformed[14..], &track[0], 1).is_none());
}
