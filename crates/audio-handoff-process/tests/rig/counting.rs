//! Counts how often a thread allocates or frees memory.
//!
//! A program that wants the count makes [`Counting`] its global allocator.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    /// Initialized at compile time and without a destructor, so using it
    /// allocates nothing itself.
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

/// The allocator of the system, with a count for each thread.
pub struct Counting;

/// How often this thread has allocated, grown or freed memory. Without
/// [`Counting`] as the allocator of the program this stays zero.
pub fn allocations() -> u64 {
    COUNT.get()
}

fn count() {
    COUNT.set(COUNT.get() + 1);
}

// SAFETY: each method passes its arguments on to the allocator of the system
// and returns what that returns. Counting touches only a number of the thread.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller promises what `System` needs.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller promises what `System` needs.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        // SAFETY: the memory came from `System` through this allocator, and
        // the caller promises the rest.
        unsafe { System.realloc(memory, layout, size) }
    }

    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        count();
        // SAFETY: the memory came from `System` through this allocator, and
        // the caller promises the rest.
        unsafe { System.dealloc(memory, layout) }
    }
}
