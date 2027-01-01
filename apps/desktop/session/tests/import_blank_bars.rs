#![cfg(target_os = "linux")]

use std::fmt::Write as _;
use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::{
    Host,
    import::{CANDIDATE_LIMIT, Candidate, Prepared, SourceFormat},
};
use serde_json::{Value as Json, json};
use zip::write::SimpleFileOptions;

// An original two-beat phrase, with a second sounding part when requested.
// The first two master bars each take four quarters. The final two have no voices.
fn source(version: &str, parts: usize, marked: bool) -> String {
    let tracks = (0..parts)
        .map(|part| {
            format!(
                r#"<Track id="{part}">
          <Transpose><Chromatic>0</Chromatic><Octave>-1</Octave></Transpose>
          <GeneralMidi><Program>24</Program></GeneralMidi>
          <Staves><Staff><Properties>
            <Property name="Tuning"><Pitches>40 45 50 55 59 64</Pitches></Property>
            <Property name="CapoFret"><Fret>0</Fret></Property>
          </Properties></Staff></Staves></Track>"#
            )
        })
        .collect::<String>();
    let ids = (0..parts)
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let mut masters = String::new();
    let mut bars = String::new();
    let mut voices = String::new();
    for measure in 0..4 {
        let bar_ids = (measure * parts..(measure + 1) * parts)
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        write!(masters, "<MasterBar><Key><AccidentalCount>0</AccidentalCount><Mode>Major</Mode></Key><Time>4/4</Time><Bars>{bar_ids}</Bars></MasterBar>").unwrap();
        for part in 0..parts {
            let id = measure * parts + part;
            let first_voice = if measure < 2 {
                id.to_string()
            } else {
                "-1".into()
            };
            write!(
                bars,
                r#"<Bar id="{id}"><Clef>G2</Clef><Voices>{first_voice} -1 -1 -1</Voices></Bar>"#
            )
            .unwrap();
            if measure < 2 {
                let beats = match (measure, part) {
                    (0, 0) => "0 1",
                    (0, _) => "1 0",
                    _ => "0 0",
                };
                write!(voices, r#"<Voice id="{id}"><Beats>{beats}</Beats></Voice>"#).unwrap();
            }
        }
    }
    let ring = if marked { "<LetRing/>" } else { "" };
    let palm = if marked {
        r#"<Property name="PalmMuted"><Enable/></Property>"#
    } else {
        ""
    };
    format!(
        r#"<GPIF><GPVersion>{version}</GPVersion><MasterTrack><Tracks>{ids}</Tracks></MasterTrack>
      <Tracks>{tracks}</Tracks><MasterBars>{masters}</MasterBars><Bars>{bars}</Bars><Voices>{voices}</Voices>
      <Beats><Beat id="0"><Rhythm ref="0"/><Notes>0 1</Notes></Beat><Beat id="1"><Rhythm ref="0"/></Beat></Beats>
      <Notes>
        <Note id="0"><Properties>
          <Property name="String"><String>5</String></Property>
          <Property name="Fret"><Fret>3</Fret></Property>
          <Property name="Midi"><Number>67</Number></Property>
          <Property name="ConcertPitch"><Pitch><Step>G</Step><Accidental/><Octave>5</Octave></Pitch></Property>
          <Property name="TransposedPitch"><Pitch><Step>G</Step><Accidental/><Octave>6</Octave></Pitch></Property>
        </Properties>{ring}</Note>
        <Note id="1"><Properties>
          <Property name="String"><String>1</String></Property>
          <Property name="Fret"><Fret>3</Fret></Property>
          <Property name="Midi"><Number>48</Number></Property>
          <Property name="ConcertPitch"><Pitch><Step>C</Step><Accidental/><Octave>4</Octave></Pitch></Property>
          <Property name="TransposedPitch"><Pitch><Step>C</Step><Accidental/><Octave>5</Octave></Pitch></Property>
          {palm}
        </Properties></Note>
      </Notes><Rhythms><Rhythm id="0"><NoteValue>Half</NoteValue></Rhythm></Rhythms>
    </GPIF>"#
    )
}

fn package(xml: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [
        ("VERSION", b"7.0".as_slice()),
        ("Content/score.gpif", xml.as_bytes()),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn worker(input: &[u8]) -> Json {
    let mut child = Command::new("/usr/bin/prlimit")
        .args(["--as=1073741824", "--cpu=8", "--"])
        .arg(env!("CARGO_BIN_EXE_import-worker"))
        .arg("blank-bars.gp")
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

fn prepare(wire: Json) -> Prepared {
    serde_json::from_value::<Candidate>(wire).unwrap().prepare()
}

#[test]
fn explicit_gp7_and_gp8_keep_blank_bars_distinct_from_written_rests() {
    for (version, format) in [("7.2", SourceFormat::Gp7), ("8.1.4", SourceFormat::Gp8)] {
        for parts in [1, 2] {
            for marked in [false, true] {
                let result = prepare(worker(&package(&source(version, parts, marked))));
                assert!(result.report.editable, "{:?}", result.report);
                assert_eq!(result.report.source.format, format);
                assert_eq!(result.report.source.version.as_deref(), Some(version));
                let warning = result
                    .report
                    .diagnostics
                    .iter()
                    .find(|item| item.code == "gpBlankSuffix")
                    .unwrap();
                assert_eq!(warning.location.unwrap().measure, 3);
                assert!(warning.message.contains("2 blank measures"));
                assert!(!warning.review_only_cause);
                let project = result.project.unwrap();
                assert_eq!(project.timeline().measures().len(), 4);
                assert_eq!(project.score().unwrap().parts().len(), parts);
                assert_eq!(project.playback_entries(), Some(parts as u64 * 6));
                for part in project.score().unwrap().parts() {
                    let events = part.staves()[0].voices()[0].events();
                    assert_eq!(events.len(), 4);
                    assert_eq!(events.iter().filter(|event| event.is_rest()).count(), 1);
                    assert!(events.iter().all(|event| {
                        project.timeline().measures()[..2]
                            .iter()
                            .any(|measure| measure.id() == event.position().measure())
                    }));
                }
                let notes: Vec<_> = project.describe_notes().collect();
                assert_eq!(
                    notes.iter().filter(|note| note.let_ring()).count(),
                    if marked { parts * 3 } else { 0 }
                );
                assert_eq!(
                    notes.iter().filter(|note| note.palm_mute()).count(),
                    if marked { parts * 3 } else { 0 }
                );
            }
        }
    }
}

fn refused(result: Prepared, code: &str) {
    assert!(!result.report.editable, "{:?}", result.report);
    assert!(result.project.is_none(), "{:?}", result.report);
    assert!(result.associations.is_empty());
    assert_eq!(
        result.report.diagnostics[0].code, code,
        "{:?}",
        result.report
    );
}

#[test]
fn rejects_partial_interior_or_decorated_blanks_and_damaged_sources() {
    let single = source("7.2", 1, false);
    let duo = source("8.1.4", 2, false);
    let slots = "<Voices>-1 -1 -1 -1</Voices>";
    for (xml, issue) in [
        (
            single.replace(slots, "<Voices>-1 -1 -1</Voices>"),
            "gpVoice",
        ),
        (
            single.replace(slots, "<Voices>-1 -1 -1 -1 -1</Voices>"),
            "gpVoice",
        ),
        (
            single.replacen(slots, r#"<Voices decorated="1">-1 -1 -1 -1</Voices>"#, 1),
            "gpReference",
        ),
        (
            single.replacen(slots, &format!("<SimileMark>Simple</SimileMark>{slots}"), 1),
            "gpVoice",
        ),
        (single.replace("<GPVersion>7.2</GPVersion>", ""), "gpVoice"),
        (
            single.replace(
                "<GPVersion>7.2</GPVersion>",
                "<Encoding><EncodingDescription>GP7</EncodingDescription></Encoding>",
            ),
            "gpVoice",
        ),
        (
            single.replace(
                "</Voice></Voices>",
                r#"</Voice><Voice id="90"><Beats>456</Beats></Voice></Voices>"#,
            ),
            "gpReference",
        ),
        (
            single.replace("<Bars>3</Bars>", "<Bars>2</Bars>"),
            "gpBarReuse",
        ),
        (
            single.replace("<Bars>2</Bars>", "<Bars>4</Bars>"),
            "gpReference",
        ),
        (
            single
                .replace("<Bars>1</Bars>", "<Bars>temporary</Bars>")
                .replace("<Bars>2</Bars>", "<Bars>1</Bars>")
                .replace("<Bars>temporary</Bars>", "<Bars>2</Bars>"),
            "gpVoice",
        ),
        (
            single
                .replace(
                    r#"<Beat id="1"><Rhythm ref="0"/>"#,
                    r#"<Beat id="1"><Rhythm ref="1"/>"#,
                )
                .replace(
                    "</Rhythms>",
                    r#"<Rhythm id="1"><NoteValue>Quarter</NoteValue></Rhythm></Rhythms>"#,
                ),
            "gpEmptyBeat",
        ),
        (
            single.replace("<Bars>2</Bars>", "<Bars>2</Bars><Fermatas/>"),
            "gpProfile",
        ),
        (
            single.replace(
                "<Bars>2</Bars>",
                r#"<Bars>2</Bars><Repeat start="true" end="true" count="2"/>"#,
            ),
            "gpVoice",
        ),
        (
            single.replace("</MasterTrack>", "<Anacrusis/></MasterTrack>"),
            "gpVoice",
        ),
        (
            single.replace(
                "</Properties></Note>",
                "</Properties><Vibrato>Slight</Vibrato></Note>",
            ),
            "gpVibrato",
        ),
        (
            duo.replace("<Bars>4 5</Bars>", "<Bars>4</Bars>"),
            "gpStructure",
        ),
        (
            duo.replacen(slots, "<Voices>8 -1 -1 -1</Voices>", 1)
                .replace(
                    "</Voice></Voices>",
                    r#"</Voice><Voice id="8"><Beats>0 0</Beats></Voice></Voices>"#,
                ),
            "gpVoice",
        ),
        (
            duo.replace(
                r#"<Voice id="1"><Beats>1 0</Beats>"#,
                r#"<Voice id="1"><Beats>1 1</Beats>"#,
            )
            .replace(
                r#"<Voice id="3"><Beats>0 0</Beats>"#,
                r#"<Voice id="3"><Beats>1 1</Beats>"#,
            ),
            "gpVoice",
        ),
        (
            single.replace("<Voices>0 -1 -1 -1</Voices>", slots),
            "gpVoice",
        ),
    ] {
        refused(prepare(worker(&package(&xml))), issue);
    }
}

#[test]
fn host_requires_the_source_bound_proof_and_exact_event_correspondence() {
    let wire = worker(&package(&source("8.1.4", 2, false)));
    const PROOF: &str = "/gp_qualification/blank_suffix";
    const FIRST: &str = "/score/parts/0/staves/0/voices/1";
    const SECOND: &str = "/score/parts/1/staves/0/voices/1";
    assert!(prepare(wire.clone()).report.editable);
    let proof = wire.pointer(PROOF).unwrap();
    assert_eq!(proof["first_measure"], 3);
    assert_eq!(proof["measure_count"], 2);
    assert_eq!(proof["meters"], json!([[4, 4], [4, 4], [4, 4], [4, 4]]));
    assert_eq!(proof["written_parts"][0][0][1]["tones"], 0);
    assert_eq!(proof["written_parts"][1][0][0]["tones"], 0);

    for (field, value) in [
        ("version", json!("8.1")),
        ("content_id", json!("sha256:replaced")),
        ("first_measure", json!(2)),
        ("measure_count", json!(1)),
        ("meters", json!([[4, 4], [4, 4], [4, 8], [4, 4]])),
        ("written_parts", json!([])),
    ] {
        let mut changed = wire.clone();
        changed.pointer_mut(PROOF).unwrap()[field] = value;
        refused(prepare(changed), "gpBlankProof");
    }

    let mut missing = wire.clone();
    missing["gp_qualification"]
        .as_object_mut()
        .unwrap()
        .remove("blank_suffix");
    refused(prepare(missing), "gpBlankProof");
    let mut absent = wire.clone();
    absent.as_object_mut().unwrap().remove("gp_qualification");
    refused(prepare(absent), "gpBlankProof");
    let mut old_schema = wire.clone();
    old_schema["schema"] = json!(3);
    refused(prepare(old_schema), "invalidCandidate");

    for index in [0, 1] {
        let mut inserted = wire.clone();
        let events = inserted.pointer_mut(FIRST).unwrap().as_array_mut().unwrap();
        let mut extra = events[index].clone();
        extra["bar"] = json!(2);
        extra["onset"] = json!([0, 1]);
        events.push(extra);
        refused(prepare(inserted), "gpBlankProof");

        let mut omitted = wire.clone();
        omitted
            .pointer_mut(FIRST)
            .unwrap()
            .as_array_mut()
            .unwrap()
            .remove(index);
        refused(prepare(omitted), "gpBlankProof");
    }

    let mut missing_tone = wire.clone();
    missing_tone.pointer_mut(FIRST).unwrap()[0]["notes"]
        .as_array_mut()
        .unwrap()
        .pop();
    refused(prepare(missing_tone), "gpBlankProof");
    let mut wrong_scope = wire.clone();
    *wrong_scope.pointer_mut(FIRST).unwrap() = wire.pointer(SECOND).unwrap().clone();
    refused(prepare(wrong_scope), "gpBlankProof");
    let mut wrong_timing = wire.clone();
    wrong_timing.pointer_mut(FIRST).unwrap()[1]["onset"] = json!([3, 1]);
    refused(prepare(wrong_timing), "gpBlankProof");

    let single = source("8.1.4", 1, false)
        .replace("<MasterBar><Key><AccidentalCount>0</AccidentalCount><Mode>Major</Mode></Key><Time>4/4</Time><Bars>2</Bars></MasterBar>", "")
        .replace("<MasterBar><Key><AccidentalCount>0</AccidentalCount><Mode>Major</Mode></Key><Time>4/4</Time><Bars>3</Bars></MasterBar>", "")
        .replace(r#"<Bar id="2"><Clef>G2</Clef><Voices>-1 -1 -1 -1</Voices></Bar>"#, "")
        .replace(r#"<Bar id="3"><Clef>G2</Clef><Voices>-1 -1 -1 -1</Voices></Bar>"#, "");
    let mut extra_proof = worker(&package(&single));
    assert!(prepare(extra_proof.clone()).report.editable);
    extra_proof["gp_qualification"]["blank_suffix"] = proof.clone();
    refused(prepare(extra_proof), "gpBlankProof");
}

fn call(host: &mut Host, request: Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn ok(host: &mut Host, request: Json) -> Json {
    let answer = call(host, request);
    answer
        .get("ok")
        .unwrap_or_else(|| panic!("{answer}"))
        .clone()
}

fn page_request() -> Json {
    json!({"first":1,"count":4,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn review(host: &mut Host, page: &Json, input: &[u8], generation: &str) -> (Json, Json) {
    let token = ok(host, json!({
        "call":"importStart","session":page["score"]["session"],"revision":page["score"]["revision"],
        "name":"blank-bars.gp","size":input.len(),"generation":generation
    }))["token"].clone();
    ok(
        host,
        json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(input)}),
    );
    ok(host, json!({"call":"importFinish","token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let status = ok(host, json!({"call":"importStatus","token":token}));
        if status["state"] == "review" {
            return (token, status["report"].clone());
        }
        assert_eq!(status["state"], "parsing", "{status}");
        assert!(Instant::now() < deadline, "import review timed out");
        thread::sleep(Duration::from_millis(10));
    }
}

fn bar_cells(page: &Json, index: usize) -> &Vec<Json> {
    page["score"]["parts"][0]["staves"][0]["bars"][index]["voices"][0]["cells"]
        .as_array()
        .unwrap()
}

fn submit(host: &mut Host, page: &Json, operation: u128, action: Json) -> Json {
    let outcome = ok(
        host,
        json!({
            "call":"submit","page":page_request(),"intent":{
                "session":page["score"]["session"],"expected":page["score"]["revision"],
                "operation":format!("{operation:032x}"),"action":action
            }
        }),
    );
    assert_eq!(outcome["reply"]["result"], "done", "{outcome}");
    outcome["page"].clone()
}

#[test]
fn review_then_enter_a_fret_and_restore_the_zero_event_tail_through_history() {
    let mut host = Host::default();
    let scratch = ok(
        &mut host,
        json!({"call":"open","score":"guitar","page":page_request()}),
    );
    let read = json!({"call":"read","session":scratch["score"]["session"],"page":page_request()});
    let source = source("8.1.4", 1, true);
    let refused = source.replacen(
        "<Voices>-1 -1 -1 -1</Voices>",
        "<Voices>-1 -1 -1</Voices>",
        1,
    );
    let (token, report) = review(&mut host, &scratch, &package(&refused), "1");
    assert_eq!(report["editable"], false);
    let rejection = call(
        &mut host,
        json!({"call":"importAccept","token":token,"operation":format!("{:032x}",1)}),
    );
    assert_eq!(
        rejection["error"]["reason"], "importNotEditable",
        "{rejection}"
    );
    assert_eq!(ok(&mut host, read.clone()), scratch);
    let (token, report) = review(&mut host, &scratch, &package(&source), "2");
    assert_eq!(report["editable"], true, "{report}");
    assert_eq!(ok(&mut host, read), scratch);
    let imported = ok(
        &mut host,
        json!({"call":"importAccept","token":token,"operation":format!("{:032x}",2)}),
    )["page"]
        .clone();
    let preview = ok(
        &mut host,
        json!({
            "call":"preview","session":imported["score"]["session"],
            "revision":imported["score"]["revision"],"rate":48000
        }),
    );
    assert_eq!(preview["endFrame"], 384_000);
    assert_eq!(
        preview["bars"][2],
        json!({"number":3,"start":192_000,"end":288_000})
    );
    assert_eq!(
        preview["bars"][3],
        json!({"number":4,"start":288_000,"end":384_000})
    );
    let holds = preview["holds"].as_array().unwrap();
    assert_eq!(holds.len(), 6);
    assert!(
        holds
            .iter()
            .all(|hold| hold["end"].as_u64().unwrap() <= 192_000)
    );
    let ringing: Vec<_> = holds
        .iter()
        .filter(|hold| hold["key"] == 67)
        .map(|hold| {
            (
                hold["start"].as_u64().unwrap(),
                hold["end"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        ringing,
        [(0, 48_000), (96_000, 144_000), (144_000, 192_000)]
    );

    let assert_tail = |page: &Json, entered: bool| {
        for index in [2, 3] {
            let occupied: Vec<_> = bar_cells(page, index)
                .iter()
                .filter(|cell| cell["kind"] != "space")
                .collect();
            if entered && index == 2 {
                assert_eq!(occupied.len(), 1);
                let note = &occupied[0]["notes"][0];
                assert_eq!(note["stop"], json!({"string":1,"fret":5}));
                assert_eq!(note["midi"], 69);
                assert_eq!(
                    note["written"],
                    json!({"step":"A","alteration":0,"octave":5})
                );
            } else {
                assert!(occupied.is_empty(), "{occupied:?}");
            }
        }
        for index in [0, 1] {
            // Full prefix projection equality checks tone/event IDs and retained marks.
            assert_eq!(bar_cells(page, index), bar_cells(&imported, index));
        }
    };
    assert_tail(&imported, false);
    let entered = submit(
        &mut host,
        &imported,
        3,
        json!({"do":"edit","edits":[{
            "do":"insertFret","at":{"staff":imported["staff"],"voice":1,
                "measure":imported["score"]["measures"][2]["measure"],"onset":"0"},
            "value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":5}
        }]}),
    );
    assert_tail(&entered, true);
    let undone = submit(&mut host, &entered, 4, json!({"do":"undo"}));
    assert_tail(&undone, false);
    let redone = submit(&mut host, &undone, 5, json!({"do":"redo"}));
    assert_tail(&redone, true);
    assert_eq!(bar_cells(&entered, 2), bar_cells(&redone, 2));
}

#[test]
fn an_all_blank_template_is_outside_the_qualified_profile() {
    let source = source("8.1.4", 2, false);
    let mut template = source;
    for id in 0..4 {
        template = template.replace(
            &format!("<Voices>{id} -1 -1 -1</Voices>"),
            "<Voices>-1 -1 -1 -1</Voices>",
        );
    }
    let after_staff_bars = template.find("</Bars><Voices>").unwrap() + "</Bars>".len();
    template.truncate(after_staff_bars);
    template.push_str("<Voices/><Beats/><Notes/><Rhythms/></GPIF>");
    refused(prepare(worker(&package(&template))), "gpVoice");
}
