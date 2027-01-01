# S2 evidence · Desktop editor

23 December 2026, corrected on 24 December · [Specification](../plan/editor.md#s2) · [Checkpoint](../development.md#current-checkpoint) · [How to start it](../../apps/desktop/README.md) · [Desktop diagrams](../architecture/15-desktop-ui.md) · [Notices](../../THIRD-PARTY-NOTICES.md#desktop)

**Historical checkpoint.** This page records the original S2 Linux editor and its review corrections. For current behavior, start at the [development checkpoint](../development.md#current-checkpoint), [score workspace](score-workspace.md) or [desktop guide](../../apps/desktop/README.md). In the original Linux exercise a musician opens a window with an empty guitar bar, types a riff, corrects a pitch on the staff, picks another string for it and takes the last step back. Notation and TAB follow the same note of one Rust session. The review recommended alphaTab 1.9.0 as the renderer. The original [platform results](#results-by-platform) cover Linux and record [five questions](#decisions-for-the-owner) for the owner at that checkpoint. See the [architecture recheck](#architecture-recheck) for the corrections after `080a286`, [crowded signs](#crowded-signs-and-far-ledger-lines) for those after `3670e8e` and [a click between two strings](#a-click-between-two-strings) for those after `592cd57`.

All four pictures show the native window on Linux.

| | |
|---|---|
| ![An empty guitar score with eight bars. The caret stands on string 1 of the TAB, a thin line marks the same beat on the staff.](s2/blank.png) | ![Four notes in bar 1. The third one is marked on the staff and in the TAB, string 2 fret 3.](s2/linked.png) |
| **Blank entry.** The caret waits on string 1. | **Linked selection.** One note, marked in both views. |
| ![A box beside the empty beat lists string 3 fret 2, string 4 fret 7, string 5 fret 12 and string 6 fret 17. A dashed 2 stands on string 3 of the TAB.](s2/choice.png) | ![Bars 246 to 256 of a long score. A chord in bar 256 is selected and has a new note on string 1 fret 7.](s2/late.png) |
| **Choice of fingering.** Written A4 does not fit on string 1. | **The end of 256 bars,** after an edit in the last one. |

## Revision and environment

| Field | Value |
|---|---|
| Base | `d1503f0eb6845318e3a539d574eb4087d2d56269` on `main`, 916 tests in each profile |
| Work | Local branch `s2-first-bar`, not published |
| Machine | AMD Ryzen 9 5950X, 31 GB of memory, NVIDIA graphics, CachyOS with Linux 7.3.9, x86_64, Wayland |
| Tools | Rust 1.100.1, Node 26.15.0, npm 12.2.3 |
| Native window | Tauri 2.13.1 with WebKitGTK 2.54.5 |
| Browser | Google Chrome 159.0.8154.112 |
| In the window | alphaTab 1.9.0, React 19.3.1, TypeScript 7.1.2, Vite 8.4.5 |
| Compared | Verovio 6.5.0 |

Package versions are pinned in the lockfiles. The operating system, WebView and browser versions identify the test environment. The Rust core still builds without any package from outside.

## What was built

| Part | Responsibility |
|---|---|
| [`apps/desktop/session`](../../apps/desktop/session/src/lib.rs) | One open score behind three calls. It owns the `CommandService`, hands out names for identities and projects a run of bars. |
| [`apps/desktop/src`](../../apps/desktop/src/editor/editor.ts) | The window: caret, selection, keys, messages beside the music, and a queue that runs one gesture after the other. |
| [`packages/notation-adapter`](../../packages/notation-adapter/src/contract.ts) | Draws a projection, tells where each note, column and line is, and keeps late drawings off the page. |
| [`apps/desktop/src-tauri`](../../apps/desktop/src-tauri/src/lib.rs) | The native window. It passes on the three calls and [nothing else](../architecture/16-security-boundaries.md#the-page-of-the-desktop-window). |
| [`tests/renderer-comparison`](../../tests/renderer-comparison) | The same scores drawn by alphaTab and Verovio through the same interface. |

The core changed in one place: two functions that it used inside are public now. The editor needs them to offer strings for a note that does not exist yet and to know the pitch of each line and space. [Two tests](../../crates/project-core/tests/linked_projections.rs) hold their values.

Identities of the core have 128 bits and revisions 64. The window sees neither as a number. The session hands out a name such as `s1n1` for each identity and forgets all names when another score opens. Revisions travel as decimal text, onsets as exact fractions such as `7/2`. A session belongs to one project, so its name stands for both.

## The first note, step by step

The keys were typed into the real window without a click in between. `s1n1` and `s1e1` are the names of the note and its event.

| Keys | Revision | Written | Sounding | MIDI | String / fret | Note, event |
|---|---:|---|---|---:|---|---|
| (empty bar) | 0 | | | | | |
| `0` | 1 | E5 | E4 | 64 | 1 / 0 | `s1n1`, `s1e1` |
| `2` `Enter` | 2 | F♯5 | F♯4 | 66 | 1 / 2 | the same |
| `Alt+↓` | 3 | F♯5 | F♯4 | 66 | 2 / 7 | the same |
| `Ctrl+Z` | 4 | F♯5 | F♯4 | 66 | 1 / 2 | the same |
| `Ctrl+Y` | 5 | F♯5 | F♯4 | 66 | 2 / 7 | the same |
| `2` `3` | 5 | F♯5 | F♯4 | 66 | 2 / 7 | the same. "There is no fret 23. The highest fret is 22." |

The note keeps its onset 0, its length of one quarter and one potential attack. Both views mark it after every step.

## Acceptance cases

Most Rust tests were written from the assignment, apart from the code of the session. Expected values are literals. Almost all of them run through the calls that the window uses.

| Case | Where it is checked |
|---|---|
| **A.** One note through a fret, a string, Undo and Redo | [Session](../../apps/desktop/session/tests/acceptance.rs) `one_note_keeps_its_names_…` and [attack](../../apps/desktop/session/src/lib.rs) `the_note_of_the_first_walkthrough_…`, [typed keys](../../apps/desktop/test/typing.test.ts), [Chrome](../../apps/desktop/test/window.chrome.ts), native window |
| **A.** A move to another string keeps the spelling | `a_move_to_another_string_keeps_the_spelling`, with a G♭ that the key would write as F♯ |
| **B1.** Staff and TAB enter the same music, and the same spelling again changes nothing | `the_staff_and_the_tab_enter_the_same_music`, `confirming_the_same_spelling_leaves_the_history_alone` |
| **B2.** Written D5 offers 2/3, 3/7, 4/12, 5/17 and 6/22, cancel or choose | `a_pitch_that_its_string_cannot_play_…`, typed keys, a click in Chrome, native window |
| **B3.** A rest, a chord of two notes, an empty beat, each tone selected in both views | `a_rest_is_an_event_a_chord_is_one_event_…`, clicks in Chrome at three pixel densities |
| **B4.** A short riff with the keyboard alone, frets 2 and 12, one Undo for two digits | Typed keys and Chrome. No clock is involved: `1` and `2` wait until the next key. |
| **B5.** Fret 23, a quarter at 7/2, an overlap, a bad command after a good one | `invalid_music_is_refused_without_a_trace`, `an_invalid_edit_takes_the_valid_ones_…`, typed keys for the message and the caret |
| **B5.** Two notes on one string are a finding, not an error | `two_notes_on_one_string_are_reported_and_kept`, typed keys |
| **C.** Clicks on staff and TAB after an edit, a resize, a zoom, a scroll, Undo and Redo | Chrome, with places read from the painted signs and not from our own geometry |
| **C.** Late answers of Rust | [Answers](../../apps/desktop/test/answers.test.ts) that are lost, slow, repeated or older |
| **C.** Piano, drums and B♭ clarinet, written C4 gives MIDI 58 once, no TAB | `a_piano_has_two_staves_and_no_tab`, `drums_have_names_…`, typed keys, Chrome |

## Results that arrive late

[Layouts](../../packages/notation-adapter/test/stage.test.ts) finish in an order that the test decides. In each case the page kept the picture and the bounds of the same, newest layout.

- Layout 1 of revision 8 finishes after layout 2 of revision 8, and also before it.
- Revision 8 finishes after revision 9 is visible, or is asked for after it.
- A score is closed and another one opened that starts again at the same or a lower revision. Then the old layout finishes, or the closed session asks for one more.
- The view is gone before its layout finishes.
- A layout fails. The last good drawing stays, and the failure is shown if nothing newer replaced it.

The window itself also runs with a renderer that waits for the test. Until the newest drawing is there, the marks stay with the old one and a click does nothing.

The [answers of Rust](../../apps/desktop/test/answers.test.ts) are tested against the real session. A lost answer is asked for again under the same operation number, and the note is there once. Keys typed during a slow answer wait and act on its result. An old receipt after Undo brings nothing back. An answer with an older revision never replaces a newer one, also where both are the same number for JavaScript. If somebody else changed the score, the window shows the new score and asks the musician before it repeats the action.

If no answer comes after three attempts, the window asks too. Keys typed meanwhile wait for the decision and then act in their order. If the musician gives up a move or the opening of a score, the keys typed after it are dropped, because they meant another place. A click during a slow answer finds its place by name in the newer score.

## The two renderers

The table below records the original comparison at `080a286`. The [recheck](#architecture-recheck) updates its interaction, request and print evidence, and the [corrections of 24 December](#crowded-signs-and-far-ledger-lines) its row about two notes on one string. alphaTab 1.9.0 and Verovio 6.5.0 drew the same scores through the same interface in headless Chrome. Each drawing was checked against its score. The [full comparison](../../tests/renderer-comparison/README.md) has the method, all scores and what was not checked.

| Point | alphaTab 1.9.0 | Verovio 6.5.0 |
|---|---|---|
| Notes, accidentals and rests of all scores | Right | Right |
| Blank bars and empty time | Right, with a workaround | Right |
| Clicks in 16 bars: notes, places, columns | 168, 168 and 164, all right | The same |
| Two notes on one string | Unreadable in the TAB, 3 of 4 clicks right | Unreadable in the TAB, 4 of 4 |
| Start to the first layout | 105 ms | 471 ms |
| 16 of 256 bars, layout and paint proxy | 3.2 and 6.1 ms | 24.6 and 11.8 ms |
| All 256 bars, layout and paint proxy | 38 and 80 ms | 370 and 185 ms |
| Script with gzip | 308 kB and a font of 313 kB | 3.55 MB with its fonts |
| Print of 256 bars on A4 | 11 pages | 13 pages |
| Keyboard and screen reader | Nothing in the drawing. The editor supplies the keyboard and accessible text. | The same |
| Requests to other hosts | None | None |
| Rules of notation that our code must add | None. Its model is overridden so that the spelling of Rust stays. | Beams, visible accidentals, places of drums, octaves of clefs |
| Terms | MPL-2.0 with a credit in the score | LGPL-3.0, no credit in the score |

Times are medians on a machine that also did other work. The paint proxy ends with the task after the frame and leaves out raster threads.

**Recommendation for development.** Keep alphaTab 1.9.0 behind the adapter. The [renderer proposal](../adr/0008-editor-renderer.md) describes the corrected mapping and open limitations. Speed alone does not decide this, since 36 ms may be fast enough too. What counts more is that Verovio would need rules of notation from us. The price is a credit that must stay visible and an adapter that depends on the inside of alphaTab. The version stays pinned, and an update must pass the comparison and the drawing checks.

## Results by platform

These observations describe the submission at `080a286`. The [architecture recheck](#architecture-recheck) records the changes and remaining limits.

| Check | Chrome 159 on Linux | Native window on Linux | macOS on Apple Silicon |
|---|---|---|---|
| First keys, refused fret | Passes with simulated keys | Passes with keys from the compositor | **Not run** |
| Clicks after edits, resize, zoom and scroll | Pass at 1, 1.5 and 2 pixels per point | One scale only, single clicks | **Not run** |
| Another window takes the keyboard and gives it back | Not a browser question | Passes with a **stand-in** window, by closing it and by Alt+Tab | **Not run** |
| Real plug-in window | Not possible | **Not run**, there is no plug-in host yet | **Not run** |
| Meters and a waveform during entry | Pass, **simulated** | Pass, **simulated**: 1,277 frames during 240 keys | **Not run** |
| Start, close, start again | Sessions with late layouts, in tests | Pass, no process left. About 570 ms to a usable caret, timed once by hand in ten starts | **Not run** |
| What the page may not do | Not a browser question | Pass: commands, scripts, styles, images, requests and other addresses are refused | **Not run** |
| No network | Pass | Pass | **Not run** |

The native runs used a headless desktop with a real compositor on Wayland, so nobody watched a screen there. Twice the window also opened on the real desktop. It drew correctly.

The window stays blank on X11 with this NVIDIA driver, 620.85.02, and WebKitGTK 2.54.5. The small browser of WebKitGTK itself fails in the same way. `WEBKIT_DISABLE_DMABUF_RENDERER=1` cures it. Xorg without Wayland and other graphics cards were not tried.

**First step on a Mac:** `xcode-select --install`, then `npm ci` in the root and `npm run tauri dev` in `apps/desktop`. Type the [first keys](../../apps/desktop/README.md#try-this-first). Then look at these points:

1. `⌘Z` and `⇧⌘Z` take exactly one step. The Edit menu that Tauri adds may take these keys or act twice.
2. `⌘↑`, `⌥↓` and `⌘←` reach the score.
3. Clicks hit the right note on a Retina display.
4. Another window takes the focus and gives it back.
5. `⌘W` and `⌘Q` end the program, and it starts again.

Also missing on Linux: the time to a real screen, other scales and keyboard layouts in the native window, AMD and Intel graphics, and other distributions.

## What it costs

The following tables are the original measurements at `080a286`. One digit changes the fret of a note. Times are minimum, median, 95th percentile and maximum. Release builds, window of 1360 by 820 points, scale 1.

**Inside of the Rust session**, 1,000 samples, microseconds:

| | min | median | p95 | max |
|---|---:|---:|---:|---:|
| Project 8 bars | 69 | 71 | 79 | 293 |
| Change a fret and project 8 bars | 82 | 85 | 94 | 664 |
| Project bars 1–16 of 256 | 562 | 576 | 688 | 1,208 |
| Change a fret and project bars 1–16 | 1,026 | 1,104 | 1,240 | 3,085 |
| Project bars 241–256 | 569 | 581 | 716 | 1,125 |
| Change a fret and project bars 241–256 | 1,045 | 1,063 | 1,221 | 2,558 |

**From the key to the new drawing in the page**, milliseconds. Chrome has 60 samples and talks to Rust through the development bridge. The native window has 240 and a clock with steps of 1 ms.

| | Chrome: min | median | p95 | max | Native: min | median | p95 | max |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 8 bars | 3.7 | 4.5 | 9.2 | 15.7 | 3 | 4 | 7 | 18 |
| Bars 1–16 of 256 | 8.1 | 9.5 | 15.1 | 20.0 | 8 | 10 | 15 | 36 |
| Bars 241–256 of 256 | 8.0 | 9.0 | 14.3 | 16.1 | 8 | 10 | 16 | 39 |
| 8 bars beside simulated meters | 17.7 | 19.1 | 21.5 | 25.0 | 3 | 4 | 7 | 13 |

**From the key to the task after its frame**, the stand-in for paint, milliseconds:

| | Chrome: min | median | p95 | max | Native: min | median | p95 | max |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 8 bars | 14.4 | 16.5 | 17.1 | 19.8 | 5 | 11 | 18 | 23 |
| Bars 1–16 of 256 | 16.6 | 18.1 | 21.7 | 26.3 | 16 | 19 | 27 | 48 |
| Bars 241–256 of 256 | 17.4 | 17.9 | 20.6 | 28.0 | 16 | 19 | 26 | 51 |
| 8 bars beside simulated meters | 31.6 | 33.2 | 33.6 | 34.1 | 5 | 11 | 18 | 20 |

Neither number is the time to a lit screen, since both ran without one. Beside moving meters Chrome shows the note about one frame later, the native window does not. Layout alone is in the [comparison](#the-two-renderers): 3.2 ms for 16 bars. Other work ran on the machine, and the medians of repeated runs agreed within about 1 ms.

## What failed on the way

| What went wrong | What holds it now |
|---|---|
| A mistake in the request for the next page was noticed only after the edit. The window heard an error although the score had changed. | Rust reads the whole call first. `an_error_answer_has_no_effect` |
| A refused chord tone offered strings that the chord already uses. The first repair covered new tones and missed changed ones. | `a_chord_offers_only_the_strings_that_it_leaves_free`, `a_changed_note_of_a_chord_is_offered_only_free_strings` |
| When no answer came and the musician typed on, the note was gone without a word. Keys typed during a choice of strings were dropped, and an `Enter` typed before the list was visible chose from it. | A question stops the queue, and only a later key answers it. [Answers](../../apps/desktop/test/answers.test.ts), [typed keys](../../apps/desktop/test/typing.test.ts) |
| A click during a slow answer was dropped, and the next key changed the note at the old place. | The names in the click find the place in the newer score. `a click that waits for a choice still finds its place, …` |
| `Ctrl+Z` during a choice of strings waited and then removed the note that was chosen. | It closes the list. Chrome |
| After a score did not open, the list showed its name beside the old score. | The list shows the score that is open. Chrome |
| Undo and Redo first entered a waiting digit, which ended Redo. | They forget the digit. `undo takes back a waiting digit, and redo survives it` |
| A click on a note far above or below the staff found the nearest lines instead of the note. | The note under the pointer comes first. Clicks in Chrome at three pixel densities |
| A click for a new low note on the staff landed in the TAB. | The room above string 1 belongs to the ledger lines. [Hit tests](../../packages/notation-adapter/test/hit.test.ts), with the limit [below](#boundaries) |
| alphaTab reported colliding heads and the frets of a chord beside the place where it paints them. | [Drawing checks](../../packages/notation-adapter/test/drawing.chrome.ts) compare every box with the painted sign. |
| alphaTab left its credit out of a window of eight bars, although the score has 256. | The adapter tells it how long the score is. |
| A staff without voices crashed the drawing. | It draws blank bars. |
| In the native window the list of scores was unreadable, and the context menu offered to reload the page, which throws the music away. | Own colors for the list. The menu is off in the built program. |
| A click beside the controls, or on the button for later bars, took the keyboard away from the score. | Clicks in Chrome on every part of the window |
| A click on the other staff of a piano landed at the start of the beat instead of the place under the pointer. | A click in Chrome on the empty left hand |
| A script in the page could lead the native window to another address. The music was gone, and the address could carry data away. | The program refuses every address except its own. The shell check tries five. |
| Shortcuts did not work on a Cyrillic keyboard layout. | [Key tests](../../apps/desktop/test/keys.test.ts) |
| The built window carried no license texts. | The build writes them beside the window. |

## Boundaries

These limits describe the original S2 builds used for the evidence above.

- Nothing is saved. The scores are built in: an empty guitar score, a riff of 256 bars, a piano, a drum kit and a clarinet.
- The window edits the first voice of a staff. It draws a second voice but offers no way to enter it.
- Ties, grace notes, dynamics, repeats and tempo marks of the core are neither drawn nor entered here. No built-in score has them.
- Accidentals beyond the key are entered with `Shift+↑` and `Shift+↓`. There is no command for courtesy accidentals.
- A script in the page could still load the window anew, and that empties the score. Nothing in the page does so.
- A refusal stands beside the caret. If the next key was typed before the refusal appeared, the caret has moved on, and the message stands there.
- No key leads to the other staff of a piano. A click does.
- The keys, the movement of the caret and the way two digits are entered are provisional.
- A window of a long score shows 16 bars. Buttons at both ends lead on.
- Bars near the ends of a window can be wider or narrower than in a drawing of the whole score, because the systems break elsewhere. Notes, order and heights are the same.
- Empty time can be shorter than a drawing tick. The adapter reserves a visible position for it. A remainder too small for the projection’s tuplet fields uses a 128th-note display placeholder. The session keeps the exact gap endpoints. These spacers have no project identity.
- The numbers of notes that share a string stand side by side in the TAB. The arrow keys reach only the first of them there. A click or the staff reaches each. More on this is under [limits](#limits-of-these-corrections).
- A rest that fills the bar stands at the start of the bar when another staff has shorter notes.
- Every edit lays out the visible window again, on the main thread.
- alphaTab reports some places wrongly, among them colliding heads of two voices. The adapter corrects them from the drawing, so a new version of alphaTab must pass the [drawing checks](../../packages/notation-adapter/test/drawing.chrome.ts) again.

## Decisions for the owner

| Decision | Recommendation | What it changes |
|---|---|---|
| **D-03**, the credit of alphaTab | Keep "♪ alphaTab.net" as it is while Too Loud is developed. Before the first release, ask the maintainers in writing which credit they accept in a finished product. | Without an agreement the credit stays in every score of more than ten bars. If that is unacceptable, Verovio is the alternative, with the costs in the [comparison](#the-two-renderers). |
| **D-04**, the renderer | Take alphaTab 1.9.0 and stay on it. | Closes the comparison. The adapter keeps a later change in one package. |
| **D-11**, a Mac | Name an Apple Silicon machine and run the [first keys](../../apps/desktop/README.md#try-this-first) there. | Native WebView qualification remains open until the Mac checks are recorded |
| **Keys and gestures** | Play with the editor for an evening and say what is in the way. The [table of keys](../../apps/desktop/README.md#keys) is a proposal. | Confirmed keys go to [S4](../plan/editor.md#s4). |
| **Desktop identifier** | Confirm `app.tooloud.studio`, which the build uses now. It is the name that the [handoff](../../LIBRECOMPOSE_START_EN.md#naming-and-migration) proposes. | It is hard to change once somebody has installed the program. |

## Run it again

A clean checkout with the [pinned Rust tools](../../rust-toolchain.toml), Node 22.18 or later and Google Chrome can run everything except the native window. That one also needs the [web view of the system](../../apps/desktop/README.md#set-up-once). Only the first two lines need a network.

```sh
npm ci
cargo fetch --locked --manifest-path apps/desktop/session/Cargo.toml

./scripts/check-desktop.sh
npm run test:chrome
node tests/renderer-comparison/compare.ts /tmp/renderer-comparison
node tests/renderer-comparison/edit.ts /tmp/renderer-edit
npm run build && node apps/desktop/test/cost.ts
cargo run --release --locked --manifest-path apps/desktop/session/Cargo.toml --example cost
```

The [README of the desktop](../../apps/desktop/README.md#check-it) lists the checks of the native window. The gates of the core stay as they were.

```sh
./scripts/doctor.sh
./scripts/check.sh
cargo test --workspace --locked --offline --release
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --offline --document-private-items
git diff --check
```

## Independent review

Two reviewers who had not written the code read the work at `9a157ea`, ran it and planted faults in it. One took the music and the Rust session, the other the drawing, the window and this page. Both are AI agents of the same session as the author. The [subsequent review](#architecture-recheck) starts from the submitted commit.

Both answered "accept with fixes". The fixes were rechecked until both accepted them at `c1d1699`.

| Finding | Result |
|---|---|
| A note without an answer was lost when the musician typed on | Fixed. An open question stops the queue. |
| Keys typed during a choice of strings were dropped, or chose blindly | Fixed. They wait, and the window counts them. |
| The first fixes dropped clicks during a slow answer, and later keys changed another note | Fixed in two steps. The exact place is taken when the click happens. |
| A chord offered strings that it already uses, when one of its notes changed | Fixed in Rust |
| Undo and Redo entered a waiting digit first, which ended Redo | Fixed |
| The buttons for more bars took the keyboard | Fixed |
| The native window could be led to another address | Fixed. A reload is a stated [limit](#boundaries). |
| Tests did not notice late drawings, resizing, wrong flags, meters, clefs and several broken keys | Tests added. The planted faults behind them are caught. |
| The close call had no caller | Removed |

After that both named small remarks: an Undo typed before a list of strings appears could reach an earlier note, waiting keys were invisible, and a failure message stayed after a successful start. They are fixed with tests. Those reviewers stopped at `c1d1699`. The architecture recheck includes the final eight-file change. Some planted faults still pass, for example the number of repeated calls and where the window of a long score begins. None of those changes the music.

## Architecture recheck

**Local corrections after `080a286`.** The session and input corrections are in `5c26cd8`, the geometry and interaction checks in `a54d255`. The corrected Linux candidate passes the unchanged 918 core tests per profile, 52 Rust session tests in both profiles, 204 frontend tests and 45 Chrome tests. These totals count separate suites. S2 remains open.

The submitted branch at `080a286` passed 918 core tests per profile, 46 Rust session tests, 175 frontend tests and 39 Chrome tests. These totals describe the starting point. Additional checks reproduced the following defects.

| Reproduction | Correct behavior and evidence |
|---|---|
| In G major type `1 Enter`, switch to the staff and press Enter without moving. | The note stays F natural, written F5 and sounding F4, MIDI 65. One Undo removes the original note. The status text and pitch command use the same spelling. See [typing tests](../../apps/desktop/test/typing.test.ts). |
| Cancel a string choice in a chord, or change one of two notes using the same string. | Restore the selected tone by ID and edit that tone. The physical conflict still has a diagnostic and overprinted fret numbers. |
| An old click arrives during reopen, a selected note disappears, or a request for a different bar returns an old page. | Dependent input cannot land on the wrong note. A fresh explicit click establishes its own target. See [queue tests](../../apps/desktop/test/queue.test.ts). |
| The reply to a change is lost while an Undo waits and another edit advances the revision. | The session reports the last operation that advanced the revision. A different operation cannot stand in for the missing edit. A historical Undo or Redo receipt preserves the requested viewport on a newer page. |
| A written chord tone replaces a deleted one in the same batch. | Choices reflect the strings occupied after the preceding commands. Rust still commits the whole request once. |
| A note starts at `1/1000` of a quarter. | The preceding gap remains addressable, including its start at zero. Grid division uses widened products. See [session regressions](../../apps/desktop/session/tests/acceptance.rs). |
| A delayed layout lets a digit or string choice appear on earlier music. | A digit follows its own drawing. While a layout is pending, the choice remains visible and actionable with the current bar and beat. It attaches to its own geometry when that drawing arrives. Old clicks stay disabled through pending resize, zoom or reopen. See the [controlled browser checks](../../apps/desktop/test/layout.chrome.ts). |
| Click written E3 in a blank bar or target an empty 32nd-note position at 200% zoom. | The first lands on the staff. In a dense bar the next cell cannot claim the previous center. See [hit tests](../../packages/notation-adapter/test/hit.test.ts). |
| Change a bar near each end of 256 bars. | The [window tests](../../packages/notation-adapter/test/window.test.ts) compare each edited 16-bar view against a fresh edited 256-bar layout, including painted signs and insertion positions. Different line breaks can move absolute coordinates. |

A lost reply can also arrive as an old receipt paired with a newer page. Replacing the original note at the same onset and fret cannot redirect waiting input to the replacement. Both retry and cancellation followed by refresh have regressions. Independent review also found that the first layout fix hid an unanswered question and that dividing large rational coordinates before reducing the quotient could skip grid stops. The recheck covers a visible pending question, intentional choice of another string, and the empty positions through `3/2` after a note starting at `400000000000000001/1000000000000000007`.

The [interactive comparison](../../tests/renderer-comparison/edit.ts) drove both candidates through the real Rust session in headless Chrome on Linux. Both preserved the same note and event through revisions 1–5 and through selection on the painted staff and TAB. The [updated comparison](../../tests/renderer-comparison/README.md#editor-recheck) records pagination, timing and local requests. See [ADR 0008](../adr/0008-editor-renderer.md) for what this establishes.

The [Linux lifecycle test](../../apps/desktop/src-tauri/linux/lifecycle-check.mjs) closes the editor while a simulated meter and deferred drawing callback are pending in the WebView, checks that the processes exit, then reopens a blank score with working input. The [Stage tests](../../packages/notation-adapter/test/stage.test.ts) separately check disposal. Native focus used a stand-in. The browser and Linux timing probes now verify the target bar before collecting samples. The browser shortcut driver chooses the platform modifier. The release build passed the native guitar walkthrough, the F-natural confirmation, two-digit entry and Undo, editing in bar 256, window restart, page capability checks and focus return from a stand-in. Native Apple Silicon interaction, actual plug-in focus and time to the physical display remain unverified.

**Limits of the evidence.** The renderer can still compress an unusually dense bar at large zoom and warn about overlap. The dense test verifies the 16 empty hit centers under test at 200%. It does not establish that all dense chords are legible. The renderer comparison counts the two simultaneous numbers on one physical string separately, even though their ink overlaps. The status text and diagnostic remain important in that case. The [corrections of 24 December](#crowded-signs-and-far-ledger-lines) lift both limits.

### Verification of the corrected editor

Two independent reviewers rechecked the session and queue, and the drawing and test harness. The second pass covered replacement notes after a lost reply, queued Undo after refusal, exact grid division and the visibility of an unanswered fingering choice. The native Linux run also checked `0 Ctrl+Up d Escape d Down Enter Ctrl+Z Ctrl+Y`. The first D5 request offered all five fingerings. Escape kept E5 at 1/0. Choosing 3/7, Undo and Redo preserved the linked selection.

The native [timing check](../../apps/desktop/src-tauri/linux/cost.mjs) on the corrected build verifies the target bar and viewport before sampling. The same Linux setup, 240 samples per row, 1360 × 820 at scale 1, produced the following times in milliseconds. The frame proxy includes the drawing time. Neither column measures time to the display.

| Window | Key to drawing, median / p95 | Key to frame proxy, median / p95 |
|---|---:|---:|
| Eight bars | 4 / 8 | 10 / 18 |
| Bars 1–16 | 10 / 14 | 19 / 25 |
| Bars 241–256 | 10 / 14 | 19 / 25 |
| Eight bars with simulated meters | 4 / 7 | 11 / 19 |

## Crowded signs and far ledger lines

**24 December 2026 · Local corrections after `3670e8e`.** The architecture review of `3670e8e` found three places where the drawing and the pointer disagreed. Its review of the first correction found a fourth. All four are corrected on this branch. An [independent review](#what-the-independent-review-found) found more. The seven faults in its table are corrected too, and the smaller ones that stay are among the [limits](#limits-of-these-corrections). Rust, the commands, the history, the dependencies and the musical rules are the same as at `3670e8e`.

The pictures show Chrome on Linux after the same keys and clicks.

| Before | After |
|---|---|
| ![Sixteen notes at fret 12 run into each other. The first one has become a 7.](s2/dense-before.png) | ![The same bar with room between its numbers. A 7 stands between the first two.](s2/dense-after.png) |
| **A dense bar at 200%.** A click on the empty 32nd after the first note, then `7`. The numbers covered the gap, so the 7 replaced a fret 12. | The bar is wider than the window and scrolls inside of the score. The 7 is a note of its own. |
| ![A 5 and a 0 lie on top of each other on string 2.](s2/string-before.png) | ![The 5 and the 0 stand side by side on string 2. The 0 is selected.](s2/string-after.png) |
| **Two notes on one string.** A click on the 0 selected the 5. | Each number can be read and picked. The finding stays. |
| ![A high note in bar 8. The caret stands in bar 5 above it.](s2/high-before.png) | ![The caret stands beside the high note, at the same height.](s2/high-after.png) |
| **Far ledger lines.** A click beside a written D7, at its height, went to the TAB of the line above. | The click stands at D7 in the bar of the note. |
| ![The end of bar 2 with a message. Its clefs are out of sight.](s2/message-before.png) | ![All of bar 2 with the same message.](s2/message-after.png) |
| **A refused fret in bar 2, below a dense bar 1.** The message moved the sheet to the side, and it stayed there. Seen at `eb4d8c9`. | Nothing moves. |

| Case | Cause | Correction | Commit |
|---|---|---|---|
| Dense bar | alphaTab fits every line of the page into the page, even one bar that needs more. In the narrow window of the first probe it lacked 1,152 pixels. | Such a bar gets the least width in which none of its signs covers another. Line breaks, other bars and the zoom stay as they were. The sheet follows the caret, and the clef comes back with the first beat. | `eb4d8c9` |
| Two notes on one string | alphaTab prints every number of a beat at the middle of its string. | The numbers form a row around the beat, in the order in which Rust lists the notes. Each has its own box, and selection, warning and caret follow it. A click between them means the nearer one, and so does a click beside them in the room of the same beat. | `ad5729a` |
| Far ledger lines | A height belonged to the nearest staff or TAB, at most five gaps away. A written D7 lies six gaps above its staff and closer to the TAB of the line above. | A staff reaches as far as the notes that are drawn on it in the same line of the page. The strings keep their own room. A click beyond the last playable pitch takes the last playable place. | `73ca68d` |
| Message below a dense bar | The room for a message was the width of the whole drawing, so it began too far to the right, and the browser scrolled to show it. | The room is the window, or the bar of the message if that is wider. | `526e543` |

The same rule about ledger lines corrected a piano. Low notes of the right hand and high notes of the left one were given to the other hand, because its lines were closer.

### The three probes

The review came with three programs that fail on the old code. They are not in this repository and were not changed. Their cases are in the tests below.

| Probe | Before | After |
|---|---|---|
| First gap of the dense bar in Chrome, at fret 0 and at fret 12 | Fret 0 right. At fret 12 the click selected the note before the gap. | Both right |
| 16 gaps on string 1, frets 0 and 12, 641 and 656 points wide | None of 16 found, four times. All found on string 3. | All found on both strings |
| Two notes on one string, 4 targets | 3 right | 4 right |
| Height beside written D7 | No staff | Place 20 of its own staff |
| Horizontal scroll before, during and after the message, below a dense bar 1 | 7, 213, 213 at `eb4d8c9` | 0, 0, 0 |
| The same below an empty bar 1 | 0, 0, 0 | 0, 0, 0 |

### What the independent review found

Two reviewers who had not written the corrections checked them at `323766e`, one the drawing and the pointer, the other the window, the tests and this page. Both found the four corrections right, and these faults beside them. They checked the later commits as well and accepted the result, the drawing at `374bd14` and the window at `02772e8`. The drawing has not changed since.

| Fault | Since | Correction | Commit |
|---|---|---|---|
| alphaTab's credit went out of sight above a dense bar 1 of a long score. alphaTab ends it at the last bar line of the first line, and that line now reached out of the window. | `eb4d8c9` | alphaTab still finds the place, but inside of the window. The credit stands where it stands without a dense bar. | `60411db` |
| A jump from the far end of a dense bar into a later bar of another line left the clef and the beginning of that line outside. | `eb4d8c9` | A line that fits shows from its clef. | `d4f5c17` |
| In a bar wider than the window the finding stayed behind the edge when the caret went from one conflict to the next. The editor scrolled to a message only when its words changed. | `eb4d8c9` | The line, the caret and the message come into sight whenever one of them changes. | `ccfb9e5`, `af772a3` |
| The list of ways to play a pitch reached below the window. It begins with the same words as the refusal before it. | Before `3670e8e` | The same rule. In a window too low for all of them a question goes first, and the caret comes back after the answer. | `ccfb9e5`, `af772a3` |
| With a step of a 32nd, the last place of an empty beat lay under the next fret number of two digits. A click on the caret there chose the next note. | Before `3670e8e` | The places of an empty beat share the room before the next note. | `d589054` |
| In Chrome a wheel that went past the clef, and then a click, led back in the history of the browser. The score was lost, because it is only in memory. The native window has no such gesture. | Before `3670e8e`, more likely since `eb4d8c9` | The page keeps the wheel to itself. | `fa29402` |
| Where two notes shared a string at every beat of a dense bar, the last number of a row stood nearer to the next beat than to its own neighbor. The TAB seemed to pair the wrong notes. | `ad5729a` | Half of the air inside of a row stands at its ends too, so the next beat is always farther away. | `374bd14` |

The first forms of the scrolling rule had flaws of their own, which the reviewers found as well. After a question in a low window the caret stayed out of sight, and so did a finding beside a drawing that had failed. After a click on the other hand of a piano a refusal ended before the answer of Rust. The sheet went back to the old caret first and ended up to 75 points away from where it had been. `af772a3`, `b1fa4d8` and `a9e0244` correct them. `02772e8` gives a second refusal in the same words a new paragraph, so that a screen reader can hear it. The rule is now: the music around the caret, then the message, then the caret, and the last one wins where there is no room for all. The music around the caret is the line from its clef to the end of the bar if that fits, and only the beat in a wider bar. A question or a refusal goes after the caret until it ends, and so does a message without a drawing.

For the places of an empty beat a reviewer clicked the caret at each of 1,210 places in 24 random bars. 29 clicks led elsewhere at `3670e8e` and 16 at `323766e`. The same run on the corrected code found none. Neither did 114,905 simulated clicks on whole pages, where 2,949 went wrong at `323766e`.

In the native window at 200% a walk over 32 conflicts in one bar cut 24 findings at `323766e`, and the list of ways to play a pitch was cut in bars 3 to 8. With the corrected program all 32 findings and all eight lists are whole.

### What the adapter takes from inside alphaTab

No public display setting of alphaTab 1.9.0 lets one line of a page be wider than the page. For the dense bar the [adapter](../../packages/notation-adapter/src/alphatab.ts) therefore replaces a **private method, `_scaleToWidth(system, width)`,** in the layout of each drawing. alphaTab calls it once for every line, after it has chosen the line breaks. The replacement passes on a larger width where the signs need one, and the original does the rest.

In such a line it also replaces the private method `_placeAttribution(skyline)` of each staff, with which alphaTab finds the place of its credit. During that call the last bar ends where the page does. The original does the rest here too, so the credit gets the height that alphaTab gives it above any other line.

| Name in alphaTab | What it gives | Public |
|---|---|---|
| `ScoreRenderer.layout`, `_scaleToWidth` | The method itself | No. Both are missing in its types. |
| `x`, `accoladeWidth` and `masterBarsRenderers` of a system | Where a line begins and which bars it holds | No |
| `preBeatSize`, `minVoiceWidth` and `postBeatSize` of `layoutingInfo` | The least width of a bar | No |
| `allStaves` of a system, `barRenderers` and `_placeAttribution` of a staff | Where the credit stands above such a line | No |
| `ScoreRenderer.canvas`, `measureText`, `fillText` | Used for the [numbers that share a string](../../packages/notation-adapter/src/rows.ts) | Yes |

**The version stays pinned to 1.9.0** in the package and in the lockfile. Run the combined checks on a candidate upgrade before accepting it. The unit tests check behavior such as upper ledger room. Mounted cases also check the ink, positions and linked interactions that depend on alphaTab.

```sh
./scripts/check-all.sh --chrome
node tests/renderer-comparison/compare.ts /tmp/renderer-comparison
```

| Behavior | Internal hooks and upgrade evidence |
|---|---|
| Wide bars, credit and far ledger lines | The page fitting and attribution hooks above control the visible bars and credit. The [adapter unit suite](../../packages/notation-adapter/test/alphatab.test.ts), [dense-bar tests](../../apps/desktop/test/dense.chrome.ts) and [ledger tests](../../apps/desktop/test/ledger.chrome.ts) also check the room and linked hit positions. |
| Room for bends, repeat counts and beat text | The [spacing adapter](../../packages/notation-adapter/src/spacing.ts) wraps `createEmptyStaffSystem` and `measureBars` to change `postSpringWidth` on entries in `layoutingInfo.springs` before calling `layoutingInfo.finish()`. Check [bend ink](../../packages/notation-adapter/test/bend.chrome.ts), [repeat counts](../../packages/notation-adapter/test/repeats.chrome.ts), [standard-bass count clearance](../../packages/notation-adapter/test/standard-bass.chrome.ts) and [adjacent beat text](../../apps/desktop/test/import-annotations.chrome.ts). The beat-text check runs in the mounted desktop suite. |
| Ending brackets | The [repeat adapter](../../packages/notation-adapter/src/repeat-ink.ts) selects the ending effect band by `effectId` and sets `_openLine`. The [repeat tests](../../packages/notation-adapter/test/repeats.chrome.ts) verify the continuity of the ending ink across layouts. |
| Technique heads and stems | The [technique wrapper](../../packages/notation-adapter/src/technique-heads.ts) uses `createEmptyStaffSystem` and `staff._factory` to decorate the native score body. The note glyph hooks shape the heads and preserve stem junctions. The [mounted technique suite](../../packages/notation-adapter/test/fretted-techniques.chrome.ts) checks separations, legibility and linked hits. |
| Accidental signs and noteheads | The same staff factory reaches `accidentalHelper.applyAccidental` before glyph measurement. The score body uses `createBeatGlyphs` and measured `preNotes` to separate same-position conflicts. The `_createAccidentalGlyph` wrapper associates each affected primary glyph with its written note. The spacing pass orders same-height signs from their measured notehead positions before spring registration. At paint time, `staff.barRenderers` provides the actual system order for tied signs. Check the [accidental tests](../../packages/notation-adapter/test/accidentals.test.ts), the [painted drawing tests](../../packages/notation-adapter/test/drawing.chrome.ts) for F-flat and F-double-sharp chords in both voice orders, true unisons and signed ties on the same system and across a wrap, and the [staff accidental compatibility notes](staff-accidentals.md). |

AlphaTab also reads Guitar Pro through the [headless reader](../../apps/desktop/import/read-gp.mjs). On Linux, run these checks with the worker and pinned npm package available. The GP5 adapter hooks `readNote` and `readVoice` to check binary voice slots and tie markers before alphaTab links the score.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline \
  --test import_gp --test import_legacy --test import_qualification
```

### What holds it

| Where | What it checks |
|---|---|
| [`dense.chrome.ts`](../../apps/desktop/test/dense.chrome.ts) | The 7 between two notes with its onset, pitch and identities, through Undo and Redo. A click into all 16 gaps at fret 0 and at fret 12, also after scrolling and resizing. The end of the bar by keyboard and by wheel. The refused fret below an empty and a dense bar, with the refusal of Rust and the history behind it. The findings along a wide bar, all but the last, the way back to the other lines, a wheel past the clef, the credit above such a bar, and a click on every place of an empty beat. |
| [`conflict.chrome.ts`](../../apps/desktop/test/conflict.chrome.ts) | Both heads and both numbers picked at 60, 100 and 200%, without an edit. A new fret for each changes only that note. The finding goes with Undo and comes back with Redo. Since `cfba2d3` also a [click between two numbers](#the-wrong-string) beside a number of the next string, at all six sizes. |
| [`ledger.chrome.ts`](../../apps/desktop/test/ledger.chrome.ts) | The head of a D7, the same height on the next beat, one place lower, and the string above it, at 60, 100 and 200%. What is written there is one step of the history. The same for a low note of a piano. |
| [`window.chrome.ts`](../../apps/desktop/test/window.chrome.ts) | The whole list of ways to play a pitch, and a finding after another one with the same words. The caret in a window that gets lower, and in one with no room for it beside a question. A click on the other hand of a piano while a refusal is open. What is new in the page after a second refusal in the same words. |
| [`layout.chrome.ts`](../../apps/desktop/test/layout.chrome.ts) | A question inside of a dense bar while the score is drawn again, and a finding there when that fails |
| [`alphatab.test.ts`](../../packages/notation-adapter/test/alphatab.test.ts), [`drawing.chrome.ts`](../../packages/notation-adapter/test/drawing.chrome.ts) | Rows of two and three numbers, also from two voices, against the painted signs, and their distance from the next beat. No number covers another one in any score. Only a bar that cannot fit is wider than the page, and the credit stays in the width of the page. |
| [`hit.test.ts`](../../packages/notation-adapter/test/hit.test.ts), [`typing.test.ts`](../../apps/desktop/test/typing.test.ts) | Which staff, string and gap a point belongs to, at six scales. The room of an empty beat before the next number or head. A click beyond the last playable place. What the window hears when a refusal ends. |
| [`click-check.mjs`](../../apps/desktop/src-tauri/linux/click-check.mjs) | The four cases of the architecture review in the native window on Linux. Since `cfba2d3` also the click between two numbers. |

Before each correction a test failed for its fault. The cases of the native check also ran one by one with the old programs. The one of `3670e8e` fails the first three, and none of its bars is wide enough for the fourth. The one of `eb4d8c9`, where the first is corrected, fails the other three. More than 90 faults were planted in the corrected code, one at a time. All that a musician could notice are caught, some of them only after another test was added.

**A flaw in the tests themselves.** In three of eight repeated runs of the browser tests a page stayed empty for 30 seconds. A later run with a log of all requests showed the reason: when a network interface comes or goes, Chrome drops every request that still waits for a connection, and containers on this computer did that again and again. Since `aa6cd29` a test page loads again in that case, and ten more runs passed while containers came and went. That had no limit yet, which the [next review](#how-a-chrome-check-opens-its-window) found. The native window loads its page from the program and not over a network. Two earlier runs had failed for another reason: the computer was busy, and a page had only five seconds to answer. It has thirty now.

### Verification

Chrome 159 and the native window on the same Linux computer as [before](#revision-and-environment), at `02772e8` and with the program built from it.

| Check | Result |
|---|---|
| `./scripts/check-desktop.sh` | 52 session tests, 257 frontend tests, types, lints and the build pass |
| `npm run test:chrome` | 78 pass |
| `compare.ts` and `edit.ts` | Every note, place and column is found with both renderers, at every scale that is tried. See the [comparison](../../tests/renderer-comparison/README.md#after-the-corrections-of-24-december-2026). |
| `click-check`, `shell-check`, `focus-check` and `lifecycle-check` in the native window | Pass. The focus check uses a stand-in for a plug-in window. |
| `./scripts/check.sh`, release tests and documentation of the core | 918 tests pass in each profile. No Rust file changed since `3670e8e`. |

**Cost.** One digit changes the fret of a note. The version of `3670e8e` and the one of `02772e8` took turns, five times each in Chrome and three times in the native window. The table shows milliseconds from the key to the new drawing, median and 95th percentile, each the middle value of its runs. No difference is larger than the one between two runs of the corrected version.

| | Chrome: before | after | Native: before | after |
|---|---:|---:|---:|---:|
| 8 bars | 4.8 / 8.3 | 5.0 / 8.3 | 4 / 7 | 4 / 7 |
| Bars 1–16 of 256 | 9.6 / 16.1 | 10.0 / 16.2 | 10 / 15 | 10 / 17 |
| Bars 241–256 of 256 | 9.9 / 15.4 | 9.8 / 17.3 | 10 / 14 | 10 / 15 |
| 8 bars beside simulated meters | 19.1 / 21.9 | 19.4 / 21.9 | 4 / 9 | 4 / 7 |

The layout of 16 bars alone takes 2.4 ms before and 2.5 ms after in Node, medians of 160 turns. To find the staff under a click takes 0.03 ms instead of 0.001 ms, because it now looks at the notes too. This grows with the square of the number of bars. All 256 bars in one drawing would take 5 ms, but the editor never draws more than 16. The nearest of eight places in an empty beat takes up to 0.7 ms more.

| Platform | State |
|---|---|
| Chrome 159 on Linux | All cases pass at 200%. The two about notes on one string and ledger lines also pass at 60 and 100%. |
| Native window on Linux, WebKitGTK 2.54.5 | All cases pass at one pixel density |
| macOS on Apple Silicon | **Not run.** No Mac was at hand. |

### Limits of these corrections

- The bar that is wider than the window scrolls sideways. No bar is broken into two lines.
- A row of numbers is as wide as all its numbers and the air around them. Three frets of two digits take 88 points at 100%. Other numbers of that chord get an equally wide hole in their string.
- In the TAB the arrow keys reach only the first number of a row. A click, or the staff, reaches the others.
- Below 100% the warning frames of two neighbors in a row overlap a little. The numbers do not.
- A chord of three neighboring tones has two heads at one place if two of them share a line or a space and the stem points away from the third. Examples are F5, F♯5 and G5 with the stem down, and E4, F4 and F♯4 with the stem up. alphaTab draws it so on any strings. The TAB shows and finds all three.
- While no note in a line of the page is that high, a click at the height of a D7 means the line above. On the staff the arrow keys reach every place in any case. On the first line of the page the highest places lie above the edge of the sheet, and there the caret can be out of sight. The line below the score still names its place.
- In a dense bar of a piano two empty beats can stand so close together that a place between them has no pixel of its own. This holds for 228 of 104,228 places in random scores, against 1,624 at `323766e`. The arrow keys reach them.
- When a drawing fails, the notice with "Try again" stands at the end of the sheet. It is out of sight below a long score, and in a low window below the short guitar and the piano too. This is older than the corrections.
- A click on the text of a message means the music under it. This is older too.
- While the drawing of a dense bar is pending or has failed, a question stands at the left edge of the sheet, and the sheet goes there. It comes back with the drawing.
- Only the alphaTab adapter prints rows. Verovio, which stays in the comparison, still prints such numbers over each other.
- alphaTab's credit above a dense first bar can go out of sight when the sheet scrolls sideways, as it does everywhere when the sheet scrolls down. If the bar has several voices, alphaTab can print the credit over a rest, as before.
- The room for a dense bar and the place of the credit above it depend on [private names of alphaTab](#what-the-adapter-takes-from-inside-alphatab).
- No real screen reader was tried. The tests see what changes in the page.

## A click between two strings

**24 December 2026 · Local corrections after `592cd57`.** The architecture review of `592cd57` confirmed the four corrections above. It found one more click that changed the wrong note, and that the Chrome checks could spoil their own start. Both are corrected. Rust, the commands, the history, the dependencies, the drawing and the musical rules are the same as at `592cd57`.

### The wrong string

In the empty guitar score type `7 ↓ 7 ↓ 0 ↑ ↑ Alt+↓`. One beat then holds the frets 12 and 7 on string 2, and the open string 3 below the gap between them.

```text
string 2   12   7
string 3      0
```

Click into the gap before the 7, a little above the middle between the two strings. Then type `9`.

| Note | Before | After the `9` at `592cd57` | After the `9` at `cfba2d3` |
|---|---|---|---|
| `s1n1` | 2/12, MIDI 71 | The same | The same |
| `s1n2` | 2/7, MIDI 66 | The same | **2/9, MIDI 68** |
| `s1n3` | 3/0, MIDI 55 | **3/9, MIDI 64** | The same |

One Undo brings the three notes back, and one Redo repeats the change. The names, the beat, its length and the warning stay.

**Cause.** The box of a fret number is 14 units high, but two strings are only 13 units apart. So the numbers of two strings have a little height in common. A click between two numbers of a row means the nearer one, and everything at that height counted as the row. There the 0 stood between the 12 and the 7.

**Rule.** The point first belongs to a staff, a bar and a string. Only the numbers of one beat on that string form the row. Above the first and below the last string the outer one counts as far as its numbers reach. A click on a number takes that number, as before. Where there is no row, the click finds the place under it, also as before.

**What holds it.**

- The [adapter tests](../../packages/notation-adapter/test/hit.test.ts) try the gap at six scales: with the row above and below the single number, on both outer strings of a guitar and on the lowest of four strings, and with the next beat, another staff and another line of the page beside it. One test has the exact middle between two numbers. With the rule of `592cd57` 43 of the 136 tests in this file fail.
- The [Chrome test](../../apps/desktop/test/conflict.chrome.ts) types and clicks at all six sizes. It reads the names, frets and MIDI numbers from the answers of Rust. With the old rule it fails at each size.
- The [native check](../../apps/desktop/src-tauri/linux/click-check.mjs) clicks into the gap at 100, 125, 160 and 200%. It reads the painted numbers and the text of the caret. The program of `592cd57` fails it.

28 faults were planted in the rule. A reviewer planted 34, 6 of them new. All are caught, the last one only since a test has four strings.

Both rules were also asked for 7,560,752 points around random chords, in the middle of the strings and at the borders between them. The old rule named a number or a place of another string 28,172 times, the new one never. On the right string 894 answers changed, because numbers of other strings no longer count. Clicks on a number and in the middle of a string mean the same as before. A reviewer wrote the rule once more. It reads the strings from the score and not from the drawing. At 20,436,300 points in random scores with up to three fretted parts, with 4, 6, 7 or 8 strings and with one or two voices, no answer was wrong. Half of these points lie on a number, where the answer has to stay the same.

### How a Chrome check opens its window

When a network interface comes or goes, for example that of a container, Chrome drops every request that still waits for a connection, even to the same computer. Requests that were already sent go on. The answer of `aa6cd29` had four flaws. `df9e749` corrects them.

| At `592cd57` | Now |
|---|---|
| When the document was lost, the check failed although the second load worked. | The page is closed. A second one opens the same address in the same size. |
| Every lost file started one more load. They could run at the same time, and nobody waited for them. | All lost files of a page count once. A page is closed before the next one opens. |
| A failed start left its page open and its listener in place. | The driver asks Chrome to close the page, stops startup and removes the listeners it owns, even if Chrome refuses to close. |
| A message with this reason in the console was hidden for the rest of the check. | It is a complaint of the window like any other. 43 of the 65 tests that open a window expect none. |

**The limits of the second page:**

- There is one second page and no third. It opens only after the first one is closed.
- Only the tests that open the window through [`chrome.ts`](../../apps/desktop/test/chrome.ts) have it. `edit.ts`, `compare.ts`, `cost.ts` and the drawing tests load their page once.
- A navigation or request on the active page must fail with the actual code `net::ERR_NETWORK_CHANGED`. The browser's matching resource diagnostic can accompany that failure. Console text, URLs and Playwright's call log cannot authorize a replay.
- An independent failure vetoes recovery. This includes a rejected navigation, selector wait or frame poll that finishes after the dropped request is reported, and a page that closes before the driver asks it to. The report keeps both failures. The known browser load exceptions and the cancellation of a pending call caused by the driver's own close allow recovery when the drop is the only fault. An application error such as `TypeError: Failed to fetch the score` still counts as a fault.
- The start has one 30-second budget for both pages, the screen-reader text, the caret, frame settlement and cleanup. The caret wait keeps its five-second cap. The test page with a slow renderer omits that wait because it shows no caret before its first drawing.
- On failure the driver stops further startup actions and initiates closure once. Cleanup has up to five seconds within the shared budget. If cleanup fails or runs out of time, the caller gets an error and the driver detaches its listeners. A late page is also asked to close once. Pending calls are observed, and browser shutdown belongs to the `Desk` that owns it.
- A failed start reports the known faults, including a failed or incomplete cleanup. If there was a second page, the faults of the first one follow the second page's report.
- At handoff the startup listeners are removed. The window keeps counting requests and recording its normal complaints.

The [startup tests](../../apps/desktop/test/chrome-startup.test.ts) use fake pages and timers. They check the order of browser calls, page counts, error causes and messages, and which listeners remain after cleanup. Of the original 64 tests, 61 failed against `592cd57`. The other three covered two successful starts and one start with a console complaint.

An independent review found five more faults in the start:

- The test page with a slow renderer had no icon. Chrome asked for one, and the 404 in the console counted as another fault. Together with a dropped file it ended the start. Since `4522f50` the page has an icon, and the layout tests expect no complaint after the start.
- At the end of the 30 seconds only the first trouble was named. That could be the dropped file of the first page, although the second one had another fault. A missing caret named none at all. Since `9bd9017` a failure tells all of them.
- When two windows failed alike, the report of Vitest gave the faults of the first one to both. It prints failures with the same stack only once, and the stack came from a timer or from the page, not from the test. Since `6fc4d73` the stack has the line of the test and all the faults.
- Two windows that the same line opens could still look alike, for example one without a caret and one with a hidden caret. Since `95fea40` the stack also has that of the fault that ended the start.
- A page that lost a file could need the rest of the 30 seconds to close, and nothing told so. Since `95fea40` it has 5 seconds, like every other page.

160 different faults were planted in the start of `95fea40`, 89 by the author and 71 more by the reviewer. 156 are caught. Three of the other four change no result. One gives the document 30 seconds of its own, which never end before the shared ones. One waits for the last file before it looks for the text, and one changes the order in which three waits are named. The fourth takes two messages that differ only in capital letters for one, and no test has such messages.

**With a real interface.** In a network of its own, apart from the one of the computer, an interface came and went once while a window opened in a fresh Chrome. The starts of `592cd57` and `95fea40` had 200 turns each. Half of them opened the slow test page, and half had a delay of 30 ms on the connection.

| | `592cd57` | `95fea40` |
|---|---:|---:|
| Starts that lost files | 160 | 162 |
| Starts that loaded the page several times at once | 156, up to 9 times | None |
| Starts that lost the document | 4, all failed | 4, all got ready |
| Windows that got ready | 196 | 200 |

Each of the 162 windows opened on its second page and without a complaint.

One second page is not enough while interfaces change without a pause. Then 42 of 60 starts lost files on both pages. They named the files, the slowest after 4.6 seconds. The [layout tests](../../apps/desktop/test/layout.chrome.ts) open five windows together. With a change every second, 5 of 172 runs failed, and with one every 0.2 seconds 54 of 79. They used the versions since `9bd9017`, and the reviewer made 92 and 55 of them. Each failure named lost files.

#### Independent failures during startup

On `7cfd689`, a fresh headless Chrome reproduced two false successes with the same route served locally through Playwright. A real five-second caret timeout and a browser `TypeError` from application code were each followed by a simulated dropped-request signal on page one. In both cases the driver returned a clean second page and hid the first page's failure. Fake-page witnesses showed the same loss of a rejected call at navigation, both selector waits and frame settlement. They also showed a swallowed application console error, five listeners left behind when close was refused, and a caller still waiting for cleanup at the 31-second observation.

The regression tests cover mixed faults in both orders, failure on page two, the exact deadline with close still pending, and late completion of an operation after startup has stopped. They check that cleanup preserves a listener owned by the caller and that a genuine dropped request alone can still recover after closing the first page.

With the corrected driver, both mixed Chrome failures end startup on page one. The error includes the timeout or exception and the dropped request. With the drop alone, page two opens cleanly after page one closes and interrupts its pending selector wait. The fake-page witnesses retain all four independent call failures and the application console error. The refused-close case leaves no driver listeners. At the 31-second observation, the caller has already failed and all driver listeners are gone, even though close is still pending.

#### A document abort before cleanup

On `dd1fb40`, Playwright reported a failed main-document request with `net::ERR_ABORTED` before a simulated stylesheet drop and before the driver called close. The navigation rejection reached the driver during cleanup. In all three Chrome rounds the driver treated that rejection as part of its own close and returned a clean second page.

The driver now records a document abort when the request fails. Playwright must identify the request as a navigation in the page's main frame. If that event arrives before the driver calls close, the abort vetoes recovery and is reported once, alongside the drop. When only a drop occurs and driver-initiated close aborts the pending navigation, recovery can still open one replacement after the first page closes. A subresource abort or an abort without frame identity supplies no evidence of a main-document failure. The [startup tests](../../apps/desktop/test/chrome-startup.test.ts) exercise both event orders, a delayed navigation rejection, and the same mixed failure on the second attempt.

In three headless Chrome rounds with local Playwright routes, the corrected driver stopped on page one in every mixed-abort case and reported both codes. In every drop-only case, close came first, the pending document aborted, and page two opened without complaints. Normal startup, a lone document abort, and connection refusal with a drop also behaved as expected in each round.

### Verification of both corrections

Chrome 159 and the native window on the same Linux computer as [before](#revision-and-environment), with the code of `95fea40`. The native program is the one of `df9e749`, because only tests and documents changed after it.

| Check | Result |
|---|---|
| `./scripts/check-desktop.sh` | 52 session tests, 376 frontend tests, types, lints and the build pass |
| The session tests in a release build | 52 pass |
| `npm run test:chrome` | 84 pass |
| `compare.ts` | 12,048 targets for each renderer, none wrong. This includes 4 of 4 notes on one string and 26 of 26 places in the riff. No note is missing. In the picture Verovio still prints the two numbers over each other. |
| `edit.ts` | Both renderers keep the note and its event through revisions 1 to 5. One run before it failed, because containers of another program came and went while its page loaded. It named that reason. |
| `click-check`, `shell-check`, `focus-check` and `lifecycle-check` in the native window | Pass. The focus check uses a stand-in for a plug-in window. |
| The core | Not run again, because no Rust file changed. An independent run at `592cd57` passed 918 tests in each profile. |

**Cost.** One digit changes the fret of a note. This does not use the changed rule. The version of `592cd57` and the one of `df9e749` took turns, eight times each in Chrome and three times in the native window. The table shows milliseconds from the key to the new drawing, median and 95th percentile, each the middle value of its runs. No difference is larger than the one between two runs of the same version. Native times can be compared only within one table. For bars 1–16 the same code took 10 / 17 ms in the [runs before](#verification) and 13 / 19 ms here. The reviewer measured medians of 10 and 11 ms, and 13 ms under more load.

| | Chrome: before | after | Native: before | after |
|---|---:|---:|---:|---:|
| 8 bars | 4.7 / 7.7 | 4.9 / 8.6 | 5 / 10 | 5 / 8 |
| Bars 1–16 of 256 | 9.6 / 16.7 | 9.7 / 16.5 | 13 / 19 | 12 / 17 |
| Bars 241–256 of 256 | 9.4 / 14.9 | 9.5 / 17.3 | 13 / 19 | 12 / 17 |
| 8 bars beside simulated meters | 19.2 / 21.7 | 19.2 / 22.1 | 5 / 9 | 5 / 8 |

A click on a number takes as long as before. One beside the numbers takes longer, because the staff, the bar and the string are then looked up. To find its note in a window of 16 bars takes 0.04 ms instead of 0.002 ms, and 0.18 ms instead of 0.007 ms with four notes on every eighth.

**Limits.** All [limits above](#limits-of-these-corrections) stay. The review of `592cd57` saw one more, which is older than the corrections: at 200% a line of notation and TAB can be taller than a low window, for example one of 480 points. The caret stays in sight, but the lowest strings and a part of the TAB clef can be below the edge until the sheet moves. macOS on Apple Silicon was **not run**.
