import type { Pitch } from "@too-loud/notation-adapter";
import type { Gesture, TechniqueKind } from "./editor.ts";

/** Command on a Mac, Control elsewhere. */
export const isMac = /Mac|iPhone|iPad/.test(globalThis.navigator?.platform ?? "");

type Key = Pick<KeyboardEvent, "key" | "code" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey"> &
  Partial<Pick<KeyboardEvent, "defaultPrevented" | "isComposing" | "repeat">>;

export const TECHNIQUE_SHORTCUTS: Readonly<Partial<Record<TechniqueKind, string>>> = {
  dead: "X",
  setLetRing: "I",
  setPalmMute: "Shift+P",
};

/** Cyrillic, Greek and other layouts keep the letters of the keys, as shortcuts do everywhere. */
function latin({ key, code }: Key): string {
  const isForeign = key.length === 1 && key > "~" && /^Key[A-Z]$/.test(code);
  return isForeign ? code.slice(-1).toLowerCase() : key;
}

export function isSaveShortcut(event: Key & Pick<KeyboardEvent, "isComposing">, mac = isMac): boolean {
  const command = mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  return command && !event.isComposing && !event.altKey && !event.shiftKey && latin(event).toLowerCase() === "s";
}

/** The sheet resolves the shortcut against its current tone or written beats. */
export function techniqueShortcut(event: Key): TechniqueKind | null {
  if (event.altKey || event.ctrlKey || event.metaKey || event.isComposing || event.repeat || event.defaultPrevented) {
    return null;
  }
  const key = latin(event).toUpperCase();
  if (event.shiftKey) return key === "P" ? "setPalmMute" : null;
  switch (key) {
    case TECHNIQUE_SHORTCUTS.dead:
      return "dead";
    case TECHNIQUE_SHORTCUTS.setLetRing:
      return "setLetRing";
    default:
      return null;
  }
}

/**
 * Translates a key into a gesture. These defaults are provisional until
 * musicians have tried them.
 *
 * Keys that this returns null for keep their usual meaning. Tab always leaves
 * the score, so nobody gets stuck in it.
 */
export function gestureFor(
  event: Key,
  mac = isMac,
  context: "score" | "map" = "score",
): Gesture | { readonly do: "toggleTie" } | null {
  const { altKey: alt, shiftKey: shift } = event;
  const key = latin(event);
  const command = mac ? event.metaKey : event.ctrlKey;
  if (event.isComposing || key === "Process") return null;
  if (
    mac &&
    event.ctrlKey &&
    !command &&
    !alt &&
    !shift &&
    (key === "-" || key === "Subtract" || event.code === "Minus")
  ) {
    return event.repeat ? null : { do: "bars", command: "delete" };
  }
  if (mac ? event.ctrlKey : event.metaKey) return null;
  if (command) {
    if (alt) return null;
    switch (key.toLowerCase()) {
      case "z":
        return { do: shift ? "redo" : "undo" };
      case "y":
        return mac ? null : { do: "redo" };
      case "arrowup":
        return { do: "view", view: "staff" };
      case "arrowdown":
        return { do: "view", view: "tab" };
      case "arrowleft":
        return { do: shift ? "extendBars" : "bar", by: -1 };
      case "arrowright":
        return { do: shift ? "extendBars" : "bar", by: 1 };
      case "home":
        return shift ? { do: "extendBarsTo", to: "first" } : { do: "goto", bar: 1 };
      case "end":
        return shift ? { do: "extendBarsTo", to: "last" } : { do: "goto", bar: Number.MAX_SAFE_INTEGER };
      case "c":
        return (!shift || context === "score") && !event.repeat ? { do: "bars", command: "copy" } : null;
      case "x":
        return (!shift || context === "score") && !event.repeat ? { do: "bars", command: "cut" } : null;
      case "v":
        return event.repeat ? null : { do: "bars", command: shift ? "pasteInsert" : "paste" };
      case "d":
        return !shift && !event.repeat ? { do: "bars", command: "duplicate" } : null;
      case "a":
        return !shift && !event.repeat ? { do: "selectAllBars" } : null;
      case "delete":
        return !mac && !shift && !event.repeat ? { do: "bars", command: "delete" } : null;
      default:
        return null;
    }
  }
  if (key === "ArrowUp" || key === "ArrowDown") {
    const up = key === "ArrowUp";
    // String 1 is the top line, so a higher line has the lower number.
    if (alt) return { do: "string", by: up ? -1 : 1 };
    return { do: shift ? "semitone" : "line", by: up ? 1 : -1 };
  }
  if (alt) return null;
  if (/^[0-9]$/.test(key)) return { do: "digit", digit: Number(key) };
  if (/^[a-gA-G]$/.test(key)) return { do: "letter", letter: key.toUpperCase() as Pitch["step"] };
  const horizontal = shift ? (context === "map" ? "extendBars" : "extendBeats") : "time";
  switch (key) {
    case "ArrowLeft":
      return { do: horizontal, by: -1 };
    case "ArrowRight":
      return { do: horizontal, by: 1 };
    case "Home":
      return { do: "edge", to: "first" };
    case "End":
      return { do: "edge", to: "last" };
    case "Enter":
      return { do: shift ? "addTone" : "confirm" };
    case "Escape":
      return { do: "cancel" };
    case "Backspace":
      return event.repeat ? null : { do: "eraseDigit" };
    case "Delete":
      return event.repeat ? null : { do: "delete" };
    case "Insert":
      return !mac && !shift && !event.repeat ? { do: "bars", command: "insertBefore" } : null;
    case "t":
    case "T":
      return !shift && !event.repeat ? { do: "toggleTie" } : null;
    case "r":
    case "R":
      return { do: "rest" };
    case "+":
    case "=":
      return { do: "length", by: 1 };
    case "-":
      return { do: "length", by: -1 };
    case ".":
      return { do: "dot" };
    default:
      return null;
  }
}
