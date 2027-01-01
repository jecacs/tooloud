#![cfg(target_os = "linux")]

use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use nix::errno::Errno;
use nix::fcntl::{FcntlArg, OFlag, fcntl};
use nix::poll::{PollFd, PollFlags, poll};
use nix::sys::wait::{WaitPidFlag, waitpid};
use nix::unistd::Pid;
use serde_json::{Value, json};

const SCORE: &[u8] = include_bytes!("../../../../tests/fixtures/import/guitar.musicxml");
const WIRE_TIMEOUT: Duration = Duration::from_secs(5);
const EXIT_TIMEOUT: Duration = Duration::from_secs(2);
const REPLY_LIMIT: usize = 8 * 1024 * 1024;

#[test]
fn copied_host_with_missing_worker_cannot_use_the_checkout() {
    let mut random = [0; 8];
    getrandom::fill(&mut random).unwrap();
    let path = std::env::temp_dir().join(format!(
        "too-loud-runtime-{:016x}",
        u64::from_ne_bytes(random)
    ));
    fs::create_dir(&path).unwrap();
    let directory = Directory(path);
    let relocated = directory.0.join("session-stdio");
    let checkout = Path::new(env!("CARGO_BIN_EXE_session-stdio"));
    fs::copy(checkout, &relocated).unwrap();

    let control = review(checkout);
    assert_eq!(control["state"], "review", "{control}");
    assert_eq!(control["report"]["editable"], true, "{control}");
    let missing = review(&relocated);
    assert_eq!(missing["state"], "failed", "{missing}");
    assert!(
        missing["message"]
            .as_str()
            .unwrap()
            .contains("import worker is unavailable"),
        "{missing}"
    );
}

#[test]
fn incomplete_reply_times_out_and_drop_reaps_the_stalled_host() {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "printf '{\"ok\":'; exec /usr/bin/sleep infinity"]);
    let mut wire = Wire::spawn(command).unwrap();
    let child = Pid::from_raw(i32::try_from(wire.process.id()).unwrap());

    wait_ready(
        &wire.output,
        PollFlags::POLLIN,
        Instant::now() + WIRE_TIMEOUT,
    )
    .unwrap();
    let error = wire
        .exchange(json!({"call": "open"}), Duration::from_secs(1))
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert_eq!(error.to_string(), "host reply timed out after 6 bytes");
    assert!(wire.process.try_wait().unwrap().is_none());
    drop(wire);

    // The child's status is gone only if it was reaped.
    assert_eq!(
        waitpid(child, Some(WaitPidFlag::WNOHANG)),
        Err(Errno::ECHILD)
    );
}

fn review(executable: &Path) -> Value {
    let mut wire = Wire::spawn(Command::new(executable)).unwrap();
    let page = json!({
        "first": 1, "count": 1, "voice": 1,
        "step": {"base": "quarter", "dots": 0, "tuplet": null}
    });
    let original = wire.call(json!({"call": "open", "score": "guitar", "page": page}));
    let score = &original["score"];
    let started = wire.call(json!({
        "call": "importStart", "session": score["session"], "revision": score["revision"],
        "generation": "1", "name": "guitar.musicxml", "size": SCORE.len()
    }));
    let token = &started["token"];
    wire.call(json!({
        "call": "importChunk", "token": token, "offset": 0, "data": STANDARD.encode(SCORE)
    }));
    wire.call(json!({"call": "importFinish", "token": token}));
    let deadline = Instant::now() + Duration::from_secs(12);
    let result = loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let status = wire
            .exchange(
                json!({"call": "importStatus", "token": token}),
                remaining.min(WIRE_TIMEOUT),
            )
            .expect("import must reach review within its deadline");
        if status["state"] != "parsing" {
            break status;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let after = wire.call(json!({"call": "read", "session": score["session"], "page": page}));
    assert_eq!(after["score"], original["score"]);
    assert!(
        wire.shutdown().unwrap().success(),
        "host did not exit cleanly"
    );
    result
}

struct Directory(PathBuf);

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("session-stdio"));
        let _ = fs::remove_dir(&self.0);
    }
}

