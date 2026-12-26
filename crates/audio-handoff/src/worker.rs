//! The worker's side of the exchange.

use crate::slot::{Slot, Ticket};
use crate::{Enlistment, ForeignRegion, Generation, Layout, Region};

/// The endpoint of one worker, on a thread or in another process.
///
/// It takes a period, reads the inputs, writes the outputs and completes the
/// period. Between taking and completing nothing here allocates, locks or
/// panics. It never learns of a deadline: if it comes too late, the result is
/// not played, and the next period shows what passed it by.
#[derive(Debug)]
#[cfg_attr(test, derive(Clone))]
pub struct Worker<R> {
    region: R,
    layout: Layout,
    generation: Generation,
    enlistment: Option<Enlistment>,
    held: Option<Held>,
    /// The outputs that were written since the period was taken.
    written: Box<[bool]>,
    /// The frame after the last period that this worker was given.
    expected: Option<u64>,
}

/// The period that the worker has taken.
#[derive(Clone, Copy, Debug)]
struct Held {
    slot: usize,
    ticket: Ticket,
    frames: usize,
}

/// A period that a worker was given.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Given {
    /// The number of the period. It starts again after 2³⁸ periods.
    pub sequence: u64,
    /// The device frame of its first sample.
    pub first: u64,
    /// Its length.
    pub frames: usize,
    /// The frames between the last period of this worker and this one: periods
    /// that it was not given, and frames that the device lost.
    pub passed_by: u64,
}

impl<R: Region> Worker<R> {
    /// Opens a region as the worker of a generation. The control side attaches
    /// the generation once the worker has reported that this succeeded.
    ///
    /// This is the entry point for a worker in another process. A generation
    /// has one worker. Whoever proves that it is gone counts on that. A local
    /// worker opened by its control can instead give itself back as
    /// [`crate::Gone::returned`].
    ///
    /// # Errors
    ///
    /// [`ForeignRegion`] if the region was prepared by another version, with
    /// other dimensions or not at all.
    pub fn open(region: R, layout: Layout, generation: Generation) -> Result<Self, ForeignRegion> {
        layout.recognize(&region)?;
        Ok(Self::new(region, layout, generation, None))
    }

    pub(crate) fn new(
        region: R,
        layout: Layout,
        generation: Generation,
        enlistment: Option<Enlistment>,
    ) -> Self {
        Self {
            region,
            layout,
            generation,
            enlistment,
            held: None,
            written: vec![false; layout.outputs()].into_boxed_slice(),
            expected: None,
        }
    }

    pub(crate) fn into_enlistment(self) -> Option<Enlistment> {
        self.enlistment
    }

    /// The generation of this worker.
    pub fn generation(&self) -> Generation {
        self.generation
    }

    /// Takes the period that is offered to this generation, if there is one.
    ///
    /// A worker has one period at a time. While it holds one it gets no other.
    pub fn take(&mut self) -> Option<Given> {
        if self.held.is_some() {
            return None;
        }
        let (index, slot, ticket) = (0..self.layout.slots()).find_map(|index| {
            let slot = self.layout.slot(&self.region, index)?;
            Some((index, slot, slot.take(self.generation)?))
        })?;
        let (first, frames) = slot.period();
        self.held = Some(Held {
            slot: index,
            ticket,
            frames,
        });
        self.written.fill(false);
        let passed_by = first.saturating_sub(self.expected.unwrap_or(first));
        self.expected = Some(first.saturating_add(frames as u64));
        Some(Given {
            sequence: ticket.sequence,
            first,
            frames,
            passed_by,
        })
    }

    /// Copies an input of the taken period, counted from 0. Whatever is longer
    /// than the period, or not there at all, is silence.
    pub fn input(&self, channel: usize, into: &mut [f32]) {
        into.fill(0.0);
        if let Some((slot, held)) = self.held() {
            let places = slot.input(channel).iter().take(held.frames);
            for (sample, place) in into.iter_mut().zip(places) {
                *sample = f32::from_bits(place.load());
            }
        }
    }

    /// Writes an output of the taken period, counted from 0. If there are
    /// fewer samples than frames, the rest is silence.
    pub fn output(&mut self, channel: usize, samples: &[f32]) {
        if let Some((slot, held)) = self.held() {
            write(slot, channel, held.frames, samples);
        }
        if let Some(written) = self.written.get_mut(channel) {
            *written = true;
        }
    }

    /// Gives the period back with its outputs. An output that was not written
    /// is silence. Returns whether there was a period to give back.
    pub fn complete(&mut self) -> bool {
        let Some((slot, held)) = self.held() else {
            return false;
        };
        // In the slot there is still the block of an earlier period.
        for (channel, written) in self.written.iter().enumerate() {
            if !written {
                write(slot, channel, held.frames, &[]);
            }
        }
        let given_back = slot.give_back(held.ticket);
        self.held = None;
        given_back
    }

    /// Everything that a worker remembers from one period to the next.
    #[cfg(test)]
    pub(crate) fn between_two_calls(&self) -> (Vec<bool>, Option<u64>) {
        assert!(self.held.is_none());
        (self.written.to_vec(), self.expected)
    }

    fn held(&self) -> Option<(Slot<'_>, Held)> {
        let held = self.held?;
        Some((self.layout.slot(&self.region, held.slot)?, held))
    }
}

fn write(slot: Slot<'_>, channel: usize, frames: usize, samples: &[f32]) {
    let samples = samples.iter().copied().chain(std::iter::repeat(0.0));
    let places = slot.output(channel).iter().take(frames);
    for (place, sample) in places.zip(samples) {
        place.store(sample.to_bits());
    }
}
