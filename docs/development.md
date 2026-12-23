# Too Loud development plan

[Handoff](../LIBRECOMPOSE_START_EN.md) · [Documentation map](README.md) · [Architecture diagrams](architecture/README.md) · [Roadmap](architecture/17-development-roadmap.md) · [Foundation contract](adr/0003-foundations.md) · [AI decision](adr/0004-ai-studio.md) · [Project history](adr/0005-project-history.md) · [AI packages](#ai-studio-delivery) · [Final audit](research/final-audit.md) · [Owner decisions](#decisions-and-failure-responses) · [Checks](#setup-and-evidence)

## Current checkpoint

**23 December 2026 · M0, [S1](compatibility/s1-multi-instrument-score.md) and [AI1](compatibility/ai1-bounded-work.md) are verified and delivered to `main`. The [corrections after the architecture review of AI1](compatibility/ai1-bounded-work.md#architecture-review-and-corrections) are rechecked by the owner and published with them.** AI1 works in memory with a scripted caller and a mock sound. Seven of the 45 feature packages are complete. F0 records the engineering baseline. [macOS on Apple Silicon is the primary target](#platform-priority). The current test evidence covers Linux x86_64.

**[S2](compatibility/s2-desktop-editor.md) is open on the local branch `s2-first-bar`.** A window writes the first bars of a guitar in notation and TAB on Linux. It has not run on a Mac, and the owner has not decided on the renderer's credit (D-03).

| Resume field | Last verified state |
|---|---|
| Working base | Start from current `main` on [jecacs/tooloud](https://github.com/jecacs/tooloud). The published S1 history includes `909004d`, `c0e152d`, `8fccad3` and `cbe6b89`. The [split of the edit draft](compatibility/editing-core-split.md) follows from `04304f2` to `7065e68`, then the [tie validation](compatibility/validation-tie-index.md) and AI1 at `10068d4`. The corrections of AI1 follow from `a825d6a` to `65fa00f`, which the owner rechecked on 22 December 2026, and `9835f2d` with what that recheck asked for. They were published on 23 December 2026. The Rust packages are `librecompose-project-core` and `librecompose-ai-studio`. S2 starts from `d1503f0` on the local branch `s2-first-bar` and adds a [desktop beside the workspace](../apps/desktop/README.md). Check the actual checkout before editing. |
| Implemented | M0.1–M0.5 (`librecompose-project-core`: immutable validated project snapshots, one-pass linked projections, typed atomic `CommandService` with session Undo/Redo and receipts, reviewable proposals with derived dependencies and scoped `Delegate` grants, exact step-tempo maps with pre-roll, performance forms, immutable audio sources/clips with continuous splits and revision-bound occurrence links, and deterministic playback lists) plus [S1](compatibility/s1-multi-instrument-score.md): three-family `InstrumentAssignment` (`Fretted`, `Pitched`, `Percussion`), typed `NoteContent` and `DescribedContent` (`Option<TabNote>`), 2-staff piano, guitar, playable 4-string bass, B♭ clarinet transposition and spelling, named drum kits with independent MIDI mapping, fret-preserving and pitch-preserving `RetunePart`, metered measures and pickups with empty-gap vs rest diagnostics, exact rational tuplets, separate `GraceEvent`s, staff clefs/written key signatures/dynamics, explicit ties including branching ties across repeats with bounded O(form + notes + ties + emitted) tie-aware playback and preflight, ordinary repeat markers, bar-relative `WrittenTempo` marks, and transactional structural/copy/delete commands with full dependency/grant/rebase coverage. The [review corrections](compatibility/s1-review-corrections.md) bound copies before allocation, keep ties through copies across repeats and endings, judge instrument changes in a batch by their net effect, make grace notes editable and order tie continuations by performance. [AI1](compatibility/ai1-bounded-work.md) adds isolated work versions to the core, with stable changes, their prerequisites and selective approval. `librecompose-ai-studio` around it gives a scripted caller bounded runs with separate rights, limits, a deadline, cancellation and private jobs. Its sound and its render worker are mocks. [S2](compatibility/s2-desktop-editor.md) adds the first desktop window: blank entry in notation and TAB, linked selection, a choice of fingering, Undo and Redo over one Rust session. No persistence, native host, product recorder, MCP bridge or model connection yet. |
| Completed | Initial research, [foundation build](#preparation-results), [engineering decisions](#final-audit-results), [M0.1–M0.5](plan/core.md) at `3b4f6b8`, [S1](compatibility/s1-multi-instrument-score.md) and its [review corrections](compatibility/s1-review-corrections.md), two core checkpoints ([split](compatibility/editing-core-split.md), [tie validation](compatibility/validation-tie-index.md)) and [AI1](compatibility/ai1-bounded-work.md) with its corrections after the architecture review. The Linux suite passes **918 tests** per profile, two of them from S2. |
| First action | For S2, run the [first keys](../apps/desktop/README.md#try-this-first) on a Mac with Apple Silicon and take the [open decisions](compatibility/s2-desktop-editor.md#decisions-for-the-owner). For other work, follow the next assigned package and its [prerequisites](#integration-order). S3 and A2a can start independently. A3 needs A2a, A1 needs A3, and P1 needs A3 and the A5a registration contract. AI2 waits for A1 and B1, AI3 for A4 and P2. For desktop or audio work, identify the Mac checks and record which can run. |
| Stop boundary | AI1 stops at the in-memory Rust service with a scripted caller, a mock sound and a mock render worker. S2 stops at the [first editor](compatibility/s2-desktop-editor.md#boundaries): no files, sound, import or complete editing. Do not start S3, S4, A1, A2, AI2 or other packages without assignment. |
| Open checks | Carry forward [S1-D1 through S1-D5](compatibility/s1-multi-instrument-score.md#unresolved-limitations-and-decisions-for-architecture-confirmation), the [AI1 boundaries](compatibility/ai1-bounded-work.md#boundaries-of-support) and M0 decisions C1–C16, R1–R15 and T1–T16. The editor ran in a WebView on Linux only. Native macOS, device and client tests remain pending. [G1–G3](#qualification-gates) are open. |

**Product outcome.** Give GPT over MCP or the in-app agent a studio task. It can write editable parts around a take, operate installed VST3 controls, assess the sound, revise it, run an authorized recording session, edit takes, mix and deliver a master. Each step must expose what happened and preserve the musician's main project until approval. The agent can tune guitar and keyboard sounds against a description or reference. A teacher can also listen to a performance, identify a specific difficulty, assign a playable exercise and compare the next attempt. [ADR 0004](adr/0004-ai-studio.md) defines the limits.

**First integrated proof.** Start from blank or Guitar Pro, record a guitar, request an ensemble, change a real plugin on a work version and revise a measured imbalance. Hear the difference at matched level, keep selected changes in one undo and reopen. Repeat manual work offline. M1 joins [AI1–AI4](#ai-studio-delivery) and B2. Model listening, hands-free recording and the [whole song](plan/ai-studio.md#ai10) each need later evidence.

## Platform priority

**macOS on Apple Silicon (arm64) is the reference platform.** Use it first for editor and shortcut decisions, native VST3 windows, CoreAudio recording and installed applications. Linux x86_64 is the second target with its own build and runtime checks. **Windows is optional.** Windows work can be scheduled separately and does not block macOS or Linux delivery. [ADR 0006](adr/0006-platform-priority.md) records the owner's decision.

Keep shared project behavior portable. Work on Linux can proceed in parallel. If a Mac is unavailable, run the portable checks, label the Mac cases **not run** and name the first outstanding check in the handoff. Keep [G2](#qualification-gates) open until its signed, installed workflow passes on Apple Silicon.

## Start from a clean checkout

Use the directory containing `Cargo.toml`, `AGENTS.md` and `crates/project-core/`. The GitHub project is [jecacs/tooloud](https://github.com/jecacs/tooloud). The local directory name can vary. A source snapshot may have no Git metadata. Check for [CLion or RustRover MCP](../AGENTS.md#ide-mcp) and use the shell if neither is connected to this checkout. Preserve inherited changes. For Git checkouts start with `git status --short --branch` and `git log -1 --oneline`.

1. **Confirm the assignment.** Use the [checkpoint](#current-checkpoint) and the assigned package. Review [ADR 0003](adr/0003-foundations.md) for invariants, [ADR 0004](adr/0004-ai-studio.md) for studio control, [ADR 0005](adr/0005-project-history.md) for history, [ADR 0006](adr/0006-platform-priority.md) for platform priority, the [architecture directory](architecture/README.md) for diagrams and the [decision register](#decisions-and-failure-responses) for anything unresolved. Older audits and chat history are optional.
2. **Check the starting state.** With Bash, a native linker and the [pinned Rust tools](../rust-toolchain.toml) installed, use the commands below from the root. Reuse recent evidence for an unchanged baseline in the same environment. Run the relevant checks on the finished change. The Rust workspace at the root has no external Cargo dependencies. The [desktop](../apps/desktop/README.md) has its own packages and its own check, `./scripts/check-desktop.sh`. Optional missing research and desktop tools are expected on a clean machine. The [setup section](#setup-and-evidence) covers provisioning.
3. **Read the actual code.** Follow the [code quality guide](code-quality.md) for the package under review. The current crates are [librecompose-project-core](../crates/project-core/Cargo.toml) and, around it, [librecompose-ai-studio](../crates/ai-studio/Cargo.toml). The sources and tests of the [core](../crates/project-core/src/lib.rs) and the [studio](../crates/ai-studio/src/lib.rs) are the reference for existing behavior. The [desktop editor](../apps/desktop/README.md#where-things-are) lives beside that workspace. The [module map](architecture/02-module-dependencies.md) separates it from proposed components.
4. **Execute only assigned work.** Follow the package's checks and the [platform priority](#platform-priority). The headless Rust suite runs without an app, audio device, private media, plugin, AI account or sibling checkout. For native features, see [setup and evidence](#setup-and-evidence).
5. **Leave a resumable state.** Inspect the final diff, verify the change, obtain independent review and [deliver the completed feature](../AGENTS.md#deliver-completed-features). Use [the session record](#status-and-session-handoff) to transfer results and the first unfinished action. A missing target or failed test stays visible.

```sh
./scripts/doctor.sh
./scripts/check.sh
cargo test --workspace --locked --offline --release
```

On the branch of S2 expect 918 tests in each profile: 72 unit tests, 824 acceptance tests, 13 documentation examples and 9 compile-fail examples. The acceptance tests are 399 from M0.1–M0.5, 92 from S1, 124 that describe the editing core, 7 on ties in validation, 200 from AI1 and 2 from S2. At the AI1 checkpoint with its corrections, `d1503f0`, there were 916. Before the corrections, at `10068d4`, there were 871. `cargo run --release --locked --offline --example two_endings` shows AI1 step by step. The common script also checks formatting and denies Clippy warnings. Report any difference from the recorded baseline and explain why.

## Milestones

| Stage | Demonstrable outcome | Work packages | Status |
|---|---|---|---|
| Preparation | Developers can reproduce the baseline without a device or external sources. | [Rust checks](../scripts/check.sh) and [research](research/probes/README.md) | Verified on Linux |
| M0 · Project core | Exercise a fret edit, two proposals, undo and a tempo change in headless tests. | [M0.1–M0.5](plan/core.md) | Verified |
| M1 · Integrated studio example | Compose, record two inputs, arrange, tune VST3, revise from local measurements, audition A/B, save, recover and export. | [Editor](plan/editor.md), [audio](plan/audio.md), [storage and MCP](plan/project-and-mcp.md), [AI1–AI4](#ai-studio-delivery) | Pending |
| AI · Studio operation beyond M1 | Qualify both agent interfaces and real listening, then record, edit, mix and deliver a song using the same operations. | [AI5–AI10](plan/ai-studio.md#ai5) alongside M2–M3 | Planned, sequence proposed |
| Sound design · Reference tones | Dial in an editable guitar or keyboard sound using installed plugins and a fixed performance. | [AI13](plan/tone.md#ai13) | Planned |
| Practice · Music lessons | Listen to a take or a live phrase, teach one skill and compare the next attempt. | [AI11–AI12](plan/practice.md) | Planned, sequence proposed |
| M2 · Song production | Assemble a comp, edit clips and performance MIDI, automate a mix and compare bass parts. | [M2.1–M2.5](plan/production.md#m2) | Proposed |
| M3 · Mastering and reliability | Deliver a verified master and recover a session under measured load and injected failures. | [M3.1–M3.3](plan/production.md#m3) | Proposed |
| M4 · Installed release | Install on clean target machines, upgrade projects and repeat the workflow. | [M4.1–M4.4](plan/production.md#m4) | Proposed |

Use dependencies to schedule work. IDs remain stable across reordering. F0 is an engineering record, G1–G3 are qualification tests and lowercase suffixes are checkpoints within a package. Count 5 core, 15 editor/audio/storage/bridge, 13 AI and 12 production and release packages. Milestones and gates add no packages. The [archived brief](archive/brief-2026-11-03.md) used different milestone numbers.

## How we will deliver

The [visual dependency map](architecture/17-development-roadmap.md) follows the package tables below. A gate applies only to its named capability and platform.

| Order | Default outcome | Independent work when separately assigned |
|---|---|---|
| 1 · Model | M0.1 → M0.2 → M0.3. Build the guitar fixture, derive both views, then make an edit reversible. | M0.5a can share agreed rational values. A2a, A5a, S2a and S3a can use synthetic inputs in separate working areas. |
| 2 · Meaning and review | After M0.3, extend the music in S1, add reviewable alternatives in M0.4 and integrate time and placement in M0.5b. Use M0.4 to start AI1 with a scripted planner. | S2 integrates the shell. A3 consumes A2a's synthetic interface. Check early packaging as soon as the shell and helper launch. |
| 3 · Interchange and sound | Integrate S3, A1 and P1 when their inputs exist. Demonstrate editable notation in S4, proposal review via B1 and an editable ensemble in AI2. Try tool-only clients early in AI5a. | A2b and G1 determine which device and DSP combination can proceed to A4. Run G2 and G3 early enough to inform live capture. |
| 4 · Studio | Join A4 playback to P2, A5 and A6. Tune isolated plugin instances in AI3. Integrate S5, then B2 and AI4. Run the [M1 scenario](#m1--integrated-studio-test). | Repeat with AI disconnected and track platform evidence separately. |
| 5 · Production | Qualify AI5 and AI6 independently. Start lessons from recorded attempts before live practice. Pair AI7–AI9 with [M2–M3](#production-and-delivery), then run AI10 before claiming the full workflow. | Bring packaging and upgrade work forward for any approved smaller release. |

These are integration checkpoints. The [direct prerequisites](#integration-order) allow individual experiments earlier. With one available developer, finish the active change and its review before starting a second one. When working concurrently, name the shared data contract, fixture and file owner before assigning edits. No package starts merely because a dependency has passed.

## M0 — One passage, two proposals, one undo

### Implementation order

Use one reviewable change per demonstrated behavior. Each row links to detailed work and negative tests. The core path uses the baseline Rust tools, Bash and a working native linker. Run the [common checks](#setup-and-evidence) after each step.

| Step | State | First deliverable | Acceptance check |
|---|---|---|---|
| [M0.1](plan/core.md#m01) | [Verified](compatibility/m0.1-project-model.md) | Minimal project and score | One 4/4 guitar measure on a project timeline. Local offset, typed identities and a consistent ordinary note `g1`. Preserve a conflicting imported fingering as a diagnostic. |
| [M0.2](plan/core.md#m02) | [Verified](compatibility/m0.2-linked-projections.md) | Linked projections | Edit from either view without duplicating music. Preserve string choice and apply capo and transposition once. |
| [M0.3](plan/core.md#m03) | [Verified](compatibility/m0.3-command-history.md) | Commands and history | Insert, edit, undo and redo with monotonic revisions. A rejected batch changes nothing. |
| [M0.4](plan/core.md#m04) | [Verified](compatibility/m0.4-proposals.md) | Reviewable proposals | Manual and accepted edits agree. Reject stale proposals and changed payloads. An identical retry returns the prior result. |
| [M0.5](plan/core.md#m05) | [Verified](compatibility/m0.5-time-and-placement.md) | Tempo map and clips | Separate the M0.5a time arithmetic from M0.5b placement. Integrate both tempo segments against an exact oracle. Moving a beat anchor preserves source frames and a time-anchored take. |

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

First complete the single-note case, validation and history, then extend to the other rows. S1 adds the real two-staff piano, C♯ and D♭ spelling, B♭ clarinet written C4 sounding at MIDI 58, named percussion sounds independent of MIDI mapping, playable 4-string bass, pickups, exact triplets, separate grace events, branching ties and repeat markers. While the original `BeatPosition::to_frame` helper handles nonnegative positions at one constant integer tempo, M0.5's `TempoMap` computes the full two-tempo arrangement and `WrittenTempo` adds bar-relative tempo marks that move across repeats.

## Integration order

The table gives direct prerequisites for the base integration. See the [AI table](#ai-studio-delivery) for work that starts alongside it. A2a, A5a, S2a and S3a are early standalone experiments. S2 and S3 each include the corresponding experiment. A2 includes both A2a and A2b. M0.5a precedes M0.5b and the latter needs M0.3. Closing M0.5 also requires M0.4 proposal tests. A fixture or mock unblocks experiments. Closing the package requires the real dependencies and the checks in its linked specification. Choose one package at a time per shared module. Parallel work should use separate files and agreed fixtures.

| ID | State | Deliverable | Needs |
|---|---|---|---|
| [A2](plan/audio.md#a2) | Planned | A2a dry-first handoff with synthetic DSP, then A2b supervised VST3 host and scanner | Baseline and synthetic plan. Check [D-09](#decisions-and-failure-responses) before JUCE integration. |
| [A3](plan/audio.md#a3) | Planned | Scheduler-neutral dispatch contract and linear executor fixture | A2a |
| [S1](plan/editor.md#s1) | [Verified](compatibility/s1-multi-instrument-score.md) | Multi-instrument domain and musical command tests | M0.3 |
| [S2](plan/editor.md#s2) | [Open](compatibility/s2-desktop-editor.md): works on Linux, waits for macOS and the owner | Desktop shell, blank entry and renderer decision | M0.3 |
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

**Parallel starts.** M0 is complete. S1 and S2 can start when assigned. If independently assigned, A2a can start with fixed events and A5a with generated inputs in separate areas. A3 follows A2a, since it consumes A2a's synthetic interface. Shell startup, layout experiments and licensed fixture collection can also start before S2 integration. With M0.3 verified, S1 can extend the command model while the desktop consumes a fixed projection in S2. Coordinate changes to the Rust model with M0.4–M0.5.

**Merge points.** After S1 and M0.5, S3 can integrate. A1 also needs the A3 fixture contract. P1 additionally needs the A5a registration contract. A5 live can run alongside P2 after its gates. Integrate in S5 before testing actual client audio delivery in B2. Start installed-helper smoke tests when S2 and A2 can launch together.

## AI studio delivery

The [studio](plan/ai-studio.md), [teaching](plan/practice.md) and [tone](plan/tone.md) specifications contain musician requests, fixtures, owners and pass criteria. Implement the headless behavior first, then connect it to the real adapter or hardware. Reuse the same domain operations for hand edits, GPT over MCP and the built-in agent. A model can be replaced without migrating projects. See the [control flow](architecture/07-ai-and-mcp.md) and [dependency diagram](architecture/17-development-roadmap.md#build-studio-control-alongside-the-daw).

| ID | State | Deliverable | Needs |
|---|---|---|---|
| [AI1](plan/ai-studio.md#ai1) | [Verified](compatibility/ai1-bounded-work.md) | Bounded tasks, isolated versions, selective review and single commit in memory | M0.4 |
| [AI2](plan/ai-studio.md#ai2) | Planned | Editable guitar/TAB, bass, drums and keys from a scoped request | AI1, S1, A1, B1 |
| [AI3](plan/ai-studio.md#ai3) | Planned | Discover and tune actual installed VST3 parameters on isolated instances | AI1, A4, P2 |
| [AI4](plan/ai-studio.md#ai4) | Planned | Local render, measurement-driven revision, level-matched A/B, selective commit and undo | AI2, AI3, A6, S5 |
| [AI5](plan/ai-studio.md#ai5) | Planned | External GPT/MCP and in-app planner, scoped processed evidence and actual model listening | AI4, B2. AI5a tool trials can start after B1 |
| [AI6](plan/ai-studio.md#ai6) | Planned | Delegated transport and a bounded two-input recording session | M1 |
| [AI7](plan/ai-studio.md#ai7) | Planned | Count-in, punch, loop takes, comping and reversible cleanup | AI6, M2.2 |
| [AI8](plan/ai-studio.md#ai8) | Planned | Revise a mix with routing, sends, effects and automation | AI4, M2.4 |
| [AI9](plan/ai-studio.md#ai9) | Planned | Meet chosen mastering targets and verify a separately authorized export | AI8, M3.1 |
| [AI10](plan/ai-studio.md#ai10) | Planned | Supervised song workflow on both adapters with optional local voice controls | AI5, AI7, AI9, M2.5 |
| [AI11](plan/practice.md#ai11) | Planned | Assess a selected take, teach a short exercise and compare a retry | AI5. AI11a fixtures can start after AI2 and B2 |
| [AI12](plan/practice.md#ai12) | Planned | Live practice with local feedback on a selected input and no saved take | AI11, AI6 |
| [AI13](plan/tone.md#ai13) | Planned | Assess feasibility and tune guitar and keyboard chains against a description or reference | AI5. Start controlled trials with AI3 and AI4 |

The full studio workflow is a product goal. AI5–AI13 ordering, preset names, voice interface and release cuts are planning choices. A package that needs a later DAW feature waits for that feature. AI5 and AI6 can proceed independently. The [teaching path](architecture/18-practice.md) runs alongside song production without waiting for mastering. Recording and mix trials can use a scripted authorized caller before model qualification. The full song requires real adapters and a verified audio-driven revision. Keep distinct results for each client, provider, model, platform and plugin version.

**How to extend the studio.** When a musician-facing operation lands, record its typed inputs, required read and write scopes, dry run or state preconditions, result, failure, retry and undo behavior. Add it to the authorized capability list or give the reason it is local-only. Check parity using one fixture for manual and adapter paths. Never claim access to every control solely because an adapter connects.

### Early demonstrations

Use these checkpoints to expose integration failures before the complete studio test. They do not require new milestones.

| First available combination | Show the musician |
|---|---|
| M0.3 + S2 | Type a note, edit its fret, click the same note in both views after resize, then undo. |
| M0.4 + B1 | Compare two proposed edits with the desktop open. Reject one. Accept the other once across a reconnect. |
| M0.4 + AI1 | Stage alternatives, select one subset, invalidate it with a concurrent edit and cancel. Main stays intact. The example `two_endings` prints it. |
| AI2 | Inspect and edit the generated drum, bass, guitar and keys parts. Check attacks without any hosted model. |
| AI3 + A6 | Restore a named VST3 on a trial instance, change a real control, render and verify the live instance stayed unchanged. |
| S4 + A4 + P2 | Connect a minimal playback control and save command. Open a GP fixture, change one note, hear the change, then reopen with its preset. |
| A5 + A6 | Record against the passage, export a dry stem and align its first marked transient against the source. |

### Interfaces to agree before parallel work

| Producer → consumer | Minimum shared contract | Rejection case |
|---|---|---|
| Core → UI and MCP | Project identity, expected revision, operation identity, typed commands, affected IDs, diagnostics and acknowledged revision | Wrong project, stale revision, changed retry or revoked grant |
| Importer → score → renderer | Stable source IDs, musical coordinates, written and sounding values, view IDs, document revision and layout generation | Obsolete geometry, lost spelling or ambiguous string |
| Compiler → worker | Session, negotiated rate, occurrence, ordered frame events, plan ID, graph revision and target instances | Stale plan after replacement or device change |
| Recorder → storage | Take and source IDs, channel map, frame extents, placement, correction, durable checkpoints and gaps | Successful enqueue without checked write and sync |
| Planner → application service | Qualified actions, grant generation, project and work revision, task and operation identities, remaining budgets and destination | A changed client, expired budget, hidden data in a result or self-approval |
| Session → recorder | Expected device and transport generations, input map, take identity, start and stop bounds, status and registration receipt | Replayed start, stop targeting another take or revoked capture |
| Snapshot → render and review | Exact proposal, score, mix, plugin and take versions, occurrence, source scope, interval and render settings | Changed sound, unapproved mix or busy worker |

Agree on values and failing examples first. Add a serialized schema only at the first process or file boundary. Keep control messages bounded and separate from callback data. No adapter owns a second editable history.

## M1 — Integrated studio test

Follow [the score](architecture/04-score-and-notation.md), [recording](architecture/10-recording-pipeline.md), [approval](architecture/07-ai-and-mcp.md) and [recovery](architecture/13-storage-and-recovery.md) paths.

Use macOS on Apple Silicon as the first reference setup for the [shared example](#shared-musical-example) and S1 piano and percussion fixtures. Run from blank and from a licensed GP fixture. Keep an automated variant with generated signals and deterministic processors and a separate musician run with installed plugins, actual inputs and an MCP host. Record results per platform.

1. **Write and hear.** Enter the passage, edit a chord, copy a measure, undo and redo. Set tempo, add a repeat and assign instruments and an effect. Play, loop, seek and stop. Check occurrence, tied attacks and the absence of duplicate TAB attacks.
2. **Capture.** Select two inputs, arm in the desktop and record dry audio during playback. Ask for a proposal while recording. A topology edit and an exclusive render must return busy and preserve every expected input frame. Stop manually and verify the take's channels, alignment and digest.
3. **Compare.** With transport stopped, grant a selected passage and finalized dry source only. Keep mix playback and processed comparisons inside the desktop. Render the original and both alternatives, then play the prepared excerpts. Verify access denial for an unrelated track. Change the mix to invalidate approval, refresh and accept A once. Query the outcome after a lost response and reject B. Undo restores the original with a newer revision.
4. **Arrange and revise.** Grant bounded changes to new parts and the candidate plugin, without access to unrelated material. Run [AI2](plan/ai-studio.md#ai2) from the protected riff. Use [AI3](plan/ai-studio.md#ai3) to change a verified installed parameter on a separate instance. In [AI4](plan/ai-studio.md#ai4) prove that a changed measurement changes the next edit. Compare at matched audition level, choose only drums and bass, refresh the selected audition and approve once. Undo restores the whole previous mix and score. Redo, then cancel a fresh run and check that the live graph and take digests are unchanged. Keep all processed evidence local.
5. **Save and restore.** Change a native preset, save the project with the accepted rhythm section and reopen it with AI disconnected. Compare source events, string choices, graph state, tempo, sound and unchanged media. Reopen without one plugin and retain its state. Reconnect a client only with valid authorization.
6. **Deliver.** Export MIDI, stems and stereo WAV. Check event timing, common start, compensated frames, tail length, levels and cancellation. Reopen the output independently. A deterministic path must meet its declared numerical tolerance.
7. **Recover.** On disposable data, time out a scanner, interrupt a take and restart a failed helper. Verify recovery into new media, document survival, explicit gaps and the last acknowledged sound state. Run again without an agent.

Close M1 on a named reference setup only after B2, AI4 and the combined workflow pass. Keep unsupported combinations visible. A mock MCP exchange, decoded bytes or local measurements cannot establish model listening. If no host forwards audio, qualify the measurement path and leave listening for that client explicitly unsupported. AI5 still needs at least one independently qualified real listening route. Cross-platform support requires [M4](plan/production.md#m4).

## Production and delivery

These rows are the proposed DAW and release route. Pair clip and comp commands with AI7, routing and automation with AI8 and master controls with AI9. The full studio and teaching candidate also needs AI10, AI12 and AI13. A smaller first release is an owner decision. The [production specification](plan/production.md) gives the checks for each row.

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
| [M4.2](plan/production.md#m4) | Proposed | Signed installed macOS arm64 build (primary) | G2 and the candidate checks. The full route needs M3.1–M3.3, AI10, AI12 and AI13. Earlier releases use in-scope checks. |
| [M4.1](plan/production.md#m4) | Proposed | Installed Linux x86_64 build | Same candidate checks, qualified independently on Linux. |
| [M4.3](plan/production.md#m4) | Proposed | Upgrade, transfer and rollback | M4.2, M4.1 |
| [M4.4](plan/production.md#m4) | Proposed | Release readiness decision | M4.3 and installed regressions |

## Qualification gates

These checks require evidence beyond the current Rust workspace. Record results for each candidate and platform with an explicit test scope. The [final audit](research/final-audit.md#qualification) maps risks to the [detailed experiments](research/audit-index.md#registers).

| Gate | State | What must be demonstrated | Affects |
|---|---|---|---|
| G1 | Not run | Real interface loopback, real VST3, numbered dry inputs, latency and dropout evidence through overload, hang and crash. Report monitoring separately. | A4 on the named setup and any recording continuity claim |
| G2 | Not run | Signed helper on Apple Silicon, permissions, native plugin UI, CoreAudio and actual WebView. A hosted build alone is insufficient. | Live A5 on macOS and M4.2 |
| G3 | Not run | Controlled storage interruption on disposable media, verified recoverable ranges and original preservation. Process exits alone cover a different failure. | Live A5 and power-loss claims for P1 and A5 |

Real WebView editing belongs to S2. B2 records dry-source support per client and model. AI5 checks actual audio-driven revision and processed disclosure separately. Report unsupported listening separately from local analysis. Neither blocks the first in-memory note.

## Decisions and failure responses

D-16 through D-18 extend the original register for lessons, sound design and platform priority. **Revised** identifies a change to an earlier scope decision. Use the original [D identifiers](research/audit-index.md#registers) to trace rationale through the [final assessment](research/final-audit.md#tradeoffs-and-owner-decisions). **Baseline** records an engineering direction. **Open** records a choice, permission or experiment still needed. Record the date, owner and reason when a choice is resolved. No row grants access to hardware, external services or publication.

| ID | State | Decision point | Current direction and remaining choice |
|---|---|---|---|
| D-01 | Open | Audio and owner before promoting A2a | Target uninterrupted dry capture through plugin crashes. Decide what continuity and monitoring fallback to guarantee. A shared process cannot qualify crash continuity. |
| D-02 | Baseline | A3 before freezing A1 or P1 | Keep Rust as authority and start with a linear executor. Exclude a derived Tracktion Edit. Compare lower-level schedulers only if measured demand warrants it. |
| D-03 | Open | Owner before S2 closes | alphaTab 1.9.0 requires a visible "♪ alphaTab.net" in scores of more than ten bars, and the editor keeps it. Decide whether the product accepts it, or ask the maintainers for another credit. Verovio is the [fallback](../tests/renderer-comparison/README.md#recommendation). |
| D-04 | Open | Owner before S2 closes | The [comparison](compatibility/s2-desktop-editor.md#the-two-renderers) of both renderers on the same scores recommends alphaTab 1.9.0. It ran in Chrome on Linux. Keep format ingestion separate. |
| D-05 | Open | B2 and AI5 before claiming listening | Distinguish tool execution, DSP, audio delivery and blind discrimination per route. Select providers, remote pairing and cost ceilings before enabling that route. |
| D-06 | Revised 20 Dec | B2, AI4 and AI5 | [ADR 0004](adr/0004-ai-studio.md#disclosure) retains dry-only B2. Allow processed evidence only with separate destination grants and verified contributing history in AI5. Unknown provenance stays local. |
| D-07 | Accepted 20 Dec | Owner selected option C | [ADR 0005](adr/0005-project-history.md) separates session Undo/Redo, permanent explicitly saved versions and crash recovery so a musician can compare and restore earlier work across sessions. P1 still needs storage evidence. |
| D-08 | Revised 20 Dec | M0.4, AI1 and AI6 | The owner requested autonomous studio work. [ADR 0004](adr/0004-ai-studio.md#run-contract) permits bounded work versions, a desktop commit and separately scoped recording. Set and test session and cost limits per deployment. |
| D-09 | Revised 20 Dec | Owner before outside contributions or JUCE integration | [Too Loud Source License 1.0](../LICENSE) permits paid studio work and restricts commercial code reuse. Verify rights, incoming terms and [JUCE licensing](../THIRD-PARTY-NOTICES.md) before combining or distributing. No vendor entitlement assumed. |
| D-10 | Open | Product scope and S2a/S3a | Decide printing, accessibility targets, broader interchange, polymetre, localization and built-in sound. Name the initial instrument, effect and articulation profile for A2. |
| D-11 | Open | Desktop and packaging before target tests | Confirm access to Apple Silicon hardware, which [S2](compatibility/s2-desktop-editor.md#results-by-platform) and G2 need, minimum OS versions and signing arrangements. S2 ran on Linux with WebKitGTK 2.54.5. |
| D-12 | Open | Before G1 | Confirm loopback authorization, routes, test material and interface. Never substitute the default microphone. |
| D-13 | Baseline | A4 | Reject incompatible changes visibly while rolling. Validate range replacement before accepting live edits. Never stop a take for an edit. Enforce the separate local recording bounds. |
| D-14 | Open | Owner before announcing a release | Estimate from the first increments. A candidate first delivery is reliable M1 plus applicable M3 checks and M4 packaging and upgrade. Describe precisely which AI packages ship. M2 and deeper mastering stay on the roadmap. |
| D-15 | Open | G1 and M3.2 | Set tested minimums for systems without realtime scheduling, plugin load, track count, timing and warning or refusal behavior. |
| D-16 | Open | AI11 and AI12 | Start with guitar TAB. Validate thresholds, calibrated latency, false corrections and live feedback with musicians before expanding support. |
| D-17 | Open | AI3 and AI13 | Select available plugin versions and authorized reference material for guitar DI and keyboard MIDI. A vendor name gives no guarantee of parameter coverage. |
| D-18 | Accepted 21 Dec | Owner selected macOS first | [ADR 0006](adr/0006-platform-priority.md) prioritizes macOS on Apple Silicon, retains Linux x86_64 as the second target and makes Windows optional. D-11 covers outstanding setup choices. |

## How to close a package

Use [DDD, KISS and DRY](code-quality.md) in the review. Identify the owner of the rule, the simplest complete implementation, any duplicated policy and the relevant failure test. For a hot path, explain its work bound, allocation and shutdown behavior. Use the [evidence by change type](code-quality.md#what-a-reviewer-should-verify) to select additional checks.

1. **Start** from a named outcome and a failing example. Check its dependencies, including the [external gates](research/final-audit.md#qualification). Use the proposed directories only when the first working target needs them. Preserve the domain library's independence from UI, protocol, file and native dependencies.
2. **Build** the smallest integrated path, including its error cases. Lock the dependencies that actually built. Keep sibling research trees out of product builds. Record provenance for fixtures, fonts and other assets.
3. **Verify** with the appropriate checks below. Keep the existing offline Rust check usable. Add a repeatable command for each new target when introduced. A check that could not run remains marked `not run` with its cause.
4. **Review and record** the actual change and evidence independently. Resolve findings and repeat affected checks. Update this plan and the [handoff](../LIBRECOMPOSE_START_EN.md) together when the next step changes. Put design changes in a new ADR and attach the deciding experiment.
5. **Deliver the completed feature.** Follow the [standing authorization](../AGENTS.md#deliver-completed-features). Commit the reviewed result and push it to `origin/main` without a separate confirmation or duplicate full test run. Report the verified remote commit. Keep a paused or blocked package local.

| Verification work | When to add it | Evidence |
|---|---|---|
| Rust formatting, Clippy, debug and release tests | Run locally. Prioritize a clean macOS arm64 run when adding CI and retain Linux x86_64 coverage | Toolchain, lockfile, tested revision and results. Provision locked dependencies before offline runs. |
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
| 2026-12-19 | Documentation · Handoff tested | A fresh reader identified the M0.1 scope, tests, stopping point and resume procedure using a source snapshot alone. The common checks and nine release tests passed with empty Cargo storage. [Architecture maps](architecture/README.md) describe design status. | M0.1 remains Ready. No new feature evidence. |
| 2026-12-20 | Studio scope and licensing · Documented | [ADR 0004](adr/0004-ai-studio.md) and [AI1–AI13](#ai-studio-delivery) extend the studio plan. [Source terms](../LICENSE) separate commercial music production from commercial code reuse. A clean Linux source snapshot passed formatting, Clippy, nine tests in each profile, relative links and parsing of 50 Mermaid diagrams. The 45 packages form an acyclic roadmap. Cargo resolves the new license file. | M0.1 remains Ready. No agent, client, plugin or recording capability has been verified. |
| 2026-12-20 | M0.1 · Verified locally | [Evidence](compatibility/m0.1-project-model.md): the in-memory project model in `crates/project-core`, 60 acceptance tests, 12 new unit tests and 11 documentation tests. Common checks and release tests passed on Linux. An independent review accepted the change with fixes. Commit `b7289bb` resolved the findings and a recheck passed. Branch `m0.1-project-model`, committed locally, not pushed. | The owner confirms the recorded M0.1 choices. M0.2 waits for assignment. |
| 2026-12-20 | M0.1 · Accepted by architecture review | The review [accepted M0.1 and its decisions](compatibility/m0.1-project-model.md#architecture-review). Follow-up `50c36b0` adds regressions for capo plus relative fret and for a dotted eighth that ends on the bar line. Each fails against its target mutant. The domain diagram now shows staves owning voices and one note per event. 94 tests pass in each profile. | M0.2 assigned. |
| 2026-12-20 | M0.2 · Verified locally | [Evidence](compatibility/m0.2-linked-projections.md): one-pass notation, tablature and attack views, explicit tunings with a highest fret and capo, a key-signature spelling policy, and pure fret and written-pitch edit proposals in `crates/project-core`. 55 acceptance tests, 10 new unit tests and a release measurement show linear bulk projection. An independent review accepted the change with fixes. Commits `ca85cac` and `223f64c` resolved the findings, and a recheck passed. Branch `m0.2-linked-projections`, committed locally, not pushed. | The owner confirms the M0.2 choices. M0.3 waits for assignment. |
| 2026-12-20 | M0.2 · Corrected after architecture review | The owner reported that the [architecture review](compatibility/m0.2-linked-projections.md#architecture-review) accepted the architecture and required two corrections. `05b3cd8` reads a tuning only up to its string limit. `de6d987` keeps the spelling and override of a note whose displayed written pitch is confirmed, refining E6. `eb67cec` adds the review's five coverage probes and `a02eb77` corrects two code comments. An independent review of these corrections accepted them with fixes, which `f17062e` and `693570d` resolve. A recheck passed with remarks on wording, which `41be0e5` resolves. The review's four failing tests now pass in debug and release, and 176 tests pass in each profile. | The owner confirms the M0.2 choices, including the temporary spelling policy E10, and decides D-07 before M0.3 history semantics are final. M0.3 waits for assignment. |
| 2026-12-20 | M0.2 · Accepted and M0.3 · Ready | Final review of `7eb65a9` passed all 176 tests and all nine external review cases in both profiles. The owner selected [D-07 option C](adr/0005-project-history.md). | Start [M0.3](plan/core.md#m03) on the integrated main branch. Disk storage and version comparison remain future work. |
| 2026-12-20 | M0.1 and M0.2 · Published to main | `306199e` includes both reviewed packages, the checkout path corrections, ADR 0005 and the M0.3 assignment. The owner authorized [automatic delivery of completed features](../AGENTS.md#deliver-completed-features) to main. | M0.3 remains Ready. |
| 2026-12-20 | M0.3 · Verified and delivered | [Evidence](compatibility/m0.3-command-history.md): one `CommandService` entry point for typed atomic batches, Undo and Redo, checked against project, session, revision and operation identities, with session receipts for retries, rests, chords and string-conflict diagnostics in `crates/project-core`. 87 acceptance tests, 5 new unit tests, a documentation example, 40 targeted mutants and a release measurement of edit and history costs. An independent review accepted the change with fixes, which `5b8c1ea` and `802046d` resolve. Its recheck passed with remarks, which the delivery commit resolves. 269 tests pass in each profile. | The owner confirms the M0.3 choices C1–C13. M0.4 waits for assignment. |
| 2026-12-20 | M0.3 · Corrected after architecture review | The owner's [architecture review](compatibility/m0.3-command-history.md#architecture-review) of `ec1a4a5` kept the design and required corrections. Raw identities no longer bind to entities their batch created. Chords hold at most 128 notes, and string conflicts are bounded to 4,096 pairs per project with an explicit error. A refused playability promise locates every note it names. Unchanged diagnostics are shared between snapshots. The review's ten cases, six of which failed at `ec1a4a5`, pass in both profiles, as do 288 project tests and 55 targeted mutants. An independent review accepted the corrections with fixes, which `546e3df` and the delivery commit resolve, and its recheck passed with remarks. | The owner confirms C1–C16. M0.4 waits for assignment. |
| 2026-12-20 | M0.3 · Recheck follow-up | The owner's recheck of `4beeebb` accepted the corrections and reported one nonblocking C16 issue. A command that leaves a note or its length as it was no longer counts among the note's contributing commands. The recheck's three cases, a guard for an enharmonic step and seven tests from the independent review of the follow-up are in the shared tests. The [evidence](compatibility/m0.3-command-history.md#architecture-review) for C5, C11, C12, receipt retention and costs is corrected. 299 tests pass in each profile, and the eighteen contributor mutants, eleven of them new, are killed. The review's recheck passed with remarks, which are resolved. | M0.4 and M0.5 are assigned together and in progress. |
| 2026-12-20 | M0.4 · Verified and delivered | [Evidence](compatibility/m0.4-proposals.md): reviewable proposals over the M0.3 command service. A proposal builds an isolated candidate with the same draft and validation, reserves identities from the one identity record and shows its changes note by note. The service derives what it read and wrote and keeps monotonic versions, so an approval publishes only a fresh proposal, once, as one transaction and one undo step, applying only the reviewed cells after disjoint work. The trusted caller reviews, approves and grants. Delegates only propose within a grant, and Undo can name its transaction. 47 acceptance tests, 2 unit tests, a documentation example, 45 targeted mutants and a release measurement. An independent review accepted it with fixes after about two million randomized operations against its own model: auditions only of a current base, fourteen tests for surviving mutants, a faster diff, released candidates and per-caller receipts. Its recheck passed with remarks on documentation, which the delivery commit resolves, after another two million randomized operations and 18 mutants. 349 tests pass in each profile. | M0.5 and the M0 exit continue the combined assignment. |
| 2026-12-20 | M0.5 · Verified and delivered, M0 complete | [Evidence](compatibility/m0.5-time-and-placement.md): an exact step-tempo map with signed pre-roll and frames rounded once, built by a parallel developer in its own worktree and integrated after review, then a form of occurrences, immutable sources and clips with beat and elapsed anchors, continuous splits and revision-bound occurrence links, tempo, form and clip commands through the same proposals and history, and a deterministic playback list. The combined M0 exit passes end to end with the repeated-section fixture. Two independent reviews accepted it with fixes: typed source frames and a measured worst case for exact time, then proposals of timing and clips that go stale when the music moves under them, occurrence grants bounded to the passes a change reaches, a playback list that reports what it cannot place, linear clip and link checks and tests for 22 surviving mutants. Both rechecks passed with remarks, which are resolved, after oracle comparisons of 2.7 million frames and 3.8 million playback entries, 720,000 model steps and 178 mutants in the lead's catalogue. 460 tests pass in each profile. | The owner assigns the next package. |
| 2026-12-20 | M0 · Architecture review corrections | [Evidence](compatibility/m0-review-corrections.md): after the external review of `ba31406`, a delegate reads the snapshot, revision and its own proposals only while its grant is live, and its debug form shows the grant alone. The occurrence targets of one grant combine per part through an index built when the grant is issued, so a grant listing every one of 65,536 passes proposes in about 49 ms instead of 1.6 s. Tracks and media collect boundedly with typed errors, `AddClip` and `SplitClip` refuse a full track, and a playback list over 2^21 entries is refused before it is built. An independent review accepted the corrections with fixes, five test gaps and three measured figures, and its recheck passed. The review's external probes, adapted to the new signatures, pass in both profiles, and 199 mutants of the M0 catalogue are killed. 473 tests pass in each profile. | The owner assigns the next package. |
| 2026-12-21 | S1 · Verified locally | [Evidence](compatibility/s1-multi-instrument-score.md) and [fixtures](../tests/fixtures/score/README.md): generalized `InstrumentAssignment` (`Fretted`, `Pitched`, `Percussion`), typed `NoteContent`/`DescribedContent`, 2-staff piano, guitar, playable 4-string bass, B♭ clarinet, named percussion kits, R13 fret-preserving (key-aware) and pitch-preserving `RetunePart`, metered measures/pickups/gaps, exact tuplets, separate `GraceEvent`s, staff markings (clefs, written/concert keys, dynamics), branching cross-repeat ties with bounded O(form + notes + ties + emitted) playback and preflight, repeat markers, bar-relative `WrittenTempo` marks, structural/copy/delete commands, and S1 dependency/grant/rebase checks (`PartStructure`, `StaffMarkings`, `Tie`, `Grid`, `ScoreStructure`). Independent review found 8 blocking and 5 non-blocking issues; all resolved and verified by independent recheck (**Accept**). 521 tests pass in debug and release; release S1 benchmark recorded. Committed locally as `909004d`, not pushed. | Stop at S1 boundary; wait for owner assignment of the next package. |
| 2026-12-21 | S1 · Corrected after architecture review, locally | [Evidence](compatibility/s1-review-corrections.md): the owner's architecture review of `909004d` accepted the architecture in principle and required corrections. A copy now counts each voice's events against its limits before it clones any, and refuses past 4,194,304 voice bars. Past 65,536 touched cells a batch reads the whole document, while its writes stay exact. Copied ties follow the destination form through one shared tie rule, also back across repeats and into endings. Instrument changes in a batch count by their net effect. Note edits reach grace notes, one grace chord reports same-string tones, a retune ambiguous for a new note asks for a separate batch, and tie continuations follow performance order. The review's 14 failing assertions per profile and four aborted processes now pass. The legacy observation is strengthened in a scratch copy to assert the specified separate-batch refusal. The Sol completion also bounds copied ties before their collection can grow, adds tests for four surviving mutations and write deduplication, and records the interrupted first recheck accurately. 564 tests pass in each profile. Local history retains `909004d`, `c0e152d` and `8fccad3`; publication follows the owner's review. | The owner's architecture recheck, then publication by the owner. |
| 2026-12-21 | S1 · Delivered | The reviewed S1 changes through `cbe6b89` were confirmed on GitHub `main`. The [test evidence](compatibility/s1-review-corrections.md) covers the Linux Rust core. | Choose work from the next assignment. |
| 2026-12-21 | Platform priority · Accepted | The owner chose macOS on Apple Silicon as the reference for musicians' workflows. [ADR 0006](adr/0006-platform-priority.md) records Linux as the second target and Windows as optional. | Record the first arm64 Rust run and the outstanding native checks separately. |
| 2026-12-22 | Core checkpoint · Edit draft split | [Evidence](compatibility/editing-core-split.md): the 3,958 lines of `draft.rs` became one draft in eight private modules, one for each family of commands. 124 tests described today's behavior first. The functions, the compiled code and the answers to 783,716 random requests are the same as at `0cb6862`. An independent review accepted it, and its findings on missing tests and inaccurate sentences are resolved. 688 tests pass in each profile. | No package changes its state. |
| 2026-12-22 | Core checkpoint · Tie validation | [Evidence](compatibility/validation-tie-index.md): validation keeps the facts for tie checks only for tied notes. On 16,384 notes without ties a validation takes about 30 % less time and an edit about 17 % less, more where memory goes back to the system. A score in which every note is tied validates about 10 % slower. An independent review accepted it. Its findings were text on the evidence page and three older gaps in the tests of ties, now closed. 695 tests pass in each profile. | No package changes its state. |
| 2026-12-22 | AI1 · Verified and delivered | [Evidence](compatibility/ai1-bounded-work.md): a scripted caller prepares alternatives on isolated versions within rights, limits and a deadline, while the musician edits. The musician keeps single changes, reviews the exact result and approves it once as one Undo step. The core holds versions, changes, prerequisites and selection. The new crate `librecompose-ai-studio` holds runs, limits and jobs. Sound and rendering are mocks. Independent acceptance tests and an independent review found two blockers and further defects in the first version. All are fixed, and the reviewer checked the fixes twice. 871 tests pass in each profile. | The owner confirms the [boundaries of AI1](compatibility/ai1-bounded-work.md#boundaries-of-support) and assigns the next package. |
| 2026-12-22 | AI1 · Corrected after architecture review, locally | [Evidence](compatibility/ai1-bounded-work.md#architecture-review-and-corrections): the owner's architecture review of `10068d4` accepted the split of the edit draft and the tie validation, kept the design of AI1 and required corrections. A selected copy could empty bars of a part that no selected change touched, because a copy fills the voices it finds where it runs. A copy now reads the grid, the instrument of every part in its scope and, for all parts, the parts of the score, so it requires the deletion before it and is stale once a part or a voice came or went. Under these rules a selection refuses to write a fact that none of its changes wrote in the version. An ordinary proposal of a copy goes stale in the same cases. An added part writes a fact of its own, a hidden part without a voice answers like a missing one, an ended run shows nothing left to start, a run without a job has no right to render, and the studio opens its own project service. The statements that the product contradicted are corrected, and the missing measurements are taken: a stage is bounded in its number of changes, not in time or memory. An independent review accepted the corrections with fixes, which `2e361a3` resolves: a copy that fills no voice also reads the grid, and past the budget of cells what the copies of a batch reached gives way to the document, like the cells, while what other commands read stays listed beside it. Its recheck accepted them and found one more route to the second point, which `c867349` closes. A final check of the documentation in `a0c682e` found seven sentences to correct, which the commit after it does. 902 tests pass in each profile. Local history holds `a825d6a`, `16b3fb6`, `69b1b25`, `2e361a3`, `c867349`, `a0c682e` and one more documentation commit on top of `10068d4`. Publication follows the owner's recheck. | The owner's architecture recheck, then publication by the owner. |
| 2026-12-23 | AI1 · Corrections delivered | [Evidence](compatibility/ai1-bounded-work.md#architecture-review-and-corrections): the owner's recheck of `65fa00f` accepted the corrections after the architecture review of AI1 with non-blocking remarks. `9835f2d` resolves them in the code and is its last change: a selection that strays names the first change that does, in staged order, and 14 tests cover the rules that no test had held. The commit after it corrects twelve statements of the documentation and records the recheck. 916 tests pass in each profile on Linux. The commits from `a825d6a` on were published to GitHub `main` as a fast-forward of `10068d4`. macOS was not run. | Choose work from the next assignment. The owner decides whether the right to the form needs more for a bar that never plays, and on a bound on the work of one stage before the first real caller. |
| 2026-12-23 | S2 · Open, on a local branch | [Evidence](compatibility/s2-desktop-editor.md): a window takes notes from the keyboard into an empty guitar score. Staff and TAB show the same notes of one Rust session, with linked selection, a choice of fingering, Undo and Redo. alphaTab 1.9.0 and Verovio 6.5.0 drew the same scores, and the evidence recommends alphaTab. The core gained two public functions and two tests, 918 in each profile. It ran in Chrome and in a native window on Linux. macOS was not run. | Run the first keys on a Mac with Apple Silicon. The owner decides on the credit and the renderer. |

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

Follow the [IDE MCP preference](../AGENTS.md#ide-mcp) for project work. The Linux installation inspected on 17 December was CLion 2026.3.1 with the Rust plugin. The IDE could not bind its directory-lock socket in the restricted environment. A live import and debugging run remain unverified.

Run `./scripts/doctor.sh` to inspect available tools and compare optional research HEADs. It checks versions and presence, without certifying a build or a clean checkout. Run `./scripts/check.sh` for the common development check. With a fresh rustup installation, provision the pinned tools first using `rustup toolchain install 1.100.1 --profile minimal --component rustfmt --component clippy`. For an optimized test run use `cargo test --workspace --locked --offline --release`.

| Area | Setup and next check |
|---|---|
| macOS arm64 (primary) | Install Apple developer tools and the pinned Rust components. Run the common checks and release tests on Apple Silicon. When native targets exist, build the matching helper and desktop, bundle and sign nested binaries, verify plugin loading and editor focus after installation, and repeat capture and export on CoreAudio. The existing graph probe uses Linux linker flags and needs a separate Mac build. |
| Linux x86_64 | For the [desktop editor](../apps/desktop/README.md#set-up-once) provide WebKitGTK 4.1 and GTK 3 development files. For the JUCE CMake build provide CMake 3.22+ and a generator such as Ninja. Choose a package baseline separately. Test the installed helper on X11 and in a Wayland session with XWayland. Record the actual backend. |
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
