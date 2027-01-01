# MIDI score preview

Play auditions the current committed score with a local Web Audio instrument. It uses
the audio context's actual sample rate. Each picked attack starts a triangle voice
with velocity and a short attack and release. A [connected phrase](fretted-transitions.md#hear-the-difference)
can carry one voice through several pitches. A Shift slide starts a new attack
as it reaches the next note. A [bend](bend.md) moves one string through a
series of pitches over that note’s duration.
The instrument belongs to MIDI preview. Project sound, plug-ins, audio clips,
recording and export are outside the preview scope.

The Rust session checks the session and revision, then compiles the immutable score
using the [playback plan](../../crates/playback-plan/src/lib.rs). Standard notation
and TAB share a single source for each note. The plan applies sounding
pitch, realized ties, dynamics and collisions between overlapping attacks on the
same part and key. A held key can retrigger after release. Distinct parts retain
their own holds. The preview leaves the document, revision and history alone.

## Timing

Choose a [relative practice speed](practice-speed.md) while stopped. The rate applies to every track and every tempo change. Play captures the percentage, range and [practice switches](practice-click.md). A later selection takes effect on the next Play. The count takes one performed bar before the score clock starts. The metronome uses the same beat positions as the score.

Rust uses the exact performance form and tempo. Every played occurrence has a
half-open sample-frame range, including bars of rests and repeated occurrences.
A tempo change within a bar changes its timing and keeps its bar number. The
[playhead](score-playhead.md) uses [Rust timing anchors](preview-position.md)
for each occurrence. Play starts at the first occurrence of the caret bar.
[Loop](loop-range.md) uses the selected whole bars or the caret bar when
nothing is selected. A hold crossing the start restarts once for its remaining
duration. A hold crossing the loop end releases at that boundary. The range
needs a sounding hold somewhere within it. Without Loop, playback reaches the end
of the score, including trailing silence. The instrument's envelope has no
audible sample in a one-frame hold, so the preview refuses a hold that lasts
one output frame in the selected range, including after a jump or loop cut.

After the short audio lead, the transport shows the meter and exact quarter-note
rate at the current performed frame, even when Follow is off. A tempo cut, bar
boundary or loop wrap shows the new value on its first frame. A repeated bar
can play at a different rate on each pass. An unmetered occurrence shows
**Unmetered**. The meter and rate return to the editor readout when playback ends.

The session sends an optional map with one entry per performed bar and up to
8,192 tempo cuts in total. Each bar starts with the rate in force and any later
cuts use absolute output frames. A rate is a reduced fraction or a decimal
integer. If a rounded cut collides with another cut or with the bar's exclusive
end, the session omits the map. A missing or invalid map leaves playback and
the independent playhead intact. The display then uses a matching loaded
measure's meter when available and labels the score's authored rate or its variation.

The sample clock drives scheduling and the playhead. Preview starts with a 30 ms
lead and fills a 100 ms scheduling window before connecting the output.
After connection, it can queue notes and clicks up to 250 ms ahead to cover
short interruptions to refilling. Stop, a new Play, an interruption or
closing the view retires the graph and its output. An unavailable or interrupted
output, a missed scheduling deadline or a refused score is reported in the window.
Stop and replacement detach the graph immediately. The sound-quality pass still
needs to measure whether these abrupt cuts produce a click.
After a natural end, preview keeps the output open for its reported positive
output latency, up to 250 ms, without scheduling more sound. Without a usable
report it closes at the graph end. Synthetic tests cover this output lifetime.
Device drain behavior remains to be qualified.

## Scope and limits

- Output sample rates from 32 to 192 kHz.
- Up to 10 minutes, 4,096 performed bars, 16,384 note holds, 64 simultaneous voices
  and 32 performed pitched parts. The shared planner also limits its input size.
  The output queue holds up to 256 active and scheduled voices. If a passage
  cannot be queued in time, playback stops with an error.
- Explicit performance order and tempo drive preview. Supported
  [repeat sections](repeat-sections.md) play when the written signs agree
  with that order. Unsupported repeat marks, written tempo instructions
  the planner would ignore and grace notes it cannot play cause a visible refusal.
- Empty or wholly silent scores, performed unpitched percussion, audio clips and
  timing that cannot be represented at the output rate cause a visible refusal.

## Controls

In the [original guitar XML](../../tests/fixtures/import/guitar.musicxml), the open
first string sounds E4 (MIDI 64). Fret 2 changes the same note to sounding F♯4
(MIDI 66), written F♯5. Undo and Redo move between these pitches. The only quarter
note spans frames 0 through 23,999 at 48 kHz, or 0 through 22,049 at 44.1 kHz.
The remainder of the bar is silent until the respective exclusive end at
96,000 or 88,200 frames.

The [Rust module tests](../../apps/desktop/session/src/preview/tests.rs) check
the imported control, play ranges, explicit form and tempo, and refusals.
[Player unit tests](../../apps/desktop/test/preview.test.ts) exercise clock and
output ownership with deterministic fake contexts.
[Mounted transport tests](../../apps/desktop/test/transport-display.chrome.ts)
check the built-in duo with Follow off and use a simulated meter and tempo map
to exercise stepped labels and fallback in the window.
[Offline Chrome tests](../../apps/desktop/test/preview.chrome.ts) exercise the
same scheduled instrument with Web Audio nodes and measure finite samples,
pitch, rest silence and bar loop boundaries. Physical output and native macOS
behavior require separate checks.
