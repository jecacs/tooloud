# 0007 — One handoff for every device period

23 December 2026 · Engineering baseline for A2, A3 and A5, reviewed locally, pending the owner's decision · [Evidence](../compatibility/a2a-dry-first-handoff.md) · [Audio plan](../plan/audio.md#a2) · [Native boundary](0003-foundations.md#native-boundary) · [Device periods](../architecture/09-audio-engine.md#execute-one-device-period)

An audio device calls back for every period, a few milliseconds of sound. In that call the dry input has to reach the recorder whatever an effect does, and the musician wants to hear the processed sound. This record says how the two meet. [A2a](../compatibility/a2a-dry-first-handoff.md) is the experiment behind it, on Linux with a synthetic device and a synthetic effect. [D-01](../development.md#decisions-and-failure-responses) stays open: this record prepares it and does not take it.

## Decisions

1. **One contract in Rust for both placements.** The callback, the capture queue, the exchange, the lease and the hang rule are the same code whether the effect runs on a thread or in another process. A native device layer enters the callback, and a native effect chain stands where the worker stands. Both do so through an adapter around this contract, in [A2b](../plan/audio.md#a2) and [A3](../plan/audio.md#a3). Two implementations of these rules could not be kept equal.
2. **The contract is safe Rust.** [`librecompose-audio-handoff`](../../crates/audio-handoff/src/lib.rs) keeps the workspace lints, has no dependency and does not know the project core. The callback and a worker share one flat region of atomic words in a fixed layout with a version. One word holds the whole ownership of a slot. Samples are bit patterns. Everything else is private to its side, so through the region a worker can garble the sound that plays and nothing else. The dry signal and the take are out of its reach. A faster form may replace this one only on a measurement.
3. **All `unsafe` code is in a second small crate.** [`librecompose-audio-handoff-process`](../../crates/audio-handoff-process/src/lib.rs) maps the region into two processes, starts and reaps a worker and holds the allocator that counts for the tests. It has a lint table of its own, because a member cannot relax what the workspace forbids. It is the reviewed adapter that the [quality guide](../code-quality.md#rust-and-system-boundaries) asks for. The adapter uses `mmap` and `munmap` for the region and `dup2` to replace the standard descriptors during worker bootstrap. What is variadic in C stays with the standard library, since Apple Silicon passes such arguments differently.
4. **The device counter is the clock of the side that owns the device.** The lease of a take is counted in device frames. The hang limit of a worker is counted in the frames of the periods that the device presented. Only the deadline inside a period needs another clock, and that one is injected.
5. **A generation is the fence of the control side.** Every worker that attaches has a generation of its own within one preparation. The control side keeps its registration bound to that preparation even after device restart. Child processes and the callback use only the local generation number. The callback checks the observed generation after the copy in source order. The returned slot stays owned by the callback until reoffer, so the slot publication and ownership protect the samples. The generation load is an eligibility check and does not impose a two-way barrier on the relaxed sample accesses. A3 and A4 will also move it when a plan or a graph is replaced.
6. **There are two exchange modes, fixed at the preparation.** A result plays in the same period, or one period later. In the same period the deadline is the start of the callback plus a prepared part of the period. For one period of delay the first observation in the next callback is one atomic read of the previous offer's ownership word. This fixes the playback deadline. It does not consume a slot or read audio. After capturing this period's dry input, the callback can play only a result that was ready at entry, belongs to the current generation and fits the period length. This mode never waits. A device that keeps changing the length of its periods needs more than that, and A4 and G1 will say what. [G1](../development.md#qualification-gates) chooses between the modes on real hardware.
7. **The fallback is silence.** When no acceptable block is there, every output sample is +0.0. One function in the code decides that. Whether a dry monitor joins it is D-01.
8. **An offer carries audio and the device position, nothing musical.** Events and the playhead reach the worker in A3 and A4, with the plan or as an extension of the offer under a new version of the layout.

## What holds them

| Decision | Tests |
|---|---|
| 1 | The [walkthrough](../../crates/audio-handoff/tests/scripted/walkthrough.rs) has one table for each mode and runs in scripted time and on threads. The same [books](../../crates/audio-handoff-process/tests/rig/check.rs) are compared for [threads](../../crates/audio-handoff-process/tests/threads.rs) and for [processes](../../crates/audio-handoff-process/tests/processes.rs). |
| 2 | [`hostile.rs`](../../crates/audio-handoff/tests/scripted/hostile.rs) and `a_hostile_worker_garbles_only_the_output` in both modes. The workspace forbids `unsafe` in this crate and in its tests. |
| 3 | [`mapping.rs`](../../crates/audio-handoff-process/tests/mapping.rs), [`worker_ends.rs`](../../crates/audio-handoff-process/tests/worker_ends.rs), [`starts.rs`](../../crates/audio-handoff-process/tests/starts.rs) and [`allocations.rs`](../../crates/audio-handoff-process/tests/allocations.rs) |
| 4 | The [walk through every order of steps of the dry path](../../crates/audio-handoff/src/capture/walk.rs), `a_take_ends_when_control_is_lost`, `a_period_may_end_at_the_bound_and_no_frame_later` and [`hang.rs`](../../crates/audio-handoff/tests/scripted/hang.rs) |
| 5 | The [walk through every order of steps of the wet path](../../crates/audio-handoff/src/exchange/walk.rs), `a_block_does_not_play_once_its_worker_is_detached` and `a_new_worker_never_answers_the_offer_of_its_predecessor` in both modes |
| 6 | `a_result_plays_up_to_one_reading_before_its_deadline`, `one_period_later_the_callback_never_waits` and `one_period_later_a_block_plays_only_into_a_period_of_its_length` and [completion during capture](../../crates/audio-handoff/tests/pipelined_deadline.rs) |
| 7 | Every test of an outcome checks each sample of the output. The reasons are told apart in the [exchange tests](../../crates/audio-handoff/tests/scripted/exchange.rs). |
| 8 | `a_worker_finds_its_place_in_the_plan_by_the_frames_it_is_given` and `frames_that_the_device_lost_are_a_jump_for_the_worker` |

### Ordering at the boundary

The first draft sampled readiness after the dry copy. That gave a slower copy more time to accept a result. The revised rule separates a read-only observation at entry from processing the offer. An invalid or empty call ignores the observation. A refused nonempty call while a take rolls can interrupt it, and can serve an already claimed Stop. The callback never waits on the worker to capture a frame.

Playback eligibility and slot ownership are separate. At a miss the callback tries to withdraw the offer atomically. If the worker takes it before that operation wins, the worker keeps the slot and the result cannot play. This includes a pickup racing the deadline. The callback never assumes that observing the deadline gives it ownership.

### Capture and worker lifetime

The last frame before the lease bound belongs to the take. An exactly fitting period closes the take at that bound. The first period that would cross the bound is excluded in full. Stop, device closure and expiry claim the same atomic state used for renewal. The first successful claim decides the end reason. The callback never waits for a renewal. The [capture tests](../../crates/audio-handoff/tests/scripted/take.rs) and [forced schedules](../../crates/audio-handoff/src/capture/walk.rs) cover these cases.

A new preparation can issue generation 1 while a worker numbered 1 from an older preparation is still ending. The parent keeps an opaque registration for each worker. A [returned or joined worker](../../crates/audio-handoff/tests/enlistment.rs) and a [reaped process](../../crates/audio-handoff-process/tests/enlistment.rs) can only release their original registration. A single atomic start claim covers both placements. Failed retries cannot release a running worker. The adapter must pair the registration with its own region, command and thread handle. Only a trusted supervisor may vouch for a worker's end. The synthetic process bootstrap moves the status socket off standard output before work or children start. It uses the null device for standard input and output and preserves the caller's standard error. EOF is a socket observation. The owned child's wait status is the process-end proof.

## The stand-in

The region that two processes share in A2a is a **mapped temporary file**. The adapter uses the standard library and the two calls on both targets. Only Linux has runtime evidence. It is not part of the baseline. Whoever holds the file can shrink it, and the other side then dies at its next access. The worker lets go of the file once it has mapped it, but a hostile worker could keep it. The product needs a memory object that a worker cannot shrink. It is chosen for each platform at G1, together with the way in which one side wakes the other. In A2a both sides poll.

## What this replaces

[ADR 0003](0003-foundations.md#native-boundary) stays in force. This record fills in its native boundary. In the [audio plan](../plan/audio.md) it replaces two lines of proposed ownership:

- A2: “Proposed ownership covers `native/audio-host`, a Rust control harness and `crates/ipc-protocol` when needed.” The input handoff is no part of the native host any more.
- A5: “Own the bounded input handoff in `native/audio-host` and the checked media writer and journal in a Rust capture module.” Its first half is gone. The writer and the journal stay as they were.

The native host will own the device, plugin hosting and the effect chain, and it will call this contract.

## What stays open

- **D-01.** What continuity of the take and what monitoring the product promises, and with it the placement of the effect. The [evidence page](../compatibility/a2a-dry-first-handoff.md#choices-for-the-owner) lists what each placement keeps, loses and costs.
- **G1.** The exchange mode, the budget, the wake-up and the memory object, on real hardware with real plug-ins.
- **A2b.** What a supervisor does about a worker that is overloaded. The hang rule reports one that stopped answering. It does not act on one that always answers late.
- **macOS.** Nothing here has run on Apple Silicon. The ownership words use the strongest ordering for that reason.

## What would change it

A measurement at G1 that the exchange costs too much would allow a faster form of the region or a weaker ordering, each with an argument why a sample that one side reads was written completely. A device whose periods change all the time would need blocks that are cut and joined one period later. An answer to D-01 that promises a dry monitor changes the one function of decision 7 and the table of the walkthrough.
