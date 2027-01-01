#![cfg(target_os = "linux")]

use std::collections::{BTreeMap, HashSet};
use std::io::{Cursor, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::{
    Host,
    import::{Association, Candidate},
};
use librecompose_project_core::Project;
use librecompose_project_io::Writer;
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

#[path = "support/ensemble.rs"]
mod ensemble;
use ensemble::{
    GP7, GP8, append, beaming, dense_source, last_second_lane, replace, wide_source, with_beaming,
};

const SCORE: &str = "Content/score.gpif";

fn gpif(input: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(input)).unwrap();
    let mut text = String::new();
    zip.by_name(SCORE)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn archive(xml: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in [("VERSION", b"7.0".as_slice()), (SCORE, xml.as_bytes())] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

struct Library(PathBuf);

impl Library {
    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("too-loud-ensemble-{}-{stamp}", std::process::id()));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .unwrap();
        Self(path)
    }

    fn host(&self, namespace: u32) -> Host {
        Host::preview(format!("{namespace:08x}-0000-4000-8000-000000000000"))
            .unwrap()
            .with_preview_library(self.0.clone())
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn answer(host: &mut Host, request: &Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn call(host: &mut Host, request: Json) -> Json {
    let result = answer(host, &request);
    assert!(result.get("ok").is_some(), "{}: {result}", request["call"]);
    result["ok"].clone()
}

fn error(host: &mut Host, request: Json, reason: &str) {
    let result = answer(host, &request);
    assert_eq!(result["error"]["reason"], reason, "{result}");
}

fn operation(id: u32) -> String {
    format!("{id:032x}")
}

fn page_query(staff: &Json, voice: u8, caret: Option<(&Json, &str)>) -> Json {
    json!({
        "first":1, "count":2, "step":{"base":"sixteenth","dots":0},
        "staff":staff, "voice":voice,
        "caret":caret.map(|(measure,onset)| json!({"measure":measure,"onset":onset})),
    })
}

fn open(host: &mut Host, tab: Option<u32>) -> Json {
    let mut request = json!({"call":"open","score":"guitar","page":page_query(&Json::Null,1,None)});
    if let Some(tab) = tab {
        request["documentOperation"] = json!(operation(tab));
    }
    call(host, request)
}

fn window(
    host: &mut Host,
    page: &Json,
    staff: &Json,
    voice: u8,
    measure: usize,
    onset: &str,
) -> Json {
    call(
        host,
        json!({
            "call":"read","session":page["score"]["session"],
            "page":page_query(staff, voice, Some((&page["score"]["measures"][measure]["measure"], onset))),
        }),
    )
}

fn selected(host: &mut Host, page: &Json) -> Json {
    let caret = &page["stops"][page["caret"].as_u64().unwrap() as usize];
    window(
        host,
        page,
        &page["staff"],
        page["voice"].as_u64().unwrap() as u8,
        caret["number"].as_u64().unwrap() as usize - 1,
        caret["onset"].as_str().unwrap(),
    )
}

fn upload(host: &mut Host, page: &Json, name: &str, bytes: &[u8], generation: u32) -> (Json, Json) {
    let token = call(host, json!({
        "call":"importStart","session":page["score"]["session"],"revision":page["score"]["revision"],
        "name":name,"generation":generation.to_string(),"size":bytes.len(),
    }))["token"].clone();
    for (index, chunk) in bytes.chunks(64 * 1024).enumerate() {
        call(
            host,
            json!({
                "call":"importChunk","token":token,"offset":index * 64 * 1024,"data":STANDARD.encode(chunk),
            }),
        );
    }
    call(host, json!({"call":"importFinish","token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let result = call(host, json!({"call":"importStatus","token":token}));
        match result["state"].as_str() {
            Some("parsing") if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10))
            }
            Some("review") => {
                let report = &result["report"];
                assert_eq!(
                    report["source"]["contentId"],
                    format!("sha256:{:x}", Sha256::digest(bytes))
                );
                assert_eq!(report["source"]["displayName"], name);
                return (token, report.clone());
            }
            _ => panic!("{name} did not reach review: {result}"),
        }
    }
}

fn approve(token: &Json, id: u32) -> Json {
    json!({"call":"importAccept","token":token,"operation":operation(id)})
}

fn project(host: &mut Host, page: &Json, mut command: Json) -> Json {
    command["call"] = json!("project");
    command["session"] = page["score"]["session"].clone();
    command["revision"] = page["score"]["revision"].clone();
    call(host, command)
}

fn submit(host: &mut Host, page: &Json, id: u32, action: Json) -> Json {
    let caret = &page["stops"][page["caret"].as_u64().unwrap() as usize];
    let request = page_query(
        &page["staff"],
        page["voice"].as_u64().unwrap() as u8,
        Some((&caret["measure"], caret["onset"].as_str().unwrap())),
    );
    let response = call(
        host,
        json!({
            "call":"submit","page":request,"intent":{
                "session":page["score"]["session"],"expected":page["score"]["revision"],
                "operation":operation(id),"action":action
            }
        }),
    );
    assert_eq!(response["reply"]["result"], "done", "{response}");
    response["page"].clone()
}

fn refret(host: &mut Host, page: &Json, id: u32, note: &Json, string: u8, fret: u8) -> Json {
    submit(
        host,
        page,
        id,
        json!({"do":"edit","edits":[
            {"do":"changeFret","note":note,"stop":{"string":string,"fret":fret}}
        ]}),
    )
}

fn part(page: &Json, index: usize) -> &Json {
    &page["score"]["parts"][index]
}

fn staff(page: &Json, index: usize) -> &Json {
    &part(page, index)["staves"][0]["staff"]
}

fn cells(page: &Json, part_index: usize, bar: usize, voice: usize) -> &[Json] {
    part(page, part_index)["staves"][0]["bars"][bar]["voices"][voice]["cells"]
        .as_array()
        .unwrap()
}

fn note(page: &Json, part: usize, bar: usize, voice: usize, cell: usize) -> &Json {
    &cells(page, part, bar, voice)[cell]["notes"][0]
}

fn preview(host: &mut Host, page: &Json, rate: u64) -> Json {
    let result = call(
        host,
        json!({
            "call":"preview","session":page["score"]["session"],"revision":page["score"]["revision"],"rate":rate
        }),
    );
    assert_eq!(result["session"], page["score"]["session"]);
    assert_eq!(result["revision"], page["score"]["revision"]);
    assert_eq!(result["rate"], rate);
    assert_eq!(result["endFrame"], 4 * rate);
    assert_eq!(
        result["bars"],
        json!([
            {"number":1,"start":0,"end":2*rate},
            {"number":2,"start":2*rate,"end":4*rate}
        ])
    );
    result
}

fn paired_report(report: &Json) {
    assert_eq!(report["editable"], true, "{report}");
    assert_eq!(report["fatal"], 0);
    let capabilities = report["capabilities"].as_array().unwrap();
    assert_eq!(
        capabilities
            .iter()
            .filter(|name| *name == "gpPairedVoices")
            .count(),
        1
    );
    assert!(
        !capabilities
            .iter()
            .any(|name| name == "orderedGuitarParts" || name == "singleGuitarStaffVoice")
    );
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|issue| issue["code"] != "partLabel"),
        "Generated GP part labels must not enter the MusicXML source-label report."
    );
}

/// Positions and durations in sixteenths, each 240 ticks at 960 ticks per quarter.
const SECOND_VOICE: [(u64, u64, Option<u64>); 5] = [
    (0, 3, None),
    (3, 1, Some(62)),
    (4, 4, Some(62)),
    (8, 4, Some(62)),
    (12, 4, Some(62)),
];

