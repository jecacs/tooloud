# S3 score import

Local Linux candidate on `s3-score-import`. The S3-R1 corrections build on `e69467941b07eac356248e63a2a8de37eaa0066f`, whose parent is the editor correction `5d68fd763e88095adb9b48febc77c62952761564`. S3 and the native macOS gate remain open. The editor uses the same Rust project and history for built-in and accepted imported scores.

## First runnable example

From the repository root with the locked desktop dependencies installed, run the focused Rust and Chrome tests.

```sh
m=apps/desktop/session/Cargo.toml
cargo test --manifest-path "$m" --locked --offline --test import conflicting_capo_keeps_the_edited_host_and_both_history_stacks -- --exact
cargo test --manifest-path "$m" --locked --offline --test import xml_and_mxl_one_linked_edit -- --exact
cargo build --manifest-path "$m" --locked --offline --bins
npm run test:chrome -- apps/desktop/test/import.chrome.ts
```

The first test adds conflicting capo declarations to the existing guitar fixture in memory. Rust refuses explicit acceptance and preserves the edited score, caret event, revision, Undo and Redo. The two files in [the fixture directory](../../tests/fixtures/import/README.md) encode the same guitar bar. After explicit acceptance of either original file, the same source note is selectable in standard notation and TAB. Entering fret 2, Undo and Redo produce MIDI 64 → 66 → 64 → 66 with the same note and event IDs. The new session starts with empty history.

## Where the import runs

The page reads a selected `File` in slices and awaits one upload call per chunk. `Host` associates each selection with the document session, revision and a monotonically increasing decimal generation. A newer selection retires older ones even if the new file fails its name or size check. A scoped cancellation can reach the host before the start arrives. Once admitted, the upload uses its issued token. A disposable process turns the file into a versioned candidate, and the supervisor builds the validated Rust project off the session lock. Only explicit confirmation of an editable review installs the score. Edit, Undo, reopen and expiry also invalidate the review. Duplicate acceptance returns its recorded receipt, with a current page if that accepted session is still open.

The editable profile is limited to one standard-tuned six-string guitar part, capo zero, one staff, voice 1 and octave-down transposition. It requires complete ordinary rhythms the editor can display and edit. Headless results can preserve other tunings, capo, multiple voices, pickups and tuplets. Ties, grace notes, repeat markers, written tempos and dynamics stay review-only because the editor does not draw them. Musical diagnostics and source associations are derived before opening the document. Source strings, names and messages are plain text.

MusicXML uses separate written and sounding pitches. Tuning lines count from the bottom and guitar fingering strings start from the highest string. Capo is relative to the open tuning and applies once. See [staff tuning](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/staff-tuning/), [capo](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/capo/), [string](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/string/) and [transposition](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/transpose/).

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

| Source | Read and Rust validation | Display and edit | Performance and export |
|---|---|---|---|
| MusicXML 4.0 partwise | Original guitar control keeps exact quarter rests, G-major spelling, standard tuning and octave-down written transposition. | Reviewed and edited in linked staff and TAB. | The score has one potential attack. Audio playback and file export are outside S3. |
| MXL | The same score under a checked single-rootfile container. Stored and deflated members have independent controls. | Same linked edit and history result as MusicXML. | Same potential attack as MusicXML. |
| GP5 | Reads a positive 5.00/5.10 header with the specific pinned GP3–5 reader. Local 5.10 strings, repeat and tuplet controls validated 6, 12 and 8 notes respectively. The notes fixture exceeds its declared bar length. Any detected tie refuses the projection with its source bar and beat. | Valid results stay review-only because binary spelling, dynamics and effects have partial coverage. | Unqualified. |
| GP7 | A local 7.6.0 chord-diagram control validated one bar, zero ordinary notes and a written tempo of 120. The reference notes archive fails descriptor consistency. | The validated control stays review-only. Version-specific editing remains unqualified. | Unqualified. |
| GP8 | The original tempo archive fails descriptor consistency. In a private conforming analysis container, its exact GPIF payload validates 4 bars and 21 notes, with 120 at bar 1 onset and 60 at quarter 2. A separate 8.1.4 source reaches Rust but exceeds its 4/4 bar. | The validated payload stays review-only. Version-specific editing remains unqualified. | Unqualified. |
| GP family, synthetic GPIF | The repository control has a checked `Content/score.gpif` in a `VERSION=7.0` container with no major-version claim. Explicit tempo and dynamics have separate preserving controls. Nondefault labels, MIDI programs, banks in a plain single preset and known routing are disclosed when omitted. Multiple presets, effects and other playback state stay outside the editable profile. | The unmarked guitar passes linked editing. Explicit let-ring, tempo and dynamics remain review-only. | No GP audio or export qualification. |

The archive preflight and pinned GP reader see the same canonical score payload. A ZIP container version alone supplies no GP7 or GP8 attribution. The local research examples are separate from the fixtures distributed in this checkout. See the [fixture provenance](../../tests/fixtures/import/README.md).

