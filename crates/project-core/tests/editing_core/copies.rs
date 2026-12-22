//! A copy writes the music of chosen bars over other bars: the notes, their
//! ornaments and the ties between them, each with an identity of its own.

use super::*;

fn copy(source: &[u128], target: u128, scope: CopyScope) -> Command {
    Command::CopyMeasures {
        source: source.iter().copied().map(bar).collect(),
        target_start: bar(target),
        scope,
    }
}

fn only(parts: &[u128]) -> CopyScope {
    CopyScope::Parts(parts.iter().copied().map(part_id).collect())
}

fn c5() -> SpelledPitch {
    pitch(Step::C, 5)
}

fn e5() -> SpelledPitch {
    pitch(Step::E, 5)
}

/// Piano and clarinet over four bars of four beats and a last one of three.
///
/// The right hand holds C5 from bar 1 into bar 2 and E5 from bar 3 into
/// bar 4. The left hand and the clarinet play in few of the bars.
fn verse() -> Project {
    let (half, whole) = (NoteValue::Half, NoteValue::Whole);
    let right = vec![
        tone(11, at(1, 0, 1), half, c5()),
        chord(
            12,
            at(1, 2, 1),
            half,
            &[(12, pitch(Step::G, 4)), (112, c5())],
        ),
        tone(21, at(2, 0, 1), whole, c5()),
        tone(31, at(3, 0, 1), half, e5()),
        tone(32, at(3, 2, 1), half, e5()),
        tone(41, at(4, 0, 1), whole, e5()),
    ];
    let ornaments = vec![
        grace(1, at(1, 2, 1), 0, &[(101, pitch(Step::B, 4))]),
        grace(3, at(3, 0, 1), 0, &[(103, pitch(Step::F, 5))]),
    ];
    let left = vec![
        tone(51, at(1, 0, 1), whole, pitch(Step::C, 3)),
        tone(53, at(3, 0, 1), whole, pitch(Step::G, 2)),
    ];
    let reed = vec![tone(61, at(1, 0, 1), whole, pitch(Step::C, 4))];
    let piano = Part::new(
        part_id(PIANO),
        InstrumentAssignment::piano(),
        [
            staff(
                TREBLE,
                vec![voice(1, right, ornaments)],
                Markings::default(),
            ),
            staff(BASS, vec![voice(1, left, vec![])], Markings::default()),
        ],
    )
    .unwrap();
    let clarinet = Part::new(
        part_id(CLARINET),
        InstrumentAssignment::b_flat_clarinet(),
        [staff(
            REED,
            vec![voice(1, reed, vec![])],
            Markings::default(),
        )],
    )
    .unwrap();
    let mut measures = plain_bars(5);
    measures[4] = Measure::new(bar(5), quarters(3));
    let ties = vec![tie(11, 112), tie(112, 21), tie(31, 32), tie(32, 41)];
    project(
        Timeline::new(measures).unwrap(),
        vec![piano, clarinet],
        ties,
    )
}

type Written = (MeasurePosition, NoteValue, Vec<SpelledPitch>);

/// The notes of one voice, by place, value and pitches.
fn notes(project: &Project, voice: VoiceSlot) -> Vec<Written> {
    let voice = project.score().unwrap().voice(voice).unwrap();
    let events = voice.events().iter();
    events
        .map(|event| {
            let pitches = event.notes().iter().filter_map(Note::sounding);
            let value = event.written_value().base();
            (event.position(), value, pitches.collect())
        })
        .collect()
}

/// The ornaments of one voice, by place and pitches.
fn ornaments(project: &Project, voice: VoiceSlot) -> Vec<(MeasurePosition, Vec<SpelledPitch>)> {
    let voice = project.score().unwrap().voice(voice).unwrap();
    let graces = voice.grace_events().iter();
    graces
        .map(|grace| {
            let pitches = grace.notes().iter().filter_map(Note::sounding);
            (grace.position(), pitches.collect())
        })
        .collect()
}

