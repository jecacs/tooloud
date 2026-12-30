#![cfg(target_os = "linux")]

use std::collections::BTreeSet;
use std::fs::{self, DirBuilder};
use std::io::{Cursor, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::Host;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

#[path = "support/gp6_containers.rs"]
mod gp6_containers;

const MARKED: &[u8] = include_bytes!("../../../../tests/fixtures/import/pick-stroke/repeated.gp");
const PLAIN: &[u8] = include_bytes!("../../../../tests/fixtures/import/pick-stroke/plain.gp");
const SCORE: &str = "Content/score.gpif";
const UP: &str = "<Property name=\"PickStroke\"><Direction>Up</Direction></Property>";
const DOWN: &str = "<Property name=\"PickStroke\"><Direction>Down</Direction></Property>";
const PICK: [&str; 4] = ["up", "down", "up", "down"];
const ONSETS: [&str; 6] = ["0", "1/2", "1", "3/2", "2", "3"];
const PREVIEW_RATES: [(u32, u32); 2] = [(48_000, 12_000), (44_100, 11_025)];

fn operation(id: u32) -> String {
    format!("{id:032x}")
}

fn answer(host: &mut Host, request: &Value) -> Value {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn call(host: &mut Host, request: Value) -> Value {
    let reply = answer(host, &request);
    assert!(reply.get("ok").is_some(), "{request}: {reply}");
    reply["ok"].clone()
}

fn refuse(host: &mut Host, request: Value, reason: &str) {
    let reply = answer(host, &request);
    assert_eq!(reply["error"]["reason"], reason, "{request}: {reply}");
}

fn query() -> Value {
    json!({"first":1,"count":16,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host) -> Value {
    call(
        host,
        json!({"call":"open","score":"guitar","documentOperation":operation(1),"page":query()}),
    )
}

fn read(host: &mut Host, page: &Value) -> Value {
    call(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":query()}),
    )
}

fn submit(host: &mut Host, page: &Value, id: u32, action: Value) -> Value {
    let reply = call(
        host,
        json!({"call":"submit","page":query(),"intent":{
            "session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":operation(id),"action":action
        }}),
    );
    assert_eq!(reply["reply"]["result"], "done", "{reply}");
    reply["page"].clone()
}

fn change_fret(host: &mut Host, page: &Value, operation_id: u32, fret: u8) -> Value {
    let selected = &cells(page, 0)[0]["notes"][0]["note"];
    submit(
        host,
        page,
        operation_id,
        json!({"do":"edit","edits":[
            {"do":"changeFret","note":selected,"stop":{"string":1,"fret":fret}}
        ]}),
    )
}

fn protected_score(host: &mut Host) -> Value {
    let blank = open(host);
    let initial = submit(
        host,
        &blank,
        20,
        json!({"do":"edit","edits":[{
            "do":"insertFret","at":{"staff":blank["staff"],"voice":1,
                "measure":blank["score"]["measures"][0]["measure"],"onset":"0"},
            "stop":{"string":1,"fret":5},"value":{"base":"quarter","dots":0}
        }]}),
    );
    let edited = change_fret(host, &initial, 21, 7);
    let protected = submit(host, &edited, 22, json!({"do":"undo"}));
    assert_eq!(protected["canUndo"], true);
    assert_eq!(protected["canRedo"], true);
    protected
}

fn start(host: &mut Host, from: &Value, name: &str, data: &[u8], generation: u32) -> Value {
    let token = call(
        host,
        json!({
            "call":"importStart","session":from["score"]["session"],"revision":from["score"]["revision"],
            "name":name,"size":data.len(),"generation":generation.to_string(),
        }),
    )["token"]
        .clone();
    call(
        host,
        json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(data)}),
    );
    call(host, json!({"call":"importFinish","token":token}));
    token
}

fn status(token: &Value) -> Value {
    json!({"call":"importStatus","token":token})
}

fn upload(
    host: &mut Host,
    from: &Value,
    name: &str,
    data: &[u8],
    generation: u32,
) -> (Value, Value) {
    let token = start(host, from, name, data, generation);
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let reply = call(host, status(&token));
        match reply["state"].as_str() {
            Some("review") => return (token, reply["report"].clone()),
            Some("parsing") if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            _ => panic!("{name}: expected an import review, got {reply}"),
        }
    }
}

fn approval(token: &Value, id: u32) -> Value {
    json!({"call":"importAccept","token":token,"operation":operation(id)})
}

fn cancel(host: &mut Host, token: &Value) {
    call(host, json!({"call":"importCancel","token":token}));
}

fn diagnostics(report: &Value) -> &[Value] {
    report["diagnostics"].as_array().unwrap()
}

fn pick_capabilities(report: &Value) -> usize {
    report["capabilities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|claim| *claim == "gpPickStroke")
        .count()
}

fn assert_editable(report: &Value, marked: bool) {
    assert_eq!(report["editable"], true, "{report}");
    assert_eq!(report["fatal"], 0, "{report}");
    assert_eq!(pick_capabilities(report), usize::from(marked), "{report}");
}

fn bar(page: &Value, index: usize) -> &Value {
    &page["score"]["parts"][0]["staves"][0]["bars"][index]
}

fn cells(page: &Value, index: usize) -> &[Value] {
    let voices = bar(page, index)["voices"].as_array().unwrap();
    assert_eq!(voices.len(), 1);
    assert_eq!(voices[0]["voice"], 1);
    voices[0]["cells"].as_array().unwrap()
}

fn assert_identities(page: &Value, bars: usize, event_count: usize, tone_count: usize) {
    let mut event_ids = BTreeSet::new();
    let mut note_ids = BTreeSet::new();
    for index in 0..bars {
        assert_eq!(bar(page, index)["voices"][0]["hasGap"], false);
        for cell in cells(page, index) {
            assert!(event_ids.insert(cell["event"].as_str().unwrap()), "{cell}");
            for note in cell["notes"].as_array().into_iter().flatten() {
                assert!(note.get("pickStroke").is_none(), "{note}");
                assert!(note_ids.insert(note["note"].as_str().unwrap()), "{note}");
            }
        }
    }
    assert_eq!(event_ids.len(), event_count);
    assert_eq!(note_ids.len(), tone_count);
}

fn assert_directions(cells: &[Value], directions: &[&str]) {
    assert!(cells.len() >= directions.len());
    for (index, cell) in cells.iter().enumerate() {
        if let Some(direction) = directions.get(index) {
            assert_eq!(cell["pickStroke"], *direction, "{cell}");
        } else {
            assert!(cell.get("pickStroke").is_none(), "{cell}");
        }
    }
}

fn assert_exercise(page: &Value, marked: bool, first_fret: u8) {
    assert_eq!(page["score"]["measureCount"], 1);
    assert_eq!(page["score"]["parts"].as_array().unwrap().len(), 1);
    assert_eq!(
        page["score"]["parts"][0]["staves"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        page["score"]["measures"][0]["meter"],
        json!({"beats":4,"unit":4})
    );
    assert_eq!(page["constantQuarterTempo"], "120");
    assert_eq!(bar(page, 0)["writtenKey"], 0);
    assert_eq!(bar(page, 0)["clef"], "trebleOctaveDown");
    let dynamics = ONSETS.map(|onset| json!({"onset":onset,"voice":null,"level":"f"}));
    assert_eq!(bar(page, 0)["dynamics"], json!(dynamics));
    let instrument = &page["score"]["parts"][0]["instrument"];
    assert_eq!(instrument["capo"], 0);
    assert_eq!(
        instrument["strings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|string| string["midi"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [64, 59, 55, 50, 45, 40]
    );

    let cells = cells(page, 0);
    assert_directions(cells, if marked { &PICK } else { &[] });
    assert_eq!(cells.len(), 6);
    let opening_key = if first_fret == 0 { 64 } else { 66 };
    let written: [&[(u64, u64, u64)]; 6] = [
        &[(1, u64::from(first_fret), opening_key)],
        &[(2, 1, 60)],
        &[(1, 0, 64)],
        &[(2, 1, 60)],
        &[(1, 0, 64), (2, 0, 59), (3, 0, 55)],
        &[],
    ];
    for (index, onset) in ONSETS.into_iter().enumerate() {
        let cell = &cells[index];
        assert_eq!(cell["onset"], onset);
        assert_eq!(cell["kind"], if index == 5 { "rest" } else { "notes" });
        let value = if index < 4 { "eighth" } else { "quarter" };
        assert_eq!(cell["value"], json!({"base":value,"dots":0,"tuplet":null}));
        let mut stops: Vec<_> = cell["notes"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|note| {
                (
                    note["stop"]["string"].as_u64().unwrap(),
                    note["stop"]["fret"].as_u64().unwrap(),
                    note["midi"].as_u64().unwrap(),
                )
            })
            .collect();
        stops.sort_unstable();
        assert_eq!(stops, written[index], "{cell}");
    }
    assert_identities(page, 1, 6, 7);
}

fn preview(host: &mut Host, page: &Value, rate: u32, eighth: u32, first_key: u8) -> Value {
    let plan = call(
        host,
        json!({"call":"preview","session":page["score"]["session"],"revision":page["score"]["revision"],"rate":rate}),
    );
    assert_eq!(plan["rate"], rate);
    assert_eq!(plan["endFrame"], 8 * eighth);
    assert_eq!(
        plan["bars"],
        json!([{"number":1,"start":0,"end":8 * eighth}])
    );
    let mut played: Vec<_> = plan["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| {
            let mut hold = hold.clone();
            assert_eq!(
                hold.as_object_mut().unwrap().remove("part").unwrap(),
                page["score"]["parts"][0]["part"]
            );
            hold
        })
        .collect();
    played.sort_by_key(|hold| {
        (
            hold["start"].as_u64().unwrap(),
            hold["key"].as_u64().unwrap(),
        )
    });
    let expected: Vec<_> = [
        (first_key, 0, 1), (60, 1, 2), (64, 2, 3), (60, 3, 4),
        (55, 4, 6), (59, 4, 6), (64, 4, 6),
    ].into_iter().map(|(key, start, end)| {
        json!({"key":key,"velocity":96,"start":start * eighth,"end":end * eighth})
    }).collect();
    assert_eq!(played, expected);
    json!(played)
}

struct Library(PathBuf);

impl Library {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("too-loud-pick-stroke-{}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path)
    }

    fn host(&self) -> Host {
        Host::default().with_preview_library(self.0.clone())
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn written_pick_directions_edit_and_reopen_without_changing_preview() {
    let library = Library::new();
    let mut host = library.host();
    let original = open(&mut host);
    let mut imported = Vec::new();
    for (index, (name, data, marked)) in [("plain.gp", PLAIN, false), ("repeated.gp", MARKED, true)]
        .into_iter()
        .enumerate()
    {
        let (token, report) = upload(&mut host, &original, name, data, index as u32 + 1);
        assert_editable(&report, marked);
        assert_eq!(
            report["source"],
            json!({
                "displayName":name,"format":"gp7","version":"7.2",
                "contentId":format!("sha256:{:x}", Sha256::digest(data))
            })
        );
        let static_warnings: Vec<_> = diagnostics(&report)
            .iter()
            .filter(|issue| issue["code"] == "gpStaticSound" && issue["location"]["element"] != 0)
            .map(|issue| issue["location"].clone())
            .collect();
        assert!(static_warnings.contains(&at(1)), "{report}");
        assert_eq!(read(&mut host, &original), original);
        assert!(library.0.read_dir().unwrap().next().is_none());

        let request = approval(&token, index as u32 + 2);
        let accepted = call(&mut host, request.clone());
        let page = &accepted["page"];
        assert_ne!(page["score"]["session"], original["score"]["session"]);
        assert_eq!(page["score"]["session"], accepted["receipt"]["session"]);
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["canRedo"], false);
        assert_exercise(page, marked, 0);
        assert_eq!(call(&mut host, request), accepted);
        imported.push((token, accepted));
    }
    let plain = &imported[0].1["page"];
    let (token, accepted) = &imported[1];
    let marked = &accepted["page"];
    assert_ne!(plain["score"]["session"], marked["score"]["session"]);
    for (rate, eighth) in PREVIEW_RATES {
        assert_eq!(
            preview(&mut host, plain, rate, eighth, 64),
            preview(&mut host, marked, rate, eighth, 64)
        );
    }

    let edited = change_fret(&mut host, marked, 4, 2);
    assert_exercise(&edited, true, 2);
    assert_eq!(cells(&edited, 0)[1..], cells(marked, 0)[1..]);
    assert_eq!(cells(&edited, 0)[0]["event"], cells(marked, 0)[0]["event"]);
    assert_eq!(
        cells(&edited, 0)[0]["notes"][0]["note"],
        cells(marked, 0)[0]["notes"][0]["note"]
    );
    let replayed = call(&mut host, approval(token, 3));
    assert_eq!(replayed["receipt"], accepted["receipt"]);
    assert_eq!(replayed["page"], edited);
    let undone = submit(&mut host, &edited, 5, json!({"do":"undo"}));
    assert_eq!(bar(&undone, 0), bar(marked, 0));
    let redone = submit(&mut host, &undone, 6, json!({"do":"redo"}));
    assert_eq!(bar(&redone, 0), bar(&edited, 0));
    assert_eq!(read(&mut host, &original), original);

    for (rate, eighth) in PREVIEW_RATES {
        preview(&mut host, &redone, rate, eighth, 66);
    }
    let saved = call(
        &mut host,
        json!({
            "call":"project","action":"save","operation":operation(7),
            "session":redone["score"]["session"],"revision":redone["score"]["revision"]
        }),
    );
    assert_eq!(saved["kind"], "saved");

    drop(host);
    let mut fresh = library.host();
    let scratch = open(&mut fresh);
    let reopened = call(
        &mut fresh,
        json!({
            "call":"project","action":"open","id":saved["project"]["id"],
            "session":scratch["score"]["session"],"revision":scratch["score"]["revision"]
        }),
    );
    assert_eq!(reopened["kind"], "opened");
    let page = &reopened["page"];
    assert_exercise(page, true, 2);
    assert_eq!(bar_facts(page), bar_facts(&redone));
    assert_eq!(page["canUndo"], false);
    assert_eq!(page["canRedo"], false);
    for (rate, eighth) in PREVIEW_RATES {
        preview(&mut fresh, page, rate, eighth, 66);
    }
}

fn bar_facts(page: &Value) -> Value {
    // IDs in the page are session-local names, including transition candidates.
    fn shorten(value: &mut Value, session: &str) {
        match value {
            Value::Object(object) => {
                for (key, field) in object {
                    if matches!(key.as_str(), "measure" | "event" | "note") {
                        *field = json!(field.as_str().unwrap().strip_prefix(session).unwrap());
                    } else {
                        shorten(field, session);
                    }
                }
            }
            Value::Array(values) => values.iter_mut().for_each(|field| shorten(field, session)),
            _ => (),
        }
    }
    let mut facts = bar(page, 0).clone();
    shorten(&mut facts, page["score"]["session"].as_str().unwrap());
    facts
}

fn source(data: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    let mut xml = String::new();
    zip.by_name(SCORE)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    // Strip fixture indentation so that mutations target tags instead of whitespace.
    xml.lines().map(str::trim).collect()
}

fn package(xml: &str, part_configuration: Option<&[u8]>) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [("VERSION", b"7.0".as_slice()), (SCORE, xml.as_bytes())]
        .into_iter()
        .chain(part_configuration.map(|data| ("Content/PartConfiguration", data)))
    {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn replace(xml: &str, old: &str, new: &str) -> String {
    assert_eq!(xml.matches(old).count(), 1, "{old}");
    xml.replacen(old, new, 1)
}

fn insert_beat(xml: &str, id: u8, added: &str) -> String {
    let start = format!(r#"<Beat id="{id}">"#);
    replace(xml, &start, &format!("{start}{added}"))
}

fn event_mark(property: &str) -> String {
    format!("<Properties>{property}</Properties>")
}

fn at(element: u32) -> Value {
    json!({"part":1,"staff":1,"voice":1,"measure":1,"element":element})
}

fn assert_diagnostic(report: &Value, code: &str, text: &str, location: &Value) {
    assert!(
        diagnostics(report).iter().any(|issue| {
            issue["code"] == code
                && issue["location"] == *location
                && issue["message"].as_str().unwrap().contains(text)
        }),
        "expected {code} at {location} containing {text:?}: {report}"
    );
}

fn assert_blocked(host: &mut Host, before: &Value, token: &Value, report: &Value) {
    assert_eq!(report["editable"], false, "{report}");
    assert_eq!(pick_capabilities(report), 0, "{report}");
    assert!(
        diagnostics(report)
            .iter()
            .any(|issue| issue["reviewOnlyCause"] == true || issue["severity"] == "fatal"),
        "{report}"
    );
    let decision = approval(token, 2);
    refuse(host, decision.clone(), "importNotEditable");
    refuse(host, decision, "importNotEditable");
    refuse(host, approval(token, 3), "importNotEditable");
    assert_eq!(call(host, status(token))["report"], *report);
    assert_eq!(read(host, before), *before);
    cancel(host, token);
    refuse(host, status(token), "staleImport");
    refuse(host, approval(token, 2), "staleImport");
    assert_eq!(read(host, before), *before);
}

#[test]
fn reversed_definitions_and_new_bar_keep_independent_sixteenth_occurrences() {
    let mut xml = source(MARKED);
    let voice_zero = "<Voice id=\"0\"><Beats>0 1 0 1 2 3</Beats></Voice>";
    xml = replace(
        &xml,
        voice_zero,
        concat!(
            "<Voice id=\"0\"><Beats>0 1 0 1 0 1 0 1 2 3</Beats></Voice>",
            "<Voice id=\"1\"><Beats>1 0 1 0 1 0 1 0 2 3</Beats></Voice>",
        ),
    );
    let (left, beat_table) = xml.split_once("</Voices><Beats>").unwrap();
    let (beat_table, tail) = beat_table.split_once("</Beats>").unwrap();
    let reversed = beat_table
        .split_inclusive("</Beat>")
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<String>();
    xml = format!("{left}</Voices><Beats>{reversed}</Beats>{tail}");
    let measure = xml
        .split_once("<MasterBar>")
        .unwrap()
        .1
        .split_once("</MasterBar>")
        .unwrap()
        .0;
    xml = replace(
        &xml,
        "</MasterBars>",
        &format!(
            "<MasterBar>{}</MasterBar></MasterBars>",
            replace(measure, "<Bars>0</Bars>", "<Bars>1</Bars>"),
        ),
    );
    xml = replace(
        &xml,
        "</Bars><Voices>",
        "<Bar id=\"1\"><Clef>G2</Clef><Voices>1 -1 -1 -1</Voices></Bar></Bars><Voices>",
    );
    xml = replace(
        &xml,
        "<NoteValue>Eighth</NoteValue>",
        "<NoteValue>16th</NoteValue>",
    );
    xml = replace(&xml, "<Program>24</Program>", "<Program>25</Program>");
    let mut host = Host::default();
    let blank = open(&mut host);
    let (token, report) = upload(&mut host, &blank, "sixteenths.gp", &package(&xml, None), 1);
    assert_editable(&report, true);
    let accepted = call(&mut host, approval(&token, 2));
    let page = &accepted["page"];
    assert_eq!(page["score"]["measureCount"], 2);
    for (index, directions) in [
        ["up", "down", "up", "down", "up", "down", "up", "down"],
        ["down", "up", "down", "up", "down", "up", "down", "up"],
    ]
    .iter()
    .enumerate()
    {
        let cells = cells(page, index);
        assert_eq!(cells.len(), 10);
        assert_directions(cells, directions);
        for (index, onset) in ["0", "1/4", "1/2", "3/4", "1", "5/4", "3/2", "7/4", "2", "3"]
            .into_iter()
            .enumerate()
        {
            assert_eq!(cells[index]["onset"], onset);
            assert_eq!(
                cells[index]["value"]["base"],
                if index < 8 { "sixteenth" } else { "quarter" }
            );
            if let Some(direction) = directions.get(index) {
                let stop = if *direction == "up" {
                    json!({"string":1,"fret":0})
                } else {
                    json!({"string":2,"fret":1})
                };
                assert_eq!(cells[index]["notes"][0]["stop"], stop);
            }
        }
    }
    assert_identities(page, 2, 20, 22);
}

#[test]
fn malformed_or_unowned_declarations_close_the_plain_path_as_well() {
    let marked = source(MARKED);
    let plain = source(PLAIN);
    let orphan = format!(
        "<Beat id=\"8\"><Rhythm ref=\"0\" /><Notes>0</Notes>{}</Beat>",
        event_mark(UP)
    );
    let stray = format!("<GPRevision>{}</GPRevision>", event_mark(UP));
    let malformed = r#"<Property name="PickStroke"><Direction extra="1">Up</Direction></Property>"#;
    let mut cases = vec![
        (
            "orphan-definition",
            replace(
                &plain,
                "</Beat></Beats>",
                &format!("</Beat>{orphan}</Beats>"),
            ),
        ),
        (
            "unowned-alone",
            replace(&plain, "</GPVersion>", &format!("</GPVersion>{stray}")),
        ),
        (
            "unowned-peer",
            replace(&marked, "</GPVersion>", &format!("</GPVersion>{stray}")),
        ),
        (
            "malformed-alone",
            insert_beat(&plain, 1, &event_mark(malformed)),
        ),
        ("malformed-peer", replace(&marked, DOWN, malformed)),
        (
            "unknown-direction",
            replace(&marked, DOWN, &DOWN.replace("Down", "Sideways")),
        ),
        (
            "missing-direction",
            replace(&marked, DOWN, r#"<Property name="PickStroke" />"#),
        ),
        (
            "duplicate-declaration",
            replace(&marked, DOWN, &format!("{DOWN}{UP}")),
        ),
        (
            "duplicate-direction",
            replace(
                &marked,
                DOWN,
                &DOWN.replace("</Direction>", "</Direction><Direction>Up</Direction>"),
            ),
        ),
        (
            "duplicate-container",
            insert_beat(&marked, 1, &event_mark(UP)),
        ),
        (
            "nested",
            insert_beat(
                &plain,
                1,
                &event_mark(&format!("<NotABeatProperty>{UP}</NotABeatProperty>")),
            ),
        ),
    ];
    // Exercise a declaration in a note's Properties independently of the beat table.
    cases.push((
        "note-property",
        replace(
            &plain,
            "<Note id=\"0\"><Properties>",
            &format!("<Note id=\"0\"><Properties>{UP}"),
        ),
    ));
    let mut host = Host::default();
    let before = protected_score(&mut host);
    for (index, (case, xml)) in cases.into_iter().enumerate() {
        let (token, report) = upload(
            &mut host,
            &before,
            &format!("{case}.gp"),
            &package(&xml, None),
            index as u32 + 1,
        );
        assert_blocked(&mut host, &before, &token, &report);
    }
}

fn tied(plain: &str) -> String {
    let high = plain
        .split_once("<Note id=\"0\">")
        .unwrap()
        .1
        .split_once("</Note>")
        .unwrap()
        .0;
    let mut xml = replace(
        plain,
        "</Note></Notes><Rhythms>",
        &format!(
            "</Note><Note id=\"4\">{high}<Tie origin=\"true\" destination=\"false\"/></Note>         <Note id=\"5\">{high}<Tie origin=\"false\" destination=\"true\"/></Note></Notes><Rhythms>"
        ),
    );
    xml = replace(&xml, "<Notes>0 2 3</Notes>", "<Notes>4 2 3</Notes>");
    insert_beat(&xml, 3, "<Notes>5</Notes>")
}

#[test]
fn unsupported_targets_peers_shapes_and_envelopes_keep_their_review() {
    let marked = source(MARKED);
    let plain = source(PLAIN);
    let brush = r#"<Property name="Brush"><Direction>Down</Direction></Property>"#;
    let unknown = r#"<Property name="Unrecognized"><Enable/></Property>"#;
    let tie = tied(&plain);
    let changed = replace(
        &marked,
        "<Notes>0 2 3</Notes><Dynamic>F</Dynamic>",
        "<Notes>0 2 3</Notes><Dynamic>P</Dynamic>",
    );
    let gp8 = replace(
        &marked,
        "<GPVersion>7.2</GPVersion>",
        "<GPVersion>8.1.0</GPVersion>",
    );
    let gp6 = replace(
        &marked,
        "<GPVersion>7.2</GPVersion>",
        "<GPVersion>6.1.4</GPVersion>",
    );
    let mut cases = vec![
        (
            "chord.gp",
            package(&insert_beat(&plain, 2, &event_mark(UP)), None),
        ),
        (
            "rest.gp",
            package(&insert_beat(&plain, 3, &event_mark(DOWN)), None),
        ),
        (
            "brush-peer.gp",
            package(&replace(&marked, UP, &format!("{UP}{brush}")), None),
        ),
        (
            "unknown-peer.gp",
            package(&replace(&marked, UP, &format!("{UP}{unknown}")), None),
        ),
        (
            "incomplete.gp",
            package(
                &replace(
                    &marked,
                    "<Beats>0 1 0 1 2 3</Beats>",
                    "<Beats>0 1 0 1 2</Beats>",
                ),
                None,
            ),
        ),
        (
            "no-version.gp",
            package(&replace(&marked, "<GPVersion>7.2</GPVersion>", ""), None),
        ),
        (
            "bad-version.gp",
            package(
                &replace(
                    &marked,
                    "<GPVersion>7.2</GPVersion>",
                    "<GPVersion>7.invalid</GPVersion>",
                ),
                None,
            ),
        ),
        ("gp8.gp", package(&gp8, None)),
        ("levels.gp", package(&changed, None)),
        (
            "tied.gp",
            package(&insert_beat(&tie, 1, &event_mark(DOWN)), None),
        ),
    ];
    let legacy = gp6_containers::filesystem(&[("score.gpif", gp6.as_bytes())]);
    cases.push(("legacy.gpx", gp6_containers::compressed(&legacy, &[])));
    let mut host = Host::default();
    let before = protected_score(&mut host);
    let (control, report) = upload(&mut host, &before, "plain-tie.gp", &package(&tie, None), 1);
    assert_editable(&report, false);
    cancel(&mut host, &control);

    for (index, (name, data)) in cases.into_iter().enumerate() {
        let (token, report) = upload(&mut host, &before, name, &data, index as u32 + 2);
        match name {
            "chord.gp" => assert_diagnostic(&report, "gpProfile", "pick stroke", &at(5)),
            "rest.gp" => assert_diagnostic(&report, "gpProfile", "pick stroke", &at(6)),
            "brush-peer.gp" => {
                let first = &diagnostics(&report)[0];
                assert_eq!(first["code"], "gpProfile");
                assert_eq!(first["location"], at(1));
                assert!(first["message"].as_str().unwrap().contains("brush"));
                assert_diagnostic(&report, "gpProfile", "pick stroke", &at(1));
            }
            "unknown-peer.gp" => assert_diagnostic(&report, "gpProfile", "pick stroke", &at(1)),
            "levels.gp" => assert_diagnostic(&report, "gpDynamic", "changes the dynamic", &at(5)),
            _ => (),
        }
        assert_blocked(&mut host, &before, &token, &report);
    }
}

#[test]
fn warning_only_plain_controls_stay_editable_but_marks_require_a_clean_profile() {
    let diagram = concat!(
        r#"<Property name="DiagramCollection"><Items><Item id="0" name="Open position">"#,
        r#"<Diagram stringCount="6" baseFret="0" fretCount="5"><Fret string="5" fret="0"/>"#,
        "</Diagram></Item></Items></Property>",
    );
    let slash_views = [
        0, 0, 0, 2, // Combined and solo views.
        0, 0, 0, 0, 1, 7, // Combined view, with slash flag.
        0, 0, 0, 0, 1, 3, // Individual view, without slash flag.
    ];
    let mut host = Host::default();
    let before = protected_score(&mut host);
    for (index, (case, code, location)) in [
        ("slash-beat", Some("gpSlashDisplay"), at(5)),
        (
            "slash-part",
            Some("gpSlashDisplay"),
            json!({"part":1,"staff":0,"voice":0,"measure":0,"element":0}),
        ),
        (
            "opaque-part",
            Some("gpPartConfiguration"),
            json!({"part":0,"staff":0,"voice":0,"measure":0,"element":0}),
        ),
        ("diagram", Some("gpChordDisplay"), at(5)),
        ("unused-diagram", None, Value::Null),
    ]
    .into_iter()
    .enumerate()
    {
        for (variant, (data, marked)) in [(PLAIN, false), (MARKED, true)].into_iter().enumerate() {
            let mut xml = source(data);
            let config = match case {
                "slash-beat" => {
                    xml = insert_beat(&xml, 2, "<Slashed/>");
                    None
                }
                "slash-part" => Some(slash_views.as_slice()),
                "opaque-part" => Some(b"opaque".as_slice()),
                "diagram" | "unused-diagram" => {
                    xml = replace(
                        &xml,
                        "</Properties></Staff>",
                        &format!("{diagram}</Properties></Staff>"),
                    );
                    if case == "diagram" {
                        xml = insert_beat(&xml, 2, "<Chord>0</Chord>");
                    }
                    None
                }
                _ => unreachable!(),
            };
            let (token, report) = upload(
                &mut host,
                &before,
                &format!("{case}.gp"),
                &package(&xml, config),
                (2 * index + variant + 1) as u32,
            );
            if let Some(code) = code {
                assert_diagnostic(&report, code, "", &location);
            }
            if marked {
                assert_blocked(&mut host, &before, &token, &report);
            } else {
                assert_editable(&report, false);
                cancel(&mut host, &token);
            }
        }
    }
}

#[test]
fn cancelled_superseded_and_stale_reviews_cannot_commit_but_a_fresh_retry_can() {
    let mut host = Host::default();
    let before = protected_score(&mut host);

    let cancelled = start(&mut host, &before, "cancel.gp", MARKED, 1);
    cancel(&mut host, &cancelled);
    refuse(&mut host, status(&cancelled), "staleImport");
    refuse(&mut host, approval(&cancelled, 2), "staleImport");

    let superseded = start(&mut host, &before, "earlier.gp", MARKED, 2);
    let invalid = package(&insert_beat(&source(PLAIN), 3, &event_mark(UP)), None);
    let (denied, denied_report) = upload(&mut host, &before, "denied.gp", &invalid, 3);
    refuse(&mut host, status(&superseded), "staleImport");
    refuse(&mut host, approval(&superseded, 2), "staleImport");
    assert_blocked(&mut host, &before, &denied, &denied_report);

    let (expired, report) = upload(&mut host, &before, "old-revision.gp", MARKED, 4);
    assert_editable(&report, true);
    let newer = submit(&mut host, &before, 23, json!({"do":"redo"}));
    refuse(&mut host, approval(&expired, 2), "staleImport");
    let undone = submit(&mut host, &newer, 24, json!({"do":"undo"}));
    assert_eq!(bar(&undone, 0), bar(&before, 0));
    assert_eq!(undone["canUndo"], true);
    assert_eq!(undone["canRedo"], true);
    let (retry, fresh_report) = upload(&mut host, &undone, "denied.gp", &invalid, 5);
    assert_eq!(fresh_report, denied_report);
    assert_blocked(&mut host, &undone, &retry, &fresh_report);

    let (token, report) = upload(&mut host, &undone, "fresh.gp", MARKED, 6);
    assert_editable(&report, true);
    let accepted = call(&mut host, approval(&token, 2));
    assert_exercise(&accepted["page"], true, 0);
    assert_eq!(call(&mut host, approval(&token, 2)), accepted);
    refuse(&mut host, approval(&token, 3), "importConflict");
    refuse(&mut host, approval(&expired, 2), "importConflict");
    assert_eq!(read(&mut host, &undone), undone);
    assert_eq!(read(&mut host, &accepted["page"]), accepted["page"]);
}

#[test]
fn an_unowned_pick_cannot_enter_through_qualified_written_vibrato() {
    const VIBRATO: &[u8] =
        include_bytes!("../../../../tests/fixtures/import/vibrato/mixed-reused.gp");
    let plain = source(VIBRATO);
    let misplaced = replace(
        &plain,
        "</GPVersion>",
        &format!("</GPVersion><GPRevision>{UP}</GPRevision>"),
    );
    let mut host = Host::default();
    let before = protected_score(&mut host);
    let (control, report) = upload(
        &mut host,
        &before,
        "vibrato-control.gp",
        &package(&plain, None),
        1,
    );
    assert_editable(&report, false);
    assert!(
        report["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("gpWrittenVibrato"))
    );
    let accepted = call(&mut host, approval(&control, 10));
    assert_ne!(
        accepted["page"]["score"]["session"],
        before["score"]["session"]
    );
    assert_eq!(read(&mut host, &before), before);

    let (token, report) = upload(
        &mut host,
        &before,
        "vibrato-misplaced-pick.gp",
        &package(&misplaced, None),
        2,
    );
    assert_diagnostic(
        &report,
        "gpPickStrokeDeclaration",
        "pick stroke declaration",
        &Value::Null,
    );
    assert_blocked(&mut host, &before, &token, &report);
    assert_eq!(read(&mut host, &accepted["page"]), accepted["page"]);
}
