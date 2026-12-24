//! The native window of Too Loud.
//!
//! The shell carries calls from the page to the Rust session. It knows no
//! music. `permissions/score.toml` lists the calls, and Tauri refuses all others.

use std::sync::{Mutex, MutexGuard};

use librecompose_desktop_session::{
    CallError, Host, ImportAcceptCall, ImportAccepted, ImportCancelCall, ImportChunkCall,
    ImportStartCall, ImportStarted, ImportStatus, ImportTokenCall, OpenCall, Page, ReadCall,
    SubmitCall, Submitted,
};
use tauri::plugin::{self, TauriPlugin};
use tauri::{Builder, Context, Manager, RunEvent, State, Url, Webview, Wry};

type Shared<'a> = State<'a, Mutex<Host>>;

// The editor's ordinary commands run in page order on the main thread.

#[tauri::command]
fn open(host: Shared<'_>, call: OpenCall) -> Result<Page, CallError> {
    session(&host).open(call)
}

#[tauri::command]
fn read(host: Shared<'_>, call: ReadCall) -> Result<Page, CallError> {
    session(&host).read(call)
}

#[tauri::command]
fn submit(host: Shared<'_>, call: SubmitCall) -> Result<Submitted, CallError> {
    session(&host).submit(call)
}

// Tauri deserializes the invoke payload before these typed handlers. Rust
// checks the upload envelope before retaining data. Parsing, pipe I/O and
// cancellation cleanup belong to the supervisor outside the Host lock.
#[tauri::command]
async fn import_start(host: Shared<'_>, call: ImportStartCall) -> Result<ImportStarted, CallError> {
    session(&host).import_start(call)
}

#[tauri::command]
async fn import_chunk(host: Shared<'_>, call: ImportChunkCall) -> Result<(), CallError> {
    session(&host).import_chunk(call)
}

#[tauri::command]
async fn import_finish(host: Shared<'_>, call: ImportTokenCall) -> Result<(), CallError> {
    session(&host).import_finish(call)
}

#[tauri::command]
async fn import_status(host: Shared<'_>, call: ImportTokenCall) -> Result<ImportStatus, CallError> {
    session(&host).import_status(call)
}

#[tauri::command]
async fn import_cancel(host: Shared<'_>, call: ImportCancelCall) -> Result<(), CallError> {
    session(&host).import_cancel(call)
}

#[tauri::command]
async fn import_accept(
    host: Shared<'_>,
    call: ImportAcceptCall,
) -> Result<ImportAccepted, CallError> {
    session(&host).import_accept(call)
}

fn session<'a>(host: &'a Mutex<Host>) -> MutexGuard<'a, Host> {
    host.lock()
        .expect("a call that panics on the main thread ends the application")
}

/// The application with its commands. The focus check adds a window to it.
pub fn app() -> Builder<Wry> {
    Builder::default()
        .manage(Mutex::new(Host::default()))
        .plugin(stay())
        .invoke_handler(tauri::generate_handler![
            open,
            read,
            submit,
            import_start,
            import_chunk,
            import_finish,
            import_status,
            import_cancel,
            import_accept
        ])
}

/// Keeps the window on its own page. Another page would throw the music away
/// and could carry it off, and the content policy does not cover navigation.
fn stay() -> TauriPlugin<Wry> {
    plugin::Builder::new("stay")
        .on_navigation(is_own)
        .on_event(|application, event| {
            if matches!(event, RunEvent::Exit) {
                let host = application.state::<Mutex<Host>>();
                let closed = {
                    let mut host = session(&host);
                    std::mem::take(&mut *host)
                };
                // Reap the owned worker before process exit, outside the Host
                // lock and after Tauri has finished serving the editor.
                drop(closed);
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
