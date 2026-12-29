# Write a repeat with two endings

On a guitar score, put a different note on the first beat of bars 1, 2, 3 and 4. Use the same string so the four fret numbers are easy to follow. Stop playback, clear any range selection and place the caret in bar 2.

1. In **Measures**, choose **Alternate ending**. In **Repeat section**, select **First and second endings**.
2. Set **Start bar** to 1. Start the first ending at bar 2 and the second ending at bar 3. Set **Last bar** to 3 and choose **Apply**.
3. Return to bar 1, turn Loop off and start **Play MIDI preview**. Watch the score return to bar 1, then skip the first ending on the second pass.
4. Stop and change the fret of the note in bar 1. Play from the beginning again. The new pitch sounds on both passes. One Undo restores the previous fret on both.

At 120 quarter notes per minute with four beats per bar, the first five attacks are two seconds apart.

| Time | Written bar | What to listen for |
| --- | --- | --- |
| 0 s | 1 | Body |
| 2 s | 2 | First ending |
| 4 s | 1 | Same body |
| 6 s | 3 | Second ending |
| 8 s | 4 | Continue past the repeat |

The score, TAB and overview keep a single copy of each written bar. The repeat belongs to the timeline and applies across parts. A [section label](sections.md) names a rehearsal point without changing the order.

## Count the passes

Choose **Repeat start** or **Repeat end** in **Measures**. Select **Counted repeat** and set the first and last bars. **Total plays** includes the first pass. For three plays of bar 4, set both ends to 4 and choose 3. A counted repeat accepts 2 to 255 plays.

To revise a repeat, put the caret anywhere inside it and open the same dialog. The replacement must include that bar. Choose **Clear repeat** and **Apply** to remove the complete group. One Undo restores the group. Cancel before applying to leave the music alone. If the result is uncertain, check the same operation before attempting another edit.

You can place groups side by side. Keep them separate, without overlap or nesting. Two endings always use two passes. Give the common body and each ending at least one bar. The first ending follows the body and the second follows the first. For longer endings, set the two starting bars and the last bar of the second ending.

## Practice and links

[Loop](loop-range.md) starts at the first performance of the selected written bar. In the example, you can loop 1–2 or 3–4. A loop of 2–3 would skip the return to bar 1, so that range is refused. Turn Loop off to play through both endings. The [metronome](practice-click.md) follows each bar as it plays, including a change of meter in an ending.

A [fretted transition](fretted-transitions.md) can join notes within a repeated bar. Across two bars, every visit to the source must lead directly to its partner and every visit to the target must come from that source. A Hammer-on across the boundary from bar 1 to bar 2 in the example would leave the second pass without its destination. Clear that link before applying the repeat.

An existing [tie](tie-editing.md) can sustain a note when the two bars actually follow one another. A visit without the tied predecessor starts a fresh note. A proposed repeat that would separate the endpoints on every pass is refused.

## Editing and saved projects

Use full metered bars at a constant tempo, with one pitched or fretted part or compatible guitar and [bass](standard-bass.md) tracks. Pickups, irregular measures, written tempo directions, tempo changes, grace notes, percussion and audio tracks require a different workflow. Use the linear score for whole-bar operations, track and voice structure, new ties and [time signature, key and clef changes](bar-context.md). Clear the repeats first when you need these tools.

Save and reopen to keep the signs and the order. [Compare two Saves](saved-version-review.md) made immediately before and after the edit. The timeline changes while the notes and events stay the same. Keep a compatible reader for marked projects and recovery data. Older versions can refuse a saved repeat or an outstanding edit.

## Implementation boundary

The local dialog uses the active session’s named staff, measure, selection and revision. It grants no automation or device access. A single typed edit updates written signs and the exact performance order together. The compact operation records measure identities and section bounds. The [snapshot reader](../../crates/project-io/src/codec.rs) checks that the signs reproduce the stored order. Existing unmarked performance orders stay intact.

The desktop and marked project format allow up to 4,096 performed bars. Preview timing, duration, note and voice limits apply separately. For example, a long score can fit the project limit and exceed the ten-minute preview limit.

[Desktop preview](../../apps/desktop/session/src/preview.rs) uses the explicit order after validating it against the complete repeat groups. It matches each performed link by written note and visit. The [native score planner](a1-score-plan.md) keeps its existing diagnostics and activation rules. This control does not add import support for external repeat instructions.
