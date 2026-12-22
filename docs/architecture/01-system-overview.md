# System overview

[Architecture](README.md) · [Product brief](../../LIBRECOMPOSE_START_EN.md#what-we-are-building) · [AI studio decision](../adr/0004-ai-studio.md) · [AI studio plan](../plan/ai-studio.md)

## The workstation in its environment

**Proposed** · The studio operator can work through a qualified external GPT/MCP host or the in-app assistant. Voice is optional. Arrows show interaction and data crossing the workstation boundary.

```mermaid
flowchart LR
    Musician["Musician"] -->|Edits, grants and approvals| DAW["Too Loud desktop"]
    Musician -->|Text or optional voice| External["External GPT or MCP host"]
    Musician -->|Text or optional voice| Assistant["In-app assistant"]
    External -->|Scoped requests over MCP| DAW
    Assistant -->|Same scoped requests| DAW
    DAW -->|Authorized results| External
    DAW -->|Authorized results| Assistant
    Scores["Scores"] -->|Import| DAW
    DAW <-->|Input and output| Device["Audio interface"]
    DAW <-->|Events and audio| Plugins["VST3 plugins"]
    DAW <-->|Save and reopen| Folder[("Project directory")]
    DAW -->|Render| Output["Stems, stereo WAV and MIDI"]
```

A project can contain only audio. Writing, recording, editing and export must work locally with AI disconnected. Import reports unsupported material before changing the open document. The plugin host owns live sound state. The project keeps the most recent acknowledged capture and its status.

Both AI paths use the same permissions, commands and execution gates. In-app placement does not grant model access to audio or metrics. Actual client interoperability and audio forwarding require AI5 qualification. No vendor client capability is assumed. The [studio plan](../plan/ai-studio.md) extends composition and arrangement through plugin edits, local revision and comparison, recording assistance, mixing, mastering and export.

## One change, several consumers

**Accepted** · The project service rechecks a candidate at commit. Consumers read an immutable revision and can rebuild their own outputs.

```mermaid
flowchart TB
    Manual["Manual edit"] --> Commit["Validate and commit"]
    Approval["Desktop approval"] --> Commit
    Commit -->|Success| Snapshot["Immutable project revision"]
    Commit -->|Rejected| Same["Previous revision and history"]
    Snapshot --> Display["Layout projection"]
    Snapshot --> Performance["Compiled performance"]
    Snapshot --> Recovery["Change and receipt"]
    Display --> Views["Score and TAB"]
    Performance --> Runtime["Native playback"]
    Recovery --> Store[("Project storage")]
```

A successful in-memory edit may still be awaiting durable storage. A layout result can be discarded without losing a note. Follow [command handling](06-command-system.md) and [recovery](13-storage-and-recovery.md) for the failure cases.

[AI1](06-command-system.md#bounded-work-on-isolated-versions) adds bounded iterations over immutable candidate versions alongside this path. Candidates share source identities without editing the main project or owning a second main history. The musician reviews the chosen version, or a newly built candidate containing a selected subset, before the desktop commits once. [Local listening and measurement](07-ai-and-mcp.md) and [external disclosure](16-security-boundaries.md) have separate gates.
