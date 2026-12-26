# Too Loud documentation map

Start at the [current checkpoint](development.md#current-checkpoint). The product is **Too Loud**, an AI-first professional DAW for macOS and Linux. [macOS on Apple Silicon takes priority](development.md#platform-priority). Windows is an optional future port. The [handoff](../LIBRECOMPOSE_START_EN.md) gives the product context and naming status. [AGENTS.md](../AGENTS.md) gives the working procedure.

Open the [architecture diagrams](architecture/README.md) to trace a note, take or proposal through the planned system. The [roadmap diagrams](architecture/17-development-roadmap.md) show how the packages fit together.

For the local practice editor, follow [the visible bar target](compatibility/bar-action-scope.md), [range playback](compatibility/loop-range.md), [position anchors](compatibility/preview-position.md) and [linked playhead](compatibility/score-playhead.md). Trace Palm mute through [import](compatibility/palm-mute-import.md), [core](compatibility/palm-mute-core.md), [session](compatibility/palm-mute-session.md), [window](compatibility/palm-mute-window.md), [storage](compatibility/palm-mute-storage.md) and [preview](compatibility/palm-mute-playback.md).

## Which document answers which question?

| Question | Authority | Update when |
|---|---|---|
| What works in this checkout? | Source and tests of the [project core](../crates/project-core/src/lib.rs), the [studio service](../crates/ai-studio/src/lib.rs) and the [desktop editor](../apps/desktop/README.md) plus dated verification evidence | Behavior or tested environment changes |
| What should I work on next? | [Development plan](development.md) | Starting, pausing, blocking or verifying work |
| Which platform takes priority? | [Platform priority](development.md#platform-priority) and [ADR 0006](adr/0006-platform-priority.md) | Platform priorities or acceptance criteria change |
| What must the implementation preserve? | [ADR 0003](adr/0003-foundations.md) for the foundation, [ADR 0004](adr/0004-ai-studio.md) for studio control and [ADR 0005](adr/0005-project-history.md) for session history, saved versions and recovery | A decision changes, with reason and replacement tests |
| How can musicians and developers use the work? | [Source license](../LICENSE) and [third-party notices](../THIRD-PARTY-NOTICES.md) | Terms, ownership or included material change |
| How should I write and review the code? | [Code quality guide](code-quality.md) | A recurring defect or measured constraint changes the engineering practice |
| What proves this package works? | The package specification below and the [shared example](development.md#shared-musical-example) | Acceptance criteria or interfaces change |
| Which renderer is under evaluation? | [ADR 0008](adr/0008-editor-renderer.md) and the [S2 review](compatibility/s2-desktop-editor.md#architecture-recheck) | Interaction, attribution or platform evidence changes |
| Which decisions still belong to the owner? | [Decision register](development.md#decisions-and-failure-responses) | The owner decides, or a proposed option changes |
| Why did we choose this direction? | [Final audit](research/final-audit.md) and its [verification notes](research/probes/final-checks.md) | New evidence warrants an addendum or superseding ADR |

The owner sets scope. The engineering baseline governs implementation within that scope. Where earlier documents disagree, use the rules explicitly superseded by ADRs 0003, 0004 or 0005 only as history. Resolve unexpected discrepancies against the current code, fixtures and the owner's instructions. Retain dated evidence even when a conclusion changes.

## Package specifications

| IDs | Work and ownership |
|---|---|
| [M0.1–M0.5](plan/core.md) | Rust domain, musical projections, commands, proposals, tempo and clips |
| [S1–S5](plan/editor.md) | Multi-instrument score, desktop shell, isolated import, interactive editing and integrated workspace |
| [A1–A6](plan/audio.md) | Plan compiler, device handoff, VST3, executor, transport, recording and rendering |
| [P1–P2 and B1–B2](plan/project-and-mcp.md) | Project persistence and sound snapshots, authorized MCP proposals and dry-source analysis |
| [AI1–AI10](plan/ai-studio.md) | Work versions, editable arrangement, VST3 control, feedback, model adapters, delegated recording, editing, mixing and delivery |
| [AI11–AI12](plan/practice.md) | TAB lessons, performance assessment, adaptive exercises and local live practice |
| [AI13](plan/tone.md) | Reference guitar and keyboard sounds on actual installed plugins |
| [M2.1–M4.4](plan/production.md) | Proposed arrangement, production, mastering, reliability and release work |

IDs stay stable when work moves earlier. For example, A3 establishes the dispatch contract before A1 integrates it. Use [the dependency table](development.md#integration-order) for sequencing.

## Evidence trail

| Date in 2026 | Read for |
|---|---|
| 3 November | [Original brief](archive/brief-2026-11-03.md). Earlier notation-first scope, assumptions and proposed milestones. |
| 16 December | [Architecture](research/architecture-review.md), [studio](research/studio-architecture.md), [AI and MCP](research/ai-first-mcp.md) and [ADR 0001](adr/0001-project-and-engine.md). The expansion to recording, production and AI-assisted composition. |
| 17 December | [ADR 0002](adr/0002-architecture-check.md) and [initial probes](research/probes/README.md). Timing, plugin state, recording and disclosure counterexamples. |
| 18 December | [Independent audit](research/audit-index.md#first-review), [39 risks](research/audit-index.md#registers), [owner options](research/audit-index.md#registers) and [12 experiments](research/audit-index.md#registers). |
| 19 December | [Re-audit](research/audit-index.md#re-audit), [claim corrections](research/audit-index.md#re-audit) and [summary](research/audit-index.md#re-audit). Challenges to the earlier remedies and the limits of individual experiments. |
| 19 December | [Final findings](research/final-audit.md), [working foundation](adr/0003-foundations.md) and [reproduction](research/probes/final-checks.md). The starting point for implementation. |
| 20 December | [Studio control](adr/0004-ai-studio.md), [delivery order](development.md#ai-studio-delivery) and [source terms](../LICENSE). These supersede earlier scope and licensing assumptions. |
| 20 December | [D-07 decision](adr/0005-project-history.md) and [M0.3 prompt](../LIBRECOMPOSE_START_EN.md#next-development-session). Session Undo/Redo, saved versions and recovery have distinct lifetimes. |

The [audit index](research/audit-index.md) maps public evidence to complete reports in the local archive. The historical reports preserve their original paths. Some links point into the original machine, audit scratch directories or upstream checkouts. Use the relative links in this index to navigate a standalone copy. The [reference pins](research/probes/README.md) identify optional inputs for repeating individual probes. Research commands can have special prerequisites. Read the relevant procedure before running one.
