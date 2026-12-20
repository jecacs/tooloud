# Working on Too Loud

This is the application repository. The GitHub repository is [jecacs/tooloud](https://github.com/jecacs/tooloud). Work from the checkout root containing `Cargo.toml`, normally `tooloud/`. The Rust package is still named `librecompose-project-core`. Follow the current assignment. A roadmap entry alone does not start feature work or authorize a rename, release or device operation. Use the [delivery rule](#deliver-completed-features) for assigned features.

## Resume in a fresh session

1. Read the [handoff](LIBRECOMPOSE_START_EN.md) and the [current checkpoint](docs/development.md#current-checkpoint). Inspect `git status --short --branch --untracked-files=normal` and `git log -1 --oneline` in a Git checkout. Preserve inherited work, including untracked plans and evidence. The full external audit trees are local and ignored by default. Keep them intact and avoid bulk cleaning or publishing raw logs. A plain source archive has no Git history.
2. Read [ADR 0003](docs/adr/0003-foundations.md), [ADR 0004](docs/adr/0004-ai-studio.md) for AI and studio work, [ADR 0005](docs/adr/0005-project-history.md) for session history, saved versions and recovery, the assigned package and its direct prerequisites. Use [the documentation map](docs/README.md) to find supporting evidence. The [final audit](docs/research/final-audit.md) explains disputed choices. Earlier ADRs, reports, scratch prompts and the archived brief retain historical proposals. Do not restart the general audit on every task.
3. Check what exists in source and tests. If the checkpoint disagrees with the checkout, reconcile the discrepancy before implementing or marking an item verified. For a documentation or review assignment, stay within that scope.

## Development loop

- Name the package, observable outcome, file scope and acceptance examples. Check [integration order](docs/development.md#integration-order) and [open decisions](docs/development.md#decisions-and-failure-responses). Resolve only decisions that affect this work.
- Start with a failing musical example and a failure case. Deliver one reviewable behavior at a time. Add a crate or dependency only with a real consumer and a reproducible build.
- Assign each file to one editor. Agree on shared types before parallelizing independent fixtures or modules.
- Once edits settle, run the common checks and relevant package tests. Inspect the actual diff, including new files. Have an independent reviewer check the final behavior and evidence. Address findings, repeat affected checks and obtain a recheck.
- Follow the [close and resume procedure](docs/development.md#how-to-close-a-package) after a pass, pause or blocker. Record what changed, what ran, what remains and the next concrete action. Keep local, committed, pushed and released states distinct.

## Deliver completed features

The owner authorizes the lead to **commit each completed feature and push it to `main` on `jecacs/tooloud`** without asking again. Follow any later task-specific instruction. A review-only request, an unfinished feature or a failed required check does not trigger a push.

- Work from current `main`. A local topic branch is optional. Include the feature, its tests and its documentation. Keep unrelated work out of the commits and the outgoing history.
- Finish the acceptance checks, documentation and independent review once. Reuse the results for unchanged work. After a fix or integration change, repeat only affected checks and review. A commit, fast-forward or push alone requires no second full test run.
- Commit the completed changes, integrate any topic branch into local `main` and run `git push origin main`. Prefer a fast-forward. If upstream advanced, preserve its work, reconcile safely and check the affected result. Never force-push. If a push outcome is uncertain, inspect the remote before retrying.
- Confirm the delivered commit is on the remote `main` and report its hash. If integration or publication is blocked, preserve the work and report what remains local. This authorization covers feature delivery to Git. Releases, deployments and other external actions require their own authorization.

## Code quality and explanations

Read the [code quality guide](docs/code-quality.md) for implementation and review. Use DDD to name the domain rule and its owner, KISS to keep the change small, and DRY to centralize policy. Keep independent test expectations and distinct boundary representations where they protect correctness.

For each substantive change, explain what the musician gains, which invariant the code protects and how it was tested. Draw on familiar concepts such as transactions, backpressure and idempotency where useful. Explain new Rust or OS concepts through the concrete choice, including ownership, thread, lifetime and cost when relevant. State the tradeoff and any unverified behavior.

## Engineering boundaries

- Rust owns one project, one command path and one history. Keep `project-core` safe and independent of UI, audio I/O, storage and MCP. Preserve typed time coordinates, stable identity, immutable snapshots and one source per musical note.
- Keep JUCE, renderer objects and wire formats behind adapters. A derived Tracktion Edit is excluded. Device input goes to bounded dry capture before DSP. Never run plugins, file I/O, model work or unbounded waits in the device callback.
- Keep one typed command path across manual, external MCP and built-in actions. For each new musician action add a scoped operation and parity tests or document the local-only reason. Agents iterate on isolated work versions. The desktop commits the reviewed selection once. Session control, live practice, media disclosure and export have independent grants. B2 stays dry-only. Apply [AI5 disclosure rules](docs/adr/0004-ai-studio.md#disclosure) to processed results and derivatives.
- Preserve original media. Use synthetic or licensed fixtures with provenance. Keep personal sessions, credentials, private audio and plugin state out of version control, test output and archives.
- Follow [the source license](LICENSE) and [third-party notices](THIRD-PARTY-NOTICES.md). Preserve earlier grants and historical material. Check JUCE terms before product integration. Never infer redistribution rights from a research checkout.
- Standalone probes establish narrowly described observations. Never infer product readiness from them. Preserve the original reports and pinned siblings. Record a changed decision in a new ADR with the affected tests and superseded rule.

## Coordination

Use the owner’s current session settings for model selection and thread limits. In the owner’s configured workflow the lead, architect and system analyst use `gpt-6-astra` with `ultra` reasoning. Implementation, testing, independent review and deployment use `gpt-6.1-sol` with `ultra` reasoning. Respect later explicit choices. Report an unavailable requested role or model without silently substituting one.

The lead investigates the current sources, resolves design conflicts and delegates substantial coding to a developer. Specify the package, objective, allowed files and operations, shared interfaces, failure cases and expected evidence. Use specialist roles where the task benefits. Keep simple work lightweight.

A delegated agent owns only its assigned scope. Preserve other edits, report a cross-component conflict before broadening the change and return changed paths, actual checks, findings and blockers. Do not recursively orchestrate the lead workflow. Role names do not authorize deployment, publication, service changes or access to personal media.

## Keep the checkout self-contained

- Use the [checkout-only start](docs/development.md#start-from-a-clean-checkout) when there is no prior chat or local audit archive. The repository and assignment must suffice. Do not treat a research-only checkout, prior agent session, IDE profile or optional plugin as a prerequisite for M0.
- If the design changes, update the affected [architecture diagrams](docs/architecture/README.md), text, plan dependencies and tests together. Keep the diagram status explicit. A new diagram alone does not move a package to Verified.
- Before handoff, check links and examples from the files that will travel with the change. Record the first unfinished test and any missing evidence. If a reader would need an unpublished decision to continue, put that decision or open question into the repository.

## IDE MCP

At the start of development work, check the session for **CLion MCP** and **RustRover MCP**. Prefer an available IDE connection for operations it supports, including symbol navigation, finding usages, inspections, refactoring and focused tests. Confirm the IDE project matches the current checkout containing [Cargo.toml](Cargo.toml) before acting. An installed IDE alone does not establish an MCP connection.

If both are connected, prefer RustRover for Rust and CLion for C++, CMake and mixed Rust/C++ work. Use either when it is the only suitable connection. If a tool is unavailable, the wrong checkout is open or indexing prevents reliable results, continue with local tools and the shell. Do not block work on IDE setup. This preference concerns developer tools only and is independent of Too Loud's own MCP bridge.

## Verification

Keep `../librecompose-refs/` and IDE settings outside the build. Use [the pinned Rust toolchain](rust-toolchain.toml) and a native linker. IDE checks complement the repository checks. Run these commands from the repository root in the IDE terminal or a shell.

```sh
./scripts/doctor.sh
./scripts/check.sh
cargo test --workspace --locked --offline --release
```

The doctor reports optional dependencies on PATH. It cannot certify that linking or IDE import works. Verify those by building. M0 requires no GUI, plugins or hardware. If CLion cannot bind its socket in a restricted environment, record the limitation and continue shell checks. The [setup notes](docs/development.md#setup-and-evidence) separate native prerequisites from common checks.
