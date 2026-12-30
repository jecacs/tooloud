use librecompose_project_core::{
    Alteration, Clef, ClefChange, Dynamic, DynamicMark, Event, EventId, Fingering, Fret,
    FrettedBend, FrettedNote, FrettedVibrato, InstrumentAssignment, KeyChange, KeySignature,
    LocalOffset, Measure, MeasurePosition, Note, NoteContent, NoteValue, Part, PartId,
    PerformancePosition, ProjectId, Rational, RepeatCount, RepeatSectionKind, SectionLabel,
    SongMetadata, SpelledPitch, Staff, StaffId, Step, StringNumber, TempoChange, TempoMap,
    TempoMark, TimeSignature, Timeline, TupletRatio, Voice, VoiceNumber, WrittenValue,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::scope::MAX_ITEMS;
use super::*;
use crate::{
    import,
    score_export::grid::{ByteSink, ExactGrid, units},
};

fn session() -> SessionId {
    SessionId::new(1).unwrap()
}

fn ratio(numerator: i64, denominator: u64) -> Rational {
    Rational::new(numerator, denominator).unwrap()
}

fn number_at(bar: u128, numerator: i64, denominator: u64) -> MeasurePosition {
    MeasurePosition::new(
        MeasureId::new(bar).unwrap(),
        LocalOffset::new(ratio(numerator, denominator)).unwrap(),
    )
}

fn quarter() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

fn tone(pitch: (Step, Alteration, i8), fret: u8) -> FrettedNote {
    FrettedNote::new(
        SpelledPitch::new(pitch.0, pitch.1, pitch.2).unwrap(),
        Fingering::new(StringNumber::new(1).unwrap(), Fret::new(fret)),
    )
}

fn guitar_note(id: u128, at: MeasurePosition, value: WrittenValue, tone: FrettedNote) -> Event {
    Event::new(
        EventId::new(id * 2 + 1_000).unwrap(),
        at,
        value,
        Note::new(
            NoteId::new(id * 2 + 1_001).unwrap(),
            NoteContent::Fretted(tone),
        ),
    )
    .unwrap()
}

fn common_bars(bars: u128) -> Timeline {
    Timeline::new((1..=bars).map(|id| {
        Measure::with_time_signature(MeasureId::new(id).unwrap(), TimeSignature::COMMON_TIME)
    }))
    .unwrap()
}

fn part(id: u128, instrument: InstrumentAssignment, lanes: &[(u8, Vec<Event>)]) -> Part {
    let voices = lanes.iter().map(|(number, events)| {
        Voice::new(VoiceNumber::new(*number).unwrap(), events.iter().cloned()).unwrap()
    });
    let staff = Staff::new(StaffId::new(id + 100).unwrap(), voices).unwrap();
    Part::new(PartId::new(id).unwrap(), instrument, [staff]).unwrap()
}

fn guitar_part(lanes: &[(u8, Vec<Event>)]) -> Part {
    part(
        10,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        lanes,
    )
}

fn project(timeline: Timeline, parts: impl IntoIterator<Item = Part>) -> Project {
    Project::new(
        ProjectId::new(100).unwrap(),
        timeline,
        Some(Score::new(parts).unwrap()),
    )
    .unwrap()
}

fn checked(project: &Project, format: Format) -> Result<(Source<'_>, Vec<Issue>), Vec<Issue>> {
    let mut issues = Issues::default();
    let source = Source::checked(project, session(), format, &mut issues)?;
    Ok((source, issues.finish()))
}

type Finding<'a> = (&'a str, u32, Option<u32>, Option<u32>, Option<u32>);

fn codes(issues: &[Issue]) -> Vec<Finding<'_>> {
    issues
        .iter()
        .map(|issue| {
            (
                issue.code.as_str(),
                issue.count,
                issue.part,
                issue.bar,
                issue.voice,
            )
        })
        .collect()
}