fn assert_compact_page(page: &Json, raised: bool) {
    assert_eq!(page["score"]["measureCount"], 2);
    assert_eq!(page["constantQuarterTempo"], "120");
    let parts = page["score"]["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    assert_ne!(parts[0]["part"], parts[1]["part"]);
    assert_ne!(staff(page, 0), staff(page, 1));
    let mut events = HashSet::new();
    let mut notes = HashSet::new();
    for (part_index, part) in parts.iter().enumerate() {
        assert_eq!(part["instrument"]["kind"], "fretted");
        assert_eq!(part["instrument"]["capo"], 0);
        let strings = part["instrument"]["strings"].as_array().unwrap();
        assert_eq!(
            strings
                .iter()
                .map(|string| string["midi"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            [64, 59, 55, 50, 45, 40]
        );
        assert_eq!(part["staves"].as_array().unwrap().len(), 1);
        let bars = part["staves"][0]["bars"].as_array().unwrap();
        assert_eq!(bars.len(), 2);
        for (bar_index, bar) in bars.iter().enumerate() {
            assert_eq!(
                bar["measure"],
                page["score"]["measures"][bar_index]["measure"]
            );
            assert_eq!(bar["writtenKey"], 0);
            let lanes = bar["voices"].as_array().unwrap();
            assert_eq!(lanes.len(), part_index + 1);
            let mut marks = Vec::new();
            for (voice, lane) in lanes.iter().enumerate() {
                assert_eq!(lane["voice"], voice + 1);
                let cells = lane["cells"].as_array().unwrap();
                let expected: Vec<_> = if voice == 0 {
                    (0..8)
                        .map(|i| (2 * i, 2, Some(67 - ((part_index as u64 + i) % 2))))
                        .collect()
                } else {
                    SECOND_VOICE.into_iter().collect()
                };
                assert_eq!(cells.len(), expected.len());
                for (index, (cell, (start, duration, key))) in
                    cells.iter().zip(expected).enumerate()
                {
                    let onset = onset_text(start);
                    let value = match duration {
                        1 => ("sixteenth", 0),
                        2 => ("eighth", 0),
                        3 => ("eighth", 1),
                        4 => ("quarter", 0),
                        _ => unreachable!(),
                    };
                    assert_eq!(cell["onset"], onset);
                    assert_eq!(
                        cell["value"],
                        json!({"base":value.0,"dots":value.1,"tuplet":null})
                    );
                    assert!(events.insert(cell["event"].as_str().unwrap()));
                    let scope = (part_index == 1).then_some(voice + 1);
                    marks.push((
                        start,
                        voice,
                        json!({"onset":onset,"voice":scope,"level":"mf"}),
                    ));
                    if let Some(key) = key {
                        let key = key
                            + u64::from(
                                raised && (part_index, bar_index, voice, index) == (1, 0, 1, 1),
                            );
                        assert_eq!(cell["kind"], "notes");
                        assert_eq!(cell["notes"].as_array().unwrap().len(), 1);
                        let tone = &cell["notes"][0];
                        assert!(notes.insert(tone["note"].as_str().unwrap()));
                        assert_eq!(tone["midi"], key);
                        let (step, alteration, fret) = match key {
                            62 => ("D", 0, 3),
                            63 => ("D", 1, 4),
                            66 => ("F", 1, 2),
                            67 => ("G", 0, 3),
                            _ => unreachable!(),
                        };
                        assert_eq!(tone["stop"], json!({"string":voice+1,"fret":fret}));
                        assert_eq!(
                            tone["sounding"],
                            json!({"step":step,"alteration":alteration,"octave":4})
                        );
                        assert_eq!(
                            tone["written"],
                            json!({"step":step,"alteration":alteration,"octave":5})
                        );
                    } else {
                        assert_eq!(cell["kind"], "rest");
                        assert!(cell.get("notes").is_none());
                    }
                }
            }
            marks.sort_by_key(|(start, voice, _)| (*start, *voice));
            assert_eq!(
                bar["dynamics"],
                json!(
                    marks
                        .into_iter()
                        .map(|(_, _, mark)| mark)
                        .collect::<Vec<_>>()
                )
            );
        }
    }
    assert_eq!((events.len(), notes.len()), (42, 40));
}

fn onset_text(sixteenths: u64) -> String {
    match sixteenths % 4 {
        0 => (sixteenths / 4).to_string(),
        2 => format!("{}/2", sixteenths / 2),
        _ => format!("{sixteenths}/4"),
    }
}

fn assert_compact_preview(host: &mut Host, page: &Json, raised: bool, unison: bool) {
    for rate in [44_100, 48_000] {
        let plan = preview(host, page, rate);
        let actual = plan["holds"].as_array().unwrap().clone();
        let mut expected = Vec::new();
        // Round both absolute boundaries independently at 120 QPM.
        let frame = |sixteenths| (sixteenths * rate + 4) / 8;
        for bar in 0..2 {
            for part_index in 0..2 {
                let owner = &part(page, part_index)["part"];
                let mut hold = |start, duration, key| {
                    expected.push(json!({
                        "start":frame(16*bar + start),"end":frame(16*bar + start + duration),
                        "part":owner,"key":key,"velocity":80
                    }))
                };
                for index in 0..8 {
                    let key = if unison && (part_index, bar, index) == (1, 0, 0) {
                        67
                    } else {
                        67 - ((part_index as u64 + index) % 2)
                    };
                    hold(2 * index, 2, key);
                }
                if part_index == 1 {
                    for (start, duration, key) in SECOND_VOICE {
                        if let Some(key) = key {
                            hold(
                                start,
                                duration,
                                key + u64::from(raised && bar == 0 && start == 3),
                            );
                        }
                    }
                }
            }
        }
        let sorted = |mut holds: Vec<Json>| {
            holds.sort_by_key(|hold| {
                (
                    hold["start"].as_u64().unwrap(),
                    hold["part"].as_str().unwrap().to_owned(),
                    hold["key"].as_u64().unwrap(),
                )
            });
            holds
        };
        assert_eq!(actual.len(), 40);
        let secondary = |start| {
            actual
                .iter()
                .filter(|hold| hold["part"] == part(page, 1)["part"] && hold["start"] == start)
                .collect::<Vec<_>>()
        };
        let (first, second) = if rate == 48_000 {
            (18_000, 114_000)
        } else {
            (16_538, 104_738)
        };
        assert_eq!(secondary(first)[0]["key"], if raised { 63 } else { 62 });
        assert_eq!(secondary(second)[0]["key"], 62);
        assert_eq!(sorted(actual), sorted(expected));
    }
}

/// Read the actual saved identities, including the rest events and owner slots.
fn persisted_identities(project: &Project) -> impl Eq + std::fmt::Debug + use<> {
    project
        .score()
        .unwrap()
        .parts()
        .iter()
        .map(|part| {
            let staves = part
                .staves()
                .iter()
                .map(|staff| {
                    let voices = staff
                        .voices()
                        .iter()
                        .map(|voice| {
                            let events = voice
                                .events()
                                .iter()
                                .map(|event| {
                                    (
                                        event.id(),
                                        event.position(),
                                        event
                                            .notes()
                                            .iter()
                                            .map(|note| note.id())
                                            .collect::<Vec<_>>(),
                                    )
                                })
                                .collect::<Vec<_>>();
                            (voice.number(), events)
                        })
                        .collect::<Vec<_>>();
                    (staff.id(), voices)
                })
                .collect::<Vec<_>>();
            (part.id(), staves)
        })
        .collect::<Vec<_>>()
}

fn compact_associations(host: &Host, report: &Json) -> Vec<Association> {
    let (source, associations) = host.imported_source().unwrap();
    assert_eq!(serde_json::to_value(source).unwrap(), *report);
    let mut expected = HashSet::new();
    for bar in 1..=2 {
        for part in 1..=2 {
            for beat in 1..=8 {
                expected.insert((part, 1, bar, 1, beat));
            }
        }
        for beat in 2..=5 {
            expected.insert((2, 1, bar, 2, beat));
        }
    }
    let mut events = HashSet::new();
    let mut notes = HashSet::new();
    for association in associations {
        let at = association.location;
        assert!(
            expected.remove(&(at.part, at.staff, at.measure, at.voice, at.element)),
            "{at:?}"
        );
        assert!(events.insert(association.event.unwrap()));
        assert!(notes.insert(association.note));
    }
    assert!(expected.is_empty());
    associations.to_vec()
}

fn assert_saved_associations(project: &Project, associations: &[Association]) {
    let parts = project.score().unwrap().parts();
    for association in associations {
        let at = association.location;
        let voice =
            &parts[usize::from(at.part) - 1].staves()[0].voices()[usize::from(at.voice) - 1];
        let cells_per_bar = if at.voice == 2 { 5 } else { 8 };
        let index = (usize::from(at.measure) - 1) * cells_per_bar + at.element as usize - 1;
        let event = &voice.events()[index];
        assert_eq!(Some(event.id()), association.event, "{at:?}");
        assert_eq!(event.notes()[0].id(), association.note, "{at:?}");
    }
}

#[test]
fn explicit_gp7_and_gp8_keep_each_voice_through_approval_edit_and_reopen() {
    for (bytes, name, format, version) in [
        (GP7, "mixed-gp7.gp", "gp7", "7.2"),
        (GP8, "mixed.gp", "gp8", "8.0.0"),
    ] {
        let library = Library::new();
        let mut host = library.host(1);
        let original = open(&mut host, None);
        let (token, report) = upload(&mut host, &original, name, bytes, 1);
        paired_report(&report);
        assert_eq!(report["source"]["format"], format);
        assert_eq!(report["source"]["version"], version);
        assert_eq!(selected(&mut host, &original), original);
        assert!(library.0.read_dir().unwrap().next().is_none());

        let approval = approve(&token, 2);
        let accepted = call(&mut host, approval.clone());
        assert_ne!(accepted["receipt"]["session"], original["score"]["session"]);
        let associations = compact_associations(&host, &report);
        let page = window(
            &mut host,
            &accepted["page"],
            staff(&accepted["page"], 1),
            1,
            0,
            "0",
        );
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["canRedo"], false);
        assert_compact_page(&page, false);
        assert_compact_preview(&mut host, &page, false, false);

        let opening_note = &note(&page, 1, 0, 0, 0)["note"];
        let unison = refret(&mut host, &page, 3, opening_note, 1, 3);
        assert_eq!(note(&unison, 1, 0, 0, 0)["note"], *opening_note);
        assert_ne!(note(&unison, 0, 0, 0, 0)["note"], *opening_note);
        assert_compact_preview(&mut host, &unison, false, true);
        let source = submit(&mut host, &unison, 4, json!({"do":"undo"}));
        assert_eq!(source["score"]["parts"], page["score"]["parts"]);

        let before = window(&mut host, &source, staff(&source, 1), 2, 0, "3/4");
        assert_eq!(before["staff"], *staff(&before, 1));
        assert_eq!(before["voice"], 2);
        let target = &note(&before, 1, 0, 1, 1)["note"];
        let duplicate = note(&before, 1, 1, 1, 1);
        assert_ne!(target, &duplicate["note"]);
        let saved_before = project(
            &mut host,
            &before,
            json!({"action":"save","operation":operation(5)}),
        );
        assert_eq!(saved_before["kind"], "saved");

        let edited = refret(&mut host, &before, 6, target, 2, 4);
        assert_eq!(edited["staff"], before["staff"]);
        assert_eq!(edited["voice"], 2);
        let caret = &edited["stops"][edited["caret"].as_u64().unwrap() as usize];
        assert_eq!(caret["onset"], "3/4");
        assert_eq!(caret["event"], cells(&edited, 1, 0, 1)[1]["event"]);
        assert_eq!(note(&edited, 1, 0, 1, 1)["note"], *target);
        assert_eq!(note(&edited, 1, 1, 1, 1), duplicate);
        assert_compact_page(&edited, true);
        assert_compact_preview(&mut host, &edited, true, false);
        let replay = call(&mut host, approval);
        assert_eq!(replay["receipt"], accepted["receipt"]);
        assert_eq!(replay["page"]["score"]["parts"], edited["score"]["parts"]);
        let undone = submit(&mut host, &edited, 7, json!({"do":"undo"}));
        assert_eq!(undone["score"]["parts"], before["score"]["parts"]);
        assert_compact_preview(&mut host, &undone, false, false);
        let redone = submit(&mut host, &undone, 8, json!({"do":"redo"}));
        assert_eq!(redone["score"]["parts"], edited["score"]["parts"]);
        let saved = project(
            &mut host,
            &redone,
            json!({"action":"save","operation":operation(9)}),
        );
        assert_eq!(saved["kind"], "saved");
        project(
            &mut host,
            &redone,
            json!({"action":"closeProject","operation":operation(10),"discard":false}),
        );
        drop(host);

        let slot = saved["project"]["id"].as_str().unwrap();
        let writer = Writer::open(library.0.join(slot)).unwrap();
        let [first, second] = writer.versions(None, 3).unwrap().try_into().unwrap();
        let original_version = writer.version(first).unwrap();
        let edited_version = writer.version(second).unwrap();
        assert_eq!(writer.current_version(), Some(second));
        assert_saved_associations(&edited_version.project, &associations);
        assert_eq!(
            persisted_identities(&original_version.project),
            persisted_identities(&edited_version.project)
        );
        drop(writer);
        let mut fresh = library.host(2);
        let blank = open(&mut fresh, None);
        let restored = project(&mut fresh, &blank, json!({"action":"open","id":slot}));
        assert_eq!(restored["kind"], "opened");
        let page = window(
            &mut fresh,
            &restored["page"],
            staff(&restored["page"], 1),
            2,
            0,
            "3/4",
        );
        assert_ne!(page["score"]["session"], redone["score"]["session"]);
        assert_ne!(page["staff"], redone["staff"]);
        assert_ne!(note(&page, 1, 0, 1, 1)["note"], *target);
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["canRedo"], false);
        assert_compact_page(&page, true);
        assert_compact_preview(&mut fresh, &page, true, false);
        let diff = project(
            &mut fresh,
            &page,
            json!({
                "action":"compareVersions","head":saved["version"],"before":saved_before["version"],"after":saved["version"],
            }),
        );
        assert_eq!(diff["notes"]["changed"], 1);
        assert_eq!(diff["notes"]["added"], 0);
        assert_eq!(diff["notes"]["removed"], 0);
        let change = &diff["notes"]["sample"][0];
        assert_eq!(change["before"]["midi"], 62);
        assert_eq!(change["after"]["midi"], 63);
        assert_eq!(change["before"]["bar"], 1);
        assert_eq!(change["before"]["voice"], 2);
        assert_eq!(change["before"]["onset"], "3/4");
        assert_eq!(diff["timelineChanged"], false);
        let saved_again = project(
            &mut fresh,
            &page,
            json!({"action":"save","operation":operation(11)}),
        );
        assert_eq!(saved_again["kind"], "saved");
        assert_ne!(saved_again["version"], saved["version"]);
        project(
            &mut fresh,
            &page,
            json!({"action":"closeProject","operation":operation(12),"discard":false}),
        );
        drop(fresh);
        let writer = Writer::open(library.0.join(slot)).unwrap();
        let latest = writer.current_version().unwrap();
        assert_ne!(latest, second);
        let saved_again = writer.version(latest).unwrap();
        assert_eq!(saved_again.digest, edited_version.digest);
        assert_eq!(
            persisted_identities(&saved_again.project),
            persisted_identities(&edited_version.project)
        );
    }
}

#[test]
fn master_order_and_bar_order_keep_distinct_music_in_every_occupied_lane() {
    for (name, bytes) in [("wide-gp7.gp", GP7), ("wide-gp8.gp", GP8)] {
        for shape in [
            &[2, 1][..],
            &[2, 2],
            &[1, 2, 1, 1],
            &[2, 2, 2, 2, 2, 2, 2, 2],
        ] {
            let library = Library::new();
            let mut host = library.host(1);
            let scratch = open(&mut host, None);
            let (token, report) = upload(
                &mut host,
                &scratch,
                name,
                &archive(&wide_source(&gpif(bytes), shape)),
                1,
            );
            paired_report(&report);
            let result = call(&mut host, approve(&token, 2));
            let page = window(
                &mut host,
                &result["page"],
                staff(&result["page"], 0),
                1,
                0,
                "0",
            );
            let mut events = HashSet::new();
            let mut notes = HashSet::new();
            let mut parts = HashSet::new();
            let mut staves = HashSet::new();
            let mut expected = BTreeMap::new();
            assert_eq!(
                page["score"]["parts"].as_array().unwrap().len(),
                shape.len()
            );
            assert_eq!(page["constantQuarterTempo"], "120");
            for (p, &count) in shape.iter().enumerate() {
                let owner = part(&page, p)["part"].as_str().unwrap();
                assert!(parts.insert(owner));
                assert!(staves.insert(staff(&page, p).as_str().unwrap()));
                let bar_sequence = [
                    [64 + p, 68 + p, 64 + p, 68 + p],
                    [68 + p, 64 + p, 64 + p, 68 + p],
                ];
                let level = ["ppp", "pp", "p", "mp", "mf", "f", "ff", "fff"][p];
                for (bar, keys) in bar_sequence.iter().enumerate() {
                    let written = &part(&page, p)["staves"][0]["bars"][bar];
                    let lanes = written["voices"].as_array().unwrap();
                    assert_eq!(lanes.len(), count);
                    let mut marks = Vec::new();
                    for (voice, lane) in lanes.iter().enumerate() {
                        assert_eq!(lane["voice"], voice + 1);
                        let cells = cells(&page, p, bar, voice);
                        assert_eq!(cells.len(), 4);
                        for (beat, (cell, &melody_key)) in cells.iter().zip(keys).enumerate() {
                            let key = if voice == 0 { melody_key } else { 62 };
                            let open_key = if voice == 0 { 64 } else { 59 };
                            let tone = &cell["notes"][0];
                            assert_eq!(cell["kind"], "notes");
                            assert_eq!(cell["onset"], beat.to_string());
                            assert_eq!(
                                cell["value"],
                                json!({"base":"quarter","dots":0,"tuplet":null})
                            );
                            assert_eq!(tone["midi"], key);
                            assert_eq!(tone["stop"], json!({"string":voice+1,"fret":key-open_key}));
                            assert!(events.insert(cell["event"].as_str().unwrap()));
                            assert!(notes.insert(tone["note"].as_str().unwrap()));
                            let scope = (count == 2).then_some(voice + 1);
                            marks.push((
                                beat,
                                voice,
                                json!({"onset":beat.to_string(),"voice":scope,"level":level}),
                            ));
                            let start = 96_000 * bar + 24_000 * beat;
                            assert!(
                                expected
                                    .insert((owner, start, key), start + 24_000)
                                    .is_none()
                            );
                        }
                    }
                    marks.sort_by_key(|(beat, voice, _)| (*beat, *voice));
                    assert_eq!(
                        written["dynamics"],
                        json!(
                            marks
                                .into_iter()
                                .map(|(_, _, mark)| mark)
                                .collect::<Vec<_>>()
                        )
                    );
                }
            }
            let plan = preview(&mut host, &page, 48_000);
            for hold in plan["holds"].as_array().unwrap() {
                let at = (
                    hold["part"].as_str().unwrap(),
                    hold["start"].as_u64().unwrap() as usize,
                    hold["key"].as_u64().unwrap() as usize,
                );
                assert_eq!(
                    expected.remove(&at),
                    Some(hold["end"].as_u64().unwrap() as usize),
                    "{hold}"
                );
            }
            assert!(expected.is_empty());
            let (_, associations) = host.imported_source().unwrap();
            assert_eq!(associations.len(), shape.iter().sum::<usize>() * 8);
            for association in associations {
                let at = association.location;
                assert_eq!(at.staff, 1);
                assert!((1..=shape.len()).contains(&usize::from(at.part)), "{at:?}");
                assert!(
                    (1..=shape[usize::from(at.part) - 1]).contains(&usize::from(at.voice)),
                    "{at:?}"
                );
                assert!((1..=2).contains(&at.measure), "{at:?}");
                assert!((1..=4).contains(&at.element), "{at:?}");
            }
        }
    }
}

fn assert_fatal(report: &Json, code: &str, location: Json) {
    assert_eq!(report["editable"], false, "{report}");
    assert_eq!(report["fatal"], 1, "{report}");
    let issue = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["severity"] == "fatal")
        .unwrap();
    assert_eq!(issue["code"], code, "{report}");
    assert_eq!(issue["location"], location, "{report}");
}

