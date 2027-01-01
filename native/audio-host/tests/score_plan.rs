#[path = "../fixtures/score_passage.rs"]
mod score_passage;

use std::collections::BTreeMap;
use std::sync::Arc;

use librecompose_audio_handoff::{Callback, Polling, Report, SharedRegion};
use librecompose_audio_host::lifecycle::{Lifecycle, RestoredWorker, ScannerSnapshot};
use librecompose_audio_host::score::{
    ActivationError, Compilation, FrettedTechnique, ScoreHandoff, ScoreLifecycle, Settings,
};
use librecompose_audio_host::{
    Config, Context, Descriptor, DeviceFrame, Event, EventKind, FrameMap, Plan, Prepared,
    ProjectFrame, Recipient, Trace, VERSION,
};
use librecompose_playback_plan::Diagnostic;
use librecompose_project_core::{
    Action, Command, CommandService, Fingering, Fret, KeySignature, NoteId, OperationId,
    Playability, PlaybackEvent, Project, Request, SampleRate, StringNumber,
};

use score_passage::{
    EPOCH, PROJECT, PROJECT_RAW, SESSION, SESSION_RAW, TARGETS, TRACE_CAPACITY, document, passage,
    q, settings, setup,
};

const MAP: FrameMap = FrameMap {
    device: DeviceFrame(0),
    project: ProjectFrame(0),
};

type ObservedEvent = (u64, Recipient, EventKind);
type KeySpan = (u64, u64, u8);
type Region = Arc<SharedRegion>;

#[derive(Default)]
struct Observed {
    events: Vec<ObservedEvent>,
    clips: Vec<(u128, Recipient, u64, u64, usize)>,
    blocks: Vec<(u64, librecompose_project_core::Rational, u32, (u8, u8))>,
}

fn open(project: &Project, rate: SampleRate, period: usize) -> ScoreHandoff<Region, Polling> {
    let setup = setup(rate.hertz(), period);
    let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
    ScoreLifecycle::open(
        setup,
        region,
        Polling::new(),
        document(project),
        project,
        SESSION,
    )
    .unwrap()
}

fn drive(
    callback: &mut Callback<Region, Polling>,
    worker: &mut RestoredWorker<Region>,
    end: u64,
    period: usize,
) -> Observed {
    let silence = vec![0.0; period];
    let mut left = vec![0.0; period];
    let mut right = vec![0.0; period];
    let mut observed = Observed::default();
    let mut block_end = 0;
    for first in (0..=end + u64::try_from(period).unwrap()).step_by(period) {
        let Report::Period(report) = callback.period(
            first,
            period,
            &[silence.as_slice(); 2],
            &mut [&mut left, &mut right],
        ) else {
            panic!("synthetic period refused at {first}");
        };
        let completed = worker.run().unwrap();
        assert_eq!(completed.given.sequence, report.sequence);
        assert!(completed.returned);
        assert_eq!(completed.status, Ok(()));
        // The recorder drops only after filling its buffer. Drain every period.
        assert!(worker.trace().len() < TRACE_CAPACITY);

        let mut origin = None;
        for entry in worker.trace() {
            match *entry {
                Trace::Block {
                    device,
                    project,
                    frames,
                    quarter,
                    tempo_qpm,
                    meter,
                } => {
                    assert_eq!(device.0, block_end);
                    assert_eq!(i64::try_from(device.0), Ok(project.0));
                    assert!((1..=256).contains(&frames));
                    block_end += u64::try_from(frames).unwrap();
                    origin = Some(device.0);
                    observed.blocks.push((device.0, quarter, tempo_qpm, meter));
                }
                Trace::Reset { device, stopped } => {
                    assert!(stopped);
                    assert_eq!(device.0, end);
                    origin = Some(device.0);
                }
                Trace::Event {
                    recipient,
                    offset,
                    kind,
                } => {
                    observed.events.push((
                        origin.unwrap() + u64::try_from(offset).unwrap(),
                        recipient,
                        kind,
                    ));
                }
                Trace::Clip {
                    source,
                    recipient,
                    offset,
                    source_start,
                    frames,
                } => {
                    let frame = origin.unwrap() + u64::try_from(offset).unwrap();
                    observed
                        .clips
                        .push((source, recipient, frame, source_start.0, frames));
                }
                Trace::Gap { .. } => panic!("unexpected gap"),
            }
        }
        worker.clear_trace();
    }
    assert_eq!(block_end, end);
    assert_eq!(worker.readback().held_keys, 0);
    assert_eq!(worker.readback().sustained_channels, 0);
    for recipient in [Recipient::First, Recipient::Second] {
        assert_eq!(
            observed
                .events
                .iter()
                .filter(|event| **event == (end, recipient, EventKind::Stop))
                .count(),
            1
        );
    }
    observed
}

fn spans(events: &[ObservedEvent]) -> Vec<KeySpan> {
    let mut active = BTreeMap::new();
    let mut spans = Vec::new();
    for &(frame, recipient, kind) in events {
        match kind {
            EventKind::Attack { channel, key } => {
                assert!(active.insert((recipient, channel, key), frame).is_none());
            }
            EventKind::Release { channel, key } => {
                let start = active.remove(&(recipient, channel, key)).unwrap();
                spans.push((start, frame, key));
            }
            _ => {}
        }
    }
    assert!(active.is_empty());
    spans.sort_unstable();
    spans
}

const ORACLE_48: [KeySpan; 9] = [
    (0, 24_000, 64),
    (48_000, 72_000, 59),
    (48_000, 72_000, 64),
    (96_000, 120_000, 48),
    (96_000, 120_000, 60),
    (96_000, 120_000, 64),
    (384_000, 504_000, 64),
    (504_000, 534_000, 64),
    (834_000, 864_000, 64),
];

fn quarter_release_control(project: &Project, rate: SampleRate) -> Prepared {
    let tempo = project.timeline().tempo();
    let end = tempo.frame(project.timeline().end(), rate).unwrap().get();
    let events = project.playback(rate).unwrap();
    let mut markers = Vec::new();
    for entry in events.events() {
        let PlaybackEvent::Attack {
            note,
            position,
            frame,
            ..
        } = *entry
        else {
            continue;
        };
        let key = project
            .describe_note(note)
            .unwrap()
            .attack()
            .midi()
            .unwrap();
        let release = tempo
            .frame(position.checked_add(q(1, 1).quarters()).unwrap(), rate)
            .unwrap()
            .get();
        markers.push(Event {
            at: ProjectFrame(frame.get()),
            recipient: Recipient::First,
            kind: EventKind::Attack { channel: 0, key },
        });
        if release < end {
            markers.push(Event {
                at: ProjectFrame(release),
                recipient: Recipient::First,
                kind: EventKind::Release { channel: 0, key },
            });
        }
    }
    markers.sort_by_key(|event| event.at);
    Prepared::new(Plan {
        descriptor: Descriptor {
            version: VERSION,
            project: PROJECT_RAW,
            session: SESSION_RAW,
            revision: 0,
            epoch: EPOCH,
            rate: rate.hertz(),
            plan: 1,
            graph_revision: 1,
            audio_revision: 1,
            targets: TARGETS,
            latency: 0,
            sources: vec![],
        },
        start: ProjectFrame(0),
        end: ProjectFrame(end),
        contexts: tempo
            .changes()
            .iter()
            .map(|change| {
                let at = ProjectFrame(tempo.frame(change.at(), rate).unwrap().get());
                Context {
                    at,
                    project: at,
                    quarter: change.at().quarters(),
                    tempo_qpm: u32::try_from(change.mark().quarters_per_minute().numerator())
                        .unwrap(),
                    meter: (4, 4),
                    jump: false,
                }
            })
            .collect(),
        clips: vec![],
        config: Config {
            capacity: 256,
            period_capacity: 1024,
            event_capacity: 64,
            trace_capacity: TRACE_CAPACITY,
        },
        events: markers,
    })
    .unwrap()
}

#[test]
fn quarter_release_negative_control() {
    let rate = SampleRate::new(48_000).unwrap();
    let project = passage(rate, 120, false, 1);
    let setup = setup(48_000, 1024);
    let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
    let mut handoff = Lifecycle::open(setup, region, Polling::new(), document(&project)).unwrap();
    let scanner = ScannerSnapshot::new(TARGETS);
    let starting = handoff
        .owner
        .prepare(
            quarter_release_control(&project, rate),
            MAP,
            &scanner,
            settings(rate, false).saved,
        )
        .unwrap();
    let (mut worker, acknowledgment) = starting.restore().unwrap();
    handoff.owner.acknowledge(&acknowledgment).unwrap();
    let observed = drive(&mut handoff.callback, &mut worker, 864_000, 1024);
    let mut wrong = ORACLE_48;
    wrong[6].1 = 414_000;
    assert_eq!(spans(&observed.events), wrong);
    assert_ne!(spans(&observed.events), ORACLE_48);
    handoff.owner.stop();
    handoff.owner.retire(worker.return_to_owner()).unwrap();
}

const ORACLE_44: [KeySpan; 9] = [
    (0, 22_050, 64),
    (44_100, 66_150, 59),
    (44_100, 66_150, 64),
    (88_200, 110_250, 48),
    (88_200, 110_250, 60),
    (88_200, 110_250, 64),
    (352_800, 463_050, 64),
    (463_050, 490_613, 64),
    (766_238, 793_800, 64),
];

fn run_passage(project: &Project, rate: SampleRate, period: usize, oracle: [KeySpan; 9]) {
    let mut handoff = open(project, rate, period);
    let older = handoff
        .owner
        .request(project, settings(rate, false))
        .unwrap()
        .compile()
        .unwrap();
    let current = handoff
        .owner
        .request(project, settings(rate, false))
        .unwrap()
        .compile()
        .unwrap();
    assert_eq!(older.score(), current.score());
    assert!(older.descriptor().plan < current.descriptor().plan);
    let note = NoteId::new(1).unwrap();
    let g1 = current
        .score()
        .notes()
        .iter()
        .filter(|entry| entry.segments[0].id.note == note)
        .collect::<Vec<_>>();
    assert_eq!(g1.len(), 1);
    assert_eq!(g1[0].key, oracle[0].2);

    let scanner = ScannerSnapshot::new(TARGETS);
    assert!(matches!(
        handoff.owner.start(older, &scanner),
        Err(ActivationError::StaleGeneration)
    ));
    let end = oracle[8].1;
    let generation = current.descriptor().plan;
    let (mut worker, acknowledgment) = handoff
        .owner
        .start(current, &scanner)
        .unwrap()
        .restore()
        .unwrap();
    handoff
        .owner
        .acknowledge(&acknowledgment, &scanner)
        .unwrap();
    let observed = drive(&mut handoff.callback, &mut worker, end, period);
    assert_eq!(spans(&observed.events), oracle);
    for &(frame, quarter, tempo, meter) in &observed.blocks {
        let (anchor_frame, anchor_beat, expected_tempo) = if frame < oracle[6].0 {
            (0, 0, 120)
        } else {
            (oracle[6].0, 16, 96)
        };
        let elapsed = i64::try_from(frame - anchor_frame).unwrap();
        let denominator = u64::from(rate.hertz()) * 60;
        let expected = q(anchor_beat, 1)
            .quarters()
            .checked_add(q(elapsed * i64::from(expected_tempo), denominator).quarters())
            .unwrap();
        assert_eq!((quarter, tempo, meter), (expected, expected_tempo, (4, 4)));
    }
    let boundary: Vec<_> = observed
        .events
        .iter()
        .filter(|entry| entry.0 == oracle[7].0)
        .map(|entry| entry.2)
        .collect();
    assert_eq!(
        boundary,
        [
            EventKind::Release {
                channel: 0,
                key: 64
            },
            EventKind::Attack {
                channel: 0,
                key: 64
            },
        ]
    );

    println!(
        "rate={} period={period} generation={generation} spans={:?} terminal_stops=2",
        rate.hertz(),
        spans(&observed.events)
    );
    handoff.owner.cancel();
    handoff.owner.retire(worker.return_to_owner()).unwrap();
}

