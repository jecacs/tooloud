# Explicit GP7 levels fixture

`explicit-levels.gp` is an original synthetic one-bar, 4/4 standard-guitar exercise. It adapts the repository's `../s1-guitar-synthetic-tempo.gp` and uses the independent palm-muted low E note definition from `../palm-mute/mixed.gp`. The stored ZIP contains `VERSION` (7.0) and `Content/score.gpif` (explicit 7.2).

- Tempo is 120 quarter notes per minute at the start of the first bar.
- Beat 1 has open strings 1 and 6 at forte. Only string 6 is palm muted.
- Beat 2 is a written quarter rest with piano. Beat 3 reuses the first-string note definition and is mezzo-forte.
- Beat 4 is an unmarked written quarter rest.

The checked `explicit-levels.gpif` source is the original score member. From the repository root, run `python3 tests/fixtures/import/generate_paired_and_dynamics.py` to recreate this archive and the paired exercises. Add `--check` to compare all four files byte for byte without writing.
