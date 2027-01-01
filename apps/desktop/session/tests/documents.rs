use librecompose_desktop_session::Host;
use serde_json::{Value as Json, json};

fn call(host: &mut Host, request: Json) -> Json {
    serde_json::from_str(&host.answer(&request.to_string())).unwrap()
}

fn ok(host: &mut Host, request: Json) -> Json {
    let answer = call(host, request);
    assert!(answer.get("ok").is_some(), "{answer}");
    answer["ok"].clone()
}

fn operation(id: u128) -> String {
    format!("{id:032x}")
}

fn page_request() -> Json {
    json!({"first":1,"count":8,"voice":1,"step":{"base":"quarter","dots":0}})
}

fn example(id: Option<u128>) -> Json {
    let mut request = json!({"call":"open","score":"guitar","page":page_request()});
    if let Some(id) = id {
        request["documentOperation"] = json!(operation(id));
    }
    request
}

fn read(page: &Json) -> Json {
    json!({"call":"read","session":page["score"]["session"],"page":page_request()})
}

fn submit(host: &mut Host, page: &Json, operation: u128, action: Json) -> Json {
    let result = ok(host, intent(page, operation, action));
    assert_eq!(result["reply"]["result"], "done", "{result}");
    result["page"].clone()
}

fn intent(page: &Json, id: u128, action: Json) -> Json {
    json!({
        "call":"submit",
        "intent":{
            "session":page["score"]["session"],
            "expected":page["score"]["revision"],
            "operation":operation(id),
            "action":action
        },
        "page":page_request()
    })
}

fn put(host: &mut Host, page: &Json, fret: u8) -> Json {
    submit(
        host,
        page,
        100,
        json!({"do":"edit","edits":[{
            "do":"insertFret",
            "at":{"staff":page["staff"],"voice":1,"measure":page["score"]["measures"][0]["measure"],"onset":"0"},
            "value":{"base":"quarter","dots":0},
            "stop":{"string":1,"fret":fret}
        }]}),
    )
}

fn notes(page: &Json) -> &Json {
    &page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"]
}

#[test]
fn legacy_open_replaces_the_prior_session() {
    let host = &mut Host::default();
    let a = ok(host, example(None));
    let b = ok(host, example(None));
    assert_ne!(a["score"]["session"], b["score"]["session"]);
    assert!(a.get("tabbed").is_none());
    assert!(a.get("scratchDirty").is_none());
    error(host, example(Some(3)), "documentMode");
    assert_eq!(call(host, read(&a))["error"]["reason"], "closedSession");
}

#[test]
fn tab_open_keeps_an_independent_history_at_the_same_revision() {
    let host = &mut Host::default();
    let a = ok(host, example(Some(1)));
    assert_eq!(a["tabbed"], true);
    assert_eq!(a["scratchDirty"], false);
    let a = put(host, &a, 2);
    assert_eq!(a["scratchDirty"], true);
    let b = ok(host, example(Some(2)));
    let b = put(host, &b, 5);
    assert_eq!(a["score"]["revision"], b["score"]["revision"]);
    assert_eq!(notes(&ok(host, read(&a)))[0]["midi"], 66);
    let a = submit(host, &a, 101, json!({"do":"undo"}));
    assert!(notes(&a).is_null());
    assert_eq!(a["scratchDirty"], false);
    assert_eq!(a["canRedo"], true);
    assert_eq!(notes(&ok(host, read(&b)))[0]["midi"], 69);
}

fn error(host: &mut Host, request: Json, reason: &str) {
    let answer = call(host, request);
    assert_eq!(answer["error"]["reason"], reason, "{answer}");
}

fn project(page: &Json, mut action: Json) -> Json {
    action["call"] = json!("project");
    action["session"] = page["score"]["session"].clone();
    action["revision"] = page["score"]["revision"].clone();
    action
}

fn close(page: &Json, id: u128, discard: bool, quit: bool) -> Json {
    project(
        page,
        json!({"action":"closeProject","operation":operation(id),"discard":discard,"quit":quit}),
    )
}

