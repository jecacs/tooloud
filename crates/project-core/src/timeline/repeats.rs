//! Checked repeat sections derived from the written signs and performed order.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use super::{
    BarlineEnd, BarlineStart, Ending, Measure, RepeatCount, RepeatMarker, Timeline, expand,
};
use crate::{MeasureId, StructureError};

/// One whole repeat section, identified by its first written measure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RepeatSection {
    /// First written measure of the shared body or counted repeat.
    pub start: MeasureId,
    /// Inclusive section boundaries and the kind of repetition.
    pub kind: RepeatSectionKind,
}

/// The written boundaries of one complete repeat section.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RepeatSectionKind {
    /// Play a contiguous written span a fixed number of times.
    Counted {
        /// The last bar, which carries the backward repeat sign.
        end: MeasureId,
        /// The total number of plays.
        times: RepeatCount,
    },
    /// Play a nonempty common body twice, each time with a different ending.
    Alternate {
        /// First bar of the nonempty first ending, immediately after the body.
        first: MeasureId,
        /// First bar of the nonempty second ending, immediately after the first.
        second: MeasureId,
        /// Last written bar of the second ending.
        last: MeasureId,
    },
}

impl RepeatSection {
    /// Returns the last written measure covered by the section, inclusively.
    pub const fn end(self) -> MeasureId {
        match self.kind {
            RepeatSectionKind::Counted { end, .. } => end,
            RepeatSectionKind::Alternate { last, .. } => last,
        }
    }
}

/// Bounded, immutable lookup of written adjacency that applies on every visit.
#[derive(Clone, Debug)]
pub struct TransitionVisits {
    ranks: Arc<HashMap<MeasureId, usize>>,
    /// Empty for a linear form, where all adjacent bars are permitted.
    seams: Option<Arc<[bool]>>,
}

impl TransitionVisits {
    /// Returns whether both measures are known and either equal or consecutive
    /// in written order with every visit of each joined to the other.
    /// The caller still checks written timing, voice and tone compatibility.
    pub fn permits(&self, from: MeasureId, to: MeasureId) -> bool {
        self.rank(from)
            .zip(self.rank(to))
            .is_some_and(|(from, to)| self.permits_ranks(from, to))
    }

    pub(crate) fn rank(&self, measure: MeasureId) -> Option<usize> {
        self.ranks.get(&measure).copied()
    }

    pub(crate) fn permits_ranks(&self, from: usize, to: usize) -> bool {
        from == to
            || (from.checked_add(1) == Some(to)
                && to < self.ranks.len()
                && self.seams.as_ref().is_none_or(|seams| seams[from]))
    }
}

/// Memoized derivation from one pair of form and marker arrays. Neither array
/// can change without replacing this memo. The memo is omitted from equality.
pub(super) struct CanonicalRepeats {
    sections: Vec<RankedSection>,
    seams: OnceLock<Arc<[bool]>>,
}

impl CanonicalRepeats {
    fn new(sections: Vec<RankedSection>) -> Self {
        Self {
            sections,
            seams: OnceLock::new(),
        }
    }
}

impl Timeline {
    /// Performed measure limit for marked scores stored and edited by the
    /// application. The general model and legacy raw form retain the larger
    /// [`Self::MAX_OCCURRENCES`] bound.
    pub const MAX_STORED_REPEAT_OCCURRENCES: usize = 4_096;

    /// Returns complete sections in written order for a canonical form. A
    /// linear unmarked timeline returns an empty list. An arbitrary order or
    /// a mismatch between signs and order returns `None`.
    pub fn repeat_sections(&self) -> Option<Vec<RepeatSection>> {
        Some(
            self.canonical_repeats()?
                .sections
                .iter()
                .map(|&section| section.written(&self.measures))
                .collect(),
        )
    }

    /// Compiles sorted, disjoint sections on a linear unmarked timeline. The
    /// written measures, labels and tempo are preserved. Both the written and
    /// performed measure counts must fit [`Self::MAX_OCCURRENCES`].
    pub fn with_repeat_sections(&self, sections: &[RepeatSection]) -> Result<Self, StructureError> {
        self.with_repeat_sections_limit(sections, Self::MAX_OCCURRENCES)
    }

    /// Like [`Self::with_repeat_sections`], with a caller-supplied cap on the
    /// performed measure count, checked before expansion.
    pub fn with_repeat_sections_limit(
        &self,
        sections: &[RepeatSection],
        max_occurrences: usize,
    ) -> Result<Self, StructureError> {
        self.check_repeat_capacity(sections.len(), max_occurrences)?;
        if !self.is_linear() {
            return Err(StructureError::NoncanonicalRepeatForm);
        }
        let sections = sections
            .iter()
            .map(|&section| RankedSection::resolve(self, section))
            .collect::<Result<Vec<_>, _>>()?;
        self.build_repeats(sections, max_occurrences)
    }

