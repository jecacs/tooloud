//! Clefs, written keys, dynamics and tempo marks keep the order of time, one
//! of a kind at each place.

use super::*;

/// A clarinet staff of two voices and a drum staff over four bars, with
/// the given markings on the clarinet staff.
fn band(reed: Markings) -> Project {
    let empty = |number| voice(number, vec![], vec![]);
    let clarinet = Part::new(
        part_id(CLARINET),
        InstrumentAssignment::b_flat_clarinet(),
        [staff(REED, vec![empty(1), empty(2)], reed)],
    )
    .unwrap();
    let drums = Part::new(
        part_id(DRUMS),
        drum_kit(),
        [staff(KIT, vec![empty(1)], Markings::default())],
    )
    .unwrap();
    let timeline = Timeline::new(plain_bars(4)).unwrap();
    project(timeline, vec![clarinet, drums], vec![])
}

/// Markings in bars 2 and 4. The clarinet reads a whole tone above its
/// sound, so two sharps on paper are C major in concert.
fn reed() -> Markings {
    Markings {
        clefs: vec![
            ClefChange::new(at(2, 0, 1), Clef::Treble),
            ClefChange::new(at(4, 0, 1), Clef::Alto),
        ],
        keys: vec![
            KeyChange::new(bar(2), key(2)),
            KeyChange::new(bar(4), key(3)),
        ],
        dynamics: vec![
            DynamicMark::staff(at(2, 0, 1), Dynamic::P),
            DynamicMark::voice(at(2, 0, 1), voice_number(2), Dynamic::F),
            DynamicMark::staff(at(4, 0, 1), Dynamic::Mf),
        ],
    }
}

fn set_clef(staff: u128, position: MeasurePosition, clef: Clef) -> Command {
    Command::SetClef {
        staff: staff_id(staff),
        position,
        clef,
    }
}

fn remove_clef(staff: u128, position: MeasurePosition) -> Command {
    Command::RemoveClef {
        staff: staff_id(staff),
        position,
    }
}

fn set_key(staff: u128, measure: u128, fifths: i8) -> Command {
    Command::SetWrittenKey {
        staff: staff_id(staff),
        measure: bar(measure),
        key: key(fifths),
    }
}

fn remove_key(staff: u128, measure: u128) -> Command {
    Command::RemoveWrittenKey {
        staff: staff_id(staff),
        measure: bar(measure),
    }
}

fn set_dynamic(
    staff: u128,
    position: MeasurePosition,
    voice: Option<u8>,
    dynamic: Dynamic,
) -> Command {
    Command::SetDynamic {
        staff: staff_id(staff),
        position,
        voice: voice.map(voice_number),
        dynamic,
    }
}

fn remove_dynamic(staff: u128, position: MeasurePosition, voice: Option<u8>) -> Command {
    Command::RemoveDynamic {
        staff: staff_id(staff),
        position,
        voice: voice.map(voice_number),
    }
}

fn tempo_mark(per_minute: i64) -> TempoMark {
    TempoMark::quarter(r(per_minute, 1)).unwrap()
}

fn set_tempo_mark(position: MeasurePosition, per_minute: i64) -> Command {
    Command::SetWrittenTempo {
        position,
        mark: tempo_mark(per_minute),
    }
}

fn invalid(error: StructureError) -> Rejection {
    Rejection::InvalidMarking(Box::new(error))
}

