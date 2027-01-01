use librecompose_project_core::{
    Alteration, Capo, Clef, ClefChange, Dynamic, DynamicMark, EventId, Fingering, Fret,
    FrettedArticulation, FrettedNote, InstrumentAssignment, KeyChange, KeySignature, LocalOffset,
    MeasurePosition, Note, NoteContent, NoteId, NoteValue, PartId, PerformancePosition, Project,
    ProjectId, Rational, RepeatCount, RepeatSection, Score, SessionId, SpelledPitch, Staff,
    StaffId, Step, StringNumber, TempoChange, TempoMap, TempoMark, Tie, Timeline, TupletRatio,
    Voice, VoiceNumber, WrittenValue,
};

use super::super::model::{Format, Prepared, prepare};
use super::*;

fn bar(number: u128) -> MeasureId {
    MeasureId::new(number).unwrap()
}

fn at(number: u128, numerator: i64, denominator: u64) -> MeasurePosition {
    let offset = LocalOffset::new(Rational::new(numerator, denominator).unwrap()).unwrap();
    MeasurePosition::new(bar(number), offset)
}

fn note_id(id: u128) -> NoteId {
    NoteId::new(id).unwrap()
}

fn tone(id: u128, step: Step, alter: Alteration, octave: i8, string: u8, fret: u8) -> Note {
    let sounding = SpelledPitch::new(step, alter, octave).unwrap();
    let stop = Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret));
    Note::new(
        note_id(id),
        NoteContent::Fretted(FrettedNote::new(sounding, stop)),
    )
}

fn quarter() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

fn voice(number: u8, events: impl IntoIterator<Item = Event>) -> Voice {
    Voice::new(VoiceNumber::new(number).unwrap(), events).unwrap()
}

fn single(id: u128, position: MeasurePosition, value: WrittenValue, note: Note) -> Event {
    Event::new(EventId::new(id).unwrap(), position, value, note).unwrap()
}

fn staff(number: u128, voices: impl IntoIterator<Item = Voice>) -> Staff {
    Staff::new(StaffId::new(number).unwrap(), voices).unwrap()
}

fn guitar(staff: Staff, capo: Capo) -> Part {
    let instrument = InstrumentAssignment::standard_guitar(capo).unwrap();
    Part::new(PartId::new(30).unwrap(), instrument, [staff]).unwrap()
}

fn project(timeline: Timeline, parts: impl IntoIterator<Item = Part>, ties: &[Tie]) -> Project {
    let score = Score::new(parts)
        .unwrap()
        .with_ties(ties.iter().copied())
        .unwrap();
    Project::new(ProjectId::new(1_000).unwrap(), timeline, Some(score)).unwrap()
}

fn timeline(meters: &[(u8, u8)]) -> Timeline {
    Timeline::new(meters.iter().enumerate().map(|(index, &(beats, unit))| {
        let meter = TimeSignature::new(beats, unit).unwrap();
        Measure::with_time_signature(bar(index as u128 + 1), meter)
    }))
    .unwrap()
}

fn export(project: &Project) -> Prepared {
    prepare(project, SessionId::new(1).unwrap(), Format::MusicXml).unwrap()
}

fn xml(export: &Prepared) -> &str {
    std::str::from_utf8(&export.bytes).unwrap()
}