#[test]
fn shared_passage() {
    let rate = SampleRate::new(48_000).unwrap();
    let mut service = CommandService::open(passage(rate, 120, false, 1), SESSION);
    for (hz, oracle) in [(48_000, ORACLE_48), (44_100, ORACLE_44)] {
        for period in [64, 127, 256, 1024] {
            run_passage(
                service.snapshot(),
                SampleRate::new(hz).unwrap(),
                period,
                oracle,
            );
        }
    }

    let scanner = ScannerSnapshot::new(TARGETS);
    let mut obsolete_owner = open(service.snapshot(), rate, 1024);
    let obsolete = obsolete_owner
        .owner
        .request(service.snapshot(), settings(rate, false))
        .unwrap()
        .compile()
        .unwrap();
    let request = |operation, expected, action| Request {
        project: PROJECT,
        session: SESSION,
        expected,
        operation: OperationId::new(operation).unwrap(),
        action,
    };
    service
        .submit(request(
            1,
            service.revision(),
            Action::Edit {
                commands: vec![Command::ChangeFret {
                    note: NoteId::new(1).unwrap(),
                    fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(2)),
                    key: KeySignature::new(1).unwrap(),
                }],
                playability: Playability::Report,
            },
        ))
        .unwrap();
    obsolete_owner.owner.observe(service.snapshot()).unwrap();
    assert!(matches!(
        obsolete_owner.owner.start(obsolete, &scanner),
        Err(ActivationError::StaleGeneration)
    ));
    assert!(obsolete_owner.owner.acknowledged().is_none());

    let mut edited = ORACLE_48;
    edited[0].2 = 66;
    run_passage(service.snapshot(), rate, 1024, edited);

    service
        .submit(request(2, service.revision(), Action::Undo))
        .unwrap();
    run_passage(service.snapshot(), rate, 1024, ORACLE_48);

    let undo_plan = obsolete_owner
        .owner
        .request(service.snapshot(), settings(rate, false))
        .unwrap()
        .compile()
        .unwrap();
    service
        .submit(request(3, service.revision(), Action::Redo))
        .unwrap();
    obsolete_owner.owner.observe(service.snapshot()).unwrap();
    assert!(matches!(
        obsolete_owner.owner.start(undo_plan, &scanner),
        Err(ActivationError::StaleGeneration)
    ));
    run_passage(service.snapshot(), rate, 1024, edited);
}

fn play_custom(
    project: &Project,
    settings: librecompose_audio_host::score::Settings,
    period: usize,
    stop: Option<u64>,
) -> Observed {
    let scanner = ScannerSnapshot::new(settings.targets);
    let mut handoff = open(project, settings.rate, period);
    let plan = handoff
        .owner
        .request(project, settings)
        .unwrap()
        .compile()
        .unwrap();
    let end = u64::try_from(plan.score().end_frame().get()).unwrap();
    let (mut worker, acknowledgment) = handoff
        .owner
        .start(plan, &scanner)
        .unwrap()
        .restore()
        .unwrap();
    handoff
        .owner
        .acknowledge(&acknowledgment, &scanner)
        .unwrap();
    if let Some(at) = stop {
        assert!(worker.request_stop(DeviceFrame(at)));
    }
    let trace = drive(
        &mut handoff.callback,
        &mut worker,
        stop.unwrap_or(end),
        period,
    );
    handoff.owner.cancel();
    handoff.owner.retire(worker.return_to_owner()).unwrap();
    trace
}

fn guitar_only(rate: SampleRate) -> librecompose_audio_host::score::Settings {
    let mut settings = settings(rate, false);
    settings.parts.truncate(1);
    settings
}

#[test]
fn rejected_snapshots_leave_current_native_tickets_startable() {
    use librecompose_project_core::ProjectId;

    let rate = SampleRate::new(48_000).unwrap();
    let scanner = ScannerSnapshot::new(TARGETS);
    let older = passage(rate, 120, false, 1);
    let foreign_id = ProjectId::new(PROJECT_RAW + 1).unwrap();
    let foreign =
        Project::new(foreign_id, older.timeline().clone(), older.score().cloned()).unwrap();
    let edit = |project: Project| {
        let project_id = project.id();
        let mut service = CommandService::open(project, SESSION);
        service
            .submit(Request {
                project: project_id,
                session: SESSION,
                expected: service.revision(),
                operation: OperationId::new(1).unwrap(),
                action: Action::Edit {
                    commands: vec![Command::ChangeFret {
                        note: NoteId::new(1).unwrap(),
                        fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(2)),
                        key: KeySignature::new(1).unwrap(),
                    }],
                    playability: Playability::Report,
                },
            })
            .unwrap();
        service.snapshot().clone()
    };
    let current = edit(older.clone());
    let foreign = edit(foreign);
    assert_eq!(current.revision().get(), 1);
    assert_eq!(foreign.revision(), current.revision());
    for rejected in [&foreign, &older] {
        for request in [false, true] {
            let mut handoff = open(&older, rate, 1024);
            handoff.owner.observe(&current).unwrap();
            let valid = activation_compile(&mut handoff, &current, settings(rate, false));
            let refusal = if request {
                handoff.owner.request(rejected, settings(rate, false)).err()
            } else {
                handoff.owner.observe(rejected).err()
            };
            assert_eq!(refusal, Some(ActivationError::Document));
            assert!(handoff.owner.acknowledged().is_none());
            let descriptor = valid.descriptor().clone();
            let (mut worker, acknowledgment) = handoff
                .owner
                .start(valid, &scanner)
                .unwrap()
                .restore()
                .unwrap();
            handoff
                .owner
                .acknowledge(&acknowledgment, &scanner)
                .unwrap();
            assert_eq!(handoff.owner.acknowledged(), Some(&descriptor));
            let observed = drive(&mut handoff.callback, &mut worker, 864_000, 1024);
            assert!(spans(&observed.events).contains(&(0, 24_000, 66)));
            handoff.owner.cancel();
            handoff.owner.retire(worker.return_to_owner()).unwrap();
        }
    }
}

#[test]
fn native_refuses_each_unrealized_fretted_gesture_at_start() {
    use librecompose_project_core::{
        Capo, Clef, FrettedArticulation, FrettedBend, FrettedNote, FrettedTransition,
        FrettedVibrato, InstrumentAssignment, Note, NoteContent, NoteValue, Part, Score, Step,
        TransitionKind,
    };
    use score_passage::{GUITAR, at, bar, bars, event, pitch, staff};

    let rate = SampleRate::new(48_000).unwrap();
    let scanner = ScannerSnapshot::new(TARGETS);
    let tone = NoteId::new(2).unwrap();
    let fret = |fret| Fingering::new(StringNumber::new(1).unwrap(), Fret::new(fret));
    let hammer = FrettedTransition::new(tone, NoteId::new(3).unwrap(), TransitionKind::HammerOn);
    let cases = [
        FrettedTechnique::Bend(tone),
        FrettedTechnique::NoteVibrato(tone),
        FrettedTechnique::TremoloBarVibrato(librecompose_project_core::EventId::new(2).unwrap()),
        FrettedTechnique::TremoloPicking {
            note: tone,
            articulation: FrettedArticulation::TremoloEighth,
        },
        FrettedTechnique::TremoloPicking {
            note: tone,
            articulation: FrettedArticulation::TremoloSixteenth,
        },
        FrettedTechnique::TremoloPicking {
            note: tone,
            articulation: FrettedArticulation::TremoloThirtySecond,
        },
        FrettedTechnique::Transition(hammer),
    ];
    for technique in cases {
        let marked = FrettedNote::new(pitch(Step::G, 4), fret(3));
        let marked = match technique {
            FrettedTechnique::Bend(_) => {
                marked.with_bend(Some(FrettedBend::new(&[[0, 0], [100, 2]]).unwrap()))
            }
            FrettedTechnique::NoteVibrato(_) => marked.with_vibrato(Some(FrettedVibrato::Slight)),
            FrettedTechnique::TremoloPicking { articulation, .. } => {
                marked.with_articulation(Some(articulation))
            }
            _ => marked,
        };
        let first = Note::fretted(NoteId::new(1).unwrap(), pitch(Step::E, 4), fret(0));
        let marked = Note::new(tone, NoteContent::Fretted(marked));
        let mut marked = event(2, at(2, 0), NoteValue::Quarter, &[marked]);
        if matches!(technique, FrettedTechnique::TremoloBarVibrato(_)) {
            marked = marked.with_tremolo_bar_vibrato(Some(FrettedVibrato::Wide));
        }
        let target = Note::fretted(NoteId::new(3).unwrap(), pitch(Step::A, 4), fret(5));
        let guitar = Part::new(
            GUITAR,
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            [staff(
                1,
                Clef::TrebleOctaveDown,
                [
                    event(1, at(1, 0), NoteValue::Quarter, &[first]),
                    marked,
                    event(3, at(2, 1), NoteValue::Quarter, &[target]),
                ],
            )],
        )
        .unwrap();
        let mut score = Score::new([guitar]).unwrap();
        if let FrettedTechnique::Transition(edge) = technique {
            score = score.with_transitions([edge]).unwrap();
        }
        let project = score_project(bars(2), score.clone());
        let mut handoff = open(&project, rate, 1024);
        let valid = activation_compile(&mut handoff, &project, guitar_only(rate));
        assert_eq!(valid.unsupported_fretted_technique(), Some(technique));
        let earlier = activation_compile(&mut handoff, &project, guitar_only(rate));
        assert_eq!(
            handoff.owner.start(valid, &scanner).err(),
            Some(ActivationError::StaleGeneration)
        );
        assert_eq!(
            handoff.owner.start(earlier, &scanner).err(),
            Some(ActivationError::UnsupportedFrettedTechnique(technique)),
        );
        assert!(handoff.owner.acknowledged().is_none());

        let omitted_form = bars(2).with_form([bar(1), bar(1)]).unwrap();
        if matches!(technique, FrettedTechnique::Transition(_)) {
            // The core requires valid performed visits to both endpoints of a written transition.
            assert!(matches!(
                Project::new(PROJECT, omitted_form, Some(score)),
                Err(librecompose_project_core::StructureError::InvalidTransition),
            ));
            continue;
        }
        let omitted = score_project(omitted_form, score);
        let observed = play_custom(&omitted, guitar_only(rate), 1024, None);
        assert_eq!(
            spans(&observed.events),
            [(0, 24_000, 64), (96_000, 120_000, 64)]
        );
    }
}

