import { expect, test } from "vitest";
import { gestureFor } from "../src/editor/keys.ts";

const key = (key: string, modifiers: Partial<KeyboardEvent> = {}) => ({
  key,
  code: "",
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  ...modifiers,
});

test.each([false, true])("bar commands use the platform shortcut modifier (mac=%s)", (mac) => {
  const command = mac ? { metaKey: true } : { ctrlKey: true };
  for (const [letter, action] of [
    ["c", "copy"],
    ["x", "cut"],
    ["v", "paste"],
    ["d", "duplicate"],
  ] as const) {
    expect(gestureFor(key(letter, command), mac)).toEqual({ do: "bars", command: action });
    expect(gestureFor(key(letter, { ...command, repeat: true }), mac)).toBeNull();
    expect(gestureFor(key(letter, { ...command, altKey: true }), mac)).toBeNull();
    expect(gestureFor(key(letter, { ...command, isComposing: true }), mac)).toBeNull();
    expect(gestureFor(key(letter, { ctrlKey: true, metaKey: true }), mac)).toBeNull();
  }
  for (const [letter, action] of [
    ["C", "copy"],
    ["X", "cut"],
  ] as const) {
    const chord = key(letter, { ...command, shiftKey: true });
    expect(gestureFor(chord, mac)).toEqual({ do: "bars", command: action });
    expect(gestureFor(chord, mac, "map")).toBeNull();
    expect(gestureFor({ ...chord, repeat: true }, mac)).toBeNull();
    expect(gestureFor({ ...chord, isComposing: true }, mac)).toBeNull();
  }
  expect(gestureFor(key("м", { ...command, code: "KeyV" }), mac)).toEqual({ do: "bars", command: "paste" });
  expect(gestureFor(key("V", { ...command, shiftKey: true }), mac)).toEqual({ do: "bars", command: "pasteInsert" });
  expect(gestureFor(key("a", command), mac)).toEqual({ do: "selectAllBars" });
});

test.each([false, true])("Shift extends beats on the score and bars on the map (mac=%s)", (mac) => {
  const command = mac ? { metaKey: true } : { ctrlKey: true };
  expect(gestureFor(key("ArrowLeft", { shiftKey: true }), mac)).toEqual({ do: "extendBeats", by: -1 });
  expect(gestureFor(key("ArrowLeft", { shiftKey: true }), mac, "map")).toEqual({ do: "extendBars", by: -1 });
  expect(gestureFor(key("ArrowRight", { ...command, shiftKey: true }), mac)).toEqual({ do: "extendBars", by: 1 });
  expect(gestureFor(key("Home", { ...command, shiftKey: true }), mac)).toEqual({ do: "extendBarsTo", to: "first" });
  expect(gestureFor(key("End", { ...command, shiftKey: true }), mac)).toEqual({ do: "extendBarsTo", to: "last" });
  expect(gestureFor(key("ArrowLeft", command), mac)).toEqual({ do: "bar", by: -1 });
  expect(gestureFor(key("ArrowRight"), mac)).toEqual({ do: "time", by: 1 });
  for (const zoom of ["+", "=", "-", "0"]) expect(gestureFor(key(zoom, command), mac)).toBeNull();
});

test("bar insertion and deletion distinguish the Mac and Linux chords", () => {
  expect(gestureFor(key("Insert"), false)).toEqual({ do: "bars", command: "insertBefore" });
  expect(gestureFor(key("Insert"), true)).toBeNull();
  expect(gestureFor(key("Insert", { repeat: true }), false)).toBeNull();
  expect(gestureFor(key("Delete", { ctrlKey: true }), false)).toEqual({ do: "bars", command: "delete" });
  expect(gestureFor(key("Delete", { metaKey: true }), true)).toBeNull();
  expect(gestureFor(key("-", { ctrlKey: true }), true)).toEqual({ do: "bars", command: "delete" });
  expect(gestureFor(key("-", { ctrlKey: true, repeat: true }), true)).toBeNull();
  expect(gestureFor(key("-", { ctrlKey: true }), false)).toBeNull();
  expect(gestureFor(key("Delete"), false)).toEqual({ do: "delete" });
  expect(gestureFor(key("Backspace"), false)).toEqual({ do: "eraseDigit" });
  expect(gestureFor(key("Backspace", { repeat: true }), false)).toBeNull();
});
