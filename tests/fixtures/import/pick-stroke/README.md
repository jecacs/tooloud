# Repeated pick directions

These are original synthetic standard acoustic guitar exercises in a ZIP
with an explicit GPIF version of 7.2. Both contain one 4/4 bar in C major
at 120 quarter notes per minute, with program 24, zero capo and uniform
written forte on Voice 1. The source reuses two beat definitions.

| Onset in quarter notes | Beat definition | Duration | Strings and frets | Direction in `repeated.gp` |
| --- | --- | --- | --- | --- |
| 0 | 0 | Eighth | 1 open | Up |
| 1/2 | 1 | Eighth | 2 fret 1 | Down |
| 1 | 0 | Eighth | 1 open | Up |
| 3/2 | 1 | Eighth | 2 fret 1 | Down |
| 2 | 2 | Quarter | 1, 2 and 3 open | |
| 3 | 3 | Quarter | Rest | |

In `plain.gp` both direction properties are absent. Both inputs retain
the same static pickup tone and volume settings on definition 0. The
generator checks that removing the two direction declarations, including
the empty property container on definition 1, recovers the exact control
bytes.

The expected seven tone attacks start at five distinct positions. At
48 kHz their start frames are 0, 12000, 24000, 36000 and 48000, the last
hold ends at 72000, and the bar ends at 96000. At 44.1 kHz those values
are 0, 11025, 22050, 33075, 44100, 66150 and 88200.

For the edit exercise, change the string 1 fret at onset 0 to fret 2.
Undo, Redo and save the score. Reopen it and check that all four written
occurrences keep their directions and only the first fret has changed.

From the application root, run the generation check with Python 3.

```sh
python3 -IB tests/fixtures/import/pick-stroke/generate.py --check
```
