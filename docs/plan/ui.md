# Desktop editor UI plan

[Work queue](../development.md#desktop-ui-work-queue) · [Editor packages](editor.md) · [Current workspace](../compatibility/score-workspace.md) · [Interaction architecture](../architecture/15-desktop-ui.md)

## First playable result

Open **Guitar duo, 20 bars** at **125%**. Show all three panes and select **Song**. The musician can see the transport, two guitar rows and the linked staff and TAB together. Switch to **Track**, click the first cell of Guitar 2 in the map, select its first open E in TAB, type **2** and press **Enter**. Use **Alt+Down** to play the same pitch on string 2 at fret 7. Hide and restore the palette. Check written F♯5, sounding F♯4 and MIDI 66. Both views still select the same tone, Guitar 1 still starts on E and Undo reverses the fingering in one step.

[UI-01 frame measurements and walkthrough](../compatibility/score-workspace.md#wide-and-compact-windows) cover the first delivery. The initial [window test](../../apps/desktop/test/workspace.chrome.ts) measured the left divider at x = 160 on the old layout. The wide frame now puts it at x = 224 and keeps the 1280 × 800 layout as a control. Repeat the [two-guitar walkthrough](../../apps/desktop/README.md#edit-two-guitars) after changing any pane.

## Window measurements

On Linux at `4a37055004410629339c325978a2e71851330a13`, Chrome rendered the duo at 125% with the following dimensions. All layout numbers are CSS pixels. At 1668 × 1014 the capture used a device pixel ratio of 2. At 1280 × 800 and 720 × 480 it used 1. The workspace had no document-level overflow in any case.

| Region | 1668 × 1014 measured | 1280 × 800 measured | UI-01 wide layout |
| --- | ---: | ---: | ---: |
| Toolbar height | 48 | 48 | 50 |
| Document strip height | 28 | 28 | 24 |
| Left palette width | 160 | 160 | 224 |
| Central region width | 1284 | 896 | 1203 |
| Right inspector width | 224 | 224 | 241 |
| Bottom area including status | 158 | 158 | 142 |

**Wide frame contract.** At 1668 × 1014, check vertical dividers at x = 224 and 1427, the tab strip at y = 50, the workspace at y = 74 and the bottom area at y = 872. Measure in the client area before raster scaling. Use a one CSS pixel allowance for rounded edges on this fixture. Keep both guitar rows and the preview controls visible. Allow extra vertical space for feedback and wrapped controls when needed. Additional tracks may require scrolling within the lower pane.

Use a dark graphite frame, a light sheet, bright available symbols, muted disabled symbols, blue selection and a matching color for each numbered voice and its caret. Keep a distinct focus outline and a programmatic name and state for every control. Use original icons and locally available licensed notation glyphs. Pin type sizes, spacing, colors and icon bounds once in the frame styles. Score zoom affects the music. Changing display density must preserve the layout in CSS pixels.

## Delivery sequence

Use the [queue](../development.md#desktop-ui-work-queue) for status. The IDs below divide the desktop work within S2, S4 and S5. Existing package prerequisites and open decisions still apply. The letters identify independently reviewable changes. Take the first supported action in each area before extending a service.

**Shared rules.** Rust owns musical data, validation and one history per project. The window owns view choices. The renderer returns disposable ink and geometry. Bind gestures to the active session, revision, part and installed drawing. Keep one command path for the keyboard, pointer and palette. Confirm a change before projecting it as saved. An invalid action leaves music, revision and history intact. A lost reply requires the same operation identity for the retry. Preserve offline editing and the [boundary for proposed changes](../adr/0004-ai-studio.md).

### UI-01

**Frame and panel behavior.** Own [Frame.tsx](../../apps/desktop/src/workspace/Frame.tsx), [frame.css](../../apps/desktop/src/workspace/frame.css) and the common [styles](../../apps/desktop/src/styles.css).

- **01a** Establish the six regions in reading order. Place the toolbar and document tabs above the palette, sheet and inspector. Keep the track view below them. Integrate the current bar field, edit scope, feedback and keyboard help into the available status space. Maintain access when the track view is closed.
- **01b** Order the pane toggles as palette, global view and inspector. Preserve user choices across resize. Cover widths 919/920 and 1119/1120, heights 609/610 and the 720 × 480 window. On a fresh compact launch the sheet has priority. Open one temporary side pane at a time and return focus when it closes.
- Replace superseded size and DOM-order assertions deliberately. Keep checks for the usable score area, keyboard traversal, pending digits, accessible names, visible edit scope and zero outer scroll. No panel operation writes music or changes the revision.

**01c** Use [F2, F5, F6 and F8](../compatibility/score-workspace.md#pane-shortcuts) to reach each pane. A pending digit stays at its original beat. Reopening the inspector from the toolbar restores the selected page.

### UI-02

**Sheet, zoom and navigation.** Own [Score.tsx](../../apps/desktop/src/editor/Score.tsx), its scroll and follow helpers and the [notation adapter](../../packages/notation-adapter/src/alphatab.ts).

- **02a** Give the sheet independent horizontal and vertical travel. On a wide, tall original exercise at 125%, move each axis and then both. Only the sheet moves. Check a fitting score with no unnecessary horizontal travel. At 100%, 125% and 200%, click the same head and TAB number after scrolling, resizing and switching panes. Both must resolve to the original note. Reject clicks on retired geometry.
- [Choose a percentage directly](../../apps/desktop/README.md#choose-a-zoom-level). Verify the [checked and highlighted values](../../apps/desktop/test/zoom-menu.chrome.ts) separately in the popup. Keyboard browsing must leave the page in place until the selection is confirmed.
- **02b** Separate manual zoom from fitting to width. In a fixed page layout, toggling a pane changes the visible part of the page and retains the chosen zoom. In a flowing screen layout it may redistribute measures. Preserve the musical anchor through either change. Qualify vertical, horizontal, grid and continuous page arrangements, then vertical and horizontal screen views separately. Keep the current bounded projection until each mode has a measured loading and disposal strategy.
- Preserve [playback follow](../compatibility/playback-follow.md). Cross bars 16–17 twice in a muted loop. Scroll the read-only page and use Return or Stop. Restore the deliberately offset edit viewport and focus when geometry still matches. After reflow reveal the same caret. Keep the renderer credit clear at rest and during scrolling. A hidden pending fret must become visible before navigation can commit it.

**Linux checkpoint.** [Pan a fixed page](../../apps/desktop/README.md#pan-a-fixed-page). Fixed and flowing layouts are available. Other page arrangements and printing remain open.

### UI-03

**Transport and documents.** Own [SongControls.tsx](../../apps/desktop/src/SongControls.tsx) and the toolbar and document portions of [App.tsx](../../apps/desktop/src/App.tsx).

- **03a** Group home, pane, zoom, layout, history and print actions on the left. Center navigation, playback and the position display as a unit in the window. Place loop, speed and transposition beside the display. Group the audio track, instrument views, tuner and input tools on the right as their services arrive. Do not start a device when opening the window. At narrow widths move secondary actions to a keyboard-accessible menu. Stop must stay visible. Show the real active part, performed position, tempo and meter. Show variable tempo honestly when an instantaneous value is unavailable. Follow the performance clock through repeats. Keep loop scope fixed until the next Play.
- **03b** The [document strip](../../apps/desktop/src/workspace/DocumentTabs.tsx) shows the title and dirty state, with Save, Close and a keyboard-accessible menu. [Check overflow and drag order](../../apps/desktop/test/document-tabs.chrome.ts) with duplicate names. Track buttons appear in the strip when the inspector and Global view are both hidden.
- **03c** [Independent documents](../architecture/15-desktop-ui.md#open-scores-in-one-window) share one connection. Each keeps its own history, caret and pending work. Reopening a project selects the existing tab. Preserve the [close and failure checks](../../apps/desktop/test/document-safety.chrome.ts) when extending storage.

**Linux checkpoint.** [Set the preview speed](../compatibility/practice-speed.md) for a single open score and verify both guitars against the same sample clock. [Follow the preview display](../../apps/desktop/README.md#follow-the-preview-display). [Open and switch scores](../../apps/desktop/README.md#work-with-several-scores) on Linux. Additional transport tools and macOS shortcut qualification remain open.

### UI-04

**Editing palette.** Own [Palette.tsx](../../apps/desktop/src/workspace/Palette.tsx), [Icons.tsx](../../apps/desktop/src/workspace/Icons.tsx) and palette styles. Route existing actions through the [editor queue](../../apps/desktop/src/editor/editor.ts).

**Written beats on Linux.** [Select attacks or rests](../../apps/desktop/README.md#select-written-beats) with Shift and the horizontal arrows or drag in one staff and voice. The [mounted checks](../../apps/desktop/test/beat-selection.chrome.ts) distinguish this highlight from explicit whole bars. The [editor checks](../../apps/desktop/test/beat-selection.test.ts) cover exact onsets, reversal, read cancellation and the 16-bar limit. Keep the chosen chord member and the previous clipboard.

**Selection edits on Linux.** [Copy an event, clear beats 2–4 or mark a passage](../../apps/desktop/README.md#edit-a-passage). Verify that the first attack, the next bar and other voices keep their identities. The [passage checks](../../apps/desktop/test/passage-edit.chrome.ts) hold the pointer through an editing chord, then release and check one fresh Clear and one Undo. The [visibility checks](../../apps/desktop/test/technique-keys.chrome.ts) exercise covered targets, a visible edge and replacement after a redraw. [Tab transfers](../../apps/desktop/test/passage-tabs.chrome.ts) use a separate window clipboard. The [imported chord test](../../apps/desktop/test/import-voice-passage.chrome.ts) follows one member of a tied chord in voice 4 from bar 16 into bar 17. It checks both highlights against the actual notes and frets, cancellation at an occupied target, one confirmed change, Undo, Redo and a saved reopen in a fresh session process. Multi-voice selection, insertion that shifts later events and splitting events at bar lines remain open.

[Check Bar Duration](../../apps/desktop/README.md#check-bar-duration) reads written pages in bounded windows. Keep the [first gap](../../apps/desktop/test/bar-duration.chrome.ts) distinct from a written rest and discard results when the active score changes.

**04a** Replace the four-column rhythm grid and two-column technique list with eight aligned positions across the main symbol rows. Keep wider actions and short rows. Separate groups with thin rules. Preserve Staff and TAB input, navigation and keyboard shortcuts. The editing tools must stay reachable when the palette is shorter than its contents.

| Order | Group | First action or dependency |
| --- | --- | --- |
| 1 | Voices 1–4 | Show the active voice and matching caret. Enable switching only for supported target voices. |
| 2 | Multiple voices | Require explicit selection scope and validated cross-voice edits. Test independent rhythms and Undo. |
| 3 | Layout editing | Adjust measure and beat spacing without changing musical time. Decide which overrides persist before enabling Save. |
| 4–5 | Lyrics and Chords | Give each a wide action. Require text placement and chord-symbol data respectively. Adding another tone remains a distinct action. |
| 6 | Measures | Group clef, key, meter, rhythmic feel, bar lines, repeats, endings, directions and octave signs. Verify playback order after a repeat edit. |
| 7 | Notes | Start with whole through thirty-second notes, dot and rest. Add shorter values, double dots, tuplets, ties, explicit spelling, dynamics and hairpins through their musical commands. |
| 8 | Playing techniques | Start with Let ring, Palm mute, Dead note, Staccato, Accent, Heavy accent and Tenuto. Extend separately to bends, slides, vibrato, legato, harmonics, picking and ornaments. |
| 9 | Notation | Group diagrams, section marks, text, timers, stem direction and beams. Verify their attachment through measure copy and deletion. |
| 10 | Automation | Order tempo, master level and pan, then track level and pan. Require the corresponding timeline and playback owner for each. |

**04b** For each symbol record its musical target, accessible name, shortcut if assigned, tooltip, pressed state, availability and command. Preserve the place of an unavailable action with a disabled state and an explanation. Record the missing operation against its group when reporting UI-04 progress. For a symbol with options, preview the choice, dismiss with Escape or commit once. Keyboard navigation must work without hover.

The [single-tone keyboard checks](../../apps/desktop/test/technique-keys.chrome.ts) cover Let ring and Dead note. Keep those actions bound to the selected tone across redraws. For a selected passage, check every tone before changing any mark. A rest contributes time and receives no mark.

**04c** Deliver missing musical operations one family at a time. For each, check Rust validation, projection, editing, copy, Undo, Save and reopen. Record performance and import support separately. A multi-voice operation must respect the current [measure restrictions](../../apps/desktop/session/src/measures.rs). Test the [marked chord](../../tests/fixtures/import/articulation/mixed.gp) on Linux. Clearing the lower Dead stroke restores its fret while the upper Heavy accent stays in place. A disabled control cannot submit an edit.

**Linux checkpoint.** [Use the editing palette](../../apps/desktop/README.md#use-the-editing-palette). [Short values, dots and eighth-note triplets](../../apps/desktop/README.md#enter-an-eighth-note-triplet) use the existing duration command. The new actions work on one written event or the next input step. [Written dynamics](../../apps/desktop/README.md#write-a-dynamic) use one staff position per attack. [Tie two notes](../../apps/desktop/README.md#tie-two-notes) within a voice, including across bar lines. [Choose or add one guitar voice](../../apps/desktop/README.md#write-in-a-second-voice) at a time. Hairpins, custom tuplet groups, simultaneous cross-voice editing, lyrics and automation remain open.

### UI-05

**Song and Track inspector.** Own [Inspector.tsx](../../apps/desktop/src/workspace/Inspector.tsx), [TrackButtons.tsx](../../apps/desktop/src/workspace/TrackButtons.tsx) and inspector styles.

- **05a** Put Song before Track. Keep tab selection explicit and keyboard accessible. Group score facts, notation and mastering separately from instrument, tuning, sound and interpretation. Tab, arrows, Home and End must allow inspection without moving the caret. Preserve the distinction between written pitch, sounding pitch, unpitched stroke and fingering. A track change updates every displayed fact without an Undo step.
- **05b** Start editable metadata with a title. Follow with artist and credits. Define fields in the project model, validate a typed edit, project the accepted value to tab, inspector and page, then verify Undo, exact retry, old records and reopening. Do not write a generated display label into the score. For tuning and capo, expose the choice of preserving fingering or pitch and refuse impossible changes atomically. Mastering requires a real sound path.

**Linux checkpoint.** [Inspect the score and track](../../apps/desktop/README.md#inspect-the-score-and-track). [Edit song information](../../apps/desktop/README.md#edit-song-information) covers the title, artist and music credit. [New electric guitars](../../apps/desktop/README.md#start-an-electric-guitar-score) offer six through nine strings. [Change an electric tuning](../../apps/desktop/README.md#retune-an-electric-guitar) with a 24-fret neck and an explicit choice of keeping frets or pitches. [Set or remove a full capo](../../apps/desktop/README.md#set-a-capo) with either fingering policy. Partial capos and mastering remain open.

**05c** [Step all strings together](../compatibility/electric-tuning.md#move-all-strings). Exercise both directions with crossed strings and the two pitch limits. For future partial capo editing, test a full capo at fret 2 with a partial capo at fret 5 on strings 1–3. Sound open strings 1–3 five semitones higher and all other open strings two higher. Verify the same string numbers in the inspector, heading, playback and reopened project before enabling the action.

### UI-06

**Track overview and mixer.** Own [GlobalView.tsx](../../apps/desktop/src/workspace/GlobalView.tsx), [overview.ts](../../apps/desktop/src/workspace/overview.ts) and overview styles.

- **06a** Align instrument icons, names, track colors, numbered columns and a master row. Add section markers when the score supplies section data. Keep track focus, selection, caret and playback distinct. Preserve current shared preview controls. On the duo, change a note in one part, duplicate a whole measure across both, then undo. Use a separate original four-track case with 33 measures for row alignment and map density. A drawing-only fixture proves geometry only. Show the all-track scope even when a part is hidden.
- **06b** Keep the detailed grid aligned with the sheet window of up to 16 bars. Add a bounded Rust overview of activity keyed by session, revision, part and measure. Navigate 1 → 17 → 256 without engraving 256 measures. Distinguish an unloaded cell from a rest or empty space. Delete a bar outside the old page, undo and reject an older overview reply. Changing track order uses a separate command. Copying an entire selected track remains open.
- **06c** Audition per-track mute, solo, volume and pan only after [preview](../../apps/desktop/session/src/preview.rs) carries part identity to the [output](../../apps/desktop/src/playback/transport.ts). With simultaneous equal pitches, muting one guitar must leave the other audible. Test Stop, loop wrap, shared level and restoration without changing project history. Persistent mixing, EQ and mastering depend on [A4](audio.md#a4), [P2](project-and-mcp.md#p2) and [S5](editor.md#s5). Gain and pan automation remain proposed in [M2.4](production.md#m24).

**Linux checkpoint.** [Read the track map](../../apps/desktop/README.md#read-the-track-map). [Jump across a song](../../apps/desktop/README.md#jump-across-a-song) uses bounded per-track activity and checked navigation. [Mix the preview](../../apps/desktop/README.md#mix-the-preview) covers per-track mute, solo, volume and pan. [Section markers](../../apps/desktop/README.md#mark-a-section) identify written bars on the sheet and map. [Add, move and delete guitars](../../apps/desktop/README.md#manage-guitar-tracks) in the existing project. Persisted mix settings remain open.

[Section navigation](../../apps/desktop/test/section-navigation.chrome.ts) uses written marker positions and a checked view of bars outside the current drawing. Test the next and previous shortcuts with the map hidden. Select a written section without changing the playback range already in use.

### UI-07

**Score page and typography.** Share the layout contract from UI-02. Coordinate with UI-05 for metadata. Own the page presentation and notation adapter changes in a separate turn from UI-02.

- **07a** Lay out paper, margins, system spacing, track labels, tuning, tempo, rehearsal marks and bar numbers using available score data. Keep standard notation above aligned TAB. Test a blank score, dense chords, accidentals and ledger lines at each zoom. Use a layout fixture for a long title until the metadata edit is available. Keep note hit areas, the playhead and the credit clear of headers.
- **07b** Show title and credits from the same accepted fields as the inspector. Verify long and missing values on the first and later pages. Confirm identical pitch and bar identity after changing display mode. Treat printing and pagination as separate output checks under the [renderer decision](../adr/0008-editor-renderer.md).

**Linux checkpoint.** [Read the start of the score](../../apps/desktop/README.md#read-the-start-of-the-score). The first system identifies the active track, fretted tuning and available tempo. The heading follows the visible window in both layout modes. The renderer still owns spacing within the staff and the numbers above systems. Click a [rehearsal label](../compatibility/sections.md) at the start of a measure to edit it without moving the note cursor. The document strip, inspector and first system share the [accepted credits](../compatibility/song-information.md) from UI-05b. Pagination and printing remain separate.

### UI-08

**Verification from the first change.** Extend the [mounted harness](../../apps/desktop/test/chrome.ts) alongside each delivery. Keep expected rectangles and musical values independent of production constants. A screenshot measures placement. Drive the corresponding gesture and inspect the Rust result to establish behavior.

| Case | Check | Failure to catch |
| --- | --- | --- |
| Wide and compact | Capture 1668 × 1014 at 2×, 1440 × 900, 1280 × 800, 1024 × 800 and 720 × 480 at 1×. Check 100%, 125% and 200% zoom. | Overflow, inaccessible controls, focus theft or a detached measure label |
| Same note in two views | [First keys](../../apps/desktop/README.md#try-this-first), then a linked click after a late layout. Try fret 23 on the ordinary 22-fret guitar. On Electric 9 accept fret 24 and refuse 25. | A second note, a stale write, a partial edit or an extra Undo |
| Pending input | Enter the first digit of fret 12. Hide its target during preview. Try navigation, then deliberately finish or cancel. | Silent commit, invisible change or key repeat from a retired control |
| Project and import | Open [two guitars](../../tests/fixtures/import/tracks/duo.gp), cancel a second import, save and reopen in a new process. | Lost edits, leaked worker, stale selection or history shared across sessions |
| Performance | Compare the same build profile, fonts, browser and machine before and after the change on 8 bars and both ends of 256 bars. Record median, p95 and maximum key-to-paint time and the number of live drawings. | A full-score render per keystroke, unbounded allocations or a layout per playback tick |

**Run from the application root.** Use the [desktop prerequisites](../../apps/desktop/README.md#set-up-once) and original fixtures. Start with the focused pair for UI-01. Run the full desktop checks on the settled change.

```sh
npm test -- apps/desktop/test/frame.test.ts apps/desktop/test/panels.test.ts
npm run test:chrome -- apps/desktop/test/workspace.chrome.ts
./scripts/check-desktop.sh
npm run test:chrome
```

For layout or rendering changes also run `npm run build && node apps/desktop/test/cost.ts`. Compare three runs per revision on the same fixtures. Investigate a consistently higher p95 before delivery. Collect drawing lifetime evidence separately. After repeated page changes and Stop, only the current editing drawing should remain installed. Follow the [common checks](../../AGENTS.md#verification) for the affected packages and the [native checks](../../apps/desktop/README.md#check-it) for window behavior. Record the revision, OS, window size, pixel ratio, zoom, fonts, fixture, expected result, actual result and untested cases. Capture ordinary, selected, focused, disabled and overflow states. Use isolated projects and software output for portable tests.

Record Chrome, Linux WebView and macOS WebView on Apple Silicon separately. Continue portable work on Linux. The [import worker](../../apps/desktop/session/src/import_jobs.rs) currently runs only on Linux. Mac import requires a supervised worker, its packaged dependencies, cancellation and shutdown checks. Built-in scores can exercise the Mac window independently. Keep [D-03, D-04 and D-11](../development.md#decisions-and-failure-responses), native keyboard behavior, app identity, signing, hardware and plugin qualification explicit.

## Completion rule

For each change, show the first passing musician action, a meaningful failure control and regression evidence. Document unsupported commands and platform limits. Have an independent reviewer check the exact tree. Deliver each completed task to current main immediately under the [delivery rule](../../AGENTS.md#deliver-completed-features), verify its remote commit and update the [work queue](../development.md#desktop-ui-work-queue). Keep unfinished work isolated. A delivered frame does not complete the underlying editor, audio or storage packages.
