use librecompose_audio_handoff::{Given, Region, Worker};
use librecompose_project_core::Rational;

use crate::plan::Voices;
use crate::{
    DeviceFrame, EventKind, FrameMap, PrepareError, Prepared, ProjectFrame, Recipient, SourceFrame,
};

/// Saved state of the controlled processor. Alignment sums the intrinsic-delay
/// branch and the once-compensated branch into output 0. Output 1 is silent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessorState {
    pub gain: i16,
    pub align_branches: bool,
}

impl Default for ProcessorState {
    fn default() -> Self {
        Self {
            gain: 1,
            align_branches: false,
        }
    }
}

/// Controlled processor state observed outside a held period.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Readback {
    pub processed_slices: usize,
    pub held_keys: usize,
    pub sustained_channels: usize,
    /// Markers delivered to each recipient, including cleanup markers.
    pub delivered_events: [usize; 2],
    /// Source frames delivered to each recipient as clip ranges.
    pub delivered_clip_frames: [u64; 2],
    pub state: ProcessorState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProcessError {
    PeriodSize,
    FrameMapping,
    Processor { slice: usize },
}

/// The taken period, dispatch result, and whether A2a accepted its completion.
/// A completed processor error is played silence if A2a accepts it in time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Completed {
    pub given: Given,
    pub status: Result<(), ProcessError>,
    pub returned: bool,
}

/// A bounded diagnostic record. Clip and event offsets are local to the
/// preceding block or reset. Device and project positions can diverge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Trace {
    Block {
        device: DeviceFrame,
        project: ProjectFrame,
        frames: usize,
        quarter: Rational,
        tempo_qpm: u32,
        meter: (u8, u8),
    },
    Event {
        recipient: Recipient,
        offset: usize,
        kind: EventKind,
    },
    Clip {
        source: u128,
        recipient: Recipient,
        offset: usize,
        source_start: SourceFrame,
        frames: usize,
    },
    Gap {
        from: DeviceFrame,
        to: DeviceFrame,
    },
    Reset {
        device: DeviceFrame,
        stopped: bool,
    },
}

#[derive(Debug)]
struct Delay {
    samples: Vec<f32>,
    next: usize,
    valid: usize,
}

impl Delay {
    fn new(frames: usize) -> Self {
        Self {
            samples: vec![0.0; frames],
            next: 0,
            valid: 0,
        }
    }

    fn reset(&mut self) {
        self.next = 0;
        self.valid = 0;
    }

    fn push(&mut self, input: f32) -> f32 {
        if self.samples.is_empty() {
            return input;
        }
        let output = if self.valid == self.samples.len() {
            self.samples[self.next]
        } else {
            self.valid += 1;
            0.0
        };
        self.samples[self.next] = input;
        self.next += 1;
        if self.next == self.samples.len() {
            self.next = 0;
        }
        output
    }
}

/// Fixed A3 coordinates, or a stopped score that has yet to take a period.
pub(crate) enum StartOrigin {
    Fixed(FrameMap),
    FirstTake { provisional: DeviceFrame },
}

/// Linear consumer of one prepared plan. Construction and destruction belong
/// outside held work. The real A2a Worker owns the exchange; this executor
/// owns its scratch, both delay branches, and diagnostic storage.
#[derive(Debug)]
pub struct Executor {
    prepared: Prepared,
    mapping: FrameMap,
    awaiting_origin: bool,
    begin: DeviceFrame,
    end: DeviceFrame,
    stop: Option<DeviceFrame>,
    stopped: bool,
    expected: Option<DeviceFrame>,
    input: [Vec<f32>; 2],
    output: [Vec<f32>; 2],
    processor: ControlledProcessor,
    failed_slice: Option<usize>,
    last_reset: Option<DeviceFrame>,
}

impl Executor {
    /// Allocates processing buffers and checks that the whole prepared
    /// projection fits in the mapped device interval before activation.
    pub fn new(
        prepared: Prepared,
        mapping: FrameMap,
        state: ProcessorState,
    ) -> Result<Self, PrepareError> {
        Self::with_origin(prepared, StartOrigin::Fixed(mapping), state)
    }