#[test]
fn shared_exact_grid_preserves_fractions_and_checks_limit_before_multiplication() {
    let location = Location {
        bar: Some(2),
        ..Location::default()
    };
    let mut grid = ExactGrid::new(32_767);
    grid.include(ratio(2, 6), location).unwrap();
    grid.include(ratio(7, 16), location).unwrap();
    assert_eq!(grid.resolution(480), 480);
    assert_eq!(units(ratio(7, 16), 480, location).unwrap(), 210);
    assert_eq!(units(ratio(1, 7), 480, location).unwrap_err().bar, Some(2));
    assert!(units(ratio(i64::MAX, 1), 32_767, location).is_err());
    assert!(units(ratio(-1, 1), 1, location).is_err());

    let mut grid = ExactGrid::new(16_383);
    grid.include(ratio(1, 16_383), location).unwrap();
    assert!(grid.include(ratio(1, 2), location).is_err());
    assert!(grid.include(ratio(1, u64::MAX), location).is_err());
    assert_eq!(grid.resolution(480), 16_383);

    let mut grid = ExactGrid::new(32_767);
    grid.include(ratio(1, 32_767), location).unwrap();
    assert!(grid.include(ratio(1, 32_768), location).is_err());
    assert_eq!(grid.resolution(480), 32_767);
}

#[test]
fn byte_sink_refuses_a_truncated_append_from_an_exact_cap() {
    let mut sink = ByteSink::with_limit(4);
    sink.extend(b"a").unwrap();
    sink.extend(b"bcd").unwrap();
    assert_eq!(sink.len(), 4);
    assert_eq!(sink.extend(b"ef").unwrap_err().code, "outputSize");
    assert_eq!(sink.as_slice(), b"abcd");
    assert_eq!(sink.into_bytes(), b"abcd");
}

#[test]
fn budget_checks_each_total_and_keeps_scope_on_an_overflow() {
    let location = Location {
        bar: Some(4),
        voice: Some(2),
        part: Some(2),
    };
    let mut budget = Budget {
        written_events: MAX_ITEMS - 1,
        written_notes: MAX_ITEMS - 2,
        performed_events: MAX_ITEMS - 2,
        performed_notes: MAX_ITEMS - 4,
        marks: MAX_ITEMS - 2,
    };
    budget.event(2, 2, location).unwrap();
    assert_eq!(budget.written_events, MAX_ITEMS);
    assert_eq!(budget.performed_notes, MAX_ITEMS);
    let issue = budget.event(1, 1, location).unwrap_err();
    assert_eq!(
        codes(&[issue]),
        [("writtenEventLimit", 1, Some(2), Some(4), Some(2))]
    );
    budget.marks(2, location).unwrap();
    assert_eq!(budget.marks(1, location).unwrap_err().code, "markLimit");

    let mut budget = Budget {
        written_notes: MAX_ITEMS,
        ..Budget::default()
    };
    assert_eq!(
        budget.event(1, 1, location).unwrap_err().code,
        "writtenNoteLimit"
    );
    let mut budget = Budget {
        performed_notes: MAX_ITEMS - 1,
        ..Budget::default()
    };
    assert_eq!(
        budget.event(1, 2, location).unwrap_err().code,
        "performedNoteLimit"
    );

    let mut budget = Budget::default();
    assert_eq!(
        budget.event(2, usize::MAX, location).unwrap_err().code,
        "performedEventLimit"
    );
    let mut used = 1;
    assert_eq!(
        Budget::charge(&mut used, 1, usize::MAX, "overflow", "Overflow.", location)
            .unwrap_err()
            .code,
        "overflow"
    );
}

