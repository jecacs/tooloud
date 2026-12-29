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
use std::num::{NonZeroU8, NonZeroU32};
use std::sync::{Arc, OnceLock};

use crate::{
    LocalOffset, MeasureId, MeasureKind, MeasurePosition, OrdinaryLength, PerformancePosition,
    StructureError, TempoChange, TempoError, TempoMap, TempoMark, TimeSignature, ValueError,
};
use crate::{media::bounded, project::valid_single_line};

mod repeats;
use repeats::CanonicalRepeats;
pub use repeats::{RepeatSection, RepeatSectionKind, TransitionVisits};

/// One measure of the grid, identified independently of its index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Measure {
    id: MeasureId,
    actual_length: OrdinaryLength,
    time_signature: Option<TimeSignature>,
    kind: MeasureKind,
}

impl Measure {
    /// Creates an unmetered measure with its actual length in quarter notes.
    ///
    /// The actual length is what the measure holds, for example 4 for a full
    /// 4/4 measure and 1 for a one-beat pickup. Events are validated against it.
    pub fn new(id: MeasureId, actual_length: OrdinaryLength) -> Self {
        Self {
            id,
            actual_length,
            time_signature: None,
            kind: MeasureKind::Regular,
        }
    }

    /// Creates a regular metered measure whose actual length equals the
    /// nominal length of `time_signature`.
    pub const fn with_time_signature(id: MeasureId, time_signature: TimeSignature) -> Self {
        Self {
            id,
            actual_length: time_signature.nominal_length(),
            time_signature: Some(time_signature),
            kind: MeasureKind::Regular,
        }
    }

    /// Creates an explicit pickup (anacrusis) measure without leading silence
    /// padding.
    ///
    /// Rejects an `actual_length` greater than or equal to the time signature's
    /// nominal length with [`ValueError::PickupNotShorterThanMeter`].
    pub fn pickup(
        id: MeasureId,
        actual_length: OrdinaryLength,
        time_signature: TimeSignature,
    ) -> Result<Self, ValueError> {
        Self::with_meter(id, actual_length, time_signature, MeasureKind::Pickup)
    }

    /// Creates a metered measure with explicit actual length and kind.
    ///
    /// Regular measures with `actual_length != time_signature.nominal_length()`
    /// remain valid and are reported as
    /// [`Diagnostic::IncompleteMeasure`](crate::Diagnostic::IncompleteMeasure).
    /// Pickup measures must be strictly shorter than the nominal length.
    pub fn with_meter(
        id: MeasureId,
        actual_length: OrdinaryLength,
        time_signature: TimeSignature,
        kind: MeasureKind,
    ) -> Result<Self, ValueError> {
        if kind == MeasureKind::Pickup && actual_length >= time_signature.nominal_length() {
            return Err(ValueError::PickupNotShorterThanMeter {
                actual: actual_length,
                nominal: time_signature.nominal_length(),
            });
        }
        Ok(Self {
            id,
            actual_length,
            time_signature: Some(time_signature),
            kind,
        })
    }

    /// Returns the stable identity of this measure.
    pub const fn id(&self) -> MeasureId {
        self.id
    }

    /// Returns the length this measure actually holds, in quarter notes.
    pub const fn actual_length(&self) -> OrdinaryLength {
        self.actual_length
    }

    /// Returns the written time signature, if specified.
    pub const fn time_signature(&self) -> Option<TimeSignature> {
        self.time_signature
    }

    /// Returns whether this measure is regular or a pickup.
    pub const fn kind(&self) -> MeasureKind {
        self.kind
    }

    /// Returns whether this measure is an explicit pickup measure.
    pub const fn is_pickup(&self) -> bool {
        matches!(self.kind, MeasureKind::Pickup)
    }
}

/// A nonempty rehearsal label at the start of a written measure.
#[derive(Clone, Eq, PartialEq)]
pub struct SectionLabel(Arc<str>);

