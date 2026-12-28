# MIDI preview position

The [Rust session](../../apps/desktop/session/src/preview.rs) can provide
musical positions for a linked notation and TAB cursor. The positions describe
silence as well as sounding material. The [MIDI preview](song-preview.md) still
uses the performed bars and note holds to schedule playback.

## Reply contract

When present, the top-level `cursor` contains one array for each entry in
`bars`, in the same order. Each entry is `[onset, frame, fraction]`.

- `onset` is the canonical exact offset in local quarter notes, in the same
  form as a projected cell onset. The offsets include starts of notes, tie
  continuations, rests and spaces across all parts and voices. They also
  include tempo cuts in that occurrence. Equal exact offsets share one entry.
- `frame` is the absolute integer frame at the reply's sample rate. The
  [playback plan's contexts](../../crates/playback-plan/src/lib.rs) supply
  tempo cuts. For a rhythmic anchor the session resolves the local offset
  through the timeline and rounds its exact elapsed time once.
- `fraction` is the offset divided by the measure's actual written length.
  This finite number is for interpolation between painted columns. The
  timeline and frame calculations use exact positions.

Offsets, frames and fractions increase strictly within the array. The first
entry has offset `"0"`, frame `bar.start` and fraction 0. The final entry has
the actual length, frame `bar.end` and fraction 1. It is the boundary of the
half-open bar, including at the end of the performance. A pickup uses its
actual length. Different performances of the same bar can reach one written
column at different frames and have different tempo cuts.

If the display map exceeds either budget, is unavailable or rounds adjacent
anchors to the same frame or fraction, the reply omits `cursor`. Audio
validation runs first and retains its existing refusals.

## Fractional loops

For [relative practice](practice-speed.md), the numeric frames already reflect the chosen speed. A fractional loop also returns a compact token for each selected anchor. The clock moves the anchor and the current frame to the same pass before interpolation. The optional token array must agree with the corresponding map. A missing or inconsistent array suppresses that map for the run.

## Cost and size

The session indexes one voice's ordered events at a time and borrows
contiguous slices by written bar. It collects exact offsets once per
performed written bar. Each new offset spends the number of its performed
occurrences from the 32,768-anchor budget before insertion. The same
budget includes bar boundaries and tempo cuts that add a new offset.
Empty space uses the [page's shared splitter](../../apps/desktop/session/src/page.rs).
A separate 262,144-unit budget charges scanned measures, ordinary events,
bar and voice combinations, gaps and projected space cells. Each gap
visit can stop the split before more cells are collected. This also bounds
scores with many silent voices whose space cells share their offsets.

The base cursor array excludes the optional phase tokens. At the supported maximum rate and duration the frame has at most nine
decimal digits. The nonnegative rational can use up to 40 characters, and
the pinned JSON float formatter uses a buffer of 24 bytes. Compact JSON uses
at most 80 bytes per anchor including its separator. Bar arrays and the
field add at most three bytes per performed bar plus 12 bytes. With 4,096
bars the field therefore adds at most 2,633,740 bytes.

The following byte counts use compact JSON with a session part name on each hold. Cursor bytes cover the array
value. The 256-bar example's full byte count includes the session's reply
envelope. The two synthetic controls count the preview object itself.

| Fixture | Rate | Anchors | Cursor bytes | Full bytes |
|---|---:|---:|---:|---:|
| 256-bar guitar example | 48,000 Hz | 1,536 | 30,724 | 136,712 |
| 256-bar guitar example | 44,100 Hz | 1,536 | 30,662 | 136,522 |
| Eight guitars on 256 bars | 48,000 Hz | 1,280 | 24,762 | 37,030 |
| Eight guitars on 256 bars | 44,100 Hz | 1,280 | 24,711 | 36,959 |
| One dense bar performed 256 times | 48,000 Hz | 32,768 | 887,069 | 916,379 |
| One dense bar performed 256 times | 44,100 Hz | 32,768 | 885,759 | 915,029 |

The [session tests](../../apps/desktop/session/src/preview/tests.rs) compare
the serialized preview with the projected pickup cells and exact frames at
both rates. They check repeated bars with an occurrence-specific tempo cut,
a map with collapsed frames, a 257th dense pass and a score whose many
silent voices exceed the work budget. The browser's cursor geometry and
native interaction are separate checks.
