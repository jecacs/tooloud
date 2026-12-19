// Experiment 3 (recording audit): capture journal prototype. RESEARCH CODE, NOT PRODUCT CODE.
//
// writer  <dir> <rate> <pcm24|f32> <ckpt_ms> <shm_file> <max_seconds> [latlog]
//   Registers a take durably (media header + journal REGISTER record + fsync of both + fsync of
//   the directory), then starts a simulated device thread (absolute-deadline pacing, 256-frame
//   blocks, synthetic six-channel signal with an absolute frame counter) that pushes into a
//   preallocated SPSC ring, and a writer thread that drains the ring with pwrite at frame-exact
//   offsets. Every ckpt_ms it calls fdatasync(media), appends a 64-byte CHECKPOINT record
//   (committed frames, running CRC-32 of the payload, record CRC) and calls fdatasync(journal).
//   The shared file <shm_file> exposes captured/committed counters so a parent that SIGKILLs the
//   writer knows how far the "device" got. With "latlog" it runs to max_seconds, closes cleanly and
//   prints fdatasync latency statistics.
// recover <dir> <out.wav> <rate> <pcm24|f32>
//   Reads the journal, takes the last record whose record-CRC is valid, verifies the payload CRC of
//   the committed prefix, and writes a NEW WAV (temp file, fsync, rename, fsync dir) containing
//   exactly the committed frames. Never opens the original files for writing. Also reports how many
//   whole frames exist physically beyond the committed prefix (the "unconfirmed tail").
// verify <wav> <rate> <pcm24|f32> <expected_frames>  -- compares every sample with the generator.
// tornjournal <dir> -- re-runs the journal parser on every truncation point of the journal copy in
//   memory and checks that the result is always the last complete valid record (never garbage).
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
#include <zlib.h>

enum { CH = 6, BLOCK = 256, REC = 64, HDR = 80 };
enum { T_REGISTER = 1, T_CHECKPOINT = 2, T_CLOSED = 4 };
static const uint32_t MAGIC = 0x314a434c; // "LCJ1"

typedef struct {
    uint32_t magic, type;
    uint64_t seq;
    uint64_t committed_frames;
    uint32_t payload_crc, rate;
    uint32_t channels, bytes_per_sample;
    uint32_t data_offset, is_float;
    uint64_t mono_ns;
    uint32_t reserved;
    uint32_t rec_crc;           // CRC-32 of the first 60 bytes
} Record;
_Static_assert(sizeof(Record) == REC, "record size");

typedef struct { _Atomic uint64_t captured, committed, armed, overflow; } Shared;

static int32_t value24(uint64_t n, int c) {
    uint64_t x = (n * CH + (uint64_t)c + 1) * 0x9E3779B97F4A7C15ull;
    x ^= x >> 29;
    int32_t v = (int32_t)(x & 0xFFFFFF);
    if (v & 0x800000) v -= 0x1000000;
    return v;
}
static void encode(uint8_t *dst, uint64_t n, int is_float) {
    for (int c = 0; c < CH; c++) {
        int32_t v = value24(n, c);
        if (is_float) { float f = (float)v / 8388608.0f; memcpy(dst + c * 4, &f, 4); }
        else { dst[c * 3] = (uint8_t)v; dst[c * 3 + 1] = (uint8_t)(v >> 8); dst[c * 3 + 2] = (uint8_t)(v >> 16); }
    }
}
static uint64_t now_ns(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return (uint64_t)t.tv_sec * 1000000000ull + (uint64_t)t.tv_nsec; }
static void die(const char *m) { fprintf(stderr, "FATAL %s: %s\n", m, strerror(errno)); _exit(3); }

