#![cfg(target_os = "linux")]

use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::{
    Host,
    import::{CANDIDATE_LIMIT, Candidate, Location, Prepared},
};
use librecompose_project_core::{NoteValue, Rational, TransitionKind};
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;

#[path = "support/gp6_containers.rs"]
mod gp6_containers;

const SCORE: &str = "Content/score.gpif";
const PLAIN: &[u8] = include_bytes!("../../../../tests/fixtures/import/s1-guitar-synthetic.gp");
const SHIFT: &str = r#"<Property name="Slide"><Flags>1</Flags></Property>"#;

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../../tests/fixtures/import/transitions/",
            $name,
            ".gp"
        ))
    };
}

fn gpif(input: &[u8]) -> String {
    let mut xml = String::new();
    zip::ZipArchive::new(Cursor::new(input))
        .unwrap()
        .by_name(SCORE)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn archive(xml: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in [("VERSION", b"7.0".as_slice()), (SCORE, xml.as_bytes())] {
        zip.start_file(name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn worker(bytes: &[u8]) -> Value {
    let mut child = Command::new("/usr/bin/prlimit")
        .args(["--as=1073741824", "--cpu=8", "--"])
        .arg(env!("CARGO_BIN_EXE_import-worker"))
        .arg("fixture.gp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let mut response = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .take(CANDIDATE_LIMIT as u64 + 1)
        .read_to_end(&mut response)
        .unwrap();
    assert!(child.wait().unwrap().success());
    assert!(response.len() <= CANDIDATE_LIMIT);
    serde_json::from_slice(&response).unwrap()
}

fn prepare(wire: Value) -> Prepared {
    serde_json::from_value::<Candidate>(wire).unwrap().prepare()
}

fn simple_shift() -> String {
    let xml = gpif(PLAIN).replace("<GPIF>", "<GPIF><GPVersion>7.2</GPVersion>");
    let (head, definitions) = xml.split_once("<Note id=\"0\">").unwrap();
    let (note, tail) = definitions.split_once("</Note>").unwrap();
    let target = note
        .replace("<Fret>0", "<Fret>3")
        .replace("<Number>64", "<Number>67")
        .replace("<Step>E", "<Step>G");
    let origin = note.replace("</Properties>", &format!("{SHIFT}</Properties>"));
    format!("{head}<Note id=\"0\">{origin}</Note><Note id=\"1\">{target}</Note>{tail}").replace(
        r#"<Beat id="1"><Rhythm ref="0" /></Beat>"#,
        r#"<Beat id="1"><Rhythm ref="0" /><Notes>1</Notes></Beat>"#,
    )
}

#[test]
fn an_adjacent_shift_opens_and_competing_flags_stay_in_review() {
    let xml = simple_shift();
    let negative = prepare(worker(&archive(&xml.replace("<Flags>1", "<Flags>3"))));
    assert!(!negative.report.editable, "{:?}", negative.report);
    let issue = &negative.report.diagnostics[0];
    assert_eq!(issue.code, "gpSlide");
    assert_eq!(issue.location.unwrap().element, 1);
    let clean = prepare(worker(&archive(&xml.replace(SHIFT, ""))));
    assert!(clean.report.editable, "{:?}", clean.report);
    assert!(
        clean
            .project
            .unwrap()
            .score()
            .unwrap()
            .transitions()
            .is_empty()
    );

    let candidate = prepare(worker(&archive(&xml)));
    assert!(candidate.report.editable, "{:?}", candidate.report);
    let project = candidate.project.unwrap();
    let score = project.score().unwrap();
    let events = score.parts()[0].staves()[0].voices()[0].events();
    assert_eq!(events.len(), 4);
    let [edge] = score.transitions() else {
        panic!("expected exactly one shift slide");
    };
    assert_eq!(edge.kind(), TransitionKind::ShiftSlide);
    assert_eq!(edge.from(), events[0].notes()[0].id());
    assert_eq!(edge.to(), events[1].notes()[0].id());
}

#[test]
fn each_direction_and_reused_definition_resolves_the_physical_tones_once() {
    use TransitionKind::{HammerOn, LegatoSlide, PullOff, ShiftSlide};
    let up: &[&[(u8, u8, u8)]] = &[&[(1, 0, 64)], &[(1, 3, 67)], &[], &[]];
    let down: &[&[(u8, u8, u8)]] = &[&[(1, 3, 67)], &[(1, 0, 64)], &[], &[]];
    let chord: &[&[(u8, u8, u8)]] = &[
        &[(1, 0, 64), (6, 0, 40)],
        &[(1, 3, 67), (6, 3, 43)],
        &[],
        &[],
    ];
    let reused: &[&[(u8, u8, u8)]] = &[&[(1, 0, 64)], &[(1, 3, 67)], &[(1, 0, 64)], &[(1, 5, 69)]];
    for (name, bytes, expected, edges) in [
        ("clean", fixture!("clean").as_slice(), up, [].as_slice()),
        ("shift-up", fixture!("shift-up"), up, &[(0, 1, ShiftSlide)]),
        (
            "shift-down",
            fixture!("shift-down"),
            down,
            &[(0, 1, ShiftSlide)],
        ),
        (
            "legato-up",
            fixture!("legato-up"),
            up,
            &[(0, 1, LegatoSlide)],
        ),
        (
            "legato-down",
            fixture!("legato-down"),
            down,
            &[(0, 1, LegatoSlide)],
        ),
        ("hammer-up", fixture!("hammer-up"), up, &[(0, 1, HammerOn)]),
        ("pull-down", fixture!("pull-down"), down, &[(0, 1, PullOff)]),
        (
            "lower sibling",
            fixture!("sibling-shift"),
            chord,
            &[(0, 6, ShiftSlide)],
        ),
        (
            "reused definition",
            fixture!("reused-origin-definition"),
            reused,
            &[(0, 1, ShiftSlide), (2, 1, ShiftSlide)],
        ),
    ] {
        let candidate = prepare(worker(bytes));
        assert!(candidate.report.editable, "{name}: {:?}", candidate.report);
        assert_eq!(
            candidate
                .report
                .capabilities
                .iter()
                .filter(|v| *v == "gpWrittenTransitions")
                .count(),
            usize::from(!edges.is_empty()),
            "{name}"
        );
        let project = candidate.project.unwrap();
        let score = project.score().unwrap();
        let events = score.parts()[0].staves()[0].voices()[0].events();
        assert_eq!(events.len(), 4, "{name}");
        for (index, (event, expected)) in events.iter().zip(expected).enumerate() {
            assert_eq!(
                event.position().offset().value(),
                Rational::new(index as i64, 1).unwrap()
            );
            assert_eq!(event.written_value().base(), NoteValue::Quarter);
            assert_eq!(event.written_value().dots(), 0);
            let mut observed: Vec<_> = event
                .notes()
                .iter()
                .map(|note| {
                    let stop = note.fingering().unwrap();
                    (
                        stop.string().get(),
                        stop.fret().get(),
                        note.sounding().unwrap().midi(),
                    )
                })
                .collect();
            observed.sort_unstable();
            assert_eq!(&observed, expected, "{name} beat {}", index + 1);
        }
        let id = |beat: usize, string| {
            events[beat]
                .notes()
                .iter()
                .find(|note| note.fingering().unwrap().string().get() == string)
                .unwrap()
                .id()
        };
        assert_eq!(score.transitions().len(), edges.len(), "{name}");
        for &(beat, string, kind) in edges {
            assert!(
                score.transitions().iter().any(|edge| {
                    edge.kind() == kind
                        && edge.from() == id(beat, string)
                        && edge.to() == id(beat + 1, string)
                }),
                "{name} wrong endpoints"
            );
        }
        let ids = events
            .iter()
            .flat_map(|event| event.notes())
            .map(|note| note.id())
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(
            ids.len(),
            expected.iter().map(|tones| tones.len()).sum::<usize>()
        );
    }
}

#[test]
fn the_original_cross_bar_shift_links_the_written_quarters() {
    let result = prepare(worker(fixture!("cross-bar")));
    assert!(result.report.editable, "{:?}", result.report);
    let project = result.project.unwrap();
    let score = project.score().unwrap();
    let events = score.parts()[0].staves()[0].voices()[0].events();
    assert_eq!(events.len(), 8);
    let [link] = score.transitions() else {
        panic!("expected one written shift slide across the bar line");
    };
    let from = &events[3];
    let to = &events[4];
    assert_ne!(from.position().measure(), to.position().measure());
    assert_eq!(
        from.position().offset().value(),
        Rational::new(3, 1).unwrap()
    );
    assert_eq!(to.position().offset().value(), Rational::new(0, 1).unwrap());
    assert_eq!(link.kind(), TransitionKind::ShiftSlide);
    assert_eq!(link.from(), from.notes()[0].id());
    assert_eq!(link.to(), to.notes()[0].id());
}

#[test]
fn undeclared_or_out_of_scope_endpoints_remain_review_only() {
    let cross_bar = gpif(fixture!("cross-bar"));
    let cross_bar_gap = cross_bar.replace("<Beats>4 5 6 7</Beats>", "<Beats>5 4 6 7</Beats>");
    let shift = gpif(fixture!("shift-up"));
    let beyond_the_end = shift.replace("<Beats>0 1 2 3</Beats>", "<Beats>1 2 3 0</Beats>");
    assert_ne!(cross_bar_gap, cross_bar);
    assert_ne!(beyond_the_end, shift);
    let cross_bar_gap = archive(&cross_bar_gap);
    let beyond_the_end = archive(&beyond_the_end);
    for (bytes, code, measure, beat) in [
        (
            fixture!("missing-hopo-destination").as_slice(),
            "gpHammerOnPullOff",
            1,
            1,
        ),
        (fixture!("mixed-slide-flags"), "gpSlide", 1, 1),
        (fixture!("skipped-rest"), "gpSlide", 1, 1),
        (cross_bar_gap.as_slice(), "gpSlide", 1, 4),
        (beyond_the_end.as_slice(), "gpSlide", 1, 4),
    ] {
        let result = prepare(worker(bytes));
        assert!(!result.report.editable, "{:?}", result.report);
        let issue = &result.report.diagnostics[0];
        let at = issue.location.unwrap();
        assert_eq!(
            (
                &issue.code[..],
                at.part,
                at.staff,
                at.voice,
                at.measure,
                at.element
            ),
            (code, 1, 1, 1, measure, beat)
        );
    }

    let declared = simple_shift();
    let shift = prepare(worker(&archive(&declared)));
    assert!(shift.report.editable, "{:?}", shift.report);
    let legacy = include_str!("../../../../tests/fixtures/import/legacy/open-e.gpif");
    let plain_gp6 = gp6_containers::filesystem(&[("score.gpif", legacy.as_bytes())]);
    let plain = prepare(worker(&plain_gp6));
    assert!(plain.report.editable, "{:?}", plain.report);
    let marked_gp6 = legacy.replacen(
        "</Properties></Note>",
        &format!("{SHIFT}</Properties></Note>"),
        1,
    );
    assert_ne!(marked_gp6, legacy);
    let gp6 = gp6_containers::filesystem(&[("score.gpif", marked_gp6.as_bytes())]);
    let controls = [
        ("GP8", archive(&declared.replace("7.2", "8.1.4"))),
        ("GPX BCFS", gp6.clone()),
        ("GPX BCFZ", gp6_containers::compressed(&gp6, &[])),
        (
            "implicit",
            archive(&declared.replace("<GPVersion>7.2</GPVersion>", "")),
        ),
        (
            "equal nominal duration",
            archive(&declared.replace("<Time>4/4", "<Time>2/2")),
        ),
        (
            "duplicate",
            archive(&declared.replace(SHIFT, &format!("{SHIFT}{SHIFT}"))),
        ),
        (
            "markup in flags",
            archive(&declared.replace("<Flags>1", "<Flags><![CDATA[1]]>")),
        ),
        (
            "noncanonical digits",
            archive(&declared.replace("<Flags>1", "<Flags>01")),
        ),
        (
            "no written rest",
            archive(&declared.replace(
                r#"<Beat id="3"><Rhythm ref="0" />"#,
                r#"<Beat id="3"><Rhythm ref="0" /><Notes/>"#,
            )),
        ),
        (
            "misplaced",
            archive(
                &declared
                    .replace(SHIFT, "")
                    .replace("</MasterTrack>", &format!("{SHIFT}</MasterTrack>")),
            ),
        ),
    ];
    for (name, bytes) in controls {
        let result = prepare(worker(&bytes));
        let (code, message, location) = if name == "misplaced" {
            (
                "gpProfile",
                "The GP master track contains controls outside the notation profile.",
                None,
            )
        } else {
            (
                "gpSlide",
                "This GP slide is outside the editable profile for Shift and Legato slides.",
                Some(Location {
                    part: 1,
                    staff: 1,
                    voice: 1,
                    measure: 1,
                    element: 1,
                }),
            )
        };
        let blocker = &result.report.diagnostics[0];
        assert!(
            !result.report.editable && blocker.review_only_cause,
            "{name}: {:?}",
            result.report
        );
        assert_eq!(
            (
                blocker.code.as_str(),
                blocker.message.as_str(),
                blocker.location
            ),
            (code, message, location),
            "{name}"
        );
        assert!(
            !result
                .report
                .capabilities
                .iter()
                .any(|v| v == "gpWrittenTransitions"),
            "{name}"
        );
    }
}

#[test]
fn steel_string_acoustic_admits_the_shift_with_its_program_disclosure() {
    let source = gpif(fixture!("shift-up"));
    let program = |number| {
        source.replace(
            "<Program>24</Program>",
            &format!("<Program>{number}</Program>"),
        )
    };
    for unsupported in 26..=31 {
        let candidate = prepare(worker(&archive(&program(unsupported))));
        assert!(
            !candidate.report.editable,
            "{unsupported}: {:?}",
            candidate.report
        );
        assert!(
            candidate
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == "gpMidiProgram")
        );
        assert!(
            !candidate
                .report
                .capabilities
                .iter()
                .any(|name| name == "gpWrittenTransitions")
        );
    }

    let acoustic = program(25);
    for (extra, code) in [
        (
            "<Port>2</Port><PrimaryChannel>3</PrimaryChannel></GeneralMidi>",
            "gpMidiRouting",
        ),
        (
            "</GeneralMidi><Sounds><Sound><MIDI><Program>25</Program><MSB>1</MSB></MIDI></Sound></Sounds>",
            "gpMidiBank",
        ),
    ] {
        let changed = acoustic.replacen("</GeneralMidi>", extra, 1);
        let candidate = prepare(worker(&archive(&changed)));
        assert!(!candidate.report.editable, "{code}: {:?}", candidate.report);
        assert!(
            candidate
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == code)
        );
        assert!(
            !candidate
                .report
                .capabilities
                .iter()
                .any(|name| name == "gpWrittenTransitions")
        );
    }

    let wire = worker(&archive(&acoustic));
    let accepted = prepare(wire.clone());
    assert!(accepted.report.editable, "{:?}", accepted.report);
    assert_eq!(
        wire["gp_qualification"]["written_transitions"]["program"],
        25
    );
    let notices: Vec<_> = accepted
        .report
        .diagnostics
        .iter()
        .filter(|issue| issue.code == "gpMidiProgram")
        .collect();
    assert_eq!(notices.len(), 1);
    assert_eq!(
        notices[0].message,
        "The editor keeps the guitar notation and leaves source MIDI program 25 behind."
    );
    assert_eq!(notices[0].location.unwrap().part, 1);
    let project = accepted.project.unwrap();
    let score = project.score().unwrap();
    let [edge] = score.transitions() else {
        panic!("expected exactly one shift slide");
    };
    assert_eq!(edge.kind(), TransitionKind::ShiftSlide);
    let events = score.parts()[0].staves()[0].voices()[0].events();
    assert_eq!(edge.from(), events[0].notes()[0].id());
    assert_eq!(edge.to(), events[1].notes()[0].id());

    let mut missing_notice = wire;
    missing_notice["report"]["diagnostics"]
        .as_array_mut()
        .unwrap()
        .retain(|issue| issue["code"] != "gpMidiProgram");
    missing_notice["report"]["losses"] = json!(0);
    let refused = prepare(missing_notice);
    assert!(refused.project.is_none(), "{:?}", refused.report);
    assert!(
        refused
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "gpTransitionProof")
    );
}

#[test]
fn a_plain_track_label_and_uniform_dynamics_keep_the_transition_editable() {
    let xml = simple_shift().replace("<Name>Guitar", "<Name>Original exercise");
    let xml = xml.replace(
        r#"<Rhythm ref="0" /><Notes>"#,
        r#"<Rhythm ref="0" /><Dynamic>F</Dynamic><Notes>"#,
    );
    let result = prepare(worker(&archive(&xml)));
    assert!(result.report.editable, "{:?}", result.report);
    assert!(
        result
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == "gpTrackLabel")
    );
    let project = result.project.unwrap();
    let staff = &project.score().unwrap().parts()[0].staves()[0];
    assert_eq!(staff.dynamics().len(), 2);
    assert!(
        staff
            .dynamics()
            .iter()
            .all(|mark| mark.dynamic() == librecompose_project_core::Dynamic::F)
    );
}

fn call(host: &mut Host, request: &Value) -> Value {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn ok(host: &mut Host, request: Value) -> Value {
    let response = call(host, &request);
    assert!(response.get("ok").is_some(), "{request}: {response}");
    response["ok"].clone()
}

fn operation(id: u32) -> String {
    format!("{id:032x}")
}

fn page_query() -> Value {
    json!({"first":1,"count":16,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn submit(host: &mut Host, page: &Value, id: u32, action: Value) -> Value {
    let reply = ok(
        host,
        json!({"call":"submit","page":page_query(),"intent":{
            "session":page["score"]["session"], "expected":page["score"]["revision"],
            "operation":operation(id), "action":action
        }}),
    );
    assert_eq!(reply["reply"]["result"], "done", "{reply}");
    reply["page"].clone()
}

fn import(
    host: &mut Host,
    page: &Value,
    name: &str,
    data: &[u8],
    generation: u32,
) -> (Value, Value) {
    let token = ok(host, json!({
        "call":"importStart", "session":page["score"]["session"], "revision":page["score"]["revision"],
        "name":name, "size":data.len(), "generation":generation.to_string(),
    }))["token"].clone();
    ok(
        host,
        json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(data)}),
    );
    ok(host, json!({"call":"importFinish","token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let status = ok(host, json!({"call":"importStatus","token":token}));
        match status["state"].as_str() {
            Some("review") => return (token, status["report"].clone()),
            Some("parsing") if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            _ => panic!("{name}: expected an import review, got {status}"),
        }
    }
}

#[test]
fn the_host_keeps_the_exact_edge_history_and_current_page_on_approval_replay() {
    let mut host = Host::default();
    let scratch = ok(
        &mut host,
        json!({
            "call":"open","score":"guitar","documentOperation":operation(1),"page":page_query()
        }),
    );
    let edited = submit(
        &mut host,
        &scratch,
        2,
        json!({"do":"edit","edits":[{
            "do":"insertFret","at":{"staff":scratch["staff"],"voice":1,
                "measure":scratch["score"]["measures"][0]["measure"],"onset":"0"},
            "stop":{"string":1,"fret":5},"value":{"base":"quarter","dots":0}
        }]}),
    );
    assert_eq!(edited["canUndo"], true);
    let upload = fixture!("sibling-shift");
    let (token, report) = import(&mut host, &edited, "sibling-shift.gp", upload, 1);
    assert_eq!(report["editable"], true, "{report}");
    assert_eq!(report["source"]["format"], "gp7");
    assert_eq!(report["source"]["version"], "7.2");
    let disclosure = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|diagnostic| diagnostic["code"] == "gpTransitionPreview")
        .unwrap();
    assert_eq!(
        disclosure["message"],
        "Slides glide into the next note. Only Shift slide picks it again. Hammer-ons and Pull-offs change pitch without another pick."
    );
    let accept =
        |token: &Value, id| json!({"call":"importAccept","token":token,"operation":operation(id)});
    let approved = ok(&mut host, accept(&token, 3));
    let imported = &approved["page"];
    assert_ne!(imported["score"]["session"], edited["score"]["session"]);
    assert_eq!(imported["canUndo"], false);
    let preview = |host: &mut Host, page: &Value| {
        ok(
            host,
            json!({"call":"preview","session":page["score"]["session"],
            "revision":page["score"]["revision"],"rate":48000}),
        )
    };
    let plan = preview(&mut host, imported);
    let check_edge = |plan: &Value, kind| {
        let holds = plan["holds"].as_array().unwrap();
        let to = holds.iter().position(|hold| hold["key"] == 43).unwrap();
        for hold in holds {
            if hold["key"] == 40 {
                assert_eq!(hold["transition"], json!({"kind":kind,"to":to}));
            } else {
                assert!(hold.get("transition").is_none());
            }
        }
    };
    check_edge(&plan, "shiftSlide");
    let mut holds: Vec<_> = plan["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| {
            [
                hold["start"].as_u64().unwrap(),
                hold["end"].as_u64().unwrap(),
                hold["key"].as_u64().unwrap(),
            ]
        })
        .collect();
    holds.sort_unstable();
    assert_eq!(
        holds,
        [
            [0, 24000, 40],
            [0, 24000, 64],
            [24000, 48000, 43],
            [24000, 48000, 67]
        ]
    );

    let lower =
        &imported["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"];
    let lower = lower
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["stop"]["string"] == 6)
        .unwrap();
    let changed = submit(
        &mut host,
        imported,
        4,
        json!({"do":"edit","edits":[{
            "do":"setTransition","from":lower["note"],"to":lower["transitionTo"]["note"],"kind":"legatoSlide"
        }]}),
    );
    let replay = ok(&mut host, accept(&token, 3));
    assert_eq!(replay["receipt"], approved["receipt"]);
    assert_eq!(replay["page"], changed);
    check_edge(&preview(&mut host, &changed), "legatoSlide");
    assert_eq!(
        call(&mut host, &accept(&token, 5))["error"]["reason"],
        "importConflict"
    );

    let (invalid, report) = import(
        &mut host,
        &edited,
        "skipped-rest.gp",
        fixture!("skipped-rest"),
        2,
    );
    assert_eq!(report["editable"], false);
    assert_eq!(
        call(&mut host, &accept(&invalid, 3))["error"]["reason"],
        "importConflict"
    );
    for _ in 0..2 {
        assert_eq!(
            call(&mut host, &accept(&invalid, 6))["error"]["reason"],
            "importNotEditable"
        );
    }
    ok(&mut host, json!({"call":"importCancel","token":invalid}));
    assert_eq!(
        call(&mut host, &accept(&invalid, 6))["error"]["reason"],
        "staleImport"
    );
    assert_eq!(
        ok(
            &mut host,
            json!({"call":"read","session":edited["score"]["session"],"page":page_query()})
        ),
        edited
    );
    let undone = submit(&mut host, &edited, 7, json!({"do":"undo"}));
    assert_eq!(undone["score"]["parts"], scratch["score"]["parts"]);
    assert_eq!(undone["canRedo"], true);
    let redone = submit(&mut host, &undone, 8, json!({"do":"redo"}));
    assert_eq!(redone["score"]["parts"], edited["score"]["parts"]);
    assert_eq!(redone["canUndo"], true);
}

#[test]
fn the_adapter_refuses_mutated_real_reader_ownership_and_reciprocity() {
    let adapter = Path::new(env!("CARGO_MANIFEST_DIR")).join("../import/read-gp.mjs");
    let harness = r#"
        import { pathToFileURL } from "node:url";
        const adapter = pathToFileURL(process.argv[1]);
        const mutation = process.argv[2];
        const { Environment } = await import(new URL(
            "../../../node_modules/@coderline/alphatab/dist/alphaTab.core.mjs", adapter));
        const buildImporters = Environment.buildImporters;
        Environment.buildImporters = () => buildImporters().map(reader => {
            if (reader.name !== "Guitar Pro 7-8") return reader;
            const readScore = reader.readScore;
            reader.readScore = function () {
                const score = readScore.call(this);
                const beat = score.tracks[0].staves[0].bars[0].voices[0].beats[0];
                const origin = beat.notes.find(note => note.slideTarget);
                if (mutation === "reciprocity") origin.slideTarget.slideOrigin = null;
                if (mutation === "owner") origin.beat = origin.slideTarget.beat;
                if (mutation === "outKind") origin.slideOutType = 3;
                return score;
            };
            return reader;
        });
        process.argv = [process.execPath, adapter.pathname, "gpif", "transitions"];
        await import(adapter);
    "#;
    for (mutation, message) in [
        ("clean", None),
        (
            "reciprocity",
            Some("The GP reader returned a nonreciprocal transition link."),
        ),
        (
            "owner",
            Some("The GP reader changed the owner or technique of a written transition tone."),
        ),
        (
            "outKind",
            Some("The GP reader changed a slide or hammer-on/pull-off declaration."),
        ),
    ] {
        let mut child = Command::new("/usr/bin/node")
            .args([
                "--jitless",
                "--max-old-space-size=128",
                "--input-type=module",
                "--eval",
                harness,
            ])
            .arg(&adapter)
            .arg(mutation)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(fixture!("shift-up"))
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
        if let Some(message) = message {
            assert_eq!(reply["error"], message, "{mutation}: {reply}");
        } else {
            assert_eq!(
                reply["score"]["bars"][0]["beats"][0]["notes"][0]["transition"]["kind"],
                "shiftSlide",
                "{reply}"
            );
        }
    }
}
