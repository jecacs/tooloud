# Score workspace

The [desktop editor](../../apps/desktop/README.md#work-with-several-scores) starts with one empty guitar. Examples, accepted imports and library projects share one strip. The window displays one sheet and keeps the other sessions in memory. Selecting an open project reuses its writer and Undo history.

The [guitar track view](track-window.md) keeps every part in the Rust session. The central sheet draws the active part. Its [navigation checks](track-editor.md) preserve full-score playback, and [scrolling checks](score-window-corrections.md) keep commands tied to the visible drawing.

## Window structure

| Region | Musician's action | State owner |
|---|---|---|
| Toolbar | Show or hide panes, change zoom, undo or redo, navigate and play a bar | [Window](../../apps/desktop/src/App.tsx) and [transport](../../apps/desktop/src/SongControls.tsx) |
| Document strip | Read the active document, choose a score, import or save, open the library | One session per open score |
| Editing palette | Pick input mode, rhythm, pitch, fingering or navigation | [Palette](../../apps/desktop/src/workspace/Palette.tsx) sends the same gestures as the score's keys |
| Sheet | Type frets or edit written notes, then click either representation | One mounted [score](../../apps/desktop/src/editor/Score.tsx) with a shared origin for drawing and hit geometry |
| Inspector | [Inspect the score and track](../../apps/desktop/README.md#inspect-the-score-and-track), tuning and selection | [Inspector](../../apps/desktop/src/workspace/Inspector.tsx) reads the active staff and actual note identities |
| Global view | Navigate the projected measures and adjust MIDI preview level | [Track overview](../../apps/desktop/src/workspace/GlobalView.tsx) reads projected events and the separate playback clock |

## Pane shortcuts

Press **F5**, **F5**, **F6** to see Song, close the inspector and see Track. From a visible page the opposite key switches tabs directly. A tab click always selects that page. **F2** and **F8** toggle the editing palette and Global view independently on a wide screen. Compact screens retain the existing side-pane limit.

The [keyboard exercise](../../apps/desktop/test/pane-shortcuts.chrome.ts) checks these transitions against the toolbar and the musical caret. Pane visibility and tab choice belong to the window. They require no project command or history entry. Text entry and modal decisions take precedence. Function keys must reach the application for these shortcuts to work.

## Wide and compact windows

From left to right, the pane controls are **Editing palette**, **Global view** and **Inspector**. This is also the Tab order. The [pane model](../../apps/desktop/src/workspace/Frame.tsx) keeps explicit choices for the window. At widths below 1120 the inspector starts closed. Below 920 the palette starts closed too. At heights below 610 the overview starts closed. Escape in a temporary side pane closes it and returns focus to its toggle. Resizing leaves focus alone when the control stays visible.

Open **Guitar duo, 20 bars** with all three panes visible at 125% and select **Song**. The following measurements are in CSS pixels. The center includes the paper margins. The bottom includes the normal 24-pixel status row with no outstanding message.

| Window | Toolbar | Document strip | Palette | Center | Inspector | Bottom |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1280 × 800 | 48 | 28 | 160 | 896 × 566 | 224 | 158 |
| 1668 × 1014 | 50 | 24 | 224 | 1203 × 798 | 241 | 142 |

The [frame](../../apps/desktop/src/workspace/frame.css) expands the side panes gradually between these widths. Additional width beyond 1668 goes to the center. The overview keeps its own height for one track or more than two tracks. Extra rows scroll inside the map. Changing score zoom preserves the surrounding frame.

At 720 × 480 only one temporary side pane opens at a time. The bar field and scope remain available when the overview is hidden. Toggling a pane preserves an unfinished fret. During playback, [navigating from a hidden draft](playback-follow.md) first brings the draft back into view. A subsequent deliberate navigation can commit the visible fret.

The detailed grid shows the current window of at most 16 measures, with absolute bar numbers and the total length. It distinguishes notes, explicit rests and empty positions. One row aggregates both piano staves. The edit caret and playback position are distinct. Playback and gain changes have their own subscriptions. Zooming or toggling panels cannot change a musical revision. The status field retains the existing bar entry and keyboard workflow.

The [performed meter and rate](song-preview.md) come from the Rust plan on the audio sample clock. A bar played twice can show different rates on its two passes. The optional display data needs no extra page read. At rest the score has a single display rate only if all quarter-note rates agree. Imported written tempo markings remain subject to the existing [import policy](s3-import.md). The [MIDI preview](song-preview.md) level and mute act on the normalized local preview bus. They survive switching examples within the window and do not write to the project. Changing the live level uses a 15 ms gain ramp. The project mix, instrument settings and export remain separate.

## Written bar checks

[Check Bar Duration](../../apps/desktop/README.md#check-bar-duration) uses the existing local session read. The window visits up to 16 measures at a time in written order. The [voice projection](../../apps/desktop/session/src/page.rs) includes a cell count and the result of the core gap lookup. A check requires both fields and compares them with the received cells. It does not substitute the nominal time signature for a pickup’s length. Update the host and the desktop together. Render-only fixtures can still omit these fields.

The [reader](../../apps/desktop/src/editor/bar-duration.ts) checks the active session, revision, ordered parts, staves, voices and visible overlap. Missing or contradictory data cannot yield a full result. A new score retires the report. The five-second deadline limits the wait for feedback. An outstanding host read can still finish later. Its answer cannot replace a newer result. The window allows at most two unsettled reads including a retired request.

## Reproduction and qualification

**UI-01 and the first UI-08 checks.** From the wide setup select **Track** and Guitar 2 at bar 1. Change its opening high E to fret 2, press Enter, then use Alt+Down. Hide and restore the palette. The same note shows written F♯5, sounding F♯4 and string 2 at fret 7. Both signs remain selected. One Undo returns to string 1 at fret 2. Guitar 1 stays on E. The [mounted checks](../../apps/desktop/test/workspace.chrome.ts) exercise both pixel densities, the visible map rows, keyboard focus and the pane thresholds. The [keyboard walkthrough](../../apps/desktop/test/window.chrome.ts) crosses the status field and returns to the score.

Start with string 1 at fret 0. Type `2`, press Enter and then use `Alt+Down` to move the same pitch to string 2 at fret 7. Check the inspector and both selected signs. Undo and Redo the fingering. Save, reopen and confirm the same sounding pitch. For the long example, the first four measure cells contain 6, 5, 6 and 4 pitched notes. Bar 1 also has one explicit rest. Jump to bar 17 and then 256. The displayed regions are 9–24 and 241–256.

```sh
./scripts/check-desktop.sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test display
npm test -- apps/desktop/test/frame.test.ts apps/desktop/test/panels.test.ts apps/desktop/test/level.test.ts
npm run test:chrome -- apps/desktop/test/workspace.chrome.ts apps/desktop/test/layout.chrome.ts apps/desktop/test/window.chrome.ts apps/desktop/test/dense.chrome.ts
npm run test:chrome
```

[Window checks](../../apps/desktop/test/workspace.chrome.ts) exercise the desktop sizes, accessible names, pane visibility, input preservation, linked targets, real projections and preview controls. [Geometry checks](../../apps/desktop/test/dense.chrome.ts) measure the drawing space independently of the visible panes. They retain exact-width cases at 641, 656 and 1300 pixels. Native Linux WebView, browser rendering and native Apple Silicon each require their own runtime evidence. A simulated gain graph cannot prove physical audio output.

## Whole-score activity

The [map above the grid](../../apps/desktop/README.md#jump-across-a-song) uses a separate read-only `overview` request for the active session and revision. Requests name a one-based first bar and a count from 1 through 256. The last page stops at the end of the score. Up to 4,096 cells can be returned. Each row carries the session name of a part. Its cells use the shared ordered list of measure names and absolute numbers. They count written pitches, percussion strokes and explicit rests across the part’s staves and voices. Playback repeats never duplicate these written columns.

The [Rust projection](../../apps/desktop/session/src/overview.rs) checks work bounds before building rows. Above 4,096 voices or 262,144 ordinary events in the score it refuses the summary, even for one requested bar. A request scans each voice’s ordinary events once and uses note counts from the score. It allocates a measure lookup table and bounded count rows. It never requests engraving, note bodies, caret stops or expanded playback for the whole song. Reading activity leaves the current page and history intact.

The [client](../../apps/desktop/src/editor/score-overview.ts) retains one summary and the latest requested range. It checks revision, part order, measure identity, dimensions, counts and agreement with the overlapping sheet. Loading and failed states do not grant an off-page jump. A timed-out transport may still finish later. Only the current request can install data. Clicking a known off-page position requests one ordinary page of at most 16 bars. The editor checks the target, staff, voice and full stop sequence before changing the caret. Project status, credits, history and clipboard stay with the live editor.

The [session tests](../../apps/desktop/session/tests/overview.rs), [navigation tests](../../apps/desktop/test/score-overview.test.ts) and [mounted map](../../apps/desktop/test/whole-score-map.chrome.ts) exercise real scores and controlled delayed replies. Run the [desktop checks](../../apps/desktop/README.md#check-it) with the matching session, import worker and window.

## Track preview mix

The [preview](../../apps/desktop/session/src/preview.rs) attaches a session-scoped `part` to each sounding interval. The part name is the one used by the score and the track map. The session checks the route and note contributors against its prepared plan. Simultaneous unisons in different parts remain independent, including when a silent part precedes them in written order. Build the client, session and shell together.

The [local transport](../../apps/desktop/src/playback/transport.ts) sends each envelope to the left and right gains of its part, then through a stereo merger to the normalized master. Center keeps the original level on both channels. Pan toward one side reduces the opposite side linearly. Changes use a 15 ms gain ramp. Muted voices keep their timing so unmuting can reveal the remainder of an attack. The graph uses two gains per sounding part, with at most 32 sounding parts. It keeps the original voice, duration and scheduling limits. Stop and a new preview release the previous graph.

The [track controls](../../apps/desktop/README.md#mix-the-preview) belong to the open session. They use opaque part identity and cannot write to a replacement project. No file format, capability or history entry is needed. The [wire checks](../../apps/desktop/session/tests/preview_parts.rs), [stereo checks](../../apps/desktop/test/track-mix.chrome.ts) and [mounted controls](../../apps/desktop/test/track-controls.chrome.ts) cover routing at equal pitches, playback and interaction. Offline audio tests require no physical output.
