# Too Loud

**Compose. Record. Mix. Master.**

Too Loud is an AI-first digital audio workstation in development for [macOS on Apple Silicon and Linux x86_64](docs/development.md#platform-priority). macOS takes priority. Windows is an optional future port.

The goal is to write standard notation and linked tablature, import Guitar Pro scores, record multiple tracks, play instruments through VST3, and mix and master a release. The musician should be able to delegate a studio task to GPT over MCP or an in-app agent, compare the result and keep selected changes in one undoable edit. Editing and recording must also work offline without an AI account.

**Current state** — The Rust core supports multi-instrument scores, linked guitar notation and TAB, reviewable edits, Undo/Redo, exact musical time and clip placement. A scripted caller can prepare alternatives on isolated versions within limits, and the musician keeps single changes. No AI model is connected yet. The [desktop editor](apps/desktop/README.md#play-and-reopen-a-guitar-score) links notation and TAB, reviews score imports, plays pitched notes with a local MIDI preview instrument and saves supported scores to a project library. Storage is provisional. The [headless audio host](docs/compatibility/a1-score-plan.md) dispatches a committed score through controlled processors. The [capture fixture](crates/capture/README.md) writes and recovers generated dry takes. The [tests](docs/development.md#current-checkpoint) have run on Linux. Native macOS verification is pending. The [research probes](docs/research/probes/README.md) are separate experiments. Live devices, real plugins and the Too Loud MCP server remain open.

[Practise across pages](apps/desktop/README.md#practise-a-passage) or [edit two strings in a chord](apps/desktop/README.md#shape-one-note-in-a-chord). The playback view follows the music while the editing caret stays in place. A single chord can mix a ringing note with a short, unpitched stroke.

Try [copying, editing and reopening a guitar passage](docs/compatibility/sprint1-score-workflows.md#first-playable-example). The Linux editor can open a [subset of GP5, GPX, GP7 and GP8 files](docs/compatibility/sprint1-score-workflows.md#import-coverage) for editing after review.

Try [the two-guitar exercise](apps/desktop/README.md#edit-two-guitars) to edit one part, hear both through the MIDI preview and duplicate a bar across the song. The [GP7 and GP8 import profile](docs/compatibility/gp-track-projection.md) covers up to eight supported guitars in one project.

[Let ring](apps/desktop/README.md#let-a-string-ring) can extend the sound of one guitar string while the following notes are played on other strings. The written rhythm stays intact. A marked project needs a [compatible reader](docs/compatibility/let-ring-storage.md#record-compatibility).

[Practise selected bars](apps/desktop/README.md#practise-a-passage) while the playhead follows notation and TAB. [Palm mute](apps/desktop/README.md#mute-a-single-string) shortens an individual tone in MIDI preview. Another string in the chord can keep ringing.

## What you should be able to ask

| Musician's request | Planned result |
|---|---|
| “Keep my guitar, add bass, drums and keys. Listen and improve the chorus.” | [Editable parts](docs/plan/ai-studio.md#ai2), a bounded sequence of renders and revisions, and level-matched A/B with a record of what the agent actually heard or measured. |
| “Get me close to this guitar or keyboard sound with my plugins.” | [Reference sound design](docs/plan/tone.md) on installed VST3 controls. Replay the same performance and compare editable settings. |
| “Record two passes, keep the strongest phrases and mix the song.” | [Authorized capture](docs/plan/ai-studio.md#ai6), reversible edits, mix automation and a separately verified master. Original takes survive. |
| “Teach me this song from TAB. Where am I losing the beat?” | [A lesson](docs/plan/practice.md) tied to a bar and repeat, a playable exercise and a comparison with the next attempt. Live practice can run without saving a take. |

## How Too Loud fits together

**Accepted** · Target architecture. A musician approves changes in the desktop. Rust keeps one editable project. Dry input reaches the recorder before any plugin processes it.

```mermaid
flowchart TB
    Desktop["Desktop editor"] -->|Edit or approve| Project["Rust project service"]
    Agent["MCP or in-app agent"] --> Scope["Task and permissions"]
    Scope -->|Scoped commands| Project
    Project --> Trial["Isolated work version"]
    Trial --> Evaluate["Render, compare and revise"]
    Evaluate -->|Review selected changes| Desktop
    Project -->|Separate session grant| Transport["Local transport and recording"]
    Transport -->|Bounded capture| Capture
    Project --> Views["Notation and TAB"]
    Project --> Plan["Playback plan"]
    Input["Audio input"] --> Dry["Copy dry frames"]
    Dry --> Capture["Recording writer"]
    Dry -->|Monitor feed| DSP["Instruments and effects"]
    Plan --> DSP
    DSP --> Mix["Mix and export"]
    Capture --> Takes[("Takes and journal")]
```

[Explore the architecture](docs/architecture/README.md) · [Follow one note](docs/architecture/04-score-and-notation.md) · [Trace a recording](docs/architecture/10-recording-pipeline.md) · [See the roadmap](docs/architecture/17-development-roadmap.md)

**Continuing development?** Open the [handoff](LIBRECOMPOSE_START_EN.md), [contributor guide](AGENTS.md) and [current checkpoint](docs/development.md#current-checkpoint). The [documentation map](docs/README.md) separates active specifications from the research archive.

## Start here

From the project directory, with Bash, a working native linker, Rust 1.100.1, Cargo, rustfmt and Clippy installed, run

```sh
./scripts/doctor.sh
./scripts/check.sh
```

With rustup, install the [pinned toolchain](rust-toolchain.toml) and components before working offline. A distribution toolchain also works if it provides those tools. The check runs formatting, Clippy and tests offline with the dependency resolution in [Cargo.lock](Cargo.lock). It needs neither Node nor C++, a display, an audio device or sibling source trees.

To type music, [start the desktop editor](apps/desktop/README.md#start-it). It needs Node and, for the native window, the web view of the system.

The doctor also reports optional tools and research checkouts. See the [development plan](docs/development.md) for what each experiment needs. Keep private recordings, plugin state and personal sessions outside this repository or under the ignored `local/` directory. Only add original or appropriately licensed fixtures with provenance to source control.

## Where to work

- [Development plan](docs/development.md) maps the [Rust core](docs/plan/core.md), [score editor](docs/plan/editor.md), [audio engine](docs/plan/audio.md) and [project storage and MCP](docs/plan/project-and-mcp.md) to one integrated studio test. The [production plan](docs/plan/production.md) covers longer sessions, mastering and installed releases.
- [AI studio architecture](docs/adr/0004-ai-studio.md) defines isolated work versions, permissions and audio evidence. The [AI delivery plan](docs/development.md#ai-studio-delivery) covers studio work, teaching and reference sounds.
- [Final architecture audit](docs/research/final-audit.md) weighs the earlier reviews and identifies untested claims. [ADR 0003](docs/adr/0003-foundations.md) gives the working contract for the first implementation.
- [Code quality](docs/code-quality.md) applies DDD, KISS and DRY to musical rules, Rust ownership and realtime review.
- [Studio service](crates/ai-studio/src/lib.rs) holds delegated work: runs with rights, limits, a deadline and jobs. It has a scripted caller and a mock sound so far.
- [Audio handoff](crates/audio-handoff/src/lib.rs) holds the rules of one device period: dry input to the recorder first, then an effect that may fail, under a deadline. [Its process side](crates/audio-handoff-process/src/lib.rs) puts the effect into a process of its own. The device and the effect are synthetic so far. [ADR 0007](docs/adr/0007-device-period-handoff.md) gives the reasons.
- [Project core](crates/project-core/src/lib.rs) is the Rust domain library. The [project writer](docs/compatibility/p1-saved-score.md) stores provisional saved versions and recoverable work in a standalone package.
- [Desktop editor](apps/desktop/README.md) holds the window, the Rust session behind it and the adapter of the notation renderer. It has its own packages and checks.
- [Studio research](docs/research/studio-architecture.md) and [MCP research](docs/research/ai-first-mcp.md) expand the [archived November brief](docs/archive/brief-2026-11-03.md) and [early architecture review](docs/research/architecture-review.md). The brief preserves the original product decisions and historical proposals.
- [Probe instructions and revisions](docs/research/probes/README.md) describe the optional sibling `../librecompose-refs/` directory. Neither copy its projects into Too Loud nor link the application to those working trees.

## License

The [Too Loud Source License 1.0](LICENSE) is a custom source-available license. You may study, modify and share the software noncommercially under its terms. Musicians and studios may earn money from music, performances, recordings and paid creative services. Commercial reuse of covered code, including protected portions, paid forks and hosted software services, requires separate written permission.

Previous valid AGPL grants remain in effect. Archived research and third-party material retain their own terms. See the [third-party notices](THIRD-PARTY-NOTICES.md) and [original AGPL text](LICENSES/AGPL-3.0-only.txt).
