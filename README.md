# Too Loud

**Compose. Record. Mix. Master.**

Too Loud is an AI-first digital audio workstation in development for Linux and macOS. The goal is to write standard notation and linked tablature, import Guitar Pro scores, record multiple tracks, play instruments through VST3, and mix and master a release. A musician should be able to ask an agent over MCP for two variations, audition each with a selected take, and keep one as a single undoable edit. Editing and recording must also work offline without an AI account.

**Current state** — development foundation. The Rust workspace exercises musical time and audio block boundaries. The [research probes](docs/research/probes/README.md) are separate experiments. There is no desktop app, audio host, recorder or Too Loud MCP server to launch yet.

**Continuing development?** Open the [handoff](LIBRECOMPOSE_START_EN.md), [agent workflow](AGENTS.md) and [current checkpoint](docs/development.md#current-checkpoint). The [documentation map](docs/README.md) separates active specifications from the research archive.

## Start here

From the project directory, with Bash, a working native linker, Rust 1.100.1, Cargo, rustfmt and Clippy installed, run

```sh
./scripts/doctor.sh
./scripts/check.sh
```

With rustup, install the [pinned toolchain](rust-toolchain.toml) and components before working offline. A distribution toolchain also works if it provides those tools. The check runs formatting, Clippy and tests offline with the dependency resolution in [Cargo.lock](Cargo.lock). It needs neither Node nor C++, a display, an audio device or sibling source trees.

The doctor also reports optional tools and research checkouts. See the [development plan](docs/development.md) for what each experiment needs. Keep private recordings, plugin state and personal sessions outside this repository or under the ignored `local/` directory. Only add original or appropriately licensed fixtures with provenance to source control.

## Where to work

- [Development plan](docs/development.md) maps the [Rust core](docs/plan/core.md), [score editor](docs/plan/editor.md), [audio engine](docs/plan/audio.md) and [project storage and MCP](docs/plan/project-and-mcp.md) to one integrated studio test. The [production plan](docs/plan/production.md) covers longer sessions, mastering and installed releases.
- [Final architecture audit](docs/research/final-audit.md) weighs the earlier reviews and identifies untested claims. [ADR 0003](docs/adr/0003-foundations.md) gives the working contract for the first implementation.
- [Project core](crates/project-core/src/lib.rs) is the Rust domain library. Introduce UI, protocol, storage and native adapters only when their first checks need them.
- [Studio research](docs/research/studio-architecture.md) and [MCP research](docs/research/ai-first-mcp.md) expand the [archived November brief](docs/archive/brief-2026-11-03.md) and [early architecture review](docs/research/architecture-review.md). The brief preserves the original product decisions and historical proposals.
- [Probe instructions and revisions](docs/research/probes/README.md) describe the optional sibling `../librecompose-refs/` directory. Neither copy its projects into Too Loud nor link the application to those working trees.

## License

Too Loud uses the [GNU Affero General Public License, version 3](LICENSE). Workspace metadata uses `AGPL-3.0-only`. See [third-party notes](THIRD-PARTY-NOTICES.md) for the scope of the research dependencies.
