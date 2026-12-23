/**
 * Measures the time from a key to the changed score in Google Chrome, with the
 * built window and the release build of the Rust session.
 *
 *   npm run build && node apps/desktop/test/cost.ts
 */
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { preview } from "vite";
import { costs, FRETS, moveMeters, summary, watch } from "./probe.ts";

const root = fileURLToPath(new URL("..", import.meta.url));
const server = await preview({ root, preview: { port: 5310 }, logLevel: "error" });
const browser = await chromium.launch({ channel: "chrome" });
console.log(`Chrome ${browser.version()}, 1360 by 820 points, milliseconds from the key`);
for (const [score, jump, name] of [
  ["guitar", "Control+Home", "8 bars"],
  ["longGuitar", "Control+Home", "bars 1 to 16 of 256"],
  ["longGuitar", "Control+End", "bars 241 to 256 of 256"],
  ["guitar", "Control+Home", "8 bars beside moving meters"],
] as const) {
  const page = await browser.newPage({ viewport: { width: 1360, height: 820 } });
  await page.goto(server.resolvedUrls?.local[0] ?? "");
  await page.waitForSelector(".caret");
  await page.selectOption("select", score);
  await page.keyboard.press(jump);
  await page.keyboard.press("0");
  await page.waitForFunction(() => document.querySelector("#caret-text")?.textContent?.includes("fret 0"));
  if (name.includes("meters")) await page.evaluate(moveMeters);
  await page.evaluate(watch);
  for (const [index, fret] of FRETS.entries()) {
    await page.keyboard.press(fret);
    await page.waitForFunction((count) => window.costs.length === count, index + 1);
  }
  const samples = await page.evaluate(costs);
  console.log(`${name}: to the new drawing  ${summary(samples.map(({ drawing }) => drawing))}`);
  console.log(`${name}: to the task after its frame  ${summary(samples.map(({ frame }) => frame))}`);
  await page.close();
}
await browser.close();
await server.close();
