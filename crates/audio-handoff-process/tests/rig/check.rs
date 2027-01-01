//! Compares what everybody wrote down. Every assertion holds in every order of
//! events.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::ops::Range;
use std::time::{Duration, Instant};

use librecompose_audio_handoff::{
    Capture, Counters, End, Generation, Mode, Output, PeriodReport, Silence, Stop,
};

use super::consumer::TakeBook;
use super::supervisor::{Armed, Books, Cause, Death, ProcessEnd, WorkerBook};

fn refused_at_boundary(periods: &[PeriodReport], refused_after: &[usize], end: u64) -> bool {
    let count = periods.partition_point(|period| period.first < end);
    periods[..count]
        .last()
        .is_some_and(|period| period.first + period.frames as u64 == end)
        && refused_after.binary_search(&count).is_ok()
}

#[cfg(test)]
#[test]
fn an_interruption_requires_a_refusal_at_the_actual_terminal_boundary() {
    let period = |sequence, first| PeriodReport {
        sequence,
        first,
        frames: 256,
        lost: 0,
        capture: Capture::Admitted,
        output: Output::Silent(Silence::NoWorker),
    };
    let periods = [period(0, 0), period(1, 256)];
    assert!(refused_at_boundary(&periods, &[1], 256));
    assert!(!refused_at_boundary(&periods, &[], 256));
    assert!(!refused_at_boundary(&periods, &[1], 512));
    assert!(!refused_at_boundary(&periods, &[1], 128));
}

/// How often everything occurred. A run could pass with every period missed, so
/// a reader has to see this.
#[derive(Clone, Debug)]
pub struct Tally {
    pub counters: Counters,
    pub takes: usize,
    pub gaps: usize,
    /// The takes that control stopped, those whose lease ran out and those
    /// that ended with the device.
    pub ends: [usize; 3],
    pub interrupted: usize,
    pub workers: usize,
    /// The attached ones that were killed, that hung and that ended.
    pub deaths: [usize; 3],
    /// How often a worker saw that periods or frames had passed it by.
    pub jumps: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Recovery {
    pub death: Death,
    pub end: ProcessEnd,
    /// The newer generation and when its first played callback returned.
    pub first_played: Option<(Generation, Instant)>,
}

impl Recovery {
    pub fn elapsed_since_observed_end(self) -> Option<Duration> {
        let (_, returned_at) = self.first_played?;
        returned_at.checked_duration_since(self.end.observed_at)
    }
}

/// Used after the device reports have been checked for ordering.
pub fn first_replacement(
    played: &[(Generation, Instant)],
    death: Death,
) -> Option<(Generation, Instant)> {
    let first = played
        .partition_point(|(generation, at)| *generation <= death.generation || *at < death.at);
    played.get(first).copied()
}

const SILENCES: [Silence; 7] = [
    Silence::Priming,
    Silence::NoWorker,
    Silence::TooLong,
    Silence::NoSlot,
    Silence::Missed,
    Silence::NotFinite,
    Silence::OtherLength,
];

impl Books {
    /// Checks everything, and says how often each outcome occurred.
    pub fn check(&self) -> Tally {
        let tally = self.check_the_device_side();
        self.check_what_became_of_the_blocks();
        assert_eq!(self.refused, 0, "every worker finds its region");
        tally
    }

    /// Matches each attached fault to the first later generation that plays.
    /// Call after checking the device reports.
    pub fn process_recoveries(&self) -> Vec<Recovery> {
        let ends: HashMap<_, _> = self
            .workers
            .iter()
            .filter_map(|worker| worker.process_end.map(|end| (worker.generation, end)))
            .collect();
        let played: Vec<_> = self
            .device
            .periods
            .iter()
            .zip(self.device.started.iter().zip(&self.device.spent))
            .filter_map(|(period, (started, spent))| match period.output {
                Output::Played { generation, .. } => {
                    let returned_at = self.device.start + Duration::from_nanos(started + spent);
                    Some((generation, returned_at))
                }
                Output::Silent(_) => None,
            })
            .collect();
        self.deaths
            .iter()
            .map(|&death| Recovery {
                death,
                end: *ends.get(&death.generation).expect("the process was reaped"),
                first_played: first_replacement(&played, death),
            })
            .collect()
    }

