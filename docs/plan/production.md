# From the integrated example to an installed workstation

[Development plan](../development.md) · [Mixer routing](../architecture/12-mixer-and-routing.md) · [Export](../architecture/14-rendering-and-export.md) · [Studio evidence](../research/studio-architecture.md) · [Operation policy](../adr/0001-project-and-engine.md#conflicting-operations)

**Proposed scope after M1.** These packages describe a route to the first studio release. Their numbering is independent of product versions. No package here has passed. Use M1 results to adjust priorities and workload limits before committing to a release. Keep a second, longer song and an audio-only session alongside the [eight-bar regression](../development.md#shared-musical-example).

## M2

**Arrange, edit and mix a song.** Start after the integrated M1 test. The editing and routing paths can proceed independently. For each new edit, include Rust commands, persistence and migration coverage, desktop controls and undo. For each operation record its scoped agent action or local-only rationale. [AI7](ai-studio.md#ai7) reuses the clip and take commands. [AI8](ai-studio.md#ai8) reuses routing and automation. [AI9](ai-studio.md#ai9) reuses mastering and export. Verify that manual and delegated versions preserve the same project invariants.

### M2.1

**Arrange recorded material without modifying source files.** Extend the project model, media reader and desktop timeline. Import mono and stereo WAV with original rate and channel order. Place, move, duplicate, split, trim and slip a clip. Support grid snapping, fades, equal-gain crossfades for coherent pieces of the same take and selectable equal-power fades for different material and clip gain. Display source offsets and time or beat anchoring. Stream visible data and invalidate only affected waveform tiles.

Pass when a split followed by contiguous playback with unity gain and fades off matches the unsplit signal. Require shared placement and resampler phase continuity between adjacent pieces of the same source. Test sample-accurate cuts, zoom extremes, overlapping regions, a tempo edit, a missing source and relinking by verified identity. Undo the whole edit series and compare source hashes and placement after reopening.

### M2.2

**Record alternatives and assemble a performance.** After M2.1, extend A5 for count-in, input assignment, explicitly selected monitor modes, punch boundaries and loop takes. Keep each pass as independent source references with discontinuities, input offsets and correction metadata. Let the musician promote regions from different takes into a reversible comp.

Pass when two marked passes yield the expected source samples on either side of each cut. Verify punch-in and punch-out inside a block, linked channel alignment, a cancelled comp, recovery during the second pass and an audio-only project with no score. Preserve unused takes.

### M2.3

**Build a mix with shared processing.** Extend A4 and P2 with channel strips, named groups, pre/post-fader sends, returns and a stereo master insert chain. Define mute, solo, bypass and metering tap points. Validate routing cycles and channel layouts before activation. Add sidechains only for tested layouts. Keep graph changes stopped until separately qualified.

Pass with a dry impulse, delayed parallel return and shared bus. Confirm one compensation stage, channel order, pre/post gain, silence on intended mute paths and restored settings after reopen. Reject a feedback cycle without interrupting the previous valid graph. For a nonlinear master, compare the pre-master stem sum with the pre-master mix. Describe any excluded return or bus processing in the export report.

### M2.4

**Edit automation and performed MIDI.** After M2.3, introduce read automation for gain, pan and a stable VST3 parameter. Model interpolation, seek state and missing parameters explicitly. Add a piano roll for independently owned performance clips and a read-only view of compiled score events. Make conversion to an independent clip explicit to prevent double playback. Include velocity, sustain and a tested articulation profile. Evaluate external MIDI input, timestamps and monitoring against a real device before enabling that route.

Pass when playback, loop restart and export reach equivalent control values at the same frames across block sizes within the declared processor resolution. A removed plugin must leave unresolved lanes intact. Regenerating a score must preserve hand-edited MIDI. For an isolated bend in a chord, prove other notes remain unchanged or report the unsupported mapping.

### M2.5

**Use an agent during a real arrangement.** After M2.2 and M2.4, repeat the [bars 17–24 task](../research/ai-first-mcp.md#the-first-musical-task) with a selected guitar take and drums. Run this longer arrangement with the M1 tools and keep the mix local. Supply only authorized dry analysis and score. Repeat separately with [AI5](ai-studio.md#ai5) when that route and every contributor have qualified. Keep the riff and fingering, propose two bass parts, leave space before the second kick in bar 20 and compare with the current mix. Record which evidence the client received and whether the musician accepted either version. Revoke audio permission between preview and retrieval. A cached result must respect the new permission.

**M2 exit.** Reopen the longer song with comp, MIDI, automation and routing intact. Rebuild the mix with the bridge disconnected. Repeat on the audio-only session. Export aligned stems and compare with the declared signal paths. Keep correction counts, time to first useful audition, failures and unsupported routes alongside the session recipe.

## M3

**Finish a master and qualify recording reliability.** The following three investigations can begin on M1 fixtures. Final qualification uses the M2 sessions and the chosen production engine.

### M3.1

**Prepare a repeatable master.** Build on A6 and M2.3. Add a bypassable master chain, level-matched reference audition excluded from the bounce, target sample rate and word length, controlled conversion and an explicit dither policy for reducing bit depth. Save export presets separately from project audio. Preview and export from the same acknowledged snapshot.

- Validate integrated loudness and true peak against reference vectors for the [measurement method in the studio plan](../research/studio-architecture.md#first-integrated-milestone). Record algorithm version, units, channel layout, tolerances and independent expected results. Include silence, intersample peaks, clipping, tails and a rate change.
- Reopen each delivered file in an independent reader. Check channels, frame count, metadata, sample rate, bit depth and measured levels. Compare deterministic paths without dither separately from dithered or randomized paths. Let the musician choose delivery targets.
- Cancel during tail processing and fail a destination write. The previous good master must survive. Verify normal playback after each exit path.

### M3.2

**Establish the tested operating range.** Define the reference session, plugin versions, track count, target alignment error and latency budgets before measuring. Start at 48 kHz / 256 frames, then vary rate and block size. Log application callback time separately from plugin and full graph cost. Inspect allocation, locking and queue pressure under UI load.

| Proposed run | Evidence required |
|---|---|
| 30 minutes of playback with active editing controls | Xruns, missed deadlines, stuck notes, maximum callback time and CPU profile. Target zero xruns and stuck notes on the declared setup. |
| Physical loopback at 48 and 96 kHz across buffer sizes | Capture raw round trip, applied correction, residual error and variance. Separate software monitoring, direct monitoring and plugin delay. Repeat after reconnect. |
| One hour on all six verified M6 inputs | Prove independent channel identity first. Check frame counts, drift, backlog, write throughput and no unreported gaps. Report other interfaces separately. |
| Six-channel recording beyond 4 GiB | Exercise the selected segmentation or RF64 policy, cross a boundary and interrupt the next write. Verify a clean reopen and separate recovery. One hour at 48 kHz may never reach this size. |
| Short and 256-bar scores | Measure p50/p95 input to paint by stage for early and late edits. Investigate p95 above the provisional 100 ms ordinary-edit target. Report structural relayout separately. |

Any failed budget must produce a reproducible case and either a fix or a narrower support claim. Keep a failed configuration visible in the matrix.

### M3.3

**Recover a recording session after failure.** Use disposable sources. Interrupt the writer at multiple checkpoints, fill an isolated volume, disconnect the selected device, crash a scanner, hang an effect and kill the processing worker during a take. Compare the recovered channels, position and confirmed extents with the generator. Preserve uncertain tails and report any loss interval. Process termination and power loss require distinct evidence.

Repeat the earlier G1 and A5 tests at production load. If uninterrupted capture through DSP failure is a release requirement, its process boundary must already have been proven before promotion to live use. Test a stalled processor with bounded handoff and measure the monitoring penalty. Require a continuous reference sequence during the fault before claiming continuity. Otherwise demonstrate partial recovery and document that a plugin crash can stop a take.

**M3 exit.** Publish an internal qualification record for the exact tested workloads, master outputs, recovery outcomes and remaining limits. Any silent media corruption, lost acknowledged edits, unauthorized disclosure or uncontrolled transport interruption blocks promotion.

## M4

**Qualify an installable release on macOS and Linux.** Prioritize the macOS arm64 package and installed workflow. Begin package smoke tests as soon as S2 and A2 can launch together. For the full release, run final acceptance after M3 and [AI10](ai-studio.md#ai10), [AI12](practice.md#ai12) and [AI13](tone.md#ai13). If an earlier M1-based release is approved, run M4 for its entire shipped scope, including the applicable M3 reliability and export tests.

| Package | Delivery and verification |
|---|---|
| M4.2 · macOS arm64 (primary) | Choose a minimum OS, build native arm64 components, sign nested executables, scope plugin-loading entitlements to the relevant processes and verify notarization. Install the packaged app on a clean Mac. Repeat plugin editor, CoreAudio, microphone permission denial and recovery checks. |
| M4.1 · Linux x86_64 | Choose a minimum distribution and reproducible build environment. Evaluate AppImage with matching helper and scanner. Install without development tools. Repeat native editor focus, scaling and reopen under X11 and XWayland. Record the actual device route and library dependencies. |
| M4.3 · Upgrade and delivery | After both package runs, reopen fixtures from each supported format version and transfer a collected project between systems. Exercise missing plugins, relocation, unsupported newer versions and rollback using a preserved copy. Recheck accessible keyboard navigation, shortcuts, focus, scaling, offline startup and client grants. |
| M4.4 · Release decision | After M4.3, rerun M1 and every in-scope M2 scenario on both installed packages, with and without AI. Repeat all shipped agent workflows, including authorization failure, revocation, practice privacy and the installed plugin capability checks. Include a cold start with the network unavailable. Attach build provenance, checksums, source revision, dependency notices, supported plugin/client matrix, migration notes, recovery guide, known limits and rollback instructions. Record a separate release decision before publication. |

A platform without installed runtime evidence stays **not run**. Linux packaging and checks can proceed independently, including while macOS evidence is pending. A joint macOS and Linux release requires both platform runs and regression results against the same candidate source. [Windows is optional](../adr/0006-platform-priority.md) and adds no prerequisite to M4.1–M4.4.

## Beyond this proposal

Prioritize further work from observed sessions. Candidate extensions include advanced engraving and printing, GP export and broader [MusicXML export](../compatibility/score-export.md) with explicit loss reports, complex repeats, broader instrument articulations, multi-output plugins, write/touch automation, time stretching, additional plugin formats, transcription and collaboration. Each needs its own fixtures, performance or fidelity criteria and release decision.
