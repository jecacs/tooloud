# Synthetic GP7 guitar bends

These original Too Loud exercises are distributed under the [Too Loud Source License 1.0](../../../../LICENSE). [The generator](generate_bends.py) reuses the [transition fixture builder](../transitions/generate_transitions.py) for the deterministic GP7 ZIP envelope and ordinary quarter-note score. It adds explicit GPIF bend properties. No external score, performance or recording is used.

Each fixture uses one standard-tuned acoustic guitar and one full 4/4 bar. The first beat is a stopped G on string 1 fret 3 (written G5, MIDI 67), unless the table specifies a different spelling. The second beat is open E on string 1 (written E5, MIDI 64). Beats 3 and 4 are explicit quarter rests unless indicated. Points below give the authored time as a percentage and height in quarter tones. GPIF stores 25 units per quarter tone.

| Fixture | First tone and expected import |
| --- | --- |
| `gp7-clean.gp` | Plain G with a plain unison on string 2 fret 8. Opens without a bend. |
| `gp7-early-sibling.gp` | `[[0,0],[50,4],[100,4]]` on string 1. The string 2 unison stays plain. |
| `gp7-tempo.gp` | Same as the early bend with an explicit opening tempo of 120 quarter notes per minute. |
| `gp7-late.gp` | `[[0,0],[73,4],[100,4]]`. Same endpoints as the early bend. |
| `gp7-rise.gp` | `[[0,0],[100,4]]` with no middle point. |
| `gp7-prebend.gp` | `[[0,4],[100,4]]` on the stopped G. |
| `gp7-release.gp` | `[[0,4],[100,0]]` on the stopped G. |
| `gp7-arch.gp` | `[[0,0],[23,4],[100,0]]` with one exact interior point. |
| `gp7-plateau.gp` | `[[0,0],[23,4],[79,4],[100,0]]` with two exact interior points. |
| `gp7-reused.gp` | Opening unison as in the early bend. Beat 3 reuses the same bent Note definition and opens as a second independently editable occurrence. |
| `gp7-flat-quarter.gp`, `gp7-flat-raised.gp` | Written G-flat 5, MIDI 66, string 1 fret 2. Flat pre-bends hold at one and four quarter tones respectively. |
| `gp7-sharp.gp` | Written F-sharp 5 at the same stop as G-flat. The bend rises to a whole tone at 50%. |
| `gp7-missing-marker.gp` | Same as the early bend with the `Bended` marker removed. Stays uneditable. |

Regenerate and compare the fixture archives from the application root with Python's standard library.

```sh
python3 -IB tests/fixtures/import/bends/generate_bends.py
python3 -IB tests/fixtures/import/bends/generate_bends.py --check
```
