use super::*;

fn guitar(id: u8, program: u8) -> String {
    format!(
        r#"<Track id="{id}"><Name>Practice guitar {id}</Name>
        <GeneralMidi><Program>{program}</Program></GeneralMidi>
        <Transpose><Chromatic>0</Chromatic><Octave>-1</Octave></Transpose>
        <Staves><Staff><Properties><Property name="Tuning"><Pitches>40 45 50 55 59 64</Pitches></Property>
        </Properties></Staff></Staves></Track>"#
    )
}

fn exercise(version: &str, order: &str, second_guitar: &str, bars: &str) -> String {
    format!(
        r#"<GPIF>{version}<MasterTrack><Tracks>{order}</Tracks></MasterTrack>
        <Tracks>{second_guitar}{}</Tracks>
        <MasterBars><MasterBar><Key><AccidentalCount>0</AccidentalCount><Mode>Major</Mode></Key>
        <Time>4/4</Time><Bars>{bars}</Bars></MasterBar></MasterBars>
        <Bars><Bar id="0"><Clef>G2</Clef><Voices>0 -1 -1 -1</Voices></Bar>
        <Bar id="1"><Clef>G2</Clef><Voices>1 -1 -1 -1</Voices></Bar></Bars>
        <Voices><Voice id="0"><Beats>0 2 2 2</Beats></Voice>
        <Voice id="1"><Beats>1 1 2 2</Beats></Voice></Voices>
        <Beats><Beat id="0"><Rhythm ref="0"/><Dynamic>P</Dynamic><Notes>0</Notes></Beat>
        <Beat id="1"><Rhythm ref="0"/><Dynamic>F</Dynamic><Notes>1</Notes></Beat>
        <Beat id="2"><Rhythm ref="0"/></Beat></Beats>
        <Notes><Note id="0"><Properties>{}</Properties></Note>
        <Note id="1"><Properties>{}</Properties></Note></Notes>
        <Rhythms><Rhythm id="0"><NoteValue>Quarter</NoteValue></Rhythm></Rhythms></GPIF>"#,
        guitar(9, 24),
        stop(0, 64, "E"),
        stop(1, 65, "F"),
    )
}

fn stop(fret: u8, midi: u8, step: &str) -> String {
    format!(
        r#"<Property name="String"><String>5</String></Property>
        <Property name="Fret"><Fret>{fret}</Fret></Property>
        <Property name="Midi"><Number>{midi}</Number></Property>
        <Property name="ConcertPitch"><Pitch><Step>{step}</Step><Octave>5</Octave></Pitch></Property>
        <Property name="TransposedPitch"><Pitch><Step>{step}</Step><Octave>6</Octave></Pitch></Property>"#
    )
}

fn inspect(text: &str, format: SourceFormat) -> Result<Vec<Gpif>, Issue> {
    let source = crate::import::xml::read_tree(text.as_bytes()).unwrap();
    check(&source, format)
}

#[test]
fn explicit_gp7_and_gp8_follow_the_master_order() {
    for (version, format) in [("7", SourceFormat::Gp7), ("8.1.4", SourceFormat::Gp8)] {
        let version = format!("<GPVersion>{version}</GPVersion>");
        let input = exercise(&version, "9 3", &guitar(3, 25), "0 1");
        let source = Source::new(format, "exercise.gp", input.as_bytes());
        let tracks = inspect(&input, format).unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!((tracks[0].program, tracks[1].program), (24, 25));
        assert_eq!(tracks[0].bars[0].beats[0].notes[0].midi, Some(64));
        assert_eq!(tracks[1].bars[0].beats[0].notes[0].midi, Some(65));
        assert_eq!(tracks[1].bars[0].beats[1].notes[0].midi, Some(65));
        assert!(!std::ptr::eq(
            &tracks[1].bars[0].beats[0].notes[0],
            &tracks[1].bars[0].beats[1].notes[0],
        ));
        assert_eq!(
            tracks[0]
                .qualification(&source, 1, false, &mut Review::default())
                .unwrap()
                .0
                .dynamics,
            Some((DynamicData::P, 1))
        );
        assert_eq!(
            tracks[1]
                .qualification(&source, 2, false, &mut Review::default())
                .unwrap()
                .0
                .dynamics,
            Some((DynamicData::F, 2))
        );
        for (index, track) in tracks.iter().enumerate() {
            assert!(track.review.losses.is_empty());
            let expected = index as u16 + 1;
            let position = |issue: &&Issue| issue.location.unwrap().part == expected;
            assert_eq!(
                track
                    .review
                    .warnings
                    .iter()
                    .filter(position)
                    .filter(|issue| issue.code == "gpTrackLabel")
                    .count(),
                1
            );
        }

        let swapped = exercise(&version, "3 9", &guitar(3, 25), "1 0");
        let tracks = inspect(&swapped, format).unwrap();
        assert_eq!((tracks[0].program, tracks[1].program), (25, 24));
        assert_eq!(tracks[0].bars[0].beats[0].notes[0].midi, Some(65));
        assert_eq!(tracks[1].bars[0].beats[0].notes[0].midi, Some(64));
    }
}

#[test]
fn repeating_a_staff_bar_never_qualifies() {
    let input = exercise("<GPVersion>7</GPVersion>", "9 3", &guitar(3, 25), "0 0");
    assert!(inspect(&input, SourceFormat::Gp7).is_err());
}

fn gp7() -> String {
    exercise("<GPVersion>7</GPVersion>", "9 3", &guitar(3, 25), "0 1")
}

fn refuses(xml: &str, format: SourceFormat, code: &str, part: Option<u16>) {
    let issue = inspect(xml, format)
        .err()
        .expect("expected structural refusal");
    assert_eq!(issue.code, code, "{issue:?}");
    assert_eq!(
        issue.location.map(|location| location.part),
        part,
        "{issue:?}"
    );
}

#[test]
fn rejects_missing_and_duplicate_source_references() {
    for (from, to, code) in [
        ("<Tracks>9 3</Tracks>", "<Tracks>9 9</Tracks>", "gpIdentity"),
        (
            "<Tracks>9 3</Tracks>",
            "<Tracks>9 7</Tracks>",
            "gpReference",
        ),
        ("<Bars>0 1</Bars>", "<Bars>0</Bars>", "gpStructure"),
        ("<Bars>0 1</Bars>", "<Bars>0 8</Bars>", "gpReference"),
        ("<Bars>0 1</Bars>", "<Bars>0 0</Bars>", "gpBarReuse"),
        ("<Voices>1 -1", "<Voices>0 -1", "gpVoice"),
        ("<Beats>1 1 2 2", "<Beats>1 8 2 2", "gpReference"),
        ("<Notes>1</Notes>", "<Notes>1 9</Notes>", "gpReference"),
        ("<Notes>1</Notes>", "<Notes>1 1</Notes>", "gpNoteReuse"),
    ] {
        refuses(&gp7().replace(from, to), SourceFormat::Gp7, code, Some(2));
    }
    refuses(
        &gp7().replace("<Note id=\"1\">", "<Note id=\"0\">"),
        SourceFormat::Gp7,
        "gpIdentity",
        None,
    );
    refuses(
        &gp7().replace(
            "</Rhythms>",
            "<Rhythm id=\"7\"><NoteValue>Half</NoteValue></Rhythm></Rhythms>",
        ),
        SourceFormat::Gp7,
        "gpReference",
        None,
    );
}

#[test]
fn multipart_needs_an_explicit_matching_version_and_every_guitar() {
    for version in [
        "",
        "<Encoding><EncodingDescription>GP7</EncodingDescription></Encoding>",
        "<GPVersion>8</GPVersion>",
        "<GPVersion>7.</GPVersion>",
    ] {
        let xml = gp7().replace("<GPVersion>7</GPVersion>", version);
        refuses(&xml, SourceFormat::Gp7, "gpVersion", None);
    }
    for format in [SourceFormat::GpFamily, SourceFormat::Gp6] {
        refuses(&gp7(), format, "gpTrack", None);
    }
    refuses(
        &gp7().replace("<Program>25", "<Program>33"),
        SourceFormat::Gp7,
        "gpInstrument",
        Some(2),
    );
    refuses(
        &gp7().replacen("<Pitches>40", "<Pitches>39", 1),
        SourceFormat::Gp7,
        "gpTrackSetup",
        Some(2),
    );
    refuses(
        &gp7().replacen(
            "<Property name=\"Tuning\">",
            "<Property name=\"CapoFret\"><Fret>1</Fret></Property><Property name=\"Tuning\">",
            1,
        ),
        SourceFormat::Gp7,
        "gpTrackSetup",
        Some(2),
    );
}

