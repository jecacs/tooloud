use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn quarter() -> Json {
    json!({"base":"quarter","dots":0})
}

struct Exercise {
    host: Host,
    page: Json,
    operation: u128,
}

fn accepted(reply: Json) -> Json {
    assert!(reply.get("ok").is_some(), "{reply}");
    reply["ok"].clone()
}

fn window() -> Json {
    json!({"first":1,"count":8,"voice":1,"step":quarter()})
}

impl Exercise {
    fn new() -> Self {
        let mut exercise = Self {
            host: Host::default(),
            page: Json::Null,
            operation: 0,
        };
        exercise.page = accepted(exercise.ask(json!({
            "call":"open","score":"guitar","page":window()
        })));
        exercise
    }

    fn ask(&mut self, call: Json) -> Json {
        serde_json::from_str(&self.host.answer(&call.to_string())).unwrap()
    }

    fn at(&self, number: usize) -> Json {
        json!({"number":number,"measure":self.page["score"]["measures"][number - 1]["measure"]})
    }

    fn action(&mut self, anchor: usize, action: Json) {
        self.action_in(anchor, action, window());
    }

    fn action_in(&mut self, anchor: usize, action: Json, mut request: Json) {
        self.operation += 1;
        request["staff"] = self.page["staff"].clone();
        request["caret"] = json!({"measure":self.at(anchor)["measure"],"onset":"0"});
        let reply = accepted(self.ask(json!({
            "call":"submit","page":request,
            "intent":{"session":self.page["score"]["session"],"expected":self.page["score"]["revision"],
                "operation":format!("{:032x}",self.operation),"action":action}
        })));
        assert_eq!(reply["reply"]["result"], "done", "{}", reply["reply"]);
        self.page = reply["page"].clone();
    }

    fn edit(&mut self, anchor: usize, edits: Vec<Json>) {
        self.action(anchor, json!({"do":"edit","edits":edits}));
    }

    fn repeat(&mut self, anchor: usize, section: Json) {
        self.edit(
            anchor,
            vec![json!({"do":"setRepeatSection","staff":self.page["staff"],
                "at":self.at(anchor),"section":section})],
        );
    }

    fn fret(&self, bar: usize, onset: &str, fret: u8) -> Json {
        json!({"do":"insertFret","at":{"staff":self.page["staff"],"voice":1,
            "measure":self.at(bar)["measure"],"onset":onset},
            "value":quarter(),"stop":{"string":1,"fret":fret}})
    }

    fn cell(&self, number: usize, onset: &str) -> &Json {
        cell(&self.page, number - 1, onset)
    }

    fn note(&self, number: usize, onset: &str) -> Json {
        self.cell(number, onset)["notes"][0]["note"].clone()
    }

    fn preview(&mut self, rate: u32, practice: Option<Json>) -> Json {
        let mut call = json!({"call":"preview","rate":rate,"session":self.page["score"]["session"],
            "revision":self.page["score"]["revision"]});
        if let Some(practice) = practice {
            call["practice"] = practice;
        }
        self.ask(call)
    }

    fn read(&mut self, request: Json) -> Json {
        accepted(
            self.ask(json!({"call":"read","session":self.page["score"]["session"],"page":request})),
        )
    }
}

fn cell<'a>(page: &'a Json, index: usize, onset: &str) -> &'a Json {
    page["score"]["parts"][0]["staves"][0]["bars"][index]["voices"][0]["cells"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["onset"] == onset && cell["kind"] == "notes")
        .unwrap()
}

fn spans(preview: &Json) -> Vec<(u64, u64, u64)> {
    preview["holds"]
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
        .collect()
}