fn at(part: usize, staff: usize, bar: usize, voice: usize, beat: usize) -> Json {
    json!({"part":part,"staff":staff,"measure":bar,"voice":voice,"element":beat})
}

const QUARTER_REST: &str = "<Beat id=\"9\"><Rhythm ref=\"3\"/><Dynamic>MF</Dynamic></Beat>";

#[test]
fn an_explicitly_resting_lane_survives_if_the_same_guitar_sounds() {
    for bytes in [GP7, GP8] {
        let xml = append(&gpif(bytes), "Beats", QUARTER_REST);
        for resting in [1, 2] {
            let material = if resting == 1 {
                replace(
                    &xml,
                    "<Voice id=\"6\"><Beats>1 0 1 0 1 0 1 0</Beats>",
                    "<Voice id=\"6\"><Beats>9 9 9 9</Beats>",
                )
            } else {
                last_second_lane(&xml, "9 9 9 9")
            };
            let library = Library::new();
            let mut host = library.host(1);
            let scratch = open(&mut host, None);
            let (token, report) = upload(&mut host, &scratch, "rests.gp", &archive(&material), 1);
            paired_report(&report);
            let page = call(&mut host, approve(&token, 2))["page"].clone();
            let lane = cells(&page, 1, 1, resting - 1);
            assert_eq!(lane.len(), 4);
            for (beat, cell) in lane.iter().enumerate() {
                assert_eq!(cell["kind"], "rest");
                assert_eq!(cell["onset"], beat.to_string());
                assert_eq!(cell["value"]["base"], "quarter");
            }
            assert!(
                cells(&page, 1, 1, 2 - resting)
                    .iter()
                    .any(|cell| cell["kind"] == "notes")
            );
            let plan = preview(&mut host, &page, 48_000);
            assert_eq!(
                plan["holds"].as_array().unwrap().len(),
                if resting == 1 { 32 } else { 36 }
            );
        }
    }
}

