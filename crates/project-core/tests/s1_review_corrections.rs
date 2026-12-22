//! Regressions for the corrections after the S1 architecture review: bounded
//! copies and their dependencies, ties copied through the destination form,
//! the net effect of instrument changes in a batch, edits of existing grace
//! notes, the order of tie continuations, string conflicts inside one grace
//! chord and retunes that would need a provisional identity.
//!
//! Every expectation is an independent literal. The fixtures are built here
//! from the public API and need no file or external path.

use librecompose_project_core::*;

fn r(numerator: i64, denominator: u64) -> Rational {
    Rational::new(numerator, denominator).unwrap()
}

fn bar(id: u128) -> MeasureId {
    MeasureId::new(id).unwrap()
}

fn at(measure: u128, numerator: i64, denominator: u64) -> MeasurePosition {
    MeasurePosition::new(
        bar(measure),
        LocalOffset::new(r(numerator, denominator)).unwrap(),
    )
}

fn quarter() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

fn pitch(step: Step, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, Alteration::Natural, octave).unwrap()
}

fn fingering(string: u8, fret: u8) -> Fingering {
    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret))
}

const PART: u128 = 0x2_0001;
const STAFF: u128 = 0x3_0001;

fn part_id() -> PartId {
    PartId::new(PART).unwrap()
}

fn staff_id() -> StaffId {
    StaffId::new(STAFF).unwrap()
}

fn slot(voice: u8) -> VoiceSlot {
    VoiceSlot::new(staff_id(), VoiceNumber::new(voice).unwrap())
}

fn four_four_bars(count: u128) -> Vec<Measure> {
    let four = TimeSignature::new(4, 4).unwrap();
    (1..=count)
        .map(|id| Measure::with_time_signature(bar(id), four))
        .collect()
}

/// One part with one staff of the given voices.
fn project(
    instrument: InstrumentAssignment,
    timeline: Timeline,
    voices: Vec<Voice>,
    ties: Vec<Tie>,
) -> Project {
    let staff = Staff::new(staff_id(), voices).unwrap();
    let part = Part::new(part_id(), instrument, [staff]).unwrap();
    let score = Score::new([part]).unwrap().with_ties(ties).unwrap();
    Project::new(ProjectId::new(0x7_0001).unwrap(), timeline, Some(score)).unwrap()
}

fn open(project: Project) -> CommandService {
    CommandService::open(project, SessionId::new(0x6_0001).unwrap())
}

fn request(service: &CommandService, operation: u128, action: Action) -> Request {
    Request {
        project: service.snapshot().id(),
        session: service.session(),
        operation: OperationId::new(operation).unwrap(),
        expected: service.revision(),
        action,
    }
}

fn edit(commands: Vec<Command>) -> Action {
    Action::Edit {
        commands,
        playability: Playability::Report,
    }
}

fn propose(commands: Vec<Command>) -> Action {
    Action::Propose {
        commands,
        playability: Playability::Report,
    }
}

fn submit(
    service: &mut CommandService,
    operation: u128,
    action: Action,
) -> Result<Receipt, CommandError> {
    let request = request(service, operation, action);
    service.submit(request)
}

fn accept(service: &mut CommandService, operation: u128, action: Action) -> Receipt {
    submit(service, operation, action)
        .unwrap_or_else(|error| panic!("operation {operation} must be accepted: {error:?}"))
}

fn proposed(receipt: &Receipt) -> ProposalId {
    match receipt.outcome {
        Outcome::Proposed { proposal } => proposal,
        ref other => panic!("expected a proposal, got {other:?}"),
    }
}

fn approve(
    service: &mut CommandService,
    operation: u128,
    proposal: ProposalId,
) -> Result<Receipt, CommandError> {
    let review = service.review(proposal, Evidence::ScoreOnly)?;
    submit(service, operation, Action::Approve { proposal, review })
}

fn rejected(command: usize, reason: Rejection) -> Result<(), CommandError> {
    Err(CommandError::Rejected { command, reason })
}

/// A refusal leaves the music, the revision and both stacks as they were.
fn unchanged(service: &CommandService, start: &Project) {
    assert_eq!(service.snapshot(), start);
    assert_eq!(service.revision(), Revision::INITIAL);
    assert_eq!(service.undo_stack().len(), 0);
    assert_eq!(service.redo_stack().len(), 0);
}

fn copy(source: Vec<MeasureId>, target_start: u128) -> Command {
    Command::CopyMeasures {
        source,
        target_start: bar(target_start),
        scope: CopyScope::AllParts,
    }
}

fn first_voice(project: &Project) -> &Voice {
    &project.score().unwrap().parts()[0].staves()[0].voices()[0]
}

/// Copies within the limits of a voice, and refusals past them.
mod copy_capacity {
    use super::*;

    /// `bars` bars of 4/4 for one piano voice whose first bar holds 128 rests
    /// of a 128th note, or, with `grace`, 128 grace notes instead. With
    /// `tail`, the last bar holds one more of them.
    fn filled(bars: u128, grace: bool, tail: bool) -> Project {
        let places = (0..128_u16)
            .map(|index| (1, index))
            .chain(tail.then_some((bars, 0)));
        let voice = if grace {
            Voice::new(VoiceNumber::new(1).unwrap(), [])
                .unwrap()
                .with_grace_events(places.map(|(measure, sequence)| {
                    GraceEvent::new(
                        GraceEventId::new(0x10_0000 + measure * 1_000 + u128::from(sequence))
                            .unwrap(),
                        at(measure, 0, 1),
                        sequence,
                        GraceKind::Acciaccatura,
                        WrittenValue::new(NoteValue::Eighth, 0).unwrap(),
                        Note::pitched(
                            NoteId::new(0x20_0000 + measure * 1_000 + u128::from(sequence))
                                .unwrap(),
                            pitch(Step::C, 4),
                        ),
                    )
                    .unwrap()
                }))
                .unwrap()
        } else {
            Voice::new(
                VoiceNumber::new(1).unwrap(),
                places.map(|(measure, index)| {
                    Event::rest(
                        EventId::new(0x10_0000 + measure * 1_000 + u128::from(index)).unwrap(),
                        at(measure, i64::from(index), 32),
                        WrittenValue::new(NoteValue::HundredTwentyEighth, 0).unwrap(),
                    )
                    .unwrap()
                }),
            )
            .unwrap()
        };
        project(
            InstrumentAssignment::piano(),
            Timeline::new(four_four_bars(bars)).unwrap(),
            vec![voice],
            vec![],
        )
    }

    fn refused_both_ways(start: &Project, command: Command, reason: Rejection) {
        for action in [edit(vec![command.clone()]), propose(vec![command.clone()])] {
            let mut service = open(start.clone());
            assert_eq!(
                submit(&mut service, 1, action).map(|_| ()),
                rejected(0, reason.clone())
            );
            unchanged(&service, start);
        }
    }

    #[test]
    fn ordinary_events_fill_a_voice_exactly_and_one_more_bar_is_refused() {
        let start = filled(513, false, false);
        // Bar 1 stays: 128 + 511 × 128 = 65,536 events.
        let mut kept = open(start.clone());
        accept(&mut kept, 1, edit(vec![copy(vec![bar(1); 511], 2)]));
        assert_eq!(
            first_voice(kept.snapshot()).events().len(),
            Voice::MAX_EVENTS
        );
        refused_both_ways(
            &start,
            copy(vec![bar(1); 512], 2),
            Rejection::TooManyEvents(slot(1)),
        );
        // Bar 1 is a target too: 512 × 128 = 65,536 events.
        let mut overlapping = open(start.clone());
        accept(&mut overlapping, 1, edit(vec![copy(vec![bar(1); 512], 1)]));
        assert_eq!(
            first_voice(overlapping.snapshot()).events().len(),
            Voice::MAX_EVENTS
        );
        refused_both_ways(
            &start,
            copy(vec![bar(1); 513], 1),
            Rejection::TooManyEvents(slot(1)),
        );
        // One rest in bar 513, outside both targets, makes 65,537.
        let tail = filled(513, false, true);
        for (source, target) in [(511, 2), (512, 1)] {
            refused_both_ways(
                &tail,
                copy(vec![bar(1); source], target),
                Rejection::TooManyEvents(slot(1)),
            );
        }
    }

    #[test]
    fn a_later_voice_past_its_limit_refuses_the_whole_copy() {
        // Voice 1 fits exactly; voice 2 holds one more rest in bar 513.
        let rest = |id: u128, measure: u128, index: i64| {
            Event::rest(
                EventId::new(id).unwrap(),
                at(measure, index, 32),
                WrittenValue::new(NoteValue::HundredTwentyEighth, 0).unwrap(),
            )
            .unwrap()
        };
        let two = (0..128)
            .map(|index| rest(0x40_0000 + index as u128, 1, index))
            .chain([rest(0x40_1000, 513, 0)]);
        let start = project(
            InstrumentAssignment::piano(),
            Timeline::new(four_four_bars(513)).unwrap(),
            vec![
                first_voice(&filled(513, false, false)).clone(),
                Voice::new(VoiceNumber::new(2).unwrap(), two).unwrap(),
            ],
            vec![],
        );
        refused_both_ways(
            &start,
            copy(vec![bar(1); 511], 2),
            Rejection::TooManyEvents(slot(2)),
        );
    }

