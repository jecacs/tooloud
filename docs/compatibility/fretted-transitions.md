# Connect two notes on one string

Use a slide, Hammer-on or Pull-off to show how one note leads to the next. **MIDI preview plays both original attacks.** The marks describe the written performance. They do not bend pitch, suppress the second attack or change its loudness.

## Try all four marks

On a blank standard guitar, enter three successive quarter notes on string 1 at frets 0, 3 and 0 in the same bar. The staff shows E5, G5 and E5.

1. Select the first E5 in the staff. Choose **Shift slide** in **Playing techniques**. Check the connection to fret 3 on the TAB.
2. Select the same source through fret 0. Choose **Legato slide**. One Undo brings back Shift slide.
3. Choose **Hammer-on** for the ascending pair. Select the middle G5 and choose **Pull-off** to return to the open string. The middle note now ends one link and starts another.
4. Save the project. Choose the active **Pull-off** again to clear only the second link. Save again and compare the two versions. Look for one removed transition and no changed notes or events. Restore the earlier Save and reopen the project after saving the restored score.

## Which tones qualify

| Technique | Direction | Example on string 1 |
| --- | --- | --- |
| Shift slide | Either | Fret 3 to 0 |
| Legato slide | Either | Fret 0 to 3 |
| Hammer-on | Ascending | Fret 0 to 3 |
| Pull-off | Descending | Fret 3 to 0 |

Select the source tone. The next event must start exactly as the first ends, on the same staff and in the same voice of a linear score. The notes can meet inside a bar or across a single bar line. The destination must use the same physical string. Both stops must be playable and agree with the sounding pitches. Another string in the destination chord cannot take its place. A gap, rest, intervening grace note or repeated pitch prevents the connection.

Clear a tie, Let ring, Palm mute, articulation or note vibrato on either endpoint first. A shared [tremolo-bar gesture](tremolo-bar-vibrato.md) affects the entire attack and must be cleared on either event. An independent tone in a chord can keep its own mark.

## Cross a bar line

Enter a quarter note at fret 0 of string 1 on the last beat of a 4/4 bar. Start the next bar with a quarter on string 1 at fret 3. Select the open string and choose **Hammer-on**. The first note must reach the actual end of its bar and the second must start at the beginning of the next. The meters can differ. The connection continues across systems on both the staff and TAB.

The editor shows the visible side of a link at the edge of a loaded page. Select its source to edit it. If the destination is just beyond the page, the session checks the exact partner. A missing note inside the displayed score cannot act as a substitute.

## Move or change the music

- Copy both notes to carry the link to the new pair. Copies use fresh note identities. Copying one endpoint leaves the connection with the original pair.
- When pasting, keep the exact end of the first note against the start of the next. Inserting a bar through a link is refused even when the link is on another track. Include both ends in a destructive passage selection. A refused operation leaves the score and Undo history intact.
- Deleting a note removes its incident links. To make an edit that would invalidate a surviving link, clear the link first. A change to an unrelated note leaves the pair intact.

## Project and session behavior

The score owns each directed connection. The local editor sends a single `setTransition` edit with the current page’s `from` and `to` note names and a required `kind` of `shiftSlide`, `legatoSlide`, `hammerOn`, `pullOff` or `off`. A tone can have one incoming and one outgoing link. Changing the kind replaces the existing link in one edit. An exact operation retry returns the original receipt with the current page. Editing a different pair requires a new operation. Session names change on fresh open.

The local editor requires a current linked selection. A queued edit expires when the originating tab loses ownership. After dispatch, switching or closing waits for the operation or its recovery to finish. The action grants no new automation rights. [GP7 import](gp-transitions.md) accepts a more limited set of within-bar transitions.

Unmarked projects keep their existing storage format. No database migration is needed. Earlier readers may refuse Saves or recovery records containing transitions. Clearing them in a later Save leaves earlier marked versions in history. A reader that only accepts links within one bar can reject a project with a cross-bar link. Keep a compatible reader for those versions.

## Checks

From the repository root with the desktop dependencies installed, exercise the [session](../../apps/desktop/session/tests/transitions.rs) and [linked editor](../../apps/desktop/test/transitions.chrome.ts).

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test transitions
npm test -- apps/desktop/test/transitions.test.ts
npm run test:chrome -- apps/desktop/test/transitions.chrome.ts
```
