//! A synthetic device, workers, a consumer and a control side in scripted time.
//!
//! One frame time is the duration of one frame. The clock counts thousandths
//! of it, so that a look can fall between two whole readings. Whoever looks at
//! a reading sees everything that happened before it and nothing that happens
//! at it or later. A callback that waits therefore looks again one tick after
//! the next event, and for the last time at its deadline.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use librecompose_audio_handoff::{
    Callback, Captured, Consumer, Control, Counters, End, Epoch, Generation, Given, Gone, Handoff,
    Mode, Output, Pace, PeriodReport, Report, Setup, SharedRegion, TakeId, Worker,
};

/// Readings of the clock in one frame time.
pub const TICKS: u64 = 1_000;
/// The rate of the synthetic device.
pub const RATE: u32 = 48_000;
/// The device epoch of every preparation.
pub const EPOCH: Epoch = Epoch(7);
/// A lease and a hang limit that no run reaches.
pub const LONGER_THAN_THE_RUN: u64 = 1 << 32;
/// The result is played in the period it belongs to, within half of it.
pub const SAME_PERIOD: Mode = Mode::SamePeriod { budget_percent: 50 };
/// The frame times that the effect needs unless a script says otherwise.
const USUAL_EFFECT: u64 = 64;

pub type Region = Arc<SharedRegion>;

/// The fixture: a device of six inputs and two outputs, an exchange of two
/// slots for periods of 256 frames, and a queue of 16,384 frames.
pub fn fixture(mode: Mode) -> Setup {
    Setup {
        epoch: EPOCH,
        rate: RATE,
        inputs: 6,
        outputs: 2,
        queue_frames: 16_384,
        slots: 2,
        slot_frames: 256,
        mode,
        lease: LONGER_THAN_THE_RUN,
        hang_limit: LONGER_THAN_THE_RUN,
    }
}

/// The generation with a number. The first worker of a preparation has 1.
pub fn generation(number: u32) -> Generation {
    Generation::new(number).expect("generations count from 1")
}

/// The dry sample of an input, counted from 1, at a frame.
pub fn dry(input: u64, frame: u64) -> f32 {
    (8 * frame + input) as f32
}

/// The dry samples of the selected inputs, counted from 1, as bits.
pub fn dry_bits(inputs: &[u64], frames: std::ops::Range<u64>) -> Vec<u32> {
    let frame = |frame| inputs.iter().map(move |input| dry(*input, frame).to_bits());
    frames.flat_map(frame).collect()
}

/// A synthetic plan: each step is a frame and the gain from there on.
#[derive(Clone, Debug)]
pub struct Plan(pub Vec<(u64, f32)>);

impl Plan {
    /// Plan A of the acceptance cases.
    pub fn a() -> Self {
        Self(vec![(0, -1.0)])
    }

    /// Plan B of the acceptance cases.
    pub fn b() -> Self {
        Self(vec![(0, 2.0)])
    }

    /// The gain of the last step at or before a frame.
    fn gain(&self, frame: u64) -> f32 {
        let step = self.0.iter().rfind(|(start, _)| *start <= frame);
        step.expect("a plan starts at frame 0").1
    }
}

/// What the effect does with one period.
#[derive(Clone, Copy, Debug)]
pub enum Effect {
    /// Completes it so many frame times after taking it.
    Takes(u64),
    /// Completes it in the usual time, with these bits as one sample.
    Spoils {
        output: usize,
        frame: usize,
        bits: u32,
    },
    /// The worker dies so many frame times after taking it.
    Dies(u64),
    /// Neither completes it nor lets go of it.
    Hangs,
}

/// What the consumer received. Frames that follow each other are one piece.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    Began {
        take: TakeId,
        epoch: Epoch,
        rate: u32,
        inputs: Vec<usize>,
        first: u64,
    },
    Frames {
        first: u64,
        bits: Vec<u32>,
    },
    Gap {
        first: u64,
        frames: u64,
    },
    Ended {
        at: u64,
        reason: End,
    },
}

/// One call of the device: what the callback reported and what it played.
#[derive(Clone, Debug)]
pub struct Call {
    pub report: Report,
    pub output: Vec<Vec<f32>>,
    /// The reading of the clock when the callback returned, in ticks.
    pub returned: u64,
}

impl Call {
    /// The report of a call that was a period.
    pub fn period(&self) -> PeriodReport {
        match self.report {
            Report::Period(period) => period,
            other => panic!("expected a period, got {other:?}"),
        }
    }