#[test]
fn repeated_rest_occurrences_count_toward_the_real_performed_event_limit() {
    let timeline = common_bars(1);
    let bar = timeline.measures()[0].id();
    let timeline = timeline
        .with_repeat_sections(&[RepeatSection {
            start: bar,
            kind: RepeatSectionKind::Counted {
                end: bar,
                times: RepeatCount::new(255).unwrap(),
            },
        }])
        .unwrap();
    let value =
        WrittenValue::with_tuplet(NoteValue::SixtyFourth, 0, TupletRatio::new(8, 1).unwrap())
            .unwrap();
    let build = |events: i64| {
        let first = guitar_note(
            1,
            number_at(1, 0, 1),
            value,
            tone((Step::E, Alteration::Natural, 4), 0),
        );
        let events = std::iter::once(first)
            .chain((1..events).map(|index| {
                Event::rest(
                    EventId::new(2_000 + u128::try_from(index).unwrap()).unwrap(),
                    number_at(1, index, 128),
                    value,
                )
                .unwrap()
            }))
            .collect();
        project(timeline.clone(), [guitar_part(&[(1, events)])])
    };
    let near = build(257);
    let (source, _) = checked(&near, Format::Midi).unwrap();
    assert_eq!(source.project.timeline().form().len(), 255);
    assert_eq!(source.descriptions.len(), 1);
    let past = build(258);
    for format in [Format::Midi, Format::MusicXml] {
        assert_eq!(
            codes(&checked(&past, format).err().unwrap()),
            [("performedEventLimit", 1, Some(1), Some(1), Some(1))]
        );
    }
}

#[test]
fn written_mark_limit_charges_each_stored_mark_once_across_repeats() {
    let timeline = common_bars(1);
    let at = number_at(1, 0, 1);
    let bar = at.measure();
    let timeline = timeline
        .with_repeat_sections(&[RepeatSection {
            start: bar,
            kind: RepeatSectionKind::Counted {
                end: bar,
                times: RepeatCount::TWICE,
            },
        }])
        .unwrap()
        .with_section_labels([(bar, SectionLabel::new("Bridge").unwrap())])
        .unwrap();
    let voice = Voice::new(
        VoiceNumber::new(1).unwrap(),
        [guitar_note(
            1,
            at,
            quarter(),
            tone((Step::E, Alteration::Natural, 4), 0).with_let_ring(true),
        )],
    )
    .unwrap();
    let staff = Staff::new(StaffId::new(110).unwrap(), [voice])
        .unwrap()
        .with_clefs([ClefChange::new(at, Clef::TrebleOctaveDown)])
        .unwrap()
        .with_key_changes([KeyChange::new(bar, KeySignature::new(0).unwrap())])
        .unwrap()
        .with_dynamics([DynamicMark::staff(at, Dynamic::Mf)])
        .unwrap();
    let part = Part::new(
        PartId::new(10).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff],
    )
    .unwrap();
    let project = project(timeline, [part]);
    let timeline = project.timeline();
    let order = checked_order(timeline).unwrap();
    let visits: Vec<_> = timeline.occurrences().collect();
    let score = project.score().unwrap();
    // Clef, key, dynamic, Let ring, label, two repeat boundaries and tempo.
    let mut budget = Budget {
        marks: MAX_ITEMS - 8,
        ..Budget::default()
    };
    check_counts(score, timeline, &order, &visits, Format::Midi, &mut budget).unwrap();
    assert_eq!(budget.marks, MAX_ITEMS);
    assert_eq!((budget.written_events, budget.performed_events), (1, 2));
    let mut past = Budget {
        marks: MAX_ITEMS - 7,
        ..Budget::default()
    };
    assert_eq!(
        codes(&[
            check_counts(score, timeline, &order, &visits, Format::Midi, &mut past).unwrap_err()
        ]),
        [("markLimit", 1, None, Some(1), None)]
    );
}

