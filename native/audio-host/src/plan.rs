use librecompose_audio_handoff::Epoch;
use librecompose_project_core::Rational;

/// In-process prepared-data version. It does not version the A2a shared region.
pub const VERSION: u16 = 1;

const MAX_FRAMES: usize = 65_536;
const MAX_ENTRIES: usize = 262_144;
const MAX_TRACE: usize = 1_048_576;
const MAX_RATE: u32 = 768_000;
pub(crate) const CHANNELS: usize = 16;

/// A frame in one monotonic device epoch.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DeviceFrame(pub u64);

/// A signed frame on the prepared project timeline, with preroll before zero.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProjectFrame(pub i64);

/// An unsigned frame within one immutable source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceFrame(pub u64);

/// Anchors the device counter to the plan's linear frame axis. Navigation
/// changes the playhead separately without moving either axis backwards.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameMap {
    pub device: DeviceFrame,
    pub project: ProjectFrame,
}

impl FrameMap {
    /// Converts an absolute device frame using signed checked wide arithmetic.
    pub fn to_project(self, device: DeviceFrame) -> Option<ProjectFrame> {
        let frame = i128::from(device.0) - i128::from(self.device.0) + i128::from(self.project.0);
        Some(ProjectFrame(i64::try_from(frame).ok()?))
    }

    /// Converts a project frame on the prepared linear axis to the device.
    pub fn to_device(self, project: ProjectFrame) -> Option<DeviceFrame> {
        let frame = i128::from(project.0) - i128::from(self.project.0) + i128::from(self.device.0);
        Some(DeviceFrame(u64::try_from(frame).ok()?))
    }
}

/// Identities acknowledged together before the executor can run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Descriptor {
    pub version: u16,
    pub project: u128,
    pub session: u128,
    pub revision: u64,
    pub epoch: Epoch,
    pub rate: u32,
    pub plan: u64,
    pub graph_revision: u64,
    pub audio_revision: u64,
    pub targets: [Target; 2],
    /// The graph latency in frames at the negotiated rate.
    pub latency: usize,
    pub sources: Vec<Source>,
}

/// Stable processor identity and its bus. The controlled adapter supports bus 0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Target {
    pub id: u32,
    pub bus: u8,
}

/// Metadata for an immutable source; the fixture supports the negotiated rate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Source {
    pub id: u128,
    pub rate: u32,
    pub frames: u64,
}

/// Checked limits for one prepared executor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    /// Max frames sent to the processor at once.
    pub capacity: usize,
    /// Max input/output frames owned by one device offer.
    pub period_capacity: usize,
    /// Max routed events per processor slice including reset/stop reserve.
    pub event_capacity: usize,
    /// Entries retained before trace recording starts counting drops.
    pub trace_capacity: usize,
}

/// One precompiled context. `at` is linear; `project` is the playhead frame
/// at that point, and may jump at an explicitly marked navigation cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Context {
    pub at: ProjectFrame,
    pub project: ProjectFrame,
    pub quarter: Rational,
    pub tempo_qpm: u32,
    pub meter: (u8, u8),
    pub jump: bool,
}

impl Context {
    pub(crate) fn quarter_at(self, frame: ProjectFrame, rate: u32) -> Option<Rational> {
        let elapsed = frame.0.checked_sub(self.at.0)?;
        let frames_per_minute = u64::from(rate) * 60;
        let delta = Rational::new(elapsed, frames_per_minute).ok()?;
        let qpm = Rational::new(i64::from(self.tempo_qpm), 1).ok()?;
        self.quarter.checked_add(delta.checked_mul(qpm)?)
    }

    pub(crate) fn playhead_at(self, frame: ProjectFrame) -> Option<ProjectFrame> {
        Some(ProjectFrame(
            self.project
                .0
                .checked_add(frame.0.checked_sub(self.at.0)?)?,
        ))
    }
}

/// The position of a recipient in the prepared processor target array.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Recipient {
    First,
    Second,
}

impl Recipient {
    pub(crate) const ALL: [Self; 2] = [Self::First, Self::Second];
}

