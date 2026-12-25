# Score workspace

The [desktop editor](../../apps/desktop/README.md#score-workspace) keeps the current score open while its surrounding tools change. The selector opens a different example. The project library and import review still use the same Rust session and replacement checks.

The [guitar track view](track-window.md) keeps every part in the Rust session. The central sheet draws the active part. Its [navigation checks](track-editor.md) preserve full-score playback, and [scrolling checks](score-window-corrections.md) keep commands tied to the visible drawing.

## Window structure

| Region | Musician's action | State owner |
|---|---|---|
| Toolbar | Show or hide panes, change zoom, undo or redo, navigate and play a bar | [Window](../../apps/desktop/src/App.tsx) and [transport](../../apps/desktop/src/SongControls.tsx) |
| Document strip | Read the active document, choose a score, import or save, open the library | The existing single session |
| Editing palette | Pick input mode, rhythm, pitch, fingering or navigation | [Palette](../../apps/desktop/src/workspace/Palette.tsx) sends the same gestures as the score's keys |
| Sheet | Type frets or edit written notes, then click either representation | One mounted [score](../../apps/desktop/src/editor/Score.tsx) with a shared origin for drawing and hit geometry |
| Inspector | Inspect the current track or score, tuning and selection | [Inspector](../../apps/desktop/src/workspace/Inspector.tsx) reads the active staff and actual note identities |
| Global view | Navigate the projected measures and adjust MIDI preview level | [Track overview](../../apps/desktop/src/workspace/GlobalView.tsx) reads projected events and the separate playback clock |

At 1280 × 800 the initial layout reserves 160 pixels for the palette, 224 for the inspector and 100 for the overview. At widths below 1120 the inspector starts closed. Below 920 the palette starts closed too. At heights below 610 the overview starts closed. Use the three toggles in the toolbar to change these defaults. In a narrow window only one temporary side pane is open at a time. The score reflows into the space left by the pane. A change to the window alone preserves the caret and an unfinished fret. An explicit navigation action first completes a pending fret under the existing editor rules.

The overview shows the current window of at most 16 measures, with absolute bar numbers and the total length. It distinguishes notes, explicit rests and empty positions. One row aggregates both piano staves. The edit caret and playback position are distinct. Playback and gain changes have their own subscriptions. Zooming or toggling panels cannot change a musical revision. The status field retains the existing bar entry and keyboard workflow.

The rate comes from the Rust performance map. Equal quarter-note rates at different change points still have one exact value. Distinct rates have no single display value. Imported written tempo markings remain subject to the existing [import policy](s3-import.md). The [MIDI preview](song-preview.md) level and mute act on the normalized local preview bus. They survive switching examples within the window and do not write to the project. Changing the live level uses a 15 ms gain ramp. The project mix, instrument settings and export remain separate.

## Reproduction and qualification

Start with string 1 at fret 0. Type `2`, press Enter and then use `Alt+Down` to move the same pitch to string 2 at fret 7. Check the inspector and both selected signs. Undo and Redo the fingering. Save, reopen and confirm the same sounding pitch. For the long example, the first four measure cells contain 6, 5, 6 and 4 pitched notes. Bar 1 also has one explicit rest. Jump to bar 17 and then 256. The displayed regions are 9–24 and 241–256.

```sh
./scripts/check-desktop.sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test display
npm test -- apps/desktop/test/frame.test.ts apps/desktop/test/panels.test.ts apps/desktop/test/level.test.ts
npm run test:chrome -- apps/desktop/test/workspace.chrome.ts apps/desktop/test/layout.chrome.ts apps/desktop/test/window.chrome.ts apps/desktop/test/dense.chrome.ts
npm run test:chrome
```

[Window checks](../../apps/desktop/test/workspace.chrome.ts) exercise both desktop sizes, accessible names, pane visibility, input preservation, linked targets, real projections and preview controls. [Geometry checks](../../apps/desktop/test/dense.chrome.ts) measure the drawing space independently of the visible panes. They retain exact-width cases at 641, 656 and 1300 pixels. Native Linux WebView, browser rendering and native Apple Silicon each require their own runtime evidence. A simulated gain graph cannot prove physical audio output.
