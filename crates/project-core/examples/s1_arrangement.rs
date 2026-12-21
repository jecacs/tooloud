//! Measures representative S1 multi-instrument arrangement operations in release mode.
//!
//! Run in release: `cargo run --release --locked --offline --example s1_arrangement`.
//!
//! Each benchmark builds a 5-part multi-instrument score over 8, 64 or 256
//! 4/4 bars (with a 1-quarter pickup, 2-staff piano, guitar, 4-string bass,
//! B-flat clarinet and named drum kit, plus cross-bar ties and triplets) and
//! times whole-candidate validation, one-pass bulk projection, fretted retune
//! (`RetunePart`), measure range copy (`CopyMeasures`), tie resolution, and
//! playback expansion (`playback_entries` and `playback` at 48 kHz).

use std::error::Error;
use std::time::Instant;

use librecompose_project_core::{
    Action, Alteration, Capo, Clef, ClefChange, Command, CommandService, CopyScope, Dynamic,
    DynamicMark, Event, EventId, Fingering, Fret, FrettedInstrument, InstrumentAssignment,
    KeyChange, KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition, Note, NoteId,
    NoteValue, OperationId, OrdinaryLength, Part, PartId, PercussionKit, PercussionSound,
    PercussionSoundId, Playability, Project, ProjectId, Rational, Request, RetunePolicy,
    SampleRate, Score, SessionId, SpelledPitch, Staff, StaffId, Step, StringNumber, TempoChange,
    TempoMap, TempoMark, Tie, TimeSignature, Timeline, Tuning, TupletRatio, Voice, VoiceNumber,
    WrittenValue,
};

const RUNS: u32 = 16;

fn main() -> Result<(), Box<dyn Error>> {
    println!(
        "Entity sizes: Note={} B, Event={} B, Measure={} B, Command={} B, CommandError={} B.",
        size_of::<Note>(),
        size_of::<Event>(),
        size_of::<Measure>(),
        size_of::<Command>(),
        size_of::<librecompose_project_core::CommandError>(),
    );
    println!();
    println!(
        "| Bars | Notes | Ties | Validate (ms) | Describe all (ms) | Retune guitar (ms) | Copy 4 bars (ms) | Tie resolve (µs) | Preflight (µs) | Playback 48kHz (ms) |"
    );
    println!("|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    for bars in [8_u64, 64, 256] {
        measure(bars)?;
    }
    Ok(())
}

