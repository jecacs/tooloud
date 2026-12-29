# Write vibrato on a guitar note

## Try it on the second voice

1. On Linux, import the [two-voice exercise](../../tests/fixtures/import/paired/gp7-with-rest.gp) and choose **Open imported score**. This generated exercise starts with no vibrato.
2. Select **Voice 2**. In the first bar, select the D5 after the dotted eighth rest. It is the 3 on string 2 in TAB.
3. In **Playing techniques**, choose **Slight vibrato**. Check the mark, the selected button and the technique in the Track inspector. Click the same D5 on the staff. Both views select the same tone.
4. Choose **Wide vibrato** to change the width in one edit. Choose it again to clear the mark. Undo the clear, save and reopen the project. The first D5 retains Wide. The D5 after the rest in bar 2 is still unmarked.

The wave above the music indicates vibrato at that position. For a chord, select each tone to see its own strength. Notes on different strings can carry different marks. An edit that changes the score stops a running preview. [Desktop MIDI preview](vibrato-preview.md) moves the selected note’s pitch at five cycles per second. It keeps the original timing.

## Which tones qualify

Select one fretted note with written duration. An open string qualifies. A rest, grace note, tied tone or passage selection cannot receive this edit. Remove a tie before adding vibrato, or clear vibrato before tying the note. Clear Let ring, Palm mute, a [bend](bend.md) or an articulation before adding vibrato to the same tone. A different tone in the chord can keep its own technique.

Fret, pitch, written spelling and supported tuning edits retain the mark. Copying music preserves the width and gives the copied tone its own identity. The mark is part of the written score. Each repeat of an event shares the same authored note.

## Session and history

The local editor sends a single `setVibrato` edit in the existing submit request. The `note` field uses the name issued by the current page. The required `vibrato` string is `slight`, `wide` or `off`. A returned tone has `vibrato` only when marked. A tied note usually identifies its neighbor through `tieFrom` or `tieTo`. When neither reference can be shown because a tie branches, the page sends `tieEndpoint: true` so the editor can disable vibrato without guessing a destination. Getting a fresh page after reopening a project gives the caller fresh session names.

The command changes one existing note under the current revision. Repeating its value or clearing absent vibrato leaves history intact. Mixed technique edits apply in order in one atomic batch. Clear a competing technique first. A failed edit leaves the score unchanged. Exact operation replay returns the original receipt with the current page. Reusing an accepted operation ID for a different edit is a conflict.

If you switch tabs before the editor sends a queued vibrato change, the change expires. Once the editor sends it, wait for the result before switching or closing that score. If the editor asks about a missing reply, Enter retries the same operation. Escape ends the prompt and checks the current score. A change already accepted by the project may still appear.

This edit is local to the score editor. It grants no new automation rights. [Tremolo-bar vibrato](tremolo-bar-vibrato.md) belongs to the whole attack and can coexist with note vibrato. A [qualifying GP7 or GPX file](gp-vibrato.md) retains the mark on each written occurrence. Clear a [slide, Hammer-on or Pull-off](fretted-transitions.md) before applying vibrato to one of its endpoints.

## File compatibility

| Record | Encoding |
| --- | --- |
| Snapshot note | Optional `vibrato` with `slight` or `wide`. Omit the field for an unmarked tone. |
| Placed note | `vibrato_slight` or `vibrato_wide` in the existing fourth technique slot after pitch, stop and written override. |
| Durable edit | `set_vibrato` with a note ID and a required `slight`, `wide` or `off` string. |

Existing records keep their canonical encoding. No database migration is needed. Older readers can reject a marked snapshot, placed note or operation. Clearing vibrato is itself a new operation. After a clear and a new Save, an older reader may open the latest score and still fail to compare it with a Save containing vibrato. Earlier Saves retain their original contents. Keep a compatible application for any project edited with this feature. See [saved versions and recovery](../adr/0005-project-history.md).

## Linux checks

Run these from the application root with the desktop dependencies installed.

```sh
cargo test -p librecompose-project-core --locked --offline vibrato
cargo test --manifest-path crates/project-io/Cargo.toml --locked --offline vibrato
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test vibrato
npm test -- apps/desktop/test/vibrato.test.ts
npm run test:chrome -- apps/desktop/test/vibrato.chrome.ts
```
