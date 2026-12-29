# Original written vibrato exercises

These two exercises are synthetic. They adapt the standard guitar, quarter
notes and rests from the [GP7 dynamics exercise](../dynamics) and the
[GPX open-E control](../legacy). They share the same written stops and
vibrato owners. The GP7 file carries written changes of dynamic and a
palm-muted low E. The GPX file keeps a uniform dynamic and the low E is dead.
The GP7 stored ZIP identifies GPIF 7.2. Both GPX envelopes contain the same
GPIF 6.1.4 payload.

| Bar and beat | Notes | Tremolo-bar vibrato |
| --- | --- | --- |
| 1, 1 and 3 | Slight on open string 1. GP7 palm mute or GPX Dead on open string 6. | Wide |
| 1, 2 | Written quarter rest. GP7 has piano here. | None |
| 1, 4 | Open string 1 is clear. String 2 fret 1 has Wide. | Slight |
| 2, 1 | Open string 1 has Slight, using the same note definition as the opening chord. | None |
| 2, 2, 3 and 4 | Quarter rest, plain string 5 fret 2, quarter rest. | None |

Both versions reuse the opening beat definition. The reversed variant reverses
the note and beat tables and reverses the order of the tones in each chord.
All sounding positions and written owners remain the same.

Regenerate the six files from the repository root with Python's standard library.

```sh
python3 -B tests/fixtures/import/vibrato/generate_vibrato.py
```
