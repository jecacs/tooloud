# Audio plans and device periods

[Architecture](README.md) · [Native boundary](../adr/0003-foundations.md#native-boundary) · [Audio plan](../plan/audio.md)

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

**Accepted** · A2a and A4 place the dry copy before DSP and require bounded exchange, fresh subblock context and tagged output.

```mermaid
sequenceDiagram
    participant Device
    participant Callback
    participant Capture as Capture queue
    participant Exchange as DSP exchange
    participant Worker as DSP worker
    Device->>Callback: Epoch and frame
    Callback->>Capture: Dry copy if armed
    Callback->>Exchange: Offer input
    Exchange->>Worker: Get input and plan
    par DSP with prepared subblocks
        Worker->>Worker: Update context
        Worker->>Worker: Run DSP chain
        Worker->>Exchange: Tag result
    and Device deadline
        Callback->>Exchange: Poll by deadline
    end
    alt Matching finite output available
        Exchange-->>Callback: Completed output
        Callback-->>Device: Output for this period
    else Missing, stale or non-finite output
        Callback-->>Device: Defined fallback
    end
```

Split work at prepared capacity, tempo, meter and navigation boundaries. The callback never executes plugins or writes files. DSP exchange has a fixed deadline and a defined fallback. A late worker retains its buffer slot until ownership is released. The device counter remains monotonic through seek and loop jumps.

Same-period exchange, a one-period pipeline and the monitoring fallback remain [open G1 choices](../research/final-audit.md#tradeoffs-and-owner-decisions). A DSP thread tests the protocol. Crash continuity requires a separate failure domain and measured evidence. [Recording](10-recording-pipeline.md) owns gap reporting and durable input progress.