/// Every tie, by the places where its two notes start.
#[track_caller]
fn held(project: &Project) -> HashSet<(MeasurePosition, MeasurePosition)> {
    let ties = project.score().unwrap().ties();
    let place = |note| project.describe_note(note).unwrap().position;
    let places: HashSet<_> = ties
        .iter()
        .map(|tie| (place(tie.from()), place(tie.to())))
        .collect();
    assert_eq!(places.len(), ties.len(), "a tie is listed twice");
    places
}

/// The identities of all events, and of all notes with the ornaments'.
fn identities(project: &Project) -> (HashSet<EventId>, HashSet<NoteId>) {
    let ordinary = project.describe_notes().map(|note| note.note);
    let ornaments = project.describe_grace_notes().map(|note| note.note);
    let events = project.describe_notes().map(|note| note.event).collect();
    (events, ordinary.chain(ornaments).collect())
}

/// Checks that a copy reports exactly the events and notes that were not
/// there before, each once.
#[track_caller]
fn assert_new(before: &Project, committed: &Committed, targets: &[u128], counts: [usize; 2]) {
    let [
        CommandResult::MeasuresCopied {
            target_measures,
            events,
            notes,
        },
    ] = &committed.results[..]
    else {
        panic!("expected one copy, got {:?}", committed.results);
    };
    let targets: Vec<MeasureId> = targets.iter().copied().map(bar).collect();
    assert_eq!(target_measures, &targets);
    assert_eq!([events.len(), notes.len()], counts);
    let (old_events, old_notes) = identities(before);
    let (new_events, new_notes) = identities(&committed.after);
    let reported: HashSet<EventId> = events.iter().copied().collect();
    assert_eq!(reported, &new_events - &old_events);
    let reported: HashSet<NoteId> = notes.iter().copied().collect();
    assert_eq!(reported, &new_notes - &old_notes);
}

#[test]
fn a_copy_replaces_the_music_of_the_bars_it_lands_on() {
    let verse = verse();
    let committed = commit(&verse, vec![copy(&[1, 2], 3, CopyScope::AllParts)]);
    let after = &committed.after;
    let (half, whole) = (NoteValue::Half, NoteValue::Whole);
    let (g4, b4) = (pitch(Step::G, 4), pitch(Step::B, 4));
    let right = slot(TREBLE, 1);
    assert_eq!(
        notes(after, right),
        [
            (at(1, 0, 1), half, vec![c5()]),
            (at(1, 2, 1), half, vec![g4, c5()]),
            (at(2, 0, 1), whole, vec![c5()]),
            (at(3, 0, 1), half, vec![c5()]),
            (at(3, 2, 1), half, vec![g4, c5()]),
            (at(4, 0, 1), whole, vec![c5()]),
        ]
    );
    assert_eq!(
        ornaments(after, right),
        [(at(1, 2, 1), vec![b4]), (at(3, 2, 1), vec![b4])]
    );
    // The copy holds over its own bar line. Nothing joins bar 2 to the
    // copy, and the ties of the replaced E5 are gone with it.
    assert_eq!(
        held(after),
        HashSet::from([
            (at(1, 0, 1), at(1, 2, 1)),
            (at(1, 2, 1), at(2, 0, 1)),
            (at(3, 0, 1), at(3, 2, 1)),
            (at(3, 2, 1), at(4, 0, 1)),
        ])
    );
    let c3 = pitch(Step::C, 3);
    assert_eq!(
        notes(after, slot(BASS, 1)),
        [
            (at(1, 0, 1), whole, vec![c3]),
            (at(3, 0, 1), whole, vec![c3]),
        ]
    );
    let c4 = pitch(Step::C, 4);
    assert_eq!(
        notes(after, slot(REED, 1)),
        [
            (at(1, 0, 1), whole, vec![c4]),
            (at(3, 0, 1), whole, vec![c4]),
        ]
    );
    // Three events of the right hand and one of each other voice. The
    // right hand brings four notes and an ornament.
    assert_new(&verse, &committed, &[3, 4], [5, 7]);
    // The bars that were read keep their events and identities.
    let score = |project: &Project| project.score().unwrap().voice(right).unwrap().clone();
    assert_eq!(score(after).events()[..3], score(&verse).events()[..3]);
    assert_eq!(
        score(after).grace_events()[0],
        score(&verse).grace_events()[0]
    );
    // Bar 4 of the left hand and of the clarinet was empty and stays so.
    let whole_bar = |voice, measure| span(voice, measure, r(0, 1), r(4, 1));
    assert_eq!(
        committed.region,
        [
            whole_bar(slot(TREBLE, 1), 3),
            whole_bar(slot(TREBLE, 1), 4),
            whole_bar(slot(BASS, 1), 3),
            whole_bar(slot(REED, 1), 3),
        ]
    );
    assert_eq!(committed.placement, []);
}