#[test]
fn the_same_written_attack_sounds_on_both_visits_and_loops_use_the_first_visit() {
    let mut exercise = Exercise::new();
    exercise.action(
        5,
        json!({"do":"bars","command":"delete","from":exercise.at(5),"to":exercise.at(8)}),
    );
    exercise.edit(
        1,
        (1..=4)
            .zip([0, 2, 6, 9])
            .map(|(bar, fret)| exercise.fret(bar, "0", fret))
            .collect(),
    );
    let notes: Vec<_> = (1..=4).map(|bar| exercise.note(bar, "0")).collect();
    let control = accepted(exercise.preview(48_000, None));
    assert_eq!(
        spans(&control),
        [
            (64, 0, 24_000),
            (66, 96_000, 120_000),
            (70, 192_000, 216_000),
            (73, 288_000, 312_000)
        ]
    );

    exercise.repeat(
        1,
        json!({"kind":"alternate","start":1,"first":2,"second":3,"last":3}),
    );
    exercise.edit(
        1,
        vec![json!({"do":"changeFret","note":notes[0],"stop":{"string":1,"fret":3}})],
    );
    assert_eq!(
        (1..=4)
            .map(|bar| exercise.note(bar, "0"))
            .collect::<Vec<_>>(),
        notes
    );

    for rate in [44_100, 48_000] {
        for percent in [50, 100] {
            let frame = |quarter: u64| quarter * u64::from(rate) * 50 / percent;
            let order = [1, 2, 1, 3, 4];
            let grid: Vec<_> = order.into_iter().zip((0..).step_by(4)).map(|(number, start)| {
                json!({"number":number,"start":frame(start),"end":frame(start+4)})
            }).collect();
            for ((start, through), (first, last)) in [((1, 2), (0, 1)), ((3, 4), (3, 4))] {
                let plan = accepted(exercise.preview(
                    rate,
                    Some(json!({
                        "startBar":start,"throughBar":through,"percent":percent,"click":"both"
                    })),
                ));
                assert_eq!(plan["bars"], json!(grid));
                assert_eq!(plan["endFrame"], frame(20));
                assert_eq!(plan["practice"]["first"], first);
                assert_eq!(plan["practice"]["last"], last);
                assert_eq!(
                    spans(&plan),
                    [67, 66, 67, 70, 73]
                        .into_iter()
                        .zip((0..).step_by(4))
                        .map(|(key, beat)| (key, frame(beat), frame(beat + 1)))
                        .collect::<Vec<_>>()
                );
                let pulses: Vec<_> = (first..=last)
                    .map(|bar| {
                        let at = bar * 4;
                        [frame(at), frame(at + 1), frame(at + 2), frame(at + 3)]
                    })
                    .collect();
                assert_eq!(plan["practice"]["beats"], json!(pulses));
                let cursor = plan["cursor"].as_array().unwrap();
                assert_eq!(cursor.len(), order.len());
                for (index, row) in cursor.iter().enumerate() {
                    let start = (index as u64) * 4;
                    assert_eq!(row[0], json!(["0", frame(start), 0.0]));
                    assert_eq!(row[1], json!(["1", frame(start + 1), 0.25]));
                }
            }
            for (start, through) in [(2, 3), (1, 3)] {
                let reply = exercise.preview(
                    rate,
                    Some(json!({
                        "startBar":start,"throughBar":through,"percent":percent
                    })),
                );
                assert_eq!(reply["error"]["reason"], "previewLoop", "{reply}");
            }
        }
    }
}