#[test]
fn written_time_and_master_tempo_are_complete() {
    let xml = gp7();
    refuses(
        &xml.replace("<Beats>1 1 2 2", "<Beats>1 1 2"),
        SourceFormat::Gp7,
        "gpEmptyBeat",
        Some(2),
    );
    refuses(
        &xml.replace("<Beats>1 1 2 2", "<Beats>1 1 2 2 2"),
        SourceFormat::Gp7,
        "gpBarOverflow",
        Some(2),
    );
    let tempo = |position| {
        format!(
            "<Automations><Automation><Type>Tempo</Type><Bar>0</Bar><Position>{position}</Position><Value>96 2</Value><Text>Practice</Text><Visible>false</Visible></Automation></Automations>"
        )
    };
    let source = |position| {
        xml.replace(
            "</MasterTrack>",
            &format!("{}</MasterTrack>", tempo(position)),
        )
    };
    let opening = source("0");
    let uploaded = Source::new(SourceFormat::Gp7, "exercise.gp", opening.as_bytes());
    let tracks = inspect(&opening, SourceFormat::Gp7).unwrap();
    for (index, track) in tracks.iter().enumerate() {
        assert_eq!(track.bars[0].tempos[0].bpm, 96);
        assert_eq!(
            track
                .qualification(&uploaded, index as u16 + 1, false, &mut Review::default())
                .unwrap()
                .0
                .opening_quarter_bpm,
            Some(96)
        );
    }
    let tempo_warnings = tracks
        .iter()
        .flat_map(|track| &track.review.warnings)
        .filter(|issue| issue.code == "gpTempoLabel")
        .collect::<Vec<_>>();
    assert_eq!(tempo_warnings.len(), 1);
    assert_eq!(tempo_warnings[0].location.unwrap().part, 0);
    refuses(&source("0.5"), SourceFormat::Gp7, "gpTempo", Some(0));
}

#[test]
fn expansions_share_the_global_occurrence_budget() {
    // Sixty-four voices each reach 512 repetitions of a one-note beat.
    // 64 x 512 x (one beat + one note) = 65,536 occurrences.
    let beats = "0 ".repeat(512);
    for (bar_count, expected) in [(32, false), (33, true)] {
        let mut xml = String::from("<GPIF><MasterBars>");
        for bar in 0..bar_count {
            xml.push_str(&format!(
                "<MasterBar><Bars>{} {}</Bars></MasterBar>",
                bar * 2,
                bar * 2 + 1
            ));
        }
        xml.push_str("</MasterBars><Bars>");
        for id in 0..bar_count * 2 {
            xml.push_str(&format!("<Bar id=\"{id}\"><Voices>{id}</Voices></Bar>"));
        }
        xml.push_str("</Bars><Voices>");
        for id in 0..bar_count * 2 {
            xml.push_str(&format!(
                "<Voice id=\"{id}\"><Beats>{beats}</Beats></Voice>"
            ));
        }
        xml.push_str("</Voices><Rhythms><Rhythm id=\"0\"/></Rhythms><Beats><Beat id=\"0\"><Rhythm ref=\"0\"/><Notes>0</Notes></Beat></Beats><Notes><Note id=\"0\"/></Notes></GPIF>");
        let root = crate::import::xml::read_tree(xml.as_bytes()).unwrap();
        let masters = &root.child("MasterBars").unwrap().children;
        DEFINITION_READS.with(|reads| reads.set([0; 4]));
        let result = references::Graph::read(&root, masters, 2, false, false, false, &mut false);
        assert_eq!(DEFINITION_READS.with(std::cell::Cell::get), [1, 0, 0, 0]);
        if expected {
            let issue = result.err().expect("too many combined occurrences");
            assert_eq!(issue.code, "gpProjectionLimit");
            assert_eq!(issue.location.unwrap().measure, 33);
        } else {
            assert!(result.is_ok(), "{:?}", result.err());
        }
    }
}

