//! Serves one session over standard input and output, one JSON call per line.
//!
//! The browser preview and the tests in JavaScript start this program to talk
//! to the same Rust session that the native window uses.

use std::io::{self, BufRead, Write};

fn main() -> io::Result<()> {
    let mut host = librecompose_desktop_session::Host::default();
    let mut output = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        writeln!(output, "{}", host.answer(&line?))?;
        output.flush()?;
    }
    Ok(())
}