#[test]
fn a_marking_replaces_the_one_at_its_own_place() {
    let committed = commit(
        &band(reed()),
        vec![
            set_clef(REED, at(2, 0, 1), Clef::Tenor),
            set_key(REED, 2, -1),
            set_dynamic(REED, at(2, 0, 1), None, Dynamic::Pp),
        ],
    );
    let expected = Markings {
        clefs: vec![
            ClefChange::new(at(2, 0, 1), Clef::Tenor),
            ClefChange::new(at(4, 0, 1), Clef::Alto),
        ],
        keys: vec![
            KeyChange::new(bar(2), key(-1)),
            KeyChange::new(bar(4), key(3)),
        ],
        dynamics: vec![
            DynamicMark::staff(at(2, 0, 1), Dynamic::Pp),
            DynamicMark::voice(at(2, 0, 1), voice_number(2), Dynamic::F),
            DynamicMark::staff(at(4, 0, 1), Dynamic::Mf),
        ],
    };
    assert_eq!(committed.after, band(expected));
    assert_eq!(
        committed.results,
        [
            CommandResult::ClefSet {
                staff: staff_id(REED),
                position: at(2, 0, 1),
            },
            CommandResult::WrittenKeySet {
                staff: staff_id(REED),
                measure: bar(2),
            },
            CommandResult::DynamicSet {
                staff: staff_id(REED),
                position: at(2, 0, 1),
                voice: None,
            },
        ]
    );
    assert_eq!(committed.region, []);
    assert_eq!(committed.placement, []);

    // The dynamic of the second voice has a place of its own beside the
    // one of the whole staff.
    let committed = commit(
        &band(reed()),
        vec![set_dynamic(REED, at(2, 0, 1), Some(2), Dynamic::Fff)],
    );
    let mut expected = reed();
    expected.dynamics[1] = DynamicMark::voice(at(2, 0, 1), voice_number(2), Dynamic::Fff);
    assert_eq!(committed.after, band(expected));
}

#[test]
fn markings_entered_in_any_order_line_up_in_time() {
    let committed = commit(
        &band(reed()),
        vec![
            set_clef(REED, at(3, 2, 1), Clef::Bass),
            set_clef(REED, at(1, 0, 1), Clef::TrebleOctaveDown),
            set_clef(REED, at(4, 1, 1), Clef::Treble),
            set_clef(REED, at(2, 3, 2), Clef::Tenor),
            set_key(REED, 3, 0),
            set_key(REED, 1, -2),
            set_dynamic(REED, at(4, 3, 1), None, Dynamic::Fff),
            set_dynamic(REED, at(2, 0, 1), Some(1), Dynamic::Ppp),
            set_dynamic(REED, at(3, 0, 1), Some(1), Dynamic::Ff),
            set_dynamic(REED, at(1, 2, 1), None, Dynamic::Mp),
        ],
    );
    let one = voice_number(1);
    let two = voice_number(2);
    let expected = Markings {
        clefs: vec![
            ClefChange::new(at(1, 0, 1), Clef::TrebleOctaveDown),
            ClefChange::new(at(2, 0, 1), Clef::Treble),
            ClefChange::new(at(2, 3, 2), Clef::Tenor),
            ClefChange::new(at(3, 2, 1), Clef::Bass),
            ClefChange::new(at(4, 0, 1), Clef::Alto),
            ClefChange::new(at(4, 1, 1), Clef::Treble),
        ],
        keys: vec![
            KeyChange::new(bar(1), key(-2)),
            KeyChange::new(bar(2), key(2)),
            KeyChange::new(bar(3), key(0)),
            KeyChange::new(bar(4), key(3)),
        ],
        dynamics: vec![
            DynamicMark::staff(at(1, 2, 1), Dynamic::Mp),
            DynamicMark::staff(at(2, 0, 1), Dynamic::P),
            DynamicMark::voice(at(2, 0, 1), one, Dynamic::Ppp),
            DynamicMark::voice(at(2, 0, 1), two, Dynamic::F),
            DynamicMark::voice(at(3, 0, 1), one, Dynamic::Ff),
            DynamicMark::staff(at(4, 0, 1), Dynamic::Mf),
            DynamicMark::staff(at(4, 3, 1), Dynamic::Fff),
        ],
    };
    assert_eq!(committed.after, band(expected));

    // What a player reads along the way.
    let after = &committed.after;
    let staff = staff_id(REED);
    assert_eq!(after.clef_at(staff, at(2, 1, 1)), Some(Clef::Treble));
    assert_eq!(after.clef_at(staff, at(3, 1, 1)), Some(Clef::Tenor));
    // No sharp or flat on paper is B flat major in concert.
    assert_eq!(after.concert_key_at(staff, bar(3)), Some(key(-2)));
    let heard = |voice, position| after.dynamic_at(slot(REED, voice), position);
    assert_eq!(heard(1, at(2, 1, 1)), Some(Dynamic::Ppp));
    assert_eq!(heard(2, at(2, 1, 1)), Some(Dynamic::F));
    assert_eq!(heard(1, at(4, 0, 1)), Some(Dynamic::Mf));
}

