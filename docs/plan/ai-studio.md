# AI studio engineer

[Delivery status and dependencies](../development.md#ai-studio-delivery) · [Studio decision](../adr/0004-ai-studio.md) · [Agent architecture](../architecture/07-ai-and-mcp.md) · [Project and MCP](project-and-mcp.md)

A musician can ask GPT over MCP or an agent inside Too Loud to arrange a passage, tune installed plugins, compare the result, record a performance, edit it and prepare a master. Each route uses the same Rust project service and commands. An adapter never becomes a second editable session. Recording, editing and local comparison remain available offline without an AI account.

AI1 is [verified in memory](../compatibility/ai1-bounded-work.md). AI2–AI4 are planned through M1. M1 joins AI4 with B2 and the existing integrated studio checks. AI5–AI10 describe later product outcomes with proposed sequencing. [AI11–AI12](practice.md) teach from performances. [AI13](tone.md) turns song descriptions and authorized references into guitar and keyboard settings. The [delivery table](../development.md#ai-studio-delivery) owns status and direct dependencies. A mock can demonstrate an interface early, while package closure requires its real prerequisites and named evidence.

**Proposed permission presets**

| Preset | Available work |
|---|---|
| Assistant | Read only the granted score, selection and analysis. Reading does not grant proposals, transport, capture or media release. |
| Copilot | Prepare alternatives and explain their diffs for local review. |
| Engineer | Iterate inside a granted isolated work version, with bounded changes, analysis and private renders. Main-project publication still requires a separate local approval. |
| Session | Add separately granted transport and recording controls for selected inputs and a bounded session. It does not imply export or disclosure. |

These names are proposed UI defaults. The service enforces individual scopes rather than trusting a preset name. Bind every run to project lineage, adapter identity, immutable starting snapshot, allowed operations, parts, occurrences, ranges, input channels and expiry. Media destinations and their grants are separate. A plugin state blob, listening permission, recording permission and an export destination never substitute for one another.

**Shared fixture and implementation boundaries**

Extend the original [eight-bar example](../development.md#shared-musical-example), preserving its literal pitches, identities and frame expectations. Use 4/4 in G major, 120 QPM through bar 4 and 96 from bar 5. At 48 kHz, bar 5 begins at frame 384,000 and the passage ends at 864,000. Keep `g1` at sounding E4, first string open, and the bar 2 piano answer C4/E4 above C3. Add a four-string bass tuned to sounding MIDI 43, 38, 33 and 28, a drum kit with named kick, snare and closed-hat sounds, and eight declared harmony cells G, Em, C, D, G, Em, C and D. Preserve the existing riff and take. Put proposed accompaniment on separately identified parts.

| Harmony | Bass root and fingering | Rhythm guitar frets on strings 3, 2 and 1 | Guitar sounding MIDI |
|---|---|---|---|
| G | G1, MIDI 31, string 4 fret 3 | 0, 0, 3 | 55, 59, 67 |
| Em | E1, MIDI 28, string 4 fret 0 | 0, 0, 0 | 55, 59, 64 |
| C | C2, MIDI 36, string 3 fret 3 | 0, 1, 0 | 55, 60, 64 |
| D | D2, MIDI 38, string 2 fret 0 | 2, 3, 2 | 57, 62, 66 |

Use original generated dry signals with known frame markers and independent channel identities. Add a local controlled processor with stable parameter IDs for gain, low-shelf gain, threshold and output trim. Keep its transfer function, expected samples and parameter bounds independent of agent decisions. Store fixture rights, generator settings, seed, source digests and expected musical values together. Installed VST3 tests use a named user-installed instrument and effect, with exact class IDs and versions recorded separately from portable fixtures.

Keep musical validation and version diffs in the Rust project service. Put run scheduling, budgets and adapters in an application service outside the device callback. Reuse A6 render jobs, P2 state snapshots and B1 authorization and receipts. Introduce a module only when its first package needs it. Agree command, work-version, job and grant envelopes before assigning separate editors. Use synthetic headless runs for policy failures, then focused desktop, installed-plugin and client runs for their actual boundaries.

## AI1

**Request.** “Try two ways to finish these bars. Let me keep only the changes I choose.”

**Verified in memory** · [Evidence](../compatibility/ai1-bounded-work.md) · [Corrections after the architecture review](../compatibility/ai1-bounded-work.md#architecture-review-and-corrections), rechecked by the owner and published on 23 December 2026 · [How it works](../architecture/06-command-system.md#bounded-work-on-isolated-versions)

Depends on [M0.4](core.md#m04). Deliver in-memory work versions, run scopes and review through the existing proposal and command service. Exercise trusted local approval and cancellation headlessly here. Desktop controls can start with S2 and complete their integrated check in AI4. Persistence follows P1, without introducing a second project authority.

1. Fork an immutable candidate from the granted snapshot inside the project service. Give it a work-version ID, base identity, run ID and server-recorded dependencies. Stage changes only through common validated commands. Manual edits to the main project continue independently. Keep the candidate, diff and local main-project history distinct.
2. Grant reads, proposals, candidate edits and private jobs separately. Check scope before each action and delivery. Define a wall-clock deadline, maximum command count, maximum iterations, concurrent jobs and render frames. A portable test uses three iterations, twelve commands, one job at a time and a 30-second deadline. Inject a clock for deterministic expiry tests. A request cannot raise its own limits.
3. Expose a trusted local cancel action and observable run state. Cancellation and expiry block new actions and publication, cancel owned jobs and retain an inspectable partial candidate. A cancelled proposal cannot later approve itself. A commit already completed keeps its original receipt.
4. Return musical and parameter diffs with the affected occurrences for local selection. Build a fresh candidate from that selected diff, then validate structure, dependencies, scope and any claimed playability again. Reject a selection that breaks a tie, chord, required part or parameter dependency. Bind sound review to the exact selected result when sound exists.
5. On separate local approval, commit the reviewed selected candidate once through the serialized service. Record one transaction and one undo step. Recheck the latest main-project dependencies and authorization in that commit. Changed content, stale sound or a narrowed grant requires a refreshed review. Check every chosen command against the remaining rights both when selecting and when committing. A copy needs its source read and destination edit rights even if its proposal was prepared earlier.

**Pass.** Starting at fret 0, stage fret 2 and fret 3 without changing the main snapshot. Approve only the reviewed fret-2 diff through the trusted local call and retrieve its original transaction after a lost reply. Undo restores fret 0 at a newer revision. Reject a changed payload, reuse of a consumed proposal, out-of-range repeat occurrence, newly filled gap, revoked grant and a stale mocked sound identity. In the M0 fixture, selecting a chord tone without its required new event changes nothing. Repeat with a missing new part in AI2. Exceed each budget independently and verify no later command runs. Deliver deterministic command traces, complete before/after values, history assertions and headless selection/cancel tests. Use mocks for job cancellation and sound freshness without audio or a model.

## AI2

**Request.** “Keep my guitar riff. Add a playable bass part, rhythm guitar with TAB, drums and a quiet piano answer.”

Depends on AI1, [S1](editor.md#s1), [A1](audio.md#a1) and [B1](project-and-mcp.md#b1). Deliver editable arrangement proposals through a scoped extension to B1.

1. Read the selected score, declared harmony, instrument ranges, tuning and protected parts. Ask for a missing musical choice only when it prevents a valid proposal. Translate the arrangement into ordinary part, note, rest, chord, dynamic and fingering commands inside a work version. Preserve original IDs, clips and media.
2. Produce two alternatives for the eight-bar fixture. A uses half-note bass roots at local onsets 0 and 2, plus quarter-note guitar chords at 0 and 2. B uses three quarter-note roots followed by one declared approach note per bar, sounding MIDI 30, 35, 36, 30, 30, 35, 36 and 30 respectively. Its guitar chords start at 1/2, 3/2, 5/2 and 7/2 with length 1/2. Both use kick on beats 1 and 3, snare on 2 and 4 and eighth-note hats. Test an optional bar-8 fill separately. Keep the piano answer in bar 2. Add a separate two-staff keys part with a quiet half-note chord at onset 0 of bars 1 and 3–8. Use the table's three sounding guitar pitches as the right-hand voicing and the bass root one octave up as the left-hand note. Leave bar 2 free for the original answer.
3. Give bass and guitar real chosen fingerings within their instrument limits. Notation and TAB must resolve to the same notes and one playback attack. Keep drum sound identity independent of its MIDI mapping. Piano staves share one instrument. Expose unresolved harmony, unavailable articulations and unplayable demands before publication.
4. Exercise one hand-authored command batch and one adapter-produced batch through the same service. Compare semantic projections and deterministic A1 events. Allow manual edits to every generated part and discard either alternative without changing the base.

**Pass.** Check literal root pitches against the declared harmony, eight complete bars, valid durations, reachable bass/guitar frets, drum identities and one attack per source note. The original `g1`, piano answer, dry source digest and tempo map remain unchanged. Reject a batch containing a valid bass note followed by bar overflow without publishing the first note. Refuse an impossible fingering under a playable-result request, report unsupported drum mappings and invalidate a proposal after a relevant retune. Deliver fixture commands, independent expected events, diffs, edit/undo results and evidence from the B1 route. A scripted tool client can qualify commands before a generative model is connected.

## AI3

**Request.** “Use my installed guitar amp and compressor to make a tighter sound. Keep the current sound available.”

Depends on AI1, [A4](audio.md#a4) and [P2](project-and-mcp.md#p2). Deliver real parameter changes on isolated instances restored from acknowledged state. Preset selection alone does not complete this package.

1. Enumerate the installed plugin's full VST3 class identity, version, bus layout, stable parameter IDs, current values, units, step counts, valid ranges and read-only flags. Keep executable paths and opaque state local. Never infer a control from its display position or a familiar label alone.
2. Support versioned profiles for known plugins, mapping musical controls to verified parameter IDs, scales and bounds. Add a generic path for verified writable parameters with discovered metadata and readback. Unsupported controls stay unresolved. A profile for another version must fail or undergo explicit revalidation.
3. Restore a fresh isolated instance from the P2 snapshot while the worker is stopped and available. Apply proposed settings there, read back the effective values, capture the resulting state and attach it to the work version. Record bounded deltas and reasons such as reducing low-end drive or shortening release. Do not send exploratory writes to a live instance.
4. Compare the controlled processor first, then one installed instrument and effect. Preserve the original state and live graph revisions. Recheck plugin identity and state freshness before a locally approved main-project commit. Run each job within AI1 limits and retire failed instances outside realtime threads.

**Pass.** A known profile and the generic path both produce verified numeric changes on a fresh instance. Restore that state again and compare controlled parameters and output. Test normalized-to-unit conversion, stepped values, rejected/read-only parameters, a renamed control, changed class/version, incompatible buses, missing plugin, timeout, crash and cancellation. Every failure preserves the previous live state and main project. Report a plugin with no verifiable parameters as unsupported. Deliver profile fixtures, readback traces, state revisions, original-state recovery and actual installed-plugin identities. Headless controlled instances cover policy tests before the native prerequisites exist.

## AI4

**Request.** “The bass covers the guitar. Improve the balance, compare the versions fairly and stop when it is good enough.”

Depends on AI2, AI3, [A6](audio.md#a6) and [S5](editor.md#s5). Deliver a complete local feedback loop. The local controller must use measured results to change its next candidate. Model listening is not a prerequisite.

1. Freeze score, take, graph, mix, plugin, range, occurrence, initialization and tail identities. With transport stopped, render the baseline privately through A6. Measure named windows and channels using versioned algorithms and units. Keep local processed measurements, images and audio inside the application.
2. Turn the request into explicit objectives and allowed changes. For the deterministic regression, use four-second mono stems at 48 kHz with bass at 110 Hz and guitar at 440 Hz, each a sine of amplitude 0.1. Measure the 0.5–3.5 second window. Target a bass/guitar RMS ratio of −6 dB within 0.2 dB by changing only the candidate bass gain. The local controller reads the measured ratio, reduces gain by at most 3 dB per iteration, renders again and compares. Independent expected ratios are 0, −3 and −6 dB. Changing the measured input must change the next command.
3. Retain the best safe candidate and its measurements. Stop on the target, no measurable improvement within a declared tolerance, oscillation, repeated failure, cancellation or exhausted budget. Use at most three candidate iterations and six total renders for the regression. Report unmet objectives when no candidate passes. A later model can choose commands through the same loop without replacing safety checks.
4. Compare original and best candidate in local A/B playback over the identical passage and tail policy. Match audition loudness using the same measurement windows and a bounded gain adjustment. Treat silence and very short passages explicitly. Apply a declared output ceiling, check true peak and clipping after matching and lower both audition levels if necessary. Audition compensation never becomes a project gain edit.
5. Reject exclusive render work during playback or capture with busy, without stopping either. Make progress and local cancel available. Review the final diff and exact sound snapshot, then accept once or discard. Preserve the original dry media throughout.

**Pass.** The deterministic controller performs both measured revisions and selects the target candidate. A controller that renders once, emits fixed settings regardless of measurements or merely describes a change fails. Check changed inputs, non-improvement, silence, invalid measurements, unsafe peaks, nondeterministic-plugin variance, missing state, stale audition and all stop paths. Compare gain-matched A/B with an independent level calculation and verify no clip or live-state mutation. In S5, select a subset, refresh its audition, commit once from the desktop and undo once. Demonstrate local cancel before and during a render. Deliver measurement records, controller decisions, render identities, complete diffs and the S5 interaction. Run a headless version with deterministic renders first, then installed plugins. Verify the [P1 extension](project-and-mcp.md#p1) by saving and reopening a staged version without its grants. Close M1 with AI4 and B2 together, retaining B2's separate dry-access and unsupported-client results.

## AI5

**Request.** “Work on the same passage from GPT or inside Too Loud. Listen where supported and tell me what evidence you used.”

Depends on AI4 and [B2](project-and-mcp.md#b2). Deliver both an external GPT/MCP adapter and a built-in agent adapter. Include an optional local-inference adapter with explicit model and resource limits. Each submits the same scoped run actions and receives the same errors and receipts.

**AI5a** can experiment after B1 with tool-only score reads and proposals. Test external and built-in planners against scripted tool responses, timeout and reconnection. Run an early real client on the synthetic fret fixture to check pairing, tool discovery and lost replies. If it cannot launch the local bridge, document and test an authenticated adapter connection before depending on that client. These experiments neither require audio forwarding nor qualify the listening or full AI5 outcome.

1. Map adapter discovery, plan/propose, job status, cancel, evidence and final candidate into the common run service. Keep credentials outside projects and logs. A local model receives no broader permissions merely because inference runs on the same machine. Tool-only operation remains available when hearing is unsupported.
2. Qualify at least one real host/model listening route using synthetic licensed fixtures and a dedicated test grant. Run twelve blind binary trials with randomized labels and independent seeds for marked onset or bass-level differences. Hide filenames, metrics, waveform clues and answer keys from the receiving model. Require at least ten correct responses under a predeclared retry policy, then repeat with another seed. Record exact client, adapter, model, content encoding, forwarding behavior and trial results. This qualifies the tested discrimination only, not transcription or musical judgment in general.
3. Track external GPT/MCP, built-in remote inference and optional local inference independently. Both required adapters must complete a tool-driven AI4 run. At least one real route must pass listening before AI5 closes. Mark every other hearing route supported, failed or not run from its own evidence. Decoded bytes, successful MCP delivery and a model's claim to hear do not suffice. If the external client accepts tools only, let it request a task evaluated by a separately authorized audio-capable adapter. Return only permitted findings, name the actual evaluator and test denial of onward disclosure. A tool-only host cannot claim it heard the song.
4. Preserve B2's dry-only default. Permit a new processed-audio release only for a separately qualified route and a new explicit destination- and provenance-scoped grant. Identify the receiving host/provider/model, selected sources, channels, range, render and allowed derivative types. Local hearing and prior dry grants do not authorize this release. Recording permission never does.
5. Prove the complete dependency history for processed disclosure, including sends, returns, sidechains, plugin state and presets, prior inputs, delay/reverb tails, resampling windows, caches, metrics and images. Crop authorized dry inputs before derived work and initialize processors from verified safe state. An opaque state blob, unknown history or unauthorized contributor blocks that processed path and every derivative. Offer the existing authorized dry path or local-only comparison instead. Recheck grants at delivery and on cache hits.

6. Test an actual audio-driven revision. Give a qualified model an authorized original processed passage with one of two keyboard answers masking the lead. Vary which answer is affected without exposing that choice in tool metadata. Ask the model to locate it, thin the voicing in the correct bar, render again and reassess. Record the linked audio receipts, editable command diff and independent musician verdict. Include an unchanged control where no correction is needed. A scripted controller or a blind classification alone cannot pass this step.

**Pass.** Demonstrate both adapters reading scope, revising a work version, cancelling and presenting one local approval. For identical authorized commands compare resulting content and receipt semantics through the shared authority. Distinct sessions retain distinct identities. Local cancel must stop either adapter's run while leaving an unrelated run intact. Reject a client's attempt to read, edit or cancel another client's ungranted run. Complete the real blind test and audio-driven revision on at least one named route. Exercise that qualified evaluator from both entry points with independent grants and a denied case. Inject revocation before delivery, changed destination, reconnect, hidden private markers at both crop edges and in a delay tail, unknown plugin history and a cached processed metric. Withhold every ungranted result. A qualified route cannot widen its provenance grant, and qualifications do not transfer between models or hosts. Deliver the adapter matrix, blinded results, grant and provenance tests and a musician run that distinguishes measured, heard and unavailable evidence.

## AI6

**Request.** “Record these two inputs while I play. Stop after eight bars, or immediately when I press Stop.”

Proposed after M1. Deliver scoped transport and basic hands-free multi-input capture using the A5 recorder. Session control is separate from editing, listening, export and media release. Advanced punch and loop takes belong to AI7.

1. Require a local Session grant bound to project, device epoch, selected input channels, arm state, permitted transport actions, start window and expiry. Show the planned duration, maximum captured frames, absolute wall-clock cap and local stop control before capture. The application owns the clock and bounds. A natural-language request cannot extend them.
2. Preflight device availability, A5 durable registration, writable storage and safe monitoring. Persist the start operation identity, take identity, payload and accepted bounds before admitting input. Deduplicate start and stop across retries, reconnect and restart. Return the original take or an explicit unknown result, never start another take to resolve uncertainty.
3. Let authorized play, record and stop requests use the same local services as desktop controls. Do not let edit or render tools seize the worker during capture. Keep dry recording ahead of DSP and retain selected channel identities and alignment.
4. On client loss, block new remote actions. An existing take continues only to its pre-agreed local endpoint or cap, or ends earlier on local stop. Grant expiry also ends capture safely. Explicit local revocation stops capture and finalizes within the documented bound. Desktop loss triggers the A5 worker watchdog and bounded finalization. Neither case starts an unattended microphone service.
5. Give local Stop priority independent of model, network and bridge health. Finalize complete frames, preserve confirmed extents and report gaps or incomplete tails through the recorder. A reconnect requires fresh authorization for new actions and cannot reset the original cap.

**Pass.** Record distinct numbered signals on two inputs, then qualify actual selected inputs separately. Use the eight-bar 18-second endpoint with a 20-second absolute cap and a 960,000-frame maximum at 48 kHz. Lose both start and stop replies and retry without an extra take. Inject client loss, grant expiry, revocation, local stop, desktop exit, writer failure and device loss before and during capture. Verify the declared maximum finalization delay, frame cap, channel order, take receipts and recoverable media. A resumed client cannot restart capture or export the take from the old grant. Deliver synthetic fault traces, durable deduplication tests and a bounded hands-free desktop/device demonstration.

## AI7

**Request.** “Give me a count-in, record two passes of the chorus, comp the best phrases and clean the gaps without losing the takes.”

Proposed after AI6 and [M2.2](production.md#m22). Deliver agent-directed punch, loop takes and reversible performance editing through existing project and recorder commands.

1. Scope count-in, punch boundaries, loop count, inputs and total capture duration before starting. Check all bounds locally. Keep each loop pass and any discontinuity independently identifiable. Resolve musical boundaries to the acknowledged performance occurrence, without guessing which repeat the musician means.
2. Propose a comp with exact source regions, linked channel groups, fade shapes and unresolved choices. Permit non-destructive trim, split, slip, clip gain, silence cleanup and bounded timing changes on the work version. Cleaning creates references or new derived media with provenance and retains originals. Time stretching requires a separately tested mapping and remains unsupported until then.
3. Use short original two-pass fixtures with marked transients before, on and after a within-block punch boundary. Include a stereo pair and an audio-only project. Compare the requested comp against independently declared source-frame intervals and continuous resampler phase.
4. Review comp and cleaning differences locally, audition them with the same gain policy and commit the selected result once. Keep rejected phrases and takes discoverable after save, reopen and undo.

**Pass.** The expected pass supplies every marked phrase with no channel skew or unintended gap. Test a boundary inside a callback block, a repeat ambiguity, a cancelled comp, a stale source reference, an excessive timing shift, an empty cleaning result and failure during the second loop. Preserve original bytes and recover confirmed material. Deliver source-to-comp maps, before/after alignment and cleanup measurements, undo/reopen results and a Session run whose local Stop remains effective.

## AI8

**Request.** “Make room for the vocal, ride the chorus and use one shared reverb. Keep the dry routing available.”

Proposed after AI4 and [M2.4](production.md#m24). Deliver bounded mix, routing and read-automation proposals using M2.3/M2.4 controls and the local measured loop.

1. Read the selected channel strips, groups, pre/post sends, returns, sidechains, automation and plugin identities. Use scripted callers until AI5 is available. Grant routing edits separately from parameter or automation edits. Build the candidate graph while stopped, validate layouts and cycles, and keep the live graph intact until local acceptance.
2. Propose gain, pan, EQ/compression parameters and automation points with time coordinates, stable parameter IDs, interpolation and bounds. Respect protected tracks, return levels and master ceiling. Report unavailable parameters and unsupported sidechain layouts before rendering.
3. Extend the synthetic fixture with one delayed parallel return and a lead stem. Measure the lead-to-accompaniment ratio in declared verse and chorus windows. Require a real revision based on those measurements, then compare gain-matched candidates. Verify automation values at matching frames across block sizes and after seek or loop restart.

**Pass.** The target balance improves within its declared tolerance without exceeding peak limits or changing protected routing. Reject feedback, wrong bus layouts, removed parameters, out-of-range automation and stale graph/state replies atomically. A return's private source blocks external processed disclosure under AI5 even if the foreground track is granted. Deliver routing and automation diffs, frame-level control expectations, private render comparisons, save/reopen results and one undo restoring the original mix.

## AI9

**Request.** “Prepare a master for these delivery settings and export it where I choose.”

Proposed after AI8 and [M3.1](production.md#m31). Deliver supervised mastering and verified files through the acknowledged snapshot and A6 export service.

1. Obtain the musician's target loudness, true-peak ceiling, channel layout, rate, word length, tail policy and export destination. Treat ambiguous delivery requirements as unresolved. Use a scoped mastering work version and the same measured revision loop, bounded parameter changes and local reference audition.
2. Compare bypass and processed versions at matched audition level. Keep reference tracks out of the bounce. Record the chosen chain, state identity, measurement algorithms, conversion and dither policy. Distinguish quantifiable target compliance from the musician's sound preference.
3. Require a separate local export action or explicit destination-scoped export grant. Freeze the reviewed snapshot, write to temporary files, verify the result and publish only completed output. An export grant does not authorize network upload or disclose the project, plugin state or original takes.

**Pass.** Open delivered files in an independent reader and verify channels, rate, frame count, bit depth, metadata, loudness and true peak against reference vectors and declared tolerances. Include silence, intersample peaks, clipping, tails, rate conversion and dither. Test missing state, changed snapshot, cancellation during a tail, full destination and existing-file conflict. Preserve the previous good file and normal playback after failure. Deliver the mastering diff, gain-matched review, export receipt, independent measurements and actual output-file identities.

## AI10

**Request.** “Help me finish this song. Work within these limits, ask before keeping changes or recording, and let me stop you locally.”

Proposed after AI5, AI7, AI9 and [M2.5](production.md#m25). Deliver supervised background studio runs, local voice control and an end-to-end song workflow through both external GPT/MCP and the built-in agent.

1. Present a bounded task list, allowed parts, operations, data destinations, duration and resource budget. Run work in isolated versions with visible progress, evidence, paused questions and local cancel. A background run cannot grant itself recording, main-project publication, export or broader data release. Restart does not renew its grants or automatically resume uncertain writes.
2. Add opt-in local voice command recognition with a visible listening state and push-to-talk or a separately enabled local wake control. Keep command audio local with a documented short retention limit. Transcription and intent recognition do not release speech or music to a model. Bind voice actions to current project and grants and display the recognized intent. Capture and export require their separate local grants, and main-project publication requires local approval. Ambiguous or low-confidence input cannot start capture. Local Stop must work without recognition or inference.
3. Use an original 32-bar song extending the shared fixture with guitar, bass, drums, two-staff keys, a recorded lead and a linked two-channel take. Run the same saved starting material in sequential external and built-in sessions with fresh lineage-bound grants. Exercise arrangement alternatives, verified plugin tuning, measured mix revisions, bounded recording, comp/cleanup, automation, mastering and a verified export. Keep the audio-only variant and an AI-disconnected reopen.
4. Seed concrete interruptions in the song run. Revoke a disclosure grant before delivery, lose an adapter connection during recording, change a main-project dependency during a background render, cancel a later iteration and remove a plugin before reopen. Preserve work and clearly report failed or unsupported steps. Request new local decisions only for unresolved musical choices or missing scope.

**Pass.** Both adapters complete the supported song workflow through the shared commands, with a record of what was read, measured, heard, proposed, locally approved, recorded and exported. At least one independently qualified listening route contributes a decision based on audio, while unsupported routes remain visible. Every main-project change has a reviewed diff and undo, every recording stays within local bounds and every file matches its export receipt. Measure time to useful audition, accepted/rejected suggestions, manual corrections and recovery outcomes without turning them into unsupported quality claims. Deliver the song recipe and rights, exact build/device/plugin/client matrix, run receipts, fault results, final-file verification and the first unmet capability if the capstone cannot pass.
