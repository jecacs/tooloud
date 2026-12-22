//! A proposal that changes the shape of the project holds only for the exact
//! revision that was reviewed. A proposal inside one part holds until the shape
//! of that part changes.

use super::*;

fn note_in_bar_4(staff: u128, input: NoteInput) -> Command {
    Command::InsertNote {
        voice: slot(staff, 1),
        position: at(4, 0, 1),
        value: written(NoteValue::Whole),
        input,
    }
}

fn piano_note(staff: u128) -> Command {
    let written = pitch(Step::C, 4);
    note_in_bar_4(staff, NoteInput::Pitched { written })
}

fn guitar_note() -> Command {
    let input = NoteInput::Fret {
        fingering: fingering(1, 0),
        key: key(0),
    };
    note_in_bar_4(NECK, input)
}

fn add_staff(part: u128) -> Command {
    Command::AddStaff {
        part: part_id(part),
        voices: 1,
    }
}

fn add_voice(staff: u128) -> Command {
    Command::AddVoice {
        staff: staff_id(staff),
        voice: voice_number(2),
    }
}

fn delete_staff(staff: u128) -> Command {
    Command::DeleteStaff {
        staff: staff_id(staff),
    }
}

fn delete_part(part: u128) -> Command {
    Command::DeletePart {
        part: part_id(part),
    }
}

fn retune() -> Command {
    Command::RetunePart {
        part: part_id(GUITAR),
        instrument: drop_d(),
        policy: RetunePolicy::PreserveFrets {
            fallback_key: key(0),
        },
    }
}

#[test]
fn a_structural_proposal_holds_only_until_the_next_edit() {
    let mark = TempoMark::quarter(r(96, 1)).unwrap();
    let sign = RepeatMarker::new(bar(4), BarlineStart::RepeatStart, BarlineEnd::Normal, None);
    let grid = Dependency::Grid;
    let form = Dependency::Form;
    let instrument = |part| Dependency::Instrument(part_id(part));
    let markings = |staff| Dependency::StaffMarkings(staff_id(staff));
    let structure = |part| Dependency::PartStructure(part_id(part));
    let score = Dependency::ScoreStructure;
    // Each command with what it reads beside the whole document, and with
    // what it writes.
    let structural = [
        (
            Command::SetWrittenTempo {
                position: at(2, 0, 1),
                mark,
            },
            vec![grid],
            vec![grid],
        ),
        (
            Command::RemoveWrittenTempo {
                position: at(1, 0, 1),
            },
            vec![grid],
            vec![grid],
        ),
        (
            Command::SetRepeatMarkers { marker: sign },
            vec![grid],
            vec![grid],
        ),
        (
            insert_bar(Some(bar(2)), MeasureFormPlacement::GridOnly),
            vec![grid, form],
            vec![grid],
        ),
        (
            insert_bar(Some(bar(2)), MeasureFormPlacement::InForm),
            vec![grid, form],
            vec![grid, form],
        ),
        (resize(bar(2), 3), vec![grid, form], vec![grid, form]),
        (
            Command::DeleteMeasure { measure: bar(2) },
            vec![grid, form],
            vec![grid, form],
        ),
        (
            Command::ChangeForm {
                order: [1, 2, 1, 3, 4].map(bar).to_vec(),
            },
            vec![],
            vec![form],
        ),
        (
            Command::AddPart {
                instrument: InstrumentAssignment::piano(),
                staves: 1,
                voices_per_staff: 1,
            },
            vec![score],
            vec![score],
        ),
        (
            delete_part(GUITAR),
            vec![score, instrument(GUITAR)],
            vec![score],
        ),
        (
            add_staff(PIANO),
            vec![score, instrument(PIANO)],
            vec![structure(PIANO)],
        ),
        (
            delete_staff(BASS),
            vec![score, instrument(PIANO), markings(BASS)],
            vec![structure(PIANO)],
        ),
        (
            add_voice(TREBLE),
            vec![score, markings(TREBLE)],
            vec![structure(PIANO)],
        ),
        (retune(), vec![instrument(GUITAR)], vec![instrument(GUITAR)]),
        (
            Command::RemapPercussion {
                part: part_id(DRUMS),
                sound: sound_id(SNARE),
                midi: Some(40),
            },
            vec![instrument(DRUMS)],
            vec![instrument(DRUMS)],
        ),
    ];
    let start = ensemble();
    for (command, read, written) in structural {
        let mut service = open(&start);
        let reviewed = propose(vec![command.clone()]);
        let proposal = proposed(&accept(&mut service, 1, reviewed));
        let shown = service.proposal(proposal).unwrap();
        assert_eq!(shown.reads()[0], Dependency::Document, "{command:?}");
        assert_eq!(shown.reads()[1..], read, "{command:?}");
        for fact in written {
            assert!(
                shown.writes().contains(&fact),
                "{command:?} writes {fact:?}"
            );
        }
        assert_eq!(service.changed(proposal), Ok(vec![]), "{command:?}");
        // The clarinet plays a note in bar 4, where nobody else does.
        accept(&mut service, 2, edit(vec![piano_note(REED)]));
        let edited = service.snapshot().clone();
        assert_eq!(
            approve(&mut service, 3, proposal),
            Err(CommandError::StaleProposal {
                proposal,
                changed: vec![Dependency::Document],
            }),
            "{command:?}"
        );
        assert_eq!(service.snapshot(), &edited);
    }
}

#[test]
fn a_note_proposal_holds_until_the_shape_of_its_own_part_changes() {
    // Each change of one part, with a note proposed in an empty bar of that
    // part and one in another part.
    for (change, inside, outside) in [
        (add_staff(PIANO), piano_note(TREBLE), piano_note(REED)),
        (add_voice(BASS), piano_note(TREBLE), piano_note(REED)),
        (delete_staff(BASS), piano_note(TREBLE), piano_note(REED)),
        (delete_part(CLARINET), piano_note(REED), piano_note(TREBLE)),
        (retune(), guitar_note(), piano_note(REED)),
    ] {
        let mut service = open(&ensemble());
        let inside = proposed(&accept(&mut service, 1, propose(vec![inside])));
        let outside = proposed(&accept(&mut service, 2, propose(vec![outside])));
        accept(&mut service, 3, edit(vec![change.clone()]));
        // Undo gives the shape back, but the review was of another state.
        for (operation, undo) in [(4, false), (6, true)] {
            if undo {
                accept(&mut service, 5, Action::Undo);
            }
            let refusal = approve(&mut service, operation, inside);
            assert!(
                matches!(
                    refusal,
                    Err(CommandError::StaleProposal { proposal, .. }) if proposal == inside
                ),
                "{change:?}: {refusal:?}"
            );
        }
        assert_eq!(service.changed(outside), Ok(vec![]), "{change:?}");
        let approved = approve(&mut service, 7, outside);
        assert!(approved.is_ok(), "{change:?}: {approved:?}");
    }
}