#[test]
fn ghost_noteheads_follow_dots_and_time_modification_on_each_marked_chord_member() {
    let rhythmic_value =
        WrittenValue::with_tuplet(NoteValue::Eighth, 1, TupletRatio::TRIPLET).unwrap();
    for (first, second) in [(false, false), (true, false), (false, true), (true, true)] {
        let member = |note: Note, marked: bool| {
            let NoteContent::Fretted(fretted) = note.content() else {
                panic!("expected a fretted chord member");
            };
            Note::new(
                note.id(),
                NoteContent::Fretted(
                    fretted.with_articulation(marked.then_some(FrettedArticulation::Ghost)),
                ),
            )
        };
        let chord = Event::chord(
            EventId::new(1).unwrap(),
            at(1, 0, 1),
            rhythmic_value,
            [
                member(tone(1, Step::E, Alteration::Natural, 4, 1, 0), first),
                member(tone(2, Step::B, Alteration::Natural, 3, 2, 0), second),
            ],
        )
        .unwrap();
        let staff = staff(1, [voice(1, [chord])])
            .with_dynamics([DynamicMark::staff(at(1, 0, 1), Dynamic::Fff)])
            .unwrap();
        let prepared = export(&project(
            timeline(&[(4, 4)]),
            [guitar(staff, Capo::NONE)],
            &[],
        ));
        let body = xml(&prepared);
        assert!(body.contains("<divisions>2</divisions>"));
        assert!(body.contains("<octave-change>-1</octave-change>"));
        assert!(body.contains("<dynamics><fff/></dynamics>"));
        let notes: Vec<_> = body
            .split("<note>")
            .skip(1)
            .map(|note| note.split_once("</note>").unwrap().0)
            .collect();
        let rhythm = "<duration>1</duration><voice>1</voice><type>eighth</type><dot/><time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>";
        let mark = |marked| {
            if marked {
                "<notehead parentheses=\"yes\">normal</notehead>"
            } else {
                ""
            }
        };
        assert_eq!(
            notes,
            [
                format!(
                    "<pitch><step>E</step><alter>0</alter><octave>5</octave></pitch>{rhythm}{}<notations><technical><string>1</string><fret>0</fret></technical></notations>",
                    mark(first)
                ),
                format!(
                    "<chord/><pitch><step>B</step><alter>0</alter><octave>4</octave></pitch>{rhythm}{}<notations><technical><string>2</string><fret>0</fret></technical></notations>",
                    mark(second)
                ),
            ]
        );
        let count = u32::from(first) + u32::from(second);
        if count == 0 {
            assert!(prepared.issues.is_empty());
        } else {
            assert_eq!(prepared.issues.len(), 1);
            assert_eq!(
                serde_json::to_value(&prepared.issues[0]).unwrap(),
                serde_json::json!({
                    "code":"ghostPlaybackOmitted","count":count,"part":1,"bar":1,"voice":1,
                    "message":"MusicXML marks ghost notes with parentheses. The file omits their quieter playback."
                })
            );
        }
    }
}

