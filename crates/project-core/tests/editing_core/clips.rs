//! A clip is found on whichever track holds it, and a change to it leaves the
//! other tracks alone.

use super::*;

const LEAD: u128 = 0xa_0001;
const BACKING: u128 = 0xa_0002;

fn track_id(id: u128) -> TrackId {
    TrackId::new(id).unwrap()
}

fn clip_id(number: u128) -> ClipId {
    ClipId::new(0xc_0000 + number).unwrap()
}

fn take() -> SourceId {
    SourceId::new(0xb_0001).unwrap()
}

fn frames(start: u64, end: u64) -> SourceRange {
    SourceRange::new(SourceFrame::new(start), SourceFrame::new(end)).unwrap()
}

fn beat(quarters: i64) -> Anchor {
    Anchor::Beat(PerformancePosition::new(r(quarters, 1)))
}

/// Bar 3 starts at beat 8.
fn bar_3() -> OccurrenceLink {
    let occurrence = Occurrence::new(bar(3), 1).unwrap();
    OccurrenceLink::new(occurrence, PerformancePosition::new(r(8, 1)))
}

/// The first clip of the backing track opens the song.
fn opening() -> Clip {
    Clip::new(clip_id(2), take(), frames(0, 48_000), beat(0))
}

/// Two seconds of the take at bar 3, linked to that bar.
fn answer() -> Clip {
    Clip::new(clip_id(3), take(), frames(48_000, 144_000), beat(8)).with_link(bar_3())
}

/// Four bars with one clip on the lead track and the given clips on the
/// backing track. Both play from one take of ten seconds.
fn session(backing: Vec<Clip>) -> Project {
    with_lead(vec![], backing)
}

fn with_lead(added: Vec<Clip>, backing: Vec<Clip>) -> Project {
    let mut lead = vec![Clip::new(clip_id(1), take(), frames(0, 96_000), beat(0))];
    lead.extend(added);
    let rate = SampleRate::new(48_000).unwrap();
    let source = Source::new(take(), rate, 480_000).unwrap();
    let tracks = [
        Track::new(track_id(LEAD), lead).unwrap(),
        Track::new(track_id(BACKING), backing).unwrap(),
    ];
    let media = Media::new([source], tracks).unwrap();
    let timeline = Timeline::new(plain_bars(4)).unwrap();
    let id = ProjectId::new(0x7_0001).unwrap();
    Project::with_media(id, timeline, None, media).unwrap()
}

fn split(clip: ClipId, at: u64) -> Command {
    Command::SplitClip {
        clip,
        at: SourceFrame::new(at),
    }
}

fn unlink(clip: ClipId) -> Command {
    Command::UnlinkClip { clip }
}

fn add_to_lead() -> Command {
    Command::AddClip {
        track: track_id(LEAD),
        source: take(),
        range: frames(0, 48_000),
        anchor: beat(12),
        link: None,
    }
}

fn moved(clip: ClipId) -> PlacementChange {
    PlacementChange::Clip {
        track: track_id(BACKING),
        clip,
    }
}

/// The identity of the second piece that a split reported.
#[track_caller]
fn piece_of(result: &CommandResult) -> ClipId {
    match *result {
        CommandResult::ClipSplit { clip, piece } => {
            assert_eq!(clip, clip_id(3));
            piece
        }
        ref other => panic!("expected a split, got {other:?}"),
    }
}

/// The backing track after its second clip was split at two seconds.
fn in_two(piece: ClipId) -> Vec<Clip> {
    let part = |id, start, end| Clip::new(id, take(), frames(start, end), beat(8));
    vec![
        opening(),
        part(clip_id(3), 48_000, 96_000).with_link(bar_3()),
        part(piece, 96_000, 144_000).with_link(bar_3()),
    ]
}