    /// Checks what holds even if a worker writes anything anywhere.
    pub fn check_the_device_side(&self) -> Tally {
        let periods = &self.device.periods;
        let mut newest = None;
        let mut next = None;
        for (sequence, period) in periods.iter().enumerate() {
            assert_eq!(period.sequence, sequence as u64);
            let lost = period.first - next.unwrap_or(period.first);
            assert_eq!(period.lost, lost, "{period:?}");
            next = Some(period.first + period.frames as u64);
            if let Output::Played { generation, .. } = period.output {
                assert!(newest <= Some(generation), "an older generation plays");
                newest = Some(generation);
            }
        }
        self.check_takes();
        assert!(self.device.wrong.is_none(), "{:?}", self.device.wrong);
        self.check_the_counts();
        let workers = self.workers.iter();
        let jumps = workers.map(|worker| check_a_worker(worker, periods)).sum();
        assert_eq!(self.device.allocations, 0, "on the thread of the device");

        let ended = |end| {
            let of = |take: &&TakeBook| take.ended.is_some_and(|(_, reason)| reason == end);
            self.takes.iter().filter(of).count()
        };
        let died = |cause| {
            let deaths = self.deaths.iter();
            deaths.filter(|death| death.cause == cause).count()
        };
        Tally {
            counters: self.counters,
            takes: self.takes.len(),
            gaps: self.takes.iter().map(|take| take.gaps.len()).sum(),
            ends: [End::Stopped, End::LeaseRanOut, End::DeviceStopped].map(ended),
            interrupted: self
                .takes
                .iter()
                .filter(|take| take.interrupted_at.is_some())
                .count(),
            workers: self.workers.len(),
            deaths: [Cause::Killed, Cause::Hung, Cause::Ended].map(died),
            jumps,
        }
    }

    /// Each take has exactly the frames that the device presented to it. The
    /// consumer has checked every sample.
    fn check_takes(&self) {
        let mut periods = self.device.periods.iter().peekable();
        let mut armed = self.armed.iter();
        for take in &self.takes {
            let known = loop {
                let armed = armed.next().expect("control armed it, in this order");
                if armed.take == take.take {
                    break armed;
                }
                // Nobody heard of this one.
                assert_eq!(armed.stopped, Some(Stop::Cancelled), "{armed:?}");
            };
            assert_eq!(take.inputs, known.inputs);
            assert_eq!(take.epoch, self.setup.epoch);
            assert_eq!(take.rate, self.setup.rate);

            let (end, reason) = match (take.ended, take.interrupted_at) {
                (Some((at, reason)), None) => (at, Some(reason)),
                (None, Some(at)) => (at, None),
                _ => panic!("the take has one terminal outcome: {take:?}"),
            };
            while let Some(period) = periods.next_if(|period| period.first < take.first) {
                assert_eq!(period.capture, Capture::NoTake, "{period:?}");
            }
            let mut next = take.first;
            let mut delivered = 0;
            let mut gaps: Vec<Range<u64>> = Vec::new();
            let mut lose = |frames: Range<u64>| match gaps.last_mut() {
                _ if frames.is_empty() => {}
                Some(gap) if gap.end == frames.start => gap.end = frames.end,
                _ => gaps.push(frames),
            };
            while let Some(period) = periods.next_if(|period| period.first < end) {
                let after = period.first + period.frames as u64;
                lose(next..period.first);
                match period.capture {
                    Capture::Admitted => delivered += period.frames as u64,
                    Capture::Full => lose(period.first..after),
                    Capture::NoTake => panic!("{period:?} is missing in {take:?}"),
                }
                next = after;
            }
            assert_eq!((next, delivered), (end, take.delivered), "{take:?}");
            assert_eq!(gaps, take.gaps);
            assert_ne!(known.stopped, Some(Stop::Cancelled), "{known:?}");
            assert!(end <= take.first.max(known.renewed_at) + self.setup.lease);
            if let Some(reason) = reason {
                self.check_an_end(known, take.first, end, reason, periods.peek().copied());
            } else {
                assert!(
                    refused_at_boundary(&self.device.periods, &self.device.refused_after, end),
                    "no refused callback at the interrupted boundary: {take:?}"
                );
            }
        }
        for period in periods {
            assert_eq!(period.capture, Capture::NoTake, "{period:?}");
        }
        // The last one may have waited for a period when the device stopped.
        let unheard: Vec<_> = armed.map(|armed| armed.stopped).collect();
        let [cancelled @ .., _] = &unheard[..] else {
            return;
        };
        assert!(cancelled.iter().all(|stop| *stop == Some(Stop::Cancelled)));
    }

