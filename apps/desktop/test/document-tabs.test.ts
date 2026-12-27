import { expect, test } from "vitest";
import { tabDestination, tabMoveBefore, tabScrollOffset } from "../src/workspace/document-tab-order.ts";

const scores = [
  { id: "session-a", title: "Guitar" },
  { id: "session-b", title: "Guitar" },
  { id: "session-c", title: "Étude" },
];

test("earlier and later keys follow session order even when titles repeat", () => {
  expect(tabDestination(scores, "session-b", "ArrowLeft")).toBe("session-a");
  expect(tabDestination(scores, "session-a", "ArrowRight")).toBe("session-b");
  expect(tabDestination(scores, "session-a", "ArrowLeft")).toBe("session-c");
  expect(tabDestination(scores, "session-c", "ArrowRight")).toBe("session-a");
  expect(tabDestination(scores, "session-b", "Home")).toBe("session-a");
  expect(tabDestination(scores, "session-b", "End")).toBe("session-c");
  expect(tabDestination(scores, "retired", "Home")).toBeUndefined();
  expect(tabDestination(scores, "session-b", "Enter")).toBeUndefined();
});

test("reordering requests use IDs, preserve no-op moves, and reject retired targets", () => {
  expect(tabMoveBefore(scores, "session-b", "session-a")).toBe("session-a");
  expect(tabMoveBefore(scores, "session-a", "session-c")).toBe("session-c");
  expect(tabMoveBefore(scores, "session-a", null)).toBeNull();
  expect(tabMoveBefore(scores, "session-a", "session-a")).toBeUndefined();
  expect(tabMoveBefore(scores, "session-a", "session-b")).toBeUndefined();
  expect(tabMoveBefore(scores, "session-c", null)).toBeUndefined();
  expect(tabMoveBefore(scores, "retired", null)).toBeUndefined();
  expect(tabMoveBefore(scores, "session-b", "retired")).toBeUndefined();
});

test("scroll buttons keep the entire list reachable and clamp at both ends", () => {
  expect(tabScrollOffset(0, 300, 1490, 1)).toBe(240);
  expect(tabScrollOffset(720, 300, 1490, -1)).toBe(480);
  expect(tabScrollOffset(960, 300, 1490, 1)).toBe(1190);
  expect(tabScrollOffset(120, 300, 1490, -1)).toBe(0);
  expect(tabScrollOffset(0, 300, 250, 1)).toBe(0);
});
