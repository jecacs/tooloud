use librecompose_project_core::{Event, LocalOffset, Measure, Part, Score, VoiceSlot};

use super::wire::{Bar, Caret, Endpoint, Range};
use super::{MAX_BARS, limit};
use crate::protocol::exact;
use crate::{Names, Refusal, refuse};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Position {
    pub(super) bar: usize,
    pub(super) onset: LocalOffset,
}

pub(super) struct Scope<'a> {
    pub(super) part: &'a Part,
    pub(super) events: &'a [Event],
}

pub(super) struct Selection<'a> {
    pub(super) scope: Scope<'a>,
    pub(super) events: &'a [Event],
    pub(super) start: Position,
    pub(super) end: Position,
}

pub(super) struct Targets<'a> {
    pub(super) score: &'a Score,
    pub(super) grid: &'a [Measure],
    pub(super) names: &'a Names,
    pub(super) active: VoiceSlot,
}

impl<'a> Targets<'a> {
    fn scope(&self, part: &str, staff: &str, voice: u8) -> Result<Scope<'a>, Refusal> {
        let part = self
            .names
            .parts
            .find(part)
            .and_then(|id| self.score.part(id));
        if self.names.staves.find(staff) != Some(self.active.staff())
            || voice != self.active.voice().get()
        {
            return Err(scope_mismatch());
        }
        let part = part.ok_or_else(scope_mismatch)?;
        let voice = part
            .staves()
            .iter()
            .find(|staff| staff.id() == self.active.staff())
            .and_then(|staff| staff.voice(self.active.voice()))
            .ok_or_else(scope_mismatch)?;
        Ok(Scope {
            part,
            events: voice.events(),
        })
    }

    fn position(&self, bar: &Bar, onset: &str) -> Result<Position, Refusal> {
        let index = bar.number.checked_sub(1).ok_or_else(invalid_target)?;
        let measure = self.grid.get(index).ok_or_else(invalid_target)?;
        if self.names.measures.find(&bar.measure) != Some(measure.id()) {
            return Err(invalid_target());
        }
        // Canonical i64/u64 fractions take at most 41 bytes.
        let offset = (onset.len() <= 41)
            .then(|| exact(onset))
            .flatten()
            .filter(|value| value.to_string() == onset)
            .and_then(|value| LocalOffset::new(value).ok())
            .filter(|offset| offset.value() < measure.actual_length().value())
            .ok_or_else(invalid_target)?;
        Ok(Position {
            bar: index,
            onset: offset,
        })
    }

    pub(super) fn caret(&self, caret: &Caret) -> Result<(Scope<'a>, Position), Refusal> {
        let scope = self.scope(&caret.part, &caret.staff, caret.voice)?;
        Ok((scope, self.position(&caret.bar, &caret.onset)?))
    }

    fn endpoint(
        &self,
        events: &[Event],
        position: Position,
        endpoint: &Endpoint,
    ) -> Result<usize, Refusal> {
        let id = self
            .names
            .events
            .find(&endpoint.event)
            .ok_or_else(invalid_target)?;
        let measure = self.grid[position.bar].id();
        events
            .iter()
            .position(|event| {
                event.id() == id
                    && event.position().measure() == measure
                    && event.position().offset() == position.onset
            })
            .ok_or_else(invalid_target)
    }

    pub(super) fn selection(&self, range: &Range) -> Result<Selection<'a>, Refusal> {
        let scope = self.scope(&range.part, &range.staff, range.voice)?;
        let from = self.position(&range.from.bar, &range.from.onset)?;
        let to = self.position(&range.to.bar, &range.to.onset)?;
        if from.bar.abs_diff(to.bar) >= MAX_BARS {
            return Err(limit());
        }
        let mut first = self.endpoint(scope.events, from, &range.from)?;
        let mut last = self.endpoint(scope.events, to, &range.to)?;
        let start = if first <= last {
            from
        } else {
            std::mem::swap(&mut first, &mut last);
            to
        };
        let events = &scope.events[first..=last];
        // Core validation orders and disjoins the ordinary events in one
        // voice. Only a written rest can bridge empty sounding time here.
        let mut next = start;
        let mut end = start;
        for event in events {
            if self.grid.get(next.bar).map(Measure::id) != Some(event.position().measure())
                || event.position().offset() != next.onset
            {
                return Err(refuse(
                    "beatRangeGap",
                    "Select consecutive written notes or rests without a gap.",
                ));
            }
            end = Position {
                bar: next.bar,
                onset: event.end(),
            };
            next = self.after(end);
        }
        Ok(Selection {
            scope,
            events,
            start,
            end,
        })
    }

    pub(super) fn after(&self, end: Position) -> Position {
        if end.onset.value() == self.grid[end.bar].actual_length().value() {
            Position {
                bar: end.bar + 1,
                onset: LocalOffset::ZERO,
            }
        } else {
            end
        }
    }
}

pub(super) fn invalid_target() -> Refusal {
    refuse(
        "invalidBeatSelection",
        "Choose a current written beat or caret at its exact bar and onset.",
    )
}

fn scope_mismatch() -> Refusal {
    refuse(
        "beatScopeMismatch",
        "Choose written beats in the active part, staff and voice.",
    )
}