#[test]
fn a_removed_marking_leaves_its_neighbours() {
    let committed = commit(
        &band(reed()),
        vec![
            remove_clef(REED, at(2, 0, 1)),
            remove_key(REED, 4),
            remove_dynamic(REED, at(2, 0, 1), Some(2)),
        ],
    );
    let expected = Markings {
        clefs: vec![ClefChange::new(at(4, 0, 1), Clef::Alto)],
        keys: vec![KeyChange::new(bar(2), key(2))],
        dynamics: vec![
            DynamicMark::staff(at(2, 0, 1), Dynamic::P),
            DynamicMark::staff(at(4, 0, 1), Dynamic::Mf),
        ],
    };
    assert_eq!(committed.after, band(expected));
    assert_eq!(
        committed.results,
        [
            CommandResult::ClefRemoved {
                staff: staff_id(REED),
                position: at(2, 0, 1),
            },
            CommandResult::WrittenKeyRemoved {
                staff: staff_id(REED),
                measure: bar(4),
            },
            CommandResult::DynamicRemoved {
                staff: staff_id(REED),
                position: at(2, 0, 1),
                voice: Some(voice_number(2)),
            },
        ]
    );
}

#[test]
fn only_a_marking_that_is_there_can_be_removed() {
    let band = band(reed());
    let missing = [
        // The clef of bar 2 still applies on its second beat, but it was
        // set on the first.
        remove_clef(REED, at(2, 1, 1)),
        remove_clef(KIT, at(2, 0, 1)),
        remove_key(REED, 3),
        // The staff and the second voice have a dynamic here, and the
        // first voice has none.
        remove_dynamic(REED, at(2, 0, 1), Some(1)),
        remove_dynamic(REED, at(4, 0, 1), Some(2)),
        remove_dynamic(REED, at(4, 1, 1), None),
        Command::RemoveWrittenTempo {
            position: at(1, 0, 1),
        },
    ];
    for command in missing {
        refused(&band, vec![command], 0, Rejection::MissingMarking);
    }
}

#[test]
fn a_staff_takes_only_markings_of_its_instrument() {
    let band = band(reed());
    let wrong_clef = |part, staff, clef| {
        invalid(StructureError::ClefOnWrongInstrument {
            part: part_id(part),
            staff: staff_id(staff),
            clef,
        })
    };
    refused(
        &band,
        vec![set_clef(REED, at(1, 0, 1), Clef::Percussion)],
        0,
        wrong_clef(CLARINET, REED, Clef::Percussion),
    );
    refused(
        &band,
        vec![set_clef(KIT, at(1, 0, 1), Clef::Treble)],
        0,
        wrong_clef(DRUMS, KIT, Clef::Treble),
    );
    // Drums have no key, not even one without sharps and flats.
    refused(
        &band,
        vec![set_key(KIT, 1, 0)],
        0,
        invalid(StructureError::KeySignatureOnPercussion {
            part: part_id(DRUMS),
            staff: staff_id(KIT),
        }),
    );

    let committed = commit(
        &band,
        vec![
            set_clef(KIT, at(1, 0, 1), Clef::Percussion),
            set_dynamic(KIT, at(1, 0, 1), Some(1), Dynamic::F),
        ],
    );
    let drums = &committed.after.score().unwrap().parts()[1].staves()[0];
    assert_eq!(
        drums.clefs(),
        [ClefChange::new(at(1, 0, 1), Clef::Percussion)]
    );
    assert_eq!(
        drums.dynamics(),
        [DynamicMark::voice(at(1, 0, 1), voice_number(1), Dynamic::F)]
    );
}

#[test]
fn a_written_key_needs_a_concert_key() {
    let band = band(reed());
    // The clarinet sounds two flats further than it reads. Five flats on
    // paper are seven in concert. Six would be eight.
    let committed = commit(&band, vec![set_key(REED, 1, -5)]);
    assert_eq!(
        committed.after.concert_key_at(staff_id(REED), bar(1)),
        Some(key(-7))
    );
    for written in [-6, -7] {
        refused(
            &band,
            vec![set_key(REED, 1, written)],
            0,
            invalid(StructureError::UnrepresentableConcertKey {
                part: part_id(CLARINET),
                staff: staff_id(REED),
                measure: bar(1),
                written: key(written),
            }),
        );
    }
}

