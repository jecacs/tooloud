//! The native window of Too Loud.
//!
//! The shell carries calls from the page to the Rust session. It knows no
//! music. `permissions/score.toml` lists the calls, and Tauri refuses all others.

use std::sync::{Arc, Mutex};

use librecompose_desktop_session::{
    CallError, Host, ImportAcceptCall, ImportAccepted, ImportCancelCall, ImportChunkCall,
    ImportStartCall, ImportStarted, ImportStatus, ImportTokenCall, OpenCall, Overview,
    OverviewCall, Page, Preview, PreviewCall, ProjectCall, ProjectResult, ReadCall,
    ScoreExportCall, ScoreExportResult, SubmitCall, Submitted,
};
use tauri::plugin::{self, TauriPlugin};
use tauri::{Builder, Context, Manager, RunEvent, State, Url, Webview, Window, WindowEvent, Wry};
use uuid::Uuid;

const EDITOR: &str = "main";
type Slot = Arc<Mutex<EditorHost>>;
type Shared<'a> = State<'a, Slot>;

enum EditorHost {
    Open(Box<Host>),
    Closing,
    Closed,
}

const REQUEST_CLOSE: &str = "window.dispatchEvent(new Event('tooloud-close-request'))";

#[tauri::command]
async fn open(host: Shared<'_>, call: OpenCall) -> Result<Page, CallError> {
    on_session(&host, |host| host.open(call)).await
}

#[tauri::command]
async fn read(host: Shared<'_>, call: ReadCall) -> Result<Page, CallError> {
    on_session(&host, |host| host.read(call)).await
}

#[tauri::command]
async fn overview(host: Shared<'_>, call: OverviewCall) -> Result<Overview, CallError> {
    on_session(&host, |host| host.overview(call)).await
}

#[tauri::command]
async fn submit(host: Shared<'_>, call: SubmitCall) -> Result<Submitted, CallError> {
    on_session(&host, |host| host.submit(call)).await
}

#[tauri::command]
async fn preview(host: Shared<'_>, call: PreviewCall) -> Result<Preview, CallError> {
    on_session(&host, |host| host.preview_score(call)).await
}

#[tauri::command]
async fn score_export(
    host: Shared<'_>,
    call: serde_json::Value,
) -> Result<ScoreExportResult, CallError> {
    let call: ScoreExportCall = serde_json::from_value(call).map_err(|_| CallError {
        reason: "badCall",
        message: "The score export request is invalid.".into(),
    })?;
    on_session(&host, |host| host.score_export(call)).await
}

#[tauri::command]
async fn project(
    host: Shared<'_>,
    window: Window,
    call: ProjectCall,
) -> Result<ProjectResult, CallError> {
    let host = Arc::clone(&host);
    tauri::async_runtime::spawn_blocking(move || {
        let (result, finish) = project_call(&host, call, window.label() == EDITOR)?;
        if finish {
            let _ = window.close();
        }
        Ok(result)
    })
    .await
    .map_err(|_| unavailable())?
}

fn project_call(
    slot: &Slot,
    call: ProjectCall,
    editor_window: bool,
) -> Result<(ProjectResult, bool), CallError> {
    if !editor_window {
        return Err(unavailable());
    }
    let mut guard = slot.lock().map_err(|_| unavailable())?;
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
async fn import_start(host: Shared<'_>, call: ImportStartCall) -> Result<ImportStarted, CallError> {
    on_session(&host, |host| host.import_start(call)).await
}

#[tauri::command]
async fn import_chunk(host: Shared<'_>, call: ImportChunkCall) -> Result<(), CallError> {
    on_session(&host, |host| host.import_chunk(call)).await
}

#[tauri::command]
async fn import_finish(host: Shared<'_>, call: ImportTokenCall) -> Result<(), CallError> {
    on_session(&host, |host| host.import_finish(call)).await
}

#[tauri::command]
async fn import_status(host: Shared<'_>, call: ImportTokenCall) -> Result<ImportStatus, CallError> {
    on_session(&host, |host| host.import_status(call)).await
}

#[tauri::command]
async fn import_cancel(host: Shared<'_>, call: ImportCancelCall) -> Result<(), CallError> {
    on_session(&host, |host| host.import_cancel(call)).await
}

#[tauri::command]
async fn import_accept(
    host: Shared<'_>,
    call: ImportAcceptCall,
) -> Result<ImportAccepted, CallError> {
    on_session(&host, |host| host.import_accept(call)).await
}

async fn on_session<T: Send + 'static>(
    host: &Slot,
    action: impl FnOnce(&mut Host) -> Result<T, CallError> + Send + 'static,
) -> Result<T, CallError> {
    let host = Arc::clone(host);
    tauri::async_runtime::spawn_blocking(move || {
        let mut host = host.lock().map_err(|_| unavailable())?;
        let EditorHost::Open(host) = &mut *host else {
            return Err(unavailable());
        };
        action(host)
    })
    .await
    .map_err(|_| unavailable())?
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
    Builder::default()
        .manage(Arc::new(Mutex::new(host)))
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
    let state = window.state::<Slot>();
    if state
        .try_lock()
        .is_ok_and(|slot| matches!(*slot, EditorHost::Closed))
    {
        return;
    }
    api.prevent_close();
    let window = window.clone();
    let host = Arc::clone(&state);
    tauri::async_runtime::spawn_blocking(move || match drain(&host, true) {
        Close::Decision => notify_close(&window),
        Close::Ready => {
            let _ = window.close();
        }
        Close::Pending => (),
    });
}

