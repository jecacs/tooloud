#![cfg(target_os = "linux")]

use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use librecompose_desktop_session::Host;
use librecompose_desktop_session::import::{Candidate, Location, Prepared, SourceFormat};
use librecompose_project_core::{Dynamic, FrettedArticulation, Rational};
use librecompose_project_io::Writer;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const SCORE: &[u8] = include_bytes!("../../../../tests/fixtures/import/legacy/open-e.gpif");
const SECTOR: usize = 4096;

fn parse(name: &str, bytes: &[u8]) -> Prepared {
    prepare(worker(name, bytes))
}

fn prepare(wire: Value) -> Prepared {
    serde_json::from_value::<Candidate>(wire).unwrap().prepare()
}

fn worker(name: &str, bytes: &[u8]) -> Value {
    let mut child = Command::new("/usr/bin/prlimit")
        .args(["--as=1073741824", "--cpu=8", "--"])
        .arg(env!("CARGO_BIN_EXE_import-worker"))
        .arg(name)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    serde_json::from_slice(&result.stdout).unwrap()
}

fn word(bytes: &mut [u8], offset: usize, n: usize) {
    bytes[offset..offset + 4].copy_from_slice(&(n as u32).to_le_bytes());
}

fn blocks(sector: &mut [u8], kind: usize, name: &str, size: usize, blocks: &[usize]) {
    word(sector, 0, kind);
    sector[4..4 + name.len()].copy_from_slice(name.as_bytes());
    word(sector, 0x88, 1);
    word(sector, 0x8c, size);
    for (index, &block) in blocks.iter().enumerate() {
        word(sector, 0x94 + 4 * index, block);
    }
}

fn filesystem(files: &[(&str, &[u8])]) -> Vec<u8> {
    let directory = 2 + files.len();
    let mut next = directory + 1;
    let count = next
        + files
            .iter()
            .map(|(_, data)| data.len().div_ceil(SECTOR))
            .sum::<usize>();
    let mut output = vec![0; 4 + count * SECTOR];
    output[..4].copy_from_slice(b"BCFS");
    output[4..4 + SECTOR].fill(0xff);
    for bit in 0..count - 1 {
        output[4 + bit / 8] &= !(1 << (bit % 8));
    }
    let sectors = &mut output[4..];
    blocks(
        &mut sectors[SECTOR..2 * SECTOR],
        1,
        "/",
        files.len() * 4,
        &[directory],
    );
    for (ordinal, (name, data)) in files.iter().enumerate() {
        let entry = ordinal + 2;
        let payload = next;
        next += data.len().div_ceil(SECTOR);
        let pointers: Vec<_> = (payload..next).collect();
        word(sectors, directory * SECTOR + ordinal * 4, entry);
        blocks(
            &mut sectors[entry * SECTOR..(entry + 1) * SECTOR],
            2,
            name,
            data.len(),
            &pointers,
        );
        sectors[payload * SECTOR..][..data.len()].copy_from_slice(data);
    }
    output
}

fn compressed(bytes: &[u8], terminal_padding: &[u8]) -> Vec<u8> {
    struct LiteralBits {
        bytes: Vec<u8>,
        bits: u8,
    }
    impl LiteralBits {
        fn bit(&mut self, bit: u8) {
            if self.bits == 0 {
                self.bytes.push(0);
            }
            *self.bytes.last_mut().unwrap() |= bit << (7 - self.bits);
            self.bits = (self.bits + 1) % 8;
        }

        fn literal(&mut self, bytes: &[u8]) {
            self.bit(0);
            self.bit(bytes.len() as u8 & 1);
            self.bit(bytes.len() as u8 >> 1);
            for &byte in bytes {
                for shift in (0..8).rev() {
                    self.bit((byte >> shift) & 1);
                }
            }
        }
    }

    let mut bits = LiteralBits {
        bytes: b"BCFZ".to_vec(),
        bits: 0,
    };
    bits.bytes
        .extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    for bytes in bytes[..bytes.len() - 1].chunks(3) {
        bits.literal(bytes);
    }
    let tail = [&bytes[bytes.len() - 1..], terminal_padding].concat();
    bits.literal(&tail);
    bits.bytes
}

