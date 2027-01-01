//! The native window of Too Loud.
//!
//! The shell carries calls from the page to the Rust session. It knows no
//! music. `permissions/score.toml` lists the calls, and Tauri refuses all others.

mod window_recovery;

use std::sync::{Arc, Mutex, MutexGuard};

use librecompose_desktop_session::{
    CallError, Host, ImportAcceptCall, ImportAccepted, ImportCancelCall, ImportChunkCall,
    ImportStartCall, ImportStarted, ImportStatus, ImportTokenCall, OpenCall, Overview,
    OverviewCall, Page, Preview, PreviewCall, ProjectCall, ProjectResult, ReadCall,
    ScoreExportCall, ScoreExportResult, SubmitCall, Submitted,
};
use tauri::plugin::{self, TauriPlugin};
use tauri::webview::PageLoadEvent;
use tauri::{
    AppHandle, Builder, Context, Manager, RunEvent, State, Url, Webview, Window, WindowEvent, Wry,
};
use uuid::Uuid;
use window_recovery::Recovery;

const EDITOR: &str = "main";
type Slot = Arc<Mutex<EditorHost>>;
type Shared<'a> = State<'a, Slot>;
type RecoveryState<'a> = State<'a, Arc<Recovery>>;

enum EditorHost {
    Open(Box<Host>),
    Closing,
    Closed,
}

const REQUEST_CLOSE: &str = "window.dispatchEvent(new Event('tooloud-close-request'))";

#[tauri::command]
async fn open(
    host: Shared<'_>,
    recovery: RecoveryState<'_>,
    call: OpenCall,
) -> Result<Page, CallError> {
    on_session(&host, &recovery, |host| host.open(call)).await
}

#[tauri::command]
async fn read(
    host: Shared<'_>,
    recovery: RecoveryState<'_>,
    call: ReadCall,
) -> Result<Page, CallError> {
    on_session(&host, &recovery, |host| host.read(call)).await
}

#[tauri::command]
async fn overview(
    host: Shared<'_>,
    recovery: RecoveryState<'_>,
    call: OverviewCall,
) -> Result<Overview, CallError> {
    on_session(&host, &recovery, |host| host.overview(call)).await
}

#[tauri::command]
async fn submit(
    host: Shared<'_>,
    recovery: RecoveryState<'_>,
    call: SubmitCall,
) -> Result<Submitted, CallError> {
    on_session(&host, &recovery, |host| host.submit(call)).await
}

#[tauri::command]
async fn preview(
    host: Shared<'_>,
    recovery: RecoveryState<'_>,
    call: PreviewCall,
) -> Result<Preview, CallError> {
    on_session(&host, &recovery, |host| host.preview_score(call)).await
}

#[tauri::command]
async fn score_export(
    host: Shared<'_>,
    recovery: RecoveryState<'_>,
    call: serde_json::Value,
) -> Result<ScoreExportResult, CallError> {
    let call: ScoreExportCall = serde_json::from_value(call).map_err(|_| CallError {
        reason: "badCall",
        message: "The score export request is invalid.".into(),
    })?;
    on_session(&host, &recovery, |host| host.score_export(call)).await
}

#[tauri::command]
async fn project(
    host: Shared<'_>,
    recovery: RecoveryState<'_>,
    window: Window,
    call: ProjectCall,
) -> Result<ProjectResult, CallError> {
    let host = Arc::clone(&host);
    let recovery = Arc::clone(&recovery);
    tauri::async_runtime::spawn_blocking(move || {
        let (result, finish) = project_call(&host, &recovery, call, window.label() == EDITOR)?;
        if finish {
            close_native(window.app_handle(), 0);
        }
        Ok(result)
    })
    .await
    .map_err(|_| unavailable())?
}

