import { once } from "node:events";
import { readFile } from "node:fs/promises";
import { Worker } from "node:worker_threads";
import { expect, test } from "vitest";

const adapter = new URL("../import/read-gp.mjs", import.meta.url);

test.each(["readVoice", "readNote"])("GP5 refuses import when the pinned %s hook is missing", async (hook) => {
  // Change only this worker's reader. The actual adapter and package still run.
  const preload = `
    import { Environment } from ${JSON.stringify(import.meta.resolve("@coderline/alphatab/core"))};
    const build = Environment.buildImporters;
    Environment.buildImporters = function () {
      const readers = build.call(this);
      const reader = readers.find(({ name }) => name === "Guitar Pro 3-5");
      const hook = ${JSON.stringify(hook)};
      if (typeof reader?.[hook] !== "function") throw new Error("the test could not remove the pinned hook");
      reader[hook] = undefined;
      return readers;
    };
  `;
  const worker = new Worker(adapter, {
    argv: ["gp5"],
    execArgv: ["--import", `data:text/javascript,${encodeURIComponent(preload)}`],
    stdin: true,
    stdout: true,
  });
  let stdout = "";
  worker.stdout.setEncoding("utf8").on("data", (text: string) => {
    stdout += text;
  });
  try {
    worker.stdin?.end();
    expect(await once(worker, "exit", { signal: AbortSignal.timeout(4000) })).toEqual([0]);
    expect(JSON.parse(stdout)).toEqual({
      error: "The pinned GP5 reader cannot check tie markings and binary voice slots.",
    });
  } finally {
    await worker.terminate();
  }
});

/** Runs the actual adapter and changes only the finished model of this worker's reader. */
async function readModel(source: URL, evidence: readonly string[], change: string): Promise<unknown> {
  const script = `
    import { Environment } from ${JSON.stringify(import.meta.resolve("@coderline/alphatab/core"))};
    const build = Environment.buildImporters;
    Environment.buildImporters = function () {
      const readers = build.call(this);
      const reader = readers.find(({ name }) => name === "Guitar Pro 7-8");
      const readScore = reader.readScore;
      reader.readScore = function () {
        const score = readScore.call(this);
        ${change}
        return score;
      };
      return readers;
    };
  `;
  const worker = new Worker(adapter, {
    argv: ["gpif", ...evidence],
    execArgv: ["--import", `data:text/javascript,${encodeURIComponent(script)}`],
    stdin: true,
    stdout: true,
  });
  let stdout = "";
  worker.stdout.setEncoding("utf8").on("data", (chunk: string) => {
    stdout += chunk;
  });
  try {
    worker.stdin?.end(await readFile(source));
    expect(await once(worker, "exit", { signal: AbortSignal.timeout(4000) })).toEqual([0]);
    return JSON.parse(stdout);
  } finally {
    await worker.terminate();
  }
}

const gp7 = new URL("../../../tests/fixtures/import/dynamics/explicit-levels.gp", import.meta.url);

type ModelChange = "none" | "changedRest" | "unownedRest" | "changedTone";

async function gp7Model(evidence?: "changingDynamics", change: ModelChange = "none") {
  const reply = (await readModel(
    gp7,
    evidence ? [evidence] : [],
    `
        const [chord, rest] = score.tracks[0].staves[0].bars[0].voices[0].beats;
        switch (${JSON.stringify(change)}) {
          case "changedRest": rest.dynamics = 5; break;
          case "unownedRest": rest.index = 3; break;
          case "changedTone": chord.notes[0].dynamics = 7; break;
        }`,
  )) as {
    score: { bars: { beats: { empty: boolean; dynamic?: number; ticks?: number[] }[] }[] };
  };
  const beats = reply.score.bars[0]?.beats;
  if (!beats) throw new Error("Missing GP7 model occurrences.");
  return beats;
}

