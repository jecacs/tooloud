//! Every new part, staff, bar, event, note and clip takes an identity of its
//! own. A command that finds too few of them left creates nothing at all.

use super::*;

fn track_id() -> TrackId {
    TrackId::new(0xa_0001).unwrap()
}

fn clip_id() -> ClipId {
    ClipId::new(0xc_0001).unwrap()
}

fn take() -> SourceId {
    SourceId::new(0xb_0001).unwrap()
}

fn second_of_take() -> SourceRange {
    SourceRange::new(SourceFrame::new(0), SourceFrame::new(48_000)).unwrap()
}

fn start_of_song() -> Anchor {
    Anchor::Beat(PerformancePosition::ORIGIN)
}

/// The empty last bar, whose own identity leaves `free` above it.
fn last_bar(free: u128) -> MeasureId {
    MeasureId::new(u128::MAX - free).unwrap()
}

/// A piano that plays one ornamented note in bar 1, and one clip.
fn nearly_full(free: u128) -> Project {
    let note = tone(11, at(1, 0, 1), NoteValue::Whole, pitch(Step::C, 5));
    let ornament = grace(1, at(1, 0, 1), 0, &[(101, pitch(Step::B, 4))]);
    let right = staff(
        TREBLE,
        vec![voice(1, vec![note], vec![ornament])],
        Markings::default(),
    );
    let piano = Part::new(part_id(PIANO), InstrumentAssignment::piano(), [right]).unwrap();
    let measures = [bar(1), last_bar(free)].map(|id| Measure::new(id, quarters(4)));
    let clip = Clip::new(clip_id(), take(), second_of_take(), start_of_song());
    let rate = SampleRate::new(48_000).unwrap();
    let media = Media::new(
        [Source::new(take(), rate, 48_000).unwrap()],
        [Track::new(track_id(), [clip]).unwrap()],
    )
    .unwrap();
    let id = ProjectId::new(0x7_0001).unwrap();
    let timeline = Timeline::new(measures).unwrap();
    let score = Score::new([piano]).unwrap();
    Project::with_media(id, timeline, Some(score), media).unwrap()
}

#[test]
fn a_command_takes_the_last_identities_or_changes_nothing() {
    let (voice, value) = (slot(TREBLE, 1), written(NoteValue::Quarter));
    let input = NoteInput::Pitched {
        written: pitch(Step::E, 5),
    };
    let place = |free| MeasurePosition::new(last_bar(free), LocalOffset::ZERO);
    let rest = move |free| Command::InsertRest {
        voice,
        position: place(free),
        value,
    };
    // Each command with the number of entities it creates.
    type AtTheEnd = Box<dyn Fn(u128) -> Command>;
    let commands: [(u128, AtTheEnd); 10] = [
        (1, Box::new(rest)),
        // An event and its note.
        (
            2,
            Box::new(move |free| Command::InsertNote {
                voice,
                position: place(free),
                value,
                input,
            }),
        ),
        (
            2,
            Box::new(move |free| Command::InsertGraceNote {
                voice,
                position: place(free),
                sequence: 0,
                kind: GraceKind::Acciaccatura,
                value,
                input,
            }),
        ),
        (
            1,
            Box::new(move |_| Command::AddChordTone {
                event: EventRef::Existing(event_id(11)),
                input,
            }),
        ),
        // A part and its two staves. Voices are numbered on their staff.
        (
            3,
            Box::new(|_| Command::AddPart {
                instrument: InstrumentAssignment::piano(),
                staves: 2,
                voices_per_staff: 4,
            }),
        ),
        (
            1,
            Box::new(|_| Command::AddStaff {
                part: part_id(PIANO),
                voices: 4,
            }),
        ),
        (
            1,
            Box::new(|_| insert_bar(None, MeasureFormPlacement::InForm)),
        ),
        // An event, a grace event and a note in each.
        (
            4,
            Box::new(|free| Command::CopyMeasures {
                source: vec![bar(1)],
                target_start: last_bar(free),
                scope: CopyScope::AllParts,
            }),
        ),
        (
            1,
            Box::new(|_| Command::AddClip {
                track: track_id(),
                source: take(),
                range: second_of_take(),
                anchor: start_of_song(),
                link: None,
            }),
        ),
        (
            1,
            Box::new(|_| Command::SplitClip {
                clip: clip_id(),
                at: SourceFrame::new(24_000),
            }),
        ),
    ];
    for (needed, command) in commands {
        let exhausted = || Rejection::IdentitiesExhausted;
        for free in 0..needed {
            let start = nearly_full(free);
            refused(&start, vec![command(free)], 0, exhausted());
        }
        // Exactly enough are left here, and then none for anything else.
        let start = nearly_full(needed);
        commit(&start, vec![command(needed)]);
        let chord_tone = Command::AddChordTone {
            event: EventRef::Existing(event_id(11)),
            input,
        };
        refused(&start, vec![command(needed), chord_tone], 1, exhausted());
    }
    // A voice is known by its staff and number and needs no identity.
    let add_voice = Command::AddVoice {
        staff: staff_id(TREBLE),
        voice: voice_number(2),
    };
    commit(&nearly_full(0), vec![add_voice]);
}
