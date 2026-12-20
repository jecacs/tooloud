# Too Loud — development handoff

Updated 20 December 2026 · [Repository](https://github.com/jecacs/tooloud) · [Build instructions](README.md#start-here) · [Development plan](docs/development.md) · [Foundation decisions](docs/adr/0003-foundations.md)

**Resume from the [current checkpoint](docs/development.md#current-checkpoint).** The product is **Too Loud**. The GitHub repository is [jecacs/tooloud](https://github.com/jecacs/tooloud). The Rust package still uses the LibreCompose name. The general design audit is complete. F0 records foundation decisions. [ADR 0004](docs/adr/0004-ai-studio.md) adds studio control, lessons and sound design. See [AI1–AI13](docs/development.md#ai-studio-delivery). [M0.1](docs/compatibility/m0.1-project-model.md) and [M0.2](docs/compatibility/m0.2-linked-projections.md) have passed architecture review. [ADR 0005](docs/adr/0005-project-history.md) records the owner's choice of session Undo/Redo, permanent saved versions and independent crash recovery. [M0.3](docs/plan/core.md#m03) is ready to start from main.

[Agent workflow](AGENTS.md) · [Code quality](docs/code-quality.md) · [Documentation map](docs/README.md) · [Dependencies](docs/development.md#integration-order) · [Decisions](docs/development.md#decisions-and-failure-responses) · [Next session](#next-development-session)

## Working without previous sessions

The repository contains everything needed for the current model assignment once the [baseline tools](docs/development.md#start-from-a-clean-checkout) are installed. Start at the [checkpoint](docs/development.md#current-checkpoint), then read [the current foundation](docs/adr/0003-foundations.md), [the M0.2 evidence](docs/compatibility/m0.2-linked-projections.md) and [the M0.3 specification](docs/plan/core.md#m03). The [diagram directory](docs/architecture/README.md) explains the planned product. The external reports and old snapshots are optional background.

## Transfer checklist

1. Open `tooloud/` in the development workspace or a default Git clone. For a custom checkout or archive, locate the project root containing `Cargo.toml`. Read [AGENTS.md](AGENTS.md) and follow its [CLion or RustRover MCP workflow](AGENTS.md#ide-mcp) when available. Inspect the working tree and preserve changes.
2. Read [the current plan](docs/development.md), [ADR 0003](docs/adr/0003-foundations.md), [ADR 0004](docs/adr/0004-ai-studio.md), [ADR 0005](docs/adr/0005-project-history.md) and the assigned package. All eight plans are indexed in the [documentation map](docs/README.md#package-specifications). M0 and M1 define the first integrated workflow. M2–M4 are proposals to revisit after M1.
3. Check source and tests using the commands below. The repository retains the original commit `c8c4d00`. That commit alone and the 17 December snapshots predate the final audit. Use the current branch for development and the [audit index](docs/research/audit-index.md) to trace earlier results.

### Portable copy

For a current source snapshot with `tooloud/` and a sibling `SHA256SUMS`, extract into an empty directory, run `sha256sum -c SHA256SUMS` from that directory and open `tooloud/`. The snapshot can include changes not yet published to GitHub. Its included checkpoint and files govern that copy.

Only if you received the historical 19 December research archive, extract it into a new empty directory. It predates the architecture diagrams. Use the latest project files for active work. From its workspace root on Linux, run `sha256sum -c SHA256SUMS`. Then open `librecompose/`. The copy includes source, documentation and the original external reviews. It excludes Git metadata, build output, IDE state and the optional reference checkouts. Use the GitHub repository for Git history.

The earlier audit's hash lists describe the files it received on 17–18 December. Current plan and ADR edits legitimately differ. Verify the current copy with `SHA256SUMS`. Absolute links in the historical reports assume the original workspace. Use the [evidence trail](docs/README.md#evidence-trail) to locate those documents elsewhere.

## Naming and migration

The owner selected **Too Loud** and intends to use `tooloud.app`. The working tagline is **Compose. Record. Mix. Master.** Purchase of the new domain has not been confirmed in this handoff. The earlier `librecompose.org` purchase is separate. Domain availability and price checks were point-in-time observations.

Use [jecacs/tooloud](https://github.com/jecacs/tooloud) for the source and main branch. The local checkout now matches the repository name, `tooloud/`. The remaining technical identifiers below are proposals. Domain registration, DNS and application packaging are separate work.

| Area | Current | Proposed |
|---|---|---|
| Rust package | `librecompose-project-core` | `tooloud-project-core` |
| Desktop, engine and bridge | No product executables yet | `tooloud`, `tooloud-engine`, `tooloud-mcp` |
| Desktop ID and project suffix | No shipped format or bundle | `app.tooloud.studio`, `.tooloud` |

When migrating, update Cargo metadata and lockfile, scripts, live docs, examples, handoff links and remote URLs together. Check the research paths in the doctor and probes if the sibling directory moves. Preserve the historical brief and third-party checkouts. Verify the common checks, documentation links and remote identity after the move. Keep the rename separate from feature changes.

## Research baseline

The initial research review and the Rust workspace setup are complete. The [November brief](docs/archive/brief-2026-11-03.md) preserves the original product decisions, technical questions and test ideas. Its instructions to restart research, milestone numbering and proposed ZIP workflow are historical. Use the current development plan for sequencing and ADR 0003 for the current engineering baseline.

## What we are building

Too Loud is a source-available, AI-first professional digital audio workstation for Linux and macOS. A musician should be able to compose in standard notation and linked tablature, import Guitar Pro files, play virtual instruments, record multiple tracks, mix through VST3 effects and master a release. Standard notation and TAB both belong in the first editable version. A project may also consist entirely of recorded audio.

Ask GPT over MCP or an in-app agent to work on a song. The [studio engineer](docs/plan/ai-studio.md) writes editable parts, tunes installed VST3 plugins, renders, compares and revises, then helps record, edit, mix and master. The [teacher](docs/plan/practice.md) follows TAB, pinpoints a difficult phrase and compares attempts. [Reference sound design](docs/plan/tone.md) uses the player's DI or MIDI to try actual available controls.

The musician can grant a bounded run on an isolated work version, hear level-matched alternatives and keep selected changes in one undo. The desktop controls recording, ephemeral practice, disclosure and export separately. Recording and editing must work offline without an AI account. M1 demonstrates local measured feedback. Actual model listening requires its own test.

## Where the design stands

| Status | Direction |
|---|---|
| Owner decisions | Rust core, JUCE as the native audio and VST3 target subject to [licensing](THIRD-PARTY-NOTICES.md#juce-before-integration), Linux and macOS. The earlier domain `librecompose.org` is already acquired. |
| Source terms | [Too Loud Source License 1.0](LICENSE) allows paid creative work and restricts commercial code reuse and paid forks. Earlier AGPL grants and [third-party terms](THIRD-PARTY-NOTICES.md) survive. Confirm rights and obtain legal review before distribution. |
| Project model | Rust owns project identity, musical meaning, transactions and history. The UI, MCP and in-app planner share one command path. One note drives notation, TAB and playback. A new edit never rewrites an original take. |
| Time and storage | Keep exact musical positions, source frames and sample rates separate. Make clip anchoring explicit. Prototype a project directory with append-only media and a recovery journal. Use archives for collection. |
| History | Undo and Redo last for one open session. Explicit Save preserves a version for later comparison, audition and restore. Crash recovery has its own journal. M0.3 implements only the in-memory command and session behavior. |
| Audio and agent access | Keep one device clock and copy dry input before handing off DSP. A DSP thread is an experiment. A separate failure domain and hardware evidence are required to claim continuity after a plugin crash. Keep AI, IPC and file writes outside callbacks. A request for an exclusive render while recording returns busy. No edit or job silently stops a take. Local Stop, named Session actions, grant expiry and recorder safety rules apply. |
| Open choices | Start with a linear executor under the Rust plan. Exclude a second editable session. Qualify plugin isolation and latency before live recording. Evaluate Tauri 2, React/TypeScript, alphaTab and Rust rmcp through independent integration checks. |

[ADR 0001](docs/adr/0001-project-and-engine.md) preserves earlier reasoning. The current [foundation](docs/adr/0003-foundations.md), [studio contract](docs/adr/0004-ai-studio.md), [history decision](docs/adr/0005-project-history.md) and [license](LICENSE) supersede earlier conflicting guidance. The [studio](docs/research/studio-architecture.md) and [MCP](docs/research/ai-first-mcp.md) studies expand the [initial architecture review](docs/research/architecture-review.md).

## What runs today

From the repository root, run

```sh
./scripts/doctor.sh
./scripts/check.sh
cargo test --workspace --locked --offline --release
```

The [Rust library](crates/project-core/src/lib.rs) builds a validated, immutable in-memory project. It holds an ordered measure grid and an optional score with guitar parts, staves, voices, rhythmic events and notes. Time inside a measure is exact. Each note stores a spelled sounding pitch and a string and fret, and derives its written pitch and MIDI number. A fingering that conflicts with the pitch, or a stop past the highest fret, stays in the project with a diagnostic. One pass projects every note into notation, tablature and one potential attack, all naming the same source note. Pure calculations propose the note that a fret edit or a written-pitch edit would produce, spell new fret pitches through a key signature and list string choices instead of picking one. Confirming the written pitch already shown keeps the note's spelling and written override. A note whose stop already sounds its pitch within the fretboard comes back unchanged. The library also normalizes nonnegative rational quarter-note positions, converts an absolute position at constant integer tempo to a frame with one rounding step, and locates events in half-open audio blocks. 176 tests passed on Linux in debug and release. See the [M0.1](docs/compatibility/m0.1-project-model.md) and [M0.2](docs/compatibility/m0.2-linked-projections.md) evidence, including the M0.2 architecture review.

The [standalone probes](docs/research/probes/README.md) tested JUCE delay compensation, interrupted synthetic WAV files, selected alphaTab imports and a mock MCP exchange. The [run record](docs/development.md#preparation-results) distinguishes these observations from application capabilities. There is no working score editor, tempo map, native host, recorder or product MCP server yet. Real device, plugin, WebView, model audio forwarding and macOS checks remain open.

The optional sibling `../librecompose-refs/` holds research checkouts. Keep it outside the product build and Git history.

## Independent review

The [initial review](docs/research/architecture-review.md), [second check](docs/adr/0002-architecture-check.md), [external audit](docs/research/audit-index.md#first-review) and [re-audit](docs/research/audit-index.md#re-audit) are historical inputs. Read [the adjudication](docs/research/final-audit.md) and [the new experiments](docs/research/probes/final-checks.md) for the conclusions. G1 physical loopback with plugins, G2 macOS hardware, G3 power-loss testing, actual WebView interaction and model forwarding remain unverified. These checks do not block the in-memory M0 packages.

## Next development session

Use this prompt when assigned [M0.3](docs/plan/core.md#m03). For later sessions replace the package and expected results using the current checkpoint. See [the eight-bar reference](docs/development.md#shared-musical-example) and [integration order](docs/development.md#integration-order). Preserve the distinction between accepted engineering guidance and [open product choices](docs/development.md#decisions-and-failure-responses).

```text
Continue Too Loud. Implement M0.3 only, covering atomic manual edits,
session Undo and Redo in crates/project-core.

Use the existing tooloud checkout or a clean clone of
https://github.com/jecacs/tooloud.git. Read AGENTS.md first. Prefer
CLion or RustRover MCP when connected to this checkout. Otherwise use
local tools. Inspect Git status and history and preserve inherited work.
Start from current main containing the reviewed M0.2 fixes and ADR 0005
(306199e). A local topic branch is optional. Check the actual code and
use the recorded 176-test baseline when it still applies.

Read docs/code-quality.md, the checkpoint and shared fixture in
docs/development.md, docs/plan/core.md (M0.3), ADRs 0003 and 0005,
docs/architecture/06-command-system.md and the M0.2 evidence. Use the
retry rules in ADR 0004. D-07 is resolved. Preserve M0.2 behavior,
including concert key input, explicit fingering choices and the
distinction between confirming an override and intentional respelling.

First write a failing public-API test. In G major, change g1 from the
open first string to fret 2. Expect sounding F♯4, written F♯5, MIDI 66,
unchanged note and event IDs, position and duration, and one transaction.
Undo restores E4, E5 and MIDI 64 at a newer revision. Retry the original
request after Undo and verify it returns the first receipt without
erasing Redo. Redo restores the exact edited content at a newer revision.

Build one Rust command service over immutable snapshots. Accept typed
intent with project identity, expected revision, operation ID and
applicable musical context. Compute replacements on the authoritative
snapshot with the existing M0.2 rules. Never trust a detached preview.
Check project and session first, then prior operations before a stale
revision check. Identical retries return the same result. Changed intent
under an accepted ID conflicts. Keep receipt scope explicit and live only.
Apply this retry rule to Undo and Redo too. A fresh edit after Undo clears
Redo. A failed operation or a no-op changes neither stack nor revision.

Implement note and rest insertion, chord-tone addition, fret, written
pitch and duration changes, event deletion, Undo and Redo. Validate
ordered batches against one evolving candidate. Commit the whole batch
once with a newer revision, transaction ID, affected region, diagnostics
and one undo step. Capture dependencies and resulting changes. Keep
stable IDs on restoration and never reuse discarded IDs for new entities.
Handle revision exhaustion explicitly. Preserve untouched Arc branches.

Test wrong project, stale revision, rapid edits, duplicate delivery,
changed payload, empty history, failed second command, redo invalidation,
no-op confirmation, enharmonic changes and snapshot preservation. Prove
that a rejected edit leaves both nonempty history stacks intact. Check a
rest without an attack, a chord with two note IDs in one event, gaps after
shortening, and simultaneous notes on one physical string. Keep valid but
unplayable input with diagnostics. Reject a batch that promises playability
and cannot satisfy it. Preserve the one-pass projections.

D-07 option C means Undo and Redo belong to one open session. A fresh
session on an existing snapshot has empty stacks. Permanent saved versions,
version diff, sound comparison and crash recovery are later packages.
Do not implement persistence, a Save API, M0.4 agent proposals, UI, MCP,
tempo maps, native hosting, recording or playback in M0.3.

Follow the repository workflow. Preserve existing tests and the timing
helper. Give a brief plan and proceed with the implementation. Start with
failing examples and use independent literal expectations. Run the
following before handoff.

./scripts/doctor.sh
./scripts/check.sh
cargo test --workspace --locked --offline --release
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items
git diff --check

Review the complete feature diff against the starting commit, including
new files. Obtain independent review, resolve findings and repeat affected
checks and review. Update the checkpoint, handoff, affected diagrams and
docs/compatibility/m0.3-command-history.md with actual test evidence,
remaining limits and the next action. Follow the standing delivery rule
in AGENTS.md. Once M0.3 passes acceptance and review, commit the feature,
integrate it into main and push origin main without further confirmation.
Reuse checks on unchanged work. Verify the remote commit and report its
hash, public API, costs, test results and review findings. Stop before M0.4.
```