    #[test]
    fn grace_events_fill_a_voice_exactly_and_one_more_bar_is_refused() {
        let start = filled(129, true, false);
        // 128 + 127 × 128 = 16,384 grace events.
        let mut kept = open(start.clone());
        accept(&mut kept, 1, edit(vec![copy(vec![bar(1); 127], 2)]));
        assert_eq!(
            first_voice(kept.snapshot()).grace_events().len(),
            Voice::MAX_GRACE_EVENTS
        );
        refused_both_ways(
            &start,
            copy(vec![bar(1); 128], 2),
            Rejection::TooManyGraceEvents(slot(1)),
        );
        let mut overlapping = open(start.clone());
        accept(&mut overlapping, 1, edit(vec![copy(vec![bar(1); 128], 1)]));
        assert_eq!(
            first_voice(overlapping.snapshot()).grace_events().len(),
            Voice::MAX_GRACE_EVENTS
        );
        refused_both_ways(
            &start,
            copy(vec![bar(1); 129], 1),
            Rejection::TooManyGraceEvents(slot(1)),
        );
        // One grace event in bar 129, outside both targets, makes 16,385.
        let tail = filled(129, true, true);
        for (source, target) in [(127, 2), (128, 1)] {
            refused_both_ways(
                &tail,
                copy(vec![bar(1); source], target),
                Rejection::TooManyGraceEvents(slot(1)),
            );
        }
    }

    #[test]
    fn a_huge_repeated_selection_is_refused_before_it_is_built() {
        // 16,384 copies of 128 rests would hold 2,097,152 events.
        let start = filled(16_384, false, false);
        refused_both_ways(
            &start,
            copy(vec![bar(1); 16_384], 1),
            Rejection::TooManyEvents(slot(1)),
        );
        // A dense bar of 8,192 events copied 512 times.
        let length = OrdinaryLength::new(r(8_192, 32)).unwrap();
        let measures = (1..=512).map(|id| Measure::new(bar(id), length));
        let voice = Voice::new(
            VoiceNumber::new(1).unwrap(),
            (0..8_192_i64).map(|index| {
                Event::new(
                    EventId::new(0x10_0000 + index as u128).unwrap(),
                    at(1, index, 32),
                    WrittenValue::new(NoteValue::HundredTwentyEighth, 0).unwrap(),
                    Note::pitched(
                        NoteId::new(0x20_0000 + index as u128).unwrap(),
                        pitch(Step::C, 4),
                    ),
                )
                .unwrap()
            }),
        )
        .unwrap();
        let dense = project(
            InstrumentAssignment::piano(),
            Timeline::new(measures).unwrap(),
            vec![voice],
            vec![],
        );
        refused_both_ways(
            &dense,
            copy(vec![bar(1); 512], 1),
            Rejection::TooManyEvents(slot(1)),
        );
    }

    #[test]
    fn a_copy_footprint_past_its_budget_is_refused() {
        // 128 voices × 32,769 selected bars pass the budget of 4,194,304
        // voice bars; 32,768 bars meet it.
        let voices = (1..=128_u8)
            .map(|number| Voice::new(VoiceNumber::new(number).unwrap(), []).unwrap())
            .collect::<Vec<_>>();
        let start = project(
            InstrumentAssignment::piano(),
            Timeline::new(four_four_bars(32_769)).unwrap(),
            voices,
            vec![],
        );
        assert_eq!(Command::MAX_COPY_CELLS, 4_194_304);
        let all = (1..=32_769).map(bar).collect::<Vec<_>>();
        refused_both_ways(
            &start,
            copy(all.clone(), 1),
            Rejection::CopyTooLarge {
                cells: 4_194_432,
                limit: Command::MAX_COPY_CELLS,
            },
        );
        let mut service = open(start.clone());
        let receipt = accept(
            &mut service,
            1,
            propose(vec![copy(all[..32_768].to_vec(), 1)]),
        );
        assert!(
            service
                .proposal(proposed(&receipt))
                .unwrap()
                .writes()
                .is_empty()
        );
    }
}

/// What a copy reads and writes when its footprint is large.
mod copy_dependencies {
    use super::*;

    fn empty_voices(voices: u8, bars: u128) -> Project {
        project(
            InstrumentAssignment::piano(),
            Timeline::new(four_four_bars(bars)).unwrap(),
            (1..=voices)
                .map(|number| Voice::new(VoiceNumber::new(number).unwrap(), []).unwrap())
                .collect(),
            vec![],
        )
    }

    fn insert_c4(voice: u8, measure: u128) -> Command {
        Command::InsertNote {
            voice: slot(voice),
            position: at(measure, 0, 1),
            value: quarter(),
            input: NoteInput::Pitched {
                written: pitch(Step::C, 4),
            },
        }
    }

    #[test]
    fn an_empty_copy_of_many_voice_bars_reads_the_document_and_writes_nothing() {
        // 128 empty voices over 16,384 bars: 2,097,152 voice bars.
        let start = empty_voices(128, 16_384);
        let mut service = open(start.clone());
        let all = (1..=16_384).map(bar).collect::<Vec<_>>();
        let receipt = accept(&mut service, 1, propose(vec![copy(all, 1)]));
        let proposal = proposed(&receipt);
        let shown = service.proposal(proposal).unwrap();
        assert!(shown.writes().is_empty());
        // The document stands for every fact, also for the parts and the
        // voices that the copy reaches, so it is listed alone.
        assert_eq!(shown.reads(), [Dependency::Document]);
        assert!(
            !shown
                .reads()
                .iter()
                .any(|fact| matches!(fact, Dependency::Cell { .. }))
        );
        // Filling an empty source later makes the proposal stale.
        accept(&mut service, 2, edit(vec![insert_c4(7, 5)]));
        assert_eq!(service.changed(proposal), Ok(vec![Dependency::Document]));
    }

    #[test]
    fn a_small_empty_copy_keeps_its_cell_reads() {
        let start = empty_voices(1, 4);
        let mut service = open(start);
        let receipt = accept(
            &mut service,
            1,
            propose(vec![copy(vec![bar(1), bar(2)], 3)]),
        );
        let proposal = proposed(&receipt);
        let reads = service.proposal(proposal).unwrap().reads().to_vec();
        for measure in 1..=4 {
            assert!(reads.contains(&Dependency::Cell {
                voice: slot(1),
                measure: bar(measure),
            }));
        }
        assert!(!reads.contains(&Dependency::Document));
        accept(&mut service, 2, edit(vec![insert_c4(1, 1)]));
        assert_eq!(
            service.changed(proposal),
            Ok(vec![Dependency::Cell {
                voice: slot(1),
                measure: bar(1),
            }])
        );
    }

    #[test]
    fn a_copy_across_many_voices_keeps_its_cell_reads() {
        // 128 voices × 128 bars touch 16,384 cells, whose sibling voices are
        // the same 16,384 cells: within the budget, so each is read.
        let start = empty_voices(128, 128);
        let mut service = open(start);
        let source = (1..=64).map(bar).collect::<Vec<_>>();
        let receipt = accept(&mut service, 1, propose(vec![copy(source, 65)]));
        let reads = service
            .proposal(proposed(&receipt))
            .unwrap()
            .reads()
            .to_vec();
        assert!(!reads.contains(&Dependency::Document));
        assert!(reads.contains(&Dependency::Cell {
            voice: slot(128),
            measure: bar(128),
        }));
    }

    #[test]
    fn sibling_reads_at_the_budget_are_listed_and_one_bar_more_reads_the_document() {
        // A note in each of 512 bars of voice 1 reads all 128 voices of
        // those bars: 65,536 cells, listed one by one. A 513th bar passes the
        // budget, and the proposal reads the whole document instead.
        let start = empty_voices(128, 513);
        let notes = |bars: u128| (1..=bars).map(|m| insert_c4(1, m)).collect::<Vec<_>>();
        let mut service = open(start);
        let at_budget = proposed(&accept(&mut service, 1, propose(notes(512))));
        let reads = service.proposal(at_budget).unwrap().reads().to_vec();
        assert!(!reads.contains(&Dependency::Document));
        let cells = |reads: &[Dependency]| {
            reads
                .iter()
                .filter(|fact| matches!(fact, Dependency::Cell { .. }))
                .count()
        };
        assert_eq!(cells(&reads), 65_536);

        let past = proposed(&accept(&mut service, 2, propose(notes(513))));
        let shown = service.proposal(past).unwrap();
        assert!(shown.reads().contains(&Dependency::Document));
        assert_eq!(cells(shown.reads()), 0);
        assert_eq!(shown.writes().len(), 513);
    }