#[test]
fn ghost_counts_written_tones_and_preserves_the_earliest_bar_and_voice() {
    let timeline = common_bars(2);
    let first = timeline.measures()[0].id();
    let timeline = timeline
        .with_repeat_sections(&[RepeatSection {
            start: first,
            kind: RepeatSectionKind::Counted {
                end: first,
                times: RepeatCount::TWICE,
            },
        }])
        .unwrap();
    let ghost = |id, bar, beat| {
        guitar_note(
            id,
            number_at(bar, beat, 1),
            quarter(),
            tone((Step::E, Alteration::Natural, 4), 0)
                .with_articulation(Some(FrettedArticulation::Ghost)),
        )
    };
    let project = project(
        timeline,
        [guitar_part(&[
            (1, vec![ghost(1, 2, 0)]),
            (2, vec![ghost(2, 1, 1)]),
            (4, vec![ghost(3, 1, 0)]),
        ])],
    );
    let timeline = project.timeline();
    let order = checked_order(timeline).unwrap();
    let visits: Vec<_> = timeline.occurrences().collect();
    let score = project.score().unwrap();
    for (format, code) in [
        (Format::Midi, "ghostNotationOmitted"),
        (Format::MusicXml, "ghostPlaybackOmitted"),
    ] {
        let (_, issues) = checked(&project, format).unwrap();
        assert_eq!(codes(&issues), [(code, 3, Some(1), Some(1), Some(2))]);
        let mut budget = Budget {
            // Three Ghost marks, two repeat boundaries and the default tempo.
            marks: MAX_ITEMS - 6,
            ..Budget::default()
        };
        check_counts(score, timeline, &order, &visits, format, &mut budget).unwrap();
        assert_eq!(budget.marks, MAX_ITEMS);
        assert_eq!((budget.written_notes, budget.performed_notes), (3, 5));

        let mut budget = Budget {
            marks: MAX_ITEMS - 2,
            ..Budget::default()
        };
        let issue =
            check_counts(score, timeline, &order, &visits, format, &mut budget).unwrap_err();
        assert_eq!(
            codes(&[issue]),
            [("markLimit", 1, Some(1), Some(1), Some(4))]
        );
    }
}

#[test]
fn a_conflicting_fret_is_blocked_and_a_completely_silent_score_is_ineligible() {
    let invalid = guitar_note(
        1,
        number_at(2, 0, 1),
        quarter(),
        tone((Step::E, Alteration::Natural, 4), 1),
    );
    let invalid = project(
        common_bars(2),
        [guitar_part(&[(1, vec![]), (4, vec![invalid])])],
    );
    let silent = project(common_bars(2), [guitar_part(&[(1, vec![])])]);
    for format in [Format::Midi, Format::MusicXml] {
        assert_eq!(
            codes(&checked(&invalid, format).err().unwrap()),
            [("invalidStop", 1, Some(1), Some(2), Some(4))]
        );
        assert_eq!(
            codes(&checked(&silent, format).err().unwrap()),
            [("emptyScore", 1, None, None, None)]
        );
    }
}

#[test]
fn separate_written_and_performed_bar_caps_include_silence() {
    let sounding = || {
        guitar_note(
            1,
            number_at(1, 0, 1),
            quarter(),
            tone((Step::E, Alteration::Natural, 4), 0),
        )
    };
    // Keep measure IDs disjoint from the tone and the rest of the snapshot.
    let large = |count: u128| {
        Timeline::new(
            std::iter::once(1)
                .chain(10_000..10_000 + count - 1)
                .map(|id| {
                    Measure::with_time_signature(
                        MeasureId::new(id).unwrap(),
                        TimeSignature::COMMON_TIME,
                    )
                }),
        )
        .unwrap()
    };
    let at_cap = project(large(4_096), [guitar_part(&[(1, vec![sounding()])])]);
    assert_eq!(checked(&at_cap, Format::Midi).unwrap().0.order.len(), 4_096);
    let past_cap = project(large(4_097), [guitar_part(&[(1, vec![sounding()])])]);
    assert_eq!(
        checked(&past_cap, Format::Midi).err().unwrap()[0].code,
        "writtenBarLimit"
    );
    let linear = large(4_096);
    let first = linear.measures()[0].id();
    let repeated = linear
        .with_repeat_sections(&[RepeatSection {
            start: first,
            kind: RepeatSectionKind::Counted {
                end: first,
                times: RepeatCount::TWICE,
            },
        }])
        .unwrap();
    let past_form_cap = project(repeated, [guitar_part(&[(1, vec![sounding()])])]);
    assert_eq!(
        checked(&past_form_cap, Format::MusicXml).err().unwrap()[0].code,
        "performedBarLimit"
    );
}

