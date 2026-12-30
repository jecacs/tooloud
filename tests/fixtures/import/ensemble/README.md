# Guitar Pro exercises for two guitars

[mixed.gp](mixed.gp) declares Guitar Pro 8.0.0. [mixed-gp7.gp](mixed-gp7.gp) uses the same score and declares Guitar Pro 7.2. Both are original synthetic exercises derived solely from [paired/with-rest.gp](../paired/with-rest.gp).

Both guitars use standard tuning and explicit mezzo-forte on every beat. Written pitches sound an octave lower. Both bars are in C major and 4/4 at an opening tempo of 120 quarter notes per minute. Guitar 1 plays eight eighth notes per bar in Voice 1. Guitar 2 reverses that alternating sequence in Voice 1 and keeps the original Voice 2 from the source exercise.

Guitar 2 Voice 2 opens each bar with a dotted eighth rest. The following sixteenth is written D5, sounding D4 (MIDI 62), on string 2 at fret 3. It starts at tick 720 and lasts 240 ticks at 960 ticks per quarter note. Its two absolute starts are frames 18,000 and 114,000 at 48 kHz. Across both bars the three occupied voices produce 16, 16, and 8 attacks. Bar, voice, and track definitions have distinct IDs. Both bars reuse the same beat, note, and rhythm definitions so an edit can demonstrate that written occurrences remain independent.

[chords.gp](chords.gp) and [chords-gp7.gp](chords-gp7.gp) add the open third string to each quarter in Guitar 2 Voice 2. Each of the six affected beats is one written event with D5 and G4, sounding MIDI 62 and 55 on strings 2 and 3. This raises the total to 46 sounding attacks. The first chords begin at frames 24,000 and 120,000 at 48 kHz and end at frames 48,000 and 144,000. The rest and sixteenth are unchanged. Each tone has its own identity within its chord. The original two archives keep their original bytes.

The master track lists raw track IDs `5 2` while their definitions appear in order `2 5`. Guitar 1 uses MIDI program 24 and Guitar 2 uses 25. The master bars carry plain meter and key declarations. All four archives store `VERSION` and `Content/score.gpif` in that order with timestamp 1980-01-01 00:00:00. The launcher marker in `VERSION` remains `7.0` in every archive. The GP7 variants change only the GPIF version and encoding declarations.

From the repository root, verify all four files offline with Python 3 and its standard library. Omit `--check` to regenerate the four archives.

```sh
python3 -IB tests/fixtures/import/ensemble/generate_ensemble.py --check
```

| File | SHA-256 |
|---|---|
| `mixed.gp` | `eb5819ada740b62b64b2450b35821e1ce6a21fabb4e2612dd932548ca3458117` |
| `mixed-gp7.gp` | `ce385fdbbf7f7fba89ff5c5c01276ba7417dbba9baa49e77150116cfbf3b6816` |
| `chords.gp` | `0aaebc709b4870f6a52fc820fd4848d361b6a08762036bb4f1d7fc8b226bec85` |
| `chords-gp7.gp` | `2abe90a94f7b13171f762259df5d1298a26e24e8ce6016c61755cb75af97b3b2` |
