//! Original guitar, piano and generated PCM for the shared Too Loud example.

use std::{
    fs::{self, DirBuilder},
    io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use librecompose_project_core::*;
use librecompose_project_io::{Edit, Effect, Intent, Original, SaveStart, VersionId, Writer};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

pub struct TempProject(PathBuf);

impl TempProject {
    pub fn new() -> io::Result<Self> {
        loop {
            let number = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("tooloud-p1-{}-{number}", std::process::id()));
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                Err(error) => return Err(error),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempProject {
    fn drop(&mut self) {
        fs::remove_dir_all(self.path()).expect("clean up owned fixture");
    }
}

const LARGE_ID: u128 = 1 << 119;

pub fn g1() -> NoteId {
    NoteId::new(LARGE_ID + 900).unwrap()
}

pub fn g1_event() -> EventId {
    EventId::new(LARGE_ID + 800).unwrap()
}

pub fn bar(number: u128) -> MeasureId {
    MeasureId::new(LARGE_ID + number).unwrap()
}

pub fn at(number: u128, quarters: i64) -> MeasurePosition {
    MeasurePosition::new(bar(number), LocalOffset::new(rational(quarters)).unwrap())
}

pub fn quarter() -> WrittenValue {
    WrittenValue::new(NoteValue::Quarter, 0).unwrap()
}

pub fn voice() -> VoiceSlot {
    VoiceSlot::new(
        StaffId::new(LARGE_ID + 101).unwrap(),
        VoiceNumber::new(1).unwrap(),
    )
}

pub fn op(number: u128) -> OperationId {
    OperationId::new(LARGE_ID + number).unwrap()
}

pub fn fret(number: u8) -> Intent {
    Intent::Edit(vec![Edit::ChangeFret {
        note: g1(),
        fingering: stop(1, number),
        key: KeySignature::new(1).unwrap(),
    }])
}

fn rational(integer: i64) -> Rational {
    Rational::new(integer, 1).unwrap()
}

fn pitch(step: Step, chromatic: Alteration, octave: i8) -> SpelledPitch {
    SpelledPitch::new(step, chromatic, octave).unwrap()
}

fn stop(string: u8, fret: u8) -> Fingering {
    Fingering::new(StringNumber::new(string).unwrap(), Fret::new(fret))
}

fn source(number: u128) -> SourceId {
    SourceId::new(LARGE_ID + 2000 + number).unwrap()
}

pub fn rate(hertz: u32) -> SampleRate {
    SampleRate::new(hertz).unwrap()
}

fn position(quarter: i64) -> PerformancePosition {
    PerformancePosition::new(rational(quarter))
}

fn tempo(qpm: i64) -> TempoMark {
    TempoMark::quarter(rational(qpm)).unwrap()
}

fn staff(number: u128, clef: Clef, events: Vec<Event>) -> Staff {
    Staff::new(
        StaffId::new(LARGE_ID + number).unwrap(),
        [Voice::new(VoiceNumber::new(1).unwrap(), events).unwrap()],
    )
    .unwrap()
    .with_clefs([ClefChange::new(at(1, 0), clef)])
    .unwrap()
}

pub struct Fixture {
    pub project: Project,
    take: Vec<u8>,
    phrase: Vec<u8>,
}

impl Fixture {
    #[allow(dead_code)]
    pub fn shared(initial_tempo: i64) -> Self {
        Self::new(initial_tempo, false)
    }

    #[allow(dead_code)]
    pub fn repeated() -> Self {
        Self::new(120, true)
    }

    fn new(initial_tempo: i64, repeat: bool) -> Self {
        let meter = TimeSignature::new(4, 4).unwrap();
        let bars = if repeat { 4 } else { 8 };
        let mut timeline =
            Timeline::new((1..=bars).map(|id| Measure::with_time_signature(bar(id), meter)))
                .unwrap()
                .with_tempo(
                    TempoMap::new([
                        TempoChange::new(position(0), tempo(initial_tempo)),
                        TempoChange::new(position(16), tempo(96)),
                    ])
                    .unwrap(),
                );
        if repeat {
            timeline = timeline
                .with_form([1, 2, 3, 4, 1, 2, 3, 4].map(bar))
                .unwrap();
        }

        let natural = Alteration::Natural;
        let g1 = Note::fretted(g1(), pitch(Step::E, natural, 4), stop(1, 0));
        let g1 = Event::new(g1_event(), at(1, 0), quarter(), g1).unwrap();
        let rest = Event::rest(EventId::new(LARGE_ID + 801).unwrap(), at(1, 1), quarter()).unwrap();
        let chord = Event::chord(
            EventId::new(LARGE_ID + 802).unwrap(),
            at(1, 2),
            WrittenValue::with_tuplet(NoteValue::Quarter, 1, TupletRatio::TRIPLET).unwrap(),
            [
                Note::fretted(
                    NoteId::new(LARGE_ID + 901).unwrap(),
                    pitch(Step::E, natural, 4),
                    stop(1, 0),
                ),
                Note::fretted(
                    NoteId::new(LARGE_ID + 902).unwrap(),
                    pitch(Step::B, natural, 3),
                    stop(2, 0),
                ),
            ],
        )
        .unwrap();
        let guitar_staff = staff(101, Clef::TrebleOctaveDown, vec![g1, rest, chord])
            .with_key_changes([KeyChange::new(bar(1), KeySignature::new(1).unwrap())])
            .unwrap();
        let guitar = Part::new(
            PartId::new(LARGE_ID + 201).unwrap(),
            InstrumentAssignment::standard_guitar(Capo::NONE).unwrap(),
            [guitar_staff],
        )
        .unwrap();

        let piano_note = |id, step, octave| {
            Note::pitched(
                NoteId::new(LARGE_ID + id).unwrap(),
                pitch(step, natural, octave),
            )
        };
        let upper = Event::chord(
            EventId::new(LARGE_ID + 803).unwrap(),
            at(2, 0),
            quarter(),
            [
                piano_note(903u128, Step::C, 4),
                piano_note(904u128, Step::E, 4),
            ],
        )
        .unwrap();
        let lower = Event::new(
            EventId::new(LARGE_ID + 804).unwrap(),
            at(2, 0),
            quarter(),
            piano_note(905u128, Step::C, 3),
        )
        .unwrap();
        let explicit = Note::pitched(
            NoteId::new(LARGE_ID + 906).unwrap(),
            pitch(Step::C, Alteration::Sharp, 4),
        )
        .with_written_override(pitch(Step::D, Alteration::Flat, 4))
        .unwrap();
        let explicit = Event::new(
            EventId::new(LARGE_ID + 805).unwrap(),
            at(2, 1),
            quarter(),
            explicit,
        )
        .unwrap();
        let piano = Part::new(
            PartId::new(LARGE_ID + 202).unwrap(),
            InstrumentAssignment::piano(),
            [
                staff(102, Clef::Treble, vec![upper, explicit]),
                staff(103, Clef::Bass, vec![lower]),
            ],
        )
        .unwrap();

        let take_frames = if repeat { 768_000 } else { 480_000 };
        let take = Source::new(source(1), rate(48_000), take_frames).unwrap();
        let phrase = Source::new(source(2), rate(44_100), 88_200).unwrap();
        let clip = |id, source: &Source, length, anchor| {
            Clip::new(
                ClipId::new(LARGE_ID + id).unwrap(),
                source.id(),
                SourceRange::new(SourceFrame::new(0), SourceFrame::new(length)).unwrap(),
                anchor,
            )
        };
        let continuous = clip(
            1100u128,
            &take,
            if repeat { take_frames } else { 96_000 },
            Anchor::Elapsed(ElapsedTime::from_seconds(rational(if repeat {
                0
            } else {
                8
            }))),
        );
        let occurrence = if repeat {
            Occurrence::new(bar(2), 2)
        } else {
            Occurrence::new(bar(5), 1)
        }
        .unwrap();
        let start = timeline.start_of(occurrence).unwrap();
        let looped = clip(1101u128, &phrase, phrase.frames(), Anchor::Beat(start))
            .with_link(OccurrenceLink::new(occurrence, start));
        let track =
            Track::new(TrackId::new(LARGE_ID + 1234).unwrap(), [continuous, looped]).unwrap();
        let media = Media::new([take, phrase], [track]).unwrap();
        let project = Project::with_media(
            ProjectId::new(LARGE_ID + 500).unwrap(),
            timeline,
            Some(Score::new([guitar, piano]).unwrap()),
            media,
        )
        .unwrap();

        Self {
            project,
            take: wav(&take, 1),
            phrase: wav(&phrase, 2),
        }
    }

    pub fn originals(&self) -> [Original<'_>; 2] {
        [
            Original {
                source: source(1),
                name: "media-take.wav",
                channels: &[7],
                bytes: &self.take,
            },
            Original {
                source: source(2),
                name: "media-phrase.wav",
                channels: &[3, 1],
                bytes: &self.phrase,
            },
        ]
    }
}

fn wav(source: &Source, channels: u16) -> Vec<u8> {
    let alignment = channels * 2;
    let size = u32::try_from(source.frames()).unwrap() * u32::from(alignment);
    let mut wav = Vec::with_capacity(44 + size as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + size).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&source.rate().hertz().to_le_bytes());
    wav.extend_from_slice(&(source.rate().hertz() * u32::from(alignment)).to_le_bytes());
    wav.extend_from_slice(&alignment.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&size.to_le_bytes());
    for sample in 0..size / 2 {
        wav.extend_from_slice(&((sample % 71) as i16 - 35).to_le_bytes());
    }
    wav
}

pub fn save(writer: &mut Writer, number: u128) -> VersionId {
    let request = writer.save_request(op(number)).unwrap();
    let SaveStart::Captured(ticket) = writer.begin_save(&request).unwrap() else {
        panic!("fresh save")
    };
    let Effect::Saved(version) = writer.finish_save(&ticket).unwrap().effect else {
        panic!("saved")
    };
    version
}

pub fn create_versions(path: &Path) -> (VersionId, VersionId, SessionId) {
    let fixture = Fixture::shared(120);
    let mut writer = Writer::create(path, fixture.project.clone(), &fixture.originals()).unwrap();
    assert_eq!(writer.journal_settings().unwrap(), ("wal".into(), 2));
    let before = save(&mut writer, 1);
    writer.submit(&writer.request(op(2), fret(2))).unwrap();
    let after = save(&mut writer, 3);
    assert_eq!(writer.history(), (1, 0));
    let session = writer.session();
    writer.close_clean().unwrap();
    (before, after, session)
}

pub fn inspect_versions(
    path: &Path,
    before: VersionId,
    after: VersionId,
    previous_session: SessionId,
) {
    let writer = Writer::open(path).unwrap();
    assert_ne!(writer.session(), previous_session);
    assert!(writer.recovery_offer().is_none());
    assert_eq!(writer.history(), (0, 0));
    assert_eq!(writer.current_version(), Some(after));
    assert_eq!(writer.versions(None, 8).unwrap(), [before, after]);
    let v1 = writer.version(before).unwrap();
    let v2 = writer.version(after).unwrap();
    assert_ne!(v1.digest, v2.digest);
    assert_eq!(v1.project.revision(), Revision::INITIAL);
    assert_eq!(v2.project.revision(), Revision::new(1));
    assert_eq!(
        v1.project.identity_watermark(),
        v2.project.identity_watermark()
    );
    assert_eq!(writer.current(), Some(&v2.project));
    let old = v1.project.describe_note(g1()).unwrap();
    let new = v2.project.describe_note(g1()).unwrap();
    assert_eq!(old.note, new.note);
    assert_eq!(old.event, g1_event());
    assert_eq!(new.event, old.event);
    assert_eq!(old.written(), Some(pitch(Step::E, Alteration::Natural, 5)));
    assert_eq!(new.written(), Some(pitch(Step::F, Alteration::Sharp, 5)));
    assert_eq!(old.sounding(), Some(pitch(Step::E, Alteration::Natural, 4)));
    assert_eq!(new.sounding(), Some(pitch(Step::F, Alteration::Sharp, 4)));
    assert_eq!((old.midi(), new.midi()), (Some(64), Some(66)));
    assert_eq!(
        (old.fingering(), new.fingering()),
        (Some(stop(1, 0)), Some(stop(1, 2)))
    );
    println!(
        "V1 {} written E5, sounding E4 (64), string 1 fret 0",
        hex(&before.to_bytes())
    );
    println!(
        "V2 {} written F♯5, sounding F♯4 (66), string 1 fret 2",
        hex(&after.to_bytes())
    );
    println!(
        "same event {}, same note {}, V2 current, new session, Undo 0 and Redo 0",
        hex(&old.event.to_bytes()),
        hex(&old.note.to_bytes())
    );
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut output = String::new();
    for byte in bytes {
        write!(output, "{byte:02x}").unwrap();
    }
    output
}

pub fn unhex<const N: usize>(text: &str) -> [u8; N] {
    assert_eq!(text.len(), N * 2);
    assert!(text.bytes().all(|b| b.is_ascii_hexdigit()));
    let mut output = [0; N];
    for (index, byte) in output.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).unwrap();
    }
    output
}