#[test]
fn sparse_voice_and_silent_parts_have_exact_written_locations_and_duration() {
    let bass = part(
        20,
        InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
        &[(1, Vec::new())],
    );
    let first = guitar_note(
        1,
        number_at(3, 1, 1),
        quarter(),
        tone((Step::E, Alteration::Natural, 4), 0),
    );
    let note = first.notes()[0].id();
    let project = project(
        common_bars(8),
        [guitar_part(&[(1, Vec::new()), (4, vec![first])]), bass],
    );
    let (source, issues) = checked(&project, Format::Midi).unwrap();
    assert_eq!(source.sounding_parts, [true, false]);
    let location = source.note_location(note);
    assert_eq!(
        (location.part, location.bar, location.voice),
        (Some(1), Some(3), Some(4))
    );
    assert_eq!(source.part_label(0), "Guitar 1");
    assert_eq!(source.part_label(1), "Bass 2");
    assert!(issues.is_empty());
    assert_eq!(source.project.timeline().end().quarters(), ratio(32, 1));
    for format in [Format::Midi, Format::MusicXml] {
        let prepared = prepare(&project, session(), format).unwrap();
        assert_eq!(
            (
                prepared.parts,
                prepared.written_bars,
                prepared.performed_bars
            ),
            (2, 8, 8)
        );
        assert!(prepared.issues.is_empty());
    }
}

#[test]
fn midi_discloses_written_signs_once_with_the_first_actual_context() {
    let opening = number_at(1, 0, 1);
    let next_bar = number_at(2, 0, 1);
    let timeline = common_bars(3)
        .with_repeat_sections(&[RepeatSection {
            start: opening.measure(),
            kind: RepeatSectionKind::Counted {
                end: next_bar.measure(),
                times: RepeatCount::TWICE,
            },
        }])
        .unwrap();
    let guitar = guitar_part(&[
        (1, vec![]),
        (
            4,
            vec![guitar_note(
                1,
                number_at(1, 2, 1),
                quarter(),
                tone((Step::E, Alteration::Natural, 4), 0),
            )],
        ),
    ]);
    let staff = guitar.staves()[0]
        .clone()
        .with_clefs([ClefChange::new(next_bar, Clef::Alto)])
        .unwrap()
        .with_key_changes([
            KeyChange::new(opening.measure(), KeySignature::new(1).unwrap()),
            KeyChange::new(next_bar.measure(), KeySignature::new(-2).unwrap()),
        ])
        .unwrap()
        .with_dynamics([
            DynamicMark::voice(opening, VoiceNumber::new(4).unwrap(), Dynamic::Ff),
            DynamicMark::staff(number_at(1, 1, 1), Dynamic::P),
        ])
        .unwrap();
    let guitar = Part::new(guitar.id(), guitar.instrument().clone(), [staff]).unwrap();
    let bass = part(
        20,
        InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
        &[(1, vec![])],
    );
    let staff = bass.staves()[0]
        .clone()
        .with_clefs([ClefChange::new(opening, Clef::BassOctaveDown)])
        .unwrap()
        .with_dynamics([DynamicMark::staff(opening, Dynamic::F)])
        .unwrap();
    let bass = Part::new(bass.id(), bass.instrument().clone(), [staff]).unwrap();
    let project = project(timeline, [guitar, bass]);
    let midi = prepare(&project, session(), Format::Midi).unwrap();
    assert_eq!(midi.performed_bars, 5);
    assert_eq!(
        codes(&midi.issues),
        [
            ("midiClefOmitted", 2, Some(1), Some(2), None),
            ("midiDynamicOmitted", 3, Some(1), Some(1), Some(4)),
            ("midiKeyOmitted", 2, Some(1), Some(1), None),
        ],
    );
    assert!(midi.issues[1].message.contains("velocity of a new attack"));

    let xml = prepare(&project, session(), Format::MusicXml).unwrap();
    assert!(xml.issues.is_empty());
    let xml = std::str::from_utf8(&xml.bytes).unwrap();
    for written in [
        "<fifths>-2</fifths>",
        "<sign>C</sign><line>3</line>",
        "<dynamics><ff/></dynamics>",
    ] {
        assert!(
            xml.contains(written),
            "expected preserved notation {written}"
        );
    }
}