static void put_u32(uint8_t *p, uint32_t v) { memcpy(p, &v, 4); }
static void put_u16(uint8_t *p, uint16_t v) { memcpy(p, &v, 2); }
static void wav_header(uint8_t *h, uint32_t rate, int is_float, uint64_t frames, int final) {
    // 80-byte header: RIFF, WAVE, JUNK(28, reserved for a ds64), fmt (16), data.
    int bps = is_float ? 4 : 3;
    uint64_t data = frames * CH * bps;
    memset(h, 0, HDR);
    memcpy(h, "RIFF", 4); put_u32(h + 4, final ? (uint32_t)(HDR - 8 + data) : 8); memcpy(h + 8, "WAVE", 4);
    memcpy(h + 12, "JUNK", 4); put_u32(h + 16, 28);
    memcpy(h + 48, "fmt ", 4); put_u32(h + 52, 16);
    put_u16(h + 56, is_float ? 3 : 1); put_u16(h + 58, CH); put_u32(h + 60, rate);
    put_u32(h + 64, rate * CH * bps); put_u16(h + 68, (uint16_t)(CH * bps)); put_u16(h + 70, (uint16_t)(bps * 8));
    memcpy(h + 72, "data", 4); put_u32(h + 76, final ? (uint32_t)data : 0);
}
static void write_all(int fd, const void *b, size_t n, off_t off) {
    const uint8_t *p = b;
    while (n) { ssize_t r = pwrite(fd, p, n, off); if (r < 0) { if (errno == EINTR) continue; die("pwrite"); } p += r; n -= (size_t)r; off += r; }
}
static void seal(Record *r) { r->magic = MAGIC; r->rec_crc = (uint32_t)crc32(0, (const Bytef *)r, 60); }
static int valid(const Record *r) { return r->magic == MAGIC && r->rec_crc == (uint32_t)crc32(0, (const Bytef *)r, 60); }

// ---------------------------------------------------------------- writer
static uint8_t *ring; static size_t ring_frames, FB; static _Atomic uint64_t ring_w, ring_r;
static Shared *sh; static int is_float_g; static uint32_t rate_g; static _Atomic int stop_g;
static double max_seconds_g;

static void *device_thread(void *arg) {
    (void)arg;
    uint64_t n = 0, start = now_ns();
    const uint64_t period = (uint64_t)BLOCK * 1000000000ull / rate_g;
    uint8_t frame[CH * 4];
    for (uint64_t k = 0; !atomic_load(&stop_g); k++) {
        uint64_t deadline = start + (k + 1) * period;
        struct timespec ts = { (time_t)(deadline / 1000000000ull), (long)(deadline % 1000000000ull) };
        clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &ts, NULL);
        uint64_t w = atomic_load_explicit(&ring_w, memory_order_relaxed), r = atomic_load_explicit(&ring_r, memory_order_acquire);
        if (w + BLOCK - r > ring_frames) { atomic_fetch_add(&sh->overflow, BLOCK); n += BLOCK; continue; } // never happens with a 4 s ring
        for (int i = 0; i < BLOCK; i++) { encode(frame, n + (uint64_t)i, is_float_g); memcpy(ring + ((w + (uint64_t)i) % ring_frames) * FB, frame, FB); }
        atomic_store_explicit(&ring_w, w + BLOCK, memory_order_release);
        n += BLOCK;
        atomic_store(&sh->captured, n);
        if (max_seconds_g > 0 && n >= (uint64_t)(max_seconds_g * rate_g)) break;
    }
    atomic_store(&stop_g, 1);
    return NULL;
}

static int cmp_u64(const void *a, const void *b) { uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b; return x < y ? -1 : x > y; }

