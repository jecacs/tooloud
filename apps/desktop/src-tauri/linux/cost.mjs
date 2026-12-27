// Measures the time from a key to the changed score in the native window. The
// cases and the measuring functions are the same as in test/cost.ts, which
// does this in Chrome.
//
//   cd apps/desktop
//   npm run tauri build
//   src-tauri/linux/headless.sh node src-tauri/linux/cost.mjs
//
// The clock of WebKit moves in steps of 1 ms, so each case takes many samples.
// The headless desktop has no screen. A timer gives the frames there, so the
// second number is not what a musician sees. The moving meters are simulated,
// because no audio exists yet.
import assert from "node:assert/strict";
import { setTimeout as wait } from "node:timers/promises";
import { costs, FRETS, moveMeters, summary, watch } from "../../test/probe.ts";
import { look, openApp, press } from "./webview.mjs";

const SAMPLES = 240;

for (const [score, bar, first, last, total, name] of [
  ["guitar", 1, 1, 8, 8, "8 bars"],
  ["longGuitar", 1, 1, 16, 256, "bars 1 to 16 of 256"],
  ["longGuitar", 256, 241, 256, 256, "bars 241 to 256 of 256"],
  ["guitar", 1, 1, 8, 8, "8 bars beside moving meters"],
]) {
  const app = await openApp();
  try {
    const place = await app.page(() => `${innerWidth} by ${innerHeight} points, scale ${devicePixelRatio}`);
    if (score !== "guitar") await app.openScore(score);
    await app.until(
      ({ score, total }) =>
        document.querySelector('[role="tab"][aria-current="page"]')?.textContent ===
          (score === "guitar" ? "Guitar" : "Guitar riff") &&
        document.querySelector(".position")?.textContent?.includes(`of ${total},`) &&
        document.activeElement?.classList.contains("sheet"),
      { score, total },
    );

    const jump = bar === 1 ? "Ctrl+Home" : "Ctrl+End";
    const atBar = (bar) =>
      document.querySelector("#caret-text")?.textContent?.startsWith(`Bar ${bar}, beat 1, string 1:`);
    await app.type(jump);
    await app.until(atBar, bar);

    // The edge button leads to the first bar just outside the rendered window.
    const edge = await app.page(() =>
      [...document.querySelectorAll(".sheet .more")].map((button) => button.textContent),
    );
    assert.deepEqual(edge, first > 1 ? ["Earlier bars"] : last < total ? ["Later bars"] : [], name);
    if (edge.length) {
      await app.page(() => document.querySelector(".sheet .more").click());
      await app.until(atBar, first > 1 ? first - 1 : last + 1);
      await app.type(jump);
      await app.until(atBar, bar);
    }

    await app.type("0");
    await app.until(
      ({ bar, first }) =>
        document
          .querySelector("#caret-text")
          ?.textContent?.startsWith(`Bar ${bar}, beat 1, string 1: E5, sounds E4, string 1 fret 0, `) &&
        document.querySelectorAll(".selection").length === 2 &&
        (first === 1 ||
          [...document.querySelectorAll(".drawing text")].some((text) => text.textContent === String(first))),
      { bar, first },
    );
    const frames = () => app.page(() => Number(document.querySelector("canvas[data-frames]")?.dataset.frames ?? 0));
    if (name.includes("meters")) await app.page(moveMeters);
    const framesBefore = await frames();
    await app.page(watch);
    for (let count = 1; count <= SAMPLES; count += 1) {
      await press(FRETS[(count - 1) % FRETS.length]);
      // Looking too early would make the page work while it is being measured.
      await wait(80);
      await app.until((count) => window.costs.length === count, count);
    }
    const samples = await app.page(costs);
    // The numbers count only if the typing worked and the meters really moved.
    const { caret, marks } = await look(app);
    assert.ok(caret.startsWith(`Bar ${bar}, beat 1, string 1:`), name);
    assert.match(caret, new RegExp(`fret ${FRETS[(SAMPLES - 1) % FRETS.length]}\\b`));
    assert.equal(marks, 2);
    const drawn = (await frames()) - framesBefore;
    if (name.includes("meters")) assert.ok(drawn > SAMPLES, `the meters drew only ${drawn} frames`);
    console.log(`${name}, ${place}, milliseconds from the key`);
    console.log(`  at the end: ${caret}; ${marks} marks; ${drawn} frames of the meters`);
    console.log(`  to the new drawing            ${summary(samples.map(({ drawing }) => drawing))}`);
    console.log(`  to the task after its frame   ${summary(samples.map(({ frame }) => frame))}`);
  } finally {
    await app.end();
  }
}