#[test]
fn written_notation_keeps_slots_context_decimal_directions_and_chord_ties() {
    let eighth = WrittenValue::new(NoteValue::Eighth, 0).unwrap();
    let mark = TempoMark::new(eighth, Rational::new(1097, 4).unwrap()).unwrap();
    let interior = PerformancePosition::new(Rational::new(7, 2).unwrap());
    let downbeat = PerformancePosition::new(Rational::new(6, 1).unwrap());
    let timeline = timeline(&[(3, 4), (6, 8), (9, 8), (12, 8)]).with_tempo(
        TempoMap::new([
            TempoChange::new(PerformancePosition::ORIGIN, TempoMark::DEFAULT),
            TempoChange::new(interior, mark),
            TempoChange::new(
                downbeat,
                TempoMark::quarter(Rational::new(103, 1).unwrap()).unwrap(),
            ),
        ])
        .unwrap(),
    );

    let triplet = WrittenValue::with_tuplet(NoteValue::Eighth, 0, TupletRatio::TRIPLET).unwrap();
    let rest = Event::rest(EventId::new(40).unwrap(), at(1, 1, 3), triplet).unwrap();
    let dotted = WrittenValue::new(NoteValue::Quarter, 2).unwrap();
    let flat = |id| tone(id, Step::G, Alteration::Flat, 4, 1, 0);
    let chord = Event::chord(
        EventId::new(41).unwrap(),
        at(1, 5, 4),
        dotted,
        [tone(50, Step::D, Alteration::Flat, 4, 2, 0), flat(51)],
    )
    .unwrap();
    let melody = voice(
        1,
        [
            rest,
            chord,
            single(42, at(2, 0, 1), quarter(), flat(52)),
            single(43, at(2, 1, 1), quarter(), flat(53)),
        ],
    );
    let lower = voice(
        4,
        [single(
            44,
            at(2, 0, 1),
            quarter(),
            tone(54, Step::A, Alteration::Natural, 3, 3, 0),
        )],
    );
    let guitar_staff = staff(20, [lower, melody])
        .with_dynamics([
            DynamicMark::staff(at(1, 0, 1), Dynamic::Mf),
            DynamicMark::voice(at(1, 1, 3), VoiceNumber::new(1).unwrap(), Dynamic::P),
        ])
        .unwrap()
        .with_key_changes([
            KeyChange::new(bar(1), KeySignature::new(2).unwrap()),
            KeyChange::new(bar(2), KeySignature::new(-4).unwrap()),
        ])
        .unwrap()
        .with_clefs([ClefChange::new(at(2, 0, 1), Clef::Alto)])
        .unwrap();
    let bass = Part::new(
        PartId::new(31).unwrap(),
        InstrumentAssignment::standard_bass(Capo::NONE).unwrap(),
        [staff(21, [voice(1, [])])],
    )
    .unwrap();
    let project = project(
        timeline,
        [guitar(guitar_staff, Capo::at_fret(2)), bass],
        &[
            Tie::new(note_id(51), note_id(52)),
            Tie::new(note_id(52), note_id(53)),
        ],
    );

    let export = export(&project);
    let body = xml(&export);
    assert_eq!(
        (export.parts, export.written_bars, export.performed_bars),
        (2, 4, 4)
    );
    assert!(body.contains("<score-part id=\"P1\"><part-name>Guitar 1</part-name>"));
    assert!(body.contains("<score-part id=\"P2\"><part-name>Bass 2</part-name>"));
    assert_eq!(body.matches("<divisions>12</divisions>").count(), 2);
    for meter in [
        "<beats>3</beats><beat-type>4",
        "<beats>6</beats><beat-type>8",
        "<beats>9</beats><beat-type>8",
        "<beats>12</beats><beat-type>8",
    ] {
        assert_eq!(body.matches(meter).count(), 2);
    }
    assert!(body.contains("<key><fifths>-4</fifths></key>"));
    assert!(body.contains("<clef><sign>C</sign><line>3</line></clef>"));
    assert!(body.contains("<clef><sign>F</sign><line>4</line><clef-octave-change>-1"));
    assert_eq!(body.matches("<octave-change>-1</octave-change>").count(), 2);
    assert!(
        !["staff-tuning", "staff-lines", "<capo", "<!DOCTYPE"]
            .iter()
            .any(|tag| body.contains(tag))
    );

    assert!(body.contains("<forward><duration>4</duration><voice>1</voice></forward>"));
    assert!(body.contains("<rest/><duration>4</duration><voice>1</voice><type>eighth</type><time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes>"));
    assert!(
        body.contains("<duration>21</duration><voice>1</voice><type>quarter</type><dot/><dot/>")
    );
    assert!(body.contains("<backup><duration>36</duration></backup>\n<forward><duration>36</duration><voice>4</voice></forward>"));
    assert!(
        body.contains(
            "<dynamics><p/></dynamics></direction-type><offset>4</offset><voice>1</voice>"
        )
    );
    assert!(body.contains("<per-minute>137.125</per-minute></metronome></direction-type><offset sound=\"yes\">6</offset><sound tempo=\"137.125\"/>"));
    assert!(body.contains(
        "<per-minute>103</per-minute></metronome></direction-type><sound tempo=\"103\"/>"
    ));
    assert_eq!(body.matches("<metronome>").count(), 3);

    assert!(body.contains("<chord/><pitch><step>G</step><alter>-1</alter><octave>5</octave></pitch><duration>21</duration><tie type=\"start\"/>"));
    assert!(body.contains("<technical><string>1</string><fret>0</fret></technical>"));
    assert!(body.contains("<tie type=\"stop\"/><tie type=\"start\"/>"));
    assert!(body.contains("<tied type=\"stop\"/><tied type=\"start\"/>"));
    assert_eq!(body.matches("<rest/>").count(), 1);
    assert_eq!(body.matches("<note>").count(), 6);

    let capo = export
        .issues
        .iter()
        .find(|issue| issue.code == "capoOmitted")
        .unwrap();
    assert_eq!(
        (capo.count, capo.part, capo.bar, capo.voice),
        (1, Some(1), None, None)
    );

    let normalization = export
        .issues
        .iter()
        .find(|issue| issue.code == "musicXmlTempoBeatNormalized")
        .unwrap();
    assert_eq!(
        (
            normalization.count,
            normalization.part,
            normalization.bar,
            normalization.voice
        ),
        (1, Some(1), Some(2), None)
    );
}

