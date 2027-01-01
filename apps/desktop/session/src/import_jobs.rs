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
    supervising: bool,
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
        let (queue, ready) = &*self.queue;
        let mut queue = queue
            .lock()
            .expect("the import queue contains no parser code");
        if !queue.supervising {
            let shared = Arc::clone(&self.queue);
            let executable = worker_path();
            let thread = thread::Builder::new()
                .name("score-import".to_owned())
                .spawn(move || {
                    supervise(&shared, |source, cancelled| {
                        parse(&executable, source, cancelled)
                    })
                })
                .map_err(|_| unavailable())?;
            self.thread = Some(thread);
            queue.supervising = true;
        }
        let (sender, reply) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let task = Task {
            source,
            cancelled: Arc::clone(&cancelled),
            reply: sender,
        };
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
    let _exit = SupervisorExit(queue);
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

struct SupervisorExit<'a>(&'a Mutex<Queue>);

impl Drop for SupervisorExit<'_> {
    fn drop(&mut self) {
        let mut queue = self
            .0
            .lock()
            .expect("the import queue contains no parser code");
        // A fault can end the supervisor while another upload is waiting.
        // Disconnect that caller and allow the next enqueue to start afresh.
        queue.next = None;
        queue.active = None;
        queue.supervising = false;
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
        decode_upload(&response, &expected, Some(&source.bytes))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (executable, source, cancelled);
        Err(unavailable())
    }
}

#[cfg(all(test, target_os = "linux"))]
fn decode(response: &[u8], expected: &Source) -> Completion {
    decode_upload(response, expected, None)
}

