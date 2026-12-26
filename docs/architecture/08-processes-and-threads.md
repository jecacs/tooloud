# Processes and threads

[Architecture](README.md) · [Native boundary](../adr/0003-foundations.md#native-boundary) · [Device periods](../adr/0007-device-period-handoff.md) · [A2 host experiment](../plan/audio.md#a2) · [AI studio decision](../adr/0004-ai-studio.md) · [AI studio plan](../plan/ai-studio.md)

## Runtime ownership

**Proposed** · The accepted desktop and native ownership boundary gains in-app AI and bounded candidate jobs. Native boxes represent roles whose exact process placement still needs qualification.

```mermaid
flowchart TB
    Client["MCP client"] -->|stdio| Bridge["Bridge process"]
    Bridge -->|Authenticated IPC| Service
    Import["Disposable importer"] -->|Candidate| Service
    subgraph Desktop["Desktop process"]
        View["UI thread"] -->|User decisions| Service["Rust project service"]
        Assistant["In-app AI adapter"] -->|Scoped intent| Service
        Service -->|Grants and bounded jobs| Jobs["Studio job coordinator"]
        Service --> Compiler["Compiler worker"]
    end
    Jobs -->|Authorized context only| Model["Model or optional voice adapter"]
    Jobs -->|Immutable version| Trial["Candidate evaluation worker"]
    Scanner["Scanner child"] -->|Metadata| Service
    Service -->|Control| Control
    Compiler -->|Prepared plan| Control
    subgraph Native["Native audio roles"]
        Trial -->|Stopped exclusive work| TrialHost["Separate trial VST3 instances"]
        Control["Control and lifecycle"] -->|Activate| DSP["DSP worker"]
        Device["Device callback"] -->|Dry ring| Writer["Writer thread"]
        Device -->|Bounded exchange| DSP
    end
```

The JUCE message thread owns plugin windows, lifecycle and state calls. The callback owns the device clock and never waits on the desktop, storage or an agent. The writer confirms durable progress outside processing. Scanner and import workers exist for individual jobs.

AI1 jobs have deadlines, resource limits, cancellation and scoped status. AI1 [implements](../compatibility/ai1-bounded-work.md) their admission and records in memory, with a mock worker. It queues nothing: a run without a free job gets a busy reply. Model work, voice processing, measurements, rendering and IPC run outside the device callback. Candidate workers never own the main history. AI3 trial plugin instances have distinct identities and lifecycle from live playback instances. Their required process isolation and supported plugin set remain subject to qualification.

The Rust service arbitrates transport and exclusive rendering using acknowledged native state. AI4 returns busy during playback or capture. Cancellation affects the named job and cannot become an implicit stop command. AI6 arm, record and stop requests use the same service with a separate Session capability. Recording-capability expiry or revocation safely stops and finalizes that delegated take under the explicitly granted policy. Analysis cancellation or MCP/model-client loss cannot implicitly stop capture, and the local recording bound still applies. The desktop retains recording controls throughout.

AI5 delivery from either adapter uses the same [disclosure checks](16-security-boundaries.md), including at result retrieval. An in-app model may use a remote provider. Its runtime placement and credential storage need a concrete implementation choice and do not weaken the data gate.

## Which failures can interrupt a take?

**Open** · G1 compares the two placements under equivalent load on real hardware. [A2a](../compatibility/a2a-dry-first-handoff.md) has run both with a synthetic device and a synthetic effect on Linux. The diagram shows what it found: a thread is enough for the bounded handoff, and only a separate process keeps the take when the effect crashes.

```mermaid
flowchart TB
    Probe["A2a numbered dry input"] --> Thread["DSP thread in the I/O process"]
    Probe --> Split["DSP in a separate process"]
    Thread -->|Worker stalls| Deadline["Test deadline and fallback"]
    Thread -->|Process dies| Interrupted["Capture stops"]
    Split -->|Worker stalls| Deadline
    Split -->|DSP process dies| Survive["I/O remains alive"]
    Survive --> Check["Check input sequence and gaps"]
    Deadline --> Check
    Check --> Gate{"G1 on real hardware"}
    Gate -->|Pass| Scope["Record tested operating range"]
    Gate -->|Fail| Revise["Revise buffering, load or design"]
```

| | Effect on a thread | Effect in a process |
|---|---|---|
| It stalls or hangs | The take is whole, the monitor is silent | The take is whole, the monitor is silent |
| Afterwards | A hung thread keeps its slot for good. It cannot be ended. | The process is killed and reaped, and its slot is free again. |
| It crashes | Everything ends, also the take | The take is whole. A new worker plays again. |
| It writes where it must not | Anything can break | It can garble the sound that plays. The take is whole. With the mapped file of A2a a hostile worker could still [end the recorder](../compatibility/a2a-dry-first-handoff.md#boundaries). |

**Implemented** in A2a: the parent registers each worker with its own prepared handoff. A local generation number identifies its offers. Proof of worker exit from another preparation cannot release this worker, even if both devices assigned generation 1. A slot comes back only when its worker gave it back, its thread was joined or its process was reaped. A worker process whose starter is gone ends by itself, also while its effect hangs. What decides when to kill and replace a worker is test code so far, and A2b builds it.

After a timeout, a late result cannot overwrite a newer generation. A continuous dry take may coincide with silence on the processed monitor. If the desktop disappears, the recorder retains custody only through bounded finalization. A restarted desktop must wait for the writer to release the take before recovery.

## Installed targets

**Proposed** · Prioritize the native arm64 package and installed workflow on Apple Silicon. Package the cooperating binaries together and repeat the same workflow on Linux x86_64. The two branches can proceed independently and record evidence separately.

```mermaid
flowchart TB
    Build["Same candidate revision"] --> Mac["macOS arm64 build (primary)"]
    Build --> Linux["Linux x86_64 build"]
    Mac --> Sign["Sign nested binaries and notarize"]
    Linux --> Image["AppImage candidate"]
    Sign --> MTest["CoreAudio, permissions and focus"]
    Image --> LTest["X11, XWayland and device route"]
    MTest --> Upgrade["Project transfer and upgrade tests"]
    LTest --> Upgrade
    Upgrade --> Decision["M4 release decision"]
```

G2 needs an actual Apple Silicon Mac. A successful build alone leaves the runtime check open. For packaging criteria see [M4](../plan/production.md#m4).