fn closed(page: &Json) -> Json {
    json!({"kind":"closed","session":page["score"]["session"]})
}

#[test]
fn forty_equal_examples_keep_names_edits_clipboards_and_scoped_reads() {
    let host = &mut Host::default();
    let mut invalid = example(Some(1));
    invalid["documentOperation"] = json!("invalid");
    error(host, invalid, "badOperation");
    let tabs = (1..=40)
        .map(|id| ok(host, example(Some(id))))
        .collect::<Vec<_>>();
    error(host, example(None), "documentMode");
    let names = tabs
        .iter()
        .map(|tab| tab["score"]["session"].as_str().unwrap())
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(names.len(), 40);

    let positions = [0, 20, 39];
    let frets = [2, 5, 7];
    let edited = positions
        .into_iter()
        .zip(frets)
        .map(|(index, fret)| put(host, &tabs[index], fret))
        .collect::<Vec<_>>();
    for (page, fret) in edited.iter().zip(frets) {
        let session = &page["score"]["session"];
        let revision = &page["score"]["revision"];
        assert_eq!(revision, &edited[0]["score"]["revision"]);
        let overview = ok(
            host,
            json!({"call":"overview","session":session,"revision":revision,"first":1,"count":8}),
        );
        assert_eq!(overview["session"], *session);
        assert_eq!(overview["revision"], *revision);
        let preview = ok(
            host,
            json!({"call":"preview","session":session,"revision":revision,"rate":48000}),
        );
        assert_eq!(preview["session"], *session);
        assert_eq!(preview["holds"][0]["key"], 64 + fret);
    }
    let first = &edited[0];
    let middle = &edited[1];
    let bar = json!({"measure":first["score"]["measures"][0]["measure"],"number":1});
    let copied = submit(
        host,
        first,
        101,
        json!({"do":"bars","command":"copy","from":bar,"to":bar}),
    );
    assert_eq!(copied["clipboard"]["count"], 1);
    assert_eq!(copied["score"]["revision"], middle["score"]["revision"]);
    assert!(ok(host, read(middle)).get("clipboard").is_none());

    let mut foreign = read(middle);
    foreign["page"]["staff"] = first["staff"].clone();
    error(host, foreign, "unknownName");
    let reopened = ok(host, example(Some(1)));
    assert_eq!(reopened, copied);
    let mut conflict = example(Some(1));
    conflict["page"]["count"] = json!(1);
    error(host, conflict, "operationConflict");

    for (index, tab) in tabs.iter().enumerate() {
        let current = ok(host, read(tab));
        if let Some(position) = positions.iter().position(|&i| i == index) {
            assert_eq!(notes(&current)[0]["midi"], 64 + frets[position]);
        } else {
            assert_eq!(current, *tab);
        }
    }
}

#[test]
fn checked_scratch_close_rejects_late_conflicting_and_premature_quit_requests() {
    let host = &mut Host::default();
    let a = ok(host, example(Some(1)));
    assert!(host.needs_close_decision());
    let b = ok(host, example(Some(2)));
    let edited = put(host, &a, 2);
    error(host, close(&a, 200, true, false), "staleRevision");
    error(host, close(&edited, 201, false, false), "projectDirty");
    error(host, close(&edited, 100, true, false), "operationConflict");
    error(host, close(&edited, 202, true, true), "documentsOpen");
    let premature_last = close(&b, 206, false, true);
    error(host, premature_last.clone(), "documentsOpen");
    let request = close(&edited, 203, true, false);
    assert_eq!(ok(host, request.clone()), closed(&a));
    assert_eq!(ok(host, request), closed(&a));
    error(host, close(&edited, 203, true, true), "operationConflict");
    error(host, close(&b, 203, true, false), "operationConflict");
    error(host, close(&edited, 204, true, false), "closedSession");
    error(host, read(&edited), "closedSession");
    error(host, example(Some(1)), "closedSession");

    error(host, premature_last, "documentsOpen");
    error(host, close(&b, 206, false, false), "operationConflict");
    let last = close(&b, 205, false, true);
    assert_eq!(ok(host, last.clone()), closed(&b));
    assert!(!host.needs_close_decision());
    let fresh = ok(host, example(Some(3)));
    assert_eq!(ok(host, last), closed(&b));
    assert_eq!(ok(host, read(&fresh)), fresh);
    assert!(host.needs_close_decision());
    error(host, example(None), "documentMode");
}

