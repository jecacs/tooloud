// C++ host for the FFI boundary probe. One case per process: ./ffi_host <case>
#include "lc_ffi.h"
#include <cstddef>
#include <cstdio>
#include <cstring>
#include <stdexcept>

// C++-side compile-time layout assertions (mirror of the Rust const block).
static_assert(sizeof(LcEvent) == 16);
static_assert(alignof(LcEvent) == 8);
static_assert(offsetof(LcEvent, frame) == 0);
static_assert(offsetof(LcEvent, kind) == 8);
static_assert(offsetof(LcEvent, channel) == 12);
static_assert(offsetof(LcEvent, note) == 13);
static_assert(offsetof(LcEvent, velocity) == 14);
static_assert(sizeof(LcEventSpan) == 2 * sizeof(size_t));

static int32_t throwing_cb(int32_t x) {
    if (x > 0) throw std::runtime_error("thrown from C++ callback");
    return x;
}
static int32_t debug_cb(int32_t y) { return lc_debug_leaf(y) + 1; }

static int check_layout() {
    LcLayout l{};
    if (lc_layout(&l) != LC_OK) return 2;
    bool ok = l.abi_version == LC_ABI_VERSION && l.event_size == sizeof(LcEvent) &&
              l.event_align == alignof(LcEvent) && l.off_frame == offsetof(LcEvent, frame) &&
              l.off_kind == offsetof(LcEvent, kind) && l.off_channel == offsetof(LcEvent, channel) &&
              l.off_note == offsetof(LcEvent, note) && l.off_velocity == offsetof(LcEvent, velocity) &&
              l.span_size == sizeof(LcEventSpan);
    std::printf("layout handshake: %s (abi %u, event %u/%u)\n", ok ? "MATCH" : "MISMATCH", l.abi_version,
                l.event_size, l.event_align);
    return ok ? 0 : 1;
}

int main(int argc, char **argv) {
    const char *c = argc > 1 ? argv[1] : "layout";
    std::setvbuf(stdout, nullptr, _IONBF, 0);
    if (!std::strcmp(c, "layout")) return check_layout();
    if (!std::strcmp(c, "sum")) {
        LcEvent ev[3] = {{10, 1, 0, 60, 100}, {20, 1, 0, 62, 100}, {30, 2, 0, 60, 0}};
        uint64_t s = 0;
        int32_t r = lc_sum_frames({ev, 3}, &s);
        std::printf("sum status=%d sum=%llu\n", r, (unsigned long long)s);
        LcEvent bad[1] = {{99, 0xDEAD, 0, 0, 0}};
        r = lc_sum_frames({bad, 1}, &s);
        std::printf("poisoned status=%d (expect -1), process continues\n", r);
        r = lc_sum_frames({nullptr, 5}, &s);
        std::printf("null span status=%d (expect -2)\n", r);
        return 0;
    }
    if (!std::strcmp(c, "panic_guarded")) {
        int32_t r = lc_panic_guarded(1);
        std::printf("guarded returned %d; process alive\n", r);
        return r == LC_PANICKED ? 0 : 1;
    }
    if (!std::strcmp(c, "panic_unguarded")) {
        try {
            int32_t r = lc_panic_unguarded(1);
            std::printf("unexpected return %d\n", r);
        } catch (...) {
            std::printf("C++ caught something from extern \"C\" panic\n");
        }
        return 0;
    }
    if (!std::strcmp(c, "panic_c_unwind_catch_rethrow")) {
        try {
            try {
                lc_panic_c_unwind(1);
            } catch (...) {
                std::printf("C++ catch(...) intercepted Rust panic (foreign exception); rethrowing\n");
                throw;
            }
        } catch (...) {
            std::printf("outer catch(...) got it again; exiting 0\n");
        }
        return 0;
    }
    if (!std::strcmp(c, "panic_c_unwind_catch_swallow")) {
        try {
            lc_panic_c_unwind(1);
        } catch (...) {
            std::printf("C++ catch(...) swallowed Rust panic; continuing\n");
        }
        std::printf("after swallow: calling Rust again -> %d\n", lc_panic_guarded(0));
        return 0;
    }
    if (!std::strcmp(c, "panic_c_unwind_uncaught")) {
        lc_panic_c_unwind(1);
        return 0;
    }
    if (!std::strcmp(c, "cpp_throw_through_unwind")) {
        try {
            lc_call_cb_unwind(throwing_cb, 1);
            std::printf("no exception?\n");
        } catch (const std::runtime_error &e) {
            std::printf("C++ caught after passing Rust C-unwind frame: %s\n", e.what());
        }
        return 0;
    }
    if (!std::strcmp(c, "cpp_throw_through_extern_c")) {
        try {
            lc_call_cb_nounwind(throwing_cb, 1);
            std::printf("no exception?\n");
        } catch (const std::exception &e) {
            std::printf("C++ caught: %s\n", e.what());
        }
        return 0;
    }
    if (!std::strcmp(c, "cpp_throw_into_catch_unwind")) {
        try {
            int32_t r = lc_call_cb_catch_unwind(throwing_cb, 1);
            std::printf("returned %d\n", r);
        } catch (const std::exception &e) {
            std::printf("C++ caught: %s\n", e.what());
        }
        return 0;
    }
    if (!std::strcmp(c, "debug")) {
        int32_t r = lc_debug_outer(debug_cb, 1);
        std::printf("debug chain result %d\n", r);
        return 0;
    }
    std::fprintf(stderr, "unknown case %s\n", c);
    return 64;
}
