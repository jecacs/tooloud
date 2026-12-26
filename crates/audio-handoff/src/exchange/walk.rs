//! The [walk](crate::walk) of the wet path, which checks W2 to W7.
//!
//! Four sides take steps: the callback, a worker, its replacement and the
//! supervisor. They run [`Exchange::period`], [`Worker`] and [`Control`]. The
//! memory between them is a part of a [`State`]. Beside each word the state
//! keeps what really became of the slot. The rules are checked against that
//! truth. The attached generation is the one word that they go by, and every
//! write to it is checked.
//!
//! The bounds: two slots, periods of one frame with one input and two outputs,
//! two workers, and three periods in the mode “same period” or four in the mode
//! “one period later”. The supervisor detaches, attaches the replacement and
//! reclaims the first worker in any order, each once. A worker may stop taking
//! steps for good at any point, which is all that others see of a hung or a
//! dead one. The deadline of a period can pass at any moment of it.
//!
//! The short walks of every test run leave out orders that make no difference,
//! see [`Bounds::every_step`]. The long ones leave out nothing. All of them
//! print how many states they reached.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use super::Exchange;
use crate::callback::Block;
use crate::capture::Tape;
use crate::control::Control;
use crate::desk::Desk;
use crate::hang::Debt;
use crate::walk::steps::{BUDGET, Clock, Kind, Place, Side, Step, answer};
use crate::walk::{Broken, World, mix, pair, walk};
use crate::{
    Enlistment, Epoch, Generation, Given, Gone, Mode, Output, Region, Sample, Setup, SharedRegion,
    Silence, Word, Worker,
};

type Moves = crate::walk::Moves<Move>;

/// How far a walk goes.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    periods: u8,
    /// Whether every step stands alone.
    ///
    /// Otherwise the walk leaves out orders that differ in nothing a rule could
    /// notice. A side reads and writes a slot that nobody else may touch in one
    /// go with the step before. The supervisor goes on from a decision to its
    /// first step. A worker starts to look only while a period is offered. The
    /// first worker dies when the supervisor has the proof, and a deadline
    /// passes only after the offer.
    every_step: bool,
}

#[derive(Clone, Copy, Debug)]
enum Move {
    Callback,
    Worker(usize),
    Supervisor,
    /// The supervisor begins something.
    Decide(Decision),
    /// The first worker dies. Nobody has noticed.
    Death,
    /// The deadline of this period passes.
    Deadline,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Decision {
    Detach = 0,
    AttachSecond = 1,
    ReclaimFirst = 2,
}

const DECISIONS: [Decision; 3] = [
    Decision::Detach,
    Decision::AttachSecond,
    Decision::ReclaimFirst,
];

/// What really became of a slot, whatever its word says.
#[derive(Clone, Copy, Debug)]
enum Truth {
    Free,
    Offered(Job),
    Held { job: Job, by: usize },
    Returned(Done),
}

/// What an offer stands for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Job {
    generation: u8,
    period: u8,
}

/// A job that its worker gave back.
#[derive(Clone, Copy, Debug)]
struct Done {
    job: Job,
    /// The deadline of the period had not passed.
    in_time: bool,
    /// The generation was attached.
    attached: bool,
}

/// How many cells the memory has.
const CELLS: usize = 15;

/// Everything at one moment.
#[derive(Clone, Copy)]
struct State {
    /// Where each side stands.
    callback: u32,
    workers: [u32; 2],
    supervisor: u32,
    /// The memory between the sides.
    cells: [u64; CELLS],

    slots: [Truth; 2],
    /// The period that the callback handles or will handle next.
    period: u8,
    /// Whether its deadline has passed.
    passed: bool,
    /// The decisions that were taken, one bit for each.
    decided: u8,
    /// The generation that the callback found attached when it looked first in
    /// this period, or zero. The period is offered to it and counts for it.
    attached: Option<u8>,
    /// For each output, the block that the callback copied it from in this
    /// period, and whether its generation was attached at that moment.
    copied: [Option<(Done, bool)>; 2],
    /// Whether the deadline had not passed when the callback last saw a result
    /// of this period.
    seen_in_time: bool,
    /// Whether the callback saw a result of the attached generation in this
    /// period, and whether it has seen none for the offer of this period.
    answered: bool,
    open: bool,
    /// What the generation of the period before owes. A period has one frame.
    debt: Debt,
    /// The slots that the callback has to get back in this period, because they
    /// were back before it.
    due: [bool; 2],
    /// The period after the last one that each worker was given, and how many
    /// periods passed it by before that one.
    given: [u8; 2],
    passed_by: [u8; 2],
}