#[test]
fn refused_quit_identity_cannot_close_a_different_live_tab() {
    let host = &mut Host::default();
    let a = ok(host, example(Some(1)));
    let b = ok(host, example(Some(2)));
    let quit = close(&a, 200, false, true);
    error(host, quit.clone(), "documentsOpen");
    error(host, close(&b, 200, false, false), "operationConflict");
    error(host, quit, "documentsOpen");
    assert_eq!(ok(host, read(&a)), a);
    assert_eq!(ok(host, read(&b)), b);
    assert_eq!(ok(host, close(&b, 201, false, false)), closed(&b));
}

#[test]
fn refused_quit_identity_remains_reserved_after_its_issuer_closes() {
    let host = &mut Host::default();
    let a = ok(host, example(Some(1)));
    let b = ok(host, example(Some(2)));
    let quit = close(&a, 200, false, true);
    error(host, quit.clone(), "documentsOpen");
    assert_eq!(ok(host, close(&a, 201, false, false)), closed(&a));
    error(host, close(&b, 200, false, true), "operationConflict");
    error(host, quit, "documentsOpen");
    error(
        host,
        project(
            &b,
            json!({
                "action":"save","operation":operation(200)
            }),
        ),
        "operationConflict",
    );
    error(
        host,
        project(
            &b,
            json!({
                "action":"leaveUncertain","operation":operation(200),"quit":true
            }),
        ),
        "operationConflict",
    );
    assert!(host.needs_close_decision());
    assert_eq!(ok(host, close(&b, 202, false, true)), closed(&b));
    assert!(!host.needs_close_decision());
}

