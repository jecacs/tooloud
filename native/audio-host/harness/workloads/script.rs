use std::sync::Arc;
use std::thread;

use librecompose_audio_handoff::{Generation, Gone, Handoff, Output};
use librecompose_audio_host::{Completed, DeviceFrame, Executor, ProcessError};

use super::exchange::{LocalWorker, Memory, SLOT, ScriptedClock, Steps, handoff, period};
use super::fixture::{PATTERNS, Part, Passage};

/// The only measurement seam. The observation begins before the real worker
/// takes an offer and ends after the same call has completed it.
pub struct Probe {
    pub calibrate: fn(),
    pub run: fn(&mut Executor, &mut LocalWorker) -> Option<Completed>,
}

struct Scripted {
    handoff: Handoff<Memory, ScriptedClock>,
    steps: Arc<Steps>,
    probe: Probe,
}

impl Scripted {
    fn new(probe: Probe) -> Self {
        let steps = Arc::new(Steps::default());
        let handoff = handoff(ScriptedClock::new(Arc::clone(&steps)));
        Self {
            handoff,
            steps,
            probe,
        }
    }

    fn passage(&mut self, passage: &Passage, graph: u64, gain: i16) -> Generation {
        let origin = self.handoff.control.position();
        let mut executor = passage.executor(origin, graph, gain);
        let registration = self.handoff.control.enlist().unwrap();
        let generation = registration.generation();
        let mut worker = self.handoff.control.open_worker(&registration).unwrap();
        let steps = Arc::clone(&self.steps);
        let step_base = steps.last_offer();
        let owner = thread::current().id();
        let calibrate = self.probe.calibrate;
        let run = self.probe.run;
        let work = passage.steps.clone();
        let actual_worker = thread::spawn(move || {
            assert_ne!(thread::current().id(), owner);
            calibrate();
            for (index, step) in work.into_iter().enumerate() {
                let first = step.first(origin);
                let request = step_base + index + 1;
                steps.wait_for_offer(request);
                match step.part {
                    Part::Failure => executor.fail_on_slice(1),
                    Part::Stop => assert!(executor.request_stop(DeviceFrame(first))),
                    _ => {}
                }
                let slices = executor.readback().processed_slices;
                let completed = run(&mut executor, &mut worker).expect("a real A2a offer");
                steps.observed(request);
                assert!(completed.returned);
                assert_eq!(
                    (
                        completed.given.first,
                        completed.given.frames,
                        completed.given.passed_by
                    ),
                    (first, step.frames, 0)
                );
                if step.part == Part::Failure {
                    assert_eq!(completed.status, Err(ProcessError::Processor { slice: 1 }));
                    assert_eq!(executor.readback().processed_slices, slices + 1);
                } else {
                    assert_eq!(completed.status, Ok(()));
                }
                if matches!(step.part, Part::Stop | Part::AfterStop) {
                    assert_eq!(executor.readback().processed_slices, slices);
                }
                step.check_trace(origin, &executor);
                executor.clear_trace();
            }
        });
        self.handoff.control.attach(&registration).unwrap();

        let mut output = [[f32::NAN; SLOT]; 2];
        for (index, step) in passage.steps.iter().enumerate() {
            let report = period(
                &mut self.handoff.callback,
                step.first(origin),
                step.frames,
                &mut output,
            );
            self.steps.wait_for_observation(step_base + index + 1);
            let sequence = (step_base + index) as u64;
            assert_eq!(report.sequence, sequence);
            assert_eq!(
                report.output,
                Output::Played {
                    generation,
                    sequence
                }
            );
            step.check_output(gain, &output, false);
        }
        assert_eq!(self.handoff.control.detach(), Some(generation));
        let (gone, result) = Gone::joined(registration, actual_worker);
        assert!(self.handoff.control.reclaim(gone));
        result.unwrap();
        generation
    }

    fn close(mut self) {
        self.handoff.control.close(self.handoff.callback);
    }
}

pub fn workload_patterns(probe: Probe) {
    let mut script = Scripted::new(probe);
    for (index, pattern) in PATTERNS.iter().enumerate() {
        let passage = Passage::pattern(pattern, true);
        let generation = script.passage(&passage, index as u64 + 1, 1);
        println!(
            "{}: {} completed periods including warmups and stop tail, generation {}",
            pattern.name,
            passage.steps.len(),
            generation.get()
        );
    }
    script.close();
}

pub fn fault_and_replacement(probe: Probe) {
    let mut script = Scripted::new(probe);
    let [prior, replacement] = Passage::replacement();
    let old = script.passage(&prior, 7, 1);
    let new = script.passage(&replacement, 8, 2);
    assert_ne!(old, new);
    println!(
        "controlled failure and recovery in generation {}; first accepted 600-frame graph replacement in generation {}",
        old.get(),
        new.get()
    );
    script.close();
}