#[test]
fn native_preserves_performed_harmonic_pitch_and_supported_releases() {
    use librecompose_project_core::{
        Capo, Clef, FrettedArticulation, FrettedNote, InstrumentAssignment, Note, NoteContent,
        NoteValue, Part, Score, Step, Tie,
    };
    use score_passage::{GUITAR, at, bars, event, pitch, staff};

    let note = |id, step, string, fret, articulation, ring, palm| {
        Note::new(
            NoteId::new(id).unwrap(),
            NoteContent::Fretted(
                FrettedNote::new(
                    pitch(step, 4),
                    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret)),
                )
                .with_articulation(articulation)
                .with_let_ring(ring)
                .with_palm_mute(palm),
            ),
        )
    };
    let quarter = |id, bar, beat, note| event(id, at(bar, beat), NoteValue::Quarter, &[note]);
    let events = [
        quarter(
            1,
            1,
            0,
            note(
                1,
                Step::B,
                1,
                7,
                Some(FrettedArticulation::NaturalHarmonic),
                false,
                false,
            ),
        ),
        quarter(
            2,
            1,
            1,
            note(
                2,
                Step::G,
                1,
                3,
                Some(FrettedArticulation::ArtificialHarmonic),
                false,
                false,
            ),
        ),
        quarter(
            3,
            1,
            2,
            note(
                3,
                Step::G,
                1,
                3,
                Some(FrettedArticulation::Staccato),
                false,
                false,
            ),
        ),
        quarter(4, 1, 3, note(4, Step::G, 1, 3, None, false, true)),
        quarter(5, 2, 0, note(5, Step::G, 1, 3, None, true, false)),
        quarter(6, 2, 1, note(6, Step::E, 2, 5, None, false, false)),
        quarter(7, 2, 2, note(7, Step::G, 1, 3, None, false, false)),
        quarter(8, 2, 3, note(8, Step::G, 1, 3, None, false, false)),
    ];
    let guitar = Part::new(
        GUITAR,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff(1, Clef::TrebleOctaveDown, events)],
    )
    .unwrap();
    let score = Score::new([guitar])
        .unwrap()
        .with_ties([Tie::new(NoteId::new(7).unwrap(), NoteId::new(8).unwrap())])
        .unwrap();
    let rate = SampleRate::new(48_000).unwrap();
    let observed = play_custom(
        &score_project(bars(2), score),
        guitar_only(rate),
        1024,
        None,
    );
    assert_eq!(
        spans(&observed.events),
        [
            (0, 24_000, 83),
            (24_000, 48_000, 79),
            (48_000, 60_000, 67),
            (72_000, 84_000, 67),
            (96_000, 144_000, 67),
            (120_000, 144_000, 64),
            (144_000, 192_000, 67),
        ],
    );
}

fn score_project(
    timeline: librecompose_project_core::Timeline,
    score: librecompose_project_core::Score,
) -> Project {
    Project::new(PROJECT, timeline, Some(score)).unwrap()
}

fn stroke_project(performed: bool) -> Project {
    use librecompose_project_core::{
        Capo, Clef, InstrumentAssignment, Note, NoteValue, Part, Score, Step,
    };
    use score_passage::{GUITAR, at, bar, bars, event, pitch, staff};

    let guitar = Part::new(
        GUITAR,
        InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
        [staff(
            1,
            Clef::TrebleOctaveDown,
            [1, 2].map(|id| {
                let note = Note::fretted(
                    NoteId::new(id).unwrap(),
                    pitch(Step::E, 4),
                    Fingering::new(StringNumber::new(1).unwrap(), Fret::OPEN),
                );
                event(id, at(id, 0), NoteValue::Quarter, &[note])
            }),
        )],
    )
    .unwrap();
    let form = [bar(1), bar(if performed { 2 } else { 1 })];
    score_project(
        bars(2).with_form(form).unwrap(),
        Score::new([guitar]).unwrap(),
    )
}

fn written_grace(measure: u128) -> Command {
    use librecompose_project_core::{
        GraceKind, NoteInput, NoteValue, StaffId, VoiceNumber, VoiceSlot,
    };
    use score_passage::{at, value};

    Command::InsertGraceNote {
        voice: VoiceSlot::new(StaffId::new(1).unwrap(), VoiceNumber::new(1).unwrap()),
        position: at(measure, 0),
        sequence: 0,
        kind: GraceKind::Acciaccatura,
        value: value(NoteValue::Eighth),
        input: NoteInput::Fret {
            fingering: Fingering::new(StringNumber::new(1).unwrap(), Fret::new(2)),
            key: KeySignature::new(0).unwrap(),
        },
    }
}

fn written_tempo(qpm: i64) -> Command {
    Command::SetWrittenTempo {
        position: score_passage::at(1, 0),
        mark: score_passage::tempo(qpm),
    }
}

fn written_intent_cases() -> [(Vec<Command>, Diagnostic); 3] {
    use librecompose_project_core::{BarlineEnd, BarlineStart, RepeatCount, RepeatMarker};
    use score_passage::bar;

    [
        (
            vec![
                Command::SetRepeatMarkers {
                    marker: RepeatMarker::new(
                        bar(1),
                        BarlineStart::RepeatStart,
                        BarlineEnd::Normal,
                        None,
                    ),
                },
                Command::SetRepeatMarkers {
                    marker: RepeatMarker::new(
                        bar(2),
                        BarlineStart::Normal,
                        BarlineEnd::RepeatEnd {
                            times: RepeatCount::TWICE,
                        },
                        None,
                    ),
                },
            ],
            Diagnostic::RepeatMarksIgnored(2),
        ),
        (vec![written_tempo(96)], Diagnostic::WrittenTemposIgnored(1)),
        (
            vec![written_grace(1)],
            Diagnostic::GraceRealizationUnsupported(1),
        ),
    ]
}

fn activation_act(service: &mut CommandService, operation: u128, action: Action) {
    let receipt = service
        .submit(Request {
            project: PROJECT,
            session: SESSION,
            expected: service.revision(),
            operation: OperationId::new(operation).unwrap(),
            action,
        })
        .unwrap();
    assert!(receipt.transaction().is_some());
}

fn activation_edit(service: &mut CommandService, operation: u128, commands: Vec<Command>) {
    activation_act(
        service,
        operation,
        Action::Edit {
            commands,
            playability: Playability::Require,
        },
    );
}

#[test]
fn activation_refuses_unsupported_written_intent_before_worker_registration() {
    use ActivationError::{
        UnsupportedGraceEvents, UnsupportedRepeatMarks, UnsupportedWrittenTempos,
    };
    use librecompose_audio_handoff::{Output, Silence};
    use librecompose_project_core::FrettedArticulation;

    let rate = SampleRate::new(48_000).unwrap();
    let options = guitar_only(rate);
    let scanner = ScannerSnapshot::new(TARGETS);
    let refusals = [
        UnsupportedRepeatMarks(2),
        UnsupportedWrittenTempos(1),
        UnsupportedGraceEvents(1),
    ];
    let note = NoteId::new(1).unwrap();
    let picking = FrettedArticulation::TremoloSixteenth;
    let fretted = (
        vec![Command::SetArticulation {
            note,
            articulation: picking,
            enabled: true,
        }],
        None,
        ActivationError::UnsupportedFrettedTechnique(FrettedTechnique::TremoloPicking {
            note,
            articulation: picking,
        }),
    );
    let cases = written_intent_cases()
        .into_iter()
        .zip(refusals)
        .map(|((commands, diagnostic), refusal)| (commands, Some(diagnostic), refusal))
        .chain([fretted]);
    for (commands, diagnostic, refusal) in cases {
        let mut service = CommandService::open(stroke_project(true), SESSION);
        let mut handoff = open(service.snapshot(), rate, 64);
        let (mut worker, acknowledgment) =
            activation_start(&mut handoff, service.snapshot(), options.clone());
        handoff
            .owner
            .acknowledge(&acknowledgment, &scanner)
            .unwrap();
        let old_worker_generation = worker.generation().get();
        activation_period(&mut handoff, 0);
        assert!(worker.run().unwrap().returned);
        assert!(matches!(
            activation_period(&mut handoff, 64).0.output,
            Output::Played { .. }
        ));
        handoff.owner.cancel();
        handoff.owner.retire(worker.return_to_owner()).unwrap();

        activation_edit(&mut service, 1, commands);
        let compilation = activation_compile(&mut handoff, service.snapshot(), options.clone());
        let plan = compilation.score();
        assert_eq!(plan.diagnostics().first().copied(), diagnostic);
        assert_eq!(plan.diagnostics().len(), usize::from(diagnostic.is_some()));
        assert_eq!(plan.end_frame().get(), 192_000);
        assert_eq!(
            plan.notes()
                .iter()
                .map(|note| (note.first_frame.get(), note.end_frame.get(), note.key))
                .collect::<Vec<_>>(),
            [(0, 24_000, 64), (96_000, 120_000, 64)]
        );

        assert_eq!(
            handoff.owner.start(compilation, &scanner).err(),
            Some(refusal)
        );
        assert_eq!(
            handoff.owner.acknowledged(),
            Some(acknowledgment.descriptor())
        );
        assert_eq!(
            handoff.owner.acknowledge(&acknowledgment, &scanner),
            Err(ActivationError::StaleGeneration)
        );
        activation_period(&mut handoff, 128);
        let (period, samples) = activation_period(&mut handoff, 192);
        assert_eq!(period.output, Output::Silent(Silence::NoWorker));
        assert_eq!(samples, [[0.0; 64]; 2]);

        activation_act(&mut service, 2, Action::Undo);
        let (mut next, next_ack) =
            activation_start(&mut handoff, service.snapshot(), options.clone());
        assert_eq!(next.generation().get(), old_worker_generation + 1);
        assert_eq!(
            handoff.owner.acknowledged(),
            Some(acknowledgment.descriptor())
        );
        handoff.owner.acknowledge(&next_ack, &scanner).unwrap();
        assert_eq!(handoff.owner.acknowledged(), Some(next_ack.descriptor()));
        activation_period(&mut handoff, 256);
        assert!(next.run().unwrap().returned);
        assert!(matches!(
            activation_period(&mut handoff, 320).0.output,
            Output::Played { .. }
        ));
        handoff.owner.cancel();
        handoff.owner.retire(next.return_to_owner()).unwrap();
    }
}

