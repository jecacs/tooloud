//! A worker with a synthetic effect, which the tests start and kill.

#[path = "../../tests/rig/mod.rs"]
mod rig;

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Duration;

use librecompose_audio_handoff::Layout;
use librecompose_audio_handoff_process::from_starter;

use rig::counting::Counting;
use rig::processes::{LOSES, STARTER, lose_one, start_two, work_if_asked};

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn main() -> ExitCode {
    work_if_asked();
    let mut arguments = std::env::args();
    let program = arguments.next().unwrap_or_default();
    let Err(error) = match arguments.next().as_deref() {
        Some(STARTER) => start_two(program.into()),
        Some(LOSES) => lose_one(program.into()),
        Some("status-line") => {
            let mode = arguments.next().unwrap();
            let socket = arguments.next().unwrap();
            return match status_line(&mode, Path::new(&socket)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            };
        }
        _ => Err("only a test starts this program".into()),
    };
    eprintln!("{error}");
    ExitCode::FAILURE
}

fn status_line(mode: &str, socket: &Path) -> io::Result<()> {
    if mode == "helper" {
        let mut control = UnixStream::connect(socket)?;
        control.write_all(b"HELPER")?;
        let mut release = [0];
        control.read_exact(&mut release)?;
        return control.write_all(&release);
    }

    let layout = Layout::new(1, 1, 2, 64).expect("fixture layout");
    let (_region, mut status) = from_starter(layout)?;
    if mode == "inherits" {
        // The helper deliberately uses ordinary inherited standard streams.
        let _helper = Command::new(std::env::current_exe()?)
            .args(["status-line", "helper"])
            .arg(socket)
            .spawn()?;
        return status.write_all(b"READY");
    }

    let mut control = UnixStream::connect(socket)?;
    control.write_all(b"BOOTED")?;
    let mut output = io::stdout().lock();
    match mode {
        "banner" => {
            output.write_all(b"ordinary worker output\n")?;
            output.flush()?;
            eprintln!("synthetic worker diagnostic");
            status.write_all(b"READY")
        }
        "chatty" => {
            // The original bootstrap socket can fill without a reader.
            // Report the observed count to the control channel regardless.
            status.set_write_timeout(Some(Duration::from_secs(1)))?;
            let payload = [b'x'; 8192];
            let mut written = 0_u64;
            while written < 8 * 1024 * 1024 {
                let left = (8 * 1024 * 1024 - written).min(payload.len() as u64) as usize;
                match output.write(&payload[..left]) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => written += count as u64,
                }
            }
            output.flush().ok();
            control.write_all(&written.to_le_bytes())
        }
        _ => Err(io::Error::other("unknown status-line fixture mode")),
    }
}
