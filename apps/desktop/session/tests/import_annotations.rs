#![cfg(target_os = "linux")]

use std::collections::BTreeSet;
use std::fs::{self, DirBuilder};
use std::io::{Cursor, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::Host;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

#[allow(dead_code)]
#[path = "support/gp6_containers.rs"]
mod gp6_containers;

#[path = "support/import_blocker.rs"]
mod import_blocker;
use import_blocker::Blocker;

const PLAIN: &[u8] = include_bytes!("../../../../tests/fixtures/import/beat-annotations/plain.gp");
const TEXT: &[u8] = include_bytes!("../../../../tests/fixtures/import/beat-annotations/text.gp");
const CDATA: &[u8] =
    include_bytes!("../../../../tests/fixtures/import/beat-annotations/text-cdata.gp");
const POSITIVE: &[u8] =
    include_bytes!("../../../../tests/fixtures/import/beat-annotations/positive.gp");
const PADDED: &[u8] =
    include_bytes!("../../../../tests/fixtures/import/beat-annotations/padded.gp");
const EIGHTHS: &[u8] =
    include_bytes!("../../../../tests/fixtures/import/beat-annotations/padded-eighths.gp");
const PICK_STROKES: &[u8] =
    include_bytes!("../../../../tests/fixtures/import/pick-stroke/repeated.gp");

const SCORE: &str = "Content/score.gpif";
const LIGHTLY: &str = "<FreeText>Lightly</FreeText>";
const CDATA_TEXT: &str = "Café & \"e\u{301}\" grad — keep it light";
const PRIVATE_WORD: &str = "PrivateFixtureSentinel";
const RATES: [u32; 2] = [44_100, 48_000];

struct Library(PathBuf);

impl Library {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "too-loud-beat-annotations-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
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

fn operation(id: u32) -> String {
    format!("{id:032x}")
}

fn answer(host: &mut Host, request: &Value) -> Value {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn call(host: &mut Host, request: Value) -> Value {
    let reply = answer(host, &request);
    reply
        .get("ok")
        .unwrap_or_else(|| panic!("{}: {reply}", request["call"]))
        .clone()
}

fn refuse(host: &mut Host, request: Value, reason: &str, case: &str) {
    let reply = answer(host, &request);
    assert_eq!(reply["error"]["reason"], reason, "{case}: {reply}");
    assert!(!reply.to_string().contains(PRIVATE_WORD), "{case}");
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
    let result = call(
        host,
        json!({"call":"submit","page":query(),"intent":{
            "session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":operation(id),"action":action
        }}),
    );
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result["page"].clone()
}

fn change_fret(host: &mut Host, page: &Value, id: u32, fret: u8) -> Value {
    submit(
        host,
        page,
        id,
        json!({"do":"edit","edits":[{"do":"changeFret","note":cells(page, 0)[0]["notes"][0]["note"],
            "stop":{"string":1,"fret":fret}}]}),
    )
}

fn insert_fret(host: &mut Host, page: &Value, id: u32, index: usize) -> Value {
    submit(
        host,
        page,
        id,
        json!({"do":"edit","edits":[{"do":"insertFret","at":{
            "staff":page["staff"],"voice":1,"measure":page["score"]["measures"][index]["measure"],
            "onset":"0"
        },"stop":{"string":1,"fret":5},"value":{"base":"quarter","dots":0}}]}),
    )
}

fn protected_score(host: &mut Host) -> Value {
    let blank = open(host);
    let initial = insert_fret(host, &blank, 2, 0);
    let edited = change_fret(host, &initial, 3, 7);
    let page = submit(host, &edited, 4, json!({"do":"undo"}));
    assert_eq!(page["canUndo"], true);
    assert_eq!(page["canRedo"], true);
    page
}

fn status(token: &Value) -> Value {
    json!({"call":"importStatus","token":token})
}

fn approval(token: &Value, id: u32) -> Value {
    json!({"call":"importAccept","token":token,"operation":operation(id)})
}

fn review(
    host: &mut Host,
    from: &Value,
    name: &str,
    data: &[u8],
    generation: u32,
) -> (Value, Value) {
    let started = call(
        host,
        json!({"call":"importStart","session":from["score"]["session"],"revision":from["score"]["revision"],
            "name":name,"size":data.len(),"generation":generation.to_string()}),
    );
    let token = &started["token"];
    for (index, chunk) in data.chunks(64 * 1024).enumerate() {
        call(
            host,
            json!({"call":"importChunk","token":token,"offset":index * 64 * 1024,"data":STANDARD.encode(chunk)}),
        );
    }
    call(host, json!({"call":"importFinish","token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let response = call(host, status(token));
        match response["state"].as_str() {
            Some("review") => {
                let report = response["report"].clone();
                assert_eq!(
                    report["source"]["contentId"],
                    format!("sha256:{:x}", Sha256::digest(data)),
                    "{name}"
                );
                return (token.clone(), report);
            }
            Some("parsing") if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            _ => panic!("{name}: expected an import review, got {response}"),
        }
    }
}

fn capability(report: &Value, claim: &str) -> usize {
    report["capabilities"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|value| *value == claim)
        .count()
}

fn diagnostics(report: &Value) -> &[Value] {
    report["diagnostics"].as_array().unwrap()
}

fn accept(
    host: &mut Host,
    from: &Value,
    name: &str,
    data: &[u8],
    generation: u32,
    text: bool,
) -> (Value, Value, Value) {
    let (token, report) = review(host, from, name, data, generation);
    assert_eq!(report["editable"], true, "{name}: {report}");
    assert_eq!(report["fatal"], 0, "{name}: {report}");
    assert_eq!(report["source"]["format"], "gp7", "{name}");
    assert_eq!(report["source"]["version"], "7.2", "{name}");
    assert_eq!(
        capability(&report, "gpBeatText"),
        usize::from(text),
        "{name}"
    );
    assert!(
        diagnostics(&report).iter().all(|issue| {
            !matches!(
                issue["code"].as_str(),
                Some("gpProfile" | "tempoDisplay" | "dynamicDisplay")
            ) && issue.get("reviewOnlyCause").and_then(Value::as_bool) != Some(true)
        }),
        "{name}: {report}"
    );
    assert_eq!(read(host, from), *from);
    let request = approval(&token, 10 + generation);
    let accepted = call(host, request.clone());
    let page = &accepted["page"];
    assert_eq!(page["score"]["session"], accepted["receipt"]["session"]);
    assert_ne!(page["score"]["session"], from["score"]["session"]);
    assert_eq!(page["canUndo"], false);
    assert_eq!(page["canRedo"], false);
    assert_eq!(call(host, request), accepted);
    assert_eq!(read(host, from), *from);
    (token, report, accepted)
}

const OPENING_BAR: Option<[u16; 5]> = Some([1, 1, 0, 1, 0]);
const FIRST_ATTACK: Option<[u16; 5]> = Some([1, 1, 1, 1, 1]);
const BAR_MARKINGS: &str =
    "GP bar markings or navigation beyond ordinary repeats are outside the editable profile.";
const BEAT_FIELDS: Blocker = Blocker::review_only(
    "gpProfile",
    "GP beat techniques, effects or formatting beyond written dynamics are outside the editable profile.",
    OPENING_BAR,
);
const PICK_FIELDS: Blocker = Blocker::review_only(
    "gpProfile",
    "GP beat pick stroke directions are outside the editable profile.",
    FIRST_ATTACK,
);

fn blocked(
    host: &mut Host,
    from: &Value,
    name: &str,
    data: &[u8],
    generation: u32,
    expected: Blocker,
) -> Value {
    let (token, report) = review(host, from, name, data, generation);
    assert!(!report.to_string().contains(PRIVATE_WORD), "{name}");
    assert_eq!(report["editable"], false, "{name}: {report}");
    assert_eq!(capability(&report, "gpBeatText"), 0, "{name}: {report}");
    expected.check(&report, name);

    let request = approval(&token, 10 + generation);
    refuse(host, request.clone(), "importNotEditable", name);
    refuse(host, request.clone(), "importNotEditable", name);
    refuse(
        host,
        approval(&token, 1_000 + generation),
        "importNotEditable",
        name,
    );
    assert_eq!(call(host, status(&token))["report"], report, "{name}");
    assert_eq!(read(host, from), *from, "{name}");
    call(host, json!({"call":"importCancel","token":token}));
    refuse(host, status(&token), "staleImport", name);
    refuse(host, request, "staleImport", name);
    assert_eq!(read(host, from), *from, "{name}");
    report
}

fn bars(page: &Value) -> &[Value] {
    let parts = page["score"]["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 1);
    let staves = parts[0]["staves"].as_array().unwrap();
    assert_eq!(staves.len(), 1);
    staves[0]["bars"].as_array().unwrap()
}

fn cells(page: &Value, index: usize) -> &[Value] {
    let voices = bars(page)[index]["voices"].as_array().unwrap();
    assert_eq!(voices.len(), 1);
    assert_eq!(voices[0]["voice"], 1);
    voices[0]["cells"].as_array().unwrap()
}

fn grid(page: &Value, count: usize, beats: usize) {
    assert_eq!(page["score"]["measureCount"], count);
    assert_eq!(page["constantQuarterTempo"], "120");
    let measures = page["score"]["measures"].as_array().unwrap();
    assert_eq!(measures.len(), count);
    for (index, (bar, measure)) in bars(page).iter().zip(measures).enumerate() {
        assert_eq!(measure["number"], index + 1);
        assert_eq!(measure["meter"], json!({"beats":beats,"unit":4}));
        assert_eq!(bar["writtenKey"], 0);
        assert_eq!(bar["clef"], "trebleOctaveDown");
    }
}

fn text_owners(page: &Value) -> Vec<(usize, &str, &str)> {
    let mut owners = Vec::new();
    let mut event_ids = BTreeSet::new();
    let mut note_ids = BTreeSet::new();
    for index in 0..bars(page).len() {
        for cell in cells(page, index) {
            if cell["kind"] != "space" {
                assert!(event_ids.insert(cell["event"].as_str().unwrap()), "{cell}");
            }
            if let Some(text) = cell.get("beatText") {
                assert_eq!(cell["kind"], "notes");
                owners.push((
                    index,
                    cell["onset"].as_str().unwrap(),
                    text.as_str().unwrap(),
                ));
            }
            for note in cell["notes"].as_array().into_iter().flatten() {
                assert!(note.get("beatText").is_none());
                assert!(note_ids.insert(note["note"].as_str().unwrap()), "{note}");
            }
        }
    }
    owners
}

fn stops(cell: &Value) -> Vec<(u64, u64, u64)> {
    let mut result: Vec<_> = cell["notes"]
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
    result.sort_unstable();
    result
}

fn text_score(page: &Value, first: (u64, u64), owners: &[(usize, &str, &str)]) {
    grid(page, 1, 4);
    assert_eq!(text_owners(page), owners);
    assert_eq!(cells(page, 0).len(), 6);
    let expected: [&[(u64, u64, u64)]; 6] = [
        &[(1, first.0, first.1)],
        &[(2, 1, 60)],
        &[(1, 0, 64)],
        &[(2, 1, 60)],
        &[(1, 0, 64), (2, 0, 59), (3, 0, 55)],
        &[],
    ];
    let onsets = ["0", "1/2", "1", "3/2", "2", "3"];
    for (index, cell) in cells(page, 0).iter().enumerate() {
        assert_eq!(cell["onset"], onsets[index]);
        assert_eq!(cell["kind"], if index == 5 { "rest" } else { "notes" });
        let value = if index < 4 { "eighth" } else { "quarter" };
        assert_eq!(cell["value"], json!({"base":value,"dots":0,"tuplet":null}));
        assert_eq!(stops(cell), expected[index]);
    }
}

fn blank(page: &Value, index: usize) {
    assert!(!cells(page, index).is_empty());
    assert!(cells(page, index).iter().all(|cell| {
        cell["kind"] == "space" && cell.get("beatText").is_none() && stops(cell).is_empty()
    }));
    assert!(bars(page)[index].get("dynamics").is_none());
}

fn rhythm_score(page: &Value, eighths: bool) {
    grid(page, 4, 2);
    assert!(text_owners(page).is_empty());
    let onsets: &[_] = if eighths {
        &["0", "1/2", "1", "3/2"]
    } else {
        &["0", "1"]
    };
    for index in 0..3 {
        assert_eq!(cells(page, index).len(), onsets.len());
        for (i, (cell, onset)) in cells(page, index).iter().zip(onsets).enumerate() {
            assert_eq!(cell["onset"], *onset);
            assert_eq!(cell["kind"], "notes");
            let value = if eighths { "eighth" } else { "quarter" };
            assert_eq!(cell["value"], json!({"base":value,"dots":0,"tuplet":null}));
            let expected = if i % 2 == 0 { (1, 0, 64) } else { (2, 1, 60) };
            assert_eq!(stops(cell), [expected]);
        }
    }
    blank(page, 3);
}

type Hold = (u64, u64, u64, u64);

fn preview(host: &mut Host, page: &Value, rate: u32, quarters_per_bar: u32) -> Vec<Hold> {
    let plan = call(
        host,
        json!({"call":"preview","session":page["score"]["session"],"revision":page["score"]["revision"],"rate":rate}),
    );
    let frames_per_bar = rate / 2 * quarters_per_bar;
    let count = u32::try_from(bars(page).len()).unwrap();
    let expected_bars: Vec<_> = (0..count)
        .map(|i| json!({"number":i+1,"start":i*frames_per_bar,"end":(i+1)*frames_per_bar}))
        .collect();
    assert_eq!(plan["rate"], rate);
    assert_eq!(plan["endFrame"], count * frames_per_bar);
    assert_eq!(plan["bars"], json!(expected_bars));
    let mut holds: Vec<_> = plan["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| {
            assert_eq!(hold["part"], page["score"]["parts"][0]["part"]);
            (
                hold["start"].as_u64().unwrap(),
                hold["end"].as_u64().unwrap(),
                hold["key"].as_u64().unwrap(),
                hold["velocity"].as_u64().unwrap(),
            )
        })
        .collect();
    holds.sort_unstable();
    holds
}

fn expected_text_holds(rate: u32, first_key: u64) -> [Hold; 7] {
    let eighth = u64::from(rate) / 4;
    [
        (0, eighth, first_key, 96),
        (eighth, 2 * eighth, 60, 96),
        (2 * eighth, 3 * eighth, 64, 96),
        (3 * eighth, 4 * eighth, 60, 96),
        (4 * eighth, 6 * eighth, 55, 96),
        (4 * eighth, 6 * eighth, 59, 96),
        (4 * eighth, 6 * eighth, 64, 96),
    ]
}

fn save(host: &mut Host, page: &Value, id: u32) -> Value {
    let response = call(
        host,
        json!({"call":"project","action":"save","operation":operation(id),
            "session":page["score"]["session"],"revision":page["score"]["revision"]}),
    );
    assert_eq!(response["kind"], "saved");
    response["project"]["id"].clone()
}

fn reopen(host: &mut Host, project_id: Value) -> Value {
    let scratch = open(host);
    let response = call(
        host,
        json!({"call":"project","action":"open","id":project_id,
            "session":scratch["score"]["session"],"revision":scratch["score"]["revision"]}),
    );
    assert_eq!(response["kind"], "opened");
    assert_eq!(response["page"]["canUndo"], false);
    assert_eq!(response["page"]["canRedo"], false);
    response["page"].clone()
}

#[test]
fn repeated_beat_text_keeps_ownership_across_edit_history_and_reopening() {
    let library = Library::new();
    let mut host = library.host();
    let original = protected_score(&mut host);
    let (_, _, plain) = accept(&mut host, &original, "plain.gp", PLAIN, 1, false);
    let (token, _, marked) = accept(&mut host, &original, "text.gp", TEXT, 2, true);
    let plain = &plain["page"];
    let page = &marked["page"];
    let owners = [(0, "0", "Lightly"), (0, "1", "Lightly")];
    text_score(plain, (0, 64), &[]);
    text_score(page, (0, 64), &owners);
    for rate in RATES {
        let unmarked = preview(&mut host, plain, rate, 4);
        assert_eq!(unmarked, expected_text_holds(rate, 64));
        assert_eq!(preview(&mut host, page, rate, 4), unmarked);
    }

    let edited = change_fret(&mut host, page, 20, 2);
    text_score(&edited, (2, 66), &owners);
    assert_eq!(cells(&edited, 0)[1..], cells(page, 0)[1..]);
    assert_eq!(cells(&edited, 0)[0]["event"], cells(page, 0)[0]["event"]);
    assert_eq!(
        cells(&edited, 0)[0]["notes"][0]["note"],
        cells(page, 0)[0]["notes"][0]["note"]
    );
    let replayed = call(&mut host, approval(&token, 12));
    assert_eq!(replayed["receipt"], marked["receipt"]);
    assert_eq!(replayed["page"], edited);

    let undone = submit(&mut host, &edited, 21, json!({"do":"undo"}));
    assert_eq!(bars(&undone), bars(page));
    let redone = submit(&mut host, &undone, 22, json!({"do":"redo"}));
    assert_eq!(bars(&redone), bars(&edited));
    assert_eq!(read(&mut host, &original), original);

    let id = save(&mut host, &redone, 23);
    drop(host);
    let mut fresh = library.host();
    let reopened = reopen(&mut fresh, id);
    text_score(&reopened, (2, 66), &owners);
    for (before, after) in cells(&redone, 0).iter().zip(cells(&reopened, 0)) {
        let identity = |page: &Value, id: &Value| {
            id.as_str()
                .unwrap()
                .strip_prefix(page["score"]["session"].as_str().unwrap())
                .unwrap()
                .to_owned()
        };
        assert_eq!(
            identity(&redone, &before["event"]),
            identity(&reopened, &after["event"])
        );
    }
    for rate in RATES {
        assert_eq!(
            preview(&mut fresh, &reopened, rate, 4),
            expected_text_holds(rate, 66)
        );
    }
}

#[test]
fn padded_grouping_discloses_layout_and_keeps_a_real_blank_after_reopening() {
    let library = Library::new();
    let mut host = library.host();
    let original = protected_score(&mut host);
    let mut reference = Vec::new();
    let mut saved = None;
    for (i, (name, data, eighths)) in [
        ("positive.gp", POSITIVE, false),
        ("padded.gp", PADDED, false),
        ("padded-eighths.gp", EIGHTHS, true),
    ]
    .into_iter()
    .enumerate()
    {
        let (_, report, accepted) = accept(&mut host, &original, name, data, i as u32 + 1, false);
        assert_eq!(capability(&report, "gpBlankSuffix"), 1);
        let layout: Vec<_> = diagnostics(&report)
            .iter()
            .filter(|issue| issue["code"] == "gpBarLayout")
            .collect();
        assert_eq!(layout.len(), 1, "{name}: {report}");
        assert_eq!(layout[0]["location"]["element"], 0);
        let page = &accepted["page"];
        rhythm_score(page, eighths);
        let holds: Vec<_> = RATES
            .into_iter()
            .map(|rate| preview(&mut host, page, rate, 2))
            .collect();
        for (rate, actual) in RATES.into_iter().zip(&holds) {
            let step = u64::from(rate) / if eighths { 4 } else { 2 };
            let count = if eighths { 12 } else { 6 };
            let expected: Vec<_> = (0..count)
                .map(|note| {
                    (
                        note * step,
                        (note + 1) * step,
                        if note % 2 == 0 { 64 } else { 60 },
                        96,
                    )
                })
                .collect();
            assert_eq!(*actual, expected);
        }
        match name {
            "positive.gp" => reference = holds,
            "padded.gp" => assert_eq!(holds, reference),
            _ => {}
        }
        if name != "padded.gp" {
            continue;
        }

        let edited = insert_fret(&mut host, page, 20, 3);
        assert_eq!(&bars(&edited)[..3], &bars(page)[..3]);
        assert_eq!(stops(&cells(&edited, 3)[0]), [(1, 5, 69)]);
        let undone = submit(&mut host, &edited, 21, json!({"do":"undo"}));
        assert_eq!(bars(&undone), bars(page));
        let redone = submit(&mut host, &undone, 22, json!({"do":"redo"}));
        assert_eq!(bars(&redone), bars(&edited));
        let undone = submit(&mut host, &redone, 23, json!({"do":"undo"}));
        saved = Some(save(&mut host, &undone, 24));
        assert_eq!(read(&mut host, &original), original);
    }
    drop(host);
    let mut fresh = library.host();
    let reopened = reopen(&mut fresh, saved.unwrap());
    rhythm_score(&reopened, false);
    for (rate, expected) in RATES.into_iter().zip(&reference) {
        assert_eq!(preview(&mut fresh, &reopened, rate, 2), *expected);
    }
}

#[test]
fn cdata_preserves_exact_unicode_and_has_no_rhythm_or_tempo_side_effect() {
    let mut host = Host::default();
    let original = protected_score(&mut host);
    let cdata = source(CDATA);
    let control = package(&replace(
        &cdata,
        &format!("<FreeText><![CDATA[{CDATA_TEXT}]]></FreeText>"),
        "",
    ));
    let grad = package(&replace(&cdata, CDATA_TEXT, "grad"));
    for (index, (name, data, text)) in [
        ("text-cdata-control.gp", control.as_slice(), None),
        ("text-cdata.gp", CDATA, Some(CDATA_TEXT)),
        ("text-grad.gp", grad.as_slice(), Some("grad")),
    ]
    .into_iter()
    .enumerate()
    {
        let (_, report, accepted) = accept(
            &mut host,
            &original,
            name,
            data,
            index as u32 + 1,
            text.is_some(),
        );
        assert_eq!(capability(&report, "gpBlankSuffix"), 0);
        assert!(
            diagnostics(&report)
                .iter()
                .any(|issue| issue["code"] == "gpBarLayout")
        );
        let page = &accepted["page"];
        grid(page, 1, 2);
        assert_eq!(
            text_owners(page),
            text.map(|value| (0, "1", value)).as_slice()
        );
        assert_eq!(stops(&cells(page, 0)[1]), [(2, 1, 60)]);
        for rate in RATES {
            let quarter = u64::from(rate / 2);
            assert_eq!(
                preview(&mut host, page, rate, 2),
                [(0, quarter, 64, 96), (quarter, 2 * quarter, 60, 96)]
            );
        }
    }
}

fn source(data: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    let mut xml = String::new();
    zip.by_name(SCORE)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml.lines().map(str::trim).collect()
}

fn package(xml: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [("VERSION", b"7.0".as_slice()), (SCORE, xml.as_bytes())] {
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

fn master_rule(base: u8, groups: &[u8]) -> String {
    let mut rule =
        format!(r#"<XProperties><XProperty id="1124139010"><Int>{base}</Int></XProperty>"#);
    for (index, group) in groups.iter().enumerate() {
        let id = 1124139264 + index;
        rule.push_str(&format!(
            r#"<XProperty id="{id}"><Int>{group}</Int></XProperty>"#
        ));
    }
    rule.push_str("</XProperties>");
    rule
}

fn complete_padded_score(xml: &str) -> String {
    let rule = master_rule(4, &[1, 1, 0, 0]);
    let last = format!("<Bars>3</Bars>{rule}</MasterBar>");
    let begin = xml.find(&last).unwrap();
    let end = begin + last.len();
    let first = xml[..begin].rfind("<MasterBar>").unwrap();
    let mut complete = xml.to_owned();
    complete.replace_range(first..end, "");
    replace(
        &complete,
        r#"<Bar id="3"><Clef>G2</Clef><Voices>-1 -1 -1 -1</Voices></Bar>"#,
        "",
    )
}

#[test]
fn padded_grouping_accepts_complete_bars_with_a_chord_and_ordinary_beat_layout() {
    let complete = complete_padded_score(&source(PADDED));
    let chord = replace(&complete, "<Notes>1</Notes>", "<Notes>0 1</Notes>");
    let layout = insert_beat(
        &chord,
        0,
        "<ConcertPitchStemOrientation>Upward</ConcertPitchStemOrientation>",
    );
    let mut host = Host::default();
    let original = protected_score(&mut host);
    let (_, report, accepted) = accept(
        &mut host,
        &original,
        "complete.gp",
        &package(&layout),
        1,
        false,
    );
    assert_eq!(capability(&report, "gpBlankSuffix"), 0);
    assert!(
        diagnostics(&report)
            .iter()
            .any(|issue| issue["code"] == "gpBarLayout")
    );
    let page = &accepted["page"];
    grid(page, 3, 2);
    for index in 0..3 {
        assert_eq!(cells(page, index).len(), 2);
        assert_eq!(stops(&cells(page, index)[0]), [(1, 0, 64)]);
        assert_eq!(stops(&cells(page, index)[1]), [(1, 0, 64), (2, 1, 60)]);
    }
    assert!(text_owners(page).is_empty());
}

#[test]
fn independently_supported_complete_layout_and_text_rules_cannot_be_combined() {
    let padded = complete_padded_score(&source(PADDED));
    let ordinary = padded.replace(&master_rule(4, &[1, 1, 0, 0]), &master_rule(4, &[1, 1]));
    let text = insert_beat(&ordinary, 0, LIGHTLY);
    let mixed = insert_beat(&padded, 0, LIGHTLY);
    let mut host = Host::default();
    let original = protected_score(&mut host);
    for (name, xml, generation, text) in [
        ("layout-only.gp", padded, 1, false),
        ("text-only.gp", text, 2, true),
    ] {
        let (_, _, accepted) = accept(&mut host, &original, name, &package(&xml), generation, text);
        grid(&accepted["page"], 3, 2);
        assert_eq!(
            text_owners(&accepted["page"]).len(),
            if text { 3 } else { 0 }
        );
    }
    blocked(
        &mut host,
        &original,
        "mixed.gp",
        &package(&mixed),
        3,
        Blocker::review_only("gpProfile", BAR_MARKINGS, None),
    );
}

#[test]
fn malformed_or_competing_padded_rules_keep_the_existing_document_and_review() {
    let padded = source(PADDED);
    let rule = master_rule(4, &[1, 1, 0, 0]);
    assert_eq!(padded.matches(&rule).count(), 4);
    let cases = [
        (
            "interior-zero.gp",
            padded.replace(&rule, &master_rule(4, &[1, 0, 1, 0])),
        ),
        (
            "all-zero.gp",
            padded.replace(&rule, &master_rule(4, &[0, 0, 0, 0])),
        ),
        (
            "base.gp",
            padded.replace(&rule, &master_rule(3, &[1, 1, 0, 0])),
        ),
        (
            "sum.gp",
            padded.replace(&rule, &master_rule(4, &[1, 2, 0, 0])),
        ),
        (
            "count.gp",
            padded.replace(
                &rule,
                &master_rule(4, &[1, 1].into_iter().chain([0; 31]).collect::<Vec<_>>()),
            ),
        ),
        ("group-gap.gp", padded.replace("1124139266", "1124139270")),
        ("id-alias.gp", padded.replace("1124139010", "01124139010")),
        (
            "group-alias.gp",
            padded.replace("<Int>0</Int>", "<Int>00</Int>"),
        ),
        (
            "wrong-value-type.gp",
            padded.replace("<Int>0</Int>", "<Float>0</Float>"),
        ),
        (
            "property-attribute.gp",
            padded.replace(r#"id="1124139266""#, r#"id="1124139266" extra="1""#),
        ),
        (
            "inherited.gp",
            replace(&padded, &format!("<Bars>1</Bars>{rule}"), "<Bars>1</Bars>"),
        ),
        (
            "changed.gp",
            padded.replacen(&rule, &master_rule(4, &[2, 0, 0]), 1),
        ),
        (
            "missing-blank-rule.gp",
            replace(&padded, &format!("<Bars>3</Bars>{rule}"), "<Bars>3</Bars>"),
        ),
        (
            "damaged-blank.gp",
            replace(
                &padded,
                "<Voices>-1 -1 -1 -1</Voices>",
                "<Voices>-1 -1 -1</Voices>",
            ),
        ),
        (
            "repeat.gp",
            replace(
                &padded,
                "<Bars>0</Bars>",
                r#"<Bars>0</Bars><Repeat start="true" end="true" count="2"/>"#,
            ),
        ),
        ("with-text.gp", insert_beat(&padded, 0, LIGHTLY)),
    ];
    let mut host = Host::default();
    let original = protected_score(&mut host);
    for (index, (name, xml)) in cases.into_iter().enumerate() {
        let expected = if name == "damaged-blank.gp" {
            Blocker::fatal(
                "gpVoice",
                "A GP staff bar has no first voice. Voice 1 needs explicit notes or rests.",
                Some([1, 1, 0, 4, 0]),
            )
        } else {
            Blocker::fatal("gpProfile", BAR_MARKINGS, None)
        };
        blocked(
            &mut host,
            &original,
            name,
            &package(&xml),
            index as u32 + 1,
            expected,
        );
    }
}

#[test]
fn malformed_hidden_and_unsupported_beat_text_keeps_the_existing_document_and_review() {
    let plain = source(PLAIN);
    let text = source(TEXT);
    let invalid_fields = [
        ("empty.gp", "<FreeText/>".into()),
        ("blank.gp", "<FreeText> </FreeText>".into()),
        (
            "leading.gp",
            format!("<FreeText> {PRIVATE_WORD}</FreeText>"),
        ),
        (
            "trailing.gp",
            format!("<FreeText>{PRIVATE_WORD} </FreeText>"),
        ),
        (
            "line-control.gp",
            format!("<FreeText><![CDATA[{PRIVATE_WORD}\u{2028}here]]></FreeText>"),
        ),
        (
            "direction-control.gp",
            format!("<FreeText><![CDATA[{PRIVATE_WORD}\u{2066}here]]></FreeText>"),
        ),
        (
            "ascii-control.gp",
            format!("<FreeText>{PRIVATE_WORD}\there</FreeText>"),
        ),
        (
            "overlong.gp",
            format!(
                "<FreeText><![CDATA[{PRIVATE_WORD}{}]]></FreeText>",
                "é".repeat(33 - PRIVATE_WORD.len())
            ),
        ),
        (
            "angle-bracket.gp",
            format!("<FreeText><![CDATA[{PRIVATE_WORD}<here>]]></FreeText>"),
        ),
        (
            "attribute.gp",
            format!(r#"<FreeText mode="1">{PRIVATE_WORD}</FreeText>"#),
        ),
        (
            "nested.gp",
            format!("<FreeText><Span>{PRIVATE_WORD}</Span></FreeText>"),
        ),
        (
            "mixed-cdata.gp",
            format!("<FreeText>{PRIVATE_WORD}<![CDATA[here]]></FreeText>"),
        ),
        (
            "double-cdata.gp",
            format!("<FreeText><![CDATA[{PRIVATE_WORD}]]><![CDATA[here]]></FreeText>"),
        ),
        (
            "comment.gp",
            format!("<FreeText>{PRIVATE_WORD}<!-- gap -->here</FreeText>"),
        ),
        (
            "entity.gp",
            format!("<FreeText>{PRIVATE_WORD} &amp; here</FreeText>"),
        ),
        (
            "duplicate.gp",
            format!("{LIGHTLY}<FreeText>{PRIVATE_WORD}</FreeText>"),
        ),
        (
            "prefix.gp",
            format!(r#"<p:FreeText xmlns:p="urn:fixture">{PRIVATE_WORD}</p:FreeText>"#),
        ),
        (
            "namespace.gp",
            format!(r#"<FreeText xmlns="urn:fixture">{PRIVATE_WORD}</FreeText>"#),
        ),
        (
            "wrapped.gp",
            format!("<Marker><FreeText>{PRIVATE_WORD}</FreeText></Marker>"),
        ),
    ];

    let mut host = Host::default();
    let original = protected_score(&mut host);
    let mut generation = 1;
    for (name, field) in invalid_fields {
        let xml = replace(&text, LIGHTLY, &field);
        let expected = if name == "namespace.gp" {
            Blocker::fatal(
                "unsupportedXmlNamespace",
                "The GPIF payload must use unqualified element names without a default namespace.",
                None,
            )
        } else {
            BEAT_FIELDS
        };
        blocked(
            &mut host,
            &original,
            name,
            &package(&xml),
            generation,
            expected,
        );
        generation += 1;
    }

    let hidden_text = format!("<FreeText>{PRIVATE_WORD}</FreeText>");
    let gp8 = replace(
        &text,
        "<GPVersion>7.2</GPVersion>",
        "<GPVersion>8.1.4</GPVersion>",
    );
    let pick = r#"<Property name="PickStroke"><Direction>Up</Direction></Property>"#;
    let palm = r#"<Property name="PalmMuted"><Enable/></Property>"#;
    let cases = [
        ("marked-chord.gp", insert_beat(&plain, 2, &hidden_text)),
        ("marked-rest.gp", insert_beat(&plain, 3, &hidden_text)),
        (
            "orphan.gp",
            replace(
                &plain,
                "</Beat></Beats><Notes>",
                &format!(
                    r#"</Beat><Beat id="4"><Rhythm ref="0"/><Notes>0</Notes><Dynamic>F</Dynamic>{hidden_text}</Beat></Beats><Notes>"#
                ),
            ),
        ),
        (
            "root-text.gp",
            replace(
                &plain,
                "</GPVersion>",
                &format!("</GPVersion>{hidden_text}"),
            ),
        ),
        (
            "note-text.gp",
            replace(
                &plain,
                r#"<Note id="0">"#,
                &format!(r#"<Note id="0">{hidden_text}"#),
            ),
        ),
        (
            "header-text.gp",
            replace(
                &plain,
                "</GPVersion>",
                &format!("</GPVersion><GPRevision>{hidden_text}</GPRevision>"),
            ),
        ),
        (
            "pick-stroke.gp",
            replace(
                &text,
                r#"<Property name="PrimaryPickupTone">"#,
                &format!(r#"{pick}<Property name="PrimaryPickupTone">"#),
            ),
        ),
        (
            "palm-mute.gp",
            replace(
                &text,
                r#"<Property name="String"><String>5"#,
                &format!(r#"{palm}<Property name="String"><String>5"#),
            ),
        ),
        (
            "dynamic.gp",
            replace(
                &text,
                "<Notes>1</Notes><Dynamic>F</Dynamic>",
                "<Notes>1</Notes><Dynamic>P</Dynamic>",
            ),
        ),
        (
            "out-of-range.gp",
            replace(
                &text,
                r#"<String>5</String></Property><Property name="Fret"><Fret>0"#,
                r#"<String>5</String></Property><Property name="Fret"><Fret>25"#,
            ),
        ),
        (
            "minor.gp",
            replace(&text, "<Mode>Major</Mode>", "<Mode>Minor</Mode>"),
        ),
        (
            "no-version.gp",
            replace(&text, "<GPVersion>7.2</GPVersion>", ""),
        ),
        ("gp8.gp", gp8),
    ];
    for (name, xml) in cases {
        let expected = match name {
            "orphan.gp" => Blocker::review_only(
                "gpProfile",
                "The GPIF contains unreferenced score definitions outside the projected score.",
                None,
            ),
            "root-text.gp" => Blocker::review_only(
                "gpProfile",
                "The GPIF contains score metadata, presentation or assets outside the editable profile.",
                None,
            ),
            "note-text.gp" => Blocker::review_only(
                "gpProfile",
                "GP note markings or techniques outside pitches and positions are excluded.",
                OPENING_BAR,
            ),
            "header-text.gp" => Blocker::review_only(
                "gpBeatTextDeclaration",
                "A GP beat text declaration is malformed, misplaced or has no written occurrence.",
                None,
            ),
            "pick-stroke.gp" => PICK_FIELDS,
            "out-of-range.gp" => Blocker::fatal(
                "gpFingeringConflict",
                "An encoded GP pitch or position disagrees with the source fingering.",
                FIRST_ATTACK,
            ),
            "minor.gp" => Blocker::review_only(
                "keyMode",
                "The key signature is preserved. Its mode 'minor' is not stored separately.",
                Some([1, 0, 0, 1, 0]),
            ),
            _ => BEAT_FIELDS,
        };
        let report = blocked(
            &mut host,
            &original,
            name,
            &package(&xml),
            generation,
            expected,
        );
        if let Some((code, element)) = match name {
            "palm-mute.gp" => Some(("gpPalmMute", 1)),
            "dynamic.gp" => Some(("gpDynamic", 2)),
            _ => None,
        } {
            assert!(
                diagnostics(&report).iter().any(|issue| {
                    issue["code"] == code
                        && issue["location"]
                            == json!({"part":1,"staff":1,"voice":1,"measure":1,"element":element})
                }),
                "{name}: {report}"
            );
        }
        generation += 1;
    }
    let legacy = include_str!("../../../../tests/fixtures/import/legacy/open-e.gpif");
    let legacy_archive = |xml: &str| {
        gp6_containers::compressed(
            &gp6_containers::filesystem(&[("score.gpif", xml.as_bytes())]),
            &[],
        )
    };
    let (token, known_open) = review(
        &mut host,
        &original,
        "legacy-plain.gpx",
        &legacy_archive(legacy),
        generation,
    );
    assert_eq!(known_open["editable"], true, "{known_open}");
    call(&mut host, json!({"call":"importCancel","token":token}));
    let legacy_text = insert_beat(legacy, 0, &hidden_text);
    let gpx = legacy_archive(&legacy_text);
    blocked(
        &mut host,
        &original,
        "legacy.gpx",
        &gpx,
        generation + 1,
        BEAT_FIELDS,
    );
}

#[test]
fn malformed_metadata_text_cannot_disappear_inside_pick_stroke_qualification() {
    let mut host = Host::default();
    let original = protected_score(&mut host);
    let (_, report, accepted) = accept(
        &mut host,
        &original,
        "pick-strokes.gp",
        PICK_STROKES,
        1,
        false,
    );
    assert_eq!(capability(&report, "gpPickStroke"), 1);
    assert_eq!(cells(&accepted["page"], 0)[0]["pickStroke"], "up");

    let hidden = replace(
        &source(PICK_STROKES),
        "</GPVersion>",
        &format!(
            "</GPVersion><GPRevision><Ignored><FreeText>{PRIVATE_WORD}</FreeText></Ignored></GPRevision>"
        ),
    );
    blocked(
        &mut host,
        &original,
        "pick-strokes-hidden-text.gp",
        &package(&hidden),
        2,
        PICK_FIELDS,
    );
}

fn repeated_cdata_score(root: &str, count: usize) -> String {
    let rule = master_rule(4, &[1, 1]);
    let first = format!("<Bars>0</Bars>{rule}</MasterBar>");
    let begin = root.find("<MasterBar>").unwrap();
    let end = root.find(&first).unwrap() + first.len();
    let master = &root[begin..end];
    let masters: String = (0..count)
        .map(|index| replace(master, "<Bars>0</Bars>", &format!("<Bars>{index}</Bars>")))
        .collect();
    let bars: String = (0..count)
        .map(|index| {
            format!(r#"<Bar id="{index}"><Clef>G2</Clef><Voices>{index} -1 -1 -1</Voices></Bar>"#)
        })
        .collect();
    let voices: String = (0..count)
        .map(|index| format!(r#"<Voice id="{index}"><Beats>0 1</Beats></Voice>"#))
        .collect();
    let xml = replace(root, master, &masters);
    let xml = replace(
        &xml,
        r#"<Bar id="0"><Clef>G2</Clef><Voices>0 -1 -1 -1</Voices></Bar>"#,
        &bars,
    );
    replace(&xml, r#"<Voice id="0"><Beats>0 1</Beats></Voice>"#, &voices)
}

#[test]
fn beat_text_limit_counts_written_occurrences_instead_of_definitions() {
    let mut host = Host::default();
    let original = protected_score(&mut host);
    let xml = source(CDATA);
    let within = package(&repeated_cdata_score(&xml, 128));
    let (_, _, accepted) = accept(&mut host, &original, "at-limit.gp", &within, 1, true);
    let page = &accepted["page"];
    assert_eq!(page["score"]["measureCount"], 128);
    let owners = text_owners(page);
    assert!(!owners.is_empty());
    assert_eq!(owners.len(), bars(page).len());
    assert!(
        owners
            .iter()
            .enumerate()
            .all(|(index, owner)| *owner == (index, "1", CDATA_TEXT))
    );
    let beyond = package(&repeated_cdata_score(&xml, 129));
    blocked(
        &mut host,
        &original,
        "over-limit.gp",
        &beyond,
        2,
        BEAT_FIELDS,
    );
}
