import type { NoteView } from "@too-loud/notation-adapter";
import {
  type BeatClipboard,
  isPassageTechnique,
  type Passage,
  type PassageCaret,
  type PassageTechnique,
} from "../session/protocol.ts";
import { beatRange, MAX_CLIPBOARD_EVENTS, passageRange, selectedBeats } from "./beat-selection.ts";
import type { EditorState } from "./editor.ts";

export type PassageCommand = "copy" | "cut" | "clear" | "paste" | PassageTechnique;

type Paste = Extract<Passage, { command: "paste" }>;

export interface PassageTarget {
  readonly source: EditorState;
  readonly passage: Passage;
  readonly landing: PassageCaret;
  readonly count: number;
  readonly stillPlaced?: ((state: EditorState) => boolean) | undefined;
}

export type PasteTarget = PassageTarget & { readonly passage: Paste };

function hasTechnique(note: NoteView, technique: PassageTechnique): boolean {
  if (technique === "setLetRing") return note.letRing === true;
  if (technique === "setPalmMute") return note.palmMute === true;
  return note.articulation === technique;
}

function caretAt(
  { part, staff, voice }: PassageCaret,
  { bar, onset }: Pick<PassageCaret, "bar" | "onset">,
): PassageCaret {
  return { part, staff, voice, bar, onset };
}

export function passageTarget(
  source: EditorState,
  command: PassageCommand,
  clipboard: BeatClipboard | null,
  previous: string | null,
  stillPlaced?: (state: EditorState) => boolean,
): PassageTarget | string | null {
  const { page, range, caret } = source;
  if (range?.kind === "bars") return null;
  const { staff, voice } = page;
  const part = page.score.parts.find(({ staves }) => staves.some((candidate) => candidate.staff === staff));
  const stop = page.stops[caret];
  if (!part || !stop) return null;
  const { measure, number, onset } = stop;
  const at = { part: part.part, staff, voice, bar: { measure, number }, onset };
  const selected = range ?? (command === "paste" ? null : beatRange(page, caret, caret));
  const clipLimit = command === "copy" || command === "cut" ? MAX_CLIPBOARD_EVENTS : undefined;
  const beats = selected ? selectedBeats(page, selected, clipLimit) : [];
  const scope = selected && passageRange(selected, beats);
  if (selected && !scope) return null;
  if (command === "paste") {
    if (!clipboard) return null;
    const landing = scope ? caretAt(at, scope.from) : at;
    return {
      source,
      passage: { command, at: landing, ...(scope ? { range: scope } : {}), clipboard: clipboard.token, replace: false },
      landing,
      count: 0,
      stillPlaced,
    };
  }
  if (!scope) return null;
  const count = beats.length;
  if (command === "copy") {
    return { source, passage: { command, range: scope, previous }, landing: at, count, stillPlaced };
  }
  const firstSounding = beats.find(({ cell }) => cell.kind === "notes");
  if (!firstSounding) return null;
  if (command === "cut" || command === "clear") {
    const { measure, number, onset } = firstSounding.stop;
    const landing = caretAt(at, { bar: { measure, number }, onset });
    const passage = command === "cut" ? { command, range: scope, previous } : { command, range: scope };
    return { source, passage, landing, count, stillPlaced };
  }
  if (!isPassageTechnique(command) || part.instrument.kind !== "fretted") return null;
  let enabled = false;
  for (const { cell } of beats) {
    if (cell.kind !== "notes") continue;
    if (!cell.notes.length) return null;
    for (const note of cell.notes) {
      if (!note.stop) return null;
      if (
        (note.letRing && command !== "setLetRing") ||
        (note.palmMute && command !== "setPalmMute") ||
        (note.articulation && command !== note.articulation) ||
        note.vibrato ||
        note.bend
      ) {
        return "Clear conflicting marks before applying a different technique.";
      }
      enabled ||= !hasTechnique(note, command);
    }
  }
  return {
    source,
    passage: { command: "technique", range: scope, technique: command, enabled },
    landing: at,
    count,
    stillPlaced,
  };
}

export function samePassagePlacement(state: EditorState, source: EditorState): boolean {
  return (
    state.page === source.page &&
    state.caret === source.caret &&
    state.range === source.range &&
    state.selected === source.selected &&
    state.view === source.view &&
    state.string === source.string &&
    state.place === source.place
  );
}
