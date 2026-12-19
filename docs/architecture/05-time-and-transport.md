# Time domains and transport control

[Architecture](README.md) · [Time contract](../adr/0003-foundations.md#time) · [Timeline plan](../plan/core.md#m05)

## Written music expands into timed occurrences

**Accepted** · Written location, performance beat, signed elapsed time, device frames and immutable source frames remain separate domains.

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

Integrate tempo segments before rounding each absolute event with `floor(x + 1/2)`, including signed pre-roll. Then test membership in a half-open frame block. Never add rounded durations. The [existing Rust helper](../../crates/project-core/src/lib.rs) implements only nonnegative absolute positions at one constant integer tempo and half-open blocks. Tempo maps, repeats and the other domains remain planned. Resolve ambiguous half-frame cases off-thread within an explicit work limit or report an unsupported range, as required by the [timing audit](../research/final-audit.md#time).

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
