# Hear vibrato in desktop preview

Write a long fretted note, select it in either the staff or TAB and choose **Slight vibrato** in **Playing techniques**. Start **Play MIDI preview**. Stop, change to **Wide vibrato** and play again. The pitch now travels farther on each cycle. Choosing the active button again clears that gesture.

To hear the difference on a chord, keep vibrato on just one string. Add **Wide tremolo-bar vibrato** to the attack. All pitched members now share the bar motion, and the original note keeps its own motion as well. The Track inspector identifies the selected technique and its preview behavior.

## Sound and timing

| Written gesture | Cycles per second | Slight peak | Wide peak |
| --- | ---: | ---: | ---: |
| [Note](note-vibrato.md) | 5 | ±15 cents | ±35 cents |
| [Tremolo bar](tremolo-bar-vibrato.md) | 4 | ±25 cents | ±55 cents |

These are desktop preview settings. Each gesture starts at the written pitch and follows a sine wave in elapsed output time. Simultaneous gestures add in cents. The written note, tuning, fret, nominal pitch, velocity and performed attack and release stay intact. A Dead stroke remains unpitched. An earlier release from damping ends that voice’s pitch motion. A fresh attack starts its own cycle. A clipped voice resumes at the age of its original attack. Count-in and the transport lead do not advance the cycle.

The preview gives each marked pitched attack its own oscillator, including equal pitches on different strings of one track. Overlapping unmarked pitches on that track share a hold unless a later pluck on another string overlaps an active [Let ring extension](let-ring-playback.md). A marked voice cannot swallow a plain attack or extend its own motion into a later note. Muting and soloing still use the track mix. Stop retires both the sound and its modulation.

A [slide, Hammer-on or Pull-off](fretted-transitions.md#hear-the-difference) changes how the player reaches the next note. Clear vibrato on either endpoint before adding that connection. A different string can keep its own vibrato. The vibrato effect is local to the desktop preview. It does not configure a MIDI device or a plugin.

## Limits and checks

The preview still allows 16,384 holds, 64 simultaneous voices and 256 queued voice lifetimes. A running metronome reserves one simultaneous voice. A dense unison can reach the limit sooner when each string needs independent expression. Unsupported timing or capacity is reported before sound starts. Remove some overlapping notes or turn off the running metronome if it uses the final voice.

The preview reply includes optional `vibrato` and `tremoloBarVibrato` strings on the corresponding pitched hold. Each is `slight` or `wide`. Absence means no such gesture. Both the audible holds and recurring practice timing use the same ordering. Existing unmarked scores keep their original hold encoding and the project storage format is unchanged.

From the repository root with the desktop dependencies installed, check grouping, note ownership and actual offline rendering.

```sh
cargo test -p librecompose-playback-plan --locked --offline
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test vibrato --test tremolo_bar
npm test -- apps/desktop/test/vibrato-sound.test.ts
npm run test:chrome -- apps/desktop/test/vibrato-sound.chrome.ts
```

The [browser tests](../../apps/desktop/test/vibrato-sound.chrome.ts) measure pitch from rendered samples at 44.1 and 48 kHz. Hardware, speakers and performance through an external interface require separate checks.
