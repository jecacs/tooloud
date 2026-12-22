//! What a batch creates has no identity to name before the batch is
//! committed. A raw identity that happens to match reaches nothing.

use super::*;

/// Refuses each follow-up in the batch of `create` and accepts it once
/// `create` is committed, so only the shared batch stands in its way.
#[track_caller]
fn only_in_a_later_batch(create: &Command, follow_ups: Vec<(Command, Rejection)>) {
    let start = ensemble();
    for (follow_up, reason) in follow_ups {
        let batch = vec![create.clone(), follow_up.clone()];
        refused(&start, batch, 1, reason);
        let mut service = open(&start);
        accept(&mut service, 1, edit(vec![create.clone()]));
        accept(&mut service, 2, edit(vec![follow_up]));
    }
}

/// What the same command reports on a fresh session of the same project.
/// It receives the same identities there.
fn reported(create: &Command) -> CommandResult {
    let mut committed = commit(&ensemble(), vec![create.clone()]);
    committed.results.remove(0)
}

fn rest(voice: VoiceSlot, measure: MeasureId) -> Command {
    Command::InsertRest {
        voice,
        position: MeasurePosition::new(measure, LocalOffset::ZERO),
        value: written(NoteValue::Quarter),
    }
}

fn copy(source: MeasureId, target: MeasureId, scope: CopyScope) -> Command {
    Command::CopyMeasures {
        source: vec![source],
        target_start: target,
        scope,
    }
}

#[test]
fn a_new_part_and_its_staves() {
    let create = Command::AddPart {
        instrument: InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        staves: 2,
        voices_per_staff: 1,
    };
    let CommandResult::PartAdded { part, staves } = reported(&create) else {
        panic!("expected a new part");
    };
    let staff = staves[0];
    let voice = VoiceSlot::new(staff, voice_number(1));
    let unknown_part = || Rejection::UnknownPart(part);
    let unknown_staff = || Rejection::UnknownStaff(staff);
    let unknown_voice = || Rejection::UnknownVoice(voice);
    only_in_a_later_batch(
        &create,
        vec![
            (Command::DeletePart { part }, unknown_part()),
            (Command::AddStaff { part, voices: 1 }, unknown_part()),
            (
                Command::RetunePart {
                    part,
                    instrument: drop_d(),
                    policy: RetunePolicy::PreserveFrets {
                        fallback_key: key(0),
                    },
                },
                unknown_part(),
            ),
            (
                copy(bar(1), bar(2), CopyScope::Parts(vec![part])),
                unknown_part(),
            ),
            (Command::DeleteStaff { staff }, unknown_staff()),
            (
                Command::AddVoice {
                    staff,
                    voice: voice_number(2),
                },
                unknown_staff(),
            ),
            (
                Command::SetClef {
                    staff,
                    position: at(1, 0, 1),
                    clef: Clef::Treble,
                },
                unknown_staff(),
            ),
            (rest(voice, bar(1)), unknown_voice()),
            (
                Command::InsertGraceNote {
                    voice,
                    position: at(1, 0, 1),
                    sequence: 0,
                    kind: GraceKind::Acciaccatura,
                    value: written(NoteValue::Eighth),
                    input: NoteInput::Fret {
                        fingering: fingering(1, 0),
                        key: key(0),
                    },
                },
                unknown_voice(),
            ),
        ],
    );

    let create = Command::AddPart {
        instrument: drum_kit(),
        staves: 1,
        voices_per_staff: 1,
    };
    let CommandResult::PartAdded { part, .. } = reported(&create) else {
        panic!("expected a new part");
    };
    let remap = Command::RemapPercussion {
        part,
        sound: sound_id(SNARE),
        midi: Some(40),
    };
    only_in_a_later_batch(&create, vec![(remap, Rejection::UnknownPart(part))]);
}

#[test]
fn a_new_staff_of_an_old_part() {
    let create = Command::AddStaff {
        part: part_id(CLARINET),
        voices: 1,
    };
    let CommandResult::StaffAdded { part, staff } = reported(&create) else {
        panic!("expected a new staff");
    };
    assert_eq!(part, part_id(CLARINET));
    let voice = VoiceSlot::new(staff, voice_number(1));
    let unknown_staff = || Rejection::UnknownStaff(staff);
    only_in_a_later_batch(
        &create,
        vec![
            (Command::DeleteStaff { staff }, unknown_staff()),
            (
                Command::AddVoice {
                    staff,
                    voice: voice_number(2),
                },
                unknown_staff(),
            ),
            (
                Command::SetDynamic {
                    staff,
                    position: at(1, 0, 1),
                    voice: None,
                    dynamic: Dynamic::F,
                },
                unknown_staff(),
            ),
            (rest(voice, bar(1)), Rejection::UnknownVoice(voice)),
        ],
    );
}

