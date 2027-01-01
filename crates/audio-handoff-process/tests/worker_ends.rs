//! How a worker process can end, one step after the other. Nothing here depends
//! on the speed of the machine: the clock of the callback stands still until
//! the worker has done what the test wants to see.

mod rig;

use std::cell::Cell;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use librecompose_audio_handoff::{
    Callback, Capture, Captured, Consumer, Control, End, Enlistment, Epoch, Generation, Handoff,
    Mode, Output, Pace, Region, Report, Setup, Silence, TakeId, Word,
};
use librecompose_audio_handoff_process::{Mapping, RegionFile, WorkerProcess};

use rig::effect::{Fate, Habits};
use rig::processes::{InProcess, LOSES, Order, STARTER};
use rig::signal::{INPUTS, OUTPUTS, Plan, dry};
use rig::supervisor::Placed;
use rig::that_may_abort;

const MODES: [Mode; 2] = [
    Mode::SamePeriod { budget_percent: 50 },
    Mode::OnePeriodLater,
];

/// Every period has so many frames.
const FRAMES: usize = 256;

/// The program that these tests start.
const PROGRAM: &str = env!("CARGO_BIN_EXE_synthetic-worker");

/// What has to have happened to the offer of a period before time goes on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Until {
    /// The worker has answered it.
    Answered,
    /// The worker has it.
    Taken,
    /// Nothing. The worker is dead or busy.
    Offered,
}

/// The clock of the callback.
struct Watch {
    region: Arc<Mapping>,
    until: Rc<Cell<(Until, u64)>>,
    clock: u64,
}

/// Whether this has happened to the offer of the period with a number. The word
/// of a slot has its state in the upper two bits, where 1 stands for offered, 2
/// for taken and 3 for returned, and the number of the period in the lower 38.
fn has_happened(region: &Mapping, (until, sequence): (Until, u64)) -> bool {
    let state = match until {
        Until::Offered => return true,
        Until::Taken => 2,
        Until::Answered => 3,
    };
    let mut owners = region.words()[16..].iter().step_by(16).map(Word::load);
    owners.any(|word| word >> 62 == state && word & ((1 << 38) - 1) == sequence)
}

impl Pace for Watch {
    fn ticks_per_second(&self) -> u64 {
        48_000
    }

    fn now(&mut self) -> u64 {
        self.clock
    }

    fn offered(&mut self) {}

    fn wait(&mut self, deadline: u64) {
        let until = self.until.get();
        // The callback finds an answer by itself.
        if until.0 != Until::Answered && has_happened(&self.region, until) {
            self.clock = deadline;
        }
        thread::yield_now();
    }
}

/// A device on the thread of the test, a take on all inputs, and workers in
/// processes.
struct Stage {
    setup: Setup,
    file: RegionFile,
    region: Arc<Mapping>,
    callback: Callback<Arc<Mapping>, Watch>,
    control: Control<Arc<Mapping>>,
    consumer: Consumer,
    until: Rc<Cell<(Until, u64)>>,
    outputs: Vec<Output>,
}

impl Stage {
    fn new(mode: Mode) -> Self {
        let setup = Setup {
            epoch: Epoch(1),
            rate: 48_000,
            inputs: INPUTS,
            outputs: OUTPUTS,
            queue_frames: 16_384,
            slots: 2,
            slot_frames: FRAMES,
            mode,
            lease: 48_000,
            hang_limit: 768,
        };
        let layout = setup.layout().expect("it is valid");
        let file = RegionFile::create(layout).expect("there is room for a region");
        let region = Arc::new(file.map().expect("it can be mapped"));
        let until = Rc::new(Cell::new((Until::Offered, 0)));
        let watch = Watch {
            region: Arc::clone(&region),
            until: Rc::clone(&until),
            clock: 0,
        };
        let prepared = setup.prepare(Arc::clone(&region), watch);
        let Handoff {
            callback,
            mut control,
            consumer,
        } = prepared.expect("it is valid");
        let inputs: Vec<usize> = (0..INPUTS).collect();
        control.arm(TakeId(1), &inputs).expect("no take is there");
        Self {
            setup,
            file,
            region,
            callback,
            control,
            consumer,
            until,
            outputs: Vec::new(),
        }
    }

    fn order(&mut self, faults: &[(u64, Fate)]) -> (Enlistment, Order) {
        let enlistment = self.control.enlist().expect("a generation is left");
        let order = Order {
            generation: enlistment.generation(),
            dimensions: [INPUTS, OUTPUTS, self.setup.slots, FRAMES],
            habits: Habits {
                faults: faults.to_vec(),
                ..Habits::default()
            },
            scribbles: false,
        };
        (enlistment, order)
    }

