import { pathToFileURL } from "node:url";

const adapter = pathToFileURL(process.argv[2]);
const mutation = process.argv[3];
const { Environment } = await import(
  new URL("../../../node_modules/@coderline/alphatab/dist/alphaTab.core.mjs", adapter)
);
const buildImporters = Environment.buildImporters;
Environment.buildImporters = () =>
  buildImporters().map((reader) => {
    if (reader.name !== "Guitar Pro 7-8") return reader;
    const readScore = reader.readScore;
    reader.readScore = function () {
      const score = readScore.call(this);
      const [chord, following] = score.tracks[0].staves[0].bars[0].voices[0].beats;
      const note = chord.notes.find((note) => note.hasBend);
      if (!note) throw new Error("Missing the reader's bend before mutation.");
      if (mutation === "owner") note.beat = following;
      if (mutation === "coordinates") note.bendPoints[1].value = 4.1;
      if (mutation === "incomplete") note.bendPoints.pop();
      if (mutation === "reordered") {
        chord.notes.reverse();
        for (const [index, tone] of chord.notes.entries()) tone.index = index;
      }
      return score;
    };
    return reader;
  });

process.argv = [process.execPath, adapter.pathname, "gpif", "bends"];
await import(adapter);