fn source_id(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn diagnostic(parsed: &Prepared, code: &str) {
    assert!(
        parsed
            .report
            .diagnostics
            .iter()
            .any(|issue| issue.code == code),
        "{:?}",
        parsed.report.diagnostics
    );
}

#[test]
fn gp6_files_keep_original_source_identity_and_written_notes_rests_and_dynamics() {
    let fs = filesystem(&[("score.gpif", SCORE)]);
    for input in [&fs, &compressed(&fs, &[]), &compressed(&fs, &[0])] {
        let parsed = parse("original.GPX", input);
        assert_eq!(parsed.report.source.format, SourceFormat::Gp6);
        assert_eq!(parsed.report.source.version, None);
        assert_eq!(parsed.report.source.content_id, source_id(input));
        assert!(parsed.report.editable, "{:?}", parsed.report.diagnostics);
        assert_eq!(parsed.report.fatal, 0);
        assert!(
            parsed
                .report
                .diagnostics
                .iter()
                .all(|issue| !issue.review_only_cause)
        );
        diagnostic(&parsed, "gpTempoAppearance");
        diagnostic(&parsed, "gpDynamicsAppearance");
        assert_eq!(parsed.associations.len(), 2);
        assert!(parsed.associations.iter().all(|note| note.location
            == Location {
                part: 1,
                staff: 1,
                voice: 1,
                measure: 1,
                element: 1,
            }));
        let project = parsed.project.unwrap();
        let notes: Vec<_> = project
            .describe_notes()
            .map(|note| note.midi().unwrap())
            .collect();
        assert_eq!(notes, [64, 40]);
        let staff = &project.score().unwrap().parts()[0].staves()[0];
        let dynamics = staff.dynamics();
        assert_eq!(dynamics.len(), 2);
        assert!(dynamics.iter().all(|mark| mark.dynamic() == Dynamic::F));
        let events = staff.voices()[0].events();
        assert_eq!(events.len(), 2);
        assert!(events[1].is_rest());
        assert_eq!(events[1].length().value(), Rational::new(3, 1).unwrap());
    }
}

#[test]
fn gp6_dead_keeps_the_stop_and_exact_optional_version() {
    const MARKS: &str = "/gp_qualification/marks";
    const CHORD: &str = "/score/parts/0/staves/0/voices/1/0/notes";
    let source = std::str::from_utf8(SCORE).unwrap().replacen(
        "</Properties></Note>",
        r#"<Property name="Muted"><Enable/></Property></Properties></Note>"#,
        1,
    );
    for version in [None, Some("6.1.4")] {
        let source = source.replace(
            "<GPIF>",
            &version.map_or("<GPIF>".into(), |version| {
                format!("<GPIF><GPVersion>{version}</GPVersion>")
            }),
        );
        let fs = filesystem(&[("score.gpif", source.as_bytes())]);
        for input in [&fs, &compressed(&fs, &[])] {
            let wire = worker("dead.gpx", input);
            let parsed = prepare(wire.clone());
            assert!(parsed.report.editable, "{:?}", parsed.report);
            assert_eq!(parsed.report.source.format, SourceFormat::Gp6);
            assert_eq!(parsed.report.source.version.as_deref(), version);
            assert_eq!(parsed.report.source.content_id, source_id(input));
            let proof = wire.pointer(MARKS).unwrap();
            assert_eq!(proof["format"], "gp6");
            assert_eq!(proof["version"], json!(version));
            assert_eq!(proof["tones"][0]["kind"], "dead");
            diagnostic(&parsed, "gpDeadPreview");
            let project = parsed.project.unwrap();
            let notes: Vec<_> = project.describe_notes().collect();
            assert_eq!(notes.len(), 2);
            assert_ne!(notes[0].note, notes[1].note);
            assert_eq!(notes[0].midi(), Some(64));
            assert_eq!(notes[0].fingering().unwrap().string().get(), 1);
            assert_eq!(notes[0].fingering().unwrap().fret().get(), 0);
            assert_eq!(notes[0].articulation(), Some(FrettedArticulation::Dead));
            assert_eq!(notes[1].articulation(), None);

            for (pointer, value) in [
                (format!("{MARKS}/format"), json!("gp8")),
                (format!("{MARKS}/version"), json!("6.1")),
                (format!("{CHORD}/0/mark"), Value::Null),
            ] {
                let mut forged = wire.clone();
                *forged.pointer_mut(&pointer).unwrap() = value;
                let refused = prepare(forged);
                assert!(refused.project.is_none());
                assert!(refused.associations.is_empty());
                diagnostic(&refused, "gpMarkProof");
            }
            for kind in [
                "letRing",
                "palmMute",
                "accent",
                "heavyAccent",
                "staccato",
                "tenuto",
            ] {
                let mut forged = wire.clone();
                forged.pointer_mut(MARKS).unwrap()["tones"][0]["kind"] = json!(kind);
                forged.pointer_mut(CHORD).unwrap()[0]["mark"] = json!(kind);
                let refused = prepare(forged);
                assert!(refused.project.is_none());
                diagnostic(&refused, "gpMarkProof");
            }
        }
    }
}

#[test]
fn gp6_dead_refuses_a_mismatched_version_and_more_than_one_track() {
    let source = std::str::from_utf8(SCORE).unwrap().replacen(
        "</Properties></Note>",
        r#"<Property name="Muted"><Enable/></Property></Properties></Note>"#,
        1,
    );
    let wrong_version = source.replace("<GPIF>", "<GPIF><GPVersion>7.0</GPVersion>");
    let extra_track = source.replace("<Tracks>0</Tracks>", "<Tracks>0 1</Tracks>");
    for (xml, issue) in [
        (wrong_version, "gpVersionConflict"),
        (extra_track, "gpTrack"),
    ] {
        let parsed = parse(
            "ineligible.gpx",
            &filesystem(&[("score.gpif", xml.as_bytes())]),
        );
        assert_eq!(parsed.report.source.format, SourceFormat::Gp6);
        assert!(parsed.project.is_none());
        diagnostic(&parsed, issue);
    }
}

#[test]
fn gp6_other_canonical_note_marks_remain_outside_the_qualified_profile() {
    for (mark, code) in [
        ("<LetRing/>", "gpLetRing"),
        ("<Accent>1</Accent>", "gpStaccato"),
        ("<Accent>4</Accent>", "gpHeavyAccent"),
        ("<Accent>8</Accent>", "gpAccent"),
        ("<Accent>16</Accent>", "gpTenuto"),
    ] {
        let source = std::str::from_utf8(SCORE).unwrap().replacen(
            "</Properties></Note>",
            &format!("</Properties>{mark}</Note>"),
            1,
        );
        let parsed = parse(
            "unsupported.gpx",
            &filesystem(&[("score.gpif", source.as_bytes())]),
        );
        assert!(!parsed.report.editable, "{mark}");
        diagnostic(&parsed, code);
        assert!(parsed.project.unwrap().describe_notes().all(|note| {
            note.articulation().is_none() && !note.let_ring() && !note.palm_mute()
        }));
    }
}

#[test]
fn gp6_palm_mute_remains_review_only() {
    let source = std::str::from_utf8(SCORE).unwrap().replacen(
        "</Properties></Note>",
        "<Property name=\"PalmMuted\"><Enable/></Property></Properties></Note>",
        1,
    );
    let parsed = parse(
        "muted.gpx",
        &filesystem(&[("score.gpif", source.as_bytes())]),
    );
    assert_eq!(parsed.report.source.format, SourceFormat::Gp6);
    assert!(!parsed.report.editable, "{:?}", parsed.report);
    let loss = parsed
        .report
        .diagnostics
        .iter()
        .find(|item| item.code == "gpPalmMute")
        .unwrap();
    assert!(loss.review_only_cause);
    assert_eq!(
        loss.location,
        Some(Location {
            part: 1,
            staff: 1,
            voice: 1,
            measure: 1,
            element: 1
        })
    );
    assert!(
        parsed
            .project
            .unwrap()
            .describe_notes()
            .all(|note| !note.palm_mute())
    );
}

#[test]
fn gp6_directory_and_compression_refuse_ambiguous_or_incomplete_source() {
    let base = filesystem(&[("score.gpif", SCORE)]);
    let mut samples = Vec::new();
    let mut short_sector = base.clone();
    short_sector.pop();
    samples.push((short_sector, "gpxContainer"));
    let mut displaced_root = base.clone();
    word(&mut displaced_root, 4 + SECTOR, 2);
    samples.push((displaced_root, "gpxContainer"));
    let mut overlapping_directory = base.clone();
    word(&mut overlapping_directory, 4 + SECTOR * 2 + 0x94, 3);
    samples.push((overlapping_directory, "gpxContainer"));
    let mut incomplete = base.clone();
    word(&mut incomplete, 4 + SECTOR * 2 + 0x8c, SECTOR + 1);
    samples.push((incomplete, "gpxContainer"));
    let mut bitmap = base.clone();
    bitmap[4] ^= 1;
    samples.push((bitmap, "gpxContainer"));
    let mut truncated = compressed(&base, &[]);
    truncated.pop();
    samples.push((truncated, "gpxContainer"));
    let mut trailing = compressed(&base, &[]);
    trailing.push(0);
    samples.push((trailing, "gpxContainer"));
    let mut bad_bits = compressed(&base, &[]);
    *bad_bits.last_mut().unwrap() |= 1;
    samples.push((bad_bits, "gpxContainer"));
    let mut over_limit = compressed(&base, &[]);
    word(&mut over_limit, 4, 17 * 1024 * 1024 + 4);
    samples.push((over_limit, "gpxContainer"));
    let mut wrong_magic = base.clone();
    wrong_magic[..4].copy_from_slice(b"BCFX");
    samples.push((compressed(&wrong_magic, &[]), "gpxContainer"));
    samples.push((compressed(&base, &[1]), "gpxContainer"));
    samples.push((compressed(&base, &[0, 0]), "gpxContainer"));
    samples.push((
        filesystem(&[("score.gpif", SCORE), ("SCORE.GPIF", SCORE)]),
        "gpPayloadConflict",
    ));
    samples.push((
        filesystem(&[("score.gpif", SCORE), ("other.gpif", SCORE)]),
        "gpPayloadConflict",
    ));
    samples.push((
        filesystem(&[("score.gpif", SCORE), ("misc.xml", b"<score-partwise/>")]),
        "gpPayloadConflict",
    ));
    samples.push((
        filesystem(&[("score.gpif", b"<score-partwise/>")]),
        "gpPayload",
    ));
    let conflicting =
        String::from_utf8_lossy(SCORE).replace("<GPIF>", "<GPIF><GPVersion>7</GPVersion>");
    samples.push((
        filesystem(&[("score.gpif", conflicting.as_bytes())]),
        "gpVersionConflict",
    ));
    for (bytes, code) in samples {
        let parsed = parse("untrusted.gpx", &bytes);
        assert_eq!(parsed.report.source.format, SourceFormat::Gp6);
        assert_eq!(parsed.report.source.content_id, source_id(&bytes));
        assert!(!parsed.report.editable && parsed.project.is_none());
        diagnostic(&parsed, code);
    }
}

struct Gp5 {
    bytes: Vec<u8>,
    balance: usize,
    duration: usize,
    note: usize,
    alternate: usize,
}

fn gp5(minor: u8, bpm: i32, explicit_rest: bool) -> Gp5 {
    fn numbers(bytes: &mut Vec<u8>, values: &[i32]) {
        bytes.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    }
    fn zeros(bytes: &mut Vec<u8>, count: usize) {
        bytes.resize(bytes.len() + count, 0);
    }
    fn fixed_label(bytes: &mut Vec<u8>, text: &[u8], width: usize) {
        bytes.push(text.len() as u8);
        bytes.extend_from_slice(text);
        zeros(bytes, width - text.len());
    }

    let mut bytes = Vec::new();
    let version = format!("FICHIER GUITAR PRO v5.{minor:02}");
    fixed_label(&mut bytes, version.as_bytes(), 30);
    for _ in 0..9 {
        bytes.extend_from_slice(&[1, 0, 0, 0, 0]); // Metadata.
    }
    zeros(&mut bytes, 4 + 4 + 5 * 8); // No notices or lyrics.
    if minor == 10 {
        bytes.push(100); // Default GP5.10 master sound.
        zeros(&mut bytes, 18);
    }
    zeros(&mut bytes, 30); // Page setup and visibility.
    for _ in 0..11 {
        bytes.extend_from_slice(&[1, 0, 0, 0, 0]); // Empty page and tempo labels.
    }
    numbers(&mut bytes, &[bpm]);
    if minor == 10 {
        bytes.push(0); // Tempo visibility.
    }
    zeros(&mut bytes, 5); // C major and no octave change.
    numbers(&mut bytes, &[24]);
    bytes.extend_from_slice(&[13, 8]);
    let balance = bytes.len() - 1;
    zeros(&mut bytes, 6 + 63 * 12);
    bytes.extend([0xff; 38]); // No navigation targets.
    numbers(&mut bytes, &[0, 1, 1]); // Reserved, one bar, one track.
    bytes.extend_from_slice(&[0x43, 4, 4, 0, 0]); // Explicit 4/4 and C major.
    zeros(&mut bytes, 7); // Default beams, endings and swing.
    bytes.push(8); // Visible guitar track.
    fixed_label(&mut bytes, b"Guitar", 40);
    let spare_string = if minor == 10 { -1 } else { 0 };
    numbers(
        &mut bytes,
        &[6, 64, 59, 55, 50, 45, 40, spare_string, 1, 1, 2, 22, 0],
    );
    zeros(&mut bytes, 4);
    bytes.push(3); // Standard notation and TAB.
    zeros(&mut bytes, 4 + 24 + 16);
    if minor == 10 {
        zeros(&mut bytes, 4);
        bytes.extend_from_slice(&[1, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
    }
    bytes.push(0);
    numbers(&mut bytes, &[if explicit_rest { 2 } else { 1 }]);
    bytes.extend_from_slice(&[0, 0, 0x40]); // Quarter, high E string.
    let duration = bytes.len() - 2;
    let note = bytes.len();
    bytes.extend_from_slice(&[0x20, 1, 0, 0, 0, 0]); // Written open note, no effects.
    if explicit_rest {
        bytes.extend_from_slice(&[0x41, 2, 0xff, 0, 0, 0]); // Dotted half rest.
    }
    numbers(&mut bytes, &[1]);
    let alternate = bytes.len();
    bytes.extend_from_slice(&[0x40, 0, 0, 0, 0, 0]); // Empty binary voice 2.
    Gp5 {
        bytes,
        balance,
        duration,
        note,
        alternate,
    }
}

#[test]
fn gp5_versions_keep_authored_tempo_rest_and_final_gap_as_distinct_facts() {
    for (minor, bpm, with_rest) in [(0, 0, true), (0, 96, true), (10, 96, false)] {
        let control = gp5(minor, bpm, with_rest);
        let parsed = parse("original.gp5", &control.bytes);
        assert_eq!(parsed.report.source.format, SourceFormat::Gp5);
        assert_eq!(parsed.report.source.version, Some(format!("5.{minor:02}")));
        assert_eq!(parsed.report.source.content_id, source_id(&control.bytes));
        assert!(parsed.report.editable, "{:?}", parsed.report.diagnostics);
        assert!(
            parsed
                .report
                .diagnostics
                .iter()
                .all(|issue| !issue.review_only_cause)
        );
        let disclosed = |code| {
            parsed
                .report
                .diagnostics
                .iter()
                .any(|issue| issue.code == code)
        };
        assert_eq!(disclosed("gpTempoAppearance"), bpm != 0);
        assert_eq!(disclosed("gpTrailingGap"), !with_rest);
        assert_eq!(parsed.associations.len(), 1);
        assert_eq!(parsed.associations[0].location.element, 1);
        let project = parsed.project.unwrap();
        assert!(project.timeline().written_tempos().is_empty());
        let staff = &project.score().unwrap().parts()[0].staves()[0];
        let events = staff.voices()[0].events();
        assert_eq!(events.len(), 1 + usize::from(with_rest));
        assert_eq!(project.playback_entries(), Some(1));
        assert_eq!(project.describe_notes().next().unwrap().midi(), Some(64));
    }
}

#[test]
fn gp5_00_requires_explicit_written_rest_status() {
    check_gp5_written_rest_status(0);
}

#[test]
fn gp5_10_requires_explicit_written_rest_status() {
    check_gp5_written_rest_status(10);
}

fn check_gp5_written_rest_status(minor: u8) {
    let control = gp5(minor, 96, true);
    let explicit = parse("rest.gp5", &control.bytes);
    assert!(
        explicit.report.editable,
        "{:?}",
        explicit.report.diagnostics
    );
    let score = explicit.project.unwrap();
    let events = score.score().unwrap().parts()[0].staves()[0].voices()[0].events();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].notes().len(), 1);
    assert!(events[1].is_rest());

    let tail = parse("tail.gp5", &gp5(minor, 96, false).bytes);
    assert!(tail.report.editable, "{:?}", tail.report.diagnostics);
    diagnostic(&tail, "gpTrailingGap");
    let score = tail.project.unwrap();
    let events = score.score().unwrap().parts()[0].staves()[0].voices()[0].events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].notes().len(), 1);

    let mut bytes = control.bytes;
    let offset = control.note + 6;
    assert_eq!(&bytes[offset..offset + 2], &[0x41, 2]);
    bytes.splice(offset..offset + 2, [1]); // Keep the dot and duration, remove rest status.
    let refused = parse("empty-mask.gp5", &bytes);
    assert!(
        !refused.report.editable,
        "GP5.{}: {:?}",
        minor, refused.report.diagnostics
    );
    assert_eq!(refused.report.fatal, 0);
    assert!(refused.project.is_some());
    let blocking = refused
        .report
        .diagnostics
        .iter()
        .find(|issue| issue.review_only_cause)
        .unwrap();
    assert_eq!(blocking.code, "gpProfile");
    assert_eq!(
        blocking.location,
        Some(Location {
            part: 1,
            staff: 1,
            voice: 1,
            measure: 1,
            element: 2
        })
    );
}