    pub(crate) fn with_origin(
        prepared: Prepared,
        origin: StartOrigin,
        state: ProcessorState,
    ) -> Result<Self, PrepareError> {
        let (mapping, awaiting_origin) = match origin {
            StartOrigin::Fixed(mapping) => (mapping, false),
            StartOrigin::FirstTake { provisional } => {
                if prepared.plan.start != ProjectFrame(0) {
                    return Err(PrepareError::FrameMapping);
                }
                (
                    FrameMap {
                        device: provisional,
                        project: ProjectFrame(0),
                    },
                    true,
                )
            }
        };
        let start = mapping
            .to_device(prepared.plan.start)
            .ok_or(PrepareError::FrameMapping)?;
        let end = mapping
            .to_device(prepared.plan.end)
            // The provisional interval admits stop requests. The taken
            // period may start earlier, so only its mapping must fully fit.
            .or(awaiting_origin.then_some(DeviceFrame(u64::MAX)))
            .ok_or(PrepareError::FrameMapping)?;
        let capacity = prepared.plan.config.period_capacity;
        let latency = prepared.plan.descriptor.latency;
        let trace_capacity = prepared.plan.config.trace_capacity;
        let input = std::array::from_fn(|_| vec![0.0; capacity]);
        let output = std::array::from_fn(|_| vec![0.0; capacity]);
        let processor = ControlledProcessor::new(state, latency, trace_capacity);
        Ok(Self {
            prepared,
            mapping,
            awaiting_origin,
            begin: start,
            end,
            stop: None,
            stopped: false,
            expected: None,
            input,
            output,
            processor,
            failed_slice: None,
            last_reset: None,
        })
    }

    /// Arms a fault in one zero-based slice of the next accepted period.
    pub fn fail_on_slice(&mut self, slice: usize) {
        self.failed_slice = Some(slice);
    }

    /// Accepts one stop request within the prepared range. It takes effect
    /// before the sample at `at`, or at the first given frame after a gap.
    pub fn request_stop(&mut self, at: DeviceFrame) -> bool {
        if self.stopped
            || self.stop.is_some()
            || at < self.expected.unwrap_or(self.begin)
            || at > self.end
        {
            return false;
        }
        self.stop = Some(at);
        true
    }

    /// Quiescent control can retire a processor and explicitly release its
    /// remaining state at the given device position.
    pub fn stop_now(&mut self, at: DeviceFrame) -> bool {
        if self.stopped || at < self.expected.unwrap_or(self.begin) {
            return false;
        }
        self.reset(at, true);
        true
    }

    pub(crate) fn release_on_return(&mut self) {
        self.stop_now(self.expected.unwrap_or(self.begin));
    }

    /// Borrows the current diagnostic trace outside the held period.
    pub fn trace(&self) -> &[Trace] {
        &self.processor.trace
    }

    /// Reuses the trace buffer for a new observation, including its drop count.
    pub fn clear_trace(&mut self) {
        self.processor.trace.clear();
        self.processor.dropped_trace = 0;
    }

    /// Diagnostic entries beyond the prepared trace budget.
    pub fn dropped_trace(&self) -> usize {
        self.processor.dropped_trace
    }

    /// Graph latency only, in frames at the negotiated rate.
    pub fn latency(&self) -> usize {
        self.prepared.plan.descriptor.latency
    }

    /// Controlled processor values including current voice and sustain counts.
    pub fn readback(&self) -> Readback {
        self.processor.readback()
    }

    /// Polls once and completes exactly once after a successful take.
    /// Full outputs are published only after all slices succeed. The worker's
    /// completion zeros every unwritten channel on a modeled processing error.
    pub fn run<R: Region>(&mut self, worker: &mut Worker<R>) -> Option<Completed> {
        let given = worker.take()?;
        let fault = self.failed_slice.take();
        let status = self.process(worker, given, fault);
        if status.is_ok() {
            for (channel, samples) in self.output.iter().enumerate() {
                worker.output(channel, &samples[..given.frames]);
            }
        }
        let returned = worker.complete();
        Some(Completed {
            given,
            status,
            returned,
        })
    }

