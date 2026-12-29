use librecompose_desktop_session::{
    Host,
    proposal::{Access, Error},
};
use serde_json::{Value as Json, json};

const RISE: [[u8; 2]; 3] = [[0, 0], [50, 4], [100, 4]];
const RELEASE: [[u8; 2]; 3] = [[0, 4], [29, 4], [100, 0]];

fn window() -> Json {
    json!({"first":1,"count":4,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn raw(host: &mut Host, request: &str) -> Json {
    serde_json::from_str(&host.answer(request)).unwrap()
}

fn call(host: &mut Host, request: Json) -> Json {
    let answer = raw(host, &request.to_string());
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn open(host: &mut Host, id: u128) -> Json {
    call(
        host,
        json!({"call":"open","score":"guitar","page":window(),
            "documentOperation":format!("{id:032x}")}),
    )
}

fn read(host: &mut Host, page: &Json) -> Json {
    call(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":window()}),
    )
}

fn submit(page: &Json, op: u128, action: Json) -> Json {
    json!({"call":"submit","page":window(),"intent":{
        "session":page["score"]["session"],"expected":page["score"]["revision"],
        "operation":format!("{op:032x}"),"action":action
    }})
}

fn edits(page: &Json, op: u128, edits: Vec<Json>) -> Json {
    submit(page, op, json!({"do":"edit","edits":edits}))
}

fn edit(page: &Json, op: u128, edit: Json) -> Json {
    edits(page, op, vec![edit])
}

fn done(host: &mut Host, request: Json) -> Json {
    let outcome = call(host, request);
    assert_eq!(outcome["reply"]["result"], "done", "{outcome}");
    outcome
}

fn refused(host: &mut Host, page: &Json, request: Json, reason: &str) {
    let outcome = call(host, request);
    assert_eq!(outcome["reply"]["result"], "refused", "{outcome}");
    assert_eq!(outcome["reply"]["refusal"]["reason"], reason, "{outcome}");
    assert_eq!(outcome["reply"]["refusal"]["choices"], json!([]));
    assert_eq!(outcome["page"], *page);
    assert_eq!(read(host, page), *page);
}

fn cell<'a>(page: &'a Json, bar: usize, onset: &str) -> &'a Json {
    page["score"]["parts"][0]["staves"][0]["bars"][bar - 1]["voices"][0]["cells"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["onset"] == onset)
        .unwrap()
}

fn tone<'a>(page: &'a Json, bar: usize, onset: &str, string: u8) -> &'a Json {
    cell(page, bar, onset)["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["stop"]["string"] == string)
        .unwrap()
}

fn bend(note: &Json, bend: Json) -> Json {
    json!({"do":"setBend","note":note["note"],"bend":bend})
}

fn put(page: &Json, onset: &str, fret: u8) -> Json {
    json!({"do":"insertFret","at":{
        "staff":page["staff"],"voice":1,
        "measure":page["score"]["measures"][0]["measure"],"onset":onset
    },"value":window()["step"],"stop":{"string":1,"fret":fret}})
}

fn add(page: &Json, onset: &str, string: u8, fret: u8) -> Json {
    json!({"do":"addFret","event":cell(page,1,onset)["event"],"stop":{"string":string,"fret":fret}})
}

fn chord(host: &mut Host, next_fret: u8) -> Json {
    let page = open(host, 1);
    let attacks = done(
        host,
        edits(
            &page,
            2,
            vec![put(&page, "0", 3), put(&page, "1", next_fret)],
        ),
    );
    let page = &attacks["page"];
    done(
        host,
        edits(
            page,
            3,
            vec![add(page, "0", 2, 8), add(page, "1", 2, next_fret + 5)],
        ),
    )["page"]
        .clone()
}

#[test]
fn one_tone_is_edited_once_and_keeps_its_identity_through_undo_and_retry() {
    let mut host = Host::default();
    let before = chord(&mut host, 5);
    let selected = tone(&before, 1, "0", 1);
    let sibling = tone(&before, 1, "0", 2);
    assert_eq!(selected["midi"], 67);
    assert_eq!(sibling["midi"], 67);
    assert_ne!(selected["note"], sibling["note"]);
    let apply = edit(&before, 4, bend(selected, json!(RISE)));
    let accepted = done(&mut host, apply.clone());
    let marked = &accepted["page"];
    let mut expected = selected.clone();
    assert_eq!(
        expected
            .as_object_mut()
            .unwrap()
            .remove("transitionCandidate")
            .unwrap()["ascending"],
        true
    );
    expected["bend"] = json!(RISE);
    assert_eq!(tone(marked, 1, "0", 1), &expected);
    assert_eq!(tone(marked, 1, "0", 2), sibling);
    assert_eq!(cell(marked, 1, "1"), cell(&before, 1, "1"));
    assert_eq!(accepted["reply"]["change"]["kind"], "edited");
    assert_eq!(accepted["reply"]["change"]["notes"], json!([]));
    assert_eq!(accepted["reply"]["change"]["events"], json!([]));
    assert_eq!(marked["caret"], before["caret"]);
    assert_eq!(done(&mut host, apply.clone()), accepted);

    let same = done(&mut host, edit(marked, 5, bend(selected, json!(RISE))));
    assert_eq!(same["reply"]["change"]["kind"], "unchanged");
    assert_eq!(same["page"], *marked);
    let stale = call(&mut host, edit(&before, 6, bend(selected, json!(RELEASE))));
    assert_eq!(stale["reply"]["result"], "stale");
    assert_eq!(stale["page"], *marked);
    refused(
        &mut host,
        marked,
        edit(&before, 4, bend(selected, json!(RELEASE))),
        "operationConflict",
    );

    let undone = done(&mut host, submit(marked, 7, json!({"do":"undo"})));
    assert_eq!(undone["page"]["score"]["parts"], before["score"]["parts"]);
    let replayed = done(&mut host, apply);
    assert_eq!(replayed["reply"], accepted["reply"]);
    assert_eq!(replayed["page"], undone["page"]);
    let redone = done(&mut host, submit(&undone["page"], 8, json!({"do":"redo"})));
    assert_eq!(redone["page"]["score"]["parts"], marked["score"]["parts"]);
    let clear = done(
        &mut host,
        edit(&redone["page"], 9, bend(selected, json!("off"))),
    );
    assert_eq!(clear["page"]["score"]["parts"], before["score"]["parts"]);
}

#[test]
fn malformed_bends_refuse_at_the_wire_and_invalid_batches_remain_atomic() {
    let mut host = Host::default();
    let before = chord(&mut host, 5);
    let selected = tone(&before, 1, "0", 1);
    let sibling = tone(&before, 1, "0", 2);
    for malformed in [
        json!(null),
        json!(false),
        json!(0),
        json!({}),
        json!("clear"),
        json!([]),
        json!([[0, 0], [100, 0]]),
        json!([[1, 4], [100, 0]]),
        json!([[0, 4], [101, 0]]),
        json!([[0, 4], [100, 13]]),
        json!([[0, 4], [100, -1]]),
        json!([[0, 4], [50.5, 0], [100, 0]]),
        json!([[0, 4], {"0":100,"1":0}]),
        json!([[0, 4], [100, 0, 4]]),
        json!([[0, 4], [100]]),
        json!([[0, 4], [50, 2], [50, 0], [100, 0]]),
        json!([[0, 4], [25, 4], [50, 4], [75, 4], [100, 0]]),
    ] {
        let request = edit(&before, 4, bend(selected, malformed)).to_string();
        assert_eq!(
            raw(&mut host, &request)["error"]["reason"],
            "badCall",
            "{request}"
        );
    }
    let valid = edit(&before, 4, bend(selected, json!("off"))).to_string();
    for bad in [
        valid.replace(r#""bend":"off","#, ""),
        valid.replace(r#""bend":"off""#, r#""bend":"off","bend":"off""#),
        valid.replace(r#""bend":"off""#, r#""bend":"off","extra":0"#),
        valid.replace(r#""do":"setBend""#, r#""do":"setBend","do":"setBend""#),
        valid.replace(r#""do":"edit""#, r#""do":"propose""#),
        valid.replace(r#""do":"edit""#, r#""do":"stageWork""#),
    ] {
        assert_ne!(bad, valid);
        assert_eq!(raw(&mut host, &bad)["error"]["reason"], "badCall", "{bad}");
    }
    assert_eq!(read(&mut host, &before), before);
    refused(
        &mut host,
        &before,
        edits(
            &before,
            4,
            vec![
                bend(selected, json!(RISE)),
                json!({"do":"changeFret","note":sibling["note"],"stop":{"string":2,"fret":99}}),
            ],
        ),
        "fretOutOfRange",
    );

    let mut absent = bend(selected, json!(RISE));
    absent["note"] = json!("");
    let request = edit(&before, 4, absent);
    assert_eq!(
        raw(&mut host, &request.to_string())["error"]["reason"],
        "unknownName"
    );
    let other = open(&mut host, 20);
    assert_ne!(other["score"]["session"], before["score"]["session"]);
    let cross_tab = edit(&other, 4, bend(selected, json!(RISE)));
    assert_eq!(
        raw(&mut host, &cross_tab.to_string())["error"]["reason"],
        "unknownName"
    );
    assert_eq!(read(&mut host, &other), other);
    let marked = done(&mut host, edit(&before, 4, bend(selected, json!(RISE))))["page"].clone();
    assert_eq!(tone(&marked, 1, "0", 1)["bend"], json!(RISE));
    refused(
        &mut host,
        &marked,
        edit(
            &marked,
            5,
            json!({
                "do":"changeFret","note":selected["note"],"stop":{"string":1,"fret":0}
            }),
        ),
        "bendTarget",
    );
    let note = selected["note"].as_str().unwrap();
    let revision = marked["score"]["revision"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let permit = host
        .grant_refret(
            marked["score"]["session"].as_str().unwrap(),
            revision,
            note,
            Access::ReadAndPropose,
        )
        .unwrap();
    let mut caller = host.refret_caller(&permit).unwrap();
    assert_eq!(
        caller.propose(15, revision, note, 0),
        Err(Error::InvalidRefret)
    );
    assert_eq!(read(&mut host, &marked), marked);
}

#[test]
fn ties_select_the_same_string_before_excluding_either_bent_endpoint() {
    let mut host = Host::default();
    let before = chord(&mut host, 3);
    let first = tone(&before, 1, "0", 1);
    let second = tone(&before, 1, "1", 1);
    let other_first = tone(&before, 1, "0", 2);
    let other_second = tone(&before, 1, "1", 2);
    assert_eq!(first["tieCandidate"], second["note"]);
    let tie = |from: &Json, to: &Json| json!({"do":"setTie","from":from["note"],"to":to["note"],"enabled":true});
    let marked = done(&mut host, edit(&before, 4, bend(second, json!(RISE))))["page"].clone();
    assert!(tone(&marked, 1, "0", 1).get("tieCandidate").is_none());
    assert_eq!(
        tone(&marked, 1, "0", 2)["tieCandidate"],
        other_second["note"]
    );
    refused(
        &mut host,
        &marked,
        edit(&marked, 5, tie(first, other_second)),
        "tieUnavailable",
    );
    refused(
        &mut host,
        &marked,
        edit(&marked, 5, tie(first, second)),
        "bendTie",
    );
    let sibling = done(&mut host, edit(&marked, 5, tie(other_first, other_second)))["page"].clone();
    assert_eq!(tone(&sibling, 1, "0", 2)["tieTo"], other_second["note"]);
    assert_eq!(tone(&sibling, 1, "1", 2)["tieFrom"], other_first["note"]);
    assert_eq!(tone(&sibling, 1, "1", 1)["bend"], json!(RISE));

    let clear = done(&mut host, edit(&sibling, 6, bend(second, json!("off"))))["page"].clone();
    assert_eq!(tone(&clear, 1, "0", 1)["tieCandidate"], second["note"]);
    let tied = done(&mut host, edit(&clear, 7, tie(first, second)))["page"].clone();
    for endpoint in [first, second] {
        refused(
            &mut host,
            &tied,
            edit(&tied, 8, bend(endpoint, json!(RISE))),
            "bendTie",
        );
    }
}

#[test]
fn linking_and_bending_conflict_in_either_order_without_affecting_a_siblings_link() {
    let mut host = Host::default();
    let before = chord(&mut host, 5);
    let from = tone(&before, 1, "0", 1);
    let to = tone(&before, 1, "1", 1);
    let sibling_from = tone(&before, 1, "0", 2);
    let sibling_to = tone(&before, 1, "1", 2);
    let link = |from: &Json, to: &Json| json!({"do":"setTransition","from":from["note"],"to":to["note"],"kind":"hammerOn"});
    let sibling = done(&mut host, edit(&before, 4, link(sibling_from, sibling_to)))["page"].clone();
    let tied = done(&mut host, edit(&sibling, 5, link(from, to)))["page"].clone();
    for endpoint in [from, to] {
        refused(
            &mut host,
            &tied,
            edit(&tied, 6, bend(endpoint, json!(RISE))),
            "transitionTarget",
        );
    }
    let undone = done(&mut host, submit(&tied, 6, json!({"do":"undo"})))["page"].clone();
    let marked = done(&mut host, edit(&undone, 7, bend(to, json!(RISE))))["page"].clone();
    assert!(
        tone(&marked, 1, "0", 1)
            .get("transitionCandidate")
            .is_none()
    );
    refused(
        &mut host,
        &marked,
        edit(&marked, 8, link(from, to)),
        "transitionTarget",
    );
    assert_eq!(tone(&marked, 1, "0", 2), tone(&sibling, 1, "0", 2));
    assert_eq!(tone(&marked, 1, "1", 2), tone(&sibling, 1, "1", 2));
}

#[test]
fn copied_and_moved_beats_keep_a_bend_and_independent_marks_on_their_own_tones() {
    fn beat(page: &Json, op: u128, passage: Json) -> Json {
        submit(page, op, json!({"do":"beats","passage":passage}))
    }

    fn location(page: &Json, bar: usize) -> Json {
        json!({"part":page["score"]["parts"][0]["part"],"staff":page["staff"],"voice":1,
            "bar":{"measure":page["score"]["measures"][bar-1]["measure"],"number":bar},
            "onset":"0"})
    }

    fn range(page: &Json, bar: usize) -> Json {
        let at = location(page, bar);
        let edge = json!({"bar":at["bar"],"onset":at["onset"],"event":cell(page,bar,"0")["event"]});
        json!({"part":at["part"],"staff":at["staff"],"voice":at["voice"],"from":edge,"to":edge})
    }

    let mut host = Host::default();
    let before = chord(&mut host, 5);
    let note = tone(&before, 1, "0", 1);
    let sibling = tone(&before, 1, "0", 2);
    let ring = json!({"do":"setLetRing","note":sibling["note"],"enabled":true});
    let mut changes = vec![bend(note, json!(RELEASE)), ring];
    changes.extend(
        [(3, 5), (4, 5), (5, 3), (6, 3)].map(|(string, fret)| add(&before, "0", string, fret)),
    );
    let marked = done(&mut host, edits(&before, 4, changes));
    let page = &marked["page"];
    let copied = done(
        &mut host,
        beat(
            page,
            5,
            json!({"command":"copy",
        "range":range(page,1),"previous":null}),
        ),
    );
    assert_eq!(copied["page"], *page);
    let pasted = done(
        &mut host,
        beat(
            page,
            6,
            json!({"command":"paste",
        "at":location(page,2),"clipboard":copied["beatClipboard"]["token"],"replace":false}),
        ),
    );
    let page = &pasted["page"];
    let original = tone(page, 1, "0", 1);
    let copy = tone(page, 2, "0", 1);
    assert_eq!(original["bend"], json!(RELEASE));
    for (string, midi) in [(1, 67), (2, 67), (3, 60), (4, 55), (5, 48), (6, 43)] {
        let mut expected = tone(page, 1, "0", string).clone();
        let copied_tone = tone(page, 2, "0", string);
        assert_eq!(copied_tone["midi"], midi);
        assert_ne!(copied_tone["note"], expected["note"]);
        expected["note"] = copied_tone["note"].clone();
        assert_eq!(copied_tone, &expected);
    }
    assert_eq!(tone(page, 2, "0", 2)["letRing"], true);
    assert!(tone(page, 2, "0", 2).get("bend").is_none());
    refused(
        &mut host,
        page,
        beat(
            page,
            7,
            json!({"command":"technique",
        "range":range(page,2),"technique":"setPalmMute","enabled":true}),
        ),
        "conflictingFrettedMarks",
    );

    let cut = done(
        &mut host,
        beat(
            page,
            7,
            json!({"command":"cut",
        "range":range(page,2),"previous":copied["beatClipboard"]["token"]}),
        ),
    );
    let cut_page = &cut["page"];
    assert_eq!(cell(cut_page, 2, "0")["kind"], "rest");
    let moved = done(
        &mut host,
        beat(
            cut_page,
            8,
            json!({"command":"paste",
        "at":location(cut_page,3),"clipboard":cut["beatClipboard"]["token"],"replace":false}),
        ),
    );
    let moved_page = &moved["page"];
    assert_eq!(tone(moved_page, 3, "0", 1)["bend"], json!(RELEASE));
    assert_eq!(tone(moved_page, 3, "0", 1)["midi"], 67);
    assert_ne!(tone(moved_page, 3, "0", 1)["note"], copy["note"]);
    assert_eq!(tone(moved_page, 3, "0", 2)["letRing"], true);
    assert_eq!(tone(moved_page, 1, "0", 1), original);
    let undone = done(&mut host, submit(moved_page, 9, json!({"do":"undo"})));
    assert_ne!(cell(&undone["page"], 3, "0")["kind"], "notes");
    let restored = done(&mut host, submit(&undone["page"], 10, json!({"do":"undo"})));
    assert_eq!(cell(&restored["page"], 2, "0"), cell(page, 2, "0"));
}

#[test]
fn local_note_marks_and_shared_bar_motion_refuse_bends_in_both_edit_orders() {
    let mut host = Host::default();
    let before = chord(&mut host, 5);
    let origin = tone(&before, 1, "0", 1);
    let event = &cell(&before, 1, "0")["event"];
    let cases = [
        (
            json!({"do":"setLetRing","note":origin["note"],"enabled":true}),
            "conflictingFrettedMarks",
        ),
        (
            json!({"do":"setPalmMute","note":origin["note"],"enabled":true}),
            "conflictingFrettedMarks",
        ),
        (
            json!({"do":"setArticulation","note":origin["note"],"articulation":"dead","enabled":true}),
            "conflictingFrettedMarks",
        ),
        (
            json!({"do":"setVibrato","note":origin["note"],"vibrato":"wide"}),
            "conflictingFrettedMarks",
        ),
        (
            json!({"do":"setTremoloBarVibrato","event":event,"vibrato":"slight"}),
            "tremoloBarVibratoTarget",
        ),
    ];
    let mut page = before;
    let origin = tone(&page, 1, "0", 1).clone();
    for (index, (mark, reason)) in cases.into_iter().enumerate() {
        let op = 5 * index as u128 + 4;
        let attack = done(&mut host, edit(&page, op, mark.clone()))["page"].clone();
        refused(
            &mut host,
            &attack,
            edit(&attack, op + 1, bend(&origin, json!(RISE))),
            reason,
        );
        page = done(&mut host, submit(&attack, op + 1, json!({"do":"undo"})))["page"].clone();
        let bent = done(&mut host, edit(&page, op + 2, bend(&origin, json!(RISE))))["page"].clone();
        refused(&mut host, &bent, edit(&bent, op + 3, mark), reason);
        page = done(&mut host, submit(&bent, op + 3, json!({"do":"undo"})))["page"].clone();
    }
}
