# Fretted articulations in the linked score and TAB

For [Ghost notes, harmonics and tremolo picking](fretted-techniques.md), each written tone keeps its own sign in the staff and TAB. The selected string owns the edit. A second string with the same pitch remains independently selectable.

A dead tone has an X notehead on the staff and an `x` on its TAB string.
Selecting either sign selects the same tone in the same event. Clearing the
mark reveals its written fret again. If tones start together on one string,
each label occupies its own part of the row and can be clicked independently.

Staccato, accent, heavy accent (marcato) and tenuto draw their standard signs on
the staff. Each tone carries its own mark. The staff groups repeated signs of
the same kind on one beat, and different kinds can appear together. The TAB
keeps each tone's written fret and selection. Let ring and Palm mute can
appear with articulations on other tones of the chord.

## Renderer boundary

The [notation contract](../../packages/notation-adapter/src/contract.ts)
accepts an optional `NoteView.articulation` on a fretted tone with a stop.
The [drawing model](../../packages/notation-adapter/src/model.ts) maps this
to alphaTab 1.9.0 note fields. A shared string row uses a
[temporary drawing stand-in](../../packages/notation-adapter/src/rows.ts)
for each label. For a dead tone in that row, alphaTab draws the X as a staff
head style and measures and positions the `x` with the other labels. The
browser measures the `x` in the same font and at the same scale used to paint
it, and centers it in its allotted width. The finished geometry refers to the
source note and event, so the written pitch and stop stay in the score
projection.

## Checks

The [SVG tests](../../packages/notation-adapter/test/articulation.test.ts)
compare painted labels and staff signs with reported hit boxes at several
zoom levels. They cover an isolated dead tone, a dead tone with an ordinary
sibling, shared strings with two dead tones or a dead tone and fret 12,
simultaneous voices, gaps, clearing a mark, rests and the four staff signs.
The [mounted renderer checks](../../packages/notation-adapter/test/drawing.chrome.ts)
compare the boxes with screenshot ink and resolve hits from painted centers.

```sh
npm test -- packages/notation-adapter/test/articulation.test.ts packages/notation-adapter/test/palm-mute.test.ts packages/notation-adapter/test/let-ring.test.ts
npm run test:chrome -- packages/notation-adapter/test/drawing.chrome.ts
```