    fn process<R: Region>(
        &mut self,
        worker: &Worker<R>,
        given: Given,
        fault: Option<usize>,
    ) -> Result<(), ProcessError> {
        let first = DeviceFrame(given.first);
        // Only a successful take reaches this point. Detached, expired and
        // never-taken periods do not spend the new score's time.
        if std::mem::take(&mut self.awaiting_origin) && !self.stopped {
            let mapping = FrameMap {
                device: first,
                project: ProjectFrame(0),
            };
            let Some(end) = mapping.to_device(self.prepared.plan.end) else {
                self.reset(first, true);
                return Err(ProcessError::FrameMapping);
            };
            self.mapping = mapping;
            self.begin = first;
            self.end = end;
        }
        let end = DeviceFrame(
            given
                .first
                .checked_add(given.frames as u64)
                .ok_or(ProcessError::FrameMapping)?,
        );
        if let Some(expected) = self.expected
            && first < expected
        {
            self.reset(expected, false);
            return Err(ProcessError::FrameMapping);
        }
        self.expected = Some(end);
        if given.passed_by > 0 {
            self.processor.record(Trace::Gap {
                from: DeviceFrame(given.first - given.passed_by),
                to: first,
            });
        }
        if given.frames == 0 || given.frames > self.prepared.plan.config.period_capacity {
            self.reset_failed_offer(first, end);
            return Err(ProcessError::PeriodSize);
        }
        for (channel, samples) in self.input.iter_mut().enumerate() {
            worker.input(channel, &mut samples[..given.frames]);
            self.output[channel][..given.frames].fill(0.0);
        }

        let finish = self.finish();
        if given.passed_by > 0 && first < finish {
            self.reset(first, false);
        }

        let mut device = first.max(self.begin);
        let limit = end.min(finish);
        let mut slice = 0;
        while !self.stopped && device < limit {
            match self.slice(device, limit, first, fault.filter(|fault| *fault == slice)) {
                Ok(next) => device = next,
                Err(error) => {
                    self.reset_failed_offer(device, end);
                    return Err(error);
                }
            }
            slice += 1;
        }
        if let Some(at) = self.terminal_position(first, end) {
            self.reset(at, true);
        }
        Ok(())
    }

    fn slice(
        &mut self,
        device: DeviceFrame,
        limit: DeviceFrame,
        first: DeviceFrame,
        fault: Option<usize>,
    ) -> Result<DeviceFrame, ProcessError> {
        let at = self
            .mapping
            .to_project(device)
            .ok_or(ProcessError::FrameMapping)?;
        let contexts = &self.prepared.plan.contexts;
        let index = contexts.partition_point(|context| context.at <= at) - 1;
        let context = contexts[index];
        let next_cut = contexts
            .get(index + 1)
            .and_then(|next| self.mapping.to_device(next.at))
            .unwrap_or(self.end);
        let frames = (limit.min(next_cut).0 - device.0)
            .min(self.prepared.plan.config.capacity as u64) as usize;
        let to = ProjectFrame(at.0 + frames as i64);

        if context.jump && context.at == at && self.last_reset != Some(device) {
            self.reset(device, false);
        }
        let playhead = Playhead {
            device,
            project: context.playhead_at(at).ok_or(ProcessError::FrameMapping)?,
            frames,
            quarter: context
                .quarter_at(at, self.prepared.plan.descriptor.rate)
                .ok_or(ProcessError::FrameMapping)?,
            tempo_qpm: context.tempo_qpm,
            meter: context.meter,
        };
        self.processor.begin_slice(playhead, fault)?;
        self.dispatch(at, to);
        let skip = (device.0 - first.0) as usize;
        self.processor
            .render(&self.input, &mut self.output, skip..skip + frames);
        Ok(DeviceFrame(device.0 + frames as u64))
    }