/// Where a dead worker stands.
const DEAD: u32 = u32::MAX;

/// The state “offered” in the two highest bits of the word of a slot.
const OFFERED: u64 = 1;

/// What came of a period.
#[derive(Clone, Copy, Debug)]
struct Played {
    output: Output,
    samples: [f32; 2],
    /// For each slot, the period whose offer the callback counts as out.
    out: [Option<u8>; 2],
    debt: Debt,
}

/// What came of a look of a worker.
#[derive(Clone, Copy, Debug)]
struct Worked {
    given: Option<Given>,
    completed: bool,
}

/// The input of a period. No two periods have the same.
fn dry(period: u8) -> f32 {
    f32::from(period) + 1.0
}

/// What the worker of a generation makes of the input of a period, for each
/// output. No two generations make the same. They write one output in every
/// period and take turns, so the one that they leave out has to be silent.
fn wet(generation: u8, period: u8, dry: f32) -> [Option<f32>; 2] {
    let sample = 100.0 * f32::from(generation) + dry;
    [0, 1].map(|output| (period % 2 == output).then_some(sample))
}

/// The callback handles one period.
fn play(exchange: &mut Exchange, period: &mut u8, region: &Shared, desk: &Desk) -> Played {
    let [mut left, mut right] = [[f32::NAN]; 2];
    let deadline = exchange.deadline(region, &mut Clock, 1);
    let mut block = Block {
        sequence: u64::from(*period),
        first: u64::from(*period),
        frames: 1,
        deadline,
        input: &[&[dry(*period)]],
        output: &mut [&mut left, &mut right],
    };
    let output = exchange.period(region, desk, &mut Clock, &mut block);
    *period += 1;
    let out = |slot: usize| exchange.out[slot].map(|offer| offer.ticket.sequence as u8);
    Played {
        output,
        samples: [left[0], right[0]],
        out: [out(0), out(1)],
        debt: exchange.debt,
    }
}

/// A worker looks for a period, and completes it if there is one.
fn work(worker: &mut Worker<Shared>) -> Worked {
    let given = worker.take();
    let completed = given.is_some_and(|given| {
        let mut block = [f32::NAN];
        worker.input(0, &mut block);
        let generation = worker.generation().get() as u8;
        let samples = wet(generation, given.sequence as u8, block[0]);
        for (output, sample) in samples.into_iter().enumerate() {
            if let Some(sample) = sample {
                worker.output(output, &[sample]);
            }
        }
        worker.complete()
    });
    Worked { given, completed }
}

/// The supervisor does one of the things that are left to do.
fn decide(control: &mut Control<Shared>, decided: &mut u8, [first, second]: &[Enlistment; 2]) {
    let decision = answer(Step::Choose);
    match DECISIONS[decision as usize] {
        Decision::Detach => {
            control.detach();
        }
        Decision::AttachSecond => control.attach(second).expect("it is attached once"),
        Decision::ReclaimFirst => assert!(control.reclaim(Gone::vouched(first.clone()))),
    }
    *decided |= 1 << decision;
}

/// The region as every side has it. Its cells are never touched.
#[derive(Clone, Debug)]
struct Shared(Arc<SharedRegion>);

impl Region for Shared {
    fn words(&self) -> &[Word] {
        self.0.words()
    }

    fn samples(&self) -> &[Sample] {
        self.0.samples()
    }
}

/// What a worker remembers from one period to the next.
type Remembered = (Vec<bool>, Option<u64>);

struct Wet {
    later: bool,
    bounds: Bounds,
    callback: Side<(Exchange, u8), (Exchange, u8), Played>,
    workers: [Side<Worker<Shared>, Remembered, Worked>; 2],
    supervisor: Side<(Control<Shared>, u8), u8, ()>,
    /// What happened somewhere on the way, to show that the walk came by it.
    seen: BTreeSet<&'static str>,
}