#[test]
fn a_copy_lines_up_before_the_music_behind_it() {
    let verse = verse();
    let committed = commit(&verse, vec![copy(&[1], 2, CopyScope::AllParts)]);
    let after = &committed.after;
    let (half, whole) = (NoteValue::Half, NoteValue::Whole);
    let (g4, b4, f5) = (pitch(Step::G, 4), pitch(Step::B, 4), pitch(Step::F, 5));
    let right = slot(TREBLE, 1);
    assert_eq!(
        notes(after, right),
        [
            (at(1, 0, 1), half, vec![c5()]),
            (at(1, 2, 1), half, vec![g4, c5()]),
            (at(2, 0, 1), half, vec![c5()]),
            (at(2, 2, 1), half, vec![g4, c5()]),
            (at(3, 0, 1), half, vec![e5()]),
            (at(3, 2, 1), half, vec![e5()]),
            (at(4, 0, 1), whole, vec![e5()]),
        ]
    );
    assert_eq!(
        ornaments(after, right),
        [
            (at(1, 2, 1), vec![b4]),
            (at(2, 2, 1), vec![b4]),
            (at(3, 0, 1), vec![f5]),
        ]
    );
    // The C5 of bar 1 held into a note that is gone now.
    assert_eq!(
        held(after),
        HashSet::from([
            (at(1, 0, 1), at(1, 2, 1)),
            (at(2, 0, 1), at(2, 2, 1)),
            (at(3, 0, 1), at(3, 2, 1)),
            (at(3, 2, 1), at(4, 0, 1)),
        ])
    );
    assert_new(&verse, &committed, &[2], [4, 6]);
}

#[test]
fn a_rest_is_copied_as_a_rest() {
    let c4 = pitch(Step::C, 4);
    let (half, quarter) = (NoteValue::Half, NoteValue::Quarter);
    let rest = Event::rest(event_id(2), at(1, 1, 1), written(quarter)).unwrap();
    let events = vec![
        tone(1, at(1, 0, 1), quarter, c4),
        rest,
        tone(3, at(1, 2, 1), half, c4),
    ];
    let start = line(&[4, 4], &[1, 2], events, vec![], vec![]);
    let committed = commit(&start, vec![copy(&[1], 2, CopyScope::AllParts)]);
    assert_eq!(
        notes(&committed.after, slot(REED, 1))[3..],
        [
            (at(2, 0, 1), quarter, vec![c4]),
            (at(2, 1, 1), quarter, vec![]),
            (at(2, 2, 1), half, vec![c4]),
        ]
    );
    // Three new events, but only two new notes.
    let CommandResult::MeasuresCopied { events, notes, .. } = &committed.results[0] else {
        panic!("expected a copy, got {:?}", committed.results[0]);
    };
    assert_eq!([events.len(), notes.len()], [3, 2]);
}

