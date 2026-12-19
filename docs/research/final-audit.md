# Too Loud · Final pre-development architecture audit

19 December 2026 · [Working decisions](../adr/0003-foundations.md) · [Plan and dependencies](../development.md) · [Reproduction notes](probes/final-checks.md)

**GO for the revised, in-memory M0.1. CONDITIONAL GO for the workstation. NO-GO for promising uninterrupted recording, faithful import across whole formats, or model listening on an untested client.** This closes the general design review. The next work is a small working score with tests. Each later uncertainty has a specific experiment at the point where it matters.

This is my adjudication of the [initial architecture](architecture-review.md), [studio](studio-architecture.md) and [MCP](ai-first-mcp.md) studies, [ADR 0002](../adr/0002-architecture-check.md), the [18 December audit](audit-index.md#first-review), its [internal challenges](audit-index.md#first-review) and the [19 December re-audit](audit-index.md#re-audit). I checked the current workspace, primary source paths, individual experiment outputs and the disputed conclusions below. I rated each claim on its own evidence. The two outside assessments reuse fixtures, upstream snapshots and one machine. Agreement between them does not amount to cross-platform replication.

## Decision in brief

The durable value is **one editable piece of music**. A musician changes a fret, sees the same note in standard notation, hears the right repeat occurrence with a recorded performance, compares alternatives and can undo the result. Test that loop before expanding studio breadth. Preserve local editing, recording and recovery with the assistant disconnected.

| Question | Decision | What would change it |
|---|---|---|
| Who owns a project? | Rust owns one command queue, snapshots, intent, musical time and history. The native host executes a derived plan. Plugin internal state has its own freshness. | An engine that requires its own editable history fails this architecture. |
| Must twelve decisions precede one note? | No. [ADR 0003](../adr/0003-foundations.md) fixes the choices that shape the first types. Decide durability and approval before commands ship, device behavior before live capture. | Reopen a foundation choice on a failing musical fixture or a measured scaling problem. |
| What is the first engine? | Keep JUCE for devices and VST3. Prototype a small prepared, linear executor with direct per-instrument events. Keep stock graph traces for comparison. Exclude a derived Tracktion Edit. | Change executor behind the plan boundary if it fails timing, state, allocation or capacity checks. Evaluate low-level graph libraries separately before complex routing. |
| Must there be two native processes on day one? | Protect dry input first. Build the first transport with a disposable DSP endpoint and an exchange that can cross processes. Compare a thread with a process under the same load. | A shared address space fails the crash-continuity requirement by construction. A split that misses deadlines needs more buffering, a smaller supported load or another design. |
| What may an agent do? | Read and propose within grants. Desktop approval applies once. First external analysis covers explicitly selected dry sources. Full-mix audition stays local. | Expand only after source-dependency and actual host/model tests. A user must explicitly delegate unattended writes. |

## Ownership at a glance

The arrows show data flow. Only the device side supplies the physical clock. The DSP box represents a testable boundary, initially a thread for timing experiments and a separate process for crash-continuity trials. Scanner and importer instances are transient. Nothing here requires a resident background service.

```text
Musician ── desktop approval ─────┐
Agent ── scoped stdio bridge ────┼── Rust project service ── change + receipt
Import worker ── candidate ──────┘      │             │
                                       │             └── notation projections
                                       └── compiler ── prepared plan ───┐
                                                                       ▼
Device input ── numbered dry copy ── bounded exchange ─────────────── DSP / VST3
                     │                       ▲                           │
                     │                       └── output or fallback ─────┘
                     ▼
               checked writer ── immutable media + capture journal
                                          │
                              reconcile by take ID with Rust
```

The desktop owns grants and the writable project. The recorder owns active capture files. The plugin host gets bounded work and its own lifecycle, without authority to approve edits. Process isolation limits faults. An installed native plugin running with the same user's permissions still needs an explicit trust decision. Assume it can access user resources unless separately sandboxed.

## End-to-end acceptance trace

Use this sequence to check the seams between components. It is an executable specification for future integration tests, not a reported run.

1. Insert `g1` at local zero of written bar 2 in a four-bar section played twice. One note maps to both display views and two performance attacks, at frames 96,000 and 480,000 at 120 QPM / 48 kHz. Resizing changes geometry only.
2. Start a continuous take before the first attack. Keep the two source channels and their device epoch even if the DSP worker misses a deadline. Place one clip at the second occurrence. A loop restart creates a new pass marker, never a new copy of the source.
3. Propose a fret change from pass two. The selection identifies what was heard. A score edit would change **both** occurrences. Show both in the diff and require review of that scope. Reject a pass-two-only request until there is an explicit arrangement override or an accepted unfold operation. Never widen a one-pass grant.
4. Audition locally, approve once, lose the reply, reconnect and check the receipt. Undo restores one source note, both views and both scheduled occurrences. Changing the repeat before approval must invalidate the old occurrence evidence.
5. Interrupt between take closure and project commit. Reopen, reconcile the source once and verify the digest. Reopen with the instrument missing. Preserve its opaque state and report that the sound cannot be reproduced. Never send a cached wet audition to the agent.

## Three issues the handoff must resolve

### Take closure and project attachment

**High · P1 and A5.** The [proposed recovery diagram](audit-index.md#first-review) writes `TAKE_CLOSED`, then attaches the take using a separate project transaction. Its startup scan selects unfinished journals. A failure between those two commits leaves valid audio outside both the open-take list and the arrangement. The bytes may survive while the musician sees no take.

I combined the [existing capture prototype](independent-audit/probes/recording/journal_probe.c) with a deliberately small, separate SQLite receipt table. A synthetic six-channel take closed with 6,144 verified PCM24 frames. A child exited without cleanup at each boundary. Two subsequent scans modelled recovery with user acceptance of any offer.

| Exit point | Found by scanning unfinished takes only | Offers when reconciling all registrations | Final receipts |
|---|---:|---:|---:|
| After close, before linking | 0 | 1 | 1 |
| After insert, before commit | 0 | 1 | 1 |
| After commit, before reply | 0 | 0 | 1 |

**Rule.** Enumerate all durable registrations in the recovery area, even for an unsaved project. Reconcile by project lineage, take ID and source identity against durable dispositions. If still owned by an active writer, do not repair. Validate finished media as well as open journals. Recover a verified prefix into a separate file where needed. Offer a closed but unattached take once per unresolved decision. Record attachment and its receipt atomically. Preserve a decision to leave it unplaced, including after undo. Quarantine identity mismatches. Reopening must neither reinsert removed clips nor silently lose the source.

The [fixture](probes/final_checks.py) tests the missing-link logic with a real closed synthetic file and abrupt database client exits. It does not implement a project store, test power loss, or exercise the active-writer and undo cases. The latter remain mandatory product tests. The external writer used 64-byte records and a cumulative CRC. Its [proposed 128-byte extension](audit-index.md#first-review) and interval checksums need their own fault trials.

### Time

**High before freezing M0.5.** Three distinct questions got conflated.

1. The existing unsigned [Rust helper](../../crates/project-core/src/lib.rs) works in its stated constant-tempo domain. It lacks signed pre-roll and separate coordinate types. A reduced exact sum of 61 one-quarter steps from 120 to 60 QPM [needs 169 numerator bits](audit-summary-review/probes/own_timing_check.out.txt). Simply widening one fraction to `i128` fails.
2. I reject the [N-27](audit-index.md#re-audit) claim that [experiment 15](independent-audit/probes/timing/exp15_fine_unit_i128.py) actually used 131 bits for `2*num+den`. My instrumented rerun at the finest scale observed **98 bits** and zero overflows over 1,786,195 comparisons. The loose assertion is an upper bound. Wider inputs remain dangerous. A separate 48-hour vector at 192 kHz and offset denominator 2³¹ requires 128 positive bits, exceeding signed i128. Check products or decompose before multiplying.
3. Width and accuracy are different. At 176 QPM, 44.1 kHz and 11/2 quarters, exact time lands at 82,687.5 frames. Half-up gives **82,688**. The rounded fine period yields **82,687** even with the whole-seconds/remainder conversion. This fits the [timing specialist's proposed tolerance](audit-index.md#first-review) around ties, and contradicts unconditional exactness. A one-frame discrepancy can change which block owns an event.

Keep rational document values and one reference rule. Before choosing a cache, compare the plateaus, ties, negative offsets and tempo boundaries against an exact oracle, including the wider case. If the bounded fast path cannot determine which side of a half frame applies, resolve it off-thread within an explicit work limit. A budget failure must be visible. Never serialize a rounded cache as musical truth.

### Approval and publication

**High · M0.3–M0.4, P1 and B1.** A proposal can remain musically valid while its audition becomes stale. A drum fader move changes what the musician heard even if the guitar notes were untouched. Conversely, an unrelated piano annotation should not invalidate every guitar edit. Maintain separate musical dependencies and audition dependencies. Bind approval to the reviewed candidate and relevant evidence. Use the same serialized operation to revalidate and publish. Never infer approval from a model-supplied ID.

I repeated the [rmcp scenarios](independent-audit/probes/mcp/README.md). With an unrelated manual edit on every attempt, global revisions accepted 0/20 and regional checks accepted 20/20. The [mock](independent-audit/probes/mcp/rmcp-probe/src/bin/lc_server.rs) receives the read list from its caller. The result measures progress under unrelated edits. It cannot certify conflict safety. The desktop must record dependencies itself, including empty ranges, structure, tuning, tie targets and any route used in an audition. Test a newly inserted event in a previously empty range and an undo that restores identical content under a newer version.

## Evidence that changes the design

| Area | Finding and evidence | Disposition |
|---|---|---|
| Domain and snapshots | Repeated [two voices, harmonics and spelling examples](independent-audit/probes/domain/alphatab-model-probe.log). An artificial harmonic produced MIDI 69 over a stop at 57. The [scaling log](probes/snapshot-comparison.txt) shows about 113 MiB per full copy at 1.28 million synthetic notes. | Separate physical, sounding and written data. Treat playability conflicts as diagnostics. Share unchanged branches. Defer index and memory budgets to real project measurements. |
| Import and layout | Repeated the six initial smoke checks and [49 MusicXML expectations](independent-audit/probes/import/musicxml_semantics.out.jsonl). 21 differed, including ambiguous assertions. The tempo fixture produced 120 instead of 90, and the navigation fixture replayed bar 4 before the coda. | Keep alphaTab 1.9.0 as a GP and rendering candidate. Use a separate MusicXML adapter. Run bounded import out of process. Compare keyboard entry, linked TAB, printing and attribution early with another renderer. |
| Native processing | Repeated [JUCE PDC and playhead checks](probes/README.md#juce-graph). Twenty exact sums coexist with stale time after automatic subdivision. A targeted [MIDI fan-out trace](independent-audit/probes/realtime-juce/rt_alloc_probe.cpp) showed 50 reallocations and 50 frees over 50 fixed 256-frame blocks after warmup. | Supply playhead context per bounded subblock. Budget MIDI bytes and counts. Require allocation and contention checks around the actual route. Fixed length alone is insufficient. |
| VST3 lifecycle | The [synthetic plugin log](independent-audit/probes/vst3/host_harness.log) shows an omitted note-off, stale graph delay after restart and reported gain 0.3 with actual gain 1.0 after a rejected restore. | Test failures with a controlled processor before live plugins. Keep last good blobs, validate observed state and output, invalidate prior graph and previews on reconfiguration. A completed call proves no sound equivalence. |
| Process split | [Re-audit log](probes/isolation.txt) shows 2,176 missing frames for one modelled stall. The split run retained 528,000 frames with six DSP deadline misses and a maximum 2,133.2 µs exchange. Timer and empty DSP only. | Measure capture continuity and monitoring separately. A surviving take is compatible with audible silence. The [first design](audit-index.md#first-review) already has an exit timeout. Define custody and bounded shutdown before live input. |
| Writer and storage | [Short-write tests](probes/capture-faults.txt) show 55,549 whole frames for 100,000 accepted by a threaded writer and a two-byte partial PCM24 tail after a different failure. [Storage tests](audit-index.md#first-review) measure process death and small writes. | Check actual writes, sync, directory entries, close and complete frames. Compare local SQLite WAL/FULL with compact change records using identical workloads. A tiny command benchmark does not price large edits or prove power-loss safety. |
| AI and audio | Mock SDKs exchanged a synthetic WAV. No claim follows about which model heard it. Plugin state, tails, sidechains and even resampling filters can bring outside samples into an excerpt. | Limit remote analysis and bytes to explicitly granted dry regions. Crop **before** filtering, normalizing, peak aggregation or image generation. Pad outside the grant locally or refuse. Test sentinels immediately outside each edge and after cache reuse. |
| FFI and delivery | A local [boundary harness](independent-audit/probes/ffi/exp1-boundary) matched the layout, returned 60 for the sum, rejected a null span and survived a guarded Rust panic. The panic hook still printed. | Keep callbacks panic-free. Contain failures at the ABI, discard poisoned state, hide internal symbols and check layouts on both targets. No general promise of recovery from arbitrary native faults. |

## Qualification

Use the [39-risk register](audit-index.md#registers) as a list of obligations. This table assigns every ID to a decision or a test. It does not promote evidence labels or mark proposed controls complete. The [external validation plan](audit-index.md#registers) supplies deeper fixtures.

| Risk IDs | First accountable work | Evidence or stop condition |
|---|---|---|
| R-02–06, R-10, R-32 | M0.1, M0.5a/b, S1 | [Foundation tests](../adr/0003-foundations.md), negative pre-roll, duration bounds, repeats and split-source continuity. Preserve unsupported ramps explicitly. |
| R-07–09, R-11–12 | M0.3, M0.4, P1 · V-11 | Stable writer lock, dependency conflict corpus, change plus receipt under interruption, recovery after an upgrade and failed sync. Stop durable replies on failure. |
| R-01, R-16, R-21, R-39 | A2a, A5a, A4 · V-02, V-05 | G1 measures actual loopback and plugin load, deadline misses, crash, hang, fallback monitoring, clock changes and dropped frames. No live continuity promise without the split passing. |
| R-13–15, R-17–20, R-36 | A3, A1, A2b, A4 · V-01, V-09, V-12 | One schedule and compensation map, ABI checks, note-off delivery, state failures, stream continuity, graph replacement and bounded callbacks. Stop graph expansion on unexplained loss. |
| R-22–24 | S2a, S3 · V-03, V-04, V-10 | Real WebView input/paint and native-window focus. Run licensed GP and XML fixtures with exact expectations, visible losses, cancellation and memory bounds. |
| R-25–27, R-34 | B1, B2 · V-07 | Test grant narrowing, revocation, retries, dry-only output, private markers and hostile metadata. Require hidden-signal evidence for each claimed host/model. Keep crash dumps, paths and logs private. |
| R-28, R-33, R-35 | First native build, M4 · V-08 | G2 signed helper on real Apple Silicon, permissions and plugin UI. Reproduce Linux builds without CLion. Inventory sources, fonts, assets and distribution terms before shipping. |
| R-29–30 | A4, A6, M2, M3 | Calibrated alignment, generated impulses, phase-continuous cuts, independent master measurements, tail limits and cancellation. |
| R-31, R-37–38 | Product owner and delivery lead | Bound the first release, assign missing features, measure the first increments before dates. Include installation and upgrade for every shipped platform. |

**G3 (V-06)** applies across P1 and A5. Exercise a controlled loss of pending storage writes in a disposable environment before claiming power-loss durability. Process exit, disk-full injection and a clean reboot cover other failure modes. G1–G3 and real client audio forwarding remain open. No user device, real commercial plugin, real WebView, external model, power-cut trial or macOS target was used in this audit.

## Tradeoffs and owner decisions

The [earlier decision register](audit-index.md#registers) records options. These are engineering defaults for experiments and recommendations for product decisions. Nothing here authorizes contacting maintainers, installing software, recording, changing the repository name or distributing a build.

| Decision IDs | Recommended working rule | Last responsible point |
|---|---|---|
| D-14, D-10 | Size an M1 workflow with the M4 installation and upgrade path. Keep stereo first. Confirm which of MIDI import, interchange export, polymetre, printing, built-in sound, accessibility scope, localization and wider buses are launch requirements. Test keyboard and screen-reader access early regardless. | Before publishing a feature list or choosing a renderer on incomplete criteria |
| D-01, D-15, D-12 | Target uninterrupted dry capture through a plugin fault. Test a split with an explicit emergency monitor policy, including silence when an automatic switch to dry could surprise the performer. Warn on unsupported scheduling and refuse configurations below an agreed tested floor. | Before G1, agree loopback access, routes, minimum load and what monitoring interruption is acceptable |
| D-02, D-13 | Keep Rust as authority. A [Tracktion Edit](audit-index.md#first-review) owns mutable tempo, recording and undo behavior already. Its low-level graph is a different decision. Initially reject incompatible edits while rolling. Plan range replacement for loop editing. | A3 for dispatch and A4 for live swaps |
| D-03, D-04, D-11 | Early alphaTab window and Verovio comparison with a real WebView, accessibility, TAB and print. The [1.9.0 attribution rules](https://github.com/CoderLine/alphaTab/blob/v1.9.0/website/docs/attribution.mdx) describe a possible future licence. Treat an upgrade as a fresh review. | Before S2 integration, confirm credit policy, machine access and fallback. Keep the default credit in the meantime. |
| D-07 | Start with explicit Save and a distinct recoverable working history. Discard must be an explicit, recorded disposition. Never discard dry media implicitly. A receipt records what happened, even if subsequently undone. | Before finalizing M0.3 semantics, compare [WAL](https://www.sqlite.org/wal.html) on local storage and a compact journal at P1 |
| D-05, D-06, D-08 | Default to reviewed proposals, selected score and dry-only evidence. Keep lyrics and free text separately opt-in. The [protocol's audio block](https://modelcontextprotocol.io/specification/2025-11-25/server/tools#audio-content) is a transport capability. Recheck at retrieval. | M0.4 authorization, B1 pairing and B2 host-specific delivery |
| D-09 | Keep current AGPL-3.0-only metadata. Review contribution and any future relicensing goals before external contributions. Track the [JUCE inventory](https://github.com/juce-framework/JUCE/blob/9.0.7/LICENSE.md), font and soundfont provenance, plugin notices and source availability. | Before outside contributions and release. No legal clearance inferred. |

For G1, compare identical numbered input and DSP workloads at 48 kHz / 256, then 128 and 64 frames where supported. Sweep deadlines at 50/70/85 percent of the period. Compare same-period exchange with a one-period pipeline and report extra monitoring delay. Capture overrun counts, measured placement error, deadline misses, recovery time and maximum sustainable load. A timed-out worker must never overwrite a later generation. An I/O process losing its supervisor must retain exclusive ownership of open media until it finalizes or is confirmed gone. A restarted desktop cannot recover or reopen the device concurrently with it.

## Release recommendation

First demonstrate one note through both views, a local change, a reviewed proposal and undo. Then prove a two-part passage, real VST3 playback, a dry take, save/reopen, recovery and local audition. Include a linear mixer and aligned exports. Prioritize a reliable packaged version of that workflow. Preserve deeper editing, scalable routing, automation, mastering and broader interchange on the [production roadmap](../plan/production.md). Release scope and dates remain owner decisions.

Do not count agents as independent staffed teams. Use observed effort for the first score, hardware and renderer checks to estimate engineering, integration, review and platform access separately. If the product requires crash-continuous capture, a same-process demo does not qualify for release irrespective of its benchmark speed. The next unresolved product question with a direct engineering consequence is that guarantee, before A2 is promoted beyond an experiment.
