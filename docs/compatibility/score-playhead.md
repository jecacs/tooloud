# Follow MIDI preview on the score

While MIDI preview plays, a green vertical line and a light bar tint show where the audio clock is in the visible notation and TAB. The sheet keeps its editing caret and selection. [Follow playback](playback-follow.md) can scroll the sheet and show another page read-only. The header and Global view continue to report the currently playing bar, including when it lies beyond the current sheet.

## Timing and layout

Rust can attach display anchors to each occurrence of a bar in the preview. Each anchor carries an opaque written onset, an absolute output frame and a fraction of the actual written measure. Playback validates the optional map once before constructing the output. It requires the map to agree with the performance bar intervals, checks increasing frames and fractions with complete endpoints, and caps the total at 32,768 anchors. A missing or invalid map still allows a valid performance to play and its visible bar to be highlighted.

The transport samples the same Web Audio clock it uses to schedule notes. The score overlay reads the current occurrence and absolute score frame from that sample. The line begins at the scheduled start, after the 30 ms lead, and the next occurrence takes over at the exact end of a bar. A repeat can reach the same printed column at different output frames under different tempo steps. Changing the selected loop after Play affects the next start.

The overlay subscribes separately from the editor and uses the installed drawing for the active staff and voice. It matches each printed cell to its exact Rust onset, including blank cells in a part while another guitar sounds. Rust's fractions place intervening tempo cuts between adjacent columns. A chord has one column even if its noteheads are displaced. The linked line requires the staff and TAB to cover the full horizontal traversal from the first cell to the barline. The staff keeps its bar tint when the linked spans are incompatible. A pending or replaced drawing, a failed layout, or a bar outside the window removes the overlay. Stop, output errors and a change of session or revision clear the playback position. Zooming or selecting another track shows the latest position once the requested drawing is ready.

## Checks

The deterministic desktop tests use synthetic 48 kHz and 44.1 kHz timing for written bar 2 in performance order 2, 3, 2. At 48 kHz the two occurrences hit the same quarter-note offset at score frames 72,000 and 312,000. The tests exercise an internal tempo cut, exact bar boundaries, the lead before sound, two range-loop wraps, attack count, silent geometry, malformed data and position retirement. The mounted test uses a silent output clock, the real Rust session and the linked renderer to check alignment, movement, editing, a held track redraw and Stop.