#[test]
fn later_invalid_lanes_name_the_failed_occurrence_and_never_install_a_prefix() {
    for bytes in [GP7, GP8] {
        let source = gpif(bytes);
        let rests = append(&source, "Beats", QUARTER_REST);
        let silent = last_second_lane(
            &replace(
                &rests,
                "<Voice id=\"6\"><Beats>1 0 1 0 1 0 1 0</Beats>",
                "<Voice id=\"6\"><Beats>9 9 9 9</Beats>",
            ),
            "9 9 9 9",
        );
        let empty = append(
            &source,
            "Beats",
            &QUARTER_REST.replace("<Dynamic>", "<Notes/><Dynamic>"),
        );
        let changed_level = append(&source, "Beats", &QUARTER_REST.replace("MF", "F"));
        let tempo = replace(
            &source,
            "</Automations>",
            "<Automation><Type>Tempo</Type><Linear>false</Linear><Bar>1</Bar><Position>0</Position><Value>90 2</Value></Automation></Automations>",
        );
        let library = Library::new();
        let mut host = library.host(1);
        let scratch = open(&mut host, Some(1));
        for (index, (case, input, diagnostic, location)) in [
            (
                "short",
                last_second_lane(&source, "2 3 4 4"),
                "gpEmptyBeat",
                at(2, 1, 2, 2, 0),
            ),
            (
                "long",
                last_second_lane(&source, "2 3 4 4 4 4"),
                "gpBarOverflow",
                at(2, 1, 2, 2, 0),
            ),
            (
                "missing second",
                replace(&source, "6 7 -1 -1", "6 -1 -1 -1"),
                "gpVoice",
                at(2, 1, 2, 2, 0),
            ),
            (
                "missing first",
                replace(&source, "6 7 -1 -1", "-1 7 -1 -1"),
                "gpVoice",
                at(2, 1, 2, 1, 0),
            ),
            (
                "unused third becomes occupied",
                replace(&source, "6 7 -1 -1", "6 7 3 -1"),
                "gpVoice",
                at(2, 1, 2, 3, 0),
            ),
            (
                "voice reuse",
                replace(&source, "6 7 -1 -1", "6 3 -1 -1"),
                "gpVoice",
                at(2, 1, 2, 2, 0),
            ),
            (
                "bar reuse",
                replace(&source, "<Bars>2 3</Bars>", "<Bars>2 1</Bars>"),
                "gpBarReuse",
                at(2, 1, 2, 0, 0),
            ),
            (
                "empty Notes",
                last_second_lane(&empty, "2 3 4 9 4"),
                "gpVoice",
                at(2, 1, 2, 2, 4),
            ),
            ("silent staff", silent, "gpVoice", at(2, 1, 2, 0, 0)),
            (
                "dynamic on later rest",
                last_second_lane(&changed_level, "2 3 4 9 4"),
                "gpDynamic",
                at(2, 1, 2, 2, 4),
            ),
            ("additional tempo", tempo, "gpTempo", at(0, 0, 2, 0, 0)),
        ]
        .into_iter()
        .enumerate()
        {
            let name = format!("{case}.gp");
            let (token, report) = upload(
                &mut host,
                &scratch,
                &name,
                &archive(&input),
                index as u32 + 1,
            );
            assert_fatal(&report, diagnostic, location);
            error(&mut host, approve(&token, 30), "importNotEditable");
            call(&mut host, json!({"call":"importCancel","token":token}));
            error(&mut host, approve(&token, 30), "staleImport");
            assert_eq!(selected(&mut host, &scratch), scratch);
        }
        assert!(library.0.read_dir().unwrap().next().is_none());
    }
}

