//! Workers in processes of their own, and what such a process does.

use std::convert::Infallible;
use std::error::Error;
use std::fs::{self, Metadata};
use std::io::{self, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio, abort, exit};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use librecompose_audio_handoff::{
    Enlistment, Epoch, Generation, Given, Gone, Layout, Mode, Polling, Region, Setup, Worker,
};
use librecompose_audio_handoff_process::{Mapping, RegionFile, WorkerProcess, from_starter};

use super::effect::{Effect, Fate, Habits, Note};
use super::noise::Noise;
use super::signal::{INPUTS, OUTPUTS};
use super::supervisor::{Placed, Placement, ProcessEnd, WorkerBook};

/// The first argument of a program that is to be a worker. Numbers follow.
const WORKER: &str = "worker";

/// The first argument of a program that is to call [`start_two`].
pub const STARTER: &str = "starter";

/// The first argument of a program that is to call [`lose_one`].
pub const LOSES: &str = "loses-one";

/// Everything that a worker process is told when it starts.
#[derive(Clone, Debug)]
pub struct Order {
    pub generation: Generation,
    /// Inputs, outputs, slots and frames of a slot.
    pub dimensions: [usize; 4],
    pub habits: Habits,
    /// It takes no period. It writes anything anywhere in the region.
    pub scribbles: bool,
}

impl Order {
    /// Lets a program follow this order.
    pub fn tell(&self, mut program: Command) -> Command {
        let habits = &self.habits;
        let mut numbers = vec![u64::from(self.generation.get())];
        numbers.extend(self.dimensions.map(|size| size as u64));
        numbers.extend([
            u64::from(self.scribbles),
            habits.seed,
            habits.lags,
            habits.longest_lag,
            habits.spoils,
            habits.ends,
            habits.hangs,
            habits.load,
        ]);
        for (frame, fate) in &habits.faults {
            let (kind, value) = match *fate {
                Fate::Works => (0, 0),
                Fate::Lags(microseconds) => (1, microseconds),
                Fate::Spoils => (2, 0),
                Fate::Ends => (3, 0),
                Fate::Aborts => (4, 0),
                Fate::Hangs => (5, 0),
            };
            numbers.extend([*frame, kind, value]);
        }
        program.arg(WORKER);
        program.args(numbers.iter().map(u64::to_string));
        program
    }

    fn read(numbers: &[u64]) -> Option<Self> {
        let (head, numbers) = numbers.split_first_chunk::<6>()?;
        let [generation, dimensions @ .., scribbles] = *head;
        let (habits, faults) = numbers.split_first_chunk::<7>()?;
        let [seed, lags, longest_lag, spoils, ends, hangs, load] = *habits;
        let fault = |fault: &[u64; 3]| {
            let fate = match fault[1] {
                0 => Fate::Works,
                1 => Fate::Lags(fault[2]),
                2 => Fate::Spoils,
                3 => Fate::Ends,
                4 => Fate::Aborts,
                _ => Fate::Hangs,
            };
            (fault[0], fate)
        };
        Some(Self {
            generation: Generation::new(generation.try_into().ok()?)?,
            dimensions: dimensions.map(|size| size as usize),
            scribbles: scribbles == 1,
            habits: Habits {
                seed,
                lags,
                longest_lag,
                spoils,
                ends,
                hangs,
                load,
                faults: faults.as_chunks().0.iter().map(fault).collect(),
            },
        })
    }
}

/// A worker says on its line that it is ready, and then what it completed.
/// Everything it says has seven numbers.
type Words = [u64; 7];

const READY: u64 = 1;
const COMPLETED: u64 = 2;

fn say(line: &mut UnixStream, words: Words) -> io::Result<()> {
    let mut bytes = [0; size_of::<Words>()];
    for (bytes, word) in bytes.as_chunks_mut().0.iter_mut().zip(words) {
        *bytes = word.to_le_bytes();
    }
    line.write_all(&bytes)
}

/// A program that starts itself again as a worker calls this first. If it was
/// started as one, it is one from here on, until somebody ends it.
pub fn work_if_asked() {
    let mut arguments = std::env::args().skip(1);
    if arguments.next().as_deref() == Some(WORKER) {
        let Err(error) = work(arguments);
        eprintln!("{error}");
        exit(1);
    }
}