#[test]
fn a_clip_of_the_second_track_is_split_where_it_lies() {
    let start = session(vec![opening(), answer()]);
    let committed = commit(&start, vec![split(clip_id(3), 96_000)]);
    let piece = piece_of(&committed.results[0]);
    assert_eq!(committed.after, session(in_two(piece)));
    assert_eq!(committed.placement, [moved(clip_id(3)), moved(piece)]);
    assert_eq!(committed.region, []);
}

#[test]
fn the_second_piece_lies_between_the_first_and_the_next_clip() {
    let start = session(vec![opening(), answer()]);
    let committed = commit(&start, vec![split(clip_id(2), 24_000)]);
    let CommandResult::ClipSplit { clip, piece } = committed.results[0] else {
        panic!("expected a split, got {:?}", committed.results[0]);
    };
    assert_eq!(clip, clip_id(2));
    let lane = vec![
        Clip::new(clip_id(2), take(), frames(0, 24_000), beat(0)),
        Clip::new(piece, take(), frames(24_000, 48_000), beat(0)),
        answer(),
    ];
    assert_eq!(committed.after, session(lane));
    // The clip behind them did not move.
    assert_eq!(committed.placement, [moved(clip_id(2)), moved(piece)]);
}

#[test]
fn a_clip_of_the_second_track_loses_only_its_link() {
    let start = session(vec![opening(), answer()]);
    let committed = commit(&start, vec![unlink(clip_id(3))]);
    let loose = Clip::new(clip_id(3), take(), frames(48_000, 144_000), beat(8));
    assert_eq!(committed.after, session(vec![opening(), loose]));
    let clip = clip_id(3);
    assert_eq!(committed.results, [CommandResult::ClipUnlinked { clip }]);
    assert_eq!(committed.placement, [moved(clip)]);
}

#[test]
fn a_clip_that_no_track_holds_is_unknown() {
    let start = session(vec![opening(), answer()]);
    let nowhere = clip_id(9);
    for command in [split(nowhere, 24_000), unlink(nowhere)] {
        refused(&start, vec![command], 0, Rejection::UnknownClip(nowhere));
    }
}

#[test]
fn a_new_clip_names_a_track_of_the_project() {
    let start = session(vec![opening(), answer()]);
    let track = track_id(0xa_0009);
    let command = Command::AddClip {
        track,
        source: take(),
        range: frames(0, 48_000),
        anchor: beat(12),
        link: None,
    };
    refused(&start, vec![command], 0, Rejection::UnknownTrack(track));
}

#[test]
fn a_linked_clip_holds_its_bar_where_it_is() {
    let start = session(vec![opening(), answer()]);
    let delete = |measure| Command::DeleteMeasure {
        measure: bar(measure),
    };
    let play = |order: &[u128]| Command::ChangeForm {
        order: order.iter().copied().map(bar).collect(),
    };
    let in_form = MeasureFormPlacement::InForm;
    // Each of these would move bar 3 or take it away.
    for command in [
        resize(bar(1), 3),
        resize(bar(2), 5),
        insert_bar(Some(bar(1)), in_form),
        insert_bar(Some(bar(3)), in_form),
        delete(2),
        delete(3),
        play(&[1, 2, 4]),
        play(&[2, 3, 1, 4]),
    ] {
        refused(
            &start,
            vec![command.clone()],
            0,
            Rejection::LinkedOccurrence {
                clip: clip_id(3),
                occurrence: Occurrence::new(bar(3), 1).unwrap(),
            },
        );
        // Without its link the clip lets go of the bar and stays at beat 8.
        let freed = commit(&start, vec![unlink(clip_id(3)), command]);
        let loose = Clip::new(clip_id(3), take(), frames(48_000, 144_000), beat(8));
        assert_eq!(freed.after.media(), session(vec![opening(), loose]).media());
    }
    // Bar 3 may change its length, and what follows it may change.
    for command in [
        resize(bar(3), 3),
        insert_bar(Some(bar(4)), in_form),
        insert_bar(Some(bar(1)), MeasureFormPlacement::GridOnly),
        delete(4),
        play(&[1, 2, 3, 3]),
    ] {
        let committed = commit(&start, vec![command]);
        assert_eq!(committed.after.media(), start.media());
    }
}

