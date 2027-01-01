# Let ring in the playback plan

A fretted chord can carry Let ring on one tone. The score keeps that tone's
written duration. The [playback plan](../../crates/playback-plan/src/lib.rs)
can extend its sounding release while adjacent ordinary events in the same
voice and bar play only other strings. The tone releases at a same-string
reattack, a rest, a gap or the end of the contiguous passage. At most it can
sound until the end of its bar. A resolved tie chain keeps its tied release.

The compiler scans the canonical events of voices with a mark in a performed
bar. A reverse pass tracks the nearest later attack on each string within
each contiguous passage and stores at most one extended offset per marked
note. Each pass through the bar maps that offset to its exact position and
rounds it to a frame through the existing tempo map. Attack positions,
velocities and written score data stay intact. Overlapping equal keys on one
MIDI route still share a hold. Separate routes keep independent holds. In the desktop preview, a later pluck on another string starts a new sound when it overlaps the extension of a ringing note at the same pitch. An onset shared by ordinary unison plucks still shares one attack. A tied continuation keeps its existing sustained sound.

## Verification

The [original headless fixtures](../../crates/playback-plan/tests/let_ring/mod.rs)
exercise one marked tone and one unmarked tone in a quarter-note chord. Both
tones attack at frame 0. A note on a third string occupies quarter two, then
the marked string reattacks at the start of quarter three. A tempo change
from 120 to 96 QPM starts halfway through the second quarter.

| Sample rate | Tempo | Unmarked release | Marked release and same-string reattack |
|---:|---|---:|---:|
| 48,000 Hz | 120 QPM | 24,000 | 48,000 |
| 44,100 Hz | 120 QPM | 22,050 | 44,100 |
| 48,000 Hz | 120 to 96 QPM | 24,000 | 51,000 |
| 44,100 Hz | 120 to 96 QPM | 22,050 | 46,856 |

Other fixtures exercise a rest, an uncovered gap, a gap shorter than one
frame, overlapping voices, independent parts and routes, repeated
occurrences, a bar boundary, tie precedence and the existing zero-frame
span error.

```sh
cargo test --locked --offline -p librecompose-playback-plan
cargo test --locked --offline -p librecompose-playback-plan --release
```

These are score-plan checks. Runtime dispatch and physical playback require
their own qualification.