#[test]
fn activation_checks_freshness_before_unsupported_diagnostics_in_compiler_order() {
    use ActivationError::{UnsupportedRepeatMarks, UnsupportedWrittenTempos};
    use Diagnostic::{GraceRealizationUnsupported, RepeatMarksIgnored, WrittenTemposIgnored};

    let rate = SampleRate::new(48_000).unwrap();
    let scanner = ScannerSnapshot::new(TARGETS);
    let [(mut repeats, _), (tempos, _), (graces, _)] = written_intent_cases();
    repeats.extend(graces);
    let mut all = repeats.clone();
    all.extend(tempos);

    for (commands, diagnostics, refusal) in [
        (
            all,
            vec![
                WrittenTemposIgnored(1),
                RepeatMarksIgnored(2),
                GraceRealizationUnsupported(1),
            ],
            UnsupportedWrittenTempos(1),
        ),
        (
            repeats,
            vec![RepeatMarksIgnored(2), GraceRealizationUnsupported(1)],
            UnsupportedRepeatMarks(2),
        ),
    ] {
        let mut service = CommandService::open(stroke_project(true), SESSION);
        activation_edit(&mut service, 1, commands);
        let mut handoff = open(service.snapshot(), rate, 64);
        let stale = activation_compile(&mut handoff, service.snapshot(), guitar_only(rate));
        let current = activation_compile(&mut handoff, service.snapshot(), guitar_only(rate));
        assert_eq!(stale.descriptor().revision, current.descriptor().revision);
        assert_eq!(stale.score().diagnostics(), diagnostics);
        assert_eq!(current.score().diagnostics(), diagnostics);
        assert_eq!(
            handoff.owner.start(stale, &scanner).err(),
            Some(ActivationError::StaleGeneration)
        );
        assert_eq!(handoff.owner.start(current, &scanner).err(), Some(refusal));
    }
}

#[test]
fn activation_written_intent_refusal_preserves_detached_worker_return_proof() {
    use librecompose_audio_host::lifecycle::LifecycleError;

    let rate = SampleRate::new(48_000).unwrap();
    let options = guitar_only(rate);
    let scanner = ScannerSnapshot::new(TARGETS);
    let mut service = CommandService::open(stroke_project(true), SESSION);
    let mut handoff = open(service.snapshot(), rate, 64);
    let (held, acknowledgment) =
        activation_start(&mut handoff, service.snapshot(), options.clone());
    handoff
        .owner
        .acknowledge(&acknowledgment, &scanner)
        .unwrap();
    handoff.owner.cancel();

    activation_edit(&mut service, 1, vec![written_tempo(96)]);
    let unsupported = activation_compile(&mut handoff, service.snapshot(), options.clone());
    assert_eq!(
        handoff.owner.start(unsupported, &scanner).err(),
        Some(ActivationError::UnsupportedWrittenTempos(1))
    );

    activation_act(&mut service, 2, Action::Undo);
    let supported = activation_compile(&mut handoff, service.snapshot(), options.clone());
    assert_eq!(
        handoff.owner.start(supported, &scanner).err(),
        Some(ActivationError::Lifecycle(
            LifecycleError::OutstandingWorker
        ))
    );
    assert_eq!(
        handoff.owner.acknowledged(),
        Some(acknowledgment.descriptor())
    );
    handoff.owner.retire(held.return_to_owner()).unwrap();

    let (next, next_ack) = activation_start(&mut handoff, service.snapshot(), options);
    handoff.owner.acknowledge(&next_ack, &scanner).unwrap();
    handoff.owner.cancel();
    handoff.owner.retire(next.return_to_owner()).unwrap();
}

#[test]
fn activation_written_intent_presence_includes_equivalent_marks_and_unperformed_grace() {
    use ActivationError::{
        UnsupportedGraceEvents, UnsupportedRepeatMarks, UnsupportedWrittenTempos,
    };
    use score_passage::bar;

    let rate = SampleRate::new(48_000).unwrap();
    let scanner = ScannerSnapshot::new(TARGETS);
    let linear = stroke_project(true);
    let timeline = linear
        .timeline()
        .clone()
        .with_form([1, 2, 1, 2].map(bar))
        .unwrap();
    let repeated = score_project(timeline, linear.score().unwrap().clone());
    let [(repeats, _), ..] = written_intent_cases();
    for (project, commands, refusal) in [
        (
            linear,
            vec![written_tempo(120)],
            UnsupportedWrittenTempos(1),
        ),
        (repeated, repeats, UnsupportedRepeatMarks(2)),
        (
            stroke_project(false),
            vec![written_grace(2)],
            UnsupportedGraceEvents(1),
        ),
    ] {
        let mut service = CommandService::open(project, SESSION);
        activation_edit(&mut service, 1, commands);
        let mut handoff = open(service.snapshot(), rate, 64);
        let compilation = activation_compile(&mut handoff, service.snapshot(), guitar_only(rate));
        assert_eq!(
            handoff.owner.start(compilation, &scanner).err(),
            Some(refusal)
        );
    }
}

#[test]
fn activation_accepts_overlapping_attacks_with_a_suppression_diagnostic() {
    use librecompose_project_core::{
        Clef, InstrumentAssignment, Note, NoteValue, Part, Score, Step,
    };
    use score_passage::{GUITAR, at, bars, event, pitch, staff};

    let overlap = |id, beat| {
        let note = Note::pitched(NoteId::new(id).unwrap(), pitch(Step::C, 4));
        staff(
            id,
            Clef::Treble,
            [event(id, at(1, beat), NoteValue::Half, &[note])],
        )
    };
    let part = Part::new(
        GUITAR,
        InstrumentAssignment::piano(),
        [overlap(1, 0), overlap(2, 1)],
    )
    .unwrap();
    let project = score_project(bars(1), Score::new([part]).unwrap());
    let rate = SampleRate::new(48_000).unwrap();
    let period = 1024;
    let scanner = ScannerSnapshot::new(TARGETS);
    let mut handoff = open(&project, rate, period);
    let compilation = activation_compile(&mut handoff, &project, guitar_only(rate));
    assert!(matches!(
        compilation.score().diagnostics(),
        [Diagnostic::SuppressedAttack { attack, held_by }]
            if attack.note == NoteId::new(2).unwrap() && held_by.note == NoteId::new(1).unwrap()
    ));
    let (mut worker, acknowledgment) = handoff
        .owner
        .start(compilation, &scanner)
        .unwrap()
        .restore()
        .unwrap();
    handoff
        .owner
        .acknowledge(&acknowledgment, &scanner)
        .unwrap();
    let observed = drive(&mut handoff.callback, &mut worker, 96_000, period);
    assert_eq!(spans(&observed.events), [(0, 72_000, 60)]);
    handoff.owner.cancel();
    handoff.owner.retire(worker.return_to_owner()).unwrap();
}

fn mark_dead_stroke(service: &mut CommandService) {
    use librecompose_project_core::FrettedArticulation;

    service
        .submit(Request {
            project: PROJECT,
            session: SESSION,
            expected: service.revision(),
            operation: OperationId::new(1).unwrap(),
            action: Action::Edit {
                commands: vec![Command::SetArticulation {
                    note: NoteId::new(2).unwrap(),
                    articulation: FrettedArticulation::Dead,
                    enabled: true,
                }],
                playability: Playability::Require,
            },
        })
        .unwrap();
}

#[test]
fn performed_dead_stroke_refuses_compilation_and_keeps_last_acknowledgment() {
    use librecompose_audio_handoff::{Output, Silence};
    use librecompose_audio_host::score::ScoreError;

    let rate = SampleRate::new(48_000).unwrap();
    let options = guitar_only(rate);
    let mut service = CommandService::open(stroke_project(true), SESSION);
    let mut handoff = open(service.snapshot(), rate, 64);
    let scanner = ScannerSnapshot::new(TARGETS);
    let (mut worker, acknowledgment) =
        activation_start(&mut handoff, service.snapshot(), options.clone());
    handoff
        .owner
        .acknowledge(&acknowledgment, &scanner)
        .unwrap();
    activation_period(&mut handoff, 0);
    assert!(worker.run().unwrap().returned);
    assert!(matches!(
        activation_period(&mut handoff, 64).0.output,
        Output::Played { .. }
    ));

    mark_dead_stroke(&mut service);
    activation_edit(&mut service, 2, vec![written_tempo(96)]);
    let ticket = handoff.owner.request(service.snapshot(), options).unwrap();
    let (retired, samples) = activation_period(&mut handoff, 128);
    assert_eq!(retired.output, Output::Silent(Silence::Missed));
    assert_eq!(samples, [[0.0; 64]; 2]);
    let (period, samples) = activation_period(&mut handoff, 192);
    assert_eq!(period.output, Output::Silent(Silence::NoWorker));
    assert_eq!(samples, [[0.0; 64]; 2]);
    assert!(matches!(
        ticket.compile(),
        Err(ScoreError::UnsupportedDeadStroke)
    ));
    assert_eq!(
        handoff.owner.acknowledged(),
        Some(acknowledgment.descriptor())
    );
    assert!(matches!(
        handoff.owner.acknowledge(&acknowledgment, &scanner),
        Err(ActivationError::StaleGeneration)
    ));
    handoff.owner.retire(worker.return_to_owner()).unwrap();
}

#[test]
fn unperformed_dead_stroke_does_not_block_pitched_preparation() {
    let rate = SampleRate::new(48_000).unwrap();
    let mut service = CommandService::open(stroke_project(false), SESSION);
    mark_dead_stroke(&mut service);
    let mut handoff = open(service.snapshot(), rate, 64);
    let compiled = handoff
        .owner
        .request(service.snapshot(), guitar_only(rate))
        .unwrap()
        .compile()
        .unwrap();
    let holds = compiled.score().holds();
    assert_eq!(
        holds
            .iter()
            .map(|hold| (hold.key, hold.dead, hold.first_frame.get()))
            .collect::<Vec<_>>(),
        [(64, false, 0), (64, false, 96_000)]
    );
    assert_eq!(
        spans(&play_custom(service.snapshot(), guitar_only(rate), 1024, None).events),
        [(0, 24_000, 64), (96_000, 120_000, 64)]
    );
}