    fn start(&self, command: Command, enlistment: &Enlistment, order: &Order) -> InProcess {
        InProcess::start(
            command,
            enlistment,
            order,
            &self.file,
            Arc::clone(&self.region),
        )
    }

    /// Starts a worker of which nobody keeps a book.
    fn start_bare(&mut self, faults: &[(u64, Fate)]) -> (Enlistment, WorkerProcess) {
        let (enlistment, order) = self.order(faults);
        let command = order.tell(that_may_abort(PROGRAM));
        let started = WorkerProcess::start(command, &self.file, &enlistment);
        (enlistment, started.expect("it can start"))
    }

    /// Starts a worker with some faults and attaches it when it is ready.
    fn attach(&mut self, faults: &[(u64, Fate)]) -> InProcess {
        let (enlistment, order) = self.order(faults);
        self.attach_by(&enlistment, &order)
    }

    fn attach_by(&mut self, enlistment: &Enlistment, order: &Order) -> InProcess {
        let mut worker = self.start(order.tell(that_may_abort(PROGRAM)), enlistment, order);
        while !worker.is_ready() {
            assert!(!worker.has_ended(), "it never got ready");
            thread::yield_now();
        }
        let attached = self.control.attach(enlistment);
        attached.expect("the generation is new");
        worker
    }

    /// Presents the next period, and checks every sample that it plays.
    fn period(&mut self, until: Until) {
        let sequence = self.outputs.len() as u64;
        let first = sequence * FRAMES as u64;
        let input: [[f32; FRAMES]; INPUTS] = std::array::from_fn(|input| {
            std::array::from_fn(|frame| dry(input, first + frame as u64))
        });
        let input = input.each_ref().map(|channel| &channel[..]);
        let mut played = [[f32::NAN; FRAMES]; OUTPUTS];
        let [left, right] = played.each_mut().map(|channel| &mut channel[..]);
        self.until.set((until, sequence));
        let report = self
            .callback
            .period(first, FRAMES, &input, &mut [left, right]);
        while !has_happened(&self.region, (until, sequence))
            && self.setup.mode == Mode::OnePeriodLater
        {
            thread::yield_now();
        }

        let Report::Period(report) = report else {
            panic!("the call was a period: {report:?}");
        };
        assert_eq!(report.capture, Capture::Admitted);
        for (output, samples) in played.iter().enumerate() {
            for (frame, sample) in samples.iter().enumerate() {
                let expected = match report.output {
                    Output::Silent(_) => 0.0,
                    Output::Played {
                        generation,
                        sequence,
                    } => {
                        let at = sequence * FRAMES as u64 + frame as u64;
                        dry(output, at) * Plan::of(generation.get()).gain(at)
                    }
                };
                assert_eq!(sample.to_bits(), expected.to_bits(), "{report:?}");
            }
        }
        self.outputs.push(report.output);
    }

    /// The device stops. Checks what became of every offer, and that the take is
    /// whole.
    fn close(mut self, offers: &[Offer]) {
        let fates = (0..).zip(offers).map(|(sequence, offer)| match *offer {
            Offer::Lost(silence) => Output::Silent(silence),
            Offer::Answered(number) => Output::Played {
                generation: Generation::new(number).expect("they count from 1"),
                sequence,
            },
        });
        let expected: Vec<Output> = match self.setup.mode {
            Mode::SamePeriod { .. } => fates.collect(),
            // A period reports the fate of the offer before.
            Mode::OnePeriodLater => {
                let priming = std::iter::once(Output::Silent(Silence::Priming));
                priming.chain(fates).take(offers.len()).collect()
            }
        };
        assert_eq!(self.outputs, expected, "{:?}", self.setup.mode);

        self.control.close(self.callback);
        let mut next = 0;
        while let Some(captured) = self.consumer.read(usize::MAX) {
            match captured {
                Captured::Began(start) => assert_eq!(start.first, 0),
                Captured::Frames(piece) => {
                    assert_eq!(piece.first, next);
                    for samples in piece.samples.chunks(INPUTS) {
                        for (input, sample) in samples.iter().enumerate() {
                            assert_eq!(sample.to_bits(), dry(input, next).to_bits());
                        }
                        next += 1;
                    }
                }
                Captured::Gap { .. } => panic!("the take has a gap: {captured:?}"),
                Captured::Interrupted { at } => panic!("unexpected refusal at {at}"),
                Captured::Ended { at, reason } => {
                    assert_eq!((at, reason), (next, End::DeviceStopped));
                }
            }
        }
        assert_eq!(next, (offers.len() * FRAMES) as u64);
    }