#[test]
fn gp5_never_qualifies_lossy_defaults_or_playback_changes() {
    let control = gp5(10, 96, false);
    assert!(parse("plain.gp5", &control.bytes).report.editable);
    let mut cases = Vec::new();
    for (position, replacement, code) in [
        (control.note + 1, 3, "gpProfile"),            // Dead note type.
        (control.note + 2, 0xff, "gpProfile"),         // GP fret byte used for a dead note.
        (control.note + 1, 2, "gpTie"),                // Orphaned tie.
        (control.note + 3, 2, "gpProfile"),            // Written accidental override.
        (control.duration, 5, "gpProfile"),            // Invalid duration may look like a quarter.
        (control.balance, 7, "gpProfile"),             // Altered playback panning.
        (control.alternate + 1, 2, "gpReaderRefused"), // Active beat in voice 2.
    ] {
        let mut bytes = control.bytes.clone();
        bytes[position] = replacement;
        cases.push((bytes, code));
    }
    let mut missing_fret = control.bytes.clone();
    missing_fret[control.note] = 0;
    missing_fret.drain(control.note + 1..control.note + 3);
    cases.push((missing_fret, "gpProfile"));
    let mut explicit_dynamic = control.bytes.clone();
    explicit_dynamic[control.note] |= 0x10;
    explicit_dynamic.insert(control.note + 2, 6);
    cases.push((explicit_dynamic, "gpProfile"));
    let mut palm_mute = control.bytes.clone();
    palm_mute[control.note] |= 8; // The note has an effect record.
    palm_mute.splice(control.note + 4..control.note + 4, [0, 2]);
    cases.push((palm_mute, "gpProfile"));
    for (bytes, code) in cases {
        let parsed = parse("changed.gp5", &bytes);
        assert_eq!(parsed.report.source.content_id, source_id(&bytes));
        assert!(!parsed.report.editable, "{:?}", parsed.report.diagnostics);
        diagnostic(&parsed, code);
    }
}