/// One routed marker at an absolute position on the prepared linear axis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event {
    pub at: ProjectFrame,
    pub recipient: Recipient,
    pub kind: EventKind,
}

/// Silent control and event markers. Channels and keys are counted from zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventKind {
    Attack {
        channel: u8,
        key: u8,
    },
    Release {
        channel: u8,
        key: u8,
    },
    Sustain {
        channel: u8,
        on: bool,
    },
    Marker(u32),
    /// Executor-generated marker after all releases and sustain-off events.
    Stop,
}

impl EventKind {
    fn priority(self) -> u8 {
        match self {
            Self::Release { .. } => 0,
            Self::Sustain { on: false, .. } => 1,
            Self::Attack { .. } | Self::Sustain { on: true, .. } | Self::Marker(_) => 2,
            Self::Stop => 3,
        }
    }

    fn accepted(self) -> bool {
        match self {
            Self::Attack { channel, key } | Self::Release { channel, key } => {
                usize::from(channel) < CHANNELS && key < 128
            }
            Self::Sustain { channel, .. } => usize::from(channel) < CHANNELS,
            Self::Marker(_) => true,
            Self::Stop => false,
        }
    }
}

/// Contiguous source frames scheduled on the prepared linear axis.
/// This fixture dispatches clip ranges without reading or synthesizing media.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Clip {
    pub source: u128,
    pub target: Recipient,
    pub at: ProjectFrame,
    pub source_start: SourceFrame,
    pub frames: u64,
}

impl Clip {
    pub(crate) fn end(self) -> Option<ProjectFrame> {
        Some(ProjectFrame(self.at.0.checked_add_unsigned(self.frames)?))
    }
}

/// Input to preparation. Off-thread translation must reject unplaced entries,
/// supply note releases, route attacks and declare source rates explicitly.
#[derive(Clone, Debug)]
pub struct Plan {
    pub descriptor: Descriptor,
    pub config: Config,
    pub start: ProjectFrame,
    pub end: ProjectFrame,
    pub contexts: Vec<Context>,
    pub events: Vec<Event>,
    pub clips: Vec<Clip>,
}

/// Rejections before activation. In a changed document the previous
/// acknowledgment can remain visible while playback stays stopped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrepareError {
    Descriptor,
    Targets,
    Source,
    Capacity,
    Range,
    Context,
    Event,
    Clip,
    FrameMapping,
}

/// Validated immutable scheduling data. Only the executor takes ownership.
#[derive(Debug)]
pub struct Prepared {
    pub(crate) plan: Plan,
    pub(crate) clips: [Vec<Clip>; 2],
}

impl Prepared {
    /// Checks the complete descriptor and the prepared plan off the worker.
    ///
    /// The event bound is conservative across semantic cuts. At most the
    /// declared events can occur in any capacity-sized half-open window after
    /// reserving the maximum active releases and controller resets plus one
    /// stop marker per recipient. All sorting happens here.
    pub fn new(mut plan: Plan) -> Result<Self, PrepareError> {
        validate_descriptor(&plan.descriptor)?;
        validate_limits(&plan)?;
        validate_contexts(&plan)?;
        validate_events(&mut plan)?;
        let clips = validate_clips(&mut plan)?;
        Ok(Self { plan, clips })
    }

    /// Maximum offer length covered by this preparation.
    pub fn period_capacity(&self) -> usize {
        self.plan.config.period_capacity
    }

    /// The exact identities used to acknowledge this preparation.
    pub fn descriptor(&self) -> &Descriptor {
        &self.plan.descriptor
    }
}

