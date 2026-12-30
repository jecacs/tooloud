# Fretted articulations in the playback plan

The [score compiler](../../crates/playback-plan/src/compile.rs) applies each
mark to its own tone. The written rhythm, pitch and guitar stop stay in the
score and the attack keeps its original position.

| Mark | Release of an untied tone | Attack velocity |
|---|---|---|
| Dead | Earlier of the written release and one eighth of a quarter after onset | Score dynamic |
| Staccato | Half the effective duration after onset | Score dynamic |
| Tenuto | Full duration | Score dynamic + 4 |
| Accent | Full duration | Score dynamic + 16 |
| Heavy accent | Full duration | Score dynamic + 32 |
| Ghost | Full duration | Half the score dynamic, rounded up |
| Natural or artificial harmonic | Full duration, derived harmonic key | Score dynamic |
| Tremolo picking | Original span in the plan, separate strokes in desktop preview | Score dynamic on each stroke |

Velocity is capped at 127. A tie chain retains its full release and uses only
the initiating tone's dynamic and emphasis. Dead, Ghost, harmonics and tremolo picking cannot be tied. The
compiler validates the original span, maps any new absolute release through
the tempo map and rejects a release that rounds to the attack frame. Each
repeat occurrence gets its own conversion.

[Desktop preview](fretted-techniques.md) keeps each of these additional marked tones independent of an overlapping plain pitch. It expands picking intervals in musical time before rounding each absolute position to a frame. The shared plan keeps the original performed span. This desktop expansion does not change the stored rhythm.

Each Dead stroke has `dead: true` on its performed note and its own
one-contributor hold. The hold carries the original route and key, and the
renderer uses the flag to select an unpitched transient. Dead strokes
can coincide with one another or a pitched unison on the same route. Equal
pitched keys on a route continue to coalesce when their spans overlap, with
velocity from the first contributor and the latest release among contributors. An
attack exactly at the release starts a new hold. A Dead reattack on a string
ends [Let ring](let-ring-playback.md) there under the same passage rules as
an ordinary fretted reattack. [Palm mute](palm-mute-playback.md) retains its
half-duration gate and full tied release.

## Verification

The [synthetic cases](../../crates/playback-plan/tests/articulation/mod.rs)
include quarter notes at 120 QPM starting at frame zero.

| Mark | Sample rate | Release frame |
|---|---:|---:|
| Dead | 48,000 Hz | 3,000 |
| Dead | 44,100 Hz | 2,756 |
| Staccato | 48,000 Hz | 12,000 |
| Tenuto | 48,000 Hz | 24,000 |

Further cases cover a stroke shorter than the Dead cap, absolute rounding at
a later onset, tempo changes within the sounding span, a staccato tuplet,
repeats and rejection after zero-frame shortening. Equal-key fixtures cover
both orders of a mixed chord, overlapping Dead strokes, a Dead between two
pitched contributors and independent part routes. Tied and loud passages
check emphasis at the initiating attack and velocity saturation.

```sh
cargo test -p librecompose-playback-plan --offline --locked articulation
cargo test -p librecompose-playback-plan --offline --locked
cargo test -p librecompose-playback-plan --offline --locked --release
```

These are Linux score-plan checks. Runtime synthesis, physical output and
native Apple Silicon have separate qualification.