#[test]
fn a_marking_lies_before_the_end_of_its_bar() {
    let band = band(reed());
    // The bar line at beat four belongs to the next bar.
    for position in [at(3, 4, 1), at(3, 5, 1)] {
        for command in [
            set_clef(REED, position, Clef::Bass),
            set_dynamic(REED, position, None, Dynamic::F),
            set_tempo_mark(position, 96),
        ] {
            refused(
                &band,
                vec![command],
                0,
                invalid(StructureError::MarkingOutOfMeasure {
                    position,
                    measure_length: quarters(4),
                }),
            );
        }
    }
    commit(
        &band,
        vec![
            set_clef(REED, at(3, 31, 8), Clef::Bass),
            set_dynamic(REED, at(3, 31, 8), None, Dynamic::F),
            set_tempo_mark(at(3, 31, 8), 96),
        ],
    );
}

#[test]
fn a_marking_names_a_bar_a_staff_and_a_voice_of_the_project() {
    let band = band(reed());
    let plain = RepeatMarker::new(bar(9), BarlineStart::Normal, BarlineEnd::Normal, None);
    for command in [
        set_clef(REED, at(9, 0, 1), Clef::Bass),
        set_key(REED, 9, 0),
        set_dynamic(REED, at(9, 0, 1), None, Dynamic::F),
        set_tempo_mark(at(9, 0, 1), 96),
        Command::SetRepeatMarkers { marker: plain },
    ] {
        refused(&band, vec![command], 0, Rejection::UnknownMeasure(bar(9)));
    }
    for command in [
        set_clef(TREBLE, at(1, 0, 1), Clef::Bass),
        remove_clef(TREBLE, at(2, 0, 1)),
        set_key(TREBLE, 1, 0),
        remove_key(TREBLE, 2),
        set_dynamic(TREBLE, at(1, 0, 1), None, Dynamic::F),
        remove_dynamic(TREBLE, at(2, 0, 1), None),
    ] {
        let unknown = Rejection::UnknownStaff(staff_id(TREBLE));
        refused(&band, vec![command], 0, unknown);
    }
    // The clarinet staff has voices 1 and 2.
    refused(
        &band,
        vec![set_dynamic(REED, at(1, 0, 1), Some(3), Dynamic::F)],
        0,
        invalid(StructureError::UnknownDynamicVoice {
            staff: staff_id(REED),
            voice: voice_number(3),
        }),
    );
}

#[test]
fn tempo_marks_and_repeat_signs_replace_their_like_and_keep_time_order() {
    let mark = |position, per_minute| WrittenTempo::new(position, tempo_mark(per_minute));
    let sign = |measure| {
        RepeatMarker::new(
            bar(measure),
            BarlineStart::RepeatStart,
            BarlineEnd::Normal,
            None,
        )
    };
    let set_sign = |marker| Command::SetRepeatMarkers { marker };
    let start = commit(
        &band(Markings::default()),
        vec![
            set_tempo_mark(at(3, 0, 1), 90),
            set_tempo_mark(at(1, 0, 1), 120),
            set_sign(sign(3)),
            set_sign(sign(1)),
        ],
    )
    .after;
    let timeline = start.timeline();
    assert_eq!(
        timeline.written_tempos(),
        [mark(at(1, 0, 1), 120), mark(at(3, 0, 1), 90)]
    );
    assert_eq!(timeline.repeat_markers(), [sign(1), sign(3)]);

    let twice = RepeatMarker::new(
        bar(3),
        BarlineStart::RepeatStart,
        BarlineEnd::RepeatEnd {
            times: RepeatCount::TWICE,
        },
        None,
    );
    let plain = RepeatMarker::new(bar(1), BarlineStart::Normal, BarlineEnd::Normal, None);
    let committed = commit(
        &start,
        vec![
            set_tempo_mark(at(3, 0, 1), 72),
            set_tempo_mark(at(1, 2, 1), 100),
            Command::RemoveWrittenTempo {
                position: at(1, 0, 1),
            },
            set_sign(twice.clone()),
            // A plain bar line clears the sign of bar 1.
            set_sign(plain),
        ],
    );
    let timeline = committed.after.timeline();
    assert_eq!(
        timeline.written_tempos(),
        [mark(at(1, 2, 1), 100), mark(at(3, 0, 1), 72)]
    );
    assert_eq!(timeline.repeat_markers(), [twice]);
    assert_eq!(
        committed.results,
        [
            CommandResult::WrittenTempoSet {
                position: at(3, 0, 1),
            },
            CommandResult::WrittenTempoSet {
                position: at(1, 2, 1),
            },
            CommandResult::WrittenTempoRemoved {
                position: at(1, 0, 1),
            },
            CommandResult::RepeatMarkersSet { measure: bar(3) },
            CommandResult::RepeatMarkersSet { measure: bar(1) },
        ]
    );
    // Signs and marks are written on the grid. The order in which the
    // bars play and the tempo they play at stay as they were.
    assert_eq!(committed.region, []);
    assert_eq!(committed.placement, []);
}

