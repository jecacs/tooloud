# S3 score import

Local Linux candidate on `s3-score-import`, based on `5d68fd763e88095adb9b48febc77c62952761564`. S3 and the native macOS gate remain open. The editor uses the same Rust project and history for built-in and accepted imported scores.

## First runnable example

From the repository root with the locked desktop dependencies installed, run the focused Rust and Chrome tests.

```sh
m=apps/desktop/session/Cargo.toml
cargo test --manifest-path "$m" --locked --offline --test import xml_and_mxl_one_linked_edit -- --exact
cargo build --manifest-path "$m" --locked --offline --bins
npm run test:chrome -- apps/desktop/test/import.chrome.ts
```

The first two files in [the fixture directory](../../tests/fixtures/import/README.md) encode the same guitar bar. The editor can show the import review while an edited score is open. Decline preserves the prior score, selection and Undo/Redo. After explicit acceptance, the same source note is selectable in standard notation and TAB. Entering fret 2, Undo and Redo produce MIDI 64 → 66 → 64 → 66 with the same note and event IDs. The new session starts with empty history.

## Where the import runs

The page reads a selected `File` in slices and awaits one upload call per chunk. `Host` associates the upload and its review with the document session and revision. A disposable process turns the file into a versioned candidate, and the supervisor builds the validated Rust project off the session lock. Only explicit confirmation of an editable review installs the score. A different upload, edit, Undo, reopen, cancellation or expiry invalidates the prior review. Duplicate acceptance returns its recorded receipt, with a current page if that accepted session is still open.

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
| Linux process limits | 1 GiB address space, 8 CPU seconds, and a 10-second supervisor deadline |
| Upload and review | Five minutes of idle time, measured with a monotonic clock and checked on the next host interaction |

Linux clears the worker environment and uses a private process group. A dedicated guardian invokes trusted `prlimit` before starting the parser. Its input and output pipes carry bounded data. On timeout, cancellation or shutdown the guardian reaps the parser and any adopted Node child. The parent can terminate the owned group if the guardian fails to respond. An unavailable limit setup fails the job. The GP adapter uses a fixed local Node executable and the pinned alphaTab package. Tauri validates decoded chunks after framework deserialization. The limits govern the trusted local application path and parser resource use.

If the preview tab disappears without making a cancellation call, the parser still hits its own deadline. The bounded in-memory upload or review can remain in the idle session until another request or preview cleanup. A stuck start reply can delay the next admission in that page because starts are ordered. The current score remains editable. Acceptance has three bounded reply attempts with the same operation token, then offers **Check import result** while preserving the editing fence.

