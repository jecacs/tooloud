//! A stand-in for a plug-in window. It answers one question: does the editor
//! go on where it was after another native window of the application had the
//! keyboard? It says nothing about the window of a real plug-in, which draws
//! and takes keys by its own code.
//!
//! Each line on the standard input, or in the file named as the first
//! argument, opens one. To try it, press Enter in the terminal, type into the
//! new window, close it and go on typing in the score:
//!
//! ```sh
//! cargo run --release --features tauri/custom-protocol --example plugin_window_stand_in
//! ```

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::thread;

use tauri::AppHandle;
use tauri_runtime_wry::TaoWindowBuilder;
use tauri_runtime_wry::tao::dpi::LogicalSize;

fn main() {
    librecompose_desktop::app()
        .setup(|app| {
            let app = app.handle().clone();
            // Another thread waits for the lines, so the editor never does.
            thread::spawn(move || open_for_each_line(&app));
            Ok(())
        })
        .run(librecompose_desktop::context())
        .expect("the window could not start");
}

fn open_for_each_line(app: &AppHandle) {
    let source = std::env::args().nth(1).unwrap_or("/dev/stdin".into());
    let lines = BufReader::new(File::open(source).expect("the lines cannot be read")).lines();
    for (number, _) in lines.map_while(Result::ok).enumerate() {
        app.create_tao_window(move || {
            let window = TaoWindowBuilder::new()
                .with_title("Stand-in for a plug-in window")
                .with_inner_size(LogicalSize::new(420, 260))
                .with_resizable(false);
            (format!("stand-in {number}"), window)
        })
        .expect("the stand-in could not be opened");
    }
}
