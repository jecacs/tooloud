# Too Loud — development handoff

Updated 30 December 2026 · [Repository](https://github.com/jecacs/tooloud) · [Build instructions](README.md#start-here) · [Development plan](docs/development.md) · [Foundation decisions](docs/adr/0003-foundations.md)

**Resume from the [current checkpoint](docs/development.md#current-checkpoint).** Too Loud targets [macOS on Apple Silicon first](docs/development.md#platform-priority) and Linux x86_64 second. Windows is optional.

The GitHub repository is [jecacs/tooloud](https://github.com/jecacs/tooloud). The Rust packages still use the LibreCompose name. The general design audit is complete. F0 records foundation decisions. [ADR 0004](docs/adr/0004-ai-studio.md) adds studio control, lessons and sound design. See [AI1–AI13](docs/development.md#ai-studio-delivery). [M0.1](docs/compatibility/m0.1-project-model.md)–[M0.5](docs/compatibility/m0.5-time-and-placement.md) (plus M0 exit and review corrections) passed architecture review at `3b4f6b8`. [ADR 0005](docs/adr/0005-project-history.md) records the owner's choice of session Undo/Redo, permanent saved versions and independent crash recovery. [S1](docs/compatibility/s1-multi-instrument-score.md) extends `crates/project-core` to a multi-instrument score model, written rhythm, markings, ties and structural commands. S1 and its [architecture review corrections](docs/compatibility/s1-review-corrections.md) reached GitHub `main` in `cbe6b89`. [AI1](docs/compatibility/ai1-bounded-work.md) adds bounded work on isolated versions and selective approval in memory, for a scripted caller. No model, adapter or real sound is connected. [A2a](docs/compatibility/a2a-dry-first-handoff.md), a checkpoint inside A2, keeps a take whole while an effect stalls, hangs or dies. Its device and its effect are synthetic. This checkout includes its [review corrections](docs/compatibility/a2a-dry-first-handoff.md#architecture-follow-up). The current test evidence covers Linux. Native Mac verification remains open.

[Contributor guide](AGENTS.md) · [Code quality](docs/code-quality.md) · [Documentation map](docs/README.md) · [Dependencies](docs/development.md#integration-order) · [Decisions](docs/development.md#decisions-and-failure-responses) · [Next session](#next-development-session)

**30 December 2026 · Keep a blank measure and read a beat instruction.** On Linux, [enter a note in the final blank bar](docs/compatibility/gp-beaming.md) of a GP7 score and Undo. Then [change the fret under a short instruction](docs/compatibility/gp-beat-text.md), Save and reopen to check the text.

**30 December 2026 · Follow a picking pattern.** Open the [GP7 exercise](docs/compatibility/gp-pick-stroke.md) on Linux. Select the first upstroke in TAB and change its fret. The next upstroke stays on the open string. Save and reopen to check all four signs.

**30 December 2026 · Edit a chord on the second guitar.** Open a [two-voice exercise](docs/compatibility/gp-ensemble.md) on Linux. Change one fret, mark the other note **Ghost note** and [export the score](docs/compatibility/score-export.md). Compare the quieter attack in MIDI with the parentheses in MusicXML.

**30 December 2026 · Hear a harmonic.** [Touch the first string at fret 7](docs/compatibility/fretted-techniques.md). Compare it with the ordinary stopped pitch and try a ghost note and three picking speeds.

**29 December 2026 · Write a local score file.** [Export a one-bar guitar score](docs/compatibility/score-export.md) from the Song inspector. Inspect the sounding pitch in MIDI and the written pitch and three rests in MusicXML.

**29 December 2026 · Follow a GP7 phrase across a bar line.** [Open the five-note phrase](docs/compatibility/gp-transitions.md#follow-a-phrase-across-the-bar-line) on Linux. Listen for the new pick on the downbeat, then try the unison and change vibrato on just one string.

**29 December 2026 · Put a bass beside a guitar.** [Add a four-string bass](docs/compatibility/standard-bass.md). Compare an open E with fret 12 of the same string, mute the guitar and reopen both parts together.

**29 December 2026 · Edit a second voice on another guitar.** [Open two guitar tracks](docs/compatibility/gp-ensemble.md) and change only the sixteenth after the opening rest on the second guitar. Check the same written position in bar 2.

**29 December 2026 · Play two endings.** [Write a repeat](docs/compatibility/repeat-sections.md) and follow bars 1, 2, 1, 3 and 4. Change one fret and hear it on both passes.

**29 December 2026 · Edit a time signature, key or clef.** [Change an existing bar](docs/compatibility/bar-context.md). Loop it in 3/4 and then 6/8. The next downbeat stays in place and the pulse changes.

**29 December 2026 · Open a GP7 bend on Linux.** [Retime the marked G in a two-string chord](docs/compatibility/gp-bends.md). Check the original fret and the unaffected unison after saving and reopening.

**29 December 2026 · Shape one string’s pitch.** [Edit a bend, pre-bend or release](docs/compatibility/bend.md) on a stopped note. Move the peak and listen to the result. Compare two Saves with the same fret and different curve timing.

**29 December 2026 · Hear slides, Hammer-ons and Pull-offs.** [Play a three-note phrase](docs/compatibility/fretted-transitions.md#hear-the-difference). Compare a picked slide with a continuous glide. Loop both sides of a bar line and then each bar alone.

**29 December 2026 · Sounding vibrato in desktop preview.** [Hear two independent gestures](docs/compatibility/vibrato-preview.md) on a chord. Unisons retain separate marked voices. The original timing and written frets stay intact.

**29 December 2026 · More guitar score imports.** Try [GP7 slides, Hammer-ons and Pull-offs](docs/compatibility/gp-transitions.md) or [GP7 and GPX vibrato in mixed rhythms](docs/compatibility/gp-vibrato.md). Verify both endpoints or the exact note and attack after opening.

**29 December 2026 · Bar lines in the linked editor.** [Cross a bar line](docs/compatibility/fretted-transitions.md#cross-a-bar-line) on a single string. [Insert a group of bars](docs/compatibility/measure-session.md#insert-several-blank-bars) elsewhere with a chosen meter. Undo once.

**29 December 2026 · Written transitions on Linux.** [Connect two notes on one string](docs/compatibility/fretted-transitions.md) with Shift slide, Legato slide, Hammer-on or Pull-off. Save and compare the links. Use the Track inspector to check each link.

**29 December 2026 · Editable vibrato on Linux.** [Open GP7 and GPX exercises](docs/compatibility/gp-vibrato.md) with independent marks on notes and attacks. Edit one occurrence of a repeated chord. Check that the other keeps its original strengths.

**29 December 2026 · Compound practice on Linux in 9/8 and 12/8.** [Count three or four dotted quarters](docs/compatibility/practice-click.md#count-into-98-or-128). Check the meter before the first attack and the downbeat after the loop wraps.

**29 December 2026 · Vibrato on an attack.** [Add a tremolo-bar gesture](docs/compatibility/tremolo-bar-vibrato.md) to a chord. Compare two Saves with different widths. The event changes and both note identities stay the same.

**29 December 2026 · Practise in 6/8.** [Count two dotted-quarter pulses](docs/compatibility/practice-click.md) and check the written 6/8 meter in the count display. The first pulse of each bar is accented.

**29 December 2026 · Written note vibrato.** [Set Slight or Wide](docs/compatibility/note-vibrato.md) on one guitar note, select it through the staff and TAB, clear the mark and undo the change. Save and reopen to verify the strength. See the current [pitch motion settings](docs/compatibility/vibrato-preview.md).

**29 December 2026 · Two voices in GP7.** Open [the generated GP7 exercise](tests/fixtures/import/paired/gp7-with-rest.gp) on Linux. Select the D5 after the first rest in Voice 2, change fret 3 to 4, then save and reopen the project. [See which two-voice scores qualify](docs/compatibility/gp8-paired-voices.md).

**29 December 2026 · Practise in 2/4.** Turn on [Count-in and Metronome](docs/compatibility/practice-click.md) and loop a full 2/4 bar. Count two beats once, then listen for the accent on the first beat of each pass.

**28 December 2026 · Practise in 3/4.** Import a score in 3/4 and [loop its first bar at half speed](docs/compatibility/practice-click.md). Check the count of three, the accent on every downbeat and Stop during the count. A 2/2 bar still refuses the click, and the message names the supported meters.

**28 December 2026 · Vibrato in the import review.** Read [which vibrato a GP6 or GP7 track declares](docs/compatibility/gp-diagnostics.md#vibrato). Notes and the tremolo bar have separate strengths. The review explains the refusal and changes nothing in the open score.

**28 December 2026 · Rests in two GP8 voices.** Import the [exercise with written rests](docs/compatibility/gp8-paired-voices.md#try-it) on Linux. Select the D5 after the rest in Voice 2, change its fret, then try Undo and Redo, save and reopen.

**28 December 2026 · Local proposal review.** Run the [two-fret exercise](docs/compatibility/b1-local-refret.md#try-it) against an open scratch tab. Approve one choice and Undo it without losing a manual edit on the other guitar. This step uses the Rust session library only. Desktop review controls and the MCP connection remain open.

**28 December 2026 · Restore a saved version.** Use [two explicit Saves and one unsaved edit](apps/desktop/README.md#restore-a-save) to check Cancel, Restore, Undo and Redo. Save again to keep a third durable version. [Restore and recovery](docs/compatibility/restore-save.md) have different lifetimes.

**28 December 2026 · Count-in and metronome.** [Start a 4/4 loop at half speed](docs/compatibility/practice-click.md). Check Stop during the count, the first guitar attacks, the accent on every downbeat and the two settings after switching tabs.

**28 December 2026 · GP7 dynamics.** [Open a score with changing levels](docs/compatibility/gp7-dynamics.md). Check the two attack glyphs and the quiet mark on a written rest, edit the later attack in TAB and reopen the saved score.

**28 December 2026 · Incoming tie editing.** [Remove a tie from the previous note](docs/compatibility/tie-editing.md#remove-an-incoming-tie). The selected continuation can be on a different page from the source. Check the remaining arc and the two attacks after the edit.

**28 December 2026 · Two voices on one GP8 guitar.** Import the [two-bar exercise](docs/compatibility/gp8-paired-voices.md#try-it) on Linux. Check the same attack in the staff and TAB, edit Voice 2 and compare the two Saves. Reopen the project and check both voices.

**28 December 2026 · Saved versions.** [Compare two guitar Saves](apps/desktop/README.md#compare-two-saves) from the open project. Try a newer unsaved edit and verify that the comparison and the working score remain independent.

**28 December 2026 · Relative practice speed.** Try [50% and 100% in the opening bar](docs/compatibility/practice-speed.md). Check the displayed tempo, both guitar attacks, the wrap and the original editing position after Stop.

**28 December 2026 · Tied passages and native start.** Run the [voice 4 regression](apps/desktop/test/import-voice-passage.chrome.ts) with the [desktop checks](apps/desktop/README.md#check-it). The selection crosses the first 16-bar window. Copy both ends of the tie and check that cancelling an occupied paste leaves the original selection intact. For native playback, check the [typed refusals](docs/compatibility/a1-score-plan.md#written-intent-at-native-start) and the next clean start after Undo.

**27 December 2026 · Desktop checks.** Start with [Global view track actions](apps/desktop/README.md#manage-guitar-tracks) and the [numbered MusicXML and MXL profile](docs/compatibility/s3-import.md#numbered-guitar-voices-in-musicxml-and-mxl). Check the matching voice number and caret, then the capo position before confirming an edit. Use the [preview display](apps/desktop/README.md#follow-the-preview-display) across a page boundary. Test the native Apple Silicon workflow separately. The current import worker requires Linux.

**27 December 2026 · Guitar editing on Linux.** Choose **Guitar duo, 20 bars**. [Write in a second voice](apps/desktop/README.md#write-in-a-second-voice), [change the capo](apps/desktop/README.md#set-a-capo) and [move the guitar](apps/desktop/README.md#manage-guitar-tracks). Check that its music survives a save and reopen. Read [version compatibility](docs/compatibility/track-editor.md#changing-the-guitar-ensemble) before using an older build. Local voice creation and file import have separate admission rules.

**27 December 2026 · Imported ties.** Open a [supported tied guitar score](docs/compatibility/tie-import.md) on Linux. Check the linked staff and TAB endpoints across a bar line, edit the neighboring string, then undo, redo, save and reopen.

**27 December 2026 · Written rhythm import.** Run the [Linux import exercise](docs/compatibility/s3-import.md#editable-written-rhythm-on-linux). Inspect the triplets and short values across bars 16 and 17, then edit a fret, undo, redo, save and reopen. Check both forms of double-dotted 128ths and the following selectable notes after a redraw.

**27 December 2026 · Document tabs.** [Open two scores](apps/desktop/README.md#work-with-several-scores), edit both, undo on the first and return to the second. Cancel Close all at the second question. Verify that both scores are still available.

**27 December 2026 · Written beats.** [Mark a passage and copy it to another tab](apps/desktop/README.md#edit-a-passage). Hold a drag over a new range and press Delete. Release, then press Delete again. Only the newly selected notes become rests. One Undo restores the entire change. Verify the other track and both neighboring attacks.

**27 December 2026 · Electric score import.** Start with [a checked 24-fret guitar](docs/compatibility/import-modern.md#electric-guitars-with-six-to-nine-strings). After review, select an outer string in TAB, edit its fret, undo and change one open pitch. Save and reopen. Keep capo and multipart setup restrictions in place.

**27 December 2026 · Check bar duration.** Run [Check Bar Duration](apps/desktop/README.md#check-bar-duration) on a blank guitar and on the 256-bar riff. Verify that dismissing the report keeps the caret in place.

**27 December 2026 · Written section navigation.** [Jump between sections](apps/desktop/README.md#jump-between-sections) on either side of a page boundary. Double-click a marked bar number and check the written selection before copying.

**27 December 2026 · Single-tone shortcuts.** Use [I and X on the sheet](apps/desktop/README.md#use-the-editing-palette) to toggle Let ring and Dead note. Verify one member of a chord, Undo and the unchanged neighboring tone.

**27 December 2026 · Direct score zoom.** Open the [zoom menu](apps/desktop/README.md#choose-a-zoom-level), highlight 200% while 125% remains checked and cancel. Check the same note in both views after a committed change.

**27 December 2026 · Linux guitar import.** [Review a standard guitar with a static Overdrive preset](docs/compatibility/import-modern.md#standard-guitar-with-overdrive). Confirm the omissions, open the score and change a fret. Repeat with a different voice or sound automation and verify that the current project stays intact. The Linux session still makes the final eligibility decision.

**27 December 2026 · Workspace and tuning.** Start in [Electric guitar](apps/desktop/README.md#retune-an-electric-guitar). Press F5 twice, then F6 to open Track. Lower all strings by a semitone, keep the fingering and undo once. Check [pane shortcuts](docs/compatibility/score-workspace.md#pane-shortcuts) with a pending digit and [tuning bounds](docs/compatibility/electric-tuning.md#move-all-strings) on the outer strings. [UI-04](docs/plan/ui.md#ui-04) separates written beats from whole-bar commands. Native Mac verification remains open.

**26 December 2026 · Integrated Linux checkpoint.** Start with [Follow playback](docs/compatibility/playback-follow.md) and [the chord exercise](apps/desktop/README.md#shape-one-note-in-a-chord). Build the session, import worker and window together. Use a [compatible project reader](docs/compatibility/articulation-storage.md#record-compatibility). The editor and the [headless audio host](docs/compatibility/a1-score-plan.md) share the plan compiler. The window uses Web Audio for preview. Keep generated capture, the synthetic host and the project writer within their documented scopes.

The [score workflow checkpoint](docs/compatibility/sprint1-score-workflows.md) covers whole-bar editing, the session clipboard, project storage and the Linux guitar import profile. Start with the [playable example](docs/compatibility/sprint1-score-workflows.md#first-playable-example). Keep the broader editor and platform gates open.

For the current local editor, start with the [two-guitar walkthrough](apps/desktop/README.md#edit-two-guitars). The [track interface](docs/compatibility/track-window.md), [Rust session](docs/compatibility/track-session.md) and [import qualifications](docs/compatibility/gp-track-qualification.md) extend the single-guitar checkpoint above. The selected part controls note input. Whole bars and preview use every track. Native Apple Silicon qualification remains open.

For the next local guitar increment, try [Let ring](apps/desktop/README.md#let-a-string-ring) and check [stored record compatibility](docs/compatibility/let-ring-storage.md#record-compatibility). The per-note flag flows through a musician's local commands, Save and Undo. Keep broader import support, active playback behavior and target-platform evidence separate.

**26 December 2026 · Local practice editor.** Follow [Practise a passage](apps/desktop/README.md#practise-a-passage) and [Mute a single string](apps/desktop/README.md#mute-a-single-string). The [checkpoint](docs/development.md#current-checkpoint) identifies the affected packages. Keep Rust session, import worker and frontend from the same build. The current reader is required for Palm mute records. Earlier counts below describe their original component revisions.

## Working without previous sessions

The repository contains everything needed for work on the Rust core once the [baseline tools](docs/development.md#start-from-a-clean-checkout) are installed. Start at the [checkpoint](docs/development.md#current-checkpoint), then read [the current foundation](docs/adr/0003-foundations.md), [the M0.5 evidence](docs/compatibility/m0.5-time-and-placement.md) and the specification of the package the owner assigns. The [diagram directory](docs/architecture/README.md) explains the planned product. The external reports and old snapshots are optional background.

## Transfer checklist

1. Open `tooloud/` in the development workspace or a default Git clone. For a custom checkout or archive, locate the project root containing `Cargo.toml`. Read [AGENTS.md](AGENTS.md) and follow its [CLion or RustRover MCP workflow](AGENTS.md#ide-mcp) when available. Inspect the working tree and preserve changes.
2. Read [the current plan](docs/development.md), [ADR 0003](docs/adr/0003-foundations.md), [ADR 0004](docs/adr/0004-ai-studio.md), [ADR 0005](docs/adr/0005-project-history.md), [ADR 0006](docs/adr/0006-platform-priority.md), for audio work [ADR 0007](docs/adr/0007-device-period-handoff.md), and the assigned package. All eight plans are indexed in the [documentation map](docs/README.md#package-specifications). M0 and M1 define the first integrated workflow. M2–M4 are proposals to revisit after M1.
3. Check source and tests using the commands below. The repository retains the original commit `c8c4d00`. That commit alone and the 17 December snapshots predate the final audit. Use the current branch for development and the [audit index](docs/research/audit-index.md) to trace earlier results.

### Portable copy

For a current source snapshot with `tooloud/` and a sibling `SHA256SUMS`, extract into an empty directory. From that directory verify the files with `shasum -a 256 -c SHA256SUMS` on macOS or `sha256sum -c SHA256SUMS` on Linux, then open `tooloud/`. The snapshot can include changes not yet published to GitHub. Its included checkpoint and files govern that copy.

Only if you received the historical 19 December research archive, extract it into a new empty directory. It predates the architecture diagrams. Use the latest project files for active work. From its workspace root on Linux, run `sha256sum -c SHA256SUMS`. Then open `librecompose/`. The copy includes source, documentation and the original external reviews. It excludes Git metadata, build output, IDE state and the optional reference checkouts. Use the GitHub repository for Git history.

The earlier audit's hash lists describe the files it received on 17–18 December. Current plan and ADR edits legitimately differ. Verify the current copy with `SHA256SUMS`. Absolute links in the historical reports assume the original workspace. Use the [evidence trail](docs/README.md#evidence-trail) to locate those documents elsewhere.

## Naming and migration

The owner selected **Too Loud** and intends to use `tooloud.app`. The working tagline is **Compose. Record. Mix. Master.** Purchase of the new domain has not been confirmed in this handoff. The earlier `librecompose.org` purchase is separate. Domain availability and price checks were point-in-time observations.

Use [jecacs/tooloud](https://github.com/jecacs/tooloud) for the source and main branch. The local checkout now matches the repository name, `tooloud/`. The remaining technical identifiers below are proposals. Domain registration, DNS and application packaging are separate work.

| Area | Current | Proposed |
|---|---|---|
| Rust packages | `librecompose-project-core`, `librecompose-ai-studio`, `librecompose-audio-handoff`, `librecompose-audio-handoff-process` | `tooloud-project-core`, `tooloud-ai-studio`, `tooloud-audio-handoff`, `tooloud-audio-handoff-process` |
| Desktop, engine and bridge | `librecompose-desktop` and `librecompose-desktop-session` build the development program `too-loud`. The headless Rust audio host runs controlled processors. The product bridge is pending. | `tooloud`, `tooloud-engine`, `tooloud-mcp` |
| Desktop ID and project suffix | The development build uses `app.tooloud.studio`. No shipped format or bundle. | Confirm the identifier before distribution. The proposed suffix is `.tooloud`. |

When migrating, update Cargo metadata and lockfile, scripts, live docs, examples, handoff links and remote URLs together. Check the research paths in the doctor and probes if the sibling directory moves. Preserve the historical brief and third-party checkouts. Verify the common checks, documentation links and remote identity after the move. Keep the rename separate from feature changes.

## Research baseline

The initial research review and the Rust workspace setup are complete. The [November brief](docs/archive/brief-2026-11-03.md) preserves the original product decisions, technical questions and test ideas. Its instructions to restart research, milestone numbering and proposed ZIP workflow are historical. Use the current development plan for sequencing and ADR 0003 for the current engineering baseline.

## What we are building

Too Loud is a source-available, AI-first professional digital audio workstation for macOS and Linux. A musician should be able to compose in standard notation and linked tablature, import Guitar Pro files, play virtual instruments, record multiple tracks, mix through VST3 effects and master a release. Standard notation and TAB both belong in the first editable version. A project may also consist entirely of recorded audio.

Ask GPT over MCP or an in-app agent to work on a song. The [studio engineer](docs/plan/ai-studio.md) writes editable parts, tunes installed VST3 plugins, renders, compares and revises, then helps record, edit, mix and master. The [teacher](docs/plan/practice.md) follows TAB, pinpoints a difficult phrase and compares attempts. [Reference sound design](docs/plan/tone.md) uses the player's DI or MIDI to try actual available controls.

The musician can grant a bounded run on an isolated work version, hear level-matched alternatives and keep selected changes in one undo. The desktop controls recording, ephemeral practice, disclosure and export separately. Recording and editing must work offline without an AI account. M1 demonstrates local measured feedback. Actual model listening requires its own test.

## Where the design stands

| Status | Direction |
|---|---|
| Owner decisions | Rust core, JUCE as the native audio and VST3 target subject to [licensing](THIRD-PARTY-NOTICES.md#juce-before-integration), [macOS first, Linux second, Windows optional](docs/adr/0006-platform-priority.md). The earlier domain `librecompose.org` is already acquired. |
| Source terms | [Too Loud Source License 1.0](LICENSE) allows paid creative work and restricts commercial code reuse and paid forks. Earlier AGPL grants and [third-party terms](THIRD-PARTY-NOTICES.md) survive. Confirm rights and obtain legal review before distribution. |
| Project model | Rust owns project identity, musical meaning, transactions and history. The UI, MCP and in-app planner share one command path. One note drives notation, TAB and playback. A new edit never rewrites an original take. |
| Time and storage | Keep exact musical positions, source frames and sample rates separate. Make clip anchoring explicit. Prototype a project directory with append-only media and a recovery journal. Use archives for collection. |
| History | Undo and Redo last for one open session. Explicit Save preserves a version for later comparison, audition and restore. Crash recovery has its own journal. M0.3 implemented the in-memory command service and session history. |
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

The [Rust library](crates/project-core/src/lib.rs) builds a validated, immutable in-memory project. It holds an ordered measure grid (with optional `TimeSignature`s, explicit pickup measures, ordinary `RepeatMarker`s, authored bar-relative `WrittenTempo` marks, an explicit performance form and M0.5's working exact step `TempoMap`—distinct from the legacy constant-tempo `BeatPosition::to_frame` helper), optional `Media` (immutable sources, audio tracks, and beat- or elapsed-anchored clips with continuous splits and revision-bound occurrence links), and an optional multi-instrument `Score`. Parts carry a typed `InstrumentAssignment` (`Fretted`, `Pitched`, or `Percussion`) supporting 2-staff piano, standard guitar, playable 4-string bass, transposing B♭ clarinet and named drum kits independent of MIDI mapping. Staves own voices plus contextual clefs, written key signatures and dynamics. Voices hold ordinary positive-duration events (notes, chords up to 128 notes, rests, exact rational tuplets) separately from zero-duration `GraceEvent`s. Explicit `Tie`s connect compatible notes within and across measures, including branching ties across repeated sections without duplicating source note identities. One pass projects every note into notation, optional tablature (`Option<TabNote>`, present for fretted parts only) and one potential attack; `Project::playback` and `Project::playback_entries` suppress tie continuations consistently in bounded memory and time. A single `CommandService` executes typed atomic batches (including pitch, accidental, fret, percussion, grace, tie, marking, retuning, part/staff/voice/measure structural edits, copy/delete, tempo, form and clip commands), session Undo/Redo, operation retries, reviewable proposals with derived read/write dependencies (including staff markings, ties, instruments, grid, part structure and score structure), safe disjoint rebasing, and strictly scoped `Delegate` grants.

The [studio service](crates/ai-studio/src/lib.rs) lets a caller work for the musician. A run has separate rights to read, edit, tune, propose and render, limits that add up over the whole run, and a deadline. The caller stages alternatives on isolated versions. The musician keeps editing, chooses single changes and approves the exact result once, as one Undo step. The caller in the tests is a script, and the sound and the render worker are mocks. Watch it with `cargo run --release --locked --offline --example two_endings`.

[Mark a section](apps/desktop/README.md#mark-a-section) and click its name to edit it on the sheet. [Tie two notes](apps/desktop/README.md#tie-two-notes) to hear one sustained attack. Try an [electric guitar with six to nine strings](apps/desktop/README.md#start-an-electric-guitar-score) and [change its tuning](apps/desktop/README.md#retune-an-electric-guitar). The [desktop editor](apps/desktop/README.md) opens an empty guitar bar and writes notes from the keyboard. Notation and TAB show the same notes of one Rust session. From the repository root run `npm run dev` for a browser. For the native window run `npm run tauri dev` in `apps/desktop`. Follow the [setup instructions](apps/desktop/README.md#set-up-once) first. This checkout adds [reviewed import](docs/compatibility/s3-import.md), [MIDI preview](docs/compatibility/song-preview.md) and [project storage](docs/compatibility/song-storage.md) to the [S2 checkpoint](docs/compatibility/s2-desktop-editor.md). Run the [integrated example](apps/desktop/README.md#play-and-reopen-a-guitar-score) here. The first explicit Save starts persistent custody. Scratch edits can still be lost on close.

The [audio handoff](crates/audio-handoff/src/lib.rs) serves one period of an audio device. It captures dry input in a bounded queue before processing. In same-period mode it offers a block and waits up to the deadline for its result. In delayed mode it records whether the previous result was ready at entry, handles that result after capture and offers the current block without waiting. Every period reports playback or a reason for silence. The worker runs on a thread or, through its [process side](crates/audio-handoff-process/src/lib.rs), in a process that may be killed. The device, the effect and the supervisor are synthetic, and nothing records from a real input. Watch a take through a failing effect with `cargo run --release --locked --offline -p librecompose-audio-handoff --example walkthrough`.

The [A3 executor](docs/compatibility/a3-linear-dispatch.md) runs controlled processors. [A1a](docs/compatibility/a1-score-plan.md) compiles a committed score and dispatches it from a stopped position. The standalone [A5a fixture](crates/capture/README.md) writes and recovers generated dry input. Run its [separate process checks](crates/capture/README.md#checked-take-across-a-dsp-process-exit) to verify dry samples and gaps when a synthetic effect exits. The [P1a record](docs/compatibility/p1-saved-score.md) describes the project writer and its original scope. The native device, plugins, and desktop connections to the Rust host and capture fixture remain open.

The A2a and AI1 review revision passed 1,078 tests per profile on Linux. The earlier integrated editor revision passed 927 per profile. Those counts describe their source revisions. Capture, project storage and the desktop session each have a separate manifest and test suite. The desktop has [its own checks](apps/desktop/README.md#check-it). See the [M0.1](docs/compatibility/m0.1-project-model.md)–[M0.5](docs/compatibility/m0.5-time-and-placement.md), [M0 review corrections](docs/compatibility/m0-review-corrections.md), [S1](docs/compatibility/s1-multi-instrument-score.md), [S1 review corrections](docs/compatibility/s1-review-corrections.md), [split of the edit draft](docs/compatibility/editing-core-split.md), [tie validation](docs/compatibility/validation-tie-index.md) and [AI1](docs/compatibility/ai1-bounded-work.md) evidence. The last page also records the [corrections after the architecture review of AI1](docs/compatibility/ai1-bounded-work.md#architecture-review-and-corrections), which the owner rechecked on 22 December 2026 and which were published on 23 December 2026.

The [standalone probes](docs/research/probes/README.md) tested JUCE delay compensation, interrupted synthetic WAV files, selected alphaTab imports and a mock MCP exchange. The [run record](docs/development.md#preparation-results) distinguishes these observations from application capabilities. The live device host, recorder and product MCP server remain open, along with real plugin, model audio forwarding and macOS checks. The editor ran in a WebView on Linux only.

The optional sibling `../librecompose-refs/` holds research checkouts. Keep it outside the product build and Git history.

## Independent review

The [initial review](docs/research/architecture-review.md), [second check](docs/adr/0002-architecture-check.md), [external audit](docs/research/audit-index.md#first-review) and [re-audit](docs/research/audit-index.md#re-audit) are historical inputs. Read [the adjudication](docs/research/final-audit.md) and [the new experiments](docs/research/probes/final-checks.md) for the conclusions. G1 physical loopback with plugins, G2 macOS hardware, G3 power-loss testing, WebView interaction on macOS and model forwarding remain unverified. These checks do not block the in-memory M0 packages.

## Next development session

The [desktop work queue](docs/development.md#desktop-ui-work-queue) tracks each window change separately. Try the [two-guitar frame](docs/compatibility/score-workspace.md#wide-and-compact-windows), [fixed page](apps/desktop/README.md#pan-a-fixed-page), [first system](apps/desktop/README.md#read-the-start-of-the-score), [preview display](apps/desktop/README.md#follow-the-preview-display), [palette](apps/desktop/README.md#use-the-editing-palette), [inspector](apps/desktop/README.md#inspect-the-score-and-track) and [track map](apps/desktop/README.md#read-the-track-map). Repeat the [UI-08 checks](docs/plan/ui.md#ui-08) for every affected workflow. Each open tab keeps its own score, caret and editing history. [Preview controls](apps/desktop/README.md#mix-the-preview) apply per part before the shared master. Check the [whole-score activity map](apps/desktop/README.md#jump-across-a-song) and build the session and window together. Try [written dynamics](apps/desktop/README.md#write-a-dynamic) with a [compatible reader](docs/compatibility/written-dynamics.md#storage-and-older-readers). Use the [rhythm exercise](apps/desktop/README.md#enter-an-eighth-note-triplet) to check eighth-note triplets at beat 2. Try [editing song information](apps/desktop/README.md#edit-song-information) and read the [compatibility notes](docs/compatibility/song-information.md#record-compatibility) before switching builds. Keep disabled symbols, new page arrangements and persistent mixer settings open until their services and interaction checks are available.

This checkout includes the [score workspace](docs/compatibility/score-workspace.md). The visible track and measure data come from the Rust projection. Continue with the [workspace walkthrough](apps/desktop/README.md#score-workspace) and preserve the separate Song, import, native window and platform qualification gates.

M0, S1 and AI1 are on `main`, AI1 with its corrections after the architecture review since 23 December 2026. [S2](docs/compatibility/s2-desktop-editor.md) remains open. The [review corrections](docs/compatibility/s2-desktop-editor.md#architecture-recheck) follow the original submission at `080a286`, the [corrections of 24 December](docs/compatibility/s2-desktop-editor.md#crowded-signs-and-far-ledger-lines) follow `3670e8e`, and [two more](docs/compatibility/s2-desktop-editor.md#a-click-between-two-strings) follow `592cd57`. The editor lineage starts at `d1503f0`. Its S3-R2 checkpoint at `6bb24a9` gained the playback plan and project writer. The current source also includes the A2a corrections from `97d731f` and the [AI1 narrowing and shutdown follow-up](docs/compatibility/ai1-bounded-work.md#follow-up-on-narrowing-and-shutdown) from `700892e`. The [monitoring choices](docs/compatibility/a2a-dry-first-handoff.md#choices-for-the-owner) remain open. To qualify S2, run the [first keys](apps/desktop/README.md#try-this-first) in the native window on a Mac with Apple Silicon, record what differs, and take the [decisions that belong to the owner](docs/compatibility/s2-desktop-editor.md#decisions-for-the-owner).

Use this prompt when the owner assigns the next package, for example additional editor or audio work after checking the relevant branch and [integration order](docs/development.md#integration-order). Replace the package and its expected results using the current checkpoint. Preserve the distinction between accepted engineering guidance and [open product choices](docs/development.md#decisions-and-failure-responses).

```text
Continue Too Loud. Implement <package> only, as specified in
docs/plan/<file>.md, in the existing Rust workspace.

Use the existing tooloud checkout or a clean clone of
https://github.com/jecacs/tooloud.git. Read AGENTS.md first. Prefer
CLion or RustRover MCP when connected to this checkout and reliable,
and check the files on disk after any IDE write that timed out.
Inspect Git status and history and preserve inherited work. Verify
the assigned package and its prerequisites on the current checkout.
Check the code and test baseline.
Follow the platform priority in docs/development.md. Use macOS on Apple
Silicon as the reference for desktop and audio workflows. Retain Linux
support. Windows is optional and needs no work unless assigned. Record
results separately for each platform.

Read docs/code-quality.md, the checkpoint and shared example in
docs/development.md, the package specification and its direct
prerequisites, ADRs 0003-0007, the affected architecture diagrams and
the relevant M0, S1, AI1 and A2a evidence, including review corrections.
Keep one Rust project authority, one command path and one session history.

Give a brief plan and proceed. Start with failing examples and use
independent literal expectations. Run the following before handoff.

./scripts/doctor.sh
./scripts/check.sh
cargo test --workspace --locked --offline --release
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items
git diff --check

Review the complete feature diff, obtain independent review, resolve
findings and repeat affected checks. Update the checkpoint, handoff,
affected diagrams and the package evidence. Follow the standing
delivery rule in AGENTS.md and stop at the package boundary.
```
