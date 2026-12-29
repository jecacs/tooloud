//! Standard MIDI File projection of a checked score's performed order.

use librecompose_playback_plan::{Diagnostic, Error, PartRoute, Route, ScorePlan, Slot};
use librecompose_project_core::{PerformancePosition, Rational, SampleRate, TimeSignature};

use super::{
    grid::{ByteSink, ExactGrid, units},
    model::{Issue, Issues, Location, Source},
};

const MAX_DIVISION: u16 = 0x7fff;
const PREFERRED_DIVISION: u32 = 480;
const MAX_DELTA: u64 = 0x0fff_ffff;

pub(super) fn encode(source: &Source<'_>, issues: &mut Issues) -> Result<Vec<u8>, Issue> {
    let parts = source.project.score().ok_or_else(plan_issue)?.parts();
    if parts.len() != source.sounding_parts.len() {
        return Err(plan_issue());
    }
    let mut routes = Vec::new();
    let mut tracks = Vec::with_capacity(parts.len() + 1);
    tracks.push(Vec::new());
    for (index, (part, &sounding)) in parts.iter().zip(&source.sounding_parts).enumerate() {
        let channel = u8::try_from(index).map_err(|_| plan_issue())?;
        if sounding {
            routes.push(PartRoute {
                part: part.id(),
                route: Route {
                    slot: Slot::First,
                    channel,
                },
            });
        }
        let label = source.part_label(index);
        let length = u8::try_from(label.len())
            .ok()
            .filter(|&length| length < 128)
            .ok_or_else(plan_issue)?;
        let mut name = vec![0xff, 0x03, length];
        name.extend_from_slice(label.as_bytes());
        tracks.push(vec![Event {
            at: PerformancePosition::ORIGIN,
            message: Message::TrackName(name),
            location: Location::default(),
        }]);
    }
    let rate = SampleRate::new(48_000).map_err(|_| plan_issue())?;
    let plan = ScorePlan::compile(source.project, source.session, rate, &routes, &[], &[])
        .map_err(|error| match error {
            Error::Bound(_) => Issue::new(
                "midiPlanLimit",
                "The score exceeds the MIDI playback planning limit.",
                Location::default(),
            ),
            Error::NoteRange(note) => span_issue(source.note_location(note.note)),
            _ => plan_issue(),
        })?;
    for diagnostic in plan.diagnostics() {
        match *diagnostic {
            // The checked source validated that these signs and visits agree.
            Diagnostic::RepeatMarksIgnored(_) if !source.sections.is_empty() => {}
            Diagnostic::SuppressedAttack { attack, .. } => issues.add(
                "midiSuppressedAttack",
                "MIDI omits a separate attack for an overlapping note of the same pitch on this part.",
                source.note_location(attack.note),
            )?,
            _ => return Err(plan_issue()),
        }
    }

    conductor(source, &plan, &mut tracks[0], issues)?;
    for hold in plan.holds() {
        let location = hold
            .contributors
            .first()
            .and_then(|&index| plan.notes().get(index))
            .and_then(|note| note.segments.first())
            .map_or_else(Location::default, |segment| {
                source.note_location(segment.id.note)
            });
        // The exact grid preserves this strict onset/release ordering in ticks.
        if hold.start >= hold.end || hold.first_frame >= hold.end_frame || hold.end > plan.end() {
            return Err(span_issue(location));
        }
        if hold.route.slot != Slot::First
            || hold.dead
            || hold.key > 127
            || !(1..=127).contains(&hold.velocity)
        {
            return Err(plan_issue());
        }
        let channel = hold.route.channel;
        let track = tracks
            .get_mut(usize::from(channel) + 1)
            .ok_or_else(plan_issue)?;
        track.push(Event {
            at: hold.start,
            message: Message::NoteOn([0x90 | channel, hold.key, hold.velocity]),
            location,
        });
        track.push(Event {
            at: hold.end,
            message: Message::NoteOff([0x80 | channel, hold.key, 0]),
            location,
        });
    }

    for track in &mut tracks[1..] {
        // Keep score order within attacks and within releases at the same tick.
        track.sort_by_key(|event| (event.at, matches!(event.message, Message::NoteOn(_))));
    }
    let mut grid = ExactGrid::new(u32::from(MAX_DIVISION));
    for track in &mut tracks {
        track.push(Event {
            at: plan.end(),
            message: Message::End,
            location: Location::default(),
        });
        for event in &*track {
            grid.include(event.at.quarters(), event.location)?;
        }
    }
    let division = grid.resolution(PREFERRED_DIVISION);
    encode_tracks(ByteSink::new(), &tracks, division)
}

