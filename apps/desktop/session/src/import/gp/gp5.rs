//! Positive eligibility check for ordinary Guitar Pro 5 guitar scores.
//!
//! The format-specific reader owns interpretation and runs first to keep its
//! source-located tie refusals. Here a bounded cursor verifies the fields that
//! could otherwise be defaulted, ignored or normalized before projection.

use std::cmp::Ordering;

use super::super::{Issue, Location};
use super::{
    MAX_PROJECTION, Review, binary_version, problem,
    projection::{Bar, Beat, Score},
};

const STANDARD_TUNING: [u8; 6] = [64, 59, 55, 50, 45, 40];
const WHOLE_TICKS: u32 = 256;

pub(super) struct Profile {
    pub(super) review: Review,
    pub(super) qualified: bool,
    pub(super) opening_quarter_bpm: Option<u16>,
    pub(super) allow_trailing_gap: bool,
}

pub(super) fn review(bytes: &[u8], score: &Score) -> Result<Profile, Issue> {
    match check(bytes, score) {
        Ok(facts) => {
            let mut review = Review::default();
            review.warnings.push(problem(
                "gpPresentation",
                "The GP5 document's page setup, labels, MIDI instrument and other presentation choices are omitted.",
            ));
            Ok(Profile {
                review,
                qualified: true,
                opening_quarter_bpm: facts.opening_quarter_bpm,
                allow_trailing_gap: facts.allow_trailing_gap,
            })
        }
        Err(Refusal::Contradiction(issue)) => Err(issue),
        Err(Refusal::Unsupported(issue)) => Ok(Profile {
            review: Review {
                losses: vec![issue],
                ..Review::default()
            },
            qualified: false,
            opening_quarter_bpm: None,
            allow_trailing_gap: false,
        }),
    }
}

struct Facts {
    opening_quarter_bpm: Option<u16>,
    allow_trailing_gap: bool,
}

#[derive(Clone, Copy)]
struct MasterBar {
    meter: [u8; 2],
    key: i8,
    minor: bool,
}

#[derive(Debug)]
enum Refusal {
    Unsupported(Issue),
    Contradiction(Issue),
}

impl Refusal {
    fn at(self, location: Location) -> Self {
        match self {
            Self::Unsupported(issue) => Self::Unsupported(issue.at(location)),
            Self::Contradiction(issue) => Self::Contradiction(issue.at(location)),
        }
    }
}

fn unsupported(detail: &'static str) -> Refusal {
    Refusal::Unsupported(problem("gpProfile", detail))
}

fn plain(condition: bool, detail: &'static str) -> Result<(), Refusal> {
    condition.then_some(()).ok_or_else(|| unsupported(detail))
}

fn agrees(condition: bool) -> Result<(), Refusal> {
    condition.then_some(()).ok_or_else(|| {
        Refusal::Contradiction(problem(
            "gpReaderDisagrees",
            "The pinned GP5 reader disagrees with the verified binary score.",
        ))
    })
}

fn check(bytes: &[u8], score: &Score) -> Result<Facts, Refusal> {
    let v510 = match binary_version(bytes) {
        Some("5.00") => false,
        Some("5.10") => true,
        _ => {
            return Err(unsupported(
                "This GP5 binary version is outside the editable profile.",
            ));
        }
    };
    let mut input = Input(bytes);
    input.take(31)?;
    let (bpm, header_key) = header(&mut input, v510)?;
    let channels = input.take(64 * 12)?;
    for _ in 0..19 {
        plain(
            input.u16()? == u16::MAX,
            "GP5 navigation jumps are review-only.",
        )?;
    }
    input.one_of(
        &[&[0; 4]],
        "Unverified GP5 navigation fields are review-only.",
    )?;
    let count = input.i32()?;
    plain(
        (1..=1000).contains(&count),
        "The GP5 bar count exceeds the editable profile.",
    )?;
    plain(
        input.i32()? == 1,
        "The editable GP5 profile needs one guitar track.",
    )?;
    let mut masters = Vec::with_capacity(count as usize);
    let mut master = MasterBar {
        meter: [4, 4],
        key: 0,
        minor: false,
    };
    for index in 0..count as usize {
        master = master_bar(&mut input, master, index == 0)
            .map_err(|error| error.at(location(index, 1, 0)))?;
        if index == 0 {
            plain(
                header_key == 0 || header_key == i32::from(master.key),
                "Conflicting GP5 header and opening bar keys are review-only.",
            )?;
        }
        masters.push(master);
    }
    let (program, frets) = track(&mut input, v510, channels)?;
    agrees(
        score.bars.len() == masters.len()
            && score.tuning == STANDARD_TUNING
            && score.capo == 0
            && i32::from(score.program) == program,
    )?;

    let mut events = 0;
    let mut allow_trailing_gap = false;
    for (index, (bar, master)) in score.bars.iter().zip(masters).enumerate() {
        let rhythm = check_bar(&mut input, bar, master, index, frets, bpm, &mut events)?;
        let trailing_gap = rhythm.is_lt();
        plain(
            !rhythm.is_gt() && (!trailing_gap || index + 1 == score.bars.len()),
            "GP5 rhythm is incomplete or overfull outside the allowed final tail.",
        )
        .map_err(|error| error.at(location(index, 1, 0)))?;
        alternate_voice(&mut input).map_err(|error| error.at(location(index, 2, 1)))?;
        allow_trailing_gap = trailing_gap;
    }
    plain(
        input.0.is_empty(),
        "GP5 binary data follows the verified last voice.",
    )?;
    Ok(Facts {
        opening_quarter_bpm: bpm,
        allow_trailing_gap,
    })
}