    /// What the wet path gave this period.
    pub fn sound(&self) -> Output {
        self.period().output
    }

    /// Both outputs at a frame of the block.
    pub fn at(&self, frame: usize) -> (f32, f32) {
        (self.output[0][frame], self.output[1][frame])
    }

    /// Whether every sample is +0.0.
    pub fn is_silent(&self) -> bool {
        let mut samples = self.output.iter().flatten();
        samples.all(|sample| sample.to_bits() == 0)
    }
}

/// A worker, the period it holds and the record it keeps.
pub struct Player {
    generation: Generation,
    /// Its endpoint, until control has proof that it is gone.
    worker: Option<Worker<Region>>,
    plan: Plan,
    /// A dead worker does nothing more. Nobody knows of its death yet.
    alive: bool,
    busy: Option<Busy>,
    /// Every period it was given.
    pub given: Vec<Given>,
    /// The numbers of the periods it completed.
    pub completed: Vec<u64>,
}

struct Busy {
    /// The reading at which something happens to the period, if ever.
    due: Option<u64>,
    period: Given,
    effect: Effect,
}

type Action = Box<dyn FnOnce(&mut World) + Send>;

/// Everybody but the device.
pub struct World {
    /// The reading of the clock, in ticks.
    now: u64,
    control: Control<Region>,
    consumer: Consumer,
    pub heard: Vec<Heard>,
    players: Vec<Player>,
    /// What the effect does with a period, by its number.
    pub effects: BTreeMap<u64, Effect>,
    /// Whether idle workers look for offers.
    pub looking: bool,
    /// What happens when the callback next reads the clock.
    pub first_look: Option<Action>,
    /// How often the callback has woken a worker.
    woken: u64,
    cues: Vec<(u64, Action)>,
    /// The memory that the callback shares with workers.
    pub region: Region,
    setup: Setup,
}

impl World {
    /// Lets the control side act.
    pub fn control<A>(&mut self, act: impl FnOnce(&mut Control<Region>) -> A) -> A {
        act(&mut self.control)
    }

    /// Starts a worker for a new generation, which reports ready.
    pub fn enlist(&mut self, plan: Plan) -> Generation {
        let enlisted = self.control(Control::enlist);
        let generation = enlisted.expect("a generation is left");
        let layout = self.setup.layout().expect("the setup is valid");
        let worker = Worker::open(Arc::clone(&self.region), layout, generation);
        self.players.push(Player {
            generation,
            worker: Some(worker.expect("the region is the prepared one")),
            plan,
            alive: true,
            busy: None,
            given: Vec::new(),
            completed: Vec::new(),
        });
        generation
    }

    /// Starts a worker and attaches it.
    pub fn attach(&mut self, plan: Plan) -> Generation {
        let generation = self.enlist(plan);
        let attached = self.control(|control| control.attach(generation));
        attached.expect("the generation is new");
        generation
    }

    /// Ends a worker, whatever it is doing. Nobody has noticed yet.
    pub fn kill(&mut self, generation: Generation) {
        self.player(generation).alive = false;
    }

    /// Gives control the proof that a worker is gone: it can touch the region
    /// no more.
    pub fn bury(&mut self, generation: Generation) {
        self.kill(generation);
        let worker = self.player(generation).worker.take();
        let gone = Gone::returned(worker.expect("it is buried once"));
        assert!(self.control(|control| control.reclaim(gone)));
    }

    /// The worker of a generation.
    pub fn player(&mut self, generation: Generation) -> &mut Player {
        let mut players = self.players.iter_mut();
        let player = players.find(|player| player.generation == generation);
        player.expect("the generation has a worker")
    }

    /// Lets something happen at a reading, in frame times.
    pub fn cue(&mut self, reading: u64, action: impl FnOnce(&mut Self) + Send + 'static) {
        self.cues.push((reading * TICKS, Box::new(action)));
    }

    /// Reads up to so many frames, and whatever stands before them.
    pub fn read(&mut self, at_most: usize) {
        let mut left = at_most;
        while left > 0 {
            let heard = match self.consumer.read(left) {
                None => return,
                Some(Captured::Began(start)) => Heard::Began {
                    take: start.take,
                    epoch: start.epoch,
                    rate: start.rate,
                    inputs: start.inputs.to_vec(),
                    first: start.first,
                },
                Some(Captured::Frames(frames)) => {
                    left -= frames.count();
                    let bits = frames.samples.iter().map(|sample| sample.to_bits());
                    let width = frames.samples.len() / frames.count();
                    if let Some(Heard::Frames { first, bits: piece }) = self.heard.last_mut()
                        && *first + (piece.len() / width) as u64 == frames.first
                    {
                        piece.extend(bits);
                        continue;
                    }
                    Heard::Frames {
                        first: frames.first,
                        bits: bits.collect(),
                    }
                }
                Some(Captured::Gap { first, frames }) => Heard::Gap { first, frames },
                Some(Captured::Ended { at, reason }) => Heard::Ended { at, reason },
            };
            self.heard.push(heard);
        }
    }

