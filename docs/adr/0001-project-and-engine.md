# 0001 — One editable project, isolated audio execution

> The [19 December foundation record](0003-foundations.md) supersedes conflicting prototype choices below. [ADR 0004](0004-ai-studio.md) extends agent control. The [current license](../../LICENSE) supersedes the earlier project license choice for new material. This document retains the original evidence.

16 December 2026 · Working decisions for the first prototypes

The owner selected Linux and macOS, Rust, JUCE and AGPLv3. The [studio direction](../research/studio-architecture.md) and [agent workflow](../research/ai-first-mcp.md) put recording, production and MCP in scope from the start. They supersede the recording deferral in the [original brief](../archive/brief-2026-11-03.md). The decisions below guide development. Only the small timing primitive is implemented in the workspace.

## One source of musical truth

The desktop owns the Rust project, its command queue and undo history. Score parts, audio tracks, takes and mixer channels have independent identities. A track can contain only audio. A piano part can have two source staves driving one instrument. One guitar staff feeds both notation and TAB. Preserve written spelling, transposition, sounding tuning, capo and chosen string/fret. String 1 is the highest full-length string in the project. Adapt numbering at the format boundary.

Human and agent edits use the same validated transactions. A proposal is an immutable candidate against a specific project and revision. Accept only the reviewed content and snapshot, including the relevant mix, plugin and take versions for an audition. An accepted batch creates one undo step. A stale base or invalid member fails atomically. Undo creates a newer revision. Check operation identity before a stale-revision check on a retry so a lost response can return the original result. Reject changed arguments under the same ID. Recheck authorization before returning any result.

An external MCP client launches a small local stdio bridge. Connect to a particular desktop instance and project using authenticated local IPC. Closing the project disconnects the bridge. Grant bounded score reads, proposals, edits and audio release separately. A stem grant excludes the rest of the mix. Keep live inputs, record arming, monitoring, installation and publication outside the first tools. A client may send data off the machine. Display the destination and require consent before disclosing excerpts. Keep media, plugin blobs and secrets out of logs. Ordinary editing and recording work with the bridge absent.

## Time, sound and recording

- Compile rational quarter-note positions through a tempo map into performance occurrences and absolute frames at the negotiated rate. Round once after integrating segments. Dispatch in half-open blocks. A device counter stays monotonic across musical jumps. Keep source frames and source rate intact. A beat anchor moves with tempo, a time anchor retains elapsed time. Stretching requires its own operation.
- Use one native helper with JUCE's device clock for the initial experiment. Rust prepares the plan outside processing. Activate a matching project, graph, instance set and plan only after acknowledgement. Start with stopped, quiescent changes. The JUCE message thread manages plugin lifecycle, state and editors. Retire resources away from callbacks. A separate scanner process has a deadline per candidate.
- Application callbacks use prepared memory and bounded queues. No file access, IPC waits, logging, model calls, allocations or blocking locks. Drop obsolete telemetry. A critical event overflow requires a safe stop with diagnostics. A capture overflow must surface the exact gap. Preserve prior audio and flag the take as incomplete.
- Copy dry inputs before optional DSP. Register take identity, channels, position and latency correction before capture. The writer confirms successful writes and sync before advancing durable progress. Verify close. A helper crash can still interrupt capture. Test isolation of dry capture from plugin failure before promising continuity.
- Use a project directory with a versioned manifest, score, mix, opaque plugin state, append-only media, recovery journal and disposable caches. Replace metadata atomically against a coherent revision. Preserve missing plugin state and identify stale autosave audio snapshots. Recover verified extents into a new file without changing the original. Reserve ZIP for explicit collection. This replaces the live ZIP proposal in §12 of the brief.

## Conflicting operations

The initial single worker can render exclusively only while idle. This narrows the [earlier export policy](../research/architecture-review.md) so an audition cannot disrupt a take.