fn repeat_control() -> Timeline {
    timeline(&[(4, 4); 8])
        .with_repeat_sections(&[
            RepeatSection {
                start: bar(1),
                kind: RepeatSectionKind::Counted {
                    end: bar(2),
                    times: RepeatCount::new(3).unwrap(),
                },
            },
            RepeatSection {
                start: bar(3),
                kind: RepeatSectionKind::Alternate {
                    first: bar(4),
                    second: bar(6),
                    last: bar(7),
                },
            },
        ])
        .unwrap()
}

fn high_e(id: u128) -> Note {
    tone(id, Step::E, Alteration::Natural, 4, 1, 0)
}

#[test]
fn complete_repeat_barlines_keep_written_measures_and_play_counts() {
    let playing = staff(
        20,
        [voice(1, [single(40, at(1, 0, 1), quarter(), high_e(50))])],
    );
    let project = project(repeat_control(), [guitar(playing, Capo::NONE)], &[]);
    let export = export(&project);
    let body = xml(&export);
    assert_eq!((export.written_bars, export.performed_bars), (8, 13));
    assert_eq!(body.matches("<measure number=").count(), 8);
    assert_eq!(
        body.matches("<barline location=\"left\"><repeat direction=\"forward\"/>")
            .count(),
        2
    );
    assert!(
        body.contains("<barline location=\"right\"><repeat direction=\"backward\" times=\"3\"/>")
    );
    assert!(body.contains(
        "<measure number=\"4\">\n<barline location=\"left\"><ending number=\"1\" type=\"start\"/>"
    ));
    assert!(body.contains("<ending number=\"1\" type=\"stop\"/><repeat direction=\"backward\"/></barline>\n</measure>\n<measure number=\"6\">\n<barline location=\"left\"><ending number=\"2\" type=\"start\"/>"));
    assert!(body.contains(
        "<ending number=\"2\" type=\"discontinue\"/></barline>\n</measure>\n<measure number=\"8\">"
    ));
}

fn blocked(project: &Project) -> Issue {
    let Err(mut issues) = prepare(project, SessionId::new(1).unwrap(), Format::MusicXml) else {
        panic!("this control must block");
    };
    assert_eq!(issues.len(), 1);
    issues.pop().unwrap()
}

#[test]
fn rejects_a_tie_into_only_the_first_ending() {
    let playing = staff(
        20,
        [voice(
            1,
            [
                single(40, at(3, 3, 1), quarter(), high_e(50)),
                single(41, at(4, 0, 1), quarter(), high_e(51)),
            ],
        )],
    );
    let project = project(
        repeat_control(),
        [guitar(playing, Capo::NONE)],
        &[Tie::new(note_id(50), note_id(51))],
    );
    let issue = blocked(&project);
    assert_eq!(
        (issue.code.as_str(), issue.part, issue.bar, issue.voice),
        ("musicXmlTieUnsupported", Some(1), Some(3), Some(1))
    );
}

#[test]
fn rejects_a_tie_that_changes_stop_or_spelling() {
    for different in [
        tone(51, Step::E, Alteration::Natural, 4, 2, 5),
        tone(51, Step::F, Alteration::Flat, 4, 1, 0),
    ] {
        let playing = staff(
            20,
            [voice(
                1,
                [
                    single(40, at(1, 0, 1), quarter(), high_e(50)),
                    single(41, at(1, 1, 1), quarter(), different),
                ],
            )],
        );
        let project = project(
            timeline(&[(4, 4)]),
            [guitar(playing, Capo::NONE)],
            &[Tie::new(note_id(50), note_id(51))],
        );
        assert_eq!(blocked(&project).code, "musicXmlTieUnsupported");
    }
}

