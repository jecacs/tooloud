# Linear mixing and proposed shared routing

[Architecture](README.md) · [Linear mixer](../plan/audio.md#a4) · [Production routing](../plan/production.md#m23)

## M1 linear signal paths

**Accepted** · A4 starts with instruments, audio clips, insert chains and track controls feeding a stereo master under one compensation owner.

```mermaid
flowchart TD
    Events[Prepared part events] --> Instrument[One instrument per part]
    Clips[Audio clip segments] --> Reader[Prepared clip playback]
    Instrument --> Inserts[Instrument track inserts]
    Reader --> FX[Audio track inserts]
    Inserts --> Controls[Instrument strip]
    FX --> Track[Audio strip]
    Controls --> Align[Align and sum tracks]
    Track --> Align
    Align --> Master[Stereo master]
    Master --> Output[Live output or exclusive render]
```

Each strip provides gain, pan, mute and solo. Repeat the applicable path per part or audio track. Preserve one event schedule and one graph compensation stage. Apply measured hardware correction separately. Reject unsupported buses. Rebuild latency changes while stopped and require acknowledgement before activating a changed graph. Keep device frames independent of musical transport jumps.

Live mixer controls are allowed. Unsafe score or topology changes return a visible refusal until qualified range replacement exists. They never stop a take implicitly.

## M2 groups, sends and returns

**Proposed** · M2.3 adds shared processing after M1 and measured executor capacity, with this example showing pre-fader and post-fader sends.

```mermaid
flowchart TD
    Strip[Channel strip] --> Pre[Pre-fader tap]
    Pre --> Fader[Channel fader]
    Pre --> PreSend[Pre-fader send]
    Fader --> PostSend[Post-fader send]
    Fader --> Group[Named group bus]
    PreSend --> Return[Return effects]
    PostSend --> Return
    Group --> Align[One graph compensation map]
    Return --> Align
    Align --> Sum[Pre-master sum]
    Sum --> Master[Master insert chain]
    Master --> Output[Stereo output]
```

Validate cycles and channel layouts before stopped graph activation. Reject feedback without disturbing the previous valid graph. Define mute, solo, bypass and metering taps explicitly. Sidechains remain limited to tested layouts.

[AI8](../plan/ai-studio.md#ai8) uses the same graph validator and automation commands on a work version. Require grants for all affected routes and preserve protected tracks. A shared return can invalidate a previously isolated audition or disclosure. Compare automation at common frames after seek and loop, then audition the revised mix at matched level before committing.

Verify a delayed parallel return and shared bus with impulses. For nonlinear mastering, compare the pre-master stem sum with the pre-master mix. The [export path](14-rendering-and-export.md) must describe excluded return or bus processing. Alternative low-level schedulers remain a separate evaluation if measured demand justifies them.
