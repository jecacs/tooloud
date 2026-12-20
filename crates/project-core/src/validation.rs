//! Whole-candidate validation of a project.
//!
//! Validation runs once, when a project is built. It walks the score in a fixed
//! order, so the same candidate always yields the same first error and the same
//! diagnostics. A structural problem rejects the candidate. A playability
//! finding becomes a diagnostic of the accepted project.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::identity::IdentityValue;
use crate::{
    Diagnostic, Event, EventId, InstrumentAssignment, LocalOffset, Measure, MeasureId, Media, Note,
    NoteId, OrdinaryLength, Part, PartId, Project, Score, SpelledPitch, Staff, StaffId,
    StringNumber, StructureError, Timeline, Track, Voice, VoiceSlot,
};

/// What validation finds in a valid candidate.
pub(crate) struct Findings {
    /// Playability findings in a fixed order.
    pub(crate) diagnostics: Vec<Diagnostic>,
    /// The largest identity value of any measure, part, staff, event or note.
    pub(crate) largest_identity: u128,
}

/// Validates a score against its timeline and returns what it finds.
pub(crate) fn validate(
    timeline: &Timeline,
    score: Option<&Score>,
    media: &Media,
) -> Result<Findings, StructureError> {
    let mut validator = Validator::new(timeline);
    for part in score.iter().flat_map(|score| score.parts()) {
        validator.part(part)?;
    }
    validator.media(timeline, media)?;
    Ok(Findings {
        diagnostics: validator.diagnostics,
        largest_identity: validator.largest_identity,
    })
}

/// Returns whether an event that ends at `end` fits a measure.
///
/// The end is exclusive, so an event may end exactly at the bar line.
pub(crate) fn fits_measure(end: LocalOffset, measure_length: OrdinaryLength) -> bool {
    end.value() <= measure_length.value()
}

/// Returns whether an event at `onset` may follow an event of the same voice
/// and measure that ends at `previous_end`.
///
/// Events of one voice never overlap. They may touch, because an end is
/// exclusive.
pub(crate) fn follows(previous_end: LocalOffset, onset: LocalOffset) -> bool {
    onset >= previous_end
}

/// What the instrument of a part derives for one of its notes.
pub(crate) struct NoteFacts {
    pub(crate) written: SpelledPitch,
    /// Playability findings in a fixed order: the fretboard range first,
    /// then a conflict between pitch and fingering. Empty for most notes, so
    /// it rarely allocates.
    pub(crate) diagnostics: Vec<Diagnostic>,
}

/// Derives the written pitch and the playability of a note on an instrument.
///
/// Validation and note descriptions both call this function, so they apply
/// the same rules.
pub(crate) fn note_facts(
    instrument: &InstrumentAssignment,
    note: &Note,
) -> Result<NoteFacts, StructureError> {
    let fingering = note.fingering();
    let stopped = instrument.stopped_pitch_number(fingering).ok_or(
        StructureError::StringNotOnInstrument {
            note: note.id(),
            string: fingering.string(),
            string_count: instrument.tuning().open_strings().len(),
        },
    )?;
    let written = written_pitch(instrument, note)?;
    // Imported music may exceed the fretboard or name a stop that does not
    // sound the stored pitch. Both stay representable: they are reported,
    // never corrected or rejected.
    let mut diagnostics = Vec::new();
    if !instrument.fits_fretboard(fingering.fret()) {
        diagnostics.push(Diagnostic::FretOutOfRange { note: note.id() });
    }
    // An ordinary note sounds the pitch its string and fret stop.
    if stopped != u16::from(note.sounding().midi()) {
        diagnostics.push(Diagnostic::FingeringConflict { note: note.id() });
    }
    Ok(NoteFacts {
        written,
        diagnostics,
    })
}

/// Derives the written pitch, or checks the override that respells it.
///
/// This is the written pitch that notation shows. Edits compare a request
/// with it to tell a confirmation from a respelling.
pub(crate) fn written_pitch(
    instrument: &InstrumentAssignment,
    note: &Note,
) -> Result<SpelledPitch, StructureError> {
    let sounding = note.sounding();
    match note.written_override() {
        None => instrument
            .written_pitch(sounding)
            .ok_or(StructureError::UnrepresentableWrittenPitch { note: note.id() }),
        // An override may change the spelling, never the pitch itself.
        Some(written) if i32::from(written.midi()) == instrument.written_pitch_number(sounding) => {
            Ok(written)
        }
        Some(written) => Err(StructureError::WrittenOverrideMismatch {
            note: note.id(),
            written,
        }),
    }
}