enum Close {
    Decision,
    Ready,
    Pending,
}

fn drain(host: &Slot, ask_page: bool) -> Close {
    let owned = {
        let mut slot = host
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*slot {
            EditorHost::Open(host) if ask_page && host.needs_close_decision() => {
                return Close::Decision;
            }
            EditorHost::Open(_) => std::mem::replace(&mut *slot, EditorHost::Closing),
            EditorHost::Closing => return Close::Pending,
            EditorHost::Closed => return Close::Ready,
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

fn notify_close(window: &Window) {
    if let Some(webview) = window.get_webview_window(window.label()) {
        let _ = webview.eval(REQUEST_CLOSE);
    }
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
            let state = application.state::<Slot>();
            if state
                .try_lock()
                .is_ok_and(|slot| matches!(*slot, EditorHost::Closed))
            {
                return;
            }
            api.prevent_exit();
            if let Some(window) = application.get_webview_window(EDITOR) {
                let _ = window.close();
            } else {
                let application = application.clone();
                let host = Arc::clone(&state);
                let code = code.unwrap_or(0);
                tauri::async_runtime::spawn_blocking(move || {
                    if matches!(drain(&host, false), Close::Ready) {
                        application.exit(code);
                    }
                });
            }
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

        let mut host = native_host();
        let a = open(&mut host, 1);
        let b = open(&mut host, 2);
        let slot = Arc::new(Mutex::new(EditorHost::Open(Box::new(host))));
        assert!(matches!(drain(&slot, true), Close::Decision));
        assert_eq!(
            project_call(&slot, close(&a, 3, true), true)
                .unwrap_err()
                .reason,
            "documentsOpen"
        );
        assert_eq!(
            project_call(&slot, close(&b, 4, true), true)
                .unwrap_err()
                .reason,
            "documentsOpen"
        );
        let (result, finish) = project_call(&slot, close(&a, 5, false), true).unwrap();
        assert!(matches!(result, ProjectResult::Closed { session } if session == a.score.session));
        assert!(!finish);
        assert_eq!(
            project_call(&slot, close(&a, 5, true), true)
                .unwrap_err()
                .reason,
            "operationConflict"
        );
        assert_eq!(
            project_call(&slot, close(&b, 4, true), true)
                .unwrap_err()
                .reason,
            "documentsOpen"
        );

        // A request from a different host cannot close this window even if
        // both have a sole score with the same revision and operation number.
        let foreign = open(&mut native_host(), 1);
        assert_eq!(
            project_call(&slot, close(&foreign, 6, true), true)
                .unwrap_err()
                .reason,
            "closedSession"
        );
        assert_eq!(
            project_call(&slot, close(&b, 6, true), false)
                .unwrap_err()
                .reason,
            "sessionUnavailable"
        );
        assert!(matches!(drain(&slot, true), Close::Decision));

        let (result, finish) = project_call(&slot, close(&b, 6, true), true).unwrap();
        assert!(matches!(result, ProjectResult::Closed { session } if session == b.score.session));
        assert!(finish);
        assert!(matches!(*slot.lock().unwrap(), EditorHost::Closed));
        assert_eq!(
            project_call(&slot, close(&b, 6, true), true)
                .unwrap_err()
                .reason,
            "sessionUnavailable"
        );
    }
}
