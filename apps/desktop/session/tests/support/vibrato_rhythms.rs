use std::fmt::Write as _;

use super::*;

#[derive(Clone, Copy, PartialEq)]
struct Duration {
    gpif: &'static str,
    wire: &'static str,
    dots: u8,
    ticks: u32,
}

const fn value(gpif: &'static str, wire: &'static str, dots: u8, ticks: u32) -> Duration {
    Duration {
        gpif,
        wire,
        dots,
        ticks,
    }
}

const W: Duration = value("Whole", "whole", 0, 3840);
const H: Duration = value("Half", "half", 0, 1920);
const Q: Duration = value("Quarter", "quarter", 0, 960);
const DQ: Duration = value("Quarter", "quarter", 1, 1440);
const DDQ: Duration = value("Quarter", "quarter", 2, 1680);
const E: Duration = value("Eighth", "eighth", 0, 480);
const S: Duration = value("16th", "sixteenth", 0, 240);
const T: Duration = value("32nd", "thirtySecond", 0, 120);
const X: Duration = value("64th", "sixtyFourth", 0, 60);
const DDX: Duration = value("64th", "sixtyFourth", 2, 105);
const Y: Duration = value("128th", "hundredTwentyEighth", 0, 30);
const DY: Duration = value("128th", "hundredTwentyEighth", 1, 45);