#[test]
fn imported_score_has_no_invented_omissions_and_metadata_values_never_reach_output() {
    let clean = import::parse_xml_or_mxl(
        "guitar.musicxml",
        include_bytes!("../../../../../tests/fixtures/import/guitar.musicxml"),
    )
    .prepare();
    assert!(clean.report.editable, "{:?}", clean.report.diagnostics);
    let clean = clean.project.expect("editable guitar exercise");
    assert!(clean.song_metadata().is_empty());
    let first = clean.timeline().measures()[0].id();
    let marked = Project::new(
        clean.id(),
        clean
            .timeline()
            .clone()
            .with_section_labels([(first, SectionLabel::new("LabelToken").unwrap())])
            .unwrap(),
        clean.score().cloned(),
    )
    .unwrap()
    .with_song_metadata(SongMetadata::new("TitleToken", "ArtistToken", "AuthorToken").unwrap());

    for format in [Format::Midi, Format::MusicXml] {
        let clean_file = prepare(&clean, session(), format).unwrap();
        let context_omissions = match format {
            Format::Midi => &[
                ("midiClefOmitted", 1, Some(1), Some(1), None),
                ("midiKeyOmitted", 1, Some(1), Some(1), None),
            ][..],
            Format::MusicXml => &[],
        };
        assert_eq!(codes(&clean_file.issues), context_omissions);
        let marked_file = prepare(&marked, session(), format).unwrap();
        assert_eq!(marked_file.bytes, clean_file.bytes);
        let mut expected = vec![("metadataOmitted", 3, None, None, None)];
        expected.extend_from_slice(context_omissions);
        expected.push(("sectionLabelsOmitted", 1, None, Some(1), None));
        assert_eq!(codes(&marked_file.issues), expected);
        let serialized = serde_json::to_string(&marked_file.issues).unwrap();
        assert!(!serialized.contains("Token"));
    }
}

#[test]
fn capos_and_written_technique_losses_are_format_specific() {
    let fretted = tone((Step::F, Alteration::Sharp, 4), 0).with_palm_mute(true);
    let first = guitar_note(1, number_at(2, 1, 1), quarter(), fretted);
    let project = project(
        common_bars(2),
        [part(
            10,
            InstrumentAssignment::standard_guitar(Capo::at_fret(2)).unwrap(),
            &[(1, vec![first])],
        )],
    );
    let (_, midi_issues) = checked(&project, Format::Midi).unwrap();
    assert_eq!(
        codes(&midi_issues),
        [("palmMute", 1, Some(1), Some(2), Some(1))]
    );
    assert!(midi_issues[0].message.contains("performed note lengths"));
    let (_, xml_issues) = checked(&project, Format::MusicXml).unwrap();
    assert_eq!(
        codes(&xml_issues),
        [
            ("capoOmitted", 1, Some(1), None, None),
            ("palmMute", 1, Some(1), Some(2), Some(1)),
        ]
    );
    assert!(xml_issues[1].message.contains("written Palm mute signs"));
}