#[test]
fn rejects_an_ambiguous_sound_tie_in_a_chord_unison() {
    let chord = Event::chord(
        EventId::new(40).unwrap(),
        at(1, 0, 1),
        quarter(),
        [high_e(50), tone(51, Step::E, Alteration::Natural, 4, 2, 5)],
    )
    .unwrap();
    let playing = staff(
        20,
        [voice(
            1,
            [chord, single(41, at(1, 1, 1), quarter(), high_e(52))],
        )],
    );
    let project = project(
        timeline(&[(4, 4)]),
        [guitar(playing, Capo::NONE)],
        &[Tie::new(note_id(50), note_id(52))],
    );

    let issue = blocked(&project);
    assert_eq!(
        (issue.code.as_str(), issue.part, issue.bar, issue.voice),
        ("musicXmlTieUnison", Some(1), Some(1), Some(1))
    );
}

#[test]
fn exact_xml_grid_accepts_its_maximum_but_refuses_a_larger_denominator() {
    let example = |denominator| {
        let playing = staff(
            20,
            [voice(
                1,
                [single(40, at(1, 1, denominator), quarter(), high_e(50))],
            )],
        );
        project(timeline(&[(4, 4)]), [guitar(playing, Capo::NONE)], &[])
    };

    let on_limit = export(&example(16_383));
    let body = xml(&on_limit);
    assert!(body.contains("<divisions>16383</divisions>"));
    assert!(body.contains("<forward><duration>1</duration><voice>1</voice></forward>"));
    assert!(body.contains("<forward><duration>49148</duration><voice>1</voice></forward>"));
    let issue = blocked(&example(16_384));
    assert_eq!(
        (issue.code.as_str(), issue.part, issue.bar, issue.voice),
        ("exactTiming", Some(1), Some(1), Some(1))
    );
}

#[test]
fn exact_decimal_tempo_has_no_exponent_or_rounding() {
    let rate = |numerator, denominator| Rational::new(numerator, denominator).unwrap();
    assert_eq!(
        directions::decimal(rate(1, 1_000_000)).as_deref(),
        Some("0.000001")
    );
    assert_eq!(
        directions::decimal(rate(999_999, 1_000_000)).as_deref(),
        Some("0.999999")
    );
    assert_eq!(
        directions::decimal(rate(i64::MAX, 1)).as_deref(),
        Some("9223372036854775807")
    );
    assert_eq!(directions::decimal(rate(120, 1)).as_deref(), Some("120"));
    assert_eq!(directions::decimal(rate(1, 3)), None);
    assert_eq!(directions::decimal(rate(1, 2_000_000)), None);
    assert_eq!(directions::decimal(rate(0, 1)), None);
}

#[test]
fn readback_rejects_truncation_wrong_order_wrong_counts_and_external_markup() {
    let playing = staff(
        20,
        [voice(1, [single(40, at(1, 0, 1), quarter(), high_e(50))])],
    );
    let project = project(timeline(&[(4, 4); 2]), [guitar(playing, Capo::NONE)], &[]);
    let export = export(&project);
    assert!(verify::structure(&export.bytes, 1, 2).is_ok());
    assert!(verify::structure(&export.bytes[..export.bytes.len() - 10], 1, 2).is_err());
    assert!(verify::structure(&export.bytes, 1, 1).is_err());
    assert!(verify::structure(&export.bytes, 2, 2).is_err());

    let body = xml(&export);
    for malformed in [
        body.replace("number=\"2\"", "number=\"1\""),
        body.replacen("<part id=\"P1\">", "<part id=\"P2\">", 1),
        body.replacen(
            "<score-partwise",
            "<!DOCTYPE score-partwise><score-partwise",
            1,
        ),
        body.replacen(
            "<divisions>1</divisions>",
            "<divisions>&external;</divisions>",
            1,
        ),
        body.replacen("</part-list>", "</parts>", 1),
    ] {
        assert!(verify::structure(malformed.as_bytes(), 1, 2).is_err());
    }
}