fn header(input: &mut Input<'_>, v510: bool) -> Result<(Option<u16>, i32), Refusal> {
    for _ in 0..9 {
        input.pascal()?;
    }
    let notices = input.i32()?;
    plain(
        (0..=1000).contains(&notices),
        "The GP5 notice list exceeds the editable profile.",
    )?;
    for _ in 0..notices {
        input.pascal()?;
    }
    input.i32()?; // Lyrics route. Empty slots are harmless.
    for _ in 0..5 {
        input.i32()?; // First bar.
        plain(input.i32()? == 0, "GP5 lyrics are review-only.")?;
    }
    if v510 {
        input.one_of(
            &[&[100, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]],
            "Custom GP5 master sound settings are review-only.",
        )?;
    }
    input.take(30)?; // Page dimensions, margins, scale and visibility.
    for _ in 0..10 {
        input.pascal()?;
    }
    input.pascal()?; // Tempo label.
    let bpm = input.i32()?;
    plain(
        (0..=u16::MAX as i32).contains(&bpm),
        "The GP5 opening tempo is invalid.",
    )?;
    if v510 {
        plain(
            input.u8()? <= 1,
            "The GP5 tempo visibility field is invalid.",
        )?;
    }
    let key = input.i32()?;
    plain(
        input.u8()? == 0,
        "GP5 header octave changes are review-only.",
    )?;
    Ok(((bpm != 0).then_some(bpm as u16), key))
}

fn master_bar(
    input: &mut Input<'_>,
    mut bar: MasterBar,
    first: bool,
) -> Result<MasterBar, Refusal> {
    let flags = input.u8()?;
    plain(
        flags & !0x43 == 0,
        "GP5 repeats, barline changes and section markers are review-only.",
    )?;
    plain(
        !first || flags & 3 == 3,
        "The opening GP5 meter is not explicitly encoded.",
    )?;
    if flags & 1 != 0 {
        bar.meter[0] = input.u8()?;
    }
    if flags & 2 != 0 {
        bar.meter[1] = input.u8()?;
    }
    plain(
        bar.meter[0] != 0 && matches!(bar.meter[1], 1 | 2 | 4 | 8 | 16 | 32 | 64),
        "The GP5 meter is outside the editable profile.",
    )?;
    if flags & 0x40 != 0 {
        bar.key = input.u8()? as i8;
        let mode = input.u8()?;
        plain(
            (-7..=7).contains(&bar.key) && mode <= 1,
            "The GP5 key is outside the editable profile.",
        )?;
        bar.minor = mode == 1;
    }
    if flags & 3 != 0 {
        input.take(4)?; // Beam grouping is presentational.
    }
    input.one_of(
        &[&[0; 3]],
        "GP5 alternate endings or swing are review-only.",
    )?;
    Ok(bar)
}