fn project_call(
    slot: &Slot,
    recovery: &Recovery,
    call: ProjectCall,
    editor_window: bool,
) -> Result<(ProjectResult, bool), CallError> {
    if !editor_window {
        return Err(unavailable());
    }
    let mut guard = command_slot(slot, recovery)?;
    let EditorHost::Open(host) = &mut *guard else {
        return Err(unavailable());
    };
    let requested = call.requests_quit() && host.has_live_tabs();
    let result = host.project(call)?;
    // A replay can return Closed too. Only an actual transition from live
    // documents to empty under this lock can finish the native close.
    let finish =
        requested && !host.has_live_tabs() && matches!(result, ProjectResult::Closed { .. });
    if finish {
        let owned = std::mem::replace(&mut *guard, EditorHost::Closing);
        drop(guard);
        finish_drain(slot, owned);
    }
    Ok((result, finish))
}

// Tauri deserializes the invoke payload before these typed handlers. Rust
// checks the upload envelope before retaining data. Parsing, pipe I/O and
// cancellation cleanup belong to the supervisor outside the Host lock.
#[tauri::command]
async fn import_start(
    host: Shared<'_>,
    recovery: RecoveryState<'_>,
    call: ImportStartCall,
) -> Result<ImportStarted, CallError> {
    on_session(&host, &recovery, |host| host.import_start(call)).await
}

#[tauri::command]
async fn import_chunk(
    host: Shared<'_>,
    recovery: RecoveryState<'_>,
    call: ImportChunkCall,
) -> Result<(), CallError> {
    on_session(&host, &recovery, |host| host.import_chunk(call)).await
}

#[tauri::command]
async fn import_finish(
    host: Shared<'_>,
    recovery: RecoveryState<'_>,
    call: ImportTokenCall,
) -> Result<(), CallError> {
    on_session(&host, &recovery, |host| host.import_finish(call)).await
}

#[tauri::command]
async fn import_status(
    host: Shared<'_>,
    recovery: RecoveryState<'_>,
    call: ImportTokenCall,
) -> Result<ImportStatus, CallError> {
    on_session(&host, &recovery, |host| host.import_status(call)).await
}

#[tauri::command]
async fn import_cancel(
    host: Shared<'_>,
    recovery: RecoveryState<'_>,
    call: ImportCancelCall,
) -> Result<(), CallError> {
    on_session(&host, &recovery, |host| host.import_cancel(call)).await
}

#[tauri::command]
async fn import_accept(
    host: Shared<'_>,
    recovery: RecoveryState<'_>,
    call: ImportAcceptCall,
) -> Result<ImportAccepted, CallError> {
    on_session(&host, &recovery, |host| host.import_accept(call)).await
}

async fn on_session<T: Send + 'static>(
    host: &Slot,
    recovery: &Arc<Recovery>,
    action: impl FnOnce(&mut Host) -> Result<T, CallError> + Send + 'static,
) -> Result<T, CallError> {
    let host = Arc::clone(host);
    let recovery = Arc::clone(recovery);
    tauri::async_runtime::spawn_blocking(move || {
        let mut host = command_slot(&host, &recovery)?;
        let EditorHost::Open(host) = &mut *host else {
            return Err(unavailable());
        };
        action(host)
    })
    .await
    .map_err(|_| unavailable())?
}

fn command_slot<'a>(
    slot: &'a Slot,
    recovery: &Recovery,
) -> Result<MutexGuard<'a, EditorHost>, CallError> {
    let host = slot.lock().map_err(|_| unavailable())?;
    if recovery.admits_command() {
        Ok(host)
    } else {
        Err(CallError {
            reason: "sessionUnavailable",
            message:
                "This page no longer owns the open scores. Use Window Recovery to close Too Loud."
                    .into(),
        })
    }
}

fn unavailable() -> CallError {
    CallError {
        reason: "sessionUnavailable",
        message:
            "The score session is unavailable. Restart Too Loud to check any recoverable work."
                .into(),
    }
}

fn native_host() -> Host {
    Host::preview(Uuid::new_v4().to_string()).expect("generated namespace is a canonical UUID v4")
}