#[test]
fn checked_beaming_works_on_the_declaring_bar_and_preserves_earlier_music() {
    let first = beaming([2, 2, 2, 2]);
    let changed = beaming([3, 3, 2, 0]);
    for bytes in [GP7, GP8] {
        let source = gpif(bytes);
        for rules in [
            [first.as_str(), ""],
            ["", changed.as_str()],
            [&first, &changed],
        ] {
            let library = Library::new();
            let mut host = library.host(1);
            let scratch = open(&mut host, None);
            let (token, report) = upload(
                &mut host,
                &scratch,
                "beaming.gp",
                &archive(&with_beaming(&source, rules)),
                1,
            );
            paired_report(&report);
            assert!(
                report["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|issue| issue["code"] == "gpBarLayout"),
                "{report}"
            );
            let page = call(&mut host, approve(&token, 2))["page"].clone();
            assert_compact_page(&page, false);
        }
        let extras = replace(
            &first,
            "</XProperties>",
            "<XProperty id=\"27\"><Int>1</Int></XProperty></XProperties>",
        );
        let library = Library::new();
        let mut host = library.host(1);
        let scratch = open(&mut host, None);
        let (_, report) = upload(
            &mut host,
            &scratch,
            "extra-beaming.gp",
            &archive(&with_beaming(&source, ["", &extras])),
            1,
        );
        assert_fatal(&report, "gpPairBeaming", at(0, 0, 2, 0, 0));
    }
}

#[test]
fn cancellation_supersession_and_replay_keep_prior_tab_and_history() {
    let library = Library::new();
    let mut host = library.host(1);
    let launcher = open(&mut host, Some(1));
    let (token, report) = upload(&mut host, &launcher, "mixed.gp", GP8, 1);
    paired_report(&report);
    let approval = approve(&token, 2);
    let installed = call(&mut host, approval.clone());
    let start = window(
        &mut host,
        &installed["page"],
        staff(&installed["page"], 1),
        2,
        0,
        "3/4",
    );
    let edited = refret(
        &mut host,
        &start,
        3,
        &note(&start, 1, 0, 1, 1)["note"],
        2,
        4,
    );
    let prior = submit(&mut host, &edited, 4, json!({"do":"undo"}));
    assert_eq!(prior["canUndo"], false);
    assert_eq!(prior["canRedo"], true);
    assert_eq!(selected(&mut host, &launcher), launcher);

    let (cancelled, _) = upload(&mut host, &prior, "mixed-gp7.gp", GP7, 1);
    call(&mut host, json!({"call":"importCancel","token":cancelled}));
    error(&mut host, approve(&cancelled, 5), "staleImport");

    let (superseded, _) = upload(&mut host, &prior, "mixed-gp7.gp", GP7, 2);
    let bad_sibling = archive(&last_second_lane(&gpif(GP8), "2 3 4 4"));
    let (bad, report) = upload(&mut host, &prior, "bad-sibling.gp", &bad_sibling, 3);
    assert_fatal(&report, "gpEmptyBeat", at(2, 1, 2, 2, 0));
    error(&mut host, approve(&superseded, 6), "staleImport");
    error(&mut host, approve(&bad, 6), "importNotEditable");
    assert_eq!(selected(&mut host, &prior), prior);

    let (stale, _) = upload(&mut host, &prior, "mixed-gp7.gp", GP7, 4);
    let redone = submit(&mut host, &prior, 7, json!({"do":"redo"}));
    error(&mut host, approve(&stale, 8), "staleImport");
    assert_eq!(selected(&mut host, &redone), redone);
    let replay = call(&mut host, approval);
    assert_eq!(replay["receipt"], installed["receipt"]);
    assert_eq!(replay["page"]["score"]["parts"], redone["score"]["parts"]);

    let (second, report) = upload(&mut host, &redone, "mixed-gp7.gp", GP7, 5);
    paired_report(&report);
    let accepted = call(&mut host, approve(&second, 9));
    assert_ne!(
        accepted["receipt"]["session"],
        installed["receipt"]["session"]
    );
    assert_eq!(accepted["page"]["canUndo"], false);
    assert_eq!(accepted["page"]["canRedo"], false);
    error(&mut host, approve(&second, 2), "importConflict");
    assert_eq!(selected(&mut host, &redone), redone);
    assert_eq!(selected(&mut host, &launcher), launcher);
    assert_compact_page(&accepted["page"], false);
    assert!(library.0.read_dir().unwrap().next().is_none());
}

fn real_worker(input: &[u8]) -> (usize, Candidate) {
    // Match the native subprocess limits and read only enough to detect an
    // exceeded wire budget, using the actual executable built by Cargo.
    let mut child = Command::new("/usr/bin/prlimit")
        .args(["--as=1073741824", "--cpu=8", "--"])
        .arg(env!("CARGO_BIN_EXE_import-worker"))
        .arg("dense-ensemble.gp")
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
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut output)
        .unwrap();
    let status = child.wait().unwrap();
    assert!(status.success(), "worker exited with {status}");
    assert!(
        output.len() <= 16 * 1024 * 1024,
        "worker wrote at least {} bytes",
        output.len()
    );
    (output.len(), serde_json::from_slice(&output).unwrap())
}

#[test]
fn real_worker_has_wire_headroom_and_refuses_excess_aggregate_written_events() {
    let xml = gpif(GP8);
    // Only one event per lane sounds in each bar. The admitted case
    // witnesses worker transport separately from the exact source boundary.
    let shape = [2; 8];
    let input = archive(&dense_source(&xml, &shape, 8, false, |_, _, _| 128));
    let (size, candidate) = real_worker(&input);
    let result = candidate.prepare();
    let report = serde_json::to_value(&result.report).unwrap();
    eprintln!(
        "16384 written events: upload={} bytes, worker={} bytes, response headroom={} bytes",
        input.len(),
        size,
        16 * 1024 * 1024 - size
    );
    paired_report(&report);
    assert_eq!(result.associations.len(), 128);
    let project = result.project.unwrap();
    let count: usize = project
        .score()
        .unwrap()
        .parts()
        .iter()
        .flat_map(|part| part.staves())
        .flat_map(|staff| staff.voices())
        .map(|voice| voice.events().len())
        .sum();
    assert_eq!(count, 16_384);

    // Eight paired parts x 16 bars x two voices x 128 written events fits
    // the source event bound, then reaches the existing XML element bound
    // on generated MusicXML. The worker must report that stage precisely.
    let boundary = archive(&dense_source(&xml, &shape, 16, false, |_, _, _| 128));
    let (size, candidate) = real_worker(&boundary);
    eprintln!(
        "32768 written events: upload={} bytes, worker={} bytes before projected XML refusal",
        boundary.len(),
        size,
    );
    let refused = candidate.prepare();
    assert_fatal(
        &serde_json::to_value(&refused.report).unwrap(),
        "gpProjectionLimit",
        Json::Null,
    );
    assert!(refused.project.is_none());
    assert!(refused.associations.is_empty());

    let overflow = |part, bar, voice| match (part, bar, voice) {
        (0, 15, 0) => 113,
        (_, 16, _) => 1,
        _ => 128,
    };
    for all_sound in [false, true] {
        let input = archive(&dense_source(&xml, &shape, 17, all_sound, overflow));
        let (_, candidate) = real_worker(&input);
        let refused = candidate.prepare();
        let location = if all_sound {
            at(8, 1, 17, 2, 1)
        } else {
            Json::Null
        };
        assert_fatal(
            &serde_json::to_value(&refused.report).unwrap(),
            "gpProjectionLimit",
            location,
        );
        assert!(refused.project.is_none());
        assert!(refused.associations.is_empty());
    }
}

#[test]
fn real_worker_applies_the_dynamic_limit_per_staff() {
    let xml = gpif(GP8);
    for overflow in [false, true] {
        let input = archive(&dense_source(
            &xml,
            &[1, 2],
            129,
            false,
            |part, bar, _| match (part, bar) {
                (0, 0) if !overflow => 127,
                (0, 0..=127) => 128,
                _ => 1,
            },
        ));
        let (size, candidate) = real_worker(&input);
        let prepared = candidate.prepare();
        let report = serde_json::to_value(&prepared.report).unwrap();
        if overflow {
            assert_fatal(&report, "gpProjectionLimit", at(1, 1, 129, 1, 1));
            assert!(prepared.project.is_none());
        } else {
            eprintln!(
                "16384 marks on staff 1: upload={} bytes, worker={} bytes, response headroom={} bytes",
                input.len(),
                size,
                16 * 1024 * 1024 - size
            );
            paired_report(&report);
            let project = prepared.project.unwrap();
            let parts = project.score().unwrap().parts();
            assert_eq!(parts[0].staves()[0].dynamics().len(), 16_384);
            assert_eq!(parts[1].staves()[0].dynamics().len(), 258);
        }
    }
}