static int writer(const char *dir, uint32_t rate, int is_float, double ckpt_ms, const char *shm, double max_s, int latlog) {
    rate_g = rate; is_float_g = is_float; max_seconds_g = max_s; FB = (size_t)CH * (is_float ? 4 : 3);
    int sfd = open(shm, O_RDWR | O_CREAT, 0600); if (sfd < 0) die("shm");
    if (ftruncate(sfd, sizeof(Shared))) die("ftruncate shm");
    sh = mmap(NULL, sizeof(Shared), PROT_READ | PROT_WRITE, MAP_SHARED, sfd, 0); if (sh == MAP_FAILED) die("mmap");
    memset((void *)sh, 0, sizeof(Shared));
    ring_frames = (size_t)rate * 4; ring = malloc(ring_frames * FB); if (!ring) die("malloc");
    memset(ring, 0, ring_frames * FB);   // touch every page before capture starts
    mkdir(dir, 0700);
    char mp[4096], jp[4096];
    snprintf(mp, sizeof mp, "%s/take.wav", dir); snprintf(jp, sizeof jp, "%s/take.journal", dir);
    int mfd = open(mp, O_WRONLY | O_CREAT | O_EXCL, 0600); if (mfd < 0) die("media open");
    int jfd = open(jp, O_WRONLY | O_CREAT | O_EXCL | O_APPEND, 0600); if (jfd < 0) die("journal open");
    int dfd = open(dir, O_RDONLY | O_DIRECTORY); if (dfd < 0) die("dir open");
    uint8_t h[HDR]; wav_header(h, rate, is_float, 0, 0); write_all(mfd, h, HDR, 0);
    if (fdatasync(mfd)) die("fdatasync media");
    Record r = { .type = T_REGISTER, .seq = 0, .rate = rate, .channels = CH, .bytes_per_sample = is_float ? 4 : 3, .data_offset = HDR, .is_float = (uint32_t)is_float, .mono_ns = now_ns() };
    seal(&r); if (write(jfd, &r, REC) != REC) die("journal write");
    if (fdatasync(jfd)) die("fdatasync journal");
    if (fsync(dfd)) die("fsync dir");
    atomic_store(&sh->armed, 1);

    pthread_t dev; pthread_create(&dev, NULL, device_thread, NULL);
    uint64_t written = 0, seq = 1; uLong crc = crc32(0, NULL, 0);
    const uint64_t ckpt_ns = (uint64_t)(ckpt_ms * 1e6);
    uint64_t next_ckpt = now_ns() + ckpt_ns;
    size_t lat_cap = 1 << 20, nlat = 0; uint64_t *lat_m = latlog ? malloc(lat_cap * 8) : NULL, *lat_j = latlog ? malloc(lat_cap * 8) : NULL;
    uint64_t max_backlog = 0;
    for (;;) {
        int stopping = atomic_load(&stop_g);
        uint64_t w = atomic_load_explicit(&ring_w, memory_order_acquire);
        uint64_t avail = w - written;
        if (avail > max_backlog) max_backlog = avail;
        while (avail) {   // drain in at most two contiguous pieces
            uint64_t idx = written % ring_frames, n = avail;
            if (idx + n > ring_frames) n = ring_frames - idx;
            const uint8_t *src = ring + idx * FB;
            write_all(mfd, src, n * FB, (off_t)(HDR + written * FB));
            crc = crc32(crc, src, (uInt)(n * FB));
            written += n; avail -= n;
            atomic_store_explicit(&ring_r, written, memory_order_release);
        }
        uint64_t t = now_ns();
        if (t >= next_ckpt || stopping) {
            uint64_t a = now_ns(); if (fdatasync(mfd)) die("fdatasync media"); uint64_t b = now_ns();
            Record c = { .type = stopping ? T_CLOSED : T_CHECKPOINT, .seq = seq++, .committed_frames = written, .payload_crc = (uint32_t)crc, .rate = rate, .channels = CH, .bytes_per_sample = is_float ? 4 : 3, .data_offset = HDR, .is_float = (uint32_t)is_float, .mono_ns = b };
            seal(&c); if (write(jfd, &c, REC) != REC) die("journal append");
            if (fdatasync(jfd)) die("fdatasync journal");
            uint64_t d = now_ns();
            atomic_store(&sh->committed, written);
            if (latlog && nlat < lat_cap) { lat_m[nlat] = b - a; lat_j[nlat] = d - b; nlat++; }
            next_ckpt += ckpt_ns; if (next_ckpt < t) next_ckpt = t + ckpt_ns;
            if (stopping) break;
        }
        struct timespec ts = { 0, 5 * 1000000 }; nanosleep(&ts, NULL);   // writer wakes every 5 ms
    }
    pthread_join(dev, NULL);
    if (latlog) {
        qsort(lat_m, nlat, 8, cmp_u64); qsort(lat_j, nlat, 8, cmp_u64);
#define P(a, q) ((double)(a)[(size_t)((nlat - 1) * (q))] / 1e6)
        printf("checkpoints=%zu ckpt_ms=%.0f rate=%u fmt=%s bytes_per_ckpt=%.0f\n", nlat, ckpt_ms, rate, is_float ? "f32" : "pcm24", ckpt_ms / 1000.0 * rate * FB);
        printf("fdatasync(media) ms: p50=%.3f p90=%.3f p99=%.3f max=%.3f\n", P(lat_m, .5), P(lat_m, .9), P(lat_m, .99), P(lat_m, 1));
        printf("fdatasync(journal) ms: p50=%.3f p90=%.3f p99=%.3f max=%.3f\n", P(lat_j, .5), P(lat_j, .9), P(lat_j, .99), P(lat_j, 1));
        printf("max_writer_backlog_frames=%llu (%.1f ms) overflow_frames=%llu frames=%llu\n", (unsigned long long)max_backlog, max_backlog * 1000.0 / rate, (unsigned long long)atomic_load(&sh->overflow), (unsigned long long)written);
    }
    if (close(mfd) || close(jfd)) die("close");
    return 0;
}

