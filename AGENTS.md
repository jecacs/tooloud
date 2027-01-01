# Working on Too Loud

Too Loud is a digital audio workstation for macOS and Linux. Run Git and Cargo commands from the root of [jecacs/tooloud](https://github.com/jecacs/tooloud), the directory containing [Cargo.toml](Cargo.toml) and [crates/project-core](crates/project-core/). The Rust packages are `librecompose-project-core` and, around it, `librecompose-ai-studio` in [crates/ai-studio](crates/ai-studio/). The [desktop editor](apps/desktop/README.md) lives beside that workspace with its own packages.

The [headless audio components](docs/architecture/02-module-dependencies.md#current-workspace) have their own package checks. The [capture fixture](crates/capture/README.md) and [project storage](crates/project-io/Cargo.toml) use separate manifests.

Follow the current assignment and stop at its boundary. A roadmap entry alone does not authorize implementation, a rename, a release or device access. Keep reviews and documentation tasks within their assigned scope.

**[macOS on Apple Silicon is the primary target](docs/development.md#platform-priority).** Prioritize the Mac workflow for desktop interaction, plugin hosting, recording and packaging. Keep the shared core portable and maintain Linux x86_64 as the second target. Windows is optional. Only include Windows-specific work when assigned. Record results for each platform separately. If no Mac is available, continue portable work and list the outstanding Mac checks.

## Resume in a fresh session

1. Read the [handoff](LIBRECOMPOSE_START_EN.md) and [current checkpoint](docs/development.md#current-checkpoint). Use the [development plan](docs/development.md) to find the assigned package, its prerequisites and acceptance examples. The [documentation map](docs/README.md) links to supporting evidence.
2. In a Git checkout, run `git status --short --branch --untracked-files=normal` and `git log -1 --oneline`. Preserve existing changes, untracked work and ignored audit material. With a source archive, use the included files and report any Git state you cannot verify.
3. Check the [foundation decisions](docs/adr/0003-foundations.md). For studio automation and permissions, also read [ADR 0004](docs/adr/0004-ai-studio.md). For history, saved versions and recovery, read [ADR 0005](docs/adr/0005-project-history.md). For the audio device, capture and the effect host, read [ADR 0007](docs/adr/0007-device-period-handoff.md). Use the [final audit](docs/research/final-audit.md) for disputed choices. Archived briefs and earlier review prompts describe past work.
4. Compare the plan with the relevant source and tests. Resolve discrepancies before building on an assumption or marking work verified. Check the actual remote before claiming a commit was published.

## Development loop

- State the observable outcome, affected files and acceptance examples. Check [integration order](docs/development.md#integration-order) and resolve only the [open decisions](docs/development.md#decisions-and-failure-responses) that affect this work.
- For behavior changes, start with a failing musical example and an error case. Implement one reviewable behavior at a time. Add a crate or dependency only when a real consumer needs it and the build is reproducible.
- Once edits settle, inspect the complete diff, including new files. Run the [verification checks](#verification) for the change and obtain [independent review](#coordination).
- On completion, interruption or a blocker, leave a [resumable handoff](#keep-the-checkout-self-contained).

## Coordination

When working in parallel, agree on shared interfaces and assign one editor per file. Define the scope, permitted operations, failure cases and expected evidence for each contribution. Resolve conflicts at shared boundaries before expanding the scope. Responsibility for one part does not authorize publishing the whole feature.

Have someone who did not author the change check the final diff, behavior and evidence against the assignment. Resolve findings, repeat affected checks and have the fixes rechecked. If independent review is unavailable, complete the checks you can run, record the pending review and keep the work local.

## Deliver completed features

If you are responsible for delivering an assigned feature, the owner authorizes you to **commit the completed feature and push it to `main` on `jecacs/tooloud`** without asking again. Later task-specific instructions take precedence. Keep work local for review-only tasks, explicit local-only requests, unfinished features or failed required checks.

- Work from current `main`. A local topic branch is optional. Include the feature, its tests and its documentation. Keep unrelated work out of the commits and the outgoing history.
- Finish the acceptance checks, documentation and independent review before delivery. Reuse evidence for unchanged work. Repeat only checks and review affected by fixes or integration changes.
- Commit the completed changes, integrate any topic branch into local `main` and run `git push origin main`. Prefer a fast-forward. If upstream advanced, preserve its work, reconcile safely and check the affected result. Never force-push. If a push outcome is uncertain, inspect the remote before retrying.
- Confirm the delivered commit is on the remote `main` and report its hash. If integration or publication is blocked, preserve the work and report what remains local. This authorization covers feature delivery to Git. Releases, deployments and other external actions require their own authorization.

## Code quality and explanations

Follow the [code quality guide](docs/code-quality.md). Use DDD to name the domain rule and its owner, KISS to keep the change small, and DRY to centralize policy. Derive test expectations independently. Keep distinct types where they prevent mistakes, such as confusing source frames with output frames.

Explain what the musician gains, which invariant the code protects and how it was tested. For Rust and system changes, explain relevant ownership, lifetime, thread and cost tradeoffs. State what remains unverified.

## Engineering boundaries

- Rust owns one project, one command path and one history. Keep `project-core` safe and independent of UI, audio I/O, storage and MCP. Runs, limits, clocks and jobs belong to `ai-studio`, which uses only the public API of the core. Preserve typed time coordinates, stable identity, immutable snapshots and one source per musical note.
- Keep JUCE, renderer objects and wire formats behind adapters. Do not introduce a derived Tracktion Edit. Capture dry device input in bounded buffers before DSP. Keep plugins, file I/O, AI processing and unbounded waits out of the device callback. The rules of a device period belong to `audio-handoff`. Keep it safe, without dependencies and independent of the project core. All `unsafe` code of the handoff belongs to `audio-handoff-process`.
- Keep one typed command path across manual, external MCP and built-in actions. For each new musician action add a scoped operation and parity tests or document the local-only reason. AI edits stay on isolated work versions until the desktop commits the reviewed selection once. Session control, live practice, media disclosure and export have independent grants. B2 stays dry-only. Apply [AI5 disclosure rules](docs/adr/0004-ai-studio.md#disclosure) to processed results and derivatives.
- Preserve original media. Use synthetic or licensed fixtures with provenance. Keep personal sessions, credentials, private audio and plugin state out of version control, test output and archives.
- Follow [the source license](LICENSE) and [third-party notices](THIRD-PARTY-NOTICES.md). Preserve earlier grants and historical material. Check JUCE terms before product integration. Never infer redistribution rights from a research checkout.
- Standalone probes establish narrowly described observations. Never infer product readiness from them. Preserve the original reports and pinned siblings. Record a changed decision in a new ADR with the affected tests and superseded rule.

## Keep the checkout self-contained

- The [checkout and assignment](docs/development.md#start-from-a-clean-checkout) must suffice to identify the work, required tools and acceptance criteria. Record decisions and open questions in the repository so the next contributor can continue without private chat history, personal settings or a local audit archive.
- If the design changes, update the affected [architecture diagrams](docs/architecture/README.md), text, plan dependencies and tests together. Keep the diagram status explicit. A new diagram alone does not move a package to Verified.
- Follow the [close and resume procedure](docs/development.md#how-to-close-a-package). Report changed paths, checks run and their outcomes, missing evidence, blockers and the next concrete action or first unfinished test. Distinguish working changes, local commits, remote commits and releases. Keep raw audit logs private.

## IDE MCP

Check which IDE connections point to this checkout. If both are available, prefer **RustRover MCP** for Rust and **CLion MCP** for C++, CMake and mixed work. If only one is available, use it for the operations it supports, such as navigation, inspections, refactoring and focused tests.

If neither connection can perform the operation reliably, continue with local tools and the shell. After a timed-out write, check the file on disk before retrying. These optional development tools are independent of Too Loud's own MCP bridge.

## Verification

For documentation changes, check links, anchors and examples using the files that will ship. In a Git checkout also run `git diff --check` on the change. For code changes, run the relevant package tests and the common Rust checks below from the repository root. See the [review guide](docs/code-quality.md#what-a-reviewer-should-verify) for additional evidence by change type.

```sh
./scripts/doctor.sh
./scripts/check.sh
cargo test --workspace --locked --offline --release
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items
```

For changes in `apps/`, `packages/` or `tests/renderer-comparison/` also run the [checks of the desktop](apps/desktop/README.md#check-it). `npm ci` provides their packages once.

```sh
./scripts/check-desktop.sh
npm run test:chrome
```

Run `./scripts/check-all.sh` for the common and desktop checks plus the standalone project storage and capture suites. Add `--chrome` for the full mounted browser suite and `--native` for the Tauri build and Rust host tests on a host with native WebView development files. The flags can be combined. Follow the [desktop guide](apps/desktop/README.md#check-it) for native window interaction and separate qualification.

Use the [pinned Rust toolchain](rust-toolchain.toml) and a native linker. Keep IDE settings and `../librecompose-refs/` outside the build. The doctor reports which tools it finds. Verify linking by building. The [setup notes](docs/development.md#setup-and-evidence) distinguish optional native tools from requirements for the Rust core.