struct Wire {
    process: Child,
    output: ChildStdout,
}

impl Wire {
    fn spawn(mut command: Command) -> io::Result<Self> {
        let mut process = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let output = process.stdout.take().expect("piped host stdout");
        let wire = Self { process, output };
        nonblocking(wire.process.stdin.as_ref().expect("piped host stdin"))?;
        nonblocking(&wire.output)?;
        Ok(wire)
    }

    fn call(&mut self, request: Value) -> Value {
        self.exchange(request, WIRE_TIMEOUT).unwrap()
    }

    fn exchange(&mut self, request: Value, timeout: Duration) -> io::Result<Value> {
        let deadline = Instant::now() + timeout;
        let mut frame = Vec::new();
        if request["call"].as_str().unwrap().starts_with("import") {
            frame.extend_from_slice(b"import ");
        }
        serde_json::to_writer(&mut frame, &request)?;
        frame.push(b'\n');

        let input = self.process.stdin.as_mut().expect("piped host stdin");
        let mut remaining = frame.as_slice();
        while !remaining.is_empty() {
            wait_ready(input, PollFlags::POLLOUT, deadline)?;
            match input.write(remaining) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(written) => remaining = &remaining[written..],
                Err(error) if retry_io(&error) => (),
                Err(error) => return Err(error),
            }
        }

        let mut response: Value = serde_json::from_slice(&self.read_reply(deadline)?)?;
        assert!(response.get("ok").is_some(), "{response}");
        Ok(response["ok"].take())
    }

    fn read_reply(&mut self, deadline: Instant) -> io::Result<Vec<u8>> {
        let mut line = Vec::new();
        let mut buffer = [0; 4096];
        loop {
            wait_ready(&self.output, PollFlags::POLLIN, deadline).map_err(|error| {
                if error.kind() == io::ErrorKind::TimedOut {
                    io::Error::new(
                        error.kind(),
                        format!("host reply timed out after {} bytes", line.len()),
                    )
                } else {
                    error
                }
            })?;
            match self.output.read(&mut buffer) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(read) if line.len() + read <= REPLY_LIMIT => {
                    line.extend_from_slice(&buffer[..read]);
                    if line.ends_with(b"\n") {
                        return Ok(line);
                    }
                }
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "host reply too large",
                    ));
                }
                Err(error) if retry_io(&error) => (),
                Err(error) => return Err(error),
            }
        }
    }

    fn shutdown(&mut self) -> io::Result<ExitStatus> {
        self.process.stdin.take();
        if let Some(status) = self.reap_until(Instant::now() + EXIT_TIMEOUT)? {
            return Ok(status);
        }
        self.process.kill()?;
        self.reap_until(Instant::now() + EXIT_TIMEOUT)?
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::TimedOut, "could not reap the killed host")
            })
    }

    fn reap_until(&mut self, deadline: Instant) -> io::Result<Option<ExitStatus>> {
        loop {
            if let Some(status) = self.process.try_wait()? {
                return Ok(Some(status));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            std::thread::sleep(remaining.min(Duration::from_millis(10)));
        }
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        if let Err(error) = self.shutdown() {
            eprintln!(
                "could not clean up test host {}: {error}",
                self.process.id()
            );
        }
    }
}

fn nonblocking(pipe: &impl AsFd) -> io::Result<()> {
    let flags = OFlag::from_bits_retain(fcntl(pipe, FcntlArg::F_GETFL)?);
    fcntl(pipe, FcntlArg::F_SETFL(flags | OFlag::O_NONBLOCK))?;
    Ok(())
}

fn wait_ready(pipe: &impl AsFd, flags: PollFlags, deadline: Instant) -> io::Result<()> {
    let mut descriptors = [PollFd::new(pipe.as_fd(), flags)];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let milliseconds = u16::try_from(remaining.as_millis() + 1).unwrap_or(u16::MAX);
        match poll(&mut descriptors, milliseconds) {
            Ok(0) | Err(Errno::EINTR) => (),
            Ok(_) => return Ok(()),
            Err(error) => return Err(error.into()),
        }
    }
}

fn retry_io(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
    )
}