#[test]
fn an_unqualified_final_sibling_blocks_all_four_guitars() {
    for bytes in [GP7, GP8] {
        let source = wide_source(&gpif(bytes), &[1, 2, 1, 1]);
        // The last track is the first raw definition. The source issue must
        // still point to guitar 4 under MasterTrack order.
        let setup = replace(&source, "<Program>24</Program>", "<Program>40</Program>");
        let ambiguous = replace(
            &source,
            "</GeneralMidi>",
            "</GeneralMidi><MidiConnection><Program>25</Program></MidiConnection>",
        );
        // In the last part only, the second-bar first tone is on beat 2 in
        // the first bar. Reuse that definition as the marked sibling tone.
        let marked = replace(
            &source,
            "<Note id=\"10\"><Properties>",
            "<Note id=\"10\"><Properties><Property name=\"PalmMuted\"><Enable/></Property>",
        );
        let library = Library::new();
        let mut host = library.host(1);
        let blank = open(&mut host, Some(1));
        for (generation, (xml, code, location)) in [
            (setup, "gpInstrument", at(4, 0, 0, 0, 0)),
            (ambiguous, "gpInstrument", at(4, 0, 0, 0, 0)),
            (marked, "gpPalmMute", at(4, 1, 1, 1, 2)),
        ]
        .into_iter()
        .enumerate()
        {
            let (token, report) = upload(
                &mut host,
                &blank,
                "bad-final-part.gp",
                &archive(&xml),
                generation as u32 + 1,
            );
            assert_fatal(&report, code, location);
            error(&mut host, approve(&token, 2), "importNotEditable");
            assert_eq!(selected(&mut host, &blank), blank);
        }
    }
}

const GP7_CHORDS: &[u8] =
    include_bytes!("../../../../tests/fixtures/import/ensemble/chords-gp7.gp");
const GP8_CHORDS: &[u8] = include_bytes!("../../../../tests/fixtures/import/ensemble/chords.gp");