fn track(input: &mut Input<'_>, v510: bool, channels: &[u8]) -> Result<(i32, u8), Refusal> {
    let flags = input.u8()?;
    plain(
        flags & !0x88 == 0,
        "GP5 track flags affect the guitar or its playback.",
    )?;
    input.fixed_pascal(40)?;
    plain(
        input.i32()? == 6,
        "The editable GP5 profile needs six strings.",
    )?;
    for string in STANDARD_TUNING {
        plain(
            input.i32()? == i32::from(string),
            "Custom GP5 guitar tuning is review-only.",
        )?;
    }
    // The string count proves the seventh slot is unused. GP5.10 writes -1
    // there, while zero-filled GP5.00 records use 0.
    plain(
        matches!(input.i32()?, -1 | 0),
        "An unused GP5 tuning slot contains data.",
    )?;
    plain(
        [input.i32()?, input.i32()?, input.i32()?] == [1, 1, 2],
        "Custom GP5 MIDI routing is review-only.",
    )?;
    let mut selected = Input(&channels[..12]);
    let program = selected.i32()?;
    plain(
        (24..=31).contains(&program),
        "The selected GP5 instrument is outside the guitar profile.",
    )?;
    selected.one_of(
        &[&[13, 8, 0, 0, 0, 0, 0, 0]],
        "Custom GP5 channel settings are review-only.",
    )?;
    let frets = input.i32()?;
    plain(
        (1..=36).contains(&frets) && input.i32()? == 0,
        "Unsupported GP5 fretboard or capo.",
    )?;
    input.take(4)?; // Track color.
    plain(
        input.u8()? & !0x67 == 0,
        "Unverified GP5 staff display flags are review-only.",
    )?;
    plain(
        input.u8()? <= 1,
        "GP5 automatic MIDI effects are review-only.",
    )?;
    input.one_of(
        &[&[0; 3]],
        "GP5 accentuation, MIDI bank or humanization changes are review-only.",
    )?;
    input.one_of(&[&[0; 4]], "GP5 custom clef placement is review-only.")?;
    input.one_of(
        &[
            &[0; 20],
            &[
                0, 0, 0, 0, 100, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 255, 3,
            ],
        ],
        "Unverified GP5 track settings are review-only.",
    )?;
    input.one_of(
        &[&[0; 16], &[255; 16]],
        "Custom GP5 sound banks are review-only.",
    )?;
    if v510 {
        input.one_of(&[&[0; 4]], "GP5 track equalization is review-only.")?;
        plain(
            input.pascal()?.is_empty() && input.pascal()?.is_empty(),
            "GP5 track effects are review-only.",
        )?;
    }
    Ok((program, frets as u8))
}

fn check_bar(
    input: &mut Input<'_>,
    bar: &Bar,
    master: MasterBar,
    index: usize,
    frets: u8,
    bpm: Option<u16>,
    events: &mut usize,
) -> Result<Ordering, Refusal> {
    let header = location(index, 1, 0);
    agrees(
        bar.meter == master.meter
            && (bar.key, bar.minor) == (master.key, master.minor)
            && !bar.pickup
            && !bar.repeat_start
            && bar.repeat_count == 0,
    )
    .map_err(|error| error.at(header))?;
    let tempo_agrees = if index == 0 {
        let expected = bpm.unwrap_or(120);
        let count = if bpm.is_some() { 2 } else { 1 };
        bar.tempo.len() == count
            && bar
                .tempo
                .iter()
                .all(|&(rate, ratio)| (rate, ratio) == (expected, 0.0))
    } else {
        bar.tempo.is_empty()
    };
    agrees(tempo_agrees).map_err(|error| error.at(header))?;
    plain(
        input.u8()? == 0,
        "An unverified GP5 bar separator is review-only.",
    )?;
    let beats = input.i32()?;
    plain(
        (1..=100).contains(&beats),
        "The first GP5 voice needs ordinary notes or rests.",
    )
    .map_err(|error| error.at(header))?;
    agrees(bar.beats.len() == beats as usize).map_err(|error| error.at(header))?;
    let mut elapsed = 0;
    for (ordinal, beat) in bar.beats.iter().enumerate() {
        *events += 1 + beat.notes.len();
        plain(
            *events <= MAX_PROJECTION,
            "The GP5 score exceeds the projected event limit.",
        )?;
        elapsed += check_beat(input, beat, frets)
            .map_err(|error| error.at(location(index, 1, ordinal as u32 + 1)))?;
    }
    let nominal = u32::from(master.meter[0]) * WHOLE_TICKS / u32::from(master.meter[1]);
    Ok(elapsed.cmp(&nominal))
}

