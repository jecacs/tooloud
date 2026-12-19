# Desktop and score interaction

[Architecture](README.md) · [Editor plan](../plan/editor.md) · [Renderer decision](../development.md#decisions-and-failure-responses)

## Workspace and background work

**Proposed** · S2a evaluates a Tauri shell with a TypeScript UI. S5 joins the editor, arrangement, studio controls and proposal review.

```mermaid
flowchart TB
    Shell["Desktop shell"] --> Score["Score and TAB"]
    Shell --> Arrange["Arrangement"]
    Shell --> Studio["Mixer and transport"]
    Shell --> Review["Work versions and A/B"]
    Shell --> Tasks["Agent task, scopes and local cancel"]
    Tasks -->|Requests| Service
    Score -->|Edit| Service["Rust project service"]
    Arrange -->|Place clip| Service
    Review -->|Approve| Service
    Studio -->|Mix edit| Service
    Studio -->|Transport| Service
    Service -->|Session control| Supervisor["Native supervisor"]
    Service -->|Plan| Supervisor
    Supervisor -->|Open editor| Editor["Native plugin window"]
```

All writable project changes, including persisted mix parameters, pass through Rust. The native side provides meters, device position and plugin state. Viewports request visible waveform tiles. The UI never schedules individual notes. Playback, capture and editing remain available without an MCP client.

S5 begins with a proposal diff. [AI4](../plan/ai-studio.md#ai4) adds versions, evidence source, stop reason, remaining budget, local cancellation and selective review. Selecting only drums from a band creates a new diff and audition. [AI6](../plan/ai-studio.md#ai6) displays the active inputs, track, take and deadline beside an independent local Stop. Closing chat leaves the workstation controls available.

## Which note did the musician click?

**Accepted** · A hit test is meaningful only for the document revision and layout generation that produced the visible geometry.

```mermaid
sequenceDiagram
    actor M as Musician
    participant UI as Editor
    participant L as Layout
    participant R as Rust core
    UI->>L: Project revision 8, layout 1
    M->>UI: Resize
    UI->>L: Project revision 8, layout 2
    L-->>UI: Old bounds for layout 1
    UI->>UI: Discard obsolete bounds
    L-->>UI: Visible bounds for layout 2
    M->>UI: Click TAB and change fret
    UI->>R: Edit note g1 at revision 8
    alt Revision and constraints valid
        R-->>UI: Revision 9 and affected region
        UI->>L: Refresh both views
    else Conflict
        R-->>UI: Reject and explain
        UI->>UI: Refresh before retry
    end
```

In a blank bar there is no note to hit. Resolve the staff, voice and onset from an insertion grid. Keep projection-only padding out of the document. Compare a partial layout with a fresh render after early and late edits.

## Import without changing the open document

**Accepted** · S3 validates a candidate in isolation. The parser and renderer can change independently.

```mermaid
flowchart TB
    File["Selected score"] --> Worker["Bounded import worker"]
    Worker -->|Guitar Pro| GP["GP adapter"]
    Worker -->|MusicXML or MXL| XML["XML adapter"]
    GP --> Result["Candidate and loss report"]
    XML --> Result
    Result --> Check{"Rust validation"}
    Check -->|Valid| Review["Show diagnostics"]
    Review -->|Accept| Open["Open new document"]
    Review -->|Decline| Keep["Keep current document"]
    Check -->|Invalid| Keep
    Worker -->|Cancel or failure| Keep
```

The proposed GP reader uses a pinned headless alphaTab version. MusicXML has a separate Rust path. Compare spellings, string choices, tempo and navigation against fixtures before claiming support. See [trust boundaries](16-security-boundaries.md) and [the measured import differences](../research/final-audit.md#evidence-that-changes-the-design).