#[test]
fn technique_and_profile_losses_point_to_the_actual_sibling() {
    for (technique, code) in [
        (
            r#"<Property name="Slide"><Flags>1</Flags></Property>"#,
            "gpSlide",
        ),
        (r#"<Property name="Bended"><Enable/></Property>"#, "gpBend"),
        (
            r#"<Property name="HopoOrigin"><Enable/></Property>"#,
            "gpHammerOnPullOff",
        ),
        (r#"<Vibrato>Wide</Vibrato>"#, "gpVibrato"),
    ] {
        let source = if technique.starts_with("<Property ") {
            gp7().replace(
                "<Note id=\"1\"><Properties>",
                &format!("<Note id=\"1\"><Properties>{technique}"),
            )
        } else {
            gp7().replace(
                "<Note id=\"1\"><Properties>",
                &format!("<Note id=\"1\">{technique}<Properties>"),
            )
        };
        let tracks = inspect(&source, SourceFormat::Gp7).unwrap();
        assert!(tracks[0].review.losses.is_empty());
        let [issue] = tracks[1].review.losses.as_slice() else {
            panic!(
                "expected exactly one loss for the repeated technique, got {:?}",
                tracks[1].review.losses
            );
        };
        assert_eq!(issue.code, code);
        assert_eq!(
            issue.location,
            Some(Location {
                part: 2,
                staff: 1,
                voice: 1,
                measure: 1,
                element: 1
            })
        );
    }
    let unknown = gp7().replace("<Beat id=\"1\">", "<Beat id=\"1\"><UnmappedTechnique/>");
    let tracks = inspect(&unknown, SourceFormat::Gp7).unwrap();
    assert!(tracks[0].review.losses.is_empty());
    assert_eq!(tracks[1].review.losses[0].code, "gpProfile");
    assert_eq!(tracks[1].review.losses[0].location.unwrap().part, 2);
}

#[test]
fn explicit_gp7_resolves_each_mark_on_the_authored_tone_in_its_part() {
    let ring = gp7().replace(
        "<Note id=\"1\"><Properties>",
        "<Note id=\"1\"><LetRing/><Properties>",
    );
    let muted = gp7().replace(
        "<Note id=\"1\"><Properties>",
        "<Note id=\"1\"><Properties><Property name=\"PalmMuted\"><Enable/></Property>",
    );
    for (source, kind) in [(&ring, GpMark::LetRing), (&muted, GpMark::PalmMute)] {
        let tracks = inspect(source, SourceFormat::Gp7).unwrap();
        assert!(tracks.iter().all(|track| track.review.losses.is_empty()));
        assert_eq!(tracks[0].bars[0].beats[0].notes[0].mark, None);
        let tones = tracks[1].marked_tones(2).collect::<Vec<_>>();
        assert_eq!(tones.len(), 2);
        for (index, tone) in tones.iter().enumerate() {
            assert_eq!(
                tone.location,
                Location {
                    part: 2,
                    staff: 1,
                    voice: 1,
                    measure: 1,
                    element: index as u32 + 1,
                }
            );
            assert_eq!(tone.stop, Stop { string: 1, fret: 1 });
            assert_eq!(tone.kind, kind);
            assert_eq!(tracks[1].bars[0].beats[index].notes[0].mark, Some(kind));
        }
    }

    let versionless = ring
        .replace("<GPVersion>7</GPVersion>", "")
        .replace("<Tracks>9 3</Tracks>", "<Tracks>3</Tracks>")
        .replace(&guitar(9, 24), "")
        .replace("<Bars>0 1</Bars>", "<Bars>1</Bars>");
    let tracks = inspect(&versionless, SourceFormat::GpFamily).unwrap();
    let issue = tracks[0]
        .review
        .losses
        .iter()
        .find(|issue| issue.code == "gpLetRing")
        .unwrap();
    assert_eq!(
        issue.location,
        Some(Location {
            part: 1,
            staff: 1,
            voice: 1,
            measure: 1,
            element: 1,
        })
    );
}

#[test]
fn slash_requires_real_notes_and_locates_the_display_omission() {
    let xml = gp7().replace("<Beat id=\"1\">", "<Beat id=\"1\"><Slashed/>");
    let tracks = inspect(&xml, SourceFormat::Gp7).unwrap();
    assert!(tracks[1].review.losses.is_empty());
    let warning = tracks[1]
        .review
        .warnings
        .iter()
        .find(|issue| issue.code == "gpSlashDisplay")
        .unwrap();
    assert_eq!(warning.location.unwrap().part, 2);
    let rhythm_slashes = xml.replace("<Notes>1</Notes>", "");
    refuses(&rhythm_slashes, SourceFormat::Gp7, "gpReference", None);
    refuses(
        &rhythm_slashes.replace(
            &format!(
                "<Note id=\"1\"><Properties>{}</Properties></Note>",
                stop(1, 65, "F")
            ),
            "",
        ),
        SourceFormat::Gp7,
        "gpSlash",
        Some(2),
    );
}

#[test]
fn clean_electric_preset_needs_matching_static_facts() {
    let electric = guitar(3, 27).replace(
        "</Track>",
        r#"<InstrumentSet><Name>Electric Guitar</Name><Type>electricGuitar</Type><LineCount>5</LineCount>
        <Elements><Element><Name>Pitched</Name><Type>pitched</Type><SoundbankName/>
        <Articulations><Articulation><Name/><StaffLine>0</StaffLine><Noteheads>noteheadBlack noteheadHalf noteheadWhole</Noteheads>
        <TechniquePlacement>outside</TechniquePlacement><TechniqueSymbol/><InputMidiNumbers/>
        <OutputRSESound/><OutputMidiNumber>0</OutputMidiNumber></Articulation></Articulations></Element></Elements></InstrumentSet>
        <Sounds><Sound><Name>Clean Practice</Name><Label>Clean Practice</Label>
        <Path>Stringed/Electric Guitars/Clean Guitar</Path><Role>User</Role>
        <MIDI><Program>27</Program><MSB>0</MSB><LSB>0</LSB></MIDI>
        <RSE><SoundbankPatch>Strat-Guitar</SoundbankPatch><Pickups><OverloudPosition>2</OverloudPosition>
        <Tones>1 1</Tones><Volumes>1 1</Volumes></Pickups>
        <EffectChain><Effect id="A01_ComboTop30"><Parameters>0.5 0.5 0.5 0.5 0 0 0 0</Parameters></Effect></EffectChain></RSE>
        </Sound></Sounds><Automations><Automation><Type>Sound</Type><Bar>0</Bar><Position>0</Position>
        <Linear>false</Linear><Value>Stringed/Electric Guitars/Clean Guitar;Clean Practice;User</Value></Automation></Automations></Track>"#,
    );
    let xml = exercise("<GPVersion>7</GPVersion>", "9 3", &electric, "0 1");
    let tracks = inspect(&xml, SourceFormat::Gp7).unwrap();
    assert!(tracks[1].review.losses.is_empty());
    assert_eq!(tracks[1].program, 27);
    for code in ["gpStaticSound", "gpSoundLabel", "gpTrackLabel"] {
        let issue = tracks[1]
            .review
            .warnings
            .iter()
            .find(|notice| notice.code == code)
            .unwrap();
        assert_eq!(issue.location.unwrap().part, 2);
    }
    for (from, to) in [
        ("Strat-Guitar", "D-Steel"),
        ("electricGuitar", "steelGuitar"),
        ("Clean Guitar", "Other Guitar"),
        ("<Program>27</Program>", "<Program>28</Program>"),
        ("<OverloudPosition>2", "<OverloudPosition>1"),
        ("A01_ComboTop30", "A02_Unknown"),
        ("0.5 0.5 0.5 0.5 0 0 0 0", "0.5 0.5 0.5 0.5 0 0 0"),
        ("<Position>0</Position>", "<Position>0.5</Position>"),
    ] {
        let tracks = inspect(&xml.replace(from, to), SourceFormat::Gp7).unwrap();
        assert!(tracks[0].review.losses.is_empty());
        assert!(
            tracks[1]
                .review
                .losses
                .iter()
                .any(|issue| issue.location.unwrap().part == 2),
            "unsupported static setting {to} was accepted"
        );
    }
}

#[test]
fn steel_preset_retains_the_existing_effect_profile() {
    let steel = guitar(3, 25).replace(
        "</Track>",
        r#"<InstrumentSet><Type>steelGuitar</Type></InstrumentSet>
        <Sounds><Sound><Name>Steel practice</Name>
        <Path>Stringed/Acoustic Guitars/Steel Guitar</Path><Role>Factory</Role>
        <MIDI><Program>25</Program></MIDI>
        <RSE><SoundbankPatch>D-Steel</SoundbankPatch><EffectChain>
        <Effect id="M07_DynamicClassicDynamic"><Parameters>0.5 0.6 0.7</Parameters></Effect>
        </EffectChain></RSE></Sound></Sounds></Track>"#,
    );
    for (version, format) in [("7", SourceFormat::Gp7), ("8", SourceFormat::Gp8)] {
        let version = format!("<GPVersion>{version}</GPVersion>");
        let xml = exercise(&version, "9 3", &steel, "0 1");
        let tracks = inspect(&xml, format).unwrap();
        assert!(tracks[1].review.losses.is_empty());
        assert_eq!(tracks[1].program, 25);
        assert!(
            tracks[1].review.warnings.iter().any(|issue| {
                issue.code == "gpStaticSound" && issue.location.unwrap().part == 2
            })
        );

        let hall = xml.replace(
            "</EffectChain>",
            r#"<Effect id="M01_StudioReverbHallConcertHall"><Parameters>0 0 0.5 0.5 1 1</Parameters></Effect></EffectChain>"#,
        );
        let tracks = inspect(&hall, format).unwrap();
        assert_eq!(
            tracks[1].review.losses.is_empty(),
            format == SourceFormat::Gp7
        );
    }
}

#[test]
fn part_configuration_discloses_only_actual_slash_parts() {
    let mut config = vec![
        0, 0, 0, 3, // score view count
        0, 0, 0, 0, 2, 3, 3, // two ordinary whole-score tracks
        0, 0, 0, 0, 1, 3, // ordinary first solo view
        0, 0, 0, 0, 1, 7, // slash is enabled only in the second solo view
        0, 0, 0, 2, // selected view
    ];
    assert_eq!(modern::slash_parts(&config, 2), Some(vec![2]));
    assert_eq!(modern::slash_parts(&config, 3), None);
    config[22] = 0xff;
    assert_eq!(modern::slash_parts(&config, 2), None);
    config.truncate(20);
    assert_eq!(modern::slash_parts(&config, 2), None);
}

#[test]
fn chord_diagram_ids_are_local_to_each_guitar() {
    fn diagram(id: u8, name: &str) -> String {
        format!(
            r#"<Property name="ChordCollection"><Items><Item id="{id}" name="{name}"><Diagram stringCount="6" baseFret="0" fretCount="4"/></Item></Items></Property>"#
        )
    }
    let xml =
        reused_chord_and_rests(2, "").replace("<Beat id=\"0\">", "<Beat id=\"0\"><Chord>4</Chord>");
    let xml = xml.replace(
        "</Properties></Staff>",
        &format!("{}</Properties></Staff>", diagram(4, "Open position")),
    );
    for (version, format) in [("7", SourceFormat::Gp7), ("8", SourceFormat::Gp8)] {
        let xml = xml.replace(
            "<GPVersion>7</GPVersion>",
            &format!("<GPVersion>{version}</GPVersion>"),
        );
        let tracks = inspect(&xml, format).unwrap();
        for (index, track) in tracks.iter().enumerate() {
            assert!(track.review.losses.is_empty());
            let warnings: Vec<_> = track
                .review
                .warnings
                .iter()
                .filter(|notice| notice.code == "gpChordDisplay")
                .collect();
            assert_eq!(warnings.len(), 1);
            assert_eq!(
                warnings[0].message,
                "The editor keeps the sounded notes and omits 2 chord labels and their diagram artwork."
            );
            assert_eq!(
                warnings[0].location,
                Some(Location {
                    part: index as u16 + 1,
                    staff: 1,
                    voice: 1,
                    measure: 1,
                    element: 1,
                })
            );
        }
        // The second guitar is the first track declaration in the GPIF.
        let missing = xml.replacen(
            &diagram(4, "Open position"),
            &diagram(5, "Other position"),
            1,
        );
        refuses(&missing, format, "gpChordReference", Some(2));
    }
}

thread_local! {
    static DEFINITION_READS: std::cell::Cell<[usize; 4]> = const { std::cell::Cell::new([0; 4]) };
}

pub(super) enum DefinitionRead {
    BeatReferences,
    BeatFields,
    Rhythm,
    Note,
}

pub(super) fn record_read(kind: DefinitionRead) {
    DEFINITION_READS.with(|reads| {
        let mut totals = reads.get();
        totals[kind as usize] += 1;
        reads.set(totals);
    });
}

fn with_list(xml: String, name: &str, body: &str) -> String {
    let (beginning, old) = xml.rsplit_once(&format!("<{name}>")).unwrap();
    let (_, end) = old.split_once(&format!("</{name}>")).unwrap();
    format!("{beginning}<{name}>{body}</{name}>{end}")
}

fn mixed() -> String {
    let master_bars = [("0 1", "4/4"), ("3 2", "4/4")]
        .into_iter()
        .map(|(bars, meter)| {
            format!("<MasterBar><Key><AccidentalCount>0</AccidentalCount><Mode>Major</Mode></Key><Time>{meter}</Time><Bars>{bars}</Bars></MasterBar>")
        })
        .collect::<String>();
    let staff_bars = [
        (3, "7 -1 -1 -1"),
        (2, "2 4 -1 -1"),
        (1, "8 9 -1 -1"),
        (0, "0 -1 -1 -1"),
    ]
    .into_iter()
    .map(|(id, voices)| format!("<Bar id=\"{id}\"><Clef>G2</Clef><Voices>{voices}</Voices></Bar>"))
    .collect::<String>();
    let voices = [
        (9, "3 4 3 4"),
        (8, "1 3 1 3"),
        (7, "2 0 2 0"),
        (4, "4 3 4 3"),
        (2, "3 1 3 1"),
        (0, "0 2 0 2"),
    ]
    .into_iter()
    .map(|(id, beats)| format!("<Voice id=\"{id}\"><Beats>{beats}</Beats></Voice>"))
    .collect::<String>();
    let beats = [
        (4, "F", "<Notes>2</Notes>"),
        (3, "F", ""),
        (2, "P", ""),
        (1, "F", "<Notes>1</Notes>"),
        (0, "P", "<Notes>0</Notes>"),
    ]
    .into_iter()
    .map(|(id, dynamic, notes)| {
        format!("<Beat id=\"{id}\"><Rhythm ref=\"0\"/><Dynamic>{dynamic}</Dynamic>{notes}</Beat>")
    })
    .collect::<String>();
    let notes = [
        stop(0, 64, "E"),
        stop(1, 65, "F"),
        stop(0, 59, "B")
            .replace("<String>5", "<String>4")
            .replace("<Octave>5", "<Octave>4")
            .replace("<Octave>6", "<Octave>5"),
    ]
    .into_iter()
    .enumerate()
    .map(|(id, fields)| format!("<Note id=\"{id}\"><Properties>{fields}</Properties></Note>"))
    .collect::<String>();
    [
        ("MasterBars", master_bars),
        ("Bars", staff_bars),
        ("Voices", voices),
        ("Beats", beats),
        ("Notes", notes),
    ]
    .into_iter()
    .fold(gp7(), |xml, (name, body)| with_list(xml, name, &body))
    .replace("</MasterTrack>", "<Automations><Automation><Type>Tempo</Type><Bar>0</Bar><Position>0</Position><Value>120 2</Value></Automation></Automations></MasterTrack>")
}

#[test]
fn mixed_occupied_voices_follow_each_track_and_keep_independent_occurrences() {
    for (major, format) in [(7, SourceFormat::Gp7), (8, SourceFormat::Gp8)] {
        let input = mixed().replace("<GPVersion>7", &format!("<GPVersion>{major}"));
        let tracks = inspect(&input, format).unwrap();
        assert_eq!((tracks[0].program, tracks[1].program), (24, 25));
        assert!(tracks[0].bars.iter().all(|bar| bar.second_voice.is_empty()));
        assert!(tracks[1].bars.iter().all(|bar| bar.second_voice.len() == 4));
        for (index, track) in tracks.iter().enumerate() {
            let source = Source::new(format, "exercise.gp", input.as_bytes());
            assert!(track.review.losses.is_empty());
            assert_eq!(track.bars[0].beats[0].notes[0].midi, Some(64 + index as u8));
            assert!(track.bars[1].beats[0].notes.is_empty());
            let qualification = track
                .qualification(&source, index as u16 + 1, false, &mut Review::default())
                .unwrap()
                .0;
            assert_eq!(qualification.opening_quarter_bpm, Some(120));
            assert_eq!(
                qualification.dynamics,
                Some(if index == 0 {
                    (DynamicData::P, 8)
                } else {
                    (DynamicData::F, 16)
                })
            );
        }
        let first = &tracks[1].bars[0].second_voice[1].notes[0];
        let second = &tracks[1].bars[1].second_voice[0].notes[0];
        assert_eq!((first.midi, second.midi), (Some(59), Some(59)));
        assert!(!std::ptr::eq(first, second));
    }
}

fn mixed_refuses(input: &str, code: &str, [part, staff, measure, voice, element]: [u32; 5]) {
    let issue = inspect(input, SourceFormat::Gp7)
        .err()
        .expect("expected mixed refusal");
    assert_eq!(issue.code, code, "{issue:?}");
    let location = issue.location.unwrap();
    assert_eq!(
        [
            location.part.into(),
            location.staff.into(),
            location.measure.into(),
            location.voice.into(),
            location.element
        ],
        [part, staff, measure, voice, element],
        "{issue:?}"
    );
}

#[test]
fn mixed_coverage_failures_name_the_actual_lane() {
    let input = mixed();
    for (changed, code) in [
        ("", "gpEmptyBeat"),
        ("4 3 4", "gpEmptyBeat"),
        ("4 3 4 3 4", "gpBarOverflow"),
    ] {
        let bad = input.replace(
            "<Beats>4 3 4 3</Beats>",
            &format!("<Beats>{changed}</Beats>"),
        );
        mixed_refuses(&bad, code, [2, 1, 2, 2, 0]);
    }
}

#[test]
fn mixed_slots_and_definition_reuse_name_the_original_owner() {
    let input = mixed();
    for (slots, code, location) in [
        ("2 -1 -1 -1", "gpVoice", [2, 1, 2, 2, 0]),
        ("-1 4 -1 -1", "gpVoice", [2, 1, 2, 1, 0]),
        ("2 4 6 -1", "gpReference", [2, 1, 2, 3, 0]),
        ("2 4 9 -1", "gpVoice", [2, 1, 2, 3, 0]),
        ("2 4", "gpVoice", [2, 1, 2, 0, 0]),
        ("2 4 -1", "gpVoice", [2, 1, 2, 0, 0]),
        ("2 2 -1 -1", "gpVoice", [2, 1, 2, 2, 0]),
        ("2 9 -1 -1", "gpVoice", [2, 1, 2, 2, 0]),
        ("2 6 -1 -1", "gpReference", [2, 1, 2, 2, 0]),
    ] {
        mixed_refuses(
            &input.replace("<Voices>2 4 -1 -1", &format!("<Voices>{slots}")),
            code,
            location,
        );
    }
    mixed_refuses(
        &input.replace("<Bars>3 2", "<Bars>3 1"),
        "gpBarReuse",
        [2, 1, 2, 0, 0],
    );
    mixed_refuses(
        &input.replace("<Voices>8 9 -1 -1", "<Voices>8 -1 -1 -1"),
        "gpVoice",
        [2, 1, 2, 0, 0],
    );
    // Both rows still have the same slots when the paired guitar comes first.
    let swapped = input
        .replace("<Tracks>9 3", "<Tracks>3 9")
        .replace("<Bars>0 1", "<Bars>1 0")
        .replace("<Bars>3 2", "<Bars>2 3");
    let tracks = inspect(&swapped, SourceFormat::Gp7).unwrap();
    assert_eq!((tracks[0].program, tracks[1].program), (25, 24));
    assert!(tracks[0].bars.iter().all(|bar| bar.second_voice.len() == 4));
    assert!(tracks[1].bars.iter().all(|bar| bar.second_voice.is_empty()));
}

#[test]
fn malformed_mixed_references_precede_earlier_slot_and_empty_lane_errors() {
    let input = mixed().replace("<Beats>4 3 4 3", "<Beats>4 3 4 88");
    for (from, to) in [
        ("<Beats>0 2 0 2", "<Beats>"),
        ("<Voices>0 -1 -1 -1", "<Voices>0 -1 9 -1"),
        ("<Voices>0 -1 -1 -1", "<Voices>-1 -1 -1 -1"),
        ("<Voices>8 9 -1 -1", "<Voices>8 9"),
    ] {
        mixed_refuses(&input.replace(from, to), "gpReference", [2, 1, 2, 2, 4]);
    }
}

#[test]
fn mixed_failure_preserves_disclosures_already_collected_from_other_parts() {
    let input = mixed();
    fn renamed_second(review: &Review) -> BTreeSet<&str> {
        review
            .warnings
            .iter()
            .filter(|issue| issue.location.is_some_and(|at| at.part == 2))
            .map(|issue| issue.code)
            .collect::<BTreeSet<_>>()
    }
    for (from, to, code) in [
        ("<Beats>4 3 4 3", "<Beats>4 3 4", "gpEmptyBeat"),
        ("<Beats>4 3 4 3", "<Beats>4 3 4 88", "gpReference"),
        ("<Dynamic>P</Dynamic><Notes>0", "<Notes>0", "gpDynamic"),
    ] {
        let changed = input.replace(from, to);
        let root = crate::import::xml::read_tree(changed.as_bytes()).unwrap();
        let mut outer = Review::default();
        let issue = check_with_review(&root, SourceFormat::Gp7, &mut outer)
            .err()
            .unwrap();
        assert_eq!(issue.code, code);
        assert_eq!(
            renamed_second(&outer),
            BTreeSet::from(["gpMidiProgram", "gpTrackLabel"])
        );
        assert_eq!(outer.warnings.len(), 3);
    }
    let root = crate::import::xml::read_tree(input.as_bytes()).unwrap();
    let mut outer = Review::default();
    let checked = check_with_review(&root, SourceFormat::Gp7, &mut outer).unwrap();
    assert!(outer.warnings.is_empty());
    assert_eq!(
        renamed_second(&checked[1].review),
        BTreeSet::from(["gpMidiProgram", "gpTrackLabel"])
    );
    assert_eq!(checked[1].review.warnings.len(), 2);
}

#[test]
fn later_mixed_master_markup_keeps_its_score_wide_bar_location() {
    let changed = mixed().replace("<Bars>3 2", "<CustomPresentation/><Bars>3 2");
    let checked = inspect(&changed, SourceFormat::Gp7).unwrap();
    let [issue] = checked[0].review.losses.as_slice() else {
        panic!("one checked master-profile loss expected");
    };
    assert_eq!(issue.code, "gpProfile");
    assert_eq!(
        issue.location,
        Some(Location {
            measure: 2,
            ..Location::default()
        })
    );

    let unchanged = gp7().replace("<Bars>0 1", "<CustomPresentation/><Bars>0 1");
    let checked = inspect(&unchanged, SourceFormat::Gp7).unwrap();
    let [issue] = checked[0].review.losses.as_slice() else {
        panic!("one legacy master-profile loss expected");
    };
    assert_eq!(issue.code, "gpProfile");
    assert_eq!(issue.location, None);
}

#[test]
fn mixed_silence_is_checked_per_part_after_precise_errors() {
    let input = mixed();
    for lane in ["3 1 3 1", "4 3 4 3"] {
        let resting = input.replace(&format!("<Beats>{lane}"), "<Beats>3 3 3 3");
        inspect(&resting, SourceFormat::Gp7).unwrap();
    }
    let silent = input
        .replace("<Beats>3 1 3 1", "<Beats>3 3 3 3")
        .replace("<Beats>4 3 4 3", "<Beats>3 3 3 3");
    mixed_refuses(&silent, "gpVoice", [2, 1, 2, 0, 0]);
    let short = silent.replace(
        "<Voice id=\"4\"><Beats>3 3 3 3",
        "<Voice id=\"4\"><Beats>3 3 3",
    );
    mixed_refuses(&short, "gpEmptyBeat", [2, 1, 2, 2, 0]);
    let empty = input.replace("<Beats>4 3 4 3", "<Beats>4 3 4 5");
    let (beginning, end) = empty.rsplit_once("</Beats>").unwrap();
    let empty = format!(
        "{beginning}<Beat id=\"5\"><Rhythm ref=\"0\"/><Dynamic>F</Dynamic><Notes/></Beat></Beats>{end}"
    );
    mixed_refuses(&empty, "gpVoice", [2, 1, 2, 2, 4]);
    // An unsupported control or empty note list cannot hide a bad reference.
    let invalid = empty
        .replace(
            "<Notes>0</Notes></Beat>",
            "<Notes>0</Notes><Chord>42</Chord></Beat>",
        )
        .replace("<Beats>4 3 4 5", "<Beats>4 3 88 5");
    mixed_refuses(&invalid, "gpReference", [2, 1, 2, 2, 3]);
    let chord = input.replace(
        "<Notes>0</Notes></Beat>",
        "<Notes>0</Notes><Chord>42</Chord></Beat>",
    );
    mixed_refuses(&chord, "gpChordReference", [1, 1, 1, 1, 1]);
}

#[test]
fn mixed_single_voice_sibling_needs_the_same_explicit_profile() {
    let input = mixed();
    mixed_refuses(
        &input.replace("<Dynamic>P</Dynamic><Notes>0", "<Notes>0"),
        "gpDynamic",
        [1, 1, 1, 1, 1],
    );
    mixed_refuses(
        &input.replace("<Program>24", "<Program>024"),
        "gpVoice",
        [1, 1, 0, 0, 0],
    );
    mixed_refuses(
        &input.replace("<Value>120 2", "<Value>0 2"),
        "gpTempo",
        [0, 0, 1, 0, 0],
    );
    let technique = input.replace(
        "<Notes>0</Notes></Beat>",
        "<Notes>0</Notes><GraceNotes>BeforeBeat</GraceNotes></Beat>",
    );
    let tracks = inspect(&technique, SourceFormat::Gp7).unwrap();
    let issue = &tracks[0].review.losses[0];
    assert_eq!(issue.code, "gpProfile");
    let location = issue.location.unwrap();
    assert_eq!(
        (
            location.part,
            location.staff,
            location.measure,
            location.voice,
            location.element
        ),
        (1, 1, 1, 1, 1)
    );
    let changed = input.replace(
        r#"<Beat id="2"><Rhythm ref="0"/><Dynamic>P</Dynamic>"#,
        r#"<Beat id="2"><Rhythm ref="0"/><Dynamic>F</Dynamic>"#,
    );
    let tracks = inspect(&changed, SourceFormat::Gp7).unwrap();
    let source = Source::new(SourceFormat::Gp7, "exercise.gp", changed.as_bytes());
    let mut review = Review::default();
    assert!(
        tracks[0]
            .qualification(&source, 1, false, &mut review)
            .is_none()
    );
    assert_eq!(review.losses[0].code, "gpDynamic");
    let location = review.losses[0].location.unwrap();
    assert_eq!(
        (
            location.part,
            location.staff,
            location.measure,
            location.voice,
            location.element
        ),
        (1, 1, 1, 1, 2)
    );
}

#[test]
fn mixed_beaming_keeps_only_the_checked_declarations_in_master_order() {
    const BEAMING: &str = r#"<XProperties><XProperty id="1124139010"><Int>8</Int></XProperty><XProperty id="1124139264"><Int>4</Int></XProperty><XProperty id="1124139265"><Int>4</Int></XProperty><XProperty id="1124139266"><Int>0</Int></XProperty></XProperties>"#;
    let input = mixed();
    for (first, second) in [(true, false), (false, true), (true, true)] {
        let mut layout = input.clone();
        for (admit, bars) in [(first, "0 1"), (second, "3 2")] {
            if admit {
                layout =
                    layout.replace(&format!("<Bars>{bars}"), &format!("{BEAMING}<Bars>{bars}"));
            }
        }
        let tracks = inspect(&layout, SourceFormat::Gp7).unwrap();
        for track in &tracks {
            for (bar, declared) in track.bars.iter().zip([first, second]) {
                assert_eq!(bar.beaming, declared.then(|| (8, vec![4, 4])));
            }
        }
        assert!(
            tracks[0]
                .review
                .warnings
                .iter()
                .any(|issue| issue.code == "gpBarLayout")
        );
    }
    let invalid = BEAMING.replace("1124139265", "1124139266");
    let layout = input.replace("<Bars>3 2", &format!("{invalid}<Bars>3 2"));
    mixed_refuses(&layout, "gpPairBeaming", [0, 0, 2, 0, 0]);
    let all_single = gp7().replace(
        "<Bars>0 1",
        r#"<XProperties><XProperty id="1124073984"><Double>1.0</Double></XProperty></XProperties><Bars>0 1"#,
    );
    let tracks = inspect(&all_single, SourceFormat::Gp7).unwrap();
    assert!(tracks[0].bars[0].beaming.is_none());
    assert!(tracks[0].review.losses.is_empty());
    assert!(
        tracks[0]
            .review
            .warnings
            .iter()
            .any(|issue| issue.code == "gpBarLayout")
    );
}

fn dense_mixed(rows: &[[usize; 4]]) -> String {
    let mut masters = String::new();
    let mut bars = String::new();
    let mut voices = String::new();
    let mut used_beats = BTreeSet::new();
    for (bar, counts) in rows.iter().enumerate() {
        let part = bar * 3;
        let voice = bar * 4;
        masters.push_str(&format!(
            "<MasterBar><Key><AccidentalCount>0</AccidentalCount><Mode>Major</Mode></Key><Time>4/4</Time><Bars>{part} {} {}</Bars></MasterBar>",
            part + 1,
            part + 2,
        ));
        bars.push_str(&format!(
            "<Bar id=\"{part}\"><Clef>G2</Clef><Voices>{voice} -1 -1 -1</Voices></Bar><Bar id=\"{}\"><Clef>G2</Clef><Voices>{} {} -1 -1</Voices></Bar><Bar id=\"{}\"><Clef>G2</Clef><Voices>{} -1 -1 -1</Voices></Bar>",
            part + 1,
            voice + 1,
            voice + 2,
            part + 2,
            voice + 3,
        ));
        for (index, &count) in counts.iter().enumerate() {
            let first = match (count, index == 2) {
                (1, false) => 4,
                (1, true) => 5,
                (127, false) => 2,
                (127, true) => 3,
                (128 | 129, false) => 0,
                (128 | 129, true) => 1,
                _ => panic!("unsupported density fixture"),
            };
            used_beats.insert(first);
            if count > 1 {
                used_beats.insert(1);
            }
            voices.push_str(&format!(
                "<Voice id=\"{}\"><Beats>{first}{}</Beats></Voice>",
                voice + index,
                " 1".repeat(count - 1),
            ));
        }
    }
    let mut used_rhythms = BTreeSet::new();
    let beats = used_beats
        .into_iter()
        .map(|id| {
            let rhythm = id / 2;
            used_rhythms.insert(rhythm);
            let notes = if id % 2 == 0 { "<Notes>0</Notes>" } else { "" };
            format!(
                "<Beat id=\"{id}\"><Rhythm ref=\"{rhythm}\"/><Dynamic>P</Dynamic>{notes}</Beat>"
            )
        })
        .collect::<String>();
    let rhythms = used_rhythms
        .into_iter()
        .map(|id| {
            let value = ["128th", "64th", "Whole"][id];
            format!("<Rhythm id=\"{id}\"><NoteValue>{value}</NoteValue></Rhythm>")
        })
        .collect::<String>();
    [
        ("MasterBars", masters),
        ("Bars", bars),
        ("Voices", voices),
        ("Beats", beats),
        ("Rhythms", rhythms),
        (
            "Notes",
            format!(
                "<Note id=\"0\"><Properties>{}</Properties></Note>",
                stop(0, 64, "E")
            ),
        ),
    ]
    .into_iter()
    .fold(mixed(), |xml, (name, body)| with_list(xml, name, &body))
    .replace("<Tracks>9 3", "<Tracks>9 3 6")
    .replace(
        "</Track></Tracks>",
        &format!("</Track>{}</Tracks>", guitar(6, 24)),
    )
}

#[test]
fn mixed_written_limit_counts_reused_rests_across_parts_independently_of_dynamics() {
    let mut rows = vec![[128; 4]; 64];
    let input = dense_mixed(&rows);
    let tracks = inspect(&input, SourceFormat::Gp7).unwrap();
    let written = tracks
        .iter()
        .flat_map(|track| &track.bars)
        .map(|bar| bar.beats.len() + bar.second_voice.len())
        .sum::<usize>();
    assert_eq!(written, pair::WRITTEN_EVENT_LIMIT);
    rows[0] = [128, 127, 127, 127];
    rows.push([1; 4]);
    let input = dense_mixed(&rows);
    let issue = inspect(&input, SourceFormat::Gp7).err().unwrap();
    assert_eq!(issue.code, "gpProjectionLimit");
    assert_eq!(issue.location, None);
    assert!(issue.message.contains("written events, including rests"));
    // The global reference walk still sees the final invalid beat at the cap.
    let broken = input.replace("<Voice id=\"259\"><Beats>4", "<Voice id=\"259\"><Beats>6");
    mixed_refuses(&broken, "gpReference", [3, 1, 65, 1, 1]);
}

#[test]
fn mixed_density_and_explicit_staff_dynamics_have_separate_limits() {
    let mut rows = vec![[128, 1, 1, 1]; 128];
    let input = dense_mixed(&rows);
    let tracks = inspect(&input, SourceFormat::Gp7).unwrap();
    let count = tracks[0]
        .bars
        .iter()
        .flat_map(|bar| &bar.beats)
        .filter(|beat| beat.dynamic.is_some())
        .count();
    assert_eq!(count, librecompose_project_core::Staff::MAX_DYNAMICS);
    rows.push([1; 4]);
    mixed_refuses(&dense_mixed(&rows), "gpProjectionLimit", [1, 1, 129, 1, 1]);

    let too_many = dense_mixed(&[[1; 4], [1, 1, 129, 1]]);
    mixed_refuses(&too_many, "gpProjectionLimit", [2, 1, 2, 2, 129]);
}

fn reused_chord_and_rests(measures: u16, technical: &str) -> String {
    let master_bars = (0..measures).map(|measure| {
        let first = measure * 2;
        format!("<MasterBar><Key><AccidentalCount>0</AccidentalCount><Mode>Major</Mode></Key><Time>4/4</Time><Bars>{first} {}</Bars></MasterBar>", first + 1)
    }).collect::<String>();
    let staff_bars = (0..measures * 2)
        .map(|id| format!("<Bar id=\"{id}\"><Clef>G2</Clef><Voices>{id}</Voices></Bar>"))
        .collect::<String>();
    let voices = (0..measures * 2)
        .map(|id| format!("<Voice id=\"{id}\"><Beats>0 1 1 1</Beats></Voice>"))
        .collect::<String>();
    let beats = format!(
        "<Beat id=\"0\"><Rhythm ref=\"0\"/><Notes>0 1</Notes>{technical}</Beat><Beat id=\"1\"><Rhythm ref=\"0\"/></Beat>"
    );
    let rhythms = format!("<Rhythm id=\"0\"><NoteValue>Quarter</NoteValue>{technical}</Rhythm>");
    let upper = stop(0, 64, "E");
    let lower = stop(0, 59, "B")
        .replace("<String>5", "<String>4")
        .replace("<Octave>5", "<Octave>4")
        .replace("<Octave>6", "<Octave>5");
    let notes = format!(
        "<Note id=\"0\"><Properties>{upper}</Properties>{technical}</Note><Note id=\"1\"><Properties>{lower}</Properties></Note>"
    );
    [
        ("MasterBars", master_bars),
        ("Bars", staff_bars),
        ("Voices", voices),
        ("Beats", beats),
        ("Rhythms", rhythms),
        ("Notes", notes),
    ]
    .into_iter()
    .fold(gp7(), |xml, (name, body)| with_list(xml, name, &body))
}

#[test]
fn reused_definitions_have_bounded_reads_and_fresh_occurrences() {
    // The width and payload of a reusable definition must not multiply by
    // occurrence count. Both guitars reuse the same chord and rest definitions.
    let payload = "t".repeat(1024);
    let technical = format!("<TechnicalField>{payload}</TechnicalField>").repeat(96);
    for (measures, markup) in [(32, technical.as_str()), (1, "")] {
        DEFINITION_READS.with(|reads| reads.set([0; 4]));
        let tracks = inspect(&reused_chord_and_rests(measures, markup), SourceFormat::Gp7).unwrap();
        let reads = DEFINITION_READS.with(std::cell::Cell::get);
        // Two beat reference lists, the beat fields in each of two parts,
        // one shared written value, and two shared note definitions.
        assert_eq!(reads, [2, 4, 1, 2]);
        for (index, track) in tracks.iter().enumerate() {
            assert_eq!(track.bars.len(), usize::from(measures));
            for bar in &track.bars {
                assert_eq!(bar.beats.len(), 4);
                assert_eq!(bar.beats[0].notes.len(), 2);
                assert_eq!(bar.beats[0].notes[0].midi, Some(64));
                assert_eq!(bar.beats[0].notes[1].midi, Some(59));
                assert!(bar.beats[1..].iter().all(|beat| beat.notes.is_empty()));
            }
            assert_eq!(
                track.review.losses.len(),
                if markup.is_empty() { 0 } else { 3 }
            );
            assert!(track.review.losses.iter().all(|issue| {
                let location = issue.location.unwrap();
                location.part == index as u16 + 1 && location.measure == 1
            }));
        }
        assert!(!std::ptr::eq(
            &tracks[0].bars[0].beats[0].notes[0],
            &tracks[1].bars[0].beats[0].notes[0],
        ));
    }
}

#[test]
fn reports_each_different_multipart_label_in_master_track_order() {
    let changed = gp7()
        .replace("Practice guitar 9", "Guitar")
        .replace("Practice guitar 3", "Guitar");
    let tracks = inspect(&changed, SourceFormat::Gp7).unwrap();
    for (part, track) in tracks.iter().enumerate() {
        let warnings: Vec<_> = track
            .review
            .warnings
            .iter()
            .filter(|issue| issue.code == "gpTrackLabel")
            .collect();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].location.unwrap().part, part as u16 + 1);
    }

    let exact = gp7()
        .replace("Practice guitar 9", "Guitar 1")
        .replace("Practice guitar 3", "Guitar 2");
    let tracks = inspect(&exact, SourceFormat::Gp7).unwrap();
    assert!(tracks.iter().all(|track| {
        track
            .review
            .warnings
            .iter()
            .all(|issue| issue.code != "gpTrackLabel")
    }));
    let short = exact.replace(
        "<Name>Guitar 2</Name>",
        "<Name>Guitar 2</Name><ShortName>Gtr</ShortName>",
    );
    let tracks = inspect(&short, SourceFormat::Gp7).unwrap();
    assert!(
        tracks[0]
            .review
            .warnings
            .iter()
            .all(|issue| issue.code != "gpTrackLabel")
    );
    let issue = tracks[1]
        .review
        .warnings
        .iter()
        .find(|issue| issue.code == "gpTrackLabel")
        .unwrap();
    assert_eq!(issue.location.unwrap().part, 2);
}

