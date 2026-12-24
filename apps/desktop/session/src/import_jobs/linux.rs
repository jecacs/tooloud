use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use nix::fcntl::{FcntlArg, OFlag, fcntl};
use nix::poll::{PollFd, PollFlags, poll};
use nix::sys::signal::{Signal, kill, killpg};
use nix::sys::wait::{Id, WaitPidFlag, WaitStatus, waitid};
use nix::unistd::Pid;

use super::{SourceUpload, cancelled_error, unavailable};
use crate::CallError;
use crate::import::CANDIDATE_LIMIT;

const CHECK_MS: u16 = 10;

pub(super) fn parse(
    executable: &Path,
    source: &SourceUpload,
    cancelled: &AtomicBool,
    limit: Duration,
) -> Result<Vec<u8>, CallError> {
    if !executable.is_file() {
        return Err(unavailable());
    }
    let mut command = Command::new(executable);
    command
        .arg("--supervise")
        .arg(std::process::id().to_string())
        .arg(&source.name)
        .current_dir("/")
        .env_clear();
    exchange(
        command,
        &source.bytes,
        cancelled,
        limit,
        CANDIDATE_LIMIT,
        true,
    )
}

#[cfg(test)]
pub(super) fn test_process(
    executable: &Path,
    source: &SourceUpload,
    cancelled: &AtomicBool,
) -> Result<Vec<u8>, CallError> {
    let mut command = Command::new(executable);
    command.arg(&source.name);
    exchange(
        command,
        &source.bytes,
        cancelled,
        Duration::from_secs(5),
        CANDIDATE_LIMIT,
        false,
    )
}

fn exchange(
    mut command: Command,
    source: &[u8],
    cancelled: &AtomicBool,
    limit: Duration,
    response_limit: usize,
    guardian: bool,
) -> Result<Vec<u8>, CallError> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(cancelled_error());
    }
    let deadline = Instant::now() + limit;
    let mut child = OwnedChild {
        child: command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|_| unavailable())?,
        guardian,
    };
    let mut input = child.child.stdin.take();
    let mut output = child.child.stdout.take();
    nonblocking(input.as_ref().expect("piped stdin").as_fd())?;
    nonblocking(output.as_ref().expect("piped stdout").as_fd())?;

    let mut sent = 0;
    let mut response = Vec::new();
    let mut buffer = [0; 16 * 1024];
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err(cancelled_error());
        }
        if Instant::now() >= deadline {
            return Err(CallError::new(
                "importTimeout",
                "The import worker did not finish within its time limit.",
            ));
        }
        if let Some(pipe) = &mut input {
            match pipe.write(&source[sent..]) {
                Ok(0) => return Err(pipe_error()),
                Ok(written) => {
                    sent += written;
                    if sent == source.len() {
                        input = None;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => input = None,
                Err(error) if retry_io(&error) => (),
                Err(_) => return Err(pipe_error()),
            }
        }
        if let Some(pipe) = &mut output {
            let remaining = response_limit - response.len() + 1;
            let size = remaining.min(buffer.len());
            match pipe.read(&mut buffer[..size]) {
                Ok(0) => output = None,
                Ok(read) if read == remaining => {
                    return Err(CallError::new(
                        "importResponse",
                        "The import worker's result exceeded the response limit.",
                    ));
                }
                Ok(read) => response.extend_from_slice(&buffer[..read]),
                Err(error) if retry_io(&error) => (),
                Err(_) => return Err(pipe_error()),
            }
        }
        if input.is_none() && output.is_none() {
            match child.status().map_err(|_| pipe_error())? {
                WaitStatus::Exited(_, 0) if sent == source.len() => return Ok(response),
                WaitStatus::Exited(_, 1 | 126 | 127) => return Err(unavailable()),
                WaitStatus::StillAlive => (),
                _ => return Err(pipe_error()),
            }
        }
        wait_for_io(input.as_ref(), output.as_ref())?;
    }
}

