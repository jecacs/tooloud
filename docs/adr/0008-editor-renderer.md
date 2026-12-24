# 0008 — Linked editing and the renderer decision

23 December 2026, updated on 24 December · Proposed for S2 · [Editor plan](../plan/editor.md#s2) · [Evidence](../compatibility/s2-desktop-editor.md#architecture-recheck) · [Comparison](../../tests/renderer-comparison/README.md)

## Decision under evaluation

Keep alphaTab 1.9.0 as the development renderer, with its credit visible. Keep Verovio 6.5.0 in the comparison harness. D-03 and D-04 remain open for the owner. Native macOS interaction is outstanding under D-11.

A musician should be able to enter a note on a blank guitar staff, change its fret, choose another fingering, select it in either view and undo that choice. Rust owns the note and its history. The renderer owns the drawing and supplies geometry for one layout. Switching renderers must preserve the identity and musical behavior of the note.

## Evidence and tradeoffs

Both candidates passed the [first-bar interaction](../../tests/renderer-comparison/edit.ts) in Chrome on Linux using the same React editor and Rust session. The probe checks the identity returned by Rust, plays back the sequence of edits through Undo and Redo and clicks the actual painted notehead and fret from an empty position. It does not exercise a native Mac window or screen reader.

The [fixture comparison](../../tests/renderer-comparison/compare.ts) on the same host measured median layout times of 3.1 ms for alphaTab and 24.8 ms for Verovio for the last 16 of 256 bars, with 60 samples per candidate. The corresponding paint proxies were 6.1 and 11.9 ms. Both produced 13 A4 pages in the revised full-score fixture. The extra space for ledger lines changed the alphaTab pagination from 11 pages. These are measurements of one setup.

The Verovio adapter supplies more engraving decisions, including visible accidentals and percussion positions. The alphaTab adapter depends on renderer internals and corrects bounds from the drawing. Since 24 December it also replaces two private methods. `_scaleToWidth` gives a dense bar the width that its signs need, because no public setting does. `_placeAttribution` keeps the credit above such a bar inside of the width of the window. [The names that it takes from inside alphaTab](../compatibility/s2-desktop-editor.md#what-the-adapter-takes-from-inside-alphatab) are recorded with the tests that notice their loss. Keep the version pinned and retain the drawing and interaction tests on every upgrade.

**Two notes on one physical string.** Neither renderer separates them by itself. In our fixture alphaTab 1.9.0 and Verovio 6.5.0 print the two numbers over each other. At `3670e8e` both adapters passed this on, and the comparison missed one of four direct targets with alphaTab.

Today's alphaTab adapter separates them. Since `ad5729a` it measures and prints such numbers itself, side by side on their string, and all four targets are found. For a click between them the shared hit test takes the nearer number, since `cfba2d3` only on [the string under the click](../compatibility/s2-desktop-editor.md#the-wrong-string). For a click beside them in the room of the same beat the editor does so. None of this comes from alphaTab, so an update must pass the drawing and interaction tests again. The Verovio adapter of the comparison has no such step. It still overprints the numbers, although its geometry finds all four targets. Keep the diagnostic in either case, because nobody can play such notes.

## Conditions for reconsideration

Compare both candidates again on the same fixtures if the native Mac interaction fails, an upgrade changes geometry, attribution or a method that the adapter replaces, or the owner rejects the credit. Reproduce the failing gesture and check whether it originates in the renderer, shared hit testing or the command path before changing the dependency. Keep the product renderer behind the [adapter](../../packages/notation-adapter/src/contract.ts) and record a new decision when the owner settles the choice.