#[test]
fn a_clip_of_the_same_batch_has_no_identity_to_name_yet() {
    let start = session(vec![opening(), answer()]);
    let added = commit(&start, vec![add_to_lead()]);
    let CommandResult::ClipAdded { clip: new, .. } = added.results[0] else {
        panic!("expected a new clip, got {:?}", added.results[0]);
    };
    let halves = commit(&start, vec![split(clip_id(3), 96_000)]);
    let piece = piece_of(&halves.results[0]);
    for (create, follow_up, unknown) in [
        (add_to_lead(), split(new, 24_000), new),
        (add_to_lead(), unlink(new), new),
        (split(clip_id(3), 96_000), split(piece, 120_000), piece),
        (split(clip_id(3), 96_000), unlink(piece), piece),
    ] {
        refused(
            &start,
            vec![create, follow_up],
            1,
            Rejection::UnknownClip(unknown),
        );
    }
    // Once the split is committed, its second piece has a name.
    let again = commit(&halves.after, vec![unlink(piece)]);
    assert_eq!(again.placement, [moved(piece)]);
}

#[test]
fn a_reviewed_split_lands_beside_a_clip_added_to_the_other_track() {
    let start = session(vec![opening(), answer()]);
    let track = Dependency::Track(track_id(BACKING));
    let (reads, writes) = facts(&start, vec![split(clip_id(3), 96_000)]);
    // A split shows where its pieces sound, so it depends on the tempo and
    // the form. A clip without a link stays where it is.
    assert_eq!(
        reads,
        HashSet::from([track, Dependency::Tempo, Dependency::Form])
    );
    assert_eq!(writes, HashSet::from([track]));
    let (reads, writes) = facts(&start, vec![unlink(clip_id(3))]);
    assert_eq!(reads, HashSet::from([track]));
    assert_eq!(writes, HashSet::from([track]));

    let mut service = open(&start);
    let reviewed = propose(vec![split(clip_id(3), 96_000)]);
    let proposal = proposed(&accept(&mut service, 1, reviewed));
    let added = accept(&mut service, 2, edit(vec![add_to_lead()]));
    let Outcome::Edited { results, .. } = added.outcome else {
        panic!("the new clip must commit");
    };
    let CommandResult::ClipAdded { clip: new, .. } = results[0] else {
        panic!("expected a new clip, got {:?}", results[0]);
    };
    let approval = approve(&mut service, 3, proposal).unwrap();
    let Outcome::Edited { results, .. } = approval.outcome else {
        panic!("the approval must commit");
    };
    let piece = piece_of(&results[0]);
    assert_ne!(piece, new);
    let manual = || vec![Clip::new(new, take(), frames(0, 48_000), beat(12))];
    assert_eq!(service.snapshot(), &with_lead(manual(), in_two(piece)));
    // One Undo takes back the split and leaves the added clip.
    accept(&mut service, 4, Action::Undo);
    assert_eq!(
        service.snapshot(),
        &with_lead(manual(), vec![opening(), answer()])
    );
}

#[test]
fn whole_repeat_section_cannot_move_a_linked_clip() {
    let source = session(vec![opening(), answer()]);
    let repeat = |start, end| Command::SetRepeatSection {
        replace: None,
        section: Some(RepeatSection {
            start: bar(start),
            kind: RepeatSectionKind::Counted {
                end: bar(end),
                times: RepeatCount::TWICE,
            },
        }),
    };
    super::vibrato::reject_edit(
        &mut open(&source),
        vec![repeat(1, 2)],
        0,
        Rejection::LinkedOccurrence {
            clip: clip_id(3),
            occurrence: Occurrence::new(bar(3), 1).unwrap(),
        },
    );
    let after = commit(&source, vec![repeat(3, 4)]).after;
    assert_eq!(after.media(), source.media());
}