#[test]
fn a_tie_joins_only_the_real_entry_and_a_bent_unison_keeps_both_voices_on_each_visit() {
    let mut exercise = Exercise::new();
    exercise.edit(
        1,
        vec![
            exercise.fret(1, "3", 0),
            exercise.fret(2, "0", 0),
            exercise.fret(2, "1", 3),
        ],
    );
    let event = exercise.cell(2, "1")["event"].clone();
    let bent = exercise.note(2, "1");
    let curve = json!([[0, 0], [43, 4], [100, 0]]);
    exercise.edit(1, vec![json!({"do":"setTie","from":exercise.note(1, "3"),"to":exercise.note(2, "0"),"enabled":true})]);
    exercise.edit(
        2,
        vec![
            json!({"do":"addFret","event":event,"stop":{"string":2,"fret":8}}),
            json!({"do":"setBend","note":bent,"bend":curve}),
        ],
    );
    exercise.repeat(2, json!({"kind":"counted","start":2,"end":3,"times":2}));

    for rate in [44_100, 48_000] {
        let q = u64::from(rate) / 2;
        let plan = accepted(exercise.preview(rate, None));
        assert_eq!(
            spans(&plan),
            [
                (64, 3 * q, 5 * q),
                (67, 5 * q, 6 * q),
                (67, 5 * q, 6 * q),
                (64, 12 * q, 13 * q),
                (67, 13 * q, 14 * q),
                (67, 13 * q, 14 * q),
            ]
        );
        let holds = plan["holds"].as_array().unwrap();
        for pair in [[1, 2], [4, 5]] {
            let bends: Vec<_> = pair
                .into_iter()
                .filter_map(|index| holds[index].get("bend"))
                .collect();
            assert_eq!(bends, [&curve]);
        }
        assert_eq!(exercise.note(2, "1"), bent);
    }
}

#[test]
fn the_crossing_from_an_inserted_bar_keeps_each_visit_and_both_clipped_links() {
    let mut exercise = Exercise::new();
    let original = exercise.at(2)["measure"].clone();
    exercise.action(2, json!({"do":"bars","command":"insertBefore",
        "from":exercise.at(2),"to":exercise.at(2),"insert":{"count":1,"meter":{"beats":4,"unit":4}}}));
    assert_ne!(exercise.at(2)["measure"], original);
    assert_eq!(exercise.at(3)["measure"], original);
    exercise.edit(2, vec![exercise.fret(2, "3", 0), exercise.fret(3, "0", 5)]);
    let source = exercise.note(2, "3");
    let target = exercise.note(3, "0");
    let section = json!({"kind":"counted","start":2,"end":3,"times":3});
    exercise.repeat(2, section.clone());

    let left = json!({"first":2,"count":1,"voice":1,"step":quarter()});
    let right = json!({"first":3,"count":1,"voice":1,"step":quarter()});
    let before = exercise.read(left.clone());
    assert_eq!(before["score"]["repeatSections"], json!([section]));
    assert_eq!(
        cell(&before, 0, "3")["notes"][0]["transitionCandidate"],
        json!({"note":target,"ascending":true,"clipped":true})
    );
    exercise.action_in(
        2,
        json!({"do":"edit","edits":[
            {"do":"setTransition","from":source,"to":target,"kind":"hammerOn"}
        ]}),
        left,
    );
    assert_eq!(
        cell(&exercise.page, 0, "3")["notes"][0]["transitionTo"],
        json!({"note":target,"kind":"hammerOn","ascending":true})
    );
    let second = exercise.read(right);
    assert_eq!(second["score"]["repeatSections"], json!([section]));
    assert_eq!(
        cell(&second, 0, "0")["notes"][0]["transitionFrom"],
        json!({"note":source,"kind":"hammerOn","ascending":true})
    );

    for rate in [44_100, 48_000] {
        let q = u64::from(rate) / 2;
        let plan = accepted(exercise.preview(rate, None));
        assert_eq!(
            spans(&plan),
            [
                (64, 7 * q, 8 * q),
                (69, 8 * q, 9 * q),
                (64, 15 * q, 16 * q),
                (69, 16 * q, 17 * q),
                (64, 23 * q, 24 * q),
                (69, 24 * q, 25 * q),
            ]
        );
        let holds = plan["holds"].as_array().unwrap();
        for index in [0, 2, 4] {
            assert_eq!(
                holds[index]["transition"],
                json!({"kind":"hammerOn","to":index+1})
            );
            assert!(holds[index + 1].get("transition").is_none());
        }
    }
}