| Request | First implementation policy |
|---|---|
| Read or propose while recording | Use an authorized immutable snapshot. Leave capture and live state alone. |
| Change score or topology during capture | Return busy. Keep the candidate for explicit revalidation after the take. Never auto-apply later. |
| Commit an edit needing a new plan during playback | Require transport stopped. An agent cannot implicitly stop playback. |
| Render an excerpt or export during playback or recording | Return busy without touching the worker. Allow separate rendering later only with independently owned state. |
| Start transport during exclusive export | Serialize access. Return busy until completion or explicit cancellation restores the worker. |
| Cancel a job | Only cancel that job. Discard its incomplete output and restore any exclusively borrowed state before releasing the worker. |

## Why these boundaries

A source and release recheck against the [pinned research trees](../research/probes/README.md) led to these prototype choices.

| Evidence | Decision and reason to revisit |
|---|---|
| [JUCE 9.0.7 graph](https://github.com/juce-framework/JUCE/blob/9.0.7/modules/juce_audio_processors_headless/processors/juce_AudioProcessorGraph.cpp#L1197-L1298) inserts delays when paths join. The offline impulse probe agrees for parallel mono paths. | Use graph delay compensation alone for this topology. Check sends, buses, sidechains and changes in reported latency before expanding it. Measure physical loopback independently. |
| [JUCE event conversion](https://github.com/juce-framework/JUCE/blob/9.0.7/modules/juce_audio_processors_headless/format_types/juce_VST3Common.h#L1256-L1325) keeps sample offsets, caps input at 2,048 messages per conversion and sets note IDs to −1. | Check density including note-offs before dispatch. Test overlapping equal keys and adjacent reattacks. Keep occurrence identity in Rust. |
| [JUCE writer](https://github.com/juce-framework/JUCE/blob/9.0.7/modules/juce_audio_formats/format/juce_AudioFormatWriter.cpp#L251-L324) drains buffered samples without checking underlying write results. [Ardour](https://github.com/Ardour/ardour/blob/9.11/libs/ardour/session.cc#L8194-L8223) separately logs pending capture information. | Require checked writer progress and recovery tests. A successful enqueue proves only queue acceptance. |
| [Tracktion input queue](https://github.com/Tracktion/tracktion_engine/blob/c942622832932beac381070d1e681441c8a4947e/modules/tracktion_engine/playback/devices/tracktion_WaveInputDevice.cpp#L1857-L1897) has locks and a fallback allocation. Its [Edit](https://github.com/Tracktion/tracktion_engine/blob/c942622832932beac381070d1e681441c8a4947e/modules/tracktion_engine/model/edit/tracktion_Edit.h#L16-L67) already models a DAW session. | Compare a derived Edit with the JUCE baseline before growing custom DAW machinery. Reject a second user history, lost timing, unreliable rebuild or unbounded capture behavior. Choose one production engine. |
| [alphaTab 1.9.0](https://github.com/CoderLine/alphaTab/blob/v1.9.0/packages/alphatab/src/importer/MusicXmlImporter.ts#L3137-L3147) applies transposition during import and [reverses string numbers](https://github.com/CoderLine/alphaTab/blob/v1.9.0/packages/alphatab/src/importer/MusicXmlImporter.ts#L3951-L3964). [Note bounds](https://www.alphatab.net/docs/features/interact/bounds-lookup/) are opt-in. | Test import and layout separately. Never transpose twice. Compare Verovio if blank entry or linked-view hit testing fails. Tauri 2 and TypeScript remain candidates pending [sidecar](https://v2.tauri.app/develop/sidecar/) and WebView tests. |
| [rmcp 3.15.0](https://github.com/modelcontextprotocol/rust-sdk/blob/rmcp-v3.15.0/crates/rmcp/src/model.rs#L168-L193) separates modern metadata from the last initialization-based version. [MCP versioning](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning) distinguishes both paths. | Exercise each supported client independently. A mock SDK exchange does not establish interoperability, audio forwarding, listening or transcription. |
