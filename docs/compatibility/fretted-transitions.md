# Connect two notes on one string

Use a slide, Hammer-on or Pull-off to show how one note leads to the next. Start **Play MIDI preview** to hear how the two notes connect. In the Track inspector, select the middle note of a phrase to see how the player reaches it and leaves it.

## Try all four marks

On a blank standard guitar, enter three successive quarter notes on string 1 at frets 0, 3 and 0 in the same bar. The staff shows E5, G5 and E5.

1. Select the first E5 in the staff. Choose **Shift slide** in **Playing techniques**. Check the connection to fret 3 on the TAB.
2. Select the same source through fret 0. Choose **Legato slide**. One Undo brings back Shift slide.
3. Choose **Hammer-on** for the ascending pair. Select the middle G5 and choose **Pull-off** to return to the open string. The middle note now ends one link and starts another.
4. Save the project. Choose the active **Pull-off** again to clear only the second link. Save again and compare the two versions. Look for one removed transition and no changed notes or events. Restore the earlier Save and reopen the project after saving the restored score.

## Hear the difference

Play from the first bar after each change. A **Shift slide** glides up or down and picks the destination again. A **Legato slide** makes the same glide in one sustained sound. A **Hammer-on** steps up at the second note and a **Pull-off** steps down. Neither adds a pick. In the three-note example, a Hammer-on followed by a Pull-off gives one pluck for the whole phrase.

The glide occupies the last half of the source note, up to 120 ms, with a constant rate in cents. At 120 quarter notes per minute a quarter lasts 500 ms. A slide from fret 0 to fret 3 starts moving at 380 ms and passes halfway between the two pitches at 440 ms. The second note arrives at 500 ms. Slowing playback changes the note lengths and keeps the 120 ms cap.

A string with a slide, Hammer-on or Pull-off follows its own pitch path even when another string plays the same pitch. Overlapping plain notes at the same pitch on one track generally share a voice. A later pluck on another string during an active [Let ring extension](let-ring-playback.md) starts a separate sound. Inside a continuous phrase, each new dynamic sets the next sustain level. The player eases into that level over at most 5 ms, capped at a quarter of the new note’s duration. Notes keep their original pitches and durations on the page.

A link sounds only when both notes fall in the playback range. Start at the second bar of a connected pair to hear a fresh attack. Loop just the first bar to hear the source release at its own pitch. Loop both bars to hear the connection once per pass. The last note of one pass never slides into the next pass.

## Which tones qualify

| Technique | Direction | Example on string 1 |
| --- | --- | --- |
| Shift slide | Either | Fret 3 to 0 |
| Legato slide | Either | Fret 0 to 3 |
| Hammer-on | Ascending | Fret 0 to 3 |
| Pull-off | Descending | Fret 3 to 0 |

Select the source tone. The next event must start exactly as the first ends, on the same staff and in the same voice. In a [repeat section](repeat-sections.md#practice-and-links), the two notes must meet on every visit to either endpoint. The notes can meet inside a bar or across a single bar line. The destination must use the same physical string. Both stops must be playable and agree with the sounding pitches. Another string in the destination chord cannot take its place. A gap, rest, intervening grace note or repeated pitch prevents the connection.

Clear a tie, Let ring, Palm mute, articulation, [bend](bend.md) or note vibrato on either endpoint first. A shared [tremolo-bar gesture](tremolo-bar-vibrato.md) affects the entire attack and must be cleared on either event. An independent tone in a chord can keep its own mark.

## Cross a bar line

Enter a quarter note at fret 0 of string 1 on the last beat of a 4/4 bar. Start the next bar with a quarter on string 1 at fret 3. Select the open string and choose **Hammer-on**. The first note must reach the actual end of its bar and the second must start at the beginning of the next. The meters can differ. The connection continues across systems on both the staff and TAB.

The editor shows the visible side of a link at the edge of a loaded page. Select its source to edit it. If the destination is just beyond the page, the session checks the exact partner. A missing note inside the displayed score cannot act as a substitute.

## Move or change the music

- Copy both notes to carry the link to the new pair. Copies use fresh note identities. Copying one endpoint leaves the connection with the original pair.
- When pasting, keep the exact end of the first note against the start of the next. Inserting a bar through a link is refused even when the link is on another track. Include both ends in a destructive passage selection. A refused operation leaves the score and Undo history intact.
- Deleting a note removes its incident links. To make an edit that would invalidate a surviving link, clear the link first. A change to an unrelated note leaves the pair intact.

## Project and session behavior

The score owns each directed connection. The local editor sends a single `setTransition` edit with the current page’s `from` and `to` note names and a required `kind` of `shiftSlide`, `legatoSlide`, `hammerOn`, `pullOff` or `off`. A tone can have one incoming and one outgoing link. Changing the kind replaces the existing link in one edit. An exact operation retry returns the original receipt with the current page. Editing a different pair requires a new operation. Session names change on fresh open.

The local editor requires a current linked selection. A queued edit expires when the originating tab loses ownership. After dispatch, switching or closing waits for the operation or its recovery to finish. The action grants no new automation rights. [GP7 import](gp-transitions.md) accepts adjacent quarter notes in full 4/4 bars. Two notes can meet on the bar line, and the destination can start a new link.

Unmarked projects keep their existing storage format. No database migration is needed. Earlier readers may refuse Saves or recovery records containing transitions. Clearing them in a later Save leaves earlier marked versions in history. A reader that only accepts links within one bar can reject a project with a cross-bar link. Keep a compatible reader for those versions.

## Desktop timing

The session gives both endpoints independent positions in the full list of preview holds. The outgoing hold includes `transition` with the written `kind` and a zero-based `to` index into that list. A middle note can receive one link and send another. The player checks the links before selecting a range. It uses each pass’s [practice timing](practice-speed.md) for pitch changes, including joins on a fractional loop. These settings apply to the local desktop instrument. They leave the project format and external MIDI routing unchanged.

## Checks

From the repository root with the desktop dependencies installed, exercise the [session](../../apps/desktop/session/tests/transitions.rs) and [linked editor](../../apps/desktop/test/transitions.chrome.ts).

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test transitions
npm test -- apps/desktop/test/transitions.test.ts apps/desktop/test/transition-sound.test.ts
npm run test:chrome -- apps/desktop/test/transitions.chrome.ts apps/desktop/test/transition-sound.chrome.ts apps/desktop/test/import-transitions.chrome.ts
```
