# Too Loud documentation map

Start at the [current checkpoint](development.md#current-checkpoint). The product is **Too Loud**, an AI-first professional DAW for macOS and Linux. [macOS on Apple Silicon takes priority](development.md#platform-priority). Windows is an optional future port. The [handoff](../LIBRECOMPOSE_START_EN.md) gives the product context and naming status. [AGENTS.md](../AGENTS.md) gives the working procedure.

Open the [architecture diagrams](architecture/README.md) to trace a note, take or proposal through the planned system. The [roadmap diagrams](architecture/17-development-roadmap.md) show how the packages fit together.

Try the GP7 exercises for [rhythmic grouping and a blank ending](compatibility/gp-beaming.md) and [a short instruction on a beat](compatibility/gp-beat-text.md).

Follow [upstrokes and downstrokes](compatibility/gp-pick-stroke.md) through a fret change, Save and reopening.

Follow the [two-note chord exercise](../apps/desktop/README.md#play-the-two-notes-of-an-imported-chord) through import, editing and export.

Try a [ghost note, harmonic or picked tremolo](compatibility/fretted-techniques.md) on one string of a chord.

Try [local MIDI and MusicXML export](compatibility/score-export.md) to compare a performed file and the written score.

Start with [writing a bass line](compatibility/standard-bass.md), [editing a second voice on another guitar](compatibility/gp-ensemble.md), [playing a repeat](compatibility/repeat-sections.md), [changing an existing bar](compatibility/bar-context.md), [opening a GP7 bend](compatibility/gp-bends.md), [a bend and release](compatibility/bend.md), [sounding vibrato](compatibility/vibrato-preview.md), [following a GP7 slide across a bar line](compatibility/gp-transitions.md#follow-a-phrase-across-the-bar-line) or [choosing a meter for new bars](compatibility/measure-session.md#insert-several-blank-bars). Try [slides, Hammer-on and Pull-off](compatibility/fretted-transitions.md), [imported vibrato](compatibility/gp-vibrato.md) and [compound meter practice](compatibility/practice-click.md#count-into-98-or-128). See [written vibrato on a single tone](compatibility/note-vibrato.md) and [tremolo-bar vibrato on a whole attack](compatibility/tremolo-bar-vibrato.md). For dynamics, see [written signs and preview levels](compatibility/written-dynamics.md). For project credits see [Song information](compatibility/song-information.md). Start with [Follow playback](compatibility/playback-follow.md) or [one chord in the editor](../apps/desktop/README.md#shape-one-note-in-a-chord). Trace a fretted articulation through [import](compatibility/articulation-import.md), [score rules](compatibility/fretted-articulation-core.md), [session](compatibility/articulation-session.md), [controls](compatibility/articulation-window.md), [drawing](compatibility/articulation-rendering.md), [plan](compatibility/articulation-playback.md), [sound](compatibility/articulation-sound.md) and [storage](compatibility/articulation-storage.md). For empty endings see [blank measures](compatibility/gp-blank-bars.md).

For the local practice editor, follow [the visible bar target](compatibility/bar-action-scope.md), [range playback](compatibility/loop-range.md), [position anchors](compatibility/preview-position.md) and [linked playhead](compatibility/score-playhead.md). Trace Palm mute through [import](compatibility/palm-mute-import.md), [core](compatibility/palm-mute-core.md), [session](compatibility/palm-mute-session.md), [window](compatibility/palm-mute-window.md), [storage](compatibility/palm-mute-storage.md) and [preview](compatibility/palm-mute-playback.md).

## Which document answers which question?

| Question | Authority | Update when |
|---|---|---|
| What works in this checkout? | The [project core](../crates/project-core/src/lib.rs), [studio service](../crates/ai-studio/src/lib.rs), [desktop editor](../apps/desktop/README.md) and [headless audio components](architecture/02-module-dependencies.md#current-workspace). See the [dated evidence](compatibility/). | Behavior or tested environment changes |
| What should I work on next? | [Development plan](development.md) | Starting, pausing, blocking or verifying work |
| Which platform takes priority? | [Platform priority](development.md#platform-priority) and [ADR 0006](adr/0006-platform-priority.md) | Platform priorities or acceptance criteria change |
| What must the implementation preserve? | [ADR 0003](adr/0003-foundations.md) for the foundation, [ADR 0004](adr/0004-ai-studio.md) for studio control, [ADR 0005](adr/0005-project-history.md) for session history, saved versions and recovery and [ADR 0007](adr/0007-device-period-handoff.md) for the handoff of a device period | A decision changes, with reason and replacement tests |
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
| [UI-01–UI-08](plan/ui.md) | Desktop window, score navigation, transport, palette, inspector, tracks, page presentation and [delivery order](development.md#desktop-ui-work-queue) |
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
| 23 December | [ADR 0007](adr/0007-device-period-handoff.md) and [the A2a evidence](compatibility/a2a-dry-first-handoff.md). How a take survives an effect that fails, with a synthetic device on Linux. |
| 23 December | [AI1 grant and shutdown follow-up](compatibility/ai1-bounded-work.md#follow-up-on-narrowing-and-shutdown). Rechecks at selection, audition and approval, plus job termination. |
| 25 December | [A3 dispatch](compatibility/a3-linear-dispatch.md), [A1a playback](compatibility/a1-score-plan.md), [A5a capture](compatibility/a5a-checked-writer.md) and [P1a history](compatibility/p1-saved-score.md). Linux component evidence for generated inputs and local project custody. |

The [audit index](research/audit-index.md) maps public evidence to complete reports in the local archive. The historical reports preserve their original paths. Some links point into the original machine, audit scratch directories or upstream checkouts. Use the relative links in this index to navigate a standalone copy. The [reference pins](research/probes/README.md) identify optional inputs for repeating individual probes. Research commands can have special prerequisites. Read the relevant procedure before running one.
