# S3 score import

This page records the earlier S3 baseline. For the current Linux guitar profile see [GP5 and GPX](import-legacy.md), [GP7 and GP8](import-modern.md) and [editing after acceptance](sprint1-score-workflows.md). Those records supersede the earlier Guitar Pro eligibility and archive examples below.

Local Linux candidate on `s3-score-import`. The S3-R2 corrections build on `e2b47e74f486487173189781e348b0268023f1e5`. S3-R1 followed the original import `e69467941b07eac356248e63a2a8de37eaa0066f` and the editor correction `5d68fd763e88095adb9b48febc77c62952761564`. S3 and the native macOS gate remain open. The editor uses the same Rust project and history for built-in and accepted imported scores.

## Editable written rhythm on Linux

A score within its source format's guitar profile can open with notes, rests and chord tones written as whole notes through 128ths, with up to two dots and either ordinary timing or the exact 3:2 triplet ratio. Rust retains each value and rational onset, including spelling and recorded string and fret. Double-dotted 128ths have exact timing in ordinary time and as 3:2 triplets. The current renderer aligns subsequent events in supported written passages. Irregular empty gaps can still use approximate spacing. Other ratios, including 6:4, and three or more dots also block editing. The editor keeps its limit of 128 events per voice in a bar.

MusicXML and MXL accept per-note `time-modification`. A declared normal unit must match the note type and dot count. Explicit tuplet grouping and contradictory or malformed rhythm fields block editing. GP sources must pass their own checked reading path before the shared profile applies. This covers the qualified GP5, GPX, GP7 and GP8 subsets and preserves the existing rules for Guitar Pro files with no version declaration.

The synthetic Linux checks open original exercises for explicit approval, compare the written values across adjacent bars and select across the score window in linked staff and TAB. A second exercise selects the notes following both forms of the double-dotted 128th before and after a redraw. The checks edit one fret, undo, redo, save and reopen the same music. Saved projects use the existing written-value format and require no migration. Use matched session and renderer builds. A build that rolls back the renderer alignment correction must also restore the earlier review-only rule for both double-dotted 128ths.

```sh
m=apps/desktop/session/Cargo.toml
cargo test --manifest-path "$m" --locked --offline --test import_rhythm
cargo build --manifest-path "$m" --locked --offline --bins
npm run test:chrome -- apps/desktop/test/import-rhythm.chrome.ts
```

## Editable ordinary guitar ties

[Ordinary ties](tie-import.md) can open for editing from a supported MusicXML, MXL or explicitly qualified GP7 or GP8 score. The original source fixes the two endpoints and the physical string. The linked staff and TAB retain the chain across bars, including the supported triplet rhythm. Review and approval precede opening.

## First runnable example

From the repository root with the locked desktop dependencies installed, reproduce the held request over a replaced preview host. The test reopens Piano at the original Guitar revision, requires Rust to refuse the delayed start with `closedSession` and opens a fresh review for Piano.

```sh
m=apps/desktop/session/Cargo.toml
cargo build --manifest-path "$m" --locked --offline --bins
npm run test:chrome -- apps/desktop/test/import.chrome.ts -t 'a delayed import cannot follow a preview host replacement'
```

Run the original edited-score refusal and linked-edit examples with the same dependencies.

```sh
m=apps/desktop/session/Cargo.toml
cargo test --manifest-path "$m" --locked --offline --test import conflicting_capo_keeps_the_edited_host_and_both_history_stacks -- --exact
cargo test --manifest-path "$m" --locked --offline --test import xml_and_mxl_one_linked_edit -- --exact
```

The first test adds conflicting capo declarations to the existing guitar fixture in memory. Rust refuses explicit acceptance and preserves the edited score, caret event, revision, Undo and Redo. The two files in [the fixture directory](../../tests/fixtures/import/README.md) encode the same guitar bar. After explicit acceptance of either original file, the same source note is selectable in standard notation and TAB. Entering fret 2, Undo and Redo produce MIDI 64 → 66 → 64 → 66 with the same note and event IDs. The new session starts with empty history.

## Where the import runs

The page reads a selected `File` in slices and awaits one upload call per chunk. `Host` associates each selection with the document session, revision and a monotonically increasing decimal generation. A newer selection retires older ones even if the new file fails its name or size check. A scoped cancellation can reach the host before the start arrives. Once admitted, the upload uses its issued token. A disposable process turns the file into a versioned candidate, and the supervisor builds the validated Rust project off the session lock. Only explicit confirmation of an editable review installs the score. Edit, Undo, reopen and expiry also invalidate the review. Duplicate acceptance returns its recorded receipt, with a current page if that accepted session is still open.

