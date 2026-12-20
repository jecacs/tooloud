//! The project timeline: the measure grid, the order a performance plays the
//! measures in, and the tempo map.
//!
//! The project owns the timeline, so the grid exists even when the project has
//! no score, for example in an audio-only project. The grid lists the measures
//! in written order. The form lists them in the order a performance plays
//! them, so a repeated section appears twice. Each entry of the form is an
//! [`Occurrence`] of its measure: the measure and its pass, counted from 1.
//! Occurrences lie end to end on the linear performance axis, which starts at
//! [`PerformancePosition::ORIGIN`], and the [`TempoMap`] turns positions on
//! that axis into elapsed time. Without an explicit form a timeline plays its
//! measures once in written order, and without a tempo map at
//! [`TempoMark::DEFAULT`](crate::TempoMark::DEFAULT).

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::num::NonZeroU32;
use std::sync::Arc;

use crate::{
    LocalOffset, MeasureId, OrdinaryLength, PerformancePosition, Rational, StructureError,
    TempoMap, ValueError,
};

/// One measure of the grid, identified independently of its index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Measure {
    id: MeasureId,
    actual_length: OrdinaryLength,
}

impl Measure {
    /// Creates a measure with its actual length in quarter notes.
    ///
    /// The actual length is what the measure holds, for example 4 for a full
    /// 4/4 measure and 1 for a one-beat pickup. Events are validated against it.
    pub fn new(id: MeasureId, actual_length: OrdinaryLength) -> Self {
        Self { id, actual_length }
    }

    /// Returns the stable identity of this measure.
    pub fn id(&self) -> MeasureId {
        self.id
    }

    /// Returns the length this measure actually holds, in quarter notes.
    pub fn actual_length(&self) -> OrdinaryLength {
        self.actual_length
    }
}

/// One performance of a written measure: the measure and the pass, counted
/// from 1, in which the form plays it.
///
/// A note written once in a repeated measure sounds once per occurrence. An
/// occurrence names a place in the performance, not in the written score.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Occurrence {
    measure: MeasureId,
    pass: NonZeroU32,
}

impl Occurrence {
    /// Names the `pass`-th performance of a measure.
    ///
    /// Returns [`ValueError::ZeroPass`] for pass 0, since passes count from 1.
    pub fn new(measure: MeasureId, pass: u32) -> Result<Self, ValueError> {
        let pass = NonZeroU32::new(pass).ok_or(ValueError::ZeroPass)?;
        Ok(Self { measure, pass })
    }

    /// Returns the measure.
    pub fn measure(self) -> MeasureId {
        self.measure
    }

    /// Returns the pass, counted from 1.
    pub fn pass(self) -> u32 {
        self.pass.get()
    }
}

/// The occurrences of a form in performance order, each with its start, and
/// the same occurrences by measure and pass, so that an occurrence is found
/// without a search. Equality compares the order: the index derives from it.
#[derive(Clone)]
struct Form {
    order: Arc<[(Occurrence, PerformancePosition)]>,
    passes: Arc<HashMap<MeasureId, Vec<(Occurrence, PerformancePosition)>>>,
}

impl PartialEq for Form {
    fn eq(&self, other: &Self) -> bool {
        self.order == other.order
    }
}

impl Eq for Form {}

impl fmt::Debug for Form {
    /// Writes the occurrences in order with their starts.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(self.order.iter()).finish()
    }
}

/// The grid, form and tempo map of a project.
///
/// Cloning a timeline is cheap: its lists are shared, never copied. Two
/// timelines are equal when their grid, form and tempo changes are, so a
/// changed tempo or form is a change of the music.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Timeline {
    measures: Arc<[Measure]>,
    /// The occurrences in performance order with their starts.
    form: Form,
    /// The exclusive end of the performance.
    end: PerformancePosition,
    tempo: TempoMap,
}

impl Timeline {
    /// The most entries a form may have.
    ///
    /// This bounds the memory of a form and the work of expanding it. 65,536
    /// entries play a 64-measure song more than a thousand times.
    pub const MAX_OCCURRENCES: usize = 65_536;

    /// Creates a timeline from measures in written order, played once in that
    /// order at [`TempoMark::DEFAULT`](crate::TempoMark::DEFAULT).
    ///
    /// Rejects an empty grid with [`StructureError::EmptyTimeline`], more
    /// measures than a form may play, [`MAX_OCCURRENCES`](Self::MAX_OCCURRENCES),
    /// with [`StructureError::FormTooLong`], because the grid's own form plays
    /// each once, a repeated identity with
    /// [`StructureError::DuplicateMeasure`] and a performance whose end cannot
    /// be represented with [`StructureError::PerformanceTooLong`]. Input whose
    /// size hint already promises too many measures is refused unread, and
    /// other input is read up to the first measure past the limit.
    pub fn new(measures: impl IntoIterator<Item = Measure>) -> Result<Self, StructureError> {
        let mut measures = measures.into_iter();
        if measures.size_hint().0 > Self::MAX_OCCURRENCES {
            return Err(StructureError::FormTooLong);
        }
        let measures: Arc<[Measure]> = measures.by_ref().take(Self::MAX_OCCURRENCES + 1).collect();
        if measures.len() > Self::MAX_OCCURRENCES {
            return Err(StructureError::FormTooLong);
        }
        if measures.is_empty() {
            return Err(StructureError::EmptyTimeline);
        }
        let mut seen = HashSet::with_capacity(measures.len());
        for measure in measures.iter() {
            if !seen.insert(measure.id) {
                return Err(StructureError::DuplicateMeasure(measure.id));
            }
        }
        let order: Vec<MeasureId> = measures.iter().map(Measure::id).collect();
        let (form, end) = expand(&measures, &order)?;
        Ok(Self {
            measures,
            form,
            end,
            tempo: TempoMap::default(),
        })
    }

