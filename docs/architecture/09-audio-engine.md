# Audio plans and device periods

[Architecture](README.md) · [Native boundary](../adr/0003-foundations.md#native-boundary) · [Device periods](../adr/0007-device-period-handoff.md) · [Audio plan](../plan/audio.md)

## Compile a prepared playback plan

**Accepted** · A1 compiles immutable Rust projections into a scheduler-neutral plan for the initial A3 linear executor.

```mermaid
flowchart TD
    Snapshot[Immutable project snapshot] --> Expand[Expand bounded repeat occurrences]
    Expand --> Tempo[Integrate exact tempo segments]
    Rate[Negotiated sample rate] --> Round[Round each absolute event once]
    Tempo --> Round
    Round --> Prepare[Prepare events and clip read-ahead]
    Prepare --> Capacity{Capacity valid}
    Capacity -->|Yes| Plan[Prepared plan with revision tags]
    Capacity -->|No| Reject[Explicit overflow with safe note-offs]
    Plan --> Activate[Activate only matching native state]
```

Keep source and occurrence IDs, clip source frames and rates in the derived data. Preflight MIDI bytes and message counts, including stop and controller events. Order note-off before adjacent reattack. Tempo or repeat changes invalidate affected prepared generations. Rust retains the only editable project and history.

## Execute one device period

**Implemented** in [A2a](../compatibility/a2a-dry-first-handoff.md) as headless Rust, with a synthetic device and a synthetic effect · The callback captures dry input before offering a block or consuming a result. Every result names its period. **Accepted** for A3 and A4 · The worker cuts a period into prepared subblocks, each with a context of its own.

```mermaid
sequenceDiagram
    participant Device
    participant Callback
    participant Capture as Capture queue
    participant Exchange as DSP exchange
    participant Worker as DSP worker
    Device->>Callback: First frame, length, input
    Callback->>Callback: Mark the deadline at entry
    Callback->>Capture: Dry copy if a take is armed
    Callback->>Exchange: Offer input, generation and number
    Exchange->>Worker: Take the period
    par DSP with prepared subblocks
        Worker->>Worker: Update context (A3)
        Worker->>Worker: Run DSP chain (A3)
        Worker->>Exchange: Give the period back
    and Device deadline
        Callback->>Exchange: Look until the deadline
    end
    alt Finite block of this worker for this offer
        Exchange-->>Callback: Copy and check
        Callback-->>Device: Block, and a report that it played
    else Missing, late, stale or not finite
        Callback-->>Device: Silence, and a report why
    end
```

The diagram shows the mode “same period”. In the delayed mode the callback records whether the previous offer was ready at entry with one atomic read. After the dry copy it handles the previous result, offers the new period and never waits. A result returned during that copy is late. The mode is fixed at the preparation.

| Rule | Where it is |
|---|---|
| Who has a slot is one word that names the offer. It changes in one step. | [`slot.rs`](../../crates/audio-handoff/src/slot.rs) |
| A block plays only if the current worker made it for this offer, in time, with this length and with finite samples. The current generation is read last. | [`exchange.rs`](../../crates/audio-handoff/src/exchange.rs) |
| A late worker keeps its slot until it gives it back or is proven to be gone. | [`exchange.rs`](../../crates/audio-handoff/src/exchange.rs) |
| Nothing a worker writes is used as an index or a length. | [`region.rs`](../../crates/audio-handoff/src/region.rs) |
| What a worker left without an answer adds up in frames until it counts as hung. | [`hang.rs`](../../crates/audio-handoff/src/hang.rs) |

Split work at prepared capacity, tempo, meter and navigation boundaries. The callback never executes plugins or writes files. The device counter remains monotonic through seek and loop jumps, and an offer carries audio and the device position, nothing musical.

Which of the two modes a product uses and what the monitor plays when a block is missing remain [open G1 choices](../research/final-audit.md#tradeoffs-and-owner-decisions). A2a plays silence. Crash continuity requires a separate process, which A2a shows on Linux with synthetic parts, and evidence on real hardware. [Recording](10-recording-pipeline.md) owns gap reporting and durable input progress.