#[test]
fn shared_note_diagnostics_use_each_tracks_first_written_occurrence() {
    let source = reused_chord_and_rests(2, "")
        .replace(
            "<Note id=\"0\"><Properties>",
            "<Note id=\"0\"><Properties><Property name=\"Slide\"><Flags>1</Flags></Property>",
        )
        .replace(
            "<Voice id=\"1\"><Beats>0 1 1 1",
            "<Voice id=\"1\"><Beats>1 0 1 1",
        );
    let tracks = inspect(&source, SourceFormat::Gp7).unwrap();
    for (index, track) in tracks.iter().enumerate() {
        let [issue] = track.review.losses.as_slice() else {
            panic!("expected one slide loss, got {:?}", track.review.losses);
        };
        let ordinal = index as u16 + 1;
        assert_eq!(issue.code, "gpSlide");
        assert_eq!(
            issue.location,
            Some(Location {
                part: ordinal,
                staff: 1,
                voice: 1,
                measure: 1,
                element: u32::from(ordinal),
            })
        );
    }
}

fn tremolo_bar(strength: &str) -> String {
    format!(
        r#"<Properties><Property name="VibratoWTremBar"><Strength>{strength}</Strength></Property></Properties>"#
    )
}

fn declares(gestures: &str) -> String {
    format!(
        "This track declares {gestures}. These markings are outside the editable profile for this file. The location shows the first recognized vibrato declaration."
    )
}

