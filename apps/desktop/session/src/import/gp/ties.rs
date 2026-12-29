//! Evidence for ordinary directed ties in explicitly versioned GPIF scores.

use std::collections::BTreeMap;

use librecompose_project_core::{Rational, SpelledPitch, Transposition};
use serde::{Deserialize, Serialize};

use crate::Stop;

use super::super::{
    Issue, Location, Source, SourceFormat,
    build::{Fraction, GP_TRACK_LIMIT, GpElectricSetup, ScoreData},
    xml::Node,
};
use super::{
    MAX_PROJECTION, Pitch,
    preflight::{Gpif, Note, complete_bar},
    problem,
};

#[derive(Clone, Copy, Default)]
pub(super) struct Role {
    pub origin: bool,
    pub destination: bool,
}

impl Role {
    pub fn is_present(self) -> bool {
        self.origin || self.destination
    }
}

// Compare this count against the number of reached, checked note definitions.
// A direct marker on an unused definition is still a source declaration.
pub(super) fn declarations(node: &Node, explicit_modern_version: bool) -> usize {
    usize::from(node.name.rsplit(':').next() == Some("Tie"))
        + usize::from(node.attribute("Tie").is_some())
        + usize::from(explicit_modern_version && node.has_qualified_attribute("Tie"))
        + node
            .children
            .iter()
            .map(|child| declarations(child, explicit_modern_version))
            .sum::<usize>()
}

pub(super) fn read_role(note: &Node, explicit_modern_version: bool) -> Result<Role, Issue> {
    let bad = || {
        problem(
            "gpTie",
            "A GP7 or GP8 ordinary note needs one empty Tie with literal origin and destination roles.",
        )
    };
    let marker = note.child("Tie");
    if declarations(note, explicit_modern_version) != usize::from(marker.is_some()) {
        return Err(bad());
    }
    let Some(marker) = marker else {
        return Ok(Role::default());
    };
    if !explicit_modern_version
        || !marker.has_exact_attributes(&["origin", "destination"])
        || !marker.children.is_empty()
        || !marker.text().is_empty()
    {
        return Err(bad());
    }
    let checked = |name| match marker.attribute(name) {
        Some("true") => Ok(true),
        Some("false") => Ok(false),
        _ => Err(bad()),
    };
    let role = Role {
        origin: checked("origin")?,
        destination: checked("destination")?,
    };
    if !role.is_present() {
        return Err(bad());
    }
    Ok(role)
}

pub(super) fn stop_error(role: Role, message: &'static str) -> Issue {
    problem(if role.is_present() { "gpTie" } else { "gpStop" }, message)
}