/// The state of one validation pass: identities seen and diagnostics found.
struct Validator<'a> {
    /// Each measure with its index in the grid. Built once per pass, so a
    /// lookup does not scan the timeline for every event.
    measures: HashMap<MeasureId, (usize, &'a Measure)>,
    parts: HashSet<PartId>,
    staves: HashSet<StaffId>,
    events: HashSet<EventId>,
    notes: HashSet<NoteId>,
    diagnostics: Vec<Diagnostic>,
    largest_identity: u128,
    /// The strings that the notes of the current part use.
    strings: Vec<StringUse>,
    /// The string conflicts found so far in the whole project.
    string_conflicts: usize,
}

/// When one note sounds on one string of its instrument.
struct StringUse {
    measure: usize,
    string: StringNumber,
    onset: LocalOffset,
    end: LocalOffset,
    note: NoteId,
}

impl<'a> Validator<'a> {
    /// Checks the sources and clips: unique identities, a clip plays a source
    /// the project holds and stays within its frames, and a link names an
    /// occurrence the form still starts where the link says.
    fn media(&mut self, timeline: &Timeline, media: &Media) -> Result<(), StructureError> {
        let mut sources = HashMap::with_capacity(media.sources().len());
        for source in media.sources() {
            if sources.insert(source.id(), source.frames()).is_some() {
                return Err(StructureError::DuplicateSource(source.id()));
            }
            self.saw(source.id());
        }
        let mut tracks = HashSet::new();
        let mut clips = HashSet::new();
        for track in media.tracks() {
            if !tracks.insert(track.id()) {
                return Err(StructureError::DuplicateTrack(track.id()));
            }
            self.saw(track.id());
            if track.clips().len() > Track::MAX_CLIPS {
                return Err(StructureError::TooManyClips(track.id()));
            }
            for clip in track.clips() {
                if !clips.insert(clip.id()) {
                    return Err(StructureError::DuplicateClip(clip.id()));
                }
                self.saw(clip.id());
                let &frames = sources
                    .get(&clip.source())
                    .ok_or(StructureError::MissingSource {
                        clip: clip.id(),
                        source: clip.source(),
                    })?;
                if !clip.range().fits(frames) {
                    return Err(StructureError::RangeBeyondSource {
                        clip: clip.id(),
                        end: clip.range().end(),
                        frames,
                    });
                }
                if let Some(link) = clip.link()
                    && !link.holds(timeline)
                {
                    return Err(StructureError::StaleOccurrenceLink {
                        clip: clip.id(),
                        occurrence: link.occurrence(),
                    });
                }
            }
        }
        Ok(())
    }

    fn new(timeline: &'a Timeline) -> Self {
        let measures = timeline
            .measures()
            .iter()
            .enumerate()
            .map(|(index, measure)| (measure.id(), (index, measure)))
            .collect();
        let largest_identity = timeline
            .measures()
            .iter()
            .map(|measure| measure.id().value().get())
            .max()
            .unwrap_or(0);
        Self {
            measures,
            parts: HashSet::new(),
            staves: HashSet::new(),
            events: HashSet::new(),
            notes: HashSet::new(),
            diagnostics: Vec::new(),
            largest_identity,
            strings: Vec::new(),
            string_conflicts: 0,
        }
    }

    /// Records an identity value, so new identities are issued after it.
    fn saw(&mut self, identity: impl IdentityValue) {
        self.largest_identity = self.largest_identity.max(identity.value().get());
    }

    fn part(&mut self, part: &Part) -> Result<(), StructureError> {
        if !self.parts.insert(part.id()) {
            return Err(StructureError::DuplicatePart(part.id()));
        }
        self.saw(part.id());
        for staff in part.staves() {
            self.staff(part.instrument(), staff)?;
        }
        let strings = std::mem::take(&mut self.strings);
        let conflicts = string_conflicts(strings, part.id(), &mut self.string_conflicts)?;
        self.diagnostics.extend(conflicts);
        Ok(())
    }

