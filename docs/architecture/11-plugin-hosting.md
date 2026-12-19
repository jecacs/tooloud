# Plugin supervision and sound-state evidence

[Architecture](README.md) · [Hosting plan](../plan/audio.md#a2) · [Sound snapshots](../plan/project-and-mcp.md#p2)

Check the [JUCE licensing decision](../../THIRD-PARTY-NOTICES.md#juce-before-integration) before product integration. Research access alone gives no distribution clearance.

## Scan, activate and manage native editors

**Accepted** · A2 isolates candidate scanning and supervises native instances, with lifecycle operations on their required owning thread.

```mermaid
stateDiagram-v2
    state "Scanner child" as Scanning
    state "Candidate diagnostics" as Rejected
    state "Accepted metadata" as Known
    state "Supervised helper startup" as Starting
    state "Active native instance" as Active
    state "Native editor open" as Editor
    state "Quiescent lifecycle work" as Quiescent
    state "Session invalidated" as Lost
    state "Retired instance" as Retired
    [*] --> Scanning
    Scanning --> Rejected: Timeout, crash or rejection
    Scanning --> Known: Valid metadata
    Known --> Starting: Launch helper
    Starting --> Active: Negotiate, prepare and acknowledge revisions
    Active --> Editor: Open or reopen
    Editor --> Active: Close editor
    Active --> Quiescent: Stop for lifecycle change
    Editor --> Quiescent: Close editor for lifecycle change
    Quiescent --> Active: Rebuild and acknowledge
    Quiescent --> Retired: Retire on owning thread
    Active --> Lost: Helper exits
    Editor --> Lost: Helper exits
    Lost --> Starting: Start a new session
```

Bound protocol frames, requests and deadlines and keep plugin stdout separate. Activation must match session, document, graph, plan, instance and audio-state revisions. Reload, I/O and latency notifications invalidate affected graph and audition state before a safe rebuild. Scanner failure leaves the controller usable. Helper loss preserves the Rust document and last acknowledged state.

Topology and lifecycle changes require quiescent processing. A request during capture must preserve the take or return a visible refusal. Native plugin trust and the process boundary required for crash-continuous recording remain separate qualification decisions.

## Distinguish capture and restoration outcomes

**Accepted** · A2 and P2 distinguish transport replies, capture completeness and fresh-instance restoration evidence.

```mermaid
flowchart TD
    Request[Identity-bound state request] --> Capture[Capture on lifecycle thread]
    Capture --> Evidence{Capture evidence}
    Evidence -->|Complete| Blob[Coherent acknowledged state blob]
    Evidence -->|Partial or failed| Incomplete[Incomplete capture]
    Evidence -->|Reply alone| Unknown[Unverified capture]
    Blob --> Save[Save coherent snapshot]
    Blob --> Restore[Restore fresh matching instance]
    Restore --> Result{Restore evidence}
    Result -->|Parameters and output match| Verified[Verified restoration]
    Result -->|Rejected| Rejected[Rejected restoration]
    Result -->|Insufficient evidence| Unverified[Unverified restoration]
```

Bind blobs to the full VST3 class ID, instance, version, bus layout, graph and audio-state revisions. Reject stale replies from replaced instances. A nonempty JUCE envelope or successful IPC response proves neither complete capture nor equivalent sound. Respect optional controller state.

Preserve the last good blob and report incomplete, rejected or unverified outcomes. Complete coherent capture can be saved before a restoration test. Missing plugins retain their opaque state with editing available. Explicit Save requests fresh coherent state within a deadline. Autosave may retain the last acknowledged sound revision and must expose staleness. Controlled-processor comparisons qualify only the tested state path and plugin configuration.

## Tune an installed plugin

**Proposed** · [AI3](../plan/ai-studio.md#ai3) operates a separate instance under an exclusive stopped job. Its graph and settings belong to a work version.

```mermaid
flowchart TB
    Scope[Allowed instance and parameters] --> Match{Identity and restore verified?}
    Match -->|No| Skip[Report unsupported]
    Match -->|Yes| Trial[Prepare separate trial instance]
    Trial --> Param{Writable control and known mapping?}
    Param -->|No| Skip
    Param -->|Yes| Set[Apply bounded value and read back]
    Set --> Ack{Verified result?}
    Ack -->|No| Reject[Discard trial and report]
    Ack -->|Yes| Snapshot[Capture candidate state]
    Snapshot --> Compare[Render and compare locally]
    Compare --> Review[Review exact candidate before activation]
```

Expose verified generic controls and add versioned profiles for musical meanings such as attack time. Keep host writes, automation support and native-editor changes distinct. A changed live preset invalidates related work evidence. Retire trial instances off the audio thread on every exit. Never use the live processor as a fallback experiment.

## Match a reference with available controls

**Proposed** · [AI13](../plan/tone.md) reuses the AI3 trial instance and the same bounded evaluation loop for both instruments and effects.

```mermaid
flowchart TB
    Request[Requested sound and plugin list] --> Discover[Check installed versions and writable controls]
    Discover --> Feasible{Usable chain?}
    Feasible -->|No| Explain[Describe missing controls or ask about an alternative]
    Feasible -->|Yes| Input{Fixed performance}
    Input --> Guitar[Replay identical guitar DI]
    Input --> Keys[Replay identical keyboard MIDI and pedal]
    Guitar --> Trial[Render trial chain]
    Keys --> Trial
    Description[Style and audible traits] --> Compare[Compare solo and in context]
    Ref[Optional authorized reference] --> Compare
    Trial --> Compare
    Compare --> Decide{Worth another trial within limits?}
    Decide -->|Yes| Change[Revise verified controls]
    Change --> Trial
    Decide -->|No| Review[Level-matched A/B and local decision]
```

A song title provides a direction. An authorized excerpt enables a comparison with actual audio. A full mix may obscure the target instrument. Report what was measured and what was inferred. The reference stays out of project playback and delivery unless explicitly selected for comparison.