    /// Creates one section or replaces or clears the section with the given
    /// start. Bounds use the written order of stable measure IDs. Only a
    /// canonical form can be edited. Equal replacement retains the timeline.
    pub fn with_repeat_section(
        &self,
        replace: Option<MeasureId>,
        section: Option<RepeatSection>,
    ) -> Result<Self, StructureError> {
        self.with_repeat_section_limit(replace, section, Self::MAX_OCCURRENCES)
    }

    /// Like [`Self::with_repeat_section`], with a caller-supplied cap on the
    /// performed measure count, checked before expansion.
    pub fn with_repeat_section_limit(
        &self,
        replace: Option<MeasureId>,
        section: Option<RepeatSection>,
        max_occurrences: usize,
    ) -> Result<Self, StructureError> {
        let canonical = self
            .canonical_repeats()
            .ok_or(StructureError::NoncanonicalRepeatForm)?;
        let section = section
            .map(|section| RankedSection::resolve(self, section))
            .transpose()?;
        let mut sections = canonical.sections.clone();
        if let Some(replace) = replace {
            let index = self
                .form
                .ranks
                .get(&replace)
                .and_then(|rank| {
                    sections
                        .binary_search_by_key(rank, |section| section.start)
                        .ok()
                })
                .ok_or(StructureError::UnknownRepeatSection(replace))?;
            if Some(sections[index]) == section {
                return (self.form().len() <= max_occurrences)
                    .then(|| self.clone())
                    .ok_or(StructureError::FormTooLong);
            }
            sections.remove(index);
        } else if section.is_none() {
            return Err(StructureError::InvalidRepeatSection);
        }
        if let Some(section) = section {
            let index = sections.partition_point(|other| other.start < section.start);
            sections.insert(index, section);
        }
        self.build_repeats(sections, max_occurrences)
    }

    /// Returns a reusable visit relation for a canonical marked or linear
    /// unmarked form. Returns `None` for a nonlinear legacy order or signs
    /// that do not exactly agree with the supported repeat grammar.
    pub fn transition_visits(&self) -> Option<TransitionVisits> {
        let canonical = self.canonical_repeats()?;
        let seams = (!canonical.sections.is_empty()).then(|| {
            canonical
                .seams
                .get_or_init(|| {
                    let mut joins = vec![0; self.measures.len() - 1];
                    let mut previous = None;
                    for measure in self.form() {
                        let rank = self.form.ranks[&measure];
                        if let Some(from) = previous
                            && from + 1 == rank
                        {
                            joins[from] += 1;
                        }
                        previous = Some(rank);
                    }
                    joins
                        .into_iter()
                        .zip(self.measures.windows(2))
                        .map(|(joined, pair)| {
                            joined > 0
                                && pair.iter().all(|measure| {
                                    self.occurrences_of(measure.id()).len() == joined
                                })
                        })
                        .collect()
                })
                .clone()
        });
        Some(TransitionVisits {
            ranks: self.form.ranks.clone(),
            seams,
        })
    }

    fn check_repeat_capacity(
        &self,
        sections: usize,
        max_occurrences: usize,
    ) -> Result<(), StructureError> {
        if sections > Self::MAX_OCCURRENCES
            || self.measures.len() > max_occurrences.min(Self::MAX_OCCURRENCES)
        {
            return Err(StructureError::FormTooLong);
        }
        Ok(())
    }

    fn repeat_length(
        &self,
        sections: &[RankedSection],
        max_occurrences: usize,
    ) -> Result<usize, StructureError> {
        for pair in sections.windows(2) {
            if pair[0].start > pair[1].start {
                return Err(StructureError::InvalidRepeatSection);
            }
            if pair[0].end() >= pair[1].start {
                return Err(StructureError::RepeatSectionOverlap);
            }
        }
        self.check_repeat_capacity(sections.len(), max_occurrences)?;
        sections
            .iter()
            .try_fold(self.measures.len(), |performed, &section| {
                section
                    .extra_visits()
                    .and_then(|extra| performed.checked_add(extra))
                    .filter(|&length| length <= max_occurrences.min(Self::MAX_OCCURRENCES))
                    .ok_or(StructureError::FormTooLong)
            })
    }

