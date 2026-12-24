# Comparison of the notation renderers

The same scores are drawn by alphaTab 1.9.0 and by Verovio 6.5.0 through the same interface, the `Renderer` of [`packages/notation-adapter`](../../packages/notation-adapter/src/contract.ts). The comparison supports decision D-04. The owner decides.

**Recommendation: keep alphaTab for the first editor.** Both renderers can carry it. alphaTab draws faster, is smaller and leaves fewer musical rules to us. Its price is a credit that must stay in the score and an adapter that relies on its internals. See [the weak points](#recommendation).

## Run it

```sh
node tests/renderer-comparison/compare.ts /tmp/renderer-comparison
node tests/renderer-comparison/edit.ts /tmp/renderer-edit
```

It needs the packages of `npm ci` and Google Chrome, and takes about 80 seconds. It prints the tables and leaves pictures, PDFs and `results.json` in the folder. It is not part of `npm test`, and it asserts nothing about durations.

The scores are in [`scores.ts`](scores.ts): blank bars, a riff of 8 bars, chords, spellings, two notes on one string, a piano, drums, a clarinet, and a guitar score of 256 bars of which 8, 16 or all are drawn. Each drawing is checked against its score, not against the other renderer.

## Editor recheck

The second command drives the same editor with each renderer in a separate Chrome context. It uses the real Rust session to enter open E in TAB, change to fret 2, move to string 2 fret 7, Undo and Redo. It selects the note from an empty beat by clicking each painted glyph. The driver writes `editor-results.json` and screenshots and fails on an incorrect interaction. Both candidates passed on Linux. Verovio stays in the test entry point.

The first command reports geometry, image comparisons, print feasibility and timings. Inspect the reported mismatches even on a successful exit. The tables under [Results](#results) record the original submission at `080a286`. The [follow-up](../../docs/adr/0008-editor-renderer.md) measured the revised spacing and pagination. The revised request count includes both inspection contexts and the five timing rounds. There were 28 requests per candidate in that run, all to the local origin.

## After the corrections of 24 December 2026

The same input on the corrected code. The [S2 evidence](../../docs/compatibility/s2-desktop-editor.md#crowded-signs-and-far-ledger-lines) has the causes and pictures.

| Point | alphaTab 1.9.0 | Verovio 6.5.0 |
|---|---|---|
| Riff, places | 26 of 26, was 25 | 26 of 26, was 25 |
| Two notes on one string, notes | 4 of 4, was 3 | 4 of 4, as before |
| Two notes on one string, the numbers | Side by side. Each stands 7.6 pixels beside its column on purpose. | **Still overprinted** |
| All other scores, six of them also at scales 0.75 and 2 | Right at every point | Right at every point |
| Missing notes, stray signs in empty time, requests to other hosts | None | None |
| 16 of 256 bars, layout and paint, medians | 3.3 and 6.5 ms | 27.4 and 12.7 ms |

Both use the shared [`hit.ts`](../../packages/notation-adapter/src/hit.ts), so both find the place beside fret 22. Only the alphaTab adapter separates the numbers. The times are a little longer than below for both, and other programs were running on the machine.

## Results

| Point | alphaTab 1.9.0 | Verovio 6.5.0 |
|---|---|---|
| Staff above aligned TAB | Works | Works |
| Accidentals, displaced heads, piano, drums, clarinet | Works | Works with a workaround: the adapter decides visible accidentals and maps the drums |
| Two notes on one string at one time | **Fails**: the two numbers overprint and cannot be read | **Fails** in the same way |
| Clicks on notes | Works, except on the overprinted pair: 3 of 4 | Works |
| Clicks on empty columns | Works | Works |
| Empty time without invented rests | Works with a workaround | Works |
| 16 bars of a long score | Works with a workaround: the credit needs padding | Works |
| Print | Works with a workaround: systems are laid out as blocks | Works with the same workaround |
| Keyboard and accessibility alone | **Fails** | **Fails** |
| Local fonts | Works with a workaround: the numbers still need a shipped font | Works |
| No network | Works | Works |

### Drawing

No note is missing in any score. All 11 accidentals of `spelling` are right. Fret numbers stand exactly on their column. Heads do too, except the displaced head of a second, which belongs one head width aside, and drum heads, which are less than half a pixel off. Heads are at most 0.12 of a staff gap off their line in Verovio and not measurably off in alphaTab. A renderer that has drawn other scores gives the same geometry and the same pixels as a fresh one.

To see the overprinted numbers, open `verovio-conflict.png`. At `080a286` the same was true of `alphaTab-conflict.png`. The app marks such a pair itself.

### Clicks

Correct answers at scale 1. A click goes to the middle of every note, to the place of every note beside it, and to every column.

| Score | Target | alphaTab | Verovio |
|---|---|---|---|
| 16 of 256 bars | Notes | 168 of 168 | 168 of 168 |
| | Places | 168 of 168 | 168 of 168 |
| | Columns | 164 of 164 | 164 of 164 |
| 256 bars | Notes | 2688 of 2688 | 2688 of 2688 |
| | Places | 2688 of 2688 | 2688 of 2688 |
| | Columns | 2624 of 2624 | 2624 of 2624 |
| Riff | Places | 25 of 26 | 25 of 26 |
| Two notes on one string | Notes | 3 of 4 | 4 of 4 |

All other scores are right at every point. Six scores were also clicked at scales 0.75 and 2 with the same results. The one missed place is beside fret 22 on string 1, far above the staff. The shared [`hit.ts`](../../packages/notation-adapter/src/hit.ts) reached five gaps then, so this was no difference between the renderers.

### Empty time

An empty stretch shows no rest in either renderer, and every written rest is drawn: 64 of 64 in the long score. No stray pixels were found in empty time. Verovio has an element for it, `<space>`. alphaTab needs a voice that claims not to be empty.

### Times

Milliseconds: median, then quartiles, then the whole range.

| | Samples | alphaTab | Verovio |
|---|---|---|---|
| Start to first layout | 5 | 105 (96–115; 89–131) | 471 (454–481; 451–517) |
| 8 bars, layout | 60 | 1.6 (1.4–1.8; 1.0–2.9) | 9.8 (9.3–11.2; 8.7–19.4) |
| 8 bars, paint | 60 | 2.0 (1.7–2.2; 1.5–3.4) | 4.4 (4.0–4.8; 3.6–8.8) |
| 16 of 256 bars, layout | 60 | 3.2 (2.8–3.7; 2.3–10.0) | 24.6 (23.7–26.4; 22.8–40.8) |
| 16 of 256 bars, paint | 60 | 6.1 (5.8–6.3; 5.4–11.4) | 11.8 (11.4–12.6; 10.6–16.6) |
| 256 bars, layout | 30 | 37.8 (35.6–39.1; 27.9–55.4) | 369.9 (350.2–384.9; 338.7–435.7) |
| 256 bars, paint | 30 | 79.6 (72.4–85.9; 62.6–145.5) | 185.0 (173.0–195.4; 154.5–214.8) |

- **Layout** is the whole call of the adapter, from the score to the drawing and its geometry.
- **Paint** is a stand-in. It runs from inserting the drawing at the start of a frame until a message queued behind the style, layout and paint of that frame arrives. Compared once with a Chrome trace it gave 6.6 against 6.5 ms for alphaTab and 12.4 against 11.2 ms for Verovio. Work in the raster threads, 1.9 and 4.0 ms there, is not included.
- The renderers take turns in five rounds, after a warm-up. The machine was a Ryzen 9 5950X with Linux and headless Chrome 159, and other work was running on it. Two earlier runs gave the same picture.
- Most of Verovio's time is its own. Measured once in Node, 24.3 of 25.7 ms for 16 bars were spent inside its calls. Without the boxes that our geometry needs, and as one long page, 17.1 ms remained.

### Size

| | alphaTab | Verovio |
|---|---|---|
| Script | 1,253,553 bytes, 308 kB with gzip | 9,526,235 bytes, 3.55 MB with gzip |
| Font | Bravura, 313,348 bytes | Inside the script |
| 16 bars, SVG | 743 elements, 64 kB | 1,558 elements, 184 kB |

### Print

Each system is a block that may not be cut, and Chrome writes A4 pages. Sixteen bars take one page with either renderer. 256 bars take 11 pages with alphaTab and 13 with Verovio. Counting the staff lines on every page showed that no system is cut.

Verovio can also make its own pages, tried once with 13 A4 pages. The alphaTab PDF contains fonts and the Verovio PDF only outlines, at about 67 against 450 kB.

### Keyboard and accessibility

Neither drawing has anything that takes the focus. alphaTab offers a screen reader private music characters and loose digits. Verovio offers unnamed images. The workaround is the same for both: the app hides the drawing from assistive technology and supplies the keyboard, the focus and the spoken text of the caret.

### Local fonts

The original request log retained only the fresh context, where it observed four local requests. The recheck above covers the other contexts as well.

- **alphaTab** takes the music font from our files. Fret and bar numbers ask for `Arial, sans-serif`, so they differ from machine to machine. To settle this, ship a text font and name it in `settings.display.resources`.
- **Verovio** draws everything as outlines from the fonts inside its module: Leipzig, Bravura and Tinos.

## What each needed from us

**alphaTab** does beams, visible accidentals, drum heads and one note in both views itself. The adapter works around these points:

- It overrides how a note reports its pitch and forces the accidental, so that the spelling of the score is kept.
- It makes empty voices count as filled, and shortens a single note that fills a bar by one tick.
- It centres TAB numbers itself, because their reported boxes are flush left.
- It reads the shift of heads in a second voice from the painted SVG.
- It pads short windows of a long score to 11 bars, so that the credit appears there too.
- It gives a dense bar more room than the page has, by replacing the private method `_scaleToWidth`. Above such a bar it replaces `_placeAttribution` too, so that the credit stays in the width of the page. The S2 evidence lists [every name that it takes from inside alphaTab](../../docs/compatibility/s2-desktop-editor.md#what-the-adapter-takes-from-inside-alphatab) and what an update could break.
- It measures and prints the numbers of notes that share a string itself, on the canvas of alphaTab, so that they stand side by side.

**Verovio** needed an adapter of its own, [`verovio.ts`](verovio.ts):

- The score becomes MEI text, with every fretted note written twice, once for each view.
- The adapter decides beams, visible accidentals, drum places and the octave of a clef. That is musical arithmetic in TypeScript, which the contract rules out. A real adapter would need it from Rust.
- The geometry is read from boxes in the SVG text.
- Tuplets are not drawn, and only the three drums of the test score are mapped.

## Terms

This describes the terms in the installed packages. It is not legal advice.

### alphaTab: MPL-2.0, with a credit

- The Mozilla Public License covers its files. A larger work may have its own terms (3.3). Whoever ships it must tell recipients how to get the source of the covered files (3.2).
- `LICENSE.header` adds: "The '♪ alphaTab.net' attribution in rendered scores must stay visible in the rendered output. Removing, hiding, covering or cropping it requires permission from the alphaTab maintainers". The README says that there is no setting to turn it off, and that songs of up to 10 bars are rendered without it.
- The credit was absent in the short scores and present once in every window of the long one. It was not cropped.
- Bravura is under the SIL Open Font License 1.1 with a reserved font name.

### Verovio: LGPL-3.0-only, no credit in the score

Section 4 of the LGPL asks the following of an application that contains the library:

- The terms of the application may not restrict changing the library in it, nor reverse engineering to debug such changes.
- A prominent notice, and copies of the GPL and the LGPL.
- Either material with which a user can combine the application with a changed library, or a shared library mechanism that allows this.
- Installation information, where the GPL would require it.

The npm package holds no licence text. Its fonts are described as SIL Open Font License.

**Open question for the owner:** can the Too Loud Source License and a signed application meet these conditions when the library is one script with WebAssembly inside?

## Recommendation

Keep alphaTab 1.9.0 behind the adapter. It draws 16 bars in about 9 ms against 36 ms, starts in about a quarter of the time, and applies engraving rules that Verovio leaves to its caller.

The weak points:

- The adapter leans on alphaTab's internals, among them two private methods. Pin the version, and run this comparison, the adapter tests and the browser tests before every update.
- The credit is mandatory. Whether it is acceptable in the finished product is decision D-03. If it is not, Verovio is the alternative, with the LGPL question and the missing rules above.
- Fret and bar numbers depend on a system font until we ship one.
- Printing relies on the browser to break pages.
- The speed advantage is measured in one browser on one fast machine. Verovio's 36 ms for 16 bars may also be fast enough for editing.

## Not checked

- WebKit, WebKitGTK, macOS and the native window. All results come from headless Chrome on Linux.
- A real screen reader, and print on paper.
- Second voices, tuplets, ties, slurs and playing techniques. The scores have none.
- Memory use, and long editing sessions.
