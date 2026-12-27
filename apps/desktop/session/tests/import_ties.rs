use std::io::{Cursor, Write};

use librecompose_desktop_session::import::{Candidate, Location, Prepared, parse_xml_or_mxl};
use librecompose_playback_plan::{PartRoute, Route, ScorePlan, Slot};
use librecompose_project_core::{SampleRate, SessionId, Tie};
use zip::write::SimpleFileOptions;

// Reuse the repository's original open-E guitar setup and author a two-bar exercise.
const XML: &str = include_str!("../../../../tests/fixtures/import/guitar.musicxml");
const REST: &str = "<note><rest/><duration>1</duration><type>quarter</type></note>";

fn note(string: u8, chord: bool, markers: &[&str]) -> String {
    let step = if string == 1 { "E" } else { "B" };
    let chord = if chord { "<chord/>" } else { "" };
    let sound: String = markers
        .iter()
        .map(|kind| format!("<tie type='{kind}'/>"))
        .collect();
    let ink: String = markers
        .iter()
        .map(|kind| format!("<tied type='{kind}'/>"))
        .collect();
    format!(
        "<note>{chord}<pitch><step>{step}</step><octave>{}</octave></pitch><duration>1</duration>{sound}<type>quarter</type><notations>{ink}<technical><string>{string}</string><fret>0</fret></technical></notations></note>",
        if string == 1 { 5 } else { 4 }
    )
}

fn exercise(tied: bool) -> String {
    let (setup, _) = XML.split_once("      <note>").unwrap();
    let markers = |role: &'static [&'static str]| if tied { role } else { &[] };
    format!(
        "{setup}{}{}{}</measure><measure number='2'>{}{}{}{}{REST}</measure></part></score-partwise>",
        REST.repeat(3),
        note(1, false, markers(&["start"])),
        note(2, true, &[]),
        note(2, false, &[]),
        note(1, true, markers(&["stop", "start"])),
        note(1, false, markers(&["stop"])),
        note(1, false, &[]),
    )
}

fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for &(path, bytes) in entries {
        zip.start_file(path, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn reconstruct(candidate: Candidate) -> Prepared {
    serde_json::from_slice::<Candidate>(&serde_json::to_vec(&candidate).unwrap())
        .unwrap()
        .prepare()
}

#[test]
fn xml_and_mxl_admit_the_correct_reordered_chord_member_and_keep_other_attacks() {
    for tied in [false, true] {
        let xml = exercise(tied);
        let mxl = archive(&[
            (
                "META-INF/container.xml",
                b"<container><rootfiles><rootfile full-path='score.xml'/></rootfiles></container>",
            ),
            ("score.xml", xml.as_bytes()),
        ]);
        for (name, data) in [("chain.musicxml", xml.as_bytes()), ("chain.mxl", &mxl)] {
            let result = reconstruct(parse_xml_or_mxl(name, data));
            assert!(result.report.editable, "{:?}", result.report);
            let project = result.project.unwrap();
            let notes: Vec<_> = project.describe_notes().collect();
            let high: Vec<_> = notes
                .iter()
                .filter(|note| note.midi() == Some(64))
                .map(|note| note.note)
                .collect();
            let expected = if tied {
                vec![Tie::new(high[0], high[1]), Tie::new(high[1], high[2])]
            } else {
                vec![]
            };
            assert_eq!(project.score().unwrap().ties(), expected);
            let plan = ScorePlan::compile(
                &project,
                SessionId::new(1).unwrap(),
                SampleRate::new(48_000).unwrap(),
                &[PartRoute {
                    part: project.score().unwrap().parts()[0].id(),
                    route: Route {
                        slot: Slot::First,
                        channel: 0,
                    },
                }],
                &[],
                &[],
            )
            .unwrap();
            let mut holds: Vec<_> = plan
                .holds()
                .iter()
                .map(|hold| (hold.key, hold.first_frame.get(), hold.end_frame.get()))
                .collect();
            holds.sort_unstable();
            let mut expected = vec![(59, 72_000, 96_000), (59, 96_000, 120_000)];
            if tied {
                expected.push((64, 72_000, 144_000));
            } else {
                expected.extend([
                    (64, 72_000, 96_000),
                    (64, 96_000, 120_000),
                    (64, 120_000, 144_000),
                ]);
            }
            expected.push((64, 144_000, 168_000));
            let attack = plan
                .notes()
                .iter()
                .find(|note| note.key == 64 && note.first_frame.get() == 72_000)
                .unwrap();
            let segments: Vec<_> = attack
                .segments
                .iter()
                .map(|segment| segment.id.note)
                .collect();
            assert_eq!(segments, high[..if tied { 3 } else { 1 }]);
            assert_eq!(holds, expected);
        }
    }
}

#[test]
fn incompatible_xml_tie_remains_a_located_refusal() {
    let xml = exercise(true).replacen("<tied type='stop'/>", "<tied type='let-ring'/>", 1);
    let result = reconstruct(parse_xml_or_mxl("bad.musicxml", xml.as_bytes()));
    assert!(!result.report.editable);
    assert!(
        result.report.diagnostics.iter().any(|issue| {
            issue.code == "invalidTie"
                && issue
                    .location
                    .is_some_and(|location: Location| location.measure == 2 && location.element > 0)
        }),
        "{:?}",
        result.report
    );
}

#[test]
fn copying_enclosed_imported_ties_mints_fresh_identities() {
    use librecompose_project_core::{
        Action, Command, CommandService, CopyScope, OperationId, Playability, Request,
    };

    let xml = exercise(true).replace(
        "</part></score-partwise>",
        &format!("<measure number='3'>{0}</measure><measure number='4'>{0}</measure></part></score-partwise>", REST.repeat(4)),
    );
    let prepared = reconstruct(parse_xml_or_mxl("copy.musicxml", xml.as_bytes()));
    assert!(prepared.report.editable, "{:?}", prepared.report);
    let project = prepared.project.unwrap();
    let original = project.score().unwrap().ties().to_vec();
    let measures = project.timeline().measures();
    let source = measures[..2].iter().map(|measure| measure.id()).collect();
    let target_start = measures[2].id();
    let mut service = CommandService::open(project, SessionId::new(1).unwrap());
    service
        .submit(Request {
            project: service.snapshot().id(),
            session: service.session(),
            expected: service.revision(),
            operation: OperationId::new(1).unwrap(),
            action: Action::Edit {
                commands: vec![Command::CopyMeasures {
                    source,
                    target_start,
                    scope: CopyScope::AllParts,
                }],
                playability: Playability::Require,
            },
        })
        .unwrap();
    let score = service.snapshot().score().unwrap();
    let [head, tail] = original.as_slice() else {
        panic!("Expected two original edges.");
    };
    let copied: Vec<_> = score
        .ties()
        .iter()
        .filter(|tie| !original.contains(tie))
        .copied()
        .collect();
    let [head_copy, tail_copy] = copied.as_slice() else {
        panic!("Expected two copied edges.");
    };
    assert_eq!(head_copy.to(), tail_copy.from());
    for id in [head_copy.from(), head_copy.to(), tail_copy.to()] {
        assert!(![head.from(), head.to(), tail.to()].contains(&id));
    }
    assert!(original.iter().all(|edge| score.ties().contains(edge)));
}

#[cfg(target_os = "linux")]
mod gp {
    use std::io::Read;
    use std::process::{Command, Stdio};

    use librecompose_desktop_session::import::{CANDIDATE_LIMIT, SourceFormat};
    use serde_json::{Value, json};

    use super::*;

    const GPIF: &str = "Content/score.gpif";
    const SEED: &[u8] = include_bytes!("../../../../tests/fixtures/import/s1-guitar-synthetic.gp");
    const DUO: &[u8] = include_bytes!("../../../../tests/fixtures/import/tracks/duo.gp");
    const GPX: &str = include_str!("../../../../tests/fixtures/import/legacy/open-e.gpif");
    const HEAD: &str = r#"<Tie origin="true" destination="false"/>"#;
    const TAIL: &str = r#"<Tie origin="false" destination="true"/>"#;

    fn seed(bytes: &[u8]) -> String {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut xml = String::new();
        zip.by_name(GPIF).unwrap().read_to_string(&mut xml).unwrap();
        xml
    }

    fn gpif(version: &str, tied: bool) -> String {
        let xml = seed(SEED);
        let (definitions, rest) = xml.split_once("<Notes><Note id=\"0\">").unwrap();
        let (fields, end) = rest.split_once("</Note></Notes>").unwrap();
        let fields = |id, marker| format!("<Note id='{id}'>{fields}{marker}</Note>");
        let (first, last) = if tied { (HEAD, TAIL) } else { ("", "") };
        format!(
            "{definitions}<Notes>{}{}</Notes>{end}",
            fields(0, first),
            fields(1, last)
        )
        .replace("<GPIF>", &format!("<GPIF><GPVersion>{version}</GPVersion>"))
        .replace(
            r#"<Beat id="1"><Rhythm ref="0" /></Beat>"#,
            r#"<Beat id="1"><Rhythm ref="0"/><Notes>1</Notes></Beat>"#,
        )
    }

    fn package(xml: &str) -> Vec<u8> {
        archive(&[("VERSION", b"7.0"), (GPIF, xml.as_bytes())])
    }

    fn worker(name: &str, input: &[u8]) -> Value {
        let mut child = Command::new("/usr/bin/prlimit")
            .args(["--as=1073741824", "--cpu=8", "--"])
            .arg(env!("CARGO_BIN_EXE_import-worker"))
            .arg(name)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let mut output = Vec::new();
        child
            .stdout
            .take()
            .unwrap()
            .take(CANDIDATE_LIMIT as u64 + 1)
            .read_to_end(&mut output)
            .unwrap();
        assert!(child.wait().unwrap().success());
        assert!(output.len() <= CANDIDATE_LIMIT);
        serde_json::from_slice(&output).unwrap()
    }

    fn prepare(wire: Value) -> Prepared {
        serde_json::from_value::<Candidate>(wire).unwrap().prepare()
    }

    #[test]
    fn public_worker_projects_gp7_and_gp8_ties_without_retriggering() {
        for version in ["7.0", "8.0"] {
            for tied in [false, true] {
                let wire = worker("exercise.gp", &package(&gpif(version, tied)));
                assert_eq!(wire["gp_qualification"].get("ties").is_some(), tied);
                let result = prepare(wire);
                assert!(result.report.editable, "{:?}", result.report);
                let project = result.project.unwrap();
                assert_eq!(project.score().unwrap().ties().len(), usize::from(tied));
                assert_eq!(project.playback_entries(), Some(if tied { 1 } else { 2 }));
            }
        }
    }

    #[test]
    fn gp_tie_grammar_and_consumption_do_not_fall_through_to_plain_attacks() {
        let version = "8.0";
        let xml = gpif(version, true);
        let marker = HEAD.trim_end_matches("/>");
        for replacement in [
            "<Tie/>".to_owned(),
            HEAD.replace("true", "TRUE"),
            HEAD.replace("true", "false"),
            format!("{marker} extra='false'/>"),
            format!("{marker}>text</Tie>"),
            format!("{marker}><Unknown/></Tie>"),
            HEAD.repeat(2),
            format!("<Unknown>{HEAD}</Unknown>"),
            format!("<LetRing/>{HEAD}"),
            format!("<Accent>1</Accent>{HEAD}"),
            format!("<Accent>16</Accent>{HEAD}"),
            format!("<Accent>8</Accent>{HEAD}"),
            format!("<Accent>4</Accent>{HEAD}"),
        ] {
            let input = package(&xml.replacen(HEAD, &replacement, 1));
            assert_refusal(prepare(worker("bad.gp", &input)), "gpTie");
        }
        for stop in ["<String>invalid</String>", "<String>6</String>"] {
            let input = package(&xml.replacen("<String>5</String>", stop, 1));
            assert_refusal(prepare(worker("bad-stop.gp", &input)), "gpTie");
        }
        let attribute = xml.replacen("<Note id='0'>", "<Note id='0' Tie='true'>", 1);
        assert_refusal(
            prepare(worker("attribute.gp", &package(&attribute))),
            "gpTie",
        );

        // Insert the dead flag in the endpoint's properties only.
        let (setup, notes) = xml.split_once("<Notes><Note").unwrap();
        let dead_note = notes.replacen(
            "</Properties>",
            r#"<Property name="Muted"><Enable/></Property></Properties>"#,
            1,
        );
        assert_ne!(dead_note, notes);
        let dead = format!("{setup}<Notes><Note{dead_note}");
        assert_refusal(prepare(worker("dead.gp", &package(&dead))), "gpTie");

        let unversioned = xml.replace("<GPVersion>8.0</GPVersion>", "");
        assert_refusal(
            prepare(worker("unversioned.gp", &package(&unversioned))),
            "gpTie",
        );
        let unreachable = xml.replace(
            "</Notes>
  <Rhythms>",
            &format!(
                "<Note id='82'>{HEAD}</Note></Notes>
  <Rhythms>"
            ),
        );
        assert_ne!(unreachable, xml);
        let result = prepare(worker("orphan.gp", &package(&unreachable)));
        assert!(
            !result.report.editable
                && result
                    .report
                    .diagnostics
                    .iter()
                    .any(|issue| issue.code == "gpTie")
        );
    }

    #[test]
    fn tied_second_part_is_scoped_and_keeps_a_qualified_neighboring_mark() {
        let xml = seed(DUO);
        let (head, rest) = xml.split_once(r#"<Notes><Note id="0">"#).unwrap();
        let (fields, tail) = rest.split_once("</Note></Notes>").unwrap();
        let b3 = fields
            .replace("<String>5", "<String>4")
            .replace("<Number>64", "<Number>59")
            .replace("<Step>E", "<Step>B")
            .replace("<Octave>5", "<Octave>4")
            .replace("<Octave>6", "<Octave>5");
        let xml = format!(
            "{head}<Notes><Note id='0'>{fields}</Note><Note id='1'>{fields}{HEAD}</Note><Note id='2'>{fields}{TAIL}</Note><Note id='3'>{b3}<LetRing/></Note></Notes>{tail}",
        )
        .replace("<Beats>0 0 2 3</Beats>", "<Beats>4 5 2 3</Beats>")
        .replace("</Beats>
", "<Beat id='4'><Rhythm ref='0'/><Notes>3 1</Notes></Beat><Beat id='5'><Rhythm ref='0'/><Notes>2</Notes></Beat></Beats>
");
        let result = prepare(worker("two-parts.gp", &package(&xml)));
        assert!(result.report.editable, "{:?}", result.report);
        let project = result.project.unwrap();
        let score = project.score().unwrap();
        let [tie] = score.ties() else {
            panic!("Expected one edge.");
        };
        let association = |id| {
            result
                .associations
                .iter()
                .find(|item| item.note == id)
                .unwrap()
                .location
        };
        assert_eq!(
            (
                association(tie.from()).part,
                association(tie.from()).element
            ),
            (2, 1)
        );
        assert_eq!(
            (association(tie.to()).part, association(tie.to()).element),
            (2, 2)
        );
        let marked = project
            .describe_notes()
            .find(|tone| tone.midi() == Some(59))
            .unwrap();
        assert!(marked.let_ring());
        assert_eq!(association(marked.note).part, 2);
        assert_ne!(marked.note, tie.from());
    }

    #[test]
    fn checked_gp8_electric_ties_use_the_outer_physical_string() {
        // Use the same checked factory setup as the extended tuning exercises.
        const ELECTRIC_SET: &str = r#"<InstrumentSet><Name>Electric Guitar</Name>
    <Type>electricGuitar</Type><LineCount>5</LineCount>
    <Elements><Element><Name>Pitched</Name><Type>pitched</Type><SoundbankName/>
    <Articulations><Articulation><Name/><StaffLine>0</StaffLine>
    <Noteheads>noteheadBlack noteheadHalf noteheadWhole</Noteheads>
    <TechniquePlacement>outside</TechniquePlacement><TechniqueSymbol/><InputMidiNumbers/>
    <OutputRSESound/><OutputMidiNumber>0</OutputMidiNumber></Articulation></Articulations>
    </Element></Elements></InstrumentSet>"#;
        const OVERDRIVE_SOUND: &str = r#"<Sound><Name>Factory practice tone</Name><Label>Practice</Label>
    <Path>Stringed/Electric Guitars/Overdrive Guitar</Path><Role>Factory</Role>
    <MIDI><Program>29</Program><MSB>0</MSB><LSB>0</LSB></MIDI>
    <RSE><SoundbankPatch>Strat-Guitar</SoundbankPatch><Pickups><OverloudPosition>4</OverloudPosition>
    <Tones>1 1</Tones><Volumes>1 1</Volumes></Pickups><ElementsSettings/>
    <EffectChain>
    <Effect id="E03_OverdriveScreamer"><Parameters>0.22 0.41 0.19</Parameters></Effect>
    <Effect id="A05_StackBritishVintage"><Parameters>1 0.75 0.5 0.25 0</Parameters></Effect>
    <Effect id="E30_EqGEq"><Parameters>0.1 0.2 0.3 0.4 0.5 0.6 0.7 0.8</Parameters></Effect>
    </EffectChain></RSE></Sound>"#;
        for (strings, tuning, pitch, step, accidental, octave) in [
            (7, "35 40 45 50 55 59 64", 35, "B", "", 2),
            (8, "30 35 40 45 50 55 59 64", 30, "F", "#", 2),
            (9, "25 30 35 40 45 50 55 59 64", 25, "C", "#", 2),
        ] {
            let xml = gpif("8.1.5", true)
                .replace("<Program>24", "<Program>29")
                .replace("</Track>", &format!("{ELECTRIC_SET}<Sounds>{OVERDRIVE_SOUND}</Sounds></Track>"))
                .replace("40 45 50 55 59 64", tuning)
                .replace("</Properties></Staff>", &format!(
                    "<Property name='FretCount'><Number>24</Number></Property><Property name='PartialCapoFret'><Fret>0</Fret></Property><Property name='PartialCapoStringFlags'><Bitset>{}</Bitset></Property></Properties></Staff>",
                    "0".repeat(strings),
                ))
                .replace("<String>5", "<String>0")
                .replace("<Number>64", &format!("<Number>{pitch}"))
                .replace("<Step>E</Step><Accidental />", &format!("<Step>{step}</Step><Accidental>{accidental}</Accidental>"))
                .replace("<Octave>5", &format!("<Octave>{octave}"))
                .replace("<Octave>6", &format!("<Octave>{}", octave + 1));
            let result = prepare(worker("outer-string.gp", &package(&xml)));
            assert!(result.report.editable, "{strings}: {:?}", result.report);
            let project = result.project.unwrap();
            let score = project.score().unwrap();
            assert!(
                score.parts()[0]
                    .instrument()
                    .fretted()
                    .unwrap()
                    .is_electric_guitar()
            );
            let [tie] = score.ties() else {
                panic!("Expected an outer-string tie.");
            };
            for id in [tie.from(), tie.to()] {
                let tone = project.describe_note(id).unwrap();
                assert_eq!(tone.midi(), Some(pitch));
                assert_eq!(
                    usize::from(tone.fingering().unwrap().string().get()),
                    strings
                );
            }
            assert_eq!(project.playback_entries(), Some(1));
        }
    }

    #[test]
    fn gp_tie_claim_requires_both_flags_and_proof() {
        const CLAIM: &str = "gpTieOccurrences";
        let wire = worker("claim.gp", &package(&gpif("8.0", true)));
        let strip_flags = |wire: &mut Value| {
            let beats = wire["score"]["parts"][0]["staves"][0]["voices"]["1"]
                .as_array_mut()
                .unwrap();
            for beat in beats {
                for note in beat["notes"].as_array_mut().unwrap() {
                    note["tie_start"] = json!(false);
                    note["tie_stop"] = json!(false);
                }
            }
        };
        let strip_proof = |wire: &mut Value| {
            wire["gp_qualification"]
                .as_object_mut()
                .unwrap()
                .remove("ties");
        };
        let strip_claim = |wire: &mut Value| {
            wire["report"]["capabilities"]
                .as_array_mut()
                .unwrap()
                .retain(|value| value != CLAIM && value != "ordinaryTies");
        };

        // This would be a qualified untied candidate except for the orphaned claim.
        let mut orphan_claim = wire.clone();
        strip_flags(&mut orphan_claim);
        strip_proof(&mut orphan_claim);
        strip_claim(&mut orphan_claim);
        orphan_claim["report"]["capabilities"]
            .as_array_mut()
            .unwrap()
            .push(json!(CLAIM));
        assert_tie_proof_refusal(
            orphan_claim,
            "A tie claim survived removal of proof and flags.",
        );

        assert!(
            wire["report"]["capabilities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value == CLAIM)
        );
        let mut proof_without_claim = wire.clone();
        strip_claim(&mut proof_without_claim);
        assert_tie_proof_refusal(
            proof_without_claim,
            "Proof requires the corresponding claim.",
        );

        let mut proof_without_flags = wire.clone();
        strip_flags(&mut proof_without_flags);
        assert_tie_proof_refusal(
            proof_without_flags,
            "Proof must be consumed by reconstructed flags.",
        );

        let mut flags_without_proof = wire.clone();
        strip_proof(&mut flags_without_proof);
        assert_tie_proof_refusal(
            flags_without_proof.clone(),
            "Flags and claim survived removal of proof.",
        );
        strip_claim(&mut flags_without_proof);
        assert_tie_proof_refusal(
            flags_without_proof,
            "Flags survived removal of both proof and claim.",
        );

        let mut plain = worker("plain.gp", &package(&gpif("8.0", false)));
        let capabilities = plain["report"]["capabilities"].as_array_mut().unwrap();
        assert!(!capabilities.iter().any(|value| value == CLAIM));
        capabilities.push(json!("ordinaryTies"));
        assert!(prepare(plain).report.editable);

        let mut xml =
            serde_json::to_value(parse_xml_or_mxl("plain.musicxml", XML.as_bytes())).unwrap();
        let capabilities = xml["report"]["capabilities"].as_array_mut().unwrap();
        assert!(capabilities.iter().any(|value| value == "ordinaryTies"));
        assert!(!capabilities.iter().any(|value| value == CLAIM));
        capabilities.push(json!(CLAIM));
        assert_tie_proof_refusal(
            xml,
            "A GP qualification claim on an XML source must refuse.",
        );
    }

    fn assert_tie_proof_refusal(wire: Value, case: &str) {
        let result = prepare(wire);
        assert!(
            !result.report.editable && result.project.is_none(),
            "{case} {:?}",
            result.report
        );
        assert!(
            result
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == "gpTieProof"),
            "{case} {:?}",
            result.report
        );
    }

    #[test]
    fn reached_gp_beat_and_qualified_note_markers_refuse_at_their_own_location() {
        let canonical = gpif("8.0", true);
        let plain = gpif("8.0", false);
        let with_note_attribute = |xml: &str, attribute| {
            xml.replacen(
                "<GPIF>",
                "<GPIF xmlns:x='urn:original-extension' xmlns:Tie='urn:tie-prefix'>",
                1,
            )
            .replacen("<Note id='0'>", &format!("<Note id='0' {attribute}>"), 1)
        };
        for source in [
            canonical.clone(),
            canonical.replacen(HEAD, &HEAD.replace("true", "tr&#117;e"), 1),
            with_note_attribute(&canonical, "x:paint='blue'"),
            with_note_attribute(&plain, "x:paint='blue'"),
        ] {
            let result = prepare(worker("canonical.gp", &package(&source)));
            assert!(result.report.editable, "{:?}", result.report);
        }

        let beat = r#"<Beat id="0">"#;
        let moved = canonical
            .replacen(HEAD, "", 1)
            .replacen(beat, &format!("{beat}{HEAD}"), 1);
        for source in [
            moved,
            with_note_attribute(&plain, "x:Tie='true'"),
            with_note_attribute(&canonical, "x:Tie='true'"),
        ] {
            let result = prepare(worker("misplaced.gp", &package(&source)));
            assert!(!result.report.editable, "{:?}", result.report);
            let issue = result
                .report
                .diagnostics
                .iter()
                .find(|issue| issue.code == "gpTie")
                .unwrap_or_else(|| panic!("Missing gpTie: {:?}", result.report));
            assert_eq!(
                issue.location,
                Some(Location {
                    part: 1,
                    staff: 1,
                    voice: 1,
                    measure: 1,
                    element: 1
                })
            );
        }
    }

    #[test]
    fn candidate_rejects_moved_missing_or_inconsistent_tie_proof() {
        let wire = worker("proof.gp", &package(&gpif("8.0", true)));
        assert!(prepare(wire.clone()).report.editable);
        let mut reordered = wire.clone();
        reordered["gp_qualification"]["ties"]["tones"]
            .as_array_mut()
            .unwrap()
            .reverse();
        assert!(prepare(reordered).report.editable);

        for (path, value) in [
            ("/gp_qualification", Value::Null),
            ("/gp_qualification/ties", Value::Null),
            ("/gp_qualification/ties/tones", json!([])),
            ("/report/source/version", json!("8.1")),
            ("/gp_qualification/ties/format", json!("gp7")),
            (
                "/gp_qualification/ties/content_id",
                json!("sha256:another-source"),
            ),
            ("/gp_qualification/ties/tones/0/at/part", json!(2)),
            ("/gp_qualification/ties/tones/0/at/beat", json!(2)),
            ("/gp_qualification/ties/tones/0/links/next/beat", json!(3)),
            ("/gp_qualification/ties/tones/0/links/next/string", json!(2)),
            ("/gp_qualification/ties/tones/1/links/previous", Value::Null),
            ("/gp_qualification/ties/tones/1/onset", json!([2, 1])),
            ("/gp_qualification/ties/tones/0/written/alter", json!(1)),
            (
                "/score/parts/0/staves/0/voices/1/0/notes/0/location/element",
                json!(2),
            ),
            (
                "/score/parts/0/staves/0/voices/1/0/notes/0/tie_start",
                json!(false),
            ),
            (
                "/score/parts/0/staves/0/voices/1/1/notes/0/tie_start",
                json!(true),
            ),
        ] {
            let mut changed = wire.clone();
            *changed.pointer_mut(path).expect(path) = value;
            let result = prepare(changed);
            assert!(
                !result.report.editable && result.project.is_none(),
                "{path}: {:?}",
                result.report
            );
            assert!(
                result
                    .report
                    .diagnostics
                    .iter()
                    .any(|issue| issue.code == "gpTieProof"),
                "{path}: {:?}",
                result.report
            );
        }
        let mut marked = wire.clone();
        marked["score"]["parts"][0]["staves"][0]["voices"]["1"][1]["notes"][0]["mark"] =
            json!("letRing");
        assert!(!prepare(marked).report.editable);
        let mut duplicate = wire.clone();
        let tones = duplicate["gp_qualification"]["ties"]["tones"]
            .as_array_mut()
            .unwrap();
        tones.push(tones[0].clone());
        assert!(!prepare(duplicate).report.editable);

        let mut extra = wire.clone();
        extra["gp_qualification"]["ties"]["tones"][0]["written"]["unverified"] = json!(true);
        assert!(serde_json::from_value::<Candidate>(extra).is_err());

        let mut unqualified = wire;
        unqualified
            .as_object_mut()
            .unwrap()
            .remove("gp_qualification");
        unqualified["report"]["capabilities"]
            .as_array_mut()
            .unwrap()
            .retain(|value| value != "gpTieOccurrences");
        assert!(!prepare(unqualified).report.editable);

        let mut legacy = worker("plain.gpx", &gpx(GPX));
        legacy["score"]["parts"][0]["staves"][0]["voices"]["1"][0]["notes"][0]["tie_start"] =
            json!(true);
        let result = prepare(legacy);
        assert!(!result.report.editable && result.project.is_none());
        assert!(
            result
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == "gpTieProof")
        );
    }

    fn gpx(source: &str) -> Vec<u8> {
        // Minimal checked GP6 filesystem, following the original open-E fixture.
        const SECTOR: usize = 4096;
        assert!(source.len() <= SECTOR);
        let mut bytes = vec![0; 4 + 5 * SECTOR];
        bytes[..4].copy_from_slice(b"BCFS");
        bytes[4..4 + SECTOR].fill(0xff);
        bytes[4] = 0xf0;
        for (index, kind, name, size, block) in [
            (1, 1_u32, "/", 4, 3_u32),
            (2, 2, "score.gpif", source.len() as u32, 4),
        ] {
            let start = 4 + index * SECTOR;
            let descriptor = &mut bytes[start..start + SECTOR];
            descriptor[..4].copy_from_slice(&kind.to_le_bytes());
            descriptor[4..4 + name.len()].copy_from_slice(name.as_bytes());
            descriptor[0x88..0x8c].copy_from_slice(&1_u32.to_le_bytes());
            descriptor[0x8c..0x90].copy_from_slice(&size.to_le_bytes());
            descriptor[0x94..0x98].copy_from_slice(&block.to_le_bytes());
        }
        bytes[4 + 3 * SECTOR..8 + 3 * SECTOR].copy_from_slice(&2_u32.to_le_bytes());
        bytes[4 + 4 * SECTOR..4 + 4 * SECTOR + source.len()].copy_from_slice(source.as_bytes());
        bytes
    }

    #[test]
    fn gpx_preserves_untied_admission_and_located_tie_refusal() {
        let plain = prepare(worker("plain.gpx", &gpx(GPX)));
        assert_eq!(plain.report.source.format, SourceFormat::Gp6);
        assert!(plain.report.editable, "{:?}", plain.report);
        let tied = GPX.replacen("</Note>", &format!("{HEAD}</Note>"), 1);
        assert_refusal(prepare(worker("tied.gpx", &gpx(&tied))), "gpTie");
    }

    fn assert_refusal(result: Prepared, code: &str) {
        assert!(!result.report.editable);
        assert!(
            result
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == code
                    && issue
                        .location
                        .is_some_and(|at| at.part > 0 && at.measure > 0 && at.element > 0)),
            "Expected located {code}. {:?}",
            result.report
        );
    }
}