    /// A take ends for the reason that is given, and never after its lease.
    /// `next` is the first period that does not belong to it.
    fn check_an_end(
        &self,
        armed: &Armed,
        first: u64,
        end: u64,
        reason: End,
        next: Option<&PeriodReport>,
    ) {
        let lease = self.setup.lease;
        let is_right = match reason {
            End::Stopped => armed.stopped == Some(Stop::Ending),
            End::LeaseRanOut => {
                // A period ending at the lease bound can expire it itself.
                // The exact origin may have advanced during a recorded renewal.
                end >= first + lease
                    || next.is_some_and(|next| next.first + next.frames as u64 > first + lease)
            }
            End::DeviceStopped => next.is_none(),
        };
        assert!(is_right, "{armed:?} ended at {end}: {reason:?}");
    }

    /// The counters say the same as the reports, and they add up.
    fn check_the_counts(&self) {
        let periods = &self.device.periods;
        let counters = &self.counters;
        let frames = |of: &dyn Fn(&PeriodReport) -> bool| -> u64 {
            let periods = periods.iter().filter(|period| of(period));
            periods.map(|period| period.frames as u64).sum()
        };
        let is_silent = |period: &PeriodReport| matches!(period.output, Output::Silent(_));
        let count = |output: Silence| {
            let of = |period: &&PeriodReport| period.output == Output::Silent(output);
            periods.iter().filter(of).count() as u64
        };
        assert_eq!(counters.periods, periods.len() as u64);
        assert_eq!(counters.empty, self.device.empty);
        assert_eq!(counters.refused, self.device.refused);
        let lost: u64 = periods.iter().map(|period| period.lost).sum();
        assert_eq!(counters.lost_frames, lost);
        assert_eq!(counters.fallback_frames, frames(&is_silent));
        let admitted = frames(&|period| period.capture == Capture::Admitted);
        assert_eq!(counters.admitted_frames, admitted);
        let dropped = frames(&|period| period.capture == Capture::Full);
        assert_eq!(counters.dropped_frames, dropped);

        let silent = [
            counters.priming,
            counters.no_worker,
            counters.too_long,
            counters.no_slot,
            counters.missed,
            counters.not_finite,
            counters.other_length,
        ];
        assert_eq!(silent, SILENCES.map(count));
        assert_eq!(
            counters.played + silent.iter().sum::<u64>(),
            counters.periods
        );
    }

