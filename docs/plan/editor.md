# Score, desktop and import work

[Development plan](../development.md) · [Linked score views](../architecture/04-score-and-notation.md) · [Desktop and import](../architecture/15-desktop-ui.md)

[S1](../compatibility/s1-multi-instrument-score.md) is verified. The [original S2 evidence](../compatibility/s2-desktop-editor.md) records the first linked editor. Linux has [reviewed import](../compatibility/s3-import.md) for an S3 subset and [interactive editing](../../apps/desktop/README.md) for part of S4. The requirements below cover the broader scope, including native Apple Silicon qualification and the renderer decision. These packages build the notation and desktop contribution to M1. Add modules when their first executable check needs them. Preserve the Rust project as the authority for editing, import validation and musical identity.

Use the [desktop UI plan](ui.md) for the window and musician workflows across S2, S4 and S5. Its [work queue](../development.md#desktop-ui-work-queue) separates portable layout work, musical commands and studio services. Keep the requirements for closing each package below.

## S1

**Verified and delivered to `main` at `cbe6b89`** · [S1 evidence](../compatibility/s1-multi-instrument-score.md) · [Review corrections](../compatibility/s1-review-corrections.md) · [Fixtures](../../tests/fixtures/score/README.md) · **Extend the score and commands to a small multi-instrument arrangement.**

Prerequisite is M0.3. Work in `crates/project-core` and original `tests/fixtures/score` cases. No tempo-map implementation is required.

1. Extend the guitar example with two source staves for one piano part, percussion sounds independent of MIDI mapping, and a B♭ clarinet. Keep source staves separate from display views and preserve written pitch spelling and instrument transposition.
2. Model shared measures with actual duration, pickups, clefs and written key signatures. Add explicit rests, chords, independent voices, dotted durations, simple triplets, ties and basic dynamics. Keep grace events separate from ordinary duration validation. Define tie destinations per occurrence when repeats branch. Keep notated duration separate from effective duration. Store ordinary repeat markers for later compilation.
3. Extend validated transactions to pitch, fret, duration, accidental, tie, part and measure operations. Define overlap, overflow, ambiguous fingering and incomplete-measure diagnostics. Copying creates fresh identities and reconnects internal relationships. Deletion leaves no dangling links.

Pass when semantic tests preserve C♯ and D♭ as different spellings, produce MIDI 58 from clarinet written C4 once, and connect guitar notation and TAB to one note. Check a quarter-note pickup without padding, independent piano voices, exact triplets, ties across measures and copy/delete undo. Every invalid batch must preserve the document, revision and history. Retain fixture provenance, expected musical values and command test results as evidence.

Use the same commands and projections for [AI2's accompaniment](ai-studio.md#ai2) and the [AI11 TAB lesson](practice.md#ai11). Include playable bass tuning, stable named drum sounds and a repeat-specific location. S1 can supply static values without requiring an agent or recorded performance.

## S2

**Open: works on Linux, waits for macOS and the owner** · [S2 evidence](../compatibility/s2-desktop-editor.md) · [Renderer proposal](../adr/0008-editor-renderer.md) · [Start the editor](../../apps/desktop/README.md) · **Prove blank standard-note and TAB entry in a desktop window and decide the renderer.**

Start S2a with fixed projections. S2 command integration requires M0.3. Evaluate the renderer first in the actual macOS WebView on Apple Silicon. Test a 16-bar window of a 256-bar score, keyboard accessibility, local fonts, print feasibility, meters, waveform updates and focus transfer to native plugin windows. Run the same checks separately on Linux x86_64 when available. Compare Verovio TAB and print early. Record attribution and fallback decisions before committing the renderer. Proposed boundaries are `apps/desktop`, `apps/desktop/src-tauri` and `packages/notation-adapter`.

1. Build the Tauri 2 and TypeScript candidate with the documented platform prerequisites. Pin the successfully built dependencies and lockfiles. Restrict WebView capabilities to the first application operations and test desktop startup and shutdown with a simulated worker.
2. Project a Rust snapshot into alphaTab behind import, projection, render, hit-test, geometry and disposal interfaces. Keep cursor and selection in musical coordinates. Map note IDs to every visible rectangle using both document revision and layout generation.
3. From an empty staff, select a staff, voice and onset, then insert a standard note, rest and chord. Perform fret entry in TAB through the same command path. Keep projection-only padding outside the saved project.

Pass when both guitar views identify the same source note before and after resize, zoom, edit, undo and redo. Delayed layout results must never replace a newer generation. Use fixed projections for piano grand staves, percussion and transposition until S1 is integrated in S4. Verify one source event per note. Compare early and late edits with a fresh full render. Record screenshots, semantic assertions, hit-test results and separate projection, layout and paint timings on short and 256-bar scores. If blank insertion or view mapping fails, compare Verovio on the same fixtures and record an ADR before expanding the UI. Mark each untested operating system explicitly.

## S3

**Import a declared musical subset with visible loss reporting.**

Prerequisites are S1 and M0.5. Import qualification tests the reader separately from notation drawing. The [Guitar Pro reader](../architecture/02-module-dependencies.md#desktop-beside-the-workspace) shares the pinned alphaTab package with the notation adapter. S3a tests an isolated importer early. Use a disposable memory-limited worker for parsing, a headless pinned alphaTab adapter for candidate GP support, a separate Rust path for MusicXML/MXL, Rust import validation in `crates/project-core` and licensed `tests/fixtures/import` cases. No dependency objects cross into the document.

1. Define a versioned import result containing the candidate score, provenance, source locations, diagnostics and capability coverage. Parse away from the UI thread with cancellation and explicit input, decompression, element and event limits. Reject archive traversal, inconsistent ZIP local and central entries, external XML retrieval and budget violations. A timeout or process exit cannot replace the open project.
2. Cover GP5, GP7, GP8, MusicXML and MXL separately. Preserve parts, two-staff piano, spelling, voices, string numbering, tuning, capo, pickups, tuplets, ties, repeat markers and tempo events. Check group identity on actual fixtures independently of importer settings. Preflight unsupported MusicXML alterations where importer normalization would erase them.
3. Record per-fixture read, display, edit, perform and export status. Keep cells untested until their owning layer supplies evidence. The [qualified GP6/GPX subset](../compatibility/s3-import.md) has its own Linux checks. GP3 and GP4 still need separate qualification.

Pass when imported semantics match independently written expectations before committing the new document. Clarinet transposition and guitar capo must each apply once. Missing tuning and unsupported content must produce actionable diagnostics. Cancellation, malformed files and exceeded limits leave the open project untouched. Keep format/version, fixture rights, expected values, actual diagnostics and the support matrix as evidence. Successful parsing alone cannot complete later coverage cells.

The [GP7 and GP8 two-voice profile](../compatibility/gp8-paired-voices.md) adds one standard acoustic guitar with complete voices 1 and 2. Verify each occurrence from the source through import review, linked editing, playback and Save. Unsupported combinations still need separate qualification.

The [local S3 candidate](../compatibility/s3-import.md) uses the desktop session boundary for import and the existing project-core constructors for validation. Its evidence distinguishes an editable linked guitar import from richer headless, review-only and refused inputs. S3 remains open for platform qualification and lead review.

## S4

**Make the supported score subset editable from blank and after import.**

Prerequisites are S1, S2 and S3. Work in the desktop score UI and notation adapter, extending Rust commands only through reviewed domain changes.

1. Add keyboard note entry, duration and accidental controls, fret entry, voice selection, cursor movement and range selection. Support notes, rests, chords, ties, basic dynamics, meter, key and tempo changes, repeat markers and measure copying through acknowledged transactions.
2. Preserve selection and scroll position across projections. Show gaps, invalid duration edits, import losses and fingering choices at their musical locations. Serialize rapid commands against returned revisions.
3. Exercise the same piano and guitar passage from blank and from a fixture. Provide undo/redo and recoverable error presentation. Follow the transport conflict policy when an edit requires rebuilding playback.

Pass when both paths produce the expected canonical events, a fret edit changes both views, and undo restores pitch, rhythm and relationships. Test keyboard focus, consecutive edits, stale replies and relayout first in the macOS app. Check shortcut conventions on each platform. Keep a repeatable interaction script, semantic comparisons and measured command-to-paint latency with results recorded per platform. Rendering must never become an independent editable score.

## S5

**Expose the first complete studio workflow in one workspace.**

Prerequisites are S4, A5, A6, P2 and B1. Integrate desktop views with the project service, recorder metadata, render jobs and proposal review. Keep native scheduling inside the audio worker. Demonstrate transport and recording, mixer and plugins, then proposal review as three separate checks.

1. Connect the score to an arrangement view showing tracks, source takes, anchors and repeat occurrences. Display visible waveform tiles from discardable min/max caches. Route play, stop, seek, loop, metronome, track arming and channel selection through their owning services.
2. Add instrument assignment, insert effects, gain, pan, mute, solo, master meters and plugin-editor controls. Show acknowledged save status, missing plugins, recording gaps and worker recovery.
3. Review proposal diffs, render named A/B auditions while idle, play each with the selected take, then accept or discard. Identify the exact snapshot and dry/wet sources for local playback. A musician hearing the whole mix grants no audio to the bridge. Disable stale auditions and show busy results without interrupting capture.

4. Expose the [D-07](../adr/0005-project-history.md) Save, Discard and Cancel choices for unsaved work. Display saved versions, compare their musical changes and audition matched excerpts where sound state is available. Verify that only an explicit restore changes the working document, Undo reverses it and earlier saves survive.

Pass when the M1 passage can be created, recorded, auditioned, undone, saved and reopened with matching score semantics and unchanged take digests. Verify AI-disconnected editing, independent render cancellation, missing-plugin recovery and waveforms after cache deletion. Retain interaction evidence and service revision logs. Actual MCP client audio forwarding requires its separate bridge test. [AI4](ai-studio.md#ai4) extends this workspace with task limits, staged versions, cancel, audible evidence and selection of a subset. [AI11](practice.md#ai11) anchors teaching feedback to the exact passage and occurrence without rewriting the student's performance.
