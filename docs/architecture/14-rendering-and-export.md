# Exclusive rendering and proposed mastering

[Architecture](README.md) · [Export plan](../plan/audio.md#a6) · [Mastering plan](../plan/production.md#m31)

## Borrow the idle worker and restore it on every exit

**Accepted** · A6 renders a coherent acknowledged snapshot exclusively and preserves playback and capture ownership.

```mermaid
flowchart TD
    Request[Render request] --> Available{Worker idle?}
    Available -->|No| Busy[Return busy without interruption]
    Available -->|Yes| Reserve[Reserve worker exclusively]
    Reserve --> Snapshot[Capture acknowledged sound snapshot]
    Snapshot --> Prepare[Prepare offline with clean delay lines]
    Prepare --> Render[Render interval and bounded tail]
    Render --> Outcome{Job outcome}
    Outcome -->|Success| Complete[Finalize temporary outputs]
    Outcome -->|Failure or cancel| Discard[Discard partial files]
    Complete --> RestoreSuccess[Restore live state]
    Complete -->|Write or close fails| Discard
    Discard --> RestoreAbort[Restore live state]
    Snapshot -->|Capture fails| Discard
    Prepare -->|Preparation fails| Discard
    RestoreSuccess -->|Acknowledged| Publish[Publish completed outputs]
    Publish --> Release[Release usable worker]
    RestoreAbort -->|Acknowledged| Abort[Release and report]
    RestoreSuccess -->|Restore fails| Fault[Withhold live use]
    RestoreAbort -->|Restore fails| Fault
```

Completed output exists only on the success path. Failure and cancellation preserve earlier good exports. Restoration must finish before the worker returns to live use. Starting transport while the worker is reserved returns busy. Cancellation affects only the named job and cannot stop a take.

Use one origin for stems and stereo WAV, trim common graph delay, preserve requested channels and state the tail policy. Define routing taps and capture shared paths together where possible. MIDI export uses supported A1 events, tempo, meter and repeat traversal, with unsupported mappings reported. Reopen outputs independently and compare controlled realtime and offline paths within declared tolerances.

Processed auditions and measurements stay local through [AI4](../plan/ai-studio.md#ai4). The [B2 dry path](../plan/project-and-mcp.md#b2) has separate grants, cropping and delivery checks. Only the qualified [AI5 path](16-security-boundaries.md#explicit-processed-result-disclosure) may disclose a processed result. A render job cannot widen permissions.

## Prepare and verify a release master

**Proposed** · M3.1 extends A6 and M2.3 with repeatable mastering, delivery settings and independent measurement.

```mermaid
flowchart TD
    Snapshot[Acknowledged sound snapshot] --> Chain[Bypassable master chain]
    Chain --> Convert[Controlled target-rate conversion]
    Targets[Musician delivery targets] --> Convert
    Convert --> Dither[Explicit word-length and dither policy]
    Dither --> Temporary[Temporary encoded master]
    Temporary --> Verify[Independent reader and measurements]
    Verify --> Check{Delivery checks pass}
    Check -->|Yes| Master[Verified master for publication]
    Check -->|No| Failure[Preserve previous good master]
    Chain --> Audition[Local level-matched audition]
    Reference[Reference excluded from bounce] --> Audition
```

[AI9](../plan/ai-studio.md#ai9) uses the same render path. Require a reviewed snapshot and explicit local destination. Refuse silent overwrite, distinguish export from upload and recover the outcome after a lost reply. Preview and export use the same snapshot. Save export presets separately from project audio. Check channels, frame count, metadata, sample rate, word length and measured levels. Name algorithm versions, units, channel layouts and tolerances for loudness and true peak. Include silence, clipping, intersample peaks, tails and rate changes.

Compare deterministic paths without dither separately from dithered or randomized paths. Test cancellation during the tail and destination write failure, then verify normal playback. Production load, recovery and installed-platform qualification remain [M3 and M4 work](../plan/production.md).