    fn dispatch(&mut self, from: ProjectFrame, to: ProjectFrame) {
        let events = &self.prepared.plan.events;
        let begin = events.partition_point(|event| event.at < from);
        let end = events.partition_point(|event| event.at < to);
        let mut events = &events[begin..end];
        let mut clips = self.prepared.clips.each_ref().map(|clips| {
            let begin = clips.partition_point(|clip| clip.end().is_some_and(|end| end <= from));
            let end = clips.partition_point(|clip| clip.at < to);
            &clips[begin..end]
        });

        loop {
            let next_clip = clips
                .iter()
                .enumerate()
                .filter_map(|(target, clips)| Some((clips.first()?.at.max(from), target)))
                .min();
            if let Some((event, rest)) = events.split_first()
                && next_clip.is_none_or(|(start, _)| event.at <= start)
            {
                self.processor
                    .event(event.recipient, (event.at.0 - from.0) as usize, event.kind);
                events = rest;
                continue;
            }
            let Some((start, target)) = next_clip else {
                break;
            };
            let clip = clips[target][0];
            clips[target] = &clips[target][1..];
            let finish = clip.end().unwrap_or(to).min(to);
            self.processor.clip(
                clip.source,
                clip.target,
                (start.0 - from.0) as usize,
                SourceFrame(clip.source_start.0 + (start.0 - clip.at.0) as u64),
                (finish.0 - start.0) as usize,
            );
        }
    }

    fn reset_failed_offer(&mut self, at: DeviceFrame, end: DeviceFrame) {
        let terminal = self.terminal_position(at, end);
        self.reset(terminal.unwrap_or(at), terminal.is_some());
    }

    fn finish(&self) -> DeviceFrame {
        self.stop.map_or(self.end, |stop| stop.min(self.end))
    }

    fn terminal_position(&self, first: DeviceFrame, end: DeviceFrame) -> Option<DeviceFrame> {
        let finish = self.finish();
        // Samples and ordinary events exclude the end. A separate reset closes
        // the passage even when no later offer arrives.
        (finish <= end).then_some(finish.max(first))
    }

    fn reset(&mut self, device: DeviceFrame, stopped: bool) {
        if self.stopped {
            return;
        }
        self.processor.reset(device, stopped);
        self.stopped = stopped;
        self.last_reset = Some(device);
    }
}

struct Playhead {
    device: DeviceFrame,
    project: ProjectFrame,
    frames: usize,
    quarter: Rational,
    tempo_qpm: u32,
    meter: (u8, u8),
}

#[derive(Debug)]
struct ControlledProcessor {
    delay: [Delay; 2],
    voices: Voices,
    state: ProcessorState,
    processed_slices: usize,
    delivered_events: [usize; 2],
    delivered_clip_frames: [u64; 2],
    trace: Vec<Trace>,
    trace_capacity: usize,
    dropped_trace: usize,
}

impl ControlledProcessor {
    fn new(state: ProcessorState, latency: usize, trace_capacity: usize) -> Self {
        Self {
            delay: std::array::from_fn(|_| Delay::new(latency)),
            voices: Voices::default(),
            state,
            processed_slices: 0,
            delivered_events: [0; 2],
            delivered_clip_frames: [0; 2],
            trace: Vec::with_capacity(trace_capacity),
            trace_capacity,
            dropped_trace: 0,
        }
    }

    fn readback(&self) -> Readback {
        Readback {
            processed_slices: self.processed_slices,
            held_keys: self.voices.held(),
            sustained_channels: self.voices.sustained(),
            delivered_events: self.delivered_events,
            delivered_clip_frames: self.delivered_clip_frames,
            state: self.state,
        }
    }

    fn begin_slice(&mut self, head: Playhead, fault: Option<usize>) -> Result<(), ProcessError> {
        self.record(Trace::Block {
            device: head.device,
            project: head.project,
            frames: head.frames,
            quarter: head.quarter,
            tempo_qpm: head.tempo_qpm,
            meter: head.meter,
        });
        if let Some(slice) = fault {
            return Err(ProcessError::Processor { slice });
        }
        Ok(())
    }

    fn event(&mut self, recipient: Recipient, offset: usize, kind: EventKind) {
        self.voices.apply(recipient, kind);
        let count = &mut self.delivered_events[recipient as usize];
        *count = count.saturating_add(1);
        self.record(Trace::Event {
            recipient,
            offset,
            kind,
        });
    }

    fn clip(
        &mut self,
        source: u128,
        recipient: Recipient,
        offset: usize,
        source_start: SourceFrame,
        frames: usize,
    ) {
        let count = &mut self.delivered_clip_frames[recipient as usize];
        *count = count.saturating_add(frames as u64);
        self.record(Trace::Clip {
            source,
            recipient,
            offset,
            source_start,
            frames,
        });
    }

