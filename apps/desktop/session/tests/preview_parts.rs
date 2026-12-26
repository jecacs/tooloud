use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn ok(host: &mut Host, call: Json) -> Json {
    let answer: Json = serde_json::from_str(&host.answer(&call.to_string())).unwrap();
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn window() -> Json {
    json!({"first":1,"count":4,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn duo(host: &mut Host) -> Json {
    ok(
        host,
        json!({"call":"open","score":"guitarDuo","page":window()}),
    )
}

fn preview(host: &mut Host, page: &Json, rate: u32) -> Json {
    let plan = ok(
        host,
        json!({
            "call":"preview","session":page["score"]["session"],
            "revision":page["score"]["revision"],"rate":rate
        }),
    );
    assert_eq!(plan["session"], page["score"]["session"]);
    assert_eq!(plan["revision"], page["score"]["revision"]);
    assert_eq!(plan["rate"], rate);
    plan
}

fn read(host: &mut Host, page: &Json) -> Json {
    let mut request = window();
    request["staff"] = page["staff"].clone();
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":request}),
    )
}

fn part(page: &Json, row: usize) -> &str {
    page["score"]["parts"][row]["part"].as_str().unwrap()
}

fn attacks(plan: &Json) -> Vec<(u32, u32, u8, &str, bool)> {
    let mut attacks: Vec<_> = plan["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| {
            (
                serde_json::from_value(hold["start"].clone()).unwrap(),
                serde_json::from_value(hold["end"].clone()).unwrap(),
                serde_json::from_value(hold["key"].clone()).unwrap(),
                hold["part"]
                    .as_str()
                    .unwrap_or_else(|| panic!("missing part name on preview hold {hold}")),
                hold["dead"].as_bool().unwrap_or(false),
            )
        })
        .collect();
    attacks.sort_unstable();
    attacks
}

fn note(page: &Json, row: usize, bar: usize) -> &Json {
    &page["score"]["parts"][row]["staves"][0]["bars"][bar]["voices"][0]["cells"][0]["notes"][0]
}

fn submit(host: &mut Host, page: &Json, operation: u128, action: Json) -> Json {
    let mut request = window();
    request["staff"] = page["score"]["parts"][1]["staves"][0]["staff"].clone();
    let result = ok(
        host,
        json!({
            "call":"submit","page":request,
            "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
                "operation":format!("{operation:032x}"),"action":action}
        }),
    );
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result["page"].clone()
}

#[test]
fn duo_equal_pitch_attacks_name_the_originating_score_rows() {
    let mut host = Host::default();
    let before = duo(&mut host);
    let first = part(&before, 0);
    let second = part(&before, 1);
    assert_ne!(first, second);
    assert_eq!(before["canUndo"], false);
    assert_eq!(before["canRedo"], false);
    for rate in [44_100, 48_000] {
        let quarter = rate / 2;
        let mut expected = [
            (0, quarter, 64, first, false),
            (0, quarter, 64, second, false),
            (quarter, rate, 64, second, false),
        ];
        expected.sort_unstable();
        assert_eq!(attacks(&preview(&mut host, &before, rate)), expected);
        assert_eq!(read(&mut host, &before), before);
    }
}

#[test]
fn duplicated_notes_keep_their_parts_including_a_dead_stroke() {
    let mut host = Host::default();
    let initial = duo(&mut host);
    let marked = submit(
        &mut host,
        &initial,
        1,
        json!({"do":"edit","edits":[{"do":"setArticulation","note":note(&initial,1,0)["note"],
            "articulation":"dead","enabled":true}]}),
    );
    let endpoint = json!({"measure":marked["score"]["measures"][0]["measure"],"number":1});
    let copied = submit(
        &mut host,
        &marked,
        2,
        json!({"do":"bars","command":"duplicate","from":endpoint,"to":endpoint}),
    );
    let page = read(&mut host, &copied);
    for row in 0..2 {
        assert_eq!(part(&page, row), part(&initial, row));
        assert_ne!(note(&page, row, 0)["note"], note(&page, row, 1)["note"]);
    }
    assert_eq!(note(&page, 1, 0)["articulation"], "dead");
    assert_eq!(note(&page, 1, 1)["articulation"], "dead");
    assert_eq!(page["canUndo"], true);
    assert_eq!(page["canRedo"], false);
    let first = part(&page, 0);
    let second = part(&page, 1);
    for (rate, stroke) in [(44_100, 2_646), (48_000, 2_880)] {
        let quarter = rate / 2;
        let bar = 2 * rate;
        assert_eq!(
            attacks(&preview(&mut host, &page, rate)),
            [
                (0, stroke, 64, second, true),
                (0, quarter, 64, first, false),
                (quarter, rate, 64, second, false),
                (bar, bar + stroke, 64, second, true),
                (bar, bar + quarter, 64, first, false),
                (bar + quarter, bar + rate, 64, second, false),
            ]
        );
        assert_eq!(read(&mut host, &page), page);
    }
    let undone = submit(&mut host, &page, 3, json!({"do":"undo"}));
    let undone = read(&mut host, &undone);
    assert_eq!(undone["score"]["parts"], marked["score"]["parts"]);
    assert_eq!(undone["score"]["measureCount"], 20);
    assert_eq!(undone["canRedo"], true);
}