    /// Returns the same grid and tempo map played in another order.
    ///
    /// The order lists measure identities as a performance plays them, for
    /// example the four measures of a repeated section twice. A measure may
    /// appear any number of times, also never. Rejects an empty order with
    /// [`StructureError::EmptyForm`], a measure the grid lacks with
    /// [`StructureError::UnknownFormMeasure`], more than
    /// [`MAX_OCCURRENCES`](Self::MAX_OCCURRENCES) entries with
    /// [`StructureError::FormTooLong`], reading at most one entry past the
    /// limit, and an unrepresentable end with
    /// [`StructureError::PerformanceTooLong`].
    pub fn with_form(
        self,
        order: impl IntoIterator<Item = MeasureId>,
    ) -> Result<Self, StructureError> {
        let mut order = order.into_iter();
        if order.size_hint().0 > Self::MAX_OCCURRENCES {
            return Err(StructureError::FormTooLong);
        }
        let order: Vec<MeasureId> = order.by_ref().take(Self::MAX_OCCURRENCES + 1).collect();
        if order.len() > Self::MAX_OCCURRENCES {
            return Err(StructureError::FormTooLong);
        }
        if order.is_empty() {
            return Err(StructureError::EmptyForm);
        }
        let (form, end) = expand(&self.measures, &order)?;
        Ok(Self { form, end, ..self })
    }

    /// Returns the same grid and form played with another tempo map.
    pub fn with_tempo(self, tempo: TempoMap) -> Self {
        Self { tempo, ..self }
    }

    /// Returns the measures in written order.
    pub fn measures(&self) -> &[Measure] {
        &self.measures
    }

    /// Finds a measure by identity.
    pub fn measure(&self, id: MeasureId) -> Option<&Measure> {
        self.measures.iter().find(|measure| measure.id == id)
    }

    /// Returns the occurrences in performance order, each with the position
    /// where it starts.
    pub fn occurrences(
        &self,
    ) -> impl ExactSizeIterator<Item = (Occurrence, PerformancePosition)> + '_ {
        self.form.order.iter().copied()
    }

    /// Returns the occurrences of one measure by pass, each with the position
    /// where it starts. A measure the form never plays has none.
    pub fn occurrences_of(
        &self,
        measure: MeasureId,
    ) -> impl ExactSizeIterator<Item = (Occurrence, PerformancePosition)> + '_ {
        self.form
            .passes
            .get(&measure)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .copied()
    }

    /// Returns the measure identities in the order a performance plays them.
    pub fn form(&self) -> impl ExactSizeIterator<Item = MeasureId> + '_ {
        self.form
            .order
            .iter()
            .map(|(occurrence, _)| occurrence.measure)
    }

    /// Returns where an occurrence starts, or `None` when the form does not
    /// play the measure that often.
    pub fn start_of(&self, occurrence: Occurrence) -> Option<PerformancePosition> {
        let pass = usize::try_from(occurrence.pass.get() - 1).ok()?;
        let (_, start) = self.form.passes.get(&occurrence.measure)?.get(pass)?;
        Some(*start)
    }

    /// Returns the position of an offset within an occurrence, or `None`
    /// when the form lacks the occurrence or the sum cannot be represented.
    pub fn position(
        &self,
        occurrence: Occurrence,
        offset: LocalOffset,
    ) -> Option<PerformancePosition> {
        self.start_of(occurrence)?.checked_add(offset.value())
    }

    /// Returns the exclusive end of the performance: the end of its last
    /// occurrence.
    pub fn end(&self) -> PerformancePosition {
        self.end
    }

    /// Returns the tempo map.
    pub fn tempo(&self) -> &TempoMap {
        &self.tempo
    }
}

/// Lays an order of measures end to end from the origin, numbering the
/// passes of each measure. Returns the occurrences with their starts and the
/// exclusive end.
fn expand(
    measures: &[Measure],
    order: &[MeasureId],
) -> Result<(Form, PerformancePosition), StructureError> {
    let lengths: HashMap<MeasureId, Rational> = measures
        .iter()
        .map(|measure| (measure.id, measure.actual_length.value()))
        .collect();
    let mut passes: HashMap<MeasureId, Vec<(Occurrence, PerformancePosition)>> = HashMap::new();
    let mut start = PerformancePosition::ORIGIN;
    let mut form = Vec::with_capacity(order.len());
    for &measure in order {
        let length = *lengths
            .get(&measure)
            .ok_or(StructureError::UnknownFormMeasure(measure))?;
        let earlier = passes.entry(measure).or_default();
        // A form holds at most MAX_OCCURRENCES entries, so the pass fits.
        let pass = u32::try_from(earlier.len() + 1)
            .ok()
            .and_then(NonZeroU32::new)
            .ok_or(StructureError::FormTooLong)?;
        let occurrence = (Occurrence { measure, pass }, start);
        earlier.push(occurrence);
        form.push(occurrence);
        start = start
            .checked_add(length)
            .ok_or(StructureError::PerformanceTooLong)?;
    }
    let form = Form {
        order: form.into(),
        passes: Arc::new(passes),
    };
    Ok((form, start))
}
