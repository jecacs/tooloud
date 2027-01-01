# Dry capture and checked writer progress

[Architecture](README.md) · [Capture plan](../plan/audio.md#a5) · [Native boundary](../adr/0003-foundations.md#native-boundary) · [Device periods](../adr/0007-device-period-handoff.md)

## Admit selected input before optional DSP

**Accepted** · A5 requires durable take registration before input admission and a bounded dry path independent of optional processing.

```mermaid
flowchart TD
    Arm[Desktop arms selected inputs] --> Register[Durably register take and placement]
    Register --> Durable{Registration confirmed}
    Durable -->|No| Refuse[Do not admit input]
    Durable -->|Yes| Input[Device epoch and numbered inputs]
    Input --> Copy[Copy dry channel frames]
    Input -->|Unresolved refused tail| Interrupted[Incomplete verified prefix]
    Copy --> Queue[Bounded capture queue]
    Copy --> DSP[Optional DSP handoff]
    Queue --> Writer[Checked writer thread]
    Queue -->|Full| Gap[Exact gap and incomplete take]
    Writer --> Media[Segments and capture journal]
    DSP --> Monitor[Monitoring output or fallback]
```

Registration includes take and source identity, channels, format, source offsets, project position and latency correction, including for an unsaved project. The callback uses prepared memory. File work stays on the writer thread. Measure graph compensation separately from hardware placement correction and apply each once.

**Implemented** in [A2a](../compatibility/a2a-dry-first-handoff.md): the way from the numbered inputs through the copy and the bounded queue to the reader of the queue. A synthetic device feeds the consumer used by the A5a writer.

- Control arms a take with an identity and a selection of inputs. Before the first sample the reader learns the identity, the device epoch and its rate, the inputs and the first frame.
- Every accepted device frame arrives once with its number and bits unchanged or is covered by an exact gap. A period is admitted whole. A refused call supplies no verified extent. A subsequent accepted position can establish an interior gap, and a pending Stop is served on the next nonempty callback. An unresolved refused tail ends at the available prefix as an interruption.
- Each read returns at most 4,096 frames regardless of the number of selected inputs.
- A stop, a device that stops and a lease that control no longer renews each end the take with a reason of its own. A period ending exactly at the unextended lease bound belongs to the take and closes it. A period crossing the bound stays out. The end arrives also when the queue is full. The next take waits until the reader has released the one before.

### A5a writer

The [generated-input checkpoint and commands](../../crates/capture/README.md) exercise this path through the real A2a consumer. See [measurements and limits](../compatibility/a5a-checked-writer.md). The store resolves its existing root when the handle is created. One stable lock in that directory protects registration before arm, the writer through finalization and the [later scanner](13-storage-and-recovery.md#a5a-test-store) in turn.

The [process-exit fixture](../compatibility/a5a-checked-writer.md#dry-recording-through-an-effect-process-exit) uses the handoff process adapter as a test dependency on 64-bit Unix. It passes a mapped region to the private preparation path. The ordinary recorder still creates its own local region. Process supervision and the writer barrier run outside the callback.

The actual first frame arrives in `Began`. It anchors source and project positions before any range can be confirmed. The callback never touches files. The writer batches up to 4,096 contiguous frames beyond the device queue. It synchronizes the interleaved media and its directory entry before publishing a matching sequenced checkpoint. Gaps, segment boundaries and termination flush the pending range. Capture capacity follows the journal, recovered WAV and representable device/source/project boundaries. A known exceeded capacity surfaces the checked end in the report and leaves an interrupted journal after checked sealing. It records gaps in device time without advancing the packed WAV offset. A closed marker follows checked finalization. A take with a gap remains incomplete even if its files closed successfully. When the consumer reports a refused tail, the writer closes its descriptor, keeps checked ranges and leaves the journal without a closed marker.

Cancellation before the first period produces no consumer event. The recorder owns the original A2a callback and lends access to its period method. Device closure therefore returns the callback to its own control endpoint before signaling quiescence. Once a take starts, a fault requests a stop and the consumer drains to the real end before release. A timeout cannot transfer custody.

Dry-frame continuity and audible monitoring continuity require separate evidence. A2a [measures both](../compatibility/a2a-dry-first-handoff.md#the-fault-run-and-the-long-run) for a synthetic effect: the take is whole, and the monitor is silent while there is no worker that answers. A thread in the plugin process cannot establish survival of a plugin crash. Live capture depends on A4, P1 and G3, with G2 also required on macOS.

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
    Writing --> Incomplete: Queue gap, refused tail or write failure
    Syncing --> Incomplete: Sync failure
    Writing --> Finalizing: Stop or lost desktop control
    Finalizing --> Closed: Final sync and close checked
    Finalizing --> Incomplete: Finalization failure
    Closed --> Released: Relinquish custody
    Incomplete --> Released: Check close and relinquish custody
    Released --> Reconcile
```

Track attempted, confirmed and unconfirmed extents separately. Preserve prior audio and uncertain tails after failure. Segment rollover and partial channel frames require explicit validation. On loss of desktop control, finish the active take within the defined shutdown window. The lease of A2a bounds the admission of input for that case.

[Storage and recovery](13-storage-and-recovery.md) covers validation into new media, all-registration reconciliation, closed but unattached takes and atomic attachment receipts. A restarted desktop must not repair or reopen media while the previous writer still owns it. Process-exit tests and power-loss qualification establish different guarantees.
