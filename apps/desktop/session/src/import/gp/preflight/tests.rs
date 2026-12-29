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
        let result = references::Graph::read(&root, masters, 2, false, false);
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
    let tracks = inspect(&xml, SourceFormat::Gp7).unwrap();
    assert!(tracks[0].review.losses.is_empty());
    assert!(tracks[1].review.losses.is_empty());
    for (index, track) in tracks.iter().enumerate() {
        let warnings: Vec<_> = track
            .review
            .warnings
            .iter()
            .filter(|notice| notice.code == "gpChordDisplay")
            .collect();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].location.unwrap().part, index as u16 + 1);
    }
    // The second guitar is the first track declaration in the GPIF.
    let xml = xml.replacen(
        &diagram(4, "Open position"),
        &diagram(5, "Other position"),
        1,
    );
    refuses(&xml, SourceFormat::Gp7, "gpChordReference", Some(2));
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
                "The source uses the bend technique, which the editor cannot represent."
            ),
        ]
    );
}
