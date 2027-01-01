use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn answer(host: &mut Host, call: Json) -> Json {
    serde_json::from_str(&host.answer(&call.to_string())).unwrap()
}

fn ok(host: &mut Host, call: Json) -> Json {
    let answer = answer(host, call);
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn done(host: &mut Host, call: Json) -> Json {
    let reply = ok(host, call);
    assert_eq!(reply["reply"]["result"], "done", "{reply}");
    reply
}

fn window(first: usize, count: usize) -> Json {
    json!({"first":first,"count":count,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host) -> Json {
    ok(
        host,
        json!({"call":"open","score":"guitar","page":window(1,4)}),
    )
}

fn submit(page: &Json, op: u128, action: Json) -> Json {
    json!({
        "call":"submit","page":window(1,4),
        "intent":{"session":page["score"]["session"],"expected":page["score"]["revision"],
            "operation":format!("{op:032x}"),"action":action}
    })
}

fn edit(page: &Json, op: u128, edits: Vec<Json>) -> Json {
    submit(page, op, json!({"do":"edit","edits":edits}))
}

fn tie(from: &Json, to: &Json, enabled: bool) -> Json {
    json!({"do":"setTie","from":from,"to":to,"enabled":enabled})
}

fn cell(page: &Json, bar: usize, index: usize) -> &Json {
    &page["score"]["parts"][0]["staves"][0]["bars"][bar]["voices"][0]["cells"][index]
}

fn fret(page: &Json, bar: usize, onset: &str, string: u8, fret: u8) -> Json {
    json!({
        "do":"insertFret",
        "at":{"staff":page["staff"],"voice":1,
            "measure":page["score"]["measures"][bar]["measure"],"onset":onset},
        "value":{"base":"quarter","dots":0},"stop":{"string":string,"fret":fret}
    })
}

fn holds(host: &mut Host, page: &Json, rate: u32) -> Vec<Json> {
    let preview = ok(
        host,
        json!({
            "call":"preview","session":page["score"]["session"],
            "revision":page["score"]["revision"],"rate":rate
        }),
    );
    assert_eq!(preview["rate"], rate);
    preview["holds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hold| json!([hold["key"], hold["start"], hold["end"]]))
        .collect()
}

#[test]
fn two_adjacent_open_quarters_make_one_held_note_until_the_edge_is_removed() {
    let mut host = Host::default();
    let blank = open(&mut host);
    let separate = done(
        &mut host,
        edit(
            &blank,
            1,
            vec![fret(&blank, 0, "0", 1, 0), fret(&blank, 0, "1", 1, 0)],
        ),
    )["page"]
        .clone();
    assert_eq!(separate["constantQuarterTempo"], "120");
    let source = &cell(&separate, 0, 0)["notes"][0];
    let target = &cell(&separate, 0, 1)["notes"][0];
    for rate in [44_100, 48_000] {
        assert_eq!(
            holds(&mut host, &separate, rate),
            [json!([64, 0, rate / 2]), json!([64, rate / 2, rate])]
        );
    }

    let add = edit(
        &separate,
        2,
        vec![tie(&source["note"], &target["note"], true)],
    );
    let tied = done(&mut host, add)["page"].clone();
    assert_eq!(source["tieCandidate"], target["note"]);
    let head = &cell(&tied, 0, 0)["notes"][0];
    let tail = &cell(&tied, 0, 1)["notes"][0];
    assert_eq!(head["note"], source["note"]);
    assert_eq!(tail["note"], target["note"]);
    assert_eq!(head["stop"], source["stop"]);
    assert_eq!(tail["stop"], target["stop"]);
    assert_eq!(head["tieTo"], tail["note"]);
    assert_eq!(tail["tieFrom"], head["note"]);
    assert!(head.get("tieCandidate").is_none());
    for rate in [44_100, 48_000] {
        assert_eq!(holds(&mut host, &tied, rate), [json!([64, 0, rate])]);
    }

    let removed = done(
        &mut host,
        edit(&tied, 3, vec![tie(&head["note"], &tail["note"], false)]),
    )["page"]
        .clone();
    assert_eq!(removed["score"]["parts"], separate["score"]["parts"]);
    for rate in [44_100, 48_000] {
        assert_eq!(
            holds(&mut host, &removed, rate),
            [json!([64, 0, rate / 2]), json!([64, rate / 2, rate])]
        );
    }
}

fn read(host: &mut Host, page: &Json, request: Json) -> Json {
    ok(
        host,
        json!({"call":"read","session":page["score"]["session"],"page":request}),
    )
}

fn tone(page: &Json, bar: usize, index: usize, string: u8) -> &Json {
    cell(page, bar, index)["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["stop"]["string"] == string)
        .expect("note on the requested string")
}

fn toggle(host: &mut Host, page: &Json, op: u128, from: &Json, to: &Json, enabled: bool) -> Json {
    done(
        host,
        edit(page, op, vec![tie(&from["note"], &to["note"], enabled)]),
    )["page"]
        .clone()
}

fn refusal(host: &mut Host, before: &Json, call: Json, reason: &str) {
    let refused = ok(host, call);
    assert_eq!(refused["reply"]["result"], "refused", "{refused}");
    assert_eq!(refused["reply"]["refusal"]["reason"], reason, "{refused}");
    assert_eq!(refused["page"]["score"], before["score"]);
    for key in [
        "lastOperation",
        "canUndo",
        "canRedo",
        "clipboard",
        "project",
    ] {
        assert_eq!(refused["page"][key], before[key], "{key}");
    }
}

#[test]
fn chain_middle_controls_only_its_outgoing_edge_and_retries_never_republish() {
    let mut host = Host::default();
    let blank = open(&mut host);
    let entered = done(
        &mut host,
        edit(
            &blank,
            1,
            ["0", "1", "2"].map(|at| fret(&blank, 0, at, 1, 0)).to_vec(),
        ),
    )["page"]
        .clone();
    let first = tone(&entered, 0, 0, 1);
    let middle = tone(&entered, 0, 1, 1);
    let last = tone(&entered, 0, 2, 1);

    let one_edge = toggle(&mut host, &entered, 2, first, middle, true);
    assert_eq!(tone(&one_edge, 0, 1, 1)["tieFrom"], first["note"]);
    assert_eq!(tone(&one_edge, 0, 1, 1)["tieCandidate"], last["note"]);
    let second = edit(
        &one_edge,
        3,
        vec![tie(&middle["note"], &last["note"], true)],
    );
    let joined = done(&mut host, second.clone());
    let chain = &joined["page"];
    assert_eq!(tone(chain, 0, 1, 1)["tieFrom"], first["note"]);
    assert_eq!(tone(chain, 0, 1, 1)["tieTo"], last["note"]);
    assert_eq!(holds(&mut host, chain, 48_000), [json!([64, 0, 72_000])]);
    assert_eq!(done(&mut host, second.clone()), joined);
    refusal(
        &mut host,
        chain,
        edit(chain, 4, vec![tie(&middle["note"], &last["note"], true)]),
        "tieUnavailable",
    );

    let undone = done(&mut host, submit(chain, 4, json!({"do":"undo"})))["page"].clone();
    assert_eq!(undone["score"]["parts"], one_edge["score"]["parts"]);
    assert_eq!(undone["canRedo"], true);
    let retry = done(&mut host, second.clone());
    assert_eq!(retry["reply"], joined["reply"]);
    assert_eq!(retry["page"]["score"], undone["score"]);
    assert_eq!(retry["page"]["canRedo"], true);

    let mut changed_retry = second;
    changed_retry["intent"]["action"]["edits"][0]["enabled"] = json!(false);
    refusal(&mut host, &undone, changed_retry, "operationConflict");
    let stale = ok(
        &mut host,
        edit(chain, 5, vec![tie(&first["note"], &middle["note"], false)]),
    );
    assert_eq!(stale["reply"]["result"], "stale");
    assert_eq!(stale["page"]["score"], undone["score"]);
    let redone = done(&mut host, submit(&undone, 5, json!({"do":"redo"})))["page"].clone();
    assert_eq!(redone["score"]["parts"], chain["score"]["parts"]);

    let split = toggle(&mut host, &redone, 6, middle, last, false);
    assert_eq!(tone(&split, 0, 0, 1)["tieTo"], middle["note"]);
    assert_eq!(tone(&split, 0, 1, 1)["tieFrom"], first["note"]);
    assert!(tone(&split, 0, 1, 1).get("tieTo").is_none());
    assert_eq!(
        holds(&mut host, &split, 48_000),
        [json!([64, 0, 48_000]), json!([64, 48_000, 72_000])]
    );
}

fn chord(event: &Json, string: u8, fret: u8) -> Json {
    json!({"do":"addFret","event":event,"stop":{"string":string,"fret":fret}})
}

#[test]
fn sounding_unisons_prefer_matching_strings_and_do_not_steal_an_occupied_tone() {
    let mut host = Host::default();
    let blank = open(&mut host);
    let entered = done(
        &mut host,
        edit(
            &blank,
            1,
            vec![fret(&blank, 0, "0", 2, 5), fret(&blank, 0, "1", 1, 0)],
        ),
    )["page"]
        .clone();
    let from = tone(&entered, 0, 0, 2);
    let to = tone(&entered, 0, 1, 1);
    assert_eq!(from["midi"], 64);
    assert_eq!(to["midi"], 64);
    assert_eq!(from["tieCandidate"], to["note"]);
    let tied = toggle(&mut host, &entered, 2, from, to, true);

    let first = &cell(&tied, 0, 0)["event"];
    let second = &cell(&tied, 0, 1)["event"];
    let chords = done(
        &mut host,
        edit(
            &tied,
            3,
            vec![
                chord(first, 1, 0),
                chord(first, 4, 14),
                chord(first, 3, 9),
                chord(second, 3, 9),
            ],
        ),
    )["page"]
        .clone();
    let occupied = tone(&chords, 0, 1, 1);
    let other = tone(&chords, 0, 1, 3);
    let same_string = tone(&chords, 0, 0, 3);
    let blocked = tone(&chords, 0, 0, 1);
    let ambiguous = tone(&chords, 0, 0, 4);
    assert_eq!(occupied["tieFrom"], from["note"]);
    assert_eq!(same_string["tieCandidate"], other["note"]);
    assert!(blocked.get("tieCandidate").is_none());
    assert!(ambiguous.get("tieCandidate").is_none());
    for (source, target) in [
        (blocked, other),
        (ambiguous, other),
        (same_string, occupied),
    ] {
        refusal(
            &mut host,
            &chords,
            edit(
                &chords,
                4,
                vec![tie(&source["note"], &target["note"], true)],
            ),
            "tieUnavailable",
        );
    }
    let linked = toggle(&mut host, &chords, 4, same_string, other, true);
    assert_eq!(tone(&linked, 0, 1, 3)["tieFrom"], same_string["note"]);
    assert_eq!(tone(&linked, 0, 1, 1)["tieFrom"], from["note"]);
}

fn articulate_dead(note: &Json) -> Json {
    json!({"do":"setArticulation","note":note,"articulation":"dead","enabled":true})
}

#[test]
fn nonmatching_or_interrupted_notes_and_edits_that_break_a_tie_are_refused() {
    let mut host = Host::default();
    let blank = open(&mut host);
    let rest = |at: &str| {
        let insertion = fret(&blank, 1, at, 1, 0);
        json!({"do":"insertRest","at":insertion["at"],"value":insertion["value"]})
    };
    let written = done(
        &mut host,
        edit(
            &blank,
            1,
            vec![
                fret(&blank, 0, "0", 1, 0),
                fret(&blank, 0, "1", 1, 2),
                fret(&blank, 0, "3", 1, 2),
                fret(&blank, 1, "0", 1, 0),
                rest("1"),
                fret(&blank, 1, "2", 1, 0),
                fret(&blank, 2, "0", 1, 0),
                fret(&blank, 2, "1", 1, 0),
                fret(&blank, 3, "0", 1, 0),
                fret(&blank, 3, "1", 1, 0),
            ],
        ),
    )["page"]
        .clone();
    let dead = tone(&written, 2, 1, 1);
    let marked = done(
        &mut host,
        edit(&written, 2, vec![articulate_dead(&dead["note"])]),
    )["page"]
        .clone();

    for (from, to) in [
        (tone(&marked, 0, 0, 1), tone(&marked, 0, 1, 1)),
        (tone(&marked, 0, 1, 1), tone(&marked, 0, 3, 1)),
        (tone(&marked, 1, 0, 1), tone(&marked, 1, 2, 1)),
        (tone(&marked, 2, 0, 1), tone(&marked, 2, 1, 1)),
    ] {
        assert!(from.get("tieCandidate").is_none());
        refusal(
            &mut host,
            &marked,
            edit(&marked, 3, vec![tie(&from["note"], &to["note"], true)]),
            "tieUnavailable",
        );
    }

    let from = tone(&marked, 3, 0, 1);
    let to = tone(&marked, 3, 1, 1);
    let linked = toggle(&mut host, &marked, 3, from, to, true);
    for (breaking, reason) in [
        (
            json!({"do":"changeFret","note":to["note"],"stop":{"string":1,"fret":2}}),
            "tiePitchMismatch",
        ),
        (
            json!({"do":"changeDuration","event":cell(&linked, 3, 0)["event"],"value":{"base":"eighth","dots":0}}),
            "invalidTieAdjacency",
        ),
        (articulate_dead(&from["note"]), "deadTie"),
    ] {
        refusal(&mut host, &linked, edit(&linked, 4, vec![breaking]), reason);
    }
    let refretted = done(
        &mut host,
        edit(
            &linked,
            4,
            vec![json!({"do":"changeFret","note":to["note"],"stop":{"string":2,"fret":5}})],
        ),
    )["page"]
        .clone();
    assert_eq!(tone(&refretted, 3, 1, 2)["note"], to["note"]);
    assert_eq!(tone(&refretted, 3, 1, 2)["tieFrom"], from["note"]);
}

#[test]
fn strict_wire_names_and_staff_scope_reject_unrelated_pairs() {
    let mut host = Host::default();
    let duo = ok(
        &mut host,
        json!({"call":"open","score":"guitarDuo","page":window(1,4)}),
    );
    let first_staff = &duo["score"]["parts"][0]["staves"][0];
    let other_staff = &duo["score"]["parts"][1]["staves"][0];
    let first = &first_staff["bars"][0]["voices"][0]["cells"][0]["notes"][0]["note"];
    let other = &other_staff["bars"][0]["voices"][0]["cells"];
    let from = &other[0]["notes"][0]["note"];
    let to = &other[1]["notes"][0]["note"];
    assert_eq!(other[0]["notes"][0]["tieCandidate"], *to);
    assert!(
        first_staff["bars"][0]["voices"][0]["cells"][0]["notes"][0]
            .get("tieCandidate")
            .is_none()
    );
    refusal(
        &mut host,
        &duo,
        edit(&duo, 1, vec![tie(from, to, true)]),
        "tieSourceUnavailable",
    );
    refusal(
        &mut host,
        &duo,
        edit(&duo, 1, vec![tie(first, to, true)]),
        "tieUnavailable",
    );
    refusal(
        &mut host,
        &duo,
        edit(&duo, 1, vec![tie(from, to, true), articulate_dead(first)]),
        "mixedTieEdits",
    );

    for invalid in [
        json!({"do":"setTie","from":from,"to":to,"enabled":"true"}),
        json!({"do":"setTie","from":from,"to":to,"enabled":true,"note":first}),
        json!({"do":"setTie","from":from,"enabled":true}),
        json!(["setTie", from, to, true]),
    ] {
        assert_eq!(
            answer(&mut host, edit(&duo, 1, vec![invalid]))["error"]["reason"],
            "badCall"
        );
    }
    for unknown in [
        json!("s1n9000"),
        json!("s2n1"),
        first_staff["staff"].clone(),
    ] {
        assert_eq!(
            answer(&mut host, edit(&duo, 1, vec![tie(from, &unknown, true)]))["error"]["reason"],
            "unknownName"
        );
    }

    let mut correct_staff = edit(&duo, 1, vec![tie(from, to, true)]);
    correct_staff["page"]["staff"] = other_staff["staff"].clone();
    assert_eq!(
        done(&mut host, correct_staff)["page"]["staff"],
        other_staff["staff"]
    );
}

fn bar_action(page: &Json, op: u128, command: &str, from: usize, to: usize) -> Json {
    let endpoint = |number| json!({"measure":page["score"]["measures"][number - 1]["measure"],"number":number});
    let mut call = submit(
        page,
        op,
        json!({"do":"bars","command":command,"from":endpoint(from),"to":endpoint(to)}),
    );
    call["page"] = window(1, 16);
    call
}

fn paste(page: &Json, op: u128, command: &str, from: usize, to: usize, replace: bool) -> Json {
    let mut call = bar_action(page, op, command, from, to);
    call["intent"]["action"]["clipboard"] = page["clipboard"]["token"].clone();
    if replace {
        call["intent"]["action"]["replace"] = json!(true);
    }
    call
}

fn cross_bar_chain(host: &mut Host) -> Json {
    let blank = open(host);
    let entered = done(
        host,
        edit(
            &blank,
            1,
            vec![
                fret(&blank, 0, "3", 1, 0),
                fret(&blank, 1, "0", 2, 0),
                fret(&blank, 1, "1", 1, 0),
            ],
        ),
    )["page"]
        .clone();
    let chord = done(
        host,
        edit(
            &entered,
            2,
            vec![chord(&cell(&entered, 1, 0)["event"], 1, 0)],
        ),
    )["page"]
        .clone();
    let head = tone(&chord, 0, 3, 1);
    let middle = tone(&chord, 1, 0, 1);
    let tail = tone(&chord, 1, 1, 1);
    let first = toggle(host, &chord, 3, head, middle, true);
    toggle(host, &first, 4, middle, tail, true)
}

fn assert_internal_edge(page: &Json, bar: usize) {
    let middle = tone(page, bar, 0, 1);
    let tail = tone(page, bar, 1, 1);
    assert_eq!(middle["tieTo"], tail["note"]);
    assert_eq!(tail["tieFrom"], middle["note"]);
    let other_chord_tone = tone(page, bar, 0, 2);
    for marker in ["tieFrom", "tieTo", "tieCandidate"] {
        assert!(other_chord_tone.get(marker).is_none());
    }
}

fn assert_cross_bar_edge(page: &Json, bar: usize) {
    let head = tone(page, bar, 3, 1);
    let middle = tone(page, bar + 1, 0, 1);
    assert_eq!(head["tieTo"], middle["note"]);
    assert_eq!(middle["tieFrom"], head["note"]);
    assert_internal_edge(page, bar + 1);
}

fn assert_fresh_chain(page: &Json, bar: usize, original: usize) {
    assert_cross_bar_edge(page, bar);
    for (offset, cell_index, string) in [(0, 3, 1), (1, 0, 1), (1, 0, 2), (1, 1, 1)] {
        assert_ne!(
            cell(page, bar + offset, cell_index)["event"],
            cell(page, original + offset, cell_index)["event"]
        );
        let copied = tone(page, bar + offset, cell_index, string);
        let source = tone(page, original + offset, cell_index, string);
        assert_ne!(copied["note"], source["note"]);
        assert_eq!(copied["stop"], source["stop"]);
    }
}

#[test]
fn pasting_and_duplicating_use_fresh_tones_and_recreate_only_captured_edges() {
    let mut host = Host::default();
    let chain = cross_bar_chain(&mut host);
    assert_cross_bar_edge(&chain, 0);

    // Copy of the middle bar carries its internal chord tie but no incoming tie.
    let copied = done(&mut host, bar_action(&chain, 5, "copy", 2, 2))["page"].clone();
    assert_eq!(copied["score"]["revision"], chain["score"]["revision"]);
    let partial = done(&mut host, paste(&copied, 6, "paste", 3, 3, false))["page"].clone();
    assert_internal_edge(&partial, 2);
    assert!(tone(&partial, 2, 0, 1).get("tieFrom").is_none());
    assert_ne!(
        tone(&partial, 2, 0, 1)["note"],
        tone(&partial, 1, 0, 1)["note"]
    );
    assert_cross_bar_edge(&partial, 0);

    let copied = done(&mut host, bar_action(&partial, 7, "copy", 1, 2))["page"].clone();
    let inserted = done(&mut host, paste(&copied, 8, "pasteInsert", 4, 4, false))["page"].clone();
    assert_fresh_chain(&inserted, 3, 0);
    let duplicate = done(&mut host, bar_action(&inserted, 9, "duplicate", 1, 2))["page"].clone();
    assert_fresh_chain(&duplicate, 2, 0);
    assert_fresh_chain(&duplicate, 5, 0);

    let undone = done(&mut host, submit(&duplicate, 10, json!({"do":"undo"})))["page"].clone();
    let undone = read(&mut host, &undone, window(1, 16));
    assert_eq!(undone["score"]["parts"], inserted["score"]["parts"]);
    let redone = done(&mut host, submit(&undone, 11, json!({"do":"redo"})))["page"].clone();
    let redone = read(&mut host, &redone, window(1, 16));
    assert_eq!(redone["score"]["parts"], duplicate["score"]["parts"]);

    // Confirmed replacement deletes the old endpoints and adds fresh ones.
    refusal(
        &mut host,
        &redone,
        paste(&redone, 12, "paste", 3, 4, false),
        "replaceRequired",
    );
    let replaced = done(&mut host, paste(&redone, 12, "paste", 3, 4, true))["page"].clone();
    assert_fresh_chain(&replaced, 2, 0);
    assert_ne!(
        tone(&replaced, 2, 3, 1)["note"],
        tone(&redone, 2, 3, 1)["note"]
    );
    assert_eq!(tone(&replaced, 5, 3, 1), tone(&redone, 5, 3, 1));
}

#[test]
fn structural_edits_keep_surviving_ties_and_refuse_insertion_between_endpoints() {
    let mut host = Host::default();
    let chain = cross_bar_chain(&mut host);
    let copied = done(&mut host, bar_action(&chain, 5, "copy", 1, 2))["page"].clone();
    for call in [
        bar_action(&copied, 6, "insertBefore", 2, 2),
        bar_action(&copied, 6, "insertAfter", 1, 1),
        bar_action(&copied, 6, "duplicate", 1, 1),
        paste(&copied, 6, "pasteInsert", 2, 2, false),
        paste(&copied, 6, "paste", 2, 2, false),
    ] {
        refusal(&mut host, &copied, call, "barInsertionSplitsTie");
    }
    let duplicated = done(&mut host, bar_action(&copied, 6, "duplicate", 1, 2))["page"].clone();
    assert_fresh_chain(&duplicated, 2, 0);
    let cleared = done(&mut host, bar_action(&duplicated, 7, "clear", 1, 1))["page"].clone();
    assert_eq!(cell(&cleared, 0, 3)["kind"], "space");
    assert_internal_edge(&cleared, 1);
    assert!(tone(&cleared, 1, 0, 1).get("tieFrom").is_none());
    assert_cross_bar_edge(&cleared, 2);

    let cut = done(&mut host, bar_action(&cleared, 8, "cut", 2, 2))["page"].clone();
    assert_eq!(cell(&cut, 1, 0)["kind"], "space");
    assert_cross_bar_edge(&cut, 2);
    assert_eq!(cut["clipboard"]["token"], format!("{:032x}", 8));

    let mut stale_token = paste(&cut, 9, "paste", 5, 5, false);
    stale_token["intent"]["action"]["clipboard"] = copied["clipboard"]["token"].clone();
    refusal(&mut host, &cut, stale_token, "clipboardUnavailable");
    let pasted = done(&mut host, paste(&cut, 9, "paste", 5, 5, false))["page"].clone();
    assert_internal_edge(&pasted, 4);
    assert!(tone(&pasted, 4, 0, 1).get("tieFrom").is_none());
    let deleted = done(&mut host, bar_action(&pasted, 10, "delete", 3, 3))["page"].clone();
    assert_internal_edge(&deleted, 2);
    assert!(tone(&deleted, 2, 0, 1).get("tieFrom").is_none());
    assert_eq!(tone(&deleted, 3, 0, 1), tone(&pasted, 4, 0, 1));
}

#[test]
fn insertion_budget_counts_the_recreated_edges_before_mutating_the_score() {
    let mut host = Host::default();
    let blank = open(&mut host);
    let blank = read(&mut host, &blank, window(1, 16));
    // 248 event placements and eight inserted bars fit exactly. Adding one
    // recreated tie would exceed the 256-command transaction budget.
    let notes = (0..8).flat_map(|bar| (0..31).map(move |tick| (bar, tick)));
    let edits = notes
        .map(|(bar, tick)| {
            let mut insertion = fret(&blank, bar, &format!("{tick}/8"), 1, 0);
            insertion["value"]["base"] = json!("thirtySecond");
            insertion
        })
        .collect();
    let page = done(&mut host, edit(&blank, 1, edits))["page"].clone();
    let first = tone(&page, 0, 0, 1);
    let second = tone(&page, 0, 1, 1);
    let linked = toggle(&mut host, &page, 2, first, second, true);
    let linked = read(&mut host, &linked, window(1, 16));
    let copied = done(&mut host, bar_action(&linked, 3, "copy", 1, 8))["page"].clone();
    refusal(
        &mut host,
        &copied,
        bar_action(&copied, 4, "duplicate", 1, 8),
        "barEditLimit",
    );
    let untied = toggle(&mut host, &copied, 4, first, second, false);
    let untied = read(&mut host, &untied, window(1, 16));
    let accepted = done(&mut host, bar_action(&untied, 5, "duplicate", 1, 8));
    let duplicated = read(&mut host, &accepted["page"], window(9, 8));
    let bars = duplicated["score"]["parts"][0]["staves"][0]["bars"]
        .as_array()
        .unwrap();
    assert_eq!(bars.len(), 8);
    assert_ne!(tone(&duplicated, 0, 0, 1)["note"], first["note"]);
    assert_eq!(tone(&duplicated, 0, 0, 1)["stop"], first["stop"]);
    for bar in bars {
        let count = bar["voices"][0]["cells"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|cell| cell["kind"] == "notes")
            .count();
        assert_eq!(count, 31);
    }
}

#[cfg(unix)]
mod managed {
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    use librecompose_project_io::Writer;

    use super::*;

    struct Library(PathBuf);

    impl Library {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("tooloud-ties-{}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path)
        }

        fn host(&self, ending: char) -> Host {
            Host::preview(format!("87654321-89ab-4def-8123-456789abcde{ending}"))
                .unwrap()
                .with_preview_library(self.0.clone())
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn project(host: &mut Host, page: &Json, mut action: Json) -> Json {
        action["call"] = json!("project");
        action["session"] = page["score"]["session"].clone();
        action["revision"] = page["score"]["revision"].clone();
        ok(host, action)
    }

    fn save(host: &mut Host, page: &Json, op: u128) -> Json {
        project(
            host,
            page,
            json!({"action":"save","operation":format!("{op:032x}")}),
        )
    }

    #[test]
    fn managed_ties_survive_save_fresh_reopen_recovery_and_durable_history() {
        let library = Library::new();
        let mut host = library.host('1');
        let blank = open(&mut host);
        let entered = done(
            &mut host,
            edit(
                &blank,
                1,
                vec![fret(&blank, 0, "0", 1, 0), fret(&blank, 0, "1", 1, 0)],
            ),
        )["page"]
            .clone();
        let saved = save(&mut host, &entered, 2);
        let id = &saved["project"]["id"];
        assert_eq!(saved["project"]["dirty"], false);
        let separate = read(&mut host, &entered, window(1, 4));
        let from = tone(&separate, 0, 0, 1);
        let to = tone(&separate, 0, 1, 1);
        let add = edit(&separate, 3, vec![tie(&from["note"], &to["note"], true)]);
        let linked = done(&mut host, add.clone());
        assert_eq!(done(&mut host, add), linked);
        assert_eq!(linked["page"]["project"]["dirty"], true);
        let duplicate =
            done(&mut host, bar_action(&linked["page"], 4, "duplicate", 1, 1))["page"].clone();
        let copied_head = tone(&duplicate, 1, 0, 1);
        let copied_tail = tone(&duplicate, 1, 1, 1);
        assert_ne!(copied_head["note"], from["note"]);
        assert_ne!(copied_tail["note"], to["note"]);
        assert_eq!(copied_head["tieTo"], copied_tail["note"]);
        assert_eq!(copied_tail["tieFrom"], copied_head["note"]);
        let undone = done(&mut host, submit(&duplicate, 5, json!({"do":"undo"})))["page"].clone();
        assert_eq!(
            undone["score"]["measureCount"],
            separate["score"]["measureCount"]
        );
        assert_eq!(undone["canRedo"], true);
        let redone = done(&mut host, submit(&undone, 6, json!({"do":"redo"})))["page"].clone();
        let redone = read(&mut host, &redone, window(1, 4));
        assert_eq!(tone(&redone, 1, 0, 1), copied_head);
        assert_eq!(tone(&redone, 1, 1, 1), copied_tail);
        assert_eq!(save(&mut host, &redone, 7)["project"]["dirty"], false);
        drop(host);

        let mut fresh = library.host('2');
        let blank = open(&mut fresh);
        let opened = project(&mut fresh, &blank, json!({"action":"open","id":id}));
        assert_eq!(opened["kind"], "opened");
        let page = &opened["page"];
        assert_eq!(page["canUndo"], false);
        assert_eq!(page["project"]["dirty"], false);
        assert_eq!(
            holds(&mut fresh, page, 48_000),
            [json!([64, 0, 48_000]), json!([64, 96_000, 144_000])]
        );
        let untied = toggle(
            &mut fresh,
            page,
            8,
            tone(page, 0, 0, 1),
            tone(page, 0, 1, 1),
            false,
        );
        assert_eq!(untied["project"]["dirty"], true);
        drop(fresh);

        let mut recovered_host = library.host('3');
        let blank = open(&mut recovered_host);
        let offer = project(
            &mut recovered_host,
            &blank,
            json!({"action":"open","id":id}),
        );
        assert_eq!(offer["kind"], "recovery");
        assert_eq!(offer["hasSaved"], true);
        let recovered = project(
            &mut recovered_host,
            &blank,
            json!({
                "action":"recover","id":id,"token":offer["token"]
            }),
        );
        let page = &recovered["page"];
        assert_eq!(page["project"]["dirty"], true);
        assert_eq!(page["canUndo"], false);
        assert!(tone(page, 0, 0, 1).get("tieTo").is_none());
        assert_eq!(tone(page, 1, 0, 1)["tieTo"], tone(page, 1, 1, 1)["note"]);
        assert_eq!(
            holds(&mut recovered_host, page, 48_000),
            [
                json!([64, 0, 24_000]),
                json!([64, 24_000, 48_000]),
                json!([64, 96_000, 144_000])
            ]
        );
        assert_eq!(
            save(&mut recovered_host, page, 9)["project"]["dirty"],
            false
        );
        drop(recovered_host);

        let writer = Writer::open(library.0.join(id.as_str().unwrap())).unwrap();
        let versions = writer.versions(None, 4).unwrap();
        let tie_counts: Vec<_> = versions
            .iter()
            .map(|&id| {
                writer
                    .version(id)
                    .unwrap()
                    .project
                    .score()
                    .unwrap()
                    .ties()
                    .len()
            })
            .collect();
        assert_eq!(tie_counts, [0, 2, 1]);
    }
}

#[test]
fn removing_the_exact_incoming_edge_at_the_window_start_keeps_the_rest_of_the_chain() {
    let mut host = Host::default();
    let duo = ok(
        &mut host,
        json!({"call":"open","score":"guitarDuo","page":window(1,4)}),
    );
    let other_staff = duo["score"]["parts"][1]["staves"][0]["staff"].clone();
    let duo = done(
        &mut host,
        submit(
            &duo,
            1,
            json!({"do":"addVoice","staff":duo["staff"],"voice":4}),
        ),
    )["page"]
        .clone();
    let written = done(
        &mut host,
        edit(
            &duo,
            2,
            vec![
                fret(&duo, 0, "3", 2, 0),
                fret(&duo, 1, "0", 2, 0),
                fret(&duo, 1, "1", 2, 0),
            ],
        ),
    )["page"]
        .clone();
    let first = tone(&written, 0, 3, 2);
    let middle = tone(&written, 1, 0, 2);
    let tail = tone(&written, 1, 1, 2);
    let one_edge = toggle(&mut host, &written, 3, first, middle, true);
    let chain = toggle(&mut host, &one_edge, 4, middle, tail, true);
    let (a, b, c) = (&first["note"], &middle["note"], &tail["note"]);
    let right_window = window(2, 4);
    let right = read(&mut host, &chain, right_window.clone());
    assert_eq!(right["score"]["measures"][0]["number"], 2);
    assert_eq!(tone(&right, 0, 0, 2)["tieFrom"], *a);
    assert_eq!(tone(&right, 0, 0, 2)["tieTo"], *c);
    assert_eq!(tone(&right, 0, 1, 2)["tieFrom"], *b);

    let in_window = |before: &Json, op, action, window: &Json| {
        let mut call = submit(before, op, action);
        call["page"] = window.clone();
        call
    };
    let edited = |before: &Json, op, edge: Json, window: &Json| {
        in_window(before, op, json!({"do":"edit","edits":[edge]}), window)
    };
    for edge in [tie(a, b, true), tie(a, c, false)] {
        refusal(
            &mut host,
            &right,
            edited(&right, 5, edge, &right_window),
            "tieSourceUnavailable",
        );
    }
    let mut wrong_voice = right_window.clone();
    wrong_voice["voice"] = json!(4);
    let mut wrong_staff = right_window.clone();
    wrong_staff["staff"] = other_staff;
    for area in [wrong_voice, wrong_staff, window(3, 4)] {
        let elsewhere = read(&mut host, &right, area.clone());
        refusal(
            &mut host,
            &elsewhere,
            edited(&right, 5, tie(a, b, false), &area),
            "tieSourceUnavailable",
        );
    }

    let remove = edited(&right, 5, tie(a, b, false), &right_window);
    let removed = done(&mut host, remove.clone());
    let split = &removed["page"];
    assert_eq!(split["caret"], right["caret"]);
    assert_eq!(split["score"]["measures"], right["score"]["measures"]);
    assert!(tone(split, 0, 0, 2).get("tieFrom").is_none());
    assert_eq!(tone(split, 0, 0, 2)["tieTo"], *c);
    assert_eq!(tone(split, 0, 1, 2)["tieFrom"], *b);

    let visible = read(&mut host, split, window(1, 4));
    assert!(tone(&visible, 0, 3, 2).get("tieTo").is_none());
    for rate in [44_100, 48_000] {
        let pitch = |notes: Vec<Json>| {
            notes
                .into_iter()
                .filter(|hold| hold[0] == 59)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            pitch(holds(&mut host, split, rate)),
            [
                json!([59, 3 * rate / 2, 2 * rate]),
                json!([59, 2 * rate, 3 * rate])
            ]
        );
    }

    let stale = ok(
        &mut host,
        edited(&right, 6, tie(b, c, false), &right_window),
    );
    assert_eq!(stale["reply"]["result"], "stale");
    assert_eq!(stale["page"], *split);
    let undone = done(
        &mut host,
        in_window(split, 6, json!({"do":"undo"}), &right_window),
    )["page"]
        .clone();
    assert_eq!(undone["score"]["parts"], right["score"]["parts"]);
    assert_eq!(undone["canRedo"], true);
    let retried = done(&mut host, remove);
    assert_eq!(retried["reply"], removed["reply"]);
    assert_eq!(retried["page"], undone);
    let redone = done(
        &mut host,
        in_window(&undone, 7, json!({"do":"redo"}), &right_window),
    )["page"]
        .clone();
    assert_eq!(redone["score"]["parts"], split["score"]["parts"]);
    assert_eq!(redone["canRedo"], false);
    for enabled in [false, true] {
        refusal(
            &mut host,
            &redone,
            edited(&redone, 8, tie(a, b, enabled), &right_window),
            "tieSourceUnavailable",
        );
    }

    let untied = done(
        &mut host,
        edited(&redone, 8, tie(b, c, false), &right_window),
    )["page"]
        .clone();
    assert!(tone(&untied, 0, 0, 2).get("tieTo").is_none());
    assert!(tone(&untied, 0, 1, 2).get("tieFrom").is_none());
}
