#![cfg(target_os = "linux")]

use std::collections::HashSet;
use std::io::{Cursor, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::{
    Host,
    import::{Candidate, Prepared, parse_xml_or_mxl},
};
use librecompose_project_core::Tie;
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

// Reuse the repository's synthetic guitar and add independently authored lanes.
const XML: &str = include_str!("../../../../tests/fixtures/import/guitar.musicxml");
const BACKUP: &str = "<backup><duration>4</duration></backup>";

fn note(voice: u8, string: u8) -> String {
    let (step, octave) = match string {
        1 => ("E", 5),
        2 => ("B", 4),
        3 => ("G", 4),
        4 => ("D", 4),
        _ => unreachable!(),
    };
    format!(
        "<note><pitch><step>{step}</step><octave>{octave}</octave></pitch><duration>1</duration><voice>{voice}</voice><type>quarter</type><notations><technical><string>{string}</string><fret>0</fret></technical></notations></note>"
    )
}

fn rest(voice: u8, duration: u32, kind: &str) -> String {
    format!(
        "<note><rest/><duration>{duration}</duration><voice>{voice}</voice><type>{kind}</type></note>"
    )
}

fn lane(voice: u8, string: u8) -> String {
    note(voice, string) + &rest(voice, 1, "quarter").repeat(3)
}

fn score(bars: &[(&str, &str)]) -> String {
    let (header, _) = XML.split_once("<measure number=\"1\">").unwrap();
    let setup = XML.split_once("<attributes>").unwrap().1;
    let (setup, _) = setup.split_once("</attributes>").unwrap();
    let mut score = header.to_string();
    for (index, (label, contents)) in bars.iter().enumerate() {
        score.push_str(&format!("<measure number='{label}'>"));
        if index == 0 {
            score.push_str(&format!("<attributes>{setup}</attributes>"));
        }
        score.push_str(contents);
        score.push_str("</measure>");
    }
    score + "</part></score-partwise>"
}

fn archive(xml: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (path, content) in [
        (
            "META-INF/container.xml",
            "<container><rootfiles><rootfile full-path='score.xml'/></rootfiles></container>",
        ),
        ("score.xml", xml),
    ] {
        zip.start_file(path, SimpleFileOptions::default()).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn inputs(xml: &str) -> [(&str, Vec<u8>, &str); 2] {
    [
        ("voices.musicxml", xml.as_bytes().to_vec(), "musicXml"),
        ("voices.mxl", archive(xml), "mxl"),
    ]
}

fn answer(host: &mut Host, request: &Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn call(host: &mut Host, request: Json) -> Json {
    let reply = answer(host, &request);
    assert!(reply.get("ok").is_some(), "{}: {reply}", request["call"]);
    reply["ok"].clone()
}

fn page(voice: u8) -> Json {
    json!({"first":1, "count":2, "step":{"base":"quarter","dots":0,"tuplet":null}, "voice":voice})
}

fn open(host: &mut Host) -> Json {
    call(
        host,
        json!({"call":"open", "score":"guitar", "documentOperation":operation(1), "page":page(1)}),
    )
}

fn read(host: &mut Host, previous: &Json, voice: u8) -> Json {
    call(
        host,
        json!({"call":"read", "session":previous["score"]["session"], "page":page(voice)}),
    )
}

fn upload(
    host: &mut Host,
    original: &Json,
    name: &str,
    bytes: &[u8],
    generation: &str,
) -> (Json, Json) {
    let token = call(host, json!({
        "call":"importStart", "session":original["score"]["session"], "revision":original["score"]["revision"],
        "name":name, "generation":generation, "size":bytes.len(),
    }))["token"].clone();
    call(
        host,
        json!({
            "call":"importChunk", "token":token, "offset":0, "data":STANDARD.encode(bytes),
        }),
    );
    call(host, json!({"call":"importFinish", "token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let reply = call(host, json!({"call":"importStatus", "token":token}));
        match reply["state"].as_str() {
            Some("review") => {
                let report = &reply["report"];
                assert_eq!(report["source"]["displayName"], name);
                assert_eq!(
                    report["source"]["contentId"],
                    format!("sha256:{:x}", Sha256::digest(bytes))
                );
                return (token, report.clone());
            }
            Some("parsing") if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10))
            }
            _ => panic!("The source did not reach review: {reply}"),
        }
    }
}

fn operation(id: u32) -> String {
    format!("{id:032x}")
}

fn accept(token: &Json, id: u32) -> Json {
    json!({"call":"importAccept", "token":token, "operation":operation(id)})
}

fn voices(page: &Json, bar: usize) -> &[Json] {
    page["score"]["parts"][0]["staves"][0]["bars"][bar]["voices"]
        .as_array()
        .unwrap()
}

fn assert_slots(page: &Json, bar: usize, slots: &[u8]) {
    assert_eq!(
        voices(page, bar)
            .iter()
            .map(|lane| lane["voice"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        slots.iter().copied().map(u64::from).collect::<Vec<_>>(),
    );
}

fn submit(host: &mut Host, previous: &Json, voice: u8, id: u32, action: Json) -> Json {
    let result = call(
        host,
        json!({
            "call":"submit", "page":page(voice), "intent":{
                "session":previous["score"]["session"], "expected":previous["score"]["revision"],
                "operation":operation(id), "action":action,
            },
        }),
    );
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result["page"].clone()
}

fn project_call(host: &mut Host, page: &Json, command: Json) -> Json {
    let mut request = command;
    request["call"] = json!("project");
    request["session"] = page["score"]["session"].clone();
    request["revision"] = page["score"]["revision"].clone();
    call(host, request)
}

fn holds(host: &mut Host, page: &Json) -> Vec<(u64, u64, u64)> {
    let plan = call(
        host,
        json!({
            "call":"preview", "session":page["score"]["session"], "revision":page["score"]["revision"],
            "rate":48_000,
        }),
    );
    let mut holds = plan["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| {
            (
                hold["key"].as_u64().unwrap(),
                hold["start"].as_u64().unwrap(),
                hold["end"].as_u64().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    holds.sort_unstable();
    holds
}

fn codes(report: &Json) -> Vec<&str> {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["code"].as_str().unwrap())
        .collect()
}

fn change_fret(note: &Json, string: u8, fret: u8) -> Json {
    json!({"do":"edit", "edits":[{"do":"changeFret", "note":note, "stop":{"string":string,"fret":fret}}]})
}

fn prepare(name: &str, bytes: &[u8]) -> Prepared {
    let candidate = parse_xml_or_mxl(name, bytes);
    serde_json::from_slice::<Candidate>(&serde_json::to_vec(&candidate).unwrap())
        .unwrap()
        .prepare()
}

fn music(page: &Json) -> Vec<Json> {
    voices(page, 0).iter().map(|lane| {
        json!({
            "voice":lane["voice"],
            "cells":lane["cells"].as_array().unwrap().iter().map(|cell| {
                json!({
                    "kind":cell["kind"], "onset":cell["onset"], "value":cell["value"],
                    "notes":cell["notes"].as_array().map(|notes| notes.iter().map(|note| {
                        json!({"midi":note["midi"], "written":note["written"], "stop":note["stop"]})
                    }).collect::<Vec<_>>()),
                })
            }).collect::<Vec<_>>(),
        })
    }).collect()
}

struct Library(PathBuf);

impl Library {
    fn new() -> Self {
        let ticks = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("too-loud-voices-{}-{ticks}", std::process::id()));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .unwrap();
        Self(path)
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn reviewed_numbered_voices_keep_source_slots_in_xml_and_mxl() {
    const OPEN_MIDI: [u8; 4] = [64, 59, 55, 50];
    for slots in [&[1][..], &[1, 2], &[1, 4], &[1, 2, 3, 4]] {
        let bar = slots
            .iter()
            .enumerate()
            .map(|(index, &voice)| lane(voice, index as u8 + 1))
            .collect::<Vec<_>>()
            .join(BACKUP);
        let source = if slots == [1] {
            XML.to_string()
        } else {
            score(&[("1", &bar)])
        };
        for (name, bytes, format) in inputs(&source) {
            let library = Library::new();
            let mut host = Host::preview("00000000-0000-4000-8000-000000000001".into())
                .unwrap()
                .with_preview_library(library.0.clone());
            let original = open(&mut host);
            let (token, report) = upload(&mut host, &original, name, &bytes, "1");
            assert_eq!(report["source"]["format"], format);
            assert_eq!(report["editable"], true, "{format} {slots:?}: {report}");
            assert_eq!(report["diagnostics"], json!([]));
            assert_eq!(read(&mut host, &original, 1), original);
            let approved = accept(&token, 2);
            let accepted = call(&mut host, approved.clone());
            assert_eq!(call(&mut host, approved.clone()), accepted);
            let initial = &accepted["page"];
            assert_ne!(initial["score"]["session"], original["score"]["session"]);
            assert_eq!(initial["score"]["revision"], "0");
            assert_eq!(initial["canUndo"], false);
            assert_eq!(initial["canRedo"], false);
            assert_slots(initial, 0, slots);

            let mut identities = HashSet::new();
            let lanes = voices(initial, 0);
            let prepared = prepare(name, &bytes);
            assert_eq!(prepared.associations.len(), slots.len());
            let project = prepared.project.unwrap();
            for (index, (lane, association)) in lanes.iter().zip(prepared.associations).enumerate()
            {
                let cells = lane["cells"].as_array().unwrap();
                assert_eq!(cells.len(), 4);
                for (offset, cell) in cells.iter().enumerate() {
                    assert_eq!(cell["onset"], offset.to_string());
                    assert_eq!(cell["kind"], if offset == 0 { "notes" } else { "rest" });
                    assert_eq!(
                        cell["value"],
                        json!({"base":"quarter","dots":0,"tuplet":null})
                    );
                    assert!(identities.insert(cell["event"].as_str().unwrap()));
                }
                let notes = cells[0]["notes"].as_array().unwrap();
                assert_eq!(notes.len(), 1);
                assert!(identities.insert(notes[0]["note"].as_str().unwrap()));
                assert_eq!(notes[0]["stop"], json!({"string": index + 1, "fret":0}));
                assert_eq!(notes[0]["midi"], OPEN_MIDI[index]);
                let location = association.location;
                assert_eq!(
                    (
                        location.part,
                        location.staff,
                        location.voice,
                        location.measure
                    ),
                    (1, 1, slots[index], 1)
                );
                assert!(location.element > 0);
                let projection = project.describe_note(association.note).unwrap();
                assert_eq!(projection.midi(), Some(OPEN_MIDI[index]));
                assert_eq!(Some(projection.event), association.event);
            }

            let index = usize::from(slots.len() > 1);
            let slot = slots[index];
            let string = index as u8 + 1;
            let target = &lanes[index]["cells"][0]["notes"][0]["note"];
            let preview = |edited| {
                let mut expected = OPEN_MIDI
                    .iter()
                    .take(slots.len())
                    .enumerate()
                    .map(|(i, &key)| {
                        (
                            u64::from(key + if edited && i == index { 2 } else { 0 }),
                            0,
                            24_000,
                        )
                    })
                    .collect::<Vec<_>>();
                expected.sort_unstable();
                expected
            };
            assert_eq!(initial["score"]["measures"].as_array().unwrap().len(), 1);
            assert_eq!(holds(&mut host, initial), preview(false));
            assert_eq!(read(&mut host, initial, slot)["voice"], slot);
            let edited = submit(&mut host, initial, slot, 3, change_fret(target, string, 2));
            assert_eq!(edited["score"]["revision"], "1");
            assert_eq!(edited["canUndo"], true);
            assert_eq!(edited["canRedo"], false);
            let after = voices(&edited, 0);
            for (other, lane) in lanes
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index)
            {
                assert_eq!(&after[other], lane);
            }
            assert_eq!(
                after[index]["cells"][0]["event"],
                lanes[index]["cells"][0]["event"]
            );
            assert_eq!(after[index]["cells"][0]["notes"][0]["note"], *target);
            assert_eq!(
                after[index]["cells"][0]["notes"][0]["midi"],
                OPEN_MIDI[index] + 2
            );
            assert_eq!(
                after[index]["cells"][0]["notes"][0]["stop"],
                json!({"string":string, "fret":2})
            );
            assert_eq!(holds(&mut host, &edited), preview(true));

            let replay = call(&mut host, approved);
            assert_eq!(replay["receipt"], accepted["receipt"]);
            assert_eq!(
                replay["page"]["score"]["revision"],
                edited["score"]["revision"]
            );
            assert_eq!(voices(&replay["page"], 0), after);
            let undone = submit(&mut host, &edited, slot, 4, json!({"do":"undo"}));
            assert_eq!(voices(&undone, 0), lanes);
            let redone = submit(&mut host, &undone, slot, 5, json!({"do":"redo"}));
            assert_eq!(voices(&redone, 0), after);
            assert_eq!(read(&mut host, &original, 1), original);

            let saved = project_call(
                &mut host,
                &redone,
                json!({"action":"save", "operation":operation(6)}),
            );
            assert_eq!(saved["kind"], "saved");
            let closed = project_call(
                &mut host,
                &redone,
                json!({"action":"closeProject", "operation":operation(7), "discard":false}),
            );
            assert_eq!(closed["kind"], "closed");
            drop(host);
            let mut fresh = Host::preview("00000000-0000-4000-8000-000000000002".into())
                .unwrap()
                .with_preview_library(library.0.clone());
            let scratch = open(&mut fresh);
            let reopened = project_call(
                &mut fresh,
                &scratch,
                json!({"action":"open", "id":saved["project"]["id"]}),
            );
            assert_eq!(reopened["kind"], "opened");
            let reopened = &reopened["page"];
            assert_ne!(reopened["score"]["session"], redone["score"]["session"]);
            assert_eq!(reopened["canUndo"], false);
            assert_eq!(reopened["canRedo"], false);
            assert_eq!(music(reopened), music(&redone));
            assert_eq!(holds(&mut fresh, reopened), preview(true));
        }
    }
}

fn require_refusal(host: &mut Host, token: &Json, id: u32) {
    assert_eq!(
        answer(host, &accept(token, id))["error"]["reason"],
        "importNotEditable"
    );
}

#[test]
fn explicit_rests_fill_slot_four_but_absent_and_forward_only_bars_do_not() {
    let first = lane(1, 1);
    let complete = format!("{first}{BACKUP}{}", lane(4, 2));
    let written_rest = format!("{first}{BACKUP}{}", rest(4, 4, "whole"));
    let forward =
        format!("{first}{BACKUP}<forward><duration>4</duration><voice>4</voice></forward>");
    for (bars, missing) in [
        ([&complete, &complete], None),
        ([&written_rest, &written_rest], None),
        ([&complete, &written_rest], None),
        ([&first, &complete], Some(1)),
        ([&complete, &first], Some(2)),
        ([&complete, &forward], Some(2)),
    ] {
        // Source labels may skip even though both bars are explicitly present.
        let source = score(&[("1", bars[0]), ("7", bars[1])]);
        for (name, bytes, _) in inputs(&source) {
            let mut host = Host::default();
            let original = open(&mut host);
            let (token, report) = upload(&mut host, &original, name, &bytes, "1");
            assert_eq!(report["fatal"], 0, "{report}");
            if let Some(ordinal) = missing {
                assert_eq!(codes(&report), ["incompleteRhythm"], "{report}");
                assert_eq!(report["diagnostics"][0]["location"]["measure"], ordinal);
                assert_eq!(report["diagnostics"][0]["location"]["voice"], 4);
                require_refusal(&mut host, &token, 2);
            } else {
                assert!(codes(&report).is_empty());
                let accepted = call(&mut host, accept(&token, 2));
                let installed = &accepted["page"];
                assert_eq!(installed["score"]["measures"].as_array().unwrap().len(), 2);
                let mut expected = Vec::new();
                for (index, bar) in bars.into_iter().enumerate() {
                    assert_slots(installed, index, &[1, 4]);
                    let frame = index as u64 * 96_000;
                    expected.push((64, frame, frame + 24_000));
                    if bar == &written_rest {
                        let rest = &voices(installed, index)[1]["cells"];
                        assert_eq!(rest.as_array().unwrap().len(), 1);
                        assert_eq!(rest[0]["kind"], "rest");
                        assert_eq!(rest[0]["onset"], "0");
                        assert_eq!(rest[0]["value"]["base"], "whole");
                    } else {
                        expected.push((59, frame, frame + 24_000));
                    }
                }
                expected.sort_unstable();
                assert_eq!(holds(&mut host, installed), expected);
            }
            assert_eq!(read(&mut host, &original, 1), original);
        }
    }
}

fn tie(note: &str, role: &str) -> String {
    note.replace("</duration>", &format!("</duration><tie type='{role}'/>"))
        .replace("<notations>", &format!("<notations><tied type='{role}'/>"))
}

#[test]
fn a_cross_bar_tie_keeps_slot_four_endpoints_and_the_untied_chord_member() {
    let lower = note(4, 2);
    let upper = note(1, 1);
    let before = format!(
        "{}{upper}{BACKUP}{}{}{}",
        rest(1, 1, "quarter").repeat(3),
        rest(4, 1, "quarter").repeat(3),
        tie(&lower, "start"),
        note(4, 3).replacen("<note>", "<note><chord/>", 1),
    );
    let after = format!(
        "{}{BACKUP}{}{}",
        lane(1, 1),
        tie(&lower, "stop"),
        rest(4, 1, "quarter").repeat(3)
    );
    // Both lanes sound B4 at the stop position, on distinct strings. Only the
    // other lane has the stop marker with the original string and fret.
    let same_pitch = lower
        .replace("<string>2</string>", "<string>3</string>")
        .replace("<fret>0</fret>", "<fret>4</fret>");
    let swapped = format!(
        "{}{}{BACKUP}{same_pitch}{}",
        tie(&note(1, 2), "stop"),
        rest(1, 1, "quarter").repeat(3),
        rest(4, 1, "quarter").repeat(3),
    );
    let source = score(&[("1", &before), ("2", &after)]);
    for (name, bytes, _) in inputs(&source) {
        let prepared = prepare(name, &bytes);
        assert!(prepared.report.editable, "{:?}", prepared.report);
        let project = prepared.project.unwrap();
        let music = project.score().unwrap();
        let fourth = &music.parts()[0].staves()[0].voices()[1];
        assert_eq!(fourth.number().get(), 4);
        let start = &fourth.events()[3];
        let stop = &fourth.events()[4];
        assert_eq!(start.position().offset().to_string(), "3");
        assert_eq!(stop.position().offset().to_string(), "0");
        assert_eq!(start.length().value().to_string(), "1");
        assert_eq!(stop.length().value().to_string(), "1");
        assert_eq!(start.notes().len(), 2);
        let origin = start.notes()[0].id();
        let chord = start.notes()[1].id();
        let destination = stop.notes()[0].id();
        assert_ne!(start.id(), stop.id());
        assert_eq!(music.ties(), [Tie::new(origin, destination)]);
        assert_eq!(project.playback_entries(), Some(4));
        for (note, event, measure, midi) in [
            (origin, start.id(), 1, 59),
            (chord, start.id(), 1, 55),
            (destination, stop.id(), 2, 59),
        ] {
            let projection = project.describe_note(note).unwrap();
            let association = prepared
                .associations
                .iter()
                .find(|source| source.note == note)
                .unwrap();
            assert_eq!(projection.midi(), Some(midi));
            assert_eq!(projection.event, event);
            assert_eq!(association.event, Some(event));
            let location = association.location;
            assert_eq!(
                (
                    location.part,
                    location.staff,
                    location.voice,
                    location.measure
                ),
                (1, 1, 4, measure)
            );
            assert!(location.element > 0);
        }

        let mut host = Host::default();
        let original = open(&mut host);
        let (token, report) = upload(&mut host, &original, name, &bytes, "1");
        assert_eq!(report["diagnostics"], json!([]));
        let accepted = call(&mut host, accept(&token, 2));
        let installed = &accepted["page"];
        let origin = &voices(installed, 0)[1]["cells"][3]["notes"][0];
        let destination = &voices(installed, 1)[1]["cells"][0]["notes"][0];
        assert_eq!(origin["tieTo"], destination["note"]);
        assert_eq!(destination["tieFrom"], origin["note"]);
        assert_eq!(
            holds(&mut host, installed),
            [
                (55, 72_000, 96_000),
                (59, 72_000, 120_000),
                (64, 72_000, 96_000),
                (64, 96_000, 120_000),
            ]
        );
    }

    let moved = score(&[("1", &before), ("2", &swapped)]);
    let untied = moved
        .replace("<tie type='start'/>", "")
        .replace("<tied type='start'/>", "")
        .replace("<tie type='stop'/>", "")
        .replace("<tied type='stop'/>", "");
    assert!(
        prepare("untied.musicxml", untied.as_bytes())
            .report
            .editable
    );
    for (name, bytes, _) in inputs(&moved) {
        let mut host = Host::default();
        let original = open(&mut host);
        let (token, report) = upload(&mut host, &original, name, &bytes, "1");
        assert_eq!(report["fatal"], 1, "{report}");
        assert_eq!(codes(&report), ["invalidTie"]);
        require_refusal(&mut host, &token, 2);
        assert_eq!(read(&mut host, &original, 1), original);
    }
}

#[test]
fn slot_four_uses_the_per_lane_display_density_limit() {
    const TRIPLET: &str = "<time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>";

    for (count, divisions) in [(128, 32), (129, 96)] {
        let first = lane(1, 1).replace(
            "<duration>1</duration>",
            &format!("<duration>{divisions}</duration>"),
        );
        let backup = format!("<backup><duration>{}</duration></backup>", divisions * 4);
        let dense = |duration| {
            note(4, 2)
                .replace(
                    "<duration>1</duration>",
                    &format!("<duration>{duration}</duration>"),
                )
                .replace("<type>quarter</type>", "<type>128th</type>")
        };
        let second = if count == 128 {
            dense(1).repeat(128)
        } else {
            dense(3).repeat(126)
                + &dense(2)
                    .replace("</type>", &format!("</type>{TRIPLET}"))
                    .repeat(3)
        };
        let source = score(&[("1", &(first + &backup + &second))]).replace(
            "<divisions>1</divisions>",
            &format!("<divisions>{divisions}</divisions>"),
        );
        for (name, bytes, _) in inputs(&source) {
            let result = prepare(name, &bytes);
            let project = result.project.unwrap();
            let lanes = project.score().unwrap().parts()[0].staves()[0].voices();
            assert_eq!(lanes[0].events().len(), 4);
            assert_eq!(lanes[1].events().len(), count);
            assert_eq!(result.report.fatal, 0);
            assert_eq!(result.report.editable, count == 128, "{:?}", result.report);
            if count == 128 {
                assert!(result.report.diagnostics.is_empty());
            } else {
                let [issue] = result.report.diagnostics.as_slice() else {
                    panic!(
                        "Expected exactly one density diagnostic: {:?}",
                        result.report
                    );
                };
                assert_eq!(issue.code, "displayDensity");
                let location = issue.location.unwrap();
                assert_eq!((location.voice, location.measure), (4, 1));
            }
        }
    }
}

#[test]
fn unsupported_slots_cursor_and_instrument_shapes_stay_review_only_or_fatal() {
    let first = lane(1, 1);
    let valid = format!("{first}{BACKUP}{}", lane(4, 2));
    let valid = score(&[("1", &valid)]);
    let rests = score(&[(
        "1",
        &format!("{}{BACKUP}{}", rest(1, 4, "whole"), rest(4, 4, "whole")),
    )]);
    let second_part = rests
        .split_once("<part id=\"guitar\">")
        .unwrap()
        .1
        .split_once("</part>")
        .unwrap()
        .0;
    let multipart = rests
        .replace(
            "</part-list>",
            "<score-part id='second'><part-name>Second guitar</part-name></score-part></part-list>",
        )
        .replace(
            "</score-partwise>",
            &format!("<part id='second'>{second_part}</part></score-partwise>"),
        );
    let two_staff = valid
        .replace("</time>", "</time><staves>2</staves>")
        .replace("</measure>", &format!("{BACKUP}<note><rest/><duration>4</duration><type>whole</type><staff>2</staff></note></measure>"));
    let forward =
        format!("{first}{BACKUP}<forward><duration>4</duration><voice>4</voice></forward>");
    let partial = format!(
        "{first}{BACKUP}{}{}",
        note(4, 2),
        rest(4, 1, "quarter").repeat(2)
    );
    let collision = format!("{first}{BACKUP}{}", lane(4, 1));
    let missing_primary = lane(4, 2);
    for (source, fatal, expected) in [
        (
            valid.replace("<voice>4", "<voice>5"),
            0,
            &["editorProfile"][..],
        ),
        (
            score(&[("1", &missing_primary)]),
            0,
            &["editorProfile", "emptyMeasure"],
        ),
        (score(&[("1", &forward)]), 0, &["editorProfile"]),
        (score(&[("1", &partial)]), 0, &["incompleteRhythm"]),
        (score(&[("1", &collision)]), 0, &["stringConflict"]),
        (
            valid.replace(BACKUP, "<backup><duration>5</duration></backup>"),
            1,
            &["cursorUnderflow"],
        ),
        (
            rests.replace("<capo>0", "<capo>1"),
            0,
            &["tuningDisplay", "editorProfile"],
        ),
        (
            multipart,
            0,
            &["partDisplay", "partLabel", "editorProfile", "editorProfile"],
        ),
        (two_staff, 0, &["editorProfile"]),
    ] {
        for (name, bytes, _) in inputs(&source) {
            let mut host = Host::default();
            let original = open(&mut host);
            let (token, report) = upload(&mut host, &original, name, &bytes, "1");
            assert_eq!(report["editable"], false, "{report}");
            assert_eq!(report["fatal"], fatal, "{report}");
            assert_eq!(codes(&report), expected, "{report}");
            if expected.contains(&"partLabel") {
                assert_eq!(report["losses"], 4, "{report}");
                assert_eq!(report["diagnostics"][0]["reviewOnlyCause"], true);
                let label = &report["diagnostics"][1];
                assert_eq!(label["severity"], "loss");
                assert!(label.get("reviewOnlyCause").is_none());
                assert_eq!(
                    label["location"],
                    json!({"part":2, "staff":0, "voice":0, "measure":0, "element":0})
                );
            }
            require_refusal(&mut host, &token, 2);
            assert_eq!(read(&mut host, &original, 1), original);
        }
    }

    let defaulted = valid.replace("<voice>1</voice>", "");
    for (name, bytes, _) in inputs(&defaulted) {
        let mut host = Host::default();
        let original = open(&mut host);
        let (token, report) = upload(&mut host, &original, name, &bytes, "1");
        assert_eq!(report["diagnostics"], json!([]));
        assert_slots(&call(&mut host, accept(&token, 2))["page"], 0, &[1, 4]);
    }
}

#[test]
fn declining_and_refusing_numbered_imports_preserve_both_history_directions() {
    let valid = score(&[("1", &format!("{}{BACKUP}{}", lane(1, 1), lane(4, 2)))]);
    let refused = valid.replace("<voice>4", "<voice>5");
    for (source, editable) in [(valid, true), (refused, false)] {
        for (name, bytes, _) in inputs(&source) {
            let mut host = Host::default();
            let original = open(&mut host);
            let insert = |onset, fret| {
                json!({"do":"edit","edits":[{
                    "do":"insertFret",
                    "at":{"staff":original["staff"],"measure":original["score"]["measures"][0]["measure"],"voice":1,"onset":onset},
                    "value":{"base":"quarter","dots":0,"tuplet":null},
                    "stop":{"string":1,"fret":fret},
                }]})
            };
            let first = submit(&mut host, &original, 1, 2, insert("0", 2));
            let second = submit(&mut host, &first, 1, 3, insert("1", 3));
            let staged = submit(&mut host, &second, 1, 4, json!({"do":"undo"}));
            let before = read(&mut host, &staged, 1);
            assert_eq!(before["canUndo"], true);
            assert_eq!(before["canRedo"], true);
            let (token, report) = upload(&mut host, &before, name, &bytes, "1");
            assert_eq!(report["editable"], editable);
            assert_eq!(read(&mut host, &before, 1), before);
            if !editable {
                require_refusal(&mut host, &token, 5);
                assert_eq!(read(&mut host, &before, 1), before);
            }
            call(&mut host, json!({"call":"importCancel", "token":token}));
            assert_eq!(
                answer(&mut host, &accept(&token, 6))["error"]["reason"],
                "staleImport"
            );
            assert_eq!(read(&mut host, &before, 1), before);

            let back = submit(&mut host, &before, 1, 7, json!({"do":"undo"}));
            let forward = submit(&mut host, &back, 1, 8, json!({"do":"redo"}));
            let last = submit(&mut host, &forward, 1, 9, json!({"do":"redo"}));
            assert_eq!(voices(&back, 0), voices(&original, 0));
            assert_eq!(voices(&forward, 0), voices(&first, 0));
            assert_eq!(voices(&last, 0), voices(&second, 0));
        }
    }
}