    fn render(
        &mut self,
        input: &[Vec<f32>; 2],
        output: &mut [Vec<f32>; 2],
        frames: std::ops::Range<usize>,
    ) {
        let gain = f32::from(self.state.gain);
        for frame in frames {
            let left = self.delay[0].push(input[0][frame] * gain);
            let right = self.delay[1].push(input[1][frame] * gain);
            if self.state.align_branches {
                output[0][frame] = left + right;
            } else {
                output[0][frame] = left;
                output[1][frame] = right;
            }
        }
        self.processed_slices = self.processed_slices.saturating_add(1);
    }

    fn reset(&mut self, device: DeviceFrame, stopped: bool) {
        self.record(Trace::Reset { device, stopped });
        for recipient in Recipient::ALL {
            let target = recipient as usize;
            for (channel, mut keys) in self.voices.keys[target].into_iter().enumerate() {
                while keys != 0 {
                    let key = keys.trailing_zeros() as u8;
                    keys &= keys - 1;
                    self.event(
                        recipient,
                        0,
                        EventKind::Release {
                            channel: channel as u8,
                            key,
                        },
                    );
                }
            }
            let mut sustain = self.voices.sustain[target];
            while sustain != 0 {
                let channel = sustain.trailing_zeros() as u8;
                sustain &= sustain - 1;
                self.event(recipient, 0, EventKind::Sustain { channel, on: false });
            }
            if stopped {
                self.event(recipient, 0, EventKind::Stop);
            }
        }
        for delay in &mut self.delay {
            delay.reset();
        }
    }

