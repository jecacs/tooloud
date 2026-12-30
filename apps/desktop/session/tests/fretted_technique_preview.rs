use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn ok(reply: Json) -> Json {
    assert!(reply.get("ok").is_some(), "{reply}");
    reply["ok"].clone()
}

fn quarter() -> Json {
    json!({"base":"quarter","dots":0})
}

fn window() -> Json {
    json!({"first":1,"count":4,"voice":1,"step":quarter()})
}

struct Exercise {
    host: Host,
    page: Json,
    operation: u128,
}

impl Exercise {
    fn new() -> Self {
        let mut exercise = Self {
            host: Host::default(),
            page: Json::Null,
            operation: 0,
        };
        exercise.page = ok(exercise.ask(json!({"call":"open","score":"guitar","page":window()})));
        exercise
    }

    fn ask(&mut self, call: Json) -> Json {
        serde_json::from_str(&self.host.answer(&call.to_string())).unwrap()
    }

    fn edit(&mut self, edits: Vec<Json>) {
        self.operation += 1;
        let mut page = window();
        page["staff"] = self.page["staff"].clone();
        page["caret"] = json!({"measure":self.page["score"]["measures"][0]["measure"],"onset":"0"});
        let result = ok(self.ask(json!({
            "call":"submit","page":page,
            "intent":{"session":self.page["score"]["session"],"expected":self.page["score"]["revision"],
                "operation":format!("{:032x}",self.operation),"action":{"do":"edit","edits":edits}}
        })));
        assert_eq!(result["reply"]["result"], "done", "{result}");
        self.page = result["page"].clone();
    }

    fn fret(&self, bar: usize, onset: &str, string: u8, fret: u8, length: Json) -> Json {
        json!({"do":"insertFret","at":{"staff":self.page["staff"],"voice":1,
            "measure":self.page["score"]["measures"][bar - 1]["measure"],"onset":onset},
            "value":length,"stop":{"string":string,"fret":fret}})
    }

    fn cell(&self, bar: usize, onset: &str) -> &Json {
        self.page["score"]["parts"][0]["staves"][0]["bars"][bar - 1]["voices"][0]["cells"]
            .as_array()
            .unwrap()
            .iter()
            .find(|cell| cell["onset"] == onset && cell["kind"] == "notes")
            .unwrap()
    }

