//! The memory that the callback and a worker share, and its fixed layout.
//!
//! The region is a run of [`Word`]s followed by a run of [`Sample`]s:
//!
//! | Words | Content |
//! |---|---|
//! | 0 to 5 | Magic number, layout version, inputs, outputs, slots, frames of a slot |
//! | 16 × (slot + 1) | Who has the slot |
//! | the next two | First frame and length of the period in it |
//!
//! The word that says who has a slot names an offer. Bits 0 to 37 are the number
//! of the period, bits 38 to 61 the generation, and bits 62 and 63 say that the
//! offer is open (1), taken (2) or returned with a result (3). Zero says that no
//! worker has a claim to the slot.
//!
//! Each slot has the samples of every input and then of every output, one
//! channel after the other, each as long as the longest period.
//!
//! The side that owns the device writes the header before each worker starts,
//! and never reads it back. Every index and every length it uses comes from its
//! own [`Layout`].

use std::num::NonZeroUsize;
use std::sync::atomic::Ordering;
#[cfg(not(test))]
use std::sync::atomic::{AtomicU32, AtomicU64};

use crate::SetupError;
use crate::slot::Slot;
#[cfg(test)]
use crate::walk::steps::atomic::{AtomicU32, AtomicU64};

/// The version of the layout above. A worker built for another one does not
/// attach.
pub const LAYOUT_VERSION: u64 = 1;

/// Marks memory that a preparation wrote.
const MAGIC: u64 = u64::from_be_bytes(*b"TL-HANDO");
/// Words that identify the layout, at the same offsets in every region.
const HEADER_FIELDS: usize = 6;
/// Words before the first slot.
const HEADER_WORDS: usize = 16;
/// Words of a slot. 128 bytes keep two slots off one cache line, also on Apple
/// Silicon.
pub(crate) const SLOT_WORDS: usize = 16;
/// The most slots an exchange may have. The callback looks at each of them in
/// every period.
const MAX_SLOTS: usize = 64;
/// The cap on sample cells in a region or a capture queue. At the cap,
/// four-byte cells use 512 MiB. Region words, queue frame numbers and other
/// metadata are separate. At one input, the queue can add 1 GiB of frame numbers.
pub(crate) const MAX_SAMPLES: usize = 1 << 27;

/// A word through which one side hands something to another.
///
/// These accesses are sequentially consistent. A reader acquiring a value
/// published here also acquires the operations preceding its release. This
/// does not impose a two-way barrier on surrounding relaxed accesses.
///
/// It has the size and the alignment of eight bytes, and every value of them is
/// valid. An adapter may lay it over memory that other processes write to.
#[derive(Debug, Default)]
#[repr(transparent)]
pub struct Word(AtomicU64);

impl Word {
    /// Reads the word.
    pub fn load(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }

    /// Writes the word.
    pub fn store(&self, value: u64) {
        self.0.store(value, Ordering::SeqCst);
    }

    /// Writes `to` if the word is `from`, in one step. Otherwise it stays, and
    /// the error is what stands there.
    pub(crate) fn replace(&self, from: u64, to: u64) -> Result<(), u64> {
        let order = Ordering::SeqCst;
        self.0.compare_exchange(from, to, order, order).map(|_| ())
    }
}

/// A sample as the bit pattern of an `f32`.
///
/// Sample accesses are relaxed. The slot protocol publishes written samples
/// with a release on a [`Word`] and acquires that publication before using them.
///
/// It has the size and the alignment of four bytes, and every value of them is
/// valid.
#[derive(Debug, Default)]
#[repr(transparent)]
pub struct Sample(AtomicU32);

impl Sample {
    /// Reads the bits of the sample.
    pub fn load(&self) -> u32 {
        self.0.load(Ordering::Relaxed)
    }

    /// Writes the bits of the sample.
    pub fn store(&self, bits: u32) {
        self.0.store(bits, Ordering::Relaxed);
    }
}

/// Memory that the callback and a worker can both reach.
///
/// An implementation returns the same memory on every call. On a thread that
/// is a [`SharedRegion`] behind an `Arc`. Between processes it is a mapping.
pub trait Region {
    /// The header and the words of the slots.
    fn words(&self) -> &[Word];
    /// The samples of the slots.
    fn samples(&self) -> &[Sample];
}

impl<R: Region + ?Sized> Region for std::sync::Arc<R> {
    fn words(&self) -> &[Word] {
        (**self).words()
    }

    fn samples(&self) -> &[Sample] {
        (**self).samples()
    }
}

/// A region for a worker in the same process.
#[derive(Debug)]
pub struct SharedRegion {
    words: Box<[Word]>,
    samples: Box<[Sample]>,
}

impl SharedRegion {
    /// Allocates a region of a layout.
    pub fn new(layout: Layout) -> Self {
        Self {
            words: zeroed(layout.words()),
            samples: zeroed(layout.samples()),
        }
    }
}

impl Region for SharedRegion {
    fn words(&self) -> &[Word] {
        &self.words
    }

    fn samples(&self) -> &[Sample] {
        &self.samples
    }
}

/// Allocates words or samples that are all zero.
pub(crate) fn zeroed<T: Default>(count: usize) -> Box<[T]> {
    std::iter::repeat_with(T::default).take(count).collect()
}

/// The dimensions of a region.
///
/// Both sides know them before they look at the memory. A `Layout` that exists
/// has at least two slots, no empty dimension and a size that fits.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Layout {
    inputs: NonZeroUsize,
    outputs: NonZeroUsize,
    slots: NonZeroUsize,
    pub(crate) slot_frames: NonZeroUsize,
    /// The samples of one slot: the frames of all channels.
    slot_samples: NonZeroUsize,
}