impl Wet {
    /// The first worker is attached, and nothing has happened.
    fn new(mode: Mode, bounds: Bounds) -> (Self, State) {
        let setup = Setup {
            epoch: Epoch(0),
            rate: 1,
            inputs: 1,
            outputs: 2,
            queue_frames: 1,
            slots: 2,
            slot_frames: 1,
            mode,
            lease: 1,
            hang_limit: 2,
        };
        let layout = setup.layout().expect("it is valid");
        let timing = setup.timing(&Clock).expect("the clock is fine enough");
        let region = Shared(Arc::new(SharedRegion::new(layout)));
        let desk = Arc::new(Desk::new());
        let tape = Arc::new(Tape::new(&setup));
        let mut control = Control::new(region.clone(), layout, tape, Arc::clone(&desk), &setup);
        let enlistments = [1, 2].map(|_| control.enlist().expect("a generation is left"));
        control.attach(&enlistments[0]).expect("it is new");

        let (places, cells) = memory(&region, &desk);
        let callback = {
            let (region, desk) = (region.clone(), Arc::clone(&desk));
            Side::new(
                &places,
                (Exchange::new(layout, timing), 0),
                Clone::clone,
                move |(exchange, period)| play(exchange, period, &region, &desk),
            )
        };
        let workers = enlistments.each_ref().map(|enlistment| {
            let generation = enlistment.generation();
            let worker = Worker::open(region.clone(), layout, generation);
            let worker = worker.expect("the region is the prepared one");
            Side::new(&places, worker, Worker::between_two_calls, work)
        });
        let supervisor = Side::new(
            &places,
            (control, 0),
            |(_, decided)| *decided,
            move |(control, decided)| decide(control, decided, &enlistments),
        );
        let world = Self {
            later: mode == Mode::OnePeriodLater,
            bounds,
            callback,
            workers,
            supervisor,
            seen: BTreeSet::new(),
        };
        let state = State {
            callback: 0,
            workers: [0; 2],
            supervisor: 0,
            cells,
            slots: [Truth::Free; 2],
            period: 0,
            passed: false,
            decided: 0,
            attached: None,
            copied: [None; 2],
            seen_in_time: false,
            answered: false,
            open: false,
            debt: Debt::default(),
            due: [false; 2],
            given: [0; 2],
            passed_by: [0; 2],
        };
        (world, state)
    }

    fn step_supervisor(&mut self, state: &mut State) -> Result<(), Broken> {
        let point = self.supervisor.at(state.supervisor);
        let (Step::Access(place, kind), Some(decision)) = (point.step, point.first_answer()) else {
            unreachable!("it has decided, so it accesses a word");
        };
        let found = state.access(place, kind);
        if let (Place::Current, Kind::Store(attached)) = (place, kind) {
            let decision = DECISIONS[decision as usize];
            let is_right = match decision {
                Decision::Detach => attached == 0,
                Decision::AttachSecond => attached == 2,
                // The end of the first worker detaches nobody else.
                Decision::ReclaimFirst => (found, attached) == (1, 0),
            };
            if !is_right {
                return Err(format!(
                    "W6: {decision:?} attaches {attached} in place of {found}"
                ));
            }
        }
        (state.supervisor, _) = self.supervisor.answer(state.supervisor, found);
        Ok(())
    }

    /// Whether control has said that the first worker is gone: it was asked to,
    /// and the call has returned.
    fn is_first_reclaimed(&self, state: &State) -> bool {
        let call = self.supervisor.at(state.supervisor).first_answer();
        state.is_proven_dead(0) && call != Some(Decision::ReclaimFirst as u64)
    }