    fn note_at_string(&self, bar: usize, onset: &str, string: u8) -> Json {
        self.cell(bar, onset)["notes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|note| note["stop"]["string"] == string)
            .unwrap()
            .clone()
    }

    fn mark(&mut self, note: &Json, kind: &str, enabled: bool) {
        self.edit(vec![json!({"do":"setArticulation","note":note["note"],"articulation":kind,"enabled":enabled})]);
    }

    fn preview_request(&self, rate: u32) -> Json {
        json!({"call":"preview","rate":rate,"session":self.page["score"]["session"],
            "revision":self.page["score"]["revision"]})
    }

    fn preview(&mut self, rate: u32, practice: Option<Json>) -> Json {
        let mut call = self.preview_request(rate);
        if let Some(practice) = practice {
            call["practice"] = practice;
        }
        ok(self.ask(call))
    }

    fn add_at_start(&mut self, string: u8, fret: u8) {
        self.edit(vec![json!({"do":"addFret","event":self.cell(1,"0")["event"],"stop":{"string":string,"fret":fret}})]);
    }
}

fn holds(preview: &Json) -> &[Json] {
    preview["holds"].as_array().unwrap()
}

fn spans(preview: &Json) -> Vec<(u64, u64)> {
    holds(preview)
        .iter()
        .map(|hold| {
            (
                hold["start"].as_u64().unwrap(),
                hold["end"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn natural_and_artificial_use_the_target_and_only_the_harmonic_has_the_marker() {
    for (kind, fret, base, key, touch) in [
        ("naturalHarmonic", 7, 71, 83, 7),
        ("artificialHarmonic", 3, 67, 79, 15),
    ] {
        let mut exercise = Exercise::new();
        exercise.edit(vec![exercise.fret(1, "0", 1, fret, quarter())]);
        exercise.add_at_start(2, fret + 5);
        let note = exercise.note_at_string(1, "0", 1);
        let sibling = exercise.note_at_string(1, "0", 2);
        exercise.mark(&note, kind, true);
        let marked = exercise.note_at_string(1, "0", 1);
        assert_eq!(marked["note"], note["note"]);
        assert_eq!(marked["midi"], base);
        assert_eq!(marked["stop"], note["stop"]);
        assert_eq!(marked["harmonic"], json!({"key":key,"touch":touch}));
        assert_eq!(exercise.note_at_string(1, "0", 2), sibling);
        for (rate, release) in [(44_100, 31_500), (48_000, 34_286)] {
            let scope = json!({"percent":70,"startBar":1,"throughBar":1,"click":"both"});
            let preview = exercise.preview(rate, Some(scope));
            let part = &exercise.page["score"]["parts"][0]["part"];
            assert_eq!(
                preview["holds"],
                json!([
                    {"part":part,"key":key,"velocity":80,"start":0,"end":release,"harmonic":true},
                    {"part":part,"key":base,"velocity":80,"start":0,"end":release}
                ])
            );
            assert_eq!(preview["practice"]["peak"], 2);
        }
        exercise.mark(&note, kind, false);
        assert_eq!(exercise.note_at_string(1, "0", 1), note);
        let ordinary = exercise.preview(48_000, None);
        assert_eq!(holds(&ordinary).len(), 1);
        assert_eq!(ordinary["holds"][0]["key"], base);
        assert!(ordinary["holds"][0].get("harmonic").is_none());
    }
}

#[test]
fn ghost_and_the_plain_equal_key_sibling_keep_their_own_gate_in_both_source_orders() {
    for first in [1, 2] {
        let mut exercise = Exercise::new();
        let fret = |string| if string == 1 { 0 } else { 5 };
        exercise.edit(vec![exercise.fret(1, "0", first, fret(first), quarter())]);
        exercise.add_at_start(3 - first, fret(3 - first));
        let note = exercise.note_at_string(1, "0", 1);
        exercise.mark(&note, "ghost", true);
        for (rate, end) in [(44_100, 22_050), (48_000, 24_000)] {
            let preview = exercise.preview(rate, None);
            let mut velocities: Vec<_> = holds(&preview)
                .iter()
                .map(|hold| {
                    assert_eq!(hold["key"], 64);
                    assert_eq!(hold["start"], 0);
                    assert_eq!(hold["end"], end);
                    assert!(hold.get("dead").is_none() && hold.get("harmonic").is_none());
                    hold["velocity"].as_u64().unwrap()
                })
                .collect();
            velocities.sort_unstable();
            assert_eq!(velocities, [40, 80]);
        }
    }
}

#[test]
fn each_picking_rate_preserves_its_pair_and_rounds_absolute_edges_at_both_rates() {
    for first in [1, 2] {
        let mut exercise = Exercise::new();
        let fret = |string| if string == 1 { 0 } else { 5 };
        exercise.edit(vec![exercise.fret(1, "0", first, fret(first), quarter())]);
        exercise.add_at_start(3 - first, fret(3 - first));
        let note = exercise.note_at_string(1, "0", 1);
        let ordinary = exercise.preview(48_000, None);
        assert_eq!(spans(&ordinary), [(0, 24_000)]);
        for (kind, edges_441, edges_480) in [
            (
                "tremoloEighth",
                &[0, 11025, 22050][..],
                &[0, 12000, 24000][..],
            ),
            (
                "tremoloSixteenth",
                &[0, 5513, 11025, 16538, 22050][..],
                &[0, 6000, 12000, 18000, 24000][..],
            ),
            (
                "tremoloThirtySecond",
                &[0, 2756, 5513, 8269, 11025, 13781, 16538, 19294, 22050][..],
                &[0, 3000, 6000, 9000, 12000, 15000, 18000, 21000, 24000][..],
            ),
        ] {
            exercise.mark(&note, kind, true);
            for (rate, edges) in [(44_100, edges_441), (48_000, edges_480)] {
                let preview = exercise.preview(rate, None);
                assert!(
                    holds(&preview)
                        .iter()
                        .all(|hold| hold["key"] == 64 && hold["velocity"] == 80)
                );
                let all = spans(&preview);
                let release = *edges.last().unwrap();
                assert_eq!(all.iter().filter(|&&span| span == (0, release)).count(), 1);
                assert_eq!(
                    all.into_iter()
                        .filter(|&span| span != (0, release))
                        .collect::<Vec<_>>(),
                    edges.windows(2).map(|p| (p[0], p[1])).collect::<Vec<_>>()
                );
                if rate == 48_000 {
                    assert_eq!(preview["cursor"], ordinary["cursor"]);
                    assert_eq!(preview["context"], ordinary["context"]);
                    assert_eq!(preview["bars"], ordinary["bars"]);
                }
            }
            exercise.mark(&note, kind, false);
        }
    }
}

#[test]
fn triplet_keeps_the_final_short_stroke_and_half_speed_uses_the_same_quarter_offsets() {
    let mut exercise = Exercise::new();
    let value = json!({"base":"eighth","dots":0,"tuplet":{"actual":3,"normal":2}});
    exercise.edit(vec![exercise.fret(1, "0", 1, 0, value)]);
    let note = exercise.note_at_string(1, "0", 1);
    exercise.mark(&note, "tremoloSixteenth", true);
    for (rate, original, half_speed) in [
        (44_100, [0, 5_513, 7_350], [0, 11_025, 14_700]),
        (48_000, [0, 6_000, 8_000], [0, 12_000, 16_000]),
    ] {
        for (scope, edges) in [
            (None, original),
            (
                Some(json!({"percent":50,"startBar":1,"throughBar":1})),
                half_speed,
            ),
        ] {
            let preview = exercise.preview(rate, scope);
            assert_eq!(
                spans(&preview),
                [(edges[0], edges[1]), (edges[1], edges[2])]
            );
        }
    }
}

#[test]
fn picking_precedes_the_correct_later_slide_and_keeps_loop_phase_rows_on_both_repeated_forms() {
    for (section, bars, visits) in [
        (
            json!({"kind":"counted","start":1,"end":2,"times":2}),
            vec![1, 2, 1, 2, 3, 4, 5, 6, 7, 8],
            [0, 2],
        ),
        (
            json!({"kind":"alternate","start":1,"first":2,"second":3,"last":3}),
            vec![1, 2, 1, 3, 4, 5, 6, 7, 8],
            [0, 2],
        ),
    ] {
        let mut exercise = Exercise::new();
        exercise.edit(vec![
            exercise.fret(1, "0", 1, 0, quarter()),
            exercise.fret(1, "1", 1, 3, quarter()),
            exercise.fret(1, "2", 1, 5, quarter()),
        ]);
        exercise.add_at_start(2, 5);
        let from = exercise.note_at_string(1, "1", 1);
        let to = exercise.note_at_string(1, "2", 1);
        exercise.edit(vec![
            json!({"do":"setTransition","from":from["note"],"to":to["note"],"kind":"shiftSlide"}),
        ]);
        exercise.edit(vec![json!({"do":"setRepeatSection","staff":exercise.page["staff"],
            "at":{"number":1,"measure":exercise.page["score"]["measures"][0]["measure"]},"section":section})]);
        let control = exercise.preview(
            48_000,
            Some(json!({"percent":70,"startBar":1,"throughBar":1,"click":"both"})),
        );
        let picked = exercise.note_at_string(1, "0", 1);
        exercise.mark(&picked, "tremoloSixteenth", true);
        let scope = json!({"percent":70,"startBar":1,"throughBar":1,"click":"both"});
        let preview = exercise.preview(48_000, Some(scope));
        assert_eq!(
            preview["bars"]
                .as_array()
                .unwrap()
                .iter()
                .map(|bar| bar["number"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            bars
        );
        assert_eq!(preview["practice"]["mode"], "fractional");
        assert_eq!(preview["practice"]["peak"], 2);
        let phase = preview["practice"]["phase"]["holds"].as_array().unwrap();
        assert_eq!(phase.len(), 14);
        let first = &phase[..7];
        // 6,000 frames at 100%, scaled by 10/7. The loop fractions include the rounding bias.
        assert_eq!(
            first,
            &[
                json!([3, 6]),
                json!([3, 1]),
                json!([6, 2]),
                json!([2, 5]),
                json!([5, 1]),
                json!([1, 6]),
                json!([6, 4])
            ]
        );
        assert!(phase[7..].iter().all(|row| row == &json!([0, 0])));
        for (pass, bar) in visits.into_iter().enumerate() {
            let first_hold = 7 * pass;
            assert_eq!(
                preview["holds"][first_hold + 5]["transition"],
                json!({"kind":"shiftSlide","to":first_hold + 6})
            );
            let offset = 16 * bar;
            let round = |quarter_steps: u64| (120_000 * (offset + quarter_steps) + 7) / 14;
            let expected = [
                (round(0), round(1)),
                (round(0), round(4)),
                (round(1), round(2)),
                (round(2), round(3)),
                (round(3), round(4)),
                (round(4), round(8)),
                (round(8), round(12)),
            ];
            assert_eq!(&spans(&preview)[first_hold..first_hold + 7], &expected);
        }
        assert_eq!(preview["cursor"], control["cursor"]);
        assert_eq!(preview["practice"]["beats"], control["practice"]["beats"]);
        assert_eq!(
            preview["practice"]["phase"]["beats"],
            control["practice"]["phase"]["beats"]
        );
        assert_eq!(
            preview["practice"]["phase"]["cursor"],
            control["practice"]["phase"]["cursor"]
        );
    }
}

#[test]
fn harmonic_is_reply_only_and_practice_stays_a_closed_request() {
    let mut exercise = Exercise::new();
    exercise.edit(vec![exercise.fret(1, "0", 1, 7, quarter())]);
    let note = exercise.note_at_string(1, "0", 1);
    exercise.mark(&note, "naturalHarmonic", true);
    for value in [Json::Null, json!(true), json!(false), json!({"key":83})] {
        let mut call = exercise.preview_request(48_000);
        call["harmonic"] = value.clone();
        assert!(exercise.ask(call).get("error").is_some());
        let mut call = exercise.preview_request(48_000);
        call["practice"] = json!({"percent":100,"startBar":1,"throughBar":1,"harmonic":value});
        assert!(exercise.ask(call).get("error").is_some());
    }
}
