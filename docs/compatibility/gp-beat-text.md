# Keep an instruction on a written beat

On Linux, import [text.gp](../../tests/fixtures/import/beat-annotations/text.gp) and choose **Open imported score**. Select the first note on the staff and then its open first string in TAB. Both point to the instruction **Lightly**. The Track inspector shows the full instruction under **Beat text**. On a narrow sheet a long label can end in an ellipsis. Try [two adjacent instructions](../../tests/fixtures/import/beat-annotations/adjacent.gp) and select each note to read the full text.

1. Change the first fret to 2. The third attack still uses the open string. Both occurrences keep their text, even though the file reuses a beat definition.
2. Undo and Redo the change. Save, close and reopen. Check both instructions and the two different first-string frets.
3. Compare the [plain control](../../tests/fixtures/import/beat-annotations/plain.gp). The text changes neither timing nor dynamics. The [short 2/4 exercise](../../tests/fixtures/import/beat-annotations/text-cdata.gp) contains accented characters, quotes and an ampersand in a single CDATA section.

## Which files qualify

The importer checks a short, literal GP7 instruction on a single-note attack. A field may be plain text or one CDATA section. It must contain 1–32 Unicode scalar values with no surrounding whitespace, control characters, directional overrides, line breaks or angle brackets. The text is retained verbatim. Each marked beat has one instruction. Import allows at most 128 marked occurrences. The reader and the reconstructed score must agree on each instruction and its written position.

The new profile covers an explicitly versioned GP7 ZIP with a standard six-string acoustic guitar, zero capo, one treble staff and Voice 1. It accepts a constant 2/4 or 4/4 meter, major key and complete simple rhythm. Unmarked chords and written rests can occur elsewhere. Ordinary positive grouping remains available. A marked chord or rest, mixed markup, a duplicate or misplaced instruction, a blank ending, changing dynamics, other techniques or a [padded grouping](gp-beaming.md) in the same file fall outside this profile.

## Editing and version compatibility

Each instruction belongs to its event. It survives a change of duration, retuning, independent copies, saved versions and recovery. Adding a tone to a marked event keeps one shared instruction. Deleting the last tone removes it. Direct text entry and editing are outside this version.

Use a compatible build for projects with these annotations. Older readers can refuse marked snapshots and placement history even after a later edit removes the instruction. Projects without beat text retain their previous storage representation. [MIDI and MusicXML export](score-export.md#check-the-limits-before-writing) stops before writing a file when the score contains beat text.

## Linux checks

```sh
cargo test --manifest-path apps/desktop/session/Cargo.toml --locked --offline --test import_annotations --test saved_versions --test score_export
cargo test --manifest-path crates/project-io/Cargo.toml --locked --offline
cargo build --manifest-path apps/desktop/session/Cargo.toml --locked --offline --bins
npm test -- apps/desktop/test/import-gp.test.ts
npm run test:chrome -- --maxWorkers=1 apps/desktop/test/import-annotations.chrome.ts
```

[Generated exercise notes](../../tests/fixtures/import/beat-annotations/README.md) · [Import diagnostics](gp-diagnostics.md)
