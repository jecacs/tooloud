/* Hand-written contract header for the probe. tests compare it against cbindgen output. */
#pragma once
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define LC_ABI_VERSION 1u

typedef struct LcEvent {
    uint64_t frame;
    uint32_t kind;
    uint8_t channel;
    uint8_t note;
    uint16_t velocity;
} LcEvent;

typedef struct LcEventSpan {
    const LcEvent *ptr;
    size_t len;
} LcEventSpan;

typedef struct LcLayout {
    uint32_t abi_version, event_size, event_align, off_frame, off_kind, off_channel, off_note,
        off_velocity, span_size;
} LcLayout;

enum { LC_OK = 0, LC_PANICKED = -1, LC_INVALID_ARGUMENT = -2 };

typedef int32_t (*LcCallback)(int32_t); /* Rust side: extern "C-unwind" */

uint32_t lc_abi_version(void);
int32_t lc_layout(LcLayout *out);
int32_t lc_sum_frames(LcEventSpan span, uint64_t *out);
int32_t lc_panic_unguarded(int32_t x);
int32_t lc_panic_guarded(int32_t x);
int32_t lc_panic_c_unwind(int32_t x);
int32_t lc_call_cb_unwind(LcCallback cb, int32_t x);
int32_t lc_call_cb_nounwind(LcCallback cb, int32_t x);
int32_t lc_call_cb_catch_unwind(LcCallback cb, int32_t x);
int32_t lc_debug_outer(LcCallback cb, int32_t x);
int32_t lc_debug_leaf(int32_t x);

#ifdef __cplusplus
}
#endif
