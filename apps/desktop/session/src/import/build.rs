//! Validates the bounded wire records through the existing project constructors.

use std::collections::{BTreeMap, HashMap};

use librecompose_project_core::{
    BarlineEnd, BarlineStart, Capo, Clef, ClefChange, Dynamic, DynamicMark, Event, EventId,
    Fingering, Fret, FrettedNote, GraceEvent, GraceEventId, GraceKind, InstrumentAssignment,
    KeyChange, KeySignature, LocalOffset, Measure, MeasureId, MeasurePosition, Note, NoteContent,
    NoteId, OrdinaryLength, Part, PartId, PercussionKit, PercussionSound, PercussionSoundId,
    Project, ProjectId, Rational, RepeatCount, RepeatMarker, Score, SpelledPitch, Staff, StaffId,
    StringNumber, TempoMap, TempoMark, Tie, TimeSignature, Timeline, Transposition, Tuning, Voice,
    VoiceNumber, WrittenTempo, WrittenValue,
};
use serde::{Deserialize, Serialize};

use crate::{Base, Pitch, Stop, Value};

use super::{
    Association, Candidate, Issue, Location, NOTE_LIMIT, SourceFormat, gp::MAX_PROJECTION,
    gpif_major,
};

pub(in crate::import) const PART_LIMIT: usize = 32;
pub(in crate::import) const STAFF_LIMIT: usize = 8;
pub(in crate::import) const VOICE_LIMIT: u8 = 16;
pub(in crate::import) const BAR_LIMIT: usize = 1024;
pub(in crate::import) const GP_TRACK_LIMIT: usize = 8;
const EDITABLE_EVENTS_PER_BAR: usize = 128;
const EDITABLE_NOTES_PER_CHORD: usize = 16;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub(in crate::import) struct Fraction(i64, u64);

impl Fraction {
    pub(in crate::import) const ZERO: Self = Self(0, 1);

    pub(in crate::import) fn checked(self) -> Result<Rational, Issue> {
        core(Rational::new(self.0, self.1))
    }
}