struct Event {
    at: PerformancePosition,
    message: Message,
    location: Location,
}

impl Event {
    fn tick(&self, division: u32) -> Result<u64, Issue> {
        units(self.at.quarters(), division, self.location)
    }
}

enum Message {
    NoteOff([u8; 3]),
    NoteOn([u8; 3]),
    Meter([u8; 7]),
    Tempo([u8; 6]),
    TrackName(Vec<u8>),
    End,
}

impl Message {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::NoteOff(bytes) | Self::NoteOn(bytes) => bytes,
            Self::Meter(bytes) => bytes,
            Self::Tempo(bytes) => bytes,
            Self::TrackName(bytes) => bytes,
            Self::End => &[0xff, 0x2f, 0],
        }
    }
}

fn conductor(
    source: &Source<'_>,
    plan: &ScorePlan,
    track: &mut Vec<Event>,
    issues: &mut Issues,
) -> Result<(), Issue> {
    let mut tempo = None;
    let mut meter = None;
    for context in plan.contexts() {
        let qpm = context.tempo.quarters_per_minute();
        let signature = context.meter.ok_or_else(plan_issue)?;
        let location = source.bar_location(context.occurrence.measure());
        if tempo != Some(qpm) {
            let (micros, rounded) = micros_per_quarter(qpm).ok_or_else(|| {
                Issue::new(
                    "midiTempoRange",
                    "A tempo is outside the MIDI microseconds-per-quarter range.",
                    location,
                )
            })?;
            if rounded {
                issues.add(
                    "midiTempoRounded",
                    "MIDI stores this tempo rounded to the nearest microsecond per quarter note.",
                    location,
                )?;
            }
            let [_, high, middle, low] = micros.to_be_bytes();
            track.push(Event {
                at: context.at,
                message: Message::Tempo([0xff, 0x51, 3, high, middle, low]),
                location,
            });
            tempo = Some(qpm);
        }
        if meter != Some(signature) {
            track.push(Event {
                at: context.at,
                message: Message::Meter(meter_message(signature)),
                location,
            });
            meter = Some(signature);
        }
    }
    Ok(())
}

fn micros_per_quarter(qpm: Rational) -> Option<(u32, bool)> {
    let divisor = u128::try_from(qpm.numerator()).ok()?;
    if divisor == 0 {
        return None;
    }
    let dividend = u128::from(qpm.denominator()).checked_mul(60_000_000)?;
    let micros = u32::try_from(dividend.checked_add(divisor / 2)? / divisor).ok()?;
    (1..=0xff_ffff)
        .contains(&micros)
        .then_some((micros, !dividend.is_multiple_of(divisor)))
}

fn meter_message(meter: TimeSignature) -> [u8; 7] {
    let numerator = meter.numerator();
    let denominator = meter.denominator();
    let clocks = if denominator == 8 && matches!(numerator, 6 | 9 | 12) {
        36
    } else {
        24
    };
    [
        0xff,
        0x58,
        4,
        numerator,
        denominator.trailing_zeros() as u8,
        clocks,
        8,
    ]
}