#[test]
fn a_copy_runs_on_into_a_bar_that_its_own_batch_inserted() {
    let verse = verse();
    let committed = commit(
        &verse,
        vec![
            insert_bar(Some(bar(4)), MeasureFormPlacement::InForm),
            copy(&[1, 2], 3, only(&[PIANO])),
        ],
    );
    let CommandResult::MeasureInserted { measure: new } = committed.results[0] else {
        panic!("expected a new bar, got {:?}", committed.results[0]);
    };
    let new_bar = MeasurePosition::new(new, LocalOffset::ZERO);
    let after = &committed.after;
    let (half, whole) = (NoteValue::Half, NoteValue::Whole);
    let g4 = pitch(Step::G, 4);
    let right = slot(TREBLE, 1);
    assert_eq!(
        notes(after, right),
        [
            (at(1, 0, 1), half, vec![c5()]),
            (at(1, 2, 1), half, vec![g4, c5()]),
            (at(2, 0, 1), whole, vec![c5()]),
            (at(3, 0, 1), half, vec![c5()]),
            (at(3, 2, 1), half, vec![g4, c5()]),
            (new_bar, whole, vec![c5()]),
            (at(4, 0, 1), whole, vec![e5()]),
        ]
    );
    // The copy holds from bar 3 into the new bar. The E5 of bar 4 lost
    // the note that it continued.
    assert_eq!(
        held(after),
        HashSet::from([
            (at(1, 0, 1), at(1, 2, 1)),
            (at(1, 2, 1), at(2, 0, 1)),
            (at(3, 0, 1), at(3, 2, 1)),
            (at(3, 2, 1), new_bar),
        ])
    );
    let in_new_bar = RegionSpan {
        voice: right,
        measure: new,
        start: local(0, 1),
        end: local(4, 1),
    };
    assert_eq!(
        committed.region,
        [
            span(right, 3, r(0, 1), r(4, 1)),
            in_new_bar,
            span(slot(BASS, 1), 3, r(0, 1), r(4, 1)),
        ]
    );
}

#[test]
fn after_a_copy_the_replaced_music_is_gone_and_the_rest_can_be_named() {
    let verse = verse();
    // Confirming a length changes nothing but has to find the event.
    let found = Command::ChangeDuration {
        event: EventRef::Existing(event_id(21)),
        value: written(NoteValue::Whole),
    };
    let copied = copy(&[1, 2], 3, CopyScope::AllParts);
    let delete = |note| Command::DeleteNote {
        note: note_id(note),
    };
    for (attempt, reason) in [
        (delete(31), Rejection::UnknownNote(note_id(31))),
        (delete(103), Rejection::UnknownNote(note_id(103))),
        (
            Command::DeleteEvent {
                event: EventRef::Existing(event_id(41)),
            },
            Rejection::UnknownEvent(event_id(41)),
        ),
        (
            Command::DeleteGraceEvent { grace: grace_id(3) },
            Rejection::UnknownGraceEvent(grace_id(3)),
        ),
    ] {
        let batch = vec![found.clone(), copied.clone(), attempt];
        refused(&verse, batch, 2, reason);
    }

    // Bar 1 was only read. Its G4 goes, and the copy keeps its own.
    let committed = commit(&verse, vec![found, copied, delete(12)]);
    let right = notes(&committed.after, slot(TREBLE, 1));
    assert_eq!(right[1], (at(1, 2, 1), NoteValue::Half, vec![c5()]));
    assert_eq!(
        right[4],
        (at(3, 2, 1), NoteValue::Half, vec![pitch(Step::G, 4), c5()])
    );
}

#[test]
fn a_copy_onto_its_own_bars_reads_them_as_they_were() {
    // Bar 2 is read before the copy of bar 1 lands on it.
    let verse = verse();
    let committed = commit(&verse, vec![copy(&[1, 2], 2, only(&[PIANO]))]);
    let after = &committed.after;
    let (half, whole) = (NoteValue::Half, NoteValue::Whole);
    let (g4, b4) = (pitch(Step::G, 4), pitch(Step::B, 4));
    assert_eq!(
        notes(after, slot(TREBLE, 1)),
        [
            (at(1, 0, 1), half, vec![c5()]),
            (at(1, 2, 1), half, vec![g4, c5()]),
            (at(2, 0, 1), half, vec![c5()]),
            (at(2, 2, 1), half, vec![g4, c5()]),
            (at(3, 0, 1), whole, vec![c5()]),
            (at(4, 0, 1), whole, vec![e5()]),
        ]
    );
    assert_eq!(
        ornaments(after, slot(TREBLE, 1)),
        [(at(1, 2, 1), vec![b4]), (at(2, 2, 1), vec![b4])]
    );
    // Bar 1 no longer holds into bar 2, whose first note is new.
    assert_eq!(
        held(after),
        HashSet::from([
            (at(1, 0, 1), at(1, 2, 1)),
            (at(2, 0, 1), at(2, 2, 1)),
            (at(2, 2, 1), at(3, 0, 1)),
        ])
    );
    // Bar 2 of the left hand was empty, so bar 3 falls silent.
    let c3 = pitch(Step::C, 3);
    assert_eq!(
        notes(after, slot(BASS, 1)),
        [
            (at(1, 0, 1), whole, vec![c3]),
            (at(2, 0, 1), whole, vec![c3]),
        ]
    );
    assert_new(&verse, &committed, &[2, 3], [4, 6]);
    let clarinet = |project: &Project| project.score().unwrap().parts()[1].clone();
    assert_eq!(clarinet(after), clarinet(&verse));
}