    /// Reads everything there is.
    pub fn read_all(&mut self) {
        self.read(usize::MAX);
    }

    /// Releases the take, which works once its end was read.
    pub fn release(&mut self) -> bool {
        self.consumer.release()
    }

    /// Lets every idle worker look for an offer.
    fn look(&mut self) {
        if !self.looking {
            return;
        }
        for player in &mut self.players {
            if player.busy.is_some() || !player.alive {
                continue;
            }
            let Some(period) = player.worker.as_mut().and_then(Worker::take) else {
                continue;
            };
            let usual = Effect::Takes(USUAL_EFFECT);
            let effect = *self.effects.get(&period.sequence).unwrap_or(&usual);
            let time = match effect {
                Effect::Takes(time) | Effect::Dies(time) => Some(time),
                Effect::Spoils { .. } => Some(USUAL_EFFECT),
                Effect::Hangs => None,
            };
            player.given.push(period);
            player.busy = Some(Busy {
                due: time.map(|time| self.now + time * TICKS),
                period,
                effect,
            });
        }
    }

    /// Lets the next event before `limit` happen, if there is one.
    fn step(&mut self, limit: u64) -> bool {
        let due = |player: &Player| {
            let busy = player.busy.as_ref().filter(|_| player.alive);
            busy.and_then(|busy| busy.due)
        };
        let cue = self.cues.iter().map(|(reading, _)| *reading).min();
        let work = self.players.iter().filter_map(due).min();
        let Some(next) = cue.into_iter().chain(work).min().filter(|at| *at < limit) else {
            return false;
        };
        self.now = self.now.max(next);
        if let Some(index) = self.cues.iter().position(|(at, _)| *at == next) {
            let (_, action) = self.cues.remove(index);
            action(self);
        } else {
            let mut players = self.players.iter_mut();
            let player = players.find(|player| due(player) == Some(next));
            player.expect("a worker is due").finish(self.setup.outputs);
        }
        self.look();
        true
    }

    /// Lets everything happen that is due before a reading in ticks.
    fn run_before(&mut self, reading: u64) {
        while self.step(reading) {}
        self.now = self.now.max(reading);
    }
}

impl Player {
    /// Ends the time that the effect needs for a period. Every output has the
    /// input of the same number times the gain.
    fn finish(&mut self, outputs: usize) {
        let busy = self.busy.take().expect("it holds a period");
        if let Effect::Dies(_) = busy.effect {
            self.alive = false;
            return;
        }
        let worker = self.worker.as_mut().expect("it is alive");
        for output in 0..outputs {
            let mut block = vec![0.0; busy.period.frames];
            worker.input(output, &mut block);
            for (index, sample) in (0..).zip(&mut block) {
                *sample *= self.plan.gain(busy.period.first.wrapping_add(index));
            }
            match busy.effect {
                Effect::Spoils {
                    output: spoiled,
                    frame,
                    bits,
                } if spoiled == output => block[frame] = f32::from_bits(bits),
                _ => {}
            }
            worker.output(output, &block);
        }
        if worker.complete() {
            self.completed.push(busy.period.sequence);
        }
    }
}

type SharedWorld = Arc<OnceLock<Mutex<World>>>;

fn lock(world: &OnceLock<Mutex<World>>) -> MutexGuard<'_, World> {
    let world = world.get().expect("the stage is set");
    world.lock().expect("no actor panicked")
}

/// How time passes for a callback that waits.
pub struct Baton(SharedWorld);

impl Pace for Baton {
    fn ticks_per_second(&self) -> u64 {
        u64::from(RATE) * TICKS
    }

    fn now(&mut self) -> u64 {
        let mut world = lock(&self.0);
        if let Some(action) = world.first_look.take() {
            action(&mut world);
        }
        world.now
    }

    fn offered(&mut self) {
        let mut world = lock(&self.0);
        world.woken += 1;
        world.look();
    }