/// The whole life of a worker process, unless it finds that it cannot work.
fn work(arguments: impl Iterator<Item = String>) -> Result<Infallible, Box<dyn Error>> {
    let numbers: Vec<u64> = arguments
        .map(|number| number.parse())
        .collect::<Result<_, _>>()?;
    let mut order = Order::read(&numbers).ok_or("the order is not complete")?;
    let [inputs, outputs, slots, slot_frames] = order.dimensions;
    let layout = Layout::new(inputs, outputs, slots, slot_frames)?;
    let file = fs::metadata("/dev/fd/0")?;
    let (region, mut line) = from_starter(layout)?;
    // Whoever has the file of the region could shrink it. Its number is taken,
    // or the next file that somebody opens would be the standard input.
    if fs::metadata("/dev/fd/0")?.is_file() || is_open(&file)? {
        return Err("the worker still has the file".into());
    }
    let region = Arc::new(region);
    let mut worker = Worker::open(Arc::clone(&region), layout, order.generation)?;
    let mut effect = Effect::new(order.generation, slot_frames, order.habits.load);
    say(&mut line, [READY, 0, 0, 0, 0, 0, 0])?;
    if order.scribbles {
        scribble(
            &region,
            Noise::of(order.habits.seed, order.generation.get().into()),
        );
    }
    loop {
        let fate = |given: &Given| order.habits.fate(order.generation, given);
        let end = |fate| match fate {
            Fate::Ends => exit(3),
            Fate::Aborts => abort(),
            _ => loop {
                thread::park();
            },
        };
        match effect.step(&mut worker, fate, end) {
            None => thread::yield_now(),
            Some(note) => {
                let Given {
                    sequence,
                    first,
                    frames,
                    passed_by,
                } = note.given;
                let completed = u64::from(note.completed);
                let frames = frames as u64;
                let words = [COMPLETED, sequence, first, frames, passed_by, completed];
                let [a, b, c, d, e, f] = words;
                say(&mut line, [a, b, c, d, e, f, note.allocations])?;
            }
        }
    }
}

