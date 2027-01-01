//! The [walk](crate::walk) of the dry path, which checks D2, D3, D5 and D6.
//!
//! Three sides take steps: the device, control and the consumer. They run
//! [`Callback::period`] and its drop, [`Control`] and [`Consumer`]. Beside the
//! words of the [`Tape`] a [`State`] keeps what really became of the take. The
//! rules are checked against that truth. Where they go by a word, every write
//! to that is checked. No worker is attached, so the wet path only plays
//! silence.
//!
//! The bounds are those of a [`Plan`]: the periods of the device, after which
//! it stops, the size of the queue, and how often control arms, renews and
//! stops. Control does so in any order and at any moment. The consumer reads
//! whenever it likes, and releases a take whose end it has read.
//!
//! The short walks of every test run leave out orders that make no difference,
//! see [`Plan::every_step`]. The long ones leave out nothing. All of them print
//! how many states they reached.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use super::{
    Captured, Consumer, End, LEASE_ENDED, Phase, Progress, Recorder, Status, TakeId, Tape,
};
use crate::desk::Desk;
use crate::exchange::{Exchange, Timing};
use crate::walk::steps::{Clock, Kind, Place, Side, Step, answer};
use crate::walk::{Broken, World, mix, pair, walk};
use crate::{
    ArmError, Callback, Capture, Control, Epoch, Mode, Output, Report, Setup, SharedRegion,
    Silence, Stop, Word,
};

type Moves = crate::walk::Moves<Move>;
type Shared = Arc<SharedRegion>;

/// What happens in a walk, and how far it goes.
#[derive(Clone, Copy, Debug)]
struct Plan {
    /// The first frame and the length of each period.
    periods: &'static [(u64, usize)],
    queue_frames: usize,
    lease: u64,
    /// How often control may arm, renew and stop.
    limits: [u8; 3],
    /// The most frames that the consumer asks for.
    at_most: usize,
    /// Whether every step stands alone.
    ///
    /// Otherwise the walk leaves out orders that differ in nothing a rule could
    /// notice. A side accesses a cell that nobody else may touch in one go with
    /// the step before, see [`is_quiet`]. Control goes on from a decision to its
    /// first step.
    every_step: bool,
}

#[derive(Clone, Copy, Debug)]
enum Move {
    Callback,
    Control,
    /// Control begins something.
    Decide(Decision),
    Consumer,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Decision {
    Arm = 0,
    Renew = 1,
    Stop = 2,
}

const DECISIONS: [Decision; 3] = [Decision::Arm, Decision::Renew, Decision::Stop];

/// The device has so many inputs, and the queue at most so many frames.
const INPUTS: usize = 2;
const MOST_FRAMES: usize = 3;
/// How many cells the memory has: the words, and then the frames of the queue.
const WORDS: usize = 12 + INPUTS;
const CELLS: usize = WORDS + MOST_FRAMES * (1 + INPUTS);

/// Everything at one moment.
#[derive(Clone, Copy)]
struct State {
    /// Where each side stands.
    callback: u32,
    control: u32,
    consumer: u32,
    /// The memory between the sides.
    cells: [u64; CELLS],