fn retry_io(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

fn nonblocking(fd: BorrowedFd<'_>) -> Result<(), CallError> {
    let flags = fcntl(fd, FcntlArg::F_GETFL).map_err(|_| unavailable())?;
    let flags = OFlag::from_bits_retain(flags) | OFlag::O_NONBLOCK;
    fcntl(fd, FcntlArg::F_SETFL(flags)).map_err(|_| unavailable())?;
    Ok(())
}

fn wait_for_io(input: Option<&ChildStdin>, output: Option<&ChildStdout>) -> Result<(), CallError> {
    let check = |fds: &mut [PollFd<'_>]| match poll(fds, CHECK_MS) {
        Ok(_) | Err(nix::errno::Errno::EINTR) => Ok(()),
        Err(_) => Err(pipe_error()),
    };
    match (input, output) {
        (Some(input), Some(output)) => check(&mut [
            PollFd::new(input.as_fd(), PollFlags::POLLOUT),
            PollFd::new(output.as_fd(), PollFlags::POLLIN),
        ]),
        (Some(input), None) => check(&mut [PollFd::new(input.as_fd(), PollFlags::POLLOUT)]),
        (None, Some(output)) => check(&mut [PollFd::new(output.as_fd(), PollFlags::POLLIN)]),
        (None, None) => {
            thread::sleep(Duration::from_millis(u64::from(CHECK_MS)));
            Ok(())
        }
    }
}

fn pipe_error() -> CallError {
    CallError::new(
        "importWorker",
        "The import worker ended before completing the score. It may have exceeded its resource limits.",
    )
}

struct OwnedChild {
    child: Child,
    guardian: bool,
}

impl OwnedChild {
    fn pid(&self) -> Pid {
        // The Linux pid_t used by waitid and killpg is a positive i32.
        Pid::from_raw(i32::try_from(self.child.id()).expect("valid Linux process ID"))
    }

    fn status(&self) -> nix::Result<WaitStatus> {
        // Observe an exit without reaping the leader. This preserves ownership
        // of the process group ID until Drop has signalled it.
        match waitid(
            Id::Pid(self.pid()),
            WaitPidFlag::WEXITED | WaitPidFlag::WNOHANG | WaitPidFlag::WNOWAIT,
        ) {
            Ok(status) => Ok(status),
            Err(nix::errno::Errno::EINTR) => Ok(WaitStatus::StillAlive),
            Err(error) => Err(error),
        }
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        // The guardian adopts the parser's Node child and reaps it on cancel.
        // Both belong to this same process group, so even the fallback is
        // confined to this job. The group's leader is not yet reaped.
        if self.guardian && matches!(self.status(), Ok(WaitStatus::StillAlive)) {
            let _ = kill(self.pid(), Signal::SIGUSR1);
            let deadline = Instant::now() + Duration::from_millis(500);
            while Instant::now() < deadline {
                if matches!(
                    self.status(),
                    Ok(WaitStatus::Exited(..) | WaitStatus::Signaled(..))
                ) {
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
        // ECHILD means we no longer own the group leader's process ID.
        if self.status() != Err(nix::errno::Errno::ECHILD) {
            let _ = killpg(self.pid(), Signal::SIGKILL);
        }
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/usr/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn output_is_bounded_even_if_the_child_writes_before_reading() {
        let run = |written, permitted| {
            exchange(
                shell(&format!("head -c {written} /dev/zero; cat >/dev/null")),
                b"test source",
                &AtomicBool::new(false),
                Duration::from_secs(5),
                permitted,
                false,
            )
        };
        assert_eq!(run(128 * 1024, 128 * 1024).unwrap().len(), 128 * 1024);
        assert_eq!(
            run(128 * 1024 + 1, 128 * 1024).unwrap_err().reason,
            "importResponse"
        );
    }

    #[test]
    fn worker_exit_and_unavailable_runtime_are_distinct() {
        let result = exchange(
            shell("exit 70"),
            b"test source",
            &AtomicBool::new(false),
            Duration::from_secs(5),
            1024,
            false,
        );
        assert_eq!(result.unwrap_err().reason, "importWorker");
        let upload = SourceUpload {
            name: "test.musicxml".into(),
            bytes: vec![0],
        };
        assert_eq!(
            parse(
                Path::new("/no-such-tooloud-import-worker"),
                &upload,
                &AtomicBool::new(false),
                Duration::from_secs(5),
            )
            .unwrap_err()
            .reason,
            "importUnavailable"
        );
    }

    #[test]
    fn a_stalled_child_is_killed_and_reaped_at_the_deadline() {
        let dir = super::super::tests::Scratch::new();
        let pidfile = dir.path().join("pid");
        let mut worker = shell("echo $$ > \"$1\"; exec /usr/bin/sleep 120");
        worker.arg("timeout-test").arg(&pidfile);
        let result = exchange(
            worker,
            b"test source",
            &AtomicBool::new(false),
            Duration::from_secs(1),
            1024,
            false,
        );
        assert_eq!(result.unwrap_err().reason, "importTimeout");
        let pid = std::fs::read_to_string(pidfile).unwrap();
        assert!(!Path::new("/proc").join(pid.trim()).exists());
    }
}