#[test]
fn explicit_form_holds_through_alternate_endings_and_repeat_back() {
    use librecompose_project_core::{
        Clef, InstrumentAssignment, Note, NoteValue, Part, Score, Step, Tie,
    };
    use score_passage::{GUITAR, at, bar, bars, event, pitch, staff};

    let rate = SampleRate::new(48_000).unwrap();
    let note = |id| Note::pitched(NoteId::new(id).unwrap(), pitch(Step::C, 4));
    let event = |id, bar, beat| event(id, at(bar, beat), NoteValue::Quarter, &[note(id)]);
    let make_score =
        |events: Vec<_>, ties: &[(u128, u128)]| {
            let piano = Part::new(
                GUITAR,
                InstrumentAssignment::piano(),
                [staff(1, Clef::Treble, events)],
            )
            .unwrap();
            Score::new([piano])
                .unwrap()
                .with_ties(ties.iter().map(|&(from, to)| {
                    Tie::new(NoteId::new(from).unwrap(), NoteId::new(to).unwrap())
                }))
                .unwrap()
        };

    let endings = bars(3).with_form([1, 2, 1, 3].map(bar)).unwrap();
    let make_endings = |ties| {
        score_project(
            endings.clone(),
            make_score(vec![event(1, 1, 3), event(2, 2, 0), event(3, 3, 0)], ties),
        )
    };
    let project = make_endings(&[(1, 2), (1, 3)]);
    let mut handoff = open(&project, rate, 1024);
    let plan = handoff
        .owner
        .request(&project, guitar_only(rate))
        .unwrap()
        .compile()
        .unwrap();
    let notes = plan.score().notes();
    assert_eq!(
        notes
            .iter()
            .map(|note| (note.start, note.end))
            .collect::<Vec<_>>(),
        [(q(3, 1), q(5, 1)), (q(11, 1), q(13, 1))]
    );
    assert_eq!(
        notes
            .iter()
            .map(|note| {
                let first = note.segments[0].id.occurrence;
                let last = note.segments[1].id.occurrence;
                (first, last.measure())
            })
            .collect::<Vec<_>>(),
        [
            (
                librecompose_project_core::Occurrence::new(bar(1), 1).unwrap(),
                bar(2)
            ),
            (
                librecompose_project_core::Occurrence::new(bar(1), 2).unwrap(),
                bar(3)
            ),
        ]
    );
    assert_eq!(
        spans(&play_custom(&project, guitar_only(rate), 1024, None).events),
        [(72_000, 120_000, 60), (264_000, 312_000, 60)]
    );
    assert_eq!(
        spans(&play_custom(&make_endings(&[]), guitar_only(rate), 1024, None).events),
        [
            (72_000, 96_000, 60),
            (96_000, 120_000, 60),
            (264_000, 288_000, 60),
            (288_000, 312_000, 60)
        ]
    );

    let repeat = bars(2).with_form([1, 2, 1].map(bar)).unwrap();
    let project = score_project(
        repeat,
        make_score(vec![event(1, 1, 0), event(2, 2, 3)], &[(2, 1)]),
    );
    assert_eq!(
        spans(&play_custom(&project, guitar_only(rate), 1024, None).events),
        [(0, 24_000, 60), (168_000, 216_000, 60)]
    );
}

#[test]
fn pickup_triplet_and_meter_tempo_change_use_one_exact_boundary() {
    use librecompose_project_core::{
        Clef, Event as WrittenEvent, EventId, InstrumentAssignment, LocalOffset, Measure,
        MeasurePosition, Note, NoteValue, OrdinaryLength, Part, Score, Step, TempoChange, TempoMap,
        TimeSignature, Timeline, TupletRatio, WrittenValue,
    };
    use score_passage::{GUITAR, at, bar, event, pitch, staff, tempo};
    let rate = SampleRate::new(44_100).unwrap();
    let timeline = Timeline::new([
        Measure::pickup(
            bar(1),
            OrdinaryLength::new(q(1, 1).quarters()).unwrap(),
            TimeSignature::new(4, 4).unwrap(),
        )
        .unwrap(),
        Measure::with_time_signature(bar(2), TimeSignature::new(3, 8).unwrap()),
    ])
    .unwrap()
    .with_tempo(
        TempoMap::new([
            TempoChange::new(q(0, 1), tempo(137)),
            TempoChange::new(q(1, 1), tempo(96)),
        ])
        .unwrap(),
    );
    let note = |id| Note::pitched(NoteId::new(id).unwrap(), pitch(Step::C, 4));
    let triplet = WrittenEvent::new(
        EventId::new(1).unwrap(),
        at(1, 0),
        WrittenValue::with_tuplet(NoteValue::Eighth, 0, TupletRatio::new(3, 2).unwrap()).unwrap(),
        note(1),
    )
    .unwrap();
    let adjacent = WrittenEvent::new(
        EventId::new(3).unwrap(),
        MeasurePosition::new(bar(1), LocalOffset::new(q(1, 3).quarters()).unwrap()),
        WrittenValue::with_tuplet(NoteValue::Quarter, 0, TupletRatio::new(3, 2).unwrap()).unwrap(),
        note(3),
    )
    .unwrap();
    let piano = Part::new(
        GUITAR,
        InstrumentAssignment::piano(),
        [staff(
            1,
            Clef::Treble,
            [
                triplet,
                adjacent,
                event(2, at(2, 0), NoteValue::Quarter, &[note(2)]),
            ],
        )],
    )
    .unwrap();
    let project = score_project(timeline, Score::new([piano]).unwrap());
    let mut handoff = open(&project, rate, 127);
    let plan = handoff
        .owner
        .request(&project, guitar_only(rate))
        .unwrap()
        .compile()
        .unwrap();
    assert_eq!(plan.score().contexts().len(), 2);
    assert_eq!(plan.score().end_frame().get(), 60_658);
    assert_eq!(plan.score().notes()[0].end, q(1, 3));
    let observed = play_custom(&project, guitar_only(rate), 127, None);
    assert_eq!(
        spans(&observed.events),
        [(0, 6_438, 60), (6_438, 19_314, 60), (19_314, 46_876, 60)]
    );
    assert!(
        observed
            .blocks
            .contains(&(19_314, q(1, 1).quarters(), 96, (3, 8)))
    );
    assert_eq!(
        observed
            .events
            .iter()
            .filter(|event| event.0 == 19_314)
            .map(|event| event.2)
            .collect::<Vec<_>>(),
        [
            EventKind::Release {
                channel: 0,
                key: 60
            },
            EventKind::Attack {
                channel: 0,
                key: 60
            }
        ]
    );
    assert!(
        observed
            .blocks
            .iter()
            .filter(|block| block.0 < 19_314)
            .all(|block| block.2 == 137 && block.3 == (4, 4))
    );
}

#[test]
fn take_and_beat_anchored_clip_dispatch_once_and_route_by_source() {
    use score_passage::{CLIP_RAW, TAKE_RAW};
    let rate = SampleRate::new(48_000).unwrap();
    for (qpm, clip_at) in [(120, 384_000), (96, 480_000)] {
        let project = passage(rate, qpm, true, 2);
        let observed = play_custom(&project, settings(rate, true), 1024, None);
        for (raw, recipient, at, total) in [
            (TAKE_RAW, Recipient::First, 384_000, 1024),
            (CLIP_RAW, Recipient::Second, clip_at, 512),
        ] {
            let mut offset = 0;
            for &(source, actual_recipient, frame, source_offset, frames) in
                observed.clips.iter().filter(|clip| clip.0 == raw)
            {
                assert_eq!(
                    (source, actual_recipient, frame, source_offset),
                    (raw, recipient, at + offset, offset)
                );
                offset += u64::try_from(frames).unwrap();
            }
            assert_eq!(offset, total);
        }
    }
}

#[test]
fn invalid_media_route_rate_range_and_contexts_fail_before_start() {
    use librecompose_audio_host::PrepareError;
    use librecompose_audio_host::score::{ScoreError, Slot};
    use librecompose_playback_plan::Error;
    use librecompose_project_core::{
        Anchor, Clip, ClipId, ElapsedTime, Measure, Media, OrdinaryLength, Source, SourceFrame,
        SourceId, SourceRange, TempoChange, TempoMap, TempoMark, Timeline, Track, TrackId,
        Unplaced,
    };
    use score_passage::{CLIP_RAW, TAKE_RAW, bar, bars, tempo};
    let rate = SampleRate::new(48_000).unwrap();
    let project = passage(rate, 120, true, 1);
    let mut handoff = open(&project, rate, 1024);
    let mut compile = |settings| handoff.owner.request(&project, settings).unwrap().compile();
    let mut missing = settings(rate, true);
    missing.sources.pop();
    assert!(
        matches!(compile(missing), Err(ScoreError::Plan(Error::MissingSource(id))) if id == SourceId::new(CLIP_RAW).unwrap())
    );
    let mut duplicate = settings(rate, true);
    duplicate.sources.push(duplicate.sources[0]);
    assert!(
        matches!(compile(duplicate), Err(ScoreError::Plan(Error::DuplicateSource(id))) if id == SourceId::new(TAKE_RAW).unwrap())
    );
    let mut relabeled = settings(rate, true);
    relabeled.sources[0].raw = CLIP_RAW;
    assert!(
        matches!(compile(relabeled), Err(ScoreError::SourceIdentity(id)) if id == SourceId::new(TAKE_RAW).unwrap())
    );
    let mut overlap = settings(rate, true);
    overlap.sources[1].slot = Slot::First;
    assert!(matches!(
        compile(overlap),
        Err(ScoreError::A3(PrepareError::Clip))
    ));

    let refused = SampleRate::new(44_100).unwrap();
    let mut other_rate = open(&project, refused, 1024);
    assert!(
        matches!(other_rate.owner.request(&project, settings(refused, true)).unwrap().compile(),
        Err(ScoreError::RateConversion(id)) if id == SourceId::new(TAKE_RAW).unwrap())
    );

    let source = Source::new(SourceId::new(TAKE_RAW).unwrap(), rate, 1024).unwrap();
    let clip = |anchor| {
        Clip::new(
            ClipId::new(1).unwrap(),
            source.id(),
            SourceRange::new(SourceFrame::new(0), SourceFrame::new(1024)).unwrap(),
            anchor,
        )
    };
    let place = |anchor| {
        Project::with_media(
            PROJECT,
            bars(1),
            None,
            Media::new(
                [source],
                [Track::new(TrackId::new(1).unwrap(), [clip(anchor)]).unwrap()],
            )
            .unwrap(),
        )
        .unwrap()
    };
    let mut media = settings(rate, true);
    media.parts.clear();
    media.sources.truncate(1);
    for (position, unplaced) in [(q(4, 1), false), (q(1_000_000_000_000_000, 1), true)] {
        let project = place(Anchor::Elapsed(ElapsedTime::from_seconds(
            position.quarters(),
        )));
        let mut handoff = open(&project, rate, 1024);
        let result = handoff
            .owner
            .request(&project, media.clone())
            .unwrap()
            .compile();
        if unplaced {
            assert!(matches!(
                result,
                Err(ScoreError::Plan(Error::Unplaced(Unplaced::Clip { .. })))
            ));
        } else {
            assert!(matches!(result, Err(ScoreError::ClipRange(_))));
        }
    }

    let unmetered = Timeline::new([Measure::new(
        bar(1),
        OrdinaryLength::new(q(4, 1).quarters()).unwrap(),
    )])
    .unwrap();
    let fractional = bars(1).with_tempo(TempoMap::constant(
        TempoMark::quarter(q(195, 2).quarters()).unwrap(),
    ));
    let collapsed = bars(1).with_tempo(
        TempoMap::new([
            TempoChange::new(q(0, 1), tempo(120)),
            TempoChange::new(q(1, 100_000), tempo(96)),
        ])
        .unwrap(),
    );
    let mut empty = settings(rate, false);
    empty.parts.clear();
    for (index, timeline) in [unmetered, fractional, collapsed].into_iter().enumerate() {
        let project = Project::new(PROJECT, timeline, None).unwrap();
        let mut handoff = open(&project, rate, 1024);
        let result = handoff
            .owner
            .request(&project, empty.clone())
            .unwrap()
            .compile();
        assert!(matches!(
            (index, result),
            (0, Err(ScoreError::Meter(_)))
                | (1, Err(ScoreError::Tempo(_)))
                | (2, Err(ScoreError::CollapsedContext(_)))
        ));
    }
}