Each new dev or release preview process gets a Vite-generated UUID v4 namespace through a validated stdio startup argument. The Rust host includes it in document names, their entity names and import tokens. A delayed request addressed to a replaced host gets `closedSession` even when the new document has the same revision. Opening a score after eviction starts a fresh document and history. The standalone stdio and native hosts keep their existing process-local names.

## Changing dynamics in Guitar Pro 7

The [single-guitar profile](gp7-dynamics.md) preserves explicit levels on attacks and written rests. The [guarded tests](../../apps/desktop/session/tests/import_dynamics.rs) check note identity, exact rhythmic positions and preview. The [mounted exercise](../../apps/desktop/test/import-dynamics.chrome.ts) checks the written signs, linked edit and saved result.

## Two voices in Guitar Pro 7 and 8

A [separate GP7 and GP8 profile](gp8-paired-voices.md) covers two complete voices on one acoustic guitar. It requires an explicit matching GP version, checked guitar setup, independent strings and sounding keys for simultaneous tones, and one opening quarter-note rate. Both written lanes retain their source numbers and their own dynamics. The [original exercise](../../tests/fixtures/import/paired/README.md) includes coincident and separate attacks. A score with several acoustic guitars can combine [one or two complete voices per track](gp-ensemble.md). Empty secondary lanes, other instruments and the more general XML voice shapes below remain outside those profiles.

## Numbered guitar voices in MusicXML and MXL

The current MusicXML and MXL profile requires one standard-tuned six-string guitar part, zero capo, one staff and octave-down written transposition. Voice 1 is required. Complete written voices in slots 2 through 4 are optional and keep their source numbers. An import with voices 1 and 4 opens those two slots, with their own notes and rests. Select a voice in the palette to edit it in the linked staff and TAB.

Every imported voice needs ordinary notes or explicit written rests in every source bar. A complete all-rest voice is written music. A forward moves time and leaves a gap. A wholly empty additional slot stays review-only. An otherwise written secondary voice that is absent from an existing bar receives an incomplete rhythm diagnostic with its voice number and one-based bar position. Skipping a printed bar label does not create an extra bar.

