//! One supervised import process and one replaceable waiting upload.

#[cfg(target_os = "linux")]
mod linux;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use crate::CallError;
use crate::import::Prepared;
pub(crate) use crate::import::SOURCE_LIMIT as MAX_SOURCE_BYTES;
#[cfg(target_os = "linux")]
use crate::import::{Candidate, Source, SourceFormat};

#[derive(Debug)]
pub(crate) struct SourceUpload {
    pub name: String,
    pub bytes: Vec<u8>,
}

type Completion = Result<Prepared, CallError>;

#[derive(Debug)]
pub(crate) struct Running {
    cancelled: Arc<AtomicBool>,
    reply: Receiver<Completion>,
}

impl Running {
    /// Takes the completion once. A missing worker cannot leave the UI polling.
    pub fn poll(&self) -> Option<Completion> {
        match self.reply.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(CallError::new(
                "importWorker",
                "The import worker ended without returning a result.",
            ))),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Debug)]
struct Task {
    source: SourceUpload,
    cancelled: Arc<AtomicBool>,
    reply: SyncSender<Completion>,
}

#[derive(Debug, Default)]
struct Queue {
    next: Option<Task>,
    active: Option<Arc<AtomicBool>>,
    closed: bool,
}

impl Queue {
    fn cancel_active(&self) {
        if let Some(active) = &self.active {
            active.store(true, Ordering::Relaxed);
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Worker {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Moves a complete bounded upload to the supervisor. The caller never
    /// waits for cancellation, process creation, output collection or validation.
    pub fn enqueue(&mut self, source: SourceUpload) -> Result<Running, CallError> {
        if source.bytes.is_empty() || source.bytes.len() > MAX_SOURCE_BYTES {
            return Err(CallError::new(
                "importSize",
                "The score file must contain at most 4 MiB.",
            ));
        }
        if self.thread.is_none() {
            let queue = Arc::clone(&self.queue);
            let executable = worker_path();
            let thread = thread::Builder::new()
                .name("score-import".to_owned())
                .spawn(move || {
                    supervise(&queue, |source, cancelled| {
                        parse(&executable, source, cancelled)
                    })
                })
                .map_err(|_| unavailable())?;
            self.thread = Some(thread);
        }
        let (sender, reply) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let task = Task {
            source,
            cancelled: Arc::clone(&cancelled),
            reply: sender,
        };
        let (queue, ready) = &*self.queue;
        let mut queue = queue
            .lock()
            .expect("the import queue contains no parser code");
        queue.cancel_active();
        queue.next = Some(task);
        ready.notify_one();
        Ok(Running { cancelled, reply })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            {
                let (queue, ready) = &*self.queue;
                let mut queue = queue
                    .lock()
                    .expect("the import queue contains no parser code");
                queue.cancel_active();
                queue.next = None;
                queue.closed = true;
                ready.notify_one();
            }
            // The thread owns and reaps its child. At process exit the caller
            // disposes this supervisor after releasing the session mutex.
            let _ = thread.join();
        }
    }
}

fn supervise(
    shared: &(Mutex<Queue>, Condvar),
    parse: impl Fn(&SourceUpload, &AtomicBool) -> Completion,
) {
    let (queue, ready) = shared;
    loop {
        let task = {
            let mut queue = ready
                .wait_while(
                    queue
                        .lock()
                        .expect("the import queue contains no parser code"),
                    |queue| !queue.closed && queue.next.is_none(),
                )
                .expect("the import queue contains no parser code");
            let Some(task) = queue.next.take() else {
                return;
            };
            queue.active = Some(Arc::clone(&task.cancelled));
            task
        };
        if !task.cancelled.load(Ordering::Relaxed) {
            let result = parse(&task.source, &task.cancelled);
            if !task.cancelled.load(Ordering::Relaxed) {
                let _ = task.reply.send(result);
            }
        }
        // The worker has been reaped before this supervisor starts the next
        // parse. Keep any task admitted while this one was running.
        let mut queue = queue
            .lock()
            .expect("the import queue contains no parser code");
        queue.active = None;
    }
}

fn worker_path() -> PathBuf {
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(profile)
        .join("import-worker")
}

fn parse(
    executable: &std::path::Path,
    source: &SourceUpload,
    cancelled: &AtomicBool,
) -> Completion {
    #[cfg(target_os = "linux")]
    {
        use std::time::Duration;

        let response = linux::parse(executable, source, cancelled, Duration::from_secs(10))?;
        if cancelled.load(Ordering::Relaxed) {
            return Err(cancelled_error());
        }
        // The format-specific reader identifies the format and version. The
        // supervisor independently binds the report to this upload's bytes.
        let expected = Source::new(SourceFormat::MusicXml, &source.name, &source.bytes);
        decode(&response, &expected)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (executable, source, cancelled);
        Err(unavailable())
    }
}

#[cfg(target_os = "linux")]
fn decode(response: &[u8], expected: &Source) -> Completion {
    let candidate = serde_json::from_slice::<Candidate>(response).map_err(|_| {
        CallError::new(
            "importResponse",
            "The import worker returned an invalid result.",
        )
    })?;
    let source = candidate.source();
    if source.content_id != expected.content_id || source.display_name != expected.display_name {
        return Err(CallError::new(
            "importResponse",
            "The import worker returned a result for a different score.",
        ));
    }
    Ok(candidate.prepare())
}

fn unavailable() -> CallError {
    CallError::new(
        "importUnavailable",
        "The bounded import worker is unavailable. Build the desktop import worker and check the local runtime.",
    )
}

#[cfg(target_os = "linux")]
fn cancelled_error() -> CallError {
    CallError::new("importCancelled", "The import was cancelled.")
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    pub(super) struct Scratch(PathBuf);

    impl Scratch {
        pub fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "tooloud-worker-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            let mut directory = fs::DirBuilder::new();
            use std::os::unix::fs::DirBuilderExt;
            directory.mode(0o700).create(&path).unwrap();
            Self(path)
        }

        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn decode_rejects_malformed_and_mismatched_results() {
        let expected = Source::new(SourceFormat::MusicXml, "incoming.musicxml", b"first score");
        assert_eq!(
            decode(b"not json", &expected).unwrap_err().reason,
            "importResponse"
        );
        let other = Source::new(SourceFormat::MusicXml, "incoming.musicxml", b"second score");
        let candidate = Candidate::failure(other, "fixture", "Read failure.");
        let answer = serde_json::to_vec(&candidate).unwrap();
        assert_eq!(
            decode(&answer, &expected).unwrap_err().reason,
            "importResponse"
        );
        let candidate = Candidate::failure(expected.clone(), "fixture", "Read failure.");
        let answer = serde_json::to_vec(&candidate).unwrap();
        assert_eq!(decode(&answer, &expected).unwrap().report.fatal, 1);
    }

    #[test]
    fn replacement_and_shutdown_reap_before_returning() {
        let directory = Scratch::new();
        let executable = directory.path().join("worker");
        fs::write(
            &executable,
            r#"#!/usr/bin/sh
pidfile="$(dirname "$0")/$1.pid"
case "$1" in
    first|shutdown)
        echo $$ > "$pidfile"
        exec /usr/bin/sleep 120 ;;
    replacement)
        test ! -e "/proc/$(cat "$(dirname "$0")/first.pid")" || exit 70
        cat >/dev/null
        echo malformed ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let mut worker = Worker::new();
        let queue = Arc::clone(&worker.queue);
        worker.thread = Some(thread::spawn(move || {
            supervise(&queue, |source, cancelled| {
                let response = linux::test_process(&executable, source, cancelled)?;
                let expected = Source::new(SourceFormat::MusicXml, &source.name, &source.bytes);
                decode(&response, &expected)
            });
        }));
        let upload = |name: &str| SourceUpload {
            name: name.into(),
            bytes: vec![0],
        };
        let first = worker.enqueue(upload("first")).unwrap();
        let first_pid = until(|| read_pid(directory.path().join("first.pid")));
        let replacement = worker.enqueue(upload("replacement")).unwrap();
        assert_eq!(
            until(|| replacement.poll()).unwrap_err().reason,
            "importResponse"
        );
        assert!(!first_pid.exists());
        assert!(first.cancelled.load(Ordering::Relaxed));

        let shutdown = worker.enqueue(upload("shutdown")).unwrap();
        let shutdown_pid = until(|| read_pid(directory.path().join("shutdown.pid")));
        drop(worker);
        assert!(!shutdown_pid.exists());
        assert!(shutdown.cancelled.load(Ordering::Relaxed));
    }

    fn read_pid(file: PathBuf) -> Option<PathBuf> {
        let text = fs::read_to_string(file).ok()?;
        let pid = text.trim().parse::<u32>().ok()?;
        Some(Path::new("/proc").join(pid.to_string()))
    }

    fn until<T>(mut read: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(value) = read() {
                return value;
            }
            assert!(
                Instant::now() < deadline,
                "test worker did not report progress"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
}
