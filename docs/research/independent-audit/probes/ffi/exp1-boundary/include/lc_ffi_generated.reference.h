#ifndef LC_FFI_GENERATED_H
#define LC_FFI_GENERATED_H

#include <stdarg.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

#define LC_ABI_VERSION 1

enum LcStatus
#if defined(__cplusplus) || __STDC_VERSION__ >= 202311L
  : int32_t
#endif // defined(__cplusplus) || __STDC_VERSION__ >= 202311L
 {
  LcStatus_Ok = 0,
  LcStatus_Panicked = -1,
  LcStatus_InvalidArgument = -2,
};
#ifndef __cplusplus
#if __STDC_VERSION__ >= 202311L
typedef enum LcStatus LcStatus;
#else
typedef int32_t LcStatus;
#endif // __STDC_VERSION__ >= 202311L
#endif // __cplusplus

/**
 * Layout handshake filled by Rust so the C++ side can compare at runtime as well.
 */
typedef struct LcLayout {
  uint32_t abi_version;
  uint32_t event_size;
  uint32_t event_align;
  uint32_t off_frame;
  uint32_t off_kind;
  uint32_t off_channel;
  uint32_t off_note;
  uint32_t off_velocity;
  uint32_t span_size;
} LcLayout;

/**
 * One scheduled event. Plain data, no pointers.
 */
typedef struct LcEvent {
  uint64_t frame;
  uint32_t kind;
  uint8_t channel;
  uint8_t note;
  uint16_t velocity;
} LcEvent;

/**
 * Borrowed, read-only span; the caller owns the storage for the duration of the call.
 */
typedef struct LcEventSpan {
  const struct LcEvent *ptr;
  size_t len;
} LcEventSpan;

typedef int32_t (*LcCallback)(int32_t);

#ifdef __cplusplus
extern "C" {
#endif // __cplusplus

uint32_t lc_abi_version(void);

/**
 * # Safety
 * `out` must be null or valid for one write.
 */
int32_t lc_layout(struct LcLayout *out);

/**
 * Sums frames; panics (contained) when an event has kind 0xDEAD to exercise the guard.
 * # Safety
 * `span.ptr` must be valid for `span.len` reads (or len == 0); `out` valid for one write.
 */
int32_t lc_sum_frames(struct LcEventSpan span, uint64_t *out);

/**
 * Panics inside `extern "C"` with no guard. Current Rust: abort ("panic in a function that cannot unwind").
 */
int32_t lc_panic_unguarded(int32_t x);

/**
 * Same, but contained with catch_unwind -> status code.
 */
int32_t lc_panic_guarded(int32_t x);

/**
 * Panics inside `extern "C-unwind"`: the panic is allowed to propagate into C++.
 */
int32_t lc_panic_c_unwind(int32_t x);

/**
 * C++ callback invoked through a Rust frame declared C-unwind: a C++ exception may pass through.
 */
int32_t lc_call_cb_unwind(LcCallback cb, int32_t x);

/**
 * Same, but the Rust frame is `extern "C"` (nounwind): a foreign exception must not cross it.
 */
int32_t lc_call_cb_nounwind(LcCallback cb, int32_t x);

/**
 * catch_unwind around a call that raises a *foreign* (C++) exception.
 */
int32_t lc_call_cb_catch_unwind(LcCallback cb, int32_t x);

/**
 * Nested call for the debugger experiment: C++ main -> Rust -> C++ callback -> Rust leaf.
 */
int32_t lc_debug_outer(LcCallback cb, int32_t x);

int32_t lc_debug_leaf(int32_t x);

#ifdef __cplusplus
}  // extern "C"
#endif  // __cplusplus

#endif  /* LC_FFI_GENERATED_H */