#[test]
fn unsupported_strokes_bends_and_both_vibratos_report_all_families_once() {
    let open = tone((Step::E, Alteration::Natural, 4), 0);
    let bent = tone((Step::F, Alteration::Sharp, 4), 2)
        .with_bend(Some(FrettedBend::new(&[[0, 0], [100, 2]]).unwrap()));
    let positions = [
        open.with_articulation(Some(FrettedArticulation::Dead)),
        bent,
        open.with_vibrato(Some(FrettedVibrato::Slight)),
        open,
        open.with_vibrato(Some(FrettedVibrato::Wide)),
    ];
    let events = positions
        .into_iter()
        .enumerate()
        .map(|(index, note)| {
            let bar = if index < 4 { 1 } else { 2 };
            let event = guitar_note(
                index as u128 + 1,
                number_at(bar, (index % 4) as i64, 1),
                quarter(),
                note,
            );
            if index == 3 {
                event.with_tremolo_bar_vibrato(Some(FrettedVibrato::Wide))
            } else {
                event
            }
        })
        .collect();
    let project = project(common_bars(2), [guitar_part(&[(1, events)])]);
    for format in [Format::Midi, Format::MusicXml] {
        let issues = prepare(&project, session(), format).err().unwrap();
        assert_eq!(
            codes(&issues),
            [
                ("bend", 1, Some(1), Some(1), Some(1)),
                ("deadStroke", 1, Some(1), Some(1), Some(1)),
                ("noteVibrato", 2, Some(1), Some(1), Some(1)),
                ("tremoloBarVibrato", 1, Some(1), Some(1), Some(1)),
            ]
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn actual_imported_mixed_links_and_sibling_vibrato_keep_separate_blockers() {
    let samples: [(&str, &[u8], &[_]); 2] = [
        (
            "mixed-chain.gp",
            include_bytes!("../../../../../tests/fixtures/import/transitions/mixed-chain.gp"),
            &[
                ("hammerOn", 1, Some(1), Some(2), Some(1)),
                ("legatoSlide", 1, Some(1), Some(2), Some(1)),
                ("pullOff", 1, Some(1), Some(1), Some(1)),
                ("shiftSlide", 1, Some(1), Some(1), Some(1)),
            ],
        ),
        (
            "sibling-vibrato.gp",
            include_bytes!("../../../../../tests/fixtures/import/transitions/sibling-vibrato.gp"),
            &[
                ("noteVibrato", 1, Some(1), Some(1), Some(1)),
                ("shiftSlide", 1, Some(1), Some(1), Some(1)),
            ],
        ),
    ];
    for (name, bytes, expected) in samples {
        let imported = import::gp::parse_gp(name, bytes).prepare();
        assert!(
            imported.report.editable,
            "{:?}",
            imported.report.diagnostics
        );
        let project = imported.project.expect("editable original GP7 fixture");
        for format in [Format::Midi, Format::MusicXml] {
            let issues = prepare(&project, session(), format).err().unwrap();
            assert_eq!(codes(&issues), expected);
        }
    }
}

#[test]
fn linear_tempo_positions_are_exact_and_unshared_written_data_blocks() {
    let timeline = common_bars(2);
    let qpm = |rate| TempoMark::quarter(ratio(rate, 1)).unwrap();
    let changes = |last| {
        TempoMap::new([
            TempoChange::new(PerformancePosition::ORIGIN, qpm(120)),
            TempoChange::new(PerformancePosition::new(ratio(17, 4)), qpm(137)),
            TempoChange::new(PerformancePosition::new(last), qpm(140)),
        ])
        .unwrap()
    };
    let make = |timeline| {
        project(
            timeline,
            [guitar_part(&[(
                1,
                vec![guitar_note(
                    1,
                    number_at(1, 0, 1),
                    quarter(),
                    tone((Step::E, Alteration::Natural, 4), 0),
                )],
            )])],
        )
    };
    let linear = make(timeline.clone().with_tempo(changes(ratio(7, 1))));
    let (source, _) = checked(&linear, Format::MusicXml).unwrap();
    assert_eq!(
        source
            .tempos
            .iter()
            .map(|tempo| tempo.position())
            .collect::<Vec<_>>(),
        [number_at(1, 0, 1), number_at(2, 1, 4), number_at(2, 3, 1)]
    );
    let outside = make(timeline.clone().with_tempo(changes(ratio(8, 1))));
    assert_eq!(
        checked(&outside, Format::Midi).err().unwrap()[0].code,
        "tempoPosition"
    );
    let written = make(
        timeline
            .with_written_tempos([WrittenTempo::new(number_at(2, 1, 1), qpm(137))])
            .unwrap(),
    );
    assert_eq!(
        codes(&checked(&written, Format::Midi).err().unwrap()),
        [("writtenTempoUnsupported", 1, None, Some(2), None)]
    );
}

#[test]
fn approvals_require_objects_and_bounded_non_null_issue_locations() {
    #[derive(Deserialize)]
    #[serde(transparent)]
    struct Approval(#[serde(deserialize_with = "deserialize_review")] Review);

    let receipt = json!({
        "ticket": "c1".repeat(16), "folder":"previewExports", "fileName":"Exercise.mid",
        "bytes":120, "sha256":"af".repeat(32), "parts":2, "writtenBars":3, "performedBars":5,
        "issues":[{"code":"noteLoss","count":1,"message":"A written note is omitted.", "part":2, "bar":3,"voice":4}]
    });
    let read = |value: &Value| serde_json::from_value::<Approval>(value.clone());
    let parsed = read(&receipt).unwrap().0;
    assert_eq!(serde_json::to_value(parsed).unwrap(), receipt);
    assert!(read(&json!([])).is_err());
    assert!(serde_json::from_value::<Format>(json!({"midi": null})).is_err());

    let mut malformed = receipt.clone();
    malformed["issues"][0] = json!(["noteLoss", 1, "A written note is omitted.", 2, 3, 4]);
    assert!(read(&malformed).is_err());
    malformed = receipt.clone();
    malformed["issues"] = json!(vec![receipt["issues"][0].clone(); MAX_ISSUES + 1]);
    assert!(read(&malformed).is_err());
    for (field, value) in [
        ("count", json!(0)),
        ("part", json!(null)),
        ("bar", json!(4)),
        ("voice", json!(5)),
    ] {
        let mut malformed = receipt.clone();
        malformed["issues"][0][field] = value;
        assert!(read(&malformed).is_err(), "{field}");
    }
    for (field, value) in [
        ("ticket", json!("A0".repeat(16))),
        ("sha256", json!("")),
        ("bytes", json!(MAX_BYTES + 1)),
        ("folder", json!({"previewExports": null})),
        ("performedBars", json!(0)),
    ] {
        let mut malformed = receipt.clone();
        malformed[field] = value;
        assert!(read(&malformed).is_err(), "{field}");
    }
    let raw = serde_json::to_string(&receipt)
        .unwrap()
        .replace("\"bytes\":120", "\"bytes\":120,\"bytes\":120");
    assert!(serde_json::from_str::<Approval>(&raw).is_err());
}

#[test]
fn issue_grouping_counts_and_selects_the_earliest_written_bar() {
    let mut issues = Issues::default();
    for bar in [5, 2, 4, 3] {
        issues
            .add(
                "example",
                "Example loss.",
                Location {
                    bar: Some(bar),
                    ..Location::default()
                },
            )
            .unwrap();
    }
    assert_eq!(
        codes(&issues.finish()),
        [("example", 4, None, Some(2), None)]
    );
}