fn measure(bars: u64) -> Result<(), Box<dyn Error>> {
    let project = build_arrangement(bars)?;
    let total_notes = project.describe_notes().count();
    let total_ties = project.score().map_or(0, |s| s.ties().len());
    let rate = SampleRate::new(48_000)?;

    let started = Instant::now();
    for _ in 0..RUNS {
        let _ = Project::new(
            project.id(),
            project.timeline().clone(),
            project.score().cloned(),
        )?;
    }
    let validate_ms = started.elapsed().as_secs_f64() * 1e3 / f64::from(RUNS);

    let started = Instant::now();
    for _ in 0..RUNS {
        let count = project.describe_notes().count();
        assert_eq!(count, total_notes);
    }
    let describe_ms = started.elapsed().as_secs_f64() * 1e3 / f64::from(RUNS);

    let drop_d = FrettedInstrument::guitar(
        Tuning::new([
            SpelledPitch::new(Step::E, Alteration::Natural, 4)?,
            SpelledPitch::new(Step::B, Alteration::Natural, 3)?,
            SpelledPitch::new(Step::G, Alteration::Natural, 3)?,
            SpelledPitch::new(Step::D, Alteration::Natural, 3)?,
            SpelledPitch::new(Step::A, Alteration::Natural, 2)?,
            SpelledPitch::new(Step::D, Alteration::Natural, 2)?,
        ])?,
        Fret::new(22),
        Capo::NONE,
    )?;
    let guitar_part = PartId::new(0x2002)?;
    let mut retune_total = 0.0;
    for run in 0..RUNS {
        let mut service = CommandService::open(project.clone(), SessionId::new(1)?);
        let started = Instant::now();
        service.submit(Request {
            project: project.id(),
            session: service.session(),
            expected: service.revision(),
            operation: OperationId::new(u128::from(run) + 1)?,
            action: Action::Edit {
                commands: vec![Command::RetunePart {
                    part: guitar_part,
                    instrument: drop_d.clone(),
                    policy: RetunePolicy::PreserveFrets {
                        fallback_key: KeySignature::new(1)?,
                    },
                }],
                playability: Playability::Report,
            },
        })?;
        retune_total += started.elapsed().as_secs_f64() * 1e3;
    }
    let retune_ms = retune_total / f64::from(RUNS);

    let src: Vec<MeasureId> = (1..=4_u64)
        .map(|b| MeasureId::new(0x1000 + u128::from(b)))
        .collect::<Result<_, _>>()?;
    let target = MeasureId::new(0x1005)?;
    let mut copy_total = 0.0;
    for run in 0..RUNS {
        let mut service = CommandService::open(project.clone(), SessionId::new(2)?);
        let started = Instant::now();
        service.submit(Request {
            project: project.id(),
            session: service.session(),
            expected: service.revision(),
            operation: OperationId::new(u128::from(run) + 1)?,
            action: Action::Edit {
                commands: vec![Command::CopyMeasures {
                    source: src.clone(),
                    target_start: target,
                    scope: CopyScope::AllParts,
                }],
                playability: Playability::Report,
            },
        })?;
        copy_total += started.elapsed().as_secs_f64() * 1e3;
    }
    let copy_ms = copy_total / f64::from(RUNS);

    let started = Instant::now();
    for _ in 0..RUNS {
        let _ = project.tie_continuations()?;
    }
    let ties_us = started.elapsed().as_secs_f64() * 1e6 / f64::from(RUNS);

    let started = Instant::now();
    for _ in 0..RUNS {
        let _ = project.playback_entries();
    }
    let preflight_us = started.elapsed().as_secs_f64() * 1e6 / f64::from(RUNS);

    let started = Instant::now();
    for _ in 0..RUNS {
        let list = project.playback(rate)?;
        assert!(list.unplaced().is_empty());
    }
    let playback_ms = started.elapsed().as_secs_f64() * 1e3 / f64::from(RUNS);

    println!(
        "| {bars} | {total_notes} | {total_ties} | {validate_ms:.3} | {describe_ms:.3} | {retune_ms:.3} | {copy_ms:.3} | {ties_us:.1} | {preflight_us:.1} | {playback_ms:.3} |"
    );
    Ok(())
}

