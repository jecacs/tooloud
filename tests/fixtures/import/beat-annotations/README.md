# GP7 beat text and beam grouping

These ZIP fixtures grow from the [synthetic pick-direction control](../pick-stroke/plain.gp).
Each contains one standard acoustic guitar on Voice 1 in C major, with
zero capo, program 24, constant quarter-note tempo 120 and written forte.

## Beat text

`plain.gp` is a byte-for-byte copy of the pick-direction control. The only
change in `text.gp` is the instruction “Lightly” on beat definition 0.
The score uses that definition twice with independent event identities.

| Onset in quarter notes | Value | Strings and frets | Text in `text.gp` |
| --- | --- | --- | --- |
| 0 | Eighth | 1 open | Lightly |
| 1/2 | Eighth | 2 fret 1 | |
| 1 | Eighth | 1 open | Lightly |
| 3/2 | Eighth | 2 fret 1 | |
| 2 | Quarter | 1, 2 and 3 open | |
| 3 | Quarter | Written rest | |

Change the first string 1 fret to 2, then Undo, Redo, Save and reopen.
Check both instructions and verify that the second string 1 note is still
open. The attacks and releases at 44.1 and 48 kHz agree between the two
imports before the edit.

`text-cdata.gp` uses one 2/4 bar with two written quarters, supported
positive master grouping, stem fields and default note articulation. The
second attack carries both static pickup properties and a single CDATA
instruction with 32 Unicode scalars, including precomposed é, decomposed
`e\u0301`, quotes and an ampersand. Its source string is in the generator.

`adjacent.gp` exercises two long labels on adjacent attacks in one 2/4
bar. The first is 32 capital W characters on open string 1 at quarter-note
onset 0. The second is 32 capital M characters on string 2 at fret 1 at
onset 1/2. Both attacks are eighths and both labels use a single CDATA
field. A written quarter rest fills the end of the bar.

## Beam grouping and the blank measure

`positive.gp` has three 2/4 bars with two quarters each, on open string 1
and string 2 fret 1. Its fourth bar has four absent voice slots.
`padded.gp` adds two zero-valued groups after the positive groups on
every master bar. Neither fixture has beat-level layout declarations.
The layout disclosure covers the source grouping. Playback has six
attacks, with releases through quarter 6 and a full span of eight quarters.

`padded-eighths.gp` uses the same master grid and repeats both notes as
eighths within each occupied bar for the two visible beams. Enter a fret
in the fourth measure and Undo to return it to a blank.

From the application root, verify exact ZIP bytes without modifying the
fixtures.

```sh
python3 -IB tests/fixtures/import/beat-annotations/generate.py --check
```