/// The application with its commands. The focus check adds a window to it.
pub fn app() -> Builder<Wry> {
    let host = EditorHost::Open(Box::new(native_host()));
    let builder = Builder::default()
        .manage(Arc::new(Mutex::new(host)))
        .manage(Arc::new(Recovery::default()))
        .menu(window_recovery::menu)
        .on_menu_event(|app, event| {
            if event.id() == window_recovery::ITEM {
                prompt_recovery(app, 0);
            }
        })
        .on_page_load(|webview, event| {
            if webview.label() == EDITOR
                && event.event() == PageLoadEvent::Started
                && is_own(webview, event.url())
            {
                webview.state::<Arc<Recovery>>().committed_page();
            }
        })
        .setup(|_app| {
            #[cfg(target_os = "linux")]
            window_recovery::watch(_app.handle())?;
            Ok(())
        });
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(|webview| {
        if webview.label() == EDITOR {
            webview.state::<Arc<Recovery>>().page_lost();
        }
    });
    builder
        .plugin(stay())
        .on_window_event(guard_close)
        .invoke_handler(tauri::generate_handler![
            open,
            read,
            overview,
            submit,
            preview,
            score_export,
            project,
            import_start,
            import_chunk,
            import_finish,
            import_status,
            import_cancel,
            import_accept
        ])
}

fn guard_close(window: &Window, event: &WindowEvent) {
    if window.label() != EDITOR {
        return;
    }
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if is_closed(&window.state::<Slot>()) {
        return;
    }
    api.prevent_close();
    begin_close(window.app_handle(), 0);
}

fn is_closed(slot: &Slot) -> bool {
    slot.try_lock()
        .is_ok_and(|slot| matches!(*slot, EditorHost::Closed))
}

/// A known unavailable page cannot supply a decision, even while the Host is busy.
fn recovery_before_wait(slot: &Slot, unavailable_page: bool) -> bool {
    if !unavailable_page {
        return false;
    }
    let slot = match slot.try_lock() {
        Ok(slot) => slot,
        Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return true,
    };
    matches!(&*slot, EditorHost::Open(host) if host.needs_close_decision())
}

fn begin_close(app: &AppHandle<Wry>, code: i32) {
    let recovery = app.state::<Arc<Recovery>>();
    if app.get_webview_window(EDITOR).is_none() {
        recovery.page_lost();
    }
    if recovery_before_wait(&app.state::<Slot>(), recovery.detached()) {
        prompt_recovery(app, code);
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let slot = app.state::<Slot>();
        match drain(&slot, true) {
            Close::Decision { poisoned } => {
                let recovery = app.state::<Arc<Recovery>>();
                if poisoned || recovery.detached() || !notify_close(&app) {
                    prompt_recovery(&app, code);
                }
            }
            Close::Ready => close_native(&app, code),
            Close::Pending | Close::Closed => (),
        }
    });
}

fn prompt_recovery(app: &AppHandle<Wry>, code: i32) {
    let app = app.clone();
    let on_main = app.clone();
    let _ = on_main.run_on_main_thread(move || {
        let already_closing = app
            .state::<Slot>()
            .try_lock()
            .is_ok_and(|slot| matches!(*slot, EditorHost::Closing | EditorHost::Closed));
        if already_closing {
            return;
        }
        let Some(token) = app.state::<Arc<Recovery>>().offer() else {
            return;
        };
        let controller = app.clone();
        window_recovery::show(&app, move |confirmed| {
            let app = controller.clone();
            if !app.state::<Arc<Recovery>>().decide(token, confirmed) {
                return;
            }
            if let Some(window) = app.get_webview_window(EDITOR) {
                let _ = window.set_title("Too Loud — Waiting to Close for Recovery");
            }
            tauri::async_runtime::spawn_blocking(move || {
                if matches!(drain(&app.state::<Slot>(), false), Close::Ready) {
                    close_native(&app, code);
                }
            });
        });
    });
}

