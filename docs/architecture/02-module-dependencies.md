# Module dependencies

[Architecture](README.md) · [Foundation contract](../adr/0003-foundations.md) · [AI studio decision](../adr/0004-ai-studio.md) · [AI studio plan](../plan/ai-studio.md) · [Workspace manifest](../../Cargo.toml)

## Current workspace

**Implemented** · The only Cargo member is [librecompose-project-core](../../crates/project-core/src/lib.rs). This diagram shows the call surface available to its tests.

```mermaid
flowchart LR
    Tests["Rust tests"] --> Project["Project snapshot"]
    Project --> Validation["Whole-candidate validation"]
    Project --> Timeline["Timeline of measures"]
    Project --> Score["Optional score"]
    Score --> Tree["Part, staff, voice, event, note"]
    Tree --> Values["Typed IDs, measure-relative time, spelled pitch, fingering"]
    Values --> Rational["Checked rational"]
    Project --> Views["Notation, TAB and attack views"]
    Project --> Edits["Fret and written-pitch proposals"]
    Edits --> Instrument["Tuning, frets, capo, transposition"]
    Edits --> Spelling["Key-signature spelling"]
    Tests --> Beat["BeatPosition"]
    Beat --> Frame["Absolute frame"]
    Tests --> Block["block_offset"]
    Block --> Local["Block offset"]
```

This library has no third-party Cargo dependencies. Its [edit draft](../../crates/project-core/src/draft.rs) is one type in private modules, one for each family of commands. The [split evidence](../compatibility/editing-core-split.md#responsibilities) lists them.

Measure-relative offsets have no frame conversion. The unsigned absolute-time conversion applies only to an absolute `BeatPosition` and cannot locate a note within a measure.

## Planned dependency direction

**Proposed** · An arrow means the caller depends on the contract at the arrowhead. Boxes describe responsibilities. Create packages when the first working path needs them.

```mermaid
flowchart LR
    Shell["Desktop shell"] --> Project["Rust project service"]
    Shell --> Notation["Notation adapter"]
    Shell --> Supervisor["Native supervisor"]
    Bridge["External MCP adapter"] --> Attachment["Versioned attachment protocol"]
    DesktopAdapter["Desktop IPC adapter"] --> Attachment
    DesktopAdapter --> Project
    InApp["In-app AI adapter"] --> Project
    Project --> Gates["Shared grants and execution gates"]
    Project --> Candidates["Immutable candidate versions"]
    Candidates --> Core["Safe project core"]
    Project --> Jobs["Bounded studio jobs"]
    Jobs --> Compiler["Playback compiler"]
    Jobs --> Supervisor
    Supervisor --> Protocol["Audio protocol"]
    Project --> Storage["Project storage"]
    Project --> Compiler
    Storage --> Core
    Compiler --> Core
    Project --> Core
    Notation --> Renderer["Renderer"]
    Host["Native helper"] --> Protocol
    Host --> ABI["Reviewed C ABI"]
    Host --> JUCE["JUCE adapters"]
    ABI --> Runtime["Plan runtime"]
```

Process communication uses versioned messages. Rust and C++ in one executable use the narrow ABI. The renderer consumes a projection from the shell. Its object types never enter the core. The diagram does not require the desktop and bridge to share memory or link each other's binaries.

The Rust service owns authorization, command validation, candidate publication and the single main history for every adapter. Studio jobs use that service when deriving the next candidate. Model and optional voice adapters translate intent and never grant themselves permissions or write project state. The exact in-app model runtime and provider remain open.

AI3 uses qualified VST3 operations on separate candidate instances. AI4 requests stopped exclusive rendering through the supervisor and keeps measurements and A/B audio local. AI5 adds separately qualified delivery adapters through the [disclosure gate](16-security-boundaries.md). No model, network, analysis or job scheduler dependency enters the device callback or safe core.

See [process ownership](08-processes-and-threads.md) for runtime placement and [the integration order](../development.md#integration-order) for build sequencing.