// ---------------------------------------------------------------- recovery
static int parse_journal(const uint8_t *buf, size_t len, Record *reg, Record *last, int *nvalid) {
    int have_reg = 0; *nvalid = 0;
    for (size_t off = 0; off + REC <= len; off += REC) {
        Record r; memcpy(&r, buf + off, REC);
        if (!valid(&r)) break;            // first invalid or torn record ends the journal
        if (r.type == T_REGISTER) { *reg = r; have_reg = 1; }
        else *last = r;
        (*nvalid)++;
    }
    return have_reg;
}
static uint8_t *slurp(const char *p, size_t *len) {
    int fd = open(p, O_RDONLY); if (fd < 0) return NULL;
    struct stat st; fstat(fd, &st); uint8_t *b = malloc((size_t)st.st_size + 1);
    size_t got = 0; while (got < (size_t)st.st_size) { ssize_t r = read(fd, b + got, (size_t)st.st_size - got); if (r <= 0) break; got += (size_t)r; }
    close(fd); *len = got; return b;
}

static int recover(const char *dir, const char *out) {
    char mp[4096], jp[4096];
    snprintf(mp, sizeof mp, "%s/take.wav", dir); snprintf(jp, sizeof jp, "%s/take.journal", dir);
    size_t jl; uint8_t *jb = slurp(jp, &jl);
    if (!jb) { printf("result=no_journal\n"); return 1; }
    Record reg = {0}, last = {0}; int nvalid;
    if (!parse_journal(jb, jl, &reg, &last, &nvalid)) { printf("result=not_registered journal_bytes=%zu\n", jl); return 1; }
    size_t fb = reg.channels * reg.bytes_per_sample;
    uint64_t committed = last.magic ? last.committed_frames : 0;
    int mfd = open(mp, O_RDONLY); if (mfd < 0) { printf("result=media_missing\n"); return 1; }
    struct stat st; fstat(mfd, &st);
    uint64_t physical = st.st_size > (off_t)reg.data_offset ? ((uint64_t)st.st_size - reg.data_offset) / fb : 0;
    if (physical < committed) { printf("result=media_shorter_than_journal committed=%llu physical=%llu\n", (unsigned long long)committed, (unsigned long long)physical); return 2; }
    // verify the committed prefix against the journal checksum, copying it into the new file
    char tmp[4200]; snprintf(tmp, sizeof tmp, "%s.tmp", out);
    int ofd = open(tmp, O_WRONLY | O_CREAT | O_TRUNC, 0600); if (ofd < 0) die("out open");
    uint8_t h[HDR]; wav_header(h, reg.rate, (int)reg.is_float, committed, 1); write_all(ofd, h, HDR, 0);
    uLong crc = crc32(0, NULL, 0); size_t chunk = fb * 65536; uint8_t *b = malloc(chunk);
    uint64_t done = 0;
    while (done < committed) {
        uint64_t n = committed - done; if (n > 65536) n = 65536;
        ssize_t r = pread(mfd, b, n * fb, (off_t)(reg.data_offset + done * fb));
        if (r != (ssize_t)(n * fb)) { printf("result=read_error\n"); return 2; }
        crc = crc32(crc, b, (uInt)(n * fb));
        write_all(ofd, b, n * fb, (off_t)(HDR + done * fb));
        done += n;
    }
    if ((uint32_t)crc != last.payload_crc && committed) { printf("result=checksum_mismatch committed=%llu\n", (unsigned long long)committed); unlink(tmp); return 2; }
    if (fsync(ofd) || close(ofd)) die("out fsync/close");
    if (rename(tmp, out)) die("rename");
    char od[4200]; snprintf(od, sizeof od, "%s", out); char *sl = strrchr(od, '/'); if (sl) *sl = 0; else strcpy(od, ".");
    int dfd = open(od, O_RDONLY | O_DIRECTORY); if (dfd >= 0) { fsync(dfd); close(dfd); }
    printf("result=ok records=%d committed=%llu physical=%llu unconfirmed_tail=%llu closed=%d\n", nvalid,
           (unsigned long long)committed, (unsigned long long)physical, (unsigned long long)(physical - committed), last.type == T_CLOSED);
    close(mfd); free(b); free(jb);
    return 0;
}

