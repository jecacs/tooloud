# Guitar Pro exercises for two guitars

[mixed.gp](mixed.gp) declares Guitar Pro 8.0.0. [mixed-gp7.gp](mixed-gp7.gp) uses the same score and declares Guitar Pro 7.2. Both are original synthetic exercises derived solely from [paired/with-rest.gp](../paired/with-rest.gp).

Both guitars use standard tuning and explicit mezzo-forte on every beat. Written pitches sound an octave lower. Both bars are in C major and 4/4 at an opening tempo of 120 quarter notes per minute. Guitar 1 plays eight eighth notes per bar in Voice 1. Guitar 2 reverses that alternating sequence in Voice 1 and keeps the original Voice 2 from the source exercise.

Guitar 2 Voice 2 opens each bar with a dotted eighth rest. The following sixteenth is written D5, sounding D4 (MIDI 62), on string 2 at fret 3. It starts at tick 720 and lasts 240 ticks at 960 ticks per quarter note. Its two absolute starts are frames 18,000 and 114,000 at 48 kHz. Across both bars the three occupied voices produce 16, 16, and 8 attacks. Bar, voice, and track definitions have distinct IDs. Both bars reuse the same beat, note, and rhythm definitions so an edit can demonstrate that written occurrences remain independent.

The master track lists raw track IDs `5 2` while their definitions appear in order `2 5`. Guitar 1 uses MIDI program 24 and Guitar 2 uses 25. The master bars carry plain meter and key declarations. Both archives store `VERSION` and `Content/score.gpif` in that order with timestamp 1980-01-01 00:00:00. The launcher marker in `VERSION` remains `7.0` for both. The GP7 variant changes only the GPIF version and encoding declarations.

From the repository root, verify both files offline with Python 3 and its standard library. Omit `--check` to rewrite the two archives.

```sh
python3 -IB tests/fixtures/import/ensemble/generate_ensemble.py --check
```

| File | SHA-256 |
|---|---|
| `mixed.gp` | `eb5819ada740b62b64b2450b35821e1ce6a21fabb4e2612dd932548ca3458117` |
| `mixed-gp7.gp` | `ce385fdbbf7f7fba89ff5c5c01276ba7417dbba9baa49e77150116cfbf3b6816` |