    /// Every block that a worker completed is accounted for, and so is every
    /// offer.
    fn check_what_became_of_the_blocks(&self) {
        let counters = &self.counters;
        let slots = self.setup.slots as u64;
        let looked_at = counters.played
            + counters.not_finite
            + counters.other_length
            + counters.late
            + counters.stale;
        // Each offer ended in one way, or is still out.
        let ended = looked_at + counters.withdrawn + counters.reclaimed;
        let out = counters.offered.checked_sub(ended);
        assert!(out.is_some_and(|out| out <= slots), "{counters:?}");
        // One period says what became of each offer. One period later, nobody
        // is left to say it of the last one.
        let told = counters.played + counters.missed + counters.not_finite + counters.other_length;
        let is_later = self.setup.mode == Mode::OnePeriodLater;
        let untold = counters.offered.checked_sub(told);
        assert!(untold.is_some_and(|untold| untold <= u64::from(is_later)));
        // A worker holds at most one slot when it dies.
        assert!(counters.reclaimed <= self.workers.len() as u64);

        // Each block was looked at, or the slot was taken back before, or the
        // device stopped before.
        let notes = self.workers.iter().map(|worker| worker.notes.len() as u64);
        let completed: u64 = notes.sum();
        let unwritten = self.workers.iter().filter(|worker| worker.may_lack_a_note);
        assert!(completed + unwritten.count() as u64 >= looked_at);
        assert!(completed <= looked_at + counters.reclaimed + slots);

        let mut completed = HashSet::new();
        for worker in &self.workers {
            for note in &worker.notes {
                assert!(note.completed);
                assert_eq!(note.allocations, 0, "on the thread of a worker");
                completed.insert((worker.generation, note.given.sequence));
            }
        }
        let mut lack_a_note = HashSet::new();
        for period in &self.device.periods {
            if let Output::Played {
                generation,
                sequence,
            } = period.output
                && !completed.contains(&(generation, sequence))
            {
                let mut workers = self.workers.iter();
                let worker = workers.find(|worker| worker.generation == generation);
                let worker = worker.expect("every worker left its book");
                let last = worker.notes.last().map(|note| note.given.sequence);
                assert!(
                    worker.may_lack_a_note
                        && last < Some(sequence)
                        && lack_a_note.insert(generation),
                    "nobody has completed what {period:?} played"
                );
            }
        }
        if let Mode::OnePeriodLater = self.setup.mode {
            assert_eq!(counters.priming, 1);
        }
    }
}

/// A worker was given each period at most once, in order, and it saw exactly
/// the frames that it was not given. Returns how often that happened.
fn check_a_worker(worker: &WorkerBook, periods: &[PeriodReport]) -> usize {
    let mut jumps = 0;
    let mut next = None;
    for note in &worker.notes {
        let given = note.given;
        let period = &periods[given.sequence as usize];
        assert_eq!((given.first, given.frames), (period.first, period.frames));
        let next_expected = next.unwrap_or(given.first);
        assert!(
            given.first >= next_expected,
            "{given:?} comes twice or too late"
        );
        assert_eq!(given.passed_by, given.first - next_expected, "{given:?}");
        jumps += usize::from(given.passed_by > 0);
        next = Some(given.first + given.frames as u64);
    }
    jumps
}

impl fmt::Display for Tally {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let counters = &self.counters;
        writeln!(
            formatter,
            "{} periods, {} played",
            counters.periods, counters.played
        )?;
        writeln!(
            formatter,
            "  silent: {} priming, {} no worker, {} too long, {} no slot, {} missed, \
             {} not finite, {} other length",
            counters.priming,
            counters.no_worker,
            counters.too_long,
            counters.no_slot,
            counters.missed,
            counters.not_finite,
            counters.other_length
        )?;
        writeln!(
            formatter,
            "  {} late results, {} stale results, {} offers withdrawn, {} slots reclaimed",
            counters.late, counters.stale, counters.withdrawn, counters.reclaimed
        )?;
        writeln!(
            formatter,
            "  {} frames lost by the device, {} calls without frames, {} calls refused",
            counters.lost_frames, counters.empty, counters.refused
        )?;
        let [stopped, lease, device] = self.ends;
        writeln!(
            formatter,
            "{} takes with {} gaps: {stopped} stopped, {lease} not renewed, \
             {device} ended with the device, {} interrupted by refused input",
            self.takes, self.gaps, self.interrupted
        )?;
        let [killed, hung, ended] = self.deaths;
        let rest = self.workers.saturating_sub(killed + hung + ended);
        write!(
            formatter,
            "{} workers with {} jumps in their periods: {killed} killed, {hung} hung, \
             {ended} ended by themselves, {rest} replaced or left at the end",
            self.workers, self.jumps
        )
    }
}
