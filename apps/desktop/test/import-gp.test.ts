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

const gp7 = new URL("../../../tests/fixtures/import/dynamics/explicit-levels.gp", import.meta.url);

type ModelChange = "none" | "changedRest" | "unownedRest" | "changedTone";

async function gp7Model(evidence?: "changingDynamics", change: ModelChange = "none") {
  const script = `
    import { Environment } from ${JSON.stringify(import.meta.resolve("@coderline/alphatab/core"))};
    const build = Environment.buildImporters;
    Environment.buildImporters = function () {
      const readers = build.call(this);
      const reader = readers.find(({ name }) => name === "Guitar Pro 7-8");
      const readScore = reader.readScore;
      reader.readScore = function () {
        const score = readScore.call(this);
        const [chord, rest] = score.tracks[0].staves[0].bars[0].voices[0].beats;
        switch (${JSON.stringify(change)}) {
          case "changedRest": rest.dynamics = 5; break;
          case "unownedRest": rest.index = 3; break;
          case "changedTone": chord.notes[0].dynamics = 7; break;
        }
        return score;
      };
      return readers;
    };
  `;
  const worker = new Worker(adapter, {
    argv: evidence ? ["gpif", evidence] : ["gpif"],
    execArgv: ["--import", `data:text/javascript,${encodeURIComponent(script)}`],
    stdin: true,
    stdout: true,
  });
  let stdout = "";
  worker.stdout.setEncoding("utf8").on("data", (chunk: string) => {
    stdout += chunk;
  });
  try {
    worker.stdin?.end(await readFile(gp7));
    expect(await once(worker, "exit", { signal: AbortSignal.timeout(4000) })).toEqual([0]);
    const reply = JSON.parse(stdout) as {
      score: { bars: { beats: { empty: boolean; dynamic?: number; ticks?: number[] }[] }[] };
    };
    const beats = reply.score.bars[0]?.beats;
    if (!beats) throw new Error("Missing GP7 model occurrences.");
    return beats;
  } finally {
    await worker.terminate();
  }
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