#[test]
fn a_marking_edit_depends_on_its_staff_and_not_on_the_notes() {
    let band = band(reed());
    let edits = [
        set_clef(REED, at(1, 0, 1), Clef::Bass),
        remove_clef(REED, at(2, 0, 1)),
        set_key(REED, 1, 0),
        remove_key(REED, 2),
        set_dynamic(REED, at(1, 0, 1), None, Dynamic::F),
        remove_dynamic(REED, at(2, 0, 1), None),
    ];
    for marking in edits {
        let (reads, writes) = facts(&band, vec![marking.clone()]);
        let staff = Dependency::StaffMarkings(staff_id(REED));
        assert_eq!(
            reads,
            HashSet::from([
                staff,
                Dependency::Instrument(part_id(CLARINET)),
                Dependency::Grid,
                Dependency::Form,
            ]),
            "{marking:?}"
        );
        assert_eq!(writes, HashSet::from([staff]), "{marking:?}");

        // Notes on the staff and markings on another leave it fresh. A
        // marking on the same staff does not.
        let mut service = open(&band);
        let proposal = proposed(&accept(&mut service, 1, propose(vec![marking])));
        let note = Command::InsertNote {
            voice: slot(REED, 1),
            position: at(1, 0, 1),
            value: written(NoteValue::Whole),
            input: NoteInput::Pitched {
                written: pitch(Step::D, 5),
            },
        };
        let drums = set_dynamic(KIT, at(1, 0, 1), None, Dynamic::F);
        accept(&mut service, 2, edit(vec![note, drums]));
        assert_eq!(service.changed(proposal), Ok(vec![]));
        let same_staff = set_dynamic(REED, at(4, 3, 1), None, Dynamic::Ff);
        accept(&mut service, 3, edit(vec![same_staff]));
        assert_eq!(
            approve(&mut service, 4, proposal),
            Err(CommandError::StaleProposal {
                proposal,
                changed: vec![staff],
            })
        );
    }
}

/// The places of 4,096 markings: 1,024 in each of four bars.
fn dense_places() -> impl Iterator<Item = MeasurePosition> {
    (1..=4).flat_map(|measure| (0..1_024).map(move |step| at(measure, step, 256)))
}

