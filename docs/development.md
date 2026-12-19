# Too Loud development plan

[Handoff](../LIBRECOMPOSE_START_EN.md) · [Documentation map](README.md) · [Foundation contract](adr/0003-foundations.md) · [Final audit](research/final-audit.md) · [Owner decisions](#decisions-and-failure-responses) · [Checks](#setup-and-evidence)

## Current checkpoint

**19 December 2026 · Next assignment is [M0.1 only](plan/core.md#m01).** F0 is complete as an engineering decision. None of the 32 feature packages has been verified. No feature implementation is in progress. This section and the package tables below own delivery status.

| Resume field | Last verified state |
|---|---|
| Working base | [jecacs/tooloud](https://github.com/jecacs/tooloud), branch `main`, retaining the original root commit `c8c4d00`. The existing local directory and Rust package retain LibreCompose names. Check actual Git state before editing. |
| Implemented | [Rust time primitives](../crates/project-core/src/lib.rs) for nonnegative rational positions, absolute frames at one constant integer tempo and half-open blocks. No score model, app, native host, product recorder or MCP bridge yet. |
| Completed | Initial research, [foundation build](#preparation-results), independent reviews and [final engineering decisions](#final-audit-results). The nine baseline tests passed in debug and release on Linux. |
| First action | In `crates/project-core`, write a failing test that constructs a timeline with a 4/4 measure, first without a score, then with one guitar voice and `g1`. Follow the [M0.1 acceptance checklist](plan/core.md#m01-acceptance). |
| Stop boundary | Prove construction, diagnostics and snapshot preservation. M0.2 is the next sequential task after independent M0.1 review. Commands, layout, storage, hardware, AI and renaming remain separate. |
| Blockers | No open owner decision blocks this model. WebView, device and client tests are pending in their own packages. [G1–G3](#qualification-gates) are open. |

The first integrated goal is a musician creating a passage from blank or Guitar Pro, recording a dry take, comparing two agent suggestions against it, keeping one edit and reopening the project with its sound. A second session must work entirely offline without an AI account. The longer-term test is finishing a song, including arrangement, multitrack editing, mixing, mastering and recovery on installed Linux and macOS builds.

## Milestones

| Stage | Demonstrable outcome | Work packages | Status |
|---|---|---|---|
| Preparation | Developers can reproduce the baseline without a device or external sources. | [Rust checks](../scripts/check.sh) and [research](research/probes/README.md) | Verified on Linux |
| M0 · Project core | Exercise a fret edit, two proposals, undo and a tempo change in headless tests. | [M0.1–M0.5](plan/core.md) | Revised M0.1 ready |
| M1 · Integrated studio example | Compose, import, play, record two channels, audition A/B, save, recover and export one passage. | [Editor](plan/editor.md), [audio](plan/audio.md), [storage and MCP](plan/project-and-mcp.md) | Pending |
| M2 · Song production | Assemble a comp, edit clips and performance MIDI, automate a mix and compare bass parts. | [M2.1–M2.5](plan/production.md#m2) | Proposed |
| M3 · Mastering and reliability | Deliver a verified master and recover a session under measured load and injected failures. | [M3.1–M3.3](plan/production.md#m3) | Proposed |
| M4 · Installed release | Install on clean target machines, upgrade projects and repeat the workflow. | [M4.1–M4.4](plan/production.md#m4) | Proposed |

Use dependencies to schedule work. IDs remain stable across reordering. F0 is an engineering record, G1–G3 are qualification tests and lowercase suffixes are checkpoints within a package. Only the 5 core, 15 integration and 12 later work packages count toward the total. The [archived brief](archive/brief-2026-11-03.md) used different milestone numbers.

## How we will deliver

| Order | Default outcome | Independent work when separately assigned |
|---|---|---|
| 1 · Model | M0.1 → M0.2 → M0.3. Build the guitar fixture, derive both views, then make an edit reversible. | M0.5a can share agreed rational values. A2a, A5a, S2a and S3a can use synthetic inputs in separate working areas. |
| 2 · Meaning and review | After M0.3, extend the music in S1, add reviewable alternatives in M0.4 and integrate time and placement in M0.5b. | S2 integrates the shell. A3 consumes A2a's synthetic interface. Check early packaging as soon as the shell and helper launch. |
| 3 · Interchange and sound | Integrate S3, A1 and P1 when their inputs exist. Demonstrate editable notation in S4 and proposal review via B1. | A2b and G1 determine which device and DSP combination can proceed to A4. Run G2 and G3 early enough to inform live capture. |
| 4 · Studio | Join A4 playback to P2, A5 and A6. Integrate S5 in three demonstrations, then B2. Run the [M1 scenario](#m1--integrated-studio-test). | Repeat with AI disconnected and track platform evidence separately. |
| 5 · Production | Reassess release scope using actual effort, hardware access and musician feedback. Follow the [proposed M2–M4 path](#production-and-delivery). | Bring packaging and upgrade work forward for any approved smaller release. |

These are integration checkpoints. The [direct prerequisites](#integration-order) allow individual experiments earlier. With one available developer, finish the active change and its review before starting a second one. When working concurrently, name the shared data contract, fixture and file owner before assigning edits. No package starts merely because a dependency has passed.

## M0 — One passage, two proposals, one undo

### Implementation order

Use one reviewable change per demonstrated behavior. Each row links to detailed work and negative tests. The core path uses the baseline Rust tools, Bash and a working native linker. Run the [common checks](#setup-and-evidence) after each step.

| Step | State | First deliverable | Acceptance check |
|---|---|---|---|
| [M0.1](plan/core.md#m01) | Ready | Minimal project and score | One 4/4 guitar measure on a project timeline. Local offset, typed identities and a consistent ordinary note `g1`. Preserve a conflicting imported fingering as a diagnostic. |
| [M0.2](plan/core.md#m02) | Planned | Linked projections | Edit from either view without duplicating music. Preserve string choice and apply capo and transposition once. |
| [M0.3](plan/core.md#m03) | Planned | Commands and history | Insert, edit, undo and redo with monotonic revisions. A rejected batch changes nothing. |
| [M0.4](plan/core.md#m04) | Planned | Reviewable proposals | Manual and accepted edits agree. Reject stale proposals and changed payloads. An identical retry returns the prior result. |
| [M0.5](plan/core.md#m05) | Planned | Tempo map and clips | Separate the M0.5a time arithmetic from M0.5b placement. Integrate both tempo segments against an exact oracle. Moving a beat anchor preserves source frames and a time-anchored take. |

### Shared musical example

Use the following original example for Too Loud under the project license. It defines test expectations, without fixing a serialization format. Bar numbers start at one. Onsets within a bar count quarter notes from zero. The timing reference uses straight playback with no repeats. Run repeat, pickup and tempo-edit variations separately from this reference.

| Input | Expected result |
|---|---|
| Eight bars of 4/4 at 48 kHz. Start at 120 QPM and switch to 96 at bar 5. | Bar 5 starts at frame 384,000. Bar 6 starts at 504,000. The exclusive end is 864,000. Integrate both segments before rounding. |
| G major. Standard guitar, strings 1–6 tuned to sounding MIDI 64, 59, 55, 50, 45, 40. Capo 0. Bar 1 onset 0, duration 1, string 1 fret 0, note ID `g1`. | Written E5, sounding E4, MIDI 64. One note appears in both notation and TAB and produces one attack. |
| From the same base revision, propose A changing `g1` to fret 2 and B changing it to fret 3. | A gives written F♯5, sounding MIDI 66. B gives G5, MIDI 67. Neither preview mutates the base. Both preserve the string and ID. |
| Accept A, retry A after a lost reply, attempt B, then undo A. | Exactly one commit for A. The identical retry returns its transaction ID. B is stale. Undo restores E5 and fret 0 with a newer revision. A reused operation ID with changed arguments fails. |
| In bar 1, insert a quarter rest at onset 1 and a quarter chord at onset 2 on strings 1 and 2, both open. Try a batch with a valid edit followed by measure overflow. Test a conflicting fingering separately. | Independent notes have distinct IDs. Overflow rolls back the batch. A playability issue yields a diagnostic. Gaps remain unoccupied. |
| Bar 2, piano answers with C4 and E4 together above C3 on the lower staff. Bar 5, place a synthetic dry take at 8 seconds and a beat-anchored clip at the downbeat. | Two piano staves share one instrument. Change the initial tempo to 96. The take stays at frame 384,000 and the clip moves to 480,000. Neither source changes speed or bytes. |

First complete the single-note case, validation and history, then extend to the other rows. Add a separate spelling test for C♯ and D♭, a B♭ clarinet written C4 sounding at MIDI 58, a percussion sound independent of MIDI mapping, a pickup, triplets, a tied note and a repeat with distinct performance occurrences. The current [time primitive](../crates/project-core/src/lib.rs) handles nonnegative positions at one constant integer tempo. It does not compute this two-tempo arrangement yet.

## Integration order

The table gives direct prerequisites for integration. A2a, A5a, S2a and S3a are early standalone experiments. S2 and S3 each include the corresponding experiment. A2 includes both A2a and A2b. M0.5a precedes M0.5b and the latter needs M0.3. A fixture or mock unblocks experiments. Closing the package requires the real dependencies and the checks in its linked specification. Choose one package at a time per shared module. Parallel work should use separate files and agreed fixtures.

| ID | State | Deliverable | Needs |
|---|---|---|---|
| [A2](plan/audio.md#a2) | Planned | A2a dry-first handoff with synthetic DSP, then A2b supervised VST3 host and scanner | Baseline and synthetic plan |
| [A3](plan/audio.md#a3) | Planned | Scheduler-neutral dispatch contract and linear executor fixture | A2a |
| [S1](plan/editor.md#s1) | Planned | Multi-instrument domain and musical command tests | M0.3 |
| [S2](plan/editor.md#s2) | Planned | Desktop shell, blank entry and renderer decision | M0.3 |
| [B1](plan/project-and-mcp.md#b1) | Planned | Scoped MCP read and proposals with desktop approval | M0.4, S2 |
| [S3](plan/editor.md#s3) | Planned | GP5/7/8 and MusicXML/MXL import with a loss matrix | S1, M0.5 |
| [P1](plan/project-and-mcp.md#p1) | Planned | Project directory, migrations, durable receipts and media identities | S1, M0.5, A3, A5a registration contract |
| [A1](plan/audio.md#a1) | Planned | Deterministic plan, occurrence map and block execution | S1, M0.5, A3 |
| [S4](plan/editor.md#s4) | Planned | Keyboard and mouse editing from blank and after import | S1, S2, S3 |
| [A4](plan/audio.md#a4) | Planned | Device clock, transport, VST3 chains and linear mixer | A1, A2, A3, G1 |
| [P2](plan/project-and-mcp.md#p2) | Planned | Coherent sound snapshots, autosave and restart | P1, A4 |
| [A5](plan/audio.md#a5) | Planned | A5a generated writer, then A5 live capture, alignment and recovery | A5a, A4, P1, G3 and G2 on macOS for live use |
| [A6](plan/audio.md#a6) | Planned | Exclusive rendering, stems, WAV, MIDI and measurements | A4, P2 |
| [S5](plan/editor.md#s5) | Planned | Combined score, timeline, mixer, recording and audition workspace | S4, A5, A6, P2, B1 |
| [B2](plan/project-and-mcp.md#b2) | Planned | Scoped dry analysis and separate host listening qualification | B1, A5, A6, S5 |

**Parallel starts.** The next core task is M0.1. If independently assigned, A2a can start with fixed events and A5a with generated inputs in separate areas. Shell startup, layout experiments and licensed fixture collection can also start before S2 integration. After M0.3, extend the command model in S1 while the desktop consumes a fixed projection in S2. Coordinate changes to the Rust model with M0.4–M0.5.

**Merge points.** After S1 and M0.5, S3 can integrate. A1 also needs the A3 fixture contract. P1 additionally needs the A5a registration contract. A5 live can run alongside P2 after its gates. Integrate in S5 before testing actual client audio delivery in B2. Start installed-helper smoke tests when S2 and A2 can launch together.

### Early demonstrations

Use these checkpoints to expose integration failures before the complete studio test. They do not require new milestones.

| First available combination | Show the musician |
|---|---|
| M0.3 + S2 | Type a note, edit its fret, click the same note in both views after resize, then undo. |
| M0.4 + B1 | Compare two proposed edits with the desktop open. Reject one. Accept the other once across a reconnect. |
| S4 + A4 + P2 | Connect a minimal playback control and save command. Open a GP fixture, change one note, hear the change, then reopen with its preset. |
| A5 + A6 | Record against the passage, export a dry stem and align its first marked transient against the source. |

### Interfaces to agree before parallel work

| Producer → consumer | Minimum shared contract | Rejection case |
|---|---|---|
| Core → UI and MCP | Project identity, expected revision, operation identity, typed commands, affected IDs, diagnostics and acknowledged revision | Wrong project, stale revision, changed retry or revoked grant |
| Importer → score → renderer | Stable source IDs, musical coordinates, written and sounding values, view IDs, document revision and layout generation | Obsolete geometry, lost spelling or ambiguous string |
| Compiler → worker | Session, negotiated rate, occurrence, ordered frame events, plan ID, graph revision and target instances | Stale plan after replacement or device change |
| Recorder → storage | Take and source IDs, channel map, frame extents, placement, correction, durable checkpoints and gaps | Successful enqueue without checked write and sync |
| Snapshot → render and review | Exact proposal, score, mix, plugin and take versions, occurrence, source scope, interval and render settings | Changed sound, unapproved mix or busy worker |

Agree on values and failing examples first. Add a serialized schema only at the first process or file boundary. Keep control messages bounded and separate from callback data. No adapter owns a second editable history.

## M1 — Integrated studio test

Use the [shared example](#shared-musical-example) plus the S1 piano and percussion fixtures. Run from blank and from a licensed GP fixture. Keep an automated variant with generated signals and deterministic processors and a separate musician run with installed plugins, actual inputs and an MCP host. Record results per platform.

1. **Write and hear.** Enter the passage, edit a chord, copy a measure, undo and redo. Set tempo, add a repeat and assign instruments and an effect. Play, loop, seek and stop. Check occurrence, tied attacks and the absence of duplicate TAB attacks.
2. **Capture.** Select two inputs, arm in the desktop and record dry audio during playback. Ask for a proposal while recording. A topology edit and an exclusive render must return busy and preserve every expected input frame. Stop manually and verify the take's channels, alignment and digest.
3. **Compare.** With transport stopped, grant a selected passage and finalized dry source only. Keep mix playback and processed comparisons inside the desktop. Render the original and both alternatives, then play the prepared excerpts. Verify access denial for an unrelated track. Change the mix to invalidate approval, refresh and accept A once. Query the outcome after a lost response and reject B. Undo restores the original with a newer revision.
4. **Save and restore.** Redo the accepted edit, change a native preset and reopen the saved project with AI disconnected. Compare source events, string choices, graph state, tempo, sound and unchanged media. Reopen without one plugin and retain its state. Reconnect a client only with valid authorization.
5. **Deliver.** Export MIDI, stems and stereo WAV. Check event timing, common start, compensated frames, tail length, levels and cancellation. Reopen the output independently. A deterministic path must meet its declared numerical tolerance.
6. **Recover.** On disposable data, time out a scanner, interrupt a take and restart a failed helper. Verify recovery into new media, document survival, explicit gaps and the last acknowledged sound state. Run again without an agent.

Close M1 on a named reference setup only after the combined workflow works. Keep unsupported combinations visible. A mock MCP exchange, decoded bytes or local measurements cannot establish model listening. If no host forwards audio, qualify the measurement path and leave listening for that client explicitly unsupported. Cross-platform support requires [M4](plan/production.md#m4).

## Production and delivery

These rows are the proposed full route. They preserve the goal of finishing real releases. A smaller first release is an owner decision. The [production specification](plan/production.md) gives the checks for each row.

| ID | State | Deliverable | Prerequisite for full acceptance |
|---|---|---|---|
| [M2.1](plan/production.md#m21) | Proposed | Non-destructive arrangement and phase-continuous cuts | M1 |
| [M2.2](plan/production.md#m22) | Proposed | Punch, loop takes and reversible comping | M2.1 |
| [M2.3](plan/production.md#m23) | Proposed | Groups, returns and verified routing | M1, measured executor capacity |
| [M2.4](plan/production.md#m24) | Proposed | Automation and independent MIDI performances | M2.3 |
| [M2.5](plan/production.md#m25) | Proposed | Two bass proposals against a selected performance | M2.2, M2.4 |
| [M3.1](plan/production.md#m31) | Proposed | Measured master and verified deliverables | M2 sessions, A6 |
| [M3.2](plan/production.md#m32) | Proposed | Tested load and latency envelope | M2 sessions, declared test setup |
| [M3.3](plan/production.md#m33) | Proposed | Recovery during production failures | M2 sessions, earlier fault and hardware evidence |
| [M4.1](plan/production.md#m4) | Proposed | Installed Linux x86_64 build | Candidate with in-scope reliability checks |
| [M4.2](plan/production.md#m4) | Proposed | Signed installed macOS arm64 build | Candidate with in-scope reliability checks and G2 |
| [M4.3](plan/production.md#m4) | Proposed | Upgrade, transfer and rollback | M4.1, M4.2 |
| [M4.4](plan/production.md#m4) | Proposed | Release readiness decision | M4.3 and installed regressions |

## Qualification gates

These checks require evidence beyond the current Rust workspace. Record results for each candidate and platform with an explicit test scope. The [final audit](research/final-audit.md#qualification) maps risks to the [detailed experiments](research/audit-index.md#registers).

| Gate | State | What must be demonstrated | Affects |
|---|---|---|---|
| G1 | Not run | Real interface loopback, real VST3, numbered dry inputs, latency and dropout evidence through overload, hang and crash. Report monitoring separately. | A4 on the named setup and any recording continuity claim |
| G2 | Not run | Signed helper on Apple Silicon, permissions, native plugin UI, CoreAudio and actual WebView. A hosted build alone is insufficient. | Live A5 on macOS and M4.2 |
| G3 | Not run | Controlled storage interruption on disposable media, verified recoverable ranges and original preservation. Process exits alone cover a different failure. | Live A5 and power-loss claims for P1 and A5 |

Real WebView editing belongs to S2. Actual model audio delivery belongs to B2 per client and model. Report unsupported listening separately from local analysis. Neither blocks the first in-memory note.

## Decisions and failure responses

Use the original [D identifiers](research/audit-index.md#registers) to trace rationale through the [final assessment](research/final-audit.md#tradeoffs-and-owner-decisions). **Baseline** records an engineering direction. **Open** records a choice, permission or experiment still needed. Record the date, owner and reason when a choice is resolved. No row grants access to hardware, external services or publication.

| ID | State | Decision point | Current direction and remaining choice |
|---|---|---|---|
| D-01 | Open | Audio and owner before promoting A2a | Target uninterrupted dry capture through plugin crashes. Decide what continuity and monitoring fallback to guarantee. A shared process cannot qualify crash continuity. |
| D-02 | Baseline | A3 before freezing A1 or P1 | Keep Rust as authority and start with a linear executor. Exclude a derived Tracktion Edit. Compare lower-level schedulers only if measured demand warrants it. |
| D-03 | Open | Owner before S2 integration | Keep alphaTab attribution by default. Decide acceptable credit and fallback before locking the renderer. |
| D-04 | Open | S2a and S2 | Compare windowed alphaTab and Verovio on blank entry, linked TAB, interaction, accessibility and print fixtures. Keep format ingestion separate. |
| D-05 | Open | B2 before claiming listening | Default to local analysis. Qualify actual audio forwarding on each named client and model. |
| D-06 | Baseline | B2 | Only authorized dry regions and channels go to the external path, including derived analysis. Audition processed mixes locally. Expanding access is a separate decision. |
| D-07 | Open | Owner before M0.3 semantics | Recommend explicit Save with separate recoverable history. Decide close, discard and unsaved recovery behavior. At P1 compare storage backends on the same edits. |
| D-08 | Open | Owner before M0.4 | Default to musician approval in the desktop. Delegated application stays disabled pending a separate scope and revocation policy. |
| D-09 | Open | Before outside contributions | Current metadata uses AGPL-3.0-only. Confirm contribution policy and review distribution notices, fonts and assets. |
| D-10 | Open | Product scope and S2a/S3a | Decide printing, accessibility targets, broader interchange, polymetre, localization and built-in sound. Name the initial instrument, effect and articulation profile for A2. |
| D-11 | Open | Desktop and packaging before target tests | Confirm WebKitGTK and Mac availability, OS baselines, signing approach and access for G2. |
| D-12 | Open | Before G1 | Confirm loopback authorization, routes, test material and interface. Never substitute the default microphone. |
| D-13 | Baseline | A4 | Reject incompatible changes visibly while rolling. Validate range replacement before accepting live edits. Never auto-stop a take. |
| D-14 | Open | Owner before announcing a release | Estimate from the first increments. A recommended first delivery is reliable M1 plus applicable M3 checks and M4 packaging and upgrade. M2 and deeper mastering stay on the roadmap. |
| D-15 | Open | G1 and M3.2 | Set tested minimums for systems without realtime scheduling, plugin load, track count, timing and warning or refusal behavior. |

## How to close a package

1. **Start** from a named outcome and a failing example. Check its dependencies, including the [external gates](research/final-audit.md#qualification). Use the proposed directories only when the first working target needs them. Preserve the domain library's independence from UI, protocol, file and native dependencies.
2. **Build** the smallest integrated path, including its error cases. Lock the dependencies that actually built. Keep sibling research trees out of product builds. Record provenance for fixtures, fonts and other assets.
3. **Verify** with the appropriate checks below. Keep the existing offline Rust check usable. Add a repeatable command for each new target when introduced. A check that could not run remains marked `not run` with its cause.
4. **Review and record** the actual change and evidence independently. Resolve findings and repeat affected checks. Update this plan and the [handoff](../LIBRECOMPOSE_START_EN.md) together when the next step changes. Put design changes in a new ADR and attach the deciding experiment.

| Verification work | When to add it | Evidence |
|---|---|---|
| Rust formatting, Clippy, debug and release tests | Local checks now. Plan clean Linux CI as a separate supporting change beside M0.1 and record its first real run | Toolchain, lockfile, tested revision and results. Provision locked dependencies before offline runs. |
| Parser, UI and protocol suites | S2, S3 and B1 | Clean dependency install, type checks, licensed fixtures, stale-response tests and interaction recordings using synthetic projects |
| Native compiler and fault tests | A1, A2 and A5 | Deterministic frame traces, sanitizer runs, lifecycle failures, queue and disk error cases. Keep instrumented runs separate from timing measurements. |
| Installed, hardware and client tests | Early smoke, then M1, M3 and M4 | Platform matrix, exact binaries, actual devices and routes, plugin versions, model delivery evidence and known gaps |

### Status and session handoff

The package tables here hold current state. Detailed files in `docs/plan/` hold scope and acceptance examples. Keep one row per package. Use **Proposed** for unapproved later scope, **Planned** for pending work, **Ready** for an actionable assignment, **In progress** for work underway, **Blocked** with a reason, and **Verified** only after scoped evidence and independent review. An experiment may pass while its package remains open.

On a pause, keep partial work intact. Record the last confirmed state and first unfinished assertion. On completion, link the evidence, advance only satisfied dependencies and update the [handoff](../LIBRECOMPOSE_START_EN.md#next-development-session). Store longer sanitized reports under `docs/compatibility/` as they become available. Add a dated entry below for a meaningful transition. Capture the working tree when there is no commit yet.

| Date | Package and state | Change and evidence | Remaining work |
|---|---|---|---|
| 2026-12-16 | Preparation · Verified on Linux | [Baseline checks](#preparation-results) and initial repository `c8c4d00` | Prototype assumptions required review |
| 2026-12-17 | Design review · Completed | [ADR 0002](adr/0002-architecture-check.md) and [graph probes](research/probes/README.md#juce-graph) | Resolve model and engine choices |
| 2026-12-18 to 19 | F0 · Documented | [External audit](research/audit-index.md#first-review), [re-audit](research/audit-index.md#re-audit), [final results](#final-audit-results) and [ADR 0003](adr/0003-foundations.md) | M0.1 ready for assignment. No product feature verified. |

For a session that ends mid-package, use this short record in the current checkpoint. Replace it when work resumes and retain the evidence links in the history above.

```text
Date, package, status and owner
Base revision, changed paths and local or published state
Last working behavior and first failing or pending assertion
Commands, environment, outcomes, skips and review findings
Open decision or blocker, owner and affected step
Next bounded action and evidence needed to close it
```

## Setup and evidence

Use CLion for project work. The Linux installation inspected on 17 December was CLion 2026.3.1 with the Rust plugin. The IDE could not bind its directory-lock socket in the restricted environment. A live import and debugging run remain unverified.

Run `./scripts/doctor.sh` to inspect available tools and compare optional research HEADs. It checks versions and presence, without certifying a build or a clean checkout. Run `./scripts/check.sh` for the common development check. With a fresh rustup installation, provision the pinned tools first using `rustup toolchain install 1.100.1 --profile minimal --component rustfmt --component clippy`. For an optimized test run use `cargo test --workspace --locked --offline --release`.

| Area | Setup and next check |
|---|---|
| Linux x86_64 | For the [Tauri candidate](https://v2.tauri.app/start/prerequisites/) provide WebKitGTK 4.1 and GTK 3 development files. For the JUCE CMake build provide CMake 3.22+ and a generator such as Ninja. Choose a package baseline separately. Test the installed helper on X11 and in a Wayland session with XWayland. Record the actual backend. |
| macOS Apple Silicon | Install Apple developer tools and the pinned Rust components. Run both scripts on arm64. When native targets exist, build the matching helper and desktop, bundle and sign nested binaries, verify plugin loading and editor focus after installation, and repeat capture and export on CoreAudio. The graph probe shell script uses Linux linker flags. |
| Real audio | Use an explicitly selected interface and test material. Start at 48 kHz / 256 frames. Check 44.1 kHz and multiple block sizes. Measure loopback error and variance at 48/96 kHz. Verify each M6 input separately before a one-hour six-channel test. Record channel maps, monitor path, xruns, queue peaks and discontinuities. |
| Further decisions | Before the first distribution, confirm minimum OS versions, default sound availability, supported plugins, track and latency budgets, required behavior on DSP crash, and final package and license metadata. |

Record OS, architecture, tool versions, exact revisions, build flags, display and device backend, workload and observed failures with each relevant run. Keep private media out of reports. See the [preparation results](#preparation-results) below.

## Final audit results

19 December 2026. [Reproduction notes](research/probes/final-checks.md) cover the numerical counterexamples, closed-take recovery gap, graph traces, import checks, mock MCP and ABI tests. [ADR 0003](adr/0003-foundations.md) resolves the engineering start criteria. No feature package has passed. G1–G3 remain open.

## Preparation results

16 December 2026, CachyOS x86_64. Rust and Cargo 1.100.1, rustfmt 1.11.0, Clippy 0.1.100. All six research HEADs matched the [source inventory](research/probes/README.md). CMake 4.4.2 and Ninja 1.13.2 were available inside CLion, outside the default PATH. WebKitGTK 4.1 was missing from pkg-config. Surge XT was absent from the checked VST3 directories.

- Formatting and Clippy passed, as did all nine Rust tests in debug and release. The common checks also passed in a separate copy with an empty Cargo cache and no research checkouts. The workspace has no external Cargo dependencies.
- The [JUCE graph](research/probes/README.md#juce-graph) passed 20 synthetic runs. The [recording file probe](research/probes/README.md#offline-recording-file-probe) reproduced six cases, including 48,000 physical frames with only 16,384 returned after an interrupted checkpoint.
- The [notation probe](research/probes/README.md#notation) passed all six checks with the verified alphaTab 1.9.0 module. The [mock MCP probe](research/probes/README.md#mcp) passed with SDK 1.30.0 and Zod 4.4.3, including stale rejection and eight exact synthetic samples. npm installation hit a DNS error and the offline metadata cache was incomplete. A temporary extraction of integrity-checked cached packages enabled the run. A clean npm install remains unverified.
- Tracktion was reviewed from source. The [earlier patched upstream run](research/probes/README.md#tracktion-engine) was not repeated. No WebView, VST3 plugin, live device, packaged application, model listening or macOS build/runtime was tested during preparation.
