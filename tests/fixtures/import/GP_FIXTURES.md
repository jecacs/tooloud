# Synthetic GP-family guitar controls

[build_gp.py](build_gp.py) serializes the existing Too Loud S1 guitar note `g1` under the [Too Loud Source License 1.0](../../../LICENSE). The same note and three quarter rests are in [guitar.musicxml](guitar.musicxml). The controls were authored for Too Loud. They contain no outside score, audio, alphaTab output or recorded performance.

| Fixture | Independent expectation |
|---|---|
| `s1-guitar-synthetic.gp` | One guitar staff and one voice in G major and 4/4. The open high string is GPIF string index 5, which becomes Too Loud string 1 at fret 0. Written E5 sounds as E4, MIDI 64. One note/event identity survives fret 2, Undo and Redo with MIDI 64 → 66 → 64 → 66. The other three beats are literal quarter rests. |
| `s1-guitar-synthetic-tempo.gp` | The same score with one encoded quarter-note tempo 90 at the start of the first bar. Rust retains the mark. The editor offers review only. The archive uses deflate for the score payload. |
| `s1-guitar-synthetic-dynamic.gp` | The same score with one encoded forte at the opening beat. Rust retains the mark. The editor offers review only. |

The stored positive control contains no tempo, dynamic, tie, grace note, repeat or direction. alphaTab synthesizes a playback default of 120 BPM. The import consults the GPIF source automation table to distinguish that default from a written tempo. AlphaTab note spelling is checked against the exact GPIF note. The literal `VERSION` member describes the container as `7.0`. Fixtures intentionally omit a major Guitar Pro application version so the source is reported as GP family with unknown version.

Run `python3 tests/fixtures/import/build_gp.py` from the application root to regenerate the test copies. The stored entries use a fixed timestamp, and the deflated companion uses the Python standard library ZIP writer.

The [GP5 regression](../../../apps/desktop/session/tests/import_gp.rs) encodes the same S1 quarter as two open high-E eighths followed by the same three rests, using a minimal GP5 5.00 stream generated in memory. The ordinary and tied variants differ by one continuation-type byte. The ordinary variant produces two potential attacks in the headless model. The tied variant is refused at bar 1, beat 2 before projection. A continuation without an origin is refused at bar 1, beat 1.