    /// Whether the worker with a number has written the first output of the
    /// period that it still holds, and not the second.
    fn is_half_written(&self, number: u32, sequence: u64) -> bool {
        let owners = self.region.words()[16..].iter().step_by(16);
        let taken = 2 << 62 | u64::from(number) << 38 | sequence;
        let mut owners = owners.map(Word::load);
        let slot = owners.position(|word| word == taken).expect("it holds one");
        // Each slot has the inputs and then the outputs.
        let samples = &self.region.samples()[(slot * (INPUTS + OUTPUTS) + INPUTS) * FRAMES..];
        let gain = Plan::of(number).gain(sequence * FRAMES as u64);
        let is_written = |output: usize| {
            let expected = dry(output, sequence * FRAMES as u64) * gain;
            samples[output * FRAMES].load() == expected.to_bits()
        };
        is_written(0) && !is_written(1)
    }
}

/// What became of the offer of a period.
#[derive(Clone, Copy, Debug)]
enum Offer {
    /// The worker with this number answered it in time.
    Answered(u32),
    Lost(Silence),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Ending {
    KilledWhileIdle,
    KilledWithAPeriod,
    AbortsHalfway,
    ExitsHalfway,
    HangsUntilTheRuleSaysSo,
}

fn survive(ending: Ending) {
    for mode in MODES {
        go_on_after(Stage::new(mode), ending);
    }
}

/// The first worker answers three periods and then ends. Capture goes on, and
/// its successor plays again.
fn go_on_after(mut stage: Stage, ending: Ending) {
    let fault = match ending {
        Ending::KilledWhileIdle => None,
        Ending::KilledWithAPeriod | Ending::HangsUntilTheRuleSaysSo => Some(Fate::Hangs),
        Ending::AbortsHalfway => Some(Fate::Aborts),
        Ending::ExitsHalfway => Some(Fate::Ends),
    };
    let faults: Vec<_> = fault.iter().map(|fate| (3 * 256, *fate)).collect();
    let mut worker = stage.attach(&faults);
    for _ in 0..3 {
        stage.period(Until::Answered);
    }
    let mut offers = vec![Offer::Answered(1); 3];

    // Control does not know yet that the worker is gone when the device
    // presents period 3.
    if ending == Ending::KilledWhileIdle {
        worker.end();
        worker.wait_until_it_is_dead();
        stage.period(Until::Offered);
    } else {
        stage.period(Until::Taken);
    }
    offers.push(Offer::Lost(Silence::Missed));
    if ending == Ending::HangsUntilTheRuleSaysSo {
        for _ in 0..2 {
            assert_eq!(stage.control.hung(), None);
            stage.period(Until::Offered);
            offers.push(Offer::Lost(Silence::Missed));
        }
        assert_eq!(stage.control.hung(), Generation::new(1));
    }

    assert_eq!(stage.control.detach(), Generation::new(1));
    let ends_by_itself = matches!(ending, Ending::AbortsHalfway | Ending::ExitsHalfway);
    if ends_by_itself {
        worker.wait_until_it_is_dead();
        assert!(stage.is_half_written(1, 3));
    } else {
        worker.end();
    }
    stage.period(Until::Offered);
    offers.push(Offer::Lost(Silence::NoWorker));
    let (gone, book, status) = worker.reap();
    match ending {
        Ending::AbortsHalfway => assert_eq!(status.signal(), Some(6)),
        Ending::ExitsHalfway => assert_eq!(status.code(), Some(3)),
        _ => assert_eq!(status.signal(), Some(9)),
    }
    let written = book.notes.len();
    // The last note may be missing if it was killed right after its answer.
    assert!(written == 3 || written == 2 && ending == Ending::KilledWhileIdle);
    assert!(stage.control.reclaim(gone));

    let mut successor = stage.attach(&[]);
    for _ in 0..3 {
        stage.period(Until::Answered);
        offers.push(Offer::Answered(2));
    }
    stage.close(&offers);
    successor.end();
    successor.reap();
}

#[test]
fn a_take_survives_a_worker_that_is_killed_while_idle() {
    survive(Ending::KilledWhileIdle);
}

#[test]
fn a_take_survives_a_worker_that_is_killed_with_a_period() {
    survive(Ending::KilledWithAPeriod);
}

#[test]
fn a_take_survives_a_worker_that_aborts_halfway_through_a_block() {
    survive(Ending::AbortsHalfway);
}

#[test]
fn a_take_survives_a_worker_that_exits_halfway_through_a_block() {
    survive(Ending::ExitsHalfway);
}

#[test]
fn a_take_survives_a_worker_that_hangs_until_the_rule_has_it_killed() {
    survive(Ending::HangsUntilTheRuleSaysSo);
}

#[test]
fn a_slot_of_a_dead_process_waits_for_the_proof() {
    for mode in MODES {
        let mut stage = Stage::new(mode);
        let mut dead = Vec::new();
        let mut offers = Vec::new();
        for _ in 0..2 {
            let mut worker = stage.attach(&[(0, Fate::Hangs)]);
            stage.period(Until::Taken);
            offers.push(Offer::Lost(Silence::Missed));
            stage.control.detach();
            worker.end();
            worker.wait_until_it_is_dead();
            dead.push(worker);
        }
        // Both are dead, and nobody has let go of them.
        let mut third = stage.attach(&[]);
        for _ in 0..10 {
            stage.period(Until::Offered);
            offers.push(Offer::Lost(Silence::NoSlot));
        }
        for (reaped, worker) in (1..).zip(dead) {
            let (gone, _, _) = worker.reap();
            assert!(stage.control.reclaim(gone));
            stage.period(Until::Answered);
            offers.push(Offer::Answered(3));
            assert_eq!(stage.control.counters().reclaimed, reaped);
        }
        stage.close(&offers);
        third.end();
        third.reap();
    }
}

fn wait_until_ready(worker: &WorkerProcess) {
    // That is the first thing it says, and everything it says is as long.
    let mut said = [0; 56];
    worker.line().read_exact(&mut said).expect("it gets ready");
}

#[test]
fn the_proof_comes_only_when_the_process_is_gone() {
    // Nobody can see when the question has arrived. If it ended the worker, one
    // round could be over before that.
    for _ in 0..4 {
        ask_for_the_proof_of_a_living_worker();
    }
}

fn ask_for_the_proof_of_a_living_worker() {
    let mut stage = Stage::new(Mode::OnePeriodLater);
    let (enlistment, worker) = stage.start_bare(&[(0, Fate::Ends)]);
    wait_until_ready(&worker);
    let attached = stage.control.attach(&enlistment);
    attached.expect("the generation is new");

    // The worker lives until it is given a period, and somebody asks for the
    // proof before that.
    let asks = Arc::new(AtomicBool::new(false));
    let proof = {
        let asks = Arc::clone(&asks);
        thread::spawn(move || {
            asks.store(true, Ordering::SeqCst);
            worker.reap().expect("it is a child of this process")
        })
    };
    while !asks.load(Ordering::SeqCst) {
        thread::yield_now();
    }
    // Another worker starts and ends meanwhile. That is time enough for the
    // question to do its harm in nearly every round.
    let (_, mut other) = stage.start_bare(&[]);
    wait_until_ready(&other);
    other.kill().expect("it is a child of this process");
    other.reap().expect("it is a child of this process");
    assert!(!proof.is_finished());

    stage.period(Until::Offered);
    let (gone, status) = proof.join().expect("the process was gone");
    assert_eq!(status.code(), Some(3));
    assert!(stage.control.reclaim(gone));
}

#[test]
fn without_word_of_the_end_there_is_no_proof() {
    // A program can be started with the signal that reports the end of a child
    // ignored. Then the system forgets a child as soon as it ends.
    // Bash hands that on to the program that takes its place. Other shells keep
    // this one signal for themselves.
    let mut shell = Command::new("bash");
    shell.args(["-c", r#"trap '' CHLD; exec "$0" "$1""#]);
    let ended = shell.args([PROGRAM, LOSES]).output();
    let ended = ended.expect("a shell can be started");
    let printed = String::from_utf8_lossy(&ended.stdout);
    assert_eq!(printed, "the worker is dead, and there is no proof\n");
}

#[test]
fn a_worker_goes_on_when_its_starter_speaks() {
    let mut stage = Stage::new(Mode::SamePeriod { budget_percent: 50 });
    let (enlistment, mut worker) = stage.start_bare(&[]);
    // The line does not hold as much, so this ends only if the worker reads it.
    let spoken = worker.line().write_all(&[1; 1 << 20]);
    spoken.expect("the worker lives");
    wait_until_ready(&worker);
    let attached = stage.control.attach(&enlistment);
    attached.expect("the generation is new");
    stage.period(Until::Answered);
    stage.close(&[Offer::Answered(1)]);
    worker.kill().expect("it is a child of this process");
    worker.reap().expect("it is a child of this process");
}

#[test]
fn a_worker_ends_with_its_line_whatever_the_effect_does() {
    let mut stage = Stage::new(Mode::OnePeriodLater);
    let idle = stage.attach(&[]);
    let hangs = stage.attach(&[(0, Fate::Hangs)]);
    stage.period(Until::Taken);
    for worker in [idle, hangs] {
        worker.hang_up();
        let (gone, _, status) = worker.reap();
        // It aborts. An orderly end could wait for the effect.
        assert_eq!(status.signal(), Some(6));
        assert!(stage.control.reclaim(gone));
    }
}

#[test]
fn a_hung_process_is_not_waited_for() {
    for mode in MODES {
        let mut stage = Stage::new(mode);
        let mut worker = stage.attach(&[(0, Fate::Hangs)]);
        stage.period(Until::Taken);
        stage.close(&[Offer::Lost(Silence::Missed)]);
        assert!(!worker.has_ended());
        worker.end();
        worker.reap();
    }
}

#[test]
fn a_worker_plays_after_a_noisy_one_wrote_over_everything() {
    for mode in MODES {
        let mut stage = Stage::new(mode);
        let (enlistment, mut order) = stage.order(&[]);
        order.scribbles = true;
        let header = |stage: &Stage| -> Vec<u64> {
            let words = stage.region.words();
            words[..6].iter().map(Word::load).collect()
        };
        let before = header(&stage);
        let mut noisy = stage.attach_by(&enlistment, &order);
        while header(&stage)
            .iter()
            .zip(&before)
            .any(|(now, then)| now == then)
        {
            thread::yield_now();
        }
        stage.control.detach();
        noisy.end();
        let (gone, _, _) = noisy.reap();
        assert!(stage.control.reclaim(gone));

        let mut worker = stage.attach(&[]);
        for _ in 0..3 {
            stage.period(Until::Answered);
        }
        stage.close(&[Offer::Answered(2); 3]);
        worker.end();
        worker.reap();
    }
}

/// Starts a worker after something was changed, and returns what it says when
/// it gives up.
fn refusal(change: impl FnOnce(&mut Order, &Mapping)) -> String {
    let mut stage = Stage::new(MODES[0]);
    let (enlistment, mut order) = stage.order(&[]);
    change(&mut order, &stage.region);
    let (mut said, error) = std::io::pipe().expect("a pipe can be made");
    let mut command = order.tell(that_may_abort(PROGRAM));
    command.stderr(error);
    let mut worker = stage.start(command, &enlistment, &order);
    while !worker.has_ended() {
        assert!(!worker.is_ready(), "it attaches");
        thread::yield_now();
    }
    let (_, _, status) = worker.reap();
    assert_eq!(status.code(), Some(1));
    let mut text = String::new();
    said.read_to_string(&mut text).expect("it is text");
    text
}

#[test]
fn a_worker_does_not_attach_to_a_foreign_region() {
    let unprepared = refusal(|_, region| region.words()[0].store(0));
    assert_eq!(unprepared, "the region was not prepared\n");
    let version = refusal(|_, region| region.words()[1].store(2));
    assert_eq!(version, "the region has layout version 2, not 1\n");
    // As many samples, but in other channels.
    let channels = refusal(|order, _| order.dimensions = [OUTPUTS, INPUTS, 2, FRAMES]);
    assert_eq!(channels, "the region has other dimensions\n");
    let slots = refusal(|order, _| order.dimensions = [INPUTS, OUTPUTS, 3, FRAMES]);
    assert_eq!(slots, "the file does not have the size of the region\n");
    let shorter = refusal(|order, _| order.dimensions = [INPUTS, OUTPUTS, 2, FRAMES / 2]);
    assert_eq!(shorter, "the file does not have the size of the region\n");
}

#[test]
fn no_worker_outlives_its_starter() {
    let mut command = that_may_abort(PROGRAM);
    command.arg(STARTER);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut starter = command.spawn().expect("it can start");
    let mut says = BufReader::new(starter.stdout.take().expect("it is a pipe"));
    let mut line = String::new();
    says.read_line(&mut line).expect("it is text");
    assert_eq!(line, "one worker is idle and one hangs\n");
    starter.kill().expect("it is a child of this process");
    starter.wait().expect("it is a child of this process");

    // Both workers have inherited this pipe. It ends with the last process that
    // has it, so if one of them lived on, this test would not end.
    let mut errors = starter.stderr.take().expect("it is a pipe");
    let mut text = String::new();
    errors.read_to_string(&mut text).expect("it is text");
    assert_eq!(text, "");
}