#[test]
fn sustain_transitions_and_early_stop_clear_held_state_once() {
    use librecompose_audio_host::score::Sustain;
    let rate = SampleRate::new(48_000).unwrap();
    let project = passage(rate, 120, false, 1);
    let mut options = settings(rate, false);
    let route = options.parts[0].route;
    let on = Sustain {
        route,
        at: q(1, 8),
        on: true,
    };
    options.sustain = vec![
        Sustain {
            route,
            at: q(1, 4),
            on: false,
        },
        on,
    ];
    let observed = play_custom(&project, options.clone(), 1024, Some(8192));
    assert_eq!(
        observed
            .events
            .iter()
            .filter(|entry| matches!(entry.2, EventKind::Sustain { .. }))
            .copied()
            .collect::<Vec<_>>(),
        [
            (
                3000,
                Recipient::First,
                EventKind::Sustain {
                    channel: 0,
                    on: true
                }
            ),
            (
                6000,
                Recipient::First,
                EventKind::Sustain {
                    channel: 0,
                    on: false
                }
            ),
        ]
    );

    options.sustain = vec![on];
    let observed = play_custom(&project, options, 1024, Some(4096));
    assert_eq!(
        observed.events,
        [
            (
                0,
                Recipient::First,
                EventKind::Attack {
                    channel: 0,
                    key: 64
                }
            ),
            (
                3000,
                Recipient::First,
                EventKind::Sustain {
                    channel: 0,
                    on: true
                }
            ),
            (
                4096,
                Recipient::First,
                EventKind::Release {
                    channel: 0,
                    key: 64
                }
            ),
            (
                4096,
                Recipient::First,
                EventKind::Sustain {
                    channel: 0,
                    on: false
                }
            ),
            (4096, Recipient::First, EventKind::Stop),
            (4096, Recipient::Second, EventKind::Stop),
        ]
    );
}

fn dense_project_and_settings(
    rate: SampleRate,
) -> (Project, librecompose_audio_host::score::Settings) {
    use librecompose_audio_host::score::{PartRoute, Route, Slot, Sustain};
    use librecompose_project_core::{
        Clef, InstrumentAssignment, KeySignature, Note, NoteValue, Part, PartId, Score,
    };
    use score_passage::{at, bars, event, staff};
    let mut options = settings(rate, false);
    options.parts.clear();
    let mut parts = Vec::new();
    let key = KeySignature::new(0).unwrap();
    // 7*128 + 126 distinct attacks at q0, and one sustain-on.
    for channel in 0..8 {
        let rank = u128::from(channel) + 1;
        let part = PartId::new(rank).unwrap();
        let route = Route {
            slot: Slot::First,
            channel,
        };
        options.parts.push(PartRoute { part, route });
        let keys: u8 = if channel == 7 { 126 } else { 128 };
        let notes = (0..keys)
            .map(|key_number| {
                let note = NoteId::new(rank * 128 + u128::from(key_number)).unwrap();
                Note::pitched(note, key.spell(key_number).unwrap())
            })
            .collect::<Vec<_>>();
        let staff = staff(
            rank,
            Clef::Treble,
            [event(rank, at(1, 0), NoteValue::Quarter, &notes)],
        );
        parts.push(Part::new(part, InstrumentAssignment::piano(), [staff]).unwrap());
    }
    options.sustain.push(Sustain {
        route: options.parts[0].route,
        on: true,
        at: q(0, 1),
    });
    (score_project(bars(1), Score::new(parts).unwrap()), options)
}

#[test]
fn exact_marker_budget_counts_both_recipient_stops_and_nonzero_sustain_reserve() {
    use librecompose_audio_host::PrepareError;
    use librecompose_audio_host::score::{MAX_MARKERS, ScoreError, Sustain};
    let rate = SampleRate::new(48_000).unwrap();
    let (project, options) = dense_project_and_settings(rate);
    let mut handoff = open(&project, rate, 64);
    let scanner = ScannerSnapshot::new(TARGETS);
    let selected = handoff
        .owner
        .request(&project, options.clone())
        .unwrap()
        .compile()
        .unwrap();
    let generation = selected.descriptor().plan;
    assert_eq!(selected.score().holds().len(), 1022);
    let (mut worker, acknowledgment) = handoff
        .owner
        .start(selected, &scanner)
        .unwrap()
        .restore()
        .unwrap();
    handoff
        .owner
        .acknowledge(&acknowledgment, &scanner)
        .unwrap();
    assert!(worker.request_stop(DeviceFrame(64)));
    let observed = drive(&mut handoff.callback, &mut worker, 64, 64);
    assert_eq!(observed.events.len(), MAX_MARKERS);
    let before = observed
        .events
        .iter()
        .take_while(|event| event.0 < 64)
        .count();
    assert_eq!(before, 1023);
    assert_eq!(
        observed
            .events
            .iter()
            .filter(|event| matches!(event.2, EventKind::Release { .. }))
            .count(),
        1022
    );
    assert_eq!(
        &observed.events[MAX_MARKERS - 3..],
        [
            (
                64,
                Recipient::First,
                EventKind::Sustain {
                    channel: 0,
                    on: false
                }
            ),
            (64, Recipient::First, EventKind::Stop),
            (64, Recipient::Second, EventKind::Stop),
        ]
    );
    handoff.owner.cancel();
    handoff.owner.retire(worker.return_to_owner()).unwrap();

    let mut over = options.clone();
    over.sustain.push(Sustain {
        on: false,
        at: q(1, 24_000),
        ..over.sustain[0]
    });
    let too_dense = handoff
        .owner
        .request(&project, over.clone())
        .unwrap()
        .compile();
    assert!(matches!(
        too_dense,
        Err(ScoreError::A3(PrepareError::Capacity))
    ));
    assert_eq!(handoff.owner.acknowledged().unwrap().plan, generation);
    over.limits.event_capacity += 1;
    let too_large = handoff.owner.request(&project, over).unwrap().compile();
    assert!(matches!(too_large, Err(ScoreError::Capacity)));
    assert_eq!(handoff.owner.acknowledged().unwrap().plan, generation);

    let recovered = handoff
        .owner
        .request(&project, options)
        .unwrap()
        .compile()
        .unwrap();
    assert!(recovered.descriptor().plan > generation);
    let (worker, acknowledgment) = handoff
        .owner
        .start(recovered, &scanner)
        .unwrap()
        .restore()
        .unwrap();
    handoff
        .owner
        .acknowledge(&acknowledgment, &scanner)
        .unwrap();
    assert!(handoff.owner.acknowledged().unwrap().plan > generation);
    handoff.owner.cancel();
    handoff.owner.retire(worker.return_to_owner()).unwrap();
}