fn check_beat(input: &mut Input<'_>, beat: &Beat, frets: u8) -> Result<u32, Refusal> {
    let flags = input.u8()?;
    plain(
        flags & !0x41 == 0,
        "GP5 beat effects, text, tuplets or playback changes are review-only.",
    )?;
    let rest = flags & 0x40 != 0;
    if rest {
        plain(
            input.u8()? == 2,
            "An empty GP5 beat in the first voice is review-only.",
        )?;
    }
    let duration = input.u8()? as i8;
    plain(
        (-2..=4).contains(&duration),
        "An invalid GP5 duration cannot become a reader-default quarter.",
    )?;
    let base = 1_u16 << (duration + 2);
    let dots = flags & 1;
    let strings = input.u8()?;
    plain(
        strings & 0x81 == 0 && (!rest || strings == 0),
        "The GP5 string mask contradicts its guitar or rest.",
    )?;
    plain(
        rest || strings != 0,
        "A GP5 beat with an empty string mask needs explicit rest status.",
    )?;
    agrees(!beat.empty && beat.base == base && beat.dots == dots && beat.tuplet.is_none())?;
    let mut projected = beat.notes.iter();
    for (index, &open) in STANDARD_TUNING.iter().enumerate() {
        if strings & (0x40 >> index) == 0 {
            continue;
        }
        plain(
            input.u8()? == 0x20,
            "A GP5 note must include a fret and use only ordinary-note flags for editing.",
        )?;
        plain(
            input.u8()? == 1,
            "A non-ordinary GP5 note cannot become an attack.",
        )?;
        let fret = input.u8()?;
        plain(
            fret <= frets,
            "A dead or unavailable GP5 fret cannot become an ordinary note.",
        )?;
        plain(input.u8()? == 0, "GP5 note overrides are review-only.")?;
        agrees(projected.next().is_some_and(|note| {
            note.string == index as u8 + 1
                && note.fret == fret
                && note.sounding == open + fret
                && note.written == open + fret + 12
                && note.accidental == 0
                && note.matches_mark(None)
        }))?;
    }
    agrees(projected.next().is_none())?;
    let display = input.u16()?;
    plain(
        display & !0x000f == 0,
        "GP5 octave markings or unverified beat flags are review-only.",
    )?;
    let ticks = WHOLE_TICKS / u32::from(base);
    Ok(ticks + ticks * u32::from(dots) / 2)
}

fn alternate_voice(input: &mut Input<'_>) -> Result<(), Refusal> {
    const MESSAGE: &str = "The second GP5 voice is neither absent nor an empty placeholder.";
    match input.i32()? {
        0 => Ok(()),
        1 => {
            input.one_of(&[&[0x40, 0]], MESSAGE)?;
            let duration = input.u8()? as i8;
            plain((-2..=4).contains(&duration), MESSAGE)?;
            input.one_of(&[&[0; 3]], MESSAGE)
        }
        _ => Err(unsupported(MESSAGE)),
    }
}

fn location(bar: usize, voice: u8, element: u32) -> Location {
    Location {
        part: 1,
        staff: 1,
        voice,
        measure: bar as u16 + 1,
        element,
    }
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], Refusal> {
        let (field, remaining) = self
            .0
            .split_at_checked(count)
            .ok_or_else(|| unsupported("The GP5 raw structure is incomplete."))?;
        self.0 = remaining;
        Ok(field)
    }

    fn u8(&mut self) -> Result<u8, Refusal> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, Refusal> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn i32(&mut self) -> Result<i32, Refusal> {
        let bytes = self.take(4)?;
        Ok(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn pascal(&mut self) -> Result<&'a [u8], Refusal> {
        let length = usize::try_from(self.i32()?).unwrap_or(0);
        plain(
            (1..=256).contains(&length),
            "A GP5 metadata length is outside the editable profile.",
        )?;
        let field = self.take(length)?;
        plain(
            usize::from(field[0]) + 1 == length,
            "GP5 metadata lengths disagree.",
        )?;
        Ok(&field[1..])
    }

    fn fixed_pascal(&mut self, width: usize) -> Result<(), Refusal> {
        plain(
            usize::from(self.u8()?) <= width,
            "A GP5 track label has an invalid length.",
        )?;
        self.take(width)?;
        Ok(())
    }

    fn one_of(&mut self, choices: &[&[u8]], detail: &'static str) -> Result<(), Refusal> {
        plain(choices.contains(&self.take(choices[0].len())?), detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::gp::projection::Note;

    #[test]
    fn unsupported_note_flags_do_not_guess_a_technique() {
        let beat = Beat {
            beat_text: None,
            empty: false,
            base: 4,
            dots: 0,
            tuplet: None,
            ticks: None,
            dynamic: None,
            vibrato: None,
            pick: None,
            notes: vec![Note {
                string: 1,
                fret: 0,
                sounding: 64,
                written: 76,
                accidental: 0,
                let_ring: false,
                palm_mute: false,
                dead: false,
                staccato: false,
                accentuated: 0,
                tie: None,
                vibrato: None,
                transition: None,
                bend: None,
            }],
        };
        let bytes = [0, 0, 0x40, 0x20, 1, 0, 0, 0, 0];
        assert_eq!(check_beat(&mut Input(&bytes), &beat, 22).unwrap(), 64);

        let mut bytes = bytes;
        bytes[3] = 0x30;
        let failure = check_beat(&mut Input(&bytes), &beat, 22).unwrap_err();
        let Refusal::Unsupported(issue) = failure else {
            panic!("Expected a review-only note flag refusal, got {failure:?}");
        };
        assert_eq!(issue.code, "gpProfile");
        assert_eq!(
            issue.message,
            "A GP5 note must include a fret and use only ordinary-note flags for editing."
        );
    }
}
