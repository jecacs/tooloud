# Dry capture and checked writer progress

[Architecture](README.md) · [Capture plan](../plan/audio.md#a5) · [Native boundary](../adr/0003-foundations.md#native-boundary)

## Admit selected input before optional DSP

**Accepted** · A5 requires durable take registration before input admission and a bounded dry path independent of optional processing.

```mermaid
flowchart TD
    Arm[Desktop arms selected inputs] --> Register[Durably register take and placement]
    Register --> Durable{Registration confirmed}
    Durable -->|No| Refuse[Do not admit input]
    Durable -->|Yes| Input[Device epoch and numbered inputs]
    Input --> Copy[Copy dry channel frames]
    Copy --> Queue[Bounded capture queue]
    Copy --> DSP[Optional DSP handoff]
    Queue --> Writer[Checked writer thread]
    Queue -->|Full| Gap[Exact gap and incomplete take]
    Writer --> Media[Segments and capture journal]
    DSP --> Monitor[Monitoring output or fallback]
```

Registration includes take and source identity, channels, format, source offsets, project position and latency correction, including for an unsaved project. The callback uses prepared memory. File work stays on the writer thread. Measure graph compensation separately from hardware placement correction and apply each once.

Dry-frame continuity and audible monitoring continuity require separate evidence. A thread in the plugin process cannot establish survival of a plugin crash. Live capture depends on A4, P1 and G3, with G2 also required on macOS.

## Hands-free recording

**Proposed** · [AI6](../plan/ai-studio.md#ai6) adds scoped commands to A5. A task may request a take, while the local recorder owns the timing and termination policy.

```mermaid
flowchart TB
    Request[Arm and record selected inputs] --> Check{Authorized for this operation?}
    Check -->|No| Deny[Refuse without capture]
    Check -->|Yes| Known{Known start operation?}
    Known -->|Yes| Status[Return scoped status or conflict]
    Known -->|No| Ready{Valid epoch, available and durably registered?}
    Ready -->|No| Deny
    Ready -->|Yes| Active[Capture with local bounds]
    Active -->|Client disconnected| Local[No new remote actions]
    Local --> End[Local endpoint or earlier stop]
    Active --> End
    Stop[Local Stop or authorized stop of this take] --> End
    Fence[Expiry, revocation or watchdog] --> End
    End --> Final[Bounded finalization and take receipt]
```

[Live practice](18-practice.md) has its own temporary grant. It cannot arm a track or start a take. A changed device or ambiguous start requires reconciliation. Never retry by starting another take. Keep the selected inputs, track, maximum duration and local Stop visible. A job cancellation cannot issue a transport command. [AI7](../plan/ai-studio.md#ai7) adds count-in, loop passes, punch boundaries and comping using the same custody rules.

## Checkpoint, finalize and relinquish custody

**Accepted** · A5 advances durable progress only after checked writes and synchronization, and recovery waits for exclusive writer custody to end.

```mermaid
stateDiagram-v2
    state "Durably registered" as Registered
    state "Checked segment writes" as Writing
    state "Check synchronization" as Syncing
    state "Incomplete take" as Incomplete
    state "Bounded finalization" as Finalizing
    state "Closed take" as Closed
    state "Writer custody released" as Released
    state "Reconcile all registrations" as Reconcile
    [*] --> Registered
    Registered --> Writing: Admit input
    Writing --> Writing: Bounded short-write handling
    Writing --> Syncing: Complete frames written
    Syncing --> Writing: Confirm sync and advance checkpoint
    Writing --> Incomplete: Queue gap, write error or stalled write
    Syncing --> Incomplete: Sync failure
    Writing --> Finalizing: Stop or lost desktop control
    Finalizing --> Closed: Final sync and close checked
    Finalizing --> Incomplete: Finalization failure
    Closed --> Released: Relinquish custody
    Incomplete --> Released: Check close and relinquish custody
    Released --> Reconcile
```

Track attempted, confirmed and unconfirmed extents separately. Preserve prior audio and uncertain tails after failure. Segment rollover and partial channel frames require explicit validation. On loss of desktop control, finish the active take within the defined shutdown window.

[Storage and recovery](13-storage-and-recovery.md) covers validation into new media, all-registration reconciliation, closed but unattached takes and atomic attachment receipts. A restarted desktop must not repair or reopen media while the previous writer still owns it. Process-exit tests and power-loss qualification establish different guarantees.