#[test]
fn a_full_staff_replaces_dynamics_but_takes_no_more() {
    // At each of the 4,096 places one mark for the staff, two for its voices
    // and, half a step later, one more for the staff.
    let marks = dense_places().flat_map(|place| {
        let later = place.offset().value().checked_add(r(1, 512)).unwrap();
        let later = MeasurePosition::new(place.measure(), LocalOffset::new(later).unwrap());
        [
            DynamicMark::staff(place, Dynamic::P),
            DynamicMark::voice(place, voice_number(1), Dynamic::P),
            DynamicMark::voice(place, voice_number(2), Dynamic::P),
            DynamicMark::staff(later, Dynamic::P),
        ]
    });
    let full = band(Markings {
        dynamics: marks.collect(),
        ..Markings::default()
    });
    refused(
        &full,
        vec![set_dynamic(REED, at(1, 1, 1_024), None, Dynamic::F)],
        0,
        invalid(StructureError::TooManyDynamics(staff_id(REED))),
    );
    let first = at(1, 0, 1);
    let replaced = set_dynamic(REED, first, Some(2), Dynamic::F);
    let committed = commit(&full, vec![replaced]);
    let dynamics = committed.after.score().unwrap().parts()[0].staves()[0].dynamics();
    assert_eq!(dynamics.len(), 16_384);
    assert_eq!(
        dynamics[..3],
        [
            DynamicMark::staff(first, Dynamic::P),
            DynamicMark::voice(first, voice_number(1), Dynamic::P),
            DynamicMark::voice(first, voice_number(2), Dynamic::F),
        ]
    );
    // A mark that leaves makes room for another one.
    let remove = Command::RemoveDynamic {
        staff: staff_id(REED),
        position: first,
        voice: None,
    };
    let add = set_dynamic(REED, at(1, 1, 1_024), None, Dynamic::F);
    let committed = commit(&full, vec![remove, add]);
    let dynamics = committed.after.score().unwrap().parts()[0].staves()[0].dynamics();
    assert_eq!(dynamics.len(), 16_384);
}

#[test]
fn a_full_staff_replaces_clefs_and_keys_but_takes_no_more() {
    let clefs = dense_places().map(|place| ClefChange::new(place, Clef::Treble));
    let full = band(Markings {
        clefs: clefs.collect(),
        ..Markings::default()
    });
    refused(
        &full,
        vec![set_clef(REED, at(1, 1, 512), Clef::Bass)],
        0,
        invalid(StructureError::TooManyClefs(staff_id(REED))),
    );
    let committed = commit(&full, vec![set_clef(REED, at(1, 1, 256), Clef::Bass)]);
    let clefs = committed.after.score().unwrap().parts()[0].staves()[0].clefs();
    assert_eq!(clefs.len(), 4_096);
    assert_eq!(clefs[1], ClefChange::new(at(1, 1, 256), Clef::Bass));

    // One key in each of 4,096 bars, and one bar more without a key.
    let part = Part::new(
        part_id(CLARINET),
        InstrumentAssignment::b_flat_clarinet(),
        [staff(
            REED,
            vec![voice(1, vec![], vec![])],
            Markings {
                keys: (1..=4_096)
                    .map(|measure| KeyChange::new(bar(measure), key(0)))
                    .collect(),
                ..Markings::default()
            },
        )],
    )
    .unwrap();
    let timeline = Timeline::new(plain_bars(4_097)).unwrap();
    let full = project(timeline, vec![part], vec![]);
    refused(
        &full,
        vec![set_key(REED, 4_097, 1)],
        0,
        invalid(StructureError::TooManyKeyChanges(staff_id(REED))),
    );
    let committed = commit(&full, vec![set_key(REED, 4_096, 1)]);
    let keys = committed.after.score().unwrap().parts()[0].staves()[0].key_changes();
    assert_eq!(keys.len(), 4_096);
    assert_eq!(keys[4_095], KeyChange::new(bar(4_096), key(1)));
}

#[test]
fn a_full_timeline_replaces_tempo_marks_but_takes_no_more() {
    let marks = dense_places().map(|place| WrittenTempo::new(place, tempo_mark(120)));
    let timeline = Timeline::new(plain_bars(4))
        .unwrap()
        .with_written_tempos(marks)
        .unwrap();
    let id = ProjectId::new(0x7_0001).unwrap();
    let full = Project::new(id, timeline, None).unwrap();
    refused(
        &full,
        vec![set_tempo_mark(at(1, 1, 512), 96)],
        0,
        invalid(StructureError::TooManyWrittenTempos),
    );
    let committed = commit(&full, vec![set_tempo_mark(at(1, 1, 256), 96)]);
    let marks = committed.after.timeline().written_tempos();
    assert_eq!(marks.len(), 4_096);
    assert_eq!(marks[1], WrittenTempo::new(at(1, 1, 256), tempo_mark(96)));
}
