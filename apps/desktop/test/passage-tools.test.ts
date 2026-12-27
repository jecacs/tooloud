import { Children, type ComponentProps, isValidElement, type ReactNode } from "react";
import { expect, test, vi } from "vitest";
import { selectedBeats } from "../src/editor/beat-selection.ts";
import { currentStop, Editor } from "../src/editor/editor.ts";
import { techniqueShortcut } from "../src/editor/keys.ts";
import { Tool } from "../src/workspace/Frame.tsx";
import { Palette } from "../src/workspace/Palette.tsx";
import { editPassageCommand, type PassageDrawing, passagePlacement } from "../src/workspace/passage-controls.ts";
import { startRust } from "./rust.ts";

function findTool(node: ReactNode, label: string): ComponentProps<typeof Tool> | undefined {
  for (const child of Children.toArray(node)) {
    if (!isValidElement<ComponentProps<typeof Tool>>(child)) continue;
    if (child.type === Tool && child.props.label === label) return child.props;
    const nested = findTool(child.props.children, label);
    if (nested) return nested;
  }
  return undefined;
}

test("the palette offers both fretted marks for acknowledged beats 2–4 of Guitar 2", async () => {
  const rust = startRust();
  try {
    const editor = new Editor(rust);
    await editor.open("guitarDuo");
    const opened = editor.state();
    const staff = opened?.page.score.parts[1]?.staves[0]?.staff;
    if (!opened || !staff) throw new Error("Missing Guitar 2.");
    expect(await editor.selectTrack(staff, opened.page.score)).toBe(true);
    for (const digit of [3, 4, 5]) {
      await editor.perform({ do: "time", by: 1 });
      await editor.perform({ do: "digit", digit });
      await editor.perform({ do: "confirm" });
    }
    await editor.perform({ do: "time", by: -1 });
    await editor.perform({ do: "time", by: -1 });
    await editor.perform({ do: "extendBeats", by: 1 });
    await editor.perform({ do: "extendBeats", by: 1 });
    const state = editor.state();
    if (state?.range?.kind !== "beats") throw new Error("Missing acknowledged beat range.");
    expect(state.range.staff).toBe(staff);
    expect(selectedBeats(state.page, state.range).map(({ stop }) => stop.beat)).toEqual(["2", "3", "4"]);
    const palette = Palette({ editor, state });
    expect(findTool(palette, "Let ring")?.disabled).toBe(false);
    expect(findTool(palette, "Palm mute")?.disabled).toBe(false);
    expect(findTool(palette, "Tie")?.disabled).toBe(true);
    expect(editPassageCommand(state, "clear", false)).toBe("clear");
    expect(editPassageCommand(state, "paste", false)).toBe("paste");
    expect(editPassageCommand(state, "duplicate", false)).toBeNull();

    await editor.perform({ do: "cancel" });
    const caret = editor.state();
    if (!caret) throw new Error("Missing caret after cancelling selection.");
    expect(editPassageCommand(caret, "copy", false)).toBe("copy");
    expect(editPassageCommand(caret, "cut", false)).toBe("cut");
    expect(editPassageCommand(caret, "paste", false)).toBeNull();
    expect(editPassageCommand(caret, "paste", true)).toBe("paste");

    if (!caret.selected) throw new Error("Missing first tone of the selected passage.");
    await editor.perform(
      { do: "setLetRing", note: caret.selected, enabled: true },
      caret.page.score,
      (target) => target === editor.state(),
    );
    await editor.perform({ do: "extendBeats", by: 1 });
    await editor.perform({ do: "extendBeats", by: 1 });
    const partiallyMarked = editor.state();
    if (partiallyMarked?.range?.kind !== "beats") throw new Error("Missing partly marked passage.");
    const markedPalette = Palette({ editor, state: partiallyMarked });
    expect(findTool(markedPalette, "Let ring")).toMatchObject({ disabled: false, pressed: false });
    expect(findTool(markedPalette, "Palm mute")?.disabled).toBe(true);
    expect(findTool(markedPalette, "Dead note")?.disabled).toBe(true);

    await editor.perform({ do: "cancel" });
    await editor.perform({ do: "extendBars", by: 1 });
    const bars = editor.state();
    if (bars?.range?.kind !== "bars") throw new Error("Missing deliberate bar selection.");
    expect(editPassageCommand(bars, "copy", true)).toBeNull();
    expect(editPassageCommand(bars, "paste", true)).toBeNull();
  } finally {
    rust.end();
  }
});

test("passage placement rechecks the current drawing and refuses a different beat of the same bar", async () => {
  const rust = startRust();
  try {
    const editor = new Editor(rust);
    await editor.open("guitarDuo");
    const start = editor.state();
    if (!start) throw new Error("Missing starting caret.");
    const ready = vi.fn(() => true);
    const original: PassageDrawing = { editor, sheet: {} as HTMLElement, ready };
    const drawing: { current: PassageDrawing | null } = { current: original };
    const placed = passagePlacement(drawing, editor, start);
    expect(placed(start)).toBe(true);
    drawing.current = { ...original, ready: () => false };
    expect(placed(start)).toBe(false);
    drawing.current = original;

    await editor.perform({ do: "time", by: 1 });
    const moved = editor.state();
    if (!moved) throw new Error("Missing moved caret.");
    expect(currentStop(moved).measure).toBe(currentStop(start).measure);
    expect(currentStop(moved).onset).not.toBe(currentStop(start).onset);
    expect(placed(moved)).toBe(false);

    drawing.current = { ...original, sheet: {} as HTMLElement };
    expect(placed(start)).toBe(false);
    drawing.current = null;
    expect(placed(start)).toBe(false);
  } finally {
    rust.end();
  }
});

test("Shift+P keeps its meaning across layouts and excludes repeats, composing and conflicting modifiers", () => {
  const palmMute = { key: "P", code: "KeyP", shiftKey: true, ctrlKey: false, altKey: false, metaKey: false };
  expect(techniqueShortcut(palmMute)).toBe("setPalmMute");
  expect(techniqueShortcut({ ...palmMute, key: "З" })).toBe("setPalmMute");
  expect(techniqueShortcut({ ...palmMute, shiftKey: false })).toBeNull();
  for (const blocked of ["repeat", "isComposing", "defaultPrevented", "ctrlKey", "altKey", "metaKey"] as const) {
    expect(techniqueShortcut({ ...palmMute, [blocked]: true })).toBeNull();
  }
  expect(techniqueShortcut({ ...palmMute, key: "I", code: "KeyI", shiftKey: false })).toBe("setLetRing");
  expect(techniqueShortcut({ ...palmMute, key: "X", code: "KeyX", shiftKey: false })).toBe("dead");
});
