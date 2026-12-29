use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn answer(host: &mut Host, call: &Json) -> Json {
    serde_json::from_str(&host.answer(&call.to_string())).unwrap()
}

fn ok(host: &mut Host, call: &Json) -> Json {
    let answer = answer(host, call);
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn window() -> Json {
    json!({"first":1,"count":4,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn duo(host: &mut Host) -> Json {
    ok(
        host,
        &json!({"call":"open","score":"guitarDuo","page":window()}),
    )
}

fn request(page: &Json, rate: u32, practice: Json) -> Json {
    json!({
        "call":"preview","session":page["score"]["session"],
        "revision":page["score"]["revision"],"rate":rate,"practice":practice
    })
}

#[test]
fn duo_at_fifty_percent_scales_bar_and_reattack_at_both_rates() {
    let mut host = Host::default();
    let page = duo(&mut host);
    let mut observed = Vec::new();
    for rate in [44_100, 48_000] {
        let plan = ok(
            &mut host,
            &request(
                &page,
                rate,
                json!({"percent":50,"startBar":1,"throughBar":1}),
            ),
        );
        assert_eq!(plan["session"], page["score"]["session"]);
        assert_eq!(plan["revision"], page["score"]["revision"]);
        assert_eq!(plan["rate"], rate);
        observed.push((
            plan["bars"][0]["end"].as_u64().unwrap(),
            plan["holds"][2]["start"].as_u64().unwrap(),
            plan.get("practice").cloned(),
        ));
    }
    assert_eq!(
        observed,
        [
            (
                176_400,
                44_100,
                Some(json!({
                    "percent":50,"startBar":1,"throughBar":1,"first":0,"last":0,"peak":2,
                    "mode":"integral"
                }))
            ),
            (
                192_000,
                48_000,
                Some(json!({
                    "percent":50,"startBar":1,"throughBar":1,"first":0,"last":0,"peak":2,
                    "mode":"integral"
                }))
            ),
        ]
    );
}

#[test]
fn accepts_all_presets_with_exact_odd_rate_rounding() {
    let mut host = Host::default();
    let page = duo(&mut host);
    for (rate, expected) in [
        (
            44_101,
            [
                (25, 352_808, 88_202, false),
                (50, 176_404, 44_101, false),
                (60, 147_003, 36_751, true),
                (70, 126_003, 31_501, true),
                (80, 110_253, 27_563, true),
                (90, 98_002, 24_501, true),
                (100, 88_202, 22_051, false),
            ],
        ),
        (
            48_000,
            [
                (25, 384_000, 96_000, false),
                (50, 192_000, 48_000, false),
                (60, 160_000, 40_000, false),
                (70, 137_143, 34_286, true),
                (80, 120_000, 30_000, false),
                (90, 106_667, 26_667, true),
                (100, 96_000, 24_000, false),
            ],
        ),
    ] {
        for (percent, bar, reattack, fractional) in expected {
            let plan = ok(
                &mut host,
                &request(
                    &page,
                    rate,
                    json!({"startBar":1,"throughBar":1,"percent":percent}),
                ),
            );
            let practice = &plan["practice"];
            assert_eq!(practice["percent"], percent);
            assert_eq!(
                practice["mode"],
                if fractional { "fractional" } else { "integral" }
            );
            assert_eq!(practice.get("phase").is_some(), fractional);
            assert_eq!(plan["bars"][0]["end"], bar);
            assert_eq!(plan["holds"][2]["start"], reattack);
        }
    }
}

#[test]
fn malformed_scope_and_stale_identity_never_produce_a_plan() {
    let mut host = Host::default();
    let page = duo(&mut host);
    for practice in [
        Json::Null,
        json!([]),
        json!([50, 1, 1]),
        json!("50"),
        json!({}),
        json!({"startBar":1,"throughBar":1}),
        json!({"percent":50,"throughBar":1}),
        json!({"percent":50,"startBar":1}),
        json!({"percent":50,"startBar":1,"throughBar":1,"phase":{}}),
        json!({"percent":50,"startBar":1,"throughBar":false}),
        json!({"percent":50.5,"startBar":1,"throughBar":1}),
        json!({"percent":50,"startBar":"1","throughBar":1}),
    ] {
        let reply = answer(&mut host, &request(&page, 44_100, practice));
        assert_eq!(reply["error"]["reason"], "badCall", "{reply}");
        assert!(reply.get("ok").is_none());
    }
    for practice in [
        json!({"percent":99,"startBar":1,"throughBar":1}),
        json!({"percent":50,"startBar":0,"throughBar":1}),
        json!({"percent":50,"startBar":1,"throughBar":65_537}),
    ] {
        let reply = answer(&mut host, &request(&page, 44_100, practice));
        assert_eq!(reply["error"]["reason"], "previewPractice", "{reply}");
        assert!(reply.get("ok").is_none());
    }
    let valid = json!({"percent":50,"startBar":1,"throughBar":null});
    let mut stale = request(&page, 44_100, valid.clone());
    stale["revision"] = json!("9999");
    assert_eq!(
        answer(&mut host, &stale)["error"]["reason"],
        "staleRevision"
    );
    stale["revision"] = page["score"]["revision"].clone();
    stale["session"] = json!("s999");
    assert_eq!(
        answer(&mut host, &stale)["error"]["reason"],
        "closedSession"
    );
    assert_eq!(
        answer(&mut host, &request(&page, 31_999, valid.clone()))["error"]["reason"],
        "previewRate"
    );
    let one_shot = ok(&mut host, &request(&page, 44_100, valid));
    assert_eq!(one_shot["practice"]["throughBar"], Json::Null);
    assert_eq!(one_shot["practice"]["mode"], "integral");
    assert_eq!(
        one_shot["practice"]["last"].as_u64().unwrap() as usize + 1,
        one_shot["bars"].as_array().unwrap().len()
    );
}

#[cfg(unix)]
#[test]
fn preparing_practice_keeps_the_saved_version_and_edit_stack() {
    use librecompose_project_io::Writer;
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct Library(PathBuf);
    impl Drop for Library {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    let path = std::env::temp_dir().join(format!("too-loud-practice-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
    let library = Library(path);
    let mut host = Host::default().with_preview_library(library.0.clone());
    let opened = ok(
        &mut host,
        &json!({
            "call":"open","score":"guitarDuo","page":window(),
            "documentOperation":"00000000000000000000000000000001"
        }),
    );
    let note =
        &opened["score"]["parts"][1]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"][0];
    let edit = ok(
        &mut host,
        &json!({
            "call":"submit","page":window(),
            "intent":{"session":opened["score"]["session"],"expected":opened["score"]["revision"],
                "operation":"00000000000000000000000000000002",
                "action":{"do":"edit","edits":[{"do":"setArticulation","note":note["note"],
                    "articulation":"dead","enabled":true}]}}
        }),
    );
    assert_eq!(edit["reply"]["result"], "done");
    let page = &edit["page"];
    let saved = ok(
        &mut host,
        &json!({
            "call":"project","action":"save","session":page["score"]["session"],"revision":page["score"]["revision"],
            "operation":"00000000000000000000000000000003"
        }),
    );
    assert_eq!(saved["kind"], "saved");
    let read = json!({"call":"read","session":page["score"]["session"],"page":window()});
    let before = ok(&mut host, &read);
    assert_eq!(before["canUndo"], true);
    assert_eq!(before["canRedo"], false);
    assert_eq!(before["project"]["dirty"], false);

    let plan = ok(
        &mut host,
        &request(
            &before,
            44_101,
            json!({"percent":70,"startBar":1,"throughBar":1}),
        ),
    );
    assert_eq!(plan["practice"]["mode"], "fractional");
    let (dead_index, dead) = plan["holds"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .find(|(_, hold)| hold.get("dead").is_some())
        .unwrap();
    assert_eq!(dead["start"], 0);
    assert_eq!(dead["end"], 2_646);
    assert_eq!(
        plan["practice"]["phase"]["holds"][dead_index],
        json!([3, 3])
    );
    assert_eq!(ok(&mut host, &read), before);
    drop(host);

    let id = saved["project"]["id"].as_str().unwrap();
    let writer = Writer::open(library.0.join(id)).unwrap();
    let version = writer.current_version().unwrap();
    let hexadecimal: String = version
        .to_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(saved["version"], hexadecimal);
    assert_eq!(writer.versions(None, 2).unwrap(), [version]);
    assert!(writer.recovery_offer().is_none());
}

#[test]
fn duo_click_modes_at_both_rates_preserve_the_score_clock() {
    let mut host = Host::default();
    let page = duo(&mut host);
    let mut controls = Vec::new();
    for rate in [44_100, 48_000] {
        let scoped = request(
            &page,
            rate,
            json!({"percent":100,"startBar":1,"throughBar":1}),
        );
        let mut legacy = scoped.clone();
        legacy.as_object_mut().unwrap().remove("practice");
        let legacy = host.answer(&legacy.to_string());
        let scoped = host.answer(&scoped.to_string());
        controls.push((legacy, scoped));
    }
    if let Some(path) = std::env::var_os("TOO_LOUD_PRACTICE_NO_CLICK_DTO") {
        std::fs::write(path, serde_json::to_vec(&controls).unwrap()).unwrap();
    }
    for (legacy, scoped) in controls {
        let legacy: Json = serde_json::from_str(&legacy).unwrap();
        let scoped: Json = serde_json::from_str(&scoped).unwrap();
        assert!(legacy["ok"].is_object(), "{legacy}");
        assert!(legacy["ok"].get("practice").is_none());
        assert_eq!(
            scoped["ok"]["practice"],
            json!({"percent":100,"startBar":1,"throughBar":1,"first":0,"last":0,"peak":2,
                "mode":"integral"})
        );
    }

    for (rate, percent, row, end) in [
        (44_100, 100, [0, 22_050, 44_100, 66_150], 88_200),
        (44_100, 50, [0, 44_100, 88_200, 132_300], 176_400),
        (48_000, 100, [0, 24_000, 48_000, 72_000], 96_000),
        (48_000, 50, [0, 48_000, 96_000, 144_000], 192_000),
    ] {
        for click in ["both", "countIn", "metronome"] {
            let plan = ok(
                &mut host,
                &request(
                    &page,
                    rate,
                    json!({"percent":percent,"startBar":1,"throughBar":1,"click":click}),
                ),
            );
            assert_eq!(plan["rate"], rate);
            assert_eq!(plan["bars"][0]["end"], end);
            assert_eq!(plan["holds"][0]["start"], 0);
            assert_eq!(plan["holds"][1]["start"], 0);
            assert_eq!(plan["holds"][2]["start"], row[1]);
            assert_eq!(
                plan["practice"],
                json!({"percent":percent,"startBar":1,"throughBar":1,"first":0,"last":0,
                    "peak":2,"mode":"integral","click":click,"beats":[row]})
            );
        }
    }
}

#[cfg(target_os = "linux")]
fn import_guitar(host: &mut Host, xml: &str) -> Json {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::{
        thread,
        time::{Duration, Instant},
    };

    let page = ok(
        host,
        &json!({
            "call":"open","score":"guitar","page":window(),
            "documentOperation":"00000000000000000000000000000001"
        }),
    );
    let started = ok(
        host,
        &json!({
            "call":"importStart","session":page["score"]["session"],"revision":page["score"]["revision"],
            "name":"guitar.musicxml","generation":"1","size":xml.len()
        }),
    );
    let token = &started["token"];
    ok(
        host,
        &json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(xml)}),
    );
    ok(host, &json!({"call":"importFinish","token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    while ok(host, &json!({"call":"importStatus","token":token}))["state"] != "review" {
        assert!(
            Instant::now() < deadline,
            "The exercise did not reach review."
        );
        thread::sleep(Duration::from_millis(10));
    }
    ok(
        host,
        &json!({
            "call":"importAccept","token":token,"operation":"00000000000000000000000000000002"
        }),
    )["page"]
        .clone()
}

#[cfg(target_os = "linux")]
#[test]
fn an_imported_three_four_bar_counts_three_beats_and_keeps_its_plain_reply() {
    imported_clicks(
        (3, 4),
        [
            (44_100, 100, &[0, 22_050, 44_100], 66_150),
            (44_100, 50, &[0, 44_100, 88_200], 132_300),
            (48_000, 100, &[0, 24_000, 48_000], 72_000),
            (48_000, 50, &[0, 48_000, 96_000], 144_000),
        ],
    );
}

#[cfg(target_os = "linux")]
#[test]
fn an_imported_two_four_bar_counts_two_beats_and_keeps_its_plain_reply() {
    imported_clicks(
        (2, 4),
        [
            (44_100, 100, &[0, 22_050], 44_100),
            (44_100, 50, &[0, 44_100], 88_200),
            (48_000, 100, &[0, 24_000], 48_000),
            (48_000, 50, &[0, 48_000], 96_000),
        ],
    );
}

#[cfg(target_os = "linux")]
#[test]
fn an_imported_six_eight_bar_counts_two_dotted_quarters_and_keeps_its_plain_reply() {
    imported_clicks(
        (6, 8),
        [
            (44_100, 100, &[0, 33_075], 66_150),
            (44_100, 50, &[0, 66_150], 132_300),
            (48_000, 100, &[0, 36_000], 72_000),
            (48_000, 50, &[0, 72_000], 144_000),
        ],
    );
}

#[cfg(target_os = "linux")]
#[test]
fn an_imported_nine_eight_bar_counts_three_dotted_quarters() {
    imported_clicks(
        (9, 8),
        [
            (44_100, 100, &[0, 33_075, 66_150], 99_225),
            (44_100, 50, &[0, 66_150, 132_300], 198_450),
            (48_000, 100, &[0, 36_000, 72_000], 108_000),
            (48_000, 50, &[0, 72_000, 144_000], 216_000),
        ],
    );
}

#[cfg(target_os = "linux")]
#[test]
fn an_imported_twelve_eight_bar_keeps_the_legacy_four_pulse_wire() {
    imported_clicks(
        (12, 8),
        [
            (44_100, 100, &[0, 33_075, 66_150, 99_225], 132_300),
            (44_100, 50, &[0, 66_150, 132_300, 198_450], 264_600),
            (48_000, 100, &[0, 36_000, 72_000, 108_000], 144_000),
            (48_000, 50, &[0, 72_000, 144_000, 216_000], 288_000),
        ],
    );
}

#[cfg(target_os = "linux")]
fn eighth_note_exercise(bars: &[(usize, bool)]) -> String {
    let original = include_str!("../../../../tests/fixtures/import/guitar.musicxml");
    let (header, first_bar) = original.split_once("<measure number=\"1\">").unwrap();
    let (attributes, notes) = first_bar.split_once("</attributes>").unwrap();
    let (_, after_measure) = notes.split_once("</measure>").unwrap();
    let (attack, rest) = notes.split_once("</note>").unwrap();
    let attack = format!(
        "{}</note>",
        attack.replace("<type>quarter</type>", "<type>eighth</type>")
    );
    let rest = rest
        .trim()
        .lines()
        .next()
        .unwrap()
        .replace("<type>quarter</type>", "<type>eighth</type>");
    let mut xml = header.to_owned();
    for (index, &(beats, silent)) in bars.iter().enumerate() {
        let meter = format!("<time><beats>{beats}</beats><beat-type>8</beat-type></time>");
        let attributes = if index == 0 {
            attributes
                .replace("<divisions>1</divisions>", "<divisions>2</divisions>")
                .replace(
                    "<time><beats>4</beats><beat-type>4</beat-type></time>",
                    &meter,
                )
                + "</attributes>"
        } else {
            format!("<attributes>{meter}</attributes>")
        };
        let number = index + 1;
        xml += &format!("<measure number=\"{number}\">{attributes}");
        if !silent {
            xml += &attack;
        }
        xml += &rest.repeat(beats - usize::from(!silent));
        xml += "</measure>";
    }
    xml + after_measure
}

#[cfg(target_os = "linux")]
fn metered_exercise((beats, unit): (usize, usize)) -> String {
    if unit == 8 {
        return eighth_note_exercise(&[(beats, false)]);
    }
    let rest = "<note><rest/><duration>1</duration><voice>1</voice><type>quarter</type></note>";
    let original = include_str!("../../../../tests/fixtures/import/guitar.musicxml");
    let removed = 4 - beats * 4 / unit;
    let xml = original
        .replacen("<beats>4</beats>", &format!("<beats>{beats}</beats>"), 1)
        .replacen(
            "<beat-type>4</beat-type>",
            &format!("<beat-type>{unit}</beat-type>"),
            1,
        )
        .replacen(rest, "", removed);
    assert_eq!(xml.len(), original.len() - removed * rest.len());
    xml
}

#[cfg(target_os = "linux")]
fn imported_clicks(meter: (usize, usize), examples: [(u32, u8, &[u32], u32); 4]) {
    let xml = metered_exercise(meter);
    let mut host = Host::default();
    let page = import_guitar(&mut host, &xml);

    for (rate, percent, row, end) in examples {
        for through in [Json::Null, json!(1)] {
            let scope = json!({"percent":percent,"startBar":1,"throughBar":through});
            let plain = ok(&mut host, &request(&page, rate, scope.clone()));
            assert_eq!(plain["bars"], json!([{"number":1,"start":0,"end":end}]));
            assert_eq!(plain["holds"].as_array().unwrap().len(), 1);
            assert_eq!(plain["holds"][0]["start"], 0);
            assert_eq!(
                plain["context"][0]["meter"],
                json!({"beats":meter.0,"unit":meter.1})
            );
            assert_eq!(
                plain["practice"],
                json!({"percent":percent,"startBar":1,"throughBar":through,"first":0,"last":0,"peak":1,
                    "mode":"integral"})
            );
            for click in ["both", "countIn", "metronome"] {
                let mut scope = scope.clone();
                scope["click"] = json!(click);
                let mut clicked = ok(&mut host, &request(&page, rate, scope));
                let mut expected = json!({"percent":percent,"startBar":1,"throughBar":through,
                    "first":0,"last":0,"peak":1,"mode":"integral","click":click,"beats":[row]});
                if row.len() != 4 {
                    expected["beatCounts"] = json!([row.len()]);
                }
                assert_eq!(clicked["practice"], expected);
                let receipt = clicked["practice"].as_object_mut().unwrap();
                for field in ["click", "beats", "beatCounts"] {
                    receipt.remove(field);
                }
                assert_eq!(clicked, plain, "{click} changes the score");
            }
        }
    }

    // Even the counts of this very score are refused in a request.
    let valid = request(
        &page,
        48_000,
        json!({"percent":100,"startBar":1,"throughBar":1,"click":"both"}),
    );
    let counted = ok(&mut host, &valid);
    let mut echoed = valid.clone();
    echoed["beatCounts"] = json!([examples[0].2.len()]);
    assert_eq!(answer(&mut host, &echoed)["error"]["reason"], "badCall");
    assert_eq!(ok(&mut host, &valid), counted);
}

#[cfg(target_os = "linux")]
#[test]
fn fractional_nine_and_twelve_eight_use_the_exact_loop_clock_through_pass_one_hundred() {
    // At 44101 Hz and 84 QPM a dotted quarter lasts exactly 661515/14 frames.
    let at = |pulse| (pulse * 661_515 + 7) / 14;
    for (meter, pulses, counts, row) in [
        (9, 3_u64, Some(json!([3])), json!([0, 47_251, 94_502])),
        (12, 4, None, json!([0, 47_251, 94_502, 141_753])),
    ] {
        let mut host = Host::default();
        let page = import_guitar(&mut host, &eighth_note_exercise(&[(meter, false)]));
        for click in ["countIn", "metronome", "both"] {
            let reply = ok(
                &mut host,
                &request(
                    &page,
                    44_101,
                    json!({"percent":70,"startBar":1,"throughBar":1,"click":click}),
                ),
            );
            let practice = &reply["practice"];
            let phase = &practice["phase"];
            assert_eq!(practice["mode"], "fractional");
            assert_eq!(practice["beats"][0], row);
            assert_eq!(practice.get("beatCounts"), counts.as_ref());
            assert_eq!(reply["bars"][0]["end"], at(pulses));
            let whole = phase["whole"].as_u64().unwrap();
            let increment = phase["increment"].as_u64().unwrap();
            let denominator = phase["denominator"].as_u64().unwrap();
            let frame = |first, token: &Json, pass| {
                first + pass * whole + (token.as_u64().unwrap() + pass * increment) / denominator
            };
            if click == "countIn" {
                assert!(phase.get("beats").is_none());
                continue;
            }
            for pass in 0..=100 {
                for (pulse, first) in row.as_array().unwrap().iter().enumerate() {
                    assert_eq!(
                        frame(first.as_u64().unwrap(), &phase["beats"][0][pulse], pass),
                        at(pulses * pass + pulse as u64)
                    );
                }
                // The exclusive last edge is exactly the first pulse of the next pass.
                assert_eq!(
                    frame(at(pulses), &phase["bars"][1], pass),
                    at(pulses * (pass + 1))
                );
                assert_eq!(
                    frame(0, &phase["beats"][0][0], pass + 1),
                    at(pulses * (pass + 1))
                );
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn imported_compound_bars_click_through_silence_and_refuse_a_later_five_eight() {
    let mut host = Host::default();
    let xml = eighth_note_exercise(&[(6, false), (9, true), (12, false), (5, false)]);
    let page = import_guitar(&mut host, &xml);
    let preview = |start, through, click| {
        request(
            &page,
            48_000,
            json!({"percent":50,"startBar":start,"throughBar":through,"click":click}),
        )
    };
    let rows = [
        json!([0, 72_000]),
        json!([144_000, 216_000, 288_000]),
        json!([360_000, 432_000, 504_000, 576_000]),
    ];
    for (start, counts) in [
        (1, Some(json!([2, 3, 4]))),
        (2, Some(json!([3, 4]))),
        (3, None),
    ] {
        let reply = ok(&mut host, &preview(start, 3, "both"));
        let practice = &reply["practice"];
        assert_eq!(practice["first"], start - 1);
        assert_eq!(practice["last"], 2);
        assert_eq!(practice["beats"], json!(&rows[start - 1..]));
        assert_eq!(practice.get("beatCounts"), counts.as_ref());
        assert_eq!(reply["holds"][1]["start"], 360_000);
        assert_eq!(reply["bars"][2]["end"], 648_000);
    }
    let reply = ok(&mut host, &preview(2, 4, "countIn"));
    assert_eq!(reply["practice"]["beats"], json!([rows[1]]));
    assert_eq!(reply["practice"]["beatCounts"], json!([3]));
    for click in ["metronome", "both"] {
        assert_eq!(
            answer(&mut host, &preview(2, 4, click))["error"],
            json!({
                "reason":"previewClickMeter",
                "message":"Bar 4 needs an explicit, full 2/4, 3/4, 4/4, 6/8, 9/8 or 12/8 measure for practice clicks. Choose another start or range."
            })
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn fractional_six_eight_projects_each_pulse_through_pass_one_hundred() {
    let mut host = Host::default();
    let page = import_guitar(&mut host, &metered_exercise((6, 8)));
    let mut scope = json!({"percent":70,"startBar":1,"throughBar":1});
    for click in ["countIn", "metronome", "both"] {
        scope["click"] = json!(click);
        let reply = ok(&mut host, &request(&page, 44_101, scope.clone()));
        let practice = &reply["practice"];
        assert_eq!(practice["mode"], "fractional");
        assert_eq!(reply["bars"][0]["end"], 94_502);
        assert_eq!(practice["beats"], json!([[0, 47_251]]));
        assert_eq!(practice["beatCounts"], json!([2]));
        let phase = &practice["phase"];
        assert_eq!(phase["whole"], 94_502);
        assert_eq!(phase["increment"], 1);
        assert_eq!(phase["denominator"], 7);
        assert_eq!(phase["bars"], json!([3, 4]));
        if click == "countIn" {
            assert!(phase.get("beats").is_none());
            continue;
        }
        for pass in 0..=100 {
            for (pulse, first) in [0, 47_251].into_iter().enumerate() {
                let token = phase["beats"][0][pulse].as_u64().unwrap();
                // A dotted quarter at performed 84 QPM lasts 661,515/14 frames.
                let expected = ((2 * pass + pulse as u64) * 661_515 + 7) / 14;
                assert_eq!(first + pass * 94_502 + (token + pass) / 7, expected);
            }
        }
    }
}

#[test]
fn reserved_click_fields_are_strict_in_direct_requests_and_the_host() {
    use librecompose_desktop_session::PreviewCall;

    let mut host = Host::default();
    let page = duo(&mut host);
    let practice = json!({"percent":100,"startBar":1,"throughBar":null,"click":"both"});
    let valid = request(&page, 48_000, practice);
    let refuse = |host: &mut Host, call: &Json| {
        assert!(
            serde_json::from_value::<PreviewCall>(call.clone()).is_err(),
            "{call}"
        );
        let reply = answer(host, call);
        assert_eq!(reply["error"]["reason"], "badCall", "{reply}");
    };
    for click in [
        Json::Null,
        json!({"both":null}),
        json!(["both"]),
        json!(true),
        json!(3),
        json!("unknown"),
    ] {
        let mut call = valid.clone();
        call["practice"]["click"] = click;
        refuse(&mut host, &call);
    }
    for key in ["click", "beats"] {
        for value in [Json::Null, json!(["both"]), json!("both")] {
            let mut call = valid.clone();
            call[key] = value;
            refuse(&mut host, &call);
            call.as_object_mut().unwrap().remove("practice");
            refuse(&mut host, &call);
        }
    }
    for (key, value) in [
        ("beats", Json::Null),
        ("beatCounts", Json::Null),
        ("beatCounts", json!([3])),
    ] {
        let mut call = valid.clone();
        call["practice"][key] = value;
        refuse(&mut host, &call);
    }
    let mut call = valid;
    call["legacyExtra"] = json!({"ignored":true});
    assert!(serde_json::from_value::<PreviewCall>(call.clone()).is_ok());
    let plan = ok(&mut host, &call);
    let last = plan["bars"].as_array().unwrap().len() - 1;
    assert_eq!(plan["practice"]["throughBar"], Json::Null);
    assert_eq!(plan["practice"]["last"], last);
    assert_eq!(
        plan["practice"]["beats"][0],
        json!([0, 24_000, 48_000, 72_000])
    );
    assert_eq!(
        plan["practice"]["beats"].as_array().unwrap().len(),
        last + 1
    );
    assert!(plan["practice"].get("phase").is_none());
}

#[test]
fn reserved_root_fields_are_refused_with_and_without_practice() {
    use librecompose_desktop_session::PreviewCall;

    let mut host = Host::default();
    let page = duo(&mut host);
    let read = json!({"call":"read","session":page["score"]["session"],"page":window()});
    let scope = json!({"percent":100,"startBar":1,"throughBar":1});
    let scoped = request(&page, 48_000, scope);
    let mut linear = scoped.clone();
    linear.as_object_mut().unwrap().remove("practice");
    let mut both = scoped.clone();
    both["practice"]["click"] = json!("both");

    for valid in [linear, scoped, both] {
        let plan = ok(&mut host, &valid);
        for (key, message) in [
            ("click", "Preview click data belongs inside practice."),
            ("beats", "Preview click data belongs inside practice."),
            ("beatCounts", "Preview beat counts appear only in replies."),
        ] {
            for value in [Json::Null, json!([]), json!([3]), json!([4]), json!(3)] {
                let mut call = valid.clone();
                call[key] = value;
                let error = serde_json::from_value::<PreviewCall>(call.clone()).unwrap_err();
                assert_eq!(error.to_string(), message, "{call}");
                assert_eq!(
                    answer(&mut host, &call),
                    json!({"error":{"reason":"badCall","message":message}}),
                    "{call}"
                );
                assert_eq!(ok(&mut host, &read), page);
                assert_eq!(ok(&mut host, &valid), plan);
            }
        }
    }
}