    #[test]
    fn a_batch_that_passes_the_cell_budget_reads_only_the_document() {
        // The copy records exactly 65,536 cells: 128 voices in bars 1–512.
        // The note in bar 513 passes the budget, so the proposal reads the
        // whole document and no cell, and still writes that note's cell.
        let start = empty_voices(128, 513);
        let mut service = open(start);
        let source = (1..=256).map(bar).collect::<Vec<_>>();
        let receipt = accept(
            &mut service,
            1,
            propose(vec![copy(source, 257), insert_c4(1, 513)]),
        );
        let shown = service.proposal(proposed(&receipt)).unwrap();
        // The copy recorded which part it reaches. Like its cells, that gives
        // way to the document, which is listed alone.
        assert_eq!(shown.reads(), [Dependency::Document]);
        assert!(
            !shown
                .reads()
                .iter()
                .any(|fact| matches!(fact, Dependency::Cell { .. }))
        );
        assert_eq!(
            shown.writes(),
            [Dependency::Cell {
                voice: slot(1),
                measure: bar(513),
            }]
        );
    }

    #[test]
    fn a_copy_past_the_budget_after_a_smaller_one_reads_only_the_document() {
        // The first copy records its 256 cells and the part it reaches. The
        // second one would pass the budget, so the whole document stands for
        // both of them.
        let start = empty_voices(128, 1_024);
        let mut service = open(start);
        let source = (1..=512).map(bar).collect::<Vec<_>>();
        let receipt = accept(
            &mut service,
            1,
            propose(vec![copy(vec![bar(1)], 2), copy(source, 513)]),
        );
        let shown = service.proposal(proposed(&receipt)).unwrap();
        assert_eq!(shown.reads(), [Dependency::Document]);
        assert!(shown.writes().is_empty());
    }

    #[test]
    fn a_batch_that_passes_the_budget_only_when_its_reads_are_listed_reads_only_the_document() {
        // Found by the independent review. The copy records 65,280 cells and
        // the three notes one more each, which is within the budget. Listed
        // with the other 127 voices of the part in those three bars, the
        // reads pass it, and the document stands for the cells and for what
        // the copy reached.
        let start = empty_voices(128, 602);
        let mut service = open(start);
        let source = (1..=255).map(bar).collect::<Vec<_>>();
        let commands = vec![
            copy(source, 256),
            insert_c4(1, 600),
            insert_c4(1, 601),
            insert_c4(1, 602),
        ];
        let receipt = accept(&mut service, 1, propose(commands));
        let shown = service.proposal(proposed(&receipt)).unwrap();
        assert_eq!(shown.reads(), [Dependency::Document]);
        assert_eq!(shown.writes().len(), 3);
    }

    #[test]
    fn what_other_commands_read_stays_listed_beside_the_document() {
        // A clef reads the markings of its staff, the instrument of its part,
        // the grid and the form. Copies reach the same part and the same
        // grid. Only what the copies reached gives way to the document.
        let clef = || Command::SetClef {
            staff: staff_id(),
            position: at(1, 0, 1),
            clef: Clef::Bass,
        };
        let of_the_clef = [
            Dependency::StaffMarkings(staff_id()),
            Dependency::Instrument(part_id()),
            Dependency::Grid,
            Dependency::Form,
        ];
        let bars = |first, last| (first..=last).map(bar).collect::<Vec<_>>();
        let reads = |commands: Vec<Command>| {
            let mut service = open(empty_voices(128, 1_024));
            let receipt = accept(&mut service, 1, propose(commands));
            let shown = service.proposal(proposed(&receipt)).unwrap();
            shown.reads().to_vec()
        };

        // A small copy, then one that would record more cells than the
        // budget holds: the document is read from then on.
        let mut expected = of_the_clef.to_vec();
        expected.push(Dependency::Document);
        let recorded = reads(vec![clef(), copy(bars(1, 1), 2), copy(bars(1, 512), 513)]);
        assert_eq!(recorded, expected);

        // A copy within the budget, and three notes whose bars pass it only
        // when the other voices of the part are listed: the document comes
        // first.
        let mut expected = vec![Dependency::Document];
        expected.extend(of_the_clef);
        let mut commands = vec![clef(), copy(bars(1, 255), 256)];
        commands.extend([600, 601, 602].map(|measure| insert_c4(1, measure)));
        assert_eq!(reads(commands), expected);
    }

