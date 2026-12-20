//! Measures building tempo maps and converting positions to frames.
//!
//! Run in release mode from the repository root:
//!
//! ```sh
//! cargo run --release --locked --offline --example tempo_map
//! ```
//!
//! Each row builds one map repeatedly, then converts 1,000 positions spread
//! over the map and four quarters of its pre-roll to frames at 48 kHz. The
//! bits column estimates the size of the largest exact elapsed time among
//! those positions from its decimal digits. The cost of exact arithmetic grows
//! with those bits, up to the bound of 4,096. Timings vary between runs and
//! machines. The tests check the results.

use std::hint::black_box;
use std::time::Instant;

use librecompose_project_core::{
    PerformancePosition, Rational, SampleRate, TempoChange, TempoMap, TempoMark,
};

type Failure = Box<dyn std::error::Error>;

/// One measured map: its changes, the positions to convert and how often to
/// repeat the construction.
struct Case {
    name: &'static str,
    changes: Vec<TempoChange>,
    positions: Vec<PerformancePosition>,
    builds: u32,
}

fn main() -> Result<(), Failure> {
    let rate = SampleRate::new(48_000)?;
    println!(
        "| Map | Changes | Largest exact time (≈ bits) | Build (µs) | Conversions | Mean conversion (µs) | Slowest conversion (µs) |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|");
    for case in cases()? {
        let started = Instant::now();
        for _ in 1..case.builds {
            black_box(TempoMap::new(case.changes.iter().copied())?);
        }
        let map = TempoMap::new(case.changes.iter().copied())?;
        let build = started.elapsed().as_secs_f64() * 1e6 / f64::from(case.builds);

        let mut slowest: f64 = 0.0;
        let started = Instant::now();
        for position in &case.positions {
            let one = Instant::now();
            black_box(map.frame(*position, rate)?);
            slowest = slowest.max(one.elapsed().as_secs_f64() * 1e6);
        }
        let conversions = case.positions.len();
        let mean = started.elapsed().as_secs_f64() * 1e6 / conversions as f64;

        let mut bits = 0;
        for position in &case.positions {
            bits = bits.max(estimated_bits(&map.elapsed(*position)?.to_string()));
        }
        println!(
            "| {} | {} | {bits} | {build:.1} | {conversions} | {mean:.2} | {slowest:.1} |",
            case.name,
            case.changes.len(),
        );
    }
    near_bound_sum()
}

/// Times adding two exact times whose denominators are both near the bound
/// and share few factors, and writing one of them in decimal.
fn near_bound_sum() -> Result<(), Failure> {
    let map = TempoMap::new(
        (0..633)
            .map(|index| change(whole(index)?, Rational::new(12_000 + index, 100)?))
            .collect::<Result<Vec<_>, Failure>>()?,
    )?;
    let first = map.elapsed(PerformancePosition::new(whole(632)?))?;
    let second = map.elapsed(PerformancePosition::new(Rational::new(1_261, 2)?))?;
    let repeats = 100;
    let started = Instant::now();
    for _ in 0..repeats {
        black_box(black_box(&first).checked_add(black_box(&second)).is_ok());
    }
    let mean = started.elapsed().as_secs_f64() * 1e6 / f64::from(repeats);
    let outcome = match first.checked_add(&second) {
        Ok(sum) => format!("a sum of about {} bits", estimated_bits(&sum.to_string())),
        Err(error) => error.to_string(),
    };
    let started = Instant::now();
    for _ in 0..repeats {
        black_box(black_box(&first).to_string());
    }
    let written = started.elapsed().as_secs_f64() * 1e6 / f64::from(repeats);
    println!();
    println!(
        "Adding two exact times of about {} and {} bits: {mean:.1} µs, giving {outcome}.",
        estimated_bits(&first.to_string()),
        estimated_bits(&second.to_string()),
    );
    println!("Writing the first of them in decimal: {written:.1} µs.");
    Ok(())
}