/// Whether this process has a file open, whatever its descriptor is.
fn is_open(file: &Metadata) -> io::Result<bool> {
    for entry in fs::read_dir("/dev/fd")? {
        // The descriptor of this list is among them, and it may be gone.
        if let Ok(open) = fs::metadata(entry?.path())
            && (open.dev(), open.ino()) == (file.dev(), file.ino())
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Starts a worker that ends at once, and asks for the proof that it is gone.
pub fn lose_one(program: PathBuf) -> Result<Infallible, Box<dyn Error>> {
    let setup = Setup {
        epoch: Epoch(1),
        rate: 48_000,
        inputs: 1,
        outputs: 1,
        queue_frames: 64,
        slots: 2,
        slot_frames: 64,
        mode: Mode::OnePeriodLater,
        lease: 48_000,
        hang_limit: 9_600,
    };
    let file = RegionFile::create(setup.layout()?)?;
    let mut handoff = setup.prepare(Arc::new(file.map()?), Polling::new())?;
    let enlistment = handoff.control.enlist()?;
    // Without an order it has nothing to do.
    let worker = WorkerProcess::start(Command::new(program), &file, &enlistment)?;
    match worker.reap() {
        Ok((gone, status)) => println!("{gone:?}, {status}"),
        Err(_) => println!("the worker is dead, and there is no proof"),
    }
    exit(0)
}

/// Starts two workers, one that waits for an offer and one whose effect hangs.
/// Then it says so and does nothing more until somebody ends this process.
pub fn start_two(program: PathBuf) -> Result<Infallible, Box<dyn Error>> {
    let setup = Setup {
        epoch: Epoch(1),
        rate: 48_000,
        inputs: INPUTS,
        outputs: OUTPUTS,
        queue_frames: 1_024,
        slots: 2,
        slot_frames: 64,
        mode: Mode::OnePeriodLater,
        lease: 48_000,
        hang_limit: 9_600,
    };
    let habits = Habits {
        faults: vec![(0, Fate::Hangs)],
        ..Habits::default()
    };
    let mut processes = Processes::new(program, setup.layout()?, habits);
    let mut handoff = setup.prepare(processes.region(), Polling::new())?;
    let mut idle = processes.start(&handoff.control.enlist()?, 0);
    let enlistment = handoff.control.enlist()?;
    let mut hangs = processes.start(&enlistment, 0);
    while !idle.is_ready() || !hangs.is_ready() {
        if idle.has_ended() || hangs.has_ended() {
            return Err("a worker never got ready".into());
        }
        thread::yield_now();
    }
    handoff.control.attach(&enlistment)?;
    let input: [&[f32]; INPUTS] = [&[0.5; 64]; INPUTS];
    let output: &mut [&mut [f32]] = &mut [&mut [0.0; 64], &mut [0.0; 64]];
    handoff.callback.period(0, 64, &input, output);
    while hangs.holds().is_empty() {
        thread::yield_now();
    }
    println!("one worker is idle and one hangs");
    loop {
        thread::park();
    }
}

/// Writes over the words and the samples of a region for ever: at random, or so
/// that a word looks like the answer to the offer that stands there.
fn scribble(region: &Mapping, mut noise: Noise) -> ! {
    let (words, samples) = (region.words(), region.samples());
    loop {
        match noise.below(8) {
            0 => words[noise.below(words.len() as u64) as usize].store(noise.next()),
            1 | 2 => {
                let (slots, _) = words[16..].as_chunks::<16>();
                let [owner, ..] = &slots[noise.below(slots.len() as u64) as usize];
                owner.store(owner.load() & !(3 << 62) | noise.below(4) << 62);
            }
            _ => {
                for _ in 0..64 {
                    let place = &samples[noise.below(samples.len() as u64) as usize];
                    place.store(noise.next() as u32);
                }
            }
        }
        if noise.once_in(64) {
            thread::yield_now();
        }
    }
}

/// Starts each worker in a process.
pub struct Processes {
    program: PathBuf,
    layout: Layout,
    file: RegionFile,
    region: Arc<Mapping>,
    habits: Habits,
    scribbles: bool,
}

impl Processes {
    /// `program` calls [`work_if_asked`] first.
    pub fn new(program: PathBuf, layout: Layout, habits: Habits) -> Self {
        let file = RegionFile::create(layout).expect("there is room for a region");
        let region = Arc::new(file.map().expect("the region can be mapped"));
        Self {
            program,
            layout,
            file,
            region,
            habits,
            scribbles: false,
        }
    }

    /// The workers do nothing but write over the region.
    pub fn that_scribble(program: PathBuf, layout: Layout, seed: u64) -> Self {
        let habits = Habits {
            seed,
            ..Habits::default()
        };
        Self {
            scribbles: true,
            ..Self::new(program, layout, habits)
        }
    }
}

impl Placement for Processes {
    type Region = Arc<Mapping>;
    type Worker = InProcess;

    fn region(&self) -> Arc<Mapping> {
        Arc::clone(&self.region)
    }

    fn start(&mut self, enlistment: &Enlistment, position: u64) -> InProcess {
        let layout = self.layout;
        let (inputs, outputs) = (layout.inputs(), layout.outputs());
        let order = Order {
            generation: enlistment.generation(),
            dimensions: [inputs, outputs, layout.slots(), layout.slot_frames()],
            habits: self.habits.from(position),
            scribbles: self.scribbles,
        };
        let mut command = order.tell(Command::new(&self.program));
        if self.scribbles {
            // Some of them refuse a region that their predecessor writes over.
            command.stderr(Stdio::null());
        }
        InProcess::start(command, enlistment, &order, &self.file, self.region())
    }
}

/// A worker in a process, and what it has said.
pub struct InProcess {
    process: WorkerProcess,
    region: Arc<Mapping>,
    /// Whether what it writes into the region is true.
    is_honest: bool,
    /// The beginning of something that has not arrived whole.
    heard: Vec<u8>,
    is_ready: bool,
    notes: Vec<Note>,
    /// When the line was first observed closed and the slots still held then.
    ended: Option<(Instant, Vec<(usize, u64)>)>,
}

impl InProcess {
    /// Starts a program that follows an order.
    pub fn start(
        command: Command,
        enlistment: &Enlistment,
        order: &Order,
        file: &RegionFile,
        region: Arc<Mapping>,
    ) -> Self {
        let process = WorkerProcess::start(command, file, enlistment);
        let process = process.expect("a process can be started");
        let quiet = process.line().set_nonblocking(true);
        quiet.expect("a socket can be asked not to wait");
        Self {
            process,
            region,
            is_honest: !order.scribbles,
            heard: Vec::new(),
            is_ready: false,
            notes: Vec::new(),
            ended: None,
        }
    }

    /// Hears what the worker has said, and returns whether it is dead.
    fn listen(&mut self) -> bool {
        if self.ended.is_some() {
            return true;
        }
        let mut bytes = [0; 4_096];
        loop {
            match self.process.line().read(&mut bytes) {
                Ok(0) => {
                    self.ended = Some((Instant::now(), self.holds()));
                    return true;
                }
                Ok(count) => self.heard.extend(&bytes[..count]),
                Err(error) if error.kind() == ErrorKind::WouldBlock => return false,
                Err(error) => assert_eq!(error.kind(), ErrorKind::Interrupted, "{error}"),
            }
            let (whole, rest) = self.heard.as_chunks::<{ size_of::<Words>() }>();
            for bytes in whole {
                let mut words = bytes
                    .as_chunks()
                    .0
                    .iter()
                    .map(|word| u64::from_le_bytes(*word));
                let words: Words = std::array::from_fn(|_| words.next().expect("seven"));
                let [
                    kind,
                    sequence,
                    first,
                    frames,
                    passed_by,
                    completed,
                    allocations,
                ] = words;
                self.is_ready |= kind == READY;
                if kind == COMPLETED {
                    self.notes.push(Note {
                        given: Given {
                            sequence,
                            first,
                            frames: frames as usize,
                            passed_by,
                        },
                        completed: completed == 1,
                        allocations,
                    });
                }
            }
            self.heard = rest.to_vec();
        }
    }

    /// The words of the slots that say that this worker has taken them.
    fn holds(&self) -> Vec<(usize, u64)> {
        let owners = self.region.words()[16..].iter().step_by(16);
        let words = owners.map(|word| word.load()).enumerate();
        let generation = u64::from(self.process.generation().get());
        let taken = 2 << 24 | generation;
        words.filter(|(_, word)| word >> 38 == taken).collect()
    }

    /// Ends the line on this side, as the end of the starter does.
    pub fn hang_up(&self) {
        let ended = self.process.line().shutdown(Shutdown::Write);
        ended.expect("the line is open");
    }

    /// Waits until the process is dead. Nobody has let go of it yet, so there is
    /// no proof.
    pub fn wait_until_it_is_dead(&mut self) {
        while !self.has_ended() {
            thread::yield_now();
        }
    }

    /// The proof that the process is gone, what it wrote down and how it ended.
    pub fn reap(mut self) -> (Gone, WorkerBook, ExitStatus) {
        self.wait_until_it_is_dead();
        let (observed_at, held) = self.ended.take().expect("the line closed");
        let checked_held_slots = if self.is_honest {
            assert_eq!(held, self.holds(), "a slot is used too early");
            held.len()
        } else {
            0
        };
        let generation = self.process.generation();
        let (gone, status) = self.process.reap().expect("it is a child of this process");
        let book = WorkerBook {
            generation,
            notes: self.notes,
            may_lack_a_note: true,
            process_end: Some(ProcessEnd {
                observed_at,
                checked_held_slots,
            }),
        };
        (gone, book, status)
    }
}

impl Placed for InProcess {
    fn is_ready(&mut self) -> bool {
        self.listen();
        self.is_ready
    }

    fn has_ended(&mut self) -> bool {
        self.listen()
    }

    fn end(&mut self) {
        self.process.kill().expect("it is a child of this process");
    }

    fn bury(self) -> (Gone, WorkerBook) {
        let (gone, book, _) = self.reap();
        (gone, book)
    }
}
