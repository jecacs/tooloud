//! The native window of Too Loud.
//!
//! The shell carries four calls from the page to the Rust session. It knows no
//! music. `permissions/score.toml` lists the calls, and Tauri refuses all others.

use std::sync::{Mutex, MutexGuard};

use librecompose_desktop_session::{
    CallError, CloseCall, Host, OpenCall, Page, ReadCall, SubmitCall, Submitted,
};
use tauri::{Builder, Context, State, Wry};

type Shared<'a> = State<'a, Mutex<Host>>;

// These commands are not async on purpose. Tauri runs them on the main thread,
// one after the other, so the session sees the calls in the order of the page.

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

#[tauri::command]
fn close(host: Shared<'_>, call: CloseCall) -> Result<(), CallError> {
    session(&host).close(call)
}

fn session<'a>(host: &'a Mutex<Host>) -> MutexGuard<'a, Host> {
    host.lock()
        .expect("a call that panics on the main thread ends the application")
}

/// The application with its commands. The focus check adds a window to it.
pub fn app() -> Builder<Wry> {
    Builder::default()
        .manage(Mutex::new(Host::default()))
        .invoke_handler(tauri::generate_handler![open, read, submit, close])
}

/// The configuration, the permissions and the page, all built into the program.
pub fn context() -> Context {
    tauri::generate_context!()
}
