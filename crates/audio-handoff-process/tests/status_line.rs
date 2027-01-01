use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use librecompose_audio_handoff::{Epoch, Mode, Polling, Setup};
use librecompose_audio_handoff_process::{RegionFile, WorkerProcess};

const WAIT: Duration = Duration::from_secs(10);

struct Fixture {
    directory: PathBuf,
    listener: UnixListener,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir()
            .join(format!("too-loud-status-{}-{sequence}", std::process::id(),));
        fs::create_dir(&directory).unwrap();
        let listener = UnixListener::bind(directory.join("control")).unwrap();
        listener.set_nonblocking(true).unwrap();
        Self {
            directory,
            listener,
        }
    }

    fn accept(&self) -> UnixStream {
        let deadline = Instant::now() + WAIT;
        loop {
            match self.listener.accept() {
                Ok((socket, _)) => {
                    socket.set_read_timeout(Some(WAIT)).unwrap();
                    return socket;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline, "fixture did not connect");
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("fixture control failed: {error}"),
            }
        }
    }

    fn with_worker(&self, mode: &str, f: impl FnOnce(&mut Running)) {
        let setup = Setup {
            epoch: Epoch(1),
            rate: 48_000,
            inputs: 1,
            outputs: 1,
            queue_frames: 64,
            slots: 2,
            slot_frames: 64,
            lease: 512,
            hang_limit: 512,
            mode: Mode::OnePeriodLater,
        };
        let file = RegionFile::create(setup.layout().unwrap()).unwrap();
        let mut handoff = setup
            .prepare(Arc::new(file.map().unwrap()), Polling::new())
            .unwrap();
        let enlistment = handoff.control.enlist().unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_synthetic-worker"));
        command
            .args(["status-line", mode])
            .arg(self.directory.join("control"));
        command.stderr(File::create_new(self.directory.join("stderr")).unwrap());
        let child = WorkerProcess::start(command, &file, &enlistment).unwrap();
        child.line().set_read_timeout(Some(WAIT)).unwrap();
        let mut running = Running(Some(child));
        f(&mut running);
        let (gone, result) = running.0.take().unwrap().reap().unwrap();
        assert!(result.success(), "{result}");
        assert!(handoff.control.reclaim(gone));
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.directory).unwrap();
    }
}

struct Running(Option<WorkerProcess>);

impl Running {
    fn worker(&self) -> &WorkerProcess {
        self.0.as_ref().unwrap()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(mut worker) = self.0.take() {
            let _ = worker.kill();
            let _ = worker.reap();
        }
    }
}

#[test]
fn status_carries_no_stdout_banner_and_stderr_keeps_diagnostics() {
    let fixture = Fixture::new();
    fixture.with_worker("banner", |child| {
        let mut control = fixture.accept();
        let mut marker = [0; 6];
        control.read_exact(&mut marker).unwrap();
        assert_eq!(&marker, b"BOOTED");
        let mut status = [0; 5];
        child.worker().line().read_exact(&mut status).unwrap();
        assert_eq!(&status, b"READY");
    });
    assert_eq!(
        fs::read_to_string(fixture.directory.join("stderr")).unwrap(),
        "synthetic worker diagnostic\n"
    );
}

#[test]
fn chatty_stdout_cannot_block_when_the_status_reader_is_idle() {
    let fixture = Fixture::new();
    fixture.with_worker("chatty", |_| {
        let mut control = fixture.accept();
        let mut marker = [0; 6];
        control.read_exact(&mut marker).unwrap();
        assert_eq!(&marker, b"BOOTED");
        let mut bytes = [0; 8];
        control.read_exact(&mut bytes).unwrap();
        assert_eq!(u64::from_le_bytes(bytes), 8 * 1024 * 1024);
    });
}

#[test]
fn status_reaches_eof_with_the_worker_while_its_helper_is_alive() {
    let fixture = Fixture::new();
    let mut live_helper = None;
    let mut status_line = None;
    fixture.with_worker("inherits", |child| {
        let mut helper = fixture.accept();
        let mut marker = [0; 6];
        helper.read_exact(&mut marker).unwrap();
        assert_eq!(&marker, b"HELPER");
        let mut status = child.worker().line().try_clone().unwrap();
        let mut ready = [0; 5];
        status.read_exact(&mut ready).unwrap();
        assert_eq!(&ready, b"READY");
        status_line = Some(status);
        live_helper = Some(helper);
    });
    let mut helper = live_helper.unwrap();
    let mut status = status_line.unwrap();
    status.set_nonblocking(true).unwrap();
    let eof = status.read(&mut [0]);
    helper.write_all(b" ").unwrap();
    let mut released = [0];
    helper.read_exact(&mut released).unwrap();
    assert_eq!(
        &released, b" ",
        "helper was alive after the worker was reaped"
    );
    assert_eq!(helper.read(&mut [0]).unwrap(), 0);
    assert_eq!(eof.unwrap(), 0);
}
