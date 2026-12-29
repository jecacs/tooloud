use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn ok(host: &mut Host, request: Json) -> Json {
    let reply: Json = serde_json::from_str(&host.answer(&request.to_string())).unwrap();
    assert!(reply.get("ok").is_some(), "{reply}");
    reply["ok"].clone()
}

fn step() -> Json {
    json!({"base":"quarter","dots":0})
}

fn window() -> Json {
    json!({"first":1,"count":4,"voice":1,"step":step()})
}

fn edit(host: &mut Host, page: &Json, operation: u128, edits: Vec<Json>) -> Json {
    let result = ok(
        host,
        json!({
            "call":"submit","page":window(),
            "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
                "operation":format!("{operation:032x}"),"action":{"do":"edit","edits":edits}}
        }),
    );
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result["page"].clone()
}

fn attack(page: &Json) -> &Json {
    &page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"][0]
}

fn preview(host: &mut Host, page: &Json, rate: u32) -> Json {
    ok(
        host,
        json!({"call":"preview","session":page["score"]["session"],
            "revision":page["score"]["revision"],"rate":rate,
            "practice":{"percent":70,"startBar":1,"throughBar":1,"click":"both"}}),
    )
}

#[test]
fn own_bend_splits_only_the_selected_equal_key_attack_at_both_rates() {
    let mut host = Host::default();
    let blank = ok(
        &mut host,
        json!({"call":"open","score":"guitar","page":window()}),
    );
    let event = edit(
        &mut host,
        &blank,
        1,
        vec![json!({"do":"insertFret","value":step(),
            "at":{"staff":blank["staff"],"voice":1,"measure":blank["score"]["measures"][0]["measure"],
                "onset":"0"},
            "stop":{"string":1,"fret":3}})],
    );
    let chord = edit(
        &mut host,
        &event,
        2,
        vec![json!({"do":"addFret","event":attack(&event)["event"],"stop":{"string":2,"fret":8}})],
    );
    let notes = attack(&chord)["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0]["midi"], 67);
    assert_eq!(notes[1]["midi"], 67);
    let note = &notes[0]["note"];
    let sibling = &notes[1]["note"];
    let earlier = [
        preview(&mut host, &chord, 44_100),
        preview(&mut host, &chord, 48_000),
    ];
    let curve = json!([[0, 4], [27, 4], [82, 1], [100, 0]]);
    let bent = edit(
        &mut host,
        &chord,
        3,
        vec![json!({"do":"setBend","note":note,"bend":curve})],
    );
    let siblings = edit(
        &mut host,
        &bent,
        4,
        vec![json!({"do":"setVibrato","note":sibling,"vibrato":"wide"})],
    );
    for ((rate, end), plain) in [(44_100, 31_500), (48_000, 34_286)]
        .into_iter()
        .zip(earlier)
    {
        let hold = json!({"part":chord["score"]["parts"][0]["part"],
            "key":67,"velocity":80,"start":0,"end":end});
        assert_eq!(plain["holds"], json!([hold]));
        let plan = preview(&mut host, &siblings, rate);
        let mut with_bend = hold.clone();
        with_bend["bend"] = curve.clone();
        let mut vibrato = hold;
        vibrato["vibrato"] = json!("wide");
        assert_eq!(plan["holds"], json!([with_bend, vibrato]));
        assert_eq!(plan["practice"]["peak"], 2);
        if rate == 48_000 {
            assert_eq!(plan["practice"]["phase"]["holds"], json!([[3, 1], [3, 1]]));
        } else {
            assert_eq!(plan["practice"]["mode"], "integral");
        }
    }
}
