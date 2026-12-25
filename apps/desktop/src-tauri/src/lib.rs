//! The native window of Too Loud.
//!
//! The shell carries calls from the page to the Rust session. It knows no
//! music. `permissions/score.toml` lists the calls, and Tauri refuses all others.

use std::sync::{Arc, Mutex};

use librecompose_desktop_session::{
    CallError, Host, ImportAcceptCall, ImportAccepted, ImportCancelCall, ImportChunkCall,
    ImportStartCall, ImportStarted, ImportStatus, ImportTokenCall, OpenCall, Page, Preview,
    PreviewCall, ProjectCall, ProjectResult, ReadCall, SubmitCall, Submitted,
};
use tauri::plugin::{self, TauriPlugin};
use tauri::{Builder, Context, Manager, RunEvent, State, Url, Webview, Window, WindowEvent, Wry};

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
async fn submit(host: Shared<'_>, call: SubmitCall) -> Result<Submitted, CallError> {
    on_session(&host, |host| host.submit(call)).await
}

#[tauri::command]
async fn preview(host: Shared<'_>, call: PreviewCall) -> Result<Preview, CallError> {
    on_session(&host, |host| host.preview_score(call)).await
}

#[tauri::command]
async fn project(host: Shared<'_>, call: ProjectCall) -> Result<ProjectResult, CallError> {
    on_session(&host, |host| host.project(call)).await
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

/// The application with its commands. The focus check adds a window to it.
pub fn app() -> Builder<Wry> {
    Builder::default()
        .manage(Arc::new(Mutex::new(EditorHost::Open(Box::default()))))
        .plugin(stay())
        .on_window_event(guard_close)
        .invoke_handler(tauri::generate_handler![
            open,
            read,
            submit,
            preview,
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
    // Finish any active call, then cancel and reap the importer and release
    // storage outside the mutex before allowing the native window to close.
    drop(owned);
    *host
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = EditorHost::Closed;
    host.clear_poison();
    Close::Ready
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
            if let Ok(root) = app.path().app_data_dir() {
                let state = app.state::<Slot>();
                if let Ok(mut slot) = state.try_lock() {
                    *slot = EditorHost::Open(Box::new(
                        Host::default().with_native_library(root.join("projects")),
                    ));
                }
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
