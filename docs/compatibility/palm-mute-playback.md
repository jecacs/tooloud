# Palm mute in the playback plan

Palm mute shortens the sounding span of an untied fretted tone to half its
effective musical length. The rule applies to one tone in a chord at a time.
It preserves the written rhythm, attack, pitch, velocity, MIDI route and
sustain. The MIDI preview uses duration to approximate damping. It uses the
same instrument sound for marked and unmarked tones.

The [compiler](../../crates/playback-plan/src/compile.rs) validates the original
span and resolves ties before applying Palm mute. A resolved tie chain plays
its full span with one attack. For an untied marked tone, the compiler adds
half the exact effective length to each occurrence's performance position.
It converts that absolute release through the existing tempo map and rejects
a shortened span if its release rounds to the attack frame.

A muted reattack on a string ends any prior [Let ring](let-ring-playback.md) on
that string within the existing passage rules. Equal keys on one route still
share a hold when their spans overlap. The hold lasts until the latest release
among its contributors, so a plain unison can mask the shortened tone. An
attack at the exact end of a hold starts a new one. Distinct routes have
independent holds.

## Verification

In the [synthetic quarter-note chord](../../crates/playback-plan/tests/palm_mute/mod.rs),
both tones attack at frame 0. The step from 120 to 60 QPM occurs one quarter of
the way into the written note.

| Sample rate | Tempo | Muted release | Plain release |
|---:|---|---:|---:|
| 48,000 Hz | 120 QPM | 12,000 | 24,000 |
| 44,100 Hz | 120 QPM | 11,025 | 22,050 |
| 48,000 Hz | 120 to 60 QPM | 18,000 | 42,000 |

Other fixtures check tuplets, repeat occurrences, absolute frame rounding,
zero-frame refusal, rests and gaps, same-string reattacks, tied chains,
equal-key unisons and overlap on shared and separate routes.

```sh
cargo test -p librecompose-playback-plan --locked --offline
cargo test -p librecompose-playback-plan --locked --offline --release
```

These checks qualify score-plan timing on Linux. Audible output, physical
devices and native Apple Silicon require their own verification.
