use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(20);
pub const EXIT_AT_CUT: i32 = 78;
const FIXTURE: &str = "TOO_LOUD_A5A_FIXTURE";

pub struct ChildFixture {
    child: Child,
    ready: PathBuf,
    resume: PathBuf,
    log: PathBuf,
}

impl ChildFixture {
    pub fn spawn(directory: &Path, name: &str, action: &str) -> Self {
        let ready = directory.join(format!("{name}.ready"));
        let resume = directory.join(format!("{name}.resume"));
        let log = directory.join(format!("{name}.log"));
        let output = File::create_new(&log).unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "closed_take_is_offered_once", "--nocapture"])
            .env(FIXTURE, action)
            .env("TOO_LOUD_A5A_ROOT", directory)
            .env("TOO_LOUD_A5A_READY", &ready)
            .env("TOO_LOUD_A5A_RESUME", &resume)
            .stdin(Stdio::null())
            .stdout(Stdio::from(output.try_clone().unwrap()))
            .stderr(Stdio::from(output))
            .spawn()
            .unwrap();
        Self {
            child,
            ready,
            resume,
            log,
        }
    }

    pub fn reached(&mut self, mark: &str) {
        let deadline = Instant::now() + DEADLINE;
        loop {
            match fs::read_to_string(&self.ready) {
                Ok(status) => {
                    assert_eq!(status, mark);
                    assert!(self.child.try_wait().unwrap().is_none());
                    return;
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => panic!("read cut witness: {error}"),
            }
            if let Some(status) = self.child.try_wait().unwrap() {
                panic!("child ended before {mark}: {status}; {}", self.output());
            }
            assert!(
                Instant::now() < deadline,
                "cut {mark} timed out; {}",
                self.output()
            );
            thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn exit_at_cut(mut self, mark: &str) -> String {
        self.reached(mark);
        self.resume_at_cut()
    }

    pub fn resume_at_cut(self) -> String {
        File::create_new(&self.resume).unwrap();
        self.complete(EXIT_AT_CUT)
    }

    pub fn complete(mut self, code: i32) -> String {
        let deadline = Instant::now() + DEADLINE;
        let status: ExitStatus = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(
                Instant::now() < deadline,
                "child exit timed out; {}",
                self.output()
            );
            thread::sleep(Duration::from_millis(1));
        };
        let output = self.output();
        assert_eq!(status.code(), Some(code), "{status}; {output}");
        output
    }

    fn output(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for ChildFixture {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub fn settings() -> Option<(String, PathBuf)> {
    let action = std::env::var(FIXTURE).ok()?;
    Some((
        action,
        std::env::var_os("TOO_LOUD_A5A_ROOT").unwrap().into(),
    ))
}

/// Rendezvous over files in the private supervisor directory. A temporary file
/// plus rename ensures the parent only sees the complete witness.
pub fn interrupt(mark: &str) -> ! {
    let ready = PathBuf::from(std::env::var_os("TOO_LOUD_A5A_READY").unwrap());
    let resume = PathBuf::from(std::env::var_os("TOO_LOUD_A5A_RESUME").unwrap());
    let partial = ready.with_extension("witness");
    fs::write(&partial, mark).unwrap();
    fs::rename(&partial, &ready).unwrap();
    let deadline = Instant::now() + DEADLINE;
    while !resume.exists() {
        assert!(Instant::now() < deadline, "resume timed out at {mark}");
        thread::sleep(Duration::from_millis(1));
    }
    process::exit(EXIT_AT_CUT);
}
