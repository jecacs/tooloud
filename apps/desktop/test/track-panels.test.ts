import { Children, type ComponentProps, createElement, isValidElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test } from "vitest";
import { currentStop, Editor } from "../src/editor/editor.ts";
import { drawingOf, scoreForTrack } from "../src/editor/Score.tsx";
import { Tool } from "../src/workspace/Frame.tsx";
import { Inspector, inspectorFacts } from "../src/workspace/Inspector.tsx";
import { activeTrack, barOverview } from "../src/workspace/overview.ts";
import { Palette } from "../src/workspace/Palette.tsx";
import { trackStaff } from "../src/workspace/TrackButtons.tsx";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort | undefined;
afterEach(() => {
  rust?.end();
  rust = undefined;
});

async function open(choice: "guitarDuo" | "piano") {
  rust = startRust();
  const editor = new Editor(rust);
  const state = () => {
    const current = editor.state();
    if (!current) throw new Error("Missing session");
    return current;
  };
  await editor.open(choice);
  return { editor, state };
}

test("a same-revision track switch redraws a single part on the original grid", async () => {
  const { editor, state } = await open("guitarDuo");
  const original = state();
  const { score } = original.page;
  const [first, second] = score.parts;
  const secondStaff = second?.staves[0]?.staff;
  if (!first || !second || !secondStaff) throw new Error("Missing guitar tracks");

  expect(score.measureCount).toBe(20);
  expect(activeTrack(original).part).toBe(first);
  expect(barOverview(score).map(({ bars }) => bars[0]?.pitches)).toEqual([1, 2]);
  const firstView = scoreForTrack(score, first);
  const secondView = scoreForTrack(score, second);
  expect(firstView.parts).toEqual([first]);
  expect(secondView.parts).toEqual([second]);
  expect(firstView.parts[0]).toBe(first);
  expect(secondView.parts[0]).toBe(second);
  expect(secondView.measures).toBe(score.measures);
  expect(drawingOf(firstView, first.part)).not.toBe(drawingOf(secondView, second.part));

  await editor.perform({ do: "time", by: 1 });
  const onset = currentStop(state()).onset;
  expect(await editor.selectTrack(secondStaff, state().page.score)).toBe(true);
  expect(currentStop(state()).onset).toEqual(onset);
  expect(activeTrack(state()).part).toBe(second);
  expect(state().page.score.session).toBe(score.session);
  expect(state().page.score.revision).toBe(score.revision);
  expect(state().page.score.parts).toEqual([first, second]);
  expect(inspectorFacts(state())).toMatchObject({ instrumentLabel: "Guitar 2", trackNumber: 2, trackCount: 2 });
  const markup = renderToStaticMarkup(createElement(Inspector, { state: state(), activateTrack: () => {} }));
  expect(markup).toContain('aria-label="Select track 1" aria-pressed="false"');
  expect(markup).toContain('aria-label="Select track 2" aria-pressed="true"');

  expect(await editor.selectTrack("missing-track", state().page.score)).toBe(false);
  expect(activeTrack(state()).part).toBe(second);
  expect(currentStop(state()).onset).toEqual(onset);
});

test("a piano retains both staves and keeps its current staff for the same track", async () => {
  const { state } = await open("piano");
  const { score } = state().page;
  const { part } = activeTrack(state());
  const staves = part.staves.map(({ staff }) => staff);
  const [first, second] = staves;
  if (!first || !second) throw new Error("Missing piano staves");
  expect(scoreForTrack(score, part)).toBe(score);
  expect(scoreForTrack(score, part).parts[0]?.staves).toHaveLength(2);
  expect(trackStaff(staves, second)).toBe(second);
  expect(trackStaff(staves, "another-track")).toBe(first);
  expect(inspectorFacts(state())).toMatchObject({ instrumentLabel: "Piano", trackCount: 1, staffCount: 2 });
  expect(renderToStaticMarkup(createElement(Inspector, { state: state() }))).not.toContain("Select track");
});

function deleteNoteTool(node: ReactNode): ComponentProps<typeof Tool> | undefined {
  for (const child of Children.toArray(node)) {
    if (!isValidElement<ComponentProps<typeof Tool>>(child)) continue;
    if (child.type === Tool && child.props.label === "Delete note or rest") return child.props;
    const found = deleteNoteTool(child.props.children);
    if (found) return found;
  }
}

test("note-only removal checks both the palette's range and the current range", async () => {
  const { editor, state } = await open("guitarDuo");
  const tool = () => {
    const found = deleteNoteTool(Palette({ editor, state: state() }));
    if (!found) throw new Error("Missing note removal");
    return found;
  };
  const first = state();
  const measure = currentStop(first);
  const formerlyEnabled = tool();
  expect(formerlyEnabled.disabled).toBe(false);
  await editor.selectBars(measure, measure, first.page.score);
  expect(state().range).toBeTruthy();

  const formerlyDisabled = tool();
  expect(formerlyDisabled.disabled).toBe(true);
  formerlyEnabled.onUse();
  await editor.idle();
  expect(state().page.score).toBe(first.page.score);
  expect(state().range).toBeTruthy();

  await editor.perform({ do: "cancel" });
  formerlyDisabled.onUse();
  await editor.idle();
  expect(state().page.score).toBe(first.page.score);

  const enabled = tool();
  expect(enabled.disabled).toBe(false);
  enabled.onUse();
  await editor.idle();
  expect(barOverview(state().page.score).map(({ bars }) => bars[0]?.pitches)).toEqual([0, 2]);
});