MusicXML `time-modification` can preserve exact per-note ratios. Authored tuplet grouping and the concert-score convention are outside the profile. MusicXML, the MXL rootfile index and GPIF require unqualified element names. A full-measure rest must begin at zero and fill its nominal meter. A source forward with an explicit target keeps that voice visible in the candidate even when it contains only gaps. The same candidate rejects a conflicting transposition and keeps a fretted part with an incompatible explicit pitched MIDI program review-only.

A fixed capo applies from the initial setup. Equal declarations may repeat. Conflicting declarations and a nonzero first declaration after a note or rest refuse import, including after the cursor returns to the start. A TAB clef transition or interior barline stays review-only. Rest markers accept whitespace. Explicit rest placement is valid MusicXML outside this editor profile. An offset on a direction changes the written position, while its `sound` attribute specifies whether it also moves the sounding position. The single-timeline profile refuses a direction when its two explicit tempo positions diverge. See [rest](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/rest/) and [offset](https://www.w3.org/2021/06/musicxml40/musicxml-reference/elements/offset/).

## Native Linux check

Build the release desktop and the worker before running the native check. The command below uses the locally available WebKitGTK 4.1 and a temporary software compositor with physical devices masked.

```sh
cd apps/desktop
src-tauri/linux/local-webkit.sh run npm run tauri build -- --no-bundle
src-tauri/linux/local-webkit.sh run src-tauri/linux/headless.sh --software node src-tauri/linux/import-check.mjs
```

WebDriver selects the original fixture file through the app's file input. The WebView receives real `File` bytes and sends them through native IPC. The test hits painted staff and TAB glyphs, inspects native Rust replies and closes the window during an active GP read with the owned reader suspended. The owned host, guardian, parser and reader must all disappear before compositor teardown. A separate software check exercises the ordinary window-manager close. Completing selection through the standalone GTK chooser, legacy Hyprland and Alt+Tab remain pending. The private software equivalents exercised 16 shell assertions, two lifecycle assertions and ten focus steps using X11 window close and focus control.

## Linux verification

The headless import tests cover B♭ clarinet written C4 → MIDI 58, distinct C♯ and D♭ spelling, a two-staff piano, separate grouped parts, voices, gaps and rests, a one-quarter pickup, exact triplets, tied attacks, repeat ends, noninitial tempo and a named snare. The string and capo controls verify MIDI 66 and 42 at opposite strings, including review of a contradictory source pitch. Invalid structure, missing tuning, fractional alteration, mixed-format archives, conflicting headers and exceeded limits fail without installing a score. The diagnostic cap keeps the first fatal detail, including its source location when available. The capped alteration control reports 101 losses, one fatal and two omitted details.

The R1 desktop gate covers 107 Rust session tests in debug and release and 414 frontend unit tests. The session count includes all 91 tests from the S3 base and counts the guardian's nested subprocess test once. The gate also checks lints, types and the build. Chrome covers 101 tests, including the 84 inherited checks and 17 S3 controls. The held-start controls stop A both before Rust admission and after Rust has issued the token. B reaches review before A is released, and a refused B still retires A before C starts. Separate cases exercise deadline expiry, admission after cancellation, stale geometry and lost acceptance receipt reconciliation. The original XML, MXL and synthetic GP tests continue to compare the same linked note and event through all four MIDI values. The Bar field retains an unsent value on decline and shows the new session's bar on acceptance.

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

The root suites passed 918 tests in each profile. The renderer comparison recorded zero wrong targets over 12,048 hits per renderer, including 26/26 riff positions. Both renderers preserved the same note and event through revisions 1–5 and passed all four direct edit hits. Verovio's minimum measured ink fraction was 0.19 at normal scale and 0.18 in the scaled cases. The comparison preview records an optional `/favicon.ico` 404. The editor cost command uses 60 samples per case. The native software compositor also runs the existing click checks, with separate software equivalents for the shell, lifecycle and focus assertions.

Representative worker measurements use the actual release guardian and its limited parser. The RSS column is the peak reported by the OS when reaping the job.

| Worker case | Input bytes | Response bytes | Wall time | Peak RSS |
|---|---:|---:|---:|---:|
| Small MusicXML | 1,875 | 1,603 | 7.8 ms | 13.3 MiB |
| MusicXML at the 4 MiB source limit | 4,194,304 | 1,608 | 32.0 ms | 13.3 MiB |
| Small MXL | 1,018 | 1,593 | 8.0 ms | 13.3 MiB |
| MXL at the 32 MiB expansion limit | 33,753 | 1,601 | 33.1 ms | 35.0 MiB |
| Small synthetic GP family | 1,748 | 1,621 | 138.9 ms | 59.8 MiB |

All five measurements produced one reviewable candidate and the owned process groups were gone on return. The standalone Linux worker test uses Python and pidfds to exercise owner loss before spawn, ordinary completion, EOF, cancellation, timeout, same-session interruption and the backstop. Rust tests also inject malformed candidate coordinates and verify a valid import succeeds afterward in the same Host.

Independent review drove the same Rust worker through timeout, cancellation and stdio shutdown while a GP helper process was deliberately held. The owned processes were reaped, and ordinary score reads stayed responsive with the same page. Review also exercised malformed input all the way through `importAccept`, checked GP source beat positions and added a held-reply regression for receipt recovery.
