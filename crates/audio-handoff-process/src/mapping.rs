//! The region in a file that two processes map.
//!
//! A mapped file is the stand-in of A2a. It works the same way on Linux and
//! macOS and needs nothing but the standard library and two calls. It has a
//! hole: whoever holds the file can shrink it, and the other side dies at its
//! next access. The worker therefore lets go of the file once it has mapped it,
//! but a hostile one could keep it. The product needs a memory object that a
//! worker cannot shrink.
//!
//! It belongs on a file system in memory, such as `tmpfs`. On a disk the first
//! write to a page enters the kernel, again after each time that the kernel has
//! written the page back, and it may wait there.

use std::ffi::{c_int, c_void};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::ptr::{self, NonNull};
use std::slice;
use std::sync::atomic::{AtomicU64, Ordering};

use librecompose_audio_handoff::{Layout, Region, Sample, Word};

const PROT_READ: c_int = 1;
const PROT_WRITE: c_int = 2;
const MAP_SHARED: c_int = 1;

// Both have this form and these constants on Linux and on macOS, where a
// process of 64 bits has offsets of 64 bits.
unsafe extern "C" {
    fn mmap(
        address: *mut c_void,
        length: usize,
        protection: c_int,
        flags: c_int,
        file: c_int,
        offset: i64,
    ) -> *mut c_void;

    fn munmap(address: *mut c_void, length: usize) -> c_int;
}

/// The mapping below counts on this.
const _: () = {
    assert!(size_of::<usize>() == 8);
    assert!(size_of::<Word>() == 8 && align_of::<Word>() == 8);
    assert!(size_of::<Sample>() == 4 && align_of::<Sample>() == 4);
};

/// The bytes of a region: its words and then its samples. A [`Layout`] bounds
/// both, so this cannot overflow.
fn length(layout: Layout) -> usize {
    layout.words() * size_of::<Word>() + layout.samples() * size_of::<Sample>()
}

/// A file with the memory of a region. It has no name, so nobody comes upon it,
/// and the processes that have it are those that were given it. That keeps out
/// mistakes and no attacker: another process of the same user can get at every
/// file that this one has open.
#[derive(Debug)]
pub struct RegionFile {
    file: File,
    layout: Layout,
}

impl RegionFile {
    /// Creates the file in the directory for temporary files and fills it with
    /// zeros.
    ///
    /// # Errors
    ///
    /// Whatever the file system says, for example that there is no room.
    pub fn create(layout: Layout) -> io::Result<Self> {
        static NUMBERS: AtomicU64 = AtomicU64::new(0);
        let (mut file, path) = create_file(&NUMBERS)?;
        // It goes away with the last process that has it, however that ends.
        fs::remove_file(path)?;
        // A file that only has a length gets its memory at the first access.
        // If there is none left by then, that access ends the process.
        let mut zeros = io::repeat(0).take(length(layout) as u64);
        io::copy(&mut zeros, &mut file)?;
        Ok(Self { file, layout })
    }

    /// Maps the region into this process.
    ///
    /// # Errors
    ///
    /// Whatever the system says.
    pub fn map(&self) -> io::Result<Mapping> {
        let mapping = Mapping::new(&self.file, self.layout)?;
        // This is the layout used to create the file, even before preparation.
        mapping.touch();
        Ok(mapping)
    }

    /// Another handle to the file, for a process that is about to start.
    pub(crate) fn handle(&self) -> io::Result<File> {
        self.file.try_clone()
    }
}

