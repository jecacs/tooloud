use super::*;
use crate::fixture::{Fixture, at, bar, hex};

fn alternate() -> RepeatSection {
    RepeatSection {
        start: bar(1),
        kind: RepeatSectionKind::Alternate {
            first: bar(2),
            second: bar(3),
            last: bar(3),
        },
    }
}

fn counted(start: u128, end: u128, times: u8) -> RepeatSection {
    RepeatSection {
        start: bar(start),
        kind: RepeatSectionKind::Counted {
            end: bar(end),
            times: RepeatCount::new(times).unwrap(),
        },
    }
}

fn grid(bars: u128) -> Timeline {
    Timeline::new(
        (1..=bars).map(|id| Measure::with_time_signature(bar(id), TimeSignature::COMMON_TIME)),
    )
    .unwrap()
}

fn project(timeline: Timeline) -> Project {
    Project::new(ProjectId::new(1).unwrap(), timeline, None).unwrap()
}

fn load_record(record: Document) -> Result<Snapshot, Error> {
    let payload = encode::<MAX_SNAPSHOT>(&record).unwrap();
    let checksum = digest(&payload);
    Snapshot::load(payload, checksum)
}

#[test]
fn legacy_unmarked_custom_form_keeps_previous_payload_above_repeat_cap() {
    let original = Fixture::shared(120).project;
    let timeline = original
        .timeline()
        .clone()
        .with_tempo(TempoMap::default())
        .with_form([3, 1, 2, 1].into_iter().cycle().take(4097).map(bar))
        .unwrap();
    let legacy = Project::new(original.id(), timeline, original.score().cloned()).unwrap();
    let saved = Snapshot::new(legacy.clone()).unwrap();
    assert_eq!(
        hex(&saved.digest),
        "5a85f9e1513fcbbc7e3b1cf580a650f5441891c6f6dd259959a59a2125f6225a"
    );
    let reopened = Snapshot::load(saved.payload.to_vec(), saved.digest).unwrap();
    assert_eq!(reopened.payload, saved.payload);
    assert_eq!(reopened.project, legacy);
    assert!(reopened.project.timeline().repeat_sections().is_none());
}