    fn build_repeats(
        &self,
        sections: Vec<RankedSection>,
        max_occurrences: usize,
    ) -> Result<Self, StructureError> {
        let length = self.repeat_length(&sections, max_occurrences)?;
        let mut order = Vec::with_capacity(length);
        order.extend(performed_order(&self.measures, &sections));
        let (form, end) = expand(&self.measures, &order)?;
        if end < self.end
            && self
                .tempo
                .changes()
                .iter()
                .any(|change| change.at() >= end && change.at() < self.end)
        {
            return Err(StructureError::RepeatTempoOutsideForm);
        }
        let first = Ending::new([1]).expect("constant first ending");
        let second = Ending::new([2]).expect("constant second ending");
        let markers = sections
            .iter()
            .flat_map(|&section| section.signs())
            .map(|sign| {
                RepeatMarker::new(
                    self.measures[sign.rank].id(),
                    sign.start,
                    sign.end,
                    sign.ending.map(|pass| {
                        if pass == 1 {
                            first.clone()
                        } else {
                            second.clone()
                        }
                    }),
                )
            });
        let timeline = Self {
            form,
            end,
            ..self.clone()
        }
        .with_repeat_markers(markers)?;
        // The same checked sections just generated both authoritative arrays.
        let _ = timeline
            .form
            .repeats
            .set(Some(CanonicalRepeats::new(sections)));
        Ok(timeline)
    }

    fn canonical_repeats(&self) -> Option<&CanonicalRepeats> {
        self.form
            .repeats
            .get_or_init(|| {
                if self.repeat_markers().is_empty() {
                    return self.is_linear().then(|| CanonicalRepeats::new(Vec::new()));
                }
                let sections = self.read_repeat_boundaries()?;
                let length = self.repeat_length(&sections, Self::MAX_OCCURRENCES).ok()?;
                if !self
                    .repeat_markers
                    .iter()
                    .map(|marker| {
                        let pass = match marker.ending().map(Ending::passes) {
                            None => None,
                            Some([pass]) => Some(*pass),
                            Some(_) => return None,
                        };
                        Some(Sign {
                            rank: self.form.ranks[&marker.measure()],
                            start: marker.start(),
                            end: marker.end(),
                            ending: pass,
                        })
                    })
                    .eq(sections
                        .iter()
                        .flat_map(|section| section.signs())
                        .map(Some))
                {
                    return None;
                }
                (length == self.form().len()
                    && self.form().eq(performed_order(&self.measures, &sections)))
                .then(|| CanonicalRepeats::new(sections))
            })
            .as_ref()
    }