/// The measured maps.
fn cases() -> Result<Vec<Case>, Failure> {
    let ritardando = (0..=60)
        .map(|step| change(whole(step)?, whole(120 - step)?))
        .collect::<Result<Vec<_>, _>>()?;
    let dense = (0..i64::try_from(TempoMap::MAX_CHANGES)?)
        .map(|index| change(whole(index)?, whole(60 + index % 181)?))
        .collect::<Result<Vec<_>, _>>()?;
    let wide = vec![
        change(whole(0)?, whole(120)?)?,
        change(whole(345_600)?, whole(176)?)?,
    ];
    let near_bound = (0..633)
        .map(|index| change(whole(index)?, Rational::new(12_000 + index, 100)?))
        .collect::<Result<Vec<_>, _>>()?;
    // The accelerando up to change 620, then its tempi over again, so that
    // most of the 4,096 exact times stay between 3,900 and 4,096 bits.
    let heaviest = (0..i64::try_from(TempoMap::MAX_CHANGES)?)
        .map(|index| change(whole(index)?, Rational::new(12_000 + index % 620, 100)?))
        .collect::<Result<Vec<_>, _>>()?;
    // A change every 1,000/Q quarters, Q a 40-bit prime, cycling through 130
    // tempi near 120 whose numerators are 31-bit primes. Each segment then
    // lasts a fraction whose reduced denominator needs two 64-bit words, the
    // case that divides a bit at a time.
    let grid: u64 = 943_783_788_697;
    let primes = primes_below(1 << 31, 130);
    let two_words = (0..i64::try_from(TempoMap::MAX_CHANGES)?)
        .map(|index| {
            let numerator = primes[usize::try_from(index)? % primes.len()];
            let tempo = Rational::new(i64::try_from(numerator)?, numerator / 120)?;
            change(Rational::new(index * 1_000, grid)?, tempo)
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    Ok(vec![
        Case {
            name: "Constant 120 QPM",
            positions: spread(64)?,
            changes: vec![change(whole(0)?, whole(120)?)?],
            builds: 10_000,
        },
        Case {
            name: "Ritardando 120 to 60 QPM, one quarter per step",
            positions: spread(61)?,
            changes: ritardando,
            builds: 1_000,
        },
        Case {
            name: "4,096 integer tempi from 60 to 240 QPM, one per quarter",
            positions: spread(4_096)?,
            changes: dense,
            builds: 10,
        },
        Case {
            name: "120 QPM for 48 hours, then 176 QPM",
            positions: (0..1_000)
                .map(|step| fine(345_600 * 2_147_483_648 + step * 1_000_003))
                .collect::<Result<Vec<_>, _>>()?,
            changes: wide,
            builds: 10_000,
        },
        Case {
            name: "Accelerando by 0.01 QPM per quarter from 120 QPM, near the bound",
            positions: spread(632)?,
            changes: near_bound,
            builds: 5,
        },
        Case {
            name: "4,096 changes near the bound: that accelerando to 620, then its tempi again",
            positions: spread(4_095)?,
            changes: heaviest,
            builds: 3,
        },
        Case {
            name: "4,096 changes on a grid of 1,000/Q quarters with 31-bit prime tempi",
            // Halfway between changes 0, 8, 16 and so on, up to change 7,992 / 2.
            positions: (0..1_000)
                .map(|step| {
                    Ok(PerformancePosition::new(Rational::new(
                        (8 * step + 1) * 500,
                        grid,
                    )?))
                })
                .collect::<Result<Vec<_>, Failure>>()?,
            changes: two_words,
            builds: 2,
        },
    ])
}

/// Returns the `count` largest primes below `limit`, by trial division.
fn primes_below(limit: u64, count: usize) -> Vec<u64> {
    let is_prime = |candidate: u64| {
        candidate > 1
            && (2..)
                .take_while(|divisor| divisor * divisor <= candidate)
                .all(|divisor| !candidate.is_multiple_of(divisor))
    };
    (2..limit)
        .rev()
        .filter(|&candidate| is_prime(candidate))
        .take(count)
        .collect()
}

/// 1,000 positions in even steps from four quarters before the origin to
/// `end` quarters after it, each 1/3,000 of a quarter past its step so that
/// most positions are fractions.
fn spread(end: i64) -> Result<Vec<PerformancePosition>, Failure> {
    (0..1_000)
        .map(|step| {
            // In units of 1/3,000 quarter: the start, then 1,000 equal steps.
            let units = -4 * 3_000 + step * (end + 4) * 3 + 1;
            Ok(PerformancePosition::new(Rational::new(units, 3_000)?))
        })
        .collect()
}

/// A position in units of 2^-31 quarter notes.
fn fine(units: i64) -> Result<PerformancePosition, Failure> {
    Ok(PerformancePosition::new(Rational::new(units, 1 << 31)?))
}

fn whole(value: i64) -> Result<Rational, Failure> {
    Ok(Rational::new(value, 1)?)
}

fn change(at: Rational, quarters_per_minute: Rational) -> Result<TempoChange, Failure> {
    Ok(TempoChange::new(
        PerformancePosition::new(at),
        TempoMark::quarter(quarters_per_minute)?,
    ))
}

/// Estimates the bits of the wider part of a fraction written as `n/d`.
fn estimated_bits(fraction: &str) -> u32 {
    let digits = fraction
        .trim_start_matches('-')
        .split('/')
        .map(str::len)
        .max()
        .unwrap_or(0);
    // Each decimal digit carries log2(10) ≈ 3.32 bits.
    (digits as f64 * std::f64::consts::LOG2_10).ceil() as u32
}