fn located_losses(track: &Gpif) -> Vec<(&str, [u32; 3], &str)> {
    let losses = track.review.losses.iter();
    losses
        .map(|issue| {
            let at = issue.location.unwrap();
            assert_eq!((at.staff, at.voice), (1, 1));
            let place = [at.part.into(), at.measure.into(), at.element];
            (issue.code, place, issue.message.as_str())
        })
        .collect()
}

#[test]
fn shared_vibrato_reaches_every_track_and_a_tracks_own_beat_stays_there() {
    // Both guitars repeat one marked chord for 31 bars. Guitar 2 starts it one
    // beat later. In bar 32 one guitar alone plays a beat with the other gesture.
    let source = reused_chord_and_rests(32, "")
        .replace(
            "<Note id=\"0\">",
            "<Note id=\"0\"><Vibrato>Slight</Vibrato>",
        )
        .replace("<Voice id=\"1\"><Beats>0 1", "<Voice id=\"1\"><Beats>1 0")
        .replace(
            "<Beat id=\"1\">",
            &format!(
                "<Beat id=\"2\"><Rhythm ref=\"0\"/><Notes>1</Notes>{}</Beat><Beat id=\"1\">",
                tremolo_bar("Wide")
            ),
        );
    for (last_voice, owner) in [(62, 0), (63, 1)] {
        let source = source.replace(
            &format!("<Voice id=\"{last_voice}\"><Beats>0"),
            &format!("<Voice id=\"{last_voice}\"><Beats>2"),
        );
        DEFINITION_READS.with(|reads| reads.set([0; 4]));
        let tracks = inspect(&source, SourceFormat::Gp7).unwrap();
        // Three beat reference lists, two beats on each guitar and one on its
        // owner, one rhythm and two shared note definitions.
        assert_eq!(DEFINITION_READS.with(std::cell::Cell::get), [3, 5, 1, 2]);
        for (index, first_beat) in [1, 2].into_iter().enumerate() {
            let text = declares(if index == owner {
                "note vibrato (Slight) and tremolo-bar vibrato (Wide)"
            } else {
                "note vibrato (Slight)"
            });
            assert_eq!(
                located_losses(&tracks[index]),
                [("gpVibrato", [index as u32 + 1, 1, first_beat], &*text)]
            );
        }
    }
}

