# Electric guitar tuning

[Try Drop D](../../apps/desktop/README.md#retune-an-electric-guitar) on the existing low E. New electric guitars have frets 1 through 24 and use 0 for an open string. The dialog keeps the selected part, string count, order, capo and transposition. It supports the six- through nine-string electric guitar presets with ordinary octave-down guitar transposition, including a fitted full capo. A generic fretted instrument stays generic even if it has exactly the same pitches.

## Pitches and fingering

Enter each string’s sounding pitch, starting at string 1. Equal pitches and crossed tunings do not renumber the strings. A note name can include a single sharp or flat and an octave. The supported open range is MIDI 0 through 91, C−1 through G6. At G6 the 24th fret sounds G8 and is written G9, the highest MIDI number the linked views can represent. These are digital pitch limits.

- **Keep the Fingering** retains the string and fret of each note. Add the capo position and relative fret to the open pitch at the nut to get the new sounding MIDI number. The active key determines its spelling. Two previously matching notes on different strings can cease to match. Remove the tie before applying such a change or choose **Adjust the Fingering**.
- **Adjust the Fingering** retains each spelled sounding pitch and uses its original string whenever possible. A different string requires an explicit choice. For example, raising string 1 to F4 leaves the previous open E4 playable on string 2 at fret 5. The original low E2 cannot be preserved if all six strings start above E2.

## Full capo

The [dialog](../../apps/desktop/src/workspace/TuningDialog.tsx) draws the draft on the current physical neck. Its one-fret buttons update the same value as typing. Changing the position clears string choices for the previous position. If the focused choice disappears, focus returns to **Capo fret**. After a refused fingering policy the valid draft stays visible so the musician can try the other policy. A retired or invalid draft shows no clamp. [Window tests](../../apps/desktop/test/capo.chrome.ts) exercise both neck lengths, endpoint focus, an interrupted reply and a saved nine-string setup.

[Set a capo](../../apps/desktop/README.md#set-a-capo) works on a standard six-string guitar and on a tagged six- through nine-string electric guitar in the supported guitar setup. The position is an integer from zero to the physical highest fret. Zero removes the capo. The greatest playable relative fret is the physical highest fret minus the capo position. A full capo never changes the string count, physical neck, open tuning or transposition. Partial capos are outside this action.

The [session planner](../../apps/desktop/session/src/retune.rs) validates the whole affected part, including music outside the current view. With **Adjust the Fingering**, a playable original string is fixed. Other notes may require a choice. The change can therefore fail even if moving an additional, already playable note would free a string. Conflicts between voices and impossible chords leave the earlier music intact. A choice belongs to the reviewed target position and part. Changing the target requires another check.

An existing 22-fret electric guitar with a capo keeps the neck on an unchanged tuning. An actual electric retune uses the 24-fret target and retains the clamp. With zero capo the existing upgrade remains available even without a pitch change. [Host checks](../../apps/desktop/session/tests/capo.rs) · [Storage checks](../../crates/project-io/tests/capo.rs) · [Dialog checks](../../apps/desktop/test/capo.chrome.ts).

## Move all strings

With **Detail** open, the paired arrows above string 1 step the complete draft down or up by one semitone. Every row must have a valid pitch. The up arrow stops at G6 and the down arrow at C−1 on any string. Other single-string controls can still repair the draft. The alteration buttons choose how subsequent steps spell accidentals, including after a row reaches a natural note.

On a standard nine-string guitar, choose sharps and lower twice. String 9 passes through C1 to B0. **Keep the Fingering** leaves a note on string 9 at fret 24 and changes its sounding pitch from C♯3 to B2. One Undo restores the previous tuning. **Cancel** discards every unconfirmed step. The [group controls](../../apps/desktop/test/tuning-group.chrome.ts) share the same retune action and decision checks as individual edits.

## Audition

Open the same tuning window from the score heading or the Track inspector. The inspector previews the current tuning. The window previews the draft. The [audition](../../apps/desktop/src/playback/tuning-audition.ts) plays a short software tone for one string or a sequence in reverse string-number order. Preview level and part listening settings apply. Audition is started by a button, writes no score edit and does not start the transport. Changing the draft or closing the window retires the sound.

## Saved projects

One local action uses the [existing retune command](../../crates/project-core/src/draft/instruments.rs). The host checks a complete set of pitches against the current part and expected revision. The writer preserves the strict playability policy and the choice of fingering. This edit does not expand the rights of delegated callers. If a reply is lost, the editor checks the same operation. A changed revision cannot silently redirect a draft to the current track.

Bar copies retain both the pitches and stops they captured. After a tuning or capo change, copying again captures the new setup. The editor refuses incompatible pasted material. Undo can restore the matching setup. Save and reopen preserve the instrument, the neck and its tuning. Older readers may reject a newer operation or project history. Use the same build throughout an editing session. The guitar import profiles, sound presets and recording behavior are unchanged.

For example, the previous 22-fret electric build can read an ordinary saved 24-fret electric snapshot. If the latest working operation is a retune it can refuse the project even though the pitches fit. Open that project in the new build and save before moving between versions. Use the new build for unsaved recovery and history.

The host accepts at most 256 explicit fingering decisions in one change. If a larger passage needs more choices, choose a different tuning or keep the frets. A note that already fits its string keeps that string in the pitch-preserving mode. The editor refuses incompatible chord fingerings and preserves the prior version when a pitch is out of range.

## Checks

The [instrument cases](../../apps/desktop/session/tests/electric_guitar.rs), [host retunes](../../apps/desktop/session/tests/retune.rs) and [writer checks](../../crates/project-io/tests/electric_retune.rs) cover heights, strict replay and recovery. The [linked window](../../apps/desktop/test/electric-guitar.chrome.ts), [tuning gestures](../../apps/desktop/test/tuning.chrome.ts) and [geometry cases](../../packages/notation-adapter/test/hit.test.ts) exercise both views of the same stop.