#[test]
fn stale_cancelled_failed_and_changed_route_generations_cannot_attach() {
    use librecompose_audio_handoff::{Output, Silence};
    use librecompose_audio_host::lifecycle::{LifecycleError, SavedState};
    use librecompose_audio_host::score::{OpenError, Slot};

    let rate = SampleRate::new(48_000).unwrap();
    let project = passage(rate, 120, false, 1);
    let mut handoff = open(&project, rate, 64);
    let scanner = ScannerSnapshot::new(TARGETS);
    let settings = settings(rate, false);

    let setup = setup(48_000, 64);
    for document in [
        librecompose_audio_host::lifecycle::Document {
            project: 5,
            ..document(&project)
        },
        librecompose_audio_host::lifecycle::Document {
            session: 0,
            ..document(&project)
        },
        librecompose_audio_host::lifecycle::Document {
            revision: 1,
            ..document(&project)
        },
    ] {
        let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
        assert!(matches!(
            ScoreLifecycle::open(setup, region, Polling::new(), document, &project, SESSION),
            Err(OpenError::Document)
        ));
    }

    let delayed = handoff.owner.request(&project, settings.clone()).unwrap();
    let cancelled = handoff
        .owner
        .request(&project, settings.clone())
        .unwrap()
        .compile()
        .unwrap();
    let cancelled_generation = cancelled.descriptor().plan;
    handoff.owner.cancel();
    assert!(matches!(
        handoff.owner.start(cancelled, &scanner),
        Err(ActivationError::StaleGeneration)
    ));
    let delayed = delayed.compile().unwrap();
    assert!(delayed.descriptor().plan < cancelled_generation);
    assert!(matches!(
        handoff.owner.start(delayed, &scanner),
        Err(ActivationError::StaleGeneration)
    ));

    let before_device_change = handoff
        .owner
        .request(&project, settings.clone())
        .unwrap()
        .compile()
        .unwrap();
    let mut wrong_device = settings.clone();
    wrong_device.epoch = librecompose_audio_handoff::Epoch(EPOCH.0 + 1);
    assert!(matches!(
        handoff.owner.request(&project, wrong_device),
        Err(ActivationError::Device)
    ));
    assert!(matches!(
        handoff.owner.start(before_device_change, &scanner),
        Err(ActivationError::StaleGeneration)
    ));
    let mut wrong_rate = settings.clone();
    wrong_rate.rate = SampleRate::new(44_100).unwrap();
    assert!(matches!(
        handoff.owner.request(&project, wrong_rate),
        Err(ActivationError::Device)
    ));

    let starting = handoff
        .owner
        .request(&project, settings.clone())
        .unwrap()
        .compile()
        .unwrap();
    let (retired, old_ack) = handoff
        .owner
        .start(starting, &scanner)
        .unwrap()
        .restore()
        .unwrap();
    let mut changed = settings.clone();
    changed.parts[0].route = librecompose_audio_host::score::Route {
        slot: Slot::Second,
        channel: 7,
    };
    let fresh = handoff
        .owner
        .request(&project, changed.clone())
        .unwrap()
        .compile()
        .unwrap();
    assert_eq!(fresh.descriptor().revision, old_ack.descriptor().revision);
    assert!(fresh.descriptor().plan > old_ack.descriptor().plan);
    assert_eq!(fresh.descriptor().graph_revision, changed.graph_revision);
    assert_eq!(fresh.descriptor().audio_revision, changed.audio_revision);
    assert!(matches!(
        handoff.owner.acknowledge(&old_ack, &scanner),
        Err(ActivationError::StaleGeneration)
    ));
    assert!(handoff.owner.acknowledged().is_none());
    handoff.owner.retire(retired.return_to_owner()).unwrap();

    // A route change alone superseded the old acknowledgment. These separate
    // audio and graph changes are captured only by subsequent tickets.
    changed.graph_revision += 1;
    changed.audio_revision += 1;

    // A worker with a refused saved-state format cannot produce a ready signal.
    let mut bad = changed.clone();
    bad.saved.format = SavedState::FORMAT + 1;
    let pending = handoff
        .owner
        .request(&project, bad)
        .unwrap()
        .compile()
        .unwrap();
    let returned = match handoff.owner.start(pending, &scanner).unwrap().restore() {
        Err(err) => err.returned,
        Ok(_) => panic!("restore unexpectedly accepted"),
    };
    handoff.owner.retire(returned).unwrap();
    assert!(matches!(
        handoff.owner.start(fresh, &scanner),
        Err(ActivationError::StaleGeneration)
    ));

    let pending = handoff
        .owner
        .request(&project, changed.clone())
        .unwrap()
        .compile()
        .unwrap();
    let mut unexpected_targets = TARGETS;
    unexpected_targets[0].id += 100;
    let wrong_scanner = ScannerSnapshot::new(unexpected_targets);
    assert!(matches!(
        handoff.owner.start(pending, &wrong_scanner),
        Err(ActivationError::Lifecycle(LifecycleError::Targets))
    ));

    let pending = handoff
        .owner
        .request(&project, changed.clone())
        .unwrap()
        .compile()
        .unwrap();
    let (worker, ready) = handoff
        .owner
        .start(pending, &scanner)
        .unwrap()
        .restore()
        .unwrap();
    assert!(matches!(
        handoff.owner.acknowledge(&ready, &wrong_scanner),
        Err(ActivationError::Lifecycle(LifecycleError::Targets))
    ));
    assert!(matches!(
        handoff.owner.acknowledge(&ready, &scanner),
        Err(ActivationError::StaleGeneration)
    ));
    handoff.owner.retire(worker.return_to_owner()).unwrap();

    let inputs = [&[0.0; 64][..]; 2];
    let mut left = [0.0; 64];
    let mut right = [0.0; 64];
    for (first, reason) in [(0, Silence::Priming), (64, Silence::NoWorker)] {
        let Report::Period(report) =
            handoff
                .callback
                .period(first, 64, &inputs, &mut [&mut left, &mut right])
        else {
            panic!("period refused")
        };
        assert_eq!(report.output, Output::Silent(reason));
    }

    let latest = handoff
        .owner
        .request(&project, changed.clone())
        .unwrap()
        .compile()
        .unwrap();
    assert_eq!(latest.descriptor().graph_revision, changed.graph_revision);
    assert_eq!(latest.descriptor().audio_revision, changed.audio_revision);
    let (mut worker, ack) = handoff
        .owner
        .start(latest, &scanner)
        .unwrap()
        .restore()
        .unwrap();
    assert!(matches!(
        handoff.owner.acknowledge(&old_ack, &scanner),
        Err(ActivationError::StaleGeneration)
    ));
    assert!(matches!(
        handoff.owner.acknowledge(&old_ack, &wrong_scanner),
        Err(ActivationError::StaleGeneration)
    ));
    handoff.owner.acknowledge(&ack, &scanner).unwrap();
    assert_eq!(handoff.owner.acknowledged(), Some(ack.descriptor()));
    assert!(matches!(
        handoff.owner.acknowledge(&old_ack, &wrong_scanner),
        Err(ActivationError::StaleGeneration)
    ));
    let Report::Period(_) = handoff
        .callback
        .period(128, 64, &inputs, &mut [&mut left, &mut right])
    else {
        panic!("period refused")
    };
    assert!(worker.run().unwrap().returned);
    assert!(worker.trace().contains(&Trace::Event {
        recipient: Recipient::Second,
        offset: 0,
        kind: EventKind::Attack {
            channel: 7,
            key: 64
        },
    }));
    handoff.owner.cancel();
    handoff.owner.retire(worker.return_to_owner()).unwrap();
}

const ACTIVATION_NOTE_END: u64 = 24_000;
const ACTIVATION_END: u64 = 96_000;
const ACTIVATION_ATTACK: Trace = Trace::Event {
    recipient: Recipient::Second,
    offset: 0,
    kind: EventKind::Attack {
        channel: 9,
        key: 65,
    },
};

fn activation_project() -> (Project, librecompose_audio_host::score::Settings) {
    use librecompose_audio_host::score::{Route, Slot};
    use librecompose_project_core::{
        Clef, InstrumentAssignment, Note, NoteValue, Part, Score, Step,
    };
    use score_passage::{GUITAR, at, bars, event, pitch, staff};

    let note = Note::pitched(NoteId::new(1).unwrap(), pitch(Step::F, 4));
    let event = event(1, at(1, 0), NoteValue::Quarter, &[note]);
    let part = Part::new(
        GUITAR,
        InstrumentAssignment::piano(),
        [staff(1, Clef::Treble, [event])],
    )
    .unwrap();
    let project = score_project(bars(1), Score::new([part]).unwrap());
    let mut options = guitar_only(SampleRate::new(48_000).unwrap());
    options.parts[0].route = Route {
        slot: Slot::Second,
        channel: 9,
    };
    (project, options)
}

fn activation_period(
    handoff: &mut ScoreHandoff<Region, Polling>,
    first: u64,
) -> (librecompose_audio_handoff::PeriodReport, [[f32; 64]; 2]) {
    let mut left = [f32::NAN; 64];
    let mut right = left;
    let report = handoff.callback.period(
        first,
        64,
        &[&[1.0; 64], &[-2.0; 64]],
        &mut [&mut left, &mut right],
    );
    let Report::Period(report) = report else {
        panic!("activation period refused at {first}: {report:?}");
    };
    (report, [left, right])
}

fn activation_assert_first(worker: &RestoredWorker<Region>, origin: u64) {
    assert_eq!(
        worker.trace(),
        [
            Trace::Block {
                device: DeviceFrame(origin),
                project: ProjectFrame(0),
                frames: 64,
                quarter: q(0, 1).quarters(),
                tempo_qpm: 120,
                meter: (4, 4),
            },
            ACTIVATION_ATTACK,
        ],
        "first taken period must start the score",
    );
}

#[test]
fn activation_delayed_restore_preserves_the_opening_attack_and_full_note() {
    use librecompose_audio_handoff::Output;

    let (project, options) = activation_project();
    let scanner = ScannerSnapshot::new(TARGETS);
    for (before, after) in [(0, 0), (1, 0), (0, 1), (3, 5)] {
        let mut handoff = open(&project, options.rate, 64);
        let selected = handoff
            .owner
            .request(&project, options.clone())
            .unwrap()
            .compile()
            .unwrap();
        let starting = handoff.owner.start(selected, &scanner).unwrap();

        for first in (0..before * 64).step_by(64) {
            assert!(matches!(
                activation_period(&mut handoff, first).0.output,
                Output::Silent(_)
            ));
        }
        let (mut worker, acknowledgment) = starting.restore().unwrap();
        for first in (before * 64..(before + after) * 64).step_by(64) {
            assert!(matches!(
                activation_period(&mut handoff, first).0.output,
                Output::Silent(_)
            ));
        }
        assert_eq!(worker.run(), None, "no offer exists before attachment");
        assert!(worker.trace().is_empty());
        handoff
            .owner
            .acknowledge(&acknowledgment, &scanner)
            .unwrap();

        let origin = (before + after) * 64;
        let (offer, _) = activation_period(&mut handoff, origin);
        let completed = worker.run().unwrap();
        assert_eq!(
            (completed.given.first, completed.given.sequence),
            (origin, offer.sequence)
        );
        assert_eq!((completed.returned, completed.status), (true, Ok(())));
        activation_assert_first(&worker, origin);
        let (played, output) = activation_period(&mut handoff, origin + 64);
        assert_eq!(
            played.output,
            Output::Played {
                generation: worker.generation(),
                sequence: offer.sequence,
            }
        );
        assert_eq!(output, [[1.0; 64], [-2.0; 64]]);

        let mut events = Vec::new();
        let mut resets = Vec::new();
        for first in ((origin + 64)..=(origin + ACTIVATION_END + 64)).step_by(64) {
            if first != origin + 64 {
                activation_period(&mut handoff, first);
            }
            worker.clear_trace();
            let completed = worker.run().unwrap();
            assert_eq!(
                (completed.given.first, completed.returned, completed.status),
                (first, true, Ok(()))
            );
            let mut anchor = None;
            for entry in worker.trace() {
                match *entry {
                    Trace::Block {
                        device, project, ..
                    } => {
                        assert_eq!(device.0, first);
                        assert_eq!(project.0, i64::try_from(first - origin).unwrap());
                        anchor = Some(device.0);
                    }
                    Trace::Reset { device, stopped } => {
                        assert!(stopped);
                        resets.push(device.0);
                        anchor = Some(device.0);
                    }
                    Trace::Event {
                        recipient,
                        kind,
                        offset,
                    } => {
                        events.push((
                            anchor.unwrap() + u64::try_from(offset).unwrap(),
                            recipient,
                            kind,
                        ));
                    }
                    other => panic!("unexpected activation trace {other:?}"),
                }
            }
        }
        assert_eq!(resets, [origin + ACTIVATION_END]);
        assert_eq!(
            events,
            [
                (
                    origin + ACTIVATION_NOTE_END,
                    Recipient::Second,
                    EventKind::Release {
                        channel: 9,
                        key: 65
                    }
                ),
                (origin + ACTIVATION_END, Recipient::First, EventKind::Stop),
                (origin + ACTIVATION_END, Recipient::Second, EventKind::Stop),
            ]
        );
        assert_eq!(
            (
                worker.readback().held_keys,
                worker.readback().sustained_channels
            ),
            (0, 0)
        );
        handoff.owner.cancel();
        handoff.owner.retire(worker.return_to_owner()).unwrap();
    }
}

