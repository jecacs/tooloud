# Practise at a fixed relative speed

Open **Guitar duo, 20 bars**, choose bar 1, enable **Loop bar** and set **Preview speed** to **50%**. Press Space on the sheet. Both guitars start together. The second guitar attacks again after one second and the bar repeats after four seconds. The notes keep their pitch. During playback the transport shows 60 quarter notes per minute. Stop returns to the editing position and the written rate of 120.

Choose 25%, 50%, 60%, 70%, 80%, 90% or 100% while stopped. The setting also works without a loop. Each open score starts at 100% and holds its choice until you close it. The choice is local to the [desktop preview](song-preview.md). It creates no project edit, Undo entry, saved preference or external control right.

## What Play captures

The [editor](../../apps/desktop/src/editor/editor.ts) sends one preview request for the live session, revision and actual sample rate. Loop requests and slower playback include `practice` with `percent`, `startBar` and `throughBar`. The last field is the inclusive final bar for a loop or null for a one-shot preview. A [count-in or metronome](practice-click.md) also uses this object at 100%, including one-shot playback. Ordinary 100% playback to the end with both switches off retains the existing JSON shape. The internal Rust `PreviewCall` now takes an optional `practice` field. Direct Rust callers can set it to `None` for the original request.

The [session](../../apps/desktop/session/src/preview/practice.rs) resolves the first performed occurrence, checks [range continuity](loop-range.md) and returns the verified request with the first and last occurrence indexes and the normalization peak. A score with no sound or a silent loop is refused. A one-shot that starts in trailing rests can finish silently. The ten-minute limit applies to the complete score at the selected speed, even when the loop is short.

## Repeated frames

The [shared planner](../../crates/playback-plan/src/compile.rs) still resolves ties, techniques and repeated occurrences at the real output rate. For an exact elapsed time in seconds, the desktop projects each edge at `seconds × rate × 100 / percent` and rounds once from score origin, with half frames rounded up. A Dead stroke lasts at most 60 ms from its original attack, before clipping. The startup lead remains 30 ms.

| Reply mode | Behavior |
| --- | --- |
| `integral` | One-shot playback or a loop with an exact whole-frame period. |
| `fractional` | A loop whose length falls between frames. Each pass uses the accumulated fraction to place attacks, releases, bars, metronome beats, tempo cuts and cursor anchors. |
| `compatibility` | At 100% only, a previously playable loop that fails one of the repeated-span safety checks keeps its old fixed frame count and original gain. The toolbar shows **Compatibility timing**. Rounding error may accumulate for this loop. This mode is unavailable if the full performed timeline contains [vibrato](vibrato-preview.md), [a bend](bend.md) or [a fretted transition](fretted-transitions.md), even outside the range. |

Before repeating, Rust checks the original rounded clip, then checks the exact period for every possible phase. Each repeated bar must occupy at least one frame. Each sounding interval must occupy at least two. Releases precede attacks at a shared boundary. At most 64 voices may sound together. The larger of the full first-pass and recurring peaks sets the gain, so a later denser pass can lower the initial level. When a new speed cannot meet these limits, choose another speed or range. No note is silently removed to meet the limit.

The [core projection](../../crates/project-core/src/tempo/projection.rs) keeps the exact subframe order needed for admission. It supplies one bounded integer per edge to the [desktop clock](../../apps/desktop/src/playback/preview-clock.ts). For a period represented by whole frames `M`, increment `A` and denominator `D`, the offset of an edge on pass `k` is its initial rounded frame relative to the range start plus `k × M + floor((k × A + offset) / D)`. Here `offset` is the edge's integer token. The finite representation covers every reachable pass on the safe sample clock. An admitted pass lasts at least two frames and begins after a positive lead.

The player verifies required timing before scheduling. It connects the initial output only after the first group of voices is prepared. If setup exceeds the five-second startup budget or misses the first attack, the player retires the disconnected graph. A bad optional [cursor](preview-position.md) or context map suppresses just that display. The readout shows the effective rate for a verified performed cut and identifies an authored fallback separately. Stop, tab replacement and a newer Play retire the previous output immediately, even when a host reply is still on its way.

## Checks

From the repository root with [desktop dependencies](../../apps/desktop/README.md#set-up-once) installed, run the focused checks.

```sh
cargo test --locked --offline -p librecompose-project-core --test recurring_frames
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test practice_preview --lib
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --bins
npm test -- apps/desktop/test/practice-speed.test.ts
npm run test:chrome -- apps/desktop/test/practice-speed.chrome.ts
```

The [sample-clock tests](../../apps/desktop/test/practice-speed.test.ts) exercise stepped tempos, malformed replies, expiry and cancellation. The [mounted checks](../../apps/desktop/test/practice-speed.chrome.ts) use a real session and a silent clock. They establish scheduling and screen behavior. Physical output and native Apple Silicon require their own checks.
