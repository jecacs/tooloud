//! Placement on the full score axis and all-phase ordering for display maps.

use std::cmp::Ordering;

use librecompose_project_core::{
    ElapsedTime, FrameProjection, OutputFrame, PerformancePosition, Rational, RecurringFrames,
    RecurringPoint, SampleRate, TempoMap,
};

use super::{Bar, CallError, frame, timing};

pub(super) struct Timing<'a> {
    tempo: &'a TempoMap,
    scale: FrameProjection,
    unscaled: bool,
}

impl<'a> Timing<'a> {
    pub(super) fn new(
        tempo: &'a TempoMap,
        rate: SampleRate,
        percent: u8,
    ) -> Result<Self, CallError> {
        let scale = Rational::new(100, u64::from(percent)).map_err(|_| timing())?;
        Ok(Self {
            tempo,
            scale: FrameProjection::new(rate, scale).map_err(|_| timing())?,
            unscaled: percent == 100,
        })
    }

    fn elapsed(&self, at: PerformancePosition) -> Result<ElapsedTime, CallError> {
        self.tempo.elapsed(at).map_err(|_| timing())
    }

    pub(super) fn output_frame(&self, at: PerformancePosition) -> Result<OutputFrame, CallError> {
        self.scale.frame(&self.elapsed(at)?).map_err(|_| timing())
    }

    pub(super) fn at(&self, at: PerformancePosition) -> Result<u32, CallError> {
        frame(self.output_frame(at)?)
    }

    pub(super) fn planned(
        &self,
        at: PerformancePosition,
        source: OutputFrame,
    ) -> Result<u32, CallError> {
        if self.unscaled {
            frame(source)
        } else {
            self.at(at)
        }
    }

    pub(super) fn recurring(
        &self,
        start: PerformancePosition,
        end: PerformancePosition,
    ) -> Result<RecurringFrames, CallError> {
        // A rounded clip with a playable two-frame hold already spans at
        // least two rounded frames. Its exact period must exceed one frame.
        self.scale
            .recurring(&self.elapsed(start)?, &self.elapsed(end)?)
            .map_err(|_| timing())
    }

    pub(super) fn point<'b>(
        &self,
        clock: &'b RecurringFrames,
        at: PerformancePosition,
    ) -> Result<RecurringPoint<'b>, CallError> {
        clock.point(&self.elapsed(at)?).map_err(|_| timing())
    }
}

/// All points passed here borrow the same loop. The comparison retains the
/// true ranks even when distinct ranks serialize to the same phase token.
pub(super) fn order(a: &RecurringPoint<'_>, b: &RecurringPoint<'_>) -> Ordering {
    a.compare(b).expect("points belong to the same loop")
}

pub(super) fn minimum_width(start: &RecurringPoint<'_>, end: &RecurringPoint<'_>) -> i64 {
    let carry = end.compare_phase(start) == Some(Ordering::Less);
    end.frame().get() - start.frame().get() - i64::from(carry)
}

pub(super) struct LoopClock {
    pub(super) first: usize,
    pub(super) last: usize,
    pub(super) frames: RecurringFrames,
}

pub(super) type PhaseGroups = Vec<Vec<u64>>;

pub(super) struct Display<'a> {
    pub(super) timing: &'a Timing<'a>,
    pub(super) positions: &'a [PerformancePosition],
    pub(super) bars: &'a [Bar],
    pub(super) clock: Option<&'a LoopClock>,
}

impl Display<'_> {
    pub(super) fn group(&self, index: usize) -> MapGroup<'_> {
        MapGroup {
            timing: self.timing,
            clock: self
                .clock
                .filter(|clock| (clock.first..=clock.last).contains(&index)),
            previous: None,
            tokens: Vec::new(),
        }
    }
}

/// Emits tokens only for selected groups and verifies every adjacent edge
/// on that recurring clock. The ordinary map may still fail independently.
pub(super) struct MapGroup<'a> {
    timing: &'a Timing<'a>,
    clock: Option<&'a LoopClock>,
    previous: Option<RecurringPoint<'a>>,
    tokens: Vec<u64>,
}

impl<'a> MapGroup<'a> {
    pub(super) fn edge(
        &mut self,
        at: PerformancePosition,
        source: Option<OutputFrame>,
    ) -> Option<u32> {
        match self.point(at)? {
            Some(point) => {
                let frame = frame(point.frame()).ok()?;
                self.tokens.push(point.offset());
                self.previous = Some(point);
                Some(frame)
            }
            None => match source {
                Some(source) => self.timing.planned(at, source).ok(),
                None => self.timing.at(at).ok(),
            },
        }
    }

    pub(super) fn exclusive_end(&self, at: PerformancePosition) -> Option<()> {
        self.point(at)?;
        Some(())
    }

    pub(super) fn finish(self, sidecar: &mut PhaseGroups) {
        if self.clock.is_some() {
            sidecar.push(self.tokens);
        }
    }

    fn point(&self, at: PerformancePosition) -> Option<Option<RecurringPoint<'a>>> {
        let Some(clock) = self.clock else {
            return Some(None);
        };
        let point = self.timing.point(&clock.frames, at).ok()?;
        if self
            .previous
            .as_ref()
            .is_some_and(|previous| minimum_width(previous, &point) < 1)
        {
            return None;
        }
        Some(Some(point))
    }
}
