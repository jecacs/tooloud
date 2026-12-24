//! Linux child ownership for one parser and its optional Node helper.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::Duration;

use nix::errno::Errno;
use nix::sys::prctl::set_child_subreaper;
use nix::sys::signal::{SigSet, Signal, kill};
use nix::sys::signalfd::{SfdFlags, SignalFd};
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::Pid;

pub(super) fn run(name: &OsStr) -> u8 {
    let start = || {
        let mut mask = SigSet::empty();
        mask.add(Signal::SIGUSR1);
        mask.thread_block()?;
        let control = SignalFd::with_flags(&mask, SfdFlags::SFD_CLOEXEC | SfdFlags::SFD_NONBLOCK)?;
        let children = adopt()?;
        let child = Command::new("/usr/bin/prlimit")
            .args(["--as=1073741824", "--cpu=8", "--core=0", "--"])
            .arg(std::env::current_exe()?)
            .arg(name)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::null())
            .spawn()?;
        Ok::<_, io::Error>((control, children, child))
    };
    let Ok((control, children, child)) = start() else {
        return 1;
    };
    match watch(child, &children, || Ok(control.read_signal()?.is_some())) {
        Ok(Some(status)) => status
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .unwrap_or(70),
        Ok(None) | Err(_) => 70,
    }
}

fn adopt() -> io::Result<PathBuf> {
    let children = PathBuf::from(format!("/proc/self/task/{}/children", std::process::id()));
    fs::metadata(&children)?;
    // This process starts no other jobs. A Node child orphaned by a killed or
    // crashed parser is reparented here, where it can be reaped by its owner.
    set_child_subreaper(true)?;
    Ok(children)
}

fn watch(
    mut child: Child,
    children: &Path,
    mut stop: impl FnMut() -> io::Result<bool>,
) -> io::Result<Option<ExitStatus>> {
    let result = wait_for_exit(&mut child, &mut stop);
    let stopped = if matches!(result, Ok(Some(_))) {
        Ok(())
    } else {
        let _ = child.kill();
        child.wait().map(|_| ())
    };
    let reaped = reap_adopted(children);
    stopped?;
    reaped?;
    result
}

fn wait_for_exit(
    child: &mut Child,
    mut stop: impl FnMut() -> io::Result<bool>,
) -> io::Result<Option<ExitStatus>> {
    loop {
        if stop()? {
            return Ok(None);
        }
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn reap_adopted(children: &Path) -> io::Result<()> {
    loop {
        match waitpid(None, Some(WaitPidFlag::WNOHANG)) {
            Ok(WaitStatus::StillAlive) => {
                // The kernel lists only this process's children. With one
                // reaping thread, every listed PID remains owned until waitpid.
                for id in fs::read_to_string(children)?.split_ascii_whitespace() {
                    if let Ok(pid) = id.parse::<i32>()
                        && pid > 0
                    {
                        let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
                    }
                }
                thread::sleep(Duration::from_millis(1));
            }
            Ok(_) | Err(Errno::EINTR) => (),
            Err(Errno::ECHILD) => return Ok(()),
            Err(error) => return Err(error.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;
    use std::time::Instant;

    const CHILD: &str = "TOO_LOUD_GUARDIAN_TEST_CHILD";
    const TEST: &str = "reaper::tests::cancellation_adopts_and_reaps_the_parser_descendant";

    #[test]
    fn cancellation_adopts_and_reaps_the_parser_descendant() {
        if std::env::var_os(CHILD).is_some() {
            // The reaper attribute belongs only to this test subprocess.
            let children = adopt().unwrap();
            let mut parser = Command::new("/usr/bin/sh")
                .args(["-c", "/usr/bin/sleep 120 & echo $$ $!; wait"])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let pids = {
                use std::io::BufRead;
                let stdout = parser.stdout.take().unwrap();
                let mut line = String::new();
                io::BufReader::new(stdout).read_line(&mut line).unwrap();
                line.split_ascii_whitespace()
                    .map(|id| id.parse::<u32>().unwrap())
                    .collect::<Vec<_>>()
            };
            assert_eq!(pids.len(), 2);
            assert!(watch(parser, &children, || Ok(true)).unwrap().is_none());
            for pid in pids {
                assert!(!Path::new("/proc").join(pid.to_string()).exists());
            }
            return;
        }
        let mut guard = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST])
            .process_group(0)
            .env(CHILD, "1")
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = guard.try_wait().unwrap() {
                assert!(status.success());
                return;
            }
            if Instant::now() >= deadline {
                let group = Pid::from_raw(i32::try_from(guard.id()).unwrap());
                let _ = nix::sys::signal::killpg(group, Signal::SIGKILL);
                let _ = guard.wait();
                panic!("the test guardian did not finish");
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}
