# Change an existing bar

Put the caret in the bar you want to change. Select one note or an empty position, end any number entry and stop playback. In **Measures** on the editing palette, choose **Time signature**, **Key signature** or **Clef**. Check the destination and current value, choose a new value and apply it. Cancel or press Escape before submitting to leave the music alone.

## Hear the difference between 3/4 and 6/8

On a blank guitar, enter a quarter note at the beginning of each of the first two bars. Return to bar 1 and change its time signature to **3/4**. At 120 quarter notes per minute, bar 2 now starts after 1.5 seconds. Bar 2 keeps its own meter. Turn on the [metronome](practice-click.md) and loop bar 1. Count three quarter notes.

Now change bar 1 to **6/8**. Bar 2 still starts after 1.5 seconds. The metronome counts two dotted quarters in the loop. The downbeat is accented in both versions.

| Choose | Applies to | What stays in place |
| --- | --- | --- |
| Time signature | One existing bar across all tracks | Written offsets, durations and identities. Later bars retain their own time signatures. |
| Key signature | All voices of the active staff, from this bar up to the next explicit key | Existing spellings, fingerings and sounding pitches. Subsequent note entry uses the new written key. |
| Clef | All voices of the active staff, from this bar up to the next explicit clef | Sounding pitches, the instrument’s transposition and the TAB. The staff redraws in the new clef. |

## Keep every note and rest

Choose 2/4, 3/4, 4/4, 6/8, 9/8 or 12/8. Lengthening a bar leaves empty time. A note or written rest on any track can prevent shortening. The same applies to a marking past the new end. If a link would cross a new gap, clear the tie or [fretted transition](fretted-transitions.md) first. A note ending exactly at the new boundary fits. A surviving selected note keeps its identity. If the caret was in empty time that disappeared, it returns to a legal position in the same bar.

Changing the time signature requires a regular measure at its full metered length. A pickup or irregular measure stays intact. If a duration change could move music across a tempo change, the available change is limited to another meter of the same length. Use [Insert bars](measure-session.md#insert-several-blank-bars) when you need more bars.

## Change the written context

In a score with one sharp, choose a neutral key in the second bar. Look for the cancellation sign with both bars in view. Up to seven flats or sharps are available. The concert key must remain representable on the selected instrument. Changing the key does not transpose the performance or respell previously entered notes. Try entering a new chromatic fret after the change.

Choose treble, bass, alto, tenor or either octave-down clef. Changing the clef adjusts the staff positions used to enter and select notes. The guitar’s octave transposition still applies exactly once.

An explicit sign stops an earlier change even if the two signs have the same value. An imported score can include one explicit key for every bar. **Inherit previous** removes the local change after bar 1. A neutral key instead writes a sign with zero sharps and flats. Setting the current effective value adds no hidden boundary.

## History and compatibility

These controls require a linear score. Set the meters, keys and clefs before writing [repeat sections](repeat-sections.md), or clear the repeats to edit the bar again.

Each change is a single Undo step. A refused edit leaves the music, selection and clipboards intact. If the result is unknown, check the same operation before attempting another change. Explicit Saves keep the grid and written context. [Comparing two Saves](saved-version-review.md) can show a timeline or score change with no changed note rows.

These actions are local to the active editor because the target depends on its named staff, bar and live selection. They grant no additional automation rights. The Rust session validates the target and submits a typed project command. The timeline owns one shared meter per measure. The staff owns its written keys and clefs. Existing snapshots already store those values. New operation records can prevent earlier versions from opening working state or history. Keep a compatible reader for projects edited with these controls.

## Checks

From the repository root with desktop dependencies installed, exercise the session, saved operations, editor and rendered controls.

```sh
cargo test --manifest-path crates/project-io/Cargo.toml --locked --offline --test bar_context
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test bar_context
npm test -- apps/desktop/test/bar-context.test.ts
npm run test:chrome -- apps/desktop/test/bar-context.chrome.ts
```
