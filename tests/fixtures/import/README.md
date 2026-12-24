# S3 import fixtures

`guitar.musicxml` serializes the original Too Loud S1 guitar note `g1` under the [Too Loud Source License 1.0](../../../LICENSE). The open high E is the existing note documented in the [S1 fixture expectations](../score/README.md#1-instrument-assignments-and-pitchmidi-projections). The S3 control places it on the first beat of the existing G-major guitar workflow in 4/4 and fills the remaining three quarters with rests.

`guitar.mxl` uses the exact MusicXML bytes above in a deterministic ZIP with stored `mimetype`, deflated rootfile metadata and deflated score. It contains no recording or external work.

Both containers must yield one source note, one linked notation/TAB identity and one potential attack. Written E5 sounds as E4, MIDI 64. On string 1 at fret 2, the note is spelled F♯5 in G major and sounds as F♯4, MIDI 66. Undo and Redo retain note and event identities. Three separate written rests fill beats 2–4.