fn validate_descriptor(descriptor: &Descriptor) -> Result<(), PrepareError> {
    if descriptor.version != VERSION
        || descriptor.project == 0
        || descriptor.session == 0
        || descriptor.plan == 0
        || !(1..=MAX_RATE).contains(&descriptor.rate)
    {
        return Err(PrepareError::Descriptor);
    }
    let [first, second] = descriptor.targets;
    if first.id == 0 || second.id == 0 || first.id == second.id || first.bus != 0 || second.bus != 0
    {
        return Err(PrepareError::Targets);
    }
    if descriptor.sources.len() > MAX_ENTRIES {
        return Err(PrepareError::Capacity);
    }
    let mut ids = std::collections::BTreeSet::new();
    if descriptor.sources.iter().any(|source| {
        source.id == 0
            || source.rate != descriptor.rate
            || source.frames == 0
            || !ids.insert(source.id)
    }) {
        return Err(PrepareError::Source);
    }
    Ok(())
}

fn validate_limits(plan: &Plan) -> Result<(), PrepareError> {
    if plan.start >= plan.end || plan.end.0.checked_sub(plan.start.0).is_none() {
        return Err(PrepareError::Range);
    }
    let config = plan.config;
    if !(1..=MAX_FRAMES).contains(&config.capacity)
        || !(1..=MAX_FRAMES).contains(&config.period_capacity)
        || !(2..=MAX_ENTRIES).contains(&config.event_capacity)
        || config.trace_capacity > MAX_TRACE
        || plan.descriptor.latency > MAX_FRAMES
        || plan.events.len() > MAX_ENTRIES
        || plan.clips.len() > MAX_ENTRIES
        || plan.contexts.len() > MAX_ENTRIES
    {
        return Err(PrepareError::Capacity);
    }
    Ok(())
}

fn validate_contexts(plan: &Plan) -> Result<(), PrepareError> {
    let contexts = &plan.contexts;
    if contexts.first().map(|context| context.at) != Some(plan.start) {
        return Err(PrepareError::Context);
    }
    for (index, context) in contexts.iter().copied().enumerate() {
        let next = contexts.get(index + 1);
        let end = next.map_or(plan.end, |next| next.at);
        if context.at >= end
            || !(1..=10_000).contains(&context.tempo_qpm)
            || context.meter.0 == 0
            || !context.meter.1.is_power_of_two()
            || context.playhead_at(end).is_none()
            || context.quarter_at(end, plan.descriptor.rate).is_none()
        {
            return Err(PrepareError::Context);
        }
        if let Some(next) = next
            && !next.jump
            && (context.playhead_at(end) != Some(next.project)
                || !quarter_anchors_agree(context, *next, plan.descriptor.rate))
        {
            return Err(PrepareError::Context);
        }
        if context_range_fits(context, end, plan.descriptor.rate).is_none() {
            return Err(PrepareError::Context);
        }
    }
    Ok(())
}

// Two independently rounded absolute anchors can differ by less than one
// frame of the previous segment. Keep the integer playhead continuous, but
// let the next context supply its exact quarter at its first sample.
fn quarter_anchors_agree(previous: Context, next: Context, rate: u32) -> bool {
    let Some(predicted) = previous.quarter_at(next.at, rate) else {
        return false;
    };
    if predicted == next.quarter {
        return true;
    }
    let frames_per_minute = u64::from(rate) * 60;
    let direction = if next.quarter < predicted { -1 } else { 1 };
    let limit = Rational::new(i64::from(previous.tempo_qpm) * direction, frames_per_minute)
        .ok()
        .and_then(|frame| predicted.checked_add(frame));
    limit.is_some_and(|limit| {
        if next.quarter < predicted {
            limit < next.quarter
        } else {
            next.quarter < limit
        }
    })
}

// Check a common-denominator representation through the whole segment.
// The unreduced signed numerator grows monotonically from start to finish;
// both extrema must fit even if a reduced endpoint happens to be small.
fn context_range_fits(context: Context, end: ProjectFrame, rate: u32) -> Option<()> {
    let step = Rational::new(i64::from(context.tempo_qpm), u64::from(rate) * 60).ok()?;
    step.denominator()
        .checked_mul(context.quarter.denominator())?;
    let elapsed = i128::from(end.0) - i128::from(context.at.0);
    let delta = elapsed
        .checked_mul(i128::from(step.numerator()))?
        .checked_mul(i128::from(context.quarter.denominator()))?;
    let start = i128::from(context.quarter.numerator()) * i128::from(step.denominator());
    i64::try_from(start).ok()?;
    i64::try_from(start.checked_add(delta)?).ok()?;
    // The per-frame delta is also an intermediate Rational in quarter_at.
    i64::try_from(elapsed.checked_mul(i128::from(step.numerator()))?).ok()?;
    Some(())
}

