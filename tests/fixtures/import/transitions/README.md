# Synthetic GP7 guitar transitions

These original Too Loud exercises are distributed under the [Too Loud Source License 1.0](../../../../LICENSE). [The generator](generate_transitions.py) writes explicit GPIF 7.2 scores and wraps each in a ZIP with stored entries and fixed timestamps. Each score has one standard-tuned acoustic guitar, one staff, one voice and complete 4/4 bars of plain quarter notes and rests. The exercises are generated from the source declarations below.

The first and sixth strings use GPIF indices 5 and 0. Open on string 1 is written E5 and sounds at MIDI 64. Fret 3 is written G5 and sounds at MIDI 67. On string 6 the same two frets are written E3 and G3 and sound at MIDI 40 and 43.

| Fixture | Source facts and expected import |
| --- | --- |
| `clean.gp` | First-string frets 0 and 3 on beats 1 and 2, followed by two written rests. Opens without a transition. |
| `shift-up.gp`, `shift-down.gp` | First-string frets 0 to 3 or 3 to 0 on beats 1 and 2. `Slide/Flags` is `1` on the first beat. Opens with one Shift slide. |
| `legato-up.gp`, `legato-down.gp` | The same two directions with `Slide/Flags` set to `2`. Opens with one Legato slide. |
| `hammer-up.gp`, `pull-down.gp` | `HopoOrigin/Enable` on the first beat and `HopoDestination/Enable` on the second. Opens with a Hammer-on from fret 0 to 3 or a Pull-off from fret 3 to 0. |
| `sibling-shift.gp` | Both attacks contain strings 1 and 6. The declared Shift slide belongs to string 6 only. The first chord lists its low string first and the second chord lists its high string first. The note definitions are in descending ID order. |
| `reused-origin-definition.gp` | The first-string frets are 0, 3, 0 and 5. Beats 1 and 3 reference the same marked GPIF note. Opens with two independent Shift slides on beats 1–2 and 3–4. |
| `missing-hopo-destination.gp` | The Hammer-on source has its origin declaration only. Review only. |
| `mixed-slide-flags.gp` | The Shift source uses flags `3` for both Shift and Legato. Review only. |
| `skipped-rest.gp` | The Shift origin on beat 1 precedes a written rest and the fret-3 note starts on beat 3. Review only. |
| `cross-bar.gp` | The Shift origin is on beat 4 of bar 1 and the fret-3 note is on beat 1 of bar 2. Review only. |

Regenerate and compare the fixture archives from the application root with Python's standard library.

```sh
python3 -IB tests/fixtures/import/transitions/generate_transitions.py
python3 -IB tests/fixtures/import/transitions/generate_transitions.py --check
```
