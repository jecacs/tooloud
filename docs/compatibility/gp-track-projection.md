# Guitar Pro 7 and 8 track projection

Open the [original duo fixture](../../tests/fixtures/import/tracks/duo.gp) and review
the import. The project keeps the two guitars in master-track order. The first
guitar plays an open E4 at the start of the bar. The second plays the same note
on the first two beats. On the second guitar, change the first open string to
fret 2. That attack becomes F♯4 in playback, with the corresponding written
F♯ in the octave-transposing treble staff and fret 2 in TAB. The other attacks
keep their pitches and fingerings. Both guitars use the same timeline and MIDI
preview.

## Supported inputs

- Multipart import requires an explicit GP7 or GP8 version that agrees with the
  container and any encoding declaration. One to eight standard six-string
  guitars share one master bar sequence. Each has one staff, Voice 1 and no capo.
  This section describes the one-voice route. If any guitar uses Voice 2, see
  [the additional checks for all parts](gp-ensemble.md).
- The editable profile requires complete ordinary written bars with independent
  notes or rests. A shared opening quarter-note tempo may be supplied. An omitted
  opening tempo uses the existing 120 BPM playback default. Uniform dynamics may
  differ between guitars. The review reports omitted source tempo markings and
  possible changes to the appearance of [written dynamics](written-dynamics.md).
  Signs appear at matching note or chord attacks.
- Parts use their one-based order for the guitar labels. Review lists omitted
  source names, layout, eligible static presets and display settings. When the
  part view configuration identifies slash display, the review names the affected
  guitar. An unrecognized configuration produces a score-wide omission for its
  display settings, including possible slash notation. The sounded notes and
  playback come from the checked GPIF. Each guitar must pass the same musical
  profile checks. Unsupported techniques or mismatched source facts block
  installation of the project.
- GP5, GP6 and unidentified GP-family scores use their existing single-guitar
  paths. MusicXML and MXL retain their existing editability rules.

## Projection and validation

The isolated worker checks GPIF references in master-track order and runs one
pinned reader on the checked payload. Each returned guitar must agree with the
independent source facts for setup, bars, rests, rhythm, string stops and pitch.
The adapter emits one bounded MusicXML validation input with one declaration per
guitar and one copy of authored master tempo. XML child indices map back to
one-based source part, measure and beat. Reusing a source beat or note creates
separate canonical occurrences with separate identities.

The worker and host use the aggregate score budgets across all tracks, including
the input, expanded XML, beat and note occurrence, and result limits. The host
checks the typed proof of the shared opening tempo and each part's dynamics
before accepting an editable project. The installed project, undo history and
storage are owned by the Rust session.

## Reproduce the portable checks

Regenerate the original fixture with the
[fixture instructions](../../tests/fixtures/import/tracks/README.md).
Use the locked [desktop setup](../../apps/desktop/README.md#set-up-once) and run
the import controls on Linux from the repository root.

```sh
node --check apps/desktop/import/read-gp.mjs
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline \
  --test import_tracks --test import_gp --test import_modern --test import_legacy --test import
```

Repeat the Rust command with `--release`. The controls check track order, unison
and repeated occurrences, unequal local rhythmic patterns, per-guitar dynamics,
one shared tempo, track and occurrence limits, and whole-file refusals with
source locations. The session walkthrough exercises review, cancellation, a
fret edit on the second guitar, Undo, Redo, MIDI timing, Save and reopen.
Full Guitar Pro compatibility, native windows and hardware playback need
separate qualification.