fn close_native(app: &AppHandle<Wry>, code: i32) {
    let app = app.clone();
    let on_main = app.clone();
    let _ = on_main.run_on_main_thread(move || {
        window_recovery::retire_dialog(&app);
        if let Some(window) = app.get_webview_window(EDITOR) {
            let _ = window.close();
        } else {
            app.exit(code);
        }
    });
}

enum Close {
    Decision { poisoned: bool },
    Ready,
    Pending,
    Closed,
}

fn drain(host: &Slot, ask_page: bool) -> Close {
    let owned = {
        let locked = host.lock();
        let poisoned = locked.is_err();
        let mut slot = locked.unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*slot {
            EditorHost::Open(host) if ask_page && host.needs_close_decision() => {
                return Close::Decision { poisoned };
            }
            EditorHost::Open(_) => std::mem::replace(&mut *slot, EditorHost::Closing),
            EditorHost::Closing => return Close::Pending,
            EditorHost::Closed => return Close::Closed,
        }
    };
    finish_drain(host, owned);
    Close::Ready
}

fn finish_drain(host: &Slot, owned: EditorHost) {
    // Cancel and reap the importer and release storage outside the mutex
    // before allowing the native window to close.
    drop(owned);
    *host
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = EditorHost::Closed;
    host.clear_poison();
}

fn notify_close(app: &AppHandle<Wry>) -> bool {
    app.get_webview_window(EDITOR)
        .is_some_and(|window| window.eval(REQUEST_CLOSE).is_ok())
}

/// Keeps the window on its own page. Another page would throw the music away
/// and could carry it off, and the content policy does not cover navigation.
fn stay() -> TauriPlugin<Wry> {
    plugin::Builder::new("stay")
        .on_navigation(is_own)
        .setup(|app, _| {
            let mut host = native_host();
            if let Ok(root) = app.path().app_data_dir() {
                host = host.with_native_library(root.join("projects"));
            }
            if let Ok(home) = app.path().home_dir() {
                host = host.with_native_exports(home);
            }
            let state = app.state::<Slot>();
            if let Ok(mut slot) = state.try_lock() {
                *slot = EditorHost::Open(Box::new(host));
            }
            Ok(())
        })
        .on_event(|application, event| {
            let RunEvent::ExitRequested { api, code, .. } = event else {
                return;
            };
            if is_closed(&application.state::<Slot>()) {
                return;
            }
            api.prevent_exit();
            begin_close(application, code.unwrap_or(0));
        })
        .build()
}

fn is_own(webview: &Webview, url: &Url) -> bool {
    let server = tauri::is_dev().then(|| webview.config().build.dev_url.clone());
    match server.flatten() {
        Some(server) => url.origin() == server.origin(),
        None => {
            url.as_str().split('#').next() == Some("tauri://localhost/")
                || url.as_str() == "tauri://localhost"
        }
    }
}