#[test]
fn quarter_chords_survive_supervised_import_in_both_source_orders() {
    let mut failures = Vec::new();
    for (major, control, bytes) in [(7, GP7, GP7_CHORDS), (8, GP8, GP8_CHORDS)] {
        let library = Library::new();
        let mut host = library.host(1);
        let blank = open(&mut host, Some(1));
        let (_, report) = upload(&mut host, &blank, "control.gp", control, 1);
        paired_report(&report);
        let reversed = archive(&replace(
            &gpif(bytes),
            "<Notes>2 3</Notes>",
            "<Notes>3 2</Notes>",
        ));
        for (generation, input) in [(2, bytes), (3, reversed.as_slice())] {
            let (token, report) = upload(&mut host, &blank, "chords.gp", input, generation);
            if report["editable"] != true {
                failures.push(format!("GP{major} source order {generation}: {report}"));
                assert_eq!(selected(&mut host, &blank), blank);
                continue;
            }
            paired_report(&report);
            let page = call(&mut host, approve(&token, generation + 10))["page"].clone();
            assert_eq!(
                cells(&page, 1, 0, 1)[2]["notes"].as_array().unwrap().len(),
                2
            );
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn chord_tone(cell: &Json, string: u8) -> &Json {
    cell["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tone| tone["stop"]["string"] == string)
        .unwrap()
}

fn chord_facts(key: u8) -> Json {
    let (step, alteration, octave, string, fret) = match key {
        55 => ("G", 0, 4, 3, 0),
        62 => ("D", 0, 5, 2, 3),
        63 => ("D", 1, 5, 2, 4),
        _ => unreachable!(),
    };
    json!({
        "midi":key,"stop":{"string":string,"fret":fret},
        "written":{"step":step,"alteration":alteration,"octave":octave},
        "sounding":{"step":step,"alteration":alteration,"octave":octave-1},
    })
}

fn strip_identity(object: &Json, keys: &[&str]) -> Json {
    let mut result = object.clone();
    for key in keys {
        result.as_object_mut().unwrap().remove(*key);
    }
    result
}

fn read_tone_facts(tone: &Json) -> Json {
    json!({
        "midi":tone["midi"],"stop":tone["stop"],
        "written":tone["written"],"sounding":tone["sounding"],
    })
}

fn assert_chords(page: &Json, changed: bool) {
    let mut events = HashSet::new();
    let mut notes = HashSet::new();
    for bar in 0..2 {
        let lane = cells(page, 1, bar, 1);
        assert_eq!(lane.len(), 5);
        assert_eq!(lane[0]["kind"], "rest");
        assert_eq!(
            lane[0]["value"],
            json!({"base":"eighth","dots":1,"tuplet":null})
        );
        assert_eq!(lane[1]["onset"], "3/4");
        assert_eq!(read_tone_facts(chord_tone(&lane[1], 2)), chord_facts(62));
        for (index, cell) in lane.iter().skip(2).enumerate() {
            assert_eq!(cell["onset"], (index + 1).to_string());
            assert_eq!(
                cell["value"],
                json!({"base":"quarter","dots":0,"tuplet":null})
            );
            assert_eq!(cell["notes"].as_array().unwrap().len(), 2);
            assert!(events.insert(cell["event"].as_str().unwrap()));
            for string in [2, 3] {
                let tone = chord_tone(cell, string);
                let key = if string == 3 {
                    55
                } else {
                    62 + u8::from(changed && bar == 0 && index == 0)
                };
                assert_eq!(read_tone_facts(tone), chord_facts(key));
                assert!(notes.insert(tone["note"].as_str().unwrap()));
            }
        }
        let marks = &part(page, 1)["staves"][0]["bars"][bar]["dynamics"];
        assert_eq!(marks.as_array().unwrap().len(), 13);
    }
    assert_eq!((events.len(), notes.len()), (6, 12));
}

fn assert_chord_preview(host: &mut Host, page: &Json, changed: bool) {
    for rate in [44_100, 48_000] {
        let plan = preview(host, page, rate);
        let holds = plan["holds"].as_array().unwrap();
        assert_eq!(holds.len(), 46);
        for bar in 0..2 {
            for quarter in 1..=3 {
                let start = (4 * bar + quarter) * rate / 2;
                let end = start + rate / 2;
                let target = if changed && (bar, quarter) == (0, 1) {
                    63
                } else {
                    62
                };
                for key in [55, target] {
                    assert!(holds.contains(&json!({
                        "part":part(page, 1)["part"],"start":start,"end":end,"key":key,"velocity":80
                    })));
                }
            }
        }
    }
}

fn cell_facts(page: &Json, identities: bool) -> Vec<Json> {
    let mut result = Vec::new();
    for part in 0..2 {
        for bar in 0..2 {
            for voice in 0..=part {
                for cell in cells(page, part, bar, voice) {
                    let mut facts = if identities {
                        cell.clone()
                    } else {
                        strip_identity(cell, &["event"])
                    };
                    if let Some(notes) = facts["notes"].as_array_mut() {
                        for tone in notes {
                            let mut music = read_tone_facts(tone);
                            if identities {
                                music["note"] = tone["note"].clone();
                            }
                            *tone = music;
                        }
                    }
                    result.push(facts);
                }
            }
        }
    }
    result
}

#[test]
fn chord_members_keep_their_own_ids_through_edit_history_and_fresh_open() {
    for (name, bytes) in [("chords-gp7.gp", GP7_CHORDS), ("chords.gp", GP8_CHORDS)] {
        let library = Library::new();

        // The provenance accessor is scoped to the legacy document.
        let mut legacy = library.host(3);
        let blank = open(&mut legacy, None);
        let (token, report) = upload(&mut legacy, &blank, name, bytes, 1);
        paired_report(&report);
        call(&mut legacy, approve(&token, 2));
        let (_, associations) = legacy.imported_source().unwrap();
        assert_eq!(associations.len(), 46);
        for measure in 1..=2 {
            for element in 3..=5 {
                let chord: Vec<_> = associations
                    .iter()
                    .filter(|association| {
                        serde_json::to_value(association.location).unwrap()
                            == at(2, 1, measure, 2, element)
                    })
                    .collect();
                assert_eq!(chord.len(), 2);
                assert_eq!(chord[0].event, chord[1].event);
                assert_ne!(chord[0].note, chord[1].note);
            }
        }
        drop(legacy);

        let mut host = library.host(1);
        let blank = open(&mut host, Some(1));
        let (token, report) = upload(&mut host, &blank, name, bytes, 1);
        paired_report(&report);
        assert_eq!(selected(&mut host, &blank), blank);
        let approval = approve(&token, 2);
        let accepted = call(&mut host, approval.clone());
        let initial = &accepted["page"];
        let initial = window(&mut host, initial, staff(initial, 1), 2, 0, "1");
        assert_chords(&initial, false);
        assert_chord_preview(&mut host, &initial, false);

        let target = &chord_tone(&cells(&initial, 1, 0, 1)[2], 2)["note"];
        let edited = refret(&mut host, &initial, 3, target, 2, 4);
        assert_chords(&edited, true);
        let mut expected = cell_facts(&initial, true);
        let cell = expected
            .iter_mut()
            .find(|cell| cell["event"] == cells(&initial, 1, 0, 1)[2]["event"])
            .unwrap();
        let tone = cell["notes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|tone| tone["note"] == *target)
            .unwrap();
        *tone = chord_facts(63);
        tone["note"] = target.clone();
        assert_eq!(cell_facts(&edited, true), expected);
        let replay = call(&mut host, approval);
        assert_eq!(replay["receipt"], accepted["receipt"]);
        assert_eq!(replay["page"]["score"]["parts"], edited["score"]["parts"]);
        assert_chord_preview(&mut host, &edited, true);

        let undone = submit(&mut host, &edited, 4, json!({"do":"undo"}));
        assert_eq!(undone["score"]["parts"], initial["score"]["parts"]);
        let redone = submit(&mut host, &undone, 5, json!({"do":"redo"}));
        assert_eq!(redone["score"]["parts"], edited["score"]["parts"]);
        let saved = project(
            &mut host,
            &redone,
            json!({"action":"save","operation":operation(6)}),
        );
        assert_eq!(saved["kind"], "saved");
        project(
            &mut host,
            &redone,
            json!({"action":"closeProject","operation":operation(7),"discard":false}),
        );
        drop(host);

        let mut fresh = library.host(2);
        let blank = open(&mut fresh, None);
        let restored = project(
            &mut fresh,
            &blank,
            json!({"action":"open","id":saved["project"]["id"]}),
        );
        assert_eq!(restored["kind"], "opened");
        let page = &restored["page"];
        assert_ne!(page["score"]["session"], redone["score"]["session"]);
        assert_eq!(
            (page["canUndo"].as_bool(), page["canRedo"].as_bool()),
            (Some(false), Some(false))
        );
        assert_chords(page, true);
        assert_eq!(cell_facts(page, false), cell_facts(&redone, false));
        assert_chord_preview(&mut fresh, page, true);
    }
}

fn edit_gp_definition(
    xml: &str,
    element: &str,
    id: u8,
    edit: impl FnOnce(&str) -> String,
) -> String {
    let open = format!("<{element} id=\"{id}\">");
    let end = format!("</{element}>");
    let start = xml.find(&open).unwrap();
    let finish = start + xml[start..].find(&end).unwrap() + end.len();
    let mut result = xml.to_owned();
    result.replace_range(start..finish, &edit(&xml[start..finish]));
    result
}

fn new_gp_note(id: u8, source_string: u8, fret: u8, step: &str, concert: u8) -> String {
    format!(
        "<Note id=\"{id}\"><Properties><Property name=\"String\"><String>{source_string}</String></Property><Property name=\"Fret\"><Fret>{fret}</Fret></Property><Property name=\"ConcertPitch\"><Pitch><Step>{step}</Step><Octave>{concert}</Octave></Pitch></Property><Property name=\"TransposedPitch\"><Pitch><Step>{step}</Step><Octave>{}</Octave></Pitch></Property></Properties></Note>",
        concert + 1
    )
}

#[test]
fn unsupported_raw_chord_members_refuse_the_whole_score_at_the_occurrence() {
    for bytes in [GP7_CHORDS, GP8_CHORDS] {
        let xml = gpif(bytes);
        let definition = |before, after| {
            edit_gp_definition(&xml, "Note", 3, |note| replace(note, before, after))
        };
        let rhythm = |before, after| {
            edit_gp_definition(&xml, "Rhythm", 3, |value| replace(value, before, after))
        };
        let later = append(
            &xml,
            "Beats",
            "<Beat id=\"5\"><Rhythm ref=\"3\"/><Notes>2 2</Notes><Dynamic>MF</Dynamic></Beat>",
        );
        let single = gpif(if bytes == GP7_CHORDS {
            include_bytes!("../../../../tests/fixtures/import/paired/gp7-with-rest.gp")
        } else {
            include_bytes!("../../../../tests/fixtures/import/paired/with-rest.gp")
        });
        let single = replace(
            &append(&single, "Notes", &new_gp_note(3, 3, 0, "G", 4)),
            "<Beat id=\"4\"><Rhythm ref=\"3\"/><Notes>2</Notes>",
            "<Beat id=\"4\"><Rhythm ref=\"3\"/><Notes>2 3</Notes>",
        );
        let other_string_same_key = append(&xml, "Notes", &new_gp_note(4, 2, 5, "G", 4));
        let same_string_other_key = append(&xml, "Notes", &new_gp_note(4, 4, 0, "B", 4));
        let library = Library::new();
        let mut host = library.host(1);
        let blank = open(&mut host, Some(1));
        let opening = at(2, 1, 1, 2, 3);
        for (index, (case, input, code, location)) in [
            ("duplicate", replace(&xml, "<Notes>2 3</Notes>", "<Notes>2 2</Notes>"), "gpNoteReuse", opening.clone()),
            ("written-pitch", definition("<Step>G</Step><Octave>5", "<Step>A</Step><Octave>5"), "gpPairPitch", opening.clone()),
            ("fret", definition("<Fret>0</Fret>", "<Fret>1</Fret>"), "gpPairPitch", opening.clone()),
            ("midi", definition("</Properties>", "<Property name=\"Midi\"><Number>56</Number></Property></Properties>"), "gpPairPitch", opening.clone()),
            ("missing spelling", definition("<Property name=\"TransposedPitch\"><Pitch><Step>G</Step><Octave>5</Octave></Pitch></Property>", ""), "gpVoice", opening.clone()),
            ("same string", edit_gp_definition(
                &replace(&same_string_other_key, "<Notes>2 3</Notes>", "<Notes>2 4</Notes>"),
                "Note", 3, |_| String::new(),
            ), "gpVoice", opening.clone()),
            ("same key", replace(&other_string_same_key, "<Notes>2 3</Notes>", "<Notes>3 4</Notes>"), "gpVoice", opening.clone()),
            ("three tones", replace(&xml, "<Notes>2 3</Notes>", "<Notes>1 2 3</Notes>"), "gpVoice", opening.clone()),
            ("eighth", rhythm("Quarter", "Eighth"), "gpVoice", opening.clone()),
            ("dotted", rhythm("</Rhythm>", "<AugmentationDot count=\"1\"/></Rhythm>"), "gpVoice", opening.clone()),
            ("tuplet", rhythm("</Rhythm>", "<PrimaryTuplet num=\"3\" den=\"2\"/></Rhythm>"), "gpVoice", opening.clone()),
            ("marked", definition("</Note>", "<LetRing/></Note>"), "gpLetRing", opening.clone()),
            ("tie", definition("</Note>", "<Tie origin=\"true\" destination=\"false\"/></Note>"), "gpTie", opening),
            ("single paired guitar", single, "gpVoice", at(1, 1, 1, 2, 3)),
            ("second bar occurrence", last_second_lane(&later, "2 3 4 5 4"), "gpNoteReuse", at(2, 1, 2, 2, 4)),
        ].into_iter().enumerate() {
            let (token, report) = upload(&mut host, &blank, &format!("{case}.gp"), &archive(&input), index as u32 + 1);
            assert_fatal(&report, code, location);
            error(&mut host, approve(&token, 40), "importNotEditable");
            assert_eq!(selected(&mut host, &blank), blank);
        }
    }
}

fn second_bar_part_holds(holds: &[Json], target_part: &Json) -> Vec<(u64, u64, u64)> {
    let mut actual: Vec<_> = holds
        .iter()
        .filter(|hold| hold["part"] == *target_part)
        .map(|hold| {
            (
                hold["start"].as_u64().unwrap(),
                hold["end"].as_u64().unwrap(),
                hold["key"].as_u64().unwrap(),
            )
        })
        .filter(|&(start, end, _)| start < 192_000 && end > 96_000)
        .collect();
    actual.sort_unstable();
    actual
}

#[test]
fn second_bar_hold_selection_detects_a_hold_entering_from_the_previous_bar() {
    let part = json!("2");
    let entering = json!({"part":"2","start":72_000,"end":96_001,"key":55});
    let second = json!({"part":"2","start":96_000,"end":120_000,"key":62});
    assert_eq!(
        second_bar_part_holds(&[entering, second.clone()], &part),
        [(72_000, 96_001, 55), (96_000, 120_000, 62)]
    );

    let first = json!({"part":"2","start":72_000,"end":96_000,"key":55});
    let next = json!({"part":"2","start":192_000,"end":216_000,"key":64});
    let other = json!({"part":"1","start":72_000,"end":96_001,"key":55});
    assert_eq!(
        second_bar_part_holds(&[first, second, next, other], &part),
        [(96_000, 120_000, 62)]
    );
}

fn assert_overlap_music(host: &mut Host, page: &Json, simultaneous: bool) {
    type Tone = (u64, u64, u64);
    let voice_rows = &part(page, 1)["staves"][0]["bars"][1]["voices"];
    assert_eq!(voice_rows[0]["voice"], 1);
    assert_eq!(voice_rows[1]["voice"], 2);
    let first = cells(page, 1, 1, 0);
    let second = cells(page, 1, 1, 1);
    assert_eq!(first.len(), 4);
    assert_eq!(second.len(), 5);
    let notes = |cell: &Json, expected: &[Tone]| {
        assert_eq!(cell["kind"], "notes");
        let mut actual: Vec<Tone> = cell["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tone| {
                (
                    tone["stop"]["string"].as_u64().unwrap(),
                    tone["stop"]["fret"].as_u64().unwrap(),
                    tone["midi"].as_u64().unwrap(),
                )
            })
            .collect();
        actual.sort_unstable();
        assert_eq!(actual, expected);
    };
    let quarter = json!({"base":"quarter","dots":0,"tuplet":null});
    for (number, cell) in first.iter().enumerate() {
        assert_eq!(cell["onset"], number.to_string());
        assert_eq!(cell["value"], quarter);
        if simultaneous {
            notes(cell, &[(4, 2, 52), (5, 0, 45)]);
        } else if number == 0 {
            notes(cell, &[(3, 2, 57), (5, 0, 45)]);
        } else {
            assert_eq!(cell["kind"], "rest");
        }
    }
    assert_eq!(second[0]["kind"], "rest");
    assert_eq!(second[0]["onset"], "0");
    assert_eq!(
        second[0]["value"],
        json!({"base":"eighth","dots":1,"tuplet":null})
    );
    assert_eq!(second[1]["onset"], "3/4");
    assert_eq!(
        second[1]["value"],
        json!({"base":"sixteenth","dots":0,"tuplet":null})
    );
    notes(&second[1], &[(2, 3, 62)]);
    for (number, cell) in (1..=3).zip(&second[2..]) {
        assert_eq!(cell["onset"], number.to_string());
        assert_eq!(cell["value"], quarter);
        notes(cell, &[(2, 3, 62), (3, 0, 55)]);
    }

    let target_part = &part(page, 1)["part"];
    let result = preview(host, page, 48_000);
    let actual = second_bar_part_holds(result["holds"].as_array().unwrap(), target_part);
    let mut expected = vec![(114_000, 120_000, 62)];
    if simultaneous {
        for start in [96_000, 120_000, 144_000, 168_000] {
            expected.extend([(start, start + 24_000, 45), (start, start + 24_000, 52)]);
        }
    } else {
        expected.extend([(96_000, 120_000, 45), (96_000, 120_000, 57)]);
    }
    for start in [120_000, 144_000, 168_000] {
        expected.extend([(start, start + 24_000, 55), (start, start + 24_000, 62)]);
    }
    expected.sort_unstable();
    assert_eq!(actual, expected);
}

#[test]
fn overlapping_chords_keep_their_members_together_and_share_no_string_or_key() {
    for bytes in [GP7_CHORDS, GP8_CHORDS] {
        let mut xml = append(&gpif(bytes), "Notes", &new_gp_note(4, 2, 2, "E", 4));
        xml = append(&xml, "Notes", &new_gp_note(5, 1, 0, "A", 3));
        xml = append(&xml, "Notes", &new_gp_note(6, 3, 2, "A", 4));
        xml = append(&xml, "Notes", &new_gp_note(7, 2, 5, "G", 4));
        xml = append(
            &xml,
            "Rhythms",
            "<Rhythm id=\"4\"><NoteValue>Half</NoteValue></Rhythm>",
        );
        xml = append(
            &xml,
            "Beats",
            concat!(
                "<Beat id=\"5\"><Rhythm ref=\"3\"/><Notes>5 4</Notes><Dynamic>MF</Dynamic></Beat>",
                "<Beat id=\"6\"><Rhythm ref=\"3\"/><Notes>5 6</Notes><Dynamic>MF</Dynamic></Beat>",
                "<Beat id=\"7\"><Rhythm ref=\"4\"/><Notes>6</Notes><Dynamic>MF</Dynamic></Beat>",
                "<Beat id=\"8\"><Rhythm ref=\"3\"/><Notes>5 7</Notes><Dynamic>MF</Dynamic></Beat>",
                "<Beat id=\"9\"><Rhythm ref=\"3\"/><Dynamic>MF</Dynamic></Beat>",
                "<Beat id=\"10\"><Rhythm ref=\"0\"/><Dynamic>MF</Dynamic></Beat>",
            ),
        );
        let lane = |id, beats: &str| {
            let beat_ids = beats
                .split_whitespace()
                .map(|id| id.parse().unwrap())
                .collect::<HashSet<u8>>();
            let mut selected = edit_gp_definition(&xml, "Voice", id, |voice| {
                let start = voice.find("<Beats>").unwrap() + 7;
                let end = voice.find("</Beats>").unwrap();
                format!("{}{beats}{}", &voice[..start], &voice[end..])
            });
            for extra in 5..=10 {
                if !beat_ids.contains(&extra) {
                    selected = edit_gp_definition(&selected, "Beat", extra, |_| String::new());
                }
            }
            for (note, beats) in [(4, &[5][..]), (5, &[5, 6, 8]), (6, &[6, 7]), (7, &[8])] {
                if !beats.iter().any(|id| beat_ids.contains(id)) {
                    selected = edit_gp_definition(&selected, "Note", note, |_| String::new());
                }
            }
            if !beat_ids.contains(&7) {
                selected = edit_gp_definition(&selected, "Rhythm", 4, |_| String::new());
            }
            selected
        };
        let library = Library::new();
        let mut host = library.host(1);
        let blank = open(&mut host, Some(1));
        for (index, (input, owner, lane_index)) in [
            (lane(4, "5 5 5 5"), 2, 0), // the one-voice sibling can also play chords
            (lane(6, "5 5 5 5"), 0, 0), // simultaneous chords on disjoint strings and keys
            (lane(6, "9 9 9 9"), 0, 0), // written silent first lane
            (lane(6, "6 9 9 9"), 0, 0), // two sounding uses of string 3 meet only at a boundary
            (lane(6, "9 6 9 9"), 2, 2), // equal ends, conflict of the second members on string 3
            (lane(6, "9 8 9 9"), 2, 2), // equal ends, conflict of the second members on MIDI 55
            (lane(6, "7 9 9"), 2, 2),   // a half against one of the later chord's members
            (lane(6, "10 6 10 9 9"), 2, 2), // two quarters with staggered starts and ends
        ]
        .into_iter()
        .enumerate()
        {
            let generation = index as u32 + 1;
            let (token, report) = upload(
                &mut host,
                &blank,
                "overlap.gp",
                &archive(&input),
                generation,
            );
            if lane_index == 0 {
                paired_report(&report);
                let page = call(&mut host, approve(&token, 20 + generation))["page"].clone();
                match index {
                    0 => assert_eq!(
                        cells(&page, 0, 1, 0)[0]["notes"].as_array().unwrap().len(),
                        2
                    ),
                    1 => assert_overlap_music(&mut host, &page, true),
                    2 => assert!(
                        cells(&page, 1, 1, 0)
                            .iter()
                            .all(|cell| cell["kind"] == "rest")
                    ),
                    3 => assert_overlap_music(&mut host, &page, false),
                    _ => unreachable!("only four source variants qualify"),
                }
            } else {
                assert_fatal(&report, "gpVoice", at(2, 1, 2, owner, lane_index + 1));
                error(&mut host, approve(&token, 40), "importNotEditable");
                assert_eq!(selected(&mut host, &blank), blank);
            }
        }
    }
}
