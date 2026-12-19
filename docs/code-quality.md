# Code quality for Too Loud

[Development plan](development.md) · [Foundation contract](adr/0003-foundations.md) · [Architecture](architecture/README.md)

A musician must be able to trust an edit, recover a take and hear the intended performance on time. Use those outcomes to judge abstractions. Apply the rules relevant to the change. The examples below describe the target design except where they link to existing Rust code.

## DDD — name the rule and its owner

Domain-driven design starts with the musician's language. Ask which action the user intended, what must stay true and who can reject the action. Boundaries can live in ordinary Rust modules within one crate.

| Concern | Owns | Example to prove |
|---|---|---|
| Score and instruments | Written and sounding pitch, chosen fingering, techniques | One source note appears in notation and TAB. An imported fingering conflict remains inspectable. |
| Timeline | Bar identities, local positions, occurrence mapping, tempo | Moving a bar keeps note identity. Two passes produce two attacks for the same written note. |
| Project service | Authorization, dependencies, atomic edits, history | Approving a batch creates one undo step. A failed second operation publishes nothing. |
| Recording and storage | Source frames, confirmed extents and durable dispositions | A take closed just before a crash is discoverable even if the project link never committed. |
| Playback | Prepared events, block offsets and signal processing | Changing callback size preserves absolute event frames. A missed DSP deadline cannot trigger an unbounded wait. |

A note is an **entity**. Its identity survives a pitch change. A duration is a **value object**. Equivalent fractions compare equal. An **aggregate boundary** says which changes must succeed or fail together. Changing a fret updates the musical target and fingering atomically. The project service validates affected relationships before publishing one immutable revision. The boundary does not require cloning the entire song or putting the device and disk in the edit transaction.

## KISS — build the smallest complete behavior

Start with concrete types and a direct call. Give one rule a clear home, keep fields private where construction enforces invariants, and expose the smallest useful API. Add a trait when a real boundary benefits from substitution or a second behavior exists. A validated constructor and a method often suffice.