/// Builds a 5-part S1 arrangement with 1 pickup + `bars` four-quarter bars:
/// 2-staff piano, guitar (with triplets), 4-string bass, B-flat clarinet (with
/// cross-bar ties), and named 3-piece drum kit.
fn build_arrangement(bars: u64) -> Result<Project, Box<dyn Error>> {
    let four_four = TimeSignature::new(4, 4)?;
    let pickup_id = MeasureId::new(0x1000)?;
    let mut measures = Vec::with_capacity(usize::try_from(bars + 1)?);
    measures.push(Measure::pickup(
        pickup_id,
        OrdinaryLength::new(Rational::new(1, 1)?)?,
        four_four,
    )?);
    for b in 1..=bars {
        measures.push(Measure::with_time_signature(
            MeasureId::new(0x1000 + u128::from(b))?,
            four_four,
        ));
    }
    let map = TempoMap::new([
        TempoChange::new(
            librecompose_project_core::PerformancePosition::ORIGIN,
            TempoMark::quarter(Rational::new(120, 1)?)?,
        ),
        TempoChange::new(
            librecompose_project_core::PerformancePosition::new(Rational::new(17, 1)?),
            TempoMark::quarter(Rational::new(96, 1)?)?,
        ),
    ])?;
    let timeline = Timeline::new(measures)?.with_tempo(map);

    let quarter = WrittenValue::new(NoteValue::Quarter, 0)?;
    let half = WrittenValue::new(NoteValue::Half, 0)?;
    let whole = WrittenValue::new(NoteValue::Whole, 0)?;
    let triplet = WrittenValue::with_tuplet(NoteValue::Eighth, 0, TupletRatio::TRIPLET)?;

    let mut next_event: u128 = 0x4000_0000;
    let mut next_note: u128 = 0x5000_0000;
    let mut eid = || {
        next_event += 1;
        EventId::new(next_event).unwrap()
    };
    let mut nid = || {
        next_note += 1;
        NoteId::new(next_note).unwrap()
    };

    let mut piano_rh = Vec::new();
    let mut piano_lh = Vec::new();
    let mut guitar_ev = Vec::new();
    let mut bass_ev = Vec::new();
    let mut cl_ev = Vec::new();
    let mut drum_ev = Vec::new();
    let mut ties = Vec::new();

    let kick = PercussionSoundId::new(0x8001)?;
    let snare = PercussionSoundId::new(0x8002)?;
    let hat = PercussionSoundId::new(0x8003)?;
    let kit = PercussionKit::new([
        PercussionSound::new(kick, "Kick", Some(36))?,
        PercussionSound::new(snare, "Snare", Some(38))?,
        PercussionSound::new(hat, "Closed Hi-Hat", Some(42))?,
    ])?;

    let d4 = SpelledPitch::new(Step::D, Alteration::Natural, 4)?;
    let g4 = SpelledPitch::new(Step::G, Alteration::Natural, 4)?;
    let b4 = SpelledPitch::new(Step::B, Alteration::Natural, 4)?;
    let g2 = SpelledPitch::new(Step::G, Alteration::Natural, 2)?;
    let e4 = SpelledPitch::new(Step::E, Alteration::Natural, 4)?;
    let fs4 = SpelledPitch::new(Step::F, Alteration::Sharp, 4)?;
    let a4 = SpelledPitch::new(Step::A, Alteration::Natural, 4)?;
    let e1 = SpelledPitch::new(Step::E, Alteration::Natural, 1)?;
    let e2 = SpelledPitch::new(Step::E, Alteration::Natural, 2)?;

    // Pickup note in clarinet tied into bar 1.
    let pick_note = nid();
    cl_ev.push(Event::new(
        eid(),
        MeasurePosition::new(pickup_id, LocalOffset::ZERO),
        quarter,
        Note::pitched(pick_note, d4),
    )?);
    let mut prev_cl_tail: Option<NoteId> = Some(pick_note);

    for b in 1..=bars {
        let mid = MeasureId::new(0x1000 + u128::from(b))?;
        let off = |n, d| LocalOffset::new(Rational::new(n, d).unwrap()).unwrap();

        // Piano RH chord + LH bass note.
        piano_rh.push(Event::chord(
            eid(),
            MeasurePosition::new(mid, LocalOffset::ZERO),
            half,
            [Note::pitched(nid(), g4), Note::pitched(nid(), b4)],
        )?);
        piano_lh.push(Event::new(
            eid(),
            MeasurePosition::new(mid, LocalOffset::ZERO),
            whole,
            Note::pitched(nid(), g2),
        )?);

        // Guitar: beat 1 g1 + beat 2 triplet + beat 4 low E2 (retuned in Drop D!).
        guitar_ev.push(Event::new(
            eid(),
            MeasurePosition::new(mid, LocalOffset::ZERO),
            quarter,
            Note::fretted(
                nid(),
                e4,
                Fingering::new(StringNumber::new(1)?, Fret::new(0)),
            ),
        )?);
        for (i, (p, f)) in [(fs4, 2), (g4, 3), (a4, 5)].into_iter().enumerate() {
            guitar_ev.push(Event::new(
                eid(),
                MeasurePosition::new(mid, off(3 + i as i64, 3)),
                triplet,
                Note::fretted(
                    nid(),
                    p,
                    Fingering::new(StringNumber::new(1)?, Fret::new(f)),
                ),
            )?);
        }
        guitar_ev.push(Event::new(
            eid(),
            MeasurePosition::new(mid, off(3, 1)),
            quarter,
            Note::fretted(
                nid(),
                e2,
                Fingering::new(StringNumber::new(6)?, Fret::new(0)),
            ),
        )?);

        // Bass: whole note open E1.
        bass_ev.push(Event::new(
            eid(),
            MeasurePosition::new(mid, LocalOffset::ZERO),
            whole,
            Note::fretted(
                nid(),
                e1,
                Fingering::new(StringNumber::new(4)?, Fret::new(0)),
            ),
        )?);

        // Clarinet: beat 1 tied from previous bar's beat 4, then beat 4 tying into next bar.
        let head = nid();
        cl_ev.push(Event::new(
            eid(),
            MeasurePosition::new(mid, LocalOffset::ZERO),
            quarter,
            Note::pitched(head, d4),
        )?);
        if let Some(prev) = prev_cl_tail.take() {
            ties.push(Tie::new(prev, head));
        }
        let tail = nid();
        cl_ev.push(Event::new(
            eid(),
            MeasurePosition::new(mid, off(3, 1)),
            quarter,
            Note::pitched(tail, d4),
        )?);
        prev_cl_tail = Some(tail);

        // Drums: kick + hat, snare + hat, kick + hat, snare + hat.
        for beat in 0..4_i64 {
            let main = if beat % 2 == 0 { kick } else { snare };
            drum_ev.push(Event::chord(
                eid(),
                MeasurePosition::new(mid, off(beat, 1)),
                quarter,
                [Note::percussion(nid(), main), Note::percussion(nid(), hat)],
            )?);
        }
    }

    let v1 = VoiceNumber::new(1)?;
    let piano = Part::new(
        PartId::new(0x2001)?,
        InstrumentAssignment::piano(),
        [
            Staff::new(StaffId::new(0x3001)?, [Voice::new(v1, piano_rh)?])?
                .with_clefs([ClefChange::new(
                    MeasurePosition::new(pickup_id, LocalOffset::ZERO),
                    Clef::Treble,
                )])?
                .with_key_changes([KeyChange::new(pickup_id, KeySignature::new(1)?)])?
                .with_dynamics([DynamicMark::staff(
                    MeasurePosition::new(pickup_id, LocalOffset::ZERO),
                    Dynamic::Mf,
                )])?,
            Staff::new(StaffId::new(0x3002)?, [Voice::new(v1, piano_lh)?])?.with_clefs([
                ClefChange::new(
                    MeasurePosition::new(pickup_id, LocalOffset::ZERO),
                    Clef::Bass,
                ),
            ])?,
        ],
    )?;
    let guitar = Part::new(
        PartId::new(0x2002)?,
        InstrumentAssignment::standard_guitar(Capo::NONE)?,
        [Staff::new(
            StaffId::new(0x3003)?,
            [Voice::new(v1, guitar_ev)?],
        )?],
    )?;
    let bass = Part::new(
        PartId::new(0x2003)?,
        InstrumentAssignment::standard_bass(Capo::NONE)?,
        [Staff::new(
            StaffId::new(0x3004)?,
            [Voice::new(v1, bass_ev)?],
        )?],
    )?;
    let clarinet = Part::new(
        PartId::new(0x2004)?,
        InstrumentAssignment::b_flat_clarinet(),
        [Staff::new(StaffId::new(0x3005)?, [Voice::new(v1, cl_ev)?])?
            .with_key_changes([KeyChange::new(pickup_id, KeySignature::new(3)?)])?],
    )?;
    let drums = Part::new(
        PartId::new(0x2005)?,
        InstrumentAssignment::percussion_kit(kit),
        [
            Staff::new(StaffId::new(0x3006)?, [Voice::new(v1, drum_ev)?])?.with_clefs([
                ClefChange::new(
                    MeasurePosition::new(pickup_id, LocalOffset::ZERO),
                    Clef::Percussion,
                ),
            ])?,
        ],
    )?;

    let score = Score::new([piano, guitar, bass, clarinet, drums])?.with_ties(ties)?;
    Ok(Project::new(
        ProjectId::new(0x7001)?,
        timeline,
        Some(score),
    )?)
}