    fn step_worker(&mut self, state: &mut State, worker: usize) -> Result<(), Broken> {
        let point = state.workers[worker];
        let Step::Access(place, kind) = self.workers[worker].at(point).step else {
            unreachable!("a worker only accesses the region");
        };
        let found = state.access(place, kind);
        match (place, kind) {
            (Place::Owner(slot), Kind::Replace(from, _)) if found == from => {
                self.move_slot(state, slot, worker)?;
            }
            (Place::Owner(_), _) => {}
            (Place::First(slot) | Place::Frames(slot) | Place::Input(slot), Kind::Load)
            | (Place::Output(slot, _), Kind::Store(_)) => match state.slots[slot] {
                Truth::Held { by, .. } if by == worker => {}
                other => return Err(format!("W4: worker {worker} touches {other:?}")),
            },
            other => return Err(format!("W4: worker {worker} does {other:?}")),
        }

        let (point, worked) = self.workers[worker].answer(point, found);
        state.workers[worker] = point;
        if let Some(Worked {
            given: Some(given),
            completed,
        }) = worked
        {
            let period = u64::from(state.given[worker] - 1);
            let is_whole = (given.sequence, given.first, given.frames) == (period, period, 1);
            let sees_the_jump = given.passed_by == u64::from(state.passed_by[worker]);
            if !completed || !is_whole || !sees_the_jump {
                return Err(format!("W5: worker {worker} completed {given:?}"));
            }
            if given.passed_by > 0 {
                self.seen.insert("a period passed a worker by");
            }
        }
        Ok(())
    }

    /// A worker has replaced the word of a slot.
    fn move_slot(&mut self, state: &mut State, slot: usize, worker: usize) -> Result<(), Broken> {
        state.slots[slot] = match state.slots[slot] {
            Truth::Offered(job) => {
                if usize::from(job.generation) != worker + 1 {
                    return Err(format!("W6: worker {worker} takes {job:?}"));
                }
                if job.period < state.given[worker] {
                    return Err(format!("W5: worker {worker} is given {job:?} out of order"));
                }
                // Before its first period nothing passes it by.
                let next = state.given[worker];
                state.passed_by[worker] = if next == 0 { 0 } else { job.period - next };
                state.given[worker] = job.period + 1;
                Truth::Held { job, by: worker }
            }
            Truth::Held { job, by } if by == worker => {
                let in_time = if self.later {
                    let at_entry = self.callback.at(state.callback).is_first();
                    if job.period + 1 == state.period && !at_entry {
                        self.seen
                            .insert("the previous result came during the callback");
                    }
                    job.period == state.period || job.period + 1 == state.period && at_entry
                } else {
                    job.period == state.period && !state.passed
                };
                let attached = state.is_attached(job.generation);
                if !in_time {
                    self.seen.insert("a result came after its deadline");
                }
                if !attached {
                    self.seen.insert("a detached worker completed a period");
                }
                Truth::Returned(Done {
                    job,
                    in_time,
                    attached,
                })
            }
            other => return Err(format!("W4: worker {worker} moves {other:?}")),
        };
        Ok(())
    }

    fn step_callback(&mut self, state: &mut State) -> Result<(), Broken> {
        let point = self.callback.at(state.callback);
        if point.is_first() {
            state.start_period(self.is_first_reclaimed(state));
        }
        let found = match point.step {
            Step::Clock => u64::from(state.passed) * BUDGET,
            Step::Wait => 0,
            Step::Choose => unreachable!("only the supervisor decides"),
            Step::Access(place, kind) => {
                let found = state.access(place, kind);
                self.check_access(state, place, kind, found)?;
                found
            }
        };
        let (point, played) = self.callback.answer(state.callback, found);
        state.callback = point;
        if let Some(played) = played {
            self.check_sound(state, played)?;
            self.check_slots(state, played)?;
            self.check_debt(state, played)?;
            state.period += 1;
        }
        Ok(())
    }