    fn wait(&mut self, deadline: u64) {
        let mut world = lock(&self.0);
        assert!(
            world.now < deadline,
            "a callback never waits past its deadline"
        );
        let happened = world.step(deadline);
        world.now = if happened { world.now + 1 } else { deadline };
    }
}

/// The device, and through [`Stage::world`] everybody else.
pub struct Stage {
    callback: Option<Callback<Region, Baton>>,
    world: SharedWorld,
    setup: Setup,
    /// The frame that the device presents next.
    pub next: u64,
}

impl Stage {
    pub fn new(setup: Setup) -> Self {
        let layout = setup.layout().expect("the setup is valid");
        let region = Arc::new(SharedRegion::new(layout));
        let world = SharedWorld::default();
        let prepared = setup.prepare(Arc::clone(&region), Baton(Arc::clone(&world)));
        let Handoff {
            callback,
            control,
            consumer,
        } = prepared.expect("the setup is valid");
        let everybody = World {
            now: 0,
            control,
            consumer,
            heard: Vec::new(),
            players: Vec::new(),
            effects: BTreeMap::new(),
            looking: true,
            first_look: None,
            woken: 0,
            cues: Vec::new(),
            region,
            setup,
        };
        assert!(world.set(Mutex::new(everybody)).is_ok());
        Self {
            callback: Some(callback),
            world,
            setup,
            next: 0,
        }
    }

    /// Everybody but the device, between two calls of it.
    pub fn world(&self) -> MutexGuard<'_, World> {
        lock(&self.world)
    }

    /// Lets the control side act between two calls of the device.
    pub fn control<A>(&self, act: impl FnOnce(&mut Control<Region>) -> A) -> A {
        self.world().control(act)
    }

    /// What the callback has counted.
    pub fn counters(&self) -> Counters {
        self.control(|control| control.counters())
    }

    /// What the attached generation owes.
    pub fn owed(&self) -> u64 {
        let owed = self.control(|control| control.owed());
        owed.expect("a generation is attached").1
    }

    /// Arms a take on inputs counted from 1.
    pub fn arm(&self, take: u128, inputs: &[u64]) {
        let inputs: Vec<usize> = inputs.iter().map(|input| *input as usize - 1).collect();
        let armed = self.control(|control| control.arm(TakeId(take), &inputs));
        armed.expect("no take is in the way");
    }

    /// The device presents its next period.
    pub fn play(&mut self, frames: usize) -> Call {
        self.play_at(self.next, frames)
    }

    /// The device presents a period of the dry signal at a frame of its choice.
    pub fn play_at(&mut self, first: u64, frames: usize) -> Call {
        let channel = |input| {
            (first..)
                .take(frames)
                .map(move |at| dry(input, at))
                .collect()
        };
        let inputs = (1..=self.setup.inputs as u64).map(channel).collect();
        self.play_block(first, frames, inputs)
    }

    /// The device presents a period whose samples a test chose.
    pub fn play_block(&mut self, first: u64, frames: usize, input: Vec<Vec<f32>>) -> Call {
        let output = vec![vec![f32::NAN; frames]; self.setup.outputs];
        let call = self.call(first, frames, &input, output);
        if let Report::Period(_) = call.report {
            self.next = first + frames as u64;
        }
        call
    }

    /// Calls the callback with whatever buffers a test gives it.
    pub fn call(
        &mut self,
        first: u64,
        frames: usize,
        input: &[Vec<f32>],
        mut output: Vec<Vec<f32>>,
    ) -> Call {
        // The clock runs with the frames of the device. A call that goes back
        // comes when the next period was due.
        self.world().run_before(first.max(self.next) * TICKS);
        let input: Vec<&[f32]> = input.iter().map(Vec::as_slice).collect();
        let mut block: Vec<&mut [f32]> = output.iter_mut().map(Vec::as_mut_slice).collect();
        let report = self.callback().period(first, frames, &input, &mut block);
        let woken = self.world().woken;
        assert_eq!(woken, self.counters().offered, "once for each offer");
        let returned = self.world().now;
        Call {
            report,
            output,
            returned,
        }
    }

    /// The endpoint of the device, for a call that the clock cannot follow.
    pub fn callback(&mut self) -> &mut Callback<Region, Baton> {
        self.callback.as_mut().expect("the device runs")
    }

    /// The device stops: the callback's endpoint goes back to the control side.
    pub fn stop_device(&mut self) {
        let mut world = lock(&self.world);
        world.run_before(self.next * TICKS);
        let callback = self.callback.take().expect("the device runs");
        world.control(|control| control.close(callback));
    }
}
