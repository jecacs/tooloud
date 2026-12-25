import { once } from "node:events";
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