fn answer(host: &mut Host, request: Value) -> Value {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn call(host: &mut Host, request: Value) -> Value {
    let reply = answer(host, request);
    assert!(reply.get("ok").is_some(), "{reply}");
    reply["ok"].clone()
}

fn operation(id: u32) -> String {
    format!("{id:032x}")
}

fn start(host: &mut Host, page: &Value, name: &str, data: &[u8]) -> Value {
    let token = call(host, json!({
        "call":"importStart", "session":page["score"]["session"], "revision":page["score"]["revision"],
        "name":name, "generation":"1", "size":data.len(),
    }))["token"].clone();
    for (index, chunk) in data.chunks(64 * 1024).enumerate() {
        call(
            host,
            json!({
                "call":"importChunk", "token":token, "offset":index * 64 * 1024, "data":STANDARD.encode(chunk),
            }),
        );
    }
    call(host, json!({ "call":"importFinish", "token":token }));
    token
}

fn review(host: &mut Host, token: &Value) -> Value {
    let started = Instant::now();
    loop {
        let reply = call(host, json!({ "call":"importStatus", "token":token }));
        match reply["state"].as_str() {
            Some("review") => return reply["report"].clone(),
            Some("parsing") if started.elapsed() < Duration::from_secs(8) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => panic!("The legacy score did not reach review: {reply}"),
        }
    }
}

struct LibraryDir(PathBuf);

impl LibraryDir {
    fn new() -> Self {
        let ticks = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("too-loud-legacy-{}-{ticks}", std::process::id()));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .unwrap();
        Self(path)
    }
}

