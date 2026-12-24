# Desktop editor

The first window of Too Loud. It opens an empty guitar bar, takes notes from the keyboard and shows them as standard notation and TAB. One Rust session holds the music and its history. [What S2 proved and what is missing](../../docs/compatibility/s2-desktop-editor.md) is recorded separately.

Nothing is saved yet. Closing the window or opening another score throws the music away.

## Set up once

You need the [pinned Rust tools](../../rust-toolchain.toml), Node 22.18 or later and a network for the first download. Run this from the root of the repository.

```sh
npm ci
cargo fetch --locked --manifest-path apps/desktop/session/Cargo.toml
cargo fetch --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
```

The native window also needs the web view of the system.

| System | Prerequisite |
|---|---|
| macOS | `xcode-select --install` |
| Arch Linux | `sudo pacman -S webkit2gtk-4.1` |
| Other Linux | The packages in the [Tauri list](https://v2.tauri.app/start/prerequisites/#linux) |
| Arch Linux without administrator rights | `apps/desktop/src-tauri/linux/local-webkit.sh fetch`, see [below](#linux-without-administrator-rights) |

After that, everything here builds and runs without a network and without any account.

## Start it

```sh
cd apps/desktop
npm run tauri dev
```

The same window works in a browser. Then no web view of the system is needed. Run `npm run dev` from the root and open <http://localhost:5173>. The development server starts the real Rust session for the page.

`npm run tauri build -- --no-bundle` in `apps/desktop` makes a program that needs no server. It is `apps/desktop/src-tauri/target/release/too-loud`.

If the window stays blank on X11 with an NVIDIA card, start it with `WEBKIT_DISABLE_DMABUF_RENDERER=1`. The fault is [in the web view](https://v2.tauri.app/develop/debug/linux-graphics/). Wayland does not need this.

## Try this first

The caret waits on string 1 of the TAB, so start typing.

| Keys | What you see |
|---|---|
| `0` | An open E on string 1, on the staff and in the TAB |
| `2` `Enter` | The same note becomes F♯, fret 2 |
| `Alt+↓` | The same F♯ on string 2, fret 7 |
| `Ctrl+Z`, `Ctrl+Y` | Back to string 1, and forward again |
| `2` `3` | Refused: this neck ends at fret 22. Nothing changes. |

On a Mac use `⌥` for `Alt`, `⌘` for `Ctrl` and `⇧⌘Z` for Redo.

## Review an imported score

On Linux, build the desktop session and import worker from the repository root before starting the editor. Use the same profile when running the editor and its worker.

```sh
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --bins
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --release --bins
```

Select **Import score…** and choose [guitar.musicxml](../../tests/fixtures/import/guitar.musicxml) or [guitar.mxl](../../tests/fixtures/import/guitar.mxl). The current score stays available while the worker checks the file. **Decline** keeps the score and its history. **Open imported score** replaces the unsaved score and starts a fresh history. Click the open E on the staff and TAB, enter `2` `Enter`, then use Undo and Redo to move between E and F♯.

Linux uses `/usr/bin/prlimit` for the worker limits. The GP adapter also needs `/usr/bin/node` and the installed alphaTab package in the development checkout. MusicXML and MXL parsing uses Rust. See the [S3 support matrix and checks](../../docs/compatibility/s3-import.md) for what can be edited, reviewed or refused.

## Keys

These keys are provisional. They wait for the opinion of musicians who tried them.

| Where | Keys | Effect |
|---|---|---|
| TAB | `0`–`9` | Enter or change a fret. `0` and `3`–`9` count at once. `1` and `2` wait for a second digit. |
| TAB | `Enter`, `Escape`, `Backspace` | Enter the waiting digit, forget it, or correct it. Undo and Redo forget it too. Another editing or navigation gesture enters it first. |
| TAB | `↑` `↓` | Another string |
| Staff | `A`–`G` | Write the nearest pitch of that name in the key |
| Staff | `↑` `↓`, `Enter` | Pick a line or a space, then write its pitch or give it to the selected note |
| Staff | `Shift+Enter` | Add the pitch to the chord |
| Staff | `Shift+↑` `Shift+↓` | A semitone up or down |
| Both | `←` `→`, `Home` `End` | Another beat, the first or the last one of the bar |
| Both | `Ctrl+←` `Ctrl+→`, `Ctrl+Home` `Ctrl+End` | Another bar, the first or the last one |
| Both | `Ctrl+↑` `Ctrl+↓` | To the staff, to the TAB |
| Both | `Alt+↑` `Alt+↓` | The same pitch on the next string |
| Both | `+` `-` `.` | Longer, shorter, dotted. This sets the next note, or changes the one at the caret. |
| Both | `R`, `Delete` | A rest, or remove the note |
| Window | `Ctrl+=` `Ctrl+-` `Ctrl+0` | Size of the score |

When a string cannot play a pitch, the window lists the strings that can. `↑` `↓` and `Enter` choose, `Escape` leaves everything as it was. Other score gestures wait for your choice. The count includes gestures already queued, even an `Enter` typed before the list appeared. Cancelling restores the previous tone. `Ctrl+Z` closes the list like `Escape`. A click selects a note or an empty place once the drawing is current. Resolve a pending fret first with `Enter` or `Escape`. A click on a stale target cannot direct a later fret edit.

## Check it

| Command, from the root | What it covers | Needs |
|---|---|---|
| `./scripts/check-desktop.sh` | Format, lints and tests of the Rust session, types and lints of the TypeScript, its tests against the real session, and the build | `npm ci` |
| `npm run test:chrome` | The window and the drawings in a real browser | Google Chrome |
| `npm run build && node apps/desktop/test/cost.ts` | Time from a key to the new drawing | Google Chrome |
| `cargo run --release --locked --manifest-path apps/desktop/session/Cargo.toml --example cost` | Time inside of the Rust session | |

[The core checks](../../scripts/check.sh) stay as they were. They need neither Node nor a network.

For a first-bar comparison of both candidates through the editor, run `node tests/renderer-comparison/edit.ts /tmp/too-loud-edit` from the repository root. See the [renderer experiment](../../tests/renderer-comparison/README.md).

The native window has its own checks. Run them in `apps/desktop` after `npm run tauri build -- --no-bundle`. They run on Linux only, on a desktop of their own that no screen shows, and need Hyprland, KWin, bubblewrap and WebKitWebDriver, `wtype` for the focus check and `grim` for pictures.

| Command | What it covers |
|---|---|
| `src-tauri/linux/headless.sh --software node src-tauri/linux/import-check.mjs` | Native file input, reviewed XML/MXL import, linked editing, loss reporting and scoped IPC checks on a private software compositor |
| `src-tauri/linux/headless.sh node src-tauri/linux/webview.mjs 0 2 Enter Alt+Down Ctrl+Z Ctrl+Y` | Types real keys and prints what the window says after each |
| `src-tauri/linux/headless.sh node src-tauri/linux/click-check.mjs` | Clicks where signs stand close together: a dense bar, two numbers on one string, the gap between them beside a number of the next string, a far ledger line, and a refused fret below a dense bar |
| `src-tauri/linux/headless.sh node src-tauri/linux/shell-check.mjs` | What the page may not do, and a clean start and end |
| `src-tauri/linux/headless.sh node src-tauri/linux/lifecycle-check.mjs` | Close with a simulated meter and delayed drawing pending, then verify the reopened score, history and focus |
| `src-tauri/linux/headless.sh node src-tauri/linux/focus-check.mjs` | The keyboard after another native window had it. The script names the extra build. |
| `src-tauri/linux/headless.sh node src-tauri/linux/cost.mjs` | Time from a key to the new drawing |

## Linux without administrator rights

`src-tauri/linux/local-webkit.sh fetch` downloads the web view from the package servers of Arch Linux into `~/.cache`, checks checksums and signatures, and installs nothing. It takes about 40 MB. Put `src-tauri/linux/local-webkit.sh run` before a command to let it find the packages.

```sh
cd apps/desktop
src-tauri/linux/local-webkit.sh fetch
src-tauri/linux/local-webkit.sh run npm run tauri dev
```

`src-tauri/linux/local-webkit.sh remove` deletes them. Prefer the package of the system where you can install it.

## Where things are

| Folder | Content |
|---|---|
| `session` | The open score, its history, and upload, review and acceptance. It uses the project core and knows no window system. |
| `src-tauri` | The native window and the scoped score and import calls. |
| `src/editor` | The caret, the selection and the queue of gestures. It holds no music. |
| `src/session` | The messages between the window and Rust |
| `test` | Tests of the window against the real Rust session |
| [`packages/notation-adapter`](../../packages/notation-adapter/src/contract.ts) | Draws a projection and tells where each note is. Only this package knows the renderer. |
| [`tests/renderer-comparison`](../../tests/renderer-comparison) | The same music drawn by alphaTab and by Verovio |