#[test]
fn a_part_listed_twice_is_copied_once() {
    let verse = verse();
    let twice = only(&[PIANO, CLARINET, PIANO]);
    let committed = commit(&verse, vec![copy(&[1], 3, twice)]);
    // Two events of the right hand and one of each other voice hold five
    // notes, and the ornament adds the sixth.
    assert_new(&verse, &committed, &[3], [4, 6]);
    let half = NoteValue::Half;
    assert_eq!(
        notes(&committed.after, slot(TREBLE, 1))[3..5],
        [
            (at(3, 0, 1), half, vec![c5()]),
            (at(3, 2, 1), half, vec![pitch(Step::G, 4), c5()]),
        ]
    );
    // The tie over the bar line stays behind, because bar 2 was not
    // copied with it.
    assert_eq!(
        held(&committed.after),
        HashSet::from([
            (at(1, 0, 1), at(1, 2, 1)),
            (at(1, 2, 1), at(2, 0, 1)),
            (at(3, 0, 1), at(3, 2, 1)),
        ])
    );
}

#[test]
fn a_copy_names_bars_to_read_and_bars_to_fill() {
    let verse = verse();
    let clarinet = || only(&[CLARINET]);
    refused(
        &verse,
        vec![copy(&[], 3, CopyScope::AllParts)],
        0,
        Rejection::EmptyCopySource,
    );
    for command in [
        copy(&[9], 3, clarinet()),
        copy(&[1, 9], 3, clarinet()),
        copy(&[1], 9, clarinet()),
    ] {
        refused(&verse, vec![command], 0, Rejection::UnknownMeasure(bar(9)));
    }
    // Two bars fit from bar 4 on, but not from the last bar on.
    commit(&verse, vec![copy(&[1, 2], 4, clarinet())]);
    refused(
        &verse,
        vec![copy(&[2, 3], 5, clarinet())],
        0,
        Rejection::CopyTargetOutOfRange,
    );
}

#[test]
fn a_copy_names_parts_of_the_score() {
    let verse = verse();
    refused(
        &verse,
        vec![copy(&[1], 3, only(&[]))],
        0,
        Rejection::EmptyCopyScope,
    );
    refused(
        &verse,
        vec![copy(&[1], 3, only(&[PIANO, GUITAR]))],
        0,
        Rejection::UnknownPart(part_id(GUITAR)),
    );
}

/// A clarinet line in C4 over bars of the given lengths and form.
fn line(
    lengths: &[i64],
    form: &[u128],
    events: Vec<Event>,
    graces: Vec<GraceEvent>,
    ties: Vec<Tie>,
) -> Project {
    let clarinet = Part::new(
        part_id(CLARINET),
        InstrumentAssignment::b_flat_clarinet(),
        [staff(
            REED,
            vec![voice(1, events, graces)],
            Markings::default(),
        )],
    )
    .unwrap();
    let measures = (1..)
        .zip(lengths)
        .map(|(id, &length)| Measure::new(bar(id), quarters(length)));
    let timeline = Timeline::new(measures)
        .unwrap()
        .with_form(form.iter().copied().map(bar))
        .unwrap();
    project(timeline, vec![clarinet], ties)
}

