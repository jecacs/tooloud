# Exclusive rendering and proposed mastering

[Architecture](README.md) · [Export plan](../plan/audio.md#a6) · [Mastering plan](../plan/production.md#m31)

## Local score files

**Desktop implementation** · [Export a score](../compatibility/score-export.md) in MIDI or MusicXML from the current committed working revision. The application writes a single explicitly reviewed file. This operation uses no device, instrument renderer or studio job.

```mermaid
flowchart TD
    Start[Review request from the active score] --> Scope{Live revision and separate local destination?}
    Scope -->|No| Stop[Report the limit without writing]
    Scope -->|Yes| Snapshot[Check the entire working score]
    Snapshot --> Plan[Exact performed positions for MIDI]
    Snapshot --> Bars[Written voices and positions for MusicXML]
    Plan --> Encode[Bound output size and collect omissions]
    Bars --> Encode
    Encode --> Review{Ready for the musician to approve?}
    Review -->|No| Stop
    Review -->|Cancel| Cancel[Retire the review]
    Review -->|Approve| Check{Same review, authority and project state?}
    Check -->|No| Cancel
    Check -->|Yes| Stage[Create a private temporary file and verify its bytes]
    Stage --> Place{Place without replacing an entry}
    Place -->|Collision or failure before placement| Keep[Preserve the previous file]
    Place -->|Publication uncertain| Inspect[Keep the output and report uncertainty]
    Place -->|Placement and sync verified| Done[Return the file receipt]
```

The score session owns a bounded pending review and its bytes. It captures the score revision, project status, exact format, destination, file identity and omissions. The user approves those same facts. Checking a receipt never writes a file. Cancellation that reaches the session before write admission prevents that decision from publishing. A later cancellation cannot retract a completed file. The result remains separate from score Undo and Save. Receipts belong to one running host. A restart can leave the musician responsible for checking the destination.

The file sink uses the approved directory and a single checked name. A pending decision pins up to two directory handles to keep their identities live. On Linux the project and output roots must pass the same-mount check and the independent ancestry check. A first creation requires a verified owner-preserving creation mask. The sink still verifies the actual directory after creation because inherited access rules can affect its mode. It verifies the staged bytes, uses a no-replacement operation and checks the resulting entry and directory state. A crash may leave an incomplete hidden stage. No directory sweep or automatic replacement runs on startup. A previously confirmed file can still be changed by another program. See [the desktop permission boundary](16-security-boundaries.md#the-page-of-the-desktop-window).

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