impl SectionLabel {
    /// The greatest number of Unicode scalar values in one label.
    pub const MAX_SCALARS: usize = 32;

    /// Preserves the supplied text after validating it as one line.
    ///
    /// Rejects empty labels, surrounding whitespace, control characters,
    /// line and paragraph separators, and directional embeddings, overrides
    /// and isolates. An absent label is represented separately.
    pub fn new(text: &str) -> Result<Self, ValueError> {
        if text.is_empty() || !valid_single_line(text, Self::MAX_SCALARS) {
            return Err(ValueError::InvalidSectionLabel);
        }
        Ok(Self(text.into()))
    }

    /// Returns the authored label.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SectionLabel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SectionLabel")
            .finish_non_exhaustive()
    }
}

/// The barline at the start of a measure.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum BarlineStart {
    /// A normal starting barline.
    #[default]
    Normal,
    /// A forward repeat barline (`|:`).
    RepeatStart,
}

/// How many times a repeated section plays (>= 2).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RepeatCount(NonZeroU8);

impl RepeatCount {
    /// Play the repeated section twice (one repeat).
    pub const TWICE: Self = Self(NonZeroU8::new(2).unwrap());

    /// Creates a repeat count, rejecting values below 2 with
    /// [`ValueError::InvalidRepeatCount`].
    pub const fn new(times: u8) -> Result<Self, ValueError> {
        if times < 2 {
            return Err(ValueError::InvalidRepeatCount(times));
        }
        match NonZeroU8::new(times) {
            Some(times) => Ok(Self(times)),
            None => Err(ValueError::InvalidRepeatCount(0)),
        }
    }

    /// Returns the number of total passes (>= 2).
    pub const fn get(self) -> u8 {
        self.0.get()
    }
}

/// The barline at the end of a measure.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum BarlineEnd {
    /// A normal ending barline.
    #[default]
    Normal,
    /// A backward repeat barline (`:|`) played `times` times in total.
    RepeatEnd {
        /// Total number of passes (>= 2).
        times: RepeatCount,
    },
}

/// A volta / repeat ending bracket (such as 1st ending `[1]` or 1st-and-2nd
/// ending `[1, 2]`).
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Ending {
    passes: Arc<[u8]>,
}

impl Ending {
    /// The most pass numbers one ending bracket may list.
    pub const MAX_PASSES: usize = 16;

    /// Creates an ending bracket for the given pass numbers (counted from 1).
    ///
    /// Rejects empty lists, pass 0, duplicate pass numbers, or lists longer
    /// than [`Self::MAX_PASSES`]. Passes are stored sorted ascending.
    pub fn new(passes: impl IntoIterator<Item = u8>) -> Result<Self, ValueError> {
        let mut list: Vec<u8> = bounded(passes, Self::MAX_PASSES)
            .ok_or(ValueError::TooManyEndingPasses)?
            .to_vec();
        if list.is_empty() {
            return Err(ValueError::EmptyEnding);
        }
        if list.contains(&0) {
            return Err(ValueError::ZeroEndingPass);
        }
        list.sort_unstable();
        for pair in list.windows(2) {
            if pair[0] == pair[1] {
                return Err(ValueError::DuplicateEndingPass(pair[0]));
            }
        }
        Ok(Self {
            passes: list.into(),
        })
    }

    /// Returns the sorted pass numbers covered by this ending, counted from 1.
    pub fn passes(&self) -> &[u8] {
        &self.passes
    }
}

/// Ordinary repeat barline and ending markers attached to one measure, stored
/// alongside the explicit [`Timeline`] form for repeat compilation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RepeatMarker {
    measure: MeasureId,
    start: BarlineStart,
    end: BarlineEnd,
    ending: Option<Ending>,
}

impl RepeatMarker {
    /// Creates repeat markers for `measure`.
    pub const fn new(
        measure: MeasureId,
        start: BarlineStart,
        end: BarlineEnd,
        ending: Option<Ending>,
    ) -> Self {
        Self {
            measure,
            start,
            end,
            ending,
        }
    }

