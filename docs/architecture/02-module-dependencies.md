# Module dependencies

[Architecture](README.md) · [Foundation contract](../adr/0003-foundations.md) · [AI studio decision](../adr/0004-ai-studio.md) · [AI studio plan](../plan/ai-studio.md) · [Workspace manifest](../../Cargo.toml)

## Current workspace

**Implemented** · The root Cargo workspace has six members. The audio host uses the safe handoff and consumes a playback plan derived from the project core. The studio service uses the same core through its public API.

**The project.** [librecompose-project-core](../../crates/project-core/src/lib.rs) owns the project. [librecompose-ai-studio](../../crates/ai-studio/src/lib.rs) is the application service for delegated work and uses the core's public API alone. This diagram shows the call surface available to their tests and examples.

```mermaid
flowchart LR
    Example["Scripted caller and musician"] --> Studio["ai-studio: runs, rights, limits, jobs, mock sound"]
    Studio --> Service["Command service: history, proposals, work versions"]
    Tests["Rust tests"] --> Service
    Service --> Draft["Edit draft"]
    Draft --> Project["Project snapshot"]
    Tests --> Project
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

**The device period.** [librecompose-audio-handoff](../../crates/audio-handoff/src/lib.rs) holds the rules between the callback of an audio device, the recorder and an effect that may fail. [librecompose-audio-handoff-process](../../crates/audio-handoff-process/src/lib.rs) puts the effect into a process of its own and holds the handoff’s `unsafe` code. [ADR 0007](../adr/0007-device-period-handoff.md) records why.

```mermaid
flowchart LR
    Device["Synthetic device"] --> Callback["Callback: one call for each period"]
    Callback --> Capture["Capture queue: dry frames, gaps, lease"]
    Capture --> Consumer["Capture consumer"]
    Consumer --> Writer["Standalone A5a fixture writer"]
    Callback --> Exchange["Exchange: one offer, one deadline"]
    Exchange --> Region["Region of atomic words"]
    Worker["Worker: A3 controlled processor chain"] --> Region
    Host["Audio host: A1a score controller"] --> Worker
    Host --> Plan["Playback plan"]
    Plan --> Core["Project core"]
    Control["Control: takes, generations, hang rule"] --> Capture
    Control --> Exchange
    Process["audio-handoff-process: mapped region, worker process, proof of its end"] --> Region
    Process --> Control
    Fixture["A5a process test only"] -.-> Process
    Fixture -.-> Writer
```

The root workspace has no third-party Cargo dependencies. The core learns of a run through its grant. The studio uses its caller’s clock and worker reports, with no thread, device, file or network access of its own. The [capture fixture](../../crates/capture/README.md) and [project writer](../../crates/project-io/Cargo.toml) build with separate lockfiles.

The core's [edit draft](../../crates/project-core/src/draft.rs) is one type in private modules: one for each family of commands, one that finishes every batch and, since AI1, [one](../../crates/project-core/src/draft/names.rs) that reads off what a command names before it runs. The [split evidence](../compatibility/editing-core-split.md#responsibilities) lists the modules as the split left them.

Measure-relative offsets have no frame conversion. The unsigned absolute-time conversion applies only to an absolute `BeatPosition` and cannot locate a note within a measure.

## Desktop beside the workspace

**Implemented** for [S2 and later local editor checkpoints](../development.md#current-checkpoint) · The desktop has its own packages and lockfiles. It uses a local Web Audio preview and the project writer. The headless Rust host and capture fixture run independently. An arrow means that the caller knows the contract at the arrowhead.

```mermaid
flowchart LR
    Editor["apps/desktop/src: caret, selection, gestures"] --> Contract["Projection and geometry records"]
    Editor --> Calls["Open, read, overview, submit, preview, project, six import operations and local score export"]
    Adapter["packages/notation-adapter: drawing, places, hit test"] --> Contract
    Adapter --> Renderer["alphaTab"]
    Native["apps/desktop/src-tauri: native window"] --> Calls
    Browser["Development server"] --> Calls
    Calls --> Session["apps/desktop/session: one service per live document"]
    Fixture["Scripted Rust caller"] --> Local["Scoped read and refret proposals"]
    Local --> Session
    Trusted["Trusted Rust review and approval"] --> Session
    Session --> Core["project-core"]
    Session --> Plan["playback-plan"]
    Session --> Storage["project-io"]
    Session --> Import["Supervised Linux import worker"]
    Import --> XML["Rust MusicXML and MXL reader"]
    Import --> GP["Headless Guitar Pro reader"]
    GP --> Renderer
    Session --> Files["Reviewed MIDI or MusicXML output"]
```

- The [session](../../apps/desktop/session/src/lib.rs) owns one `CommandService` per open document. The [local refret exercise](../compatibility/b1-local-refret.md) borrows that document in Rust without extending the window's call list. It turns identities into names, exact times into text and a run of measures into a projection. It knows no window system, so the native window, the browser preview and the tests run the same code.
- The [local score export](14-rendering-and-export.md#local-score-files) uses the written project for MusicXML and the performed plan for MIDI. File placement requires a separate local destination and explicit approval. The development server supplies no export grant.

- The [editor](../../apps/desktop/src/editor/editor.ts) holds a caret, a selection and a queue. It [checks projection and caret data](15-desktop-ui.md#one-gesture-at-a-time) from Rust, which owns the editable music.
- The [notation adapter](../../packages/notation-adapter/src/contract.ts) owns the alphaTab drawings and exports its own geometry contract. The separate [Guitar Pro reader](../../apps/desktop/import/read-gp.mjs) uses the same pinned package headlessly. Its GP5 checks wrap `readNote` and `readVoice` before the importer produces source records. MusicXML and MXL use the Rust path. The Rust session validates what it can adopt into the project.
- A drawing renderer change leaves the Guitar Pro reader dependency in place. The [alphaTab upgrade checks](../compatibility/s2-desktop-editor.md#what-the-adapter-takes-from-inside-alphatab) cover both mounted editor behavior and the Linux GP5 and import-profile tests.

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