    fn staff(
        &mut self,
        instrument: &InstrumentAssignment,
        staff: &Staff,
    ) -> Result<(), StructureError> {
        if !self.staves.insert(staff.id()) {
            return Err(StructureError::DuplicateStaff(staff.id()));
        }
        self.saw(staff.id());
        let mut numbers = HashSet::new();
        for voice in staff.voices() {
            let slot = VoiceSlot::new(staff.id(), voice.number());
            if !numbers.insert(voice.number()) {
                return Err(StructureError::DuplicateVoice(slot));
            }
            self.voice(instrument, slot, voice)?;
        }
        Ok(())
    }

    fn voice(
        &mut self,
        instrument: &InstrumentAssignment,
        slot: VoiceSlot,
        voice: &Voice,
    ) -> Result<(), StructureError> {
        let mut previous: Option<(usize, &Event)> = None;
        for event in voice.events() {
            let index = self.event(instrument, event)?;
            if let Some((previous_index, previous_event)) = previous {
                // A later measure always follows the previous event, because
                // every event fits within its own measure.
                let follows = match index.cmp(&previous_index) {
                    Ordering::Greater => true,
                    Ordering::Equal => follows(previous_event.end(), event.position().offset()),
                    Ordering::Less => false,
                };
                if !follows {
                    return Err(StructureError::EventOutOfSequence {
                        voice: slot,
                        previous: previous_event.id(),
                        event: event.id(),
                    });
                }
            }
            previous = Some((index, event));
        }
        Ok(())
    }

    /// Checks one event and its notes. Returns the grid index of its measure.
    fn event(
        &mut self,
        instrument: &InstrumentAssignment,
        event: &Event,
    ) -> Result<usize, StructureError> {
        if !self.events.insert(event.id()) {
            return Err(StructureError::DuplicateEvent(event.id()));
        }
        self.saw(event.id());
        let measure_id = event.position().measure();
        let &(index, measure) =
            self.measures
                .get(&measure_id)
                .ok_or(StructureError::MissingMeasure {
                    event: event.id(),
                    measure: measure_id,
                })?;
        if !fits_measure(event.end(), measure.actual_length()) {
            return Err(StructureError::MeasureOverflow {
                event: event.id(),
                position: event.position(),
                end: event.end(),
                measure_length: measure.actual_length(),
            });
        }
        for note in event.notes() {
            if !self.notes.insert(note.id()) {
                return Err(StructureError::DuplicateNote(note.id()));
            }
            self.saw(note.id());
            self.diagnostics
                .extend(note_facts(instrument, note)?.diagnostics);
            self.strings.push(StringUse {
                measure: index,
                string: note.fingering().string(),
                onset: event.position().offset(),
                end: event.end(),
                note: note.id(),
            });
        }
        Ok(index)
    }
}

/// Finds the notes of one instrument that sound on the same string at once.
///
/// Every event fits its own measure, so only notes of one measure can
/// overlap. Sorting by measure, string and onset brings the notes of each
/// string together in time order. A note then conflicts with every earlier
/// note on its string that still sounds. The sort is stable, so notes that
/// start together keep score order and the findings are deterministic.
///
/// The project's count of pairs, `found`, is checked against
/// [`Project::MAX_STRING_CONFLICTS`] before each note adds its pairs. Every
/// note scanned while it still sounds adds one pair, so the work after the
/// sort stays within the number of notes plus the limit, and a part past the
/// limit fails with [`StructureError::TooManyStringConflicts`] instead of an
/// incomplete list.
fn string_conflicts(
    mut strings: Vec<StringUse>,
    part: PartId,
    found: &mut usize,
) -> Result<Vec<Diagnostic>, StructureError> {
    strings.sort_by_key(|used| (used.measure, used.string.get(), used.onset));
    let mut conflicts = Vec::new();
    let mut sounding: Vec<&StringUse> = Vec::new();
    for current in &strings {
        sounding.retain(|earlier| {
            earlier.measure == current.measure
                && earlier.string == current.string
                && !follows(earlier.end, current.onset)
        });
        *found += sounding.len();
        if *found > Project::MAX_STRING_CONFLICTS {
            return Err(StructureError::TooManyStringConflicts {
                part,
                limit: Project::MAX_STRING_CONFLICTS,
            });
        }
        conflicts.extend(sounding.iter().map(|earlier| Diagnostic::StringConflict {
            note: current.note,
            other: earlier.note,
        }));
        sounding.push(current);
    }
    Ok(conflicts)
}