impl Drop for LibraryDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn refusing_a_conflicting_gp6_mark_leaves_the_scratch_session_unchanged() {
    let source = std::str::from_utf8(SCORE).unwrap().replacen(
        "</Properties></Note>",
        r#"<Property name="Muted"><Enable/></Property></Properties><Accent>1</Accent></Note>"#,
        1,
    );
    let input = filesystem(&[("score.gpif", source.as_bytes())]);
    let request = json!({
        "first":1, "count":1, "step":{"base":"quarter","dots":0,"tuplet":null},
        "staff":null, "voice":1, "caret":null,
    });
    let mut host = Host::default();
    let scratch = call(
        &mut host,
        json!({"call":"open", "score":"guitar", "page":request}),
    );
    let token = start(&mut host, &scratch, "conflict.gpx", &input);
    let report = review(&mut host, &token);
    assert_eq!(report["editable"], false);
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "gpMarkConflict")
    );
    let refused = answer(
        &mut host,
        json!({
            "call":"importAccept", "token":token, "operation":operation(1),
        }),
    );
    assert!(refused.get("error").is_some(), "{refused}");
    let after = call(
        &mut host,
        json!({"call":"read", "session":scratch["score"]["session"], "page":request}),
    );
    assert_eq!(after["score"], scratch["score"]);
    assert!(host.imported_source().is_none());
}

#[test]
fn legacy_review_lifetime_and_edited_preview_survive_save_and_checked_reopen() {
    fn plan(host: &mut Host, page: &Value, midi: u8, until: u32) {
        let plan = call(
            host,
            json!({
                "call":"preview", "rate":48_000,
                "session":page["score"]["session"], "revision":page["score"]["revision"],
            }),
        );
        assert_eq!(plan["endFrame"], until * 4);
        let holds = plan["holds"].as_array().unwrap();
        let high = holds.iter().find(|hold| hold["key"] == midi).unwrap();
        assert_eq!(
            (high["start"].as_u64(), high["end"].as_u64()),
            (Some(0), Some(u64::from(until)))
        );
    }

    let fs = compressed(&filesystem(&[("score.gpif", SCORE)]), &[]);
    let binary = gp5(10, 96, false).bytes;
    let request = json!({
        "first":1, "count":1, "step":{"base":"quarter","dots":0,"tuplet":null},
        "staff":null, "voice":1, "caret":null,
    });
    let directory = LibraryDir::new();
    let mut host = Host::default().with_preview_library(directory.0.clone());
    let open = json!({ "call":"open", "score":"guitar", "page":request });
    let stale = call(&mut host, open.clone());
    let abandoned = start(&mut host, &stale, "original.gpx", &fs);
    let next = call(&mut host, open.clone());
    assert_ne!(stale["score"]["session"], next["score"]["session"]);
    let refused = answer(
        &mut host,
        json!({
            "call":"importAccept", "token":abandoned, "operation":operation(1),
        }),
    );
    assert!(refused.get("error").is_some(), "{refused}");

    for (ordinal, (filename, input, bpm, frame)) in [
        ("original.gpx", fs.as_slice(), "90", 32_000),
        ("original.gp5", binary.as_slice(), "96", 30_000),
    ]
    .into_iter()
    .enumerate()
    {
        let serial = 2 + ordinal as u32 * 4;
        let scratch = call(&mut host, open.clone());
        let token = start(&mut host, &scratch, filename, input);
        let report = review(&mut host, &token);
        assert_eq!(report["source"]["contentId"], source_id(input));
        assert_eq!(report["editable"], true, "{report}");
        let before_accept = call(
            &mut host,
            json!({
                "call":"read", "session":scratch["score"]["session"], "page":request,
            }),
        );
        assert_eq!(before_accept["score"], scratch["score"]);
        let accepted = call(
            &mut host,
            json!({
                "call":"importAccept", "token":token, "operation":operation(serial),
            }),
        );
        let installed = &accepted["page"];
        assert_ne!(installed["score"]["session"], scratch["score"]["session"]);
        assert_eq!(installed["constantQuarterTempo"], bpm);
        let (source, associations) = host.imported_source().unwrap();
        assert_eq!(source.source.content_id, source_id(input));
        let first_source_note = associations[0].note;
        plan(&mut host, installed, 64, frame);
        let cells = installed["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"]
            .as_array()
            .unwrap();
        let first = cells.iter().find(|cell| cell["kind"] == "notes").unwrap();
        let note = first["notes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|note| note["midi"] == 64)
            .unwrap()["note"]
            .clone();
        let edited = call(
            &mut host,
            json!({
                "call":"submit", "page":request,
                "intent":{
                    "session":installed["score"]["session"], "expected":installed["score"]["revision"], "operation":operation(serial + 1),
                    "action":{"do":"edit", "edits":[{"do":"changeFret", "note":note, "stop":{"string":1,"fret":2}}]},
                },
            }),
        );
        assert_eq!(
            host.imported_source().unwrap().0.source.content_id,
            source_id(input)
        );
        let edited_page = &edited["page"];
        plan(&mut host, edited_page, 66, frame);
        let saved = call(
            &mut host,
            json!({
                "call":"project", "session":edited_page["score"]["session"], "revision":edited_page["score"]["revision"],
                "action":"save", "operation":operation(serial + 2),
            }),
        );
        assert_eq!(saved["kind"], "saved");
        let blank = call(
            &mut host,
            json!({
                "call":"project", "session":edited_page["score"]["session"], "revision":edited_page["score"]["revision"],
                "action":"closeProject", "operation":operation(serial + 3), "discard":false,
            }),
        );
        {
            let slot = saved["project"]["id"].as_str().unwrap();
            let mut writer = Writer::open(directory.0.join(slot)).unwrap();
            let persisted = writer
                .current()
                .unwrap()
                .describe_notes()
                .find(|entry| entry.midi() == Some(66))
                .unwrap();
            assert_eq!(persisted.note, first_source_note);
            writer.close_clean().unwrap();
        }
        let reopened = call(
            &mut host,
            json!({
                "call":"project", "session":blank["page"]["score"]["session"], "revision":blank["page"]["score"]["revision"],
                "action":"open", "id":saved["project"]["id"],
            }),
        );
        assert_ne!(
            reopened["page"]["score"]["session"],
            edited_page["score"]["session"]
        );
        assert_eq!(reopened["page"]["constantQuarterTempo"], bpm);
        let reopened_cells =
            reopened["page"]["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"]
                .as_array()
                .unwrap();
        assert!(
            reopened_cells
                .iter()
                .filter_map(|cell| cell["notes"].as_array())
                .flatten()
                .any(|entry| entry["note"] != note
                    && entry["midi"] == 66
                    && entry["stop"]["fret"] == 2)
        );
        plan(&mut host, &reopened["page"], 66, frame);
    }
}

/// One GPIF in a plain and in a compressed Guitar Pro 6 file.
fn containers(xml: &str) -> [Vec<u8>; 2] {
    let plain = filesystem(&[("score.gpif", xml.as_bytes())]);
    let packed = compressed(&plain, &[]);
    [plain, packed]
}

fn open_strings() -> &'static str {
    std::str::from_utf8(SCORE).unwrap()
}

