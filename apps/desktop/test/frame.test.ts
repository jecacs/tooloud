import { Children, type ComponentProps, isValidElement, type ReactNode } from "react";
import { afterEach, describe, expect, test, vi } from "vitest";
import { currentStop, Editor, type EditorState, selectedNote } from "../src/editor/editor.ts";
import { focusBeforePaneRemoval, PaneToggles, paneLayout, Tool } from "../src/workspace/Frame.tsx";
import { Palette } from "../src/workspace/Palette.tsx";
import { type RustPort, startRust } from "./rust.ts";

describe("score workspace panes", () => {
  test("defaults match the available side and bottom room", () => {
    expect(paneLayout("wide", false, {}, null)).toEqual({
      palette: true,
      inspector: true,
      global: true,
      overlay: null,
    });
    expect(paneLayout("medium", false, {}, null)).toEqual({
      palette: true,
      inspector: false,
      global: true,
      overlay: null,
    });
    expect(paneLayout("narrow", true, {}, null)).toEqual({
      palette: false,
      inspector: false,
      global: false,
      overlay: null,
    });
    expect(paneLayout("wide", true, {}, null)).toEqual({
      palette: true,
      inspector: true,
      global: false,
      overlay: null,
    });
  });

  test("the narrow viewport shows only the explicitly opened side pane", () => {
    const choices = { palette: false, inspector: true, global: true };
    expect(paneLayout("narrow", true, choices, "palette")).toEqual({
      palette: true,
      inspector: false,
      global: true,
      overlay: "palette",
    });
    expect(paneLayout("narrow", true, choices, "inspector")).toEqual({
      palette: false,
      inspector: true,
      global: true,
      overlay: "inspector",
    });
    expect(paneLayout("narrow", true, choices, null)).toEqual({
      palette: false,
      inspector: false,
      global: true,
      overlay: null,
    });
  });

  test("a manually opened inspector remains temporary alongside the medium palette", () => {
    expect(paneLayout("medium", false, { inspector: true }, null)).toEqual({
      palette: true,
      inspector: true,
      global: true,
      overlay: "inspector",
    });
    expect(paneLayout("medium", false, { palette: false, inspector: true, global: false }, null)).toEqual({
      palette: false,
      inspector: true,
      global: false,
      overlay: null,
    });
  });
});

test.each([
  { focused: ".inspector", next: paneLayout("medium", false, {}, null), toggle: "toggle-inspector" },
  { focused: ".editing-palette", next: paneLayout("narrow", false, {}, null), toggle: "toggle-palette" },
  { focused: ".global-view", next: paneLayout("wide", true, {}, null), toggle: "toggle-global" },
])("a pane losing room returns its keyboard focus to $toggle", ({ focused, next, toggle }) => {
  let active = focused;
  const focus = vi.fn(() => {
    active = `#${toggle}`;
  });
  const getElementById = vi.fn(() => ({ focus }));
  vi.stubGlobal("document", { activeElement: { closest: (selector: string) => active === selector }, getElementById });
  try {
    focusBeforePaneRemoval(next);
    expect(getElementById).toHaveBeenCalledExactlyOnceWith(toggle);
    expect(focus).toHaveBeenCalledExactlyOnceWith({ preventScroll: true });
    // Duplicate media changes and focus in the score have no pane focus to restore.
    focusBeforePaneRemoval(next);
    active = ".sheet";
    focusBeforePaneRemoval(next);
    expect(focus).toHaveBeenCalledTimes(1);
  } finally {
    vi.unstubAllGlobals();
  }
});

test("a pane that still fits keeps its own keyboard focus", () => {
  const getElementById = vi.fn();
  vi.stubGlobal("document", {
    activeElement: { closest: (selector: string) => selector === ".inspector" },
    getElementById,
  });
  try {
    focusBeforePaneRemoval(paneLayout("medium", true, { inspector: true }, null));
    expect(getElementById).not.toHaveBeenCalled();
  } finally {
    vi.unstubAllGlobals();
  }
});