    take: Take,
    /// The calls of the device that have ended.
    calls: u8,
    /// What the present call found.
    before: Period,
    /// How often control has begun to arm, to renew and to stop.
    begun: [u8; 3],
    /// Where the take stood when control began what it is doing.
    stage_before: Stage,
    /// The position that control has read for a renewal.
    position: u64,
    /// Whether control has actually renewed or confirmed an armed take.
    renewed: bool,
}

/// What really became of the take that was armed last.
#[derive(Clone, Copy, Debug)]
struct Take {
    /// Which one it is, counted from 1.
    number: u8,
    stage: Stage,
    /// Control has taken it back before it started.
    cancelled: bool,
    first: u64,
    /// The end of the last period that was presented to it.
    end: u64,
    /// The frame from which the active lease is measured.
    lease_from: u64,
    /// The reason selected by the winner, once the end is decided.
    reason: u8,
    /// One bit for each frame that went into the queue.
    admitted: u32,
    /// What the consumer knows, and the frame that it learns of next.
    learned: Learned,
    next: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Stage {
    /// There is none, or it was cancelled or released.
    Gone,
    Armed,
    Rolling,
    Ended,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Learned {
    Nothing,
    Start,
    End,
}

#[derive(Clone, Copy, Debug, Default)]
struct Period {
    lease: PeriodLease,
    /// What room the callback found when it read the consumer's position.
    fits: Option<bool>,
    wrote: bool,
    finished: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PeriodLease {
    #[default]
    NoTake,
    Pending,
    Rejected,
    Presented,
    Last,
}

impl PeriodLease {
    fn presented(self) -> bool {
        matches!(self, Self::Presented | Self::Last)
    }
}

/// What came of a call of the device.
#[derive(Clone, Copy, Debug)]
enum Called {
    Period(Report),
    Stopped,
}

/// What control was told about a decision.
#[derive(Clone, Copy, Debug)]
enum Told {
    Armed(Result<(), ArmError>),
    Renewed(bool),
    Stopped(Option<Stop>),
}

/// What the consumer read.
#[derive(Clone, Copy, Debug)]
enum News {
    Nothing,
    Began {
        take: TakeId,
        inputs: [Option<usize>; INPUTS],
        first: u64,
    },
    Frames {
        first: u64,
        count: usize,
        samples: [Option<f32>; MOST_FRAMES * INPUTS],
    },
    Gap {
        first: u64,
        frames: u64,
    },
    Ended {
        at: u64,
        reason: End,
    },
    Released(bool),
}

/// The identity of a take. Its halves differ.
fn identity(take: u8) -> TakeId {
    TakeId(u128::from(take) << 64 | u128::from(take + 100))
}

/// The inputs that control selects for a take. No two takes have the same.
fn inputs(take: u8) -> &'static [usize] {
    match take {
        1 => &[1],
        _ => &[1, 0],
    }
}

/// The input of the device. No two samples are the same.
fn dry(input: usize, frame: u64) -> f32 {
    (INPUTS as u64 * frame + input as u64 + 1) as f32
}

/// One bit for each frame before `end` from `first` on.
fn bits(first: u64, end: u64) -> u32 {
    (first..end).map(|frame| 1 << frame).sum()
}

#[derive(Clone)]
struct Device {
    /// Its endpoint, until it stops.
    callback: Option<Callback<Shared, Clock>>,
    calls: usize,
}

/// The device presents its next period, or stops after the last one.
fn call(device: &mut Device, periods: &[(u64, usize)]) -> Called {
    let Some((first, frames)) = periods.get(device.calls).copied() else {
        let Some(callback) = device.callback.take() else {
            answer(Step::Wait);
            unreachable!("nobody lets a device go on that has stopped");
        };
        drop(callback);
        device.calls += 1;
        return Called::Stopped;
    };
    device.calls += 1;
    let input = [0, 1].map(|input| [0, 1].map(|frame| dry(input, first + frame)));
    let input = input.each_ref().map(|channel| &channel[..frames]);
    let mut output = [f32::NAN; 2];
    let callback = device.callback.as_mut().expect("the device runs");
    let report = callback.period(first, frames, &input, &mut [&mut output[..frames]]);
    Called::Period(report)
}

fn decide(control: &mut Control<Shared>, begun: &mut [u8; 3]) -> Told {
    let decision = DECISIONS[answer(Step::Choose) as usize];
    begun[decision as usize] += 1;
    match decision {
        Decision::Arm => {
            let take = begun[decision as usize];
            Told::Armed(control.arm(identity(take), inputs(take)))
        }
        Decision::Renew => Told::Renewed(control.renew().is_ok()),
        Decision::Stop => Told::Stopped(control.stop().ok()),
    }
}

/// The consumer reads what comes next, or releases a take that it has read.
fn read(consumer: &mut Consumer, at_most: usize) -> News {
    if consumer.progress == Progress::Ended {
        return News::Released(consumer.release());
    }
    match consumer.read(at_most) {
        None => News::Nothing,
        Some(Captured::Began(start)) => News::Began {
            take: start.take,
            inputs: std::array::from_fn(|index| start.inputs.get(index).copied()),
            first: start.first,
        },
        Some(Captured::Frames(frames)) => News::Frames {
            first: frames.first,
            count: frames.count(),
            samples: std::array::from_fn(|index| frames.samples.get(index).copied()),
        },
        Some(Captured::Gap { first, frames }) => News::Gap { first, frames },
        Some(Captured::Ended { at, reason }) => News::Ended { at, reason },
        Some(Captured::Interrupted { at }) => panic!("unexpected refusal at {at}"),
    }
}

struct Dry {
    plan: Plan,
    callback: Side<Device, (usize, Option<Recorder>), Called>,
    control: Side<(Control<Shared>, [u8; 3]), [u8; 3], Told>,
    consumer: Side<Consumer, (Progress, Vec<usize>), News>,
    /// What happened somewhere on the way, to show that the walk came by it.
    seen: BTreeSet<&'static str>,
}

impl Dry {
    /// Nothing is armed, and nothing has happened.
    fn new(plan: Plan) -> (Self, State) {
        assert!(plan.queue_frames <= MOST_FRAMES);
        let setup = Setup {
            epoch: Epoch(0),
            rate: 1,
            inputs: INPUTS,
            outputs: 1,
            queue_frames: plan.queue_frames,
            slots: 2,
            slot_frames: 2,
            mode: Mode::OnePeriodLater,
            lease: plan.lease,
            hang_limit: 3,
        };
        let layout = setup.layout().expect("it is valid");
        let region = Arc::new(SharedRegion::new(layout));
        let desk = Arc::new(Desk::new());
        let tape = Arc::new(Tape::new(&setup));
        let places = places(&tape, &desk);

        let control = Control::new(
            Arc::clone(&region),
            layout,
            Arc::clone(&tape),
            Arc::clone(&desk),
            &setup,
        );
        let callback = Callback::new(
            region,
            Clock,
            Arc::clone(&tape),
            desk,
            Recorder::new(&setup),
            Exchange::new(layout, Timing::OnePeriodLater),
            layout,
        );
        let device = Device {
            callback: Some(callback),
            calls: 0,
        };
        let remembered = |device: &Device| {
            let callback = device.callback.as_ref();
            let recorder = callback.map(|callback| callback.between_two_calls().clone());
            (device.calls, recorder)
        };
        let world = Self {
            plan,
            callback: Side::new(&places, device, remembered, move |device| {
                call(device, plan.periods)
            }),
            control: Side::new(
                &places,
                (control, [0; 3]),
                |(_, begun)| *begun,
                |(control, begun)| decide(control, begun),
            ),
            consumer: Side::new(
                &places,
                Consumer::new(tape),
                |consumer| (consumer.progress, consumer.inputs.clone()),
                move |consumer| read(consumer, plan.at_most),
            ),
            seen: BTreeSet::new(),
        };
        let state = State {
            callback: 0,
            control: 0,
            consumer: 0,
            cells: [0; CELLS],
            take: Take::nothing(0, Stage::Gone),
            calls: 0,
            before: Period::default(),
            begun: [0; 3],
            stage_before: Stage::Gone,
            position: 0,
            renewed: false,
        };
        (world, state)
    }

    /// The period that the device presents or will present next. After the last
    /// one there is none, and the device stops.
    fn period(&self, state: &State) -> Option<(u64, usize)> {
        self.plan.periods.get(usize::from(state.calls)).copied()
    }

    fn step_callback(&mut self, state: &mut State) -> Result<(), Broken> {
        let point = self.callback.at(state.callback);
        let Step::Access(place, kind) = point.step else {
            unreachable!("the device calls no more");
        };
        let period = self.period(state);
        if point.is_first() {
            state.before = Period::default();
        }
        let found = state.access(place, kind);
        self.check_access(state, period, place, kind, found)?;
        let (point, called) = self.callback.answer(state.callback, found);
        state.callback = point;
        match (called, period) {
            (None, _) => return Ok(()),
            (Some(Called::Stopped), None) => {}
            (Some(Called::Period(report)), Some(period)) => {
                self.check_period(state, report, period)?;
            }
            other => return Err(format!("D4: a call is {other:?}")),
        }
        state.calls += 1;
        Ok(())
    }

    /// Checks an access of the callback.
    fn check_access(
        &mut self,
        state: &mut State,
        period: Option<(u64, usize)>,
        place: Place,
        kind: Kind,
        found: u64,
    ) -> Result<(), Broken> {
        let held = state.held();
        let is_unread = state.is_unread(place, &self.plan);
        let State { take, before, .. } = state;
        let stage = take.stage;
        let is_right = match (place, kind) {
            (Place::Status, Kind::Load) => {
                if period.is_some() && stage == Stage::Rolling {
                    before.lease = PeriodLease::Pending;
                }
                true
            }
            (Place::Selected | Place::Chosen(_) | Place::Written, Kind::Load) => true,
            (Place::Read, Kind::Load) => {
                before.fits =
                    period.map(|(_, count)| held + count as u64 <= self.plan.queue_frames as u64);
                before.lease.presented()
            }
            (Place::Position, Kind::Store(position)) => {
                period.is_some_and(|(first, count)| position == first + count as u64)
            }
            (Place::Closed, Kind::Store(closed)) => closed != 0 && period.is_none(),
            (Place::Status, Kind::Replace(from, _)) if from != found => true,
            (Place::Status, Kind::Replace(_, to)) => match (Status::read(to).phase, period) {
                (Phase::Rolling, Some((first, _))) => {
                    take.stage = Stage::Rolling;
                    take.first = first;
                    take.end = first;
                    take.lease_from = first;
                    before.lease = PeriodLease::Pending;
                    stage == Stage::Armed && state.cells[index(Place::Renewed)] == first
                }
                (Phase::Idle, None) => {
                    take.stage = Stage::Gone;
                    self.seen.insert("the device cancelled a take");
                    stage == Stage::Armed
                }
                _ => false,
            },
            (Place::Status, Kind::Store(to)) => {
                take.stage = Stage::Ended;
                before.finished = true;
                let period_is_done = match (period, before.lease) {
                    (None, _) | (Some(_), PeriodLease::Rejected) => true,
                    (Some(_), PeriodLease::Last) => before.fits == Some(before.wrote),
                    _ => false,
                };
                stage == Stage::Rolling
                    && Status::read(to).phase == Phase::Ended
                    && take.reason != 0
                    && state.cells[index(Place::Reason)] == u64::from(take.reason)
                    && state.cells[index(Place::End)] == take.end
                    && period_is_done
            }
            (Place::Start, Kind::Store(_)) => matches!(stage, Stage::Gone | Stage::Armed),
            (Place::Renewed, Kind::Store(from)) => {
                matches!(stage, Stage::Gone | Stage::Armed)
                    && period.is_some_and(|(first, _)| from == first)
            }
            (Place::Renewed, Kind::Load) => {
                let expected = if take.reason == 0 {
                    take.lease_from
                } else {
                    LEASE_ENDED
                };
                let pending = period.is_none() || before.lease == PeriodLease::Pending;
                observe_lease(before, take, period, self.plan.lease);
                stage == Stage::Rolling && pending && found == expected
            }
            (Place::Renewed, Kind::Replace(from, LEASE_ENDED)) => {
                if from == found {
                    let live = take.reason == 0 && from == take.lease_from;
                    let accepts_end = match period {
                        None => {
                            take.reason = End::DeviceStopped as u8;
                            true
                        }
                        Some((first, count)) => {
                            let end = first + count as u64;
                            let bound = u128::from(take.lease_from) + u128::from(self.plan.lease);
                            take.reason = End::LeaseRanOut as u8;
                            before.lease = PeriodLease::Rejected;
                            if u128::from(end) == bound {
                                take.end = end;
                                before.lease = PeriodLease::Last;
                                self.seen.insert("a lease ended on an exact fit");
                            }
                            u128::from(end) >= bound
                        }
                    };
                    stage == Stage::Rolling && live && accepts_end
                } else {
                    if period.is_some() && take.reason == 0 {
                        self.seen.insert("a renewal won against expiry");
                    }
                    observe_lease(before, take, period, self.plan.lease);
                    stage == Stage::Rolling
                }
            }
            (Place::End, Kind::Store(end)) => stage == Stage::Rolling && end == take.end,
            (Place::Reason, Kind::Store(reason)) => {
                stage == Stage::Rolling && reason != 0 && reason == u64::from(take.reason)
            }
            (Place::Number(_), Kind::Store(_)) => !is_unread,
            // Only what control selected goes into the queue.
            (Place::Sample(sample), Kind::Store(_)) => {
                !is_unread && sample % INPUTS < inputs(take.number).len()
            }
            (Place::Written, Kind::Store(written)) => {
                let (first, count) = period.expect("the device has not stopped");
                take.admitted |= bits(first, first + count as u64);
                let first_write = !before.wrote;
                before.wrote = true;
                before.lease.presented()
                    && before.fits == Some(true)
                    && first_write
                    && written == found + count as u64
                    && held <= self.plan.queue_frames as u64
            }
            _ => false,
        };
        is_right.then_some(()).ok_or_else(|| {
            let take = state.take;
            format!("D2, D3, D5: the callback does {place:?} {kind:?} to {take:?}")
        })
    }

    /// Checks what the callback reports of a period, and what it leaves behind.
    fn check_period(
        &mut self,
        state: &mut State,
        report: Report,
        (first, count): (u64, usize),
    ) -> Result<(), Broken> {
        let end = first + count as u64;
        let position = state.cells[index(Place::Position)];
        let State { take, before, .. } = state;
        let Report::Period(report) = report else {
            return Err(format!("D4: {report:?}"));
        };
        let silence = [Silence::Priming, Silence::NoWorker].map(Output::Silent);
        if (report.first, report.frames) != (first, count) || !silence.contains(&report.output) {
            return Err(format!("D4: {report:?}"));
        }
        if position != end {
            return Err(format!("D6: control is told the position {position}"));
        }

        let presented = before.lease.presented();
        let finished = matches!(before.lease, PeriodLease::Rejected | PeriodLease::Last);
        let is_right = match report.capture {
            Capture::NoTake => {
                matches!(before.lease, PeriodLease::NoTake | PeriodLease::Rejected) && !before.wrote
            }
            Capture::Admitted => presented && before.wrote,
            Capture::Full => {
                self.seen.insert("a period found the queue full");
                presented && before.fits == Some(false) && !before.wrote
            }
        };
        (is_right && before.finished == finished)
            .then_some(())
            .ok_or_else(|| {
                let capture = report.capture;
                format!("D3, D5, D6: {capture:?} at {first} of {take:?} after {before:?}")
            })
    }

    fn step_control(&mut self, state: &mut State) -> Result<(), Broken> {
        let point = self.control.at(state.control);
        let Step::Access(place, kind) = point.step else {
            unreachable!("it has decided, so it accesses a word");
        };
        let decision = DECISIONS[point.first_answer().unwrap() as usize];
        let found = state.access(place, kind);
        let take = &mut state.take;
        let stage = take.stage;
        let is_right = match (place, kind) {
            (Place::Status, Kind::Load) => {
                if decision == Decision::Renew && Status::read(found).phase == Phase::Armed {
                    state.renewed = true;
                }
                true
            }
            (Place::Closed | Place::Renewed, Kind::Load) => true,
            (Place::Position, Kind::Load) => {
                state.position = found;
                true
            }
            (Place::Renewed, Kind::Replace(from, _)) if from != found => true,
            (Place::Renewed, Kind::Replace(from, to)) => {
                let live = stage == Stage::Rolling && take.reason == 0 && take.lease_from == from;
                match decision {
                    Decision::Stop if to == LEASE_ENDED => {
                        take.reason = End::Stopped as u8;
                        live
                    }
                    Decision::Renew if to == take.lease_from.max(state.position) => {
                        state.renewed = true;
                        take.lease_from = to;
                        live
                    }
                    _ => false,
                }
            }
            (Place::Take(_) | Place::Selected | Place::Chosen(_), Kind::Store(_)) => {
                stage == Stage::Gone
            }
            (Place::Status, Kind::Store(to)) => {
                *take = Take::nothing(state.begun[Decision::Arm as usize], Stage::Armed);
                stage == Stage::Gone && Status::read(to).phase == Phase::Armed
            }
            (Place::Status, Kind::Replace(from, _)) if from != found => true,
            (Place::Status, Kind::Replace(_, to)) => match Status::read(to).phase {
                Phase::Idle => {
                    take.stage = Stage::Gone;
                    take.cancelled = true;
                    self.seen.insert("control cancelled a take");
                    stage == Stage::Armed
                }
                Phase::Stopping => stage == Stage::Rolling && take.reason == End::Stopped as u8,
                _ => false,
            },
            _ => false,
        };
        if !is_right {
            let take = state.take;
            return Err(format!(
                "D5, D6: control does {place:?} {kind:?} to {take:?}"
            ));
        }
        let (point, told) = self.control.answer(state.control, found);
        state.control = point;
        match told {
            Some(told) => self.check_told(state, told),
            None => Ok(()),
        }
    }

    /// Checks what control is told about a decision.
    fn check_told(&mut self, state: &State, told: Told) -> Result<(), Broken> {
        let take = state.take;
        let is_new = take.number == state.begun[Decision::Arm as usize];
        let cannot_extend = take.stage == Stage::Gone || take.reason != 0;
        let is_right = match told {
            Told::Armed(Ok(())) => is_new && !take.cancelled,
            Told::Armed(Err(ArmError::DeviceStopped)) => {
                self.seen.insert("the device had stopped");
                let is_closed = state.cells[index(Place::Closed)] != 0;
                is_closed && (take.stage == Stage::Gone || !is_new)
            }
            Told::Armed(Err(ArmError::NotReleased)) => {
                self.seen.insert("a take was in the way");
                state.stage_before != Stage::Gone && !is_new
            }
            Told::Armed(Err(_)) => false,
            Told::Renewed(answer) => {
                if !answer
                    && state.stage_before == Stage::Rolling
                    && take.reason == End::LeaseRanOut as u8
                {
                    self.seen.insert("expiry won against a renewal");
                }
                answer == state.renewed && (answer || cannot_extend)
            }
            Told::Stopped(None) => {
                if state.stage_before == Stage::Rolling && take.reason == End::DeviceStopped as u8 {
                    self.seen.insert("device closure won against a stop");
                }
                cannot_extend && (take.reason != End::Stopped as u8 || take.stage != Stage::Rolling)
            }
            Told::Stopped(Some(Stop::Cancelled)) => {
                take.cancelled && take.learned == Learned::Nothing
            }
            Told::Stopped(Some(Stop::Ending)) => take.reason == End::Stopped as u8,
        };
        is_right
            .then_some(())
            .ok_or_else(|| format!("D5, D6: control is told {told:?} about {take:?}"))
    }

    fn step_consumer(&mut self, state: &mut State) -> Result<Option<News>, Broken> {
        let Step::Access(place, kind) = self.consumer.at(state.consumer).step else {
            unreachable!("the consumer only accesses the tape");
        };
        let stage = state.take.stage;
        let is_right = match (place, kind) {
            (Place::Status | Place::Written | Place::Read, Kind::Load) => true,
            (Place::Start | Place::Take(_) | Place::Selected | Place::Chosen(_), Kind::Load) => {
                matches!(stage, Stage::Rolling | Stage::Ended)
            }
            (Place::End | Place::Reason, Kind::Load) => stage == Stage::Ended,
            (Place::Number(_) | Place::Sample(_), Kind::Load) => state.is_unread(place, &self.plan),
            (Place::Read, Kind::Store(read)) => read <= state.cells[index(Place::Written)],
            (Place::Status, Kind::Replace(_, to)) => {
                let is_read = stage == Stage::Ended && state.take.learned == Learned::End;
                is_read && Status::read(to).phase == Phase::Idle
            }
            _ => false,
        };
        if !is_right {
            let take = state.take;
            return Err(format!(
                "D2, D5: the consumer does {place:?} {kind:?} to {take:?}"
            ));
        }
        let found = state.access(place, kind);
        if let (Place::Status, Kind::Replace(from, _)) = (place, kind)
            && from == found
        {
            state.take.stage = Stage::Gone;
        }
        let (point, news) = self.consumer.answer(state.consumer, found);
        state.consumer = point;
        if let Some(news) = news {
            self.check_news(&mut state.take, news)?;
        }
        Ok(news)
    }

    /// Checks what the consumer has read.
    fn check_news(&mut self, take: &mut Take, news: News) -> Result<(), Broken> {
        let before = *take;
        let is_rolling = before.learned == Learned::Start;
        let is_right = match news {
            News::Nothing => true,
            News::Began {
                take: name,
                inputs: selected,
                first,
            } => {
                take.learned = Learned::Start;
                take.next = first;
                before.learned == Learned::Nothing
                    && matches!(before.stage, Stage::Rolling | Stage::Ended)
                    && name == identity(before.number)
                    && selected.iter().flatten().eq(inputs(before.number))
                    && first == before.first
            }
            News::Frames {
                first,
                count,
                samples,
            } => {
                let end = first + count as u64;
                take.next = end;
                let selected = inputs(before.number);
                let expected = (first..end)
                    .flat_map(|frame| selected.iter().map(move |input| dry(*input, frame)));
                is_rolling
                    && first == before.next
                    && (1..=self.plan.at_most).contains(&count)
                    && before.admitted & bits(first, end) == bits(first, end)
                    && samples.into_iter().flatten().eq(expected)
            }
            News::Gap { first, frames } => {
                self.seen.insert("a gap was stated");
                let end = first + frames;
                take.next = end;
                let is_followed = before.admitted & bits(end, end + 1) != 0;
                let is_the_last = before.stage == Stage::Ended && end == before.end;
                is_rolling
                    && first == before.next
                    && frames > 0
                    && before.admitted & bits(first, end) == 0
                    && (is_followed || is_the_last)
            }
            News::Ended { at, reason } => {
                self.seen.insert(match reason {
                    End::Stopped => "a take was stopped",
                    End::LeaseRanOut => "a lease ran out",
                    End::DeviceStopped => "the device ended a take",
                });
                take.learned = Learned::End;
                is_rolling
                    && before.stage == Stage::Ended
                    && at == before.next
                    && (at, reason as u8) == (before.end, before.reason)
            }
            News::Released(is_released) => is_released,
        };
        is_right
            .then_some(())
            .ok_or_else(|| format!("D2, D5: the consumer learns {news:?} of {before:?}"))
    }
}

impl World for Dry {
    type State = State;
    type Move = Move;

    fn moves(&self, state: &State) -> Moves {
        let mut moves = Moves::none();
        moves.push(Move::Consumer);
        if self.callback.at(state.callback).step != Step::Wait {
            moves.push(Move::Callback);
        }
        if self.control.at(state.control).step != Step::Choose {
            moves.push(Move::Control);
            return moves;
        }
        for decision in DECISIONS {
            if state.begun[decision as usize] < self.plan.limits[decision as usize] {
                moves.push(Move::Decide(decision));
            }
        }
        moves
    }

    fn after(&mut self, state: &State, next: Move) -> Result<State, Broken> {
        let mut state = *state;
        if let Move::Decide(decision) = next {
            state.begun[decision as usize] += 1;
            state.stage_before = state.take.stage;
            state.renewed = false;
            (state.control, _) = self.control.answer(state.control, decision as u64);
            if self.plan.every_step {
                return Ok(state);
            }
        }
        loop {
            let step = match next {
                Move::Callback => {
                    self.step_callback(&mut state)?;
                    self.callback.at(state.callback).step
                }
                Move::Control | Move::Decide(_) => {
                    self.step_control(&mut state)?;
                    self.control.at(state.control).step
                }
                Move::Consumer => {
                    self.step_consumer(&mut state)?;
                    self.consumer.at(state.consumer).step
                }
            };
            if self.plan.every_step || !is_quiet(next, step) {
                return Ok(state);
            }
        }
    }

    /// Between two calls of the device and two decisions of control, the
    /// consumer can learn everything that has happened. Once the device has
    /// stopped, that is the end of every take.
    fn check(&mut self, state: &State) -> Result<(), Broken> {
        let is_between_calls = self.callback.at(state.callback).is_first();
        if !is_between_calls || self.control.at(state.control).step != Step::Choose {
            return Ok(());
        }
        let mut state = *state;
        // The reading that is under way may have begun before the last news.
        let mut empty = 0;
        while empty < 2 {
            if let Some(News::Nothing) = self.step_consumer(&mut state)? {
                empty += 1;
            }
        }
        let take = state.take;
        let has_stopped = usize::from(state.calls) > self.plan.periods.len();
        let is_right = match take.stage {
            Stage::Gone => true,
            Stage::Armed => !has_stopped,
            Stage::Rolling => {
                let is_told = take.learned == Learned::Start && take.admitted >> take.next == 0;
                is_told && !has_stopped
            }
            Stage::Ended => false,
        };
        is_right
            .then_some(())
            .ok_or_else(|| format!("D5: the consumer never learns more of {take:?}"))
    }

    fn fingerprint(state: &State) -> u128 {
        let State {
            callback,
            control,
            consumer,
            cells,
            take,
            calls,
            before,
            begun,
            stage_before,
            position,
            renewed,
        } = *state;
        let flag = |flag: bool, bit: u32| u8::from(flag) << bit;
        let words = [
            pair(callback, control),
            pair(consumer, take.admitted),
            u64::from_le_bytes([
                take.number,
                take.stage as u8,
                take.reason,
                take.learned as u8,
                calls,
                before.lease as u8,
                stage_before as u8,
                flag(before.fits.is_some(), 0)
                    | flag(before.fits == Some(true), 1)
                    | flag(before.wrote, 2)
                    | flag(take.cancelled, 3)
                    | flag(renewed, 4)
                    | flag(before.finished, 5),
            ]),
            u64::from_le_bytes([begun[0], begun[1], begun[2], 0, 0, 0, 0, 0]),
            take.first,
            take.end,
            take.lease_from,
            take.next,
            position,
        ];
        mix(words.into_iter().chain(cells))
    }
}

/// Whether the next step of a side can go with the one before: nobody else may
/// touch the cell now, or only this side ever writes it. Every access of every
/// side is checked for that.
///
/// One step is different. The callback reads the selection of an armed take
/// while control may cancel it and arm another one. Then the take does not
/// start, and what the callback read does not count.
fn is_quiet(side: Move, step: Step) -> bool {
    let Step::Access(place, kind) = step else {
        return false;
    };
    match place {
        Place::Take(_)
        | Place::Selected
        | Place::Chosen(_)
        | Place::Start
        | Place::End
        | Place::Reason
        | Place::Number(_)
        | Place::Sample(_) => true,
        Place::Written => matches!((side, kind), (Move::Callback, Kind::Load)),
        Place::Read => matches!((side, kind), (Move::Consumer, Kind::Load)),
        _ => false,
    }
}

/// Every cell of the tape. What the wet path shares has no part in this walk.
fn places(tape: &Tape, desk: &Desk) -> Rc<HashMap<usize, Place>> {
    let mut places = HashMap::new();
    let mut word = |word: &Word, place: Place| {
        places.insert(std::ptr::from_ref(word).addr(), place);
    };
    word(&tape.status, Place::Status);
    word(&tape.take[0], Place::Take(0));
    word(&tape.take[1], Place::Take(1));
    word(&tape.selected, Place::Selected);
    for (input, chosen) in tape.inputs.iter().enumerate() {
        word(chosen, Place::Chosen(input));
    }
    word(&tape.first, Place::Start);
    word(&tape.end, Place::End);
    word(&tape.reason, Place::Reason);
    word(&tape.lease_from, Place::Renewed);
    word(&tape.position, Place::Position);
    word(&tape.closed, Place::Closed);
    word(&tape.written, Place::Written);
    word(&tape.read, Place::Read);
    let [current, debt, ..] = desk.cells([1, 2]);
    word(current, Place::Aside);
    word(debt, Place::Aside);
    for (frame, number) in tape.numbers.iter().enumerate() {
        places.insert(std::ptr::from_ref(number).addr(), Place::Number(frame));
    }
    for (sample, cell) in tape.samples.iter().enumerate() {
        places.insert(std::ptr::from_ref(cell).addr(), Place::Sample(sample));
    }
    Rc::new(places)
}

/// Where the memory of a [`State`] has a cell.
fn index(place: Place) -> usize {
    match place {
        Place::Status => 0,
        Place::Take(half) => 1 + half,
        Place::Selected => 3,
        Place::Start => 4,
        Place::End => 5,
        Place::Reason => 6,
        Place::Renewed => 7,
        Place::Position => 8,
        Place::Closed => 9,
        Place::Written => 10,
        Place::Read => 11,
        Place::Chosen(input) => 12 + input,
        Place::Number(frame) => WORDS + frame,
        Place::Sample(sample) => WORDS + MOST_FRAMES + sample,
        other => unreachable!("{other:?} is no cell of the dry path"),
    }
}

impl Take {
    /// A take that nothing has happened to.
    fn nothing(number: u8, stage: Stage) -> Self {
        Self {
            number,
            stage,
            cancelled: false,
            first: 0,
            end: 0,
            lease_from: 0,
            reason: 0,
            admitted: 0,
            learned: Learned::Nothing,
            next: 0,
        }
    }
}

/// Checks a lease observation while the callback is deciding about a period.
fn observe_lease(before: &mut Period, take: &mut Take, period: Option<(u64, usize)>, lease: u64) {
    if let Some((first, count)) = period {
        let end = first + count as u64;
        if take.reason != 0 {
            before.lease = PeriodLease::Rejected;
        } else if u128::from(end) < u128::from(take.lease_from) + u128::from(lease) {
            take.end = end;
            before.lease = PeriodLease::Presented;
        }
    }
}

impl State {
    /// The frames in the queue that the consumer has not read.
    fn held(&self) -> u64 {
        self.cells[index(Place::Written)] - self.cells[index(Place::Read)]
    }

    /// Whether a cell of the queue belongs to one of them.
    fn is_unread(&self, place: Place, plan: &Plan) -> bool {
        let frame = match place {
            Place::Number(frame) => frame,
            Place::Sample(sample) => sample / INPUTS,
            _ => return false,
        };
        let mut unread = self.cells[index(Place::Read)]..self.cells[index(Place::Written)];
        unread.any(|count| count % plan.queue_frames as u64 == frame as u64)
    }

    /// Takes one step in the memory, and returns what stood there before.
    fn access(&mut self, place: Place, kind: Kind) -> u64 {
        kind.access(&mut self.cells[index(place)])
    }
}

/// Walks through all of it. Returns what happened on the way.
fn events(plan: Plan) -> BTreeSet<&'static str> {
    let (mut dry, start) = Dry::new(plan);
    let (states, steps) = walk(&mut dry, start);
    println!("{plan:?}: {states} states, {steps} steps");
    dry.seen
}

/// One take after the other through a small queue, whose lease never runs out.
fn walk_the_takes(every_step: bool) {
    let plan = Plan {
        periods: &[(0, 1), (1, 1), (2, 1), (3, 1)],
        queue_frames: 2,
        lease: 100,
        limits: [2, 0, 2],
        at_most: 2,
        every_step,
    };
    assert_eq!(events(plan), BTreeSet::from(EVENTS));
}

/// A short lease that control renews or not, lost frames, and periods of two
/// lengths.
fn walk_the_lease(every_step: bool) {
    let plan = Plan {
        periods: &[(0, 2), (2, 1), (5, 2), (7, 1)],
        queue_frames: 3,
        lease: 4,
        limits: [2, 2, 1],
        at_most: 3,
        every_step,
    };
    let mut expected = BTreeSet::from(EVENTS);
    expected.insert("a lease ran out");
    expected.insert("a lease ended on an exact fit");
    expected.insert("a renewal won against expiry");
    expected.insert("expiry won against a renewal");
    assert_eq!(events(plan), expected);
}

/// What happens in both walks.
const EVENTS: [&str; 9] = [
    "a gap was stated",
    "a period found the queue full",
    "a take was in the way",
    "a take was stopped",
    "control cancelled a take",
    "device closure won against a stop",
    "the device cancelled a take",
    "the device ended a take",
    "the device had stopped",
];

fn advance_until(
    dry: &mut Dry,
    state: &mut State,
    next: Move,
    ready: impl Fn(&Dry, &State) -> bool,
) {
    for _ in 0..64 {
        if ready(dry, state) {
            return;
        }
        *state = dry.after(state, next).expect("the step follows the rules");
    }
    panic!("the expected step was not reached");
}

fn control_ready(dry: &Dry, state: &State) -> bool {
    dry.control.at(state.control).step == Step::Choose
}

fn claim_ready(dry: &Dry, state: &State) -> bool {
    matches!(
        dry.callback.at(state.callback).step,
        Step::Access(Place::Renewed, Kind::Replace(_, LEASE_ENDED))
    )
}

#[test]
fn an_in_flight_renewal_and_expiry_agree_on_who_won() {
    for renewal_first in [false, true] {
        let (mut dry, mut state) = Dry::new(Plan {
            periods: &[(0, 2), (2, 2)],
            queue_frames: 3,
            lease: 3,
            limits: [1, 1, 0],
            at_most: 3,
            every_step: true,
        });
        state = dry.after(&state, Move::Decide(Decision::Arm)).unwrap();
        advance_until(&mut dry, &mut state, Move::Control, control_ready);
        advance_until(&mut dry, &mut state, Move::Callback, |_, state| {
            state.calls == 1
        });
        advance_until(&mut dry, &mut state, Move::Callback, claim_ready);
        state = dry.after(&state, Move::Decide(Decision::Renew)).unwrap();
        advance_until(&mut dry, &mut state, Move::Control, |dry, state| {
            matches!(
                dry.control.at(state.control).step,
                Step::Access(Place::Renewed, Kind::Replace(0, 2))
            )
        });

        if !renewal_first {
            state = dry.after(&state, Move::Callback).unwrap();
            assert_eq!(
                state.take.stage,
                Stage::Rolling,
                "end has yet to be published"
            );
        }
        advance_until(&mut dry, &mut state, Move::Control, control_ready);
        assert_eq!(state.renewed, renewal_first);
        advance_until(&mut dry, &mut state, Move::Callback, |_, state| {
            state.calls == 2
        });
        if renewal_first {
            assert_eq!((state.take.stage, state.take.end), (Stage::Rolling, 4));
        } else {
            assert_eq!(
                (state.take.reason, state.take.end),
                (End::LeaseRanOut as u8, 2)
            );
        }
    }
}

#[test]
fn an_in_flight_stop_and_device_closure_agree_on_who_won() {
    for stop_first in [false, true] {
        let (mut dry, mut state) = Dry::new(Plan {
            periods: &[(0, 2)],
            queue_frames: 3,
            lease: 3,
            limits: [1, 0, 1],
            at_most: 3,
            every_step: true,
        });
        state = dry.after(&state, Move::Decide(Decision::Arm)).unwrap();
        advance_until(&mut dry, &mut state, Move::Control, control_ready);
        advance_until(&mut dry, &mut state, Move::Callback, claim_ready);
        state = dry.after(&state, Move::Decide(Decision::Stop)).unwrap();
        advance_until(&mut dry, &mut state, Move::Control, |dry, state| {
            matches!(
                dry.control.at(state.control).step,
                Step::Access(Place::Renewed, Kind::Replace(0, LEASE_ENDED))
            )
        });

        if !stop_first {
            state = dry.after(&state, Move::Callback).unwrap();
            assert_eq!(
                state.take.stage,
                Stage::Rolling,
                "end has yet to be published"
            );
        }
        advance_until(&mut dry, &mut state, Move::Control, control_ready);
        advance_until(&mut dry, &mut state, Move::Callback, |_, state| {
            state.calls == 2
        });
        let reason = if stop_first {
            End::Stopped
        } else {
            End::DeviceStopped
        };
        assert_eq!((state.take.reason, state.take.end), (reason as u8, 2));
    }
}

#[test]
fn expiry_rechecks_both_an_earlier_and_a_current_renewal() {
    let (mut dry, mut state) = Dry::new(Plan {
        periods: &[(0, 2), (2, 2), (7, 2)],
        queue_frames: 2,
        lease: 6,
        limits: [1, 2, 0],
        at_most: 2,
        every_step: true,
    });
    state = dry.after(&state, Move::Decide(Decision::Arm)).unwrap();
    advance_until(&mut dry, &mut state, Move::Control, control_ready);
    advance_until(&mut dry, &mut state, Move::Callback, |_, state| {
        state.calls == 1
    });
    state = dry.after(&state, Move::Decide(Decision::Renew)).unwrap();
    advance_until(&mut dry, &mut state, Move::Control, |dry, state| {
        matches!(
            dry.control.at(state.control).step,
            Step::Access(Place::Renewed, Kind::Replace(0, 2))
        )
    });
    advance_until(&mut dry, &mut state, Move::Callback, claim_ready);
    advance_until(&mut dry, &mut state, Move::Control, control_ready);
    state = dry.after(&state, Move::Callback).unwrap();
    assert!(matches!(
        dry.callback.at(state.callback).step,
        Step::Access(Place::Renewed, Kind::Replace(2, LEASE_ENDED))
    ));
    state = dry.after(&state, Move::Decide(Decision::Renew)).unwrap();
    advance_until(&mut dry, &mut state, Move::Control, control_ready);
    advance_until(&mut dry, &mut state, Move::Callback, |_, state| {
        state.calls == 3
    });
    assert_eq!((state.take.stage, state.take.end), (Stage::Rolling, 9));
}

#[test]
fn no_order_of_steps_breaks_a_rule_of_the_takes() {
    walk_the_takes(false);
}

#[test]
fn no_order_of_steps_breaks_a_rule_of_the_lease() {
    walk_the_lease(false);
}

#[test]
#[ignore = "long, so run it in a release build"]
fn no_order_of_single_steps_breaks_a_rule_of_the_takes() {
    walk_the_takes(true);
}

#[test]
#[ignore = "long, so run it in a release build"]
fn no_order_of_single_steps_breaks_a_rule_of_the_lease() {
    walk_the_lease(true);
}