/// The configuration, the permissions and the page, all built into the program.
pub fn context() -> Context {
    tauri::generate_context!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use librecompose_desktop_session::{
        Action, Base, Cell, Edit, Intent, PageRequest, Place, Reply, ScoreChoice, Stop, Value,
    };

    #[test]
    fn separate_native_hosts_reject_retired_page_names() {
        let quarter = Value {
            base: Base::Quarter,
            dots: 0,
            tuplet: None,
        };
        let open = OpenCall {
            document_operation: None,
            score: ScoreChoice::Guitar,
            page: PageRequest {
                first: 1,
                count: 1,
                step: quarter,
                staff: None,
                voice: 1,
                caret: None,
            },
        };
        let mut first_host = native_host();
        let mut second_host = native_host();
        let first = first_host.open(open.clone()).unwrap();
        let second = second_host.open(open.clone()).unwrap();
        let first_names = (
            &first.score.session,
            &first.staff,
            &first.score.measures[0].measure,
        );
        let second_names = (
            &second.score.session,
            &second.staff,
            &second.score.measures[0].measure,
        );
        assert!(
            first_names.0 != second_names.0
                && first_names.1 != second_names.1
                && first_names.2 != second_names.2,
            "independent hosts reused session, staff or measure names: {first_names:?}, {second_names:?}"
        );

        let read = ReadCall {
            session: first.score.session.clone(),
            page: open.page.clone(),
        };
        let submit = SubmitCall {
            intent: Intent {
                session: first.score.session.clone(),
                expected: first.score.revision.clone(),
                operation: "00000000000000000000000000000001".into(),
                action: Action::Edit {
                    edits: vec![Edit::InsertFret {
                        at: Place {
                            staff: first.staff.clone(),
                            voice: 1,
                            measure: first.score.measures[0].measure.clone(),
                            onset: "0".into(),
                        },
                        value: quarter,
                        stop: Stop { string: 1, fret: 2 },
                    }],
                },
            },
            page: open.page.clone(),
        };

        assert_eq!(
            second_host.read(read.clone()).unwrap_err().reason,
            "closedSession"
        );
        assert_eq!(
            second_host.submit(submit.clone()).unwrap_err().reason,
            "closedSession"
        );
        let second_read = ReadCall {
            session: second.score.session.clone(),
            page: open.page.clone(),
        };
        assert_eq!(second_host.read(second_read).unwrap(), second);

        assert_eq!(first_host.read(read.clone()).unwrap(), first);
        let edited = first_host.submit(submit).unwrap();
        assert!(matches!(edited.reply, Reply::Done { .. }));
        let cells = &edited.page.score.parts[0].staves[0].bars[0].voices[0].cells;
        let Cell::Notes { notes, .. } = &cells[0] else {
            panic!("the first beat should contain the fretted note");
        };
        assert_eq!(notes[0].midi, Some(66));
        assert_eq!(notes[0].stop, Some(Stop { string: 1, fret: 2 }));

        let reopened = first_host.open(open).unwrap();
        let namespace = first.score.session.strip_suffix("-s1").unwrap();
        assert_eq!(reopened.score.session, format!("{namespace}-s2"));
        assert_eq!(first_host.read(read).unwrap_err().reason, "closedSession");
    }

    #[test]
    fn only_a_checked_final_close_of_the_editor_finishes_native_drain() {
        fn open(host: &mut Host, operation: u128) -> Page {
            host.open(OpenCall {
                document_operation: Some(format!("{operation:032x}")),
                score: ScoreChoice::Guitar,
                page: PageRequest {
                    first: 1,
                    count: 1,
                    step: Value {
                        base: Base::Quarter,
                        dots: 0,
                        tuplet: None,
                    },
                    staff: None,
                    voice: 1,
                    caret: None,
                },
            })
            .unwrap()
        }
        fn close(page: &Page, operation: u128, quit: bool) -> ProjectCall {
            tauri::ipc::InvokeResponseBody::Json(format!(
                r#"{{"action":"closeProject","session":"{}","revision":"{}","operation":"{operation:032x}","discard":false,"quit":{quit}}}"#,
                page.score.session, page.score.revision,
            )).deserialize().unwrap()
        }

        let recovery = Recovery::default();
        let mut host = native_host();
        let a = open(&mut host, 1);
        let b = open(&mut host, 2);
        let slot = Arc::new(Mutex::new(EditorHost::Open(Box::new(host))));
        assert!(matches!(
            drain(&slot, true),
            Close::Decision { poisoned: false }
        ));
        assert_eq!(
            project_call(&slot, &recovery, close(&a, 3, true), true)
                .unwrap_err()
                .reason,
            "documentsOpen"
        );
        assert_eq!(
            project_call(&slot, &recovery, close(&b, 4, true), true)
                .unwrap_err()
                .reason,
            "documentsOpen"
        );
        let (result, finish) = project_call(&slot, &recovery, close(&a, 5, false), true).unwrap();
        assert!(matches!(result, ProjectResult::Closed { session } if session == a.score.session));
        assert!(!finish);
        assert_eq!(
            project_call(&slot, &recovery, close(&a, 5, true), true)
                .unwrap_err()
                .reason,
            "operationConflict"
        );
        assert_eq!(
            project_call(&slot, &recovery, close(&b, 4, true), true)
                .unwrap_err()
                .reason,
            "documentsOpen"
        );

        // A request from a different host cannot close this window even if
        // both have a sole score with the same revision and operation number.
        let foreign = open(&mut native_host(), 1);
        assert_eq!(
            project_call(&slot, &recovery, close(&foreign, 6, true), true)
                .unwrap_err()
                .reason,
            "closedSession"
        );
        assert_eq!(
            project_call(&slot, &recovery, close(&b, 6, true), false)
                .unwrap_err()
                .reason,
            "sessionUnavailable"
        );
        assert!(matches!(
            drain(&slot, true),
            Close::Decision { poisoned: false }
        ));

        let modal = recovery.offer().unwrap();
        let (result, finish) = project_call(&slot, &recovery, close(&b, 6, true), true).unwrap();
        assert!(matches!(result, ProjectResult::Closed { session } if session == b.score.session));
        assert!(finish);
        assert!(recovery.retire());
        assert!(!recovery.decide(modal, true));
        assert!(recovery.admits_command());
        assert!(matches!(*slot.lock().unwrap(), EditorHost::Closed));
        assert_eq!(
            project_call(&slot, &recovery, close(&b, 6, true), true)
                .unwrap_err()
                .reason,
            "sessionUnavailable"
        );
    }

    #[test]
    fn native_decision_and_committed_replacement_fence_queued_host_work() {
        for reload in [false, true] {
            let slot = Arc::new(Mutex::new(EditorHost::Open(Box::new(native_host()))));
            let recovery = Arc::new(Recovery::default());
            recovery.committed_page();
            assert!(recovery.admits_command());
            let initial = recovery.offer().unwrap();
            assert!(recovery.offer().is_none());
            assert!(!recovery.decide(initial, false));
            assert!(recovery.admits_command());

            let mut running = command_slot(&slot, &recovery).unwrap();
            let EditorHost::Open(host) = &mut *running else {
                panic!("expected an open Host");
            };
            let open: OpenCall = serde_json::from_value(serde_json::json!({
                "score":"guitar","documentOperation":"00000000000000000000000000000001",
                "page":{"first":1,"count":1,"step":{"base":"quarter","dots":0},"voice":1}
            }))
            .unwrap();
            let live = host.open(open.clone()).unwrap();
            let close: ProjectCall = serde_json::from_value(serde_json::json!({
                "action":"closeProject","session":live.score.session,"revision":live.score.revision,
                "operation":"00000000000000000000000000000002","quit":true,"discard":false,
            }))
            .unwrap();
            let mutation: SubmitCall = serde_json::from_value(serde_json::json!({
                "intent":{"session":live.score.session,"expected":live.score.revision,
                    "operation":"00000000000000000000000000000003","action":{"do":"edit","edits":[{
                        "do":"insertFret","at":{"staff":live.staff,"voice":1,"measure":live.score.measures[0].measure,"onset":"0"},
                        "value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":7}
                    }]}},
                "page":{"first":1,"count":1,"step":{"base":"quarter","dots":0},"voice":1}
            }))
            .unwrap();
            let start = std::sync::Barrier::new(4);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    start.wait();
                    let pending_open = || {
                        let mut slot = command_slot(&slot, &recovery)?;
                        let EditorHost::Open(host) = &mut *slot else {
                            panic!("the rejected queue must not be the drain owner");
                        };
                        host.open(open)
                    };
                    assert_eq!(pending_open().unwrap_err().reason, "sessionUnavailable");
                });
                scope.spawn(|| {
                    start.wait();
                    assert_eq!(
                        project_call(&slot, &recovery, close, true)
                            .unwrap_err()
                            .reason,
                        "sessionUnavailable"
                    );
                });
                scope.spawn(|| {
                    start.wait();
                    let pending_submit = || {
                        let mut slot = command_slot(&slot, &recovery)?;
                        let EditorHost::Open(host) = &mut *slot else {
                            panic!("the rejected queue must not be the drain owner");
                        };
                        host.submit(mutation)
                    };
                    assert_eq!(pending_submit().unwrap_err().reason, "sessionUnavailable");
                });
                start.wait();
                if reload {
                    recovery.committed_page();
                } else {
                    let token = recovery.offer().unwrap();
                    assert!(recovery.admits_command());
                    assert!(recovery.decide(token, true));
                }
                assert!(matches!(*running, EditorHost::Open(_)));
                drop(running);
            });
            assert!(matches!(drain(&slot, false), Close::Ready));
            assert!(matches!(drain(&slot, false), Close::Closed));
        }
    }

    #[test]
    fn ordinary_close_and_quit_offer_recovery_before_a_held_action_finishes() {
        for missing_webview in [false, true] {
            let slot = Arc::new(Mutex::new(EditorHost::Open(Box::new(native_host()))));
            let recovery = Recovery::default();
            recovery.committed_page();
            assert!(
                !recovery_before_wait(&slot, true),
                "a clean idle shell can drain"
            );

            let running = command_slot(&slot, &recovery).unwrap();
            assert!(
                !recovery_before_wait(&slot, false),
                "a busy Host is not page-loss evidence"
            );
            if !missing_webview {
                recovery.page_lost();
            }
            assert!(recovery_before_wait(
                &slot,
                missing_webview || recovery.detached()
            ));

            let first = recovery.offer().unwrap();
            assert!(!recovery.decide(first, false));
            assert!(matches!(*running, EditorHost::Open(_)));
            let second = recovery.offer().unwrap();
            assert!(
                !recovery.decide(first, true),
                "a retired dialog cannot confirm another"
            );
            assert!(recovery.decide(second, true));
            assert!(!recovery.admits_command());
            assert!(
                matches!(*running, EditorHost::Open(_)),
                "confirmation cannot interrupt the action"
            );
            drop(running);

            assert!(matches!(drain(&slot, false), Close::Ready));
            assert!(matches!(drain(&slot, false), Close::Closed));
        }
    }

    #[test]
    fn an_unowned_clean_host_closes_and_a_fenced_owner_cannot_be_restored() {
        let slot = Arc::new(Mutex::new(EditorHost::Open(Box::new(native_host()))));
        assert!(matches!(drain(&slot, true), Close::Ready));
        let recovery = Recovery::default();
        recovery.page_lost();
        recovery.committed_page();
        recovery.committed_page();
        assert!(recovery.detached());
        assert!(!recovery.admits_command());
    }

    #[cfg(unix)]
    #[test]
    fn confirmed_native_close_preserves_recoverable_work_even_after_lock_poison() {
        use serde_json::{Value as Json, json};

        fn call(host: &mut Host, request: Json) -> Json {
            let response: Json = serde_json::from_str(&host.answer(&request.to_string())).unwrap();
            assert!(response.get("ok").is_some(), "{response}");
            response["ok"].clone()
        }

        fn name(operation: u128) -> String {
            format!("{operation:032x}")
        }

        let library =
            std::env::temp_dir().join(format!("too-loud-native-recovery-{}", Uuid::new_v4()));
        let mut host = native_host().with_native_library(library.clone());
        let request = json!({"first":1,"count":1,"step":{"base":"quarter","dots":0},"voice":1});
        let open = |operation: u128| json!({"call":"open","score":"guitar","documentOperation":name(operation),"page":request});
        let project = |host: &mut Host, page: &Json, mut action: Json| {
            action["call"] = json!("project");
            action["session"] = page["score"]["session"].clone();
            action["revision"] = page["score"]["revision"].clone();
            call(host, action)
        };
        let submit = |host: &mut Host, page: &Json, operation: u128, edit: Json| {
            let answer = call(
                host,
                json!({"call":"submit","page":request,"intent":{
                    "session":page["score"]["session"],"expected":page["score"]["revision"],
                    "operation":name(operation),"action":{"do":"edit","edits":[edit]}
                }}),
            );
            assert_eq!(answer["reply"]["result"], "done");
            answer["page"].clone()
        };
        let note = |page: &Json| {
            page["score"]["parts"][0]["staves"][0]["bars"][0]["voices"][0]["cells"][0]["notes"][0]
                .clone()
        };
        let a = call(&mut host, open(1));
        let dirty = submit(
            &mut host,
            &a,
            2,
            json!({"do":"insertFret","at":{
                "staff":a["staff"],"voice":1,"measure":a["score"]["measures"][0]["measure"],"onset":"0"},
                "value":{"base":"quarter","dots":0},"stop":{"string":1,"fret":2}
            }),
        );
        let saved = project(
            &mut host,
            &dirty,
            json!({"action":"save","operation":name(3)}),
        );
        assert_eq!(saved["project"], json!({"id":"1","dirty":false}));
        let working = submit(
            &mut host,
            &dirty,
            4,
            json!({"do":"changeFret","note":note(&dirty)["note"],
                "stop":{"string":1,"fret":7}
            }),
        );
        assert_eq!(note(&working)["midi"], 71);
        let b = call(&mut host, open(5));
        assert_ne!(b["score"]["session"], working["score"]["session"]);
        let slot = Arc::new(Mutex::new(EditorHost::Open(Box::new(host))));
        let poisoning = Arc::clone(&slot);
        assert!(
            std::thread::spawn(move || {
                let _slot = poisoning.lock().unwrap();
                panic!("test-only mutex poison after a durable edit");
            })
            .join()
            .is_err()
        );

        let recovery = Recovery::default();
        assert!(matches!(
            drain(&slot, true),
            Close::Decision { poisoned: true }
        ));
        let first = recovery.offer().unwrap();
        assert!(!recovery.decide(first, false));
        assert!(slot.is_poisoned());
        let next = recovery.offer().unwrap();
        assert!(recovery.decide(next, true));
        assert!(matches!(drain(&slot, false), Close::Ready));
        assert!(!slot.is_poisoned());

        {
            let mut reader = native_host().with_native_library(library.clone());
            let owner = call(&mut reader, open(1));
            let offer = project(&mut reader, &owner, json!({"action":"open","id":"1"}));
            assert_eq!(offer["kind"], "recovery");
            assert_eq!(offer["hasSaved"], true);
            let restored = project(
                &mut reader,
                &owner,
                json!({"action":"recover","id":"1","token":offer["token"]}),
            );
            assert_eq!(restored["kind"], "opened");
            assert_ne!(
                restored["page"]["score"]["session"],
                working["score"]["session"]
            );
            assert_eq!(note(&restored["page"])["midi"], 71);
            assert_eq!(restored["page"]["project"], json!({"id":"1","dirty":true}));
            assert_eq!(restored["page"]["canUndo"], false);
            let closed = project(
                &mut reader,
                &restored["page"],
                json!({"action":"closeProject","operation":name(6),"discard":true,"quit":false}),
            );
            assert_eq!(closed["kind"], "closed");
            let saved = project(&mut reader, &owner, json!({"action":"open","id":"1"}));
            assert_eq!(saved["kind"], "opened");
            assert_eq!(note(&saved["page"])["midi"], 66);
            assert_eq!(saved["page"]["project"], json!({"id":"1","dirty":false}));
        }
        std::fs::remove_dir_all(library).unwrap();
    }
}
