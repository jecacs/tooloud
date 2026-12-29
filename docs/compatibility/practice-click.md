# Count-in and metronome for score preview

Open **Guitar duo** and start from bar 1. In the preview readout, turn on
**Count-in**, **Metronome**, or both. In a compact window, open **Practice tools**
next to the track and scope. Use Tab to move through the two switches and Escape
to close the controls and return to their button.

- **Count-in** plays one bar of beats before the score begins, three for a 3/4 bar
  and four for a 4/4 bar. The readout shows the count, for example **Count 1 / 3**,
  then changes to the performed bar, tempo and meter. Count-in happens once each
  time you press Play, even when the preview loops.
- **Metronome** plays on each quarter-note beat during the preview and accents
  the first beat of each bar. With both switches on, one metronome click marks the
  first musical downbeat.
- At **50%** preview speed, a 120-QPM bar counts in at one second per beat. The
  guitars begin after four seconds plus the usual playback lead, or after three
  seconds in 3/4. The performed tempo reads 60 QPM and the authored tempo stays
  120 QPM.

Change either switch while stopped. Both switches start off when you open or
replace a score. Each open score keeps its own choices when you switch tabs.
The choices live in the open editor and require no score command or Save.
Use **Stop**, or Space when the score has focus, to stop during the count.
The master preview level and mute also control the click.

Clicks support full, explicitly metered 3/4 and 4/4 bars, and one scope can mix
the two. Count-in uses the first performed bar, whose meter alone sets the number
of count beats. The running metronome requires full 3/4 or 4/4 for every bar in
the performed scope, including repeats and empty bars. Pickups, shortened bars,
bars without a written meter and other meters such as 2/2 or 6/8 have no clicks.
If a click cannot be prepared for that scope, the preview reports the affected
bar or timing limit. Choose another scope or turn the click controls off and play
again. A score with a 64-voice peak can use count-in alone. The running click
reserves one voice, so its preview requires a whole-score peak of at most 63 even
for a sparse loop. It also requires a loop that supports the regular preview clock.

The [practice speed guide](practice-speed.md) describes the preview clock and
the separation between authored and performed tempo. The browser checks use the
synthetic scores and a silent output clock. Physical playback and native Apple
Silicon require separate qualification.