#[test]
fn what_a_copy_brings_fits_a_shorter_bar_or_nothing_is_copied() {
    let c4 = pitch(Step::C, 4);
    let (half, quarter) = (NoteValue::Half, NoteValue::Quarter);
    let three_beats = || {
        vec![
            tone(1, at(1, 0, 1), half, c4),
            tone(2, at(1, 2, 1), quarter, c4),
        ]
    };
    let ornament =
        |numerator, denominator| vec![grace(1, at(1, numerator, denominator), 0, &[(101, c4)])];
    let waltz = |events, graces| line(&[4, 3], &[1, 2], events, graces, vec![]);

    // The last note ends with the shorter bar, and the ornament hangs on
    // its bar line.
    let committed = commit(
        &waltz(three_beats(), ornament(3, 1)),
        vec![copy(&[1], 2, CopyScope::AllParts)],
    );
    let reed = slot(REED, 1);
    assert_eq!(
        notes(&committed.after, reed)[2..],
        [
            (at(2, 0, 1), half, vec![c4]),
            (at(2, 2, 1), quarter, vec![c4]),
        ]
    );
    assert_eq!(
        ornaments(&committed.after, reed),
        [(at(1, 3, 1), vec![c4]), (at(2, 3, 1), vec![c4])]
    );

    refused(
        &waltz(three_beats(), ornament(7, 2)),
        vec![copy(&[1], 2, CopyScope::AllParts)],
        0,
        Rejection::GraceOutOfMeasure {
            position: at(2, 7, 2),
            measure_length: quarters(3),
        },
    );
    let mut four_beats = three_beats();
    four_beats.push(tone(3, at(1, 3, 1), quarter, c4));
    refused(
        &waltz(four_beats, vec![]),
        vec![copy(&[1], 2, CopyScope::AllParts)],
        0,
        Rejection::MeasureOverflow {
            position: at(2, 3, 1),
            end: local(4, 1),
            measure_length: quarters(3),
        },
    );
}

#[test]
fn a_tie_back_to_the_start_of_a_repeated_bar_is_copied_where_the_copy_repeats() {
    // Bar 1 plays twice in a row, and its last note rings into its own
    // first note when the bar comes round again.
    let c4 = pitch(Step::C, 4);
    let round = |form: &[u128]| {
        let halves = vec![
            tone(1, at(1, 0, 1), NoteValue::Half, c4),
            tone(2, at(1, 2, 1), NoteValue::Half, c4),
        ];
        line(&[4, 4], form, halves, vec![], vec![tie(2, 1)])
    };
    let again = (at(1, 2, 1), at(1, 0, 1));
    let copied = vec![copy(&[1], 2, CopyScope::AllParts)];

    let both_repeat = commit(&round(&[1, 1, 2, 2]), copied.clone());
    assert_eq!(
        held(&both_repeat.after),
        HashSet::from([again, (at(2, 2, 1), at(2, 0, 1))])
    );
    // Bar 2 plays once here, so its last note has nothing to ring into.
    let one_repeats = commit(&round(&[1, 1, 2]), copied);
    assert_eq!(held(&one_repeats.after), HashSet::from([again]));
    assert_eq!(notes(&one_repeats.after, slot(REED, 1)).len(), 4);
}

#[test]
fn a_copy_lists_its_notes_voice_by_voice() {
    let verse = verse();
    let committed = commit(&verse, vec![copy(&[1], 4, CopyScope::AllParts)]);
    let CommandResult::MeasuresCopied { events, notes, .. } = &committed.results[0] else {
        panic!("expected a copy, got {:?}", committed.results);
    };
    // The right hand brings C5, the chord of G4 and C5 and then its ornament.
    // The left hand and the clarinet follow with one note each.
    let after = &committed.after;
    let sounding = |&note: &NoteId| {
        let ornament = || after.describe_grace_note(note).unwrap().midi();
        after
            .describe_note(note)
            .map_or_else(ornament, |note| note.midi())
            .unwrap()
    };
    let listed: Vec<u8> = notes.iter().map(sounding).collect();
    assert_eq!(listed, [72, 67, 72, 71, 48, 60]);
    let score = after.score().unwrap();
    let copied = |voice| -> Vec<EventId> {
        let events = score.voice(voice).unwrap().events().iter();
        events
            .filter(|event| event.position().measure() == bar(4))
            .map(Event::id)
            .collect()
    };
    let voices = [slot(TREBLE, 1), slot(BASS, 1), slot(REED, 1)];
    assert_eq!(events, &voices.map(copied).concat());
}
