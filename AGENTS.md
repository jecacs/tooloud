# Working on Too Loud

This is the application repository. The GitHub repository is [jecacs/tooloud](https://github.com/jecacs/tooloud). The original local directory and the Rust package retain the LibreCompose name. Discuss work with the owner in Russian and keep project documentation in English. Follow the current assignment. A roadmap entry alone does not start feature work or authorize a rename, publication or device operation.

## Resume in a fresh session

1. Read the [handoff](LIBRECOMPOSE_START_EN.md) and the [current checkpoint](docs/development.md#current-checkpoint). Inspect `git status --short --branch --untracked-files=normal` and `git log -1 --oneline` in a Git checkout. Preserve inherited work, including untracked plans and evidence. The full external audit trees are local and ignored by default. Keep them intact and avoid bulk cleaning or publishing raw logs. A plain source archive has no Git history.
2. Read [ADR 0003](docs/adr/0003-foundations.md), the assigned package and its direct prerequisites. Use [the documentation map](docs/README.md) to find supporting evidence. The [final audit](docs/research/final-audit.md) explains disputed choices. Earlier ADRs, reports, scratch prompts and the archived brief retain historical proposals. Do not restart the general audit on every task.
3. Check what exists in source and tests. If the checkpoint disagrees with the checkout, reconcile the discrepancy before implementing or marking an item verified. For a documentation or review assignment, stay within that scope.

## Development loop

- Name the package, observable outcome, file scope and acceptance examples. Check [integration order](docs/development.md#integration-order) and [open decisions](docs/development.md#decisions-and-failure-responses). Resolve only decisions that affect this work.
- Start with a failing musical example and a failure case. Deliver one reviewable behavior at a time. Add a crate or dependency only with a real consumer and a reproducible build.
- Assign each file to one editor. Agree on shared types before parallelizing independent fixtures or modules.
- Once edits settle, run the common checks and relevant package tests. Inspect the actual diff, including new files. Have an independent reviewer check the final behavior and evidence. Address findings, repeat affected checks and obtain a recheck.
- Follow the [close and resume procedure](docs/development.md#how-to-close-a-package) after a pass, pause or blocker. Record what changed, what ran, what remains and the next concrete action. Keep local, committed, pushed and released states distinct.

## Engineering boundaries

- Rust owns one project, one command path and one history. Keep `project-core` safe and independent of UI, audio I/O, storage and MCP. Preserve typed time coordinates, stable identity, immutable snapshots and one source per musical note.
- Keep JUCE, renderer objects and wire formats behind adapters. A derived Tracktion Edit is excluded. Device input goes to bounded dry capture before DSP. Never run plugins, file I/O, model work or unbounded waits in the device callback.
- Agent proposals require desktop approval by default. Keep local mix audition separate from externally granted score and dry-source data. Preserve original media. Use synthetic or licensed fixtures with provenance. Keep personal sessions, credentials, private audio and plugin state out of version control, test output and archives.
- Standalone probes establish narrowly described observations. Never infer product readiness from them. Preserve the original reports and pinned siblings. Record a changed decision in a new ADR with the affected tests and superseded rule.

## Coordination

Use the owner’s current session settings for model selection and thread limits. In the owner’s configured workflow the lead, architect and system analyst use `gpt-6-astra` with `ultra` reasoning. Implementation, testing, independent review and deployment use `gpt-6.1-sol` with `ultra` reasoning. Respect later explicit choices. Report an unavailable requested role or model without silently substituting one.

The lead investigates the current sources, resolves design conflicts and delegates substantial coding to a developer. Specify the package, objective, allowed files and operations, shared interfaces, failure cases and expected evidence. Use specialist roles where the task benefits. Keep simple work lightweight.

A delegated agent owns only its assigned scope. Preserve other edits, report a cross-component conflict before broadening the change and return changed paths, actual checks, findings and blockers. Do not recursively orchestrate the lead workflow. Role names do not authorize deployment, publication, service changes or access to personal media.

## CLion and verification

Use JetBrains CLion with the Rust plugin. Open the directory containing [Cargo.toml](Cargo.toml) via `clion .` when the launcher is available. Keep `../librecompose-refs/` and IDE settings outside the build. Use [the pinned Rust toolchain](rust-toolchain.toml) and a native linker. Run these commands from the repository root in the IDE terminal or a shell.

```sh
./scripts/doctor.sh
./scripts/check.sh
cargo test --workspace --locked --offline --release
```

The doctor reports optional dependencies on PATH. It cannot certify that linking or IDE import works. Verify those by building. M0 requires no GUI, plugins or hardware. If CLion cannot bind its socket in a restricted environment, record the limitation and continue shell checks. The [setup notes](docs/development.md#setup-and-evidence) separate native prerequisites from common checks.
