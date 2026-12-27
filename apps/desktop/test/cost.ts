/**
 * Measures the time from a key to the changed score in Google Chrome, with the
 * built window and the release build of the Rust session.
 *
 *   npm run build && node apps/desktop/test/cost.ts
 */
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { chromium, type Page } from "playwright-core";
import { type PreviewServer, preview } from "vite";
import type { Submitted } from "../src/session/protocol.ts";
import { costs, FRETS, moveMeters, summary, watch } from "./probe.ts";
import { shortcutsIn } from "./shortcuts.ts";

const cases = [
  { score: "guitar", bar: 1, first: 1, last: 8, total: 8, meters: false, name: "8 bars" },
  { score: "longGuitar", bar: 1, first: 1, last: 16, total: 256, meters: false, name: "bars 1 to 16 of 256" },
  { score: "longGuitar", bar: 256, first: 241, last: 256, total: 256, meters: false, name: "bars 241 to 256 of 256" },
  { score: "guitar", bar: 1, first: 1, last: 8, total: 8, meters: true, name: "8 bars beside moving meters" },
] as const;

/** Prepare and verify the edit that every timed key will change. */
async function prepare(page: Page, { score, bar, first, last, total, name }: (typeof cases)[number]): Promise<void> {
  await page.waitForSelector(".caret");
  const chooser = page.getByRole("combobox", { name: "Open a score" });
  if (score !== "guitar") await chooser.selectOption(score);
  await page.waitForFunction(
    ({ score, total }) =>
      document.querySelector('[role="tab"][aria-current="page"]')?.textContent ===
        (score === "guitar" ? "Guitar" : "Guitar riff") &&
      document.querySelector(".position")?.textContent?.includes(`of ${total},`) &&
      document.activeElement?.classList.contains("sheet"),
    { score, total },
  );

  const { firstBar, lastBar } = await shortcutsIn(page);
  await page.keyboard.press(bar === 1 ? firstBar : lastBar);
  const place = `Bar ${bar}, beat 1, string 1:`;
  await page.waitForFunction((place) => document.querySelector("#caret-text")?.textContent?.startsWith(place), place);

  const [response] = await Promise.all([
    page.waitForResponse(
      (response) => response.url().endsWith("/session") && response.request().postDataJSON().call === "submit",
    ),
    page.keyboard.press("0"),
  ]);
  const { ok: warmup } = (await response.json()) as { ok?: Submitted };
  assert(warmup?.reply.result === "done" && warmup.reply.change.kind === "edited", `${name}: warm-up edit failed`);
  assert.equal(warmup.page.score.measureCount, total, `${name}: wrong score length`);
  assert.equal(warmup.page.stops[warmup.page.caret]?.number, bar, `${name}: edit landed in the wrong bar`);
  assert.deepEqual(
    warmup.page.score.measures.map(({ number }) => number),
    Array.from({ length: last - first + 1 }, (_, index) => first + index),
    `${name}: wrong score window`,
  );

  // The caret text updates before the drawing. Wait for the seed note in both views and the late bar number in the ink.
  await page.waitForFunction(
    ({ first, note }) =>
      document.querySelector("#caret-text")?.textContent?.startsWith(note) &&
      document.querySelectorAll(".selection").length === 2 &&
      (first === 1 ||
        [...document.querySelectorAll(".drawing text")].some((text) => text.textContent === String(first))),
    { first, note: `${place} E5, sounds E4, string 1 fret 0, ` },
  );
}

const root = fileURLToPath(new URL("..", import.meta.url));
const browser = await chromium.launch({ channel: "chrome" });
let server: PreviewServer | undefined;
try {
  server = await preview({ root, preview: { port: 5310 }, logLevel: "error" });
  const url = server.resolvedUrls?.local[0];
  assert(url, "The preview has no local address");
  console.log(`Chrome ${browser.version()}, 1360 by 820 points, milliseconds from the key`);
  for (const entry of cases) {
    const page = await browser.newPage({ viewport: { width: 1360, height: 820 } });
    await page.goto(url);
    try {
      await prepare(page, entry);
    } catch (error) {
      throw new Error(`Could not prepare ${entry.name} for timing`, { cause: error });
    }
    if (entry.meters) await page.evaluate(moveMeters);
    await page.evaluate(watch);
    for (const [index, fret] of FRETS.entries()) {
      await page.keyboard.press(fret);
      await page.waitForFunction((count) => window.costs.length === count, index + 1);
    }
    const samples = await page.evaluate(costs);
    console.log(`${entry.name}: to the new drawing  ${summary(samples.map(({ drawing }) => drawing))}`);
    console.log(`${entry.name}: to the task after its frame  ${summary(samples.map(({ frame }) => frame))}`);
    await page.close();
  }
} finally {
  await Promise.all([browser.close(), server?.close()]);
}
