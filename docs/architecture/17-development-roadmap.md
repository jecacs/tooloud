# Development roadmap

[Architecture](README.md) · [Live checkpoint](../development.md#current-checkpoint) · [Direct prerequisites](../development.md#integration-order)

Each arrow goes from a prerequisite to the work it enables. Repeated IDs refer to the same package. The 45 work packages include [thirteen AI packages](../development.md#ai-studio-delivery) that share the DAW services. F0 is the foundation record. Lowercase suffixes are checkpoints within a package. G1–G3 require external evidence. Track progress and assignments in the development plan.

## Start with one note

**Accepted** · The five M0 packages demonstrate a headless edit, review and undo. M0.5a can share agreed value types before the full command path exists.

```mermaid
flowchart TB
    F0["F0 · Foundation decisions"] --> M01["M0.1 · Project and note"]
    M01 --> M02["M0.2 · Linked views"]
    M02 --> M03["M0.3 · History"]
    M03 --> M04["M0.4 · Proposals"]
    F0 --> M05a["M0.5a · Time arithmetic"]
    M03 --> M05b["M0.5b · Clip anchors"]
    M05a --> M05b
    M05b --> M05["M0.5 · Tempo edit and placement"]
    M04 --> M05
```

## Bring the editor and bridge together

**Accepted** · The desktop and import trials can use fixed fixtures. Test the editor first in the actual macOS WebView on Apple Silicon. Record Linux results separately. The arrows below describe what closes the integrated packages.

```mermaid
flowchart TB
    M03["M0.3 · Edits"] --> S1["S1 · Full score subset"]
    M03 --> S2["S2 · Interactive shell"]
    S2a["S2a · Layout"] --> S2
    S1 --> S3["S3 · Validated import"]
    M05["M0.5 · Time"] --> S3
    S3a["S3a · Worker"] --> S3
    S1 --> S4["S4 · Score editor"]
    S2 --> S4
    S3 --> S4
    S2 --> B1["B1 · Scoped proposals"]
    M04["M0.4 · Approval"] --> B1
```

## Keep the audio and storage paths independent

**Accepted** · A3 establishes the dispatch contract early. P1 uses the registration agreement from A5a, so storage can proceed before live A5. Linux component evidence covers [A2a](../compatibility/a2a-dry-first-handoff.md#architecture-follow-up), [A3](../compatibility/a3-linear-dispatch.md), [A1a](../compatibility/a1-score-plan.md), [A5a](../compatibility/a5a-checked-writer.md) and [P1a](../compatibility/p1-saved-score.md). The monitoring choice D-01 and real plugin hosting in A2b remain open.

```mermaid
flowchart TB
    A2a["A2a · Handoff"] --> A3["A3 · Dispatch"]
    A2a --> A2b["A2b · VST3"]
    A2b --> A2["A2 · Host"]
    S1["S1"] --> A1["A1 · Plan"]
    M05["M0.5"] --> A1
    A3 --> A1
    S1 --> P1["P1 · Storage"]
    M05 --> P1
    A3 --> P1
    A5a["A5a · Writer"] --> P1
    A2 --> G1
    A5a --> G1
    A5a --> G3
    A2 --> A4["A4 · Playback"]
    A1 --> A4
    A3 --> A4
    G1{"G1"} --> A4
    A4 --> P2["P2 · Sound"]
    P1 --> P2
    A4 --> A5["A5 · Capture"]
    P1 --> A5
    A5a --> A5
    G2{"G2"} -->|macOS| A5
    G3{"G3"} --> A5
    P2 --> A6["A6 · Export"]
    A4 --> A6
```

G1 uses measured plugin workloads and dry input. The arrows into G1 and G3 show which fixtures feed the experiments. Passing a fixture cannot close a gate. G2 qualifies macOS separately. G3 covers failure beyond a process exit. See [qualification gates](../development.md#qualification-gates) for the required observations.

## Build studio control alongside the DAW

**Accepted** · M0.4 enables isolated work versions before audio hardware is available. [AI1](../compatibility/ai1-bounded-work.md) implements them in memory. The first ensemble and first plugin trials converge on the same local evaluation loop. [ADR 0004](../adr/0004-ai-studio.md) defines the effects and permissions.

```mermaid
flowchart TB
    M04["M0.4 · Proposals"] --> AI1["AI1 · Isolated versions and budgets"]
    AI1 --> AI2["AI2 · Editable accompaniment"]
    S1["S1 · Instruments"] --> AI2
    A1["A1 · Playback plan"] --> AI2
    B1["B1 · Bridge"] --> AI2
    AI1 --> AI3["AI3 · Trial VST3 settings"]
    A4["A4 · Host"] --> AI3
    P2["P2 · Sound snapshot"] --> AI3
    AI2 --> AI4["AI4 · Render, measure and revise"]
    AI3 --> AI4
    A6["A6 · Render"] --> AI4
    S5["S5 · Workspace"] --> AI4
```

## Demonstrate the first studio workflow

**Accepted** · S5 joins the desktop components. B2 adds dry-source analysis. AI4 proves a revision driven by local measurement. Model listening remains separately qualified for each client.

```mermaid
flowchart TB
    S4["S4 · Editor"] --> S5["S5 · Studio workspace"]
    P2["P2 · Sound state"] --> S5
    B1["B1 · Bridge"] --> S5
    A5["A5 · Capture"] --> S5
    A6["A6 · Render"] --> S5
    S5 --> B2["B2 · Scoped analysis"]
    B1 --> B2
    A5 --> B2
    A6 --> B2
    B2 --> M1["M1 · Integrated studio test"]
    AI4["AI4 · Local feedback and approval"] --> M1
```

## Delegate a complete studio session

**Proposed** · Qualify each client independently of recording control. The full song needs an audio-informed decision on a proven route, a bounded take, a reversible comp and a verified master.

```mermaid
flowchart TB
    B1["B1"] --> AI5a["AI5a · Tool-only trials"]
    AI5a --> AI5["AI5 · GPT, in-app agent and listening"]
    B2["B2"] --> AI5
    AI4["AI4"] --> AI5
    M1["M1"] --> AI6["AI6 · Session control"]
    AI6 --> AI7["AI7 · Punch and edit"]
    M22["M2.2 · Takes"] --> AI7
    AI4 --> AI8["AI8 · Mix and automate"]
    M24["M2.4 · Automation"] --> AI8
    AI8 --> AI9["AI9 · Master and export"]
    M31["M3.1 · Master"] --> AI9
    AI5 --> AI10["AI10 · Supervised song workflow"]
    AI7 --> AI10
    AI9 --> AI10
    M25["M2.5 · Longer arrangement"] --> AI10
    AI2["AI2"] --> AI11a["AI11a · Lesson fixtures"]
    B2 --> AI11a
    AI11a --> AI11["AI11 · Take feedback and retry"]
    AI5 --> AI11
    AI11 --> AI12["AI12 · Live practice"]
    AI6 --> AI12
    AI5 --> AI13["AI13 · Guitar and keyboard tones"]
```

## Take a song through production and delivery

**Proposed** · Twelve DAW and delivery packages support the full route. AI10, AI12 and AI13 join the full-scope candidate after the studio and [lesson](18-practice.md) work above. An earlier release still needs the applicable reliability checks, installation and upgrade path for its shipped scope.

```mermaid
flowchart TB
    M1["M1 · Studio example"] --> M21["M2.1 · Clip editing"]
    M1 --> M23["M2.3 · Shared routing"]
    M21 --> M22["M2.2 · Takes and comping"]
    M23 --> M24["M2.4 · MIDI and automation"]
    M22 --> M25["M2.5 · Assisted arrangement"]
    M24 --> M25
    M25 --> M31["M3.1 · Master"]
    M25 --> M32["M3.2 · Operating range"]
    M25 --> M33["M3.3 · Recovery"]
    M31 --> RC["Full studio candidate"]
    AI10["AI10 · Song workflow"] --> RC
    AI12["AI12 · Live practice"] --> RC
    AI13["AI13 · Reference tones"] --> RC
    M32 --> RC
    M33 --> RC
    RC --> M42["M4.2 · macOS arm64 (primary)"]
    RC --> M41["M4.1 · Linux x86_64"]
    G2{"G2"} --> M42
    M42 --> M43["M4.3 · Upgrade and transfer"]
    M41 --> M43
    M43 --> M44["M4.4 · Release decision"]
```

Start packaging smoke checks when the shell and helper launch together. Prioritize the macOS package and installed checks. Linux can proceed in parallel with separate evidence. Final acceptance follows the [production plan](../plan/production.md#m4). The release decision requires separate authorization for publication.