impl Layout {
    /// Checks the dimensions of a region without allocating anything.
    ///
    /// # Errors
    ///
    /// [`SetupError`] names the first dimension that makes no sense, or says
    /// that they are too large together.
    pub fn new(
        inputs: usize,
        outputs: usize,
        slots: usize,
        slot_frames: usize,
    ) -> Result<Self, SetupError> {
        let inputs = NonZeroUsize::new(inputs).ok_or(SetupError::Channels)?;
        let outputs = NonZeroUsize::new(outputs).ok_or(SetupError::Channels)?;
        let slot_frames = NonZeroUsize::new(slot_frames).ok_or(SetupError::Slot)?;
        if !(2..=MAX_SLOTS).contains(&slots) {
            return Err(SetupError::Slots);
        }
        let slots = NonZeroUsize::new(slots).ok_or(SetupError::Slots)?;
        let slot_samples = inputs
            .checked_add(outputs.get())
            .and_then(|channels| channels.checked_mul(slot_frames))
            .ok_or(SetupError::TooLarge)?;
        match slot_samples.checked_mul(slots) {
            Some(samples) if samples.get() <= MAX_SAMPLES => Ok(Self {
                inputs,
                outputs,
                slots,
                slot_frames,
                slot_samples,
            }),
            _ => Err(SetupError::TooLarge),
        }
    }

    /// The words of a region with this layout.
    pub fn words(&self) -> usize {
        let slots = self.slots.get().saturating_mul(SLOT_WORDS);
        slots.saturating_add(HEADER_WORDS)
    }

    /// The samples of a region with this layout.
    pub fn samples(&self) -> usize {
        self.slots.saturating_mul(self.slot_samples).get()
    }

    /// The input channels of a period.
    pub fn inputs(&self) -> usize {
        self.inputs.get()
    }

    /// The output channels of a period.
    pub fn outputs(&self) -> usize {
        self.outputs.get()
    }

    /// The slots of the exchange.
    pub fn slots(&self) -> usize {
        self.slots.get()
    }

    /// The frames of the longest period that a slot takes.
    pub fn slot_frames(&self) -> usize {
        self.slot_frames.get()
    }

    /// Whether the memory has the size of this layout.
    pub(crate) fn fits<R: Region>(&self, region: &R) -> bool {
        region.words().len() == self.words() && region.samples().len() == self.samples()
    }

    fn header(&self) -> [u64; HEADER_FIELDS] {
        let size = |size: NonZeroUsize| size.get() as u64;
        [
            MAGIC,
            LAYOUT_VERSION,
            size(self.inputs),
            size(self.outputs),
            size(self.slots),
            size(self.slot_frames),
        ]
    }

    /// Writes the header, which is what a worker recognizes the region by.
    pub(crate) fn stamp<R: Region>(&self, region: &R) {
        for (word, value) in region.words().iter().zip(self.header()) {
            word.store(value);
        }
    }

    /// Whether somebody prepared this memory for exactly this layout.
    pub(crate) fn recognize<R: Region>(&self, region: &R) -> Result<(), ForeignRegion> {
        if !self.fits(region) {
            return Err(ForeignRegion::Dimensions);
        }
        let header = region
            .words()
            .first_chunk()
            .ok_or(ForeignRegion::Dimensions)?;
        self.recognize_header(header)
    }

    /// Checks the fixed prefix of a region before an adapter interprets its
    /// slots. The adapter checks the byte length separately.
    ///
    /// # Errors
    /// [`ForeignRegion`] if the prefix is unprepared, has another version, or
    /// describes other dimensions.
    pub fn recognize_header(&self, words: &[Word; HEADER_FIELDS]) -> Result<(), ForeignRegion> {
        let [magic, version, dimensions @ ..] = self.header();
        let [found_magic, found_version, found_dimensions @ ..] = words;
        if found_magic.load() != magic {
            return Err(ForeignRegion::Unprepared);
        }
        let found_version = found_version.load();
        if found_version != version {
            return Err(ForeignRegion::Version(found_version));
        }
        if found_dimensions
            .iter()
            .map(Word::load)
            .zip(dimensions)
            .any(|(found, expected)| found != expected)
        {
            return Err(ForeignRegion::Dimensions);
        }
        Ok(())
    }

    /// One slot of a region, or nothing if there is no such slot.
    pub(crate) fn slot<'a, R: Region>(&self, region: &'a R, index: usize) -> Option<Slot<'a>> {
        let (words, _) = region.words().get(HEADER_WORDS..)?.as_chunks();
        let mut samples = region.samples().chunks_exact(self.slot_samples.get());
        Some(Slot::new(words.get(index)?, samples.nth(index)?, self))
    }
}

/// Why a worker does not attach to a region.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ForeignRegion {
    /// No preparation wrote this memory.
    Unprepared,
    /// It has another version of the layout.
    Version(u64),
    /// It was prepared for other channels, slots or periods.
    Dimensions,
}

impl std::fmt::Display for ForeignRegion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unprepared => write!(formatter, "the region was not prepared"),
            Self::Version(version) => write!(
                formatter,
                "the region has layout version {version}, not {LAYOUT_VERSION}"
            ),
            Self::Dimensions => write!(formatter, "the region has other dimensions"),
        }
    }
}

impl std::error::Error for ForeignRegion {}
