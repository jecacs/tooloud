import { createHash, randomUUID } from "node:crypto";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer, preview, type ViteDevServer } from "vite";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ImportStatus, Page } from "../src/session/protocol.ts";

const root = fileURLToPath(new URL("..", import.meta.url));
const mode = process.env.TOO_LOUD_TEST_BUILT_PREVIEW === "1" ? "built preview" : "development";
let server: ViteDevServer | Awaited<ReturnType<typeof preview>> | undefined;
let developmentCache: string | undefined;
let url: string;
beforeAll(async () => {
  const options = { root, logLevel: "error", host: "127.0.0.1", port: 0 } as const;
  if (mode === "built preview") {
    server = await preview({ root, logLevel: options.logLevel, preview: { host: options.host, port: options.port } });
  } else {
    // This HMR-disabled server has a different optimizer configuration from Desk.
    developmentCache = await mkdtemp(join(tmpdir(), "too-loud-preview-bridge-"));
    server = await createServer({
      root,
      cacheDir: developmentCache,
      logLevel: options.logLevel,
      server: { host: options.host, port: options.port, hmr: false },
    });
    expect(resolve(server.config.cacheDir)).toBe(resolve(developmentCache));
    await server.listen();
  }
  const local = server.resolvedUrls?.local[0];
  if (!local) throw new Error("Missing preview address");
  url = local;
});
afterAll(async () => {
  const started = server;
  const cache = developmentCache;
  server = undefined;
  developmentCache = undefined;
  const errors: unknown[] = [];
  try {
    await started?.close();
  } catch (error) {
    errors.push(error);
  }
  if (cache) {
    try {
      await rm(cache, { force: true, recursive: true });
    } catch (error) {
      errors.push(error);
    }
  }
  if (errors.length === 1) throw errors[0];
  if (errors.length > 1) throw new AggregateError(errors, "Preview bridge teardown failed.");
});

const page = { first: 1, count: 8, voice: 1, step: { base: "quarter", dots: 0, tuplet: null } };

function request(client: string, call: string, fields: object) {
  const path = call.startsWith("import") ? "/session/import" : "/session";
  return fetch(new URL(path, url), {
    method: "POST",
    headers: { "x-client": client },
    body: JSON.stringify({ call, ...fields }),
  });
}

async function open(client: string): Promise<{ session: string; revision: string }> {
  const response = await request(client, "open", { score: "guitar", page });
  expect(response.status).toBe(200);
  return (await response.json()).ok.score;
}

test.each(["plain phrase.musicxml", "phrase\u2028one\u2029🎸.musicxml"])(
  `keeps the import name and following replies in ${mode} for %s`,
  async (name) => {
    const client = randomUUID();
    const source = await readFile(new URL("../../../tests/fixtures/import/guitar.musicxml", import.meta.url));
    const score = await open(client);
    const begun = await request(client, "importStart", {
      session: score.session,
      revision: score.revision,
      generation: "1",
      name,
      size: source.length,
    });
    const {
      ok: { token },
    } = await begun.json();
    const chunk = await request(client, "importChunk", { token, offset: 0, data: source.toString("base64") });
    expect(await chunk.json()).toEqual({ ok: null });
    const finished = await request(client, "importFinish", { token });
    expect(await finished.json()).toEqual({ ok: null });
    await expect
      .poll(async () => (await (await request(client, "importStatus", { token })).json()).ok?.state, {
        timeout: 15_000,
      })
      .toBe("review");
    const [review, live] = await Promise.all([
      request(client, "importStatus", { token }),
      request(client, "read", { session: score.session, page }),
    ]);
    expect(review.status).toBe(200);
    expect(live.status).toBe(200);
    expect(await review.json()).toEqual({
      ok: {
        state: "review",
        report: {
          source: {
            format: "musicXml",
            version: "4.0",
            displayName: name,
            contentId: `sha256:${createHash("sha256").update(source).digest("hex")}`,
          },
          editable: true,
          fatal: 0,
          losses: 0,
          omitted: 0,
          capabilities: [
            "writtenPitch",
            "exactRhythm",
            "tuningAndFret",
            "staffAndVoice",
            "ordinaryTies",
            "writtenTempo",
            "ordinaryRepeats",
            "reviewBeforeReplace",
          ],
          diagnostics: [],
        },
      } satisfies ImportStatus,
    });
    const { ok: original } = (await live.json()) as { ok: Page };
    expect(original.score.session).toBe(score.session);
    expect(original.score.revision).toBe(score.revision);
    expect(original).toMatchObject({ lastOperation: null, canUndo: false });
    const bad = await request(client, "read", { session: "unbound", page });
    expect(bad.status).toBe(200);
    expect(await bad.json()).toEqual({ error: { reason: "closedSession", message: expect.any(String) } });
  },
);

test(`keeps a recently used client and evicts the oldest idle client in ${mode}`, async () => {
  const hot = randomUUID();
  const original = await open(hot);
  const idle = randomUUID();
  const oldest = await open(idle);
  for (let n = 0; n < 15; n++) {
    expect(await (await request(hot, "read", { session: original.session, page })).json()).toMatchObject({
      ok: { score: original },
    });
    if (n === 14) {
      const bad = await fetch(new URL("/session", url), {
        method: "POST",
        headers: { "x-client": idle },
        body: new Uint8Array([0xc3, 0x28]),
      });
      expect(bad.status).toBe(400);
      expect(await bad.text()).toMatch(/not UTF-8/);
    }
    await open(randomUUID());
  }
  const kept = await request(hot, "read", { session: original.session, page });
  expect(await kept.json()).toMatchObject({ ok: { score: original } });
  const retired = await request(idle, "read", { session: oldest.session, page });
  expect(await retired.json()).toMatchObject({ error: { reason: "closedSession" } });
  expect((await open(idle)).session).not.toBe(oldest.session);
});