/// Creates a file that did not exist and that no other user can read. Its name
/// has the next number.
fn create_file(numbers: &AtomicU64) -> io::Result<(File, PathBuf)> {
    loop {
        let number = numbers.fetch_add(1, Ordering::Relaxed);
        let name = format!("too-loud-region-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true).mode(0o600);
        match options.open(&path) {
            Ok(file) => return Ok((file, path)),
            // Left behind by an earlier process with the same number.
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

/// A region that this process shares with others.
#[derive(Debug)]
pub struct Mapping {
    start: NonNull<Word>,
    layout: Layout,
}

// SAFETY: the memory belongs to no thread. It is reached through atomics alone,
// and any thread may unmap it.
unsafe impl Send for Mapping {}
// SAFETY: a shared reference gives out atomics alone.
unsafe impl Sync for Mapping {}

impl Mapping {
    /// Checks that the file holds a prepared region of the worker's layout
    /// before touching the slots.
    pub(crate) fn for_worker(file: &File, layout: Layout) -> io::Result<Self> {
        let mapping = Self::new(file, layout)?;
        // SAFETY: the mapping starts at a page boundary and its length covers
        // the fixed header of Words. The slots are used only if it matches.
        let header = unsafe { mapping.start.cast().as_ref() };
        layout
            .recognize_header(header)
            .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))?;
        mapping.touch();
        Ok(mapping)
    }

    /// Maps the bytes. The caller must know or check the layout before giving
    /// the mapping out or touching anything beyond its fixed header.
    fn new(file: &File, layout: Layout) -> io::Result<Self> {
        // An access behind the end of the file would end the process.
        if file.metadata()?.len() != length(layout) as u64 {
            let error = "the file does not have the size of the region";
            return Err(io::Error::new(ErrorKind::InvalidData, error));
        }
        // SAFETY: the kernel chooses an address where nothing is mapped yet,
        // so no memory of this process changes. The file is open and has this
        // length.
        let start = unsafe {
            mmap(
                ptr::null_mut(),
                length(layout),
                PROT_READ | PROT_WRITE,
                MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        // The one address that says that it failed is -1.
        let start = NonNull::new(start.cast()).filter(|start| start.addr().get() != usize::MAX);
        Ok(Self {
            start: start.ok_or_else(io::Error::last_os_error)?,
            layout,
        })
    }

    /// Reads all of it once, so that every page is in place before the first
    /// period.
    fn touch(&self) {
        for word in self.words() {
            word.load();
        }
        for sample in self.samples() {
            sample.load();
        }
    }
}

impl Region for Mapping {
    fn words(&self) -> &[Word] {
        // SAFETY: the mapping begins with so many words. It starts at a page,
        // which aligns them, and it stays until `self` is dropped. A `Word` is
        // an atomic for which all bits are valid, so another process may write
        // to it at any time.
        unsafe { slice::from_raw_parts(self.start.as_ptr(), self.layout.words()) }
    }

    fn samples(&self) -> &[Sample] {
        // SAFETY: the samples follow on the words, so this is inside of the
        // mapping.
        let start = unsafe { self.start.add(self.layout.words()) };
        // SAFETY: the mapping has so many samples from there to its end, and
        // eight bytes align what needs four. The rest is as for the words.
        unsafe { slice::from_raw_parts(start.cast().as_ptr(), self.layout.samples()) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: this is exactly what `mmap` returned. Every reference to it
        // borrows `self`, so none is left.
        unsafe { munmap(self.start.as_ptr().cast(), length(self.layout)) };
    }
}

#[cfg(test)]
mod tests {
    use std::io::Seek;
    use std::os::unix::fs::MetadataExt;
    use std::sync::Arc;

    use librecompose_audio_handoff::{
        Epoch, ForeignRegion, Generation, LAYOUT_VERSION, Mode, Polling, Setup, Worker,
    };

    use super::*;

    /// 48 words and 1,600 samples.
    fn layout() -> Layout {
        Layout::new(6, 2, 2, 100).expect("it is valid")
    }

    /// Numbers for files that only one test uses.
    fn numbers(test: u64) -> AtomicU64 {
        AtomicU64::new(test << 40)
    }

    #[test]
    fn the_file_of_a_region_has_no_name_and_all_of_its_memory() {
        let region = RegionFile::create(layout()).expect("there is room");
        let file = region.file.metadata().expect("it is open");
        assert_eq!(file.nlink(), 0, "it still has a name");
        assert_eq!(file.mode() & 0o777, 0o600);
        assert_eq!(file.len(), 48 * 8 + 1_600 * 4);
        assert!(file.blocks() * 512 >= file.len());
    }

    #[test]
    fn a_file_of_somebody_else_is_left_alone() {
        let (_, theirs) = create_file(&numbers(1)).expect("there is room");
        fs::write(&theirs, "theirs").expect("there is room");
        let (_, ours) = create_file(&numbers(1)).expect("the next name is free");
        assert_ne!(ours, theirs);
        assert_eq!(fs::read(&theirs).expect("it is there"), b"theirs");
        for path in [ours, theirs] {
            fs::remove_file(path).expect("it is there");
        }
    }

    #[test]
    fn the_words_lie_first_and_the_samples_right_behind_them() {
        let mut region = RegionFile::create(layout()).expect("there is room");
        let mapping = region.map().expect("it can be mapped");
        for (value, word) in (1..).zip(mapping.words()) {
            word.store(value);
        }
        for (value, sample) in (1..).zip(mapping.samples()) {
            sample.store(value);
        }
        let mut bytes = Vec::new();
        region.file.rewind().expect("it is a file");
        let count = region.file.read_to_end(&mut bytes);
        assert_eq!(count.expect("it is a file"), 48 * 8 + 1_600 * 4);
        let (words, samples) = bytes.split_at(48 * 8);
        let words = words.as_chunks().0.iter();
        assert!(words.map(|bytes| u64::from_ne_bytes(*bytes)).eq(1..=48));
        let samples = samples.as_chunks().0.iter();
        assert!(
            samples
                .map(|bytes| u32::from_ne_bytes(*bytes))
                .eq(1..=1_600)
        );
    }

    #[test]
    fn a_file_that_the_system_does_not_map_is_an_error() {
        let (file, path) = create_file(&numbers(2)).expect("there is room");
        let resized = file.set_len(length(layout()) as u64);
        resized.expect("there is room");
        // Nobody may write through this handle, and a mapping has to.
        let handle = File::open(&path).expect("it is there");
        fs::remove_file(path).expect("it is there");
        let refused = Mapping::new(&handle, layout()).expect_err("it is read-only");
        assert_eq!(refused.kind(), ErrorKind::PermissionDenied);
    }

    fn prepare(file: &RegionFile) -> Arc<Mapping> {
        let layout = file.layout;
        let setup = Setup {
            epoch: Epoch(1),
            rate: 48_000,
            inputs: layout.inputs(),
            outputs: layout.outputs(),
            queue_frames: 512,
            slots: layout.slots(),
            slot_frames: layout.slot_frames(),
            mode: Mode::OnePeriodLater,
            lease: 48_000,
            hang_limit: 256,
        };
        let region = Arc::new(file.map().expect("the host can map a blank region"));
        setup
            .prepare(Arc::clone(&region), Polling::new())
            .expect("the setup is valid");
        region
    }

    fn refuse(file: &RegionFile, layout: Layout, reason: ForeignRegion) {
        let error = Mapping::for_worker(&file.file, layout).expect_err("the layout is foreign");
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert_eq!(
            error.get_ref().and_then(|error| error.downcast_ref()),
            Some(&reason)
        );
    }

    #[test]
    fn equal_file_lengths_do_not_let_a_worker_see_another_slot_layout() {
        let two = Layout::new(1, 1, 2, 65).expect("it is valid");
        let three = Layout::new(1, 1, 3, 38).expect("it is valid");
        assert_eq!((two.words(), three.words()), (48, 64));
        for (host, foreign) in [(two, three), (three, two)] {
            let file = RegionFile::create(host).expect("there is room");
            assert_eq!(file.file.metadata().expect("it is open").len(), 1_424);
            let _host = prepare(&file);
            refuse(&file, foreign, ForeignRegion::Dimensions);

            let matched = Mapping::for_worker(&file.file, host).expect("the header matches");
            let generation = Generation::new(1).expect("it is valid");
            Worker::open(matched, host, generation).expect("the worker can attach");
        }
    }

    #[test]
    fn a_worker_reports_a_wrong_length_or_header() {
        let layout = layout();
        let file = RegionFile::create(layout).expect("there is room");
        let shorter = Layout::new(6, 2, 2, 99).expect("it is valid");
        let error = Mapping::for_worker(&file.file, shorter).expect_err("the file is too long");
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert_eq!(
            error.to_string(),
            "the file does not have the size of the region"
        );

        refuse(&file, layout, ForeignRegion::Unprepared);
        let host = prepare(&file);
        host.words()[1].store(LAYOUT_VERSION + 1);
        refuse(&file, layout, ForeignRegion::Version(LAYOUT_VERSION + 1));
    }
}