    /// Checks an access of the callback.
    fn check_access(
        &mut self,
        state: &mut State,
        place: Place,
        kind: Kind,
        found: u64,
    ) -> Result<(), Broken> {
        match (place, kind) {
            (Place::Living(_), Kind::Load) => {}
            (Place::Owner(slot), Kind::Load) => state.look_at(slot),
            (Place::Current, Kind::Load) => {
                state.attached.get_or_insert(found as u8);
            }
            (Place::First(slot) | Place::Frames(slot) | Place::Input(slot), Kind::Store(_)) => {
                state.check_own(slot)?;
            }
            (Place::Owner(slot), Kind::Store(word)) => {
                state.check_own(slot)?;
                let job = Job {
                    generation: (word >> 38) as u8,
                    period: word as u8,
                };
                let expected = Job {
                    generation: state.attached.unwrap_or(0),
                    period: state.period,
                };
                if word >> 62 != OFFERED || job != expected || job.generation == 0 {
                    return Err(format!("W1: {job:?} is offered instead of {expected:?}"));
                }
                state.slots[slot] = Truth::Offered(job);
                state.open = true;
            }
            (Place::Owner(slot), Kind::Replace(from, _)) if from != found => state.look_at(slot),
            (Place::Owner(slot), Kind::Replace(..)) => {
                let Truth::Offered(_) = state.slots[slot] else {
                    return Err(format!("W4: the callback takes {:?}", state.slots[slot]));
                };
                state.slots[slot] = Truth::Free;
                self.seen.insert("an offer was withdrawn");
            }
            (Place::Output(slot, output), Kind::Load) => {
                let Truth::Returned(done) = state.slots[slot] else {
                    return Err(format!("W4: the callback reads {:?}", state.slots[slot]));
                };
                if state.copied[output].is_some() {
                    return Err("W8: the callback reads a sample twice".to_owned());
                }
                state.copied[output] = Some((done, state.is_attached(done.job.generation)));
                // In pipelined mode the entry load comes before the callback
                // looks up the attached generation for this period.
                state.answered |= state.attached == Some(done.job.generation);
            }
            other => return Err(format!("W8: the callback does {other:?}")),
        }
        Ok(())
    }

    /// Checks what the callback reports and plays.
    fn check_sound(&mut self, state: &State, played: Played) -> Result<(), Broken> {
        let (generation, sequence) = match played.output {
            Output::Played {
                generation,
                sequence,
            } => (generation.get() as u8, sequence),
            Output::Silent(silence) => {
                self.seen.insert(match silence {
                    Silence::Priming if self.later && state.period == 0 => {
                        "a first period had nothing to play"
                    }
                    Silence::Missed => "a period was missed",
                    Silence::NoWorker => "a period had no worker",
                    Silence::NoSlot => "a period had no slot",
                    other => return Err(format!("W9: nothing here is {other:?}")),
                });
                return Ok(());
            }
        };
        let expected = Job {
            generation,
            period: state.period - u8::from(self.later),
        };
        if sequence != u64::from(expected.period) {
            return Err(format!("W3: period {} plays {sequence}", state.period));
        }
        for copied in state.copied {
            let Some((done, was_attached)) = copied else {
                return Err("W2: an output plays that was not copied".to_owned());
            };
            if done.job != expected {
                return Err(format!("W2: {:?} plays as {expected:?}", done.job));
            }
            if !done.in_time || !self.later && !state.seen_in_time {
                return Err(format!("W3: {done:?} plays after its deadline"));
            }
            if !done.attached || !was_attached {
                return Err(format!("W6: {done:?} plays after its worker was detached"));
            }
        }
        let made = wet(generation, expected.period, dry(expected.period));
        let samples = made.map(Option::unwrap_or_default);
        if played.samples != samples {
            let played = played.samples;
            return Err(format!("W2: {played:?} plays instead of {samples:?}"));
        }
        self.seen.insert(match generation {
            1 => "the first worker played",
            _ => "the second worker played",
        });
        Ok(())
    }

    /// Checks at the end of a period that the callback counts exactly those
    /// slots as out that are out.
    fn check_slots(&mut self, state: &State, played: Played) -> Result<(), Broken> {
        for (slot, (truth, out)) in state.slots.into_iter().zip(played.out).enumerate() {
            let is_right = match (truth, out) {
                (Truth::Offered(job), _) if !self.later || job.period != state.period => {
                    return Err(format!("W5: {job:?} was not withdrawn"));
                }
                (Truth::Offered(job), out) => out == Some(job.period),
                (Truth::Held { job, .. } | Truth::Returned(Done { job, .. }), Some(period)) => {
                    let is_new = period == state.period;
                    job.period == period && (is_new || !state.due[slot])
                }
                (Truth::Held { by, .. }, None) => {
                    self.seen.insert("a slot was taken back from a dead worker");
                    state.is_proven_dead(by)
                }
                (Truth::Returned(_) | Truth::Free, None) => true,
                (Truth::Free, Some(_)) => false,
            };
            if !is_right {
                return Err(format!("W4: the callback counts {truth:?} as {out:?}"));
            }
        }
        Ok(())
    }