The profile keeps [supported ordinary rhythms](#editable-written-rhythm-on-linux) and [ordinary fretted ties](#editable-ordinary-guitar-ties) in complete linear passages. Ties follow their own voice. Each voice has its own limit of 128 events per bar. Overlapping stops on the same physical string keep the score in review. Headless results can preserve other tunings, capo, pickups and additional tuplet ratios for review. Grace notes, unsupported repeat structures, written tempo and dynamics remain review-only in these formats. See the [GP-family qualification rules](import-modern.md). Musical diagnostics and source associations are derived before opening the document. Source strings, names and messages are plain text.

Use MusicXML 4.0 partwise without a DOCTYPE declaration or processing instructions, including inside MXL. This applies to standard MusicXML DOCTYPE declarations too. Choose declaration-free MusicXML when your exporting application offers it. An XML version and encoding declaration is supported.

A plain minor mode declaration can open for editing when the rest of the score meets the profile above. The review identifies the source key, and the project keeps its signature and written notes. The minor mode label is omitted. Other explicit modes besides major and minor still require review.

The import review reports an omitted authored part name or abbreviation. The editor uses its own part labels. The ordinary `Guitar` placeholder does not add a notice.

MusicXML uses separate written and sounding pitches. An octave-only transposition may omit diatonic steps when its chromatic offset is zero. A nonzero chromatic transposition requires explicit diatonic steps so the spelling stays unambiguous. Tuning lines count from the bottom and guitar fingering strings start from the highest string. Capo is relative to the open tuning and applies once. See [staff tuning](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/staff-tuning/), [capo](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/capo/), [string](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/string/) and [transposition](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/transpose/).

## Resource and protocol bounds

| Resource | Limit |
|---|---|
| Selected source and one decoded chunk | 4 MiB total, 64 KiB per chunk |
| Raw Vite body and stdio request | 96 KiB import plus stdio routing prefix, 8 MiB ordinary traffic |
| Archive and XML | 32 MiB cumulative expansion, 256 ZIP members, 64 XML levels, 250,000 elements, 65,536 notes |
| Score model | 1,024 bars per part, 32 parts, 8 staves per part, 16 voices per staff. The editable profile also caps display density. |
| Worker output | 16 MiB candidate envelope, 100 detailed diagnostics with separate severity totals |
| Linux process limits | 1 GiB address space, 8 CPU seconds, 10 seconds for the host timeout and an 11-second guardian backstop |
| File start reply | 10 seconds on the editor side. A new selection can proceed while an earlier reply is pending. |
| Upload and review | Five minutes of idle time, measured with a monotonic clock and checked on the next host interaction |

Linux clears the worker environment and uses a private process group. A dedicated guardian invokes trusted `prlimit` before starting the parser. Its input and output pipes carry bounded data. The guardian watches for loss of its originating process as well as controlled cancellation. On timeout, cancellation or shutdown it reaps the parser and any adopted Node child. The parent can terminate the owned group if the guardian fails to respond. An unavailable limit or ownership setup fails the job. The GP adapter uses a fixed local Node executable and the pinned alphaTab package. Tauri validates decoded chunks after framework deserialization. The limits govern the trusted local application path and parser resource use.

If the preview tab disappears without making a cancellation call, the parser still hits its own deadline. The bounded in-memory upload or review can remain in the idle session until another request or preview cleanup. A timed-out start asks the musician to choose the file again. Native replies may still arrive, and the editor discards replies from retired selections. Acceptance has three bounded reply attempts with the same operation token, then offers **Check import result** while preserving the editing fence.

See the [desktop setup](../../apps/desktop/README.md#review-an-imported-score) and [trust boundaries](../architecture/16-security-boundaries.md#the-page-of-the-desktop-window).

## Format and fixture coverage

The table describes the original S3 fixtures and observed profiles. Use the current links at the top of this page for later eligibility and editing changes.

| Source | Read and Rust validation | Display and edit | Performance and export |
|---|---|---|---|
| MusicXML 4.0 partwise | Original guitar control keeps exact quarter rests, G-major spelling, standard tuning and octave-down written transposition. | Reviewed and edited in linked staff and TAB. | The score has one potential attack. Audio playback and file export are outside S3. |
| MXL | The same score under a checked single-rootfile container. Stored and deflated members have independent controls. | Same linked edit and history result as MusicXML. | Same potential attack as MusicXML. |
| GP5 | Reads a positive 5.00/5.10 header with the specific pinned GP3–5 reader. Local 5.10 strings, repeat and tuplet controls validated 6, 12 and 8 notes respectively. The notes fixture exceeds its declared bar length. Any detected tie refuses the projection with the source bar, binary voice slot and beat when known. | Valid results stay review-only because binary spelling, dynamics and effects have partial coverage. | Unqualified. |
| GP7 | A local 7.6.0 chord-diagram control validated one bar, zero ordinary notes and a written tempo of 120. The reference notes archive fails descriptor consistency. | The validated control stays review-only. Version-specific editing remains unqualified. | Unqualified. |
| GP8 | The original tempo archive fails descriptor consistency. In a private conforming analysis container, its exact GPIF payload validates 4 bars and 21 notes, with 120 at bar 1 onset and 60 at quarter 2. A separate 8.1.4 source reaches Rust but exceeds its 4/4 bar. | The validated payload stays review-only. Version-specific editing remains unqualified. | Unqualified. |
| GP family, synthetic GPIF | The repository control has a checked `Content/score.gpif` in a `VERSION=7.0` container with no major-version claim. Explicit tempo and dynamics have separate preserving controls. Nondefault labels, MIDI programs, banks in a plain single preset and known routing are disclosed when omitted. Multiple presets, effects and other playback state stay outside the editable profile. | The unmarked guitar passes linked editing. Explicit let-ring, tempo and dynamics remain review-only. | No GP audio or export qualification. |

The archive preflight and pinned GP reader see the same canonical score payload. A ZIP container version alone supplies no GP7 or GP8 attribution. The local research examples are separate from the fixtures distributed in this checkout. See the [fixture provenance](../../tests/fixtures/import/README.md).

MusicXML `time-modification` can preserve exact per-note ratios. Authored tuplet grouping and the concert-score convention are outside the profile. MusicXML, the MXL rootfile index and GPIF require unqualified element names. A full-measure rest must begin at zero and fill its nominal meter. The reader rejects a conflicting transposition and keeps a fretted part with an incompatible explicit pitched MIDI program review-only.

A fixed capo applies from the initial setup. Equal declarations may repeat. Conflicting declarations and a nonzero first declaration after a note or rest refuse import, including after the cursor returns to the start. A TAB clef transition or interior barline stays review-only. Empty rest markers accept XML space, tab, CR and LF. Explicit rest placement is valid MusicXML outside this editor profile. A direction requires a nonempty supported `direction-type`. An offset on a direction changes the written position, while its `sound` attribute specifies whether it also moves the sounding position. The single-timeline profile refuses a direction when its two explicit tempo positions diverge. GPIF MIDI program, port and channel fields require plain scalar content. See [XML whitespace](https://www.w3.org/TR/xml/#sec-common-syn), [rest](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/rest/), [direction](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/direction/) and [offset](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/offset/).

## Native Linux check

Build the release desktop and the worker before running the native check. The command below uses the locally available WebKitGTK 4.1 and a temporary software compositor with physical devices masked.

```sh
cd apps/desktop
src-tauri/linux/local-webkit.sh run npm run tauri build -- --no-bundle
src-tauri/linux/local-webkit.sh run cargo build --manifest-path src-tauri/Cargo.toml --release --locked --offline --features tauri/custom-protocol --example plugin_window_stand_in
src-tauri/linux/local-webkit.sh run src-tauri/linux/headless.sh --software node src-tauri/linux/import-check.mjs
src-tauri/linux/local-webkit.sh run src-tauri/linux/headless.sh --software node src-tauri/linux/click-check.mjs
```

WebDriver selects the original fixture file through the app's file input. The WebView receives real `File` bytes and sends them through native IPC. The test hits painted staff and TAB glyphs, inspects native Rust replies and closes the window during an active GP read with the owned reader suspended. The owned host, guardian, parser and reader must all disappear before compositor teardown. A separate software check exercises the ordinary window-manager close. Completing selection through the standalone GTK chooser, legacy Hyprland and Alt+Tab remain pending. The R1 software equivalents at `e2b47e74f486487173189781e348b0268023f1e5` exercised 16 shell assertions, two lifecycle assertions and ten focus steps using X11 window close and focus control.

R2 passed the same linked MusicXML, MXL and synthetic GP edits through native IPC, and an authored GP tempo stayed review-only. The owned window, guardian, parser and suspended GP reader disappeared in 17 ms after WebDriver closed the window and in 55 ms in the separate window-manager close test. Five native click checks and the software shell, focus and lifecycle controls passed.

## Linux verification

The headless import tests cover B♭ clarinet written C4 → MIDI 58, distinct C♯ and D♭ spelling, a two-staff piano, separate grouped parts, voices, gaps and rests, a one-quarter pickup, exact triplets, tied attacks, repeat ends, noninitial tempo and a named snare. The string and capo controls verify MIDI 66 and 42 at opposite strings, including review of a contradictory source pitch. Invalid structure, missing tuning, fractional alteration, mixed-format archives, conflicting headers and exceeded limits fail without installing a score.

The 100-detail cap keeps the first loss that revoked editing eligibility and the first fatal detail, with their source locations. Rust sets eligibility during parsing or project preparation. A TAB transition following 100 page-layout warnings reports 101 losses, zero fatal issues and one omitted detail. Chrome shows **Review only** and the TAB transition's location, and a direct attempt to accept returns `importNotEditable`. The fractional alteration after 101 page-layout warnings reports 101 losses, one fatal issue and two omitted details. The first loss remains visible when a later fatal error arrives. The layout-only control still offers explicit acceptance.

The focused regressions can be reproduced from the repository root with the locked desktop dependencies installed.

```sh
m=apps/desktop/session/Cargo.toml
cargo test --manifest-path "$m" --locked --offline --test import --test import_voices --test import_gp --bin session-stdio
npm test -- apps/desktop/test/import-gp.test.ts
npm run test:chrome -- apps/desktop/test/import.chrome.ts apps/desktop/test/import-voices.chrome.ts
```

The permanent preview test sends 16 additional clients through the real Vite retention path while the original tab's request is intercepted. Both Guitar and Piano are at revision 1. The delayed start receives `closedSession` without uploading or reaching review. A fresh request on Piano reaches an actionable review at generation 1, and stale scoped and token calls leave that review available. The capped diagnostics test exercises the current score, selection and both history stacks across review and decline. The format controls distinguish XML spaces from NBSP, check the exact positions of a dynamic and sounding tempo, refuse nested GPIF MIDI fields, and find the GP5 tie at bar 1, beat 2 in binary slots 1 and 2. The adapter unit tests remove each required GP5 hook in an isolated Node worker and verify the refusal.

A separate Chrome check opened and closed the additional preview windows, reopened Piano in the original tab and delivered a held request to Rust. The 15-window case retained the host. Both 16-window cases replaced it. All three R2 cases returned `closedSession`, with different document names across the reopen. The stale attempt sent zero chunks, finish calls or status calls and never showed a review. All three fresh Piano selections reached review at generation 1.

| Extra windows | Guitar revision → Piano revision | Delayed Rust request on R1 | Time held on R2 |
|---|---|---|---|
| 15 | 1 → 1 | `closedSession` | 147 ms |
| 16 | 0 → 1 | `staleImport` on the reused session name | 649 ms |
| 16 | 1 → 1 | Admitted, uploaded and offered a review on Piano | 722 ms |

The release preview also passed the 16-window, equal-revision case with the request held for 550 ms.

The R1 desktop gate covers 107 Rust session tests in debug and release and 414 frontend unit tests. The session count includes all 91 tests from the S3 base and counts the guardian's nested subprocess test once. The gate also checks lints, types and the build. Chrome covers 101 tests, including the 84 inherited checks and 17 S3 controls. The held-start controls stop A both before Rust admission and after Rust has issued the token. B reaches review before A is released, and a refused B still retires A before C starts. Separate cases exercise deadline expiry, admission after cancellation, stale geometry and lost acceptance receipt reconciliation. The original XML, MXL and synthetic GP tests continue to compare the same linked note and event through all four MIDI values. The Bar field retains an unsent value on decline and shows the new session's bar on acceptance.

The R2 desktop gate passed 109 distinct Rust session tests in each profile, 416 frontend unit tests and 103 Chrome tests, including 19 import controls. Each focused Rust command in the first runnable example selected one test. Both session binaries built in debug and release, and all seven Linux lifecycle modes passed in each profile. The timeout kept 181 debug and 183 release score reads responsive without changing the open page. Every observed owned process was reaped.

```sh
./scripts/doctor.sh
./scripts/check.sh
cargo test --workspace --locked --offline --release
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items
./scripts/check-desktop.sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --release
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --bins
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --release --bins
python3 apps/desktop/session/tests/import-worker-lifecycle.py debug
python3 apps/desktop/session/tests/import-worker-lifecycle.py release
npm run test:chrome
out=$(mktemp -d)
node tests/renderer-comparison/compare.ts "$out/geometry"
node tests/renderer-comparison/edit.ts "$out/edit"
node apps/desktop/test/cost.ts
```

The R2 root suites passed 918 tests in each profile. The renderer comparison recorded zero wrong targets over 12,048 hits per renderer, including 26/26 riff positions and 4/4 direct hits in the conflict control. Both renderers preserved the same note and event through revisions 1–5 and selected the linked note from staff and TAB. Verovio's minimum measured ink fraction was 0.19 at normal scale and 0.18 in the scaled cases. The comparison preview records an optional `/favicon.ico` 404. With 60 samples per case the median and p95 times from key to drawing were 5.8 and 8.6 ms for eight bars, 12.8 and 19.7 ms for the first 16 bars of the long score, 11.6 and 21.1 ms for its last 16 bars, and 19.8 and 22.8 ms for eight bars beside moving meters.

R2 worker measurements use the actual release guardian and its limited parser. The RSS column is the peak reported by the OS when reaping the job.

| Worker case | Input bytes | Response bytes | Wall time | Peak RSS |
|---|---:|---:|---:|---:|
| Small MusicXML | 1,875 | 1,603 | 8.28 ms | 12.60 MiB |
| MusicXML at the 4 MiB source limit | 4,194,304 | 1,608 | 32.54 ms | 12.60 MiB |
| Small MXL | 1,018 | 1,593 | 6.67 ms | 12.60 MiB |
| MXL at the 32 MiB expansion limit | 33,753 | 1,601 | 22.06 ms | 35.74 MiB |
| Small synthetic GP family | 1,748 | 1,621 | 154.32 ms | 57.32 MiB |

All five measurements produced one reviewable candidate and the owned process groups were gone on return. The standalone Linux worker test uses Python and pidfds to exercise owner loss before spawn, ordinary completion, EOF, cancellation, timeout, same-session interruption and the backstop. Rust tests also inject malformed candidate coordinates and verify a valid import succeeds afterward in the same Host.

During R1 review, the same Rust worker passed timeout, cancellation and stdio shutdown while a GP helper process was deliberately held. The owned processes were reaped, and ordinary score reads stayed responsive with the same page. Review also exercised malformed input all the way through `importAccept`, checked GP source beat positions and added a held-reply regression for receipt recovery.