fn encode_tracks(
    mut output: ByteSink,
    tracks: &[Vec<Event>],
    division: u32,
) -> Result<Vec<u8>, Issue> {
    let division_bytes = u16::try_from(division)
        .ok()
        .filter(|&division| (1..=MAX_DIVISION).contains(&division))
        .ok_or_else(verification_issue)?
        .to_be_bytes();
    let track_count = u16::try_from(tracks.len()).map_err(|_| verification_issue())?;
    let mut header = *b"MThd\x00\x00\x00\x06\x00\x01\x00\x00\x00\x00";
    header[10..12].copy_from_slice(&track_count.to_be_bytes());
    header[12..14].copy_from_slice(&division_bytes);
    output.extend(&header)?;

    for track in tracks {
        let mut chunk = ByteSink::new();
        let mut previous = 0;
        for event in track {
            let tick = event.tick(division)?;
            let delta = tick
                .checked_sub(previous)
                .and_then(Vlq::new)
                .ok_or_else(|| {
                    Issue::new(
                        "midiDelta",
                        "The distance between events exceeds the MIDI delta-time range.",
                        event.location,
                    )
                })?;
            chunk.extend(delta.bytes())?;
            chunk.extend(event.message.bytes())?;
            previous = tick;
        }
        let length = u32::try_from(chunk.len()).map_err(|_| verification_issue())?;
        output.extend(b"MTrk")?;
        output.extend(&length.to_be_bytes())?;
        output.extend(chunk.as_slice())?;
    }

    let mut chunks = output
        .as_slice()
        .strip_prefix(&header)
        .ok_or_else(verification_issue)?;
    for track in tracks {
        chunks = verify_track(chunks, track, division).ok_or_else(verification_issue)?;
    }
    if !chunks.is_empty() {
        return Err(verification_issue());
    }
    Ok(output.into_bytes())
}

/// Reads back the encoded chunk boundaries, canonical deltas and exact messages.
fn verify_track<'a>(input: &'a [u8], track: &[Event], division: u32) -> Option<&'a [u8]> {
    let input = input.strip_prefix(b"MTrk")?;
    let (length, input) = input.split_at_checked(4)?;
    let length = usize::try_from(u32::from_be_bytes(length.try_into().ok()?)).ok()?;
    let (mut bytes, remainder) = input.split_at_checked(length)?;
    let mut tick = 0u64;
    let (end, events) = track.split_last()?;
    if !matches!(end.message, Message::End) {
        return None;
    }
    for event in events.iter().chain(std::iter::once(end)) {
        let (delta, tail) = read_delta(bytes)?;
        tick = tick.checked_add(delta)?;
        if tick != event.tick(division).ok()? {
            return None;
        }
        bytes = tail.strip_prefix(event.message.bytes())?;
    }
    bytes.is_empty().then_some(remainder)
}

struct Vlq {
    bytes: [u8; 4],
    first: usize,
}

impl Vlq {
    fn new(mut delta: u64) -> Option<Self> {
        if delta > MAX_DELTA {
            return None;
        }
        let mut bytes = [0; 4];
        let mut first = 3;
        bytes[first] = (delta & 0x7f) as u8;
        delta >>= 7;
        while delta != 0 {
            first -= 1;
            bytes[first] = 0x80 | (delta & 0x7f) as u8;
            delta >>= 7;
        }
        Some(Self { bytes, first })
    }

    fn bytes(&self) -> &[u8] {
        &self.bytes[self.first..]
    }
}

fn read_delta(mut bytes: &[u8]) -> Option<(u64, &[u8])> {
    if bytes.first() == Some(&0x80) {
        return None;
    }
    let mut delta = 0;
    for _ in 0..4 {
        let (&byte, tail) = bytes.split_first()?;
        bytes = tail;
        delta = (delta << 7) | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Some((delta, bytes));
        }
    }
    None
}

fn plan_issue() -> Issue {
    Issue::new(
        "midiPlan",
        "The score contains performance information this MIDI export cannot represent.",
        Location::default(),
    )
}

fn span_issue(location: Location) -> Issue {
    Issue::new(
        "midiNoteSpan",
        "A sounding note has no valid duration in the MIDI performance.",
        location,
    )
}

fn verification_issue() -> Issue {
    Issue::new(
        "midiVerification",
        "The generated MIDI data did not pass verification.",
        Location::default(),
    )
}

#[cfg(test)]
mod tests;