function findTool(node: ReactNode, label: string): ComponentProps<typeof Tool> | undefined {
  for (const child of Children.toArray(node)) {
    if (!isValidElement<ComponentProps<typeof Tool>>(child)) continue;
    if (child.type === Tool && child.props.label === label) return child.props;
    const nested = findTool(child.props.children, label);
    if (nested) return nested;
  }
  return undefined;
}

test.each([
  { name: "Editing palette", hint: "F2" },
  { name: "Global view", hint: "F8" },
  { name: "Inspector", hint: "Song F5 · Track F6" },
])("the $name toolbar control shows its pane keys", ({ name, hint }) => {
  const toolbar = PaneToggles({ layout: paneLayout("wide", false, {}, null), toggle: vi.fn() });
  expect(findTool(toolbar, name)).toMatchObject({ label: name, hint, pressed: true });
});

let rust: RustPort | undefined;
afterEach(() => {
  rust?.end();
  rust = undefined;
});

function withPalette() {
  const port = startRust();
  rust = port;
  const submitted: Parameters<RustPort["submit"]>[0][] = [];
  const editor = new Editor({
    ...port,
    submit: (intent, page) => {
      submitted.push(intent);
      return port.submit(intent, page);
    },
  });
  const state = () => {
    const current = editor.state();
    if (!current) throw new Error("Open a score first");
    return current;
  };
  const tool = (label: string, snapshot: EditorState = state()) => {
    const found = findTool(Palette({ editor, state: snapshot }), label);
    if (!found) throw new Error(`Missing palette tool ${label}`);
    return found;
  };
  const click = async (label: string) => {
    const button = tool(label);
    expect(button.disabled).not.toBe(true);
    button.onUse();
    await editor.idle();
  };
  return { editor, state, submitted, tool, click };
}

test("the palette changes input duration, preserves a pending fret across a pane toggle and uses queued navigation", async () => {
  const { editor, state, submitted, tool, click } = withPalette();
  await editor.open("guitar");
  expect(tool("Quarter").pressed).toBe(true);
  expect(tool("Staff input").pressed).toBe(false);
  expect(tool("TAB input").pressed).toBe(true);
  expect(tool("Add chord tone").disabled).toBe(true);
  expect(tool("Previous measure").disabled).toBe(true);

  await click("Eighth");
  expect(state().step.base).toBe("eighth");
  expect(tool("Eighth").pressed).toBe(true);
  expect(submitted).toHaveLength(0);
  await editor.perform({ do: "digit", digit: 2 });
  const pending = state();
  expect(pending.typed).toBe("2");
  const toggle = vi.fn();
  const pane = findTool(PaneToggles({ layout: paneLayout("wide", false, {}, null), toggle }), "Editing palette");
  expect(pane?.pressed).toBe(true);
  pane?.onUse();
  expect(toggle).toHaveBeenCalledExactlyOnceWith("palette", true);
  expect(state()).toBe(pending);
  expect(submitted).toHaveLength(0);

  await click("Next measure");
  expect(currentStop(state()).number).toBe(2);
  expect(submitted).toHaveLength(1);
  expect(submitted[0]?.action).toMatchObject({
    do: "edit",
    edits: [{ do: "insertFret", value: { base: "eighth" }, stop: { string: 1, fret: 2 } }],
  });
  await click("Previous measure");
  expect(currentStop(state()).number).toBe(1);
  expect(submitted).toHaveLength(1);
  expect(tool("Same pitch on string above").disabled).toBe(true);
  const original = selectedNote(state())?.note;
  expect(original).toBeDefined();
  await click("Same pitch on string below");
  expect(selectedNote(state())).toMatchObject({ note: original, stop: { string: 2, fret: 7 } });
  expect(tool("Add chord tone").disabled).toBe(true);
  await click("Staff input");
  expect(state().selected).toBe(original);
  expect(tool("Add chord tone").disabled).toBe(false);

  await editor.open("piano");
  expect(tool("TAB input").disabled).toBe(true);
  expect(tool("Same pitch on string below").disabled).toBe(true);
});