#[cfg(unix)]
mod library {
    use super::*;
    use std::{
        fs::{self, DirBuilder},
        os::unix::fs::DirBuilderExt,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    use librecompose_desktop_session::import::parse_xml_or_mxl;
    use librecompose_project_io::Writer;

    const XML: &[u8] = include_bytes!("../../../../tests/fixtures/import/guitar.musicxml");
    static NEXT_LIBRARY: AtomicU64 = AtomicU64::new(1);

    struct Library(PathBuf);

    impl Library {
        fn new() -> Self {
            loop {
                let serial = NEXT_LIBRARY.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir()
                    .join(format!("tooloud-documents-{}-{serial}", std::process::id()));
                match DirBuilder::new().mode(0o700).create(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                    Err(error) => panic!("create private test library: {error}"),
                }
            }
        }

        fn host(&self, namespace: &str) -> Host {
            Host::preview(namespace.to_owned())
                .unwrap()
                .with_preview_library(self.0.clone())
        }
    }

    impl Drop for Library {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn save(page: &Json, id: u128) -> Json {
        project(page, json!({"action":"save","operation":operation(id)}))
    }

    fn open(page: &Json, id: &str) -> Json {
        project(page, json!({"action":"open","id":id}))
    }

    #[test]
    fn saving_does_not_authorize_an_earlier_refused_close_or_quit() {
        let library = Library::new();
        let host = &mut library.host("01234567-89ab-4def-8123-456789abcdef");
        let blank = ok(host, example(Some(1)));
        let dirty = put(host, &blank, 5);
        let quit = close(&dirty, 300, false, true);
        let ordinary = close(&dirty, 303, false, false);
        error(host, quit.clone(), "projectDirty");
        error(host, ordinary.clone(), "projectDirty");
        assert_eq!(ok(host, save(&dirty, 301))["kind"], "saved");
        error(host, ordinary, "projectDirty");
        error(host, quit, "projectDirty");
        let clean = ok(host, read(&dirty));
        assert_eq!(clean["project"]["dirty"], false);
        assert!(host.needs_close_decision());
        assert_eq!(ok(host, close(&clean, 302, false, true)), closed(&clean));
    }

    #[test]
    fn confirmed_save_replays_after_conflicting_close_of_another_tab() {
        let library = Library::new();
        let host = &mut library.host("01234567-89ab-4def-8123-456789abcdef");
        let a = ok(host, example(Some(1)));
        let b = ok(host, example(Some(2)));
        let save_a = save(&a, 300);
        let receipt = ok(host, save_a.clone());
        assert_eq!(receipt["kind"], "saved");
        let saved_b = ok(host, save(&b, 301));
        let b = ok(host, read(&b));
        assert_eq!(b["project"], saved_b["project"]);

        let blocked = call(host, close(&b, 300, false, false));
        // Retry the same Save envelope as if the first response was lost.
        assert_eq!(ok(host, save_a.clone()), receipt);
        assert_eq!(blocked["error"]["reason"], "operationConflict", "{blocked}");
        assert_eq!(ok(host, read(&b)), b);
        let other_host = &mut library.host("01234567-89ab-4def-8123-456789abcdee");
        let other = ok(other_host, example(Some(1)));
        error(other_host, open(&other, "2"), "projectBusy");

        let close_b = close(&b, 302, false, false);
        assert_eq!(ok(host, close_b.clone()), closed(&b));
        assert_eq!(ok(host, close_b), closed(&b));
        assert_eq!(ok(host, save_a), receipt);
        assert_eq!(ok(other_host, open(&other, "2"))["kind"], "opened");
        error(host, save(&a, 302), "operationConflict");
        let quit = close(&a, 303, false, true);
        assert_eq!(ok(host, quit.clone()), closed(&a));
        assert_eq!(ok(host, quit), closed(&a));
        assert!(!host.needs_close_decision());
    }

    #[test]
    fn confirmed_save_replays_after_conflicting_premature_quit() {
        let library = Library::new();
        let host = &mut library.host("01234567-89ab-4def-8123-456789abcdef");
        let a = ok(host, example(Some(1)));
        let b = ok(host, example(Some(2)));
        let save_a = save(&a, 300);
        let receipt = ok(host, save_a.clone());
        let rejected_quit = close(&b, 300, false, true);
        let blocked = call(host, rejected_quit.clone());
        assert_eq!(ok(host, save_a), receipt);
        assert_eq!(blocked["error"]["reason"], "operationConflict", "{blocked}");
        assert_eq!(ok(host, read(&b)), b);

        let save_again = save(&a, 304);
        let receipt = ok(host, save_again.clone());
        let rejected_close = close(&b, 304, false, false);
        error(host, rejected_close.clone(), "operationConflict");
        assert_eq!(ok(host, save_again), receipt);

        let premature = close(&b, 301, false, true);
        error(host, premature.clone(), "documentsOpen");
        error(host, save(&a, 301), "operationConflict");
        assert_eq!(ok(host, close(&a, 302, false, false)), closed(&a));
        error(host, premature, "documentsOpen");
        error(host, rejected_quit, "operationConflict");
        error(host, rejected_close, "operationConflict");
        assert_eq!(ok(host, read(&b)), b);
        assert!(host.needs_close_decision());

        let quit = close(&b, 303, false, true);
        assert_eq!(ok(host, quit.clone()), closed(&b));
        assert_eq!(ok(host, quit), closed(&b));
        assert!(!host.needs_close_decision());
    }

    #[test]
    fn managed_reselect_uses_the_same_writer_even_when_fenced() {
        let library = Library::new();
        let host = &mut library.host("01234567-89ab-4def-8123-456789abcdef");
        let a = ok(host, example(Some(1)));
        let b = ok(host, example(Some(2)));
        let a = put(host, &a, 2);
        let saved = ok(host, save(&a, 300));
        assert_eq!(saved["project"], json!({"id":"1","dirty":false}));
        let a = ok(host, read(&a));
        assert_eq!(a["scratchDirty"], false);

        let open_a = open(&b, "1");
        let selected = json!({"kind":"existing","id":"1","session":a["score"]["session"]});
        assert_eq!(ok(host, open_a.clone()), selected);
        assert_eq!(ok(host, open_a), selected);
        let other_host = &mut library.host("01234567-89ab-4def-8123-456789abcdee");
        let other = ok(other_host, example(Some(1)));
        error(other_host, open(&other, "1"), "projectBusy");

        let dirty = submit(
            host,
            &a,
            301,
            json!({"do":"edit","edits":[{
                "do":"changeFret","note":notes(&a)[0]["note"],"stop":{"string":1,"fret":5}
            }]}),
        );
        assert_eq!(dirty["project"], json!({"id":"1","dirty":true}));
        error(host, close(&dirty, 302, false, false), "projectDirty");
        let premature_leave = project(
            &dirty,
            json!({"action":"leaveUncertain","operation":operation(307)}),
        );
        error(host, premature_leave.clone(), "projectAvailable");
        let slot = library.0.join("1");
        let moved = library.0.join("moved");
        fs::rename(&slot, &moved).unwrap();
        let failed_close = close(&dirty, 303, true, false);
        error(host, failed_close.clone(), "projectUncertain");
        error(host, failed_close, "projectUncertain");
        error(host, premature_leave, "projectAvailable");
        error(host, close(&b, 303, false, false), "operationConflict");
        assert_eq!(ok(host, open(&b, "1")), selected);
        assert_eq!(ok(host, read(&dirty)), dirty);
        assert!(host.needs_close_decision());
        let leave = project(
            &dirty,
            json!({"action":"leaveUncertain","operation":operation(304),"quit":true}),
        );
        error(host, leave.clone(), "documentsOpen");
        assert_eq!(ok(host, close(&b, 305, false, false)), closed(&b));
        assert!(host.needs_close_decision());
        error(host, leave.clone(), "documentsOpen");
        let leave = project(
            &dirty,
            json!({"action":"leaveUncertain","operation":operation(306),"quit":true}),
        );
        assert_eq!(ok(host, leave.clone()), closed(&dirty));
        assert_eq!(ok(host, leave.clone()), closed(&dirty));
        assert!(!host.needs_close_decision());
        error(other_host, leave, "closedSession");
        fs::rename(moved, &slot).unwrap();
        let writer = Writer::open(&slot).unwrap();
        assert!(writer.recovery_offer().is_some());
    }

    #[test]
    fn pending_recovery_refuses_new_writers_before_accessing_storage() {
        let library = Library::new();
        let recovered = parse_xml_or_mxl("guitar.musicxml", XML)
            .prepare()
            .project
            .unwrap();
        for id in ["1", "2"] {
            let slot = library.0.join(id);
            DirBuilder::new().mode(0o700).create(&slot).unwrap();
            let writer = Writer::create(&slot, recovered.clone(), &[]).unwrap();
            assert!(writer.current_version().is_none());
        }
        let slot2 = library.0.join("2");
        let before = Writer::open(&slot2).unwrap().generation();

        let host = &mut library.host("01234567-89ab-4def-8123-456789abcdef");
        let a = ok(host, example(Some(1)));
        let b = ok(host, example(Some(2)));
        let existing = ok(host, save(&b, 300));
        assert_eq!(existing["project"]["id"], "3");
        let b = ok(host, read(&b));
        let offer = ok(host, open(&a, "1"));
        assert_eq!(offer["kind"], "recovery");
        error(host, open(&b, "2"), "recoveryPending");
        let missing = call(host, open(&b, "99"));
        let after = Writer::open(&slot2).unwrap().generation();
        assert_eq!(
            (after, &missing["error"]["reason"]),
            (before + 1, &json!("recoveryPending"))
        );
        assert_eq!(ok(host, open(&a, "1")), offer);
        error(host, open(&b, "1"), "recoveryPending");
        assert_eq!(
            ok(host, open(&a, "3")),
            json!({"kind":"existing","id":"3","session":b["score"]["session"]})
        );

        let dismiss = project(
            &a,
            json!({"action":"dismiss","id":"1","token":offer["token"]}),
        );
        assert_eq!(ok(host, dismiss), json!({"kind":"cancelled"}));
        let next = ok(host, open(&b, "2"));
        assert_eq!(next["kind"], "recovery");
        assert_eq!(next["id"], "2");
    }

    #[test]
    fn recovery_replays_its_bound_outcome_and_releases_the_target_writer() {
        let library = Library::new();
        {
            let host = &mut library.host("01234567-89ab-4def-8123-456789abcdee");
            let a = ok(host, example(Some(1)));
            let a = put(host, &a, 2);
            ok(host, save(&a, 300));
            let a = ok(host, read(&a));
            submit(
                host,
                &a,
                301,
                json!({"do":"edit","edits":[{
                    "do":"changeFret","note":notes(&a)[0]["note"],"stop":{"string":1,"fret":5}
                }]}),
            );
        }

        let host = &mut library.host("01234567-89ab-4def-8123-456789abcdef");
        let a = ok(host, example(Some(1)));
        let b = ok(host, example(Some(2)));
        let offer = ok(host, open(&a, "1"));
        assert_eq!(offer["kind"], "recovery");
        assert_eq!(offer["hasSaved"], true);
        assert_eq!(ok(host, open(&a, "1")), offer);
        error(host, open(&b, "1"), "recoveryPending");
        let b = put(host, &b, 7);
        let recover = project(
            &a,
            json!({"action":"recover","id":"1","token":offer["token"]}),
        );
        let first = ok(host, recover.clone());
        assert_eq!(first["kind"], "opened");
        let target = &first["page"];
        assert_eq!(notes(target)[0]["midi"], 69);
        assert_eq!(target["project"], json!({"id":"1","dirty":true}));
        assert_eq!(target["tabbed"], true);

        let owner_current = put(host, &a, 2);
        let target_current = submit(
            host,
            target,
            302,
            json!({"do":"edit","edits":[{
                "do":"changeFret","note":notes(target)[0]["note"],"stop":{"string":1,"fret":4}
            }]}),
        );
        assert_eq!(ok(host, recover.clone())["page"], target_current);
        error(
            host,
            project(
                &owner_current,
                json!({"action":"recover","id":"1","token":offer["token"]}),
            ),
            "staleRecovery",
        );
        assert_eq!(ok(host, read(&b)), b);
        assert_eq!(
            ok(host, close(&target_current, 303, true, false)),
            closed(target)
        );
        error(host, recover.clone(), "recoveryTargetClosed");
        error(host, recover, "recoveryTargetClosed");
        assert_eq!(ok(host, read(&b)), b);

        let request = open(&b, "1");
        let restored = ok(host, request.clone());
        assert_eq!(restored["kind"], "opened");
        assert_eq!(notes(&restored["page"])[0]["midi"], 66);
        assert_eq!(
            ok(host, request),
            json!({"kind":"existing","id":"1","session":restored["page"]["score"]["session"]})
        );
        let current = &restored["page"];
        assert_eq!(ok(host, close(current, 304, false, false)), closed(current));
        let writer = Writer::open(library.0.join("1")).unwrap();
        assert!(writer.recovery_offer().is_none());
    }

    #[test]
    fn discarded_work_replays_terminal_open_failure_without_a_second_discard() {
        use librecompose_project_core::{OperationId, Project, SongMetadata};
        use librecompose_project_io::{Edit, Intent, SaveStart};

        let library = Library::new();
        let slot = library.0.join("1");
        DirBuilder::new().mode(0o700).create(&slot).unwrap();
        let score = parse_xml_or_mxl("guitar.musicxml", XML)
            .prepare()
            .project
            .unwrap();
        // This valid stored project has a timeline and no score to project.
        let project = Project::new(score.id(), score.timeline().clone(), None).unwrap();
        let mut writer = Writer::create(&slot, project, &[]).unwrap();
        let save = writer.save_request(OperationId::new(1).unwrap()).unwrap();
        let SaveStart::Captured(ticket) = writer.begin_save(&save).unwrap() else {
            panic!("new Save must capture a snapshot");
        };
        writer.finish_save(&ticket).unwrap();
        let edit = writer.request(
            OperationId::new(2).unwrap(),
            Intent::Edit(vec![Edit::SetSongMetadata {
                metadata: SongMetadata::new("Take", "", "").unwrap(),
            }]),
        );
        writer.submit(&edit).unwrap();
        drop(writer);

        let host = &mut library.host("01234567-89ab-4def-8123-456789abcdef");
        let a = ok(host, example(Some(1)));
        let offer = ok(host, open(&a, "1"));
        assert_eq!(offer["kind"], "recovery");
        assert_eq!(offer["hasSaved"], true);
        let discard = project_call(&a, &offer, 300);
        let first = call(host, discard.clone());
        assert_eq!(first["error"]["reason"], "recoveryDiscardedOpenFailed");
        assert_eq!(call(host, discard), first);
        error(host, open(&a, "1"), "noScore");
        assert_eq!(ok(host, read(&a)), a);
        let writer = Writer::open(&slot).unwrap();
        assert!(writer.recovery_offer().is_none());
    }

    fn project_call(page: &Json, offer: &Json, id: u128) -> Json {
        project(
            page,
            json!({
                "action":"discardRecovery","id":"1","token":offer["token"],"operation":operation(id)
            }),
        )
    }

    #[test]
    fn discarded_first_work_replays_cancelled_without_touching_an_unrelated_tab() {
        let library = Library::new();
        let slot = library.0.join("1");
        DirBuilder::new().mode(0o700).create(&slot).unwrap();
        let score = parse_xml_or_mxl("guitar.musicxml", XML)
            .prepare()
            .project
            .unwrap();
        drop(Writer::create(&slot, score, &[]).unwrap());

        let host = &mut library.host("01234567-89ab-4def-8123-456789abcdef");
        let a = ok(host, example(Some(1)));
        let b = ok(host, example(Some(2)));
        let offer = ok(host, open(&a, "1"));
        assert_eq!(offer["hasSaved"], false);
        let request = project_call(&a, &offer, 300);
        let cancelled = json!({"kind":"cancelled"});
        assert_eq!(ok(host, request.clone()), cancelled);
        assert_eq!(ok(host, close(&a, 301, false, false)), closed(&a));
        assert_eq!(ok(host, request.clone()), cancelled);
        let mut changed = request;
        changed["operation"] = json!(operation(302));
        error(host, changed, "staleRecovery");
        assert_eq!(ok(host, read(&b)), b);
        let writer = Writer::open(slot).unwrap();
        assert!(writer.recovery_offer().is_none());
        assert!(writer.current().is_none());
    }
}

#[test]
fn late_foreign_import_selection_cannot_cancel_or_replace_a_current_upload() {
    let host = &mut Host::default();
    let a = ok(host, example(Some(1)));
    let b = ok(host, example(Some(2)));
    let start = |page: &Json, generation: &str| {
        json!({
            "call":"importStart","session":page["score"]["session"],"revision":page["score"]["revision"],
            "generation":generation,"name":"guitar.musicxml","size":1
        })
    };
    let b_started = ok(host, start(&b, "1"));
    let status = json!({"call":"importStatus","token":b_started["token"]});
    let cancel_a = json!({
        "call":"importCancel","session":a["score"]["session"],"revision":a["score"]["revision"],"generation":"1"
    });
    ok(host, cancel_a);
    error(host, start(&a, "1"), "staleImport");
    error(host, start(&a, "2"), "importPending");
    let a = put(host, &a, 2);
    assert_eq!(ok(host, status.clone())["state"], "uploading");
    assert_eq!(ok(host, close(&a, 300, true, false)), closed(&a));
    assert_eq!(ok(host, status)["state"], "uploading");
}

#[test]
#[cfg(target_os = "linux")]
fn accepted_import_keeps_its_page_until_only_that_tab_closes() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::{
        thread,
        time::{Duration, Instant},
    };

    let host = &mut Host::default();
    let a = ok(host, example(Some(1)));
    let a = put(host, &a, 2);
    let b = ok(host, example(Some(2)));
    let source = include_bytes!("../../../../tests/fixtures/import/guitar.musicxml");
    let started = ok(
        host,
        json!({
            "call":"importStart","session":a["score"]["session"],"revision":a["score"]["revision"],
            "name":"guitar.musicxml","size":source.len(),"generation":"1"
        }),
    );
    let token = &started["token"];
    ok(
        host,
        json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(source)}),
    );
    ok(host, json!({"call":"importFinish","token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let status = ok(host, json!({"call":"importStatus","token":token}));
        if status["state"] == "review" {
            assert_eq!(status["report"]["editable"], true, "{status}");
            break;
        }
        assert_eq!(status["state"], "parsing", "{status}");
        assert!(Instant::now() < deadline, "import review timed out");
        thread::sleep(Duration::from_millis(10));
    }
    let request = json!({"call":"importAccept","token":token,"operation":operation(300)});
    let original = ok(host, request.clone());
    let imported = &original["page"];
    assert_eq!(notes(imported)[0]["midi"], 64);
    assert_eq!(imported["scratchDirty"], false);
    assert_eq!(imported["tabbed"], true);
    assert_eq!(ok(host, read(&a)), a);
    assert_eq!(ok(host, read(&b)), b);
    let changed = submit(
        host,
        imported,
        301,
        json!({"do":"edit","edits":[{
            "do":"changeFret","note":notes(imported)[0]["note"],"stop":{"string":1,"fret":5}
        }]}),
    );
    let replay = ok(host, request.clone());
    assert_eq!(replay["receipt"], original["receipt"]);
    assert_eq!(replay["page"], changed);
    error(host, close(&changed, 302, false, false), "projectDirty");
    let restored = submit(host, &changed, 303, json!({"do":"undo"}));
    assert_eq!(restored["scratchDirty"], false);
    assert_eq!(
        ok(host, close(&restored, 304, false, false)),
        closed(imported)
    );
    let retired = ok(host, request);
    assert_eq!(retired["receipt"], original["receipt"]);
    assert_eq!(retired["page"], Json::Null);
    assert_eq!(ok(host, read(&a)), a);
    assert_eq!(ok(host, read(&b)), b);
}

#[test]
#[cfg(not(target_os = "linux"))]
fn unavailable_import_leaves_both_tabs_live() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::{
        thread,
        time::{Duration, Instant},
    };

    let mut host = Host::default();
    let a = ok(&mut host, example(Some(1)));
    let a = put(&mut host, &a, 2);
    let b = ok(&mut host, example(Some(2)));
    let source = include_bytes!("../../../../tests/fixtures/import/guitar.musicxml");
    let started = ok(
        &mut host,
        json!({
            "call":"importStart","session":a["score"]["session"],"revision":a["score"]["revision"],
            "name":"guitar.musicxml","size":source.len(),"generation":"1"
        }),
    );
    let token = &started["token"];
    ok(
        &mut host,
        json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(source)}),
    );
    ok(&mut host, json!({"call":"importFinish","token":token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let status = ok(&mut host, json!({"call":"importStatus","token":token}));
        if status["state"] == "failed" {
            assert_eq!(
                status["message"],
                "The bounded import worker is unavailable. Build the desktop import worker and check the local runtime.",
            );
            break;
        }
        assert_eq!(status["state"], "parsing", "{status}");
        assert!(
            Instant::now() < deadline,
            "import status did not finish: {status}"
        );
        thread::sleep(Duration::from_millis(10));
    }
    error(
        &mut host,
        json!({"call":"importAccept","token":token,"operation":operation(300)}),
        "badImportStage",
    );
    ok(&mut host, json!({"call":"importCancel","token":token}));
    error(
        &mut host,
        json!({"call":"importStatus","token":token}),
        "staleImport",
    );
    assert_eq!(ok(&mut host, read(&a)), a);
    assert_eq!(ok(&mut host, read(&b)), b);
}