    /// Checks at the end of a period what its generation owes. Which slots are
    /// out was checked before.
    fn check_debt(&mut self, state: &mut State, played: Played) -> Result<(), Broken> {
        let number = state.attached.expect("the callback looks in every period");
        let generation = Generation::new(u32::from(number));
        let owed = match state.debt {
            before if before.generation == generation => before.frames,
            _ => 0,
        };
        let left = if state.answered { 0 } else { owed };
        let mut out = state.slots.iter().zip(played.out);
        let holds_one = out.any(|(slot, out)| {
            let job = slot.job().filter(|_| out.is_some());
            job.is_some_and(|job| job.generation == number)
        });
        let more = u64::from(state.open || holds_one);
        state.debt = Debt {
            generation,
            frames: left + more,
        };
        if left < owed {
            self.seen.insert("a result settled a debt");
        }
        if left > 0 && more > 0 {
            self.seen.insert("a debt grew");
        }
        if played.debt != state.debt {
            let (told, owed) = (played.debt, state.debt);
            return Err(format!("W7: {told:?} is owed instead of {owed:?}"));
        }
        Ok(())
    }
}

impl World for Wet {
    type State = State;
    type Move = Move;

    fn moves(&self, state: &State) -> Moves {
        let mut moves = Moves::none();
        if state.period == self.bounds.periods {
            return moves;
        }
        let every_step = self.bounds.every_step;

        let point = self.callback.at(state.callback);
        let nothing_new = match (point.step, point.watched) {
            (Step::Wait, Some((place, told))) => !state.passed && state.cells[index(place)] == told,
            _ => false,
        };
        // A wait that ends with nothing new only repeats the look.
        if !nothing_new {
            moves.push(Move::Callback);
        }
        let mut jobs = state.slots.iter().filter_map(|slot| slot.job());
        let is_offered = jobs.any(|job| job.period == state.period);
        let has_deadline = !self.later && !point.is_first() && !state.passed;
        if has_deadline && (is_offered || every_step) {
            moves.push(Move::Deadline);
        }

        let mut slots = state.slots.iter();
        let is_any_offered = slots.any(|slot| matches!(slot, Truth::Offered(_)));
        for (worker, point) in state.workers.iter().enumerate() {
            if *point == DEAD {
                continue;
            }
            let is_busy = !self.workers[worker].at(*point).is_first();
            if is_busy || is_any_offered || every_step {
                moves.push(Move::Worker(worker));
            }
        }
        let is_first_dead = state.workers[0] == DEAD;
        if every_step && !is_first_dead {
            moves.push(Move::Death);
        }

        if self.supervisor.at(state.supervisor).step != Step::Choose {
            moves.push(Move::Supervisor);
            return moves;
        }
        for decision in DECISIONS {
            let is_open = state.decided & 1 << decision as u8 == 0;
            let needs_death = every_step && decision == Decision::ReclaimFirst;
            if is_open && (is_first_dead || !needs_death) {
                moves.push(Move::Decide(decision));
            }
        }
        moves
    }

    fn after(&mut self, state: &State, next: Move) -> Result<State, Broken> {
        let mut state = *state;
        match next {
            Move::Death => state.workers[0] = DEAD,
            Move::Deadline => state.passed = true,
            Move::Decide(decision) => {
                state.decided |= 1 << decision as u8;
                if decision == Decision::ReclaimFirst {
                    state.workers[0] = DEAD;
                }
                let decision = decision as u64;
                (state.supervisor, _) = self.supervisor.answer(state.supervisor, decision);
                if !self.bounds.every_step {
                    self.step_supervisor(&mut state)?;
                }
            }
            Move::Supervisor => self.step_supervisor(&mut state)?,
            Move::Worker(worker) => loop {
                self.step_worker(&mut state, worker)?;
                let step = self.workers[worker].at(state.workers[worker]).step;
                if self.bounds.every_step || matches!(step, Step::Access(Place::Owner(_), _)) {
                    break;
                }
            },
            Move::Callback => loop {
                self.step_callback(&mut state)?;
                let step = self.callback.at(state.callback).step;
                let writes_a_slot = matches!(
                    step,
                    Step::Access(
                        Place::First(_) | Place::Frames(_) | Place::Input(_),
                        Kind::Store(_)
                    )
                );
                if self.bounds.every_step || !writes_a_slot {
                    break;
                }
            },
        }
        Ok(state)
    }