impl From<Rational> for Fraction {
    fn from(value: Rational) -> Self {
        Self(value.numerator(), value.denominator())
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub(in crate::import) struct ScoreData {
    pub bars: Vec<Bar>,
    pub parts: Vec<PartData>,
    pub tempos: Vec<TempoData>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(in crate::import) struct Bar {
    pub number: String,
    pub beats: u8,
    pub beat_type: u8,
    pub length: Fraction,
    pub pickup: bool,
    pub repeat_start: bool,
    pub repeat_end: Option<u8>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub(in crate::import) struct PartData {
    pub staves: Vec<StaffData>,
    pub tuning: Vec<Pitch>,
    pub needs_tuning: bool,
    pub capo: u8,
    pub transpose: Option<[i8; 2]>,
    pub sounds: Vec<Sound>,
}

#[derive(Debug, Deserialize, Serialize)]
pub(in crate::import) struct Sound {
    pub source: String,
    pub name: String,
    pub midi: Option<u8>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub(in crate::import) struct StaffData {
    pub voices: BTreeMap<u8, Vec<EventData>>,
    pub clefs: Vec<(u16, Fraction, ClefData)>,
    pub keys: Vec<(u16, i8)>,
    pub dynamics: Vec<(u16, Fraction, Option<u8>, DynamicData)>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(in crate::import) enum ClefData {
    Treble,
    Bass,
    Alto,
    Tenor,
    TrebleOctaveDown,
    BassOctaveDown,
    Percussion,
}

impl From<ClefData> for Clef {
    fn from(value: ClefData) -> Self {
        match value {
            ClefData::Treble => Clef::Treble,
            ClefData::Bass => Clef::Bass,
            ClefData::Alto => Clef::Alto,
            ClefData::Tenor => Clef::Tenor,
            ClefData::TrebleOctaveDown => Clef::TrebleOctaveDown,
            ClefData::BassOctaveDown => Clef::BassOctaveDown,
            ClefData::Percussion => Clef::Percussion,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(in crate::import) enum DynamicData {
    Ppp,
    Pp,
    P,
    Mp,
    Mf,
    F,
    Ff,
    Fff,
}

impl DynamicData {
    pub(in crate::import) fn gp_xml(self) -> &'static str {
        match self {
            Self::Ppp => "ppp",
            Self::Pp => "pp",
            Self::P => "p",
            Self::Mp => "mp",
            Self::Mf => "mf",
            Self::F => "f",
            Self::Ff => "ff",
            Self::Fff => "fff",
        }
    }
}

impl From<DynamicData> for Dynamic {
    fn from(value: DynamicData) -> Self {
        match value {
            DynamicData::Ppp => Dynamic::Ppp,
            DynamicData::Pp => Dynamic::Pp,
            DynamicData::P => Dynamic::P,
            DynamicData::Mp => Dynamic::Mp,
            DynamicData::Mf => Dynamic::Mf,
            DynamicData::F => Dynamic::F,
            DynamicData::Ff => Dynamic::Ff,
            DynamicData::Fff => Dynamic::Fff,
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub(in crate::import) struct EventData {
    pub bar: u16,
    pub onset: Fraction,
    pub length: Fraction,
    pub value: Value,
    pub notes: Vec<NoteData>,
    pub grace: Option<GraceData>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(in crate::import) struct GraceData {
    pub sequence: u16,
    pub slashed: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub(in crate::import) struct NoteData {
    pub written: Option<Pitch>,
    pub stop: Option<Stop>,
    pub sound: Option<u16>,
    pub tie_start: bool,
    pub tie_stop: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub let_ring: bool,
    pub location: Location,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(in crate::import) struct TempoData {
    pub bar: u16,
    pub onset: Fraction,
    pub beat: Value,
    pub per_minute: Fraction,
}

/// Independent inventory of marked source tones for one explicit GP version.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct GpLetRing {
    pub version: String,
    pub tones: Vec<GpLetRingTone>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct GpLetRingTone {
    pub location: Location,
    pub stop: Stop,
}

impl GpLetRing {
    fn fits<'a>(
        &self,
        source: &super::Source,
        notes: impl Iterator<Item = (Option<GraceData>, &'a NoteData)>,
    ) -> bool {
        if source.modern_gp_version() != Some(self.version.as_str())
            || self.tones.is_empty()
            || self.tones.len() > MAX_PROJECTION
        {
            return false;
        }
        let mut expected = HashMap::with_capacity(self.tones.len());
        for tone in &self.tones {
            if expected
                .insert((tone.location, tone.stop.string), tone.stop.fret)
                .is_some()
            {
                return false;
            }
        }
        for (grace, note) in notes.filter(|(_, note)| note.let_ring) {
            let Some(stop) = note.stop else {
                return false;
            };
            if grace.is_some()
                || note.tie_start
                || note.tie_stop
                || note.written.is_none()
                || note.sound.is_some()
                || expected.remove(&(note.location, stop.string)) != Some(stop.fret)
            {
                return false;
            }
        }
        expected.is_empty()
    }
}

/// Positive source facts from GP preflight. The build rechecks that the
/// validated wire score supports their narrow performance representation.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct GpQualification {
    pub format: SourceFormat,
    pub opening_quarter_bpm: Option<u16>,
    pub dynamics: Option<(DynamicData, u32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_dynamics: Vec<Option<(DynamicData, u32)>>,
    pub final_trailing_gap: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub let_ring: Option<GpLetRing>,
}

impl GpQualification {
    fn fits(&self, data: &ScoreData, candidate: &Candidate) -> bool {
        let [first, additional @ ..] = data.parts.as_slice() else {
            return false;
        };
        let multipart = !additional.is_empty();
        let source = candidate.source();
        if !candidate.report.editable
            || source.format != self.format
            || additional.len() != self.additional_dynamics.len()
            || (multipart
                && (data.parts.len() > GP_TRACK_LIMIT
                    || !matches!(self.format, SourceFormat::Gp7 | SourceFormat::Gp8)
                    || source.version.is_none()))
        {
            return false;
        }
        let source_matches = match self.format {
            SourceFormat::Gp5 => {
                matches!(source.version.as_deref(), Some("5.00" | "5.10"))
                    && self.dynamics.is_none()
            }
            SourceFormat::Gp6 | SourceFormat::Gp7 | SourceFormat::Gp8 => {
                let major = match self.format {
                    SourceFormat::Gp6 => "6",
                    SourceFormat::Gp7 => "7",
                    _ => "8",
                };
                !self.final_trailing_gap
                    && source
                        .version
                        .as_deref()
                        .is_none_or(|version| gpif_major(version) == Some(major))
            }
            _ => false,
        };
        if !source_matches
            || data.bars.is_empty()
            || data.bars.len() > BAR_LIMIT
            || data
                .bars
                .iter()
                .any(|bar| bar.pickup || bar.repeat_start || bar.repeat_end.is_some())
        {
            return false;
        }
        let tempo_matches = match (self.opening_quarter_bpm, data.tempos.as_slice()) {
            (None, []) => true,
            (Some(bpm), [mark]) => {
                mark.bar == 0
                    && mark.onset == Fraction::ZERO
                    && mark.beat
                        == (Value {
                            base: Base::Quarter,
                            dots: 0,
                            tuplet: None,
                        })
                    && mark.per_minute == Fraction(i64::from(bpm), 1)
            }
            _ => false,
        };
        tempo_matches
            && (!multipart || Self::shared_keys_match(first, additional, data.bars.len()))
            && Self::track_fits(
                first,
                self.dynamics,
                (multipart || self.let_ring.is_some()).then_some(1),
            )
            && additional
                .iter()
                .zip(&self.additional_dynamics)
                .enumerate()
                .all(|(index, (part, dynamics))| {
                    Self::track_fits(part, *dynamics, Some(index as u16 + 2))
                })
    }

    fn shared_keys_match(first: &PartData, additional: &[PartData], bars: usize) -> bool {
        let [staff] = first.staves.as_slice() else {
            return false;
        };
        // GP projection emits a key signature at every master measure.
        staff.keys.len() == bars
            && staff
                .keys
                .iter()
                .enumerate()
                .all(|(index, &(bar, fifths))| {
                    usize::from(bar) == index && KeySignature::new(fifths).is_ok()
                })
            && additional
                .iter()
                .all(|part| matches!(part.staves.as_slice(), [other] if other.keys == staff.keys))
    }

    fn track_fits(
        part: &PartData,
        dynamics: Option<(DynamicData, u32)>,
        part_ordinal: Option<u16>,
    ) -> bool {
        let [staff] = part.staves.as_slice() else {
            return false;
        };
        let Some(events) = staff.voices.get(&1) else {
            return false;
        };
        if staff.voices.len() != 1
            || part.capo != 0
            || !part.sounds.is_empty()
            || part.transpose != Some([-7, -12])
            || !part.tuning.iter().copied().eq(Tuning::standard_guitar()
                .open_strings()
                .iter()
                .copied()
                .map(Pitch::from))
            || staff.clefs.as_slice() != [(0, Fraction::ZERO, ClefData::TrebleOctaveDown)]
            || events.iter().any(|event| {
                event.grace.is_some()
                    || event.notes.iter().any(|note| {
                        note.tie_start
                            || note.tie_stop
                            || note.stop.is_none()
                            || note.written.is_none()
                            || note.sound.is_some()
                    })
            })
        {
            return false;
        }
        part_ordinal.is_none_or(|part| Self::locations_match(events, part))
            && Self::dynamics_match(dynamics, staff, events)
    }

    fn locations_match(events: &[EventData], part: u16) -> bool {
        // GP projection emits beats in written order, including written rests.
        // A shared note or beat definition still has a fresh source occurrence.
        let mut previous = None;
        let mut beat = 0;
        for event in events {
            let Ok(onset) = event.onset.checked() else {
                return false;
            };
            let position = (event.bar, onset);
            if previous.is_some_and(|last| position <= last) {
                return false;
            }
            if previous.is_none_or(|(bar, _)| event.bar != bar) {
                beat = 0;
            }
            beat += 1;
            previous = Some(position);
            let Some(measure) = event.bar.checked_add(1) else {
                return false;
            };
            let expected = Location {
                part,
                staff: 1,
                voice: 1,
                measure,
                element: beat,
            };
            if event.notes.iter().any(|note| note.location != expected) {
                return false;
            }
        }
        true
    }

    fn dynamics_match(
        dynamics: Option<(DynamicData, u32)>,
        staff: &StaffData,
        events: &[EventData],
    ) -> bool {
        let Some((dynamic, count)) = dynamics else {
            return staff.dynamics.is_empty();
        };
        let mut positions = HashMap::new();
        if count == 0
            || staff.dynamics.len() != count as usize
            || staff.dynamics.iter().any(|&(bar, onset, voice, mark)| {
                voice.is_some()
                    || mark != dynamic
                    || positions.insert((bar, onset), false).is_some()
            })
        {
            return false;
        }
        for event in events {
            if let Some(position) = positions.get_mut(&(event.bar, event.onset)) {
                *position = true;
            } else if !event.notes.is_empty() {
                return false;
            }
        }
        positions.values().all(|position| *position)
    }

    fn proven_tail(&self, data: &ScoreData) -> Result<Option<MeasureId>, Issue> {
        if !self.final_trailing_gap {
            return Ok(None);
        }
        let bar = data.bars.len() as u16 - 1;
        let mut end = Rational::ZERO;
        for event in data.parts[0].staves[0].voices[&1]
            .iter()
            .filter(|event| event.bar == bar)
        {
            if event.onset.checked()? != end {
                return Ok(None);
            }
            end = end.checked_add(event.length.checked()?).ok_or_else(|| {
                Issue::new(
                    "coreValidation",
                    "The GP tail exceeds the exact timing budget.",
                )
            })?;
        }
        if end > Rational::ZERO && end < data.bars[usize::from(bar)].length.checked()? {
            Ok(Some(measure_id(bar + 1)?))
        } else {
            Ok(None)
        }
    }
}

#[derive(Default)]
struct DeferredGpDisplay {
    tempo: Option<Location>,
    dynamics: Vec<Location>,
}

fn tempo_display(candidate: &mut Candidate, location: Location) {
    candidate.loss(
        "tempoDisplay",
        "Written tempo is preserved. The editor cannot show it.",
        Some(location),
    );
}

fn dynamic_display(candidate: &mut Candidate, location: Location) {
    candidate.loss(
        "dynamicDisplay",
        "The editor cannot draw this preserved dynamic marking.",
        Some(location),
    );
}

fn incomplete_rhythm(candidate: &mut Candidate, location: Option<Location>) {
    candidate.loss(
        "incompleteRhythm",
        "The source contains incomplete written rhythm. Gaps and rests remain distinct.",
        location,
    );
}

fn core<T>(result: Result<T, impl std::fmt::Display>) -> Result<T, Issue> {
    result.map_err(|error| Issue::new("coreValidation", error.to_string()))
}

fn measure_number(bar: u16, count: usize) -> Result<u16, Issue> {
    if usize::from(bar) < count
        && let Some(number) = bar.checked_add(1)
    {
        return Ok(number);
    }
    Err(Issue::new(
        "invalidMeasure",
        "An import event or marking points outside the measures supplied by the worker.",
    ))
}

fn measure_id(number: u16) -> Result<MeasureId, Issue> {
    core(MeasureId::new(u128::from(number)))
}

fn position(number: u16, onset: Fraction) -> Result<MeasurePosition, Issue> {
    Ok(MeasurePosition::new(
        measure_id(number)?,
        core(LocalOffset::new(onset.checked()?))?,
    ))
}

fn timeline(
    data: &ScoreData,
    candidate: &mut Candidate,
    defer: Option<&mut DeferredGpDisplay>,
) -> Result<Timeline, Issue> {
    if data.bars.is_empty() || data.bars.len() > BAR_LIMIT {
        return Err(Issue::new(
            "measureLimit",
            "A score must have between 1 and 1024 measures.",
        ));
    }
    let mut measures = Vec::with_capacity(data.bars.len());
    let mut repeat_marks = Vec::new();
    for (index, bar) in data.bars.iter().enumerate() {
        let number = index as u16 + 1;
        let measure = measure_id(number)?;
        let meter = core(TimeSignature::new(bar.beats, bar.beat_type))?;
        let length = core(OrdinaryLength::new(bar.length.checked()?))?;
        if length.value() > Rational::new(32, 1).expect("valid rational") {
            candidate.loss(
                "meterDisplay",
                "The measure is too long for the bounded editor projection.",
                Some(Location {
                    measure: number,
                    ..Location::default()
                }),
            );
        }
        let item = if bar.pickup {
            candidate.loss(
                "pickupDisplay",
                "The short pickup is preserved. The editor cannot show its pickup marking.",
                Some(Location {
                    measure: number,
                    ..Location::default()
                }),
            );
            core(Measure::pickup(measure, length, meter))?
        } else if length == meter.nominal_length() {
            Measure::with_time_signature(measure, meter)
        } else {
            return Err(Issue::new(
                "measureLength",
                "A regular measure must have its declared length.",
            ));
        };
        measures.push(item);
        if bar.repeat_start || bar.repeat_end.is_some() {
            let start = if bar.repeat_start {
                BarlineStart::RepeatStart
            } else {
                BarlineStart::Normal
            };
            let end = match bar.repeat_end {
                Some(times) => BarlineEnd::RepeatEnd {
                    times: core(RepeatCount::new(times))?,
                },
                None => BarlineEnd::Normal,
            };
            repeat_marks.push(RepeatMarker::new(measure, start, end, None));
            candidate.loss(
                "repeatDisplay",
                "The editor does not draw this repeat marker.",
                Some(Location {
                    measure: number,
                    ..Location::default()
                }),
            );
        }
    }
    let mut timeline = core(Timeline::new(measures))?;
    if !repeat_marks.is_empty() {
        timeline = core(timeline.with_repeat_markers(repeat_marks))?;
    }
    let mut tempos = Vec::new();
    for tempo in &data.tempos {
        let measure = measure_number(tempo.bar, data.bars.len())?;
        let mark = core(TempoMark::new(
            core(WrittenValue::try_from(tempo.beat))?,
            tempo.per_minute.checked()?,
        ))?;
        tempos.push(WrittenTempo::new(position(measure, tempo.onset)?, mark));
        let location = Location {
            measure,
            ..Location::default()
        };
        if defer.is_none() {
            tempo_display(candidate, location);
        }
    }
    if let Some(display) = defer
        && !tempos.is_empty()
    {
        display.tempo = Some(Location {
            measure: 1,
            ..Location::default()
        });
    }
    core(timeline.with_written_tempos(tempos))
}

fn instrument(part: &PartData) -> Result<InstrumentAssignment, Issue> {
    let transpose = part
        .transpose
        .map_or(Transposition::CONCERT, |[diatonic, chromatic]| {
            Transposition::new(diatonic, chromatic)
        });
    if !part.tuning.is_empty() {
        if !part.sounds.is_empty() {
            return Err(Issue::new(
                "mixedInstrument",
                "One imported part cannot be both fretted and unpitched.",
            ));
        }
        if part.transpose.is_none() {
            return Err(Issue::new(
                "missingTransposition",
                "A fretted part must name its written transposition.",
            ));
        }
        let open = part
            .tuning
            .iter()
            .map(|pitch| {
                pitch
                    .spelled()
                    .ok_or_else(|| Issue::new("invalidTuning", "A tuning pitch is out of range."))
            })
            .collect::<Result<Vec<_>, _>>()?;
        return core(InstrumentAssignment::fretted_instrument(
            core(Tuning::new(open))?,
            Fret::new(24),
            Capo::at_fret(part.capo),
            transpose,
        ));
    }
    if part.needs_tuning || part.capo != 0 {
        return Err(Issue::new(
            "missingTuning",
            "A fretted part needs explicit tuning for every string.",
        ));
    }
    if part.sounds.is_empty() {
        return Ok(InstrumentAssignment::pitched_instrument(transpose));
    }
    let mut sounds = Vec::with_capacity(part.sounds.len());
    for (index, sound) in part.sounds.iter().enumerate() {
        sounds.push(core(PercussionSound::new(
            sound_id(index)?,
            &sound.name,
            sound.midi,
        ))?);
    }
    Ok(InstrumentAssignment::percussion_kit(core(
        PercussionKit::new(sounds),
    )?))
}

fn sound_id(index: usize) -> Result<PercussionSoundId, Issue> {
    core(PercussionSoundId::new(index as u128 + 1))
}

fn make_note(
    data: &NoteData,
    id: NoteId,
    assignment: &InstrumentAssignment,
) -> Result<Note, Issue> {
    let bad = |message| Issue::new("invalidNote", message).at(data.location);
    if let Some(sound) = data.sound {
        if data.stop.is_some() || data.written.is_some() || assignment.kit().is_none() {
            return Err(bad(
                "An unpitched note must refer to a named sound in a percussion part.",
            ));
        }
        return Ok(Note::percussion(id, sound_id(usize::from(sound))?));
    }
    let written = data
        .written
        .and_then(Pitch::spelled)
        .ok_or_else(|| bad("A note needs a supported written pitch."))?;
    let sounding = assignment
        .transposition()
        .and_then(|transpose| transpose.sounding_from_written(written))
        .ok_or_else(|| bad("The transposed pitch cannot be represented."))?;
    let note = match (data.stop, assignment.fretted()) {
        (Some(stop), Some(_)) => {
            let fingering =
                Fingering::new(core(StringNumber::new(stop.string))?, Fret::new(stop.fret));
            Note::new(
                id,
                NoteContent::Fretted(
                    FrettedNote::new(sounding, fingering).with_let_ring(data.let_ring),
                ),
            )
        }
        (None, None) => Note::pitched(id, sounding),
        _ => {
            return Err(bad(
                "Every fretted note needs a source string and fret with explicit tuning.",
            ));
        }
    };
    core(note.with_written_override(written))
}

#[derive(Default)]
struct Allocation {
    next_id: u128,
    ties: Vec<Tie>,
    associations: Vec<Association>,
    events: usize,
}

impl Allocation {
    fn id(&mut self) -> u128 {
        self.next_id += 1;
        (1 << 100) + self.next_id
    }
}

fn voices(
    data: &mut StaffData,
    assignment: &InstrumentAssignment,
    measures: usize,
    alloc: &mut Allocation,
    candidate: &mut Candidate,
) -> Result<Vec<Voice>, Issue> {
    let mut result = Vec::new();
    for (number, mut events) in std::mem::take(&mut data.voices) {
        if number == 0 || number > VOICE_LIMIT {
            return Err(Issue::new(
                "voiceLimit",
                "The supported voice numbers are 1 through 16.",
            ));
        }
        let mut ordered = Vec::with_capacity(events.len());
        for event in events.drain(..) {
            let measure = measure_number(event.bar, measures)?;
            ordered.push((
                (
                    measure,
                    event.onset.checked()?,
                    event.grace.map(|grace| grace.sequence),
                ),
                event,
            ));
        }
        ordered.sort_by_key(|(key, _)| *key);
        let mut normal = Vec::new();
        let mut grace_events = Vec::new();
        let mut open_ties: HashMap<(SpelledPitch, Option<Fingering>), NoteId> = HashMap::new();
        let mut current_bar = None;
        let mut events_in_bar = 0;
        for ((measure, _, _), event) in ordered {
            alloc.events += 1;
            if alloc.events > NOTE_LIMIT
                || alloc.associations.len() + event.notes.len() > NOTE_LIMIT
            {
                return Err(Issue::new(
                    "noteLimit",
                    "The source exceeds 65,536 notes or events.",
                ));
            }
            if current_bar != Some(event.bar) {
                current_bar = Some(event.bar);
                events_in_bar = 0;
            }
            events_in_bar += 1;
            if events_in_bar == EDITABLE_EVENTS_PER_BAR + 1
                || event.notes.len() > EDITABLE_NOTES_PER_CHORD
            {
                candidate.loss(
                    "displayDensity",
                    "This measure has too many events or simultaneous notes for the editor.",
                    Some(Location {
                        measure,
                        voice: number,
                        ..Location::default()
                    }),
                );
            }
            if matches!(
                event.value.base,
                Base::SixtyFourth | Base::HundredTwentyEighth
            ) || event.value.dots > 1
                || event.value.tuplet.is_some()
            {
                candidate.loss(
                    "rhythmEdit",
                    "The written value is preserved. Its duration is outside the editor keyboard profile.",
                    Some(Location { measure, voice: number, ..Location::default() }),
                );
            }
            let at = position(measure, event.onset)?;
            let value = core(WrittenValue::try_from(event.value))?;
            let event_id = if event.grace.is_none() {
                Some(core(EventId::new(alloc.id()))?)
            } else {
                None
            };
            let mut notes = Vec::new();
            for source in event.notes {
                let id = core(NoteId::new(alloc.id()))?;
                alloc.associations.push(Association {
                    note: id,
                    event: event_id,
                    location: source.location,
                });
                let note = make_note(&source, id, assignment)?;
                if source.tie_start || source.tie_stop {
                    let tie_error = |message| Issue::new("invalidTie", message).at(source.location);
                    if event.grace.is_some() {
                        return Err(tie_error(
                            "Ties on grace notes are outside the import profile.",
                        ));
                    }
                    let key = (
                        note.sounding().ok_or_else(|| {
                            tie_error("Ties on unpitched sounds are outside the import profile.")
                        })?,
                        note.fingering(),
                    );
                    if source.tie_stop {
                        let from = open_ties
                            .remove(&key)
                            .ok_or_else(|| tie_error("A tie stop has no matching predecessor."))?;
                        alloc.ties.push(Tie::new(from, id));
                        candidate.loss(
                            "tieDisplay",
                            "The editor cannot draw the preserved tie.",
                            Some(source.location),
                        );
                    }
                    if source.tie_start && open_ties.insert(key, id).is_some() {
                        return Err(tie_error(
                            "Overlapping ties on the same note are outside the import profile.",
                        ));
                    }
                }
                notes.push(note);
            }
            if let Some(grace) = event.grace {
                if event.length.checked()? != Rational::ZERO {
                    return Err(Issue::new(
                        "graceDuration",
                        "A grace event cannot advance the written cursor.",
                    ));
                }
                let kind = if grace.slashed {
                    GraceKind::Acciaccatura
                } else {
                    GraceKind::Appoggiatura
                };
                grace_events.push(core(GraceEvent::chord(
                    core(GraceEventId::new(alloc.id()))?,
                    at,
                    grace.sequence,
                    kind,
                    value,
                    notes,
                ))?);
                candidate.loss(
                    "graceDisplay",
                    "The editor cannot draw this preserved grace note.",
                    Some(Location {
                        measure,
                        voice: number,
                        ..Location::default()
                    }),
                );
            } else if let Some(event_id) = event_id {
                if event.length.checked()? != value.length().value() {
                    return Err(Issue::new(
                        "rhythmMismatch",
                        "Written value and effective duration disagree.",
                    ));
                }
                normal.push(if notes.is_empty() {
                    core(Event::rest(event_id, at, value))?
                } else {
                    core(Event::chord(event_id, at, value, notes))?
                });
            }
        }
        if !open_ties.is_empty() {
            return Err(Issue::new(
                "invalidTie",
                "A tie start has no matching continuation.",
            ));
        }
        result.push(core(
            core(Voice::new(core(VoiceNumber::new(number))?, normal))?
                .with_grace_events(grace_events),
        )?);
    }
    Ok(result)
}

fn staff(
    mut data: StaffData,
    assignment: &InstrumentAssignment,
    measures: usize,
    alloc: &mut Allocation,
    candidate: &mut Candidate,
    mut defer: Option<&mut DeferredGpDisplay>,
    scope: Location,
) -> Result<Staff, Issue> {
    let id = core(StaffId::new(alloc.id()))?;
    let voices = voices(&mut data, assignment, measures, alloc, candidate)?;
    let clefs = data
        .clefs
        .into_iter()
        .map(|(bar, onset, clef)| {
            let measure = measure_number(bar, measures)?;
            if onset != Fraction::ZERO {
                candidate.loss(
                    "clefDisplay",
                    "The editor cannot draw a mid-measure clef change.",
                    Some(Location {
                        measure,
                        ..Location::default()
                    }),
                );
            }
            Ok(ClefChange::new(position(measure, onset)?, clef.into()))
        })
        .collect::<Result<Vec<_>, Issue>>()?;
    let keys = data
        .keys
        .into_iter()
        .map(|(bar, fifths)| {
            Ok(KeyChange::new(
                measure_id(measure_number(bar, measures)?)?,
                core(KeySignature::new(fifths))?,
            ))
        })
        .collect::<Result<Vec<_>, Issue>>()?;
    let dynamics = data
        .dynamics
        .into_iter()
        .map(|(bar, onset, voice, dynamic)| {
            let measure = measure_number(bar, measures)?;
            let location = Location {
                measure,
                voice: voice.unwrap_or(0),
                ..scope
            };
            if let Some(display) = &mut defer {
                display.dynamics.push(location);
            } else {
                dynamic_display(candidate, location);
            }
            let voice = core(voice.map(VoiceNumber::new).transpose())?;
            Ok(DynamicMark::new(
                position(measure, onset)?,
                voice,
                dynamic.into(),
            ))
        })
        .collect::<Result<Vec<_>, Issue>>()?;
    let staff = core(Staff::new(id, voices))?;
    let staff = core(staff.with_clefs(clefs))?;
    let staff = core(staff.with_key_changes(keys))?;
    core(staff.with_dynamics(dynamics))
}

pub(in crate::import) fn project(
    data: ScoreData,
    candidate: &mut Candidate,
) -> Result<(Project, Vec<Association>), Issue> {
    if data.parts.is_empty() || data.parts.len() > PART_LIMIT {
        return Err(Issue::new(
            "partLimit",
            "A score must have between 1 and 32 parts.",
        ));
    }
    let qualification = candidate.gp_qualification.take();
    let marked_proof = qualification
        .as_ref()
        .and_then(|proof| proof.let_ring.as_ref());
    let notes = || {
        data.parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| staff.voices.values().flatten())
            .flat_map(|event| event.notes.iter().map(|note| (event.grace, note)))
    };
    let mark_location = notes().find_map(|(_, note)| note.let_ring.then_some(note.location));
    let marks_match = marked_proof.map_or(mark_location.is_none(), |proof| {
        proof.fits(candidate.source(), notes())
    });
    let qualification = qualification
        .as_ref()
        .filter(|proof| proof.fits(&data, candidate));
    let unsupported_mark = || {
        let issue = Issue::new(
            "gpLetRingProof",
            "The worker's Let ring marks require matching source proof and an editable GP7 or GP8 score.",
        );
        match mark_location {
            Some(location) => issue.at(location),
            None => issue,
        }
    };
    if !marks_match || marked_proof.is_some() && qualification.is_none() {
        return Err(unsupported_mark());
    }
    let multipart = data.parts.len() > 1;
    if multipart && qualification.is_none() {
        candidate.loss(
            "partDisplay",
            "Editing more than one part requires a qualified Guitar Pro 7 or 8 score.",
            None,
        );
    }
    let tail_measure = qualification
        .as_ref()
        .map(|proof| proof.proven_tail(&data))
        .transpose()?
        .flatten();
    let qualified =
        qualification.is_some_and(|proof| !proof.final_trailing_gap || tail_measure.is_some());
    let mut deferred = DeferredGpDisplay::default();
    let timeline = timeline(&data, candidate, qualified.then_some(&mut deferred))?;
    let mut parts = Vec::new();
    let mut alloc = Allocation::default();
    for (part_index, part) in data.parts.into_iter().enumerate() {
        if part.staves.is_empty() || part.staves.len() > STAFF_LIMIT {
            return Err(Issue::new(
                "staffLimit",
                "A part must have between 1 and 8 staves.",
            ));
        }
        let instrument = instrument(&part)?;
        let editable_guitar = instrument.fretted().is_some_and(|fretted| {
            if fretted.capo().fret() != 0 || fretted.tuning() != &Tuning::standard_guitar() {
                candidate.loss(
                    "tuningDisplay",
                    "The capo and alternate tuning are preserved. The editor does not draw them.",
                    None,
                );
            }
            fretted.tuning().open_strings().len() == 6
                && fretted.transposition() == Transposition::OCTAVE_DOWN
        });
        if !editable_guitar
            || part.staves.len() != 1
            || part
                .staves
                .iter()
                .any(|staff| staff.voices.len() != 1 || !staff.voices.contains_key(&1))
        {
            candidate.loss(
                "editorProfile",
                "Only a six-string octave-transposing guitar on one staff in voice 1 is editable.",
                None,
            );
        }
        if editable_guitar && part.staves.len() == 1 {
            let first_voice = part.staves[0].voices.get(&1);
            let mut occupied = vec![false; data.bars.len()];
            for event in first_voice
                .into_iter()
                .flatten()
                .filter(|event| event.grace.is_none())
            {
                if let Some(slot) = occupied.get_mut(usize::from(event.bar)) {
                    *slot = true;
                }
            }
            for (index, _) in occupied
                .iter()
                .enumerate()
                .filter(|&(_, occupied)| !occupied)
            {
                candidate.loss(
                    "emptyMeasure",
                    "Every editable measure needs explicit notes or written rests.",
                    Some(Location {
                        measure: index as u16 + 1,
                        ..Location::default()
                    }),
                );
            }
        }
        let mut staves = Vec::new();
        for (staff_index, staff_data) in part.staves.into_iter().enumerate() {
            let scope = if multipart {
                Location {
                    part: part_index as u16 + 1,
                    staff: staff_index as u8 + 1,
                    ..Location::default()
                }
            } else {
                Location::default()
            };
            staves.push(staff(
                staff_data,
                &instrument,
                data.bars.len(),
                &mut alloc,
                candidate,
                qualified.then_some(&mut deferred),
                scope,
            )?);
        }
        parts.push(core(Part::new(
            core(PartId::new(alloc.id()))?,
            instrument,
            staves,
        ))?);
    }
    let project_id = core(ProjectId::new(alloc.id()))?;
    let score = core(core(Score::new(parts))?.with_ties(alloc.ties))?;
    let mut project = core(Project::new(project_id, timeline, Some(score)))?;
    let locations: HashMap<_, _> = alloc
        .associations
        .iter()
        .map(|association| (association.note, association.location))
        .collect();
    let mut tail = None;
    for diagnostic in project.diagnostics() {
        use librecompose_project_core::Diagnostic::*;
        let (code, message, note) = match *diagnostic {
            FingeringConflict { note } => (
                "fingeringConflict",
                "The source pitch contradicts its string, fret, tuning or capo. Both are preserved for review.",
                Some(note),
            ),
            FretOutOfRange { note } => (
                "fretRange",
                "The source stop is outside the editor's fretboard.",
                Some(note),
            ),
            StringConflict { note, .. } => (
                "stringConflict",
                "The source assigns overlapping notes to one string.",
                Some(note),
            ),
            UnmappedPercussionSound { note, .. } => (
                "unmappedPercussion",
                "This named sound has no MIDI mapping.",
                Some(note),
            ),
            IncompleteVoice { measure, .. } if Some(measure) == tail_measure => {
                tail = Some(Location {
                    part: 1,
                    staff: 1,
                    voice: 1,
                    measure: data.bars.len() as u16,
                    element: 0,
                });
                continue;
            }
            IncompleteMeasure { .. } | IncompleteVoice { .. } => {
                incomplete_rhythm(candidate, None);
                continue;
            }
        };
        let location = note.and_then(|id| locations.get(&id).copied());
        candidate.loss(code, message, location);
    }
    if qualified && candidate.report.editable {
        if let (Some(location), [written]) = (deferred.tempo, project.timeline().written_tempos()) {
            let timeline = core(project.timeline().clone().with_written_tempos(Vec::new()))?
                .with_tempo(TempoMap::constant(written.mark()));
            project = core(Project::new(project_id, timeline, project.score().cloned()))?;
            candidate
                .report
                .capabilities
                .retain(|name| name != "writtenTempo");
            candidate
                .report
                .capabilities
                .push("openingPlaybackTempo".into());
            candidate.warning(
                "gpTempoAppearance",
                "The opening quarter-note rate is kept for playback. The printed metronome marking, visibility and any tempo label are omitted.",
                Some(location),
            );
        }
        deferred.dynamics.dedup_by_key(|location| location.part);
        for location in deferred.dynamics {
            candidate.warning(
                "gpDynamicsAppearance",
                "The uniform written dynamics are kept for playback. The editor leaves their printed symbols behind.",
                Some(location),
            );
        }
        if let Some(location) = tail {
            candidate.warning(
                "gpTrailingGap",
                "The last measure ends with unfilled time. The editor keeps that gap distinct from a written rest.",
                Some(location),
            );
        }
    } else {
        if let Some(location) = deferred.tempo {
            tempo_display(candidate, location);
        }
        for location in deferred.dynamics {
            dynamic_display(candidate, location);
        }
        if tail.is_some() {
            incomplete_rhythm(candidate, tail);
        }
    }
    if let Some(proof) = marked_proof {
        if !candidate.report.editable {
            return Err(unsupported_mark());
        }
        candidate.report.capabilities.push("letRing".into());
        candidate.warning(
            "gpLetRingPreview",
            "Let ring is retained on the marked notes. Preview can extend it only within the performed bar, up to a same-string attack or silence.",
            proof.tones.first().map(|tone| tone.location),
        );
    }
    Ok((project, alloc.associations))
}
