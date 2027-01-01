# Time domains and transport control

[Architecture](README.md) · [Time contract](../adr/0003-foundations.md#time) · [Timeline plan](../plan/core.md#m05)

## Written music expands into timed occurrences

**Implemented in memory** for M0.5 and S1, except device frames · Written location, performance beat, signed elapsed time, device frames and immutable source frames remain separate domains. S1 adds metered measures and pickups, exact rational tuplets, separate grace events, branching ties across repeats, ordinary repeat markers and authored bar-relative `WrittenTempo` marks alongside the explicit form and linear `TempoMap`. See the [M0.5](../compatibility/m0.5-time-and-placement.md) and [S1](../compatibility/s1-multi-instrument-score.md) evidence.

```mermaid
flowchart TB
    W["g1 at written bar 2, local 0"] --> R["Four bars played twice"]
    R --> P["Performance beats 4 and 20"]
    P -->|Tempo map| E["Signed elapsed project time"]
    E -->|Device rate, round once| F["Absolute event frames"]
    F -->|Transport origin| D["Monotonic device epoch frames"]
    S["Source frames at source rate"] --> C["Clip source region and anchor"]
    C -->|Placement| E
```

The four-bar section is 4/4. At 120 QPM and 48 kHz, the two attacks land at 2 seconds and frame 96,000, then 10 seconds and frame 480,000. Both refer to the same written `g1`. Editing that source changes both occurrences. A pass-two-only edit requires an explicit arrangement override or an accepted unfold operation. Removing a repeat invalidates its revision-bound occurrence link and preview, without silently moving recorded audio. See the [integration trace](../research/final-audit.md#end-to-end-acceptance-trace).

A beat anchor follows tempo. An elapsed-time anchor holds time. Neither stretches source frames. Split pieces share their placement anchor and continuous source offsets. A seek or loop jump changes musical position while the device counter remains monotonic within its epoch.

Integrate tempo segments before rounding each absolute event with `floor(x + 1/2)`, including signed pre-roll. Then test membership in a half-open frame block. Never add rounded durations. M0.5 and S1 implement this in the [Rust core](../../crates/project-core/src/lib.rs): `LocalOffset`, `PerformancePosition`, exact `ElapsedTime`, `OutputFrame` and `SourceFrame` are separate types, the step `TempoMap` integrates exactly, and an explicit form of occurrences remains the authoritative performance order alongside S1's ordinary `RepeatMarker`s and bar-relative `WrittenTempo` marks (which project via `written_tempo_occurrences` and `compile_written_tempos` without silently mutating existing linear tempo or beat-anchored clips). Exact values past 4,096 bits are refused rather than approximated, so no half-frame case is decided by a tolerance. Clips anchor their source's first frame at a beat or an elapsed time, and `Project::playback` lists the non-tied attacks and clips (with `playback_entries` subtracting exact tie continuations) and reports any entry it cannot place. The constant-tempo helper stays for its narrower domain. The checked [repeat sections](../compatibility/repeat-sections.md#implementation-boundary) compile counted repeats and two endings into the performed form. The desktop and marked project format bound that form to 4,096 performed bars. Device epoch, seek and loop behavior for the wider transport has separate [A4 requirements](../plan/audio.md#a4).

## Exclusive work respects transport state

**Proposed** · This candidate state sketch for A4–A6 applies the accepted operation-conflict policy without defining a Rust state enum.

```mermaid
stateDiagram-v2
    direction TB
    [*] --> Stopped
    Stopped --> Playing: Desktop play
    Playing --> Stopped: Desktop stop
    Stopped --> Recording: Desktop record
    Playing --> Recording: Record while playing
    Recording --> Stopped: Desktop stop
    Stopped --> Rendering: Acquire idle worker
    Rendering --> Stopped: Complete or cancel and restore
    Playing --> Playing: Render or new plan returns busy
    Recording --> Recording: Render or score edit returns busy
    Rendering --> Rendering: Transport request returns busy
```

An agent cannot implicitly stop playback or capture. During recording, authorized reads and proposals use an immutable snapshot. Score and topology changes return busy and require explicit revalidation after the take. Exclusive export or audition returns busy while playing or recording. Cancellation affects only its job and restores borrowed state before releasing the worker. See the [operation policy](../adr/0001-project-and-engine.md#conflicting-operations).

Transport stopped does not imply that a take has been durably closed. Writer completion belongs to [A5](../plan/audio.md#a5). Device loss and acknowledged reconfiguration, held-note retriggering after seek, controller restoration and loop-boundary note termination still need their [A4](../plan/audio.md#a4) definitions and tests. The sketch omits those pending transitions.