#[test]
fn activation_consumed_acknowledgment_replay_keeps_current_worker_attached() {
    use librecompose_audio_handoff::Output;

    let (project, options) = activation_project();
    let scanner = ScannerSnapshot::new(TARGETS);
    let mut changed = TARGETS;
    changed[0].id += 100;
    for replay_scanner in [scanner, ScannerSnapshot::new(changed)] {
        let mut handoff = open(&project, options.rate, 64);
        let (mut worker, acknowledgment) =
            activation_start(&mut handoff, &project, options.clone());
        handoff
            .owner
            .acknowledge(&acknowledgment, &scanner)
            .unwrap();

        let replay = acknowledgment.clone();
        let replay_result = handoff.owner.acknowledge(&replay, &replay_scanner);
        assert!(replay_result.is_err());
        let (offer, _) = activation_period(&mut handoff, 0);
        let completed = worker.run().expect("replay detached the active worker");
        assert_eq!(
            (
                completed.given.sequence,
                completed.returned,
                completed.status
            ),
            (offer.sequence, true, Ok(()))
        );
        activation_assert_first(&worker, 0);
        let (played, output) = activation_period(&mut handoff, 64);
        assert_eq!(
            played.output,
            Output::Played {
                generation: worker.generation(),
                sequence: offer.sequence,
            }
        );
        assert_eq!(output, [[1.0; 64], [-2.0; 64]]);
        assert_eq!(
            handoff.owner.acknowledged(),
            Some(acknowledgment.descriptor())
        );
        handoff.owner.cancel();
        handoff.owner.retire(worker.return_to_owner()).unwrap();
    }
}

fn activation_start(
    handoff: &mut ScoreHandoff<Region, Polling>,
    project: &Project,
    options: Settings,
) -> (
    RestoredWorker<Region>,
    librecompose_audio_host::lifecycle::Acknowledgment,
) {
    let scanner = ScannerSnapshot::new(TARGETS);
    let compilation = activation_compile(handoff, project, options);
    handoff
        .owner
        .start(compilation, &scanner)
        .unwrap()
        .restore()
        .unwrap()
}

fn activation_compile(
    handoff: &mut ScoreHandoff<Region, Polling>,
    project: &Project,
    options: Settings,
) -> Compilation {
    handoff
        .owner
        .request(project, options)
        .unwrap()
        .compile()
        .unwrap()
}

#[test]
fn activation_expired_offer_does_not_spend_score_time_and_later_gap_does() {
    use librecompose_audio_handoff::{Output, Silence};

    let (project, options) = activation_project();
    let mut handoff = open(&project, options.rate, 64);
    let (mut worker, acknowledgment) = activation_start(&mut handoff, &project, options);
    let scanner = ScannerSnapshot::new(TARGETS);
    handoff
        .owner
        .acknowledge(&acknowledgment, &scanner)
        .unwrap();

    let (expired, _) = activation_period(&mut handoff, 0);
    let (first, _) = activation_period(&mut handoff, 64);
    assert_eq!(first.output, Output::Silent(Silence::Missed));
    let completed = worker.run().unwrap();
    assert_eq!(
        (
            completed.given.first,
            completed.given.sequence,
            completed.given.passed_by
        ),
        (64, first.sequence, 0)
    );
    assert_ne!(completed.given.sequence, expired.sequence);
    assert_eq!((completed.returned, completed.status), (true, Ok(())));
    activation_assert_first(&worker, 64);

    let (played, output) = activation_period(&mut handoff, 128);
    assert_eq!(
        played.output,
        Output::Played {
            generation: worker.generation(),
            sequence: first.sequence,
        }
    );
    assert_eq!(output, [[1.0; 64], [-2.0; 64]]);

    // Skip the just-offered period after the score is already in motion.
    activation_period(&mut handoff, 192);
    worker.clear_trace();
    let completed = worker.run().unwrap();
    assert_eq!(
        (
            completed.given.first,
            completed.given.passed_by,
            completed.status
        ),
        (192, 64, Ok(()))
    );
    assert_eq!(
        worker.trace(),
        [
            Trace::Gap {
                from: DeviceFrame(128),
                to: DeviceFrame(192)
            },
            Trace::Reset {
                device: DeviceFrame(192),
                stopped: false
            },
            Trace::Event {
                recipient: Recipient::Second,
                offset: 0,
                kind: EventKind::Release {
                    channel: 9,
                    key: 65
                }
            },
            Trace::Block {
                device: DeviceFrame(192),
                project: ProjectFrame(128),
                frames: 64,
                quarter: q(2, 375).quarters(),
                tempo_qpm: 120,
                meter: (4, 4)
            },
        ]
    );
    worker.clear_trace();
    activation_period(&mut handoff, 256);
    assert!(worker.run().unwrap().returned);
    assert!(matches!(
        worker.trace(),
        [Trace::Block {
            device: DeviceFrame(256),
            project: ProjectFrame(192),
            ..
        },]
    ));

    handoff.owner.cancel();
    handoff.owner.retire(worker.return_to_owner()).unwrap();
}

fn activation_assert_stops(trace: &[Trace], device: u64) {
    assert_eq!(
        trace,
        [
            Trace::Reset {
                device: DeviceFrame(device),
                stopped: true
            },
            Trace::Event {
                recipient: Recipient::First,
                offset: 0,
                kind: EventKind::Stop
            },
            Trace::Event {
                recipient: Recipient::Second,
                offset: 0,
                kind: EventKind::Stop
            },
        ]
    );
}

#[test]
fn activation_preserves_absolute_stops_across_the_first_take() {
    use librecompose_audio_handoff::Output;

    let (project, options) = activation_project();
    let scanner = ScannerSnapshot::new(TARGETS);
    for cutoff in [64, 128, 160] {
        let mut handoff = open(&project, options.rate, 64);
        let (mut worker, acknowledgment) =
            activation_start(&mut handoff, &project, options.clone());
        assert!(worker.request_stop(DeviceFrame(cutoff)));
        activation_period(&mut handoff, 0);
        activation_period(&mut handoff, 64);
        handoff
            .owner
            .acknowledge(&acknowledgment, &scanner)
            .unwrap();

        let (offer, _) = activation_period(&mut handoff, 128);
        let completed = worker.run().unwrap();
        assert_eq!((completed.returned, completed.status), (true, Ok(())));
        if cutoff > 128 {
            assert!(matches!(
                worker.trace(),
                [
                    Trace::Block {
                        device: DeviceFrame(128),
                        project: ProjectFrame(0),
                        frames: 32,
                        ..
                    },
                    ACTIVATION_ATTACK,
                    Trace::Reset {
                        device: DeviceFrame(160),
                        stopped: true
                    },
                    Trace::Event {
                        recipient: Recipient::First,
                        offset: 0,
                        kind: EventKind::Stop
                    },
                    Trace::Event {
                        recipient: Recipient::Second,
                        offset: 0,
                        kind: EventKind::Release {
                            channel: 9,
                            key: 65
                        }
                    },
                    Trace::Event {
                        recipient: Recipient::Second,
                        offset: 0,
                        kind: EventKind::Stop
                    },
                ]
            ));
        } else {
            activation_assert_stops(worker.trace(), 128);
        }
        let (played, output) = activation_period(&mut handoff, 192);
        assert_eq!(
            played.output,
            Output::Played {
                generation: worker.generation(),
                sequence: offer.sequence,
            }
        );
        let active = usize::try_from(cutoff.saturating_sub(128)).unwrap();
        assert_eq!(&output[0][..active], &[1.0; 64][..active]);
        assert_eq!(&output[1][..active], &[-2.0; 64][..active]);
        assert!(
            output
                .iter()
                .flat_map(|channel| &channel[active..])
                .all(|sample| sample.to_bits() == 0)
        );
        worker.clear_trace();
        assert!(worker.run().unwrap().returned);
        assert!(worker.trace().is_empty());
        assert_eq!(
            (
                worker.readback().held_keys,
                worker.readback().sustained_channels
            ),
            (0, 0)
        );
        handoff.owner.cancel();
        handoff.owner.retire(worker.return_to_owner()).unwrap();
    }

    // An explicitly stopped worker stays stopped even if it had no origin.
    let mut handoff = open(&project, options.rate, 64);
    let (mut worker, acknowledgment) = activation_start(&mut handoff, &project, options);
    assert!(worker.stop_now(DeviceFrame(0)));
    activation_assert_stops(worker.trace(), 0);
    worker.clear_trace();
    handoff
        .owner
        .acknowledge(&acknowledgment, &scanner)
        .unwrap();
    activation_period(&mut handoff, 128);
    assert_eq!(worker.run().unwrap().status, Ok(()));
    assert!(worker.trace().is_empty());
    handoff.owner.cancel();
    handoff.owner.retire(worker.return_to_owner()).unwrap();
}

#[test]
fn activation_checks_the_entire_first_take_mapping_and_retires_an_overflow() {
    use librecompose_audio_handoff::Output;
    use librecompose_audio_host::ProcessError;

    let (project, options) = activation_project();
    let scanner = ScannerSnapshot::new(TARGETS);
    let mut handoff = open(&project, options.rate, 64);
    activation_period(&mut handoff, 0);
    let (mut worker, acknowledgment) = activation_start(&mut handoff, &project, options.clone());
    handoff
        .owner
        .acknowledge(&acknowledgment, &scanner)
        .unwrap();

    let overflow = u64::MAX - 256;
    let (offer, _) = activation_period(&mut handoff, overflow);
    let completed = worker.run().unwrap();
    assert_eq!(
        (completed.given.first, completed.given.sequence),
        (overflow, offer.sequence)
    );
    assert_eq!(
        (completed.returned, completed.status),
        (true, Err(ProcessError::FrameMapping))
    );
    activation_assert_stops(worker.trace(), overflow);
    assert_eq!(worker.run(), None);

    for first in [overflow + 64, overflow + 128, overflow + 192] {
        let (played, output) = activation_period(&mut handoff, first);
        assert_eq!(
            played.output,
            Output::Played {
                generation: worker.generation(),
                sequence: played.sequence - 1,
            }
        );
        assert!(
            output
                .into_iter()
                .flatten()
                .all(|sample| sample.to_bits() == 0)
        );
        worker.clear_trace();
        let completed = worker.run().unwrap();
        assert_eq!((completed.returned, completed.status), (true, Ok(())));
        assert!(worker.trace().is_empty());
    }
    handoff.owner.cancel();
    handoff.owner.retire(worker.return_to_owner()).unwrap();

    // The exclusive device end may equal u64::MAX exactly.
    let mut handoff = open(&project, options.rate, 64);
    activation_period(&mut handoff, 0);
    let (mut worker, acknowledgment) = activation_start(&mut handoff, &project, options);
    handoff
        .owner
        .acknowledge(&acknowledgment, &scanner)
        .unwrap();
    let origin = u64::MAX - ACTIVATION_END;
    activation_period(&mut handoff, origin);
    assert_eq!(worker.run().unwrap().status, Ok(()));
    activation_assert_first(&worker, origin);
    for delta in (64..ACTIVATION_END).step_by(64) {
        worker.clear_trace();
        activation_period(&mut handoff, origin + delta);
        let completed = worker.run().unwrap();
        assert_eq!((completed.returned, completed.status), (true, Ok(())));
    }
    let trace = worker.trace();
    assert!(matches!(
        trace.first(),
        Some(Trace::Block { frames: 64, .. })
    ));
    activation_assert_stops(&trace[1..], u64::MAX);
    assert_eq!(worker.readback().held_keys, 0);
    handoff.owner.cancel();
    handoff.owner.retire(worker.return_to_owner()).unwrap();
}
