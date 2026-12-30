# Fretted articulations in the desktop session

Select a tone with written duration in a fretted part. Apply Dead, Staccato, Accent, Heavy accent or Tenuto to that tone. Different tones of one chord can carry different marks. Clear the current mark before applying another mark to the same tone. This includes switching to or from Let ring and Palm mute.

## Session contract

Send a named edit in the `edits` list of a `submit` call.

```json
{"do":"setArticulation","note":"<issued note name>","articulation":"dead","enabled":true}
```

The `articulation` value is `dead`, `staccato`, `accent`, `heavyAccent`, `tenuto`, `ghost`, `naturalHarmonic`, `artificialHarmonic`, `tremoloEighth`, `tremoloSixteenth` or `tremoloThirtySecond`. Each field is required exactly once. An edit must be a JSON object with a string `do` field. The note name comes from the current session's page. Set `enabled` to `false` to clear the named mark. Clearing a different mark or setting the same one again yields `unchanged` and preserves Redo.

The [harmonic, ghost and picking choices](fretted-techniques.md) apply to one selected note. They cannot share the note with another technique, a tie or a transition, or share its attack with tremolo-bar vibrato. A harmonic note also carries `harmonic` with its performed `key` and relative `touch` fret. The editor uses the original pitch and stop for editing.

The session sends one typed command for each edit. The core applies edits in batch order and rejects the whole batch if one edit fails. An articulation requires a fretted tone with written duration. Applying Dead also requires removing any tie to or from the tone. A same-tone conflict asks the musician to clear the existing mark.

The page includes `articulation` on each marked tone. Dead retains the note's original identity, stopped pitch and string and fret. A change creates no notes or events. The written gaps and cursor positions follow the same score timing. Duplicate and Paste before each issue independent identities for the copied tones and preserve their marks.

Undo restores the prior mark. An exact retry after Undo returns the original receipt and the current page. Reusing the operation ID with a changed edit produces an operation conflict. The first Save adopts live session history and subsequent edits go through the project's managed writer. A saved reopen or accepted recovery keeps the marks and starts a fresh session history. Recovered changes remain dirty until Save.

## Headless checks

Run the [articulation wire tests](../../apps/desktop/session/tests/articulation.rs) with the [existing Palm mute](../../apps/desktop/session/tests/palm_mute.rs) and [whole-bar tests](../../apps/desktop/session/tests/measures.rs) from the repository root.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --offline --locked --test articulation --test palm_mute --test measures
```

The tests use original synthetic scores and a temporary project library on Linux. Browser interaction, the native window and device playback require separate checks.