type Row = (usize, Duration);
type Bars = [&'static [Row]; 2];

const DOTTED: Bars = [
    &[(0, DQ), (1, DQ), (0, DQ), (3, DQ)],
    &[(2, DQ), (1, DQ), (4, DQ), (1, DQ)],
];

const CASES: [(&str, [u8; 2], Bars); 6] = [
    (
        "simple-duple",
        [2, 4],
        [&[(0, Q), (3, Q)], &[(2, E), (1, E), (4, E), (1, E)]],
    ),
    (
        "simple-mixed",
        [3, 4],
        [
            &[(0, Q), (1, E), (0, Q), (3, E)],
            &[(2, DDQ), (1, S), (4, E), (1, E)],
        ],
    ),
    (
        "compound-duple",
        [6, 8],
        [
            &[(0, DQ), (1, E), (0, E), (3, E)],
            &[(2, DQ), (1, E), (4, E), (1, E)],
        ],
    ),
    (
        "compound-triple",
        [9, 8],
        [
            &[(0, DQ), (1, E), (0, DQ), (3, Q)],
            &[(2, DQ), (1, E), (4, DQ), (1, Q)],
        ],
    ),
    ("compound-quadruple", [12, 8], DOTTED),
    (
        "exact-short-values",
        [4, 4],
        [
            &[(0, W)],
            &[
                (2, DY),
                (1, DDX),
                (4, H),
                (0, Q),
                (1, E),
                (3, T),
                (1, T),
                (1, X),
                (1, Y),
            ],
        ],
    ),
];

fn replace_table(xml: &mut String, start: &str, close: &str, body: &str) {
    let from = xml.rfind(start).unwrap() + start.len();
    let end = from + xml[from..].find(close).unwrap();
    xml.replace_range(from..end, body);
}

fn rhythmic_source(mut xml: String, meter: [u8; 2], bars: [&[Row]; 2]) -> String {
    let definitions: Vec<_> = (0..5)
        .map(|id| {
            let from = xml.find(&format!(r#"<Beat id="{id}">"#)).unwrap();
            let from = from + xml[from..].find("/>").unwrap() + 2;
            let to = from + xml[from..].find("</Beat>").unwrap();
            xml[from..to].to_owned()
        })
        .collect();
    let mut keys = Vec::new();
    let mut beats = String::new();
    let mut rhythms = String::new();
    xml = xml.replace(
        "<Time>4/4</Time>",
        &format!("<Time>{}/{}</Time>", meter[0], meter[1]),
    );
    for (bar, old) in bars.into_iter().zip(["0 1 0 3", "2 1 4 1"]) {
        let ids = bar
            .iter()
            .map(|&(definition, duration)| {
                let key = (definition, duration);
                if let Some(id) = keys.iter().position(|&prior| prior == key) {
                    return id.to_string();
                }
                let id = keys.len();
                keys.push(key);
                let properties = &definitions[definition];
                write!(
                    beats,
                    r#"<Beat id="{id}"><Rhythm ref="{id}" />{properties}</Beat>"#
                )
                .unwrap();
                let note = duration.gpif;
                write!(
                    rhythms,
                    r#"<Rhythm id="{id}"><NoteValue>{note}</NoteValue>"#
                )
                .unwrap();
                if duration.dots != 0 {
                    write!(rhythms, r#"<AugmentationDot count="{}"/>"#, duration.dots).unwrap();
                }
                rhythms.push_str("</Rhythm>");
                id.to_string()
            })
            .collect::<Vec<_>>()
            .join(" ");
        xml = xml.replace(
            &format!("<Beats>{old}</Beats>"),
            &format!("<Beats>{ids}</Beats>"),
        );
    }
    replace_table(&mut xml, "<Beats>", "</Beats>", &beats);
    replace_table(&mut xml, "<Rhythms>", "</Rhythms>", &rhythms);
    xml
}

fn quarter_position(ticks: u32) -> String {
    let (mut a, mut b) = (ticks, 960);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    if a == 960 {
        (ticks / a).to_string()
    } else {
        format!("{}/{}", ticks / a, 960 / a)
    }
}

fn assert_rhythmic_music(page: &Value, meter: [u8; 2], expected: Bars, gp7: bool) {
    let measures = page["score"]["measures"].as_array().unwrap();
    assert_eq!(measures.len(), 2);
    let staves = page["score"]["parts"][0]["staves"].as_array().unwrap();
    assert_eq!(staves.len(), 1);
    let bars = staves[0]["bars"].as_array().unwrap();
    assert_eq!(bars.len(), 2);
    let mut events = BTreeSet::new();
    let mut notes = BTreeSet::new();
    for ((measure, bar), rows) in measures.iter().zip(bars).zip(expected) {
        assert_eq!(
            measure["meter"],
            json!({ "beats":meter[0], "unit":meter[1] })
        );
        let voices = bar["voices"].as_array().unwrap();
        assert_eq!(voices.len(), 1);
        assert_eq!(voices[0]["hasGap"], false);
        assert_eq!(voices[0]["cellCount"], rows.len());
        let cells = voices[0]["cells"].as_array().unwrap();
        assert_eq!(cells.len(), rows.len());
        let mut tick = 0;
        let mut dynamics = Vec::new();
        for (cell, &(definition, duration)) in cells.iter().zip(rows) {
            let position = quarter_position(tick);
            let level = if gp7 {
                ["f", "p", "mf", "mf", "f"][definition]
            } else {
                "f"
            };
            dynamics.push(json!({ "level":level, "onset":position, "voice":null }));
            assert_eq!(cell["onset"], position);
            assert_eq!(
                cell["value"],
                json!({ "base":duration.wire, "dots":duration.dots, "tuplet":null })
            );
            assert!(events.insert(cell["event"].as_str().unwrap()));
            assert_eq!(cell["kind"], if definition == 1 { "rest" } else { "notes" });
            assert_eq!(
                cell["tremoloBarVibrato"],
                json!([Some("wide"), None, None, Some("slight"), None][definition])
            );
            let low = json!([
                6,
                0,
                40,
                null,
                gp7.then_some(true),
                (!gp7).then_some("dead")
            ]);
            let high = json!([1, 0, 64, "slight", null, null]);
            let wanted = match definition {
                0 => json!([high, low]),
                1 => json!([]),
                2 => json!([high]),
                3 => json!([[1, 0, 64, null, null, null], [2, 1, 60, "wide", null, null]]),
                4 => json!([[5, 2, 47, null, null, null]]),
                _ => unreachable!(),
            };
            let mut observed = vec![];
            for note in cell["notes"].as_array().into_iter().flatten() {
                assert!(notes.insert(note["note"].as_str().unwrap()));
                observed.push(json!([
                    note["stop"]["string"],
                    note["stop"]["fret"],
                    note["midi"],
                    note["vibrato"],
                    note["palmMute"],
                    note["articulation"]
                ]));
            }
            observed.sort_by_key(|note| note[0].as_u64().unwrap());
            assert_eq!(
                json!(observed),
                wanted,
                "source definition {definition}, tick {tick}"
            );
            tick += duration.ticks;
        }
        assert_eq!(tick, u32::from(meter[0]) * 3840 / u32::from(meter[1]));
        assert_eq!(bar["dynamics"], json!(dynamics));
    }
}

#[test]
fn the_host_preserves_mixed_rhythms_and_owners_in_gp7_and_both_gp6_envelopes() {
    for (stem, meter, rows) in CASES {
        for envelope in ENVELOPES {
            let gp7 = matches!(envelope, Envelope::Gp7);
            let original = if gp7 {
                source(FIXTURES[1].1)
            } else {
                envelope.original()
            };
            let marked = rhythmic_source(original, meter, rows);
            assert_editable_twin(envelope, stem, &unmarked(&marked));
            let (mut host, name) = (Host::default(), envelope.named(stem));
            let original = scratch(&mut host);
            let before = scratch_edit(&mut host, &original);
            let (token, report) = upload(&mut host, &before, &name, &envelope.write(&marked), 1);
            assert_eq!(report["editable"], true, "{name}: {report}");
            assert_preview_disclosure(&report);
            let reply = call(&mut host, approval(&token, 2));
            assert_rhythmic_music(&reply["page"], meter, rows, gp7);
            assert_eq!(read(&mut host, &before), before);
            if stem == "compound-quadruple" {
                assert_approval_replay(
                    &mut host, envelope, &marked, &original, &before, &token, &reply,
                );
            }
        }
    }
}

fn assert_approval_replay(
    host: &mut Host,
    envelope: Envelope,
    marked: &str,
    original: &Value,
    before: &Value,
    token: &Value,
    reply: &Value,
) {
    let page = &reply["page"];
    let event =
        &page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["event"];
    let edited = submit(
        host,
        page,
        3,
        json!({"do":"edit","edits":[{
            "do":"setTremoloBarVibrato","event":event,"vibrato":"slight"
        }]}),
    );
    let replayed = call(host, approval(token, 2));
    assert_eq!(replayed["receipt"], reply["receipt"]);
    assert_eq!(replayed["page"]["score"], edited["score"]);
    assert_eq!(replayed["page"]["canUndo"], true);
    assert_eq!(
        answer(host, &approval(token, 4))["error"]["reason"],
        "importConflict"
    );

    let (new_token, new_report) = upload(
        host,
        before,
        &envelope.named("conflicting-retry"),
        &envelope.write(marked),
        2,
    );
    assert_eq!(new_report["editable"], true);
    assert_eq!(
        answer(host, &approval(&new_token, 2))["error"]["reason"],
        "importConflict"
    );
    call(host, json!({ "call":"importCancel", "token":new_token }));
    assert_eq!(read(host, before), *before);
    let undone = submit(host, before, 21, json!({ "do":"undo" }));
    assert_eq!(undone["score"]["parts"], original["score"]["parts"]);
    assert_eq!(read(host, &edited), edited);
}

#[test]
fn noninteger_ticks_tuplets_and_malformed_dots_do_not_open() {
    let envelope = Envelope::Gp7;
    // The pair of double-dotted 128ths totals exactly 105 ticks, but each
    // individual event needs fractional reader ticks.
    let fractional = rhythmic_source(
        envelope.original(),
        [4, 4],
        [
            CASES[5].2[0],
            &[
                (2, DY),
                (1, value("128th", "hundredTwentyEighth", 2, 0)),
                (1, value("128th", "hundredTwentyEighth", 2, 0)),
                (4, H),
                (0, Q),
                (1, E),
                (3, T),
                (1, T),
                (1, X),
                (1, Y),
            ],
        ],
    );
    let ordinary = rhythmic_source(envelope.original(), [12, 8], DOTTED);
    let tuplets = envelope
        .original()
        .replace(
            "<NoteValue>Quarter</NoteValue>",
            r#"<NoteValue>Quarter</NoteValue><PrimaryTuplet num="3" den="2"/>"#,
        )
        .replace("<Beats>0 1 0 3</Beats>", "<Beats>0 1 1 0 3 1</Beats>")
        .replace("<Beats>2 1 4 1</Beats>", "<Beats>2 1 4 1 1 1</Beats>");
    let malformed = ordinary.replace(r#"count="1""#, r#"count="1" extra="1""#);
    for (label, xml, code, location) in [
        (
            "fractional-ticks",
            fractional,
            "gpVibrato",
            at_beat((1, 1, 1)),
        ),
        ("malformed-dots", malformed, "gpRhythm", at_beat((1, 1, 1))),
        ("quarter-triplets", tuplets, "gpVibrato", at_beat((1, 1, 1))),
    ] {
        if code == "gpVibrato" {
            assert_editable_twin(envelope, &format!("{label}-unmarked"), &unmarked(&xml));
        }
        assert_refusal(envelope, label, &xml, code, location);
    }
}

#[test]
fn incomplete_and_overfilled_bars_and_pickups_remain_review_only() {
    let envelope = Envelope::Gp7;
    let original = envelope.original();
    let partial = original.replace("<Beats>0 1 0 3</Beats>", "<Beats>0 1 3</Beats>");
    let overflow = original.replace("<Beats>0 1 0 3</Beats>", "<Beats>0 1 0 1 3</Beats>");
    let pickup = partial.replace("<MasterTrack>", "<MasterTrack><Anacrusis />");
    for (label, xml, code) in [
        ("partial-bar", partial, "incompleteRhythm"),
        ("overfilled-bar", overflow, "gpBarOverflow"),
        ("pickup", pickup, "gpVibrato"),
    ] {
        let name = envelope.named(label);
        let mut host = Host::default();
        let before = scratch(&mut host);
        let (token, report) = upload(&mut host, &before, &name, &envelope.write(&xml), 1);
        assert!(diagnostic(&report, code).is_some(), "{name}: {report}");
        assert_closed(&mut host, &before, &token, &report, &name);
    }
}

#[test]
fn full_bars_respect_the_128_event_limit() {
    let envelope = Envelope::Gp7;
    let original = envelope
        .original()
        .replace("<Dynamic>P</Dynamic>", "<Dynamic>F</Dynamic>")
        .replace("<Dynamic>MF</Dynamic>", "<Dynamic>F</Dynamic>");
    for count in [128, 129] {
        let short = 2 * count - 192;
        // 30 * short + 60 * (count - short) = 5760 ticks in 12/8.
        let mut rows = vec![(1, Y); short];
        rows[0] = (0, Y);
        rows[1] = (3, Y);
        rows.extend(std::iter::repeat_n((1, X), count - short));
        let second = [(2, DQ), (1, DQ), (4, DQ), (1, DQ)];
        let xml = rhythmic_source(original.clone(), [12, 8], [&rows, &second]);
        let name = envelope.named("event-limit");
        let mut host = Host::default();
        let before = scratch(&mut host);
        let (token, report) = upload(&mut host, &before, &name, &envelope.write(&xml), 1);
        if count == 128 {
            assert_eq!(report["editable"], true, "{report}");
            let reply = call(&mut host, approval(&token, 2));
            let voice = &reply["page"]["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0];
            assert_eq!(voice["cellCount"], 128);
            assert_eq!(voice["hasGap"], false);
        } else {
            let cause = &report["diagnostics"][0];
            assert_eq!(cause["code"], "gpVibrato", "{report}");
            assert_eq!(cause["location"], at_beat((1, 1, 1)), "{report}");
            assert_eq!(cause["reviewOnlyCause"], true, "{report}");
            assert_closed(&mut host, &before, &token, &report, &name);
        }
    }
}