test("GP7 dynamics evidence comes from the finalized owned occurrences and uses no reader ticks", async () => {
  const normal = await gp7Model();
  const checked = await gp7Model("changingDynamics");
  expect(normal).toHaveLength(4);
  expect(normal.every((beat) => beat.dynamic === undefined && beat.ticks === undefined)).toBe(true);
  expect(checked.slice(0, 3).map(({ dynamic }) => dynamic)).toEqual([5, 2, 4]);
  expect(checked.every((beat) => !beat.empty && beat.ticks === undefined)).toBe(true);
  expect((await gp7Model("changingDynamics", "changedRest")).map(({ dynamic }) => dynamic)).toEqual(
    checked.map(({ dynamic }, index) => (index === 1 ? 5 : dynamic)),
  );
  expect((await gp7Model("changingDynamics", "unownedRest")).map(({ dynamic }) => dynamic)).toEqual(
    checked.map(({ dynamic }, index) => (index === 1 ? undefined : dynamic)),
  );
  expect((await gp7Model("changingDynamics", "changedTone")).map(({ dynamic }) => dynamic)).toEqual(
    checked.map(({ dynamic }, index) => (index === 0 ? undefined : dynamic)),
  );
});

const picked = new URL("../../../tests/fixtures/import/pick-stroke/repeated.gp", import.meta.url);
const plainPick = new URL("../../../tests/fixtures/import/pick-stroke/plain.gp", import.meta.url);

test("GP7 pick evidence describes every owned occurrence without changing ordinary projection", async () => {
  const project = async (source: URL, evidence: string[]) => {
    const reply = (await readModel(source, evidence, "")) as {
      score: { bars: { beats: { pick?: number; ticks?: number[] }[] }[] };
    };
    expect(reply.score.bars).toHaveLength(1);
    const [bar] = reply.score.bars;
    if (!bar) throw new Error("Missing bar in the GP7 pick exercise");
    return bar.beats;
  };
  const ordinary = await project(picked, []);
  const checked = await project(picked, ["pickStroke"]);
  const plain = await project(plainPick, ["pickStroke"]);
  expect(checked.map(({ pick }) => pick)).toEqual([1, 2, 1, 2, 0, 0]);
  expect(plain.map(({ pick }) => pick)).toEqual([0, 0, 0, 0, 0, 0]);
  expect(checked.map(({ ticks }) => ticks)).toEqual([
    [0, 480, 0, 480],
    [480, 480, 480, 480],
    [960, 480, 960, 480],
    [1440, 480, 1440, 480],
    [1920, 960, 1920, 960],
    [2880, 960, 2880, 960],
  ]);
  expect(checked.map(({ pick, ticks, ...beat }) => beat)).toEqual(ordinary);
  expect(plain.map(({ pick, ...beat }) => beat)).toEqual(checked.map(({ pick, ...beat }) => beat));
});

test.each([
  ["missing direction evidence", "delete first.pickStroke;", 1],
  ["unknown direction", "first.pickStroke = 3;", 1],
  ["brush", "first.brushType = 1;", 1],
  ["marked chord", "chord.pickStroke = 1;", 5],
  ["marked rest", "rest.pickStroke = 2;", 6],
  ["reused reader beat", "lane.beats[2] = first;", 3],
  ["unowned tone", "first.notes[0].beat = chord;", 1],
])("GP7 pick evidence refuses %s", async (_, change, element) => {
  expect(
    await readModel(
      picked,
      ["pickStroke"],
      `
        const lane = score.tracks[0].staves[0].bars[0].voices[0];
        const [first, , , , chord, rest] = lane.beats;
        ${change}
      `,
    ),
  ).toEqual({
    error: expect.stringMatching(/The GP reader/),
    location: { part: 1, staff: 1, voice: 1, measure: 1, element },
  });
});

const rested = new URL("../../../tests/fixtures/import/paired/with-rest.gp", import.meta.url);

/** Changes the first bar, where voice 2 opens with a written rest and a tone. */
const pairedModel = (change = "") =>
  readModel(
    rested,
    ["paired"],
    `
        const [first, second] = score.tracks[0].staves[0].bars[0].voices;
        const [rest, tone] = second.beats;
        const claim = (target, name, value) => Object.defineProperty(target, name, { value });
        ${change}`,
  );