    fn record(&mut self, event: Trace) {
        if self.trace.len() < self.trace_capacity {
            self.trace.push(event);
        } else {
            self.dropped_trace = self.dropped_trace.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use librecompose_audio_handoff::{Mode, Polling, Report, Setup, SharedRegion};

    use super::*;
    use crate::fixtures::first_plan;

    #[test]
    fn terminal_completion_resets_both_delay_cursors_and_valid_counts() {
        let mut plan = first_plan();
        plan.descriptor.latency = 16;
        let setup = Setup {
            epoch: plan.descriptor.epoch,
            rate: plan.descriptor.rate,
            inputs: 2,
            outputs: 2,
            queue_frames: 512,
            slots: 2,
            slot_frames: 128,
            mode: Mode::OnePeriodLater,
            lease: 512,
            hang_limit: 512,
        };
        let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
        let mut handoff = setup.prepare(region, Polling::new()).unwrap();
        let enlistment = handoff.control.enlist().unwrap();
        let mut worker = handoff.control.open_worker(&enlistment).unwrap();
        handoff.control.attach(&enlistment).unwrap();

        let mut executor = Executor::new(
            Prepared::new(plan).unwrap(),
            FrameMap {
                device: DeviceFrame(1000),
                project: ProjectFrame(1000),
            },
            ProcessorState::default(),
        )
        .unwrap();
        assert!(executor.request_stop(DeviceFrame(1256)));
        let mut offer = |executor: &mut Executor, first, frames| {
            let mut left = [f32::NAN; 128];
            let mut right = left;
            assert!(matches!(
                handoff.callback.period(
                    first,
                    frames,
                    &[&[0.25; 128][..frames], &[0.5; 128][..frames]],
                    &mut [&mut left[..frames], &mut right[..frames]],
                ),
                Report::Period(_)
            ));
            let done = executor.run(&mut worker).unwrap();
            assert_eq!((done.status, done.returned), (Ok(()), true));
        };
        // Feed 255 frames in total so the unreset indexes would be 15.
        offer(&mut executor, 1001, 127);
        for delay in &executor.processor.delay {
            assert_eq!((delay.valid, delay.next), (16, 15));
            assert!(delay.samples.iter().all(|sample| *sample > 0.0));
        }
        offer(&mut executor, 1128, 128);
        for delay in &executor.processor.delay {
            assert_eq!((delay.valid, delay.next), (0, 0));
        }
    }

    struct DeferredProbe {
        handoff: librecompose_audio_handoff::Handoff<Arc<SharedRegion>, Polling>,
        worker: Worker<Arc<SharedRegion>>,
        executor: Executor,
    }

    impl DeferredProbe {
        fn new(provisional: u64, length: i64) -> Self {
            let mut plan = first_plan();
            plan.start = ProjectFrame(0);
            plan.end = ProjectFrame(length);
            plan.contexts.truncate(1);
            let context = &mut plan.contexts[0];
            context.at = plan.start;
            context.project = plan.start;
            context.quarter = Rational::new(0, 1).unwrap();
            plan.clips.clear();
            plan.events = vec![crate::Event {
                at: plan.start,
                recipient: Recipient::First,
                kind: EventKind::Attack {
                    channel: 0,
                    key: 65,
                },
            }];
            let setup = Setup {
                epoch: plan.descriptor.epoch,
                rate: plan.descriptor.rate,
                inputs: 2,
                outputs: 2,
                queue_frames: 512,
                slots: 2,
                slot_frames: 128,
                mode: Mode::OnePeriodLater,
                lease: 512,
                hang_limit: 512,
            };
            let region = Arc::new(SharedRegion::new(setup.layout().unwrap()));
            let mut handoff = setup.prepare(region, Polling::new()).unwrap();
            let enlistment = handoff.control.enlist().unwrap();
            let worker = handoff.control.open_worker(&enlistment).unwrap();
            handoff.control.attach(&enlistment).unwrap();
            let executor = Executor::with_origin(
                Prepared::new(plan).unwrap(),
                StartOrigin::FirstTake {
                    provisional: DeviceFrame(provisional),
                },
                ProcessorState::default(),
            )
            .unwrap();
            Self {
                handoff,
                worker,
                executor,
            }
        }

        fn period(&mut self, device: u64, frames: usize) -> Completed {
            let mut left = [0.0; 128];
            let mut right = left;
            let input = &[1.0; 128][..frames];
            assert!(matches!(
                self.handoff.callback.period(
                    device,
                    frames,
                    &[input; 2],
                    &mut [&mut left[..frames], &mut right[..frames]],
                ),
                Report::Period(_)
            ));
            let completed = self.executor.run(&mut self.worker).unwrap();
            assert!(completed.returned);
            completed
        }
    }

    #[test]
    fn first_take_before_provisional_origin_cannot_extend_past_the_score_end() {
        let mut probe = DeferredProbe::new(128, 64);
        // Model the callback publishing its end before observing attachment.
        // 160 was valid when requested, but the actual score ends at 128.
        assert!(probe.executor.request_stop(DeviceFrame(160)));
        assert_eq!(probe.period(64, 128).status, Ok(()));
        assert!(matches!(
            probe.executor.trace(),
            [
                Trace::Block {
                    device: DeviceFrame(64),
                    project: ProjectFrame(0),
                    frames: 64,
                    ..
                },
                Trace::Event {
                    kind: EventKind::Attack {
                        channel: 0,
                        key: 65
                    },
                    ..
                },
                Trace::Reset {
                    device: DeviceFrame(128),
                    stopped: true
                },
                Trace::Event {
                    kind: EventKind::Release {
                        channel: 0,
                        key: 65
                    },
                    ..
                },
                Trace::Event {
                    recipient: Recipient::First,
                    kind: EventKind::Stop,
                    ..
                },
                Trace::Event {
                    recipient: Recipient::Second,
                    kind: EventKind::Stop,
                    ..
                },
            ]
        ));
        probe.executor.clear_trace();
        assert_eq!(probe.period(192, 128).status, Ok(()));
        assert!(probe.executor.trace().is_empty());
    }

    #[test]
    fn processor_failure_after_taking_the_origin_does_not_restart_the_score() {
        let mut probe = DeferredProbe::new(0, 192);
        probe.executor.fail_on_slice(0);
        assert_eq!(
            probe.period(64, 64).status,
            Err(ProcessError::Processor { slice: 0 })
        );
        assert!(!probe.executor.trace().iter().any(|entry| matches!(
            entry,
            Trace::Event {
                kind: EventKind::Attack { .. },
                ..
            }
        )));
        probe.executor.clear_trace();
        assert_eq!(probe.period(128, 64).status, Ok(()));
        assert!(matches!(
            probe.executor.trace(),
            [Trace::Block {
                device: DeviceFrame(128),
                project: ProjectFrame(64),
                frames: 64,
                ..
            },]
        ));
    }
}
