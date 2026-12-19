# Project storage and MCP delivery

[Development plan](../development.md) · All work below is planned. Use [ADR 0003](../adr/0003-foundations.md#commands-and-durable-identity) for project authority and [ADR 0004](../adr/0004-ai-studio.md) for bounded tasks and live actions. Trace [approval](../architecture/07-ai-and-mcp.md), [storage](../architecture/13-storage-and-recovery.md) and [data access](../architecture/16-security-boundaries.md) separately. Add modules when their first checks need them.

## P1

**Outcome — a versioned project directory preserves musical meaning, media identity and committed operations.**

Prerequisites are M0.5, S1, the A3 description and A5a registration contract. Rust owns snapshots in `crates/project-core`. Proposed disk adapters live in `crates/project-io`, with original fixtures in `tests/fixtures/project`. Coordinate the take journal contract with A5. Apply [ADR 0002](../adr/0002-architecture-check.md#project-ownership-and-disclosure) throughout P1 and both bridge packages.

1. Enforce one writable project authority per project directory using a stable lock file independent of replaced manifests. Detect generation changes. Start with local filesystems. Verify aliases, competing writers, crash recovery and media path resolution. Define independent format versions, project identity, document revision and immutable snapshot content. Record parts, tracks, source media, sample rates, channel identities, clip anchors and import provenance. Keep generated caches disposable.
2. Compare SQLite WAL/FULL with a compact change journal on the same small edits, bulk transforms, interrupted upgrades and checkpoint pressure. Persist resulting changes, never rerun historical command code as recovery. Save new metadata and blobs before publishing a manifest generation atomically. Check writes, flushes and replacement results. Retain the previous usable generation on failure. Specify supported durability guarantees for each filesystem tested.
3. Persist successful operation IDs, argument digests and transaction results with the matching document change before reporting durable success. Test immediate exit after a reply and before Save. Keep live-only results scoped to the process epoch. Define receipt retention explicitly. Return an explicit unknown outcome for expired or uncertain receipts. Never execute an ambiguous retry. On sync failure stop durable acknowledgements and further writes, preserve the last confirmed state and offer recovery to a fresh destination. Keep explicit Save distinct from recoverable edits pending the save-model decision.
4. Define bounded loading, validated project-relative references, missing-media diagnostics and explicit external-media collection. Reject path traversal and unsupported major formats without overwriting them. Introduce migrations alongside versioned fixtures.
5. Reconcile all take registrations with durable link or disposition receipts, including closed but unattached takes. Test crashes on both sides of attachment and a subsequent undo. Never delete original media in M1. Recovery produces a separate file and preserves original media. Rebuild caches without changing project semantics.

Pass checks reopen the eight-bar example with identical note IDs, spelling, tempo, anchors and source digests. Inject failure before and after each publication boundary and recover either the old or the complete new generation. A committed retry returns its original transaction after restart. A changed payload fails. Migration and damaged-input tests report errors without partial document mutation. Deliver the schema, recovery contract, fixtures and filesystem-specific results.

**Extension contract.** At [AI4](ai-studio.md#ai4), persist saved candidate deltas, source and sound references, base versions, budget use and receipts under the same writer. Test recovery of a staged candidate without promoting it or restoring active credentials or grants. An ephemeral candidate lost with its process must return an unknown outcome. At [AI6](ai-studio.md#ai6), reconcile start and stop by operation, session and take identity before admitting a retry.

## P2

**Outcome — saves identify exactly which document and plugin state they preserve.**

Prerequisites are P1 and A4. Extend `project-io`, desktop project services and the native state protocol. A5 owns the audio writer. The project never edits live media files.

1. Bind state to the full 128-bit VST3 class identity, instance identity, version, bus layout, graph revision and audio-state revision. A path is a discovery hint. Preserve unavailable plugin blobs and replacement provenance.
2. Capture fresh state for explicit saves on the required native lifecycle thread. Serialize relevant mutations or reject stale replies and retry within a defined deadline. Publish only a coherent acknowledged snapshot. Distinguish confirmed, incomplete and unverified plugin state. A nonempty JUCE blob or successful IPC reply alone proves no plugin-level success.
3. Autosave the document without waiting indefinitely for a plugin. Show the last acknowledged sound revision and whether it is stale. If capture prevents a safe fresh-state request, preserve the take and report incomplete sound capture explicitly.
4. Restore the last acknowledged configuration after worker restart. Surface missing plugins, incompatible state, dirty preset changes and unrecovered changes. Reopen with editing available.

Pass checks change a preset, save, destroy the instance and restore a fresh one. Compare controlled processor parameters and output. Replace a plugin while an old reply is pending and prove its blob cannot attach to the replacement. Simulate timeout, worker exit, cancellation and interrupted publication. Preserve prior files and missing-plugin state. Deliver snapshot traces, recovery fixtures and platform results, with untested third-party state portability recorded.

## B1

**Outcome — an authorized client proposes edits. The musician commits them in the desktop.**

Prerequisites are M0.4 and S2. Implement the bridge in `apps/librecompose-mcp`, desktop authorization and project services in `apps/desktop/src-tauri`, and shared envelopes in `crates/ipc-protocol` when needed. This stage uses score data without live sound.

1. Bind stdio to one desktop instance and project lineage over authenticated local IPC. Pair in the UI with short private endpoint paths and checked peer identity. Revoke attachments on closure and reauthorize on reconnect. Deny access until granted. Grant bounded score reads and proposals separately. Disable text and audio release by default. Closing the project disconnects the bridge without selecting another project.
2. Expose context, passage, propose, discard and status. Commit on the trusted desktop approval action through the common Rust service. Do not expose a self-approval tool. [AI1](ai-studio.md#ai1) permits bounded work-version edits without granting main-project approval. [AI2](ai-studio.md#ai2) extends the B1 command vocabulary through the same checks. Include project, revision, operation and proposal identities. Treat filenames, score text and imported metadata as untrusted content.
3. Bind approval to the proposal ID, digest and server-recorded dependencies from [ADR 0003](../adr/0003-foundations.md#commands-and-durable-identity). Reuse of that proposal with a new request ID cannot commit it again. Reject stale, revoked, out-of-range and invalid batches atomically. One accepted proposal creates one undo step. Recheck authorization before returning cached results.
4. Preserve duplicate detection across bridge reconnects to the same application. Coordinate with P1 so committed receipts survive application restart. For any operation without a durable receipt, expose the application epoch and return an unknown outcome after its loss. Never retry an uncertain write automatically.

Pass checks propose fret 2 and fret 3 for `g1` at the same revision. Approve A once in the desktop, lose the status reply, reconnect and retrieve the same transaction. Reject B and changed arguments under A's operation ID. Undo restores fret 0 with a newer revision. Repeat with project close, grant revocation and concurrent manual edits. Test 2025-11-25 initialization separately from 2026-07-28 discovery and per-request metadata. Mark unsupported clients explicitly. Deliver protocol fixtures, error semantics and grant tests with logs free of credentials, lyrics, media and plugin blobs.

## B2

**Outcome — a musician compares proposed parts locally while a client receives only authorized dry-source analysis and, if qualified, excerpts.**

Prerequisites are B1, A5, A6 and S5. Extend bridge jobs and desktop audition services. A6 owns rendering. Keep analysis outside audio callbacks.

1. Freeze a render identity containing score, mix, plugin and take versions, occurrence, range, channels and dry/wet choice. Limit the first external path to explicitly granted ranges and channels of finalized dry sources. Under B2 keep processed stems, plugin state and full mixes local, including derived metrics and images. [AI5](ai-studio.md#ai5) separately qualifies processed results under the [disclosure contract](../adr/0004-ai-studio.md#disclosure). Plugin blobs remain local. Identify the receiving client and disclose that onward transmission may be unknown.
2. Add bounded render, local analysis, job status and cancellation. Cache by snapshot, settings, initialization and authorized history. Test the private marker in a delay tail from [ADR 0002](../adr/0002-architecture-check.md#project-ownership-and-disclosure). Crop before filtering, resampling, analysis and image generation. Check both edges with private markers. Never return wet output or its derivatives under a dry grant. Recheck grants and scope at delivery, including on cache hits. During playback or capture, exclusive rendering returns busy. Cancellation affects only its job. A missing plugin cannot silently substitute a stale bounce.
3. Return measurement units, windows, channels and algorithms. Provide capped audio content only through a supported path. Record preview conversion while retaining originals for measurement. Report silence, missing sources and analysis failure explicitly.
4. Test the guitar take with both fret proposals from M0. Render both locally while stopped, play each prepared result, inspect the changed passage, accept one, undo, save and reopen. A sound-state change invalidates an earlier comparison.

Pass checks retain a byte-identical take and deny unauthorized tracks. Cancel an analysis job during capture and separately cancel an exclusive render while transport is stopped. Test reconnect, rejected audio access and offline editing. Verify the measurement-only baseline. Qualify audio per host/model separately, recording exact versions and observed forwarding. Missing support blocks only that capability. Use a hidden synthetic listening test before any claim of model hearing. Transcription requires separate evaluation. Deliver a client capability matrix and a fallback that returns scoped measurements when audio delivery is unavailable.
