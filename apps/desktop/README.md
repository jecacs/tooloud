# Desktop editor

The first window of Too Loud. It opens an empty guitar bar, takes notes from the keyboard and shows them as standard notation and TAB. Each open score has a Rust session with its own music and history. [What S2 proved and what is missing](../../docs/compatibility/s2-desktop-editor.md) is recorded separately.

The desktop can [play and save a supported score](#play-and-reopen-a-guitar-score). A scratch score lives only in this window until the first Save. A dot beside a tab title marks unsaved changes. Save each score you want to keep.

## Set up once

You need the [pinned Rust tools](../../rust-toolchain.toml), Node 22.18 or later and a network for the first download. Run this from the root of the repository.

```sh
npm ci
cargo fetch --locked --manifest-path apps/desktop/session/Cargo.toml
cargo fetch --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
```

Both session builds and the native application link against system SQLite. Install its headers and library for development. The native window also needs the system web view.

Run `./scripts/doctor.sh` from the repository root to check SQLite development metadata and desktop tools. On Linux it also checks the fixed executables used by import. `/usr/bin/prlimit` runs the bounded parser and `/usr/bin/node` runs the Guitar Pro reader. Node on PATH is used separately by the frontend build.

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

### Move a local Linux build

From the repository root, stage a no-bundle executable and its matching worker into a new directory. Select both from the same source revision, target and release profile.

```sh
./scripts/stage-import-runtime.sh \
  apps/desktop/src-tauri/target/release/too-loud \
  apps/desktop/session/target/release/import-worker \
  "$PWD/too-loud-local"
"$PWD/too-loud-local/too-loud"
```

The directory can move as a unit. Its `import-runtime` subdirectory contains the worker, the GP adapter, the pinned alphaTab core module and the upstream license files. Keep those files beside the application even when starting it from a different working directory. The script can also stage a matching `session-stdio` for headless development checks. The local copies use the [same alphaTab terms and source](../../THIRD-PARTY-NOTICES.md#desktop).

For a custom target directory, build both executables there and give the staging script their actual paths. The example uses a provisioned system WebView and a separate output directory.

```sh
build_dir="$PWD/local-target"
npm run build
cargo build --manifest-path apps/desktop/session/Cargo.toml \
  --target-dir "$build_dir" --locked --offline --release --bin import-worker
cargo build --manifest-path apps/desktop/src-tauri/Cargo.toml \
  --target-dir "$build_dir" --locked --offline --release --bin too-loud
./scripts/stage-import-runtime.sh "$build_dir/release/too-loud" \
  "$build_dir/release/import-worker" "$PWD/too-loud-custom"
```

The window uses the system WebKitGTK and SQLite libraries. The worker needs `/usr/bin/prlimit`, and GP import also needs `/usr/bin/node`. If the GP reader or its module is missing, the GP import reports the unavailable reader and MusicXML continues through the Rust parser. A missing worker prevents both imports. The ordinary development commands use the default checkout target paths. Bundling, signing, installation and native Apple Silicon qualification have separate checks.

## Work with several scores

Enter fret **5** on the first guitar. Click **+** and enter **7** on the new guitar. Select the first tab and undo once. Return to the second tab to check that fret 7 is still there. Even tabs with identical titles keep their own history, caret, selection, zoom, layout and scroll position.

- **Examples**, an accepted import and a project from the library each open a tab. Opening a project that is already here selects its existing tab. Switch away and back to finish a two-digit fret. The switch stops preview. Some dialogs and pending decisions must finish before switching.
- Click a title to select its score. Drag a tab to reorder it. When the strip fills, use **Earlier tabs** and **Later tabs**. With focus in the tab list, use Left, Right, Home or End. Right-click a title or press **Shift+F10** for **Save**, **Close** and **Close all**.
- A dot indicates changes. Save or close from the tab. **Cancel** during the sequence of close questions keeps all tabs open. Requested saves run before discards. If a save fails, the scores stay available. Resolve an unknown result with the displayed check action before retrying the operation.
- Closing the last score or using **Close all** leaves an empty guitar. Closing the native window exits after resolving all documents. Save before refreshing a browser page. Tabs and undo history last for this window. Reopen saved work from the library after restarting.
- If the native window loses its editor page, close the window and choose **Close for Recovery**, or open **Window → Window Recovery…**. **Cancel** keeps the window and its documents. Recovery close waits for the current project action and releases the library so it can offer recoverable work when you reopen a project. Unsaved scratch scores are lost if you confirm. Save through the ordinary Close dialog while the editor still responds.

Copied [written beats](#edit-a-passage) can travel between tabs in the same window. The clipboard for whole bars belongs to one score. Each project keeps its own preview mix. Master level and the surrounding panes belong to the window.

## Score workspace

The editor starts with one empty guitar. [Open more scores](#work-with-several-scores) in the row below the toolbar. Use the three pane controls at the top left, in order, to show or hide **Editing palette**, **Global view** and **Inspector**. Tab follows the same order. Blue marks an active control. The highlighted number identifies the current voice. In a narrow window some panes start closed so there is still room to write. The document strip keeps the active score, example chooser, import, Save and library actions together.

From the score, press **F2** for the palette or **F8** for Global view. Press **F5** for Song or **F6** for Track. Press the same key again to hide that pane. Switch directly between Song and Track with the other key. Reopening the inspector with the toolbar restores its last page.

- Use the top row for history, zoom, bar navigation, Play, Stop and looping. The display reads the quarter-note rate from the Rust timeline. A changing rate has no single numeric value.
- Use the palette for note length, a dot, a rest, pitch and position changes. The staff and TAB buttons change where input goes. They preserve the linked notation and fingering.
- The inspector has **Song** on the left and **Track** on the right. [Inspect the score and track](#inspect-the-score-and-track) without moving the caret.
- Choose a numbered cell in **Global view** to move the edit caret. Arrows move between map buttons. Press Enter to navigate. The map shows the currently loaded measures only. Use the window arrows or the Bar field for a longer score. Piano staves share one track.
- The volume and mute controls affect the local MIDI preview. They stay with this window. They make no project edit and change no instrument or export setting.

For a populated example, choose **Guitar riff, 256 bars**. Try changing the active bar, toggling a pane and zooming. Confirm that the caret still addresses the same beat after each view change. The [workspace checks](../../docs/compatibility/score-workspace.md) cover the component and geometry contracts.

On Linux desktops with floating scrollbars, reviewing an import temporarily hides the sheet's scrollbars. Opening the project library does the same for the palette. Scroll over the exposed area with the wheel, or close the panel to drag the scrollbar again. See the [panel scrolling checks](../../docs/compatibility/score-window-corrections.md#scroll-the-score-while-a-panel-is-open).

## Inspect the score and track

**Track** opens selected so you can check tuning and fingering immediately. Select **Song** to see project status, track count, length, meter and position. With either tab focused, use Left or Right to switch, Home for Song and End for Track. Tab enters the selected page. These are inspection actions and leave Undo and the musical cursor alone.

Try **Guitar duo, 20 bars**. On the first note of Guitar 2, type **2** then **Enter**, followed by **Alt+Down**. Track shows F♯5 written and F♯4 sounding at string 2, fret 7. A Dead note keeps its fingering and reports an unpitched stroke. The [window test](test/inspector-layout.chrome.ts) follows one linked selection through both pages and back through Undo.

## Edit song information

Choose **Song** in the inspector and select **Edit song information**. Enter a **Title**, **Artist** or **Music by** credit. **Apply** changes all three together. The title appears in the document strip and the first system carries the accepted credits. **Cancel** or Escape leaves the score alone. An empty field removes that line. To keep the result in a project version, use **Save** after Apply.

Try the second beat of Guitar 2 in **Guitar duo, 20 bars**. Apply a title and an artist. Use Undo once to remove both and Redo once to restore them. The same tone remains selected. Move to bar 17 and back to bar 1. The title stays in the tab and returns on the sheet.

Use one line per field, without spaces at the ends. Each accepts up to 160 Unicode scalar values. A rejected edit keeps the draft for correction. If the score changes while you edit, copy text you need before choosing **Reload current information**. If the reply is lost, **Check Apply result** checks the original operation. Finish the current fret or project decision and stop preview before editing credits.

Read the [project compatibility notes](../../docs/compatibility/song-information.md) before opening a project with an earlier build. Import still leaves these fields empty.

## Read the track map

**Global view** aligns instrument symbols, track names and numbered measures. Follow the colored rails to identify parts. Keyboard focus, the editing location, a selected passage and the moving playback line are distinct. Select a measure number to target the shared grid or a track cell to move to that track and bar. This detailed grid follows the current sheet window of up to 16 measures. Longer scores also have a [whole-score activity map](#jump-across-a-song).

**Master** holds the shared MIDI preview mute and level. Use the [track controls](#mix-the-preview) beside each instrument to hear a part on its own or balance the ensemble. Listening controls leave the project and Undo history alone. The [map checks](test/overview-layout.chrome.ts) use the built-in duo for real interaction and a separate four-part layout fixture for scrolling.

## Mix the preview

Open **Guitar duo, 20 bars** and start MIDI preview at bar 1. Both guitars play the same open E. Only Guitar 2 plays the next note. In **Global view**, press **S** on Guitar 1 and listen again. The first note remains and the next one is silent. Press **S** again to hear both parts.

| Track control | What you hear |
|---|---|
| **M** | Mute this part. Unmute to restore its previous volume. |
| **S** | Hear only the soloed parts. You can solo several parts. Mute still silences a soloed part. |
| **Vol.** | Change the level from 0 to 100%. The value button resets it to 100%. |
| **Pan** | Balance the part between left and right. The value button returns to center. |

Use Tab to reach a control, the arrow keys to adjust a slider and Enter or Space to operate a button. Try panning the two guitars to opposite sides and changing their levels during a loop. The **Master** row controls the combined output.

Each track starts unmuted at 100%, centered, with Solo off. Settings follow the part when you switch tracks, edit, hide the pane, stop or restart playback. They last for the open session. Reopening a saved project starts with fresh track settings. Master retains its window setting. See [playback and limits](../../docs/compatibility/score-workspace.md#track-preview-mix).

## Mark a section

Open **Guitar duo, 20 bars** and choose the second bar on either track. In the editing palette, choose **Section marker**. Enter **Verse** in **Name** and choose **OK**. The mark appears at the start of that measure on the sheet and on the track map. Switch guitars to see the same mark. You can label an empty measure.

Return to the first bar. Point at **Verse** on the sheet to highlight the name in blue. Click it once, change the name to **Bridge** and choose **OK**. The second bar changes while the note cursor stays in the first. If two bars say **Verse**, only the one you click changes.

- To use the keyboard, Tab to the section on the sheet and press Enter or Space.
- Choose **Remove** to clear a mark. **Cancel** or **Escape** leaves the saved text alone. Use Undo and Redo for applied changes.
- Use up to 32 Unicode characters on one line without surrounding spaces. Long labels can be shortened on the sheet. Use the map or the dialog to read the full text.
- On **Guitar riff, 256 bars**, mark bars 1, 17 and 256. On the whole-score map, point at a mark or use the keyboard to inspect it. Click, Enter or Space takes you to the chosen bar and track.

Marks stay with their measures when earlier bars are inserted. Save the project to keep them. Read [section storage and editing](../../docs/compatibility/sections.md) before opening the project in an older build.

## Jump between sections

With the score focused, press **Ctrl+Alt+Right** on Linux or **Option+Command+Right** on macOS to go to the next section. Use Left with the same modifiers to go back. A jump uses the next or previous marked bar in written order, even when two names match or Global view is hidden. At the ends, the cursor stays put. The operating system may reserve a key combination.

In the detailed Global view grid, double-click a marked bar number to select that section. With markers at bars 1, 5 and 17, double-click 5 to select bars 5–16. The last section ends at the end of the score. The existing limit of 64 selected bars applies. Check the displayed track scope before editing. Selecting a section does not start a loop.

## Jump across a song

Choose **Guitar riff, 256 bars**. In **Global view**, find the thin colored lanes above the detailed grid. The outline shows the bars on the sheet. Point at a lane to inspect the track, bar and counts. Click bar 17 to bring bars 9–24 onto the sheet. Click the last bar to reach 256, then the first to return. In **Guitar duo, 20 bars**, click bar 17 in the lower lane to go directly to Guitar 2.

Tab to **Whole-score activity**. Left and Right inspect bars, Up and Down inspect tracks, and Home and End inspect the first and last bar of the displayed overview. Enter or Space goes to the indicated track and bar. Inspecting leaves the score cursor alone. To select a range across all tracks, use the numbered columns in the detailed grid. Finish or cancel an unfinished fret before jumping outside the sheet window.

Each overview page holds up to 256 bars and 4,096 track cells. Larger scores have separate overview page controls. These browse the map without changing the sheet. A rest counts once and a chord contributes one note per tone. Empty space contributes nothing. If the summary cannot be loaded, the detailed grid remains usable. **Retry overview** requests the current page again. See the [map checks](test/whole-score-map.chrome.ts) and the [read limits](../../docs/compatibility/score-workspace.md#whole-score-activity).

## Use the editing palette

On a wide window the first rhythm row places seven written lengths from whole to sixty-fourth and the rest in eight columns. The next row has both dot controls, Triplet and the 128th note. Narrower palettes wrap into shorter rows. Scroll within the palette to reach lower groups. Point at a symbol for its name. Keyboard Tab moves only through available actions.

The highlighted voice number matches the editing caret on a supported guitar. On a supported guitar, use the numbered buttons to [select or add a voice](#write-in-a-second-voice). Simultaneous editing across voices, spacing tools, Lyrics and Chords, and reserved notation, effect and automation symbols are disabled. Their hints explain availability. Use the existing Staff or TAB input, rhythm, note and movement tools. In **Playing techniques** choose Let ring, Palm mute (P.M.), Dead note, Staccato, Accent, Heavy accent or Tenuto for a selected tone. Clear its active mark before changing techniques. The [palette checks](test/palette-layout.chrome.ts) cover a scrollable window, an imported chord and Undo.

With the sheet focused, select a fretted note and press **I** to let it ring or **X** to make it a dead note. Press the same key again to clear the mark. On a chord, check the selected string in Track before applying the mark. To switch techniques, clear the existing one first. The keys require a visible tone and a finished fret. They leave a whole-bar selection unchanged.

## Write in a second voice

In **Guitar duo, 20 bars**, choose the second guitar in **Track**. At the top of **Editing palette**, a plus beside a number offers to create that voice. Select **4+**. This adds one empty voice and selects it. Voices 2 and 3 remain unused. Move to string 2 and enter **3**. The first voice keeps its open high E.

Use **1** and **4** to switch between the two parts of the rhythm. The number and the editing caret use amber for 1, green for 2, pink for 3 and purple for 4. Inactive notes and rests appear gray in the staff and TAB. Shared symbols needed by the current voice keep their normal weight. The blue highlight still identifies the selected music. Switching voices keeps the written position when possible and adds no Undo step. Creation and note entry are separate edits. To work on a tone from another voice, choose that voice first. Beat selections stay in one voice. Whole-bar commands cover every eligible voice, including silent ones.

Finish a pending fret or choice, clear any selection and stop preview before changing voices. A track change keeps the voice number if it exists on the destination staff. Otherwise a supported guitar opens on voice 1. See the [linked voice checks](test/voice-window.chrome.ts).

## Tie two notes

In a blank guitar score enter **0**, **Right**, **0**. Select the first open string on the staff or in TAB. Choose **Tie** in Rhythm or press **T**. The two quarters now sound as one sustained note. The arc appears in both views and each fret remains selectable. Press **T** on the first note again to separate the attacks. Undo restores the connection.

- A tie goes from the selected tone to a matching pitch at the start of the very next event in the same voice. To tie across a bar line, end the first tone at the bar line and begin the next one there. A rest or a gap breaks the connection.
- A matching tone on the same string takes priority. Otherwise the destination must be unambiguous. A different fingering can play the same pitch. Tying a chord tone leaves the other tones free to attack again. If several tones share a staff head, use TAB to select the individual strings.
- Select the middle note of a chain in the staff or TAB. Choose **Remove tie from previous note** to separate it from the previous tone, even across a page boundary. **Tie** or **T** still changes only its link to the next tone. Remove a tie before changing the pitch or rhythm in a way that would break it. Dead notes and percussion cannot be tied.

See [tie editing and storage](../../docs/compatibility/tie-editing.md) for whole-bar operations and older-reader limits.

## Write a dynamic

Open **Guitar duo, 20 bars**. Select the first open E on Guitar 2 in TAB or on the staff. In **Notes**, choose **ppp**. Play the opening and listen for the quieter second guitar. Change its mark to **fff** and play again. Press **fff** once more to remove the mark. Undo restores it in one step.

- Each of the eight buttons writes a mark on the current staff at the selected attack. A chord has one mark for all its tones. Button selection indicates an explicit mark at that position. Choose a level again on the next attack to print the same sign twice.
- A mark also affects later attacks until a new one takes over. The default playback level is **mf**. Changing the [preview mixer](#mix-the-preview) leaves the written dynamics alone.
- Finish a pending fret and clear any bar selection before writing. Writing or removing a mark requires a single voice on the staff. A voice-specific mark makes that position read-only, including any staff mark there.
- Copy and Paste carry the musical events. Staff markings stay at their written positions. If you delete a note, replace it with a rest or clear a measure, the marking can remain. Open that bar and find the position in the palette. Use the remove button beside an editable mark.

Save the project to keep the written dynamics. Read the [storage and playback notes](../../docs/compatibility/written-dynamics.md) before switching to an older build.

## Check bar duration

Focus the score and press **F4**. The report identifies the first incomplete written bar, track and voice. On an instrument with several staves, check the staff as well. Choose **OK** or press **Escape** to return to the same position.

A written rest occupies time. A chord occupies one rhythmic position, regardless of its number of notes. An empty bar or a gap between notes needs more music or an explicit rest. The check looks across the score, including other tracks and bars outside the visible window. It does not insert rests, move the caret or add an Undo step. The editor already rejects overlapping events and durations that would overrun a bar.

## Enter an eighth-note triplet

Open a blank guitar bar. In **Rhythm**, choose **Eighth** and then **Triplet**. Focus the sheet, enter fret **3**, press **Right**, enter **5**, press **Right**, enter **7** and press **Right** again. The caret reaches beat 2. Three equal notes have filled one quarter. Toggle **Triplet** again for regular eighths.

In empty time the controls set the next input step. On an existing note, chord or rest they change the duration of that event. A chord keeps its pitches and fingerings. A longer value that would overlap the next event is refused. Undo reverses an accepted change in one step.

| Control | Effect |
|---|---|
| A note from Whole through 128th | Choose a base and clear its dots and tuplet ratio. |
| Longer or shorter, also `+` or `-` | Step through the eight bases, retaining the modifiers. |
| Dotted, also `.` | Use one dot. Press again to clear it. |
| Double-dotted | Use two dots instead of one. Press again to clear both. |
| Triplet | Fit three of this value in the time of two. Toggle off to return to the ordinary value. |

A double-dotted eighth lasts seven eighths of a quarter. A sixty-fourth and a 128th last one sixteenth and one thirty-second of a quarter respectively. A triplet applies to the current value only. Enter each member separately. Other tuplet ratios and automatic regrouping remain outside this control. The [rhythm checks](test/rhythm-tools.chrome.ts) follow exact positions, a marked chord, copying and saved versions. Existing import restrictions still apply. The session keeps exact rhythmic fractions. The drawing aligns supported written rhythms in staff and TAB. Spacing for irregular empty gaps can be approximate. The caret shows the exact position.

## Follow the preview display

The display shows the active instrument, the current bar and the total written length. At rest it shows the editing beat. During playback the bar follows the performed occurrence, even if the editing caret stays elsewhere. After the short startup lead the meter and quarter-note rate follow the music, including tempo changes between beats. Turn **Follow playback** off and let the duo reach bar 17. The reading stays at 4/4 even while your editing caret remains on bar 1. Hover over a shortened rate to read its exact value.

**Unmetered** means the bar has no time signature. A dash means that the meter is unavailable. At rest or when the [performance details](../../docs/compatibility/song-preview.md) are missing, a score with changing rates shows **Variable tempo**.

On a wide display the time reading uses the same sample clock as the playhead. It gives elapsed time in the full performance and total duration. Starting later in the score and wrapping a loop use that same timeline. The reading disappears on Stop or if a valid timing map is missing. In a compact window the display favors the instrument, position, scope and meter. The [display tests](test/transport-display.chrome.ts) exercise both supported test rates, loop boundaries, narrow windows and interrupted playback.

## Choose a zoom level

Click the percentage between the minus and plus buttons. A check shows the current scale. Move the pointer or press Up and Down to highlight another size. Click a value or press Enter to apply it. Escape closes the list without changing the score.

Choose 60%, 80%, 100%, 125%, 160% or 200%. The toolbar buttons and zoom keys use those same steps. Try selecting a note at 100%, changing to 200% and returning to 100%. The same note should remain selected on the staff and in TAB.

## Pan a fixed page

The sheet starts in flowing mode. The **Fixed page width** button next to **Larger** keeps a fixed engraving width while the surrounding panes open or close. The width setting belongs to this tab. It does not change the score or add an Undo step. The width is 1280 CSS pixels at 100%, 1600 at 125% and 2560 at 200%. Dense measures may need additional space.

Open **Guitar riff, 256 bars**, zoom to 125%, turn on **Fixed page width** and scroll the sheet across and down. Click the same tone on the staff and in TAB, then hide the inspector. The bar layout stays in place. Use the same switch to fit the available space again. The [page tests](test/page-width.chrome.ts) check linked selection, an unfinished fret and late drawings across changes of width.

## Read the start of the score

Open **Guitar duo, 20 bars** and switch between the guitars in **Global view**. Look just above bar 1 for the active track, its open strings and the quarter-note tempo. The strings follow the instrument order, starting at string 1. A capo appears only when fitted. An instrument without strings has no tuning line.

Zoom to 125%, switch to fixed page width and pan. The heading travels with the paper. Click the same note on the staff and in TAB. The [heading checks](test/score-heading.chrome.ts) cover the first window and the move to bar 17, where the heading drops out. Return to bar 1 to see it again.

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

## Start a four-string bass score

Choose **Bass, 4 strings** in **Open a score**. [Try the four open notes](../../docs/compatibility/standard-bass.md) and compare the written octave with the sounding one. The lowest TAB string plays E1.

## Start an electric guitar score

Choose **Electric guitar, 9 strings** under **Open a score**. Each electric guitar preset opens eight blank bars in 4/4 with one sharp, **24 frets** and no capo. The ordinary six-string guitar remains the 22-fret starting score. On an electric guitar enter **2** then **4** on string 1 to play E6 at fret 24. The staff shows E7.

| Preset | Sounding pitches, string 1 first |
|---|---|
| Electric 6 | E4 B3 G3 D3 A2 E2 |
| Electric 7 | E4 B3 G3 D3 A2 E2 B1 |
| Electric 8 | E4 B3 G3 D3 A2 E2 B1 F♯1 |
| Electric 9 | E4 B3 G3 D3 A2 E2 B1 F♯1 C♯1 |

Click the bottom TAB line and enter **0**. The ninth string sounds C♯1 and appears as C♯2 on the staff. Select the same tone from either view. To try two ways of playing F♯1, enter an open note on string 8 and press **Alt+↓** to move it to fret 5 on string 9. Undo returns it to string 8. The Track inspector shows the tuning. Save and reopen to keep the instrument and fingering.

The nine-string limit applies to instruments explicitly marked as electric guitars. The [project codec](../../crates/project-io/src/codec.rs) keeps the existing representation for generic fretted instruments and writes a distinct electric guitar variant. Older builds can refuse these new projects. This local score choice uses the existing preview sound. The tuning dialog applies to electric parts. These presets do not extend the [guitar import profile](../../docs/compatibility/import-modern.md).

## Set a capo

Enter **0** on string 1 of a standard guitar. Under **Track**, select **Edit capo** and set **Capo fret** to **2**. Use **−** and **+** to move the draft one fret at a time. The diagram shows the physical fret and the clamp across all strings, with string 1 at the top. TAB numbers start at the capo, so a 22-fret neck now reaches relative fret 20. Enter **0** to remove the clamp. The project changes only after you confirm a fingering policy.

| Choose | Result for that high E |
| --- | --- |
| **Keep the Fingering** | The note stays on string 1 at relative fret 0. It now sounds F♯4. |
| **Adjust the Fingering** | The note still sounds E4. Choose string 2 at relative fret 3 when asked, then confirm. |

Use **Undo** before trying the other choice. A note that still fits stays on its original string when preserving pitch. If the remaining strings cannot accommodate the music, the change is refused as a whole. Enter **0** to remove the capo. The open pitches shown for the guitar are its tuning at the nut. Changing the capo leaves this tuning and the physical neck unchanged. See [setup limits](../../docs/compatibility/electric-tuning.md#full-capo).

## Retune an electric guitar

Choose **Electric guitar, 6 strings** in **Open a score**. Click the bottom string in TAB and enter **0**. Click the tuning above the score or the tuning strip in **Track**. Choose **Drop D** from the preset list. Use one of the two buttons at the bottom of the **Tuning** window to confirm the change.

| Button | Result for the original open low E |
|---|---|
| Keep the Fingering | String 6 stays open. It now sounds D2 and appears as D3 on the staff. |
| Adjust the Fingering | The note stays at E2 and appears as E3. String 6 now plays it at fret 2. |

Use Undo on the toolbar to try the other button. If an original string can no longer play a note, choose a new string from the offered fingerings and confirm with **Adjust the Fingering**. If no fingering works, the editor leaves the project unchanged. A tuning that would break a tie or force two chord tones onto the same string can also be refused.

- To move the entire tuning, expand **Detail**. Use the down or up arrow above the pitch fields. Each click moves every string by one semitone. Select **♯** and lower standard tuning once to get **D♯2 G♯2 C♯3 F♯3 A♯3 D♯4** in the summary. Use **♭** to see the same pitches with flats. Only confirmation writes an edit.
- Set each open string to a **sounding** pitch with octave, such as **D2**, **F#1** or **Bb1**. Use the arrows on a numbered row to change that string by a semitone. **Standard** restores the starting tuning for this string count. The flat and sharp buttons change spelling without changing pitch.
- The **Strings** summary reads from the last string to the first. **Detail** shows the numbered rows with string 1 at the top. Use the play buttons to hear a string or the tuning before confirming. Opening the window alone starts no sound.
- Either confirmation changes the active guitar in one edit. **Cancel** or **Escape** leaves the score alone. Save the project to keep the change.
- An older 22-fret electric score keeps its saved neck when opened. A tuning change moves it to 24 frets while preserving its capo. With no capo, confirming unchanged tuning also upgrades the neck. With a capo fitted, unchanged tuning preserves the original 22 frets. Undo reverses an applied change.

Read [tuning and compatibility](../../docs/compatibility/electric-tuning.md) for pitch limits, copied bars and older builds.

## Manage guitar tracks

Select **+** beside the **Global view** heading or open **Track actions** in the **Track** inspector. Choose **Guitar preset**, then **Add guitar**. A blank track opens in the same score, with the same bars, sections and tempo. Use the standard six-string guitar or an electric guitar with six to nine strings. For a bass, select **Bass, 4 strings** and choose **Add bass**. You can have up to eight guitar and bass tracks in total.

To change a guitar from the map, select its track name first. On the active row, open the actions button beside the name or right-click the name. The dialog identifies the target. You can also focus the row action and press **Enter**. Finish any bar drag before opening track actions.

- **Move up** and **Move down** move the selected track by one row. Follow its music and listening settings in **Global view**.
- **Delete track** asks you to confirm the named track. **Cancel** or **Escape** keeps the music. **Delete** removes that track's music across the entire song, including bars outside the window. Other tracks keep their bars. The last track cannot be removed.
- **Undo** restores the deleted music. Its listening controls start at their defaults. Mute, solo, volume and pan are preview settings.

Use these controls on a score of supported guitars and basses in written order with no audio tracks or media. Finish the current selection or edit and stop playback first. If an answer is lost, use **Check edit result** to resolve that same action. [Track and voice behavior](../../docs/compatibility/track-editor.md#changing-the-guitar-ensemble) covers save, recovery and older builds.

## Edit two guitars

For a [wide workspace check](../../docs/compatibility/score-workspace.md#wide-and-compact-windows), set the score to 125%, open all three panes and select **Song**. Switch to **Track** to follow the selected note. Hiding and restoring the palette should leave the same note selected on both staves.

1. Choose **Guitar duo, 20 bars** from **Open a score**. For a one-bar Linux import with the same opening, choose **Import score…**, select [duo.gp](../../tests/fixtures/import/tracks/duo.gp) and accept its review.
2. Select the first bar of **Guitar 2** in **Global view**. Click its first open string in TAB and type `2`, then Enter. The linked head rises to F♯. Guitar 1 still starts on E. Play the score to hear both parts and the next open E on guitar 2.
3. Switch between the guitars in the **Track** inspector. A track change has no Undo step. The [track editor](../../docs/compatibility/track-editor.md) keeps both parts on one grid. The [window controls](../../docs/compatibility/track-window.md) distinguish the active part from the all-track preview.
4. Select the first bar number in the lower map. Choose **Edit → Duplicate**. Both parts gain an independent copy of the bar in one Undo step. Save, close the project and reopen it from the library to continue working with both guitars.

**Whole-bar actions affect all tracks.** A note, a fret or a written rest edited on the sheet belongs to the active part. The bar menu changes the shared grid. Replacing occupied bars requires confirmation even when only a different track has music there.

## Let a string ring

Try the [original guitar exercise](../../tests/fixtures/import/let-ring/ring.gp) on Linux. Import it, read the review, open the score and click the high open E of the first chord in TAB. **Let ring** in the editing palette shows the state of that individual tone. Select the lower note of the same chord to inspect its separate state.

Select the high E again. Turn **Let ring** off, play the passage, then Undo and play it again. The marked string sounds through the intervening note on a different string. A new attack on the same string, a rest, a gap or the end of the bar ends the extension. The [preview model](../../docs/compatibility/let-ring-playback.md) retains the written duration of the first note in both cases.

Try changing the fret, duplicating the bar and clearing the mark in the copy. The original keeps its own mark. Save, close and reopen to check both bars. Use this version or a newer compatible build to read [projects and history containing this technique](../../docs/compatibility/let-ring-storage.md#record-compatibility).

## Practise a passage

For a one-bar lead-in, turn on **Count-in** in the preview display. For a steady beat during playback, turn on **Metronome**. In smaller windows both choices are under **Practice tools**. Try the [two switches together](../../docs/compatibility/practice-click.md) over a loop. The opening bar sets the count. Count quarter notes in 2/4, 3/4 and 4/4. Count two, three or four dotted quarters in 6/8, 9/8 or 12/8 respectively. Only the first pass has a count-in. Count-in needs one of these meters in the first bar that plays, and Metronome needs one in every bar that plays. Stop before changing either choice.

To slow a score, stop playback and choose **Preview speed** beside Loop. Try **50%** in bar 1 of **Guitar duo, 20 bars**. Both parts keep their pitch. The second attack on Guitar 2 comes one second after the first. At **100%** it comes after half a second. Each open tab keeps its own choice. Reopening starts at 100%. See [practice speed and timing limits](../../docs/compatibility/practice-speed.md).

1. Open **Guitar riff, 256 bars**. Leave the editing caret in bar 1. In **Global view**, click bar number 2 and Shift-click number 3. Check the target in the footer. Whole-bar edits such as Cut affect all tracks, including any part hidden from the sheet.
2. Enable **Loop bars** and start MIDI preview. Watch the line cross the staff and TAB and return to bar 2. Selecting another passage while listening leaves the current loop intact. Stop and start again to hear the new selection.
3. Without a selection, Loop repeats the caret bar. With Loop off, Play starts at the caret and continues through the performance. A loop can span up to 64 consecutive written bars. If a repeat interrupts that order from the first performed occurrence, choose a shorter range.

To try a page change, stop, clear the range and go to bar 16 of **Guitar riff, 256 bars**. Leave Loop off. Start Play and watch bar 17 appear. The [read-only playback view](../../docs/compatibility/playback-follow.md) leaves the editing caret in place. Scroll to take control of the view. Choose **Follow playback** to resume or **Return to editing** to go back to your edit page. Stop also brings the editor back.

The [loop rules](../../docs/compatibility/loop-range.md) explain overlapping notes, rests and the two ends of the passage. The [playhead](../../docs/compatibility/score-playhead.md) follows the preview clock on the visible sheet. The editing caret stays independent.

## Mute a single string

Import the [Let ring exercise](../../tests/fixtures/import/let-ring/ring.gp) on Linux. Click the lower open E in the first TAB chord. Choose **Palm mute** in the editing palette. Check the selected note in the inspector. The high E keeps its Let ring mark. Clear one mark before applying the other to the same tone.

At 120 quarter notes per minute, the low E now sounds for 0.25 seconds in MIDI preview. The high E rings for one second. The written quarter notes have not changed. The preview approximates damping with a shorter hold on its existing instrument. Try Undo and Redo, duplicate the bar, change only the copy, then Save and reopen. Keep a [compatible reader](../../docs/compatibility/palm-mute-storage.md) for projects containing new records.

## Shape one note in a chord

On Linux, import the [two-string exercise](../../tests/fixtures/import/articulation/mixed.gp) and accept the reviewed score. Click the **x** on string 6. The inspector identifies a **Dead note**. Its original fret is still there. Clear **Dead note** to show the open string and hear its pitch. The upper E keeps its **Heavy accent**.

Try **Staccato**, **Accent** or **Tenuto** on the lower E. Clear the current mark before choosing another one on that string. Check the linked staff and TAB, try Undo and Redo, then Save and reopen the project. [MIDI preview](../../docs/compatibility/articulation-sound.md) uses a brief noise burst for a Dead stroke. It approximates the other marks through duration or attack level. Read the [project compatibility notes](../../docs/compatibility/articulation-storage.md#record-compatibility) before switching to an older build.

## Hear a harmonic and repeat a pick

Choose a single fretted note and open **Playing techniques**. [Compare the natural and artificial harmonics](../../docs/compatibility/fretted-techniques.md) with the ordinary stop, play one chord member more quietly with **Ghost note**, or set a picking rate. A quarter note with sixteenth picking has four strokes. Selecting them in the linked score still addresses one written note.

## Bend one note

Enter fret **3** on string 1. Select the note and choose **Bend**. Start with **Bend and release**. Drag the peak to arrive later, or set its time to 75%. Apply once and play the bar. [Try a pre-bend and a release](../../docs/compatibility/bend.md) on the same note, then compare two saved curves. Undo or clear a shape before trying a different technique on that string.

## Connect two notes on one string

Enter consecutive notes at different frets on one string. They can meet at a bar line. Select the first and choose **Shift slide** or **Legato slide**. For an ascending pair try **Hammer-on**. For a descending pair try **Pull-off**. Choose the active control again to clear the link. [Try all four marks](../../docs/compatibility/fretted-transitions.md) in both views. Start **Play MIDI preview**. Both slides glide, and only Shift slide picks the destination again. Hammer-on and Pull-off step to the next pitch without picking it again.

## Write vibrato on a note

Select a fretted note in the staff or TAB. Choose **Slight vibrato** or **Wide vibrato** in **Playing techniques**. Choose the active width again to clear it. The Track inspector identifies the selected tone’s technique. [Try the second voice](../../docs/compatibility/note-vibrato.md#try-it-on-the-second-voice) and check that another attack at the same fret stays unchanged. [Play the preview](../../docs/compatibility/vibrato-preview.md) to hear the pitch move.

## Write vibrato on the entire attack

Choose one tone of a fretted chord. In **Playing techniques**, set **Slight tremolo-bar vibrato** or **Wide tremolo-bar vibrato**. Select a different string in the chord to see the same shared gesture. [Compare two saved widths](../../docs/compatibility/tremolo-bar-vibrato.md#try-it-on-a-chord) and check that only the event changed. [Play the preview](../../docs/compatibility/vibrato-preview.md) to hear the pitch move.

## Select written beats

Open **Guitar duo, 20 bars** and select the second guitar in Global view. On the sheet, enter quarter notes on beats 3 and 4 of the first bar. Move back to the second attack and press **Shift+Right** twice. The blue highlight runs from beat 2 through beat 4 on the staff and TAB. The footer identifies both ends, the track and the voice. The cursor stays on the original tone, even within a chord.

- Press **Shift+Left** to move the far end back. Returning to the starting beat selects just that event. Continue past it to reverse direction. **Escape** clears the highlight.
- Drag from a written note or rest to another in the same staff and voice on the displayed sheet. Release to select the new range, then use an editing key. Press Escape to cancel the drag and clear the selection. Each chord counts as one event. The keyboard can extend across a page boundary if the selection fits in a window of 16 bars.
- You can [edit this passage](#edit-a-passage). Clear the selection before starting playback or changing the loop. Stop remains available during preview.

For a whole-bar edit, use **Ctrl+Shift+Left** or **Ctrl+Shift+Right** on Linux, **Command+Shift+Left** or **Command+Shift+Right** on macOS, or the bar numbers in Global view. Check the scope in the footer before clearing a range.

## Edit a passage

In **Guitar duo, 20 bars**, choose the second guitar. Add a tone to beat 2 on another string. Enter a chord on beat 3 and a quarter rest on beat 4. Select beats 2–4 and check the track and voice in the footer.

1. Press **Shift+P**. Palm mute applies to all tones of the two chords. The rest stays in place. Press **Ctrl+C** on Linux or **Command+C** on macOS to copy the passage.
2. Click **+**. Enter a note on beat 1 of the new guitar, advance to beat 2, then paste with **Ctrl+V** or **Command+V**. Check both chord fingerings and the written rest. Undo once. Only the note on beat 1 remains. Redo restores the entire passage.
3. Return to the first score. With the passage still selected, press **Delete**. The two chords become quarter rests. Both guitars keep their timing. Undo restores the original notes and their marks in one step.

**Copy, Cut and Clear.** On the sheet, Copy or Cut without a range takes the written event under the cursor, including every note of a chord. Cut copies the passage and fills the cleared notes with equal-duration rests. Plain Delete and Backspace over a visible beat range clear its sounding events and preserve the clipboard. The copied values survive work on the source and closing its tab. They expire with the window.

**Paste.** Start in free time at the cursor or select a destination with exactly the same total length. The earlier end of a reversed selection is the start. Confirm **Replace contents** to overwrite existing notes or rests. Cancel keeps the music and selection. Paste can continue at the next bar line when an event ends there. It cannot split an event, insert bars or extend the score. Use compatible instruments with matching transposition. Fretted parts also need matching tuning and capo, with every fingering playable at the destination. Ties must stay inside the passage. Staff markings and section labels stay in their original positions.

**Guitar techniques.** With beats selected, use Let ring, Palm mute, Dead note, Staccato, Accent, Heavy accent or Tenuto in the palette. The command fills missing marks, or clears the mark if every tone already has it. Rests are skipped. A conflicting mark or an unsupported tone blocks the whole change. Clear a conflicting mark first. With no range, **I** and **X** still affect the selected tone. **Shift+P** acts on the whole chord.

If a beat action's result is unknown, wait for the score to offer Enter to check the same action. A menu action returns focus to its sheet for recovery when focus stayed with that interaction. When earlier requests fill all four places, wait for a reply or for an attempt to settle before retrying. An unanswered write can keep Close and dependent actions blocked until the session confirms the result or the score session is lost. Check the pending beat action before starting an import or opening a newly reviewed score from that tab.

## Play a repeat

In **Measures**, choose **Repeat start**, **Repeat end** or **Alternate ending**. Set the complete range and the total number of plays or [try two endings](../../docs/compatibility/repeat-sections.md). Apply once. With Loop off, play from the first bar of the repeat. To remove the group, put the caret inside it, reopen the dialog and choose **Clear repeat**.

## Change a time signature, key or clef

Choose a single position, then open a control under **Measures**. The meter changes one bar across all tracks. The key or clef affects the active staff until the next written change of the same kind. [Try 3/4 and 6/8](../../docs/compatibility/bar-context.md) on the same music and count the metronome pulses.

Try changing a 4/4 bar with a note on beat 4 to 2/4. The editor explains why the note would no longer fit. Choose **Cancel** to keep the bar as written and save the score. If the editor says the result is unknown, check the same edit before continuing.

## Insert blank bars in a chosen meter

Choose a bar or range and open **Bar** → **Insert bars…**. Choose Before or After, the number of bars from 1 to 64 and a time signature. Apply once to insert the entire group on every track. One Undo removes it. [Try two new 9/8 bars](../../docs/compatibility/measure-session.md#insert-several-blank-bars) between existing attacks.

## Edit whole bars

Select a bar number in **Global view** and Shift-click the last number of the range. Use **Edit → Copy**, then select a matching range and use **Edit → Paste**. An occupied destination requires confirmation. **Edit → Duplicate** inserts an independent copy after the selection. **Bar** changes the grid. Undo reverses a musical command in one step.

With just a caret, **Edit → Clear bar contents** clears its bar. In a score with several tracks the menu says **Clear bar contents on all tracks**. Use **Delete** at a written caret to remove the targeted note or event.

Try the [single-bar example](../../docs/compatibility/sprint1-score-workflows.md#first-playable-example) or see [range controls and shortcuts](../../docs/compatibility/sprint1-score-workflows.md#choose-and-edit-a-range). The whole-bar clipboard belongs to the current session. It survives Save and expires on reopening the project.

## Review an imported score

**Import requires Linux.** The current [worker](session/src/import_jobs.rs) returns `importUnavailable` on macOS and other platforms. Build the desktop session and import worker from the repository root before starting the Linux editor. Use the same profile when running the editor and its worker.

```sh
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --bins
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --release --bins
```

Select **Import score…** and choose [guitar.musicxml](../../tests/fixtures/import/guitar.musicxml) or [guitar.mxl](../../tests/fixtures/import/guitar.mxl). The current score stays available while the worker checks the file. **Decline** keeps the score and its history. **Open imported score** adds a tab with a fresh history. The previous score, including unsaved edits, remains open. Click the open E on the staff and TAB, enter `2` `Enter`, then use Undo and Redo to move between E and F♯.

A supported MusicXML or MXL guitar can use [several numbered voices](../../docs/compatibility/s3-import.md#numbered-guitar-voices-in-musicxml-and-mxl). When the source uses voices 1 and 4, choose **4** to edit that line on the staff or TAB. The [linked import example](test/import-voices.chrome.ts) changes an open B on string 2 to fret 2, keeps the high E in voice 1 and checks the result after Save and reopen. A plus beside **2** or **3** still means that the voice is available to create.

A supported score can open with ordinary written notes and rests from whole notes through 128ths, including single dots, double dots and 3:2 triplets. Double-dotted 128ths open in ordinary time and as 3:2 triplets. The review also blocks other ratios, three or more dots and explicit MusicXML tuplet grouping. See [written rhythm coverage](../../docs/compatibility/s3-import.md#editable-written-rhythm-on-linux).

Open the [GP7 bend exercise](../../docs/compatibility/gp-bends.md) to retime a bend on just one of two strings sounding the same G.

Try the [GP7 transition exercises](../../docs/compatibility/gp-transitions.md) to open and edit written slides, Hammer-ons and Pull-offs. Follow a slide to the first beat of the next bar or [edit vibrato on the other string](../../docs/compatibility/gp-transitions.md#separate-two-strings-at-the-same-pitch). A qualifying GP7 or GPX score can retain [note and tremolo-bar vibrato](../../docs/compatibility/gp-vibrato.md) on their original notes and attacks. On files outside that profile the [review](../../docs/compatibility/gp-diagnostics.md#vibrato) can list both gestures, their strengths and the first recognized location.

Supported [imported guitar ties](../../docs/compatibility/tie-import.md) in MusicXML, MXL and explicit GP7 or GP8 open on their original strings. Select the corresponding staff head or TAB fret. Tied tones share a sustained attack, and the other chord members keep their own attacks. Use the existing Tie control, Undo and Save.

Linux uses `/usr/bin/prlimit` for the worker limits. The GP adapter also needs `/usr/bin/node` and the pinned alphaTab reader module, available in the checkout or a [staged local runtime](#move-a-local-linux-build). MusicXML and MXL parsing uses Rust. See [current import coverage](../../docs/compatibility/sprint1-score-workflows.md#import-coverage) for the supported [guitar profiles](../../docs/compatibility/gp-track-source.md) and the [S3 checks](../../docs/compatibility/s3-import.md) for the original scope.

A [standard six-string score with an Overdrive preset](../../docs/compatibility/import-modern.md#standard-guitar-with-overdrive) can now reach **Open imported score** on Linux. Read the review before opening the imported score. The notes keep their strings and frets. Preview uses the editor’s own sound. The source amp and effects do not carry over.

### Open changing dynamics from Guitar Pro 7

On Linux, import the [one-bar GP7 exercise](../../tests/fixtures/import/dynamics/explicit-levels.gp). Choose **Open imported score**. Check **f** under the first chord and **mf** under the third beat. Find the **p** mark on the rest in **Written dynamics in bar 1**. Change the later fret and reopen a Save. The [GP7 profile](../../docs/compatibility/gp7-dynamics.md) preserves these marks at their original positions.

### Edit two voices from Guitar Pro 7 or 8

For several guitars, try the [two-track example](../../docs/compatibility/gp-ensemble.md). Select the second guitar and **Voice 2**, then refret the sixteenth after the opening rest. The first guitar and the same position in bar 2 stay unchanged.

Import [the generated two-bar example](../../tests/fixtures/import/paired/two-voices.gp). Check the omissions and choose **Open imported score**. Select **Voice 2**, then select the D5 after the first dotted eighth in the staff and on string 2 in TAB. Save, change fret 3 to 4, and try Undo and Redo. Save again. [Compare the two Saves](#compare-two-saves) and check that only the second-voice note changed. The [qualified profile](../../docs/compatibility/gp8-paired-voices.md#qualified-source) requires two complete voices on one standard acoustic guitar.

Then import the same exercise with written rests as [GP7](../../tests/fixtures/import/paired/gp7-with-rest.gp) or [GP8](../../tests/fixtures/import/paired/with-rest.gp). Check the version in the import review. Voice 2 opens both bars with a dotted eighth rest, and the D5 after it accepts the same edit. Every rest needs its own written beat in the source, and at least one voice must sound in every bar.

### Open an electric guitar

On Linux, choose **Import score…** and select a [supported GP8 electric guitar](../../docs/compatibility/import-modern.md#electric-guitars-with-six-to-nine-strings). Confirm the omissions, then choose **Open imported score**. Check **Track** for the string count, open pitches and highest fret. The editor keeps the recorded stops and opens the saved tuning directly. There is no need to transpose the notes a second time.

For a nine-string example with B0 on string 9, select fret 24 on that string. It sounds B2. [Raise string 9](#retune-an-electric-guitar) to C1 and choose **Keep the Fingering**. The same fret now sounds C3. Undo, redo, save and reopen the project to check the change.

### Play the two notes of an imported chord

Open a [GP7 exercise with an empty last bar](../../docs/compatibility/gp-beaming.md) to enter and undo a fret in bar 4. In a separate [exercise with beat text](../../docs/compatibility/gp-beat-text.md), select the first attack through the staff or TAB. The Track inspector shows **Lightly** under **Beat text**.

Try the [GP7 picking exercise](../../docs/compatibility/gp-pick-stroke.md) to check upstrokes and downstrokes in a single voice. The Track inspector shows the direction when you select a marked attack on the staff or in TAB.

Open the [GP7 chord exercise](../../tests/fixtures/import/ensemble/chords-gp7.gp) or the [GP8 chord exercise](../../tests/fixtures/import/ensemble/chords.gp) on Linux. Select the second guitar and **Voice 2**. On beat 2 of bar 1, change fret 3 on string 2 to fret 4. The open third string stays on the same beat. Select that open string and choose **Ghost note**. Play the passage and compare it with the unchanged chord in bar 2.

In **Song**, review an export in each format. MIDI uses a quieter attack for the open G. MusicXML puts parentheses around its notehead. Each review describes the detail the file leaves out. Approve only the files you want to write.

## Write a score file

In the native window, open **Song** and choose **Export score…**. [Try MIDI and MusicXML](../../docs/compatibility/score-export.md) on the same one-bar score. Review the destination, score revision and omissions before choosing **Export file**. The output folder is **Too Loud Exports** in your home directory. A project Save and a file export are separate actions. The regular browser preview cannot write these files.

## Play and reopen a guitar score

The import walkthrough runs on Linux. For a manual control, start with the empty guitar and type `0` on string 1 before step 2. Manual entry, MIDI preview and project storage still need native Apple Silicon qualification.

1. In the Linux native editor, open the [one-bar guitar example](../../tests/fixtures/import/guitar.musicxml) through import review. With Loop off, Play starts at the caret bar. Expect one E4 and three beats of rest. Loop bar repeats the bar. Stop ends preview.
2. Select fret 0 on string 1. Type `2` and press `Enter`. The staff shows F♯5 and the [MIDI preview](../../docs/compatibility/song-preview.md) sounds F♯4. This lightweight instrument works locally with a functioning output. Full project instruments and effects remain separate work.
3. Press **Save** and note the assigned project number. Undo and Redo remain available in the same session. Each new explicit Save retains a version. After restarting Too Loud, choose the saved number from the project library. Play should now reproduce F♯4 with fresh session history.
4. To leave an edited project, choose **Close project** and decide whether to save, discard or cancel. If the editor exits unexpectedly, the next open can offer the unsaved work separately. A recovery decision concerns the working copy. Earlier saved versions remain on disk.

The native library is the `projects` directory in the application's local data directory. This [provisional format](../../docs/compatibility/song-storage.md) is for development. Keep original scores. It stores supported musical content and identities, excluding the import report and foreign file. It refuses unsupported features such as grace notes and percussion. The MIDI preview can play some scores the library cannot save. The snapshot limit is 8 MiB. If you shrink a large imported score before the first Save, Undo or Redo may reach an earlier state above that limit. The editor refuses that step and keeps your current work and history. You can continue editing and saving the smaller score.

For browser development, the library is off by default. To test it, create a private directory and start Vite from the repository root in the same shell.

```sh
export TOO_LOUD_PREVIEW_LIBRARY="$(mktemp -d "$HOME/too-loud-preview.XXXXXXXX")"
printf '%s\n' "$TOO_LOUD_PREVIEW_LIBRARY"
npm run dev
```

Reuse the same absolute directory to reopen these projects on a later run. A page refresh can leave the prior preview process holding the project until server shutdown. Close the project before refreshing. If it is busy in an old page, stop that development server and restart it with the same directory.

## Compare two Saves

1. On a new guitar score, enter `0` on string 1 and press Enter. Save. Click that open string in TAB, enter `2`, press Enter and save again.
2. Open **Project library → Saved versions**. Choose **Save 1** under **Before**, **Save 2** under **After**, then **Compare Saves**. The first note changes from fret 0 to fret 2, written E5 to F♯5 and MIDI 64 to 66.
3. Make another edit and inspect the same pair. The comparison still shows the two saved snapshots. A notice identifies unsaved work. Press Escape within Saved versions to return to its button. The project list stays open. Press Escape again to dismiss the list.

Use **Earlier Saves** and **Later Saves** to compare versions on different pages. A comparison is read-only. You can continue working with your existing selection, Undo and Redo. See [what is compared and the current limits](../../docs/compatibility/saved-version-review.md).

## Restore a Save

1. Keep the two Saves from the [comparison exercise](#compare-two-saves). Reopen the project if you want to start with an empty Undo history. Change the same note to fret 5 and leave it unsaved.
2. Stop preview. In **Project library → Saved versions**, select **Save 1** under **Before**. Choose **Restore Save 1…**. Cancel first and check that fret 5 remains in the score.
3. Choose the same action and confirm **Restore Save**. String 1 now shows fret 0. Undo brings back fret 5, including its unsaved status. Redo brings back fret 0. Both previous Saves are still available.
4. Save explicitly to create **Save 3**. After reopening, check all three Saves and the open string. New sessions start with fresh Undo and Redo stacks.

If the answer is delayed, **Check Restore result** checks the original operation. See the [limits and recovery guidance](../../docs/compatibility/restore-save.md).

## Keys

These keys are provisional. They wait for the opinion of musicians who tried them.

| Where | Keys | Effect |
|---|---|---|
| Workspace | `F2`, `F8` | Toggle the editing palette or Global view |
| Workspace | `F5`, `F6` | Show Song or Track, or hide the current inspector page |
| Score | `Shift+←`, `Shift+→` | Extend a selection of written events in one staff and voice |
| Score | `Ctrl+Shift+←`, `Ctrl+Shift+→` | Select whole bars. Delete clears the bars within the displayed scope. |
| TAB | `0`–`9` | Enter or change a fret. `0` and `3`–`9` count at once. `1` and `2` wait for a second digit. |
| TAB | `Enter`, `Escape`, `Backspace` | Enter the waiting digit, forget it, or correct it. Undo and Redo forget it too. Ordinary beat navigation enters the digit. Finish it with Enter or cancel with Escape before using a section shortcut. |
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
| Both | `R`, `Delete` | A rest, or remove the note when no range is selected |
| Staff and TAB | `I`, `X` | Toggle Let ring or Dead note on the selected fretted tone or passage |
| Score | `Ctrl+Alt+←` / `→` on Linux, `Option+Command+←` / `→` on macOS | Move to the previous or next marked bar |
| Score | `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | Copy, cut or paste the current event or selection. Use Command on macOS. |
| Score | `Ctrl+Shift+C`, `Ctrl+Shift+X` | Copy or cut whole bars after clearing a beat selection. Use Command on macOS. |
| Beat selection | `Delete`, `Backspace` | Replace selected sounding events with rests |
| Fretted beat or passage | `Shift+P` | Toggle Palm mute on every tone |
| Score | `F4` | Check the duration of written bars |
| Score | `Space` | Start or stop MIDI preview when the score has focus |
| Window | `Ctrl+S` | Save the current project |
| Window | `Ctrl+N`, `Ctrl+W`, `Ctrl+Shift+W` | New score, close current score, close all scores. Use Command on macOS. |
| Window | `Ctrl+Tab`, `Ctrl+Shift+Tab` | Next or previous score when the window receives the shortcut. A browser or desktop may reserve these keys. |
| Window | `Ctrl+=` `Ctrl+-` `Ctrl+0` | Size of the score |

When a string cannot play a pitch, the window lists the strings that can. `↑` `↓` and `Enter` choose, `Escape` leaves everything as it was. Other score gestures wait for your choice. The count includes gestures already queued, even an `Enter` typed before the list appeared. Cancelling restores the previous tone. `Ctrl+Z` closes the list like `Escape`. A click selects a note or an empty place once the drawing is current. Resolve a pending fret first with `Enter` or `Escape`. A click on a stale target cannot direct a later fret edit.

## Check it

| Command, from the root | What it covers | Needs |
|---|---|---|
| `./scripts/check-all.sh` | Common workspace, desktop session and frontend, standalone project storage and standalone capture | Installed desktop dependencies and locked Cargo packages |
| `./scripts/check-all.sh --chrome --native` | Also runs the full mounted Chrome suite, builds the Tauri host and runs its Rust tests | Installed Google Chrome and system WebView development files |
| `./scripts/check-desktop.sh` | [WebView driver lifecycle tests with stand-ins](src-tauri/linux/webview.test.mjs), Rust session checks, TypeScript checks and tests against the real session, the build, notices and desktop permissions | Installed npm packages and SQLite development files |
| `npm run test:chrome` | The window and the drawings in a real browser | Google Chrome |
| `npm run build && node apps/desktop/test/cost.ts` | Time from a key to the new drawing | Google Chrome |
| `cargo run --release --locked --manifest-path apps/desktop/session/Cargo.toml --example cost` | Time inside of the Rust session | |

[The core checks](../../scripts/check.sh) stay as they were. They need neither Node nor a network.

Choose either qualification flag independently. The offline checks use previously provisioned dependencies and run the normal test selections. The [capture guide](../../crates/capture/README.md#verification) and [storage evidence](../../docs/compatibility/song-storage.md) describe additional qualification. The Tauri flag exercises the native build and host tests. Use the commands below for native window interaction.

For a first-bar comparison of both candidates through the editor, run `node tests/renderer-comparison/edit.ts /tmp/too-loud-edit` from the repository root. See the [renderer experiment](../../tests/renderer-comparison/README.md).

The native window has its own checks. Run them in `apps/desktop` after `npm run tauri build -- --no-bundle`. They run on Linux only, on a desktop of their own that no screen shows, and need Hyprland, KWin, bubblewrap and WebKitWebDriver, `wtype` for the focus check and `grim` for pictures.

| Command | What it covers |
|---|---|
| `src-tauri/linux/headless.sh --software node src-tauri/linux/import-check.mjs` | Native file input, reviewed XML/MXL import, linked editing, loss reporting and scoped IPC checks on a private software compositor |
| `src-tauri/linux/headless.sh --software node src-tauri/linux/capo-check.mjs` | Native capo cancellation, pointer and keyboard Apply, and immediate Undo |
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
