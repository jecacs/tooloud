# Too Loud architecture

[Start here](../../README.md) · [Current assignment](../development.md#current-checkpoint) · [Engineering decisions](../adr/0003-foundations.md) · [Studio control](../adr/0004-ai-studio.md) · [Project history](../adr/0005-project-history.md) · [Device periods](../adr/0007-device-period-handoff.md) · [Dependency map](17-development-roadmap.md)

Too Loud targets [macOS on Apple Silicon first](../development.md#platform-priority) and Linux x86_64 second. A Windows port is optional. The planned workstation lets musicians write scores and TAB, record performances, delegate studio work over MCP or to an in-app assistant, and finish a master. The [Rust core](../../crates/project-core/src/lib.rs) holds the complete M0 core (project model, linked projections, command service, proposals, exact step-tempo maps and clip placement), the S1 multi-instrument score model and structural commands, and the work versions of AI1. The [studio service](../../crates/ai-studio/src/lib.rs) around it holds the runs of AI1 with their rights, limits and jobs. It is tested with a scripted caller and a mock sound. The [audio handoff](../../crates/audio-handoff/src/lib.rs) owns one device period for A2a, tested with a synthetic device and effect. The [local editor](../development.md#current-checkpoint), [headless audio host](../compatibility/a1-score-plan.md), [capture fixture](../compatibility/a5a-checked-writer.md) and [project writer](../compatibility/p1-saved-score.md) have separate evidence. Diagram labels identify the scope of each design or implementation.

## Read the status before the arrows

| Label | Meaning |
|---|---|
| **Implemented** | Present in product source. Check the linked tests for its limits. |
| **Accepted** | Engineering direction for the indicated scope. Implementation still needs the checks in the plan. |
| **Proposed** | A candidate design or later release scope. |
| **Open** | A choice that needs measurements or an owner decision. |

Arrows show data or transitions unless the page specifies dependencies. Logical boxes are responsibilities. Only the [runtime map](08-processes-and-threads.md) discusses their process placement. Diagrams use standard Mermaid fences. Their labels and adjoining text remain readable in a plain text editor. No diagram tool is needed to build the Rust core.

## Follow one musical idea

1. **Write** an open E on the first guitar string. The [project model](03-project-domain.md) gives it one ID. [Notation and TAB](04-score-and-notation.md) present it as written E5 and fret 0. The sounding note is E4.
2. **Hear it twice.** In the [repeat fixture](05-time-and-transport.md) the note occurs on both passes of bar 2. Playback has two attacks. The score still has one note.
3. **Record** across both passes. [The recorder](10-recording-pipeline.md) owns the source. [Recovery](13-storage-and-recovery.md) also finds a closed take whose attachment was interrupted.
4. **Compare** two proposed fret edits. [The desktop](07-ai-and-mcp.md) lets the musician hear the mix locally. A one-pass grant cannot change the shared note on both passes. [Undo](06-command-system.md) restores the musical content without rewriting the take.
5. **Develop an arrangement.** Keep that guitar intact. Ask for drums, bass and keys, try [VST3 settings](11-plugin-hosting.md), [evaluate a render](07-ai-and-mcp.md#listen-measure-and-improve-locally) and keep just the rhythm section. The [studio tests](../plan/ai-studio.md) carry this pattern into recording, editing, mixing and delivery.

The first four steps follow the [future integration trace](../research/final-audit.md#end-to-end-acceptance-trace). The [first task](../plan/core.md#m01-acceptance) ends after constructing and validating one in-memory note. It uses bar 1, without repeats.

## Diagram directory

| Page | Question |
|---|---|
| [01 · System overview](01-system-overview.md) | What enters and leaves the workstation? Who owns a change? |
| [02 · Module dependencies](02-module-dependencies.md) | Which code exists today? Which way should dependencies point? |
| [03 · Project domain](03-project-domain.md) | Which IDs survive a new revision? What can snapshots share? |
| [04 · Score and notation](04-score-and-notation.md) | How can a note be structurally valid but difficult to play? |
| [05 · Time and transport](05-time-and-transport.md) | How do written bars become performance occurrences and frames? |
| [06 · Commands](06-command-system.md) | Which edits invalidate a proposal or its audition? |
| [07 · AI and MCP](07-ai-and-mcp.md) | What can each agent change, hear and revise? Who approves the result? |
| [08 · Processes and threads](08-processes-and-threads.md) | What can survive a DSP fault? Which platform tests remain? |
| [09 · Audio engine](09-audio-engine.md) | How does the device get output before a deadline? |
| [10 · Recording](10-recording-pipeline.md) | When may the writer report confirmed frames? |
| [11 · Plugin hosting](11-plugin-hosting.md) | How do we tune installed VST3 controls and compare a reference sound? |
| [12 · Mixer and routing](12-mixer-and-routing.md) | Where do tracks sum and how are parallel paths aligned? |
| [13 · Storage and recovery](13-storage-and-recovery.md) | How do session history, saved versions, unsaved work and take recovery interact? |
| [14 · Rendering and export](14-rendering-and-export.md) | When is an output safe to publish? |
| [15 · Desktop UI](15-desktop-ui.md) | How are stale geometry and rejected imports handled? |
| [16 · Trust boundaries](16-security-boundaries.md) | Which dry or processed data can a model receive? |
| [17 · Development roadmap](17-development-roadmap.md) | Which packages and external checks unlock each integration? |
| [18 · Practice and lessons](18-practice.md) | How can the teacher explain a mistake and compare attempts without saving live input? |

## Terms used across diagrams

- **Staff** owns the written music. A **view** projects it as standard notation or tablature (TAB). A **voice slot** identifies a rhythmic stream across measures.
- A **quarter** is the unit of musical time. **QPM** counts quarter notes per minute. A **frame** holds one sample per channel at a particular sample rate. Device, arrangement and source frames must be mapped explicitly.
- **Dry** means the original input before effects. **DSP** is digital signal processing. **PDC** aligns paths with different processor delays. Hardware input and output delay require separate measurements.
- **MCP** is the Model Context Protocol. A **grant** limits what an attached client may do. A **work version** is an isolated candidate based on an immutable revision. A **receipt** identifies the result of an operation and prevents duplicate changes on retry.
- **ABI** describes how native code exchanges values in one executable. **IPC** carries messages across process boundaries.

## Maintenance

Update the matching page and the [plan](../development.md) when a boundary changes. Check for an explicitly superseding decision before resolving a mismatch. Preserve historical audit evidence. Keep implementation status in the [checkpoint](../development.md#current-checkpoint), and test status in the [evidence record](../development.md#status-and-session-handoff).
