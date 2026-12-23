import { expect, test } from "vitest";
import { editorShortcuts } from "./shortcuts.ts";

test("Chrome checks on a Mac send Command and Shift-Command-Z", () => {
  expect(editorShortcuts("MacIntel")).toEqual({
    undo: "Meta+z",
    redo: "Shift+Meta+z",
    firstBar: "Meta+Home",
    lastBar: "Meta+End",
    nextBar: "Meta+ArrowRight",
    staff: "Meta+ArrowUp",
    tab: "Meta+ArrowDown",
    zoomIn: "Meta+=",
    zoomOut: "Meta+-",
    resetZoom: "Meta+0",
  });
});

test("Chrome checks on Linux send Control and Control-Y", () => {
  expect(editorShortcuts("Linux x86_64")).toEqual({
    undo: "Control+z",
    redo: "Control+y",
    firstBar: "Control+Home",
    lastBar: "Control+End",
    nextBar: "Control+ArrowRight",
    staff: "Control+ArrowUp",
    tab: "Control+ArrowDown",
    zoomIn: "Control+=",
    zoomOut: "Control+-",
    resetZoom: "Control+0",
  });
});