static int verify(const char *p, int is_float, uint64_t expect) {
    size_t len; uint8_t *b = slurp(p, &len); if (!b) { printf("verify=missing\n"); return 1; }
    size_t fb = (size_t)CH * (is_float ? 4 : 3); uint64_t frames = (len - HDR) / fb;
    uint8_t ref[CH * 4]; uint64_t bad = 0;
    for (uint64_t n = 0; n < frames; n++) { encode(ref, n, is_float); if (memcmp(ref, b + HDR + n * fb, fb)) bad++; }
    printf("verify frames=%llu expected=%llu mismatched_frames=%llu\n", (unsigned long long)frames, (unsigned long long)expect, (unsigned long long)bad);
    free(b);
    return !(frames == expect && bad == 0);
}

static int torn(const char *dir) {
    char jp[4096]; snprintf(jp, sizeof jp, "%s/take.journal", dir);
    size_t jl; uint8_t *jb = slurp(jp, &jl); if (!jb || jl < 3 * REC) { printf("torn=skip\n"); return 0; }
    // reference: committed value of the second-to-last record
    Record reg, last, prev; int nv;
    parse_journal(jb, jl - REC, &reg, &prev, &nv);
    parse_journal(jb, jl, &reg, &last, &nv);
    int ok = 0, bad = 0;
    // every truncation point inside the last record, and random byte corruption inside it
    for (size_t cut = jl - REC; cut < jl; cut++) {
        Record l2 = {0}; parse_journal(jb, cut, &reg, &l2, &nv);
        if (l2.committed_frames == prev.committed_frames) ok++; else bad++;
    }
    for (int bit = 0; bit < REC * 8; bit++) {
        uint8_t *c = malloc(jl); memcpy(c, jb, jl); c[jl - REC + bit / 8] ^= (uint8_t)(1u << (bit % 8));
        Record l2 = {0}; parse_journal(c, jl, &reg, &l2, &nv);
        if (l2.committed_frames == prev.committed_frames) ok++; else bad++;
        free(c);
    }
    printf("torn_record_cases ok=%d bad=%d\n", ok, bad);
    return bad != 0;
}

int main(int argc, char **argv) {
    if (argc >= 8 && !strcmp(argv[1], "writer"))
        return writer(argv[2], (uint32_t)atoi(argv[3]), !strcmp(argv[4], "f32"), atof(argv[5]), argv[6], atof(argv[7]), argc > 8);
    if (argc == 6 && !strcmp(argv[1], "recover")) return recover(argv[2], argv[3]);
    if (argc == 6 && !strcmp(argv[1], "verify")) return verify(argv[2], !strcmp(argv[4], "f32"), strtoull(argv[5], 0, 10));
    if (argc == 3 && !strcmp(argv[1], "tornjournal")) return torn(argv[2]);
    fprintf(stderr, "usage: see source\n");
    return 2;
}