/// The same chord with the high string sounding again on beat 2.
fn repeated_string() -> String {
    open_strings()
        .replace("<Beats>0 1</Beats>", "<Beats>0 2 1</Beats>")
        .replace("<AugmentationDot count=\"1\"/>", "")
        .replace(
            "</Beat>\n  </Beats>",
            "</Beat>\n    <Beat id=\"2\"><Dynamic>F</Dynamic><Rhythm ref=\"0\"/><Notes>0</Notes></Beat>\n  </Beats>",
        )
}

fn beat(xml: &str, id: u8, added: &str) -> String {
    define(xml, "Beat", id, added)
}

fn note(xml: &str, id: u8, added: &str) -> String {
    define(xml, "Note", id, added)
}

fn define(xml: &str, element: &str, id: u8, added: &str) -> String {
    let start = xml.find(&format!("<{element} id=\"{id}\">")).unwrap();
    let end = xml[start..].find(&format!("</{element}>")).unwrap();
    let mut edited = xml.to_owned();
    edited.insert_str(start + end, added);
    edited
}

fn on_note(strength: &str) -> String {
    format!("<Vibrato>{strength}</Vibrato>")
}

fn on_beat(strength: &str) -> String {
    format!(
        "<Properties><Property name=\"VibratoWTremBar\"><Strength>{strength}</Strength></Property></Properties>"
    )
}

fn declares(gestures: &str) -> String {
    format!(
        "This track declares {gestures}. The editor cannot preserve these markings. The location shows the first recognized vibrato declaration."
    )
}

fn at_beat(element: u32) -> Location {
    Location {
        part: 1,
        staff: 1,
        voice: 1,
        measure: 1,
        element,
    }
}

/// Code, location, first-cause flag and text of one loss.
type Row<'a> = (&'a str, Option<Location>, bool, &'a str);

/// The whole review in its order.
fn rows(result: &Prepared) -> Vec<Row<'_>> {
    let report = &result.report;
    assert_eq!((report.fatal, report.omitted), (0, 0));
    assert_eq!(report.losses as usize, report.diagnostics.len());
    report
        .diagnostics
        .iter()
        .map(|item| {
            (
                item.code.as_str(),
                item.location,
                item.review_only_cause,
                item.message.as_str(),
            )
        })
        .collect()
}

/// The given losses, then what the review of the GP6 exercise adds with its
/// tempo and written levels.
fn review_only<'a>(blocking: &[Row<'a>], levels: usize) -> Vec<Row<'a>> {
    let guitar = Location {
        part: 1,
        ..Location::default()
    };
    let opening = Location {
        measure: 1,
        ..Location::default()
    };
    let mut rows = blocking.to_vec();
    rows.extend([
        (
            "gpStaticSound",
            Some(guitar),
            false,
            "The editor leaves the original guitar preset and static mixer settings behind.",
        ),
        (
            "gpInferredSpelling",
            Some(at_beat(1)),
            false,
            "Written spelling is derived from the GP6 stop and key when the source supplies no separate spelling.",
        ),
        (
            "tempoDisplay",
            Some(opening),
            false,
            "Written tempo is preserved. The editor cannot show it.",
        ),
    ]);
    let level = "The editor cannot draw this preserved dynamic marking.";
    rows.extend(vec![
        ("dynamicDisplay", Some(opening), false, level);
        levels
    ]);
    rows
}

/// Source beat, string, fret and MIDI key of every tone in the projection.
fn tones(result: &Prepared) -> Vec<(u32, u8, u8, u8)> {
    let project = result.project.as_ref().unwrap();
    let mut tones: Vec<_> = result
        .associations
        .iter()
        .map(|source| {
            let note = project.describe_note(source.note).unwrap();
            let stop = note.fingering().unwrap();
            (
                source.location.element,
                stop.string().get(),
                stop.fret().get(),
                note.midi().unwrap(),
            )
        })
        .collect();
    tones.sort_unstable();
    tones
}