    fn fingerprint(state: &State) -> u128 {
        let State {
            callback,
            workers,
            supervisor,
            cells,
            slots,
            period,
            passed,
            decided,
            attached,
            copied,
            seen_in_time,
            answered,
            open,
            debt,
            due,
            given,
            passed_by,
        } = *state;
        let slots = slots.map(|slot| u32::from_le_bytes(slot.bytes()));
        let copied = copied.map(|copied| {
            let (done, was_attached) = copied.unzip();
            let [generation, period, flags] = done.map_or([0; 3], Done::bytes);
            let was_attached = was_attached.map_or(2, u8::from);
            u32::from_le_bytes([generation, period, flags, was_attached])
        });
        let owing = debt.generation.map_or(0, Generation::get);
        let words = [
            pair(callback, supervisor),
            pair(workers[0], workers[1]),
            pair(slots[0], slots[1]),
            pair(copied[0], copied[1]),
            u64::from_le_bytes([
                period,
                u8::from(passed),
                decided,
                attached.unwrap_or(u8::MAX),
                given[0],
                given[1],
                u8::from(due[0]),
                u8::from(due[1]),
            ]),
            u64::from_le_bytes([
                u8::from(seen_in_time),
                u8::from(answered),
                u8::from(open),
                owing as u8,
                debt.frames as u8,
                passed_by[0],
                passed_by[1],
                0,
            ]),
        ];
        mix(words.into_iter().chain(cells))
    }
}

/// Every cell that two sides share, and what stands in it at the start.
fn memory(region: &Shared, desk: &Desk) -> (Rc<HashMap<usize, Place>>, [u64; CELLS]) {
    let mut places = HashMap::new();
    let mut cells = [0; CELLS];
    let mut word = |word: &Word, place: Place| {
        places.insert(std::ptr::from_ref(word).addr(), place);
        if place != Place::Aside {
            cells[index(place)] = word.load();
        }
    };
    for slot in 0..2 {
        let words = &region.words()[16 * (slot + 1)..];
        word(&words[0], Place::Owner(slot));
        word(&words[1], Place::First(slot));
        word(&words[2], Place::Frames(slot));
    }
    let [current, debt, first, second] = desk.cells([1, 2]);
    word(current, Place::Current);
    // The callback never reads what a worker owes, and no worker sees it.
    word(debt, Place::Aside);
    word(first, Place::Living(0));
    word(second, Place::Living(1));
    for (index, sample) in region.samples().iter().enumerate() {
        let slot = index / 3;
        let place = match index % 3 {
            0 => Place::Input(slot),
            channel => Place::Output(slot, channel - 1),
        };
        places.insert(std::ptr::from_ref(sample).addr(), place);
    }
    (Rc::new(places), cells)
}

/// Where the memory of a [`State`] has a cell.
fn index(place: Place) -> usize {
    match place {
        Place::Owner(slot) => slot,
        Place::First(slot) => 2 + slot,
        Place::Frames(slot) => 4 + slot,
        Place::Input(slot) => 6 + slot,
        Place::Output(slot, output) => 8 + 2 * slot + output,
        Place::Current => 12,
        Place::Living(worker) => 13 + worker,
        other => unreachable!("{other:?} is no cell of the wet path"),
    }
}

impl Truth {
    fn job(self) -> Option<Job> {
        match self {
            Self::Free => None,
            Self::Offered(job) | Self::Held { job, .. } => Some(job),
            Self::Returned(done) => Some(done.job),
        }
    }

    fn bytes(self) -> [u8; 4] {
        match self {
            Self::Free => [0; 4],
            Self::Offered(job) => [1, job.generation, job.period, 0],
            Self::Held { job, by } => [2 + by as u8, job.generation, job.period, 0],
            Self::Returned(done) => {
                let [generation, period, flags] = done.bytes();
                [4, generation, period, flags]
            }
        }
    }
}