pub(crate) type Keys = [[u128; CHANNELS]; 2];

/// Key-down and sustain state indexed by recipient and controller channel.
#[derive(Debug, Default)]
pub(crate) struct Voices {
    pub(crate) keys: Keys,
    pub(crate) sustain: [u16; 2],
}

impl Voices {
    pub(crate) fn apply(&mut self, recipient: Recipient, kind: EventKind) {
        let index = recipient as usize;
        match kind {
            EventKind::Attack { channel, key } => {
                self.keys[index][usize::from(channel)] |= 1 << key
            }
            EventKind::Release { channel, key } => {
                self.keys[index][usize::from(channel)] &= !(1 << key);
            }
            EventKind::Sustain { channel, on: true } => self.sustain[index] |= 1 << channel,
            EventKind::Sustain { channel, on: false } => self.sustain[index] &= !(1 << channel),
            EventKind::Marker(_) | EventKind::Stop => {}
        }
    }

    pub(crate) fn held(&self) -> usize {
        self.keys
            .iter()
            .flatten()
            .map(|bits| bits.count_ones() as usize)
            .sum()
    }

    pub(crate) fn sustained(&self) -> usize {
        self.sustain
            .iter()
            .map(|bits| bits.count_ones() as usize)
            .sum()
    }
}

fn validate_events(plan: &mut Plan) -> Result<(), PrepareError> {
    if plan
        .events
        .iter()
        .any(|event| event.at < plan.start || event.at >= plan.end || !event.kind.accepted())
    {
        return Err(PrepareError::Event);
    }
    plan.events
        .sort_by_key(|event| (event.at, event.kind.priority()));
    // A real worker can miss any prefix or middle portion. Consequently a
    // release in the plan does not justify a smaller reserve: distinct
    // attacked keys and sustained channels are each counted once.
    let mut reset_reserve = Voices::default();
    let mut window_start = 0;
    let mut peak_window = 0;
    let size = plan.config.capacity.min(plan.config.period_capacity) as i64;
    for (index, event) in plan.events.iter().enumerate() {
        if matches!(
            event.kind,
            EventKind::Attack { .. } | EventKind::Sustain { on: true, .. }
        ) {
            reset_reserve.apply(event.recipient, event.kind);
        }
        while event.at.0 - plan.events[window_start].at.0 >= size {
            window_start += 1;
        }
        peak_window = peak_window.max(index - window_start + 1);
    }
    if peak_window + reset_reserve.held() + reset_reserve.sustained() + 2
        > plan.config.event_capacity
    {
        return Err(PrepareError::Capacity);
    }
    Ok(())
}

fn validate_clips(plan: &mut Plan) -> Result<[Vec<Clip>; 2], PrepareError> {
    let sources: std::collections::BTreeMap<_, _> = plan
        .descriptor
        .sources
        .iter()
        .map(|source| (source.id, source.frames))
        .collect();
    let mut placements = std::mem::take(&mut plan.clips);
    placements.sort_by_key(|clip| (clip.target, clip.at));
    let mut clips: [Vec<Clip>; 2] = Default::default();
    for clip in placements {
        let end = clip.end().ok_or(PrepareError::Clip)?;
        let source_end = clip
            .source_start
            .0
            .checked_add(clip.frames)
            .ok_or(PrepareError::Clip)?;
        let output = &mut clips[clip.target as usize];
        if clip.frames == 0
            || clip.at < plan.start
            || end > plan.end
            || sources
                .get(&clip.source)
                .is_none_or(|frames| *frames < source_end)
            || output
                .last()
                .and_then(|clip| clip.end())
                .is_some_and(|end| end > clip.at)
        {
            return Err(PrepareError::Clip);
        }
        output.push(clip);
    }
    Ok(clips)
}