For [M0.1](plan/core.md#m01-acceptance), a timeline, a score-optional project, one voice slot and an ordinary guitar note exercise the contract. Keep deterministic fixture IDs. A database repository, message bus, generic CRUD layer and plugin registry have no role in this change. Introduce a new crate only when a consumer needs an independently testable boundary.

Prefer the simpler implementation that passes the failure cases. Keep complexity that protects data or meets a measured deadline. Explain what fails if that complexity is removed.

## DRY — keep one definition of each rule

A change to musical policy should have one implementation to update. The UI, MCP bridge and built-in assistant submit the same intent to Rust. For every exposed operation, compare an equivalent manual edit and a delegated edit on identical inputs. Keep one implementation of the invariant and independent expected results. A denied operation must have no side effects. The importer translates source conventions. The renderer projects the accepted note. The playback compiler derives events. Keep DTOs, file records, editable values and realtime buffers separate when their units, lifetimes or compatibility rules differ.

**Worked example for M0.2–M0.4.** In the G-major fixture, change `g1` from the open first string to fret 2. One Rust operation derives sounding F♯4, written F♯5 and MIDI 66. Both views keep the same note ID. Test manual input and a desktop-approved proposal against the same expectation. In the repeated passage, verify both occurrences in the diff. A one-pass grant cannot authorize a change to both.

Keep test expectations independent. A test that calls the production pitch converter to compute its expected value can repeat the same mistake. Literal fixture results or a separate exact arithmetic oracle are useful even when they duplicate a small calculation.

## Read an existing Rust example

This is the public shape of the existing [block membership helper](../crates/project-core/src/lib.rs). A block starting at frame 23,808 and containing 256 frames owns frames 23,808 through 24,063.

```rust
use librecompose_project_core::block_offset;

assert_eq!(block_offset(24_000, 23_808, 256), Some(192));
assert_eq!(block_offset(24_064, 23_808, 256), None);
assert_eq!(block_offset(24_064, 24_064, 256), Some(0));
```

`Some(0)` means the first frame belongs to this block. `None` means the frame falls outside it. Using zero to signal absence would make these cases indistinguishable. The helper uses checked subtraction to avoid an overflowing end position. This is a useful small function. It needs no scheduler object.

At the domain boundary, [distinct Rust wrapper types](https://doc.rust-lang.org/book/ch20-03-advanced-types.html) can prevent mixing a measure offset with an elapsed position even when both share one checked fraction implementation. A zero offset is valid. An ordinary zero length is invalid. Share the arithmetic and keep the validity rules separate.

## Rust and system boundaries

- **Types and errors.** Distinguish units and identities in signatures. Use a typed `Result` for operations that can fail and a diagnostic for representable uncertainty. Use `Option` for legitimate absence. Preserve context such as measure ID and invalid offset. Do not panic on malformed input, cancellation, arithmetic overflow or device loss.
- **Ownership.** Borrow for a read, move for a transfer, share immutable snapshots when readers must outlive an edit. Explain the cost of a deep clone. Identify the thread that retires each plan, buffer and plugin. Dropping the [last strong `Arc`](https://doc.rust-lang.org/std/sync/struct.Arc.html) can run a destructor on the releasing thread. Retire those resources outside realtime processing.
- **Arithmetic.** Check ranges, signed limits, denominator zero and narrowing. The [existing helper](../crates/project-core/src/lib.rs) uses wide arithmetic for a constant tempo. Its absolute conversion is inappropriate for a measure-local offset. Keep exact musical values separate from floating-point signal samples.
- **Unsafe and native code.** Keep the core's [unsafe prohibition](../Cargo.toml). Isolate necessary FFI in a reviewed adapter. Document each unsafe operation's validity, ownership, alignment, lifetime and thread assumptions where it occurs. Test layouts on both targets and contain panics and exceptions before crossing the ABI.
- **Concurrency.** Identify producers, consumers, capacity, ordering, cancellation, overflow and shutdown for each queue. Dropping stale meters may be acceptable. Missing input frames must surface as a gap. A lost note-off needs explicit prevention or a safe stop. Avoid allocation, deallocation, blocking locks and I/O in the [device callback](https://portaudio.com/docs/v19-doxydocs/writing_a_callback.html). Use the [device-period design](architecture/09-audio-engine.md) for the actual handoff.
- **Public interfaces.** Document units, ranges, ownership, errors and surprising behavior. Explain why an invariant exists. Keep adapters free of independent editing rules. Record the maintenance, licensing and build cost of a dependency before adding it.

## What a reviewer should verify

At 48 kHz a 256-frame period lasts about 5.33 ms. For same-period monitoring, device work, handoff and DSP share that budget. A one-period pipeline shifts the deadline and adds monitoring latency. A good mean duration can coexist with audible dropouts. Measure the path that changed, including its worst observed cases.

| Change | Evidence to bring to review |
|---|---|
| Domain or time | A musical example, boundary and invalid cases, unchanged prior state on failure, and an independent expected value. Add generated cases for arithmetic where useful. |
| Commands, permissions or persistence | Conflicting edits, duplicate delivery, revocation, interruption at commit boundaries and recovery without double application. Distinguish live acceptance, durable commit and explicit Save. |
| Native or realtime | First and warmed blocks, varying lengths, full queues, late workers and shutdown. Trace allocations and locks separately from uninstrumented timing. Record rate, block size, workload, tail latency, maximum and misses. |
| Import or UI | Blank and imported examples, semantic comparison, unsupported-input diagnostics, cancellation and stale-layout rejection. |
| Bug fix | Reproduce the failure, show the smallest corrective change and keep the regression case. Explain any untested edge. |

Run the [common and release checks](development.md#start-from-a-clean-checkout) and the affected package checks. Formatting, Clippy and Rust tests are available today. The table describes additional evidence as those subsystems arrive. Surface skipped checks explicitly. Synthetic probes do not establish device, plugin or release readiness.

**When to request changes.** Block a change that can lose a take silently, publish a partial edit, expose an ungranted source, panic on expected input or leave unbounded work on the device thread. Require a reproducible case or clear code path and a targeted fix. Treat stylistic preferences separately. Avoid arbitrary coverage percentages and line limits as substitutes for testing the failure.

In the handoff, explain the behavior, where its rule lives, which failure the test catches and what remains uncertain. When an abstraction is added, name the concrete constraint it solves. When a choice is still reversible, state what evidence would justify revisiting it.