#[test]
fn gp6_vibrato_review_names_both_gestures_and_their_strengths() {
    let controls = containers(open_strings()).map(|clean| worker("vibrato.gpx", &clean));
    for (note_strength, bar_strength, gestures) in [
        ("", "", ""),
        ("Slight", "", "note vibrato (Slight)"),
        ("Wide", "", "note vibrato (Wide)"),
        ("", "Slight", "tremolo-bar vibrato (Slight)"),
        ("", "Wide", "tremolo-bar vibrato (Wide)"),
        (
            "Slight",
            "Slight",
            "note vibrato (Slight) and tremolo-bar vibrato (Slight)",
        ),
        (
            "Slight",
            "Wide",
            "note vibrato (Slight) and tremolo-bar vibrato (Wide)",
        ),
        (
            "Wide",
            "Slight",
            "note vibrato (Wide) and tremolo-bar vibrato (Slight)",
        ),
        (
            "Wide",
            "Wide",
            "note vibrato (Wide) and tremolo-bar vibrato (Wide)",
        ),
    ] {
        let mut source = open_strings().to_owned();
        if !note_strength.is_empty() {
            source = note(&source, 0, &on_note(note_strength));
        }
        if !bar_strength.is_empty() {
            source = beat(&source, 0, &on_beat(bar_strength));
        }
        for (input, control) in containers(&source).iter().zip(&controls) {
            let wire = worker("vibrato.gpx", input);
            for fact in ["/score", "/report/capabilities"] {
                assert_eq!(wire.pointer(fact), control.pointer(fact), "{fact}");
            }
            let result = prepare(wire);
            assert_eq!(result.report.source.format, SourceFormat::Gp6);
            assert_eq!(tones(&result), [(1, 1, 0, 64), (1, 6, 0, 40)]);
            assert_eq!(result.report.editable, gestures.is_empty());
            if !gestures.is_empty() {
                let text = declares(gestures);
                assert_eq!(
                    rows(&result),
                    review_only(&[("gpVibrato", Some(at_beat(1)), true, &text)], 2)
                );
            }
        }
    }
}

/// The same score with its beats, notes and chord tones declared in the
/// opposite order.
fn reversed(xml: &str) -> String {
    let mut edited = xml.replace("<Notes>0 1</Notes>", "<Notes>1 0</Notes>");
    for (table, item) in [("Beats", "</Beat>"), ("Notes", "</Note>")] {
        let (head, rest) = edited.rsplit_once(&format!("<{table}>")).unwrap();
        let (body, tail) = rest.split_once(&format!("</{table}>")).unwrap();
        let mut definitions: Vec<_> = body.split_inclusive(item).collect();
        definitions.reverse();
        let body = definitions.concat();
        edited = format!("{head}<{table}>{body}</{table}>{tail}");
    }
    assert_ne!(edited, xml);
    edited
}

#[test]
fn gp6_vibrato_review_follows_written_beats_in_any_source_order() {
    let chord = repeated_string();
    assert!(
        parse("clean.gpx", &containers(&chord)[0]).report.editable,
        "the unmarked exercise must open"
    );
    // Beat 1 keeps the low string. The high string is first reached on beat 2.
    let apart = chord.replace("<Notes>0 1</Notes>", "<Notes>1</Notes>");
    let (slight, wide) = (on_note("Slight"), on_note("Wide"));
    let (bar_slight, bar_wide) = (on_beat("Slight"), on_beat("Wide"));
    let both_bar = bar_wide.replace(
        "</Properties>",
        "<Property name=\"VibratoWTremBar\"><Strength>Slight</Strength></Property></Properties>",
    );
    for (source, element, gestures) in [
        // Two tones of one chord.
        (
            note(&note(&chord, 0, &wide), 1, &slight),
            1,
            "note vibrato (Slight, Wide)",
        ),
        // One marked definition with two attacks.
        (note(&chord, 0, &wide), 1, "note vibrato (Wide)"),
        // One gesture on each of two beats.
        (
            beat(&note(&chord, 1, &wide), 2, &bar_slight),
            1,
            "note vibrato (Wide) and tremolo-bar vibrato (Slight)",
        ),
        (
            beat(&note(&apart, 0, &slight), 0, &bar_wide),
            1,
            "note vibrato (Slight) and tremolo-bar vibrato (Wide)",
        ),
        // Only the later beat is marked.
        (note(&apart, 0, &slight), 2, "note vibrato (Slight)"),
        (beat(&chord, 2, &bar_wide), 2, "tremolo-bar vibrato (Wide)"),
        // Competing strengths in one place.
        (
            note(&chord, 0, &[&*wide, &*slight].concat()),
            1,
            "note vibrato (Slight, Wide)",
        ),
        (
            beat(&chord, 0, &both_bar),
            1,
            "tremolo-bar vibrato (Slight, Wide)",
        ),
        // Every strength in both places.
        (
            beat(
                &beat(&note(&note(&chord, 0, &slight), 1, &wide), 0, &bar_wide),
                2,
                &bar_slight,
            ),
            1,
            "note vibrato (Slight, Wide) and tremolo-bar vibrato (Slight, Wide)",
        ),
    ] {
        let text = declares(gestures);
        for xml in [reversed(&source), source] {
            for input in containers(&xml) {
                let result = parse("vibrato.gpx", &input);
                assert!(!result.report.editable);
                assert_eq!(
                    rows(&result),
                    review_only(&[("gpVibrato", Some(at_beat(element)), true, &text)], 3)
                );
                let tones = tones(&result);
                assert!(tones.contains(&(1, 6, 0, 40)) && tones.contains(&(2, 1, 0, 64)));
            }
        }
    }
}

#[test]
fn gp6_unrecognized_vibrato_keeps_its_profile_loss_and_never_takes_the_location() {
    const NOTE_PROFILE: &str =
        "GP note markings or techniques outside pitches and positions are excluded.";
    const BEAT_PROFILE: &str = "GP beat techniques, effects or formatting beyond written dynamics are outside the editable profile.";
    let clean = repeated_string();
    let bar = Location {
        voice: 0,
        ..at_beat(0)
    };
    for (source, profile) in [
        (note(&clean, 0, "<Vibrato/>"), NOTE_PROFILE),
        (note(&clean, 0, &on_note("private-value")), NOTE_PROFILE),
        (
            note(&clean, 0, "<Vibrato Strength=\"Wide\">Slight</Vibrato>"),
            NOTE_PROFILE,
        ),
        (
            beat(
                &clean,
                0,
                "<Properties><Property name=\"VibratoWTremBar\"/></Properties>",
            ),
            BEAT_PROFILE,
        ),
        (beat(&clean, 0, &on_beat("private-value")), BEAT_PROFILE),
        (
            beat(&clean, 0, &on_beat("Slight</Strength><Strength>Wide")),
            BEAT_PROFILE,
        ),
    ] {
        let known = beat(&source, 2, &on_beat("Wide"));
        let text = declares("tremolo-bar vibrato (Wide)");
        for (alone, known) in containers(&source).iter().zip(containers(&known)) {
            let alone = parse("vibrato.gpx", alone);
            assert!(!alone.report.editable);
            assert_eq!(
                rows(&alone),
                review_only(&[("gpProfile", Some(bar), true, profile)], 3)
            );
            // A known declaration on beat 2 brings its own loss at its own beat.
            let known = parse("vibrato.gpx", &known);
            assert!(!known.report.editable);
            assert_eq!(
                rows(&known),
                review_only(
                    &[
                        ("gpVibrato", Some(at_beat(2)), true, &text),
                        ("gpProfile", Some(bar), false, profile),
                    ],
                    3
                )
            );
        }
    }
}