test("paired GP8 rests keep their own reader occurrence, time and dynamic", async () => {
  const rest = { empty: false, base: 8, dots: 1, tuplet: null, ticks: [0, 720, 0, 720], dynamic: 4, notes: [] };
  const d5 = expect.objectContaining({ string: 2, fret: 3, sounding: 62, written: 74 });
  const tones = [
    [16, 720, 240],
    [4, 960, 960],
    [4, 1920, 960],
    [4, 2880, 960],
  ].map(([base, start, length]) => ({
    empty: false,
    base,
    dots: 0,
    tuplet: null,
    ticks: [start, length, start, length],
    dynamic: 4,
    notes: [d5],
  }));
  const second = expect.objectContaining({ secondVoice: [rest, ...tones] });
  expect(await pairedModel()).toEqual({ score: expect.objectContaining({ bars: [second, second] }) });

  // Either voice may be silent for the whole bar.
  const silent = [rest, ...tones].map((beat) => ({ ...beat, notes: [] }));
  expect(
    await pairedModel(`for (const beat of second.beats) beat.notes = []; claim(second, "isRestOnly", true);`),
  ).toEqual({
    score: expect.objectContaining({ bars: [expect.objectContaining({ secondVoice: silent }), second] }),
  });
  const eighths = Array.from({ length: 8 }, () => expect.objectContaining({ empty: false, base: 8, notes: [] }));
  expect(
    await pairedModel(`for (const beat of first.beats) beat.notes = []; claim(first, "isRestOnly", true);`),
  ).toEqual({
    score: expect.objectContaining({
      bars: [expect.objectContaining({ beats: eighths, secondVoice: [rest, ...tones] }), second],
    }),
  });
});

const voices = "The paired GP reader needs two occupied original voices.";
const beats = "The paired GP reader needs ordinary correctly owned beat occurrences.";
const withoutBeats = (voice: string) =>
  `${voice}.beats = []; claim(${voice}, "isEmpty", false); claim(${voice}, "isRestOnly", true);`;

test.each([
  ["a rest that claims a tone", `claim(rest, "isRest", false);`, beats, 2, 1],
  ["a tone that claims a rest", `claim(tone, "isRest", true);`, beats, 2, 2],
  ["an empty placeholder", "rest.isEmpty = true;", beats, 2, 1],
  ["a rest out of order", "rest.index = 1;", beats, 2, 1],
  ["a rest of the other voice", "rest.voice = first;", beats, 2, 1],
  ["a dead slap in place of a rest", "rest.deadSlapped = true;", beats, 2, 1],
  ["a dead slap with a tone", "tone.deadSlapped = true;", beats, 2, 2],
  ["a slashed rest", "rest.slashed = true;", beats, 2, 1],
  ["a rest with vibrato", "rest.vibrato = 1;", beats, 2, 1],
  ["a grace rest", "rest.graceType = 1;", "GP grace notes are outside the projected profile.", 2, 1],
  ["a chord", "tone.notes = [tone.notes[0], tone.notes[0]];", beats, 2, 2],
  ["a voice that claims to be silent", `claim(second, "isRestOnly", true);`, voices, 0, 0],
  ["a silent voice that claims a tone", "for (const beat of second.beats) beat.notes = [];", voices, 0, 0],
  ["an empty voice", `claim(second, "isEmpty", true);`, voices, 0, 0],
  ["a second voice without beats that claims rests", withoutBeats("second"), voices, 0, 0],
  ["a first voice without beats that claims rests", withoutBeats("first"), voices, 0, 0],
  ["a second voice without beats in the last bar", withoutBeats("first.bar.staff.bars[1].voices[1]"), voices, 0, 0, 2],
  ["a first voice without beats in the last bar", withoutBeats("first.bar.staff.bars[1].voices[0]"), voices, 0, 0, 2],
  ["a third voice", "first.bar.voices.push(Object.create(second, { index: { value: 2 } }));", voices, 0, 0],
])("paired GP8 refuses %s", async (_, change, error, voice, element, measure = 1) => {
  expect(await pairedModel(change)).toEqual({
    error,
    location: { part: 1, staff: 1, voice, measure, element },
  });
});