#[test]
fn later_vibrato_completes_its_loss_between_other_techniques() {
    let slide = r#"<Property name="Slide"><Flags>1</Flags></Property>"#;
    let bend = r#"<Property name="Bended"><Enable/></Property>"#;
    let mut beats = String::new();
    let mut notes = String::new();
    for (id, property, field, gesture) in [
        (3, "", "<Vibrato>Wide</Vibrato>", String::new()),
        (4, bend, "", String::new()),
        (5, "", "<Vibrato>Slight</Vibrato>", tremolo_bar("Slight")),
    ] {
        beats.push_str(&format!(
            "<Beat id=\"{id}\"><Rhythm ref=\"0\"/><Dynamic>F</Dynamic><Notes>{id}</Notes>{gesture}</Beat>"
        ));
        notes.push_str(&format!(
            "<Note id=\"{id}\"><Properties>{}{property}</Properties>{field}</Note>",
            stop(1, 65, "F")
        ));
    }
    let source = gp7()
        .replace(
            "<Note id=\"1\"><Properties>",
            &format!("<Note id=\"1\"><Properties>{slide}"),
        )
        .replace("<Beats>1 1 2 2</Beats>", "<Beats>1 3 4 5</Beats>")
        .replace("</Beat></Beats>", &format!("</Beat>{beats}</Beats>"))
        .replace("</Note></Notes>", &format!("</Note>{notes}</Notes>"));
    let tracks = inspect(&source, SourceFormat::Gp7).unwrap();
    assert!(tracks[0].review.losses.is_empty());
    let vibrato = declares("note vibrato (Slight, Wide) and tremolo-bar vibrato (Slight)");
    assert_eq!(
        located_losses(&tracks[1]),
        [
            (
                "gpSlide",
                [2, 1, 1],
                "This GP slide is outside the editable profile for Shift and Legato slides."
            ),
            ("gpVibrato", [2, 1, 2], &*vibrato),
            (
                "gpBend",
                [2, 1, 3],
                "This GP bend is outside the editable import profile."
            ),
        ]
    );
}

