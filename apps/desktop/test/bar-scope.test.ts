import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { BarStatus } from "../src/App.tsx";
import { currentStop, Editor } from "../src/editor/editor.ts";
import { startRust } from "./rust.ts";

test.each([
  [false, "Bar actions · Current bar 2 · All tracks"],
  [true, "Bar actions · Selected bar 1 · All tracks"],
] as const)("shows the two-guitar bar target with an explicit selection of %s", async (select, expected) => {
  const rust = startRust();
  try {
    const editor = new Editor(rust);
    await editor.open("guitarDuo");
    const opened = editor.state();
    const second = opened?.page.score.parts[1]?.staves[0]?.staff;
    if (!opened || !second) throw new Error("Missing the second guitar");
    await editor.selectTrack(second, opened.page.score);
    await editor.perform({ do: "goto", bar: 2 });
    const source = editor.state()?.page.score;
    const first = source?.measures[0];
    if (!source || first?.number !== 1) throw new Error("Missing bar 1");
    if (select) await editor.selectBars(first, first, source);

    const state = editor.state();
    if (!state) throw new Error("Missing the score");
    expect(state.page.staff).toBe(second);
    expect(currentStop(state).number).toBe(2);
    expect(renderToStaticMarkup(createElement(BarStatus, { state }))).toContain(expected);
  } finally {
    rust.end();
  }
});

test("shows a reversed selection through the last bar and retains a refusal", async () => {
  const rust = startRust();
  try {
    const editor = new Editor(rust);
    await editor.open("longGuitar");
    await editor.perform({ do: "goto", bar: 256 });
    await editor.perform({ do: "extendBars", by: -1 });
    await editor.perform({ do: "selectAllBars" });

    const state = editor.state();
    if (!state) throw new Error("Missing the score");
    expect(state.range).toMatchObject({ anchor: { number: 256 }, focus: { number: 255 } });
    expect(currentStop(state).number).toBe(256);
    const markup = renderToStaticMarkup(createElement(BarStatus, { state }));
    expect(markup).toContain("Bar actions · Selected bars 255–256 · 1 track");
    expect(markup).toContain("Select up to 64 bars.");
  } finally {
    rust.end();
  }
});