    // Extract the candidate spans with one scan of the sorted sparse marker
    // stream. Regenerating the signs inside canonical_repeats checks all bar
    // placements, continuity of endings, exact signs and absence of nesting.
    fn read_repeat_boundaries(&self) -> Option<Vec<RankedSection>> {
        let mut markers = self.repeat_markers().iter().peekable();
        let pass_is = |marker: &RepeatMarker, pass| {
            marker
                .ending()
                .is_some_and(|ending| ending.passes() == [pass])
        };
        let mut sections = Vec::new();
        while let Some(start) = markers.next() {
            let kind = if let BarlineEnd::RepeatEnd { times } = start.end() {
                RepeatSectionKind::Counted {
                    end: start.measure(),
                    times,
                }
            } else {
                let next = markers.next()?;
                if pass_is(next, 1) {
                    while markers.next_if(|marker| pass_is(marker, 1)).is_some() {}
                    let second = markers.next()?;
                    if !pass_is(second, 2) {
                        return None;
                    }
                    let mut last = second;
                    while let Some(marker) = markers.next_if(|marker| pass_is(marker, 2)) {
                        last = marker;
                    }
                    RepeatSectionKind::Alternate {
                        first: next.measure(),
                        second: second.measure(),
                        last: last.measure(),
                    }
                } else {
                    let BarlineEnd::RepeatEnd { times } = next.end() else {
                        return None;
                    };
                    RepeatSectionKind::Counted {
                        end: next.measure(),
                        times,
                    }
                }
            };
            sections.push(
                RankedSection::resolve(
                    self,
                    RepeatSection {
                        start: start.measure(),
                        kind,
                    },
                )
                .ok()?,
            );
        }
        Some(sections)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct RankedSection {
    start: usize,
    kind: RankedKind,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum RankedKind {
    Counted {
        end: usize,
        times: RepeatCount,
    },
    Alternate {
        first: usize,
        second: usize,
        last: usize,
    },
}

impl RankedSection {
    fn resolve(timeline: &Timeline, section: RepeatSection) -> Result<Self, StructureError> {
        let rank = |id| {
            timeline
                .form
                .ranks
                .get(&id)
                .copied()
                .ok_or(StructureError::UnknownRepeatMeasure(id))
        };
        let start = rank(section.start)?;
        let kind = match section.kind {
            RepeatSectionKind::Counted { end, times } => {
                let end = rank(end)?;
                if end < start {
                    return Err(StructureError::InvalidRepeatSection);
                }
                RankedKind::Counted { end, times }
            }
            RepeatSectionKind::Alternate {
                first,
                second,
                last,
            } => {
                let (first, second, last) = (rank(first)?, rank(second)?, rank(last)?);
                if !(start < first && first < second && second <= last) {
                    return Err(StructureError::InvalidRepeatSection);
                }
                RankedKind::Alternate {
                    first,
                    second,
                    last,
                }
            }
        };
        Ok(Self { start, kind })
    }

    fn written(self, measures: &[Measure]) -> RepeatSection {
        let id = |rank: usize| measures[rank].id();
        let kind = match self.kind {
            RankedKind::Counted { end, times } => RepeatSectionKind::Counted {
                end: id(end),
                times,
            },
            RankedKind::Alternate {
                first,
                second,
                last,
            } => RepeatSectionKind::Alternate {
                first: id(first),
                second: id(second),
                last: id(last),
            },
        };
        RepeatSection {
            start: id(self.start),
            kind,
        }
    }

    fn end(self) -> usize {
        match self.kind {
            RankedKind::Counted { end, .. } => end,
            RankedKind::Alternate { last, .. } => last,
        }
    }

    fn extra_visits(self) -> Option<usize> {
        match self.kind {
            RankedKind::Counted { end, times } => {
                (end - self.start + 1).checked_mul(usize::from(times.get() - 1))
            }
            RankedKind::Alternate { first, .. } => Some(first - self.start),
        }
    }

    fn ranges(self) -> impl Iterator<Item = Range<usize>> {
        let count = match self.kind {
            RankedKind::Counted { times, .. } => usize::from(times.get()),
            RankedKind::Alternate { .. } => 3,
        };
        (0..count).map(move |part| match self.kind {
            RankedKind::Counted { end, .. } => self.start..end + 1,
            RankedKind::Alternate {
                first,
                second,
                last,
            } => match part {
                0 => self.start..second,
                1 => self.start..first,
                _ => second..last + 1,
            },
        })
    }

    fn signs(self) -> impl Iterator<Item = Sign> {
        let rest = match self.kind {
            RankedKind::Counted { end, .. } if end != self.start => end..end + 1,
            RankedKind::Counted { .. } => 0..0,
            RankedKind::Alternate { first, last, .. } => first..last + 1,
        };
        std::iter::once(self.start).chain(rest).map(move |rank| {
            let (end, ending) = match self.kind {
                RankedKind::Counted { end, times } if rank == end => {
                    (BarlineEnd::RepeatEnd { times }, None)
                }
                RankedKind::Counted { .. } => (BarlineEnd::Normal, None),
                RankedKind::Alternate { first, second, .. } => {
                    let end = if rank + 1 == second {
                        BarlineEnd::RepeatEnd {
                            times: RepeatCount::TWICE,
                        }
                    } else {
                        BarlineEnd::Normal
                    };
                    let ending = (rank >= first).then_some(if rank < second { 1 } else { 2 });
                    (end, ending)
                }
            };
            let start = if rank == self.start {
                BarlineStart::RepeatStart
            } else {
                BarlineStart::Normal
            };
            Sign {
                rank,
                start,
                end,
                ending,
            }
        })
    }
}

#[derive(PartialEq, Eq)]
struct Sign {
    rank: usize,
    start: BarlineStart,
    end: BarlineEnd,
    ending: Option<u8>,
}

fn performed_order<'a>(
    measures: &'a [Measure],
    sections: &'a [RankedSection],
) -> impl Iterator<Item = MeasureId> + 'a {
    let mut next = 0;
    let tail = sections.last().map_or(0, |section| section.end() + 1)..measures.len();
    sections
        .iter()
        .flat_map(move |&section| {
            let gap = next..section.start;
            next = section.end() + 1;
            std::iter::once(gap).chain(section.ranges())
        })
        .chain(std::iter::once(tail))
        .flat_map(move |range| measures[range].iter().map(Measure::id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, Dependency, Project, ProjectId, TimeSignature, draft::Draft};

    #[test]
    fn complete_repeat_edit_reads_and_writes_the_form_and_grid_together() {
        let measure = MeasureId::new(1).unwrap();
        let timeline = Timeline::new([Measure::with_time_signature(
            measure,
            TimeSignature::COMMON_TIME,
        )])
        .unwrap();
        let project = Project::new(ProjectId::new(1).unwrap(), timeline, None).unwrap();
        let mut draft = Draft::new(&project);
        draft
            .apply(&Command::SetRepeatSection {
                replace: None,
                section: Some(RepeatSection {
                    start: measure,
                    kind: RepeatSectionKind::Counted {
                        end: measure,
                        times: RepeatCount::TWICE,
                    },
                }),
            })
            .unwrap();
        let finished = draft.finish();
        assert_eq!(
            finished.reads,
            [Dependency::Document, Dependency::Grid, Dependency::Form]
        );
        assert!(finished.writes.contains(&Dependency::Grid));
        assert!(finished.writes.contains(&Dependency::Form));
        assert!(finished.touched_cells.is_empty());
        assert_eq!(finished.identities, project.identity_sequence());
    }
}