#[test]
fn gp6_vibrato_keeps_the_separate_dead_note_loss() {
    let dead = open_strings().replace(
        "<Property name=\"String\"><String>0</String></Property>",
        "<Property name=\"String\"><String>0</String></Property><Property name=\"Muted\"><Enable/></Property>",
    );
    let marked = beat(&note(&dead, 0, &on_note("Wide")), 0, &on_beat("Slight"));
    let text = declares("note vibrato (Wide) and tremolo-bar vibrato (Slight)");
    for (dead, marked) in containers(&dead).iter().zip(containers(&marked)) {
        let dead = parse("dead.gpx", dead);
        assert!(dead.report.editable, "{:?}", dead.report);
        diagnostic(&dead, "gpDeadPreview");
        let marked = parse("vibrato.gpx", &marked);
        assert!(!marked.report.editable);
        assert_eq!(
            rows(&marked),
            review_only(
                &[
                    ("gpVibrato", Some(at_beat(1)), true, &text),
                    (
                        "gpDead",
                        Some(at_beat(1)),
                        false,
                        "Dead notes require a qualified Guitar Pro 6 filesystem or an explicitly identified Guitar Pro 7 or 8 score.",
                    ),
                ],
                2
            )
        );
    }
}

#[test]
fn a_gp5_vibrato_flag_keeps_its_general_loss() {
    let control = gp5(10, 96, true);
    let clean = parse("clean.gp5", &control.bytes);
    assert!(clean.report.editable, "{:?}", clean.report);
    // The note gains an effect record that holds only the vibrato flag.
    let mut marked = control.bytes;
    marked[control.note] |= 8;
    marked.splice(control.note + 4..control.note + 4, [0, 0x40]);
    let result = parse("vibrato.gp5", &marked);
    assert_eq!(result.report.source.format, SourceFormat::Gp5);
    assert!(!result.report.editable);
    assert_eq!(
        rows(&result)[0],
        (
            "gpProfile",
            Some(at_beat(1)),
            true,
            "A GP5 note must include a fret and use only ordinary-note flags for editing.",
        )
    );
}

#[test]
fn a_denied_gp6_vibrato_review_keeps_the_edited_score_and_its_undo() {
    let marked = beat(
        &note(open_strings(), 0, &on_note("Slight")),
        0,
        &on_beat("Wide"),
    );
    let request = json!({
        "first":1, "count":1, "step":{"base":"quarter","dots":0,"tuplet":null},
        "staff":null, "voice":1, "caret":null,
    });
    let open = json!({"call":"open", "score":"guitar", "page":request});
    for (clean, marked) in containers(open_strings()).iter().zip(containers(&marked)) {
        let mut host = Host::default();
        let opened = call(&mut host, open.clone());
        let session = &opened["score"]["session"];
        let submit = |from: &Value, id, action: Value| {
            json!({
                "call":"submit", "page":request,
                "intent":{
                    "session":session, "expected":from["score"]["revision"],
                    "operation":operation(id), "action":action,
                },
            })
        };
        let insert = json!({"do":"edit", "edits":[{
            "do":"insertFret",
            "at":{
                "staff":opened["staff"], "voice":1,
                "measure":opened["score"]["measures"][0]["measure"], "onset":"0",
            },
            "value":{"base":"quarter","dots":0}, "stop":{"string":1,"fret":5},
        }]});
        call(&mut host, submit(&opened, 1, insert));
        let read = json!({"call":"read", "session":session, "page":request});
        let edited = call(&mut host, read.clone());
        assert_eq!(edited["canUndo"], true);

        let token = start(&mut host, &edited, "vibrato.gpx", &marked);
        let report = review(&mut host, &token);
        assert_eq!(report["editable"], false);
        assert_eq!(report["source"]["contentId"], source_id(&marked));
        assert_eq!(
            report["diagnostics"][0],
            json!({
                "severity":"loss", "code":"gpVibrato",
                "message":"This track declares note vibrato (Slight) and tremolo-bar vibrato (Wide). The editor cannot preserve these markings. The location shows the first recognized vibrato declaration.",
                "location":{"part":1,"staff":1,"voice":1,"measure":1,"element":1},
                "reviewOnlyCause":true,
            })
        );
        let accept = json!({"call":"importAccept", "token":token, "operation":operation(2)});
        assert_eq!(
            answer(&mut host, accept.clone())["error"]["reason"],
            "importNotEditable"
        );
        assert_eq!(call(&mut host, read.clone()), edited);
        call(&mut host, json!({"call":"importCancel", "token":token}));
        for late in [json!({"call":"importStatus", "token":token}), accept] {
            assert_eq!(answer(&mut host, late)["error"]["reason"], "staleImport");
        }
        assert_eq!(call(&mut host, read), edited);
        assert!(host.imported_source().is_none());
        let undone = call(&mut host, submit(&edited, 3, json!({"do":"undo"})));
        assert_eq!(undone["reply"]["result"], "done", "{undone}");
        assert_eq!(undone["page"]["score"]["parts"], opened["score"]["parts"]);
        assert_eq!(undone["page"]["canUndo"], false);
        assert_eq!(undone["page"]["canRedo"], true);

        let mut host = Host::default();
        let scratch = call(&mut host, open.clone());
        let token = start(&mut host, &scratch, "clean.gpx", clean);
        assert_eq!(review(&mut host, &token)["editable"], true);
        let accept = json!({"call":"importAccept", "token":token, "operation":operation(1)});
        let page = call(&mut host, accept)["page"].clone();
        let cells = &page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"];
        let mut stops: Vec<_> = cells[0]["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|note| {
                let part = |value: &Value| value.as_u64().unwrap();
                (
                    part(&note["stop"]["string"]),
                    part(&note["stop"]["fret"]),
                    part(&note["midi"]),
                )
            })
            .collect();
        stops.sort_unstable();
        assert_eq!(stops, [(1, 0, 64), (6, 0, 40)]);
    }
}