See the [desktop setup](../../apps/desktop/README.md#review-an-imported-score) and [trust boundaries](../architecture/16-security-boundaries.md#the-page-of-the-desktop-window).

## Format and fixture coverage

| Source | Read and Rust validation | Display and edit | Performance and export |
|---|---|---|---|
| MusicXML 4.0 partwise | Original guitar control keeps exact quarter rests, G-major spelling, standard tuning and octave-down written transposition. | Reviewed and edited in linked staff and TAB. | The score has one potential attack. Audio playback and file export are outside S3. |
| MXL | The same score under a checked single-rootfile container. Stored and deflated members have independent controls. | Same linked edit and history result as MusicXML. | Same potential attack as MusicXML. |
| GP5 | Reads a positive 5.00/5.10 header with the specific pinned GP3–5 reader. Local 5.10 strings, repeat and tuplet controls validated 6, 12 and 8 notes respectively. The notes fixture exceeds its declared bar length. | Valid results stay review-only because binary spelling, dynamics and effects have partial coverage. | Unqualified. |
| GP7 | A local 7.6.0 chord-diagram control validated one bar, zero ordinary notes and a written tempo of 120. The reference notes archive fails descriptor consistency. | The validated control stays review-only. Version-specific editing remains unqualified. | Unqualified. |
| GP8 | The original tempo archive fails descriptor consistency. In a private conforming analysis container, its exact GPIF payload validates 4 bars and 21 notes, with 120 at bar 1 onset and 60 at quarter 2. A separate 8.1.4 source reaches Rust but exceeds its 4/4 bar. | The validated payload stays review-only. Version-specific editing remains unqualified. | Unqualified. |
| GP family, synthetic GPIF | The repository control has a checked `Content/score.gpif` in a `VERSION=7.0` container with no major-version claim. Explicit tempo and dynamics have separate preserving controls. | The unmarked guitar passes linked editing. The marked controls are review-only. | No GP audio or export qualification. |

The archive preflight and pinned GP reader see the same canonical score payload. A ZIP container version alone supplies no GP7 or GP8 attribution. The local research examples are separate from the fixtures distributed in this checkout. See the [fixture provenance](../../tests/fixtures/import/README.md).

MusicXML `time-modification` can preserve exact per-note ratios. Authored tuplet grouping and the concert-score convention are outside the profile. MusicXML, the MXL rootfile index and GPIF require unqualified element names. A full-measure rest must begin at zero and fill its nominal meter. A source forward with an explicit target keeps that voice visible in the candidate even when it contains only gaps. The same candidate rejects a conflicting transposition and keeps a fretted part with an incompatible explicit pitched MIDI program review-only.

## Native Linux check

Build the release desktop and the worker before running the native check. The command below uses the locally available WebKitGTK 4.1 and a temporary software compositor with physical devices masked.

```sh
cd apps/desktop
src-tauri/linux/local-webkit.sh run npm run tauri build -- --no-bundle
src-tauri/linux/local-webkit.sh run src-tauri/linux/headless.sh --software node src-tauri/linux/import-check.mjs
```

WebDriver selects the original fixture file through the app's file input. The WebView receives real `File` bytes and sends them through native IPC. The test hits painted staff and TAB glyphs, inspects native Rust replies and checks shutdown of the owned processes. The standalone GTK chooser opened in a separate check, and completing a selection through that dialog remains pending. The legacy Hyprland and Alt+Tab routes also remain pending. The private software equivalents exercised 16 shell assertions, two lifecycle assertions and ten focus steps using X11 window close and focus control.

## Linux verification

The headless import tests cover B♭ clarinet written C4 → MIDI 58, distinct C♯ and D♭ spelling, a two-staff piano, separate grouped parts, voices, gaps and rests, a one-quarter pickup, exact triplets, tied attacks, repeat ends, noninitial tempo and a named snare. The string and capo controls verify MIDI 66 and 42 at opposite strings, including review of a contradictory source pitch. Invalid structure, missing tuning, fractional alteration, mixed-format archives, conflicting headers and exceeded limits fail without installing a score. A fatal diagnostic after more than 100 warnings remains visible in the aggregate and prevents acceptance.

The desktop gate passed 91 Rust session tests in debug and release and 412 frontend unit tests. The session count includes 52 inherited tests and counts the guardian's nested subprocess test once. The gate also checked lints, types and the build. Chrome passed 96 tests, including the 84 inherited checks and 12 S3 controls. The exact tab-order check in `window.chrome.ts` includes the named Import button and retains every previous tab stop. Chrome controls exercise admitting B while A's completed reply is held, B failing after admission, cancel during file upload, pending input, stale geometry, and a lost acceptance reply after a later Rust edit. Both B cases confirm A's original HTTP review arrives after B is shown.

```sh
./scripts/doctor.sh
./scripts/check.sh
cargo test --workspace --locked --offline --release
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items
./scripts/check-desktop.sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --release
npm run test:chrome
out=$(mktemp -d)
node tests/renderer-comparison/compare.ts "$out/geometry"
node tests/renderer-comparison/edit.ts "$out/edit"
node apps/desktop/test/cost.ts
```

The root suites passed 918 tests in each profile. The renderer comparison recorded 26/26 riff note and position targets per renderer and 4/4 direct edit hits, with zero wrong targets across the ordinary and scaled fixtures. Verovio's minimum measured ink fraction was 0.19 at normal scale and 0.18 in the scaled cases. Its TAB edit trace preserved the same note and event through all five Rust revisions. A comparison startup attempt reported `ERR_NETWORK_CHANGED` and passed on retry. The comparison page's `/favicon.ico` request received a 404 outside the score path. The editor cost command completed 60 samples per case. The native software compositor also runs the existing click checks, with separate software equivalents for the shell, lifecycle and focus assertions.

Representative worker measurements use the actual release guardian and its limited parser. The RSS column is the peak reported by the OS when reaping the job.

| Worker case | Input bytes | Response bytes | Wall time | Peak RSS |
|---|---:|---:|---:|---:|
| Small MusicXML | 1,875 | 1,603 | 8.2 ms | 13.7 MiB |
| MusicXML at the 4 MiB source limit | 4,194,304 | 1,608 | 32.1 ms | 13.7 MiB |
| Small MXL | 1,018 | 1,593 | 6.8 ms | 13.7 MiB |
| MXL at the 32 MiB expansion limit | 33,753 | 1,601 | 12.0 ms | 35.2 MiB |
| Small synthetic GP family | 1,748 | 1,621 | 122.6 ms | 58.8 MiB |

All five measurements produced one reviewable candidate and the owned process groups were gone on return. Adjacent rejection, timeout, malformed response, cancellation and parent shutdown are covered separately in the Rust tests.

Independent review drove the same Rust worker through timeout, cancellation and stdio shutdown while a GP helper process was deliberately held. The owned processes were reaped, and ordinary score reads stayed responsive with the same page. Review also exercised malformed input all the way through `importAccept`, checked GP source beat positions and added a held-reply regression for receipt recovery.
