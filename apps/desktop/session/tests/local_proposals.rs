use librecompose_desktop_session::{
    Host, Pitch,
    proposal::{Access, Candidate, Error, Permit, Status},
};
use librecompose_project_core::FrettedArticulation;
use serde_json::{Value as Json, json};

fn call(host: &mut Host, request: Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn ok(host: &mut Host, request: Json) -> Json {
    let answer = call(host, request);
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn op(id: u128) -> String {
    format!("{id:032x}")
}

fn page_request() -> Json {
    json!({"first":1,"count":4,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn open(host: &mut Host, id: u128) -> Json {
    example(host, id, "guitarDuo")
}

fn example(host: &mut Host, id: u128, score: &str) -> Json {
    ok(
        host,
        json!({
            "call":"open","score":score,"documentOperation":op(id),"page":page_request()
        }),
    )
}

fn read(host: &mut Host, page: &Json) -> Json {
    ok(
        host,
        json!({"call":"read","session":session(page),"page":page_request()}),
    )
}

fn intent(page: &Json, id: u128, action: Json) -> Json {
    json!({
        "call":"submit","page":page_request(),
        "intent":{"session":session(page),"expected":page["score"]["revision"],
                  "operation":op(id),"action":action}
    })
}

fn done(host: &mut Host, request: Json) -> Json {
    let result = ok(host, request);
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result["page"].clone()
}

fn session(page: &Json) -> &str {
    page["score"]["session"].as_str().unwrap()
}

fn revision(page: &Json) -> u64 {
    page["score"]["revision"].as_str().unwrap().parse().unwrap()
}

fn cell(page: &Json, part: usize, index: usize) -> &Json {
    &page["score"]["parts"][part]["staves"][0]["bars"][0]["voices"][0]["cells"][index]
}

fn name(page: &Json, part: usize) -> &str {
    cell(page, part, 0)["notes"][0]["note"].as_str().unwrap()
}

fn refret(page: &Json, id: u128, part: usize, fret: u8) -> Json {
    intent(
        page,
        id,
        json!({"do":"edit","edits":[
            {"do":"changeFret","note":name(page, part),"stop":{"string":1,"fret":fret}}
        ]}),
    )
}

fn first_preview_key(host: &mut Host, page: &Json) -> Json {
    let plan = ok(
        host,
        json!({
            "call": "preview", "session": session(page),
            "revision": page["score"]["revision"], "rate": 48_000
        }),
    );
    let part = &page["score"]["parts"][0]["part"];
    plan["holds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|hold| hold["part"] == *part && hold["start"] == 0)
        .expect("the first attack of the refretted part")["key"]
        .clone()
}

#[test]
fn a_refret_review_distinguishes_the_stop_from_the_performed_attack() {
    for (mark, from, to, stopped, performed, touch) in [
        (None, 12, 7, [76, 71], [76, 71], [None, None]),
        (
            Some("naturalHarmonic"),
            12,
            7,
            [76, 71],
            [76, 83],
            [Some(12), Some(7)],
        ),
        (
            Some("artificialHarmonic"),
            1,
            2,
            [65, 66],
            [77, 78],
            [Some(13), Some(14)],
        ),
    ] {
        let start = |host: &mut Host| {
            let page = open(host, 100);
            let page = done(host, refret(&page, 1, 0, from));
            if let Some(mark) = mark {
                let edit = intent(
                    &page,
                    2,
                    json!({"do":"edit","edits":[
                        {"do":"setArticulation","note":name(&page, 0),"articulation":mark,"enabled":true}
                    ]}),
                );
                return done(host, edit);
            }
            page
        };
        let mut host = Host::default();
        let original = start(&mut host);
        let before_key = first_preview_key(&mut host, &original);
        let permit = host
            .grant_refret(
                session(&original),
                revision(&original),
                name(&original, 0),
                Access::ReadAndPropose,
            )
            .unwrap();
        let mut caller = host.refret_caller(&permit).unwrap();
        assert_eq!(caller.read(name(&original, 0)).unwrap().midi, stopped[0]);
        assert_eq!(caller.read(name(&original, 1)), Err(Error::Unavailable));
        if mark == Some("naturalHarmonic") {
            assert!(matches!(
                caller.propose(8, revision(&original), name(&original, 0), 8),
                Err(Error::InvalidRefret)
            ));
        }
        let candidate = caller
            .propose(9, revision(&original), name(&original, 0), to)
            .unwrap();
        let review = host.review_refret(&candidate).unwrap();
        assert_eq!([review.before().midi, review.after().midi], stopped);
        assert_eq!(read(&mut host, &original), original);
        host.approve_refret(&candidate, &review, 10, revision(&original))
            .unwrap();
        let applied = read(&mut host, &original);
        let after_key = first_preview_key(&mut host, &applied);
        assert_eq!([before_key, after_key], performed.map(|key| json!(key)));
        let attacks = [review.before_attack(), review.after_attack()];
        assert_eq!(attacks.map(|attack| attack.key), performed, "{mark:?}");
        assert_eq!(
            attacks.map(|attack| attack.touch.map(|fret| fret.get())),
            touch
        );
        let articulation = match mark {
            Some("naturalHarmonic") => Some(FrettedArticulation::NaturalHarmonic),
            Some("artificialHarmonic") => Some(FrettedArticulation::ArtificialHarmonic),
            None => None,
            _ => unreachable!(),
        };
        assert_eq!(attacks.map(|attack| attack.articulation), [articulation; 2]);

        let mut manual_host = Host::default();
        let manual_basis = start(&mut manual_host);
        let manual = done(&mut manual_host, refret(&manual_basis, 10, 0, to));
        assert_eq!(applied["score"]["parts"], manual["score"]["parts"]);
        assert_eq!(name(&applied, 0), name(&original, 0));
        let undone = done(&mut host, intent(&applied, 11, json!({"do":"undo"})));
        assert_eq!(undone["score"]["parts"], original["score"]["parts"]);
    }
}

#[test]
fn one_reviewed_refret_uses_the_same_score_and_history_as_manual_editing() {
    let mut host = Host::default();
    let opening = open(&mut host, 100);
    let opening = done(&mut host, copy_bar(&opening, 102));
    assert!(opening["clipboard"]["token"].is_string());
    assert_eq!(revision(&opening), 1);
    let permit = host
        .grant_refret(
            session(&opening),
            1,
            name(&opening, 0),
            Access::ReadAndPropose,
        )
        .unwrap();
    let (a, b) = {
        let mut caller = host.refret_caller(&permit).unwrap();
        let viewed = caller.read(name(&opening, 0)).unwrap();
        assert_eq!((viewed.string, viewed.fret, viewed.midi), (1, 0, 64));
        assert_eq!(
            serde_json::to_value(Pitch::from(viewed.written)).unwrap(),
            json!({"step":"E","alteration":0,"octave":5})
        );
        assert_eq!(caller.read(name(&opening, 1)), Err(Error::Unavailable));
        let a = caller.propose(201, 1, name(&opening, 0), 2).unwrap();
        let b = caller.propose(202, 1, name(&opening, 0), 3).unwrap();
        assert_eq!(caller.status(&a), Ok(Status::Open));
        (a, b)
    };
    let review_b = host.review_refret(&b).unwrap();
    assert_eq!(
        serde_json::to_value(Pitch::from(review_b.after().written)).unwrap(),
        json!({"step":"G","alteration":0,"octave":5})
    );
    assert_eq!(review_b.after().midi, 67);
    assert_eq!(read(&mut host, &opening), opening);
    let other_edit = refret(&opening, 301, 1, 5);
    let other = done(&mut host, other_edit.clone());
    {
        let mut caller = host.refret_caller(&permit).unwrap();
        assert_eq!(caller.propose(201, 1, name(&opening, 0), 2), Ok(a.clone()));
        assert_eq!(
            caller.propose(203, 1, name(&opening, 0), 4),
            Err(Error::Stale)
        );
        assert_eq!(caller.read(name(&opening, 0)).unwrap().midi, 64);
    }
    let review_a = host.review_refret(&a).unwrap();
    assert_eq!(review_a.before().midi, 64);
    assert_eq!(review_a.after().midi, 66);
    assert_eq!(
        host.approve_refret(&a, &review_a, 401, 1),
        Err(Error::Stale)
    );
    assert_eq!(read(&mut host, &opening), other);

    let receipt = host.approve_refret(&a, &review_a, 401, 2).unwrap();
    let applied = read(&mut host, &opening);
    assert_eq!(receipt.revision, 3);
    assert_eq!(applied["lastOperation"], op(401));
    assert_eq!(applied["scratchDirty"], true);
    assert_eq!(applied["clipboard"], opening["clipboard"]);
    assert_eq!(applied["canUndo"], true);
    assert_eq!(applied["canRedo"], false);
    assert_eq!(cell(&applied, 1, 0), cell(&other, 1, 0));
    assert_eq!(cell(&applied, 1, 0)["notes"][0]["midi"], 69);
    assert_eq!(cell(&applied, 1, 1)["notes"][0]["midi"], 64);
    let mut expected = cell(&opening, 0, 0).clone();
    expected["notes"][0]["written"] = json!({"step":"F","alteration":1,"octave":5});
    expected["notes"][0]["sounding"] = json!({"step":"F","alteration":1,"octave":4});
    expected["notes"][0]["stop"]["fret"] = json!(2);
    expected["notes"][0]["midi"] = json!(66);
    assert_eq!(*cell(&applied, 0, 0), expected);
    assert_eq!(
        host.approve_refret(&b, &review_b, 402, 3),
        Err(Error::Stale)
    );

    let back = done(&mut host, intent(&applied, 402, json!({"do":"undo"})));
    assert_eq!(back["score"]["parts"], other["score"]["parts"]);
    assert_eq!(back["canRedo"], true);
    assert_eq!(
        host.approve_refret(&b, &review_b, 403, 4),
        Err(Error::Stale)
    );
    assert_eq!(host.approve_refret(&a, &review_a, 401, 2), Ok(receipt));
    let mut caller = host.refret_caller(&permit).unwrap();
    assert_eq!(caller.propose(201, 1, name(&opening, 0), 2), Ok(a));
    assert_eq!(caller.propose(202, 1, name(&opening, 0), 3), Ok(b));
    assert_eq!(done(&mut host, other_edit), back);
    let redo = done(&mut host, intent(&back, 403, json!({"do":"redo"})));
    assert_eq!(redo["score"]["parts"], applied["score"]["parts"]);
    let undo_a = done(&mut host, intent(&redo, 404, json!({"do":"undo"})));
    let undo_b = done(&mut host, intent(&undo_a, 405, json!({"do":"undo"})));
    assert_eq!(undo_b["score"]["parts"], opening["score"]["parts"]);
    assert_eq!(undo_b["scratchDirty"], false);

    let mut manual_host = Host::default();
    let manual = open(&mut manual_host, 100);
    let manually = done(&mut manual_host, refret(&manual, 501, 0, 2));
    assert_eq!(cell(&applied, 0, 0), cell(&manually, 0, 0));
}

fn edit(page: &Json, id: u128, edits: Vec<Json>) -> Json {
    intent(page, id, json!({"do":"edit","edits":edits}))
}

fn grant(host: &mut Host, page: &Json) -> Permit {
    host.grant_refret(
        session(page),
        revision(page),
        name(page, 0),
        Access::ReadAndPropose,
    )
    .unwrap()
}

fn offer(host: &mut Host, permit: &Permit, page: &Json, id: u128, fret: u8) -> Candidate {
    host.refret_caller(permit)
        .unwrap()
        .propose(id, revision(page), name(page, 0), fret)
        .unwrap()
}

fn insert_fret(page: &Json, bar: usize, onset: &str, string: u8, fret: u8) -> Json {
    json!({
        "do":"insertFret",
        "at":{"staff":page["staff"],"voice":1,
              "measure":page["score"]["measures"][bar]["measure"],"onset":onset},
        "value":{"base":"quarter","dots":0},"stop":{"string":string,"fret":fret}
    })
}

#[test]
fn a_read_only_grant_and_an_edit_grant_reveal_only_the_named_chord_tone() {
    let mut host = Host::default();
    let opening = open(&mut host, 100);
    let add = edit(
        &opening,
        101,
        vec![json!({
            "do":"addFret","event":cell(&opening, 0, 0)["event"],"stop":{"string":2,"fret":1}
        })],
    );
    let chord = done(&mut host, add);
    let main = name(&chord, 0);
    let sibling = cell(&chord, 0, 0)["notes"][1]["note"].as_str().unwrap();
    assert_eq!(cell(&chord, 0, 0)["notes"][1]["midi"], 60);
    assert_eq!(cell(&chord, 0, 0)["notes"][1]["stop"]["string"], 2);
    let permit = grant(&mut host, &chord);
    let a = offer(&mut host, &permit, &chord, 201, 2);
    {
        let mut caller = host.refret_caller(&permit).unwrap();
        assert_eq!(format!("{caller:?}"), "Caller { .. }");
        assert_eq!(format!("{permit:?}"), "Permit { .. }");
        assert_eq!(format!("{a:?}"), "Candidate { .. }");
        let known = caller.read(main).unwrap();
        let debug = format!("{known:?}");
        assert!(!debug.contains(main) && !debug.contains(sibling));
        for hidden in [sibling, name(&chord, 1), "s1n9000", "é", &"x".repeat(97)] {
            assert_eq!(caller.read(hidden), Err(Error::Unavailable));
            for id in [201, 202] {
                assert_eq!(caller.propose(id, 2, hidden, 3), Err(Error::Unavailable));
            }
        }
        assert_eq!(caller.propose(201, 1, main, 2), Err(Error::Conflict));
        assert_eq!(caller.propose(201, 2, main, 4), Err(Error::Conflict));
        assert_eq!(caller.propose(202, 1, main, 2), Err(Error::Stale));
        assert_eq!(caller.propose(0, 2, main, 2), Err(Error::InvalidOperation));
        assert_eq!(caller.propose(202, 2, main, 0), Err(Error::InvalidRefret));
        assert_eq!(caller.propose(202, 2, main, 255), Err(Error::InvalidRefret));
        assert!(caller.propose(202, 2, main, 3).is_ok());
    }
    assert_eq!(
        host.grant_refret(&"s".repeat(97), 2, main, Access::ReadAndPropose),
        Err(Error::Unavailable)
    );
    assert_eq!(host.review_refret(&a).unwrap().after().midi, 66);
    assert_eq!(read(&mut host, &chord), chord);
    let read_only = host
        .grant_refret(session(&chord), 2, main, Access::ReadOnly)
        .unwrap();
    {
        let mut caller = host.refret_caller(&read_only).unwrap();
        assert_eq!(caller.read(main).unwrap().midi, 64);
        assert_eq!(caller.propose(201, 2, main, 2), Err(Error::Unavailable));
        assert_eq!(caller.status(&a), Err(Error::Unavailable));
        assert_eq!(caller.discard(&a), Err(Error::Unavailable));
    }
    let valid = host
        .grant_refret(session(&chord), 2, sibling, Access::ReadAndPropose)
        .unwrap();
    let mut caller = host.refret_caller(&valid).unwrap();
    assert_eq!(caller.read(sibling).unwrap().midi, 60);
    let b = caller.propose(201, 2, sibling, 3).unwrap();
    let review = host.review_refret(&b).unwrap();
    assert_eq!((review.before().string, review.after().midi), (2, 62));
    assert_eq!(read(&mut host, &chord), chord);
    let independent_part = host
        .grant_refret(session(&chord), 2, name(&chord, 1), Access::ReadOnly)
        .unwrap();
    assert_eq!(
        host.refret_caller(&independent_part)
            .unwrap()
            .read(name(&chord, 1))
            .unwrap()
            .midi,
        64
    );
}

#[test]
fn a_capo_keeps_manual_and_reviewed_spelling_and_fret_in_agreement() {
    let mut host = Host::default();
    let a = open(&mut host, 100);
    let b = open(&mut host, 101);
    let capo = |page: &Json| {
        edit(
            page,
            201,
            vec![json!({
                "do":"setCapo","part":page["score"]["parts"][0]["part"],
                "capo":2,"preserve":"frets","choices":[]
            })],
        )
    };
    let at_capo_a = done(&mut host, capo(&a));
    let at_capo_b = done(&mut host, capo(&b));
    let permit = grant(&mut host, &at_capo_a);
    let requested = offer(&mut host, &permit, &at_capo_a, 401, 3);
    let review = host.review_refret(&requested).unwrap();
    assert_eq!((review.before().fret, review.before().midi), (0, 66));
    assert_eq!((review.after().fret, review.after().midi), (3, 69));
    assert_eq!(
        serde_json::to_value(Pitch::from(review.after().written)).unwrap(),
        json!({"step":"A","alteration":0,"octave":5})
    );
    host.approve_refret(&requested, &review, 301, 2).unwrap();
    let approved = read(&mut host, &a);
    let manual = done(&mut host, refret(&at_capo_b, 301, 0, 3));
    let mut expected = cell(&manual, 0, 0).clone();
    expected["event"] = cell(&approved, 0, 0)["event"].clone();
    expected["notes"][0]["note"] = json!(name(&at_capo_a, 0));
    assert_eq!(*cell(&approved, 0, 0), expected);
}

#[test]
fn review_replacement_and_withdrawal_are_explicit_and_never_clear_redo() {
    let mut host = Host::default();
    let opening = open(&mut host, 100);
    let other = done(&mut host, refret(&opening, 101, 1, 5));
    done(&mut host, intent(&other, 102, json!({"do":"undo"})));
    let back = read(&mut host, &opening);
    let permit = grant(&mut host, &back);
    let accepted = offer(&mut host, &permit, &back, 201, 2);
    let withdrawn = offer(&mut host, &permit, &back, 202, 3);
    let rejected_review = host.review_refret(&withdrawn).unwrap();
    let replaced = host.review_refret(&accepted).unwrap();
    let valid = host.review_refret(&accepted).unwrap();
    assert_eq!(
        host.approve_refret(&accepted, &replaced, 301, 3),
        Err(Error::InvalidReview)
    );
    assert_eq!(
        host.approve_refret(&accepted, &rejected_review, 301, 3),
        Err(Error::InvalidReview)
    );
    assert_eq!(
        host.approve_refret(&accepted, &valid, 0, 3),
        Err(Error::InvalidOperation)
    );
    assert_eq!(host.reject_refret(&withdrawn), Ok(Status::Discarded));
    assert_eq!(host.reject_refret(&withdrawn), Ok(Status::Discarded));
    assert_eq!(
        host.review_refret(&withdrawn).unwrap_err(),
        Error::Withdrawn
    );
    assert_eq!(
        host.approve_refret(&withdrawn, &rejected_review, 301, 3),
        Err(Error::Withdrawn)
    );
    {
        let mut caller = host.refret_caller(&permit).unwrap();
        assert_eq!(
            caller.propose(202, 3, name(&back, 0), 3),
            Ok(withdrawn.clone())
        );
        assert_eq!(caller.status(&withdrawn), Ok(Status::Discarded));
        assert_eq!(caller.discard(&withdrawn), Ok(Status::Discarded));
        assert_eq!(caller.status(&accepted), Ok(Status::Open));
        let cancelled = caller.propose(203, 3, name(&back, 0), 4).unwrap();
        assert_eq!(caller.discard(&cancelled), Ok(Status::Discarded));
    }
    assert_eq!(read(&mut host, &back), back);
    assert_eq!(back["canRedo"], true);
    let receipt = host.approve_refret(&accepted, &valid, 301, 3).unwrap();
    assert_ne!(receipt.transaction, 0);
    assert_eq!(
        host.approve_refret(&accepted, &valid, 301, 4),
        Err(Error::Conflict)
    );
    assert_eq!(
        host.approve_refret(&accepted, &replaced, 301, 3),
        Err(Error::Conflict)
    );
    assert_eq!(
        host.approve_refret(&accepted, &valid, 302, 4),
        Err(Error::Consumed)
    );
    assert_eq!(host.reject_refret(&accepted), Err(Error::Consumed));
    let mut caller = host.refret_caller(&permit).unwrap();
    assert_eq!(caller.status(&accepted), Ok(Status::Approved));
    assert_eq!(caller.discard(&accepted), Err(Error::Consumed));
    assert_eq!(caller.propose(201, 3, name(&back, 0), 2), Ok(accepted));
    assert_eq!(caller.propose(204, 3, name(&back, 0), 5), Err(Error::Stale));
    assert_eq!(caller.read(name(&back, 0)).unwrap().midi, 64);
}

#[test]
fn undo_does_not_restore_review_dependencies_of_a_relevant_manual_edit() {
    let mut host = Host::default();
    let opening = open(&mut host, 100);
    let permit = grant(&mut host, &opening);
    let choice = offer(&mut host, &permit, &opening, 101, 2);
    let review = host.review_refret(&choice).unwrap();
    let changed = done(&mut host, refret(&opening, 201, 0, 4));
    let back = done(&mut host, intent(&changed, 202, json!({"do":"undo"})));
    assert_eq!(back["score"]["parts"], opening["score"]["parts"]);
    assert_eq!(back["canRedo"], true);
    assert_eq!(
        host.approve_refret(&choice, &review, 203, 3),
        Err(Error::Stale)
    );
    assert_eq!(host.review_refret(&choice).unwrap_err(), Error::Stale);
    assert_eq!(read(&mut host, &opening), back);
    let fresh = grant(&mut host, &back);
    let choice = offer(&mut host, &fresh, &back, 101, 2);
    let review = host.review_refret(&choice).unwrap();
    assert_eq!(
        host.approve_refret(&choice, &review, 203, 3)
            .unwrap()
            .revision,
        4
    );
}

#[test]
fn permit_generations_are_bound_to_the_actual_host_and_tab() {
    let mut host = Host::default();
    let mut foreign_host = Host::default();
    let a = open(&mut host, 100);
    let equal_names = open(&mut foreign_host, 100);
    assert_eq!(a, equal_names);
    let b = open(&mut host, 101);
    let permit_a = grant(&mut host, &a);
    let permit_b = grant(&mut host, &b);
    let candidate_a = offer(&mut host, &permit_a, &a, 201, 2);
    let candidate_b = offer(&mut host, &permit_b, &b, 201, 2);
    let other = grant(&mut foreign_host, &equal_names);
    let other_candidate = offer(&mut foreign_host, &other, &equal_names, 201, 2);
    let other_review = foreign_host.review_refret(&other_candidate).unwrap();
    assert_ne!(candidate_a, other_candidate);
    assert_eq!(
        foreign_host.refret_caller(&permit_a).unwrap_err(),
        Error::Unavailable
    );
    assert_eq!(
        host.review_refret(&other_candidate).unwrap_err(),
        Error::Unavailable
    );
    assert_eq!(
        host.approve_refret(&candidate_a, &other_review, 301, 1),
        Err(Error::InvalidReview)
    );
    assert_eq!(
        host.refret_caller(&permit_b).unwrap().status(&candidate_a),
        Err(Error::Unavailable)
    );
    assert_eq!(
        host.grant_refret(session(&a), 1, name(&b, 0), Access::ReadAndPropose),
        Err(Error::Unavailable)
    );
    let obsolete = host.review_refret(&candidate_a).unwrap();
    let replacement = grant(&mut host, &a);
    let candidate = offer(&mut host, &replacement, &a, 201, 2);
    assert_eq!(host.revoke_refret(&permit_a), Err(Error::Unavailable));
    assert_eq!(
        host.refret_caller(&permit_a).unwrap_err(),
        Error::Unavailable
    );
    assert_eq!(
        host.approve_refret(&candidate_a, &obsolete, 301, 1),
        Err(Error::Unavailable)
    );
    assert_eq!(host.review_refret(&candidate).unwrap().after().midi, 66);
    assert_eq!(host.review_refret(&candidate_b).unwrap().after().midi, 66);
    host.revoke_refret(&replacement).unwrap();
    assert_eq!(
        host.refret_caller(&replacement).unwrap_err(),
        Error::Unavailable
    );
    assert_eq!(host.reject_refret(&candidate), Err(Error::Unavailable));
    assert_eq!(
        host.refret_caller(&permit_b).unwrap().status(&candidate_b),
        Ok(Status::Open)
    );
    assert_eq!(read(&mut host, &a), a);
    assert_eq!(read(&mut host, &b), b);
}

#[test]
fn grant_and_work_quotas_count_retired_and_refused_resources_and_keep_exact_retries() {
    let mut host = Host::default();
    let opening = open(&mut host, 100);
    let mut permit = grant(&mut host, &opening);
    let mut caller = host.refret_caller(&permit).unwrap();
    let note = name(&opening, 0);
    // This reaches core validation after work open and each refusal releases its version.
    assert_eq!(caller.propose(200, 1, note, 255), Err(Error::InvalidRefret));
    for _ in 0..6 {
        let a = offer(&mut host, &permit, &opening, 201, 2);
        let b = offer(&mut host, &permit, &opening, 202, 3);
        let mut caller = host.refret_caller(&permit).unwrap();
        assert_eq!(caller.propose(203, 1, note, 4), Err(Error::Limit));
        assert_eq!(caller.propose(201, 1, note, 2), Ok(a.clone()));
        assert_eq!(caller.discard(&a), Ok(Status::Discarded));
        assert_eq!(caller.status(&b), Ok(Status::Open));
        permit = grant(&mut host, &opening);
    }
    assert_eq!(
        host.refret_caller(&permit)
            .unwrap()
            .propose(200, 1, note, 255),
        Err(Error::InvalidRefret)
    );
    host.revoke_refret(&permit).unwrap();
    let permit = grant(&mut host, &opening);
    let a = offer(&mut host, &permit, &opening, 201, 2);
    let b = offer(&mut host, &permit, &opening, 202, 3);
    assert_eq!(
        host.grant_refret(session(&opening), 1, note, Access::ReadOnly),
        Err(Error::Limit)
    );
    assert_eq!(host.reject_refret(&b), Ok(Status::Discarded));
    let mut caller = host.refret_caller(&permit).unwrap();
    assert_eq!(caller.propose(202, 1, note, 3), Ok(b));
    assert_eq!(caller.propose(203, 1, note, 4), Err(Error::Limit));
    assert_eq!(caller.propose(201, 1, note, 4), Err(Error::Conflict));
    assert_eq!(caller.propose(201, 1, "s1n999", 2), Err(Error::Unavailable));
    let review = host.review_refret(&a).unwrap();
    let receipt = host.approve_refret(&a, &review, 301, 1).unwrap();
    assert_eq!(host.approve_refret(&a, &review, 301, 1), Ok(receipt));
}

#[test]
fn a_refused_review_replacement_at_the_quota_preserves_the_latest_review() {
    let mut host = Host::default();
    let opening = open(&mut host, 100);
    let retired = grant(&mut host, &opening);
    let initial = offer(&mut host, &retired, &opening, 201, 2);
    for _ in 0..16 {
        host.review_refret(&initial).unwrap();
    }
    let permit = grant(&mut host, &opening);
    let pending = offer(&mut host, &permit, &opening, 201, 2);
    for _ in 0..15 {
        host.review_refret(&pending).unwrap();
    }
    let review = host.review_refret(&pending).unwrap();
    assert_eq!(host.review_refret(&pending).unwrap_err(), Error::Limit);
    assert_eq!(read(&mut host, &opening), opening);
    assert_eq!(
        host.approve_refret(&pending, &review, 301, 1)
            .unwrap()
            .revision,
        2
    );
}

#[test]
fn grant_refuses_legacy_non_fretted_removed_and_cross_bar_tied_notes() {
    let mut legacy = Host::default();
    let a = ok(
        &mut legacy,
        json!({"call":"open","score":"guitarDuo","page":page_request()}),
    );
    assert_eq!(
        legacy.grant_refret(session(&a), 1, name(&a, 0), Access::ReadOnly),
        Err(Error::Unavailable)
    );

    let mut host = Host::default();
    let piano = example(&mut host, 100, "piano");
    assert_eq!(cell(&piano, 0, 0)["notes"][0]["midi"], 74);
    assert_eq!(
        host.grant_refret(session(&piano), 1, name(&piano, 0), Access::ReadOnly),
        Err(Error::Unavailable)
    );
    let opening = open(&mut host, 101);
    let removed = done(
        &mut host,
        edit(
            &opening,
            201,
            vec![json!({"do":"deleteEvent","event":cell(&opening, 0, 0)["event"]})],
        ),
    );
    assert_eq!(
        host.grant_refret(session(&removed), 2, name(&opening, 0), Access::ReadOnly),
        Err(Error::Unavailable)
    );
    let blank = example(&mut host, 102, "guitar");
    let entered = done(
        &mut host,
        edit(
            &blank,
            201,
            vec![
                insert_fret(&blank, 0, "3", 1, 0),
                insert_fret(&blank, 1, "0", 1, 0),
            ],
        ),
    );
    let source = &cell(&entered, 0, 3)["notes"][0]["note"];
    let target = &entered["score"]["parts"][0]["staves"][0]["bars"][1]["voices"][0]["cells"][0]["notes"]
        [0]["note"];
    let source_name = source.as_str().unwrap();
    let target_name = target.as_str().unwrap();
    for note in [source_name, target_name] {
        assert!(
            host.grant_refret(session(&entered), 1, note, Access::ReadAndPropose)
                .is_ok()
        );
    }
    let tied = done(
        &mut host,
        edit(
            &entered,
            202,
            vec![json!({
                "do":"setTie","from":source,"to":target,"enabled":true
            })],
        ),
    );
    assert_eq!(cell(&tied, 0, 3)["notes"][0]["tieTo"], *target);
    for note in [source_name, target_name] {
        assert_eq!(
            host.grant_refret(session(&tied), 2, note, Access::ReadAndPropose),
            Err(Error::Unavailable)
        );
    }
    assert_eq!(read(&mut host, &tied), tied);
}

fn project(page: &Json, mut action: Json) -> Json {
    action["call"] = json!("project");
    action["session"] = page["score"]["session"].clone();
    action["revision"] = page["score"]["revision"].clone();
    action
}

fn close(page: &Json, id: u128, discard: bool) -> Json {
    project(
        page,
        json!({"action":"closeProject","operation":op(id),"discard":discard}),
    )
}

fn save(page: &Json, id: u128) -> Json {
    project(page, json!({"action":"save","operation":op(id)}))
}

fn error(host: &mut Host, request: Json, reason: &str) {
    let answer = call(host, request);
    assert_eq!(answer["error"]["reason"], reason, "{answer}");
}

fn refused_edit(host: &mut Host, request: Json, reason: &str) {
    let reply = ok(host, request);
    assert_eq!(reply["reply"]["result"], "refused");
    assert_eq!(reply["reply"]["refusal"]["reason"], reason, "{reply}");
}

fn copy_bar(page: &Json, id: u128) -> Json {
    let bar = json!({"measure":page["score"]["measures"][0]["measure"],"number":1});
    intent(
        page,
        id,
        json!({"do":"bars","command":"copy","from":bar,"to":bar}),
    )
}

#[test]
fn editor_copy_save_and_close_reservations_compose_with_approval_retries() {
    let mut host = Host::default();
    let source = open(&mut host, 100);
    let second = open(&mut host, 101);
    let manual_request = refret(&source, 201, 1, 5);
    done(&mut host, manual_request.clone());
    let source = read(&mut host, &source);
    let second = done(&mut host, refret(&second, 201, 0, 7));
    let copy_request = copy_bar(&source, 202);
    let source = done(&mut host, copy_request.clone());
    assert!(source["clipboard"]["token"].is_string());
    let permit = grant(&mut host, &source);
    let candidate = offer(&mut host, &permit, &source, 301, 2);
    let review = host.review_refret(&candidate).unwrap();

    error(&mut host, close(&second, 203, false), "projectDirty");
    error(&mut host, save(&source, 204), "projectLibraryUnavailable");
    for id in 201..=204 {
        assert_eq!(
            host.approve_refret(&candidate, &review, id, 2),
            Err(Error::Conflict)
        );
    }
    error(&mut host, close(&source, 205, false), "projectDirty");
    assert_eq!(
        host.refret_caller(&permit).unwrap().status(&candidate),
        Ok(Status::Open)
    );
    assert_eq!(read(&mut host, &source), source);
    let receipt = host.approve_refret(&candidate, &review, 301, 2).unwrap();

    let live = read(&mut host, &source);
    assert_eq!(live["clipboard"], source["clipboard"]);
    assert_eq!(ok(&mut host, copy_request)["reply"]["result"], "done");
    assert_eq!(ok(&mut host, manual_request)["reply"]["result"], "done");
    refused_edit(&mut host, refret(&live, 301, 0, 4), "operationConflict");
    refused_edit(&mut host, copy_bar(&live, 301), "operationConflict");
    error(&mut host, save(&live, 301), "operationConflict");
    error(&mut host, close(&second, 301, false), "operationConflict");
    error(&mut host, close(&live, 301, false), "operationConflict");
    assert_eq!(
        host.approve_refret(&candidate, &review, 301, 2),
        Ok(receipt)
    );
    assert_eq!(read(&mut host, &source), live);

    // This accepted ID is tab-local for editor calls, including harmless copy.
    assert!(done(&mut host, copy_bar(&second, 301))["clipboard"]["token"].is_string());
    assert_eq!(ok(&mut host, close(&live, 302, true))["kind"], "closed");
    assert_eq!(host.refret_caller(&permit).unwrap_err(), Error::Unavailable);
    assert_eq!(
        host.approve_refret(&candidate, &review, 301, 2),
        Err(Error::Unavailable)
    );
    let replacement = open(&mut host, 103);
    assert_ne!(session(&live), session(&replacement));
    let replacement_permit = grant(&mut host, &replacement);
    assert_eq!(
        host.refret_caller(&replacement_permit)
            .unwrap()
            .status(&candidate),
        Err(Error::Unavailable)
    );
    assert_eq!(
        host.refret_caller(&replacement_permit)
            .unwrap()
            .read(name(&replacement, 0))
            .unwrap()
            .midi,
        64
    );
}

fn upload(host: &mut Host, page: &Json, generation: &str) -> Json {
    let started = ok(
        host,
        json!({
            "call":"importStart","session":session(page),"revision":page["score"]["revision"],
            "generation":generation,"name":"study.musicxml","size":1
        }),
    );
    json!({"call":"importStatus","token":started["token"]})
}

#[test]
fn publication_invalidates_only_its_tabs_choices_and_replay_preserves_new_ones() {
    for same_tab in [true, false] {
        let mut host = Host::default();
        let working = open(&mut host, 100);
        let unrelated = open(&mut host, 101);
        let target = if same_tab { &working } else { &unrelated };
        let permit = grant(&mut host, &working);
        let candidate = offer(&mut host, &permit, &working, 201, 2);
        let review = host.review_refret(&candidate).unwrap();
        let status = upload(&mut host, target, "1");
        assert_eq!(ok(&mut host, status.clone())["state"], "uploading");
        assert_eq!(
            host.approve_refret(&candidate, &review, 301, 0),
            Err(Error::Stale)
        );
        assert_eq!(ok(&mut host, status.clone())["state"], "uploading");
        let receipt = host.approve_refret(&candidate, &review, 301, 1).unwrap();
        if same_tab {
            error(&mut host, status, "staleImport");
            let live = read(&mut host, &working);
            let fresh = upload(&mut host, &live, "2");
            assert_eq!(
                host.approve_refret(&candidate, &review, 301, 1),
                Ok(receipt)
            );
            assert_eq!(ok(&mut host, fresh)["state"], "uploading");
        } else {
            assert_eq!(ok(&mut host, status)["state"], "uploading");
            assert_eq!(read(&mut host, &unrelated), unrelated);
        }
    }
}

#[cfg(unix)]
mod storage {
    use std::{
        fs::{self, DirBuilder},
        os::unix::fs::DirBuilderExt,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    use librecompose_project_core::{
        Measure, MeasureId, Project, ProjectId, TimeSignature, Timeline,
    };
    use librecompose_project_io::Writer;

    use super::*;

    static NEXT_LIBRARY: AtomicU64 = AtomicU64::new(1);

    struct Library(PathBuf);

    impl Library {
        fn new() -> Self {
            loop {
                let serial = NEXT_LIBRARY.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir().join(format!(
                    "tooloud-local-proposals-{}-{serial}",
                    std::process::id()
                ));
                match DirBuilder::new().mode(0o700).create(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                    Err(error) => panic!("create private test library: {error}"),
                }
            }
        }

        fn host(&self) -> Host {
            self.host_for(self.0.clone())
        }

        fn host_for(&self, path: PathBuf) -> Host {
            Host::preview("12345678-9abc-4def-8123-456789abcdef".into())
                .unwrap()
                .with_preview_library(path)
        }

        fn unfinished_slot(&self, id: &str) {
            let path = self.0.join(id);
            DirBuilder::new().mode(0o700).create(&path).unwrap();
            let measure = Measure::with_time_signature(
                MeasureId::new(1).unwrap(),
                TimeSignature::COMMON_TIME,
            );
            let project = Project::new(
                ProjectId::new(1).unwrap(),
                Timeline::new([measure]).unwrap(),
                None,
            )
            .unwrap();
            drop(Writer::create(&path, project, &[]).unwrap());
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn open_slot(page: &Json, id: &Json) -> Json {
        project(page, json!({"action":"open","id":id}))
    }

    #[test]
    fn first_save_fences_exact_approval_replay_and_preserves_history_and_restore_reservation() {
        let library = Library::new();
        let mut host = library.host();
        let opening = open(&mut host, 100);
        let permit = grant(&mut host, &opening);
        let candidate = offer(&mut host, &permit, &opening, 201, 2);
        let review = host.review_refret(&candidate).unwrap();
        let receipt = host.approve_refret(&candidate, &review, 301, 1).unwrap();
        let live = read(&mut host, &opening);

        assert_eq!(
            host.approve_refret(&candidate, &review, 301, 1),
            Ok(receipt)
        );
        let v1 = ok(&mut host, save(&live, 302));
        let managed = read(&mut host, &live);
        assert_eq!(session(&managed), session(&live));
        assert_eq!(revision(&managed), revision(&live));
        assert_eq!(managed["project"]["id"], v1["project"]["id"]);
        assert_eq!(managed["score"]["parts"], live["score"]["parts"]);
        assert_eq!(managed["project"]["dirty"], false);
        assert_eq!(
            host.approve_refret(&candidate, &review, 301, 1),
            Err(Error::Unavailable)
        );
        assert_eq!(host.refret_caller(&permit).unwrap_err(), Error::Unavailable);
        assert_eq!(
            host.grant_refret(
                session(&managed),
                2,
                name(&managed, 0),
                Access::ReadAndPropose
            ),
            Err(Error::Unavailable)
        );

        let undone = done(&mut host, intent(&managed, 303, json!({"do":"undo"})));
        assert_eq!(undone["score"]["parts"], opening["score"]["parts"]);
        let redone = done(&mut host, intent(&undone, 304, json!({"do":"redo"})));
        assert_eq!(redone["score"]["parts"], live["score"]["parts"]);
        let alternate = done(&mut host, refret(&redone, 305, 0, 3));
        let v2 = ok(&mut host, save(&alternate, 306));
        let managed = read(&mut host, &alternate);
        let slot = &v1["project"]["id"];
        let mut restore = project(
            &managed,
            json!({
                "action":"restoreVersion","id":slot,"operation":op(301),
                "source":v1["version"],"head":v2["version"],"page":page_request()
            }),
        );
        error(&mut host, restore.clone(), "operationConflict");
        assert_eq!(read(&mut host, &managed), managed);
        restore["operation"] = json!(op(307));
        let restored = ok(&mut host, restore);
        assert_eq!(restored["kind"], "restored");
        assert_eq!(restored["reply"]["change"]["kind"], "edited");
        assert_eq!(restored["page"]["score"]["parts"], live["score"]["parts"]);
        ok(&mut host, save(&restored["page"], 308));
        let saved = read(&mut host, &managed);
        assert_eq!(ok(&mut host, close(&saved, 309, false))["kind"], "closed");
        drop(host);

        let mut reopened_host = library.host();
        let launcher = open(&mut reopened_host, 400);
        let reopened = ok(&mut reopened_host, open_slot(&launcher, slot))["page"].clone();
        assert_eq!(cell(&reopened, 0, 0)["notes"][0]["midi"], 66);
        assert_eq!(reopened["canUndo"], false);
        assert_eq!(reopened["canRedo"], false);
        assert_eq!(
            reopened_host.approve_refret(&candidate, &review, 301, 1),
            Err(Error::Unavailable)
        );
    }

    #[test]
    fn first_save_retires_a_current_unconsumed_choice_at_the_same_revision() {
        let library = Library::new();
        let mut host = library.host();
        let opening = open(&mut host, 100);
        let first = grant(&mut host, &opening);
        let earlier = offer(&mut host, &first, &opening, 201, 2);
        let review = host.review_refret(&earlier).unwrap();
        host.approve_refret(&earlier, &review, 301, 1).unwrap();
        let live = read(&mut host, &opening);
        let permit = grant(&mut host, &live);
        let fresh = offer(&mut host, &permit, &live, 201, 3);
        {
            let mut caller = host.refret_caller(&permit).unwrap();
            assert_eq!(caller.read(name(&live, 0)).unwrap().midi, 66);
            assert_eq!(caller.status(&fresh), Ok(Status::Open));
        }
        let pending = host.review_refret(&fresh).unwrap();
        assert_eq!(pending.after().midi, 67);
        let saved = ok(&mut host, save(&live, 302));
        let managed = read(&mut host, &live);
        assert_eq!(revision(&managed), 2);
        assert_eq!(host.refret_caller(&permit).unwrap_err(), Error::Unavailable);
        assert_eq!(host.review_refret(&fresh).unwrap_err(), Error::Unavailable);
        assert_eq!(host.reject_refret(&fresh), Err(Error::Unavailable));
        assert_eq!(
            host.approve_refret(&fresh, &pending, 303, 2),
            Err(Error::Unavailable)
        );
        assert_eq!(read(&mut host, &live), managed);
        assert_eq!(ok(&mut host, close(&managed, 304, false))["kind"], "closed");
        let launcher = open(&mut host, 101);
        let loaded = ok(&mut host, open_slot(&launcher, &saved["project"]["id"]));
        assert_eq!(cell(&loaded["page"], 0, 0)["notes"][0]["midi"], 66);
    }

    #[test]
    fn save_refused_before_the_fence_keeps_authority_and_failed_adoption_requires_regrant() {
        let library = Library::new();
        let absent = library.0.join("absent");
        for (mut host, reason, retired) in [
            (Host::default(), "projectLibraryUnavailable", false),
            (
                library.host_for(absent.clone()),
                "projectCreationFailed",
                true,
            ),
        ] {
            let opening = open(&mut host, 100);
            let changed = done(&mut host, refret(&opening, 101, 1, 5));
            let permit = grant(&mut host, &changed);
            let pending = offer(&mut host, &permit, &changed, 201, 2);
            let review = host.review_refret(&pending).unwrap();
            let save_request = save(&changed, 301);
            error(&mut host, save_request.clone(), reason);
            error(&mut host, save_request, reason);
            assert_eq!(
                read(&mut host, &opening)["score"]["parts"],
                changed["score"]["parts"]
            );
            if retired {
                assert_eq!(host.refret_caller(&permit).unwrap_err(), Error::Unavailable);
                assert_eq!(
                    host.approve_refret(&pending, &review, 302, 2),
                    Err(Error::Unavailable)
                );
                assert!(!absent.exists());
                let manual = done(&mut host, refret(&changed, 302, 0, 4));
                assert_eq!(cell(&manual, 0, 0)["notes"][0]["midi"], 68);
                let renewed = grant(&mut host, &manual);
                let choice = offer(&mut host, &renewed, &manual, 201, 2);
                let review = host.review_refret(&choice).unwrap();
                assert_eq!(
                    host.approve_refret(&choice, &review, 303, 3)
                        .unwrap()
                        .revision,
                    4
                );
                let applied = read(&mut host, &manual);
                let back = done(&mut host, intent(&applied, 304, json!({"do":"undo"})));
                assert_eq!(back["score"]["parts"], manual["score"]["parts"]);
                assert_eq!(cell(&back, 1, 0)["notes"][0]["midi"], 69);
            } else {
                assert_eq!(
                    host.refret_caller(&permit).unwrap().status(&pending),
                    Ok(Status::Open)
                );
                assert_eq!(
                    host.approve_refret(&pending, &review, 302, 2)
                        .unwrap()
                        .revision,
                    3
                );
            }
        }
    }

    #[test]
    fn recovery_discard_honors_the_approval_reservation_on_a_fresh_same_tab_offer() {
        let library = Library::new();
        library.unfinished_slot("9");
        let mut host = library.host();
        let first = open(&mut host, 100);
        let permit = grant(&mut host, &first);
        let choice = offer(&mut host, &permit, &first, 201, 2);
        let review = host.review_refret(&choice).unwrap();
        let old = ok(&mut host, open_slot(&first, &json!("9")));
        assert_eq!(old["kind"], "recovery");
        assert_eq!(old["hasSaved"], false);
        assert_eq!(
            host.approve_refret(&choice, &review, 301, 0),
            Err(Error::Stale)
        );
        assert_eq!(ok(&mut host, open_slot(&first, &json!("9"))), old);
        host.approve_refret(&choice, &review, 301, 1).unwrap();
        let live = read(&mut host, &first);
        error(
            &mut host,
            project(
                &live,
                json!({
                    "action":"dismiss","id":"9","token":old["token"]
                }),
            ),
            "staleRecovery",
        );
        let pending = ok(&mut host, open_slot(&live, &json!("9")));
        assert_eq!(pending["kind"], "recovery");
        assert_ne!(pending["token"], old["token"]);
        let mut discard = project(
            &live,
            json!({
                "action":"discardRecovery","id":"9","token":pending["token"],"operation":op(301)
            }),
        );
        error(&mut host, discard.clone(), "operationConflict");
        discard["operation"] = json!(op(302));
        assert_eq!(ok(&mut host, discard)["kind"], "cancelled");
        let permit = grant(&mut host, &live);
        let candidate = offer(&mut host, &permit, &live, 201, 4);
        let review = host.review_refret(&candidate).unwrap();
        assert_eq!(
            host.approve_refret(&candidate, &review, 302, 2),
            Err(Error::Conflict)
        );
        assert_eq!(
            host.approve_refret(&candidate, &review, 303, 2)
                .unwrap()
                .revision,
            3
        );
    }
}

#[test]
fn the_small_note_view_refuses_both_notes_in_a_real_string_conflict() {
    let mut host = Host::default();
    let opening = open(&mut host, 100);
    let permit = grant(&mut host, &opening);
    let candidate = offer(&mut host, &permit, &opening, 201, 2);
    let review = host.review_refret(&candidate).unwrap();
    let event = &cell(&opening, 0, 0)["event"];
    let conflict = done(
        &mut host,
        edit(
            &opening,
            301,
            vec![
                json!({"do":"addFret","event":event,"stop":{"string":1,"fret":3}}),
                json!({"do":"addFret","event":event,"stop":{"string":2,"fret":1}}),
            ],
        ),
    );
    let chord = cell(&conflict, 0, 0)["notes"].as_array().unwrap();
    assert_eq!(chord.len(), 3);
    assert_eq!(chord[0]["note"], name(&opening, 0));
    for note in [&chord[0], &chord[1]] {
        assert_eq!(note["stop"]["string"], 1);
        assert_eq!(
            note["diagnostics"],
            json!(["One string cannot sound two notes at once."])
        );
        assert_eq!(
            host.grant_refret(
                session(&conflict),
                2,
                note["note"].as_str().unwrap(),
                Access::ReadOnly
            ),
            Err(Error::Unavailable)
        );
    }
    assert_eq!(
        host.approve_refret(&candidate, &review, 302, 2),
        Err(Error::Stale)
    );
    assert_eq!(
        host.refret_caller(&permit)
            .unwrap()
            .read(name(&opening, 0))
            .unwrap()
            .midi,
        64
    );
    assert_eq!(read(&mut host, &conflict), conflict);

    let back = done(&mut host, intent(&conflict, 302, json!({"do":"undo"})));
    assert_eq!(back["score"]["parts"], opening["score"]["parts"]);
    assert_eq!(
        host.approve_refret(&candidate, &review, 303, 3),
        Err(Error::Stale)
    );
    let redone = done(&mut host, intent(&back, 303, json!({"do":"redo"})));
    assert_eq!(redone["score"]["parts"], conflict["score"]["parts"]);
    let unaffected = chord[2]["note"].as_str().unwrap();
    assert_eq!(chord[2]["diagnostics"], json!([]));
    let permit = host
        .grant_refret(session(&redone), 4, unaffected, Access::ReadAndPropose)
        .unwrap();
    let mut caller = host.refret_caller(&permit).unwrap();
    let safe = caller.read(unaffected).unwrap();
    assert_eq!((safe.string, safe.fret, safe.midi), (2, 1, 60));
    let unaffected_offer = caller.propose(201, 4, unaffected, 3).unwrap();
    assert_eq!(
        host.review_refret(&unaffected_offer).unwrap().after().midi,
        62
    );
}
