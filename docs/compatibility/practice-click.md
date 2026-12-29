# Count-in and metronome for score preview

Open **Guitar duo** and start from bar 1. In the preview readout, turn on
**Count-in**, **Metronome**, or both. In a compact window, open **Practice tools**
next to the track and scope. Use Tab to move through the two switches and Escape
to close the controls and return to their button.

- **Count-in** plays one bar of beats before the score begins. The readout shows
  **Count 1 / 2** for 2/4 or 6/8, **Count 1 / 3** for 3/4 or 9/8, and
  **Count 1 / 4** for 4/4 or 12/8. It displays the written meter during the count,
  then changes to the performed bar, tempo and meter. When the preview cannot supply the count-in
  meter, the count continues. The readout shows a dash with **Meter unavailable**
  as its tooltip and accessible label.
  Count-in happens once each time you press Play, even when the preview loops.
- **Metronome** plays on each quarter-note beat in 2/4, 3/4 and 4/4 and on each
  dotted-quarter pulse in 6/8, 9/8 and 12/8. It accents the first beat of each bar.
  With both switches on, one metronome click marks the first musical downbeat.
- At **50%** preview speed, a quarter note at 120 QPM takes one second. Score
  playback begins after the usual playback lead plus two seconds in 2/4, three
  in 3/4 or 6/8, four in 4/4, four and a half in 9/8, or six in 12/8.
  The dotted-quarter pulses come 1.5 seconds apart. The performed tempo reads
  60 QPM and the authored tempo stays 120 QPM.

Change either switch while stopped. Both switches start off when you open or
replace a score. Each open score keeps its own choices when you switch tabs.
The choices live in the open editor and require no score command or Save.
Use **Stop**, or Space when the score has focus, to stop during the count.
The master preview level and mute also control the click.

Clicks support full, explicitly metered 2/4, 3/4, 4/4, 6/8, 9/8 and 12/8 bars in
the same scope. The first performed bar sets the count-in pulses. The running
metronome requires a supported full bar for every occurrence in the performed
scope, including repeats and empty bars.
Pickups, shortened bars, bars without a written meter and other meters such as
1/2, 2/2, 4/8, 5/8 and 12/16 have no clicks.
If a click cannot be prepared for that scope, the preview reports the affected
bar or timing limit. Choose another scope or turn the click controls off and play
again. A score with a 64-voice peak can use count-in alone. The running click
reserves one voice, so its preview requires a whole-score peak of at most 63 even
for a sparse loop. It also requires a loop that supports the regular preview clock.

## Try a 6/8 loop

Import a full 6/8 bar at 120 QPM. Select the bar, enable Loop, turn on both
practice switches and set the speed to **50%**. The first pulse groups the first
three eighth notes and the second pulse groups the remaining three. The readout
shows **Count 1 / 2**, then **Count 2 / 2**, with **Count-in meter 6/8**.

At 48 kHz, the [controlled browser check](../../apps/desktop/test/practice-tools.chrome.ts)
records count clicks at frames 1,440 and 73,440. The opening note and the first
running accent start at 145,440, the second pulse starts at 217,440, and the next
pass starts with one accent at 289,440.

## Count into 9/8 or 12/8

Select a full 9/8 or 12/8 bar at 120 QPM. Enable Loop and both practice
switches, then set the speed to **50%**. The first click is accented and each
click starts a group of three eighth notes. In 9/8 the display counts to three
with **Count-in meter 9/8**. In 12/8 it counts to four with **Count-in meter 12/8**.

At 48 kHz, the [controlled browser check](../../apps/desktop/test/practice-tools.chrome.ts)
counts at frames 1,440, 73,440 and 145,440 for a selected 9/8 bar. The opening
note and running accent start together at 217,440. In 12/8, the fourth count
click starts at 217,440 and the opening note and running accent start at 289,440.
Each loop pass starts with the running accent.

## Try a two-beat loop

Import a full 2/4 bar at 120 QPM with one opening quarter note followed by a
quarter rest. Select its first bar, turn on both switches, enable Loop and set
the speed to **50%**. The readout shows **Count 1 / 2**, then **Count 2 / 2**.
One accent sounds with the opening note. The metronome also clicks on the rest,
and the next pass starts with another accent.

The [controlled browser check](../../apps/desktop/test/practice-tools.chrome.ts)
uses a 48 kHz clock and a 30 ms playback lead. Its two count clicks start at frames
1,440 and 49,440. The opening note and the first running accent start at 97,440,
the click on the rest starts at 145,440, and the next downbeat starts at 193,440.

The [practice speed guide](practice-speed.md) describes the preview clock and
the separation between authored and performed tempo. The browser checks use the
synthetic scores and a silent output clock. Physical playback and native Apple
Silicon require separate qualification.
