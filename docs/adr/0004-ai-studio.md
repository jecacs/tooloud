# 0004 — AI control of a studio session

20 December 2026 · Accepted product direction and engineering boundaries · [Delivery order](../development.md#ai-studio-delivery) · [Acceptance tests](../plan/ai-studio.md) · [Diagrams](../architecture/07-ai-and-mcp.md)

## Decision

A musician can delegate a musical result. For example, “Keep my guitar, write bass, drums and keys, try my compressor, listen to the chorus and revise it. Let me keep only the drums and bass.” The result must remain editable in the normal score, TAB, timeline and mixer. The same design must handle a session made entirely of recordings.

Provide two entry points, an external agent such as GPT over MCP and an agent in Too Loud. Both use the same Rust application operations as the desktop. Keep the workstation usable offline with neither agent connected. A planner chooses musical actions. The workstation owns their meaning, validation, execution, limits and evidence. No model is in the device clock, plugin processing or recording path.

This decision extends [0003](0003-foundations.md#commands-and-durable-identity) without changing M0.1. It supersedes three **scope limits** as the indicated packages arrive.

| Earlier boundary | Retained default | Extension and required test |
|---|---|---|
| D-08 and B1 cover reviewed proposals | The desktop approves the exact change to the main project | [AI1](../plan/ai-studio.md#ai1) may iterate on an isolated version without a prompt per edit. Prove cancellation, concurrent edits and one undo after selective acceptance. |
| D-06 and B2 restrict external sound to authorized dry sources | No processed audio or derived information leaves on a dry grant | [AI5](../plan/ai-studio.md#ai5) adds a separate qualified disclosure path. Prove the origin of every contributor, reject unknowns and repeat hidden-marker tests on cached results. |
| [0001](0001-project-and-engine.md#conflicting-operations) leaves recording outside the first tools | An edit, render or job cancellation can never interrupt a take | [AI6](../plan/ai-studio.md#ai6) permits explicitly delegated local transport and capture. Prove a bounded take even after disconnection and no duplicate on a lost start reply. |

Package names describe delivery steps. They require no new process per capability, separate project database, second history or general-purpose scripting endpoint. The exact model, remote connection, permission preset names and qualifying hardware remain open. No route is enabled by this record.

## One service and three kinds of effect

The desktop issues and revokes grants. A local bridge, built-in planner or voice adapter can request an action. None can issue its own grant, invoke the approval path or bypass project policy. Start with a paired local stdio client. For a hosted client that cannot launch a local process, qualify a separately authenticated, revocable connection to the same attachment. Do not expose the native IPC endpoint or rely on a hosted client seeing local files. A remote model behind an in-app window is still an external destination.

For each new musician action add a typed operation, or record why it is deliberately unavailable to an agent. Publish a filtered capability list by client, project, version, runtime state and grants. Recheck each call. Test the same operation through desktop and both adapters where supported, including denied, stale and busy results. An action hidden by the UI still needs a service-side check.

| Effect | Owner and examples | Observable result and recovery |
|---|---|---|
| Project edit | Rust validates note, TAB, drum, clip, comp, VST3 target, send, automation and master commands | Diff, diagnostics and affected IDs. Staging leaves main intact. One approved batch updates main once and has one undo. |
| Live action | The local transport and recorder schedule seek, play, arm, punch, capture and stop against acknowledged state | Session, device epoch, operation, status, actual frames and take. Only an explicit permitted action or the local safety policy changes transport. Undoing attachment leaves recorded media intact. |
| Job or release of data | Application workers render, analyze, run inference and export. The service authorizes delivery separately | Job ID, progress, evidence, cancellation and scoped artifact or error. A file write or disclosure has its own effect and cannot be undone by score history. |

Use stable IDs and exact half-open ranges. Resolve names like “last chorus” against the granted snapshot and its performance occurrences. Return choices on ambiguity. A request to change one pass cannot edit a shared written note across both passes without wider scope. Treat filenames, score text, plugin labels and model output as untrusted data.

## Run contract

Begin with in-memory Rust values. Define a wire schema at the first adapter boundary. The following fields are logical requirements, independent of serialization.

| Record | Bound values |
|---|---|
| Task and grant | Principal and attachment, project lineage, task ID, allowed actions and targets, protected ranges, work version, expiry, generation and cumulative limits. Separate read, edit, parameter, render, transport, capture, export and disclosure scopes. |
| Request | Task and operation IDs, expected main or work revision, action and canonical arguments, relevant device or sound identity. A transport request ID is insufficient for deduplication. |
| Work version | Immutable base, version ID and monotonic work revision, validated resulting changes and reserved IDs, service-recorded dependencies and references to authorized sources and acknowledged sound state. |
| Evidence | Exact version and render identity, method, measured values and units, data destination if any, comparison, unresolved constraints and stop reason. Expose only authorized fields. |
| Result | Scope-checked status, diagnostics, affected IDs, job or take ID and receipt with live epoch or durability. Distinguish conflict, denied, busy, unsupported, expired, cancelled, incomplete and unknown outcome. |

1. Translate the request into protected material, allowed changes, a comparison passage and success criteria. Show bounds for elapsed time, actions, versions, render frames, concurrent work, data volume, model requests and applicable cost. Refuse an unbounded paid step if the selected adapter cannot enforce its budget. Charge reservations across retries and reconnects. A client cannot reset counters by changing IDs.
2. Run only on an explicit grant. Check current generation and remaining limits at admission, dispatch, serialized mutation, native activation and each delivery. Reject late responses from another generation. A task may pause for a choice or resource. A busy response schedules no implicit edit, capture or retry.
3. Show progress, remaining budget, candidate differences and local cancel. On cancel or expiry fence new effects, stop owned jobs, discard partial outputs and release worker state. Retain the last safe local candidate for inspection. Further work needs valid scope. A committed result retains its receipt. Completed disclosures cannot be recalled.
4. After identity and authorization checks, look up a prior operation before rejecting an old revision. Bind its digest to action, target and arguments. Identical retries return the existing outcome, changed arguments conflict. An ambiguous outcome requires reconciliation. Never replay a write to find out whether it happened. P1 persists applicable changes and receipts together. A lost process epoch, restored copy or restart cannot silently renew authority.

## From an idea to one edit

Fork an immutable M0.4 candidate inside the Rust service. Share unchanged subtrees and reference source media. Each successful batch creates a work revision. Iterations leave the active project, its undo stack, the live processors and original takes unchanged. A part is ordinary editable music, with a single source for notation, TAB and playback. Maintain distinct performance clips only when the musician explicitly requests that conversion.

On acceptance compute the delta against its base. Build a **new candidate** for any subset, including required part creation, routing or supporting automation. Show missing dependencies and let the musician choose. Revalidate it against current main without overwriting unrelated edits. Unknown dependencies require an unchanged revision. Invalidate sound evidence independently of musical validity. Re-render a changed selection before accepting it as heard. A clearly labelled score-only review remains possible for score edits.

The desktop approves that exact candidate. Check scope, dependencies, current audition and single-use identity together with publication. Update main in one transaction. A successful document commit and a successful native activation are distinct. Prepare and validate the replacement while stopped. On activation failure keep the last acknowledged sound if safe, expose the mismatch, block stale playback or export and offer retry or undo. Never report that the heard result is live on a failed acknowledgement.

## Sound and listening

Use [P2](../plan/project-and-mcp.md#p2) snapshots and the [A6](../plan/audio.md#a6) exclusive idle worker. Load a separate matching instance for exploration. If a plugin cannot be safely instantiated or restored, mark tuning unsupported. A render during playback or recording returns busy. No parallel live and exploratory writes to the same processor.

- Discover the actual class, version, instance, buses, parameter IDs, exposed ranges, step counts, unit conversion, readback and automation support. Distinguish read-only controls, static writes and time automation. Use bounded verified parameters or a version-matched profile. Report unsupported controls explicitly. Never guess a knob from position, silently replace an instrument or install a plugin.
- Freeze source regions, score or performance, graph, mix, plugin states, rate, routing tap, occurrence, pre-roll, initialization, tail and settings for every render. Re-render after each change. Compare equal passages at matched audition level with peak protection. Preserve uncompensated values for measurements and export.
- Keep the best safe result. Stop on the stated goal, lack of progress, a failed constraint, cancellation or exhausted budget. Explain the last change and tradeoffs. A better measured ratio alone cannot establish listener preference.

| Evidence | Claim supported |
|---|---|
| Score and plan inspection | The new bass leaves a rest before the kick. |
| Local DSP on the actual render | The measured bass level changed by the reported amount in the specified window. |
| Delivery to a qualified model with a linked response | That particular route assessed the supplied excerpt. Test discrimination independently with hidden randomized controls. |
| Musician's A/B choice | The musician preferred this version for this passage. |

When a planner cannot receive audio, it can request an assessment by a separately authorized evaluator through the workstation. Check the recipient of the excerpt and the recipient of the findings independently. Name the actual evaluator. If audio delivery is unavailable, state which evidence was actually used. Test real model-driven revision separately from scripted measurement feedback. A URL, resource ID, transcript or accepted upload supplies no evidence of model listening.

## Disclosure

Keep raw input and plugin state local. B2 crops selected finalized dry channels before analysis or conversion. AI4 can evaluate processed sound locally without returning its metrics or decisions to a model. Any claim, ranking, follow-up command, image or summary derived from restricted audio can reveal it. Apply the same restrictions to those outputs, logs and caches.

AI5 needs a separate grant binding recipient, purpose, exact render or bounded set of renders, channels, time, data classes and limits. Verify **all** inputs including instrument material, sidechains, sends, returns, pre-roll, processor memory, prior input and tails. A selected time window alone proves nothing about those contributors. With unknown history, opaque state or a missing grant, withhold the result. A fresh render from authorized inputs under verified clean initialization may sound different. Label it as a restricted audition and never present it as the actual full mix. Recheck grants on cache hits and before each transfer. Qualify destinations independently, including local model adapters.

## Recording and delivery

The local musician can delegate a bounded session once. Bind allowed actions to selected tracks and inputs, device epoch, monitoring policy, transport generation, take or pass limits, start window, end position, maximum frames and expiry. Display arming and capture continuously. No fallback microphone. Require durable operation and take registration before admission. Schedule timing on the local device clock. An explicit stop targets the named active take. A delayed request cannot stop the next take.

On client loss, reject new commands. Continue an authorized take only to its pre-agreed local endpoint or earlier cap. Local Stop, explicit capture revocation or expiry ends admission and triggers bounded finalization. Desktop loss invokes the independent recorder watchdog. Never depend on a model round trip to stop. Preserve originals and report gaps. Recording grants never release audio. A closed take enters normal reconciliation and review. Edits reference it non-destructively.

Export requires a reviewed snapshot and a separately authorized local destination. Verify temporary output before final placement. Refuse replacement without an explicit overwrite decision. Neither export nor any studio preset grants network publication, arbitrary file access or supply-chain changes.

## Reference sounds

Use the same run for requests such as “dial in a rhythm tone like this song” or “match this keyboard texture”. Resolve a musical target, an allowed catalog of actual installed instruments and effects, a fixed performance and an optional authorized reference. Report feasibility from verified capabilities. Distinguish a style description from a measured comparison with supplied audio. Keep the player's performance constant across renders. A reference can guide the trial without entering the song, being sent to a provider or appearing in an export. [AI13](../plan/tone.md#ai13) checks guitar DI and keyboard MIDI separately.

## Music lessons

A musician can also delegate learning. “Listen to how I play this riff, show me what to change and teach me until I can play it.” The student chooses the goal. The lesson keeps the reference, the student's attempts and the teacher's proposed exercise distinct. Never repair the student's performance to improve the assessment.

**AI11** starts with a selected finalized take. Compare observed notes, onsets or dynamics with a score occurrence or a stated goal. Distinguish reliable observations from interpretations. Offer a specific cue, a short playable exercise and another attempt. Derive exercises through the same score and TAB operations, outside the main arrangement until explicitly kept. Compare attempts under comparable conditions and explain what improved or remains uncertain. With no reference, coach observable consistency or a chosen skill without inventing a correct melody.

**AI12** introduces a separate live practice permission. Earlier rules requiring durable registration apply to recording media. Live practice is a bounded, volatile local input consumer with no take, journal, project attachment, persistent audio cache or model stream. The musician explicitly selects the input, duration and feedback mode. The device only hands off bounded frames. When recording is independently active, dry capture always has priority. Drop practice work with a visible gap or refuse concurrent practice if isolation is unproven. Neither practice nor recording grants the other.

Keep the live path local, with a visible indicator and immediate local stop. Expiry, revocation, project or device change and loss of its controlling session stop monitoring and clear buffers. An independent recording follows its own policy. A lesson planner can receive only separately authorized evidence. A remote assessment of recorded audio uses a finalized selection and the normal disclosure gate. Keep progress local and opt-in. See the [lesson tests](../plan/practice.md).

See [AI1–AI10](../plan/ai-studio.md) for studio acceptance examples and the [decision register](../development.md#decisions-and-failure-responses) for unresolved choices.
