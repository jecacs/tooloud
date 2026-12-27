import { expect, test } from "vitest";
import { gestureFor, techniqueShortcut } from "../src/editor/keys.ts";

const key = (key: string, more: Partial<KeyboardEvent> = {}) => ({
  key,
  code: "",
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  ...more,
});

test("undo and redo follow the platform", () => {
  expect(gestureFor(key("z", { ctrlKey: true }), false)).toEqual({ do: "undo" });
  expect(gestureFor(key("Z", { ctrlKey: true, shiftKey: true }), false)).toEqual({ do: "redo" });
  expect(gestureFor(key("y", { ctrlKey: true }), false)).toEqual({ do: "redo" });
  expect(gestureFor(key("z", { metaKey: true }), true)).toEqual({ do: "undo" });
  expect(gestureFor(key("z", { metaKey: true, shiftKey: true }), true)).toEqual({ do: "redo" });
  // The key of the other platform means nothing here.
  expect(gestureFor(key("z", { ctrlKey: true }), true)).toBeNull();
  expect(gestureFor(key("z", { metaKey: true }), false)).toBeNull();
  // A Mac has no Redo on Y.
  expect(gestureFor(key("y", { metaKey: true }), true)).toBeNull();
});

test("letters work on a Cyrillic layout, and on a French one they are the printed ones", () => {
  expect(gestureFor(key("я", { code: "KeyZ", ctrlKey: true }), false)).toEqual({ do: "undo" });
  expect(gestureFor(key("Я", { code: "KeyZ", ctrlKey: true, shiftKey: true }), false)).toEqual({ do: "redo" });
  expect(gestureFor(key("к", { code: "KeyR" }), false)).toEqual({ do: "rest" });
  expect(gestureFor(key("у", { code: "KeyE" }), false)).toEqual({ do: "letter", letter: "E" });
  expect(gestureFor(key("a", { code: "KeyQ" }), false)).toEqual({ do: "letter", letter: "A" });
  // The digits of a French layout need Shift.
  expect(gestureFor(key("2", { code: "Digit2", shiftKey: true }), false)).toEqual({ do: "digit", digit: 2 });
});

test("the arrows move, and with a modifier they change the note", () => {
  expect(gestureFor(key("ArrowUp"), false)).toEqual({ do: "line", by: 1 });
  expect(gestureFor(key("ArrowUp", { shiftKey: true }), false)).toEqual({ do: "semitone", by: 1 });
  // One string up is one number down.
  expect(gestureFor(key("ArrowUp", { altKey: true }), false)).toEqual({ do: "string", by: -1 });
  expect(gestureFor(key("ArrowUp", { ctrlKey: true }), false)).toEqual({ do: "view", view: "staff" });
});

test("the window keeps the keys that move the focus, change the size or belong to the system", () => {
  for (const other of [key("Tab"), key("="), key("F5"), key("f", { ctrlKey: true }), key("e", { altKey: true })]) {
    const isLength = other.key === "=";
    expect(gestureFor(other, false)).toEqual(isLength ? { do: "length", by: 1 } : null);
  }
  expect(gestureFor(key("=", { ctrlKey: true }), false)).toBeNull();
  expect(gestureFor(key("c", { ctrlKey: true }), false)).toEqual({ do: "bars", command: "copy" });
});

test("T toggles a tie only on a fresh press without modifiers", () => {
  expect(gestureFor(key("t"), false)).toEqual({ do: "toggleTie" });
  expect(gestureFor(key("T"), true)).toEqual({ do: "toggleTie" });
  expect(gestureFor(key("е", { code: "KeyT" }), false)).toEqual({ do: "toggleTie" });
  for (const flag of ["altKey", "ctrlKey", "metaKey", "shiftKey", "repeat", "isComposing"] as const) {
    expect(gestureFor(key("t", { [flag]: true }), false), flag).toBeNull();
    expect(gestureFor(key("t", { [flag]: true }), true), flag).toBeNull();
  }
});

test.each([
  ["x", "ч", "KeyX", "dead"],
  ["i", "ш", "KeyI", "setLetRing"],
])("%s toggles its technique only on a fresh unmodified press", (letter, foreign, code, kind) => {
  expect(techniqueShortcut(key(letter))).toBe(kind);
  expect(techniqueShortcut(key(letter.toUpperCase()))).toBe(kind);
  expect(techniqueShortcut(key(foreign, { code }))).toBe(kind);
  for (const flag of [
    "altKey",
    "ctrlKey",
    "metaKey",
    "shiftKey",
    "repeat",
    "isComposing",
    "defaultPrevented",
  ] as const) {
    expect(techniqueShortcut(key(letter, { [flag]: true })), flag).toBeNull();
  }
});

test("the platform command modifier still cuts whole bars", () => {
  expect(gestureFor(key("x", { ctrlKey: true }), false)).toEqual({ do: "bars", command: "cut" });
  expect(gestureFor(key("x", { metaKey: true }), true)).toEqual({ do: "bars", command: "cut" });
});