test.each([
  { view: "tab", picked: 0, string: 2, fret: 4 },
  { view: "tab", picked: 1, string: 3, fret: 8 },
  { view: "staff", picked: 1, string: 3, fret: 8 },
] as const)(
  "Confirm note applies fingering $picked exactly once from $view",
  async ({ view, picked, string, fret }) => {
    const { editor, state, submitted, tool, click } = withPalette();
    await editor.open("guitar");
    expect(tool("Confirm note").disabled).toBe(true);
    await editor.perform({ do: "digit", digit: 0 });
    const first = state();
    if (view === "staff") await click("Staff input");
    await click("Lower semitone");
    expect(state()).toMatchObject({ view, problem: { kind: "choose", picked: 0 } });
    expect(state().page.score.revision).toBe(first.page.score.revision);
    if (picked) await click(view === "tab" ? "String below" : "Lower staff position");
    expect(state().problem).toMatchObject({ kind: "choose", picked });
    await click("Confirm note");
    expect(state().problem).toBeNull();
    expect(state().page.score.revision).toBe("2");
    expect(selectedNote(state())).toMatchObject({ note: first.selected, midi: 63, stop: { string, fret } });
    expect(submitted).toHaveLength(3);
    expect(submitted[2]).toMatchObject({
      expected: first.page.score.revision,
      action: { do: "edit", edits: [{ do: "changePitch", note: first.selected, string }] },
    });
  },
);

test.each(["cancel", "undo"] as const)(
  "%s cancels the fingering choice and preserves the original note",
  async (gesture) => {
    const { editor, state, submitted, tool, click } = withPalette();
    await editor.open("guitar");
    await editor.perform({ do: "digit", digit: 0 });
    const original = selectedNote(state());
    await click("Lower semitone");
    expect(state().problem?.kind).toBe("choose");
    await editor.perform({ do: gesture });
    expect(state().problem).toBeNull();
    expect(selectedNote(state())).toEqual(original);
    expect(state().page.score.revision).toBe("1");
    expect(submitted).toHaveLength(2);
    expect(tool("Confirm note").disabled).toBe(true);
  },
);

test("restating the active input mode leaves the first digit for one two-digit fret edit", async () => {
  const { editor, state, submitted, tool, click } = withPalette();
  await editor.open("guitar");
  await editor.perform({ do: "digit", digit: 1 });
  const pending = state();
  const perform = vi.spyOn(editor, "perform");
  expect(tool("TAB input").pressed).toBe(true);
  await click("TAB input");
  expect(perform).not.toHaveBeenCalled();
  expect(state()).toBe(pending);
  expect(state().typed).toBe("1");
  expect(submitted).toHaveLength(0);
  await editor.perform({ do: "digit", digit: 2 });
  expect(state().typed).toBe("");
  expect(submitted).toHaveLength(1);
  expect(state().page.score.revision).toBe("1");
  expect(selectedNote(state())?.stop).toEqual({ string: 1, fret: 12 });

  await editor.perform({ do: "digit", digit: 2 });
  expect(state().typed).toBe("2");
  await click("Staff input");
  expect(state()).toMatchObject({ view: "staff", typed: "" });
  expect(selectedNote(state())?.stop).toEqual({ string: 1, fret: 2 });
  const inStaff = state();
  perform.mockClear();
  expect(tool("Staff input").pressed).toBe(true);
  await click("Staff input");
  expect(perform).not.toHaveBeenCalled();
  expect(state()).toBe(inStaff);
});

test("resolvable stale and lost notices enable confirmation, while a refusal leaves idle TAB unchanged", async () => {
  const { editor, state, tool } = withPalette();
  await editor.open("guitar");
  const idle = state();
  for (const kind of ["stale", "lost"] as const) {
    expect(tool("Confirm note", { ...idle, problem: { kind, message: "Resolve the request" } }).disabled).toBe(false);
  }
  await editor.perform({ do: "digit", digit: 2 });
  await editor.perform({ do: "digit", digit: 3 });
  expect(state()).toMatchObject({ typed: "", problem: { kind: "refused" } });
  expect(tool("Confirm note").disabled).toBe(true);
});
