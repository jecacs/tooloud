# Play, save and reopen a score

Choose **Import score…**, review [guitar.musicxml](../../tests/fixtures/import/guitar.musicxml) and choose **Open imported score**. Select the open E on the TAB, enter `2` and press Enter. The linked staff shows F♯5, the note sounds as F♯4 and MIDI preview uses key 66. Choose **Save**, close the project, then use the project library to open it again. The new session starts with the saved note and fresh Undo and Redo history.

## MIDI preview

**Play** auditions the committed score from the current written bar. The **Bar** field moves the editing caret. [Loop](loop-range.md) repeats the selected range, falling back to the caret bar. The [playhead](score-playhead.md) follows playback over the current drawing. **Stop** cancels preparation or playback. The bar number and progress meter follow the performance clock through rests and leave the editing caret where the musician put it. Space controls playback while the score has focus.

Resolve a waiting fret, string choice or import decision before starting. An edit that changes the revision, a score replacement or Close stops the audition. Missing output and unsupported or silent scores show an error. MIDI preview uses a built-in provisional instrument driven by the [Rust performance timeline](song-preview.md). It does not open the project's sound configuration or external MIDI devices.

## Local projects

**Unsaved score** identifies a scratch score. **Save** or `Ctrl+S` (`⌘S` on macOS) starts managed storage and crash recovery. Save preserves the current caret, selection, zoom, drawing and Undo and Redo history. The library then labels the score **Project 1**, **Project 2**, and so on. **Saved** and **Edited** reflect the storage status returned by the session. Library Open, example switching and import acceptance require Save or Close first when a managed project has edits.

**Close project…** releases the writer and opens a blank scratch guitar. A dirty Close offers **Save and Close**, **Discard and Close**, or **Cancel**. The native window's Close request uses the same decision. After completing the decision, the window can be closed normally. If an earlier process left unsaved work, opening its project offers **Recover work**, **Discard and Open Saved** when a saved version exists, or **Cancel**. Recovery opens a fresh dirty session.

If the Save reply is lost, **Check Save result** sends the same request. The editor waits for resolution before taking another edit or switching scores. If the managed writer reports storage uncertainty, **Leave for recovery** releases it with the work on disk available for a later checked Open. A failed operation is shown beside the controls. Unsupported persistence, including the Drums example, leaves the current score open. The local project stores the musical score. Imported source files, review reports and source associations are outside the saved project.

The native shell uses its application data directory under `projects`. The development browser enables the library when the Vite launching process is given an absolute private directory in `TOO_LOUD_PREVIEW_LIBRARY`. Import and MIDI preview are available in scratch mode without that setting. Refresh creates another browser client. A previous client may hold the writer in the Vite process, so reopen can report a busy project until the original project closes or the preview server fully restarts.

## Verification

Run the window checks from the repository root with the installed desktop dependencies.

```sh
npm run test:chrome -- apps/desktop/test/song.chrome.ts
```

The Chrome check uses a real Rust session and a private library, with a test double at the Web Audio output boundary. It checks linked selection and editing, the E and F♯ frequencies across Undo and Redo, loop progress and stop, Save, reopening after restart, and recovery of a dirty edit after another restart.

On Linux, build a fresh WebView application before running the native check. The software compositor keeps the fixture and application library separate from the owner's projects and devices.

```sh
cd apps/desktop
src-tauri/linux/local-webkit.sh run npm run tauri build -- --no-bundle
src-tauri/linux/local-webkit.sh run src-tauri/linux/headless.sh --software node src-tauri/linux/song-check.mjs
```

The native check exercises XML review, a linked fret edit, Save, local restart, freshly opened history and MIDI planning through real Tauri IPC. It does not establish physical audibility or native Apple Silicon qualification.