#[test]
fn transition_declaration_slots_count_reused_definitions_once() {
    let destination = r#"<Property name="HopoDestination"><Enable/></Property>"#;
    let slide = r#"<Property name="Slide"><Flags>1</Flags></Property>"#;
    let source = exercise("<GPVersion>7</GPVersion>", "9", "", "0")
        .replace("<Beats>0 2 2 2</Beats>", "<Beats>0 1 1 2</Beats>")
        .replace(
            "<Note id=\"1\"><Properties>",
            &format!("<Note id=\"1\"><Properties>{destination}{slide}"),
        );
    let exact =
        |source: &str| inspect(source, SourceFormat::Gp7).unwrap()[0].exact_transition_declarations;
    assert!(exact(&source));
    for extra in [
        destination,
        slide,
        r#"<Property name="HopoOrigin"><Enable/></Property>"#,
        r#"<Property name="HopoDestination" unexpected="1"><Enable/></Property>"#,
    ] {
        assert!(!exact(&source.replace(slide, &format!("{slide}{extra}"))));
    }
    assert!(!exact(&source.replace(
        "<Note id=\"1\">",
        &format!("<Note id=\"7\"><Properties>{slide}</Properties></Note><Note id=\"1\">"),
    )));
}

#[test]
fn combined_transition_requires_a_reached_note_vibrato_declaration() {
    let bytes = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tests/fixtures/import/transitions/sibling-shift.gp"
    ));
    let archive = crate::import::archive::Archive::read_gp(bytes).unwrap();
    let plain = std::str::from_utf8(archive.get("Content/score.gpif").unwrap()).unwrap();
    let qualify = |gpif: &str| {
        let mut source = Source::new(SourceFormat::Gp7, "exercise.gp", gpif.as_bytes());
        let raw = crate::import::gp::checked_gpif(&mut source, gpif.as_bytes()).unwrap();
        let tracks = check(&raw, source.format).unwrap();
        let track = &tracks[0];
        (
            track.exact_vibrato_declarations,
            transition_source::links(vibrato::Container::Zip, &source, &tracks, &track.review),
        )
    };

    let (has_width, pure) = qualify(plain);
    assert!(!has_width);
    let pure = pure.unwrap();
    assert!(!pure.combined_vibrato);

    let marked = plain.replace(
        "<Note id=\"0\"><Properties>",
        "<Note id=\"0\"><Vibrato>Wide</Vibrato><Properties>",
    );
    let (has_width, combined) = qualify(&marked);
    assert!(has_width);
    let combined = combined.unwrap();
    assert!(combined.combined_vibrato);
    assert_eq!(combined.links, pure.links);

    let detached = marked.replace("<Notes>2 0</Notes>", "<Notes>2</Notes>");
    let (has_width, refused) = qualify(&detached);
    assert!(!has_width);
    assert!(refused.is_none());
}

