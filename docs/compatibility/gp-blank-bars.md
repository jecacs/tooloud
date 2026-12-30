# Blank final measures in Guitar Pro import

An explicitly identified Guitar Pro 7 or 8 file can end with ordinary blank
measures across all guitars. Import review identifies the first blank measure
and the length of the shared span. After approval, the full grid opens in the
linked score and TAB. The musician can place the caret in a blank measure,
enter a fret and use Undo to return it to empty space. A written rest earlier
in the score stays a written rest. MIDI preview retains the ending timeline
and releases each sounded note within the written music.

See [the ordinary GP7 grouping exercise](gp-beaming.md) for a supported padded layout rule that also appears on the final blank measure.

## Qualified source

Every guitar needs a reached sounded note before the shared blank span and
complete written rhythm before it. Every part in each blank measure needs an
independent referenced staff bar with a plain G2 clef and exactly four plain
`-1` voice slots. The span must be consecutive and run to the end of the master
bar sequence. The scope excludes blank templates, interior holes, partial
track silence, pickups, repeats and simile marks. The existing
[track source checks](gp-track-source.md) still govern controls, supported
presets, the grid, references and techniques. MusicXML, MXL, GP5, GP6 and
Guitar Pro files identified only by their encoding keep their existing
qualification.

## Reader agreement and reconstruction

The pinned reader creates one empty voice with one placeholder quarter beat
for each proven blank staff bar. The adapter checks its empty bar and voice
state, empty beat, rhythm, effect and automation fields before the worker
compares its position with GPIF. A per-beat Let ring or Palm mute summary may
reflect the preceding beat. The placeholder has zero tones and counts as one
beat in the projection budget. The worker emits
a measure with ordinary attributes and no musical events.

The temporary worker schema 5 carries the original source identity, explicit
version, shared meters, first blank measure and count, and the length and tone
count of each written event in every part before that span. The session checks
the proof against the exact reconstructed scope. It requires a complete
written prefix and zero events in the claimed blank measures. The proof
exists only during import. The normal project owns the full measure grid and
the voices and events from the checked score.

## Linux checks

The [original generated exercises](../../apps/desktop/session/tests/import_blank_bars.rs)
cover GP7 and GP8 with one and two guitars, an earlier written rest, and chords
with Let ring and Palm mute on separate strings. They exercise explicit
review, refusal, fret entry, Undo, Redo and MIDI preview timing using the
headless session. Proof mutations cover a missing or changed inventory,
events inserted in the blank span, a missing earlier event or chord tone, and
inconsistent part and meter information.

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --offline --locked --test import_blank_bars
```