    /// Returns the measure these markers attach to.
    pub const fn measure(&self) -> MeasureId {
        self.measure
    }

    /// Returns the starting barline kind.
    pub const fn start(&self) -> BarlineStart {
        self.start
    }

    /// Returns the ending barline kind.
    pub const fn end(&self) -> BarlineEnd {
        self.end
    }

    /// Returns the optional volta ending bracket.
    pub fn ending(&self) -> Option<&Ending> {
        self.ending.as_ref()
    }

    /// Returns whether this marker carries no repeat or ending information.
    pub fn is_plain(&self) -> bool {
        self.start == BarlineStart::Normal
            && self.end == BarlineEnd::Normal
            && self.ending.is_none()
    }
}

/// An authored bar-relative tempo mark attached to a written [`MeasurePosition`].
///
/// Unlike a linear [`TempoChange`] on [`TempoMap`], a `WrittenTempo` follows
/// its written measure through repeats and measure insertions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WrittenTempo {
    position: MeasurePosition,
    mark: TempoMark,
}

impl WrittenTempo {
    /// Creates a bar-relative tempo mark at `position`.
    pub const fn new(position: MeasurePosition, mark: TempoMark) -> Self {
        Self { position, mark }
    }

    /// Returns the written measure position of this tempo mark.
    pub const fn position(self) -> MeasurePosition {
        self.position
    }