    #[test]
    fn fallback_cells_follow_grid_order_in_every_fresh_service() {
        // This copy passes the recorded-cell budget. Eight changed bars of
        // one voice therefore need the fallback ordering rather than their
        // hash-table iteration order. Repeat the same operation on fresh
        // services to pin its deterministic result.
        let source_bars = [1_u128, 2, 4, 8, 16, 32, 64, 128];
        let voices = (1..=128_u8)
            .map(|number| {
                let events = if number == 1 {
                    source_bars
                        .into_iter()
                        .map(|measure| {
                            Event::new(
                                EventId::new(0x1000 + measure).unwrap(),
                                at(measure, 0, 1),
                                quarter(),
                                Note::pitched(
                                    NoteId::new(0x2000 + measure).unwrap(),
                                    pitch(Step::C, 4),
                                ),
                            )
                            .unwrap()
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                Voice::new(VoiceNumber::new(number).unwrap(), events).unwrap()
            })
            .collect();
        let start = project(
            InstrumentAssignment::piano(),
            Timeline::new(four_four_bars(1_024)).unwrap(),
            voices,
            vec![],
        );
        let expected = [513, 514, 516, 520, 528, 544, 576, 640].map(bar);
        let expected_writes = expected.map(|measure| Dependency::Cell {
            voice: slot(1),
            measure,
        });
        for _ in 0..8 {
            let mut service = open(start.clone());
            let source = (1..=512).map(bar).collect();
            let receipt = accept(&mut service, 1, propose(vec![copy(source, 513)]));
            let shown = service.proposal(proposed(&receipt)).unwrap();
            assert!(shown.reads().contains(&Dependency::Document));
            assert_eq!(
                shown
                    .region()
                    .iter()
                    .map(|span| span.measure)
                    .collect::<Vec<_>>(),
                expected
            );
            assert_eq!(shown.writes(), expected_writes);
        }
    }

    #[test]
    fn a_large_copy_writes_every_cell_it_changes() {
        // 128 voices × 1,024 bars; voice 1 holds C4 in bars 1 and 100 and
        // D4 in bar 513, voice 2 holds E4 in bar 600. Bars 1–512 are copied
        // over 513–1,024, so bars 513 and 612 of voice 1 get C4 and bar 600
        // of voice 2, the target of empty bar 88, loses its note. The writes
        // follow score order, then grid order.
        let note = |id: u128, measure: u128, step: Step| {
            Event::new(
                EventId::new(id).unwrap(),
                at(measure, 0, 1),
                quarter(),
                Note::pitched(NoteId::new(id + 0x100).unwrap(), pitch(step, 4)),
            )
            .unwrap()
        };
        let voices = (1..=128_u8)
            .map(|number| {
                let events = match number {
                    1 => vec![
                        note(0x1001, 1, Step::C),
                        note(0x1004, 100, Step::C),
                        note(0x1002, 513, Step::D),
                    ],
                    2 => vec![note(0x1003, 600, Step::E)],
                    _ => vec![],
                };
                Voice::new(VoiceNumber::new(number).unwrap(), events).unwrap()
            })
            .collect();
        let start = project(
            InstrumentAssignment::piano(),
            Timeline::new(four_four_bars(1_024)).unwrap(),
            voices,
            vec![],
        );
        let mut service = open(start);
        let source = (1..=512).map(bar).collect::<Vec<_>>();
        let receipt = accept(&mut service, 1, propose(vec![copy(source, 513)]));
        let proposal = proposed(&receipt);
        let shown = service.proposal(proposal).unwrap();
        assert!(shown.reads().contains(&Dependency::Document));
        assert_eq!(
            shown.writes(),
            [
                Dependency::Cell {
                    voice: slot(1),
                    measure: bar(513),
                },
                Dependency::Cell {
                    voice: slot(1),
                    measure: bar(612),
                },
                Dependency::Cell {
                    voice: slot(2),
                    measure: bar(600),
                },
            ]
        );
        approve(&mut service, 2, proposal).unwrap();
        let voices = service.snapshot().score().unwrap().parts()[0].staves()[0].voices();
        let in_bar = |voice: &Voice, measure: u128| {
            voice
                .events()
                .iter()
                .filter(|event| event.position().measure() == bar(measure))
                .flat_map(|event| event.notes().iter().map(|note| note.sounding().unwrap()))
                .collect::<Vec<_>>()
        };
        assert_eq!(in_bar(&voices[0], 513), [pitch(Step::C, 4)]);
        assert_eq!(in_bar(&voices[0], 612), [pitch(Step::C, 4)]);
        assert!(in_bar(&voices[1], 600).is_empty());
    }
}

/// Ties copied between notes the copy maps, through the destination form.
mod copy_ties {
    use super::*;

    fn note_id(n: u128) -> NoteId {
        NoteId::new(n + 1_000).unwrap()
    }

    /// A C4 quarter `n` at `start` of `measure`.
    fn c4(n: u128, measure: u128, start: i64) -> Event {
        Event::new(
            EventId::new(n + 100).unwrap(),
            at(measure, start, 1),
            quarter(),
            Note::pitched(note_id(n), pitch(Step::C, 4)),
        )
        .unwrap()
    }

    fn tied(form: &[u128], bars: Vec<Measure>, events: Vec<Event>, ties: Vec<Tie>) -> Project {
        project(
            InstrumentAssignment::piano(),
            Timeline::new(bars)
                .unwrap()
                .with_form(form.iter().copied().map(bar))
                .unwrap(),
            vec![Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap()],
            ties,
        )
    }

    fn copied(service: &mut CommandService, source: &[u128], target: u128) -> Vec<NoteId> {
        let receipt = accept(
            service,
            1,
            edit(vec![copy(
                source.iter().copied().map(bar).collect(),
                target,
            )]),
        );
        let Outcome::Edited { results, .. } = receipt.outcome else {
            panic!("the copy must commit");
        };
        let CommandResult::MeasuresCopied { notes, .. } = &results[0] else {
            panic!("expected a copy result");
        };
        notes.clone()
    }

    fn ties_of(service: &CommandService) -> Vec<Tie> {
        service.snapshot().score().unwrap().ties().to_vec()
    }

    fn attacks(project: &Project) -> Vec<i64> {
        let rate = SampleRate::new(48_000).unwrap();
        project
            .playback(rate)
            .unwrap()
            .events()
            .iter()
            .map(|event| event.start().get())
            .collect()
    }

    /// Bars 1, 2 and 3 in the form 1, 2, 1, 3 and bars 4, 5 and 6 in 4, 5,
    /// 4, 6: the last beat of bar 1 is tied into both endings.
    fn branching() -> Project {
        tied(
            &[1, 2, 1, 3, 4, 5, 4, 6],
            four_four_bars(6),
            vec![c4(1, 1, 3), c4(2, 2, 0), c4(3, 3, 0)],
            vec![
                Tie::new(note_id(1), note_id(2)),
                Tie::new(note_id(1), note_id(3)),
            ],
        )
    }

    #[test]
    fn a_forward_tie_is_copied() {
        let start = tied(
            &[1, 2, 3, 4],
            four_four_bars(4),
            vec![c4(1, 1, 3), c4(2, 2, 0)],
            vec![Tie::new(note_id(1), note_id(2))],
        );
        let mut service = open(start);
        let ids = copied(&mut service, &[1, 2], 3);
        assert!(ties_of(&service).contains(&Tie::new(ids[0], ids[1])));
    }

    #[test]
    fn a_backward_copy_keeps_its_ties_inside_and_across_the_bar() {
        // Bars 3 and 4 copied back onto bars 1 and 2: the tie inside bar 3
        // and the tie across its bar line land on the copies.
        let start = tied(
            &[1, 2, 3, 4],
            four_four_bars(4),
            vec![c4(1, 3, 2), c4(2, 3, 3), c4(3, 4, 0)],
            vec![
                Tie::new(note_id(1), note_id(2)),
                Tie::new(note_id(2), note_id(3)),
            ],
        );
        let mut service = open(start);
        let ids = copied(&mut service, &[3, 4], 1);
        let ties = ties_of(&service);
        assert!(ties.contains(&Tie::new(ids[0], ids[1])));
        assert!(ties.contains(&Tie::new(ids[1], ids[2])));
        assert_eq!(ties.len(), 4);
    }

    #[test]
    fn a_repeat_back_tie_is_copied() {
        let start = tied(
            &[1, 2, 1, 2, 3, 4, 3, 4],
            four_four_bars(4),
            vec![c4(1, 1, 0), c4(2, 2, 3)],
            vec![Tie::new(note_id(2), note_id(1))],
        );
        let mut service = open(start);
        let ids = copied(&mut service, &[1, 2], 3);
        assert!(ties_of(&service).contains(&Tie::new(ids[1], ids[0])));
    }

    #[test]
    fn ties_into_both_endings_are_copied_and_keep_the_attacks() {
        let start = branching();
        assert_eq!(attacks(&start), [72_000, 264_000]);
        let mut service = open(start);
        let ids = copied(&mut service, &[1, 2, 3], 4);
        let ties = ties_of(&service);
        assert!(ties.contains(&Tie::new(ids[0], ids[1])));
        assert!(ties.contains(&Tie::new(ids[0], ids[2])));
        assert_eq!(ties.len(), 4);
        assert_eq!(
            attacks(service.snapshot()),
            [72_000, 264_000, 456_000, 648_000]
        );
    }

    #[test]
    fn a_tie_copied_into_both_endings_is_stored_in_selection_order() {
        // Bar 1 ties into bar 2 only. Copying bars 1, 2 and 2 onto 4, 5 and
        // 6 ties the copy of bar 1 into both endings, 5 and 6, always in
        // that order.
        let start = tied(
            &[1, 2, 1, 3, 4, 5, 4, 6],
            four_four_bars(6),
            vec![c4(1, 1, 3), c4(2, 2, 0)],
            vec![Tie::new(note_id(1), note_id(2))],
        );
        for _ in 0..16 {
            let mut service = open(start.clone());
            let ids = copied(&mut service, &[1, 2, 2], 4);
            assert_eq!(
                ties_of(&service),
                [
                    Tie::new(note_id(1), note_id(2)),
                    Tie::new(ids[0], ids[1]),
                    Tie::new(ids[0], ids[2]),
                ]
            );
        }
    }

    #[test]
    fn a_proposed_copy_matches_the_edit_and_manual_entry_through_history() {
        let start = branching();
        let mut edited = open(start.clone());
        copied(&mut edited, &[1, 2, 3], 4);

        let mut service = open(start.clone());
        let receipt = accept(
            &mut service,
            1,
            propose(vec![copy(vec![bar(1), bar(2), bar(3)], 4)]),
        );
        let proposal = proposed(&receipt);
        let review = service.review(proposal, Evidence::ScoreOnly).unwrap();
        let approval = request(&service, 2, Action::Approve { proposal, review });
        let approved = service.submit(approval.clone()).unwrap();
        assert_eq!(service.snapshot(), edited.snapshot());
        // A lost reply is answered once, from its receipt.
        assert_eq!(service.submit(approval), Ok(approved));
        accept(&mut service, 3, Action::Undo);
        assert_eq!(service.snapshot().score(), start.score());
        accept(&mut service, 4, Action::Redo);
        assert_eq!(service.snapshot().score(), edited.snapshot().score());

        // The same music entered by hand plays the same attacks.
        let manual = tied(
            &[1, 2, 1, 3, 4, 5, 4, 6],
            four_four_bars(6),
            vec![
                c4(1, 1, 3),
                c4(2, 2, 0),
                c4(3, 3, 0),
                c4(4, 4, 3),
                c4(5, 5, 0),
                c4(6, 6, 0),
            ],
            vec![
                Tie::new(note_id(1), note_id(2)),
                Tie::new(note_id(1), note_id(3)),
                Tie::new(note_id(4), note_id(5)),
                Tie::new(note_id(4), note_id(6)),
            ],
        );
        assert_eq!(attacks(service.snapshot()), attacks(&manual));
    }

    #[test]
    fn a_delegate_copies_only_with_every_target_bar_granted() {
        let start = branching();
        let mut service = open(start);
        let measures = |ids: &[u128]| Target::Measures {
            part: part_id(),
            measures: ids.iter().copied().map(bar).collect(),
        };
        let partial = service.grant(vec![measures(&[4, 5])]).unwrap();
        let whole = service.grant(vec![measures(&[4, 5, 6])]).unwrap();
        let ask = |operation| Request {
            project: ProjectId::new(0x7_0001).unwrap(),
            session: SessionId::new(0x6_0001).unwrap(),
            operation: OperationId::new(operation).unwrap(),
            expected: Revision::INITIAL,
            action: propose(vec![copy(vec![bar(1), bar(2), bar(3)], 4)]),
        };
        assert!(matches!(
            service.delegate(partial).submit(ask(1)),
            Err(CommandError::OutOfScope { .. })
        ));
        assert!(service.delegate(whole).submit(ask(2)).is_ok());
    }

    #[test]
    fn chord_tones_keep_their_own_ties() {
        let chord = |id: u128, measure: u128, start: i64, first: u128| {
            Event::chord(
                EventId::new(id).unwrap(),
                at(measure, start, 1),
                quarter(),
                [
                    Note::pitched(note_id(first), pitch(Step::C, 4)),
                    Note::pitched(note_id(first + 1), pitch(Step::E, 4)),
                ],
            )
            .unwrap()
        };
        let start = tied(
            &[1, 2, 3, 4],
            four_four_bars(4),
            vec![chord(201, 1, 3, 1), chord(202, 2, 0, 3)],
            vec![
                Tie::new(note_id(1), note_id(3)),
                Tie::new(note_id(2), note_id(4)),
            ],
        );
        let mut service = open(start);
        let ids = copied(&mut service, &[1, 2], 3);
        let ties = ties_of(&service);
        assert!(ties.contains(&Tie::new(ids[0], ids[2])));
        assert!(ties.contains(&Tie::new(ids[1], ids[3])));
        assert_eq!(ties.len(), 4);
    }

    #[test]
    fn a_repeated_source_ties_only_where_the_form_continues() {
        // Bars 1 and 2 copied twice into 3, 4, 5 and 6, played straight: the
        // copies tie 3 → 4 and 5 → 6, never 3 → 6 or 5 → 4.
        let start = tied(
            &[1, 2, 3, 4, 5, 6],
            four_four_bars(6),
            vec![c4(1, 1, 3), c4(2, 2, 0)],
            vec![Tie::new(note_id(1), note_id(2))],
        );
        let mut service = open(start);
        let ids = copied(&mut service, &[1, 2, 1, 2], 3);
        let ties = ties_of(&service);
        assert_eq!(ids.len(), 4);
        assert!(ties.contains(&Tie::new(ids[0], ids[1])));
        assert!(ties.contains(&Tie::new(ids[2], ids[3])));
        assert_eq!(ties.len(), 3);
    }

    #[test]
    fn ties_that_cannot_hold_in_the_destination_are_dropped() {
        // Bar 3 is five quarters long, so the copied last beat of bar 1 no
        // longer reaches the bar line; the tie inside bar 1 still holds.
        let mut bars = four_four_bars(4);
        bars[2] = Measure::new(bar(3), OrdinaryLength::new(r(5, 1)).unwrap());
        let start = tied(
            &[1, 2, 3, 4],
            bars,
            vec![c4(1, 1, 2), c4(2, 1, 3), c4(3, 2, 0)],
            vec![
                Tie::new(note_id(1), note_id(2)),
                Tie::new(note_id(2), note_id(3)),
            ],
        );
        let mut service = open(start);
        let ids = copied(&mut service, &[1, 2], 3);
        let ties = ties_of(&service);
        assert!(ties.contains(&Tie::new(ids[0], ids[1])));
        assert!(!ties.contains(&Tie::new(ids[1], ids[2])));
        assert_eq!(ties.len(), 3);
    }

    #[test]
    fn ties_leaving_the_selection_or_into_overwritten_notes_go() {
        // Bar 1 ties into bar 2, which is not copied, and bar 2 ties into
        // bar 3, which the copy overwrites.
        let start = tied(
            &[1, 2, 3, 4],
            four_four_bars(4),
            vec![c4(1, 1, 3), c4(2, 2, 0), c4(3, 2, 3), c4(4, 3, 0)],
            vec![
                Tie::new(note_id(1), note_id(2)),
                Tie::new(note_id(3), note_id(4)),
            ],
        );
        let mut service = open(start);
        copied(&mut service, &[1], 3);
        assert_eq!(ties_of(&service), [Tie::new(note_id(1), note_id(2))]);
    }
}

/// Tie continuations in performance order.
mod tie_order {
    use super::*;

    #[test]
    fn ties_within_and_across_the_bar_merge_by_onset() {
        // Voice 1 holds a half note C4 on beat 3 tied across the bar line.
        // Voice 2 holds eighth notes E4 on beat 4 and its off-beat, tied
        // within the bar. The half note starts first, so its continuation
        // comes first in each pass, ahead of the tie within the bar.
        let id = |n: u128| NoteId::new(n).unwrap();
        let note = |n: u128, position: MeasurePosition, value: NoteValue, step: Step| {
            Event::new(
                EventId::new(n + 100).unwrap(),
                position,
                WrittenValue::new(value, 0).unwrap(),
                Note::pitched(id(n), pitch(step, 4)),
            )
            .unwrap()
        };
        let first = Voice::new(
            VoiceNumber::new(1).unwrap(),
            [
                note(1, at(1, 2, 1), NoteValue::Half, Step::C),
                note(2, at(2, 0, 1), NoteValue::Quarter, Step::C),
            ],
        )
        .unwrap();
        let second = Voice::new(
            VoiceNumber::new(2).unwrap(),
            [
                note(11, at(1, 3, 1), NoteValue::Eighth, Step::E),
                note(12, at(1, 7, 2), NoteValue::Eighth, Step::E),
            ],
        )
        .unwrap();
        let start = project(
            InstrumentAssignment::piano(),
            Timeline::new(four_four_bars(2))
                .unwrap()
                .with_form([bar(1), bar(2), bar(1), bar(2)])
                .unwrap(),
            vec![first, second],
            vec![Tie::new(id(11), id(12)), Tie::new(id(1), id(2))],
        );
        let order = start
            .tie_continuations()
            .unwrap()
            .iter()
            .map(|link| (link.from_occurrence.pass(), link.from_note))
            .collect::<Vec<_>>();
        assert_eq!(order, [(1, id(1)), (1, id(11)), (2, id(1)), (2, id(11))]);
    }

    #[test]
    fn continuations_follow_the_occurrence_then_the_onset_then_score_order() {
        // Bar 1 holds C4 quarters on beats 1–4, tied 1→2, 2→3 and 3→4 but
        // listed 3→4, 1→2, 2→3, and on beat 1 a chord of D4 and E4 tied to
        // the next beat in the order E4, D4. The form plays bar 1 twice.
        let id = NoteId::new;
        let c4 = |n: u128, beat: i64| {
            Event::new(
                EventId::new(n + 100).unwrap(),
                at(1, beat, 1),
                quarter(),
                Note::pitched(id(n).unwrap(), pitch(Step::C, 4)),
            )
            .unwrap()
        };
        let voice = Voice::new(
            VoiceNumber::new(1).unwrap(),
            [c4(1, 0), c4(2, 1), c4(3, 2), c4(4, 3)],
        )
        .unwrap();
        let chord = |n: u128, beat: i64| {
            Event::chord(
                EventId::new(n + 100).unwrap(),
                at(1, beat, 1),
                quarter(),
                [
                    Note::pitched(id(n).unwrap(), pitch(Step::D, 4)),
                    Note::pitched(id(n + 1).unwrap(), pitch(Step::E, 4)),
                ],
            )
            .unwrap()
        };
        let second =
            Voice::new(VoiceNumber::new(2).unwrap(), [chord(11, 0), chord(13, 1)]).unwrap();
        let tie = |from: u128, to: u128| Tie::new(id(from).unwrap(), id(to).unwrap());
        let start = project(
            InstrumentAssignment::piano(),
            Timeline::new(four_four_bars(1))
                .unwrap()
                .with_form([bar(1), bar(1)])
                .unwrap(),
            vec![voice, second],
            vec![tie(3, 4), tie(1, 2), tie(12, 14), tie(2, 3), tie(11, 13)],
        );
        let order = start
            .tie_continuations()
            .unwrap()
            .iter()
            .map(|link| (link.from_occurrence.pass(), link.from_note))
            .collect::<Vec<_>>();
        let note = |n: u128| id(n).unwrap();
        let pass = |number: u32| {
            [
                (number, note(1)),
                (number, note(11)),
                (number, note(12)),
                (number, note(2)),
                (number, note(3)),
            ]
        };
        assert_eq!(order, [pass(1), pass(2)].concat());
    }
}

/// Instrument changes judged by the net effect of the whole batch.
mod net_effect {
    use super::*;

    fn sound(n: u128) -> PercussionSoundId {
        PercussionSoundId::new(n).unwrap()
    }

    fn note(n: u128) -> NoteId {
        NoteId::new(n).unwrap()
    }

    /// A kick and a snare on beats 1 and 2; the snare sounds 38 and the kick
    /// `kick`.
    fn drums(kick: Option<u8>) -> Project {
        let kit = PercussionKit::new([
            PercussionSound::new(sound(1), "kick", kick).unwrap(),
            PercussionSound::new(sound(2), "snare", Some(38)).unwrap(),
        ])
        .unwrap();
        let hit = |n: u128, beat: i64, sound_id: u128| {
            Event::new(
                EventId::new(n + 100).unwrap(),
                at(1, beat, 1),
                quarter(),
                Note::percussion(note(n), sound(sound_id)),
            )
            .unwrap()
        };
        project(
            InstrumentAssignment::percussion(kit),
            Timeline::new([Measure::new(bar(1), OrdinaryLength::new(r(4, 1)).unwrap())]).unwrap(),
            vec![Voice::new(VoiceNumber::new(1).unwrap(), [hit(1, 0, 1), hit(2, 1, 2)]).unwrap()],
            vec![],
        )
    }

    fn remap(sound_id: u128, midi: Option<u8>) -> Command {
        Command::RemapPercussion {
            part: part_id(),
            sound: sound(sound_id),
            midi,
        }
    }

    fn sound_of(note_id: u128, sound_id: u128) -> Command {
        Command::ChangePercussionSound {
            note: note(note_id),
            sound: sound(sound_id),
        }
    }

    /// The snare moves to the kick, its mapping goes, and it moves back: its
    /// stored note ends as it was, but it no longer sounds.
    fn moved_around_remap() -> Vec<Command> {
        vec![sound_of(2, 1), remap(2, None), sound_of(2, 2)]
    }

    fn with(commands: Vec<Command>, playability: Playability) -> Action {
        Action::Edit {
            commands,
            playability,
        }
    }

    fn diagnostics_of(receipt: Receipt) -> Vec<Diagnostic> {
        match receipt.outcome {
            Outcome::Edited { diagnostics, .. } => diagnostics,
            other => panic!("expected an edit, got {other:?}"),
        }
    }

    fn unmapped_snare() -> Diagnostic {
        Diagnostic::UnmappedPercussionSound {
            note: note(2),
            sound: sound(2),
        }
    }

    #[test]
    fn a_snare_that_returns_to_a_lost_mapping_is_refused_when_required() {
        let start = drums(Some(36));
        assert!(start.diagnostics().is_empty());
        for action in [
            with(moved_around_remap(), Playability::Require),
            Action::Propose {
                commands: moved_around_remap(),
                playability: Playability::Require,
            },
        ] {
            let mut service = open(start.clone());
            let refusal = submit(&mut service, 1, action).unwrap_err();
            let CommandError::Unplayable {
                diagnostics, notes, ..
            } = refusal
            else {
                panic!("expected an unplayable refusal, got {refusal:?}");
            };
            assert_eq!(diagnostics, [unmapped_snare()]);
            assert_eq!(notes.len(), 1);
            assert_eq!(notes[0].source.note, note(2));
            assert_eq!(notes[0].source.position, at(1, 1, 1));
            assert!(!notes[0].created);
            // The steps that changed the snare itself; the remap changed
            // the kick it played at that moment.
            assert_eq!(notes[0].commands, [0, 2]);
            unchanged(&service, &start);
        }
        // The control: removing the mapping directly.
        let mut service = open(start.clone());
        let CommandError::Unplayable { notes, .. } = submit(
            &mut service,
            1,
            with(vec![remap(2, None)], Playability::Require),
        )
        .unwrap_err() else {
            panic!("expected an unplayable refusal");
        };
        assert_eq!(notes[0].commands, [0]);
    }

    #[test]
    fn a_snare_that_returns_to_a_lost_mapping_is_reported() {
        let mut direct = open(drums(Some(36)));
        let mut indirect = open(drums(Some(36)));
        let first = accept(
            &mut direct,
            1,
            with(vec![remap(2, None)], Playability::Report),
        );
        let second = accept(
            &mut indirect,
            1,
            with(moved_around_remap(), Playability::Report),
        );
        assert_eq!(direct.snapshot(), indirect.snapshot());
        assert_eq!(diagnostics_of(first), [unmapped_snare()]);
        assert_eq!(diagnostics_of(second), [unmapped_snare()]);
    }

    #[test]
    fn a_mapping_only_proposal_shows_its_instrument_write_and_the_note_it_silences() {
        // The stored snare is unchanged, so the music diff is empty. The
        // reviewer sees the instrument write, the snare's finding and the
        // snare described in the base and in the candidate.
        let start = drums(Some(36));
        let mut service = open(start.clone());
        let receipt = accept(
            &mut service,
            1,
            Action::Propose {
                commands: moved_around_remap(),
                playability: Playability::Report,
            },
        );
        let shown = service.proposal(proposed(&receipt)).unwrap();
        assert!(shown.events().is_empty());
        assert!(shown.notes().is_empty());
        assert!(shown.writes().contains(&Dependency::Instrument(part_id())));
        assert_eq!(shown.diagnostics(), [unmapped_snare()]);
        let midi = |project: &Project| project.describe_note(note(2)).unwrap().midi();
        assert_eq!(midi(&start), Some(38));
        assert_eq!(midi(shown.candidate().unwrap()), None);
    }

    /// The kick, unmapped, is mapped and unmapped again on the way to a new
    /// snare sound.
    fn restored_kick() -> Vec<Command> {
        vec![remap(1, Some(36)), remap(1, None), remap(2, Some(40))]
    }

    #[test]
    fn an_unmapped_kick_restored_in_the_batch_is_not_the_batch_s_doing() {
        let start = drums(None);
        let kick = Diagnostic::UnmappedPercussionSound {
            note: note(1),
            sound: sound(1),
        };
        assert_eq!(start.diagnostics(), [kick]);
        let mut simple = open(start.clone());
        accept(
            &mut simple,
            1,
            with(vec![remap(2, Some(40))], Playability::Require),
        );
        let mut service = open(start.clone());
        let receipt = accept(&mut service, 1, with(restored_kick(), Playability::Require));
        assert_eq!(service.snapshot(), simple.snapshot());
        assert!(diagnostics_of(receipt).is_empty());
        // The project still carries the kick's old finding.
        assert_eq!(service.snapshot().diagnostics(), [kick]);

        let mut reported = open(start.clone());
        let receipt = accept(&mut reported, 1, with(restored_kick(), Playability::Report));
        assert!(diagnostics_of(receipt).is_empty());

        let mut proposer = open(start);
        let receipt = accept(
            &mut proposer,
            1,
            Action::Propose {
                commands: restored_kick(),
                playability: Playability::Require,
            },
        );
        let proposal = proposed(&receipt);
        assert!(
            proposer
                .proposal(proposal)
                .unwrap()
                .diagnostics()
                .is_empty()
        );
        approve(&mut proposer, 2, proposal).unwrap();
        assert_eq!(proposer.snapshot().diagnostics(), [kick]);
    }

    #[test]
    fn a_retune_round_trip_leaves_untouched_conflicts_out() {
        // A chord of two notes on string 1 conflicts in the snapshot. The
        // batch tunes string 1 up and back down and drops string 6 to D.
        let chord = Event::chord(
            EventId::new(0x101).unwrap(),
            at(1, 0, 1),
            quarter(),
            [
                Note::fretted(note(1), pitch(Step::E, 4), fingering(1, 0)),
                Note::fretted(note(2), pitch(Step::F, 4), fingering(1, 1)),
            ],
        )
        .unwrap();
        let start = project(
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            Timeline::new([Measure::new(bar(1), OrdinaryLength::new(r(4, 1)).unwrap())]).unwrap(),
            vec![Voice::new(VoiceNumber::new(1).unwrap(), [chord]).unwrap()],
            vec![],
        );
        assert_eq!(start.diagnostics().len(), 1);
        let tuning = |first: Step, sixth: Step| {
            Tuning::new([
                pitch(first, 4),
                pitch(Step::B, 3),
                pitch(Step::G, 3),
                pitch(Step::D, 3),
                pitch(Step::A, 2),
                pitch(sixth, 2),
            ])
            .unwrap()
        };
        let retune = |first: Step, sixth: Step| Command::RetunePart {
            part: part_id(),
            instrument: FrettedInstrument::guitar(tuning(first, sixth), Fret::new(22), Capo::NONE)
                .unwrap(),
            policy: RetunePolicy::PreserveFrets {
                fallback_key: KeySignature::new(0).unwrap(),
            },
        };
        let mut service = open(start.clone());
        let receipt = accept(
            &mut service,
            1,
            with(
                vec![retune(Step::F, Step::E), retune(Step::E, Step::D)],
                Playability::Require,
            ),
        );
        assert!(diagnostics_of(receipt).is_empty());
        assert_eq!(service.snapshot().diagnostics(), start.diagnostics());
    }
}

/// Edits of existing grace notes.
mod grace_edits {
    use super::*;

    const GRACE: u128 = 0x5_0001;
    const NOTE: u128 = 0x5_0002;

    fn note() -> NoteId {
        NoteId::new(NOTE).unwrap()
    }

    /// One grace event in bar 1 before an ordinary quarter.
    fn with_grace(
        instrument: InstrumentAssignment,
        grace_notes: Vec<Note>,
        filler: Note,
    ) -> Project {
        let ordinary = Event::new(
            EventId::new(0x5_0100).unwrap(),
            at(1, 0, 1),
            quarter(),
            filler,
        )
        .unwrap();
        let grace = GraceEvent::chord(
            GraceEventId::new(GRACE).unwrap(),
            at(1, 0, 1),
            3,
            GraceKind::Appoggiatura,
            WrittenValue::new(NoteValue::Eighth, 0).unwrap(),
            grace_notes,
        )
        .unwrap();
        project(
            instrument,
            Timeline::new([Measure::new(bar(1), OrdinaryLength::new(r(4, 1)).unwrap())]).unwrap(),
            vec![
                Voice::new(VoiceNumber::new(1).unwrap(), [ordinary])
                    .unwrap()
                    .with_grace_events([grace])
                    .unwrap(),
            ],
            vec![],
        )
    }

    fn piano() -> Project {
        with_grace(
            InstrumentAssignment::piano(),
            vec![Note::pitched(note(), pitch(Step::C, 4))],
            Note::pitched(NoteId::new(0x5_0200).unwrap(), pitch(Step::G, 4)),
        )
    }

    fn guitar() -> Project {
        with_grace(
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            vec![Note::fretted(note(), pitch(Step::E, 4), fingering(1, 0))],
            Note::fretted(
                NoteId::new(0x5_0200).unwrap(),
                pitch(Step::G, 3),
                fingering(3, 0),
            ),
        )
    }

    fn kit() -> PercussionKit {
        PercussionKit::new([
            PercussionSound::new(PercussionSoundId::new(20).unwrap(), "kick", Some(36)).unwrap(),
            PercussionSound::new(PercussionSoundId::new(21).unwrap(), "snare", Some(38)).unwrap(),
        ])
        .unwrap()
    }

    fn drums() -> Project {
        with_grace(
            InstrumentAssignment::percussion(kit()),
            vec![Note::percussion(
                note(),
                PercussionSoundId::new(20).unwrap(),
            )],
            Note::percussion(
                NoteId::new(0x5_0200).unwrap(),
                PercussionSoundId::new(21).unwrap(),
            ),
        )
    }

    fn grace_of(project: &Project) -> GraceEvent {
        first_voice(project).grace_events()[0].clone()
    }

    /// The grace event keeps its identity, place, sequence, kind and value.
    fn kept_its_frame(before: &GraceEvent, after: &GraceEvent) {
        assert_eq!(after.id(), before.id());
        assert_eq!(after.position(), before.position());
        assert_eq!(after.sequence(), before.sequence());
        assert_eq!(after.kind(), before.kind());
        assert_eq!(after.written_value(), before.written_value());
        assert_eq!(after.notes()[0].id(), before.notes()[0].id());
    }

    #[test]
    fn a_grace_note_changes_its_pitch_accidental_fret_and_sound() {
        let cases: [(Project, Command, Option<u8>); 4] = [
            (
                piano(),
                Command::ChangeWrittenPitch {
                    note: note(),
                    written: pitch(Step::D, 4),
                    string: None,
                },
                Some(62),
            ),
            (
                piano(),
                Command::ChangeAccidental {
                    note: note(),
                    alteration: Alteration::Sharp,
                    string: None,
                },
                Some(61),
            ),
            (
                guitar(),
                Command::ChangeFret {
                    note: note(),
                    fingering: fingering(1, 2),
                    key: KeySignature::new(1).unwrap(),
                },
                Some(66),
            ),
            (
                drums(),
                Command::ChangePercussionSound {
                    note: note(),
                    sound: PercussionSoundId::new(21).unwrap(),
                },
                Some(38),
            ),
        ];
        for (start, command, midi) in cases {
            let before = grace_of(&start);
            let mut service = open(start.clone());
            let receipt = accept(&mut service, 1, edit(vec![command.clone()]));
            let Outcome::Edited { region, .. } = &receipt.outcome else {
                panic!("the edit must commit");
            };
            assert_eq!(
                region
                    .iter()
                    .map(|span| (span.voice, span.measure))
                    .collect::<Vec<_>>(),
                [(slot(1), bar(1))]
            );
            kept_its_frame(&before, &grace_of(service.snapshot()));
            assert_eq!(
                service
                    .snapshot()
                    .describe_grace_note(note())
                    .unwrap()
                    .midi(),
                midi
            );
            // The ordinary note is untouched.
            assert_eq!(
                first_voice(service.snapshot()).events(),
                first_voice(&start).events()
            );
            // History restores both ways.
            accept(&mut service, 2, Action::Undo);
            assert_eq!(service.snapshot(), &start);
            accept(&mut service, 3, Action::Redo);
            assert_eq!(
                service
                    .snapshot()
                    .describe_grace_note(note())
                    .unwrap()
                    .midi(),
                midi
            );

            // As a proposal: its grace diff, staleness and approval.
            let mut proposer = open(start.clone());
            let receipt = accept(&mut proposer, 1, propose(vec![command]));
            let proposal = proposed(&receipt);
            let shown = proposer.proposal(proposal).unwrap();
            assert_eq!(shown.grace_events().len(), 1);
            assert_eq!(shown.grace_events()[0].before.as_ref(), Some(&before));
            assert!(shown.writes().contains(&Dependency::Cell {
                voice: slot(1),
                measure: bar(1),
            }));
            approve(&mut proposer, 2, proposal).unwrap();
            assert_eq!(
                proposer
                    .snapshot()
                    .describe_grace_note(note())
                    .unwrap()
                    .midi(),
                midi
            );
        }
    }

    #[test]
    fn a_grace_edit_goes_stale_when_its_bar_changes() {
        let mut service = open(piano());
        let receipt = accept(
            &mut service,
            1,
            propose(vec![Command::ChangeWrittenPitch {
                note: note(),
                written: pitch(Step::D, 4),
                string: None,
            }]),
        );
        let proposal = proposed(&receipt);
        accept(
            &mut service,
            2,
            edit(vec![Command::ChangeWrittenPitch {
                note: NoteId::new(0x5_0200).unwrap(),
                written: pitch(Step::A, 4),
                string: None,
            }]),
        );
        assert!(matches!(
            approve(&mut service, 3, proposal),
            Err(CommandError::StaleProposal { .. })
        ));
    }

    #[test]
    fn grace_edits_keep_the_family_rules_and_provisional_identities() {
        // A fret change on a piano grace note fails as on an ordinary note.
        let mut service = open(piano());
        let fret = Command::ChangeFret {
            note: note(),
            fingering: fingering(1, 2),
            key: KeySignature::new(0).unwrap(),
        };
        assert_eq!(
            submit(&mut service, 1, edit(vec![fret])).map(|_| ()),
            rejected(0, Rejection::Note(EditError::WrongInstrumentKind))
        );
        unchanged(&service, &piano());
        // A grace note the batch inserted cannot be named by its raw
        // identity in the same batch.
        let insert = Command::InsertGraceNote {
            voice: slot(1),
            position: at(1, 1, 1),
            sequence: 0,
            kind: GraceKind::Acciaccatura,
            value: WrittenValue::new(NoteValue::Eighth, 0).unwrap(),
            input: NoteInput::Pitched {
                written: pitch(Step::E, 4),
            },
        };
        let mut control = open(piano());
        let receipt = accept(&mut control, 1, edit(vec![insert.clone()]));
        let Outcome::Edited { results, .. } = receipt.outcome else {
            panic!("the insertion must commit");
        };
        let CommandResult::GraceNoteInserted { note: inserted, .. } = results[0] else {
            panic!("expected a grace insertion");
        };
        let mut service = open(piano());
        let change = Command::ChangeWrittenPitch {
            note: inserted,
            written: pitch(Step::F, 4),
            string: None,
        };
        assert_eq!(
            submit(&mut service, 1, edit(vec![insert, change])).map(|_| ()),
            rejected(1, Rejection::UnknownNote(inserted))
        );
    }

    #[test]
    fn a_grace_fret_onto_a_shared_string_is_a_conflict_in_its_chord() {
        // A grace chord of E4 on string 1 and G3 on string 3; moving the G
        // to string 1 fret 3 puts both on one string at once.
        let start = with_grace(
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            vec![
                Note::fretted(note(), pitch(Step::E, 4), fingering(1, 0)),
                Note::fretted(
                    NoteId::new(NOTE + 1).unwrap(),
                    pitch(Step::G, 3),
                    fingering(3, 0),
                ),
            ],
            Note::fretted(
                NoteId::new(0x5_0200).unwrap(),
                pitch(Step::D, 3),
                fingering(4, 0),
            ),
        );
        assert!(start.diagnostics().is_empty());
        let fret = Command::ChangeFret {
            note: NoteId::new(NOTE + 1).unwrap(),
            fingering: fingering(1, 3),
            key: KeySignature::new(0).unwrap(),
        };
        let mut service = open(start.clone());
        let refusal = submit(
            &mut service,
            1,
            Action::Edit {
                commands: vec![fret],
                playability: Playability::Require,
            },
        )
        .unwrap_err();
        let CommandError::Unplayable {
            diagnostics,
            grace_notes,
            ..
        } = refusal
        else {
            panic!("expected an unplayable refusal, got {refusal:?}");
        };
        assert_eq!(
            diagnostics,
            [Diagnostic::StringConflict {
                note: NoteId::new(NOTE + 1).unwrap(),
                other: note(),
            }]
        );
        assert_eq!(grace_notes.len(), 2);
        unchanged(&service, &start);
    }
}

/// The two observations about grace chords and retunes.
mod edges {
    use super::*;

    fn guitar(events: Vec<Event>, graces: Vec<GraceEvent>) -> Project {
        project(
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            Timeline::new(four_four_bars(1)).unwrap(),
            vec![
                Voice::new(VoiceNumber::new(1).unwrap(), events)
                    .unwrap()
                    .with_grace_events(graces)
                    .unwrap(),
            ],
            vec![],
        )
    }

    fn tones() -> [Note; 2] {
        [
            Note::fretted(NoteId::new(4).unwrap(), pitch(Step::E, 4), fingering(1, 0)),
            Note::fretted(NoteId::new(5).unwrap(), pitch(Step::F, 4), fingering(1, 1)),
        ]
    }

    fn grace(sequence: u16, notes: Vec<Note>) -> GraceEvent {
        GraceEvent::chord(
            GraceEventId::new(u128::from(sequence) + 11).unwrap(),
            at(1, 0, 1),
            sequence,
            GraceKind::Acciaccatura,
            quarter(),
            notes,
        )
        .unwrap()
    }

    fn conflicts(project: &Project) -> Vec<Diagnostic> {
        project
            .diagnostics()
            .iter()
            .filter(|finding| matches!(finding, Diagnostic::StringConflict { .. }))
            .copied()
            .collect()
    }

    #[test]
    fn grace_chord_conflicts_count_against_the_project_budget() {
        // As for an ordinary chord: 91 tones on one string make 4,095 pairs,
        // 92 make 4,186, past the budget of 4,096.
        let on_one_string = |count: u128| {
            let tones = (0..count).map(|n| {
                Note::fretted(
                    NoteId::new(n + 100).unwrap(),
                    pitch(Step::E, 4),
                    fingering(1, 0),
                )
            });
            let staff = Staff::new(
                staff_id(),
                [Voice::new(VoiceNumber::new(1).unwrap(), [])
                    .unwrap()
                    .with_grace_events([grace(0, tones.collect())])
                    .unwrap()],
            )
            .unwrap();
            let part = Part::new(
                part_id(),
                InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
                [staff],
            )
            .unwrap();
            Project::new(
                ProjectId::new(0x7_0001).unwrap(),
                Timeline::new(four_four_bars(1)).unwrap(),
                Some(Score::new([part]).unwrap()),
            )
        };
        assert_eq!(conflicts(&on_one_string(91).unwrap()).len(), 4_095);
        assert_eq!(
            on_one_string(92).map(|_| ()),
            Err(StructureError::TooManyStringConflicts {
                part: part_id(),
                limit: Project::MAX_STRING_CONFLICTS,
            })
        );
    }

    #[test]
    fn one_grace_chord_conflicts_like_an_ordinary_chord_but_separate_graces_do_not() {
        let conflict = Diagnostic::StringConflict {
            note: NoteId::new(5).unwrap(),
            other: NoteId::new(4).unwrap(),
        };
        let ordinary = guitar(
            vec![Event::chord(EventId::new(10).unwrap(), at(1, 0, 1), quarter(), tones()).unwrap()],
            vec![],
        );
        assert_eq!(conflicts(&ordinary), [conflict]);
        let one_chord = guitar(vec![], vec![grace(1, tones().to_vec())]);
        assert_eq!(conflicts(&one_chord), [conflict]);
        let [first, second] = tones();
        let separate = guitar(vec![], vec![grace(1, vec![first]), grace(2, vec![second])]);
        assert!(conflicts(&separate).is_empty());
    }

    fn insert_e4() -> Command {
        Command::InsertNote {
            voice: slot(1),
            position: at(1, 0, 1),
            value: quarter(),
            input: NoteInput::Fret {
                fingering: fingering(1, 0),
                key: KeySignature::new(0).unwrap(),
            },
        }
    }

    /// String 1 up a semitone: E4 then sounds only on strings 2 to 5.
    fn retune(choices: Vec<RetuneChoice>) -> Command {
        let tuning = Tuning::new([
            pitch(Step::F, 4),
            pitch(Step::B, 3),
            pitch(Step::G, 3),
            pitch(Step::D, 3),
            pitch(Step::A, 2),
            pitch(Step::E, 2),
        ])
        .unwrap();
        Command::RetunePart {
            part: part_id(),
            instrument: FrettedInstrument::guitar(tuning, Fret::new(22), Capo::NONE).unwrap(),
            policy: RetunePolicy::PreservePitches { choices },
        }
    }

    #[test]
    fn a_retune_ambiguous_for_a_new_note_asks_for_a_separate_batch() {
        let start = guitar(vec![], vec![]);
        let mut service = open(start.clone());
        assert_eq!(
            submit(&mut service, 1, edit(vec![insert_e4(), retune(vec![])])).map(|_| ()),
            rejected(
                1,
                Rejection::RetuneNeedsSeparateBatch {
                    created_by: vec![0]
                }
            )
        );
        unchanged(&service, &start);
        // In two batches the note exists and its choice works.
        let receipt = accept(&mut service, 1, edit(vec![insert_e4()]));
        let Outcome::Edited { results, .. } = receipt.outcome else {
            panic!("the insertion must commit");
        };
        let CommandResult::NoteInserted { note, .. } = results[0] else {
            panic!("expected a note insertion");
        };
        let CommandError::Rejected {
            reason: Rejection::RetuneChoices(ambiguities),
            ..
        } = submit(&mut service, 2, edit(vec![retune(vec![])])).unwrap_err()
        else {
            panic!("expected retune choices");
        };
        assert_eq!(ambiguities[0].note, note);
        let choice = RetuneChoice {
            note,
            string: ambiguities[0].choices[0].string(),
        };
        accept(&mut service, 3, edit(vec![retune(vec![choice])]));
    }
}

mod final_review_boundaries {
    use super::*;

    #[test]
    fn changes_to_two_clips_write_their_track_once() {
        let source = Source::new(
            SourceId::new(1).unwrap(),
            SampleRate::new(48_000).unwrap(),
            48_000,
        )
        .unwrap();
        let track = TrackId::new(2).unwrap();
        let base = Project::with_media(
            ProjectId::new(0x70001).unwrap(),
            Timeline::new(four_four_bars(1)).unwrap(),
            None,
            Media::new([source], [Track::new(track, []).unwrap()]).unwrap(),
        )
        .unwrap();
        let commands = [0_u64, 10].map(|start| Command::AddClip {
            track,
            source: source.id(),
            range: SourceRange::new(SourceFrame::new(start), SourceFrame::new(start + 10)).unwrap(),
            anchor: Anchor::Beat(PerformancePosition::ORIGIN),
            link: None,
        });
        let mut service = open(base);
        let receipt = accept(&mut service, 1, propose(commands.to_vec()));
        let shown = service.proposal(proposed(&receipt)).unwrap();
        assert_eq!(shown.placement().len(), 2);
        assert_eq!(shown.writes(), [Dependency::Track(track)]);
        assert!(shown.region().is_empty());
        approve(&mut service, 2, proposed(&receipt)).unwrap();
        assert_eq!(service.snapshot().media().tracks()[0].clips().len(), 2);
    }

    #[test]
    fn a_cross_bar_tie_cannot_skip_silence_at_the_destination_start() {
        let from = NoteId::new(1).unwrap();
        let to = NoteId::new(2).unwrap();
        let event = |id, position, note| {
            Event::new(
                EventId::new(id).unwrap(),
                position,
                quarter(),
                Note::pitched(note, pitch(Step::C, 4)),
            )
            .unwrap()
        };
        let timeline = Timeline::new(four_four_bars(2)).unwrap();
        let base = project(
            InstrumentAssignment::piano(),
            timeline.clone(),
            vec![
                Voice::new(
                    VoiceNumber::new(1).unwrap(),
                    [event(1, at(1, 3, 1), from), event(2, at(2, 1, 4), to)],
                )
                .unwrap(),
            ],
            vec![],
        );
        let error = StructureError::InvalidTieAdjacency { from, to };
        let tied = base
            .score()
            .unwrap()
            .clone()
            .with_ties([Tie::new(from, to)])
            .unwrap();
        assert_eq!(Project::new(base.id(), timeline, Some(tied)), Err(error));
        let mut service = open(base.clone());
        assert_eq!(
            submit(
                &mut service,
                1,
                edit(vec![Command::AddTie {
                    from: NoteRef::Existing(from),
                    to: NoteRef::Existing(to),
                }]),
            )
            .map(|_| ()),
            rejected(0, Rejection::InvalidTie(Box::new(error)))
        );
        unchanged(&service, &base);
    }

    /// Four independent chord tones copied into 128 branches by 128 endings
    /// produce exactly 65,536 ties. The old four ties are overwritten. Keeping
    /// one unrelated tie outside the target range passes the limit by one.
    fn at_tie_capacity(keep_one: bool) -> Project {
        let copies = 128_usize;
        let mut order = Vec::new();
        for first in 0..copies {
            for second in 0..copies {
                order.push(bar(1 + 2 * first as u128));
                order.push(bar(2 + 2 * second as u128));
            }
        }
        order.push(bar(257));
        let timeline = Timeline::new(four_four_bars(257))
            .unwrap()
            .with_form(order)
            .unwrap();
        let note_id = |id| NoteId::new(id).unwrap();
        let chord = |id, position, first: u128| {
            Event::chord(
                EventId::new(id).unwrap(),
                position,
                quarter(),
                (0..4).map(|i| Note::pitched(note_id(first + i), pitch(Step::C, 4))),
            )
            .unwrap()
        };
        let mut events = vec![chord(1, at(1, 3, 1), 1), chord(2, at(2, 0, 1), 5)];
        let mut ties = (1..=4)
            .map(|i| Tie::new(note_id(i), note_id(i + 4)))
            .collect::<Vec<_>>();
        if keep_one {
            for (id, onset) in [(9, 0), (10, 1)] {
                events.push(
                    Event::new(
                        EventId::new(id).unwrap(),
                        at(257, onset, 1),
                        quarter(),
                        Note::pitched(note_id(id), pitch(Step::C, 4)),
                    )
                    .unwrap(),
                );
            }
            ties.push(Tie::new(note_id(9), note_id(10)));
        }
        project(
            InstrumentAssignment::piano(),
            timeline,
            vec![Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap()],
            ties,
        )
    }

    #[test]
    fn copied_ties_fill_the_score_limit_after_overwrites_and_count_survivors() {
        let source = (0..128).flat_map(|_| [bar(1), bar(2)]).collect::<Vec<_>>();
        let mut service = open(at_tie_capacity(false));
        accept(&mut service, 1, edit(vec![copy(source.clone(), 1)]));
        assert_eq!(
            service.snapshot().score().unwrap().ties().len(),
            Score::MAX_TIES
        );
        let over = at_tie_capacity(true);
        let command = copy(source, 1);
        for action in [edit(vec![command.clone()]), propose(vec![command.clone()])] {
            let mut service = open(over.clone());
            assert_eq!(
                submit(&mut service, 1, action).map(|_| ()),
                rejected(
                    0,
                    Rejection::InvalidTie(Box::new(StructureError::TooManyTies))
                )
            );
            unchanged(&service, &over);
        }
    }
}