pub(super) fn source_error(message: &'static str, at: Location) -> Issue {
    problem("gpTie", message).at(at)
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Address {
    part: u16,
    staff: u8,
    voice: u8,
    measure: u16,
    beat: u32,
    string: u8,
}

impl Address {
    pub fn new(location: Location, string: u8) -> Self {
        Self {
            part: location.part,
            staff: location.staff,
            voice: location.voice,
            measure: location.measure,
            beat: location.element,
            string,
        }
    }

    pub(super) fn location(self) -> Location {
        Location {
            part: self.part,
            staff: self.staff,
            voice: self.voice,
            measure: self.measure,
            element: self.beat,
        }
    }

    pub(super) fn string(self) -> u8 {
        self.string
    }

    fn same_lane(self, other: Self) -> bool {
        (self.part, self.staff, self.voice, self.string)
            == (other.part, other.staff, other.voice, other.string)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Links {
    previous: Option<Address>,
    next: Option<Address>,
}

impl Links {
    fn role(self) -> Role {
        Role {
            origin: self.next.is_some(),
            destination: self.previous.is_some(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReaderTie {
    origin: bool,
    destination: bool,
    previous: Option<Address>,
    next: Option<Address>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Tone {
    at: Address,
    fret: u8,
    onset: Fraction,
    length: Fraction,
    written: Pitch,
    concert: Pitch,
    midi: Option<u8>,
    links: Links,
}

impl Tone {
    pub fn location(self) -> Location {
        self.at.location()
    }

    fn from_source(
        at: Address,
        note: Note,
        open: u8,
        capo: u8,
        onset: Rational,
        length: Rational,
    ) -> Result<Self, Issue> {
        let location = at.location();
        let written = note
            .written
            .ok_or_else(|| source_error("A GP tie needs an explicit written pitch.", location))?;
        let concert = note
            .concert
            .ok_or_else(|| source_error("A GP tie needs an explicit concert pitch.", location))?;
        let tone = Self {
            at,
            fret: note.fret,
            onset: onset.into(),
            length: length.into(),
            written,
            concert,
            midi: note.midi,
            links: Links::default(),
        };
        tone.check_pitch(open, capo)
            .map_err(|issue| issue.at(location))?;
        Ok(tone)
    }

    fn check_pitch(self, open: u8, capo: u8) -> Result<(), Issue> {
        let sounding = u16::from(open) + u16::from(capo) + u16::from(self.fret);
        if self.midi.is_some_and(|midi| u16::from(midi) != sounding) {
            return Err(problem(
                "gpFingeringConflict",
                "An encoded GP MIDI pitch disagrees with the source fingering.",
            ));
        }
        let concert = self.concert.spelled()?;
        let written = self.written.spelled()?;
        if u16::from(concert.midi()) != sounding || u16::from(written.midi()) != sounding + 12 {
            return Err(problem(
                "gpPitchConflict",
                "Encoded GP concert or written pitch contradicts the guitar stop.",
            ));
        }
        if Transposition::OCTAVE_DOWN.sounding_from_written(written) != Some(concert) {
            return Err(problem(
                "gpSpellingConflict",
                "Written and concert GP spellings disagree under octave transposition.",
            ));
        }
        Ok(())
    }

    fn same_stop_and_pitch(self, next: Self) -> bool {
        self.fret == next.fret && self.written == next.written && self.concert == next.concert
    }

    pub fn role(self) -> Role {
        self.links.role()
    }

    pub fn matches_reader(self, reader: ReaderTie) -> bool {
        let role = self.role();
        role.origin == reader.origin
            && role.destination == reader.destination
            && self.links.previous == reader.previous
            && self.links.next == reader.next
    }

    pub fn matches_note(self, stop: Option<Stop>, written: Option<SpelledPitch>) -> bool {
        stop == Some(Stop {
            string: self.at.string,
            fret: self.fret,
        }) && self
            .written
            .spelled()
            .is_ok_and(|pitch| Some(pitch) == written)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::import) struct GpTies {
    format: SourceFormat,
    version: String,
    content_id: String,
    tones: Vec<Tone>,
}

impl GpTies {
    pub(super) fn from_source(source: &Source, tracks: &[Gpif]) -> Result<Option<Self>, Issue> {
        let mut tones = Vec::new();
        for (index, track) in tracks.iter().enumerate() {
            if let Some(first) = first_tied_beat(track, index as u16 + 1) {
                if track.pickup
                    || track
                        .bars
                        .iter()
                        .any(|bar| bar.repeat_start || bar.repeat_count != 0)
                {
                    return Err(source_error("GP ties require ordinary linear form.", first));
                }
                read_track(track, first.part, &mut tones)?;
            }
        }
        let Some(first) = tones.first() else {
            return Ok(None);
        };
        let version = source.modern_gp_version().ok_or_else(|| {
            source_error(
                "GP ties require an explicit GP7 or GP8 version.",
                first.at.location(),
            )
        })?;
        Ok(Some(Self {
            format: source.format,
            version: version.to_owned(),
            content_id: source.content_id.clone(),
            tones,
        }))
    }

    pub(super) fn first_location(&self) -> Location {
        self.tones[0].at.location()
    }

    pub(super) fn by_address(&self) -> BTreeMap<Address, Tone> {
        self.tones
            .iter()
            .copied()
            .map(|tone| (tone.at, tone))
            .collect()
    }

    /// Called after the common GP qualification has verified the staff, voice,
    /// event order and source locations. Recheck the additional tie evidence.
    pub(in crate::import) fn check(
        &self,
        data: &ScoreData,
        source: &Source,
        blank_start: Option<usize>,
    ) -> Result<(), Issue> {
        if self.format != source.format
            || source.modern_gp_version() != Some(self.version.as_str())
            || self.content_id != source.content_id
            || self.tones.is_empty()
            || self.tones.len() > MAX_PROJECTION
            || data.parts.len() > GP_TRACK_LIMIT
        {
            return Err(proof_error(None));
        }
        let claims = self.by_address();
        if self.tones.len() != claims.len() {
            return Err(proof_error(None));
        }
        let mut unconsumed = claims.clone();
        let mut occurrences = 0;
        for (index, part) in data.parts.iter().enumerate() {
            let at = Location {
                part: index as u16 + 1,
                staff: 1,
                voice: 1,
                ..Location::default()
            };
            let mut events = part.staves[0].voices[&1].iter().peekable();
            for (index, bar) in data
                .bars
                .iter()
                .enumerate()
                .take(blank_start.unwrap_or(data.bars.len()))
            {
                let mut at = Location {
                    measure: index as u16 + 1,
                    ..at
                };
                let mut end = Rational::ZERO;
                while let Some(event) = events.next_if(|event| usize::from(event.bar) == index) {
                    at.element += 1;
                    if Fraction::from(end) != event.onset {
                        return Err(proof_error(Some(at)));
                    }
                    end = end
                        .checked_add(event.length.checked()?)
                        .ok_or_else(|| proof_error(Some(at)))?;
                    occurrences += 1 + event.notes.len();
                    if occurrences > MAX_PROJECTION {
                        return Err(proof_error(Some(at)));
                    }
                    for note in event
                        .notes
                        .iter()
                        .filter(|note| note.tie_start || note.tie_stop)
                    {
                        let stop = note.stop.ok_or_else(|| proof_error(Some(at)))?;
                        let (open, claim) = stop
                            .string
                            .checked_sub(1)
                            .and_then(|string| part.tuning.get(usize::from(string)))
                            .and_then(|open| {
                                unconsumed
                                    .remove(&Address::new(at, stop.string))
                                    .map(|claim| (open, claim))
                            })
                            .ok_or_else(|| proof_error(Some(at)))?;
                        let open = open.spelled().ok_or_else(|| proof_error(Some(at)))?.midi();
                        let role = claim.role();
                        if note.location != at
                            || note.mark.is_some()
                            || role.origin != note.tie_start
                            || role.destination != note.tie_stop
                            || !claim.matches_note(
                                note.stop,
                                note.written.and_then(crate::Pitch::spelled),
                            )
                            || claim.onset != event.onset
                            || claim.length != event.length
                            || claim.check_pitch(open, part.capo).is_err()
                        {
                            return Err(proof_error(Some(at)));
                        }
                    }
                }
                if Fraction::from(end) != bar.length {
                    return Err(proof_error(Some(at)));
                }
            }
            if events.next().is_some() {
                return Err(proof_error(Some(at)));
            }
        }
        if let Some((at, _)) = unconsumed.first_key_value() {
            return Err(proof_error(Some(at.location())));
        }
        for tone in &self.tones {
            let invalid = || proof_error(Some(tone.at.location()));
            if let Some(before) = tone.links.previous
                && claims
                    .get(&before)
                    .is_none_or(|head| head.links.next != Some(tone.at))
            {
                return Err(invalid());
            }
            let Some(after) = tone.links.next else {
                continue;
            };
            let next = claims.get(&after).ok_or_else(invalid)?;
            let end = tone
                .onset
                .checked()?
                .checked_add(tone.length.checked()?)
                .ok_or_else(invalid)?;
            let adjacent = if tone.at.measure == after.measure {
                after.beat == tone.at.beat + 1 && Fraction::from(end) == next.onset
            } else {
                after.measure == tone.at.measure + 1
                    && after.beat == 1
                    && next.onset == Fraction::ZERO
                    && Fraction::from(end) == data.bars[usize::from(tone.at.measure - 1)].length
            };
            if !adjacent
                || !tone.at.same_lane(after)
                || next.links.previous != Some(tone.at)
                || !tone.same_stop_and_pitch(*next)
            {
                return Err(invalid());
            }
        }
        Ok(())
    }
}

fn first_tied_beat(track: &Gpif, part: u16) -> Option<Location> {
    track.bars.iter().enumerate().find_map(|(bar, source)| {
        let beat = source
            .beats
            .iter()
            .position(|beat| beat.notes.iter().any(|note| note.tie.is_present()))?;
        Some(Location {
            part,
            staff: 1,
            voice: 1,
            measure: bar as u16 + 1,
            element: beat as u32 + 1,
        })
    })
}

fn read_track(track: &Gpif, part: u16, tones: &mut Vec<Tone>) -> Result<(), Issue> {
    let mut previous = [None; GpElectricSetup::MAX_STRINGS];
    for (index, bar) in track.bars.iter().enumerate() {
        let at = Location {
            part,
            staff: 1,
            voice: 1,
            measure: index as u16 + 1,
            element: 0,
        };
        if !bar.blank {
            complete_bar(&bar.beats, bar.meter, false).map_err(|issue| issue.at(at))?;
        }
        let mut onset = Rational::ZERO;
        for (index, beat) in bar.beats.iter().enumerate() {
            let at = Location {
                element: index as u32 + 1,
                ..at
            };
            let (value, _) = beat.rhythm.written_value()?;
            let length = value.length().value();
            let mut used = [false; GpElectricSetup::MAX_STRINGS];
            let mut current = [None; GpElectricSetup::MAX_STRINGS];
            for &note in &beat.notes {
                let string = note
                    .physical_string(track.tuning.len())
                    .ok_or_else(|| source_error("A GP tie has no valid physical string.", at))?;
                let slot = usize::from(string - 1);
                if std::mem::replace(&mut used[slot], true) {
                    return Err(problem(
                        "gpStringConflict",
                        "A GP chord assigns two source tones to the same string.",
                    )
                    .at(at));
                }
                if note.tie.is_present() {
                    let address = Address::new(at, string);
                    let tone = Tone::from_source(
                        address,
                        note,
                        track.tuning[slot],
                        track.capo,
                        onset,
                        length,
                    )?;
                    current[slot] = Some((tones.len(), note.tie));
                    tones.push(tone);
                }
            }
            link_beats(previous, current, tones, at)?;
            previous = current;
            onset = onset
                .checked_add(length)
                .ok_or_else(|| source_error("A GP bar exceeds exact timing limits.", at))?;
        }
    }
    link_beats(
        previous,
        [None; GpElectricSetup::MAX_STRINGS],
        tones,
        Location::default(),
    )
}

type BeatTies = [Option<(usize, Role)>; GpElectricSetup::MAX_STRINGS];

fn link_beats(
    previous: BeatTies,
    current: BeatTies,
    tones: &mut [Tone],
    at: Location,
) -> Result<(), Issue> {
    for (before, after) in previous.into_iter().zip(current) {
        match (
            before.filter(|(_, role)| role.origin),
            after.filter(|(_, role)| role.destination),
        ) {
            (None, None) => {}
            (Some((a, _)), Some((b, _))) if tones[a].same_stop_and_pitch(tones[b]) => {
                tones[a].links.next = Some(tones[b].at);
                tones[b].links.previous = Some(tones[a].at);
            }
            (Some((a, _)), _) => {
                return Err(source_error(
                    "A GP tie origin needs a matching destination on the next written beat.",
                    tones[a].at.location(),
                ));
            }
            (_, Some(_)) => {
                return Err(source_error(
                    "A GP tie destination needs a matching origin on the previous written beat.",
                    at,
                ));
            }
        }
    }
    Ok(())
}

pub(in crate::import) fn proof_error(location: Option<Location>) -> Issue {
    let mut issue = problem(
        "gpTieProof",
        "Ordinary GP ties require matching source evidence for every written endpoint.",
    );
    issue.location = location;
    issue
}