    /// Returns the tempo mark.
    pub const fn mark(self) -> TempoMark {
        self.mark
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

type MeasurePasses = HashMap<MeasureId, Vec<(Occurrence, PerformancePosition, usize)>>;

/// The occurrences of a form in performance order, each with its start, and
/// the same occurrences by measure and pass, so that an occurrence is found
/// without a search. Equality compares the order: the index derives from it.
#[derive(Clone)]
struct Form {
    order: Arc<[(Occurrence, PerformancePosition)]>,
    passes: Arc<MeasurePasses>,
    ranks: Arc<HashMap<MeasureId, usize>>,
    repeats: Arc<OnceLock<Option<CanonicalRepeats>>>,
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

/// The grid, form, tempo map and written section labels of a project.
///
/// Clones share their immutable collections. Equality includes authored
/// sections, which do not affect playback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Timeline {
    measures: Arc<[Measure]>,
    /// The occurrences in performance order with their starts.
    form: Form,
    /// The exclusive end of the performance.
    end: PerformancePosition,
    tempo: TempoMap,
    repeat_markers: Arc<[RepeatMarker]>,
    written_tempos: Arc<[WrittenTempo]>,
    sections: Arc<HashMap<MeasureId, SectionLabel>>,
}

impl Timeline {
    /// The most entries a form may have.
    ///
    /// This bounds the memory of a form and the work of expanding it. 65,536
    /// entries play a 64-measure song more than a thousand times.
    pub const MAX_OCCURRENCES: usize = 65_536;

    /// The most bar-relative written tempo marks a timeline may hold.
    pub const MAX_WRITTEN_TEMPOS: usize = TempoMap::MAX_CHANGES;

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
            repeat_markers: Arc::from([]),
            written_tempos: Arc::from([]),
            sections: Arc::default(),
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

    /// Returns the same timeline with ordinary repeat markers stored in
    /// written measure order alongside the explicit form.
    ///
    /// Rejects unknown measures, duplicate markers on the same measure, or
    /// more than [`MAX_OCCURRENCES`](Self::MAX_OCCURRENCES) markers. Plain
    /// markers (`Normal` start/end and no ending) are omitted.
    pub fn with_repeat_markers(
        self,
        markers: impl IntoIterator<Item = RepeatMarker>,
    ) -> Result<Self, StructureError> {
        let raw =
            bounded(markers, Self::MAX_OCCURRENCES).ok_or(StructureError::TooManyRepeatMarkers)?;
        let mut seen = HashSet::with_capacity(raw.len());
        let mut kept: Vec<(usize, RepeatMarker)> = Vec::with_capacity(raw.len());
        for marker in raw.iter() {
            let &index = self
                .form
                .ranks
                .get(&marker.measure)
                .ok_or(StructureError::UnknownRepeatMeasure(marker.measure))?;
            if !seen.insert(marker.measure) {
                return Err(StructureError::DuplicateRepeatMarker(marker.measure));
            }
            if !marker.is_plain() {
                kept.push((index, marker.clone()));
            }
        }
        kept.sort_by_key(|(index, _)| *index);
        let repeat_markers: Arc<[RepeatMarker]> = kept.into_iter().map(|(_, m)| m).collect();
        let mut form = self.form;
        form.repeats = Arc::default();
        Ok(Self {
            repeat_markers,
            form,
            ..self
        })
    }

    /// Returns the same timeline with authored bar-relative tempo marks stored
    /// in written order.
    ///
    /// Rejects unknown measures, offsets at or past the end of their measure,
    /// duplicate positions, or more than
    /// [`MAX_WRITTEN_TEMPOS`](Self::MAX_WRITTEN_TEMPOS) marks.
    pub fn with_written_tempos(
        self,
        tempos: impl IntoIterator<Item = WrittenTempo>,
    ) -> Result<Self, StructureError> {
        let raw = bounded(tempos, Self::MAX_WRITTEN_TEMPOS)
            .ok_or(StructureError::TooManyWrittenTempos)?;
        let indices: HashMap<MeasureId, (usize, OrdinaryLength)> = self
            .measures
            .iter()
            .enumerate()
            .map(|(idx, m)| (m.id, (idx, m.actual_length)))
            .collect();
        let mut seen = HashSet::with_capacity(raw.len());
        let mut kept: Vec<((usize, LocalOffset), WrittenTempo)> = Vec::with_capacity(raw.len());
        for tempo in raw.iter().copied() {
            let &(index, length) = indices.get(&tempo.position.measure()).ok_or(
                StructureError::UnknownMarkingMeasure(tempo.position.measure()),
            )?;
            if tempo.position.offset().value() >= length.value() {
                return Err(StructureError::MarkingOutOfMeasure {
                    position: tempo.position,
                    measure_length: length,
                });
            }
            if !seen.insert(tempo.position) {
                return Err(StructureError::DuplicateWrittenTempo(tempo.position));
            }
            kept.push(((index, tempo.position.offset()), tempo));
        }
        kept.sort_by_key(|(key, _)| *key);
        let written_tempos: Arc<[WrittenTempo]> = kept.into_iter().map(|(_, t)| t).collect();
        Ok(Self {
            written_tempos,
            ..self
        })
    }

    /// Replaces the section labels, retaining at most one per written measure.
    ///
    /// Rejects duplicate or unknown measures and limits input to
    /// [the maximum size of the grid](Self::MAX_OCCURRENCES).
    pub fn with_section_labels(
        self,
        labels: impl IntoIterator<Item = (MeasureId, SectionLabel)>,
    ) -> Result<Self, StructureError> {
        let labels = labels.into_iter();
        if labels.size_hint().0 > Self::MAX_OCCURRENCES {
            return Err(StructureError::TooManySectionLabels);
        }
        let mut sections = HashMap::new();
        let mut written = None;
        for (index, (measure, label)) in labels.enumerate() {
            if index == Self::MAX_OCCURRENCES {
                return Err(StructureError::TooManySectionLabels);
            }
            let written = written.get_or_insert_with(|| {
                self.measures
                    .iter()
                    .map(Measure::id)
                    .collect::<HashSet<_>>()
            });
            if !written.contains(&measure) {
                return Err(StructureError::UnknownSectionMeasure(measure));
            }
            if sections.insert(measure, label).is_some() {
                return Err(StructureError::DuplicateSectionLabel(measure));
            }
        }
        Ok(Self {
            sections: Arc::new(sections),
            ..self
        })
    }

    /// Returns the label at the start of this written measure, if any.
    pub fn section_label(&self, measure: MeasureId) -> Option<&SectionLabel> {
        self.sections.get(&measure)
    }

    /// Sets or clears a label after the draft has checked the target measure.
    pub(crate) fn set_section(&mut self, measure: MeasureId, label: Option<&SectionLabel>) {
        if self.section_label(measure) == label {
            return;
        }
        let sections = Arc::make_mut(&mut self.sections);
        if let Some(label) = label {
            sections.insert(measure, label.clone());
        } else {
            sections.remove(&measure);
        }
    }

    /// Returns the ordinary repeat markers in written measure order.
    pub fn repeat_markers(&self) -> &[RepeatMarker] {
        &self.repeat_markers
    }

    /// Finds the repeat marker attached to `measure`, if any.
    pub fn repeat_marker(&self, measure: MeasureId) -> Option<&RepeatMarker> {
        self.repeat_markers
            .iter()
            .find(|marker| marker.measure == measure)
    }

    /// Returns the authored bar-relative tempo marks in written order.
    pub fn written_tempos(&self) -> &[WrittenTempo] {
        &self.written_tempos
    }

    /// Projects authored bar-relative tempo marks onto the current performance
    /// form, in performance order.
    ///
    /// When repeats expand or measures are inserted before a written tempo
    /// mark, its performance position moves accordingly, while the linear
    /// [`Timeline::tempo`] map stays untouched until explicitly updated.
    ///
    /// # Errors
    ///
    /// Returns [`TempoError::TooManyChanges`] if the expanded list would exceed
    /// [`TempoMap::MAX_CHANGES`], or [`TempoError::ArithmeticOverflow`] if a
    /// mark's performance position cannot be represented as a [`Rational`](crate::Rational).
    pub fn written_tempo_occurrences(
        &self,
    ) -> Result<Vec<(Occurrence, PerformancePosition, TempoMark)>, TempoError> {
        if self.written_tempos.is_empty() {
            return Ok(Vec::new());
        }
        let mut by_measure: HashMap<MeasureId, Vec<WrittenTempo>> = HashMap::new();
        for &wt in self.written_tempos.iter() {
            by_measure
                .entry(wt.position.measure())
                .or_default()
                .push(wt);
        }
        let mut out = Vec::new();
        for &(occurrence, start) in self.form.order.iter() {
            if let Some(marks) = by_measure.get(&occurrence.measure) {
                for &wt in marks {
                    if out.len() >= TempoMap::MAX_CHANGES {
                        return Err(TempoError::TooManyChanges);
                    }
                    let pos = start
                        .checked_add(wt.position.offset().value())
                        .ok_or(TempoError::ArithmeticOverflow)?;
                    out.push((occurrence, pos, wt.mark));
                }
            }
        }
        Ok(out)
    }

    /// Compiles the authored bar-relative tempo marks on the current form into
    /// a linear [`TempoMap`].
    ///
    /// When no written tempo sits at [`PerformancePosition::ORIGIN`], the
    /// compiled map starts at [`TempoMark::DEFAULT`].
    pub fn compile_written_tempos(&self) -> Result<TempoMap, TempoError> {
        let expanded = self.written_tempo_occurrences()?;
        if expanded.is_empty() {
            return Ok(TempoMap::default());
        }
        let mut changes = Vec::with_capacity(expanded.len() + 1);
        if expanded[0].1 != PerformancePosition::ORIGIN {
            changes.push(TempoChange::new(
                PerformancePosition::ORIGIN,
                TempoMark::DEFAULT,
            ));
        }
        for (_, position, mark) in expanded {
            changes.push(TempoChange::new(position, mark));
        }
        TempoMap::new(changes)
    }

    /// Counts how many times each adjacent measure pair `(from, to)` appears
    /// consecutively in the performance form.
    pub(crate) fn adjacent_form_pairs(&self) -> HashMap<(MeasureId, MeasureId), usize> {
        let mut counts = HashMap::new();
        for pair in self.form.order.windows(2) {
            *counts
                .entry((pair[0].0.measure(), pair[1].0.measure()))
                .or_insert(0) += 1;
        }
        counts
    }

    /// Returns the occurrences slice for direct indexed access inside the crate.
    pub(crate) fn form_order(&self) -> &[(Occurrence, PerformancePosition)] {
        &self.form.order
    }

    /// Rebuilds the timeline with updated measures and form while preserving
    /// its tempo map and filtering/keeping valid repeat markers and written
    /// tempos. Section labels follow surviving measure identities.
    pub(crate) fn with_measures_and_form(
        &self,
        measures: Vec<Measure>,
        order: Vec<MeasureId>,
        repeat_markers: Vec<RepeatMarker>,
        written_tempos: Vec<WrittenTempo>,
    ) -> Result<Self, StructureError> {
        let mut timeline = Timeline::new(measures)?
            .with_form(order)?
            .with_tempo(self.tempo.clone())
            .with_repeat_markers(repeat_markers)?
            .with_written_tempos(written_tempos)?;
        if !self.sections.is_empty() {
            timeline.sections = Arc::new(
                timeline
                    .measures
                    .iter()
                    .filter_map(|measure| {
                        let id = measure.id();
                        self.section_label(id).map(|label| (id, label.clone()))
                    })
                    .collect(),
            );
        }
        Ok(timeline)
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
            .map(|&(occurrence, start, _)| (occurrence, start))
    }

    /// Returns the measure identities in the order a performance plays them.
    pub fn form(&self) -> impl ExactSizeIterator<Item = MeasureId> + '_ {
        self.form
            .order
            .iter()
            .map(|(occurrence, _)| occurrence.measure)
    }

    /// Returns whether the score has no repeat markers and plays every
    /// written measure exactly once in order.
    pub fn is_linear(&self) -> bool {
        self.repeat_markers().is_empty() && self.form().eq(self.measures().iter().map(Measure::id))
    }

    /// Returns where an occurrence starts, or `None` when the form does not
    /// play the measure that often.
    pub fn start_of(&self, occurrence: Occurrence) -> Option<PerformancePosition> {
        let pass = usize::try_from(occurrence.pass.get() - 1).ok()?;
        let (_, start, _) = self.form.passes.get(&occurrence.measure)?.get(pass)?;
        Some(*start)
    }

    /// Returns the index of `occurrence` within `form_order()` in O(1).
    pub(crate) fn form_index_of(&self, occurrence: Occurrence) -> Option<usize> {
        let pass = usize::try_from(occurrence.pass.get() - 1).ok()?;
        let &(_, _, index) = self.form.passes.get(&occurrence.measure)?.get(pass)?;
        Some(index)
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
    let ranks: HashMap<MeasureId, usize> = measures
        .iter()
        .enumerate()
        .map(|(rank, measure)| (measure.id, rank))
        .collect();
    let mut passes: MeasurePasses = HashMap::new();
    let mut start = PerformancePosition::ORIGIN;
    let mut form = Vec::with_capacity(order.len());
    for (form_index, &measure) in order.iter().enumerate() {
        let &rank = ranks
            .get(&measure)
            .ok_or(StructureError::UnknownFormMeasure(measure))?;
        let length = measures[rank].actual_length.value();
        let earlier = passes.entry(measure).or_default();
        // A form holds at most MAX_OCCURRENCES entries, so the pass fits.
        let pass = u32::try_from(earlier.len() + 1)
            .ok()
            .and_then(NonZeroU32::new)
            .ok_or(StructureError::FormTooLong)?;
        let occ = Occurrence { measure, pass };
        earlier.push((occ, start, form_index));
        form.push((occ, start));
        start = start
            .checked_add(length)
            .ok_or(StructureError::PerformanceTooLong)?;
    }
    let form = Form {
        order: form.into(),
        passes: Arc::new(passes),
        ranks: Arc::new(ranks),
        repeats: Arc::default(),
    };
    Ok((form, start))
}