fn dense_mixed_quarters(extra_tone: bool) -> String {
    use std::fmt::Write as _;

    let order = (0..7)
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let guitars = (0..7).rev().map(|id| guitar(id, 24)).collect::<String>();
    let mut masters = String::new();
    let mut bars = String::new();
    let mut voices = String::new();
    for measure in 0..1024 {
        let ids = (0..7)
            .map(|part| (measure * 7 + part).to_string())
            .collect::<Vec<_>>()
            .join(" ");
        write!(masters, "<MasterBar><Key><AccidentalCount>0</AccidentalCount><Mode>Major</Mode></Key><Time>4/4</Time><Bars>{ids}</Bars></MasterBar>").unwrap();
        for part in 0..7 {
            let bar = measure * 7 + part;
            let voice = measure * 8 + part;
            let second = if part == 6 { voice + 1 } else { -1 };
            write!(
                bars,
                "<Bar id=\"{bar}\"><Clef>G2</Clef><Voices>{voice} {second} -1 -1</Voices></Bar>"
            )
            .unwrap();
            let last = u8::from(extra_tone && (measure, part) == (1023, 6));
            write!(
                voices,
                "<Voice id=\"{voice}\"><Beats>1 0 0 {last}</Beats></Voice>"
            )
            .unwrap();
            if part == 6 {
                write!(voices, "<Voice id=\"{second}\"><Beats>2</Beats></Voice>").unwrap();
            }
        }
    }
    let lower = stop(0, 59, "B")
        .replace("<String>5", "<String>4")
        .replace("<Octave>5", "<Octave>4")
        .replace("<Octave>6", "<Octave>5");
    let notes = format!(
        "<Note id=\"0\"><Properties>{}</Properties></Note><Note id=\"1\"><Properties>{lower}</Properties></Note>",
        stop(0, 64, "E")
    );
    let beats = concat!(
        "<Beat id=\"0\"><Rhythm ref=\"0\"/><Dynamic>P</Dynamic><Notes>0</Notes></Beat>",
        "<Beat id=\"1\"><Rhythm ref=\"0\"/><Dynamic>P</Dynamic><Notes>0 1</Notes></Beat>",
        "<Beat id=\"2\"><Rhythm ref=\"1\"/><Dynamic>P</Dynamic></Beat>"
    );
    let rhythms = concat!(
        "<Rhythm id=\"0\"><NoteValue>Quarter</NoteValue></Rhythm>",
        "<Rhythm id=\"1\"><NoteValue>Whole</NoteValue></Rhythm>"
    );
    let score = mixed().replace("<Tracks>9 3</Tracks>", &format!("<Tracks>{order}</Tracks>"));
    [
        ("Tracks", guitars.as_str()),
        ("MasterBars", masters.as_str()),
        ("Bars", bars.as_str()),
        ("Voices", voices.as_str()),
        ("Beats", beats),
        ("Rhythms", rhythms),
        ("Notes", notes.as_str()),
    ]
    .into_iter()
    .fold(score, |xml, (name, body)| with_list(xml, name, body))
}

#[test]
fn mixed_chords_charge_one_written_event_and_each_tone_to_the_raw_limits() {
    let tracks = inspect(&dense_mixed_quarters(false), SourceFormat::Gp7).unwrap();
    let (events, tones) = tracks
        .iter()
        .flat_map(|track| &track.bars)
        .flat_map(|bar| bar.beats.iter().chain(&bar.second_voice))
        .fold((0, 0), |(events, tones), beat| {
            (events + 1, tones + beat.notes.len())
        });
    assert_eq!((events, tones), (29_696, 35_840));
    assert_eq!(events + tones, MAX_PROJECTION);
    mixed_refuses(
        &dense_mixed_quarters(true),
        "gpProjectionLimit",
        [7, 1, 1024, 2, 1],
    );
}