#[cfg(target_os = "linux")]
fn decode_upload(response: &[u8], expected: &Source, supplied: Option<&[u8]>) -> Completion {
    let candidate = serde_json::from_slice::<Candidate>(response).map_err(|_| {
        CallError::new(
            "importResponse",
            "The import worker returned an invalid result.",
        )
    })?;
    let source = candidate.source();
    if source.content_id != expected.content_id
        || source.display_name != expected.display_name
        || supplied.is_some_and(|bytes| !candidate.matches_gp_proof_container(bytes))
    {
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

    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde_json::{Value, json};

    const GUITAR: &[u8] = include_bytes!("../../../../tests/fixtures/import/guitar.musicxml");
    const GUITAR_NAME: &str = "guitar.musicxml";

    pub(super) fn fixture_gp_response(source: &SourceUpload) -> Vec<u8> {
        // Only callers' synthetic score fixtures are decoded in-process.
        let candidate = crate::import::gp::parse_gp(&source.name, &source.bytes);
        serde_json::to_vec(&candidate).unwrap()
    }

    pub(super) fn real_gp_response(source: &SourceUpload) -> Vec<u8> {
        let path = worker_path();
        linux::parse(&path, source, &AtomicBool::new(false), Duration::from_secs(12))
            .unwrap_or_else(|error| {
                panic!(
                    "Worker fixture {} via {} failed with {}: {}. Build the session binaries for the tested profile first.",
                    source.name, path.display(), error.reason, error.message
                )
            })
    }

    fn invalid_measure_candidate(kind: &str) -> Vec<u8> {
        let candidate = crate::import::parse_xml_or_mxl(GUITAR_NAME, GUITAR);
        let mut envelope = serde_json::to_value(candidate).unwrap();
        let staff = &mut envelope["score"]["parts"][0]["staves"][0];
        let bar = serde_json::json!(u16::MAX);
        match kind {
            "event" => {
                staff["voices"]["1"][0]["bar"] = bar;
                staff["voices"]["1"][0]["value"]["dots"] = serde_json::json!(2);
            }
            "clef" => staff["clefs"] = serde_json::json!([[bar, [1, 1], "Treble"]]),
            "dynamic" => staff["dynamics"] = serde_json::json!([[bar, [1, 1], null, "Mf"]]),
            _ => panic!("unknown malformed worker result"),
        }
        serde_json::to_vec(&envelope).unwrap()
    }

    #[test]
    fn malformed_measure_coordinates_are_refused_before_diagnostics() {
        let source = Source::new(SourceFormat::MusicXml, GUITAR_NAME, GUITAR);
        for kind in ["event", "clef", "dynamic"] {
            let prepared = decode(&invalid_measure_candidate(kind), &source).unwrap();
            assert!(prepared.project.is_none(), "{kind}");
            assert!(!prepared.report.editable, "{kind}");
            assert_eq!(prepared.report.fatal, 1, "{kind}");
            assert_eq!(prepared.report.losses, 0, "{kind}");
            assert_eq!(
                prepared.report.diagnostics[0].code, "invalidMeasure",
                "{kind}"
            );
        }
    }

    #[test]
    fn a_valid_import_follows_a_malformed_worker_result_in_the_same_host() {
        let valid =
            serde_json::to_vec(&crate::import::parse_xml_or_mxl(GUITAR_NAME, GUITAR)).unwrap();
        let invalid = invalid_measure_candidate("event");
        let parses = AtomicUsize::new(0);
        let worker = test_worker(move |upload, _| {
            let source = Source::new(SourceFormat::MusicXml, &upload.name, &upload.bytes);
            let bytes = if parses.fetch_add(1, Ordering::Relaxed) == 0 {
                &invalid
            } else {
                &valid
            };
            decode(bytes, &source)
        });
        let mut host = crate::Host::default();
        host.replace_import_worker(worker);
        let request = json!({
            "first": 1, "count": 16, "step":{"base":"quarter","dots":0,"tuplet":null},
            "staff":null, "voice":1, "caret":null
        });
        let blank = answer(
            &mut host,
            json!({"call":"open","score":"guitar","page":request}),
        );
        let edited = answer(&mut host, json!({
            "call":"submit","page":request,
            "intent":{
                "session":blank["score"]["session"], "expected":blank["score"]["revision"],
                "operation":"00000000000000000000000000000001",
                "action":{"do":"edit","edits":[{
                    "do":"insertFret",
                    "at":{"staff":blank["staff"],"voice":1,"measure":blank["score"]["measures"][0]["measure"],"onset":"0"},
                    "value":{"base":"quarter","dots":0,"tuplet":null},"stop":{"string":1,"fret":0}
                }]}
            }
        }))["page"].clone();
        assert_eq!(edited["canUndo"], true);
        let session = &edited["score"]["session"];
        let revision = &edited["score"]["revision"];

        for generation in 1..=2 {
            let answer_start = answer(
                &mut host,
                json!({
                    "call":"importStart","session":session,"revision":revision,
                    "generation":generation.to_string(),"name":GUITAR_NAME,"size":GUITAR.len()
                }),
            );
            let token = &answer_start["token"];
            answer(
                &mut host,
                json!({"call":"importChunk","token":token,"offset":0,"data":STANDARD.encode(GUITAR)}),
            );
            answer(&mut host, json!({"call":"importFinish","token":token}));
            let reviewed = until(|| {
                let result = answer(&mut host, json!({"call":"importStatus","token":token}));
                (result["state"] != "parsing").then_some(result)
            });
            assert_eq!(reviewed["state"], "review");
            let decision = json!({"call":"importAccept","token":token,"operation":"00000000000000000000000000000002"});
            if generation == 1 {
                assert_eq!(
                    reviewed["report"]["diagnostics"][0]["code"],
                    "invalidMeasure"
                );
                let refused: Value =
                    serde_json::from_str(&host.answer(&decision.to_string())).unwrap();
                assert_eq!(refused["error"]["reason"], "importNotEditable");
                assert_eq!(
                    answer(
                        &mut host,
                        json!({"call":"read","session":session,"page":request})
                    ),
                    edited
                );
            } else {
                assert_eq!(reviewed["report"]["editable"], true);
                let accepted = answer(&mut host, decision);
                assert_ne!(accepted["receipt"]["session"], *session);
                assert_eq!(accepted["page"]["canUndo"], false);
            }
        }
    }

    fn answer(host: &mut crate::Host, call: Value) -> Value {
        let mut reply: Value = serde_json::from_str(&host.answer(&call.to_string())).unwrap();
        assert!(reply.get("ok").is_some(), "{reply}");
        reply["ok"].take()
    }

    #[test]
    fn a_supervisor_fault_disconnects_pending_work_and_allows_restart() {
        let (parsing, started) = mpsc::sync_channel(0);
        let (fail, released) = mpsc::sync_channel(0);
        let mut worker = test_worker(move |_, _| {
            parsing.send(()).unwrap();
            released.recv_timeout(Duration::from_secs(5)).unwrap();
            panic!("simulated supervisor failure");
        });
        let failed_thread = worker.thread.as_ref().unwrap().thread().id();
        let upload = || SourceUpload {
            name: GUITAR_NAME.into(),
            bytes: GUITAR.to_vec(),
        };
        let active = worker.enqueue(upload()).unwrap();
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let waiting = worker.enqueue(upload()).unwrap();
        fail.send(()).unwrap();
        assert_eq!(until(|| active.poll()).unwrap_err().reason, "importWorker");
        assert_eq!(until(|| waiting.poll()).unwrap_err().reason, "importWorker");
        assert!(!worker.queue.0.lock().unwrap().supervising);

        let _retry = worker.enqueue(upload()).unwrap();
        assert_ne!(worker.thread.as_ref().unwrap().thread().id(), failed_thread);
    }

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
        let mut worker = test_worker(move |source, cancelled| {
            let response = linux::test_process(&executable, source, cancelled)?;
            let expected = Source::new(SourceFormat::MusicXml, &source.name, &source.bytes);
            decode(&response, &expected)
        });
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

    pub(super) fn test_worker(
        parse: impl Fn(&SourceUpload, &AtomicBool) -> Completion + Send + 'static,
    ) -> Worker {
        let mut worker = Worker::new();
        let queue = Arc::clone(&worker.queue);
        queue.0.lock().unwrap().supervising = true;
        worker.thread = Some(thread::spawn(move || supervise(&queue, parse)));
        worker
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

#[cfg(all(test, target_os = "linux"))]
mod bend_checks;

#[cfg(all(test, target_os = "linux"))]
mod pairing_checks;

#[cfg(all(test, target_os = "linux"))]
mod transition_checks;

#[cfg(all(test, target_os = "linux"))]
mod vibrato_checks;

#[cfg(all(test, target_os = "linux"))]
mod pick_checks;

#[cfg(all(test, target_os = "linux"))]
mod annotation_checks;