#[test]
fn marked_record_is_exact_and_rejects_malformed_sections() {
    let basis = grid(5)
        .with_section_labels([(bar(4), SectionLabel::new("Bridge").unwrap())])
        .unwrap();
    let groups = [alternate(), counted(4, 4, 3)];
    let timeline = basis.with_repeat_sections(&groups).unwrap();
    let marked = project(timeline.clone());
    let saved = Snapshot::new(marked.clone()).unwrap();
    let opened = Snapshot::load(saved.payload.to_vec(), saved.digest).unwrap();
    assert_eq!(opened.payload, saved.payload);
    assert_eq!(opened.project, marked);
    assert_eq!(
        opened.project.timeline().form().collect::<Vec<_>>(),
        [1, 2, 1, 3, 4, 4, 4, 5].map(bar)
    );
    assert_eq!(
        opened.project.timeline().repeat_sections(),
        Some(groups.to_vec())
    );
    assert_eq!(
        opened
            .project
            .timeline()
            .section_label(bar(4))
            .unwrap()
            .as_str(),
        "Bridge"
    );

    let wire = std::str::from_utf8(&saved.payload).unwrap();
    let (prefix, groups) = wire.split_once(r#","repeat_sections":"#).unwrap();
    let groups = groups.strip_suffix('}').unwrap();
    let (alt, count) = groups
        .strip_prefix('[')
        .unwrap()
        .strip_suffix(']')
        .unwrap()
        .split_once("},{")
        .unwrap();
    let alt = format!("{alt}}}");
    let count = format!("{{{count}");
    let load = |replacement: &str| {
        let payload = format!(r#"{prefix},"repeat_sections":{replacement}}}"#).into_bytes();
        let checksum = digest(&payload);
        Snapshot::load(payload, checksum)
    };
    for bad in [
        "null".into(),
        format!(
            "[{alt},{}]",
            count.replace(r#""times":3"#, r#""times":null"#)
        ),
        format!(
            "[{alt},{}]",
            count.replace(r#""times":3"#, r#""times":3,"times":3"#)
        ),
        format!(
            "[{alt},{}]",
            count.replace(r#""times":3"#, r#""times":3,"extra":false"#)
        ),
        format!("[{alt},{}]", count.replace("counted", "unknown")),
        format!(r#"[["alternate"],{count}]"#),
        format!(
            "[{}]",
            std::iter::repeat_n(count.as_str(), 4097)
                .collect::<Vec<_>>()
                .join(",")
        ),
    ] {
        assert!(matches!(load(&bad), Err(Error::Json(_))), "{bad}");
    }
    assert!(matches!(
        load("[]"),
        Err(Error::Invalid("empty repeat sections"))
    ));
    assert!(matches!(
        load(&format!("[{alt},{alt}]")),
        Err(Error::Structure(StructureError::RepeatSectionOverlap))
    ));
    assert!(matches!(
        load(&format!("[{count},{alt}]")),
        Err(Error::Structure(StructureError::InvalidRepeatSection))
    ));
    let unknown = format!("{:032x}", 1234);
    let known = hex(&bar(3).to_bytes());
    assert!(matches!(
        load(&format!("[{},{}]", alt.replace(&known, &unknown), count)),
        Err(Error::Structure(StructureError::UnknownRepeatMeasure(_)))
    ));
    assert!(matches!(
        load(&format!(
            "[{alt},{}]",
            count.replace(r#""times":3"#, r#""times":1"#)
        )),
        Err(Error::Value(ValueError::InvalidRepeatCount(1)))
    ));

    let mut record = Document::from_project(&marked).unwrap();
    record.form.0.swap(1, 2);
    assert!(matches!(
        load_record(record),
        Err(Error::Invalid("repeat sections disagree with form"))
    ));

    let inconsistent = project(timeline.with_form([1, 2, 3, 4, 5].map(bar)).unwrap());
    assert!(matches!(
        Snapshot::new(inconsistent),
        Err(Error::Unsupported(
            "authored repeat markers or written tempos"
        ))
    ));
    let incomplete = project(
        basis
            .with_repeat_markers([RepeatMarker::new(
                bar(1),
                BarlineStart::RepeatStart,
                BarlineEnd::Normal,
                None,
            )])
            .unwrap(),
    );
    assert!(matches!(
        Snapshot::new(incomplete),
        Err(Error::Unsupported(
            "authored repeat markers or written tempos"
        ))
    ));
}

#[test]
fn marked_snapshot_enforces_the_measured_constant_tempo_profile() {
    let grid = grid(5);
    let origin = TempoChange::new(PerformancePosition::ORIGIN, TempoMark::DEFAULT);
    let next = PerformancePosition::new(Rational::new(4, 1).unwrap());
    let equal = TempoMap::new([origin, TempoChange::new(next, TempoMark::DEFAULT)]).unwrap();
    let timeline = grid
        .clone()
        .with_tempo(equal.clone())
        .with_repeat_sections(&[alternate()])
        .unwrap();
    let marked = project(timeline.clone());
    let saved = Snapshot::new(marked.clone()).unwrap();
    let reopened = Snapshot::load(saved.payload.to_vec(), saved.digest).unwrap();
    assert_eq!(reopened.project.timeline().tempo(), &equal);

    let different = TempoMark::quarter(Rational::new(90, 1).unwrap()).unwrap();
    let variable = TempoMap::new([origin, TempoChange::new(next, different)]).unwrap();
    let mut record = Document::from_project(&marked).unwrap();
    record.tempos.0[1].per_minute = different.per_minute().into();
    assert!(matches!(
        load_record(record),
        Err(Error::Unsupported("marked repeat project profile"))
    ));
    assert!(matches!(
        Snapshot::new(project(timeline.clone().with_tempo(variable))),
        Err(Error::Unsupported("marked repeat project profile"))
    ));

    let mut record = Document::from_project(&marked).unwrap();
    record.measures.0[1].meter = None;
    assert!(matches!(
        load_record(record),
        Err(Error::Unsupported("marked repeat project profile"))
    ));
    let written = timeline
        .clone()
        .with_written_tempos([WrittenTempo::new(at(1, 0), different)])
        .unwrap();
    assert!(matches!(
        Snapshot::new(project(written)),
        Err(Error::Unsupported(
            "authored repeat markers or written tempos"
        ))
    ));

    let media = Media::new([], [Track::new(TrackId::new(2).unwrap(), []).unwrap()]).unwrap();
    let with_media = Project::with_media(marked.id(), timeline, None, media).unwrap();
    assert!(matches!(
        Snapshot::new(with_media),
        Err(Error::Unsupported("marked repeat project profile"))
    ));
    let mut record = Document::from_project(&marked).unwrap();
    record
        .tracks
        .0
        .push(TrackRecord::from_track(&Track::new(TrackId::new(2).unwrap(), []).unwrap()).unwrap());
    assert!(matches!(
        load_record(record),
        Err(Error::Unsupported("marked repeat project profile"))
    ));
}

#[test]
fn marked_form_refuses_expansion_past_4096_even_when_stored_order_is_short() {
    let last = grid(32)
        .with_repeat_sections(&[counted(1, 16, 255)])
        .unwrap();
    assert_eq!(last.form().len(), 4096);
    let too_large = grid(33)
        .with_repeat_sections(&[counted(1, 16, 255)])
        .unwrap();
    assert_eq!(too_large.form().len(), 4097);
    assert!(matches!(
        Snapshot::new(project(too_large)),
        Err(Error::Limit("repeat form"))
    ));

    let basis = grid(33);
    let mut record = Document::from_project(&project(basis)).unwrap();
    record.repeat_sections = Some(List(vec![counted(1, 16, 255).into()]));
    assert_eq!(record.form.0.len(), 33);
    assert!(matches!(
        load_record(record),
        Err(Error::Limit("repeat form"))
    ));
}

#[test]
fn marked_reader_rechecks_written_transition_adjacency_on_every_visit() {
    let written = grid(4);
    let voice_number = VoiceNumber::new(1).unwrap();
    let string = StringNumber::new(1).unwrap();
    let note = |id, step, fret| {
        Note::fretted(
            NoteId::new(id).unwrap(),
            SpelledPitch::new(step, Alteration::Natural, 4).unwrap(),
            Fingering::new(string, Fret::new(fret)),
        )
    };
    let from = note(24, Step::E, 0);
    let to = note(25, Step::G, 3);
    let link = FrettedTransition::new(from.id(), to.id(), TransitionKind::HammerOn);
    let events = [
        Event::new(
            EventId::new(21).unwrap(),
            at(1, 3),
            crate::fixture::quarter(),
            from,
        )
        .unwrap(),
        Event::new(
            EventId::new(22).unwrap(),
            at(2, 0),
            crate::fixture::quarter(),
            to,
        )
        .unwrap(),
    ];
    let staff = Staff::new(
        StaffId::new(11).unwrap(),
        [Voice::new(voice_number, events).unwrap()],
    )
    .unwrap();
    let part = Part::new(
        PartId::new(10).unwrap(),
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff],
    )
    .unwrap();
    let score = Score::new([part])
        .unwrap()
        .with_transitions([link])
        .unwrap();

    let save_with = |timeline| {
        let project =
            Project::new(ProjectId::new(1).unwrap(), timeline, Some(score.clone())).unwrap();
        let snapshot = Snapshot::new(project).unwrap();
        let loaded = Snapshot::load(snapshot.payload.to_vec(), snapshot.digest).unwrap();
        assert_eq!(loaded.project.score().unwrap().transitions(), &[link]);
        loaded
    };
    let linear = save_with(written.clone());
    save_with(written.with_repeat_sections(&[counted(1, 2, 3)]).unwrap());

    // The form agrees exactly with its sections but bar 2 is skipped on
    // the second visit to bar 1, so the existing Hammer-on is invalid.
    let mut record = Document::from_project(&linear.project).unwrap();
    record.repeat_sections = Some(List(vec![alternate().into()]));
    record.form = List([1, 2, 1, 3, 4].map(|id| Hex(bar(id).to_bytes())).to_vec());
    assert!(matches!(
        load_record(record),
        Err(Error::Structure(StructureError::InvalidTransition))
    ));
}
