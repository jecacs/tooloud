//! FFI boundary probe: layout contract, panic containment, foreign-exception behaviour.
//! Every exported function is listed in include/lc_ffi.h; cbindgen output is diffed against it.
#![allow(unsafe_code)] // this crate *is* the boundary; deny is the crate default, allow is per crate root here
use std::mem::{align_of, offset_of, size_of};
use std::panic::{AssertUnwindSafe, catch_unwind};

pub const LC_ABI_VERSION: u32 = 1;

/// One scheduled event. Plain data, no pointers.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LcEvent {
    pub frame: u64,
    pub kind: u32,
    pub channel: u8,
    pub note: u8,
    pub velocity: u16,
}

/// Borrowed, read-only span; the caller owns the storage for the duration of the call.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LcEventSpan {
    pub ptr: *const LcEvent,
    pub len: usize,
}

/// Layout handshake filled by Rust so the C++ side can compare at runtime as well.
#[repr(C)]
pub struct LcLayout {
    pub abi_version: u32,
    pub event_size: u32,
    pub event_align: u32,
    pub off_frame: u32,
    pub off_kind: u32,
    pub off_channel: u32,
    pub off_note: u32,
    pub off_velocity: u32,
    pub span_size: u32,
}

#[repr(i32)]
pub enum LcStatus {
    Ok = 0,
    Panicked = -1,
    InvalidArgument = -2,
}

// Compile-time layout assertions on the Rust side (mirrored by static_assert in C++).
const _: () = {
    assert!(size_of::<LcEvent>() == 16);
    assert!(align_of::<LcEvent>() == 8);
    assert!(offset_of!(LcEvent, frame) == 0);
    assert!(offset_of!(LcEvent, kind) == 8);
    assert!(offset_of!(LcEvent, channel) == 12);
    assert!(offset_of!(LcEvent, note) == 13);
    assert!(offset_of!(LcEvent, velocity) == 14);
    assert!(size_of::<LcEventSpan>() == 2 * size_of::<usize>());
};

fn guard<F: FnOnce() -> i32>(f: F) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(_) => LcStatus::Panicked as i32,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lc_abi_version() -> u32 {
    LC_ABI_VERSION
}

/// # Safety
/// `out` must be null or valid for one write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lc_layout(out: *mut LcLayout) -> i32 {
    if out.is_null() {
        return LcStatus::InvalidArgument as i32;
    }
    let l = LcLayout {
        abi_version: LC_ABI_VERSION,
        event_size: size_of::<LcEvent>() as u32,
        event_align: align_of::<LcEvent>() as u32,
        off_frame: offset_of!(LcEvent, frame) as u32,
        off_kind: offset_of!(LcEvent, kind) as u32,
        off_channel: offset_of!(LcEvent, channel) as u32,
        off_note: offset_of!(LcEvent, note) as u32,
        off_velocity: offset_of!(LcEvent, velocity) as u32,
        span_size: size_of::<LcEventSpan>() as u32,
    };
    unsafe { out.write(l) };
    LcStatus::Ok as i32
}

/// Sums frames; panics (contained) when an event has kind 0xDEAD to exercise the guard.
/// # Safety
/// `span.ptr` must be valid for `span.len` reads (or len == 0); `out` valid for one write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lc_sum_frames(span: LcEventSpan, out: *mut u64) -> i32 {
    if out.is_null() || (span.ptr.is_null() && span.len != 0) {
        return LcStatus::InvalidArgument as i32;
    }
    let events: &[LcEvent] = if span.len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(span.ptr, span.len) }
    };
    guard(|| {
        let mut s = 0u64;
        for e in events {
            if e.kind == 0xDEAD {
                panic!("poisoned event at frame {}", e.frame);
            }
            s = s.wrapping_add(e.frame);
        }
        unsafe { out.write(s) };
        LcStatus::Ok as i32
    })
}

/// Panics inside `extern "C"` with no guard. Current Rust: abort ("panic in a function that cannot unwind").
#[unsafe(no_mangle)]
pub extern "C" fn lc_panic_unguarded(x: i32) -> i32 {
    if x > 0 {
        panic!("unguarded panic x={x}");
    }
    x
}

/// Same, but contained with catch_unwind -> status code.
#[unsafe(no_mangle)]
pub extern "C" fn lc_panic_guarded(x: i32) -> i32 {
    guard(|| {
        if x > 0 {
            panic!("guarded panic x={x}");
        }
        x
    })
}

/// Panics inside `extern "C-unwind"`: the panic is allowed to propagate into C++.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn lc_panic_c_unwind(x: i32) -> i32 {
    if x > 0 {
        panic!("c-unwind panic x={x}");
    }
    x
}

struct DropLog(&'static str);
impl Drop for DropLog {
    fn drop(&mut self) {
        eprintln!("[rust] drop ran: {}", self.0);
    }
}

pub type LcCallback = extern "C-unwind" fn(i32) -> i32;

/// C++ callback invoked through a Rust frame declared C-unwind: a C++ exception may pass through.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn lc_call_cb_unwind(cb: LcCallback, x: i32) -> i32 {
    let _d = DropLog("lc_call_cb_unwind frame");
    cb(x) + 1
}

/// Same, but the Rust frame is `extern "C"` (nounwind): a foreign exception must not cross it.
#[unsafe(no_mangle)]
pub extern "C" fn lc_call_cb_nounwind(cb: LcCallback, x: i32) -> i32 {
    let _d = DropLog("lc_call_cb_nounwind frame");
    cb(x) + 1
}

/// catch_unwind around a call that raises a *foreign* (C++) exception.
#[unsafe(no_mangle)]
pub extern "C" fn lc_call_cb_catch_unwind(cb: LcCallback, x: i32) -> i32 {
    match catch_unwind(AssertUnwindSafe(|| cb(x))) {
        Ok(v) => v,
        Err(_) => {
            eprintln!("[rust] catch_unwind returned Err for foreign exception");
            LcStatus::Panicked as i32
        }
    }
}

/// Nested call for the debugger experiment: C++ main -> Rust -> C++ callback -> Rust leaf.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn lc_debug_outer(cb: LcCallback, x: i32) -> i32 {
    let y = x * 2;
    cb(y) + 1
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn lc_debug_leaf(x: i32) -> i32 {
    let z = x + 40; // breakpoint target
    std::hint::black_box(z)
}
