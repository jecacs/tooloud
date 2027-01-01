//! A worker in a process of its own: how it starts, how it ends, and the proof
//! that it is gone.
//!
//! The process gets two things from the one that starts it. Its standard input
//! is the file of the region. Its standard output is a line, one end of a
//! socket whose other end the starter keeps. The worker takes these bootstrap
//! handles before it starts processing and redirects both standard streams
//! to the null device. It reports its status through the private socket.
//! Once the starter is gone the socket ends, and that ends the worker.

use std::error::Error;
use std::ffi::c_int;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::os::fd::{AsFd, AsRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, ExitStatus, abort};
use std::sync::{Mutex, PoisonError};
use std::thread;

use librecompose_audio_handoff::{Enlistment, Generation, Gone, Layout};

use crate::{Mapping, RegionFile};

unsafe extern "C" {
    fn dup2(old_fd: c_int, new_fd: c_int) -> c_int;
}

/// A process that was started as the worker of a generation.
///
/// If this is dropped, the line ends and the worker with it, but nobody reaps
/// it. Only [`reap`](Self::reap) gives the proof that it is gone.
#[derive(Debug)]
pub struct WorkerProcess {
    enlistment: Enlistment,
    child: Child,
    line: UnixStream,
}

impl WorkerProcess {
    /// Starts a program that calls [`from_starter`]. The command brings its
    /// arguments, its environment and its standard error. Standard input and
    /// standard output are set here.
    ///
    /// Give the registration of the sole worker to start on this prepared
    /// region. The caller passes its numeric generation to the child.
    ///
    /// Several threads may start workers, and they do so one after the other. A
    /// process that something else starts at the same moment can keep the line
    /// of a dead worker open.
    ///
    /// # Errors
    ///
    /// [`StartError::Unavailable`] if the registration has already been
    /// claimed or reclaimed. Only [`StartError::NotStarted`] carries proof
    /// that no worker was started.
    pub fn start(
        command: Command,
        region: &RegionFile,
        enlistment: &Enlistment,
    ) -> Result<Self, StartError> {
        if !enlistment.claim_start() {
            return Err(StartError::Unavailable);
        }
        match spawn(command, region) {
            Ok((child, line)) => Ok(Self {
                enlistment: enlistment.clone(),
                child,
                line,
            }),
            // A command that fails leaves no process behind.
            Err(error) => Err(StartError::NotStarted(NotStarted {
                gone: Gone::vouched(enlistment.clone()),
                error,
            })),
        }
    }

    /// The generation of the worker.
    pub fn generation(&self) -> Generation {
        self.enlistment.generation()
    }

    /// The starter's end of the private status line. EOF means the peer
    /// closed its handles and cannot prove that the worker exited. Use
    /// [Self::reap] for that proof. A worker that finishes bootstrap does not
    /// pass the line to children through their standard output. Its watchdog
    /// reads and discards data here. Shutting down the writing half ends it.
    pub fn line(&self) -> &UnixStream {
        &self.line
    }

    /// Ends the process at once, whatever it is doing. Killing one that is
    /// already dead changes nothing.
    ///
    /// # Errors
    ///
    /// Whatever the system says.
    pub fn kill(&mut self) -> io::Result<()> {
        self.child.kill()
    }

    /// Waits for the end of the process, and returns the proof that it can
    /// touch the region no more, and how it ended.
    ///
    /// The system lets go of a process only when all of its threads have
    /// stopped and its memory is unmapped. A process that the worker itself
    /// has started is not covered.
    ///
    /// # Errors
    ///
    /// Whatever the system says. That is no proof, so the worker keeps its
    /// slot. It happens if this process ignores the signal `SIGCHLD`, which it
    /// can inherit from the program that started it: the system then forgets a
    /// child as soon as it ends.
    pub fn reap(mut self) -> io::Result<(Gone, ExitStatus)> {
        let status = self.child.wait()?;
        Ok((Gone::vouched(self.enlistment), status))
    }
}

/// Starts a program with the file as its standard input and one end of a line
/// as its standard output. Returns the other end.
fn spawn(mut command: Command, region: &RegionFile) -> io::Result<(Child, UnixStream)> {
    // Until it runs its program, a new process has a copy of everything that is
    // open here. If two workers started at once, one could have the other's end
    // of a line: for a moment, and on macOS for as long as it lives, because
    // there a socket is made first and kept from other programs afterwards.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);

    let (line, theirs) = UnixStream::pair()?;
    command.stdin(region.handle()?);
    command.stdout(OwnedFd::from(theirs));
    let child = command.spawn()?;
    // The command no longer needs its copy of the worker's bootstrap end.
    drop(command);
    Ok((child, line))
}

/// Why a worker process could not start.
#[derive(Debug)]
pub enum StartError {
    /// This registration was claimed or reclaimed before this attempt.
    Unavailable,
    /// The attempt claimed the registration, but the system started no process.
    NotStarted(NotStarted),
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => formatter.write_str("the registration is unavailable"),
            Self::NotStarted(error) => error.fmt(formatter),
        }
    }
}

impl Error for StartError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Unavailable => None,
            Self::NotStarted(error) => error.source(),
        }
    }
}

/// A worker process that was not started.
#[derive(Debug)]
pub struct NotStarted {
    /// The proof that there is no worker. With it control can give the place of
    /// the generation to another one.
    pub gone: Gone,
    /// What the system said.
    pub error: io::Error,
}

impl fmt::Display for NotStarted {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the worker was not started: {}", self.error)
    }
}

impl Error for NotStarted {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.error)
    }
}

/// Takes the region and the line that [`WorkerProcess::start`] gave to this
/// process. Call this first of all in `main`, before there is another thread.
///
/// From here on this process ends as soon as the starter is gone, whatever its
/// other threads are doing. It ends without running anything else, because an
/// effect that hangs could make that wait for ever.
///
/// The line is there to be written to. A thread reads it to learn of the end of
/// the starter and drops whatever else it reads. The line has to stay in
/// blocking mode. Before returning, bootstrap redirects standard input and
/// output to the null device and keeps standard error as supplied by the
/// caller. Only the private close-on-exec copies carry status from then on.
///
/// # Errors
///
/// If this process was not started in that way, if the file does not hold a
/// prepared region of this layout, or whatever the system says.
pub fn from_starter(layout: Layout) -> io::Result<(Mapping, UnixStream)> {
    let file = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    let region = Mapping::for_worker(&file, layout)?;
    drop(file);

    let line = UnixStream::from(io::stdout().as_fd().try_clone_to_owned()?);
    // Fails if it is no socket.
    line.peer_addr()?;
    let starter = line.try_clone()?;
    let null = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/null")?;
    redirect(&null, io::stdin().as_raw_fd())?;
    redirect(&null, io::stdout().as_raw_fd())?;
    let thread = thread::Builder::new().name("starter".to_owned());
    thread.spawn(move || end_with(starter))?;
    Ok((region, line))
}

/// Replaces one bootstrap stream without leaving its descriptor vacant.
fn redirect(source: &File, destination: RawFd) -> io::Result<()> {
    loop {
        // SAFETY: source stays open, and destination is the process-owned
        // standard descriptor during single-threaded bootstrap. dup2 keeps
        // no Rust borrow and atomically replaces the destination on success.
        if unsafe { dup2(source.as_raw_fd(), destination) } >= 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Waits until the starter is gone, and ends this process.
fn end_with(mut starter: UnixStream) {
    let mut word = [0; 64];
    loop {
        match starter.read(&mut word) {
            // It should only listen, but it is there.
            Ok(1..) => {}
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Ok(0) | Err(_) => abort(),
        }
    }
}