#[test]
fn a_new_bar() {
    let create = insert_bar(None, MeasureFormPlacement::InForm);
    let CommandResult::MeasureInserted { measure } = reported(&create) else {
        panic!("expected a new bar");
    };
    let unknown = || Rejection::UnknownMeasure(measure);
    let start = MeasurePosition::new(measure, LocalOffset::ZERO);
    let sign = RepeatMarker::new(measure, BarlineStart::RepeatStart, BarlineEnd::Normal, None);
    only_in_a_later_batch(
        &create,
        vec![
            (Command::DeleteMeasure { measure }, unknown()),
            (resize(measure, 3), unknown()),
            (
                insert_bar(Some(measure), MeasureFormPlacement::InForm),
                unknown(),
            ),
            (rest(slot(TREBLE, 1), measure), unknown()),
            (
                Command::InsertGraceNote {
                    voice: slot(TREBLE, 1),
                    position: start,
                    sequence: 0,
                    kind: GraceKind::Acciaccatura,
                    value: written(NoteValue::Eighth),
                    input: NoteInput::Pitched {
                        written: pitch(Step::B, 4),
                    },
                },
                unknown(),
            ),
            (
                Command::SetClef {
                    staff: staff_id(TREBLE),
                    position: start,
                    clef: Clef::Alto,
                },
                unknown(),
            ),
            (
                Command::SetWrittenTempo {
                    position: start,
                    mark: TempoMark::quarter(r(96, 1)).unwrap(),
                },
                unknown(),
            ),
            (Command::SetRepeatMarkers { marker: sign }, unknown()),
            (copy(measure, bar(2), CopyScope::AllParts), unknown()),
            (copy(bar(1), measure, CopyScope::AllParts), unknown()),
            (
                Command::ChangeForm {
                    order: vec![bar(1), measure],
                },
                Rejection::Form(StructureError::UnknownFormMeasure(measure)),
            ),
        ],
    );
}

#[test]
fn a_new_note_and_its_event() {
    let create = Command::InsertNote {
        voice: slot(TREBLE, 1),
        position: at(2, 0, 1),
        value: written(NoteValue::Half),
        input: NoteInput::Pitched {
            written: pitch(Step::C, 5),
        },
    };
    let (new_event, note) = inserted_note(&reported(&create));
    let event = EventRef::Existing(new_event);
    let unknown_note = || Rejection::UnknownNote(note);
    let unknown_event = || Rejection::UnknownEvent(new_event);
    only_in_a_later_batch(
        &create,
        vec![
            (Command::DeleteNote { note }, unknown_note()),
            (
                Command::ChangeWrittenPitch {
                    note,
                    written: pitch(Step::D, 5),
                    string: None,
                },
                unknown_note(),
            ),
            (
                Command::ChangeAccidental {
                    note,
                    alteration: Alteration::Sharp,
                    string: None,
                },
                unknown_note(),
            ),
            (Command::DeleteEvent { event }, unknown_event()),
            (
                Command::ChangeDuration {
                    event,
                    value: written(NoteValue::Whole),
                },
                unknown_event(),
            ),
            (
                Command::AddChordTone {
                    event,
                    input: NoteInput::Pitched {
                        written: pitch(Step::E, 5),
                    },
                },
                unknown_event(),
            ),
        ],
    );
}

#[test]
fn the_music_of_a_new_copy() {
    let piano = CopyScope::Parts(vec![part_id(PIANO)]);
    let create = copy(bar(1), bar(2), piano);
    let copied = commit(&ensemble(), vec![create.clone()]).after;
    let melody = copied.score().unwrap().voice(slot(TREBLE, 1)).unwrap();
    let (event, ornament) = (&melody.events()[1], &melody.grace_events()[1]);
    assert_eq!(event.position(), at(2, 0, 1));
    assert_eq!(ornament.position(), at(2, 0, 1));
    let (note, grace_note) = (event.notes()[0].id(), ornament.notes()[0].id());
    only_in_a_later_batch(
        &create,
        vec![
            (
                Command::DeleteEvent {
                    event: EventRef::Existing(event.id()),
                },
                Rejection::UnknownEvent(event.id()),
            ),
            (Command::DeleteNote { note }, Rejection::UnknownNote(note)),
            (
                Command::DeleteGraceEvent {
                    grace: ornament.id(),
                },
                Rejection::UnknownGraceEvent(ornament.id()),
            ),
            (
                Command::DeleteNote { note: grace_note },
                Rejection::UnknownNote(grace_note),
            ),
        ],
    );
}