impl Done {
    fn bytes(self) -> [u8; 3] {
        let flags = u8::from(self.in_time) << 1 | u8::from(self.attached);
        [self.job.generation, self.job.period, flags]
    }
}

impl State {
    fn is_attached(&self, generation: u8) -> bool {
        self.cells[index(Place::Current)] == u64::from(generation)
    }

    /// Whether the supervisor has proof that a worker is gone.
    fn is_proven_dead(&self, worker: usize) -> bool {
        worker == 0 && self.decided & 1 << Decision::ReclaimFirst as u8 != 0
    }

    /// The callback may write only into a slot that is its own.
    fn check_own(&self, slot: usize) -> Result<(), Broken> {
        match self.slots[slot] {
            Truth::Free | Truth::Returned(_) => Ok(()),
            Truth::Held { by, .. } if self.is_proven_dead(by) => Ok(()),
            other => Err(format!("W4: the callback writes over {other:?}")),
        }
    }

    /// The callback begins with a period.
    fn start_period(&mut self, is_first_reclaimed: bool) {
        self.passed = false;
        self.attached = None;
        self.copied = [None; 2];
        self.seen_in_time = false;
        self.answered = false;
        self.open = false;
        self.due = self.slots.map(|slot| match slot {
            Truth::Returned(_) => true,
            Truth::Held { by, .. } => by == 0 && is_first_reclaimed,
            Truth::Free | Truth::Offered(_) => false,
        });
    }

    /// The callback sees the word of a slot, and so it finds a result if there
    /// is one.
    fn look_at(&mut self, slot: usize) {
        let Truth::Returned(Done { job, .. }) = self.slots[slot] else {
            return;
        };
        self.answered |= self.attached == Some(job.generation);
        if job.period == self.period {
            self.seen_in_time = !self.passed;
            self.open = false;
        }
    }

    /// Takes one step in the memory, and returns what stood there before.
    fn access(&mut self, place: Place, kind: Kind) -> u64 {
        kind.access(&mut self.cells[index(place)])
    }
}

/// Walks through all of it. Returns what happened on the way.
fn events(mode: Mode, bounds: Bounds) -> BTreeSet<&'static str> {
    let (mut wet, start) = Wet::new(mode, bounds);
    let (states, steps) = walk(&mut wet, start);
    println!("{mode:?}, {bounds:?}: {states} states, {steps} steps");
    wet.seen
}

/// Walks in the mode “same period”, and checks that everything happened.
fn walk_the_same_period(every_step: bool) {
    let bounds = Bounds {
        periods: 3,
        every_step,
    };
    let mode = Mode::SamePeriod { budget_percent: 50 };
    assert_eq!(events(mode, bounds), events_in_both_modes());
}

/// Walks in the mode “one period later”, and checks that everything happened.
/// With three periods no slot would ever be missing.
fn walk_one_period_later(every_step: bool) {
    let bounds = Bounds {
        periods: 4,
        every_step,
    };
    let mut expected = events_in_both_modes();
    expected.extend([
        "a first period had nothing to play",
        "the previous result came during the callback",
    ]);
    assert_eq!(events(Mode::OnePeriodLater, bounds), expected);
}

/// What can happen in both modes.
fn events_in_both_modes() -> BTreeSet<&'static str> {
    BTreeSet::from([
        "a debt grew",
        "a detached worker completed a period",
        "a period had no slot",
        "a period had no worker",
        "a period passed a worker by",
        "a period was missed",
        "a result came after its deadline",
        "a result settled a debt",
        "a slot was taken back from a dead worker",
        "an offer was withdrawn",
        "the first worker played",
        "the second worker played",
    ])
}

#[test]
fn in_the_same_period_no_order_of_steps_breaks_a_rule() {
    walk_the_same_period(false);
}

#[test]
fn one_period_later_no_order_of_steps_breaks_a_rule() {
    walk_one_period_later(false);
}

#[test]
#[ignore = "long, so run it in a release build"]
fn in_the_same_period_no_order_of_single_steps_breaks_a_rule() {
    walk_the_same_period(true);
}

#[test]
#[ignore = "long, so run it in a release build"]
fn one_period_later_no_order_of_single_steps_breaks_a_rule() {
    walk_one_period_later(true);
}
